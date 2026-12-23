//! Light and dark Kumo themes, resolved from the vendored token CSS.

use crate::color::{parse_css_color, Color};
use crate::gen::tokens::{DARK, LIGHT, PALETTE, TYPE_SCALE};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Mode {
    #[default]
    Light,
    Dark,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Light => "light",
            Mode::Dark => "dark",
        }
    }
}

/// Which theme a person chose for an app: Windows' own, or always one of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    /// As saved by [`Appearance::name`]. Anything else is System.
    pub fn parse(name: &str) -> Self {
        Self::ALL.into_iter().find(|a| a.name() == name).unwrap_or_default()
    }

    pub fn name(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    /// The theme to draw while the system's is `system`.
    pub fn mode(self, system: Mode) -> Mode {
        match self {
            Appearance::System => system,
            Appearance::Light => Mode::Light,
            Appearance::Dark => Mode::Dark,
        }
    }
}

/// A resolved theme: every Kumo custom property mapped to a concrete color.
#[derive(Debug)]
pub struct Theme {
    pub mode: Mode,
    vars: HashMap<String, Color>,
    raw: HashMap<String, String>,
}

/// Token overrides an app sets before the first [`Theme::get`]: `(mode, name, css value)`, `None` for both modes.
static OVERRIDES: OnceLock<Vec<(Option<Mode>, String, String)>> = OnceLock::new();

/// Override tokens, as an app's own CSS would after Kumo's (`color-kumo-base`, `text-color-kumo-brand` ...).
/// Call once, before anything renders. Returns false when the themes were already built or overridden.
pub fn set_overrides(list: Vec<(Option<Mode>, String, String)>) -> bool {
    OVERRIDES.set(list).is_ok()
}

/// Colors the system forces over every theme (Windows high contrast), as `(token, css value)`.
type SystemColors = Vec<(String, String)>;
static SYSTEM: RwLock<Option<(SystemColors, [&'static Theme; 2])>> = RwLock::new(None);

/// Replace token colors with the system's, or go back to the app's theme with `None`. `color-white` and
/// `color-black` stand for the utilities of those names. What was laid out before keeps its colors, so draw again.
/// Returns whether anything changed.
pub fn set_system_colors(colors: Option<Vec<(String, String)>>) -> bool {
    let mut system = SYSTEM.write().expect("theme lock");
    if system.as_ref().map(|s| &s.0) == colors.as_ref() {
        return false;
    }
    // Themes are shared by reference for the life of the process; these change only when a person changes them.
    *system = colors.map(|colors| {
        let themes = [Mode::Light, Mode::Dark].map(|mode| &*Box::leak(Box::new(build(mode, &colors))));
        (colors, themes)
    });
    true
}

/// Whether system colors are in force ([`set_system_colors`]).
pub fn forced_colors() -> bool {
    SYSTEM.read().expect("theme lock").is_some()
}

fn build(mode: Mode, system: &[(String, String)]) -> Theme {
    let semantic = match mode {
        Mode::Light => LIGHT,
        Mode::Dark => DARK,
    };
    let mut raw: HashMap<String, String> = HashMap::new();
    for (k, v) in PALETTE {
        raw.insert(format!("color-{k}"), v.to_string());
    }
    for (k, v) in semantic {
        raw.insert(k.to_string(), v.to_string());
    }
    for (m, k, v) in OVERRIDES.get_or_init(Vec::new) {
        if m.is_none_or(|m| m == mode) {
            raw.insert(k.trim_start_matches("--").to_string(), v.clone());
        }
    }
    for (k, v) in system {
        raw.insert(k.clone(), v.clone());
    }
    let mut vars = HashMap::new();
    fn resolve(name: &str, raw: &HashMap<String, String>, depth: u8) -> Option<Color> {
        if depth > 8 {
            return None;
        }
        let v = raw.get(name)?;
        parse_css_color(v, &|n| resolve(n, raw, depth + 1))
    }
    for k in raw.keys() {
        if let Some(c) = resolve(k, &raw, 0) {
            vars.insert(k.clone(), c);
        }
    }
    Theme { mode, vars, raw }
}

impl Theme {
    pub fn get(mode: Mode) -> &'static Theme {
        static L: OnceLock<Theme> = OnceLock::new();
        static D: OnceLock<Theme> = OnceLock::new();
        if let Some((_, [light, dark])) = SYSTEM.read().expect("theme lock").as_ref() {
            return if mode == Mode::Light { light } else { dark };
        }
        match mode {
            Mode::Light => L.get_or_init(|| build(Mode::Light, &[])),
            Mode::Dark => D.get_or_init(|| build(Mode::Dark, &[])),
        }
    }

    /// Look up a custom property by name without `--`.
    pub fn var(&self, name: &str) -> Option<Color> {
        self.vars.get(name).copied()
    }

    /// The CSS source text of a token, e.g. `var(--color-neutral-900, oklch(...))`.
    pub fn raw(&self, name: &str) -> Option<&str> {
        self.raw.get(name).map(|s| s.as_str())
    }

    /// Resolve a Tailwind color name for a utility kind (`bg`, `text`, `ring`, ...).
    /// `kumo-base` -> `--color-kumo-base`, text utilities prefer `--text-color-*`.
    pub fn utility_color(&self, kind: &str, name: &str) -> Option<Color> {
        match name {
            "white" => return Some(self.var("color-white").unwrap_or(Color::WHITE)),
            "black" => return Some(self.var("color-black").unwrap_or(Color::BLACK)),
            "transparent" => return Some(Color::TRANSPARENT),
            _ => {}
        }
        if kind == "text" {
            if let Some(c) = self.var(&format!("text-color-{name}")) {
                return Some(c);
            }
        }
        self.var(&format!("color-{name}"))
    }

    /// All semantic tokens in declaration order: (name, color).
    pub fn semantic(&self) -> Vec<(&'static str, Color)> {
        let list = match self.mode {
            Mode::Light => LIGHT,
            Mode::Dark => DARK,
        };
        list.iter().filter_map(|(k, _)| self.var(k).map(|c| (*k, c))).collect()
    }
}

/// Font size and line height in px for a named size (`xs`, `sm`, `base`, `lg`, `xl`, ...).
pub fn type_scale(name: &str) -> Option<(f32, f32)> {
    for (n, size, lh) in TYPE_SCALE {
        if *n == name {
            let px: f32 = size.trim_end_matches("px").parse().ok()?;
            return Some((px, px * eval_ratio(lh)));
        }
    }
    // Tailwind v4 defaults for sizes Kumo does not override.
    Some(match name {
        "xl" => (20.0, 28.0),
        "2xl" => (24.0, 32.0),
        "3xl" => (30.0, 36.0),
        "4xl" => (36.0, 40.0),
        "5xl" => (48.0, 48.0),
        _ => return None,
    })
}

fn eval_ratio(s: &str) -> f32 {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix("calc(").and_then(|x| x.strip_suffix(')')) {
        let mut it = inner.split('/');
        let a: f32 = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(1.0);
        let b: f32 = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(1.0);
        return a / b;
    }
    s.parse().unwrap_or(1.5)
}

/// Kumo's font stacks, as used in emitted SVG `<text>` and HTML.
pub const FONT_SANS: &str = "-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', 'Noto Sans', Arial, sans-serif";
pub const FONT_MONO: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, 'Liberation Mono', 'Courier New', monospace";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_appearance_follows_the_system_or_stays() {
        for system in [Mode::Light, Mode::Dark] {
            assert_eq!(Appearance::System.mode(system), system);
            assert_eq!(Appearance::Light.mode(system), Mode::Light);
            assert_eq!(Appearance::Dark.mode(system), Mode::Dark);
        }
        for a in Appearance::ALL {
            assert_eq!(Appearance::parse(a.name()), a);
        }
        for unknown in ["", "Dark", "sepia"] {
            assert_eq!(Appearance::parse(unknown), Appearance::System);
        }
    }

    #[test]
    fn resolves_semantic_tokens() {
        let l = Theme::get(Mode::Light);
        let d = Theme::get(Mode::Dark);
        assert_eq!(l.utility_color("bg", "kumo-base").unwrap().hex(), "#ffffff");
        assert!(d.utility_color("bg", "kumo-base").unwrap().luminance() < 0.05);
        assert!(l.utility_color("text", "kumo-default").is_some());
        assert!(l.utility_color("bg", "kumo-brand").is_some());
        assert!(l.utility_color("ring", "kumo-line").unwrap().a < 0.2);
        assert_eq!(type_scale("base"), Some((14.0, 21.0)));
    }
}
