use serde_json::{json, Value};

pub fn vdd_status() -> &'static str {
    if !cfg!(all(windows, target_arch = "x86_64")) { "not_supported" } else { status_name(crate::virtual_display::driver()) }
}

/// How the window names the driver's state. Every state but missing has the driver installed, so it can be uninstalled.
fn status_name(driver: crate::virtual_display::Driver) -> &'static str {
    use crate::virtual_display::Driver;
    match driver {
        Driver::Ready => "installed",
        Driver::Missing => "not_installed",
        Driver::Failed(_) => "failed",
        Driver::Disabled => "disabled",
        Driver::NeedsRestart => "needs_restart",
    }
}

/// Restarts the driver's device after Windows stopped it, from this computer's window. The person here approves it.
pub async fn vdd_restart() -> Result<Value, String> {
    if vdd_status() == "not_supported" { return Ok(json!({"status":"not_supported"})); }
    crate::rt::spawn_blocking(|| match crate::virtual_display::restart_driver() {
        Ok(_) => json!({"status":"restarted"}),
        Err(message) => json!({"status":"failed", "message":message}),
    }).await.map_err(|e| e.to_string())
}

/// Install, uninstall and restart wait for one another: one elevated change at a time.
static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Restarts the device with this instance id: one elevated pnputil call, its exit code, or 170 while another change runs.
/// The caller checks the id ([`crate::virtual_display::valid_instance`]). Never compiled into tests.
#[cfg(all(windows, not(test)))]
pub fn restart_device(instance: &str) -> Result<u32, String> {
    let Ok(_guard) = BUSY.try_lock() else { return Ok(170); };
    elevate(r"\pnputil.exe", &format!("/restart-device \"{instance}\""))
        .or_else(|e| e.raw_os_error().map(|code| code as u32).ok_or_else(|| e.to_string()))
}

pub async fn vdd_install(host: &crate::Host) -> Result<Value, String> {
    change(host, true).await
}

pub async fn vdd_uninstall(host: &crate::Host) -> Result<Value, String> {
    change(host, false).await
}

async fn change(host: &crate::Host, install: bool) -> Result<Value, String> {
    host.require_nobody()?;
    if vdd_status() == "not_supported" { return Ok(json!({"status":"not_supported"})); }
    crate::rt::spawn_blocking(move || {
        let Ok(_guard) = BUSY.try_lock() else { return result(170, install); };
        #[cfg(windows)]
        let code = run(install).unwrap_or_else(|e| e.raw_os_error().unwrap_or(1) as u32);
        #[cfg(not(windows))]
        let code = 4;
        result(code, install)
    }).await.map_err(|e| e.to_string())
}

fn result(code: u32, install: bool) -> Value {
    let status = match code {
        0 | 3010 if install => "installed",
        0 | 3010 => "uninstalled",
        1223 => "declined",
        _ => "failed",
    };
    json!({"status":status, "code":code, "restart":code == 3010})
}

#[cfg(windows)]
fn arguments(install: bool, src: &std::path::Path) -> String {
    script_arguments(include_str!("../installer-vdd.ps1"), if install { "install" } else { "uninstall" }, src.as_os_str())
}

/// An embedded script (installer-vdd.ps1, installer-level.ps1) with `$verb` and `$src` in front, as PowerShell
/// arguments. `src` reaches PowerShell only as base64 of its UTF-16, so no character in it can end the string or add code.
#[cfg(windows)]
fn script_arguments(source: &str, verb: &'static str, src: &std::ffi::OsStr) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::os::windows::ffi::OsStrExt;
    let path = STANDARD.encode(src.encode_wide().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    let mut script = format!("$verb='{verb}';$src=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('{path}'))\n");
    for line in source.lines().map(str::trim) {
        if !line.is_empty() && !line.starts_with('#') && !line.starts_with("//") {
            script.push_str(line);
            script.push('\n');
        }
    }
    let encoded = STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    format!("-NoLogo -NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {encoded}")
}

/// Installs the helper for Windows permission prompts (uac.rs) with `source`, or removes it with None, through the same
/// script as the level. Its exit code: 0 done, 4 not this release's helper, 5 the helper failed, 1223 declined. Never
/// compiled into tests.
#[cfg(all(windows, not(test)))]
pub fn set_uac_helper(source: Option<&str>) -> Result<u32, String> {
    let Ok(_guard) = BUSY.try_lock() else { return Ok(170); };
    let arguments = script_arguments(include_str!("../installer-level.ps1"), if source.is_some() { "uac-install" } else { "uac-remove" },
        std::ffi::OsStr::new(source.unwrap_or_default()));
    elevate(r"\WindowsPowerShell\v1.0\powershell.exe", &arguments)
        .or_else(|e| e.raw_os_error().map(|code| code as u32).ok_or_else(|| e.to_string()))
}

/// Writes the machine-wide capability level (level.rs) with installer-level.ps1, run the same way: one UAC prompt for
/// Windows PowerShell from System32, never a program from this user's folders. Its exit code: 0 done, 3 unsafe folder, 1223
/// declined. Never compiled into tests, so they never prompt.
#[cfg(all(windows, not(test)))]
pub fn set_level(level: crate::level::Level) -> Result<u32, String> {
    let Ok(_guard) = BUSY.try_lock() else { return Ok(170); };
    elevate(r"\WindowsPowerShell\v1.0\powershell.exe", &level_arguments(level.name()))
        .or_else(|e| e.raw_os_error().map(|code| code as u32).ok_or_else(|| e.to_string()))
}

#[cfg(windows)]
fn level_arguments(level: &str) -> String {
    script_arguments(include_str!("../installer-level.ps1"), "level", std::ffi::OsStr::new(level))
}

#[cfg(windows)]
fn run(install: bool) -> std::io::Result<u32> {
    let src = std::env::current_exe()?.with_file_name("vdd");
    elevate(r"\WindowsPowerShell\v1.0\powershell.exe", &arguments(install, &src))
}

/// Runs a program from the system folder as administrator, hidden, after the UAC prompt, and waits for its exit code.
/// A declined prompt is the error ERROR_CANCELLED (1223).
#[cfg(windows)]
fn elevate(program: &str, arguments: &str) -> std::io::Result<u32> {
    use std::{io::Error, os::windows::ffi::OsStrExt};
    use windows_sys::{core::w, Win32::{Foundation::{CloseHandle, WAIT_OBJECT_0}, System::{SystemInformation::GetSystemDirectoryW, Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE}}, UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW, SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NOASYNC}}};
    let args: Vec<_> = arguments.encode_utf16().chain(Some(0)).collect();
    let mut dir = vec![0u16; 32768];
    // All strings live through ShellExecuteExW. Only a successful launch owns a process handle.
    unsafe {
        let n = GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) as usize;
        if n == 0 || n >= dir.len() { return Err(Error::last_os_error()); }
        let exe: Vec<_> = dir[..n].iter().copied().chain(std::ffi::OsStr::new(program).encode_wide()).chain(Some(0)).collect();
        if exe.len() + args.len() + 3 >= 32767 { return Ok(206); }
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: w!("runas"), lpFile: exe.as_ptr(), lpParameters: args.as_ptr(), lpDirectory: dir.as_ptr(),
            ..Default::default()
        };
        if ShellExecuteExW(&mut info) == 0 { return Err(Error::last_os_error()); }
        let mut code = 1;
        let result = if WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0 && GetExitCodeProcess(info.hProcess, &mut code) != 0 {
            Ok(code)
        } else { Err(Error::last_os_error()) };
        CloseHandle(info.hProcess);
        result
    }
}

#[cfg(all(test, windows))]
#[test]
fn embedded_setup_encodes_paths_and_reports_uac() {
    let args = arguments(true, std::path::Path::new(r"C:\Users\Name's folder\vdd"));
    assert!(!args.contains("Name"));
    let level = level_arguments("administrative");
    assert!(level.len() < 32500 && !level.contains("administrative"));
    assert!(args.len() < 32500);
    assert_eq!(result(1223, true)["status"], "declined");
    assert_eq!(result(3010, false)["status"], "uninstalled");
    assert_eq!(result(5, true)["status"], "failed");
}

#[cfg(test)]
#[test]
fn names_every_driver_state_for_the_window() {
    use crate::virtual_display::Driver;
    assert_eq!(status_name(Driver::Ready), "installed");
    assert_eq!(status_name(Driver::Missing), "not_installed");
    assert_eq!(status_name(Driver::Failed(43)), "failed");
    assert_eq!(status_name(Driver::Disabled), "disabled");
    assert_eq!(status_name(Driver::NeedsRestart), "needs_restart");
}
