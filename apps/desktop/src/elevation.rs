//! Whether this copy runs as administrator, and starting it again that way.
//!
//! Windows lets a program type and click in administrator windows only when it runs as administrator itself, so remote
//! input there is allowed only then (main.rs Host::policy) and the dashboard hears it as `adminInput`. The person at
//! this computer starts it that way from the window, through Windows' own prompt, each time: there is no service, no
//! scheduled task and no automatic elevation. While it runs as administrator the terminal is off (terminal.rs), and
//! files act with the account's ordinary rights unless a dashboard Admin asks (files.rs).

/// Passed to the copy started as administrator, with the process id of the copy it replaces.
pub const REPLACE_ARG: &str = "--replace";

/// Whether this process has administrator rights, from its own token. Unknown counts as no.
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use std::{ptr::null_mut, sync::OnceLock};
    use windows_sys::Win32::{Foundation::CloseHandle, Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation}, System::Threading::{GetCurrentProcess, OpenProcessToken}};
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    *ELEVATED.get_or_init(|| {
        let mut token = null_mut();
        let mut info = TOKEN_ELEVATION::default();
        let mut len = 0;
        // SAFETY: the token handle is checked and closed once, and the out buffer's size is passed.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 { return false; }
            let read = GetTokenInformation(token, TokenElevation, (&raw mut info).cast(), size_of_val(&info) as u32, &mut len) != 0;
            CloseHandle(token);
            read && info.TokenIsElevated != 0
        }
    })
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// Asks Windows to start this program again as administrator, which shows its prompt. The caller then closes this copy.
/// Never compiled into tests, so they never prompt.
#[cfg(all(windows, not(test)))]
pub fn relaunch() -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::{Win32::{Foundation::ERROR_CANCELLED, UI::{Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW}, WindowsAndMessaging::SW_SHOWNORMAL}}, core::w};
    let exe: Vec<u16> = std::env::current_exe().map_err(|_| "Cannot locate Remote Host.")?.as_os_str().encode_wide().chain(Some(0)).collect();
    let args: Vec<u16> = format!("{REPLACE_ARG} {}", std::process::id()).encode_utf16().chain(Some(0)).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("runas"), lpFile: exe.as_ptr(), lpParameters: args.as_ptr(), nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: every string is null-terminated and lives through the call.
    if unsafe { ShellExecuteExW(&mut info) } != 0 { return Ok(()); }
    let error = std::io::Error::last_os_error();
    Err(if error.raw_os_error() == Some(ERROR_CANCELLED as i32) { "Windows didn't get permission, so nothing changed.".into() }
        else { format!("Windows couldn't start Remote Host as administrator: {error}") })
}

#[cfg(not(all(windows, not(test))))]
pub fn relaunch() -> Result<(), String> {
    Err("Running as administrator needs Windows.".into())
}

/// The process this copy replaces, when it was started by [`relaunch`].
pub fn replaced(args: impl Iterator<Item = String>) -> Option<u32> {
    let mut args = args.skip_while(|a| a != REPLACE_ARG);
    args.next()?;
    args.next()?.parse().ok()
}

/// Waits a while for the replaced copy to close, so this one can take over as the one running copy.
#[cfg(windows)]
pub fn wait_for(pid: u32) {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject}};
    // SAFETY: the handle is checked and closed once. It only waits.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() { return; }
        WaitForSingleObject(process, 20_000);
        CloseHandle(process);
    }
}

#[cfg(not(windows))]
pub fn wait_for(_: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_replaced_copy_is_named_by_its_process() {
        let args = |list: &[&str]| replaced(list.iter().map(|s| s.to_string()));
        assert_eq!(args(&["--replace", "412"]), Some(412));
        for none in [&["--minimized"][..], &["--replace"], &["--replace", "x"], &["412"]] { assert_eq!(args(none), None); }
        assert!(relaunch().is_err(), "tests never prompt");
    }
}
