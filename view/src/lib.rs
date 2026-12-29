//! The Remote Connect window, drawn natively with Kumo (kumo-native). It holds what the window shows and does; the
//! host's commands sit behind [`Host`], called off the window thread through [`Spawn`], so the same views run in
//! the app and in tests with fixtures.
//!
//! The host says when something changed and the window then reads its status, so nothing runs on a timer except the
//! countdown of a consent prompt, the load on Home while the window is shown and a daily update check. Settings apply as
//! they are switched, one after another.

pub mod info;
pub mod notes;
pub mod types;
mod view;

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};
pub use types::*;

pub use remote_ui;
use remote_ui::kumo_native::ui::{App, Ctl, Cx, Effect};
use remote_ui::kumo::node::Node;
use remote_ui::{Appearance, Toast, UpdateClock, TOAST_TIME};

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

pub const LEVELS: [(&str, &str, &str); 3] = [
    ("view", "View only", "People can watch the screen. No keyboard, mouse, files, commands or power."),
    ("control", "Control", "Keyboard, mouse, copy and paste, and files. No administrator windows or remote terminal."),
    ("administrative", "Administrative", "Everything Control allows, plus administrator windows. You can also turn on the remote terminal and Windows permission prompts in Settings."),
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

pub const SETUP_STEPS: [&str; 3] = ["Name this computer", "Pair with your dashboard", "Keep it reachable"];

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
    Status,
    /// The first status read: a failure is reported.
    FirstStatus,
    /// A command that answers with the status, with its failure notice.
    Act { failure: &'static str, success: Option<&'static str> },
    Unpair,
    EndParticipant(String),
    EndTerminal,
    SettingsTab(bool, u64),
    PairLink,
    AskDeclined,
    Change,
    UpdateCheck { id: u64 },
    Install,
    /// Opening a page: only a failure is said, with this title.
    Open(&'static str),
    PairCheck,
    Pair,
    EditDevice,
    ConsentAnswer,
    VdPolicy,
    VdSet,
    Driver,
    DriverChange { installed: bool },
    DriverRestart,
    SetupAdvance,
    SetupFinish,
    LevelNotice,
    LevelOffer,
    LevelChange { raising: bool },
    LevelDriver,
    LevelLock,
    LevelRemoveDriver,
    Restart,
    Checks,
    Fix,
    Report,
}

impl Op {
    /// Whether the host may stand differently after it: the status is then read again, whatever the answer brought.
    fn changes_status(&self) -> bool {
        matches!(
            self,
            Op::Act { .. } | Op::Unpair | Op::EndParticipant(_) | Op::EndTerminal | Op::Change | Op::Install | Op::Pair | Op::EditDevice
                | Op::SetupAdvance | Op::SetupFinish | Op::LevelNotice | Op::LevelOffer | Op::LevelChange { .. } | Op::LevelLock | Op::Fix
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    /// Starting (true) or stopping.
    Connections(bool),
    Reconnect,
    Unpair,
    Prompts,
    LockScreen,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Send once when the window opens: the first reads and the timers.
    Start,
    /// The host has something new to show, or the window came back.
    Changed,
    // Timers and the window.
    ConsentTick,
    UpdateTick,
    UptimeTick,
    ToastTick,
    CloseToast(u64),
    /// Closes the banner that says this problem.
    HideProblem(String),
    /// Closes the banner about this version.
    HideUpdate(String),
    Minimize,
    Maximize,
    Close,
    /// An answer, with what [`HostView::shown`] was when it was asked for.
    Reply(u64, Op, Result<Value, String>),
    // Navigation.
    OpenSettings,
    BackHome,
    // Home.
    /// Start or stop taking connections.
    Connections,
    /// Stop, after asking when someone is connected.
    StopAsk,
    StopCancel,
    Reconnect,
    OpenDashboard,
    EditOpen(bool),
    PairOpen(bool),
    UnpairOpen(bool),
    UnpairConfirm,
    EndParticipant(String, String),
    EndTerminal,
    // Settings, each applied at once.
    Startup,
    KeepAwake,
    Notify,
    Appearance(Appearance),
    /// Look for updates by itself, or not.
    AutoUpdate,
    /// Says what a setting does, by its row's key. None closes it.
    Info(Option<&'static str>),
    AskFirst,
    Sound,
    Displays,
    VdToggle,
    ShareHealth,
    /// Copy and paste, and which way it goes: "both", "in" (to this computer), "out" or "off".
    Clipboard(&'static str),
    /// The same for files.
    Files(&'static str),
    Terminal,
    Power,
    WakeOthers,
    AutoDisconnect,
    LowerHidden,
    /// Start or stop waiting for the keys of the shortcut.
    ShortcutRecord(bool),
    Shortcut(Option<String>),
    Advanced,
    // Updates.
    CheckNow,
    LogOpen(bool),
    InstallLatest,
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
    // Consent prompt, each with the id of the request it was shown for: a late click never counts for a newer one.
    ConsentClipboard(String),
    ConsentElevated(String),
    ConsentAnswer(String, bool),
    // Driver row.
    DriverChange,
    DriverRestart,
    // Setup.
    SetupName(String),
    SetupStartup,
    SetupAwake,
    SetupBack,
    SetupNext,
    // Level.
    LevelNotice(bool),
    LevelOffer(bool),
    /// A level was picked on Home: ask before changing to it, or before the restart it already waits for.
    LevelAsk(&'static str),
    LevelCancel,
    LevelChange,
    /// Sets the level again, which gives back what an older version turned off beside it.
    LevelRestore,
    /// Restart this app so the level that waits applies, after asking when someone is connected.
    RestartAsk,
    RestartCancel,
    RestartConfirm,
    LevelLock,
    Prompts,
    LockScreen,
    OfferRemoval(bool),
    RemoveDriver,
    // Tests and the report.
    ChecksOpen(bool),
    TestLog(bool),
    TestLogCopy,
    ReportOpen(bool),
    ReportCopy,
    RunChecks,
    FixQuick,
    FixOne(String),
    Ask(Option<Fix>),
    AskConfirm,
    /// Nothing to do (a disabled control).
    None,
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
    /// The same moment, to tell how long ago it was.
    checked: Option<Instant>,
    /// The person asked for the check that runs.
    asked: bool,
    pub checking: bool,
    pub shown: Vec<Release>,
    /// The question about it, with what it brings.
    pub log_open: bool,
    pub installing: bool,
    pub runs: u64,
    /// When the next check by itself is due.
    clock: UpdateClock,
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
    pub startup: Option<bool>,
    pub keep_awake: Option<bool>,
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
    pub restart_open: bool,
    pub restarting: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Checks {
    /// The Diagnostics page is shown.
    pub open: bool,
    pub results: Option<Vec<TestResult>>,
    /// When they finished.
    pub at: Option<(u32, u32)>,
    /// What the results say may have changed: test again once the window is shown.
    stale: bool,
    /// View log: what the tests did.
    pub log: bool,
    pub busy: Option<&'static str>,
    /// The one fix that is being applied, unless it is all of them.
    pub fixing: Option<String>,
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

/// Copy report: the text is shown before it can be copied.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub open: bool,
    pub text: Option<String>,
}

/// The whole window's state.
pub struct HostView {
    host: Arc<dyn Host>,
    spawn: Box<dyn Spawn>,
    pub installed: String,
    pub status: Option<Status>,
    pub settings_open: bool,
    view_change: u64,
    /// Settings changes waiting their turn, and whether one is being made.
    changes: VecDeque<(&'static str, Value)>,
    saving: bool,
    /// Counts what replaced or changed the status shown here. An answer that was asked for before the last of them
    /// may be older than what is shown, so its status isn't used.
    shown: u64,
    /// A status read is on its way, and whether something changed since it started.
    reading: bool,
    read_again: bool,
    /// The next keys pressed become the shortcut.
    pub recording: bool,
    pub advanced: bool,
    /// The setting whose popup is open.
    pub info: Option<&'static str>,
    pub busy: Option<Busy>,
    pub edit_open: bool,
    pub pair_open: bool,
    pub unpair_open: bool,
    pub pair_link: Option<PairLink>,
    taking_link: bool,
    /// The command in a terminal that waits for an answer here.
    ask: Option<Ask>,
    streaming_before: Option<bool>,
    /// Who came or left last, for a screen reader.
    pub news: String,
    pub pair: PairState,
    pub edit: EditState,
    pub updates: Updates,
    pub driver: Driver,
    pub vd: Option<VirtualDisplayPolicy>,
    pub vd_busy: bool,
    pub setup: Option<Setup>,
    pub level: Level,
    pub checks: Checks,
    pub report: Report,
    pub uptime_read_at: Instant,
    uptime_timer: bool,
    pub stop_open: bool,
    pub consent: Consent,
    pub toasts: Vec<Toast>,
    /// The problem whose banner was closed, until there is another one or none.
    hidden_problem: Option<String>,
    /// The version whose banner was closed. Settings still has it.
    hidden_update: Option<String>,
    next_toast: u64,
    pub maximized: bool,
    // What was shown at the last update, to start and reset parts as they appear.
    /// The appearance the window was last told to draw in.
    appearance: Option<Appearance>,
    seen_main: Option<bool>,
    seen_driver: bool,
    seen_pair_open: bool,
    seen_edit_open: bool,
    focus_next: Option<&'static str>,
    /// A prompt just appeared: bring the window up and start its countdown.
    consent_new: bool,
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
            changes: VecDeque::new(),
            saving: false,
            shown: 0,
            reading: false,
            read_again: false,
            recording: false,
            advanced: false,
            info: None,
            busy: None,
            edit_open: false,
            pair_open: false,
            unpair_open: false,
            pair_link: None,
            taking_link: false,
            ask: None,
            streaming_before: None,
            news: String::new(),
            pair: PairState::default(),
            edit: EditState::default(),
            updates: Updates::default(),
            driver: Driver::default(),
            vd: None,
            vd_busy: false,
            setup: None,
            level: Level::default(),
            checks: Checks::default(),
            report: Report::default(),
            uptime_read_at: Instant::now(),
            uptime_timer: false,
            stop_open: false,
            consent: Consent { now, ..Default::default() },
            toasts: vec![],
            hidden_problem: None,
            hidden_update: None,
            next_toast: 0,
            maximized: false,
            appearance: None,
            seen_main: None,
            seen_driver: false,
            seen_pair_open: false,
            seen_edit_open: false,
            focus_next: None,
            consent_new: false,
            on_close: None,
        }
    }

    fn start(&mut self, ctl: &mut Ctl<Msg>) {
        self.call(Op::FirstStatus, "status", json!({}), false);
        ctl.after(UpdateClock::LOOK, Msg::UpdateTick);
        self.reconcile();
    }

    /// Looks for updates when it's time and the person lets it, also while the window is hidden.
    fn keep_checking(&mut self) {
        if !self.updates.checking && !self.updates.installing && self.updates.clock.due(Instant::now()) && self.status.as_ref().is_some_and(|s| s.settings.check_updates) {
            self.run_update_check(false);
        }
    }

    /// Refresh the display at the next minute boundary while Home shows an uptime.
    fn tick_uptime(&mut self, ctl: &mut Ctl<Msg>) {
        if !self.uptime_timer && ctl.is_visible() && !self.settings_open && !self.checks.open && !self.show_setup()
            && let Some(seconds) = self.status.as_ref().and_then(|s| s.availability_seconds)
        {
            let seconds = seconds.saturating_add(self.uptime_read_at.elapsed().as_secs());
            self.uptime_timer = true;
            ctl.after(Duration::from_secs(60 - seconds % 60), Msg::UptimeTick);
        }
    }

    // ------------------------------------------------------------ calls

    fn job(&self, f: impl FnOnce(&dyn Host) -> Msg + Send + 'static) {
        let host = self.host.clone();
        self.spawn.spawn(Box::new(move || f(&*host)));
    }

    /// What an answer that is asked for now carries (see [`Msg::Reply`]).
    pub fn shown(&self) -> u64 {
        self.shown
    }

    /// Run a command; `slow` keeps the spinner up for the minimum time.
    fn call(&self, op: Op, cmd: &'static str, args: Value, slow: bool) {
        let shown = self.shown;
        self.job(move |h| {
            let start = Instant::now();
            let r = h.invoke(cmd, args);
            if slow {
                if let Some(rest) = h.min_busy().checked_sub(start.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
            Msg::Reply(shown, op, r)
        });
    }

    fn tell(&mut self, title: impl Into<String>) {
        self.next_toast += 1;
        self.toasts.push(Toast { id: self.next_toast, title: title.into(), description: None, error: false, until: Some(Instant::now() + TOAST_TIME) });
    }

    fn fail(&mut self, title: impl Into<String>, error: impl Into<String>) {
        self.next_toast += 1;
        self.toasts.push(Toast { id: self.next_toast, title: title.into(), description: Some(error.into()), error: true, until: None });
    }

    /// Reads the status, one read at a time and not while a setting is being saved: then as soon as that is done.
    fn refresh(&mut self) {
        self.read_again = self.reading || self.saving;
        if !self.read_again {
            self.reading = true;
            self.call(Op::Status, "status", json!({}), false);
        }
    }

    /// Applies one setting: shown at once, made on the host after the ones before it.
    fn change(&mut self, cmd: &'static str, args: Value) {
        self.shown += 1;
        self.changes.push_back((cmd, args));
        self.next_change();
    }

    fn next_change(&mut self) {
        if self.saving {
            return;
        }
        if let Some((cmd, args)) = self.changes.pop_front() {
            self.saving = true;
            self.call(Op::Change, cmd, args, false);
        }
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        let Some(s) = &mut self.status else { return };
        change(&mut s.settings);
        let settings = json!({ "settings": s.settings });
        self.change("save_settings", settings);
    }

    fn change_transfer(&mut self, change: impl FnOnce(&mut TransferPolicy)) {
        let Some(s) = &mut self.status else { return };
        change(&mut s.transfer);
        let policy = json!({ "policy": s.transfer });
        self.change("set_transfer_policy", policy);
    }

    fn navigate(&mut self, open: bool) {
        self.view_change += 1;
        self.call(Op::SettingsTab(open, self.view_change), "set_settings_tab_active", json!({ "active": open }), false);
    }

    fn set_status(&mut self, s: Status) {
        let was = self.streaming_before;
        self.streaming_before = Some(s.streaming);
        let tested = |s: &Status| (s.paired, s.connected, s.held, s.level.clone());
        if self.status.as_ref().map(tested) != Some(tested(&s)) {
            self.checks.stale = true;
        }
        self.stop_open &= !s.stopped();
        self.level.restart_open &= s.level != s.level_saved;
        if was.is_some_and(|was| was != s.streaming) {
            self.news = if s.streaming { format!("{} is viewing this computer", s.viewer.as_deref().unwrap_or("Someone")) } else { "Nobody is viewing this computer now".into() };
        }
        if s.pending_link && !self.taking_link {
            self.taking_link = true;
            self.call(Op::PairLink, "take_pair_link", json!({}), false);
        }
        if s.ask != self.ask {
            self.asked(s.ask.clone());
        }
        let asked = |p: &Option<Prompt>| p.as_ref().map(|p| p.id.clone());
        if asked(&s.prompt) != asked(&self.consent.prompt) {
            self.consent = Consent { prompt: s.prompt.clone(), now: self.host.unix_time(), ..Default::default() };
            self.consent_new = s.prompt.is_some();
        }
        self.status = Some(s);
        self.shown += 1;
        self.uptime_read_at = Instant::now();
    }

    /// A command in a terminal asks for something, or stopped waiting: its question opens or closes. The host shows the
    /// window, and a pairing opens through its link.
    fn asked(&mut self, next: Option<Ask>) {
        match self.ask.take().as_ref().map(|a| a.what.as_str()) {
            Some("unpair") if self.busy != Some(Busy::Unpair) => self.unpair_open = false,
            // An error stays to be read.
            Some("pair") if !self.pair.busy && self.pair.error.is_empty() => {
                self.pair_open = false;
                self.pair_link = None;
            }
            _ => {}
        }
        match next.as_ref().map(|a| a.what.as_str()) {
            Some("unpair") => self.unpair_open = true,
            _ => {}
        }
        self.ask = next;
    }

    /// The person closed a question without confirming it. A command waiting for it hears that.
    fn declined(&self, what: &str) {
        if let Some(a) = self.ask.as_ref().filter(|a| a.what == what) {
            self.call(Op::AskDeclined, "decline_ask", json!({ "id": a.id }), false);
        }
    }

    /// Shows the status an answer brought, unless a newer one is shown already or a setting changed here since it was
    /// asked for. A command answers with how things stood when it ended, and that can arrive late.
    fn status_from(&mut self, shown: u64, v: Value) {
        if shown == self.shown && !self.saving && let Ok(s) = serde_json::from_value::<Status>(v) {
            self.set_status(s);
        }
    }

    // ------------------------------------------------------------ derived

    /// Whether a switch can't be used now: the status isn't read yet, or it would allow more while someone is connected
    /// (the host refuses that too). `allows` is what the switch does when used.
    pub fn held_back(&self, allows: bool) -> bool {
        self.status.as_ref().is_none_or(|s| s.occupied && allows)
    }

    /// Whether picking this level on Home leads anywhere. While someone is connected only a lower one does (the host
    /// refuses the rest too).
    pub fn level_pickable(&self, level: &str) -> bool {
        self.status.as_ref().is_some_and(|s| if s.occupied { level_rank(level) < level_rank(&s.level_saved) } else { level != s.level || s.level != s.level_saved })
    }

    /// Whether the picked level allows more than the one in effect, so it waits for a restart.
    pub fn level_raises(&self) -> bool {
        self.status.as_ref().is_some_and(|s| level_rank(&self.level.choice) > level_rank(&s.level))
    }

    /// Someone is on this computer or asks to be, so a restart would cut them off.
    pub fn in_use(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.occupied || s.streaming)
    }

    fn restart(&mut self) {
        if !self.level.restarting {
            self.level.restarting = true;
            // The host refuses when someone connected without this window knowing.
            self.call(Op::Restart, "restart_app", json!({ "confirmed": self.in_use() }), false);
        }
    }

    /// Back to the level in effect, not the one that was picked.
    fn focus_level(&self, ctl: &mut Ctl<Msg>) {
        if let Some(s) = &self.status {
            ctl.focus(Some(&format!("access-{}", s.level)));
        }
    }

    /// Settings is on screen: Diagnostics covers it.
    pub fn on_settings(&self) -> bool {
        self.settings_open && !self.checks.open
    }

    /// How many tests didn't pass, once they have run.
    pub fn issues(&self) -> Option<usize> {
        self.checks.results.as_ref().map(|r| r.iter().filter(|t| matches!(t.status.as_str(), "warn" | "fail")).count())
    }

    pub fn show_setup(&self) -> bool {
        !self.settings_open && self.status.as_ref().is_some_and(|s| !s.setup_complete)
    }

    /// Setup's switches as they will be saved. A paired computer starts with Windows unless the person says no.
    pub fn setup_startup(&self) -> bool {
        self.setup.as_ref().and_then(|s| s.startup).unwrap_or_else(|| self.status.as_ref().is_some_and(|s| s.startup || s.paired))
    }
    pub fn setup_awake(&self) -> bool {
        self.setup.as_ref().and_then(|s| s.keep_awake).unwrap_or_else(|| self.status.as_ref().is_some_and(|s| s.settings.keep_awake))
    }

    /// What stands in the way right now, the most urgent first. After `remote-connect disconnect` the status and the
    /// button at the top say it.
    pub fn problem(&self) -> Option<String> {
        let s = self.status.as_ref().filter(|s| !s.held)?;
        // While it tries again, what stopped the last try says nothing yet.
        let problem = s.problem.clone().filter(|_| !s.retrying);
        if s.paired && !s.connected && problem.is_some() {
            return problem;
        }
        if let Some(e) = &s.engine_problem {
            return Some(format!("This computer couldn't share its screen. {e}"));
        }
        // These name the dashboard, the pairing or the setting themselves.
        problem.or_else(|| s.settings_problem.clone())
    }

    /// Whether what [`Self::problem`] says may be closed: not while people can't connect because of it, or the settings
    /// can't be read.
    pub fn problem_closable(&self) -> bool {
        self.status.as_ref().is_some_and(|s| (!s.paired || s.connected) && s.engine_problem.is_none() && s.problem.is_some())
    }

    /// Whether the person closed it.
    pub fn problem_hidden(&self) -> bool {
        self.problem_closable() && self.hidden_problem.is_some() && self.hidden_problem == self.problem()
    }

    /// Everyone who is on this computer now, each counted once.
    pub fn people(&self) -> usize {
        let Some(s) = &self.status else { return 0 };
        // The dashboard may not have said yet who is viewing.
        let viewing = s.participants.len().max(usize::from(s.streaming));
        let terminal = s.terminal.as_ref().and_then(|t| t.active.as_ref()).is_some_and(|a| !s.participants.iter().any(|p| p.name == a.owner));
        viewing + usize::from(terminal)
    }

    /// The version Home tells about.
    pub fn update_shown(&self) -> Option<&str> {
        self.releases().first().map(|r| r.version.as_str()).filter(|v| self.hidden_update.as_deref() != Some(*v))
    }

    /// Releases offered for install by the last check.
    pub fn releases(&self) -> &[Release] {
        match &self.updates.check {
            Some(c) if c.installable == Some(true) => &c.releases,
            _ => &[],
        }
    }

    fn driver_installed(&self) -> bool {
        matches!(self.driver.status.as_deref(), Some(s) if !matches!(s, "unavailable" | "not_installed" | "not_supported"))
    }

    /// Whether the driver row is on screen.
    fn driver_visible(&self) -> bool {
        self.settings_open && self.advanced
    }

    /// Start and reset what appears, as the web window's components did when they mounted.
    fn reconcile(&mut self) {
        let main = self.settings_open;
        if self.seen_main != Some(main) {
            self.seen_main = Some(main);
            self.level = Level::default();
            self.vd = None;
            self.recording = false;
            if main {
                self.call(Op::VdPolicy, "virtual_display_status", json!({}), false);
                self.focus_next = Some("page-heading");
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
        // Paired already: nothing to do on that step.
        if let Some(setup) = self.setup.as_mut().filter(|s| s.step == 1) && self.status.as_ref().is_some_and(|s| s.paired) {
            setup.step = 2;
            self.focus_next = Some("setup-heading");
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
        if let Some(chk) = &self.updates.check {
            if chk.installable == Some(true) {
                self.updates.shown = chk.releases.clone();
            } else if !self.updates.log_open {
                self.updates.shown.clear();
            }
        }
    }

    fn run_checks(&mut self) {
        self.checks.busy = Some("run");
        self.checks.stale = false;
        self.call(Op::Checks, "run_checks", json!({}), true);
    }

    fn run_update_check(&mut self, manual: bool) {
        self.updates.runs += 1;
        self.updates.clock.started(Instant::now());
        self.updates.checking = true;
        self.updates.asked = manual;
        self.call(Op::UpdateCheck { id: self.updates.runs }, "check_update", json!({}), manual);
    }

    fn act(&mut self, kind: Busy, cmd: &'static str, failure: &'static str, args: Value, success: Option<&'static str>) {
        self.busy = Some(kind);
        self.call(Op::Act { failure, success }, cmd, args, true);
    }

    fn take_focus(&mut self, ctl: &mut Ctl<Msg>) {
        if let Some(k) = self.focus_next.take() {
            ctl.focus(Some(k));
        }
    }

    // ------------------------------------------------------------ replies

    fn reply(&mut self, shown: u64, op: Op, r: Result<Value, String>, ctl: &mut Ctl<Msg>) {
        match op {
            Op::Status => {
                self.reading = false;
                let old = shown != self.shown;
                if let Ok(v) = r {
                    self.status_from(shown, v);
                }
                if old || self.read_again {
                    self.refresh();
                }
            }
            Op::FirstStatus => match r {
                Ok(v) => self.status_from(shown, v),
                Err(e) => self.fail("Couldn't read this computer's status", e),
            },
            Op::Act { failure, success } => {
                self.busy = None;
                self.stop_open = false;
                match r {
                    Ok(v) => {
                        self.status_from(shown, v);
                        if let Some(s) = success {
                            self.tell(s);
                        }
                    }
                    Err(e) => self.fail(failure, e),
                }
            }
            Op::Unpair => {
                self.busy = None;
                self.unpair_open = false;
                match r {
                    Ok(_) => self.tell("Unpaired"),
                    Err(e) => self.fail("Couldn't unpair", e),
                }
            }
            Op::EndParticipant(name) => match r {
                Ok(v) => self.status_from(shown, v),
                Err(e) => self.fail(format!("Couldn't disconnect {name}"), e),
            },
            Op::EndTerminal => match r {
                Ok(v) => self.status_from(shown, v),
                Err(e) => self.fail("Couldn't end the terminal", e),
            },
            Op::SettingsTab(open, change) => match r {
                Ok(_) => {
                    if change == self.view_change {
                        self.settings_open = open;
                        self.checks.open &= !open;
                    }
                }
                Err(e) => self.fail(if open { "Couldn't open settings" } else { "Couldn't return to Home" }, e),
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
            Op::AskDeclined => {}
            Op::Change => {
                self.saving = false;
                match r {
                    Ok(v) if self.changes.is_empty() => self.status_from(shown, v),
                    Ok(_) => self.next_change(),
                    Err(e) => {
                        // The rest were made on top of this one.
                        self.changes.clear();
                        self.fail("Couldn't change that", e);
                    }
                }
            }
            Op::UpdateCheck { id } => {
                if id != self.updates.runs {
                    return;
                }
                let result = match r {
                    Ok(v) => serde_json::from_value::<ReleaseCheck>(v).unwrap_or_default(),
                    Err(e) => ReleaseCheck { error: Some(e), ..Default::default() },
                };
                self.updates.checking = false;
                if let Some(e) = &result.error {
                    self.updates.clock.failed();
                    // The version found before can still be installed.
                    if !self.releases().is_empty() {
                        if self.updates.asked {
                            self.fail("Couldn't check for updates", e.clone());
                        }
                        return;
                    }
                }
                self.updates.check = Some(result);
                self.checks.stale |= self.updates.checked_at.is_none();
                self.updates.checked_at = Some(self.host.clock());
                self.updates.checked = Some(Instant::now());
            }
            Op::Install => {
                match r {
                    Ok(v) => self.status_from(shown, v),
                    Err(e) => self.fail("Couldn't update Remote Connect", e),
                }
                self.updates.installing = false;
                self.updates.log_open = false;
            }
            Op::Open(title) => {
                if let Err(e) = r {
                    self.fail(title, e);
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
                    Ok(v) => self.status_from(shown, v),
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
                        self.status_from(shown, v);
                        self.edit_open = false;
                    }
                    Err(e) => self.edit.error = e,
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
            Op::SetupAdvance => {
                let Some(setup) = &mut self.setup else { return };
                setup.busy = false;
                match r {
                    Ok(v) => {
                        setup.step += 1;
                        self.focus_next = Some("setup-heading");
                        self.status_from(shown, v);
                    }
                    Err(e) => setup.error = e,
                }
            }
            Op::SetupFinish => {
                if let Some(setup) = &mut self.setup {
                    setup.busy = false;
                }
                match r {
                    Ok(v) => self.status_from(shown, v),
                    Err(e) => {
                        if let Some(setup) = &mut self.setup {
                            setup.error = e;
                        }
                    }
                }
            }
            Op::LevelNotice => {
                self.level.notice_busy = None;
                match r {
                    Ok(v) => self.status_from(shown, v),
                    Err(e) => self.level.notice_error = e,
                }
            }
            Op::LevelOffer => {
                self.level.offer_busy = None;
                match r {
                    Ok(v) => self.status_from(shown, v),
                    Err(e) => self.level.offer_error = e,
                }
            }
            Op::LevelChange { raising } => {
                self.level.busy = false;
                match r {
                    Ok(v) => {
                        self.status_from(shown, v);
                        self.level.open = false;
                        self.focus_level(ctl);
                        if !raising {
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
                    Ok(v) => self.status_from(shown, v),
                    Err(e) => self.fail("Couldn't lock the level", e),
                }
            }
            Op::Restart => {
                // It worked: this window closes in a moment.
                if let Err(e) = r {
                    self.level.restarting = false;
                    self.level.restart_open = false;
                    self.fail("Couldn't restart Remote Connect", e);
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
                            self.fail("The driver is still installed", "Administrator approval was declined.");
                        } else {
                            self.tell(if res.restart == Some(true) { "Restart Windows to finish removing the driver" } else { "Driver removed" });
                        }
                        self.level.offer_removal = false;
                    }
                    Err(e) => self.fail("Couldn't remove the driver", e),
                }
            }
            Op::Checks => {
                self.checks.busy = None;
                match r {
                    Ok(v) => {
                        self.checks.results = serde_json::from_value(v).ok();
                        self.checks.at = Some(self.host.clock());
                    }
                    Err(e) if self.checks.open => self.fail("Couldn't run the tests", e),
                    Err(_) => {}
                }
            }
            Op::Report => match r {
                Ok(v) => self.report.text = v.as_str().map(String::from),
                Err(e) => {
                    self.report.open = false;
                    self.fail("Couldn't write the report", e);
                }
            },
            Op::Fix => {
                self.checks.busy = None;
                self.checks.fixing = None;
                match r {
                    Ok(v) => {
                        if let Some(s) = v.get("status") {
                            self.status_from(shown, s.clone());
                        }
                        if let Some(c) = v.get("checks") {
                            self.checks.results = serde_json::from_value(c.clone()).ok();
                            self.checks.at = Some(self.host.clock());
                            self.checks.stale = false;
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
        let (startup, awake) = (self.setup_startup(), self.setup_awake());
        let shown = self.shown;
        let (Some(setup), Some(status)) = (&mut self.setup, &self.status) else { return };
        setup.error.clear();
        match setup.step {
            0 => {
                setup.busy = true;
                let name = setup.name.trim().to_string();
                let changed = name != status.device.name;
                let args = json!({ "name": name, "kind": status.device.kind });
                self.job(move |h| Msg::Reply(shown, Op::SetupAdvance, if changed { h.invoke("edit_device", args) } else { Ok(Value::Null) }));
            }
            1 => {
                setup.step = 2;
                self.focus_next = Some("setup-heading");
            }
            _ => {
                setup.busy = true;
                let startup = (startup != status.startup).then_some(startup);
                let settings = (awake != status.settings.keep_awake).then(|| Settings { keep_awake: awake, ..status.settings.clone() });
                self.job(move |h| {
                    let r = (|| {
                        if let Some(enabled) = startup {
                            h.invoke("set_startup", json!({ "enabled": enabled }))?;
                        }
                        if let Some(settings) = settings {
                            h.invoke("save_settings", json!({ "settings": settings }))?;
                        }
                        h.invoke("finish_setup", json!({}))
                    })();
                    Msg::Reply(shown, Op::SetupFinish, r)
                });
            }
        }
    }

    pub fn setup_blocked(&self) -> bool {
        self.setup.as_ref().is_none_or(|s| s.busy || (s.step == 0 && s.name.trim().is_empty()))
    }

    fn apply_fixes(&mut self, ids: Vec<String>) {
        self.checks.busy = Some("fix");
        self.checks.fixing = Some(ids[0].clone()).filter(|_| ids.len() == 1);
        let shown = self.shown;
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
            Msg::Reply(shown, Op::Fix, Ok(json!({ "status": status, "checks": checks, "error": error })))
        });
    }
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
        if self.hidden_problem.is_some() && self.hidden_problem != self.problem() {
            self.hidden_problem = None;
        }
        self.reconcile();
        self.keep_checking();
        if self.checks.stale && self.checks.busy.is_none() && ctl.is_visible() && !self.show_setup() {
            self.run_checks();
        }
        self.tick_uptime(ctl);
        // As the settings say, also after a change the host didn't take.
        let appearance = self.status.as_ref().map(|s| Appearance::parse(&s.settings.appearance));
        if appearance != self.appearance {
            self.appearance = appearance;
            appearance.into_iter().for_each(|a| ctl.effect(Effect::Appearance(a)));
        }
        if std::mem::take(&mut self.consent_new) {
            ctl.effect(Effect::Show);
            ctl.after(Duration::from_secs(1), Msg::ConsentTick);
        }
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
        if focused && self.driver_visible() {
            self.call(Op::Driver, "vdd_status", json!({}), false);
            self.call(Op::VdPolicy, "virtual_display_status", json!({}), false);
        }
    }
}

impl HostView {
    fn handle(&mut self, msg: Msg, ctl: &mut Ctl<Msg>) {
        match msg {
            Msg::None => {}
            Msg::Start => self.start(ctl),
            Msg::Changed => {
                self.refresh();
            }
            Msg::ConsentTick => {
                if self.consent.prompt.is_some() {
                    self.consent.now = self.host.unix_time();
                    ctl.after(Duration::from_secs(1), Msg::ConsentTick);
                }
            }
            Msg::UpdateTick => ctl.after(UpdateClock::LOOK, Msg::UpdateTick),
            Msg::UptimeTick => self.uptime_timer = false,
            Msg::ToastTick => {
                let now = Instant::now();
                self.toasts.retain(|t| t.until.is_none_or(|u| u > now));
            }
            Msg::CloseToast(id) => self.toasts.retain(|t| t.id != id),
            Msg::HideProblem(p) => self.hidden_problem = Some(p),
            Msg::Minimize => ctl.effect(Effect::Minimize),
            Msg::Maximize => ctl.effect(Effect::ToggleMaximize),
            Msg::Close => ctl.effect(Effect::Close),
            Msg::HideUpdate(version) => self.hidden_update = Some(version),
            Msg::Reply(shown, op, r) => {
                let changes = op.changes_status();
                self.reply(shown, op, r, ctl);
                if changes {
                    self.refresh();
                }
            }
            Msg::OpenSettings => self.navigate(true),
            Msg::BackHome => self.navigate(false),
            Msg::Connections => {
                let on = self.status.as_ref().is_none_or(Status::stopped);
                self.act(Busy::Connections(on), "set_connections", if on { "Couldn't start" } else { "Couldn't stop" }, json!({ "enabled": on }), None);
            }
            Msg::StopAsk => {
                if self.in_use() {
                    self.stop_open = true;
                } else {
                    self.handle(Msg::Connections, ctl);
                }
            }
            Msg::StopCancel => self.stop_open = false,
            Msg::Reconnect => self.act(Busy::Reconnect, "reconnect", "Couldn't reconnect", json!({}), None),
            Msg::OpenDashboard => self.call(Op::Open("The dashboard didn't open"), "open_dashboard", json!({}), false),
            Msg::EditOpen(o) => self.edit_open = o,
            Msg::PairOpen(o) => {
                if !o && self.pair.busy {
                    return;
                }
                self.pair_open = o;
                if !o {
                    self.pair_link = None;
                    self.declined("pair");
                }
            }
            Msg::UnpairOpen(o) => {
                self.unpair_open = o;
                if !o {
                    self.declined("unpair");
                }
            }
            Msg::UnpairConfirm => {
                self.busy = Some(Busy::Unpair);
                self.call(Op::Unpair, "unpair", json!({}), true);
            }
            Msg::EndParticipant(id, name) => self.call(Op::EndParticipant(name), "end_participant", json!({ "id": id }), false),
            Msg::EndTerminal => self.call(Op::EndTerminal, "end_terminal", json!({}), false),
            Msg::VdToggle => {
                let enabled = !self.vd.is_some_and(|v| v.dashboard);
                self.vd_busy = true;
                self.call(Op::VdSet, "set_virtual_display_dashboard", json!({ "enabled": enabled }), false);
            }
            Msg::Startup => {
                let Some(s) = &mut self.status else { return };
                s.startup = !s.startup;
                let args = json!({ "enabled": s.startup });
                self.change("set_startup", args);
            }
            Msg::KeepAwake => self.change_settings(|s| s.keep_awake = !s.keep_awake),
            Msg::Notify => self.change_settings(|s| s.notify_viewers = !s.notify_viewers),
            Msg::Appearance(a) => {
                ctl.focus(Some(&format!("appearance-{}", a.name())));
                self.change_settings(|s| s.appearance = a.name().into());
            }
            Msg::AutoUpdate => self.change_settings(|s| s.check_updates = !s.check_updates),
            Msg::Info(key) => {
                self.info = key;
                if key.is_some() {
                    ctl.focus(Some(remote_ui::INFO_CLOSE));
                }
            }
            Msg::AskFirst => self.change_settings(|s| s.ask_before_connect = !s.ask_before_connect),
            Msg::Sound => self.change_settings(|s| s.allow.audio = !s.allow.audio),
            Msg::Displays => self.change_settings(|s| s.allow.displays = !s.allow.displays),
            Msg::ShareHealth => self.change_settings(|s| s.share_health = !s.share_health),
            Msg::AutoDisconnect => self.change_settings(|s| s.auto_disconnect = !s.auto_disconnect),
            Msg::LowerHidden => self.change_settings(|s| s.lower_hidden = !s.lower_hidden),
            Msg::WakeOthers => self.change_settings(|s| s.wake_others = !s.wake_others),
            Msg::Clipboard(way) => self.change_transfer(|t| (t.clipboard_in, t.clipboard_out) = ways(way)),
            Msg::Files(way) => self.change_transfer(|t| (t.files_in, t.files_out) = ways(way)),
            Msg::Terminal => {
                let Some(t) = self.status.as_mut().and_then(|s| s.terminal.as_mut()) else { return };
                t.allowed = !t.allowed;
                let args = json!({ "enabled": t.allowed });
                self.change("set_terminal_permission", args);
            }
            Msg::Power => {
                let Some(p) = self.status.as_mut().map(|s| &mut s.power_settings) else { return };
                let on = p.allowed.is_empty();
                p.allowed = if on { p.supported.clone() } else { vec![] };
                self.change("set_power_permission", json!({ "enabled": on }));
            }
            Msg::ShortcutRecord(on) => self.recording = on,
            Msg::Shortcut(keys) => {
                self.recording = false;
                self.change_settings(|s| s.stop_shortcut = keys);
            }
            Msg::Advanced => self.advanced = !self.advanced,
            Msg::CheckNow => self.run_update_check(true),
            Msg::LogOpen(o) => self.updates.log_open = o,
            Msg::InstallLatest => {
                let Some(target) = self.updates.shown.first().cloned() else { return };
                self.updates.installing = true;
                let check = self.updates.check.as_ref().and_then(|c| c.check);
                self.call(Op::Install, "install_update", json!({ "version": target.version, "check": check }), true);
            }
            Msg::OpenRelease => {
                if let Some(r) = self.updates.shown.first() {
                    self.call(Op::Open("GitHub didn't open"), "open_release", json!({ "url": r.url }), false);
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
            Msg::ConsentClipboard(id) | Msg::ConsentElevated(id) | Msg::ConsentAnswer(id, _) if self.consent.prompt.as_ref().is_none_or(|p| p.id != id) => {}
            Msg::ConsentClipboard(_) => self.consent.clipboard = !self.consent.clipboard,
            Msg::ConsentElevated(_) => self.consent.elevated = !self.consent.elevated,
            Msg::ConsentAnswer(_, allow) => {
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
            Msg::SetupStartup => {
                let on = !self.setup_startup();
                if let Some(s) = &mut self.setup {
                    s.startup = Some(on);
                }
            }
            Msg::SetupAwake => {
                let on = !self.setup_awake();
                if let Some(s) = &mut self.setup {
                    s.keep_awake = Some(on);
                }
            }
            Msg::SetupBack => {
                if let Some(s) = &mut self.setup {
                    s.error.clear();
                    // A paired computer has nothing to do on the step between.
                    let paired = self.status.as_ref().is_some_and(|s| s.paired);
                    s.step = if paired { 0 } else { s.step.saturating_sub(1) };
                    self.focus_next = Some("setup-heading");
                }
            }
            Msg::SetupNext => {
                if !self.setup_blocked() {
                    self.setup_advance();
                }
            }
            Msg::LevelNotice(allow) => {
                self.level.notice_busy = Some(allow);
                self.level.notice_error.clear();
                let shown = self.shown;
                self.job(move |h| {
                    let r = (|| {
                        if allow {
                            h.invoke("set_level", json!({ "level": "administrative" }))?;
                        }
                        h.invoke("dismiss_level_notice", json!({}))
                    })();
                    Msg::Reply(shown, Op::LevelNotice, r)
                });
            }
            Msg::LevelOffer(apply) => {
                self.level.offer_busy = Some(apply);
                self.level.offer_error.clear();
                // The notice about the level waits behind the offer, and this answers it too.
                let notice = self.status.as_ref().is_some_and(|s| !s.level_notice.is_empty());
                let shown = self.shown;
                self.job(move |h| {
                    let mut r = h.invoke("answer_level_offer", json!({ "apply": apply }));
                    if notice && r.is_ok() {
                        r = h.invoke("dismiss_level_notice", json!({}));
                    }
                    Msg::Reply(shown, Op::LevelOffer, r)
                });
            }
            Msg::LevelAsk(c) => {
                if !self.level_pickable(c) {
                    return;
                }
                if self.status.as_ref().is_some_and(|s| s.level != s.level_saved && s.level_saved == c) {
                    self.level.restart_open = true;
                    ctl.focus(Some("restart-cancel"));
                    return;
                }
                self.level.choice = c.to_string();
                self.level.open = true;
                // Enter must not allow more by accident.
                ctl.focus(Some(if self.level_raises() { "level-cancel" } else { "level-save" }));
            }
            Msg::LevelCancel => {
                self.level.open = false;
                self.focus_level(ctl);
            }
            Msg::LevelChange => {
                let raising = self.level_raises();
                self.level.busy = true;
                self.call(Op::LevelChange { raising }, "set_level", json!({ "level": self.level.choice }), false);
            }
            Msg::LevelRestore => {
                let Some(s) = &self.status else { return };
                let level = json!({ "level": s.level_saved });
                self.level.busy = true;
                self.call(Op::LevelChange { raising: true }, "set_level", level, false);
            }
            Msg::RestartAsk => {
                if self.in_use() {
                    self.level.restart_open = true;
                    ctl.focus(Some("restart-cancel"));
                } else {
                    self.restart();
                }
            }
            Msg::RestartCancel => {
                self.level.restart_open = false;
                ctl.focus(Some(if self.checks.open { "fix-level" } else { "restart" }));
            }
            Msg::RestartConfirm => self.restart(),
            Msg::Prompts => {
                let on = !self.status.as_ref().is_some_and(|s| s.permission_prompts);
                self.act(Busy::Prompts, "set_permission_prompts", if on { "Couldn't turn on permission prompts" } else { "Couldn't turn off permission prompts" },
                    json!({ "enabled": on }), on.then_some("Enter the code from the other window in the dashboard"));
            }
            Msg::LockScreen => {
                let on = !self.status.as_ref().is_some_and(|s| s.lock_screen);
                self.act(Busy::LockScreen, "set_lock_screen", if on { "Couldn't turn on remote use of the lock screen" } else { "Couldn't turn off remote use of the lock screen" },
                    json!({ "enabled": on }), None);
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
            Msg::ChecksOpen(o) => {
                self.checks.open = o;
                self.checks.log = false;
                self.focus_next = Some(if o { "page-heading" } else { "open-diagnostics" });
                if o && self.checks.busy.is_none() {
                    self.run_checks();
                }
            }
            Msg::TestLog(o) => self.checks.log = o,
            Msg::TestLogCopy => {
                if let Some(text) = view::test_log_text(self) {
                    ctl.effect(Effect::Copy(text));
                    self.checks.log = false;
                    self.tell("Log copied");
                }
            }
            Msg::ReportOpen(o) => {
                self.report = Report { open: o, text: None };
                if o {
                    self.call(Op::Report, "report", json!({}), false);
                }
            }
            Msg::ReportCopy => {
                if let Some(text) = self.report.text.take() {
                    ctl.effect(Effect::Copy(text));
                    self.report.open = false;
                    self.tell("Report copied");
                }
            }
            Msg::RunChecks => self.run_checks(),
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
        }
    }
}

/// The two directions of copy and paste, or of files: to this computer, from it.
fn ways(way: &str) -> (bool, bool) {
    (matches!(way, "both" | "in"), matches!(way, "both" | "out"))
}
