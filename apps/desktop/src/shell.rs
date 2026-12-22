//! The window and the lock shortcut. The window is the Kumo view in view/, drawn natively by kumo-native: one winit
//! window on the main thread, whose message loop also serves the notification area icon (tray.rs) and the shortcut.
//! Commands from the view reach the host through [`Commands`], on threads of their own.
use std::{
    cell::RefCell,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc,
    },
};

use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use remote_host_view::{HostView, Msg};
use remote_ui::kumo_native::{
    ui::Effect,
    window::{self, Proxy, WindowConfig},
};
use serde_json::Value;

static PROXY: OnceLock<Proxy<Msg>> = OnceLock::new();
static HWND: AtomicIsize = AtomicIsize::new(0);
static MAIN_THREAD: OnceLock<std::thread::ThreadId> = OnceLock::new();
// Keep a request made during startup until the view asks for it (take_settings_request).
static SETTINGS_REQUESTED: AtomicBool = AtomicBool::new(false);
static SETTINGS_TAB_ACTIVE: AtomicBool = AtomicBool::new(false);
static MAIN_VISIBLE: AtomicBool = AtomicBool::new(false);

thread_local! {
    static HOTKEYS: RefCell<Option<GlobalHotKeyManager>> = const { RefCell::new(None) };
}

/// Runs `f` on the window's thread. False when there is no window (yet, or any more).
pub fn on_main(f: impl FnOnce() + Send + 'static) -> bool {
    PROXY.get().is_some_and(|p| p.run(f))
}

/// Runs `f` on the window's thread and waits for it: at once when called there. None when there is no window.
fn on_main_wait<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    if MAIN_THREAD.get() == Some(&std::thread::current().id()) {
        return Some(f());
    }
    let (send, recv) = mpsc::channel();
    if !on_main(move || { let _ = send.send(f()); }) {
        return None;
    }
    recv.recv().ok()
}

/// The window's handle, for owner windows and capture protection. 0 until the window exists.
pub fn hwnd() -> isize {
    HWND.load(Ordering::SeqCst)
}

pub fn show_main() {
    if let Some(p) = PROXY.get() {
        MAIN_VISIBLE.store(true, Ordering::SeqCst);
        p.effect(Effect::Show);
        // Nothing was sent to it while it was hidden.
        p.send(Msg::Changed);
    }
}

/// Something the window shows changed, so it reads it again. Nothing while it is hidden.
pub fn status_changed() {
    if let Some(p) = PROXY.get().filter(|_| MAIN_VISIBLE.load(Ordering::SeqCst)) {
        p.send(Msg::Changed);
    }
}

pub fn show_settings() {
    show_main();
    SETTINGS_REQUESTED.store(true, Ordering::SeqCst);
    if let Some(p) = PROXY.get() {
        p.send(Msg::SettingsRequested);
    }
}

/// Flashes the taskbar button. `critical` keeps it flashing until the window is used.
pub fn attention(critical: bool) {
    if let Some(p) = PROXY.get() {
        p.effect(Effect::Attention(critical));
    }
}

/// Closes the window and ends the app (an update's installer needs it closed).
pub fn exit() {
    crate::QUITTING.store(true, Ordering::SeqCst);
    if let Some(p) = PROXY.get() {
        p.effect(Effect::Exit);
    }
}

pub fn set_settings_tab_active(active: bool) {
    SETTINGS_TAB_ACTIVE.store(active, Ordering::SeqCst);
}

pub fn settings_tab_visible() -> bool {
    MAIN_VISIBLE.load(Ordering::SeqCst) && SETTINGS_TAB_ACTIVE.load(Ordering::SeqCst)
}

pub fn take_settings_request() -> bool {
    SETTINGS_REQUESTED.swap(false, Ordering::SeqCst)
}

/// A lock shortcut as saved, such as "Ctrl+Alt+L". None when unset; an error when it can't be used.
pub fn shortcut(value: Option<&str>) -> Result<Option<HotKey>, String> {
    let Some(value) = value.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
    let key = value.parse::<HotKey>().map_err(|_| "Invalid keyboard shortcut.")?;
    if key.mods.is_empty() { return Err("Include a modifier such as Ctrl or Alt.".into()); }
    Ok(Some(key))
}

/// Swaps the registered lock shortcut from `old` to `next`. Windows ties a shortcut to the thread that registered it,
/// so this runs on the window's thread.
pub fn register_shortcut(old: Option<HotKey>, next: Option<HotKey>) -> Result<(), String> {
    if old == next { return Ok(()); }
    on_main_wait(move || HOTKEYS.with(|h| {
        let h = h.borrow();
        let Some(keys) = h.as_ref() else { return Err("Shortcuts aren't available.".to_string()) };
        if let Some(key) = next {
            keys.register(key).map_err(|e| format!("Shortcut unavailable: {e}"))?;
        }
        if let Some(key) = old {
            let _ = keys.unregister(key);
        }
        Ok(())
    })).unwrap_or(Err("Shortcuts aren't available.".into()))
}

/// The view's way to the host: each command by name, with its arguments as the view sends them.
struct Commands;

impl remote_host_view::Host for Commands {
    fn invoke(&self, cmd: &str, args: Value) -> Result<Value, String> {
        let host = crate::host().ok_or("Remote Host is still starting.")?;
        crate::dispatch(host, cmd, args)
    }

    fn version(&self) -> String {
        crate::VERSION.into()
    }

    fn clock(&self) -> (u32, u32) {
        local_clock()
    }

    fn unix_time(&self) -> f64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64()
    }
}

#[cfg(windows)]
fn local_clock() -> (u32, u32) {
    // SAFETY: GetLocalTime fills the struct it is given.
    let now = unsafe {
        let mut now = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now);
        now
    };
    (now.wHour as u32, now.wMinute as u32)
}

#[cfg(not(windows))]
fn local_clock() -> (u32, u32) {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    (((s / 3600) % 24) as u32, ((s / 60) % 60) as u32)
}

/// Runs each command on a thread of its own and hands its result back to the window.
struct Threads;

impl remote_host_view::Spawn for Threads {
    fn spawn(&self, job: Box<dyn FnOnce() -> Msg + Send>) {
        std::thread::spawn(move || {
            let msg = job();
            if let Some(p) = PROXY.get() {
                p.send(msg);
            }
        });
    }
}

/// Closing hides the window to the notification area, where it can be quit, unless an update is quitting.
fn close(ctl: &mut remote_ui::kumo_native::ui::Ctl<Msg>) -> bool {
    let quitting = crate::QUITTING.load(Ordering::SeqCst);
    if !quitting && crate::virtual_display::changing() {
        return false;
    }
    if !quitting && crate::tray::present() {
        ctl.effect(Effect::Hide);
        MAIN_VISIBLE.store(false, Ordering::SeqCst);
        static TOLD: AtomicBool = AtomicBool::new(false);
        if !TOLD.swap(true, Ordering::SeqCst) {
            let name = crate::channel::display_name();
            crate::tray::notify(format!("{name} is still running"), format!("Open {name} from the notification area."));
        }
        return false;
    }
    true
}

/// The window's icon, from the same image as the executable's.
fn window_icon() -> Option<(Vec<u8>, u32, u32)> {
    let pixmap = remote_ui::kumo_native::tiny_skia::Pixmap::decode_png(include_bytes!("../icons/icon.png")).ok()?;
    let rgba = pixmap.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
    Some((rgba, pixmap.width(), pixmap.height()))
}

/// Starts the lock shortcut listener on this thread. The saved shortcut is registered here; a problem is returned.
pub fn start_shortcuts(saved: Option<&str>) -> Result<(), String> {
    let _ = MAIN_THREAD.set(std::thread::current().id());
    GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed && !crate::settings::locked() {
            crate::tray_lock();
        }
    }));
    let keys = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
    let key = shortcut(saved);
    let registered = key.clone().and_then(|key| key.map_or(Ok(()), |k| keys.register(k).map_err(|e| e.to_string())));
    HOTKEYS.with(|h| *h.borrow_mut() = Some(keys));
    registered
}

/// Opens the window, shown or hidden, and runs until it closes.
pub fn run(visible: bool, on_start: impl FnOnce() + 'static) -> Result<(), String> {
    let _ = MAIN_THREAD.set(std::thread::current().id());
    remote_ui::init();
    MAIN_VISIBLE.store(visible, Ordering::SeqCst);
    let config = WindowConfig {
        title: crate::channel::display_name().into(),
        size: (960.0, 680.0),
        min_size: (560.0, 420.0),
        visible,
        decorated: false,
        icon: window_icon(),
        app_id: Some(crate::APP_ID.into()),
        ..Default::default()
    };
    let view = HostView::new(Arc::new(Commands), Box::new(Threads)).on_close(close);
    let mut on_start = Some(on_start);
    window::run(config, view, move |proxy| {
        proxy.send(Msg::Start);
        let _ = PROXY.set(proxy);
        if let Some(f) = on_start.take() { f(); }
    }, |window| {
        HWND.store(handle(window), Ordering::SeqCst);
        crate::secure_desktop::watch_switches();
    })
}

#[cfg(windows)]
fn handle(window: &remote_ui::kumo_native::winit::window::Window) -> isize {
    use remote_ui::kumo_native::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

#[cfg(not(windows))]
fn handle(_: &remote_ui::kumo_native::winit::window::Window) -> isize {
    0
}
