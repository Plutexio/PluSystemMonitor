use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use plusysmon_protocol::network::NetworkUpdate;
use plusysmon_protocol::{
    self as proto, ClientMsg, DaemonInfo, INFO_SINCE, OLDEST_COMPATIBLE, PROTOCOL_VERSION,
    ProcessUpdate, Sample, SensorReading, SensorSettings, ServerMsg, Signal,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::error::{Error as WsError, ProtocolError};
use tracing::{info, warn};

use crate::collect::Assets;
use crate::table::{Feed, NetworkTable, ProcessTable, Subscription};
use crate::token;
use crate::update::{UpdateEvent, Updater};

const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Icons and artwork are small; anything bigger is not what we registered.
const MAX_ASSET_BYTES: u64 = 4 * 1024 * 1024;

pub struct Shared {
    pub hostname: String,
    pub interval_ms: u32,
    pub token: String,
    pub uid: u32,
    /// Holding this lock while pushing *and* broadcasting a sample (and while
    /// subscribing *and* snapshotting) guarantees new clients see every sample
    /// exactly once.
    pub history: Mutex<VecDeque<Sample>>,
    pub samples: broadcast::Sender<Sample>,
    /// The sampler only walks /proc while this is followed.
    pub processes: Feed<ProcessTable>,
    pub network: Feed<NetworkTable>,
    /// Files clients may fetch, registered while describing apps.
    pub assets: Assets,
    pub sensor_settings: Mutex<SensorSettings>,
    /// The latest sensor readings before the settings were applied.
    pub raw_sensors: Mutex<Vec<SensorReading>>,
    pub updater: Arc<Updater>,
    #[cfg(feature = "fans")]
    pub fans: crate::fans::Fans,
}

pub async fn serve(listener: TcpListener, tls: TlsAcceptor, shared: Arc<Shared>) -> Result<()> {
    loop {
        let (stream, peer) = listener.accept().await?;
        let tls = tls.clone();
        let shared = shared.clone();
        tokio::spawn(async move {
            match handle(stream, peer, tls, shared).await {
                Ok(()) => info!(%peer, "client disconnected"),
                Err(e) => warn!(%peer, "client dropped: {e:#}"),
            }
        });
    }
}

type Socket = WebSocketStream<TlsStream<TcpStream>>;

async fn send(ws: &mut Socket, msg: &ServerMsg) -> Result<()> {
    ws.send(Message::binary(proto::encode(msg))).await?;
    Ok(())
}

async fn handle(
    stream: TcpStream,
    peer: SocketAddr,
    tls: TlsAcceptor,
    shared: Arc<Shared>,
) -> Result<()> {
    let stream = tokio::time::timeout(HELLO_TIMEOUT, tls.accept(stream))
        .await
        .context("TLS handshake timed out")?
        .context("TLS handshake")?;
    let mut ws = tokio::time::timeout(HELLO_TIMEOUT, tokio_tungstenite::accept_async(stream))
        .await
        .context("websocket handshake timed out")?
        .context("websocket handshake")?;

    let hello = tokio::time::timeout(HELLO_TIMEOUT, ws.next())
        .await
        .context("no hello received")?
        .context("closed before hello")??;
    let Message::Binary(bytes) = hello else {
        bail!("expected a binary hello frame")
    };
    let ClientMsg::Hello {
        version,
        token,
        oldest,
        probe,
    } = proto::decode(&bytes).context("malformed hello")?
    else {
        bail!("expected hello as the first message");
    };

    if !token::matches(&shared.token, &token) {
        let reason = "invalid token".to_owned();
        send(&mut ws, &ServerMsg::Error(reason.clone())).await.ok();
        ws.close(None).await.ok();
        bail!("rejected: {reason}");
    }
    let compatible = proto::compatible(version, oldest, PROTOCOL_VERSION, OLDEST_COMPATIBLE);
    // Clients from before Info only understand an error. Its wording is what
    // version 6 frontends look for to fall back to an older daemon's protocol.
    if version < INFO_SINCE && !compatible {
        let reason =
            format!("protocol version mismatch: daemon {PROTOCOL_VERSION}, client {version}");
        send(&mut ws, &ServerMsg::Error(reason.clone())).await.ok();
        ws.close(None).await.ok();
        bail!("rejected: {reason}");
    }
    let knows_info = version >= INFO_SINCE;
    if knows_info {
        let info = DaemonInfo {
            hostname: shared.hostname.clone(),
            version: PROTOCOL_VERSION,
            oldest_compatible: OLDEST_COMPATIBLE,
            build: proto::BUILD_COMMIT.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            compatible,
            updates: shared.updater.status(),
            fans: cfg!(feature = "fans"),
        };
        send(&mut ws, &ServerMsg::Info(info)).await?;
    }
    // Probes, and clients too old or too new for us, can only ask about updates.
    let streaming = compatible && !probe;
    let mut updates = knows_info.then(|| shared.updater.subscribe());

    let mut samples = None;
    if streaming {
        let (receiver, history) = {
            let history = shared.history.lock().unwrap();
            (
                shared.samples.subscribe(),
                history.iter().cloned().collect(),
            )
        };
        samples = Some(receiver);
        info!(%peer, version, "client connected");
        let welcome = ServerMsg::Welcome {
            hostname: shared.hostname.clone(),
            interval_ms: shared.interval_ms,
            uid: shared.uid,
            history,
        };
        send(&mut ws, &welcome).await?;
    } else if !probe {
        info!(%peer, version, oldest, "incompatible client connected; it may only update");
    }

    let mut processes: Option<Subscription<ProcessUpdate>> = None;
    let mut network: Option<Subscription<NetworkUpdate>> = None;
    loop {
        tokio::select! {
            sample = recv_or_wait(&mut samples) => match sample {
                Ok(sample) => send(&mut ws, &ServerMsg::Sample(sample)).await?,
                // A slow client just skips samples; the next one is a full snapshot anyway.
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return Ok(()),
            },
            update = next_update(&mut processes) => match update {
                Ok(update) => send(&mut ws, &ServerMsg::Processes((*update).clone())).await?,
                // Deltas can't be skipped; start over from a fresh snapshot.
                Err(RecvError::Lagged(_)) => {
                    let (subscription, snapshot) = shared.processes.subscribe();
                    processes = Some(subscription);
                    send(&mut ws, &ServerMsg::Processes(snapshot)).await?;
                }
                Err(RecvError::Closed) => return Ok(()),
            },
            update = next_update(&mut network) => match update {
                Ok(update) => send(&mut ws, &ServerMsg::Network((*update).clone())).await?,
                Err(RecvError::Lagged(_)) => {
                    let (subscription, snapshot) = shared.network.subscribe();
                    network = Some(subscription);
                    send(&mut ws, &ServerMsg::Network(snapshot)).await?;
                }
                Err(RecvError::Closed) => return Ok(()),
            },
            event = recv_or_wait(&mut updates) => match event {
                Ok(UpdateEvent::Status(status)) => send(&mut ws, &ServerMsg::Updates(status)).await?,
                Ok(UpdateEvent::Log(line)) => send(&mut ws, &ServerMsg::UpdateLog(line)).await?,
                // Missed lines of build output aren't worth dropping the client for.
                Err(RecvError::Lagged(_)) => {
                    send(&mut ws, &ServerMsg::Updates(shared.updater.status())).await?;
                }
                Err(RecvError::Closed) => return Ok(()),
            },
            incoming = ws.next() => {
                let bytes = match incoming {
                    None | Some(Ok(Message::Close(_))) => return Ok(()),
                    // Clients that simply quit (or crash) don't send a close frame; that's normal.
                    Some(Err(WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake))) => {
                        return Ok(());
                    }
                    // The same, as TLS sees it: no close_notify before the TCP close.
                    Some(Err(WsError::Io(e))) if e.kind() == ErrorKind::UnexpectedEof => {
                        return Ok(());
                    }
                    Some(Err(e)) => return Err(e.into()),
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    // Pings are answered by tungstenite itself.
                    Some(Ok(_)) => continue,
                };
                let msg = match proto::decode(&bytes) {
                    Ok(msg) => msg,
                    // A client newer than us may know messages we don't.
                    Err(e) if !streaming || version > PROTOCOL_VERSION => {
                        warn!(%peer, "ignoring a message: {e}");
                        continue;
                    }
                    Err(e) => return Err(e).context("malformed message"),
                };
                match msg {
                    ClientMsg::Hello { .. } => bail!("unexpected second hello"),
                    ClientMsg::CheckUpdates if knows_info => {
                        if !shared.updater.check() {
                            send(&mut ws, &ServerMsg::Updates(shared.updater.status())).await?;
                        }
                    }
                    ClientMsg::Update if knows_info => {
                        info!(%peer, "update requested");
                        if !shared.updater.start() {
                            send(&mut ws, &ServerMsg::Updates(shared.updater.status())).await?;
                        }
                    }
                    // The rest needs a client that speaks our language.
                    _ if !streaming => {}
                    ClientMsg::CheckUpdates | ClientMsg::Update => {}
                    ClientMsg::Subscribe { processes: want_processes, network: want_network } => {
                        if want_processes && processes.is_none() {
                            let (subscription, snapshot) = shared.processes.subscribe();
                            processes = Some(subscription);
                            send(&mut ws, &ServerMsg::Processes(snapshot)).await?;
                        } else if !want_processes {
                            processes = None;
                        }
                        if want_network && network.is_none() {
                            let (subscription, snapshot) = shared.network.subscribe();
                            network = Some(subscription);
                            send(&mut ws, &ServerMsg::Network(snapshot)).await?;
                        } else if !want_network {
                            network = None;
                        }
                    }
                    ClientMsg::Asset { key } => {
                        let (format, data) = read_asset(&shared.assets, &key);
                        send(&mut ws, &ServerMsg::Asset { key, format, data }).await?;
                    }
                    ClientMsg::Signal { pid, signal } => {
                        let error = send_signal(pid, signal).err();
                        info!(%peer, pid, ?signal, error = error.as_deref().unwrap_or("none"), "signal");
                        send(&mut ws, &ServerMsg::SignalResult { pid, signal, error }).await?;
                    }
                    ClientMsg::GetSensorSettings => {
                        send(&mut ws, &sensor_settings_msg(&shared, None)).await?;
                    }
                    ClientMsg::SetSensorSettings(settings) => {
                        let error = match store_sensor_settings(&shared, settings) {
                            Ok(()) => {
                                info!(%peer, "sensor settings changed");
                                None
                            }
                            Err(e) => {
                                warn!(%peer, "sensor settings refused: {e:#}");
                                Some(format!("{e:#}"))
                            }
                        };
                        send(&mut ws, &sensor_settings_msg(&shared, error)).await?;
                    }
                    ClientMsg::GetFans => {
                        send(&mut ws, &fans_msg(&shared, None).await).await?;
                    }
                    ClientMsg::SetFans(settings) => {
                        let error = match store_fans(&shared, settings) {
                            Ok(()) => {
                                info!(%peer, "fan control changed");
                                None
                            }
                            Err(e) => {
                                warn!(%peer, "fan control refused: {e:#}");
                                Some(format!("{e:#}"))
                            }
                        };
                        send(&mut ws, &fans_msg(&shared, error).await).await?;
                    }
                }
            }
        }
    }
}

fn sensor_settings_msg(shared: &Shared, error: Option<String>) -> ServerMsg {
    ServerMsg::SensorSettings {
        settings: shared.sensor_settings.lock().unwrap().clone(),
        sensors: shared.raw_sensors.lock().unwrap().clone(),
        error,
    }
}

/// Saves first: settings only take effect once they'd survive a restart.
fn store_sensor_settings(shared: &Shared, settings: SensorSettings) -> Result<()> {
    let settings = settings.validated().map_err(anyhow::Error::msg)?;
    let path = proto::sensor_settings_path().context("cannot determine config dir")?;
    let text = format!(
        "# Sensor names, scales and CPU sources for this machine, as set in PluSystemMonitor.\n{}",
        toml::to_string_pretty(&settings)?
    );
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("replacing {}", path.display()))?;
    *shared.sensor_settings.lock().unwrap() = settings;
    Ok(())
}

#[cfg(feature = "fans")]
async fn fans_msg(shared: &Shared, error: Option<String>) -> ServerMsg {
    crate::fans::describe(shared, error).await
}

#[cfg(feature = "fans")]
fn store_fans(shared: &Shared, settings: proto::fans::FanSettings) -> Result<()> {
    crate::fans::store(shared, settings)
}

/// A daemon without fan control says so, so the fan app can tell the user.
#[cfg(not(feature = "fans"))]
async fn fans_msg(_shared: &Shared, error: Option<String>) -> ServerMsg {
    ServerMsg::Fans {
        settings: Default::default(),
        outputs: Vec::new(),
        status: proto::fans::FanStatus {
            helper: false,
            problem: "This machine's daemon was installed without fan control. \
                      Run install.sh --fans there to add it."
                .to_owned(),
        },
        error,
    }
}

#[cfg(not(feature = "fans"))]
fn store_fans(_shared: &Shared, _settings: proto::fans::FanSettings) -> Result<()> {
    bail!("this daemon was installed without fan control")
}

async fn recv_or_wait<T: Clone>(
    receiver: &mut Option<broadcast::Receiver<T>>,
) -> Result<T, RecvError> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

async fn next_update<U>(subscription: &mut Option<Subscription<U>>) -> Result<Arc<U>, RecvError> {
    match subscription {
        Some(subscription) => subscription.updates.recv().await,
        None => std::future::pending().await,
    }
}

/// Unknown keys get an empty answer: clients can only fetch what we handed out.
fn read_asset(assets: &Assets, key: &str) -> (String, Vec<u8>) {
    let Some(path) = assets.lock().unwrap().get(key).cloned() else {
        return (String::new(), Vec::new());
    };
    let format = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let data = std::fs::File::open(&path)
        .and_then(|file| {
            use std::io::Read;
            let mut data = Vec::new();
            file.take(MAX_ASSET_BYTES + 1).read_to_end(&mut data)?;
            Ok(data)
        })
        .ok()
        .filter(|data| data.len() as u64 <= MAX_ASSET_BYTES)
        .unwrap_or_default();
    (format, data)
}

fn send_signal(pid: u32, signal: Signal) -> Result<(), String> {
    // 0 and negative PIDs address process groups, and -1 means "everything we
    // can reach"; PID 1 is init. None of those should ever come from a click.
    let Ok(target) = i32::try_from(pid) else {
        return Err("invalid PID".to_owned());
    };
    if target <= 1 {
        return Err("refusing to signal this process".to_owned());
    }
    let number = match signal {
        Signal::Terminate => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
        Signal::Stop => libc::SIGSTOP,
        Signal::Continue => libc::SIGCONT,
    };
    // SAFETY: kill has no memory-safety preconditions.
    if unsafe { libc::kill(target, number) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    // Already gone is what ending a process (or a whole app) was meant to achieve.
    if error.raw_os_error() == Some(libc::ESRCH)
        && matches!(signal, Signal::Terminate | Signal::Kill)
    {
        return Ok(());
    }
    Err(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_only_registered_assets() {
        let assets = Assets::default();
        let file = std::env::temp_dir().join(format!("plusysmon-asset-{}.png", std::process::id()));
        std::fs::write(&file, b"png").unwrap();
        assets.lock().unwrap().insert("icon:x".into(), file);
        assert_eq!(
            read_asset(&assets, "icon:x"),
            ("png".into(), b"png".to_vec())
        );
        assert_eq!(
            read_asset(&assets, "/etc/passwd"),
            (String::new(), Vec::new())
        );
    }

    #[test]
    fn refuses_dangerous_pids() {
        assert!(send_signal(0, Signal::Kill).is_err());
        assert!(send_signal(1, Signal::Kill).is_err());
        assert!(send_signal(u32::MAX, Signal::Kill).is_err());
    }

    #[test]
    fn signals_a_child() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        send_signal(child.id(), Signal::Terminate).unwrap();
        let status = child.wait().unwrap();
        assert!(!status.success());
    }
}
