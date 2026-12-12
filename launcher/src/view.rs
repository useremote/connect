use std::ptr::null;
use std::time::Duration;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::{Dwm::*, Gdi::*};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::backend::wide;
use crate::painting::{Canvas, paint_buffered};
use crate::worker::Phase;

pub const SERVICES: [&str; 4] = [
    "cloudflared",
    "MeshCentral",
    "LuminalShine",
    "Caddy gateway",
];

const fn rgb(red: u8, green: u8, blue: u8) -> COLORREF {
    red as u32 | ((green as u32) << 8) | ((blue as u32) << 16)
}

pub const INK: COLORREF = rgb(247, 247, 247);
const SUBTLE: COLORREF = rgb(163, 163, 163);
const BORDER: COLORREF = rgb(59, 59, 59);
const TINT: COLORREF = rgb(28, 28, 28);
const FOCUS: COLORREF = rgb(235, 235, 235);
const GREEN: COLORREF = rgb(52, 211, 153);
const RED: COLORREF = rgb(248, 113, 113);

#[derive(Clone, Copy)]
pub enum Status {
    Off,
    On,
    Starting,
    Stopping,
}

impl Status {
    pub fn new(phase: Phase, ready: bool) -> Self {
        match phase {
            Phase::Stopping => Self::Stopping,
            _ if ready => Self::On,
            Phase::Starting => Self::Starting,
            _ => Self::Off,
        }
    }

    pub fn is_transitioning(self) -> bool {
        matches!(self, Self::Starting | Self::Stopping)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::On => "On",
            Self::Starting => "Starting",
            Self::Stopping => "Stopping",
        }
    }
}

pub enum Control {
    Service(usize, Status),
    Action(Phase),
    Minimize,
    Close,
}

struct Typeface([HANDLE; 3]);

impl Typeface {
    fn load() -> Self {
        let fonts: [&[u8]; 3] = [
            include_bytes!("../assets/inter/Inter-Regular.ttf"),
            include_bytes!("../assets/inter/Inter-Medium.ttf"),
            include_bytes!("../assets/inter/Inter-SemiBold.ttf"),
        ];
        Self(fonts.map(|font| {
            let mut count = 0;
            unsafe {
                AddFontMemResourceEx(
                    font.as_ptr().cast_mut().cast(),
                    font.len() as u32,
                    null(),
                    (&raw mut count).cast_const(),
                )
            }
        }))
    }
}

impl Drop for Typeface {
    fn drop(&mut self) {
        for handle in self.0.into_iter().filter(|handle| !handle.is_null()) {
            unsafe { RemoveFontMemResourceEx(handle) };
        }
    }
}

pub struct View {
    dpi: i32,
    pub heading: HFONT,
    body: HFONT,
    medium: HFONT,
    _typeface: Typeface,
}

impl View {
    pub fn new(dpi: i32) -> Self {
        let typeface = Typeface::load();
        let font = |size, weight, face| unsafe {
            CreateFontW(
                -scale(dpi, size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                wide(face).as_ptr(),
            )
        };
        Self {
            dpi,
            heading: font(
                16,
                600,
                if typeface.0[2].is_null() {
                    "Segoe UI Semibold"
                } else {
                    "Inter SemiBold"
                },
            ),
            body: font(
                14,
                400,
                if typeface.0[0].is_null() {
                    "Segoe UI"
                } else {
                    "Inter"
                },
            ),
            medium: font(
                14,
                500,
                if typeface.0[1].is_null() {
                    "Segoe UI"
                } else {
                    "Inter Medium"
                },
            ),
            _typeface: typeface,
        }
    }

    pub fn px(&self, value: i32) -> i32 {
        scale(self.dpi, value)
    }

    pub fn frame(&self, hwnd: HWND) {
        unsafe {
            let corner = DWMWCP_ROUND;
            let result = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&corner as *const i32).cast(),
                size_of_val(&corner) as u32,
            );
            if result < 0 {
                let mut bounds = RECT::default();
                if GetWindowRect(hwnd, &mut bounds) != 0 {
                    let diameter = self.px(16);
                    let region = CreateRoundRectRgn(
                        0,
                        0,
                        bounds.right - bounds.left,
                        bounds.bottom - bounds.top,
                        diameter,
                        diameter,
                    );
                    if SetWindowRgn(hwnd, region, 1) == 0 {
                        DeleteObject(region);
                    }
                }
            }
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                (&BORDER as *const COLORREF).cast(),
                size_of_val(&BORDER) as u32,
            );
        }
    }

    pub fn draw(
        &self,
        item: &DRAWITEMSTRUCT,
        control: Control,
        hover: bool,
        elapsed: Duration,
        animate: bool,
    ) {
        paint_buffered(item.hDC, item.rcItem, |dc| {
            self.draw_control(dc, item, control, hover, elapsed, animate);
        });
    }

    fn draw_control(
        &self,
        dc: HDC,
        item: &DRAWITEMSTRUCT,
        control: Control,
        hover: bool,
        elapsed: Duration,
        animate: bool,
    ) {
        let pressed = item.itemState & ODS_SELECTED != 0;
        let focused = item.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS;
        let w = item.rcItem.right;
        let h = item.rcItem.bottom;
        let p = |value| self.px(value);
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let inset = |n| rect(p(n), p(n), w - p(n), h - p(n));

        unsafe {
            FillRect(dc, &item.rcItem, black_brush());
            SetBkMode(dc, TRANSPARENT as i32);
            SelectObject(dc, self.body);
        }

        match control {
            Control::Service(index, status) => {
                let color = match status {
                    Status::On => GREEN,
                    Status::Off => RED,
                    _ if animate => {
                        let angle = elapsed.as_secs_f32() / 1.2 * std::f32::consts::TAU;
                        let gray = (133.0 + 30.0 * angle.cos()) as u8;
                        rgb(gray, gray, gray)
                    }
                    _ => SUBTLE,
                };
                Canvas::new(dc).dot(p(5), h / 2, p(4), color);
                text(dc, SERVICES[index], rect(p(17), 0, w, h), INK, DT_LEFT);
            }
            Control::Action(phase) => {
                let (top, bottom, ring, ink) = match phase {
                    Phase::Stopped if pressed => {
                        (rgb(36, 105, 220), rgb(4, 94, 222), rgb(4, 80, 188), INK)
                    }
                    Phase::Stopped if hover => {
                        (rgb(92, 146, 236), rgb(4, 94, 222), rgb(4, 80, 188), INK)
                    }
                    Phase::Stopped => (rgb(56, 121, 229), rgb(4, 94, 222), rgb(4, 80, 188), INK),
                    Phase::Starting => (
                        rgb(28, 61, 115),
                        rgb(2, 47, 111),
                        rgb(2, 40, 94),
                        rgb(199, 212, 235),
                    ),
                    Phase::Running if pressed => {
                        (rgb(237, 36, 45), rgb(231, 0, 11), rgb(198, 0, 7), INK)
                    }
                    Phase::Running if hover => {
                        (rgb(249, 111, 105), rgb(231, 0, 11), rgb(198, 0, 7), INK)
                    }
                    Phase::Running => (rgb(243, 66, 64), rgb(231, 0, 11), rgb(198, 0, 7), INK),
                    Phase::Stopping => (
                        rgb(122, 33, 32),
                        rgb(116, 0, 6),
                        rgb(99, 0, 4),
                        rgb(240, 208, 209),
                    ),
                };
                let mut label_area = inset(2);
                unsafe { SelectObject(dc, self.medium) };
                let width = text_width(dc, phase.label());
                {
                    let canvas = Canvas::new(dc);
                    canvas.rounded(inset(1), p(8), Some((top, bottom)), Some(ring));
                    if focused {
                        canvas.rounded(inset(3), p(6), None, Some(FOCUS));
                    }
                    if phase.busy() {
                        let spinner_x = (w - width - p(18)) / 2 + p(6);
                        let angle = if animate {
                            elapsed.as_secs_f32() / 0.8 * 360.0 % 360.0
                        } else {
                            0.0
                        };
                        canvas.arc(spinner_x, h / 2, p(5), p(2), angle, ink);
                        label_area.left += p(18);
                    }
                }
                text(dc, phase.label(), label_area, ink, DT_CENTER);
            }
            Control::Minimize | Control::Close => {
                let canvas = Canvas::new(dc);
                if hover || pressed || focused {
                    let background = (hover || pressed).then_some((TINT, TINT));
                    canvas.rounded(inset(1), p(8), background, focused.then_some(FOCUS));
                }
                let x = w / 2;
                let y = h / 2;
                let offset = p(5);
                let width = p(1);
                if matches!(control, Control::Minimize) {
                    canvas.stroke(&[(x - offset, y), (x + offset, y)], width, INK);
                } else {
                    canvas.stroke(
                        &[(x - offset, y - offset), (x + offset, y + offset)],
                        width,
                        INK,
                    );
                    canvas.stroke(
                        &[(x + offset, y - offset), (x - offset, y + offset)],
                        width,
                        INK,
                    );
                }
            }
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        for font in [self.heading, self.body, self.medium] {
            unsafe { DeleteObject(font) };
        }
    }
}

fn scale(dpi: i32, value: i32) -> i32 {
    (value * dpi + 48) / 96
}

fn text(dc: HDC, value: &str, mut rect: RECT, color: COLORREF, align: u32) {
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            wide(value).as_ptr(),
            -1,
            &mut rect,
            align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}

fn text_width(dc: HDC, value: &str) -> i32 {
    let wide_value = wide(value);
    let mut size = SIZE::default();
    unsafe {
        GetTextExtentPoint32W(
            dc,
            wide_value.as_ptr(),
            wide_value.len() as i32 - 1,
            &mut size,
        )
    };
    size.cx
}

pub fn animations_enabled() -> bool {
    let mut enabled: i32 = 0;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        ) != 0
            && enabled != 0
    }
}

pub fn black_brush() -> HBRUSH {
    unsafe { GetStockObject(BLACK_BRUSH) as HBRUSH }
}

pub fn center(width: i32, height: i32) -> (i32, i32) {
    let mut work = RECT::default();
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
    }
    (
        work.left + (work.right - work.left - width).max(0) / 2,
        work.top + (work.bottom - work.top - height).max(0) / 2,
    )
}
