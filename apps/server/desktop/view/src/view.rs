//! What the window draws for the current state. Class strings follow what Kumo 2.20 rendered for the earlier web
//! window, so both look the same.

use crate::*;
use remote_ui::kumo::components::{input_classes, Badge, BadgeVariant, Button, ButtonVariant, Meter, Radio, RadioAppearance, RadioItem, Size};
use remote_ui::kumo::node::{div, el, icon, span, Component, El, Node, States};
use remote_ui::kumo_native::ui::{keyed, Cx};
use remote_ui::{
    banner, banner_action, banner_btn, btn, button, destructive, dialog, dialog_actions, dialog_heading, ghost_icon, icon_button, primary,
    row, section, switch, title_bar_with, DialogSize, TitleMsgs, Tone,
};

const DIALOG: &str = "max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8";
const MAIN: &str = "grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8";
/// `.settings-width`: one column of at most 800px, centered, with the scrollbar's room on both sides.
const NARROW: &str = "grid-cols-[minmax(0,800px)] justify-center";

const AREAS: [(&str, &str); 4] = [("server", "Server"), ("network", "Network"), ("data", "Data"), ("security", "Security")];

fn text(t: impl Into<String>) -> Node {
    Node::Text(t.into())
}

fn sm(b: Button) -> Button {
    b.size(Size::Sm)
}

/// A number as JavaScript prints it: no ".0" on whole numbers.
fn num(v: f64) -> String {
    if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "manual" => "Manual",
        "before-restore" => "Before restore",
        _ => "Automatic",
    }
}

// ------------------------------------------------------------------ pieces

/// A label and a value, with an optional action at the end. The Server's labels are wider than the host's.
fn fact(label: &str, value: Vec<Node>, action: Option<Node>) -> Node {
    let mut c = vec![
        span().class("w-36 shrink-0 text-sm text-kumo-subtle").text(label).into(),
        div().class("flex min-w-0 flex-1 items-center gap-2 text-sm").children(value).into(),
    ];
    c.extend(action);
    row(c)
}

fn action_row(cx: &mut Cx<Msg>, label: &str, value: Option<String>, actions: Vec<Node>) -> Node {
    let mut c = vec![span()
        .class("grid min-w-0 flex-1 gap-0.5 text-sm")
        .child(span().text(label))
        .child_opt(value.filter(|v| !v.is_empty()).map(|v| {
            let key = format!("status-{label}");
            cx.tooltip(&key, &v);
            span().attr("role", "status").attr("data-key", key).class("block truncate text-kumo-subtle").text(v)
        }))
        .into()];
    c.extend(actions);
    row(c)
}

fn setting_row(cx: &mut Cx<Msg>, key: &str, label: &str, checked: bool, toggle: Msg) -> Node {
    cx.on_click(key, toggle);
    row(vec![span().class("min-w-0 flex-1 text-sm").text(label).into(), switch(key, label, checked, false)])
}

fn page_heading(cx: &mut Cx<Msg>, title: &str, meta: Option<String>, back: bool, actions: Vec<Node>) -> Node {
    let mut head = div().class("flex min-h-9 items-center gap-2");
    if back {
        cx.on_click("back", Msg::Back);
        cx.tooltip("back", "Back");
        head = head.child(btn(
            "back",
            Button::icon_only("arrow-left", "Back").variant(ButtonVariant::Ghost).icon_el(icon("arrow-left").class("size-4")).class("-ml-2 text-kumo-subtle"),
        ));
    }
    head.child(
        div()
            .class("flex min-w-0 flex-1 items-baseline gap-3")
            .child(el("h1").class("text-kumo-default font-semibold min-w-0 truncate text-2xl leading-8").text(title))
            .child_opt(meta.map(|m| span().class("truncate text-sm text-kumo-subtle tabular-nums").text(m))),
    )
    .children(actions)
    .into()
}

fn nav_row(cx: &mut Cx<Msg>, key: &str, label: &str, value: &str, tone: Option<bool>, go: Page) -> Node {
    cx.on_click(key, Msg::Go(go));
    keyed(
        key,
        el("button")
            .attr("type", "button")
            .class("flex min-h-12 w-full cursor-pointer items-center gap-4 border-t border-kumo-hairline px-4 py-2.5 text-left first:border-t-0 hover:bg-kumo-tint focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-kumo-brand")
            .child(span().class("w-36 shrink-0 text-sm text-kumo-default").text(label))
            .child(
                span()
                    .class("flex min-w-0 flex-1 items-center gap-2 text-sm text-kumo-subtle")
                    .child_opt(tone.map(|ok| span().class(if ok { "size-1.5 shrink-0 rounded-full bg-kumo-success" } else { "size-1.5 shrink-0 rounded-full bg-kumo-warning" })))
                    .child(span().class("truncate").text(value)),
            )
            .child(icon("caret-right").class("size-4 shrink-0 text-kumo-subtle")),
    )
}

fn copy_button(v: &ServerView, cx: &mut Cx<Msg>, key: &str, copy: &str) -> Node {
    let k = format!("copy-{key}");
    let copied = v.copied.as_deref() == Some(key);
    cx.on_click(&k, Msg::Copy(key.into(), copy.into()));
    cx.tooltip(&k, if copied { "Copied" } else { "Copy" });
    let i = if copied { icon("check").class("text-kumo-success") } else { icon("copy") };
    btn(&k, ghost_icon(i, if copied { "Copied" } else { "Copy address" }))
}

fn setup_code(v: &ServerView, cx: &mut Cx<Msg>, code: &str) -> Node {
    fact("Setup code", vec![span().class("font-mono text-sm tabular-nums").text(code).into()], Some(copy_button(v, cx, "setup-code", code)))
}

/// A text field as Kumo's Input, optionally with a label and an error under it.
#[allow(clippy::too_many_arguments)]
fn field(cx: &mut Cx<Msg>, key: &str, label: Option<&str>, value: &str, placeholder: Option<&str>, error: &str, change: impl Fn(String) -> Msg + 'static) -> Node {
    cx.on_input(key, value, change);
    let mut input = el("input").attr("type", "text").attr("value", value).attr("data-key", key).class(input_classes(Size::Base, !error.is_empty())).class("w-full");
    if let Some(p) = placeholder {
        input = input.attr("placeholder", p);
    }
    let mut root = div().class("grid gap-2");
    if let Some(l) = label {
        root = root.child(el("label").class("m-0 text-base font-medium text-kumo-default select-none").child(span().class("inline-flex items-center gap-1").text(l)));
    }
    root = root.child(input);
    if !error.is_empty() {
        root = root.child(div().attr("role", "alert").class("text-sm leading-snug text-kumo-danger col-span-full basis-full").text(error));
    }
    root.into()
}

fn segmented(cx: &mut Cx<Msg>, key: &str, legend: Option<&str>, options: &[(String, String)], value: &str, pick: impl Fn(&str) -> Msg) -> Node {
    let mut r = Radio::new(options.iter().map(|(v, l)| RadioItem::new(l.clone(), v.clone())).collect()).appearance(RadioAppearance::Segmented).horizontal().value(value);
    r.legend = legend.map(String::from);
    remote_ui::radio(cx, key, r, |i| pick(&options[i].0))
}

fn mode_choice(cx: &mut Cx<Msg>, key: &str, value: &str, pick: impl Fn(&str) -> Msg) -> Node {
    let r = Radio::new(MODES.iter().map(|m| RadioItem::new(m.1, m.0).description(m.2)).collect())
        .appearance(RadioAppearance::Card)
        .legend("Who should be able to reach this server?")
        .value(value);
    remote_ui::radio(cx, key, r, |i| pick(MODES[i].0))
}

/// Kumo's default Banner: informational, no icon.
fn info_banner(title: &str, description: &str) -> Node {
    div()
        .class("flex w-full bg-kumo-info-tint text-kumo-info items-start gap-3 rounded-lg px-4 py-3 text-base")
        .child(
            div().class("flex min-w-0 flex-1 items-center justify-between gap-3").child(
                div()
                    .class("flex flex-col gap-0.5")
                    .child(el("p").class("leading-snug font-medium").text(title))
                    .child(div().class("text-sm leading-snug").child(el("p").text(description))),
            ),
        )
        .into()
}

fn confirm_dialog(cx: &mut Cx<Msg>, key: &str, title: &str, description: Option<String>, confirm: &str, destructive_: bool, ok: Msg, cancel: Msg, body: Option<Node>) -> Node {
    let (c, o) = (format!("{key}-cancel"), format!("{key}-ok"));
    cx.on_click(&c, cancel.clone());
    cx.on_click(&o, ok);
    let mut children = vec![dialog_heading(title, description.map(text))];
    children.extend(body);
    children.push(dialog_actions(vec![btn(&c, button("Cancel")), btn(&o, if destructive_ { destructive(confirm) } else { primary(confirm) })]));
    dialog(cx, key, DialogSize::Base, DIALOG, Some(cancel), children)
}

fn layer(class: &str, children: Vec<Node>) -> Node {
    div().class("rounded-lg bg-kumo-base shadow-xs ring ring-kumo-line").class(class).children(children).into()
}

fn main_el(key: &str, narrow: bool) -> El {
    let mut m = el("main").attr("data-key", key).class(MAIN);
    m = if narrow { m.attr("data-kumo-scrollbar", "stable-both").class(NARROW) } else { m.class("grid-cols-1") };
    m
}

// ------------------------------------------------------------------ root

pub fn root(v: &ServerView, cx: &mut Cx<Msg>) -> Node {
    let keep = v.config.as_ref().is_some_and(|c| c.settings.startup.keep_running_when_closed) && v.status.is_some();
    let badge = match (&v.status, &v.config) {
        (Some(s), Some(_)) => {
            let label = match v.power {
                Some(p) => p.label(),
                None if v.running() => "Running",
                None if s.state == "starting" => "Starting",
                None => "Stopped",
            };
            let variant = if v.running() { BadgeVariant::Success } else if v.busy() { BadgeVariant::Warning } else { BadgeVariant::Neutral };
            Some(Badge::new(label).variant(variant).dot().render())
        }
        _ => None,
    };
    let bar = title_bar_with(
        cx,
        "hard-drives",
        "Remote Server",
        badge,
        v.maximized,
        if keep { "Close to the notification area" } else { "Close" },
        TitleMsgs { minimize: Msg::Minimize, maximize: Msg::Maximize, close: Msg::Close },
    );
    let mut body = div().class("flex min-h-0 flex-1 flex-col");
    let mut overlays: Vec<Node> = vec![];
    match (&v.status, &v.config) {
        (None, _) if !v.load_error.is_empty() => {
            cx.scroll("main-error");
            body = body.child(main_el("main-error", false).child(page_heading(cx, "Remote Server", None, false, vec![])).child(banner(
                Tone::Error,
                "warning-circle",
                "The remote-server command didn't answer",
                Some(text(v.load_error.clone())),
                vec![],
            )));
        }
        (Some(s), Some(c)) if !c.exists => {
            let _ = s;
            body = body.child(setup(v, cx, c));
        }
        (Some(s), Some(c)) => {
            if v.page == Page::Settings {
                body = body.children(settings(v, cx, s, c));
            } else {
                let key = format!("main-{:?}", v.page).to_lowercase();
                cx.scroll(&key);
                let items = match v.page {
                    Page::Overview => overview(v, cx, s),
                    Page::Diagnostics => diagnostics(v, cx),
                    Page::Logs => logs(v, cx),
                    Page::Database => database(v, cx),
                    Page::Backups => backups(v, cx, c),
                    Page::Settings => vec![],
                };
                body = body.child(main_el(&key, false).children(items));
            }
            if v.stop_open {
                let n = s.connected;
                overlays.push(confirm_dialog(
                    cx,
                    "stop-dialog",
                    "Stop the server?",
                    Some(format!(
                        "{} and the dashboard goes offline until you start the server again.",
                        if n == 1 { "1 computer disconnects".to_string() } else { format!("{n} computers disconnect") }
                    )),
                    "Stop",
                    true,
                    Msg::StopConfirm,
                    Msg::StopCancel,
                    None,
                ));
            }
            if let Some(list) = &v.confirm {
                overlays.push(fix_dialog(cx, list));
            }
            if let Some((_, label)) = &v.bk.restoring {
                overlays.push(confirm_dialog(
                    cx,
                    "restore-dialog",
                    "Restore this backup?",
                    Some(format!(
                        "The server's data is replaced with {label}. The current data is backed up first, so you can undo this.{}",
                        if v.running() { " The server stops and starts again, and computers reconnect." } else { "" }
                    )),
                    "Restore",
                    true,
                    Msg::RestoreConfirm,
                    Msg::RestoreCancel,
                    None,
                ));
            }
        }
        _ => body = body.child(div().class("flex-1")),
    }
    let shell = div().class("flex h-full flex-col overflow-hidden bg-kumo-canvas").child(bar).child(body);
    let mut root = div().class("relative h-full w-full bg-kumo-canvas text-kumo-default").child(shell).children(overlays);
    if let Some(t) = remote_ui::toasts(cx, &v.toasts, Msg::CloseToast) {
        root = root.child(t);
    }
    root.into()
}

// ------------------------------------------------------------------ overview

fn meter(label: &str, value: Option<f64>, stopped: &str) -> Node {
    let m = Meter::new(label, value.unwrap_or(0.0) as f32);
    m.custom_value(value.map_or_else(|| stopped.to_string(), |v| format!("{}%", num(v)))).render()
}

fn restart_banner(v: &ServerView, cx: &mut Cx<Msg>) -> Option<Node> {
    (v.restart_needed && v.running()).then(|| {
        cx.on_click("apply-now", Msg::RestartServer);
        banner(
            Tone::Alert,
            "warning-circle",
            "Restart the server to use the new network settings",
            (v.windows() && v.st.saved.mode == "lan").then(|| text("Windows may ask to let your other devices through. Choose Yes.")),
            vec![banner_btn("apply-now", Tone::Alert, banner_action(Tone::Alert, false, "Apply now", Some("arrow-clockwise"), false, false))],
        )
    })
}

fn overview(v: &ServerView, cx: &mut Cx<Msg>, s: &Status) -> Vec<Node> {
    let running = v.running();
    let start_stop = if v.busy() {
        btn("power", button(v.power.map_or("Starting", |p| p.label())).loading(true).disabled(true))
    } else if running {
        cx.on_click("power", Msg::StopAsk);
        btn("power", destructive("Stop").icon("stop-circle"))
    } else {
        cx.on_click("power", Msg::StartServer);
        btn("power", primary("Start").icon("play"))
    };
    cx.on_click("open-settings", Msg::Go(Page::Settings));
    cx.tooltip("open-settings", "Settings");
    let mut out = vec![page_heading(cx, &s.name, None, false, vec![start_stop, btn("open-settings", icon_button("gear-six", "Settings"))])];
    if let Some(e) = &s.settings_error {
        cx.on_click("open-diagnostics", Msg::Go(Page::Diagnostics));
        out.push(banner(
            Tone::Error,
            "warning-circle",
            "The settings file has a problem",
            Some(text(e.clone())),
            vec![banner_btn("open-diagnostics", Tone::Error, banner_action(Tone::Error, false, "Open diagnostics", None, false, false))],
        ));
    }
    out.extend(restart_banner(v, cx));
    let blocked = v.checks.as_deref().unwrap_or_default().iter().find(|c| c.id == "firewall" && fixable(c));
    if let (Some(check), false) = (blocked, v.fixing.is_some()) {
        cx.on_click("allow-firewall", Msg::FixAsk(vec![check.clone()]));
        out.push(banner(
            Tone::Alert,
            "warning-circle",
            "Windows Firewall is blocking your other devices",
            None,
            vec![banner_btn("allow-firewall", Tone::Alert, banner_action(Tone::Alert, false, "Allow", None, false, false))],
        ));
    }
    if let Some(problem) = &v.recovery.problem {
        cx.on_click("retry", Msg::Retry);
        out.push(banner(
            Tone::Error,
            "warning-circle",
            "Remote Server couldn't be started",
            Some(text(problem.clone())),
            vec![banner_btn("retry", Tone::Error, banner_action(Tone::Error, false, "Try again", None, false, false))],
        ));
    } else if v.recovery.retrying && !running {
        out.push(banner(Tone::Alert, "warning-circle", "The server didn't start. Trying again", None, vec![]));
    } else if s.stopped_unexpectedly {
        cx.on_click("open-logs", Msg::Go(Page::Logs));
        out.push(banner(
            Tone::Error,
            "warning-circle",
            "The server stopped unexpectedly",
            None,
            vec![banner_btn("open-logs", Tone::Error, banner_action(Tone::Error, false, "Open logs", None, false, false))],
        ));
    }
    if s.address_changed_from.is_some() {
        cx.on_click("address-seen", Msg::AddressSeen);
        out.push(banner(
            Tone::Alert,
            "warning-circle",
            "This server's address changed",
            Some(text("Pair your devices with the new address below.")),
            vec![banner_btn("address-seen", Tone::Alert, banner_action(Tone::Alert, false, "OK", None, false, false))],
        ));
    }
    if running && s.mode == "lan" && s.origin.starts_with("https://localhost") {
        out.push(banner(Tone::Alert, "warning-circle", "This computer isn't connected to a network", None, vec![]));
    }

    // Dashboard
    let target = s.setup_url.clone().unwrap_or_else(|| s.origin.clone());
    if running {
        cx.on_click("open-dashboard", Msg::OpenDashboard(target));
    } else {
        cx.tooltip("open-dashboard", "Start the server first");
    }
    let mut dash = vec![row(vec![
        span()
            .class("flex min-w-0 flex-1 items-center gap-1")
            .child(span().class("min-w-0 truncate text-sm text-kumo-default tabular-nums").text(if s.origin.is_empty() { "No address" } else { &s.origin }))
            .child_opt((!s.origin.is_empty()).then(|| copy_button(v, cx, "origin", &s.origin)))
            .into(),
        btn("open-dashboard", button("Open dashboard").icon("arrow-square-out").disabled(!running)),
    ])];
    if let Some(code) = &s.setup_code {
        dash.push(setup_code(v, cx, code));
    }
    cx.on_click("change-mode", Msg::Go(Page::Settings));
    dash.push(fact("Reached from", vec![span().text(mode_short(&s.mode)).into()], Some(btn("change-mode", sm(button("Change"))))));
    let quiet = if running { "tabular-nums" } else { "tabular-nums text-kumo-subtle" };
    let uptime = match (running, s.uptime_seconds) {
        (true, Some(u)) => fmt::duration(u),
        _ => "Stopped".into(),
    };
    dash.push(fact("Uptime", vec![span().class(quiet).text(uptime).into()], None));
    dash.push(fact("Connected computers", vec![span().class(quiet).text(if running { s.connected.to_string() } else { "0".into() }).into()], None));
    out.push(section("Dashboard", None, dash));

    out.push(section(
        "Resources",
        None,
        vec![row(vec![div()
            .class("grid flex-1 grid-cols-3 gap-6 py-1")
            .child(meter("CPU", if running { s.cpu_percent } else { None }, "Not running"))
            .child(meter("Memory", if running { s.memory_percent } else { None }, "Not running"))
            .child(meter("Disk", s.disk_percent, "Unknown"))
            .into()])],
    ));

    let problems = v.checks.as_ref().map(|c| c.iter().filter(|c| c.status == "warn" || c.status == "fail").count());
    let diag = match problems {
        None => "Checking…".to_string(),
        Some(0) => "All checks passed".into(),
        Some(1) => "1 issue".into(),
        Some(n) => format!("{n} issues"),
    };
    let db = if s.database.bytes > 0.0 { fmt::size(s.database.bytes) } else { "Not created yet".into() };
    let last_log = v.logs.last().map_or_else(|| "No entries".to_string(), |l| l.text.split('\n').next().unwrap_or_default().to_string());
    let last_backup = v.backups.first().map_or_else(|| "No backups yet".to_string(), |b| format!("Last backup {}", fmt::lower_first(&v.day(&b.created_at))));
    out.push(section(
        "Maintenance",
        None,
        vec![
            nav_row(cx, "nav-diagnostics", "Diagnostics", &diag, problems.map(|n| n == 0), Page::Diagnostics),
            nav_row(cx, "nav-database", "Database", &db, None, Page::Database),
            nav_row(cx, "nav-logs", "Logs", &last_log, None, Page::Logs),
            nav_row(cx, "nav-backups", "Backups", &last_backup, None, Page::Backups),
        ],
    ));
    out
}

// ------------------------------------------------------------------ first run

fn setup(v: &ServerView, cx: &mut Cx<Msg>, c: &ConfigInfo) -> Node {
    cx.scroll("main-setup");
    let mut items = vec![page_heading(cx, "Set up Remote Server", None, false, vec![])];
    if let Some(r) = &v.setup.result {
        cx.on_click("setup-open", Msg::OpenDashboard(r.setup_url.clone().unwrap_or_else(|| r.origin.clone())));
        cx.on_click("setup-done", Msg::SetupDone);
        let mut rows = vec![row(vec![
            span()
                .class("flex min-w-0 flex-1 items-center gap-1")
                .child(span().class("min-w-0 truncate text-sm tabular-nums").text(r.origin.clone()))
                .child(copy_button(v, cx, "setup-origin", &r.origin))
                .into(),
            btn("setup-open", primary("Open dashboard").icon("arrow-square-out")),
        ])];
        if let Some(code) = &r.setup_code {
            rows.push(setup_code(v, cx, code));
        }
        rows.push(action_row(cx, "Create the owner account in the dashboard, then add your computers there.", None, vec![btn("setup-done", button("Done"))]));
        if r.firewall.as_ref().is_some_and(|f| f.state == "blocked") {
            items.push(banner(
                Tone::Alert,
                "warning-circle",
                "Windows Firewall is blocking your other devices",
                Some(text("Choose Done, then Allow to try again.")),
                vec![],
            ));
        }
        items.push(section("Remote Server is running", None, rows));
    } else {
        let mode = v.setup_mode();
        let no_network = mode == "lan" && c.primary_address.is_none();
        let mut box_ = vec![mode_choice(cx, "setup-mode", mode, |m| Msg::SetupMode(m.into()))];
        if mode == "proxy" {
            box_.push(field(cx, "setup-url", Some("Your address"), &v.setup.url, Some("https://remote.example.com"), &v.setup.error, Msg::SetupUrl));
        }
        items.push(layer("grid gap-4 p-4", box_));
        let sign_in = if v.windows() { "Start with Windows" } else { "Start when I sign in" };
        items.push(layer("p-0", vec![setting_row(cx, "setup-startup", sign_in, !v.setup.manual_start, Msg::SetupAtSignIn)]));
        if mode == "lan" && !no_network && v.windows() {
            items.push(el("p").class("m-0 text-sm text-kumo-subtle").text(FIREWALL_NOTE).into());
        }
        if no_network {
            items.push(banner(Tone::Alert, "warning-circle", "This computer isn't connected to a network", None, vec![]));
        }
        if !no_network {
            cx.on_click("setup-go", Msg::SetupGo);
            cx.on_submit("setup-url", Msg::SetupGo);
        }
        items.push(
            div()
                .class("flex justify-end")
                .child(btn("setup-go", primary("Start Remote Server").icon("play").loading(v.setup.working).disabled(no_network)))
                .into(),
        );
    }
    main_el("main-setup", true).children(items).into()
}

// ------------------------------------------------------------------ diagnostics

fn check_badge(state: &str) -> (BadgeVariant, &'static str) {
    match state {
        "pass" => (BadgeVariant::Success, "Passed"),
        "warn" => (BadgeVariant::Warning, "Warning"),
        "fail" => (BadgeVariant::Error, "Failed"),
        "running" => (BadgeVariant::Neutral, "Checking"),
        _ => (BadgeVariant::Neutral, "Skipped"),
    }
}

fn check_row(cx: &mut Cx<Msg>, c: &Check, running: bool, actions: Vec<Node>) -> Node {
    let key = format!("detail-{}", c.id);
    if !running && !c.detail.is_empty() {
        cx.tooltip(&key, &c.detail);
    }
    let (variant, label) = check_badge(if running { "running" } else { &c.status });
    let mut kids = vec![span()
        .class("grid min-w-0 flex-1 gap-0.5 text-sm")
        .child(span().text(c.title.clone()))
        .child(span().attr("data-key", key).class("block truncate text-kumo-subtle tabular-nums").text(if running { "Checking…".to_string() } else { c.detail.clone() }))
        .into()];
    kids.extend(actions);
    kids.push(Badge::new(label).variant(variant).dot().render());
    row(kids)
}

fn fixable(c: &Check) -> bool {
    c.fix.is_some() && (c.status == "warn" || c.status == "fail")
}

fn diagnostics(v: &ServerView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let checks = v.checks.as_deref();
    let fixes: Vec<Check> = checks.unwrap_or_default().iter().filter(|c| fixable(c)).cloned().collect();
    let fixing = v.fixing.is_some();
    cx.on_click("diag-export", Msg::ExportDiagnostics);
    if !fixes.is_empty() && !v.checking && !fixing {
        cx.on_click("fix-all", Msg::FixAsk(fixes.clone()));
    }
    cx.on_click("run-checks", Msg::RunChecks);
    let meta = v.checked_at.map(|t| format!("Last run at {}", fmt::time(v.local(t))));
    let mut out = vec![page_heading(
        cx,
        "Diagnostics",
        meta,
        true,
        vec![
            btn("diag-export", button("Export").icon("download-simple")),
            btn("fix-all", button("Fix issues").icon("wrench").disabled(fixes.is_empty() || v.checking || fixing).loading(fixing)),
            btn("run-checks", primary("Run tests").icon("arrow-clockwise").loading(v.checking)),
        ],
    )];
    for (area, title) in AREAS {
        let list: Vec<&Check> = checks.unwrap_or_default().iter().filter(|c| c.area == area).collect();
        if checks.is_some() && list.is_empty() {
            continue;
        }
        let action = (area == "server").then(|| {
            cx.on_click("view-logs", Msg::Go(Page::Logs));
            btn("view-logs", sm(button("View logs").variant(ButtonVariant::Ghost)))
        });
        let rows = if checks.is_none() {
            vec![row(vec![span().class("text-sm text-kumo-subtle").text("Checking…").into()])]
        } else {
            list.iter()
                .map(|c| {
                    let mut actions = vec![];
                    if c.id == "database" {
                        cx.on_click("manage-db", Msg::Go(Page::Database));
                        actions.push(btn("manage-db", sm(button("Manage"))));
                    }
                    if let (true, Some(f)) = (fixable(c), &c.fix) {
                        let k = format!("fix-{}", c.id);
                        if !v.checking && !fixing {
                            cx.on_click(&k, Msg::FixAsk(vec![(*c).clone()]));
                        }
                        actions.push(btn(&k, sm(button(&f.label)).icon("wrench").disabled(v.checking || fixing)));
                    }
                    let running = v.checking || (v.fixing.is_some() && v.fixing.as_deref() == c.fix.as_ref().map(|f| f.id.as_str()));
                    check_row(cx, c, running, actions)
                })
                .collect()
        };
        out.push(section(title, action, rows));
    }
    out
}

fn fix_dialog(cx: &mut Cx<Msg>, list: &[Check]) -> Node {
    let title = if list.len() == 1 { format!("{}?", list[0].fix.as_ref().map_or("", |f| f.label.as_str())) } else { "Fix these issues?".into() };
    let admin = list.iter().any(|c| c.fix.as_ref().is_some_and(|f| f.needs_admin));
    let ul = el("ul").class("m-0 grid list-none gap-1 p-0 text-sm").children(
        list.iter()
            .map(|c| el("li").text(format!("{}: {}", c.title, c.fix.as_ref().map_or("", |f| f.label.as_str()))).into())
            .collect::<Vec<Node>>(),
    );
    confirm_dialog(
        cx,
        "fix-dialog",
        &title,
        admin.then(|| "Windows asks for administrator approval to change the firewall.".to_string()),
        "Fix",
        false,
        Msg::FixConfirm,
        Msg::FixCancel,
        Some(ul.into()),
    )
}

// ------------------------------------------------------------------ logs

fn logs(v: &ServerView, cx: &mut Cx<Msg>) -> Vec<Node> {
    cx.on_click("logs-export", Msg::ExportLogs);
    cx.on_click("logs-console", Msg::OpenConsole);
    let head = page_heading(
        cx,
        "Logs",
        None,
        true,
        vec![btn("logs-export", button("Export").icon("download-simple")), btn("logs-console", button("Follow in console").icon("terminal-window"))],
    );
    cx.on_input("log-search", &v.log_query, Msg::LogQuery);
    let mut search = el("input")
        .attr("type", "text")
        .attr("value", v.log_query.as_str())
        .attr("data-key", "log-search")
        .attr("placeholder", "Search logs")
        .attr("aria-label", "Search logs")
        .class(input_classes(Size::Base, false));
    search = search.state_if(false, States::DISABLED);
    let levels = [("all", "All"), ("warn", "Warnings"), ("error", "Errors")];
    let opts: Vec<(String, String)> = levels.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let level = segmented(cx, "log-level", None, &opts, v.log_level, |l| {
        Msg::LogLevel(match l {
            "warn" => "warn",
            "error" => "error",
            _ => "all",
        })
    });
    let bar = div().class("flex flex-wrap items-center gap-2").child(div().class("min-w-48 flex-1").child(search)).child(level);

    let q = v.log_query.to_lowercase();
    let shown: Vec<&LogEntry> =
        v.logs.iter().rev().filter(|l| (v.log_level == "all" || l.level == v.log_level) && l.text.to_lowercase().contains(&q)).take(500).collect();
    let content: Node = if shown.is_empty() {
        el("p").class("m-0 px-4 py-8 text-center text-sm text-kumo-subtle").text(if v.logs.is_empty() { "No entries yet." } else { "No entries match." }).into()
    } else {
        let row_class = "even:bg-kumo-elevated [--kumo-table-row-bg:var(--color-kumo-base)] even:[--kumo-table-row-bg:var(--color-kumo-elevated)]";
        let mut body = el("tbody");
        for (i, l) in shown.iter().enumerate() {
            let key = format!("log-message-{i}");
            cx.tooltip(&key, &l.text);
            let bg = if i % 2 == 1 { "bg-kumo-elevated" } else { "bg-kumo-base" };
            let at = fmt::parse_iso(&l.at).map_or_else(String::new, |t| fmt::clock(v.local(t)));
            let (label, class) = match l.level.as_str() {
                "warn" => ("Warning", "text-kumo-warning"),
                "error" => ("Error", "text-kumo-danger"),
                _ => ("Info", "text-kumo-subtle"),
            };
            body = body.child(
                el("tr")
                    .class(row_class)
                    .child(el("td").class(bg).class("tabular-nums text-kumo-subtle").text(at))
                    .child(el("td").class(bg).class(class).text(label))
                    .child(el("td").attr("data-key", key).class(bg).class("truncate").text(l.text.split('\n').next().unwrap_or_default())),
            );
        }
        el("table")
            .attr("data-kumo-component", "Table")
            .class("isolate w-full table-fixed [&_td]:p-3 [&_th]:border-b [&_th]:border-kumo-fill [&_th]:p-3 [&_th]:text-base [&_th]:font-semibold [&_th]:bg-kumo-base text-left text-base text-kumo-default")
            .child(
                el("thead").class("group/header").child(
                    el("tr")
                        .child(el("th").class("group relative w-24").text("Time"))
                        .child(el("th").class("group relative w-24").text("Level"))
                        .child(el("th").class("group relative").text("Message")),
                ),
            )
            .child(body)
            .into()
    };
    vec![head, bar.into(), layer("overflow-hidden p-0", vec![content])]
}

// ------------------------------------------------------------------ database

fn database(v: &ServerView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let mut out = vec![page_heading(cx, "Database", None, true, vec![])];
    let db = v.db.db.as_ref();
    if !v.db.missing.is_empty() && db.is_none() {
        out.push(info_banner("No database yet", &v.db.missing));
        return out;
    }
    cx.on_click("db-backups", Msg::Go(Page::Backups));
    let busy = v.db.busy;
    if let Some(d) = db {
        cx.tooltip("db-path", &d.path);
        cx.on_click("db-show", Msg::DbShow);
        cx.on_click("db-open", Msg::DbOpen);
        if busy.is_none() {
            cx.on_click("db-check", Msg::DbCheck);
            cx.on_click("db-compact", Msg::DbCompact);
        }
    }
    let integrity = if busy == Some("check") {
        "Checking…".to_string()
    } else if let Some(c) = db.and_then(|d| d.last_check.as_ref()) {
        format!("{} {}", if c.ok { "No problems found" } else { "Problems found" }, fmt::lower_first(&v.day(&c.at)))
    } else {
        "Not checked yet".into()
    };
    let compact = if busy == Some("compact") {
        "Compacting…".to_string()
    } else if let Some(c) = db.and_then(|d| d.last_compact.as_ref()) {
        format!("Last compacted {}, {} to {}", fmt::lower_first(&v.day(&c.at)), fmt::size(c.before), fmt::size(c.after))
    } else {
        "Never compacted".into()
    };
    out.push(section(
        "File",
        Some(btn("db-backups", sm(button("Backups").variant(ButtonVariant::Ghost)))),
        vec![
            fact("Size", vec![span().class("tabular-nums").text(db.map_or_else(String::new, |d| fmt::size(d.bytes))).into()], None),
            fact(
                "Location",
                vec![span().attr("data-key", "db-path").class("block truncate").text(db.map_or_else(String::new, |d| d.path.clone())).into()],
                Some(
                    span()
                        .class("flex gap-2")
                        .child(btn("db-show", sm(button("Show in folder")).icon("folder-open").disabled(db.is_none())))
                        .child(btn("db-open", sm(button("Open file")).icon("arrow-square-out").disabled(db.is_none())))
                        .into(),
                ),
            ),
            action_row(cx, "Integrity", Some(integrity), vec![btn("db-check", button("Check now").loading(busy == Some("check")).disabled(busy.is_some() || db.is_none()))]),
            action_row(cx, "Compact", Some(compact), vec![btn("db-compact", button("Compact").loading(busy == Some("compact")).disabled(busy.is_some() || db.is_none()))]),
        ],
    ));
    out
}

// ------------------------------------------------------------------ backups

fn backups(v: &ServerView, cx: &mut Cx<Msg>, c: &ConfigInfo) -> Vec<Node> {
    let busy = v.busy();
    let b = &c.settings.backups;
    if !busy {
        cx.on_click("restore-file", Msg::RestoreAsk(None, "the backup file you choose next".into()));
    }
    cx.on_click("backup-create", Msg::BackupCreate);
    let mut out = vec![page_heading(
        cx,
        "Backups",
        None,
        true,
        vec![
            btn("restore-file", button("Restore from file").icon("file-arrow-up").disabled(busy)),
            btn("backup-create", primary("Create backup").icon("download-simple").loading(v.bk.creating)),
        ],
    )];

    let keep_opts: Vec<(String, String)> =
        [("7", "7 days"), ("14", "14 days"), ("30", "30 days"), ("custom", "Custom")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let keep = segmented(cx, "keep", None, &keep_opts, &v.bk.keep, |k| {
        Msg::Keep(match k {
            "7" => "7",
            "30" => "30",
            "custom" => "custom",
            _ => "14",
        })
    });
    let mut schedule = vec![
        setting_row(cx, "daily", &format!("Back up every day at {}", fmt::hour_minute(b.hour, 0)), b.daily, Msg::Daily),
        row(vec![span().class("min-w-0 flex-1 text-sm").text("Keep automatic backups for").into(), keep]),
    ];
    if v.bk.keep == "custom" {
        cx.on_blur("keep-days", Msg::CustomBlur);
        cx.on_submit("keep-days", Msg::CustomBlur);
        schedule.push(row(vec![
            span().class("min-w-0 flex-1 text-sm").text("Days to keep").into(),
            div().class("w-28").child(field(cx, "keep-days", None, &v.bk.custom, None, &v.bk.custom_error, Msg::CustomInput)).into(),
        ]));
    }
    out.push(section("Schedule", None, schedule));

    cx.on_click("backups-folder", Msg::OpenBackupsFolder);
    let rows = if v.backups.is_empty() {
        vec![row(vec![span().class("text-sm text-kumo-subtle").text("No backups yet").into()])]
    } else {
        v.backups
            .iter()
            .map(|bk| {
                let day = v.day(&bk.created_at);
                let (ek, rk) = (format!("export-{}", bk.id), format!("restore-{}", bk.id));
                cx.on_click(&ek, Msg::ExportBackup(bk.id.clone()));
                if !busy {
                    cx.on_click(&rk, Msg::RestoreAsk(Some(bk.id.clone()), format!("the backup from {}", fmt::lower_first(&day))));
                }
                row(vec![
                    span()
                        .class("grid min-w-0 flex-1 gap-0.5 text-sm")
                        .child(span().text(day.clone()))
                        .child(span().class("text-kumo-subtle tabular-nums").text(format!("{}, {}", kind_label(&bk.kind), fmt::size(bk.size))))
                        .into(),
                    btn(&ek, button("Export").icon("download-simple")),
                    btn(&rk, button("Restore").icon("arrow-counter-clockwise").disabled(busy)),
                ])
            })
            .collect()
    };
    out.push(section("Saved backups", Some(btn("backups-folder", sm(button("Open folder").variant(ButtonVariant::Ghost)).icon("folder-open"))), rows));
    out
}

// ------------------------------------------------------------------ settings

fn settings(v: &ServerView, cx: &mut Cx<Msg>, s: &Status, c: &ConfigInfo) -> Vec<Node> {
    let d = &v.st.draft;
    cx.scroll("main-settings");
    let mut items = vec![page_heading(cx, "Settings", None, true, vec![])];
    items.extend(restart_banner(v, cx));

    let port = div().class("min-w-0").child(field(cx, "port", Some("Port"), &d.port, None, &v.st.port_error, Msg::DraftPort));
    let addresses: Vec<String> = if !c.addresses.is_empty() {
        c.addresses.clone()
    } else if !d.lan_address.is_empty() {
        vec![d.lan_address.clone()]
    } else {
        vec![]
    };
    let left: Option<Node> = if d.mode == "proxy" {
        Some(div().class("min-w-0").child(field(cx, "public-url", Some("Your address"), &d.public_url, Some("https://remote.example.com"), &v.st.url_error, Msg::DraftUrl)).into())
    } else if d.mode == "lan" && (addresses.len() > 1 || !d.lan_address.is_empty()) {
        let automatic = [(String::new(), "Automatic".to_string())];
        let opts: Vec<(String, String)> = automatic.into_iter().chain(addresses.iter().map(|a| (a.clone(), a.clone()))).collect();
        Some(segmented(cx, "lan", Some("This computer's address"), &opts, &d.lan_address, |a| Msg::DraftLan(a.into())))
    } else {
        None
    };
    let fields: Node = match left {
        Some(l) => div().class("grid grid-cols-[minmax(0,1fr)_8rem] items-start gap-3").child(l).child(port).into(),
        None => div().class("w-32").child(port).into(),
    };
    let mode = mode_choice(cx, "mode", &d.mode, |m| {
        Msg::DraftMode(match m {
            "local" => "local",
            "proxy" => "proxy",
            _ => "lan",
        })
    });
    let mut network = vec![div().class("grid gap-4 px-4 py-4").child(mode).child(fields).into()];
    if d.mode == "lan" {
        network.push(setting_row(cx, "discovery", "Let Remote Host find this server on the network", d.discovery, Msg::DraftDiscovery));
    }
    items.push(section("Network", None, network));

    let mut startup = vec![setting_row(cx, "startup", if v.windows() { "Start with Windows" } else { "Start when I sign in" }, d.at_sign_in, Msg::DraftAtSignIn)];
    if d.at_sign_in {
        startup.push(setting_row(cx, "start-minimized", "Start in the notification area", d.minimized, Msg::DraftMinimized));
    }
    startup.push(setting_row(cx, "keep-in-tray", "Keep running when closed", d.keep, Msg::DraftKeep));
    items.push(section("Startup", None, startup));

    cx.on_click("data-folder", Msg::OpenDataFolder);
    cx.tooltip("data-folder", "Open folder");
    items.push(section(
        "Storage",
        None,
        vec![action_row(
            cx,
            "Data folder",
            Some(s.data_dir.clone()),
            vec![btn(
                "data-folder",
                Button::icon_only("folder-open", "Open folder").variant(ButtonVariant::Ghost).icon_el(icon("folder-open").class("size-4")),
            )],
        )],
    ));

    let mut about = vec![fact("Remote Server", vec![span().class("tabular-nums").text(s.version.clone()).into()], None)];
    if let Some(pin) = s.pin.as_ref().filter(|p| !p.is_empty()) {
        cx.tooltip("certificate-pin", pin);
        about.push(fact("Certificate pin", vec![span().attr("data-key", "certificate-pin").class("block truncate font-mono text-xs").text(pin.clone()).into()], None));
    }
    items.push(section("About", None, about));

    let dirty = v.dirty();
    if dirty && !v.st.saving {
        cx.on_click("discard", Msg::Discard);
    }
    if dirty {
        cx.on_click("save", Msg::SaveSettings);
    }
    let footer = el("footer").attr("data-kumo-scrollbar", "stable-both").class("grid shrink-0 overflow-hidden px-8").class(NARROW).child(
        div()
            .class("flex flex-wrap items-center justify-end gap-2 border-t border-kumo-line py-3")
            .child(span().attr("role", "status").class("mr-auto text-sm text-kumo-subtle").text(if dirty { "Unsaved changes" } else { "All changes saved" }))
            .child(btn("discard", button("Discard").disabled(!dirty || v.st.saving)))
            .child(btn("save", primary("Save changes").disabled(!dirty).loading(v.st.saving))),
    );
    vec![main_el("main-settings", true).children(items).into(), footer.into()]
}
