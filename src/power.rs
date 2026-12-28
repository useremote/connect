//! Restart, sleep and shut down, asked for by the dashboard's owner.
//!
//! Nothing here runs a command the dashboard names. The dashboard can only ask for one of three fixed
//! actions, and this computer decides:
//!
//! - **Local choice.** A missing power.json defaults to on. Invalid data or an unknown folder denies access.
//!   The file is checked against the permissions pinned at launch or explicitly saved in Settings.
//! - **Emergency lock.** While the lock is on, every request is refused, and the lock is checked again just
//!   before acting.
//! - **Replay and expiry.** Each request carries a random id and an expiry. An id seen before, an expiry in
//!   the past, or one too far ahead is refused.
//! - **No force, no elevation.** Restart and shut down use Windows' own `shutdown.exe` from the system
//!   folder without `/f`, so open apps may still hold the computer up. Sleep asks Windows to suspend. Both run
//!   as the signed-in user: nothing changes token privileges, asks for administrator rights or ends processes.
//!
//! `REMOTE_POWER_DRY_RUN=1` logs accepted actions without performing them in development. Tests use a mock
//! executor and never compile the Windows executor into the test binary.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Restart,
    Sleep,
    Shutdown,
}

impl Action {
    pub const ALL: [Action; 3] = [Action::Restart, Action::Sleep, Action::Shutdown];

    /// Only these exact names, as the dashboard sends them.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "restart" => Some(Self::Restart),
            "sleep" => Some(Self::Sleep),
            "shutdown" => Some(Self::Shutdown),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::Sleep => "sleep",
            Self::Shutdown => "shutdown",
        }
    }

    /// The window's event log entry when the dashboard's request is accepted.
    pub fn event(self) -> &'static str {
        match self {
            Self::Restart => "restart requested by the dashboard",
            Self::Sleep => "sleep requested by the dashboard",
            Self::Shutdown => "shut down requested by the dashboard",
        }
    }
}

/// Longest a request may live. The host also checks the deadline again before acting.
const MAX_LIFETIME_MS: u64 = 60_000;
/// Time for the answer to reach the dashboard before the computer goes down.
const GRACE: Duration = Duration::from_secs(3);
const REMEMBERED: usize = 64;

/// The app config folder, set once at launch. Unset means no action is allowed.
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

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OptIn {
    allow: Vec<String>,
}

/// Only called by the desktop window while capture is stopped when enabling an action.
pub fn save_permission(dir: Option<&Path>, action: Action, enabled: bool) -> Result<(), String> {
    static SAVE: Mutex<()> = Mutex::new(());
    let _save = SAVE.lock().unwrap();
    let dir = dir.ok_or("Remote Connect cannot locate the power settings.")?;
    if enabled && !executor().supports(action) {
        return Err("This computer doesn't support that power action.".into());
    }
    let mut allowed = opted_in(Some(dir));
    allowed.retain(|a| *a != action);
    if enabled {
        allowed.push(action);
    }
    let config = OptIn {
        allow: allowed.into_iter().map(|a| a.name().into()).collect(),
    };
    let write = || -> Result<(), Box<dyn std::error::Error>> {
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut file, &config)?;
        file.flush()?;
        file.persist(dir.join("power.json"))?;
        Ok(())
    };
    write().map_err(|e| format!("Couldn't save the power setting: {e}"))?;
    let saved = Action::ALL.into_iter().filter(|a| config.allow.iter().any(|n| n == a.name())).collect();
    ceiling().insert(dir.to_path_buf(), saved);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSettings {
    editable: bool,
    allowed: Vec<&'static str>,
    supported: Vec<&'static str>,
}

/// Whether this computer can do it at all.
pub fn supported(action: Action) -> bool {
    executor().supports(action)
}

pub fn local_settings(dir: Option<&Path>) -> LocalSettings {
    LocalSettings {
        editable: dir.is_some(),
        allowed: opted_in(dir).into_iter().map(Action::name).collect(),
        supported: Action::ALL
            .into_iter()
            .filter(|&a| supported(a))
            .map(Action::name)
            .collect(),
    }
}

/// The actions `power.json` allows. A missing file uses the default.
/// The app's own folder is pinned at launch: from then on the file can only narrow what it allowed then or
/// what the window saved since, so an edit behind the window's back (by a viewer typing on this desktop,
/// say) never adds an action.
/// The machine-wide level (level.rs) caps it too: View only allows no power action.
pub fn opted_in(dir: Option<&Path>) -> Vec<Action> {
    let Some(dir) = dir else { return Vec::new() };
    if !crate::level::current().allows_power() {
        return Vec::new();
    }
    let on_disk = read(dir);
    match ceiling().get(dir) {
        Some(allowed) => on_disk.into_iter().filter(|a| allowed.contains(a)).collect(),
        None => on_disk,
    }
}

fn read(dir: &Path) -> Vec<Action> {
    let path = dir.join("power.json");
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Action::ALL.to_vec(),
        Err(_) => return Vec::new(),
    };
    let Ok(opt_in) = serde_json::from_slice::<OptIn>(&bytes) else {
        return Vec::new();
    };
    Action::ALL
        .into_iter()
        .filter(|a| opt_in.allow.iter().any(|n| n == a.name()))
        .collect()
}

fn ceiling() -> std::sync::MutexGuard<'static, std::collections::HashMap<PathBuf, Vec<Action>>> {
    static CEILING: OnceLock<Mutex<std::collections::HashMap<PathBuf, Vec<Action>>>> = OnceLock::new();
    CEILING.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// What performs an action. Tests use a recorder; only release and debug builds of the app get Windows'.
pub trait Executor: Sync {
    fn supports(&self, action: Action) -> bool;
    fn run(&self, action: Action) -> Result<(), String>;
}

/// The actions to offer the dashboard now: allowed here, possible on this computer, and not under the lock.
pub fn advertised() -> Vec<&'static str> {
    offered(
        DIR.get().map(PathBuf::as_path),
        crate::settings::stopped(),
        executor(),
    )
}

fn offered(dir: Option<&Path>, stopped: bool, executor: &dyn Executor) -> Vec<&'static str> {
    if stopped {
        return Vec::new();
    }
    opted_in(dir)
        .into_iter()
        .filter(|a| executor.supports(*a))
        .map(Action::name)
        .collect()
}

/// Request ids already answered, so a repeated request is refused.
#[derive(Default)]
struct Seen(HashMap<String, u64>);

impl Seen {
    fn insert(&mut self, id: &str, now: u64, expires: u64) -> Result<(), &'static str> {
        // Keep ids through the longest window in which the same message could arrive with a new deadline.
        self.0.retain(|_, until| *until > now);
        if self.0.contains_key(id) {
            return Err("This request was already answered.");
        }
        if self.0.len() >= REMEMBERED {
            return Err("Too many power requests.");
        }
        self.0.insert(
            id.to_owned(),
            expires.max(now.saturating_add(MAX_LIFETIME_MS)),
        );
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Accept(Action),
    Refuse(&'static str),
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// When a request stops counting, on this computer's clock. Newer dashboards send `ttlMs`, a lifetime
/// measured from arrival, so a host clock that disagrees with the dashboard's can't refuse or stretch it.
/// Older dashboards send only the absolute `expiresAt`.
fn deadline(data: &Value, now: u64) -> Option<u64> {
    match data["ttlMs"].as_u64() {
        Some(ttl) => Some(now.saturating_add(ttl)),
        None => data["expiresAt"].as_u64(),
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Checks one request. `linked` is false before the dashboard confirms this computer or while it is removing it.
fn decide(
    data: &Value,
    linked: bool,
    stopped: bool,
    allowed: &[Action],
    executor: &dyn Executor,
    seen: &mut Seen,
    now: u64,
) -> Decision {
    let id = data["id"].as_str().unwrap_or_default();
    if !valid_id(id) {
        return Decision::Refuse("Invalid request.");
    }
    let Some(action) = data["action"].as_str().and_then(Action::parse) else {
        return Decision::Refuse("Unknown action.");
    };
    let Some(expires) = deadline(data, now) else {
        return Decision::Refuse("Invalid request.");
    };
    if expires <= now.saturating_add(GRACE.as_millis() as u64) {
        return Decision::Refuse("The request expired.");
    }
    // `ttlMs` counts from arrival, so a request stuck on a stalled link would still be fresh. The absolute
    // deadline still bounds that, with five minutes allowed for clocks that disagree.
    if data["expiresAt"].as_u64().is_some_and(|sent| sent.saturating_add(300_000) < now) {
        return Decision::Refuse("The request expired.");
    }
    if expires > now.saturating_add(MAX_LIFETIME_MS) {
        return Decision::Refuse("Invalid request.");
    }
    if let Err(reason) = seen.insert(id, now, expires) {
        return Decision::Refuse(reason);
    }
    if !linked {
        return Decision::Refuse("This computer is not connected to the dashboard.");
    }
    if stopped {
        return Decision::Refuse("Connections are stopped on this computer.");
    }
    if !allowed.contains(&action) {
        return Decision::Refuse("Not allowed on this computer.");
    }
    if !executor.supports(action) {
        return Decision::Refuse("Not supported on this computer.");
    }
    Decision::Accept(action)
}

/// Ids answered in this run, across reconnects.
static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();

/// The answer to send, and the action to perform once it is sent. Used by bridge.rs for `{"op":"power"}`.
pub fn handle(data: &Value, linked: bool, busy: bool) -> (String, Option<Action>) {
    let dir = DIR.get().map(PathBuf::as_path);
    let mut seen = SEEN.get_or_init(Mutex::default).lock().unwrap();
    let decision = decide(
        data,
        linked,
        crate::settings::stopped(),
        &opted_in(dir),
        executor(),
        &mut seen,
        now_ms(),
    );
    let decision = if busy && matches!(decision, Decision::Accept(_)) {
        Decision::Refuse("A power action is already scheduled.")
    } else {
        decision
    };
    answer(data, decision)
}

fn answer(data: &Value, decision: Decision) -> (String, Option<Action>) {
    // The id is echoed only when it is well formed, so nothing else reaches the dashboard.
    let id = data["id"]
        .as_str()
        .filter(|id| valid_id(id))
        .unwrap_or_default();
    match decision {
        Decision::Accept(action) => (
            json!({ "op": "power-result", "id": id, "result": "accepted" }).to_string(),
            Some(action),
        ),
        Decision::Refuse(reason) => (
            json!({ "op": "power-result", "id": id, "result": "refused", "reason": reason })
                .to_string(),
            None,
        ),
    }
}

/// A request is owned by the bridge session during its grace period.
pub struct Scheduled {
    pub ready: tokio::time::Instant,
    pub action: Action,
    expires: u64,
}

impl Scheduled {
    pub fn new(action: Action, request: &Value) -> Self {
        Self {
            ready: tokio::time::Instant::now() + GRACE,
            action,
            expires: deadline(request, now_ms()).unwrap_or_default(),
        }
    }

    pub fn run(self, held: bool) -> Result<(), String> {
        let allowed = opted_in(DIR.get().map(PathBuf::as_path));
        self.run_if_allowed(
            held || crate::settings::stopped(),
            &allowed,
            executor(),
            now_ms(),
        )
    }

    fn run_if_allowed(
        &self,
        blocked: bool,
        allowed: &[Action],
        executor: &dyn Executor,
        now: u64,
    ) -> Result<(), String> {
        if blocked
            || !allowed.contains(&self.action)
            || !executor.supports(self.action)
            || now >= self.expires
        {
            return Err(
                "Power request canceled because its permission or deadline changed.".into(),
            );
        }
        executor.run(self.action)
    }
}

#[cfg(test)]
fn executor() -> &'static dyn Executor {
    &tests::RECORDER
}

#[cfg(not(test))]
struct DryRun;

#[cfg(not(test))]
impl Executor for DryRun {
    fn supports(&self, _: Action) -> bool {
        true
    }
    fn run(&self, action: Action) -> Result<(), String> {
        eprintln!("REMOTE_POWER_DRY_RUN: would {}", action.name());
        Ok(())
    }
}

#[cfg(not(test))]
fn executor() -> &'static dyn Executor {
    if std::env::var_os("REMOTE_POWER_DRY_RUN").is_some_and(|v| v == "1") {
        return &DryRun;
    }
    #[cfg(windows)]
    return &win::Windows;
    #[cfg(not(windows))]
    return &Unsupported;
}

#[cfg(all(not(test), not(windows)))]
struct Unsupported;

#[cfg(all(not(test), not(windows)))]
impl Executor for Unsupported {
    fn supports(&self, _: Action) -> bool {
        false
    }
    fn run(&self, _: Action) -> Result<(), String> {
        Err("Not supported.".into())
    }
}

/// Never compiled into tests, so no test can restart, suspend or shut down the computer running it.
#[cfg(all(windows, not(test)))]
mod win {
    use super::{Action, Executor};
    use std::{
        mem::{offset_of, size_of},
        os::windows::{
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::CommandExt,
        },
        path::PathBuf,
        process::Command,
        ptr::null_mut,
    };
    use windows_sys::Win32::{
        Foundation::LUID,
        Security::{
            GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
            SE_SHUTDOWN_NAME, TOKEN_PRIVILEGES, TOKEN_QUERY, TokenPrivileges,
        },
        System::{
            Power::{IsPwrSuspendAllowed, SetSuspendState},
            SystemInformation::GetSystemDirectoryW,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    pub struct Windows;

    /// shutdown.exe from the system folder, never from PATH.
    fn shutdown_exe() -> Option<PathBuf> {
        let mut buffer = [0u16; 260];
        // SAFETY: the buffer is writable for its stated length.
        let n = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if n == 0 || n >= buffer.len() {
            return None;
        }
        let path = PathBuf::from(String::from_utf16(&buffer[..n]).ok()?).join("shutdown.exe");
        path.is_file().then_some(path)
    }

    /// Sleep requires an already enabled shutdown privilege. This only queries the current token.
    fn sleep_privilege_enabled() -> bool {
        // SAFETY: Windows writes into local variables and storage sized and aligned for token privileges.
        unsafe {
            let mut shutdown = LUID::default();
            if LookupPrivilegeValueW(std::ptr::null(), SE_SHUTDOWN_NAME, &mut shutdown) == 0 {
                return false;
            }
            let mut token = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let token = OwnedHandle::from_raw_handle(token);
            let mut bytes = 0;
            GetTokenInformation(
                token.as_raw_handle(),
                TokenPrivileges,
                null_mut(),
                0,
                &mut bytes,
            );
            let header = offset_of!(TOKEN_PRIVILEGES, Privileges);
            if (bytes as usize) < header {
                return false;
            }
            let entry = size_of::<LUID_AND_ATTRIBUTES>();
            let mut storage =
                vec![LUID_AND_ATTRIBUTES::default(); (bytes as usize).div_ceil(entry)];
            let privileges = storage.as_mut_ptr().cast::<TOKEN_PRIVILEGES>();
            if GetTokenInformation(
                token.as_raw_handle(),
                TokenPrivileges,
                privileges.cast(),
                bytes,
                &mut bytes,
            ) == 0
            {
                return false;
            }
            let count = std::ptr::addr_of!((*privileges).PrivilegeCount).read() as usize;
            if (bytes as usize) < header || count > (bytes as usize - header) / entry {
                return false;
            }
            let first = privileges
                .cast::<u8>()
                .add(header)
                .cast::<LUID_AND_ATTRIBUTES>();
            std::slice::from_raw_parts(first, count).iter().any(|p| {
                p.Luid.LowPart == shutdown.LowPart
                    && p.Luid.HighPart == shutdown.HighPart
                    && p.Attributes & SE_PRIVILEGE_ENABLED != 0
            })
        }
    }

    impl Executor for Windows {
        fn supports(&self, action: Action) -> bool {
            match action {
                Action::Restart | Action::Shutdown => shutdown_exe().is_some(),
                // SAFETY: no arguments; reads the power capabilities.
                Action::Sleep => (unsafe { IsPwrSuspendAllowed() }) && sleep_privilege_enabled(),
            }
        }

        fn run(&self, action: Action) -> Result<(), String> {
            let flag = match action {
                Action::Restart => "/r",
                Action::Shutdown => "/s",
                Action::Sleep => {
                    // Sleep, not hibernate, with wake events left on. No privilege is adjusted: Windows refuses
                    // when the signed-in user may not suspend the computer.
                    // SAFETY: plain flags.
                    return if unsafe { SetSuspendState(false, false, false) } {
                        Ok(())
                    } else {
                        Err("Windows refused to sleep.".into())
                    };
                }
            };
            let exe = shutdown_exe().ok_or("shutdown.exe is missing.")?;
            // /t 0 keeps Windows from implying /f, which a longer timeout does. Apps may still block it.
            let status = Command::new(exe)
                .args([flag, "/t", "0"])
                .creation_flags(0x08000000)
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("Windows refused the power request ({status})."))
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Records what would have run. Supports restart and shut down, not sleep, like a desktop without S3.
    pub struct Recorder(pub Mutex<Vec<Action>>);

    impl Executor for Recorder {
        fn supports(&self, action: Action) -> bool {
            action != Action::Sleep
        }
        fn run(&self, action: Action) -> Result<(), String> {
            self.0.lock().unwrap().push(action);
            Ok(())
        }
    }

    pub static RECORDER: Recorder = Recorder(Mutex::new(Vec::new()));

    const NOW: u64 = 1_800_000_000_000;

    fn request(id: &str, action: &str, expires: u64) -> Value {
        json!({ "op": "power", "id": id, "action": action, "expiresAt": expires })
    }

    fn id(n: u8) -> String {
        format!("{n:032x}")
    }

    fn opt_in(dir: &Path, body: &str) {
        fs::write(dir.join("power.json"), body).unwrap();
    }

    #[test]
    fn actions_match_the_protocol_folder() {
        assert_eq!(crate::shared_protocol()["power"]["actions"], json!(Action::ALL.map(Action::name)));
    }

    #[test]
    fn a_pinned_folder_is_never_widened_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        opt_in(dir.path(), r#"{"allow":["restart"]}"#);
        pin(dir.path());
        opt_in(dir.path(), r#"{"allow":["restart","sleep","shutdown"]}"#);
        assert_eq!(opted_in(Some(dir.path())), vec![Action::Restart], "an edit behind the window's back adds nothing");
        opt_in(dir.path(), r#"{"allow":[]}"#);
        assert!(opted_in(Some(dir.path())).is_empty(), "the file still narrows");
        opt_in(dir.path(), r#"{"allow":["restart"]}"#);
        assert_eq!(opted_in(Some(dir.path())), vec![Action::Restart]);
    }

    #[test]
    fn opt_in_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            opted_in(None).is_empty(),
            "no settings folder allows nothing"
        );
        assert!(
            opted_in(Some(dir.path())) == Action::ALL,
            "missing file enables all actions"
        );
        opt_in(dir.path(), "{not json");
        assert!(
            opted_in(Some(dir.path())).is_empty(),
            "a damaged file allows nothing"
        );
        opt_in(dir.path(), r#"{"allow":["restart"],"extra":true}"#);
        assert!(
            opted_in(Some(dir.path())).is_empty(),
            "an unexpected shape allows nothing"
        );
        opt_in(dir.path(), r#"{"allow":"restart"}"#);
        assert!(opted_in(Some(dir.path())).is_empty());
        opt_in(
            dir.path(),
            r#"{"allow":["restart","Shutdown","rm -rf","sleep"]}"#,
        );
        assert_eq!(
            opted_in(Some(dir.path())),
            vec![Action::Restart, Action::Sleep],
            "exact names only"
        );
        fs::remove_file(dir.path().join("power.json")).unwrap();
        assert!(
            opted_in(Some(dir.path())) == Action::ALL,
            "missing file uses defaults"
        );
    }

    #[test]
    fn offers_only_allowed_supported_actions_outside_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(offered(Some(dir.path()), false, &RECORDER), ["restart", "shutdown"]);
        opt_in(dir.path(), r#"{"allow":["restart","sleep","shutdown"]}"#);
        assert_eq!(
            offered(Some(dir.path()), false, &RECORDER),
            vec!["restart", "shutdown"],
            "sleep isn't supported here"
        );
        assert!(
            offered(Some(dir.path()), true, &RECORDER).is_empty(),
            "nothing under the lock"
        );
    }

    #[test]
    fn changes_only_the_selected_local_permission() {
        let dir = tempfile::tempdir().unwrap();
        opt_in(dir.path(), r#"{"allow":[]}"#);
        let dir = Some(dir.path());
        assert!(local_settings(dir).allowed.is_empty());
        assert!(save_permission(None, Action::Restart, true).is_err());
        assert!(save_permission(dir, Action::Sleep, true).is_err());
        save_permission(dir, Action::Restart, true).unwrap();
        save_permission(dir, Action::Shutdown, true).unwrap();
        assert_eq!(local_settings(dir).allowed, ["restart", "shutdown"]);
        save_permission(dir, Action::Restart, false).unwrap();
        assert_eq!(local_settings(dir).allowed, ["shutdown"]);
        save_permission(dir, Action::Shutdown, false).unwrap();
        assert!(local_settings(dir).allowed.is_empty());
    }

    #[test]
    fn relative_lifetime_ignores_clock_skew() {
        let mut seen = Seen::default();
        // The dashboard's clock is an hour ahead: its absolute deadline looks too far away here.
        let skewed = json!({ "op": "power", "id": id(9), "action": "restart",
            "expiresAt": NOW + 3_600_000, "ttlMs": 10_000 });
        assert_eq!(
            decide(&skewed, true, false, &[Action::Restart], &RECORDER, &mut seen, NOW),
            Decision::Accept(Action::Restart)
        );
        let too_long = json!({ "op": "power", "id": id(10), "action": "restart", "ttlMs": MAX_LIFETIME_MS + 1 });
        assert_eq!(
            decide(&too_long, true, false, &[Action::Restart], &RECORDER, &mut seen, NOW),
            Decision::Refuse("Invalid request.")
        );
        let stale = json!({ "op": "power", "id": id(12), "action": "restart", "expiresAt": NOW - 600_000, "ttlMs": 10_000 });
        assert_eq!(
            decide(&stale, true, false, &[Action::Restart], &RECORDER, &mut seen, NOW),
            Decision::Refuse("The request expired.")
        );
        let too_short = json!({ "op": "power", "id": id(11), "action": "restart", "ttlMs": 1_000 });
        assert_eq!(
            decide(&too_short, true, false, &[Action::Restart], &RECORDER, &mut seen, NOW),
            Decision::Refuse("The request expired.")
        );
    }

    #[test]
    fn checks_permission_and_expiry_again_before_execution() {
        let recorder = Recorder(Mutex::new(Vec::new()));
        let pending = Scheduled::new(Action::Restart, &request(&id(1), "restart", NOW));
        let allowed = [Action::Restart];
        assert!(
            pending
                .run_if_allowed(true, &allowed, &recorder, NOW - 1)
                .is_err()
        );
        assert!(
            pending
                .run_if_allowed(false, &[], &recorder, NOW - 1)
                .is_err()
        );
        assert!(
            pending
                .run_if_allowed(false, &allowed, &recorder, NOW)
                .is_err()
        );
        assert!(recorder.0.lock().unwrap().is_empty());
        assert!(
            pending
                .run_if_allowed(false, &allowed, &recorder, NOW - 1)
                .is_ok()
        );
        assert_eq!(*recorder.0.lock().unwrap(), [Action::Restart]);
    }

    #[test]
    fn requests_are_checked_before_anything_is_accepted() {
        let all = [Action::Restart, Action::Sleep, Action::Shutdown];
        let mut seen = Seen::default();
        let mut check = |data: Value, linked: bool, stopped: bool, allowed: &[Action]| {
            decide(&data, linked, stopped, allowed, &RECORDER, &mut seen, NOW)
        };
        let soon = NOW + 30_000;
        assert_eq!(
            check(request(&id(1), "restart", soon), true, false, &all),
            Decision::Accept(Action::Restart)
        );
        assert_eq!(
            check(request(&id(1), "restart", soon), true, false, &all),
            Decision::Refuse("This request was already answered.")
        );
        assert_eq!(
            check(request(&id(2), "restart", NOW), true, false, &all),
            Decision::Refuse("The request expired.")
        );
        assert_eq!(
            check(
                request(&id(3), "restart", NOW + MAX_LIFETIME_MS + 1),
                true,
                false,
                &all
            ),
            Decision::Refuse("Invalid request.")
        );
        assert_eq!(
            check(
                json!({ "id": id(4), "action": "restart" }),
                true,
                false,
                &all
            ),
            Decision::Refuse("Invalid request.")
        );
        assert_eq!(
            check(request(&id(5), "format", soon), true, false, &all),
            Decision::Refuse("Unknown action.")
        );
        assert_eq!(
            check(request(&id(6), "shutdown /f", soon), true, false, &all),
            Decision::Refuse("Unknown action.")
        );
        assert_eq!(
            check(request("../../etc", "restart", soon), true, false, &all),
            Decision::Refuse("Invalid request.")
        );
        assert_eq!(
            check(
                request(&"AB".repeat(16), "restart", soon),
                true,
                false,
                &all
            ),
            Decision::Refuse("Invalid request.")
        );
        assert_eq!(
            check(request(&id(8), "restart", soon), false, false, &all),
            Decision::Refuse("This computer is not connected to the dashboard.")
        );
        assert_eq!(
            check(request(&id(9), "restart", soon), true, true, &all),
            Decision::Refuse("Connections are stopped on this computer.")
        );
        assert_eq!(
            check(
                request(&id(10), "restart", soon),
                true,
                false,
                &[Action::Shutdown]
            ),
            Decision::Refuse("Not allowed on this computer.")
        );
        assert_eq!(
            check(request(&id(11), "sleep", soon), true, false, &all),
            Decision::Refuse("Not supported on this computer.")
        );
        assert_eq!(
            check(request(&id(12), "shutdown", soon), true, false, &all),
            Decision::Accept(Action::Shutdown)
        );
        assert!(
            RECORDER.0.lock().unwrap().is_empty(),
            "deciding never performs an action"
        );
    }

    #[test]
    fn replay_memory_is_bounded_and_answers_echo_only_valid_ids() {
        let mut seen = Seen::default();
        for n in 0..REMEMBERED as u8 {
            assert!(seen.insert(&id(n), NOW, NOW + 1).is_ok());
        }
        assert_eq!(seen.0.len(), REMEMBERED);
        assert_eq!(
            seen.insert(&id(REMEMBERED as u8), NOW, NOW + 1),
            Err("Too many power requests.")
        );
        assert_eq!(
            seen.insert(&id(0), NOW + 1, NOW + 2),
            Err("This request was already answered.")
        );
        assert!(
            seen.insert(
                &id(REMEMBERED as u8),
                NOW + MAX_LIFETIME_MS,
                NOW + MAX_LIFETIME_MS + 1
            )
            .is_ok()
        );
        let (reply, action) = answer(
            &json!({ "id": "<script>" }),
            Decision::Refuse("Invalid request."),
        );
        let reply: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(
            (
                reply["op"].as_str(),
                reply["id"].as_str(),
                reply["result"].as_str()
            ),
            (Some("power-result"), Some(""), Some("refused"))
        );
        assert!(action.is_none());
        let (reply, action) = answer(&json!({ "id": id(1) }), Decision::Accept(Action::Restart));
        assert_eq!(
            serde_json::from_str::<Value>(&reply).unwrap()["result"],
            "accepted"
        );
        assert_eq!(action, Some(Action::Restart));
    }

    #[test]
    fn handle_refuses_without_a_settings_folder() {
        // DIR is never set in tests: nothing is allowed, whatever the dashboard asks.
        let (reply, action) = handle(&request(&id(1), "restart", now_ms() + 30_000), true, false);
        assert!(action.is_none());
        assert_eq!(
            serde_json::from_str::<Value>(&reply).unwrap()["result"],
            "refused"
        );
        assert!(advertised().is_empty());
    }
}
