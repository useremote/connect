//! What the window draws for the current state. Class strings follow what Kumo renders for the earlier web window,
//! so both look the same.

use crate::*;
use remote_ui::kumo::components::{
    input_classes, Badge, BadgeVariant, Button, ButtonVariant, Checkbox, Field, LayerCard, Radio, RadioAppearance, RadioItem, Size,
};
use remote_ui::kumo::node::{div, el, icon, span, Component, El, Node, States};
use remote_ui::kumo_native::ui::{keyed, Cx};
use remote_ui::{
    action_row, banner, banner_action, banner_btn, btn, button, card, destructive, dialog, dialog_actions, dialog_heading, dialog_title, fact,
    ghost_icon, icon_button, primary, required, row, section, setting_row, switch, title_bar, warning_line, DialogSize, TitleMsgs, Tone,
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

const DIALOG: &str = "max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8";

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
    let close_label = if s.is_none_or(|s| s.settings.keep_in_tray) { "Close to the notification area" } else { "Close" };
    let title = if s.is_some_and(|s| s.build_channel == "dev") { "Remote Host (Dev)" } else { "Remote Host" };
    let bar = title_bar(
        cx,
        title,
        Some(if s.is_some_and(|s| s.paired) { "Paired" } else { "Not paired" }),
        v.maximized,
        close_label,
        TitleMsgs { minimize: Msg::Minimize, maximize: Msg::Maximize, close: Msg::Close },
    );
    let show_setup = v.show_setup();
    let running = v.running();
    let mut col = div().class("flex h-full flex-col").child(bar);
    if v.settings_open {
        cx.on_click("settings-back", Msg::BackHome);
        cx.tooltip("settings-back", "Back");
        cx.focusable("settings-heading");
        col = col.child(
            div().attr("data-kumo-scrollbar", "stable-both").class("grid grid-cols-[minmax(0,800px)] justify-center shrink-0 overflow-hidden px-8 pt-4").child(
                el("header")
                    .class("grid gap-2")
                    .child(
                        div()
                            .class("flex items-center gap-1.5")
                            .child(btn(
                                "settings-back",
                                Button::icon_only("arrow-left", "Back to Remote Host")
                                    .variant(ButtonVariant::Ghost)
                                    .icon_el(icon("arrow-left").class("size-4"))
                                    .class("-ml-2 text-kumo-subtle"),
                            ))
                            .child(keyed("settings-heading", el("h1").class("w-fit rounded-sm text-xl font-semibold outline-none").text("Settings"))),
                    )
                    .child_opt((running && !show_setup).then(|| el("p").class("text-sm text-kumo-default").text("Click Stop on Home to change settings."))),
            ),
        );
    }
    let main_key = if v.settings_open { "main-settings" } else { "main-home" };
    cx.scroll(main_key);
    let mut main = el("main").attr("data-key", main_key).class("grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pb-8");
    main = if v.settings_open {
        main.attr("data-kumo-scrollbar", "stable-both").class("grid-cols-1 pt-4")
    } else {
        main.class("grid-cols-1 pt-6")
    };
    let mut items: Vec<Node> = vec![];
    if let Some(s) = s {
        if s.locked {
            cx.on_click("banner-unlock", Msg::UnlockOpen(true));
            items.push(banner(
                Tone::Error,
                "lock",
                "Emergency lock is on",
                None,
                vec![banner_btn("banner-unlock", Tone::Error, banner_action(Tone::Error, false, "Unlock", Some("lock-open"), false, false))],
            ));
        }
        if !s.level_notice.is_empty() {
            items.push(level_notice(v, cx, s));
        }
        if s.level_offer.is_some() {
            items.push(level_offer(v, cx, s));
        }
        if !s.participants.is_empty() {
            items.push(participants(cx, s));
        }
        if let Some(a) = s.terminal.as_ref().and_then(|t| t.active.as_ref()) {
            cx.on_click("end-terminal", Msg::EndTerminal);
            items.push(banner(
                Tone::Alert,
                "terminal-window",
                &format!("{} has a terminal open on this computer", a.owner),
                None,
                vec![banner_btn("end-terminal", Tone::Alert, banner_action(Tone::Alert, true, "End terminal", Some("x-circle"), false, false))],
            ));
        }
    }
    if show_setup {
        items.push(setup(v, cx));
    }
    if !v.settings_open && !show_setup {
        items.extend(home(v, cx));
    }
    if v.settings_open && !show_setup {
        items.push(settings(v, cx));
    }
    // `.settings-width`: one column of at most 800px, centered.
    col = col.child(if v.settings_open { main.child(div().class("mx-auto grid w-full max-w-[800px] min-w-0 content-start gap-6").children(items)) } else { main.children(items) });
    if v.settings_open && !show_setup {
        col = col.child(footer(v, cx));
    }
    let mut root = div().class("relative h-full w-full bg-kumo-canvas text-kumo-default").child(col);
    for d in dialogs(v, cx) {
        root = root.child(d);
    }
    if let Some(t) = remote_ui::toasts(cx, &v.toasts, Msg::CloseToast) {
        root = root.child(t);
    }
    if v.settings_open && !v.show_setup() {
        cx.on_escape(Msg::BackHome);
    }
    root.into()
}

fn start_stop(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Node {
    let busy = v.busy == Some(Busy::Power);
    cx.on_click("power", Msg::Power);
    if s.running {
        btn("power", destructive("Stop").icon("stop-circle").loading(busy))
    } else {
        if s.locked {
            cx.tooltip("power", "Unlock first");
        } else if !s.connected {
            cx.tooltip("power", "Connect to a paired dashboard first");
        }
        btn("power", primary("Start").icon("play").loading(busy).disabled(!s.connected || !s.paired || s.locked))
    }
}

fn participants(cx: &mut Cx<Msg>, s: &Status) -> Node {
    let mut ul = el("ul").class("flex flex-col gap-2");
    for p in &s.participants {
        let key = format!("disconnect-{}", p.id);
        cx.on_click(&key, Msg::EndParticipant(p.id.clone(), p.name.clone()));
        ul = ul.child(
            el("li")
                .class("flex items-center justify-between gap-3")
                .child(span().class("min-w-0 truncate").child(el("p").class("text-kumo-default text-base").text(p.name.clone())))
                .child(
                    span()
                        .class("flex items-center gap-2")
                        .child(
                            Badge::new(if p.seat == "control" { "In control" } else { "Watching" })
                                .variant(if p.seat == "control" { BadgeVariant::Primary } else { BadgeVariant::Secondary })
                                .render(),
                        )
                        .child(btn(&key, sm(button("Disconnect")).aria_label(&format!("Disconnect {}", p.name)))),
                ),
        );
    }
    let mut c = LayerCard::new();
    c.secondary = Some(vec![text("In this session")]);
    c.primary = Some(vec![ul.into()]);
    c.render()
}

// ------------------------------------------------------------------ home

fn home(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let s = v.status.as_ref();
    let mut head = div().class("flex min-h-9 items-center gap-2");
    if let Some(s) = s {
        cx.on_click("edit-device", Msg::EditOpen(true));
        head = head.child(
            div()
                .class("flex min-w-0 flex-1 items-center gap-2.5")
                .child(icon(device_icon(&s.device.kind)).class("size-6 shrink-0 text-kumo-default"))
                .child(el("h1").class("text-kumo-default font-semibold min-w-0 truncate text-2xl leading-8").text(s.device.name.clone()))
                .child(btn("edit-device", ghost_icon(icon("pencil-simple"), "Edit device").disabled(s.running))),
        );
        head = head.child(start_stop(v, cx, s));
    }
    cx.on_click("open-settings", Msg::OpenSettings);
    cx.tooltip("open-settings", "Settings");
    head = head.child(btn("open-settings", secondary_square("gear-six", "Settings")));

    let mut pairing = vec![row(vec![span()
        .class("min-w-0 flex-1 truncate text-sm text-kumo-default")
        .child(match s.and_then(|s| s.dashboard.clone()) {
            Some(d) => text(d),
            None => span().class("text-kumo-subtle").text("Not set").into(),
        })
        .into()])];
    let mut second = vec![pairing_status(s)];
    if let Some(s) = s {
        if s.paired {
            cx.on_click("unpair", Msg::UnpairOpen(true));
            second.push(btn("unpair", destructive("Unpair").icon("link-break")));
        } else {
            cx.on_click("pair", Msg::PairOpen(true));
            if s.locked {
                cx.tooltip("pair", "Unlock first");
            } else if s.held {
                cx.tooltip("pair", "Reconnect first");
            }
            second.push(btn("pair", primary("Pair").icon("link").disabled(s.held)));
        }
    }
    pairing.push(row(second));
    if let Some(p) = s.and_then(|s| s.problem.as_deref()) {
        pairing.push(row(vec![warning_line(p)]));
    }

    let locked = s.is_some_and(|s| s.locked);
    let lock = if locked {
        cx.on_click("unlock", Msg::UnlockOpen(true));
        btn("unlock", button("Unlock").icon("lock-open"))
    } else {
        cx.on_click("lock", Msg::LockNow);
        btn("lock", destructive("Lock").icon("lock").disabled(s.is_none()).loading(v.busy == Some(Busy::Lock)))
    };
    let vd_disabled = v.settings_busy() || v.vd_busy || !v.vd.is_some_and(|p| p.supported);
    let access = vec![
        action_row("Emergency lock", None, vec![lock]),
        setting_row(cx, "virtual-displays", "Allow dashboard virtual displays", None, v.vd.is_some_and(|p| p.dashboard), vd_disabled, Msg::VdToggle),
    ];
    vec![head.into(), section("Pairing", None, pairing), section("Access", None, access), updates_section(v, cx)]
}

fn pairing_status(s: Option<&Status>) -> Node {
    match s {
        Some(s) if s.paired => span()
            .class("grid min-w-0 flex-1 gap-0.5")
            .child(span().class("text-sm font-medium text-kumo-default").text(if s.temporary { "Paired for a limited time" } else { "Paired" }))
            .child_opt(s.ask_first.then(|| span().class("text-sm text-kumo-subtle").text("Asks before each connection")))
            .into(),
        _ => span().class("min-w-0 flex-1 truncate text-sm font-medium text-kumo-default").text("Not paired").into(),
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
            .text(c.blocked.clone().unwrap_or_else(|| "No verified update available".into()))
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
    let mut actions: Vec<Node> = vec![div()
        .class("grid min-w-0 flex-1 gap-0.5")
        .child(state)
        .child(span().class("text-sm text-kumo-subtle").text(match u.checked_at {
            Some(t) => format!("Last checked at {}", format_clock(t)),
            None => "Not checked yet".into(),
        }))
        .into()];
    if !releases.is_empty() {
        cx.on_click("view-notes", Msg::LogOpen(true));
        actions.push(btn("view-notes", button("View notes")));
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
                "Remote Host",
                vec![span()
                    .class("inline-flex flex-wrap items-center gap-2")
                    .child(match version {
                        Some(v) if !v.is_empty() => text(v),
                        _ => span().class("text-kumo-subtle").text("Unknown").into(),
                    })
                    .child(Badge::new(channel_label(&build)).variant(if build == "dev" { BadgeVariant::Info } else { BadgeVariant::Secondary }).render())
                    .into()],
            ),
            fact(
                "Engine",
                vec![match v.status.as_ref().and_then(|s| s.engine_version.clone()).filter(|e| !e.is_empty()) {
                    Some(e) => text(e.chars().take(12).collect::<String>()),
                    None => span().class("text-kumo-subtle").text("Not available").into(),
                }],
            ),
            row(actions),
        ],
    )
}

// ------------------------------------------------------------------ settings

fn settings(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let busy = v.settings_busy();
    let s = v.status.as_ref();
    let settings = v.settings();
    let running = v.running();
    let st = settings.clone().unwrap_or_default();
    let startup = v.startup();
    let mut general = vec![setting_row(cx, "startup", "Start with Windows", None, startup, busy, Msg::Startup)];
    if startup {
        general.push(setting_row(cx, "start-minimized", "Start in the notification area", None, v.minimized(), busy, Msg::Minimized));
    }
    general.push(setting_row(cx, "auto-engine", "Start hosting when Remote Host opens", None, settings.as_ref().is_some_and(|s| s.auto_engine), busy, Msg::AutoEngine));
    general.push(setting_row(cx, "keep-in-tray", "Keep running when closed", None, settings.as_ref().is_none_or(|s| s.keep_in_tray), busy, Msg::KeepInTray));
    general.push(setting_row(cx, "notify", "Notify me when someone connects", None, settings.as_ref().is_none_or(|s| s.notify_viewers), busy, Msg::Notify));
    let channel = settings.as_ref().map_or("stable".to_string(), |s| if s.update_channel.is_empty() { "stable".into() } else { s.update_channel.clone() });
    general.push(row(vec![span().class("min-w-0 flex-1 text-sm").text("Update channel").into(), segmented(cx, "channel", &[("stable", "Stable"), ("dev", "Dev")], &channel, busy, |c| Msg::Channel(c.to_string()))]));

    let defaults = Permissions::defaults();
    let at_defaults = settings.as_ref().is_some_and(|s| s.share_health && s.allow == defaults);
    cx.on_click("reset-access", Msg::ResetOpen(true));
    let reset = btn(
        "reset-access",
        sm(button("Reset section")).variant(ButtonVariant::Ghost).aria_label("Reset Access section to defaults").disabled(busy || settings.is_none() || running || at_defaults),
    );
    let mut access = vec![];
    if let Some(p) = s.and_then(|s| s.settings_problem.as_deref()) {
        access.push(row(vec![warning_line(p)]));
    }
    let temporary = s.is_some_and(|s| s.temporary);
    access.push(setting_row(
        cx,
        "ask-first",
        "Ask me before each connection",
        Some(if temporary {
            "Always on while this computer is paired for a limited time."
        } else {
            "Someone at this computer allows or refuses each connection. The dashboard can't change this."
        }),
        st.ask_before_connect || temporary,
        busy || temporary,
        Msg::AskFirst,
    ));
    access.push(setting_row(cx, "allow-input", "Allow keyboard and mouse", None, st.allow.input, busy, Msg::Allow("input")));
    access.push(setting_row(
        cx,
        "allow-elevated",
        "Allow administrator windows",
        (settings.is_some() && !st.allow.input).then_some("Needs keyboard and mouse."),
        st.allow.elevated && st.allow.input,
        busy || !st.allow.input,
        Msg::Allow("elevated"),
    ));
    access.push(setting_row(cx, "allow-displays", "Allow switching displays", None, st.allow.displays, busy, Msg::Allow("displays")));
    access.push(setting_row(cx, "allow-audio", "Allow sound", None, st.allow.audio, busy, Msg::Allow("audio")));
    access.push(setting_row(cx, "share-health", "Share system details", None, st.share_health, busy, Msg::ShareHealth));

    let policy = v.transfer_policy();
    let transfer: Vec<Node> = TRANSFER_ROWS
        .iter()
        .map(|(k, label)| setting_row(cx, k, label, None, policy.is_some_and(|p| p.get(k)), busy || policy.is_none(), Msg::TransferToggle(k)))
        .collect();

    let term = s.and_then(|s| s.terminal.as_ref());
    let term_hint = term.map(|t| {
        if t.elevated {
            "Run Remote Host without administrator rights to use the terminal."
        } else if !t.supported {
            "Unavailable on this computer."
        } else {
            TERMINAL_HINT
        }
    });
    let terminal = vec![setting_row(
        cx,
        "terminal-allow",
        "Allow remote terminal",
        term_hint,
        v.terminal_allowed(),
        busy || term.is_none_or(|t| !t.editable || (!t.allowed && !t.supported)),
        Msg::TerminalToggle,
    )];

    let mut power = vec![];
    let ps = s.map(|s| &s.power_settings);
    if ps.is_some_and(|p| !p.editable) {
        power.push(row(vec![span().class("text-sm").text("Remote Host couldn't locate its settings.").into()]));
    }
    for (action, label) in POWER_ACTIONS {
        let allowed = ps.is_some_and(|p| p.allowed.iter().any(|a| a == action));
        let supported = ps.is_some_and(|p| p.supported.iter().any(|a| a == action));
        let unavailable = ps.is_some() && !supported;
        let key = format!("power-{action}");
        let disabled = busy || ps.is_none_or(|p| !p.editable) || (!allowed && !supported);
        if !disabled {
            cx.on_click(&key, Msg::PowerToggle(action));
        }
        power.push(row(vec![
            div()
                .class("grid min-w-0 flex-1 gap-0.5 text-sm")
                .child(span().text(label))
                .child_opt(unavailable.then(|| span().class("text-kumo-subtle").text("Unavailable on this computer")))
                .into(),
            switch(&key, label, v.draft.power.get(action).copied().unwrap_or(allowed), disabled),
        ]));
    }

    let wake = s.and_then(|s| s.wake.as_ref());
    let mut this = div().class("grid min-w-0 flex-1 gap-0.5 text-sm").child(span().text("This computer"));
    match wake.and_then(|w| w.adapters.as_ref()) {
        None => this = this.child(span().class("text-kumo-subtle").text("Reading network settings…")),
        Some(a) if a.is_empty() => this = this.child(span().class("text-kumo-subtle").text("No wired or Wi-Fi adapter with an IPv4 address is connected.")),
        Some(list) => {
            for a in list {
                let media = match a.media.as_str() {
                    "wired" => "Wired",
                    "wifi" => "Wi-Fi",
                    _ => "Network",
                };
                let magic = match a.magic.as_str() {
                    "enabled" => "Wake on Magic Packet on",
                    "disabled" => "Wake on Magic Packet off",
                    "unsupported" => "Can't wake on a magic packet",
                    _ => "Wake setting unknown",
                };
                this = this.child(
                    span()
                        .class("text-kumo-subtle")
                        .text(format!("{media} "))
                        .child(span().class("font-mono text-sm").text(a.mac.clone()))
                        .text(format!(" at {}/{}. {magic}.{}", a.ipv4, a.prefix, if a.armed == Some(false) { " Wake is disarmed." } else { "" })),
                );
            }
        }
    }
    if wake.is_some_and(|w| w.fast_startup == Some(true)) {
        this = this.child(span().class("text-kumo-subtle").text("Fast Startup can prevent wake after shutdown. Use sleep instead."));
    }
    let wake_rows = vec![setting_row(cx, "wake-others", "Wake other computers", None, st.wake_others, busy, Msg::WakeOthers), row(vec![this.into()])];

    let shortcut = settings.as_ref().and_then(|s| s.lock_shortcut.clone()).unwrap_or_default();
    let lock_rows = vec![row(vec![
        span().class("min-w-0 flex-1 text-sm").text("Lock shortcut").into(),
        field(cx, "lock-shortcut", None, &shortcut, Some("Ctrl+Alt+Shift+L"), "w-44", None, busy, Msg::LockShortcut),
    ])];

    cx.on_click("open-setup", Msg::OpenSetup);
    cx.on_click("export", Msg::Export);
    let trouble = vec![
        action_row("Setup walkthrough", None, vec![btn("open-setup", button("Open setup"))]),
        row(vec![
            span()
                .class("grid min-w-0 flex-1 gap-0.5")
                .child(span().class("text-sm text-kumo-default").text("Diagnostics"))
                .child_opt(v.exported.as_ref().map(|p| span().class("truncate text-sm text-kumo-subtle").text(format!("Saved to {p}"))))
                .into(),
            btn("export", button("Export").icon("download-simple").loading(v.busy == Some(Busy::Export))),
        ]),
    ];

    el("fieldset")
        .class("grid min-w-0 gap-6 disabled:opacity-75")
        .state_if(busy, States::DISABLED)
        .child(section("General", None, general))
        .child(section("Access", Some(reset), access))
        .child(section("Clipboard and files", None, transfer))
        .child(section("Remote terminal", None, terminal))
        .child(section("Remote power", None, power))
        .child(section("Wake on LAN", None, wake_rows))
        .child(section("Emergency lock", None, lock_rows))
        .child(section("Virtual display driver", None, vec![driver_row(v, cx, busy)]))
        .child(level_section(v, cx))
        .child(checks_section(v, cx))
        .child(section("Troubleshooting", None, trouble))
        .into()
}

/// Kumo's segmented Radio, each option keyed `<key>-<value>`.
fn segmented(cx: &mut Cx<Msg>, key: &str, options: &[(&'static str, &str)], value: &str, disabled: bool, pick: impl Fn(&'static str) -> Msg) -> Node {
    let mut r = Radio::new(options.iter().map(|(v, l)| {
        let mut it = RadioItem::new(*l, *v);
        if disabled {
            it = it.disabled();
        }
        it
    }).collect())
    .appearance(RadioAppearance::Segmented)
    .horizontal()
    .value(value);
    r.legend = None;
    let mut n = r.render();
    // Key each option's label so a click picks it.
    if let Node::El(fs) = &mut n {
        if let Some(Node::El(items)) = fs.children.iter_mut().find(|c| matches!(c, Node::El(e) if e.get_attr("data-kumo-part") == Some("items"))) {
            for (i, c) in items.children.iter_mut().enumerate() {
                if let (Node::El(label), Some((val, _))) = (c, options.get(i)) {
                    let k = format!("{key}-{val}");
                    label.attrs.push(("data-key".into(), k.clone()));
                    if !disabled {
                        cx.on_click(&k, pick(val));
                    }
                }
            }
        }
    }
    n
}

fn footer(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let dirty = v.dirty();
    cx.on_click("discard", Msg::Discard);
    cx.on_click("save", Msg::SaveChanges);
    let status = if !v.save_problem.is_empty() {
        v.save_problem.clone()
    } else if v.status.is_some() {
        if dirty { "Unsaved changes".into() } else { "All changes saved".into() }
    } else {
        String::new()
    };
    el("footer").attr("data-kumo-scrollbar", "stable-both").class("grid grid-cols-[minmax(0,800px)] justify-center shrink-0 overflow-hidden px-8").child(
        div()
            .class("flex flex-wrap items-center justify-end gap-2 border-t border-kumo-line py-3")
            .child(span().class(if v.save_problem.is_empty() { "mr-auto text-sm text-kumo-subtle" } else { "mr-auto text-sm text-kumo-danger" }).text(status))
            .child(btn("discard", button("Discard").disabled(v.saving_settings || !dirty)))
            .child(btn("save", primary("Save changes").loading(v.saving_settings).disabled(v.settings_busy() || !dirty))),
    )
    .into()
}

fn driver_row(v: &HostView, cx: &mut Cx<Msg>, disabled: bool) -> Node {
    let d = &v.driver;
    let label = match d.status.as_deref() {
        None => "Checking driver…",
        Some("unavailable") => "Driver controls unavailable",
        Some("installed") => "Installed",
        Some("failed") => "Stopped working",
        Some("disabled") => "Turned off in Device Manager",
        Some("needs_restart") => "Restart this computer to start it",
        Some("not_installed") => "Not installed",
        Some("not_supported") => "Unavailable on this computer",
        Some(_) => "Installed",
    };
    let hint = if !d.notice.is_empty() {
        d.notice.clone()
    } else if d.status.as_deref() == Some("failed") {
        "Windows stopped the driver after it crashed.".into()
    } else {
        String::new()
    };
    let installed = v.driver_installed();
    let mut actions = vec![];
    if d.status.as_deref() == Some("failed") {
        cx.on_click("driver-restart", Msg::DriverRestart);
        actions.push(btn("driver-restart", button("Restart driver").disabled(d.busy.is_some()).loading(d.busy == Some("restart"))));
    }
    if installed || d.status.as_deref() == Some("not_installed") {
        cx.on_click("driver-change", Msg::DriverChange);
        let b = if installed { destructive("Uninstall") } else { button("Install") };
        actions.push(btn("driver-change", b.disabled(disabled || d.busy.is_some()).loading(d.busy == Some("change"))));
    }
    action_row(label, Some(&hint), actions)
}

fn level_section(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let s = v.status.as_ref();
    let current = s.map_or("control", |s| s.level.as_str());
    let waiting = s.filter(|s| s.level_saved != s.level).map(|s| s.level_saved.as_str());
    cx.on_click("level-change", Msg::LevelOpen(true));
    let mut rows = vec![row(vec![
        span()
            .class("grid min-w-0 flex-1 gap-0.5 text-sm")
            .child(span().class("text-kumo-default").text(format!("{} at most", level_label(current))))
            .child(span().class("text-kumo-subtle").text(match waiting {
                Some(w) => format!("{} after Remote Host restarts.", level_label(w)),
                None => level_hint(current).to_string(),
            }))
            .into(),
        btn("level-change", button("Change").disabled(s.is_none())),
    ])];
    if s.is_some_and(|s| s.level_unlocked) {
        cx.on_click("level-lock", Msg::LevelLock);
        rows.push(banner(
            Tone::Alert,
            "shield-warning",
            "Lowered, but not locked",
            Some(text("Someone with control of this computer could undo it. Lock it for the whole computer with an administrator's permission from Windows.")),
            vec![banner_btn("level-lock", Tone::Alert, banner_action(Tone::Alert, false, "Lock", None, v.level.locking, false))],
        ));
    }
    section("What people may do here", None, rows)
}

fn checks_section(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let c = &v.checks;
    let quick = quick_fixes(v);
    let summary = match &c.results {
        None => "Check the connection to the dashboard and this computer's setup.",
        Some(r) if r.iter().any(|c| c.status == "fail") => "Some tests failed.",
        Some(r) if r.iter().any(|c| c.status == "warn") => "Some things need attention.",
        Some(_) => "Everything passed.",
    };
    cx.on_click("run-checks", Msg::RunChecks);
    cx.on_click("fix-issues", Msg::FixQuick);
    let mut rows = vec![row(vec![
        span().class("min-w-0 flex-1 text-sm text-kumo-default").text(summary).into(),
        btn("run-checks", button("Run tests").loading(c.busy == Some("run")).disabled(c.busy == Some("fix"))),
        btn("fix-issues", primary("Fix issues").loading(c.busy == Some("fix")).disabled(quick.is_empty() || c.busy == Some("run"))),
    ])];
    for t in c.results.iter().flatten() {
        let ic = match t.status.as_str() {
            "pass" => icon("check-circle").class("text-kumo-success"),
            "warn" => icon("warning-circle").class("text-kumo-warning"),
            "fail" => icon("x-circle").class("text-kumo-danger"),
            _ => icon("minus-circle").class("text-kumo-subtle"),
        };
        let mut r = vec![span()
            .class("flex min-w-0 flex-1 items-start gap-2 text-sm")
            .child(span().class("flex h-lh items-center").child(ic))
            .child(
                span()
                    .class("grid min-w-0 gap-0.5")
                    .child(span().class("text-kumo-default").text(t.title.clone()))
                    .child(span().class("text-kumo-subtle").text(t.detail.clone())),
            )
            .into()];
        if let Some(f) = t.fix.as_ref().filter(|_| t.status != "pass") {
            let key = format!("fix-{}", t.id);
            cx.on_click(&key, if f.needs_confirmation { Msg::Ask(Some(f.clone())) } else { Msg::FixOne(f.id.clone()) });
            r.push(btn(&key, sm(button(&f.label)).disabled(c.busy.is_some())));
        }
        rows.push(row(r));
    }
    section("Tests", None, rows)
}

fn level_notice(v: &HostView, cx: &mut Cx<Msg>, s: &Status) -> Node {
    let lost = &s.level_notice;
    let many = lost.len() > 1;
    let b = v.level.notice_busy;
    cx.on_click("notice-keep", Msg::LevelNotice(false));
    cx.on_click("notice-allow", Msg::LevelNotice(true));
    let mut desc = span().text(format!(
        "Since this update, {} {} off for everyone, whatever Settings allow. To turn {} back on, allow administrative control. Windows asks for an administrator, and it applies when Remote Host restarts.",
        lost.join(" and "),
        if many { "are" } else { "is" },
        if many { "them" } else { "it" }
    ));
    if !v.level.notice_error.is_empty() {
        desc = desc.child(span().class("block text-kumo-danger").text(v.level.notice_error.clone()));
    }
    banner(
        Tone::Alert,
        "shield-warning",
        &format!("This computer now allows {} at most", level_label(&s.level)),
        Some(desc.class("contents").into()),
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
    let mut desc = span().class("contents").text(format!("You have {} now. {}", level_label(current), level_hint(offer)));
    if !v.level.offer_error.is_empty() {
        desc = desc.child(span().class("block text-kumo-danger").text(v.level.offer_error.clone()));
    }
    banner(
        Tone::Alert,
        "shield-warning",
        &format!("The installer chose {} for this computer", level_label(offer)),
        Some(desc.into()),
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
    let needs_stop = v.setup_needs_stop();
    let blocked = v.setup_blocked();
    cx.focusable("setup-heading");
    let mut sec = el("section").class("mx-auto grid w-full max-w-xl gap-5").child(
        div()
            .class("grid gap-1")
            .child(el("p").class("text-sm text-kumo-subtle").text(format!("Step {} of {}", step + 1, SETUP_STEPS.len())))
            // Focused when the step changes; the browser drew its own focus outline around it.
            .child(keyed("setup-heading", el("h1").class("text-xl font-semibold focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-white focus-visible:rounded-sm").text(SETUP_STEPS[step]))),
    );
    if needs_stop {
        sec = sec.child(
            div()
                .class("flex items-center justify-between gap-3 rounded-lg bg-kumo-recessed p-3 text-sm")
                .child(span().text("Click Stop to change settings."))
                .child(start_stop(v, cx, s)),
        );
    }
    let mut form = el("form").class("grid gap-5");
    match step {
        0 => {
            cx.on_submit("setup-name", Msg::SetupNext);
            form = form.child(field(cx, "setup-name", Some(text("Device name")), &st.name, None, "", None, st.busy || needs_stop, Msg::SetupName));
        }
        1 => {
            let dis = st.busy || needs_stop;
            form = form.child(
                div()
                    .class("flex flex-col gap-2")
                    .child(el("legend").class("text-base font-medium text-kumo-default").text("Permission preset"))
                    .child(segmented(cx, "preset", &[("full", "Full"), ("balanced", "Balanced"), ("minimal", "Minimal")], &st.preset, dis, Msg::SetupPreset)),
            );
            let mut rows = vec![];
            for (key, label) in SETUP_PERMISSIONS {
                let unavailable = v.setup_unavailable(key);
                let hint = if unavailable {
                    Some("Unavailable on this computer.")
                } else if key == "terminal" || !st.choices.contains_key(key) {
                    v.setup_hint(key)
                } else {
                    None
                };
                let checked = st.choices.get(key).copied().unwrap_or_else(|| v.setup_current(key));
                rows.push(setting_row(cx, &format!("setup-{key}"), label, hint, checked, dis || unavailable, Msg::SetupToggle(key)));
            }
            form = form.child(card(rows));
        }
        2 => form = form.child(card(vec![driver_row(v, cx, needs_stop)])),
        3 => {
            let mut r = vec![pairing_status(Some(s))];
            if !s.paired {
                cx.on_click("setup-pair", Msg::PairOpen(true));
                r.push(btn("setup-pair", button("Pair").icon("link").disabled(s.held)));
            }
            form = form.child(card(vec![row(r)]));
        }
        _ => form = form.child(el("p").class("text-sm text-kumo-subtle").text(if s.paired { "Your dashboard is paired." } else { "You can pair from Home any time." })),
    }
    if !st.error.is_empty() {
        form = form.child(el("p").class("text-sm text-kumo-danger").text(st.error.clone()));
    }
    let left = if step > 0 {
        cx.on_click("setup-back", Msg::SetupBack);
        btn("setup-back", button("Back").disabled(st.busy || v.driver.busy.is_some()))
    } else if v.settings_open {
        cx.on_click("setup-cancel", Msg::SetupCancel);
        btn("setup-cancel", button("Cancel"))
    } else {
        div().class("hidden").into()
    };
    let first = step == 0 && !v.settings_open;
    cx.on_click("setup-next", Msg::SetupNext);
    let next = if step == 4 {
        "Finish"
    } else if step == 3 && !s.paired {
        "Skip for now"
    } else {
        "Continue"
    };
    form = form.child(
        div().class("flex justify-between gap-2 border-t border-kumo-line pt-4").child(left).child(btn("setup-next", primary(next).loading(st.busy).disabled(blocked).class(if first { "ml-auto" } else { "" }))),
    );
    sec.child(form).into()
}

// ------------------------------------------------------------------ dialogs

fn dialogs(v: &HostView, cx: &mut Cx<Msg>) -> Vec<Node> {
    let mut out = vec![];
    let s = v.status.as_ref();
    // The consent prompt comes first in the window's order; others stack above it as they open.
    if let Some(p) = &v.consent.prompt {
        out.push(consent(v, cx, p));
    }
    let u = &v.updates;
    if u.log_open {
        out.push(update_log(v, cx));
    }
    if u.downgrade_open {
        let d = v.downgrade();
        cx.on_click("downgrade-cancel", Msg::DowngradeOpen(false));
        cx.on_click("downgrade-install", Msg::InstallDowngrade);
        let desc = format!("Remote Host will install an older version and keep your settings. {}", if v.running() { "The host will restart." } else { "" });
        out.push(dialog(
            cx,
            "downgrade-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::DowngradeOpen(false)),
            vec![
                dialog_heading(&format!("Install {}?", d.map_or("the older version".to_string(), |d| d.version.clone())), Some(text(desc))),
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
                dialog_heading(&format!("Update to {}?", latest.map_or("the latest version".to_string(), |r| r.version.clone())), v.running().then(|| text("The host will restart."))),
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
            "grid gap-6 p-8",
            Some(Msg::OfferRemoval(false)),
            vec![
                dialog_heading(
                    "Remove the virtual display driver?",
                    Some(text("It lets people stream from this computer without a monitor. Remove it if nobody needs that. Windows asks for an administrator's permission, and you can install it again in Settings.")),
                ),
                dialog_actions(vec![btn("removal-keep", button("Keep it").disabled(v.level.removing)), btn("removal-remove", destructive("Remove driver").loading(v.level.removing))]),
            ],
        ));
    }
    if let Some(f) = &v.checks.asking {
        let (title, desc, confirm) = match f.id.as_str() {
            "clear-pairing" => (
                "Forget this pairing?",
                "This computer deletes its credential for the dashboard. Remove it from the dashboard's device list too, then pair again.",
                "Forget",
            ),
            "unlock" => ("Unlock remote access?", "Remote Host reconnects to the dashboard. Viewers can connect again once you select Start.", "Unlock"),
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
            vec![dialog_heading(title, Some(text(desc))), dialog_actions(vec![btn("ask-cancel", button("Cancel")), btn("ask-confirm", b)])],
        ));
    }
    if v.pair_open {
        out.push(pair_dialog(v, cx));
    }
    if v.edit_open {
        out.push(edit_dialog(v, cx));
    }
    if v.reset_open {
        cx.on_click("reset-cancel", Msg::ResetOpen(false));
        cx.on_click("reset-confirm", Msg::ResetConfirm);
        out.push(dialog(
            cx,
            "reset-dialog",
            DialogSize::Base,
            DIALOG,
            Some(Msg::ResetOpen(false)),
            vec![
                dialog_heading(
                    "Reset access settings?",
                    Some(text("Keyboard and mouse, administrator windows, displays, sound and system details go back to their defaults.")),
                ),
                dialog_actions(vec![btn("reset-cancel", button("Cancel")), btn("reset-confirm", primary("Reset"))]),
            ],
        ));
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
                dialog_heading(
                    "Unlock remote access?",
                    Some(text("Remote Host reconnects to the dashboard. Viewers can connect again once you select Start.")),
                ),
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
    out
}

fn consent(v: &HostView, cx: &mut Cx<Msg>, p: &Prompt) -> Node {
    let c = &v.consent;
    let left = (p.expires_at - c.now).ceil().max(0.0) as u64;
    cx.on_click("consent-refuse", Msg::ConsentAnswer(false));
    cx.on_click("consent-allow", Msg::ConsentAnswer(true));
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
            cx.on_click("consent-clipboard", Msg::ConsentClipboard);
            g = g.child(keyed("consent-clipboard", Checkbox::new("Allow clipboard").checked(c.clipboard).render()));
        }
        if p.elevated {
            cx.on_click("consent-elevated", Msg::ConsentElevated);
            g = g.child(keyed("consent-elevated", Checkbox::new("Allow input in administrator windows").checked(c.elevated).render()));
        }
        kids.push(g.into());
    }
    if !c.error.is_empty() {
        kids.push(el("p").class("m-0 text-sm text-kumo-danger").text(c.error.clone()).into());
    }
    kids.push(dialog_actions(vec![btn("consent-refuse", button("Refuse")), btn("consent-allow", primary("Allow"))]));
    dialog(cx, "consent-dialog", DialogSize::Base, "grid gap-4 p-6", Some(Msg::ConsentAnswer(false)), kids)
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
                .children(items.iter().map(|i| {
                    el("li").class("flex gap-2").child(span().class("text-kumo-subtle -ml-3.5 w-1.5 shrink-0").text("•")).child(span().children(note_text(i)))
                })),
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
    actions = actions.child(span().class("flex-1")).child(btn("log-close", button(if installable { "Cancel" } else { "Close" })));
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
            dialog_heading("Update available", latest.map(|r| text(format!("Remote Host {} is available.", r.version)))),
            log.into(),
            actions.into(),
        ],
    )
}

fn level_dialog(v: &HostView, cx: &mut Cx<Msg>) -> Node {
    let s = v.status.as_ref();
    let current = s.map_or("control", |s| s.level.as_str());
    let waiting = s.filter(|s| s.level_saved != s.level).map_or(current, |s| s.level_saved.as_str());
    let mut r = Radio::new(LEVELS.iter().map(|(val, label, hint)| RadioItem::new(*label, *val).description(*hint)).collect()).value(&v.level.choice);
    r.legend = None;
    let mut n = r.render();
    if let Node::El(fs) = &mut n {
        if let Some(Node::El(items)) = fs.children.iter_mut().find(|c| matches!(c, Node::El(e) if e.get_attr("data-kumo-part") == Some("items"))) {
            for (i, c) in items.children.iter_mut().enumerate() {
                if let Node::El(label) = c {
                    let k = format!("level-{}", LEVELS[i].0);
                    label.attrs.push(("data-key".into(), k.clone()));
                    cx.on_click(&k, Msg::LevelChoice(LEVELS[i].0));
                }
            }
        }
    }
    cx.on_click("level-cancel", Msg::LevelOpen(false));
    cx.on_click("level-save", Msg::LevelChange);
    dialog(
        cx,
        "level-dialog",
        DialogSize::Lg,
        "grid gap-6 p-8",
        Some(Msg::LevelOpen(false)),
        vec![
            dialog_heading(
                "What may people do on this computer?",
                Some(text("This applies to everyone who connects. A lower level applies at once and ends sessions that need more. A higher one applies after Remote Host restarts. Windows asks for an administrator's permission when the level is saved for the whole computer.")),
            ),
            n,
            dialog_actions(vec![
                btn("level-cancel", button("Cancel")),
                btn("level-save", primary("Change").loading(v.level.busy).disabled(v.level.choice == waiting)),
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
                Some(text("Pair only with a dashboard you trust. It can control this computer when Remote Host starts.")),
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
            dialog_heading(
                "Pair this computer",
                Some(text("In your dashboard, open Add device and choose Copy pairing code. Paste it here. The code works once, for 10 minutes.")),
            ),
            el("form").child(field(cx, "pair-code", Some(text("Pairing code")), &p.text, Some("RMT1-"), "font-mono", error, false, Msg::PairText)).into(),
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
    let mut grid = div().class("grid grid-cols-5 gap-2");
    for (i, (kind, label, ic)) in DEVICE_ICONS.iter().enumerate() {
        let selected = e.kind == *kind;
        let key = format!("icon-{kind}");
        cx.on_click(&key, Msg::EditKind(kind));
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

#[allow(dead_code)]
fn _unused(_: El) {}
