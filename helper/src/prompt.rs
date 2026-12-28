//! One prompt, from a process of its own on the secure desktop: a picture of its window, Yes or No, and input for it.
//!
//! Yes and No are pressed with UI Automation inside the verified consent.exe, never with a click or a key, so a screen
//! that takes its place can't be answered by mistake. Input from an Administrative session has no such binding: each
//! event is sent alone, right after the desktop, the prompt and the lock were checked (docs/uac-internals.md).

use crate::{
    action::Action,
    desktop::{Area, down, inject},
    link::{Event, Kind, MAX_PICTURE, Pressed, Target},
    lock::{Command, LINE},
    observation::Candidate,
};
use std::{
    io::{self, BufRead, Read, Write},
    mem::ManuallyDrop,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, TryRecvError, TrySendError},
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
            IWICImagingFactory, WICBitmapEncoderNoCache,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            STATFLAG_NONAME, STREAM_SEEK_SET, StructuredStorage::PROPBAG2,
        },
        System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_R4},
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern,
                TreeScope_Descendants, UIA_ButtonControlTypeId, UIA_EditControlTypeId,
                UIA_InvokePatternId, UIA_ListItemControlTypeId,
            },
            Shell::SHCreateMemStream,
        },
    },
    core::{PWSTR, Result},
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDC, HALFTONE, ReleaseDC, SRCCOPY, SelectObject,
        SetStretchBltMode, StretchBlt,
    },
    UI::WindowsAndMessaging::GetWindowRect,
};

/// How long to wait for the prompt's window, and then for buttons that can be told apart.
const APPEAR: Duration = Duration::from_secs(2);
const LAYOUT: Duration = Duration::from_millis(1500);
const LOOK: Duration = Duration::from_millis(100);
const REFRESH: Duration = Duration::from_millis(300);
/// The prompt fades in, so its picture is taken again once.
const SETTLED: Duration = Duration::from_millis(900);
/// Wider windows are scaled down. Text stays readable.
const MAX_WIDTH: i32 = 1000;

/// Runs until the prompt is gone or the worker is.
pub fn run() -> io::Result<()> {
    crate::desktop::real_pixels();
    // SAFETY: this thread initializes COM once, for its whole life.
    let uia: IUIAutomation = unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?
    };
    let commands = inbox(io::BufReader::new(io::stdin()));
    let started = Instant::now();
    let candidate = loop {
        match Candidate::foreground() {
            Some(candidate) => break candidate,
            None if started.elapsed() > APPEAR => return Ok(()),
            None => sleep(Duration::from_millis(30)),
        }
    };
    let target = candidate.target();
    let opened = Instant::now();
    let mut kind = Kind::Other;
    while candidate.still_foreground() && kind == Kind::Other && opened.elapsed() < LAYOUT {
        if buttons(&uia, target).is_ok_and(|found| found.is_some()) {
            kind = Kind::Consent;
        } else {
            sleep(Duration::from_millis(50));
        }
    }
    let mut picture = look(&candidate).unwrap_or_default();
    let mut out = io::stdout().lock();
    write_event(
        &mut out,
        &Event::Opened {
            target,
            kind,
            picture: picture.clone(),
        },
    )?;
    let (mut live, mut settled) = (false, false);
    let (mut looked, mut refreshed) = (Instant::now(), Instant::now());
    loop {
        match commands.try_recv() {
            Ok(line) => {
                if !candidate.still_foreground() {
                    return Ok(());
                }
                match line.split_once(' ') {
                    Some(("live", on)) => live = on == "1",
                    Some(("answer", yes)) => {
                        let pressed = press(&uia, &candidate, yes == "1");
                        write_event(&mut out, &Event::Answered { target, pressed })?;
                    }
                    Some(("input", _)) => {
                        let action = Command::parse(&line).and_then(Command::fresh);
                        if let (Some(action), Some(area)) = (action, area(target)) {
                            // Asked again after everything else: the event follows at once.
                            let wanted = !action.is_release() || down(action);
                            if wanted && allowed(action) && candidate.still_foreground() {
                                inject(action, area);
                            }
                        }
                    }
                    _ => {}
                }
                continue;
            }
            Err(TryRecvError::Disconnected) => return Ok(()),
            Err(TryRecvError::Empty) => sleep(Duration::from_millis(4)),
        }
        if looked.elapsed() >= LOOK {
            looked = Instant::now();
            if !candidate.still_foreground() {
                return Ok(());
            }
        }
        let first = !settled && opened.elapsed() >= SETTLED;
        if first || (live && refreshed.elapsed() >= REFRESH) {
            settled |= first;
            refreshed = Instant::now();
            if let Some(next) = look(&candidate).filter(|next| *next != picture) {
                picture = next;
                write_event(
                    &mut out,
                    &Event::Picture {
                        target,
                        picture: picture.clone(),
                    },
                )?;
            }
        }
    }
}

/// What the worker sends, in a line of limited length. Too much at once leaves out presses. Without a release, an answer
/// or the like something could go wrong unseen, so that ends this process, and the worker starts another.
fn inbox(from: impl BufRead + Send + 'static) -> Receiver<String> {
    let (send, commands) = mpsc::sync_channel(LINE);
    std::thread::spawn(move || {
        for line in from.lines().map_while(|line| line.ok()) {
            match send.try_send(line) {
                Ok(()) => {}
                Err(TrySendError::Full(line)) if Command::parse(&line).is_some_and(|c| !c.is_release()) => {}
                Err(_) => break,
            }
        }
    });
    commands
}

/// The Windows keys open other things on the secure desktop. A prompt and the lock screen need none of them.
pub(crate) fn allowed(action: Action) -> bool {
    !matches!(action, Action::Key(0x5B..=0x5D, true) | Action::Relative(..))
}

/// What UI Automation says about one part of the prompt.
#[derive(Clone, Debug)]
struct Part {
    /// It belongs to the prompt's own process.
    own: bool,
    button: bool,
    enabled: bool,
    /// Somewhere to type or choose an account: this prompt wants more than Yes or No.
    entry: bool,
    id: String,
}

/// Where Yes and No are, by the names Windows' own prompt gives them, which are the same in every language. Anything
/// that isn't exactly the plain question counts as unknown.
fn yes_and_no(parts: &[Part]) -> Option<(usize, usize)> {
    let only = |id: &str| {
        let mut found = parts.iter().enumerate().filter(|(_, part)| part.id == id);
        let (index, part) = found.next()?;
        (found.next().is_none() && part.button && part.enabled).then_some(index)
    };
    if parts.iter().any(|part| part.entry || !part.own) {
        return None;
    }
    Some((only("OkButton")?, only("CancelButton")?))
}

fn buttons(
    uia: &IUIAutomation,
    target: Target,
) -> Result<Option<(IUIAutomationElement, IUIAutomationElement)>> {
    // SAFETY: COM calls on interfaces owned by this thread. The window only identifies the prompt, and every part is
    // checked to belong to its process.
    unsafe {
        let root = uia.ElementFromHandle(windows::Win32::Foundation::HWND(target.window as _))?;
        let found = root.FindAll(TreeScope_Descendants, &uia.CreateTrueCondition()?)?;
        let mut elements = Vec::new();
        let mut parts = Vec::new();
        for index in 0..found.Length()? {
            let element = found.GetElement(index)?;
            let kind = element.CurrentControlType()?;
            parts.push(Part {
                own: element.CurrentProcessId()? as u32 == target.pid,
                button: kind == UIA_ButtonControlTypeId,
                enabled: element.CurrentIsEnabled()?.as_bool(),
                entry: kind == UIA_EditControlTypeId
                    || kind == UIA_ListItemControlTypeId
                    || element.CurrentIsPassword()?.as_bool(),
                id: element.CurrentAutomationId()?.to_string(),
            });
            elements.push(element);
        }
        Ok(yes_and_no(&parts).map(|(yes, no)| (elements[yes].clone(), elements[no].clone())))
    }
}

fn press(uia: &IUIAutomation, candidate: &Candidate, yes: bool) -> Pressed {
    let Ok(Some((ok, cancel))) = buttons(uia, candidate.target()) else {
        return Pressed::Nothing;
    };
    let button = if yes { ok } else { cancel };
    // SAFETY: a COM call on an element of the prompt's own process, checked just above.
    let done = unsafe {
        button
            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            .and_then(|pattern| {
                if !candidate.still_foreground() {
                    return Err(windows::core::Error::empty());
                }
                pattern.Invoke()
            })
    };
    match (done, yes) {
        (Err(_), _) => Pressed::Nothing,
        (Ok(()), true) => Pressed::Yes,
        (Ok(()), false) => Pressed::No,
    }
}

fn area(target: Target) -> Option<Area> {
    let mut rect = RECT::default();
    // SAFETY: the window is only asked for its place, into a buffer owned here.
    let ok = unsafe { GetWindowRect(target.window as HWND, &mut rect) } != 0;
    let area = Area {
        x: rect.left,
        y: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    };
    (ok && area.width > 0 && area.height > 0).then_some(area)
}

/// The prompt's window and nothing around it, or None when something else took its place meanwhile.
fn look(candidate: &Candidate) -> Option<Vec<u8>> {
    let area = area(candidate.target())?;
    if !candidate.still_foreground() {
        return None;
    }
    let (width, height, pixels) = pixels(area, MAX_WIDTH)?;
    if !candidate.still_foreground() {
        return None;
    }
    jpeg(width, height, &pixels, None)
        .ok()
        .filter(|picture| picture.len() <= MAX_PICTURE)
}

/// What this thread's desktop shows there, scaled down to at most this width.
pub(crate) fn pixels(area: Area, max_width: i32) -> Option<(u32, u32, Vec<u8>)> {
    let width = area.width.min(max_width);
    let height = ((i64::from(area.height) * i64::from(width) / i64::from(area.width)) as i32).max(1);
    let stride = (width as usize * 3).next_multiple_of(4);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: every GDI object is checked and released once, and the bits are copied while the bitmap is alive.
    unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut copy = None;
        if !memory.is_null() && !bitmap.is_null() && !bits.is_null() {
            let before = SelectObject(memory, bitmap);
            SetStretchBltMode(memory, HALFTONE);
            let ok = StretchBlt(
                memory, 0, 0, width, height, screen, area.x, area.y, area.width, area.height,
                SRCCOPY,
            );
            if ok != 0 {
                let size = stride * height as usize;
                copy = Some(std::slice::from_raw_parts(bits.cast::<u8>(), size).to_vec());
            }
            SelectObject(memory, before);
        }
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(null_mut(), screen);
        Some((width as u32, height as u32, copy?))
    }
}

/// `quality` from 0 to 1, or Windows' own choice.
pub(crate) fn jpeg(
    width: u32,
    height: u32,
    pixels: &[u8],
    quality: Option<f32>,
) -> Result<Vec<u8>> {
    // SAFETY: COM calls on interfaces owned here. The pixel buffer's size and stride are passed with it, and the
    // stream is read back only for its own length.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(None).ok_or_else(windows::core::Error::from_thread)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        if let (Some(options), Some(quality)) = (&options, quality) {
            let mut name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let option = PROPBAG2 {
                pstrName: PWSTR(name.as_mut_ptr()),
                ..Default::default()
            };
            let value = VARIANT_0_0 {
                vt: VT_R4,
                Anonymous: VARIANT_0_0_0 { fltVal: quality },
                ..Default::default()
            };
            let value = VARIANT {
                Anonymous: VARIANT_0 {
                    Anonymous: ManuallyDrop::new(value),
                },
            };
            options.Write(1, &option, &value)?;
        }
        frame.Initialize(options.as_ref())?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(height, (width * 3).next_multiple_of(4), pixels)?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut stat = Default::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        let mut picture = vec![0; stat.cbSize as usize];
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        stream
            .Read(picture.as_mut_ptr().cast(), picture.len() as u32, None)
            .ok()?;
        Ok(picture)
    }
}

/// Between this process and the worker: the length, what it is, the prompt it is about, then the rest.
pub(crate) fn write_event(out: &mut impl Write, event: &Event) -> io::Result<()> {
    let none = Target {
        pid: 0,
        creation_time: 0,
        window: 0,
    };
    let (op, target, value, picture): (u8, _, u8, &[u8]) = match event {
        Event::Opened {
            target,
            kind,
            picture,
        } => (1, target, *kind as u8, picture),
        Event::Picture { target, picture } => (2, target, 0, picture),
        Event::Answered { target, pressed } => (
            3,
            target,
            match pressed {
                Pressed::Nothing => 0,
                Pressed::Yes => 1,
                Pressed::No => 2,
            },
            &[],
        ),
        Event::Closed { target } => (4, target, 0, &[]),
        Event::Locked { picture } => (5, &none, 0, picture),
        Event::LockOver => (6, &none, 0, &[]),
    };
    out.write_all(&(picture.len() as u32).to_le_bytes())?;
    out.write_all(&[op, value])?;
    out.write_all(&target.pid.to_le_bytes())?;
    out.write_all(&target.creation_time.to_le_bytes())?;
    out.write_all(&(target.window as u64).to_le_bytes())?;
    out.write_all(picture)?;
    out.flush()
}

pub(crate) fn read_event(from: &mut impl Read) -> io::Result<Event> {
    let mut head = [0; 26];
    from.read_exact(&mut head)?;
    let length = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid prompt event");
    if length > MAX_PICTURE {
        return Err(invalid());
    }
    let target = Target {
        pid: u32::from_le_bytes(head[6..10].try_into().unwrap()),
        creation_time: u64::from_le_bytes(head[10..18].try_into().unwrap()),
        window: u64::from_le_bytes(head[18..26].try_into().unwrap()) as usize,
    };
    let mut picture = vec![0; length];
    from.read_exact(&mut picture)?;
    Ok(match (head[4], head[5]) {
        (1, kind @ (0 | 1)) => Event::Opened {
            target,
            kind: if kind == 1 { Kind::Consent } else { Kind::Other },
            picture,
        },
        (2, _) => Event::Picture { target, picture },
        (3, 0) => Event::Answered {
            target,
            pressed: Pressed::Nothing,
        },
        (3, 1) => Event::Answered {
            target,
            pressed: Pressed::Yes,
        },
        (3, 2) => Event::Answered {
            target,
            pressed: Pressed::No,
        },
        (4, _) => Event::Closed { target },
        (5, _) => Event::Locked { picture },
        (6, _) => Event::LockOver,
        _ => return Err(invalid()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str) -> Part {
        Part {
            own: true,
            button: id.ends_with("Button"),
            enabled: true,
            entry: false,
            id: id.into(),
        }
    }

    #[test]
    fn only_the_plain_question_has_a_yes_and_a_no() {
        let plain = vec![part("Title"), part("OkButton"), part("CancelButton")];
        assert_eq!(yes_and_no(&plain), Some((1, 2)));
        let with = |extra: Part| yes_and_no(&[plain.clone(), vec![extra]].concat());
        assert_eq!(with(part("ShowMoreDetails")), Some((1, 2)));
        let password = Part {
            entry: true,
            ..part("PasswordField_1")
        };
        assert_eq!(with(password), None, "it asks for a password");
        assert_eq!(with(part("OkButton")), None, "two that could be Yes");
        let foreign = Part {
            own: false,
            ..part("Title")
        };
        assert_eq!(with(foreign), None, "part of it belongs to another program");
        assert_eq!(yes_and_no(&plain[..2]), None, "no way to say No");
        assert_eq!(yes_and_no(&[]), None);
        for wrong in [
            Part {
                enabled: false,
                ..part("OkButton")
            },
            Part {
                button: false,
                ..part("OkButton")
            },
            part("YesButton"),
        ] {
            assert_eq!(yes_and_no(&[wrong, part("CancelButton")]), None);
        }
    }

    #[test]
    fn events_survive_the_way_to_the_worker() {
        let target = Target {
            pid: 7,
            creation_time: u64::MAX,
            window: 9,
        };
        for event in [
            Event::Opened {
                target,
                kind: Kind::Consent,
                picture: vec![1, 2, 3],
            },
            Event::Picture {
                target,
                picture: vec![],
            },
            Event::Answered {
                target,
                pressed: Pressed::No,
            },
            Event::Closed { target },
            Event::Locked {
                picture: vec![4, 5],
            },
            Event::LockOver,
        ] {
            let mut bytes = Vec::new();
            write_event(&mut bytes, &event).unwrap();
            assert_eq!(read_event(&mut bytes.as_slice()).unwrap(), event);
            assert!(read_event(&mut &bytes[..bytes.len() - 1]).is_err());
        }
    }

    #[test]
    fn a_picture_is_a_small_jpeg() {
        // SAFETY: COM for this test's thread. Nothing is captured: the pixels are made here.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        let stride = (451usize * 3).next_multiple_of(4);
        let picture = jpeg(451, 300, &vec![200; stride * 300], None).unwrap();
        assert_eq!(picture[..3], [0xFF, 0xD8, 0xFF]);
        assert!(picture.len() < 20_000);
    }

    #[test]
    fn a_prompt_takes_no_windows_key() {
        assert!(!allowed(Action::Key(0x5B, true)));
        assert!(allowed(Action::Key(0x5B, false)) && allowed(Action::Key(13, true)));
    }
}
