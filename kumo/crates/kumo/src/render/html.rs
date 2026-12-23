//! Renders a node tree to semantic HTML that Kumo's own stylesheet styles.
//!
//! States become the same `data-*` and ARIA attributes Base UI sets, so the
//! output matches the React components when `kumo.css` is loaded.

use crate::node::{IconWeight, Node, States};
use crate::render::svg::esc;
use std::fmt::Write;

const VOID: &[&str] = &["input", "img", "br", "hr", "meta", "link", "source", "col", "area", "base", "wbr"];

fn state_attrs(tag: &str, s: States, existing: &[(String, String)], out: &mut String) {
    let has = |k: &str| existing.iter().any(|(a, _)| a == k);
    let mut add = |k: &str, v: &str| {
        if !has(k) {
            let _ = write!(out, r#" {k}="{v}""#);
        }
    };
    if s.contains(States::DISABLED) {
        add("data-disabled", "");
        if matches!(tag, "button" | "input" | "select" | "textarea" | "fieldset") {
            add("disabled", "");
        } else {
            add("aria-disabled", "true");
        }
    }
    if s.contains(States::CHECKED) {
        add("data-checked", "");
    }
    if s.contains(States::INDETERMINATE) {
        add("data-indeterminate", "");
    }
    if s.contains(States::OPEN) {
        add("data-open", "");
        add("data-state", "open");
    }
    if s.contains(States::SELECTED) {
        add("data-selected", "");
        add("data-active", "");
    }
    if s.contains(States::HIGHLIGHTED) {
        add("data-highlighted", "");
    }
    if s.contains(States::PRESSED) {
        add("data-pressed", "");
    }
    if s.contains(States::INVALID) {
        add("data-invalid", "");
        add("aria-invalid", "true");
    }
    if s.contains(States::CURRENT) {
        add("aria-current", "page");
    }
    // Pseudo states cannot be forced in HTML; expose them for previews.
    for (flag, name) in [(States::HOVER, "hover"), (States::FOCUS_VISIBLE, "focus-visible"), (States::ACTIVE, "active")] {
        if s.contains(flag) {
            add(&format!("data-kumo-preview-{name}"), "");
        }
    }
}

/// Inline SVG markup for a Phosphor icon, matching `@phosphor-icons/react` output.
pub fn icon_svg(name: &str, weight: IconWeight, class: &str) -> String {
    let Some(d) = crate::gen_icon_path(name, weight) else { return String::new() };
    let class = if class.is_empty() { String::new() } else { format!(r#" class="{}""#, esc(class)) };
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1em" height="1em" fill="currentColor" viewBox="0 0 256 256" aria-hidden="true"{class}><path d="{d}"/></svg>"#)
}

fn write_node(n: &Node, out: &mut String, depth: usize, pretty: bool) {
    let indent = |out: &mut String, d: usize| {
        if pretty {
            out.push('\n');
            for _ in 0..d {
                out.push_str("  ");
            }
        }
    };
    match n {
        Node::Text(t) => out.push_str(&esc(t)),
        Node::Icon(i) => {
            indent(out, depth);
            out.push_str(&icon_svg(&i.name, i.weight, &i.class));
        }
        Node::Vector(v) => {
            indent(out, depth);
            let (x, y, w, h) = v.view_box;
            let class = if v.class.is_empty() { String::new() } else { format!(r#" class="{}""#, esc(&v.class)) };
            let _ = write!(out, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{x} {y} {w} {h}" aria-hidden="true"{class}>{}</svg>"#, v.width, v.height, v.body);
        }
        Node::El(e) => {
            indent(out, depth);
            let _ = write!(out, "<{}", e.tag);
            if !e.class.is_empty() {
                let _ = write!(out, r#" class="{}""#, esc(&crate::tw::merge(&e.class)));
            }
            for (k, v) in &e.attrs {
                if v.is_empty() && (k.starts_with("data-") || matches!(k.as_str(), "disabled" | "checked" | "open" | "hidden" | "required" | "readonly" | "popover" | "inert")) {
                    let _ = write!(out, " {k}");
                } else {
                    let _ = write!(out, r#" {k}="{}""#, esc(v));
                }
            }
            state_attrs(&e.tag, e.states, &e.attrs, out);
            if !e.vars.is_empty() || !e.style.is_empty() {
                let mut st = String::new();
                for (k, v) in &e.vars {
                    let _ = write!(st, "--{k}:{v};");
                }
                for (k, v) in &e.style {
                    let _ = write!(st, "{k}:{v};");
                }
                let _ = write!(out, r#" style="{}""#, esc(&st));
            }
            out.push('>');
            if VOID.contains(&e.tag.as_str()) {
                return;
            }
            let inline_only = e.children.iter().all(|c| matches!(c, Node::Text(_)));
            for c in &e.children {
                write_node(c, out, depth + 1, pretty && !inline_only);
            }
            if !inline_only {
                indent(out, depth);
            }
            let _ = write!(out, "</{}>", e.tag);
        }
    }
}

/// Render to an HTML fragment.
pub fn render(node: &Node) -> String {
    let mut s = String::new();
    write_node(node, &mut s, 0, true);
    s.trim_start().to_string()
}

/// Render to a compact single-line HTML fragment.
pub fn render_compact(node: &Node) -> String {
    let mut s = String::new();
    write_node(node, &mut s, 0, false);
    s
}
