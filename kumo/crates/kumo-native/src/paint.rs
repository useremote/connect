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

/// Parsed paths, vector trees and blurs, kept between frames.
#[derive(Default)]
pub struct Cache {
    icons: HashMap<(String, u8), Option<Path>>,
    vectors: HashMap<String, Option<resvg::usvg::Tree>>,
    shadows: HashMap<ShadowKey, Pixmap>,
    shadow_bytes: usize,
    /// The last blurred backdrop, by what was under it.
    backdrop: Option<(u64, Pixmap)>,
    pixels: u64,
}

/// A blurred shape: its geometry to 1/16 device pixel within its layer, color, deviation and fill rule.
type ShadowKey = (Vec<i32>, [u32; 4], u32, bool);

/// Shadows kept before the cache starts over.
const SHADOW_CACHE: usize = 32 << 20;

impl Cache {
    /// Pixels of the pixmaps painted into since the last call, layers and blurs included: what a frame cost,
    /// independent of the machine.
    pub fn take_pixels(&mut self) -> u64 {
        std::mem::take(&mut self.pixels)
    }

    pub(crate) fn count(&mut self, pixels: u64) {
        self.pixels += pixels;
    }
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
    let mut pb = PathBuilder::new();
    text::glyphs(s, ts, x, |g| {
        let mut sink = GlyphSink { pb: &mut pb, scale: g.scale, x: g.x, y: y - g.rise };
        let _ = g.face.outline_glyph(g.id, &mut sink);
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
        // Two columns past either edge, so the LCD filter sees what a wider pixmap would.
        let x0 = (b.left().floor() as i32 - 1).max(-2);
        let y0 = (b.top().floor() as i32 - 1).max(0);
        let x1 = (b.right().ceil() as i32 + 1).min(pw + 2);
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
                if dx < 0 || dx >= pw {
                    continue;
                }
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

    /// [`Painter::paint_at`] into a pixmap whose top left is at device pixel `(x, y)` of the window.
    pub(crate) fn paint_region(&mut self, n: &Laid, origin: (i32, i32), dx: f32, dy: f32) {
        let ts = self.base().post_translate(-origin.0 as f32, -origin.1 as f32).pre_translate(dx, dy);
        self.node(n, ts, None);
    }

    pub fn paint_at(&mut self, n: &Laid, dx: f32, dy: f32, mask: Option<&Mask>) {
        let ts = self.base().pre_translate(dx, dy);
        self.node(n, ts, mask);
    }

    /// Paint with another pixmap as the target.
    fn on<R>(&mut self, pixmap: &mut Pixmap, f: impl FnOnce(&mut Painter) -> R) -> R {
        self.cache.count(pixmap.width() as u64 * pixmap.height() as u64);
        f(&mut Painter { pixmap, scale: self.scale, mode: self.mode, cache: &mut *self.cache, time: self.time })
    }

    /// The device pixels of `r`, as far as they are in the pixmap: x, y, width, height.
    fn region(&self, r: Rect, ts: Transform) -> Option<(i32, i32, u32, u32)> {
        device_region(r, ts, self.pixmap.width(), self.pixmap.height())
    }

    /// Run `f` clipped to a rounded box. It paints into a pixmap the size of the box, starting from what is under
    /// it, which is then blended back through the box's shape.
    pub(crate) fn clipped(&mut self, r: Rect, radii: [f32; 4], ts: Transform, mask: Option<&Mask>, f: impl FnOnce(&mut Painter, Transform)) {
        let Some((x, y, w, h)) = self.region(r, ts) else { return };
        let (Some(path), Some(mut layer), Some(mut shape)) = (rrect(r, radii), crop(self.pixmap, x, y, w, h), Mask::new(w, h)) else { return };
        let inner = ts.post_translate(-x as f32, -y as f32);
        shape.fill_path(&path, FillRule::Winding, true, inner);
        self.on(&mut layer, |p| f(p, inner));
        let (pw, row) = (self.pixmap.width() as usize, w as usize);
        let data = self.pixmap.data_mut();
        for yy in 0..h as usize {
            let at = (y as usize + yy) * pw + x as usize;
            let dst = &mut data[at * 4..(at + row) * 4];
            let src = &layer.data()[yy * row * 4..(yy + 1) * row * 4];
            let cov = &shape.data()[yy * row..(yy + 1) * row];
            for (xx, (dst, src)) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)).enumerate() {
                let mut c = cov[xx] as u32;
                if let Some(m) = mask {
                    c = (c * m.data()[at + xx] as u32 + 127) / 255;
                }
                match c {
                    0 => {}
                    255 => dst.copy_from_slice(src),
                    _ => {
                        for ch in 0..4 {
                            dst[ch] = ((src[ch] as u32 * c + dst[ch] as u32 * (255 - c) + 127) / 255) as u8;
                        }
                    }
                }
            }
        }
    }

    fn node(&mut self, n: &Laid, ts: Transform, mask: Option<&Mask>) {
        // Nothing of it is in the pixmap.
        if self.region(bounds(n), ts).is_none() {
            return;
        }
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
        if w > 8192 || h > 8192 || x0 >= self.pixmap.width() as f32 || y0 >= self.pixmap.height() as f32 || x0 + w as f32 <= 0.0 || y0 + h as f32 <= 0.0 {
            return;
        }
        let local = ts.post_translate(-x0, -y0);
        let Some(shape) = path.clone().transform(local) else { return };
        let geometry = shape
            .points()
            .iter()
            .flat_map(|p| [(p.x * 16.0).round() as i32, (p.y * 16.0).round() as i32])
            .chain([w as i32, h as i32, shape.verbs().len() as i32])
            .collect();
        let key: ShadowKey = (geometry, [c.r, c.g, c.b, c.a].map(f32::to_bits), sd.to_bits(), rule == FillRule::EvenOdd);
        let layer = match self.cache.shadows.remove(&key) {
            Some(layer) => layer,
            None => {
                let Some(mut layer) = Pixmap::new(w, h) else { return };
                layer.fill_path(path, &solid(c), rule, local, None);
                blur::gaussian(&mut layer, sd);
                self.cache.count(w as u64 * h as u64);
                self.cache.shadow_bytes += layer.data().len();
                if self.cache.shadow_bytes > SHADOW_CACHE {
                    self.cache.shadows.clear();
                    self.cache.shadow_bytes = layer.data().len();
                }
                layer
            }
        };
        self.pixmap.draw_pixmap(x0 as i32, y0 as i32, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), mask);
        self.cache.shadows.insert(key, layer);
    }

    /// `backdrop-filter: blur(radius)` over the device pixels under `r`, reused while they stay the same.
    fn backdrop(&mut self, r: Rect, ts: Transform, radius: f32) {
        let Some((x, y, w, h)) = self.region(r, ts) else { return };
        let Some(mut under) = crop(self.pixmap, x, y, w, h) else { return };
        let sigma = radius * ts.sx;
        let key = hash_pixels(under.data(), [sigma.to_bits() as u64, w as u64, h as u64]);
        if !matches!(&self.cache.backdrop, Some((k, _)) if *k == key) {
            blur::gaussian(&mut under, sigma);
            self.cache.count(w as u64 * h as u64);
            self.cache.backdrop = Some((key, under));
        }
        let Some((_, blurred)) = &self.cache.backdrop else { return };
        paste(self.pixmap, blurred, x, y);
    }

    fn paint_box(&mut self, n: &Laid, b: &BoxPaint, ts: Transform, mask: Option<&Mask>) {
        let r = n.rect;
        // Opacity groups paint into a layer first.
        if b.opacity < 0.999 {
            let Some((x, y, w, h)) = self.region(bounds(n), ts) else { return };
            let inner = ts.post_translate(-x as f32, -y as f32);
            // A backdrop blur belongs to the group, so the faded box shows the blurred backdrop over the sharp one.
            let layer = if b.backdrop_blur > 0.0 { crop(self.pixmap, x, y, w, h) } else { Pixmap::new(w, h) };
            let Some(mut layer) = layer else { return };
            let mut group = b.clone();
            group.opacity = 1.0;
            self.on(&mut layer, |p| p.paint_box(n, &group, inner, None));
            let paint = PixmapPaint { opacity: b.opacity.clamp(0.0, 1.0), ..Default::default() };
            self.pixmap.draw_pixmap(x, y, layer.as_ref(), &paint, Transform::identity(), mask);
            return;
        }
        if b.backdrop_blur > 0.0 {
            self.backdrop(r, ts, b.backdrop_blur);
        }
        let ts = box_transform(r, b, ts);
        if b.visible {
            // As in CSS, an outer shadow isn't drawn inside its box. A solid fill covers it there anyway.
            let under = if b.shadow_shows_through() { self.region(r, ts).and_then(|(x, y, w, h)| crop(self.pixmap, x, y, w, h)) } else { None };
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
            if let Some(under) = under {
                self.clipped(r, b.radius, ts, None, |p, _| paste(p.pixmap, &under, 0, 0));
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
                let inner = Rect { x: r.x + s.x + s.spread, y: r.y + s.y + s.spread, w: r.w - 2.0 * s.spread, h: r.h - 2.0 * s.spread };
                if let Some(path) = band((grow(r, 20.0 + s.blur), grow_radii(b.radius, 20.0)), (inner, b.radius)) {
                    self.clipped(r, b.radius, ts, mask, |p, ts| {
                        if s.blur > 0.0 {
                            p.blurred(&path, s.color, FillRule::EvenOdd, s.blur / 2.0, ts, None);
                        } else {
                            p.fill(&path, s.color, FillRule::EvenOdd, ts, None);
                        }
                    });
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
        let mut order: Vec<&Laid> = n.children.iter().collect();
        order.sort_by_key(|c| match &c.kind {
            Kind::Box(cb) if cb.positioned => (1, cb.z),
            _ => (0, 0),
        });
        if !b.visible {
            order.retain(|c| !matches!(&c.kind, Kind::Para(_) | Kind::Icon { .. }));
        }
        // Most boxes that clip hold content that fits anyway.
        if b.clip && !order.iter().all(|c| within(bounds(c), r, b.radius)) {
            self.clipped(r, b.radius, ts, mask, |p, ts| order.iter().for_each(|c| p.node(c, ts, None)));
        } else {
            order.iter().for_each(|c| self.node(c, ts, mask));
        }
        if b.visible && b.outline > 0.0 && !b.outline_color.is_transparent() {
            let o = b.outline_offset;
            if let Some(path) = band((grow(r, o + b.outline), grow_radii(b.radius, o + b.outline)), (grow(r, o), grow_radii(b.radius, o))) {
                self.fill(&path, b.outline_color, FillRule::EvenOdd, ts, mask);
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
            self.clipped(r, b.radius, ts, mask, |p, ts| p.fill(&path, b.border_color, FillRule::Winding, ts, None));
        }
    }
}

/// A box's own translation and rotation on top of its parent's transform.
pub(crate) fn box_transform(r: Rect, b: &BoxPaint, mut ts: Transform) -> Transform {
    let tx = b.translate.0 + b.translate_pct.0 / 100.0 * r.w;
    let ty = b.translate.1 + b.translate_pct.1 / 100.0 * r.h;
    if tx != 0.0 || ty != 0.0 {
        ts = ts.pre_translate(tx, ty);
    }
    if b.rotate != 0.0 {
        ts = ts.pre_concat(Transform::from_rotate_at(b.rotate, r.x + r.w / 2.0, r.y + r.h / 2.0));
    }
    ts
}

pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    if a.w <= 0.0 || a.h <= 0.0 {
        return b;
    }
    if b.w <= 0.0 || b.h <= 0.0 {
        return a;
    }
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}

/// Everything a node and its children can paint, in its parent's coordinates: shadows, rings, outlines and text
/// that overruns its box included.
pub(crate) fn bounds(n: &Laid) -> Rect {
    match &n.kind {
        Kind::Box(b) => {
            let mut reach = b.ring.max(b.outline + b.outline_offset).max(0.0);
            for s in b.shadows.iter().filter(|s| !s.inset) {
                reach = reach.max(s.x.abs().max(s.y.abs()) + s.spread.max(0.0) + s.blur * 2.0 + if s.blur > 0.0 { 4.0 } else { 0.0 });
            }
            let mut all = grow(n.rect, reach);
            if !b.clip {
                for c in &n.children {
                    all = union(all, bounds(c));
                }
            }
            let identity = Transform::identity();
            let ts = box_transform(n.rect, b, identity);
            if ts == identity { all } else { transformed(all, ts) }
        }
        Kind::Para(p) => p.pieces.iter().filter(|piece| !piece.text.trim().is_empty()).fold(Rect::default(), |all, piece| {
            let size = p.runs[piece.run].ts.size;
            union(all, Rect { x: piece.x - 1.0, y: piece.baseline - size * 1.1, w: piece.width + 2.0, h: size * 1.45 })
        }),
        Kind::Icon { .. } => n.rect,
        // Charts may draw outside their box.
        Kind::Vector { body, .. } => grow(n.rect, if body.contains("animateTransform") { 1.0 } else { 64.0 }),
    }
}

/// The box around `r` once transformed.
pub(crate) fn transformed(r: Rect, ts: Transform) -> Rect {
    let mut p = [
        Point::from_xy(r.x, r.y),
        Point::from_xy(r.x + r.w, r.y),
        Point::from_xy(r.x, r.y + r.h),
        Point::from_xy(r.x + r.w, r.y + r.h),
    ];
    ts.map_points(&mut p);
    let x0 = p.iter().map(|p| p.x).fold(f32::MAX, f32::min);
    let y0 = p.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let x1 = p.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    let y1 = p.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

/// Whether `r` lies inside the rounded box, so clipping it would change nothing.
fn within(r: Rect, clip: Rect, radii: [f32; 4]) -> bool {
    if r.w <= 0.0 || r.h <= 0.0 {
        return true;
    }
    const SLACK: f32 = 0.01;
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let (cx0, cy0, cx1, cy1) = (clip.x, clip.y, clip.x + clip.w, clip.y + clip.h);
    if x0 < cx0 - SLACK || y0 < cy0 - SLACK || x1 > cx1 + SLACK || y1 > cy1 + SLACK {
        return false;
    }
    let max = (clip.w.min(clip.h) / 2.0).max(0.0);
    let [tl, tr, br, bl] = radii.map(|v| v.clamp(0.0, max));
    // How far a corner of `r` is from the center of that corner's arc, outward in both directions.
    let outside = |dx: f32, dy: f32, radius: f32| dx > 0.0 && dy > 0.0 && dx * dx + dy * dy > (radius + SLACK) * (radius + SLACK);
    !(outside(cx0 + tl - x0, cy0 + tl - y0, tl)
        || outside(x1 - (cx1 - tr), cy0 + tr - y0, tr)
        || outside(x1 - (cx1 - br), y1 - (cy1 - br), br)
        || outside(cx0 + bl - x0, y1 - (cy1 - bl), bl))
}

/// The device pixels of `r` under `ts`, clamped to a `width` x `height` pixmap.
pub(crate) fn device_region(r: Rect, ts: Transform, width: u32, height: u32) -> Option<(i32, i32, u32, u32)> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    let d = transformed(r, ts);
    let x0 = (d.x.floor() as i32).max(0);
    let y0 = (d.y.floor() as i32).max(0);
    let x1 = ((d.x + d.w).ceil() as i32).min(width as i32);
    let y1 = ((d.y + d.h).ceil() as i32).min(height as i32);
    (x1 > x0 && y1 > y0).then(|| (x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

/// A copy of a region that lies inside the pixmap.
fn crop(pixmap: &Pixmap, x: i32, y: i32, w: u32, h: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(w, h)?;
    let (stride, row) = (pixmap.width() as usize * 4, w as usize * 4);
    for (i, dst) in out.data_mut().chunks_exact_mut(row).enumerate() {
        let at = (y as usize + i) * stride + x as usize * 4;
        dst.copy_from_slice(&pixmap.data()[at..at + row]);
    }
    Some(out)
}

/// Copy `from` over the pixels at (x, y), which it lies inside.
pub(crate) fn paste(pixmap: &mut Pixmap, from: &Pixmap, x: i32, y: i32) {
    let (stride, row) = (pixmap.width() as usize * 4, from.width() as usize * 4);
    for (i, src) in from.data().chunks_exact(row).enumerate() {
        let at = (y as usize + i) * stride + x as usize * 4;
        pixmap.data_mut()[at..at + row].copy_from_slice(src);
    }
}

/// Copy the window's `(x, y, w, h)` out of `part`, whose top left is at `origin` in the window.
pub(crate) fn paste_part(pixmap: &mut Pixmap, part: &Pixmap, origin: (i32, i32), (x, y, w, h): (i32, i32, u32, u32)) {
    let (stride, from, row) = (pixmap.width() as usize * 4, part.width() as usize * 4, w as usize * 4);
    for i in 0..h as usize {
        let src = (y - origin.1) as usize * from + i * from + (x - origin.0) as usize * 4;
        let dst = (y as usize + i) * stride + x as usize * 4;
        pixmap.data_mut()[dst..dst + row].copy_from_slice(&part.data()[src..src + row]);
    }
}

/// A fast 64-bit hash of pixel bytes, for telling whether a blur's input changed.
fn hash_pixels(data: &[u8], seed: [u64; 3]) -> u64 {
    let mix = |h: u64, v: u64| (h.rotate_left(23) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut lanes = [seed[0], seed[1], seed[2], 0x2545_f491_4f6c_dd1d];
    let mut chunks = data.chunks_exact(32);
    for c in &mut chunks {
        for (lane, v) in lanes.iter_mut().zip(c.chunks_exact(8)) {
            *lane = mix(*lane, u64::from_le_bytes(v.try_into().expect("8 bytes")));
        }
    }
    let tail = chunks.remainder().iter().fold(data.len() as u64, |h, b| mix(h, *b as u64));
    lanes.iter().fold(tail, |h, v| mix(h, *v))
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
