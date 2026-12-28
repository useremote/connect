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
    crate::elevation::run("restart-device", instance)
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

/// Installs the helper for Windows permission prompts (uac.rs) with `source`, or removes it with None, through the same
/// script as the level. Its exit code: 0 done, 4 not this release's helper, 5 the helper failed, 1223 declined. Never
/// compiled into tests.
#[cfg(all(windows, not(test)))]
pub fn set_uac_helper(source: Option<&str>) -> Result<u32, String> {
    let Ok(_guard) = BUSY.try_lock() else { return Ok(170); };
    crate::elevation::run(if source.is_some() { "uac-install" } else { "uac-remove" }, source.unwrap_or_default())
        .or_else(|e| e.raw_os_error().map(|code| code as u32).ok_or_else(|| e.to_string()))
}

/// Allows the lock screen to be used through the installed helper, which must be the one with this SHA-256, or with None
/// forbids it. Its exit code: 0 done, 6 an older helper is installed, 7 nobody at this computer said yes, 1223 declined.
/// Never compiled into tests.
#[cfg(all(windows, not(test)))]
pub fn set_lock_screen(sha256: Option<&str>) -> Result<u32, String> {
    let Ok(_guard) = BUSY.try_lock() else { return Ok(170); };
    crate::elevation::run(if sha256.is_some() { "uac-lock-on" } else { "uac-lock-off" }, sha256.unwrap_or_default())
        .or_else(|e| e.raw_os_error().map(|code| code as u32).ok_or_else(|| e.to_string()))
}

/// Writes the machine-wide capability level (level.rs) with installer-level.ps1, run the same way after one UAC prompt.
/// Its exit code: 0 done, 3 unsafe folder, 1223 declined. Never compiled into tests, so they never prompt.
#[cfg(all(windows, not(test)))]
pub fn set_level(level: crate::level::Level) -> Result<u32, String> {
    let Ok(_guard) = BUSY.try_lock() else { return Ok(170); };
    crate::elevation::run("level", level.name())
        .or_else(|e| e.raw_os_error().map(|code| code as u32).ok_or_else(|| e.to_string()))
}

#[cfg(windows)]
fn run(install: bool) -> std::io::Result<u32> {
    let src = std::env::current_exe()?.with_file_name("vdd");
    let src = src.to_str().ok_or(std::io::ErrorKind::InvalidFilename)?;
    crate::elevation::run(if install { "install" } else { "uninstall" }, src)
}

#[cfg(test)]
#[test]
fn setup_reports_what_windows_answered() {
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
