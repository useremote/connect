//! Kumo, Cloudflare's design system, as Rust components.
//!
//! Every component builds a renderer-agnostic [`Node`] tree that keeps Kumo's
//! original Tailwind classes. From one tree you get:
//!
//! - [`to_svg`]: a self-contained vector SVG, laid out with CSS flexbox/grid
//!   semantics and painted with exact token colors (no bitmaps, no fonts needed);
//! - [`to_html`]: semantic HTML styled by Kumo's own stylesheet
//!   ([`export::stylesheet`]), for any web stack;
//! - [`to_paint_json`]: a positioned, fully resolved paint tree as JSON for
//!   native renderers and game engines ([`layout()`] gives the same in Rust).
//!
//! ```
//! use kumo::prelude::*;
//! let button = Button::new("Deploy").variant(ButtonVariant::Primary);
//! let svg = kumo::to_svg(&button.render(), Mode::Light);
//! assert!(svg.starts_with("<svg"));
//! ```

pub mod color;
pub mod components;
pub mod export;
pub mod gallery;
pub mod gen;
pub mod layout;
pub mod node;
pub mod render;
pub mod text;
pub mod theme;
pub mod tw;

pub use layout::{layout, Laid, Opts};
pub use node::{Component, El, Node, States};
pub use theme::{Appearance, Mode, Theme};

/// Phosphor path data (256x256 viewBox) for an icon name and weight.
pub fn gen_icon_path(name: &str, weight: node::IconWeight) -> Option<&'static str> {
    #[cfg(feature = "all-icons")]
    let hit = gen::icons_all::ICONS_ALL.binary_search_by(|e| e.0.cmp(name)).ok().map(|i| &gen::icons_all::ICONS_ALL[i]);
    #[cfg(not(feature = "all-icons"))]
    let hit = None;
    let (_, reg, fill, bold) = hit.or_else(|| gen::icons::ICONS.iter().find(|(n, ..)| *n == name))?;
    Some(match weight {
        node::IconWeight::Fill if !fill.is_empty() => fill,
        node::IconWeight::Bold if !bold.is_empty() => bold,
        _ => reg,
    })
}

/// Render to SVG with default options (outlined text, 8px padding).
pub fn to_svg(node: &Node, mode: Mode) -> String {
    render::svg::render(node, &render::svg::SvgOpts { layout: Opts { mode, ..Default::default() }, ..Default::default() })
}

/// Render to SVG at a fixed width.
pub fn to_svg_width(node: &Node, mode: Mode, width: f32) -> String {
    render::svg::render(node, &render::svg::SvgOpts { layout: Opts { mode, width: Some(width), ..Default::default() }, ..Default::default() })
}

/// Render to an HTML fragment. Style it with [`export::stylesheet`] (Kumo's
/// CSS plus the utilities these builders add) and add
/// [`export::ELEMENTS_JS`] for behavior without a framework.
pub fn to_html(node: &Node) -> String {
    render::html::render(node)
}

/// Lay out and return the JSON paint tree (see [`render::paint`]).
pub fn to_paint_json(node: &Node, mode: Mode) -> String {
    render::paint::render(node, &render::paint::PaintOpts { layout: Opts { mode, ..Default::default() }, outlines: false })
}

pub mod prelude {
    pub use crate::components::*;
    pub use crate::node::{div, el, icon, span, Component, El, Node, States};
    pub use crate::theme::Mode;
}
