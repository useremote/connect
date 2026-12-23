//! Action components: Button, LinkButton, RefreshButton, ButtonGroup.
//! Class strings are copied from `@cloudflare/kumo` 2.22.0.

use super::{Loader, Size};
use crate::node::{el, icon, span, Component, El, Icon, Node, States};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Ghost,
    Destructive,
    SecondaryDestructive,
    Outline,
}

impl ButtonVariant {
    pub const ALL: [ButtonVariant; 6] = [Self::Primary, Self::Secondary, Self::Ghost, Self::Destructive, Self::SecondaryDestructive, Self::Outline];
    pub fn name(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Ghost => "ghost",
            Self::Destructive => "destructive",
            Self::SecondaryDestructive => "secondary-destructive",
            Self::Outline => "outline",
        }
    }
    fn classes(self) -> &'static str {
        match self {
            Self::Primary | Self::Destructive => "relative overflow-hidden bg-(--kumo-button-emphasis-bg) !text-white ring ring-(--kumo-button-emphasis-ring) focus:ring-(--kumo-button-emphasis-ring) focus-visible:ring-(--kumo-button-emphasis-ring) active:ring-(--kumo-button-emphasis-ring) disabled:opacity-50",
            Self::Secondary => "bg-kumo-base !text-kumo-default ring not-disabled:hover:bg-kumo-tint disabled:bg-kumo-base/50 disabled:!text-kumo-default/70 ring-kumo-line data-[state=open]:bg-kumo-base",
            Self::Ghost => "text-kumo-default hover:bg-kumo-tint shadow-none",
            Self::SecondaryDestructive => "bg-kumo-base !text-kumo-danger ring not-disabled:hover:!text-kumo-danger not-disabled:hover:ring-kumo-danger/30 disabled:bg-kumo-base/50 disabled:!text-kumo-danger/70 ring-kumo-line data-[state=open]:bg-kumo-base",
            Self::Outline => "bg-transparent text-kumo-default ring ring-kumo-line transition-colors not-disabled:hover:text-kumo-strong not-disabled:hover:ring-kumo-focus/25",
        }
    }
    fn emphasis_token(self) -> Option<&'static str> {
        match self {
            Self::Primary => Some("var(--color-kumo-brand)"),
            Self::Destructive => Some("var(--color-kumo-danger)"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonShape {
    #[default]
    Base,
    Square,
    Circle,
}

fn size_classes(s: Size) -> &'static str {
    match s {
        Size::Xs => "h-5 gap-1 rounded-sm px-1.5 text-xs",
        Size::Sm => "h-6.5 gap-1 rounded-md px-2 text-xs",
        Size::Base => "h-9 gap-1.5 rounded-lg px-3 text-base leading-5",
        Size::Lg => "h-10 gap-2 rounded-lg px-4 text-base leading-5",
    }
}
fn compact_size(s: Size) -> &'static str {
    match s {
        Size::Xs => "size-3.5",
        Size::Sm => "size-6.5",
        Size::Base => "size-9",
        Size::Lg => "size-10",
    }
}
fn icon_leading_padding(s: Size) -> &'static str {
    match s {
        Size::Xs => "pl-1",
        Size::Sm => "pl-1.5",
        Size::Base => "pl-2.5",
        Size::Lg => "pl-3.5",
    }
}

/// `buttonVariants()` from Kumo.
pub fn button_classes(variant: ButtonVariant, size: Size, shape: ButtonShape) -> String {
    let compact = shape != ButtonShape::Base;
    let shape_c = match shape {
        ButtonShape::Base => "",
        ButtonShape::Square => "items-center justify-center p-0",
        ButtonShape::Circle => "items-center justify-center p-0 rounded-full",
    };
    [
        "group flex w-max shrink-0 items-center font-medium select-none",
        "border-0 shadow-xs",
        "focus:ring-kumo-focus/50 focus:outline-hidden focus-visible:ring-2 focus-visible:ring-kumo-brand",
        "cursor-pointer",
        "disabled:cursor-not-allowed disabled:text-kumo-subtle",
        size_classes(size),
        shape_c,
        if compact { compact_size(size) } else { "" },
        variant.classes(),
    ]
    .iter()
    .filter(|s| !s.is_empty())
    .cloned()
    .collect::<Vec<_>>()
    .join(" ")
}

/// Primary action trigger with variants, sizes, shapes, icons and loading state.
#[derive(Clone, Debug, Default)]
pub struct Button {
    pub label: Option<String>,
    pub variant: ButtonVariant,
    pub size: Size,
    pub shape: ButtonShape,
    pub icon: Option<Icon>,
    pub loading: bool,
    pub disabled: bool,
    pub states: States,
    pub aria_label: Option<String>,
    pub href: Option<String>,
    pub class: String,
    pub children: Vec<Node>,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Button { label: Some(label.into()), ..Default::default() }
    }
    /// Icon-only square button. `aria_label` names it for assistive tech.
    pub fn icon_only(name: &str, aria_label: &str) -> Self {
        Button { icon: Some(icon(name)), shape: ButtonShape::Square, aria_label: Some(aria_label.into()), ..Default::default() }
    }
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    pub fn shape(mut self, s: ButtonShape) -> Self {
        self.shape = s;
        self
    }
    pub fn icon(mut self, name: &str) -> Self {
        self.icon = Some(icon(name));
        self
    }
    pub fn icon_el(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    pub fn loading(mut self, l: bool) -> Self {
        self.loading = l;
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    pub fn state(mut self, s: States) -> Self {
        self.states |= s;
        self
    }
    pub fn aria_label(mut self, l: &str) -> Self {
        self.aria_label = Some(l.into());
        self
    }
    /// Render as an anchor (Kumo `LinkButton`).
    pub fn href(mut self, h: &str) -> Self {
        self.href = Some(h.into());
        self
    }
    pub fn class(mut self, c: &str) -> Self {
        self.class.push(' ');
        self.class.push_str(c);
        self
    }
    pub fn child(mut self, n: impl Into<Node>) -> Self {
        self.children.push(n.into());
        self
    }
}

impl Component for Button {
    fn render(&self) -> Node {
        let has_text = self.label.as_deref().is_some_and(|l| !l.is_empty()) || !self.children.is_empty();
        let icon_node: Option<Node> = if self.loading {
            Some(Loader::px(if self.size == Size::Lg { 16.0 } else { 14.0 }).render())
        } else {
            self.icon.clone().map(Node::Icon)
        };
        let is_link = self.href.is_some() && !self.disabled;
        let mut b = el(if is_link { "a" } else { "button" })
            .attr("data-kumo-component", if self.href.is_some() { "LinkButton" } else { "Button" })
            .class(button_classes(self.variant, self.size, self.shape))
            .class_if(self.shape == ButtonShape::Base && has_text && icon_node.is_some(), icon_leading_padding(self.size))
            .class_if(self.disabled, "cursor-not-allowed opacity-50")
            .class_if(is_link, "flex items-center no-underline! select-text")
            .class(&self.class)
            .state(self.states)
            .state_if(self.disabled || self.loading, States::DISABLED);
        if !is_link {
            b = b.attr("type", "button");
        } else {
            b = b.attr("href", self.href.clone().unwrap_or_default());
        }
        if self.loading {
            b = b.attr("aria-busy", "true");
        }
        if let Some(l) = &self.aria_label {
            b = b.attr("aria-label", l.clone());
        }
        if let Some(tok) = self.variant.emphasis_token() {
            b = b
                .var("--kumo-button-emphasis-ring", format!("color-mix(in oklch, {tok}, black 10%)"))
                .var("--kumo-button-emphasis-bg", format!("color-mix(in oklch, {tok}, white 30%)"))
                .var("--kumo-button-emphasis-gradient-start", format!("color-mix(in oklch, {tok}, white 15%)"))
                .var("--kumo-button-emphasis-gradient-end", tok);
        }
        let mut content: Vec<Node> = Vec::new();
        if let Some(i) = icon_node {
            content.push(i);
        }
        if let Some(l) = &self.label {
            if !l.is_empty() {
                content.push(span().class("contents").text(l.clone()).into());
            }
        }
        content.extend(self.children.iter().cloned());
        if self.variant.emphasis_token().is_some() {
            b = b
                .child(
                    span()
                        .attr("aria-hidden", "true")
                        .class("absolute inset-0 rounded-[inherit] bg-linear-to-b from-(--kumo-button-emphasis-gradient-start) to-(--kumo-button-emphasis-gradient-end) shadow-[inset_0_1px_0_0_var(--kumo-button-emphasis-bg)] group-hover:from-(--kumo-button-emphasis-bg)"),
                )
                .child(span().class("relative flex items-center gap-1.5").children(content));
        } else {
            b = b.children(content);
        }
        b.into()
    }
}

/// Square button with a rotating arrows icon for refresh actions.
pub struct RefreshButton {
    pub size: Size,
    pub loading: bool,
}

impl Component for RefreshButton {
    fn render(&self) -> Node {
        let sz = match self.size {
            Size::Sm => "size-4",
            Size::Lg => "size-5",
            _ => "size-4.5",
        };
        Button { shape: ButtonShape::Square, size: self.size, aria_label: Some("Refresh".into()), ..Default::default() }
            .child(icon("arrows-clockwise").class(sz))
            .render()
    }
}

/// Groups related buttons into one segmented control.
#[derive(Clone, Debug, Default)]
pub struct ButtonGroup {
    pub buttons: Vec<Button>,
}

impl ButtonGroup {
    pub fn new(buttons: Vec<Button>) -> Self {
        ButtonGroup { buttons }
    }
}

const BUTTON_GROUP_CLASSES: &str = "relative isolate inline-flex w-max flex-row [&>*]:relative [&>*:focus-visible]:z-10 [&>*:has(:focus-visible)]:z-10 [&>*>:is(button,a)]:shadow-none [&>:is(button,a)]:shadow-none [&>*:not(:first-child):is(button,a)]:rounded-s-none [&>*:is(button,a):has(~_:is(button,a))]:rounded-e-none [&>*:not(:first-child)>:is(button,a)]:rounded-s-none [&>*:not(:last-child)>:is(button,a)]:rounded-e-none";

impl Component for ButtonGroup {
    fn render(&self) -> Node {
        let n = self.buttons.len();
        let mut g: El = el("div").attr("role", "group").attr("data-kumo-component", "ButtonGroup").class(BUTTON_GROUP_CLASSES);
        for (i, b) in self.buttons.iter().enumerate() {
            // The group's child selectors, made explicit for the vector renderer.
            let mut b = b.clone();
            b.class.push_str(" relative shadow-none");
            if i > 0 {
                b.class.push_str(" rounded-s-none");
            }
            if i + 1 < n {
                b.class.push_str(" rounded-e-none");
            }
            g = g.child(b.render());
        }
        g.into()
    }
}
