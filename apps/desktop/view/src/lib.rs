//! The Remote Host window, drawn natively with Kumo (kumo-native). It holds what the window shows and does; the
//! host's commands sit behind [`Host`], called off the window thread through [`Spawn`], so the same views run in
//! the app and in tests with fixtures.
//!
//! The behavior follows the earlier web window step for step: status every second, the consent prompt every half
//! second, an update check every 30 minutes, a draft of settings saved together, and toasts for what happened.

pub mod notes;
pub mod types;
mod view;

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
pub use types::*;

pub use remote_ui;
use remote_ui::kumo_native::ui::{App, Ctl, Cx, Effect};
use remote_ui::kumo::node::Node;
use remote_ui::Toast;

/// The host's side: its commands by name with JSON arguments and answers, as `src/main.rs` dispatches them.
pub trait Host: Send + Sync + 'static {
    /// Run a command. It may block; the window calls it off its own thread.
    fn invoke(&self, cmd: &str, args: Value) -> Result<Value, String>;
    /// This app's version.
    fn version(&self) -> String;
    /// The local wall clock: hour (0-23) and minute.
    fn clock(&self) -> (u32, u32);
    /// Seconds since 1970.
    fn unix_time(&self) -> f64;
    /// How long a busy spinner stays up at least, so it can be seen.
    fn min_busy(&self) -> Duration {
        Duration::from_millis(600)
    }
}

/// Runs a job away from the window and delivers its message back.
pub trait Spawn: 'static {
    fn spawn(&self, job: Box<dyn FnOnce() -> Msg + Send>);
}

/// Keep in step with NAME_LIMIT in src/main.rs.
pub const NAME_LIMIT: usize = 60;
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
const TOAST_TIME: Duration = Duration::from_secs(5);

pub const LEVELS: [(&str, &str, &str); 3] = [
    ("view", "View only", "People can watch the screen. No keyboard, mouse, file changes, terminal or power actions."),
    ("control", "Control", "Keyboard, mouse, clipboard and files as allowed in Settings. No administrator windows or terminal."),
    ("administrative", "Administrative", "Also administrator windows, Ctrl+Alt+Del and the remote terminal, when allowed in Settings."),
];

pub fn level_label(level: &str) -> &'static str {
    LEVELS.iter().find(|l| l.0 == level).map_or("Control", |l| l.1)
}
pub fn level_hint(level: &str) -> &'static str {
    LEVELS.iter().find(|l| l.0 == level).map_or("", |l| l.2)
}
fn level_rank(level: &str) -> usize {
    LEVELS.iter().position(|l| l.0 == level).unwrap_or(1)
}

pub const POWER_ACTIONS: [(&str, &str); 3] = [("restart", "Allow restart"), ("sleep", "Allow sleep"), ("shutdown", "Allow shut down")];
pub const TRANSFER_ROWS: [(&str, &str); 4] = [
    ("clipboardIn", "Let viewers change the clipboard"),
    ("clipboardOut", "Let viewers read the clipboard"),
    ("filesOut", "Let the dashboard browse and download files"),
    ("filesIn", "Let the dashboard add and change files"),
];
pub const SETUP_STEPS: [&str; 5] = ["Set up Remote Host", "Choose permissions", "Virtual display driver", "Pair with a dashboard", "Setup complete"];
pub const SETUP_PERMISSIONS: [(&str, &str); 6] = [
    ("terminal", "Remote terminal"),
    ("clipboard", "Clipboard sharing"),
    ("files", "Dashboard file manager"),
    ("power", "Remote power controls"),
    ("wake", "Wake on LAN"),
    ("displays", "Virtual displays"),
];
pub const TERMINAL_HINT: &str = "The dashboard owner can run commands as your Windows account.";

fn preset(name: &str) -> &'static [&'static str] {
    match name {
        "full" => &["terminal", "clipboard", "files", "power", "wake", "displays"],
        "balanced" => &["clipboard", "files", "wake"],
        _ => &[],
    }
}

pub fn channel_label(c: &str) -> &'static str {
    match c {
        "stable" => "Stable",
        "dev" => "Dev",
        _ => "Development",
    }
}

/// What a background call was for, so its answer lands in the right place.
#[derive(Clone, Debug)]
pub enum Op {
    /// A status read; dropped when a save started since (`version` is older).
    Status(u64),
    /// The first status read: a failure is reported.
    FirstStatus,
    /// A command that answers with the status, with its busy state and failure notice.
    Act { kind: Busy, failure: String, success: Option<String> },
    Lock,
    Unlock,
    Power { stopping: bool },
    Unpair,
    Export,
    EndParticipant(String),
    EndTerminal,
    SettingsTab(bool, u64),
    SettingsRequest,
    PairLink,
    Transfer(u64),
    Save,
    UpdateCheck { id: u64, manual: bool },
    Install,
    OpenRelease,
    PairCheck,
    Pair,
    EditDevice,
    Consent,
    ConsentAnswer,
    VdPolicy,
    VdSet,
    Driver,
    DriverChange { installed: bool },
    DriverRestart,
    SetupAdvance(usize),
    LevelNotice { allow: bool },
    LevelOffer { apply: bool },
    LevelChange { raising: bool },
    LevelDriver,
    LevelLock,
    LevelRemoveDriver,
    Checks,
    Fix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Power,
    Pair,
    Unpair,
    Export,
    Lock,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Send once when the window opens: the first reads and the timers.
    Start,
    // Timers and the window.
    Tick,
    ConsentTick,
    UpdateTick,
    ToastTick,
    CloseToast(u64),
    Minimize,
    Maximize,
    Close,
    /// The tray's Settings item: ask the host whether settings were requested.
    SettingsRequested,
    /// A pairing link arrived (the host also sets `pendingLink` in the status).
    Reply(Op, Result<Value, String>),
    // Navigation.
    OpenSettings,
    BackHome,
    // Home.
    Power,
    EditOpen(bool),
    PairOpen(bool),
    UnpairOpen(bool),
    UnpairConfirm,
    LockNow,
    UnlockOpen(bool),
    UnlockConfirm,
    EndParticipant(String, String),
    EndTerminal,
    VdToggle,
    // Settings draft.
    Startup,
    Minimized,
    AutoEngine,
    KeepInTray,
    Notify,
    Channel(String),
    AskFirst,
    Allow(&'static str),
    ShareHealth,
    TransferToggle(&'static str),
    TerminalToggle,
    PowerToggle(&'static str),
    WakeOthers,
    LockShortcut(String),
    ResetOpen(bool),
    ResetConfirm,
    Discard,
    SaveChanges,
    Export,
    OpenSetup,
    // Updates.
    CheckNow,
    LogOpen(bool),
    ConfirmOpen(bool),
    DowngradeOpen(bool),
    InstallLatest,
    InstallDowngrade,
    OpenRelease,
    // Pairing dialog.
    PairText(String),
    PairCheck,
    PairBack,
    PairConfirm,
    // Edit device dialog.
    EditName(String),
    EditKind(&'static str),
    EditRestore,
    EditSave,
    // Consent prompt.
    ConsentClipboard,
    ConsentElevated,
    ConsentAnswer(bool),
    // Driver row.
    DriverChange,
    DriverRestart,
    // Setup.
    SetupName(String),
    SetupPreset(&'static str),
    SetupToggle(&'static str),
    SetupBack,
    SetupNext,
    SetupCancel,
    // Level.
    LevelNotice(bool),
    LevelOffer(bool),
    LevelOpen(bool),
    LevelChoice(&'static str),
    LevelChange,
    LevelLock,
    OfferRemoval(bool),
    RemoveDriver,
    // Tests.
    RunChecks,
    FixQuick,
    FixOne(String),
    Ask(Option<Fix>),
    AskConfirm,
    /// Nothing to do (a disabled control).
    None,
}

#[derive(Clone, Debug, Default)]
pub struct LocalDraft {
    pub lock_shortcut: Option<Option<String>>,
    pub auto_engine: Option<bool>,
    pub keep_in_tray: Option<bool>,
    pub notify_viewers: Option<bool>,
    pub ask_before_connect: Option<bool>,
    pub share_health: Option<bool>,
    pub wake_others: Option<bool>,
    pub update_channel: Option<String>,
}

/// Unsaved settings changes.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub local: LocalDraft,
    pub allow: HashMap<&'static str, bool>,
    pub transfer: HashMap<&'static str, bool>,
    pub power: HashMap<&'static str, bool>,
    pub terminal: Option<bool>,
    pub startup: Option<bool>,
    pub minimized: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct PairState {
    pub text: String,
    pub error: String,
    pub checked: Option<PairLink>,
    pub from_link: bool,
    pub busy: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EditState {
    pub name: String,
    pub kind: String,
    pub error: String,
    pub saving: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Updates {
    pub check: Option<ReleaseCheck>,
    pub checked_at: Option<(u32, u32)>,
    pub checking: bool,
    pub shown: Vec<Release>,
    pub log_open: bool,
    pub confirm_open: bool,
    pub installing: bool,
    pub downgrade_open: bool,
    pub runs: u64,
    pub channel: Option<Option<String>>,
}

#[derive(Clone, Debug, Default)]
pub struct Driver {
    /// The driver state, "unavailable" when it can't be read, None while reading.
    pub status: Option<String>,
    pub busy: Option<&'static str>,
    pub notice: String,
}

#[derive(Clone, Debug, Default)]
pub struct Setup {
    pub step: usize,
    pub name: String,
    pub busy: bool,
    pub error: String,
    pub preset: String,
    pub choices: HashMap<&'static str, bool>,
    pub transfer: Option<TransferPolicy>,
    pub displays: Option<VirtualDisplayPolicy>,
}

#[derive(Clone, Debug, Default)]
pub struct Level {
    pub open: bool,
    pub choice: String,
    pub busy: bool,
    pub offer_removal: bool,
    pub removing: bool,
    pub locking: bool,
    pub notice_busy: Option<bool>,
    pub notice_error: String,
    pub offer_busy: Option<bool>,
    pub offer_error: String,
}

#[derive(Clone, Debug, Default)]
pub struct Checks {
    pub results: Option<Vec<TestResult>>,
    pub busy: Option<&'static str>,
    pub asking: Option<Fix>,
}

#[derive(Clone, Debug, Default)]
pub struct Consent {
    pub prompt: Option<Prompt>,
    pub clipboard: bool,
    pub elevated: bool,
    pub error: String,
    pub now: f64,
}

/// The whole window's state.
pub struct HostView {
    host: Arc<dyn Host>,
    spawn: Box<dyn Spawn>,
    pub installed: String,
    pub status: Option<Status>,
    pub settings_open: bool,
    view_change: u64,
    pub draft: Draft,
    pub saving_settings: bool,
    pub save_problem: String,
    pub transfer: Option<TransferPolicy>,
    saving: bool,
    status_version: u64,
    pub busy: Option<Busy>,
    pub unlock_open: bool,
    pub reset_open: bool,
    pub edit_open: bool,
    pub pair_open: bool,
    pub setup_open: bool,
    pub unpair_open: bool,
    pub exported: Option<String>,
    pub pair_link: Option<PairLink>,
    taking_link: bool,
    streaming_before: Option<bool>,
    pub pair: PairState,
    pub edit: EditState,
    pub updates: Updates,
    pub driver: Driver,
    pub vd: Option<VirtualDisplayPolicy>,
    pub vd_busy: bool,
    pub setup: Option<Setup>,
    pub level: Level,
    pub checks: Checks,
    pub consent: Consent,
    pub toasts: Vec<Toast>,
    next_toast: u64,
    pub maximized: bool,
    // What was shown at the last update, to start and reset parts as they appear.
    seen_main: Option<bool>,
    seen_driver: bool,
    seen_pair_open: bool,
    seen_edit_open: bool,
    focus_next: Option<&'static str>,
    on_close: Option<CloseHook>,
}

/// Decides what the window's close button does: true closes, false keeps it (it may hide instead).
pub type CloseHook = Box<dyn FnMut(&mut Ctl<Msg>) -> bool>;

impl HostView {
    /// What closing does. Without a hook the window closes.
    pub fn on_close(mut self, hook: impl FnMut(&mut Ctl<Msg>) -> bool + 'static) -> Self {
        self.on_close = Some(Box::new(hook));
        self
    }

    /// A window over `host`. Send [`Msg::Start`] once to start: it reads the status and starts the timers.
    pub fn new(host: Arc<dyn Host>, spawn: Box<dyn Spawn>) -> Self {
        let installed = host.version();
        let now = host.unix_time();
        HostView {
            host,
            spawn,
            installed,
            status: None,
            settings_open: false,
            view_change: 0,
            draft: Draft::default(),
            saving_settings: false,
            save_problem: String::new(),
            transfer: None,
            saving: false,
            status_version: 0,
            busy: None,
            unlock_open: false,
            reset_open: false,
            edit_open: false,
            pair_open: false,
            setup_open: false,
            unpair_open: false,
            exported: None,
            pair_link: None,
            taking_link: false,
            streaming_before: None,
            pair: PairState::default(),
            edit: EditState::default(),
            updates: Updates::default(),
            driver: Driver::default(),
            vd: None,
            vd_busy: false,
            setup: None,
            level: Level::default(),
            checks: Checks::default(),
            consent: Consent { now, ..Default::default() },
            toasts: vec![],
            next_toast: 0,
            maximized: false,
            seen_main: None,
            seen_driver: false,
            seen_pair_open: false,
            seen_edit_open: false,
            focus_next: None,
            on_close: None,
        }
    }

    fn start(&mut self, ctl: &mut Ctl<Msg>) {
        self.call(Op::FirstStatus, "status", json!({}), false);
        self.call(Op::SettingsRequest, "take_settings_request", json!({}), false);
        self.call(Op::Consent, "consent_status", json!({}), false);
        self.run_update_check(false);
        ctl.after(Duration::from_secs(1), Msg::Tick);
        ctl.after(Duration::from_millis(500), Msg::ConsentTick);
        ctl.after(CHECK_EVERY, Msg::UpdateTick);
        self.reconcile();
    }

    // ------------------------------------------------------------ calls

    fn job(&self, f: impl FnOnce(&dyn Host) -> Msg + Send + 'static) {
        let host = self.host.clone();
        self.spawn.spawn(Box::new(move || f(&*host)));
    }

    /// Run a command; `slow` keeps the spinner up for the minimum time.
    fn call(&self, op: Op, cmd: &'static str, args: Value, slow: bool) {
        self.job(move |h| {
            let start = Instant::now();
            let r = h.invoke(cmd, args);
            if slow {
                if let Some(rest) = h.min_busy().checked_sub(start.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
            Msg::Reply(op, r)
        });
    }

    fn tell(&mut self, title: impl Into<String>, description: Option<String>) {
        self.next_toast += 1;
        self.toasts.push(Toast { id: self.next_toast, title: title.into(), description, error: false, until: Some(Instant::now() + TOAST_TIME) });
    }

    fn fail(&mut self, title: impl Into<String>, error: impl Into<String>) {
        self.next_toast += 1;
        self.toasts.push(Toast { id: self.next_toast, title: title.into(), description: Some(error.into()), error: true, until: None });
    }

    fn refresh(&self) {
        if !self.saving {
            self.call(Op::Status(self.status_version), "status", json!({}), false);
        }
    }

    fn navigate(&mut self, open: bool) {
        self.view_change += 1;
        self.call(Op::SettingsTab(open, self.view_change), "set_settings_tab_active", json!({ "active": open }), false);
    }

    fn set_status(&mut self, s: Status) {
        let was = self.streaming_before;
        self.streaming_before = Some(s.streaming);
        if let Some(was) = was {
            if was != s.streaming {
                if s.streaming {
                    self.tell("Someone is viewing this computer", s.viewer.as_ref().map(|v| format!("{v} connected.")));
                } else {
                    self.tell("Viewing ended", Some("No one is viewing this computer now.".into()));
                }
            }
        }
        if s.pending_link && !self.taking_link {
            self.taking_link = true;
            self.call(Op::PairLink, "take_pair_link", json!({}), false);
        }
        self.status = Some(s);
    }

    fn status_from(&mut self, v: Value) {
        if let Ok(s) = serde_json::from_value::<Status>(v) {
            self.set_status(s);
        }
    }

    // ------------------------------------------------------------ derived

    pub fn running(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.running)
    }

    pub fn settings_busy(&self) -> bool {
        self.status.is_none() || self.running() || self.saving_settings
    }

    /// Saved settings with the draft over them.
    pub fn settings(&self) -> Option<Settings> {
        let saved = &self.status.as_ref()?.settings;
        let mut s = saved.clone();
        let d = &self.draft.local;
        if let Some(v) = &d.lock_shortcut {
            s.lock_shortcut = v.clone();
        }
        macro_rules! over {
            ($($f:ident),*) => { $(if let Some(v) = d.$f { s.$f = v; })* };
        }
        over!(auto_engine, keep_in_tray, notify_viewers, ask_before_connect, share_health, wake_others);
        if let Some(c) = &d.update_channel {
            s.update_channel = c.clone();
        }
        for (k, v) in &self.draft.allow {
            match *k {
                "input" => s.allow.input = *v,
                "elevated" => s.allow.elevated = *v,
                "displays" => s.allow.displays = *v,
                "clipboard" => s.allow.clipboard = *v,
                "files" => s.allow.files = *v,
                _ => s.allow.audio = *v,
            }
        }
        Some(s)
    }

    pub fn startup(&self) -> bool {
        self.draft.startup.or(self.status.as_ref().map(|s| s.startup)).unwrap_or(false)
    }
    pub fn minimized(&self) -> bool {
        self.draft.minimized.or(self.status.as_ref().map(|s| s.startup_minimized)).unwrap_or(false)
    }
    pub fn terminal_allowed(&self) -> bool {
        self.draft.terminal.or(self.status.as_ref().and_then(|s| s.terminal.as_ref().map(|t| t.allowed))).unwrap_or(false)
    }
    pub fn transfer_policy(&self) -> Option<TransferPolicy> {
        let mut t = self.transfer?;
        for (k, v) in &self.draft.transfer {
            t.set(k, *v);
        }
        Some(t)
    }

    fn local_changed(&self) -> bool {
        let (Some(s), Some(saved)) = (self.settings(), self.status.as_ref().map(|s| &s.settings)) else { return false };
        let mut a = s;
        a.lock_shortcut = a.lock_shortcut.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        a != *saved
    }
    fn startup_changed(&self) -> bool {
        self.status.as_ref().is_some_and(|s| self.startup() != s.startup || (self.startup() && self.minimized() != s.startup_minimized))
    }
    fn terminal_changed(&self) -> bool {
        self.status.as_ref().and_then(|s| s.terminal.as_ref()).is_some_and(|t| self.terminal_allowed() != t.allowed)
    }
    fn transfer_changed(&self) -> bool {
        match (self.transfer, self.transfer_policy()) {
            (Some(t), Some(p)) => TRANSFER_ROWS.iter().any(|(k, _)| p.get(k) != t.get(k)),
            _ => false,
        }
    }
    fn power_changes(&self) -> Vec<(&'static str, bool)> {
        POWER_ACTIONS
            .iter()
            .filter_map(|(a, _)| {
                let v = *self.draft.power.get(a)?;
                let allowed = self.status.as_ref().is_some_and(|s| s.power_settings.allowed.iter().any(|x| x == a));
                (v != allowed).then_some((*a, v))
            })
            .collect()
    }
    pub fn dirty(&self) -> bool {
        self.local_changed() || self.startup_changed() || self.terminal_changed() || self.transfer_changed() || !self.power_changes().is_empty()
    }

    pub fn show_setup(&self) -> bool {
        self.status.as_ref().is_some_and(|s| if self.settings_open { self.setup_open } else { !s.setup_complete })
    }

    /// Releases offered for install by the last check.
    pub fn releases(&self) -> &[Release] {
        match &self.updates.check {
            Some(c) if c.installable == Some(true) => &c.releases,
            _ => &[],
        }
    }
    pub fn downgrade(&self) -> Option<&Release> {
        self.updates.check.as_ref().filter(|c| c.installable == Some(true)).and_then(|c| c.downgrade.as_ref())
    }

    fn driver_installed(&self) -> bool {
        matches!(self.driver.status.as_deref(), Some(s) if !matches!(s, "unavailable" | "not_installed" | "not_supported"))
    }

    /// Whether the driver row is on screen (settings, or setup's driver step).
    fn driver_visible(&self) -> bool {
        if self.show_setup() {
            self.setup.as_ref().is_some_and(|s| s.step == 2)
        } else {
            self.settings_open
        }
    }

    /// Start and reset what appears, as the web window's components did when they mounted.
    fn reconcile(&mut self) {
        let main = self.settings_open;
        if self.seen_main != Some(main) {
            self.seen_main = Some(main);
            self.level = Level::default();
            self.checks = Checks::default();
            self.vd = None;
            self.call(Op::VdPolicy, "virtual_display_status", json!({}), false);
            if main {
                self.focus_next = Some("settings-heading");
                if !self.saving {
                    self.call(Op::Transfer(self.status_version), "transfer_status", json!({}), false);
                }
            } else if self.status.is_some() {
                self.focus_next = Some("open-settings");
            }
        }
        let driver = self.driver_visible();
        if driver && !self.seen_driver {
            self.driver = Driver::default();
            self.call(Op::Driver, "vdd_status", json!({}), false);
        }
        self.seen_driver = driver;
        let show = self.show_setup();
        if show && self.setup.is_none() {
            let name = self.status.as_ref().map(|s| s.device.name.clone()).unwrap_or_default();
            self.setup = Some(Setup { name, ..Default::default() });
            self.focus_next = Some("setup-heading");
        } else if !show {
            self.setup = None;
        }
        if self.pair_open && !self.seen_pair_open {
            let link = self.pair_link.clone();
            self.pair = PairState { from_link: link.is_some(), checked: link, ..Default::default() };
            self.focus_next = Some(if self.pair.checked.is_some() { "pair-back" } else { "pair-code" });
        }
        self.seen_pair_open = self.pair_open;
        if self.pair_open && self.status.as_ref().is_some_and(|s| s.paired) {
            self.pair_open = false;
            self.pair_link = None;
        }
        if self.edit_open && !self.seen_edit_open {
            if let Some(s) = &self.status {
                self.edit = EditState { name: s.device.name.clone(), kind: s.device.kind.clone(), ..Default::default() };
            }
            self.focus_next = Some("edit-name");
        }
        self.seen_edit_open = self.edit_open;
        // A new channel means a new check: what was offered belonged to the old one.
        let channel = self.status.as_ref().map(|s| s.settings.update_channel.clone());
        if let Some(c) = channel {
            match &self.updates.channel {
                None => self.updates.channel = Some(Some(c)),
                Some(prev) if prev.as_deref() != Some(c.as_str()) => {
                    self.updates.channel = Some(Some(c));
                    if let Some(chk) = &mut self.updates.check {
                        chk.installable = Some(false);
                        chk.releases.clear();
                        chk.downgrade = None;
                    }
                    self.updates.confirm_open = false;
                    self.updates.downgrade_open = false;
                    self.run_update_check(false);
                }
                _ => {}
            }
        }
        if let Some(chk) = &self.updates.check {
            if chk.installable == Some(true) {
                self.updates.shown = chk.releases.clone();
            } else if !self.updates.log_open {
                self.updates.shown.clear();
            }
        }
    }

    fn run_update_check(&mut self, manual: bool) {
        self.updates.runs += 1;
        self.updates.checking = true;
        self.call(Op::UpdateCheck { id: self.updates.runs, manual }, "check_update", json!({}), manual);
    }

    fn act(&mut self, kind: Busy, cmd: &'static str, failure: &str, args: Value, success: Option<&str>) {
        self.busy = Some(kind);
        self.call(Op::Act { kind, failure: failure.into(), success: success.map(String::from) }, cmd, args, true);
    }

    fn save_changes(&mut self) {
        if self.status.is_none() || self.settings_busy() || self.saving || !self.dirty() {
            return;
        }
        self.saving = true;
        self.status_version += 1;
        self.saving_settings = true;
        self.save_problem.clear();
        let settings = self.settings().map(|mut s| {
            s.lock_shortcut = s.lock_shortcut.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            s
        });
        let local = self.local_changed();
        let startup = self.startup_changed().then(|| (self.startup(), self.minimized()));
        let terminal = self.terminal_changed().then(|| self.terminal_allowed());
        let power = self.power_changes();
        let transfer = self.transfer_changed().then(|| self.draft.transfer.clone());
        self.job(move |h| {
            // Each step answers with the status; a failure stops here and says which parts were saved.
            let mut done: Vec<&'static str> = vec![];
            let mut last: Option<Value> = None;
            let mut transfer_out = None;
            let mut run = || -> Result<(), String> {
                if local {
                    last = Some(h.invoke("save_settings", json!({ "settings": settings }))?);
                    done.push("local");
                }
                if let Some((enabled, minimized)) = startup {
                    last = Some(h.invoke("set_startup", json!({ "enabled": enabled, "minimized": minimized }))?);
                    done.push("startup");
                }
                if let Some(enabled) = terminal {
                    last = Some(h.invoke("set_terminal_permission", json!({ "enabled": enabled }))?);
                    done.push("terminal");
                }
                for (action, enabled) in &power {
                    last = Some(h.invoke("set_power_permission", json!({ "action": action, "enabled": enabled }))?);
                    done.push(action);
                }
                if let Some(t) = &transfer {
                    let current: TransferStatus = serde_json::from_value(h.invoke("transfer_status", json!({}))?).unwrap_or_default();
                    let mut p = current.policy;
                    for (k, v) in t {
                        p.set(k, *v);
                    }
                    transfer_out = Some(h.invoke("set_transfer_policy", json!({ "policy": p }))?);
                    done.push("transfer");
                }
                Ok(())
            };
            let r = run();
            Msg::Reply(Op::Save, Ok(json!({ "done": done, "status": last, "transfer": transfer_out, "error": r.err() })))
        });
    }

    fn take_focus(&mut self, ctl: &mut Ctl<Msg>) {
        if let Some(k) = self.focus_next.take() {
            ctl.focus(Some(k));
        }
    }

    // ------------------------------------------------------------ replies

    fn reply(&mut self, op: Op, r: Result<Value, String>, ctl: &mut Ctl<Msg>) {
        match op {
            Op::Status(version) => {
                if let Ok(v) = r {
                    if version == self.status_version && !self.saving {
                        self.status_from(v);
                    }
                }
            }
            Op::FirstStatus => match r {
                Ok(v) => self.status_from(v),
                Err(e) => self.fail("Couldn't read this computer's status", e),
            },
            Op::Act { kind, failure, success } => {
                self.busy = None;
                match r {
                    Ok(v) => {
                        self.status_from(v);
                        if let Some(s) = success {
                            self.tell(s, None);
                        }
                        if kind == Busy::Lock {
                            self.unlock_open = false;
                        }
                    }
                    Err(e) => {
                        self.fail(failure, e);
                        self.refresh();
                    }
                }
            }
            Op::Lock => {
                self.busy = None;
                match r {
                    Ok(v) => {
                        self.status_from(v);
                        self.tell("Emergency lock is on", Some("Remote Host disconnected and won't connect again until you unlock it here.".into()));
                    }
                    Err(e) => {
                        self.fail("The lock is on, but wasn't saved", e);
                        self.refresh();
                    }
                }
            }
            Op::Unlock => {}
            Op::Power { stopping } => {
                self.busy = None;
                match r {
                    Ok(v) => self.status_from(v),
                    Err(e) => self.fail(if stopping { "Couldn't stop" } else { "Couldn't start" }, e),
                }
            }
            Op::Unpair => {
                self.busy = None;
                self.unpair_open = false;
                match r {
                    Ok(_) => {
                        self.refresh();
                        self.tell("Unpaired", None);
                    }
                    Err(e) => self.fail("Couldn't unpair", e),
                }
            }
            Op::Export => {
                self.busy = None;
                match r {
                    Ok(v) => {
                        let path = v.as_str().unwrap_or_default().to_string();
                        self.exported = Some(path.clone());
                        self.tell("Diagnostics exported", Some(path));
                    }
                    Err(e) => self.fail("Couldn't export diagnostics", e),
                }
            }
            Op::EndParticipant(name) => match r {
                Ok(v) => {
                    self.status_from(v);
                    self.tell(format!("Disconnected {name}"), None);
                }
                Err(e) => self.fail(format!("Couldn't disconnect {name}"), e),
            },
            Op::EndTerminal => match r {
                Ok(v) => {
                    self.status_from(v);
                    self.tell("Terminal ended", None);
                }
                Err(e) => self.fail("Couldn't end the terminal", e),
            },
            Op::SettingsTab(open, change) => match r {
                Ok(_) => {
                    if change == self.view_change {
                        self.settings_open = open;
                    }
                }
                Err(e) => self.fail(if open { "Couldn't open settings" } else { "Couldn't return to Home" }, e),
            },
            Op::SettingsRequest => match r {
                Ok(v) if v.as_bool() == Some(true) => self.navigate(true),
                Ok(_) => {}
                Err(e) => self.fail("Couldn't open settings", e),
            },
            Op::PairLink => {
                self.taking_link = false;
                match r {
                    Ok(v) => {
                        if let Ok(Some(link)) = serde_json::from_value::<Option<PairLink>>(v) {
                            self.pair_link = Some(link);
                            if self.pair_open {
                                // A newer link replaces what the open dialog shows.
                                self.seen_pair_open = false;
                            }
                            self.pair_open = true;
                            ctl.effect(Effect::Show);
                        }
                    }
                    Err(e) => self.fail("Couldn't use that link", e),
                }
            }
            Op::Transfer(version) => match r {
                Ok(v) => {
                    if self.settings_open && version == self.status_version && !self.saving {
                        self.transfer = serde_json::from_value::<TransferStatus>(v).ok().map(|t| t.policy);
                    }
                }
                Err(e) => {
                    if self.settings_open {
                        self.fail("Couldn't read transfer settings", e)
                    }
                }
            },
            Op::Save => {
                let v = r.unwrap_or_default();
                let done: Vec<String> = serde_json::from_value(v["done"].clone()).unwrap_or_default();
                if let Some(s) = v.get("status").filter(|s| !s.is_null()) {
                    self.status_from(s.clone());
                }
                if let Ok(t) = serde_json::from_value::<TransferStatus>(v["transfer"].clone()) {
                    self.transfer = Some(t.policy);
                }
                match v["error"].as_str() {
                    None => self.draft = Draft::default(),
                    Some(e) => {
                        for d in &done {
                            match d.as_str() {
                                "local" => {
                                    self.draft.local = LocalDraft::default();
                                    self.draft.allow.clear();
                                }
                                "startup" => {
                                    self.draft.startup = None;
                                    self.draft.minimized = None;
                                }
                                "terminal" => self.draft.terminal = None,
                                "transfer" => self.draft.transfer.clear(),
                                a => {
                                    self.draft.power.retain(|k, _| *k != a);
                                }
                            }
                        }
                        self.save_problem = e.to_string();
                    }
                }
                self.saving = false;
                self.saving_settings = false;
                self.refresh();
            }
            Op::UpdateCheck { id, manual } => {
                if id != self.updates.runs {
                    return;
                }
                let result = match r {
                    Ok(v) => serde_json::from_value::<ReleaseCheck>(v).unwrap_or_default(),
                    Err(e) => ReleaseCheck { error: Some(e), ..Default::default() },
                };
                let keep_current = result.error.is_some() && self.updates.check.as_ref().is_some_and(|c| !c.current.is_empty());
                let mut next = result.clone();
                if keep_current {
                    next.current = self.updates.check.as_ref().unwrap().current.clone();
                }
                self.updates.check = Some(next);
                self.updates.checked_at = Some(self.host.clock());
                self.updates.checking = false;
                if manual {
                    if let Some(e) = result.error {
                        self.fail("Couldn't check for updates", e);
                    } else if result.releases.is_empty() {
                        self.tell("No verified update is available", result.blocked);
                    }
                }
            }
            Op::Install => {
                if let Ok(v) = &r {
                    self.status_from(v.clone());
                } else if let Err(e) = r {
                    self.fail("Couldn't update Remote Host", e);
                }
                self.updates.installing = false;
                self.updates.log_open = false;
                self.updates.confirm_open = false;
                self.updates.downgrade_open = false;
            }
            Op::OpenRelease => {
                if let Err(e) = r {
                    self.fail("Couldn't open GitHub", e);
                }
            }
            Op::PairCheck => {
                self.pair.busy = false;
                match r {
                    Ok(v) => {
                        self.pair.checked = serde_json::from_value(v).ok();
                        self.pair.from_link = false;
                        self.pair.error.clear();
                        self.focus_next = Some("pair-back");
                    }
                    Err(e) => self.pair.error = e,
                }
            }
            Op::Pair => {
                self.pair.busy = false;
                match r {
                    Ok(v) => self.status_from(v),
                    Err(e) => {
                        self.pair.error = e;
                        self.pair.checked = None;
                    }
                }
            }
            Op::EditDevice => {
                self.edit.saving = false;
                match r {
                    Ok(v) => {
                        self.status_from(v);
                        self.edit_open = false;
                    }
                    Err(e) => self.edit.error = e,
                }
            }
            Op::Consent => {
                if let Ok(v) = r {
                    let next: Option<Prompt> = serde_json::from_value(v).unwrap_or(None);
                    if next.as_ref().map(|p| &p.id) != self.consent.prompt.as_ref().map(|p| &p.id) {
                        self.consent.clipboard = false;
                        self.consent.elevated = false;
                        self.consent.error.clear();
                        if next.is_some() {
                            ctl.effect(Effect::Show);
                            self.focus_next = Some("consent-refuse");
                        }
                    }
                    self.consent.prompt = next;
                    self.consent.now = self.host.unix_time();
                }
            }
            Op::ConsentAnswer => match r {
                Ok(_) => self.consent.prompt = None,
                Err(e) => self.consent.error = e,
            },
            Op::VdPolicy => {
                if let Ok(v) = r {
                    self.vd = serde_json::from_value(v).ok();
                }
            }
            Op::VdSet => {
                self.vd_busy = false;
                match r {
                    Ok(v) => self.vd = serde_json::from_value(v).ok(),
                    Err(e) => self.fail("Couldn't save the virtual display setting", e),
                }
            }
            Op::Driver => {
                self.driver.status = Some(match r {
                    Ok(v) => v.as_str().unwrap_or("unavailable").to_string(),
                    Err(_) => "unavailable".into(),
                });
                self.driver.busy = None;
            }
            Op::DriverChange { installed } => {
                match r.and_then(|v| serde_json::from_value::<DriverResult>(v).map_err(|e| e.to_string())) {
                    Ok(res) if res.status == "failed" => self.fail(
                        if installed { "Couldn't uninstall the driver" } else { "Couldn't install the driver" },
                        format!("Windows returned error {}.", res.code.map_or("unknown".into(), |c| c.to_string())),
                    ),
                    Ok(res) => {
                        if res.status == "declined" {
                            self.driver.notice = "Administrator approval was declined.".into();
                        }
                        if res.restart == Some(true) {
                            self.driver.notice = "Restart Windows to finish.".into();
                        }
                    }
                    Err(e) => self.fail(if installed { "Couldn't uninstall the driver" } else { "Couldn't install the driver" }, e),
                }
                self.call(Op::Driver, "vdd_status", json!({}), false);
            }
            Op::DriverRestart => {
                match r.and_then(|v| serde_json::from_value::<RestartResult>(v).map_err(|e| e.to_string())) {
                    Ok(res) if res.status == "failed" => self.driver.notice = res.message.unwrap_or_else(|| "Couldn't restart the driver.".into()),
                    Ok(_) => {}
                    Err(e) => self.fail("Couldn't restart the driver", e),
                }
                self.call(Op::Driver, "vdd_status", json!({}), false);
            }
            Op::SetupAdvance(step) => {
                let Some(setup) = &mut self.setup else { return };
                setup.busy = false;
                match r {
                    Ok(v) => {
                        if let Some(s) = v.get("status").filter(|s| !s.is_null()) {
                            let s = s.clone();
                            if let Some(t) = v.get("transfer").and_then(|t| serde_json::from_value::<TransferStatus>(t.clone()).ok()) {
                                setup.transfer = Some(t.policy);
                            }
                            if let Some(d) = v.get("displays").and_then(|d| serde_json::from_value(d.clone()).ok()) {
                                setup.displays = Some(d);
                            }
                            self.status_from(s);
                        } else {
                            if let Some(t) = v.get("transfer").and_then(|t| serde_json::from_value::<TransferStatus>(t.clone()).ok()) {
                                setup.transfer = Some(t.policy);
                            }
                            if let Some(d) = v.get("displays").and_then(|d| serde_json::from_value(d.clone()).ok()) {
                                setup.displays = Some(d);
                            }
                        }
                        let setup = self.setup.as_mut().unwrap();
                        if step == SETUP_STEPS.len() - 1 {
                            self.setup_open = false;
                        } else {
                            setup.error.clear();
                            setup.step = step + 1;
                            self.focus_next = Some("setup-heading");
                        }
                    }
                    Err(e) => setup.error = e,
                }
            }
            Op::LevelNotice { .. } => {
                self.level.notice_busy = None;
                match r {
                    Ok(v) => self.status_from(v),
                    Err(e) => self.level.notice_error = e,
                }
            }
            Op::LevelOffer { apply } => {
                self.level.offer_busy = None;
                match r {
                    Ok(v) => {
                        self.status_from(v);
                        if apply {
                            self.tell("Saved", Some("Restart Remote Host to apply it.".into()));
                        }
                    }
                    Err(e) => self.level.offer_error = e,
                }
            }
            Op::LevelChange { raising } => {
                self.level.busy = false;
                match r {
                    Ok(v) => {
                        self.status_from(v);
                        self.level.open = false;
                        if raising {
                            self.tell("Saved", Some("Restart Remote Host to apply it.".into()));
                        } else {
                            self.tell("Saved", Some("Sessions that need more than this have ended.".into()));
                            // A lower level is a good moment to take the driver away again, when one is installed.
                            self.call(Op::LevelDriver, "vdd_status", json!({}), false);
                        }
                    }
                    Err(e) => self.fail("Couldn't change what people may do", e),
                }
            }
            Op::LevelDriver => {
                let d = r.ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "not_supported".into());
                self.level.offer_removal = d != "not_installed" && d != "not_supported";
            }
            Op::LevelLock => {
                self.level.locking = false;
                match r {
                    Ok(v) => self.status_from(v),
                    Err(e) => self.fail("Couldn't lock the level", e),
                }
            }
            Op::LevelRemoveDriver => {
                self.level.removing = false;
                match r.and_then(|v| serde_json::from_value::<DriverResult>(v).map_err(|e| e.to_string())) {
                    Ok(res) if res.status == "failed" => {
                        self.fail("Couldn't remove the driver", format!("Windows returned error {}.", res.code.map_or("unknown".into(), |c| c.to_string())))
                    }
                    Ok(res) => {
                        if res.status == "declined" {
                            self.tell("The driver is still installed", Some("Administrator approval was declined.".into()));
                        } else {
                            self.tell("Driver removed", (res.restart == Some(true)).then(|| "Restart Windows to finish.".into()));
                        }
                        self.level.offer_removal = false;
                    }
                    Err(e) => self.fail("Couldn't remove the driver", e),
                }
            }
            Op::Checks => {
                self.checks.busy = None;
                match r {
                    Ok(v) => self.checks.results = serde_json::from_value(v).ok(),
                    Err(e) => self.fail("Couldn't run the tests", e),
                }
            }
            Op::Fix => {
                self.checks.busy = None;
                match r {
                    Ok(v) => {
                        if let Some(s) = v.get("status").filter(|s| !s.is_null()) {
                            self.status_from(s.clone());
                        }
                        if let Some(c) = v.get("checks") {
                            self.checks.results = serde_json::from_value(c.clone()).ok();
                        }
                        if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
                            self.fail("Couldn't fix that", e.to_string());
                        }
                    }
                    Err(e) => self.fail("Couldn't fix that", e),
                }
            }
        }
    }

    fn setup_advance(&mut self) {
        let Some(setup) = &mut self.setup else { return };
        let Some(status) = self.status.clone() else { return };
        setup.busy = true;
        setup.error.clear();
        let step = setup.step;
        let name = setup.name.trim().to_string();
        let choices = setup.choices.clone();
        self.job(move |h| {
            let r = (|| -> Result<Value, String> {
                let mut status_out = Value::Null;
                let read = |h: &dyn Host| -> Result<(Value, Value), String> {
                    Ok((h.invoke("transfer_status", json!({}))?, h.invoke("virtual_display_status", json!({}))?))
                };
                match step {
                    0 => {
                        if name != status.device.name {
                            status_out = h.invoke("edit_device", json!({ "name": name, "kind": status.device.kind }))?;
                        }
                        let (t, d) = read(h)?;
                        Ok(json!({ "status": status_out, "transfer": t, "displays": d }))
                    }
                    1 => {
                        let now: Status = serde_json::from_value(h.invoke("status", json!({}))?).unwrap_or_default();
                        status_out = save_setup_permissions(h, &now, &choices)?.unwrap_or(Value::Null);
                        let (t, d) = read(h)?;
                        Ok(json!({ "status": status_out, "transfer": t, "displays": d }))
                    }
                    s if s == SETUP_STEPS.len() - 1 => Ok(json!({ "status": h.invoke("finish_setup", json!({}))? })),
                    _ => Ok(json!({})),
                }
            })();
            Msg::Reply(Op::SetupAdvance(step), r)
        });
    }

    /// What each setup permission is now, with the setup's own reads.
    pub fn setup_current(&self, key: &str) -> bool {
        let (Some(s), Some(setup)) = (&self.status, &self.setup) else { return false };
        let allowed_power = s.power_settings.supported.iter().filter(|a| s.power_settings.allowed.contains(a)).count();
        match key {
            "terminal" => s.terminal.as_ref().is_some_and(|t| t.allowed),
            "clipboard" => setup.transfer.is_some_and(|t| t.clipboard_in || t.clipboard_out),
            "files" => setup.transfer.is_some_and(|t| t.files_in || t.files_out),
            "power" => allowed_power > 0,
            "wake" => s.settings.wake_others,
            _ => setup.displays.is_some_and(|d| d.dashboard),
        }
    }
    pub fn setup_hint(&self, key: &str) -> Option<&'static str> {
        let (s, setup) = (self.status.as_ref()?, self.setup.as_ref()?);
        let allowed_power = s.power_settings.supported.iter().filter(|a| s.power_settings.allowed.contains(a)).count();
        match key {
            "terminal" => Some(TERMINAL_HINT),
            "clipboard" => setup.transfer.filter(|t| t.clipboard_in != t.clipboard_out).map(|_| "Allowed in one direction."),
            "files" => setup.transfer.filter(|t| t.files_in != t.files_out).map(|_| "Allowed in one direction."),
            "power" => (allowed_power > 0 && allowed_power < s.power_settings.supported.len()).then_some("Some power actions are allowed."),
            _ => None,
        }
    }
    pub fn setup_unavailable(&self, key: &str) -> bool {
        let (Some(s), Some(setup)) = (&self.status, &self.setup) else { return true };
        match key {
            "terminal" => s.terminal.as_ref().is_none_or(|t| !t.editable || (!t.supported && !t.allowed)),
            "clipboard" | "files" => setup.transfer.is_none(),
            "power" => !s.power_settings.editable || s.power_settings.supported.is_empty(),
            "displays" => !setup.displays.is_some_and(|d| d.supported),
            _ => false,
        }
    }
    pub fn setup_needs_stop(&self) -> bool {
        self.running() && self.setup.as_ref().is_some_and(|s| s.step < 3)
    }
    pub fn setup_blocked(&self) -> bool {
        let Some(s) = &self.setup else { return true };
        s.busy || self.driver.busy.is_some() || (self.setup_needs_stop() && s.step != 2) || (s.step == 0 && s.name.trim().is_empty())
    }

    fn apply_fixes(&mut self, ids: Vec<String>) {
        self.checks.busy = Some("fix");
        self.job(move |h| {
            let start = Instant::now();
            let mut status = Value::Null;
            let mut error = None;
            for id in &ids {
                match h.invoke("apply_fix", json!({ "id": id })) {
                    Ok(v) => status = v,
                    Err(e) => {
                        error = Some(e);
                        break;
                    }
                }
            }
            let checks = if error.is_none() {
                match h.invoke("run_checks", json!({})) {
                    Ok(c) => Some(c),
                    Err(e) => {
                        error = Some(e);
                        None
                    }
                }
            } else {
                None
            };
            if let Some(rest) = h.min_busy().checked_sub(start.elapsed()) {
                std::thread::sleep(rest);
            }
            Msg::Reply(Op::Fix, Ok(json!({ "status": status, "checks": checks, "error": error })))
        });
    }
}

/// Setup's permission choices, saved where each lives (`saveSetupPermissions` in the web window).
fn save_setup_permissions(h: &dyn Host, status: &Status, choices: &HashMap<&'static str, bool>) -> Result<Option<Value>, String> {
    let mut out = None;
    if let Some(&wake) = choices.get("wake") {
        if wake != status.settings.wake_others {
            let mut s = status.settings.clone();
            s.wake_others = wake;
            out = Some(h.invoke("save_settings", json!({ "settings": s }))?);
        }
    }
    let clipboard = choices.get("clipboard").copied();
    let files = choices.get("files").copied();
    if clipboard.is_some() || files.is_some() {
        let current: TransferStatus = serde_json::from_value(h.invoke("transfer_status", json!({}))?).unwrap_or_default();
        let p = current.policy;
        h.invoke(
            "set_transfer_policy",
            json!({ "policy": TransferPolicy {
                clipboard_in: clipboard.unwrap_or(p.clipboard_in), clipboard_out: clipboard.unwrap_or(p.clipboard_out),
                files_in: files.unwrap_or(p.files_in), files_out: files.unwrap_or(p.files_out),
            } }),
        )?;
    }
    if let Some(&terminal) = choices.get("terminal") {
        if Some(terminal) != status.terminal.as_ref().map(|t| t.allowed) {
            out = Some(h.invoke("set_terminal_permission", json!({ "enabled": terminal }))?);
        }
    }
    if let Some(&power) = choices.get("power") {
        for action in &status.power_settings.supported {
            if status.power_settings.allowed.contains(action) != power {
                out = Some(h.invoke("set_power_permission", json!({ "action": action, "enabled": power }))?);
            }
        }
    }
    if let Some(&displays) = choices.get("displays") {
        h.invoke("set_virtual_display_dashboard", json!({ "enabled": displays }))?;
    }
    Ok(out)
}

impl App for HostView {
    type Msg = Msg;

    fn view(&self, cx: &mut Cx<Msg>) -> Node {
        view::root(self, cx)
    }

    fn update(&mut self, msg: Msg, ctl: &mut Ctl<Msg>) {
        self.maximized = ctl.is_maximized();
        let previous_toast = self.next_toast;
        self.handle(msg, ctl);
        self.reconcile();
        self.take_focus(ctl);
        for next in self.toasts.iter().rev().take_while(|t| t.id > previous_toast).filter_map(|t| t.until) {
            ctl.after(next.saturating_duration_since(Instant::now()), Msg::ToastTick);
        }
    }

    fn close_requested(&mut self, ctl: &mut Ctl<Msg>) -> bool {
        // The host decides: hide to the notification area or quit (src/shell.rs).
        self.on_close.as_mut().is_none_or(|hook| hook(ctl))
    }

    fn focus_changed(&mut self, focused: bool, _ctl: &mut Ctl<Msg>) {
        // Windows can stop the driver at any time, so the rows follow it while the window is in use.
        if focused {
            if self.driver_visible() {
                self.call(Op::Driver, "vdd_status", json!({}), false);
            }
            self.call(Op::VdPolicy, "virtual_display_status", json!({}), false);
        }
    }
}

impl HostView {
    fn handle(&mut self, msg: Msg, ctl: &mut Ctl<Msg>) {
        let busy = self.settings_busy();
        match msg {
            Msg::None => {}
            Msg::Start => self.start(ctl),
            Msg::Tick => {
                self.refresh();
                ctl.after(Duration::from_secs(1), Msg::Tick);
            }
            Msg::ConsentTick => {
                self.call(Op::Consent, "consent_status", json!({}), false);
                self.consent.now = self.host.unix_time();
                ctl.after(Duration::from_millis(500), Msg::ConsentTick);
            }
            Msg::UpdateTick => {
                self.run_update_check(false);
                ctl.after(CHECK_EVERY, Msg::UpdateTick);
            }
            Msg::ToastTick => {
                let now = Instant::now();
                self.toasts.retain(|t| t.until.is_none_or(|u| u > now));
            }
            Msg::CloseToast(id) => self.toasts.retain(|t| t.id != id),
            Msg::Minimize => ctl.effect(Effect::Minimize),
            Msg::Maximize => ctl.effect(Effect::ToggleMaximize),
            Msg::Close => ctl.effect(Effect::Close),
            Msg::SettingsRequested => self.call(Op::SettingsRequest, "take_settings_request", json!({}), false),
            Msg::Reply(op, r) => self.reply(op, r, ctl),
            Msg::OpenSettings => self.navigate(true),
            Msg::BackHome => self.navigate(false),
            Msg::Power => {
                let stopping = self.running();
                self.busy = Some(Busy::Power);
                self.call(Op::Power { stopping }, if stopping { "stop" } else { "start" }, json!({}), true);
            }
            Msg::EditOpen(o) => self.edit_open = o,
            Msg::PairOpen(o) => {
                if !o && self.pair.busy {
                    return;
                }
                self.pair_open = o;
                if !o {
                    self.pair_link = None;
                }
            }
            Msg::UnpairOpen(o) => self.unpair_open = o,
            Msg::UnpairConfirm => {
                self.busy = Some(Busy::Unpair);
                self.call(Op::Unpair, "unpair", json!({}), true);
            }
            Msg::LockNow => {
                self.busy = Some(Busy::Lock);
                self.call(Op::Lock, "lock", json!({}), false);
            }
            Msg::UnlockOpen(o) => self.unlock_open = o,
            Msg::UnlockConfirm => self.act(Busy::Lock, "unlock", "Couldn't unlock", json!({}), Some("Emergency lock is off")),
            Msg::EndParticipant(id, name) => self.call(Op::EndParticipant(name), "end_participant", json!({ "id": id }), false),
            Msg::EndTerminal => self.call(Op::EndTerminal, "end_terminal", json!({}), false),
            Msg::VdToggle => {
                let enabled = !self.vd.is_some_and(|v| v.dashboard);
                self.vd_busy = true;
                self.call(Op::VdSet, "set_virtual_display_dashboard", json!({ "enabled": enabled }), false);
            }
            Msg::Startup if !busy => self.draft.startup = Some(!self.startup()),
            Msg::Minimized if !busy => self.draft.minimized = Some(!self.minimized()),
            Msg::AutoEngine if !busy => self.draft.local.auto_engine = self.settings().map(|s| !s.auto_engine),
            Msg::KeepInTray if !busy => self.draft.local.keep_in_tray = self.settings().map(|s| !s.keep_in_tray),
            Msg::Notify if !busy => self.draft.local.notify_viewers = self.settings().map(|s| !s.notify_viewers),
            Msg::Channel(c) if !busy => {
                ctl.focus(Some(&format!("channel-{c}")));
                self.draft.local.update_channel = Some(c);
            }
            Msg::AskFirst if !busy => self.draft.local.ask_before_connect = self.settings().map(|s| !s.ask_before_connect),
            Msg::ShareHealth if !busy => self.draft.local.share_health = self.settings().map(|s| !s.share_health),
            Msg::WakeOthers if !busy => self.draft.local.wake_others = self.settings().map(|s| !s.wake_others),
            Msg::Allow(k) if !busy => {
                if let Some(s) = self.settings() {
                    let a = &s.allow;
                    let v = match k {
                        "input" => a.input,
                        "elevated" => a.elevated && a.input,
                        "displays" => a.displays,
                        "clipboard" => a.clipboard,
                        "files" => a.files,
                        _ => a.audio,
                    };
                    self.draft.allow.insert(k, !v);
                }
            }
            Msg::TransferToggle(k) if !busy => {
                if let Some(p) = self.transfer_policy() {
                    self.draft.transfer.insert(k, !p.get(k));
                }
            }
            Msg::TerminalToggle if !busy => self.draft.terminal = Some(!self.terminal_allowed()),
            Msg::PowerToggle(a) if !busy => {
                let allowed = self.status.as_ref().is_some_and(|s| s.power_settings.allowed.iter().any(|x| x == a));
                let cur = self.draft.power.get(a).copied().unwrap_or(allowed);
                self.draft.power.insert(a, !cur);
            }
            Msg::LockShortcut(v) if !busy => self.draft.local.lock_shortcut = Some((!v.is_empty()).then_some(v)),
            Msg::ResetOpen(o) => self.reset_open = o,
            Msg::ResetConfirm => {
                self.draft.local.share_health = Some(true);
                for k in ["input", "elevated", "displays", "clipboard", "files", "audio"] {
                    self.draft.allow.insert(k, true);
                }
                self.reset_open = false;
            }
            Msg::Discard => {
                self.draft = Draft::default();
                self.save_problem.clear();
            }
            Msg::SaveChanges => self.save_changes(),
            Msg::Export => {
                self.busy = Some(Busy::Export);
                self.call(Op::Export, "export_diagnostics", json!({}), true);
            }
            Msg::OpenSetup => self.setup_open = true,
            Msg::CheckNow => self.run_update_check(true),
            Msg::LogOpen(o) => self.updates.log_open = o,
            Msg::ConfirmOpen(o) => {
                if o {
                    self.updates.log_open = false;
                }
                self.updates.confirm_open = o;
            }
            Msg::DowngradeOpen(o) => self.updates.downgrade_open = o,
            Msg::InstallLatest | Msg::InstallDowngrade => {
                let older = matches!(msg, Msg::InstallDowngrade);
                let target = if older { self.downgrade().cloned() } else { self.updates.shown.first().cloned() };
                let Some(target) = target else { return };
                self.updates.installing = true;
                let check = self.updates.check.as_ref().and_then(|c| c.check);
                self.call(Op::Install, "install_update", json!({ "version": target.version, "downgrade": older, "check": check }), true);
            }
            Msg::OpenRelease => {
                if let Some(r) = self.updates.shown.first() {
                    self.call(Op::OpenRelease, "open_release", json!({ "url": r.url }), false);
                }
            }
            Msg::PairText(t) => {
                self.pair.text = t;
                self.pair.error.clear();
            }
            Msg::PairCheck => {
                if !self.pair.busy {
                    if self.pair.text.is_empty() {
                        // `required`: the browser asked for a value before submitting.
                        self.pair.error = "Fill out this field.".into();
                        return;
                    }
                    self.pair.busy = true;
                    self.call(Op::PairCheck, "check_pairing_code", json!({ "code": self.pair.text }), false);
                }
            }
            Msg::PairBack => {
                self.pair.checked = None;
                self.pair.from_link = false;
                self.focus_next = Some("pair-code");
            }
            Msg::PairConfirm => {
                if let (Some(c), false) = (&self.pair.checked, self.pair.busy) {
                    self.pair.busy = true;
                    self.call(Op::Pair, "pair_with_code", json!({ "confirmation": c.confirmation }), false);
                }
            }
            Msg::EditName(n) => self.edit.name = n.chars().take(NAME_LIMIT).collect(),
            Msg::EditKind(k) => {
                self.edit.kind = k.to_string();
                ctl.focus(Some(&format!("icon-{k}")));
            }
            Msg::EditRestore => {
                self.edit.name = self.status.as_ref().map(|s| s.system_name.clone()).unwrap_or_default();
                self.edit.error.clear();
            }
            Msg::EditSave => {
                if self.edit.name.is_empty() {
                    self.edit.error = "Fill out this field.".into();
                    return;
                }
                self.edit.saving = true;
                self.call(Op::EditDevice, "edit_device", json!({ "name": self.edit.name, "kind": self.edit.kind }), false);
            }
            Msg::ConsentClipboard => self.consent.clipboard = !self.consent.clipboard,
            Msg::ConsentElevated => self.consent.elevated = !self.consent.elevated,
            Msg::ConsentAnswer(allow) => {
                if let Some(p) = &self.consent.prompt {
                    self.call(
                        Op::ConsentAnswer,
                        "consent_answer",
                        json!({ "id": p.id, "allow": allow, "clipboard": allow && self.consent.clipboard, "elevated": allow && self.consent.elevated }),
                        false,
                    );
                }
            }
            Msg::DriverChange => {
                let installed = self.driver_installed();
                self.driver.busy = Some("change");
                self.driver.notice.clear();
                self.call(Op::DriverChange { installed }, if installed { "vdd_uninstall" } else { "vdd_install" }, json!({}), false);
            }
            Msg::DriverRestart => {
                self.driver.busy = Some("restart");
                self.driver.notice.clear();
                self.call(Op::DriverRestart, "vdd_restart", json!({}), false);
            }
            Msg::SetupName(n) => {
                if let Some(s) = &mut self.setup {
                    s.name = n.chars().take(NAME_LIMIT).collect();
                }
            }
            Msg::SetupPreset(p) => {
                ctl.focus(Some(&format!("preset-{p}")));
                let available: Vec<&'static str> = SETUP_PERMISSIONS.iter().map(|(k, _)| *k).filter(|k| !self.setup_unavailable(k)).collect();
                if let Some(s) = &mut self.setup {
                    s.preset = p.to_string();
                    s.choices = available.into_iter().map(|k| (k, preset(p).contains(&k))).collect();
                }
            }
            Msg::SetupToggle(k) => {
                let cur = self.setup.as_ref().and_then(|s| s.choices.get(k).copied()).unwrap_or_else(|| self.setup_current(k));
                if let Some(s) = &mut self.setup {
                    s.preset.clear();
                    s.choices.insert(k, !cur);
                }
            }
            Msg::SetupBack => {
                if let Some(s) = &mut self.setup {
                    s.error.clear();
                    s.step = s.step.saturating_sub(1);
                    self.focus_next = Some("setup-heading");
                }
            }
            Msg::SetupNext => {
                if !self.setup_blocked() {
                    self.setup_advance();
                }
            }
            Msg::SetupCancel => self.setup_open = false,
            Msg::LevelNotice(allow) => {
                self.level.notice_busy = Some(allow);
                self.level.notice_error.clear();
                self.job(move |h| {
                    let r = (|| {
                        if allow {
                            h.invoke("set_level", json!({ "level": "administrative" }))?;
                        }
                        h.invoke("dismiss_level_notice", json!({}))
                    })();
                    Msg::Reply(Op::LevelNotice { allow }, r)
                });
            }
            Msg::LevelOffer(apply) => {
                self.level.offer_busy = Some(apply);
                self.level.offer_error.clear();
                self.call(Op::LevelOffer { apply }, "answer_level_offer", json!({ "apply": apply }), false);
            }
            Msg::LevelOpen(o) => {
                if o {
                    if let Some(s) = &self.status {
                        self.level.choice = if s.level_saved != s.level { s.level_saved.clone() } else { s.level.clone() };
                    }
                }
                self.level.open = o;
            }
            Msg::LevelChoice(c) => {
                ctl.focus(Some(&format!("level-{c}")));
                self.level.choice = c.to_string();
            }
            Msg::LevelChange => {
                let Some(s) = &self.status else { return };
                let waiting = if s.level_saved != s.level { &s.level_saved } else { &s.level };
                let raising = level_rank(&self.level.choice) > level_rank(waiting);
                self.level.busy = true;
                self.call(Op::LevelChange { raising }, "set_level", json!({ "level": self.level.choice }), false);
            }
            Msg::LevelLock => {
                self.level.locking = true;
                self.call(Op::LevelLock, "lock_level", json!({}), false);
            }
            Msg::OfferRemoval(o) => self.level.offer_removal = o,
            Msg::RemoveDriver => {
                self.level.removing = true;
                self.call(Op::LevelRemoveDriver, "vdd_uninstall", json!({}), false);
            }
            Msg::RunChecks => {
                self.checks.busy = Some("run");
                self.call(Op::Checks, "run_checks", json!({}), true);
            }
            Msg::FixQuick => {
                let quick = view::quick_fixes(self);
                if !quick.is_empty() {
                    self.apply_fixes(quick);
                }
            }
            Msg::FixOne(id) => self.apply_fixes(vec![id]),
            Msg::Ask(f) => self.checks.asking = f,
            Msg::AskConfirm => {
                if let Some(f) = self.checks.asking.take() {
                    self.apply_fixes(vec![f.id]);
                }
            }
            // A settings change while settings are busy (disabled controls).
            _ => {}
        }
    }
}
