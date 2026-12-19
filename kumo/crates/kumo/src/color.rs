//! CSS color engine: parses the color syntax Kumo's tokens use (`oklch()`,
//! hex, `rgb()`, `color-mix(in oklch, ...)`, named colors) and converts to
//! sRGB for output targets that do not understand modern CSS color.

use std::fmt;

/// A color in gamma-encoded sRGB, components 0..=1, with alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    pub const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };

    pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Color { r, g, b, a }
    }

    /// Multiply alpha, as Tailwind's `/50` opacity modifier does.
    pub fn with_alpha_mul(self, k: f32) -> Self {
        Color { a: (self.a * k).clamp(0.0, 1.0), ..self }
    }

    pub fn is_transparent(&self) -> bool {
        self.a <= 0.0005
    }

    /// `#rrggbb` (alpha dropped; use [`Color::a`] separately).
    pub fn hex(&self) -> String {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", c(self.r), c(self.g), c(self.b))
    }

    /// `#rrggbbaa` when translucent, else `#rrggbb`.
    pub fn hex_alpha(&self) -> String {
        if self.a >= 0.9995 {
            self.hex()
        } else {
            format!("{}{:02x}", self.hex(), (self.a.clamp(0.0, 1.0) * 255.0).round() as u8)
        }
    }

    pub fn to_oklch(&self) -> Oklch {
        let (l, a, b) = srgb_to_oklab(self.r, self.g, self.b);
        let c = (a * a + b * b).sqrt();
        let mut h = b.atan2(a).to_degrees();
        if h < 0.0 {
            h += 360.0;
        }
        Oklch { l, c, h: if c < 1e-4 { f32::NAN } else { h }, a: self.a }
    }

    /// Relative luminance (WCAG).
    pub fn luminance(&self) -> f32 {
        let lin = |v: f32| srgb_to_linear(v);
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// Composite this color over an opaque backdrop.
    pub fn over(&self, bg: Color) -> Color {
        let a = self.a;
        Color {
            r: self.r * a + bg.r * (1.0 - a),
            g: self.g * a + bg.g * (1.0 - a),
            b: self.b * a + bg.b * (1.0 - a),
            a: 1.0,
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex_alpha())
    }
}

/// Oklch, `l` 0..1, `c` chroma, `h` degrees (NaN = powerless hue).
#[derive(Clone, Copy, Debug)]
pub struct Oklch {
    pub l: f32,
    pub c: f32,
    pub h: f32,
    pub a: f32,
}

impl Oklch {
    pub fn to_color(&self) -> Color {
        let h = if self.h.is_nan() { 0.0 } else { self.h.to_radians() };
        let (r, g, b) = oklab_to_srgb(self.l, self.c * h.cos(), self.c * h.sin());
        Color { r: r.clamp(0.0, 1.0), g: g.clamp(0.0, 1.0), b: b.clamp(0.0, 1.0), a: self.a }
    }

    /// CSS text, e.g. `oklch(62.3% 0.214 259.8)`.
    pub fn css(&self) -> String {
        let h = if self.h.is_nan() { 0.0 } else { self.h };
        if self.a < 0.9995 {
            format!("oklch({:.2}% {:.4} {:.2} / {:.3})", self.l * 100.0, self.c, h, self.a)
        } else {
            format!("oklch({:.2}% {:.4} {:.2})", self.l * 100.0, self.c, h)
        }
    }
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055 }
}

fn srgb_to_oklab(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (r, g, b) = (srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b));
    let l = 0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

fn oklab_to_srgb(l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let b = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    (linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b))
}

/// Mix two colors in Oklch like CSS `color-mix(in oklch, a p, b)`, where
/// `p` is the weight of `a` (0..1). Uses premultiplied alpha and shorter hue.
pub fn mix_oklch(a: Color, b: Color, p: f32) -> Color {
    let (x, y) = (a.to_oklch(), b.to_oklch());
    let q = 1.0 - p;
    let alpha = x.a * p + y.a * q;
    if alpha <= 0.0 {
        return Color::TRANSPARENT;
    }
    let pre = |v: f32, al: f32| v * al;
    let l = (pre(x.l, x.a) * p + pre(y.l, y.a) * q) / alpha;
    let c = (pre(x.c, x.a) * p + pre(y.c, y.a) * q) / alpha;
    let h = match (x.h.is_nan(), y.h.is_nan()) {
        (true, true) => f32::NAN,
        (true, false) => y.h,
        (false, true) => x.h,
        (false, false) => {
            let mut d = y.h - x.h;
            if d > 180.0 {
                d -= 360.0;
            } else if d < -180.0 {
                d += 360.0;
            }
            (x.h + d * q).rem_euclid(360.0)
        }
    };
    Oklch { l, c, h, a: alpha }.to_color()
}

/// Parse a CSS color. `var()` must be resolved by the caller via `lookup`,
/// which receives the custom property name without `--`.
pub fn parse_css_color(input: &str, lookup: &dyn Fn(&str) -> Option<Color>) -> Option<Color> {
    let s = input.trim();
    let lower = s.to_ascii_lowercase();
    match lower.as_str() {
        "transparent" => return Some(Color::TRANSPARENT),
        "white" => return Some(Color::WHITE),
        "black" => return Some(Color::BLACK),
        _ => {}
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    let (name, args) = split_fn(s)?;
    match name.as_str() {
        "var" => {
            let parts = split_top(args, ',');
            let var = parts.first()?.trim().trim_start_matches("--");
            lookup(var).or_else(|| if parts.len() > 1 { parse_css_color(&parts[1..].join(","), lookup) } else { None })
        }
        "oklch" => {
            let (main, alpha) = split_alpha(args);
            let v: Vec<&str> = main.split_whitespace().collect();
            if v.len() < 3 {
                return None;
            }
            let l = parse_num_pct(v[0], 1.0)?;
            let c = parse_num_pct(v[1], 0.4)?;
            let h = if v[2] == "none" { f32::NAN } else { v[2].trim_end_matches("deg").parse().ok()? };
            let a = alpha.map(|x| parse_num_pct(x, 1.0)).unwrap_or(Some(1.0))?;
            Some(Oklch { l, c, h, a }.to_color())
        }
        "rgb" | "rgba" => {
            let (main, alpha) = split_alpha(args);
            let v: Vec<&str> = main.split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()).collect();
            if v.len() < 3 {
                return None;
            }
            let ch = |x: &str| parse_num_pct(x, 255.0).map(|n| n / 255.0);
            let a = match (alpha, v.get(3)) {
                (Some(x), _) | (None, Some(&x)) => parse_num_pct(x, 1.0)?,
                _ => 1.0,
            };
            Some(Color { r: ch(v[0])?, g: ch(v[1])?, b: ch(v[2])?, a })
        }
        "color-mix" => {
            let parts = split_top(args, ',');
            if parts.len() != 3 {
                return None;
            }
            let (ca, pa) = color_and_pct(parts[1], lookup)?;
            let (cb, pb) = color_and_pct(parts[2], lookup)?;
            let p = match (pa, pb) {
                (Some(a), _) => a,
                (None, Some(b)) => 1.0 - b,
                _ => 0.5,
            };
            if parts[0].contains("oklab") || parts[0].contains("srgb") {
                // Tailwind opacity modifiers mix with `transparent`; alpha scaling is exact there.
                if cb.is_transparent() {
                    return Some(ca.with_alpha_mul(p));
                }
                if ca.is_transparent() {
                    return Some(cb.with_alpha_mul(1.0 - p));
                }
            }
            Some(mix_oklch(ca, cb, p))
        }
        "light-dark" => {
            let parts = split_top(args, ',');
            parse_css_color(parts.first()?, lookup)
        }
        _ => None,
    }
}

fn color_and_pct(s: &str, lookup: &dyn Fn(&str) -> Option<Color>) -> Option<(Color, Option<f32>)> {
    let s = s.trim();
    // A trailing percentage that is outside parentheses.
    if let Some(idx) = s.rfind(' ') {
        let (head, tail) = s.split_at(idx);
        let tail = tail.trim();
        if tail.ends_with('%') && !tail.contains(')') {
            let p: f32 = tail.trim_end_matches('%').parse().ok()?;
            return Some((parse_css_color(head, lookup)?, Some(p / 100.0)));
        }
    }
    Some((parse_css_color(s, lookup)?, None))
}

fn parse_hex(h: &str) -> Option<Color> {
    let n = |s: &str| u8::from_str_radix(s, 16).ok().map(|v| v as f32 / 255.0);
    let d = |c: char| c.to_string().repeat(2);
    let chars: Vec<char> = h.chars().collect();
    match chars.len() {
        3 | 4 => Some(Color {
            r: n(&d(chars[0]))?,
            g: n(&d(chars[1]))?,
            b: n(&d(chars[2]))?,
            a: if chars.len() == 4 { n(&d(chars[3]))? } else { 1.0 },
        }),
        6 | 8 => Some(Color {
            r: n(&h[0..2])?,
            g: n(&h[2..4])?,
            b: n(&h[4..6])?,
            a: if chars.len() == 8 { n(&h[6..8])? } else { 1.0 },
        }),
        _ => None,
    }
}

fn parse_num_pct(s: &str, pct_scale: f32) -> Option<f32> {
    let s = s.trim();
    if s == "none" {
        return Some(0.0);
    }
    if let Some(p) = s.strip_suffix('%') {
        return p.parse::<f32>().ok().map(|v| v / 100.0 * pct_scale);
    }
    s.parse::<f32>().ok()
}

fn split_alpha(args: &str) -> (&str, Option<&str>) {
    match args.find('/') {
        Some(i) => (args[..i].trim(), Some(args[i + 1..].trim())),
        None => (args.trim(), None),
    }
}

/// `name(args)` -> (name, args)
pub(crate) fn split_fn(s: &str) -> Option<(String, &str)> {
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    Some((s[..open].trim().to_ascii_lowercase(), &s[open + 1..close]))
}

/// Split by `sep` at paren depth 0.
pub(crate) fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> Color {
        parse_css_color(s, &|_| None).unwrap()
    }
    #[test]
    fn oklch_roundtrip() {
        // Tailwind blue-500 = #3b82f6 approx (v4: oklch(62.3% .214 259.815) = #2b7fff)
        assert_eq!(p("oklch(62.3% .214 259.815)").hex(), "#2b7fff");
        assert_eq!(p("oklch(100% 0 0)").hex(), "#ffffff");
        assert_eq!(p("#fff").hex(), "#ffffff");
    }
    #[test]
    fn mix() {
        let c = p("color-mix(in oklch, #000, white 50%)");
        assert!((c.r - c.g).abs() < 1e-3);
        let t = p("color-mix(in oklab, #ff0000 50%, transparent)");
        assert!((t.a - 0.5).abs() < 1e-3);
    }
}
