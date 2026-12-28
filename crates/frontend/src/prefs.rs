//! Frontend preferences (`frontend.toml`). Unknown keys are ignored and missing
//! ones defaulted, so the file stays compatible across versions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use plusysmon_client::machines::Connection;

use crate::theme::DEFAULT_SOURCE;

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// A theme ID: "system" for the desktop's Matugen scheme, a built-in, or a
    /// file in the themes folder.
    pub theme: String,
    /// auto (as the desktop prefers), light or dark.
    pub theme_mode: String,
    /// Stills what moves on its own, over and over.
    pub reduce_motion: bool,
    /// No animations at all, not even fades.
    pub performance_mode: bool,
    /// No decorative shapes; the ones that mean something stay.
    pub no_shapes: bool,
    pub sidebar_width: f64,
    /// The page shown last (0 overview, 1 apps, 2 processes, 3 network), restored on start.
    pub page: u8,
    /// Has the machines connected to before look for updates now and then.
    /// Off, they only look when asked in the Updates dialog.
    pub check_updates: bool,
    pub connection: Connection,
    pub apps: AppView,
    pub processes: ProcessView,
    pub network: NetworkView,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppView {
    /// name, cpu, memory, gpu or network.
    pub sort: String,
}

impl Default for AppView {
    fn default() -> Self {
        Self {
            sort: "name".to_owned(),
        }
    }
}

/// How the process list was last left.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessView {
    pub columns: Vec<String>,
    pub sort: String,
    pub descending: bool,
    pub only_mine: bool,
    pub show_kernel_threads: bool,
}

/// How the Network page was last left.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkView {
    /// Shows every connection rather than whom they belong to.
    pub connections: bool,
    pub sort: String,
    pub descending: bool,
    /// Where machines are, by certificate fingerprint, for those whose time
    /// zone doesn't tell.
    pub homes: BTreeMap<String, Home>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Home {
    pub latitude: f64,
    pub longitude: f64,
}

impl Default for NetworkView {
    fn default() -> Self {
        Self {
            connections: false,
            sort: "download".to_owned(),
            descending: true,
            homes: BTreeMap::new(),
        }
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: DEFAULT_SOURCE.to_owned(),
            theme_mode: "auto".to_owned(),
            reduce_motion: false,
            performance_mode: false,
            no_shapes: false,
            sidebar_width: 232.0,
            page: 0,
            check_updates: true,
            connection: Connection::default(),
            apps: AppView::default(),
            processes: ProcessView::default(),
            network: NetworkView::default(),
        }
    }
}

impl Default for ProcessView {
    fn default() -> Self {
        Self {
            columns: ["pid", "user", "cpu", "cpuTime", "memory", "gpu", "read", "write"]
                .map(str::to_owned)
                .to_vec(),
            sort: "cpu".to_owned(),
            descending: true,
            only_mine: false,
            show_kernel_threads: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plusysmon_client::machines::RecentConnection;

    #[test]
    fn recent_connections_survive_the_file() {
        let mut prefs = Prefs::default();
        prefs.connection.recent.push(RecentConnection {
            address: "192.168.1.10".to_owned(),
            token: "secret".to_owned(),
            hostname: "box".to_owned(),
        });
        let text = toml::to_string_pretty(&prefs).unwrap();
        let read: Prefs = toml::from_str(&text).unwrap();
        assert_eq!(read.connection.recent.len(), 1);
        assert_eq!(read.connection.recent[0].address, "192.168.1.10");
        assert_eq!(read.connection.recent[0].token, "secret");
        assert_eq!(read.connection.recent[0].hostname, "box");
    }

    #[test]
    fn homes_survive_the_file() {
        let mut prefs = Prefs::default();
        let home = Home {
            latitude: 50.06,
            longitude: 19.94,
        };
        prefs.network.homes.insert("AB:CD".to_owned(), home);
        let text = toml::to_string_pretty(&prefs).unwrap();
        let read: Prefs = toml::from_str(&text).unwrap();
        assert_eq!(read.network.homes["AB:CD"], home);
        assert_eq!(read.network.sort, "download");
    }

    #[test]
    fn older_files_have_no_recent_connections() {
        let read: Prefs = toml::from_str("[connection]\naddress = \"box\"\n").unwrap();
        assert_eq!(read.connection.address, "box");
        assert!(read.connection.recent.is_empty());
        assert!(read.check_updates);
    }
}
