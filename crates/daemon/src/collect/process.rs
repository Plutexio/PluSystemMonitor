//! Per-process statistics from /proc.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::Instant;

use plusysmon_protocol::network::OwnerKind;
use plusysmon_protocol::{AppInfo, AppKind, ProcessInfo, ProcessStats};

use super::apps::{self, Apps, Assets};
use super::gpu::GpuUse;
use super::network::Identity;
use super::steam;
use super::users::Users;

/// Static info is only re-read when a process is new or has exec'd (its comm changed).
struct Tracked {
    comm: String,
    info: ProcessInfo,
    cpu_ticks: u64,
    io: Option<(u64, u64)>,
}

pub struct ProcessCollector {
    tracked: HashMap<u32, Tracked>,
    /// Processes first seen this sample, with their app unit, awaiting classification.
    unclassified: HashMap<u32, Option<String>>,
    users: Users,
    apps: Apps,
    page_size: u64,
    ticks_per_second: u64,
    boot_time_ms: u64,
    last_sample: Option<Instant>,
}

impl ProcessCollector {
    pub fn new(assets: Assets) -> Self {
        // SAFETY: sysconf has no preconditions.
        let (page_size, ticks) = unsafe {
            (
                libc::sysconf(libc::_SC_PAGESIZE),
                libc::sysconf(libc::_SC_CLK_TCK),
            )
        };
        Self {
            tracked: HashMap::new(),
            unclassified: HashMap::new(),
            users: Users::default(),
            apps: Apps::new(assets),
            page_size: u64::try_from(page_size).unwrap_or(4096),
            ticks_per_second: u64::try_from(ticks).unwrap_or(100).max(1),
            boot_time_ms: boot_time_ms().unwrap_or(0),
            last_sample: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.last_sample.is_some()
    }

    /// Forgets all history, so the next sample starts fresh.
    pub fn reset(&mut self) {
        self.tracked.clear();
        self.apps.reset();
        self.last_sample = None;
    }

    /// `total_ticks` is the machine-wide CPU time that passed since the previous
    /// call, as measured by the CPU collector, so per-process shares add up to the
    /// total gauge. Also returns the apps that are referenced for the first time.
    pub fn sample(
        &mut self,
        total_ticks: u64,
        gpu: &HashMap<u32, GpuUse>,
    ) -> (Vec<(ProcessInfo, ProcessStats)>, Vec<AppInfo>) {
        let now = Instant::now();
        let elapsed = self
            .last_sample
            .map(|last| (now - last).as_secs_f64())
            .unwrap_or(0.0);
        self.last_sample = Some(now);

        let Ok(entries) = fs::read_dir("/proc") else {
            return (Vec::new(), Vec::new());
        };
        let mut previous = std::mem::take(&mut self.tracked);
        let mut processes = Vec::with_capacity(previous.len());
        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
                continue;
            };
            // A process can exit between listing and reading; just skip it.
            let prev = previous.remove(&pid);
            if let Some(process) = self.read(pid, prev, total_ticks, elapsed, gpu.get(&pid)) {
                processes.push(process);
            }
        }
        self.classify(&mut processes);
        let new_apps = self
            .apps
            .take_new(processes.iter().filter_map(|(info, _)| info.app.as_deref()));
        (processes, new_apps)
    }

    /// What one process is and the app it belongs to, whether or not the
    /// table is being sampled. `None` when it's gone.
    pub fn identify(&mut self, pid: u32) -> Option<Identity> {
        let (name, app) = match self.tracked.get(&pid) {
            Some(tracked) => (tracked.info.name.clone(), tracked.info.app.clone()),
            None => self.look_up(pid)?,
        };
        Some(match app.as_deref().and_then(|id| self.apps.info(id)) {
            Some(app) => Identity {
                process: name,
                key: app.id.clone(),
                name: app.name.clone(),
                kind: match app.kind {
                    AppKind::App => OwnerKind::App,
                    AppKind::Game => OwnerKind::Game,
                },
                icon: app.icon.clone(),
            },
            None => Identity {
                key: format!("process:{name}"),
                name: name.clone(),
                process: name,
                kind: OwnerKind::Process,
                icon: None,
            },
        })
    }

    /// A process' name and app, straight from /proc.
    fn look_up(&mut self, pid: u32) -> Option<(String, Option<String>)> {
        let stat = parse_stat(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?;
        let args = read_args(pid);
        let name = display_name(&stat.comm, args.first().map(String::as_str));
        let mut parents =
            HashMap::from([(pid, (stat.ppid, steam::launch_app_id(&args.join(" "))))]);
        let mut parent = stat.ppid;
        while parent > 1 && !parents.contains_key(&parent) {
            let Some(stat) = fs::read_to_string(format!("/proc/{parent}/stat"))
                .ok()
                .and_then(|stat| parse_stat(&stat))
            else {
                break;
            };
            let game = steam::launch_app_id(&read_args(parent).join(" "));
            parents.insert(parent, (stat.ppid, game));
            parent = stat.ppid;
        }
        let app = match steam_game(pid, &parents) {
            Some(game) => Some(self.apps.for_game(game)),
            None => read_unit(pid).and_then(|unit| self.apps.for_unit(&unit)),
        };
        Some((name, app))
    }

    /// Assigns new processes to apps. Runs after the whole table is read, since a
    /// game's reaper can be just as new as the game itself.
    fn classify(&mut self, processes: &mut [(ProcessInfo, ProcessStats)]) {
        if self.unclassified.is_empty() {
            return;
        }
        let parents: HashMap<u32, (u32, Option<u32>)> = processes
            .iter()
            .map(|(info, _)| (info.pid, (info.ppid, steam::launch_app_id(&info.command))))
            .collect();
        for (info, _) in processes.iter_mut() {
            let Some(unit) = self.unclassified.remove(&info.pid) else {
                continue;
            };
            info.app = match steam_game(info.pid, &parents) {
                Some(game) => Some(self.apps.for_game(game)),
                None => unit.and_then(|unit| self.apps.for_unit(&unit)),
            };
            if let Some(tracked) = self.tracked.get_mut(&info.pid) {
                tracked.info.app = info.app.clone();
            }
        }
        self.unclassified.clear();
    }

    fn read(
        &mut self,
        pid: u32,
        prev: Option<Tracked>,
        total_ticks: u64,
        elapsed: f64,
        gpu: Option<&GpuUse>,
    ) -> Option<(ProcessInfo, ProcessStats)> {
        let stat = parse_stat(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?;
        let started_ms = self.boot_time_ms + stat.start_ticks * 1000 / self.ticks_per_second;
        let prev = prev.filter(|p| p.info.started_ms == started_ms && p.comm == stat.comm);

        let info = match &prev {
            Some(prev) => prev.info.clone(),
            None => self.read_info(pid, &stat, started_ms)?,
        };

        let cpu_ticks = stat.utime + stat.stime;
        let cpu = match &prev {
            Some(prev) if total_ticks > 0 => {
                let share = cpu_ticks.saturating_sub(prev.cpu_ticks) as f64 / total_ticks as f64;
                // One decimal is all the UI shows; rounding keeps idle noise out of updates.
                ((share * 1000.0).round() / 10.0).min(100.0) as f32
            }
            _ => 0.0,
        };

        let io = read_io(pid);
        let rate = |now: u64, before: u64| {
            if elapsed > 0.0 {
                (now.saturating_sub(before) as f64 / elapsed) as u64
            } else {
                0
            }
        };
        let (read_rate, write_rate) = match (io, prev.as_ref().and_then(|p| p.io)) {
            (Some((r, w)), Some((pr, pw))) => (Some(rate(r, pr)), Some(rate(w, pw))),
            (Some(_), None) => (Some(0), Some(0)),
            (None, _) => (None, None),
        };

        let stats = ProcessStats {
            pid,
            cpu,
            memory: read_private_memory(pid).unwrap_or(0) * self.page_size,
            read_rate,
            write_rate,
            threads: stat.threads,
            state: stat.state,
            nice: stat.nice,
            gpu: gpu.map(|g| g.usage),
            gpu_memory: gpu.map(|g| g.memory),
            cpu_time_ms: self.ticks_to_ms(cpu_ticks),
            children_cpu_time_ms: self.ticks_to_ms(stat.cutime + stat.cstime),
            network: None,
        };
        self.tracked.insert(
            pid,
            Tracked {
                comm: stat.comm,
                info: info.clone(),
                cpu_ticks,
                io,
            },
        );
        Some((info, stats))
    }

    fn ticks_to_ms(&self, ticks: u64) -> u64 {
        ticks.saturating_mul(1000) / self.ticks_per_second
    }

    fn read_info(&mut self, pid: u32, stat: &Stat, started_ms: u64) -> Option<ProcessInfo> {
        let uid = fs::metadata(format!("/proc/{pid}")).ok()?.uid();
        self.unclassified.insert(pid, read_unit(pid));
        let args = read_args(pid);
        Some(ProcessInfo {
            pid,
            ppid: stat.ppid,
            name: display_name(&stat.comm, args.first().map(String::as_str)),
            // Zombies also lose their command line, but they aren't kernel threads.
            kernel_thread: args.is_empty() && (pid == 2 || stat.ppid == 2),
            command: args.join(" "),
            uid,
            user: self.users.name(uid),
            started_ms,
            app: None,
        })
    }
}

/// A process' command line; empty for kernel threads and zombies.
fn read_args(pid: u32) -> Vec<String> {
    fs::read(format!("/proc/{pid}/cmdline"))
        .unwrap_or_default()
        .split(|&b| b == 0)
        .filter(|arg| !arg.is_empty())
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect()
}

/// The app unit a process runs in, if any.
fn read_unit(pid: u32) -> Option<String> {
    let cgroup = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    apps::app_unit(&cgroup)
}

/// The Steam game a process belongs to: the app ID of the nearest
/// `reaper SteamLaunch` ancestor (or the process itself).
fn steam_game(pid: u32, parents: &HashMap<u32, (u32, Option<u32>)>) -> Option<u32> {
    let mut current = pid;
    // Bounded, in case of a (theoretically impossible) parent cycle.
    for _ in 0..64 {
        let &(ppid, game) = parents.get(&current)?;
        if game.is_some() {
            return game;
        }
        if ppid <= 1 {
            return None;
        }
        current = ppid;
    }
    None
}

struct Stat {
    comm: String,
    state: char,
    ppid: u32,
    utime: u64,
    stime: u64,
    /// CPU time of exited, waited-for children.
    cutime: u64,
    cstime: u64,
    nice: i32,
    threads: u32,
    start_ticks: u64,
}

/// `/proc/<pid>/stat`. The name sits in parentheses and may itself contain
/// spaces and parentheses, so fields are counted from the last `)`.
fn parse_stat(stat: &str) -> Option<Stat> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let fields: Vec<&str> = stat.get(close + 2..)?.split(' ').collect();
    // Field numbers from proc(5), minus the three before this slice.
    let field = |n: usize| fields.get(n - 3).copied();
    Some(Stat {
        comm: stat[open + 1..close].to_owned(),
        state: field(3)?.chars().next()?,
        ppid: field(4)?.parse().ok()?,
        utime: field(14)?.parse().ok()?,
        stime: field(15)?.parse().ok()?,
        cutime: field(16)?.parse().ok()?,
        cstime: field(17)?.parse().ok()?,
        nice: field(19)?.parse().ok()?,
        threads: field(20)?.parse().ok()?,
        start_ticks: field(22)?.parse().ok()?,
    })
}

/// The kernel cuts process names to 15 bytes; prefer the executable's name when
/// it is the untruncated version of it.
fn display_name(comm: &str, argv0: Option<&str>) -> String {
    const COMM_MAX: usize = 15;
    if comm.len() >= COMM_MAX
        && let Some(base) = argv0.and_then(|arg| arg.rsplit('/').next())
        && base.starts_with(comm)
    {
        return base.to_owned();
    }
    comm.to_owned()
}

/// Resident pages not shared with other processes (statm: resident - shared).
fn read_private_memory(pid: u32) -> Option<u64> {
    let statm = fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
    let mut fields = statm.split_whitespace().skip(1);
    let resident: u64 = fields.next()?.parse().ok()?;
    let shared: u64 = fields.next()?.parse().ok()?;
    Some(resident.saturating_sub(shared))
}

/// Bytes actually read from / written to storage. Other users' processes are
/// unreadable without privileges, which is reported as `None`.
fn read_io(pid: u32) -> Option<(u64, u64)> {
    let io = fs::read_to_string(format!("/proc/{pid}/io")).ok()?;
    let value = |key: &str| {
        io.lines()
            .find_map(|line| line.strip_prefix(key))
            .and_then(|v| v.trim().parse().ok())
    };
    Some((value("read_bytes:")?, value("write_bytes:")?))
}

fn boot_time_ms() -> Option<u64> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let secs: u64 = stat
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    Some(secs * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stat_with_awkward_names() {
        let line = "1234 (Web (Content) x) S 1000 1234 1234 0 -1 4194304 147 0 0 0 \
                    250 50 7 3 20 -5 31 0 987654 9502720 1581 18446744073709551615";
        let stat = parse_stat(line).unwrap();
        assert_eq!(stat.comm, "Web (Content) x");
        assert_eq!(stat.state, 'S');
        assert_eq!(stat.ppid, 1000);
        assert_eq!((stat.utime, stat.stime), (250, 50));
        assert_eq!((stat.cutime, stat.cstime), (7, 3));
        assert_eq!(stat.nice, -5);
        assert_eq!(stat.threads, 31);
        assert_eq!(stat.start_ticks, 987654);
    }

    #[test]
    fn restores_truncated_names() {
        assert_eq!(
            display_name(
                "gnome-shell-cal",
                Some("/usr/libexec/gnome-shell-calendar-server")
            ),
            "gnome-shell-calendar-server"
        );
        assert_eq!(
            display_name("Web Content", Some("/usr/lib/firefox/firefox")),
            "Web Content"
        );
        assert_eq!(display_name("kworker/0:1-eve", None), "kworker/0:1-eve");
    }

    #[test]
    fn finds_the_steam_game_ancestor() {
        // 1 systemd -> 10 steam -> 20 reaper(AppId 42) -> 30 wine -> 40 game
        let parents = HashMap::from([
            (10, (1, None)),
            (20, (10, Some(42))),
            (30, (20, None)),
            (40, (30, None)),
        ]);
        assert_eq!(steam_game(40, &parents), Some(42));
        assert_eq!(steam_game(20, &parents), Some(42));
        assert_eq!(steam_game(10, &parents), None);
        assert_eq!(steam_game(99, &parents), None);
    }

    /// `cargo test -p plusysmond live_apps -- --ignored --nocapture` shows how
    /// this machine's processes are grouped.
    #[test]
    #[ignore]
    fn live_apps() {
        let assets = Assets::default();
        let mut collector = ProcessCollector::new(assets.clone());
        let (processes, apps) = collector.sample(0, &HashMap::new());
        for app in &apps {
            let members: Vec<&str> = processes
                .iter()
                .filter(|(info, _)| info.app.as_deref() == Some(app.id.as_str()))
                .map(|(info, _)| info.name.as_str())
                .collect();
            println!(
                "{:<26} {:<24} {:?} icon={} art={} logo={}  [{}] {:?}",
                app.id,
                app.name,
                app.kind,
                app.icon.is_some(),
                app.art.is_some(),
                app.logo.is_some(),
                members.len(),
                &members[..members.len().min(4)]
            );
        }
        let background = processes.iter().filter(|(i, _)| i.app.is_none()).count();
        println!("background: {background} of {}", processes.len());
        for (key, path) in assets
            .lock()
            .unwrap()
            .iter()
            .filter(|(k, _)| k.starts_with("steam"))
        {
            println!("{key} -> {}", path.display());
        }
    }

    #[test]
    fn identifies_alike_with_and_without_a_table() {
        let mut collector = ProcessCollector::new(Assets::default());
        let me = std::process::id();
        let alone = collector.identify(me).unwrap();
        assert!(!alone.process.is_empty());
        collector.sample(0, &HashMap::new());
        assert_eq!(collector.identify(me), Some(alone));
        assert_eq!(collector.identify(u32::MAX), None);
    }

    #[test]
    fn samples_this_process() {
        let mut collector = ProcessCollector::new(Assets::default());
        collector.sample(0, &HashMap::new());
        let (processes, _) = collector.sample(100, &HashMap::new());
        let me = std::process::id();
        let (info, stats) = processes.iter().find(|(info, _)| info.pid == me).unwrap();
        assert!(!info.kernel_thread);
        assert!(info.command.contains("plusysmond"));
        assert!(stats.memory > 0);
        assert!(stats.threads >= 1);
        // Our own I/O counters are always readable.
        assert!(stats.read_rate.is_some());
        // Starting the test binary alone takes CPU time.
        assert!(stats.cpu_time_ms > 0);
    }
}
