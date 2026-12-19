//! Data, composite-input and layout components. Class strings from
//! `@cloudflare/kumo` 2.22.0.

use super::{input_classes, menu_popup, Button, ButtonShape, ButtonVariant, MenuEntry, Size};
use crate::gen::logo::*;
use crate::node::{div, el, icon, span, Component, El, Node, States, Vector};

// ------------------------------------------------------------------ Table

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Node>>,
    pub selectable: bool,
    pub selected: Vec<usize>,
    pub compact_header: bool,
}

impl Table {
    pub fn new(headers: &[&str]) -> Self {
        Table { headers: headers.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }
    pub fn row(mut self, cells: Vec<Node>) -> Self {
        self.rows.push(cells);
        self
    }
    pub fn text_row(self, cells: &[&str]) -> Self {
        self.row(cells.iter().map(|c| Node::Text(c.to_string())).collect())
    }
    pub fn selectable(mut self) -> Self {
        self.selectable = true;
        self
    }
    pub fn selected(mut self, i: usize) -> Self {
        self.selected.push(i);
        self
    }
    pub fn compact_header(mut self) -> Self {
        self.compact_header = true;
        self
    }
}

impl Component for Table {
    fn render(&self) -> Node {
        let check = |on: bool| super::Checkbox::bare().checked(on).render();
        let mut head = el("tr");
        if self.selectable {
            head = head.child(el("th").class("w-10 leading-none").child(check(false)));
        }
        for h in &self.headers {
            head = head.child(el("th").class("group relative").text(h.clone()));
        }
        let mut body = el("tbody");
        for (i, r) in self.rows.iter().enumerate() {
            let sel = self.selected.contains(&i);
            // Kumo colors the row; the vector renderer paints it on the cells.
            let row_bg = if sel { "bg-kumo-tint" } else if i % 2 == 1 { "bg-kumo-elevated" } else { "bg-kumo-base" };
            let mut tr = el("tr")
                .class(if sel { "bg-kumo-tint [--kumo-table-row-bg:var(--color-kumo-tint)]" } else { "even:bg-kumo-elevated [--kumo-table-row-bg:var(--color-kumo-base)] even:[--kumo-table-row-bg:var(--color-kumo-elevated)]" })
                .state_if(sel, States::SELECTED);
            if self.selectable {
                tr = tr.child(el("td").class("w-10 leading-none").class(row_bg).child(check(sel)));
            }
            for c in r {
                tr = tr.child(el("td").class(row_bg).child(c.clone()));
            }
            body = body.child(tr);
        }
        el("table")
            .attr("data-kumo-component", "Table")
            .class("isolate w-full [&_td]:p-3 [&_th]:border-b [&_th]:border-kumo-fill [&_th]:p-3 [&_th]:text-base [&_th]:font-semibold [&_th]:bg-kumo-base text-left text-base text-kumo-default")
            .child(el("thead").class("group/header").class_if(self.compact_header, "text-xs text-kumo-strong [&_th]:bg-kumo-elevated [&_th]:py-2").child(head))
            .child(body)
            .into()
    }
}

// ------------------------------------------------------------------ Grid

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GridVariant {
    TwoUp,
    SideBySide,
    TwoOne,
    OneTwo,
    OneThreeUp,
    #[default]
    ThreeUp,
    FourUp,
    SixUp,
    OneTwoFourUp,
}

#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub variant: GridVariant,
    pub gap: Size,
    pub children: Vec<Node>,
}

impl Grid {
    pub fn new(variant: GridVariant) -> Self {
        Grid { variant, ..Default::default() }
    }
    pub fn child(mut self, n: impl Into<Node>) -> Self {
        self.children.push(n.into());
        self
    }
    pub fn gap(mut self, g: Size) -> Self {
        self.gap = g;
        self
    }
}

impl Component for Grid {
    fn render(&self) -> Node {
        use GridVariant::*;
        let v = match self.variant {
            TwoUp => "grid-cols-1 md:grid-cols-2",
            SideBySide => "grid-cols-2",
            TwoOne => "grid-cols-1 md:grid-cols-[2fr_1fr]",
            OneTwo => "grid-cols-1 md:grid-cols-[1fr_2fr]",
            OneThreeUp => "grid-cols-1 lg:grid-cols-3",
            ThreeUp => "grid-cols-1 md:grid-cols-2 lg:grid-cols-3",
            FourUp => "grid-cols-1 md:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4",
            SixUp => "grid-cols-2 md:grid-cols-3 lg:grid-cols-4 xl:grid-cols-6",
            OneTwoFourUp => "grid-cols-1 md:grid-cols-2 lg:grid-cols-4",
        };
        let gap = match self.gap {
            Size::Xs => "gap-0",
            Size::Sm => "gap-3",
            Size::Base => "gap-2 md:gap-6 lg:gap-8",
            Size::Lg => "gap-8",
        };
        div().attr("data-kumo-component", "Grid").class("grid").class(v).class(gap).children(self.children.clone()).into()
    }
}

// ------------------------------------------------------------------ InputGroup

/// Input with addons (icons, text, buttons) inside one control.
#[derive(Clone, Debug, Default)]
pub struct InputGroup {
    pub start: Option<Node>,
    pub end: Option<Node>,
    pub placeholder: Option<String>,
    pub value: Option<String>,
    pub suffix: Option<String>,
    pub size: Size,
    pub label: Option<String>,
}

impl InputGroup {
    pub fn new() -> Self {
        InputGroup::default()
    }
    pub fn start_icon(mut self, name: &str) -> Self {
        self.start = Some(icon(name).class("size-4").into());
        self
    }
    pub fn start_text(mut self, t: &str) -> Self {
        self.start = Some(span().text(t).into());
        self
    }
    pub fn end(mut self, n: impl Into<Node>) -> Self {
        self.end = Some(n.into());
        self
    }
    pub fn placeholder(mut self, p: &str) -> Self {
        self.placeholder = Some(p.into());
        self
    }
    pub fn value(mut self, v: &str) -> Self {
        self.value = Some(v.into());
        self
    }
    pub fn suffix(mut self, s: &str) -> Self {
        self.suffix = Some(s.into());
        self
    }
    pub fn label(mut self, l: &str) -> Self {
        self.label = Some(l.into());
        self
    }
}

impl Component for InputGroup {
    fn render(&self) -> Node {
        let (h, pad) = match self.size {
            Size::Xs => ("h-6 text-xs", "px-1.5"),
            Size::Sm => ("h-7 text-xs", "px-2"),
            Size::Base => ("h-9 text-base", "px-3"),
            Size::Lg => ("h-11 text-base", "px-4"),
        };
        let mut input = el("input")
            .attr("type", "text")
            .attr("data-slot", "input-group-control")
            .class("flex h-full min-w-0 grow items-center rounded-none border-0 bg-transparent font-sans relative z-1 shadow-none ring-0! outline-none focus:ring-0! focus:outline-none px-0 w-auto flex-1");
        if let Some(p) = &self.placeholder {
            input = input.attr("placeholder", p.clone()).attr("aria-label", p.clone());
        }
        if let Some(v) = &self.value {
            input = input.attr("value", v.clone());
        }
        let mut g = div()
            .attr("data-kumo-component", "InputGroup")
            .attr("role", "group")
            .class(input_classes(self.size, false))
            .class("relative flex items-center gap-1.5 cursor-text focus-within:ring-[1.5px] focus-within:ring-kumo-focus/50 has-focus-visible:outline-hidden w-72")
            .class(h)
            .class(pad);
        if let Some(s) = &self.start {
            g = g.child(span().attr("data-slot", "input-group-addon-start").class("pointer-events-none relative z-[1] flex shrink-0 items-center gap-1.5 text-kumo-subtle").child(s.clone()));
        }
        g = g.child(input);
        if let Some(s) = &self.suffix {
            g = g.child(span().attr("data-slot", "input-group-suffix").class("pointer-events-none flex min-w-0 items-center text-kumo-subtle select-none").text(s.clone()));
        }
        if let Some(e) = &self.end {
            g = g.child(span().attr("data-slot", "input-group-addon-end").class("relative z-[1] flex shrink-0 items-center gap-1.5 -mr-1.5").child(e.clone()));
        }
        match &self.label {
            Some(l) => super::Field { label: Some(l.clone()), control: Some(g.into()), ..Default::default() }.render(),
            None => g.into(),
        }
    }
}

// ------------------------------------------------------------------ SensitiveInput

#[derive(Clone, Debug, Default)]
pub struct SensitiveInput {
    pub label: Option<String>,
    pub value: String,
    pub revealed: bool,
}

impl SensitiveInput {
    pub fn new(value: &str) -> Self {
        SensitiveInput { value: value.into(), ..Default::default() }
    }
    pub fn label(mut self, l: &str) -> Self {
        self.label = Some(l.into());
        self
    }
    pub fn revealed(mut self) -> Self {
        self.revealed = true;
        self
    }
}

impl Component for SensitiveInput {
    fn render(&self) -> Node {
        let input = el("input")
            .attr("type", if self.revealed { "text" } else { "password" })
            .attr("value", self.value.clone())
            .attr("aria-label", self.label.clone().unwrap_or_else(|| "Secret".into()))
            .class("kumo-input-placeholder w-full flex-1 border-0 bg-transparent p-0 text-kumo-default ring-0 outline-none font-mono pr-8");
        let wrap = div()
            .attr("data-kumo-component", "SensitiveInput")
            .class(input_classes(Size::Base, false))
            .class("group/container relative flex w-80 items-center")
            .child(input)
            .child(
                el("button")
                    .attr("type", "button")
                    .attr("data-kumo-reveal", "")
                    .attr("aria-label", if self.revealed { "Hide value" } else { "Show value" })
                    .class("absolute top-1/2 right-3 -translate-y-1/2 cursor-pointer text-kumo-subtle hover:text-kumo-default m-0 inline-flex h-auto min-h-0 items-center justify-center border-none bg-transparent p-0 shadow-none")
                    .child(icon(if self.revealed { "eye-slash" } else { "eye" }).class("size-4")),
            );
        match &self.label {
            Some(l) => super::Field { label: Some(l.clone()), control: Some(wrap.into()), ..Default::default() }.render(),
            None => wrap.into(),
        }
    }
}

// ------------------------------------------------------------------ TagInput

#[derive(Clone, Debug, Default)]
pub struct TagInput {
    pub tags: Vec<String>,
    pub placeholder: Option<String>,
    pub label: Option<String>,
}

impl TagInput {
    pub fn new(tags: &[&str]) -> Self {
        TagInput { tags: tags.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }
    pub fn placeholder(mut self, p: &str) -> Self {
        self.placeholder = Some(p.into());
        self
    }
    pub fn label(mut self, l: &str) -> Self {
        self.label = Some(l.into());
        self
    }
}

pub fn chip(label: &str) -> El {
    span()
        .class("flex w-fit max-w-full shrink-0 items-center gap-2.5 rounded-sm bg-kumo-overlay ring-1 ring-kumo-hairline h-6 py-0 pr-[3px] pl-2 text-sm")
        .child(span().class("truncate").text(label))
        .child(el("button").attr("type", "button").attr("aria-label", format!("Remove {label}")).class("cursor-pointer rounded-md p-1 hover:bg-kumo-fill-hover flex bg-transparent border-0").child(icon("x").class("size-3")))
}

impl Component for TagInput {
    fn render(&self) -> Node {
        let mut g = div()
            .attr("data-kumo-component", "TagInput")
            .class(input_classes(Size::Base, false))
            .class("flex h-auto min-h-9 flex-wrap items-center gap-x-2 gap-y-1.5 px-2 py-1.5 w-80");
        for t in &self.tags {
            g = g.child(chip(t));
        }
        let mut inp = el("input").attr("type", "text").class("min-w-32 flex-1 border-0 bg-transparent outline-none px-1 py-0.5 ring-0 shadow-none h-6");
        if let Some(p) = &self.placeholder {
            inp = inp.attr("placeholder", p.clone()).attr("aria-label", p.clone());
        }
        g = g.child(inp);
        match &self.label {
            Some(l) => super::Field { label: Some(l.clone()), control: Some(g.into()), ..Default::default() }.render(),
            None => g.into(),
        }
    }
}

// ------------------------------------------------------------------ Slider

#[derive(Clone, Debug)]
pub struct Slider {
    pub label: Option<String>,
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub small: bool,
}

impl Slider {
    pub fn new(value: f32) -> Self {
        Slider { label: None, value, min: 0.0, max: 100.0, small: false }
    }
    pub fn label(mut self, l: &str) -> Self {
        self.label = Some(l.into());
        self
    }
    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.min = min;
        self.max = max;
        self
    }
}

impl Component for Slider {
    fn render(&self) -> Node {
        let pct = ((self.value - self.min) / (self.max - self.min) * 100.0).clamp(0.0, 100.0);
        let track = if self.small { "h-6 rounded-md" } else { "h-8 rounded-lg" };
        let control = div()
            .attr("role", "slider")
            .attr("aria-valuenow", format!("{}", self.value))
            .attr("aria-valuemin", format!("{}", self.min))
            .attr("aria-valuemax", format!("{}", self.max))
            .attr("aria-label", self.label.clone().unwrap_or_else(|| "Value".into()))
            .class("relative w-full bg-kumo-recessed p-[3px] ring ring-kumo-line flex")
            .class(track)
            .child(
                div().class("relative h-full w-full").child(
                    div()
                        .class("absolute left-0 top-0 h-full flex justify-end box-content! bg-kumo-overlay shadow-sm ring ring-kumo-line rounded-md")
                        .class_if(!self.small, "rounded-[5px]")
                        .style("width", format!("{pct}%"))
                        .child(div().class("group relative h-full w-4 cursor-grab").child(div().class("absolute top-1/4 left-1/2 h-1/2 w-0.5 -translate-x-1/2 rounded-full bg-kumo-contrast/25"))),
                ),
            );
        div()
            .attr("data-kumo-component", "Slider")
            .class("flex w-full flex-col gap-2 text-base")
            .child_opt(self.label.as_ref().map(|l| div().class("flex justify-between").child(span().class("font-medium text-kumo-default").text(l.clone())).child(span().class("text-kumo-subtle tabular-nums").text(format!("{}", self.value)))))
            .child(control)
            .child(div().class("flex justify-between text-kumo-subtle tabular-nums text-sm").child(span().text(format!("{}", self.min))).child(span().text(format!("{}", self.max))))
            .into()
    }
}

// ------------------------------------------------------------------ Combobox / Autocomplete

#[derive(Clone, Debug, Default)]
pub struct Combobox {
    pub label: Option<String>,
    pub value: Option<String>,
    pub placeholder: Option<String>,
    pub items: Vec<String>,
    pub multiple: Vec<String>,
    pub open: bool,
    /// Free text input with suggestions (Kumo `Autocomplete`).
    pub autocomplete: bool,
}

impl Combobox {
    pub fn new(items: &[&str]) -> Self {
        Combobox { items: items.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }
    pub fn autocomplete(items: &[&str]) -> Self {
        Combobox { autocomplete: true, ..Self::new(items) }
    }
    pub fn value(mut self, v: &str) -> Self {
        self.value = Some(v.into());
        self
    }
    pub fn placeholder(mut self, p: &str) -> Self {
        self.placeholder = Some(p.into());
        self
    }
    pub fn label(mut self, l: &str) -> Self {
        self.label = Some(l.into());
        self
    }
    pub fn open(mut self, o: bool) -> Self {
        self.open = o;
        self
    }
    pub fn multiple(mut self, chips: &[&str]) -> Self {
        self.multiple = chips.iter().map(|s| s.to_string()).collect();
        self
    }
}

impl Component for Combobox {
    fn render(&self) -> Node {
        let mut input = el("input").attr("type", "text").attr("role", "combobox").attr("aria-expanded", if self.open { "true" } else { "false" });
        if let Some(v) = &self.value {
            input = input.attr("value", v.clone());
        }
        if let Some(p) = &self.placeholder {
            input = input.attr("placeholder", p.clone()).attr("aria-label", p.clone());
        }
        let control: El = if !self.multiple.is_empty() {
            let mut w = div().class(input_classes(Size::Base, false)).class("flex h-auto min-h-9 flex-wrap items-center gap-1.5 px-1.5 py-1 w-72");
            for c in &self.multiple {
                w = w.child(super::data::chip(c));
            }
            w.child(input.class("min-w-[100px] flex-1 border-0 bg-transparent px-2 py-1 outline-none h-6 ring-0 shadow-none"))
        } else {
            div()
                .class("relative inline-block w-72")
                .child(input.class(input_classes(Size::Base, false)).class("w-full pr-8"))
                .child_opt((!self.autocomplete).then(|| span().class("absolute top-1/2 right-2 flex -translate-y-1/2 items-center text-kumo-subtle pointer-events-none").child(icon("caret-down").class("size-4"))))
        };
        let control = control.attr("data-kumo-component", if self.autocomplete { "Autocomplete" } else { "Combobox" });
        let mut out = div().class("flex flex-col gap-2");
        if let Some(l) = &self.label {
            out = out.child(el("label").class("m-0 text-base font-medium text-kumo-default select-none").text(l.clone()));
        }
        out = out.child(control);
        if self.open {
            let mut list = div().attr("role", "listbox").class("flex flex-col py-1.5 bg-kumo-base text-kumo-default rounded-lg shadow-lg ring ring-kumo-line w-72");
            for (i, it) in self.items.iter().enumerate() {
                let sel = self.value.as_deref() == Some(it.as_str()) || self.multiple.contains(it);
                list = list.child(
                    div()
                        .attr("role", "option")
                        .attr("aria-selected", if sel { "true" } else { "false" })
                        .class("group mx-1.5 grid grid-cols-[1fr_16px] gap-2 rounded px-2 py-1.5 text-base cursor-pointer data-highlighted:bg-kumo-tint")
                        .state_if(i == 0, States::HIGHLIGHTED)
                        .child(span().text(it.clone()))
                        .child_opt(sel.then(|| span().class("col-start-2 flex items-center").child(icon("check").class("size-4")))),
                );
            }
            out = out.child(list);
        }
        out.into()
    }
}

// ------------------------------------------------------------------ DatePicker / DateRangePicker

/// A month calendar. `selected` and `range` are day numbers in `month`.
#[derive(Clone, Debug)]
pub struct DatePicker {
    pub month: String,
    pub first_weekday: u32,
    pub days: u32,
    pub selected: Option<u32>,
    pub range: Option<(u32, u32)>,
    pub today: Option<u32>,
}

impl DatePicker {
    /// `first_weekday`: 0 = Sunday, the weekday of day 1.
    pub fn new(month: &str, first_weekday: u32, days: u32) -> Self {
        DatePicker { month: month.into(), first_weekday, days, selected: None, range: None, today: None }
    }
    pub fn selected(mut self, d: u32) -> Self {
        self.selected = Some(d);
        self
    }
    pub fn range(mut self, a: u32, b: u32) -> Self {
        self.range = Some((a, b));
        self
    }
    pub fn today(mut self, d: u32) -> Self {
        self.today = Some(d);
        self
    }
    fn grid(&self, with_nav: bool) -> El {
        let mut cal = div().class("flex flex-col gap-3");
        let mut header = div().class("relative flex h-8 items-center justify-center px-8").child(div().class("text-base font-medium text-kumo-default").text(self.month.clone()));
        if with_nav {
            let nav = |n: &str, l: &str| Button { variant: ButtonVariant::Ghost, size: Size::Sm, shape: ButtonShape::Square, aria_label: Some(l.into()), ..Default::default() }.child(icon(n).class("size-4")).render();
            header = header
                .child(div().class("absolute start-0.5 left-0.5 top-0.5 z-1").child(nav("caret-left", "Previous month")))
                .child(div().class("absolute end-0.5 right-0.5 top-0.5 z-1").child(nav("caret-right", "Next month")));
        }
        cal = cal.child(header);
        let mut grid = div().attr("role", "grid").class("grid grid-cols-[repeat(7,32px)] gap-y-1");
        for d in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] {
            grid = grid.child(div().class("flex h-8 items-center justify-center text-xs text-kumo-subtle").text(d));
        }
        for _ in 0..self.first_weekday {
            grid = grid.child(div().class("size-8"));
        }
        for d in 1..=self.days {
            let sel = self.selected == Some(d) || self.range.is_some_and(|(a, b)| d == a || d == b);
            let mid = self.range.is_some_and(|(a, b)| d > a && d < b);
            let start = self.range.is_some_and(|(a, _)| d == a);
            let end = self.range.is_some_and(|(_, b)| d == b);
            let cell = el("button")
                .attr("type", "button")
                .attr("aria-label", format!("{} {d}", self.month))
                .attr_if(sel, "aria-selected", "true")
                // One class per property: browsers resolve conflicts by stylesheet
                // order, not class order, so the state picks its classes up front.
                .class("size-8 text-base flex items-center justify-center tabular-nums border-0 p-0")
                .class(if sel {
                    "bg-kumo-contrast text-kumo-inverse font-medium"
                } else if mid {
                    "bg-kumo-tint text-kumo-default"
                } else if self.today == Some(d) {
                    "bg-transparent hover:bg-kumo-tint font-semibold text-kumo-link"
                } else {
                    "bg-transparent hover:bg-kumo-tint text-kumo-default"
                })
                .class(match (mid, sel && self.range.is_some_and(|(a, b)| a != b), start, end) {
                    (true, ..) => "rounded-none",
                    (_, true, true, _) => "rounded-l-md",
                    (_, true, _, true) => "rounded-r-md",
                    _ => "rounded-md",
                })
                .text(d.to_string());
            grid = grid.child(cell);
        }
        cal.child(grid)
    }
}

impl Component for DatePicker {
    fn render(&self) -> Node {
        div().attr("data-kumo-component", "DatePicker").class("inline-flex rounded-xl bg-kumo-base p-3 ring ring-kumo-line shadow-lg").child(self.grid(true)).into()
    }
}

#[derive(Clone, Debug)]
pub struct DateRangePicker {
    pub left: DatePicker,
    pub right: DatePicker,
}

impl Component for DateRangePicker {
    fn render(&self) -> Node {
        div()
            .attr("data-kumo-component", "DateRangePicker")
            .class("inline-flex flex-col rounded-xl bg-kumo-overlay ring ring-kumo-line shadow-lg p-4 gap-2.5")
            .child(div().class("relative isolate flex flex-row gap-6").child(self.left.grid(true)).child(self.right.grid(false)))
            .child(
                div()
                    .class("flex items-center justify-between border-t border-kumo-hairline pt-3")
                    .child(span().class("text-sm text-kumo-subtle").text("UTC"))
                    .child(div().class("flex gap-2").child(Button::new("Cancel").size(Size::Sm).render()).child(Button::new("Apply").variant(ButtonVariant::Primary).size(Size::Sm).render())),
            )
            .into()
    }
}

// ------------------------------------------------------------------ ClipboardText / InlineCopyText

#[derive(Clone, Debug)]
pub struct ClipboardText {
    pub text: String,
    pub copied: bool,
}

impl ClipboardText {
    pub fn new(text: &str) -> Self {
        ClipboardText { text: text.into(), copied: false }
    }
    pub fn copied(mut self) -> Self {
        self.copied = true;
        self
    }
}

impl Component for ClipboardText {
    fn render(&self) -> Node {
        div()
            .attr("data-kumo-component", "ClipboardText")
            .class(input_classes(Size::Lg, false))
            .class("flex items-center gap-0 overflow-hidden bg-kumo-base px-0 font-mono text-sm w-96")
            .child(span().class("grow truncate ps-4 pe-2").text(self.text.clone()))
            .child(
                el("button")
                    .attr("type", "button")
                    .attr("data-kumo-copy", self.text.clone())
                    .attr("aria-label", "Copy to clipboard")
                    .class("relative isolate overflow-hidden rounded-l-none rounded-r-[inherit] border-0 border-l! border-kumo-line! px-3 h-full flex items-center bg-transparent text-kumo-default")
                    .child(icon(if self.copied { "check" } else { "copy" }).class("size-4").class(if self.copied { "text-kumo-success" } else { "" })),
            )
            .into()
    }
}

#[derive(Clone, Debug)]
pub struct InlineCopyText {
    pub text: String,
    pub hover: bool,
}

impl InlineCopyText {
    pub fn new(text: &str) -> Self {
        InlineCopyText { text: text.into(), hover: false }
    }
    pub fn hover(mut self) -> Self {
        self.hover = true;
        self
    }
}

impl Component for InlineCopyText {
    fn render(&self) -> Node {
        el("button")
            .attr("type", "button")
            .attr("data-kumo-component", "InlineCopyText")
            .attr("data-kumo-copy", self.text.clone())
            .class("group/inline-copy flex min-w-0 max-w-full cursor-pointer items-center gap-1 rounded-xs border-0 bg-transparent p-0 focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-kumo-brand text-kumo-default")
            .state_if(self.hover, States::HOVER)
            .child(span().class("truncate font-mono text-[0.9em]").text(self.text.clone()))
            .child(icon("copy-simple").class("shrink-0 size-3.5 text-kumo-subtle").class(if self.hover { "" } else { "opacity-0 group-hover/inline-copy:opacity-100" }))
            .into()
    }
}

// ------------------------------------------------------------------ CommandPalette

#[derive(Clone, Debug, Default)]
pub struct CommandPalette {
    pub query: String,
    pub groups: Vec<(String, Vec<(String, String)>)>,
    pub highlighted: usize,
}

impl CommandPalette {
    pub fn new(query: &str) -> Self {
        CommandPalette { query: query.into(), ..Default::default() }
    }
    /// Add a group of (icon, label) results.
    pub fn group(mut self, label: &str, items: &[(&str, &str)]) -> Self {
        self.groups.push((label.into(), items.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()));
        self
    }
}

impl Component for CommandPalette {
    fn render(&self) -> Node {
        let mut list = div().attr("role", "listbox").class("relative min-h-0 flex-1 overflow-y-auto rounded-b-lg bg-kumo-base px-2 py-2 ring-1 ring-kumo-hairline flex flex-col");
        let mut idx = 0;
        for (label, items) in &self.groups {
            list = list.child(div().class("mb-2 px-2 pt-1 text-xs font-semibold text-kumo-subtle").text(label.clone()));
            for (ic, text) in items {
                let on = idx == self.highlighted;
                list = list.child(
                    div()
                        .attr("role", "option")
                        .class("flex items-center gap-2 rounded-md px-2 py-2 cursor-pointer data-[highlighted]:bg-kumo-fill")
                        .state_if(on, States::HIGHLIGHTED)
                        .child(icon(ic).class("h-3.5 w-3.5 flex-shrink-0 text-kumo-subtle"))
                        .child(span().class("min-w-0 flex-1 text-base text-kumo-default truncate").text(text.clone()))
                        .child_opt(on.then(|| icon("arrow-right").class("h-3 w-3 flex-shrink-0 text-kumo-subtle"))),
                );
                idx += 1;
            }
        }
        div()
            .attr("data-kumo-component", "CommandPalette")
            .attr("role", "dialog")
            .attr("aria-label", "Command palette")
            .class("flex max-h-[60vh] flex-col overflow-hidden rounded-lg bg-kumo-elevated w-[560px] shadow-lg ring ring-kumo-line")
            .child(
                div()
                    .class("flex items-center gap-3 bg-kumo-base px-4 py-3 rounded-t-lg")
                    .child(icon("magnifying-glass").class("h-4 w-4 text-kumo-subtle"))
                    .child(el("input").attr("type", "text").attr("aria-label", "Search").attr("placeholder", "Search…").attr("value", self.query.clone()).class("kumo-input-placeholder flex-1 border-none bg-transparent text-base outline-none p-0 w-auto ring-0")),
            )
            .child(list)
            .child(
                div()
                    .class("flex items-center justify-between rounded-b-lg bg-kumo-elevated px-4 py-3 text-xs text-kumo-subtle")
                    .child(span().text("↑↓ to navigate"))
                    .child(span().text("↵ to select · esc to close")),
            )
            .into()
    }
}

// ------------------------------------------------------------------ LayerDialog

/// Dialog built on LayerCard sections: title and body over a recessed footer.
#[derive(Clone, Debug, Default)]
pub struct LayerDialog {
    pub title: String,
    pub description: Option<String>,
    pub body: Vec<Node>,
    pub actions: Vec<Button>,
}

impl LayerDialog {
    pub fn new(title: &str) -> Self {
        LayerDialog { title: title.into(), ..Default::default() }
    }
    pub fn description(mut self, d: &str) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn body(mut self, n: impl Into<Node>) -> Self {
        self.body.push(n.into());
        self
    }
    pub fn action(mut self, b: Button) -> Self {
        self.actions.push(b);
        self
    }
}

impl Component for LayerDialog {
    fn render(&self) -> Node {
        el("dialog")
            .attr("open", "")
            .attr("data-kumo-component", "LayerDialog")
            .class("m-0 p-0 border-0 relative flex w-[28rem] flex-col overflow-hidden rounded-xl bg-kumo-elevated text-base text-kumo-default ring ring-kumo-line shadow-lg")
            .child(
                div()
                    .class("relative flex flex-col gap-3 overflow-hidden rounded-xl bg-kumo-base px-5 py-4 ring ring-kumo-line")
                    .child(div().class("flex flex-col gap-1.5").child(el("h2").class("text-lg font-medium text-pretty").text(self.title.clone())).child_opt(self.description.as_ref().map(|d| el("p").class("text-kumo-subtle").text(d.clone()))))
                    .children(self.body.clone()),
            )
            .child(div().class("flex justify-end gap-2 px-5 py-3").children(self.actions.iter().map(|b| b.render())))
            .into()
    }
}

// ------------------------------------------------------------------ CloudflareLogo

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogoVariant {
    #[default]
    Full,
    Glyph,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CloudflareLogo {
    pub variant: LogoVariant,
    /// Height in px.
    pub height: f32,
    /// Single-color (currentColor) instead of brand colors.
    pub mono: bool,
}

impl CloudflareLogo {
    pub fn full(height: f32) -> Self {
        CloudflareLogo { variant: LogoVariant::Full, height, mono: false }
    }
    pub fn glyph(height: f32) -> Self {
        CloudflareLogo { variant: LogoVariant::Glyph, height, mono: false }
    }
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
}

fn view_box(s: &str) -> (f32, f32, f32, f32) {
    let v: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    (v[0], v[1], v[2], v[3])
}

impl Component for CloudflareLogo {
    fn render(&self) -> Node {
        let (o, y, t) = if self.mono { ("currentColor", "currentColor", "currentColor") } else { (CLOUDFLARE_ORANGE, CLOUDFLARE_YELLOW, "currentColor") };
        let (vb, body) = match self.variant {
            LogoVariant::Glyph => (CLOUDFLARE_GLYPH_VIEWBOX, format!(r#"<path d="{CLOUDFLARE_GLYPH_ORANGE_PATH}" fill="{o}"/><path d="{CLOUDFLARE_GLYPH_YELLOW_PATH}" fill="{y}"/>"#)),
            LogoVariant::Full => {
                let words: String = CLOUDFLARE_WORDMARK_PATHS.iter().map(|d| format!(r#"<path d="{d}" fill="{t}"/>"#)).collect();
                (CLOUDFLARE_FULL_LOGO_VIEWBOX, format!(r#"<path d="{CLOUDFLARE_FULL_LOGO_ORANGE_PATH}" fill="{o}"/><path d="{CLOUDFLARE_FULL_LOGO_YELLOW_PATH}" fill="{y}"/>{words}"#))
            }
        };
        let vbx = view_box(vb);
        let w = self.height * vbx.2 / vbx.3;
        // Like Kumo's component, the wordmark is `currentColor` (the text color);
        // CLOUDFLARE_TEXT_GRAY is what Kumo's standalone SVG generator uses.
        let class = "";
        div()
            .attr("role", "img")
            .attr("aria-label", "Cloudflare logo")
            .attr("data-kumo-component", "CloudflareLogo")
            .class("inline-flex")
            .class(class)
            .child(Vector { width: w, height: self.height, view_box: vbx, body, class: String::new() })
            .into()
    }
}

// ------------------------------------------------------------------ Flow

/// A flow diagram: nodes in sequence joined by connectors, with optional
/// parallel branches.
#[derive(Clone, Debug, Default)]
pub struct Flow {
    pub steps: Vec<Vec<String>>,
}

impl Flow {
    pub fn new() -> Self {
        Flow::default()
    }
    pub fn node(mut self, label: &str) -> Self {
        self.steps.push(vec![label.into()]);
        self
    }
    pub fn parallel(mut self, labels: &[&str]) -> Self {
        self.steps.push(labels.iter().map(|s| s.to_string()).collect());
        self
    }
}

impl Component for Flow {
    fn render(&self) -> Node {
        let node_h = 36.0;
        let gap_y = 12.0;
        let mut row = div().attr("data-kumo-component", "Flow").class("flex items-center");
        let n = self.steps.len();
        for (i, step) in self.steps.iter().enumerate() {
            let k = step.len() as f32;
            let total_h = k * node_h + (k - 1.0) * gap_y;
            let col = div().class("flex flex-col justify-center gap-3").children(step.iter().map(|l| div().class("cursor-default rounded-md bg-kumo-base px-3 py-2 shadow ring ring-kumo-line text-base whitespace-nowrap h-9 flex items-center").text(l.clone())));
            row = row.child(col);
            if i + 1 < n {
                let next = self.steps[i + 1].len() as f32;
                let h = total_h.max(next * node_h + (next - 1.0) * gap_y);
                let ys = |m: f32| -> Vec<f32> { (0..m as usize).map(|j| h / 2.0 - (m * node_h + (m - 1.0) * gap_y) / 2.0 + j as f32 * (node_h + gap_y) + node_h / 2.0).collect() };
                let mut body = String::new();
                for a in ys(k) {
                    for b in ys(next) {
                        body.push_str(&format!(r#"<path d="M0 {a} C20 {a} 28 {b} 48 {b}" fill="none" stroke="currentColor" stroke-width="1.5"/>"#));
                    }
                }
                row = row.child(Vector { width: 48.0, height: h, view_box: (0.0, 0.0, 48.0, h), body, class: "text-kumo-placeholder shrink-0".into() });
            }
        }
        row.into()
    }
}

/// A dropdown-style action menu that `Pagination` and toolbars can reuse.
pub fn action_menu(entries: &[MenuEntry]) -> El {
    menu_popup(entries)
}
