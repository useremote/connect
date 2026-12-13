//! One outbound host connection. The device credential stays outside the webview.
use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{mpsc, oneshot},
    time::timeout,
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

pub struct Bridge {
    commands: mpsc::Sender<oneshot::Sender<String>>,
    paired: Arc<AtomicBool>,
    streaming: Arc<AtomicBool>,
    task: tauri::async_runtime::JoinHandle<()>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn device_secret(dir: &Path) -> Result<String, String> {
    let path = dir.join("host.key");
    if let Ok(secret) = fs::read_to_string(&path) {
        if secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(secret);
        }
        return Err("Invalid device credential.".into());
    }
    let secret = format!("{:064x}", Sha256::digest(rand::random::<[u8; 32]>()));
    fs::create_dir_all(dir).map_err(|_| "Cannot create the host configuration folder.")?;
    use std::io::Write;
    let mut file =
        fs::File::create_new(path).map_err(|_| "Cannot create the device credential.")?;
    file.write_all(secret.as_bytes())
        .map_err(|_| "Cannot save the device credential.")?;
    Ok(secret)
}

/// The dashboard's host endpoint for a dashboard origin. Plain HTTP only on this computer.
pub fn host_endpoint(origin: &str) -> Result<reqwest::Url, String> {
    let mut url = reqwest::Url::parse(origin.trim()).map_err(|_| "Enter the dashboard address, such as https://remote.example.com.")?;
    let scheme = match (url.scheme(), url.host_str()) {
        ("https", Some(_)) => "wss",
        ("http", Some("localhost" | "127.0.0.1")) => "ws",
        _ => return Err("Use an https address. Plain http works only for localhost.".into()),
    };
    if url.path() != "/"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Enter only the dashboard address, without a path.".into());
    }
    url.set_scheme(scheme)
        .map_err(|_| "Invalid dashboard address.")?;
    url.set_path("/api/host");
    Ok(url)
}

/// The dashboard generates base64url keys. REMOTE_HOST_KEY may also be hex.
pub fn valid_key(key: &str) -> bool {
    (32..=256).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// REMOTE_ENGINE for development builds, otherwise remote-engine.exe beside this app.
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
        Err(format!("Remote Engine is missing. Put remote-engine.exe in {}.", engine.parent().map_or("the app folder".into(), |p| p.display().to_string())))
    }
}

impl Bridge {
    pub fn running(&self) -> bool {
        !self.commands.is_closed()
    }
    pub fn streaming(&self) -> bool {
        self.running() && self.streaming.load(Ordering::Acquire)
    }
    pub fn paired(&self) -> bool {
        self.running() && self.paired.load(Ordering::Acquire)
    }
    pub fn request_code(&self) -> Result<oneshot::Receiver<String>, String> {
        let (tx, rx) = oneshot::channel();
        self.commands
            .try_send(tx)
            .map_err(|_| "Start the host first.")?;
        Ok(rx)
    }

    pub async fn start(dir: &Path, origin: &str, key: &str) -> Result<Self, String> {
        let engine = engine_path()?;
        let url = host_endpoint(origin)?;
        if !valid_key(key) {
            return Err("The host key is invalid. Copy it again from Add device in the dashboard.".into());
        }
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| "Invalid dashboard address.")?;
        request.headers_mut().insert(
            "Authorization",
            format!("Bearer {key}")
                .parse()
                .map_err(|_| "Invalid host key.")?,
        );
        request
            .headers_mut()
            .insert("X-Remote-Device", device_secret(dir)?.parse().unwrap());
        let (mut socket, _) = timeout(Duration::from_secs(10), connect_async(request))
            .await
            .map_err(|_| "The dashboard timed out.")?
            .map_err(|e| match e {
                tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == 403 => {
                    "The dashboard refused the host key. Copy it again from Add device.".to_string()
                }
                _ => "Cannot reach the dashboard. Check the address and that the dashboard is running.".to_string(),
            })?;
        let paired = Arc::new(AtomicBool::new(false));
        let active = paired.clone();
        let streaming = Arc::new(AtomicBool::new(false));
        let notify = streaming.clone();
        let (commands, mut requests) = mpsc::channel::<oneshot::Sender<String>>(1);
        let task = tauri::async_runtime::spawn(async move {
            let mut pending = None;
            let mut process: Option<Engine> = None;
            let (out, mut frames) = mpsc::channel::<(String, Option<Vec<u8>>)>(4);
            loop {
                let reply = tokio::select! {
                    Some(sender) = requests.recv() => {
                        if active.load(Ordering::Acquire) || pending.is_some() { continue; }
                        let code = format!("{:06}", rand::rng().random_range(0..1_000_000));
                        let digest = format!("{:x}", Sha256::digest(code.as_bytes()));
                        pending = Some((sender, format!("{}-{}", &code[..3], &code[3..])));
                        Message::text(format!("pair {digest}"))
                    }
                    Some((id, frame)) = frames.recv() => {
                        if process.as_ref().is_none_or(|p| p.id != id) { continue; }
                        if let Some(bytes) = frame { Message::binary(bytes) }
                        else { process = None; notify.store(false, Ordering::Release); Message::text(format!("ended {id}")) }
                    }
                    msg = socket.next() => {
                        let Some(Ok(msg)) = msg else { break; };
                        if msg.is_ping() { if socket.flush().await.is_err() { break; } continue; }
                        let Message::Text(raw) = msg else { break; };
                        let Ok(data) = serde_json::from_str::<Value>(&raw) else { break; };
                        let id = data["id"].as_str().unwrap_or_default();
                        match data["op"].as_str() {
                            Some("code") => if let Some((sender, code)) = pending.take() { let _ = sender.send(code); },
                            Some("ready") => { active.store(false, Ordering::Release); notify.store(false, Ordering::Release); process = None; }
                            Some("paired") => active.store(true, Ordering::Release),
                            Some("start") if active.load(Ordering::Acquire) => {
                                if process.is_some() {
                                    if socket.send(Message::text(format!("ended {id}"))).await.is_err() { break; }
                                    continue;
                                }
                                let access = data["access"].as_str().unwrap_or_default();
                                let options = data["options"].as_str().unwrap_or_default();
                                process = Engine::launch(&engine, id, access, options, out.clone()).await;
                                notify.store(process.is_some() && data["notify"] != false, Ordering::Release);
                                if process.is_none() && socket.send(Message::text(format!("ended {id}"))).await.is_err() { break; }
                            }
                            Some("stop") => {
                                if process.as_ref().is_some_and(|p| p.id == id) {
                                    process = None;
                                    notify.store(false, Ordering::Release);
                                }
                            }
                            Some("input") => if let Some(p) = process.as_mut().filter(|p| p.id == id) {
                                let Some(line) = data["line"].as_str() else { break; };
                                if line.len() > 64 || line.contains(['\n','\r']) || p.input.write_all(format!("{line}\n").as_bytes()).await.is_err() { break; }
                            }
                            _ => break,
                        }
                        continue;
                    }
                };
                if !matches!(
                    timeout(Duration::from_secs(5), socket.send(reply)).await,
                    Ok(Ok(()))
                ) {
                    break;
                }
            }
        });
        Ok(Self {
            commands,
            paired,
            streaming,
            task,
        })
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
            .env_remove("REMOTE_HOST_KEY")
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
