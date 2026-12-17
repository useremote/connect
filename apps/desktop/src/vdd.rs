use serde_json::{json, Value};

#[tauri::command]
pub fn vdd_status() -> &'static str {
    if !cfg!(all(windows, target_arch = "x86_64")) { "not_supported" }
    else if crate::virtual_display::driver_installed() { "installed" }
    else { "not_installed" }
}

#[tauri::command]
pub async fn vdd_install(host: tauri::State<'_, crate::Host>) -> Result<Value, String> {
    change(&host, true).await
}

#[tauri::command]
pub async fn vdd_uninstall(host: tauri::State<'_, crate::Host>) -> Result<Value, String> {
    change(&host, false).await
}

async fn change(host: &crate::Host, install: bool) -> Result<Value, String> {
    host.require_stopped()?;
    if vdd_status() == "not_supported" { return Ok(json!({"status":"not_supported"})); }
    tauri::async_runtime::spawn_blocking(move || {
        static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());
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
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::os::windows::ffi::OsStrExt;
    let verb = if install { "install" } else { "uninstall" };
    let path = STANDARD.encode(src.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    let mut script = format!("$verb='{verb}';$src=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('{path}'))\n");
    for line in include_str!("../installer-vdd.ps1").lines().map(str::trim) {
        if !line.is_empty() && !line.starts_with('#') && !line.starts_with("//") {
            script.push_str(line);
            script.push('\n');
        }
    }
    let encoded = STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    format!("-NoLogo -NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {encoded}")
}

#[cfg(windows)]
fn run(install: bool) -> std::io::Result<u32> {
    use std::{io::Error, os::windows::ffi::OsStrExt};
    use windows_sys::{core::w, Win32::{Foundation::{CloseHandle, WAIT_OBJECT_0}, System::{SystemInformation::GetSystemDirectoryW, Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE}}, UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW, SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NOASYNC}}};
    let src = std::env::current_exe()?.with_file_name("vdd");
    let args: Vec<_> = arguments(install, &src).encode_utf16().chain(Some(0)).collect();
    let mut dir = vec![0u16; 32768];
    // All strings live through ShellExecuteExW. Only a successful launch owns a process handle.
    unsafe {
        let n = GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) as usize;
        if n == 0 || n >= dir.len() { return Err(Error::last_os_error()); }
        let exe: Vec<_> = dir[..n].iter().copied().chain(std::ffi::OsStr::new(r"\WindowsPowerShell\v1.0\powershell.exe").encode_wide()).chain(Some(0)).collect();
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
    assert!(args.len() < 32500);
    assert_eq!(result(1223, true)["status"], "declined");
    assert_eq!(result(3010, false)["status"], "uninstalled");
    assert_eq!(result(5, true)["status"], "failed");
}
