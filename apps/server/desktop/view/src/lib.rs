//! The Remote Server window, drawn natively with Kumo (kumo-native). Every server action runs the remote-server CLI
//! through [`Server`]; the app adds file dialogs, folders, the browser and a status it reads without Node. Calls run off the window thread through
//! [`Spawn`], so the same views run in the app and in tests with fixtures.
//!
//! The behavior follows the earlier web window step for step: status every 3 seconds, logs every 3 seconds while
//! the Logs page shows, diagnostics at start, settings saved together, and toasts for what happened.

pub mod fmt;
pub mod types;
mod view;

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
pub use types::*;

pub use remote_ui;
use remote_ui::kumo::node::Node;
use remote_ui::kumo_native::ui::{App, Ctl, Cx, Effect};
use remote_ui::Toast;

/// The app's side: `cli` with `{ args }` runs `remote-server <args> --json`; the others are the app's own file and
/// window actions, as `src/main.rs` dispatches them.
pub trait Server: Send + Sync + 'static {
    /// Run a command. It may block; the window calls it off its own thread.
    fn invoke(&self, cmd: &str, args: Value) -> Result<Value, String>;
    /// Seconds since 1970.
    fn now(&self) -> f64;
    /// This computer's offset from UTC in seconds at that time, for showing times.
    fn utc_offset(&self, unix: f64) -> f64;
    /// Windows words its startup setting differently.
    fn windows(&self) -> bool {
        cfg!(windows)
    }
}

/// Runs a job away from the window and delivers its message back.
pub trait Spawn: 'static {
    fn spawn(&self, job: Box<dyn FnOnce() -> Msg + Send>);
}

const POLL: Duration = Duration::from_secs(3);
const TELL_TIME: Duration = Duration::from_secs(4);
const FAIL_TIME: Duration = Duration::from_secs(8);
const COPIED_TIME: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Diagnostics,
    Logs,
    Database,
    Settings,
    Backups,
}

impl Page {
    pub fn parse(s: &str) -> Page {
        match s {
            "diagnostics" => Page::Diagnostics,
            "logs" => Page::Logs,
            "database" => Page::Database,
            "settings" => Page::Settings,
            "backups" => Page::Backups,
            _ => Page::Overview,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Starting,
    Stopping,
    Restarting,
    Restoring,
}

impl Power {
    pub fn label(self) -> &'static str {
        match self {
            Power::Starting => "Starting",
            Power::Stopping => "Stopping",
            Power::Restarting => "Restarting",
            Power::Restoring => "Restoring",
        }
    }
}

/// Each way to reach the server: value, choice, what it means, and the short name.
pub const MODES: [(&str, &str, &str, &str); 3] = [
    ("lan", "Other devices at home", "Devices on your home network. Browsers warn once about its certificate.", "Your home network"),
    (
        "proxy",
        "Anywhere, with my own web address",
        "For an address you set up yourself with Tailscale, Cloudflare Tunnel or a reverse proxy.",
        "Your web address",
    ),
    ("local", "Only this computer", "Nothing else can reach it.", "This computer only"),
];

/// Said before Windows asks to change its firewall.
pub const FIREWALL_NOTE: &str = "Windows asks once to let your other devices reach this computer. Choose Yes.";

pub fn mode_short(mode: &str) -> &'static str {
    MODES.iter().find(|m| m.0 == mode).map_or("", |m| m.3)
}

/// What an answer belongs to.
#[derive(Clone, Debug)]
pub enum Op {
    Status,
    Recovery,
    Config,
    Backups,
    Logs,
    Checks,
    Act(Power, &'static str, &'static str),
    Setup,
    Fix(Check, Vec<Check>),
    Db,
    DbRun(&'static str),
    Schedule(String),
    SaveSettings,
    BackupCreate,
    Restore(String),
    ExportBackup,
    ExportDiagnostics,
    SaveLogs,
    OpenDatabase,
    /// Opening something: only a failure is said, with this title.
    Open(&'static str),
    Ignore,
}

#[derive(Clone, Debug)]
pub enum Msg {
    None,
    Start,
    Tick,
    /// The window came back from the notification area.
    Shown,
    Retry,
    AddressSeen,
    Reply(Op, Result<Value, String>),
    Go(Page),
    Back,
    Minimize,
    Maximize,
    Close,
    CloseToast(u64),
    ToastTick,
    Copy(String, String),
    CopyReset(String),
    StartServer,
    StopAsk,
    StopConfirm,
    StopCancel,
    RestartServer,
    OpenDashboard(String),
    SetupMode(String),
    SetupUrl(String),
    SetupAtSignIn,
    SetupGo,
    SetupDone,
    RunChecks,
    FixAsk(Vec<Check>),
    FixConfirm,
    FixCancel,
    ExportDiagnostics,
    LogQuery(String),
    LogLevel(&'static str),
    ExportLogs,
    OpenConsole,
    DbCheck,
    DbCompact,
    DbShow,
    DbOpen,
    BackupCreate,
    RestoreAsk(Option<String>, String),
    RestoreConfirm,
    RestoreCancel,
    ExportBackup(String),
    OpenBackupsFolder,
    Daily,
    Keep(&'static str),
    CustomInput(String),
    CustomBlur,
    DraftMode(&'static str),
    DraftPort(String),
    DraftUrl(String),
    DraftLan(String),
    DraftDiscovery,
    DraftAtSignIn,
    DraftMinimized,
    DraftKeep,
    Discard,
    SaveSettings,
    OpenDataFolder,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub mode: String,
    pub port: String,
    pub public_url: String,
    pub lan_address: String,
    pub discovery: bool,
    pub at_sign_in: bool,
    pub minimized: bool,
    pub keep: bool,
}

impl Draft {
    pub fn of(s: &Settings) -> Draft {
        Draft {
            mode: s.mode.clone(),
            port: s.port.to_string(),
            public_url: s.public_url.clone(),
            lan_address: s.lan_address.clone(),
            discovery: s.discovery,
            at_sign_in: s.startup.at_sign_in,
            minimized: s.startup.minimized,
            keep: s.startup.keep_running_when_closed,
        }
    }
}

#[derive(Default)]
pub struct SetupState {
    /// The choice made, or empty for the default (see [`ServerView::setup_mode`]).
    pub mode: String,
    /// Start with Windows is on unless switched off.
    pub manual_start: bool,
    pub url: String,
    pub error: String,
    pub working: bool,
    pub result: Option<SetupResult>,
}

#[derive(Default)]
pub struct DbState {
    pub db: Option<DbInfo>,
    pub missing: String,
    pub busy: Option<&'static str>,
}

#[derive(Default)]
pub struct BackupState {
    pub creating: bool,
    /// A backup id, or None for a file picked after confirming; and how the dialog names it.
    pub restoring: Option<(Option<String>, String)>,
    pub keep: String,
    pub custom: String,
    pub custom_error: String,
    pub keep_days: u32,
    pending_schedules: usize,
}

impl BackupState {
    fn reset_retention(&mut self, days: u32) {
        self.keep_days = days;
        self.keep = if [7, 14, 30].contains(&days) { days.to_string() } else { "custom".into() };
        self.custom = days.to_string();
        self.custom_error.clear();
    }
}

#[derive(Default)]
pub struct SettingsState {
    pub draft: Draft,
    pub saved: Draft,
    pub port_error: String,
    pub url_error: String,
    pub saving: bool,
    reset_on_config: bool,
}

pub struct ServerView {
    server: Arc<dyn Server>,
    spawn: Box<dyn Spawn>,
    pub page: Page,
    history: Vec<Page>,
    pub status: Option<Status>,
    pub config: Option<ConfigInfo>,
    pub load_error: String,
    pub power: Option<Power>,
    pub checks: Option<Vec<Check>>,
    pub checked_at: Option<f64>,
    pub checking: bool,
    pub backups: Vec<Backup>,
    pub logs: Vec<LogEntry>,
    pub restart_needed: bool,
    pub stop_open: bool,
    pub recovery: Recovery,
    /// The 3-second timer is stopped while the window is hidden.
    paused: bool,
    pub setup: SetupState,
    pub fixing: Option<String>,
    pub confirm: Option<Vec<Check>>,
    pub log_query: String,
    pub log_level: &'static str,
    pub db: DbState,
    pub bk: BackupState,
    pub st: SettingsState,
    pub copied: Option<String>,
    pub toasts: Vec<Toast>,
    next_toast: u64,
    pub maximized: bool,
    on_close: Option<CloseHook>,
}

/// Decides what the window's close button does: true closes, false keeps it (it may hide instead).
pub type CloseHook = Box<dyn FnMut(&mut Ctl<Msg>) -> bool>;

/// What a proxy address must look like: https, the address only (no path or query), as the web window's `new URL` check.
pub fn url_error(v: &str) -> String {
    const ONLY: &str = "Enter only the address, starting with https://.";
    const ENTER: &str = "Enter the address, such as https://remote.example.com.";
    let Ok(url) = url::Url::parse(v.trim()) else { return ENTER.into() };
    if url.scheme() == "https" && matches!(url.path(), "" | "/") && url.query().unwrap_or_default().is_empty() {
        String::new()
    } else {
        ONLY.into()
    }
}

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, serde_json::Error> {
    serde_json::from_value(v)
}

impl ServerView {
    /// A window over `server`. Send [`Msg::Start`] once: it reads everything and starts the timers.
    pub fn new(server: Arc<dyn Server>, spawn: Box<dyn Spawn>) -> Self {
        ServerView {
            server,
            spawn,
            page: Page::Overview,
            history: vec![],
            status: None,
            config: None,
            load_error: String::new(),
            power: None,
            checks: None,
            checked_at: None,
            checking: false,
            backups: vec![],
            logs: vec![],
            restart_needed: false,
            stop_open: false,
            recovery: Recovery::default(),
            paused: false,
            setup: SetupState::default(),
            fixing: None,
            confirm: None,
            log_query: String::new(),
            log_level: "all",
            db: DbState::default(),
            bk: BackupState { keep: "14".into(), custom: "14".into(), ..Default::default() },
            st: SettingsState::default(),
            copied: None,
            toasts: vec![],
            next_toast: 0,
            maximized: false,
            on_close: None,
        }
    }

    /// What closing does. Without a hook the window closes.
    pub fn on_close(mut self, hook: impl FnMut(&mut Ctl<Msg>) -> bool + 'static) -> Self {
        self.on_close = Some(Box::new(hook));
        self
    }

    /// Opens on a page, as the web window did from its address (tests and the tray's links).
    pub fn with_page(mut self, page: Page) -> Self {
        self.page = page;
        self
    }

    pub fn running(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.state == "running")
    }

    pub fn busy(&self) -> bool {
        self.power.is_some() || self.status.as_ref().is_some_and(|s| s.state == "starting")
    }

    /// Local wall-clock seconds for a UTC time.
    pub fn local(&self, unix: f64) -> f64 {
        unix + self.server.utc_offset(unix)
    }

    pub fn now_local(&self) -> f64 {
        self.local(self.server.now())
    }

    pub fn day(&self, iso: &str) -> String {
        fmt::parse_iso(iso).map_or_else(String::new, |t| fmt::day(self.local(t), self.now_local()))
    }

    pub fn windows(&self) -> bool {
        self.server.windows()
    }

    /// The first run's choice: the home network when this computer is on one.
    pub fn setup_mode(&self) -> &str {
        match &self.setup.mode {
            m if !m.is_empty() => m,
            _ if self.config.as_ref().is_some_and(|c| c.primary_address.is_some()) => "lan",
            _ => "local",
        }
    }

    pub fn dirty(&self) -> bool {
        self.st.draft != self.st.saved
    }

    // ------------------------------------------------------------ calls

    fn job(&self, f: impl FnOnce(&dyn Server) -> Msg + Send + 'static) {
        let server = self.server.clone();
        self.spawn.spawn(Box::new(move || f(&*server)));
    }

    fn call(&self, op: Op, cmd: &'static str, args: Value) {
        self.job(move |s| Msg::Reply(op, s.invoke(cmd, args)));
    }

    fn cli(&self, op: Op, args: &[&str]) {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        self.job(move |s| Msg::Reply(op, s.invoke("cli", json!({ "args": args }))));
    }

    fn cli_owned(&self, op: Op, args: Vec<String>) {
        self.job(move |s| Msg::Reply(op, s.invoke("cli", json!({ "args": args }))));
    }

    fn tell(&mut self, title: impl Into<String>, description: Option<String>) {
        self.next_toast += 1;
        self.toasts.push(Toast { id: self.next_toast, title: title.into(), description, error: false, until: Some(Instant::now() + TELL_TIME) });
    }

    fn fail(&mut self, title: impl Into<String>, error: impl Into<String>) {
        self.next_toast += 1;
        self.toasts.push(Toast { id: self.next_toast, title: title.into(), description: Some(error.into()), error: true, until: Some(Instant::now() + FAIL_TIME) });
    }

    fn refresh_status(&self) {
        self.call(Op::Recovery, "recovery_status", json!({}));
        self.call(Op::Status, "status", json!({}));
    }
    fn refresh_config(&self) {
        self.cli(Op::Config, &["config", "get"]);
    }
    fn refresh_backups(&self) {
        self.cli(Op::Backups, &["backup", "list"]);
    }
    fn refresh_logs(&self) {
        self.cli(Op::Logs, &["logs", "500"]);
    }
    fn run_checks(&mut self) {
        self.checking = true;
        self.cli(Op::Checks, &["diagnose"]);
    }
    fn load_db(&self) {
        self.cli(Op::Db, &["db"]);
    }

    fn start(&mut self, ctl: &mut Ctl<Msg>) {
        self.refresh_status();
        self.refresh_config();
        self.refresh_backups();
        self.refresh_logs();
        self.run_checks();
        if self.page == Page::Database {
            self.load_db();
        }
        ctl.after(POLL, Msg::Tick);
    }

    fn act(&mut self, kind: Power, args: &[&str], done: &'static str, failed: &'static str) {
        self.power = Some(kind);
        self.cli(Op::Act(kind, done, failed), args);
    }

    fn go(&mut self, next: Page) {
        self.history.push(self.page);
        self.show(next);
    }

    fn show(&mut self, next: Page) {
        let before = self.page;
        self.page = next;
        // Each page starts fresh, as the web window remounted it.
        if next != before {
            self.log_query.clear();
            self.log_level = "all";
            self.confirm = None;
            self.bk.restoring = None;
            self.bk.creating = false;
            if next == Page::Backups {
                if let Some(c) = &self.config {
                    self.bk.reset_retention(c.settings.backups.keep_days);
                }
            }
            self.st.draft = self.st.saved.clone();
            self.clear_errors();
        }
        if next == Page::Database && before != Page::Database {
            self.db = DbState::default();
            self.load_db();
        }
        if next == Page::Logs && before != Page::Logs {
            self.refresh_logs();
        }
    }

    fn set_config(&mut self, c: ConfigInfo) {
        let changed = self.config.as_ref().map(|o| &o.settings) != Some(&c.settings);
        self.call(Op::Ignore, "set_keep_running", json!({ "on": c.settings.startup.keep_running_when_closed }));
        if changed || self.st.reset_on_config {
            self.st.reset_on_config = false;
            self.st.saved = Draft::of(&c.settings);
            self.st.draft = self.st.saved.clone();
        }
        if self.config.as_ref().is_none_or(|o| o.settings.backups.keep_days != c.settings.backups.keep_days) {
            self.bk.reset_retention(c.settings.backups.keep_days);
        }
        self.config = Some(c);
    }

    fn save_schedule(&mut self, pairs: Vec<(&str, String)>, message: String) {
        let mut args = vec!["config".to_string(), "set".into()];
        for (k, v) in pairs {
            args.push(k.into());
            args.push(v);
        }
        self.bk.pending_schedules += 1;
        self.cli_owned(Op::Schedule(message), args);
    }

    fn save_settings(&mut self) {
        let d = self.st.draft.clone();
        let saved = self.st.saved.clone();
        self.st.port_error.clear();
        self.st.url_error.clear();
        let port = d.port.trim().parse::<u32>().ok().filter(|p| (1..=65535).contains(p) && d.port.trim() == p.to_string());
        if port.is_none() {
            self.st.port_error = "Enter a port from 1 to 65535.".into();
        }
        if d.mode == "proxy" {
            self.st.url_error = url_error(&d.public_url);
        }
        if !self.st.port_error.is_empty() || !self.st.url_error.is_empty() {
            return;
        }
        let port = port.unwrap_or_default();
        // Order matters: a mode switch resets the address, discovery and proxy trust, so later pairs override it.
        let mut args = vec!["config".to_string(), "set".into()];
        let mut pair = |k: &str, v: String| {
            args.push(k.into());
            args.push(v);
        };
        if d.mode == "proxy" {
            pair("publicUrl", d.public_url.trim().into());
        }
        if d.mode != saved.mode {
            pair("mode", d.mode.clone());
        }
        // Empty is automatic, which a mode switch already sets.
        if d.mode == "lan" && d.lan_address != saved.lan_address && !(d.mode != saved.mode && d.lan_address.is_empty()) {
            pair("lanAddress", d.lan_address.clone());
        }
        pair("port", port.to_string());
        if d.mode == "lan" {
            pair("discovery", d.discovery.to_string());
        }
        pair("startup.atSignIn", d.at_sign_in.to_string());
        pair("startup.minimized", d.minimized.to_string());
        pair("startup.keepRunningWhenClosed", d.keep.to_string());
        self.st.saving = true;
        self.cli_owned(Op::SaveSettings, args);
    }

    fn fix_next(&mut self, mut list: Vec<Check>) {
        if list.is_empty() {
            self.fixing = None;
            self.refresh_status();
            self.refresh_backups();
            self.run_checks();
            return;
        }
        let c = list.remove(0);
        let id = c.fix.as_ref().map(|f| f.id.clone()).unwrap_or_default();
        self.fixing = Some(id.clone());
        self.cli_owned(Op::Fix(c, list), vec!["fix".into(), id, "--yes".into()]);
    }

    fn reply(&mut self, op: Op, r: Result<Value, String>, ctl: &mut Ctl<Msg>) {
        match op {
            Op::Ignore => {}
            Op::Status => match r {
                Ok(v) => match parse(v) {
                    Ok(s) => self.status = Some(s),
                    Err(e) => self.load_error = e.to_string(),
                },
                Err(e) => self.load_error = e,
            },
            Op::Recovery => {
                if let Ok(Ok(rec)) = r.map(parse::<Recovery>) {
                    self.recovery = rec;
                }
            }
            Op::Config => match r {
                Ok(v) => match parse(v) {
                    Ok(c) => self.set_config(c),
                    Err(e) => self.load_error = e.to_string(),
                },
                Err(e) => self.load_error = e,
            },
            Op::Backups => {
                if let Ok(v) = r {
                    self.backups = serde_json::from_value(v["backups"].clone()).unwrap_or_default();
                }
            }
            Op::Logs => {
                if let Ok(v) = r {
                    self.logs = serde_json::from_value(v["entries"].clone()).unwrap_or_default();
                }
            }
            Op::Checks => {
                self.checking = false;
                match r {
                    Ok(v) => {
                        self.checks = Some(serde_json::from_value(v["checks"].clone()).unwrap_or_default());
                        self.checked_at = Some(self.server.now());
                    }
                    Err(e) => self.fail("Diagnostics didn't run", e),
                }
            }
            Op::Act(kind, done, failed) => {
                match r {
                    Ok(_) => {
                        self.tell(done, None);
                        if kind != Power::Stopping {
                            self.restart_needed = false;
                        }
                    }
                    Err(e) => self.fail(failed, e),
                }
                self.power = None;
                self.refresh_status();
                self.refresh_logs();
            }
            Op::Setup => {
                self.setup.working = false;
                match r {
                    Ok(v) => {
                        self.setup.result = Some(parse(v).unwrap_or_default());
                        self.run_checks();
                    }
                    Err(e) => self.fail("Remote Server didn't start", e),
                }
            }
            Op::Fix(c, rest) => {
                match r {
                    Ok(v) => self.tell(c.title.clone(), v["message"].as_str().map(String::from)),
                    Err(e) => self.fail(format!("{} wasn't fixed", c.title), e),
                }
                self.fix_next(rest);
            }
            Op::Db => match r {
                Ok(v) => self.db.db = parse(v).ok(),
                Err(e) => self.db.missing = e,
            },
            Op::DbRun(kind) => {
                match (kind, r) {
                    ("check", Ok(_)) => self.tell("No problems found", None),
                    ("check", Err(e)) => self.fail("The check found a problem", e),
                    (_, Ok(v)) => {
                        let (b, a) = (v["before"].as_f64().unwrap_or(0.0), v["after"].as_f64().unwrap_or(0.0));
                        self.tell("Database compacted", Some(format!("{} to {}", fmt::size(b), fmt::size(a))));
                    }
                    (_, Err(e)) => self.fail("The database wasn't compacted", e),
                }
                self.db.busy = None;
                self.load_db();
            }
            Op::Schedule(message) => {
                self.bk.pending_schedules -= 1;
                match r {
                    Ok(_) => self.tell(message, None),
                    Err(e) => self.fail("The schedule wasn't saved", e),
                }
                self.refresh_backups();
                self.refresh_config();
                self.refresh_status();
            }
            Op::SaveSettings => {
                self.st.saving = false;
                match r {
                    Ok(v) => {
                        let restart = v["restartNeeded"].as_bool() == Some(true);
                        self.st.reset_on_config = true;
                        self.tell("Settings saved", restart.then(|| "Restart the server to use the new network settings.".to_string()));
                        self.refresh_config();
                        self.refresh_status();
                        if restart {
                            self.restart_needed = true;
                        }
                    }
                    Err(e) => self.fail("Settings weren't saved", e),
                }
            }
            Op::BackupCreate => {
                self.bk.creating = false;
                match r {
                    Ok(v) => {
                        let size = v["backup"]["size"].as_f64().unwrap_or(0.0);
                        self.tell("Backup created", Some(format!("{}. It holds passwords and keys, so keep copies private.", fmt::size(size))));
                    }
                    Err(e) => self.fail("The backup wasn't created", e),
                }
                self.refresh_backups();
                self.refresh_config();
                self.refresh_status();
            }
            Op::Restore(label) => {
                match r {
                    Ok(Value::Null) => {}
                    Ok(v) => {
                        let before = !v["before"].is_null();
                        self.tell(format!("Restored {label}"), before.then(|| "The data from before is saved as a Before restore backup.".to_string()));
                    }
                    Err(e) => self.fail("The backup wasn't restored", e),
                }
                self.power = None;
                self.refresh_backups();
                self.refresh_config();
                self.refresh_status();
            }
            Op::ExportBackup => match r {
                Ok(Value::Null) => {}
                Ok(_) => self.tell("Backup exported", Some("It holds passwords and keys, so keep it private.".into())),
                Err(e) => self.fail("The backup wasn't exported", e),
            },
            Op::ExportDiagnostics => match r {
                Ok(Value::Null) => {}
                Ok(_) => self.tell("Diagnostics exported", Some("Passwords, keys and sessions are left out.".into())),
                Err(e) => self.fail("Diagnostics weren't exported", e),
            },
            Op::SaveLogs => match r {
                Ok(Value::Null) => {}
                Ok(_) => self.tell("Logs exported", None),
                Err(e) => self.fail("Logs weren't exported", e),
            },
            Op::OpenDatabase => match r {
                Ok(v) if v.as_str() == Some("open-with") => {
                    self.tell("Choose an app", Some("No app opens .sqlite files yet. Pick one, such as DB Browser for SQLite.".into()))
                }
                Ok(_) => {}
                Err(e) => self.fail("The file didn't open", e),
            },
            Op::Open(title) => {
                if let Err(e) = r {
                    self.fail(title, e);
                }
            }
        }
        let _ = ctl;
    }

    fn handle(&mut self, msg: Msg, ctl: &mut Ctl<Msg>) {
        match msg {
            Msg::None => {}
            Msg::Start => self.start(ctl),
            Msg::Tick if !ctl.is_visible() => self.paused = true,
            Msg::Shown => {
                if std::mem::take(&mut self.paused) {
                    self.handle(Msg::Tick, ctl);
                }
            }
            Msg::Retry => {
                self.call(Op::Ignore, "retry", json!({}));
                self.recovery = Recovery { problem: None, retrying: true };
            }
            Msg::AddressSeen => {
                if let Some(s) = &mut self.status {
                    s.address_changed_from = None;
                }
                self.cli(Op::Ignore, &["address", "seen"]);
            }
            Msg::Tick => {
                self.refresh_status();
                if self.page == Page::Logs {
                    self.refresh_logs();
                }
                ctl.after(POLL, Msg::Tick);
            }
            Msg::Reply(op, r) => self.reply(op, r, ctl),
            Msg::Go(p) => self.go(p),
            Msg::Back => match self.history.pop() {
                Some(p) => self.show(p),
                None => self.show(Page::Overview),
            },
            Msg::Minimize => ctl.effect(Effect::Minimize),
            Msg::Maximize => ctl.effect(Effect::ToggleMaximize),
            Msg::Close => ctl.effect(Effect::Close),
            Msg::CloseToast(id) => self.toasts.retain(|t| t.id != id),
            Msg::ToastTick => {
                let now = Instant::now();
                self.toasts.retain(|t| t.until.is_none_or(|u| u > now));
            }
            Msg::Copy(key, text) => {
                ctl.copy(text);
                self.copied = Some(key.clone());
                ctl.after(COPIED_TIME, Msg::CopyReset(key));
            }
            Msg::CopyReset(key) => {
                if self.copied.as_deref() == Some(key.as_str()) {
                    self.copied = None;
                }
            }
            Msg::StartServer => self.act(Power::Starting, &["start"], "Server started", "The server didn't start"),
            Msg::StopAsk => {
                if self.status.as_ref().is_some_and(|s| s.connected > 0) {
                    self.stop_open = true;
                } else {
                    self.act(Power::Stopping, &["stop"], "Server stopped", "The server didn't stop");
                }
            }
            Msg::StopConfirm => {
                self.stop_open = false;
                self.act(Power::Stopping, &["stop"], "Server stopped", "The server didn't stop");
            }
            Msg::StopCancel => self.stop_open = false,
            Msg::RestartServer => {
                let mut args = vec!["restart"];
                if self.st.saved.mode == "lan" {
                    args.push("--firewall");
                }
                self.act(Power::Restarting, &args, "Server restarted", "The server didn't restart");
            }
            Msg::OpenDashboard(url) => self.call(Op::Open("The dashboard didn't open"), "open_url", json!({ "url": url })),
            Msg::SetupMode(m) => {
                ctl.focus(Some(&format!("setup-mode-{m}")));
                self.setup.mode = m;
                self.setup.error.clear();
            }
            Msg::SetupUrl(u) => {
                self.setup.url = u;
                self.setup.error.clear();
            }
            Msg::SetupAtSignIn => self.setup.manual_start = !self.setup.manual_start,
            Msg::SetupGo => {
                if self.setup.working {
                    return;
                }
                let mode = self.setup_mode().to_string();
                if mode == "proxy" {
                    self.setup.error = url_error(&self.setup.url);
                    if !self.setup.error.is_empty() {
                        return;
                    }
                }
                self.setup.working = true;
                let sign_in = if self.setup.manual_start { "off" } else { "on" };
                let mut args: Vec<String> = ["setup", "--mode", &mode, "--start", "--at-sign-in", sign_in].map(String::from).into();
                if mode == "lan" {
                    args.push("--firewall".into());
                }
                if mode == "proxy" {
                    args.push("--public-url".into());
                    args.push(self.setup.url.trim().into());
                }
                self.cli_owned(Op::Setup, args);
            }
            Msg::SetupDone => {
                self.refresh_config();
                self.refresh_status();
            }
            Msg::RunChecks => {
                if !self.checking {
                    self.run_checks();
                }
            }
            Msg::FixAsk(list) => {
                if list.iter().any(|c| c.fix.as_ref().is_some_and(|f| f.needs_confirmation || f.needs_admin)) {
                    self.confirm = Some(list);
                } else {
                    self.fix_next(list);
                }
            }
            Msg::FixConfirm => {
                if let Some(list) = self.confirm.take() {
                    self.fix_next(list);
                }
            }
            Msg::FixCancel => self.confirm = None,
            Msg::ExportDiagnostics => self.call(Op::ExportDiagnostics, "export_diagnostics", json!({})),
            Msg::LogQuery(q) => self.log_query = q,
            Msg::LogLevel(l) => {
                self.log_level = l;
                ctl.focus(Some(&format!("log-level-{l}")));
            }
            Msg::ExportLogs => {
                let mut text: String = self.logs.iter().map(|l| format!("{} {} {}", l.at, l.level.to_uppercase(), l.text)).collect::<Vec<_>>().join("\n");
                text.push('\n');
                self.call(Op::SaveLogs, "save_logs", json!({ "text": text }));
            }
            Msg::OpenConsole => self.call(Op::Open("The console didn't open"), "open_console", json!({})),
            Msg::DbCheck | Msg::DbCompact => {
                if self.db.busy.is_some() || self.db.db.is_none() {
                    return;
                }
                let kind = if matches!(msg, Msg::DbCheck) { "check" } else { "compact" };
                self.db.busy = Some(kind);
                self.cli(Op::DbRun(kind), &["db", kind]);
            }
            Msg::DbShow => self.call(Op::Open("The folder didn't open"), "show_database", json!({})),
            Msg::DbOpen => self.call(Op::OpenDatabase, "open_database", json!({})),
            Msg::BackupCreate => {
                if !self.bk.creating {
                    self.bk.creating = true;
                    self.cli(Op::BackupCreate, &["backup", "create"]);
                }
            }
            Msg::RestoreAsk(source, label) => self.bk.restoring = Some((source, label)),
            Msg::RestoreCancel => self.bk.restoring = None,
            Msg::RestoreConfirm => {
                let Some((source, label)) = self.bk.restoring.take() else { return };
                self.power = Some(Power::Restoring);
                match source {
                    Some(id) => self.cli_owned(Op::Restore(label), vec!["backup".into(), "restore".into(), id, "--yes".into()]),
                    None => self.call(Op::Restore(label), "restore_backup_file", json!({})),
                }
            }
            Msg::ExportBackup(id) => self.call(Op::ExportBackup, "export_backup", json!({ "id": id })),
            Msg::OpenBackupsFolder => self.call(Op::Open("The folder didn't open"), "open_backups_folder", json!({})),
            Msg::Daily => {
                let on = !self.config.as_ref().is_some_and(|c| c.settings.backups.daily);
                self.save_schedule(vec![("backups.daily", on.to_string())], if on { "Daily backups on".into() } else { "Daily backups off".into() });
            }
            Msg::Keep(v) => {
                ctl.focus(Some(&format!("keep-{v}")));
                self.bk.keep = v.into();
                if v != "custom" {
                    self.save_schedule(vec![("backups.keepDays", v.to_string())], format!("Automatic backups are kept for {v} days"));
                }
            }
            Msg::CustomInput(v) => {
                self.bk.custom = v;
                self.bk.custom_error.clear();
            }
            Msg::CustomBlur => {
                // Enter submits the field and moving away can immediately submit it again.
                if self.bk.pending_schedules != 0 {
                    return;
                }
                let n = self.bk.custom.trim().parse::<u32>().ok().filter(|n| (1..=365).contains(n) && self.bk.custom.trim() == n.to_string());
                match n {
                    None => self.bk.custom_error = "Enter 1 to 365 days.".into(),
                    Some(n) if n != self.bk.keep_days => self.save_schedule(vec![("backups.keepDays", n.to_string())], format!("Automatic backups are kept for {n} days")),
                    Some(_) => {}
                }
            }
            Msg::DraftMode(m) => {
                ctl.focus(Some(&format!("mode-{m}")));
                self.st.draft.mode = m.into();
                self.clear_errors();
            }
            Msg::DraftPort(v) => {
                self.st.draft.port = v;
                self.clear_errors();
            }
            Msg::DraftUrl(v) => {
                self.st.draft.public_url = v;
                self.clear_errors();
            }
            Msg::DraftLan(v) => {
                ctl.focus(Some(&format!("lan-{v}")));
                self.st.draft.lan_address = v;
                self.clear_errors();
            }
            Msg::DraftDiscovery => {
                self.st.draft.discovery = !self.st.draft.discovery;
                self.clear_errors();
            }
            Msg::DraftAtSignIn => {
                self.st.draft.at_sign_in = !self.st.draft.at_sign_in;
                self.clear_errors();
            }
            Msg::DraftMinimized => {
                self.st.draft.minimized = !self.st.draft.minimized;
                self.clear_errors();
            }
            Msg::DraftKeep => {
                self.st.draft.keep = !self.st.draft.keep;
                self.clear_errors();
            }
            Msg::Discard => {
                self.st.draft = self.st.saved.clone();
                self.clear_errors();
            }
            Msg::SaveSettings => {
                if self.dirty() && !self.st.saving {
                    self.save_settings();
                }
            }
            Msg::OpenDataFolder => self.call(Op::Open("The folder didn't open"), "open_data_folder", json!({})),
        }
    }

    fn clear_errors(&mut self) {
        self.st.port_error.clear();
        self.st.url_error.clear();
    }
}

impl App for ServerView {
    type Msg = Msg;

    fn view(&self, cx: &mut Cx<Msg>) -> Node {
        view::root(self, cx)
    }

    fn update(&mut self, msg: Msg, ctl: &mut Ctl<Msg>) {
        self.maximized = ctl.is_maximized();
        let previous_toast = self.next_toast;
        self.handle(msg, ctl);
        for next in self.toasts.iter().rev().take_while(|t| t.id > previous_toast).filter_map(|t| t.until) {
            ctl.after(next.saturating_duration_since(Instant::now()), Msg::ToastTick);
        }
    }

    fn close_requested(&mut self, ctl: &mut Ctl<Msg>) -> bool {
        self.on_close.as_mut().is_none_or(|hook| hook(ctl))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_addresses_are_https_and_the_address_only() {
        assert_eq!(url_error("https://remote.example.com"), "");
        assert_eq!(url_error("https://remote.example.com/"), "");
        assert_eq!(url_error(" https://remote.example.com:8443 "), "");
        assert_eq!(url_error("http://remote.example.com"), "Enter only the address, starting with https://.");
        assert_eq!(url_error("https://remote.example.com/app"), "Enter only the address, starting with https://.");
        assert_eq!(url_error("https://remote.example.com/?x=1"), "Enter only the address, starting with https://.");
        assert_eq!(url_error("remote"), "Enter the address, such as https://remote.example.com.");
        assert_eq!(url_error("https://"), "Enter the address, such as https://remote.example.com.");
        assert_eq!(url_error("https://remote.example.com#top"), "");
        assert_eq!(url_error("https://[::1]:8443/"), "");
        assert_eq!(url_error("https://remote.example.com/app/../?"), "");
        for invalid in ["https://remote:65536", "https://remote:abc", "https://[::1", "https://[invalid]"] {
            assert_eq!(url_error(invalid), "Enter the address, such as https://remote.example.com.");
        }
    }
}
