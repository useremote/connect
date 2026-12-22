//! What the window draws for the current state. Class strings follow what Kumo 2.20 rendered for the earlier web
//! window, so both look the same.

use crate::*;
use remote_ui::kumo::components::{input_classes, Badge, BadgeVariant, Button, ButtonVariant, Meter, Radio, RadioAppearance, RadioItem, Size};
use remote_ui::kumo::node::{div, el, icon, span, Component, El, Node};
use remote_ui::kumo_native::ui::{keyed, Cx};
use remote_ui::{
    banner, banner_action, banner_btn, btn, button, destructive, dialog, dialog_actions, dialog_heading, ghost_icon, icon_button, primary,
    row, section, switch, title_bar_with, DialogSize, TitleMsgs, Tone,
};

const DIALOG: &str = "max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8";
const MAIN: &str = "grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8";
/// `.settings-width`: one column of at most 800px, centered, with the scrollbar's room on both sides.
const NARROW: &str = "grid-cols-[minmax(0,800px)] justify-center";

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
        "text-kumo-brand",
        v.name,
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
                    Page::Help => help(v, cx),
                    Page::Backups => backups(v, cx, s),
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
                        if n == 1 { "1 device disconnects".to_string() } else { format!("{n} devices disconnect") }
                    )),
                    "Stop",
                    true,
                    Msg::StopConfirm,
                    Msg::StopCancel,
                    None,
                ));
            }
            if let Some(report) = &v.report {
                overlays.push(report_dialog(cx, report));
            }
            if let Some(list) = &v.confirm {
                overlays.push(fix_dialog(cx, list));
            }
            if v.install_open
                && let Update::Ready(version) = &v.update
            {
                overlays.push(confirm_dialog(
                    cx,
                    "update-dialog",
                    &format!("Install version {version}?"),
                    Some("Your data is backed up first. Remote Server then stops for about a minute while it updates, and devices reconnect.".into()),
                    "Install update",
                    false,
                    Msg::InstallConfirm,
                    Msg::InstallCancel,
                    None,
                ));
            }
            if let Some((_, label)) = &v.bk.restoring {
                overlays.push(confirm_dialog(
                    cx,
                    "restore-dialog",
                    "Restore this backup?",
                    Some(format!(
                        "The server's data is replaced with {label}. The current data is backed up first, so you can undo this.{}",
                        if v.running() { " The server stops and starts again, and devices reconnect." } else { "" }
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

/// The version, and checking for and installing a newer one.
fn about(v: &ServerView, cx: &mut Cx<Msg>, version: &str) -> Vec<Node> {
    let state = match &v.update {
        Update::Ready(new) => Some(format!("Version {new} is ready")),
        Update::Installing(new) => Some(format!("Installing version {new}")),
        Update::Newest => Some("Up to date".into()),
        _ => None,
    };
    let action = match &v.update {
        Update::Ready(_) => {
            cx.on_click("update", Msg::InstallAsk);
            btn("update", primary("Install update"))
        }
        Update::Installing(_) => btn("update", primary("Install update").loading(true).disabled(true)),
        other => {
            let busy = *other == Update::Checking;
            if !busy {
                cx.on_click("update", Msg::CheckUpdate);
            }
            btn("update", button("Check for updates").loading(busy).disabled(busy))
        }
    };
    let mut value: Vec<Node> = vec![span().class("tabular-nums").text(version).into()];
    value.extend(state.map(|s| span().attr("role", "status").class("text-kumo-subtle").text(s).into()));
    vec![fact("Remote Server", value, Some(action))]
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
        cx.on_click("open-help", Msg::Go(Page::Help));
        out.push(banner(
            Tone::Error,
            "warning-circle",
            "The settings file has a problem",
            Some(text(e.clone())),
            vec![banner_btn("open-help", Tone::Error, banner_action(Tone::Error, false, "Something wrong?", None, false, false))],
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
        cx.on_click("crash-help", Msg::Go(Page::Help));
        out.push(banner(
            Tone::Error,
            "warning-circle",
            "The server stopped unexpectedly",
            None,
            vec![banner_btn("crash-help", Tone::Error, banner_action(Tone::Error, false, "Something wrong?", None, false, false))],
        ));
    }
    // A tunnel someone already set up. Links only seen in a request wait in Settings.
    let unused = v.config.as_ref().is_some_and(|c| c.settings.mode != "proxy");
    if let Some(l) = v.other_links().first().filter(|l| l.sure && unused && running) {
        cx.on_click("open-links", Msg::Go(Page::Settings));
        out.push(banner(
            Tone::Alert,
            "link",
            &format!("{} leads to this server", l.origin.trim_start_matches("https://")),
            Some(text(format!("Found in {}.", l.by))),
            vec![banner_btn("open-links", Tone::Alert, banner_action(Tone::Alert, false, "Review", None, false, false))],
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
    let connected = if running { s.connected.to_string() } else { "0".into() };
    dash.push(fact("Connected devices", vec![span().class(if running { "tabular-nums" } else { "tabular-nums text-kumo-subtle" }).text(connected).into()], None));
    out.push(section("Dashboard", None, dash));

    out.push(section(
        "This computer",
        None,
        vec![row(vec![div()
            .class("grid flex-1 grid-cols-3 gap-6 py-1")
            .child(meter("CPU", if running { s.cpu_percent } else { None }, "Not running"))
            .child(meter("Memory", if running { s.memory_percent } else { None }, "Not running"))
            .child(meter("Disk", s.disk_percent, "Unknown"))
            .into()])],
    ));

    let problems = v.checks.as_ref().map(|c| c.iter().filter(|c| problem(c)).count());
    let help = match problems {
        None => "Checking…".to_string(),
        Some(0) => "All tests passed".into(),
        Some(1) => "1 issue".into(),
        Some(n) => format!("{n} issues"),
    };
    let last_backup = v.backups.first().map_or_else(|| "No backups yet".to_string(), |b| format!("Last backup {}", fmt::lower_first(&v.day(&b.created_at))));
    out.push(layer(
        "overflow-hidden p-0",
        vec![
            nav_row(cx, "nav-backups", "Backups", &last_backup, None, Page::Backups),
            nav_row(cx, "nav-help", "Something wrong?", &help, problems.map(|n| n == 0), Page::Help),
        ],
    ));
    out
}

// ------------------------------------------------------------------ first run

fn setup(v: &ServerView, cx: &mut Cx<Msg>, c: &ConfigInfo) -> Node {
    cx.scroll("main-setup");
    let mut items = vec![page_heading(cx, &format!("Set up {}", v.name), None, false, vec![])];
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
        rows.push(action_row(cx, "Create the owner account in the dashboard, then add your devices there.", None, vec![btn("setup-done", button("Done"))]));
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
        let local = format!("http://localhost:{}", c.settings.port);
        let sign_in = if v.windows() { "Start with Windows" } else { "Start when I sign in" };
        items.push(layer("p-0", vec![
            action_row(cx, "Runs on this computer at", Some(local), vec![]),
            setting_row(cx, "setup-startup", sign_in, !v.setup.manual_start, Msg::SetupAtSignIn),
        ]));
        items.push(el("p").class("m-0 text-sm text-kumo-subtle").text("To open it from anywhere, point your own domain at that address. Remote Server finds the link by itself.").into());
        cx.on_click("setup-go", Msg::SetupGo);
        items.push(
            div()
                .class("flex justify-end")
                .child(btn("setup-go", primary("Start Remote Server").icon("play").loading(v.setup.working)))
                .into(),
        );
    }
    main_el("main-setup", true).children(items).into()
}

// ------------------------------------------------------------------ something wrong

fn problem(c: &Check) -> bool {
    c.status == "warn" || c.status == "fail"
}

fn fixable(c: &Check) -> bool {
    c.fix.is_some() && problem(c)
}

/// Only what needs attention, each with its full explanation.
fn help(v: &ServerView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let checks = v.checks.as_deref();
    let fixes: Vec<Check> = checks.unwrap_or_default().iter().filter(|c| fixable(c)).cloned().collect();
    let fixing = v.fixing.is_some();
    cx.on_click("copy-report", Msg::CopyReport);
    if !fixes.is_empty() && !v.checking && !fixing {
        cx.on_click("fix-all", Msg::FixAsk(fixes.clone()));
    }
    cx.on_click("run-checks", Msg::RunChecks);
    let meta = v.checked_at.map(|t| format!("Tested at {}", fmt::time(v.local(t))));
    let mut out = vec![page_heading(
        cx,
        "Something wrong?",
        meta,
        true,
        vec![
            btn("copy-report", button("Copy report").icon("copy").loading(v.reporting)),
            btn("fix-all", button("Fix issues").icon("wrench").disabled(fixes.is_empty() || v.checking || fixing).loading(fixing)),
            btn("run-checks", primary("Run tests").icon("arrow-clockwise").loading(v.checking)),
        ],
    )];
    let Some(checks) = checks else {
        out.push(layer("p-4", vec![span().class("text-sm text-kumo-subtle").text("Testing…").into()]));
        return out;
    };
    let found: Vec<&Check> = checks.iter().filter(|c| problem(c)).collect();
    if !found.is_empty() {
        let rows = found
            .iter()
            .map(|c| {
                let mut kids = vec![span()
                    .class("grid min-w-0 flex-1 gap-0.5 text-sm")
                    .child(span().text(c.title.clone()))
                    .child(span().class("text-kumo-subtle").text(c.detail.clone()))
                    .into()];
                if let (true, Some(f)) = (fixable(c), &c.fix) {
                    let k = format!("fix-{}", c.id);
                    if !v.checking && !fixing {
                        cx.on_click(&k, Msg::FixAsk(vec![(*c).clone()]));
                    }
                    let busy = v.fixing.as_deref() == Some(f.id.as_str());
                    kids.push(btn(&k, sm(button(&f.label)).icon("wrench").loading(busy).disabled(v.checking || fixing)));
                }
                let (variant, label) = if c.status == "fail" { (BadgeVariant::Error, "Failed") } else { (BadgeVariant::Warning, "Warning") };
                kids.push(Badge::new(label).variant(variant).dot().render());
                row(kids)
            })
            .collect();
        out.push(section("Needs attention", None, rows));
    }
    let passed = checks.iter().filter(|c| c.status == "pass").count();
    let summary = match (found.is_empty(), passed) {
        (true, _) => format!("No problems found. {passed} tests passed."),
        (false, 1) => "1 other test passed.".into(),
        (false, n) => format!("{n} other tests passed."),
    };
    out.push(el("p").class("m-0 text-sm text-kumo-subtle").text(summary).into());
    out
}

/// The report as it will be copied, so nothing leaves the computer unseen.
fn report_dialog(cx: &mut Cx<Msg>, report: &str) -> Node {
    cx.scroll("report-text");
    let lines: Vec<Node> = report.lines().map(|l| el("p").class("m-0 min-h-4 break-all").text(l).into()).collect();
    let body = el("div").attr("data-key", "report-text").class("max-h-72 overflow-y-auto rounded-lg bg-kumo-elevated p-3 font-mono text-xs").children(lines);
    confirm_dialog(
        cx,
        "report-dialog",
        "Copy report",
        Some("Passwords, keys, names and addresses are replaced. Read it before you send it.".into()),
        "Copy",
        false,
        Msg::ReportCopy,
        Msg::ReportClose,
        Some(body.into()),
    )
}

fn fix_dialog(cx: &mut Cx<Msg>, list: &[Check]) -> Node {
    if list.len() == 1 && list[0].id == "firewall" {
        let why = Some(FIREWALL_NOTE.to_string());
        return confirm_dialog(cx, "fix-dialog", "Let your other devices in?", why, "Continue", false, Msg::FixConfirm, Msg::FixCancel, None);
    }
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

// ------------------------------------------------------------------ backups

fn backups(v: &ServerView, cx: &mut Cx<Msg>, s: &Status) -> Vec<Node> {
    let busy = v.busy();
    let daily = v.config.as_ref().is_some_and(|c| c.settings.backups.daily);
    let hour = v.config.as_ref().map_or(3, |c| c.settings.backups.hour);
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
            btn("restore-file", button("Open a backup").icon("file-arrow-up").disabled(busy)),
            btn("backup-create", primary("Back up now").icon("download-simple").loading(v.bk.creating)),
        ],
    )];

    out.push(layer("p-0", vec![setting_row(cx, "daily", &format!("Back up every day at {}", fmt::hour_minute(hour, 0)), daily, Msg::Daily)]));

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
                    btn(&ek, button("Save a copy").icon("download-simple")),
                    btn(&rk, button("Restore").icon("arrow-counter-clockwise").disabled(busy)),
                ])
            })
            .collect()
    };
    out.push(section("Saved backups", Some(btn("backups-folder", sm(button("Open folder").variant(ButtonVariant::Ghost)).icon("folder-open"))), rows));

    let none = s.database.bytes <= 0.0;
    if !none {
        cx.on_click("db-show", Msg::DbShow);
        cx.on_click("db-open", Msg::DbOpen);
    }
    let size = if none { "Not created yet".to_string() } else { fmt::size(s.database.bytes) };
    out.push(layer(
        "p-0",
        vec![row(vec![
            span()
                .class("grid min-w-0 flex-1 gap-0.5 text-sm")
                .child(span().text("Activity database"))
                .child(span().class("text-kumo-subtle tabular-nums").text(size))
                .into(),
            btn("db-show", button("Show in folder").icon("folder-open").disabled(none)),
            btn("db-open", button("Open file").icon("arrow-square-out").disabled(none)),
        ])],
    ));
    out
}

// ------------------------------------------------------------------ settings

/// The local address and every link that leads to it. A link counts only once it has reached this server.
fn address(v: &ServerView, cx: &mut Cx<Msg>, c: &ConfigInfo) -> Vec<Node> {
    let d = &v.domain;
    let local = format!("http://localhost:{}", c.settings.port);
    let connected = c.settings.mode == "proxy";
    let mut out: Vec<Node> = vec![];
    if let Some((by, url)) = d.sign_in.as_ref().filter(|_| d.busy) {
        cx.on_click("domain-open", Msg::OpenDashboard(url.clone()));
        cx.on_click("domain-cancel", Msg::DomainCancel);
        out.push(banner(
            Tone::Alert,
            "sign-in",
            &format!("Sign in to {by} to finish"),
            Some(text("Open the link and sign in. Remote Server connects it when the page arrives here.")),
            vec![
                banner_btn("domain-cancel", Tone::Alert, banner_action(Tone::Alert, false, "Cancel", None, false, false)),
                banner_btn("domain-open", Tone::Alert, banner_action(Tone::Alert, true, "Open", Some("arrow-square-out"), false, false)),
            ],
        ));
    }
    for note in &d.notes {
        out.push(banner(Tone::Alert, "warning-circle", "One more step", Some(text(note.clone())), vec![]));
    }
    let broken = v.checks.iter().flatten().find(|k| connected && k.id == "public-url" && k.status == "fail").map(|k| format!("{}.", k.detail.trim_end_matches('.')));
    let wrong = if d.error.is_empty() { broken } else { Some(d.error.clone()) };
    let failed = wrong.is_some();
    out.extend(wrong.map(|w| banner(Tone::Error, "warning-circle", "This link doesn't reach Remote Server", Some(text(w)), vec![])));

    let copy = copy_button(v, cx, "local-address", &local);
    let mut rows = vec![action_row(cx, &local, Some("This computer".into()), vec![copy])];
    if connected {
        let url = &c.settings.public_url;
        cx.on_click("domain-off", Msg::DomainOff);
        let mut actions = vec![btn("domain-off", button("Disconnect").disabled(d.busy))];
        if failed {
            cx.on_click("domain-connect", Msg::DomainConnect);
            actions.push(btn("domain-connect", primary("Try again").loading(d.busy && d.value == *url).disabled(d.busy)));
        }
        rows.push(action_row(cx, url, Some(if failed { "Not working" } else { "In use" }.into()), actions));
    }
    let found = v.other_links();
    for l in &found {
        let key = format!("use-{}", l.origin);
        cx.on_click(&key, Msg::DomainUse(l.origin.clone()));
        let from = if l.sure { format!("Found in {}", l.by) } else { "A request came through it. Use it only if it's yours.".into() };
        rows.push(action_row(cx, &l.origin, Some(from), vec![btn(&key, button("Use").loading(d.busy && d.value == l.origin).disabled(d.busy))]));
    }
    if !connected && found.is_empty() {
        rows.push(row(vec![span()
            .class("min-w-0 flex-1 text-sm text-kumo-subtle")
            .text("To open it from anywhere, point a Cloudflare Tunnel, Tailscale or your own proxy at this address. The link shows up here.")
            .into()]));
    }
    // A link already decides who reaches the server.
    if !connected {
        rows.push(setting_row(cx, "lan-mode", "Let devices on my home network connect directly", v.st.draft.mode == "lan", Msg::DraftLanMode));
    }
    out.push(section("Address", None, rows));
    out
}

fn settings(v: &ServerView, cx: &mut Cx<Msg>, s: &Status, c: &ConfigInfo) -> Vec<Node> {
    let d = &v.st.draft;
    cx.scroll("main-settings");
    let mut items = vec![page_heading(cx, "Settings", None, true, vec![])];
    items.extend(restart_banner(v, cx));

    let port: Node = div().class("w-32").child(field(cx, "port", Some("Port"), &d.port, None, &v.st.port_error, Msg::DraftPort)).into();
    let mut fields = vec![port];
    // Automatic unless there is more than one network to choose from, or one was chosen before.
    if d.mode == "lan" && (c.addresses.len() > 1 || !d.lan_address.is_empty()) {
        let automatic = [(String::new(), "Automatic".to_string())];
        let chosen = (!d.lan_address.is_empty() && !c.addresses.contains(&d.lan_address)).then(|| d.lan_address.clone());
        let opts: Vec<(String, String)> = automatic.into_iter().chain(c.addresses.iter().cloned().chain(chosen).map(|a| (a.clone(), a))).collect();
        fields.push(segmented(cx, "lan", Some("This computer's address"), &opts, &d.lan_address, |a| Msg::DraftLan(a.into())));
    }
    items.extend(address(v, cx, c));

    let at_sign_in = c.settings.startup.at_sign_in;
    let sign_in = if v.windows() { "Start with Windows" } else { "Start when I sign in" };
    items.push(layer("p-0", vec![setting_row(cx, "startup", sign_in, at_sign_in, Msg::SignIn)]));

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
    cx.on_click("data-folder", Msg::OpenDataFolder);
    cx.tooltip("data-folder", "Open folder");
    let mut advanced = vec![div().class("grid gap-4 px-4 py-4").children(fields).into()];
    advanced.push(row(vec![span().class("min-w-0 flex-1 text-sm").text("Keep automatic backups for").into(), keep]));
    if v.bk.keep == "custom" {
        cx.on_blur("keep-days", Msg::CustomBlur);
        cx.on_submit("keep-days", Msg::CustomBlur);
        advanced.push(row(vec![
            span().class("min-w-0 flex-1 text-sm").text("Days to keep").into(),
            div().class("w-28").child(field(cx, "keep-days", None, &v.bk.custom, None, &v.bk.custom_error, Msg::CustomInput)).into(),
        ]));
    }
    advanced.push(action_row(
        cx,
        "Data folder",
        Some(s.data_dir.clone()),
        vec![btn(
            "data-folder",
            Button::icon_only("folder-open", "Open folder").variant(ButtonVariant::Ghost).icon_el(icon("folder-open").class("size-4")),
        )],
    ));
    items.push(section("Advanced", None, advanced));

    items.push(section("About", None, about(v, cx, &s.version)));

    let dirty = v.dirty();
    let footer = dirty.then(|| {
        if !v.st.saving {
            cx.on_click("discard", Msg::Discard);
        }
        cx.on_click("save", Msg::SaveSettings);
        el("footer").attr("data-kumo-scrollbar", "stable-both").class("grid shrink-0 overflow-hidden px-8").class(NARROW).child(
            div()
                .class("flex flex-wrap items-center justify-end gap-2 border-t border-kumo-line py-3")
                .child(span().attr("role", "status").class("mr-auto text-sm text-kumo-subtle").text("Unsaved changes"))
                .child(btn("discard", button("Discard").disabled(v.st.saving)))
                .child(btn("save", primary("Save changes").loading(v.st.saving))),
        )
    });
    let mut out: Vec<Node> = vec![main_el("main-settings", true).children(items).into()];
    out.extend(footer.map(Node::from));
    out
}
