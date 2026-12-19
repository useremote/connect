//! Display and feedback components. Class strings from `@cloudflare/kumo` 2.22.0.

use super::{Button, ButtonShape, ButtonVariant, Size};
use crate::node::{div, el, icon, span, Component, El, Icon, Node, States, Vector};

// ------------------------------------------------------------------ Badge

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BadgeVariant {
    #[default]
    Primary,
    Secondary,
    Error,
    Warning,
    Success,
    Destructive,
    Info,
    Beta,
    Outline,
    Red,
    Green,
    Neutral,
    Orange,
    Purple,
    Teal,
    TealSubtle,
    Blue,
}

impl BadgeVariant {
    pub const ALL: [BadgeVariant; 17] = [
        Self::Primary, Self::Secondary, Self::Error, Self::Warning, Self::Success, Self::Destructive, Self::Info, Self::Beta, Self::Outline,
        Self::Red, Self::Green, Self::Neutral, Self::Orange, Self::Purple, Self::Teal, Self::TealSubtle, Self::Blue,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Success => "success",
            Self::Destructive => "destructive",
            Self::Info => "info",
            Self::Beta => "beta",
            Self::Outline => "outline",
            Self::Red => "red",
            Self::Green => "green",
            Self::Neutral => "neutral",
            Self::Orange => "orange",
            Self::Purple => "purple",
            Self::Teal => "teal",
            Self::TealSubtle => "teal-subtle",
            Self::Blue => "blue",
        }
    }
    fn classes(self) -> &'static str {
        match self {
            Self::Primary => "bg-kumo-badge-inverted text-kumo-badge-inverted",
            Self::Secondary => "bg-kumo-badge-secondary text-kumo-badge-neutral-subtle",
            Self::Error => "bg-kumo-danger-tint text-kumo-danger",
            Self::Warning => "bg-kumo-warning-tint text-kumo-warning",
            Self::Success => "bg-kumo-success-tint text-kumo-success",
            Self::Destructive | Self::Red => "bg-kumo-badge-red text-white",
            Self::Info => "bg-kumo-info-tint text-kumo-info",
            Self::Beta => "border border-dashed border-kumo-brand bg-transparent text-kumo-link",
            Self::Outline => "border border-kumo-fill bg-kumo-base text-kumo-default",
            Self::Green => "bg-kumo-badge-green text-white",
            Self::Neutral => "bg-kumo-badge-neutral text-white",
            Self::Orange => "bg-kumo-badge-orange text-black",
            Self::Purple => "bg-kumo-badge-purple text-white",
            Self::Teal => "bg-kumo-badge-teal text-white",
            Self::TealSubtle => "bg-kumo-badge-teal-subtle text-kumo-badge-teal-subtle",
            Self::Blue => "bg-kumo-badge-blue text-white",
        }
    }
    fn dot(self) -> &'static str {
        match self {
            Self::Success | Self::Green => "bg-kumo-success",
            Self::Warning | Self::Orange => "bg-kumo-badge-orange",
            Self::Error | Self::Destructive | Self::Red => "bg-kumo-badge-red",
            _ => "bg-kumo-badge-neutral",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Badge {
    pub label: String,
    pub variant: BadgeVariant,
    pub dot: bool,
    pub icon: Option<Icon>,
}

impl Badge {
    pub fn new(label: impl Into<String>) -> Self {
        Badge { label: label.into(), ..Default::default() }
    }
    pub fn variant(mut self, v: BadgeVariant) -> Self {
        self.variant = v;
        self
    }
    /// The `dot` appearance: a status dot with neutral styling.
    pub fn dot(mut self) -> Self {
        self.dot = true;
        self
    }
    pub fn icon(mut self, name: &str) -> Self {
        self.icon = Some(icon(name));
        self
    }
}

const BADGE_BASE: &str = "inline-flex w-fit flex-none shrink-0 items-center justify-self-start gap-1 rounded-full px-2 py-0.5 text-xs/4 font-medium whitespace-nowrap [a:hover_&]:ring [a:hover_&]:ring-current";

impl Component for Badge {
    fn render(&self) -> Node {
        let mut b = span().attr("data-kumo-component", "Badge").class(BADGE_BASE);
        b = if self.dot { b.class("gap-1.5 bg-transparent text-kumo-default ring ring-kumo-hairline") } else { b.class(self.variant.classes()) };
        b = b.class_if(self.icon.is_some(), "pl-1.5");
        if self.dot {
            b = b.child(span().attr("aria-hidden", "true").class("size-1.75 shrink-0 rounded-full").class(self.variant.dot()));
        }
        if let Some(i) = &self.icon {
            b = b.child(span().attr("aria-hidden", "true").class("flex h-lh w-3 shrink-0 items-center justify-center [&>svg]:size-3").child(i.clone()));
        }
        b.text(self.label.clone()).into()
    }
}

// ------------------------------------------------------------------ Text

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextVariant {
    Heading,
    Heading1,
    Heading2,
    Heading3,
    #[default]
    Body,
    Secondary,
    Success,
    Error,
    Mono,
    MonoSecondary,
}

#[derive(Clone, Debug, Default)]
pub struct Text {
    pub text: String,
    pub variant: TextVariant,
    pub size: Size,
    pub bold: bool,
    pub truncate: bool,
    pub tag: Option<String>,
    pub class: String,
}

impl Text {
    pub fn new(t: impl Into<String>) -> Self {
        Text { text: t.into(), ..Default::default() }
    }
    pub fn variant(mut self, v: TextVariant) -> Self {
        self.variant = v;
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
    pub fn tag(mut self, t: &str) -> Self {
        self.tag = Some(t.into());
        self
    }
    pub fn class(mut self, c: &str) -> Self {
        self.class.push(' ');
        self.class.push_str(c);
        self
    }
}

fn text_size(s: Size) -> &'static str {
    match s {
        Size::Xs => "text-xs",
        Size::Sm => "text-sm",
        Size::Base => "text-base",
        Size::Lg => "text-lg",
    }
}

impl Component for Text {
    fn render(&self) -> Node {
        use TextVariant::*;
        let v = match self.variant {
            Heading | Heading3 => "text-lg font-semibold",
            Heading1 => "text-3xl font-semibold",
            Heading2 => "text-2xl font-semibold",
            Body => "text-kumo-default",
            Secondary => "text-kumo-subtle",
            Success => "text-kumo-link",
            Error => "text-kumo-danger",
            Mono => "font-mono",
            MonoSecondary => "font-mono text-kumo-subtle",
        };
        let size = match self.variant {
            Heading => {
                if self.size == Size::Lg {
                    "text-xl"
                } else {
                    ""
                }
            }
            Heading1 | Heading2 | Heading3 => "",
            Mono | MonoSecondary => {
                if self.size == Size::Lg {
                    "text-base"
                } else {
                    "text-sm"
                }
            }
            _ => text_size(self.size),
        };
        let is_copy = matches!(self.variant, Body | Secondary | Success | Error);
        let tag = self.tag.clone().unwrap_or_else(|| match self.variant {
            Mono | MonoSecondary | Heading | Heading1 | Heading2 | Heading3 => "span".into(),
            _ => "p".into(),
        });
        el(&tag)
            .class("text-kumo-default")
            .class(v)
            .class(size)
            .class_if(is_copy && self.bold, "font-medium")
            .class_if(self.truncate, "min-w-0 truncate")
            .class(&self.class)
            .text(self.text.clone())
            .into()
    }
}

// ------------------------------------------------------------------ Loader

/// Animated circular spinner. The SVG keeps Kumo's SMIL animation.
#[derive(Clone, Copy, Debug)]
pub struct Loader {
    pub size: f32,
}

impl Loader {
    pub fn new() -> Self {
        Loader { size: 24.0 }
    }
    pub fn size(s: Size) -> Self {
        Loader { size: match s {
            Size::Xs | Size::Sm => 16.0,
            Size::Base => 24.0,
            Size::Lg => 32.0,
        } }
    }
    pub fn px(px: f32) -> Self {
        Loader { size: px }
    }
}

impl Default for Loader {
    fn default() -> Self {
        Self::new()
    }
}

impl Component for Loader {
    fn render(&self) -> Node {
        let body = concat!(
            r#"<g stroke="currentColor"><circle cx="12" cy="12" r="9.5" fill="none" stroke-width="2" stroke-linecap="round" stroke-dasharray="42 150" stroke-dashoffset="-16">"#,
            r#"<animateTransform attributeName="transform" type="rotate" from="0 12 12" to="360 12 12" dur="2s" repeatCount="indefinite"/>"#,
            r#"<animate attributeName="stroke-dasharray" values="0 150;42 150;42 150" keyTimes="0;0.5;1" dur="1.5s" repeatCount="indefinite"/>"#,
            r#"<animate attributeName="stroke-dashoffset" values="0;-16;-59" keyTimes="0;0.5;1" dur="1.5s" repeatCount="indefinite"/></circle>"#,
            r#"<circle cx="12" cy="12" r="9.5" fill="none" opacity=".1" stroke-width="2" stroke-linecap="round"/></g>"#
        );
        Node::Vector(Vector { width: self.size, height: self.size, view_box: (0.0, 0.0, 24.0, 24.0), body: body.into(), class: String::new() })
    }
}

// ------------------------------------------------------------------ Banner

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BannerVariant {
    #[default]
    Default,
    Alert,
    Error,
    Secondary,
}

#[derive(Clone, Debug, Default)]
pub struct Banner {
    pub title: Option<String>,
    pub description: Option<String>,
    pub variant: BannerVariant,
    pub size: Size,
    pub icon: Option<Icon>,
    pub action: Option<Button>,
}

impl Banner {
    pub fn new(title: impl Into<String>) -> Self {
        Banner { title: Some(title.into()), ..Default::default() }
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn variant(mut self, v: BannerVariant) -> Self {
        self.variant = v;
        self
    }
    pub fn small(mut self) -> Self {
        self.size = Size::Sm;
        self
    }
    pub fn icon(mut self, name: &str) -> Self {
        self.icon = Some(icon(name).fill());
        self
    }
    pub fn action(mut self, label: &str) -> Self {
        self.action = Some(Button::new(label));
        self
    }
}

impl Component for Banner {
    fn render(&self) -> Node {
        let (v, icon_c, accent) = match self.variant {
            BannerVariant::Default => ("bg-kumo-info-tint text-kumo-info", "fill-kumo-info", "var(--color-kumo-info)"),
            BannerVariant::Alert => ("bg-kumo-warning-tint text-kumo-warning", "fill-kumo-warning", "var(--color-kumo-warning)"),
            BannerVariant::Error => ("bg-kumo-danger-tint text-kumo-danger", "fill-kumo-danger", "var(--color-kumo-danger)"),
            BannerVariant::Secondary => ("bg-kumo-contrast/5 text-kumo-default/70", "fill-kumo-interact", "var(--color-kumo-focus)"),
        };
        let compact = self.size == Size::Sm;
        let (size_c, row, icon_h, act) = if compact {
            ("items-center gap-2 rounded-md px-3 py-2 text-sm", "gap-2", "h-[1.25em]", Size::Xs)
        } else {
            ("items-start gap-3 rounded-lg px-4 py-3 text-base", "gap-3", "h-[1.375em]", Size::Sm)
        };
        let mut root = div().attr("data-kumo-component", "Banner").attr("role", "status").class("flex w-full").class(v).class(size_c);
        if let Some(i) = &self.icon {
            root = root.child(span().class("flex shrink-0 items-center").class(icon_h).class(icon_c).child(i.clone().class("size-[1.15em]")));
        }
        let text = if compact {
            div()
                .class("flex min-w-0 flex-wrap items-baseline gap-x-1.5")
                .child_opt(self.title.as_ref().map(|t| span().class("leading-snug font-medium").text(t.clone())))
                .child_opt(self.description.as_ref().map(|d| span().class("text-sm leading-snug").text(d.clone())))
        } else {
            div()
                .class("flex flex-col gap-0.5")
                .child_opt(self.title.as_ref().map(|t| el("p").class("leading-snug font-medium").text(t.clone())))
                .child_opt(self.description.as_ref().map(|d| div().class("text-sm leading-snug").child(el("p").text(d.clone()))))
        };
        let mut row_el = div().class("flex min-w-0 flex-1 items-center justify-between").class(row).class_if(self.title.is_none(), "pt-px").child(text);
        if let Some(a) = &self.action {
            let btn = a
                .clone()
                .variant(ButtonVariant::Primary)
                .size(act)
                .render();
            // Banner actions take the banner's accent as their emphasis color.
            let btn = match btn {
                Node::El(mut e) => {
                    e.vars.retain(|(k, _)| !k.starts_with("kumo-button-emphasis"));
                    e = e
                        .var("--kumo-button-emphasis-ring", format!("color-mix(in oklch, {accent}, black 10%)"))
                        .var("--kumo-button-emphasis-bg", format!("color-mix(in oklch, {accent}, white 30%)"))
                        .var("--kumo-button-emphasis-gradient-start", format!("color-mix(in oklch, {accent}, white 15%)"))
                        .var("--kumo-button-emphasis-gradient-end", accent);
                    Node::El(e)
                }
                n => n,
            };
            row_el = row_el.child(div().class("flex shrink-0 items-center gap-2").child(btn));
        }
        root.child(row_el).into()
    }
}

// ------------------------------------------------------------------ LayerCard / Surface

/// Card surface. With `primary`/`secondary` sections it renders Kumo's layered card.
#[derive(Clone, Debug, Default)]
pub struct LayerCard {
    pub secondary: Option<Vec<Node>>,
    pub primary: Option<Vec<Node>>,
    pub children: Vec<Node>,
    pub class: String,
}

impl LayerCard {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn child(mut self, n: impl Into<Node>) -> Self {
        self.children.push(n.into());
        self
    }
    pub fn secondary(mut self, n: impl Into<Node>) -> Self {
        self.secondary.get_or_insert_with(Vec::new).push(n.into());
        self
    }
    pub fn primary(mut self, n: impl Into<Node>) -> Self {
        self.primary.get_or_insert_with(Vec::new).push(n.into());
        self
    }
    pub fn class(mut self, c: &str) -> Self {
        self.class.push(' ');
        self.class.push_str(c);
        self
    }
}

impl Component for LayerCard {
    fn render(&self) -> Node {
        if self.secondary.is_some() || self.primary.is_some() {
            let mut root = div().attr("data-kumo-component", "LayerCard").class("flex w-full flex-col overflow-hidden rounded-lg bg-kumo-elevated text-base ring ring-kumo-hairline").class(&self.class);
            if let Some(s) = &self.secondary {
                root = root.child(div().class("-my-2 flex shrink-0 items-center gap-2 bg-kumo-elevated p-4 text-base font-medium text-kumo-subtle").children(s.clone()));
            }
            if let Some(p) = &self.primary {
                root = root.child(div().class("relative flex shrink-0 flex-col gap-2 overflow-hidden rounded-lg bg-kumo-base p-4 pr-3 text-inherit no-underline ring ring-kumo-fill").children(p.clone()));
            }
            return root.into();
        }
        div().attr("data-kumo-component", "LayerCard").class("overflow-hidden rounded-lg bg-kumo-base shadow-xs ring ring-kumo-line").class(&self.class).children(self.children.clone()).into()
    }
}

/// Deprecated in Kumo; a LayerCard with square corners and visible overflow.
#[derive(Clone, Debug, Default)]
pub struct Surface {
    pub children: Vec<Node>,
    pub class: String,
}

impl Surface {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn child(mut self, n: impl Into<Node>) -> Self {
        self.children.push(n.into());
        self
    }
    pub fn class(mut self, c: &str) -> Self {
        self.class.push(' ');
        self.class.push_str(c);
        self
    }
}

impl Component for Surface {
    fn render(&self) -> Node {
        div()
            .attr("data-kumo-component", "LayerCard")
            .attr("data-surface-color", "primary")
            .class("overflow-hidden rounded-lg bg-kumo-base shadow-xs ring ring-kumo-line overflow-visible rounded-none")
            .class(&self.class)
            .children(self.children.clone())
            .into()
    }
}

// ------------------------------------------------------------------ Meter

#[derive(Clone, Debug)]
pub struct Meter {
    pub label: String,
    pub value: f32,
    pub max: f32,
    pub custom_value: Option<String>,
    pub show_value: bool,
}

impl Meter {
    pub fn new(label: impl Into<String>, value: f32) -> Self {
        Meter { label: label.into(), value, max: 100.0, custom_value: None, show_value: true }
    }
    pub fn max(mut self, m: f32) -> Self {
        self.max = m;
        self
    }
    pub fn custom_value(mut self, v: impl Into<String>) -> Self {
        self.custom_value = Some(v.into());
        self
    }
}

impl Component for Meter {
    fn render(&self) -> Node {
        let pct = (self.value / self.max * 100.0).clamp(0.0, 100.0);
        let value_text = self.custom_value.clone().unwrap_or_else(|| format!("{}%", pct.round()));
        div()
            .attr("data-kumo-component", "Meter")
            .attr("role", "meter")
            .attr("aria-valuenow", format!("{}", self.value))
            .attr("aria-valuemax", format!("{}", self.max))
            .attr("aria-label", self.label.clone())
            .class("flex w-full flex-col gap-2")
            .child(
                div()
                    .class("flex items-center justify-between gap-4")
                    .child(span().class("text-xs text-kumo-subtle").text(self.label.clone()))
                    .child_opt((self.show_value || self.custom_value.is_some()).then(|| span().class("text-sm font-medium text-kumo-default tabular-nums").text(value_text))),
            )
            .child(
                div().class("relative h-2 w-full overflow-hidden rounded-full bg-kumo-fill").child(
                    div()
                        .class("absolute inset-y-0 left-0 rounded-full bg-linear-to-r from-kumo-brand via-kumo-brand to-kumo-brand transition-[width] duration-300 ease-out")
                        .style("width", format!("{pct}%")),
                ),
            )
            .into()
    }
}

// ------------------------------------------------------------------ Empty

#[derive(Clone, Debug, Default)]
pub struct Empty {
    pub icon: Option<Icon>,
    pub title: String,
    pub description: Option<String>,
    pub command_line: Option<String>,
    pub size: Size,
    pub contents: Vec<Node>,
}

impl Empty {
    pub fn new(title: impl Into<String>) -> Self {
        Empty { title: title.into(), ..Default::default() }
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    pub fn icon(mut self, name: &str) -> Self {
        self.icon = Some(icon(name).class("size-10 text-kumo-subtle"));
        self
    }
    pub fn command_line(mut self, c: impl Into<String>) -> Self {
        self.command_line = Some(c.into());
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    pub fn content(mut self, n: impl Into<Node>) -> Self {
        self.contents.push(n.into());
        self
    }
}

impl Component for Empty {
    fn render(&self) -> Node {
        let size = match self.size {
            Size::Xs | Size::Sm => "px-6 py-8 gap-4",
            Size::Base => "px-10 py-16 gap-6",
            Size::Lg => "px-12 py-20 gap-8",
        };
        let title: Node = if self.description.is_some() {
            Text::new(&self.title).variant(TextVariant::Heading).size(Size::Lg).tag("h2").render()
        } else {
            Text::new(&self.title).variant(TextVariant::Secondary).tag("h2").render()
        };
        let mut root = div()
            .attr("data-kumo-component", "Empty")
            .class("flex w-full flex-col items-center rounded-xl border border-kumo-fill bg-kumo-control text-kumo-default")
            .class(size)
            .child_opt(self.icon.clone())
            .child(
                div()
                    .class("flex flex-col items-center gap-2.5")
                    .child(title)
                    .child_opt(self.description.as_ref().map(|d| Text::new(d).variant(TextVariant::Secondary).class("max-w-140 text-center text-balance leading-normal").render())),
            );
        if let Some(cmd) = &self.command_line {
            root = root.child(
                div()
                    .class("relative inline-flex h-10 max-w-8/10 transform-gpu items-center gap-2 rounded-lg border border-white bg-kumo-overlay pr-2 pl-3 font-mono shadow-xs ring ring-kumo-line")
                    .child(span().class("inline-flex min-w-0 items-baseline gap-2").child(span().class("text-kumo-subtle select-none").text("$")).child(span().class("no-scrollbar overflow-scroll text-base whitespace-nowrap").text(cmd.clone())))
                    .child(Button { variant: ButtonVariant::Ghost, size: Size::Sm, shape: ButtonShape::Square, aria_label: Some("Copy command".into()), class: " text-kumo-subtle".into(), ..Default::default() }.child(icon("copy").class("size-4")).render()),
            );
        }
        root.children(self.contents.clone()).into()
    }
}

// ------------------------------------------------------------------ Code

/// Plain code text (`Code`), and a bordered block (`Code::block`).
#[derive(Clone, Debug, Default)]
pub struct Code {
    pub code: String,
    pub block: bool,
}

impl Code {
    pub fn new(code: impl Into<String>) -> Self {
        Code { code: code.into(), block: false }
    }
    pub fn block(code: impl Into<String>) -> Self {
        Code { code: code.into(), block: true }
    }
}

impl Component for Code {
    fn render(&self) -> Node {
        let pre = el("pre").class("m-0 w-auto rounded-none border-none bg-transparent p-0 font-mono text-sm leading-[20px] text-kumo-subtle whitespace-pre").text(self.code.clone());
        if self.block {
            div().class("min-w-0 rounded-md border border-kumo-fill bg-kumo-base [&>pre]:p-2.5!").child(pre.class("p-2.5!")).into()
        } else {
            pre.into()
        }
    }
}

// ------------------------------------------------------------------ Link

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LinkVariant {
    #[default]
    Inline,
    Current,
    Plain,
}

#[derive(Clone, Debug, Default)]
pub struct Link {
    pub text: String,
    pub href: String,
    pub variant: LinkVariant,
    pub external: bool,
}

impl Link {
    pub fn new(text: impl Into<String>, href: impl Into<String>) -> Self {
        Link { text: text.into(), href: href.into(), ..Default::default() }
    }
    pub fn variant(mut self, v: LinkVariant) -> Self {
        self.variant = v;
        self
    }
    pub fn external(mut self) -> Self {
        self.external = true;
        self
    }
}

impl Component for Link {
    fn render(&self) -> Node {
        let v = match self.variant {
            LinkVariant::Inline => "text-kumo-link underline underline-offset-[0.15em] decoration-[0.0625em] link-current transition-colors",
            LinkVariant::Current => "text-current underline underline-offset-[0.15em] decoration-[0.0625em] link-current transition-colors",
            LinkVariant::Plain => "text-kumo-link hover:text-kumo-link/70 transition-colors",
        };
        let mut a = el("a").attr("data-kumo-component", "Link").attr("href", self.href.clone()).class(v).class("group/link inline-flex items-center gap-[0.1875em]").text(self.text.clone());
        if self.external {
            a = a.attr("target", "_blank").attr("rel", "noopener noreferrer").child(Vector {
                width: 14.0,
                height: 14.0,
                view_box: (0.0, 0.0, 24.0, 24.0),
                body: r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 4H8.8C7.12 4 6.28 4 5.64 4.33C5.07 4.61 4.61 5.07 4.33 5.64C4 6.28 4 7.12 4 8.8V15.2C4 16.88 4 17.72 4.33 18.36C4.61 18.93 5.07 19.39 5.64 19.67C6.28 20 7.12 20 8.8 20H15.2C16.88 20 17.72 20 18.36 19.67C18.93 19.39 19.39 18.93 19.67 18.36C20 17.72 20 16.88 20 15.2V15"/><path d="M14 4H20M20 4V10M20 4L11 13"/></g>"#.into(),
                class: "size-[1em]".into(),
            });
        }
        a.into()
    }
}

// ------------------------------------------------------------------ Collapsible

#[derive(Clone, Debug, Default)]
pub struct Collapsible {
    pub title: String,
    pub open: bool,
    pub children: Vec<Node>,
}

impl Collapsible {
    pub fn new(title: impl Into<String>) -> Self {
        Collapsible { title: title.into(), ..Default::default() }
    }
    pub fn open(mut self, o: bool) -> Self {
        self.open = o;
        self
    }
    pub fn child(mut self, n: impl Into<Node>) -> Self {
        self.children.push(n.into());
        self
    }
}

impl Component for Collapsible {
    fn render(&self) -> Node {
        let trigger = el("button")
            .attr("type", "button")
            .attr("data-kumo-component", "Collapsible")
            .attr("data-kumo-part", "default-trigger")
            .attr("aria-expanded", if self.open { "true" } else { "false" })
            .class("m-0 border-none bg-transparent p-0 shadow-none flex cursor-pointer items-center gap-1 text-base font-medium text-kumo-default select-none")
            .state_if(self.open, States::OPEN)
            .child(span().text(self.title.clone()))
            .child(span().class("inline-grid w-4 shrink-0 place-items-center").child(El::new("span").class("flex").class_if(self.open, "rotate-180").child(icon("caret-down").bold().class("block size-3"))));
        let mut root = div().attr("data-kumo-component", "Collapsible").state_if(self.open, States::OPEN).child(trigger);
        if self.open {
            root = root.child(div().class("overflow-hidden").child(div().class("my-2 flex flex-col gap-4 space-y-4 border-l-2 border-kumo-fill py-1 pr-1 pl-4").children(self.children.clone())));
        }
        root.into()
    }
}
