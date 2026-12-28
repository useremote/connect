//! Notices when Windows shows a screen of its own that remote input can't reach: a permission prompt (UAC), the lock
//! screen or another security screen.
//!
//! While a stream runs, the bridge looks at which desktop receives input: a few times a second, and at once when Windows
//! says it switched. At the first look that isn't the readable `Default` desktop it forwards no more input and releases
//! what the viewer held down. A second one in a row tells the dashboard why, since a switch in progress fails briefly.
//! Input goes on only when `Default` is back and the session isn't locked. Nothing here answers the prompt or unlocks.
//!
//! The reason is only what Windows confirms. This session is locked, or Windows' prompt program runs in it, or it is
//! "another security screen".
use std::{collections::BTreeSet, time::Duration};
use tokio::{sync::Notify, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Uac,
    Locked,
    Other,
}

impl Reason {
    /// As the dashboard protocol names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Uac => "uac",
            Self::Locked => "locked",
            Self::Other => "other",
        }
    }

    /// For the activity list and the log.
    pub fn event(self) -> &'static str {
        match self {
            Self::Uac => "remote input paused for a Windows permission prompt",
            Self::Locked => "remote input paused while the computer is locked",
            Self::Other => "remote input paused for a Windows security screen",
        }
    }

    /// Why a stream that ended meanwhile did.
    pub fn ended(self) -> &'static str {
        match self {
            Self::Uac => "The session ended while Windows was asking for permission on this computer. Answer the prompt here, then connect again.",
            Self::Locked => "The session ended because this computer was locked. Sign in here, then connect again.",
            Self::Other => "The session ended while Windows was showing a security screen. Close it here, then connect again.",
        }
    }
}

/// One look at the desktop that receives input now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Default,
    Secure(Reason),
}

pub trait Source: Send + Sync {
    fn look(&self) -> Look;

    /// Whether the computer is locked, without looking for any other reason.
    fn locked(&self) -> bool {
        self.look() == Look::Secure(Reason::Locked)
    }
}

const POLL: Duration = Duration::from_millis(300);
/// After a first look that isn't the default desktop, or a switch: the second look follows quickly.
const CONFIRM: Duration = Duration::from_millis(60);

/// Windows switched desktops (watch_switches), so the next look is due now.
static SWITCHED: Notify = Notify::const_new();

/// The state of one stream: what the desktop shows, and what the viewer holds down.
pub struct Watch<S> {
    source: S,
    shown: Option<Reason>,
    suspected: bool,
    /// The line that releases each key and button the viewer holds.
    held: BTreeSet<String>,
    next: Instant,
}

impl<S: Source> Watch<S> {
    pub fn new(source: S) -> Self {
        Self { source, shown: None, suspected: false, held: BTreeSet::new(), next: Instant::now() }
    }

    pub fn shown(&self) -> Option<Reason> {
        self.shown
    }

    /// Whether input must wait: from the first look that isn't the default desktop, before the reason is told.
    pub fn blocked(&self) -> bool {
        self.suspected || self.shown.is_some()
    }

    /// Whether the computer is locked at this moment, without counting as a look.
    pub fn locked(&self) -> bool {
        self.source.locked()
    }

    /// Whether what Windows shows at this moment is for the person at the computer only, without counting as a look: the
    /// lock screen or another security screen. A permission prompt isn't, also just after its program ended.
    pub fn private(&self) -> bool {
        if self.shown == Some(Reason::Uac) { return self.source.locked(); }
        matches!(self.source.look(), Look::Secure(Reason::Locked | Reason::Other))
    }

    /// Waits until the desktop should be looked at again.
    pub async fn due(&self) {
        tokio::select! {
            _ = tokio::time::sleep_until(self.next) => {}
            _ = SWITCHED.notified() => {}
        }
    }

    /// Looks once. Some when what the dashboard was last told changed: the reason, or None when input goes on.
    pub fn look(&mut self) -> Option<Option<Reason>> {
        let change = match self.source.look() {
            Look::Default => {
                self.suspected = false;
                self.shown.take().map(|_| None)
            }
            Look::Secure(reason) => match self.shown {
                // The prompt program or the lock may show up after the desktop did. Once confirmed, a reason stays
                // until another is, or the default desktop is back.
                Some(now) if reason != now && reason != Reason::Other => Some(Some(reason)),
                Some(_) => None,
                None if std::mem::replace(&mut self.suspected, true) => Some(Some(reason)),
                None => None,
            },
        };
        if let Some(Some(reason)) = change {
            self.suspected = false;
            self.shown = Some(reason);
        }
        self.next = Instant::now() + if self.suspected { CONFIRM } else { POLL };
        change
    }

    /// Remembers what an input line sent to the engine holds down.
    pub fn sent(&mut self, line: &str) {
        let Some((op, code)) = line.split_once(' ') else { return };
        match op {
            "down" => { self.held.insert(format!("up {code}")); }
            "press" => { self.held.insert(format!("release {code}")); }
            "up" | "release" => { self.held.remove(line); }
            _ => {}
        }
    }

    /// The lines that release everything held, sent when input pauses and again when it goes on.
    pub fn releases(&self) -> Vec<String> {
        self.held.iter().cloned().collect()
    }

    /// The releases reached the engine. Windows may have ignored them while its own screen was up, so they are
    /// forgotten only without one.
    pub fn released(&mut self) {
        if !self.blocked() { self.held.clear(); }
    }

    /// The engine is gone, which released everything. True when a secure screen was reported and no longer is.
    pub fn stream_ended(&mut self) -> bool {
        self.held.clear();
        self.suspected = false;
        self.next = Instant::now();
        self.shown.take().is_some()
    }
}

/// What a look that isn't the default desktop means, from what Windows confirms.
fn classify(session_locked: bool, prompt_running: bool) -> Reason {
    if session_locked { Reason::Locked } else if prompt_running { Reason::Uac } else { Reason::Other }
}

/// The real desktop.
pub struct Windows;

#[cfg(windows)]
impl Source for Windows {
    fn look(&self) -> Look {
        // Windows draws the clock of the lock screen on the ordinary desktop. Only the PIN or password is on its own.
        if system::default_desktop() && !system::session_locked() { Look::Default } else { Look::Secure(classify(system::session_locked(), system::prompt_running())) }
    }

    fn locked(&self) -> bool {
        system::session_locked()
    }
}

#[cfg(not(windows))]
impl Source for Windows {
    fn look(&self) -> Look {
        let _ = classify;
        Look::Default
    }
}

/// Asks Windows to report desktop switches. Call on the window's thread, whose message loop delivers them.
pub fn watch_switches() {
    #[cfg(windows)]
    system::watch_switches();
}

#[cfg(windows)]
mod system {
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
            RemoteDesktop::{ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx},
            StationsAndDesktops::{CloseDesktop, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME},
            Threading::GetCurrentProcessId,
        },
        UI::{Accessibility::{HWINEVENTHOOK, SetWinEventHook}, WindowsAndMessaging::{EVENT_SYSTEM_DESKTOPSWITCH, WINEVENT_OUTOFCONTEXT}},
    };

    fn text(units: &[u16]) -> String {
        String::from_utf16_lossy(&units[..units.iter().position(|&u| u == 0).unwrap_or(units.len())])
    }

    /// Whether the desktop receiving input can be opened and is named Default.
    pub fn default_desktop() -> bool {
        let mut name = [0u16; 64];
        // SAFETY: the desktop handle is checked and closed once, and the buffer's size is passed in bytes.
        unsafe {
            let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
            if desktop.is_null() { return false; }
            let mut needed = 0;
            let read = GetUserObjectInformationW(desktop, UOI_NAME, name.as_mut_ptr().cast(), size_of_val(&name) as u32, &mut needed) != 0;
            CloseDesktop(desktop);
            read && text(&name).eq_ignore_ascii_case("Default")
        }
    }

    /// Whether Windows says this session is locked. An answer it can't give counts as no.
    pub fn session_locked() -> bool {
        const LOCKED: i32 = 0; // WTS_SESSIONSTATE_LOCK
        let mut info = null_mut();
        let mut size = 0;
        // SAFETY: Windows allocates the answer, whose size is checked before it is read and which is freed once.
        unsafe {
            if WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut info, &mut size) == 0 || info.is_null() { return false; }
            let locked = size as usize >= size_of::<WTSINFOEXW>() && {
                let answer = info.cast::<WTSINFOEXW>().read_unaligned();
                answer.Level == 1 && answer.Data.WTSInfoExLevel1.SessionFlags == LOCKED
            };
            WTSFreeMemory(info.cast());
            locked
        }
    }

    /// Whether Windows' permission prompt (consent.exe) runs in this session.
    pub fn prompt_running() -> bool {
        // SAFETY: the snapshot handle is checked and closed once, and the entry carries its own size as Windows asks.
        unsafe {
            let mut mine = 0;
            if ProcessIdToSessionId(GetCurrentProcessId(), &mut mine) == 0 { return false; }
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE { return false; }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            let mut found = false;
            while more && !found {
                let mut session = 0;
                found = text(&entry.szExeFile).eq_ignore_ascii_case("consent.exe")
                    && ProcessIdToSessionId(entry.th32ProcessID, &mut session) != 0 && session == mine;
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            found
        }
    }

    unsafe extern "system" fn switched(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
        super::SWITCHED.notify_one();
    }

    pub fn watch_switches() {
        // SAFETY: an out-of-context hook with a static callback, delivered by the calling thread's message loop and
        // removed by Windows with the process.
        unsafe { SetWinEventHook(EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH, null_mut(), Some(switched), 0, 0, WINEVENT_OUTOFCONTEXT) };
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A desktop the test switches.
    #[derive(Clone)]
    pub struct Fake(pub Arc<Mutex<Look>>);

    impl Fake {
        pub fn new() -> Self { Self(Arc::new(Mutex::new(Look::Default))) }
        pub fn show(&self, look: Look) { *self.0.lock().unwrap() = look; }
    }

    impl Source for Fake {
        fn look(&self) -> Look { *self.0.lock().unwrap() }
    }

    fn watch() -> (Fake, Watch<Fake>) {
        let fake = Fake::new();
        (fake.clone(), Watch::new(fake))
    }

    #[tokio::test]
    async fn two_looks_in_a_row_pause_and_the_default_desktop_resumes() {
        let (desktop, mut watch) = watch();
        assert_eq!(watch.look(), None);
        // One failed look is a switch in progress.
        desktop.show(Look::Secure(Reason::Other));
        assert_eq!((watch.look(), watch.blocked()), (None, true), "input waits at once, before anything is told");
        desktop.show(Look::Default);
        assert_eq!((watch.look(), watch.blocked()), (None, false));
        desktop.show(Look::Secure(Reason::Uac));
        assert_eq!((watch.look(), watch.shown()), (None, None), "the count starts again");
        assert_eq!(watch.look(), Some(Some(Reason::Uac)));
        assert_eq!((watch.look(), watch.shown()), (None, Some(Reason::Uac)), "said once");
        desktop.show(Look::Default);
        assert_eq!((watch.look(), watch.shown()), (Some(None), None));
        assert_eq!(watch.look(), None);
    }

    #[tokio::test]
    async fn a_reason_changes_only_with_evidence() {
        let (desktop, mut watch) = watch();
        desktop.show(Look::Secure(Reason::Other));
        watch.look();
        assert_eq!(watch.look(), Some(Some(Reason::Other)));
        desktop.show(Look::Secure(Reason::Uac));
        assert_eq!(watch.look(), Some(Some(Reason::Uac)), "the prompt program started after the switch");
        desktop.show(Look::Secure(Reason::Other));
        assert_eq!(watch.look(), None, "and may be gone before the switch back");
        desktop.show(Look::Secure(Reason::Locked));
        assert_eq!(watch.look(), Some(Some(Reason::Locked)));
        assert_eq!(classify(true, true), Reason::Locked);
        assert_eq!(classify(false, true), Reason::Uac);
        assert_eq!(classify(false, false), Reason::Other, "no evidence, no claim");
    }

    #[tokio::test]
    async fn held_keys_and_buttons_are_released_on_both_sides_of_the_pause() {
        let (desktop, mut watch) = watch();
        for line in ["down 17", "down 65", "up 65", "press 1", "move 5 5", "press 3", "release 3", "attention", "wheel 120"] { watch.sent(line); }
        desktop.show(Look::Secure(Reason::Locked));
        watch.look();
        assert_eq!(watch.releases(), ["release 1", "up 17"]);
        watch.released();
        watch.look();
        desktop.show(Look::Default);
        assert_eq!(watch.look(), Some(None));
        assert_eq!(watch.releases(), ["release 1", "up 17"], "Windows may have ignored the first ones");
        assert_eq!(watch.releases(), ["release 1", "up 17"], "kept until they are written");
        watch.released();
        assert!(watch.releases().is_empty());
    }

    #[tokio::test]
    async fn an_ended_stream_forgets_the_screen_and_the_keys() {
        let (desktop, mut watch) = watch();
        assert!(!watch.stream_ended());
        watch.sent("down 16");
        desktop.show(Look::Secure(Reason::Uac));
        watch.look();
        watch.look();
        assert!(watch.stream_ended() && watch.shown().is_none() && watch.releases().is_empty());
        assert!(!watch.stream_ended());
    }

    #[tokio::test]
    async fn the_lock_screen_is_private_and_a_prompt_is_not() {
        let (desktop, mut watch) = watch();
        assert!(!watch.private());
        for reason in [Reason::Locked, Reason::Other] {
            desktop.show(Look::Secure(reason));
            assert!(watch.private(), "{reason:?}, before any look");
        }
        desktop.show(Look::Secure(Reason::Uac));
        assert!(!watch.private());
        watch.look();
        watch.look();
        desktop.show(Look::Secure(Reason::Other));
        assert!(!watch.private(), "the prompt's program ended before Windows switched back");
        desktop.show(Look::Secure(Reason::Locked));
        assert!(watch.private());
    }

    #[test]
    fn names_match_the_protocol() {
        assert_eq!([Reason::Uac, Reason::Locked, Reason::Other].map(Reason::name), ["uac", "locked", "other"]);
    }

    /// Only asks Windows; the answer depends on the session the tests run in.
    #[cfg(windows)]
    #[test]
    fn the_real_desktop_can_be_asked() {
        let _ = (system::default_desktop(), system::session_locked(), system::prompt_running());
    }
}
