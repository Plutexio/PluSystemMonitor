//! `NetworkModel`: who uses the network, or every connection, as a QML list
//! model. Declared in the `monitor` bridge (it needs the `Monitor` type).

use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{
    QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant, QVector,
};

use crate::monitor::qobject;
use crate::network::{Query, Row};

const ROLES: &[&str] = &[
    "key",
    "kind",
    "title",
    "detail",
    "icon",
    "owner",
    "pid",
    "place",
    "placeName",
    "protocol",
    "connections",
    "rtt",
    "download",
    "upload",
    "received",
    "sent",
];
const USER_ROLE: i32 = 0x0100;

/// Like `ProcessModel`, rows are positional slots updated in place.
pub struct NetworkModelRust {
    pub(crate) monitor: *mut qobject::Monitor,
    pub(crate) connections: bool,
    pub(crate) sort_key: QString,
    pub(crate) descending: bool,
    pub(crate) filter: QString,
    pub(crate) owner: QString,
    pub(crate) place: QString,
    pub(crate) active: bool,
    pub(crate) count: i32,
    pub(crate) max_download: f64,
    pub(crate) max_upload: f64,
    /// With the icon's URL.
    rows: Vec<(Row, String)>,
}

impl Default for NetworkModelRust {
    fn default() -> Self {
        Self {
            monitor: std::ptr::null_mut(),
            connections: false,
            sort_key: QString::from("download"),
            descending: true,
            filter: QString::default(),
            owner: QString::default(),
            place: QString::default(),
            active: true,
            count: 0,
            max_download: 0.0,
            max_upload: 0.0,
            rows: Vec::new(),
        }
    }
}

impl cxx_qt::Initialize for qobject::NetworkModel {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut()
            .on_monitor_changed(|model| model.refresh())
            .release();
        self.as_mut()
            .on_connections_changed(|model| model.refresh())
            .release();
        self.as_mut()
            .on_sort_key_changed(|model| model.refresh())
            .release();
        self.as_mut()
            .on_descending_changed(|model| model.refresh())
            .release();
        self.as_mut()
            .on_filter_changed(|model| model.refresh())
            .release();
        self.as_mut()
            .on_owner_changed(|model| model.refresh())
            .release();
        self.as_mut()
            .on_place_changed(|model| model.refresh())
            .release();
        self.on_active_changed(|model| model.refresh()).release();
    }
}

impl qobject::NetworkModel {
    pub fn refresh(mut self: Pin<&mut Self>) {
        if !*self.active() {
            return;
        }
        // SAFETY: QML keeps the monitor alive for as long as this model exists.
        let rows: Vec<(Row, String)> = match unsafe { self.monitor().as_ref() } {
            Some(monitor) => monitor
                .network()
                .rows(&Query {
                    connections: *self.connections(),
                    sort: &self.sort_key().to_string(),
                    descending: *self.descending(),
                    filter: &self.filter().to_string(),
                    owner: &self.owner().to_string(),
                    place: &self.place().to_string(),
                })
                .into_iter()
                .map(|row| {
                    let icon = monitor.asset_url(row.icon.as_deref());
                    (row, icon)
                })
                .collect(),
            None => Vec::new(),
        };
        let most = |value: fn(&Row) -> f64| rows.iter().map(|(r, _)| value(r)).fold(0.0, f64::max);
        let max_download = most(|r| r.download);
        let max_upload = most(|r| r.upload);

        let old = self.rows.len() as i32;
        let new = rows.len() as i32;
        let root = QModelIndex::default();
        // SAFETY: each begin is paired with its end, with the row change in between.
        unsafe {
            if new > old {
                self.as_mut().begin_insert_rows(&root, old, new - 1);
                self.as_mut().rust_mut().rows = rows;
                self.as_mut().end_insert_rows();
            } else if new < old {
                self.as_mut().begin_remove_rows(&root, new, old - 1);
                self.as_mut().rust_mut().rows = rows;
                self.as_mut().end_remove_rows();
            } else {
                self.as_mut().rust_mut().rows = rows;
            }
        }
        let kept = old.min(new);
        if kept > 0 {
            let first = self.index(0, 0, &root);
            let last = self.index(kept - 1, 0, &root);
            self.as_mut()
                .data_changed(&first, &last, &QVector::default());
        }
        self.as_mut().set_max_download(max_download);
        self.as_mut().set_max_upload(max_upload);
        self.set_count(new);
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some((row, icon)) = usize::try_from(index.row())
            .ok()
            .and_then(|row| self.rows.get(row))
        else {
            return QVariant::default();
        };
        let text = |text: &str| QVariant::from(&QString::from(text));
        match ROLES.get((role - USER_ROLE) as usize).copied() {
            Some("key") => text(&row.key),
            Some("kind") => text(row.kind),
            Some("title") => text(&row.title),
            Some("detail") => text(&row.detail),
            Some("icon") => text(icon),
            Some("owner") => text(&row.owner),
            Some("pid") => QVariant::from(&row.pid),
            Some("place") => text(&row.place),
            Some("placeName") => text(&row.place_name),
            Some("protocol") => text(row.protocol),
            Some("connections") => QVariant::from(&row.connections),
            Some("rtt") => QVariant::from(&row.rtt_ms),
            Some("download") => QVariant::from(&row.download),
            Some("upload") => QVariant::from(&row.upload),
            Some("received") => QVariant::from(&row.received),
            Some("sent") => QVariant::from(&row.sent),
            _ => QVariant::default(),
        }
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        for (i, name) in ROLES.iter().enumerate() {
            roles.insert(USER_ROLE + i as i32, QByteArray::from(*name));
        }
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rows.len() as i32
    }
}
