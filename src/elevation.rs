//! Whether this copy runs as administrator, and the few steps that need one.
//!
//! The app itself never runs as administrator. A step that needs it starts Remote Connect again with `--as-admin <verb>
//! <src>`, so the UAC prompt names Remote Connect. That copy opens no window and reads no settings: it runs one embedded
//! script (installer-vdd.ps1, installer-level.ps1) or one pnputil call, and ends with its exit code. The installer runs
//! the same command. Remote Connect sits in a folder this user can write to, so the prompt is only as good as this
//! account, as it was when the app asked for PowerShell: whoever could replace the program could change what it asks.
//! What the scripts install is checked by hash, in folders only administrators can change.

/// Runs one administrator step: `--as-admin <verb> <src>`.
pub const ARG: &str = "--as-admin";

/// What an administrator step runs: a program in the system folder and its arguments. None for anything unknown.
fn step(verb: &str, src: &str) -> Option<(&'static str, String)> {
    const POWERSHELL: &str = r"WindowsPowerShell\v1.0\powershell.exe";
    let level = include_str!("../installer-level.ps1");
    Some(match verb {
        "install" | "uninstall" => (POWERSHELL, script_arguments(include_str!("../installer-vdd.ps1"), verb, src)),
        "level" if crate::level::Level::parse(src).is_some() => (POWERSHELL, script_arguments(level, verb, src)),
        "uac-install" | "uac-remove" | "uac-lock-on" | "uac-lock-off" => (POWERSHELL, script_arguments(level, verb, src)),
        "restart-device" if crate::virtual_display::valid_instance(src) => ("pnputil.exe", format!("/restart-device \"{src}\"")),
        _ => return None,
    })
}

/// An embedded script with `$verb` and `$src` in front, as PowerShell arguments. `src` reaches PowerShell only as base64
/// of its UTF-16, so no character in it can end the string or add code.
fn script_arguments(source: &str, verb: &str, src: &str) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let utf16 = |s: &str| STANDARD.encode(s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    let mut script = format!("$verb='{verb}';$src=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('{}'))\n", utf16(src));
    for line in source.lines().map(str::trim) {
        if !line.is_empty() && !line.starts_with('#') && !line.starts_with("//") {
            script.push_str(line);
            script.push('\n');
        }
    }
    format!("-NoLogo -NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {}", utf16(&script))
}

/// `--as-admin` from the command line: does the step when this copy is an administrator, else asks for one first.
#[cfg(windows)]
pub fn main(verb: &str, src: &str) -> i32 {
    let done = if is_elevated() { perform(verb, src) } else { run(verb, src) };
    done.map_or_else(|e| e.raw_os_error().unwrap_or(1), |code| code as i32)
}

#[cfg(not(windows))]
pub fn main(_: &str, _: &str) -> i32 {
    4
}

#[cfg(windows)]
fn system_folder() -> std::io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut dir = vec![0u16; 32768];
    // SAFETY: the buffer holds as many characters as passed.
    let n = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if n == 0 || n >= dir.len() { return Err(std::io::Error::last_os_error()); }
    Ok(std::ffi::OsString::from_wide(&dir[..n]).into())
}

/// The step itself, hidden, in this already elevated process. Its exit code.
#[cfg(windows)]
fn perform(verb: &str, src: &str) -> std::io::Result<u32> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (program, arguments) = step(verb, src).ok_or(std::io::ErrorKind::InvalidInput)?;
    let system = system_folder()?;
    let status = std::process::Command::new(system.join(program)).raw_arg(arguments).current_dir(&system).creation_flags(CREATE_NO_WINDOW).status()?;
    Ok(status.code().unwrap_or(1) as u32)
}

/// Does a step as administrator after Windows' UAC prompt, and waits for its exit code. A declined prompt is the error
/// ERROR_CANCELLED (1223).
#[cfg(windows)]
pub fn run(verb: &str, src: &str) -> std::io::Result<u32> {
    use std::{io::Error, os::windows::ffi::OsStrExt};
    use windows_sys::{core::w, Win32::{Foundation::{CloseHandle, WAIT_OBJECT_0}, System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE}, UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW, SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NOASYNC}}};
    let arguments = command_line(verb, src).ok_or(std::io::ErrorKind::InvalidInput)?;
    let exe = std::env::current_exe()?;
    // Windows shows an unsigned program by its file name, so it is started under the app's name, not as Remote.exe.
    let named = exe.with_file_name(format!("{}.exe", env!("REMOTE_PRODUCT_NAME")));
    // One left behind by an interrupted step may be an older version.
    if named != exe {
        let _ = std::fs::remove_file(&named);
    }
    let linked = std::fs::hard_link(&exe, &named).is_ok();
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (file, args, dir) = (wide(if linked { &named } else { &exe }.as_os_str()), wide(arguments.as_ref()), wide(system_folder()?.as_os_str()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"), lpFile: file.as_ptr(), lpParameters: args.as_ptr(), lpDirectory: dir.as_ptr(),
        ..Default::default()
    };
    // SAFETY: all strings live through ShellExecuteExW. Only a successful launch owns a process handle, closed once.
    let done = unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            Err(Error::last_os_error())
        } else {
            let mut code = 1;
            let result = if WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0 && GetExitCodeProcess(info.hProcess, &mut code) != 0 {
                Ok(code)
            } else { Err(Error::last_os_error()) };
            CloseHandle(info.hProcess);
            result
        }
    };
    if linked {
        let _ = std::fs::remove_file(&named);
    }
    done
}

/// The arguments that start this program for a step. `src` has no quotes in it: a path, a level, ids and keys.
fn command_line(verb: &str, src: &str) -> Option<String> {
    let plain = !src.contains('"') && !src.ends_with('\\');
    (plain && step(verb, src).is_some()).then(|| format!("{ARG} {verb} \"{src}\""))
}

/// Whether remote input reaches administrator windows, as the health report says (`adminInput`) and the permissions
/// follow (main.rs Host::policy). Only the helper provides it (uac.rs): installed in a folder that administrators alone
/// can write to, enrolled by the owner's code, and answering the dashboard now.
pub fn admin_input() -> bool {
    crate::uac::ready() && crate::uac::installed()
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_steps_run_and_what_they_get_stays_data() {
        let (program, install) = step("install", r"C:\Users\Name's folder\vdd").unwrap();
        assert!(program.ends_with("powershell.exe") && !install.contains("Name"));
        let (_, level) = step("level", "administrative").unwrap();
        assert!(!level.contains("administrative"));
        assert!(step("uac-lock-on", "").is_some() && step("uac-lock", "").is_none());
        // CreateProcess takes 32767 characters.
        assert!(install.len() < 32500 && level.len() + 1200 < 32500);
        assert_eq!(step("restart-device", r"ROOT\DISPLAY\0000").unwrap().1, "/restart-device \"ROOT\\DISPLAY\\0000\"");
        for (verb, src) in [("level", "owner"), ("restart-device", "\" & calc"), ("run", "calc"), ("", "")] {
            assert!(step(verb, src).is_none() && command_line(verb, src).is_none(), "{verb}");
        }
        assert_eq!(command_line("level", "view").unwrap(), "--as-admin level \"view\"");
        assert!(command_line("install", "C:\\a\" --as-admin").is_none() && command_line("install", "C:\\").is_none());
    }
}
