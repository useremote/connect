//! Canonical examples for every component and variant. The CLI exports each
//! one to SVG (light and dark) and HTML; tests render all of them.

use crate::components::*;
use crate::node::{div, icon, span, Component, Node, States};

pub struct Example {
    pub component: &'static str,
    pub name: String,
    pub node: Node,
    /// Fixed render width for components that fill their container.
    pub width: Option<f32>,
}

fn ex(component: &'static str, name: impl Into<String>, node: impl Into<Node>) -> Example {
    Example { component, name: name.into(), node: node.into(), width: None }
}
fn exw(component: &'static str, name: impl Into<String>, width: f32, node: impl Into<Node>) -> Example {
    Example { component, name: name.into(), node: node.into(), width: Some(width) }
}
fn row(children: Vec<Node>) -> Node {
    div().class("flex items-center gap-3").children(children).into()
}
fn col(children: Vec<Node>) -> Node {
    div().class("flex flex-col gap-3").children(children).into()
}

pub fn examples() -> Vec<Example> {
    let mut v = Vec::new();
    // Button
    for var in ButtonVariant::ALL {
        v.push(ex("Button", var.name(), Button::new("Button").variant(var).render()));
    }
    for s in Size::ALL {
        v.push(ex("Button", format!("size-{}", s.name()), Button::new("Button").variant(ButtonVariant::Primary).size(s).render()));
    }
    v.push(ex("Button", "with-icon", Button::new("Create Worker").icon("plus").render()));
    v.push(ex("Button", "icon-only", row(vec![
        Button::icon_only("plus", "Add").render(),
        Button::icon_only("gear", "Settings").shape(ButtonShape::Circle).render(),
        Button::icon_only("trash", "Delete").variant(ButtonVariant::Ghost).render(),
    ])));
    v.push(ex("Button", "loading", Button::new("Deploying").variant(ButtonVariant::Primary).loading(true).render()));
    v.push(ex("Button", "disabled", row(vec![
        Button::new("Disabled").disabled(true).render(),
        Button::new("Disabled").variant(ButtonVariant::Primary).disabled(true).render(),
    ])));
    v.push(ex("Button", "states", row(vec![
        Button::new("Hover").state(States::HOVER).render(),
        Button::new("Focus").state(States::FOCUS_VISIBLE).render(),
        Button::new("Hover").variant(ButtonVariant::Primary).state(States::HOVER).render(),
    ])));
    v.push(ex("Button", "link-button", Button::new("Docs").icon("arrow-square-out").href("https://developers.cloudflare.com").variant(ButtonVariant::Ghost).render()));
    v.push(ex("RefreshButton", "default", RefreshButton { size: Size::Base, loading: false }.render()));
    v.push(ex("ButtonGroup", "default", ButtonGroup::new(vec![Button::new("Day"), Button::new("Week"), Button::new("Month")]).render()));

    // Badge
    for var in BadgeVariant::ALL {
        v.push(ex("Badge", var.name(), Badge::new(capitalize(var.name())).variant(var).render()));
    }
    v.push(ex("Badge", "dot", row(vec![
        Badge::new("Healthy").variant(BadgeVariant::Success).dot().render(),
        Badge::new("Degraded").variant(BadgeVariant::Warning).dot().render(),
        Badge::new("Down").variant(BadgeVariant::Error).dot().render(),
    ])));
    v.push(ex("Badge", "icon", Badge::new("Verified").variant(BadgeVariant::Info).icon("seal-check").render()));

    // Text
    v.push(exw("Text", "variants", 360.0, col(vec![
        Text::new("Heading one").variant(TextVariant::Heading1).render(),
        Text::new("Heading two").variant(TextVariant::Heading2).render(),
        Text::new("Heading three").variant(TextVariant::Heading3).render(),
        Text::new("Body text for content and data.").render(),
        Text::new("Secondary supporting text.").variant(TextVariant::Secondary).render(),
        Text::new("Saved successfully").variant(TextVariant::Success).render(),
        Text::new("Something went wrong").variant(TextVariant::Error).render(),
        Text::new("wrangler.toml").variant(TextVariant::Mono).render(),
        Text::new("npx wrangler deploy").variant(TextVariant::MonoSecondary).render(),
    ])));
    v.push(exw("Text", "truncate", 200.0, Text::new("A very long Worker name that does not fit").truncate().render()));

    // Loader
    v.push(ex("Loader", "sizes", row(vec![Loader::size(Size::Sm).render(), Loader::new().render(), Loader::size(Size::Lg).render()])));

    // Banner
    v.push(exw("Banner", "default", 520.0, Banner::new("Scheduled maintenance").description("Some dashboard features may be unavailable on March 3.").icon("info").render()));
    v.push(exw("Banner", "alert", 520.0, Banner::new("Your plan is near its limit").description("Upgrade to keep requests flowing.").variant(BannerVariant::Alert).icon("warning-circle").action("Upgrade").render()));
    v.push(exw("Banner", "error", 520.0, Banner::new("Deployment failed").description("Check the build log for details.").variant(BannerVariant::Error).icon("warning-circle").render()));
    v.push(exw("Banner", "secondary-small", 520.0, Banner::new("Heads up").description("This setting applies to all zones.").variant(BannerVariant::Secondary).small().icon("info").render()));

    // LayerCard / Surface
    v.push(exw("LayerCard", "default", 360.0, LayerCard::new().child(div().class("px-5 py-4 flex flex-col gap-1.5").child(Text::new("Web Analytics").variant(TextVariant::Heading3).render()).child(Text::new("Measure site traffic without changing your code.").variant(TextVariant::Secondary).render())).render()));
    v.push(exw("LayerCard", "layered", 360.0, LayerCard::new().secondary(span().text("Requests")).primary(Text::new("1.2M").variant(TextVariant::Heading2).render()).primary(Text::new("Last 24 hours").variant(TextVariant::Secondary).render()).render()));
    v.push(exw("Surface", "default", 320.0, Surface::new().class("p-4").child(Text::new("Surface content").render()).render()));

    // Meter
    v.push(exw("Meter", "default", 320.0, Meter::new("Storage used", 64.0).render()));
    v.push(exw("Meter", "custom-value", 320.0, Meter::new("Requests", 8200.0).max(10000.0).custom_value("8.2k / 10k").render()));

    // Empty
    v.push(exw("Empty", "default", 560.0, Empty::new("No Workers yet").description("Deploy your first Worker to see it here.").icon("cube").command_line("npm create cloudflare@latest").render()));
    v.push(exw("Empty", "small", 400.0, Empty::new("No results").size(Size::Sm).render()));

    // Code / Link / Collapsible
    v.push(exw("Code", "block", 360.0, Code::block("export default {\n  fetch() {\n    return new Response(\"Hello\");\n  },\n};").render()));
    v.push(ex("Link", "variants", row(vec![
        Link::new("Inline link", "#").render(),
        Link::new("Current", "#").variant(LinkVariant::Current).render(),
        Link::new("Plain", "#").variant(LinkVariant::Plain).render(),
        Link::new("External", "https://cloudflare.com").external().render(),
    ])));
    v.push(exw("Collapsible", "open", 360.0, Collapsible::new("Advanced settings").open(true).child(Text::new("Configure compatibility flags and limits.").variant(TextVariant::Secondary).render()).render()));
    v.push(ex("Collapsible", "closed", Collapsible::new("Advanced settings").render()));

    // Label / Field / Input
    v.push(ex("Label", "default", row(vec![Label::new("Email").render(), Label::new("Nickname").optional().render(), Label::new("API token").tooltip().render()])));
    v.push(exw("Input", "default", 280.0, Input::new().label("Worker name").placeholder("my-worker").description("Lowercase letters, numbers and dashes.").render()));
    v.push(exw("Input", "error", 280.0, Input::new().label("Email").value("not-an-email").error("Enter a valid email address.").render()));
    v.push(ex("Input", "sizes", col(Size::ALL.iter().map(|s| Input::new().placeholder(format!("Size {}", s.name())).size(*s).render()).collect())));
    v.push(ex("Input", "focus", Input::new().placeholder("Focused").state(States::FOCUS).render()));
    v.push(exw("InputArea", "default", 320.0, Input::area().label("Description").placeholder("What does this Worker do?").render()));

    // Checkbox / Radio / Switch
    v.push(ex("Checkbox", "states", col(vec![
        Checkbox::new("Unchecked").render(),
        Checkbox::new("Checked").checked(true).render(),
        Checkbox::new("Indeterminate").indeterminate().render(),
        Checkbox::new("Disabled").disabled().render(),
        Checkbox::new("Error").error().render(),
    ])));
    let items = || vec![RadioItem::new("Free", "free"), RadioItem::new("Pro", "pro"), RadioItem::new("Business", "biz")];
    v.push(ex("Radio", "default", Radio::new(items()).legend("Plan").value("pro").render()));
    v.push(ex("Radio", "horizontal", Radio::new(items()).legend("Plan").value("free").horizontal().render()));
    v.push(exw("Radio", "card", 360.0, Radio::new(vec![RadioItem::new("Standard", "s").description("Best for most sites"), RadioItem::new("Enterprise", "e").description("Advanced controls")]).appearance(RadioAppearance::Card).value("s").render()));
    v.push(ex("Radio", "segmented", Radio::new(items()).appearance(RadioAppearance::Segmented).value("pro").render()));
    v.push(ex("Switch", "states", col(vec![
        Switch::new("Off").render(),
        Switch::new("On").checked(true).render(),
        Switch::new("Disabled").disabled().render(),
        Switch::new("Neutral").neutral().checked(true).render(),
    ])));
    v.push(ex("Switch", "sizes", row(vec![Switch::bare().size(Size::Sm).checked(true).render(), Switch::bare().checked(true).render(), Switch::bare().size(Size::Lg).checked(true).render()])));
    // ---- overlays
    v.push(ex("Tooltip", "open", Tooltip::new("Copy to clipboard", Button::icon_only("copy", "Copy").render()).open(true).render()));
    v.push(ex("Popover", "open", Popover::new(Button::new("Details").render()).title("Zone settings").description("Changes apply to all hostnames in this zone.").open(true).render()));
    v.push(ex("Dialog", "default", Dialog::new("Delete Worker").description("This permanently removes the Worker and its routes. This cannot be undone.").action(Button::new("Cancel")).action(Button::new("Delete").variant(ButtonVariant::Destructive)).render()));
    v.push(ex("Dialog", "size-sm", Dialog::new("Rename").size(DialogSize::Sm).child(Input::new().placeholder("my-worker").render()).action(Button::new("Save").variant(ButtonVariant::Primary)).render()));
    let menu = || vec![
        MenuEntry::Label("Worker".into()),
        MenuEntry::item("Edit").with_icon("pencil-simple").shortcut("⌘E").highlighted(),
        MenuEntry::item("Duplicate").with_icon("copy"),
        MenuEntry::Checkbox { label: "Logs enabled".into(), checked: true },
        MenuEntry::Submenu("Move to".into()),
        MenuEntry::Separator,
        MenuEntry::item("Delete").with_icon("trash").danger(),
    ];
    v.push(ex("DropdownMenu", "open", DropdownMenu::new(Button::new("Actions").icon("caret-down"), menu()).open(true).render()));
    v.push(ex("Select", "closed", Select::new(&["Auto", "Dark", "Light"]).label("Theme").value("Auto").render()));
    v.push(ex("Select", "open", Select::new(&["Auto", "Dark", "Light"]).label("Theme").value("Dark").open(true).render()));
    v.push(ex("Select", "placeholder", Select::new(&["Auto", "Dark", "Light"]).placeholder("Choose a theme").render()));
    for t in ToastVariant::ALL {
        v.push(ex("Toasty", format!("toast-{}", t.name()), Toast::new("Deployment complete").description("my-worker is live on 312 locations.").variant(t).render()));
    }
    let toasts = || vec![
        Toast::new("Cache purged").variant(ToastVariant::Success),
        Toast::new("Rule saved").description("WAF rule 3 is active."),
        Toast::new("Deployment failed").description("Build exited with code 1.").variant(ToastVariant::Error),
    ];
    v.push(ex("Toasty", "stacked", Toasty::new(toasts()).render()));
    v.push(ex("Toasty", "expanded", Toasty::new(toasts()).expanded().render()));
    v.push(exw("Field", "description-and-error", 320.0, col(vec![
        Field { label: Some("Worker name".into()), description: Some("Lowercase letters, numbers and dashes.".into()), control: Some(Input::new().placeholder("my-worker").render()), ..Default::default() }.render(),
        Field { label: Some("Route".into()), error: Some("Route must start with a hostname.".into()), control: Some(crate::node::el("input").attr("value", "/api/*").attr("aria-invalid", "true").class(input_classes(Size::Base, true)).into()), ..Default::default() }.render(),
    ])));
    // ---- navigation
    v.push(ex("Tabs", "segmented", Tabs::new(&["Overview", "Metrics", "Logs", "Settings"]).selected(1).render()));
    v.push(ex("Tabs", "underline", Tabs::new(&["Overview", "Metrics", "Logs", "Settings"]).variant(TabsVariant::Underline).selected(0).render()));
    v.push(ex("Tabs", "small", Tabs::new(&["Day", "Week", "Month"]).small().selected(2).render()));
    v.push(ex("Breadcrumbs", "default", Breadcrumbs::new(&["Account", "Workers & Pages"], "my-worker").render()));
    v.push(ex("Pagination", "default", Pagination::new(2, 25, 240).render()));
    v.push(ex("MenuBar", "default", MenuBar::new(&[("text-b", "Bold"), ("text-italic", "Italic"), ("text-underline", "Underline"), ("link", "Link")]).active(0).render()));
    v.push(ex("Toolbar", "default", Toolbar::new().button(Button::icon_only("arrow-counter-clockwise", "Undo")).button(Button::icon_only("arrow-clockwise", "Redo")).separator().button(Button::new("Format")).button(Button::new("Deploy").icon("rocket-launch")).render()));
    v.push(ex("TableOfContents", "default", TableOfContents::new(&[("Getting started", 0), ("Install", 1), ("Configure", 1), ("Usage", 0), ("Theming", 1), ("API", 0)]).active(2).render()));
    v.push(ex("Sidebar", "default", Sidebar::new("Acme Corp").group(None, &[("house", "Overview"), ("chart-bar", "Analytics")]).group(Some("Build"), &[("code", "Workers & Pages"), ("database", "Storage"), ("globe", "Domains")]).active("Workers & Pages").footer("Settings").render()));
    v.push(ex("Sidebar", "collapsed", Sidebar::new("Acme Corp").group(None, &[("house", "Overview"), ("chart-bar", "Analytics")]).group(Some("Build"), &[("code", "Workers & Pages"), ("database", "Storage")]).active("Overview").collapsed().render()));
    // ---- data & composite inputs
    let status = |b: BadgeVariant, t: &str| -> Node { Badge::new(t).variant(b).render() };
    v.push(exw("Table", "default", 640.0, Table::new(&["Name", "Status", "Requests", "Updated"])
        .row(vec!["api-gateway".into(), status(BadgeVariant::Success, "Active"), "1.2M".into(), "2 min ago".into()])
        .row(vec!["image-resizer".into(), status(BadgeVariant::Warning, "Degraded"), "84k".into(), "1 hour ago".into()])
        .row(vec!["auth-worker".into(), status(BadgeVariant::Secondary, "Paused"), "0".into(), "3 days ago".into()])
        .render()));
    v.push(exw("Table", "selectable", 640.0, Table::new(&["Hostname", "Type", "Proxy"]).selectable().selected(1).compact_header()
        .text_row(&["example.com", "A", "Proxied"]).text_row(&["www.example.com", "CNAME", "Proxied"]).text_row(&["mail.example.com", "MX", "DNS only"]).render()));
    let card = |t: &str| -> Node { LayerCard::new().child(div().class("p-4").child(Text::new(t).render())).render() };
    v.push(exw("Grid", "three-up", 720.0, Grid::new(GridVariant::ThreeUp).gap(Size::Sm).child(card("Requests")).child(card("Bandwidth")).child(card("Threats")).render()));
    v.push(ex("InputGroup", "icon", InputGroup::new().start_icon("magnifying-glass").placeholder("Search Workers").render()));
    v.push(ex("InputGroup", "suffix", InputGroup::new().start_text("https://").value("my-site").suffix(".pages.dev").label("Subdomain").render()));
    v.push(ex("InputGroup", "button", InputGroup::new().placeholder("Invite by email").end(Button::new("Send").size(Size::Sm).render()).render()));
    v.push(ex("SensitiveInput", "masked", SensitiveInput::new("sk_live_51HxQ2eK9").label("API token").render()));
    v.push(ex("SensitiveInput", "revealed", SensitiveInput::new("sk_live_51HxQ2eK9").label("API token").revealed().render()));
    v.push(ex("TagInput", "default", TagInput::new(&["production", "us-east", "api"]).placeholder("Add tag").label("Tags").render()));
    v.push(exw("Slider", "default", 320.0, Slider::new(64.0).label("Cache TTL").render()));
    v.push(ex("Combobox", "open", Combobox::new(&["Austin", "Berlin", "London", "Singapore"]).label("Region").value("Berlin").open(true).render()));
    v.push(ex("Combobox", "multiple", Combobox::new(&["Austin", "Berlin", "London"]).label("Regions").multiple(&["Berlin", "London"]).placeholder("Add region").render()));
    v.push(ex("Autocomplete", "open", Combobox::autocomplete(&["worker.js", "worker.test.js", "wrangler.toml"]).value("wor").open(true).render()));
    v.push(ex("CommandPalette", "default", CommandPalette::new("dns").group("Navigation", &[("globe", "DNS Records"), ("shield-check", "DNSSEC")]).group("Actions", &[("plus", "Add DNS record"), ("upload-simple", "Import zone file")]).render()));
    v.push(ex("DatePicker", "single", DatePicker::new("December 2026", 2, 31).selected(19).today(19).render()));
    v.push(ex("DateRangePicker", "default", DateRangePicker { left: DatePicker::new("December 2026", 2, 31).range(14, 31), right: DatePicker::new("January 2027", 5, 31).range(0, 4) }.render()));
    v.push(ex("ClipboardText", "default", ClipboardText::new("npx wrangler deploy").render()));
    v.push(ex("ClipboardText", "copied", ClipboardText::new("npx wrangler deploy").copied().render()));
    v.push(ex("InlineCopyText", "default", row(vec![InlineCopyText::new("023e105f4ecef8ad9ca31a8372d0c353").render(), InlineCopyText::new("hover").hover().render()])));
    v.push(ex("LayerDialog", "default", LayerDialog::new("Purge cache").description("Remove every cached file from all data centers.").action(Button::new("Cancel")).action(Button::new("Purge everything").variant(ButtonVariant::Destructive)).render()));
    v.push(ex("CloudflareLogo", "variants", row(vec![CloudflareLogo::full(40.0).render(), CloudflareLogo::glyph(32.0).render(), CloudflareLogo::glyph(32.0).mono().render()])));
    v.push(ex("Flow", "default", Flow::new().node("Request").node("WAF").parallel(&["Cache", "Worker"]).node("Origin").render()));
    // ---- charts
    let t0 = 1_766_131_200_000.0; // 2026-12-19 08:00 UTC
    let wave = |a: f64, b: f64, ph: f64| -> Vec<(f64, f64)> { (0..48).map(|i| (t0 + i as f64 * 600_000.0, a + b * ((i as f64 / 6.0) + ph).sin() + (i as f64 * 1.7).sin() * b * 0.15)).collect() };
    v.push(ex("TimeseriesChart", "line", TimeseriesChart::new(vec![Series::new("Requests", wave(1200.0, 500.0, 0.0)), Series::new("Cached", wave(700.0, 300.0, 1.0))]).render()));
    v.push(ex("TimeseriesChart", "gradient", TimeseriesChart::new(vec![Series::new("Bandwidth", wave(60.0, 25.0, 2.0))]).gradient().threshold(95.0, "Limit 95").render()));
    let barsd = |a: f64, ph: f64| -> Vec<(f64, f64)> { (0..12).map(|i| (t0 + i as f64 * 3_600_000.0, a * (1.2 + ((i as f64) / 2.0 + ph).sin()))).collect() };
    v.push(ex("TimeseriesChart", "stacked-bars", TimeseriesChart::new(vec![Series::new("2xx", barsd(400.0, 0.0)), Series::new("4xx", barsd(90.0, 1.0)), Series::new("5xx", barsd(30.0, 2.0))]).bars().stacked().render()));
    v.push(ex("Chart", "bar", Chart::new(ChartKind::Bar, &[("Mon", 120.0), ("Tue", 200.0), ("Wed", 150.0), ("Thu", 80.0), ("Fri", 70.0), ("Sat", 110.0), ("Sun", 130.0)]).render()));
    v.push(ex("Chart", "horizontal-bar", Chart::new(ChartKind::HorizontalBar, &[("United States", 4200.0), ("Germany", 2100.0), ("Japan", 1800.0), ("Brazil", 1200.0), ("India", 900.0)]).size(480.0, 160.0).render()));
    v.push(ex("Chart", "donut", Chart::new(ChartKind::Donut, &[("HTML", 45.0), ("JS", 25.0), ("Images", 18.0), ("CSS", 8.0), ("Other", 4.0)]).center_label("2.4 GB", "Total").render()));
    v.push(ex("ChartLegend", "items", row(vec![ChartLegend::small("Requests", palette::categorical_pair(0), Some("1,234")).render(), ChartLegend::small("Errors", palette::categorical_pair(2), Some("12")).inactive().render(), ChartLegend::large("Latency", palette::categorical_pair(3), "42", Some("ms")).render()])));
    v.push(ex("SankeyChart", "default", SankeyChart::new(&["Visitors", "Cached", "Origin", "200 OK", "304", "404"], &[(0, 1, 620.0), (0, 2, 380.0), (1, 3, 420.0), (1, 4, 200.0), (2, 3, 300.0), (2, 5, 80.0)]).show_values().render()));
    v.push(ex("BubbleMap", "default", BubbleMap::new(&[("Ashburn", -77.5, 39.0, 980.0), ("Frankfurt", 8.7, 50.1, 620.0), ("Singapore", 103.8, 1.35, 540.0), ("São Paulo", -46.6, -23.5, 260.0), ("Sydney", 151.2, -33.9, 180.0), ("Johannesburg", 28.0, -26.2, 90.0)]).render()));
    let tiles = sample_tiles();
    let vals: Vec<(String, f64)> = tiles.iter().enumerate().map(|(i, t)| (t.name.clone(), ((i * 37) % 100) as f64)).collect();
    let refs: Vec<(&str, f64)> = vals.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    v.push(ex("ChoroplethMap", "sample-tiles", ChoroplethMap::new(tiles.clone(), &refs).render()));
    v.push(ex("GlobeMap", "default", GlobeMap::new(&[("San Francisco", -122.4, 37.8), ("London", -0.13, 51.5), ("Lagos", 3.4, 6.5), ("Mumbai", 72.9, 19.1)]).render()));
    v.push(ex("GlobeMap", "graticule", GlobeMap::new(&[("Tokyo", 139.7, 35.7), ("Sydney", 151.2, -33.9)]).rotation(-140.0, -10.0, 0.0).graticule().render()));
    let _ = icon("x");
    v
}

fn capitalize(s: &str) -> String {
    let s = s.replace('-', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
