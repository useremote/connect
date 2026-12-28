//! The lock screen, from a process of its own for as long as the computer is locked: pictures of it, and input for it.
//!
//! Windows shows it on two desktops: first the clock, on the ordinary one, then the PIN or password on the secure one.
//! This process follows whichever takes input, so it sees and does what someone in front of the computer could, and
//! nothing more: Windows alone decides who gets in, and counts the wrong tries. Each event is sent alone, right after
//! checking that the computer is still locked, that this may still be used, and that the event isn't old. The worker
//! ends this process by closing its input, which counts before whatever was still in line. What is typed is passed on
//! and forgotten. It goes into no log or file.

use crate::{
    action::{Action, Held},
    desktop::{Area, down, inject},
    link::{Event, MAX_PICTURE},
    observation::{InputDesktop, lock_screen_allowed, locked_console},
    prompt::{allowed, jpeg, pixels, write_event},
};
use std::{
    io::{self, BufRead},
    mem::size_of,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TrySendError},
    },
    thread::sleep,
    time::{Duration, Instant},
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows_sys::{
    Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
        },
        System::{
            Power::{
                DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING, PowerCreateRequest,
                PowerRequestDisplayRequired, PowerSetRequest, PowerSettingRegisterNotification,
            },
            SystemInformation::GetTickCount64,
            Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0},
        },
        UI::WindowsAndMessaging::GetForegroundWindow,
    },
    core::{GUID, w},
};

/// How often to look: often right after input, so typing feels direct, and otherwise for the clock and the like.
const BUSY: Duration = Duration::from_millis(100);
const QUIET: Duration = Duration::from_millis(400);
const BUSY_FOR: Duration = Duration::from_secs(2);
/// After the desktop changed, since keys may wait for that.
const AT_ONCE: Duration = Duration::from_millis(15);
/// A display takes a second or two to turn on.
const WAKE_AGAIN: Duration = Duration::from_secs(3);
/// Wide enough to read, and a second try for a picture too detailed for one record.
const WIDTHS: [i32; 2] = [1280, 800];
/// Behind the text is a photo, and nothing here needs it at its best.
const QUALITY: f32 = 0.7;

/// How long input may take from the worker to Windows at most. It waits that long while the clock makes way for the PIN.
pub(crate) const INPUT_MS: u64 = 2_000;
/// How many events may wait: more than anybody makes while one picture is taken.
pub(crate) const LINE: usize = 256;

/// Milliseconds since Windows started, which this process and the worker read alike.
fn now() -> u64 {
    // SAFETY: a plain query.
    unsafe { GetTickCount64() }
}

/// One event on its way from the worker: when it left, and until when it counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Command {
    sent: u64,
    until: u64,
    action: Action,
}

impl Command {
    /// `lease_ms`: how much longer the person who sent it may use the lock screen.
    pub(crate) fn new(action: Action, lease_ms: u64) -> Self {
        let sent = now();
        Self {
            sent,
            until: sent + lease_ms.min(INPUT_MS),
            action,
        }
    }

    pub(crate) fn line(self) -> String {
        format!("input {} {} {}", self.sent, self.until, self.action.line())
    }

    pub(crate) fn parse(line: &str) -> Option<Self> {
        let mut words = line.strip_prefix("input ")?.splitn(3, ' ');
        Some(Self {
            sent: words.next()?.parse().ok()?,
            until: words.next()?.parse().ok()?,
            action: Action::parse(words.next()?)?,
        })
    }

    pub(crate) fn is_release(&self) -> bool {
        self.action.is_release()
    }

    /// The event, unless it is a press that waited too long. Letting go always counts.
    pub(crate) fn fresh(self) -> Option<Action> {
        (self.action.is_release() || now() < self.until).then_some(self.action)
    }

    /// What to do with it at `now`, when this desktop was first captured at `fresh`, or None when it wasn't yet.
    fn turn(&self, now: u64, fresh: Option<u64>) -> Turn {
        // Letting go is always right, and does nothing unless it is down.
        if self.action.is_release() {
            return Turn::Send;
        }
        if now >= self.until || !allowed(self.action) {
            return Turn::Drop;
        }
        match (self.action, fresh) {
            // Someone who types on while the clock makes way for the PIN means the PIN.
            (Action::Key(..), None) => Turn::Wait,
            (Action::Key(..), Some(_)) => Turn::Send,
            // A click was aimed at the picture from before.
            (_, Some(at)) if self.sent >= at => Turn::Send,
            _ => Turn::Drop,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Turn {
    Send,
    /// Until this desktop was captured.
    Wait,
    Drop,
}

/// What the worker sends, in a line of limited length. Its end is known at once, whatever still waits.
struct Inbox {
    commands: Receiver<Command>,
    ended: Arc<AtomicBool>,
}

impl Inbox {
    fn read(from: impl BufRead + Send + 'static) -> Self {
        let (send, commands) = mpsc::sync_channel(LINE);
        let ended = Arc::new(AtomicBool::new(false));
        let over = ended.clone();
        std::thread::spawn(move || {
            for line in from.lines().map_while(|line| line.ok()) {
                let Some(command) = Command::parse(&line) else {
                    continue;
                };
                match send.try_send(command) {
                    Ok(()) => {}
                    // Too much at once: a press is left out. Without a release something could stay down, so that ends it.
                    Err(TrySendError::Full(command)) if !command.action.is_release() => {}
                    Err(_) => break,
                }
            }
            over.store(true, Ordering::SeqCst);
        });
        Self { commands, ended }
    }

    fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }

    fn next(&self) -> Option<Command> {
        self.commands.try_recv().ok()
    }
}

/// Whether the displays are off, as Windows last said.
static DISPLAYS_OFF: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn display_changed(
    _: *const core::ffi::c_void,
    _: u32,
    setting: *const core::ffi::c_void,
) -> u32 {
    if !setting.is_null() {
        // SAFETY: Windows passes the setting this was registered for, whose value starts with the state.
        let state = unsafe { (*setting.cast::<POWERBROADCAST_SETTING>()).Data[0] };
        DISPLAYS_OFF.store(state == 0, Ordering::SeqCst);
    }
    0
}

/// Has Windows say whether the displays are off: now, and whenever that changes.
fn watch_displays() -> bool {
    /// GUID_CONSOLE_DISPLAY_STATE: 0 off, 1 on, 2 dimmed.
    const DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
    const DEVICE_NOTIFY_CALLBACK: u32 = 2;
    let mut callback = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(display_changed),
        Context: null_mut(),
    };
    let mut registration = null_mut();
    // SAFETY: Windows copies the parameters. The registration ends with this process.
    unsafe {
        PowerSettingRegisterNotification(
            &DISPLAY_STATE,
            DEVICE_NOTIFY_CALLBACK,
            (&raw mut callback).cast(),
            &mut registration,
        ) == 0
    }
}

/// Runs until the computer is unlocked, or the worker closes this process's input.
pub fn run() -> io::Result<()> {
    crate::desktop::real_pixels();
    // SAFETY: this thread initializes COM once, for its whole life.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let inbox = Inbox::read(io::BufReader::new(io::stdin()));
    let mut out = io::stdout().lock();
    let mut screen = Screen::default();
    screen.stay_on();
    watch_displays();
    let mut last = None;
    let (mut looked, mut used): (Option<Instant>, Option<Instant>) = (None, None);
    let mut waiting = None;
    loop {
        if inbox.ended() {
            return Ok(());
        }
        match waiting.take().or_else(|| inbox.next()) {
            Some(command) => match screen.input(command, &inbox) {
                None => return Ok(()),
                Some(Turn::Wait) => {
                    waiting = Some(command);
                    sleep(Duration::from_millis(4));
                }
                Some(_) => {
                    // A release may be repeated many times, until the ordinary desktop confirms it.
                    if !command.action.is_release() {
                        used = Some(Instant::now());
                    }
                    continue;
                }
            },
            None => sleep(Duration::from_millis(4)),
        }
        let every = if screen.fresh.is_none() {
            AT_ONCE
        } else if used.is_some_and(|at| at.elapsed() < BUSY_FOR) {
            BUSY
        } else {
            QUIET
        };
        if looked.is_some_and(|at| at.elapsed() < every) {
            continue;
        }
        looked = Some(Instant::now());
        screen.wake();
        let first = screen.fresh.is_none();
        let shown = screen.look();
        // Asked after the picture, so what comes after the lock screen never leaves as one.
        if !locked_console() {
            return Ok(());
        }
        // The first one of another desktop is sent even if it looks the same.
        if shown.is_some() && (first || shown != last) {
            if let Some(picture) = shown.as_ref().and_then(picture) {
                write_event(&mut out, &Event::Locked { picture })?;
            }
            last = shown;
        }
    }
}

type Pixels = (u32, u32, Vec<u8>);

#[derive(Default)]
struct Screen {
    desktop: InputDesktop,
    /// The display in the last picture. Positions are meant for that.
    area: Option<Area>,
    /// When the desktop that takes input was first captured. None from the moment that is another one.
    fresh: Option<u64>,
    held: Held,
    woken: Option<Instant>,
}

impl Screen {
    /// Keeps the displays on for as long as this process runs.
    fn stay_on(&self) {
        let context = REASON_CONTEXT {
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: w!("Someone is using this computer remotely.").cast_mut(),
            },
        };
        // SAFETY: a filled context whose string is static. The request ends with this process.
        unsafe {
            let request = PowerCreateRequest(&context);
            if !request.is_null() && request != INVALID_HANDLE_VALUE {
                PowerSetRequest(request, PowerRequestDisplayRequired);
            }
        }
    }

    /// Turns on displays that are off. The request to stay on doesn't, but the smallest input does.
    fn wake(&mut self) {
        if !DISPLAYS_OFF.load(Ordering::SeqCst)
            || self.woken.is_some_and(|at| at.elapsed() < WAKE_AGAIN)
        {
            return;
        }
        self.woken = Some(Instant::now());
        if self.follow() && locked_console() {
            for step in [1, -1] {
                inject(Action::Relative(step, step), NOWHERE);
            }
        }
    }

    /// Goes to the desktop that takes input. False when Windows doesn't let this process there.
    fn follow(&mut self) -> bool {
        let moved = self.desktop.follow();
        if moved == Some(true) {
            self.moved();
        }
        moved.is_some()
    }

    /// Another desktop takes input: what was held belongs to the one before, and so does the picture.
    fn moved(&mut self) {
        self.area = None;
        self.fresh = None;
        for action in self.held.take() {
            if down(action) {
                inject(action, NOWHERE);
            }
        }
    }

    /// One event, and what became of it. None when the lock screen can't be used any more.
    fn input(&mut self, command: Command, inbox: &Inbox) -> Option<Turn> {
        let ready = self.follow();
        if !locked_console() || !lock_screen_allowed() {
            return None;
        }
        let turn = if ready {
            command.turn(now(), self.fresh)
        } else {
            Turn::Drop
        };
        // Last, so that nothing comes between it and the event.
        if inbox.ended() {
            return None;
        }
        if turn == Turn::Send {
            self.held.track(command.action);
            if !command.action.is_release() || down(command.action) {
                inject(command.action, self.area.unwrap_or(NOWHERE));
            }
        }
        Some(turn)
    }

    /// The display people sign in on, which is the one in front.
    fn look(&mut self) -> Option<Pixels> {
        if !self.follow() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: plain queries into a buffer owned here. Without a window it is the primary display.
        let known = unsafe {
            let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
            monitor != null_mut() && GetMonitorInfoW(monitor, &mut info) != 0
        };
        let rect = info.rcMonitor;
        let area = Area {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        };
        if !known || area.width <= 0 || area.height <= 0 {
            return None;
        }
        let shown = pixels(area, WIDTHS[0])?;
        self.area = Some(area);
        self.fresh = self.fresh.or(Some(now()));
        Some(shown)
    }
}

/// The JPEG of what was captured. Only that: the screen may show something else by now.
fn picture(shown: &Pixels) -> Option<Vec<u8>> {
    let encode = |(width, height, shown): &Pixels| {
        jpeg(*width, *height, shown, Some(QUALITY))
            .ok()
            .filter(|picture| picture.len() <= MAX_PICTURE)
    };
    encode(shown).or_else(|| encode(&smaller(shown, WIDTHS[1] as usize)))
}

/// The same picture at most this wide. Each new pixel is the average of the ones it covers.
fn smaller((width, height, from): &Pixels, most: usize) -> Pixels {
    let line = |width: usize| (width * 3).next_multiple_of(4);
    let (w, h) = (*width as usize, *height as usize);
    let to_w = w.min(most);
    let to_h = (h * to_w / w).max(1);
    let mut to = vec![0; line(to_w) * to_h];
    for y in 0..to_h {
        let rows = y * h / to_h..((y + 1) * h).div_ceil(to_h);
        for x in 0..to_w {
            let columns = x * w / to_w..((x + 1) * w).div_ceil(to_w);
            let mut sum = [0u32; 3];
            for row in rows.clone() {
                for column in columns.clone() {
                    let at = row * line(w) + column * 3;
                    for (sum, color) in sum.iter_mut().zip(&from[at..at + 3]) {
                        *sum += u32::from(*color);
                    }
                }
            }
            let at = y * line(to_w) + x * 3;
            for (color, sum) in to[at..at + 3].iter_mut().zip(sum) {
                *color = (sum / (rows.len() * columns.len()) as u32) as u8;
            }
        }
    }
    (to_w as u32, to_h as u32, to)
}

/// However this ends, nothing stays down.
impl Drop for Screen {
    fn drop(&mut self) {
        let held = self.held.take();
        if !held.is_empty() && self.desktop.follow().is_some() {
            for action in held.into_iter().filter(|action| down(*action)) {
                inject(action, NOWHERE);
            }
        }
    }
}

/// For events without a position.
const NOWHERE: Area = Area {
    x: 0,
    y: 0,
    width: 1,
    height: 1,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::input_desktop;
    use windows_sys::Win32::System::StationsAndDesktops::{
        CreateDesktopW, DESKTOP_CREATEWINDOW, DESKTOP_READOBJECTS, SetThreadDesktop,
    };

    /// On a desktop nobody sees, which never takes input. Nothing is sent, and the picture is dropped.
    #[test]
    fn it_follows_the_desktop_that_takes_input() {
        if !input_desktop("Default") {
            return;
        }
        std::thread::spawn(|| {
            // SAFETY: COM for this thread, as in run. The desktop is this test's own and ends with it.
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
                jpeg(8, 8, &[0; 192], Some(QUALITY)).unwrap();
                let hidden = CreateDesktopW(
                    w!("RemoteHelperTest"),
                    null_mut(),
                    null_mut(),
                    0,
                    DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS,
                    null_mut(),
                );
                assert!(!hidden.is_null());
                assert_ne!(SetThreadDesktop(hidden), 0);
            }
            let mut screen = Screen::default();
            let shown = screen.look().expect("a picture of the desktop that takes input");
            assert!(shown.0 as i32 <= WIDTHS[0] && screen.area.is_some());
            assert_eq!(screen.desktop.follow(), Some(false), "and it stays there");
            let (inbox, _open) = inbox("");
            let command = Command::new(Action::Key(65, true), 5_000);
            assert_eq!(
                screen.input(command, &inbox),
                None,
                "this computer isn't locked"
            );
            assert!(screen.held.releases().is_empty());
            // Another desktop: nothing held or shown before counts there. This key means nothing, and isn't down.
            assert!(screen.fresh.is_some());
            screen.held.track(Action::Key(0xE8, true));
            screen.moved();
            assert!(screen.held.releases().is_empty());
            assert!(screen.area.is_none() && screen.fresh.is_none());
            assert!(screen.look().is_some() && screen.fresh.is_some());
        })
        .join()
        .unwrap();
    }

    const PRESSES: [&str; 4] = ["down 49", "press 1", "move 5 5", "wheel 120"];
    const RELEASES: [&str; 2] = ["up 49", "release 1"];

    #[test]
    fn a_press_that_waited_too_long_is_dropped_but_a_release_is_not() {
        let at = |action, until| Command { sent: 0, until, action };
        let (press, release) = (Action::Key(65, true), Action::Key(65, false));
        assert_eq!(at(press, 0).fresh(), None);
        assert_eq!(at(press, u64::MAX).fresh(), Some(press));
        assert_eq!(at(release, 0).fresh(), Some(release));
    }

    fn command(line: &str, sent: u64, until: u64) -> Command {
        Command {
            sent,
            until,
            action: Action::parse(line).unwrap(),
        }
    }

    #[test]
    fn old_input_and_input_for_another_picture_is_dropped() {
        let turn = |line: &str, now, fresh| command(line, 1_000, 3_000).turn(now, fresh);
        let (before, after) = (Some(500), Some(1_200));
        for line in PRESSES {
            assert_eq!(turn(line, 1_100, before), Turn::Send, "{line}");
            assert_eq!(turn(line, 3_000, before), Turn::Drop, "{line} is too old");
        }
        // The clock makes way for the PIN: keys wait for the capture, and a click aimed at the clock is dropped.
        assert_eq!(turn(PRESSES[0], 1_100, None), Turn::Wait);
        assert_eq!(turn(PRESSES[0], 1_300, after), Turn::Send);
        assert_eq!(turn(PRESSES[0], 3_000, None), Turn::Drop, "not for ever");
        for line in &PRESSES[1..] {
            assert_eq!(turn(line, 1_100, None), Turn::Drop, "{line}");
            assert_eq!(turn(line, 1_300, after), Turn::Drop, "{line}");
        }
        for line in RELEASES {
            assert_eq!(turn(line, 9_000, None), Turn::Send, "{line}");
            assert_eq!(turn(line, 9_000, after), Turn::Send, "{line}");
        }
        // The lease bounds it, and so does the time it may take.
        let short = Command::new(Action::Key(49, true), 300);
        let long = Command::new(Action::Key(49, true), 5_000);
        assert_eq!(short.until - short.sent, 300);
        assert_eq!(long.until - long.sent, INPUT_MS);
        assert_eq!(Command::parse(&short.line()), Some(short));
        for bad in ["", "input", "input 1 2", "input 1 x key 49 1", "live 1"] {
            assert_eq!(Command::parse(bad), None, "{bad:?}");
        }
    }

    /// What the worker wrote, and then nothing until the test says so.
    struct Pipe(io::Cursor<Vec<u8>>, Receiver<()>);

    impl io::Read for Pipe {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            let read = self.0.read(to)?;
            if read == 0 {
                let _ = self.1.recv();
            }
            Ok(read)
        }
    }

    fn inbox(lines: &str) -> (Inbox, mpsc::Sender<()>) {
        let (open, closed) = mpsc::channel();
        let pipe = Pipe(io::Cursor::new(lines.into()), closed);
        (Inbox::read(io::BufReader::new(pipe)), open)
    }

    fn until(done: impl Fn() -> bool) {
        let from = Instant::now();
        while !done() {
            assert!(from.elapsed() < Duration::from_secs(5));
            sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_end_overtakes_input_that_waits_and_the_line_is_limited() {
        let press = command(PRESSES[0], 1, 2).line() + "\n";
        let (few, open) = inbox(&press.repeat(3));
        until(|| few.next().is_some());
        assert!(!few.ended());
        drop(open);
        until(|| few.ended());
        assert!(few.next().is_some(), "others still waited");

        let (many, _open) = inbox(&press.repeat(5 * LINE));
        sleep(Duration::from_millis(200));
        assert!(!many.ended(), "too many presses are left out");
        assert_eq!(std::iter::from_fn(|| many.next()).count(), LINE);
        let release = command(RELEASES[0], 1, 2).line() + "\n";
        let (many, _open) = inbox(&(press.repeat(LINE) + &release));
        until(|| many.ended());
    }

    #[test]
    fn a_smaller_picture_comes_from_the_same_pixels() {
        let row = |a: u8, b: u8| [[a; 3], [a; 3], [b; 3], [b; 3]].concat();
        let shown = (4, 2, [row(10, 200), row(30, 100)].concat());
        assert_eq!(
            smaller(&shown, 2),
            (2, 1, vec![20, 20, 20, 150, 150, 150, 0, 0])
        );
        assert_eq!(smaller(&shown, 4), shown);
        // The bytes at the end of each line belong to no pixel.
        let odd = (3, 3, [[7u8; 9].as_slice(), &[99; 3]].concat().repeat(3));
        let half = [[7u8; 6].as_slice(), &[0; 2]].concat().repeat(2);
        assert_eq!(smaller(&odd, 2), (2, 2, half));
        std::thread::spawn(|| {
            // SAFETY: COM for this thread.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
            let shown = (1280, 1440, noise(1280 * 1440 * 3));
            let full = jpeg(1280, 1440, &shown.2, Some(QUALITY)).unwrap();
            assert!(full.len() > MAX_PICTURE);
            assert!(picture(&shown).is_some_and(|picture| picture.len() <= MAX_PICTURE));
        })
        .join()
        .unwrap();
    }

    /// Only asks. Nothing is sent, and no display changes.
    #[test]
    fn windows_says_how_the_displays_are() {
        assert!(watch_displays());
    }

    fn noise(length: usize) -> Vec<u8> {
        let mut value = 1u32;
        (0..length)
            .map(|_| {
                value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (value >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn a_lower_quality_makes_a_smaller_picture() {
        std::thread::spawn(|| {
            // SAFETY: COM for this thread.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
            let noise = noise(300 * 300 * 3);
            let size = |quality| jpeg(300, 300, &noise, quality).unwrap().len();
            assert!(size(Some(0.3)) < size(None) / 2);
        })
        .join()
        .unwrap();
    }
}
