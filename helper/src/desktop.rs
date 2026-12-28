//! The real desktop behind the link (link.rs), from a SYSTEM process on the ordinary desktop of the console session.
//!
//! This process belongs to the ordinary desktop, and Windows takes input only for the desktop its sender belongs to, so
//! nothing sent from here can land on the PIN or password screen or a prompt. A prompt gets a process of its own on the
//! secure desktop (prompt.rs) for as long as it is up, and so does the lock screen (lock.rs), when it may be used.

use crate::{
    action::Action,
    link::{Desktop, Event, Target},
    lock::{Command, INPUT_MS},
    observation::{input_desktop, lock_screen_allowed, locked_console, unlocked_console},
    process::{Child, on_secure_desktop},
    prompt::read_event,
};
use std::{
    fs::File,
    io::Write,
    mem::size_of,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows_sys::Win32::UI::{
    HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
    Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, GetAsyncKeyState, MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
        MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
        MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput,
    },
    WindowsAndMessaging::{
        GetSystemMetrics, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    },
};

/// A display or a window, in the pixels of the whole desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Positions and pictures in real pixels, whatever each display's scale is.
pub fn real_pixels() {
    // SAFETY: called once at the start of the process, before it uses any window or display.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

const LOOK: Duration = Duration::from_millis(50);
const AGAIN: Duration = Duration::from_millis(400);
const DISPLAYS: Duration = Duration::from_secs(2);
/// How long the lock screen's process may take to let go of what it holds.
const LEAVE: Duration = Duration::from_secs(1);

struct Running {
    process: Child,
    commands: File,
    events: Receiver<Event>,
    target: Option<Target>,
}

impl Running {
    fn start(verb: &str) -> std::io::Result<Self> {
        let (process, commands, mut from) = on_secure_desktop(verb)?;
        let (send, events) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(event) = read_event(&mut from) {
                if send.send(event).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            process,
            commands,
            events,
            target: None,
        })
    }

    /// A process that is gone says so by closing its events.
    fn tell(&mut self, line: &str) {
        let _ = self.commands.write_all(format!("{line}\n").as_bytes());
    }
}

pub struct Console {
    prompt: Option<Running>,
    look_at: Instant,
    live: bool,
    displays: Option<(Instant, Vec<Area>)>,
    lock: Option<Running>,
    lock_at: Instant,
    watch: bool,
    /// Lock screen processes that were told to end, and until when they may.
    leaving: Vec<(Child, Instant)>,
}

impl Console {
    pub fn new() -> Self {
        Self {
            prompt: None,
            look_at: Instant::now(),
            live: false,
            displays: None,
            lock: None,
            lock_at: Instant::now(),
            watch: false,
            leaving: Vec::new(),
        }
    }

    /// Starts the lock screen's process while the computer is locked, and passes on what it says.
    fn lock_event(&mut self) -> Option<Event> {
        self.leaving
            .retain(|(child, until)| child.running() && Instant::now() < *until);
        let Some(running) = &self.lock else {
            if self.watch && Instant::now() >= self.lock_at {
                self.lock_at = Instant::now() + LOOK;
                if locked_console() {
                    self.lock_at = Instant::now() + AGAIN;
                    self.lock = Running::start("lock").ok();
                }
            }
            return None;
        };
        match running.events.try_recv() {
            // Only this may come from there.
            Ok(event) => matches!(event, Event::Locked { .. }).then_some(event),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.end_lock();
                Some(Event::LockOver)
            }
        }
    }

    /// Closing its input makes the process let go of everything and end.
    fn end_lock(&mut self) {
        if let Some(running) = self.lock.take() {
            self.leaving
                .push((running.process, Instant::now() + LEAVE));
        }
    }

    fn display(&mut self, index: Option<u8>) -> Option<Area> {
        let Some(index) = index else {
            // SAFETY: plain queries. The primary display starts at zero.
            let (width, height) =
                unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
            return Some(Area {
                x: 0,
                y: 0,
                width,
                height,
            });
        };
        if self
            .displays
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > DISPLAYS)
        {
            self.displays = Some((Instant::now(), displays()));
        }
        self.displays.as_ref()?.1.get(usize::from(index)).copied()
    }
}

impl Default for Console {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether the ordinary desktop of someone signed in takes input now.
fn ordinary_desktop() -> bool {
    unlocked_console().is_some() && input_desktop("Default")
}

impl Desktop for Console {
    fn event(&mut self) -> Option<Event> {
        if let Some(event) = self.lock_event() {
            return Some(event);
        }
        let Some(running) = &mut self.prompt else {
            if Instant::now() < self.look_at {
                return None;
            }
            self.look_at = Instant::now() + LOOK;
            if input_desktop("Winlogon") && unlocked_console().is_some() {
                self.look_at = Instant::now() + AGAIN;
                self.prompt = Running::start("prompt").ok();
                if let (Some(running), true) = (&mut self.prompt, self.live) {
                    running.tell("live 1");
                }
            }
            return None;
        };
        match running.events.try_recv() {
            Ok(event) => {
                if let Event::Opened { target, .. } = event {
                    running.target = Some(target);
                }
                Some(event)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                let target = running.target;
                self.prompt = None;
                target.map(|target| Event::Closed { target })
            }
        }
    }

    fn answer(&mut self, target: Target, approve: bool) {
        if let Some(running) = self.prompt.as_mut().filter(|p| p.target == Some(target)) {
            running.tell(&format!("answer {}", u8::from(approve)));
        }
    }

    fn input(&mut self, target: Option<Target>, display: Option<u8>, action: Action) {
        if let Some(target) = target {
            if let Some(running) = self.prompt.as_mut().filter(|p| p.target == Some(target)) {
                running.tell(&Command::new(action, INPUT_MS).line());
            }
        } else if let Some(area) = self.display(display)
            && ordinary_desktop()
        {
            inject(action, area);
        }
    }

    fn live(&mut self, on: bool) {
        self.live = on;
        if let Some(running) = &mut self.prompt {
            running.tell(if on { "live 1" } else { "live 0" });
        }
    }

    fn release(&mut self, held: &[Action]) -> bool {
        if ordinary_desktop() {
            let area = Area {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            };
            return held
                .iter()
                .all(|action| !down(*action) || inject(*action, area));
        }
        for action in held {
            if let Some(running) = &mut self.prompt {
                running.tell(&Command::new(*action, INPUT_MS).line());
            }
            if let Some(running) = &mut self.lock {
                running.tell(&Command::new(*action, INPUT_MS).line());
            }
        }
        false
    }

    /// Read each time, which takes microseconds, so that turning it off counts at once.
    fn lock_allowed(&mut self) -> bool {
        lock_screen_allowed()
    }

    fn watch_lock(&mut self, on: bool) {
        self.watch = on;
        if !on {
            self.end_lock();
        }
    }

    fn lock_input(&mut self, action: Action, lease_ms: u64) {
        if let Some(running) = &mut self.lock {
            running.tell(&Command::new(action, lease_ms).line());
        }
    }
}

/// Whether the key or button is down now. A repeated release of a mouse button could open a menu.
pub(crate) fn down(action: Action) -> bool {
    let keys: &[u8] = match &action {
        Action::Key(key, _) => std::slice::from_ref(key),
        // Left and right may be swapped in Windows settings.
        Action::Button(1 | 3, _) => &[1, 2],
        Action::Button(2, _) => &[4],
        Action::Button(4, _) => &[5],
        Action::Button(..) => &[6],
        _ => &[],
    };
    // SAFETY: a plain query of the desktop that takes input, which is this thread's.
    keys.iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(*key)) } < 0)
}

/// One event, on the desktop this thread belongs to. False when Windows didn't take it.
pub(crate) fn inject(action: Action, area: Area) -> bool {
    let event = match action {
        Action::Key(key, down) => key_event(key, down),
        _ => mouse_event(action, area),
    };
    // SAFETY: one initialized event with its size.
    unsafe { SendInput(1, &event, size_of::<INPUT>() as i32) == 1 }
}

fn key_event(key: u8, down: bool) -> INPUT {
    // Insert, Delete, Home, End, Page Up and Down, the arrows, Print Screen, the Windows and menu keys, Num Lock,
    // divide, and the right Ctrl and Alt.
    let extended = matches!(key, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x6F | 0x90 | 0xA3 | 0xA5);
    let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: u16::from(key),
                // SAFETY: a plain query. Programs that read scan codes get the one this key has here.
                wScan: unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_VSC) } as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn mouse_event(action: Action, area: Area) -> INPUT {
    let (mut dx, mut dy, mut data) = (0, 0, 0);
    let flags = match action {
        Action::Move(x, y) => {
            // SAFETY: plain queries.
            let whole = unsafe {
                Area {
                    x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                    y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                    width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
                }
            };
            (dx, dy) = position(x, y, area, whole);
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK
        }
        Action::Relative(x, y) => {
            (dx, dy) = (i32::from(x), i32::from(y));
            MOUSEEVENTF_MOVE
        }
        Action::Wheel(amount) => {
            data = i32::from(amount) as u32;
            MOUSEEVENTF_WHEEL
        }
        Action::Button(1, down) => pick(down, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        Action::Button(2, down) => pick(down, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        Action::Button(3, down) => pick(down, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        Action::Button(side, down) => {
            data = if side == 4 { 1 } else { 2 };
            pick(down, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP)
        }
        Action::Key(..) => 0,
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn pick(down: bool, pressed: u32, released: u32) -> u32 {
    if down { pressed } else { released }
}

/// A place from 0 to 10000 in `area`, as Windows wants it: from 0 to 65535 across all displays together.
fn position(x: u16, y: u16, area: Area, whole: Area) -> (i32, i32) {
    let along = |at: u16, start: i32, size: i32, whole_start: i32, whole_size: i32| {
        let pixel = i64::from(start) + i64::from(at) * i64::from((size - 1).max(0)) / 10_000;
        let last = i64::from((whole_size - 1).max(1));
        (((pixel - i64::from(whole_start)) * 65_535 + last / 2) / last).clamp(0, 65_535) as i32
    };
    (
        along(x, area.x, area.width, whole.x, whole.width),
        along(y, area.y, area.height, whole.y, whole.height),
    )
}

/// The displays in the engine's order (monitors in the app's src/platform.rs), which is how the server names them.
fn displays() -> Vec<Area> {
    let mut found = Vec::new();
    // SAFETY: the factory, adapters and outputs are owned COM references used only here.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return found;
        };
        for adapter in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            if adapter
                .GetDesc1()
                .map_or(true, |d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0)
            {
                continue;
            }
            for output in (0..).map_while(|i| adapter.EnumOutputs(i).ok()) {
                if let Ok(display) = output.GetDesc()
                    && display.AttachedToDesktop.as_bool()
                {
                    let r = display.DesktopCoordinates;
                    found.push(Area {
                        x: r.left,
                        y: r.top,
                        width: r.right - r.left,
                        height: r.bottom - r.top,
                    });
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_stay_inside_their_display_or_prompt() {
        let whole = Area {
            x: -1920,
            y: 0,
            width: 3840,
            height: 1080,
        };
        let left = Area {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let prompt = Area {
            x: 700,
            y: 300,
            width: 500,
            height: 400,
        };
        assert_eq!(position(0, 0, left, whole), (0, 0));
        // The pixel Windows makes of it again.
        let pixel = |(x, y): (i32, i32)| (x * 3840 / 65_536 - 1920, y * 1080 / 65_536);
        assert_eq!(pixel(position(10_000, 10_000, left, whole)), (-1, 1079));
        assert_eq!(pixel(position(0, 0, prompt, whole)), (700, 300));
        assert_eq!(pixel(position(10_000, 10_000, prompt, whole)), (1199, 699));
    }

    /// Builds events without sending them.
    #[test]
    fn events_name_the_right_key_and_button() {
        // SAFETY: each event was just built as the kind that is read.
        unsafe {
            let key = key_event(0x25, false).Anonymous.ki;
            assert_eq!(key.dwFlags, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY);
            assert_eq!(key_event(65, true).Anonymous.ki.dwFlags, 0);
            let area = Area {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            };
            let mouse = |action| mouse_event(action, area).Anonymous.mi;
            assert_eq!(
                mouse(Action::Button(3, true)).dwFlags,
                MOUSEEVENTF_RIGHTDOWN
            );
            assert_eq!(mouse(Action::Button(5, false)).mouseData, 2);
            assert_eq!(mouse(Action::Wheel(-120)).mouseData as i32, -120);
        }
    }
}
