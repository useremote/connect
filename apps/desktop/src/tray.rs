//! The notification area icon and its menu, Windows notifications, and the one running copy of Remote.
//!
//! The icon's tooltip says what Remote is doing, so a stream is visible even with the
//! window closed. Locking works from the menu; unlocking only in the window, where it asks first.
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{
    AppHandle, Emitter, Manager, Wry,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
};

pub struct Tray {
    icon: TrayIcon<Wry>,
    /// Shows whether this computer asks before each connection. Read only: the setting is in the window.
    ask_first: MenuItem<Wry>,
}

/// The facts the icon shows. Compared each second; the icon changes only when they do.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Shown {
    pub locked: bool,
    pub held: bool,
    pub paired: bool,
    pub connected: bool,
    pub running: bool,
    pub streaming: bool,
    pub viewer: Option<String>,
    /// Who else is watching the session (View only participants).
    pub watching: Vec<String>,
    /// Who has a terminal open here, if anyone.
    pub terminal: Option<String>,
    /// Asks before each connection (consent.rs).
    pub ask_first: bool,
    /// Someone waits for an answer to connect.
    pub asking: bool,
}

impl Shown {
    /// One line for the tooltip.
    pub fn line(&self) -> String {
        if self.locked {
            return "Emergency lock is on".into();
        }
        if self.asking { return "Someone is asking to connect".into(); }
        if let Some(who) = &self.terminal {
            return format!("{who} has a terminal open here");
        }
        if self.streaming {
            let who = self.viewer.clone().unwrap_or_else(|| "Someone".into());
            return match self.watching.len() {
                0 => format!("{who} is viewing this computer"),
                1 => format!("{who} and 1 other are viewing this computer"),
                n => format!("{who} and {n} others are viewing this computer"),
            };
        }
        if self.held {
            return "Disconnected on this computer".into();
        }
        if !self.paired {
            return "Not paired".into();
        }
        if !self.connected {
            return "Reconnecting to the dashboard".into();
        }
        match (self.running, self.ask_first) {
            (true, true) => "Ready, asks before each connection".into(),
            (true, false) => "Ready for viewers".into(),
            (false, _) => "Connected, not accepting viewers".into(),
        }
    }

    /// Windows cuts tooltips at 127 characters.
    pub fn tooltip(&self) -> String {
        let text = format!("{}: {}", crate::channel::display_name(), self.line());
        if text.chars().count() <= 127 { text } else { text.chars().take(126).chain(['…']).collect() }
    }
}

const ASK_ON: &str = "Asks before each connection";
const ASK_OFF: &str = "Connects without asking";

pub fn build(app: &AppHandle) -> tauri::Result<Tray> {
    let open = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", "Emergency lock", true, None::<&str>)?;
    let force_quit = MenuItem::with_id(app, "force-quit", format!("Force quit {}", crate::channel::display_name()), true, None::<&str>)?;
    let ask_first = MenuItem::with_id(app, "ask-first", ASK_OFF, false, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &settings, &ask_first, &lock, &force_quit])?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip(crate::channel::display_name())
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            // Force quit is never gated: a stream with limited access hides and protects the window, and that is
            // exactly when the person at this computer most needs a way out.
            "force-quit" => force_quit_now(),
            _ if restricted() => {}
            "open" => show_main(app),
            "settings" => { let _ = show_settings(app); }
            "lock" => crate::tray_lock(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let icon = builder.build(app)?;
    Ok(Tray { icon, ask_first })
}

impl Tray {
    pub fn show(&self, shown: &Shown) {
        let _ = self.ask_first.set_text(if shown.ask_first { ASK_ON } else { ASK_OFF });
        let _ = self.icon.set_tooltip(Some(shown.tooltip()));
    }
}

#[cfg(windows)]
static ENGINE_JOB: std::sync::Mutex<Option<std::os::windows::io::OwnedHandle>> =
    std::sync::Mutex::new(None);

/// Keep engine processes reachable for Force quit, including while a stream is winding down.
pub(crate) fn spawn_engine(
    command: &mut tokio::process::Command,
) -> std::io::Result<tokio::process::Child> {
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};

        let mut job = ENGINE_JOB.lock().unwrap_or_else(|e| e.into_inner());
        if job.is_none() {
            // SAFETY: null arguments request default security and an unnamed job.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            // The engines also end if this process dies any other way, such as Task Manager.
            // SAFETY: a zeroed limits block with only the kill flag set, for the job just created.
            unsafe {
                let mut limits: windows_sys::Win32::System::JobObjects::JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                windows_sys::Win32::System::JobObjects::SetInformationJobObject(
                    handle,
                    windows_sys::Win32::System::JobObjects::JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of::<windows_sys::Win32::System::JobObjects::JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
            }
            // SAFETY: CreateJobObjectW returned a new owned handle.
            *job = Some(unsafe { OwnedHandle::from_raw_handle(handle) });
        }
        let mut child = command.spawn()?;
        let job_handle = job.as_ref().unwrap().as_raw_handle();
        // SAFETY: the job and the newly spawned child own both handles during the call.
        if let Some(process) = child.raw_handle() {
            if unsafe { AssignProcessToJobObject(job_handle, process) } == 0 {
                let error = std::io::Error::last_os_error();
                let _ = child.start_kill();
                return Err(error);
            }
        }
        Ok(child)
    }
    #[cfg(not(windows))]
    command.spawn()
}

/// Ends the whole app now, like ending the task in Task Manager: the engines and capture processes first
/// (best effort), then the process itself with no cleanup that could keep it alive.
fn force_quit_now() -> ! {
    // If anything below blocks, this still ends the process.
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        hard_exit();
    });
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;

        // Held through exit so an engine cannot start after termination.
        let job = ENGINE_JOB.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = job.as_ref() {
            // SAFETY: the handle remains valid while the guard is held.
            unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
        }
        hard_exit()
    }
    #[cfg(not(windows))]
    hard_exit()
}

fn hard_exit() -> ! {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: the pseudo handle for this process; the call does not return.
        unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    }
    std::process::exit(0)
}

static RESTRICTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn restricted() -> bool {
    RESTRICTED.load(std::sync::atomic::Ordering::SeqCst)
}

#[cfg(windows)]
fn protect(window: &tauri::WebviewWindow, protected: bool) -> tauri::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };
    let hwnd = window.hwnd()?.0;
    let affinity = if protected { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    // The HWND belongs to this process and the call runs on the window thread.
    if unsafe { SetWindowDisplayAffinity(hwnd, affinity) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn protect(window: &tauri::WebviewWindow, protected: bool) -> tauri::Result<()> {
    window.set_content_protected(protected)
}

pub(crate) async fn on_window_thread(
    app: &AppHandle,
    apply: impl FnOnce() -> tauri::Result<()> + Send + 'static,
) -> tauri::Result<()> {
    let (send, recv) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || { let _ = send.send(apply()); })?;
    recv.await.map_err(std::io::Error::other)?
}

fn set_window_privacy(app: &AppHandle, active: bool) -> tauri::Result<()> {
    for window in app.webview_windows().into_values() {
        protect(&window, active)?;
    }
    RESTRICTED.store(active, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// Owned by the bridge until capture ends, including early returns on disconnect.
#[derive(Default)]
pub struct Privacy {
    active: bool,
}

impl Privacy {
    pub async fn apply(&mut self, access: &str) -> tauri::Result<()> {
        let active = access != "full";
        if !active && !self.active { return Ok(()); }
        let Some(app) = crate::APP.get() else { return Ok(()); };
        // Keep cleanup armed if a transition fails or the bridge is cancelled during it.
        self.active = true;
        on_window_thread(app, move || set_window_privacy(app, active)).await?;
        self.active = active;
        Ok(())
    }

    fn restore(&mut self) {
        if !std::mem::take(&mut self.active) { return; }
        if let Some(app) = crate::APP.get() {
            let _ = app.run_on_main_thread(move || { let _ = set_window_privacy(app, false); });
        }
    }
}

impl Drop for Privacy {
    fn drop(&mut self) { self.restore(); }
}

pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if show_main_window(&window).is_err() { return; }
        let _ = window.set_focus();
    }
}

// Keep a request made during startup until the webview has registered its listener.
static SETTINGS_REQUESTED: AtomicBool = AtomicBool::new(false);
static SETTINGS_TAB_ACTIVE: AtomicBool = AtomicBool::new(false);
static MAIN_VISIBLE: AtomicBool = AtomicBool::new(false);

pub fn set_settings_tab_active(active: bool) {
    SETTINGS_TAB_ACTIVE.store(active, Ordering::SeqCst);
}

pub fn settings_tab_visible() -> bool {
    MAIN_VISIBLE.load(Ordering::SeqCst) && SETTINGS_TAB_ACTIVE.load(Ordering::SeqCst)
}

pub fn take_settings_request() -> bool {
    SETTINGS_REQUESTED.swap(false, Ordering::SeqCst)
}

pub fn show_settings(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window("main") else {
        return Err(std::io::Error::other("Remote Host window is unavailable").into());
    };
    show_main_window(&window)?;
    window.set_focus()?;
    SETTINGS_REQUESTED.store(true, Ordering::SeqCst);
    window.emit_to(window.label(), "show-settings", ())
}

pub fn show_main_window(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    #[cfg(windows)]
    cloak(window, false)?;
    window.show()?;
    window.unminimize()?;
    #[cfg(windows)]
    AsRef::<tauri::Webview>::as_ref(window).show()?;
    MAIN_VISIBLE.store(true, Ordering::SeqCst);
    Ok(())
}

pub fn hide_main(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    // Tauri's window hide only hides the parent HWND. Hide the WebView2 child and
    // controller first so its compositor surface is withdrawn even on a cloaked window.
    #[cfg(windows)]
    let webview = AsRef::<tauri::Webview>::as_ref(window).hide();
    window.hide()?;
    MAIN_VISIBLE.store(false, Ordering::SeqCst);
    // DWM can keep drawing a hidden WebView2 window's last surface as a white, click-through rectangle,
    // which a stream then exposes or hides. Cloaking tells DWM to draw nothing for it until it is shown again.
    #[cfg(windows)]
    cloak(window, true)?;
    #[cfg(windows)]
    webview?;
    Ok(())
}

#[cfg(windows)]
fn cloak(window: &tauri::WebviewWindow, on: bool) -> tauri::Result<()> {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
    let hwnd = window.hwnd()?.0;
    let value: i32 = on.into();
    // SAFETY: the HWND belongs to this process and value outlives the call.
    let result = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_CLOAK as u32, (&raw const value).cast(), size_of::<i32>() as u32) };
    if result < 0 {
        return Err(std::io::Error::from_raw_os_error(result).into());
    }
    Ok(())
}

/// A Windows notification. Shown under the installer's Start Menu shortcut, which carries the app id; a copy run
/// without the installer may not show it. Never blocks the caller, and failing to show is not an error.
pub fn notify(app: &AppHandle, title: String, body: String) {
    let id = app.config().identifier.clone();
    std::thread::spawn(move || {
        #[cfg(windows)]
        let _ = toast(&id, &title, &body);
        #[cfg(not(windows))]
        let _ = (id, title, body);
    });
}

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            '\'' => "&apos;".into(),
            c => c.to_string(),
        })
        .collect()
}

#[cfg(windows)]
fn toast(id: &str, title: &str, body: &str) -> windows::core::Result<()> {
    use windows::{
        Data::Xml::Dom::XmlDocument,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
        core::HSTRING,
    };
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escape(title),
        escape(body)
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))?.Show(&toast)
}

/// One running copy per Windows user, whichever release channel it follows. A second launch asks the first to show
/// and focus its window (show_main) and exits, so the window hidden in the notification area is never doubled by a
/// copy that would take over the connection.
/// Returns false when another copy runs. Debug test runs (REMOTE_TEST_DIR) use their own name.
/// A `remote-host://` link from a second launch reaches the running copy through a small shared memory section next
/// to the event: a length and the link's UTF-8 bytes. `Local\` names are this session's, and a link only ever leads to
/// a confirmation in the window (main.rs receive_link), so whoever wrote it can't pair anything by it.
#[cfg(windows)]
struct LinkSlot(usize);

#[cfg(windows)]
impl LinkSlot {
    const SIZE: usize = 2048;

    fn open(name: &str) -> Option<Self> {
        use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, PAGE_READWRITE}};
        let wide: Vec<u16> = format!("{name}.link").encode_utf16().chain([0]).collect();
        // SAFETY: a pagefile-backed section of SIZE bytes with default security; the view stays mapped for the process.
        unsafe {
            let section = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, Self::SIZE as u32, wide.as_ptr());
            if section.is_null() {
                return None;
            }
            let view = MapViewOfFile(section, FILE_MAP_ALL_ACCESS, 0, 0, Self::SIZE);
            (!view.Value.is_null()).then(|| Self(view.Value as usize))
        }
    }

    fn write(&self, link: &str) {
        let bytes = link.as_bytes();
        if bytes.len() > Self::SIZE - 4 {
            return;
        }
        // SAFETY: the view is SIZE bytes; the length goes last so a reader never sees a partial link as whole.
        unsafe {
            let base = self.0 as *mut u8;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), base.add(4), bytes.len());
            std::ptr::write_volatile(base as *mut u32, bytes.len() as u32);
        }
    }

    fn take(&self) -> Option<String> {
        // SAFETY: as in write. The length is checked against the view before reading.
        unsafe {
            let base = self.0 as *mut u8;
            let len = std::ptr::read_volatile(base as *const u32) as usize;
            std::ptr::write_volatile(base as *mut u32, 0);
            (len > 0 && len <= Self::SIZE - 4).then(|| String::from_utf8_lossy(std::slice::from_raw_parts(base.add(4), len)).into_owned())
        }
    }
}

#[cfg(windows)]
pub fn claim_instance(minimized: bool, link: Option<&str>) -> bool {
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
    };
    let mut name = String::from("Local\\dev.remote.host.open");
    if cfg!(debug_assertions) {
        if let Some(dir) = std::env::var_os("REMOTE_TEST_DIR") {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            dir.hash(&mut hasher);
            name.push_str(&format!(".test.{:x}", hasher.finish()));
        }
    }
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated name and default security. The handle stays open for the life of the process.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr()) };
    if event.is_null() {
        return true; // Can't tell: run rather than refuse to start.
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if let (Some(link), Some(slot)) = (link, LinkSlot::open(&name)) {
            slot.write(link);
        }
        if !minimized || link.is_some() {
            // SAFETY: a valid event handle from CreateEventW.
            unsafe { SetEvent(event) };
        }
        return false;
    }
    let slot = LinkSlot::open(&name);
    let handle = event as usize;
    std::thread::spawn(move || loop {
        // SAFETY: the handle is never closed while the process runs.
        if unsafe { WaitForSingleObject(handle as _, INFINITE) } != 0 {
            return;
        }
        if let Some(link) = slot.as_ref().and_then(LinkSlot::take) {
            crate::receive_link(link);
        }
        if let Some(app) = crate::APP.get() {
            let app = app.clone();
            let _ = app.clone().run_on_main_thread(move || show_main(&app));
        }
    });
    true
}

#[cfg(not(windows))]
pub fn claim_instance(_: bool, _: Option<&str>) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_puts_the_lock_and_viewers_first() {
        let mut s = Shown { paired: true, connected: true, running: true, ..Default::default() };
        assert_eq!(s.line(), "Ready for viewers");
        s.streaming = true;
        s.viewer = Some("Sam".into());
        assert_eq!(s.line(), "Sam is viewing this computer");
        s.watching = vec!["Ada".into()];
        assert_eq!(s.line(), "Sam and 1 other are viewing this computer");
        s.watching.push("Bo".into());
        assert_eq!(s.line(), "Sam and 2 others are viewing this computer");
        s.locked = true;
        assert_eq!(s.line(), "Emergency lock is on");
        let held = Shown { held: true, paired: true, ..Default::default() };
        assert_eq!(held.line(), "Disconnected on this computer");
        assert_eq!(Shown::default().line(), "Not paired");
        let terminal = Shown { paired: true, connected: true, streaming: true, viewer: Some("Sam".into()), terminal: Some("Owner".into()), ..Default::default() };
        assert_eq!(terminal.line(), "Owner has a terminal open here", "a terminal is said before a stream");
        let long = Shown { streaming: true, viewer: Some("x".repeat(300)), ..Default::default() };
        assert_eq!(long.tooltip().chars().count(), 127);
    }

    #[test]
    fn notification_text_is_escaped() {
        assert_eq!(escape("<b>&\"Sam's\"\n"), "&lt;b&gt;&amp;&quot;Sam&apos;s&quot;");
    }
}
