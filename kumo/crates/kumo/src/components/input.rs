//! Form components: Label, Field, Input, InputArea, Checkbox, Radio, Switch.
//! Class strings from `@cloudflare/kumo` 2.22.0.

use super::{Button, ButtonShape, ButtonVariant, Size};
use crate::node::{div, el, icon, span, Component, El, Node, States};

// ------------------------------------------------------------------ Label

#[derive(Clone, Debug, Default)]
pub struct Label {
    pub text: String,
    pub optional: bool,
    pub tooltip: bool,
    pub as_content: bool,
}

impl Label {
    pub fn new(t: impl Into<String>) -> Self {
        Label { text: t.into(), ..Default::default() }
    }
    /// Show Kumo's "(optional)" suffix.
    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }
    /// Show the info tooltip trigger.
    pub fn tooltip(mut self) -> Self {
        self.tooltip = true;
        self
    }
    fn content(&self) -> Vec<Node> {
        let mut v: Vec<Node> = vec![Node::Text(self.text.clone())];
        if self.optional {
            v.push(span().class("font-normal text-kumo-subtle").text("(optional)").into());
        }
        if self.tooltip {
            v.push(Button { variant: ButtonVariant::Ghost, size: Size::Xs, shape: ButtonShape::Square, aria_label: Some("More information".into()), ..Default::default() }.child(icon("info").class("size-4")).render());
        }
        v
    }
}

impl Component for Label {
    fn render(&self) -> Node {
        if self.as_content {
            return span().class("inline-flex items-center gap-1").children(self.content()).into();
        }
        el("label").class("m-0 text-base font-medium text-kumo-default inline-flex items-center gap-1").children(self.content()).into()
    }
}

// ------------------------------------------------------------------ Field

/// Form field wrapper: label, control, then description or error.
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub label: Option<String>,
    pub required: Option<bool>,
    pub tooltip: bool,
    pub description: Option<String>,
    pub error: Option<String>,
    pub control_first: bool,
    pub control: Option<Node>,
    /// Set when the control is a checkbox or switch (Kumo's `has-[...]` grid).
    pub inline_control: bool,
}

impl Field {
    pub fn new(label: impl Into<String>, control: impl Into<Node>) -> Self {
        Field { label: Some(label.into()), control: Some(control.into()), ..Default::default() }
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn error(mut self, e: impl Into<String>) -> Self {
        self.error = Some(e.into());
        self
    }
    pub fn optional(mut self) -> Self {
        self.required = Some(false);
        self
    }
}

impl Component for Field {
    fn render(&self) -> Node {
        let mut root = div().attr("data-kumo-component", "Field").class("grid gap-2 has-[input[type=checkbox]]:grid-cols-[auto_1fr] has-[input[type=checkbox]]:items-center has-[[role=switch]]:grid-cols-[auto_1fr] has-[[role=switch]]:items-center");
        if self.inline_control {
            root = root.class(if self.control_first { "flex flex-row-reverse flex-wrap items-center justify-end gap-2" } else { "grid-cols-[auto_1fr] items-center" });
        }
        if let Some(l) = &self.label {
            let label = Label { text: l.clone(), optional: self.required == Some(false), tooltip: self.tooltip, as_content: true };
            root = root.child(el("label").class("m-0 text-base font-medium text-kumo-default select-none").child(label.render()));
        }
        root = root.child_opt(self.control.clone());
        if let Some(e) = &self.error {
            root = root.child(div().attr("role", "alert").class("text-sm leading-snug text-kumo-danger col-span-full basis-full").text(e.clone()));
        } else if let Some(d) = &self.description {
            root = root.child(el("p").class("text-sm leading-snug text-kumo-subtle col-span-full basis-full").text(d.clone()));
        }
        root.into()
    }
}

// ------------------------------------------------------------------ Input

pub fn input_size_classes(s: Size) -> &'static str {
    match s {
        Size::Xs => "h-5 gap-1 rounded-sm px-1.5 text-xs",
        Size::Sm => "h-6.5 gap-1 rounded-md px-2 text-xs",
        Size::Base => "h-9 gap-1.5 rounded-lg px-3 text-base",
        Size::Lg => "h-10 gap-2 rounded-lg px-4 text-base",
    }
}

/// `inputVariants()` from Kumo.
pub fn input_classes(size: Size, error: bool) -> String {
    format!(
        "border-0 bg-kumo-control text-kumo-default ring ring-kumo-line outline-none focus:outline-hidden {} {}",
        input_size_classes(size),
        if error { "!ring-kumo-danger focus:ring-kumo-danger/50 focus:ring-[1.5px]" } else { "focus:ring-kumo-focus/50 focus:ring-[1.5px]" }
    )
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub value: Option<String>,
    pub size: Size,
    pub error: Option<String>,
    pub description: Option<String>,
    pub disabled: bool,
    pub kind: Option<String>,
    pub states: States,
    pub class: String,
    pub multiline: bool,
    pub rows: u32,
}

impl Input {
    pub fn new() -> Self {
        Input { rows: 3, ..Default::default() }
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.label = Some(l.into());
        self
    }
    pub fn placeholder(mut self, p: impl Into<String>) -> Self {
        self.placeholder = Some(p.into());
        self
    }
    pub fn value(mut self, v: impl Into<String>) -> Self {
        self.value = Some(v.into());
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    pub fn error(mut self, e: impl Into<String>) -> Self {
        self.error = Some(e.into());
        self
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
    pub fn kind(mut self, t: &str) -> Self {
        self.kind = Some(t.into());
        self
    }
    pub fn state(mut self, s: States) -> Self {
        self.states |= s;
        self
    }
    pub fn class(mut self, c: &str) -> Self {
        self.class.push(' ');
        self.class.push_str(c);
        self
    }
    /// Kumo `InputArea` (textarea).
    pub fn area() -> Self {
        Input { multiline: true, rows: 3, ..Default::default() }
    }
}

impl Component for Input {
    fn render(&self) -> Node {
        let mut c = input_classes(self.size, self.error.is_some());
        if self.multiline {
            c.push_str(" h-auto py-2");
        }
        let mut inp = el(if self.multiline { "textarea" } else { "input" })
            .attr("data-kumo-component", if self.multiline { "InputArea" } else { "Input" })
            .class(c)
            .class(&self.class)
            .state(self.states)
            .state_if(self.disabled, States::DISABLED)
            .state_if(self.error.is_some(), States::INVALID);
        if !self.multiline {
            inp = inp.attr("type", self.kind.clone().unwrap_or_else(|| "text".into()));
        } else {
            inp = inp.attr("rows", self.rows.to_string());
        }
        if let Some(p) = &self.placeholder {
            inp = inp.attr("placeholder", p.clone());
        }
        if let Some(v) = &self.value {
            inp = inp.attr("value", v.clone());
        }
        if self.label.is_none() {
            if let Some(p) = &self.placeholder {
                inp = inp.attr("aria-label", p.clone());
            }
        }
        if self.label.is_some() || self.error.is_some() || self.description.is_some() {
            return Field { label: self.label.clone(), control: Some(inp.into()), error: self.error.clone(), description: self.description.clone(), ..Default::default() }.render();
        }
        inp.into()
    }
}

// ------------------------------------------------------------------ Checkbox

#[derive(Clone, Debug, Default)]
pub struct Checkbox {
    pub label: Option<String>,
    pub checked: bool,
    pub indeterminate: bool,
    pub disabled: bool,
    pub error: bool,
    pub states: States,
}

impl Checkbox {
    pub fn new(label: impl Into<String>) -> Self {
        Checkbox { label: Some(label.into()), ..Default::default() }
    }
    pub fn bare() -> Self {
        Checkbox::default()
    }
    pub fn checked(mut self, c: bool) -> Self {
        self.checked = c;
        self
    }
    pub fn indeterminate(mut self) -> Self {
        self.indeterminate = true;
        self
    }
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
    pub fn error(mut self) -> Self {
        self.error = true;
        self
    }
    pub fn state(mut self, s: States) -> Self {
        self.states |= s;
        self
    }
}

impl Component for Checkbox {
    fn render(&self) -> Node {
        let on = self.checked || self.indeterminate;
        let indicator = span()
            .class("flex items-center justify-center text-kumo-inverse data-[unchecked]:invisible")
            .state_if(self.checked, States::CHECKED)
            .state_if(self.indeterminate, States::INDETERMINATE)
            .child(icon(if self.indeterminate { "minus" } else { "check" }).bold().class("size-3"));
        let control = el("button")
            .attr("type", "button")
            .attr("role", "checkbox")
            .attr("aria-checked", if self.indeterminate { "mixed" } else if self.checked { "true" } else { "false" })
            .attr("data-kumo-component", "Checkbox")
            .attr_if(self.label.is_none(), "aria-label", "Checkbox")
            .class("relative flex h-4 w-4 shrink-0 items-center justify-center rounded-sm border-0 bg-kumo-base ring after:absolute after:-inset-x-3 after:-inset-y-2 focus:outline-hidden")
            .class_if(self.label.is_some(), "mt-0.5")
            .class(if self.error { "ring-kumo-danger" } else { UNCHECKED })
            .class_if(!self.disabled, "focus:ring-2 focus:ring-kumo-focus focus-visible:ring-2 focus-visible:ring-kumo-brand")
            .class("data-[checked]:bg-kumo-contrast data-[checked]:ring-kumo-contrast data-[indeterminate]:bg-kumo-contrast data-[indeterminate]:ring-kumo-contrast")
            .class_if(self.disabled, "cursor-not-allowed opacity-50")
            .state(self.states)
            .state_if(self.checked && !self.indeterminate, States::CHECKED)
            .state_if(self.indeterminate, States::INDETERMINATE)
            .state_if(self.disabled, States::DISABLED)
            .child(if on { indicator } else { indicator.class("invisible") });
        let Some(label) = &self.label else { return control.into() };
        div().class("inline-flex")
            .child(
                el("label")
                    .class("!m-0 inline-flex !min-h-0 items-start gap-2 !text-base flex-row")
                    .class(if self.disabled { "cursor-not-allowed" } else { "cursor-pointer" })
                    .child(control)
                    .child(Label { text: label.clone(), as_content: true, ..Default::default() }.render()),
            )
            .into()
    }
}

// ------------------------------------------------------------------ Radio

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RadioAppearance {
    #[default]
    Default,
    Card,
    Segmented,
}

#[derive(Clone, Debug)]
pub struct RadioItem {
    pub label: String,
    pub value: String,
    pub description: Option<String>,
    pub disabled: bool,
}

impl RadioItem {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        RadioItem { label: label.into(), value: value.into(), description: None, disabled: false }
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct Radio {
    pub legend: Option<String>,
    pub items: Vec<RadioItem>,
    pub value: Option<String>,
    pub horizontal: bool,
    pub appearance: RadioAppearance,
    pub error: Option<String>,
    pub description: Option<String>,
}

impl Radio {
    pub fn new(items: Vec<RadioItem>) -> Self {
        Radio { items, ..Default::default() }
    }
    pub fn legend(mut self, l: impl Into<String>) -> Self {
        self.legend = Some(l.into());
        self
    }
    pub fn value(mut self, v: impl Into<String>) -> Self {
        self.value = Some(v.into());
        self
    }
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }
    pub fn appearance(mut self, a: RadioAppearance) -> Self {
        self.appearance = a;
        self
    }
    pub fn error(mut self, e: impl Into<String>) -> Self {
        self.error = Some(e.into());
        self
    }
}

/// The outline of an unchecked checkbox or radio, stronger than Kumo's 1.2:1 so the control can be seen: 3:1 or
/// more on every surface it sits on, hovered or not (WCAG 1.4.11).
const UNCHECKED: &str = "ring-[#8a8a8a] dark:ring-[#707070]";

fn radio_control(checked: bool, disabled: bool, error: bool, card: bool) -> El {
    el("button")
        .attr("type", "button")
        .attr("role", "radio")
        .attr("aria-checked", if checked { "true" } else { "false" })
        .attr("data-kumo-component", "Radio")
        .attr("data-kumo-part", "item")
        .class("relative mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-full border-0 bg-kumo-base ring")
        .class_if(!card, "after:absolute after:-inset-x-3 after:-inset-y-2 focus:outline-hidden")
        .class_if(card, "focus:ring-kumo-focus focus:outline-hidden focus-visible:ring-2 focus-visible:ring-kumo-brand")
        .class(if error { "ring-kumo-danger" } else if checked { "ring-kumo-line" } else { UNCHECKED })
        .class_if(!disabled && !error, "focus:ring-2 focus:ring-kumo-focus focus-visible:ring-2 focus-visible:ring-kumo-brand focus-visible:outline-offset-3")
        .class("data-checked:bg-kumo-contrast")
        .state_if(checked, States::CHECKED)
        .state_if(disabled, States::DISABLED)
        .child(span().class("flex items-center justify-center").state_if(checked, States::CHECKED).child(span().class("h-2 w-2 rounded-full bg-kumo-base")))
}

impl Component for Radio {
    fn render(&self) -> Node {
        let card = self.appearance == RadioAppearance::Card;
        let seg = self.appearance == RadioAppearance::Segmented;
        let err = self.error.is_some();
        let items_class = if seg {
            "inline-flex w-max flex-row flex-nowrap items-center self-start rounded-lg bg-kumo-control shadow-xs ring ring-kumo-line"
        } else if !self.horizontal {
            if card { "flex flex-col overflow-hidden rounded-lg ring ring-kumo-line" } else { "flex flex-col gap-2" }
        } else if card {
            "grid grid-cols-2 overflow-hidden rounded-lg bg-kumo-base ring ring-kumo-line"
        } else {
            "flex flex-row flex-wrap gap-2"
        };
        let mut items = div().attr("data-kumo-component", "Radio").attr("data-kumo-part", "items").attr("role", "radiogroup").class(items_class);
        let n = self.items.len();
        for (i, it) in self.items.iter().enumerate() {
            let checked = self.value.as_deref() == Some(it.value.as_str());
            let st = States::NONE.union(if checked { States::CHECKED } else { States::NONE }).union(if it.disabled { States::DISABLED } else { States::NONE });
            let node: El = if seg {
                // The checked fill is a ::before layer in Kumo; drawn here as the label background.
                el("label")
                    .attr("data-kumo-component", "Radio")
                    .attr("data-kumo-part", "item-label")
                    .class("group relative z-0 my-0 mr-0 -ml-px inline-flex h-8.5 shrink-0 cursor-pointer items-center border-r border-kumo-line/60 bg-transparent first:ml-0 last:border-r-0 px-3 text-sm font-medium whitespace-nowrap text-kumo-default select-none first:rounded-l-lg first:pl-2.75 last:rounded-r-lg last:pr-2.75 has-data-checked:text-kumo-inverse has-data-disabled:cursor-not-allowed has-data-disabled:opacity-50 has-data-checked:bg-kumo-contrast")
                    .class_if(i == 0, "rounded-l-[9px]")
                    .class_if(i + 1 == n, "rounded-r-[9px]")
                    .child(el("button").attr("type", "button").attr("role", "radio").attr("aria-checked", if checked { "true" } else { "false" }).class("sr-only").state(st))
                    .child(span().text(it.label.clone()))
            } else if card {
                el("label")
                    .attr("data-kumo-component", "Radio")
                    .attr("data-kumo-part", "item-label")
                    .class("group relative m-0 flex items-start gap-3 bg-kumo-base p-3 has-data-checked:bg-kumo-tint border-b border-kumo-line bg-clip-padding last:border-b-0")
                    .class_if(self.horizontal && i % 2 == 0, "odd:border-r border-r")
                    .class(if it.disabled { "cursor-not-allowed opacity-50" } else { "cursor-pointer hover:not-has-data-disabled:not-has-data-checked:bg-kumo-elevated" })
                    .child(
                        div()
                            .class("flex min-w-0 flex-1 flex-col gap-0.5")
                            .child(span().class("text-base font-medium text-kumo-default").text(it.label.clone()))
                            .child_opt(it.description.as_ref().map(|d| span().class("text-sm leading-snug text-pretty text-kumo-subtle").text(d.clone()))),
                    )
                    .child(radio_control(checked, it.disabled, err, true))
            } else {
                el("label")
                    .attr("data-kumo-component", "Radio")
                    .attr("data-kumo-part", "item-label")
                    .class("group relative m-0 inline-flex items-start gap-2")
                    .class(if it.disabled { "cursor-not-allowed opacity-50" } else { "cursor-pointer" })
                    .child(radio_control(checked, it.disabled, err, false))
                    .child(span().class("text-base text-kumo-default").text(it.label.clone()))
            };
            items = items.child(node);
        }
        el("fieldset")
            .class("flex flex-col p-0 m-0 border-0")
            .class(if card || seg { "gap-2" } else { "gap-4" })
            .child_opt(self.legend.as_ref().map(|l| el("legend").class("text-base font-medium text-kumo-default").text(l.clone())))
            .child(items)
            .child_opt(self.error.as_ref().map(|e| el("p").class("text-sm text-kumo-danger").text(e.clone())))
            .child_opt(self.description.as_ref().map(|d| el("p").class("text-sm leading-snug text-pretty text-kumo-subtle").text(d.clone())))
            .into()
    }
}

// ------------------------------------------------------------------ Switch

#[derive(Clone, Debug, Default)]
pub struct Switch {
    pub label: Option<String>,
    pub checked: bool,
    pub disabled: bool,
    pub size: Size,
    pub neutral: bool,
    pub states: States,
}

impl Switch {
    pub fn new(label: impl Into<String>) -> Self {
        Switch { label: Some(label.into()), ..Default::default() }
    }
    pub fn bare() -> Self {
        Switch::default()
    }
    pub fn checked(mut self, c: bool) -> Self {
        self.checked = c;
        self
    }
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    pub fn neutral(mut self) -> Self {
        self.neutral = true;
        self
    }
    pub fn state(mut self, s: States) -> Self {
        self.states |= s;
        self
    }
}

impl Component for Switch {
    fn render(&self) -> Node {
        let (track, thumb, slide) = match self.size {
            Size::Xs | Size::Sm => ("h-4 w-8", "w-4", "left-4"),
            Size::Base => ("h-4.5 w-9", "w-4.5", "left-4.5"),
            Size::Lg => ("h-5 w-10", "w-5", "left-5"),
        };
        let squircle = "rounded-[5px] supports-[corner-shape:squircle]:rounded-[10px] [corner-shape:squircle]";
        let c = self.checked;
        let track_colors = match (self.neutral, c) {
            (true, true) => "bg-neutral-500 dark:bg-kumo-base ring-neutral-600 dark:ring-neutral-700",
            (true, false) => "bg-neutral-150 dark:bg-kumo-base ring-kumo-hairline",
            (false, true) => "bg-blue-500 dark:bg-blue-600 ring-blue-600 dark:ring-blue-500",
            (false, false) => "bg-neutral-200 dark:bg-neutral-700 ring-neutral-300 dark:ring-neutral-600",
        };
        let thumb_colors = match (self.neutral, c) {
            (true, true) => "bg-kumo-base dark:bg-neutral-400",
            (false, true) => "bg-kumo-base dark:bg-blue-300",
            _ => "bg-kumo-base dark:bg-neutral-850",
        };
        let control = el("button")
            .attr("type", "button")
            .attr("role", "switch")
            .attr("aria-checked", if c { "true" } else { "false" })
            .attr("data-kumo-component", "Switch")
            .attr("aria-label", self.label.clone().unwrap_or_else(|| "Switch".into()))
            .class("relative inline-flex cursor-pointer items-center border-none p-0 ring focus:outline-hidden focus-visible:ring-2 focus-visible:ring-kumo-brand transition-colors duration-150 ease-out motion-reduce:transition-none disabled:cursor-not-allowed disabled:opacity-50")
            .class(track)
            .class(squircle)
            .class(track_colors)
            .state(self.states)
            .state_if(c, States::CHECKED)
            .state_if(self.disabled, States::DISABLED)
            .child(
                div()
                    .class("absolute top-0 bottom-0 shadow-[0_0_1px_0.5px_var(--color-kumo-shadow-edge),0_1px_2px_var(--color-kumo-shadow-drop)]")
                    .class(thumb)
                    .class(squircle)
                    .class(thumb_colors)
                    .class("transition-all duration-150 ease-out motion-reduce:transition-none")
                    .class(if c { slide } else { "left-0" }),
            );
        let Some(label) = &self.label else { return control.into() };
        Field { label: Some(label.clone()), control: Some(control.into()), control_first: true, inline_control: true, ..Default::default() }.render()
    }
}
