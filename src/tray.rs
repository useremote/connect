//! The notification area icon and its menu, Windows notifications, and the one running copy of Remote.
//!
//! The icon's tooltip says what Remote is doing, so a stream is visible even with the window closed. The menu holds
//! Start or Stop, and Force Quit.
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};

use tray_icon::{
    MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

/// Lives on the window's thread, which runs the message loop the icon needs (shell.rs).
pub struct Tray {
    icon: TrayIcon,
    /// Start or Stop, and what it does now.
    power: MenuItem,
    does: Cell<Power>,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}
static PRESENT: AtomicBool = AtomicBool::new(false);

/// Whether the icon is there to come back from, so closing the window may hide it.
pub fn present() -> bool {
    PRESENT.load(Ordering::SeqCst)
}

/// What the menu's first entry does.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Power {
    Stop,
    Start,
    /// Start can't work now, or asks first: the window says why and what to do.
    #[default]
    Open,
}

impl Power {
    fn label(self) -> &'static str {
        if self == Power::Stop { "Stop" } else { "Start" }
    }

    /// While someone connected has limited access, only Stop works: it takes access away and shows nothing.
    fn runs(self, restricted: bool) -> bool {
        self == Power::Stop || !restricted
    }
}

/// The facts the icon shows. The icon changes only when they do.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Shown {
    /// People may connect: Start was chosen, not Stop.
    pub allowed: bool,
    pub held: bool,
    pub paired: bool,
    pub connected: bool,
    /// The last try to reach the dashboard failed, and no new one runs yet.
    pub unreachable: bool,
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
        // The same words as the window's status (view.rs `state`).
        if self.held {
            return "Stopped".into();
        }
        if !self.paired {
            return "Not paired".into();
        }
        if !self.allowed {
            return "Stopped".into();
        }
        if !self.connected {
            return if self.unreachable { "Not reachable" } else { "Connecting" }.into();
        }
        match (self.running, self.ask_first) {
            (true, true) => "Running, asks before each connection".into(),
            (true, false) => "Running".into(),
            (false, _) => "Stopped".into(),
        }
    }

    /// The menu's first entry, as the button in the window has it (view.rs `power`). Someone who is here can always be
    /// stopped, also after the dashboard is lost.
    pub fn power(&self) -> Power {
        let here = self.streaming || self.terminal.is_some() || self.asking;
        if self.held {
            Power::Start
        } else if !self.paired {
            Power::Open
        } else if self.allowed && (self.connected || here) {
            Power::Stop
        } else if !self.connected {
            Power::Open
        } else {
            Power::Start
        }
    }

    /// Windows cuts tooltips at 127 characters.
    pub fn tooltip(&self) -> String {
        let text = format!("{}: {}", crate::channel::display_name(), self.line());
        if text.chars().count() <= 127 { text } else { text.chars().take(126).chain(['…']).collect() }
    }
}

/// The whole menu, and its Start or Stop entry.
fn menu() -> Result<(Menu, MenuItem), String> {
    let power = MenuItem::with_id("power", Power::default().label(), true, None);
    let force_quit = MenuItem::with_id("force-quit", "Force Quit", true, None);
    let menu = Menu::with_items(&[&power, &force_quit]).map_err(|e| e.to_string())?;
    Ok((menu, power))
}

/// Start or Stop was chosen. Off the window's thread, which the change waits for.
fn press(power: Power) {
    if !power.runs(restricted()) {
        return;
    }
    if power == Power::Open {
        return crate::shell::show_main();
    }
    std::thread::spawn(move || crate::tray_power(power));
}

/// Adds the icon. Call on the window's thread, before its loop starts.
pub fn build() -> Result<(), String> {
    let (menu, power) = menu()?;
    // Both handlers run on the window's thread, from its message loop.
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(|event: MenuEvent| match event.id().as_ref() {
        // Force quit is never gated: a stream with limited access hides and protects the window, and that is
        // exactly when the person at this computer most needs a way out.
        "force-quit" => force_quit_now(),
        "power" => press(TRAY.with(|t| t.borrow().as_ref().map(|t| t.does.get()).unwrap_or_default())),
        _ => {}
    })));
    TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            if !restricted() { crate::shell::show_main(); }
        }
    }));
    let mut builder = TrayIconBuilder::new()
        .with_id("main")
        .with_tooltip(crate::channel::display_name())
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);
    if let Some(icon) = icon() {
        builder = builder.with_icon(icon);
    }
    let icon = builder.build().map_err(|e| e.to_string())?;
    TRAY.with(|t| *t.borrow_mut() = Some(Tray { icon, power, does: Cell::default() }));
    PRESENT.store(true, Ordering::SeqCst);
    Ok(())
}

/// The executable's icon (app.rc), at the size Windows draws in the notification area.
#[cfg(windows)]
fn icon() -> Option<tray_icon::Icon> {
    tray_icon::Icon::from_resource(1, None).ok()
}

#[cfg(not(windows))]
fn icon() -> Option<tray_icon::Icon> {
    None
}

/// Shows these facts on the icon, from any thread.
pub fn show(shown: &Shown) {
    let shown = shown.clone();
    crate::shell::on_main(move || TRAY.with(|t| {
        if let Some(tray) = t.borrow().as_ref() {
            tray.does.set(shown.power());
            tray.power.set_text(shown.power().label());
            let _ = tray.icon.set_tooltip(Some(shown.tooltip()));
        }
    }));
}

#[cfg(windows)]
static ENGINE_JOB: std::sync::Mutex<Option<std::os::windows::io::OwnedHandle>> =
    std::sync::Mutex::new(None);

/// Keep engine processes reachable for Force Quit, including while a stream is winding down.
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

/// Keeps this window out of screen capture, so a viewer with limited access never sees it.
#[cfg(windows)]
fn protect(hwnd: isize, protected: bool) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };
    if hwnd == 0 { return Ok(()); }
    let affinity = if protected { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    // SAFETY: the HWND belongs to this process and the call runs on the window thread.
    if unsafe { SetWindowDisplayAffinity(hwnd as _, affinity) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

#[cfg(not(windows))]
fn protect(_: isize, _: bool) -> Result<(), String> {
    Ok(())
}

/// Runs on the window's thread.
fn set_window_privacy(active: bool) -> Result<(), String> {
    protect(crate::shell::hwnd(), active)?;
    RESTRICTED.store(active, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

/// Owned by the bridge until capture ends, including early returns on disconnect.
#[derive(Default)]
pub struct Privacy {
    active: bool,
}

impl Privacy {
    pub async fn apply(&mut self, access: &str) -> Result<(), String> {
        let active = access != "full";
        if !active && !self.active { return Ok(()); }
        // Keep cleanup armed if a transition fails or the bridge is cancelled during it.
        self.active = true;
        let (send, recv) = tokio::sync::oneshot::channel();
        if !crate::shell::on_main(move || { let _ = send.send(set_window_privacy(active)); }) {
            // No window: nothing to protect, and nothing in the tray menu to gate.
            RESTRICTED.store(active, std::sync::atomic::Ordering::SeqCst);
            self.active = active;
            return Ok(());
        }
        recv.await.map_err(|e| e.to_string())??;
        self.active = active;
        Ok(())
    }

    fn restore(&mut self) {
        if !std::mem::take(&mut self.active) { return; }
        if !crate::shell::on_main(|| { let _ = set_window_privacy(false); }) {
            RESTRICTED.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl Drop for Privacy {
    fn drop(&mut self) { self.restore(); }
}

/// A Windows notification: a title, and a line under it unless that is empty. Shown under the installer's Start Menu
/// shortcut, which carries the app id; a copy run without the installer may not show it. Never blocks the caller, and
/// failing to show is not an error.
pub fn notify(title: String, body: String) {
    let id = crate::APP_ID;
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

fn toast_xml(title: &str, body: &str) -> String {
    let lines: String = [title, body].iter().filter(|t| !t.is_empty()).map(|t| format!("<text>{}</text>", escape(t))).collect();
    format!("<toast><visual><binding template=\"ToastGeneric\">{lines}</binding></visual></toast>")
}

#[cfg(windows)]
fn toast(id: &str, title: &str, body: &str) -> windows::core::Result<()> {
    use windows::{
        Data::Xml::Dom::XmlDocument,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
        core::HSTRING,
    };
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(toast_xml(title, body)))?;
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
        Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
    };
    let name = remote_connect_cli::instance();
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated name and default security. The handle stays open for the life of the process.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr()) };
    if event.is_null() {
        // A copy running as administrator owns the name, and this one may not ask it to show its window.
        // Anything else can't be told: run rather than refuse to start.
        return unsafe { GetLastError() } != ERROR_ACCESS_DENIED;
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
        crate::shell::show_main();
    });
    true
}

#[cfg(not(windows))]
pub fn claim_instance(_: bool, _: Option<&str>) -> bool {
    true
}

/// The argument of a copy that takes the place of a running one (main.rs `restart_app`), before that one's process id.
const AFTER_ARG: &str = "--after";

/// Starts the program at `exe` once this process has ended.
pub fn successor(exe: &std::path::Path) -> std::process::Command {
    let mut next = std::process::Command::new(exe);
    next.arg(AFTER_ARG).arg(std::process::id().to_string());
    next
}

/// Lets the copy these arguments name end first, so this one doesn't find its name taken and leave.
pub fn wait_for_predecessor(args: impl IntoIterator<Item = String>) {
    if let Some(pid) = predecessor(args) {
        ended(pid, std::time::Duration::from_secs(30));
    }
}

fn predecessor(args: impl IntoIterator<Item = String>) -> Option<u32> {
    let mut args = args.into_iter();
    args.find(|a| a == AFTER_ARG)?;
    args.next()?.parse().ok()
}

/// Waits until the process ends, or as long as `limit`. False when it still runs then.
#[cfg(windows)]
fn ended(pid: u32, limit: std::time::Duration) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    // SAFETY: the handle is checked, only waited on, and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return true;
        }
        let waited = WaitForSingleObject(process, limit.as_millis() as u32);
        CloseHandle(process);
        waited == WAIT_OBJECT_0
    }
}

#[cfg(not(windows))]
fn ended(_: u32, _: std::time::Duration) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_puts_viewers_first() {
        let mut s = Shown { allowed: true, paired: true, connected: true, running: true, ..Default::default() };
        assert_eq!(s.line(), "Running");
        // Without anyone here it is the window's word.
        for (held, allowed, connected, unreachable, line) in [
            (true, true, false, false, "Stopped"),
            (false, false, false, true, "Stopped"),
            (false, true, false, false, "Connecting"),
            (false, true, false, true, "Not reachable"),
        ] {
            assert_eq!(Shown { held, allowed, connected, unreachable, ..s.clone() }.line(), line);
        }
        s.streaming = true;
        s.viewer = Some("Sam".into());
        assert_eq!(s.line(), "Sam is viewing this computer");
        s.watching = vec!["Ada".into()];
        assert_eq!(s.line(), "Sam and 1 other are viewing this computer");
        s.watching.push("Bo".into());
        assert_eq!(s.line(), "Sam and 2 others are viewing this computer");
        assert_eq!(Shown::default().line(), "Not paired");
        let terminal = Shown { paired: true, connected: true, streaming: true, viewer: Some("Sam".into()), terminal: Some("Owner".into()), ..Default::default() };
        assert_eq!(terminal.line(), "Owner has a terminal open here", "a terminal is said before a stream");
        let long = Shown { streaming: true, viewer: Some("x".repeat(300)), ..Default::default() };
        assert_eq!(long.tooltip().chars().count(), 127);
    }

    #[test]
    fn the_menu_is_start_or_stop_and_force_quit() {
        let (menu, power) = menu().unwrap();
        let labels: Vec<String> = menu.items().iter().map(|i| i.as_menuitem().expect("only plain entries").text()).collect();
        assert_eq!(labels, ["Start", "Force Quit"]);
        power.set_text(Power::Stop.label());
        assert_eq!(menu.items()[0].as_menuitem().unwrap().text(), "Stop");
    }

    #[test]
    fn start_and_stop_follow_the_window() {
        let ready = Shown { allowed: true, paired: true, connected: true, running: true, ..Default::default() };
        let entry = |change: fn(&mut Shown)| {
            let mut s = ready.clone();
            change(&mut s);
            (s.power().label(), s.power())
        };
        assert_eq!(entry(|_| {}), ("Stop", Power::Stop));
        assert_eq!(entry(|s| s.streaming = true), ("Stop", Power::Stop));
        assert_eq!(entry(|s| s.allowed = false), ("Start", Power::Start));
        assert_eq!(entry(|s| s.held = true), ("Start", Power::Start));
        assert_eq!(entry(|s| s.paired = false), ("Start", Power::Open));
        assert_eq!(entry(|s| s.connected = false), ("Start", Power::Open));
        assert_eq!(entry(|s| { s.connected = false; s.streaming = true; }), ("Stop", Power::Stop));
        // Someone with limited access is connected.
        assert!(Power::Stop.runs(true));
        for power in [Power::Start, Power::Open] {
            assert!(!power.runs(true) && power.runs(false), "{power:?}");
        }
    }

    #[test]
    fn notification_text_is_escaped() {
        assert_eq!(escape("<b>&\"Sam's\"\n"), "&lt;b&gt;&amp;&quot;Sam&apos;s&quot;");
        assert_eq!(toast_xml("Viewing ended", "").matches("<text>").count(), 1, "no empty line");
        assert!(toast_xml("Sam connected", "They can only watch.").contains("<text>Sam connected</text><text>They can only watch.</text>"));
    }

    #[test]
    fn a_new_copy_waits_for_the_one_it_replaces() {
        let next = successor(std::path::Path::new("Remote.exe"));
        let args: Vec<String> = next.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(predecessor(args), Some(std::process::id()));
        for args in [vec![], vec!["--minimized"], vec!["--after"], vec!["--after", "me"]] {
            assert_eq!(predecessor(args.iter().map(|a| a.to_string())), None, "{args:?}");
        }
        // Real processes: this one still runs, and one that ended.
        let short = std::time::Duration::from_millis(50);
        assert!(!ended(std::process::id(), short) || cfg!(not(windows)));
        #[cfg(windows)]
        {
            let mut other = std::process::Command::new("cmd").args(["/C", "exit"]).spawn().unwrap();
            assert!(ended(other.id(), std::time::Duration::from_secs(20)));
            other.wait().unwrap();
        }
    }
}
