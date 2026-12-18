//! The host's link to its dashboard.
//!
//! Pair opens /api/enroll and shows the one-time code the dashboard issues. When the owner enters
//! it, or this computer enters the code from the dashboard's Add device, the dashboard sends this computer its own credential over that same connection, and
//! Windows Credential Manager keeps it (see credstore.rs). The host then connects to /api/host
//! with it and reconnects by itself after any drop. Removing the device in the dashboard revokes
//! the credential, and the host forgets it. No shared key exists, and nothing secret reaches the
//! webview.
use crate::{credstore::DeviceCredential, revocations::Queue};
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
    sync::{Notify, mpsc, watch},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{self, Message, client::IntoClientRequest, handshake::client::Response},
};

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// Opens the dashboard link over the shared rustls configuration (src/tls.rs), or over a pinned one when this app
/// holds a pin for that dashboard. Loopback `ws://` stays plain.
pub(crate) async fn connect_async<R: IntoClientRequest + Unpin>(request: R) -> Result<(Socket, Response), tungstenite::Error> {
    let request = request.into_client_request()?;
    let config = crate::tls::config_for(&request_origin(&request)).map_err(|e| tungstenite::Error::Io(std::io::Error::other(e)))?;
    connect_async_tls_with_config(request, None, false, Some(Connector::Rustls(config))).await
}

/// Connects with this TLS configuration, whatever pins this app holds.
async fn connect_with<R: IntoClientRequest + Unpin>(request: R, config: Arc<rustls::ClientConfig>) -> Result<(Socket, Response), tungstenite::Error> {
    connect_async_tls_with_config(request, None, false, Some(Connector::Rustls(config))).await
}

/// The https origin a wss request goes to, as dashboard::normalize spells it, or "" for anything else.
fn request_origin(request: &tungstenite::handshake::client::Request) -> String {
    let Ok(mut url) = reqwest::Url::parse(&request.uri().to_string()) else { return String::new() };
    if url.scheme() != "wss" || url.set_scheme("https").is_err() {
        return String::new();
    }
    url.origin().ascii_serialization()
}

/// Whether a connection failed because the server's certificate was refused (untrusted, or not the pinned key).
fn certificate_refused(error: &tungstenite::Error) -> bool {
    let tungstenite::Error::Io(io) = error else { return false };
    matches!(io.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()), Some(rustls::Error::InvalidCertificate(_)))
}

const UNTRUSTED: &str = "Windows doesn't trust this dashboard's certificate. If it runs on this network with its own certificate, enter the code from its Add device instead.";
const WRONG_KEY: &str = "This dashboard's certificate isn't the one this computer paired with. If the dashboard was reinstalled, open Settings, choose Run tests, then Forget this pairing, and pair again with a new code from Add device.";
const LINK_KEY: &str = "This dashboard's certificate doesn't match the link, so nothing was sent. Get a new link from Add device, or enter its code instead.";
const BAD_CERTIFICATE: &str = "The dashboard's certificate couldn't be read. Check that the address is the dashboard's.";
const UNTRUSTED_PUBLIC: &str = "Windows doesn't trust this dashboard's certificate. Give the dashboard a certificate Windows trusts, or pair using its address on this network, such as 192.168.1.20:8443.";

/// What to tell someone about a refused certificate: a key other than the pinned one, one that couldn't be read, or
/// one Windows doesn't trust (tls.rs). `from_link`: the pin came from a pairing link, not from pairing earlier.
fn certificate_message(error: &tungstenite::Error, origin: &str, from_link: bool) -> String {
    let why = match error {
        tungstenite::Error::Io(io) => io.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()),
        _ => None,
    };
    match why {
        Some(rustls::Error::InvalidCertificate(why)) if crate::tls::pin_mismatch(why) => if from_link { LINK_KEY } else { WRONG_KEY },
        Some(rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding)) => BAD_CERTIFICATE,
        _ if crate::tls::pinnable(origin) => UNTRUSTED,
        _ => UNTRUSTED_PUBLIC,
    }
    .to_string()
}

// Close codes from apps/dashboard/server/devices.ts.
const REPLACED: u16 = 4000;
const REMOVED: u16 = 4401;
const CODE_EXPIRED: u16 = 4408;
const PAIRING_DENIED: u16 = 4403;
/// Close.denied: the dashboard refused an Add device code.
const CODE_REFUSED: u16 = 4003;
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
            .map_err(|_| "Cannot locate Remote Host.")?
            .with_file_name(if cfg!(windows) { "remote-engine.exe" } else { "remote-engine" }),
    };
    if engine.is_absolute() && engine.is_file() {
        Ok(engine)
    } else {
        Err(format!("Remote Engine is missing. Reinstall Remote Host, or put remote-engine.exe in {}.", engine.parent().map_or("the app folder".into(), |p| p.display().to_string())))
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
    pub code: Option<String>,
    pub code_expires_in: Option<u64>,
    /// The dashboard offered Pair on device for the code shown: the window may offer to open it in the browser.
    pub pair_in_browser: bool,
    pub problem: Option<String>,
    #[serde(skip)]
    code_until: Option<Instant>,
    /// The Pair on device request id for the code shown. It stays in Rust: the window only asks to open the page.
    #[serde(skip)]
    request: Option<String>,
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

    fn clear_code(&mut self) {
        self.code = None;
        self.code_until = None;
        self.request = None;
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
    /// Send a health report now: the displays changed (virtual_display.rs).
    Refresh,
    DisplaysChanged(String, Option<String>),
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
    revocations: Arc<Queue>,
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
    pub fn start(origin: &str, policy: Policy, held: bool, auto: bool, revocations: Arc<Queue>) -> Result<Self, String> {
        endpoint(origin, "/api/host")?;

        let state: Shared = Arc::new(Mutex::new(LinkState {
            paired: revocations.active(origin).is_some(),
            policy,
            auto_pending: auto && !held,
            ..Default::default()
        }));
        let wake = Arc::new(Notify::new());
        let (hold, held_rx) = watch::channel(held);
        let supervisor = tauri::async_runtime::spawn(supervise(origin.to_owned(), state.clone(), wake.clone(), held_rx, revocations.clone()));
        Ok(Self { origin: origin.to_owned(), state, wake, hold, supervisor, revocations, enrollment: tokio::sync::Mutex::new(None) })
    }

    /// Drops the link at once, ending any stream, and keeps it down until released. Releasing reconnects.
    pub fn hold(&self, on: bool) {
        if on {
            set(&self.state, |s| {
                s.auto_pending = false;
                s.set_running(false);
                s.clear_stream();
                s.clear_code();
            });
        }
        if self.hold.send_replace(on) != on {
            set(&self.state, |s| s.record(if on { "disconnected on this computer" } else { "reconnect requested" }));
        }
        if !on {
            self.wake.notify_one();
        }
    }

    pub fn resume_after_support(&self, running: bool) {
        set(&self.state, |s| s.auto_pending = running);
        self.hold(false);
    }

    pub fn held(&self) -> bool {
        *self.hold.borrow()
    }

    /// A running engine cannot safely change its input or audio privileges in place.
    pub fn refresh(&self) {
        if let Some(tx) = &self.state.lock().unwrap().control { let _ = tx.send(Control::Refresh); }
    }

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
            s.clear_code();
        }
        let mut view = s.clone();
        view.pair_in_browser = s.code.is_some() && s.request.is_some();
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
            if !s.connected {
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

    /// Saves a revocation before bringing down the current host link.
    pub fn unpair(&self) -> Result<(), String> {
        self.revocations.enqueue(&self.origin)?;
        self.hold(true);
        self.supervisor.abort();
        set(&self.state, |s| {
            s.record("unpair requested");
            s.paired = false;
            s.connected = false;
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
        if self.revocations.active(&self.origin).is_some() {
            return Err("This computer is already paired. Remove it in the dashboard to pair again.".into());
        }
        set(&self.state, |s| { s.clear_code(); s.problem = None; });
        let url = endpoint(&self.origin, "/api/enroll")?;
        let (mut socket, _) = timeout(Duration::from_secs(10), connect_async(url.as_str()))
            .await
            .map_err(|_| "The dashboard timed out.")?
            .map_err(|e| match e {
                tungstenite::Error::Http(r) if r.status() == 429 => "Too many pairing codes were requested from this network. Try again in a few minutes.".to_string(),
                // The host-shows-code flow is only for a dashboard Windows trusts, or one this app already pinned.
                e if certificate_refused(&e) => certificate_message(&e, &self.origin, false),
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
        let (Some(code), Some(seconds)) = (reply["code"].as_str().and_then(format_code), reply["expiresIn"].as_u64()) else {
            return Err("The dashboard did not send a code.".into());
        };
        if seconds == 0 || Instant::now().checked_add(Duration::from_secs(seconds)).is_none() {
            return Err("Invalid pairing code lifetime.".into());
        }
        // Older dashboards send no request: then only the code pairs.
        let request = reply["request"].as_str().filter(|r| valid_request(r)).map(str::to_owned);
        set(&self.state, |s| {
            s.code = Some(code.clone());
            s.code_until = Some(Instant::now() + Duration::from_secs(seconds));
            s.request = request;
        });
        self.revocations.dashboard_contact(&self.origin);
        let revocations = self.revocations.clone();
        let (origin, state, wake) = (self.origin.clone(), self.state.clone(), self.wake.clone());
        let mut held = self.hold.subscribe();
        let task = tauri::async_runtime::spawn(async move {
            // Disconnect or the emergency lock abandons a pairing still waiting for its code: nothing is saved.
            let outcome = tokio::select! {
                biased;
                _ = held.wait_for(|on| *on) => Err("Pairing was cancelled on this computer.".to_string()),
                done = timeout(Duration::from_secs(seconds), await_enrollment(&mut socket, &origin, &revocations, None)) =>
                    done.unwrap_or_else(|_| Err("The code expired. Select Pair for a new one.".into())),
            };
            set(&state, |s| {
                s.clear_code();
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

    /// The dashboard this bridge links to.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Pairs with a code from the dashboard's Add device: the dashboard checks it and sends the credential at once.
    /// Any code this computer was showing stops working. `link_pin` is the certificate pin a pairing link carried.
    ///
    /// Which way the code travels depends on what this app knows about the dashboard's certificate (tls.rs):
    /// - a pin, from the link or from an earlier pairing: only that key is accepted, and the code is sent over it;
    /// - no pin, and Windows trusts the certificate (or loopback http): the code is sent as it always was;
    /// - no pin, and an untrusted certificate on this network: the code is never sent. The pinned enroll proves both
    ///   sides know it, bound to the key this app saw, and that key becomes the pin once the dashboard's proof checks out.
    ///
    /// Returns the pin to keep for this dashboard, if any. It is also in force for this app's connections at once.
    pub async fn pair_with_code(&self, name: &str, kind: &str, code: &str, link_pin: Option<&str>) -> Result<Option<String>, String> {
        let mut enrollment = self.enrollment.lock().await;
        if let Some(task) = enrollment.take() {
            task.abort();
            let _ = task.await;
        }
        if *self.hold.borrow() {
            return Err("Reconnect to the dashboard before pairing.".into());
        }
        if self.revocations.active(&self.origin).is_some() {
            return Err("This computer is already paired. Remove it in the dashboard to pair again.".into());
        }
        set(&self.state, |s| { s.clear_code(); s.problem = None; });
        let pin = enroll(&self.origin, name, kind, code, link_pin, &self.revocations).await?;
        if let Some(pin) = &pin {
            crate::tls::set_pin(&self.origin, Some(pin))?;
        }
        set(&self.state, |s| { s.paired = true; s.problem = None; });
        self.revocations.dashboard_contact(&self.origin);
        self.wake.notify_one();
        Ok(pin)
    }

    /// The dashboard page where the owner confirms the code shown now (Pair on device).
    pub fn pair_page(&self) -> Result<reqwest::Url, String> {
        let request = self.state.lock().unwrap().request.clone()
            .ok_or("Select Pair first. This dashboard may be too old to confirm in the browser: enter the code in Add device.")?;
        pair_page(&self.origin, &request)
    }
}

/// https://dashboard/devices/pair?request=<id>, on the dashboard's own origin.
pub fn pair_page(origin: &str, request: &str) -> Result<reqwest::Url, String> {
    if !valid_request(request) {
        return Err("Invalid pairing request.".into());
    }
    endpoint(origin, "/")?;
    let mut url = reqwest::Url::parse(origin.trim()).map_err(|_| "Invalid dashboard address.")?;
    // The app reaches a local dashboard at 127.0.0.1, but the browser must open the address the dashboard was set up
    // with: plain http is only allowed for `localhost` (REMOTE_ORIGIN), and the dashboard refuses a sign-in or other
    // change whose Origin is any other spelling, such as http://127.0.0.1:5173.
    if url.scheme() == "http" && url.host_str() == Some("127.0.0.1") {
        url.set_host(Some("localhost")).map_err(|_| "Invalid dashboard address.")?;
    }
    url.set_path("/devices/pair");
    url.query_pairs_mut().append_pair("request", request);
    Ok(url)
}

/// A Pair on device request id: 32 random bytes in unpadded base64url.
fn valid_request(request: &str) -> bool {
    request.len() == 43 && request.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Crockford base32, as the dashboard draws codes: no I, L, O or U.
const CODE_ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A pairing code as the window shows it, XXXXX-XXXXX, or None unless it is exactly 10 Crockford base32 characters.
/// Spaces and dashes are ignored, and lower case is read as upper case.
pub fn format_code(raw: &str) -> Option<String> {
    let code: String = raw.chars().filter(|c| *c != '-' && !c.is_whitespace()).map(|c| c.to_ascii_uppercase()).collect();
    (code.len() == 10 && code.chars().all(|c| CODE_ALPHABET.contains(c))).then(|| format!("{}-{}", &code[..5], &code[5..]))
}

/// What the pinned enroll checks before anything is saved: the dashboard's proof for this code, nonce and key.
struct Proof<'a> {
    code: &'a str,
    nonce: &'a str,
    pin: &'a str,
}

/// Redeems Add device's code at `origin` (see Bridge::pair_with_code) and saves the credential. Returns the pin to
/// keep. Usable without a bridge, so other flows that start from a code or link can share it.
pub(crate) async fn enroll(origin: &str, name: &str, kind: &str, code: &str, link_pin: Option<&str>, revocations: &Queue) -> Result<Option<String>, String> {
    let (credential, pin, _) = redeem_code(origin, name, kind, code, link_pin, false).await?;
    if crate::settings::locked() {
        return Err("Remote access is locked on this computer. Unlock it, then pair again.".into());
    }
    revocations.save_active(origin, &credential)?;
    Ok(pin)
}

/// The shared TLS enrollment exchange. The caller chooses whether the result is ever persisted.
pub(crate) async fn redeem_code(origin: &str, name: &str, kind: &str, code: &str, link_pin: Option<&str>, support: bool)
    -> Result<(DeviceCredential, Option<String>, Value), String>
{
    let url = endpoint(origin, "/api/enroll")?;
    let known = link_pin.map(str::to_owned).or_else(|| crate::tls::pin_for(origin)).filter(|_| url.scheme() == "wss");
    let seen = Arc::new(Mutex::new(None));
    let config = match &known {
        Some(_) if !crate::tls::pinnable(origin) => return Err("Only a dashboard on this network can use its own certificate.".into()),
        Some(pin) => crate::tls::pinned_config(pin),
        None if url.scheme() == "wss" => crate::tls::capturing_config(seen.clone()),
        None => crate::tls::client_config(),
    }?;
    let (mut socket, _) = timeout(Duration::from_secs(10), connect_with(url.as_str(), config))
        .await
        .map_err(|_| "The dashboard timed out.")?
        .map_err(|e| match e {
            tungstenite::Error::Http(r) if r.status() == 429 => "Too many attempts from this network. Try again in a few minutes.".to_string(),
            e if certificate_refused(&e) => certificate_message(&e, origin, link_pin.is_some()),
            _ => "Cannot reach the dashboard. Check that it is running.".to_string(),
        })?;
    let seen = seen.lock().unwrap().take();
    let first_contact = match (&known, seen) {
        (Some(_), _) | (None, None) => None,
        (None, Some(seen)) if seen.trusted => None,
        (None, Some(seen)) => Some(seen.pin),
    };
    let Some(pin_seen) = first_contact else {
        // A pinned or trusted connection: the dashboard is who it says, so the code itself may go.
        socket
            .send(Message::text(json!({ "op": "enroll", "name": name, "type": kind, "code": code, "support": support }).to_string()))
            .await
            .map_err(|_| "The dashboard closed the connection.")?;
        let (credential, data) = timeout(Duration::from_secs(15), enrollment_reply(&mut socket, None))
            .await
            .unwrap_or_else(|_| Err("The dashboard did not answer. Try again.".into()))?;
        return Ok((credential, known, data));
    };
    if !crate::tls::pinnable(origin) {
        let _ = socket.close(None).await;
        return Err(UNTRUSTED_PUBLIC.into());
    }
    if support && crate::tls::valid_pin(code) {
        return Err("This link is missing the dashboard certificate. Ask the helper for a fresh link.".into());
    }
    let normalized: String = code.chars().filter(|c| *c != '-').collect();
    socket
        .send(Message::text(json!({ "op": "enroll", "pinned": true, "name": name, "type": kind, "support": support }).to_string()))
        .await
        .map_err(|_| "The dashboard closed the connection.")?;
    let nonce = timeout(Duration::from_secs(10), challenge(&mut socket)).await.unwrap_or_else(|_| Err("The dashboard did not answer. Try again.".into()))?;
    let id = crate::tls::enroll_id(&normalized, &nonce, &pin_seen);
    socket
        .send(Message::text(json!({ "op": "redeem", "id": id }).to_string()))
        .await
        .map_err(|_| "The dashboard closed the connection.")?;
    let proof = Proof { code: &normalized, nonce: &nonce, pin: &pin_seen };
    let (credential, data) = timeout(Duration::from_secs(15), enrollment_reply(&mut socket, Some(proof)))
        .await
        .unwrap_or_else(|_| Err("The dashboard did not answer. Try again.".into()))?;
    Ok((credential, Some(pin_seen), data))
}

/// The pinned enroll's nonce: 32 random bytes as unpadded base64url, from the dashboard's first answer.
async fn challenge<S>(socket: &mut S) -> Result<String, String>
where
    S: StreamExt<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => {
                let data: Value = serde_json::from_str(&text).unwrap_or_default();
                return match (data["op"].as_str(), data["nonce"].as_str()) {
                    (Some("challenge"), Some(nonce)) if valid_request(nonce) => Ok(nonce.to_owned()),
                    _ => Err("The dashboard answered in a way this app doesn't know. Update the dashboard.".into()),
                };
            }
            Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == CODE_REFUSED =>
                return Err("This dashboard can't pair over its own certificate. Update Remote Server, or give it a certificate Windows trusts.".into()),
            Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 1013 =>
                return Err("Too many attempts from this network. Wait ten minutes, then try again.".into()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            _ => return Err("Pairing was interrupted. Try again.".into()),
        }
    }
}

/// Waits for the owner to enter the code. Pings are answered while waiting. With `proof`, the dashboard must prove
/// it holds the key this app saw before anything is saved.
async fn await_enrollment<S>(socket: &mut S, origin: &str, revocations: &Queue, proof: Option<Proof<'_>>) -> Result<(), String>
where
    S: StreamExt<Item = Result<Message, tungstenite::Error>> + SinkExt<Message> + Unpin,
{
    let (credential, _) = enrollment_reply(socket, proof).await?;
    if crate::settings::locked() {
        return Err("Remote access is locked on this computer. Unlock it, then pair again.".into());
    }
    revocations.save_active(origin, &credential)
}

async fn enrollment_reply<S>(socket: &mut S, proof: Option<Proof<'_>>) -> Result<(DeviceCredential, Value), String>
where
    S: StreamExt<Item = Result<Message, tungstenite::Error>> + SinkExt<Message> + Unpin,
{
    loop {
        match timeout(SILENCE, socket.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let mut data: Value = serde_json::from_str(&text).unwrap_or_default();
                if data["op"] != "enrolled" {
                    continue;
                }
                if let Some(p) = &proof {
                    if !data["proof"].as_str().is_some_and(|sent| crate::tls::proof_matches(p.code, p.nonce, p.pin, sent)) {
                        return Err("The dashboard couldn't prove it holds the certificate this computer saw, so nothing was saved. Someone on this network may be in the way.".into());
                    }
                }
                let credential = DeviceCredential {
                    device_id: data["deviceId"].as_str().unwrap_or_default().to_owned(),
                    credential: data["credential"].as_str().unwrap_or_default().to_owned(),
                };
                if !credential.valid() {
                    return Err("The dashboard sent an invalid credential. Select Pair to try again.".into());
                }
                if let Some(fields) = data.as_object_mut() { fields.remove("credential"); }
                return Ok((credential, data));
            }
            Ok(Some(Ok(Message::Ping(_)))) => {
                let _ = socket.flush().await;
            }
            Ok(Some(Ok(Message::Close(Some(frame))))) if u16::from(frame.code) == CODE_EXPIRED => {
                return Err("The code expired. Select Pair for a new one.".into());
            }
            Ok(Some(Ok(Message::Close(Some(frame))))) if u16::from(frame.code) == 1013 => {
                return Err("Too many attempts from this network. Wait ten minutes, then try again.".into());
            }
            Ok(Some(Ok(Message::Close(Some(frame))))) if u16::from(frame.code) == CODE_REFUSED => {
                return Err("That code is wrong, used or expired. Get a new one in the dashboard's Add device.".into());
            }
            Ok(Some(Ok(Message::Close(Some(frame))))) if u16::from(frame.code) == PAIRING_DENIED => {
                return Err("Pairing was denied in the dashboard.".into());
            }
            Ok(Some(Ok(_))) => {}
            _ => return Err("Pairing was interrupted. Select Pair for a new code.".into()),
        }
    }
}

enum Ended {
    Revoked,
    Replaced,
    Dropped(&'static str),
    /// This computer dropped the link: Disconnect or the emergency lock.
    Held,
}

/// Keeps the host connected while Remote runs: reconnects with backoff, forgets a revoked credential.
async fn supervise(origin: String, state: Shared, wake: Arc<Notify>, mut hold: watch::Receiver<bool>, revocations: Arc<Queue>) {
    let mut backoff = 1u64;
    loop {
        // Held (Disconnect or the lock): no connection at all until released. The lock is checked too, so a
        // bridge never connects while it is on, whatever its own flag says.
        if *hold.borrow() || crate::settings::locked() {
            set(&state, |s| { s.connected = false; s.control = None; s.clear_stream(); s.set_running(false); });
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
        let Some(credential) = revocations.active(&origin) else {
            set(&state, |s| { s.paired = false; s.connected = false; s.control = None; s.clear_stream(); });
            wake.notified().await;
            continue;
        };
        set(&state, |s| s.paired = true);
        let started = Instant::now();
        let ended = session(&origin, &credential, &state, &mut hold, Some(&revocations)).await;
        set(&state, |s| { s.connected = false; s.control = None; s.clear_stream(); });
        match ended {
            Ended::Revoked => {
                let deleted = revocations.clear_active(&origin, &credential.device_id);
                // The pin goes with the pairing, so a reinstalled dashboard can be paired again with a typed code.
                let _ = crate::tls::set_pin(&origin, None);
                set(&state, |s| {
                    s.paired = false;
                    s.set_running(false);
                    s.problem = Some("This computer was removed from the dashboard. Select Pair to add it again.".into());
                });
                if !deleted {
                    set(&state, |s| s.problem = Some("Deleted from the dashboard. Could not clear the saved credential. Retrying...".into()));
                    sleep(Duration::from_secs(10)).await;
                }
            }
            Ended::Held => {
                backoff = 1;
                set(&state, |s| s.problem = None);
            }
            Ended::Replaced => {
                set(&state, |s| s.problem = Some("Another copy of Remote Host connected as this computer. Reopen Remote Host to take over.".into()));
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
fn health(enabled: bool, state: &Shared, support: bool) -> Message {
    let policy = state.lock().unwrap().policy;
    let share = policy.share_health;
    let stats = crate::platform::stats();
    let mut report = if share { json!(stats) } else { json!({ "uptime": stats.uptime }) };
    report["op"] = json!("health");
    use tauri::Manager;
    if let Some(host) = crate::APP.get().filter(|_| !support).and_then(|app| app.try_state::<crate::Host>()) {
        let device = host.device.lock().unwrap();
        report["identity"] = json!(&*device);
    }
    report["enabled"] = json!(enabled);
    // Already narrowed to the machine-wide level (main.rs Host::policy), which is sent too so the dashboard can say why.
    report["localAllow"] = json!({ "input": policy.allow.input, "elevated": policy.allow.elevated,
        "displays": policy.allow.displays, "audio": policy.allow.audio });
    report["level"] = json!(crate::level::current().name());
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
    report["liveAccess"] = json!(!support);
    // This app and its engine take `tune` (bridge.rs tune_line): bitrate, frame rate and picture size change on a
    // running stream. Dashboards use it, instead of reconnecting, to adapt to the connection and to a hidden tab.
    report["liveTune"] = json!(true);
    // Power actions this computer allows now (power.rs). Empty unless opted in here and outside the lock.
    if !support {
        report["power"] = json!(crate::power::advertised());
        // Whether the owner may open a terminal now (terminal.rs). False unless allowed here and outside the lock.
        report["terminal"] = json!(crate::terminal::advertised());
        // What the dashboard's file manager may do now (files.rs): browse and download, and add and change files.
        report["files"] = crate::files::advertised();
        // Network details for Wake-on-LAN and whether this computer relays (wake.rs). Absent unless Share system details
        // or waking others is on.
        if let Some(wake) = crate::wake::report(share) { report["wake"] = wake; }
    }
    let mut monitors = crate::platform::monitors();
    if !support { report["virtualDisplay"] = crate::virtual_display::report(&monitors); }
    monitors.truncate(64); // dashboard protocol limit
    report["monitors"] = json!(monitors);
    Message::text(report.to_string())
}

/// The engine's own report of what it can encode (`remote-engine probe`), asked once per run in the background. The
/// probe asks the encoder APIs and captures nothing. None until it answers, and for good when it cannot.
/// Whether `remote-engine probe` found a video encoder: None until it answered, and for good when it can't.
pub fn encoders_found() -> Option<bool> {
    encoder_codecs().map(|c| c["codecs"].as_array().is_some_and(|list| !list.is_empty()))
}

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
    let list = |object: &Value, key: &str| -> Option<Vec<String>> {
        let items = object.get(key)?.as_array()?;
        let names: Vec<String> = items.iter().filter_map(Value::as_str).filter(|c| matches!(*c, "av1" | "hevc" | "h264")).map(str::to_owned).collect();
        (names.len() == items.len() && items.len() <= 3).then_some(names)
    };
    let codecs = list(&report, "codecs")?;
    let yuv444 = list(&report, "yuv444")?;
    let mut out = json!({ "codecs": codecs, "hardware": report.get("hardware")?.as_bool()?, "yuv444": yuv444, "hdr": report.get("hdr")?.as_bool()? });
    if let Some(hdr) = list(&report, "hdrCodecs") { out["hdrCodecs"] = json!(hdr); }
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
            ok.then(|| {
                let mut gpu_report = json!({ "name": name, "number": number, "codecs": own });
                if let Some(hdr) = list(gpu, "hdrCodecs") { gpu_report["hdrCodecs"] = json!(hdr); }
                if let Some(chroma) = list(gpu, "yuv444") { gpu_report["yuv444"] = json!(chroma); }
                gpu_report
            })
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

fn settings_refusal(open: bool, op: &str, id: &str) -> Option<Message> {
    if !open { return None; }
    let reason = "Settings are open on this computer";
    let reply = match op {
        "terminal-open" => json!({"op":"terminal-closed", "id":id, "reason":"refused", "detail":reason}),
        "power" => json!({"op":"power-result", "id":id, "result":"refused", "reason":reason}),
        _ => return None,
    };
    Some(Message::text(reply.to_string()))
}

#[test]
fn settings_allow_streams_and_files_but_block_terminal_and_power() {
    for op in ["terminal-open", "power"] {
        assert!(settings_refusal(true, op, "request").unwrap().to_string().contains("Settings are open on this computer"));
        assert!(settings_refusal(false, op, "request").is_none());
    }
    assert!(settings_refusal(true, "start", "request").is_none());
    assert!(settings_refusal(true, "stop", "request").is_none());
    for op in ["files-open", "files", "transfer"] {
        assert!(settings_refusal(true, op, "request").is_none());
    }
}

pub(crate) fn host_request(origin: &str, path: &str, credential: &DeviceCredential) -> Result<tungstenite::handshake::client::Request, String> {
    let url = endpoint(origin, path)?;
    let mut request = url.as_str().into_client_request().map_err(|_| "Invalid dashboard address.")?;
    let auth = format!("Bearer {}", credential.credential).parse().map_err(|_| "Invalid host credential.")?;
    let id = credential.device_id.parse().map_err(|_| "Invalid host device ID.")?;
    request.headers_mut().insert("Authorization", auth);
    request.headers_mut().insert("X-Remote-Device", id);
    Ok(request)
}

async fn session(origin: &str, credential: &DeviceCredential, state: &Shared, hold: &mut watch::Receiver<bool>, revocations: Option<&Queue>) -> Ended {
    session_link(origin, credential, state, hold, revocations, None).await
}

pub(crate) async fn decline_support(origin: &str, credential: &DeviceCredential, pin: Option<&str>) {
    let Ok(mut request) = host_request(origin, "/api/host", credential) else { return };
    request.headers_mut().insert("x-remote-support", tungstenite::http::HeaderValue::from_static("deny"));
    let config = match pin {
        Some(pin) => crate::tls::pinned_config(pin),
        None => crate::tls::client_config(),
    };
    if let Ok(config) = config {
        let _ = timeout(Duration::from_secs(3), connect_with(request, config)).await;
    }
}

pub(crate) async fn support_link(origin: &str, credential: &DeviceCredential, pin: Option<&str>,
    mut hold: watch::Receiver<bool>, access: Permissions)
{
    let state = Arc::new(Mutex::new(LinkState { running: true, policy: Policy { allow: access, share_health: false }, ..Default::default() }));
    session_link(origin, credential, &state, &mut hold, None, Some(pin)).await;
}

async fn session_link(origin: &str, credential: &DeviceCredential, state: &Shared, hold: &mut watch::Receiver<bool>,
    revocations: Option<&Queue>, support_pin: Option<Option<&str>>) -> Ended
{
    let support = support_pin.is_some();
    if !credential.valid() { return Ended::Revoked; }
    let Ok(request) = host_request(origin, "/api/host", credential) else { return Ended::Dropped("Invalid dashboard address.") };
    let connect = async {
        match support_pin {
            Some(Some(pin)) => connect_with(request, crate::tls::pinned_config(pin).map_err(std::io::Error::other)?).await,
            Some(None) => connect_with(request, crate::tls::client_config().map_err(std::io::Error::other)?).await,
            None => connect_async(request).await,
        }
    };
    let mut socket = match timeout(Duration::from_secs(10), connect).await {
        Ok(Ok((socket, _))) => socket,
        // Only the dashboard's explicit answer means the device was removed. Any other refusal (a proxy, a
        // dashboard started with the wrong account file) is retried and the credential is kept.
        Ok(Err(tungstenite::Error::Http(r)))
            if r.status() == 401 && r.headers().get("x-remote-credential").is_some_and(|v| v == "revoked") => return Ended::Revoked,
        Ok(Err(tungstenite::Error::Http(_))) => return Ended::Dropped("The dashboard refused the connection. Retrying…"),
        _ => return Ended::Dropped("Cannot reach the dashboard. Reconnecting…"),
    };
    let (tx, mut commands) = mpsc::unbounded_channel();
    let mut validated = false;
    let mut enabled = false;
    let mut heartbeat = tokio::time::interval(Duration::from_secs(5));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut pending_power: Option<crate::power::Scheduled> = None;
    // Outbound frames and health reports must never reset the inbound watchdog.
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut privacy = crate::tray::Privacy::default();
    let mut process: Option<Engine> = None;
    let mut consent_task = None::<tokio::sync::oneshot::Receiver<(String, Option<Permissions>)>>;
    let mut support_prompt_until = None;
    let mut support_request = None::<String>;
    let mut consent = None::<(String, Permissions)>;
    let mut options = String::new();
    let mut recovering = None::<Instant>;
    // What the active stream may do. Set at each start, before the engine launches.
    let mut allowed = Permissions::NONE;
    // The access the dashboard sent with the start, to read a later permissions change the same way.
    let mut granted_access = String::new();
    let mut admin = false;
    let (out, mut frames) = mpsc::channel::<(Arc<str>, Option<Vec<u8>>)>(4);
    // Clipboard and file transfer for the active stream (transfer.rs). It checks the dashboard's permissions, this
    // computer's own switches and the lock on every message, and ends with the stream.
    let mut transfers = crate::transfer::Transfers::new(crate::settings::locked);
    // The owner's terminal (terminal.rs). It ends when this session does, whatever the reason.
    let mut terminals = crate::terminal::Terminals::new(crate::settings::locked);
    // The dashboard's file manager (files.rs). Dropping it with this session removes partial uploads.
    let mut files = crate::files::Files::new();
    loop {
        // Whatever ended the stream (stop, removal, hold, a failed engine) ends its transfer and removes partial files.
        if process.is_none() {
            recovering = None;
            privacy = Default::default();
        }
        transfers.sync(process.as_ref().map(|p| p.id.as_str()));
        let reply = tokio::select! {
            decision = async { consent_task.as_mut().unwrap().await }, if consent_task.is_some() => {
                consent_task = None;
                support_prompt_until = None;
                let Ok((id, granted)) = decision else { return Ended::Held };
                consent = granted.map(|granted| (id.clone(), granted));
                Message::text(json!({ "op": "support-consent", "id": id, "allow": granted.is_some(),
                    "clipboard": granted.is_some_and(|p| p.clipboard), "elevated": granted.is_some_and(|p| p.elevated) }).to_string())
            }
            _ = async { tokio::time::sleep_until(support_prompt_until.unwrap()).await }, if support_prompt_until.is_some() => {
                support_prompt_until = None;
                consent_task = None;
                let id = support_request.as_deref().unwrap();
                crate::support::stream_stopped(id);
                Message::text(json!({ "op": "support-consent", "id": id, "allow": false }).to_string())
            }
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
                if support { let _ = timeout(Duration::from_secs(1), socket.send(Message::text("support-end"))).await; }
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
                        health(enabled, state, support)
                    }
                    Control::DisplaysChanged(id, device) => {
                        if process.as_ref().is_some_and(|p| p.id == id) && !*hold.borrow() && !crate::settings::locked() {
                            // A capture can still be waiting for a removed output. Probe again on the
                            // same session, preserving its codec and falling back to the primary display.
                            recovering = Some(Instant::now());
                            if let Some(device) = device {
                                let monitors = crate::platform::monitors();
                                let display = remap_output(&device, monitors.iter().map(|m| m.device.as_str()));
                                options = select_output(&options, display);
                            }
                            process = Engine::replace(process.take(), &id, allowed, &granted_access, &options, out.clone()).await;
                            if process.is_none() {
                                set(state, LinkState::clear_stream);
                                if socket.send(Message::text(format!("ended {id}"))).await.is_err() {
                                    return Ended::Dropped("Dashboard disconnected.");
                                }
                            }
                        }
                        health(enabled, state, support)
                    }
                    Control::Refresh => {
                        if !validated { continue; }
                        health(enabled, state, support)
                    }
                }
            }
            _ = heartbeat.tick(), if validated => health(enabled, state, support),
            _ = async { tokio::time::sleep_until(pending_power.as_ref().unwrap().ready).await },
                if pending_power.is_some() => {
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
            text = terminals.next(), if validated => Message::text(text),
            frame = files.next(), if validated => match frame {
                crate::transfer::Out::Text(text) => Message::text(text),
                crate::transfer::Out::Binary(bytes) => Message::binary(bytes),
            },
            frame = transfers.next(), if validated && process.is_some() => match frame {
                crate::transfer::Out::Text(text) => Message::text(text),
                crate::transfer::Out::Binary(bytes) => Message::binary(bytes),
            },
            Some((id, frame)) = frames.recv() => {
                if process.as_ref().is_none_or(|p| !Arc::ptr_eq(&p.generation, &id)) { continue; }
                if let Some(bytes) = frame { Message::binary(bytes) }
                else if recovering.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) &&
                    !*hold.borrow() && !crate::settings::locked() {
                    sleep(Duration::from_millis(500)).await;
                    process = Engine::replace(process.take(), &id, allowed, &granted_access, &options, out.clone()).await;
                    if process.is_some() { continue; }
                    set(state, LinkState::clear_stream);
                    Message::text(format!("ended {id}"))
                }
                else { process = None; set(state, LinkState::clear_stream); Message::text(format!("ended {id}")) }
            }
            msg = socket.next() => {
                if validated { deadline = tokio::time::Instant::now() + SILENCE; }
                let msg = match msg {
                    Some(Ok(msg)) => msg,
                    _ => return Ended::Dropped("Lost the connection to the dashboard. Reconnecting…"),
                };
                match msg {
                    Message::Ping(_) => { if !matches!(timeout(Duration::from_secs(5), socket.flush()).await, Ok(Ok(()))) { return Ended::Dropped("Lost the connection to the dashboard. Reconnecting…"); } continue; }
                    Message::Close(frame) => {
                        return match frame.map(|f| u16::from(f.code)) {
                            Some(REMOVED) => Ended::Revoked,
                            Some(REPLACED) => Ended::Replaced,
                            _ => Ended::Dropped("The dashboard closed the connection. Reconnecting…"),
                        };
                    }
                    Message::Text(raw) => {
                        let Ok(data) = serde_json::from_str::<Value>(&raw) else { continue; };
                        let id = data["id"].as_str().unwrap_or_default();
                        let op = data["op"].as_str();
                        if !dashboard_may(op) || support && !matches!(op, Some("paired" | "start" | "stop" | "input" | "tune" | "permissions" | "transfer" | "support-request")) {
                            continue;
                        }
                        match data["op"].as_str() {
                            Some("support-request") if support && validated && process.is_none() && support_request.is_none() => {
                                support_request = Some(id.to_owned());
                                let local = state.lock().unwrap().policy.allow;
                                consent_task = Some(crate::support::request(id, data["access"].as_str(), local));
                                support_prompt_until = Some(tokio::time::Instant::now() + crate::support::WAIT);
                                continue;
                            }
                            Some("identity") if validated => {
                                crate::sync_identity(&data);
                                continue;
                            }
                            Some(op @ ("terminal-open" | "power")) if crate::tray::settings_tab_visible() => {
                                settings_refusal(true, op, id).unwrap()
                            }
                            Some("paired") if !validated => {
                                if let Some(queue) = revocations { queue.dashboard_contact(origin); }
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
                                health(enabled, state, support)
                            }
                            Some("start") => {
                                let (running, mut local) = { let s = state.lock().unwrap(); (s.running, s.policy.allow) };
                                if support {
                                    let Some((approved_id, granted)) = consent.take() else { return Ended::Held };
                                    if approved_id != id || !crate::support::live() { return Ended::Held; }
                                    local = local.intersect(granted);
                                }
                                if !validated || !enabled || process.is_some() || !running || crate::settings::locked() {
                                    Message::text(format!("ended {id}"))
                                } else {
                                    // The dashboard's grant, narrowed by this computer. Anything it can't read counts as refused.
                                    admin = if support { local.elevated } else { data["admin"] == true };
                                    granted_access = data["access"].as_str().unwrap_or_default().to_owned();
                                    if support && granted_access == "full" { granted_access = "elevated".into(); }
                                    allowed = Permissions::for_account(&granted_access, &data["permissions"], admin).and(local);
                                    if support { allowed = allowed.intersect(local); }
                                    let access = allowed.engine_access_for(&granted_access);
                                    options = data["options"].as_str().unwrap_or_default().to_owned();
                                    if privacy.apply(access).await.is_ok() {
                                        process = Engine::replace(None, id, allowed, &granted_access, &options, out.clone()).await;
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
                                        if support { crate::support::streaming(); }
                                        // What the stream may do after this computer's limits, not the dashboard's raw grant.
                                        transfers.begin(id, &json!({ "admin": admin, "clipboard": allowed.clipboard, "files": allowed.files }));
                                        continue;
                                    }
                                    Message::text(format!("ended {id}"))
                                }
                            }
                            Some("stop") => {
                                if support && support_request.as_deref() == Some(id) {
                                    support_request = None;
                                    support_prompt_until = None;
                                    consent_task = None;
                                    consent = None;
                                    crate::support::stream_stopped(id);
                                }
                                if process.as_ref().is_some_and(|p| p.id == id) {
                                    process = None;
                                    set(state, LinkState::clear_stream);
                                }
                                continue;
                            }
                            Some("input") => {
                                if let Some(p) = process.as_mut().filter(|p| p.id == id) {
                                    let Some(line) = data["line"].as_str() else { continue; };
                                    if support && (!crate::support::live() || line.starts_with("virtual ")) { continue; }
                    // The owner switching the virtual display. Handled here, never passed to the engine.
                    if line.starts_with("virtual ") {
                        let held = *hold.borrow();
                        let admitted = crate::virtual_display::Request::parse(line)
                            .ok_or("Unknown request.")
                            .and_then(|r| crate::virtual_display::admit_remote(r, allowed.displays, held));
                        match admitted {
                            Ok(job) => {
                                recovering = Some(Instant::now());
                                let session = id.to_owned();
                                let device = options.split_whitespace().nth(6).and_then(|n| n.parse::<usize>().ok())
                                    .map(|index| crate::platform::monitors().get(index).map(|m| m.device.clone()).unwrap_or_default());
                                set(state, |s| s.record(job.0.event()));
                                let (state, tx) = (state.clone(), tx.clone());
                                tokio::task::spawn_blocking(move || {
                                    if job.run().is_ok() {
                                        let _ = tx.send(Control::DisplaysChanged(session, device));
                                        return;
                                    }
                                    set(&state, |s| s.record("virtual display change failed"));
                                    // The display list changed: the dashboard hears it now, not at the next heartbeat.
                                    let _ = tx.send(Control::Refresh);
                                });
                            }
                            Err(reason) => {
                                crate::virtual_display::record_error(Some(reason.into()));
                                set(state, |s| s.record("virtual display request refused"));
                                let _ = tx.send(Control::Refresh);
                            }
                        }
                        continue;
                    }
                                    if let Some(display) = line.strip_prefix("display ").and_then(|s| s.parse::<i32>().ok()) {
                                        if allowed.displays { options = select_output(&options, display); }
                                    }
                                    // Input this stream may not send is dropped here, before the engine sees it.
                                    // Nothing queued behind an emergency lock or Disconnect reaches the engine.
                                    if !allowed.allows_line(line) || *hold.borrow() || crate::settings::locked() { continue; }
                                    if line.len() > 64 || line.contains(['\n', '\r']) || !matches!(timeout(Duration::from_secs(1), p.input.write_all(format!("{line}\n").as_bytes())).await, Ok(Ok(()))) {
                                        if recovering.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) { continue; }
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
                                        if recovering.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) { continue; }
                                        process = None;
                                        set(state, LinkState::clear_stream);
                                        Message::text(format!("ended {id}"))
                                    } else { continue; }
                                } else { continue; }
                            }
                            Some("tune") => {
                                // The viewer's runtime quality (bitrate, frame rate, picture size), passed on as one
                                // checked line. Not input and not private: any stream may ask, at most about five times
                                // a second. Engines from before it ignore the line and the stream keeps its quality.
                                if let Some(p) = process.as_mut().filter(|p| p.id == id) {
                                    let Some(line) = tune_line(&data, &options) else { continue; };
                                    if *hold.borrow() || crate::settings::locked()
                                        || p.asked_tune.is_some_and(|at| at.elapsed() < Duration::from_millis(200)) { continue; }
                                    p.asked_tune = Some(Instant::now());
                                    if !matches!(timeout(Duration::from_secs(1), p.input.write_all(format!("{line}\n").as_bytes())).await, Ok(Ok(()))) {
                                        if recovering.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) { continue; }
                                        process = None;
                                        set(state, LinkState::clear_stream);
                                        Message::text(format!("ended {id}"))
                                    } else { p.tune = Some(line); continue; }
                                } else { continue; }
                            }
                            Some("access") => {
                                if !validated || *hold.borrow() || crate::settings::locked()
                                    || !process.as_ref().is_some_and(|p| p.id == id) { continue; }
                                let local = state.lock().unwrap().policy.allow;
                                admin = data["admin"] == true;
                                granted_access = data["access"].as_str().unwrap_or_default().to_owned();
                                allowed = Permissions::for_account(&granted_access, &data["permissions"], admin).and(local);
                                let access = allowed.engine_access_for(&granted_access);
                                transfers.permissions(id, &json!({ "admin": admin, "clipboard": allowed.clipboard, "files": allowed.files }));
                                process = if privacy.apply(access).await.is_ok() {
                                    Engine::replace(process.take(), id, allowed, &granted_access, &options, out.clone()).await
                                } else { None };
                                if process.is_some() {
                                    set(state, |s| {
                                        s.access = Some(access.to_owned());
                                        s.permissions = Some(allowed);
                                    });
                                    continue;
                                }
                                set(state, LinkState::clear_stream);
                                Message::text(format!("ended {id}"))
                            }
                            Some("permissions") => {
                                // A live change to this stream's permissions, applied at once: a transfer it no longer
                                // allows stops before the next message is read.
                                // It can only narrow what the stream started with, and is read against this computer's limits now.
                                if process.as_ref().is_some_and(|p| p.id == id) {
                                    let local = state.lock().unwrap().policy.allow;
                                    allowed = allowed.intersect(Permissions::for_account(&granted_access, &data["permissions"], admin).and(local));
                                    set(state, |s| if s.streaming { s.permissions = Some(allowed); });
                                    transfers.permissions(id, &json!({ "admin": admin, "clipboard": allowed.clipboard, "files": allowed.files }));
                                }
                                continue;
                            }
                            Some("transfer") => {
                                if validated && (!support || crate::support::live()) { transfers.on_text(id, &data["msg"]); }
                                continue;
                            }
                            Some(op @ ("files-open" | "files-close" | "files")) => {
                                // Checked by files.rs against this computer's switches, the lock and its folder rules.
                                files.on_text(op, &data, validated && !*hold.borrow() && !crate::settings::locked());
                                continue;
                            }
                            Some(op @ ("terminal-open" | "terminal-input" | "terminal-resize" | "terminal-close")) => {
                                // Checked by terminal.rs against the opt-in, the lock, replay and its limits.
                                terminals.on_text(op, &data, validated && !*hold.borrow());
                                continue;
                            }
                            Some("wake") => {
                                // A magic packet for another computer on this network, checked by wake.rs against the
                                // opt-in, the lock, replay, its rate limit and this computer's own networks.
                                let (answer, event) = crate::wake::handle(&data, validated && !*hold.borrow());
                                if let Some(event) = event { set(state, |s| s.record(event)); }
                                Message::text(answer)
                            }
                            Some("power") => {
                                // One of three fixed actions, checked by power.rs against the opt-in, the lock and replay.
                                // Schedule only after sending the answer. This connection owns the grace period.
                                let (answer, action) = crate::power::handle(&data, validated && !*hold.borrow(), pending_power.is_some());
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
                        if validated && !support {
                            if frame.get(16) == Some(&0x12) { files.on_binary(&frame); } else { transfers.on_binary(&frame); }
                        }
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

/// What the dashboard may ask of this computer over the bridge, whoever is signed in there. Checking for and
/// installing an update of this app is not on the list: only the person at this computer starts one, from the app's
/// own window (main.rs check_update and install_update are window commands, and no remote page can reach them).
const DASHBOARD_OPS: &[&str] = &[
    "identity", "paired", "start", "stop", "input", "stats", "tune", "access", "permissions", "transfer", "wake", "power",
    "files-open", "files", "files-close", "terminal-open", "terminal-input", "terminal-resize", "terminal-close", "support-request",
];

fn dashboard_may(op: Option<&str>) -> bool {
    op.is_some_and(|op| DASHBOARD_OPS.contains(&op))
}

// Dropping the session kills capture, including on disconnect, Stop and app exit.
struct Engine {
    id: String,
    generation: Arc<str>,
    child: Option<tokio::process::Child>,
    input: tokio::process::ChildStdin,
    /// When the engine was last asked for statistics.
    asked_stats: Option<Instant>,
    /// The viewer's last runtime quality line (`adapt <kbps> <fps> <scale>`), written again to an engine that replaces this one.
    tune: Option<String>,
    /// When the engine was last given one, so a viewer cannot flood it.
    asked_tune: Option<Instant>,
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

fn remap_output<'a>(device: &str, mut outputs: impl Iterator<Item = &'a str>) -> i32 {
    outputs.position(|name| name == device).map_or(-1, |index| index as i32)
}

#[test]
fn follow_display_across_reordering_or_removal() {
    assert_eq!(remap_output("A", ["B", "A"].into_iter()), 1);
    assert_eq!(remap_output("A", ["B"].into_iter()), -1);
    assert_eq!(select_output("1 2 3 4 5 6 1 h264", -1), "1 2 3 4 5 6 -1 h264");
}

/// The engine line for the viewer's runtime quality change, or nothing when the request asks for more than the stream
/// started with or is out of range. The dashboard checks the same limits first; this keeps the engine safe from a
/// dashboard that does not. The start options are the settings line: field 2 is the frame rate, field 3 the bitrate.
fn tune_line(data: &Value, options: &str) -> Option<String> {
    let fields: Vec<&str> = options.split_whitespace().collect();
    let start_fps: u64 = fields.get(2)?.parse().ok()?;
    let start_kbps: u64 = fields.get(3)?.parse().ok()?;
    let kbps = data["kbps"].as_u64().filter(|n| (500..=start_kbps.min(250_000)).contains(n))?;
    let fps = match data["fps"].as_u64()? {
        0 => 0,
        n if (5..=240).contains(&n) && (start_fps == 0 || n <= start_fps) => n,
        _ => return None,
    };
    let scale = data["scale"].as_u64().filter(|n| (25..=100).contains(n))?;
    Some(format!("adapt {kbps} {fps} {scale}"))
}

#[test]
fn tune_lines_stay_inside_the_stream_settings() {
    let options = "1920 1080 60 20000 1 1 -1 h264";
    let line = |v: Value| tune_line(&v, options);
    assert_eq!(line(json!({"kbps": 6000, "fps": 30, "scale": 50})).as_deref(), Some("adapt 6000 30 50"));
    assert_eq!(line(json!({"kbps": 20000, "fps": 0, "scale": 100})).as_deref(), Some("adapt 20000 0 100"));
    assert_eq!(line(json!({"kbps": 20001, "fps": 30, "scale": 50})), None, "more than the stream started with");
    assert_eq!(line(json!({"kbps": 499, "fps": 30, "scale": 50})), None);
    assert_eq!(line(json!({"kbps": 6000, "fps": 61, "scale": 50})), None, "faster than the stream started");
    assert_eq!(line(json!({"kbps": 6000, "fps": 4, "scale": 50})), None);
    assert_eq!(line(json!({"kbps": 6000, "fps": 30, "scale": 24})), None);
    assert_eq!(line(json!({"kbps": 6000, "fps": 30, "scale": 101})), None);
    assert_eq!(line(json!({"kbps": "6000", "fps": 30, "scale": 50})), None);
    assert_eq!(line(json!({"kbps": 6000, "fps": 30})), None);
    // A stream that follows the display (0 fps) may be capped at any rate in range.
    assert_eq!(tune_line(&json!({"kbps": 6000, "fps": 144, "scale": 50}), "1920 1080 0 20000 1 1").as_deref(), Some("adapt 6000 144 50"));
    assert_eq!(tune_line(&json!({"kbps": 6000, "fps": 30, "scale": 50}), "bad"), None);
}

fn select_output(options: &str, display: i32) -> String {
    let mut fields: Vec<_> = options.split_whitespace().collect();
    let number = display.to_string();
    if let Some(output) = fields.get_mut(6) { *output = &number; }
    fields.join(" ")
}

impl Engine {
    async fn replace(old: Option<Self>, id: &str, allowed: Permissions, granted: &str, options: &str,
        out: mpsc::Sender<(Arc<str>, Option<Vec<u8>>)>) -> Option<Self> {
        let mut tune = None;
        if let Some(mut old) = old {
            tune = old.tune.take();
            let mut child = old.child.take()?;
            drop(old); // EOF releases held keys before another engine can read input.
            if timeout(Duration::from_secs(1), child.wait()).await.is_err() {
                let _ = child.kill().await;
            }
        }
        let mut options = allowed.engine_options(options)?;
        if !allowed.elevated {
            let mut fields: Vec<_> = options.split_whitespace().collect();
            fields[10] = "0";
            options = fields.join(" ");
        }
        let mut engine = Self::launch(&engine_path().ok()?, id, allowed.engine_access_for(granted), &options, out).await?;
        // The quality the viewer had settled on survives the engine being replaced under the same stream.
        if let Some(line) = tune {
            if matches!(timeout(Duration::from_secs(1), engine.input.write_all(format!("{line}\n").as_bytes())).await, Ok(Ok(()))) {
                engine.tune = Some(line);
            }
        }
        Some(engine)
    }

    async fn launch(
        path: &Path,
        id: &str,
        access: &str,
        options: &str,
        out: mpsc::Sender<(Arc<str>, Option<Vec<u8>>)>,
    ) -> Option<Self> {
        if !matches!(access, "full" | "elevated" | "user" | "view")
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
        cmd.arg(access);
        // Older engines reject the extra argument. A restricted stream needs both the cover and input filter.
        #[cfg(windows)]
        if access != "full" { cmd.arg(std::process::id().to_string()); }
        cmd.env_remove("REMOTE_UPDATE_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        let mut child = crate::tray::spawn_engine(&mut cmd).ok()?;
        let mut input = child.stdin.take()?;
        let mut stdout = child.stdout.take()?;
        input
            .write_all(format!("{options}\n").as_bytes())
            .await
            .ok()?;
        let stream: Arc<str> = Arc::from(id);
        let generation = stream.clone();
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
            generation,
            input,
            child: Some(child),
            asked_stats: None,
            tune: None,
            asked_tune: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- pinned pairing against a dashboard with its own certificate (tests/fixtures) ----------

    const EC_PIN: &str = "Z4VEFU0mgUOi6Zg4g2Izym0BnD_JrfVlIxQ3j9kU4DE";
    const RSA_PIN: &str = "aFnvTDhS2ZHC3JKqCyGlTRfxhYLVopHL3I0eKFxlAts";
    type TlsSocket = tungstenite::WebSocket<rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>>;

    /// A dashboard on 127.0.0.1 with the self-signed EC certificate, serving one WebSocket with `script`. Returns its
    /// origin and whether a WebSocket was accepted at all.
    fn self_signed_dashboard(script: impl FnOnce(&mut TlsSocket) + Send + 'static) -> (String, std::thread::JoinHandle<bool>) {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("https://{}", listener.local_addr().unwrap());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions().unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(include_bytes!("../tests/fixtures/pinned-ec.der").to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(include_bytes!("../tests/fixtures/pinned-ec.key.der").to_vec())))
            .unwrap();
        let server = std::thread::spawn(move || {
            let (tcp, _) = listener.accept().unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let tls = rustls::StreamOwned::new(rustls::ServerConnection::new(Arc::new(config)).unwrap(), tcp);
            let Ok(mut socket) = tungstenite::accept(tls) else { return false };
            script(&mut socket);
            let _ = socket.close(None);
            let _ = socket.flush();
            true
        });
        (origin, server)
    }

    fn read_json(socket: &mut TlsSocket) -> Value {
        loop {
            match socket.read().unwrap() {
                Message::Text(text) => return serde_json::from_str(&text).unwrap(),
                Message::Close(_) => return Value::Null,
                _ => {}
            }
        }
    }

    fn enrolled(proof: Option<String>) -> Message {
        let mut reply = json!({ "op": "enrolled", "deviceId": "a".repeat(32), "credential": "b".repeat(43) });
        if let Some(proof) = proof { reply["proof"] = json!(proof); }
        Message::text(reply.to_string())
    }

    #[tokio::test]
    async fn a_typed_code_pairs_over_an_untrusted_certificate_without_sending_the_code() {
        let nonce = "N".repeat(43);
        let (origin, server) = self_signed_dashboard({
            let nonce = nonce.clone();
            move |socket| {
                let hello = read_json(socket);
                assert_eq!((hello["op"].as_str(), hello["pinned"].as_bool()), (Some("enroll"), Some(true)));
                assert!(hello.get("code").is_none(), "the code never travels");
                socket.send(Message::text(json!({ "op": "challenge", "nonce": nonce }).to_string())).unwrap();
                let redeem = read_json(socket);
                assert_eq!(redeem["op"], "redeem");
                // The host saw this server's own key: the id matches what the server computes with its pin.
                assert_eq!(redeem["id"], crate::tls::enroll_id("K7QM2XPA4R", &nonce, EC_PIN));
                socket.send(enrolled(Some(crate::tls::enroll_proof("K7QM2XPA4R", &nonce, EC_PIN)))).unwrap();
            }
        });
        let queue = Queue::load(None);
        let pin = crate::settings::unlocked_for_test(enroll(&origin, "Pinned", "desktop", "K7QM2-XPA4R", None, &queue)).await.unwrap();
        assert!(server.join().unwrap());
        assert_eq!(pin.as_deref(), Some(EC_PIN), "the key seen becomes the pin");
        assert_eq!(crate::credstore::load(&origin).map(|c| c.device_id), Some("a".repeat(32)));
        crate::credstore::delete(&origin);
    }

    #[tokio::test]
    async fn nothing_is_saved_when_the_dashboard_cannot_prove_the_key() {
        // A man in the middle relays with its own key: it can't make the proof for the key this host saw.
        let (origin, server) = self_signed_dashboard(|socket| {
            read_json(socket);
            socket.send(Message::text(json!({ "op": "challenge", "nonce": "N".repeat(43) }).to_string())).unwrap();
            read_json(socket);
            socket.send(enrolled(Some(crate::tls::enroll_proof("K7QM2XPA4R", &"N".repeat(43), RSA_PIN)))).unwrap();
        });
        let error = crate::settings::unlocked_for_test(enroll(&origin, "Pinned", "desktop", "K7QM2-XPA4R", None, &Queue::load(None))).await.unwrap_err();
        assert!(server.join().unwrap());
        assert!(error.contains("couldn't prove"), "{error}");
        assert!(crate::credstore::load(&origin).is_none());
        // Nor without any proof.
        let (origin, server) = self_signed_dashboard(|socket| {
            read_json(socket);
            socket.send(Message::text(json!({ "op": "challenge", "nonce": "N".repeat(43) }).to_string())).unwrap();
            read_json(socket);
            socket.send(enrolled(None)).unwrap();
        });
        assert!(crate::settings::unlocked_for_test(enroll(&origin, "Pinned", "desktop", "K7QM2-XPA4R", None, &Queue::load(None))).await.is_err());
        assert!(server.join().unwrap());
        assert!(crate::credstore::load(&origin).is_none());
    }

    #[tokio::test]
    async fn a_link_pin_connects_only_to_that_key_and_then_sends_the_code() {
        let (origin, server) = self_signed_dashboard(|socket| {
            let hello = read_json(socket);
            assert_eq!(hello["code"], "K7QM2-XPA4R", "the pin was checked in the handshake, so the code may go");
            assert!(hello.get("pinned").is_none());
            socket.send(enrolled(None)).unwrap();
        });
        let pin = crate::settings::unlocked_for_test(enroll(&origin, "Linked", "desktop", "K7QM2-XPA4R", Some(EC_PIN), &Queue::load(None))).await.unwrap();
        assert!(server.join().unwrap());
        assert_eq!(pin.as_deref(), Some(EC_PIN));
        crate::credstore::delete(&origin);
        // Another key than the link names: the handshake fails and nothing reaches the server.
        let (origin, server) = self_signed_dashboard(|_| panic!("no WebSocket without the pinned key"));
        let error = enroll(&origin, "Linked", "desktop", "K7QM2-XPA4R", Some(RSA_PIN), &Queue::load(None)).await.unwrap_err();
        assert_eq!(error, LINK_KEY);
        assert!(!server.join().unwrap());
    }

    #[tokio::test]
    async fn support_redemption_never_changes_a_saved_credential_or_pin() {
        let (origin, server) = self_signed_dashboard(|socket| {
            let hello = read_json(socket);
            assert_eq!(hello["support"], true);
            assert_eq!(hello["code"], "K7QM2-XPA4R");
            socket.send(enrolled(None)).unwrap();
        });
        assert!(crate::credstore::load(&origin).is_none());
        let (credential, pin, data) = redeem_code(&origin, "Support session", "desktop", "K7QM2-XPA4R", Some(EC_PIN), true).await.unwrap();
        assert!(credential.valid());
        assert_eq!(pin.as_deref(), Some(EC_PIN));
        assert!(data.get("credential").is_none());
        assert!(crate::credstore::load(&origin).is_none());
        assert!(crate::tls::pin_for(&origin).is_none());
        assert!(server.join().unwrap());
    }

    /// Run with a test dashboard's fixture certificate and a code from Help someone.
    #[tokio::test]
    #[ignore = "needs a running dashboard"]
    async fn pinned_support_against_a_dashboard() {
        let origin = std::env::var("REMOTE_E2E_ORIGIN").unwrap();
        let code = std::env::var("REMOTE_E2E_CODE").unwrap();
        let (credential, pin, offer) = redeem_code(&origin, "Support session", "desktop", &code, None, true).await.unwrap();
        assert_eq!(pin.as_deref(), Some(EC_PIN));
        assert_eq!(offer["access"], "view");
        assert!(offer["helper"].is_string());
        assert!(crate::credstore::load(&origin).is_none());
        assert!(crate::tls::pin_for(&origin).is_none());
        decline_support(&origin, &credential, pin.as_deref()).await;
        assert!(redeem_code(&origin, "Support session", "desktop", &code, None, true).await.is_err());
    }

    /// Against a real dashboard serving the EC fixture certificate: REMOTE_E2E_ORIGIN and REMOTE_E2E_CODE come from
    /// Add device. Run with `cargo test --locked pinned_enroll_against_a_dashboard -- --ignored`.
    #[tokio::test]
    #[ignore = "needs a running dashboard"]
    async fn pinned_enroll_against_a_dashboard() {
        let origin = std::env::var("REMOTE_E2E_ORIGIN").unwrap();
        let code = std::env::var("REMOTE_E2E_CODE").unwrap();
        // A wrong code first: the dashboard refuses it without learning anything it could replay.
        let wrong = crate::settings::unlocked_for_test(enroll(&origin, "E2E", "desktop", "AAAAA-AAAAA", None, &Queue::load(None))).await;
        assert!(wrong.is_err(), "{wrong:?}");
        let pin = crate::settings::unlocked_for_test(enroll(&origin, "E2E", "desktop", &code, None, &Queue::load(None))).await.unwrap();
        assert_eq!(pin.as_deref(), Some(EC_PIN));
        let credential = crate::credstore::load(&origin).expect("saved after the proof");
        println!("E2E deviceId={}", credential.device_id);
        // The pinned origin now connects only to that key.
        crate::tls::set_pin(&origin, pin.as_deref()).unwrap();
        // Past TLS: without the credential's headers, the dashboard answers with an HTTP refusal.
        let pinned = connect_async(endpoint(&origin, "/api/host").unwrap().as_str()).await;
        assert!(matches!(pinned, Ok(_) | Err(tungstenite::Error::Http(_))), "{:?}", pinned.err());
        crate::tls::set_pin(&origin, None).unwrap();
        assert!(connect_async(endpoint(&origin, "/api/host").unwrap().as_str()).await.is_err_and(|e| certificate_refused(&e)));
        // A used code is refused.
        assert!(crate::settings::unlocked_for_test(enroll(&origin, "E2E", "desktop", &code, None, &Queue::load(None))).await.is_err());
        crate::credstore::delete(&origin);
    }

    #[tokio::test]
    async fn a_pinned_origin_refuses_any_other_key_on_every_connection() {
        let (origin, server) = self_signed_dashboard(|_| panic!("refused before any WebSocket"));
        crate::tls::set_pin(&origin, Some(RSA_PIN)).unwrap();
        let result = connect_async(endpoint(&origin, "/api/host").unwrap().as_str()).await;
        assert!(result.as_ref().is_err_and(certificate_refused), "{:?}", result.err());
        assert!(!server.join().unwrap());
        crate::tls::set_pin(&origin, None).unwrap();
        // And without a pin, an untrusted certificate is refused as before.
        let (origin, server) = self_signed_dashboard(|_| panic!("refused before any WebSocket"));
        assert!(connect_async(endpoint(&origin, "/api/host").unwrap().as_str()).await.is_err_and(|e| certificate_refused(&e)));
        assert!(!server.join().unwrap());
    }
    use tokio_tungstenite::tungstenite::{
        handshake::server::{Request, Response},
        protocol::CloseFrame,
    };

    #[test]
    fn the_dashboard_can_never_start_an_update() {
        for op in ["update", "check_update", "install_update", "update-check", "update-install", "updates", "open_release"] {
            assert!(!dashboard_may(Some(op)), "{op}");
        }
        assert!(!dashboard_may(None));
        // Every op the bridge answers is on the list, and nothing else is. Every quoted op in an arm's pattern counts,
        // including the ones in an `op @ ("a" | "b")` alternation.
        let source = include_str!("bridge.rs");
        let start = source.find("match data[\"op\"].as_str() {").unwrap();
        let end = start + source[start..].find("_ => continue,").unwrap();
        let mut handled: Vec<&str> = Vec::new();
        for line in source[start..end].lines().map(str::trim).filter(|l| l.starts_with("Some(") && l.contains("=>")) {
            let pattern = &line[..line.find("=>").unwrap()];
            let pattern = pattern.split(" if ").next().unwrap();
            assert!(pattern.contains('"'), "an arm matches ops by something other than their names: {line}");
            handled.extend(pattern.split('"').skip(1).step_by(2));
        }
        handled.sort();
        handled.dedup();
        let mut listed = DASHBOARD_OPS.to_vec();
        listed.sort();
        assert_eq!(handled, listed);
    }

    #[test]
    fn every_op_the_dashboard_sends_a_host_is_on_the_list() {
        // The ops the dashboard server writes to a host's socket. Enrollment ("code", "enrolled") and the emergency
        // lock record are answered on their own short-lived sockets, before or outside this loop.
        let elsewhere = ["code", "enrolled", "challenge", "emergency-lock-recorded"];
        let server = [
            include_str!("../../dashboard/server/devices.ts"),
            include_str!("../../dashboard/server/files.ts"),
            include_str!("../../dashboard/server/terminal.ts"),
            include_str!("../../dashboard/server/transfer.ts"),
            include_str!("../../dashboard/server/power.ts"),
            include_str!("../../dashboard/server/wake.ts"),
        ];
        let mut sent = Vec::new();
        for source in server {
            for rest in source.split("JSON.stringify({ op: \"").skip(1) {
                sent.push(&rest[..rest.find('"').unwrap()]);
            }
        }
        for op in ["files-open", "files", "files-close", "terminal-open", "terminal-input", "terminal-resize", "terminal-close"] {
            assert!(sent.contains(&op), "{op} is no longer sent; update this test");
        }
        for op in sent {
            assert!(elsewhere.contains(&op) || dashboard_may(Some(op)), "the bridge drops {op}");
        }
    }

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
    async fn regenerating_closes_previous_enrollment_and_counts_down() {
        timeout(Duration::from_secs(8), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let bridge = Bridge::start(&origin, Policy::default(), false, false, Queue::load(None)).unwrap();
            assert!(bridge.enable(true).is_err());
            assert!(bridge.unpair().is_err());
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

    #[test]
    fn pairing_codes_show_as_two_groups_of_five() {
        assert_eq!(format_code("ABCDE-FGHJK").as_deref(), Some("ABCDE-FGHJK"));
        assert_eq!(format_code("abcde fghjk").as_deref(), Some("ABCDE-FGHJK"));
        assert_eq!(format_code("0123456789").as_deref(), Some("01234-56789"));
        // Exactly 10 Crockford base32 characters: 50 bits. Never I, L, O or U, nothing longer or shorter.
        for bad in ["", "ABCDE-FGHJ", "ABCDE-FGHJKM", "ABCDE-FGHIK", "ABCDE-FGHLK", "ABCDO-FGHJK", "ABCDU-FGHJK", "ABCDE_FGHJK", "ÄBCDE-FGHJK"] {
            assert_eq!(format_code(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_pair_page_is_on_the_dashboard_with_the_request() {
        let request = "a".repeat(40) + "-_Z";
        assert_eq!(pair_page("https://remote.example.com", &request).unwrap().as_str(),
            format!("https://remote.example.com/devices/pair?request={request}"));
        assert_eq!(pair_page("http://localhost:5173", &request).unwrap().as_str(),
            format!("http://localhost:5173/devices/pair?request={request}"));
        // The app stores a local dashboard as 127.0.0.1, but the page must open on `localhost`, the one origin the
        // dashboard accepts changes from (its Origin check). Opening 127.0.0.1 made every sign-in there fail.
        assert_eq!(pair_page("http://127.0.0.1:5173", &request).unwrap().as_str(),
            format!("http://localhost:5173/devices/pair?request={request}"));
        assert_eq!(pair_page(&pin_loopback("http://localhost:5173").unwrap().to_string(), &request).unwrap().as_str(),
            format!("http://localhost:5173/devices/pair?request={request}"));
        assert!(pair_page("https://remote.example.com", "short").is_err());
        assert!(pair_page("https://remote.example.com", &("a".repeat(42) + "&")).is_err(), "nothing but base64url reaches the URL");
        assert!(pair_page("http://remote.example.com", &request).is_err(), "plain http only on this computer");
        for origin in ["", "remote.example.com", "file:///C:/Users/Public/Documents", "https://remote.example.com/path", "ws://localhost:5173"] {
            assert!(pair_page(origin, &request).is_err(), "{origin} must never reach the browser opener");
        }
    }

    #[tokio::test]
    async fn pair_on_device_offers_the_browser_and_hears_a_denial() {
        timeout(Duration::from_secs(8), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let bridge = Bridge::start(&origin, Policy::default(), false, false, Queue::load(None)).unwrap();
            assert!(bridge.pair_page().is_err(), "no code, no page");
            let request = "R".repeat(43);
            let serve = async {
                let (stream, _) = listener.accept().await.unwrap();
                let mut server = tokio_tungstenite::accept_async(stream).await.unwrap();
                server.next().await.unwrap().unwrap();
                server.send(Message::text(json!({"op":"code","code":"abcde-fghjk","expiresIn":60,"request":request}).to_string())).await.unwrap();
                server
            };
            let (code, mut server) = tokio::join!(bridge.pair("Test", "desktop"), serve);
            assert_eq!(code.unwrap(), "ABCDE-FGHJK");
            let state = bridge.state();
            assert!(state.pair_in_browser);
            assert_eq!(bridge.pair_page().unwrap().as_str(), format!("{}/devices/pair?request={request}", origin.replace("127.0.0.1", "localhost")));
            assert!(!serde_json::to_string(&state).unwrap().contains(&request), "the request id never reaches the window");
            server.close(Some(CloseFrame { code: PAIRING_DENIED.into(), reason: "Pairing denied".into() })).await.unwrap();
            while bridge.state().problem.is_none() { sleep(Duration::from_millis(20)).await; }
            let state = bridge.state();
            assert_eq!(state.problem.as_deref(), Some("Pairing was denied in the dashboard."));
            assert!(state.code.is_none() && !state.pair_in_browser && !state.paired);
            assert!(bridge.pair_page().is_err());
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
                    session(&origin, &credential, &Shared::default(), &mut held, None).await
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
                    assert!(matches!(ended, Ended::Revoked));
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
    async fn the_host_dispatches_file_and_terminal_requests() {
        timeout(Duration::from_secs(5), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let (_hold, mut held) = watch::channel(false);
            let host = tokio::spawn(async move {
                let credential = DeviceCredential { device_id: "a".repeat(32), credential: "b".repeat(43) };
                session(&origin, &credential, &Shared::default(), &mut held, None).await
            });
            let (stream, _) = listener.accept().await.unwrap();
            let mut server = tokio_tungstenite::accept_async(stream).await.unwrap();
            server.send(Message::text(r#"{"op":"paired","protocol":2}"#)).await.unwrap();
            assert!(server.next().await.unwrap().unwrap().to_text().unwrap().contains("\"op\":\"health\""));

            // Invalid opens still get an explicit refusal from the feature's handler. They need neither
            // local file access nor a shell, and a dropped message would time out instead.
            let id = "ab".repeat(16);
            for (request, reply) in [("files-open", "files-closed"), ("terminal-open", "terminal-closed")] {
                server.send(Message::text(json!({ "op": request, "id": id, "ttlMs": 0 }).to_string())).await.unwrap();
                let frame = server.next().await.unwrap().unwrap();
                let data: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                assert_eq!(data["op"], reply);
                assert_eq!(data["id"], id);
            }
            server.close(None).await.unwrap();
            assert!(matches!(host.await.unwrap(), Ended::Dropped(_)));
        }).await.unwrap();
    }

    #[tokio::test]
    async fn control_survives_stop_and_accepts_dashboard_revocation() {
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
                session(&origin, &credential, &shared, &mut held, None).await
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
                assert!(json.get("nativeTouch").is_none(), "touchscreen input was removed");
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
            server
                .close(Some(CloseFrame {
                    code: REMOVED.into(),
                    reason: "".into(),
                }))
                .await
                .unwrap();
            assert!(matches!(task.await.unwrap(), Ended::Revoked));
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
                session(&origin, &credential, &shared, &mut held, None).await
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
        let bridge = Bridge::start(&origin, Policy::default(), true, true, Queue::load(None)).unwrap();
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
