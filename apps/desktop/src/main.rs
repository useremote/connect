#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Remote host app. The window is drawn by the Kumo frontend in `ui/`; this side owns state.
//!
mod bridge;
mod channel;
mod checks;
mod credstore;
mod dashboard;
mod datadir;
mod deeplink;
mod level;
mod lock_events;
mod platform;
mod policy;
mod power;
mod revocations;
mod settings;
mod consent;
mod pairing_code;
mod terminal;
mod files;
mod tls;
mod tray;
mod transfer;
mod updates;
mod virtual_display;
mod vdd;
mod wake;
use bridge::{Bridge, Policy};
use settings::Settings;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

fn shortcut(value: Option<&str>) -> Result<Option<Shortcut>, String> {
    let Some(value) = value.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
    let key = value.parse::<Shortcut>().map_err(|_| "Invalid keyboard shortcut.")?;
    if key.mods.is_empty() { return Err("Include a modifier such as Ctrl or Alt.".into()); }
    Ok(Some(key))
}

fn configure_webview(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    #[cfg(windows)]
    window.with_webview(|view| unsafe {
        use windows::core::Interface;
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
        if let Ok(settings) = view.controller().CoreWebView2().and_then(|web| web.Settings()) {
            let _ = settings.SetAreDefaultContextMenusEnabled(false);
            let _ = settings.SetIsZoomControlEnabled(false);
            let _ = settings.SetAreDevToolsEnabled(cfg!(debug_assertions));
            if let Ok(keys) = settings.cast::<ICoreWebView2Settings3>() {
                let _ = keys.SetAreBrowserAcceleratorKeysEnabled(false);
            }
        }
    })?;
    Ok(())
}

#[tauri::command]
async fn open_settings(app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    tray::on_window_thread(&app, move || tray::show_settings(&handle))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_settings_tab_active(active: bool) {
    tray::set_settings_tab_active(active);
}

#[tauri::command]
fn take_settings_request() -> bool {
    tray::take_settings_request()
}

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

/// Windows startup passes this when Remote should start in the notification area without its window.
pub const MINIMIZED_ARG: &str = "--minimized";
/// Releases one update check verifies at most.
const MAX_VERIFIED_RELEASES: usize = 5;
/// Set once the app runs, for the tray menu and the second-launch signal.
pub static APP: OnceLock<AppHandle> = OnceLock::new();
/// Set by an update, so closing the window then exits instead of hiding it.
static QUITTING: AtomicBool = AtomicBool::new(false);

/// The icon set the dashboard offers, in the same order.
const DEVICE_TYPES: [&str; 10] = [
    "desktop", "laptop", "server", "mini-pc", "monitor", "tv", "console", "tablet", "phone", "vm",
];
/// Long enough for a descriptive name, short enough for the header and the dashboard list (which accepts up to 60).
const NAME_LIMIT: usize = 60;

/// How this computer appears in the dashboard. Saved as `device.json` in the app's config folder.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    /// False until the dashboard has the latest name and icon. Pairing will send them.
    synced: bool,
    #[serde(default)]
    changed_at: u64,
}

/// The dashboard this computer pairs with. Saved as `connection.json` beside `device.json`.
/// The device credential is not here: Windows Credential Manager keeps it (credstore.rs).
/// `pin` is the dashboard's certificate pin when it uses its own certificate (tls.rs): only that key is accepted for
/// `origin`, with no fallback to Windows' verifier. It is public, so a file is enough.
#[derive(Clone, Serialize, Deserialize)]
struct Connection {
    origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pin: Option<String>,
    /// Paired from a code with "Remove automatically after": every connection asks first (consent.rs) until this
    /// computer is paired again, whatever the dashboard later changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    temporary: bool,
}

/// A pairing link that arrived (at launch or from a second launch, tray.rs) and waits for the window to show it.
static PENDING_LINK: Mutex<Option<String>> = Mutex::new(None);
/// The installer's higher level, waiting for this user (level::installer_choice).
static LEVEL_OFFER: Mutex<Option<level::Level>> = Mutex::new(None);

/// Keeps a `remote-host://` link for the window, which asks before anything happens. A newer link replaces it.
pub fn receive_link(link: String) {
    if deeplink::is_link(&link) {
        *PENDING_LINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(link);
    }
}

struct Host {
    bridge: Mutex<Option<Arc<Bridge>>>,
    revocations: Arc<revocations::Queue>,
    lock_events: Arc<lock_events::Queue>,
    lock_transition: Mutex<()>,
    connection: Mutex<Option<Connection>>,
    device: Mutex<Device>,
    file: Option<PathBuf>,
    /// What the last finished update check offered, and for which channel. Only these install.
    verified: Mutex<Offers>,
    settings: Mutex<Settings>,
    /// Why the saved settings couldn't be read. Cleared by the next save.
    settings_problem: Mutex<Option<String>>,
    /// Disconnect in the window or the tray: the link stays down until Reconnect. Not kept after a restart.
    paused: AtomicBool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    device: Device,
    /// The name Windows uses, which Restore in the edit dialog puts back.
    system_name: String,
    #[serde(flatten)]
    stats: platform::Stats,
    /// Seconds since this app started. `uptime` (in stats) is the computer's; the engine's is in link.
    app_uptime: u64,
    startup: bool,
    engine_version: Option<String>,
    #[serde(flatten)]
    link: bridge::LinkState,
    /// The dashboard origin, or None until one is set or found.
    dashboard: Option<String>,
    /// True when REMOTE_ORIGIN sets the dashboard, so the app cannot change it.
    dashboard_fixed: bool,
    /// The emergency lock. Kept after a restart until unlocked in the window.
    locked: bool,
    /// The link is down on purpose: Disconnect or the lock.
    held: bool,
    /// Starts with Windows in the notification area, without the window.
    startup_minimized: bool,
    setup_complete: bool,
    settings: Settings,
    settings_problem: Option<String>,
    power_settings: power::LocalSettings,
    /// The owner's terminal: this computer's switch for it and the one open now.
    terminal: terminal::LocalSettings,
    /// This computer's network adapters and Windows' wake settings, as last read (wake.rs).
    wake: wake::LocalStatus,
    /// What this build was made as: stable, dev or development (channel.rs).
    build_channel: &'static str,
    /// What people may do here at most (level.rs), and what an administrator saved, which may wait for a restart.
    level: level::Level,
    level_saved: level::Level,
    /// Lowered for this user but not locked for the computer (level::unlocked): the window says so until it is.
    level_unlocked: bool,
    /// A higher level the installer chose, until this user applies or declines it (level::installer_choice).
    level_offer: Option<level::Level>,
    /// A pairing link waits for take_pair_link.
    pending_link: bool,
    /// This computer asks before each connection: the setting, or always for a temporary pairing (consent.rs).
    ask_first: bool,
    /// Paired with "Remove automatically after", so asking first can't be turned off until paired again.
    temporary: bool,
    /// What the level turned off that this user had on, until they dismiss it (level.rs). Empty otherwise.
    level_notice: Vec<&'static str>,
}

/// The dashboard address when the app cannot change it: REMOTE_ORIGIN for one run (dashboard.rs). It replaces the
/// saved one.
fn fixed_origin() -> Option<String> {
    dashboard::runtime(std::env::var("REMOTE_ORIGIN").ok().as_deref())
}


pub(crate) fn engine_version() -> Option<String> {
    let marker = bridge::engine_path().ok()?.with_file_name("ENGINE_COMMIT.txt");
    let raw = fs::read_to_string(marker).ok()?;
    let commit = raw.trim();
    (commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit())).then(|| commit.to_owned())
}

/// Remote input can reach the window while the host is running.
fn check_local_edit(state: Option<bridge::LinkState>) -> Result<(), String> {
    if state.is_some_and(|s| s.running || s.streaming) {
        return Err("Click Stop to change settings.".into());
    }
    Ok(())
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
            synced: false, changed_at: 0,
        });
        // Earlier versions kept a shared host key in connection.json and a device secret in
        // host.key. Neither is used now: drop them, keeping only the address.
        if let Some(dir) = file.as_ref().and_then(|f| f.parent()) {
            let _ = fs::remove_file(dir.join("host.key"));
        }
        // A fixed origin (REMOTE_ORIGIN) keeps the saved pairing's temporary flag: a temporary pairing always asks first.
        let saved_temporary = || file.as_ref().and_then(|f| fs::read_to_string(f.with_file_name("connection.json")).ok())
            .and_then(|raw| serde_json::from_str::<Connection>(&raw).ok()).is_some_and(|c| c.temporary);
        let connection = fixed_origin().map(|origin| Connection { origin, pin: None, temporary: saved_temporary() }).or_else(|| {
            let path = file.as_ref()?.with_file_name("connection.json");
            let raw = fs::read_to_string(&path).ok()?;
            let mut saved = serde_json::from_str::<Connection>(&raw).ok()?;
            let origin = dashboard::normalize(&saved.origin).ok()?;
            if raw.contains("\"key\"") || origin != saved.origin {
                saved.origin = origin;
                let _ = fs::write(&path, serde_json::to_string_pretty(&saved).unwrap_or_default());
            }
            Some(saved)
        });
        // A pin that isn't well formed, or for an origin that may not be pinned, is never used. The connection then
        // needs a certificate Windows trusts, and fails closed until paired again.
        // The pin goes with the pairing: without a credential (removed in the dashboard, or unpaired) it is ignored, so
        // a reinstalled dashboard can be paired again with a typed code.
        if let Some(Connection { origin, pin: Some(pin), .. }) = &connection {
            if credstore::load(origin).is_some() {
                let _ = tls::set_pin(origin, Some(pin));
            }
        }
        // Read the lock before any streaming bridge exists, even on a fresh start.
        let dir = file.as_ref().and_then(|f| f.parent()).map(Path::to_path_buf);
        let locked = settings::load_lock(settings::lock_path(dir.as_deref()).as_deref());
        power::set_dir(dir.as_deref());
        virtual_display::set_dir(dir.as_deref());
        terminal::set_dir(dir.as_deref());
        transfer::init(dir.as_deref());
        let (saved, problem) = Settings::load(Settings::path(dir.as_deref()).as_deref());
        wake::set_opt_in(saved.wake_others);
        let host = Host {
            bridge: Mutex::new(None),
            revocations: revocations::Queue::load(dir.as_deref()),
            lock_events: lock_events::Queue::load(dir.as_deref()),
            lock_transition: Mutex::new(()),
            connection: Mutex::new(connection),
            device: Mutex::new(device),
            file,
            verified: Mutex::new(Offers::default()),
            settings: Mutex::new(saved),
            settings_problem: Mutex::new(problem),
            paused: AtomicBool::new(false),
        };
        // Revalidate saved credentials even when local capture is disabled.
        let origin = host.connection.lock().unwrap().as_ref().map(|c| c.origin.clone());
        let bridge = origin.and_then(|o| host.new_bridge(&o).ok()).map(Arc::new);
        if locked { if let Some(b) = &bridge { b.hold(true); } }
        *host.bridge.lock().unwrap() = bridge;
        host
    }

    fn dir(&self) -> Option<&Path> {
        self.file.as_ref().and_then(|f| f.parent())
    }

    fn require_stopped(&self) -> Result<(), String> {
        check_local_edit(self.current().map(|bridge| bridge.state()))
    }

    /// This computer's allow list, narrowed to the machine-wide level (level.rs), and whether it asks first.
    fn policy(&self) -> Policy {
        let temporary = self.temporary();
        let s = self.settings.lock().unwrap();
        Policy { allow: level::current().clamp(s.allow), share_health: s.share_health, ask_first: s.ask_before_connect || temporary }
    }

    /// A temporary pairing (Connection::temporary), which always asks before each connection.
    fn temporary(&self) -> bool {
        self.connection.lock().unwrap().as_ref().is_some_and(|c| c.temporary)
    }

    /// A bridge that keeps this computer's lock, disconnect and settings. Start automatically applies to it.
    fn new_bridge(&self, origin: &str) -> Result<Bridge, String> {
        let held = settings::locked() || self.paused.load(Ordering::SeqCst);
        Bridge::start(origin, self.policy(), held, self.settings.lock().unwrap().auto_engine, self.revocations.clone())
    }

    fn link(&self) -> bridge::LinkState {
        self.bridge.lock().unwrap().as_ref().map(|b| b.state()).unwrap_or_default()
    }

    fn current(&self) -> Option<Arc<Bridge>> {
        self.bridge.lock().unwrap().clone()
    }

    /// Ends any stream and drops the dashboard link now. It stays down until Reconnect.
    fn disconnect(&self) {
        self.paused.store(true, Ordering::SeqCst);
        if let Some(b) = self.current() {
            let _ = b.enable(false);
            b.hold(true);
        }
    }

    fn reconnect(&self) -> Result<(), String> {
        if settings::locked() {
            return Err("The emergency lock is on. Unlock it first.".into());
        }
        self.paused.store(false, Ordering::SeqCst);
        if let Some(b) = self.current() {
            b.hold(false);
        }
        Ok(())
    }

    /// Stops everything at once, then records the lock. It stays on even if recording fails.
    fn lock(&self) -> Result<(), String> {
        let _transition = self.lock_transition.lock().unwrap();
        let changed = !settings::locked();
        let saved = settings::engage(settings::lock_path(self.dir()).as_deref());
        if let Some(b) = self.current() {
            let _ = b.enable(false);
            b.hold(true);
        }
        let reported = if changed { self.report_lock(true) } else { Ok(()) };
        saved.and(reported)
    }

    /// Removes the record first; only then does the link come back, unless Disconnect still holds it.
    fn unlock(&self) -> Result<(), String> {
        let _transition = self.lock_transition.lock().unwrap();
        let changed = settings::locked();
        settings::release(settings::lock_path(self.dir()).as_deref())?;
        let reported = if changed { self.report_lock(false) } else { Ok(()) };
        self.revocations.resume();
        if !self.paused.load(Ordering::SeqCst) {
            if let Some(b) = self.current() {
                b.hold(false);
            }
        }
        reported
    }

    fn report_lock(&self, locked: bool) -> Result<(), String> {
        let Some(bridge) = self.current() else { return Ok(()) };
        let origin = bridge.origin();
        let Some(credential) = self.revocations.active(origin) else { return Ok(()) };
        self.lock_events.enqueue(origin, credential.device_id, locked)
    }

    fn status(&self) -> Status {
        let host = self.bridge.lock().unwrap();
        let dashboard = self.connection.lock().unwrap().as_ref().map(|c| c.origin.clone());
        let ask_first = self.policy().ask_first;
        let link = host.as_ref().map(|b| b.state()).unwrap_or_default();
        let held = host.as_ref().is_some_and(|b| b.held()) || self.paused.load(Ordering::SeqCst) || settings::locked();
        drop(host);
        let startup = platform::startup_mode();
        Status {
            device: self.device.lock().unwrap().clone(),
            system_name: computer_name(),
            stats: platform::stats(),
            app_uptime: platform::app_uptime(),
            startup: startup.is_some(),
            engine_version: engine_version(),
            link,
            ask_first,
            temporary: self.temporary(),
            dashboard,
            dashboard_fixed: fixed_origin().is_some(),
            locked: settings::locked(),
            held,
            startup_minimized: startup == Some(true),
            setup_complete: settings::setup_complete(self.dir()),
            settings: self.settings.lock().unwrap().clone(),
            settings_problem: self.settings_problem.lock().unwrap().clone(),
            power_settings: power::local_settings(self.dir()),
            terminal: terminal::local_settings(self.dir()),
            wake: wake::local_status(),
            build_channel: channel::build_id(),
            level: level::current(),
            level_saved: level::saved(),
            level_unlocked: level::unlocked(),
            level_offer: *LEVEL_OFFER.lock().unwrap_or_else(|e| e.into_inner()),
            pending_link: PENDING_LINK.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
            level_notice: self.dir().filter(|d| level::notice_pending(d)).map_or_else(Vec::new, |d| {
                level::lost(level::current(), terminal::switched_on(d), self.settings.lock().unwrap().allow.elevated)
            }),
        }
    }

    fn save_connection(&self, connection: Connection) -> Result<(), String> {
        let file = self.file.as_ref().ok_or("Cannot locate host settings.")?.with_file_name("connection.json");
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("Couldn't save the dashboard: {e}"))?;
        }
        fs::write(&file, serde_json::to_string_pretty(&connection).map_err(|e| e.to_string())?)
            .map_err(|e| format!("Couldn't save the dashboard: {e}"))?;
        *self.connection.lock().unwrap() = Some(connection);
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    let n = name.trim().encode_utf16().count();
    n > 0 && n <= NAME_LIMIT && !name.chars().any(char::is_control)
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
fn finish_setup(host: State<Host>) -> Result<Status, String> {
    settings::finish_setup(host.dir())?;
    Ok(host.status())
}

#[tauri::command]
async fn start(host: State<'_, Host>) -> Result<Status, String> {
    if settings::locked() {
        return Err("The emergency lock is on. Unlock it first.".into());
    }
    if host.paused.load(Ordering::SeqCst) {
        return Err("Reconnect to the dashboard first.".into());
    }
    host.bridge.lock().unwrap().as_ref().ok_or("Pair this computer first.")?.enable(true)?;
    Ok(host.status())
}

#[tauri::command]
fn stop(host: State<Host>) -> Result<Status, String> {
    if let Some(bridge) = host.bridge.lock().unwrap().as_ref() {
        bridge.enable(false)?;
    }
    Ok(host.status())
}

#[tauri::command]
fn unpair(host: State<Host>) -> Result<Status, String> {
    let origin = {
        let mut slot = host.bridge.lock().unwrap();
        let bridge = slot.as_ref().ok_or("This computer isn't paired.")?;
        let origin = bridge.origin().to_owned();
        bridge.unpair()?;
        // The certificate pin goes with the pairing, as in Forget this pairing.
        tls::set_pin(&origin, None)?;
        *slot = Some(Arc::new(host.new_bridge(&origin)?));
        origin
    };
    host.save_connection(Connection { origin, pin: None, temporary: false })?;
    Ok(host.status())
}

/// `minimized` defaults to the current choice, so turning startup on or off keeps it.
#[tauri::command]
fn set_startup(host: State<Host>, enabled: bool, minimized: Option<bool>) -> Result<Status, String> {
    let now = platform::startup_mode();
    let minimized = minimized.unwrap_or(now == Some(true));
    host.require_stopped()?;
    platform::set_startup(enabled, minimized)?;
    Ok(host.status())
}

/// Disconnects one person from the session, whatever their role on the dashboard. Their connection, and the consent
/// it had, end; the others stay.
#[tauri::command]
fn end_participant(host: State<Host>, id: String) -> Result<Status, String> {
    host.current().ok_or("Not connected to the dashboard.")?.end_participant(&id)?;
    Ok(host.status())
}

/// Disconnect now: ends any stream and drops the dashboard link until Reconnect.
#[tauri::command]
fn disconnect(host: State<Host>) -> Status {
    host.disconnect();
    host.status()
}

#[tauri::command]
fn reconnect(host: State<Host>) -> Result<Status, String> {
    host.reconnect()?;
    Ok(host.status())
}

/// The emergency lock. On at once; an error means it couldn't be kept for after a restart.
#[tauri::command]
fn lock(host: State<Host>) -> Result<Status, String> {
    host.lock()?;
    Ok(host.status())
}

#[tauri::command]
fn unlock(host: State<Host>) -> Result<Status, String> {
    host.unlock()?;
    Ok(host.status())
}

/// Saves all of this computer's choices at once. New limits apply to the next stream and health report.
#[tauri::command]
fn save_settings(app: AppHandle, host: State<Host>, settings: Settings) -> Result<Status, String> {
    host.require_stopped()?;
    let old = shortcut(host.settings.lock().unwrap().lock_shortcut.as_deref()).unwrap_or(None);
    let next = shortcut(settings.lock_shortcut.as_deref())?;
    let keys = app.global_shortcut();
    if let Some(key) = next.filter(|k| !keys.is_registered(*k)) {
        keys.register(key).map_err(|e| format!("Shortcut unavailable: {e}"))?;
    }
    if let Err(error) = settings.save(Settings::path(host.dir()).as_deref()) {
        if let Some(key) = next.filter(|_| next != old) { let _ = keys.unregister(key); }
        return Err(error);
    }
    if let Some(key) = old.filter(|_| next != old) { let _ = keys.unregister(key); }
    // A new channel voids what the last check offered: an offer belongs to the channel it was made for (review A-2).
    if std::mem::replace(&mut *host.settings.lock().unwrap(), settings.clone()).update_channel != settings.update_channel {
        host.verified.lock().unwrap().withdraw();
    }
    wake::set_opt_in(settings.wake_others);
    *host.settings_problem.lock().unwrap() = None;
    if let Some(b) = host.current() {
        b.set_policy(host.policy());
    }
    Ok(host.status())
}

/// Grants one action from the local window while the host is stopped.
#[tauri::command]
fn set_power_permission(host: State<Host>, action: String, enabled: bool) -> Result<Status, String> {
    let action = power::Action::parse(&action).ok_or("Unknown power action.")?;
    host.require_stopped()?;
    power::save_permission(host.dir(), action, enabled)?;
    Ok(host.status())
}

/// The virtual display's state and this computer's choices for it.
#[tauri::command]
fn virtual_display_status() -> virtual_display::Status {
    virtual_display::status()
}

#[tauri::command]
async fn edit_displays(host: State<'_, Host>, change: String) -> Result<virtual_display::Status, String> {
    host.require_stopped()?;
    tauri::async_runtime::spawn_blocking(move || virtual_display::edit_local(&change))
        .await.map_err(|e| e.to_string())??;
    Ok(virtual_display::status())
}

/// Turns the virtual display on at a mode from the list, or off. Never installs.
#[tauri::command]
async fn set_virtual_display(host: State<'_, Host>, on: bool, mode: Option<String>) -> Result<virtual_display::Status, String> {
    host.require_stopped()?;
    tauri::async_runtime::spawn_blocking(move || virtual_display::set_local(on, mode.as_deref()))
        .await
        .map_err(|e| e.to_string())??;
    Ok(virtual_display::status())
}

/// Sets whether the dashboard owner can manage virtual displays during a session.
#[tauri::command]
fn set_virtual_display_dashboard(host: State<Host>, enabled: bool) -> Result<virtual_display::Status, String> {
    host.require_stopped()?;
    let mut choices = virtual_display::choices(host.dir());
    choices.dashboard = enabled;
    virtual_display::save(host.dir(), choices)?;
    Ok(virtual_display::status())
}

/// Sets whether the dashboard owner can open a terminal on this computer.
#[tauri::command]
fn set_terminal_permission(host: State<Host>, enabled: bool) -> Result<Status, String> {
    host.require_stopped()?;
    if !enabled {
        terminal::end_local(terminal::Reason::Disabled);
    }
    terminal::save_permission(host.dir(), enabled)?;
    Ok(host.status())
}

/// Ends the open terminal now.
#[tauri::command]
fn end_terminal(host: State<Host>) -> Status {
    terminal::end_local(terminal::Reason::Local);
    host.status()
}

pub fn tray_end_terminal() {
    terminal::end_local(terminal::Reason::Local);
}

/// What clipboard and file transfer may do now, and the local switches. Never contains clipboard text.
#[tauri::command]
fn transfer_status() -> transfer::Status {
    transfer::status()
}

/// The person at this computer turns clipboard and file transfer on or off. The dashboard cannot reach this.
#[tauri::command]
fn set_transfer_policy(host: State<Host>, policy: transfer::Policy) -> Result<transfer::Status, String> {
    host.require_stopped()?;
    transfer::set_policy(policy)
}

/// Stops the running transfer.
#[tauri::command]
fn cancel_transfer() -> Result<transfer::Status, String> {
    transfer::cancel()?;
    Ok(transfer::status())
}

/// Opens the Windows file dialog so the person here can pick one file to offer to the viewer.
#[tauri::command]
async fn send_file(window: tauri::WebviewWindow) -> Result<transfer::Status, String> {
    #[cfg(windows)]
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or_default();
    #[cfg(not(windows))]
    let owner = { let _ = &window; 0 };
    transfer::pick_and_send(owner).await?;
    Ok(transfer::status())
}

pub fn tray_disconnect(app: &AppHandle) {
    let Some(host) = app.try_state::<Host>() else { return };
    if host.paused.load(Ordering::SeqCst) {
        let _ = host.reconnect();
    } else {
        host.disconnect();
    }
}

/// Locks from the tray. Unlocking needs the window, where it asks first.
pub fn tray_lock(app: &AppHandle) {
    if settings::locked() {
        tray::show_main(app);
    } else if let Some(host) = app.try_state::<Host>() {
        if host.lock().is_err() {
            tray::show_main(app);
        }
    }
}

// Deliberately allowlist scalar fields. Never include dashboard, device or viewer
// identities, codes, raw error messages, environment variables or credentials.
fn diagnostics(s: &Status) -> serde_json::Value {
    let set = &s.settings;
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"), "engineVersion": s.engine_version,
        "os": std::env::consts::OS, "architecture": std::env::consts::ARCH,
        "startup": s.startup, "startupMinimized": s.startup_minimized, "running": s.link.running, "paired": s.link.paired,
        "connected": s.link.connected, "streaming": s.link.streaming, "health": s.stats,
        "appUptime": s.app_uptime, "engineUptime": s.link.engine_uptime,
        "locked": s.locked, "held": s.held, "settingsReadable": s.settings_problem.is_none(),
        "settings": { "autoEngine": set.auto_engine, "keepInTray": set.keep_in_tray, "notifyViewers": set.notify_viewers,
            "shareHealth": set.share_health, "allow": set.allow, "updateChannel": set.update_channel },
        "buildChannel": s.build_channel, "dataSchema": datadir::DATA_SCHEMA,
        "streamAccess": s.link.access, "streamPermissions": s.link.permissions,
        "level": s.level, "levelSaved": s.level_saved,
        "checks": checks::summary(&LAST_CHECKS.lock().unwrap_or_else(|e| e.into_inner())),
        "events": s.link.events,
    })
}

/// The last Run tests, for the export, which keeps only ids and statuses.
static LAST_CHECKS: Mutex<Vec<checks::Check>> = Mutex::new(Vec::new());

#[tauri::command]
fn export_diagnostics(host: State<Host>) -> Result<String, String> {
    use std::io::Write;
    let dir = host.file.as_ref().and_then(|p| p.parent()).ok_or("Cannot locate host settings.")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let path = dir.join(format!("Remote-diagnostics-{stamp}.json"));
    let data = serde_json::to_vec_pretty(&diagnostics(&host.status())).map_err(|e| e.to_string())?;
    fs::File::create_new(&path).and_then(|mut f| f.write_all(&data)).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

#[tauri::command]
fn edit_device(host: State<Host>, name: String, kind: String) -> Result<Status, String> {
    host.require_stopped()?;
    let name = name.trim().to_string();
    if !valid_name(&name) {
        return Err(format!("Enter a name of 1 to {NAME_LIMIT} characters."));
    }
    if !DEVICE_TYPES.contains(&kind.as_str()) {
        return Err("Choose one of the listed icons.".into());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    {
        let mut current = host.device.lock().unwrap();
        let device = Device { name, kind, synced: false, changed_at: now.max(current.changed_at + 1) };
        persist_device(&host, &device)?;
        *current = device;
    }
    if let Some(bridge) = host.current() { bridge.refresh(); }
    Ok(host.status())
}

fn persist_device(host: &Host, device: &Device) -> Result<(), String> {
    if let Some(file) = &host.file {
        let dir = file.parent().ok_or("Cannot locate device settings.")?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&temp, device).map_err(|e| e.to_string())?;
        temp.persist(file).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn accepted_identity(current: &Device, data: &serde_json::Value) -> Option<Device> {
    let name = data["name"].as_str()?.trim();
    let kind = data["type"].as_str()?;
    let changed_at = data["changedAt"].as_u64()?;
    if !valid_name(name) || !DEVICE_TYPES.contains(&kind) || changed_at < current.changed_at || changed_at > 9_007_199_254_740_991 {
        return None;
    }
    Some(Device { name: name.into(), kind: kind.into(), synced: true, changed_at })
}

fn sync_identity(data: &serde_json::Value) {
    let Some(host) = APP.get().and_then(|app| app.try_state::<Host>()) else { return };
    let mut current = host.device.lock().unwrap();
    if let Some(next) = accepted_identity(&current, data) {
        if persist_device(&host, &next).is_ok() { *current = next; }
    }
}

/// Whether this unpaired computer may move to `origin`: false when it is already there.
fn may_switch(host: &Host, origin: &str) -> Result<bool, String> {
    if fixed_origin().is_some_and(|fixed| fixed != origin) {
        return Err("REMOTE_ORIGIN sets the dashboard for this run, so it can't change.".into());
    }
    let bridge = host.bridge.lock().unwrap();
    if bridge.as_ref().is_some_and(|b| b.origin() == origin) {
        return Ok(false);
    }
    if bridge.as_ref().is_some_and(|b| b.state().paired) {
        return Err("Unpair this computer before changing dashboards.".into());
    }
    Ok(true)
}

/// Makes `next` the dashboard link and saves its address, with its certificate pin if it has one.
fn switch_to(host: &Host, next: Arc<Bridge>, pin: Option<String>, temporary: bool) -> Result<(), String> {
    let origin = next.origin().to_owned();
    *host.bridge.lock().unwrap() = Some(next.clone());
    host.save_connection(Connection { origin, pin, temporary })?;
    // A temporary pairing asks first from its very first connection.
    next.set_policy(host.policy());
    Ok(())
}

/// What the window shows to confirm a code ("Pair with <host>?"), with the one-use id pair_with_code needs.
fn confirmation(code: pairing_code::PairingCode) -> Result<serde_json::Value, String> {
    let (origin, host, pinned) = (code.origin.clone(), code.host(), code.pin.is_some());
    Ok(serde_json::json!({ "origin": origin, "host": host, "pinned": pinned, "confirmation": dashboard::hold_for_confirmation(code)? }))
}

/// Checks a pairing code pasted from Add device and holds it for confirmation. Nothing is sent before the person
/// confirms the dashboard it names.
#[tauri::command]
fn check_pairing_code(code: String) -> Result<serde_json::Value, String> {
    confirmation(pairing_code::parse(&code)?)
}

/// Pairs with the code the person confirmed, by the id check_pairing_code or take_pair_link gave: an unconfirmed code
/// can't pair, whatever the window sends. A code naming another dashboard pairs on a new link first: the app moves to
/// it and saves it only once pairing succeeded, so a wrong code leaves the previous dashboard as it was.
#[tauri::command]
async fn pair_with_code(host: State<'_, Host>, confirmation: String) -> Result<Status, String> {
    if settings::locked() {
        return Err("The emergency lock is on. Unlock it before pairing.".into());
    }
    let code = dashboard::confirmed(&confirmation).ok_or("This confirmation has expired. Paste the code again.")?;
    let device = host.device.lock().unwrap().clone();
    if may_switch(&host, &code.origin)? {
        let next = Arc::new(host.new_bridge(&code.origin)?);
        let enrolled = next.pair_with_code(&device.name, &device.kind, &code).await?;
        if let Err(error) = switch_to(&host, next.clone(), code.pin.clone(), enrolled.temporary) {
            // Unsaved, a temporary pairing would stop asking first at the next launch: undo it instead.
            let _ = next.unpair();
            return Err(format!("Paired, but could not save it, so the pairing was removed: {error}"));
        }
    } else {
        let bridge = host.current().ok_or("Choose a dashboard first.")?;
        let enrolled = bridge.pair_with_code(&device.name, &device.kind, &code).await?;
        if let Err(error) = host.save_connection(Connection { origin: bridge.origin().to_owned(), pin: code.pin.clone(), temporary: enrolled.temporary }) {
            let _ = bridge.unpair();
            return Err(format!("Paired, but could not save it, so the pairing was removed: {error}"));
        }
        bridge.set_policy(host.policy());
    }
    Ok(host.status())
}

/// The pairing link waiting for the window, checked and held for confirmation like a pasted code. None when no link
/// waits. A link is used up whether or not it was valid.
#[tauri::command]
fn take_pair_link() -> Result<Option<serde_json::Value>, String> {
    let Some(raw) = PENDING_LINK.lock().unwrap_or_else(|e| e.into_inner()).take() else { return Ok(None) };
    let code = deeplink::parse(&raw)?;
    // Any web page can open a link naming any key. Once this computer has pinned a dashboard's key, a link naming
    // another key for that address could only come from someone else.
    if let (Some(saved), Some(given)) = (tls::pin_for(&code.origin), code.pin.as_deref()) {
        if !tls::same(&saved, given) {
            return Err("This link names a different certificate than the dashboard this computer is paired with, so it was refused. Only use links from Add device in your own dashboard.".into());
        }
    }
    confirmation(code).map(Some)
}

/// Hides the notice about what the level turned off (level.rs).
#[tauri::command]
fn dismiss_level_notice(host: State<Host>) -> Result<Status, String> {
    level::dismiss_notice(host.dir().ok_or("Cannot locate host settings.")?)?;
    Ok(host.status())
}

/// Changes what people may do on this computer at most (level.rs, plan). Lowering saves this user's narrowing and
/// applies at once, ending what the new level no longer allows, then asks Windows for an administrator to lock it when
/// the machine file says more; without one it stays lowered but unlocked, which the status shows. Raising asks for an
/// administrator only when the machine file doesn't allow the new level, and applies at the next launch.
#[tauri::command]
async fn set_level(host: State<'_, Host>, level: String) -> Result<Status, String> {
    let level = level::Level::parse(&level).ok_or("Choose View only, Control or Administrative.")?;
    change_level(&host, level).await?;
    Ok(host.status())
}

async fn change_level(host: &Host, target: level::Level) -> Result<(), String> {
    let dir = host.dir().ok_or("Cannot locate host settings.")?.to_path_buf();
    let lowering = target < level::saved();
    let plan = level::plan(level::machine_file(), level::user(), target);
    level::apply_user(&dir, plan.user)?;
    apply_level(host);
    if let Some(machine) = plan.machine {
        match write_machine_level(machine).await {
            Ok(()) => level::settle(&dir, level::machine(), target)?,
            // Lowered already: the status says it isn't locked, and the window offers to try again.
            Err(_) if lowering => {}
            Err(e) => return Err(e),
        }
        apply_level(host);
    }
    Ok(())
}

/// Locks a lower level this user saved by writing the machine file at it (level::unlocked).
#[tauri::command]
async fn lock_level(host: State<'_, Host>) -> Result<Status, String> {
    if level::unlocked() {
        let dir = host.dir().ok_or("Cannot locate host settings.")?.to_path_buf();
        let target = level::saved();
        write_machine_level(target).await?;
        level::settle(&dir, level::machine(), target)?;
        apply_level(&host);
    }
    Ok(host.status())
}

/// Applies or declines the higher level the installer chose (level::installer_choice), then forgets it.
#[tauri::command]
async fn answer_level_offer(host: State<'_, Host>, apply: bool) -> Result<Status, String> {
    let offer = *LEVEL_OFFER.lock().unwrap_or_else(|e| e.into_inner());
    if let (true, Some(target)) = (apply, offer) {
        change_level(&host, target).await?;
    }
    *LEVEL_OFFER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(exe.with_file_name(level::PENDING_FILE));
    }
    Ok(host.status())
}

/// Re-reads the level and hands the result to the stream now running, if any.
fn apply_level(host: &Host) {
    level::refresh();
    if let Some(bridge) = host.current() {
        bridge.set_policy(host.policy());
        bridge.refresh();
    }
}

/// The machine file at `level` through the elevated helper, after a UAC prompt (installer-level.ps1).
async fn write_machine_level(level: level::Level) -> Result<(), String> {
    #[cfg(all(windows, not(test)))]
    {
        let code = tauri::async_runtime::spawn_blocking(move || vdd::set_level(level)).await.map_err(|e| e.to_string())??;
        match code {
            0 => Ok(()),
            1223 => Err("Windows didn't get an administrator's permission, so nothing changed for the computer.".into()),
            170 => Err("Another change is running. Try again in a moment.".into()),
            code => Err(format!("Couldn't save the level for the computer (code {code}).")),
        }
    }
    #[cfg(not(all(windows, not(test))))]
    {
        let _ = level;
        Err("Saving the level for the computer needs Windows.".into())
    }
}

/// Run tests: the dashboard checks (network, off the main thread) and this computer's own.
#[tauri::command]
async fn run_checks(host: State<'_, Host>) -> Result<Vec<checks::Check>, String> {
    let status = host.status();
    let origin = status.dashboard.clone();
    let pin = origin.as_deref().and_then(tls::pin_for);
    let (mut found, reach) = tauri::async_runtime::spawn_blocking(move || checks::dashboard(origin.as_deref(), pin.as_deref()))
        .await.map_err(|e| e.to_string())?;
    let offers = host.verified.lock().unwrap();
    let update = (offers.started > 0).then(|| !offers.installers.is_empty());
    drop(offers);
    let facts = checks::Facts {
        has_dashboard: status.dashboard.is_some(), paired: status.link.paired, connected: status.link.connected, held: status.held,
        locked: status.locked, running: status.link.running, problem: status.link.problem.clone(),
        engine_present: bridge::engine_path().is_ok_and(|p| p.is_file()), encoders: bridge::encoders_found(),
        driver: vdd::vdd_status(), level: status.level, level_saved: status.level_saved, update,
    };
    found.extend(checks::local(&facts, reach));
    *LAST_CHECKS.lock().unwrap_or_else(|e| e.into_inner()) = found.clone();
    Ok(found)
}

/// One repair from Run tests. Those that end something (unlock, forgetting the pairing) are confirmed in the window
/// first, as their own buttons elsewhere are.
#[tauri::command]
async fn apply_fix(host: State<'_, Host>, id: String) -> Result<Status, String> {
    match id.as_str() {
        "reconnect" => {
            // Never undoes Disconnect: only Reconnect under Access does.
            if host.paused.load(Ordering::SeqCst) {
                return Err("Disconnected on this computer. Choose Reconnect under Access to link again.".into());
            }
            host.reconnect()?;
            if let Some(bridge) = host.current() { bridge.hold(false); }
        }
        "restart-engine" => {
            let bridge = host.current().ok_or("This computer isn't paired.")?;
            bridge.enable(false)?;
            bridge.enable(true)?;
        }
        "clear-pairing" => {
            let mut slot = host.bridge.lock().unwrap();
            let bridge = slot.as_ref().ok_or("This computer isn't paired.")?;
            let origin = bridge.origin().to_owned();
            bridge.unpair()?;
            // Forgetting the pairing forgets the certificate pin too, so the next pairing checks the dashboard afresh.
            tls::set_pin(&origin, None)?;
            *slot = Some(Arc::new(host.new_bridge(&origin)?));
            drop(slot);
            host.save_connection(Connection { origin, pin: None, temporary: false })?;
        }
        "unlock" => host.unlock()?,
        _ => return Err("Unknown repair.".into()),
    }
    Ok(host.status())
}

// ---------- updates ----------
// Same rules as packages/shared/releases.ts in the dashboard. The person picks a release channel (channel.rs); the
// check offers verified releases from the channels it takes whose version is newer than this app's (tauri.conf.json),
// newest first. Nothing older is ever offered as an update: after switching to a more stable channel, this build stays
// until that channel has a newer version. Until then the check may name that channel's newest release as `downgrade`,
// which installs only when the person asks for it by name, and only when that release reads this computer's data
// (datadir.rs).

/// The repository whose releases are checked. REMOTE_UPDATE_REPO overrides it.
const UPDATE_REPO: &str = "useremote/remote";

/// The release key sets embedded at build time (build-host.mjs passes them through the environment). The stable set
/// verifies stable releases only and the pre-release set Dev releases only (updates::Trust).
fn release_trust() -> updates::Trust<'static> {
    updates::Trust {
        stable: updates::Trust::pins(option_env!("REMOTE_RELEASE_PUBLIC_KEY"), option_env!("REMOTE_RELEASE_MLDSA65_PUBLIC_KEY")),
        prerelease: updates::Trust::pins(option_env!("REMOTE_PRERELEASE_PUBLIC_KEY"), option_env!("REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY")),
    }
}

/// What one update check offered (review A-2). `check` numbers checks as they start; a check that finishes after a
/// newer one started, or after the channel changed, is discarded. An install names the check it was confirmed from and
/// must match `current` and `channel` both before the download and right before the installer launches.
#[derive(Default)]
struct Offers {
    /// The newest check started.
    started: u64,
    /// The check these offers came from, and the channel it was made for. None when nothing is offered.
    current: u64,
    channel: Option<channel::Channel>,
    installers: Vec<updates::Installer>,
    /// The older release the check offered after a move to a more stable channel, by version.
    downgrade: Option<String>,
}

impl Offers {
    fn withdraw(&mut self) {
        self.channel = None;
        self.installers.clear();
        self.downgrade = None;
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    assets: Vec<updates::Asset>,
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[derive(Clone, Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Release {
    version: String,
    name: String,
    /// The release body, in Markdown. The window renders it as plain text.
    notes: String,
    url: String,
    published_at: String,
    channel: channel::Channel,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseCheck {
    current: String,
    /// The channel followed: the person's choice.
    channel: channel::Channel,
    /// What this build was made as: stable, dev or development.
    build_channel: &'static str,
    releases: Vec<Release>,
    installable: bool,
    blocked: Option<String>,
    /// The followed channel's newest release when it is older than this build. Installed only on request.
    downgrade: Option<Release>,
    /// Which check this is. install_update must name it, so a confirmation never outlives its check.
    check: u64,
}

type Version = (u64, u64, u64, String);

/// Finds 1.2.3 (or 1.2.3-dev.1) anywhere in a tag, so v1.2.3 and remote-1.2.3 both work.
fn parse_version(tag: &str) -> Option<Version> {
    let bytes = tag.as_bytes();
    for start in 0..bytes.len() {
        if !bytes[start].is_ascii_digit() || (start > 0 && bytes[start - 1].is_ascii_digit()) {
            continue;
        }
        let rest = &tag[start..];
        let mut parts = rest.splitn(3, '.');
        let (Some(a), Some(b), Some(tail)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        let (Ok(major), Ok(minor), Ok(patch)) = (a.parse(), b.parse(), tail[..digits].parse()) else { continue };
        let pre = tail[digits..]
            .strip_prefix('-')
            .map(|p| p.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect())
            .unwrap_or_default();
        return Some((major, minor, patch, pre));
    }
    None
}

fn format_version(v: &Version) -> String {
    if v.3.is_empty() { format!("{}.{}.{}", v.0, v.1, v.2) } else { format!("{}.{}.{}-{}", v.0, v.1, v.2, v.3) }
}

/// A release's version and channel, when its tag is exactly v<version> and the version names a channel.
fn release_version(tag: &str) -> Option<(Version, channel::Channel)> {
    let v = parse_version(tag)?;
    let text = tag.strip_prefix('v').unwrap_or(tag);
    (channel::canonical_version(text) && text == format_version(&v)).then_some(())?;
    let c = channel::of_version(&v.3)?;
    Some((v, c))
}

/// Semantic version order: dev.10 is newer than dev.9, and a pre-release sorts before the release it leads up to.
fn compare_versions(a: &Version, b: &Version) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)).then_with(|| match (a.3.is_empty(), b.3.is_empty()) {
        (true, true) => Equal,
        (true, false) => Greater,
        (false, true) => Less,
        (false, false) => {
            let (mut x, mut y) = (a.3.split('.'), b.3.split('.'));
            loop {
                match (x.next(), y.next()) {
                    (None, None) => return Equal,
                    (None, Some(_)) => return Less,
                    (Some(_), None) => return Greater,
                    (Some(p), Some(q)) if p == q => continue,
                    (Some(p), Some(q)) => {
                        let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
                        return match (numeric(p), numeric(q)) {
                            (true, true) => p.len().cmp(&q.len()).then_with(|| p.cmp(q)),
                            (true, false) => Less,
                            (false, true) => Greater,
                            (false, false) => p.cmp(q),
                        };
                    }
                }
            }
        }
    })
}

/// Published releases from the channels `selected` takes, other than `now` itself, newest first. GitHub's pre-release
/// flag must agree with the channel the version names.
fn candidates(list: Vec<GitHubRelease>, selected: channel::Channel, now: &Version) -> Vec<(Version, channel::Channel, GitHubRelease)> {
    let mut found: Vec<_> = list
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let (v, c) = release_version(&r.tag_name)?;
            (selected.accepts(c) && r.prerelease == (c != channel::Channel::Stable)).then_some((v, c, r))
        })
        .filter(|(v, _, _)| !compare_versions(v, now).is_eq())
        .collect();
    found.sort_by(|a, b| compare_versions(&b.0, &a.0));
    found
}

/// The candidates newer than `current`, as the window lists them.
#[cfg(test)]
fn newer_releases(current: &str, list: Vec<GitHubRelease>, selected: channel::Channel) -> Vec<Release> {
    let Some(now) = parse_version(current) else { return Vec::new() };
    candidates(list, selected, &now).into_iter().filter(|(v, _, _)| compare_versions(v, &now).is_gt()).map(|(v, c, r)| to_release(&v, c, r)).collect()
}

fn to_release(v: &Version, channel: channel::Channel, r: GitHubRelease) -> Release {
    Release {
        version: format_version(v),
        name: r.name.filter(|n| !n.trim().is_empty()).map(|n| n.trim().to_string()).unwrap_or_else(|| r.tag_name.clone()),
        notes: r.body.unwrap_or_default(),
        url: r.html_url,
        published_at: r.published_at.unwrap_or_default(),
        channel,
    }
}

/// What a check offers, given the verified releases (version, channel, data schema) of the channels followed.
#[derive(Debug, PartialEq)]
enum Offer {
    /// Newer releases, newest first (indexes into the list).
    Update(Vec<usize>),
    /// Nothing newer, and this build is from a channel no longer followed: the newest older release, which reads
    /// this computer's data. Only an explicit request installs it.
    Downgrade(usize),
    /// As Downgrade, but that release can't read this computer's data, so it is not offered.
    DowngradeBlocked(usize),
    Nothing,
}

fn plan(current: &Version, selected: channel::Channel, verified: &[(Version, channel::Channel, u32)]) -> Offer {
    let mut newer: Vec<usize> = (0..verified.len())
        .filter(|&i| selected.accepts(verified[i].1) && compare_versions(&verified[i].0, current).is_gt())
        .collect();
    newer.sort_by(|&a, &b| compare_versions(&verified[b].0, &verified[a].0));
    if !newer.is_empty() {
        return Offer::Update(newer);
    }
    // Still on a followed channel: up to date.
    if channel::of_version(&current.3).is_some_and(|c| selected.accepts(c)) {
        return Offer::Nothing;
    }
    let older = (0..verified.len())
        .filter(|&i| selected.accepts(verified[i].1) && compare_versions(&verified[i].0, current).is_lt())
        .max_by(|&a, &b| compare_versions(&verified[a].0, &verified[b].0));
    match older {
        Some(i) if verified[i].2 >= datadir::DATA_SCHEMA => Offer::Downgrade(i),
        Some(i) => Offer::DowngradeBlocked(i),
        None => Offer::Nothing,
    }
}

async fn fetch_releases(repo: &str, token: Option<&str>) -> Result<Vec<GitHubRelease>, String> {
    // The same TLS configuration as every other connection (tls.rs), and HTTPS only, redirects included (review I-7).
    let tls = tls::client_config().map_err(|_| "Cannot initialize HTTPS.")?.as_ref().clone();
    let client = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .https_only(true)
        .user_agent("Remote-host")
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client
        .get(format!("https://api.github.com/repos/{repo}/releases?per_page=30"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(|_| "Couldn't reach GitHub to check for updates.".to_string())?;
    let status = response.status();
    if !status.is_success() {
        // Same wording as checkFailure in packages/shared/releases.ts.
        let setting = "REMOTE_UPDATE_TOKEN in this computer's environment";
        return Err(match (status.as_u16(), token.is_some()) {
            (404, false) => format!("The GitHub repository {repo} is private, so Remote Host can't read its releases. Set {setting} to a token that can read it."),
            (404, true) => format!("GitHub couldn't find {repo}, or the token in {setting} can't read it."),
            (401, _) => format!("GitHub didn't accept the token in {setting}."),
            (403 | 429, _) => "GitHub is limiting requests right now. Remote Host tries again in a few minutes.".into(),
            (code, _) => format!("GitHub answered {code} for {repo}."),
        });
    }
    response.json().await.map_err(|e| format!("GitHub's answer wasn't readable: {e}"))
}

#[tauri::command]
async fn check_update(app: AppHandle, host: State<'_, Host>) -> Result<ReleaseCheck, String> {
    let current = app.package_info().version.to_string();
    let selected = host.settings.lock().unwrap().update_channel;
    let id = { let mut offers = host.verified.lock().unwrap(); offers.started += 1; offers.started };
    let mut check = ReleaseCheck {
        current: current.clone(), channel: selected, build_channel: channel::build_id(),
        releases: Vec::new(), installable: false, blocked: None, downgrade: None, check: id,
    };
    if channel::build().is_none() {
        host.verified.lock().unwrap().withdraw();
        check.blocked = Some("This is a development build, which takes no published updates. Install a release to follow a channel.".into());
        return Ok(check);
    }
    let Some(now) = parse_version(&current) else { return Err("This build has no valid version.".into()) };
    let repo = std::env::var("REMOTE_UPDATE_REPO").unwrap_or_else(|_| UPDATE_REPO.into());
    let token = std::env::var("REMOTE_UPDATE_TOKEN").or_else(|_| std::env::var("GITHUB_TOKEN")).ok();
    let list = fetch_releases(&repo, token.as_deref()).await?;
    // Offer only releases the dashboard can serve. Until it has connected, keep this app's own protocol.
    let dashboard = host.bridge.lock().unwrap().as_ref().and_then(|b| b.state().dashboard_protocol);
    let protocol = dashboard.unwrap_or(bridge::BRIDGE_PROTOCOL);
    let mut rejected = false;
    let mut incompatible = false;
    let mut valid = Vec::new();
    let mut installers = Vec::new();
    let trust = release_trust();
    if trust.any() {
        // Candidates from the followed channels, newest first. Every newer one is verified; of the older ones only the
        // newest, and only when this build's channel is no longer followed (a possible downgrade). Releases of a channel
        // whose key set this build lacks are never accepted, so they are skipped unread.
        let moved = !channel::of_version(&now.3).is_some_and(|c| selected.accepts(c));
        let mut older = 0;
        // At most five releases are read, newest first, like the dashboard: each costs GitHub requests, and a build
        // far behind would otherwise run into GitHub's hourly limit and report releases as unverifiable (review N-2).
        let mut read = 0;
        for (version, release_channel, release) in candidates(list, selected, &now) {
            if trust.for_channel(release_channel).is_none() { continue; }
            if read == MAX_VERIFIED_RELEASES { break; }
            read += 1;
            if compare_versions(&version, &now).is_lt() {
                if !moved || !installers.is_empty() || older > 0 { break; }
                older += 1;
            }
            match updates::verify(&repo, &release, &format_version(&version), &trust, token.as_deref()).await {
                Ok(installer) if installer.protocol != protocol => incompatible = true,
                Ok(installer) => {
                    installers.push(installer);
                    valid.push((version, release));
                }
                Err(_) => rejected = true,
            }
        }
    }
    let verified: Vec<(Version, channel::Channel, u32)> =
        valid.iter().zip(&installers).map(|((v, _), i)| (v.clone(), i.channel, i.data_schema)).collect();
    let offer = plan(&now, selected, &verified);
    let mut releases: Vec<Option<(Version, GitHubRelease)>> = valid.into_iter().map(Some).collect();
    let mut take = |i: usize| releases[i].take().map(|(v, r)| to_release(&v, verified[i].1, r));
    match &offer {
        Offer::Update(newer) => check.releases = newer.iter().filter_map(|&i| take(i)).collect(),
        Offer::Downgrade(i) => check.downgrade = take(*i),
        Offer::DowngradeBlocked(i) => {
            check.blocked = Some(format!("{} {} can't read the settings this version saved, so Remote Host stays on {current} until {} has a newer version.",
                verified[*i].1.label(), format_version(&verified[*i].0), selected.label()));
        }
        Offer::Nothing => {}
    }
    // Only what is offered can be installed, and only from this check while it is the newest and its channel is still
    // the one followed. A check overtaken by a newer one, or by a channel change, offers nothing (review A-2).
    let offered: Vec<String> = check.releases.iter().chain(&check.downgrade).map(|r| r.version.clone()).collect();
    {
        let mut offers = host.verified.lock().unwrap();
        if offers.started != id || host.settings.lock().unwrap().update_channel != selected {
            return Err("A newer update check replaced this one.".into());
        }
        *offers = Offers {
            started: id, current: id, channel: Some(selected),
            installers: installers.into_iter().filter(|i| offered.contains(&i.version)).collect(),
            downgrade: check.downgrade.as_ref().map(|r| r.version.clone()),
        };
    }
    check.installable = !offered.is_empty();
    if check.blocked.is_none() {
        check.blocked = if !trust.any() {
            Some("No release signing key is configured.".into())
        } else if offered.is_empty() && incompatible {
            Some(if dashboard.is_some() { "A newer Remote Host needs a different dashboard version. Update the dashboard first." }
                else { "A newer Remote Host needs a different dashboard version. Connect to the dashboard to check it." }.into())
        } else if offered.is_empty() && rejected {
            Some("A newer release could not be verified. Check the release signature and installer files.".into())
        } else { None };
    }
    Ok(check)
}

/// Whether a release may be installed now, the full rule (review A-2). It runs before the download and again right
/// before the installer launches. A newer release from a followed channel always qualifies. An older one only when the
/// person asked for it (`downgrade`), the check offered exactly it (`offered_downgrade`), this build's own channel is no
/// longer followed, and the release reads this computer's data.
fn eligible(now: &Version, selected: channel::Channel, target: &Version, target_channel: channel::Channel, data_schema: u32,
    downgrade: bool, offered_downgrade: bool) -> Result<(), String> {
    use std::cmp::Ordering::*;
    if !selected.accepts(target_channel) {
        return Err("The update channel changed. Check for updates again.".into());
    }
    match compare_versions(target, now) {
        Greater => Ok(()),
        Equal => Err("That release isn't newer than this version.".into()),
        Less if !downgrade => Err("That release isn't newer than this version.".into()),
        Less if channel::of_version(&now.3).is_some_and(|c| selected.accepts(c)) =>
            Err("Remote Host installs an older release only after you move to a more stable channel.".into()),
        Less if !offered_downgrade => Err("That older release wasn't offered by the last check. Check for updates again.".into()),
        Less if data_schema < datadir::DATA_SCHEMA => Err(format!("Remote Host {} can't read the settings this version saved.", format_version(target))),
        Less => Ok(()),
    }
}

/// The installer `version` from check `check`, when that check is still the current one for the followed channel and
/// the release passes `eligible`. Run before the download and again right before launch.
fn confirmed(host: &Host, now: &Version, version: &str, check: Option<u64>, downgrade: bool) -> Result<updates::Installer, String> {
    let offers = host.verified.lock().unwrap();
    let selected = host.settings.lock().unwrap().update_channel;
    if offers.channel != Some(selected) || check != Some(offers.current) {
        return Err("The update channel or the offered releases changed. Check for updates again and confirm.".into());
    }
    let installer = offers.installers.iter().find(|i| i.version == version).cloned().ok_or("Check for a verified update first.")?;
    let target = parse_version(&installer.version).ok_or("Invalid version.")?;
    eligible(now, selected, &target, installer.channel, installer.data_schema, downgrade, offers.downgrade.as_deref() == Some(version))?;
    Ok(installer)
}

/// Installs a verified release from the last check. `check` is the check the person confirmed it from. An older
/// release (`downgrade`) installs only when asked for by name, only after a move to a more stable channel, and only
/// when it reads this computer's data.
#[tauri::command]
async fn install_update(version: String, downgrade: Option<bool>, check: Option<u64>, app: AppHandle, host: State<'_, Host>) -> Result<Status, String> {
    if channel::build().is_none() {
        return Err("This is a development build, which takes no published updates.".into());
    }
    let current = app.package_info().version.to_string();
    let now = parse_version(&current).ok_or("Invalid version.")?;
    let downgrade = downgrade == Some(true);
    let installer = confirmed(&host, &now, &version, check, downgrade)?;
    let token = std::env::var("REMOTE_UPDATE_TOKEN").or_else(|_| std::env::var("GITHUB_TOKEN")).ok();
    let (dir, file) = installer.download(token.as_deref()).await?;
    // The download takes a while: the channel or the offers may have changed meanwhile. Check everything again.
    confirmed(&host, &now, &version, check, downgrade)?;
    let link = host.status().link;
    if link.streaming { return Err("End the active session before updating.".into()); }
    if installer.protocol != link.dashboard_protocol.unwrap_or(bridge::BRIDGE_PROTOCOL) {
        return Err("Dashboard compatibility changed. Check for updates again.".into());
    }
    std::process::Command::new(&file).current_dir(dir.path())
        .env_remove("REMOTE_UPDATE_TOKEN").env_remove("GITHUB_TOKEN")
        .spawn().map_err(|_| "Windows could not launch the verified installer.")?;
    // The installer needs the application closed. Keep its verified executable available after exit.
    let _ = dir.keep();
    QUITTING.store(true, Ordering::SeqCst);
    app.exit(0);
    Ok(host.status())
}

/// Opens a release page from the last check in the default browser.
#[tauri::command]
fn open_release(host: State<Host>, url: String) -> Result<(), String> {
    if !host.verified.lock().unwrap().installers.iter().any(|i| i.page == url) {
        return Err("That isn't a release from the last update check.".into());
    }
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(&url).spawn().map_err(|e| format!("Couldn't open the browser: {e}"))?;
    Ok(())
}

/// The notification shown once at launch when the terminal or a power action is allowed. The opt-in files are read
/// again at each launch, and anyone who could edit them (a viewer with keyboard control, say) could also restart
/// Remote, so the person here is told what is on rather than trusting the files silently (docs/security.md).
fn launch_notice(terminal: bool, power: &[power::Action]) -> Option<(String, String)> {
    let actions: Vec<&str> = power.iter().map(|a| match a {
        power::Action::Restart => "restart",
        power::Action::Sleep => "sleep",
        power::Action::Shutdown => "shut down",
    }).collect();
    let power = match actions.as_slice() {
        [] => None,
        [one] => Some(format!("The dashboard owner can {one} this computer.")),
        [rest @ .., last] => Some(format!("The dashboard owner can {} or {last} this computer.", rest.join(", "))),
    };
    let (title, lines) = match (terminal, power) {
        (false, None) => return None,
        (true, None) => ("Terminal access from the dashboard is on", vec![]),
        (false, Some(p)) => ("Power controls from the dashboard are on", vec![p]),
        (true, Some(p)) => ("Terminal access from the dashboard is on", vec![p]),
    };
    let mut body = lines.join(" ");
    if !body.is_empty() {
        body.push(' ');
    }
    body.push_str(&format!("To turn it off, disconnect in {} and open Settings.", channel::display_name()));
    Some((title.into(), body))
}

/// What a viewer may do, said plainly for the notification.
fn access_words(access: Option<&str>) -> &'static str {
    match access {
        Some("full" | "elevated") => "They can use the keyboard and mouse, including in administrator windows.",
        Some("user") => "They can use the keyboard and mouse.",
        _ => "They can only watch.",
    }
}

/// Keeps the tray icon in step with the link and tells the person here when someone starts or stops viewing.
fn watch(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last: Option<tray::Shown> = None;
        loop {
            if let Some(host) = app.try_state::<Host>() {
                let link = host.link();
                let shown = tray::Shown {
                    locked: settings::locked(),
                    held: host.paused.load(Ordering::SeqCst) || settings::locked(),
                    paired: link.paired,
                    connected: link.connected,
                    running: link.running,
                    streaming: link.streaming,
                    viewer: link.viewer.clone(),
                    watching: link.participants.iter().filter(|p| p.seat == "view").map(|p| p.name.clone()).collect(),
                    terminal: terminal::active().map(|t| t.owner),
                    ask_first: host.policy().ask_first,
                    asking: consent::consent_status().is_some(),
                };
                if last.as_ref() != Some(&shown) {
                    if let Some(tray) = app.try_state::<tray::Tray>() {
                        tray.show(&shown);
                    }
                    let notify = host.settings.lock().unwrap().notify_viewers;
                    let was = last.as_ref().is_some_and(|l| l.streaming);
                    if notify && shown.streaming && !was {
                        let who = shown.viewer.clone().unwrap_or_else(|| "Someone".into());
                        tray::notify(&app, "Someone is viewing this computer".into(), format!("{who} connected. {}", access_words(link.access.as_deref())));
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
                        }
                    } else if notify && was && !shown.streaming {
                        tray::notify(&app, "Viewing ended".into(), "No one is viewing this computer now.".into());
                    }
                    // Someone joined a running session as a viewer.
                    if notify && was && shown.streaming {
                        let before = last.as_ref().map(|l| l.watching.clone()).unwrap_or_default();
                        let joined: Vec<_> = shown.watching.iter().filter(|n| !before.contains(n)).cloned().collect();
                        if !joined.is_empty() {
                            tray::notify(&app, "Someone else is watching".into(), format!("{} joined as a viewer. You can disconnect anyone from Remote Host.", joined.join(", ")));
                        }
                    }
                    // Always said, whatever the notification setting: a terminal can do anything this Windows user can.
                    let had_terminal = last.as_ref().is_some_and(|l| l.terminal.is_some());
                    if let (Some(who), false) = (&shown.terminal, had_terminal) {
                        tray::notify(&app, "Terminal opened from the dashboard".into(),
                            format!("{who} opened a terminal on this computer. It can do anything your Windows account can. End it in {}.", channel::display_name()));
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.request_user_attention(Some(tauri::UserAttentionType::Critical));
                        }
                    } else if had_terminal && shown.terminal.is_none() && notify {
                        tray::notify(&app, "Terminal ended".into(), "No terminal is open on this computer now.".into());
                    }
                    last = Some(shown);
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
}

fn obsolete_install_request(mut args: impl Iterator<Item = std::ffi::OsString>) -> bool {
    args.any(|arg| arg == "--install-virtual-display")
}

fn main() {
    if obsolete_install_request(std::env::args_os().skip(1)) {
        std::process::exit(2);
    }
    let minimized = std::env::args().any(|a| a == MINIMIZED_ARG);
    // A remote-host:// link from Windows: the running copy gets it if there is one, this one keeps it otherwise.
    let link = deeplink::from_args(std::env::args().skip(1));
    if !tray::claim_instance(minimized, link.as_deref()) {
        return;
    }
    if let Some(link) = link {
        receive_link(link);
    }
    // The level is View only until setup reads it, once this user's settings folder is known (level::init).
    platform::mark_started();
    let test_run = cfg!(debug_assertions) && std::env::var_os("REMOTE_TEST_DIR").is_some();
    if !test_run {
        std::thread::spawn(updates::clean_stale);
    }
    let context = tauri::generate_context!();
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        let id: Vec<u16> = context.config().identifier.encode_utf16().chain([0]).collect();
        // SAFETY: the buffer is a null-terminated UTF-16 id and lives through the call.
        unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()); }
    }
    tauri::Builder::default()
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("local-navigation")
            .on_navigation(|_, url| {
                matches!((url.scheme(), url.host_str()),
                    ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost")))
                    && matches!(url.path(), "/" | "/index.html")
            }).build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, _, event| {
            if event.state == ShortcutState::Pressed && !settings::locked() { tray_lock(app); }
        }).build())
        .setup(move |app| {
            let _ = APP.set(app.handle().clone());
            let dir = app.path().app_config_dir().ok();
            #[cfg(debug_assertions)]
            let dir = std::env::var_os("REMOTE_TEST_DIR").map(PathBuf::from).or(dir);
            // Data saved by a newer Remote Host is never touched: refuse to run before anything reads or writes it.
            if let Some(dir) = dir.as_deref() {
                if let Err(error) = datadir::prepare(dir) {
                    datadir::refuse(dir, &error);
                }
            }
            // What people may do here, before anything reads the terminal, power or file switches, which it caps:
            // View only without this user's settings folder (level.rs). Then the installer's choice, as this user.
            level::init(dir.as_deref());
            if let (Some(d), Ok(exe)) = (dir.as_deref(), std::env::current_exe()) {
                let offer = level::installer_choice(&exe.with_file_name(level::PENDING_FILE), d, level::machine_file());
                *LEVEL_OFFER.lock().unwrap_or_else(|e| e.into_inner()) = offer;
                level::refresh();
            }
            // Shown whatever the notification setting, like an open terminal: what these allow is this account.
            if let Some((title, body)) = dir.as_deref().and_then(|d| launch_notice(terminal::opted_in(Some(d)), &power::opted_in(Some(d)))) {
                tray::notify(app.handle(), title, body);
            }
            // Installs from before levels: tell this user once what the level turned off (level.rs). Decided before
            // Host::load writes device.json, which tells an earlier install from a new one.
            if let Some(d) = dir.as_deref() {
                let existing = d.join("device.json").exists() || d.join("connection.json").exists() || settings::setup_complete(Some(d));
                let elevated = Settings::load(Settings::path(Some(d)).as_deref()).0.allow.elevated;
                let lost = level::lost(level::current(), terminal::switched_on(d), elevated);
                if level::first_launch_notice(d, existing, !lost.is_empty()) {
                    tray::notify(app.handle(), "Remote Host now limits what people may do here".into(),
                        format!("This computer allows {} at most, so {} are off. Open Remote Host to allow administrative control.",
                            if level::current() == level::Level::View { "View only" } else { "Control" }, lost.join(" and ")));
                }
            }
            let file = dir.map(|d| d.join("device.json"));
            app.manage(Host::load(file));
            let host = app.state::<Host>();
            let saved = host.settings.lock().unwrap().lock_shortcut.clone();
            if let Err(error) = shortcut(saved.as_deref()).and_then(|key| {
                key.map_or(Ok(()), |k| app.global_shortcut().register(k).map_err(|e| e.to_string()))
            }) {
                *host.settings_problem.lock().unwrap() = Some(format!("Lock shortcut unavailable: {error}"));
            }
            // Without a tray icon there is nowhere to come back from, so the window always shows then.
            let tray = if test_run { None } else { tray::build(app.handle()).ok() };
            let has_tray = tray.is_some();
            if let Some(tray) = tray {
                app.manage(tray);
            }
            if let Some(window) = app.get_webview_window("main") {
                configure_webview(&window)?;
                window.set_title(channel::display_name())?;
                if !test_run && !(minimized && has_tray) {
                    tray::show_main_window(&window)?;
                } else {
                    tray::hide_main(&window)?;
                }
            }
            watch(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if !QUITTING.load(Ordering::SeqCst) && virtual_display::changing() {
                    api.prevent_close();
                    return;
                }
                let app = window.app_handle();
                let keep = app.try_state::<Host>().is_some_and(|h| h.settings.lock().unwrap().keep_in_tray);
                if keep && !QUITTING.load(Ordering::SeqCst) && app.try_state::<tray::Tray>().is_some() {
                    api.prevent_close();
                    if let Some(main) = app.get_webview_window("main") {
                        let _ = tray::hide_main(&main);
                    }
                    static TOLD: AtomicBool = AtomicBool::new(false);
                    if !TOLD.swap(true, Ordering::SeqCst) {
                        let name = channel::display_name();
                        tray::notify(app, format!("{name} is still running"), format!("Open {name} from the notification area."));
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![status, start, stop, edit_device, check_pairing_code, pair_with_code,
            take_pair_link, set_level, lock_level, answer_level_offer, dismiss_level_notice, run_checks, apply_fix, consent::consent_status, consent::consent_answer,
            unpair, set_startup, export_diagnostics, check_update, install_update, open_release, finish_setup,
            disconnect, end_participant, reconnect, lock, unlock, save_settings, set_power_permission, set_terminal_permission, end_terminal, open_settings, take_settings_request, set_settings_tab_active,
            vdd::vdd_status, vdd::vdd_install, vdd::vdd_uninstall, vdd::vdd_restart, virtual_display_status, edit_displays, set_virtual_display, set_virtual_display_dashboard,
            transfer_status, set_transfer_policy, cancel_transfer, send_file])
        .run(context)
        .expect("Remote Host could not start");
}

#[cfg(test)]
mod tests {
    use super::*;
    use channel::Channel;

    #[test]
    fn desktop_has_one_window_with_minimum_dimensions() {
        let config: tauri::Config = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let [window] = config.app.windows.as_slice() else { panic!("Expected one window") };
        assert_eq!(window.label, "main");
        assert!(window.create);
        assert_eq!((window.min_width, window.min_height), (Some(560.), Some(420.)));
    }

    #[test]
    fn launch_says_when_the_terminal_or_power_is_on() {
        use power::Action;
        assert_eq!(launch_notice(false, &[]), None);
        let (title, body) = launch_notice(true, &[]).unwrap();
        assert_eq!(title, "Terminal access from the dashboard is on");
        assert!(body.contains("turn it off"));
        let (title, body) = launch_notice(false, &[Action::Restart, Action::Sleep, Action::Shutdown]).unwrap();
        assert_eq!(title, "Power controls from the dashboard are on");
        assert!(body.starts_with("The dashboard owner can restart, sleep or shut down this computer."), "{body}");
        let (title, body) = launch_notice(true, &[Action::Sleep]).unwrap();
        assert_eq!(title, "Terminal access from the dashboard is on");
        assert!(body.contains("can sleep this computer"));
        // Read from the files as a launch does.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("terminal.json"), "{\"allow\":true}").unwrap();
        assert!(launch_notice(terminal::opted_in(Some(dir.path())), &power::opted_in(Some(dir.path()))).is_some());
    }

    #[test]
    fn diagnostics_exclude_private_fields() {
        let mut link = bridge::LinkState::default();
        link.viewer = Some("private-viewer".into());
        link.problem = Some("private-problem".into());
        let status = Status {
            device: Device { name: "private-device".into(), kind: "desktop".into(), synced: false, changed_at: 0 },
            system_name: "private-name".into(), stats: platform::Stats::default(), app_uptime: 0,
            startup: false, engine_version: None, link,
            dashboard: Some("https://private-host".into()), dashboard_fixed: false,
            locked: true, held: true, startup_minimized: true, setup_complete: false, settings: Settings::default(),
            settings_problem: Some("private-settings-problem".into()),
            power_settings: power::local_settings(None),
            terminal: terminal::local_settings(None),
            wake: wake::local_status(),
            build_channel: "development",
            level: level::Level::Control, level_saved: level::Level::Administrative, level_unlocked: false, level_offer: None, pending_link: false,
            ask_first: false, temporary: false, level_notice: vec![],
        };
        let report = diagnostics(&status);
        assert!(!report.to_string().contains("private"));
        assert_eq!(report["running"], false);
        assert_eq!((report["locked"].clone(), report["held"].clone(), report["startupMinimized"].clone()), (true.into(), true.into(), true.into()));
        assert_eq!(report["settingsReadable"], false);
        assert_eq!(report["settings"]["allow"]["input"], true);
        // Every value in the report is a scalar, an allowlisted object of scalars, or the event list.
        fn scalars(v: &serde_json::Value) -> bool {
            match v {
                serde_json::Value::Object(m) => m.values().all(scalars),
                serde_json::Value::Array(_) => false,
                serde_json::Value::String(s) => s.len() <= 64,
                _ => true,
            }
        }
        assert!(report.as_object().unwrap().iter().all(|(k, v)| k == "events" || scalars(v)));
        let ui = serde_json::to_value(status).unwrap();
        assert_eq!(ui["viewer"], "private-viewer");
        assert_eq!(ui["running"], false);
        assert_eq!(ui["uptime"], 0);
        assert!(ui.get("engineVersion").is_some());
    }

    fn release(tag: &str, draft: bool, prerelease: bool) -> GitHubRelease {
        GitHubRelease {
            assets: vec![],
            tag_name: tag.into(),
            name: None,
            body: Some(format!("Notes for {tag}")),
            html_url: format!("https://github.com/o/r/releases/tag/{tag}"),
            published_at: None,
            draft,
            prerelease,
        }
    }

    #[test]
    fn reads_versions_from_tags() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3, String::new())));
        assert_eq!(parse_version("remote-10.0.42"), Some((10, 0, 42, String::new())));
        assert_eq!(parse_version("v2.0.0-dev.1"), Some((2, 0, 0, "dev.1".into())));
        assert_eq!(parse_version("latest"), None);
        assert_eq!(parse_version("v1.2"), None);
    }

    #[test]
    fn orders_versions() {
        let v = |s: &str| parse_version(s).unwrap();
        assert!(compare_versions(&v("0.10.0"), &v("0.9.9")).is_gt());
        assert!(compare_versions(&v("1.0.0"), &v("1.0.0-rc.1")).is_gt());
        assert!(compare_versions(&v("1.0.0"), &v("1.0.0")).is_eq());
        assert!(compare_versions(&v("1.0.0-dev.10"), &v("1.0.0-dev.9")).is_gt(), "numeric parts compare as numbers");
        assert!(compare_versions(&v("1.0.1-dev.1"), &v("1.0.0")).is_gt());
    }

    #[test]
    fn keeps_only_newer_stable_releases_newest_first() {
        let list = vec![
            release("v0.1.0", false, false),
            release("v0.3.0", false, false),
            release("v0.2.0", false, false),
            release("v0.4.0", true, false),
            release("v0.5.0-dev.1", false, true),
            release("nightly", false, false),
        ];
        let found = newer_releases("0.1.0", list, Channel::Stable);
        assert_eq!(found.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["0.3.0", "0.2.0"]);
        assert_eq!(found[0].name, "v0.3.0");
    }

    fn channel_list() -> Vec<GitHubRelease> {
        vec![
            release("v1.0.0", false, false),
            release("v1.1.0-dev.2", false, true),
            release("v1.1.0-dev.10", false, true),
            release("v1.2.0-experimental.1", false, true), // Retired channel.
            release("v1.0.1", false, false),
            // Never offered: a dev published as a full release, a stable one marked as a pre-release, a tag that
            // isn't exactly its version, and a suffix of no channel.
            release("v1.3.0-dev.1", false, false),
            release("v1.3.0", false, true),
            release("remote-1.3.1", false, false),
            release("v1.3.2-rc.1", false, true),
        ]
    }

    #[test]
    fn each_channel_takes_its_own_and_more_stable_releases() {
        let versions = |selected| newer_releases("1.0.0", channel_list(), selected).into_iter().map(|r| r.version).collect::<Vec<_>>();
        assert_eq!(versions(Channel::Stable), ["1.0.1"]);
        assert_eq!(versions(Channel::Dev), ["1.1.0-dev.10", "1.1.0-dev.2", "1.0.1"]);
        // The newest version wins across channels: a stable release newer than the dev replaces it.
        assert_eq!(newer_releases("1.1.0-dev.10", vec![release("v1.1.0", false, false)], Channel::Dev)[0].version, "1.1.0");
    }

    #[test]
    fn switching_to_a_more_stable_channel_never_downgrades_silently() {
        let v = |s: &str| parse_version(s).unwrap();
        let verified = vec![(v("1.0.0"), Channel::Stable, 1), (v("1.0.1"), Channel::Stable, datadir::DATA_SCHEMA), (v("1.1.0-dev.3"), Channel::Dev, 1)];
        let dev = v("1.1.0-dev.3");
        // On the dev build, now following stable: nothing is offered as an update. The newest stable is only an explicit choice.
        assert_eq!(plan(&dev, Channel::Stable, &verified), Offer::Downgrade(1));
        // Still following Dev: up to date, nothing older is named.
        assert_eq!(plan(&dev, Channel::Dev, &verified), Offer::Nothing);
        // A stable release that can't read this computer's data is not offered at all.
        let old_data = vec![(v("1.0.1"), Channel::Stable, 0)];
        assert_eq!(plan(&dev, Channel::Stable, &old_data), Offer::DowngradeBlocked(0));
        // Once stable has a newer version, it is an ordinary update.
        let newer = vec![(v("1.0.1"), Channel::Stable, 1), (v("1.1.0"), Channel::Stable, 1)];
        assert_eq!(plan(&dev, Channel::Stable, &newer), Offer::Update(vec![1]));
        // A stable build following stable never sees older releases.
        assert_eq!(plan(&v("1.0.1"), Channel::Stable, &verified), Offer::Nothing);
    }

    #[test]
    fn installs_rerun_the_full_eligibility_rule() {
        let v = |s: &str| parse_version(s).unwrap();
        let schema = datadir::DATA_SCHEMA;
        let dev = v("1.1.0-dev.3");
        // A newer release from a followed channel.
        assert!(eligible(&dev, Channel::Dev, &v("1.1.0-dev.4"), Channel::Dev, 1, false, false).is_ok());
        assert!(eligible(&dev, Channel::Stable, &v("1.1.0"), Channel::Stable, 1, false, false).is_ok());
        // Not from a channel that is no longer followed.
        assert!(eligible(&dev, Channel::Stable, &v("1.1.0-dev.4"), Channel::Dev, 1, false, false).is_err());
        // Not the running version.
        assert!(eligible(&dev, Channel::Dev, &dev, Channel::Dev, schema, true, true).is_err());
        // An older release: only when asked for, offered by the check, readable, and after leaving this build's channel.
        let old = v("1.0.1");
        assert!(eligible(&dev, Channel::Stable, &old, Channel::Stable, schema, true, true).is_ok());
        assert!(eligible(&dev, Channel::Stable, &old, Channel::Stable, schema, false, true).is_err(), "not asked for");
        assert!(eligible(&dev, Channel::Stable, &old, Channel::Stable, schema, true, false).is_err(), "not the offered downgrade");
        assert!(eligible(&dev, Channel::Stable, &old, Channel::Stable, schema - 1, true, true).is_err(), "can't read the data");
        // Back on dev (the selection changed after the offer): the installed channel is followed again, so no downgrade.
        let err = eligible(&dev, Channel::Dev, &old, Channel::Stable, schema, true, true).unwrap_err();
        assert!(err.contains("more stable channel"), "{err}");
    }

    #[test]
    fn offers_belong_to_one_check_and_one_channel() {
        let mut offers = Offers { started: 3, current: 3, channel: Some(Channel::Stable), installers: Vec::new(), downgrade: Some("1.0.1".into()) };
        offers.withdraw();
        assert_eq!((offers.channel, offers.downgrade.as_deref(), offers.installers.len()), (None, None, 0), "a channel change withdraws every offer");
        assert_eq!((offers.started, offers.current), (3, 3), "check numbers keep counting");
    }

    #[test]
    fn tags_are_canonical_versions() {
        assert!(release_version("v1.2.3").is_some() && release_version("v1.2.3-dev.4").is_some());
        for bad in ["v01.2.3", "v1.02.3", "v1.2.3-dev.01", "v1000000000.0.0", "v1.2.3-"] {
            assert!(release_version(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn driver_install_requests_are_refused_and_only_the_installer_has_the_package() {
        assert!(obsolete_install_request(["--install-virtual-display".into(), "folder".into()].into_iter()));
        assert!(!obsolete_install_request([MINIMIZED_ARG.into()].into_iter()));
        // The driver goes in with the installer's resources, which installer-vdd.ps1 hashes before use.
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert!(config["bundle"]["resources"].is_null());
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.installer.conf.json")).unwrap();
        for path in config["bundle"]["resources"].as_object().unwrap().keys() {
            assert!(!path.contains("virtual-display-driver"));
        }
    }

    #[test]
    fn local_edits_require_a_stopped_host() {
        let mut link = bridge::LinkState::default();
        assert!(check_local_edit(Some(link.clone())).is_ok());
        link.connected = true;
        assert!(check_local_edit(Some(link.clone())).is_ok());
        link.running = true;
        assert!(check_local_edit(Some(link)).is_err());
    }

    #[test]
    fn identity_ignores_old_or_invalid_edits() {
        let current = Device { name: "Local".into(), kind: "vm".into(), synced: false, changed_at: 2 };
        let mut data = serde_json::json!({"name":"Desk","type":"desktop","changedAt":1});
        assert!(accepted_identity(&current, &data).is_none());
        data["changedAt"] = 3.into();
        let next = accepted_identity(&current, &data).unwrap();
        assert!(next.synced && next.name == "Desk" && next.kind == "desktop");
        data["type"] = "invalid".into();
        assert!(accepted_identity(&current, &data).is_none());
    }

    #[test]
    fn lock_shortcuts_require_a_modifier() {
        assert!(shortcut(None).unwrap().is_none());
        assert!(shortcut(Some("Ctrl+Alt+Shift+L")).unwrap().is_some());
        assert!(shortcut(Some("L")).is_err());
        assert!(shortcut(Some("Ctrl+NoSuchKey")).is_err());
    }

    /// Reads a real repository's releases. `cargo test -- --ignored` with network access.
    #[test]
    #[ignore]
    fn reads_github_releases() {
        let repo = std::env::var("REMOTE_UPDATE_TEST_REPO").unwrap_or_else(|_| "tauri-apps/tauri".into());
        let list = tauri::async_runtime::block_on(fetch_releases(&repo, None)).expect("GitHub releases");
        assert!(!list.is_empty());
    }
}
