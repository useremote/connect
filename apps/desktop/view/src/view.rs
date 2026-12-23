//! What the window draws for the current state. Class strings follow what Kumo renders for the earlier web window,
//! so both look the same.

use crate::*;
use remote_ui::kumo::components::{
    input_classes, Badge, BadgeVariant, Button, ButtonVariant, Checkbox, Field, Radio, RadioAppearance, RadioItem, Size,
};
use remote_ui::kumo::node::{div, el, icon, span, Component, Node, States};
use remote_ui::kumo_native::ui::{keyed, Cx};
use remote_ui::{
    action_row, banner, banner_action, banner_btn, btn, button, card, control_row, destructive, dialog, dialog_actions, dialog_heading, dialog_title,
    dot, fact, ghost_icon, icon_button, meter, nav_row, primary, required, row, section, setting_row, title_bar, value, warning_line, with_reason,
    DialogSize, TitleMsgs, Tone,
};

/// The same icon set, order and labels as the dashboard's Edit device dialog.
pub const DEVICE_ICONS: [(&str, &str, &str); 10] = [
    ("desktop", "Desktop", "desktop"),
    ("laptop", "Laptop", "laptop"),
    ("server", "Server", "hard-drives"),
    ("mini-pc", "Mini PC", "cpu"),
    ("monitor", "Monitor", "monitor"),
    ("tv", "TV", "television-simple"),
    ("console", "Console", "game-controller"),
    ("tablet", "Tablet", "device-tablet"),
    ("phone", "Phone", "device-mobile"),
    ("vm", "VM", "cloud"),
];

fn device_icon(kind: &str) -> &'static str {
    DEVICE_ICONS.iter().find(|d| d.0 == kind).map_or("desktop", |d| d.2)
}

// Why a control is off. The host refuses the same (OCCUPIED in src/main.rs).
const OCCUPIED: &str = "While someone is connected you can only allow less, so a remote person can't give themselves more access.";
const NOT_NOW: &str = "You can't change this while someone is connected.";
const LOWER_ONLY: &str = "You can only lower it while someone is connected.";
const LOCKED: &str = "Unlock this computer first.";
const WATCH_ONLY: &str = "Off, because people may only watch. Change Maximum access on Home.";
const UNAVAILABLE: &str = "Not available on this computer.";

/// A dialog scrolls when the window is too low for it, with the same space under it as above.
const DIALOG: &str = "max-h-[calc(100dvh-4rem)] overflow-y-auto grid gap-6 p-8";

fn text(t: impl Into<String>) -> Node {
    Node::Text(t.into())
}

fn sm(b: Button) -> Button {
    b.size(Size::Sm)
}

fn secondary_square(name: &str, label: &str) -> Button {
    icon_button(name, label)
}

/// A text field as Kumo's Input with a label: the input itself is keyed for editing.
fn field(cx: &mut Cx<Msg>, key: &str, label: Option<Node>, value: &str, placeholder: Option<&str>, class: &str, error: Option<&str>, disabled: bool, change: impl Fn(String) -> Msg + 'static) -> Node {
    if !disabled {
        cx.on_input(key, value, change);
    }
    let mut input = el("input")
        .attr("type", "text")
        .attr("value", value)
        .attr("data-key", key)
        .class(input_classes(Size::Base, error.is_some()))
        .class(class)
        .state_if(disabled, States::DISABLED);
    if let Some(p) = placeholder {
        input = input.attr("placeholder", p);
    }
    let Some(label) = label else { return input.into() };
    // A grid cell stretches the input to its width, as the browser does.
    let input = input.class("w-full");
    let mut root = div()
        .class("grid gap-2 has-[input[type=checkbox]]:grid-cols-[auto_1fr] has-[input[type=checkbox]]:items-center has-[[role=switch]]:grid-cols-[auto_1fr] has-[[role=switch]]:items-center")
        .child(el("label").class("m-0 text-base font-medium text-kumo-default select-none").child(span().class("inline-flex items-center gap-1").child(label)))
        .child(input);
    if let Some(e) = error {
        root = root.child(div().attr("role", "alert").class("text-sm leading-snug text-kumo-danger col-span-full basis-full").text(e));
    }
    let _ = Field::default();
    root.into()
}

pub fn quick_fixes(v: &HostView) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for c in v.checks.results.iter().flatten() {
        if let Some(f) = &c.fix {
            if !f.needs_confirmation && c.status != "pass" && !out.contains(&f.id) {
                out.push(f.id.clone());
            }
        }
    }
    out
}

// ------------------------------------------------------------------ root

pub fn root(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let s = v.status.as_ref();
    let title = if s.is_some_and(|s| s.build_channel == "dev") { "Remote Host (Dev)" } else { "Remote Host" };
    let bar = title_bar(
        cx,
        title,
        None,
        v.maximized,
        "Close to the notification area",
        TitleMsgs { minimize: Msg::Minimize, maximize: Msg::Maximize, close: Msg::Close },
    );
    let show_setup = v.show_setup();
    let mut col = div().class("flex h-full flex-col").child(bar);
    if v.on_settings() {
        cx.on_click("settings-back", Msg::BackHome);
        cx.tooltip("settings-back", "Back");
        cx.focusable("settings-heading");
        col = col.child(
            div().attr("data-kumo-scrollbar", "stable-both").class("grid grid-cols-[minmax(0,800px)] justify-center shrink-0 overflow-hidden px-8 pt-6").child(
                el("header").child(
                        div()
                            .class("flex items-center gap-1.5")
                            .child(btn(
                                "settings-back",
                                Button::icon_only("arrow-left", "Back to Remote Host")
                                    .variant(ButtonVariant::Ghost)
                                    .icon_el(icon("arrow-left").class("size-4"))
                                    .class("-ml-2 text-kumo-subtle"),
                            ))
                            .child(keyed("settings-heading", el("h1").class("w-fit rounded-sm text-2xl leading-8 font-semibold outline-none").text("Settings"))),
                    ),
            ),
        );
    }
    let main_key = if v.checks.open { "main-diagnostics" } else if v.settings_open { "main-settings" } else { "main-home" };
    cx.scroll(main_key);
    let mut main = el("main").attr("data-key", main_key).class("grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pb-8");
    main = main.attr("data-kumo-scrollbar", "stable-both").class(if v.on_settings() { "grid-cols-1 pt-4" } else { "grid-cols-1 pt-6" });
    let mut items: Vec<Node> = vec![];
    if v.checks.open {
        items.extend(diagnostics(v, cx));
    } else if show_setup {
        items.extend(s.filter(|s| s.locked).map(|_| blocked(cx)));
        items.push(setup(v, cx));
        items.extend(s.and_then(|s| people(cx, s)));
    } else if v.settings_open {
        items.extend(s.filter(|s| s.locked).map(|_| blocked(cx)));
        items.extend(settings(v, cx));
    } else {
        items.extend(home(v, cx));
    }
    // One column of at most 800px, centered, so nothing moves between pages and no row spans a maximized window.
    col = col.child(main.child(div().class("mx-auto grid w-full max-w-[800px] min-w-0 grid-cols-1 content-start gap-6").children(items)));
    let mut root = div().class("relative h-full w-full bg-kumo-canvas text-kumo-default").child(col);
    for d in dialogs(v, cx) {
        root = root.child(d);
    }
    if let Some(t) = remote_ui::toasts(cx, &v.toasts, Msg::CloseToast) {
        root = root.child(t);
    }
    if v.checks.open {
        cx.on_escape(Msg::ChecksOpen(false));
    } else if v.settings_open {
        cx.on_escape(Msg::BackHome);
    }
    root.into()
}

/// The emergency lock, on every page but Diagnostics, whose own test says so and unlocks.
fn blocked(cx: &mut Cx<Msg>) -> Node {
    cx.on_click("banner-unlock", Msg::UnlockOpen(true));
    banner(
        Tone::Error,
        "lock",
        "All connections are blocked until you unlock this computer",
        None,
        vec![banner_btn("banner-unlock", Tone::Error, banner_action(Tone::Error, false, "Unlock", Some("lock-open"), false, false))],
    )
}

/// A person's avatar as the dashboard draws it: up to two initials in a circle.
fn avatar(name: &str) -> Node {
    let initials: String = name.split_whitespace().take(2).filter_map(|w| w.chars().next()).flat_map(char::to_uppercase).collect();
    span()
        .attr("aria-hidden", "true")
        .class("inline-flex size-7 shrink-0 items-center justify-center rounded-full bg-kumo-tint text-xs font-medium text-kumo-default")
        .text(if initials.is_empty() { "?".into() } else { initials })
        .into()
}

/// Everyone on this computer now and the access each has, whoever is in control first. None while nobody is here.
fn people(cx: &mut Cx<Msg>, s: &Status) -> Option<Node> {
    let person = |name: &str, pill: Option<(&str, BadgeVariant)>, end: Option<Node>| {
        // A long name wraps. A word too long for a line can't be broken, so that one ends in an ellipsis.
        let unbroken = name.split_whitespace().any(|w| w.chars().count() > 32);
        let mut c = vec![
            avatar(name),
            div().class("grid min-w-0 flex-1 grid-cols-1 py-1 text-sm").child(span().class("min-w-0 font-medium text-kumo-default").class_if(unbroken, "truncate").text(name)).into(),
        ];
        c.extend(pill.map(|(label, variant)| span().class("inline-flex shrink-0").child(Badge::new(label).variant(variant).render()).into()));
        c.extend(end);
        control_row(c)
    };
    let mut rows = vec![];
    let (control, watch): (Vec<_>, Vec<_>) = s.participants.iter().partition(|p| p.seat == "control");
    for p in control.into_iter().chain(watch) {
        let key = format!("disconnect-{}", p.id);
        cx.on_click(&key, Msg::EndParticipant(p.id.clone(), p.name.clone()));
        let end = btn(&key, sm(button("Disconnect")).aria_label(&format!("Disconnect {}", p.name)));
        let variant = match p.access.as_str() {
            "administrative" => BadgeVariant::Warning,
            "control" => BadgeVariant::Info,
            _ => BadgeVariant::Secondary,
        };
        rows.push(person(&p.name, Some((level_label(&p.access), variant)), Some(end)));
    }
    // The dashboard hasn't said who yet. Stop still ends it.
    if rows.is_empty() && s.streaming {
        rows.push(person(s.viewer.as_deref().unwrap_or("Someone"), None, None));
    }
    if let Some(a) = s.terminal.as_ref().and_then(|t| t.active.as_ref()) {
        cx.on_click("end-terminal", Msg::EndTerminal);
        let end = btn("end-terminal", sm(button("End terminal")).aria_label(&format!("End {}'s terminal", a.owner)));
        rows.push(person(&a.owner, Some(("Terminal", BadgeVariant::Warning)), Some(end)));
    }
    (!rows.is_empty()).then(|| section("Connected now", None, rows))
}

// ------------------------------------------------------------------ home

/// The one button for whether people can connect: Pair first, then Start or Stop.
fn power(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Node {
    let (says, msg, b) = if s.held && !s.locked {
        ("Reconnect to the dashboard", Msg::Reconnect, primary("Reconnect").icon("play"))
    } else if !s.paired {
        ("Pair with a dashboard", Msg::PairOpen(true), primary("Pair").icon("link"))
    } else if s.settings.allow_connections && !s.locked {
        ("Stop connections to this computer", Msg::StopAsk, destructive("Stop").icon("stop-circle"))
    } else {
        ("Start connections to this computer", Msg::Connections, primary("Start").icon("play"))
    };
    let busy = matches!(v.busy, Some(Busy::Connections | Busy::Reconnect));
    let b = btn("power", b.aria_label(says).loading(busy).disabled(s.locked || busy));
    if s.locked {
        return with_reason(cx, "power", says, LOCKED, b);
    }
    cx.on_click("power", msg);
    b
}

fn home(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let s = v.status.as_ref();
    let mut head = div().class("flex min-h-9 items-center gap-2");
    if let Some(s) = s {
        let mut edit = btn("edit-device", ghost_icon(icon("pencil-simple"), "Edit device").disabled(s.occupied));
        if s.occupied {
            edit = with_reason(cx, "edit-device", "Edit device", NOT_NOW, edit);
        } else {
            cx.on_click("edit-device", Msg::EditOpen(true));
        }
        head = head.child(
            div()
                .class("flex min-w-0 flex-1 items-center gap-2.5")
                .child(icon(device_icon(&s.device.kind)).class("size-6 shrink-0 text-kumo-default"))
                .child(el("h1").class("text-kumo-default font-semibold min-w-0 truncate text-2xl leading-8").text(s.device.name.clone()))
                .child(edit),
        );
    }
    if let Some(s) = s {
        head = head.child(power(v, cx, s));
    }
    cx.on_click("open-settings", Msg::OpenSettings);
    cx.tooltip("open-settings", "Settings");
    head = head.child(btn("open-settings", secondary_square("gear-six", "Settings")));
    let mut out = vec![head.into()];
    let Some(s) = s else { return out };

    if s.locked {
        out.push(blocked(cx));
    }
    if let Some(p) = v.problem() {
        cx.on_click("open-checks", Msg::ChecksOpen(true));
        cx.on_click("open-report", Msg::ReportOpen(true));
        let actions = vec![
            banner_btn("open-checks", Tone::Alert, banner_action(Tone::Alert, false, "Diagnostics", None, false, false)),
            banner_btn("open-report", Tone::Alert, banner_action(Tone::Alert, false, "Copy report", None, false, false)),
        ];
        out.push(banner(Tone::Alert, "warning-circle", &p, None, actions));
    }
    if let Some(r) = v.releases().first() {
        cx.on_click("view-notes", Msg::LogOpen(true));
        out.push(card(vec![action_row(&format!("Remote Host {} is available", r.version), None, vec![btn("view-notes", button("View update"))])]));
    }
    if !s.level_notice.is_empty() {
        out.push(level_notice(v, cx, s));
    }
    if s.level_offer.is_some() {
        out.push(level_offer(v, cx, s));
    }
    out.extend(people(cx, s));
    // What a banner above says already isn't said again.
    let state = if s.locked {
        "Blocked."
    } else if !s.paired {
        "Not paired."
    } else if !s.settings.allow_connections {
        "Stopped. Nobody can connect."
    } else if s.held {
        "Disconnected here. Nobody can connect until you reconnect."
    } else if s.streaming || s.terminal.as_ref().is_some_and(|t| t.active.is_some()) {
        "In use."
    } else if !s.connected && s.problem.is_some() {
        "Not reachable."
    } else if !s.connected {
        "Not reachable. Trying again."
    } else if s.engine_problem.is_some() {
        "Reachable. Nobody is connected."
    } else if s.ask_first {
        "Ready. Nobody is connected, and you're asked before each connection."
    } else {
        "Ready. Nobody is connected."
    };
    let mut status = vec![];
    if s.paired && s.settings.allow_connections && !s.locked {
        status.push(dot(s.connected && !s.held && s.engine_problem.is_none()).into());
    }
    status.push(text(state));
    let mut rows = vec![fact("Status", status)];
    if let Some(d) = s.dashboard.as_deref().filter(|_| s.paired) {
        cx.selectable("dashboard-origin");
        rows.push(fact("Dashboard", vec![keyed("dashboard-origin", span().class("min-w-0 truncate").text(d))]));
    }
    rows.extend(level_rows(v, cx, s));
    out.push(section("Connection", None, rows));

    let h = &v.health;
    let missing = if h.read { "Unknown" } else { "Measuring" };
    let engine = if s.engine_problem.is_some() {
        "Stopped by a problem"
    } else if s.streaming {
        "Streaming"
    } else if s.running {
        "Ready"
    } else {
        "Off"
    };
    let issues = v.issues();
    let tests = match issues {
        _ if v.checks.busy == Some("run") => "Testing".to_string(),
        None => "Not tested yet".into(),
        Some(0) => "All tests passed".into(),
        Some(1) => "1 issue".into(),
        Some(n) => format!("{n} issues"),
    };
    let three = || div().class("grid flex-1 grid-cols-3 gap-6 py-1");
    let detail = |label: &str, value: String| {
        div()
            .class("grid min-w-0 content-start gap-0.5 text-sm")
            .child(span().class("text-kumo-subtle").text(label))
            .child(span().class("tabular-nums").text(value))
    };
    out.push(section(
        "This computer",
        None,
        vec![
            row(vec![three()
                .child(meter("CPU", h.cpu, missing))
                .child(meter("Memory", h.memory, missing))
                .child(meter("Disk", h.disk, missing))
                .into()]),
            row(vec![three()
                .child(detail("Streaming engine", engine.into()))
                .child(detail("Running for", h.uptime.map_or_else(|| missing.to_string(), format_uptime)))
                .child(detail("Version", v.installed.clone()))
                .into()]),
            nav_row(cx, "open-diagnostics", "Diagnostics", &tests, issues.map(|n| n == 0), Msg::ChecksOpen(true)),
        ],
    ));
    // Blocked already: the banner says so and unlocks.
    if !s.locked {
        cx.on_click("lock", Msg::LockNow);
        cx.tooltip("lock", "Ends every connection now. It stays on after a restart.");
        let block = button("Block").icon("lock").aria_label("Block all connections").loading(v.busy == Some(Busy::Lock));
        out.push(card(vec![action_row("Block all connections until you unlock this computer", None, vec![btn("lock", block)])]));
    }
    out
}

/// "3 days 4 hours", in the two largest units.
fn format_uptime(seconds: u64) -> String {
    let unit = |n: u64, name: &str| format!("{n} {name}{}", if n == 1 { "" } else { "s" });
    let (d, h, m) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    match (d, h) {
        (0, 0) => unit(m, "minute"),
        (0, _) => format!("{} {}", unit(h, "hour"), unit(m, "minute")),
        _ => format!("{} {}", unit(d, "day"), unit(h, "hour")),
    }
}

fn format_clock((h, m): (u32, u32)) -> String {
    let (h12, ampm) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{h12}:{m:02} {ampm}")
}

fn format_date(iso: &str) -> Option<String> {
    let y: u32 = iso.get(0..4)?.parse().ok()?;
    let mo: usize = iso.get(5..7)?.parse().ok()?;
    let d: u32 = iso.get(8..10)?.parse().ok()?;
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    Some(format!("{} {d}, {y}", M.get(mo.checked_sub(1)?)?))
}

fn updates_section(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let u = &v.updates;
    let releases = v.releases();
    let error = if releases.is_empty() { u.check.as_ref().and_then(|c| c.error.clone()).unwrap_or_default() } else { String::new() };
    let state: Node = if !error.is_empty() {
        warning_line(&error)
    } else if let Some(r) = releases.first() {
        span()
            .class("flex items-center gap-2 text-sm font-medium text-kumo-default")
            .child(icon("arrow-circle-up").class("text-kumo-brand"))
            .text(format!("Remote Host {} is available", r.version))
            .into()
    } else if let Some(c) = &u.check {
        span()
            .class("flex items-center gap-2 text-sm font-medium text-kumo-default")
            .child(if c.blocked.is_some() { icon("warning-circle").class("text-kumo-warning") } else { icon("check-circle").class("text-kumo-success") })
            .text(c.blocked.clone().unwrap_or_else(|| "Up to date".into()))
            .into()
    } else {
        span().class("text-sm text-kumo-subtle").text("Checking").into()
    };
    let build = v
        .status
        .as_ref()
        .map(|s| s.build_channel.clone())
        .filter(|c| !c.is_empty())
        .or_else(|| u.check.as_ref().and_then(|c| c.build_channel.clone()))
        .unwrap_or_else(|| "development".into());
    let version = if !v.installed.is_empty() { Some(v.installed.clone()) } else { u.check.as_ref().map(|c| c.current.clone()) };
    let mut actions: Vec<Node> = vec![div().class("min-w-0 flex-1 py-1").child(state).into()];
    actions.extend(u.checked_at.map(|t| value(format!("Checked at {}", format_clock(t))).into()));
    if !releases.is_empty() {
        cx.on_click("view-notes", Msg::LogOpen(true));
        actions.push(btn("view-notes", button("View update")));
    } else if let Some(d) = v.downgrade() {
        cx.on_click("downgrade", Msg::DowngradeOpen(true));
        actions.push(btn("downgrade", button(&format!("Install {} from {}", d.version, channel_label(d.channel.as_deref().unwrap_or("stable"))))));
    }
    cx.on_click("check-updates", Msg::CheckNow);
    cx.tooltip("check-updates", "Check for updates");
    actions.push(btn("check-updates", secondary_square("arrow-clockwise", "Check for updates").loading(u.checking).disabled(u.checking).class("cursor-default")));
    section(
        "Updates",
        None,
        vec![
            fact(
                "Version",
                vec![span()
                    .class("inline-flex flex-wrap items-center gap-2")
                    .child(match version {
                        Some(v) if !v.is_empty() => text(v),
                        _ => span().class("text-kumo-subtle").text("Unknown").into(),
                    })
                    .child_opt((build != "stable").then(|| Badge::new(channel_label(&build)).variant(BadgeVariant::Info).render()))
                    .into()],
            ),
            control_row(actions),
        ],
    )
}

// ------------------------------------------------------------------ settings

/// A switch that applies at once. `grants` is the position that allows more, which waits until nobody is connected.
/// `stopped` is what else keeps it from being used.
#[allow(clippy::too_many_arguments)]
fn toggle(v: &HostView, cx: &mut Cx<Msg>, key: &str, label: &str, checked: bool, grants: bool, stopped: Option<&str>, msg: Msg) -> Node {
    let why = stopped.or_else(|| v.held_back(checked != grants).then_some(OCCUPIED));
    setting_row(cx, key, label, None, checked, why, msg)
}

fn settings(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let Some(s) = v.status.as_ref() else { return vec![] };
    let st = &s.settings;
    let general = vec![
        toggle(v, cx, "startup", "Start with Windows", s.startup, true, None, Msg::Startup),
        setting_row(cx, "keep-awake", "Keep this computer awake while plugged in", None, st.keep_awake, None, Msg::KeepAwake),
        toggle(v, cx, "notify", "Tell me when someone connects", st.notify_viewers, false, None, Msg::Notify),
    ];

    let view_only = s.level == "view";
    let off = view_only.then_some(WATCH_ONLY);
    let t = &s.transfer;
    let (clipboard, files) = (way(t.clipboard_in, t.clipboard_out), way(t.files_in, t.files_out));
    let mut people: Vec<Node> = prompts_row(v, cx, s).into_iter().collect();
    people.push(toggle(
        v,
        cx,
        "ask-first",
        "Ask me before each connection",
        st.ask_before_connect || s.temporary,
        false,
        s.temporary.then_some("Always on while this computer is paired for a limited time."),
        Msg::AskFirst,
    ));
    let other = |now: &str| if now == "off" { "both" } else { "off" };
    people.push(toggle(v, cx, "clipboard", "Copy and paste", clipboard != "off" && !view_only, true, off, Msg::Clipboard(other(clipboard))));
    people.push(toggle(v, cx, "files", "Send and receive files", files != "off" && !view_only, true, off, Msg::Files(other(files))));

    let mut out = vec![section("General", None, general), section("People who connect", None, people)];
    if s.paired {
        cx.on_click("unpair", Msg::UnpairOpen(true));
        out.push(section(
            "Pairing",
            None,
            vec![action_row(
                if s.temporary { "Paired for a limited time" } else { "Paired" },
                paired_with(cx, s),
                vec![btn("unpair", button("Unpair").icon("link-break"))],
            )],
        ));
    }
    out.push(updates_section(v, cx));
    cx.on_click("advanced", Msg::Advanced);
    let (label, caret) = if v.advanced { ("Hide advanced settings", "caret-up") } else { ("Show advanced settings", "caret-down") };
    out.push(div().child(btn("advanced", button(label).icon(caret))).into());
    if v.advanced {
        out.extend(advanced(v, cx, s, clipboard, files, view_only));
    }
    out
}

/// The dashboard's address, in full in its tooltip where the row cuts it short.
fn paired_with(cx: &mut Cx<Msg>, s: &Status) -> Option<Node> {
    let dashboard = s.dashboard.as_deref()?;
    cx.tooltip("paired-with", dashboard);
    Some(keyed("paired-with", value(dashboard)))
}

fn way(into: bool, out: bool) -> &'static str {
    match (into, out) {
        (true, true) => "both",
        (true, false) => "in",
        (false, true) => "out",
        _ => "off",
    }
}

fn advanced(v: &HostView, cx: &mut Cx<Msg>, s: &Status, clipboard: &str, files: &str, view_only: bool) -> Vec<Node> {
    let st = &s.settings;
    let mut allowed = vec![
        toggle(v, cx, "sound", "Hear this computer's sound", st.allow.audio, true, None, Msg::Sound),
        toggle(v, cx, "displays", "Switch between displays", st.allow.displays, true, None, Msg::Displays),
    ];
    // Going from both ways to one allows less. Any other change could allow more.
    let ways: [(&str, &str, &str, fn(&'static str) -> Msg); 2] =
        [("clipboard-way", "Copy and paste", clipboard, Msg::Clipboard), ("files-way", "Files", files, Msg::Files)];
    for (key, label, now, msg) in ways {
        if now != "off" && !view_only {
            let options = [("both", "Both ways"), ("in", "To this computer"), ("out", "From this computer")];
            let pick = segmented(cx, key, label, &options, now, |_| s.occupied && now != "both", OCCUPIED, msg);
            allowed.push(action_row(label, None, vec![pick]));
        }
    }
    let terminal = s.terminal.as_ref();
    let administrative = s.level == "administrative";
    let on = terminal.is_some_and(|t| t.allowed);
    let stopped = match terminal {
        Some(t) if t.editable && t.allowed => None,
        _ if !administrative => Some("Needs Administrative as the maximum access on Home."),
        Some(t) if t.elevated => Some("Off while Remote Host runs as administrator."),
        Some(t) if t.editable && t.supported => None,
        _ => Some(UNAVAILABLE),
    };
    cx.tooltip("terminal", "The dashboard's owner can run commands with your Windows account.");
    allowed.push(toggle(v, cx, "terminal", "Remote terminal with your Windows account", on, true, stopped, Msg::Terminal));
    let p = &s.power_settings;
    let stopped = view_only.then_some(WATCH_ONLY).or_else(|| (!p.editable || p.supported.is_empty()).then_some(UNAVAILABLE));
    allowed.push(toggle(v, cx, "power", "Restart, sleep or shut down this computer", !p.allowed.is_empty(), true, stopped, Msg::Power));
    allowed.push(toggle(v, cx, "wake-others", "Wake other computers on this network", st.wake_others, true, None, Msg::WakeOthers));
    cx.tooltip("share-health", "The dashboard shows processor and memory use and the Windows version.");
    allowed.push(toggle(v, cx, "share-health", "Share system details with the dashboard", st.share_health, true, None, Msg::ShareHealth));

    let vd = v.vd.unwrap_or_default();
    let stopped = if v.vd_busy {
        Some("Saving the last change.")
    } else if v.vd.is_none() {
        Some("Reading this setting.")
    } else {
        (!vd.supported).then_some(UNAVAILABLE)
    };
    let displays = vec![
        toggle(v, cx, "virtual-displays", "Let the dashboard add virtual displays", vd.dashboard, true, stopped, Msg::VdToggle),
        driver_row(v, cx, s),
    ];

    let keys = st.lock_shortcut.as_deref();
    let mut shortcut = vec![];
    if v.recording {
        cx.on_click("shortcut", Msg::ShortcutRecord(false));
        cx.on_blur("shortcut", Msg::ShortcutRecord(false));
        cx.on_key("shortcut", |k| {
            use remote_ui::kumo_native::ui::Key;
            match &k.key {
                Key::Escape => Some(Msg::ShortcutRecord(false)),
                Key::Char(c) => pressed_shortcut(c, k.ctrl, k.alt, k.shift).map(|s| Msg::Shortcut(Some(s))),
                _ => None,
            }
        });
        shortcut.push(btn("shortcut", button("Press the keys").aria_label("Press the keys for the shortcut, or Escape to cancel")));
    } else {
        if keys.is_some() {
            shortcut.push(unless_occupied(cx, s, "shortcut-remove", "Remove", button("Remove").variant(ButtonVariant::Ghost), Msg::Shortcut(None)));
        }
        let set = if keys.is_some() { "Change" } else { "Set" };
        shortcut.push(unless_occupied(cx, s, "shortcut", set, button(set), Msg::ShortcutRecord(true)));
    }
    let computer = vec![
        action_row(
            "Shortcut to block all connections",
            Some(value(if v.recording { "Ctrl or Alt with a letter or number" } else { keys.unwrap_or("Not set") }).into()),
            shortcut,
        ),
        action_row("Wake from the dashboard", Some(wakes(cx, s.wake.as_ref())), vec![]),
        action_row(
            "Update channel",
            None,
            vec![segmented(
                cx,
                "channel",
                "Update channel",
                &[("stable", "Stable"), ("dev", "Dev")],
                if st.update_channel.is_empty() { "stable" } else { &st.update_channel },
                |_| s.occupied,
                NOT_NOW,
                |c| Msg::Channel(c.to_string()),
            )],
        ),
    ];
    vec![section("Also allowed", None, allowed), section("Virtual displays", None, displays), section("This computer", None, computer)]
}

/// A button that waits until nobody is connected.
fn unless_occupied(cx: &mut Cx<Msg>, s: &Status, key: &str, label: &str, b: Button, msg: Msg) -> Node {
    if s.occupied {
        return with_reason(cx, key, label, NOT_NOW, btn(key, b.disabled(true)));
    }
    cx.on_click(key, msg);
    btn(key, b)
}

/// The pressed keys in the form src/main.rs `shortcut` reads: Ctrl or Alt, and a letter or a number.
fn pressed_shortcut(key: &str, ctrl: bool, alt: bool, shift: bool) -> Option<String> {
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    if !c.is_ascii_alphanumeric() || !(ctrl || alt) {
        return None;
    }
    let held: String = [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")].iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect();
    Some(format!("{held}{}", c.to_ascii_uppercase()))
}

/// Whether the dashboard can wake this computer. What stands in the way is the value's tooltip.
fn wakes(cx: &mut Cx<Msg>, wake: Option<&WakeStatus>) -> Node {
    let Some(adapters) = wake.and_then(|w| w.adapters.as_ref()) else { return value("Checking").into() };
    let (says, why) = if adapters.is_empty() {
        ("Can't be woken", "It isn't connected to a network by cable or Wi-Fi.")
    } else if !adapters.iter().any(|a| matches!(a.magic.as_str(), "enabled" | "unknown") && a.armed != Some(false)) {
        ("Can't be woken", "In Device Manager, let its network adapter wake the computer.")
    } else if wake.is_some_and(|w| w.fast_startup == Some(true)) {
        ("Works from sleep", "It may not work after a shutdown, because Fast Startup is on in Windows.")
    } else {
        return value("Works from sleep").into();
    };
    cx.tooltip("wake-state", why);
    cx.focusable("wake-state");
    keyed(
        "wake-state",
        span()
            .attr("aria-label", says)
            .class("flex shrink-0 items-center gap-1.5 rounded text-sm text-kumo-subtle outline-none focus-visible:ring-2 focus-visible:ring-kumo-brand")
            .text(says)
            .child(icon("info").class("size-4")),
    )
}

/// Kumo's segmented Radio, each option keyed `<key>-<value>`, or `<key>-<value>-off` while disabled. `label` names the
/// group for assistive tech. `why` is the tooltip of the disabled options and of the one in effect, which Tab reaches.
#[allow(clippy::too_many_arguments)]
fn segmented(cx: &mut Cx<Msg>, key: &str, label: &str, options: &[(&'static str, &str)], now: &str, disabled: impl Fn(&str) -> bool, why: &str, pick: impl Fn(&'static str) -> Msg) -> Node {
    let r = Radio::new(options.iter().map(|(v, l)| {
        let mut it = RadioItem::new(*l, *v);
        if disabled(v) {
            it = it.disabled();
        }
        it
    }).collect())
    .appearance(RadioAppearance::Segmented)
    .horizontal()
    .value(now);
    let mut group = remote_ui::radio(cx, key, r, |i| pick(options[i].0));
    if let Node::El(fieldset) = &mut group {
        for child in &mut fieldset.children {
            let Node::El(items) = child else { continue };
            items.attrs.push(("aria-label".into(), label.to_string()));
            for ((v, _), item) in options.iter().zip(&mut items.children) {
                if let (true, Node::El(item)) = (disabled(v), item) {
                    let off = format!("{key}-{v}-off");
                    cx.tooltip(&off, why);
                    item.attrs.push(("data-key".into(), off));
                }
            }
        }
    }
    if disabled(now) {
        return with_reason(cx, key, label, why, group);
    }
    if options.iter().any(|(v, _)| disabled(v)) {
        cx.tooltip(&format!("{key}-{now}"), why);
    }
    group
}

fn driver_row(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Node {
    let d = &v.driver;
    let state = match d.status.as_deref() {
        None => "Checking",
        Some("unavailable") => "Can't be managed here",
        Some("installed") => "Installed",
        Some("failed") => "Stopped working",
        Some("disabled") => "Turned off in Device Manager",
        Some("needs_restart") => "Needs a restart",
        Some("not_installed") => "Not installed",
        Some("not_supported") => "Not available",
        Some(_) => "Installed",
    };
    let installed = v.driver_installed();
    let mut actions = vec![];
    if d.status.as_deref() == Some("failed") {
        cx.on_click("driver-restart", Msg::DriverRestart);
        actions.push(btn("driver-restart", button("Restart driver").disabled(d.busy.is_some()).loading(d.busy == Some("restart"))));
    }
    if installed || d.status.as_deref() == Some("not_installed") {
        let label = if installed { "Uninstall" } else { "Install" };
        let b = button(label).disabled(d.busy.is_some()).loading(d.busy == Some("change"));
        actions.push(unless_occupied(cx, s, "driver-change", label, b, Msg::DriverChange));
    }
    // What the last change came to is a sentence, so it takes the row's line.
    if d.notice.is_empty() {
        action_row("Virtual display driver", Some(value(state).into()), actions)
    } else {
        action_row(&format!("Virtual display driver: {}", d.notice), None, actions)
    }
}

/// The most access anyone gets here, and what goes with it. Picking a level asks first (`level_dialog`), so the
/// control stays on the level in effect until it changes.
fn level_rows(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Vec<Node> {
    let options: Vec<_> = LEVELS.iter().map(|(level, label, _)| (*level, *label)).collect();
    let waiting = (s.level_saved != s.level).then(|| level_label(&s.level_saved));
    if let Some(saved) = waiting {
        cx.tooltip(&format!("access-{}", s.level), format!("Restart Remote Host to apply {saved}."));
    }
    let pick = segmented(cx, "access", "Maximum access", &options, &s.level, |level| level != s.level && !v.level_pickable(level), LOWER_ONLY, Msg::LevelAsk);
    // Side by side where both fit, the control under its label where they don't.
    let mut rows = vec![div()
        .class("flex min-h-[49px] flex-wrap items-center gap-x-4 gap-y-2 border-t border-kumo-hairline px-4 first:border-t-0")
        .class(if waiting.is_some() { "py-1.5" } else { "py-1" })
        .child(
            span()
                .class("flex flex-1 items-center gap-2 text-sm")
                .class(if waiting.is_some() { "min-w-72" } else { "min-w-28" })
                .text("Maximum access")
                .child_opt(waiting.map(|saved| Badge::new(format!("{saved} after restart")).variant(BadgeVariant::Info).render())),
        )
        .child(pick)
        .into()];
    if s.level_unlocked {
        cx.on_click("level-lock", Msg::LevelLock);
        cx.tooltip("level-lock", "Someone with control of this computer could undo it. Locking takes an administrator's permission from Windows.");
        rows.push(action_row(
            "Lowered, but not locked",
            None,
            vec![btn("level-lock", button("Lock").aria_label("Lock the maximum access").loading(v.level.locking))],
        ));
    }
    if s.narrowed() {
        rows.push(row(vec![warning_line("An earlier version turned some control off here. Choose the level again to turn it on.")]));
    }
    rows
}

/// Remote answers to Windows permission prompts, which only the Administrative level allows.
fn prompts_row(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Option<Node> {
    if s.level != "administrative" || !(s.permission_prompts || s.permission_prompts_available) {
        return None;
    }
    let on = s.permission_prompts;
    let (state, tip) = match (on, s.permission_prompts_ready) {
        (true, false) if s.connected => (Some("Waiting for the code"), "The owner enters the code in the dashboard. Lost the code? Turn this off and on again."),
        (true, false) => (Some("Not connected"), "It works again once this computer is connected to the dashboard."),
        _ => (None, "The owner can approve or deny them, and people with Administrative access can use them."),
    };
    let stopped = if v.busy == Some(Busy::Prompts) {
        Some("Waiting for Windows.")
    } else if !on && !s.connected {
        Some("Connect to the dashboard first.")
    } else {
        v.held_back(!on).then_some(OCCUPIED)
    };
    cx.tooltip("prompts", tip);
    let state = state.map(|state| {
        cx.tooltip("prompts-state", tip);
        keyed("prompts-state", span().class("inline-flex shrink-0").child(Badge::new(state).variant(BadgeVariant::Warning).render()))
    });
    Some(setting_row(cx, "prompts", "Answer Windows permission prompts remotely", state, on, stopped, Msg::Prompts))
}

/// What was tested and how it went: what needs attention first, then the rest.
fn diagnostics(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let c = &v.checks;
    let fixes = quick_fixes(v);
    let idle = c.busy.is_none();
    cx.focusable("page-heading");
    cx.on_click("open-report", Msg::ReportOpen(true));
    if idle {
        cx.on_click("run-checks", Msg::RunChecks);
        if !fixes.is_empty() {
            cx.on_click("fix-issues", Msg::FixQuick);
        }
    }
    let mut actions = vec![btn("open-report", button("Copy report").icon("copy"))];
    if !fixes.is_empty() {
        actions.push(btn("fix-issues", button("Fix issues").icon("wrench").loading(c.busy == Some("fix")).disabled(!idle)));
    }
    actions.push(btn("run-checks", primary("Run tests").icon("arrow-clockwise").loading(c.busy == Some("run")).disabled(!idle)));
    let meta = c.at.map(|t| format!("Tested at {}", format_clock(t)));
    let mut out = vec![remote_ui::page_heading(cx, "Diagnostics", meta, Some(Msg::ChecksOpen(false)), actions)];
    let Some(results) = &c.results else {
        let state = if idle { "The tests couldn't run" } else { "Testing" };
        out.push(card(vec![row(vec![span().class("text-sm").text(state).into()])]));
        return out;
    };
    let of = |wanted: &'static [&'static str]| results.iter().filter(move |t| wanted.contains(&t.status.as_str()));
    let groups: [(&str, Vec<&TestResult>); 3] = [
        ("Needs attention", of(&["fail"]).chain(of(&["warn"])).collect()),
        ("Passed", of(&["pass"]).collect()),
        ("Not tested", results.iter().filter(|t| !matches!(t.status.as_str(), "fail" | "warn" | "pass")).collect()),
    ];
    for (title, tests) in groups {
        if !tests.is_empty() {
            let rows = tests.into_iter().map(|t| test_row(cx, t, idle)).collect();
            out.push(section(title, None, rows));
        }
    }
    out
}

fn test_row(cx: &mut Cx<Msg>, t: &TestResult, idle: bool) -> Node {
    let ic = match t.status.as_str() {
        "pass" => icon("check-circle").class("text-kumo-success"),
        "warn" => icon("warning-circle").class("text-kumo-warning"),
        "fail" => icon("x-circle").class("text-kumo-danger"),
        _ => icon("minus-circle").class("text-kumo-subtle"),
    };
    // What is wrong is the result. A test that passed or didn't run has nothing to add to its name.
    let says = if matches!(t.status.as_str(), "warn" | "fail") && !t.detail.is_empty() { format!("{}: {}", t.title, t.detail) } else { t.title.clone() };
    let mut r = vec![span()
        .class("flex min-w-0 flex-1 items-start gap-2 py-1 text-sm text-kumo-default")
        .child(span().class("flex h-lh items-center").child(ic))
        .child(span().class("min-w-0").text(says))
        .into()];
    if let Some(f) = t.fix.as_ref().filter(|_| t.status != "pass") {
        let key = format!("fix-{}", t.id);
        if idle {
            cx.on_click(&key, if f.needs_confirmation { Msg::Ask(Some(f.clone())) } else { Msg::FixOne(f.id.clone()) });
        }
        r.push(btn(&key, sm(button(&f.label)).disabled(!idle)));
    }
    control_row(r)
}

/// A list or text that scrolls inside a dialog.
fn scroll_box(cx: &mut Cx<Msg>, key: &str, kids: Vec<Node>) -> Node {
    cx.scroll(key);
    div().attr("data-key", key).class("max-h-[min(50vh,380px)] overflow-y-auto rounded-lg bg-kumo-recessed ring ring-kumo-line").children(kids).into()
}

fn report_dialog(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    cx.on_click("report-cancel", Msg::ReportOpen(false));
    cx.on_click("report-copy", Msg::ReportCopy);
    cx.selectable("report-text");
    let body: Vec<Node> = match &v.report.text {
        // A blank line keeps its height.
        Some(t) => t.lines().map(|l| div().class("whitespace-pre-wrap break-words").class_if(l.is_empty(), "h-lh").text(l).into()).collect(),
        None => vec![div().class("text-kumo-subtle").text("Writing the report.").into()],
    };
    let shown = scroll_box(cx, "report-box", vec![keyed("report-text", div().class("grid grid-cols-1 px-4 py-3 text-sm text-kumo-default").children(body))]);
    dialog(
        cx,
        "report-dialog",
        DialogSize::Xl,
        DIALOG,
        Some(Msg::ReportOpen(false)),
        vec![
            dialog_heading("Copy report", Some(text("Names, addresses and secrets are replaced. Read it before you share it."))),
            shown,
            dialog_actions(vec![btn("report-cancel", button("Cancel")), btn("report-copy", primary("Copy").icon("copy").disabled(v.report.text.is_none()))]),
        ],
    )
}

fn level_notice(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Node {
    let lost = &s.level_notice;
    let many = lost.len() > 1;
    let b = v.level.notice_busy;
    cx.on_click("notice-keep", Msg::LevelNotice(false));
    cx.on_click("notice-allow", Msg::LevelNotice(true));
    cx.tooltip("notice-allow", "Windows asks for an administrator's permission. It applies when Remote Host restarts.");
    let error = (!v.level.notice_error.is_empty()).then(|| text(v.level.notice_error.clone()));
    banner(
        Tone::Alert,
        "shield-warning",
        &format!(
            "This computer now allows {} at most, so {} {} off for everyone",
            level_label(&s.level),
            lost.join(" and "),
            if many { "are" } else { "is" }
        ),
        error,
        vec![
            banner_btn("notice-keep", Tone::Alert, banner_action(Tone::Alert, false, &format!("Keep {}", level_label(&s.level)), None, b == Some(false), b.is_some())),
            banner_btn("notice-allow", Tone::Alert, banner_action(Tone::Alert, true, "Allow administrative control", None, b == Some(true), b.is_some())),
        ],
    )
}

fn level_offer(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Node {
    let offer = s.level_offer.as_deref().unwrap_or("control");
    let current = &s.level_saved;
    let b = v.level.offer_busy;
    cx.on_click("offer-keep", Msg::LevelOffer(false));
    cx.on_click("offer-apply", Msg::LevelOffer(true));
    // Allow applies the level without the dialog that explains it.
    cx.tooltip("offer-apply", level_hint(offer));
    let allows = match offer {
        "administrative" => " It allows full control, including administrator windows.",
        "control" => " It allows the keyboard, the mouse, copy and paste, and files.",
        _ => "",
    };
    let error = (!v.level.offer_error.is_empty()).then(|| text(v.level.offer_error.clone()));
    banner(
        Tone::Alert,
        "shield-warning",
        &format!("The installer chose {} instead of {}.{allows}", level_label(offer), level_label(current)),
        error,
        vec![
            banner_btn("offer-keep", Tone::Alert, banner_action(Tone::Alert, false, &format!("Keep {}", level_label(current)), None, b == Some(false), b.is_some())),
            banner_btn("offer-apply", Tone::Alert, banner_action(Tone::Alert, true, &format!("Allow {}", level_label(offer)), None, b == Some(true), b.is_some())),
        ],
    )
}

// ------------------------------------------------------------------ setup

fn setup(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let (Some(s), Some(st)) = (v.status.as_ref(), v.setup.as_ref()) else { return div().into() };
    let step = st.step;
    cx.focusable("setup-heading");
    let sec = el("section").class("mx-auto grid w-full max-w-xl gap-5").child(
        div()
            .class("grid gap-1")
            .child(el("p").class("text-sm text-kumo-subtle").text(format!("Step {} of {}", step + 1, SETUP_STEPS.len())))
            // Focused when the step changes, so a screen reader says it.
            .child(keyed("setup-heading", el("h1").class("w-fit rounded-sm text-xl font-semibold outline-none").text(SETUP_STEPS[step]))),
    );
    let mut form = el("form").class("grid gap-5");
    match step {
        0 => {
            cx.on_submit("setup-name", Msg::SetupNext);
            form = form.child(field(cx, "setup-name", Some(text("Name")), &st.name, None, "", None, st.busy, Msg::SetupName));
        }
        1 => {
            form = form.child(card(vec![if s.paired {
                action_row("Paired", paired_with(cx, s), vec![])
            } else {
                let mut pair = btn("setup-pair", primary("Pair").icon("link").disabled(s.held));
                if s.held {
                    pair = with_reason(cx, "setup-pair", "Pair", if s.locked { LOCKED } else { "Reconnect on Home first." }, pair);
                } else {
                    cx.on_click("setup-pair", Msg::PairOpen(true));
                    cx.tooltip("setup-pair", "No dashboard yet? Install Remote Server on a computer that stays on. It can be this one.");
                }
                action_row("Use the pairing code from your dashboard", None, vec![pair])
            }]));
        }
        _ => {
            let saving = st.busy.then_some("Saving.");
            form = form.child(card(vec![
                setting_row(cx, "setup-startup", "Start with Windows", None, v.setup_startup(), saving, Msg::SetupStartup),
                setting_row(cx, "setup-awake", "Keep this computer awake while plugged in", None, v.setup_awake(), saving, Msg::SetupAwake),
            ]));
        }
    }
    if !st.error.is_empty() {
        form = form.child(el("p").class("text-sm text-kumo-danger").text(st.error.clone()));
    }
    let mut actions = div().class("flex items-center gap-2 border-t border-kumo-line pt-4");
    if step > 0 {
        cx.on_click("setup-back", Msg::SetupBack);
        actions = actions.child(btn("setup-back", button("Back").disabled(st.busy)));
    }
    cx.on_click("setup-next", Msg::SetupNext);
    let next = match step {
        1 if !s.paired => button("Skip for now"),
        2 => primary("Finish"),
        _ => primary("Continue"),
    };
    form = form.child(actions.child(div().class("flex-1")).child(btn("setup-next", next.loading(st.busy).disabled(v.setup_blocked()))));
    sec.child(form).into()
}

// ------------------------------------------------------------------ dialogs

const UNLOCK: (&str, &str) = ("Unlock this computer?", "People with access can connect again, if connections are allowed.");

fn dialogs(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    const RESTARTS: &str = "Remote Host restarts, which ends the connection to this computer.";
    let mut out = vec![];
    let s = v.status.as_ref();
    let occupied = s.is_some_and(|s| s.occupied);
    let u = &v.updates;
    if u.log_open {
        out.push(update_log(v, cx));
    }
    if u.downgrade_open {
        let d = v.downgrade();
        cx.on_click("downgrade-cancel", Msg::DowngradeOpen(false));
        cx.on_click("downgrade-install", Msg::InstallDowngrade);
        out.push(dialog(
            cx,
            "downgrade-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::DowngradeOpen(false)),
            vec![
                dialog_heading(&format!("Install the older version{}?", d.map_or(String::new(), |d| format!(" {}", d.version))), occupied.then(|| text(RESTARTS))),
                dialog_actions(vec![btn("downgrade-cancel", button("Cancel")), btn("downgrade-install", primary("Install").loading(u.installing))]),
            ],
        ));
    }
    if u.confirm_open {
        let latest = u.shown.first();
        cx.on_click("confirm-cancel", Msg::ConfirmOpen(false));
        cx.on_click("confirm-update", Msg::InstallLatest);
        out.push(dialog(
            cx,
            "confirm-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::ConfirmOpen(false)),
            vec![
                dialog_heading(&format!("Update to {}?", latest.map_or("the latest version".to_string(), |r| r.version.clone())), occupied.then(|| text(RESTARTS))),
                dialog_actions(vec![btn("confirm-cancel", button("Cancel")), btn("confirm-update", primary("Update").loading(u.installing))]),
            ],
        ));
    }
    if v.level.open {
        out.push(level_dialog(v, cx));
    }
    if v.level.offer_removal {
        cx.on_click("removal-keep", Msg::OfferRemoval(false));
        cx.on_click("removal-remove", Msg::RemoveDriver);
        out.push(dialog(
            cx,
            "removal-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::OfferRemoval(false)),
            vec![
                dialog_heading(
                    "Remove the virtual display driver?",
                    Some(text("Without it nobody can stream from this computer while it has no monitor. You can install it again in Settings.")),
                ),
                dialog_actions(vec![btn("removal-keep", button("Keep it").disabled(v.level.removing)), btn("removal-remove", destructive("Remove driver").loading(v.level.removing))]),
            ],
        ));
    }
    if v.stop_open {
        cx.on_click("stop-cancel", Msg::StopCancel);
        cx.on_click("stop-confirm", Msg::Connections);
        out.push(dialog(
            cx,
            "stop-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::StopCancel),
            vec![
                dialog_heading("Stop connections?", Some(text("This disconnects everyone, and nobody can connect until someone selects Start on this computer."))),
                dialog_actions(vec![btn("stop-cancel", button("Cancel")), btn("stop-confirm", destructive("Stop").loading(v.busy == Some(Busy::Connections)))]),
            ],
        ));
    }
    if v.report.open {
        out.push(report_dialog(v, cx));
    }
    if let Some(f) = &v.checks.asking {
        let (title, desc, confirm) = match f.id.as_str() {
            "clear-pairing" => (
                "Forget this pairing?",
                "This computer deletes its credential for the dashboard. Remove it from the dashboard's device list too, then pair again.",
                "Forget",
            ),
            "unlock" => (UNLOCK.0, UNLOCK.1, "Unlock"),
            _ => (f.label.as_str(), "", f.label.as_str()),
        };
        cx.on_click("ask-cancel", Msg::Ask(None));
        cx.on_click("ask-confirm", Msg::AskConfirm);
        let b = if f.id == "unlock" { primary(confirm) } else { destructive(confirm) };
        out.push(dialog(
            cx,
            "ask-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::Ask(None)),
            vec![dialog_heading(title, (!desc.is_empty()).then(|| text(desc))), dialog_actions(vec![btn("ask-cancel", button("Cancel")), btn("ask-confirm", b)])],
        ));
    }
    if v.pair_open {
        out.push(pair_dialog(v, cx));
    }
    if v.edit_open {
        out.push(edit_dialog(v, cx));
    }
    if v.unlock_open {
        cx.on_click("unlock-cancel", Msg::UnlockOpen(false));
        cx.on_click("unlock-confirm", Msg::UnlockConfirm);
        out.push(dialog(
            cx,
            "unlock-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::UnlockOpen(false)),
            vec![
                dialog_heading(UNLOCK.0, Some(text(UNLOCK.1))),
                dialog_actions(vec![
                    btn("unlock-cancel", button("Cancel")),
                    btn("unlock-confirm", primary("Unlock").icon("lock-open").loading(v.busy == Some(Busy::Lock))),
                ]),
            ],
        ));
    }
    if v.unpair_open {
        let offline = s.is_none_or(|s| !s.connected);
        cx.on_click("unpair-cancel", Msg::UnpairOpen(false));
        cx.on_click("unpair-confirm", Msg::UnpairConfirm);
        out.push(dialog(
            cx,
            "unpair-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::UnpairOpen(false)),
            vec![
                dialog_heading(
                    "Unpair this computer?",
                    Some(text(if offline {
                        "This computer will unpair now and notify the dashboard when it is reachable."
                    } else {
                        "This dashboard will lose access to this computer."
                    })),
                ),
                dialog_actions(vec![btn("unpair-cancel", button("Cancel")), btn("unpair-confirm", destructive("Unpair").loading(v.busy == Some(Busy::Unpair)))]),
            ],
        ));
    }
    // Above everything else: someone waits for the answer, and time runs out.
    if let Some(p) = &v.consent.prompt {
        out.push(consent(v, cx, p));
    }
    out
}

fn consent(v: &HostView, cx: &mut Cx<Msg>, p: &Prompt) -> Node {
    let c = &v.consent;
    let left = (p.expires_at - c.now).ceil().max(0.0) as u64;
    // The request is part of every key, so a press or an action meant for one never lands on the next.
    let key = |part: &str| format!("consent-{part}-{}", p.id);
    let (refuse, allow, clipboard, elevated) = (key("refuse"), key("allow"), key("clipboard"), key("elevated"));
    cx.on_click(&refuse, Msg::ConsentAnswer(p.id.clone(), false));
    cx.on_click(&allow, Msg::ConsentAnswer(p.id.clone(), true));
    let mut kids = vec![
        dialog_title(&format!("Allow {} to connect?", p.viewer)),
        el("p")
            .class("text-sm text-kumo-subtle")
            .text(format!(
                "{} Refused automatically in {left} seconds.",
                if p.access == "control" { "They will see your screen and can use your keyboard and mouse." } else { "They will see your screen." }
            ))
            .into(),
    ];
    if p.clipboard || p.elevated {
        let mut g = div().class("grid gap-2");
        if p.clipboard {
            cx.on_click(&clipboard, Msg::ConsentClipboard(p.id.clone()));
            g = g.child(keyed(&clipboard, Checkbox::new("Allow clipboard").checked(c.clipboard).render()));
        }
        if p.elevated {
            cx.on_click(&elevated, Msg::ConsentElevated(p.id.clone()));
            g = g.child(keyed(&elevated, Checkbox::new("Allow input in administrator windows").checked(c.elevated).render()));
        }
        kids.push(g.into());
    }
    if !c.error.is_empty() {
        kids.push(el("p").class("m-0 text-sm text-kumo-danger").text(c.error.clone()).into());
    }
    kids.push(dialog_actions(vec![btn(&refuse, button("Refuse")), btn(&allow, primary("Allow"))]));
    dialog(cx, &key("dialog"), DialogSize::Base, "grid gap-4 p-6", Some(Msg::ConsentAnswer(p.id.clone(), false)), kids)
}

fn note_text(parts: &[notes::Inline]) -> Vec<Node> {
    parts
        .iter()
        .map(|p| if p.code { el("code").class("rounded bg-kumo-tint px-1 py-px font-mono text-[0.9em]").text(p.text.clone()).into() } else { text(p.text.clone()) })
        .collect()
}

fn release_notes(markdown: &str) -> Node {
    let blocks = notes::parse(markdown);
    if blocks.is_empty() {
        return el("p").class("m-0 text-sm text-kumo-subtle").text("No notes for this release.").into();
    }
    let mut d = div().class("grid gap-2 text-sm text-kumo-default");
    for b in blocks {
        d = d.child(match b {
            notes::Block::Heading(t) => el("h4").class("m-0 pt-1 text-base font-semibold").children(note_text(&t)),
            notes::Block::Paragraph(t) => el("p").class("m-0").children(note_text(&t)),
            notes::Block::List(items) => el("ul")
                .class("m-0 grid gap-1 pl-5")
                .children(items.iter().map(|i| el("li").children(note_text(i)))),
        });
    }
    d.into()
}

fn update_log(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let u = &v.updates;
    let latest = u.shown.first();
    let installable = v.updates.check.as_ref().is_some_and(|c| c.installable == Some(true));
    cx.scroll("release-log");
    let mut log = el("div").attr("data-key", "release-log").class("max-h-[min(50vh,380px)] overflow-y-auto rounded-lg bg-kumo-recessed ring ring-kumo-line");
    for (i, r) in u.shown.iter().enumerate() {
        log = log.child(
            el("section")
                .class("grid gap-2 border-t border-kumo-hairline px-4 py-3 first:border-t-0")
                .child(
                    div()
                        .class("flex flex-wrap items-center gap-2")
                        .child(el("h3").class("m-0 text-base font-semibold text-kumo-default").text(r.name.clone()))
                        .child_opt((i == 0).then(|| Badge::new("Latest").variant(BadgeVariant::Info).render()))
                        .child(span().class("flex-1"))
                        .child_opt(r.published_at.as_deref().and_then(format_date).map(|d| span().class("text-sm text-kumo-subtle").text(d))),
                )
                .child(release_notes(&r.notes)),
        );
    }
    cx.on_click("log-github", Msg::OpenRelease);
    cx.on_click("log-close", Msg::LogOpen(false));
    cx.on_click("log-update", Msg::ConfirmOpen(true));
    let mut actions = div().class("flex flex-wrap items-center gap-2");
    if latest.is_some() {
        actions = actions.child(btn("log-github", button("View on GitHub").variant(ButtonVariant::Ghost)));
    }
    actions = actions.child(div().class("flex-1")).child(btn("log-close", button(if installable { "Cancel" } else { "Close" })));
    if installable {
        actions = actions.child(btn("log-update", primary("Update").icon("download-simple")));
    }
    dialog(
        cx,
        "log-dialog",
        DialogSize::Lg,
        DIALOG,
        Some(Msg::LogOpen(false)),
        vec![
            dialog_title(&latest.map_or("Update available".into(), |r| format!("Remote Host {} is available", r.version))),
            log.into(),
            actions.into(),
        ],
    )
}

fn level_dialog(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let s = v.status.as_ref();
    let current = s.map_or("control", |s| s.level.as_str());
    let waiting = s.filter(|s| s.level_saved != s.level).map_or(current, |s| s.level_saved.as_str());
    let occupied = s.is_some_and(|s| s.occupied);
    let same = v.level.choice == waiting && !s.is_some_and(Status::narrowed);
    let raises = level_rank(&v.level.choice) >= level_rank(waiting);
    let r = Radio::new(LEVELS.iter().map(|(val, label, hint)| RadioItem::new(*label, *val).description(*hint)).collect()).appearance(RadioAppearance::Card).value(&v.level.choice);
    let n = remote_ui::radio(cx, "level", r, |i| Msg::LevelChoice(LEVELS[i].0));
    cx.on_click("level-cancel", Msg::LevelCancel);
    cx.on_click("level-save", Msg::LevelChange);
    dialog(
        cx,
        "level-dialog",
        DialogSize::Lg,
        DIALOG,
        Some(Msg::LevelCancel),
        vec![
            dialog_heading(
                "What may people do on this computer?",
                Some(text(if same && waiting != current {
                    "This is saved already and applies after Remote Host restarts."
                } else if occupied {
                    "While someone is connected you can only choose a lower level. It applies at once and ends connections it doesn't allow."
                } else {
                    "This applies to everyone who connects. A lower level applies at once, a higher one after Remote Host restarts."
                })),
            ),
            n,
            dialog_actions(vec![
                btn("level-cancel", button("Cancel")),
                btn("level-save", primary("Change").loading(v.level.busy).disabled(same || (occupied && raises))),
            ]),
        ],
    )
}

fn pair_dialog(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let p = &v.pair;
    let dashboard = v.status.as_ref().and_then(|s| s.dashboard.clone());
    let dismiss = (!p.busy).then_some(Msg::PairOpen(false));
    let kids: Vec<Node> = if let Some(c) = &p.checked {
        cx.on_click("pair-back", Msg::PairBack);
        cx.on_click("pair-confirm", Msg::PairConfirm);
        cx.selectable("pair-origin");
        let mut k = vec![
            dialog_heading(
                &format!("Pair with {}?", c.host),
                Some(text("Pair only with a dashboard you trust. People with access to it can control this computer.")),
            ),
            keyed(
                "pair-origin",
                div().class("rounded-lg bg-kumo-recessed px-4 py-3 ring ring-kumo-line").child(span().class("font-mono text-base break-all text-kumo-default").text(c.origin.clone())),
            ),
        ];
        if p.from_link {
            k.push(
                el("p")
                    .class("m-0 text-sm text-kumo-subtle")
                    .text("Only continue if you just chose Pair on this device in your dashboard. Any web page can open a pairing link.")
                    .into(),
            );
        }
        if let Some(d) = dashboard.filter(|d| *d != c.origin) {
            k.push(el("p").class("m-0 text-sm text-kumo-subtle").text(format!("It replaces {d}.")).into());
        }
        k.push(dialog_actions(vec![btn("pair-back", button("Back")), btn("pair-confirm", primary("Pair").loading(p.busy))]));
        k
    } else {
        cx.on_click("pair-cancel", Msg::PairOpen(false));
        cx.on_click("pair-continue", Msg::PairCheck);
        cx.on_submit("pair-code", Msg::PairCheck);
        let error = (!p.error.is_empty()).then_some(p.error.as_str());
        vec![
            dialog_title("Pair this computer"),
            el("form").child(field(cx, "pair-code", Some(text("Pairing code from Add device in your dashboard")), &p.text, Some("RMT1-"), "font-mono", error, false, Msg::PairText)).into(),
            dialog_actions(vec![btn("pair-cancel", button("Cancel")), btn("pair-continue", primary("Continue").loading(p.busy))]),
        ]
    };
    dialog(cx, "pair-dialog", DialogSize::Lg, DIALOG, dismiss, kids)
}

fn edit_dialog(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let e = &v.edit;
    let system = v.status.as_ref().map(|s| s.system_name.clone()).unwrap_or_default();
    cx.on_input("edit-name", &e.name, Msg::EditName);
    cx.on_submit("edit-name", Msg::EditSave);
    cx.on_click("edit-restore", Msg::EditRestore);
    cx.tooltip("edit-restore", "Restore device name");
    cx.on_click("edit-cancel", Msg::EditOpen(false));
    cx.on_click("edit-save", Msg::EditSave);
    let error = (!e.error.is_empty()).then_some(e.error.as_str());
    let restore = Button { variant: ButtonVariant::Ghost, size: Size::Sm, shape: remote_ui::kumo::components::ButtonShape::Square, aria_label: Some("Restore device name".into()), disabled: e.name == system, ..Default::default() }
        .icon_el(icon("arrow-counter-clockwise").class("size-4"));
    let group = div()
        .class("relative w-full cursor-text border-0 bg-kumo-control text-kumo-default ring ring-kumo-line outline-none h-9 rounded-lg text-base overflow-hidden px-0 flex items-center gap-0 focus-within:ring-[1.5px] focus-within:ring-kumo-focus/50")
        .class_if(error.is_some(), "ring-kumo-danger")
        .state_if(cx.is_focused("edit-name"), States::FOCUS)
        .child(
            el("input")
                .attr("type", "text")
                .attr("value", e.name.clone())
                .attr("data-key", "edit-name")
                .class("text-kumo-default text-base flex h-full min-w-0 grow items-center rounded-none border-0 bg-transparent font-sans px-3 pr-2 text-ellipsis relative z-1 shadow-none outline-none"),
        )
        .child(div().class("relative z-[1] flex shrink-0 items-center gap-1.5 text-kumo-subtle text-base order-1 pl-0 pr-1").child(btn("edit-restore", restore)));
    let mut name_field = div()
        .class("grid gap-2")
        .child(el("label").class("m-0 text-base font-medium text-kumo-default select-none").child(span().class("inline-flex items-center gap-1").child(required("Name"))))
        .child(group);
    if let Some(err) = error {
        name_field = name_field.child(div().attr("role", "alert").class("text-sm leading-snug text-kumo-danger col-span-full basis-full").text(err));
    }
    let mut grid = div().attr("role", "radiogroup").class("grid grid-cols-5 gap-2");
    let tab_stop = DEVICE_ICONS.iter().position(|item| e.kind == item.0).unwrap_or(0);
    for (i, (kind, label, ic)) in DEVICE_ICONS.iter().enumerate() {
        let selected = e.kind == *kind;
        let key = format!("icon-{kind}");
        cx.on_radio(&key, i == tab_stop, Msg::EditKind(kind));
        cx.on_key(&key, move |k| {
            use remote_ui::kumo_native::ui::Key;
            let step: i32 = match k.key {
                Key::Right => 1,
                Key::Left => -1,
                Key::Down => 5,
                Key::Up => -5,
                _ => return None,
            };
            let next = (i as i32 + step).rem_euclid(DEVICE_ICONS.len() as i32) as usize;
            Some(Msg::EditKind(DEVICE_ICONS[next].0))
        });
        grid = grid.child(keyed(
            &key,
            el("button")
                .attr("type", "button")
                .attr("role", "radio")
                .attr("aria-checked", if selected { "true" } else { "false" })
                .class("flex flex-col items-center gap-1.5 rounded-lg px-1 pt-3 pb-2.5 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-kumo-brand")
                .class(if selected { "bg-kumo-tint text-kumo-default ring-2 ring-kumo-brand" } else { "bg-kumo-base text-kumo-subtle ring ring-kumo-line hover:bg-kumo-tint" })
                .child(icon(ic).class("size-5 text-kumo-default"))
                .text(*label),
        ));
    }
    dialog(
        cx,
        "edit-dialog",
        DialogSize::Lg,
        DIALOG,
        Some(Msg::EditOpen(false)),
        vec![
            dialog_title("Edit device"),
            el("form")
                .class("grid gap-5")
                .child(name_field)
                .child(div().class("grid gap-1.5").child(span().class("text-sm font-medium text-kumo-default").child(required("Icon"))).child(grid))
                .into(),
            dialog_actions(vec![btn("edit-cancel", button("Cancel")), btn("edit-save", primary("Save").loading(e.saving))]),
        ],
    )
}
