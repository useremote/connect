//! The host's link to its dashboard.
//!
//! Pairing takes the code from the dashboard's Add device (pairing_code.rs): this app opens /api/enroll at the
//! code's origin, proves it holds the code's secret without sending it, checks the dashboard's proof, and receives its
//! own credential over that same connection. Windows Credential Manager keeps it (see credstore.rs). The host then connects to /api/host
//! with it and reconnects by itself after any drop. Removing the device in the dashboard revokes
//! the credential, and the host forgets it. No shared key exists, and nothing secret reaches the
//! window.
use crate::{credstore::DeviceCredential, revocations::Queue, secure_desktop};
use crate::policy::Permissions;
use crate::pairing_code::PairingCode;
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

const UNTRUSTED: &str = "Windows doesn't trust this dashboard's certificate. Get a new pairing code from its Add device, which names the certificate.";
const WRONG_KEY: &str = "This dashboard's certificate isn't the one this computer paired with. If the dashboard was reinstalled, open Diagnostics in Remote Host, choose Forget this pairing, and pair again with a new code from Add device.";
const LINK_KEY: &str = "This dashboard's certificate doesn't match the pairing code, so nothing was sent. Someone may be in the way, or the dashboard has a new certificate: get a new code from Add device.";
const BAD_CERTIFICATE: &str = "The dashboard's certificate couldn't be read. Check that the address is the dashboard's.";
const UNTRUSTED_PUBLIC: &str = "Windows doesn't trust this dashboard's certificate. Give the dashboard a certificate Windows trusts, or pair using its address on this network, such as 192.168.1.20:8443.";

const EXPIRED: &str = "The dashboard's certificate has expired. Whoever runs the dashboard has to renew it.";

/// Whether the certificate was refused for its dates, which a wrong clock here causes too.
fn outside_dates(error: &tungstenite::Error) -> bool {
    use rustls::CertificateError::{Expired, ExpiredContext, NotValidYet, NotValidYetContext};
    let tungstenite::Error::Io(io) = error else { return false };
    matches!(io.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()),
        Some(rustls::Error::InvalidCertificate(Expired | ExpiredContext { .. } | NotValidYet | NotValidYetContext { .. })))
}

/// certificate_message, but dates that don't fit are first compared with the dashboard's clock (checks.rs).
async fn explain_certificate(error: &tungstenite::Error, origin: &str, from_code: bool) -> String {
    if !outside_dates(error) { return certificate_message(error, origin, from_code); }
    let origin = origin.to_owned();
    let ahead = tokio::task::spawn_blocking(move || crate::checks::clock_ahead(&origin)).await.ok().flatten();
    ahead.and_then(crate::checks::wrong_clock).unwrap_or_else(|| EXPIRED.into())
}

/// What to tell someone about a refused certificate: a key other than the pinned one, one that couldn't be read, or
/// one Windows doesn't trust (tls.rs). `from_code`: the pin came from a pairing code, not from pairing earlier.
fn certificate_message(error: &tungstenite::Error, origin: &str, from_code: bool) -> String {
    let why = match error {
        tungstenite::Error::Io(io) => io.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()),
        _ => None,
    };
    match why {
        Some(rustls::Error::InvalidCertificate(why)) if crate::tls::pin_mismatch(why) => if from_code { LINK_KEY } else { WRONG_KEY },
        Some(rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding)) => BAD_CERTIFICATE,
        _ if crate::tls::pinnable(origin) => UNTRUSTED,
        _ => UNTRUSTED_PUBLIC,
    }
    .to_string()
}

// Close codes from apps/dashboard/server/devices.ts.
const REPLACED: u16 = 4000;
const REMOVED: u16 = 4401;
/// EnrollClose.refused: a wrong, used, expired or withdrawn code (apps/dashboard/server/pairing.ts).
const CODE_REFUSED: u16 = 4003;
/// EnrollClose.update: a dashboard from before pairing codes, or this app is older than the dashboard expects.
const UPDATE_NEEDED: u16 = 4426;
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

/// REMOTE_ENGINE, except in a release build running as administrator: anyone who can set this user's environment could
/// have it start their program with those rights.
fn engine_override(set: Option<std::ffi::OsString>, release: bool, elevated: bool) -> Option<PathBuf> {
    set.filter(|_| !(release && elevated)).map(PathBuf::from)
}

/// REMOTE_ENGINE for development, otherwise remote-engine.exe beside this app (where the installer puts it).
pub fn engine_path() -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(path) = tests::ENGINE.with(|e| e.borrow().clone()) { return Ok(path); }
    let engine = match engine_override(env::var_os("REMOTE_ENGINE"), !cfg!(debug_assertions), crate::elevation::is_elevated()) {
        Some(path) => path,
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
    /// Who is in the session: the person in control and those watching (the dashboard's participants list). The person
    /// here can disconnect any of them.
    pub participants: Vec<Participant>,
    pub running: bool,
    #[serde(skip)]
    running_since: Option<Instant>,
    /// The protocol the dashboard last said it speaks, for the update check. None until it connects.
    #[serde(skip)]
    pub dashboard_protocol: Option<u32>,
    #[serde(skip)]
    control: Option<mpsc::UnboundedSender<Control>>,
    pub problem: Option<String>,
    /// Why streaming last failed on this computer: the engine couldn't start, or stopped by itself. Until a stream
    /// works again or sharing is turned off or on.
    pub engine_problem: Option<String>,
    /// Windows shows a screen of its own, so remote input is paused (secure_desktop.rs). None while no stream runs.
    pub secure_desktop: Option<&'static str>,
    /// Take connections once the dashboard next confirms this computer. Set while they are allowed but the link is
    /// down; cleared by turning them off, the lock and that start.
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
    /// Ask the person here before each stream (consent.rs): their setting, or always for a temporary pairing.
    pub ask_first: bool,
    /// Start and Stop. Starts sharing when the dashboard confirms this computer, after a launch, Reconnect or Unlock.
    pub accept: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self { allow: Permissions::NONE, share_health: false, ask_first: true, accept: false }
    }
}

impl LinkState {
    fn set_running(&mut self, on: bool) {
        self.running = on;
        self.running_since = if on { self.running_since.or_else(|| Some(Instant::now())) } else { None };
    }

    fn engine_seconds(&self) -> Option<u64> {
        self.running_since.filter(|_| self.running).map(|t| t.elapsed().as_secs())
    }

    /// The stream ended by itself, and why. The caller logs it: `why` may hold the engine's own words, which can say
    /// anything and stay out of the log.
    fn engine_failed(&mut self, why: String) {
        self.clear_stream();
        self.engine_problem = Some(why);
    }

    fn clear_stream(&mut self) {
        self.streaming = false;
        self.participants.clear();
        self.viewer = None;
        self.access = None;
        self.permissions = None;
        self.secure_desktop = None;
    }
}

/// One person in the session, as the dashboard lists them. `seat` is "control" or "view". `access` is what they can
/// do now: "view", "control" or "administrative".
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Participant { pub id: String, pub name: String, pub seat: &'static str, pub access: &'static str }

/// The dashboard's participants list, or None when it isn't well formed: at most 64 entries, 32-hex ids, short
/// printable names, a known seat and access, and at most one in control. Dashboards from before `access` send none: the
/// seat says it then. Someone watching never has more than View only.
fn read_participants(list: &Value) -> Option<Vec<Participant>> {
    let rows = list.as_array().filter(|rows| rows.len() <= 64)?;
    let read = rows.iter().map(|row| {
        let id = row["id"].as_str().filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let name = row["name"].as_str().filter(|n| !n.is_empty() && n.chars().count() <= 80 && !n.chars().any(char::is_control))?;
        let seat = match row["seat"].as_str()? { "control" => "control", "view" => "view", _ => return None };
        let access = match &row["access"] {
            Value::Null => seat,
            Value::String(a) => match a.as_str() { "view" => "view", "control" => "control", "administrative" => "administrative", _ => return None },
            _ => return None,
        };
        Some(Participant { id: id.to_owned(), name: name.to_owned(), seat, access: if seat == "view" { "view" } else { access } })
    }).collect::<Option<Vec<_>>>()?;
    (read.iter().filter(|p| p.seat == "control").count() <= 1).then_some(read)
}

enum Control {
    Enabled(bool),
    /// This computer allows less than before: the running stream keeps only what is still allowed.
    Narrowed,
    /// The person here disconnects a participant (participant-end).
    EndParticipant(String),
    /// Send a health report now: the displays changed (virtual_display.rs).
    Refresh,
    /// The person here turns on remote answers to permission prompts: ask the dashboard for its key (uac.rs).
    UacBegin,
    DisplaysChanged(String, Option<String>),
}

type Shared = Arc<Mutex<LinkState>>;

fn set(state: &Shared, change: impl FnOnce(&mut LinkState)) {
    crate::changed();
    let mut s = state.lock().unwrap();
    let (connected, paired, streaming, problem) = (s.connected, s.paired, s.streaming, s.problem.clone());
    change(&mut s);
    // Before anything about these people can be logged or reported.
    for name in s.viewer.iter().chain(s.participants.iter().map(|p| &p.name)) {
        crate::redact::remember(name, crate::redact::PERSON);
    }
    if paired != s.paired {
        crate::log::line(if s.paired { "paired" } else { "unpaired" });
    }
    if connected != s.connected {
        crate::log::line(if s.connected { "dashboard connected" } else { "dashboard disconnected" });
    }
    if streaming != s.streaming {
        crate::log::line(if s.streaming { "stream started" } else { "stream ended" });
    }
    if problem != s.problem {
        if let Some(problem) = &s.problem { crate::log::line(&format!("problem: {problem}")); }
    }
}

pub struct Bridge {
    origin: String,
    state: Shared,
    revocations: Arc<Queue>,
    wake: Arc<Notify>,
    /// True while this computer keeps the link down: Disconnect in the window, or the emergency lock.
    hold: watch::Sender<bool>,
    supervisor: crate::rt::JoinHandle<()>,
    enrollment: tokio::sync::Mutex<Option<crate::rt::JoinHandle<()>>>,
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
    /// `held` starts the bridge with the link down (the lock or a disconnect).
    pub fn start(origin: &str, policy: Policy, held: bool, revocations: Arc<Queue>) -> Result<Self, String> {
        endpoint(origin, "/api/host")?;

        let state: Shared = Arc::new(Mutex::new(LinkState {
            paired: revocations.active(origin).is_some(),
            policy,
            auto_pending: policy.accept && !held,
            ..Default::default()
        }));
        let wake = Arc::new(Notify::new());
        let (hold, held_rx) = watch::channel(held);
        let supervisor = crate::rt::spawn(supervise(origin.to_owned(), state.clone(), wake.clone(), held_rx, revocations.clone()));
        Ok(Self { origin: origin.to_owned(), state, wake, hold, supervisor, revocations, enrollment: tokio::sync::Mutex::new(None) })
    }

    /// Drops the link at once, ending any stream, and keeps it down until released. Releasing reconnects.
    pub fn hold(&self, on: bool) {
        if on {
            set(&self.state, |s| {
                s.auto_pending = false;
                s.set_running(false);
                s.clear_stream();
            });
        }
        if self.hold.send_replace(on) != on {
            crate::log::line(if on { "disconnected on this computer" } else { "reconnect requested" });
            crate::changed();
        }
        if !on {
            // The person here let the link come back, so connections do too when they are allowed.
            set(&self.state, |s| s.auto_pending = s.policy.accept && !s.running);
            self.wake.notify_one();
        }
    }

    pub fn held(&self) -> bool {
        *self.hold.borrow()
    }

    pub fn refresh(&self) {
        if let Some(tx) = &self.state.lock().unwrap().control { let _ = tx.send(Control::Refresh); }
    }

    pub fn set_policy(&self, policy: Policy) {
        set(&self.state, |s| {
            let narrowed = s.policy.allow.intersect(policy.allow) != s.policy.allow;
            s.policy = policy;
            if let (true, Some(tx)) = (narrowed, &s.control) { let _ = tx.send(Control::Narrowed); }
        });
    }

    pub fn state(&self) -> LinkState {
        self.state.lock().unwrap().clone()
    }

    /// Allows connections or ends them. Allowed while the dashboard can't be reached, they start once it can.
    pub fn enable(&self, enabled: bool) -> Result<(), String> {
        crate::changed();
        let mut s = self.state.lock().unwrap();
        if enabled {
            if crate::settings::locked() {
                return Err("All connections are blocked. Unlock this computer first.".into());
            }
            if *self.hold.borrow() {
                return Err("Reconnect to the dashboard first.".into());
            }
            engine_path()?;
        }
        s.policy.accept = enabled;
        if let Some(tx) = &s.control {
            if tx.send(Control::Enabled(enabled)).is_err() && enabled {
                return Err("Dashboard disconnected.".into());
            }
        }
        crate::log::line(if enabled { "connections allowed" } else { "connections turned off" });
        let on = enabled && s.connected;
        s.auto_pending = enabled && !on;
        s.set_running(on);
        s.engine_problem = None;
        if !enabled { s.clear_stream(); }
        Ok(())
    }

    /// Disconnects one participant of the session, as the person here chose in the window.
    pub fn end_participant(&self, id: &str) -> Result<(), String> {
        let s = self.state.lock().unwrap();
        if !s.participants.iter().any(|p| p.id == id) { return Err("That person has already left.".into()); }
        s.control.as_ref().ok_or("Not connected to the dashboard.")?.send(Control::EndParticipant(id.to_owned())).map_err(|_| "Not connected to the dashboard.".to_owned())
    }

    /// Asks the dashboard for the key a new helper is to trust (uac.rs await_key).
    pub fn begin_uac(&self) -> Result<(), String> {
        self.state.lock().unwrap().control.as_ref().ok_or("Not connected to the dashboard.")?.send(Control::UacBegin).map_err(|_| "Not connected to the dashboard.".to_owned())
    }

    /// Saves a revocation before bringing down the current host link.
    pub fn unpair(&self) -> Result<(), String> {
        self.revocations.enqueue(&self.origin)?;
        self.hold(true);
        self.supervisor.abort();
        set(&self.state, |s| {
            crate::log::line("unpair requested");
            s.paired = false;
            s.connected = false;
            s.control = None;
            s.problem = None;
        });
        Ok(())
    }

    /// The dashboard this bridge links to.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Pairs with a code from the dashboard's Add device, which the person confirmed. Returns what the dashboard sent
    /// with the credential (its `expiresAt` for a temporary pairing) and the pin to keep, which is in force for this
    /// app's connections at once.
    pub async fn pair_with_code(&self, name: &str, kind: &str, code: &PairingCode) -> Result<Enrolled, String> {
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
        if code.origin != self.origin {
            return Err("This code is for another dashboard.".into());
        }
        set(&self.state, |s| s.problem = None);
        let enrolled = enroll(code, name, kind, &self.revocations).await?;
        if let Some(pin) = &code.pin {
            crate::tls::set_pin(&self.origin, Some(pin))?;
        }
        // A temporary pairing asks before each connection from the very first one, before anything saved says so.
        let temporary = enrolled.temporary;
        set(&self.state, |s| { s.paired = true; s.problem = None; if temporary { s.policy.ask_first = true; } });
        self.revocations.dashboard_contact(&self.origin);
        self.wake.notify_one();
        Ok(enrolled)
    }
}

/// The dashboard's challenge: 32 random bytes in unpadded base64url.
fn valid_nonce(nonce: &str) -> bool {
    nonce.len() == 43 && nonce.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What a pairing gave this computer besides its credential.
#[derive(Debug)]
pub struct Enrolled {
    /// When the dashboard removes this device by itself: a temporary pairing, which always asks before each connection.
    pub temporary: bool,
}

/// What the enroll checks before anything is saved: the dashboard's proof for this secret, nonce, origin and pin.
struct Proof<'a> {
    code: &'a PairingCode,
    nonce: &'a str,
}

/// Redeems a confirmed pairing code (see Bridge::pair_with_code) and saves the credential. Usable without a bridge.
pub(crate) async fn enroll(code: &PairingCode, name: &str, kind: &str, revocations: &Queue) -> Result<Enrolled, String> {
    let (credential, data) = redeem(code, name, kind).await?;
    if crate::settings::locked() {
        return Err("Remote access is locked on this computer. Unlock it, then pair again.".into());
    }
    revocations.save_active(&code.origin, &credential)?;
    Ok(Enrolled { temporary: data["expiresAt"].as_u64().is_some() })
}

/// The enrollment exchange. With a pin, only that key is accepted; without one, the certificate must be one Windows
/// trusts (or loopback http). Either way the secret stays here: the dashboard gets an HMAC bound to its own nonce, the
/// code's origin and the pin, and must answer with its own HMAC before anything is kept.
pub(crate) async fn redeem(code: &PairingCode, name: &str, kind: &str) -> Result<(DeviceCredential, Value), String> {
    let url = endpoint(&code.origin, "/api/enroll")?;
    let config = match (&code.pin, url.scheme()) {
        (Some(_), _) if !crate::tls::pinnable(&code.origin) => return Err("Only a dashboard on this network can use its own certificate.".into()),
        (Some(pin), "wss") => crate::tls::pinned_config(pin),
        _ => crate::tls::client_config(),
    }?;
    let connected = timeout(Duration::from_secs(10), connect_with(url.as_str(), config))
        .await
        .map_err(|_| "The dashboard timed out.")?;
    let (mut socket, _) = match connected {
        Ok(connected) => connected,
        Err(tungstenite::Error::Http(r)) if r.status() == 429 => return Err("Too many attempts from this network. Try again in a few minutes.".into()),
        Err(e) if certificate_refused(&e) => return Err(explain_certificate(&e, &code.origin, code.pin.is_some()).await),
        Err(_) => return Err("Cannot reach the dashboard. Check that it is running.".into()),
    };
    socket
        .send(Message::text(json!({ "op": "enroll", "v": 2, "name": name, "type": kind }).to_string()))
        .await
        .map_err(|_| "The dashboard closed the connection.")?;
    let nonce = timeout(Duration::from_secs(10), challenge(&mut socket)).await.unwrap_or_else(|_| Err("The dashboard did not answer. Try again.".into()))?;
    let id = crate::tls::enroll_id(&code.secret, &nonce, &code.named, code.pin.as_deref());
    socket
        .send(Message::text(json!({ "op": "redeem", "id": id }).to_string()))
        .await
        .map_err(|_| "The dashboard closed the connection.")?;
    timeout(Duration::from_secs(15), enrollment_reply(&mut socket, Proof { code, nonce: &nonce }))
        .await
        .unwrap_or_else(|_| Err("The dashboard did not answer. Try again.".into()))
}

/// The enroll's nonce: 32 random bytes as unpadded base64url, from the dashboard's first answer.
async fn challenge<S>(socket: &mut S) -> Result<String, String>
where
    S: StreamExt<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => {
                let data: Value = serde_json::from_str(&text).unwrap_or_default();
                return match (data["op"].as_str(), data["nonce"].as_str()) {
                    (Some("challenge"), Some(nonce)) if valid_nonce(nonce) => Ok(nonce.to_owned()),
                    _ => Err("The dashboard answered in a way this app doesn't know. Update the dashboard.".into()),
                };
            }
            Some(Ok(Message::Close(Some(frame)))) => return Err(closed_enrollment(u16::from(frame.code))),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            _ => return Err("Pairing was interrupted. Try again.".into()),
        }
    }
}

/// Why the dashboard closed the enrollment.
fn closed_enrollment(code: u16) -> String {
    match code {
        CODE_REFUSED => "That code is wrong, used, withdrawn or expired. Get a new one from Add device in the dashboard.",
        UPDATE_NEEDED => "This dashboard and Remote Host don't pair the same way. Update both to the latest version.",
        1013 => "Too many attempts from this network. Wait ten minutes, then try again.",
        _ => "Pairing was interrupted. Try again.",
    }.into()
}

async fn enrollment_reply<S>(socket: &mut S, proof: Proof<'_>) -> Result<(DeviceCredential, Value), String>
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
                let p = &proof;
                if !data["proof"].as_str().is_some_and(|sent| crate::tls::proof_matches(&p.code.secret, p.nonce, &p.code.named, p.code.pin.as_deref(), sent)) {
                    return Err("The dashboard couldn't prove it issued this code, so nothing was saved. Someone may be in the way: get a new code from Add device.".into());
                }
                let credential = DeviceCredential {
                    device_id: data["deviceId"].as_str().unwrap_or_default().to_owned(),
                    credential: data["credential"].as_str().unwrap_or_default().to_owned(),
                };
                if !credential.valid() {
                    return Err("The dashboard sent an invalid credential. Get a new code and try again.".into());
                }
                if let Some(fields) = data.as_object_mut() { fields.remove("credential"); }
                return Ok((credential, data));
            }
            Ok(Some(Ok(Message::Ping(_)))) => {
                let _ = socket.flush().await;
            }
            Ok(Some(Ok(Message::Close(Some(frame))))) => return Err(closed_enrollment(u16::from(frame.code))),
            Ok(Some(Ok(_))) => {}
            _ => return Err("Pairing was interrupted. Try again.".into()),
        }
    }
}

#[derive(Debug)]
enum Ended {
    Revoked,
    Replaced,
    Dropped(String),
    /// This computer dropped the link: Disconnect or the emergency lock.
    Held,
}

fn dropped(why: &str) -> Ended {
    Ended::Dropped(why.into())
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
        let ended = session(&origin, &credential, &state, &mut hold, Some(&revocations), secure_desktop::Windows).await;
        set(&state, |s| { s.connected = false; s.control = None; s.clear_stream(); });
        match ended {
            Ended::Revoked => {
                let deleted = revocations.clear_active(&origin, &credential.device_id);
                // The pin goes with the pairing, so a reinstalled dashboard can be paired again with a typed code.
                let _ = crate::tls::set_pin(&origin, None);
                set(&state, |s| {
                    s.paired = false;
                    s.set_running(false);
                    s.problem = Some("This computer was removed from the dashboard. Pair it again with a new code from Add device.".into());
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
                set(&state, |s| s.problem = Some(problem));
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
    if let Some(host) = crate::host() {
        let device = host.device.lock().unwrap();
        report["identity"] = json!(&*device);
    }
    report["enabled"] = json!(enabled);
    // Already narrowed to the machine-wide level (main.rs Host::policy), which is sent too so the dashboard can say why.
    report["localAllow"] = json!({ "input": policy.allow.input, "elevated": policy.allow.elevated,
        "displays": policy.allow.displays, "audio": policy.allow.audio });
    report["level"] = json!(crate::level::current().name());
    // Whether input in administrator windows can work here at all, and the Windows screen that pauses input now.
    report["adminInput"] = json!(crate::elevation::admin_input());
    report["permissionPrompts"] = json!(crate::uac::installed());
    report["secureDesktop"] = json!(state.lock().unwrap().secure_desktop);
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
    report["liveAccess"] = json!(true);
    // The dashboard asks this computer before each stream (consent.rs), and can't start one without its answer.
    report["askFirst"] = json!(policy.ask_first);
    // This app and its engine take `tune` (bridge.rs tune_line): bitrate, frame rate and picture size change on a
    // running stream. Dashboards use it, instead of reconnecting, to adapt to the connection and to a hidden tab.
    report["liveTune"] = json!(true);
    // Power actions this computer allows now (power.rs). Empty unless opted in here and outside the lock.
    {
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
    report["virtualDisplay"] = crate::virtual_display::report(&monitors);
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
                crate::changed();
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
    // It looked and found nothing this computer can encode with.
    if status.code() == Some(2) {
        return Some(json!({ "codecs": [], "hardware": false, "yuv444": [], "hdr": false }));
    }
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

async fn session(origin: &str, credential: &DeviceCredential, state: &Shared, hold: &mut watch::Receiver<bool>,
    revocations: Option<&Queue>, desktop: impl secure_desktop::Source) -> Ended
{
    if !credential.valid() { return Ended::Revoked; }
    let Ok(request) = host_request(origin, "/api/host", credential) else { return dropped("Invalid dashboard address.") };
    let mut socket = match timeout(Duration::from_secs(10), connect_async(request)).await {
        Ok(Ok((socket, _))) => socket,
        // Only the dashboard's explicit answer means the device was removed. Any other refusal (a proxy, a
        // dashboard started with the wrong account file) is retried and the credential is kept.
        Ok(Err(tungstenite::Error::Http(r)))
            if r.status() == 401 && r.headers().get("x-remote-credential").is_some_and(|v| v == "revoked") => return Ended::Revoked,
        Ok(Err(tungstenite::Error::Http(_))) => return dropped("The dashboard refused the connection. Retrying…"),
        Ok(Err(e)) if certificate_refused(&e) => return Ended::Dropped(explain_certificate(&e, origin, false).await),
        _ => return dropped("Cannot reach the dashboard. Reconnecting…"),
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
    // "Ask me before each connection" (consent.rs): the request waiting for the person here, and what they allowed.
    let mut consent_task = None::<tokio::sync::oneshot::Receiver<crate::consent::Decision>>;
    let mut consent_until = None;
    let mut consent_request = None::<Asked>;
    let mut consent = None::<Allowed>;
    // What the person here allowed for the active stream: a later access change from the dashboard stays within it.
    let mut stream_consent = None::<Permissions>;
    let mut options = String::new();
    let mut recovering = None::<Instant>;
    // What the active stream may do. Set at each start, before the engine launches.
    let mut allowed = Permissions::NONE;
    // The access the dashboard sent with the start, to read a later permissions change the same way.
    let mut granted_access = String::new();
    let mut admin = false;
    let (out, mut frames) = mpsc::channel::<Frame>(4);
    // Clipboard and file transfer for the active stream (transfer.rs). It checks the dashboard's permissions, this
    // computer's own switches and the lock on every message, and ends with the stream.
    let mut transfers = crate::transfer::Transfers::new(crate::settings::locked);
    // The owner's terminal (terminal.rs). It ends when this session does, whatever the reason.
    let mut terminals = crate::terminal::Terminals::new(crate::settings::locked);
    // The dashboard's file manager (files.rs). Dropping it with this session removes partial uploads.
    let mut files = crate::files::Files::new();
    // Windows' own secure screens, which remote input can't reach (secure_desktop.rs). Watched while a stream runs.
    let mut desktop = secure_desktop::Watch::new(desktop);
    // While the person here is asked about a connection, and for a moment after, remote input waits: whoever is
    // already connected could answer for them.
    let mut asking = false;
    let mut quiet_until = None::<Instant>;
    // The helper for Windows permission prompts (uac.rs). What it lets people do ends with this connection.
    let mut uac = crate::uac::Relay::start();
    let _uac = crate::uac::Connection;
    loop {
        if std::mem::replace(&mut asking, consent_request.is_some()) && !asking {
            quiet_until = Some(Instant::now() + CONSENT_QUIET);
        }
        // Whatever ended the stream (stop, removal, hold, a failed engine) ends its transfer and removes partial files.
        if process.is_none() {
            recovering = None;
            privacy = Default::default();
            if desktop.stream_ended() {
                set(state, |s| s.secure_desktop = None);
                if !matches!(timeout(Duration::from_secs(5), socket.send(secure_desktop_message(None))).await, Ok(Ok(()))) {
                    return dropped(LOST);
                }
            }
        }
        transfers.sync(process.as_ref().map(|p| p.id.as_str()));
        let reply = tokio::select! {
            decision = async { consent_task.as_mut().unwrap().await }, if consent_task.is_some() => {
                consent_task = None;
                consent_until = None;
                let Some(asked) = consent_request.take() else { continue };
                let granted = decision.ok().flatten();
                let id = asked.id.clone();
                // An answer holds for a short while, and only for the stream it was asked about.
                consent = granted.map(|granted| Allowed { asked, granted, until: Instant::now() + CONSENT_HOLD });
                Message::text(consent_reply(&id, granted))
            }
            _ = async { tokio::time::sleep_until(consent_until.unwrap()).await }, if consent_until.is_some() => {
                consent_until = None;
                consent_task = None;
                let Some(asked) = consent_request.take() else { continue };
                crate::consent::withdraw(&asked.id);
                Message::text(consent_reply(&asked.id, None))
            }
            _ = tokio::time::sleep_until(deadline) => return dropped("Dashboard timed out. Reconnecting..."),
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
                                    return dropped("Dashboard disconnected.");
                                }
                            }
                        }
                        health(enabled, state)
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
                            let replaced = Engine::replace(process.take(), &id, allowed, &granted_access, &options, out.clone()).await;
                            process = keep(replaced, state);
                            if process.is_none() {
                                if socket.send(Message::text(format!("ended {id}"))).await.is_err() {
                                    return dropped("Dashboard disconnected.");
                                }
                            }
                        }
                        health(enabled, state)
                    }
                    Control::Narrowed => {
                        if !validated { continue; }
                        let local = state.lock().unwrap().policy.allow;
                        let next = allowed.and(local);
                        if let (true, Some(id)) = (next != allowed, process.as_ref().map(|p| p.id.clone())) {
                            // The engine is given its input and sound rights when it starts, so it is replaced under the
                            // same stream. Everything else is checked on each message.
                            let engine = (next.input, next.elevated, next.audio) != (allowed.input, allowed.elevated, allowed.audio);
                            allowed = next;
                            transfers.permissions(&id, &json!({ "admin": admin, "clipboard": allowed.clipboard, "files": allowed.files }));
                            let access = allowed.engine_access_for(&granted_access);
                            if engine {
                                let replaced = match privacy.apply(access).await {
                                    Ok(()) => Engine::replace(process.take(), &id, allowed, &granted_access, &options, out.clone()).await,
                                    Err(_) => Err(COVER.into()),
                                };
                                process = keep(replaced, state);
                            }
                            if process.is_none() {
                                if socket.send(Message::text(format!("ended {id}"))).await.is_err() { return dropped(LOST); }
                            } else {
                                set(state, |s| { s.access = Some(access.to_owned()); s.permissions = Some(allowed); });
                            }
                        }
                        health(enabled, state)
                    }
                    Control::Refresh => {
                        if !validated { continue; }
                        health(enabled, state)
                    }
                    Control::UacBegin => {
                        if !validated { continue; }
                        Message::text(json!({ "op": "uac-begin" }).to_string())
                    }
                    Control::EndParticipant(id) => {
                        // Only someone the dashboard listed: the dashboard ends their connection, whatever their role.
                        if !validated || !state.lock().unwrap().participants.iter().any(|p| p.id == id) { continue; }
                        Message::text(json!({ "op": "participant-end", "id": id }).to_string())
                    }
                }
            }
            _ = heartbeat.tick(), if validated => health(enabled, state),
            _ = desktop.due(), if process.is_some() => {
                let was = desktop.blocked();
                let change = desktop.look();
                // Whatever the viewer holds goes up before anything else, so no key stays down behind the screen or after it.
                if desktop.blocked() != was {
                    if let Err(ended) = release_held(&mut process, &mut desktop, state).await {
                        if !matches!(timeout(Duration::from_secs(5), socket.send(ended)).await, Ok(Ok(()))) { return dropped(LOST); }
                        continue;
                    }
                }
                let Some(change) = change else { continue };
                set(state, |s| {
                    s.secure_desktop = change.map(secure_desktop::Reason::name);
                    crate::log::line(change.map_or("remote input goes on", secure_desktop::Reason::event));
                });
                secure_desktop_message(change)
            }
            _ = async { tokio::time::sleep_until(pending_power.as_ref().unwrap().ready).await },
                if pending_power.is_some() => {
                let request = pending_power.take().unwrap();
                let hold = hold.clone();
                tokio::task::spawn_blocking(move || {
                    let held = *hold.borrow();
                    if request.run(held).is_err() {
                        crate::log::line("power request canceled or failed");
                    }
                });
                continue;
            }
            Some(event) = uac.events.recv(), if validated => match event {
                crate::uac::Event::Record(record) => Message::binary([crate::uac::TAG.as_slice(), &record].concat()),
                crate::uac::Event::Up(up) => {
                    if crate::uac::set_ready(false) { crate::apply_policy(); }
                    Message::text(json!({ "op": "uac-link", "up": up }).to_string())
                }
            },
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
                let said = match frame {
                    // The first picture: streaming works.
                    Ok(bytes) => {
                        if bytes.get(16) == Some(&1) { set(state, |s| s.engine_problem = None); }
                        if !matches!(timeout(Duration::from_secs(5), socket.send(Message::binary(bytes))).await, Ok(Ok(()))) { return dropped(LOST); }
                        continue;
                    }
                    Err(said) => said,
                };
                if recovering.is_some_and(|at| at.elapsed() < Duration::from_secs(20)) &&
                    !*hold.borrow() && !crate::settings::locked() {
                    sleep(Duration::from_millis(500)).await;
                    let replaced = Engine::replace(process.take(), &id, allowed, &granted_access, &options, out.clone()).await;
                    process = keep(replaced, state);
                    if process.is_some() { continue; }
                } else if let Some(engine) = process.take() {
                    let (code, why) = engine.why_ended(&said).await;
                    crate::log::line(&format!("the streaming engine ended (exit code {})", code.map_or("unknown".into(), |c| c.to_string())));
                    let why = desktop.shown().map_or(why, |screen| screen.ended().into());
                    set(state, |s| s.engine_failed(why));
                }
                Message::text(format!("ended {id}"))
            }
            msg = socket.next() => {
                if validated { deadline = tokio::time::Instant::now() + SILENCE; }
                let msg = match msg {
                    Some(Ok(msg)) => msg,
                    _ => return dropped(LOST),
                };
                match msg {
                    Message::Ping(_) => { if !matches!(timeout(Duration::from_secs(5), socket.flush()).await, Ok(Ok(()))) { return dropped(LOST); } continue; }
                    Message::Close(frame) => {
                        return match frame.map(|f| u16::from(f.code)) {
                            Some(REMOVED) => Ended::Revoked,
                            Some(REPLACED) => Ended::Replaced,
                            _ => dropped("The dashboard closed the connection. Reconnecting…"),
                        };
                    }
                    Message::Text(raw) => {
                        let Ok(data) = serde_json::from_str::<Value>(&raw) else { continue; };
                        let id = data["id"].as_str().unwrap_or_default();
                        let op = data["op"].as_str();
                        if !dashboard_may(op) {
                            continue;
                        }
                        match data["op"].as_str() {
                            Some("consent-request") if validated => {
                                let policy = state.lock().unwrap().policy;
                                if !policy.ask_first {
                                    // Not asking here: the dashboard's grant stands, narrowed by this computer as always.
                                    Message::text(consent_reply(id, Some(Permissions { clipboard: true, elevated: true, ..policy.allow })))
                                } else if consent_request.is_some() || id.is_empty()
                                    // A stream starts only when none runs. Joining a running stream as a viewer (join) needs one.
                                    || process.is_some() != (data["join"] == true)
                                    || process.as_ref().is_some_and(|p| p.id == id) {
                                    Message::text(consent_reply(id, None))
                                } else {
                                    if let Err(ended) = release_held(&mut process, &mut desktop, state).await {
                                        if !matches!(timeout(Duration::from_secs(5), socket.send(ended)).await, Ok(Ok(()))) { return dropped(LOST); }
                                        if !matches!(timeout(Duration::from_secs(5), socket.send(Message::text(consent_reply(id, None)))).await, Ok(Ok(()))) { return dropped(LOST); }
                                        continue;
                                    }
                                    consent_request = Some(Asked::from(id, &data));
                                    consent = None;
                                    consent_task = Some(crate::consent::request(id, &data, policy.allow));
                                    consent_until = Some(tokio::time::Instant::now() + crate::consent::WAIT);
                                    continue;
                                }
                            }
                            Some("uac-key") if validated => {
                                crate::uac::key_arrived(data["key"].as_str().unwrap_or_default());
                                continue;
                            }
                            Some("uac-ready") if validated => {
                                if !crate::uac::set_ready(data["ready"] == true) { continue; }
                                crate::log::line(if crate::uac::ready() { "the permission helper is connected" } else { "the permission helper is not connected" });
                                crate::apply_policy();
                                health(enabled, state)
                            }
                            Some("identity") if validated => {
                                crate::sync_identity(&data);
                                continue;
                            }
                            Some(op @ ("terminal-open" | "power")) if crate::shell::settings_tab_visible() => {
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
                                        crate::log::line("connections allowed");
                                        s.set_running(true);
                                    }
                                    enabled = s.running && !crate::settings::locked();
                                });
                                heartbeat.reset();
                                health(enabled, state)
                            }
                            Some("start") => {
                                let (running, mut local, ask_first) = { let s = state.lock().unwrap(); (s.running, s.policy.allow, s.policy.ask_first) };
                                // A start while a stream runs, or one this computer can't run now, is refused before
                                // anything about the running stream (its consent, its limits) is touched.
                                // Asking first, a stream starts only for the request the person here allowed, with no
                                // more than they chose, within moments of the answer. Anything else is refused.
                                let asked = consent.as_ref().is_some_and(|c| c.matches(id, &data));
                                if process.is_some() || !validated || !enabled || !running || crate::settings::locked() || (ask_first && !asked) {
                                    Message::text(format!("ended {id}"))
                                } else {
                                    let granted = consent.take().filter(|_| asked).map(|c| c.granted);
                                    if let Some(granted) = granted { local = local.intersect(granted); }
                                    stream_consent = None;
                                    // The dashboard's grant, narrowed by this computer. Anything it can't read counts as refused.
                                    admin = data["admin"] == true && (!asked || local.elevated);
                                    granted_access = data["access"].as_str().unwrap_or_default().to_owned();
                                    allowed = Permissions::for_account(&granted_access, &data["permissions"], admin).and(local);
                                    if asked { allowed = allowed.intersect(local); }
                                    let access = allowed.engine_access_for(&granted_access);
                                    options = data["options"].as_str().unwrap_or_default().to_owned();
                                    let started = match privacy.apply(access).await {
                                        Ok(()) => Engine::replace(None, id, allowed, &granted_access, &options, out.clone()).await,
                                        Err(_) => Err(COVER.into()),
                                    };
                                    process = keep(started, state);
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
                                        stream_consent = granted;
                                        // What the stream may do after this computer's limits, not the dashboard's raw grant.
                                        transfers.begin(id, &json!({ "admin": admin, "clipboard": allowed.clipboard, "files": allowed.files }));
                                        continue;
                                    }
                                    Message::text(format!("ended {id}"))
                                }
                            }
                            Some("stop") => {
                                if consent_request.as_ref().is_some_and(|a| a.id == id) {
                                    consent_request = None;
                                    consent_until = None;
                                    consent_task = None;
                                    crate::consent::withdraw(id);
                                }
                                if consent.as_ref().is_some_and(|c| c.asked.id == id) { consent = None; }
                                if process.as_ref().is_some_and(|p| p.id == id) {
                                    process = None;
                                    set(state, LinkState::clear_stream);
                                }
                                continue;
                            }
                            Some("input") => {
                                if let Some(p) = process.as_mut().filter(|p| p.id == id) {
                                    let Some(line) = data["line"].as_str() else { continue; };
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
                                crate::log::line(job.0.event());
                                let tx = tx.clone();
                                tokio::task::spawn_blocking(move || {
                                    if job.run().is_ok() {
                                        let _ = tx.send(Control::DisplaysChanged(session, device));
                                        return;
                                    }
                                    crate::log::line("virtual display change failed");
                                    // The display list changed: the dashboard hears it now, not at the next heartbeat.
                                    let _ = tx.send(Control::Refresh);
                                });
                            }
                            Err(reason) => {
                                crate::virtual_display::record_error(Some(reason.into()));
                                crate::log::line("virtual display request refused");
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
                                    // Behind one of Windows' secure screens, or while the person here is asked about a
                                    // connection, no input reaches it. Choosing a display still may.
                                    let waits = desktop.blocked() || consent_request.is_some() || quiet_until.is_some_and(|until| Instant::now() < until);
                                    if waits && !line.starts_with("display ") { continue; }
                                    if line.len() > 64 || line.contains(['\n', '\r']) || !matches!(timeout(Duration::from_secs(1), p.input.write_all(format!("{line}\n").as_bytes())).await, Ok(Ok(()))) {
                                        p.give_up();
                                    } else { desktop.sent(line); }
                                }
                                continue;
                            }
                            Some("participants") if validated => {
                                // Shown in the window and the tray. A malformed list shows nobody rather than a guess.
                                let list = read_participants(&data["list"]).unwrap_or_default();
                                set(state, |s| s.participants = if s.streaming { list } else { Vec::new() });
                                continue;
                            }
                            Some("keyframe") => {
                                // Someone joined the stream as a viewer: ask the engine for a fresh keyframe, at most once
                                // a second. The engine sends none by itself. The dashboard asks again until one arrives.
                                if let Some(p) = process.as_mut().filter(|p| p.id == id) {
                                    if p.asked_keyframe.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) { continue; }
                                    p.asked_keyframe = Some(Instant::now());
                                    let _ = timeout(Duration::from_secs(1), p.input.write_all(b"keyframe\n")).await;
                                }
                                continue;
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
                                    if !matches!(timeout(Duration::from_secs(1), p.input.write_all(b"stats\n")).await, Ok(Ok(()))) { p.give_up(); }
                                }
                                continue;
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
                                        p.give_up();
                                    } else { p.tune = Some(line); }
                                }
                                continue;
                            }
                            Some("access") => {
                                if !validated || *hold.borrow() || crate::settings::locked()
                                    || !process.as_ref().is_some_and(|p| p.id == id) { continue; }
                                let mut local = state.lock().unwrap().policy.allow;
                                if let Some(granted) = stream_consent { local = local.intersect(granted); }
                                admin = data["admin"] == true && stream_consent.is_none_or(|g| g.elevated);
                                granted_access = data["access"].as_str().unwrap_or_default().to_owned();
                                allowed = Permissions::for_account(&granted_access, &data["permissions"], admin).and(local);
                                if stream_consent.is_some() { allowed = allowed.intersect(local); }
                                let access = allowed.engine_access_for(&granted_access);
                                transfers.permissions(id, &json!({ "admin": admin, "clipboard": allowed.clipboard, "files": allowed.files }));
                                let replaced = match privacy.apply(access).await {
                                    Ok(()) => Engine::replace(process.take(), id, allowed, &granted_access, &options, out.clone()).await,
                                    Err(_) => Err(COVER.into()),
                                };
                                process = keep(replaced, state);
                                if process.is_some() {
                                    set(state, |s| {
                                        s.access = Some(access.to_owned());
                                        s.permissions = Some(allowed);
                                    });
                                    continue;
                                }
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
                                if validated { transfers.on_text(id, &data["msg"]); }
                                continue;
                            }
                            Some(op @ ("files-open" | "files-close" | "files")) => {
                                // Checked by files.rs against this computer's switches, the lock and its folder rules.
                                files.on_text(op, &data, validated && !*hold.borrow() && !crate::settings::locked() && !asks_first(state));
                                continue;
                            }
                            Some(op @ ("terminal-open" | "terminal-input" | "terminal-resize" | "terminal-close")) => {
                                // Checked by terminal.rs against the opt-in, the lock, replay and its limits.
                                terminals.on_text(op, &data, validated && !*hold.borrow() && !asks_first(state));
                                continue;
                            }
                            Some("wake") => {
                                // A magic packet for another computer on this network, checked by wake.rs against the
                                // opt-in, the lock, replay, its rate limit and this computer's own networks.
                                let (answer, event) = crate::wake::handle(&data, validated && !*hold.borrow() && !asks_first(state));
                                if let Some(event) = event { crate::log::line(event); }
                                Message::text(answer)
                            }
                            Some("power") => {
                                // One of three fixed actions, checked by power.rs against the opt-in, the lock and replay.
                                // Schedule only after sending the answer. This connection owns the grace period.
                                let (answer, action) = crate::power::handle(&data, validated && !*hold.borrow() && !asks_first(state), pending_power.is_some());
                                if !matches!(timeout(Duration::from_secs(5), socket.send(Message::text(answer))).await, Ok(Ok(()))) {
                                    return dropped(LOST);
                                }
                                if let Some(action) = action {
                                    crate::log::line(action.event());
                                    pending_power = Some(crate::power::Scheduled::new(action, &data));
                                }
                                continue;
                            }
                            _ => continue,
                        }
                    }
                    Message::Binary(frame) => {
                        if validated && !uac.take(&frame) {
                            if frame.get(16) == Some(&0x12) { files.on_binary(&frame); } else { transfers.on_binary(&frame); }
                        }
                        continue;
                    }
                    _ => continue,
                }
            }
        };
        if !matches!(timeout(Duration::from_secs(5), socket.send(reply)).await, Ok(Ok(()))) {
            return dropped(LOST);
        }
    }
}

/// What the dashboard may ask of this computer over the bridge, whoever is signed in there. Checking for and
/// installing an update of this app is not on the list: only the person at this computer starts one, from the app's
/// own window (main.rs check_update and install_update are window commands, and no remote page can reach them).
const DASHBOARD_OPS: &[&str] = &[
    "identity", "paired", "start", "stop", "input", "stats", "tune", "access", "permissions", "transfer", "wake", "power",
    "files-open", "files", "files-close", "terminal-open", "terminal-input", "terminal-resize", "terminal-close", "consent-request",
    "participants", "keyframe", "uac-key", "uac-ready",
];

/// Tells the dashboard that a Windows screen paused remote input, or with None that input goes on.
fn secure_desktop_message(reason: Option<secure_desktop::Reason>) -> Message {
    Message::text(json!({ "op": "secure-desktop", "reason": reason.map(secure_desktop::Reason::name) }).to_string())
}

const LOST: &str = "Lost the connection to the dashboard. Reconnecting…";
const COVER: &str = "The privacy cover couldn't be shown, so the stream didn't start. Restart Remote Host and try again.";

/// The engine for the stream, or the reason it has none in the state.
fn keep(engine: Result<Engine, String>, state: &Shared) -> Option<Engine> {
    engine.map_err(|why| {
        crate::log::line(&format!("stream failed: {why}"));
        set(state, |s| s.engine_failed(why));
    }).ok()
}

/// Releases what the viewer holds down. An engine that doesn't take it is ended, which releases it too: closing its
/// input does, and it is killed if it hangs. Err is what the dashboard then hears.
async fn release_held<S: secure_desktop::Source>(process: &mut Option<Engine>, desktop: &mut secure_desktop::Watch<S>, state: &Shared) -> Result<(), Message> {
    let lines = desktop.releases();
    let Some(engine) = process.as_mut().filter(|_| !lines.is_empty()) else { return Ok(()) };
    let text = lines.join("\n") + "\n";
    // Flushed, because on Windows a write only reports an earlier one's failure.
    let written = async { engine.input.write_all(text.as_bytes()).await?; engine.input.flush().await };
    if matches!(timeout(Duration::from_secs(1), written).await, Ok(Ok(()))) {
        desktop.released();
        return Ok(());
    }
    let ended = Message::text(format!("ended {}", engine.id));
    *process = None;
    crate::log::line("the streaming engine took no more input, so it was ended");
    set(state, |s| s.engine_failed(engine_reason(None, "")));
    Err(ended)
}

/// How long remote input still waits after a consent prompt closed, so a click meant for it lands nowhere.
const CONSENT_QUIET: Duration = Duration::from_millis(500);

/// How long an answer to "Ask me before each connection" holds for the stream it was about.
const CONSENT_HOLD: Duration = Duration::from_secs(15);

/// A consent request shown to the person here: the stream id, who asked, for what access and settings.
#[derive(Clone, Debug)]
struct Asked { id: String, viewer: String, access: String, options: String }

impl Asked {
    fn from(id: &str, data: &Value) -> Self {
        let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
        Self { id: id.to_owned(), viewer: text("viewer"), access: text("access"), options: text("options") }
    }
}

/// What the person here allowed, bound to the request they saw and only for a short while.
#[derive(Clone, Debug)]
struct Allowed { asked: Asked, granted: Permissions, until: Instant }

impl Allowed {
    /// Whether a `start` is the stream the person allowed: same id, viewer and settings, no more access than they saw
    /// asked for, before the answer lapses.
    fn matches(&self, id: &str, start: &Value) -> bool {
        // The request names the session's access (view, user, full); the start names the engine's, where Control with
        // elevated keys runs "elevated". Elevated keys themselves stay within what the person allowed (granted).
        let level = |access: Option<&str>| match access { Some("view") => Some(0), Some("user" | "elevated") => Some(1), Some("full") => Some(2), _ => None };
        let within = matches!((level(start["access"].as_str()), level(Some(self.asked.access.as_str()))), (Some(a), Some(b)) if a <= b);
        Instant::now() < self.until && self.asked.id == id && within
            && start["viewer"].as_str() == Some(self.asked.viewer.as_str())
            && start["options"].as_str() == Some(self.asked.options.as_str())
    }
}

/// While this computer asks before each connection, the terminal, the file manager, power actions and wake requests
/// are off: they open without a stream, so there is no connection for the person here to allow.
fn asks_first(state: &Shared) -> bool {
    state.lock().unwrap().policy.ask_first
}

/// The answer to a consent request: what the person here allowed, or a refusal.
fn consent_reply(id: &str, granted: Option<Permissions>) -> String {
    json!({ "op": "consent", "id": id, "allow": granted.is_some(),
        "clipboard": granted.is_some_and(|p| p.clipboard), "elevated": granted.is_some_and(|p| p.elevated) }).to_string()
}

fn dashboard_may(op: Option<&str>) -> bool {
    op.is_some_and(|op| DASHBOARD_OPS.contains(&op))
}

/// What an engine wrote, for the stream it belongs to: a packet, or at its end the last line it said.
type Frame = (Arc<str>, Result<Vec<u8>, String>);

/// The last line of `text` worth showing: printable and short.
fn last_line(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default();
    line.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// Why the engine ended, for the person here. It exits with 2 when a stream can't start and 3 when a running one
/// stops, and says why (its README). Anything else is a crash, whatever it wrote.
fn engine_reason(code: Option<i32>, said: &str) -> String {
    let said = said.trim_start_matches("The stream stopped on the host.").trim();
    match code {
        Some(2) if !said.is_empty() => format!("Streaming couldn't start. {said}"),
        Some(3) if !said.is_empty() => format!("Streaming stopped. {said}"),
        _ => "The streaming engine stopped unexpectedly. Connect again. If it keeps happening, update the graphics driver.".into(),
    }
}

// Dropping the session kills capture, including on disconnect, Stop and app exit.
struct Engine {
    id: String,
    generation: Arc<str>,
    child: Option<tokio::process::Child>,
    input: tokio::process::ChildStdin,
    /// When the engine was last asked for statistics.
    asked_stats: Option<Instant>,
    /// When the engine was last asked for a keyframe for a joining viewer.
    asked_keyframe: Option<Instant>,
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
        out: mpsc::Sender<Frame>) -> Result<Self, String> {
        const SETTINGS: &str = "The dashboard asked for a stream this version can't make. Update Remote Host and the dashboard.";
        let mut tune = None;
        if let Some(mut old) = old {
            tune = old.tune.take();
            let child = old.child.take();
            drop(old); // EOF releases held keys before another engine can read input.
            if let Some(mut child) = child {
                if timeout(Duration::from_secs(1), child.wait()).await.is_err() { let _ = child.kill().await; }
            }
        }
        let mut options = allowed.engine_options(options).ok_or(SETTINGS)?;
        if !allowed.elevated {
            let mut fields: Vec<_> = options.split_whitespace().collect();
            fields[10] = "0";
            options = fields.join(" ");
        }
        let mut engine = Self::launch(&engine_path()?, id, allowed.engine_access_for(granted), &options, out).await?;
        // The quality the viewer had settled on survives the engine being replaced under the same stream.
        if let Some(line) = tune {
            if matches!(timeout(Duration::from_secs(1), engine.input.write_all(format!("{line}\n").as_bytes())).await, Ok(Ok(()))) {
                engine.tune = Some(line);
            }
        }
        Ok(engine)
    }

    /// Ends an engine that takes no more input. The reader then reports the end, with the reason if it gave one.
    fn give_up(&mut self) {
        if let Some(child) = &mut self.child { let _ = child.start_kill(); }
    }

    /// Its exit code, and why it ended by itself from that and the last thing it said.
    async fn why_ended(mut self, said: &str) -> (Option<i32>, String) {
        let status = match self.child.take() {
            Some(mut child) => timeout(Duration::from_secs(1), child.wait()).await.ok().and_then(Result::ok),
            None => None,
        };
        let code = status.and_then(|s| s.code());
        (code, engine_reason(code, said))
    }

    async fn launch(
        path: &Path,
        id: &str,
        access: &str,
        options: &str,
        out: mpsc::Sender<Frame>,
    ) -> Result<Self, String> {
        const BLOCKED: &str = "Windows couldn't start the streaming engine. Check that antivirus software didn't block remote-engine.exe, or run the installer again.";
        if !matches!(access, "full" | "elevated" | "user" | "view")
            || id.len() != 32
            || !id.is_ascii()
            || options.len() > 1024
            || options.contains(['\r', '\n'])
        {
            return Err("The dashboard sent a stream request this app can't read.".into());
        }
        let mut prefix = Vec::new();
        for offset in (0..32).step_by(2) {
            prefix.push(u8::from_str_radix(&id[offset..offset + 2], 16).map_err(|_| "The dashboard sent a stream request this app can't read.")?);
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
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = crate::tray::spawn_engine(&mut cmd).map_err(|_| BLOCKED)?;
        let (Some(mut input), Some(mut stdout), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err(BLOCKED.into());
        };
        input.write_all(format!("{options}\n").as_bytes()).await.map_err(|_| engine_reason(None, ""))?;
        // Read to its end so the engine never waits on it. Only the tail matters.
        let said = tokio::spawn(async move {
            let (mut tail, mut chunk) = (Vec::new(), [0; 1024]);
            while let Ok(n @ 1..) = stderr.read(&mut chunk).await {
                tail.extend_from_slice(&chunk[..n]);
                tail.drain(..tail.len().saturating_sub(2048));
            }
            last_line(&tail)
        });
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
                if out.send((stream.clone(), Ok(packet))).await.is_err() {
                    break;
                }
            }
            let said = timeout(Duration::from_secs(1), said).await.ok().and_then(Result::ok).unwrap_or_default();
            let _ = out.send((stream, Err(said))).await;
        });
        Ok(Self {
            id: id.to_owned(),
            generation,
            input,
            child: Some(child),
            asked_stats: None,
            asked_keyframe: None,
            tune: None,
            asked_tune: None,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // ---------- pinned pairing against a dashboard with its own certificate (tests/fixtures) ----------

    use crate::pairing_code::tests::EC_PIN;
    const RSA_PIN: &str = "aFnvTDhS2ZHC3JKqCyGlTRfxhYLVopHL3I0eKFxlAts";
    type TlsSocket = tungstenite::WebSocket<rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>>;

    /// A dashboard on 127.0.0.1 with the self-signed EC certificate, serving one WebSocket with `script`. Returns its
    /// origin and whether a WebSocket was accepted at all.
    fn self_signed_dashboard(script: impl FnOnce(&mut TlsSocket) + Send + 'static) -> (String, std::thread::JoinHandle<bool>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("https://{}", listener.local_addr().unwrap());
        let config = self_signed();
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

    /// The same dashboard answering one plain HTTPS request with `answer`.
    pub(crate) fn self_signed_page(answer: &'static str) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("https://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (tcp, _) = listener.accept().unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(Arc::new(self_signed())).unwrap(), tcp);
            let _ = tls.read(&mut [0; 1024]);
            tls.write_all(answer.as_bytes()).unwrap();
            let _ = tls.read(&mut [0; 1024]);
        });
        (origin, server)
    }

    fn self_signed() -> rustls::ServerConfig {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions().unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(include_bytes!("../tests/fixtures/pinned-ec.der").to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(include_bytes!("../tests/fixtures/pinned-ec.key.der").to_vec())))
            .unwrap()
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

    fn enrolled(proof: Option<String>, expires: Option<u64>) -> Message {
        let mut reply = json!({ "op": "enrolled", "deviceId": "a".repeat(32), "credential": "b".repeat(43) });
        if let Some(proof) = proof { reply["proof"] = json!(proof); }
        if let Some(expires) = expires { reply["expiresAt"] = json!(expires); }
        Message::text(reply.to_string())
    }

    const SECRET: [u8; 16] = [7; 16];

    /// A code for this test dashboard, as Add device would write it.
    fn code_for(origin: &str, pin: Option<&str>) -> PairingCode {
        crate::pairing_code::parse(&crate::pairing_code::tests::encode(origin, SECRET, pin)).unwrap()
    }

    #[tokio::test]
    async fn a_pinned_code_pairs_without_sending_its_secret() {
        let nonce = "N".repeat(43);
        let (origin, server) = self_signed_dashboard({
            let nonce = nonce.clone();
            move |socket| {
                let hello = read_json(socket);
                assert_eq!((hello["op"].as_str(), hello["v"].as_u64()), (Some("enroll"), Some(2)));
                assert!(hello.get("code").is_none() && hello.get("secret").is_none(), "the secret never travels");
                socket.send(Message::text(json!({ "op": "challenge", "nonce": nonce }).to_string())).unwrap();
                let redeem = read_json(socket);
                assert_eq!(redeem["op"], "redeem");
                let origin = format!("https://{}", socket.get_ref().sock.local_addr().unwrap());
                assert_eq!(redeem["id"], crate::tls::enroll_id(&SECRET, &nonce, &origin, Some(EC_PIN)));
                socket.send(enrolled(Some(crate::tls::enroll_proof(&SECRET, &nonce, &origin, Some(EC_PIN))), Some(1))).unwrap();
            }
        });
        let queue = Queue::load(None);
        let code = code_for(&origin, Some(EC_PIN));
        let enrolled = crate::settings::unlocked_for_test(enroll(&code, "Pinned", "desktop", &queue)).await.unwrap();
        assert!(server.join().unwrap());
        assert!(enrolled.temporary, "expiresAt marks a temporary pairing");
        assert_eq!(crate::credstore::load(&origin).map(|c| c.device_id), Some("a".repeat(32)));
        crate::credstore::delete(&origin);
    }

    #[tokio::test]
    async fn nothing_is_saved_when_the_dashboard_cannot_prove_it_issued_the_code() {
        // Someone who saw the id but not the secret: any proof they make is wrong.
        let (origin, server) = self_signed_dashboard(|socket| {
            read_json(socket);
            socket.send(Message::text(json!({ "op": "challenge", "nonce": "N".repeat(43) }).to_string())).unwrap();
            let redeem = read_json(socket);
            socket.send(enrolled(redeem["id"].as_str().map(str::to_owned), None)).unwrap();
        });
        let code = code_for(&origin, Some(EC_PIN));
        let error = crate::settings::unlocked_for_test(enroll(&code, "Pinned", "desktop", &Queue::load(None))).await.unwrap_err();
        assert!(server.join().unwrap());
        assert!(error.contains("couldn't prove"), "{error}");
        assert!(crate::credstore::load(&origin).is_none());
        // Nor without any proof.
        let (origin, server) = self_signed_dashboard(|socket| {
            read_json(socket);
            socket.send(Message::text(json!({ "op": "challenge", "nonce": "N".repeat(43) }).to_string())).unwrap();
            read_json(socket);
            socket.send(enrolled(None, None)).unwrap();
        });
        let code = code_for(&origin, Some(EC_PIN));
        assert!(crate::settings::unlocked_for_test(enroll(&code, "Pinned", "desktop", &Queue::load(None))).await.is_err());
        assert!(server.join().unwrap());
        assert!(crate::credstore::load(&origin).is_none());
    }

    #[tokio::test]
    async fn a_bad_challenge_or_a_refusal_ends_pairing() {
        let (origin, server) = self_signed_dashboard(|socket| {
            read_json(socket);
            socket.send(Message::text(json!({ "op": "challenge", "nonce": "short" }).to_string())).unwrap();
        });
        let error = redeem(&code_for(&origin, Some(EC_PIN)), "Pinned", "desktop").await.map(|_| ()).unwrap_err();
        assert!(error.contains("Update the dashboard"), "{error}");
        assert!(server.join().unwrap());
        let (origin, server) = self_signed_dashboard(|socket| {
            read_json(socket);
            let _ = socket.close(Some(CloseFrame { code: CODE_REFUSED.into(), reason: "".into() }));
            let _ = socket.flush();
        });
        let error = redeem(&code_for(&origin, Some(EC_PIN)), "Pinned", "desktop").await.map(|_| ()).unwrap_err();
        assert!(error.contains("wrong, used, withdrawn or expired"), "{error}");
        assert!(server.join().unwrap());
    }

    #[tokio::test]
    async fn a_code_pin_connects_only_to_that_key() {
        // Another key than the code names: the handshake fails and nothing reaches the server.
        let (origin, server) = self_signed_dashboard(|_| panic!("no WebSocket without the pinned key"));
        let error = redeem(&code_for(&origin, Some(RSA_PIN)), "Pinned", "desktop").await.map(|_| ()).unwrap_err();
        assert_eq!(error, LINK_KEY);
        assert!(!server.join().unwrap());
        // Without a pin, a certificate Windows doesn't trust is refused before anything is sent.
        let (origin, server) = self_signed_dashboard(|_| panic!("no WebSocket over an untrusted certificate"));
        assert!(redeem(&code_for(&origin, None), "Plain", "desktop").await.is_err());
        assert!(!server.join().unwrap());
    }

    #[tokio::test]
    async fn pairing_refuses_a_code_for_another_dashboard() {
        let bridge = Bridge::start("https://remote.example.com", Policy::default(), false, Queue::load(None)).unwrap();
        let code = crate::pairing_code::parse(crate::pairing_code::tests::LOCAL).unwrap();
        let error = bridge.pair_with_code("Test", "desktop", &code).await.unwrap_err();
        assert!(error.contains("another dashboard"), "{error}");
    }

    /// Against a real dashboard serving the EC fixture certificate: REMOTE_E2E_CODE is a code from Add device (or
    /// POST /api/devices/codes), REMOTE_E2E_ORIGIN its origin. Run with
    /// `cargo test --locked pinned_enroll_against_a_dashboard -- --ignored`, or scripts/pairing-e2e.mjs.
    #[tokio::test]
    #[ignore = "needs a running dashboard"]
    async fn pinned_enroll_against_a_dashboard() {
        let origin = std::env::var("REMOTE_E2E_ORIGIN").unwrap();
        let code = crate::pairing_code::parse(&std::env::var("REMOTE_E2E_CODE").unwrap()).unwrap();
        assert_eq!(code.origin, crate::dashboard::normalize(&origin).unwrap());
        assert_eq!(code.pin.as_deref(), Some(EC_PIN), "the dashboard puts its own key in the code");
        // A code with the right origin and pin but another secret: refused, and nothing it could replay is learned.
        let wrong = PairingCode { secret: [0; 16], ..code.clone() };
        let refused = crate::settings::unlocked_for_test(enroll(&wrong, "E2E", "desktop", &Queue::load(None))).await;
        assert!(refused.as_ref().is_err_and(|e| e.contains("wrong, used")), "{refused:?}");
        let enrolled = crate::settings::unlocked_for_test(enroll(&code, "E2E", "desktop", &Queue::load(None))).await.unwrap();
        let credential = crate::credstore::load(&code.origin).expect("saved after the proof");
        println!("E2E deviceId={} temporary={}", credential.device_id, enrolled.temporary);
        // The pinned origin now connects only to that key.
        crate::tls::set_pin(&code.origin, code.pin.as_deref()).unwrap();
        // Past TLS: without the credential's headers, the dashboard answers with an HTTP refusal.
        let pinned = connect_async(endpoint(&code.origin, "/api/host").unwrap().as_str()).await;
        assert!(matches!(pinned, Ok(_) | Err(tungstenite::Error::Http(_))), "{:?}", pinned.err());
        crate::tls::set_pin(&code.origin, None).unwrap();
        assert!(connect_async(endpoint(&code.origin, "/api/host").unwrap().as_str()).await.is_err_and(|e| certificate_refused(&e)));
        // A used code is refused.
        let again = crate::settings::unlocked_for_test(enroll(&code, "E2E", "desktop", &Queue::load(None))).await;
        assert!(again.is_err(), "{again:?}");
        crate::credstore::delete(&code.origin);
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
            include_str!("../../dashboard/server/pairing.ts"),
            include_str!("../../dashboard/server/files.ts"),
            include_str!("../../dashboard/server/terminal.ts"),
            include_str!("../../dashboard/server/transfer.ts"),
            include_str!("../../dashboard/server/power.ts"),
            include_str!("../../dashboard/server/wake.ts"),
            include_str!("../../dashboard/server/uac.ts"),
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
    fn participants_lists_are_checked_before_they_are_shown() {
        let id = |c: char| c.to_string().repeat(32);
        let ok = json!([{ "id": id('a'), "name": "Ada", "seat": "control" }, { "id": id('b'), "name": "Bo", "seat": "view" }]);
        let read = read_participants(&ok).unwrap();
        assert_eq!(read.iter().map(|p| (p.name.as_str(), p.seat)).collect::<Vec<_>>(), [("Ada", "control"), ("Bo", "view")]);
        assert!(read_participants(&json!([])).unwrap().is_empty());
        assert_eq!(read.iter().map(|p| p.access).collect::<Vec<_>>(), ["control", "view"], "an older dashboard sends no access");
        let access = |seat: &str, access: Value| read_participants(&json!([{ "id": id('a'), "name": "Ada", "seat": seat, "access": access }])).map(|l| l[0].access);
        assert_eq!(access("control", json!("administrative")), Some("administrative"));
        assert_eq!(access("control", json!("view")), Some("view"));
        assert_eq!(access("view", json!("administrative")), Some("view"), "watching is View only");
        assert_eq!((access("control", json!("owner")), access("control", json!(1))), (None, None));
        for bad in [
            json!([{ "id": id('a'), "name": "Ada", "seat": "control" }, { "id": id('b'), "name": "Bo", "seat": "control" }]),
            json!([{ "id": "short", "name": "Ada", "seat": "view" }]),
            json!([{ "id": id('g'), "name": "Ada", "seat": "view" }]),
            json!([{ "id": id('a'), "name": "Ada\u{7}", "seat": "view" }]),
            json!([{ "id": id('a'), "name": "", "seat": "view" }]),
            json!([{ "id": id('a'), "name": "x".repeat(81), "seat": "view" }]),
            json!([{ "id": id('a'), "name": "Ada", "seat": "owner" }]),
            json!({ "id": id('a') }),
            json!((0..65).map(|_| json!({ "id": id('a'), "name": "A", "seat": "view" })).collect::<Vec<_>>()),
        ] { assert!(read_participants(&bad).is_none(), "{bad}"); }
    }

    #[test]
    fn a_consent_answer_holds_only_for_the_request_it_was_about() {
        let request = json!({ "viewer": "Ada", "access": "user", "options": "1920 1080 60 20000" });
        let allowed = |until: Instant| Allowed { asked: Asked::from("s1", &request), granted: Permissions::NONE, until };
        let fresh = allowed(Instant::now() + CONSENT_HOLD);
        let start = |id: &str, viewer: &str, access: &str, options: &str| json!({ "id": id, "viewer": viewer, "access": access, "options": options });
        assert!(fresh.matches("s1", &start("s1", "Ada", "user", "1920 1080 60 20000")));
        assert!(fresh.matches("s1", &start("s1", "Ada", "elevated", "1920 1080 60 20000")), "Control with elevated keys runs elevated");
        assert!(fresh.matches("s1", &start("s1", "Ada", "view", "1920 1080 60 20000")), "less than asked is fine");
        assert!(!fresh.matches("s1", &start("s1", "Ada", "full", "1920 1080 60 20000")), "more access than the person saw");
        assert!(!fresh.matches("s2", &start("s2", "Ada", "user", "1920 1080 60 20000")), "another stream");
        assert!(!fresh.matches("s1", &start("s1", "Bob", "user", "1920 1080 60 20000")), "another viewer");
        assert!(!fresh.matches("s1", &start("s1", "Ada", "user", "3840 2160 60 20000")), "other settings");
        assert!(!fresh.matches("s1", &start("s1", "Ada", "bogus", "1920 1080 60 20000")));
        assert!(!allowed(Instant::now()).matches("s1", &start("s1", "Ada", "user", "1920 1080 60 20000")), "the answer lapsed");
    }

    #[tokio::test]
    async fn asking_first_turns_off_power_and_wake() {
        // Shared::default() asks first, like a fresh install: power and wake refuse without looking at the request.
        let state = Shared::default();
        assert!(asks_first(&state));
        state.lock().unwrap().policy.ask_first = false;
        assert!(!asks_first(&state));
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

    thread_local! {
        /// The program tests on this thread run as the engine.
        pub static ENGINE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    }

    const STREAM: &str = "0123456789abcdef0123456789abcdef";
    const OPTIONS: &str = "1920 1080 60 20000 1 1 0 h264 0 0 1 focused 1 0 0 0 50 0 -1 0 0 0 0 0 -1";

    /// Runs `script` as the engine of a session whose dashboard side is `play`.
    #[cfg(windows)]
    async fn with_engine<F: Future<Output = ()>>(script: &str, desktop: secure_desktop::tests::Fake, state: Shared,
        play: impl FnOnce(WebSocketStream<tokio::net::TcpStream>, PathBuf) -> F)
    {
        crate::settings::unlocked_for_test(timeout(Duration::from_secs(60), async {
            let dir = tempfile::tempdir().unwrap();
            let engine = dir.path().join("engine.cmd");
            // The health report's encoder probe runs it too, at the same time.
            std::fs::write(&engine, format!("@if \"%1\"==\"probe\" exit 1\r\n{script}")).unwrap();
            ENGINE.with(|e| *e.borrow_mut() = Some(engine));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            { let mut s = state.lock().unwrap(); s.policy = Policy { allow: Permissions::ALL, share_health: false, ask_first: false, accept: true }; s.set_running(true); }
            let credential = DeviceCredential { device_id: "a".repeat(32), credential: "b".repeat(43) };
            let (_hold, mut held) = watch::channel(false);
            let dashboard = async {
                let mut server = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
                server.send(Message::text(r#"{"op":"paired"}"#)).await.unwrap();
                server.send(Message::text(json!({ "op": "start", "id": STREAM, "access": "user", "viewer": "Ada", "options": OPTIONS,
                    "permissions": { "input": true } }).to_string())).await.unwrap();
                play(server, dir.path().to_owned()).await;
            };
            tokio::select! {
                () = dashboard => {}
                ended = session(&origin, &credential, &state, &mut held, None, desktop) => panic!("the session ended early: {ended:?}"),
            }
            ENGINE.with(|e| *e.borrow_mut() = None);
        })).await.unwrap();
    }

    /// The next message that isn't a health report.
    #[cfg(windows)]
    async fn next_text(server: &mut WebSocketStream<tokio::net::TcpStream>) -> String {
        loop {
            if let Message::Text(text) = server.next().await.unwrap().unwrap() {
                if !text.contains("\"op\":\"health\"") && !text.contains("\"op\":\"transfer\"") { return text.to_string(); }
            }
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_stream_that_fails_keeps_its_reason() {
        use secure_desktop::{Look, Reason, tests::Fake};
        // Exit codes and words as remote-engine gives them.
        let state = Shared::default();
        with_engine("@echo starting 1>&2\r\n@echo The stream stopped on the host. The display was removed. 1>&2\r\n@exit 3\r\n", Fake::new(), state.clone(),
            async |mut server, _| assert_eq!(next_text(&mut server).await, format!("ended {STREAM}"))).await;
        assert_eq!(state.lock().unwrap().engine_problem.as_deref(), Some("Streaming stopped. The display was removed."));
        // Behind a secure screen that is the reason, whatever the engine said.
        let desktop = Fake::new();
        desktop.show(Look::Secure(Reason::Uac));
        let state = Shared::default();
        with_engine("@ping -n 3 127.0.0.1 >nul\r\n@exit 3\r\n", desktop, state.clone(), async |mut server, _| {
            assert!(next_text(&mut server).await.contains("uac"));
            assert_eq!(next_text(&mut server).await, format!("ended {STREAM}"));
        }).await;
        assert_eq!(state.lock().unwrap().engine_problem.as_deref(), Some(Reason::Uac.ended()));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn remote_input_waits_while_the_person_here_is_asked() {
        let state = Shared::default();
        with_engine("@findstr \"^\" > \"%~dp0lines.txt\"\r\n", secure_desktop::tests::Fake::new(), state.clone(), async |mut server, dir| {
            let input = |line: &str| Message::text(json!({ "op": "input", "id": STREAM, "line": line }).to_string());
            server.send(input("down 17")).await.unwrap();
            while !state.lock().unwrap().streaming { sleep(Duration::from_millis(10)).await; }
            state.lock().unwrap().policy.ask_first = true;
            let joining = "f".repeat(32);
            server.send(Message::text(json!({ "op": "consent-request", "id": joining, "join": true, "access": "view", "viewer": "Bo" }).to_string())).await.unwrap();
            while crate::consent::consent_status().is_none() { sleep(Duration::from_millis(10)).await; }
            // The controller tries to answer for the person here, by mouse and by keyboard.
            for line in ["move 5 5", "press 1", "release 1", "down 13", "up 13"] { server.send(input(line)).await.unwrap(); }
            sleep(Duration::from_millis(100)).await;
            crate::consent::consent_answer(joining.clone(), false, false, false).unwrap();
            assert!(next_text(&mut server).await.contains("\"allow\":false"));
            server.send(input("press 2")).await.unwrap();
            sleep(CONSENT_QUIET + Duration::from_millis(100)).await;
            server.send(input("down 66")).await.unwrap();
            server.send(Message::text(json!({ "op": "stop", "id": STREAM }).to_string())).await.unwrap();
            let lines = loop {
                let lines = std::fs::read_to_string(dir.join("lines.txt")).unwrap_or_default();
                if lines.contains("down 66") { break lines; }
                sleep(Duration::from_millis(20)).await;
            };
            assert_eq!(lines.lines().skip(1).collect::<Vec<_>>(), ["down 17", "up 17", "down 66"], "released first, then nothing until it closed");
        }).await;
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn an_engine_that_takes_no_release_is_ended() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("engine.cmd");
        std::fs::write(&path, "@exit 3\r\n").unwrap();
        let (out, mut frames) = mpsc::channel(4);
        let mut process = Some(Engine::launch(&path, STREAM, "full", OPTIONS, out).await.unwrap());
        assert!(frames.recv().await.unwrap().1.is_err(), "it exited");
        let mut desktop = secure_desktop::Watch::new(secure_desktop::tests::Fake::new());
        let state = Shared::default();
        assert!(release_held(&mut process, &mut desktop, &state).await.is_ok() && process.is_some(), "nothing held, nothing to write");
        desktop.sent("down 17");
        assert_eq!(release_held(&mut process, &mut desktop, &state).await, Err(Message::text(format!("ended {STREAM}"))));
        assert!(process.is_none() && state.lock().unwrap().engine_problem.is_some());
        assert_eq!(desktop.releases(), ["up 17"], "not forgotten, since it was never written");
    }

    #[test]
    fn an_elevated_release_build_ignores_the_engine_override() {
        let set = || Some(std::ffi::OsString::from("C:/x/engine.exe"));
        assert_eq!(engine_override(set(), true, true), None);
        assert!(engine_override(set(), true, false).is_some() && engine_override(set(), false, true).is_some());
        assert!(!crate::elevation::admin_input());
    }

    #[test]
    fn people_are_known_to_the_redactor_as_soon_as_they_connect() {
        let state = Shared::default();
        set(&state, |s| {
            s.viewer = Some("Quentin Vexley".into());
            s.participants = vec![Participant { id: "a".repeat(32), name: "Ottoline Marr".into(), seat: "view", access: "view" }];
        });
        assert_eq!(crate::redact::redact("Quentin Vexley and Ottoline Marr"), "<person> and <person>");
    }

    #[test]
    fn engine_endings_read_plainly() {
        assert_eq!(engine_reason(Some(2), "No encoder"), "Streaming couldn't start. No encoder");
        assert!(engine_reason(Some(-1073741819), "0xdeadbeef").starts_with("The streaming engine stopped unexpectedly."), "a crash shows no internals");
        assert_eq!(last_line(b"one\r\ntwo\x07\r\n\r\n"), "two");
        assert_eq!(last_line(b""), "");
    }

    #[test]
    fn a_certificate_outside_its_dates_is_told_apart() {
        let refused = |why| tungstenite::Error::Io(std::io::Error::other(rustls::Error::InvalidCertificate(why)));
        assert!(outside_dates(&refused(rustls::CertificateError::Expired)) && outside_dates(&refused(rustls::CertificateError::NotValidYet)));
        assert!(!outside_dates(&refused(rustls::CertificateError::UnknownIssuer)));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_secure_screen_pauses_input_and_says_so() {
        use secure_desktop::{Look, Reason, tests::Fake};
        let desktop = Fake::new();
        let state = Shared::default();
        // This engine keeps every line it is given.
        with_engine("@findstr \"^\" > \"%~dp0lines.txt\"\r\n", desktop.clone(), state.clone(), async |mut server, dir| {
            let input = |line: &str| Message::text(json!({ "op": "input", "id": STREAM, "line": line }).to_string());
            server.send(input("down 17")).await.unwrap();
            while !state.lock().unwrap().streaming { sleep(Duration::from_millis(10)).await; }
            sleep(Duration::from_millis(100)).await;
            desktop.show(Look::Secure(Reason::Uac));
            assert_eq!(next_text(&mut server).await, r#"{"op":"secure-desktop","reason":"uac"}"#);
            assert_eq!(state.lock().unwrap().secure_desktop, Some("uac"));
            let Message::Text(report) = health(true, &state) else { panic!() };
            let report: Value = serde_json::from_str(&report).unwrap();
            assert_eq!((report["secureDesktop"].as_str(), report["adminInput"].as_bool()), (Some("uac"), Some(false)));
            server.send(input("down 65")).await.unwrap();
            sleep(Duration::from_millis(100)).await;
            desktop.show(Look::Default);
            assert_eq!(next_text(&mut server).await, r#"{"op":"secure-desktop","reason":null}"#);
            server.send(input("down 66")).await.unwrap();
            // A stream that ends behind the screen takes the report back.
            desktop.show(Look::Secure(Reason::Locked));
            assert_eq!(next_text(&mut server).await, r#"{"op":"secure-desktop","reason":"locked"}"#);
            server.send(Message::text(json!({ "op": "stop", "id": STREAM }).to_string())).await.unwrap();
            assert_eq!(next_text(&mut server).await, r#"{"op":"secure-desktop","reason":null}"#);
            assert_eq!(state.lock().unwrap().secure_desktop, None);
            let lines = loop {
                let lines = std::fs::read_to_string(dir.join("lines.txt")).unwrap_or_default();
                if lines.contains("up 66") { break lines; }
                sleep(Duration::from_millis(20)).await;
            };
            assert_eq!(lines.lines().skip(1).collect::<Vec<_>>(), ["down 17", "up 17", "up 17", "down 66", "up 66"], "nothing typed behind the prompt");
        }).await;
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
                    session(&origin, &credential, &Shared::default(), &mut held, None, secure_desktop::tests::Fake::new()).await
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
                session(&origin, &credential, &Shared::default(), &mut held, None, secure_desktop::tests::Fake::new()).await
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
            state.lock().unwrap().policy = Policy { allow: Permissions::ALL, share_health: true, ask_first: false, accept: true };
            let shared = state.clone();
            let task = tokio::spawn(async move {
                let credential = DeviceCredential {
                    device_id: "a".repeat(32),
                    credential: "b".repeat(43),
                };
                let (_hold, mut held) = watch::channel(false);
                session(&origin, &credential, &shared, &mut held, None, secure_desktop::tests::Fake::new()).await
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
                session(&origin, &credential, &shared, &mut held, None, secure_desktop::tests::Fake::new()).await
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
        let bridge = Bridge::start(&origin, Policy { accept: true, ..Policy::default() }, true, Queue::load(None)).unwrap();
        assert!(bridge.held());
        assert!(!bridge.state.lock().unwrap().auto_pending, "a held start allows no connections");
        let code = crate::pairing_code::parse(&crate::pairing_code::tests::encode(&origin, [1; 16], None)).unwrap();
        assert!(bridge.pair_with_code("Test", "desktop", &code).await.is_err());
        assert!(bridge.enable(true).is_err());
        assert!(timeout(Duration::from_millis(1500), listener.accept()).await.is_err(), "no connection while held");
        bridge.hold(false);
        assert!(!bridge.held() && bridge.state.lock().unwrap().auto_pending, "released, connections come back with the link");
        bridge.hold(true);
        assert!(!bridge.state.lock().unwrap().auto_pending);
        bridge.enable(false).unwrap();
        bridge.hold(false);
        assert!(!bridge.state.lock().unwrap().auto_pending, "turned off, they stay off");
    }
}
