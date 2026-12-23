//! Paints a laid-out tree as a standalone, resolution-independent SVG.

use crate::color::Color;
use crate::layout::{self, BoxPaint, Kind, Laid, Opts, Rect};
use crate::node::Node;
use crate::text;
use crate::theme::{FONT_MONO, FONT_SANS};
use std::fmt::Write;

/// How text is emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextMode {
    /// Glyph outlines as `<path>`: identical everywhere, no font needed.
    #[default]
    Outline,
    /// Live `<text>` in Kumo's font stack: selectable and searchable.
    Live,
}

#[derive(Clone, Copy, Debug)]
pub struct SvgOpts {
    pub layout: Opts,
    pub text: TextMode,
    /// Padding around the component, so rings and shadows are not cut off.
    pub pad: f32,
    /// Paint the theme canvas behind the component.
    pub background: bool,
}

impl Default for SvgOpts {
    fn default() -> Self {
        SvgOpts { layout: Opts::default(), text: TextMode::Outline, pad: 8.0, background: false }
    }
}

struct Painter {
    mode: crate::theme::Mode,
    defs: String,
    body: String,
    next_id: u32,
    text: TextMode,
}

fn f(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() { format!("{}", r as i64) } else { format!("{r}") }
}

fn opacity_attr(name: &str, c: Color) -> String {
    if c.a >= 0.9995 {
        format!(r#" {name}="{}""#, c.hex())
    } else {
        format!(r#" {name}="{}" {name}-opacity="{:.3}""#, c.hex(), c.a)
    }
}

/// Rounded rectangle path with per-corner radii (tl, tr, br, bl).
pub fn rrect(r: Rect, radii: [f32; 4]) -> String {
    let max = (r.w.min(r.h) / 2.0).max(0.0);
    let [tl, tr, br, bl] = radii.map(|v| v.clamp(0.0, max));
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    if tl == 0.0 && tr == 0.0 && br == 0.0 && bl == 0.0 {
        return format!("M{} {}H{}V{}H{}Z", f(x), f(y), f(x + w), f(y + h), f(x));
    }
    format!(
        "M{} {}H{}A{} {} 0 0 1 {} {}V{}A{} {} 0 0 1 {} {}H{}A{} {} 0 0 1 {} {}V{}A{} {} 0 0 1 {} {}Z",
        f(x + tl), f(y),
        f(x + w - tr), f(tr), f(tr), f(x + w), f(y + tr),
        f(y + h - br), f(br), f(br), f(x + w - br), f(y + h),
        f(x + bl), f(bl), f(bl), f(x), f(y + h - bl),
        f(y + tl), f(tl), f(tl), f(x + tl), f(y)
    )
}

fn grow(r: Rect, d: f32) -> Rect {
    Rect { x: r.x - d, y: r.y - d, w: r.w + 2.0 * d, h: r.h + 2.0 * d }
}
fn grow_radii(radii: [f32; 4], d: f32) -> [f32; 4] {
    radii.map(|v| if v > 0.0 { (v + d).max(0.0) } else { 0.0 })
}

impl Painter {
    fn id(&mut self, p: &str) -> String {
        self.next_id += 1;
        format!("kID_{p}{}", self.next_id)
    }

    fn paint(&mut self, n: &Laid) {
        match &n.kind {
            Kind::Box(b) => self.paint_box(n, b),
            Kind::Para(p) => {
                for piece in &p.pieces {
                    let run = &p.runs[piece.run];
                    if piece.text.trim().is_empty() {
                        continue;
                    }
                    let mut ts = run.ts;
                    ts.line_height = p.line_height;
                    match self.text {
                        TextMode::Outline => {
                            let d = text::outline(&piece.text, &ts, piece.x, piece.baseline);
                            let _ = write!(self.body, r#"<path d="{d}"{}/>"#, opacity_attr("fill", run.color));
                        }
                        TextMode::Live => {
                            let fam = if matches!(ts.font, text::FontId::Mono400) { FONT_MONO } else { FONT_SANS };
                            let weight = match ts.font {
                                text::FontId::Sans500 => 500,
                                text::FontId::Sans600 => 600,
                                _ => 400,
                            };
                            let _ = write!(
                                self.body,
                                r#"<text x="{}" y="{}" font-family="Inter, {}" font-size="{}" font-weight="{weight}"{} textLength="{}" lengthAdjust="spacingAndGlyphs" xml:space="preserve">{}</text>"#,
                                f(piece.x), f(piece.baseline), fam.replace('\'', "&apos;"), f(ts.size), opacity_attr("fill", run.color), f(piece.width), esc(&piece.text)
                            );
                        }
                    }
                    if run.underline {
                        let y = piece.baseline + ts.size * 0.12;
                        let _ = write!(self.body, r#"<rect x="{}" y="{}" width="{}" height="1"{}/>"#, f(piece.x), f(y), f(piece.width), opacity_attr("fill", run.color));
                    }
                }
            }
            Kind::Icon { name, weight, color } => {
                let Some(d) = crate::gen_icon_path(name, *weight) else { return };
                let s = n.rect.w / 256.0;
                let _ = write!(self.body, r#"<path transform="translate({} {}) scale({})" d="{d}"{}/>"#, f(n.rect.x), f(n.rect.y), s, opacity_attr("fill", *color));
            }
            Kind::Vector { view_box, body, color } => {
                let (vx, vy, vw, vh) = *view_box;
                let body = resolve_vector_css(&body.replace("currentColor", &color.hex()), self.mode);
                let _ = write!(
                    self.body,
                    r#"<svg x="{}" y="{}" width="{}" height="{}" viewBox="{} {} {} {}" overflow="visible">{body}</svg>"#,
                    f(n.rect.x), f(n.rect.y), f(n.rect.w), f(n.rect.h), f(vx), f(vy), f(vw), f(vh)
                );
            }
        }
    }

    fn paint_box(&mut self, n: &Laid, b: &BoxPaint) {
        let r = n.rect;
        let mut opened = 0;
        let mut attrs = String::new();
        if let Some(c) = &b.component {
            let _ = write!(attrs, r#" data-kumo-component="{}""#, esc(c));
        }
        if b.opacity < 0.999 {
            let _ = write!(attrs, r#" opacity="{}""#, f(b.opacity));
        }
        let mut transform = String::new();
        let tx = b.translate.0 + b.translate_pct.0 / 100.0 * r.w;
        let ty = b.translate.1 + b.translate_pct.1 / 100.0 * r.h;
        if (tx, ty) != (0.0, 0.0) {
            let _ = write!(transform, "translate({} {}) ", f(tx), f(ty));
        }
        if b.rotate != 0.0 {
            let _ = write!(transform, "rotate({} {} {})", f(b.rotate), f(r.x + r.w / 2.0), f(r.y + r.h / 2.0));
        }
        if !transform.is_empty() {
            let _ = write!(attrs, r#" transform="{}""#, transform.trim());
        }
        if !attrs.is_empty() {
            let _ = write!(self.body, "<g{attrs}>");
            opened += 1;
        }
        if b.visible {
            // Outer shadows (box-shadow paints below the background, and never inside the box).
            let outside = b.shadow_shows_through();
            if outside {
                let id = self.id("c");
                let _ = write!(self.defs, r#"<clipPath id="{id}"><path clip-rule="evenodd" d="{}{}"/></clipPath>"#, rrect(grow(r, 200.0), [0.0; 4]), rrect(r, b.radius));
                let _ = write!(self.body, r#"<g clip-path="url(#{id})">"#);
            }
            for s in b.shadows.iter().rev().filter(|s| !s.inset && !s.color.is_transparent()) {
                let sr = grow(Rect { x: r.x + s.x, y: r.y + s.y, ..r }, s.spread);
                let path = rrect(sr, grow_radii(b.radius, s.spread));
                if s.blur > 0.0 {
                    let id = self.id("s");
                    let sd = s.blur / 2.0;
                    let _ = write!(self.defs, r#"<filter id="{id}" x="-50%" y="-50%" width="200%" height="200%" color-interpolation-filters="sRGB"><feGaussianBlur stdDeviation="{}"/></filter>"#, f(sd));
                    let _ = write!(self.body, r#"<path d="{path}"{} filter="url(#{id})"/>"#, opacity_attr("fill", s.color));
                } else {
                    let _ = write!(self.body, r#"<path d="{path}"{}/>"#, opacity_attr("fill", s.color));
                }
            }
            if outside {
                self.body.push_str("</g>");
            }
            // Ring: a box-shadow with spread, outside the border box.
            if b.ring > 0.0 && !b.ring_inset && !b.ring_color.is_transparent() {
                let outer = rrect(grow(r, b.ring), grow_radii(b.radius, b.ring));
                let inner = rrect(r, b.radius);
                let _ = write!(self.body, r#"<path d="{outer}{inner}" fill-rule="evenodd"{}/>"#, opacity_attr("fill", b.ring_color));
            }
            if let Some(bg) = b.bg {
                let _ = write!(self.body, r#"<path d="{}"{}/>"#, rrect(r, b.radius), opacity_attr("fill", bg));
            }
            if let Some((angle, stops)) = &b.gradient {
                let id = self.id("g");
                let rad = (angle - 90.0).to_radians();
                let (dx, dy) = (rad.cos() / 2.0, rad.sin() / 2.0);
                let mut st = String::new();
                for (i, c) in stops.iter().enumerate() {
                    let off = if stops.len() == 1 { 0.0 } else { i as f32 / (stops.len() - 1) as f32 };
                    let _ = write!(st, r#"<stop offset="{}" stop-color="{}" stop-opacity="{:.3}"/>"#, f(off), c.hex(), c.a);
                }
                let _ = write!(self.defs, r#"<linearGradient id="{id}" x1="{}" y1="{}" x2="{}" y2="{}">{st}</linearGradient>"#, f(0.5 - dx), f(0.5 - dy), f(0.5 + dx), f(0.5 + dy));
                let _ = write!(self.body, r#"<path d="{}" fill="url(#{id})"/>"#, rrect(r, b.radius));
            }
            for s in b.shadows.iter().filter(|s| s.inset && !s.color.is_transparent()) {
                // Inset shadow: clip to the box, paint a thick blurred frame offset by (x, y).
                let clip = self.id("c");
                let _ = write!(self.defs, r#"<clipPath id="{clip}"><path d="{}"/></clipPath>"#, rrect(r, b.radius));
                let inner = rrect(Rect { x: r.x + s.x + s.spread, y: r.y + s.y + s.spread, w: r.w - 2.0 * s.spread, h: r.h - 2.0 * s.spread }, b.radius);
                let outer = rrect(grow(r, 20.0 + s.blur), grow_radii(b.radius, 20.0));
                let filt = if s.blur > 0.0 {
                    let id = self.id("s");
                    let _ = write!(self.defs, r#"<filter id="{id}" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="{}"/></filter>"#, f(s.blur / 2.0));
                    format!(r#" filter="url(#{id})""#)
                } else {
                    String::new()
                };
                let _ = write!(self.body, r#"<g clip-path="url(#{clip})"><path d="{outer}{inner}" fill-rule="evenodd"{}{filt}/></g>"#, opacity_attr("fill", s.color));
            }
            if b.border.iter().any(|w| *w > 0.0) && !b.border_color.is_transparent() {
                self.paint_border(r, b);
            }
            if b.ring > 0.0 && b.ring_inset && !b.ring_color.is_transparent() {
                let inner = rrect(grow(r, -b.ring), grow_radii(b.radius, -b.ring));
                let _ = write!(self.body, r#"<path d="{}{inner}" fill-rule="evenodd"{}/>"#, rrect(r, b.radius), opacity_attr("fill", b.ring_color));
            }
        }
        if b.clip {
            let id = self.id("c");
            let _ = write!(self.defs, r#"<clipPath id="{id}"><path d="{}"/></clipPath>"#, rrect(r, b.radius));
            let _ = write!(self.body, r#"<g clip-path="url(#{id})">"#);
            opened += 1;
        }
        // Paint order: in-flow children first, then positioned ones by z-index.
        let mut order: Vec<&Laid> = n.children.iter().collect();
        order.sort_by_key(|c| match &c.kind {
            Kind::Box(cb) if cb.positioned => (1, cb.z),
            _ => (0, 0),
        });
        for c in order {
            if !b.visible && matches!(&c.kind, Kind::Para(_) | Kind::Icon { .. }) {
                continue;
            }
            self.paint(c);
        }
        if b.clip {
            self.body.push_str("</g>");
            opened -= 1;
        }
        if b.visible && b.outline > 0.0 && !b.outline_color.is_transparent() {
            let o = b.outline_offset;
            let outer = rrect(grow(r, o + b.outline), grow_radii(b.radius, o + b.outline));
            let inner = rrect(grow(r, o), grow_radii(b.radius, o));
            let _ = write!(self.body, r#"<path d="{outer}{inner}" fill-rule="evenodd"{}/>"#, opacity_attr("fill", b.outline_color));
        }
        for _ in 0..opened {
            self.body.push_str("</g>");
        }
    }

    fn paint_border(&mut self, r: Rect, b: &BoxPaint) {
        let [t, rt, bt, l] = b.border;
        let uniform = t == rt && t == bt && t == l;
        if b.border_dashed {
            let w = t.max(rt).max(bt).max(l);
            let inset = Rect { x: r.x + w / 2.0, y: r.y + w / 2.0, w: r.w - w, h: r.h - w };
            let _ = write!(
                self.body,
                r#"<path d="{}" fill="none"{} stroke-width="{}" stroke-dasharray="{} {}"/>"#,
                rrect(inset, grow_radii(b.radius, -w / 2.0)),
                opacity_attr("stroke", b.border_color),
                f(w),
                f(w * 3.0),
                f(w * 2.0)
            );
            return;
        }
        if uniform {
            let inner = rrect(grow(r, -t), grow_radii(b.radius, -t));
            let _ = write!(self.body, r#"<path d="{}{inner}" fill-rule="evenodd"{}/>"#, rrect(r, b.radius), opacity_attr("fill", b.border_color));
            return;
        }
        // Per-side borders: clip to the box and draw each side as a band.
        let clip = self.id("c");
        let _ = write!(self.defs, r#"<clipPath id="{clip}"><path d="{}"/></clipPath>"#, rrect(r, b.radius));
        let _ = write!(self.body, r#"<g clip-path="url(#{clip})"{}>"#, opacity_attr("fill", b.border_color));
        if t > 0.0 {
            let _ = write!(self.body, r#"<rect x="{}" y="{}" width="{}" height="{}"/>"#, f(r.x), f(r.y), f(r.w), f(t));
        }
        if bt > 0.0 {
            let _ = write!(self.body, r#"<rect x="{}" y="{}" width="{}" height="{}"/>"#, f(r.x), f(r.y + r.h - bt), f(r.w), f(bt));
        }
        if l > 0.0 {
            let _ = write!(self.body, r#"<rect x="{}" y="{}" width="{}" height="{}"/>"#, f(r.x), f(r.y), f(l), f(r.h));
        }
        if rt > 0.0 {
            let _ = write!(self.body, r#"<rect x="{}" y="{}" width="{}" height="{}"/>"#, f(r.x + r.w - rt), f(r.y), f(rt), f(r.h));
        }
        self.body.push_str("</g>");
    }
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn collect_text(n: &Laid, out: &mut String) {
    if let Kind::Para(p) = &n.kind {
        for r in &p.runs {
            out.push_str(&r.text);
        }
        out.push(' ');
    }
    for c in &n.children {
        collect_text(c, out);
    }
}

/// Render a node tree to a standalone SVG document.
pub fn render(node: &Node, opts: &SvgOpts) -> String {
    let laid = layout::layout(node, &opts.layout);
    render_laid(&laid, opts)
}

/// Render an already laid-out tree.
pub fn render_laid(laid: &Laid, opts: &SvgOpts) -> String {
    let mut p = Painter { mode: opts.layout.mode, defs: String::new(), body: String::new(), next_id: 0, text: opts.text };
    p.paint(laid);
    let pad = opts.pad;
    let (w, h) = (laid.rect.w + pad * 2.0, laid.rect.h + pad * 2.0);
    let mut label = String::new();
    collect_text(laid, &mut label);
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let theme = crate::theme::Theme::get(opts.layout.mode);
    let bg = if opts.background {
        let c = theme.utility_color("bg", "kumo-canvas").unwrap_or(Color::WHITE);
        format!(r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{}"/>"#, f(-pad), f(-pad), f(w), f(h), c.hex())
    } else {
        String::new()
    };
    let defs = if p.defs.is_empty() { String::new() } else { format!("<defs>{}</defs>", p.defs) };
    let out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{} {} {} {}" role="img" aria-label="{}" data-kumo-mode="{}"><title>{}</title>{defs}{bg}{}</svg>"#,
        f(w), f(h), f(-pad), f(-pad), f(w), f(h), esc(&label), opts.layout.mode.name(), esc(&label), p.body
    );
    // Ids are unique per document (FNV-1a of the content), so many SVGs can be
    // inlined into one HTML page without their gradients or clips colliding.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in out.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    out.replace("kID_", &format!("k{:x}", hash & 0xff_ffff_ffff))
}

/// Resolve the CSS a vector body may use so standalone SVG needs no stylesheet:
/// `light-dark(a, b)` picks the mode's branch and `var(--token)` becomes the
/// token's sRGB hex. HTML output keeps them for the browser to resolve.
pub fn resolve_vector_css(body: &str, mode: crate::theme::Mode) -> String {
    let theme = crate::theme::Theme::get(mode);
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    loop {
        let ld = rest.find("light-dark(");
        let vr = rest.find("var(--");
        let (i, is_ld) = match (ld, vr) {
            (Some(a), Some(b)) if a <= b => (a, true),
            (Some(a), None) => (a, true),
            (_, Some(b)) => (b, false),
            (None, None) => break,
        };
        out.push_str(&rest[..i]);
        let start = i + if is_ld { "light-dark(".len() } else { "var(".len() };
        // Find the matching close paren.
        let mut depth = 1;
        let mut end = start;
        for (k, ch) in rest[start..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = start + k;
                        break;
                    }
                }
                _ => {}
            }
        }
        let inner = &rest[start..end];
        if is_ld {
            let parts = crate::color::split_top(inner, ',');
            let pick = match mode {
                crate::theme::Mode::Light => parts.first(),
                crate::theme::Mode::Dark => parts.get(1),
            };
            out.push_str(&resolve_vector_css(pick.map(|s| s.trim()).unwrap_or(""), mode));
        } else {
            let name = inner.split(',').next().unwrap_or("").trim().trim_start_matches("--");
            match theme.var(name) {
                Some(c) => out.push_str(&c.hex_alpha()),
                None => {
                    let fallback = inner.split_once(',').map(|x| x.1.trim()).unwrap_or("currentColor");
                    out.push_str(&resolve_vector_css(fallback, mode));
                }
            }
        }
        rest = &rest[(end + 1).min(rest.len())..];
    }
    out.push_str(rest);
    out
}
