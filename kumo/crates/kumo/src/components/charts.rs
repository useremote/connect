//! Kumo charts and maps as native vectors. Kumo draws these with ECharts and
//! d3-geo; here the same palette, axis styling and geometry are computed in
//! Rust, so they render to SVG, HTML or a paint tree without a JS runtime.
//!
//! Mode-dependent colors are written as CSS `light-dark(light, dark)`. Browsers
//! resolve them from Kumo's `color-scheme`; the SVG renderer picks the branch.

use crate::node::{div, el, span, Component, El, Node, Vector};
use std::fmt::Write;

// ------------------------------------------------------------------ palette

/// `ChartPalette` from Kumo: categorical, semantic, sequential and map colors.
pub mod palette {
    pub const CATEGORICAL_LIGHT: [&str; 6] = ["#4290F0", "#F5B647", "#E8649D", "#8D58EE", "#50C3B6", "#D37536"];
    pub const CATEGORICAL_DARK: [&str; 6] = ["#4290F0", "#EEB720", "#E8649D", "#8D58EE", "#50C3B6", "#D37536"];
    pub const SEQUENTIAL_BLUES_LIGHT: [&str; 5] = ["#E1EAF4", "#8EBCF6", "#4290F0", "#0E58B4", "#03254F"];
    pub const SEQUENTIAL_BLUES_DARK: [&str; 5] = ["#03254F", "#0E58B4", "#4290F0", "#A6BFDD", "#E1EAF4"];
    pub const MAP_SCALE_LIGHT: [&str; 5] = ["#C8DEFB", "#8FBDF6", "#4290F0", "#1E60BE", "#0A3A7A"];
    pub const MAP_SCALE_DARK: [&str; 5] = ["#26456C", "#2C68BE", "#4290F0", "#79AEF4", "#BBD6FA"];
    pub const MAP_AREA: (&str, &str) = ("#E5E7EB", "#2B2C31");
    pub const TEXT_PRIMARY: (&str, &str) = ("#6B7280", "#9CA3AF");
    pub const TEXT_SECONDARY: (&str, &str) = ("#9CA3AF", "#6B7280");

    /// Semantic colors: Attention, Warning, Success, Neutral, Disabled, Skeleton.
    pub fn semantic(name: &str) -> (&'static str, &'static str) {
        match name {
            "Attention" => ("#FC574A", "#FC574A"),
            "Warning" => ("#F8A054", "#F8A054"),
            "Success" => ("#00A63E", "#00A63E"),
            "Neutral" => ("#B9D6FF", "#8EC5FF"),
            "Disabled" => ("#CBCBCB", "#878787"),
            _ => ("#DDDDDD", "#5C5C5C"),
        }
    }

    /// The categorical color for a series index as a mode-aware CSS value.
    pub fn categorical(i: usize) -> String {
        ld((CATEGORICAL_LIGHT[i % 6], CATEGORICAL_DARK[i % 6]))
    }

    /// `light-dark(a, b)`, collapsed when both modes agree.
    pub fn ld((l, d): (&str, &str)) -> String {
        if l.eq_ignore_ascii_case(d) {
            l.to_string()
        } else {
            format!("light-dark({l},{d})")
        }
    }

    /// Tailwind class giving an element this pair as a background. It uses
    /// `light-dark()`, which follows Kumo's `data-mode` like its own tokens.
    pub fn bg_class((l, d): (&str, &str)) -> String {
        format!("bg-[color:{}]", ld((l, d)))
    }

    /// Tailwind class giving an element this pair as text color.
    pub fn text_class((l, d): (&str, &str)) -> String {
        format!("text-[color:{}]", ld((l, d)))
    }

    pub fn categorical_pair(i: usize) -> (&'static str, &'static str) {
        (CATEGORICAL_LIGHT[i % 6], CATEGORICAL_DARK[i % 6])
    }
}

use palette::{ld, text_class};

fn f(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

fn hash_id(prefix: &str, parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for p in parts {
        for b in p.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{prefix}{:x}", h & 0xffff_ffff)
}

/// An absolutely positioned label inside a chart container.
fn label(text: &str, x: f64, y: f64, w: f64, align: &str, class: &str) -> El {
    div()
        .class("absolute whitespace-nowrap text-xs")
        .class(align)
        .class(class)
        .style("left", format!("{}px", f(x)))
        .style("top", format!("{}px", f(y)))
        .style("width", format!("{}px", f(w)))
        .text(text)
}

fn chart_box(w: f64, h: f64, component: &str, aria: &str) -> El {
    div()
        .attr("data-kumo-component", component)
        .attr("role", "img")
        .attr("aria-label", aria)
        .class("relative")
        .style("width", format!("{}px", f(w)))
        .style("height", format!("{}px", f(h)))
}

fn plot(w: f64, h: f64, body: String) -> Node {
    div().class("absolute left-0 top-0").child(Vector { width: w as f32, height: h as f32, view_box: (0.0, 0.0, w as f32, h as f32), body, class: String::new() }).into()
}

/// "Nice" axis step and top for a 0-based value axis.
pub fn nice_ticks(max: f64, count: usize) -> (f64, f64) {
    let max = if max <= 0.0 { 1.0 } else { max };
    let raw = max / count.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let r = raw / mag;
    let step = mag * if r <= 1.0 { 1.0 } else if r <= 2.0 { 2.0 } else if r <= 2.5 { 2.5 } else if r <= 5.0 { 5.0 } else { 10.0 };
    (step, (max / step).ceil() * step)
}

fn fmt_value(v: f64) -> String {
    let a = v.abs();
    if a >= 1e9 {
        format!("{}B", f(v / 1e9))
    } else if a >= 1e6 {
        format!("{}M", f(v / 1e6))
    } else if a >= 1e3 {
        format!("{}k", f(v / 1e3))
    } else {
        f(v)
    }
}

/// `HH:MM` in UTC for a Unix timestamp in milliseconds.
pub fn fmt_time(ms: f64) -> String {
    let s = (ms / 1000.0).floor() as i64;
    format!("{:02}:{:02}", s.div_euclid(3600).rem_euclid(24), s.div_euclid(60).rem_euclid(60))
}

// ------------------------------------------------------------------ ChartLegend

/// Kumo `ChartLegend.SmallItem` / `LargeItem`.
#[derive(Clone, Debug)]
pub struct ChartLegend {
    pub name: String,
    pub color: (String, String),
    pub value: Option<String>,
    pub unit: Option<String>,
    pub large: bool,
    pub inactive: bool,
}

impl ChartLegend {
    pub fn small(name: &str, color: (&str, &str), value: Option<&str>) -> Self {
        ChartLegend { name: name.into(), color: (color.0.into(), color.1.into()), value: value.map(Into::into), unit: None, large: false, inactive: false }
    }
    pub fn large(name: &str, color: (&str, &str), value: &str, unit: Option<&str>) -> Self {
        ChartLegend { name: name.into(), color: (color.0.into(), color.1.into()), value: Some(value.into()), unit: unit.map(Into::into), large: true, inactive: false }
    }
    pub fn inactive(mut self) -> Self {
        self.inactive = true;
        self
    }
}

impl Component for ChartLegend {
    fn render(&self) -> Node {
        let fade = if self.inactive { "opacity-50" } else { "" };
        let dot = span().class("inline-block size-2 rounded-full").class(palette::bg_class((&self.color.0, &self.color.1))).class(fade);
        if self.large {
            div()
                .attr("data-kumo-component", "ChartLegend")
                .class("inline-flex min-w-42 flex-col gap-2 py-2")
                .child(div().class("flex items-center gap-2").child(dot).child(span().class("text-xs").class(fade).text(self.name.clone())))
                .child(
                    div()
                        .class("flex items-baseline gap-0.5")
                        .child(span().class("text-lg leading-none font-medium").class(fade).text(self.value.clone().unwrap_or_default()))
                        .child_opt(self.unit.as_ref().map(|u| span().class("text-xs leading-none text-kumo-subtle").class(fade).text(u.clone()))),
                )
                .into()
        } else {
            div()
                .attr("data-kumo-component", "ChartLegend")
                .class("inline-flex h-4 items-center gap-2")
                .child(dot)
                .child(span().class("text-xs").class(fade).text(self.name.clone()))
                .child_opt(self.value.as_ref().map(|v| span().class("text-xs font-medium").class(fade).text(v.clone())))
                .into()
        }
    }
}

// ------------------------------------------------------------------ TimeseriesChart

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SeriesKind {
    #[default]
    Line,
    Bar,
}

#[derive(Clone, Debug)]
pub struct Series {
    pub name: String,
    /// Mode pair; defaults to the categorical palette.
    pub color: Option<(String, String)>,
    /// (x, y) where x is a Unix time in ms (or any increasing number).
    pub points: Vec<(f64, f64)>,
}

impl Series {
    pub fn new(name: &str, points: Vec<(f64, f64)>) -> Self {
        Series { name: name.into(), color: None, points }
    }
}

/// Kumo `TimeseriesChart`: dashed value grid, 5 time ticks, line or bar
/// series, optional gradient area, legend.
#[derive(Clone, Debug)]
pub struct TimeseriesChart {
    pub series: Vec<Series>,
    pub kind: SeriesKind,
    pub gradient: bool,
    pub stacked: bool,
    pub width: f64,
    pub height: f64,
    pub legend: bool,
    pub y_ticks: usize,
    pub x_ticks: usize,
    pub x_format: fn(f64) -> String,
    pub y_format: fn(f64) -> String,
    pub thresholds: Vec<(f64, String)>,
    pub aria_label: String,
}

impl TimeseriesChart {
    pub fn new(series: Vec<Series>) -> Self {
        TimeseriesChart {
            series,
            kind: SeriesKind::Line,
            gradient: false,
            stacked: false,
            width: 640.0,
            height: 260.0,
            legend: true,
            y_ticks: 4,
            x_ticks: 5,
            x_format: fmt_time,
            y_format: fmt_value,
            thresholds: vec![],
            aria_label: "Timeseries chart".into(),
        }
    }
    pub fn bars(mut self) -> Self {
        self.kind = SeriesKind::Bar;
        self
    }
    pub fn gradient(mut self) -> Self {
        self.gradient = true;
        self
    }
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }
    pub fn size(mut self, w: f64, h: f64) -> Self {
        self.width = w;
        self.height = h;
        self
    }
    pub fn threshold(mut self, v: f64, label: &str) -> Self {
        self.thresholds.push((v, label.into()));
        self
    }
    pub fn no_legend(mut self) -> Self {
        self.legend = false;
        self
    }
    fn color(&self, i: usize) -> (String, String) {
        self.series[i].color.clone().unwrap_or_else(|| {
            let (a, b) = palette::categorical_pair(i);
            (a.into(), b.into())
        })
    }
}

impl Component for TimeseriesChart {
    fn render(&self) -> Node {
        let (w, h) = (self.width, self.height);
        let (left, right, top, bottom) = (52.0, 12.0, 10.0, 26.0);
        let (pw, ph) = (w - left - right, h - top - bottom);
        let xs: Vec<f64> = self.series.iter().flat_map(|s| s.points.iter().map(|p| p.0)).collect();
        let (x0, x1) = xs.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        let x1 = if x1 > x0 { x1 } else { x0 + 1.0 };
        let n = self.series.first().map(|s| s.points.len()).unwrap_or(0);
        let mut ymax = 0f64;
        if self.stacked {
            for k in 0..n {
                ymax = ymax.max(self.series.iter().map(|s| s.points.get(k).map(|p| p.1).unwrap_or(0.0)).sum());
            }
        } else {
            ymax = self.series.iter().flat_map(|s| s.points.iter().map(|p| p.1)).fold(0.0, f64::max);
        }
        for (t, _) in &self.thresholds {
            ymax = ymax.max(*t);
        }
        let (step, ytop) = nice_ticks(ymax, self.y_ticks);
        // Bars are centered on their x, so the band is inset by half a slot.
        let slot = if self.kind == SeriesKind::Bar && n > 0 { pw / n as f64 } else { 0.0 };
        let sx = |x: f64| left + slot / 2.0 + (x - x0) / (x1 - x0) * (pw - slot);
        let sy = |y: f64| top + ph - y / ytop * ph;
        let grid = ld(palette::TEXT_PRIMARY);
        let mut body = String::new();
        let mut boxed = chart_box(w, h + if self.legend { 28.0 } else { 0.0 }, "TimeseriesChart", &self.aria_label);
        let tc = text_class(palette::TEXT_PRIMARY);
        // Value grid: dashed, axis text color at 20%.
        let mut v = 0.0;
        while v <= ytop + step * 0.01 {
            let y = sy(v);
            let _ = write!(body, r#"<path d="M{} {}H{}" style="stroke:{grid}" stroke-opacity="0.2" stroke-dasharray="4 4" fill="none"/>"#, f(left), f(y), f(left + pw));
            let _ = write!(body, r#"<path d="M{} {}h-5" style="stroke:{grid}" stroke-opacity="0.6" fill="none"/>"#, f(left), f(y));
            boxed = boxed.child(label(&(self.y_format)(v), 0.0, y - 8.0, left - 15.0, "text-right", &tc));
            v += step;
        }
        for i in 0..self.x_ticks {
            let t = x0 + (x1 - x0) * i as f64 / (self.x_ticks - 1).max(1) as f64;
            let x = sx(t);
            boxed = boxed.child(label(&(self.x_format)(t), x - 40.0, top + ph + 8.0, 80.0, "text-center", &tc));
        }
        let id = hash_id("kumo-ts-", &[&self.aria_label, &format!("{}{}{}", self.series.len(), n, ymax)]);
        let mut base = vec![0.0; n];
        for (si, s) in self.series.iter().enumerate() {
            let c = self.color(si);
            let col = ld((&c.0, &c.1));
            match self.kind {
                SeriesKind::Line => {
                    let pts: Vec<(f64, f64)> = s
                        .points
                        .iter()
                        .enumerate()
                        .map(|(k, p)| {
                            let y = if self.stacked { base.get(k).copied().unwrap_or(0.0) + p.1 } else { p.1 };
                            (sx(p.0), sy(y))
                        })
                        .collect();
                    if pts.is_empty() {
                        continue;
                    }
                    let mut d = String::new();
                    for (k, (x, y)) in pts.iter().enumerate() {
                        let _ = write!(d, "{}{} {}", if k == 0 { "M" } else { "L" }, f(*x), f(*y));
                    }
                    if self.gradient {
                        let gid = format!("{id}-{si}");
                        let _ = write!(
                            body,
                            r#"<defs><linearGradient id="{gid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" style="stop-color:{col}" stop-opacity="0.4"/><stop offset="1" style="stop-color:{col}" stop-opacity="0"/></linearGradient></defs><path d="{d}L{} {}L{} {}Z" fill="url(#{gid})"/>"#,
                            f(pts.last().unwrap().0),
                            f(top + ph),
                            f(pts[0].0),
                            f(top + ph)
                        );
                    }
                    let _ = write!(body, r#"<path d="{d}" fill="none" style="stroke:{col}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>"#);
                }
                SeriesKind::Bar => {
                    let groups = if self.stacked { 1 } else { self.series.len() };
                    let bw = (slot * 0.6 / groups as f64).max(1.0);
                    for (k, p) in s.points.iter().enumerate() {
                        let b0 = if self.stacked { base[k] } else { 0.0 };
                        let gx = sx(p.0) - slot * 0.3 + if self.stacked { 0.0 } else { si as f64 * bw };
                        let (ya, yb) = (sy(b0 + p.1), sy(b0));
                        let _ = write!(body, r#"<rect x="{}" y="{}" width="{}" height="{}" style="fill:{col}"/>"#, f(gx), f(ya), f(bw), f((yb - ya).max(0.0)));
                    }
                }
            }
            if self.stacked {
                for (k, p) in s.points.iter().enumerate() {
                    if k < base.len() {
                        base[k] += p.1;
                    }
                }
            }
        }
        for (t, l) in &self.thresholds {
            let y = sy(*t);
            let (a, b) = palette::semantic("Attention");
            let _ = write!(body, r#"<path d="M{} {}H{}" style="stroke:{}" stroke-dasharray="6 4" stroke-width="1.5" fill="none"/>"#, f(left), f(y), f(left + pw), ld((a, b)));
            boxed = boxed.child(label(l, left + pw - 160.0, y - 18.0, 160.0, "text-right", "text-[#FC574A]"));
        }
        boxed = boxed.child(plot(w, h, body));
        if self.legend {
            let mut leg = div().class("absolute flex gap-4").style("left", format!("{}px", f(left))).style("top", format!("{}px", f(h + 6.0)));
            for (i, s) in self.series.iter().enumerate() {
                let c = self.color(i);
                leg = leg.child(ChartLegend::small(&s.name, (&c.0, &c.1), None).render());
            }
            boxed = boxed.child(leg);
        }
        boxed.into()
    }
}

// ------------------------------------------------------------------ Chart (categorical)

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartKind {
    #[default]
    Bar,
    HorizontalBar,
    Donut,
}

/// Kumo `Chart` takes an arbitrary ECharts option; this covers the
/// categorical forms Kumo documents: vertical bars, horizontal bars and donut.
#[derive(Clone, Debug)]
pub struct Chart {
    pub kind: ChartKind,
    pub data: Vec<(String, f64)>,
    pub width: f64,
    pub height: f64,
    pub aria_label: String,
    pub center_label: Option<(String, String)>,
}

impl Chart {
    pub fn new(kind: ChartKind, data: &[(&str, f64)]) -> Self {
        Chart { kind, data: data.iter().map(|(a, b)| (a.to_string(), *b)).collect(), width: 480.0, height: 240.0, aria_label: "Chart".into(), center_label: None }
    }
    pub fn size(mut self, w: f64, h: f64) -> Self {
        self.width = w;
        self.height = h;
        self
    }
    pub fn center_label(mut self, value: &str, caption: &str) -> Self {
        self.center_label = Some((value.into(), caption.into()));
        self
    }
}

impl Component for Chart {
    fn render(&self) -> Node {
        let (w, h) = (self.width, self.height);
        let tc = text_class(palette::TEXT_PRIMARY);
        let grid = ld(palette::TEXT_PRIMARY);
        let mut body = String::new();
        let mut boxed = chart_box(w, h, "Chart", &self.aria_label);
        let max = self.data.iter().map(|d| d.1).fold(0.0, f64::max);
        match self.kind {
            ChartKind::Bar => {
                let (left, top, bottom) = (44.0, 10.0, 26.0);
                let (pw, ph) = (w - left - 8.0, h - top - bottom);
                let (step, ytop) = nice_ticks(max, 4);
                let mut v = 0.0;
                while v <= ytop + step * 0.01 {
                    let y = top + ph - v / ytop * ph;
                    let _ = write!(body, r#"<path d="M{} {}H{}" style="stroke:{grid}" stroke-opacity="0.2" stroke-dasharray="4 4" fill="none"/>"#, f(left), f(y), f(left + pw));
                    boxed = boxed.child(label(&fmt_value(v), 0.0, y - 8.0, left - 10.0, "text-right", &tc));
                    v += step;
                }
                let slot = pw / self.data.len().max(1) as f64;
                for (i, (name, val)) in self.data.iter().enumerate() {
                    let bh = val / ytop * ph;
                    let x = left + i as f64 * slot + slot * 0.2;
                    let _ = write!(body, r#"<path d="{}" style="fill:{}"/>"#, top_rounded(x, top + ph - bh, slot * 0.6, bh, 4.0), palette::categorical(0));
                    boxed = boxed.child(label(name, left + i as f64 * slot, top + ph + 8.0, slot, "text-center", &tc));
                }
            }
            ChartKind::HorizontalBar => {
                let left = 96.0;
                let row = (h / self.data.len().max(1) as f64).min(32.0);
                let pw = w - left - 48.0;
                for (i, (name, val)) in self.data.iter().enumerate() {
                    let y = i as f64 * row;
                    let bw = val / max.max(1e-9) * pw;
                    let _ = write!(body, r#"<rect x="{}" y="{}" width="{}" height="{}" rx="3" style="fill:{}"/>"#, f(left), f(y + row * 0.2), f(bw), f(row * 0.6), palette::categorical(i));
                    boxed = boxed.child(label(name, 0.0, y + row / 2.0 - 8.0, left - 10.0, "text-right truncate", "text-kumo-default"));
                    boxed = boxed.child(label(&fmt_value(*val), left + bw + 6.0, y + row / 2.0 - 8.0, 48.0, "text-left tabular-nums", &tc));
                }
            }
            ChartKind::Donut => {
                let r = (h / 2.0 - 4.0).min(w / 2.0);
                let (cx, cy) = (r + 4.0, h / 2.0);
                let total: f64 = self.data.iter().map(|d| d.1).sum::<f64>().max(1e-9);
                let mut a0 = -std::f64::consts::FRAC_PI_2;
                let inner = r * 0.62;
                for (i, (_, val)) in self.data.iter().enumerate() {
                    let a1 = a0 + val / total * std::f64::consts::TAU;
                    let large = if a1 - a0 > std::f64::consts::PI { 1 } else { 0 };
                    let p = |rad: f64, a: f64| (cx + rad * a.cos(), cy + rad * a.sin());
                    let (o0, o1, i1, i0) = (p(r, a0), p(r, a1), p(inner, a1), p(inner, a0));
                    let _ = write!(
                        body,
                        r#"<path d="M{} {}A{r} {r} 0 {large} 1 {} {}L{} {}A{inner} {inner} 0 {large} 0 {} {}Z" style="fill:{};stroke:var(--color-kumo-base)" stroke-width="2"/>"#,
                        f(o0.0), f(o0.1), f(o1.0), f(o1.1), f(i1.0), f(i1.1), f(i0.0), f(i0.1), palette::categorical(i)
                    );
                    a0 = a1;
                }
                if let Some((v, c)) = &self.center_label {
                    boxed = boxed.child(div().class("absolute text-center text-lg font-medium text-kumo-default").style("left", format!("{}px", f(cx - r))).style("top", format!("{}px", f(cy - 20.0))).style("width", format!("{}px", f(2.0 * r))).text(v.clone()));
                    boxed = boxed.child(label(c, cx - r, cy + 4.0, 2.0 * r, "text-center", "text-kumo-subtle"));
                }
                let mut leg = div().class("absolute flex flex-col gap-2").style("left", format!("{}px", f(cx + r + 24.0))).style("top", format!("{}px", f(cy - self.data.len() as f64 * 12.0)));
                for (i, (name, val)) in self.data.iter().enumerate() {
                    leg = leg.child(ChartLegend::small(name, palette::categorical_pair(i), Some(&fmt_value(*val))).render());
                }
                boxed = boxed.child(leg);
            }
        }
        boxed.child(plot(w, h, body)).into()
    }
}

fn top_rounded(x: f64, y: f64, w: f64, h: f64, r: f64) -> String {
    let r = r.min(w / 2.0).min(h);
    format!("M{} {}V{}Q{} {} {} {}H{}Q{} {} {} {}V{}Z", f(x), f(y + h), f(y + r), f(x), f(y), f(x + r), f(y), f(x + w - r), f(x + w), f(y), f(x + w), f(y + r), f(y + h))
}

// ------------------------------------------------------------------ SankeyChart

#[derive(Clone, Debug)]
pub struct SankeyChart {
    pub nodes: Vec<String>,
    pub links: Vec<(usize, usize, f64)>,
    pub width: f64,
    pub height: f64,
    pub node_width: f64,
    pub node_padding: f64,
    /// Color links by their source node (Kumo's default) instead of gray.
    pub gradient_links: bool,
    pub show_values: bool,
}

impl SankeyChart {
    pub fn new(nodes: &[&str], links: &[(usize, usize, f64)]) -> Self {
        SankeyChart { nodes: nodes.iter().map(|s| s.to_string()).collect(), links: links.to_vec(), width: 640.0, height: 320.0, node_width: 8.0, node_padding: 10.0, gradient_links: true, show_values: false }
    }
    pub fn size(mut self, w: f64, h: f64) -> Self {
        self.width = w;
        self.height = h;
        self
    }
    pub fn gray_links(mut self) -> Self {
        self.gradient_links = false;
        self
    }
    pub fn show_values(mut self) -> Self {
        self.show_values = true;
        self
    }
}

impl Component for SankeyChart {
    fn render(&self) -> Node {
        let n = self.nodes.len();
        let (w, h) = (self.width, self.height);
        // Columns: longest path from a source.
        let mut col = vec![0usize; n];
        for _ in 0..n {
            for &(s, t, _) in &self.links {
                if col[t] < col[s] + 1 {
                    col[t] = col[s] + 1;
                }
            }
        }
        // Sinks go to the last column, as ECharts' justify alignment does.
        let cols = col.iter().copied().max().unwrap_or(0) + 1;
        for i in 0..n {
            if !self.links.iter().any(|l| l.0 == i) {
                col[i] = cols - 1;
            }
        }
        let inflow = |i: usize| self.links.iter().filter(|l| l.1 == i).map(|l| l.2).sum::<f64>();
        let outflow = |i: usize| self.links.iter().filter(|l| l.0 == i).map(|l| l.2).sum::<f64>();
        let val: Vec<f64> = (0..n).map(|i| inflow(i).max(outflow(i))).collect();
        let (lpad, rpad) = (4.0, 96.0);
        let mut ky = f64::MAX;
        for c in 0..cols {
            let members: Vec<usize> = (0..n).filter(|&i| col[i] == c).collect();
            let total: f64 = members.iter().map(|&i| val[i]).sum();
            if total > 0.0 {
                ky = ky.min((h - (members.len() as f64 - 1.0) * self.node_padding) / total);
            }
        }
        let mut y = vec![0.0; n];
        let mut x = vec![0.0; n];
        for c in 0..cols {
            let members: Vec<usize> = (0..n).filter(|&i| col[i] == c).collect();
            let used: f64 = members.iter().map(|&i| val[i] * ky).sum::<f64>() + (members.len() as f64 - 1.0) * self.node_padding;
            let mut yy = (h - used) / 2.0;
            for &i in &members {
                y[i] = yy;
                x[i] = lpad + c as f64 * (w - lpad - rpad - self.node_width) / (cols - 1).max(1) as f64;
                yy += val[i] * ky + self.node_padding;
            }
        }
        let mut out_off = vec![0.0; n];
        let mut in_off = vec![0.0; n];
        let mut body = String::new();
        let mut boxed = chart_box(w, h, "SankeyChart", "Sankey chart");
        let mut links = self.links.clone();
        links.sort_by(|a, b| y[a.1].partial_cmp(&y[b.1]).unwrap());
        for &(s, t, v) in &links {
            let th = v * ky;
            // A filled ribbon between two cubic curves, as ECharts draws it.
            let (sx, s0) = (x[s] + self.node_width, y[s] + out_off[s]);
            let (tx, t0) = (x[t], y[t] + in_off[t]);
            out_off[s] += th;
            in_off[t] += th;
            let mx = (sx + tx) / 2.0;
            let (color, op) = if self.gradient_links { (palette::categorical(s), 0.5) } else { ("#d1d5db".to_string(), 0.4) };
            let _ = write!(
                body,
                r#"<path d="M{} {}C{} {} {} {} {} {}L{} {}C{} {} {} {} {} {}Z" style="fill:{color}" fill-opacity="{op}"/>"#,
                f(sx), f(s0), f(mx), f(s0), f(mx), f(t0), f(tx), f(t0),
                f(tx), f(t0 + th), f(mx), f(t0 + th), f(mx), f(s0 + th), f(sx), f(s0 + th)
            );
        }
        let tc = text_class(palette::TEXT_PRIMARY);
        for i in 0..n {
            let nh = (val[i] * ky).max(1.0);
            let _ = write!(body, r#"<rect x="{}" y="{}" width="{}" height="{}" style="fill:{}"/>"#, f(x[i]), f(y[i]), f(self.node_width), f(nh), palette::categorical(i));
            let last = col[i] == cols - 1;
            let lx = if last { x[i] + self.node_width + 6.0 } else { x[i] + self.node_width + 6.0 };
            let text = if self.show_values { format!("{} {}", self.nodes[i], fmt_value(val[i])) } else { self.nodes[i].clone() };
            boxed = boxed.child(label(&text, lx, y[i] + nh / 2.0 - 8.0, 120.0, "text-left font-bold", &tc));
        }
        boxed.child(plot(w, h, body)).into()
    }
}

// ------------------------------------------------------------------ geography

/// A named geographic region: polygons of (longitude, latitude) rings.
#[derive(Clone, Debug, Default)]
pub struct Region {
    pub name: String,
    pub rings: Vec<Vec<(f64, f64)>>,
}

/// Parse a GeoJSON `FeatureCollection` (Polygon / MultiPolygon features).
/// `name_property` selects the property used as the region name.
pub fn regions_from_geojson(json: &str, name_property: &str) -> Result<Vec<Region>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let feats = v.get("features").and_then(|f| f.as_array()).ok_or("not a FeatureCollection")?;
    let ring = |r: &serde_json::Value| -> Vec<(f64, f64)> { r.as_array().map(|pts| pts.iter().filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect()).unwrap_or_default() };
    let mut out = vec![];
    for ft in feats {
        let name = ft.pointer(&format!("/properties/{name_property}")).and_then(|n| n.as_str()).unwrap_or("").to_string();
        let g = &ft["geometry"];
        let mut rings = vec![];
        match g["type"].as_str() {
            Some("Polygon") => g["coordinates"].as_array().into_iter().flatten().for_each(|r| rings.push(ring(r))),
            Some("MultiPolygon") => g["coordinates"].as_array().into_iter().flatten().flat_map(|p| p.as_array().into_iter().flatten()).for_each(|r| rings.push(ring(r))),
            _ => {}
        }
        out.push(Region { name, rings });
    }
    Ok(out)
}

static LAND_MASK: &[u8] = include_bytes!("../../assets/land-mask.bin");

/// Natural Earth 1:110m land at one-degree resolution (public domain), the
/// mask Kumo's GlobeMap ships with.
pub fn is_land(lon: f64, lat: f64) -> bool {
    let c = ((lon + 180.0).floor() as i64).clamp(0, 359) as usize;
    let r = ((lat + 90.0).floor() as i64).clamp(0, 179) as usize;
    let i = r * 360 + c;
    LAND_MASK[i >> 3] & (1 << (i & 7)) != 0
}

/// World land as one region built from the mask (cells merged per row).
/// Use it as a base layer when no GeoJSON is supplied.
pub fn land_region() -> Region {
    let mut rings = vec![];
    for r in 0..180 {
        let lat = r as f64 - 90.0;
        let mut c = 0;
        while c < 360 {
            if is_land(c as f64 - 180.0 + 0.5, lat + 0.5) {
                let s = c;
                while c < 360 && is_land(c as f64 - 180.0 + 0.5, lat + 0.5) {
                    c += 1;
                }
                let (l0, l1) = (s as f64 - 180.0, c as f64 - 180.0);
                rings.push(vec![(l0, lat), (l1, lat), (l1, lat + 1.0), (l0, lat + 1.0)]);
            } else {
                c += 1;
            }
        }
    }
    Region { name: "Land".into(), rings }
}

/// Map projections.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Projection {
    #[default]
    Equirectangular,
    NaturalEarth,
}

impl Projection {
    /// Unit coordinates: x in [-1, 1] across the world, y down.
    fn raw(self, lon: f64, lat: f64) -> (f64, f64) {
        let (l, p) = (lon.to_radians(), lat.to_radians());
        match self {
            Projection::Equirectangular => (l / std::f64::consts::PI, -p / std::f64::consts::PI),
            Projection::NaturalEarth => {
                // d3.geoNaturalEarth1 raw.
                let p2 = p * p;
                let p4 = p2 * p2;
                let x = l * (0.8707 - 0.131979 * p2 + p4 * (-0.013791 + p4 * (0.003971 * p2 - 0.001529 * p4)));
                let y = p * (1.007226 + p2 * (0.015085 + p4 * (-0.044475 + 0.028874 * p2 - 0.005916 * p4)));
                (x / (0.8707 * std::f64::consts::PI), -y / (0.8707 * std::f64::consts::PI))
            }
        }
    }
}

/// Project lon/lat into a w×h box (latitudes -60..85 fill the height, as the
/// usual world-map framing drops Antarctica).
fn project(p: Projection, w: f64, h: f64, lon: f64, lat: f64) -> (f64, f64) {
    let (x, y) = p.raw(lon, lat);
    let (_, ytop) = p.raw(0.0, 85.0);
    let (_, ybot) = p.raw(0.0, -60.0);
    let sx = w / 2.0;
    let sy = h / (ybot - ytop);
    let s = sx.min(sy);
    (w / 2.0 + x * s, (y - ytop) * s + (h - (ybot - ytop) * s) / 2.0)
}

fn region_path(r: &Region, p: Projection, w: f64, h: f64) -> String {
    let mut d = String::new();
    for ring in &r.rings {
        // The framing drops Antarctica; skip rings with nothing left.
        let pts: Vec<(f64, f64)> = ring.iter().filter(|&&(_, lat)| lat >= -60.0).map(|&(lon, lat)| project(p, w, h, lon, lat)).collect();
        if pts.len() < 3 {
            continue;
        }
        for (k, (x, y)) in pts.iter().enumerate() {
            let _ = write!(d, "{}{} {}", if k == 0 { "M" } else { "L" }, f(*x), f(*y));
        }
        d.push('Z');
    }
    d
}

// ------------------------------------------------------------------ BubbleMap

#[derive(Clone, Debug)]
pub struct Bubble {
    pub name: String,
    pub lon: f64,
    pub lat: f64,
    pub value: f64,
}

/// Kumo `BubbleMap`: neutral land, bubbles sized by sqrt(value).
#[derive(Clone, Debug)]
pub struct BubbleMap {
    pub base: Vec<Region>,
    pub bubbles: Vec<Bubble>,
    pub projection: Projection,
    pub width: f64,
    pub height: f64,
    pub min_radius: f64,
    pub max_radius: f64,
}

impl BubbleMap {
    pub fn new(bubbles: &[(&str, f64, f64, f64)]) -> Self {
        BubbleMap {
            base: vec![land_region()],
            bubbles: bubbles.iter().map(|&(n, lon, lat, v)| Bubble { name: n.into(), lon, lat, value: v }).collect(),
            projection: Projection::Equirectangular,
            width: 640.0,
            height: 320.0,
            min_radius: 6.0,
            max_radius: 26.0,
        }
    }
    pub fn base(mut self, regions: Vec<Region>) -> Self {
        self.base = regions;
        self
    }
    pub fn projection(mut self, p: Projection) -> Self {
        self.projection = p;
        self
    }
    pub fn size(mut self, w: f64, h: f64) -> Self {
        self.width = w;
        self.height = h;
        self
    }
}

impl Component for BubbleMap {
    fn render(&self) -> Node {
        let (w, h) = (self.width, self.height);
        let area = ld(palette::MAP_AREA);
        let mut body = String::new();
        for r in &self.base {
            let _ = write!(body, r#"<path d="{}" style="fill:{area}" fill-rule="nonzero"/>"#, region_path(r, self.projection, w, h));
        }
        let vmax = self.bubbles.iter().map(|b| b.value).fold(0.0, f64::max);
        let mut sorted = self.bubbles.clone();
        sorted.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap());
        let mut list = el("ul").class("sr-only");
        for b in &sorted {
            let r = if vmax <= 0.0 { self.min_radius } else { self.min_radius + (b.value.max(0.0) / vmax).sqrt() * (self.max_radius - self.min_radius) };
            let (x, y) = project(self.projection, w, h, b.lon, b.lat);
            let _ = write!(body, r#"<circle cx="{}" cy="{}" r="{}" style="fill:{}" fill-opacity="0.85"/>"#, f(x), f(y), f(r), palette::categorical(0));
            list = list.child(el("li").text(format!("{}: {}", b.name, fmt_value(b.value))));
        }
        chart_box(w, h, "BubbleMap", "Bubble map").child(plot(w, h, body)).child(list).into()
    }
}

// ------------------------------------------------------------------ ChoroplethMap

/// Kumo `ChoroplethMap`: regions shaded on the 5-step map scale; regions with
/// no value use the neutral land fill.
#[derive(Clone, Debug)]
pub struct ChoroplethMap {
    pub regions: Vec<Region>,
    pub values: Vec<(String, f64)>,
    pub projection: Projection,
    pub width: f64,
    pub height: f64,
    pub legend: bool,
}

impl ChoroplethMap {
    pub fn new(regions: Vec<Region>, values: &[(&str, f64)]) -> Self {
        ChoroplethMap { regions, values: values.iter().map(|(a, b)| (a.to_string(), *b)).collect(), projection: Projection::Equirectangular, width: 640.0, height: 320.0, legend: true }
    }
    pub fn projection(mut self, p: Projection) -> Self {
        self.projection = p;
        self
    }
    pub fn size(mut self, w: f64, h: f64) -> Self {
        self.width = w;
        self.height = h;
        self
    }
}

/// Sample regions for demos: land split into 30° tiles named "lon,lat".
pub fn sample_tiles() -> Vec<Region> {
    let land = land_region();
    let mut tiles: Vec<Region> = vec![];
    for ring in land.rings {
        let (lon, lat) = ring[0];
        let name = format!("{},{}", ((lon + 180.0) / 30.0).floor() as i32, ((lat + 90.0) / 30.0).floor() as i32);
        match tiles.iter_mut().find(|t| t.name == name) {
            Some(t) => t.rings.push(ring),
            None => tiles.push(Region { name, rings: vec![ring] }),
        }
    }
    tiles
}

impl Component for ChoroplethMap {
    fn render(&self) -> Node {
        let (w, h) = (self.width, self.height);
        let (lo, hi) = self.values.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v.1), b.max(v.1)));
        let mut body = String::new();
        for r in &self.regions {
            let fill = match self.values.iter().find(|v| v.0 == r.name) {
                Some((_, v)) => {
                    let t = if hi > lo { (v - lo) / (hi - lo) } else { 1.0 };
                    let k = ((t * 5.0).floor() as usize).min(4);
                    ld((palette::MAP_SCALE_LIGHT[k], palette::MAP_SCALE_DARK[k]))
                }
                None => ld(palette::MAP_AREA),
            };
            let _ = write!(body, r#"<path d="{}" style="fill:{fill}"><title>{}</title></path>"#, region_path(r, self.projection, w, h), crate::render::svg::esc(&r.name));
        }
        let mut b = chart_box(w, h + if self.legend { 28.0 } else { 0.0 }, "ChoroplethMap", "Choropleth map").child(plot(w, h, body));
        if self.legend && hi >= lo {
            let mut ramp = div().class("flex h-2 w-40 overflow-hidden rounded-full");
            for k in 0..5 {
                ramp = ramp.child(div().class("h-2 flex-1").class(palette::bg_class((palette::MAP_SCALE_LIGHT[k], palette::MAP_SCALE_DARK[k]))));
            }
            b = b.child(
                div()
                    .class("absolute flex items-center gap-2 text-xs")
                    .class(text_class(palette::TEXT_PRIMARY))
                    .style("left", "0px")
                    .style("top", format!("{}px", f(h + 10.0)))
                    .child(span().text(fmt_value(lo)))
                    .child(ramp)
                    .child(span().text(fmt_value(hi))),
            );
        }
        b.into()
    }
}

// ------------------------------------------------------------------ GlobeMap

#[derive(Clone, Debug)]
pub struct GlobeMarker {
    pub name: String,
    pub lon: f64,
    pub lat: f64,
}

/// Kumo `GlobeMap`: orthographic globe, hatched land from the Natural Earth
/// mask, markers fading at the limb. Same 640 viewBox and radius as Kumo.
#[derive(Clone, Debug)]
pub struct GlobeMap {
    pub markers: Vec<GlobeMarker>,
    /// d3 rotation [λ, φ, γ] in degrees. Kumo's default is [-10, -20, 0].
    pub rotation: (f64, f64, f64),
    pub size: f64,
    pub hatch_spacing: f64,
    pub graticule: bool,
    pub marker_radius: f64,
}

const GLOBE_VB: f64 = 640.0;
const GLOBE_R: f64 = GLOBE_VB / 2.0 - 18.0;

impl GlobeMap {
    pub fn new(markers: &[(&str, f64, f64)]) -> Self {
        GlobeMap { markers: markers.iter().map(|&(n, lon, lat)| GlobeMarker { name: n.into(), lon, lat }).collect(), rotation: (-10.0, -20.0, 0.0), size: 320.0, hatch_spacing: 10.0, graticule: false, marker_radius: 7.0 }
    }
    pub fn rotation(mut self, l: f64, p: f64, g: f64) -> Self {
        self.rotation = (l, p, g);
        self
    }
    pub fn size(mut self, s: f64) -> Self {
        self.size = s;
        self
    }
    pub fn graticule(mut self) -> Self {
        self.graticule = true;
        self
    }

    /// d3 rotation forward: (lon, lat) in degrees → rotated (λ, φ) radians.
    fn rotate(&self, lon: f64, lat: f64) -> (f64, f64) {
        let (dl, dp, dg) = (self.rotation.0.to_radians(), self.rotation.1.to_radians(), self.rotation.2.to_radians());
        let l = lon.to_radians() + dl;
        let p = lat.to_radians();
        let (cdp, sdp, cdg, sdg) = (dp.cos(), dp.sin(), dg.cos(), dg.sin());
        let cp = p.cos();
        let (x, y, z) = (l.cos() * cp, l.sin() * cp, p.sin());
        let k = z * cdp + x * sdp;
        ((y * cdg - k * sdg).atan2(x * cdp - z * sdp), (k * cdg + y * sdg).clamp(-1.0, 1.0).asin())
    }

    /// Inverse of [`rotate`]: rotated radians → (lon, lat) degrees.
    fn unrotate(&self, l: f64, p: f64) -> (f64, f64) {
        let (dl, dp, dg) = (self.rotation.0.to_radians(), self.rotation.1.to_radians(), self.rotation.2.to_radians());
        let (cdp, sdp, cdg, sdg) = (dp.cos(), dp.sin(), dg.cos(), dg.sin());
        let cp = p.cos();
        let (x, y, z) = (l.cos() * cp, l.sin() * cp, p.sin());
        let k = z * cdg - y * sdg;
        let lam = (y * cdg + z * sdg).atan2(x * cdp + k * sdp) - dl;
        let phi = (k * cdp - x * sdp).clamp(-1.0, 1.0).asin();
        let mut lon = lam.to_degrees();
        while lon < -180.0 {
            lon += 360.0;
        }
        while lon >= 180.0 {
            lon -= 360.0;
        }
        (lon, phi.to_degrees())
    }

    /// Screen position and visibility (front hemisphere) of a lon/lat point.
    fn project(&self, lon: f64, lat: f64) -> Option<(f64, f64)> {
        let (l, p) = self.rotate(lon, lat);
        if p.cos() * l.cos() < 0.0 {
            return None;
        }
        Some((GLOBE_VB / 2.0 + GLOBE_R * p.cos() * l.sin(), GLOBE_VB / 2.0 - GLOBE_R * p.sin()))
    }

    fn invert(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let (u, v) = ((x - GLOBE_VB / 2.0) / GLOBE_R, -(y - GLOBE_VB / 2.0) / GLOBE_R);
        let rr = u * u + v * v;
        if rr > 1.0 {
            return None;
        }
        let z = (1.0 - rr).sqrt();
        Some(self.unrotate(u.atan2(z), v.clamp(-1.0, 1.0).asin()))
    }

    fn hatch_path(&self) -> String {
        let mut d = String::new();
        let spacing = self.hatch_spacing.max(3.0);
        let mut offset = -GLOBE_VB;
        while offset < GLOBE_VB * 2.0 {
            let mut drawing = false;
            let mut y = 0.0;
            while y <= GLOBE_VB {
                let x = y + offset;
                let on = (0.0..=GLOBE_VB).contains(&x) && self.invert(x, y).is_some_and(|(lon, lat)| is_land(lon, lat));
                if on {
                    let _ = write!(d, "{}{},{}", if drawing { "L" } else { "M" }, f(x), f(y));
                    drawing = true;
                } else {
                    drawing = false;
                }
                y += 3.0;
            }
            offset += spacing;
        }
        d
    }

    fn graticule_path(&self) -> String {
        let mut d = String::new();
        let mut line = |pts: Vec<(f64, f64)>| {
            let mut pen = false;
            for (lon, lat) in pts {
                match self.project(lon, lat) {
                    Some((x, y)) => {
                        let _ = write!(d, "{}{} {}", if pen { "L" } else { "M" }, f(x), f(y));
                        pen = true;
                    }
                    None => pen = false,
                }
            }
        };
        for lon in (-180..180).step_by(10) {
            line((-80..=80).map(|lat| (lon as f64, lat as f64)).collect());
        }
        for lat in (-80..=80).step_by(10) {
            line((-180..=180).map(|lon| (lon as f64, lat as f64)).collect());
        }
        d
    }
}

impl Component for GlobeMap {
    fn render(&self) -> Node {
        let c = GLOBE_VB / 2.0;
        let sphere = format!("M{} {}A{GLOBE_R} {GLOBE_R} 0 1 1 {} {}A{GLOBE_R} {GLOBE_R} 0 1 1 {} {}Z", f(c - GLOBE_R), f(c), f(c + GLOBE_R), f(c), f(c - GLOBE_R), f(c));
        let line = "var(--color-kumo-line)";
        let mut body = format!(r#"<path d="{sphere}" style="fill:var(--color-kumo-base);stroke:{line}" stroke-width="1.5"/>"#);
        if self.graticule {
            let _ = write!(body, r#"<path d="{}" fill="none" style="stroke:{line}" stroke-width="0.75"/>"#, self.graticule_path());
        }
        let _ = write!(body, r#"<path data-land-style="hatched" d="{}" fill="none" style="stroke:{}" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>"#, self.hatch_path(), ld(palette::MAP_AREA));
        let _ = write!(body, r#"<path data-globe-outline="" d="{sphere}" fill="none" style="stroke:{line}" stroke-width="2"/>"#);
        let mut list = el("ul").class("sr-only").attr("aria-label", "Globe map locations");
        for m in &self.markers {
            list = list.child(el("li").text(format!("{}: {:.2}, {:.2}", m.name, m.lat, m.lon)));
            if let Some((x, y)) = self.project(m.lon, m.lat) {
                let dist = ((x - c).powi(2) + (y - c).powi(2)).sqrt();
                let op = ((GLOBE_R - dist) / 24.0).clamp(0.0, 1.0);
                let _ = write!(body, r#"<circle cx="{}" cy="{}" r="{}" style="fill:{};stroke:var(--color-kumo-base)" stroke-width="2" opacity="{}"/>"#, f(x), f(y), f(self.marker_radius), palette::categorical(0), f(op));
            }
        }
        let s = self.size as f32;
        div()
            .attr("data-kumo-component", "GlobeMap")
            .attr("role", "img")
            .attr("aria-label", "Globe map")
            .class("relative overflow-hidden")
            .child(Vector { width: s, height: s, view_box: (0.0, 0.0, GLOBE_VB as f32, GLOBE_VB as f32), body, class: String::new() })
            .child(list)
            .into()
    }
}

/// Convenience: a stacked legend row for any set of series names.
pub fn legend_row(names: &[&str]) -> Node {
    div().class("flex gap-4").children(names.iter().enumerate().map(|(i, n)| ChartLegend::small(n, palette::categorical_pair(i), None).render())).into()
}
