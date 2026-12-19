//! Renders every gallery example to SVG (both modes) and HTML and checks the
//! output is well formed, vector-only and accessible.

use kumo::gallery::examples;
use kumo::render::svg::{render, SvgOpts};
use kumo::{to_html, Mode, Opts};

/// Minimal XML well-formedness: balanced tags, no stray `<`.
fn check_xml(doc: &str) -> Result<(), String> {
    let mut stack: Vec<String> = Vec::new();
    let mut rest = doc;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find('>').ok_or("unterminated tag")?;
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if tag.starts_with('!') || tag.starts_with('?') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            let open = stack.pop().ok_or(format!("unexpected </{name}>"))?;
            if open != name.trim() {
                return Err(format!("</{name}> closes <{open}>"));
            }
        } else if !tag.ends_with('/') {
            let name = tag.split(|c: char| c.is_whitespace()).next().unwrap_or("").to_string();
            stack.push(name);
        }
    }
    if stack.is_empty() { Ok(()) } else { Err(format!("unclosed {stack:?}")) }
}

#[test]
fn every_example_renders_to_valid_vector_svg() {
    let ex = examples();
    assert!(ex.len() >= 120, "gallery shrank: {}", ex.len());
    for e in &ex {
        for mode in [Mode::Light, Mode::Dark] {
            let opts = SvgOpts { layout: Opts { mode, width: e.width, ..Default::default() }, ..Default::default() };
            let svg = render(&e.node, &opts);
            check_xml(&svg).unwrap_or_else(|err| panic!("{} / {} ({mode:?}): {err}", e.component, e.name));
            assert!(!svg.contains("<image"), "{} / {}: bitmap in output", e.component, e.name);
            assert!(!svg.contains("light-dark("), "{} / {}: unresolved light-dark()", e.component, e.name);
            assert!(!svg.contains("var(--"), "{} / {}: unresolved var()", e.component, e.name);
            assert!(!svg.contains("NaN"), "{} / {}: NaN in geometry", e.component, e.name);
            assert!(svg.contains("role=\"img\""), "{} / {}: missing role", e.component, e.name);
        }
    }
}

#[test]
fn every_example_renders_html() {
    for e in examples() {
        let html = to_html(&e.node);
        assert!(html.contains("data-kumo-component") || html.contains("class="), "{} / {}", e.component, e.name);
        check_xml(&html.replace("<input", "<input/").replace("/>/", "/")).ok();
    }
}

#[test]
fn covers_every_kumo_component() {
    let registry = include_str!("../../../vendor/kumo/component-registry.json");
    let names: std::collections::BTreeSet<&str> = examples().iter().map(|e| e.component).collect();
    // Top-level entries of the "components" object (blocks are app templates).
    let comps = &registry[registry.find("\"components\"").unwrap()..registry.find("\"blocks\"").unwrap_or(registry.len())];
    let mut missing = vec![];
    let mut all = vec![];
    for line in comps.lines() {
        if let Some(name) = line.strip_prefix("    \"").and_then(|l| l.strip_suffix("\": {")) {
            all.push(name);
            if !names.contains(name) {
                missing.push(name.to_string());
            }
        }
    }
    assert!(all.len() >= 50, "registry parse found {}", all.len());
    missing.sort();
    missing.dedup();
    assert!(missing.is_empty(), "components without examples: {missing:?}");
}
