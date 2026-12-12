#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Remote host app. The window is drawn by the Kumo frontend in `ui/`; this side owns state.
//!
//! No services are managed yet, so Start reports an error, and so does pairing.
//! The device's name and icon are saved here and sent to the dashboard once pairing exists.

use std::{fs, path::PathBuf, sync::Mutex};

use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

/// The icon set the dashboard offers, in the same order.
const DEVICE_TYPES: [&str; 10] = [
    "desktop", "laptop", "server", "mini-pc", "monitor", "tv", "console", "tablet", "phone", "vm",
];
/// Long enough for a descriptive name, short enough for the header and the dashboard list (which accepts up to 60).
const NAME_LIMIT: usize = 32;

/// How this computer appears in the dashboard. Saved as `device.json` in the app's config folder.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    /// False until the dashboard has the latest name and icon. Pairing will send them.
    synced: bool,
}

struct Host {
    running: Mutex<bool>,
    device: Mutex<Device>,
    file: Option<PathBuf>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    device: Device,
    /// The name Windows uses, which Restore in the edit dialog puts back.
    system_name: String,
    running: bool,
}

impl Host {
    fn load(file: Option<PathBuf>) -> Self {
        let saved = file
            .as_ref()
            .and_then(|f| fs::read_to_string(f).ok())
            .and_then(|s| serde_json::from_str::<Device>(&s).ok())
            .filter(|d| valid_name(&d.name) && DEVICE_TYPES.contains(&d.kind.as_str()));
        let device = saved.unwrap_or_else(|| Device {
            name: computer_name(),
            kind: if has_battery() { "laptop" } else { "desktop" }.into(),
            synced: false,
        });
        Host { running: Mutex::new(false), device: Mutex::new(device), file }
    }

    fn status(&self) -> Status {
        Status {
            device: self.device.lock().unwrap().clone(),
            system_name: computer_name(),
            running: *self.running.lock().unwrap(),
        }
    }
}

fn valid_name(name: &str) -> bool {
    let n = name.trim().chars().count();
    n > 0 && n <= NAME_LIMIT
}

/// The computer's name as the user typed it in Windows, not the upper-case NetBIOS form.
#[cfg(windows)]
fn computer_name() -> String {
    use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    // SAFETY: buf holds len u16s; on success len is set to the characters written.
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &mut len) };
    if ok != 0 && len > 0 {
        // Windows allows up to 63; clamp so Restore always passes the limit.
        return String::from_utf16_lossy(&buf[..len as usize]).chars().take(NAME_LIMIT).collect();
    }
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This computer".into())
}

#[cfg(not(windows))]
fn computer_name() -> String {
    std::env::var("HOSTNAME").unwrap_or_else(|_| "This computer".into())
}

/// A system battery means a laptop or tablet; the icon starts as Laptop then.
#[cfg(windows)]
fn has_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: SYSTEM_POWER_STATUS is plain data that the call fills in.
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetSystemPowerStatus(&mut status) } != 0;
    // 128 = no system battery, 255 = unknown.
    ok && status.BatteryFlag != 128 && status.BatteryFlag != 255
}

#[cfg(not(windows))]
fn has_battery() -> bool {
    false
}

#[tauri::command]
fn status(host: State<Host>) -> Status {
    host.status()
}

#[tauri::command]
fn start() -> Result<Status, String> {
    // Nothing to run until services are added.
    Err("There are no services to start yet.".into())
}

#[tauri::command]
fn stop(host: State<Host>) -> Status {
    *host.running.lock().unwrap() = false;
    host.status()
}

#[tauri::command]
fn pair() -> Result<String, String> {
    Err("Pairing with the dashboard isn't available yet.".into())
}

#[tauri::command]
fn edit_device(host: State<Host>, name: String, kind: String) -> Result<Status, String> {
    let name = name.trim().to_string();
    if !valid_name(&name) {
        return Err(format!("Enter a name of 1 to {NAME_LIMIT} characters."));
    }
    if !DEVICE_TYPES.contains(&kind.as_str()) {
        return Err("Choose one of the listed icons.".into());
    }
    let device = Device { name, kind, synced: false };
    if let Some(file) = &host.file {
        let json = serde_json::to_string_pretty(&device).map_err(|e| e.to_string())?;
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("Couldn't save the device: {e}"))?;
        }
        fs::write(file, json).map_err(|e| format!("Couldn't save the device: {e}"))?;
    }
    *host.device.lock().unwrap() = device;
    Ok(host.status())
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let file = app.path().app_config_dir().ok().map(|d| d.join("device.json"));
            app.manage(Host::load(file));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![status, start, stop, pair, edit_device])
        .run(tauri::generate_context!())
        .expect("Remote could not start");
}
