//! Text measurement, line breaking and glyph outlines from bundled fonts
//! (Inter for Kumo's sans stack, JetBrains Mono for its mono stack).

use std::fmt::Write;
use std::sync::OnceLock;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

static INTER_400: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
static INTER_500: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
static INTER_600: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
static MONO_400: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontId {
    Sans400,
    Sans500,
    Sans600,
    Mono400,
}

static MONO_IS_SANS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Draw Kumo's monospace text in Inter too, for apps whose `--font-mono` is their sans face.
pub fn set_mono_is_sans(on: bool) {
    MONO_IS_SANS.store(on, std::sync::atomic::Ordering::Relaxed);
}

impl FontId {
    pub fn pick(weight: u16, mono: bool) -> FontId {
        if mono && !MONO_IS_SANS.load(std::sync::atomic::Ordering::Relaxed) {
            return FontId::Mono400;
        }
        match weight {
            0..=449 => FontId::Sans400,
            450..=549 => FontId::Sans500,
            _ => FontId::Sans600,
        }
    }
    fn bytes(self) -> &'static [u8] {
        match self {
            FontId::Sans400 => INTER_400,
            FontId::Sans500 => INTER_500,
            FontId::Sans600 => INTER_600,
            FontId::Mono400 => MONO_400,
        }
    }
    pub fn face(self) -> &'static Face<'static> {
        static F: [OnceLock<Face<'static>>; 4] = [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
        let i = self as usize;
        F[i].get_or_init(|| Face::parse(self.bytes(), 0).expect("bundled font"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line_height: f32,
    pub font: FontId,
    pub tabular: bool,
}

fn glyph(face: &Face, c: char) -> GlyphId {
    face.glyph_index(c).or_else(|| face.glyph_index('?')).unwrap_or(GlyphId(0))
}

/// Pair kerning from GPOS (what browsers apply by default), cached per font and pair.
fn gpos_kern(face: &Face, a: GlyphId, b: GlyphId) -> Option<i16> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
    static CACHE: OnceLock<Mutex<HashMap<(usize, u16, u16), i16>>> = OnceLock::new();
    let id = face as *const Face as usize;
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(v) = cache.lock().unwrap().get(&(id, a.0, b.0)) {
        return Some(*v);
    }
    let gpos = face.tables().gpos?;
    let mut v = 0i16;
    'features: for f in gpos.features {
        if f.tag != ttf_parser::Tag::from_bytes(b"kern") {
            continue;
        }
        for li in f.lookup_indices {
            let Some(lookup) = gpos.lookups.get(li) else { continue };
            for i in 0..lookup.subtables.len() {
                let Some(PositioningSubtable::Pair(pair)) = lookup.subtables.get::<PositioningSubtable>(i) else { continue };
                let found = match pair {
                    PairAdjustment::Format1 { coverage, sets } => {
                        coverage.get(a).and_then(|i| sets.get(i)).and_then(|set| set.get(b)).map(|(r, _)| r.x_advance)
                    }
                    PairAdjustment::Format2 { coverage, classes, matrix } => {
                        if coverage.contains(a) { matrix.get((classes.0.get(a), classes.1.get(b))).map(|(r, _)| r.x_advance) } else { None }
                    }
                };
                if let Some(x) = found {
                    v = x;
                    break 'features;
                }
            }
        }
        break;
    }
    cache.lock().unwrap().insert((id, a.0, b.0), v);
    Some(v)
}

fn kern(face: &Face, a: GlyphId, b: GlyphId) -> i16 {
    if let Some(v) = gpos_kern(face, a, b) {
        return v;
    }
    if let Some(kern) = face.tables().kern {
        for st in kern.subtables {
            if st.horizontal {
                if let Some(v) = st.glyphs_kerning(a, b) {
                    return v;
                }
            }
        }
    }
    0
}

/// Advance width of a string in px.
pub fn measure(text: &str, ts: &TextStyle) -> f32 {
    let face = ts.font.face();
    let scale = ts.size / face.units_per_em() as f32;
    let mut w = 0.0;
    let mut prev: Option<GlyphId> = None;
    let tab_adv = face.glyph_hor_advance(glyph(face, '0')).unwrap_or(0);
    for c in text.chars() {
        let g = glyph(face, c);
        let adv = if ts.tabular && c.is_ascii_digit() { tab_adv } else { face.glyph_hor_advance(g).unwrap_or(0) };
        if let Some(p) = prev {
            w += kern(face, p, g) as f32 * scale;
        }
        w += adv as f32 * scale;
        prev = Some(g);
    }
    w
}

/// Greedy line breaking at spaces. Returns lines (without trailing spaces).
pub fn wrap(text: &str, ts: &TextStyle, max_width: Option<f32>) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let Some(maxw) = max_width else {
            lines.push(para.to_string());
            continue;
        };
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && measure(&candidate, ts) > maxw + 0.01 {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    lines
}

/// Truncate with an ellipsis to fit `max_width`.
/// Layout sizes are pixel-rounded, so text up to 1px wider than the box still fits
/// (browsers keep it too: the overflow is sub-pixel).
pub fn ellipsize(text: &str, ts: &TextStyle, max_width: f32) -> String {
    if measure(text, ts) <= max_width + 1.0 {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let s: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
        if measure(&s, ts) <= max_width {
            return s;
        }
    }
    "…".into()
}

/// Ascent and descent in px (positive numbers), from hhea metrics.
pub fn ascent_descent(ts: &TextStyle) -> (f32, f32) {
    let face = ts.font.face();
    let scale = ts.size / face.units_per_em() as f32;
    (face.ascender() as f32 * scale, -(face.descender() as f32) * scale)
}

/// Baseline offset from the top of a line box (CSS half-leading model).
pub fn baseline_in_line(ts: &TextStyle) -> f32 {
    let (a, d) = ascent_descent(ts);
    (ts.line_height - (a + d)) / 2.0 + a
}

struct PathBuilder<'a> {
    out: &'a mut String,
    scale: f32,
    x: f32,
    y: f32,
}

impl PathBuilder<'_> {
    fn p(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, self.y - y * self.scale)
    }
}

fn num(out: &mut String, v: f32) {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() {
        let _ = write!(out, "{}", r as i64);
    } else {
        let _ = write!(out, "{r}");
    }
}

impl OutlineBuilder for PathBuilder<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (a, b) = self.p(x, y);
        self.out.push('M');
        num(self.out, a);
        self.out.push(' ');
        num(self.out, b);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (a, b) = self.p(x, y);
        self.out.push('L');
        num(self.out, a);
        self.out.push(' ');
        num(self.out, b);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b) = self.p(x1, y1);
        let (c, d) = self.p(x, y);
        self.out.push('Q');
        for (i, v) in [a, b, c, d].into_iter().enumerate() {
            if i > 0 {
                self.out.push(' ');
            }
            num(self.out, v);
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b) = self.p(x1, y1);
        let (c, d) = self.p(x2, y2);
        let (e, f) = self.p(x, y);
        self.out.push('C');
        for (i, v) in [a, b, c, d, e, f].into_iter().enumerate() {
            if i > 0 {
                self.out.push(' ');
            }
            num(self.out, v);
        }
    }
    fn close(&mut self) {
        self.out.push('Z');
    }
}

/// SVG path data for `text` with its baseline starting at (x, y).
pub fn outline(text: &str, ts: &TextStyle, x: f32, y: f32) -> String {
    let mut out = String::new();
    let face = ts.font.face();
    let scale = ts.size / face.units_per_em() as f32;
    glyphs(text, ts, x, |g, gx| {
        let mut b = PathBuilder { out: &mut out, scale, x: gx, y };
        let _ = face.outline_glyph(g, &mut b);
    });
    out
}

/// Each glyph of `text` with its pen position, starting at `x`: what [`outline`] draws.
/// Renderers outline or cache glyphs themselves from [`FontId::face`] with it.
pub fn glyphs(text: &str, ts: &TextStyle, x: f32, mut each: impl FnMut(GlyphId, f32)) {
    let face = ts.font.face();
    let scale = ts.size / face.units_per_em() as f32;
    let mut pen = x;
    let mut prev: Option<GlyphId> = None;
    let tab_adv = face.glyph_hor_advance(glyph(face, '0')).unwrap_or(0);
    for c in text.chars() {
        let g = glyph(face, c);
        if let Some(p) = prev {
            pen += kern(face, p, g) as f32 * scale;
        }
        let adv = if ts.tabular && c.is_ascii_digit() { tab_adv } else { face.glyph_hor_advance(g).unwrap_or(0) };
        let mut xoff = 0.0;
        if ts.tabular && c.is_ascii_digit() {
            let own = face.glyph_hor_advance(g).unwrap_or(0);
            xoff = (tab_adv as f32 - own as f32) / 2.0 * scale;
        }
        each(g, pen + xoff);
        pen += adv as f32 * scale;
        prev = Some(g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measures_text() {
        let ts = TextStyle { size: 14.0, line_height: 21.0, font: FontId::Sans500, tabular: false };
        let w = measure("Deploy", &ts);
        assert!(w > 35.0 && w < 55.0, "{w}");
        assert!(!outline("Hi", &ts, 0.0, 14.0).is_empty());
        assert_eq!(wrap("one two three", &ts, Some(40.0)).len(), 3);
    }
}
