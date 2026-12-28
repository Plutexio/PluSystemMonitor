//! What clients know of the processes and connections, and the deltas that
//! keep them in sync.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use plusysmon_protocol::network::{
    ConnectionInfo, ConnectionStats, Location, NetworkUpdate, Owner,
};
use plusysmon_protocol::{AppInfo, ProcessInfo, ProcessStats, ProcessUpdate};
use tokio::sync::broadcast;

use crate::collect::NetworkState;

/// Things by key: what doesn't change about each, and its numbers.
struct Rows<K, I, S>(HashMap<K, (I, S)>);

impl<K, I, S> Default for Rows<K, I, S> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

struct Changes<K, I, S> {
    removed: Vec<K>,
    added: Vec<I>,
    stats: Vec<S>,
}

impl<K: Copy + Eq + Hash, I: Clone + PartialEq, S: Clone + PartialEq> Rows<K, I, S> {
    /// Replaces the rows with `current` and returns what changed.
    fn update(&mut self, current: Vec<(I, S)>, key: impl Fn(&I) -> K) -> Changes<K, I, S> {
        let mut changes = Changes {
            removed: Vec::new(),
            added: Vec::new(),
            stats: Vec::new(),
        };
        let mut next = HashMap::with_capacity(current.len());
        for (info, stats) in current {
            let key = key(&info);
            match self.0.remove(&key) {
                Some((old_info, old_stats)) if old_info == info => {
                    if old_stats != stats {
                        changes.stats.push(stats.clone());
                    }
                }
                // Same key but another thing (a reused PID, or exec): replace it.
                Some(_) => {
                    changes.removed.push(key);
                    changes.added.push(info.clone());
                    changes.stats.push(stats.clone());
                }
                None => {
                    changes.added.push(info.clone());
                    changes.stats.push(stats.clone());
                }
            }
            next.insert(key, (info, stats));
        }
        changes.removed.extend(self.0.keys());
        self.0 = next;
        changes
    }

    fn snapshot(&self) -> (Vec<I>, Vec<S>) {
        self.0.values().cloned().unzip()
    }
}

/// A table clients can follow: a snapshot first, then updates.
pub trait Table: Default {
    type Update;

    /// Everything, for a client that just subscribed.
    fn snapshot(&self) -> Self::Update;
}

#[derive(Default)]
pub struct ProcessTable {
    processes: Rows<u32, ProcessInfo, ProcessStats>,
    apps: HashMap<String, AppInfo>,
}

impl ProcessTable {
    /// Replaces the table with `current` and returns what changed. `new_apps`
    /// describes apps that `current` references for the first time.
    pub fn update(
        &mut self,
        current: Vec<(ProcessInfo, ProcessStats)>,
        new_apps: Vec<AppInfo>,
    ) -> ProcessUpdate {
        for app in &new_apps {
            self.apps.insert(app.id.clone(), app.clone());
        }
        let changes = self.processes.update(current, |info| info.pid);
        ProcessUpdate {
            full: false,
            removed: changes.removed,
            added: changes.added,
            stats: changes.stats,
            apps: new_apps,
        }
    }
}

impl Table for ProcessTable {
    type Update = ProcessUpdate;

    fn snapshot(&self) -> ProcessUpdate {
        let (added, stats) = self.processes.snapshot();
        ProcessUpdate {
            full: true,
            removed: Vec::new(),
            added,
            stats,
            apps: self.apps.values().cloned().collect(),
        }
    }
}

#[derive(Default)]
pub struct NetworkTable {
    connections: Rows<u64, ConnectionInfo, ConnectionStats>,
    owners: HashMap<String, Owner>,
    since_ms: u64,
    unlisted: u32,
    problem: String,
    pub location: Option<Location>,
}

impl NetworkTable {
    pub fn update(&mut self, state: NetworkState) -> NetworkUpdate {
        let changes = self.connections.update(state.connections, |info| info.id);
        let mut owners = Vec::new();
        for owner in state.owners {
            if self.owners.get(&owner.key) != Some(&owner) {
                self.owners.insert(owner.key.clone(), owner.clone());
                owners.push(owner);
            }
        }
        self.since_ms = state.since_ms;
        self.unlisted = state.unlisted;
        self.problem = state.problem;
        NetworkUpdate {
            full: false,
            removed: changes.removed,
            added: changes.added,
            stats: changes.stats,
            owners,
            since_ms: self.since_ms,
            unlisted: self.unlisted,
            location: self.location.clone(),
            problem: self.problem.clone(),
        }
    }
}

impl Table for NetworkTable {
    type Update = NetworkUpdate;

    fn snapshot(&self) -> NetworkUpdate {
        let (added, stats) = self.connections.snapshot();
        NetworkUpdate {
            full: true,
            removed: Vec::new(),
            added,
            stats,
            owners: self.owners.values().cloned().collect(),
            since_ms: self.since_ms,
            unlisted: self.unlisted,
            location: self.location.clone(),
            problem: self.problem.clone(),
        }
    }
}

pub fn is_empty(update: &ProcessUpdate) -> bool {
    !update.full
        && update.removed.is_empty()
        && update.added.is_empty()
        && update.stats.is_empty()
        && update.apps.is_empty()
}

/// A table with its followers. It is only kept while there are any.
pub struct Feed<T: Table> {
    /// Holding this lock while changing the table *and* broadcasting (and
    /// while subscribing *and* snapshotting) guarantees new clients see every
    /// update exactly once.
    table: Mutex<T>,
    updates: broadcast::Sender<Arc<T::Update>>,
    followers: Arc<AtomicUsize>,
}

impl<T: Table> Default for Feed<T> {
    fn default() -> Self {
        Self {
            table: Mutex::default(),
            updates: broadcast::channel(16).0,
            followers: Arc::default(),
        }
    }
}

impl<T: Table> Feed<T> {
    pub fn is_followed(&self) -> bool {
        self.followers.load(Ordering::Relaxed) > 0
    }

    /// Changes the table and sends followers the update `change` returns, if any.
    pub fn publish(&self, change: impl FnOnce(&mut T) -> Option<T::Update>) {
        let mut table = self.table.lock().unwrap();
        if let Some(update) = change(&mut table) {
            // Err only means nobody is subscribed right now.
            let _ = self.updates.send(Arc::new(update));
        }
    }

    pub fn clear(&self) {
        *self.table.lock().unwrap() = T::default();
    }

    pub fn subscribe(&self) -> (Subscription<T::Update>, T::Update) {
        self.followers.fetch_add(1, Ordering::Relaxed);
        let table = self.table.lock().unwrap();
        let subscription = Subscription {
            updates: self.updates.subscribe(),
            followers: self.followers.clone(),
        };
        (subscription, table.snapshot())
    }
}

/// A client's place in a feed. Dropping it (unsubscribe or disconnect,
/// however that happens) releases its claim on the sampler.
pub struct Subscription<U> {
    pub updates: broadcast::Receiver<Arc<U>>,
    followers: Arc<AtomicUsize>,
}

impl<U> Drop for Subscription<U> {
    fn drop(&mut self) {
        self.followers.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, name: &str, cpu: f32) -> (ProcessInfo, ProcessStats) {
        let info = ProcessInfo {
            pid,
            ppid: 1,
            name: name.to_owned(),
            command: String::new(),
            uid: 1000,
            user: "me".to_owned(),
            started_ms: 1,
            kernel_thread: false,
            app: None,
        };
        let stats = ProcessStats {
            pid,
            cpu,
            memory: 0,
            read_rate: None,
            write_rate: None,
            threads: 1,
            state: 'S',
            nice: 0,
            gpu: None,
            gpu_memory: None,
            cpu_time_ms: 0,
            children_cpu_time_ms: 0,
            network: None,
        };
        (info, stats)
    }

    #[test]
    fn sends_only_differences() {
        let mut table = ProcessTable::default();
        let first = table.update(
            vec![process(10, "a", 0.0), process(11, "b", 0.0)],
            Vec::new(),
        );
        assert_eq!(first.added.len(), 2);
        assert_eq!(first.stats.len(), 2);

        let second = table.update(
            vec![process(10, "a", 0.0), process(11, "b", 5.0)],
            Vec::new(),
        );
        assert!(second.added.is_empty() && second.removed.is_empty());
        assert_eq!(second.stats.len(), 1);
        assert_eq!(second.stats[0].pid, 11);

        let third = table.update(vec![process(11, "b", 5.0)], Vec::new());
        assert_eq!(third.removed, [10]);
        assert!(third.stats.is_empty());

        assert!(is_empty(
            &table.update(vec![process(11, "b", 5.0)], Vec::new())
        ));
    }

    #[test]
    fn replaces_reused_pids() {
        let mut table = ProcessTable::default();
        table.update(vec![process(10, "old", 0.0)], Vec::new());
        let update = table.update(vec![process(10, "new", 0.0)], Vec::new());
        assert_eq!(update.removed, [10]);
        assert_eq!(update.added[0].name, "new");
    }

    #[test]
    fn snapshot_is_full() {
        let mut table = ProcessTable::default();
        table.update(vec![process(10, "a", 1.0)], Vec::new());
        let snapshot = table.snapshot();
        assert!(snapshot.full);
        assert_eq!(snapshot.added.len(), 1);
        assert_eq!(snapshot.stats.len(), 1);
    }

    fn network(rate: u64, connections: std::ops::Range<u64>) -> NetworkState {
        use plusysmon_protocol::network::{OwnerKind, Traffic, Transport};
        let traffic = Traffic {
            rx_rate: rate,
            ..Default::default()
        };
        let connection = |id| {
            let info = ConnectionInfo {
                id,
                transport: Transport::Tcp,
                local: [10, 0, 0, 1].into(),
                local_port: 1,
                remote: [192, 0, 2, 1].into(),
                remote_port: 443,
                incoming: false,
                owner: "process:a".to_owned(),
                pid: Some(1),
                process: "a".to_owned(),
            };
            let stats = ConnectionStats {
                id,
                traffic: Some(traffic),
                rtt_us: None,
            };
            (info, stats)
        };
        let owner = |key: &str, traffic| Owner {
            key: key.to_owned(),
            name: key.to_owned(),
            kind: OwnerKind::Process,
            icon: None,
            traffic,
        };
        NetworkState {
            connections: connections.map(connection).collect(),
            owners: vec![owner("a", traffic), owner("still", Traffic::default())],
            since_ms: 5,
            unlisted: 0,
            problem: String::new(),
        }
    }

    #[test]
    fn network_updates_carry_only_differences() {
        let mut table = NetworkTable::default();
        let first = table.update(network(10, 1..3));
        assert_eq!(
            (first.added.len(), first.stats.len(), first.owners.len()),
            (2, 2, 2)
        );
        let second = table.update(network(20, 2..3));
        assert_eq!(second.removed, [1]);
        assert!(second.added.is_empty());
        assert_eq!(second.stats.len(), 1);
        assert_eq!(second.owners.len(), 1);
        let snapshot = table.snapshot();
        assert!(snapshot.full);
        assert_eq!((snapshot.added.len(), snapshot.owners.len()), (1, 2));
    }

    #[test]
    fn feeds_know_their_followers() {
        let feed = Feed::<NetworkTable>::default();
        assert!(!feed.is_followed());
        let (mut subscription, snapshot) = feed.subscribe();
        assert!(snapshot.full && feed.is_followed());
        feed.publish(|table| Some(table.update(network(1, 1..2))));
        assert_eq!(subscription.updates.try_recv().unwrap().added.len(), 1);
        feed.publish(|_| None);
        assert!(subscription.updates.try_recv().is_err());
        assert_eq!(feed.subscribe().1.added.len(), 1);
        drop(subscription);
        assert!(!feed.is_followed());
        feed.clear();
        assert!(feed.subscribe().1.added.is_empty());
    }
}
