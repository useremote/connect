//! `kumo` command-line tool: export every Kumo component as SVG, HTML and a
//! JSON paint tree, export design tokens for other platforms, and render
//! single examples.

use kumo::gallery::{examples, Example};
use kumo::render::paint::{self, PaintOpts};
use kumo::render::svg::{self, SvgOpts, TextMode};
use kumo::{Mode, Opts};
use std::fs;
use std::path::{Path, PathBuf};

const USAGE: &str = "kumo: Kumo UI components as vector SVG, HTML, a paint tree and design tokens

USAGE:
  kumo export <dir>              Write every example as SVG (light, dark), HTML and
                                 JSON paint trees, plus CSS, tokens and a gallery page
  kumo list                      List components and examples
  kumo svg <Component> <example> [--dark] [--live-text] [--width N]
  kumo html <Component> <example>
  kumo paint <Component> <example> [--dark] [--outlines] [--width N]
                                 JSON paint tree for native and game renderers
  kumo tokens <format>           css | json | scss | ts | swift | kotlin | dart | rust | csv
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("export") => export(Path::new(args.get(1).map(String::as_str).unwrap_or("exports"))),
        Some("list") => {
            for e in examples() {
                println!("{} {}", e.component, e.name);
            }
            0
        }
        Some("svg") => one(&args, Out::Svg),
        Some("paint") => one(&args, Out::Paint),
        Some("debug") => {
            let e = examples().into_iter().find(|e| e.component.eq_ignore_ascii_case(&args[1]) && e.name == args[2]).expect("example");
            let laid = kumo::layout(&e.node, &Opts { width: e.width, ..Default::default() });
            dump(&laid, 0);
            0
        }
        Some("html") => one(&args, Out::Html),
        Some("tokens") => match kumo::export::tokens(args.get(1).map(String::as_str).unwrap_or("css")) {
            Some(s) => {
                print!("{s}");
                0
            }
            None => {
                eprintln!("unknown token format");
                2
            }
        },
        _ => {
            eprint!("{USAGE}");
            2
        }
    };
    std::process::exit(code);
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

#[derive(PartialEq)]
enum Out {
    Svg,
    Html,
    Paint,
}

fn one(args: &[String], out: Out) -> i32 {
    let (Some(c), Some(n)) = (args.get(1), args.get(2)) else {
        eprint!("{USAGE}");
        return 2;
    };
    let Some(e) = examples().into_iter().find(|e| e.component.eq_ignore_ascii_case(c) && &e.name == n) else {
        eprintln!("no example {c} {n}; see `kumo list`");
        return 1;
    };
    let mode = if args.iter().any(|a| a == "--dark") { Mode::Dark } else { Mode::Light };
    let width = flag_value(args, "--width").and_then(|w| w.parse().ok()).or(e.width);
    let layout = Opts { mode, width, ..Default::default() };
    match out {
        Out::Svg => {
            let text = if args.iter().any(|a| a == "--live-text") { TextMode::Live } else { TextMode::Outline };
            print!("{}", svg::render(&e.node, &SvgOpts { layout, text, ..Default::default() }));
        }
        Out::Paint => print!("{}", paint::render(&e.node, &PaintOpts { layout, outlines: args.iter().any(|a| a == "--outlines") })),
        Out::Html => print!("{}", kumo::to_html(&e.node)),
    }
    0
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if ch.is_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

fn write(path: PathBuf, data: &str) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).expect("create dir");
    }
    fs::write(&path, data).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

fn render_svg(e: &Example, mode: Mode, text: TextMode) -> String {
    svg::render(&e.node, &SvgOpts { layout: Opts { mode, width: e.width, ..Default::default() }, text, ..Default::default() })
}

fn export(dir: &Path) -> i32 {
    let list = examples();
    let mut rows = String::new();
    let mut count = 0;
    let mut components: Vec<&str> = Vec::new();
    for e in &list {
        let c = slug(e.component);
        if !components.contains(&e.component) {
            components.push(e.component);
        }
        let light = render_svg(e, Mode::Light, TextMode::Outline);
        let dark = render_svg(e, Mode::Dark, TextMode::Outline);
        write(dir.join("svg/light").join(&c).join(format!("{}.svg", e.name)), &light);
        write(dir.join("svg/dark").join(&c).join(format!("{}.svg", e.name)), &dark);
        write(dir.join("svg-live-text/light").join(&c).join(format!("{}.svg", e.name)), &render_svg(e, Mode::Light, TextMode::Live));
        for mode in [Mode::Light, Mode::Dark] {
            let tree = paint::render(&e.node, &PaintOpts { layout: Opts { mode, width: e.width, ..Default::default() }, outlines: false });
            write(dir.join("paint").join(mode.name()).join(&c).join(format!("{}.json", e.name)), &tree);
        }
        let html = kumo::to_html(&e.node);
        write(dir.join("html").join(&c).join(format!("{}.html", e.name)), &html);
        let w = e.width.map(|w| format!("width:{w}px;")).unwrap_or_default();
        rows.push_str(&format!(
            r#"<section class="ex" id="{c}-{n}"><h3>{comp} <span>{n}</span></h3><div class="cells"><figure class="light"><figcaption>SVG, light</figcaption><img src="svg/light/{c}/{n}.svg" alt="{comp} {n}, light"></figure><figure class="dark"><figcaption>SVG, dark</figcaption><img src="svg/dark/{c}/{n}.svg" alt="{comp} {n}, dark"></figure><figure class="ref"><figcaption>HTML + Kumo CSS</figcaption><div class="live" style="{w}">{html}</div></figure></div></section>"#,
            comp = e.component,
            n = e.name
        ));
        count += 1;
    }
    write(dir.join("css/kumo.css"), &kumo::export::stylesheet());
    write(dir.join("css/kumo-elements.js"), kumo::export::ELEMENTS_JS);
    write(dir.join("paint/kumo-paint-canvas.js"), kumo::export::PAINT_CANVAS_JS);
    for (fmt, file) in kumo::export::TOKEN_FILES {
        write(dir.join("tokens").join(file), &kumo::export::tokens(fmt).unwrap());
    }
    let nav: String = components.iter().map(|c| format!(r##"<a href="#{}-{}">{c}</a>"##, slug(c), list.iter().find(|e| e.component == *c).unwrap().name)).collect();
    let page = format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Kumo components: SVG and HTML</title><link rel="stylesheet" href="css/kumo.css"><style>{GALLERY_CSS}</style></head><body><header><h1>Kumo components</h1><p>{count} examples across {nc} components. Each row shows the Rust-rendered SVG in light and dark mode, and the same tree as HTML styled by Kumo's own CSS.</p><nav>{nav}</nav></header><main>{rows}</main><script src="css/kumo-elements.js"></script></body></html>"#,
        nc = components.len()
    );
    write(dir.join("index.html"), &page);
    println!("exported {count} examples ({} components) to {}", components.len(), dir.display());
    0
}

const GALLERY_CSS: &str = r#"
body{margin:0;font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif;font-size:14px;background:var(--color-kumo-canvas,#fafafa);color:var(--text-color-kumo-default,#18181b)}
header{position:sticky;top:0;z-index:5;background:var(--color-kumo-base,#fff);border-bottom:1px solid var(--color-kumo-line,#e5e5e5);padding:16px 24px}
h1{font-size:20px;font-weight:600;margin:0 0 4px}header p{margin:0 0 8px;color:var(--text-color-kumo-subtle,#737373)}
nav{display:flex;flex-wrap:wrap;gap:4px 12px}nav a{color:var(--text-color-kumo-link);text-decoration:none}
main{padding:16px 24px;display:grid;gap:16px}
.ex h3{font-size:14px;font-weight:600;margin:0 0 8px}.ex h3 span{font-weight:400;color:var(--text-color-kumo-subtle,#737373)}
.cells{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px}
figure{margin:0;border-radius:8px;padding:12px;box-shadow:0 0 0 1px var(--color-kumo-line,#e5e5e5);overflow:auto}
figure.light{background:#fafafa}figure.dark{background:#1a1a1a}figure.ref{background:var(--color-kumo-canvas,#fafafa)}
figcaption{font-size:12px;color:#737373;margin-bottom:8px}img{display:block;max-width:100%;height:auto}
@media (max-width:900px){.cells{grid-template-columns:1fr}}
"#;

fn dump(l: &kumo::Laid, d: usize) {
    let k = match &l.kind {
        kumo::layout::Kind::Box(b) => format!("box {} bg={:?} grad={:?} ring={} clip={}", b.tag, b.bg.map(|c| c.hex_alpha()), b.gradient.as_ref().map(|g| g.1.iter().map(|c| c.hex()).collect::<Vec<_>>()), b.ring, b.clip),
        kumo::layout::Kind::Para(p) => format!("text {:?}", p.runs.iter().map(|r| r.text.clone()).collect::<Vec<_>>()),
        kumo::layout::Kind::Icon { name, .. } => format!("icon {name}"),
        kumo::layout::Kind::Vector { .. } => "vector".into(),
    };
    println!("{}{:.1},{:.1} {:.1}x{:.1} {k}", "  ".repeat(d), l.rect.x, l.rect.y, l.rect.w, l.rect.h);
    for c in &l.children {
        dump(c, d + 1);
    }
}
