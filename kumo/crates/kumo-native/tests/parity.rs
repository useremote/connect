//! The native painter draws the same pixels as Kumo's SVG export, rendered by resvg, for every gallery example.

use kumo::gallery::examples;
use kumo::render::svg::{render_laid, SvgOpts};
use kumo::{Mode, Opts};
use kumo_native::paint::{self, Cache};
use tiny_skia::{Pixmap, Transform};

/// Share of pixels whose channels differ by more than `tol`, and the mean channel difference.
fn diff(a: &Pixmap, b: &Pixmap, tol: u8) -> (f64, f64) {
    let (mut off, mut sum) = (0usize, 0u64);
    for (pa, pb) in a.data().chunks(4).zip(b.data().chunks(4)) {
        let d = pa.iter().zip(pb).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        sum += d as u64;
        if d > tol {
            off += 1;
        }
    }
    let n = (a.data().len() / 4).max(1) as f64;
    (off as f64 / n, sum as f64 / n)
}

#[test]
fn native_paint_matches_the_svg_export() {
    let mut cache = Cache::default();
    let mut worst: Vec<(f64, f64, String)> = Vec::new();
    let out = std::env::var_os("KUMO_PARITY_OUT").map(std::path::PathBuf::from);
    for e in examples() {
        for mode in [Mode::Light, Mode::Dark] {
            let opts = Opts { mode, width: e.width, ..Default::default() };
            let laid = kumo::layout(&e.node, &opts);
            let bg = kumo::Theme::get(mode).utility_color("bg", "kumo-canvas");
            let native = paint::render(&laid, 2.0, mode, bg, &mut cache).unwrap();
            let svg = render_laid(&laid, &SvgOpts { layout: opts, pad: 0.0, ..Default::default() });
            // The loader spins natively; the SVG shows its first SMIL values. Compared by hand instead.
            if svg.contains("animateTransform") {
                continue;
            }
            let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).unwrap();
            let mut reference = Pixmap::new(native.width(), native.height()).unwrap();
            reference.fill(paint_color(bg));
            resvg::render(&tree, Transform::from_scale(2.0, 2.0), &mut reference.as_mut());
            let (off, mean) = diff(&native, &reference, 24);
            let name = format!("{}-{}-{}", e.component, e.name, mode.name());
            if let Some(dir) = &out {
                std::fs::create_dir_all(dir).unwrap();
                native.save_png(dir.join(format!("{name}-native.png"))).unwrap();
                reference.save_png(dir.join(format!("{name}-svg.png"))).unwrap();
            }
            worst.push((off, mean, name));
        }
    }
    worst.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    for (off, mean, name) in worst.iter().take(12) {
        println!("{:>6.3}% off  mean {:>5.2}  {name}", off * 100.0, mean);
    }
    let bad: Vec<_> = worst.iter().filter(|w| w.0 > 0.01).collect();
    assert!(bad.is_empty(), "{} examples differ in more than 1% of pixels: {:?}", bad.len(), bad.iter().map(|b| &b.2).collect::<Vec<_>>());
}

fn paint_color(c: Option<kumo::color::Color>) -> tiny_skia::Color {
    c.map(|c| tiny_skia::Color::from_rgba(c.r, c.g, c.b, c.a).unwrap()).unwrap_or(tiny_skia::Color::WHITE)
}

/// As in CSS, a box you can see through has its shadow around it only.
#[test]
fn a_shadow_is_not_drawn_inside_a_see_through_box() {
    use kumo::prelude::*;
    let node: Node = div().class("p-10").child(div().class("h-10 w-20 rounded-lg shadow-lg")).into();
    let laid = kumo::layout(&node, &Opts { mode: Mode::Light, width: Some(200.0), ..Default::default() });
    let white = kumo::color::Color::WHITE;
    let p = paint::render(&laid, 1.0, Mode::Light, Some(white), &mut Cache::default()).unwrap();
    let at = |x, y| p.pixel(x, y).unwrap().red();
    assert_eq!(at(60, 60), 255, "inside");
    assert_eq!(at(60, 78), 255, "inside, by the bottom edge");
    assert!(at(60, 84) < 250, "below the box: {}", at(60, 84));
}
