//! Clipboard text and files between this computer and the person streaming it.
//!
//! Nothing here happens unless three things allow it at once: the dashboard's permission for the stream
//! (clipboard or files), this computer's setting (transfer.json, all on
//! by default and never set by the dashboard), and no emergency lock. Every message is checked again here.
//!
//! - Text only. Text the viewer sends replaces the clipboard and is kept out of clipboard history and cloud sync.
//!   The clipboard is read only when the viewer asks, and never when an app marked its content private.
//! - Files the viewer sends land in Downloads\Remote under a checked name, never over an existing file, marked as
//!   downloaded from the internet. Nothing here opens, runs or unpacks them. No message names a path.
//! - Files go to the viewer only when the person here picks one in the Windows file dialog, and the viewer accepts.
//!
//! Wire format and limits: packages/shared/transfer.ts (a test checks the limits match).
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::mpsc;

pub const PROTOCOL: u32 = 1;
pub const CLIP_MAX_BYTES: usize = 64 * 1024;
pub const FILE_MAX_BYTES: u64 = 256 * 1024 * 1024;
pub const CHUNK_BYTES: usize = 32 * 1024;
pub const WINDOW_BYTES: u64 = 1024 * 1024;
pub const NAME_MAX: usize = 120;
const FRAME_UP: u8 = 0x10;
const FRAME_DOWN: u8 = 0x11;
/// Received bytes between acknowledgements.
const ACK_EVERY: u64 = 256 * 1024;
const RECENT: usize = 20;

/// The local opt-in. Saved as transfer.json beside device.json. Only a missing file enables all directions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Policy {
    /// The viewer may replace this computer's clipboard text.
    pub clipboard_in: bool,
    /// The viewer may ask for this computer's clipboard text.
    pub clipboard_out: bool,
    /// The dashboard's file manager may add and rename items in the user's folders (files.rs).
    pub files_in: bool,
    /// The dashboard's file manager may browse the user's folders and download from them (files.rs).
    pub files_out: bool,
}

/// The stream's dashboard permissions for transfers. Missing means not allowed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    pub clipboard: bool,
    pub files: bool,
}

impl Allowed {
    /// Reads `permissions` from a start or permissions message, fail closed: only `true` counts.
    pub fn from_json(permissions: &Value) -> Self {
        Self { clipboard: permissions["clipboard"] == true, files: permissions["files"] == true }
    }
}

/// What the window shows.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub policy: Policy,
    /// Where received files go.
    pub inbox: String,
    /// What the current stream may do now, all off without one.
    pub effective: Policy,
    pub active: Option<JobView>,
    /// Newest first: seconds since 1970 and what happened. No clipboard contents.
    pub recent: Vec<(u64, String)>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub name: String,
    pub size: u64,
    pub bytes: u64,
    /// True for a file arriving here.
    pub incoming: bool,
    pub waiting: bool,
}

struct Shared {
    file: Option<PathBuf>,
    policy: Policy,
    effective: Policy,
    active: Option<JobView>,
    recent: VecDeque<(u64, String)>,
    control: Option<mpsc::UnboundedSender<Local>>,
}

static SHARED: Mutex<Shared> =
    Mutex::new(Shared { file: None, policy: Policy { clipboard_in: false, clipboard_out: false, files_in: false, files_out: false }, effective: Policy { clipboard_in: false, clipboard_out: false, files_in: false, files_out: false }, active: None, recent: VecDeque::new(), control: None });

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Loads the local switches from `dir`/transfer.json. Call once at startup.
pub fn init(dir: Option<&Path>) {
    let file = dir.map(|d| d.join("transfer.json"));
    let policy = match file.as_ref().map(fs::read) {
        Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound =>
            Policy { clipboard_in: true, clipboard_out: true, files_in: true, files_out: true },
        Some(Ok(bytes)) => serde_json::from_slice(&bytes).unwrap_or_default(),
        _ => Policy::default(),
    };
    let mut s = shared();
    s.file = file;
    s.policy = policy;
}

pub fn policy() -> Policy {
    shared().policy
}

/// Saves the local switches. Turning one off stops what it covered at once, including a running transfer.
pub fn set_policy(policy: Policy) -> Result<Status, String> {
    let control = {
        let mut s = shared();
        let file = s.file.clone().ok_or("Cannot locate host settings.")?;
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("Couldn't save the setting: {e}"))?;
        }
        fs::write(&file, serde_json::to_string_pretty(&policy).map_err(|e| e.to_string())?).map_err(|e| format!("Couldn't save the setting: {e}"))?;
        s.policy = policy;
        s.control.clone()
    };
    if let Some(tx) = control {
        let _ = tx.send(Local::Refresh);
    }
    Ok(status())
}

pub fn status() -> Status {
    let s = shared();
    Status {
        policy: s.policy,
        inbox: inbox().display().to_string(),
        effective: s.effective,
        active: s.active.clone(),
        recent: s.recent.iter().rev().cloned().collect(),
    }
}

pub(crate) fn record(text: String) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let mut s = shared();
    if s.recent.len() >= RECENT {
        s.recent.pop_front();
    }
    s.recent.push_back((now, text));
}

/// Cancels the running transfer, from the window.
pub fn cancel() -> Result<(), String> {
    let tx = shared().control.clone().ok_or("No transfer is running.")?;
    tx.send(Local::Cancel).map_err(|_| "No transfer is running.".to_string())
}

/// Asks the person here to pick a file, then offers it to the viewer. `owner` is the window handle for the dialog.
pub async fn pick_and_send(owner: isize) -> Result<(), String> {
    if !shared().effective.files_out {
        return Err("Sending files isn't allowed in this session.".into());
    }
    let picked = tokio::task::spawn_blocking(move || pick_file(owner)).await.map_err(|_| "The file dialog failed.")?;
    let Some(path) = picked else { return Ok(()) };
    let tx = shared().control.clone().ok_or("The session ended.")?;
    tx.send(Local::Send(path)).map_err(|_| "The session ended.".to_string())
}

/// Where received files go: Downloads\Remote.
pub fn inbox() -> PathBuf {
    downloads().join("Remote")
}

/// Outgoing frames for the dashboard socket.
pub enum Out {
    Text(String),
    Binary(Vec<u8>),
}

pub enum Local {
    Refresh,
    Cancel,
    Send(PathBuf),
}

/// Reads and writes the clipboard. Tests use an in-memory one.
pub trait Clipboard: Send + Sync {
    /// The text, None when there is none, or Err(private) when an app marked it private.
    fn read(&self) -> Result<Option<String>, ClipError>;
    fn write(&self, text: &str) -> Result<(), ClipError>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum ClipError {
    Private,
    Failed,
}

enum Job {
    Receiving { _locks: Vec<File>, xid: String, name: String, size: u64, got: u64, acked: u64, part: PathBuf, file: Option<File>, finishing: bool },
    Sending { xid: String, name: String, size: u64, sent: u64, acked: u64, file: File, accepted: bool, done: bool },
}

impl Job {
    fn xid(&self) -> &str {
        match self {
            Job::Receiving { xid, .. } | Job::Sending { xid, .. } => xid,
        }
    }
    fn view(&self) -> JobView {
        match self {
            Job::Receiving { name, size, got, .. } => JobView { name: name.clone(), size: *size, bytes: *got, incoming: true, waiting: false },
            Job::Sending { name, size, acked, accepted, .. } => JobView { name: name.clone(), size: *size, bytes: *acked, incoming: false, waiting: !accepted },
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // A transfer that never completed leaves nothing behind.
        if let Job::Receiving { part, file, .. } = self {
            crate::files::discard(file, part);
        }
    }
}

struct Stream {
    id: String,
    prefix: Vec<u8>,
    admin: bool,
    allowed: Allowed,
}

/// The transfer side of one dashboard connection. The bridge feeds it messages and sends what `next` returns.
pub struct Transfers {
    stream: Option<Stream>,
    job: Option<Job>,
    out_tx: mpsc::Sender<Out>,
    out_rx: mpsc::Receiver<Out>,
    local: mpsc::UnboundedReceiver<Local>,
    locked: fn() -> bool,
    clipboard: Arc<dyn Clipboard>,
    inbox: PathBuf,
    shown: Option<Policy>,
}

impl Transfers {
    /// `locked` reports the emergency lock; while it is on nothing transfers.
    pub fn new(locked: fn() -> bool) -> Self {
        Self::with(locked, Arc::new(SystemClipboard), inbox())
    }

    fn with(locked: fn() -> bool, clipboard: Arc<dyn Clipboard>, inbox: PathBuf) -> Self {
        let (out_tx, out_rx) = mpsc::channel(16);
        let (tx, local) = mpsc::unbounded_channel();
        shared().control = Some(tx);
        Self { stream: None, job: None, out_tx, out_rx, local, locked, clipboard, inbox, shown: None }
    }

    /// What may happen now: the stream's permissions, the local switches and the lock, all at once.
    fn effective(&self) -> Policy {
        let Some(stream) = &self.stream else { return Policy::default() };
        if (self.locked)() {
            return Policy::default();
        }
        let local = policy();
        Policy {
            clipboard_in: local.clipboard_in && stream.allowed.clipboard,
            clipboard_out: local.clipboard_out && stream.allowed.clipboard,
            files_in: local.files_in && stream.allowed.files,
            files_out: local.files_out && stream.allowed.files,
        }
    }

    fn emit(&self, msg: Value) {
        let Some(stream) = &self.stream else { return };
        let text = json!({ "op": "transfer", "id": stream.id, "msg": msg }).to_string();
        // A full queue means the dashboard is not reading: the message is dropped and the transfer will time out.
        let _ = self.out_tx.try_send(Out::Text(text));
    }

    /// Tells the dashboard what may happen now, when that changed, and stops what no longer may.
    fn refresh(&mut self) {
        let now = self.effective();
        {
            let mut s = shared();
            s.effective = now;
            s.active = self.job.as_ref().map(Job::view);
        }
        if self.stream.is_some() && self.shown != Some(now) {
            self.shown = Some(now);
            self.emit(json!({ "t": "hello", "v": PROTOCOL, "clipboardIn": now.clipboard_in, "clipboardOut": now.clipboard_out, "filesIn": now.files_in, "filesOut": now.files_out }));
        }
        let stop = match &self.job {
            Some(Job::Receiving { .. }) => !now.files_in,
            Some(Job::Sending { .. }) => !now.files_out,
            None => false,
        };
        if stop {
            self.cancel("denied");
        }
    }

    fn cancel(&mut self, reason: &str) {
        if let Some(job) = self.job.take() {
            self.emit(json!({ "t": "cancel", "xid": job.xid(), "reason": reason }));
            record(format!("{} {} was cancelled", if matches!(job, Job::Receiving { .. }) { "Receiving" } else { "Sending" }, job.view().name));
        }
        shared().active = None;
    }

    /// A stream started. `permissions` is the start message's object.
    pub fn begin(&mut self, id: &str, permissions: &Value) {
        self.end();
        let Some(prefix) = session_prefix(id) else { return };
        self.stream = Some(Stream { id: id.to_owned(), prefix, admin: permissions["admin"] == true, allowed: Allowed::from_json(permissions) });
        self.shown = None;
        self.refresh();
    }

    /// The dashboard changed the stream's permissions.
    pub fn permissions(&mut self, id: &str, permissions: &Value) {
        let Some(stream) = self.stream.as_mut().filter(|s| s.id == id) else { return };
        if stream.admin != (permissions["admin"] == true) {
            stream.admin = permissions["admin"] == true;
            self.job = None;
        }
        stream.allowed = Allowed::from_json(permissions);
        self.refresh();
    }

    /// The stream ended: any transfer stops and a partial file is removed.
    pub fn end(&mut self) {
        self.job = None;
        self.stream = None;
        self.shown = None;
        let mut s = shared();
        s.effective = Policy::default();
        s.active = None;
    }

    /// Ends the transfer side when the bridge's stream is no longer `current`.
    pub fn sync(&mut self, current: Option<&str>) {
        if self.stream.as_ref().is_some_and(|s| Some(s.id.as_str()) != current) {
            self.end();
        }
    }

    /// The next frame to send. Cancel safe: use it as a `select!` branch.
    pub async fn next(&mut self) -> Out {
        loop {
            if self.lock_changed() {
                self.refresh();
            }
            if let Some(frame) = self.next_chunk() {
                return frame;
            }
            tokio::select! {
                Some(out) = self.out_rx.recv() => return out,
                Some(local) = self.local.recv() => self.on_local(local),
                // The lock and the local switches can change with no message: look again now and then.
                _ = tokio::time::sleep(std::time::Duration::from_secs(1)), if self.stream.is_some() => self.refresh(),
            }
        }
    }

    fn lock_changed(&self) -> bool {
        self.stream.is_some() && self.shown.is_some_and(|shown| shown != self.effective())
    }

    fn on_local(&mut self, local: Local) {
        match local {
            Local::Refresh => self.refresh(),
            Local::Cancel => self.cancel("cancelled"),
            Local::Send(path) => {
                if self.stream.is_none() || !self.effective().files_out || self.job.is_some() {
                    return;
                }
                let Ok(file) = crate::files::as_account(self.stream.as_ref().is_some_and(|s| s.admin), || {
                    let _locks = crate::files::pin_dirs(path.parent().ok_or("invalid")?, false)?;
                    crate::files::read_regular(&path)
                }) else { return record("Could not open the file to send".into()) };
                let Ok(meta) = file.metadata() else { return };
                let name = safe_name(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                if !meta.is_file() || name.is_empty() {
                    return record("Only files can be sent".into());
                }
                if meta.len() > FILE_MAX_BYTES {
                    return record(format!("{name} is larger than 256 MB and was not sent"));
                }
                let xid = new_xid();
                self.emit(json!({ "t": "offer", "xid": xid, "name": name, "size": meta.len() }));
                self.job = Some(Job::Sending { xid, name, size: meta.len(), sent: 0, acked: 0, file, accepted: false, done: false });
                self.refresh();
            }
        }
    }

    /// The next file chunk, while the viewer has room for it.
    fn next_chunk(&mut self) -> Option<Out> {
        let prefix = self.stream.as_ref()?.prefix.clone();
        let mut finished = None;
        let mut failed = false;
        let frame = match self.job.as_mut()? {
            Job::Sending { xid, size, sent, acked, file, accepted: true, done, .. } if !*done => {
                if *sent >= *size {
                    *done = true;
                    finished = Some(xid.clone());
                    None
                } else {
                    let length = (*size - *sent).min(CHUNK_BYTES as u64);
                    if *sent + length - *acked > WINDOW_BYTES {
                        return None;
                    }
                    let mut frame = prefix;
                    frame.push(FRAME_DOWN);
                    frame.extend_from_slice(&xid_bytes(xid)?);
                    let start = frame.len();
                    frame.resize(start + length as usize, 0);
                    if file.read_exact(&mut frame[start..]).is_err() {
                        failed = true;
                        None
                    } else {
                        *sent += length;
                        Some(Out::Binary(frame))
                    }
                }
            }
            _ => None,
        };
        if failed {
            self.cancel("failed");
        }
        if let Some(xid) = finished {
            self.emit(json!({ "t": "done", "xid": xid }));
        }
        frame
    }

    /// A transfer message for stream `id`, the `msg` object of `{"op":"transfer"}`.
    pub fn on_text(&mut self, id: &str, msg: &Value) {
        if self.stream.as_ref().is_none_or(|s| s.id != id) {
            return;
        }
        let can = self.effective();
        let xid = msg["xid"].as_str().filter(|x| valid_xid(x)).map(str::to_owned);
        let mine = |job: &Option<Job>| xid.as_deref().is_some_and(|x| job.as_ref().is_some_and(|j| j.xid() == x));
        match msg["t"].as_str() {
            Some("clip-put") => {
                let Some(text) = msg["text"].as_str().filter(|t| t.len() <= CLIP_MAX_BYTES && !t.contains('\0')) else { return };
                if !can.clipboard_in {
                    return self.emit(json!({ "t": "error", "reason": refusal(self.stream.as_ref().is_some_and(|s| s.allowed.clipboard)) }));
                }
                let (clipboard, tx, id, text) = (self.clipboard.clone(), self.out_tx.clone(), id.to_owned(), text.to_owned());
                tokio::task::spawn_blocking(move || {
                    let reply = match clipboard.write(&text) {
                        Ok(()) => {
                            record("The viewer replaced the clipboard text".into());
                            json!({ "t": "clip-done" })
                        }
                        Err(_) => json!({ "t": "error", "reason": "failed" }),
                    };
                    let _ = tx.try_send(Out::Text(json!({ "op": "transfer", "id": id, "msg": reply }).to_string()));
                });
            }
            Some("clip-get") => {
                if !can.clipboard_out {
                    return self.emit(json!({ "t": "error", "reason": refusal(self.stream.as_ref().is_some_and(|s| s.allowed.clipboard)) }));
                }
                let (clipboard, tx, id) = (self.clipboard.clone(), self.out_tx.clone(), id.to_owned());
                tokio::task::spawn_blocking(move || {
                    let reply = match clipboard.read() {
                        Ok(text) => {
                            let text = text.unwrap_or_default();
                            if text.len() > CLIP_MAX_BYTES {
                                json!({ "t": "error", "reason": "too-large" })
                            } else {
                                record("The viewer copied the clipboard text".into());
                                json!({ "t": "clip", "text": text.replace('\0', "") })
                            }
                        }
                        Err(ClipError::Private) => {
                            record("The viewer asked for the clipboard, which held private content and was not shared".into());
                            json!({ "t": "error", "reason": "private" })
                        }
                        Err(ClipError::Failed) => json!({ "t": "error", "reason": "failed" }),
                    };
                    let _ = tx.try_send(Out::Text(json!({ "op": "transfer", "id": id, "msg": reply }).to_string()));
                });
            }
            Some("offer") => {
                let Some(xid) = xid else { return };
                let name = safe_name(msg["name"].as_str().unwrap_or_default());
                let Some(size) = msg["size"].as_u64() else { return };
                let refuse = |reason: &str| json!({ "t": "reject", "xid": xid, "reason": reason });
                if !can.files_in {
                    return self.emit(refuse(refusal(self.stream.as_ref().is_some_and(|s| s.allowed.files))));
                }
                if self.job.is_some() {
                    return self.emit(refuse("busy"));
                }
                if size > FILE_MAX_BYTES || name.is_empty() {
                    return self.emit(refuse("too-large"));
                }
                let part = self.inbox.join(format!(".{xid}.remote-part"));
                let opened = crate::files::as_account(self.stream.as_ref().is_some_and(|s| s.admin), || {
                    let locks = crate::files::pin_dirs(&self.inbox, true)?;
                    Ok((locks, crate::files::partial(&part)?))
                });
                let Ok((locks, file)) = opened else { return self.emit(refuse("failed")) };
                self.job = Some(Job::Receiving { _locks: locks, xid: xid.clone(), name, size, got: 0, acked: 0, part, file: Some(file), finishing: false });
                self.emit(json!({ "t": "accept", "xid": xid }));
                self.refresh();
            }
            Some("done") if mine(&self.job) => {
                let Some(Job::Receiving { got, size, finishing, .. }) = &mut self.job else { return };
                if *got != *size || *finishing {
                    return self.cancel("failed");
                }
                *finishing = true;
                let mut job = self.job.take();
                match job.as_mut().map(|j| crate::files::as_account(self.stream.as_ref().is_some_and(|s| s.admin), || self.save(j).map_err(|_| "failed"))) {
                    Some(Ok(saved)) => {
                        let xid = job.as_ref().map(|j| j.xid().to_owned()).unwrap_or_default();
                        record(format!("Received {saved} from the viewer"));
                        self.emit(json!({ "t": "complete", "xid": xid, "name": saved }));
                    }
                    _ => {
                        self.job = job;
                        self.cancel("failed");
                    }
                }
                self.refresh();
            }
            Some("accept") if mine(&self.job) => {
                if let Some(Job::Sending { accepted, .. }) = &mut self.job {
                    *accepted = true;
                }
                self.refresh();
            }
            Some("ack") if mine(&self.job) => {
                if let (Some(Job::Sending { acked, sent, .. }), Some(bytes)) = (&mut self.job, msg["bytes"].as_u64()) {
                    if bytes >= *acked && bytes <= *sent {
                        *acked = bytes;
                    }
                }
                self.refresh();
            }
            Some("complete") if mine(&self.job) => {
                if let Some(Job::Sending { done: true, acked, size, .. }) = &self.job {
                    if acked == size {
                        let name = self.job.take().map(|j| j.view().name).unwrap_or_default();
                        record(format!("Sent {name} to the viewer"));
                    }
                }
                self.refresh();
            }
            Some("reject") | Some("cancel") if mine(&self.job) => {
                let name = self.job.take().map(|j| j.view().name).unwrap_or_default();
                record(format!("{name} was not transferred"));
                self.refresh();
            }
            _ => {}
        }
    }

    /// A binary frame from the dashboard: `[session 16][FRAME_UP][xid 8][data]`.
    pub fn on_binary(&mut self, frame: &[u8]) {
        let Some(stream) = &self.stream else { return };
        if frame.len() < 26 || frame[..16] != stream.prefix[..] || frame[16] != FRAME_UP {
            return;
        }
        let (xid, data) = (xid_hex(&frame[17..25]), &frame[25..]);
        if data.is_empty() || data.len() > CHUNK_BYTES {
            return;
        }
        let Some(Job::Receiving { xid: mine, got, size, acked, file: Some(file), finishing: false, .. }) = &mut self.job else { return };
        if *mine != xid {
            return;
        }
        if *got + data.len() as u64 > *size || file.write_all(data).is_err() {
            return self.cancel("failed");
        }
        *got += data.len() as u64;
        if *got - *acked >= ACK_EVERY || *got == *size {
            *acked = *got;
            let reply = json!({ "t": "ack", "xid": xid, "bytes": *got });
            self.emit(reply);
        }
        shared().active = self.job.as_ref().map(Job::view);
    }

    /// Moves a complete file into the inbox under a name nothing else has, and marks it as from the internet.
    fn save(&self, job: &mut Job) -> Result<String, ()> {
        let Job::Receiving { _locks, name, part, file, .. } = job else { return Err(()) };
        if let Some(f) = file.as_ref() {
            f.sync_all().map_err(|_| ())?;
        }
        let name = neutralize(name);
        // Backstop: a name Windows would silently change can't be checked, so it is never saved.
        if name.is_empty() || name.ends_with(|c: char| c == '.' || blank(c)) {
            return Err(());
        }
        let (stem, ext) = match name.rfind('.') {
            Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
            _ => (name.as_str(), ""),
        };
        for n in 0..1000 {
            let candidate = if n == 0 { name.clone() } else { format!("{stem} ({n}){ext}") };
            let target = self.inbox.join(&candidate);
            #[cfg(windows)]
            {
                mark_downloaded(part);
                match crate::files::move_handle(_locks, file.as_ref().ok_or(())?, &target, false) {
                    Ok(()) => { drop(file.take()); return Ok(candidate); }
                    Err("exists") => continue,
                    Err(_) => return Err(()),
                }
            }
            #[cfg(not(windows))]
            {
            // A hard link is instant, so a large file never holds up the session loop (and emergency disconnect),
            // and like create_new it fails rather than replace a file already there.
            match fs::hard_link(part, &target) {
                Ok(()) => {
                    let _ = fs::remove_file(part);
                    mark_downloaded(&target);
                    return Ok(candidate);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                // Drives without hard links (FAT, some network shares) fall back to a copy.
                Err(_) => {}
            }
            // create_new never replaces an existing file, so nothing already there is overwritten.
            let Ok(mut out) = fs::OpenOptions::new().write(true).create_new(true).open(&target) else { continue };
            let copied = File::open(part).and_then(|mut source| std::io::copy(&mut source, &mut out)).and_then(|_| out.sync_all());
            drop(out);
            if copied.is_err() {
                let _ = fs::remove_file(&target);
                return Err(());
            }
            mark_downloaded(&target);
            return Ok(candidate);
            }
        }
        Err(())
    }
}

impl Drop for Transfers {
    fn drop(&mut self) {
        self.end();
        shared().control = None;
    }
}

fn refusal(permitted: bool) -> &'static str {
    if permitted { "disabled" } else { "denied" }
}

pub(crate) fn session_prefix(id: &str) -> Option<Vec<u8>> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..32).step_by(2).map(|i| u8::from_str_radix(&id[i..i + 2], 16).ok()).collect()
}

pub(crate) fn valid_xid(xid: &str) -> bool {
    xid.len() == 16 && xid.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn xid_bytes(xid: &str) -> Option<Vec<u8>> {
    (0..16).step_by(2).map(|i| u8::from_str_radix(&xid[i..i + 2], 16).ok()).collect()
}

pub(crate) fn xid_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn new_xid() -> String {
    // Unique per transfer, not secret: the dashboard checks it belongs to this stream. RandomState is seeded randomly.
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default());
    xid_hex(&hasher.finish().to_le_bytes())
}

/// The same rules as safeName in packages/shared/transfer.ts.
pub fn safe_name(raw: &str) -> String {
    let base = raw.rsplit(['\\', '/']).next().unwrap_or_default();
    let mut name: String = base
        .chars()
        .map(|c| if (c as u32) < 0x20 || ('\u{7f}'..='\u{9f}').contains(&c) || "<>:\"|?*".contains(c) || ('\u{202a}'..='\u{202e}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c) { '_' } else { c })
        .collect();
    // Windows drops trailing dots and spaces when it creates a file, so "a.lnk.\u{a0}" would become a.lnk with no
    // extension checked. Strip every kind of blank and dot from the end, here and again after shortening.
    name = tidy(&name);
    if name.is_empty() {
        return String::new();
    }
    let lower = name.to_ascii_lowercase();
    // Windows reads the device name before the first dot and ignores spaces after it: "CON .txt" is CON.
    let device = lower.split('.').next().unwrap_or_default().trim_end_matches(' ');
    let port = |prefix: &str| {
        device.strip_prefix(prefix).is_some_and(|rest| {
            let mut c = rest.chars();
            matches!((c.next(), c.next()), (Some(d), None) if d.is_ascii_digit() || matches!(d, '\u{b9}' | '\u{b2}' | '\u{b3}'))
        })
    };
    let reserved = matches!(device, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") || port("com") || port("lpt");
    if reserved {
        name.insert(0, '_');
    }
    // JavaScript counts UTF-16 units: so does this, to agree on long names.
    if name.encode_utf16().count() > NAME_MAX {
        let dot = name.rfind('.').filter(|&d| d > 0 && name[d..].encode_utf16().count() <= 16);
        let ext = dot.map(|d| name[d..].to_owned()).unwrap_or_default();
        let keep = NAME_MAX - ext.encode_utf16().count();
        let mut stem = String::new();
        for c in name.chars() {
            if stem.encode_utf16().count() + c.len_utf16() > keep {
                break;
            }
            stem.push(c);
        }
        name = tidy(&(stem + &ext));
    }
    name
}

/// Blanks as JavaScript's `\s` sees them (C1 controls are already replaced), so both ends agree.
fn blank(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// No leading blanks, no trailing blanks or dots, and "" when only dots remain.
fn tidy(name: &str) -> String {
    let name = name.trim_start_matches(blank).trim_end_matches(|c| c == '.' || blank(c));
    if name.chars().all(|c| c == '.') { String::new() } else { name.to_owned() }
}

/// Kinds Explorer acts on just by showing them (icons fetched from other computers, folder settings) get a
/// harmless extension added, so browsing Downloads\Remote does nothing.
pub(crate) fn neutralize(name: &str) -> String {
    const SHELL: [&str; 12] = ["lnk", "url", "scf", "library-ms", "searchconnector-ms", "website", "appref-ms", "settingcontent-ms", "theme", "themepack", "desktopthemepack", "pif"];
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or_default();
    if SHELL.contains(&ext) || lower == "desktop.ini" || lower == "autorun.inf" { format!("{name}.download") } else { name.to_owned() }
}

/// Windows' mark of the web: SmartScreen and Office treat the file as downloaded from the internet.
pub(crate) fn mark_downloaded(path: &Path) {
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = fs::write(PathBuf::from(stream), "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(not(windows))]
    let _ = path;
}

fn downloads() -> PathBuf {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath}};
        let mut raw = std::ptr::null_mut();
        if SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut raw) == 0 && !raw.is_null() {
            let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
            let path = String::from_utf16_lossy(std::slice::from_raw_parts(raw, len));
            CoTaskMemFree(raw as *const _);
            return PathBuf::from(path);
        }
        if !raw.is_null() {
            CoTaskMemFree(raw as *const _);
        }
    }
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Downloads")
}

/// The Windows open dialog, for one existing file. None when the person cancels.
fn pick_file(owner: isize) -> Option<PathBuf> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let mut buffer = vec![0u16; 32768];
        let title: Vec<u16> = "Send a file to the viewer".encode_utf16().chain([0]).collect();
        let mut dialog: OPENFILENAMEW = std::mem::zeroed();
        dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = owner as _;
        dialog.lpstrFile = buffer.as_mut_ptr();
        dialog.nMaxFile = buffer.len() as u32;
        dialog.lpstrTitle = title.as_ptr();
        dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER | OFN_DONTADDTORECENT;
        if GetOpenFileNameW(&mut dialog) == 0 {
            return None;
        }
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
        None
    }
}

/// The Windows clipboard, text only.
struct SystemClipboard;

#[cfg(windows)]
mod win {
    use super::ClipError;
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
    };

    fn format(name: &str) -> u32 {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
    }

    struct Open;
    impl Open {
        fn new() -> Result<Self, ClipError> {
            // Another program may hold the clipboard for a moment.
            for _ in 0..10 {
                if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                    return Ok(Open);
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(ClipError::Failed)
        }
    }
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe { CloseClipboard() };
        }
    }

    /// A DWORD in a clipboard format: how apps mark content as private.
    fn dword(value: u32) -> *mut core::ffi::c_void {
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, 4);
            if h.is_null() {
                return h;
            }
            let p = GlobalLock(h) as *mut u32;
            if !p.is_null() {
                *p = value;
            }
            GlobalUnlock(h);
            h
        }
    }

    pub fn read() -> Result<Option<String>, ClipError> {
        let _open = Open::new()?;
        unsafe {
            // Password managers mark what they copy so it stays out of history and monitors. Respect that.
            let private = IsClipboardFormatAvailable(format("ExcludeClipboardContentFromMonitorProcessing")) != 0
                || flag_is_zero(format("CanIncludeInClipboardHistory"))
                || flag_is_zero(format("CanUploadToCloudClipboard"));
            if private {
                return Err(ClipError::Private);
            }
            let h = GetClipboardData(CF_UNICODETEXT as u32);
            if h.is_null() {
                return Ok(None);
            }
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                return Err(ClipError::Failed);
            }
            let units = GlobalSize(h) / 2;
            let len = (0..units).take_while(|&i| *p.add(i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            GlobalUnlock(h);
            Ok(Some(text))
        }
    }

    unsafe fn flag_is_zero(format: u32) -> bool {
        unsafe {
            if format == 0 || IsClipboardFormatAvailable(format) == 0 {
                return false;
            }
            let h = GetClipboardData(format);
            if h.is_null() || GlobalSize(h) < 4 {
                return false;
            }
            let p = GlobalLock(h) as *const u32;
            let zero = !p.is_null() && *p == 0;
            GlobalUnlock(h);
            zero
        }
    }

    pub fn write(text: &str) -> Result<(), ClipError> {
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            if h.is_null() {
                return Err(ClipError::Failed);
            }
            let p = GlobalLock(h) as *mut u16;
            if p.is_null() {
                GlobalFree(h);
                return Err(ClipError::Failed);
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            GlobalUnlock(h);
            let open = match Open::new() {
                Ok(open) => open,
                Err(e) => {
                    GlobalFree(h);
                    return Err(e);
                }
            };
            EmptyClipboard();
            if SetClipboardData(CF_UNICODETEXT as u32, h).is_null() {
                GlobalFree(h);
                return Err(ClipError::Failed);
            }
            // Text from the viewer stays out of Windows clipboard history and cloud clipboard.
            for name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
                let f = format(name);
                let flag = dword(0);
                if f != 0 && !flag.is_null() && SetClipboardData(f, flag).is_null() {
                    GlobalFree(flag);
                }
            }
            drop(open);
            Ok(())
        }
    }
}

impl Clipboard for SystemClipboard {
    fn read(&self) -> Result<Option<String>, ClipError> {
        #[cfg(windows)]
        return win::read();
        #[cfg(not(windows))]
        Err(ClipError::Failed)
    }
    fn write(&self, text: &str) -> Result<(), ClipError> {
        #[cfg(windows)]
        return win::write(text);
        #[cfg(not(windows))]
        {
            let _ = text;
            Err(ClipError::Failed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An in-memory clipboard: the tests never touch the real one.
    #[derive(Default)]
    struct Memory {
        text: Mutex<Option<String>>,
        private: bool,
    }
    impl Clipboard for Memory {
        fn read(&self) -> Result<Option<String>, ClipError> {
            if self.private { Err(ClipError::Private) } else { Ok(self.text.lock().unwrap().clone()) }
        }
        fn write(&self, text: &str) -> Result<(), ClipError> {
            *self.text.lock().unwrap() = Some(text.to_owned());
            Ok(())
        }
    }

    // The tests share the process-wide switches, so they take turns.
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    const ID: &str = "abababababababababababababababab";
    const XID: &str = "0123456789abcdef";
    fn unlocked() -> bool {
        false
    }
    fn locked() -> bool {
        true
    }
    fn all() -> Value {
        json!({ "clipboard": true, "files": true })
    }

    fn setup(local: Policy, lock: fn() -> bool, clipboard: Arc<Memory>) -> (Transfers, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        init(Some(dir.path()));
        set_policy(local).unwrap();
        let t = Transfers::with(lock, clipboard, dir.path().join("Remote"));
        (t, dir)
    }

    fn drain(t: &mut Transfers) -> Vec<Value> {
        let mut out = Vec::new();
        while let Ok(Out::Text(text)) = t.out_rx.try_recv() {
            let v: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(v["op"], "transfer");
            out.push(v["msg"].clone());
        }
        out
    }

    async fn reply(t: &mut Transfers) -> Value {
        match tokio::time::timeout(std::time::Duration::from_secs(5), t.out_rx.recv()).await.unwrap().unwrap() {
            Out::Text(text) => serde_json::from_str::<Value>(&text).unwrap()["msg"].clone(),
            Out::Binary(_) => panic!("expected text"),
        }
    }

    fn up(data: &[u8]) -> Vec<u8> {
        let mut frame = session_prefix(ID).unwrap();
        frame.push(FRAME_UP);
        frame.extend(xid_bytes(XID).unwrap());
        frame.extend_from_slice(data);
        frame
    }

    const ON: Policy = Policy { clipboard_in: true, clipboard_out: true, files_in: true, files_out: true };

    #[test]
    fn limits_match_the_dashboard_package() {
        // Local consent never leaves this computer: nothing in the status can name clipboard contents.
        assert!(!serde_json::to_string(&Status::default()).unwrap().contains("text"));
        let shared = include_str!("../../../packages/shared/transfer.ts");
        for line in [
            "export const CLIP_MAX_BYTES = 64 * 1024;",
            "export const FILE_MAX_BYTES = 256 * 1024 * 1024;",
            "export const CHUNK_BYTES = 32 * 1024;",
            "export const WINDOW_BYTES = 1024 * 1024;",
            "export const NAME_MAX = 120;",
            "export const FRAME_UP = 0x10;",
            "export const FRAME_DOWN = 0x11;",
            &format!("export const TRANSFER_PROTOCOL = {PROTOCOL};"),
        ] {
            assert!(shared.contains(line), "{line}");
        }
        assert_eq!((CLIP_MAX_BYTES, FILE_MAX_BYTES, CHUNK_BYTES, WINDOW_BYTES), (65536, 268435456, 32768, 1048576));
    }

    #[test]
    fn names_follow_the_dashboard_rules() {
        assert_eq!(safe_name("C:\\Users\\x\\a<b>.txt"), "a_b_.txt");
        assert_eq!(safe_name("con.txt"), "_con.txt");
        assert_eq!(safe_name("a.lnk.\u{a0}"), "a.lnk");
        assert_eq!(safe_name("desktop.ini.\u{3000}"), "desktop.ini");
        assert_eq!(safe_name("\u{feff}file.txt"), "file.txt");
        let long = format!("{}.lnk.{}", "x".repeat(115), "y".repeat(20));
        assert!(!safe_name(&long).ends_with('.'), "shortening never leaves a trailing dot");
        assert_eq!(safe_name("CON .txt"), "_CON .txt");
        assert_eq!(safe_name("com\u{b9}.log"), "_com\u{b9}.log");
        assert_eq!(safe_name("CONOUT$"), "_CONOUT$");
        assert_eq!(safe_name("console.txt"), "console.txt");
        assert_eq!(safe_name("com10.txt"), "com10.txt");
        assert_eq!(safe_name("  .. "), "");
        assert_eq!(safe_name("evil\u{202e}txt.exe"), "evil_txt.exe");
        let long = safe_name(&format!("{}.pdf", "a".repeat(300)));
        assert_eq!(long.len(), 120);
        assert!(long.ends_with(".pdf"));
        assert_eq!(neutralize("photo.url"), "photo.url.download");
        assert_eq!(neutralize("Desktop.ini"), "Desktop.ini.download");
        assert_eq!(neutralize("setup.exe"), "setup.exe");
    }

    #[tokio::test]
    async fn missing_defaults_on_and_bad_files_read_as_off() {
        let _serial = SERIAL.lock().await;
        let dir = tempfile::tempdir().unwrap();
        init(Some(dir.path()));
        assert_eq!(policy(), ON);
        fs::write(dir.path().join("transfer.json"), "{\"clipboardIn\": \"yes\"").unwrap();
        init(Some(dir.path()));
        assert_eq!(policy(), Policy::default());
        assert_eq!(Allowed::from_json(&json!({ "clipboard": 1, "files": "true" })), Allowed::default());
        assert_eq!(Allowed::from_json(&Value::Null), Allowed::default());
    }

    #[tokio::test]
    async fn clipboard_needs_permission_switch_and_no_lock() {
        let _serial = SERIAL.lock().await;
        let clip = Arc::new(Memory::default());
        let (mut t, _dir) = setup(Policy { clipboard_in: true, ..Policy::default() }, unlocked, clip.clone());
        t.begin(ID, &json!({ "clipboard": false, "files": true }));
        assert_eq!(drain(&mut t)[0], json!({ "t": "hello", "v": 1, "clipboardIn": false, "clipboardOut": false, "filesIn": false, "filesOut": false }));
        t.on_text(ID, &json!({ "t": "clip-put", "text": "x" }));
        assert_eq!(drain(&mut t), [json!({ "t": "error", "reason": "denied" })]);
        t.permissions(ID, &all());
        assert_eq!(drain(&mut t)[0]["clipboardIn"], true);
        t.on_text(ID, &json!({ "t": "clip-put", "text": "from viewer" }));
        assert_eq!(reply(&mut t).await, json!({ "t": "clip-done" }));
        assert_eq!(clip.text.lock().unwrap().as_deref(), Some("from viewer"));
        t.on_text(ID, &json!({ "t": "clip-get" }));
        assert_eq!(drain(&mut t), [json!({ "t": "error", "reason": "disabled" })], "reading is a separate switch");
        t.on_text("cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd", &json!({ "t": "clip-put", "text": "other" }));
        assert!(drain(&mut t).is_empty(), "another stream's messages are ignored");
        assert!(!status().recent.iter().any(|(_, text)| text.contains("from viewer")), "contents are never recorded");

        let (mut t, _dir) = setup(ON, locked, clip.clone());
        t.begin(ID, &all());
        assert_eq!(drain(&mut t)[0]["clipboardIn"], false, "the emergency lock stops everything");
        t.on_text(ID, &json!({ "t": "clip-put", "text": "y" }));
        assert_eq!(drain(&mut t), [json!({ "t": "error", "reason": "disabled" })]);
        assert_eq!(clip.text.lock().unwrap().as_deref(), Some("from viewer"));
    }

    #[tokio::test]
    async fn private_clipboard_content_is_not_shared() {
        let _serial = SERIAL.lock().await;
        let clip = Arc::new(Memory { text: Mutex::new(Some("secret".into())), private: true });
        let (mut t, _dir) = setup(ON, unlocked, clip);
        t.begin(ID, &all());
        drain(&mut t);
        t.on_text(ID, &json!({ "t": "clip-get" }));
        assert_eq!(reply(&mut t).await, json!({ "t": "error", "reason": "private" }));
    }

    #[tokio::test]
    async fn received_files_land_in_the_inbox_without_overwriting() {
        let _serial = SERIAL.lock().await;
        let (mut t, dir) = setup(ON, unlocked, Arc::new(Memory::default()));
        let inbox = dir.path().join("Remote");
        fs::create_dir_all(&inbox).unwrap();
        fs::write(inbox.join("notes.txt"), "keep me").unwrap();
        t.begin(ID, &all());
        drain(&mut t);
        t.on_text(ID, &json!({ "t": "offer", "xid": XID, "name": "..\\..\\notes.txt", "size": 11 }));
        assert_eq!(drain(&mut t), [json!({ "t": "accept", "xid": XID })]);
        assert!(status().active.is_some_and(|a| a.incoming && a.name == "notes.txt"));
        t.on_binary(&up(b"hello "));
        t.on_binary(&up(b"world"));
        assert_eq!(drain(&mut t), [json!({ "t": "ack", "xid": XID, "bytes": 11 })]);
        t.on_text(ID, &json!({ "t": "done", "xid": XID }));
        assert_eq!(drain(&mut t), [json!({ "t": "complete", "xid": XID, "name": "notes (1).txt" })]);
        assert_eq!(fs::read_to_string(inbox.join("notes.txt")).unwrap(), "keep me");
        assert_eq!(fs::read_to_string(inbox.join("notes (1).txt")).unwrap(), "hello world");
        assert!(!fs::read_dir(&inbox).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".remote-part")));
        assert!(status().active.is_none());
    }

    #[tokio::test]
    async fn oversized_or_unasked_bytes_and_ended_streams_leave_nothing() {
        let _serial = SERIAL.lock().await;
        let (mut t, dir) = setup(ON, unlocked, Arc::new(Memory::default()));
        let inbox = dir.path().join("Remote");
        t.begin(ID, &all());
        drain(&mut t);
        t.on_binary(&up(b"nobody asked"));
        assert!(drain(&mut t).is_empty());
        t.on_text(ID, &json!({ "t": "offer", "xid": XID, "name": "a.bin", "size": FILE_MAX_BYTES + 1 }));
        assert_eq!(drain(&mut t), [json!({ "t": "reject", "xid": XID, "reason": "too-large" })]);
        t.on_text(ID, &json!({ "t": "offer", "xid": XID, "name": "a.bin", "size": 3 }));
        drain(&mut t);
        t.on_binary(&up(b"four"));
        assert_eq!(drain(&mut t), [json!({ "t": "cancel", "xid": XID, "reason": "failed" })]);
        t.on_text(ID, &json!({ "t": "offer", "xid": XID, "name": "b.bin", "size": 3 }));
        drain(&mut t);
        t.on_binary(&up(b"ab"));
        t.sync(None);
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0, "partial files are removed when the stream ends");
        t.on_text(ID, &json!({ "t": "offer", "xid": XID, "name": "c.bin", "size": 3 }));
        assert!(drain(&mut t).is_empty(), "nothing without a stream");
    }

    #[tokio::test]
    async fn turning_a_switch_off_cancels_a_running_transfer() {
        let _serial = SERIAL.lock().await;
        let (mut t, _dir) = setup(ON, unlocked, Arc::new(Memory::default()));
        t.begin(ID, &all());
        drain(&mut t);
        t.on_text(ID, &json!({ "t": "offer", "xid": XID, "name": "a.bin", "size": 10 }));
        drain(&mut t);
        set_policy(Policy { files_in: false, ..ON }).unwrap();
        let Out::Text(first) = tokio::time::timeout(std::time::Duration::from_secs(5), t.next()).await.unwrap() else { panic!() };
        let first: Value = serde_json::from_str(&first).unwrap();
        assert_eq!(first["msg"]["t"], "hello");
        assert_eq!(first["msg"]["filesIn"], false);
        assert_eq!(drain(&mut t), [json!({ "t": "cancel", "xid": XID, "reason": "denied" })]);
    }

    #[tokio::test]
    async fn a_live_permission_change_reaches_a_running_transfer_at_once() {
        let _serial = SERIAL.lock().await;
        let (mut t, dir) = setup(ON, unlocked, Arc::new(Memory::default()));
        t.begin(ID, &all());
        drain(&mut t);
        t.on_text(ID, &json!({ "t": "offer", "xid": XID, "name": "a.bin", "size": 10 }));
        t.on_binary(&up(b"abc"));
        drain(&mut t);
        t.permissions("cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd", &json!({ "files": false }));
        assert!(status().active.is_some(), "another stream's change is ignored");
        t.permissions(ID, &json!({ "clipboard": true, "files": false }));
        let sent = drain(&mut t);
        assert_eq!(sent[0]["filesIn"], false);
        assert_eq!(sent[1], json!({ "t": "cancel", "xid": XID, "reason": "denied" }));
        assert!(status().active.is_none());
        assert_eq!(fs::read_dir(dir.path().join("Remote")).unwrap().count(), 0, "the partial file is gone");
        t.permissions(ID, &Value::Null);
        assert_eq!(drain(&mut t)[0]["clipboardIn"], false, "a missing permissions object fails closed");
        t.end();
        assert_eq!(status().effective, Policy::default());
    }

    #[tokio::test]
    async fn a_picked_file_goes_out_within_the_window_after_the_viewer_accepts() {
        let _serial = SERIAL.lock().await;
        let (mut t, dir) = setup(ON, unlocked, Arc::new(Memory::default()));
        let path = dir.path().join("report.pdf");
        let size = WINDOW_BYTES as usize + CHUNK_BYTES * 2 + 7;
        fs::write(&path, vec![7u8; size]).unwrap();
        t.begin(ID, &all());
        drain(&mut t);
        t.on_local(Local::Send(path));
        let offer = drain(&mut t).remove(0);
        assert_eq!((offer["t"].as_str(), offer["name"].as_str(), offer["size"].as_u64()), (Some("offer"), Some("report.pdf"), Some(size as u64)));
        let xid = offer["xid"].as_str().unwrap().to_owned();
        assert!(t.next_chunk().is_none(), "nothing before the viewer accepts");
        t.on_text(ID, &json!({ "t": "accept", "xid": xid }));
        let mut sent = 0;
        while let Some(Out::Binary(frame)) = t.next_chunk() {
            assert_eq!(&frame[..16], &session_prefix(ID).unwrap()[..]);
            assert_eq!(frame[16], FRAME_DOWN);
            assert!(frame.len() - 25 <= CHUNK_BYTES);
            sent += frame.len() - 25;
        }
        assert_eq!(sent as u64, WINDOW_BYTES, "stops at the window");
        t.on_text(ID, &json!({ "t": "ack", "xid": xid, "bytes": sent }));
        while let Some(Out::Binary(frame)) = t.next_chunk() {
            sent += frame.len() - 25;
        }
        assert_eq!(sent, size);
        assert_eq!(drain(&mut t), [json!({ "t": "done", "xid": xid })]);
        t.on_text(ID, &json!({ "t": "ack", "xid": xid, "bytes": size }));
        t.on_text(ID, &json!({ "t": "complete", "xid": xid, "name": "report.pdf" }));
        assert!(status().active.is_none());
        assert!(status().recent.iter().any(|(_, text)| text == "Sent report.pdf to the viewer"));
    }
}
