//! What the host reports, as the window reads it: the JSON the host's commands answer with (src/main.rs and the
//! modules it names). Missing fields take defaults, so an older or newer host still draws.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Device {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub synced: bool,
}

/// What a viewer may do. The dashboard grants it per stream; this computer's allow list narrows it.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Permissions {
    pub input: bool,
    pub elevated: bool,
    pub displays: bool,
    pub clipboard: bool,
    pub files: bool,
    pub audio: bool,
}

/// This computer's own choices (src/settings.rs). Unknown fields are kept and sent back on save.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub stop_shortcut: Option<String>,
    pub allow_connections: bool,
    pub keep_awake: bool,
    pub notify_viewers: bool,
    pub ask_before_connect: bool,
    pub auto_disconnect: bool,
    pub lower_hidden: bool,
    pub share_health: bool,
    pub wake_others: bool,
    pub allow: Permissions,
    /// Look for updates by itself.
    pub check_updates: bool,
    /// "system", "light" or "dark".
    pub appearance: String,
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Adapter {
    pub magic: String,
    pub armed: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WakeStatus {
    pub adapters: Option<Vec<Adapter>>,
    pub fast_startup: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PowerSettings {
    pub editable: bool,
    pub allowed: Vec<String>,
    pub supported: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalActive {
    pub owner: String,
    pub since: f64,
}

/// The owner's remote terminal (src/terminal.rs).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalSettings {
    pub editable: bool,
    pub allowed: bool,
    pub supported: bool,
    pub elevated: bool,
    pub active: Option<TerminalActive>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Participant {
    pub id: String,
    pub name: String,
    pub seat: String,
    /// What they can do now: "view", "control" or "administrative".
    pub access: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub device: Device,
    pub system_name: String,
    pub running: bool,
    pub setup_complete: bool,
    pub connected: bool,
    pub availability_seconds: Option<u64>,
    pub paired: bool,
    pub streaming: bool,
    pub viewer: Option<String>,
    pub participants: Vec<Participant>,
    pub startup: bool,
    pub held: bool,
    /// Someone is connected or asking to: the host takes only changes that allow less.
    pub occupied: bool,
    /// The connection waiting for the person here.
    pub prompt: Option<Prompt>,
    pub settings: Settings,
    pub settings_problem: Option<String>,
    pub build_channel: String,
    pub power_settings: PowerSettings,
    pub transfer: TransferPolicy,
    pub terminal: Option<TerminalSettings>,
    pub wake: Option<WakeStatus>,
    /// Why the dashboard can't be reached.
    pub problem: Option<String>,
    /// Reconnect was chosen and is still trying.
    pub retrying: bool,
    /// Why this computer couldn't share its screen.
    pub engine_problem: Option<String>,
    pub dashboard: Option<String>,
    pub dashboard_fixed: bool,
    pub level: String,
    pub level_saved: String,
    pub level_unlocked: bool,
    /// Remote answers to Windows permission prompts: on, working, and whether this build can.
    pub permission_prompts: bool,
    pub permission_prompts_ready: bool,
    pub permission_prompts_available: bool,
    /// People with Administrative access may use the lock screen.
    pub lock_screen: bool,
    pub level_offer: Option<String>,
    pub pending_link: bool,
    /// What a remote-connect command in a terminal waits for the person here to confirm.
    pub ask: Option<Ask>,
    pub ask_first: bool,
    pub temporary: bool,
    pub level_notice: Vec<String>,
}

impl Status {
    /// Nobody can connect until the person here chooses Start: after Stop, or after `remote-connect disconnect`.
    pub fn stopped(&self) -> bool {
        self.held || !self.settings.allow_connections
    }

    /// Switches an earlier version had beside the level still take something away from it. Setting the level again
    /// clears them.
    pub fn narrowed(&self) -> bool {
        let a = &self.settings.allow;
        (self.level != "view" && !a.input) || (self.level == "administrative" && !a.elevated)
    }
}

/// A question from the remote-connect command: "pair", "unpair" or "unblock".
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Ask {
    pub id: u64,
    pub what: String,
}

/// A pairing code or link checked by the host and held for "Pair with <host>?".
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PairLink {
    pub source: String,
    pub origin: String,
    pub host: String,
    pub confirmation: String,
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Fix {
    pub id: String,
    pub label: String,
    pub needs_confirmation: bool,
    pub needs_admin: bool,
}

/// One result of Run tests (src/checks.rs).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TestResult {
    pub id: String,
    pub area: String,
    pub title: String,
    pub status: String,
    pub detail: String,
    /// What the test did, line by line, for View log. Without names, addresses and secrets.
    pub log: Vec<String>,
    pub fix: Option<Fix>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TransferPolicy {
    pub clipboard_in: bool,
    pub clipboard_out: bool,
    pub files_in: bool,
    pub files_out: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct VirtualDisplayPolicy {
    pub dashboard: bool,
    pub supported: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DriverResult {
    pub status: String,
    pub code: Option<i64>,
    pub restart: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RestartResult {
    pub status: String,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Release {
    pub version: String,
    pub name: String,
    pub url: String,
    pub published_at: Option<String>,
    pub notes: String,
    pub channel: Option<String>,
}

/// The update check, plus whether this build installs it and which check it was.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ReleaseCheck {
    pub current: String,
    pub build_channel: Option<String>,
    pub releases: Vec<Release>,
    pub error: Option<String>,
    pub blocked: Option<String>,
    pub installable: Option<bool>,
    pub check: Option<u64>,
}

/// A connection waiting for the person here (src/consent.rs).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Prompt {
    pub id: String,
    pub viewer: String,
    pub access: String,
    pub clipboard: bool,
    pub elevated: bool,
    pub expires_at: f64,
}
