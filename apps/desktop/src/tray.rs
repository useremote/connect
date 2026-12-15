//! The notification area icon and its menu, Windows notifications, and the one running copy of Remote.
//!
//! The icon's tooltip and first menu line always say what Remote is doing, so a stream is visible even with the
//! window closed. Locking works from the menu; unlocking only in the window, where it asks first.
use tauri::{
    AppHandle, Manager, Wry,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
};

pub struct Tray {
    icon: TrayIcon<Wry>,
    status: MenuItem<Wry>,
    disconnect: MenuItem<Wry>,
    lock: MenuItem<Wry>,
    end_terminal: MenuItem<Wry>,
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
    /// Who has a terminal open here, if anyone.
    pub terminal: Option<String>,
}

impl Shown {
    /// One line for the menu and the tooltip.
    pub fn line(&self) -> String {
        if self.locked {
            return "Emergency lock is on".into();
        }
        if let Some(who) = &self.terminal {
            return format!("{who} has a terminal open here");
        }
        if self.streaming {
            return match &self.viewer {
                Some(v) => format!("{v} is viewing this computer"),
                None => "Someone is viewing this computer".into(),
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
        if self.running { "Ready for viewers".into() } else { "Connected, not accepting viewers".into() }
    }

    /// Windows cuts tooltips at 127 characters.
    pub fn tooltip(&self) -> String {
        let text = format!("{}: {}", crate::channel::name(), self.line());
        if text.chars().count() <= 127 { text } else { text.chars().take(126).chain(['…']).collect() }
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<Tray> {
    let status = MenuItem::with_id(app, "status", "Starting", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", format!("Open {}", crate::channel::name()), true, None::<&str>)?;
    let disconnect = MenuItem::with_id(app, "disconnect", "Disconnect now", true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", "Emergency lock", true, None::<&str>)?;
    let end_terminal = MenuItem::with_id(app, "end-terminal", "End terminal", false, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", format!("Quit {}", crate::channel::name()), true, None::<&str>)?;
    let menu = Menu::with_items(app, &[
        &status,
        &PredefinedMenuItem::separator(app)?,
        &open,
        &disconnect,
        &end_terminal,
        &lock,
        &PredefinedMenuItem::separator(app)?,
        &quit,
    ])?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip(crate::channel::name())
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "disconnect" => crate::tray_disconnect(app),
            "lock" => crate::tray_lock(app),
            "end-terminal" => crate::tray_end_terminal(),
            "quit" => crate::quit(app),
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
    Ok(Tray { icon, status, disconnect, lock, end_terminal })
}

impl Tray {
    pub fn show(&self, shown: &Shown) {
        let _ = self.icon.set_tooltip(Some(shown.tooltip()));
        let _ = self.status.set_text(shown.line());
        let _ = self.disconnect.set_text(if shown.held { "Reconnect" } else { "Disconnect now" });
        let _ = self.disconnect.set_enabled(!shown.locked);
        let _ = self.lock.set_text(if shown.locked { "Open Remote to unlock" } else { "Emergency lock" });
        let _ = self.end_terminal.set_enabled(shown.terminal.is_some());
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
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

/// One running copy per Windows user. A second launch asks the first to show its window and exits, so the
/// window hidden in the notification area is never doubled by a copy that would take over the connection.
/// Returns false when another copy runs. Debug test runs (REMOTE_TEST_DIR) use their own name.
#[cfg(windows)]
pub fn claim_instance(minimized: bool) -> bool {
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
    };
    let mut name = format!("Local\\dev.remote.host{}.open", crate::channel::suffix());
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
        if !minimized {
            // SAFETY: a valid event handle from CreateEventW.
            unsafe { SetEvent(event) };
        }
        return false;
    }
    let handle = event as usize;
    std::thread::spawn(move || loop {
        // SAFETY: the handle is never closed while the process runs.
        if unsafe { WaitForSingleObject(handle as _, INFINITE) } != 0 {
            return;
        }
        if let Some(app) = crate::APP.get() {
            let app = app.clone();
            let _ = app.clone().run_on_main_thread(move || show_main(&app));
        }
    });
    true
}

#[cfg(not(windows))]
pub fn claim_instance(_: bool) -> bool {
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
