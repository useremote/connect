//! Paints a laid-out Kumo tree into a tiny-skia pixmap.
//!
//! It follows `kumo::render::svg` step for step (shadows, ring, background, gradient, inset shadows, border,
//! inset ring, clipped children, outline), so a frame matches the SVG export. Text is filled from Inter's glyph
//! outlines, icons from Phosphor's path data and vector nodes (charts, logos, the loader) through resvg.

use crate::blur;
use kumo::color::Color;
use kumo::layout::{BoxPaint, Kind, Laid, Rect};
use kumo::text::{self, TextStyle};
use kumo::Mode;
use std::collections::HashMap;
use tiny_skia::{
    FillRule, GradientStop, LinearGradient, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Point, Shader, SpreadMode,
    Stroke, StrokeDash, Transform,
};

static LCD_TEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TEXT_GAMMA: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000); // 1.0

/// Draw text with subpixel (LCD) antialiasing over opaque pixels, as Chromium and DirectWrite do on Windows, with
/// coverage raised to `1 / gamma` (above 1 darkens light-on-dark stems toward what DirectWrite draws).
pub fn set_lcd_text(on: bool, gamma: f32) {
    LCD_TEXT.store(on, std::sync::atomic::Ordering::Relaxed);
    TEXT_GAMMA.store(gamma.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// FreeType's default LCD filter: five taps over the subpixels, summing to 256.
const LCD_FILTER: [u32; 5] = [8, 77, 86, 77, 8];

/// Parsed paths and vector trees, kept between frames.
#[derive(Default)]
pub struct Cache {
    icons: HashMap<(String, u8), Option<Path>>,
    vectors: HashMap<String, Option<resvg::usvg::Tree>>,
}

/// One frame: where to paint and at what scale.
pub struct Painter<'a> {
    pub pixmap: &'a mut Pixmap,
    /// Device pixels per layout pixel.
    pub scale: f32,
    pub mode: Mode,
    pub cache: &'a mut Cache,
    /// Seconds since the window opened, for the loader's spin.
    pub time: f32,
}

pub(crate) fn color(c: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba(c.r.clamp(0.0, 1.0), c.g.clamp(0.0, 1.0), c.b.clamp(0.0, 1.0), c.a.clamp(0.0, 1.0))
        .unwrap_or(tiny_skia::Color::TRANSPARENT)
}

pub(crate) fn solid(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color(c));
    p.anti_alias = true;
    p
}

fn grow(r: Rect, d: f32) -> Rect {
    Rect { x: r.x - d, y: r.y - d, w: r.w + 2.0 * d, h: r.h + 2.0 * d }
}

fn grow_radii(radii: [f32; 4], d: f32) -> [f32; 4] {
    radii.map(|v| if v > 0.0 { (v + d).max(0.0) } else { 0.0 })
}

/// Kappa for a quarter circle drawn as one cubic.
const K: f32 = 0.552_284_8;

/// A rounded rectangle with per-corner radii (tl, tr, br, bl), clamped as `kumo::render::svg::rrect` does.
pub(crate) fn push_rrect(pb: &mut PathBuilder, r: Rect, radii: [f32; 4]) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let max = (r.w.min(r.h) / 2.0).max(0.0);
    let [tl, tr, br, bl] = radii.map(|v| v.clamp(0.0, max));
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    pb.move_to(x + tl, y);
    pb.line_to(x + w - tr, y);
    if tr > 0.0 {
        pb.cubic_to(x + w - tr + tr * K, y, x + w, y + tr - tr * K, x + w, y + tr);
    }
    pb.line_to(x + w, y + h - br);
    if br > 0.0 {
        pb.cubic_to(x + w, y + h - br + br * K, x + w - br + br * K, y + h, x + w - br, y + h);
    }
    pb.line_to(x + bl, y + h);
    if bl > 0.0 {
        pb.cubic_to(x + bl - bl * K, y + h, x, y + h - bl + bl * K, x, y + h - bl);
    }
    pb.line_to(x, y + tl);
    if tl > 0.0 {
        pb.cubic_to(x, y + tl - tl * K, x + tl - tl * K, y, x + tl, y);
    }
    pb.close();
}

pub(crate) fn rrect(r: Rect, radii: [f32; 4]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    push_rrect(&mut pb, r, radii);
    pb.finish()
}

/// Outer minus inner, filled even-odd: rings, borders and outlines.
fn band(outer: (Rect, [f32; 4]), inner: (Rect, [f32; 4])) -> Option<Path> {
    let mut pb = PathBuilder::new();
    push_rrect(&mut pb, outer.0, outer.1);
    push_rrect(&mut pb, inner.0, inner.1);
    pb.finish()
}

/// Glyph outlines in font units into a path builder, placed at a pen position.
struct GlyphSink<'a> {
    pb: &'a mut PathBuilder,
    scale: f32,
    x: f32,
    y: f32,
}

impl ttf_parser::OutlineBuilder for GlyphSink<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(self.x + x * self.scale, self.y - y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(self.x + x * self.scale, self.y - y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(self.x + x1 * self.scale, self.y - y1 * self.scale, self.x + x * self.scale, self.y - y * self.scale);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(
            self.x + x1 * self.scale,
            self.y - y1 * self.scale,
            self.x + x2 * self.scale,
            self.y - y2 * self.scale,
            self.x + x * self.scale,
            self.y - y * self.scale,
        );
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

/// The outline of a run of text with its baseline at (x, y), in layout pixels.
pub fn text_path(s: &str, ts: &TextStyle, x: f32, y: f32) -> Option<Path> {
    let face = ts.font.face();
    let scale = ts.size / face.units_per_em() as f32;
    let mut pb = PathBuilder::new();
    text::glyphs(s, ts, x, |g, gx| {
        let mut sink = GlyphSink { pb: &mut pb, scale, x: gx, y };
        let _ = face.outline_glyph(g, &mut sink);
    });
    pb.finish()
}

/// SVG path data (absolute or relative, arcs included) as a tiny-skia path.
pub fn parse_svg_path(d: &str) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for seg in svgtypes::SimplifyingPathParser::from(d) {
        match seg.ok()? {
            svgtypes::SimplePathSegment::MoveTo { x, y } => pb.move_to(x as f32, y as f32),
            svgtypes::SimplePathSegment::LineTo { x, y } => pb.line_to(x as f32, y as f32),
            svgtypes::SimplePathSegment::Quadratic { x1, y1, x, y } => pb.quad_to(x1 as f32, y1 as f32, x as f32, y as f32),
            svgtypes::SimplePathSegment::CurveTo { x1, y1, x2, y2, x, y } => {
                pb.cubic_to(x1 as f32, y1 as f32, x2 as f32, y2 as f32, x as f32, y as f32)
            }
            svgtypes::SimplePathSegment::ClosePath => pb.close(),
        }
    }
    pb.finish()
}

/// Kumo's loader keeps its SMIL animation, which resvg does not play: write out the frame for time `t`.
fn animate_loader(body: &str, t: f32) -> String {
    if !body.contains("animateTransform") {
        return body.to_string();
    }
    let angle = (t / 2.0).fract() * 360.0;
    // Dash length and offset: 0 to 0.5 grows the dash, 0.5 to 1 moves it along (keyTimes 0;0.5;1 over 1.5 s).
    let p = (t / 1.5).fract();
    let (dash, offset) = if p < 0.5 {
        let k = p / 0.5;
        (42.0 * k, -16.0 * k)
    } else {
        let k = (p - 0.5) / 0.5;
        (42.0, -16.0 - 43.0 * k)
    };
    format!(
        r#"<g stroke="currentColor" transform="rotate({angle} 12 12)"><circle cx="12" cy="12" r="9.5" fill="none" stroke-width="2" stroke-linecap="round" stroke-dasharray="{dash} 150" stroke-dashoffset="{offset}"/><circle cx="12" cy="12" r="9.5" fill="none" opacity=".1" stroke-width="2" stroke-linecap="round"/></g>"#
    )
    .replace("currentColor", &extract_color(body))
}

/// The color a vector body was resolved with (`stroke="#rrggbb"` once `currentColor` is replaced).
fn extract_color(body: &str) -> String {
    body.split("stroke=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("#000").to_string()
}

impl Painter<'_> {
    fn base(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    fn fill(&mut self, path: &Path, c: Color, rule: FillRule, ts: Transform, mask: Option<&Mask>) {
        if c.a <= 0.0 {
            return;
        }
        self.pixmap.fill_path(path, &solid(c), rule, ts, mask);
    }

    /// Text: grayscale, or subpixel where the pixels under it are opaque (see [`set_lcd_text`]).
    fn fill_text(&mut self, path: &Path, c: Color, ts: Transform, mask: Option<&Mask>) {
        use std::sync::atomic::Ordering::Relaxed;
        if c.a <= 0.0 {
            return;
        }
        let gamma = f32::from_bits(TEXT_GAMMA.load(Relaxed));
        let lcd = LCD_TEXT.load(Relaxed);
        if !lcd && (gamma - 1.0).abs() < 1e-3 {
            return self.fill(path, c, FillRule::Winding, ts, mask);
        }
        let Some(b) = path.bounds().transform(ts) else { return };
        let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let x0 = (b.left().floor() as i32 - 1).max(0);
        let y0 = (b.top().floor() as i32 - 1).max(0);
        let x1 = (b.right().ceil() as i32 + 1).min(pw);
        let y1 = (b.bottom().ceil() as i32 + 1).min(ph);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let sub = if lcd { 3 } else { 1 };
        let Some(mut cov) = Mask::new(w * sub, h) else { return };
        let t = Transform::from_row(sub as f32, 0.0, 0.0, 1.0, -(x0 as f32) * sub as f32, -(y0 as f32)).pre_concat(ts);
        cov.fill_path(path, FillRule::Winding, true, t);
        let cd = cov.data();
        let fg = [c.r * 255.0, c.g * 255.0, c.b * 255.0];
        let shape = |v: f32| if (gamma - 1.0).abs() < 1e-3 { v } else { v.powf(1.0 / gamma) };
        let stride = (w * sub) as i32;
        let data = self.pixmap.data_mut();
        for yy in 0..h as i32 {
            let row = &cd[(yy * stride) as usize..((yy + 1) * stride) as usize];
            for xx in 0..w as i32 {
                let (dx, dy) = (x0 + xx, y0 + yy);
                let clip = mask.map_or(1.0, |m| m.data()[(dy * pw + dx) as usize] as f32 / 255.0);
                if clip <= 0.0 {
                    continue;
                }
                let at = |s: i32| -> f32 {
                    if !lcd {
                        return row[s as usize] as f32 / 255.0;
                    }
                    let mut acc = 0u32;
                    for (k, wgt) in LCD_FILTER.iter().enumerate() {
                        let i = s + k as i32 - 2;
                        if i >= 0 && i < stride {
                            acc += row[i as usize] as u32 * wgt;
                        }
                    }
                    acc as f32 / (256.0 * 255.0)
                };
                let base = xx * sub as i32;
                let cv = if lcd { [at(base), at(base + 1), at(base + 2)] } else { let v = at(base); [v, v, v] };
                if cv.iter().all(|v| *v <= 0.0) {
                    continue;
                }
                let i = ((dy * pw + dx) * 4) as usize;
                let px = &mut data[i..i + 4];
                let a = c.a * clip;
                if px[3] == 255 {
                    for ch in 0..3 {
                        let k = shape(cv[ch]) * a;
                        let d = px[ch] as f32;
                        px[ch] = (d + (fg[ch] - d) * k).round().clamp(0.0, 255.0) as u8;
                    }
                } else {
                    // Over transparent pixels (a layer), grayscale and premultiplied.
                    let k = shape((cv[0] + cv[1] + cv[2]) / 3.0) * a;
                    for ch in 0..3 {
                        px[ch] = (px[ch] as f32 * (1.0 - k) + fg[ch] * k).round().clamp(0.0, 255.0) as u8;
                    }
                    px[3] = (px[3] as f32 * (1.0 - k) + 255.0 * k).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Paint a laid-out tree. `origin` offsets it (for overlays laid out on their own).
    pub fn paint(&mut self, n: &Laid) {
        let ts = self.base();
        self.node(n, ts, None);
    }

    pub fn paint_at(&mut self, n: &Laid, dx: f32, dy: f32, mask: Option<&Mask>) {
        let ts = self.base().pre_translate(dx, dy);
        self.node(n, ts, mask);
    }

    fn node(&mut self, n: &Laid, ts: Transform, mask: Option<&Mask>) {
        match &n.kind {
            Kind::Box(b) => self.paint_box(n, b, ts, mask),
            Kind::Para(p) => {
                for piece in &p.pieces {
                    let run = &p.runs[piece.run];
                    if piece.text.trim().is_empty() {
                        continue;
                    }
                    let mut tstyle = run.ts;
                    tstyle.line_height = p.line_height;
                    if let Some(path) = text_path(&piece.text, &tstyle, piece.x, piece.baseline) {
                        self.fill_text(&path, run.color, ts, mask);
                    }
                    if run.underline {
                        let y = piece.baseline + tstyle.size * 0.12;
                        if let Some(r) = tiny_skia::Rect::from_xywh(piece.x, y, piece.width, 1.0) {
                            self.pixmap.fill_rect(r, &solid(run.color), ts, mask);
                        }
                    }
                }
            }
            Kind::Icon { name, weight, color } => {
                let key = (name.clone(), *weight as u8);
                let path = self
                    .cache
                    .icons
                    .entry(key)
                    .or_insert_with(|| kumo::gen_icon_path(name, *weight).and_then(parse_svg_path))
                    .clone();
                if let Some(path) = path {
                    let s = n.rect.w / 256.0;
                    let t = ts.pre_translate(n.rect.x, n.rect.y).pre_scale(s, n.rect.h / 256.0);
                    self.fill(&path, *color, FillRule::Winding, t, mask);
                }
            }
            Kind::Vector { view_box, body, color } => self.vector(n.rect, *view_box, body, *color, ts, mask),
        }
    }

    fn vector(&mut self, r: Rect, vb: (f32, f32, f32, f32), body: &str, c: Color, ts: Transform, mask: Option<&Mask>) {
        let body = kumo::render::svg::resolve_vector_css(&body.replace("currentColor", &c.hex()), self.mode);
        let animated = body.contains("animateTransform");
        let body = if animated { animate_loader(&body, self.time) } else { body };
        let doc = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{} {} {} {}" overflow="visible">{body}</svg>"#,
            r.w, r.h, vb.0, vb.1, vb.2, vb.3
        );
        let parse = |doc: &str| resvg::usvg::Tree::from_str(doc, &resvg::usvg::Options::default()).ok();
        let tree = if animated {
            parse(&doc)
        } else {
            self.cache.vectors.entry(doc.clone()).or_insert_with(|| parse(&doc)).clone()
        };
        let Some(tree) = tree else { return };
        let t = ts.pre_translate(r.x, r.y);
        match mask {
            None => resvg::render(&tree, t, &mut self.pixmap.as_mut()),
            Some(m) => {
                // resvg takes no mask: draw into a layer and composite it through the mask.
                let Some(mut layer) = Pixmap::new(self.pixmap.width(), self.pixmap.height()) else { return };
                resvg::render(&tree, t, &mut layer.as_mut());
                self.pixmap.draw_pixmap(0, 0, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(m));
            }
        }
    }

    /// A shape filled with `c` and blurred with a Gaussian of `sigma` layout pixels.
    fn blurred(&mut self, path: &Path, c: Color, rule: FillRule, sigma: f32, ts: Transform, mask: Option<&Mask>) {
        let sd = sigma * ts.sx.abs().max(ts.sy.abs());
        let Some(bounds) = path.clone().transform(ts).map(|p| p.bounds()) else { return };
        let pad = (sd * 3.0).ceil() + 2.0;
        let x0 = (bounds.left() - pad).floor();
        let y0 = (bounds.top() - pad).floor();
        let w = ((bounds.right() + pad).ceil() - x0).max(1.0) as u32;
        let h = ((bounds.bottom() + pad).ceil() - y0).max(1.0) as u32;
        if w > 8192 || h > 8192 {
            return;
        }
        let Some(mut layer) = Pixmap::new(w, h) else { return };
        layer.fill_path(path, &solid(c), rule, ts.post_translate(-x0, -y0), None);
        blur::gaussian(&mut layer, sd);
        self.pixmap.draw_pixmap(x0 as i32, y0 as i32, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), mask);
    }

    fn paint_box(&mut self, n: &Laid, b: &BoxPaint, ts: Transform, mask: Option<&Mask>) {
        let r = n.rect;
        // Opacity groups paint into a layer first.
        if b.opacity < 0.999 {
            // A backdrop blur belongs to the group, so the faded box shows the blurred backdrop over the sharp one.
            let layer = if b.backdrop_blur > 0.0 {
                let mut copy = self.pixmap.clone();
                backdrop(&mut copy, r, ts, b.backdrop_blur);
                Some(copy)
            } else {
                Pixmap::new(self.pixmap.width(), self.pixmap.height())
            };
            let Some(mut layer) = layer else { return };
            {
                let mut sub = Painter { pixmap: &mut layer, scale: self.scale, mode: self.mode, cache: self.cache, time: self.time };
                let mut inner = b.clone();
                inner.opacity = 1.0;
                inner.backdrop_blur = 0.0;
                sub.paint_box(n, &inner, ts, mask);
            }
            let paint = PixmapPaint { opacity: b.opacity.clamp(0.0, 1.0), ..Default::default() };
            self.pixmap.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
            return;
        }
        if b.backdrop_blur > 0.0 {
            backdrop(self.pixmap, r, ts, b.backdrop_blur);
        }
        let mut ts = ts;
        let tx = b.translate.0 + b.translate_pct.0 / 100.0 * r.w;
        let ty = b.translate.1 + b.translate_pct.1 / 100.0 * r.h;
        if tx != 0.0 || ty != 0.0 {
            ts = ts.pre_translate(tx, ty);
        }
        if b.rotate != 0.0 {
            ts = ts.pre_concat(Transform::from_rotate_at(b.rotate, r.x + r.w / 2.0, r.y + r.h / 2.0));
        }
        if b.visible {
            for s in b.shadows.iter().rev().filter(|s| !s.inset && !s.color.is_transparent()) {
                let sr = grow(Rect { x: r.x + s.x, y: r.y + s.y, ..r }, s.spread);
                if let Some(path) = rrect(sr, grow_radii(b.radius, s.spread)) {
                    if s.blur > 0.0 {
                        self.blurred(&path, s.color, FillRule::Winding, s.blur / 2.0, ts, mask);
                    } else {
                        self.fill(&path, s.color, FillRule::Winding, ts, mask);
                    }
                }
            }
            if b.ring > 0.0 && !b.ring_inset && !b.ring_color.is_transparent() {
                if let Some(path) = band((grow(r, b.ring), grow_radii(b.radius, b.ring)), (r, b.radius)) {
                    self.fill(&path, b.ring_color, FillRule::EvenOdd, ts, mask);
                }
            }
            if let Some(bg) = b.bg {
                if let Some(path) = rrect(r, b.radius) {
                    self.fill(&path, bg, FillRule::Winding, ts, mask);
                }
            }
            if let Some((angle, stops)) = &b.gradient {
                // The SVG export's objectBoundingBox gradient line, through the box center.
                let rad = (angle - 90.0).to_radians();
                let (dx, dy) = (rad.cos() / 2.0, rad.sin() / 2.0);
                let p0 = Point::from_xy(r.x + (0.5 - dx) * r.w, r.y + (0.5 - dy) * r.h);
                let p1 = Point::from_xy(r.x + (0.5 + dx) * r.w, r.y + (0.5 + dy) * r.h);
                let gs: Vec<GradientStop> = stops
                    .iter()
                    .enumerate()
                    .map(|(i, c)| GradientStop::new(if stops.len() == 1 { 0.0 } else { i as f32 / (stops.len() - 1) as f32 }, color(*c)))
                    .collect();
                let shader = if gs.len() == 1 {
                    Some(Shader::SolidColor(color(stops[0])))
                } else {
                    LinearGradient::new(p0, p1, gs, SpreadMode::Pad, Transform::identity())
                };
                if let (Some(shader), Some(path)) = (shader, rrect(r, b.radius)) {
                    let paint = Paint { shader, anti_alias: true, ..Default::default() };
                    self.pixmap.fill_path(&path, &paint, FillRule::Winding, ts, mask);
                }
            }
            for s in b.shadows.iter().filter(|s| s.inset && !s.color.is_transparent()) {
                let clip = self.clip_mask(r, b.radius, ts, mask);
                let inner = Rect { x: r.x + s.x + s.spread, y: r.y + s.y + s.spread, w: r.w - 2.0 * s.spread, h: r.h - 2.0 * s.spread };
                if let Some(path) = band((grow(r, 20.0 + s.blur), grow_radii(b.radius, 20.0)), (inner, b.radius)) {
                    if s.blur > 0.0 {
                        self.blurred(&path, s.color, FillRule::EvenOdd, s.blur / 2.0, ts, clip.as_ref());
                    } else {
                        self.fill(&path, s.color, FillRule::EvenOdd, ts, clip.as_ref());
                    }
                }
            }
            if b.border.iter().any(|w| *w > 0.0) && !b.border_color.is_transparent() {
                self.border(r, b, ts, mask);
            }
            if b.ring > 0.0 && b.ring_inset && !b.ring_color.is_transparent() {
                if let Some(path) = band((r, b.radius), (grow(r, -b.ring), grow_radii(b.radius, -b.ring))) {
                    self.fill(&path, b.ring_color, FillRule::EvenOdd, ts, mask);
                }
            }
        }
        let clipped = if b.clip { self.clip_mask(r, b.radius, ts, mask) } else { None };
        let child_mask = clipped.as_ref().or(mask);
        let mut order: Vec<&Laid> = n.children.iter().collect();
        order.sort_by_key(|c| match &c.kind {
            Kind::Box(cb) if cb.positioned => (1, cb.z),
            _ => (0, 0),
        });
        for c in order {
            if !b.visible && matches!(&c.kind, Kind::Para(_) | Kind::Icon { .. }) {
                continue;
            }
            self.node(c, ts, child_mask);
        }
        if b.visible && b.outline > 0.0 && !b.outline_color.is_transparent() {
            let o = b.outline_offset;
            if let Some(path) = band((grow(r, o + b.outline), grow_radii(b.radius, o + b.outline)), (grow(r, o), grow_radii(b.radius, o))) {
                self.fill(&path, b.outline_color, FillRule::EvenOdd, ts, mask);
            }
        }
    }

    /// A mask of the rounded box, intersected with the current one.
    fn clip_mask(&self, r: Rect, radii: [f32; 4], ts: Transform, mask: Option<&Mask>) -> Option<Mask> {
        let path = rrect(r, radii)?;
        match mask {
            Some(m) => {
                let mut m = m.clone();
                m.intersect_path(&path, FillRule::Winding, true, ts);
                Some(m)
            }
            None => {
                let mut m = Mask::new(self.pixmap.width(), self.pixmap.height())?;
                m.fill_path(&path, FillRule::Winding, true, ts);
                Some(m)
            }
        }
    }

    fn border(&mut self, r: Rect, b: &BoxPaint, ts: Transform, mask: Option<&Mask>) {
        let [t, rt, bt, l] = b.border;
        if b.border_dashed {
            let w = t.max(rt).max(bt).max(l);
            let inset = Rect { x: r.x + w / 2.0, y: r.y + w / 2.0, w: r.w - w, h: r.h - w };
            if let Some(path) = rrect(inset, grow_radii(b.radius, -w / 2.0)) {
                let stroke = Stroke { width: w, dash: StrokeDash::new(vec![w * 3.0, w * 2.0], 0.0), ..Default::default() };
                self.pixmap.stroke_path(&path, &solid(b.border_color), &stroke, ts, mask);
            }
            return;
        }
        if t == rt && t == bt && t == l {
            if let Some(path) = band((r, b.radius), (grow(r, -t), grow_radii(b.radius, -t))) {
                self.fill(&path, b.border_color, FillRule::EvenOdd, ts, mask);
            }
            return;
        }
        let clip = self.clip_mask(r, b.radius, ts, mask);
        let mut pb = PathBuilder::new();
        let mut side = |x: f32, y: f32, w: f32, h: f32| {
            if let Some(rr) = tiny_skia::Rect::from_xywh(x, y, w, h) {
                pb.push_rect(rr);
            }
        };
        if t > 0.0 {
            side(r.x, r.y, r.w, t);
        }
        if bt > 0.0 {
            side(r.x, r.y + r.h - bt, r.w, bt);
        }
        if l > 0.0 {
            side(r.x, r.y, l, r.h);
        }
        if rt > 0.0 {
            side(r.x + r.w - rt, r.y, rt, r.h);
        }
        if let Some(path) = pb.finish() {
            self.fill(&path, b.border_color, FillRule::Winding, ts, clip.as_ref());
        }
    }
}

/// Lay out nothing, paint a tree: a new pixmap of the tree's size at `scale`, on `background`.
/// `backdrop-filter: blur(radius)` over the device pixels under `r`.
fn backdrop(pixmap: &mut Pixmap, r: Rect, ts: Transform, radius: f32) {
    let x0 = (r.x * ts.sx + ts.tx).floor().max(0.0);
    let y0 = (r.y * ts.sy + ts.ty).floor().max(0.0);
    let x1 = ((r.x + r.w) * ts.sx + ts.tx).ceil().max(x0);
    let y1 = ((r.y + r.h) * ts.sy + ts.ty).ceil().max(y0);
    crate::blur::gaussian_region(pixmap, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32, radius * ts.sx);
}

pub fn render(laid: &Laid, scale: f32, mode: Mode, background: Option<Color>, cache: &mut Cache) -> Option<Pixmap> {
    let w = (laid.rect.w * scale).ceil().max(1.0) as u32;
    let h = (laid.rect.h * scale).ceil().max(1.0) as u32;
    let mut pixmap = Pixmap::new(w, h)?;
    if let Some(bg) = background {
        pixmap.fill(color(bg));
    }
    Painter { pixmap: &mut pixmap, scale, mode, cache, time: 0.0 }.paint(laid);
    Some(pixmap)
}
