//! Navigation components: Tabs, Breadcrumbs, Pagination, MenuBar, Toolbar,
//! TableOfContents, Sidebar. Class strings from `@cloudflare/kumo` 2.22.0.

use super::{button_classes, input_classes, Button, ButtonShape, ButtonVariant, Size};
use crate::node::{div, el, icon, span, Component, El, Icon, Node, States, Vector};

// ------------------------------------------------------------------ Tabs

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TabsVariant {
    #[default]
    Segmented,
    Underline,
}

#[derive(Clone, Debug, Default)]
pub struct Tabs {
    pub tabs: Vec<String>,
    pub selected: usize,
    pub variant: TabsVariant,
    pub small: bool,
}

impl Tabs {
    pub fn new(tabs: &[&str]) -> Self {
        Tabs { tabs: tabs.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }
    pub fn selected(mut self, i: usize) -> Self {
        self.selected = i;
        self
    }
    pub fn variant(mut self, v: TabsVariant) -> Self {
        self.variant = v;
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
}

impl Component for Tabs {
    fn render(&self) -> Node {
        let seg = self.variant == TabsVariant::Segmented;
        let sm = self.small;
        let mut list = div()
            .attr("role", "tablist")
            .class("kumo-tabs-list relative flex min-w-0 shrink items-stretch overflow-visible")
            .class_if(seg, if sm { "h-5.5 rounded" } else { "h-8 rounded-md" })
            .class_if(!seg, "gap-4 border-b border-kumo-hairline pb-2")
            .class_if(!seg, if sm { "h-6.5" } else { "h-7.5" });
        for (i, t) in self.tabs.iter().enumerate() {
            let on = i == self.selected;
            // The sliding indicator is a separate layer in Kumo; it is drawn on the active tab here.
            let indicator = if seg { format!("bg-kumo-base shadow-sm ring ring-kumo-line {}", if sm { "rounded" } else { "rounded-md" }) } else { String::new() };
            let mut tab = el("button")
                .attr("type", "button")
                .attr("role", "tab")
                .attr("aria-selected", if on { "true" } else { "false" })
                .class("relative z-2 flex items-center rounded bg-transparent whitespace-nowrap focus:ring-kumo-focus/50 focus:outline-hidden focus-visible:ring-2 focus-visible:ring-kumo-brand cursor-pointer data-disabled:cursor-not-allowed data-disabled:opacity-50")
                .class(if sm { "text-xs" } else { "text-base" })
                .class_if(seg, "text-kumo-subtle hover:not-data-disabled:text-kumo-default focus-visible:ring-inset aria-selected:text-kumo-default")
                .class_if(seg, if sm { "rounded px-2" } else { "rounded-md px-2.5" })
                .class_if(!seg, "text-kumo-subtle hover:not-data-disabled:bg-kumo-tint hover:not-data-disabled:text-kumo-default aria-selected:font-medium aria-selected:text-kumo-default aria-selected:hover:not-data-disabled:bg-kumo-tint")
                .class_if(!seg, if sm { "px-1.5 py-2.5" } else { "px-2 py-3" })
                .class_if(on && seg, &indicator)
                .attr("data-kumo-on", indicator.clone())
                .state_if(on, States::SELECTED)
                .text(t.clone());
            if on && !seg {
                tab = tab.child(span().attr("aria-hidden", "true").class("absolute left-0 right-0 -bottom-2 z-1 h-0.5 bg-kumo-brand"));
            }
            list = list.child(tab);
        }
        div()
            .attr("data-kumo-component", "Tabs")
            .class("relative isolate min-w-0 font-medium inline-flex")
            .class_if(seg, if sm { "h-5.5 rounded ring ring-kumo-hairline/70 bg-kumo-recessed" } else { "h-8 rounded-md ring ring-kumo-hairline/70 bg-kumo-recessed" })
            .child(list)
            .into()
    }
}

// ------------------------------------------------------------------ Breadcrumbs

#[derive(Clone, Debug, Default)]
pub struct Breadcrumbs {
    pub links: Vec<(String, Option<Icon>)>,
    pub current: String,
    pub small: bool,
}

impl Breadcrumbs {
    pub fn new(links: &[&str], current: &str) -> Self {
        Breadcrumbs { links: links.iter().map(|s| (s.to_string(), None)).collect(), current: current.into(), small: false }
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
}

fn breadcrumb_separator() -> El {
    span().attr("aria-hidden", "true").class("flex shrink-0 items-center text-kumo-inactive").child(Vector {
        width: 16.0,
        height: 16.0,
        view_box: (0.0, 0.0, 16.0, 16.0),
        body: r#"<path d="M6 3.5 10.5 8 6 12.5" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>"#.into(),
        class: String::new(),
    })
}

impl Component for Breadcrumbs {
    fn render(&self) -> Node {
        let mut nav = el("nav").attr("aria-label", "Breadcrumb").attr("data-kumo-component", "Breadcrumbs").class("group me-4 flex min-w-0 grow items-center overflow-hidden whitespace-nowrap").class(if self.small { "text-sm h-10 gap-0.5" } else { "text-base h-12 gap-1" });
        for (l, ic) in &self.links {
            nav = nav
                .child(el("a").attr("href", "#").class("flex shrink-0 items-center gap-1 whitespace-nowrap text-kumo-subtle no-underline").child_opt(ic.clone().map(|i| span().class("flex shrink-0 items-center").child(i))).child(span().text(l.clone())))
                .child(breadcrumb_separator());
        }
        nav.child(span().attr("aria-current", "page").class("flex max-w-full min-w-0 items-center gap-1 font-medium").child(span().class("truncate").text(self.current.clone()))).into()
    }
}

// ------------------------------------------------------------------ Pagination

#[derive(Clone, Debug)]
pub struct Pagination {
    pub page: u32,
    pub per_page: u32,
    pub total: u32,
}

impl Pagination {
    pub fn new(page: u32, per_page: u32, total: u32) -> Self {
        Pagination { page, per_page, total }
    }
}

impl Component for Pagination {
    fn render(&self) -> Node {
        let pages = self.total.div_ceil(self.per_page).max(1);
        let from = (self.page - 1) * self.per_page + 1;
        let to = (self.page * self.per_page).min(self.total);
        let btn = |name: &str, label: &str, disabled: bool| {
            Button { variant: ButtonVariant::Secondary, size: Size::Sm, shape: ButtonShape::Square, aria_label: Some(label.into()), disabled, class: " rounded-none ring-kumo-hairline relative shadow-none".into(), ..Default::default() }
                .child(icon(name).class("size-3.5"))
                .render()
        };
        let page_input = el("input")
            .attr("type", "text")
            .attr("aria-label", "Page number")
            .attr("value", self.page.to_string())
            .class(input_classes(Size::Sm, false))
            .class("text-center rounded-none w-10 shadow-none ring-kumo-hairline relative");
        div()
            .attr("data-kumo-component", "Pagination")
            .class("flex w-full items-center gap-2")
            .child(div().class("grow text-sm text-kumo-subtle").child(span().class("tabular-nums").text(format!("Showing {from}-{to} of {}", self.total))))
            .child(
                el("nav")
                    .attr("aria-label", "Pagination")
                    .class("isolate inline-flex items-center rounded-md shadow-xs [&>*:first-child]:rounded-l-md [&>*:last-child]:rounded-r-md")
                    .child(btn("caret-double-left", "First page", self.page <= 1))
                    .child(btn("caret-left", "Previous page", self.page <= 1))
                    .child(page_input)
                    .child(btn("caret-right", "Next page", self.page >= pages))
                    .child(btn("caret-double-right", "Last page", self.page >= pages)),
            )
            .into()
    }
}

// ------------------------------------------------------------------ MenuBar

#[derive(Clone, Debug, Default)]
pub struct MenuBar {
    pub options: Vec<(String, String)>,
    pub active: usize,
}

impl MenuBar {
    /// Options are (icon name, tooltip label).
    pub fn new(options: &[(&str, &str)]) -> Self {
        MenuBar { options: options.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), active: 0 }
    }
    pub fn active(mut self, i: usize) -> Self {
        self.active = i;
        self
    }
}

impl Component for MenuBar {
    fn render(&self) -> Node {
        let mut nav = el("nav").attr("data-kumo-component", "MenuBar").class("isolate flex rounded-lg bg-kumo-recessed pl-px shadow-xs ring ring-kumo-line transition-colors h-9");
        for (i, (ic, label)) in self.options.iter().enumerate() {
            let on = i == self.active;
            nav = nav.child(
                el("button")
                    .attr("type", "button")
                    .attr("aria-label", label.clone())
                    .attr("aria-pressed", if on { "true" } else { "false" })
                    .class("relative -ml-px flex h-full w-11 cursor-pointer items-center justify-center rounded-md border-none bg-kumo-recessed transition-colors first:rounded-l-lg last:rounded-r-lg focus:z-3 focus:ring-kumo-focus/50 focus:outline-hidden focus-visible:z-3 focus-visible:ring-2 focus-visible:ring-kumo-brand")
                    .class_if(on, "z-2 bg-kumo-base shadow-xs ring ring-kumo-line")
                    .child(icon(ic).class("size-[18px]")),
            );
        }
        nav.into()
    }
}

// ------------------------------------------------------------------ Toolbar

#[derive(Clone, Debug, Default)]
pub struct Toolbar {
    pub items: Vec<Node>,
    pub size: Size,
}

impl Toolbar {
    pub fn new() -> Self {
        Toolbar::default()
    }
    pub fn button(mut self, b: Button) -> Self {
        let n = self.items.len();
        let mut b = b.size(self.size);
        b.variant = ButtonVariant::Ghost;
        b.class.push_str(" relative min-w-0 rounded-none border-0 bg-transparent shadow-none ring-0");
        let _ = n;
        self.items.push(b.render());
        self
    }
    pub fn separator(mut self) -> Self {
        self.items.push(div().attr("aria-hidden", "true").class("w-px self-stretch bg-kumo-line").into());
        self
    }
}

impl Component for Toolbar {
    fn render(&self) -> Node {
        let n = self.items.len();
        let items: Vec<Node> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| match it.clone() {
                Node::El(e) if e.tag == "button" => Node::El(e.class_if(i == 0, "rounded-l-lg").class_if(i + 1 == n, "rounded-r-lg")),
                o => o,
            })
            .collect();
        div()
            .attr("role", "toolbar")
            .attr("data-kumo-component", "Toolbar")
            .class("inline-flex w-fit items-stretch rounded-lg bg-kumo-control shadow-xs ring ring-kumo-line")
            .class(if matches!(self.size, Size::Xs | Size::Sm) { "text-xs" } else { "text-base" })
            .children(items)
            .into()
    }
}

// ------------------------------------------------------------------ TableOfContents

#[derive(Clone, Debug, Default)]
pub struct TableOfContents {
    pub title: Option<String>,
    pub items: Vec<(String, u8)>,
    pub active: usize,
}

impl TableOfContents {
    /// Items are (label, depth) with depth 0 or 1.
    pub fn new(items: &[(&str, u8)]) -> Self {
        TableOfContents { title: Some("On this page".into()), items: items.iter().map(|(a, d)| (a.to_string(), *d)).collect(), active: 0 }
    }
    pub fn active(mut self, i: usize) -> Self {
        self.active = i;
        self
    }
}

impl Component for TableOfContents {
    fn render(&self) -> Node {
        let mut list = el("ul").class("flex flex-col gap-2 border-l-2 border-kumo-hairline m-0 p-0 list-none");
        for (i, (label, depth)) in self.items.iter().enumerate() {
            let on = i == self.active;
            list = list.child(
                el("li").class("block min-w-0 leading-5").child(
                    el("a")
                        .attr("href", "#")
                        .attr_if(on, "aria-current", "location")
                        .class("block w-full truncate border-l-2 border-transparent py-0.5 pl-4 text-sm text-left no-underline -ml-0.5")
                        .class_if(*depth > 0, "pl-7")
                        .class(if on { "border-kumo-brand font-medium text-kumo-default" } else { "text-kumo-subtle hover:border-kumo-line hover:text-kumo-default hover:font-medium" })
                        .text(label.clone()),
                ),
            );
        }
        el("nav")
            .attr("aria-label", "Table of contents")
            .attr("data-kumo-component", "TableOfContents")
            .class("flex flex-col")
            .child_opt(self.title.as_ref().map(|t| div().class("mb-3 text-xs font-semibold tracking-wide text-kumo-subtle uppercase").text(t.clone())))
            .child(list)
            .into()
    }
}

// ------------------------------------------------------------------ Sidebar

#[derive(Clone, Debug)]
pub struct SidebarGroup {
    pub label: Option<String>,
    pub items: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Sidebar {
    pub header: String,
    pub groups: Vec<SidebarGroup>,
    pub active: String,
    pub footer: Option<String>,
    pub collapsed: bool,
}

impl Sidebar {
    pub fn new(header: &str) -> Self {
        Sidebar { header: header.into(), ..Default::default() }
    }
    /// Add a group of (icon, label) items.
    pub fn group(mut self, label: Option<&str>, items: &[(&str, &str)]) -> Self {
        self.groups.push(SidebarGroup { label: label.map(String::from), items: items.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() });
        self
    }
    pub fn active(mut self, label: &str) -> Self {
        self.active = label.into();
        self
    }
    pub fn footer(mut self, f: &str) -> Self {
        self.footer = Some(f.into());
        self
    }
    pub fn collapsed(mut self) -> Self {
        self.collapsed = true;
        self
    }
}

impl Component for Sidebar {
    fn render(&self) -> Node {
        let w = if self.collapsed { "w-[52px]" } else { "w-64" };
        let mut content = div().class("flex min-w-0 flex-col h-full px-[11px] py-3").class_if(!self.collapsed, "px-3.5");
        for g in &self.groups {
            let mut grp = div().class("flex min-w-0 flex-col gap-y-px");
            if let (Some(l), false) = (&g.label, self.collapsed) {
                grp = grp.child(div().class("mt-4 mb-2 truncate px-3 text-sm font-medium text-kumo-subtle").text(l.clone()));
            }
            let mut ul = el("ul").class("m-0 flex min-w-0 list-none flex-col items-stretch gap-y-px p-0");
            for (ic, label) in &g.items {
                let on = *label == self.active;
                let mut b = el("a")
                    .attr("href", "#")
                    .attr_if(on, "aria-current", "page")
                    .class("group/menu-button relative flex w-full min-w-0 cursor-pointer items-center gap-2.5 rounded-lg outline-none min-h-8.5 px-3 py-0 text-sm font-medium no-underline text-kumo-default hover:bg-(--sidebar-active-bg)")
                    .class_if(on, "bg-(--sidebar-active-bg)")
                    .class_if(self.collapsed, "justify-center px-0")
                    .state_if(on, States::CURRENT)
                    .child(icon(ic).class("size-4.5 shrink-0"));
                if !self.collapsed {
                    b = b.child(span().class("min-w-0 truncate").text(label.clone()));
                } else {
                    b = b.attr("aria-label", label.clone());
                }
                ul = ul.child(el("li").child(b));
            }
            content = content.child(grp.child(ul));
        }
        let header = div()
            .class("flex h-[58px] shrink-0 items-center gap-1 border-b border-kumo-line overflow-hidden px-3")
            .child(span().class("size-7 shrink-0 rounded-md bg-kumo-brand flex items-center justify-center text-white").child(icon("cloud").fill().class("size-4")))
            .child_opt((!self.collapsed).then(|| span().class("ml-2 min-w-0 truncate text-base font-semibold").text(self.header.clone())));
        let mut aside = el("aside")
            .attr("data-kumo-component", "Sidebar")
            .attr("data-state", if self.collapsed { "collapsed" } else { "expanded" })
            .var("--sidebar-active-bg", "var(--color-kumo-tint)")
            .var("--sidebar-bg", "var(--color-kumo-base)")
            .class("relative flex h-full shrink-0 grow-0 flex-col overflow-hidden bg-(--sidebar-bg) text-kumo-default border-r border-kumo-line")
            .class(w)
            .child(header)
            .child(div().class("relative min-w-0 flex-1 overflow-hidden").child(content));
        if let Some(f) = &self.footer {
            aside = aside.child(
                div()
                    .class("flex h-12 shrink-0 items-center gap-4 overflow-hidden border-t border-kumo-line whitespace-nowrap px-[11px]")
                    .class_if(!self.collapsed, "px-4")
                    .child(icon("user").class("size-4.5 shrink-0 text-kumo-subtle"))
                    .child_opt((!self.collapsed).then(|| span().class("truncate text-sm text-kumo-subtle").text(f.clone()))),
            );
        }
        aside.into()
    }
}

/// Re-export for Pagination and others that compose plain buttons.
pub fn ghost_button_classes(size: Size) -> String {
    button_classes(ButtonVariant::Ghost, size, ButtonShape::Base)
}
