#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Remote host app. The window is drawn by the Kumo frontend in `ui/`; this side owns state.
//!
mod bridge;
mod channel;
mod credstore;
mod platform;
mod policy;
mod power;
mod settings;
mod terminal;
mod tray;
mod transfer;
mod updates;
mod wake;
use bridge::{Bridge, Policy};
use settings::Settings;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

/// Windows startup passes this when Remote should start in the notification area without its window.
pub const MINIMIZED_ARG: &str = "--minimized";
/// Set once the app runs, for the tray menu and the second-launch signal.
pub static APP: OnceLock<AppHandle> = OnceLock::new();
/// Set by Quit and by an update, so closing the window then exits instead of hiding it.
static QUITTING: AtomicBool = AtomicBool::new(false);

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

/// The dashboard this computer pairs with. Saved as `connection.json` beside `device.json`.
/// The device credential is not here: Windows Credential Manager keeps it (credstore.rs).
#[derive(Clone, Serialize, Deserialize)]
struct Connection {
    origin: String,
}

struct Host {
    bridge: Mutex<Option<Arc<Bridge>>>,
    connection: Mutex<Option<Connection>>,
    device: Mutex<Device>,
    file: Option<PathBuf>,
    verified: Mutex<Vec<updates::Installer>>,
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
    settings: Settings,
    settings_problem: Option<String>,
    power_settings: power::LocalSettings,
    /// The owner's terminal: this computer's switch for it and the one open now.
    terminal: terminal::LocalSettings,
    /// This computer's network adapters and Windows' wake settings, as last read (wake.rs).
    wake: wake::LocalStatus,
}

/// A dashboard address set for one run (REMOTE_ORIGIN). It replaces the saved one and cannot be changed in the app.
fn fixed_origin() -> Option<String> {
    std::env::var("REMOTE_ORIGIN").ok().and_then(|o| normalize(&o).ok())
}

fn normalize(address: &str) -> Result<String, String> {
    bridge::endpoint(address, "/api/host")?;
    Ok(bridge::pin_loopback(address)?.origin().ascii_serialization())
}

pub(crate) fn engine_version() -> Option<String> {
    let marker = bridge::engine_path().ok()?.with_file_name("ENGINE_COMMIT.txt");
    let raw = fs::read_to_string(marker).ok()?;
    let commit = raw.trim();
    (commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit())).then(|| commit.to_owned())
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
        // Earlier versions kept a shared host key in connection.json and a device secret in
        // host.key. Neither is used now: drop them, keeping only the address.
        if let Some(dir) = file.as_ref().and_then(|f| f.parent()) {
            let _ = fs::remove_file(dir.join("host.key"));
        }
        let connection = fixed_origin().map(|origin| Connection { origin }).or_else(|| {
            let path = file.as_ref()?.with_file_name("connection.json");
            let raw = fs::read_to_string(&path).ok()?;
            let mut saved = serde_json::from_str::<Connection>(&raw).ok()?;
            let origin = normalize(&saved.origin).ok()?;
            if raw.contains("\"key\"") || origin != saved.origin {
                saved.origin = origin;
                let _ = fs::write(&path, serde_json::to_string_pretty(&saved).unwrap_or_default());
            }
            Some(saved)
        });
        let connection = connection.or_else(|| {
            let origin = normalize(option_env!("REMOTE_DEFAULT_DASHBOARD")?).ok()?;
            Some(Connection { origin })
        });
        // The lock is read before any bridge exists, so a locked computer never connects, even briefly.
        let dir = file.as_ref().and_then(|f| f.parent()).map(Path::to_path_buf);
        let locked = settings::load_lock(settings::lock_path(dir.as_deref()).as_deref());
        power::set_dir(dir.as_deref());
        terminal::set_dir(dir.as_deref());
        transfer::init(dir.as_deref());
        let (saved, problem) = Settings::load(Settings::path(dir.as_deref()).as_deref());
        wake::set_opt_in(saved.wake_others);
        let host = Host {
            bridge: Mutex::new(None),
            connection: Mutex::new(connection),
            device: Mutex::new(device),
            file,
            verified: Mutex::new(Vec::new()),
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

    /// A dashboard link is up or a stream runs: the window may be under a viewer's control.
    fn streaming(&self) -> bool {
        self.current().is_some_and(|bridge| {
            let state = bridge.state();
            state.running || state.connected
        })
    }

    fn policy(&self) -> Policy {
        let s = self.settings.lock().unwrap();
        Policy { allow: s.allow, share_health: s.share_health }
    }

    /// A bridge that keeps this computer's lock, disconnect and settings. Start automatically applies to it.
    fn new_bridge(&self, origin: &str) -> Result<Bridge, String> {
        let held = settings::locked() || self.paused.load(Ordering::SeqCst);
        Bridge::start(origin, self.policy(), held, self.settings.lock().unwrap().auto_engine)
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
        let saved = settings::engage(settings::lock_path(self.dir()).as_deref());
        if let Some(b) = self.current() {
            let _ = b.enable(false);
            b.hold(true);
        }
        saved
    }

    /// Removes the record first; only then does the link come back, unless Disconnect still holds it.
    fn unlock(&self) -> Result<(), String> {
        settings::release(settings::lock_path(self.dir()).as_deref())?;
        if !self.paused.load(Ordering::SeqCst) {
            if let Some(b) = self.current() {
                b.hold(false);
            }
        }
        Ok(())
    }

    fn status(&self) -> Status {
        let host = self.bridge.lock().unwrap();
        let dashboard = self.connection.lock().unwrap().as_ref().map(|c| c.origin.clone());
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
            dashboard,
            dashboard_fixed: fixed_origin().is_some(),
            locked: settings::locked(),
            held,
            startup_minimized: startup == Some(true),
            settings: *self.settings.lock().unwrap(),
            settings_problem: self.settings_problem.lock().unwrap().clone(),
            power_settings: power::local_settings(self.dir()),
            terminal: terminal::local_settings(self.dir()),
            wake: wake::local_status(),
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
async fn unpair(host: State<'_, Host>) -> Result<Status, String> {
    let bridge = host.bridge.lock().unwrap().clone().ok_or("This computer isn't paired.")?;
    bridge.unpair().await?;
    Ok(host.status())
}

/// Unpairs while the dashboard can't be reached: this computer forgets its credential and starts over with
/// the same dashboard address. The dashboard lists the device until it is removed there.
#[tauri::command]
fn forget_pairing(host: State<Host>) -> Result<Status, String> {
    let result = {
        let mut slot = host.bridge.lock().unwrap();
        let bridge = slot.clone().ok_or("This computer isn't paired.")?;
        let state = bridge.state();
        if !state.paired {
            return Err("This computer isn't paired.".into());
        }
        if state.connected {
            return Err("The dashboard is connected. Use Unpair so it removes this computer too.".into());
        }
        let result = bridge.forget();
        // Start a fresh bridge for the same dashboard: it finds no credential and waits to be paired.
        let origin = host.connection.lock().unwrap().as_ref().map(|c| c.origin.clone());
        *slot = origin.and_then(|o| host.new_bridge(&o).ok()).map(Arc::new);
        result
    };
    result?;
    Ok(host.status())
}

/// `minimized` defaults to the current choice, so turning startup on or off keeps it.
#[tauri::command]
fn set_startup(host: State<Host>, enabled: bool, minimized: Option<bool>) -> Result<Status, String> {
    let now = platform::startup_mode();
    let minimized = minimized.unwrap_or(now == Some(true));
    // Starting with Windows, or starting hidden, would let Remote come up unseen after a reboot: a viewer
    // driving this window must not choose that. Turning startup off or showing the window stays allowed.
    let wider = enabled && (now.is_none() || (minimized && now == Some(false)));
    if wider && host.streaming() {
        return Err("Disconnect from the dashboard before turning this on. You can still turn it off now.".into());
    }
    platform::set_startup(enabled, minimized)?;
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
fn save_settings(host: State<Host>, settings: Settings) -> Result<Status, String> {
    if host.streaming() && widens(&host.settings.lock().unwrap(), &settings) {
        return Err("Disconnect from the dashboard before allowing more. You can still turn things off now.".into());
    }
    settings.save(Settings::path(host.dir()).as_deref())?;
    *host.settings.lock().unwrap() = settings;
    wake::set_opt_in(settings.wake_others);
    *host.settings_problem.lock().unwrap() = None;
    if let Some(b) = host.current() {
        b.set_policy(host.policy());
    }
    Ok(host.status())
}

/// Whether `next` allows anything `now` doesn't. A viewer driving this computer's mouse could otherwise
/// widen its own limits from this window, so widening waits until no dashboard link is up.
fn widens(now: &Settings, next: &Settings) -> bool {
    let (a, b) = (&now.allow, &next.allow);
    let more = |was: bool, will: bool| will && !was;
    more(now.auto_engine, next.auto_engine)
        || more(now.share_health, next.share_health)
        // Fewer notifications means the person here learns less about who connects.
        || (now.notify_viewers && !next.notify_viewers)
        || more(a.input, b.input)
        || more(a.elevated, b.elevated)
        || more(a.displays, b.displays)
        || more(a.clipboard, b.clipboard)
        || more(a.files, b.files)
        || more(a.audio, b.audio)
        || more(now.wake_others, next.wake_others)
}

/// Grants one action from the local window after the dashboard session has closed.
#[tauri::command]
fn set_power_permission(host: State<Host>, action: String, enabled: bool) -> Result<Status, String> {
    let action = power::Action::parse(&action).ok_or("Unknown power action.")?;
    if enabled && host.streaming() {
        return Err("Disconnect from the dashboard before allowing a remote power action.".into());
    }
    power::save_permission(host.dir(), action, enabled)?;
    Ok(host.status())
}

/// Lets the dashboard's owner open a terminal here, or stops that. Allowing it waits until no dashboard link is
/// up; turning it off ends any open terminal at once.
#[tauri::command]
fn set_terminal_permission(host: State<Host>, enabled: bool) -> Result<Status, String> {
    if enabled && host.streaming() {
        return Err("Disconnect from the dashboard before allowing more. You can still turn things off now.".into());
    }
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
    let now = transfer::policy();
    let wider = (policy.clipboard_in && !now.clipboard_in)
        || (policy.clipboard_out && !now.clipboard_out)
        || (policy.files_in && !now.files_in)
        || (policy.files_out && !now.files_out);
    if wider && host.streaming() {
        return Err("Disconnect from the dashboard before allowing more. You can still turn things off now.".into());
    }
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

/// Quit from the window: the same as Quit Remote in the tray menu.
#[tauri::command]
fn quit_app(app: AppHandle) {
    quit(&app);
}

/// Ends any stream, then exits. The engine also stops when its input closes with this process.
pub fn quit(app: &AppHandle) {
    QUITTING.store(true, Ordering::SeqCst);
    if let Some(b) = app.try_state::<Host>().and_then(|h| h.current()) {
        let _ = b.enable(false);
    }
    app.exit(0);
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
            "shareHealth": set.share_health, "allow": set.allow },
        "streamAccess": s.link.access, "streamPermissions": s.link.permissions,
        "events": s.link.events,
    })
}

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

/// Shows a new one-time code. Entering it in the dashboard's Add device pairs this computer.
#[tauri::command]
async fn pair(host: State<'_, Host>) -> Result<Status, String> {
    if settings::locked() {
        return Err("The emergency lock is on. Unlock it before pairing.".into());
    }
    let bridge = host.bridge.lock().unwrap().clone().ok_or("Copy setup from the dashboard first.")?;
    let device = host.device.lock().unwrap().clone();
    bridge.pair(&device.name, &device.kind).await?;
    Ok(host.status())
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

/// The UI confirms the remote-setup: string and passes its decoded origin.
#[tauri::command]
fn set_dashboard(host: State<Host>, address: String) -> Result<Status, String> {
    if fixed_origin().is_some() {
        return Err("REMOTE_ORIGIN sets the dashboard for this session.".into());
    }
    let origin = normalize(&address)?;
    if reqwest::Url::parse(&address).ok().is_none_or(|u| u.origin().ascii_serialization() != address) {
        return Err("Copy a valid setup string from the dashboard.".into());
    }
    {
        let mut bridge = host.bridge.lock().unwrap();
        if bridge.as_ref().is_some_and(|b| b.state().paired) {
            return Err("Unpair this computer before changing dashboards.".into());
        }
        let next = host.new_bridge(&origin)?;
        host.save_connection(Connection { origin })?;
        *bridge = Some(Arc::new(next));
    }
    Ok(host.status())
}

// ---------- updates ----------
// Same rules as packages/shared/releases.ts in the dashboard: published, stable releases whose tag holds a
// version newer than this app's (tauri.conf.json), newest first.

/// The repository whose releases are checked. REMOTE_UPDATE_REPO overrides it.
const UPDATE_REPO: &str = "useremote/remote";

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
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseCheck {
    current: String,
    releases: Vec<Release>,
    installable: bool,
    blocked: Option<String>,
}

type Version = (u64, u64, u64, String);

/// Finds 1.2.3 (or 1.2.3-beta.1) anywhere in a tag, so v1.2.3 and remote-1.2.3 both work.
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

fn compare_versions(a: &Version, b: &Version) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)).then_with(|| match (a.3.is_empty(), b.3.is_empty()) {
        (true, true) => Equal,
        // A pre-release sorts before the release it leads up to.
        (true, false) => Greater,
        (false, true) => Less,
        (false, false) => a.3.cmp(&b.3),
    })
}

fn newer_releases(current: &str, list: Vec<GitHubRelease>) -> Vec<Release> {
    let Some(now) = parse_version(current) else { return Vec::new() };
    let mut found: Vec<(Version, GitHubRelease)> = list
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let v = parse_version(&r.tag_name)?;
            let plain = format!("{}.{}.{}", v.0, v.1, v.2);
            (v.3.is_empty() && r.tag_name.strip_prefix('v').unwrap_or(&r.tag_name) == plain).then_some((v, r))
        })
        .filter(|(v, _)| compare_versions(v, &now).is_gt())
        .collect();
    found.sort_by(|a, b| compare_versions(&b.0, &a.0));
    found
        .into_iter()
        .map(|(v, r)| Release {
            version: if v.3.is_empty() { format!("{}.{}.{}", v.0, v.1, v.2) } else { format!("{}.{}.{}-{}", v.0, v.1, v.2, v.3) },
            name: r.name.filter(|n| !n.trim().is_empty()).map(|n| n.trim().to_string()).unwrap_or_else(|| r.tag_name.clone()),
            notes: r.body.unwrap_or_default(),
            url: r.html_url,
            published_at: r.published_at.unwrap_or_default(),
        })
        .collect()
}

async fn fetch_releases(repo: &str, token: Option<&str>) -> Result<Vec<GitHubRelease>, String> {
    let client = reqwest::Client::builder()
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
            (404, false) => format!("The GitHub repository {repo} is private, so Remote can't read its releases. Set {setting} to a token that can read it."),
            (404, true) => format!("GitHub couldn't find {repo}, or the token in {setting} can't read it."),
            (401, _) => format!("GitHub didn't accept the token in {setting}."),
            (403 | 429, _) => "GitHub is limiting requests right now. Remote tries again in a few minutes.".into(),
            (code, _) => format!("GitHub answered {code} for {repo}."),
        });
    }
    response.json().await.map_err(|e| format!("GitHub's answer wasn't readable: {e}"))
}

#[tauri::command]
async fn check_update(app: AppHandle, host: State<'_, Host>) -> Result<ReleaseCheck, String> {
    if !channel::updates() {
        return Err(format!("{} takes no published updates. Install a newer {} build instead.", channel::name(), channel::name()));
    }
    let current = app.package_info().version.to_string();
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
    let key = option_env!("REMOTE_RELEASE_PUBLIC_KEY").filter(|s| !s.is_empty());
    if let Some(key) = key {
        for release in list.into_iter().filter(|r| !r.draft && !r.prerelease) {
            let Some(version) = parse_version(&release.tag_name) else { continue };
            let plain = format!("{}.{}.{}", version.0, version.1, version.2);
            if release.tag_name.strip_prefix('v').unwrap_or(&release.tag_name) != plain ||
                !parse_version(&current).is_some_and(|now| compare_versions(&version, &now).is_gt()) { continue; }
            if let Ok(installer) = updates::verify(&repo, &release, &plain, key, token.as_deref()).await {
                if installer.protocol != protocol {
                    incompatible = true;
                    continue;
                }
                installers.push(installer);
                valid.push(release);
            } else {
                rejected = true;
            }
        }
    }
    let releases = newer_releases(&current, valid);
    *host.verified.lock().unwrap() = installers;
    let blocked = if key.is_none() {
        Some("No release signing key is configured.".into())
    } else if releases.is_empty() && incompatible {
        Some(if dashboard.is_some() { "A newer Remote needs a different dashboard version. Update the dashboard first." }
            else { "A newer Remote needs a different dashboard version. Connect to the dashboard to check it." }.into())
    } else if releases.is_empty() && rejected {
        Some("A newer release could not be verified. Check the release signature and installer files.".into())
    } else { None };
    Ok(ReleaseCheck { current, installable: !releases.is_empty(), releases, blocked })
}

#[tauri::command]
async fn install_update(version: String, app: AppHandle, host: State<'_, Host>) -> Result<Status, String> {
    if !channel::updates() {
        return Err(format!("{} takes no published updates.", channel::name()));
    }
    let installer = host.verified.lock().unwrap().iter().find(|i| i.version == version)
        .cloned().ok_or("Check for a verified update first.")?;
    let token = std::env::var("REMOTE_UPDATE_TOKEN").or_else(|_| std::env::var("GITHUB_TOKEN")).ok();
    let (dir, file) = installer.download(token.as_deref()).await?;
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
    if !host.verified.lock().unwrap().iter().any(|i| i.page == url) {
        return Err("That isn't a release from the last update check.".into());
    }
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(&url).spawn().map_err(|e| format!("Couldn't open the browser: {e}"))?;
    Ok(())
}

/// What a viewer may do, said plainly for the notification.
fn access_words(access: Option<&str>) -> &'static str {
    match access {
        Some("full") => "They can use the keyboard and mouse, including in administrator windows.",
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
                    terminal: terminal::active().map(|t| t.owner),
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
                    // Always said, whatever the notification setting: a terminal can do anything this Windows user can.
                    let had_terminal = last.as_ref().is_some_and(|l| l.terminal.is_some());
                    if let (Some(who), false) = (&shown.terminal, had_terminal) {
                        tray::notify(&app, "Terminal opened from the dashboard".into(),
                            format!("{who} opened a terminal on this computer. It can do anything your Windows account can. End it in Remote."));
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

fn main() {
    let minimized = std::env::args().any(|a| a == MINIMIZED_ARG);
    if !tray::claim_instance(minimized) {
        return;
    }
    platform::mark_started();
    std::thread::spawn(updates::clean_stale);
    tauri::Builder::default()
        .setup(move |app| {
            let _ = APP.set(app.handle().clone());
            let dir = app.path().app_config_dir().ok();
            #[cfg(debug_assertions)]
            let dir = std::env::var_os("REMOTE_TEST_DIR").map(PathBuf::from).or(dir);
            let file = dir.map(|d| d.join("device.json"));
            app.manage(Host::load(file));
            // Without a tray icon there is nowhere to come back from, so the window always shows then.
            let tray = tray::build(app.handle()).ok();
            let has_tray = tray.is_some();
            if let Some(tray) = tray {
                app.manage(tray);
            }
            if let Some(window) = app.get_webview_window("main") {
                if !(minimized && has_tray) {
                    let _ = window.show();
                }
            }
            watch(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let keep = app.try_state::<Host>().is_some_and(|h| h.settings.lock().unwrap().keep_in_tray);
                if keep && !QUITTING.load(Ordering::SeqCst) && app.try_state::<tray::Tray>().is_some() {
                    api.prevent_close();
                    let _ = window.hide();
                    static TOLD: AtomicBool = AtomicBool::new(false);
                    if !TOLD.swap(true, Ordering::SeqCst) {
                        tray::notify(app, "Remote is still running".into(), "It stays in the notification area. Select Quit Remote there to exit.".into());
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![status, start, stop, pair, edit_device, set_dashboard,
            unpair, forget_pairing, set_startup, export_diagnostics, check_update, install_update, open_release,
            disconnect, reconnect, lock, unlock, save_settings, set_power_permission, set_terminal_permission, end_terminal, quit_app,
            transfer_status, set_transfer_policy, cancel_transfer, send_file])
        .run(tauri::generate_context!())
        .expect("Remote could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_exclude_private_fields() {
        let mut link = bridge::LinkState::default();
        link.code = Some("private-code".into());
        link.viewer = Some("private-viewer".into());
        link.problem = Some("private-problem".into());
        let status = Status {
            device: Device { name: "private-device".into(), kind: "desktop".into(), synced: false },
            system_name: "private-name".into(), stats: platform::Stats::default(), app_uptime: 0,
            startup: false, engine_version: None, link,
            dashboard: Some("https://private-host".into()), dashboard_fixed: false,
            locked: true, held: true, startup_minimized: true, settings: Settings::default(),
            settings_problem: Some("private-settings-problem".into()),
            power_settings: power::local_settings(None),
            terminal: terminal::local_settings(None),
            wake: wake::local_status(),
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
        assert_eq!(parse_version("v2.0.0-beta.1"), Some((2, 0, 0, "beta.1".into())));
        assert_eq!(parse_version("latest"), None);
        assert_eq!(parse_version("v1.2"), None);
    }

    #[test]
    fn orders_versions() {
        let v = |s: &str| parse_version(s).unwrap();
        assert!(compare_versions(&v("0.10.0"), &v("0.9.9")).is_gt());
        assert!(compare_versions(&v("1.0.0"), &v("1.0.0-rc.1")).is_gt());
        assert!(compare_versions(&v("1.0.0"), &v("1.0.0")).is_eq());
    }

    #[test]
    fn keeps_only_newer_stable_releases_newest_first() {
        let list = vec![
            release("v0.1.0", false, false),
            release("v0.3.0", false, false),
            release("v0.2.0", false, false),
            release("v0.4.0", true, false),
            release("v0.5.0-beta.1", false, true),
            release("nightly", false, false),
        ];
        let found = newer_releases("0.1.0", list);
        assert_eq!(found.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["0.3.0", "0.2.0"]);
        assert_eq!(found[0].name, "v0.3.0");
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
