mod fixtures;
use remote_ui::kumo::layout::{Kind, Laid};

fn dump(l: &Laid, depth: usize, max: usize) {
    if depth > max { return; }
    let label = match &l.kind {
        Kind::Box(b) => format!("{}{}", b.tag, b.key.as_ref().map(|k| format!("#{k}")).unwrap_or_default()),
        Kind::Para(p) => format!("text {:?}", p.runs.iter().map(|r| r.text.clone()).collect::<String>()),
        Kind::Icon { name, .. } => format!("icon {name}"),
        Kind::Vector { .. } => "vector".into(),
    };
    println!("{}{} [{:.0},{:.0} {:.0}x{:.0}]", "  ".repeat(depth), label, l.rect.x, l.rect.y, l.rect.w, l.rect.h);
    for c in &l.children { dump(c, depth + 1, max); }
}

#[test]
fn layout_dump() {
    let scen = std::env::var("SCEN").unwrap_or("settings".into());
    let depth: usize = std::env::var("DEPTH").ok().and_then(|d| d.parse().ok()).unwrap_or(8);
    let mut h = fixtures::Harness::new(&scen);
    if let Some(l) = h.ui.laid() { dump(l, 0, depth); }
}

#[test]
fn zoom() {
    use remote_ui::kumo_native::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
    let Ok(spec) = std::env::var("ZOOM") else { return };
    // name,x,y,w,h
    let p: Vec<&str> = spec.split(',').collect();
    let (name, x, y, w, h): (&str, f32, f32, u32, u32) = (p[0], p[1].parse().unwrap(), p[2].parse().unwrap(), p[3].parse().unwrap(), p[4].parse().unwrap());
    let base = std::path::Path::new("C:/Users/Matthew/.t3/projects/useremote/rust-ui-parity/out");
    let a = Pixmap::load_png(base.join(format!("host/{name}.png"))).unwrap();
    let b = Pixmap::load_png(base.join(format!("rust-host/{name}.png"))).unwrap();
    let z = 4u32;
    let mut out = Pixmap::new(w * z, h * z * 2 + 8).unwrap();
    let _ = (PixmapPaint::default(), FilterQuality::Nearest, Transform::identity());
    for (n, src) in [&a, &b].iter().enumerate() {
        for yy in 0..h * z {
            for xx in 0..w * z {
                let sx = x as u32 + xx / z;
                let sy = y as u32 + yy / z;
                let si = ((sy * src.width() + sx) * 4) as usize;
                let di = (((yy + n as u32 * (h * z + 8)) * w * z + xx) * 4) as usize;
                out.data_mut()[di..di + 4].copy_from_slice(&src.data()[si..si + 4]);
            }
        }
    }
    out.save_png(base.join("zoom.png")).unwrap();
}
