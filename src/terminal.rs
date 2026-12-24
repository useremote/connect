//! A terminal on this computer for the dashboard's owner.
//!
//! The dashboard asks; this computer decides, every time:
//!
//! - **Local choice.** A missing terminal.json defaults to on. Invalid data or an unknown folder denies access.
//!   The file is checked against the permissions pinned at launch or explicitly saved in Settings.
//! - **Emergency lock and Disconnect.** Both drop the dashboard link, which ends the terminal, and the lock is also
//!   checked before opening and at each input.
//! - **Replay and expiry.** Each open request carries a random id and a lifetime. An id seen before, a lifetime in
//!   the past, or one too far ahead is refused. Accepted ids are remembered until their request expires; refused
//!   ones make way first when many arrive, so a burst of refusals can't block a valid open.
//! - **One at a time, and limited.** One terminal per computer. Input is limited per message and per second, output
//!   per second (the shell waits when it writes faster), and a terminal ends after 15 minutes without input and after
//!   4 hours whatever happens.
//! - **Same user, no elevation.** The shell is Windows PowerShell from the system folder (cmd.exe if it is missing),
//!   started in a Windows pseudoconsole (ConPTY) as the user Remote runs as, with Remote's own token: nothing asks
//!   for administrator rights, changes privileges or handles a password. While Remote itself runs as administrator
//!   the terminal is refused, so the dashboard never gets an elevated shell. On an administrator account that is no
//!   boundary (User Account Control isn't one), and the shell can change Remote's own settings: allowing the
//!   terminal grants what this account can do (docs/security.md). Processes the shell starts directly run in a job
//!   object that ends with it; ones Windows starts for it (scheduled tasks, WMI, COM) are outside the job.
//! - **Visible.** The window shows an open terminal with an End terminal button, the notification area icon's
//!   tooltip and menu say so, and Windows shows a notification when one opens.
//!
//! Nothing here keeps or logs what is typed or shown. Wire format and limits: packages/shared/terminal.ts (a test
//! checks the limits match).
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::mpsc, time::Instant};

pub const PROTOCOL: u32 = 1;
pub const INPUT_MAX_BYTES: usize = 4 * 1024;
pub const INPUT_BYTES_PER_SECOND: u64 = 16 * 1024;
pub const INPUT_BURST_BYTES: u64 = 64 * 1024;
pub const OUTPUT_CHUNK_BYTES: usize = 8 * 1024;
pub const OUTPUT_BYTES_PER_SECOND: u64 = 256 * 1024;
pub const IDLE_MS: u64 = 15 * 60_000;
pub const LIFETIME_MS: u64 = 4 * 60 * 60_000;
/// How long the dashboard's open request lives. Only the dashboard uses it; a test checks both ends agree.
#[cfg_attr(not(test), allow(dead_code))]
pub const OPEN_MS: u64 = 10_000;
pub const MIN_COLS: u64 = 20;
pub const MAX_COLS: u64 = 400;
pub const MIN_ROWS: u64 = 5;
pub const MAX_ROWS: u64 = 200;
/// The longest lifetime an open request may claim.
const MAX_REQUEST_MS: u64 = 60_000;
/// Open request ids remembered, so a repeated one is refused.
const REMEMBERED: usize = 64;
/// Output that may go out at once before pacing starts.
const OUTPUT_BURST: Duration = Duration::from_millis(250);
/// Chunks of output waiting between the shell and the dashboard. When full, the shell waits.
const OUTPUT_QUEUE: usize = 8;

/// Why a terminal ended, as the dashboard reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// End terminal in this window or the notification area menu.
    Local,
    /// The opt-in was turned off here.
    Disabled,
    Idle,
    Lifetime,
    Locked,
    Disconnected,
    Exited,
    Error,
    Refused,
}

impl Reason {
    pub fn name(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Disabled => "disabled",
            Self::Idle => "idle",
            Self::Lifetime => "lifetime",
            Self::Locked => "locked",
            Self::Disconnected => "disconnected",
            Self::Exited => "exited",
            Self::Error => "error",
            Self::Refused => "refused",
        }
    }
}

// ---------- the local opt-in ----------

/// The app config folder, set once at launch. Unset means nothing is allowed.
static DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_dir(dir: Option<&Path>) {
    if let Some(dir) = dir {
        pin(dir);
        let _ = DIR.set(dir.to_path_buf());
    }
}

/// From now on the file at `dir` can only narrow what it allows now or what the window saves later.
fn pin(dir: &Path) {
    let now = read(dir);
    ceiling().insert(dir.to_path_buf(), now);
}

fn read(dir: &Path) -> bool {
    match fs::read(dir.join("terminal.json")) {
        Ok(bytes) => serde_json::from_slice::<OptIn>(&bytes).is_ok_and(|o| o.allow),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

fn dir() -> Option<&'static Path> {
    DIR.get().map(PathBuf::as_path)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OptIn {
    allow: bool,
}

/// Whether this user's own switch for the terminal is on, whatever the level allows (level.rs tells them the difference).
pub fn switched_on(dir: &Path) -> bool {
    read(dir)
}

/// Whether `terminal.json` allows a terminal. A missing file uses the default.
/// The app's own folder is pinned at launch: from then on the file can only narrow what it allowed then or
/// what the window saved since, so an edit behind the window's back (by a viewer typing on this desktop,
/// say) never turns it on.
/// The machine-wide level (level.rs) caps it too: only Administrative allows the terminal.
pub fn opted_in(dir: Option<&Path>) -> bool {
    let Some(dir) = dir else { return false };
    read(dir) && ceiling().get(dir).copied().unwrap_or(true) && crate::level::current().allows_terminal()
}

fn ceiling() -> MutexGuard<'static, std::collections::HashMap<PathBuf, bool>> {
    static CEILING: OnceLock<Mutex<std::collections::HashMap<PathBuf, bool>>> = OnceLock::new();
    CEILING.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Only called by the window, which refuses turning it on while a dashboard link is up and ends any open terminal
/// before turning it off. A terminal also ends within a second of the file no longer allowing it.
pub fn save_permission(dir: Option<&Path>, enabled: bool) -> Result<(), String> {
    static SAVE: Mutex<()> = Mutex::new(());
    let _save = SAVE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = dir.ok_or("Remote Connect cannot locate the terminal setting.")?;
    if enabled && !spawner().supported() {
        return Err("This computer can't run the terminal.".into());
    }
    let write = || -> Result<(), Box<dyn std::error::Error>> {
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut file, &OptIn { allow: enabled })?;
        file.flush()?;
        file.persist(dir.join("terminal.json"))?;
        Ok(())
    };
    write().map_err(|e| format!("Couldn't save the terminal setting: {e}"))?;
    ceiling().insert(dir.to_path_buf(), enabled);
    Ok(())
}

/// What the window shows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSettings {
    editable: bool,
    pub allowed: bool,
    supported: bool,
    /// Remote runs as administrator, so the terminal is refused.
    elevated: bool,
    pub active: Option<ActiveView>,
}

pub fn local_settings(dir: Option<&Path>) -> LocalSettings {
    LocalSettings {
        editable: dir.is_some(),
        allowed: opted_in(dir),
        supported: spawner().supported(),
        elevated: elevated(),
        active: active(),
    }
}

/// Whether to tell the dashboard a terminal can open now: allowed here, possible, not elevated, not under the lock.
pub fn advertised() -> bool {
    available(opted_in(dir()), crate::settings::locked(), spawner().supported(), elevated())
}

fn available(allowed: bool, locked: bool, supported: bool, elevated: bool) -> bool {
    allowed && !locked && supported && !elevated
}

// ---------- what the window and the notification area see ----------

/// The open terminal, for the window. Never anything typed or shown in it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveView {
    /// The owner's name, as the dashboard sent it.
    pub owner: String,
    /// When it opened, in seconds since 1970.
    pub since: u64,
}

struct Shared {
    active: Option<ActiveView>,
    control: Option<mpsc::UnboundedSender<Reason>>,
    /// The session that owns `active` and `control`. A newer session replaces an older one's.
    generation: u64,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { active: None, control: None, generation: 0 });

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn active() -> Option<ActiveView> {
    shared().active.clone()
}

/// Ends the open terminal from this computer. Returns whether one was open.
pub fn end_local(reason: Reason) -> bool {
    let s = shared();
    s.active.is_some() && s.control.as_ref().is_some_and(|tx| tx.send(reason).is_ok())
}

// ---------- deciding ----------

/// Open request ids already answered, so a repeated request is refused. Accepted ids are kept until they expire;
/// refused ones make way for newer requests when the memory is full, so a run of refusals can't block a valid open.
#[derive(Default)]
/// Values: (remembered until, accepted, arrival order).
struct Seen(HashMap<String, (u64, bool, u64)>, u64);

impl Seen {
    /// Refuses an id already answered, forgetting those whose request can no longer be valid.
    fn check(&mut self, id: &str, now: u64) -> Result<(), &'static str> {
        self.0.retain(|_, (until, _, _)| *until > now);
        if self.0.contains_key(id) {
            return Err("This request was already answered.");
        }
        Ok(())
    }

    /// Remembers an answered id until its request expires (at least a minute).
    fn remember(&mut self, id: &str, now: u64, expires: u64, accepted: bool) -> Result<(), &'static str> {
        self.0.retain(|_, (until, _, _)| *until > now);
        if self.0.len() >= REMEMBERED {
            // Ties (a burst in the same millisecond) go to the earliest arrival, so the newest refusals are kept.
            let oldest = self.0.iter().filter(|(_, (_, a, _))| !*a).min_by_key(|(_, (until, _, order))| (*until, *order)).map(|(k, _)| k.clone());
            match oldest {
                Some(k) => {
                    self.0.remove(&k);
                }
                None => return Err("Too many terminal requests."),
            }
        }
        self.1 += 1;
        self.0.insert(id.to_owned(), (expires.max(now.saturating_add(MAX_REQUEST_MS)), accepted, self.1));
        Ok(())
    }
}

/// Ids answered in this run, across reconnects.
static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn size(data: &Value) -> Option<(u16, u16)> {
    let cols = data["cols"].as_u64().filter(|c| (MIN_COLS..=MAX_COLS).contains(c))?;
    let rows = data["rows"].as_u64().filter(|r| (MIN_ROWS..=MAX_ROWS).contains(r))?;
    Some((cols as u16, rows as u16))
}

#[derive(Debug, PartialEq)]
struct Accepted {
    id: String,
    cols: u16,
    rows: u16,
    owner: String,
}

/// What this computer knows when a request arrives.
struct Here {
    /// False before the dashboard confirms this computer, while removing it, or while the link is held.
    linked: bool,
    locked: bool,
    allowed: bool,
    supported: bool,
    elevated: bool,
    busy: bool,
}

/// Checks one open request. Nothing is started here.
fn decide(data: &Value, here: &Here, seen: &mut Seen, now: u64) -> Result<Accepted, &'static str> {
    let id = data["id"].as_str().filter(|id| valid_id(id)).ok_or("Invalid request.")?;
    let (cols, rows) = size(data).ok_or("Invalid request.")?;
    // `ttlMs` counts from arrival, so a dashboard clock that disagrees with this one can't refuse or stretch it.
    let expires = match data["ttlMs"].as_u64() {
        Some(ttl) => now.saturating_add(ttl),
        None => data["expiresAt"].as_u64().ok_or("Invalid request.")?,
    };
    if expires <= now || data["expiresAt"].as_u64().is_some_and(|sent| sent.saturating_add(300_000) < now) {
        return Err("The request expired.");
    }
    if expires > now.saturating_add(MAX_REQUEST_MS) {
        return Err("Invalid request.");
    }
    seen.check(id, now)?;
    let decision = here_allows(here);
    seen.remember(id, now, expires, decision.is_ok())?;
    decision?;
    let owner = data["owner"].as_str().map(str::trim)
        .filter(|o| !o.is_empty() && o.chars().count() <= 254 && !o.chars().any(char::is_control))
        .unwrap_or("The dashboard owner");
    Ok(Accepted { id: id.to_owned(), cols, rows, owner: owner.to_owned() })
}

/// Whether this computer can open a terminal now.
fn here_allows(here: &Here) -> Result<(), &'static str> {
    if !here.linked {
        return Err("This computer is not connected to the dashboard.");
    }
    if here.locked {
        return Err("\"Block all connections\" is on.");
    }
    if !here.allowed {
        return Err("The terminal is turned off on this computer.");
    }
    if !here.supported {
        return Err("This computer can't run the terminal.");
    }
    if here.elevated {
        return Err("Remote Connect is running as administrator. Restart it without administrator rights to use the terminal.");
    }
    if here.busy {
        return Err("A terminal is already open on this computer.");
    }
    Ok(())
}

/// Input that may reach the shell: text, not empty, no NUL, bounded.
fn valid_input(text: &str) -> bool {
    !text.is_empty() && text.len() <= INPUT_MAX_BYTES && !text.contains('\0')
}

/// A terminal's automatic answer to a query, like `ESC[12;5R` or `ESC[?1;0c` (packages/shared/terminal.ts `isVtReply`).
fn vt_reply(text: &str) -> bool {
    let Some(body) = text.strip_prefix("\u{1b}[") else { return false };
    let Some(last) = body.chars().last().filter(|c| matches!(c, 'R' | 'c' | 'n')) else { return false };
    let params = &body[..body.len() - last.len_utf8()];
    let params = params.strip_prefix(['?', '>']).unwrap_or(params);
    params.len() <= 32 && params.bytes().all(|b| b.is_ascii_digit() || b == b';')
}

/// A token bucket: `burst` bytes at once, refilled at `per_second`.
struct Bucket {
    tokens: f64,
    at: Instant,
    per_second: f64,
    burst: f64,
}

impl Bucket {
    fn new(per_second: u64, burst: u64, now: Instant) -> Self {
        Self { tokens: burst as f64, at: now, per_second: per_second as f64, burst: burst as f64 }
    }

    fn take(&mut self, bytes: usize, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.per_second).min(self.burst);
        self.at = now;
        if bytes as f64 > self.tokens {
            return false;
        }
        self.tokens -= bytes as f64;
        true
    }
}

// ---------- running ----------

/// A running shell. Dropping it ends the shell and everything started in it.
pub trait Pty: Send {
    fn write(&mut self, data: &[u8]) -> Result<(), String>;
    fn resize(&mut self, cols: u16, rows: u16) -> Result<(), String>;
}

/// What starts a shell. Tests use a fake; the app uses Windows' pseudoconsole.
pub trait Spawner: Sync {
    fn supported(&self) -> bool;
    /// Starts the shell. Its output goes to `output` in chunks of at most OUTPUT_CHUNK_BYTES; the channel closes when
    /// the shell has exited.
    fn spawn(&self, cols: u16, rows: u16, output: mpsc::Sender<Vec<u8>>) -> Result<Box<dyn Pty>, String>;
}

struct Active {
    id: String,
    pty: Box<dyn Pty>,
    output: mpsc::Receiver<Vec<u8>>,
    started: Instant,
    last_input: Instant,
    input: Bucket,
    /// When the next chunk of output may go, which paces output to OUTPUT_BYTES_PER_SECOND.
    ready: Instant,
    pending: Option<Vec<u8>>,
}

enum Event {
    Output(Vec<u8>),
    Pending(Vec<u8>),
    End(Reason),
    Check,
    Nothing,
}

/// The terminal of one dashboard session. bridge.rs hands it terminal messages and sends what `next` returns.
/// Dropping it, when the session ends for any reason, ends the terminal.
pub struct Terminals {
    active: Option<Active>,
    queue: VecDeque<String>,
    local: mpsc::UnboundedReceiver<Reason>,
    generation: u64,
    locked: fn() -> bool,
    elevated: fn() -> bool,
    spawner: &'static dyn Spawner,
    dir: Option<PathBuf>,
    /// When to check the opt-in and the lock again.
    check_at: Instant,
    /// IDLE_MS and LIFETIME_MS, shorter in tests.
    idle: Duration,
    lifetime: Duration,
}

/// The generation of a Terminals that never shows in the window, for tests.
const DETACHED: u64 = u64::MAX;

impl Terminals {
    /// `locked` reports the emergency lock.
    pub fn new(locked: fn() -> bool) -> Self {
        // Test sessions (bridge.rs) run in parallel and never show in the window, so they don't share its state.
        let shown = !cfg!(test);
        Self::with(locked, elevated, spawner(), dir().map(Path::to_path_buf), shown)
    }

    fn with(locked: fn() -> bool, elevated: fn() -> bool, spawner: &'static dyn Spawner, dir: Option<PathBuf>, shown: bool) -> Self {
        let (tx, local) = mpsc::unbounded_channel();
        let generation = if shown {
            let mut s = shared();
            s.generation += 1;
            s.control = Some(tx);
            s.active = None;
            s.generation
        } else {
            DETACHED
        };
        Self {
            active: None,
            queue: VecDeque::new(),
            local,
            generation,
            locked,
            elevated,
            spawner,
            dir,
            check_at: Instant::now(),
            idle: Duration::from_millis(IDLE_MS),
            lifetime: Duration::from_millis(LIFETIME_MS),
        }
    }

    fn allowed(&self) -> bool {
        opted_in(self.dir.as_deref())
    }

    fn closed(&mut self, id: &str, reason: Reason, detail: Option<&str>) {
        let mut msg = json!({ "op": "terminal-closed", "id": id, "reason": reason.name() });
        if let Some(detail) = detail {
            msg["detail"] = json!(detail);
        }
        self.queue.push_back(msg.to_string());
    }

    /// Ends the open terminal and tells the dashboard why. Does nothing when none is open.
    pub fn end(&mut self, reason: Reason, detail: Option<&str>) {
        let Some(active) = self.active.take() else { return };
        let id = active.id.clone();
        // Dropping the shell ends it and the processes it started directly (its job object).
        drop(active);
        self.set_shown(None);
        self.closed(&id, reason, detail);
    }

    fn set_shown(&self, view: Option<ActiveView>) {
        let mut s = shared();
        if s.generation == self.generation {
            s.active = view;
            crate::changed();
        }
    }

    /// Messages waiting to go, for when the link is about to close.
    pub fn drain(&mut self) -> Vec<String> {
        self.queue.drain(..).collect()
    }

    /// One `terminal-*` message from the dashboard. `linked` is false while the link is not fully up.
    pub fn on_text(&mut self, op: &str, data: &Value, linked: bool) {
        let id = data["id"].as_str().unwrap_or_default();
        let now = Instant::now();
        match op {
            "terminal-open" => {
                let here = Here {
                    linked,
                    locked: (self.locked)(),
                    allowed: self.allowed(),
                    supported: self.spawner.supported(),
                    elevated: (self.elevated)(),
                    busy: self.active.is_some(),
                };
                let decision = {
                    let mut seen = SEEN.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
                    decide(data, &here, &mut seen, now_ms())
                };
                let accepted = match decision {
                    Ok(accepted) => accepted,
                    Err(reason) => {
                        // The id is echoed only when it is well formed, so nothing else reaches the dashboard.
                        let id = if valid_id(id) { id.to_owned() } else { String::new() };
                        return self.closed(&id, Reason::Refused, Some(reason));
                    }
                };
                let (tx, output) = mpsc::channel(OUTPUT_QUEUE);
                match self.spawner.spawn(accepted.cols, accepted.rows, tx) {
                    Ok(pty) => {
                        self.active = Some(Active {
                            id: accepted.id.clone(),
                            pty,
                            output,
                            started: now,
                            last_input: now,
                            input: Bucket::new(INPUT_BYTES_PER_SECOND, INPUT_BURST_BYTES, now),
                            ready: now,
                            pending: None,
                        });
                        crate::redact::remember(&accepted.owner, crate::redact::PERSON);
                        self.set_shown(Some(ActiveView { owner: accepted.owner, since: now_ms() / 1000 }));
                        self.queue.push_back(json!({ "op": "terminal-opened", "id": accepted.id, "v": PROTOCOL }).to_string());
                    }
                    Err(_) => self.closed(&accepted.id, Reason::Error, Some("The shell couldn't start.")),
                }
            }
            "terminal-input" => {
                let Some(active) = self.active.as_mut().filter(|a| a.id == id) else { return };
                let Some(text) = data["data"].as_str().filter(|t| valid_input(t)) else {
                    return self.end(Reason::Error, Some("Invalid input."));
                };
                // The browser's own answers to the shell's queries (cursor position, device attributes) are input the
                // person didn't type, so they don't count as activity. Only such answers may be marked.
                let auto = data["auto"] == true;
                if auto && !vt_reply(text) {
                    return self.end(Reason::Error, Some("Invalid input."));
                }
                // Nothing queued behind the lock, a withdrawn opt-in or a held link reaches the shell.
                if !linked || (self.locked)() {
                    return self.end(Reason::Locked, None);
                }
                if !opted_in(self.dir.as_deref()) {
                    return self.end(Reason::Disabled, None);
                }
                if !active.input.take(text.len(), now) {
                    return self.end(Reason::Error, Some("Input limit exceeded."));
                }
                if !auto {
                    active.last_input = now;
                }
                if active.pty.write(text.as_bytes()).is_err() {
                    self.end(Reason::Error, Some("The shell stopped reading input."));
                }
            }
            "terminal-resize" => {
                let Some(active) = self.active.as_mut().filter(|a| a.id == id) else { return };
                match size(data) {
                    Some((cols, rows)) => {
                        if active.pty.resize(cols, rows).is_err() {
                            self.end(Reason::Error, Some("The terminal couldn't be resized."));
                        }
                    }
                    None => self.end(Reason::Error, Some("Invalid size.")),
                }
            }
            // The dashboard ended it: it knows why, so nothing is sent back.
            "terminal-close" => {
                if self.active.as_ref().is_some_and(|a| a.id == id) {
                    self.active = None;
                    self.set_shown(None);
                }
            }
            _ => {}
        }
    }

    /// The next message for the dashboard: replies, paced output, or why the terminal ended. Cancel safe, so it
    /// can sit in bridge.rs's select loop.
    pub async fn next(&mut self) -> String {
        loop {
            if let Some(msg) = self.queue.pop_front() {
                return msg;
            }
            let (idle_limit, lifetime_limit) = (self.idle, self.lifetime);
            let event = match self.active.as_mut() {
                None => match self.local.recv().await {
                    // Nothing open: an end from the window has nothing to end.
                    Some(_) => Event::Nothing,
                    None => std::future::pending().await,
                },
                Some(a) => {
                    let idle = a.last_input + idle_limit;
                    let lifetime = a.started + lifetime_limit;
                    let ready = a.ready;
                    tokio::select! {
                        biased;
                        // A closed channel (a newer session took the window's End button) disables this branch
                        // instead of answering at once, which would spin here and starve the timers below.
                        Some(reason) = self.local.recv() => Event::End(reason),
                        _ = tokio::time::sleep_until(idle) => Event::End(Reason::Idle),
                        _ = tokio::time::sleep_until(lifetime) => Event::End(Reason::Lifetime),
                        _ = tokio::time::sleep_until(self.check_at) => Event::Check,
                        _ = tokio::time::sleep_until(ready), if a.pending.is_some() => Event::Pending(a.pending.take().unwrap()),
                        chunk = a.output.recv(), if a.pending.is_none() => chunk.map_or(Event::End(Reason::Exited), Event::Output),
                    }
                }
            };
            match event {
                Event::Nothing => {}
                Event::End(reason) => self.end(reason, None),
                Event::Check => {
                    self.check_at = Instant::now() + Duration::from_secs(1);
                    if (self.locked)() {
                        self.end(Reason::Locked, None);
                    } else if !self.allowed() {
                        self.end(Reason::Disabled, None);
                    }
                }
                Event::Output(chunk) => {
                    // Paced: once the burst is used, a chunk waits until the rate allows it, and the shell waits behind it.
                    if let Some(a) = self.active.as_mut() {
                        a.pending = Some(chunk);
                    }
                }
                Event::Pending(chunk) => {
                    let Some(a) = self.active.as_mut() else { continue };
                    let now = Instant::now();
                    let earliest = now.checked_sub(OUTPUT_BURST).unwrap_or(now);
                    a.ready = a.ready.max(earliest) + Duration::from_secs_f64(chunk.len() as f64 / OUTPUT_BYTES_PER_SECOND as f64);
                    let data = base64::engine::general_purpose::STANDARD.encode(&chunk);
                    return json!({ "op": "terminal-output", "id": a.id, "data": data }).to_string();
                }
            }
        }
    }
}

impl Drop for Terminals {
    fn drop(&mut self) {
        self.active = None;
        let mut s = shared();
        if s.generation == self.generation {
            s.active = None;
            s.control = None;
            crate::changed();
        }
    }
}

// ---------- the shell ----------

#[cfg(test)]
fn spawner() -> &'static dyn Spawner {
    &tests::FAKE
}

#[cfg(test)]
fn elevated() -> bool {
    false
}

#[cfg(all(not(test), windows))]
fn spawner() -> &'static dyn Spawner {
    &win::Windows
}

#[cfg(all(not(test), windows))]
fn elevated() -> bool {
    win::elevated()
}

#[cfg(all(not(test), not(windows)))]
struct Unsupported;

#[cfg(all(not(test), not(windows)))]
impl Spawner for Unsupported {
    fn supported(&self) -> bool {
        false
    }
    fn spawn(&self, _: u16, _: u16, _: mpsc::Sender<Vec<u8>>) -> Result<Box<dyn Pty>, String> {
        Err("Not supported.".into())
    }
}

#[cfg(all(not(test), not(windows)))]
fn spawner() -> &'static dyn Spawner {
    &Unsupported
}

#[cfg(all(not(test), not(windows)))]
fn elevated() -> bool {
    false
}

/// Windows' pseudoconsole. Compiled into tests too, for a smoke test that only runs `echo`.
#[cfg(windows)]
pub(crate) mod win {
    use super::{OUTPUT_CHUNK_BYTES, Pty, Spawner};
    use std::{
        ffi::c_void,
        mem::{size_of, zeroed},
        os::windows::ffi::OsStrExt,
        path::{Path, PathBuf},
        ptr::{null, null_mut},
        sync::{Arc, Mutex, mpsc as std_mpsc},
        thread,
    };
    use tokio::sync::mpsc;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        Storage::FileSystem::{ReadFile, WriteFile},
        System::{
            Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole},
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
            },
            Pipes::CreatePipe,
            SystemInformation::GetSystemDirectoryW,
            Threading::{
                CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
                GetCurrentProcess, INFINITE, InitializeProcThreadAttributeList, OpenProcessToken, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
                WaitForSingleObject,
            },
        },
    };

    /// A handle closed when dropped.
    struct Handle(HANDLE);
    // SAFETY: a kernel handle may be used and closed from any thread; each is owned by one Handle.
    unsafe impl Send for Handle {}
    unsafe impl Sync for Handle {}
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                // SAFETY: an open handle owned by this value.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// The pseudoconsole, closed once by whichever comes first: the shell exiting or the terminal ending.
    struct Console(Mutex<Option<HPCON>>);
    impl Console {
        fn close(&self) {
            let console = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(console) = console {
                // SAFETY: a pseudoconsole from CreatePseudoConsole, closed only here, once.
                unsafe { ClosePseudoConsole(console) };
            }
        }
    }

    /// Whether this process runs with an elevated (administrator) token. True when it can't tell.
    #[cfg_attr(test, allow(dead_code))]
    pub fn elevated() -> bool {
        // SAFETY: Windows writes into local variables of the stated sizes.
        unsafe {
            let mut token = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return true;
            }
            let token = Handle(token);
            let mut elevation: TOKEN_ELEVATION = zeroed();
            let mut bytes = 0u32;
            if GetTokenInformation(token.0, TokenElevation, (&raw mut elevation).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut bytes) == 0 {
                return true;
            }
            elevation.TokenIsElevated != 0
        }
    }

    fn system_dir() -> Option<PathBuf> {
        let mut buffer = [0u16; 260];
        // SAFETY: the buffer is writable for its stated length.
        let n = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        (n > 0 && n < buffer.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buffer[..n])))
    }

    /// Windows PowerShell from the system folder, never from PATH, or cmd.exe if it is missing.
    #[cfg_attr(test, allow(dead_code))]
    fn shell() -> Option<(PathBuf, String)> {
        let system = system_dir()?;
        let powershell = system.join(r"WindowsPowerShell\v1.0\powershell.exe");
        if powershell.is_file() {
            return Some((powershell.clone(), format!("\"{}\" -NoLogo", powershell.display())));
        }
        let cmd = system.join("cmd.exe");
        cmd.is_file().then(|| (cmd.clone(), format!("\"{}\"", cmd.display())))
    }

    #[cfg_attr(test, allow(dead_code))]
    pub struct Windows;

    impl Spawner for Windows {
        fn supported(&self) -> bool {
            shell().is_some()
        }
        fn spawn(&self, cols: u16, rows: u16, output: mpsc::Sender<Vec<u8>>) -> Result<Box<dyn Pty>, String> {
            let (exe, line) = shell().ok_or("No shell found.")?;
            Ok(Box::new(spawn_command(&exe, &line, cols, rows, output)?))
        }
    }

    pub struct ConPty {
        console: Arc<Console>,
        job: Handle,
        input: Option<std_mpsc::SyncSender<Vec<u8>>>,
    }

    impl Pty for ConPty {
        fn write(&mut self, data: &[u8]) -> Result<(), String> {
            // A full queue means the shell isn't reading: that ends the terminal rather than blocking this app.
            self.input.as_ref().ok_or("Closed.")?.try_send(data.to_vec()).map_err(|_| "The shell isn't reading input.".to_string())
        }
        fn resize(&mut self, cols: u16, rows: u16) -> Result<(), String> {
            let console = self.console.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some(console) = *console else { return Ok(()) };
            // SAFETY: an open pseudoconsole; the lock keeps it from being closed meanwhile.
            let result = unsafe { ResizePseudoConsole(console, COORD { X: cols as i16, Y: rows as i16 }) };
            if result < 0 { Err("Resize failed.".into()) } else { Ok(()) }
        }
    }

    impl Drop for ConPty {
        fn drop(&mut self) {
            // Every process started in the terminal ends with it, including ones it started itself.
            // SAFETY: the job handle is open until this value is gone.
            unsafe { TerminateJobObject(self.job.0, 1) };
            // The writer thread ends and closes the input pipe.
            self.input = None;
            // Closing can wait until the console's output is read. The reader thread reads until the pipe closes.
            let console = self.console.clone();
            thread::spawn(move || console.close());
        }
    }

    /// This app's environment without the update tokens, as a Unicode environment block.
    fn environment() -> Vec<u16> {
        let mut vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os()
            .filter(|(k, _)| !["REMOTE_UPDATE_TOKEN", "GITHUB_TOKEN"].iter().any(|n| k.eq_ignore_ascii_case(n)))
            .collect();
        vars.sort_by_key(|(k, _)| k.to_ascii_uppercase());
        let mut block = Vec::new();
        for (k, v) in vars {
            block.extend(k.encode_wide());
            block.push(b'=' as u16);
            block.extend(v.encode_wide());
            block.push(0);
        }
        block.push(0);
        block
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// Starts `exe` with `line` in a new pseudoconsole of the given size, as this process's own user and token.
    pub fn spawn_command(exe: &Path, line: &str, cols: u16, rows: u16, output: mpsc::Sender<Vec<u8>>) -> Result<ConPty, String> {
        // SAFETY: every pointer passed below points at a live local of the size Windows expects, and every handle
        // is owned by a Handle (or the Console) that closes it once.
        unsafe {
            let (mut in_read, mut in_write, mut out_read, mut out_write) = (null_mut(), null_mut(), null_mut(), null_mut());
            if CreatePipe(&mut in_read, &mut in_write, null(), 0) == 0 {
                return Err("Couldn't create the terminal's input.".into());
            }
            let (in_read, in_write) = (Handle(in_read), Handle(in_write));
            if CreatePipe(&mut out_read, &mut out_write, null(), 0) == 0 {
                return Err("Couldn't create the terminal's output.".into());
            }
            let (out_read, out_write) = (Handle(out_read), Handle(out_write));
            let mut console: HPCON = 0;
            if CreatePseudoConsole(COORD { X: cols as i16, Y: rows as i16 }, in_read.0, out_write.0, 0, &mut console) < 0 {
                return Err("Windows couldn't create a pseudoconsole.".into());
            }
            let console = Arc::new(Console(Mutex::new(Some(console))));
            // The pseudoconsole keeps its own copies of these ends.
            drop((in_read, out_write));
            let started = (|| -> Result<(Handle, Handle), String> {
                let job = Handle(CreateJobObjectW(null(), null()));
                if job.0.is_null() {
                    return Err("Couldn't create a job for the terminal.".into());
                }
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) == 0 {
                    return Err("Couldn't limit the terminal's job.".into());
                }
                let mut bytes = 0usize;
                InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
                // Pointer-aligned storage for the attribute list.
                let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
                let list = storage.as_mut_ptr().cast::<c_void>();
                if InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) == 0 {
                    return Err("Couldn't prepare the shell.".into());
                }
                let hpc = console.0.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_default();
                if UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, hpc as *const c_void,
                    size_of::<HPCON>(), null_mut(), null()) == 0 {
                    DeleteProcThreadAttributeList(list);
                    return Err("Couldn't attach the shell to the pseudoconsole.".into());
                }
                let mut info: STARTUPINFOEXW = zeroed();
                info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
                // No standard handles from this app: the shell talks only to the pseudoconsole.
                info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
                info.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
                info.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
                info.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
                info.lpAttributeList = list;
                let app = wide(exe);
                let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
                let env = environment();
                let home = std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|p| p.is_dir()).map(|p| wide(&p));
                let mut process: PROCESS_INFORMATION = zeroed();
                // Started suspended, so it is in the job before it can start anything itself.
                let ok = CreateProcessW(app.as_ptr(), line.as_mut_ptr(), null(), null(), 0,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED, env.as_ptr().cast(),
                    home.as_ref().map_or(null(), |h| h.as_ptr()), &info.StartupInfo, &mut process);
                DeleteProcThreadAttributeList(list);
                if ok == 0 {
                    return Err("Windows couldn't start the shell.".into());
                }
                let (child, thread) = (Handle(process.hProcess), Handle(process.hThread));
                if AssignProcessToJobObject(job.0, child.0) == 0 {
                    TerminateProcess(child.0, 1);
                    return Err("Couldn't put the shell in its job.".into());
                }
                if ResumeThread(thread.0) == u32::MAX {
                    TerminateJobObject(job.0, 1);
                    return Err("Couldn't start the shell.".into());
                }
                Ok((job, child))
            })();
            let (job, child) = match started {
                Ok(started) => started,
                Err(e) => {
                    console.close();
                    return Err(e);
                }
            };
            // Output: read until the pipe closes, which happens once the console is closed. A chunk nobody takes any
            // more is dropped, but reading goes on, so closing the console never waits on it.
            thread::spawn(move || {
                // The whole Handle moves here, so it closes when this thread ends.
                let out_read = out_read;
                let mut buffer = vec![0u8; OUTPUT_CHUNK_BYTES];
                loop {
                    let mut read = 0u32;
                    // SAFETY: the buffer is writable for its length; the handle is open until this thread ends.
                    if ReadFile(out_read.0, buffer.as_mut_ptr(), buffer.len() as u32, &mut read, null_mut()) == 0 || read == 0 {
                        break;
                    }
                    let _ = output.blocking_send(buffer[..read as usize].to_vec());
                }
            });
            // Input: written in order on its own thread, so a shell that stops reading never blocks this app.
            let (tx, rx) = std_mpsc::sync_channel::<Vec<u8>>(64);
            thread::spawn(move || {
                let in_write = in_write;
                for data in rx {
                    let mut done = 0usize;
                    while done < data.len() {
                        let mut written = 0u32;
                        // SAFETY: the slice is readable for its length; the handle is open until this thread ends.
                        if WriteFile(in_write.0, data[done..].as_ptr(), (data.len() - done) as u32, &mut written, null_mut()) == 0 {
                            return;
                        }
                        done += written as usize;
                    }
                }
            });
            // When the shell exits, close the console so the output ends and the dashboard hears it.
            let waiter = console.clone();
            thread::spawn(move || {
                let child = child;
                // SAFETY: the process handle is open until this thread ends.
                WaitForSingleObject(child.0, INFINITE);
                waiter.close();
            });
            Ok(ConPty { console, job, input: Some(tx) })
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Arc;

    /// A shell that echoes its input back and records sizes. It runs nothing.
    pub struct Fake {
        pub supported: Mutex<bool>,
        pub sizes: Mutex<Vec<(u16, u16)>>,
        pub fail: Mutex<bool>,
    }

    struct Echo(mpsc::Sender<Vec<u8>>, Arc<Mutex<Vec<(u16, u16)>>>);

    impl Pty for Echo {
        fn write(&mut self, data: &[u8]) -> Result<(), String> {
            self.0.try_send(data.to_vec()).map_err(|_| "full".to_string())
        }
        fn resize(&mut self, cols: u16, rows: u16) -> Result<(), String> {
            self.1.lock().unwrap().push((cols, rows));
            Ok(())
        }
    }

    static RESIZES: OnceLock<Arc<Mutex<Vec<(u16, u16)>>>> = OnceLock::new();

    impl Spawner for Fake {
        fn supported(&self) -> bool {
            *self.supported.lock().unwrap()
        }
        fn spawn(&self, cols: u16, rows: u16, output: mpsc::Sender<Vec<u8>>) -> Result<Box<dyn Pty>, String> {
            if *self.fail.lock().unwrap() {
                return Err("no shell".into());
            }
            self.sizes.lock().unwrap().push((cols, rows));
            let _ = output.try_send(b"PS> ".to_vec());
            Ok(Box::new(Echo(output, RESIZES.get_or_init(Default::default).clone())))
        }
    }

    pub static FAKE: Fake = Fake { supported: Mutex::new(true), sizes: Mutex::new(Vec::new()), fail: Mutex::new(false) };

    const NOW: u64 = 1_800_000_000_000;

    fn id(n: u8) -> String {
        format!("{n:032x}")
    }

    fn open(n: u8) -> Value {
        json!({ "op": "terminal-open", "id": id(n), "cols": 80, "rows": 24, "owner": "Owner", "ttlMs": OPEN_MS, "expiresAt": NOW + OPEN_MS })
    }

    fn here() -> Here {
        Here { linked: true, locked: false, allowed: true, supported: true, elevated: false, busy: false }
    }

    fn not_locked() -> bool {
        false
    }

    fn reply(t: &mut Terminals) -> Value {
        serde_json::from_str(&t.queue.pop_front().expect("a reply")).unwrap()
    }

    #[test]
    fn limits_match_the_dashboard_package() {
        let shared = include_str!("../../../packages/shared/terminal.ts");
        for line in [
            &format!("export const TERMINAL_PROTOCOL = {PROTOCOL};"),
            "export const INPUT_MAX_BYTES = 4 * 1024;",
            "export const INPUT_BYTES_PER_SECOND = 16 * 1024;",
            "export const INPUT_BURST_BYTES = 64 * 1024;",
            "export const OUTPUT_CHUNK_BYTES = 8 * 1024;",
            "export const OUTPUT_BYTES_PER_SECOND = 256 * 1024;",
            "export const IDLE_MS = 15 * 60_000;",
            "export const LIFETIME_MS = 4 * 60 * 60_000;",
            "export const OPEN_MS = 10_000;",
            &format!("export const MIN_COLS = {MIN_COLS};"),
            &format!("export const MAX_COLS = {MAX_COLS};"),
            &format!("export const MIN_ROWS = {MIN_ROWS};"),
            &format!("export const MAX_ROWS = {MAX_ROWS};"),
        ] {
            assert!(shared.contains(line), "{line}");
        }
        assert_eq!((INPUT_MAX_BYTES, OUTPUT_CHUNK_BYTES, IDLE_MS, LIFETIME_MS), (4096, 8192, 900_000, 14_400_000));
        for reason in [Reason::Local, Reason::Disabled, Reason::Idle, Reason::Lifetime, Reason::Locked, Reason::Disconnected,
            Reason::Exited, Reason::Error, Reason::Refused] {
            assert!(shared.contains(&format!("\"{}\"", reason.name())), "{}", reason.name());
        }
    }

    #[test]
    fn a_pinned_folder_is_never_widened_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("terminal.json"), r#"{"allow":false}"#).unwrap();
        pin(dir.path());
        fs::write(dir.path().join("terminal.json"), r#"{"allow":true}"#).unwrap();
        assert!(!opted_in(Some(dir.path())), "an edit behind the window's back allows nothing");
        ceiling().insert(dir.path().to_path_buf(), true); // what save_permission(true) records
        assert!(opted_in(Some(dir.path())));
        fs::write(dir.path().join("terminal.json"), r#"{"allow":false}"#).unwrap();
        assert!(!opted_in(Some(dir.path())), "the file still narrows");
    }

    #[test]
    fn missing_defaults_on_but_invalid_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!opted_in(None), "no settings folder allows nothing");
        assert!(opted_in(Some(dir.path())), "on by default");
        for body in ["{not json", r#"{"allow":"yes"}"#, r#"{"allow":true,"extra":1}"#, "true", r#"{"allow":1}"#] {
            fs::write(dir.path().join("terminal.json"), body).unwrap();
            assert!(!opted_in(Some(dir.path())), "{body}");
        }
        save_permission(Some(dir.path()), true).unwrap();
        assert!(opted_in(Some(dir.path())));
        assert!(local_settings(Some(dir.path())).allowed);
        save_permission(Some(dir.path()), false).unwrap();
        assert!(!opted_in(Some(dir.path())));
        assert!(save_permission(None, true).is_err());
        save_permission(Some(dir.path()), true).unwrap();
        fs::remove_file(dir.path().join("terminal.json")).unwrap();
        assert!(opted_in(Some(dir.path())), "missing file uses the pinned choice");
        assert!(!local_settings(None).editable);
    }

    #[test]
    fn advertised_only_when_allowed_unlocked_supported_and_not_elevated() {
        assert!(available(true, false, true, false));
        assert!(!available(false, false, true, false), "opt-in off");
        assert!(!available(true, true, true, false), "emergency lock");
        assert!(!available(true, false, false, false), "unsupported");
        assert!(!available(true, false, true, true), "running as administrator");
        // DIR is never set in tests: nothing is offered.
        assert!(!advertised());
    }

    #[test]
    fn requests_are_checked_before_anything_starts() {
        let mut seen = Seen::default();
        let mut check = |data: Value, here: Here| decide(&data, &here, &mut seen, NOW);
        let accepted = check(open(1), here()).unwrap();
        assert_eq!(accepted, Accepted { id: id(1), cols: 80, rows: 24, owner: "Owner".into() });
        assert_eq!(check(open(1), here()), Err("This request was already answered."));
        assert_eq!(check(open(2), Here { linked: false, ..here() }), Err("This computer is not connected to the dashboard."));
        assert_eq!(check(open(3), Here { locked: true, ..here() }), Err("\"Block all connections\" is on."));
        assert_eq!(check(open(4), Here { allowed: false, ..here() }), Err("The terminal is turned off on this computer."));
        assert_eq!(check(open(5), Here { supported: false, ..here() }), Err("This computer can't run the terminal."));
        assert!(check(open(6), Here { elevated: true, ..here() }).unwrap_err().contains("administrator"));
        assert_eq!(check(open(7), Here { busy: true, ..here() }), Err("A terminal is already open on this computer."));
        // The lock wins over everything else that would allow it.
        assert_eq!(check(open(8), Here { locked: true, busy: true, ..here() }), Err("\"Block all connections\" is on."));
        let mut bad = |patch: Value| {
            let mut data = open(20);
            data.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
            check(data, here())
        };
        assert_eq!(bad(json!({ "id": "../../etc" })), Err("Invalid request."));
        assert_eq!(bad(json!({ "id": "AB".repeat(16) })), Err("Invalid request."));
        assert_eq!(bad(json!({ "cols": 10_000 })), Err("Invalid request."));
        assert_eq!(bad(json!({ "rows": 1 })), Err("Invalid request."));
        assert_eq!(bad(json!({ "cols": "80" })), Err("Invalid request."));
        assert_eq!(bad(json!({ "ttlMs": MAX_REQUEST_MS + 1 })), Err("Invalid request."));
        assert_eq!(bad(json!({ "ttlMs": 0 })), Err("The request expired."));
        assert_eq!(bad(json!({ "expiresAt": NOW - 600_000 })), Err("The request expired."));
        // A control character or an overlong owner name is replaced, never shown.
        let named = check(json!({ "id": id(30), "cols": 80, "rows": 24, "owner": "Evil\u{1b}[2J", "ttlMs": 5_000 }), here()).unwrap();
        assert_eq!(named.owner, "The dashboard owner");
    }

    #[test]
    fn replay_memory_is_bounded() {
        let mut seen = Seen::default();
        for n in 0..REMEMBERED as u8 {
            assert!(seen.remember(&id(n), NOW, NOW + 1, true).is_ok());
        }
        assert_eq!(seen.remember(&id(200), NOW, NOW + 1, true), Err("Too many terminal requests."));
        assert!(seen.remember(&id(200), NOW + MAX_REQUEST_MS, NOW + MAX_REQUEST_MS + 1, true).is_ok(), "old ids age out");
    }

    #[test]
    fn refused_requests_cannot_crowd_out_a_valid_open() {
        let mut seen = Seen::default();
        let off = Here { allowed: false, ..here() };
        for n in 0..(REMEMBERED as u8 + 10) {
            assert_eq!(decide(&open(n), &off, &mut seen, NOW), Err("The terminal is turned off on this computer."));
        }
        // A burst of refusals in the same minute still leaves room for the one that is allowed...
        assert!(decide(&open(150), &here(), &mut seen, NOW).is_ok());
        // ...and a recent refusal, or the accepted request, is still refused when it comes again.
        let last = REMEMBERED as u8 + 9;
        assert_eq!(decide(&open(last), &here(), &mut seen, NOW), Err("This request was already answered."));
        assert_eq!(decide(&open(150), &here(), &mut seen, NOW), Err("This request was already answered."));
        // Accepted ids are never pushed out by refusals.
        for n in 160..(160 + REMEMBERED as u8) {
            let _ = decide(&open(n), &off, &mut seen, NOW);
        }
        assert_eq!(decide(&open(150), &here(), &mut seen, NOW), Err("This request was already answered."));
    }

    #[test]
    fn input_and_output_are_rate_limited() {
        let start = Instant::now();
        let mut bucket = Bucket::new(INPUT_BYTES_PER_SECOND, INPUT_BURST_BYTES, start);
        for _ in 0..16 {
            assert!(bucket.take(INPUT_MAX_BYTES, start));
        }
        assert!(!bucket.take(INPUT_MAX_BYTES, start), "the burst is used up");
        assert!(bucket.take(INPUT_MAX_BYTES, start + Duration::from_millis(250)), "a quarter second refills 4 KiB");
        assert!(valid_input("dir\r") && valid_input("\u{3}"));
        assert!(!valid_input("") && !valid_input("a\0b") && !valid_input(&"x".repeat(INPUT_MAX_BYTES + 1)));
    }

    /// One test drives the session flow, so the shared window state is never raced by another test.
    #[tokio::test]
    async fn a_session_opens_relays_and_ends_its_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Terminals::with(not_locked, || false, &FAKE, Some(dir.path().to_path_buf()), true);
        let mut data = open(100);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);

        // An explicit opt-out refuses the request and only a well-formed id is echoed.
        save_permission(Some(dir.path()), false).unwrap();
        t.on_text("terminal-open", &data, true);
        let refused = reply(&mut t);
        assert_eq!((refused["op"].as_str(), refused["reason"].as_str()), (Some("terminal-closed"), Some("refused")));
        assert_eq!(refused["detail"], "The terminal is turned off on this computer.");
        assert!(t.active.is_none() && active().is_none());
        t.on_text("terminal-open", &json!({ "id": "<script>", "cols": 80, "rows": 24, "ttlMs": 5000 }), true);
        assert_eq!(reply(&mut t)["id"], "");

        save_permission(Some(dir.path()), true).unwrap();
        let mut data = open(101);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &data, false);
        assert_eq!(reply(&mut t)["detail"], "This computer is not connected to the dashboard.");
        let mut data = open(102);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &data, true);
        assert_eq!(reply(&mut t), json!({ "op": "terminal-opened", "id": id(102), "v": PROTOCOL }));
        assert_eq!(active().map(|a| a.owner), Some("Owner".into()));
        assert_eq!(FAKE.sizes.lock().unwrap().last(), Some(&(80, 24)));

        // A second open is refused while one runs.
        let mut again = open(103);
        again["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &again, true);
        assert_eq!(reply(&mut t)["detail"], "A terminal is already open on this computer.");

        // Output is base64 and tagged with the terminal's id.
        let out: Value = serde_json::from_str(&t.next().await).unwrap();
        assert_eq!((out["op"].as_str(), out["id"].as_str()), (Some("terminal-output"), Some(id(102).as_str())));
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(out["data"].as_str().unwrap()).unwrap(), b"PS> ");
        t.on_text("terminal-input", &json!({ "id": id(102), "data": "echo hi\r" }), true);
        let echoed: Value = serde_json::from_str(&t.next().await).unwrap();
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(echoed["data"].as_str().unwrap()).unwrap(), b"echo hi\r");
        // Input for another terminal is ignored.
        t.on_text("terminal-input", &json!({ "id": id(99), "data": "x" }), true);
        assert!(t.queue.is_empty() && t.active.is_some());

        // Withdrawing the opt-in here ends it within a second, even when only the file changed.
        save_permission(Some(dir.path()), false).unwrap();
        let ended: Value = serde_json::from_str(&t.next().await).unwrap();
        assert_eq!(ended, json!({ "op": "terminal-closed", "id": id(102), "reason": "disabled" }));
        assert!(active().is_none());
        assert!(!end_local(Reason::Local), "nothing left to end");

        // Oversized input ends it; so does the lock, checked at each input.
        save_permission(Some(dir.path()), true).unwrap();
        let mut data = open(104);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &data, true);
        reply(&mut t);
        t.on_text("terminal-input", &json!({ "id": id(104), "data": "x".repeat(INPUT_MAX_BYTES + 1) }), true);
        assert_eq!(reply(&mut t)["detail"], "Invalid input.");
        let mut data = open(105);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &data, true);
        reply(&mut t);
        t.on_text("terminal-resize", &json!({ "id": id(105), "cols": 120, "rows": 40 }), true);
        assert_eq!(RESIZES.get().unwrap().lock().unwrap().last(), Some(&(120, 40)));
        t.on_text("terminal-input", &json!({ "id": id(105), "data": "dir\r" }), false);
        assert_eq!(reply(&mut t)["reason"], "locked", "nothing reaches the shell behind a held link");

        // End terminal in the window.
        let mut data = open(106);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &data, true);
        reply(&mut t);
        assert!(end_local(Reason::Local));
        loop {
            let msg: Value = serde_json::from_str(&t.next().await).unwrap();
            if msg["op"] == "terminal-closed" {
                assert_eq!(msg["reason"], "local");
                break;
            }
        }

        // The dashboard ends it: nothing is sent back. A failed start is reported as an error.
        let mut data = open(107);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &data, true);
        reply(&mut t);
        t.on_text("terminal-close", &json!({ "id": id(107), "reason": "owner" }), true);
        assert!(t.active.is_none() && t.queue.is_empty() && active().is_none());
        *FAKE.fail.lock().unwrap() = true;
        let mut data = open(108);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &data, true);
        assert_eq!(reply(&mut t)["reason"], "error");
        *FAKE.fail.lock().unwrap() = false;

        // Ending the session (the link dropped) ends the terminal and clears the window's view.
        let mut data = open(109);
        data["expiresAt"] = json!(now_ms() + OPEN_MS);
        t.on_text("terminal-open", &data, true);
        reply(&mut t);
        assert!(active().is_some());
        t.end(Reason::Disconnected, None);
        assert_eq!(t.drain().len(), 1);
        drop(t);
        assert!(active().is_none());
    }

    #[tokio::test]
    async fn idle_and_lifetime_limits_end_the_terminal() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("terminal.json"), r#"{"allow":true}"#).unwrap();
        // A shell of its own that prints nothing, and a session that never shows in the window, so the other test's
        // shared state is not touched.
        struct Silent;
        struct Nothing(#[allow(dead_code)] mpsc::Sender<Vec<u8>>);
        impl Pty for Nothing {
            fn write(&mut self, _: &[u8]) -> Result<(), String> { Ok(()) }
            fn resize(&mut self, _: u16, _: u16) -> Result<(), String> { Ok(()) }
        }
        impl Spawner for Silent {
            fn supported(&self) -> bool { true }
            fn spawn(&self, _: u16, _: u16, output: mpsc::Sender<Vec<u8>>) -> Result<Box<dyn Pty>, String> { Ok(Box::new(Nothing(output))) }
        }
        static SILENT: Silent = Silent;
        let mut t = Terminals::with(not_locked, || false, &SILENT, Some(dir.path().to_path_buf()), false);
        let start = |t: &mut Terminals, n: u8| {
            let (tx, output) = mpsc::channel(OUTPUT_QUEUE);
            let now = Instant::now();
            t.active = Some(Active { id: id(n), pty: SILENT.spawn(80, 24, tx).unwrap(), output, started: now, last_input: now,
                input: Bucket::new(INPUT_BYTES_PER_SECOND, INPUT_BURST_BYTES, now), ready: now, pending: None });
        };
        let ended = |msg: String| -> Value { serde_json::from_str(&msg).unwrap() };
        // Input keeps it open past the idle limit; without input it ends. A closed window channel (this session never
        // shows in the window) must not keep it from noticing.
        (t.idle, t.lifetime) = (Duration::from_millis(400), Duration::from_secs(30));
        start(&mut t, 1);
        assert!(tokio::time::timeout(Duration::from_millis(250), t.next()).await.is_err(), "still open");
        t.on_text("terminal-input", &json!({ "id": id(1), "data": "x" }), true);
        assert!(tokio::time::timeout(Duration::from_millis(250), t.next()).await.is_err(), "input kept it open");
        // The browser's automatic answers to the shell's queries are not activity.
        t.on_text("terminal-input", &json!({ "id": id(1), "data": "\u{1b}[12;5R", "auto": true }), true);
        let msg = ended(tokio::time::timeout(Duration::from_millis(300), t.next()).await.expect("an automatic answer doesn't keep it open"));
        assert_eq!((msg["id"].as_str(), msg["reason"].as_str()), (Some(id(1).as_str()), Some("idle")));
        // Typed input can't pass as an automatic answer.
        start(&mut t, 2);
        t.on_text("terminal-input", &json!({ "id": id(2), "data": "dir\r", "auto": true }), true);
        let msg = ended(tokio::time::timeout(Duration::from_secs(1), t.next()).await.expect("refused"));
        assert_eq!((msg["id"].as_str(), msg["reason"].as_str()), (Some(id(2).as_str()), Some("error")));
        assert!(vt_reply("\u{1b}[?1;0c") && vt_reply("\u{1b}[0n") && vt_reply("\u{1b}[>0;10;1c") && !vt_reply("\u{1b}[1;5Rx"));
        assert!(!vt_reply("x") && !vt_reply("\u{1b}[") && !vt_reply(&format!("\u{1b}[{}R", "1".repeat(40))));
        // Input does not keep it past its lifetime.
        (t.idle, t.lifetime) = (Duration::from_secs(30), Duration::from_millis(400));
        start(&mut t, 3);
        tokio::time::sleep(Duration::from_millis(200)).await;
        t.on_text("terminal-input", &json!({ "id": id(3), "data": "x" }), true);
        let msg = ended(tokio::time::timeout(Duration::from_secs(3), t.next()).await.expect("ends at its lifetime"));
        assert_eq!(msg["reason"], "lifetime");
        let fresh = Terminals::with(not_locked, || false, &SILENT, None, false);
        assert_eq!((fresh.idle, fresh.lifetime), (Duration::from_millis(IDLE_MS), Duration::from_millis(LIFETIME_MS)));
        // The lock and a withdrawn opt-in, found by the once-a-second check.
        (t.idle, t.lifetime) = (Duration::from_secs(30), Duration::from_secs(30));
        start(&mut t, 4);
        save_permission(Some(dir.path()), false).unwrap();
        let msg = ended(tokio::time::timeout(Duration::from_secs(3), t.next()).await.unwrap());
        assert_eq!(msg["reason"], "disabled");
        fs::write(dir.path().join("terminal.json"), r#"{"allow":true}"#).unwrap();
        let mut locked = Terminals::with(|| true, || false, &SILENT, Some(dir.path().to_path_buf()), false);
        start(&mut locked, 5);
        let msg = ended(tokio::time::timeout(Duration::from_secs(3), locked.next()).await.unwrap());
        assert_eq!(msg["reason"], "locked");
    }

    /// Runs `echo` through the real pseudoconsole: the only shell this test suite starts.
    #[cfg(windows)]
    #[tokio::test]
    async fn the_pseudoconsole_runs_a_command_and_reports_its_exit() {
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap().join("System32").join("cmd.exe");
        let (tx, mut rx) = mpsc::channel(OUTPUT_QUEUE);
        let pty = win::spawn_command(&system, "cmd.exe /d /c echo remote-terminal-smoke", 80, 24, tx).expect("a pseudoconsole");
        let mut seen = Vec::new();
        let collected = tokio::time::timeout(Duration::from_secs(20), async {
            while let Some(chunk) = rx.recv().await {
                seen.extend(chunk);
            }
        })
        .await;
        drop(pty);
        assert!(collected.is_ok(), "the output ended when the command exited");
        assert!(String::from_utf8_lossy(&seen).contains("remote-terminal-smoke"), "{}", String::from_utf8_lossy(&seen));
    }
}
