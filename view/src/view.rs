//! What the window draws for the current state. Class strings follow what Kumo renders for the earlier web window,
//! so both look the same.

use crate::*;
use crate::info::about;
use remote_ui::kumo::components::{
    input_classes, Badge, BadgeVariant, Button, ButtonVariant, Checkbox, Field, Radio, RadioAppearance, RadioItem, Size,
};
use remote_ui::kumo::node::{div, el, icon, span, Component, Node, States};
use remote_ui::kumo_native::ui::{keyed, Cx};
use remote_ui::{
    action_row, appearance_row, banner, banner_action, banner_btn, btn, button, card, closable_banner, control_row, destructive, dialog, dialog_actions, dialog_heading,
    dialog_title, ends, fact, format_uptime, ghost_icon, icon_button, nav_row, primary, quiet, required, row, row_actions, row_icon, section, setting_row, title_bar, value,
    warning_line, with_reason, Appearance, DialogSize, Mark, TitleMsgs, Tone, UpdateState, Updates,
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
    let title = if s.is_some_and(|s| s.build_channel == "dev") { "Remote Connect (Dev)" } else { "Remote Connect" };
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
    let main_key = if v.checks.open { "main-diagnostics" } else if v.settings_open { "main-settings" } else { "main-home" };
    cx.scroll(main_key);
    let main = el("main")
        .attr("data-key", main_key)
        .attr("data-kumo-scrollbar", "stable-both")
        .class("grid min-h-0 flex-1 grid-cols-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8");
    let mut items: Vec<Node> = vec![];
    if v.checks.open {
        items.extend(diagnostics(v, cx));
    } else if show_setup {
        items.extend(s.filter(|s| s.locked).map(|_| blocked(cx)));
        items.push(setup(v, cx));
        items.extend(s.and_then(|s| people(cx, s)));
    } else if v.settings_open {
        cx.focusable("page-heading");
        items.push(remote_ui::page_heading(cx, "Settings", Some(Msg::BackHome), vec![]));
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
        "All connections are blocked",
        None,
        vec![banner_btn("banner-unlock", Tone::Error, banner_action(Tone::Error, false, "Unlock", None, false, false))],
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
        let end = btn(&key, ends("Disconnect").aria_label(&format!("Disconnect {}", p.name)));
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
        let end = btn("end-terminal", ends("End terminal").aria_label(&format!("End {}'s terminal", a.owner)));
        rows.push(person(&a.owner, Some(("Terminal", BadgeVariant::Warning)), Some(end)));
    }
    (!rows.is_empty()).then(|| section("Connected now", None, rows))
}

// ------------------------------------------------------------------ home

/// Whether people can't connect because the dashboard can't be reached. Reconnect tries again at once.
fn unreachable(s: &Status) -> bool {
    s.paired && !s.connected && !s.held && !s.locked
}

/// The one button for whether people can connect: Pair first, then Start or Stop. Both work without the dashboard too:
/// they take effect here. None while everything is blocked, as the banner's Unlock comes first then.
fn power(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Option<Node> {
    if s.locked {
        return None;
    }
    if let Some(Busy::Connections(on)) = v.busy {
        return Some(btn("power", button(if on { "Starting" } else { "Stopping" }).loading(true).disabled(true)));
    }
    let (says, msg, b) = if s.held {
        ("Reconnect to the dashboard", Msg::Reconnect, primary("Reconnect").loading(v.busy == Some(Busy::Reconnect)))
    } else if !s.paired {
        ("Pair with a dashboard", Msg::PairOpen(true), primary("Pair"))
    } else if s.settings.allow_connections {
        ("Stop connections to this computer", Msg::StopAsk, ends("Stop"))
    } else {
        ("Start connections to this computer", Msg::Connections, primary("Start"))
    };
    if !(s.held && v.busy == Some(Busy::Reconnect)) {
        cx.on_click("power", msg);
    }
    Some(btn("power", b.aria_label(says)))
}

/// Whether people can connect, in one or two words. What a banner says already isn't said again.
fn state(v: &HostView, s: &Status) -> (Mark, &'static str, Option<&'static str>) {
    if s.locked {
        (Mark::Bad, "Blocked", None)
    } else if let Some(Busy::Connections(on)) = v.busy {
        (Mark::Idle, if on { "Starting" } else { "Stopping" }, None)
    } else if !s.paired {
        (Mark::Warn, "Not paired", None)
    } else if s.held {
        (Mark::Bad, "Disconnected", Some("Nobody can connect until you choose Reconnect."))
    } else if !s.settings.allow_connections {
        (Mark::Bad, "Stopped", Some("Nobody can connect until you choose Start."))
    } else if !s.connected && (s.retrying || s.problem.is_none()) {
        (Mark::Idle, "Connecting", None)
    } else if !s.connected {
        (Mark::Bad, "Not reachable", None)
    } else if v.people() > 0 {
        (Mark::Good, "In use", None)
    } else if s.engine_problem.is_some() {
        (Mark::Warn, "Needs attention", None)
    } else if s.ask_first {
        (Mark::Good, "Ready", Some("You're asked before each connection."))
    } else {
        (Mark::Good, "Ready", None)
    }
}

fn home(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let Some(s) = v.status.as_ref() else { return vec![] };
    let mut edit = btn("edit-device", ghost_icon(icon("pencil-simple"), "Edit device").disabled(s.occupied));
    if s.occupied {
        edit = with_reason(cx, "edit-device", "Edit device", NOT_NOW, edit);
    } else {
        cx.on_click("edit-device", Msg::EditOpen(true));
        cx.tooltip("edit-device", "Edit");
    }
    cx.on_click("open-settings", Msg::OpenSettings);
    cx.tooltip("open-settings", "Settings");
    let mut out = vec![
        div()
            .class("flex min-h-9 items-center gap-2")
            .child(
                div()
                    .class("flex min-w-0 flex-1 items-center gap-2.5")
                    .child(icon(device_icon(&s.device.kind)).class("size-6 shrink-0 text-kumo-default"))
                    .child(el("h1").class("text-kumo-default font-semibold min-w-0 truncate text-2xl leading-8").text(s.device.name.clone()))
                    .child(edit),
            )
            .child_opt(power(v, cx, s))
            .child(btn("open-settings", icon_button("gear-six", "Settings")))
            .into(),
    ];

    if s.locked {
        out.push(blocked(cx));
    }
    if let Some(p) = v.problem().filter(|_| !v.problem_hidden()) {
        cx.on_click("open-checks", Msg::ChecksOpen(true));
        let mut actions = vec![banner_btn("open-checks", Tone::Alert, banner_action(Tone::Alert, false, "Diagnostics", None, false, false))];
        if unreachable(s) {
            let trying = v.busy == Some(Busy::Reconnect);
            if !trying {
                cx.on_click("reconnect", Msg::Reconnect);
            }
            actions.push(banner_btn("reconnect", Tone::Alert, banner_action(Tone::Alert, true, "Reconnect", None, trying, trying)));
        }
        // What happened, then what to do about it.
        let (title, then) = p.split_once(". ").unwrap_or((p.trim_end_matches('.'), ""));
        let then = (!then.is_empty()).then(|| text(then));
        out.push(if v.problem_closable() {
            closable_banner(cx, "close-problem", Msg::HideProblem(p.clone()), Tone::Alert, "warning-circle", title, then, actions)
        } else {
            banner(Tone::Alert, "warning-circle", title, then, actions)
        });
    }
    if let Some(version) = v.update_shown() {
        cx.on_click("view-notes", Msg::LogOpen(true));
        let view = banner_btn("view-notes", Tone::Info, banner_action(Tone::Info, false, "View update", None, false, false));
        let title = format!("Remote Connect {version} is available");
        out.push(closable_banner(cx, "close-update", Msg::HideUpdate(version.into()), Tone::Info, "arrow-circle-up", &title, None, vec![view]));
    }
    if !s.level_notice.is_empty() {
        out.push(level_notice(v, cx, s));
    }
    if s.level_offer.is_some() {
        out.push(level_offer(v, cx, s));
    }
    out.extend(people(cx, s));

    let (mark, words, more) = state(v, s);
    // The emergency stop: at once, and it stays on after a restart. The banner undoes it.
    let block = (s.paired && !s.locked).then(|| {
        cx.on_click("lock", Msg::LockNow);
        cx.tooltip("lock", "Ends every connection now. It stays on after a restart.");
        let b = destructive("Block all").aria_label("Block all connections").loading(v.busy == Some(Busy::Lock));
        row_actions(vec![btn("lock", b)], vec![])
    });
    let status = remote_ui::state(cx, "status", mark, words, more);
    let up = s.paired && s.connected && s.settings.allow_connections && !s.held && !s.locked;
    let uptime = s.availability_seconds.filter(|_| up).map_or_else(|| "0 minutes".into(), |n| format_uptime(n.saturating_add(v.uptime_read_at.elapsed().as_secs())));
    let (mark, tests) = match v.issues() {
        _ if v.checks.busy == Some("run") => (Mark::Idle, "Testing".to_string()),
        None => (Mark::Idle, "Not tested".into()),
        Some(0) => (Mark::Good, "No issues".into()),
        Some(1) => (Mark::Warn, "1 issue".into()),
        Some(n) => (Mark::Warn, format!("{n} issues")),
    };
    let mut computer = vec![
        fact("Status", vec![status], block),
        fact("Connected people", vec![text(v.people().to_string())], None),
        fact("Uptime", vec![text(uptime)], None),
    ];
    let mut access = level_rows(v, cx, s);
    let mut connection = vec![];
    if let Some(d) = s.dashboard.as_deref().filter(|_| s.paired) {
        cx.selectable("dashboard-origin");
        cx.tooltip("dashboard-origin", d);
        cx.on_click("home-unpair", Msg::UnpairOpen(true));
        cx.on_click("open-dashboard", Msg::OpenDashboard);
        cx.tooltip("open-dashboard", "Open");
        connection.push(fact(
            "Dashboard",
            vec![keyed("dashboard-origin", span().class("min-w-0 truncate").text(d))],
            Some(row_actions(vec![btn("home-unpair", button("Unpair"))], vec![btn("open-dashboard", row_icon(icon("arrow-square-out"), "Open dashboard"))])),
        ));
        connection.append(&mut access);
    }
    // Not paired: there is no connection to say anything about yet.
    computer.append(&mut access);
    computer.push(nav_row(cx, "open-diagnostics", "Diagnostics", &tests, Some(mark), Msg::ChecksOpen(true)));
    out.push(section("This computer", None, computer));
    if !connection.is_empty() {
        out.push(section("Connection", None, connection));
    }
    out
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

/// The section both apps share, with what the last check found.
fn updates(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Node {
    let u = &v.updates;
    let state = if let Some(r) = v.releases().first() {
        UpdateState::Available(&r.version)
    } else if let Some(c) = &u.check {
        c.error.as_deref().or(c.blocked.as_deref()).map_or(UpdateState::Newest, UpdateState::Problem)
    } else if u.checking {
        UpdateState::Checking
    } else {
        UpdateState::Unchecked
    };
    // Off could hide an update from the person here, so not while someone is connected.
    let stopped = v.held_back(s.settings.check_updates).then_some(NOT_NOW);
    let section = Updates {
        version: &v.installed,
        badge: (s.build_channel != "stable").then(|| channel_label(&s.build_channel)),
        state,
        checked_at: u.checked_at.map(|t| (format_clock(t), u.checked.map_or_else(Default::default, |c| c.elapsed()))),
        checking: u.checking,
        check: Msg::CheckNow,
        action: ("View update", Msg::LogOpen(true)),
        automatic: s.settings.check_updates,
        toggle: Msg::AutoUpdate,
        stopped,
    };
    remote_ui::updates_section(cx, section, about)
}

// ------------------------------------------------------------------ settings

/// A switch that applies at once. `grants` is the position that allows more, which waits until nobody is connected.
/// `stopped` is what else keeps it from being used.
#[allow(clippy::too_many_arguments)]
fn toggle(v: &HostView, cx: &mut Cx<Msg>, key: &str, label: &str, checked: bool, grants: bool, stopped: Option<&str>, msg: Msg) -> Node {
    let why = stopped.or_else(|| v.held_back(checked != grants).then_some(OCCUPIED));
    let row = setting_row(cx, key, label, None, checked, why, msg);
    about(cx, key, row)
}

fn settings(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let Some(s) = v.status.as_ref() else { return vec![] };
    let st = &s.settings;
    let general = vec![
        toggle(v, cx, "startup", "Start with Windows", s.startup, true, None, Msg::Startup),
        {
            let row = setting_row(cx, "keep-awake", "Keep this computer awake while plugged in", None, st.keep_awake, None, Msg::KeepAwake);
            about(cx, "keep-awake", row)
        },
        toggle(v, cx, "notify", "Tell me when someone connects", st.notify_viewers, false, None, Msg::Notify),
        {
            let row = appearance_row(cx, Appearance::parse(&st.appearance), Msg::Appearance);
            about(cx, "appearance", row)
        },
    ];

    let view_only = s.level == "view";
    let off = view_only.then_some(WATCH_ONLY);
    let t = &s.transfer;
    let (clipboard, files) = (way(t.clipboard_in, t.clipboard_out), way(t.files_in, t.files_out));
    let mut people: Vec<Node> = prompts_row(v, cx, s).into_iter().collect();
    people.extend(lock_screen_row(v, cx, s));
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
    out.push(updates(v, cx, s));
    out.push(remote_ui::advanced_button(cx, v.advanced, Msg::Advanced));
    if v.advanced {
        out.extend(advanced(v, cx, s, clipboard, files, view_only));
    }
    out
}

/// Setup's line for a computer that is paired already.
fn paired_with(s: &Status) -> Node {
    let to = s.dashboard.as_deref().map_or_else(|| "Paired".into(), |d| format!("Paired with {d}"));
    div()
        .class("flex items-start gap-2 text-sm")
        .child(span().class("flex h-lh shrink-0 items-center").child(icon("check-circle").class("size-4 text-kumo-success")))
        .child(span().class("min-w-0 break-all").text(to))
        .into()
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
        [("clipboard-way", "Direction of copy and paste", clipboard, Msg::Clipboard), ("files-way", "Direction of files", files, Msg::Files)];
    for (key, label, now, msg) in ways {
        if now != "off" && !view_only {
            let options = [("both", "Both ways"), ("in", "To this computer"), ("out", "From this computer")];
            let pick = segmented(cx, key, label, &options, now, |_| s.occupied && now != "both", OCCUPIED, msg);
            allowed.push(about(cx, key, remote_ui::choice_row(label, pick)));
        }
    }
    let terminal = s.terminal.as_ref();
    let administrative = s.level == "administrative";
    let on = terminal.is_some_and(|t| t.allowed);
    let stopped = match terminal {
        Some(t) if t.editable && t.allowed => None,
        _ if !administrative => Some("Needs Administrative as the maximum access on Home."),
        Some(t) if t.elevated => Some("Off while Remote Connect runs as administrator."),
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
        {
            let row = driver_row(v, cx, s);
            about(cx, "driver", row)
        },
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
        let set = if keys.is_some() { "Change" } else { "Set" };
        let mut remove = vec![];
        if keys.is_some() {
            cx.tooltip("shortcut-remove", "Remove");
            remove.push(unless_occupied(cx, s, "shortcut-remove", "Remove the shortcut", row_icon(icon("trash"), "Remove the shortcut"), Msg::Shortcut(None)));
        }
        let set = unless_occupied(cx, s, "shortcut", set, button(set), Msg::ShortcutRecord(true));
        shortcut.push(row_actions(vec![set], remove));
    }
    let keys = value(if v.recording { "Ctrl or Alt with a letter or number" } else { keys.unwrap_or("Not set") });
    let shortcut = action_row("Shortcut to block all connections", Some(keys.into()), shortcut);
    let wake = action_row("Wake from the dashboard", Some(wakes(cx, s.wake.as_ref())), vec![]);
    let computer = vec![about(cx, "shortcut", shortcut), about(cx, "wake", wake)];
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
            // Not the icon of the button beside the name.
            .child(icon("warning-circle").class("size-4")),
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
        cx.tooltip(&format!("access-{}", s.level), format!("Restart Remote Connect to apply {saved}."));
    }
    let pick = segmented(cx, "access", "Maximum access", &options, &s.level, |level| level != s.level && !v.level_pickable(level), LOWER_ONLY, Msg::LevelAsk);
    let label = span().class("w-32 shrink-0 text-sm text-kumo-subtle").text("Maximum access");
    // The control goes under its label only where both don't fit.
    let mut rows = vec![div()
        .class("flex min-h-[49px] flex-wrap items-center gap-x-4 gap-y-1.5 border-t border-kumo-hairline px-4 py-1.5 first:min-h-12 first:border-t-0")
        .child(label)
        .child(pick)
        .child_opt(waiting.map(|saved| Badge::new(format!("{saved} after restart")).variant(BadgeVariant::Info).render()))
        .into()];
    if s.level_unlocked {
        cx.on_click("level-lock", Msg::LevelLock);
        let lock = btn("level-lock", button("Lock").aria_label("Lock the maximum access").loading(v.level.locking));
        let more = "Someone with control of this computer could undo it. Locking takes an administrator's permission from Windows.";
        let open = remote_ui::state(cx, "level-open", Mark::Warn, "Not locked", Some(more));
        rows.push(fact("Access lock", vec![open], Some(row_actions(vec![lock], vec![]))));
    }
    if s.narrowed() {
        rows.push(row(vec![warning_line("An older version of Remote Connect turned off some permissions. Choose the level again to restore them.")]));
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
    let row = setting_row(cx, "prompts", "Answer Windows permission prompts remotely", state, on, stopped, Msg::Prompts);
    Some(about(cx, "prompts", row))
}

/// Remote use of the lock screen, which goes through the same helper and needs it first.
fn lock_screen_row(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Option<Node> {
    if s.level != "administrative" || !s.permission_prompts {
        return None;
    }
    let stopped = if v.busy == Some(Busy::LockScreen) {
        Some("Waiting for Windows.")
    } else {
        v.held_back(!s.lock_screen).then_some(OCCUPIED)
    };
    let row = setting_row(cx, "lock-screen", "Use the lock screen remotely", None, s.lock_screen, stopped, Msg::LockScreen);
    Some(about(cx, "lock-screen", row))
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
    let mut actions = vec![btn("open-report", button("Copy report"))];
    // One alone has its own button in the list.
    if fixes.len() > 1 {
        actions.push(btn("fix-issues", button("Fix issues").loading(c.busy == Some("fix") && c.fixing.is_none()).disabled(!idle)));
    }
    actions.push(btn("run-checks", primary("Run tests").loading(c.busy == Some("run")).disabled(!idle)));
    if let Some(t) = c.at.filter(|_| idle) {
        cx.tooltip("run-checks", format!("Last run at {}", format_clock(t)));
    }
    let mut out = vec![remote_ui::page_heading(cx, "Diagnostics", Some(Msg::ChecksOpen(false)), actions)];
    let Some(results) = &c.results else {
        let state = if idle { "The tests couldn't run" } else { "Testing" };
        out.push(quiet(state));
        return out;
    };
    let tests = results
        .iter()
        .map(|t| {
            let fix = t.fix.as_ref().filter(|_| t.status != "pass").map(|f| {
                let key = format!("fix-{}", t.id);
                if idle {
                    cx.on_click(&key, if f.needs_confirmation { Msg::Ask(Some(f.clone())) } else { Msg::FixOne(f.id.clone()) });
                }
                btn(&key, button(&f.label).loading(c.fixing.as_deref() == Some(f.id.as_str())).disabled(!idle))
            });
            remote_ui::Test { status: &t.status, title: &t.title, detail: &t.detail, fix }
        })
        .collect();
    out.push(remote_ui::tests(tests));
    out
}

fn report_dialog(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    remote_ui::report_dialog(cx, DIALOG, v.report.text.as_deref(), Msg::ReportOpen(false), Msg::ReportCopy)
}

fn level_notice(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Node {
    let lost = &s.level_notice;
    let many = lost.len() > 1;
    let b = v.level.notice_busy;
    cx.on_click("notice-keep", Msg::LevelNotice(false));
    cx.on_click("notice-allow", Msg::LevelNotice(true));
    cx.tooltip("notice-allow", "Windows asks for an administrator's permission. It applies when Remote Connect restarts.");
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
            form = form.child(if s.paired {
                paired_with(s)
            } else {
                div()
                    .class("grid gap-2 text-sm")
                    .child(el("p").class("m-0").text("Choose Add device in your dashboard, then Pair here with the code it shows."))
                    .child(el("p").class("m-0 text-kumo-subtle").text("No dashboard yet? Install Remote Server on a computer that stays on. It can be this one."))
                    .into()
            });
        }
        _ => {
            let saving = st.busy.then_some("Saving");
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
    let mut end = div().class("ml-auto flex shrink-0 items-center gap-2").child(btn("setup-next", next.loading(st.busy).disabled(v.setup_blocked())));
    if step == 1 && !s.paired {
        let mut pair = btn("setup-pair", primary("Pair").disabled(s.held));
        if s.held {
            pair = with_reason(cx, "setup-pair", "Pair", if s.locked { LOCKED } else { "Reconnect on Home first." }, pair);
        } else {
            cx.on_click("setup-pair", Msg::PairOpen(true));
        }
        end = end.child(pair);
    }
    form = form.child(actions.child(end));
    sec.child(form).into()
}

// ------------------------------------------------------------------ dialogs

const UNLOCK: (&str, &str) = ("Unlock this computer?", "People with access can connect again, if connections are allowed.");

fn dialogs(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    const RESTARTS: &str = "Remote Connect restarts, which ends the connection to this computer.";
    let mut out = vec![];
    let s = v.status.as_ref();
    let occupied = s.is_some_and(|s| s.occupied);
    let u = &v.updates;
    if u.log_open {
        out.push(update_log(v, cx));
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
                dialog_heading("Stop connections?", Some(text("This disconnects everyone, and nobody can connect until someone chooses Start on this computer."))),
                dialog_actions(vec![btn("stop-cancel", button("Cancel")), btn("stop-confirm", destructive("Stop").loading(matches!(v.busy, Some(Busy::Connections(_)))))]),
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
                    btn("unlock-confirm", primary("Unlock").loading(v.busy == Some(Busy::Lock))),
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
    if let Some(info) = v.info.and_then(info::find) {
        out.push(remote_ui::info_dialog(cx, info, Msg::Info(None)));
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
        dialog_heading(
            &format!("Allow {} to connect?", p.viewer),
            Some(text(format!(
                "{} Refused automatically in {left} seconds.",
                if p.access == "control" { "They will see your screen and can use your keyboard and mouse." } else { "They will see your screen." }
            ))),
        ),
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
    dialog(cx, &key("dialog"), DialogSize::Base, DIALOG, Some(Msg::ConsentAnswer(p.id.clone(), false)), kids)
}

fn note_text(parts: &[notes::Inline]) -> Vec<Node> {
    let mut spaced = false;
    parts
        .iter()
        .map(|p| {
            // A space at the end of a text is dropped where the chip follows it.
            let after_space = std::mem::replace(&mut spaced, p.text.ends_with(' '));
            if p.code {
                el("code").class("rounded bg-kumo-fill px-1 py-px font-mono text-[0.9em]").class_if(after_space, "ml-1").text(p.text.clone()).into()
            } else {
                text(p.text.clone())
            }
        })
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
                .class("grid grid-cols-1 gap-2 border-t border-kumo-hairline px-4 py-3 first:border-t-0")
                .child(
                    div()
                        .class("flex flex-wrap items-center gap-2")
                        .child(el("h3").class("m-0 text-base font-semibold text-kumo-default").text(r.name.clone()))
                        .child_opt((i == 0).then(|| Badge::new("Latest").variant(BadgeVariant::Info).render()))
                        .child(div().class("flex-1"))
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
        actions = actions.child(btn("log-update", primary("Update").loading(u.installing)));
    }
    dialog(
        cx,
        "log-dialog",
        DialogSize::Lg,
        DIALOG,
        Some(Msg::LogOpen(false)),
        vec![
            dialog_title(&latest.map_or("Update available".into(), |r| format!("Remote Connect {} is available", r.version))),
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
                    "This is saved already and applies after Remote Connect restarts."
                } else if occupied {
                    "While someone is connected you can only choose a lower level. It applies at once and ends connections it doesn't allow."
                } else {
                    "This applies to everyone who connects. A lower level applies at once, a higher one after Remote Connect restarts."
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
    let dismiss = (!p.busy).then_some(Msg::PairOpen(false));
    let kids: Vec<Node> = if let Some(c) = &p.checked {
        cx.on_click("pair-back", Msg::PairBack);
        cx.on_click("pair-confirm", Msg::PairConfirm);
        cx.selectable("pair-origin");
        let here = !c.source.is_empty() && c.source != c.origin;
        let title = if here { "Pair with the dashboard on this computer?".to_string() } else { format!("Pair with {}?", c.host) };
        let mut k = vec![
            dialog_heading(
                &title,
                Some(text("Pair only with a dashboard you trust. People with access to it can control this computer.")),
            ),
            keyed(
                "pair-origin",
                div().class("rounded-lg bg-kumo-recessed px-4 py-3 ring ring-kumo-line").child(span().class("font-mono text-base break-all text-kumo-default").text(c.origin.replacen("//127.0.0.1", "//localhost", 1))),
            ),
        ];
        if here {
            k.push(el("p").class("m-0 text-sm break-all text-kumo-subtle")
                .text(format!("Remote Connect will use the address above, which works only on this computer, instead of {}.", c.source)).into());
        }
        if p.from_link {
            k.push(
                el("p")
                    .class("m-0 text-sm text-kumo-subtle")
                    .text("Only continue if you just chose Pair on this device in your dashboard. Any web page can open a pairing link.")
                    .into(),
            );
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
