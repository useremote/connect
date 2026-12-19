//! Overlay components: Tooltip, Popover, Dialog, DropdownMenu, Select, Toast.
//!
//! With `open(true)` (the default for previews) the popup renders in place
//! below its trigger, which is how the SVG export shows it. With `open(false)`
//! the HTML uses the platform's own `popover` attribute or `<dialog>`, so it
//! opens and closes without a framework.

use super::{button_classes, Button, ButtonShape, ButtonVariant, Size};
use crate::node::{div, el, icon, span, Component, El, Icon, Node, States, Vector};

const ARROW_FILL: &str = "M9.66437 2.60207L4.80758 6.97318C4.07308 7.63423 3.11989 8 2.13172 8H0V10H20V8H18.5349C17.5468 8 16.5936 7.63423 15.8591 6.97318L11.0023 2.60207C10.622 2.2598 10.0447 2.25979 9.66437 2.60207Z";
const ARROW_EDGE: &str = "M8.99542 1.85876C9.75604 1.17425 10.9106 1.17422 11.6713 1.85878L16.5281 6.22989C17.0789 6.72568 17.7938 7.00001 18.5349 7.00001L15.89 7L11.0023 2.60207C10.622 2.2598 10.0447 2.2598 9.66436 2.60207L4.77734 7L2.13171 7.00001C2.87284 7.00001 3.58774 6.72568 4.13861 6.22989L8.99542 1.85876Z";
const ARROW_STROKE: &str = "M10.3333 3.34539L5.47654 7.71648C4.55842 8.54279 3.36693 9 2.13172 9H0V8H2.13172C3.11989 8 4.07308 7.63423 4.80758 6.97318L9.66437 2.60207C10.0447 2.25979 10.622 2.2598 11.0023 2.60207L15.8591 6.97318C16.5936 7.63423 17.5468 8 18.5349 8H20V9H18.5349C17.2998 9 16.1083 8.54278 15.1901 7.71648L10.3333 3.34539Z";

/// Kumo's popup arrow: three layered paths (fill, edge, dark-mode stroke).
pub fn arrow() -> El {
    let layer = |d: &str, color: &str| Vector { width: 20.0, height: 10.0, view_box: (0.0, 0.0, 20.0, 10.0), body: format!(r#"<path d="{d}" fill="currentColor"/>"#), class: format!("absolute inset-0 {color}") };
    div()
        .class("relative flex h-2.5 w-5 -mb-px self-center")
        .attr("aria-hidden", "true")
        .child(layer(ARROW_FILL, "text-(--color-kumo-base)"))
        .child(layer(ARROW_EDGE, "text-(--color-kumo-arrow-edge)"))
        .child(layer(ARROW_STROKE, "text-(--color-kumo-arrow-stroke)"))
}

/// Wrap trigger + popup as an open preview, or as a native popover.
fn anchored(trigger: Node, popup: El, open: bool, id: &str, with_arrow: bool) -> Node {
    if open {
        let mut col = div().class("inline-flex flex-col items-center");
        col = col.child(trigger).child(div().class("h-1"));
        if with_arrow {
            col = col.child(arrow());
        }
        return col.child(popup.class("w-max max-w-80")).into();
    }
    let trigger = match trigger {
        Node::El(e) => Node::El(e.attr("popovertarget", id)),
        n => n,
    };
    div().class("inline-flex").child(trigger).child(popup.attr("popover", "").attr("id", id)).into()
}

// ------------------------------------------------------------------ Tooltip

#[derive(Clone, Debug)]
pub struct Tooltip {
    pub content: String,
    pub trigger: Node,
    pub open: bool,
}

impl Tooltip {
    pub fn new(content: impl Into<String>, trigger: impl Into<Node>) -> Self {
        Tooltip { content: content.into(), trigger: trigger.into(), open: true }
    }
    pub fn open(mut self, o: bool) -> Self {
        self.open = o;
        self
    }
}

impl Component for Tooltip {
    fn render(&self) -> Node {
        let popup = div()
            .attr("role", "tooltip")
            .attr("data-side", "bottom")
            .class("flex origin-[var(--transform-origin)] flex-col rounded-md bg-kumo-base px-2.5 py-1.5 text-sm text-kumo-default shadow-md outline outline-kumo-line kumo-tooltip-popup")
            .text(self.content.clone());
        anchored(self.trigger.clone(), popup, self.open, "kumo-tooltip", true)
    }
}

// ------------------------------------------------------------------ Popover

#[derive(Clone, Debug)]
pub struct Popover {
    pub trigger: Node,
    pub title: Option<String>,
    pub description: Option<String>,
    pub children: Vec<Node>,
    pub open: bool,
}

impl Popover {
    pub fn new(trigger: impl Into<Node>) -> Self {
        Popover { trigger: trigger.into(), title: None, description: None, children: vec![], open: true }
    }
    pub fn title(mut self, t: impl Into<String>) -> Self {
        self.title = Some(t.into());
        self
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn child(mut self, n: impl Into<Node>) -> Self {
        self.children.push(n.into());
        self
    }
    pub fn open(mut self, o: bool) -> Self {
        self.open = o;
        self
    }
}

impl Component for Popover {
    fn render(&self) -> Node {
        let popup = div()
            .attr("role", "dialog")
            .attr("data-side", "bottom")
            .class("flex flex-col rounded-lg bg-kumo-base px-4 py-3 text-sm text-kumo-default shadow-md outline outline-kumo-line kumo-popover-popup max-w-80")
            .child_opt(self.title.as_ref().map(|t| el("h2").class("m-0 text-base leading-6 font-medium").text(t.clone())))
            .child_opt(self.description.as_ref().map(|d| el("p").class("m-0 text-base leading-6 text-kumo-subtle").text(d.clone())))
            .children(self.children.clone());
        anchored(self.trigger.clone(), popup, self.open, "kumo-popover", true)
    }
}

// ------------------------------------------------------------------ Dialog

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DialogSize {
    Sm,
    #[default]
    Base,
    Lg,
    Xl,
}

/// Modal dialog. Renders the dialog panel; in HTML it is a native `<dialog>`
/// that `kumo-elements.js` opens with `showModal()` from `[data-kumo-open=id]`.
#[derive(Clone, Debug, Default)]
pub struct Dialog {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub children: Vec<Node>,
    pub actions: Vec<Button>,
    pub size: DialogSize,
    pub open: bool,
}

impl Dialog {
    pub fn new(title: impl Into<String>) -> Self {
        Dialog { id: "kumo-dialog".into(), title: title.into(), open: true, ..Default::default() }
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn child(mut self, n: impl Into<Node>) -> Self {
        self.children.push(n.into());
        self
    }
    pub fn action(mut self, b: Button) -> Self {
        self.actions.push(b);
        self
    }
    pub fn size(mut self, s: DialogSize) -> Self {
        self.size = s;
        self
    }
    pub fn id(mut self, id: &str) -> Self {
        self.id = id.into();
        self
    }
    pub fn open(mut self, o: bool) -> Self {
        self.open = o;
        self
    }
}

impl Component for Dialog {
    fn render(&self) -> Node {
        let w = match self.size {
            DialogSize::Sm => "w-72",
            DialogSize::Base => "w-96",
            DialogSize::Lg => "w-[32rem]",
            DialogSize::Xl => "w-[48rem]",
        };
        let mut d = el("dialog")
            .attr("id", self.id.clone())
            .attr("aria-labelledby", format!("{}-title", self.id))
            .attr_if(self.open, "open", "")
            .attr("data-kumo-component", "Dialog")
            .class("m-0 p-0 border-0 shadow-m ring ring-kumo-line max-w-[calc(100vw-2rem)] overflow-x-hidden overflow-y-auto overscroll-contain rounded-xl bg-kumo-base text-kumo-default shadow-xs")
            .class(w)
            .child(
                div()
                    .class("flex flex-col gap-4 p-6")
                    .child(
                        div()
                            .class("flex items-start justify-between gap-4")
                            .child(el("h2").attr("id", format!("{}-title", self.id)).class("text-pretty text-lg font-semibold").text(self.title.clone()))
                            .child(Button { variant: ButtonVariant::Ghost, size: Size::Sm, shape: ButtonShape::Square, aria_label: Some("Close".into()), ..Default::default() }.child(icon("x").class("size-4")).render()),
                    )
                    .child_opt(self.description.as_ref().map(|t| el("p").class("text-base text-kumo-subtle").text(t.clone())))
                    .children(self.children.clone())
                    .child_opt((!self.actions.is_empty()).then(|| div().class("flex justify-end gap-2 pt-2").children(self.actions.iter().map(|b| b.render())))),
            );
        if self.open {
            d = d.class("relative");
        }
        d.into()
    }
}

// ------------------------------------------------------------------ DropdownMenu

#[derive(Clone, Debug)]
pub enum MenuEntry {
    Item { label: String, icon: Option<Icon>, shortcut: Option<String>, danger: bool, highlighted: bool, disabled: bool, selected: bool },
    Checkbox { label: String, checked: bool },
    Label(String),
    Separator,
    Submenu(String),
}

impl MenuEntry {
    pub fn item(label: impl Into<String>) -> Self {
        MenuEntry::Item { label: label.into(), icon: None, shortcut: None, danger: false, highlighted: false, disabled: false, selected: false }
    }
    pub fn with_icon(self, name: &str) -> Self {
        match self {
            MenuEntry::Item { label, shortcut, danger, highlighted, disabled, selected, .. } => MenuEntry::Item { label, icon: Some(icon(name)), shortcut, danger, highlighted, disabled, selected },
            o => o,
        }
    }
    pub fn shortcut(self, s: &str) -> Self {
        match self {
            MenuEntry::Item { label, icon, danger, highlighted, disabled, selected, .. } => MenuEntry::Item { label, icon, shortcut: Some(s.into()), danger, highlighted, disabled, selected },
            o => o,
        }
    }
    pub fn danger(self) -> Self {
        match self {
            MenuEntry::Item { label, icon, shortcut, highlighted, disabled, selected, .. } => MenuEntry::Item { label, icon, shortcut, danger: true, highlighted, disabled, selected },
            o => o,
        }
    }
    pub fn highlighted(self) -> Self {
        match self {
            MenuEntry::Item { label, icon, shortcut, danger, disabled, selected, .. } => MenuEntry::Item { label, icon, shortcut, danger, highlighted: true, disabled, selected },
            o => o,
        }
    }
}

const MENU_ROW: &str = "relative flex cursor-default items-center gap-2 rounded-md px-2 py-1.5 text-base outline-hidden select-none focus:text-kumo-default focus-visible:ring-2 focus-visible:ring-kumo-brand data-highlighted:bg-kumo-tint data-disabled:pointer-events-none data-disabled:opacity-50";

pub fn menu_popup(entries: &[MenuEntry]) -> El {
    let mut p = div().attr("role", "menu").class("group/menu overflow-hidden bg-kumo-control text-kumo-default outline-hidden rounded-lg shadow-lg ring ring-kumo-line min-w-36 p-1.5 flex flex-col");
    for e in entries {
        p = p.child(match e {
            MenuEntry::Item { label, icon, shortcut, danger, highlighted, disabled, selected } => div()
                .attr("role", "menuitem")
                .class(MENU_ROW)
                .class_if(*danger, "text-kumo-danger data-highlighted:bg-kumo-danger/5 data-highlighted:text-kumo-danger")
                .state_if(*highlighted, States::HIGHLIGHTED)
                .state_if(*disabled, States::DISABLED)
                .child_opt(icon.clone().map(|i| span().class("inline-flex shrink-0 items-center").child(i.class("h-4 w-4"))))
                .child_opt(selected.then(|| span().class("inline-flex").child(crate::node::icon("check"))))
                .text(label.clone())
                .child_opt(shortcut.as_ref().map(|s| span().class("ml-auto text-xs opacity-60 pl-4").text(s.clone()))),
            MenuEntry::Checkbox { label, checked } => div()
                .attr("role", "menuitemcheckbox")
                .attr("aria-checked", if *checked { "true" } else { "false" })
                .class(MENU_ROW)
                .class("pl-8 transition-colors")
                .child_opt(checked.then(|| span().class("absolute left-2 flex h-3.5 w-3.5 items-center justify-center text-inherit").child(crate::node::icon("check").class("size-3.5"))))
                .text(label.clone()),
            MenuEntry::Label(t) => div().class("px-2 py-1.5 text-base font-semibold").text(t.clone()),
            MenuEntry::Separator => div().attr("role", "separator").class("-mx-1 my-1 h-px bg-kumo-hairline"),
            MenuEntry::Submenu(t) => div().attr("role", "menuitem").attr("aria-haspopup", "menu").class(MENU_ROW).text(t.clone()).child(crate::node::icon("caret-right").class("ml-auto h-4 w-4")),
        });
    }
    p
}

#[derive(Clone, Debug)]
pub struct DropdownMenu {
    pub trigger: Button,
    pub entries: Vec<MenuEntry>,
    pub open: bool,
}

impl DropdownMenu {
    pub fn new(trigger: Button, entries: Vec<MenuEntry>) -> Self {
        DropdownMenu { trigger, entries, open: true }
    }
    pub fn open(mut self, o: bool) -> Self {
        self.open = o;
        self
    }
}

impl Component for DropdownMenu {
    fn render(&self) -> Node {
        let trig = self.trigger.clone().state(if self.open { States::OPEN } else { States::NONE });
        let trig = match trig.render() {
            Node::El(e) => Node::El(e.attr("aria-haspopup", "menu").attr("aria-expanded", if self.open { "true" } else { "false" })),
            n => n,
        };
        if self.open {
            return div().class("inline-flex flex-col items-end gap-2").child(trig).child(menu_popup(&self.entries)).into();
        }
        anchored(trig, menu_popup(&self.entries), false, "kumo-menu", false)
    }
}

// ------------------------------------------------------------------ Select

#[derive(Clone, Debug, Default)]
pub struct Select {
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub options: Vec<String>,
    pub value: Option<String>,
    pub size: Size,
    pub open: bool,
    pub disabled: bool,
    pub width: Option<String>,
}

impl Select {
    pub fn new(options: &[&str]) -> Self {
        Select { options: options.iter().map(|s| s.to_string()).collect(), ..Default::default() }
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
    pub fn open(mut self, o: bool) -> Self {
        self.open = o;
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
    pub fn width(mut self, c: &str) -> Self {
        self.width = Some(c.into());
        self
    }
}

impl Component for Select {
    fn render(&self) -> Node {
        let shown = self.value.clone().or_else(|| self.placeholder.clone()).unwrap_or_default();
        let placeholder = self.value.is_none();
        let trigger = el("button")
            .attr("type", "button")
            .attr("role", "combobox")
            .attr("aria-haspopup", "listbox")
            .attr("aria-expanded", if self.open { "true" } else { "false" })
            .attr("data-kumo-component", "Select")
            .class(button_classes(ButtonVariant::Secondary, self.size, ButtonShape::Base))
            .class("bg-kumo-control disabled:bg-kumo-control/50 data-[state=open]:bg-kumo-control justify-between font-normal")
            .class(self.width.clone().unwrap_or_else(|| "w-48".into()))
            .state_if(self.open, States::OPEN)
            .state_if(self.disabled, States::DISABLED)
            .child(span().class("min-w-0 truncate data-[placeholder]:text-kumo-placeholder").state_if(placeholder, States::PLACEHOLDER).text(shown))
            .child(span().class("flex shrink-0 items-center text-kumo-subtle").child(icon("caret-up-down").class("size-4")));
        let mut list = div().attr("role", "listbox").class("flex flex-col max-h-[var(--available-height)] bg-kumo-base text-kumo-default rounded-lg shadow-lg ring ring-kumo-line py-1.5 w-48");
        for o in &self.options {
            let sel = self.value.as_deref() == Some(o.as_str());
            list = list.child(
                div()
                    .attr("role", "option")
                    .attr("aria-selected", if sel { "true" } else { "false" })
                    .class("group mx-1.5 flex cursor-pointer items-center justify-between gap-2 rounded px-2 py-1.5 text-base outline-none data-highlighted:bg-kumo-tint data-[disabled]:pointer-events-none data-[disabled]:cursor-not-allowed data-[disabled]:opacity-50")
                    .state_if(sel, States::HIGHLIGHTED)
                    .child(span().text(o.clone()))
                    .child_opt(sel.then(|| icon("check").class("size-4"))),
            );
        }
        let control: Node = if self.open {
            div().class("inline-flex flex-col gap-2").child(trigger).child(list).into()
        } else {
            trigger.into()
        };
        match &self.label {
            Some(l) => div().class("grid gap-2").child(el("label").class("m-0 text-base font-medium text-kumo-default select-none").text(l.clone())).child(control).into(),
            None => control,
        }
    }
}

// ------------------------------------------------------------------ Toast

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ToastVariant {
    #[default]
    Default,
    Success,
    Error,
    Warning,
    Info,
}

impl ToastVariant {
    pub const ALL: [ToastVariant; 5] = [Self::Default, Self::Success, Self::Error, Self::Warning, Self::Info];
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Success => "success",
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Toast {
    pub title: String,
    pub description: Option<String>,
    pub variant: ToastVariant,
}

impl Toast {
    pub fn new(title: impl Into<String>) -> Self {
        Toast { title: title.into(), ..Default::default() }
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn variant(mut self, v: ToastVariant) -> Self {
        self.variant = v;
        self
    }
}

impl Component for Toast {
    fn render(&self) -> Node {
        let (v, accent, ic) = match self.variant {
            ToastVariant::Default => ("border border-kumo-fill bg-kumo-base", "text-kumo-default", None),
            ToastVariant::Success => ("ring-[0.3px] ring-kumo-success bg-kumo-base", "text-kumo-success", Some("check-circle")),
            ToastVariant::Error => ("ring-[0.3px] ring-kumo-danger bg-kumo-base", "text-kumo-danger", Some("warning-circle")),
            ToastVariant::Warning => ("ring-[0.3px] ring-kumo-warning bg-kumo-base", "text-kumo-warning", Some("warning")),
            ToastVariant::Info => ("ring-[0.3px] ring-kumo-info bg-kumo-control", "text-kumo-info", Some("info")),
        };
        let accent_or = |base: &str| if self.variant == ToastVariant::Default { base.to_string() } else { accent.to_string() };
        div()
            .attr("role", "status")
            .attr("data-kumo-component", "Toast")
            .class("relative w-[340px] rounded-xl ring ring-kumo-line bg-clip-padding px-4 py-3 shadow-lg")
            .class(v)
            .child(
                div()
                    .class("isolate flex flex-col gap-1 pe-6")
                    .child(
                        div()
                            .class("flex items-start gap-2")
                            .child_opt(ic.map(|i| icon(i).fill().class(&format!("-ms-0.5 mt-1 h-4 w-4 shrink-0 {accent}"))))
                            .child(
                                div()
                                    .class("flex flex-col gap-1 overflow-hidden")
                                    .child(div().class("text-lg font-semibold").class(accent_or("text-kumo-default")).text(self.title.clone()))
                                    .child_opt(self.description.as_ref().map(|d| div().class("text-base").class(accent_or("text-kumo-subtle")).text(d.clone()))),
                            ),
                    ),
            )
            .child(el("button").attr("type", "button").attr("aria-label", "Close").class("absolute top-2 end-2 right-2 size-5 rounded text-kumo-subtle hover:bg-current/15 flex items-center justify-center").child(icon("x").class("h-3 w-3")))
            .into()
    }
}

// ------------------------------------------------------------------ Toasty

/// Kumo `Toasty`: the toast viewport. Collapsed, older toasts peek out behind
/// the newest one; expanded, they stack with a gap. In an app the viewport is
/// `fixed` at the bottom end; [`Toasty::fixed`] keeps that positioning.
#[derive(Clone, Debug, Default)]
pub struct Toasty {
    /// Oldest first; the last toast is in front.
    pub toasts: Vec<Toast>,
    pub expanded: bool,
    pub fixed: bool,
}

impl Toasty {
    pub fn new(toasts: Vec<Toast>) -> Self {
        Toasty { toasts, ..Default::default() }
    }
    pub fn expanded(mut self) -> Self {
        self.expanded = true;
        self
    }
    /// Position the viewport like Kumo does in a page (`fixed bottom-4 end-4`).
    pub fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }
}

impl Component for Toasty {
    fn render(&self) -> Node {
        let mut vp = div()
            .attr("role", "region")
            .attr("aria-label", "Notifications")
            .attr("data-kumo-component", "Toasty")
            .class(if self.fixed { "fixed top-auto end-4 bottom-4 z-1 mx-auto flex w-[calc(100%-2rem)] sm:end-8 sm:bottom-8 sm:w-[340px]" } else { "relative flex w-[340px]" });
        let n = self.toasts.len();
        if self.expanded {
            vp = vp.child(div().class("flex w-full flex-col gap-2").children(self.toasts.iter().map(|t| t.render())));
        } else {
            // Up to two toasts peek out above the front one, narrower and faded.
            let behind = n.saturating_sub(1).min(2);
            let mut stack = div().class("relative w-full").class(["pt-0", "pt-2", "pt-4"][behind]);
            for k in (0..behind).rev() {
                let inset = (k + 1) as f32 * 8.0;
                stack = stack.child(
                    div()
                        .attr("aria-hidden", "true")
                        .attr("data-behind", "")
                        .class("absolute h-12 rounded-xl ring ring-kumo-line bg-kumo-base shadow-lg overflow-hidden")
                        .style("left", format!("{inset}px"))
                        .style("width", format!("{}px", 340.0 - 2.0 * inset))
                        .style("top", format!("{}px", (behind - 1 - k) as f32 * 8.0))
                        .child(div().class("absolute inset-0 rounded-xl bg-kumo-base/90")),
                );
            }
            if let Some(front) = self.toasts.last() {
                stack = stack.child(div().class("relative").child(front.render()));
            }
            vp = vp.child(stack);
        }
        vp.into()
    }
}
