//! Windows permission prompts answered from elsewhere (docs/uac-internals.md). A helper that runs as SYSTEM sees and answers them,
//! and takes the input of Administrative sessions. This app only passes sealed records between the helper's pipe and
//! the dashboard: it can lose them, never read, change or make one.

use crate::{Host, Status, level};
use std::sync::{atomic::{AtomicBool, Ordering}, mpsc};
use tokio::sync::oneshot;

/// Starts every record on the dashboard's socket, both ways (protocol/protocol.json `relayTag`).
pub const TAG: &[u8; 16] = b"remote-uac-relay";
/// The helper's largest record: the header, the payload and the tag (helper/src/channel.rs).
const MAX_RECORD: usize = 85 + 512 * 1024 + 16;

/// SHA-256 of the helper this build ships (scripts/build.mjs). A development build without one can't install it.
pub const HELPER_SHA256: Option<&str> = option_env!("REMOTE_UAC_HELPER_SHA256");

/// The dashboard reached the enrolled helper, over the connection now open.
static READY: AtomicBool = AtomicBool::new(false);

pub fn ready() -> bool {
    READY.load(Ordering::SeqCst)
}

/// Returns whether that changed.
pub fn set_ready(on: bool) -> bool {
    READY.swap(on, Ordering::SeqCst) != on
}

/// Clears `ready` with the connection it was about.
pub struct Connection;
impl Drop for Connection {
    fn drop(&mut self) {
        set_ready(false);
    }
}

/// The folder only the elevated step creates and removes. Its files can't be read from here.
#[cfg(windows)]
fn on_disk() -> bool {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, sync::OnceLock};
    use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_ProgramFilesX64, SHGetKnownFolderPath}};
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let mut raw = std::ptr::null_mut();
        // SAFETY: Windows allocates a NUL-terminated string, freed once whatever the result.
        unsafe {
            let ok = SHGetKnownFolderPath(&FOLDERID_ProgramFilesX64, 0, std::ptr::null_mut(), &mut raw) == 0 && !raw.is_null();
            let path = ok.then(|| {
                let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
                PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len))).join("Remote UAC Helper")
            });
            CoTaskMemFree(raw.cast());
            path
        }
    }).as_ref().is_some_and(|p| p.is_dir())
}

#[cfg(not(windows))]
fn on_disk() -> bool {
    false
}

/// Whether the helper is installed and this computer still allows what it is for. A level lowered without the
/// administrator who could remove it leaves the helper behind, and unreachable.
pub fn installed() -> bool {
    level::current() == level::Level::Administrative && on_disk()
}

/// "Answer Windows permission prompts remotely" (docs/uac.md): installs or removes the helper after one UAC prompt.
/// Turned on, it works once the owner entered the code the helper shows here.
pub async fn set_helper(host: &Host, on: bool) -> Result<Status, String> {
    crate::check_local_edit(!on, host.occupied())?;
    let source = if on {
        let sha256 = HELPER_SHA256.ok_or("This build came without the helper for permission prompts.")?;
        if level::current() != level::Level::Administrative { return Err("Choose the Administrative level first.".into()); }
        let bridge = host.current().filter(|b| b.state().connected).ok_or("Connect to the dashboard first.")?;
        let device = host.revocations.active(bridge.origin()).ok_or("Pair this computer first.")?.device_id;
        let helper = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("remote-uac-helper.exe");
        if !helper.is_file() { return Err("The helper for permission prompts is missing. Install Remote Connect again.".into()); }
        let key = bridge.uac_key().await?;
        // Somebody may have connected meanwhile.
        host.require_nobody()?;
        Some(install_source(helper.to_str().ok_or("Remote Connect is in a folder with an unusual name.")?, sha256, &device, &key))
    } else { None };
    run_installer(source).await?;
    crate::log::line(if on { "permission helper installed" } else { "permission helper removed" });
    crate::apply_policy();
    if let Some(bridge) = host.current() { bridge.refresh(); }
    Ok(host.status())
}

/// Whether an administrator here allowed the lock screen to be used from elsewhere. The helper reads the same value and
/// decides by it (helper/src/observation.rs). This is for the window and the dashboard's messages.
pub fn lock_screen() -> bool {
    installed() && lock_screen_value()
}

#[cfg(windows)]
fn lock_screen_value() -> bool {
    use windows_sys::{core::w, Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_SUBKEY_WOW6464KEY}};
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: both names are NUL terminated, and the buffer is passed with its size.
    let read = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, w!(r"SOFTWARE\Remote UAC Helper"), w!("LockScreen"), RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(), (&raw mut value).cast(), &mut size)
    };
    read == 0 && value == 1
}

#[cfg(not(windows))]
fn lock_screen_value() -> bool {
    false
}

/// "Use the lock screen remotely" (docs/uac.md), after one UAC prompt. Turning it on also needs a Yes at this computer, in
/// a window nobody can reach remotely (helper/src/confirm.rs), and the helper this version came with.
pub async fn set_lock_screen(host: &Host, on: bool) -> Result<Status, String> {
    crate::check_local_edit(!on, host.occupied())?;
    let sha256 = if on {
        if !installed() { return Err("Turn on Answer Windows permission prompts remotely first.".into()); }
        Some(HELPER_SHA256.ok_or("This build came without the helper for permission prompts.")?)
    } else { None };
    run_lock_screen(sha256).await?;
    crate::log::line(if on { "remote use of the lock screen allowed" } else { "remote use of the lock screen turned off" });
    if let Some(bridge) = host.current() { bridge.refresh(); }
    Ok(host.status())
}

#[cfg(all(windows, not(test)))]
async fn run_lock_screen(sha256: Option<&'static str>) -> Result<(), String> {
    match crate::rt::spawn_blocking(move || crate::vdd::set_lock_screen(sha256)).await.map_err(|e| e.to_string())?? {
        0 => Ok(()),
        1223 => Err("Windows didn't get an administrator's permission, so nothing changed.".into()),
        170 => Err("Another change is running. Try again in a moment.".into()),
        6 => Err("The helper on this computer is from an older version. Turn Answer Windows permission prompts remotely off and on again, then try this again.".into()),
        7 => Err("Nobody at this computer chose Yes, so nothing changed.".into()),
        code => Err(format!("Couldn't change this setting (code {code}).")),
    }
}

#[cfg(not(all(windows, not(test))))]
async fn run_lock_screen(_: Option<&'static str>) -> Result<(), String> {
    Err("Using the lock screen remotely needs Windows.".into())
}

/// The elevated step: installs from `source`, or removes the helper without one.
#[cfg(all(windows, not(test)))]
async fn run_installer(source: Option<String>) -> Result<(), String> {
    match crate::rt::spawn_blocking(move || crate::vdd::set_uac_helper(source.as_deref())).await.map_err(|e| e.to_string())?? {
        0 => Ok(()),
        1223 => Err("Windows didn't get an administrator's permission, so nothing changed.".into()),
        170 => Err("Another change is running. Try again in a moment.".into()),
        4 => Err("The helper isn't the one this version came with. Install Remote Connect again.".into()),
        code => Err(format!("Couldn't change the helper for permission prompts (code {code}).")),
    }
}

#[cfg(not(all(windows, not(test))))]
async fn run_installer(_: Option<String>) -> Result<(), String> {
    Err("Answering permission prompts needs Windows.".into())
}

/// What the elevated step gets (installer-level.ps1 uac-install), one value a line.
fn install_source(helper: &str, sha256: &str, device: &str, key: &str) -> String {
    [helper, sha256, device, key].join("\n")
}

pub enum Event {
    /// The helper's pipe opened or closed.
    Up(bool),
    Record(Vec<u8>),
}

/// The helper's pipe for one dashboard connection. Its thread ends when this is dropped.
pub struct Relay {
    to_helper: mpsc::SyncSender<Vec<u8>>,
    pub events: tokio::sync::mpsc::Receiver<Event>,
    /// Waits for the dashboard's key for a new helper (set_helper). It goes with the connection it was asked on.
    key: Option<oneshot::Sender<String>>,
}

impl Relay {
    pub fn start() -> Self {
        // Input is small and frequent. A helper that stops reading loses it: the records after a gap don't open, and
        // the dashboard starts over.
        let (to_helper, from_dashboard) = mpsc::sync_channel(256);
        let (tx, events) = tokio::sync::mpsc::channel(8);
        #[cfg(all(windows, not(test)))]
        std::thread::spawn(move || pipe::relay(from_dashboard, tx));
        #[cfg(not(all(windows, not(test))))]
        drop((from_dashboard, tx));
        Self { to_helper, events, key: None }
    }

    pub fn awaits_key(&mut self, key: oneshot::Sender<String>) {
        self.key = Some(key);
    }

    pub fn key_arrived(&mut self, key: &str) {
        let valid = key.len() == 64 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !valid { return; }
        if let Some(tx) = self.key.take() { let _ = tx.send(key.to_owned()); }
    }

    /// A frame from the dashboard. False when it isn't for the helper.
    pub fn take(&self, frame: &[u8]) -> bool {
        let Some(record) = frame.strip_prefix(TAG) else { return false };
        if !record.is_empty() && record.len() <= MAX_RECORD { let _ = self.to_helper.try_send(record.to_vec()); }
        true
    }
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod pipe {
    use super::{Event, MAX_RECORD};
    use std::{fs::File, io::{self, Read, Write}, os::windows::io::{AsRawHandle, FromRawHandle}, ptr::null_mut, sync::mpsc::{Receiver, RecvTimeoutError}, time::{Duration, Instant}};
    use tokio::sync::mpsc::Sender;
    use windows_sys::{core::w, Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{CreateFileW, OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT},
        System::Pipes::{PeekNamedPipe, SetNamedPipeHandleState, PIPE_READMODE_MESSAGE},
    }};

    const RETRY: Duration = Duration::from_secs(1);
    /// Between looks at the pipe: short while records go back and forth, since every mouse step passes here.
    const BUSY: Duration = Duration::from_millis(5);
    const IDLE: Duration = Duration::from_millis(30);

    /// Passes records on until the dashboard connection ends (both channels close with it).
    pub fn relay(from_dashboard: Receiver<Vec<u8>>, to_dashboard: Sender<Event>) {
        loop {
            // Nothing sent before the pipe opened can be of use after.
            loop {
                match from_dashboard.try_recv() {
                    Ok(_) => continue,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                }
            }
            if let Some(pipe) = super::installed().then(open).and_then(Result::ok) {
                if to_dashboard.blocking_send(Event::Up(true)).is_err() { return; }
                if serve(pipe, &from_dashboard, &to_dashboard).is_ok() { return; }
                if to_dashboard.blocking_send(Event::Up(false)).is_err() { return; }
            }
            std::thread::sleep(RETRY);
        }
    }

    /// Exactly the rights the helper gives (helper/src/pipe.rs), and no more than this process's identity for whoever
    /// owns the other end.
    fn open() -> io::Result<File> {
        // SAFETY: a constant NUL-terminated name. The handle is checked and owned.
        unsafe {
            let raw = CreateFileW(w!(r"\\.\pipe\Remote.Uac.v1"), 0x0010_0183, 0, null_mut(), OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, null_mut());
            if raw == INVALID_HANDLE_VALUE { return Err(io::Error::last_os_error()); }
            let pipe = File::from_raw_handle(raw);
            let mode = PIPE_READMODE_MESSAGE;
            if SetNamedPipeHandleState(raw, &mode, null_mut(), null_mut()) == 0 { return Err(io::Error::last_os_error()); }
            Ok(pipe)
        }
    }

    /// Ok when the dashboard connection ended, an error when the pipe did.
    fn serve(mut pipe: File, from_dashboard: &Receiver<Vec<u8>>, to_dashboard: &Sender<Event>) -> io::Result<()> {
        let mut busy_until = Instant::now();
        let mut looked = Instant::now();
        loop {
            match from_dashboard.recv_timeout(if Instant::now() < busy_until { BUSY } else { IDLE }) {
                Ok(record) => {
                    pipe.write_all(&record)?;
                    busy_until = Instant::now() + Duration::from_secs(1);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            while let Some(size) = waiting(&pipe)? {
                let mut record = vec![0; size];
                pipe.read_exact(&mut record)?;
                if to_dashboard.blocking_send(Event::Record(record)).is_err() { return Ok(()); }
            }
            if looked.elapsed() >= RETRY {
                looked = Instant::now();
                if !super::installed() { return Err(io::ErrorKind::PermissionDenied.into()); }
            }
        }
    }

    /// The size of the next record, if one is waiting.
    fn waiting(pipe: &File) -> io::Result<Option<usize>> {
        let mut size = 0;
        // SAFETY: only the out parameter for the next message's size is given.
        if unsafe { PeekNamedPipe(pipe.as_raw_handle(), null_mut(), 0, null_mut(), null_mut(), &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if size as usize > MAX_RECORD { return Err(io::ErrorKind::InvalidData.into()); }
        Ok((size > 0).then_some(size as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tagged_records_are_for_the_helper() {
        let (to_helper, got) = mpsc::sync_channel(1);
        let relay = Relay { to_helper, events: tokio::sync::mpsc::channel(1).1, key: None };
        let tagged = |body: &[u8]| [TAG.as_slice(), body].concat();
        assert!(!relay.take(b"remote-uac-relax record"));
        assert!(relay.take(&tagged(b"")) && relay.take(&tagged(&vec![0; MAX_RECORD + 1])));
        assert!(got.try_recv().is_err());
        assert!(relay.take(&tagged(b"record")));
        assert_eq!(got.try_recv().unwrap(), b"record");
    }

    #[test]
    fn a_key_is_taken_once_and_only_when_asked_for() {
        let mut relay = Relay::start();
        let key = "0a".repeat(32);
        relay.key_arrived(&key);
        let (tx, mut asked) = oneshot::channel();
        relay.awaits_key(tx);
        relay.key_arrived("not a key");
        relay.key_arrived(&key.to_uppercase());
        assert!(asked.try_recv().is_err());
        relay.key_arrived(&key);
        assert_eq!(asked.try_recv().unwrap(), key);
        let (tx, mut asked) = oneshot::channel();
        relay.awaits_key(tx);
        drop(relay);
        assert_eq!(asked.try_recv(), Err(oneshot::error::TryRecvError::Closed), "a lost connection ends the wait");
    }

    #[test]
    fn relayed_records_match_the_protocol_folder() {
        let shared = &crate::shared_protocol()["uac"];
        assert_eq!(shared["relayTag"].as_str().unwrap().as_bytes(), TAG);
        assert_eq!(shared["maxFrameBytes"], MAX_RECORD);
    }

    /// The script writes what this app and the helper read, and every removal of the helper takes it away.
    #[test]
    fn the_lock_screen_setting_is_one_value_that_goes_with_the_helper() {
        let (script, helper) = (include_str!("../installer-level.ps1"), include_str!("../helper/src/observation.rs"));
        for text in [script, helper, include_str!("uac.rs")] {
            assert!(text.contains(r"SOFTWARE\Remote UAC Helper") && text.contains("LockScreen"));
        }
        let remove = script.split("function Remove-Helper {").nth(1).unwrap();
        assert_eq!(remove.lines().nth(1).unwrap().trim(), "Set-LockScreen $false", "before anything can end the script");
        assert_eq!(script.matches("Set-LockScreen $true").count(), 1);
        assert!(!lock_screen() || installed());
    }

    #[test]
    fn the_script_checks_every_line_it_is_given() {
        let script = include_str!("../installer-level.ps1");
        assert!(script.contains(r#"$path, $hash, $device, $key = $src -split "`n""#));
        for (name, digits) in [("hash", 64), ("device", 32), ("key", 64)] {
            assert!(script.contains(&format!("${name} -notmatch '^[0-9a-f]{{{digits}}}\\z'")), "{name}");
        }
        assert!(script.contains(r"$src -notmatch '^[0-9a-f]{64}\z' -or -not [IO.File]::Exists($helper)"));
        assert_eq!(install_source(r"C:\a b\h.exe", "h", "d", "k"), "C:\\a b\\h.exe\nh\nd\nk");
    }
}
