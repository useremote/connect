//! The host's link to its dashboard.
//!
//! Pair opens /api/enroll and shows the one-time code the dashboard issues. When the owner enters
//! it, the dashboard sends this computer its own credential over that same connection, and
//! Windows Credential Manager keeps it (see credstore.rs). The host then connects to /api/host
//! with it and reconnects by itself after any drop. Removing the device in the dashboard revokes
//! the credential, and the host forgets it. No shared key exists, and nothing secret reaches the
//! webview.
use crate::credstore::{self, DeviceCredential};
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
    sync::{Notify, mpsc},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{self, Message, client::IntoClientRequest},
};

// Close codes from apps/dashboard/server/devices.ts.
const REPLACED: u16 = 4000;
const REMOVED: u16 = 4401;
const CODE_EXPIRED: u16 = 4408;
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
    pub code: Option<String>,
    pub code_expires_in: Option<u64>,
    pub problem: Option<String>,
    #[serde(skip)]
    code_until: Option<Instant>,
}

impl LinkState {
    /// The state shown while Remote is stopped.
    pub fn idle(paired: bool) -> Self {
        Self { paired, ..Default::default() }
    }
}

type Shared = Arc<Mutex<LinkState>>;

fn set(state: &Shared, change: impl FnOnce(&mut LinkState)) {
    change(&mut state.lock().unwrap());
}

pub struct Bridge {
    origin: String,
    state: Shared,
    wake: Arc<Notify>,
    supervisor: tauri::async_runtime::JoinHandle<()>,
    enrollment: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.supervisor.abort();
        if let Some(task) = self.enrollment.lock().unwrap().take() {
            task.abort();
        }
    }
}

impl Bridge {
    pub fn start(origin: &str) -> Result<Self, String> {
        endpoint(origin, "/api/host")?;
        let engine = engine_path()?;
        let state: Shared = Arc::new(Mutex::new(LinkState { paired: credstore::load(origin).is_some(), ..Default::default() }));
        let wake = Arc::new(Notify::new());
        let supervisor = tauri::async_runtime::spawn(supervise(origin.to_owned(), engine, state.clone(), wake.clone()));
        Ok(Self { origin: origin.to_owned(), state, wake, supervisor, enrollment: Mutex::new(None) })
    }

    pub fn state(&self) -> LinkState {
        let mut s = self.state.lock().unwrap();
        if s.code_until.is_some_and(|until| until <= Instant::now()) {
            s.code = None;
            s.code_until = None;
        }
        let mut view = s.clone();
        view.code_expires_in = s.code_until.map(|u| u.saturating_duration_since(Instant::now()).as_secs());
        view
    }

    /// Asks the dashboard for a new one-time code. A previous code stops working.
    pub async fn pair(&self, name: &str, kind: &str) -> Result<String, String> {
        if credstore::load(&self.origin).is_some() {
            return Err("This computer is already paired. Remove it in the dashboard to pair again.".into());
        }
        if let Some(task) = self.enrollment.lock().unwrap().take() {
            task.abort();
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
        let reply = loop {
            match timeout(Duration::from_secs(10), socket.next()).await {
                Ok(Some(Ok(Message::Text(text)))) => break serde_json::from_str::<Value>(&text).unwrap_or_default(),
                Ok(Some(Ok(Message::Ping(_)))) => continue,
                Ok(Some(Ok(Message::Close(_)))) => return Err("Too many pairing codes were requested. Try again in a few minutes.".into()),
                _ => return Err("The dashboard did not send a code.".into()),
            }
        };
        let (Some(code), Some(seconds)) = (reply["code"].as_str(), reply["expiresIn"].as_u64()) else {
            return Err("The dashboard did not send a code.".into());
        };
        let code = code.to_owned();
        set(&self.state, |s| { s.code = Some(code.clone()); s.code_until = Some(Instant::now() + Duration::from_secs(seconds)); });
        let (origin, state, wake) = (self.origin.clone(), self.state.clone(), self.wake.clone());
        let task = tauri::async_runtime::spawn(async move {
            let outcome = await_enrollment(&mut socket, &origin).await;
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
        *self.enrollment.lock().unwrap() = Some(task);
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
    Revoked,
    Replaced,
    Dropped(&'static str),
}

/// Keeps the host connected while Remote runs: reconnects with backoff, forgets a revoked credential.
async fn supervise(origin: String, engine: PathBuf, state: Shared, wake: Arc<Notify>) {
    let mut backoff = 1u64;
    loop {
        let Some(credential) = credstore::load(&origin) else {
            set(&state, |s| { s.paired = false; s.connected = false; s.streaming = false; });
            wake.notified().await;
            continue;
        };
        set(&state, |s| s.paired = true);
        let started = Instant::now();
        let ended = session(&origin, &credential, &engine, &state).await;
        set(&state, |s| { s.connected = false; s.streaming = false; });
        match ended {
            Ended::Revoked => {
                credstore::delete(&origin);
                set(&state, |s| {
                    s.paired = false;
                    s.problem = Some("This computer was removed from the dashboard. Select Pair to add it again.".into());
                });
            }
            Ended::Replaced => {
                set(&state, |s| s.problem = Some("Another Remote app connected as this computer. Stop and start Remote to take over.".into()));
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

async fn session(origin: &str, credential: &DeviceCredential, engine: &Path, state: &Shared) -> Ended {
    let Ok(url) = endpoint(origin, "/api/host") else { return Ended::Dropped("Invalid dashboard address.") };
    let Ok(mut request) = url.as_str().into_client_request() else { return Ended::Dropped("Invalid dashboard address.") };
    let (Ok(auth), Ok(id)) = (format!("Bearer {}", credential.credential).parse(), credential.device_id.parse()) else {
        return Ended::Revoked;
    };
    request.headers_mut().insert("Authorization", auth);
    request.headers_mut().insert("X-Remote-Device", id);
    let mut socket = match timeout(Duration::from_secs(10), connect_async(request)).await {
        Ok(Ok((socket, _))) => socket,
        // Only the dashboard's explicit answer means the device was removed. Any other refusal (a proxy, a
        // dashboard started with the wrong account file) is retried and the credential is kept.
        Ok(Err(tungstenite::Error::Http(r)))
            if r.status() == 401 && r.headers().get("x-remote-credential").is_some_and(|v| v == "revoked") => return Ended::Revoked,
        Ok(Err(tungstenite::Error::Http(_))) => return Ended::Dropped("The dashboard refused the connection. Retrying…"),
        _ => return Ended::Dropped("Cannot reach the dashboard. Reconnecting…"),
    };
    set(state, |s| { s.connected = true; s.problem = None; });
    let mut process: Option<Engine> = None;
    let (out, mut frames) = mpsc::channel::<(String, Option<Vec<u8>>)>(4);
    loop {
        let reply = tokio::select! {
            Some((id, frame)) = frames.recv() => {
                if process.as_ref().is_none_or(|p| p.id != id) { continue; }
                if let Some(bytes) = frame { Message::binary(bytes) }
                else { process = None; set(state, |s| s.streaming = false); Message::text(format!("ended {id}")) }
            }
            msg = timeout(SILENCE, socket.next()) => {
                let msg = match msg {
                    Ok(Some(Ok(msg))) => msg,
                    _ => return Ended::Dropped("Lost the connection to the dashboard. Reconnecting…"),
                };
                match msg {
                    Message::Ping(_) => { if socket.flush().await.is_err() { return Ended::Dropped("Lost the connection to the dashboard. Reconnecting…"); } continue; }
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
                        match data["op"].as_str() {
                            Some("start") => {
                                if process.is_some() {
                                    Message::text(format!("ended {id}"))
                                } else {
                                    let access = data["access"].as_str().unwrap_or_default();
                                    let options = data["options"].as_str().unwrap_or_default();
                                    process = Engine::launch(engine, id, access, options, out.clone()).await;
                                    // Always shown here, whatever the dashboard asks: the person at this computer must know.
                                    set(state, |s| s.streaming = process.is_some());
                                    if process.is_some() { continue; }
                                    Message::text(format!("ended {id}"))
                                }
                            }
                            Some("stop") => {
                                if process.as_ref().is_some_and(|p| p.id == id) {
                                    process = None;
                                    set(state, |s| s.streaming = false);
                                }
                                continue;
                            }
                            Some("input") => {
                                if let Some(p) = process.as_mut().filter(|p| p.id == id) {
                                    let Some(line) = data["line"].as_str() else { continue; };
                                    if line.len() > 64 || line.contains(['\n', '\r']) || p.input.write_all(format!("{line}\n").as_bytes()).await.is_err() {
                                        process = None;
                                        set(state, |s| s.streaming = false);
                                        Message::text(format!("ended {id}"))
                                    } else { continue; }
                                } else { continue; }
                            }
                            _ => continue,
                        }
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
        out: mpsc::Sender<(String, Option<Vec<u8>>)>,
    ) -> Option<Self> {
        if !matches!(access, "full" | "user" | "view")
            || id.len() != 32
            || !id.is_ascii()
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
        let stream = id.to_owned();
        tokio::spawn(async move {
            while let Ok(n) = stdout.read_u32().await {
                if !(2..=16_777_217).contains(&n) {
                    break;
                }
                let mut packet = prefix.clone();
                packet.resize(16 + n as usize, 0);
                if stdout.read_exact(&mut packet[16..]).await.is_err()
                    || out.send((stream.clone(), Some(packet))).await.is_err()
                {
                    break;
                }
            }
            let _ = out.send((stream, None)).await;
        });
        Some(Self {
            id: id.to_owned(),
            input,
            child: Some(child),
        })
    }
}
