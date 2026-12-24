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
