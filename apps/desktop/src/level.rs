//! What people may do on this computer at most: View only, Control or Administrative.
//!
//! Two files set it, and the lower wins:
//! - A machine-wide ceiling in `%ProgramData%\Remote\host-policy.json` (`{"level":"administrative"}`), which only SYSTEM
//!   and Administrators can change and users can read. The installer writes it only for Administrative, and the window
//!   writes it whenever the level goes up, each through the elevated helper (installer-level.ps1) after a UAC prompt.
//! - This user's own narrowing in `host-level.json` beside settings.json, the same shape. The installer writes it for
//!   View only, and the window writes it whenever the level goes down, with no UAC prompt: it can only lower the level.
//!   Raising removes it once the machine file says the new level.
//!
//! Everything else this user can change (the allow list in settings.json, terminal.json, power.json, transfer.json)
//! only narrows it further.
//!
//! - View only: watching. No input, no clipboard or file changes, no terminal, no power actions.
//! - Control: input, clipboard and files as allowed, power as allowed. No administrator windows or Ctrl+Alt+Del
//!   (elevated input) and no terminal.
//! - Administrative: everything the other switches allow.
//!
//! A missing machine file is Control, the default for installs that never chose, and a missing user file narrows
//! nothing, so installs from before the user file keep their level. A machine file that exists but can't count is View
//! only (fail closed): unreadable or malformed, a link, or a file or folder that someone other than SYSTEM or
//! Administrators owns, since anyone can create a folder under ProgramData. A user file that exists but can't be read
//! is View only too. The level is read at launch and pinned like power.json. It is read again at most every few seconds
//! while in use (stream starts, health reports, requests): a change takes effect then when it narrows, and at the next
//! launch when it widens.
use crate::policy::Permissions;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    View,
    Control,
    Administrative,
}

/// Without a policy file.
pub const DEFAULT: Level = Level::Control;
/// A policy file that exists but can't count.
pub const UNTRUSTED: Level = Level::View;

impl Level {
    pub const ALL: [Level; 3] = [Level::View, Level::Control, Level::Administrative];

    pub fn name(self) -> &'static str {
        match self {
            Level::View => "view",
            Level::Control => "control",
            Level::Administrative => "administrative",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }

    /// This computer's allow list narrowed to the level. Clipboard and files here are the stream's: under View only
    /// nothing reaches this computer.
    pub fn clamp(self, allow: Permissions) -> Permissions {
        match self {
            Level::View => Permissions { input: false, elevated: false, clipboard: false, files: false, ..allow },
            Level::Control => Permissions { elevated: false, ..allow },
            Level::Administrative => allow,
        }
    }

    pub fn allows_terminal(self) -> bool {
        self == Level::Administrative
    }

    pub fn allows_power(self) -> bool {
        self != Level::View
    }

    /// Adding and changing files through the file manager, and files and clipboard text sent to this computer.
    pub fn allows_changes(self) -> bool {
        self != Level::View
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyFile {
    level: String,
}

/// The level a policy file's contents set, or None for anything else.
pub fn parse_file(bytes: &[u8]) -> Option<Level> {
    serde_json::from_slice::<PolicyFile>(bytes).ok().and_then(|f| Level::parse(&f.level))
}

/// `%ProgramData%\Remote\host-policy.json`, from Windows' known folder rather than the environment.
#[cfg(windows)]
pub fn path() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath}};
    let mut raw = std::ptr::null_mut();
    // SAFETY: a valid folder id and out pointer; the buffer is freed with CoTaskMemFree whatever the result.
    let dir = unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_ProgramData, 0, std::ptr::null_mut(), &mut raw) == 0;
        let dir = ok.then(|| {
            let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
            PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(raw, len)))
        });
        CoTaskMemFree(raw.cast());
        dir
    }?;
    Some(dir.join("Remote").join("host-policy.json"))
}

#[cfg(not(windows))]
pub fn path() -> Option<PathBuf> {
    None
}

/// The level the file at `path` sets: None when there is no file, UNTRUSTED when it can't count (module notes).
pub fn read(path: &Path) -> Option<Level> {
    read_checked(path, true)
}

fn read_checked(path: &Path, check_owner: bool) -> Option<Level> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => return Some(UNTRUSTED),
        Ok(_) => {}
    }
    if check_owner && !protected(path) {
        return Some(UNTRUSTED);
    }
    Some(fs::read(path).ok().and_then(|bytes| parse_file(&bytes)).unwrap_or(UNTRUSTED))
}

/// Whether the file and its folder are plain (no links) and owned by SYSTEM or Administrators.
#[cfg(windows)]
fn protected(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const REPARSE: u32 = 0x400;
    let Some(dir) = path.parent() else { return false };
    [dir, path].into_iter().all(|p| {
        fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & REPARSE == 0) && owned_by_administrators(p)
    })
}

#[cfg(not(windows))]
fn protected(_: &Path) -> bool {
    false
}

#[cfg(windows)]
fn owned_by_administrators(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{ERROR_SUCCESS, LocalFree},
        Security::{Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT}, IsWellKnownSid, OWNER_SECURITY_INFORMATION, WinBuiltinAdministratorsSid, WinLocalSystemSid},
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut owner = std::ptr::null_mut();
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: a NUL-terminated path and out pointers; the owner SID points into the descriptor, freed once after use.
    unsafe {
        if GetNamedSecurityInfoW(wide.as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, std::ptr::null_mut(),
            std::ptr::null_mut(), std::ptr::null_mut(), &mut descriptor) != ERROR_SUCCESS {
            return false;
        }
        let ok = !owner.is_null() && (IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0 || IsWellKnownSid(owner, WinLocalSystemSid) != 0);
        LocalFree(descriptor);
        ok
    }
}

/// None until read at launch. Unit tests that never read it get Administrative, so the other modules' own rules
/// are what their tests see; the app always reads it before anything is offered.
static CURRENT: Mutex<Option<Level>> = Mutex::new(None);
#[cfg(not(test))]
const UNSET: Level = DEFAULT;
#[cfg(test)]
const UNSET: Level = Level::Administrative;

/// Reads the level at launch. Later reads can only lower it (refresh).
pub fn init() {
    let level = saved();
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(level);
}

static LAST_READ: Mutex<Option<Instant>> = Mutex::new(None);
const REREAD: Duration = Duration::from_secs(5);

/// The level in force now. Once read at launch, the file is read again at most every REREAD, and only to lower it.
/// A missing file is ignored then: it is most likely the elevated step rewriting it, and it could only lower
/// Administrative to Control, which Settings applies at once anyway.
pub fn current() -> Level {
    let running = *CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(running) = running else { return UNSET };
    let due = {
        let mut last = LAST_READ.lock().unwrap_or_else(|e| e.into_inner());
        let due = last.is_none_or(|at| at.elapsed() >= REREAD);
        if due { *last = Some(Instant::now()); }
        due
    };
    if !due {
        return running;
    }
    // A missing machine file lowers nothing here (Administrative is the identity for the minimum).
    match (path().and_then(|p| read(&p)), user()) {
        (None, None) => running,
        (machine, user) => lower_to(combined(machine.unwrap_or(Level::Administrative), user)),
    }
}

/// What the machine file says now: DEFAULT without one.
fn machine() -> Level {
    path().and_then(|p| read(&p)).unwrap_or(DEFAULT)
}

/// This user's narrowing, beside settings.json.
pub const USER_FILE: &str = "host-level.json";
static USER_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The level this user's file in `dir` narrows to: None without one, View only when it can't be read (fail closed).
pub fn read_user(dir: &Path) -> Option<Level> {
    read_checked(&dir.join(USER_FILE), false)
}

/// Where this user's settings live, once known (at window setup), and lowers the level in force to the user file's.
pub fn use_user_dir(dir: &Path) {
    *USER_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
    refresh();
}

fn user() -> Option<Level> {
    let dir = USER_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    read_user(&dir)
}

/// What both files say now, the lower of the two. Higher than current() after an administrator raised it, until the
/// next launch.
pub fn saved() -> Level {
    combined(machine(), user())
}

/// The machine level narrowed by this user's, if any.
fn combined(machine: Level, user: Option<Level>) -> Level {
    user.map_or(machine, |u| machine.min(u))
}

/// What a change from `saved` to `target` needs: nothing, this user's file alone (lower), or the elevated helper
/// writing the machine file first (higher).
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    None,
    Lower,
    Raise,
}

pub fn change(saved: Level, target: Level) -> Change {
    match target.cmp(&saved) {
        std::cmp::Ordering::Equal => Change::None,
        std::cmp::Ordering::Less => Change::Lower,
        std::cmp::Ordering::Greater => Change::Raise,
    }
}

/// Saves this user's narrowing to `level`, at once and without an administrator: it can only lower the level.
pub fn lower_for_user(dir: &Path, level: Level) -> Result<(), String> {
    let file = dir.join(USER_FILE);
    let tmp = dir.join(format!("{USER_FILE}.tmp"));
    fs::create_dir_all(dir).and_then(|()| fs::write(&tmp, format!("{{\"level\":\"{}\"}}", level.name())))
        .and_then(|()| fs::rename(&tmp, &file))
        .map_err(|e| format!("Couldn't save the level: {e}"))
}

/// After the machine file was raised to `level`: drops this user's narrowing, or keeps it at `level` if the machine
/// file somehow says less (an administrator changed it meanwhile), so raising never lands above the machine file.
pub fn raised_for_user(dir: &Path, level: Level) -> Result<(), String> {
    let file = dir.join(USER_FILE);
    if machine() >= level {
        match fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("Couldn't save the level: {e}")),
            _ => Ok(()),
        }
    } else {
        lower_for_user(dir, machine())
    }
}

/// Reads the file again and lowers the level in force if it now says less. Returns the level in force.
pub fn refresh() -> Level {
    lower_to(saved())
}

fn lower_to(on_disk: Level) -> Level {
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let next = lowered(current.unwrap_or(UNSET), on_disk);
    *current = Some(next);
    next
}

/// The level in force after reading `on_disk` while `running` holds: never higher than at launch.
fn lowered(running: Level, on_disk: Level) -> Level {
    running.min(on_disk)
}

// ---------- telling people what the level turned off ----------

/// What `level` turns off that this Windows user had switched on, in words for the window.
pub fn lost(level: Level, terminal_on: bool, elevated_on: bool) -> Vec<&'static str> {
    let mut lost = Vec::new();
    if terminal_on && !level.allows_terminal() { lost.push("the remote terminal"); }
    if elevated_on && !level.clamp(Permissions::ALL).elevated { lost.push("administrator windows"); }
    lost
}

/// Beside settings.json: `pending` while the notice waits to be dismissed, `done` after, or when none was needed.
const NOTICE_FILE: &str = "level-notice";

/// Decides once, at the first launch that knows about levels, whether to tell this user what the level turned off.
/// Only installs from before levels (`existing`: this user had Remote Host data already) are told: a new install's
/// installer just asked. True the first time it is needed, so the caller also sends a Windows notification.
pub fn first_launch_notice(dir: &Path, existing: bool, lost: bool) -> bool {
    let path = dir.join(NOTICE_FILE);
    if fs::symlink_metadata(&path).is_ok() {
        return false;
    }
    let pending = existing && lost;
    let _ = fs::write(&path, if pending { "pending" } else { "done" });
    pending
}

pub fn notice_pending(dir: &Path) -> bool {
    fs::read_to_string(dir.join(NOTICE_FILE)).is_ok_and(|s| s.trim() == "pending")
}

pub fn dismiss_notice(dir: &Path) -> Result<(), String> {
    fs::write(dir.join(NOTICE_FILE), "done").map_err(|e| format!("Couldn't save that: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_known_levels() {
        assert_eq!(parse_file(br#"{"level":"view"}"#), Some(Level::View));
        assert_eq!(parse_file(br#"{"level":"control"}"#), Some(Level::Control));
        assert_eq!(parse_file(br#"{"level":"administrative"}"#), Some(Level::Administrative));
        for bad in [&br#"{"level":"Administrative"}"#[..], br#"{"level":"full"}"#, br#"{"level":"view","extra":1}"#, br#"{"level":2}"#, b"", b"administrative"] {
            assert_eq!(parse_file(bad), None, "{}", String::from_utf8_lossy(bad));
        }
        assert!(Level::View < Level::Control && Level::Control < Level::Administrative);
    }

    #[test]
    fn a_missing_file_is_control_and_a_bad_one_view_only() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("host-policy.json");
        assert_eq!(read_checked(&file, false), None, "missing: the default, Control");
        fs::write(&file, "{").unwrap();
        assert_eq!(read_checked(&file, false), Some(Level::View), "malformed fails closed");
        fs::write(&file, r#"{"level":"administrative"}"#).unwrap();
        assert_eq!(read_checked(&file, false), Some(Level::Administrative));
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert_eq!(read_checked(&file, false), Some(Level::View), "unreadable fails closed");
    }

    #[test]
    fn a_file_this_user_owns_is_view_only() {
        // Anyone can create a folder under ProgramData: only an administrator-owned policy counts, and one that
        // isn't fails closed.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("host-policy.json");
        fs::write(&file, r#"{"level":"administrative"}"#).unwrap();
        // An elevated process (GitHub's runners) makes files Administrators own: those count.
        if owned_by_administrators(&file) && owned_by_administrators(dir.path()) {
            assert_eq!(read(&file), Some(Level::Administrative), "an Administrators-owned policy counts");
        } else {
            println!("note: not elevated; an Administrators-owned policy can't be made here");
        }
        // The user's own SID as owner, as a standard user's or a filtered token's file has it.
        own_by_this_user(&file);
        assert!(!owned_by_administrators(&file));
        assert_eq!(read(&file), Some(Level::View));
        assert_eq!(read(&dir.path().join("none.json")), None);
    }

    #[cfg(windows)]
    fn own_by_this_user(path: &Path) {
        use std::os::windows::{ffi::OsStrExt, io::{AsRawHandle, FromRawHandle, OwnedHandle}};
        use windows_sys::Win32::{
            Foundation::ERROR_SUCCESS,
            Security::{Authorization::{SetNamedSecurityInfoW, SE_FILE_OBJECT}, GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER},
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a token handle owned here, an aligned buffer large enough for TOKEN_USER and its SID, and a
        // NUL-terminated path.
        unsafe {
            let mut raw = std::ptr::null_mut();
            assert_ne!(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw), 0);
            let token = OwnedHandle::from_raw_handle(raw);
            let mut buffer = [0u64; 32];
            let mut len = 0;
            assert_ne!(GetTokenInformation(token.as_raw_handle(), TokenUser, buffer.as_mut_ptr().cast(), size_of_val(&buffer) as u32, &mut len), 0);
            let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
            assert_eq!(SetNamedSecurityInfoW(wide.as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, user.User.Sid,
                std::ptr::null_mut(), std::ptr::null(), std::ptr::null()), ERROR_SUCCESS);
        }
    }

    #[cfg(not(windows))]
    fn own_by_this_user(_: &Path) {}

    #[cfg(not(windows))]
    fn owned_by_administrators(_: &Path) -> bool {
        false
    }

    #[test]
    fn levels_clamp_what_this_computer_allows() {
        let all = Permissions::ALL;
        let view = Level::View.clamp(all);
        assert!(!view.input && !view.elevated && !view.clipboard && !view.files && view.displays && view.audio);
        assert_eq!(view.engine_access(), "view");
        let control = Level::Control.clamp(all);
        assert_eq!(control, Permissions { elevated: false, ..all });
        assert_eq!(control.engine_access(), "user");
        assert_eq!(Level::Administrative.clamp(all), all);
        // Only narrows: a narrower allow list stays narrow.
        assert_eq!(Level::Administrative.clamp(Permissions::NONE), Permissions::NONE);
        // The stream gets what both the dashboard and the clamped list allow.
        assert!(!Permissions::ALL.and(Level::Control.clamp(all)).elevated);
        assert!(!Permissions::ALL.and(Level::View.clamp(all)).files);
        assert!(Level::Administrative.allows_terminal() && !Level::Control.allows_terminal() && !Level::View.allows_terminal());
        assert!(Level::Control.allows_power() && !Level::View.allows_power());
        assert!(Level::Control.allows_changes() && !Level::View.allows_changes());
    }

    #[test]
    fn earlier_installs_are_told_once_what_the_level_turned_off() {
        assert_eq!(lost(Level::Control, true, true), ["the remote terminal", "administrator windows"]);
        assert_eq!(lost(Level::Control, false, true), ["administrator windows"]);
        assert!(lost(Level::Administrative, true, true).is_empty());
        assert!(lost(Level::Control, false, false).is_empty());
        let dir = tempfile::tempdir().unwrap();
        assert!(!first_launch_notice(dir.path(), false, true), "a new install: its installer just asked");
        assert!(!notice_pending(dir.path()));
        assert!(!first_launch_notice(dir.path(), true, true), "decided once");
        let dir = tempfile::tempdir().unwrap();
        assert!(first_launch_notice(dir.path(), true, true));
        assert!(notice_pending(dir.path()));
        assert!(!first_launch_notice(dir.path(), true, true), "notified once");
        dismiss_notice(dir.path()).unwrap();
        assert!(!notice_pending(dir.path()));
    }

    #[test]
    fn this_users_file_only_lowers_the_machine_level() {
        assert_eq!(combined(Level::Control, None), Level::Control, "no user file: the machine level, as before");
        assert_eq!(combined(Level::Administrative, Some(Level::View)), Level::View);
        assert_eq!(combined(Level::Control, Some(Level::Administrative)), Level::Control, "a user file never raises");
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_user(dir.path()), None);
        lower_for_user(dir.path(), Level::View).unwrap();
        assert_eq!(read_user(dir.path()), Some(Level::View));
        assert!(!dir.path().join(format!("{USER_FILE}.tmp")).exists());
        fs::write(dir.path().join(USER_FILE), "{").unwrap();
        assert_eq!(read_user(dir.path()), Some(Level::View), "unreadable fails closed");
        fs::write(dir.path().join(USER_FILE), r#"{"level":"control"}"#).unwrap();
        assert_eq!(read_user(dir.path()), Some(Level::Control));
    }

    #[test]
    fn lowering_needs_no_administrator_and_raising_does() {
        assert_eq!(change(Level::Control, Level::View), Change::Lower);
        assert_eq!(change(Level::Administrative, Level::Control), Change::Lower);
        assert_eq!(change(Level::View, Level::Control), Change::Raise);
        assert_eq!(change(Level::Control, Level::Administrative), Change::Raise);
        assert_eq!(change(Level::Control, Level::Control), Change::None);
        // After a raise the user file goes when the machine file allows the new level (the default, Control, here
        // without a machine file on test machines), and stays at the machine level when it doesn't.
        if machine() == Level::Control {
            let dir = tempfile::tempdir().unwrap();
            lower_for_user(dir.path(), Level::View).unwrap();
            raised_for_user(dir.path(), Level::Control).unwrap();
            assert_eq!(read_user(dir.path()), None);
            raised_for_user(dir.path(), Level::Control).unwrap();
            raised_for_user(dir.path(), Level::Administrative).unwrap();
            assert_eq!(read_user(dir.path()), Some(Level::Control), "never above the machine file");
        } else {
            println!("note: this machine has a policy file; raising is checked against the default only");
        }
    }

    #[test]
    fn a_running_level_only_goes_down() {
        assert_eq!(lowered(Level::View, Level::Administrative), Level::View, "raising waits for the next launch");
        assert_eq!(lowered(Level::Administrative, Level::Control), Level::Control, "lowering applies at once");
        assert_eq!(lowered(Level::Control, Level::Control), Level::Control);
    }
}
