//! The dashboard's file manager on this computer: browse folders, upload and download, with no stream.
//!
//! The dashboard asks; this computer decides, on every message:
//!
//! - **Local switches.** Browsing and downloads need "Let the dashboard browse and download files" (transfer.json's
//!   `filesOut`); uploads, new folders and renames need "Let the dashboard add and change files" (`filesIn`).
//!   Both are off under the emergency lock, and Disconnect drops the link, which ends every file manager.
//! - **Inside the user's folders only.** A request names a root (Desktop, Documents, Downloads, Music, Pictures or
//!   Videos of the account Remote runs as) and folder names, never a path. Each name is checked (no `..`, separators,
//!   drive letters, `:` streams, device names, wildcards or controls), links and junctions are never followed, the
//!   result must canonicalize inside the root, and an opened file's final path is checked again. Roots that resolve to
//!   a drive or a system folder are left out.
//! - **No silent overwrite.** An upload whose name is taken fails unless the person chose to keep both or replace it.
//!   Renames and new folders never replace anything.
//!   Downloads only read.
//! - **Checked transfers.** Chunks, window and size limit are the stream's (transfer.rs), and both directions carry a
//!   SHA-256 of the whole file. A partial upload is removed. Uploaded files are marked as downloaded from the internet
//!   and shell file kinds get a harmless extension, as in transfer.rs.
//! - **Visible.** Opening, every upload, download and change go to the window's recent activity.
//!
//! Wire format and limits: packages/shared/files.ts (a test checks the limits match).
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};
use tokio::sync::mpsc;

use crate::transfer::{CHUNK_BYTES, FILE_MAX_BYTES, Out, WINDOW_BYTES, mark_downloaded, neutralize, record, session_prefix, valid_xid, xid_bytes, xid_hex};

pub const SEGMENT_MAX: usize = 255;
pub const DEPTH_MAX: usize = 32;
pub const ENTRIES_MAX: usize = 2000;
pub const MAX_REPLY_BYTES: usize = 512 * 1024;
pub const SESSIONS_MAX: usize = 4;
const FRAME_UP: u8 = 0x12;
const FRAME_DOWN: u8 = 0x13;
/// Received bytes between acknowledgements.
const ACK_EVERY: u64 = 256 * 1024;
/// The longest lifetime an open request may claim.
const MAX_REQUEST_MS: u64 = 60_000;
/// Open request ids remembered, so a repeated one is refused.
const REMEMBERED: usize = 64;

/// A folder the dashboard may browse: an id the wire uses, the name shown, and its canonical path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
}

/// Why a request failed, as the dashboard reads it (packages/shared/files.ts).
type Reason = &'static str;

// Keep impersonation synchronous. No await or Tokio task switch may occur inside this closure.
pub(crate) fn as_account<T>(admin: bool, work: impl FnOnce() -> Result<T, Reason>) -> Result<T, Reason> {
    #[cfg(windows)]
    let _identity = if admin { None } else { Some(restricted::enter()?) };
    #[cfg(not(windows))]
    let _ = admin;
    // Windows refusing the filtered token may yield to an Admin. "denied" is this host's own rule (a link, a path
    // outside the root) and refuses an Admin too.
    work().map_err(|e| if !admin && e == "failed" { "admin-required" } else { e })
}

#[cfg(windows)]
mod restricted {
    use super::Reason;
    use std::{os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle}, ptr::{null, null_mut}};
    use windows_sys::Win32::{Security::*, System::Threading::*};

    pub(super) struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            // Never give a worker back to the runtime under a different identity.
            if unsafe { RevertToSelf() } == 0 { std::process::abort(); }
        }
    }

    pub(super) fn enter() -> Result<Guard, Reason> {
        const DENY: Reason = "admin-required";
        let source = user_token();
        // Tests on an elevated account without a filtered token (GitHub's Windows runners) use a stand-in for it.
        #[cfg(test)]
        let source = source.or_else(|e| test::stand_in().ok_or(e));
        let source = source?;
        unsafe {
            let mut raw = null_mut();
            if DuplicateToken(source.as_raw_handle(), SecurityImpersonation, &mut raw) == 0 { return Err(DENY); }
            let token = OwnedHandle::from_raw_handle(raw);
            if SetThreadToken(null(), token.as_raw_handle()) == 0 { return Err(DENY); }
            Ok(Guard)
        }
    }

    fn elevated(token: &OwnedHandle) -> Result<bool, Reason> {
        let mut info = TOKEN_ELEVATION::default();
        let mut len = 0;
        // SAFETY: a valid token handle and an out buffer of the stated size.
        if unsafe { GetTokenInformation(token.as_raw_handle(), TokenElevation, (&raw mut info).cast(), size_of_val(&info) as u32, &mut len) } == 0 { return Err("admin-required"); }
        Ok(info.TokenIsElevated != 0)
    }

    /// This user's token without administrator rights. A split-token administrator has a linked UAC-filtered
    /// token. An elevated service or unsplit administrator without one cannot serve User requests.
    pub(super) fn user_token() -> Result<OwnedHandle, Reason> {
        const DENY: Reason = "admin-required";
        unsafe {
            let mut raw = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut raw) == 0 { return Err(DENY); }
            let process = OwnedHandle::from_raw_handle(raw);
            let source = if elevated(&process)? {
                let mut link = TOKEN_LINKED_TOKEN::default();
                let mut len = 0;
                if GetTokenInformation(process.as_raw_handle(), TokenLinkedToken, (&raw mut link).cast(), size_of_val(&link) as u32, &mut len) == 0 { return Err(DENY); }
                OwnedHandle::from_raw_handle(link.LinkedToken)
            } else { process };
            if elevated(&source)? { return Err(DENY); }
            Ok(source)
        }
    }

    #[cfg(test)]
    pub(super) mod test {
        use super::*;
        use windows_sys::Win32::Foundation::LocalFree;

        /// Whether this process is an elevated administrator without a linked filtered token, where user_token()
        /// refuses by design.
        pub fn unsplit_elevated() -> bool {
            unsafe {
                let mut raw = null_mut();
                if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) == 0 { return false; }
                let process = OwnedHandle::from_raw_handle(raw);
                if !elevated(&process).unwrap_or(false) { return false; }
                let mut link = TOKEN_LINKED_TOKEN::default();
                let mut len = 0;
                if GetTokenInformation(process.as_raw_handle(), TokenLinkedToken, (&raw mut link).cast(), size_of_val(&link) as u32, &mut len) == 0 { return true; }
                let linked = OwnedHandle::from_raw_handle(link.LinkedToken);
                elevated(&linked).unwrap_or(true)
            }
        }

        /// What UAC's filtered token is, built from this process token: Administrators for deny only, no
        /// privileges beyond change notify, medium integrity. Only where the real one is missing.
        pub fn stand_in() -> Option<OwnedHandle> {
            if !unsplit_elevated() { return None; }
            let token = filtered()?;
            println!("note: elevated without a filtered token; the User identity is a restricted stand-in");
            Some(token)
        }

        pub fn filtered() -> Option<OwnedHandle> {
            unsafe {
                let mut raw = null_mut();
                if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT, &mut raw) == 0 { return None; }
                let process = OwnedHandle::from_raw_handle(raw);
                let mut admins = [0u8; 68];
                let mut size = admins.len() as u32;
                if CreateWellKnownSid(WinBuiltinAdministratorsSid, null_mut(), admins.as_mut_ptr().cast(), &mut size) == 0 { return None; }
                let disable = SID_AND_ATTRIBUTES { Sid: admins.as_mut_ptr().cast(), Attributes: 0 };
                let mut restricted = null_mut();
                if CreateRestrictedToken(process.as_raw_handle(), DISABLE_MAX_PRIVILEGE | LUA_TOKEN, 1, &disable, 0, null(), 0, null(), &mut restricted) == 0 { return None; }
                let token = OwnedHandle::from_raw_handle(restricted);
                let mut medium = null_mut();
                let sddl: Vec<u16> = "S-1-16-8192".encode_utf16().chain(Some(0)).collect();
                if windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW(sddl.as_ptr(), &mut medium) == 0 { return None; }
                let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: medium, Attributes: 0x20 /* SE_GROUP_INTEGRITY */ } };
                let ok = SetTokenInformation(token.as_raw_handle(), TokenIntegrityLevel, (&raw const label).cast(),
                    (size_of_val(&label) + GetLengthSid(medium) as usize) as u32) != 0;
                LocalFree(medium);
                ok.then_some(token)
            }
        }

        /// Whether `token` has Administrators enabled (not just for deny).
        pub fn is_admin(token: &OwnedHandle) -> bool {
            unsafe {
                let mut raw = null_mut();
                if DuplicateToken(token.as_raw_handle(), SecurityIdentification, &mut raw) == 0 { return true; }
                let check = OwnedHandle::from_raw_handle(raw);
                let mut admins = [0u8; 68];
                let mut size = admins.len() as u32;
                if CreateWellKnownSid(WinBuiltinAdministratorsSid, null_mut(), admins.as_mut_ptr().cast(), &mut size) == 0 { return true; }
                let mut member = 0;
                CheckTokenMembership(check.as_raw_handle(), admins.as_mut_ptr().cast(), &mut member) == 0 || member != 0
            }
        }

        pub fn is_elevated(token: &OwnedHandle) -> bool {
            elevated(token).unwrap_or(true)
        }
    }
}

// Pin each directory before opening the next component. No write/delete sharing:
// another handle cannot rename the directory or turn it into a junction during use.
pub(crate) fn pin_dirs(path: &Path, create: bool) -> Result<Vec<File>, Reason> {
    let mut locks = Vec::new();
    if !path.is_absolute() || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) { return Err("invalid"); }
    let mut dirs = path.ancestors().collect::<Vec<_>>();
    dirs.reverse();
    for dir in dirs {
        if !dir.is_absolute() { continue; }
        if create && dir.parent().is_some() {
            match fs::create_dir(dir) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) if dir.exists() => (),
                Err(_) => return Err("failed"),
            }
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::*;
            options.access_mode(FILE_TRAVERSE | FILE_READ_ATTRIBUTES).share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let handle = options.open(dir).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "not-found" } else { "failed" })?;
        let meta = handle.metadata().map_err(|_| "failed")?;
        if is_link(&meta) || !meta.is_dir() { return Err("denied"); }
        locks.push(handle);
    }
    Ok(locks)
}

fn pin_folder(root: &Path, segments: &[String]) -> Result<Vec<File>, Reason> {
    if segments.len() > DEPTH_MAX || !segments.iter().all(|s| valid_segment(s)) { return Err("invalid"); }
    pin_dirs(&segments.iter().fold(root.to_owned(), |p, s| p.join(s)), false)
}

pub(crate) fn read_regular(path: &Path) -> Result<File, Reason> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(|_| "failed")?;
    let meta = file.metadata().map_err(|_| "failed")?;
    if !meta.is_file() || is_link(&meta) { return Err("denied"); }
    Ok(file)
}

#[cfg(windows)]
pub(crate) fn move_handle(locks: &mut [File], file: &File, target: &Path, replace: bool) -> Result<(), Reason> {
    use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::*;
    // Windows needs write sharing on the destination directory to rename. The
    // source is already open without delete sharing in that same directory, so
    // it cannot be emptied for a junction. Overlap both locks to prevent swaps.
    use std::os::windows::fs::OpenOptionsExt;
    let parent = target.parent().ok_or("invalid")?;
    let held = OpenOptions::new().access_mode(FILE_TRAVERSE | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(parent).map_err(|_| "failed")?;
    *locks.last_mut().ok_or("invalid")? = held;
    let name: Vec<u16> = target.as_os_str().encode_wide().collect();
    let bytes = size_of::<FILE_RENAME_INFO>() + name.len() * 2;
    let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    unsafe {
        let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        (*info).Anonymous.ReplaceIfExists = replace;
        (*info).FileNameLength = (name.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*info).FileName).cast(), name.len());
        if SetFileInformationByHandle(file.as_raw_handle(), FileRenameInfo, info.cast(), bytes as u32) != 0 { return Ok(()); }
    }
    Err(if matches!(std::io::Error::last_os_error().raw_os_error(), Some(80 | 183)) { "exists" } else { "failed" })
}

pub(crate) fn partial(path: &Path) -> Result<File, Reason> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{Foundation::GENERIC_WRITE, Storage::FileSystem::*};
        options.access_mode(GENERIC_WRITE | DELETE).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path).map_err(|_| "failed")
}

pub(crate) fn discard(file: &mut Option<File>, path: &Path) {
    #[cfg(windows)]
    if let Some(f) = file.as_ref() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::*;
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe { SetFileInformationByHandle(f.as_raw_handle(), FileDispositionInfo, (&raw const info).cast(), size_of_val(&info) as u32); }
    }
    #[cfg(not(windows))]
    { drop(file.take()); let _ = fs::remove_file(path); }
    let _ = path;
}

/// Whether browsing (read) and changing (write) are allowed here now.
pub fn local() -> (bool, bool) {
    if crate::settings::locked() {
        return (false, false);
    }
    let policy = crate::transfer::policy();
    // View only (level.rs) never changes files here.
    (policy.files_out, policy.files_in && crate::level::current().allows_changes())
}

/// For the health report: what the dashboard may offer now.
pub fn advertised() -> Value {
    let (read, write) = local();
    json!({ "restricted": cfg!(windows), "read": read, "write": write })
}

// ---------- names and paths ----------

/// The same rules as validSegment in packages/shared/files.ts: one name that means to Windows what it reads as.
pub fn valid_segment(name: &str) -> bool {
    let units = name.encode_utf16().count();
    if units == 0 || units > SEGMENT_MAX || name == "." || name == ".." {
        return false;
    }
    let forbidden = |c: char| {
        (c as u32) < 0x20 || ('\u{7f}'..='\u{9f}').contains(&c) || "<>:\"/\\|?*".contains(c) || ('\u{202a}'..='\u{202e}').contains(&c)
            || ('\u{2066}'..='\u{2069}').contains(&c)
    };
    if name.chars().any(forbidden) || name.ends_with(['.', ' ']) || name.starts_with(char::is_whitespace) {
        return false;
    }
    // Windows reads the device name before the first dot and ignores spaces after it: "CON .txt" is CON.
    let lower = name.to_lowercase();
    let device = lower.split('.').next().unwrap_or_default().trim_end_matches(' ');
    let port = |prefix: &str| {
        device.strip_prefix(prefix).is_some_and(|rest| {
            let mut c = rest.chars();
            matches!((c.next(), c.next()), (Some(d), None) if d.is_ascii_digit() || matches!(d, '\u{b9}' | '\u{b2}' | '\u{b3}'))
        })
    };
    !(matches!(device, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") || port("com") || port("lpt"))
}

/// Links and junctions are never followed, whatever they point at.
fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

/// Hidden and system entries stay out of listings, like Explorer's defaults.
fn hidden(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x6 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        false
    }
}

/// A partial upload's name, never listed.
fn part_name(xid: &str) -> String {
    format!(".{xid}.remote-part")
}

/// The canonical path of `path` must stay inside `root`, itself canonical.
fn confined(root: &Path, path: &Path) -> Result<PathBuf, Reason> {
    let canonical = fs::canonicalize(path).map_err(|_| "not-found")?;
    if canonical.starts_with(root) { Ok(canonical) } else { Err("denied") }
}

/// The folder `segments` names inside `root`, walking one name at a time and refusing links, missing folders and files.
pub fn folder(root: &Path, segments: &[String]) -> Result<PathBuf, Reason> {
    if segments.len() > DEPTH_MAX || !segments.iter().all(|s| valid_segment(s)) {
        return Err("invalid");
    }
    let mut at = root.to_path_buf();
    for segment in segments {
        at.push(segment);
        let meta = fs::symlink_metadata(&at).map_err(|_| "not-found")?;
        if is_link(&meta) || !meta.is_dir() {
            return Err("not-found");
        }
    }
    confined(root, &at)
}

/// An existing entry `name` in the folder `segments`, with its metadata. Never a link.
pub fn entry(root: &Path, segments: &[String], name: &str) -> Result<(PathBuf, fs::Metadata), Reason> {
    if !valid_segment(name) {
        return Err("invalid");
    }
    let dir = folder(root, segments)?;
    let path = dir.join(name);
    let meta = fs::symlink_metadata(&path).map_err(|_| "not-found")?;
    if is_link(&meta) {
        return Err("not-found");
    }
    let canonical = confined(root, &path)?;
    if canonical.parent() != Some(dir.as_path()) {
        return Err("denied");
    }
    Ok((canonical, meta))
}

/// Where an open file really is, checked after opening so a folder swapped for a junction in between is caught.
fn opened_within(file: &File, root: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
        let mut buffer = vec![0u16; 32768];
        let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle() as _, buffer.as_mut_ptr(), buffer.len() as u32, 0) } as usize;
        if len == 0 || len >= buffer.len() {
            return false;
        }
        PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])).starts_with(root)
    }
    #[cfg(not(windows))]
    {
        let _ = (file, root);
        true
    }
}

/// Roots that are a whole drive or inside Windows, the program folders or ProgramData are never offered.
fn system_folder(path: &Path) -> bool {
    if path.parent().is_none() || path.parent().is_some_and(|p| p.parent().is_none()) {
        return true;
    }
    ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"].iter().any(|var| {
        std::env::var_os(var).and_then(|v| fs::canonicalize(v).ok()).is_some_and(|system| path.starts_with(&system) || system.starts_with(path))
    })
}

/// The user's folders, canonical, without duplicates or system folders.
pub fn user_roots() -> Vec<Root> {
    let mut roots: Vec<Root> = Vec::new();
    for (id, name, path) in known_folders() {
        let Ok(_locks) = pin_dirs(&path, false) else { continue };
        let Ok(path) = fs::canonicalize(&path) else { continue };
        if !path.is_dir() || system_folder(&path) || roots.iter().any(|r| r.path == path) {
            continue;
        }
        roots.push(Root { id: id.into(), name: name.into(), path });
    }
    roots
}

fn known_folders() -> Vec<(&'static str, &'static str, PathBuf)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
        let ids = [
            ("desktop", "Desktop", &FOLDERID_Desktop),
            ("documents", "Documents", &FOLDERID_Documents),
            ("downloads", "Downloads", &FOLDERID_Downloads),
            ("music", "Music", &FOLDERID_Music),
            ("pictures", "Pictures", &FOLDERID_Pictures),
            ("videos", "Videos", &FOLDERID_Videos),
        ];
        let mut out = Vec::new();
        for (id, name, folder) in ids {
            unsafe {
                let mut raw = std::ptr::null_mut();
                if SHGetKnownFolderPath(folder, 0, std::ptr::null_mut(), &mut raw) == 0 && !raw.is_null() {
                    let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
                    out.push((id, name, PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(raw, len)))));
                }
                if !raw.is_null() {
                    CoTaskMemFree(raw as *const _);
                }
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"]
            .into_iter()
            .zip(["desktop", "documents", "downloads", "music", "pictures", "videos"])
            .map(|(name, id)| (id, name, home.join(name)))
            .collect()
    }
}

/// Renames without ever replacing what is at `to`.
fn rename_new(_locks: &mut [File], from: &Path, to: &Path) -> Result<(), Reason> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        let file = OpenOptions::new().access_mode(DELETE | FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ).open(from).map_err(|_| "failed")?;
        if is_link(&file.metadata().map_err(|_| "failed")?) { return Err("denied"); }
        move_handle(_locks, &file, to, false)
    }
    #[cfg(not(windows))]
    {
        if fs::symlink_metadata(to).is_ok() {
            return Err("exists");
        }
        fs::rename(from, to).map_err(|_| "failed")
    }
}

fn modified_ms(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or_default()
}

/// One folder's entries, folders first, then by name. Links, hidden and system entries and names that can't be
/// addressed are left out. Capped by count and by the reply's size.
pub fn list(dir: &Path) -> Result<(Vec<Value>, bool), Reason> {
    let mut entries = Vec::new();
    let mut truncated = false;
    for item in fs::read_dir(dir).map_err(|_| "failed")?.flatten() {
        let Some(name) = item.file_name().to_str().map(str::to_owned) else { continue };
        if !valid_segment(&name) || (name.starts_with('.') && name.ends_with(".remote-part")) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(item.path()) else { continue };
        if is_link(&meta) || hidden(&meta) || !(meta.is_dir() || meta.is_file()) {
            continue;
        }
        if entries.len() >= ENTRIES_MAX {
            truncated = true;
            break;
        }
        entries.push((meta.is_dir(), name.to_lowercase(), json!({ "name": name, "dir": meta.is_dir(), "size": if meta.is_dir() { 0 } else { meta.len() }, "modified": modified_ms(&meta) })));
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut entries: Vec<Value> = entries.into_iter().map(|(_, _, v)| v).collect();
    // Names can be long: keep the reply within what the dashboard accepts.
    let mut bytes: usize = entries.iter().map(|e| e.to_string().len() + 1).sum();
    while bytes > MAX_REPLY_BYTES - 16 * 1024 {
        let Some(last) = entries.pop() else { break };
        bytes -= last.to_string().len() + 1;
        truncated = true;
    }
    Ok((entries, truncated))
}

// ---------- sessions ----------

enum Job {
    Receiving { _locks: Vec<File>, xid: String, dir: PathBuf, root: PathBuf, name: String, conflict: String, size: u64, got: u64, acked: u64, part: PathBuf, file: Option<File>, hash: Sha256, label: String },
    Sending { xid: String, size: u64, sent: u64, acked: u64, file: File, hash: Sha256, accepted: bool, done: bool, label: String },
}

impl Job {
    fn xid(&self) -> &str {
        match self {
            Job::Receiving { xid, .. } | Job::Sending { xid, .. } => xid,
        }
    }
    fn label(&self) -> &str {
        match self {
            Job::Receiving { label, .. } | Job::Sending { label, .. } => label,
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // An upload that never completed leaves nothing behind.
        if let Job::Receiving { part, file, .. } = self {
            discard(file, part);
        }
    }
}

struct Session {
    prefix: Vec<u8>,
    user: String,
    admin: bool,
    roots: Vec<Root>,
    job: Option<Job>,
}

/// Lists the roots the file manager may offer. Tests use their own folders.
pub type RootsFn = Arc<dyn Fn() -> Vec<Root> + Send + Sync>;

/// The file manager side of one dashboard connection. The bridge feeds it messages and sends what `next` returns.
pub struct Files {
    sessions: HashMap<String, Session>,
    out_tx: mpsc::Sender<Out>,
    out_rx: mpsc::Receiver<Out>,
    switches: fn() -> (bool, bool),
    roots: RootsFn,
    seen: VecDeque<String>,
    shown: Option<(bool, bool)>,
}

impl Files {
    pub fn new() -> Self {
        Self::with(local, Arc::new(user_roots))
    }

    fn with(switches: fn() -> (bool, bool), roots: RootsFn) -> Self {
        let (out_tx, out_rx) = mpsc::channel(64);
        Self { sessions: HashMap::new(), out_tx, out_rx, switches, roots, seen: VecDeque::new(), shown: None }
    }

    fn send(&self, value: Value) {
        // A full queue means the dashboard is not reading: the reply is dropped and the request times out there.
        let _ = self.out_tx.try_send(Out::Text(value.to_string()));
    }

    fn reply(&self, id: &str, msg: Value) {
        self.send(json!({ "op": "files", "id": id, "msg": msg }));
    }

    fn closed(&self, id: &str, reason: &str) {
        self.send(json!({ "op": "files-closed", "id": id, "reason": reason }));
    }

    /// Ends every file manager, removing partial uploads. Dropping the link does the same.
    pub fn end(&mut self) {
        for (id, _) in std::mem::take(&mut self.sessions) {
            self.closed(&id, "unavailable");
        }
    }

    /// A message the dashboard sent for file managers. `linked` is false before the dashboard confirms this computer
    /// and while the link is held.
    pub fn on_text(&mut self, op: &str, data: &Value, linked: bool) {
        let id = data["id"].as_str().filter(|id| session_prefix(id).is_some()).map(str::to_owned);
        let Some(id) = id else { return };
        match op {
            "files-open" => self.open(&id, data, linked),
            "files-close" => {
                if let Some(s) = self.sessions.remove(&id) {
                    record(format!("{} closed the file manager", s.user));
                }
            }
            "files" if linked => self.on_msg(&id, &data["msg"]),
            _ => {}
        }
    }

    fn open(&mut self, id: &str, data: &Value, linked: bool) {
        let ttl = data["ttlMs"].as_u64();
        let (read, write) = (self.switches)();
        let refuse = if !linked {
            Some("unavailable")
        } else if self.seen.iter().any(|seen| seen == id) || self.sessions.contains_key(id) || ttl.is_none_or(|t| t == 0 || t > MAX_REQUEST_MS) {
            Some("invalid")
        } else if !read && !write {
            Some("disabled")
        } else if self.sessions.len() >= SESSIONS_MAX {
            Some("busy")
        } else {
            None
        };
        if self.seen.len() >= REMEMBERED {
            self.seen.pop_front();
        }
        self.seen.push_back(id.to_owned());
        if let Some(reason) = refuse {
            return self.closed(id, reason);
        }
        let user = data["user"].as_str().map(str::trim)
            .filter(|u| !u.is_empty() && u.chars().count() <= 254 && !u.chars().any(char::is_control))
            .unwrap_or("Someone on the dashboard").to_owned();
        let admin = data["admin"] == true;
        let Ok(roots) = as_account(admin, || Ok((self.roots)())) else { return self.closed(id, "admin-required") };
        let listed: Vec<Value> = roots.iter().map(|r| json!({ "id": r.id, "name": r.name })).collect();
        record(format!("{user} opened the file manager"));
        self.sessions.insert(id.to_owned(), Session { prefix: session_prefix(id).unwrap_or_default(), user, admin, roots, job: None });
        self.send(json!({ "op": "files-opened", "id": id, "roots": listed }));
    }

    fn on_msg(&mut self, id: &str, msg: &Value) {
        let Some(session) = self.sessions.get_mut(id) else { return };
        let (read, write) = (self.switches)();
        let rid = msg["rid"].as_str().filter(|r| !r.is_empty() && r.len() <= 16 && r.bytes().all(|b| b.is_ascii_alphanumeric())).map(str::to_owned);
        let xid = msg["xid"].as_str().filter(|x| valid_xid(x)).map(str::to_owned);
        let segments: Option<Vec<String>> = msg["path"].as_array().and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect());
        let root = msg["root"].as_str().and_then(|r| session.roots.iter().find(|root| root.id == r)).cloned();
        let name = msg["name"].as_str().unwrap_or_default().to_owned();
        let place = |root: &Root, segments: &[String], name: &str| {
            std::iter::once(root.name.as_str()).chain(segments.iter().map(String::as_str)).chain((!name.is_empty()).then_some(name)).collect::<Vec<_>>().join("\\")
        };
        let admin = session.admin;
        let user = session.user.clone();
        let t = msg["t"].as_str().unwrap_or_default().to_owned();
        match t.as_str() {
            "list" | "mkdir" | "rename" => {
                let Some(rid) = rid else { return };
                let fail = |reason: &str| json!({ "t": "error", "rid": rid, "reason": reason });
                if !(if t == "list" { read } else { write }) {
                    return self.reply(id, fail("disabled"));
                }
                let (Some(root), Some(segments)) = (root, segments) else { return self.reply(id, fail("invalid")) };
                let to = msg["to"].as_str().unwrap_or_default().to_owned();
                let (tx, id) = (self.out_tx.clone(), id.to_owned());
                // Folder work runs off the connection's task, so a slow disk never holds up the link or Disconnect.
                tokio::task::spawn_blocking(move || {
                    let answer = as_account(admin, || {
                        let mut locks = pin_folder(&root.path, &segments)?;
                        match t.as_str() {
                        "list" => folder(&root.path, &segments).and_then(|dir| list(&dir)).map(|(entries, truncated)| {
                            json!({ "t": "listing", "rid": rid, "root": root.id, "path": segments, "entries": entries, "truncated": truncated })
                        }),
                        "mkdir" => make_folder(&root.path, &segments, &name).map(|_| {
                            record(format!("{user} made the folder {}", place(&root, &segments, &name)));
                            json!({ "t": "ok", "rid": rid })
                        }),
                        _ => rename(&mut locks, &root.path, &segments, &name, &to).map(|_| {
                            record(format!("{user} renamed {} to {to}", place(&root, &segments, &name)));
                            json!({ "t": "ok", "rid": rid })
                        }),
                        }
                    });
                    let msg = answer.unwrap_or_else(|reason| json!({ "t": "error", "rid": rid, "reason": reason }));
                    let _ = tx.try_send(Out::Text(json!({ "op": "files", "id": id, "msg": msg }).to_string()));
                });
            }
            "get" | "put" => {
                let Some(xid) = xid else { return };
                let fail = |reason: &str| json!({ "t": "error", "xid": xid, "reason": reason });
                if !(if t == "get" { read } else { write }) {
                    return self.reply(id, fail("disabled"));
                }
                if session.job.is_some() {
                    return self.reply(id, fail("busy"));
                }
                let (Some(root), Some(segments)) = (root, segments) else { return self.reply(id, fail("invalid")) };
                let label = place(&root, &segments, &name);
                let result = as_account(admin, || if t == "get" {
                    start_download(&root, &segments, &name, &xid, label)
                } else {
                    let size = msg["size"].as_u64().unwrap_or(u64::MAX);
                    let conflict = msg["conflict"].as_str().unwrap_or("fail");
                    start_upload(&root, &segments, &name, &xid, size, conflict, label)
                });
                match result {
                    Ok(job) => {
                        let first = match &job {
                            Job::Sending { size, .. } => json!({ "t": "offer", "xid": xid, "name": name, "size": size }),
                            Job::Receiving { .. } => json!({ "t": "accept", "xid": xid }),
                        };
                        session.job = Some(job);
                        self.reply(id, first);
                    }
                    Err(reason) => self.reply(id, fail(reason)),
                }
            }
            "accept" => {
                if let Some(Job::Sending { xid: mine, accepted, .. }) = &mut session.job {
                    if xid.as_deref() == Some(mine.as_str()) {
                        *accepted = true;
                    }
                }
            }
            "ack" => {
                // Acknowledgements pace the window in next_chunk.
                let bytes = msg["bytes"].as_u64();
                if let (Some(Job::Sending { xid: mine, sent, acked, .. }), Some(bytes)) = (&mut session.job, bytes) {
                    if xid.as_deref() == Some(mine.as_str()) && bytes >= *acked && bytes <= *sent {
                        *acked = bytes;
                    }
                }
            }
            "done" => {
                let mine = session.job.as_ref().is_some_and(|j| Some(j.xid()) == xid.as_deref());
                if !mine || !matches!(session.job, Some(Job::Receiving { .. })) {
                    return;
                }
                let job = session.job.take().unwrap();
                if !write {
                    drop(job);
                    return self.reply(id, json!({ "t": "cancel", "xid": xid, "reason": "disabled" }));
                }
                let sha = msg["sha256"].as_str().map(str::to_owned);
                match as_account(admin, || finish_upload(job, sha.as_deref())) {
                    Ok((saved, label, size)) => {
                        record(format!("{user} uploaded {label} ({})", size_text(size)));
                        self.reply(id, json!({ "t": "complete", "xid": xid, "name": saved }));
                    }
                    Err(reason) => self.reply(id, json!({ "t": "cancel", "xid": xid, "reason": reason })),
                }
            }
            "complete" => {
                if let Some(Job::Sending { xid: mine, done: true, size, .. }) = &session.job {
                    if xid.as_deref() == Some(mine.as_str()) {
                        let size = *size;
                        let label = session.job.take().map(|j| j.label().to_owned()).unwrap_or_default();
                        record(format!("{user} downloaded {label} ({})", size_text(size)));
                    }
                }
            }
            "cancel" => {
                if session.job.as_ref().is_some_and(|j| Some(j.xid()) == xid.as_deref()) {
                    session.job = None;
                }
            }
            _ => {}
        }
    }

    /// An upload chunk: `[session 16][FRAME_UP][xid 8][data]`.
    pub fn on_binary(&mut self, frame: &[u8]) {
        if frame.len() < 26 || frame[16] != FRAME_UP || !(self.switches)().1 {
            return;
        }
        let Some((id, session)) = self.sessions.iter_mut().find(|(_, s)| s.prefix[..] == frame[..16]) else { return };
        let (xid, data) = (xid_hex(&frame[17..25]), &frame[25..]);
        if data.is_empty() || data.len() > CHUNK_BYTES {
            return;
        }
        let Some(Job::Receiving { xid: mine, got, size, acked, file: Some(file), hash, .. }) = &mut session.job else { return };
        if *mine != xid {
            return;
        }
        if *got + data.len() as u64 > *size || file.write_all(data).is_err() {
            session.job = None;
            let msg = json!({ "op": "files", "id": id, "msg": { "t": "cancel", "xid": xid, "reason": "failed" } });
            let _ = self.out_tx.try_send(Out::Text(msg.to_string()));
            return;
        }
        hash.update(data);
        *got += data.len() as u64;
        if *got - *acked >= ACK_EVERY || *got == *size {
            *acked = *got;
            let msg = json!({ "op": "files", "id": id, "msg": { "t": "ack", "xid": xid, "bytes": *got } });
            let _ = self.out_tx.try_send(Out::Text(msg.to_string()));
        }
    }

    /// Stops what the local switches no longer allow: everything when both are off, a transfer in the direction turned off.
    fn refresh(&mut self) {
        let now = (self.switches)();
        if self.shown == Some(now) {
            return;
        }
        self.shown = Some(now);
        if !now.0 && !now.1 {
            return self.end();
        }
        let mut stopped = Vec::new();
        for (id, s) in &mut self.sessions {
            let stop = match &s.job {
                Some(Job::Receiving { .. }) => !now.1,
                Some(Job::Sending { .. }) => !now.0,
                None => false,
            };
            if stop {
                let xid = s.job.take().map(|j| j.xid().to_owned()).unwrap_or_default();
                stopped.push(json!({ "op": "files", "id": id, "msg": { "t": "cancel", "xid": xid, "reason": "disabled" } }));
            }
        }
        for msg in stopped {
            self.send(msg);
        }
    }

    /// The next frame to send. Cancel safe: use it as a `select!` branch.
    pub async fn next(&mut self) -> Out {
        loop {
            self.refresh();
            if let Some(frame) = self.next_chunk() {
                return frame;
            }
            tokio::select! {
                Some(out) = self.out_rx.recv() => return out,
                // The lock and the switches can change with no message: look again now and then.
                _ = tokio::time::sleep(Duration::from_secs(1)), if !self.sessions.is_empty() => {}
            }
        }
    }

    /// The next download chunk, while the browser has room for it, or the final message with the file's hash.
    fn next_chunk(&mut self) -> Option<Out> {
        for (id, s) in &mut self.sessions {
            let Some(Job::Sending { xid, size, sent, acked, file, hash, accepted: true, done, .. }) = &mut s.job else { continue };
            if *done {
                continue;
            }
            if *sent >= *size {
                *done = true;
                let digest = format!("{:x}", std::mem::take(hash).finalize());
                return Some(Out::Text(json!({ "op": "files", "id": id, "msg": { "t": "done", "xid": xid, "sha256": digest } }).to_string()));
            }
            let length = (*size - *sent).min(CHUNK_BYTES as u64);
            if *sent + length - *acked > WINDOW_BYTES {
                continue;
            }
            let mut frame = s.prefix.clone();
            frame.push(FRAME_DOWN);
            frame.extend_from_slice(&xid_bytes(xid)?);
            let start = frame.len();
            frame.resize(start + length as usize, 0);
            if file.read_exact(&mut frame[start..]).is_err() {
                let xid = xid.clone();
                s.job = None;
                return Some(Out::Text(json!({ "op": "files", "id": id, "msg": { "t": "cancel", "xid": xid, "reason": "failed" } }).to_string()));
            }
            hash.update(&frame[start..]);
            *sent += length;
            return Some(Out::Binary(frame));
        }
        None
    }
}

impl Default for Files {
    fn default() -> Self {
        Self::new()
    }
}

fn size_text(bytes: u64) -> String {
    if bytes < 1024 * 1024 { format!("{} KB", (bytes / 1024).max(1)) } else { format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0) }
}

/// Names Remote never gives a new file or folder: what Explorer would act on just by showing it.
fn plain_name(name: &str) -> bool {
    valid_segment(name) && neutralize(name) == name
}

/// A new folder, never over anything already there.
fn make_folder(root: &Path, segments: &[String], name: &str) -> Result<(), Reason> {
    if !plain_name(name) {
        return Err("invalid");
    }
    let dir = folder(root, segments)?;
    match fs::create_dir(dir.join(name)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err("exists"),
        Err(_) => Err("failed"),
    }
}

/// Renames a file or folder within its folder. The new name must be free.
fn rename(locks: &mut [File], root: &Path, segments: &[String], name: &str, to: &str) -> Result<(), Reason> {
    if !plain_name(to) || name == to {
        return Err("invalid");
    }
    let (from, _) = entry(root, segments, name)?;
    let dir = from.parent().ok_or("invalid")?;
    rename_new(locks, &from, &dir.join(to))
}

/// Opens a file to send, read-only, after checking where it really is.
fn start_download(root: &Root, segments: &[String], name: &str, xid: &str, label: String) -> Result<Job, Reason> {
    let _locks = pin_folder(&root.path, segments)?;
    let (path, meta) = entry(&root.path, segments, name)?;
    if !meta.is_file() {
        return Err("not-found");
    }
    if meta.len() > FILE_MAX_BYTES {
        return Err("too-large");
    }
    let file = read_regular(&path)?;
    if !opened_within(&file, &root.path) {
        return Err("denied");
    }
    let size = file.metadata().map_err(|_| "failed")?.len();
    if size > FILE_MAX_BYTES {
        return Err("too-large");
    }
    Ok(Job::Sending { xid: xid.to_owned(), size, sent: 0, acked: 0, file, hash: Sha256::new(), accepted: false, done: false, label })
}

/// Prepares an upload into the folder: a hidden partial file beside where it will be saved.
fn start_upload(root: &Root, segments: &[String], name: &str, xid: &str, size: u64, conflict: &str, label: String) -> Result<Job, Reason> {
    if size > FILE_MAX_BYTES {
        return Err("too-large");
    }
    if !valid_segment(name) || !matches!(conflict, "fail" | "rename" | "replace") {
        return Err("invalid");
    }
    let name = neutralize(name);
    let locks = pin_folder(&root.path, segments)?;
    let dir = folder(&root.path, segments)?;
    // Say so now, before any bytes move, when the name is taken and the person didn't choose what to do.
    if conflict != "rename" {
        match fs::symlink_metadata(dir.join(&name)) {
            Ok(_) if conflict == "fail" => return Err("exists"),
            Ok(meta) if is_link(&meta) || !meta.is_file() => return Err("exists"),
            _ => {}
        }
    }
    let part = dir.join(part_name(xid));
    let file = partial(&part)?;
    if !opened_within(&file, &root.path) {
        discard(&mut Some(file), &part);
        return Err("denied");
    }
    Ok(Job::Receiving { _locks: locks, xid: xid.to_owned(), dir, root: root.path.clone(), name, conflict: conflict.to_owned(), size, got: 0, acked: 0, part,
        file: Some(file), hash: Sha256::new(), label })
}

/// Checks a complete upload and saves it under its name, a free variant of it, or over the file it replaces, as
/// the person chose. Returns the saved name, the label and the size.
fn finish_upload(mut job: Job, sha256: Option<&str>) -> Result<(String, String, u64), Reason> {
    let Job::Receiving { _locks, dir, root, name, conflict, size, got, part, file, hash, label, .. } = &mut job else { return Err("failed") };
    if got != size {
        return Err("failed");
    }
    let digest = format!("{:x}", std::mem::take(hash).finalize());
    if sha256.is_some_and(|expected| expected != digest) {
        return Err("checksum");
    }
    if let Some(f) = file.as_ref() {
        f.sync_all().map_err(|_| "failed")?;
    }
    #[cfg(not(windows))]
    drop(file.take());
    // The folder must still be where it was, inside the root.
    if confined(root, dir).as_deref() != Ok(dir.as_path()) {
        return Err("denied");
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name.as_str(), ""),
    };
    let tries = if conflict == "rename" { 1000 } else { 1 };
    for n in 0..tries {
        let candidate = if n == 0 { name.clone() } else { format!("{stem} ({n}){ext}") };
        let target = dir.join(&candidate);
        #[cfg(windows)]
        {
            mark_downloaded(part);
            match move_handle(_locks, file.as_ref().ok_or("failed")?, &target, conflict == "replace") {
                Ok(()) => { drop(file.take()); return Ok((candidate, label.clone(), *size)); }
                Err("exists") => continue,
                Err(reason) => return Err(reason),
            }
        }
        #[cfg(not(windows))]
        {
        if conflict == "replace" {
            match fs::symlink_metadata(&target) {
                Ok(meta) if is_link(&meta) || !meta.is_file() => return Err("exists"),
                // The person chose to replace this file. Renaming over it is atomic: the old file stays whole until then.
                Ok(_) => {
                    fs::rename(&part, &target).map_err(|_| "failed")?;
                    mark_downloaded(&target);
                    return Ok((candidate, label.clone(), *size));
                }
                Err(_) => {}
            }
        }
        // A hard link fails rather than replace a file already there, like create_new.
        match fs::hard_link(&part, &target) {
            Ok(()) => {
                let _ = fs::remove_file(&part);
                mark_downloaded(&target);
                return Ok((candidate, label.clone(), *size));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {}
        }
        // Drives without hard links fall back to a copy that never replaces.
        let Ok(mut out) = OpenOptions::new().write(true).create_new(true).open(&target) else { continue };
        let copied = File::open(&part).and_then(|mut source| std::io::copy(&mut source, &mut out)).and_then(|_| out.sync_all());
        drop(out);
        if copied.is_err() {
            let _ = fs::remove_file(&target);
            return Err("failed");
        }
        mark_downloaded(&target);
        return Ok((candidate, label.clone(), *size));
        }
    }
    Err("exists")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    // The switches are process-wide in these tests, so the tests take turns.
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static READ: AtomicBool = AtomicBool::new(true);
    static WRITE: AtomicBool = AtomicBool::new(true);
    fn switches() -> (bool, bool) {
        (READ.load(Ordering::SeqCst), WRITE.load(Ordering::SeqCst))
    }
    const ID: &str = "abababababababababababababababab";

    #[cfg(windows)]
    #[test]
    fn the_user_identity_is_never_an_administrator() {
        use restricted::test::*;
        // Production: an elevated process without a filtered token refuses User requests; any other gets a
        // non-elevated token without Administrators.
        match restricted::user_token() {
            Ok(token) => {
                assert!(!unsplit_elevated());
                assert!(!is_elevated(&token) && !is_admin(&token), "the User identity holds no administrator rights");
            }
            Err(reason) => {
                assert!(unsplit_elevated(), "only an unsplit elevated process lacks a User identity");
                assert_eq!(reason, "admin-required");
                println!("note: elevated without a filtered token; User requests are refused, as on such a host");
            }
        }
        // The stand-in the other tests use on such a process holds no administrator rights either.
        let stand_in = filtered().expect("a restricted token");
        assert!(!is_elevated(&stand_in) && !is_admin(&stand_in));
    }

    const XID: &str = "0123456789abcdef";

    fn setup() -> (Files, tempfile::TempDir, PathBuf) {
        READ.store(true, Ordering::SeqCst);
        WRITE.store(true, Ordering::SeqCst);
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap().join("Documents");
        fs::create_dir(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let listed = root.clone();
        let files = Files::with(switches, Arc::new(move || vec![Root { id: "documents".into(), name: "Documents".into(), path: listed.clone() }]));
        (files, dir, root)
    }

    fn open(f: &mut Files, id: &str) -> Value {
        f.on_text("files-open", &json!({ "id": id, "user": "Owner", "ttlMs": 10_000 }), true);
        text(f)
    }

    fn text(f: &mut Files) -> Value {
        match f.out_rx.try_recv() {
            Ok(Out::Text(t)) => serde_json::from_str(&t).unwrap(),
            _ => panic!("expected a text message"),
        }
    }

    async fn answer(f: &mut Files) -> Value {
        match tokio::time::timeout(Duration::from_secs(5), f.out_rx.recv()).await.unwrap().unwrap() {
            Out::Text(t) => serde_json::from_str::<Value>(&t).unwrap()["msg"].clone(),
            Out::Binary(_) => panic!("expected text"),
        }
    }

    fn ask(f: &mut Files, msg: Value) {
        f.on_text("files", &json!({ "op": "files", "id": ID, "msg": msg }), true);
    }

    fn chunk(data: &[u8]) -> Vec<u8> {
        let mut frame = session_prefix(ID).unwrap();
        frame.push(FRAME_UP);
        frame.extend(xid_bytes(XID).unwrap());
        frame.extend_from_slice(data);
        frame
    }

    fn sha(data: &[u8]) -> String {
        format!("{:x}", Sha256::digest(data))
    }

    #[test]
    fn limits_match_the_dashboard_package() {
        let shared = include_str!("../../../packages/shared/files.ts");
        let constant = |name: &str| {
            let line = shared.lines().find(|l| l.starts_with(&format!("export const {name} = "))).unwrap();
            let expr = line.split(" = ").nth(1).unwrap().trim_end_matches(';');
            expr.split('*').map(|p| p.trim().replace('_', "")).map(|p| if let Some(h) = p.strip_prefix("0x") { u64::from_str_radix(h, 16).unwrap() } else { p.parse::<u64>().unwrap() }).product::<u64>()
        };
        assert_eq!(constant("SEGMENT_MAX"), SEGMENT_MAX as u64);
        assert_eq!(constant("DEPTH_MAX"), DEPTH_MAX as u64);
        assert_eq!(constant("ENTRIES_MAX"), ENTRIES_MAX as u64);
        assert_eq!(constant("MAX_REPLY_BYTES"), MAX_REPLY_BYTES as u64);
        assert_eq!(constant("SESSIONS_MAX"), SESSIONS_MAX as u64);
        assert_eq!(constant("FRAME_UP"), FRAME_UP as u64);
        assert_eq!(constant("FRAME_DOWN"), FRAME_DOWN as u64);
    }

    #[cfg(windows)]
    #[test]
    fn restricted_operations_pin_the_directory_and_reject_protected_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        fs::create_dir(&root).unwrap();
        as_account(false, || {
            let _held = pin_dirs(&root, false)?;
            assert!(fs::rename(&root, temp.path().join("swapped")).is_err());
            Ok(())
        }).unwrap();
        use std::os::windows::process::CommandExt;
        let protected = root.join("private.txt");
        fs::write(&protected, "test").unwrap();
        // Deny Everyone read-data on a disposable fixture. Cleanup retains DELETE.
        assert!(std::process::Command::new("icacls.exe").arg(&protected)
            .args(["/deny", "*S-1-1-0:(RD)"]).creation_flags(0x0800_0000)
            .output().unwrap().status.success());
        assert_eq!(as_account(false, || read_regular(&protected).map(drop)), Err("admin-required"));
    }

    /// Lets only Administrators and SYSTEM into `path`, whatever its access list held, and reads the list back.
    #[cfg(windows)]
    fn only_administrators(path: &Path) {
        use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
        use windows_sys::Win32::{Foundation::LocalFree, Security::{*, Authorization::*}};
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let name = wide(path.as_os_str());
        let sddl = wide(if path.is_dir() { "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)" } else { "D:P(A;;FA;;;SY)(A;;FA;;;BA)" }.as_ref());
        // SAFETY: null-terminated names, and descriptors that Windows allocates and this frees after use.
        unsafe {
            let mut descriptor = null_mut();
            assert_ne!(ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()), 0);
            assert_ne!(SetFileSecurityW(name.as_ptr(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, descriptor), 0);
            LocalFree(descriptor);
            let (mut acl, mut descriptor) = (null_mut(), null_mut());
            assert_eq!(GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut acl, null_mut(), &mut descriptor), 0);
            assert_eq!((*acl).AceCount, 2, "{}", path.display());
            LocalFree(descriptor);
        }
    }

    /// The User identity against folders Windows itself protects, read-only, and against disposable fixtures whose
    /// ACLs deny this account or admit only Administrators. Run with --nocapture for the table.
    #[cfg(windows)]
    #[test]
    fn the_user_identity_meets_real_windows_folder_acls() {
        use std::os::windows::process::CommandExt;
        let icacls = |path: &Path, args: &[&str]| std::process::Command::new("icacls.exe").arg(path).args(args)
            .creation_flags(0x0800_0000).output().is_ok_and(|o| o.status.success());
        let me = std::process::Command::new("whoami.exe").args(["/user", "/fo", "csv", "/nh"]).creation_flags(0x0800_0000)
            .output().ok().and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|t| t.trim().rsplit(',').next().map(|s| s.trim_matches('"').to_owned())).unwrap();
        assert!(me.starts_with("S-1-5-"), "{me}");
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        // Gives this account its access back, even when an assertion fails, so the fixtures can be removed.
        struct Restore(PathBuf, String);
        impl Drop for Restore {
            fn drop(&mut self) {
                for dir in ["denied", "admins"].map(|d| self.0.join(d)) {
                    for args in [vec!["/remove:d".to_owned(), format!("*{}", self.1)], vec!["/grant".to_owned(), format!("*{}:(OI)(CI)F", self.1), "/T".to_owned()]] {
                        let _ = std::process::Command::new("icacls.exe").arg(&dir).args(&args).creation_flags(0x0800_0000).output();
                    }
                }
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let restore = Restore(base.clone(), me.clone());
        // Denies this account's own SID: the filtered and the elevated token alike.
        let denied = base.join("denied");
        fs::create_dir(&denied).unwrap();
        fs::write(denied.join("inside.txt"), "x").unwrap();
        assert!(icacls(&denied, &["/deny", &format!("*{me}:(OI)(CI)(RD,REA,RA,X)")]));
        // Only SYSTEM and Administrators: the filtered token holds Administrators for deny only.
        let admins = base.join("admins");
        fs::create_dir(&admins).unwrap();
        fs::write(admins.join("inside.txt"), "x").unwrap();
        // The whole list is replaced. Where the parent passes nothing on (GitHub's runners), Windows gives a new folder
        // explicit entries for its creator's session, which removing inherited ones would leave in place.
        only_administrators(&admins.join("inside.txt"));
        only_administrators(&admins);
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into()));
        let drive = windows.ancestors().last().unwrap().to_path_buf();
        let config = windows.join("System32").join("config");
        let others: Vec<PathBuf> = fs::read_dir(drive.join("Users")).map(|d| d.flatten().map(|e| e.path())
            .filter(|p| p.join("NTUSER.DAT").exists() && !std::env::var_os("USERPROFILE").is_some_and(|me| Path::new(&me) == p)
                && !p.file_name().is_some_and(|n| ["Default", "Default User", "Public", "All Users"].iter().any(|d| n.eq_ignore_ascii_case(d))))
            .collect()).unwrap_or_default();
        // (path, the User identity must be refused)
        let mut probes: Vec<(PathBuf, bool)> = vec![
            (config.clone(), true),
            (config.join("SAM"), true),
            (drive.join("Program Files").join("WindowsApps"), true),
            (drive.join("System Volume Information"), true),
            (drive.join("ProgramData").join("Microsoft").join("Crypto").join("RSA").join("MachineKeys"), false),
            (drive.join("Users").join("Default").join("NTUSER.DAT"), false),
            (denied.clone(), true),
            (denied.join("inside.txt"), true),
            (admins.clone(), true),
            (admins.join("inside.txt"), true),
        ];
        probes.extend(others.iter().map(|p| (p.join("NTUSER.DAT"), true)));
        let probe = |path: &Path, admin: bool| -> String {
            let result = as_account(admin, || {
                let meta = fs::symlink_metadata(path).map_err(|_| "failed")?;
                if meta.is_dir() {
                    let _held = pin_dirs(path, false)?;
                    list(path).map(|(entries, _)| format!("listed {}", entries.len()))
                } else {
                    let _held = pin_dirs(path.parent().ok_or("invalid")?, false)?;
                    read_regular(path).and_then(|mut f| f.read(&mut [0u8; 1]).map_err(|_| "failed")).map(|_| "read".to_owned())
                }
            });
            result.unwrap_or_else(|reason| reason.to_owned())
        };
        let mut wrong = Vec::new();
        println!("| path | User identity | Admin identity (this process) |\n|---|---|---|");
        for (path, refused) in &probes {
            if !path.parent().is_some_and(Path::exists) {
                println!("| {} | absent | absent |", path.display());
                continue;
            }
            let (user, admin) = (probe(path, false), probe(path, true));
            println!("| {} | {user} | {admin} |", path.display());
            if *refused && user != "admin-required" { wrong.push(format!("{}: {user}", path.display())); }
        }
        // Junctions inside a root to each protected folder are refused before Windows is asked.
        let root = base.join("root");
        fs::create_dir(&root).unwrap();
        for (name, target) in [("config", &config), ("denied", &denied), ("admins", &admins)] {
            let link = root.join(name);
            assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(target)
                .creation_flags(0x0800_0000).output().is_ok_and(|o| o.status.success()));
            let segments = [name.to_owned()];
            for admin in [false, true] {
                assert_eq!(as_account(admin, || folder(&root, &segments)), Err("not-found"), "{name}");
                assert_eq!(as_account(admin, || pin_folder(&root, &segments).map(drop)), Err("denied"), "{name}");
                assert_eq!(as_account(admin, || entry(&root, &[], name).map(drop)), Err("not-found"), "{name}");
                assert_eq!(as_account(admin, || entry(&root, &segments, "SAM").map(drop)), Err("not-found"), "{name}");
            }
            println!("| junction {} -> {} | refused | refused |", link.display(), target.display());
        }
        assert_eq!(list(&root).unwrap().0.len(), 0, "junctions are not listed");
        // The host's own refusal is the same for both identities: an Admin would not get further.
        assert_eq!(as_account(false, || Err::<(), _>("denied")), Err("denied"));
        assert_eq!(as_account(false, || Err::<(), _>("failed")), Err("admin-required"));
        assert_eq!(as_account(true, || Err::<(), _>("failed")), Err("failed"));
        // The account's own folders still open for both identities.
        for admin in [false, true] {
            let roots = as_account(admin, || Ok(user_roots())).unwrap();
            assert!(!roots.is_empty(), "the user's own folders are offered");
            for r in &roots {
                assert!(as_account(admin, || pin_dirs(&r.path, false).and_then(|_| list(&r.path)).map(drop)).is_ok(), "{}", r.path.display());
            }
        }
        drop(restore);
        assert!(!base.exists(), "the fixtures are removed");
        assert!(wrong.is_empty(), "the User identity reached protected paths: {wrong:?}");
    }

    #[test]
    fn names_that_leave_a_folder_or_mean_something_else_are_refused() {
        for bad in ["", ".", "..", "a/b", "a\\b", "C:", "notes.txt:secret", "file::$DATA", "CON", "con.txt", "LPT1", "nul .txt", "COM\u{b9}",
            "trailing.", "trailing ", " leading", "a*b", "a?b", "\u{202e}gpj.exe", "tab\there", &"x".repeat(256)] {
            assert!(!valid_segment(bad), "{bad:?} must be refused");
        }
        for good in ["report.pdf", "Ünïcode ✓", "a b", ".gitignore", "console.log", "COM10", &"x".repeat(255)] {
            assert!(valid_segment(good), "{good:?} must be allowed");
        }
    }

    #[test]
    fn paths_stay_inside_their_root() {
        let dir = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        let root = base.join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        fs::write(root.join("file.txt"), b"x").unwrap();
        fs::write(base.join("outside").join("secret.txt"), b"s").unwrap();
        let root = fs::canonicalize(root).unwrap();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(folder(&root, &[]).unwrap(), root);
        assert_eq!(folder(&root, &s(&["sub"])).unwrap(), root.join("sub"));
        assert_eq!(folder(&root, &s(&[".."])), Err("invalid"));
        assert_eq!(folder(&root, &s(&["sub", "..", ".."])), Err("invalid"));
        assert_eq!(folder(&root, &s(&["..\\outside"])), Err("invalid"));
        assert_eq!(folder(&root, &s(&["C:\\Windows"])), Err("invalid"));
        assert_eq!(folder(&root, &s(&["missing"])), Err("not-found"));
        assert_eq!(folder(&root, &s(&["file.txt"])), Err("not-found"), "a file is not a folder");
        assert_eq!(folder(&root, &vec!["sub".to_string(); DEPTH_MAX + 1]), Err("invalid"));
        assert_eq!(entry(&root, &[], "file.txt").unwrap().0, root.join("file.txt"));
        assert_eq!(entry(&root, &[], "file.txt:stream").map(|e| e.0), Err("invalid"));
        assert_eq!(entry(&root, &[], "..").map(|e| e.0), Err("invalid"));
        // A junction (or a symbolic link elsewhere) to a folder outside is never followed, whether as a folder or an entry.
        let link = root.join("escape");
        #[cfg(windows)]
        let made = {
            use std::os::windows::process::CommandExt;
            std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(base.join("outside"))
                .creation_flags(0x0800_0000).output().is_ok_and(|o| o.status.success())
        };
        #[cfg(not(windows))]
        let made = std::os::unix::fs::symlink(base.join("outside"), &link).is_ok();
        assert!(made, "the test needs a junction or link");
        assert_eq!(folder(&root, &s(&["escape"])), Err("not-found"));
        assert_eq!(entry(&root, &[], "escape").map(|e| e.0), Err("not-found"));
        assert_eq!(entry(&root, &s(&["escape"]), "secret.txt").map(|e| e.0), Err("not-found"));
        let (listed, _) = list(&root).unwrap();
        assert_eq!(listed.iter().map(|e| e["name"].as_str().unwrap()).collect::<Vec<_>>(), ["sub", "file.txt"], "links are not listed, folders first");
        // A system folder or a drive is never a root.
        assert!(system_folder(Path::new(if cfg!(windows) { "C:\\" } else { "/" })));
        if let Some(windows) = std::env::var_os("SystemRoot") {
            assert!(system_folder(&fs::canonicalize(windows).unwrap()));
        }
        assert!(!system_folder(&root));
    }

    #[tokio::test]
    async fn browse_upload_and_download_with_checks() {
        let _turn = SERIAL.lock().await;
        let (mut f, _dir, root) = setup();
        fs::write(root.join("existing.txt"), b"old").unwrap();
        let opened = open(&mut f, ID);
        assert_eq!(opened, json!({ "op": "files-opened", "id": ID, "roots": [{ "id": "documents", "name": "Documents" }] }));
        // A replayed open id is refused, and so is one whose lifetime is out of range.
        f.on_text("files-close", &json!({ "id": ID }), true);
        assert_eq!(open(&mut f, ID)["reason"], "invalid");
        let other = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";
        f.on_text("files-open", &json!({ "id": other, "ttlMs": 3_600_000 }), true);
        assert_eq!(text(&mut f)["reason"], "invalid");
        f.on_text("files-open", &json!({ "id": "efefefefefefefefefefefefefefefef", "ttlMs": 10_000 }), false);
        assert_eq!(text(&mut f)["reason"], "unavailable", "not before the dashboard is confirmed");
        // A fresh id opens.
        let mut f2 = Files::with(switches, f.roots.clone());
        assert_eq!(open(&mut f2, ID)["op"], "files-opened");
        let f = &mut f2;

        ask(f, json!({ "t": "mkdir", "rid": "1", "root": "documents", "path": [], "name": "New" }));
        assert_eq!(answer(f).await, json!({ "t": "ok", "rid": "1" }));
        ask(f, json!({ "t": "mkdir", "rid": "2", "root": "documents", "path": [], "name": "New" }));
        assert_eq!(answer(f).await["reason"], "exists");
        ask(f, json!({ "t": "mkdir", "rid": "3", "root": "documents", "path": [], "name": "desktop.ini" }));
        assert_eq!(answer(f).await["reason"], "invalid");
        ask(f, json!({ "t": "list", "rid": "4", "root": "documents", "path": [] }));
        let listing = answer(f).await;
        assert_eq!(listing["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect::<Vec<_>>(), ["New", "existing.txt"]);
        ask(f, json!({ "t": "list", "rid": "5", "root": "system", "path": [] }));
        assert_eq!(answer(f).await["reason"], "invalid", "only offered roots");

        // An upload over a taken name needs the person's choice.
        let body = b"hello from the browser".repeat(5000);
        ask(f, json!({ "t": "put", "xid": XID, "root": "documents", "path": [], "name": "existing.txt", "size": body.len(), "conflict": "fail" }));
        assert_eq!(text(f)["msg"]["reason"], "exists");
        ask(f, json!({ "t": "put", "xid": XID, "root": "documents", "path": ["New"], "name": "upload.bin", "size": body.len() }));
        assert_eq!(text(f)["msg"], json!({ "t": "accept", "xid": XID }));
        assert!(fs::read_dir(root.join("New")).unwrap().count() == 1, "only the hidden partial file");
        ask(f, json!({ "t": "list", "rid": "6", "root": "documents", "path": ["New"] }));
        assert_eq!(answer(f).await["entries"], json!([]), "partial uploads are not listed");
        for piece in body.chunks(CHUNK_BYTES) {
            f.on_binary(&chunk(piece));
        }
        assert_eq!(text(f)["msg"], json!({ "t": "ack", "xid": XID, "bytes": body.len() }));
        // A wrong checksum discards the upload.
        ask(f, json!({ "t": "done", "xid": XID, "sha256": sha(b"something else") }));
        assert_eq!(text(f)["msg"]["reason"], "checksum");
        assert_eq!(fs::read_dir(root.join("New")).unwrap().count(), 0, "nothing left behind");
        ask(f, json!({ "t": "put", "xid": XID, "root": "documents", "path": ["New"], "name": "upload.bin", "size": body.len() }));
        text(f);
        for piece in body.chunks(CHUNK_BYTES) {
            f.on_binary(&chunk(piece));
        }
        text(f);
        ask(f, json!({ "t": "done", "xid": XID, "sha256": sha(&body) }));
        assert_eq!(text(f)["msg"], json!({ "t": "complete", "xid": XID, "name": "upload.bin" }));
        assert_eq!(fs::read(root.join("New").join("upload.bin")).unwrap(), body);

        // Keep both and replace are explicit choices.
        for (conflict, saved, content) in [("rename", "existing (1).txt", &b"two"[..]), ("replace", "existing.txt", &b"three"[..])] {
            ask(f, json!({ "t": "put", "xid": XID, "root": "documents", "path": [], "name": "existing.txt", "size": content.len(), "conflict": conflict }));
            assert_eq!(text(f)["msg"]["t"], "accept");
            f.on_binary(&chunk(content));
            text(f);
            ask(f, json!({ "t": "done", "xid": XID }));
            assert_eq!(text(f)["msg"]["name"], saved);
            assert_eq!(fs::read(root.join(saved)).unwrap(), content);
        }
        // Shell file kinds get a harmless extension.
        ask(f, json!({ "t": "put", "xid": XID, "root": "documents", "path": [], "name": "evil.lnk", "size": 1 }));
        text(f);
        f.on_binary(&chunk(b"x"));
        text(f);
        ask(f, json!({ "t": "done", "xid": XID }));
        assert_eq!(text(f)["msg"]["name"], "evil.lnk.download");

        // Downloads stream within the window and end with the file's hash.
        ask(f, json!({ "t": "get", "xid": XID, "root": "documents", "path": ["New"], "name": "upload.bin" }));
        assert_eq!(text(f)["msg"], json!({ "t": "offer", "xid": XID, "name": "upload.bin", "size": body.len() }));
        assert!(f.next_chunk().is_none(), "nothing before the browser accepts");
        ask(f, json!({ "t": "accept", "xid": XID }));
        let mut got = Vec::new();
        let digest = loop {
            match f.next_chunk() {
                Some(Out::Binary(frame)) => {
                    assert_eq!(&frame[..16], &session_prefix(ID).unwrap()[..]);
                    assert_eq!(frame[16], FRAME_DOWN);
                    got.extend_from_slice(&frame[25..]);
                    ask(f, json!({ "t": "ack", "xid": XID, "bytes": got.len() }));
                }
                Some(Out::Text(t)) => break serde_json::from_str::<Value>(&t).unwrap()["msg"]["sha256"].as_str().unwrap().to_owned(),
                None => panic!("the download stalled"),
            }
        };
        assert_eq!(got, body);
        assert_eq!(digest, sha(&body));
        ask(f, json!({ "t": "complete", "xid": XID }));

        // Renames never replace existing files.
        ask(f, json!({ "t": "rename", "rid": "7", "root": "documents", "path": [], "name": "existing.txt", "to": "existing (1).txt" }));
        assert_eq!(answer(f).await["reason"], "exists");
        assert_eq!(fs::read(root.join("existing.txt")).unwrap(), b"three");
        ask(f, json!({ "t": "rename", "rid": "8", "root": "documents", "path": [], "name": "existing.txt", "to": "renamed.txt" }));
        assert_eq!(answer(f).await["t"], "ok");
        ask(f, json!({ "t": "rename", "rid": "9", "root": "documents", "path": [], "name": "renamed.txt", "to": "x.url" }));
        assert_eq!(answer(f).await["reason"], "invalid");

        // The switches decide each request: read-only refuses changes, and turning a direction off stops its transfer.
        WRITE.store(false, Ordering::SeqCst);
        ask(f, json!({ "t": "mkdir", "rid": "12", "root": "documents", "path": [], "name": "Nope" }));
        assert_eq!(text(f)["msg"]["reason"], "disabled");
        ask(f, json!({ "t": "get", "xid": XID, "root": "documents", "path": ["New"], "name": "upload.bin" }));
        text(f);
        ask(f, json!({ "t": "accept", "xid": XID }));
        READ.store(false, Ordering::SeqCst);
        f.refresh();
        assert_eq!(text(f), json!({ "op": "files-closed", "id": ID, "reason": "unavailable" }), "both off closes the file manager");
        READ.store(true, Ordering::SeqCst);
        WRITE.store(true, Ordering::SeqCst);
    }

    #[tokio::test]
    async fn upload_cannot_finish_after_write_access_is_turned_off() {
        let _turn = SERIAL.lock().await;
        let (mut f, _dir, root) = setup();
        open(&mut f, ID);
        ask(&mut f, json!({ "t": "put", "xid": XID, "root": "documents", "path": [], "name": "upload.bin", "size": 1 }));
        assert_eq!(text(&mut f)["msg"]["t"], "accept");
        f.on_binary(&chunk(b"x"));
        assert_eq!(text(&mut f)["msg"]["t"], "ack");

        WRITE.store(false, Ordering::SeqCst);
        // The last message can arrive before next() notices the switch has changed.
        ask(&mut f, json!({ "t": "done", "xid": XID }));
        WRITE.store(true, Ordering::SeqCst);
        assert_eq!(text(&mut f)["msg"], json!({ "t": "cancel", "xid": XID, "reason": "disabled" }));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn an_unfinished_upload_leaves_nothing() {
        let _turn = SERIAL.lock().await;
        let (mut f, _dir, root) = setup();
        open(&mut f, ID);
        ask(&mut f, json!({ "t": "put", "xid": XID, "root": "documents", "path": [], "name": "half.bin", "size": 10 }));
        text(&mut f);
        f.on_binary(&chunk(b"12345"));
        // More than announced is refused and removed.
        f.on_binary(&chunk(b"1234567890"));
        assert_eq!(text(&mut f)["msg"]["reason"], "failed");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        ask(&mut f, json!({ "t": "put", "xid": XID, "root": "documents", "path": [], "name": "half.bin", "size": 10 }));
        text(&mut f);
        f.on_binary(&chunk(b"12345"));
        f.on_text("files-close", &json!({ "id": ID }), true);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0, "closing removes the partial file");
        // Frames for another session are ignored.
        let mut stray = chunk(b"x");
        stray[0] ^= 1;
        f.on_binary(&stray);
        assert!(f.out_rx.try_recv().is_err());
    }
}
