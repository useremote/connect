//! Language-neutral paint tree as JSON, for renderers that are not a browser:
//! SwiftUI, Jetpack Compose, Flutter, Unity, Godot, a canvas or a GPU UI.
//!
//! Every node is absolutely positioned in px (top-left origin) and fully
//! resolved: colors are sRGB hex (`#rrggbb` or `#rrggbbaa`), text is laid out
//! into positioned runs, icons carry their path data. Painting it in order
//! (parents before children, siblings in array order) reproduces the SVG.
//!
//! ```json
//! { "format": "kumo-paint", "version": 1, "mode": "light", "width": 120, "height": 36,
//!   "root": { "type": "box", "rect": [x, y, w, h], "children": [ ... ] } }
//! ```
//!
//! Node types:
//! - `box`: `background`, `gradient {angle, stops}`, `border {widths: [t, r, b, l], color, dashed}`,
//!   `radius: [tl, tr, br, bl]`, `ring {width, color, inset}` (a band outside the box, or
//!   inside when `inset`), `outline {width, color, offset}`, `shadows [{x, y, blur, spread,
//!   color, inset}]`, `opacity`, `clip` (clip children to the rounded rect), `z`,
//!   `transform {translate: [x, y], rotate}` (degrees about the center).
//! - `text`: `runs [{text, x, baseline, width, size, weight, family, color, underline, path?}]`.
//!   `path` is the run outlined as SVG path data when outlines are requested, so a
//!   renderer needs no fonts.
//! - `icon`: Phosphor `path` in a 256x256 box, scaled to `rect`; `fill` color.
//! - `vector`: an SVG fragment `svg` with `viewBox`, scaled to `rect` (charts, maps, logos).

use crate::layout::{self, Kind, Laid, Opts};
use crate::node::{IconWeight, Node};
use crate::text::{self, FontId};
use serde_json::{json, Value};

/// Options for [`render`].
#[derive(Clone, Copy, Debug, Default)]
pub struct PaintOpts {
    pub layout: Opts,
    /// Include glyph outlines for every text run.
    pub outlines: bool,
}

fn r2(v: f32) -> f64 {
    ((v as f64) * 100.0).round() / 100.0
}

fn rect(l: &Laid) -> Value {
    json!([r2(l.rect.x), r2(l.rect.y), r2(l.rect.w), r2(l.rect.h)])
}

fn node(l: &Laid, opts: &PaintOpts) -> Value {
    let mut v = match &l.kind {
        Kind::Box(b) => {
            let mut o = json!({ "type": "box", "rect": rect(l) });
            let m = o.as_object_mut().unwrap();
            if !b.tag.is_empty() {
                m.insert("tag".into(), json!(b.tag));
            }
            if let Some(c) = &b.component {
                m.insert("component".into(), json!(c));
            }
            if let Some(lbl) = &b.label {
                m.insert("label".into(), json!(lbl));
            }
            if let Some(bg) = b.bg.filter(|c| !c.is_transparent()) {
                m.insert("background".into(), json!(bg.hex_alpha()));
            }
            if let Some((angle, stops)) = &b.gradient {
                m.insert("gradient".into(), json!({ "angle": r2(*angle), "stops": stops.iter().map(|c| c.hex_alpha()).collect::<Vec<_>>() }));
            }
            if b.border.iter().any(|w| *w > 0.0) && !b.border_color.is_transparent() {
                m.insert("border".into(), json!({ "widths": b.border.map(r2), "color": b.border_color.hex_alpha(), "dashed": b.border_dashed }));
            }
            if b.radius.iter().any(|r| *r > 0.0) {
                m.insert("radius".into(), json!(b.radius.map(r2)));
            }
            if b.ring > 0.0 && !b.ring_color.is_transparent() {
                m.insert("ring".into(), json!({ "width": r2(b.ring), "color": b.ring_color.hex_alpha(), "inset": b.ring_inset }));
            }
            if b.outline > 0.0 && !b.outline_color.is_transparent() {
                m.insert("outline".into(), json!({ "width": r2(b.outline), "color": b.outline_color.hex_alpha(), "offset": r2(b.outline_offset) }));
            }
            let shadows: Vec<Value> = b
                .shadows
                .iter()
                .filter(|s| !s.color.is_transparent())
                .map(|s| json!({ "x": r2(s.x), "y": r2(s.y), "blur": r2(s.blur), "spread": r2(s.spread), "color": s.color.hex_alpha(), "inset": s.inset }))
                .collect();
            if !shadows.is_empty() {
                m.insert("shadows".into(), json!(shadows));
            }
            if b.opacity < 0.999 {
                m.insert("opacity".into(), json!(r2(b.opacity)));
            }
            if b.clip {
                m.insert("clip".into(), json!(true));
            }
            if b.z != 0 {
                m.insert("z".into(), json!(b.z));
            }
            let tx = b.translate.0 + b.translate_pct.0 / 100.0 * l.rect.w;
            let ty = b.translate.1 + b.translate_pct.1 / 100.0 * l.rect.h;
            if tx != 0.0 || ty != 0.0 || b.rotate != 0.0 {
                m.insert("transform".into(), json!({ "translate": [r2(tx), r2(ty)], "rotate": r2(b.rotate) }));
            }
            o
        }
        Kind::Para(p) => {
            let runs: Vec<Value> = p
                .pieces
                .iter()
                .filter(|piece| !piece.text.trim().is_empty())
                .map(|piece| {
                    let run = &p.runs[piece.run];
                    let mut ts = run.ts;
                    ts.line_height = p.line_height;
                    let (family, weight) = match ts.font {
                        FontId::Sans400 => ("sans", 400),
                        FontId::Sans500 => ("sans", 500),
                        FontId::Sans600 => ("sans", 600),
                        FontId::Mono400 => ("mono", 400),
                    };
                    let mut r = json!({
                        "text": piece.text, "x": r2(piece.x), "baseline": r2(piece.baseline), "width": r2(piece.width),
                        "size": r2(ts.size), "weight": weight, "family": family, "color": run.color.hex_alpha(),
                    });
                    if run.underline {
                        r["underline"] = json!(true);
                    }
                    if ts.tabular {
                        r["tabular"] = json!(true);
                    }
                    if opts.outlines {
                        r["path"] = json!(text::outline(&piece.text, &ts, piece.x, piece.baseline));
                    }
                    r
                })
                .collect();
            json!({ "type": "text", "rect": rect(l), "runs": runs })
        }
        Kind::Icon { name, weight, color } => {
            let w = match weight {
                IconWeight::Regular => "regular",
                IconWeight::Fill => "fill",
                IconWeight::Bold => "bold",
            };
            json!({ "type": "icon", "rect": rect(l), "name": name, "weight": w, "fill": color.hex_alpha(), "path": crate::gen_icon_path(name, *weight) })
        }
        Kind::Vector { view_box, body, color } => {
            let body = crate::render::svg::resolve_vector_css(&body.replace("currentColor", &color.hex()), opts.layout.mode);
            json!({ "type": "vector", "rect": rect(l), "viewBox": [view_box.0, view_box.1, view_box.2, view_box.3], "svg": body })
        }
    };
    if !l.children.is_empty() {
        v["children"] = Value::Array(l.children.iter().map(|c| node(c, opts)).collect());
    }
    v
}

/// Lay out `node` and return its paint tree.
pub fn render_value(n: &Node, opts: &PaintOpts) -> Value {
    let laid = layout::layout(n, &opts.layout);
    json!({
        "format": "kumo-paint",
        "version": 1,
        "mode": opts.layout.mode.name(),
        "width": r2(laid.rect.w),
        "height": r2(laid.rect.h),
        "root": node(&laid, opts),
    })
}

/// Lay out `node` and return its paint tree as pretty JSON.
pub fn render(n: &Node, opts: &PaintOpts) -> String {
    serde_json::to_string_pretty(&render_value(n, opts)).unwrap_or_default()
}
