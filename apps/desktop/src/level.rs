//! What people may do on this computer at most: View only, Control or Administrative.
//!
//! A machine-wide ceiling in `%ProgramData%\Remote\host-policy.json` (`{"level":"control"}`), which only SYSTEM and
//! Administrators can change and users can read. The installer asks for it ("What may people do on this computer?")
//! and the window can change it through the elevated helper (installer-vdd.ps1, verb `level`), each after a UAC
//! prompt. Everything this user can change (the allow list in settings.json, terminal.json, power.json,
//! transfer.json) only narrows it.
//!
//! - View only: watching. No input, no clipboard or file changes, no terminal, no power actions.
//! - Control: input, clipboard and files as allowed, power as allowed. No administrator windows or Ctrl+Alt+Del
//!   (elevated input) and no terminal.
//! - Administrative: everything the other switches allow.
//!
//! A missing, unreadable or malformed file is Control, and so is a file (or folder) that someone other than SYSTEM or
//! Administrators owns, or a link: anyone can create a folder under ProgramData, so only an administrator-owned file
//! counts. The level is read at launch and pinned like power.json: a later change takes effect at once when it
//! narrows, and at the next launch when it widens.
use crate::policy::Permissions;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    View,
    Control,
    Administrative,
}

/// Without a policy written by an administrator.
pub const DEFAULT: Level = Level::Control;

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

/// The level the file at `path` sets, DEFAULT when it can't count (see the module notes).
pub fn read(path: &Path) -> Level {
    read_checked(path, true)
}

fn read_checked(path: &Path, check_owner: bool) -> Level {
    if check_owner && !protected(path) {
        return DEFAULT;
    }
    fs::read(path).ok().and_then(|bytes| parse_file(&bytes)).unwrap_or(DEFAULT)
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

/// The level in force now.
pub fn current() -> Level {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(UNSET)
}

/// What the policy file says now. Higher than current() after an administrator raised it, until the next launch.
pub fn saved() -> Level {
    path().map_or(DEFAULT, |p| read(&p))
}

/// Reads the file again and lowers the level in force if it now says less. Returns the level in force.
pub fn refresh() -> Level {
    let on_disk = saved();
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let next = lowered(current.unwrap_or(UNSET), on_disk);
    *current = Some(next);
    next
}

/// The level in force after reading `on_disk` while `running` holds: never higher than at launch.
fn lowered(running: Level, on_disk: Level) -> Level {
    running.min(on_disk)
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
    fn missing_unreadable_or_malformed_files_are_control() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("host-policy.json");
        assert_eq!(read_checked(&file, false), Level::Control, "missing");
        fs::write(&file, "{").unwrap();
        assert_eq!(read_checked(&file, false), Level::Control, "malformed");
        fs::write(&file, r#"{"level":"view"}"#).unwrap();
        assert_eq!(read_checked(&file, false), Level::View);
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert_eq!(read_checked(&file, false), Level::Control, "unreadable");
    }

    #[test]
    fn a_file_this_user_owns_never_counts() {
        // Anyone can create a folder under ProgramData: only an administrator-owned policy may raise the level.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("host-policy.json");
        fs::write(&file, r#"{"level":"administrative"}"#).unwrap();
        assert_eq!(read(&file), Level::Control);
        fs::write(&file, r#"{"level":"view"}"#).unwrap();
        assert_eq!(read(&file), Level::Control, "nor lower it: it isn't the administrator's");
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
    fn a_running_level_only_goes_down() {
        assert_eq!(lowered(Level::View, Level::Administrative), Level::View, "raising waits for the next launch");
        assert_eq!(lowered(Level::Administrative, Level::Control), Level::Control, "lowering applies at once");
        assert_eq!(lowered(Level::Control, Level::Control), Level::Control);
    }
}
