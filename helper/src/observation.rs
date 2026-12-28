//! What Windows says: which desktop takes input, whether the console is locked, and the verified prompt process.

use crate::link::Target;
use std::{
    mem::{size_of, size_of_val},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, FILETIME, HANDLE, HWND, WAIT_TIMEOUT},
    Globalization::{CSTR_EQUAL, CompareStringOrdinal},
    Security::{
        GetTokenInformation, IsWellKnownSid, TOKEN_QUERY, TOKEN_STATISTICS, TOKEN_USER,
        TokenStatistics, TokenUser, WinLocalSystemSid,
    },
    Storage::FileSystem::SYNCHRONIZE,
    System::{
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_SUBKEY_WOW6464KEY, RegGetValueW},
        RemoteDesktop::{
            ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTS_SESSIONSTATE_LOCK,
            WTS_SESSIONSTATE_UNLOCK, WTSActive, WTSFreeMemory, WTSGetActiveConsoleSessionId, WTSINFOEXW, WTSQuerySessionInformationW,
            WTSQueryUserToken, WTSSessionInfoEx,
        },
        StationsAndDesktops::{
            CloseDesktop, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE, DESKTOP_HOOKCONTROL,
            DESKTOP_JOURNALPLAYBACK, DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS,
            GetProcessWindowStation, GetThreadDesktop, GetUserObjectInformationW, HDESK,
            OpenInputDesktop, SetThreadDesktop, UOI_NAME,
        },
        SystemInformation::GetSystemDirectoryW,
        Threading::{
            GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetProcessTimes,
            OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW, WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
};
use windows_sys::core::w;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Logon {
    session: u32,
    authentication_id: u64,
}

pub struct Candidate {
    target: Target,
    logon: Logon,
    process: OwnedHandle,
}

impl Candidate {
    pub fn target(&self) -> Target {
        self.target
    }

    /// Call on a SYSTEM thread already attached to Winlogon in the active console. This module
    /// never switches desktops. Hold the process handle while inspecting the candidate.
    pub fn foreground() -> Option<Self> {
        // SAFETY: the current process pseudo-handle is borrowed; no ownership transfer.
        let own = process_token(unsafe { GetCurrentProcess() })?;
        if !is_system(&own) {
            return None;
        }
        let logon = unlocked_console()?;
        if !on_prompt_desktop() {
            return None;
        }
        // SAFETY: the foreground query returns a borrowed window identifier. The PID is checked
        // against the live process, window, desktop and session again before we return it.
        let (window, pid, process) = unsafe {
            let window = GetForegroundWindow();
            let mut pid = 0;
            if window.is_null()
                || GetWindowThreadProcessId(window, &mut pid) == 0
                || session_of(pid)? != logon.session
            {
                return None;
            }
            let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid);
            if raw.is_null() {
                return None;
            }
            (window, pid, OwnedHandle::from_raw_handle(raw))
        };
        if !is_system(&process_token(process.as_raw_handle())?) || !is_system_consent(&process) {
            return None;
        }
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: valid process and writable output storage for all four timestamps.
        if unsafe {
            GetProcessTimes(
                process.as_raw_handle(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return None;
        }
        let creation_time =
            u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        let candidate = Self {
            logon,
            target: Target {
                pid,
                creation_time,
                window: window as usize,
            },
            process,
        };
        candidate.still_foreground().then_some(candidate)
    }

    /// Revalidation is an observation. It does not make a later global input operation atomic.
    pub fn still_foreground(&self) -> bool {
        if unlocked_console() != Some(self.logon) || !on_prompt_desktop() {
            return false;
        }
        let mut pid = 0;
        // SAFETY: the window identifier is used only for Win32 queries; the owned process handle
        // stays valid. WAIT_TIMEOUT on a zero-time wait means the process is still running.
        unsafe {
            let window = self.target.window as HWND;
            GetForegroundWindow() == window
                && GetWindowThreadProcessId(window, &mut pid) != 0
                && pid == self.target.pid
                && WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_TIMEOUT
        }
    }
}

fn process_token(process: HANDLE) -> Option<OwnedHandle> {
    let mut raw = null_mut();
    // SAFETY: a successful query returns a new owned token for the supplied process handle.
    unsafe {
        (OpenProcessToken(process, TOKEN_QUERY, &mut raw) != 0)
            .then(|| OwnedHandle::from_raw_handle(raw))
    }
}

fn is_system(token: &OwnedHandle) -> bool {
    let mut buffer = [0usize; 64];
    let mut used = 0;
    // SAFETY: buffer has pointer alignment and holds the TOKEN_USER and SID populated by Windows.
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut used,
        ) != 0
            && used as usize >= size_of::<TOKEN_USER>()
            && IsWellKnownSid(
                (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                WinLocalSystemSid,
            ) != 0
    }
}

fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0;
    // SAFETY: the out parameter is valid. Windows reports failure for unknown process IDs.
    (unsafe { ProcessIdToSessionId(pid, &mut session) } != 0).then_some(session)
}

/// The console session, when it is this process's own.
fn own_console() -> Option<u32> {
    // SAFETY: both calls are pure queries without pointer arguments.
    let (session, current) = unsafe { (WTSGetActiveConsoleSessionId(), GetCurrentProcessId()) };
    (session != 0 && session != u32::MAX && session_of(current)? == session).then_some(session)
}

/// Whether someone is signed in at this console and has it locked.
pub fn locked_console() -> bool {
    own_console().is_some_and(|session| session_is(session, WTS_SESSIONSTATE_LOCK))
}

pub fn unlocked_console() -> Option<Logon> {
    let session = own_console()?;
    if !session_is(session, WTS_SESSIONSTATE_UNLOCK) {
        return None;
    }
    let mut raw = null_mut();
    // SAFETY: WTSQueryUserToken returns an owned user token on success and a valid, aligned
    // TOKEN_STATISTICS buffer is supplied to GetTokenInformation.
    let authentication_id = unsafe {
        if WTSQueryUserToken(session, &mut raw) == 0 {
            return None;
        }
        let token = OwnedHandle::from_raw_handle(raw);
        let mut stats = TOKEN_STATISTICS::default();
        let mut used = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenStatistics,
            (&mut stats as *mut TOKEN_STATISTICS).cast(),
            size_of::<TOKEN_STATISTICS>() as u32,
            &mut used,
        ) == 0
        {
            return None;
        }
        u64::from(stats.AuthenticationId.HighPart as u32) << 32
            | u64::from(stats.AuthenticationId.LowPart)
    };
    Some(Logon {
        session,
        authentication_id,
    })
}

/// Whether someone is signed in to this session and it is in this state, locked or unlocked. Unknown is neither.
fn session_is(session: u32, state: u32) -> bool {
    let mut raw = null_mut();
    let mut size = 0;
    // SAFETY: Windows allocates the result. Verify the response is long enough before reading.
    unsafe {
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            session,
            WTSSessionInfoEx,
            &mut raw,
            &mut size,
        ) == 0
            || raw.is_null()
        {
            return false;
        }
        let matches = size as usize >= size_of::<WTSINFOEXW>() && {
            let result = raw.cast::<WTSINFOEXW>().read_unaligned();
            result.Level == 1 && {
                let info = result.Data.WTSInfoExLevel1;
                info.SessionId == session
                    && info.SessionState == WTSActive
                    && info.SessionFlags == state as i32
                    && info.UserName[0] != 0
            }
        };
        WTSFreeMemory(raw.cast());
        matches
    }
}

fn on_prompt_desktop() -> bool {
    // SAFETY: the station and thread desktop handles are borrowed.
    unsafe {
        if !object_named(GetProcessWindowStation(), "WinSta0")
            || !object_named(GetThreadDesktop(GetCurrentThreadId()), "Winlogon")
        {
            return false;
        }
    }
    input_desktop("Winlogon")
}

/// Whether the desktop with this name takes input now. It can be asked from any desktop.
pub fn input_desktop(name: &str) -> bool {
    // SAFETY: the opened desktop is checked and closed once.
    unsafe {
        let input = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if input.is_null() {
            return false;
        }
        let matches = object_named(input, name);
        CloseDesktop(input);
        matches
    }
}

/// Keeps this thread on the desktop that takes input. The thread must own no window.
#[derive(Default)]
pub struct InputDesktop(Option<HDESK>);

impl InputDesktop {
    /// Whether it had to move there, or None when Windows doesn't let this process there.
    pub fn follow(&mut self) -> Option<bool> {
        let access = DESKTOP_READOBJECTS
            | DESKTOP_WRITEOBJECTS
            | DESKTOP_CREATEWINDOW
            | DESKTOP_ENUMERATE
            | DESKTOP_HOOKCONTROL
            | DESKTOP_JOURNALPLAYBACK;
        // SAFETY: the opened desktop is closed once: at once when this thread is there already, and otherwise after
        // the thread has left it. The thread's own handle is borrowed.
        unsafe {
            let input = OpenInputDesktop(0, 0, access);
            if input.is_null() {
                return None;
            }
            let current = object_name(GetThreadDesktop(GetCurrentThreadId()));
            if current.is_some() && current == object_name(input) {
                CloseDesktop(input);
                return Some(false);
            }
            if SetThreadDesktop(input) == 0 {
                CloseDesktop(input);
                return None;
            }
            if let Some(before) = self.0.replace(input) {
                CloseDesktop(before);
            }
            Some(true)
        }
    }
}

/// Whether an administrator of this computer allows its lock screen to be used from elsewhere. Remote Connect's own
/// elevated script sets this (installer-level.ps1), and only administrators can write here.
pub fn lock_screen_allowed() -> bool {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: both names are NUL terminated, and the buffer is passed with its size.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Remote UAC Helper"),
            w!("LockScreen"),
            RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    read == ERROR_SUCCESS && value == 1
}

fn object_named(handle: HANDLE, expected: &str) -> bool {
    object_name(handle).is_some_and(|name| name.eq_ignore_ascii_case(expected))
}

fn object_name(handle: HANDLE) -> Option<String> {
    let mut name = [0u16; 64];
    let mut size = 0;
    // SAFETY: writes to the UTF-16 name buffer, with its capacity given in bytes.
    let ok = unsafe {
        GetUserObjectInformationW(
            handle,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &mut size,
        )
    };
    (ok != 0).then(|| String::from_utf16_lossy(name.split(|&unit| unit == 0).next().unwrap()))
}

fn is_system_consent(process: &OwnedHandle) -> bool {
    let mut system = [0u16; 1024];
    let mut image = [0u16; 1024];
    let mut image_len = image.len() as u32;
    // SAFETY: both path APIs take a writable UTF-16 buffer and its length in characters.
    let len = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if len == 0
        || len >= system.len()
        || unsafe {
            QueryFullProcessImageNameW(
                process.as_raw_handle(),
                0,
                image.as_mut_ptr(),
                &mut image_len,
            )
        } == 0
    {
        return false;
    }
    let mut expected = system[..len].to_vec();
    expected.extend(r"\consent.exe".encode_utf16());
    // SAFETY: the UTF-16 slices are readable for their specified character counts.
    unsafe {
        CompareStringOrdinal(
            expected.as_ptr(),
            expected.len() as i32,
            image.as_ptr(),
            image_len as i32,
            1,
        ) == CSTR_EQUAL
    }
}
