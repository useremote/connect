//! The host's link to its dashboard.
//!
//! Pair opens /api/enroll and shows the one-time code the dashboard issues. When the owner enters
//! it, the dashboard sends this computer its own credential over that same connection, and
//! Windows Credential Manager keeps it (see credstore.rs). The host then connects to /api/host
//! with it and reconnects by itself after any drop. Removing the device in the dashboard revokes
//! the credential, and the host forgets it. No shared key exists, and nothing secret reaches the
//! webview.
use crate::credstore::{self, DeviceCredential};
use crate::policy::Permissions;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{Notify, mpsc, oneshot, watch},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{self, Message, client::IntoClientRequest, handshake::client::Response},
};

/// Opens the dashboard link over the shared rustls configuration (src/tls.rs). Loopback `ws://` stays plain.
async fn connect_async<R: IntoClientRequest + Unpin>(
    request: R,
) -> Result<(WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>, Response), tungstenite::Error> {
    let config = crate::tls::client_config().map_err(|e| tungstenite::Error::Io(std::io::Error::other(e)))?;
    connect_async_tls_with_config(request, None, false, Some(Connector::Rustls(config))).await
}

// Close codes from apps/dashboard/server/devices.ts.
const REPLACED: u16 = 4000;
const REMOVED: u16 = 4401;
const CODE_EXPIRED: u16 = 4408;
/// The version of the /api/host protocol this app speaks. Keep it equal to BRIDGE_PROTOCOL in
/// packages/shared/releases.ts; a test checks.
pub const BRIDGE_PROTOCOL: u32 = 1;
/// The dashboard pings every 15 s. Silence this long means the link is gone.
const SILENCE: Duration = Duration::from_secs(45);

/// A dashboard address with `localhost` pinned to 127.0.0.1, where the dashboard listens. `localhost` may
/// resolve to ::1 first, which any local program could be listening on.
pub fn pin_loopback(origin: &str) -> Result<reqwest::Url, String> {
    let mut url = reqwest::Url::parse(origin.trim()).map_err(|_| "Enter the dashboard address, such as https://remote.example.com.")?;
    if url.scheme() == "http" && url.host_str() == Some("localhost") {
        url.set_host(Some("127.0.0.1")).map_err(|_| "Invalid dashboard address.")?;
    }
    Ok(url)
}

/// The dashboard endpoint for an origin. Plain HTTP only on this computer.
pub fn endpoint(origin: &str, path: &str) -> Result<reqwest::Url, String> {
    let mut url = pin_loopback(origin)?;
    let scheme = match (url.scheme(), url.host_str()) {
        ("https", Some(_)) => "wss",
        ("http", Some("127.0.0.1")) => "ws",
        _ => return Err("Use an https address. Plain http works only for this computer (localhost).".into()),
    };
    if url.path() != "/" || !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err("Enter only the dashboard address, without a path.".into());
    }
    url.set_scheme(scheme).map_err(|_| "Invalid dashboard address.")?;
    url.set_path(path);
    Ok(url)
}

/// REMOTE_ENGINE for development, otherwise remote-engine.exe beside this app (where the installer puts it).
pub fn engine_path() -> Result<PathBuf, String> {
    let engine = match env::var_os("REMOTE_ENGINE") {
        Some(path) => PathBuf::from(path),
        None => env::current_exe()
            .map_err(|_| "Cannot locate Remote.")?
            .with_file_name(if cfg!(windows) { "remote-engine.exe" } else { "remote-engine" }),
    };
    if engine.is_absolute() && engine.is_file() {
        Ok(engine)
    } else {
        Err(format!("Remote Engine is missing. Reinstall Remote, or put remote-engine.exe in {}.", engine.parent().map_or("the app folder".into(), |p| p.display().to_string())))
    }
}

/// What the window shows. Polled by the `status` command.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkState {
    pub connected: bool,
    pub paired: bool,
    pub streaming: bool,
    pub viewer: Option<String>,
    /// The engine access level the stream runs with, after this computer's own limits.
    pub access: Option<String>,
    /// What the active viewer may do: the dashboard's grant narrowed by this computer's allow list.
    pub permissions: Option<Permissions>,
    pub running: bool,
    /// Seconds since the engine was started here. None while it is stopped.
    pub engine_uptime: Option<u64>,
    #[serde(skip)]
    running_since: Option<Instant>,
    /// The protocol the dashboard last said it speaks, for the update check. None until it connects.
    #[serde(skip)]
    pub dashboard_protocol: Option<u32>,
    #[serde(skip)]
    pub events: std::collections::VecDeque<(u64, &'static str)>,
    #[serde(skip)]
    control: Option<mpsc::UnboundedSender<Control>>,
    #[serde(skip)]
    removing: bool,
    pub code: Option<String>,
    pub code_expires_in: Option<u64>,
    pub problem: Option<String>,
    #[serde(skip)]
    code_until: Option<Instant>,
    /// Start the engine when the dashboard next confirms this computer. Set at launch when Start
    /// automatically is on; cleared by Stop, the lock and that first start.
    #[serde(skip)]
    pub auto_pending: bool,
    #[serde(skip)]
    pub policy: Policy,
}

/// This computer's own limits, which the window changes (settings.rs). The default allows nothing and shares
/// no load details: a bridge gets the saved choices from the start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    pub allow: Permissions,
    pub share_health: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self { allow: Permissions::NONE, share_health: false }
    }
}

impl LinkState {
    fn record(&mut self, event: &'static str) {
        if self.events.len() >= 128 { self.events.pop_front(); }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        self.events.push_back((now.as_secs(), event));
    }

    fn set_running(&mut self, on: bool) {
        self.running = on;
        self.running_since = if on { self.running_since.or_else(|| Some(Instant::now())) } else { None };
    }

    fn engine_seconds(&self) -> Option<u64> {
        self.running_since.filter(|_| self.running).map(|t| t.elapsed().as_secs())
    }

    fn clear_stream(&mut self) {
        self.streaming = false;
        self.viewer = None;
        self.access = None;
        self.permissions = None;
    }
}

enum Control {
    Enabled(bool),
    Unpair(oneshot::Sender<()>),
}

type Shared = Arc<Mutex<LinkState>>;

fn set(state: &Shared, change: impl FnOnce(&mut LinkState)) {
    let mut s = state.lock().unwrap();
    let (connected, paired, streaming) = (s.connected, s.paired, s.streaming);
    change(&mut s);
    if paired != s.paired {
        let event = if s.paired { "paired" } else { "unpaired" };
        s.record(event);
    }
    if connected != s.connected {
        let event = if s.connected { "dashboard connected" } else { "dashboard disconnected" };
        s.record(event);
    }
    if streaming != s.streaming {
        let event = if s.streaming { "capture started" } else { "capture ended" };
        s.record(event);
    }
}

pub struct Bridge {
    origin: String,
    state: Shared,
    wake: Arc<Notify>,
    /// True while this computer keeps the link down: Disconnect in the window, or the emergency lock.
    hold: watch::Sender<bool>,
    supervisor: tauri::async_runtime::JoinHandle<()>,
    enrollment: tokio::sync::Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.supervisor.abort();
        if let Some(task) = self.enrollment.get_mut().take() {
            task.abort();
        }
    }
}

impl Bridge {
    /// `held` starts the bridge with the link down (the lock or a disconnect), `auto` arms Start automatically.
    pub fn start(origin: &str, policy: Policy, held: bool, auto: bool) -> Result<Self, String> {
        endpoint(origin, "/api/host")?;

        let state: Shared = Arc::new(Mutex::new(LinkState {
            paired: credstore::load(origin).is_some(),
            policy,
            auto_pending: auto && !held,
            ..Default::default()
        }));
        let wake = Arc::new(Notify::new());
        let (hold, held_rx) = watch::channel(held);
        let supervisor = tauri::async_runtime::spawn(supervise(origin.to_owned(), state.clone(), wake.clone(), held_rx));
        Ok(Self { origin: origin.to_owned(), state, wake, hold, supervisor, enrollment: tokio::sync::Mutex::new(None) })
    }

    /// Drops the link at once, ending any stream, and keeps it down until released. Releasing reconnects.
    pub fn hold(&self, on: bool) {
        if on {
            set(&self.state, |s| {
                s.auto_pending = false;
                s.set_running(false);
                s.clear_stream();
                s.code = None;
                s.code_until = None;
            });
        }
        if self.hold.send_replace(on) != on {
            set(&self.state, |s| s.record(if on { "disconnected on this computer" } else { "reconnect requested" }));
        }
        if !on {
            self.wake.notify_one();
        }
    }

    pub fn held(&self) -> bool {
        *self.hold.borrow()
    }

    /// A running engine cannot safely change its input or audio privileges in place.
    pub fn set_policy(&self, policy: Policy) {
        let mut s = self.state.lock().unwrap();
        let old = s.policy.allow;
        let next = policy.allow;
        let reduced = (old.input && !next.input) || (old.elevated && !next.elevated) ||
            (old.displays && !next.displays) || (old.audio && !next.audio);
        s.policy = policy;
        if reduced && s.running {
            s.set_running(false);
            s.clear_stream();
            if let Some(tx) = &s.control { let _ = tx.send(Control::Enabled(false)); }
        }
    }

    pub fn state(&self) -> LinkState {
        let mut s = self.state.lock().unwrap();
        if s.code_until.is_some_and(|until| until <= Instant::now()) {
            s.code = None;
            s.code_until = None;
        }
        let mut view = s.clone();
        view.engine_uptime = s.engine_seconds();
        view.code_expires_in = s.code_until.map(|u| u.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000) as u64);
        view
    }

    pub fn enable(&self, enabled: bool) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        if enabled {
            if crate::settings::locked() {
                return Err("The emergency lock is on. Unlock it on this computer first.".into());
            }
            if *self.hold.borrow() {
                return Err("Reconnect to the dashboard first.".into());
            }
            if !s.connected || s.removing {
                return Err("Wait for the dashboard to confirm pairing before starting.".into());
            }
            engine_path()?;
        }
        if let Some(tx) = &s.control {
            if tx.send(Control::Enabled(enabled)).is_err() && enabled {
                return Err("Dashboard disconnected.".into());
            }
        }
        s.record(if enabled { "engine enabled" } else { "engine disabled" });
        s.auto_pending = false;
        s.set_running(enabled);
        if !enabled { s.clear_stream(); }
        Ok(())
    }

    pub async fn unpair(&self) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        {
            let mut s = self.state.lock().unwrap();
            if s.removing { return Err("Unpairing is already in progress.".into()); }
            s.control.as_ref().ok_or("Reconnect to the dashboard before unpairing.")?
                .send(Control::Unpair(tx)).map_err(|_| "Dashboard disconnected.")?;
            s.record("unpair requested");
            s.removing = true;
            s.set_running(false);
            s.clear_stream();
        }
        rx.await.map_err(|_| "The dashboard did not confirm removal. Reconnect and try again.".to_string())
    }

    /// Unpairs without the dashboard, while it can't be reached: this computer forgets its credential. The
    /// dashboard keeps listing the device until it is removed there, and nobody holds the credential any more.
    /// Stops this bridge: start a new one for the same dashboard afterwards.
    pub fn forget(&self) -> Result<(), String> {
        {
            let s = self.state.lock().unwrap();
            if s.connected || s.removing {
                return Err("The dashboard is connected. Use Unpair so it removes this computer too.".into());
            }
        }
        self.supervisor.abort();
        if !credstore::delete(&self.origin) {
            return Err("Windows could not clear the saved credential.".into());
        }
        set(&self.state, |s| {
            s.record("forgotten while offline");
            s.paired = false;
            s.set_running(false);
            s.clear_stream();
            s.control = None;
            s.problem = None;
        });
        Ok(())
    }

    /// Asks the dashboard for a new one-time code. A previous code stops working.
    pub async fn pair(&self, name: &str, kind: &str) -> Result<String, String> {
        // Serialize regeneration and wait for the old socket to close before
        // opening its replacement. A completed enrollment may have won the race.
        let mut enrollment = self.enrollment.lock().await;
        if let Some(task) = enrollment.take() {
            task.abort();
            let _ = task.await;
        }
        // The window holds the bridge while the emergency lock is on, so this covers the lock too.
        if *self.hold.borrow() {
            return Err("Reconnect to the dashboard before pairing.".into());
        }
        if credstore::load(&self.origin).is_some() {
            return Err("This computer is already paired. Remove it in the dashboard to pair again.".into());
        }
        set(&self.state, |s| { s.code = None; s.code_until = None; s.problem = None; });
        let url = endpoint(&self.origin, "/api/enroll")?;
        let (mut socket, _) = timeout(Duration::from_secs(10), connect_async(url.as_str()))
            .await
            .map_err(|_| "The dashboard timed out.")?
            .map_err(|e| match e {
                tungstenite::Error::Http(r) if r.status() == 429 => "Too many pairing codes were requested from this network. Try again in a few minutes.".to_string(),
                _ => "Cannot reach the dashboard. Check its address and that it is running.".to_string(),
            })?;
        socket
            .send(Message::text(json!({ "op": "enroll", "name": name, "type": kind }).to_string()))
            .await
            .map_err(|_| "The dashboard closed the connection.")?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let reply = loop {
            match tokio::time::timeout_at(deadline, socket.next()).await {
                Ok(Some(Ok(Message::Text(text)))) => break serde_json::from_str::<Value>(&text).unwrap_or_default(),
                Ok(Some(Ok(Message::Ping(_)))) => continue,
                Ok(Some(Ok(Message::Close(_)))) => return Err("Too many pairing codes were requested. Try again in a few minutes.".into()),
                _ => return Err("The dashboard did not send a code.".into()),
            }
        };
        let (Some(code), Some(seconds)) = (reply["code"].as_str(), reply["expiresIn"].as_u64()) else {
            return Err("The dashboard did not send a code.".into());
        };
        if seconds == 0 || Instant::now().checked_add(Duration::from_secs(seconds)).is_none() {
            return Err("Invalid pairing code lifetime.".into());
        }
        let code = code.to_owned();
        set(&self.state, |s| { s.code = Some(code.clone()); s.code_until = Some(Instant::now() + Duration::from_secs(seconds)); });
        let (origin, state, wake) = (self.origin.clone(), self.state.clone(), self.wake.clone());
        let mut held = self.hold.subscribe();
        let task = tauri::async_runtime::spawn(async move {
            // Disconnect or the emergency lock abandons a pairing still waiting for its code: nothing is saved.
            let outcome = tokio::select! {
                biased;
                _ = held.wait_for(|on| *on) => Err("Pairing was cancelled on this computer.".to_string()),
                done = timeout(Duration::from_secs(seconds), await_enrollment(&mut socket, &origin)) =>
                    done.unwrap_or_else(|_| Err("The code expired. Select Pair for a new one.".into())),
            };
            set(&state, |s| {
                s.code = None;
                s.code_until = None;
                match &outcome {
                    Ok(()) => { s.paired = true; s.problem = None; }
                    Err(problem) => s.problem = Some(problem.clone()),
                }
            });
            if outcome.is_ok() {
                wake.notify_one();
            }
        });
        *enrollment = Some(task);
        Ok(code)
    }
}

/// Waits for the owner to enter the code. Pings are answered while waiting.
async fn await_enrollment<S>(socket: &mut S, origin: &str) -> Result<(), String>
where
    S: StreamExt<Item = Result<Message, tungstenite::Error>> + SinkExt<Message> + Unpin,
{
    loop {
        match timeout(SILENCE, socket.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let data: Value = serde_json::from_str(&text).unwrap_or_default();
                if data["op"] != "enrolled" {
                    continue;
                }
                let credential = DeviceCredential {
                    device_id: data["deviceId"].as_str().unwrap_or_default().to_owned(),
                    credential: data["credential"].as_str().unwrap_or_default().to_owned(),
                };
                if !credential.valid() {
                    return Err("The dashboard sent an invalid credential. Select Pair to try again.".into());
                }
                if crate::settings::locked() {
                    return Err("Remote access is locked on this computer. Unlock it, then pair again.".into());
                }
                return credstore::save(origin, &credential);
            }
            Ok(Some(Ok(Message::Ping(_)))) => {
                let _ = socket.flush().await;
            }
            Ok(Some(Ok(Message::Close(Some(frame))))) if u16::from(frame.code) == CODE_EXPIRED => {
                return Err("The code expired. Select Pair for a new one.".into());
            }
            Ok(Some(Ok(_))) => {}
            _ => return Err("Pairing was interrupted. Select Pair for a new code.".into()),
        }
    }
}

enum Ended {
    Revoked(Option<oneshot::Sender<()>>),
    Replaced,
    Dropped(&'static str),
    /// This computer dropped the link: Disconnect or the emergency lock.
    Held,
}

/// Keeps the host connected while Remote runs: reconnects with backoff, forgets a revoked credential.
async fn supervise(origin: String, state: Shared, wake: Arc<Notify>, mut hold: watch::Receiver<bool>) {
    let mut backoff = 1u64;
    loop {
        // Held (Disconnect or the lock): no connection at all until released. The lock is checked too, so a
        // bridge never connects while it is on, whatever its own flag says.
        if *hold.borrow() || crate::settings::locked() {
            set(&state, |s| { s.connected = false; s.control = None; s.removing = false; s.clear_stream(); s.set_running(false); });
            if *hold.borrow() {
                if hold.wait_for(|h| !*h).await.is_err() { return; }
            } else {
                tokio::select! {
                    _ = sleep(Duration::from_secs(1)) => {}
                    _ = wake.notified() => {}
                }
            }
            continue;
        }
        let Some(credential) = credstore::load(&origin) else {
            set(&state, |s| { s.paired = false; s.connected = false; s.control = None; s.removing = false; s.clear_stream(); });
            wake.notified().await;
            continue;
        };
        set(&state, |s| s.paired = true);
        let started = Instant::now();
        let ended = session(&origin, &credential, &state, &mut hold).await;
        set(&state, |s| { s.connected = false; s.control = None; s.removing = false; s.clear_stream(); });
        match ended {
            Ended::Revoked(ack) => {
                let deleted = credstore::delete(&origin);
                set(&state, |s| {
                    s.paired = false;
                    s.set_running(false);
                    s.problem = ack.is_none().then(|| "This computer was removed from the dashboard. Select Pair to add it again.".into());
                });
                if let Some(ack) = ack { let _ = ack.send(()); }
                if !deleted {
                    set(&state, |s| s.problem = Some("Removed from the dashboard. Could not clear the saved credential. Retrying...".into()));
                    sleep(Duration::from_secs(10)).await;
                }
            }
            Ended::Held => {
                backoff = 1;
                set(&state, |s| s.problem = None);
            }
            Ended::Replaced => {
                set(&state, |s| s.problem = Some("Another Remote app connected as this computer. Reopen Remote to take over.".into()));
                wake.notified().await;
            }
            Ended::Dropped(problem) => {
                if started.elapsed() > Duration::from_secs(30) {
                    backoff = 1;
                }
                set(&state, |s| s.problem = Some(problem.into()));
                tokio::select! {
                    _ = sleep(Duration::from_secs(backoff)) => {}
                    _ = wake.notified() => {}
                }
                backoff = (backoff * 2).min(30);
            }
        }
    }
}

/// `uptime` is the computer's. The engine's is sent only while it runs; `os` only when Windows names itself.
/// Without Share system details, only what the dashboard needs to work is sent: capture on or off, the computer's
/// uptime (the protocol requires it), the displays to choose from and this app's version for update checks.
fn health(enabled: bool, state: &Shared) -> Message {
    let policy = state.lock().unwrap().policy;
    let share = policy.share_health;
    let stats = crate::platform::stats();
    let mut report = if share { json!(stats) } else { json!({ "uptime": stats.uptime }) };
    report["op"] = json!("health");
    report["enabled"] = json!(enabled);
    report["localAllow"] = json!({ "input": policy.allow.input, "elevated": policy.allow.elevated,
        "displays": policy.allow.displays, "audio": policy.allow.audio });
    report["version"] = json!(env!("CARGO_PKG_VERSION"));
    if share {
        report["appUptime"] = json!(crate::platform::app_uptime());
        #[cfg(windows)]
        { report["hardware"] = crate::platform::hardware().clone(); }
        if let Some(seconds) = enabled.then(|| state.lock().unwrap().engine_seconds()).flatten() {
            report["engineUptime"] = json!(seconds);
        }
        if let Some(os) = crate::platform::os_name() {
            report["os"] = json!(os);
        }
    }
    // What this computer encodes, for the dashboard's automatic codec. Not private, and needed to stream well.
    if let Some(codecs) = encoder_codecs() {
        report["codecs"] = codecs.clone();
    }
    // This app's policy passes native touch lines and the engine it installs with (pinned at or after the engine's
    // native touch) makes them a touch screen. Dashboards send fingers as native touch only to hosts that say so;
    // older hosts, which drop the lines, keep their viewers on mouse emulation.
    report["nativeTouch"] = json!(true);
    // Power actions this computer allows now (power.rs). Empty unless opted in here and outside the lock.
    report["power"] = json!(crate::power::advertised());
    // Whether the owner may open a terminal now (terminal.rs). False unless allowed here and outside the lock.
    report["terminal"] = json!(crate::terminal::advertised());
    // Network details for Wake-on-LAN and whether this computer relays (wake.rs). Absent unless Share system details
    // or waking others is on.
    if let Some(wake) = crate::wake::report(share) { report["wake"] = wake; }
    let mut monitors = crate::platform::monitors();
    monitors.truncate(64); // dashboard protocol limit
    report["monitors"] = json!(monitors);
    Message::text(report.to_string())
}

/// The engine's own report of what it can encode (`remote-engine probe`), asked once per run in the background. The
/// probe asks the encoder APIs and captures nothing. None until it answers, and for good when it cannot.
fn encoder_codecs() -> Option<&'static Value> {
    static CODECS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let Ok(path) = engine_path() else { return };
        std::thread::spawn(move || {
            if let Some(codecs) = probe_codecs(&path) {
                let _ = CODECS.set(codecs);
            }
        });
    });
    CODECS.get()
}

fn probe_codecs(path: &Path) -> Option<Value> {
    let mut cmd = std::process::Command::new(path);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    let mut child = cmd
        .arg("probe")
        .env_remove("REMOTE_UPDATE_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // A failed probe may have printed a partial or default report: trust none of it.
    if !status.success() {
        return None;
    }
    let mut out = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(child.stdout.take()?, 8192), &mut out).ok()?;
    codec_report(out.trim())
}

/// Only the fields and codec names the dashboard reads, so nothing else the engine prints can reach it.
fn codec_report(raw: &str) -> Option<Value> {
    let report: Value = serde_json::from_str(raw).ok()?;
    let list = |key: &str| -> Option<Vec<&str>> {
        let items = report.get(key)?.as_array()?;
        let names: Vec<&str> = items.iter().filter_map(Value::as_str).filter(|c| matches!(*c, "av1" | "hevc" | "h264")).collect();
        (names.len() == items.len() && items.len() <= 3).then_some(names)
    };
    let codecs = list("codecs")?;
    let yuv444 = list("yuv444")?;
    let mut out = json!({ "codecs": codecs, "hardware": report.get("hardware")?.as_bool()?, "yuv444": yuv444, "hdr": report.get("hdr")?.as_bool()? });
    // The GPUs that encode, for the owner's encoder GPU choice (engine README "Encoder GPU choice"). Older engines list
    // none, and a malformed list is dropped whole, without costing the codecs.
    let gpus = report.get("gpus").and_then(Value::as_array).and_then(|items| {
        (items.len() <= 8).then_some(())?;
        items.iter().map(|gpu| {
            let name = gpu.get("name")?.as_str()?;
            let number = gpu.get("number")?.as_u64()?;
            let own: Vec<&str> = gpu.get("codecs")?.as_array()?.iter().filter_map(Value::as_str).filter(|c| matches!(*c, "av1" | "hevc" | "h264")).collect();
            let ok = !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control) && (1..=16).contains(&number)
                && !own.is_empty() && own.len() == gpu.get("codecs")?.as_array()?.len() && own.len() <= 3;
            ok.then(|| json!({ "name": name, "number": number, "codecs": own }))
        }).collect::<Option<Vec<Value>>>()
    });
    if let Some(gpus) = gpus {
        out["gpus"] = Value::Array(gpus);
    }
    Some(out)
}

/// The engine's answer to `stats` (a type 5 record, engine README "Stream statistics", version 1), cut to the fields
/// the dashboard reads: whole numbers or decimals, never negative, null only where the engine may report none.
/// Anything else, or a report from another version, is dropped, so nothing else the engine writes reaches the dashboard.
fn engine_stats(raw: &[u8]) -> Option<String> {
    const NUMBERS: [&str; 14] = ["windowMs", "captured", "encoded", "capturedFps", "encodedFps", "captureDuplicates",
        "captureTimeouts", "encodedRepeats", "preEncodeDrops", "cadenceSkips", "encoderDrops", "encoderQueueOverflows",
        "encoderQueueDepth", "encodeSamples"];
    const NULLABLE: [&str; 4] = ["captureMissed", "encodeMsAvg", "encodeMsP95", "hostInputToEncodeMs"];
    if raw.len() > ENGINE_STATS_MAX { return None; }
    let report: Value = serde_json::from_slice(raw).ok()?;
    let count = |v: &Value| v.as_f64().filter(|n| n.is_finite() && (0.0..=1e12).contains(n)).map(|_| v.clone());
    if report.get("version")?.as_u64()? != 1 { return None; }
    let display = report.get("displayId")?.as_i64().filter(|d| (-1..=1_000_000).contains(d))?;
    let mut out = serde_json::Map::new();
    out.insert("version".into(), json!(1));
    out.insert("displayId".into(), json!(display));
    for key in NUMBERS {
        out.insert(key.into(), count(report.get(key)?)?);
    }
    for key in NULLABLE {
        let value = match report.get(key) { None | Some(Value::Null) => Value::Null, Some(v) => count(v)? };
        out.insert(key.into(), value);
    }
    Some(Value::Object(out).to_string())
}
/// The longest statistics record forwarded. Keep it equal to ENGINE_STATS_MAX in packages/engine-client.
const ENGINE_STATS_MAX: usize = 2048;

async fn session(origin: &str, credential: &DeviceCredential, state: &Shared, hold: &mut watch::Receiver<bool>) -> Ended {
    let Ok(url) = endpoint(origin, "/api/host") else { return Ended::Dropped("Invalid dashboard address.") };
    let Ok(mut request) = url.as_str().into_client_request() else { return Ended::Dropped("Invalid dashboard address.") };
    let (Ok(auth), Ok(id)) = (format!("Bearer {}", credential.credential).parse(), credential.device_id.parse()) else {
        return Ended::Revoked(None);
    };
    request.headers_mut().insert("Authorization", auth);
    request.headers_mut().insert("X-Remote-Device", id);
    let mut socket = match timeout(Duration::from_secs(10), connect_async(request)).await {
        Ok(Ok((socket, _))) => socket,
        // Only the dashboard's explicit answer means the device was removed. Any other refusal (a proxy, a
        // dashboard started with the wrong account file) is retried and the credential is kept.
        Ok(Err(tungstenite::Error::Http(r)))
            if r.status() == 401 && r.headers().get("x-remote-credential").is_some_and(|v| v == "revoked") => return Ended::Revoked(None),
        Ok(Err(tungstenite::Error::Http(_))) => return Ended::Dropped("The dashboard refused the connection. Retrying…"),
        _ => return Ended::Dropped("Cannot reach the dashboard. Reconnecting…"),
    };
    let (tx, mut commands) = mpsc::unbounded_channel();
    let mut validated = false;
    let mut enabled = false;
    let mut removal = None;
    let mut heartbeat = tokio::time::interval(Duration::from_secs(5));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut pending_power: Option<crate::power::Scheduled> = None;
    // Outbound frames and health reports must never reset the inbound watchdog.
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut process: Option<Engine> = None;
    // What the active stream may do. Set at each start, before the engine launches.
    let mut allowed = Permissions::NONE;
    // The access the dashboard sent with the start, to read a later permissions change the same way.
    let mut granted_access = String::new();
    let (out, mut frames) = mpsc::channel::<(Arc<str>, Option<Vec<u8>>)>(4);
    // Clipboard and file transfer for the active stream (transfer.rs). It checks the dashboard's permissions, this
    // computer's own switches and the lock on every message, and ends with the stream.
    let mut transfers = crate::transfer::Transfers::new(crate::settings::locked);
    // The owner's terminal (terminal.rs). It ends when this session does, whatever the reason.
    let mut terminals = crate::terminal::Terminals::new(crate::settings::locked);
    loop {
        // Whatever ended the stream (stop, removal, hold, a failed engine) ends its transfer and removes partial files.
        transfers.sync(process.as_ref().map(|p| p.id.as_str()));
        let reply = tokio::select! {
            _ = tokio::time::sleep_until(deadline) => return Ended::Dropped("Dashboard timed out. Reconnecting..."),
            // The guard from wait_for is released inside the block, so releasing a hold never waits on this task.
            true = async { hold.wait_for(|h| *h).await.is_ok() } => {
                // Capture and the terminal end first: dropping them stops the engine and the shell at once. Then the
                // dashboard hears it.
                let reason = if crate::settings::locked() { crate::terminal::Reason::Locked } else { crate::terminal::Reason::Disconnected };
                terminals.end(reason, None);
                if let Some(p) = process.take() {
                    let ended = Message::text(format!("ended {}", p.id));
                    drop(p);
                    let _ = timeout(Duration::from_secs(1), socket.send(ended)).await;
                }
                for msg in terminals.drain() {
                    let _ = timeout(Duration::from_secs(1), socket.send(Message::text(msg))).await;
                }
                let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
                return Ended::Held;
            }
            Some(command) = commands.recv() => {
                match command {
                    Control::Enabled(on) => {
                        enabled = on;
                        if !on {
                            if let Some(p) = process.take() {
                                let ended = Message::text(format!("ended {}", p.id));
                                drop(p);
                                if !matches!(timeout(Duration::from_secs(5), socket.send(ended)).await, Ok(Ok(()))) {
                                    return Ended::Dropped("Dashboard disconnected.");
                                }
                            }
                        }
                        health(enabled, state)
                    }
                    Control::Unpair(ack) => {
                        process = None;
                        terminals.end(crate::terminal::Reason::Disconnected, None);
                        removal = Some(ack);
                        deadline = tokio::time::Instant::now() + Duration::from_secs(10);
                        Message::text("unpair")
                    }
                }
            }
            _ = heartbeat.tick(), if validated && removal.is_none() => health(enabled, state),
            _ = async { tokio::time::sleep_until(pending_power.as_ref().unwrap().ready).await },
                if pending_power.is_some() && removal.is_none() => {
                let request = pending_power.take().unwrap();
                let state = state.clone();
                let hold = hold.clone();
                tokio::task::spawn_blocking(move || {
                    let held = *hold.borrow();
                    if request.run(held).is_err() {
                        set(&state, |s| s.record("power request canceled or failed"));
                    }
                });
                continue;
            }
            text = terminals.next(), if validated && removal.is_none() => Message::text(text),
            frame = transfers.next(), if validated && removal.is_none() && process.is_some() => match frame {
                crate::transfer::Out::Text(text) => Message::text(text),
                crate::transfer::Out::Binary(bytes) => Message::binary(bytes),
            },
            Some((id, frame)) = frames.recv() => {
                if process.as_ref().is_none_or(|p| p.id != id.as_ref()) { continue; }
                if let Some(bytes) = frame { Message::binary(bytes) }
                else { process = None; set(state, LinkState::clear_stream); Message::text(format!("ended {id}")) }
            }
            msg = socket.next() => {
                if validated && removal.is_none() { deadline = tokio::time::Instant::now() + SILENCE; }
                let msg = match msg {
                    Some(Ok(msg)) => msg,
                    _ => return Ended::Dropped("Lost the connection to the dashboard. Reconnecting…"),
                };
                match msg {
                    Message::Ping(_) => { if !matches!(timeout(Duration::from_secs(5), socket.flush()).await, Ok(Ok(()))) { return Ended::Dropped("Lost the connection to the dashboard. Reconnecting…"); } continue; }
                    Message::Close(frame) => {
                        return match frame.map(|f| u16::from(f.code)) {
                            Some(REMOVED) => Ended::Revoked(removal),
                            Some(REPLACED) => Ended::Replaced,
                            _ => Ended::Dropped("The dashboard closed the connection. Reconnecting…"),
                        };
                    }
                    Message::Text(raw) => {
                        let Ok(data) = serde_json::from_str::<Value>(&raw) else { continue; };
                        let id = data["id"].as_str().unwrap_or_default();
                        match data["op"].as_str() {
                            Some("paired") if !validated => {
                                validated = true;
                                deadline = tokio::time::Instant::now() + SILENCE;
                                // Dashboards from before the field speak protocol 1.
                                let protocol = data["protocol"].as_u64().map_or(Some(1), |p| u32::try_from(p).ok());
                                set(state, |s| {
                                    s.dashboard_protocol = protocol;
                                    s.connected = true;
                                    s.problem = None;
                                    s.control = Some(tx.clone());
                                    // Start automatically: once per launch, only for a paired computer the
                                    // dashboard has just confirmed, and never under the lock.
                                    if std::mem::take(&mut s.auto_pending) && !crate::settings::locked() && engine_path().is_ok() {
                                        s.record("engine started automatically");
                                        s.set_running(true);
                                    }
                                    enabled = s.running && !crate::settings::locked();
                                });
                                heartbeat.reset();
                                health(enabled, state)
                            }
                            Some("start") => {
                                let (running, local) = { let s = state.lock().unwrap(); (s.running, s.policy.allow) };
                                if !validated || !enabled || removal.is_some() || process.is_some() || !running || crate::settings::locked() {
                                    Message::text(format!("ended {id}"))
                                } else {
                                    // The dashboard's grant, narrowed by this computer. Anything it can't read counts as refused.
                                    granted_access = data["access"].as_str().unwrap_or_default().to_owned();
                                    allowed = Permissions::granted(&granted_access, &data["permissions"]).and(local);
                                    let access = allowed.engine_access();
                                    let options = allowed.engine_options(data["options"].as_str().unwrap_or_default());
                                    if let (Ok(engine), Some(options)) = (engine_path(), options) {
                                        process = Engine::launch(&engine, id, access, &options, out.clone()).await;
                                    }
                                    // Always shown here, whatever the dashboard asks: the person at this computer must know.
                                    set(state, |s| {
                                        if process.is_some() && s.running {
                                            s.streaming = true;
                                            s.viewer = data["viewer"].as_str().map(str::to_owned);
                                            s.access = Some(access.to_owned());
                                            s.permissions = Some(allowed);
                                        }
                                    });
                                    if process.is_some() {
                                        // What the stream may do after this computer's limits, not the dashboard's raw grant.
                                        transfers.begin(id, &json!({ "clipboard": allowed.clipboard, "files": allowed.files }));
                                        continue;
                                    }
                                    Message::text(format!("ended {id}"))
                                }
                            }
                            Some("stop") => {
                                if process.as_ref().is_some_and(|p| p.id == id) {
                                    process = None;
                                    set(state, LinkState::clear_stream);
                                }
                                continue;
                            }
                            Some("input") => {
                                if let Some(p) = process.as_mut().filter(|p| p.id == id) {
                                    let Some(line) = data["line"].as_str() else { continue; };
                                    // Input this stream may not send is dropped here, before the engine sees it.
                                    // Nothing queued behind an emergency lock or Disconnect reaches the engine.
                                    if !allowed.allows_line(line) || *hold.borrow() || crate::settings::locked() { continue; }
                                    if line.len() > 64 || line.contains(['\n', '\r']) || !matches!(timeout(Duration::from_secs(1), p.input.write_all(format!("{line}\n").as_bytes())).await, Ok(Ok(()))) {
                                        process = None;
                                        set(state, LinkState::clear_stream);
                                        Message::text(format!("ended {id}"))
                                    } else { continue; }
                                } else { continue; }
                            }
                            Some("stats") => {
                                // The owner's stats overlay asks about once a second (devices.ts limits who and how
                                // often). Asked of the engine only with Share system details on, at most twice a second.
                                // Older engines ignore the line and the overlay shows nothing from the host.
                                let share = state.lock().unwrap().policy.share_health;
                                if let Some(p) = process.as_mut().filter(|p| p.id == id) {
                                    if !share || *hold.borrow() || crate::settings::locked()
                                        || p.asked_stats.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) { continue; }
                                    p.asked_stats = Some(Instant::now());
                                    if !matches!(timeout(Duration::from_secs(1), p.input.write_all(b"stats\n")).await, Ok(Ok(()))) {
                                        process = None;
                                        set(state, LinkState::clear_stream);
                                        Message::text(format!("ended {id}"))
                                    } else { continue; }
                                } else { continue; }
                            }
                            Some("permissions") => {
                                // A live change to this stream's permissions, applied at once: a transfer it no longer
                                // allows stops before the next message is read.
                                // It can only narrow what the stream started with, and is read against this computer's limits now.
                                if process.as_ref().is_some_and(|p| p.id == id) {
                                    let local = state.lock().unwrap().policy.allow;
                                    allowed = allowed.intersect(Permissions::granted(&granted_access, &data["permissions"]).and(local));
                                    set(state, |s| if s.streaming { s.permissions = Some(allowed); });
                                    transfers.permissions(id, &json!({ "clipboard": allowed.clipboard, "files": allowed.files }));
                                }
                                continue;
                            }
                            Some("transfer") => {
                                if validated && removal.is_none() { transfers.on_text(id, &data["msg"]); }
                                continue;
                            }
                            Some(op) if op.starts_with("terminal-") => {
                                // Checked by terminal.rs against the opt-in, the lock, replay and its limits.
                                terminals.on_text(op, &data, validated && removal.is_none() && !*hold.borrow());
                                continue;
                            }
                            Some("wake") => {
                                // A magic packet for another computer on this network, checked by wake.rs against the
                                // opt-in, the lock, replay, its rate limit and this computer's own networks.
                                let (answer, event) = crate::wake::handle(&data, validated && removal.is_none() && !*hold.borrow());
                                if let Some(event) = event { set(state, |s| s.record(event)); }
                                Message::text(answer)
                            }
                            Some("power") => {
                                // One of three fixed actions, checked by power.rs against the opt-in, the lock and replay.
                                // Schedule only after sending the answer. This connection owns the grace period.
                                let (answer, action) = crate::power::handle(&data, validated && removal.is_none() && !*hold.borrow(), pending_power.is_some());
                                if !matches!(timeout(Duration::from_secs(5), socket.send(Message::text(answer))).await, Ok(Ok(()))) {
                                    return Ended::Dropped("Lost the connection to the dashboard. Reconnecting…");
                                }
                                if let Some(action) = action {
                                    set(state, |s| s.record(action.event()));
                                    pending_power = Some(crate::power::Scheduled::new(action, &data));
                                }
                                continue;
                            }
                            _ => continue,
                        }
                    }
                    Message::Binary(frame) => {
                        if validated && removal.is_none() { transfers.on_binary(&frame); }
                        continue;
                    }
                    _ => continue,
                }
            }
        };
        if !matches!(timeout(Duration::from_secs(5), socket.send(reply)).await, Ok(Ok(()))) {
            return Ended::Dropped("Lost the connection to the dashboard. Reconnecting…");
        }
    }
}

// Dropping the session kills capture, including on disconnect, Stop and app exit.
struct Engine {
    id: String,
    child: Option<tokio::process::Child>,
    input: tokio::process::ChildStdin,
    /// When the engine was last asked for statistics.
    asked_stats: Option<Instant>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Closing stdin lets the native session restore the host audio and release keys.
        // Keep kill_on_drop as a backstop for a blocked encoder.
        if let Some(mut child) = self.child.take() {
            tokio::spawn(async move {
                let _ = timeout(Duration::from_secs(2), child.wait()).await;
            });
        }
    }
}

impl Engine {
    async fn launch(
        path: &Path,
        id: &str,
        access: &str,
        options: &str,
        out: mpsc::Sender<(Arc<str>, Option<Vec<u8>>)>,
    ) -> Option<Self> {
        if !matches!(access, "full" | "user" | "view")
            || id.len() != 32
            || !id.is_ascii()
            || options.len() > 1024
            || options.contains(['\r', '\n'])
        {
            return None;
        }
        let mut prefix = Vec::new();
        for offset in (0..32).step_by(2) {
            prefix.push(u8::from_str_radix(&id[offset..offset + 2], 16).ok()?);
        }
        let mut cmd = Command::new(path);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let mut child = cmd
            .arg(access)
            .env_remove("REMOTE_UPDATE_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut input = child.stdin.take()?;
        let mut stdout = child.stdout.take()?;
        input
            .write_all(format!("{options}\n").as_bytes())
            .await
            .ok()?;
        let stream: Arc<str> = Arc::from(id);
        tokio::spawn(async move {
            while let Ok(n) = stdout.read_u32().await {
                if !(2..=16_777_217).contains(&n) {
                    break;
                }
                let mut packet = vec![0; 16 + n as usize];
                packet[..16].copy_from_slice(&prefix);
                if stdout.read_exact(&mut packet[16..]).await.is_err() {
                    break;
                }
                // Statistics travel on only as the known fields (engine_stats). A malformed report is skipped.
                if packet[16] == 5 {
                    let Some(report) = engine_stats(&packet[17..]) else { continue };
                    packet.truncate(17);
                    packet.extend_from_slice(report.as_bytes());
                }
                if out.send((stream.clone(), Some(packet))).await.is_err() {
                    break;
                }
            }
            let _ = out.send((stream, None)).await;
        });
        Some(Self {
            id: id.to_owned(),
            input,
            child: Some(child),
            asked_stats: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::{
        handshake::server::{Request, Response},
        protocol::CloseFrame,
    };

    #[test]
    fn protocol_matches_the_dashboard_package() {
        let shared = include_str!("../../../packages/shared/releases.ts");
        assert!(shared.contains(&format!("export const BRIDGE_PROTOCOL = {BRIDGE_PROTOCOL};")));
    }

    #[test]
    fn engine_uptime_counts_only_while_running() {
        let mut s = LinkState::default();
        assert_eq!(s.engine_seconds(), None);
        s.set_running(true);
        assert_eq!(s.engine_seconds(), Some(0));
        s.running_since = Some(Instant::now() - Duration::from_secs(90));
        s.set_running(true);
        assert_eq!(s.engine_seconds(), Some(90), "starting again keeps the clock");
        s.set_running(false);
        assert_eq!(s.engine_seconds(), None);
    }

    #[tokio::test]
    async fn offline_unpair_forgets_locally_and_stops_the_bridge() {
        // A port nobody listens on: the bridge stays disconnected.
        let origin = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", listener.local_addr().unwrap())
        };
        let bridge = Bridge::start(&origin, Policy::default(), false, false).unwrap();
        set(&bridge.state, |s| { s.paired = true; s.set_running(true); });
        assert!(bridge.unpair().await.is_err(), "the online path still needs the dashboard");
        bridge.forget().unwrap();
        let s = bridge.state();
        assert!(!s.paired && !s.running && s.engine_uptime.is_none());
        assert!(credstore::load(&origin).is_none());
        set(&bridge.state, |s| s.connected = true);
        assert!(bridge.forget().is_err(), "a connected dashboard removes the device itself");
    }

    #[tokio::test]
    async fn regenerating_closes_previous_enrollment_and_counts_down() {
        timeout(Duration::from_secs(8), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let bridge = Bridge::start(&origin, Policy::default(), false, false).unwrap();
            assert!(bridge.enable(true).is_err());
            assert!(bridge.unpair().await.is_err());
            let listener = &listener;
            let serve_code = |code: &'static str| async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut server = tokio_tungstenite::accept_async(stream).await.unwrap();
                let hello = server.next().await.unwrap().unwrap();
                let request: Value = serde_json::from_str(hello.to_text().unwrap()).unwrap();
                assert_eq!(request["op"], "enroll");
                server
                    .send(Message::text(
                        json!({"op":"code", "code":code,"expiresIn":2}).to_string(),
                    ))
                    .await
                    .unwrap();
                server
            };
            let (one, mut first) =
                tokio::join!(bridge.pair("Test", "desktop"), serve_code("AAAAA-AAAAA"));
            assert_eq!(one.unwrap(), "AAAAA-AAAAA");
            assert_eq!(bridge.state().code_expires_in, Some(2));
            let (two, _second) =
                tokio::join!(bridge.pair("Test", "desktop"), serve_code("BBBBB-BBBBB"));
            assert_eq!(two.unwrap(), "BBBBB-BBBBB");
            assert!(!matches!(first.next().await, Some(Ok(Message::Text(_)))));
            assert_eq!(bridge.state().code.as_deref(), Some("BBBBB-BBBBB"));
            sleep(Duration::from_millis(2100)).await;
            assert!(bridge.state().code.is_none());
            assert!(bridge.state().code_expires_in.is_none());
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn disabled_host_distinguishes_revocation_from_transport_failure() {
        for close in [REMOVED, 1011] {
            timeout(Duration::from_secs(5), async {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let origin = format!("http://{}", listener.local_addr().unwrap());
                let task = tokio::spawn(async move {
                    let credential = DeviceCredential {
                        device_id: "a".repeat(32),
                        credential: "b".repeat(43),
                    };
                    let (_hold, mut held) = watch::channel(false);
                    session(&origin, &credential, &Shared::default(), &mut held).await
                });
                let (stream, _) = listener.accept().await.unwrap();
                let mut server = tokio_tungstenite::accept_async(stream).await.unwrap();
                server
                    .send(Message::text(r#"{"op":"paired"}"#))
                    .await
                    .unwrap();
                let report = server.next().await.unwrap().unwrap();
                let report: Value = serde_json::from_str(report.to_text().unwrap()).unwrap();
                assert_eq!(report["enabled"], false);
                // Without Share system details: only what the dashboard needs.
                assert!(report["uptime"].is_u64() && report["monitors"].is_array() && report["version"].is_string());
                for private in ["cpu", "memory", "appUptime", "engineUptime", "os", "hardware"] {
                    assert!(report.get(private).is_none(), "{private} was shared");
                }
                server
                    .close(Some(CloseFrame {
                        code: close.into(),
                        reason: "".into(),
                    }))
                    .await
                    .unwrap();
                let ended = task.await.unwrap();
                if close == REMOVED {
                    assert!(matches!(ended, Ended::Revoked(None)));
                } else {
                    assert!(matches!(ended, Ended::Dropped(_)));
                }
            })
            .await
            .unwrap();
        }
    }

    #[test]
    fn codec_report_keeps_only_known_fields() {
        let full = r#"{"codecs":["av1","hevc","h264"],"hardware":true,"yuv444":["hevc","h264"],"hdr":true,"gpu":"x"}"#;
        assert_eq!(
            codec_report(full).unwrap(),
            json!({ "codecs": ["av1", "hevc", "h264"], "hardware": true, "yuv444": ["hevc", "h264"], "hdr": true })
        );
        assert_eq!(codec_report(r#"{"codecs":[],"hardware":false,"yuv444":[],"hdr":false}"#).unwrap()["codecs"], json!([]));
        for bad in ["", "null", r#"{"codecs":["vp9"],"hardware":true,"yuv444":[],"hdr":false}"#,
            r#"{"codecs":["h264"],"hardware":"yes","yuv444":[],"hdr":false}"#, r#"{"codecs":["h264"],"hardware":true}"#] {
            assert!(codec_report(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn codec_report_passes_only_well_formed_gpus() {
        let base = r#""codecs":["hevc","h264"],"hardware":true,"yuv444":[],"hdr":false"#;
        let good = format!(r#"{{{base},"gpus":[{{"name":"NVIDIA GeForce RTX 3060","number":1,"codecs":["hevc","h264"],"extra":1}}]}}"#);
        assert_eq!(codec_report(&good).unwrap()["gpus"], json!([{ "name": "NVIDIA GeForce RTX 3060", "number": 1, "codecs": ["hevc", "h264"] }]));
        let long = "x".repeat(129);
        for gpus in [r#"[{"name":"","number":1,"codecs":["h264"]}]"#, r#"[{"name":"A","number":0,"codecs":["h264"]}]"#,
            r#"[{"name":"A","number":17,"codecs":["h264"]}]"#, r#"[{"name":"A","number":1,"codecs":["vp9"]}]"#,
            r#"[{"name":"A","number":1,"codecs":[]}]"#, r#"[{"name":"A\u0007","number":1,"codecs":["h264"]}]"#, r#""x""#,
            &format!(r#"[{{"name":"{long}","number":1,"codecs":["h264"]}}]"#)] {
            let report = codec_report(&format!(r#"{{{base},"gpus":{gpus}}}"#)).expect("codecs survive a bad GPU list");
            assert!(report.get("gpus").is_none(), "{gpus}");
        }
    }

    #[test]
    fn engine_stats_keeps_only_known_fields() {
        let full = r#"{"version":1,"displayId":0,"windowMs":1002,"captured":3600,"encoded":3610,"capturedFps":59.9,
            "encodedFps":60.1,"captureMissed":4,"captureDuplicates":0,"captureTimeouts":12,"encodedRepeats":10,
            "preEncodeDrops":2,"cadenceSkips":1,"encoderDrops":0,"encoderQueueOverflows":3,"encoderQueueDepth":1,
            "encodeSamples":60,"encodeMsAvg":2.5,"encodeMsP95":4.75,"hostInputToEncodeMs":null,"path":"C:\\x"}"#;
        let report: Value = serde_json::from_str(&engine_stats(full.as_bytes()).unwrap()).unwrap();
        assert_eq!(report["encodedFps"], json!(60.1));
        assert_eq!(report["encodeMsP95"], json!(4.75));
        assert_eq!(report["hostInputToEncodeMs"], Value::Null);
        assert_eq!(report["captureMissed"], json!(4));
        assert!(report.get("path").is_none(), "unknown fields stay on this computer");
        assert_eq!(report.as_object().unwrap().len(), 20);
        // Nullable fields may be missing; the rest may not.
        let sparse = full.replace(r#""captureMissed":4,"#, "");
        assert_eq!(serde_json::from_str::<Value>(&engine_stats(sparse.as_bytes()).unwrap()).unwrap()["captureMissed"], Value::Null);
        for bad in [String::new(), "null".into(), "[]".into(), full.replace(r#""version":1"#, r#""version":2"#),
            full.replace(r#""encoded":3610,"#, ""), full.replace(r#""encoderDrops":0"#, r#""encoderDrops":-1"#),
            full.replace(r#""encodeMsAvg":2.5"#, r#""encodeMsAvg":"2.5""#), full.replace(r#""displayId":0"#, r#""displayId":-2"#),
            format!("{{\"version\":1,\"pad\":\"{}\"}}", "x".repeat(ENGINE_STATS_MAX))] {
            assert!(engine_stats(bad.as_bytes()).is_none(), "{bad}");
        }
    }

    #[tokio::test]
    async fn control_survives_stop_and_requires_removal_ack() {
        timeout(Duration::from_secs(15), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let state = Shared::default();
            state.lock().unwrap().policy = Policy { allow: Permissions::ALL, share_health: true };
            let shared = state.clone();
            let task = tokio::spawn(async move {
                let credential = DeviceCredential {
                    device_id: "a".repeat(32),
                    credential: "b".repeat(43),
                };
                let (_hold, mut held) = watch::channel(false);
                session(&origin, &credential, &shared, &mut held).await
            });
            let (stream, _) = listener.accept().await.unwrap();
            let mut server =
                tokio_tungstenite::accept_hdr_async(stream, |req: &Request, resp: Response| {
                    assert_eq!(req.uri().path(), "/api/host");
                    assert_eq!(
                        req.headers()["Authorization"],
                        format!("Bearer {}", "b".repeat(43))
                    );
                    assert_eq!(req.headers()["X-Remote-Device"], "a".repeat(32));
                    Ok(resp)
                })
                .await
                .unwrap();
            assert!(!state.lock().unwrap().connected);
            server
                .send(Message::text(r#"{"op":"paired","protocol":2}"#))
                .await
                .unwrap();
            let report = |m: Message, expected: bool| {
                let json: Value = serde_json::from_str(m.to_text().unwrap()).unwrap();
                assert_eq!(json["op"], "health");
                assert_eq!(json["enabled"], expected);
                assert!(json["uptime"].is_u64() && json["monitors"].is_array());
                assert!(json["appUptime"].is_u64());
                assert_eq!(json["version"], env!("CARGO_PKG_VERSION"));
                assert_eq!(json["nativeTouch"], true, "dashboards send native touch only to hosts that say so");
                // Started through the control channel only: the window never started the engine, so no engine uptime.
                assert!(json.get("engineUptime").is_none());
            };
            report(server.next().await.unwrap().unwrap(), false);
            assert_eq!(state.lock().unwrap().dashboard_protocol, Some(2));
            let control = state.lock().unwrap().control.clone().unwrap();
            control.send(Control::Enabled(true)).unwrap();
            report(server.next().await.unwrap().unwrap(), true);
            control.send(Control::Enabled(false)).unwrap();
            report(server.next().await.unwrap().unwrap(), false);
            server
                .send(Message::text(r#"{"op":"start","id":"blocked"}"#))
                .await
                .unwrap();
            assert_eq!(
                server.next().await.unwrap().unwrap(),
                Message::text("ended blocked")
            );
            report(server.next().await.unwrap().unwrap(), false);
            let (tx, mut rx) = oneshot::channel();
            control.send(Control::Unpair(tx)).unwrap();
            assert_eq!(
                server.next().await.unwrap().unwrap(),
                Message::text("unpair")
            );
            assert!(matches!(
                rx.try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            ));
            server
                .close(Some(CloseFrame {
                    code: REMOVED.into(),
                    reason: "".into(),
                }))
                .await
                .unwrap();
            let Ended::Revoked(Some(ack)) = task.await.unwrap() else {
                panic!("missing confirmation")
            };
            ack.send(()).unwrap();
            rx.await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn holding_drops_the_link_at_once_and_keeps_it_down() {
        timeout(Duration::from_secs(10), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let state = Shared::default();
            let shared = state.clone();
            let (hold, mut held) = watch::channel(false);
            let task = tokio::spawn(async move {
                let credential = DeviceCredential { device_id: "a".repeat(32), credential: "b".repeat(43) };
                session(&origin, &credential, &shared, &mut held).await
            });
            let (stream, _) = listener.accept().await.unwrap();
            let mut server = tokio_tungstenite::accept_async(stream).await.unwrap();
            server.send(Message::text(r#"{"op":"paired"}"#)).await.unwrap();
            server.next().await.unwrap().unwrap();
            assert!(state.lock().unwrap().connected);
            let started = Instant::now();
            hold.send_replace(true);
            assert!(matches!(task.await.unwrap(), Ended::Held));
            assert!(started.elapsed() < Duration::from_secs(2), "dropped at once");
            // The dashboard sees the connection end.
            loop {
                match server.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => continue,
                }
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_held_bridge_never_connects_or_pairs() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let bridge = Bridge::start(&origin, Policy::default(), true, true).unwrap();
        assert!(bridge.held());
        assert!(!bridge.state.lock().unwrap().auto_pending, "a held start never arms Start automatically");
        assert!(bridge.pair("Test", "desktop").await.is_err());
        assert!(bridge.enable(true).is_err());
        assert!(timeout(Duration::from_millis(1500), listener.accept()).await.is_err(), "no connection while held");
        bridge.hold(false);
        assert!(!bridge.held());
        bridge.hold(true);
        bridge.enable(false).unwrap();
        let events: Vec<_> = bridge.state().events.iter().map(|e| e.1).collect();
        assert!(events.contains(&"disconnected on this computer") && events.contains(&"reconnect requested"));
    }
}
