//! Network traffic: the machine's interfaces (in every sample), and who talks
//! to whom, for clients that subscribe to it.
//!
//! The kernel counts the bytes of every TCP connection, so those are exact
//! (payload, without headers and retransmissions). It counts nothing for a
//! UDP socket: UDP connections are listed without numbers, and their traffic
//! ends up under [`OwnerKind::Other`].

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

/// Bytes per second and bytes counted, received and sent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Traffic {
    pub rx_rate: u64,
    pub tx_rate: u64,
    pub rx_total: u64,
    pub tx_total: u64,
}

/// The machine's traffic with the outside, headers included.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSample {
    /// All of `interfaces` together; totals are since boot.
    pub traffic: Traffic,
    /// The interfaces that lead out of the machine. Tunnels, bridges and the
    /// like are left out: what they carry passes through one of these too.
    pub interfaces: Vec<InterfaceSample>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterfaceSample {
    pub name: String,
    pub traffic: Traffic,
}

/// Changes since the previous update. Apply `removed`, then `added`, then `stats`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkUpdate {
    /// Drop everything known so far before applying this update.
    pub full: bool,
    /// Connection IDs.
    pub removed: Vec<u64>,
    pub added: Vec<ConnectionInfo>,
    /// Only connections whose numbers changed (all of them for added ones).
    pub stats: Vec<ConnectionStats>,
    /// Only owners that changed. They are never removed: their totals stay.
    pub owners: Vec<Owner>,
    /// When the totals of `owners` start, ms since the Unix epoch.
    pub since_ms: u64,
    /// Roughly where the machine is, when its time zone tells.
    pub location: Option<Location>,
    /// Connections beyond as many as are listed; owners include their traffic.
    pub unlisted: u32,
    /// Why there are no connections to show; empty when all is well.
    pub problem: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Transport {
    Tcp,
    Udp,
}

/// What doesn't change over a connection's lifetime. Connections within the
/// machine aren't reported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionInfo {
    /// The kernel's socket cookie, never reused while the machine is up.
    pub id: u64,
    pub transport: Transport,
    pub local: IpAddr,
    pub local_port: u16,
    pub remote: IpAddr,
    pub remote_port: u16,
    /// The other side opened it: it leads to a port this machine listens on.
    pub incoming: bool,
    /// [`Owner::key`]
    pub owner: String,
    /// The process holding the socket; unknown for other users' processes.
    pub pid: Option<u32>,
    pub process: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionStats {
    pub id: u64,
    /// Totals are since the connection was opened. `None` for UDP.
    pub traffic: Option<Traffic>,
    /// Smoothed round-trip time in microseconds.
    pub rtt_us: Option<u32>,
}

/// Who traffic belongs to: an app, or what is left when there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Owner {
    /// An [`AppInfo::id`](crate::AppInfo::id), `process:<name>`, `user:<uid>`,
    /// `unknown` or `other`.
    pub key: String,
    pub name: String,
    pub kind: OwnerKind,
    /// Asset key, see [`ClientMsg::Asset`](crate::ClientMsg::Asset).
    pub icon: Option<String>,
    /// Totals are since [`NetworkUpdate::since_ms`], ended connections included.
    pub traffic: Traffic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OwnerKind {
    App,
    Game,
    /// A process that belongs to no app.
    Process,
    /// Another user's processes, which the daemon may not look into.
    User,
    /// Connections that couldn't be matched to a process.
    Unknown,
    /// What the interfaces carried beyond all of the above: UDP (QUIC, calls,
    /// games, VPNs), headers, connections too short to be seen.
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Location {
    /// "Warsaw"
    pub name: String,
    /// Degrees, north and east positive.
    pub latitude: f64,
    pub longitude: f64,
}
