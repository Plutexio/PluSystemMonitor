//! The frontend's copy of the daemon's connections and their owners, with
//! where each connection leads, and the views of it the Network page shows:
//! rows for its lists, and spots for its map.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};

use plusysmon_protocol::network::{
    ConnectionInfo, ConnectionStats, Location, NetworkUpdate, Owner, OwnerKind, Traffic, Transport,
};
use serde_json::{Value, json};

use crate::geo::{self, Found, Geo};

/// Points kept of every owner's rates, like `metrics` keeps of its sources.
const HISTORY_POINTS: usize = 120;

/// The spot of everything on the local network, which is where the machine is.
const LOCAL: &str = "local";
/// Out on the internet, but nobody knows where.
const NOWHERE: &str = "nowhere";

struct Connection {
    info: ConnectionInfo,
    traffic: Option<Traffic>,
    rtt_us: Option<u32>,
    found: Found,
    /// [`Self::found`]'s place key, `LOCAL` or `NOWHERE`.
    place: String,
}

impl Connection {
    fn new(info: ConnectionInfo, geo: &Geo) -> Self {
        let mut connection = Self {
            info,
            traffic: None,
            rtt_us: None,
            found: Found::default(),
            place: String::new(),
        };
        connection.locate(geo);
        connection
    }

    fn locate(&mut self, geo: &Geo) {
        self.found = geo.find(self.info.remote);
        self.place = match &self.found.place {
            Some(place) => place.key.clone(),
            None if geo::is_private(self.info.remote) => LOCAL.to_owned(),
            None => NOWHERE.to_owned(),
        };
    }

    fn place_name(&self) -> String {
        match &self.found.place {
            Some(place) if place.city.is_empty() => place.country.clone(),
            Some(place) => format!("{}, {}", place.city, place.country),
            None if self.place == LOCAL => "Local network".to_owned(),
            None => "Unknown location".to_owned(),
        }
    }

    /// What to call the other side: its network, or its address.
    fn remote_name(&self) -> String {
        if self.found.network.is_empty() {
            self.info.remote.to_string()
        } else {
            self.found.network.clone()
        }
    }

    fn matches(&self, filter: &str, owner_name: &str) -> bool {
        self.info.remote.to_string().contains(filter)
            || self.info.remote_port.to_string() == filter
            || [
                &self.info.process,
                &self.found.network,
                &self.place_name(),
                owner_name,
            ]
            .iter()
            .any(|text| text.to_lowercase().contains(filter))
    }
}

struct Known {
    owner: Owner,
    received: VecDeque<f64>,
    sent: VecDeque<f64>,
}

#[derive(Default)]
pub struct NetworkTable {
    connections: HashMap<u64, Connection>,
    owners: HashMap<String, Known>,
    since_ms: u64,
    unlisted: u32,
    location: Option<Location>,
    problem: String,
    /// Where the user said the machine is.
    home: Option<(f64, f64)>,
}

/// One line of a list: an owner or a connection. Numbers that aren't known
/// are negative.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The owner's key or the connection's ID.
    pub key: String,
    /// app, game, process, user, unknown, other or connection.
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    /// Asset key.
    pub icon: Option<String>,
    pub owner: String,
    pub pid: i32,
    pub place: String,
    pub place_name: String,
    pub protocol: &'static str,
    pub connections: i32,
    pub rtt_ms: f64,
    pub download: f64,
    pub upload: f64,
    pub received: f64,
    pub sent: f64,
}

pub struct Query<'a> {
    /// Connections rather than owners.
    pub connections: bool,
    /// One of name, place, connections, rtt, download, upload, received, sent.
    pub sort: &'a str,
    pub descending: bool,
    pub filter: &'a str,
    /// Only this owner's, or only what leads to this place; empty is all.
    pub owner: &'a str,
    pub place: &'a str,
}

impl NetworkTable {
    pub fn apply(&mut self, update: NetworkUpdate, geo: &Geo) {
        if update.full {
            self.clear();
        }
        for id in update.removed {
            self.connections.remove(&id);
        }
        for info in update.added {
            self.connections.insert(info.id, Connection::new(info, geo));
        }
        for ConnectionStats {
            id,
            traffic,
            rtt_us,
        } in update.stats
        {
            if let Some(connection) = self.connections.get_mut(&id) {
                connection.traffic = traffic;
                connection.rtt_us = rtt_us;
            }
        }
        for owner in update.owners {
            match self.owners.get_mut(&owner.key) {
                Some(known) => known.owner = owner,
                None => {
                    let known = Known {
                        owner: owner.clone(),
                        received: VecDeque::new(),
                        sent: VecDeque::new(),
                    };
                    self.owners.insert(owner.key, known);
                }
            }
        }
        // A snapshot is the state between two updates, not a point in time.
        if !update.full {
            for known in self.owners.values_mut() {
                push(&mut known.received, known.owner.traffic.rx_rate);
                push(&mut known.sent, known.owner.traffic.tx_rate);
            }
        }
        self.since_ms = update.since_ms;
        self.unlisted = update.unlisted;
        self.location = update.location;
        self.problem = update.problem;
    }

    pub fn clear(&mut self) {
        *self = Self {
            home: self.home,
            ..Default::default()
        };
    }

    /// Looks every address up again, after the city database came or went.
    pub fn relocate(&mut self, geo: &Geo) {
        for connection in self.connections.values_mut() {
            connection.locate(geo);
        }
    }

    pub fn set_home(&mut self, home: Option<(f64, f64)>) {
        self.home = home;
    }

    pub fn problem(&self) -> &str {
        &self.problem
    }

    /// Icons of the owners, to fetch.
    pub fn icons(&self) -> impl Iterator<Item = &String> {
        self.owners.values().filter_map(|k| k.owner.icon.as_ref())
    }

    fn owner_name(&self, key: &str) -> &str {
        self.owners.get(key).map_or("", |k| &k.owner.name)
    }

    fn selected<'a>(
        &'a self,
        owner: &'a str,
        place: &'a str,
    ) -> impl Iterator<Item = &'a Connection> {
        self.connections.values().filter(move |c| {
            (owner.is_empty() || c.info.owner == owner) && (place.is_empty() || c.place == place)
        })
    }

    pub fn rows(&self, query: &Query) -> Vec<Row> {
        let filter = query.filter.trim().to_lowercase();
        let mut rows = if query.connections {
            self.selected(query.owner, query.place)
                .filter(|c| filter.is_empty() || c.matches(&filter, self.owner_name(&c.info.owner)))
                .map(|c| self.connection_row(c))
                .collect()
        } else {
            self.owner_rows(query, &filter)
        };
        rows.sort_by(|a, b| {
            let by_key = compare(a, b, query.sort);
            let by_key = if query.descending {
                by_key.reverse()
            } else {
                by_key
            };
            // The busiest so far, then the key, so idle rows keep their places.
            by_key
                .then_with(|| (b.received + b.sent).total_cmp(&(a.received + a.sent)))
                .then_with(|| a.key.cmp(&b.key))
        });
        rows
    }

    fn owner_rows(&self, query: &Query, filter: &str) -> Vec<Row> {
        let mut by_owner: HashMap<&str, Vec<&Connection>> = HashMap::new();
        for connection in self.selected(query.owner, query.place) {
            by_owner
                .entry(&connection.info.owner)
                .or_default()
                .push(connection);
        }
        self.owners
            .values()
            .filter(|k| query.owner.is_empty() || k.owner.key == query.owner)
            .filter_map(|Known { owner, .. }| {
                let connections = by_owner
                    .get(owner.key.as_str())
                    .map_or(&[][..], Vec::as_slice);
                // For one place, what the connections there carry.
                let traffic = if query.place.is_empty() {
                    owner.traffic
                } else {
                    sum(connections.iter().copied())
                };
                let idle = traffic == Traffic::default() && connections.is_empty();
                if idle || (!query.place.is_empty() && connections.is_empty()) {
                    return None;
                }
                let detail = self.owner_detail(owner, connections);
                if !filter.is_empty()
                    && !owner.name.to_lowercase().contains(filter)
                    && !connections.iter().any(|c| c.matches(filter, ""))
                {
                    return None;
                }
                Some(Row {
                    key: owner.key.clone(),
                    kind: kind_name(owner.kind),
                    title: owner.name.clone(),
                    detail,
                    icon: owner.icon.clone(),
                    owner: owner.key.clone(),
                    pid: -1,
                    place: String::new(),
                    place_name: String::new(),
                    protocol: "",
                    connections: connections.len() as i32,
                    rtt_ms: -1.0,
                    download: traffic.rx_rate as f64,
                    upload: traffic.tx_rate as f64,
                    received: traffic.rx_total as f64,
                    sent: traffic.tx_total as f64,
                })
            })
            .collect()
    }

    /// The line under an owner's name: whom it talks to, or what it is.
    fn owner_detail(&self, owner: &Owner, connections: &[&Connection]) -> String {
        if owner.kind == OwnerKind::Other {
            // The kernel doesn't count UDP, but who has some open is known.
            let mut names: Vec<&str> = self
                .connections
                .values()
                .filter(|c| c.info.transport == Transport::Udp && c.place != LOCAL)
                .map(|c| self.owner_name(&c.info.owner))
                .filter(|name| !name.is_empty())
                .collect();
            names.sort_unstable();
            names.dedup();
            return if names.is_empty() {
                "UDP, short connections and protocol overhead".to_owned()
            } else {
                format!(
                    "UDP and QUIC, open in {}; protocol overhead",
                    names.join(", ")
                )
            };
        }
        if connections.is_empty() {
            return "No open connections".to_owned();
        }
        let mut names: HashMap<String, (u64, usize)> = HashMap::new();
        for connection in connections {
            let entry = names.entry(match connection.place.as_str() {
                LOCAL => "Local network".to_owned(),
                _ => connection.remote_name(),
            });
            let entry = entry.or_default();
            entry.0 += connection.traffic.map_or(0, |t| t.rx_total + t.tx_total);
            entry.1 += 1;
        }
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let names: Vec<String> = names.into_iter().map(|(name, _)| name).collect();
        list(&names, 3)
    }

    fn connection_row(&self, c: &Connection) -> Row {
        let number =
            |value: fn(&Traffic) -> u64| c.traffic.as_ref().map_or(-1.0, |t| value(t) as f64);
        let owner = self.owners.get(&c.info.owner).map(|k| &k.owner);
        Row {
            key: c.info.id.to_string(),
            kind: "connection",
            title: c.remote_name(),
            detail: socket_name(&c.info),
            icon: owner.and_then(|o| o.icon.clone()),
            owner: c.info.owner.clone(),
            pid: c.info.pid.map_or(-1, |pid| pid as i32),
            place: c.place.clone(),
            place_name: c.place_name(),
            protocol: protocol(&c.info),
            connections: 1,
            rtt_ms: c.rtt_us.map_or(-1.0, |rtt| f64::from(rtt) / 1000.0),
            download: number(|t| t.rx_rate),
            upload: number(|t| t.tx_rate),
            received: number(|t| t.rx_total),
            sent: number(|t| t.tx_total),
        }
    }

    /// `{ home: { x, y, name, known }, places: [{ key, x, y, name, … }],
    /// countries: { code: share } }`, of one owner's connections or all.
    pub fn map(&self, owner: &str) -> Value {
        let home = self.home();
        let mut places: HashMap<&str, Vec<&Connection>> = HashMap::new();
        for connection in self.selected(owner, "") {
            places
                .entry(&connection.place)
                .or_default()
                .push(connection);
        }
        let mut countries: HashMap<&str, u64> = HashMap::new();
        let mut spots: Vec<(String, Value)> = Vec::new();
        let mut nowhere = 0;
        for (key, mut connections) in places {
            // A city's position is that of its oldest connection, so it stays put.
            connections.sort_unstable_by_key(|c| c.info.id);
            let position = match &connections[0].found.place {
                Some(place) => Some((place.latitude, place.longitude)),
                None if key == LOCAL => home.as_ref().map(|h| (h.latitude, h.longitude)),
                None => None,
            };
            let traffic = sum(connections.iter().copied());
            let code = connections[0]
                .found
                .place
                .as_ref()
                .map_or("", |p| &p.country_code);
            if !code.is_empty() {
                *countries.entry(code).or_default() += traffic.rx_total + traffic.tx_total;
            }
            let Some((latitude, longitude)) = position else {
                nowhere += connections.len();
                continue;
            };
            let (x, y) = geo::project(latitude, longitude);
            let names = |name: &dyn Fn(&Connection) -> String| {
                let mut names: Vec<String> = connections
                    .iter()
                    .map(|c| name(c))
                    .filter(|n| !n.is_empty())
                    .collect();
                names.sort_unstable();
                names.dedup();
                list(&names, 4)
            };
            let fastest = connections.iter().filter_map(|c| c.rtt_us).min();
            let spot = json!({
                "key": key,
                "local": key == LOCAL,
                "x": x,
                "y": y,
                "name": connections[0].place_name(),
                "country": code,
                "connections": connections.len(),
                // Only UDP goes there: no telling how much.
                "uncounted": connections.iter().all(|c| c.traffic.is_none()),
                "owners": names(&|c| self.owner_name(&c.info.owner).to_owned()),
                "networks": names(&|c| c.found.network.clone()),
                "rtt": fastest.map(|rtt| f64::from(rtt) / 1000.0),
                "download": traffic.rx_rate,
                "upload": traffic.tx_rate,
                "received": traffic.rx_total,
                "sent": traffic.tx_total,
            });
            spots.push((key.to_owned(), spot));
        }
        // QML keeps its items by key; an order of its own keeps them still.
        spots.sort_by(|a, b| a.0.cmp(&b.0));
        let most = countries.values().copied().max().unwrap_or(0).max(1) as f64;
        let countries: HashMap<&str, f64> = countries
            .into_iter()
            // A gigabyte here mustn't hide a megabyte there.
            .map(|(code, bytes)| (code, (bytes as f64 + 1.0).ln() / (most + 1.0).ln()))
            .collect();
        json!({
            "home": home.map(|h| {
                let (x, y) = geo::project(h.latitude, h.longitude);
                json!({ "x": x, "y": y, "name": h.name, "chosen": self.home.is_some() })
            }),
            "places": spots.into_iter().map(|(_, spot)| spot).collect::<Vec<_>>(),
            "countries": countries,
            "nowhere": nowhere,
        })
    }

    /// Where the machine is: as the user says, else by its time zone, else
    /// by the public address it has, as servers do.
    fn home(&self) -> Option<Location> {
        if let Some((latitude, longitude)) = self.home {
            return Some(Location {
                name: String::new(),
                latitude,
                longitude,
            });
        }
        if let Some(location) = &self.location {
            return Some(location.clone());
        }
        let locals: HashSet<_> = self.connections.values().map(|c| c.info.local).collect();
        let place = locals
            .into_iter()
            .filter(|ip| !geo::is_private(*ip))
            // Any will do, but always the same.
            .min()
            .and_then(|ip| geo::shared().find(ip).place)?;
        Some(Location {
            name: if place.city.is_empty() {
                place.country
            } else {
                place.city
            },
            latitude: place.latitude,
            longitude: place.longitude,
        })
    }

    /// What the inspector shows of an owner or, without one, of a place:
    /// `{ title, kind, … }`. `None` when there's nothing left of it.
    pub fn details(&self, owner: &str, place: &str) -> Option<Value> {
        let connections: Vec<&Connection> = self.selected(owner, place).collect();
        let networks: HashSet<&str> = connections
            .iter()
            .map(|c| c.found.network.as_str())
            .filter(|n| !n.is_empty())
            .collect();
        let countries: HashSet<&str> = connections
            .iter()
            .filter_map(|c| Some(c.found.place.as_ref()?.country_code.as_str()))
            .collect();
        let fastest = connections.iter().filter_map(|c| c.rtt_us).min();
        let mut details = json!({
            "connections": connections.len(),
            "networks": networks.len(),
            "countries": countries.len(),
            "rtt": fastest.map(|rtt| f64::from(rtt) / 1000.0),
            "sinceMs": self.since_ms,
        });
        let (title, kind, detail, icon, traffic, history) = if owner.is_empty() {
            let first = connections.first()?;
            let owners: HashSet<&str> = connections.iter().map(|c| c.info.owner.as_str()).collect();
            let detail = format!(
                "{} {}",
                owners.len(),
                if owners.len() == 1 { "app" } else { "apps" }
            );
            let traffic = sum(connections.iter().copied());
            (first.place_name(), "place", detail, None, traffic, None)
        } else {
            let known = self.owners.get(owner)?;
            let detail = match known.owner.kind {
                OwnerKind::App => "Application",
                OwnerKind::Game => "Game",
                OwnerKind::Process => "Background process",
                OwnerKind::User => "Another user's processes",
                OwnerKind::Unknown => "Connections nobody could be found for",
                OwnerKind::Other => "Traffic of no connection the kernel counts",
            };
            (
                known.owner.name.clone(),
                kind_name(known.owner.kind),
                detail.to_owned(),
                known.owner.icon.clone(),
                known.owner.traffic,
                Some((&known.received, &known.sent)),
            )
        };
        let extra = json!({
            "title": title,
            "kind": kind,
            "detail": detail,
            "icon": icon,
            "download": traffic.rx_rate,
            "upload": traffic.tx_rate,
            "received": traffic.rx_total,
            "sent": traffic.tx_total,
            "downloadHistory": history.map(|h| h.0),
            "uploadHistory": history.map(|h| h.1),
        });
        details.as_object_mut()?.extend(extra.as_object()?.clone());
        Some(details)
    }

    /// `{ connections, countries, sinceMs, unlisted }`: the page's summary.
    pub fn summary(&self) -> Value {
        let countries: HashSet<&str> = self
            .connections
            .values()
            .filter_map(|c| Some(c.found.place.as_ref()?.country_code.as_str()))
            .collect();
        let mut received = 0;
        let mut sent = 0;
        for known in self.owners.values() {
            received += known.owner.traffic.rx_total;
            sent += known.owner.traffic.tx_total;
        }
        json!({
            "connections": self.connections.len() + self.unlisted as usize,
            "countries": countries.len(),
            "sinceMs": self.since_ms,
            "unlisted": self.unlisted,
            "received": received,
            "sent": sent,
        })
    }
}

fn push(history: &mut VecDeque<f64>, rate: u64) {
    if history.len() == HISTORY_POINTS {
        history.pop_front();
    }
    history.push_back(rate as f64);
}

fn sum<'a>(connections: impl Iterator<Item = &'a Connection>) -> Traffic {
    connections
        .filter_map(|c| c.traffic)
        .fold(Traffic::default(), |a, b| Traffic {
            rx_rate: a.rx_rate + b.rx_rate,
            tx_rate: a.tx_rate + b.tx_rate,
            rx_total: a.rx_total + b.rx_total,
            tx_total: a.tx_total + b.tx_total,
        })
}

/// "a, b, c and 2 more"
fn list(names: &[String], most: usize) -> String {
    if names.len() <= most {
        return names.join(", ");
    }
    format!(
        "{} and {} more",
        names[..most].join(", "),
        names.len() - most
    )
}

fn kind_name(kind: OwnerKind) -> &'static str {
    match kind {
        OwnerKind::App => "app",
        OwnerKind::Game => "game",
        OwnerKind::Process => "process",
        OwnerKind::User => "user",
        OwnerKind::Unknown => "unknown",
        OwnerKind::Other => "other",
    }
}

/// "192.0.2.1:443", "[2001:db8::1]:443"
fn socket_name(info: &ConnectionInfo) -> String {
    std::net::SocketAddr::new(info.remote, info.remote_port).to_string()
}

/// What is most likely spoken, by the port on the side that was called.
fn protocol(info: &ConnectionInfo) -> &'static str {
    let port = if info.incoming {
        info.local_port
    } else {
        info.remote_port
    };
    match (info.transport, port) {
        (Transport::Udp, 443) => "QUIC",
        (_, 53) => "DNS",
        (Transport::Udp, 67 | 68 | 547) => "DHCP",
        (Transport::Udp, 123) => "NTP",
        (Transport::Udp, 51820) => "WireGuard",
        (Transport::Udp, _) => "UDP",
        (_, 22) => "SSH",
        (_, 80) => "HTTP",
        (_, 443) => "HTTPS",
        (_, 445) => "SMB",
        (_, 465 | 587) => "SMTP",
        (_, 853) => "DNS",
        (_, 993) => "IMAP",
        (_, 2049) => "NFS",
        (_, 3389) => "RDP",
        (_, 5222) => "XMPP",
        (_, 5432) => "Postgres",
        (_, 6379) => "Redis",
        (_, 6667 | 6697) => "IRC",
        (_, plusysmon_protocol::DEFAULT_PORT) => "PluSysMon",
        (_, 1883 | 8883) => "MQTT",
        _ => "TCP",
    }
}

fn compare(a: &Row, b: &Row, key: &str) -> Ordering {
    let text = |a: &str, b: &str| a.to_lowercase().cmp(&b.to_lowercase());
    match key {
        "name" => text(&a.title, &b.title),
        "place" => text(&a.place_name, &b.place_name),
        "connections" => a.connections.cmp(&b.connections),
        "rtt" => a.rtt_ms.total_cmp(&b.rtt_ms),
        "download" => a.download.total_cmp(&b.download),
        "upload" => a.upload.total_cmp(&b.upload),
        "received" => a.received.total_cmp(&b.received),
        "sent" => a.sent.total_cmp(&b.sent),
        _ => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn traffic(rx_rate: u64, rx_total: u64) -> Traffic {
        Traffic {
            rx_rate,
            rx_total,
            ..Default::default()
        }
    }

    fn info(id: u64, remote: &str, owner: &str) -> ConnectionInfo {
        ConnectionInfo {
            id,
            transport: Transport::Tcp,
            local: "192.168.0.2".parse().unwrap(),
            local_port: 50_000,
            remote: remote.parse().unwrap(),
            remote_port: 443,
            incoming: false,
            owner: owner.into(),
            pid: Some(id as u32),
            process: "proc".into(),
        }
    }

    fn owner(key: &str, name: &str, kind: OwnerKind, traffic: Traffic) -> Owner {
        Owner {
            key: key.into(),
            name: name.into(),
            kind,
            icon: None,
            traffic,
        }
    }

    /// Zen: Google twice and the NAS. curl: OVH in France. Zen also has QUIC.
    fn update() -> NetworkUpdate {
        let mut quic = info(5, "1.1.1.1", "desktop:zen");
        quic.transport = Transport::Udp;
        let stats = |id, traffic| ConnectionStats {
            id,
            traffic,
            rtt_us: Some(id as u32 * 1000),
        };
        NetworkUpdate {
            full: true,
            added: vec![
                info(1, "8.8.8.8", "desktop:zen"),
                info(2, "8.8.4.4", "desktop:zen"),
                info(3, "192.168.0.9", "desktop:zen"),
                info(4, "213.186.33.5", "process:curl"),
                quic,
            ],
            stats: vec![
                stats(1, Some(traffic(100, 1000))),
                stats(2, Some(traffic(50, 9000))),
                stats(3, Some(traffic(0, 5))),
                stats(4, Some(traffic(700, 800))),
                stats(5, None),
            ],
            owners: vec![
                owner(
                    "desktop:zen",
                    "Zen Browser",
                    OwnerKind::App,
                    traffic(150, 20_000),
                ),
                owner(
                    "process:curl",
                    "curl",
                    OwnerKind::Process,
                    traffic(700, 800),
                ),
                owner("other", "Other traffic", OwnerKind::Other, traffic(10, 10)),
                owner("process:old", "old", OwnerKind::Process, traffic(0, 77)),
                owner("process:never", "never", OwnerKind::Process, traffic(0, 0)),
            ],
            since_ms: 5,
            location: Some(Location {
                name: "Warsaw".into(),
                latitude: 52.25,
                longitude: 21.0,
            }),
            ..Default::default()
        }
    }

    fn table() -> NetworkTable {
        let geo = geo::shared();
        geo.set_cities(None);
        let mut table = NetworkTable::default();
        table.apply(update(), geo);
        table
    }

    fn query<'a>(connections: bool, sort: &'a str) -> Query<'a> {
        Query {
            connections,
            sort,
            descending: true,
            filter: "",
            owner: "",
            place: "",
        }
    }

    fn keys(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.key.as_str()).collect()
    }

    #[test]
    fn lists_owners() {
        let table = table();
        let rows = table.rows(&query(false, "download"));
        // Those that never had any traffic or connections aren't worth a row.
        assert_eq!(
            keys(&rows),
            ["process:curl", "desktop:zen", "other", "process:old"]
        );
        let zen = &rows[1];
        assert_eq!((zen.connections, zen.received), (4, 20_000.0));
        assert_eq!(zen.detail, "Google, Local network, Cloudflare");
        assert!(
            rows[2].detail.contains("open in Zen Browser"),
            "{}",
            rows[2].detail
        );
        assert_eq!(rows[3].detail, "No open connections");

        let mut by_place = query(false, "received");
        by_place.place = "US";
        let rows = table.rows(&by_place);
        assert_eq!(rows[0].key, "desktop:zen");
        // Only what goes there.
        assert_eq!(rows[0].received, 10_000.0);
    }

    #[test]
    fn lists_connections() {
        let table = table();
        let rows = table.rows(&query(true, "download"));
        assert_eq!(keys(&rows), ["4", "1", "2", "3", "5"]);
        let french = &rows[0];
        assert_eq!(
            (french.title.as_str(), french.place_name.as_str()),
            ("OVHcloud", "France")
        );
        assert_eq!((french.protocol, french.rtt_ms), ("HTTPS", 4.0));
        assert_eq!(french.detail, "213.186.33.5:443");
        assert_eq!((rows[4].protocol, rows[4].download), ("QUIC", -1.0));
        assert_eq!(rows[3].place_name, "Local network");
        assert_eq!(rows[3].title, "192.168.0.9");

        let mut filtered = query(true, "received");
        filtered.owner = "desktop:zen";
        filtered.place = "US";
        assert_eq!(keys(&table.rows(&filtered))[..2], ["2", "1"]);
        for (filter, expected) in [
            ("france", "4"),
            ("ZEN", "2"),
            ("213.186", "4"),
            ("ovh", "4"),
        ] {
            let mut q = query(true, "received");
            q.filter = filter;
            assert_eq!(table.rows(&q)[0].key, expected, "{filter}");
        }
    }

    #[test]
    fn puts_places_on_the_map() {
        let mut table = table();
        let map = table.map("");
        assert_eq!(map["home"]["name"], "Warsaw");
        assert_eq!(map["home"]["chosen"], false);
        let places = map["places"].as_array().unwrap();
        let place = |key: &str| places.iter().find(|p| p["key"] == key).unwrap();
        assert_eq!(place("US")["download"], 150);
        assert_eq!(place("US")["owners"], "Zen Browser");
        assert_eq!(place("FR")["rtt"], 4.0);
        // The local network is where the machine is.
        assert_eq!(place("local")["x"], map["home"]["x"]);
        assert_eq!(map["countries"]["US"], 1.0);
        assert!(map["countries"]["FR"].as_f64().unwrap() < 1.0);

        let one = table.map("process:curl");
        assert_eq!(one["places"].as_array().unwrap().len(), 1);

        table.set_home(Some((0.0, 0.0)));
        assert_eq!(table.map("")["home"]["chosen"], true);
        table.clear();
        // What the user chose stays when the connection starts over.
        assert_eq!(table.map("")["home"]["x"], 500.0);
    }

    #[test]
    fn servers_are_where_their_address_is() {
        let mut update = update();
        update.location = None;
        update.added[0].local = "213.186.33.9".parse().unwrap();
        let mut table = NetworkTable::default();
        table.apply(update.clone(), geo::shared());
        assert_eq!(table.map("")["home"]["name"], "France");
        update.added[0].local = "10.0.0.1".parse().unwrap();
        table.apply(update, geo::shared());
        assert_eq!(table.map("")["home"], Value::Null);
        assert_eq!(table.map("")["nowhere"], 1);
    }

    #[test]
    fn describes_owners_and_places() {
        let mut table = table();
        for rate in [1, 2, 3] {
            table.apply(
                NetworkUpdate {
                    owners: vec![owner(
                        "process:curl",
                        "curl",
                        OwnerKind::Process,
                        traffic(rate, 900),
                    )],
                    ..Default::default()
                },
                geo::shared(),
            );
        }
        let curl = table.details("process:curl", "").unwrap();
        assert_eq!(curl["title"], "curl");
        assert_eq!(curl["received"], 900);
        assert_eq!(curl["downloadHistory"], json!([1.0, 2.0, 3.0]));
        let us = table.details("", "US").unwrap();
        assert_eq!(
            (&us["title"], &us["kind"]),
            (&json!("United States"), &json!("place"))
        );
        assert_eq!(us["downloadHistory"], Value::Null);
        assert!(table.details("process:gone", "").is_none());
        assert!(table.details("", "JP").is_none());
        assert_eq!(table.summary()["countries"], 3);
    }

    #[test]
    fn follows_updates() {
        let mut table = table();
        table.apply(
            NetworkUpdate {
                removed: vec![1, 3],
                added: vec![info(9, "8.8.8.8", "process:new")],
                unlisted: 3,
                ..Default::default()
            },
            geo::shared(),
        );
        assert_eq!(table.connections.len(), 4);
        assert_eq!(table.summary()["connections"], 7);
        // An owner nobody told us of yet: its connection still shows.
        assert!(keys(&table.rows(&query(true, "name"))).contains(&"9"));
        for _ in 0..HISTORY_POINTS + 5 {
            table.apply(NetworkUpdate::default(), geo::shared());
        }
        assert_eq!(table.owners["other"].received.len(), HISTORY_POINTS);
    }

    #[test]
    fn shortens_lists() {
        let names: Vec<String> = ["a", "b", "c", "d"].map(str::to_owned).to_vec();
        assert_eq!(list(&names, 4), "a, b, c, d");
        assert_eq!(list(&names, 2), "a, b and 2 more");
    }
}
