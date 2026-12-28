//! The `Monitor` QML element owns the daemon connection and exposes its data as
//! properties; `ProcessModel` presents its process table as a list model.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qlist.h");
        type QList_f64 = cxx_qt_lib::QList<f64>;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvector.h");
        type QVector_i32 = cxx_qt_lib::QVector<i32>;
    }

    unsafe extern "C++Qt" {
        include!(<QtCore/QAbstractListModel>);
        #[qobject]
        type QAbstractListModel;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(bool, connected)]
        #[qproperty(QString, status)]
        #[qproperty(QString, hostname)]
        /// The certificate fingerprint of the daemon we're connected to, or "".
        #[qproperty(QString, fingerprint)]
        #[qproperty(i32, interval_ms, cxx_name = "intervalMs")]
        #[qproperty(i32, uid)]
        #[qproperty(QList_f64, cpu_cores, cxx_name = "cpuCores")]
        /// Bumped with every sample; bindings that read `metric()` depend on it.
        #[qproperty(i32, revision)]
        /// JSON array of every data source this machine offers (see `metrics`).
        #[qproperty(QString, metric_catalog, cxx_name = "metricCatalog")]
        /// Set while something shows processes; the daemon only sends them then.
        #[qproperty(bool, processes_enabled, cxx_name = "processesEnabled")]
        #[qproperty(i32, process_count, cxx_name = "processCount")]
        /// The protocol spoken with the daemon; 0 while not connected.
        #[qproperty(i32, daemon_version, cxx_name = "daemonVersion")]
        /// The daemon's build (git commit), when it says.
        #[qproperty(QString, daemon_build, cxx_name = "daemonBuild")]
        /// Set when the daemon and this app can't talk until one is updated.
        #[qproperty(bool, incompatible)]
        /// The daemon was built with fan control.
        #[qproperty(bool, daemon_fans, cxx_name = "daemonFans")]
        /// JSON array of the fans the daemon controls, as of the latest
        /// sample: `[{ id, name, percent, input, problem }]`.
        #[qproperty(QString, fan_states, cxx_name = "fanStates")]
        /// Set while something shows connections; the daemon only sends them then.
        #[qproperty(bool, network_enabled, cxx_name = "networkEnabled")]
        /// Why there are none to show, or "".
        #[qproperty(QString, network_problem, cxx_name = "networkProblem")]
        type Monitor = super::MonitorRust;

        /// JSON for the network map (see `NetworkTable::map`), of one
        /// owner's connections or, with "", all.
        #[qinvokable]
        fn network_map(&self, owner: &QString) -> QString;

        /// JSON for the network inspector (see `NetworkTable::details`), or
        /// "" when there's nothing left to show.
        #[qinvokable]
        fn network_details(&self, owner: &QString, place: &QString) -> QString;

        /// JSON: `{ connections, countries, sinceMs, unlisted, received, sent }`.
        #[qinvokable]
        fn network_summary(&self) -> QString;

        /// Where this machine is, in degrees, instead of what its time zone says.
        #[qinvokable]
        fn set_home(self: Pin<&mut Self>, latitude: f64, longitude: f64);

        #[qinvokable]
        fn unset_home(self: Pin<&mut Self>);

        /// Looks up where every address is again; call on `Geography.placesChanged`.
        #[qinvokable]
        fn relocate_network(self: Pin<&mut Self>);

        /// Asks for the machine's fan control; `fansReceived` answers.
        /// Returns false when its daemon is too old to know of it.
        #[qinvokable]
        fn request_fans(self: Pin<&mut Self>) -> bool;

        /// Sends `{ interval_ms, curves: [...], fans: { id: {...} } }` (see
        /// `plusysmon_protocol::fans`) to the daemon, which answers like a request.
        #[qinvokable]
        fn save_fans(self: Pin<&mut Self>, json: &QString);

        /// `{ settings, outputs, status: { helper, problem }, error }`.
        #[qsignal]
        fn fans_received(self: Pin<&mut Self>, json: &QString);

        /// Asks for the machine's sensor settings; `sensorSettingsReceived` answers.
        /// Returns false when its daemon is too old to have them.
        #[qinvokable]
        fn request_sensor_settings(self: Pin<&mut Self>) -> bool;

        /// Sends `{ cpu_temperature, cpu_power, sensors: { id: { label, multiplier,
        /// offset, hidden } } }` to the daemon, which answers like a request.
        #[qinvokable]
        fn save_sensor_settings(self: Pin<&mut Self>, json: &QString);

        /// The virtual sensors to offer, as `Config.virtualSensors` gives them.
        #[qinvokable]
        fn set_virtual_sensors(self: Pin<&mut Self>, json: &QString);

        /// `{ settings, sensors: [readings as collected], error }`.
        #[qsignal]
        fn sensor_settings_received(self: Pin<&mut Self>, json: &QString);

        /// An empty token for a local daemon is read from the daemon's token file.
        #[qinvokable]
        fn connect_to(self: Pin<&mut Self>, address: &QString, token: &QString);

        #[qinvokable]
        fn disconnect_from(self: Pin<&mut Self>);

        /// Remembers a certificate shown by `trustRequested`, then connects again.
        #[qinvokable]
        fn trust_fingerprint(self: Pin<&mut Self>, authority: &QString, fingerprint: &QString);

        /// `signal` is one of terminate, kill, stop, continue.
        #[qinvokable]
        fn send_signal(self: Pin<&mut Self>, pid: i32, signal: &QString);

        /// JSON for one data source (definition, value, max, history), or "" if
        /// the connected machine doesn't have it.
        #[qinvokable]
        fn metric(&self, id: &QString) -> QString;

        /// JSON with everything known about the process, or "" if it is gone.
        #[qinvokable]
        fn process_details(&self, pid: i32) -> QString;

        /// Like `send_signal`, for every process of an app.
        #[qinvokable]
        fn signal_app(self: Pin<&mut Self>, id: &QString, signal: &QString);

        /// JSON describing an app and its processes, or "" if it has none left.
        #[qinvokable]
        fn app_details(&self, id: &QString) -> QString;

        /// Emitted after the properties were updated with a fresh sample.
        #[qsignal]
        fn sample_received(self: Pin<&mut Self>);

        #[qsignal]
        fn processes_updated(self: Pin<&mut Self>);

        #[qsignal]
        fn network_updated(self: Pin<&mut Self>);

        #[qsignal]
        fn action_failed(self: Pin<&mut Self>, message: &QString);

        /// An icon or artwork finished downloading.
        #[qsignal]
        fn assets_changed(self: Pin<&mut Self>);

        /// The daemon's certificate isn't trusted, so nothing was sent to it and
        /// the connection stopped. `previous` is the one remembered for this
        /// address; when it's not empty, the certificate has changed.
        #[qsignal]
        fn trust_requested(
            self: Pin<&mut Self>,
            authority: &QString,
            fingerprint: &QString,
            previous: &QString,
        );
    }

    impl cxx_qt::Threading for Monitor {}
    impl cxx_qt::Initialize for Monitor {}

    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        /// Must outlive the model; in QML both live in the same window.
        #[qproperty(*mut Monitor, monitor)]
        #[qproperty(QString, sort_key, cxx_name = "sortKey")]
        #[qproperty(bool, descending)]
        #[qproperty(QString, filter)]
        #[qproperty(bool, only_mine, cxx_name = "onlyMine")]
        #[qproperty(bool, show_kernel_threads, cxx_name = "showKernelThreads")]
        #[qproperty(i32, count)]
        /// Largest values among the shown rows, for scaling in-cell bars.
        #[qproperty(f64, max_cpu, cxx_name = "maxCpu")]
        #[qproperty(f64, max_memory, cxx_name = "maxMemory")]
        #[qproperty(f64, max_average_cpu, cxx_name = "maxAverageCpu")]
        #[qproperty(f64, max_download, cxx_name = "maxDownload")]
        #[qproperty(f64, max_upload, cxx_name = "maxUpload")]
        type ProcessModel = super::ProcessModelRust;

        /// Rebuilds the rows from the monitor's table; call on `processesUpdated`.
        #[qinvokable]
        fn refresh(self: Pin<&mut ProcessModel>);

        #[qinvokable]
        #[cxx_name = "pidAt"]
        fn pid_at(self: &ProcessModel, row: i32) -> i32;

        /// -1 when the process isn't shown.
        #[qinvokable]
        #[cxx_name = "rowOf"]
        fn row_of(self: &ProcessModel, pid: i32) -> i32;

        #[qinvokable]
        #[cxx_override]
        fn data(self: &ProcessModel, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &ProcessModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &ProcessModel, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Initialize for ProcessModel {}

    unsafe extern "RustQt" {
        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut ProcessModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QVector_i32,
        );

        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(
            self: Pin<&mut ProcessModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );

        #[inherit]
        #[cxx_name = "endInsertRows"]
        unsafe fn end_insert_rows(self: Pin<&mut ProcessModel>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(
            self: Pin<&mut ProcessModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        unsafe fn end_remove_rows(self: Pin<&mut ProcessModel>);

        #[inherit]
        fn index(self: &ProcessModel, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
    }

    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        /// Must outlive the model; in QML both live in the same window.
        #[qproperty(*mut Monitor, monitor)]
        /// name, cpu, memory, gpu or network.
        #[qproperty(QString, sort_key, cxx_name = "sortKey")]
        #[qproperty(QString, filter)]
        #[qproperty(i32, count)]
        /// Processes that belong to no app (services, shells, ...).
        #[qproperty(i32, background_count, cxx_name = "backgroundCount")]
        type AppModel = super::AppModelRust;

        /// Rebuilds the rows; call on `processesUpdated` and `assetsChanged`.
        #[qinvokable]
        fn refresh(self: Pin<&mut AppModel>);

        #[qinvokable]
        #[cxx_name = "idAt"]
        fn id_at(self: &AppModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_override]
        fn data(self: &AppModel, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &AppModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &AppModel, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Initialize for AppModel {}

    unsafe extern "RustQt" {
        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut AppModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QVector_i32,
        );

        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(
            self: Pin<&mut AppModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );

        #[inherit]
        #[cxx_name = "endInsertRows"]
        unsafe fn end_insert_rows(self: Pin<&mut AppModel>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(
            self: Pin<&mut AppModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        unsafe fn end_remove_rows(self: Pin<&mut AppModel>);

        #[inherit]
        fn index(self: &AppModel, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
    }

    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        /// Must outlive the model; in QML both live in the same window.
        #[qproperty(*mut Monitor, monitor)]
        /// Rows are connections rather than whom they belong to.
        #[qproperty(bool, connections)]
        /// See `network::Query`.
        #[qproperty(QString, sort_key, cxx_name = "sortKey")]
        #[qproperty(bool, descending)]
        #[qproperty(QString, filter)]
        /// Only this owner's, or only what leads to this place.
        #[qproperty(QString, owner)]
        #[qproperty(QString, place)]
        /// Off, it stays as it is: for when nobody sees it.
        #[qproperty(bool, active)]
        #[qproperty(i32, count)]
        /// Largest rates among the rows, for scaling in-cell bars.
        #[qproperty(f64, max_download, cxx_name = "maxDownload")]
        #[qproperty(f64, max_upload, cxx_name = "maxUpload")]
        type NetworkModel = super::NetworkModelRust;

        /// Rebuilds the rows; call on `networkUpdated` and `assetsChanged`.
        #[qinvokable]
        fn refresh(self: Pin<&mut NetworkModel>);

        #[qinvokable]
        #[cxx_override]
        fn data(self: &NetworkModel, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &NetworkModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &NetworkModel, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Initialize for NetworkModel {}

    unsafe extern "RustQt" {
        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut NetworkModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QVector_i32,
        );

        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(
            self: Pin<&mut NetworkModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );

        #[inherit]
        #[cxx_name = "endInsertRows"]
        unsafe fn end_insert_rows(self: Pin<&mut NetworkModel>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(
            self: Pin<&mut NetworkModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        unsafe fn end_remove_rows(self: Pin<&mut NetworkModel>);

        #[inherit]
        fn index(self: &NetworkModel, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
    }
}

pub use crate::app_model::AppModelRust;
pub use crate::network_model::NetworkModelRust;

use std::pin::Pin;
use std::sync::Arc;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{
    QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant, QVector,
};
use plusysmon_protocol::fans::FanSettings;
use plusysmon_protocol::network::Traffic;
use plusysmon_protocol::{AppKind, Sample, Signal};
use serde_json::json;
use tokio::sync::Notify;
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::apps;
use crate::assets::AssetCache;
use crate::client::{self, Command, Event};
use crate::geo;
use crate::metrics::Metrics;
use crate::network::NetworkTable;
use crate::processes::{self, Process, ProcessTable, Query};
use crate::tls;
use crate::virtual_sensors::VirtualSensors;

pub struct MonitorRust {
    connected: bool,
    status: QString,
    hostname: QString,
    fingerprint: QString,
    interval_ms: i32,
    uid: i32,
    cpu_cores: QList<f64>,
    revision: i32,
    metric_catalog: QString,
    processes_enabled: bool,
    process_count: i32,
    daemon_version: i32,
    daemon_build: QString,
    incompatible: bool,
    daemon_fans: bool,
    fan_states: QString,
    network_enabled: bool,
    network_problem: QString,

    /// What was asked for last, to connect again once a certificate is trusted.
    address: QString,
    token: QString,
    /// Bumped per connection so events queued by a previous one are ignored.
    generation: u64,
    stop: Option<Arc<Notify>>,
    commands: Option<UnboundedSender<Command>>,
    metrics: Metrics,
    processes: ProcessTable,
    network: NetworkTable,
    assets: AssetCache,
}

impl Default for MonitorRust {
    fn default() -> Self {
        Self {
            connected: false,
            status: QString::from("Not connected"),
            hostname: QString::default(),
            fingerprint: QString::default(),
            interval_ms: 1000,
            uid: -1,
            cpu_cores: QList::default(),
            revision: 0,
            metric_catalog: QString::from("[]"),
            processes_enabled: false,
            process_count: 0,
            daemon_version: 0,
            daemon_build: QString::default(),
            incompatible: false,
            daemon_fans: false,
            fan_states: QString::from("[]"),
            network_enabled: false,
            network_problem: QString::default(),
            address: QString::default(),
            token: QString::default(),
            generation: 0,
            stop: None,
            commands: None,
            metrics: Metrics::default(),
            processes: ProcessTable::default(),
            network: NetworkTable::default(),
            assets: AssetCache::default(),
        }
    }
}

impl Drop for MonitorRust {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.notify_one();
        }
    }
}

impl cxx_qt::Initialize for qobject::Monitor {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut()
            .on_processes_enabled_changed(|monitor| monitor.subscribe())
            .release();
        self.on_network_enabled_changed(|monitor| monitor.subscribe())
            .release();
    }
}

impl qobject::Monitor {
    pub fn connect_to(mut self: Pin<&mut Self>, address: &QString, token: &QString) {
        self.as_mut().disconnect_from();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.address = address.clone();
            rust.token = token.clone();
        }

        let address = address.to_string().trim().to_owned();
        let token = client::resolve_token(&address, &token.to_string());

        let stop = Arc::new(Notify::new());
        let (commands, command_rx) = mpsc::unbounded_channel();
        let generation = {
            let mut rust = self.as_mut().rust_mut();
            rust.stop = Some(stop.clone());
            rust.commands = Some(commands);
            rust.generation
        };
        self.subscribe();
        let qt_thread = self.qt_thread();
        client::spawn(address, token, stop, command_rx, move |event| {
            qt_thread
                .queue(move |mut monitor| {
                    if monitor.rust().generation == generation {
                        monitor.as_mut().apply(event);
                    }
                })
                .is_ok()
        });
    }

    pub fn disconnect_from(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            if let Some(stop) = rust.stop.take() {
                stop.notify_one();
            }
            rust.commands = None;
            rust.generation += 1;
        }
        self.as_mut().clear_tables();
        self.as_mut().set_disconnected();
        self.set_status(QString::from("Not connected"));
    }

    fn set_disconnected(mut self: Pin<&mut Self>) {
        self.as_mut().set_connected(false);
        self.as_mut().set_fingerprint(QString::default());
        self.as_mut().set_daemon_version(0);
        self.as_mut().set_daemon_build(QString::default());
        self.as_mut().set_daemon_fans(false);
        self.as_mut().set_fan_states(QString::from("[]"));
        self.set_incompatible(false);
    }

    pub fn request_fans(self: Pin<&mut Self>) -> bool {
        if !*self.connected() || *self.daemon_version() < plusysmon_protocol::FANS_SINCE as i32 {
            return false;
        }
        self.command(Command::GetFans);
        true
    }

    pub fn save_fans(self: Pin<&mut Self>, json: &QString) {
        match serde_json::from_str::<FanSettings>(&json.to_string()) {
            Ok(settings) => self.command(Command::SetFans(settings)),
            Err(e) => {
                let message = format!("Malformed fan settings: {e}");
                self.action_failed(&QString::from(&message));
            }
        }
    }

    pub fn set_virtual_sensors(mut self: Pin<&mut Self>, json: &QString) {
        match serde_json::from_str::<VirtualSensors>(&json.to_string()) {
            Ok(sensors) => {
                self.as_mut().rust_mut().metrics.set_virtuals(sensors);
                self.publish_metrics();
            }
            Err(e) => {
                let message = format!("Malformed virtual sensors: {e}");
                self.action_failed(&QString::from(&message));
            }
        }
    }

    pub fn request_sensor_settings(self: Pin<&mut Self>) -> bool {
        if !*self.connected() || *self.daemon_version() < plusysmon_protocol::INFO_SINCE as i32 {
            return false;
        }
        self.command(Command::GetSensorSettings);
        true
    }

    pub fn save_sensor_settings(self: Pin<&mut Self>, json: &QString) {
        match serde_json::from_str::<plusysmon_protocol::SensorSettings>(&json.to_string()) {
            Ok(settings) => self.command(Command::SetSensorSettings(settings)),
            Err(e) => {
                let message = format!("Malformed sensor settings: {e}");
                self.action_failed(&QString::from(&message));
            }
        }
    }

    pub fn trust_fingerprint(self: Pin<&mut Self>, authority: &QString, fingerprint: &QString) {
        if let Err(e) = tls::pin(&authority.to_string(), &fingerprint.to_string()) {
            let message = format!("Could not remember the certificate: {e:#}");
            self.action_failed(&QString::from(&message));
            return;
        }
        let (address, token) = (self.rust().address.clone(), self.rust().token.clone());
        self.connect_to(&address, &token);
    }

    pub fn send_signal(mut self: Pin<&mut Self>, pid: i32, signal: &QString) {
        let Ok(pid) = u32::try_from(pid) else { return };
        let Some(signal) = self.as_mut().signal_checked(signal) else {
            return;
        };
        self.command(Command::Signal { pid, signal });
    }

    pub fn signal_app(mut self: Pin<&mut Self>, id: &QString, signal: &QString) {
        let Some(signal) = self.as_mut().signal_checked(signal) else {
            return;
        };
        let id = id.to_string();
        let pids: Vec<u32> = self
            .rust()
            .processes
            .iter()
            .filter(|p| p.info.app.as_deref() == Some(id.as_str()))
            .map(|p| p.info.pid)
            .collect();
        for pid in pids {
            self.command(Command::Signal { pid, signal });
        }
    }

    /// Parses a signal name, reporting why nothing can be sent.
    fn signal_checked(self: Pin<&mut Self>, signal: &QString) -> Option<Signal> {
        let signal = match signal.to_string().as_str() {
            "terminate" => Signal::Terminate,
            "kill" => Signal::Kill,
            "stop" => Signal::Stop,
            "continue" => Signal::Continue,
            other => {
                let message = format!("Unknown signal {other:?}");
                self.action_failed(&QString::from(&message));
                return None;
            }
        };
        if !*self.connected() {
            self.action_failed(&QString::from("Not connected to a daemon"));
            return None;
        }
        Some(signal)
    }

    pub fn app_details(&self, id: &QString) -> QString {
        let id = id.to_string();
        let table = &self.rust().processes;
        let (apps, _) = apps::group(table);
        let Some(app) = apps.into_iter().find(|app| app.info.id == id) else {
            return QString::default();
        };
        let mut processes: Vec<&Process> =
            app.pids.iter().filter_map(|&pid| table.get(pid)).collect();
        processes.sort_by(|a, b| {
            b.stats
                .cpu
                .total_cmp(&a.stats.cpu)
                .then(a.info.pid.cmp(&b.info.pid))
        });
        let details = json!({
            "id": app.info.id,
            "name": app.info.name,
            "game": app.info.kind == AppKind::Game,
            "icon": self.asset_url(app.info.icon.as_deref()),
            "art": self.asset_url(app.info.art.as_deref()),
            "logo": self.asset_url(app.info.logo.as_deref()),
            "cpu": app.cpu,
            "memory": app.memory,
            "readRate": app.read_rate,
            "writeRate": app.write_rate,
            "gpu": app.gpu,
            "gpuMemory": app.gpu_memory,
            "cpuTimeMs": app.cpu_time_ms,
            "network": app.network,
            "processes": processes.iter().map(|p| json!({
                "pid": p.info.pid,
                "name": p.info.name,
                "cpu": p.stats.cpu,
                "memory": p.stats.memory,
                "gpu": p.stats.gpu,
                "cpuTimeMs": p.stats.cpu_time_ms,
            })).collect::<Vec<_>>(),
        });
        QString::from(&details.to_string())
    }

    /// file:// URL of a downloaded asset, or "" (not fetched yet, or none).
    pub(crate) fn asset_url(&self, key: Option<&str>) -> String {
        key.and_then(|key| self.rust().assets.url(key))
            .unwrap_or_default()
            .to_owned()
    }

    pub(crate) fn processes(&self) -> &ProcessTable {
        &self.rust().processes
    }

    pub(crate) fn app_history(&self, id: &str) -> Vec<f64> {
        self.rust().metrics.history(&format!("app.{id}.cpu"))
    }

    pub fn process_details(&self, pid: i32) -> QString {
        let table = &self.rust().processes;
        let Some(Process { info, stats }) = u32::try_from(pid).ok().and_then(|pid| table.get(pid))
        else {
            return QString::default();
        };
        let parent = table.get(info.ppid).map(|p| p.info.name.as_str());
        let details = json!({
            "info": info,
            "stats": stats,
            "parentName": parent,
            "averageCpu": table.get(info.pid).map(|p| p.average_cpu(table)),
        });
        QString::from(&details.to_string())
    }

    pub(crate) fn network(&self) -> &NetworkTable {
        &self.rust().network
    }

    pub fn network_map(&self, owner: &QString) -> QString {
        QString::from(&self.network().map(&owner.to_string()).to_string())
    }

    pub fn network_details(&self, owner: &QString, place: &QString) -> QString {
        let details = self
            .network()
            .details(&owner.to_string(), &place.to_string());
        let Some(mut details) = details else {
            return QString::default();
        };
        details["icon"] = self.asset_url(details["icon"].as_str()).into();
        QString::from(&details.to_string())
    }

    pub fn network_summary(&self) -> QString {
        QString::from(&self.network().summary().to_string())
    }

    pub fn set_home(mut self: Pin<&mut Self>, latitude: f64, longitude: f64) {
        let home = Some((latitude, longitude));
        self.as_mut().rust_mut().network.set_home(home);
        self.network_updated();
    }

    pub fn unset_home(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().network.set_home(None);
        self.network_updated();
    }

    pub fn relocate_network(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().network.relocate(geo::shared());
        self.network_updated();
    }

    /// Asks for the streams that are wanted now.
    fn subscribe(&self) {
        self.command(Command::Subscribe {
            processes: *self.processes_enabled(),
            network: *self.network_enabled(),
        });
    }

    fn command(&self, command: Command) {
        if let Some(commands) = &self.rust().commands {
            // Err only means the connection thread is gone; the UI shows that already.
            let _ = commands.send(command);
        }
    }

    fn clear_tables(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().processes.clear();
        self.as_mut().rust_mut().metrics.record_apps(&[]);
        self.as_mut().rust_mut().network.clear();
        self.as_mut().publish_metrics();
        self.as_mut().set_process_count(0);
        self.as_mut().processes_updated();
        self.network_updated();
    }

    fn apply(mut self: Pin<&mut Self>, event: Event) {
        match event {
            Event::Connecting(url) => {
                self.as_mut()
                    .set_status(QString::from(&format!("Connecting to {url}…")));
            }
            Event::Connected {
                hostname,
                interval_ms,
                uid,
                history,
                fingerprint,
                version,
                info,
            } => {
                self.as_mut().set_daemon_version(version as i32);
                self.as_mut().set_daemon_build(QString::from(
                    info.as_ref().map_or("", |i| i.build.as_str()),
                ));
                self.as_mut().set_incompatible(false);
                self.as_mut()
                    .set_daemon_fans(info.as_ref().is_some_and(|i| i.fans));
                self.as_mut().rust_mut().metrics.clear();
                self.as_mut().rust_mut().metrics.set_machine(&fingerprint);
                for sample in &history {
                    self.as_mut().rust_mut().metrics.record(sample);
                }
                if let Some(last) = history.last() {
                    self.as_mut().show(last);
                }
                self.as_mut().rust_mut().assets = AssetCache::for_host(&hostname);
                self.as_mut().set_hostname(QString::from(&hostname));
                self.as_mut().set_fingerprint(QString::from(&fingerprint));
                self.as_mut().set_interval_ms(interval_ms as i32);
                self.as_mut().set_uid(uid as i32);
                self.as_mut().set_status(QString::from("Connected"));
                self.set_connected(true);
            }
            Event::Sample(sample) => {
                self.as_mut().rust_mut().metrics.record(&sample);
                self.as_mut().show(&sample);
                self.sample_received();
            }
            Event::Processes(update) => {
                let (count, fetch) = {
                    let mut pinned = self.as_mut().rust_mut();
                    let rust: &mut MonitorRust = &mut pinned;
                    let keys: Vec<String> = update
                        .apps
                        .iter()
                        .flat_map(|app| [&app.icon, &app.art, &app.logo])
                        .flatten()
                        .cloned()
                        .collect();
                    rust.processes.apply(update);
                    let (apps, _) = apps::group(&rust.processes);
                    rust.metrics.record_apps(&apps);
                    let fetch: Vec<String> = keys
                        .into_iter()
                        .filter(|key| rust.assets.should_fetch(key))
                        .collect();
                    (rust.processes.len() as i32, fetch)
                };
                for key in fetch {
                    self.command(Command::Asset { key });
                }
                self.as_mut().publish_metrics();
                self.as_mut().set_process_count(count);
                self.processes_updated();
            }
            Event::Network(update) => {
                let fetch: Vec<String> = {
                    let mut pinned = self.as_mut().rust_mut();
                    let rust: &mut MonitorRust = &mut pinned;
                    rust.network.apply(update, geo::shared());
                    rust.network
                        .icons()
                        .filter(|key| rust.assets.should_fetch(key))
                        .cloned()
                        .collect()
                };
                for key in fetch {
                    self.command(Command::Asset { key });
                }
                let problem = QString::from(self.network().problem());
                self.as_mut().set_network_problem(problem);
                self.network_updated();
            }
            Event::Asset { key, format, data } => {
                if let Err(e) = self.as_mut().rust_mut().assets.store(&key, &format, &data) {
                    eprintln!("plusysmon: dropping asset: {e:#}");
                }
                self.assets_changed();
            }
            Event::SignalResult {
                pid,
                signal,
                error: Some(error),
            } => {
                let verb = match signal {
                    Signal::Terminate => "end",
                    Signal::Kill => "kill",
                    Signal::Stop => "pause",
                    Signal::Continue => "resume",
                };
                let name = self.rust().processes.get(pid).map_or_else(
                    || format!("process {pid}"),
                    |p| format!("{} ({pid})", p.info.name),
                );
                let message = format!("Could not {verb} {name}: {error}");
                self.action_failed(&QString::from(&message));
            }
            // Success shows up in the next process update.
            Event::SignalResult { error: None, .. } => {}
            Event::Lost(reason) => {
                self.as_mut().clear_tables();
                self.as_mut().set_disconnected();
                self.set_status(QString::from(&format!(
                    "Connection lost ({reason}), retrying…"
                )));
            }
            Event::Rejected(reason) => {
                self.as_mut().clear_tables();
                self.as_mut().set_disconnected();
                self.set_status(QString::from(&format!("Rejected by daemon: {reason}")));
            }
            Event::Incompatible(info) => {
                self.as_mut().clear_tables();
                self.as_mut().set_disconnected();
                self.as_mut().set_hostname(QString::from(&info.hostname));
                self.as_mut().set_incompatible(true);
                let message = client::incompatibility(&info.hostname, info.version);
                self.set_status(QString::from(&message));
            }
            Event::SensorSettings {
                settings,
                sensors,
                error,
            } => {
                let json = json!({
                    "settings": settings,
                    "sensors": sensors,
                    "error": error,
                });
                self.sensor_settings_received(&QString::from(&json.to_string()));
            }
            Event::Fans {
                settings,
                outputs,
                status,
                error,
            } => {
                let json = json!({
                    "settings": settings,
                    "outputs": outputs,
                    "status": status,
                    "error": error,
                });
                self.fans_received(&QString::from(&json.to_string()));
            }
            Event::Untrusted {
                authority,
                fingerprint,
                pinned,
            } => {
                self.as_mut().clear_tables();
                self.as_mut().set_disconnected();
                self.as_mut().set_status(QString::from(&format!(
                    "Not connected: the certificate of {authority} isn't trusted"
                )));
                self.trust_requested(
                    &QString::from(&authority),
                    &QString::from(&fingerprint),
                    &QString::from(pinned.as_deref().unwrap_or_default()),
                );
            }
        }
    }

    /// Publishes the latest sample to QML.
    fn show(mut self: Pin<&mut Self>, sample: &Sample) {
        let cores: Vec<f64> = sample.cpu.per_core.iter().map(|&c| c as f64).collect();
        self.as_mut()
            .rust_mut()
            .processes
            .set_clock(sample.timestamp_ms, cores.len());
        self.as_mut().set_cpu_cores(QList::from(cores));
        let fans = serde_json::to_string(&sample.fans).expect("fan states serialize");
        if self.fan_states().to_string() != fans {
            self.as_mut().set_fan_states(QString::from(&fans));
        }
        self.publish_metrics();
    }

    /// Tells QML that sources changed: the catalog if its contents did, and the
    /// revision that `metric()` bindings depend on.
    fn publish_metrics(mut self: Pin<&mut Self>) {
        let catalog = self.rust().metrics.catalog();
        if self.metric_catalog().to_string() != catalog {
            self.as_mut().set_metric_catalog(QString::from(&catalog));
        }
        let revision = self.revision().wrapping_add(1);
        self.set_revision(revision);
    }

    pub fn metric(&self, id: &QString) -> QString {
        self.rust()
            .metrics
            .get(&id.to_string())
            .map(|json| QString::from(&json))
            .unwrap_or_default()
    }
}

// Roles exposed to QML delegates, starting at Qt::UserRole.
const ROLES: &[&str] = &[
    "pid",
    "name",
    "command",
    "user",
    "cpu",
    "memory",
    "readRate",
    "writeRate",
    "threads",
    "state",
    "nice",
    "mine",
    "gpu",
    "gpuMemory",
    "cpuTime",
    "averageCpu",
    "download",
    "upload",
    "received",
    "sent",
];
const USER_ROLE: i32 = 0x0100;

/// Rows are positional slots: a refresh rewrites their contents in place and
/// only adds or removes slots at the end. Views keep their scroll position and
/// delegates, even though sorting by a live value reorders processes constantly.
pub struct ProcessModelRust {
    monitor: *mut qobject::Monitor,
    sort_key: QString,
    descending: bool,
    filter: QString,
    only_mine: bool,
    show_kernel_threads: bool,
    count: i32,
    max_cpu: f64,
    max_memory: f64,
    max_average_cpu: f64,
    max_download: f64,
    max_upload: f64,
    /// With each process' lifetime CPU average (-1 while it is too young),
    /// which needs the whole table.
    rows: Vec<(Process, f64)>,
}

impl Default for ProcessModelRust {
    fn default() -> Self {
        Self {
            monitor: std::ptr::null_mut(),
            sort_key: QString::from("cpu"),
            descending: true,
            filter: QString::default(),
            only_mine: false,
            show_kernel_threads: false,
            count: 0,
            max_cpu: 0.0,
            max_memory: 0.0,
            max_average_cpu: 0.0,
            max_download: 0.0,
            max_upload: 0.0,
            rows: Vec::new(),
        }
    }
}

impl cxx_qt::Initialize for qobject::ProcessModel {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut()
            .on_monitor_changed(|model| model.refresh())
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
            .on_only_mine_changed(|model| model.refresh())
            .release();
        self.on_show_kernel_threads_changed(|model| model.refresh())
            .release();
    }
}

impl qobject::ProcessModel {
    pub fn refresh(mut self: Pin<&mut Self>) {
        let rows = {
            // SAFETY: QML keeps the monitor alive for as long as this model exists.
            let monitor = unsafe { self.monitor().as_ref() };
            match monitor {
                Some(monitor) => {
                    let sort = self.sort_key().to_string();
                    let filter = self.filter().to_string();
                    let uid = u32::try_from(*monitor.uid()).ok();
                    let query = Query {
                        sort: &sort,
                        descending: *self.descending(),
                        filter: &filter,
                        uid: uid.filter(|_| *self.only_mine()),
                        kernel_threads: *self.show_kernel_threads(),
                    };
                    let table = &monitor.rust().processes;
                    processes::select(table, &query)
                        .into_iter()
                        .map(|p| {
                            let average = p.average_cpu(table).unwrap_or(-1.0);
                            (p, average)
                        })
                        .collect()
                }
                None => Vec::new(),
            }
        };

        let rows: Vec<(Process, f64)> = rows;
        let max_cpu = rows
            .iter()
            .map(|(p, _)| p.stats.cpu as f64)
            .fold(0.0, f64::max);
        let max_memory = rows
            .iter()
            .map(|(p, _)| p.stats.memory as f64)
            .fold(0.0, f64::max);
        let max_average_cpu = rows.iter().map(|&(_, a)| a).fold(0.0, f64::max);
        let most = |value: fn(&Traffic) -> u64| {
            let traffic = rows.iter().filter_map(|(p, _)| p.stats.network.as_ref());
            traffic.map(value).max().unwrap_or(0) as f64
        };
        let (max_download, max_upload) = (most(|t| t.rx_rate), most(|t| t.tx_rate));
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
        self.as_mut().set_max_cpu(max_cpu);
        self.as_mut().set_max_memory(max_memory);
        self.as_mut().set_max_average_cpu(max_average_cpu);
        self.as_mut().set_max_download(max_download);
        self.as_mut().set_max_upload(max_upload);
        self.set_count(new);
    }

    pub fn pid_at(&self, row: i32) -> i32 {
        usize::try_from(row)
            .ok()
            .and_then(|row| self.rows.get(row))
            .map_or(-1, |(p, _)| p.info.pid as i32)
    }

    pub fn row_of(&self, pid: i32) -> i32 {
        self.rows
            .iter()
            .position(|(p, _)| p.info.pid as i32 == pid)
            .map_or(-1, |row| row as i32)
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some((Process { info, stats }, average_cpu)) = usize::try_from(index.row())
            .ok()
            .and_then(|row| self.rows.get(row))
        else {
            return QVariant::default();
        };
        let rate = |r: Option<u64>| r.map_or(-1.0, |r| r as f64);
        let traffic = |value: fn(&Traffic) -> u64| rate(stats.network.as_ref().map(value));
        match ROLES.get((role - USER_ROLE) as usize).copied() {
            Some("pid") => QVariant::from(&(info.pid as i32)),
            Some("name") => QVariant::from(&QString::from(&info.name)),
            Some("command") => QVariant::from(&QString::from(&info.command)),
            Some("user") => QVariant::from(&QString::from(&info.user)),
            Some("cpu") => QVariant::from(&(stats.cpu as f64)),
            Some("memory") => QVariant::from(&(stats.memory as f64)),
            Some("readRate") => QVariant::from(&rate(stats.read_rate)),
            Some("writeRate") => QVariant::from(&rate(stats.write_rate)),
            Some("threads") => QVariant::from(&(stats.threads as i32)),
            Some("state") => QVariant::from(&QString::from(&stats.state.to_string())),
            Some("nice") => QVariant::from(&stats.nice),
            Some("gpu") => QVariant::from(&stats.gpu.map_or(-1.0, |g| g as f64)),
            Some("gpuMemory") => QVariant::from(&stats.gpu_memory.map_or(-1.0, |m| m as f64)),
            Some("cpuTime") => QVariant::from(&(stats.cpu_time_ms as f64)),
            Some("averageCpu") => QVariant::from(average_cpu),
            Some("download") => QVariant::from(&traffic(|t| t.rx_rate)),
            Some("upload") => QVariant::from(&traffic(|t| t.tx_rate)),
            Some("received") => QVariant::from(&traffic(|t| t.rx_total)),
            Some("sent") => QVariant::from(&traffic(|t| t.tx_total)),
            Some("mine") => {
                // SAFETY: see `refresh`.
                let uid = unsafe { self.monitor().as_ref() }.map(|m| *m.uid());
                QVariant::from(&(uid == Some(info.uid as i32)))
            }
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
