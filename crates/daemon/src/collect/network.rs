//! Who sends and receives what: the kernel's TCP connections and their byte
//! counts, matched to the processes that hold them and the apps those belong to.
//!
//! What a connection carried since the previous look is credited to its
//! process and its app. A connection that ends in between still reports its
//! final counts (see [`SockDiag::take_destroyed`]), so nothing is lost at the
//! end; only one that also began in between goes unnoticed.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use plusysmon_protocol::network::{
    ConnectionInfo, ConnectionStats, Owner, OwnerKind, Traffic, Transport,
};

use super::interfaces::{self, Counters};
use super::sockdiag::{SockDiag, Socket};
use super::users::Users;

/// How often a connection's process is looked for before giving up. The
/// first look can miss it while the socket is still being handed over.
const LOOKUPS: u8 = 3;
/// Connections clients hear of. All of them are counted.
const MAX_LISTED: usize = 1000;
/// Apps and processes totals are kept for; a machine that runs through
/// more names than this has the rest counted as unidentified.
const MAX_OWNERS: usize = 500;

/// A process, and the app or name its traffic goes under.
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    pub process: String,
    pub key: String,
    pub name: String,
    pub kind: OwnerKind,
    pub icon: Option<String>,
}

impl Identity {
    fn unknown() -> Self {
        Self {
            process: String::new(),
            key: "unknown".to_owned(),
            name: "Unidentified".to_owned(),
            kind: OwnerKind::Unknown,
            icon: None,
        }
    }

    fn user(uid: u32, users: &mut Users) -> Self {
        Self {
            process: String::new(),
            key: format!("user:{uid}"),
            name: match uid {
                0 => "System services".to_owned(),
                _ => users.name(uid),
            },
            kind: OwnerKind::User,
            icon: None,
        }
    }
}

pub struct NetworkCollector {
    diag: Option<SockDiag>,
    problem: String,
    tracker: Tracker,
    users: Users,
    uid: u32,
    last_sample: Option<Instant>,
    since_ms: u64,
}

impl NetworkCollector {
    pub fn new() -> Self {
        let (diag, problem) = match SockDiag::new() {
            Ok(diag) => (Some(diag), String::new()),
            Err(e) => (None, unavailable(&e)),
        };
        Self {
            diag,
            problem,
            tracker: Tracker::default(),
            users: Users::default(),
            // SAFETY: geteuid cannot fail.
            uid: unsafe { libc::geteuid() },
            last_sample: None,
            since_ms: 0,
        }
    }

    /// Catches up with what happened since the previous call. `identify`
    /// says what a process is, if it still runs.
    pub fn sample(&mut self, identify: impl FnMut(u32) -> Option<Identity>) {
        let Some(diag) = &mut self.diag else { return };
        let mut ended = Vec::new();
        diag.take_destroyed(|socket| ended.push(socket));
        let mut live = Vec::new();
        let mut keep = |socket: Socket| {
            if !socket.is_internal() {
                live.push(socket);
            }
        };
        if let Err(e) = diag.tcp(&mut keep).and_then(|()| diag.udp(&mut keep)) {
            self.problem = unavailable(&e);
            return;
        }
        self.problem.clear();
        let mut listening = HashSet::new();
        if live.iter().any(|s| !self.tracker.knows(s.cookie)) {
            let _ = diag.listening_ports(|port| {
                listening.insert(port);
            });
        }
        let mut carried = Counters::default();
        for (_, counters) in interfaces::outward().unwrap_or_default() {
            carried.received += counters.received;
            carried.sent += counters.sent;
        }

        let now = Instant::now();
        let elapsed = self.last_sample.map(|last| (now - last).as_secs_f64());
        self.last_sample = Some(now);
        if elapsed.is_none() {
            self.since_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
        }
        let (uid, users) = (self.uid, &mut self.users);
        self.tracker.update(
            Look {
                ended,
                live,
                listening,
                carried,
                elapsed,
            },
            |socket| {
                // Only root may look into other users' processes.
                (uid != 0 && socket.uid != uid && socket.inode != 0)
                    .then(|| Identity::user(socket.uid, users))
            },
            find_holders,
            identify,
        );
        self.tracker
            .forget_processes(|pid| fs::exists(format!("/proc/{pid}")).unwrap_or(false));
    }

    pub fn problem(&self) -> &str {
        &self.problem
    }

    pub fn since_ms(&self) -> u64 {
        self.since_ms
    }

    /// What a process sent and received; `None` if it hasn't.
    pub fn process(&self, pid: u32) -> Option<Traffic> {
        self.tracker.processes.get(&pid).map(|p| p.traffic)
    }

    pub fn connections(&self) -> Vec<(ConnectionInfo, ConnectionStats)> {
        self.tracker.connections()
    }

    pub fn owners(&self) -> impl Iterator<Item = &Owner> {
        self.tracker.owners.values()
    }

    /// How many connections `connections` leaves out.
    pub fn unlisted(&self) -> usize {
        self.tracker.connections.len() - self.tracker.listed
    }
}

fn unavailable(error: &io::Error) -> String {
    format!("The kernel doesn't list this machine's connections: {error}")
}

/// Everything read from the kernel at one moment.
#[derive(Default)]
struct Look {
    ended: Vec<Socket>,
    live: Vec<Socket>,
    listening: HashSet<u16>,
    /// The interfaces' counters.
    carried: Counters,
    /// Seconds since the previous look; `None` for the first.
    elapsed: Option<f64>,
}

struct Connection {
    socket: Socket,
    incoming: bool,
    /// Told to clients.
    listed: bool,
    pid: Option<u32>,
    /// `None` until its process was found or given up on.
    owner: Option<Identity>,
    lookups: u8,
    /// Bytes to credit to the owner, once there is one.
    uncredited: Counters,
    counted: Counters,
    rx_rate: u64,
    tx_rate: u64,
    /// Neither alive nor reported as ended, at the last look.
    missing: bool,
}

struct Process {
    identity: Identity,
    traffic: Traffic,
}

#[derive(Default)]
struct Tracker {
    connections: HashMap<u64, Connection>,
    listed: usize,
    processes: HashMap<u32, Process>,
    owners: HashMap<String, Owner>,
    carried: Option<Counters>,
    /// What the interfaces carried in all, less what was credited.
    unexplained: (i64, i64),
}

impl Tracker {
    fn knows(&self, cookie: u64) -> bool {
        self.connections.contains_key(&cookie)
    }

    /// `foreign` names the owner of sockets whose process can't be looked
    /// up; `holders` finds the processes holding the wanted socket inodes,
    /// trying some likely ones first.
    fn update(
        &mut self,
        look: Look,
        mut foreign: impl FnMut(&Socket) -> Option<Identity>,
        holders: impl FnOnce(&mut HashSet<u32>, &[u32]) -> HashMap<u32, u32>,
        mut identify: impl FnMut(u32) -> Option<Identity>,
    ) {
        for process in self.processes.values_mut() {
            process.traffic.rx_rate = 0;
            process.traffic.tx_rate = 0;
        }
        for owner in self.owners.values_mut() {
            owner.traffic.rx_rate = 0;
            owner.traffic.tx_rate = 0;
        }
        for connection in self.connections.values_mut() {
            connection.rx_rate = 0;
            connection.tx_rate = 0;
        }
        self.count_interfaces(look.carried);
        let elapsed = look.elapsed.filter(|&e| e > 0.0);

        for socket in look.ended {
            if let Some(mut connection) = self.connections.remove(&socket.cookie) {
                self.listed -= usize::from(connection.listed);
                connection.count(&socket, elapsed);
                connection.settle();
                self.credit(&mut connection, elapsed);
            }
        }

        let mut seen = HashSet::with_capacity(look.live.len());
        for socket in look.live {
            seen.insert(socket.cookie);
            if let Some(connection) = self.connections.get_mut(&socket.cookie) {
                connection.missing = false;
                connection.count(&socket, elapsed);
                continue;
            }
            let mut connection = Connection {
                incoming: socket.transport == Transport::Tcp
                    && look.listening.contains(&socket.local_port),
                listed: self.listed < MAX_LISTED,
                pid: None,
                owner: foreign(&socket),
                // Without an inode, no process holds it anymore.
                lookups: if socket.inode == 0 { LOOKUPS } else { 0 },
                uncredited: Counters::default(),
                counted: Counters::default(),
                rx_rate: 0,
                tx_rate: 0,
                missing: false,
                socket: socket.clone(),
            };
            if elapsed.is_some() {
                connection.count(&socket, elapsed);
            } else if let Some(tcp) = socket.tcp {
                // What was there at the first look came before `since`.
                connection.counted = Counters {
                    received: tcp.received,
                    sent: tcp.sent,
                };
            }
            self.listed += usize::from(connection.listed);
            self.connections.insert(socket.cookie, connection);
        }

        // Gone without a word: the word may still come, so give it one look.
        let listed = &mut self.listed;
        self.connections.retain(|cookie, connection| {
            if seen.contains(cookie) {
                return true;
            }
            let keep = !connection.missing && connection.socket.transport == Transport::Tcp;
            connection.missing = true;
            if !keep {
                *listed -= usize::from(connection.listed);
            }
            keep
        });

        self.find_owners(holders, &mut identify);
        let mut connections = std::mem::take(&mut self.connections);
        for connection in connections.values_mut() {
            self.credit(connection, elapsed);
        }
        self.connections = connections;
        self.explain_the_rest(elapsed);
    }

    fn find_owners(
        &mut self,
        holders: impl FnOnce(&mut HashSet<u32>, &[u32]) -> HashMap<u32, u32>,
        identify: &mut impl FnMut(u32) -> Option<Identity>,
    ) {
        let mut wanted: HashSet<u32> = self
            .connections
            .values()
            .filter(|c| c.owner.is_none() && c.lookups < LOOKUPS)
            .map(|c| c.socket.inode)
            .collect();
        let found = if wanted.is_empty() {
            HashMap::new()
        } else {
            // New connections mostly come from those that already have some.
            let likely: Vec<u32> = self.processes.keys().copied().collect();
            holders(&mut wanted, &likely)
        };
        for connection in self.connections.values_mut() {
            if connection.owner.is_some() {
                continue;
            }
            connection.lookups = connection.lookups.saturating_add(1);
            if let Some(&pid) = found.get(&connection.socket.inode) {
                let identity = match self.processes.get(&pid) {
                    Some(process) => Some(process.identity.clone()),
                    None => identify(pid),
                };
                if let Some(identity) = identity {
                    self.processes.entry(pid).or_insert_with(|| Process {
                        identity: identity.clone(),
                        traffic: Traffic::default(),
                    });
                    connection.pid = Some(pid);
                    connection.owner = Some(identity);
                }
            }
            if connection.lookups >= LOOKUPS {
                connection.settle();
            }
        }
    }

    /// Passes a connection's new bytes on to its process and owner.
    fn credit(&mut self, connection: &mut Connection, elapsed: Option<f64>) {
        let Some(identity) = &connection.owner else {
            return;
        };
        let bytes = std::mem::take(&mut connection.uncredited);
        if let Some(process) = connection.pid.and_then(|pid| self.processes.get_mut(&pid)) {
            add(&mut process.traffic, bytes, elapsed);
        }
        self.unexplained.0 -= bytes.received as i64;
        self.unexplained.1 -= bytes.sent as i64;
        add(&mut self.owner(identity).traffic, bytes, elapsed);
    }

    fn owner(&mut self, identity: &Identity) -> &mut Owner {
        let unknown;
        let identity = if self.owners.len() >= MAX_OWNERS
            && !self.owners.contains_key(&identity.key)
            && identity.kind != OwnerKind::Other
        {
            unknown = Identity::unknown();
            &unknown
        } else {
            identity
        };
        self.owners
            .entry(identity.key.clone())
            .or_insert_with(|| Owner {
                key: identity.key.clone(),
                name: identity.name.clone(),
                kind: identity.kind,
                icon: identity.icon.clone(),
                traffic: Traffic::default(),
            })
    }

    fn count_interfaces(&mut self, carried: Counters) {
        if let Some(before) = self.carried.replace(carried) {
            self.unexplained.0 += carried.received.saturating_sub(before.received) as i64;
            self.unexplained.1 += carried.sent.saturating_sub(before.sent) as i64;
        }
    }

    /// Whatever the interfaces carried that no connection accounts for. A
    /// debt (bytes that never touched an interface, as between containers)
    /// carries over, up to a point, so it doesn't show up as traffic later.
    fn explain_the_rest(&mut self, elapsed: Option<f64>) {
        const MOST_DEBT: i64 = -(1 << 20);
        let other = Identity {
            process: String::new(),
            key: "other".to_owned(),
            name: "Other traffic".to_owned(),
            kind: OwnerKind::Other,
            icon: None,
        };
        let bytes = Counters {
            received: self.unexplained.0.max(0) as u64,
            sent: self.unexplained.1.max(0) as u64,
        };
        self.unexplained = (
            self.unexplained.0.clamp(MOST_DEBT, 0),
            self.unexplained.1.clamp(MOST_DEBT, 0),
        );
        add(&mut self.owner(&other).traffic, bytes, elapsed);
    }

    /// Drops the processes that have no connections and don't run anymore.
    fn forget_processes(&mut self, runs: impl Fn(u32) -> bool) {
        let busy: HashSet<u32> = self.connections.values().filter_map(|c| c.pid).collect();
        self.processes
            .retain(|pid, _| busy.contains(pid) || runs(*pid));
    }

    fn connections(&self) -> Vec<(ConnectionInfo, ConnectionStats)> {
        self.connections
            .iter()
            .filter(|(_, c)| c.listed && !c.missing)
            .map(|(&id, c)| {
                let owner = c.owner.as_ref();
                let info = ConnectionInfo {
                    id,
                    transport: c.socket.transport,
                    local: c.socket.local,
                    local_port: c.socket.local_port,
                    remote: c.socket.remote,
                    remote_port: c.socket.remote_port,
                    incoming: c.incoming,
                    owner: owner.map_or("unknown", |o| &o.key).to_owned(),
                    pid: c.pid,
                    process: owner.map(|o| o.process.clone()).unwrap_or_default(),
                };
                let stats = ConnectionStats {
                    id,
                    traffic: c.socket.tcp.map(|tcp| Traffic {
                        rx_rate: c.rx_rate,
                        tx_rate: c.tx_rate,
                        rx_total: tcp.received,
                        tx_total: tcp.sent,
                    }),
                    rtt_us: c.socket.tcp.map(|tcp| tcp.rtt_us).filter(|&rtt| rtt > 0),
                };
                (info, stats)
            })
            .collect()
    }
}

impl Connection {
    /// Takes over the socket's latest counts.
    fn count(&mut self, socket: &Socket, elapsed: Option<f64>) {
        let Some(tcp) = socket.tcp else { return };
        self.socket.tcp = Some(tcp);
        let received = tcp.received.saturating_sub(self.counted.received);
        let sent = tcp.sent.saturating_sub(self.counted.sent);
        self.counted.received += received;
        self.counted.sent += sent;
        self.uncredited.received += received;
        self.uncredited.sent += sent;
        self.rx_rate = rate(received, elapsed);
        self.tx_rate = rate(sent, elapsed);
    }

    /// Nobody will be found for it anymore.
    fn settle(&mut self) {
        self.owner.get_or_insert_with(Identity::unknown);
    }
}

fn rate(bytes: u64, elapsed: Option<f64>) -> u64 {
    elapsed.map_or(0, |elapsed| (bytes as f64 / elapsed) as u64)
}

fn add(traffic: &mut Traffic, bytes: Counters, elapsed: Option<f64>) {
    traffic.rx_total += bytes.received;
    traffic.tx_total += bytes.sent;
    traffic.rx_rate += rate(bytes.received, elapsed);
    traffic.tx_rate += rate(bytes.sent, elapsed);
}

/// Which process holds each of the `wanted` socket inodes (taken out as
/// they are found). Reads the open files of `likely` first, then of every
/// process, newest first, until all are found.
fn find_holders(wanted: &mut HashSet<u32>, likely: &[u32]) -> HashMap<u32, u32> {
    let mut found = HashMap::new();
    let mut search = |pid: u32| -> bool {
        // Not ours to read, or gone.
        let Ok(files) = fs::read_dir(format!("/proc/{pid}/fd")) else {
            return !wanted.is_empty();
        };
        for file in files.flatten() {
            if let Ok(target) = fs::read_link(file.path())
                && let Some(inode) = target.to_str().and_then(socket_inode)
                && wanted.remove(&inode)
            {
                found.insert(inode, pid);
                if wanted.is_empty() {
                    return false;
                }
            }
        }
        true
    };
    if !likely.iter().all(|&pid| search(pid)) {
        return found;
    }
    let mut pids: Vec<u32> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| !likely.contains(pid))
        .collect();
    pids.sort_unstable_by(|a, b| b.cmp(a));
    pids.into_iter().all(search);
    found
}

/// "socket:[12345]"
fn socket_inode(target: &str) -> Option<u32> {
    target
        .strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::super::sockdiag::TcpInfo;
    use super::*;

    const BROWSER: u32 = 100;

    fn socket(cookie: u64, received: u64, sent: u64) -> Socket {
        Socket {
            cookie,
            transport: Transport::Tcp,
            local: "192.168.0.2".parse().unwrap(),
            local_port: 40_000 + cookie as u16,
            remote: "192.0.2.1".parse().unwrap(),
            remote_port: 443,
            uid: 1000,
            inode: cookie as u32,
            tcp: Some(TcpInfo {
                received,
                sent,
                rtt_us: 20_000,
            }),
        }
    }

    fn identity(pid: u32) -> Option<Identity> {
        Some(Identity {
            process: format!("p{pid}"),
            key: if pid == BROWSER {
                "desktop:browser".into()
            } else {
                format!("process:p{pid}")
            },
            name: format!("P{pid}"),
            kind: OwnerKind::App,
            icon: None,
        })
    }

    /// Looks at the given sockets, all held by the browser.
    fn look(tracker: &mut Tracker, ended: Vec<Socket>, live: Vec<Socket>, elapsed: Option<f64>) {
        look_with(
            tracker,
            ended,
            live,
            elapsed,
            Counters::default(),
            |inodes| inodes.iter().map(|&inode| (inode, BROWSER)).collect(),
        );
    }

    fn look_with(
        tracker: &mut Tracker,
        ended: Vec<Socket>,
        live: Vec<Socket>,
        elapsed: Option<f64>,
        carried: Counters,
        holders: impl Fn(&HashSet<u32>) -> HashMap<u32, u32>,
    ) {
        tracker.update(
            Look {
                ended,
                live,
                listening: HashSet::from([40_009]),
                carried,
                elapsed,
            },
            |s| (s.uid != 1000).then(|| Identity::user(s.uid, &mut Users::default())),
            |wanted, _| holders(wanted),
            identity,
        );
    }

    fn totals(tracker: &Tracker, key: &str) -> (u64, u64) {
        tracker
            .owners
            .get(key)
            .map_or((0, 0), |o| (o.traffic.rx_total, o.traffic.tx_total))
    }

    #[test]
    fn credits_what_was_carried_since_the_last_look() {
        let mut tracker = Tracker::default();
        look(&mut tracker, vec![], vec![socket(1, 1_000_000, 500)], None);
        // From before we started looking.
        assert_eq!(totals(&tracker, "desktop:browser"), (0, 0));

        // The old one goes on, and a new one counts from its beginning.
        let live = vec![socket(1, 1_004_000, 700), socket(2, 600, 50)];
        look(&mut tracker, vec![], live, Some(2.0));
        assert_eq!(totals(&tracker, "desktop:browser"), (4600, 250));
        let browser = &tracker.owners["desktop:browser"].traffic;
        assert_eq!((browser.rx_rate, browser.tx_rate), (2300, 125));
        let process = tracker.processes[&BROWSER].traffic;
        assert_eq!((process.rx_total, process.rx_rate), (4600, 2300));

        let listed = tracker.connections();
        let (info, stats) = listed.iter().find(|(i, _)| i.id == 1).unwrap();
        assert_eq!(info.owner, "desktop:browser");
        assert_eq!((info.pid, info.process.as_str()), (Some(BROWSER), "p100"));
        let traffic = stats.traffic.unwrap();
        assert_eq!((traffic.rx_rate, traffic.rx_total), (2000, 1_004_000));
        assert_eq!(stats.rtt_us, Some(20_000));

        // Quiet again.
        let live = vec![socket(1, 1_004_000, 700), socket(2, 600, 50)];
        look(&mut tracker, vec![], live, Some(1.0));
        assert_eq!(tracker.owners["desktop:browser"].traffic.rx_rate, 0);
    }

    #[test]
    fn counts_the_last_bytes_of_ended_connections() {
        let mut tracker = Tracker::default();
        look(&mut tracker, vec![], vec![], None);
        look(&mut tracker, vec![], vec![socket(1, 100, 10)], Some(1.0));
        // Closed: no inode or user anymore, but the final counts.
        let mut last = socket(1, 900, 30);
        last.inode = 0;
        last.uid = 0;
        look(&mut tracker, vec![last], vec![], Some(1.0));
        assert_eq!(totals(&tracker, "desktop:browser"), (900, 30));
        assert_eq!(tracker.owners["desktop:browser"].traffic.rx_rate, 800);
        assert!(tracker.connections().is_empty());
        assert_eq!(tracker.listed, 0);
    }

    #[test]
    fn waits_one_look_for_the_last_word() {
        let mut tracker = Tracker::default();
        look(&mut tracker, vec![], vec![], None);
        look(
            &mut tracker,
            vec![],
            vec![socket(1, 100, 10), socket(2, 5, 5)],
            Some(1.0),
        );
        look(&mut tracker, vec![], vec![], Some(1.0));
        // Not shown, not forgotten.
        assert!(tracker.connections().is_empty());
        look(&mut tracker, vec![socket(1, 150, 10)], vec![], Some(1.0));
        assert_eq!(totals(&tracker, "desktop:browser"), (155, 15));
        assert!(tracker.connections.is_empty());
        assert_eq!(tracker.listed, 0);
    }

    #[test]
    fn keeps_looking_for_a_process_then_gives_up() {
        let mut tracker = Tracker::default();
        let nobody = |_: &HashSet<u32>| HashMap::new();
        let none = Counters::default();
        look(&mut tracker, vec![], vec![], None);
        look_with(
            &mut tracker,
            vec![],
            vec![socket(1, 100, 1), socket(2, 10, 1)],
            Some(1.0),
            none,
            nobody,
        );
        assert_eq!(totals(&tracker, "unknown"), (0, 0));
        // Found on the second look: gets the bytes from the first one too.
        look_with(
            &mut tracker,
            vec![],
            vec![socket(1, 200, 1), socket(2, 20, 1)],
            Some(1.0),
            none,
            |_| HashMap::from([(1, BROWSER)]),
        );
        assert_eq!(totals(&tracker, "desktop:browser"), (200, 1));
        look_with(
            &mut tracker,
            vec![],
            vec![socket(1, 200, 1), socket(2, 30, 1)],
            Some(1.0),
            none,
            nobody,
        );
        assert_eq!(totals(&tracker, "unknown"), (30, 1));
        // Doesn't search again.
        look_with(
            &mut tracker,
            vec![],
            vec![socket(1, 200, 1), socket(2, 30, 1)],
            Some(1.0),
            none,
            |_| panic!("nothing left to find"),
        );
    }

    #[test]
    fn other_users_go_under_their_name() {
        let mut tracker = Tracker::default();
        look(&mut tracker, vec![], vec![], None);
        let mut service = socket(1, 100, 10);
        service.uid = 0;
        look_with(
            &mut tracker,
            vec![],
            vec![service],
            Some(1.0),
            Counters::default(),
            |_| panic!("not ours to look up"),
        );
        assert_eq!(totals(&tracker, "user:0"), (100, 10));
        assert_eq!(tracker.owners["user:0"].name, "System services");
        assert_eq!(tracker.connections()[0].0.pid, None);
    }

    #[test]
    fn the_rest_of_the_interfaces_is_other() {
        let mut tracker = Tracker::default();
        let browser = |inodes: &HashSet<u32>| inodes.iter().map(|&i| (i, BROWSER)).collect();
        let at = |received, sent| Counters { received, sent };
        look_with(&mut tracker, vec![], vec![], None, at(5000, 5000), browser);
        assert_eq!(totals(&tracker, "other"), (0, 0));
        look_with(
            &mut tracker,
            vec![],
            vec![socket(1, 1000, 100)],
            Some(1.0),
            at(9000, 5150),
            browser,
        );
        assert_eq!(totals(&tracker, "other"), (3000, 50));
        assert_eq!(tracker.owners["other"].traffic.rx_rate, 3000);
        // Counted on the connection just before the interface saw it.
        look_with(
            &mut tracker,
            vec![],
            vec![socket(1, 2000, 100)],
            Some(1.0),
            at(9400, 5150),
            browser,
        );
        assert_eq!(totals(&tracker, "other"), (3000, 50));
        look_with(
            &mut tracker,
            vec![],
            vec![socket(1, 2000, 100)],
            Some(1.0),
            at(10_100, 5150),
            browser,
        );
        assert_eq!(totals(&tracker, "other"), (3100, 50));
        // An interface that starts over is no traffic.
        look_with(
            &mut tracker,
            vec![],
            vec![socket(1, 2000, 100)],
            Some(1.0),
            at(0, 0),
            browser,
        );
        assert_eq!(totals(&tracker, "other"), (3100, 50));
    }

    #[test]
    fn udp_comes_and_goes_without_numbers() {
        let mut tracker = Tracker::default();
        look(&mut tracker, vec![], vec![], None);
        let quic = Socket {
            transport: Transport::Udp,
            tcp: None,
            ..socket(9, 0, 0)
        };
        look(
            &mut tracker,
            vec![],
            vec![quic, socket(9 + 1, 1, 1)],
            Some(1.0),
        );
        let listed = tracker.connections();
        let (info, stats) = listed.iter().find(|(i, _)| i.id == 9).unwrap();
        assert_eq!(info.transport, Transport::Udp);
        assert_eq!(stats.traffic, None);
        // It has the port of a TCP listener, but that says nothing about UDP.
        assert!(!info.incoming);
        look(&mut tracker, vec![], vec![], Some(1.0));
        assert!(!tracker.knows(9));
    }

    #[test]
    fn tells_who_called() {
        let mut tracker = Tracker::default();
        look(
            &mut tracker,
            vec![],
            vec![socket(9, 1, 1), socket(3, 1, 1)],
            None,
        );
        for (info, _) in tracker.connections() {
            assert_eq!(info.incoming, info.id == 9);
        }
    }

    #[test]
    fn lists_only_so_many_but_counts_all() {
        let mut tracker = Tracker::default();
        look(&mut tracker, vec![], vec![], None);
        let many: Vec<Socket> = (1..=MAX_LISTED as u64 + 50)
            .map(|i| socket(i, 10, 0))
            .collect();
        look(&mut tracker, vec![], many, Some(1.0));
        assert_eq!(tracker.connections().len(), MAX_LISTED);
        assert_eq!(
            totals(&tracker, "desktop:browser").0,
            (MAX_LISTED as u64 + 50) * 10
        );
        look(&mut tracker, vec![], vec![], Some(1.0));
        look(&mut tracker, vec![], vec![], Some(1.0));
        assert_eq!(tracker.listed, 0);
    }

    #[test]
    fn owners_stay_bounded() {
        let mut tracker = Tracker::default();
        for pid in 0..MAX_OWNERS as u32 + 100 {
            tracker.owner(&identity(pid + 1000).unwrap());
        }
        assert!(tracker.owners.len() <= MAX_OWNERS + 1);
        assert!(tracker.owners.contains_key("unknown"));
    }

    #[test]
    fn forgets_processes_that_ended() {
        let mut tracker = Tracker::default();
        look(&mut tracker, vec![], vec![socket(1, 1, 1)], None);
        tracker.forget_processes(|_| false);
        assert!(tracker.processes.contains_key(&BROWSER));
        look(&mut tracker, vec![socket(1, 1, 1)], vec![], Some(1.0));
        tracker.forget_processes(|_| true);
        assert!(tracker.processes.contains_key(&BROWSER));
        tracker.forget_processes(|_| false);
        assert!(tracker.processes.is_empty());
    }

    #[test]
    fn finds_the_holder_of_a_socket() {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let link = fs::metadata(format!("/proc/self/fd/{}", socket.as_raw_fd())).unwrap();
        let inode = link.ino() as u32;
        // Whether it's among the likely ones or not.
        for likely in [vec![], vec![std::process::id()]] {
            let found = find_holders(&mut HashSet::from([inode]), &likely);
            assert_eq!(found.get(&inode), Some(&std::process::id()));
        }
        assert_eq!(socket_inode("socket:[123]"), Some(123));
        assert_eq!(socket_inode("pipe:[123]"), None);
        assert_eq!(socket_inode("/home/x"), None);
    }

    /// `cargo test -p plusysmond --release live_network -- --ignored --nocapture`
    /// shows this machine's traffic, and what looking at it costs.
    #[test]
    #[ignore]
    fn live_network() {
        let mut processes = super::super::process::ProcessCollector::new(Default::default());
        let mut collector = NetworkCollector::new();
        for _ in 0..8 {
            let start = Instant::now();
            collector.sample(|pid| processes.identify(pid));
            println!("took {:?} {}", start.elapsed(), collector.problem());
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        for owner in collector.owners() {
            println!("{:<28} {:<24} {:?}", owner.key, owner.name, owner.traffic);
        }
        for (info, stats) in collector.connections() {
            println!(
                "{:?} {:<20} {:?} {}:{} -> {}:{} {:?} rtt {:?}",
                info.transport,
                info.owner,
                info.pid,
                info.local,
                info.local_port,
                info.remote,
                info.remote_port,
                stats.traffic,
                stats.rtt_us
            );
        }
    }

    /// Downloads 20 MB with curl, slowly enough to be seen, and compares what
    /// was counted for it, closing included.
    #[test]
    #[ignore]
    fn live_download() {
        const BYTES: u64 = 20_000_000;
        let mut processes = super::super::process::ProcessCollector::new(Default::default());
        let mut collector = NetworkCollector::new();
        collector.sample(|pid| processes.identify(pid));
        let mut curl = std::process::Command::new("curl")
            .args(["-sf", "--limit-rate", "4M", "-o", "/dev/null"])
            .arg(format!("https://speed.cloudflare.com/__down?bytes={BYTES}"))
            .spawn()
            .unwrap();
        while curl.try_wait().unwrap().is_none() {
            std::thread::sleep(std::time::Duration::from_secs(1));
            collector.sample(|pid| processes.identify(pid));
        }
        assert!(curl.wait().unwrap().success());
        std::thread::sleep(std::time::Duration::from_secs(1));
        collector.sample(|pid| processes.identify(pid));
        let owners: Vec<_> = collector.owners().collect();
        let curl = owners.iter().find(|o| o.name == "curl").unwrap();
        println!("{:?} of {BYTES}", curl.traffic);
        // TLS adds a little.
        assert!((BYTES..BYTES + BYTES / 50).contains(&curl.traffic.rx_total));
    }
}
