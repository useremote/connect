use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::{Gdi::*, GdiPlus::*};

pub struct PaintSession(usize);

impl PaintSession {
    pub fn start() -> Option<Self> {
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        (unsafe { GdiplusStartup(&mut token, &input, null_mut()) } == Ok).then_some(Self(token))
    }
}

impl Drop for PaintSession {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) };
    }
}

// Present the completed control at once so animation never exposes an erased label.
pub fn paint_buffered(target: HDC, bounds: RECT, paint: impl FnOnce(HDC)) {
    let width = bounds.right - bounds.left;
    let height = bounds.bottom - bounds.top;
    unsafe {
        let buffer = CreateCompatibleDC(target);
        if buffer.is_null() {
            paint(target);
            return;
        }
        let bitmap = CreateCompatibleBitmap(target, width, height);
        if bitmap.is_null() {
            DeleteDC(buffer);
            paint(target);
            return;
        }
        let previous = SelectObject(buffer, bitmap);
        SetViewportOrgEx(buffer, -bounds.left, -bounds.top, null_mut());
        paint(buffer);
        BitBlt(
            target,
            bounds.left,
            bounds.top,
            width,
            height,
            buffer,
            bounds.left,
            bounds.top,
            SRCCOPY,
        );
        SelectObject(buffer, previous);
        DeleteObject(bitmap);
        DeleteDC(buffer);
    }
}

pub struct Canvas(*mut GpGraphics);

impl Canvas {
    pub fn new(dc: HDC) -> Self {
        let mut graphics = null_mut();
        unsafe {
            GdipCreateFromHDC(dc, &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias8x8);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        }
        Self(graphics)
    }

    pub fn dot(&self, x: i32, y: i32, radius: i32, color: COLORREF) {
        unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill(argb(color), &mut brush);
            GdipFillEllipseI(
                self.0,
                brush.cast(),
                x - radius,
                y - radius,
                radius * 2,
                radius * 2,
            );
            GdipDeleteBrush(brush.cast());
        }
    }

    pub fn arc(&self, x: i32, y: i32, radius: i32, width: i32, angle: f32, color: COLORREF) {
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(argb(color), width as f32, UnitPixel, &mut pen);
            GdipSetPenStartCap(pen, LineCapRound);
            GdipSetPenEndCap(pen, LineCapRound);
            GdipDrawArc(
                self.0,
                pen,
                (x - radius) as f32,
                (y - radius) as f32,
                (radius * 2) as f32,
                (radius * 2) as f32,
                angle,
                250.0,
            );
            GdipDeletePen(pen);
        }
    }

    pub fn stroke(&self, points: &[(i32, i32)], width: i32, color: COLORREF) {
        let points: Vec<_> = points.iter().map(|&(x, y)| Point { X: x, Y: y }).collect();
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(argb(color), width as f32, UnitPixel, &mut pen);
            GdipSetPenStartCap(pen, LineCapRound);
            GdipSetPenEndCap(pen, LineCapRound);
            GdipDrawLinesI(self.0, pen, points.as_ptr(), points.len() as i32);
            GdipDeletePen(pen);
        }
    }

    pub fn rounded(
        &self,
        bounds: RECT,
        radius: i32,
        fill: Option<(COLORREF, COLORREF)>,
        border: Option<COLORREF>,
    ) {
        unsafe {
            let mut path = null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            let RECT {
                left,
                top,
                right,
                bottom,
            } = bounds;
            let diameter = radius * 2;
            for (x, y, angle) in [
                (left, top, 180.0),
                (right - diameter, top, 270.0),
                (right - diameter, bottom - diameter, 0.0),
                (left, bottom - diameter, 90.0),
            ] {
                GdipAddPathArcI(path, x, y, diameter, diameter, angle, 90.0);
            }
            GdipClosePathFigure(path);
            if let Some((top_color, bottom_color)) = fill {
                if top_color == bottom_color {
                    let mut brush = null_mut();
                    GdipCreateSolidFill(argb(top_color), &mut brush);
                    GdipFillPath(self.0, brush.cast(), path);
                    GdipDeleteBrush(brush.cast());
                } else {
                    let mut brush = null_mut();
                    let start = Point { X: left, Y: top };
                    let end = Point { X: left, Y: bottom };
                    GdipCreateLineBrushI(
                        &start,
                        &end,
                        argb(top_color),
                        argb(bottom_color),
                        WrapModeTileFlipY,
                        &mut brush,
                    );
                    GdipFillPath(self.0, brush.cast(), path);
                    GdipDeleteBrush(brush.cast());
                }
            }
            if let Some(border) = border {
                let mut pen = null_mut();
                GdipCreatePen1(argb(border), 1.0, UnitPixel, &mut pen);
                GdipDrawPath(self.0, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.0) };
    }
}

const fn argb(color: COLORREF) -> u32 {
    0xff000000 | ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff)
}
