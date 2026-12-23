//! Native windows for Kumo UI without a webview.
//!
//! An app describes its window as a Kumo [`kumo::Node`] tree each time its state changes. This crate lays the
//! tree out with Kumo's own engine, paints it with tiny-skia ([`paint`]) and handles the window: pointer and
//! keyboard input, focus, text fields, scrolling, tooltips, the clipboard and a custom title bar ([`ui`],
//! [`window`]). Any frame can also be rendered to a PNG without a window ([`render_png`]), which tests use.

mod a11y;
pub mod blur;
pub mod paint;
pub mod system;
pub mod ui;
pub mod window;

pub use accesskit;
pub use kumo;
pub use tiny_skia;
pub use winit;

use kumo::{Mode, Node, Opts};

/// Lay out `node` in a `width` x `height` window and paint it at `scale` on the theme's canvas color.
pub fn render_pixmap(node: &Node, width: f32, height: f32, scale: f32, mode: Mode) -> Option<tiny_skia::Pixmap> {
    let laid = kumo::layout(node, &Opts { mode, width: Some(width), height: Some(height), viewport: width, viewport_h: height, ..Default::default() });
    let canvas = kumo::Theme::get(mode).utility_color("bg", "kumo-canvas");
    paint::render(&laid, scale, mode, canvas, &mut paint::Cache::default())
}

/// [`render_pixmap`] as PNG bytes.
pub fn render_png(node: &Node, width: f32, height: f32, scale: f32, mode: Mode) -> Option<Vec<u8>> {
    render_pixmap(node, width, height, scale, mode)?.encode_png().ok()
}
