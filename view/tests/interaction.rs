#[allow(dead_code)]
mod fixtures;
use fixtures::Harness;
use remote_host_view::{Msg, Op};
use remote_ui::kumo::layout::{Kind, Laid};
use remote_ui::kumo_native::accesskit::{Action, ActionRequest, TreeId};
use remote_ui::kumo_native::ui::{Button, Effect, Input, Key, KeyPress};

fn press(h: &mut Harness, key: Key) {
    h.ui.input(Input::Key(KeyPress { key, ctrl: false, shift: false, alt: false }));
}

#[test]
fn typing_immediately_after_pair_back_edits_the_code() {
    let mut h = Harness::new("unpaired");
    h.send(Msg::PairOpen(true));
    h.ui.input(Input::Text("RMT1-abc".into()));
    h.send(Msg::PairCheck);
    assert!(h.ui.app.pair.checked.is_some());
    press(&mut h, Key::Enter);
    assert!(h.ui.app.pair.checked.is_none());
    h.ui.input(Input::Text("d".into()));
    assert_eq!(h.ui.app.pair.text, "RMT1-abcd");
}

#[test]
fn icon_arrows_follow_selection_and_tab_leaves_the_grid() {
    let mut h = Harness::new("home");
    h.send(Msg::EditOpen(true));
    h.send(Msg::EditName("Changed".into()));
    press(&mut h, Key::Tab); // restore name
    press(&mut h, Key::Tab); // selected icon
    press(&mut h, Key::Right);
    assert_eq!(h.ui.app.edit.kind, "laptop");
    press(&mut h, Key::Right);
    assert_eq!(h.ui.app.edit.kind, "server");
    press(&mut h, Key::Down);
    assert_eq!(h.ui.app.edit.kind, "tablet");
    press(&mut h, Key::Tab);
    press(&mut h, Key::Enter);
    assert!(!h.ui.app.edit_open);
}

#[test]
fn access_level_arrows_ask_about_the_level_they_reach() {
    let mut h = Harness::new("home");
    // From the control on Home, the arrow asks instead of changing the level.
    for _ in 0..20 {
        if focused(&mut h) == "Control" {
            break;
        }
        press(&mut h, Key::Tab);
    }
    assert_eq!(focused(&mut h), "Control", "Tab reaches the level in effect");
    press(&mut h, Key::Right);
    h.settle();
    assert!(h.ui.app.level.open && calls(&h, "set_level").is_empty());
    assert_eq!(h.ui.app.level.choice, "administrative");
    assert_eq!(focused(&mut h), "Cancel", "Enter must not allow more by accident");
    press(&mut h, Key::Enter);
    h.settle();
    press(&mut h, Key::Left);
    h.settle();
    assert_eq!(h.ui.app.level.choice, "view", "from the level in effect again");
    assert_eq!(focused(&mut h), "Change");
}

#[test]
fn unrelated_messages_do_not_rearm_toast_timers() {
    let mut h = Harness::new("home");
    h.reply(Op::Unpair, Ok(serde_json::json!(true)));
    h.settle();
    let wake = h.ui.next_wake();
    // Make a duplicate timer observable before the existing polling timers.
    h.ui.app.toasts.last_mut().unwrap().until = Some(std::time::Instant::now());
    h.send(Msg::None);
    assert_eq!(h.ui.next_wake(), wake);
}

/// The middle of a control that can be used.
fn find(l: &Laid, key: &str) -> Option<(f32, f32)> {
    if matches!(&l.kind, Kind::Box(b) if b.key.as_deref() == Some(key)) {
        return Some((l.rect.x + l.rect.w / 2.0, l.rect.y + l.rect.h / 2.0));
    }
    l.children.iter().find_map(|c| find(c, key))
}

/// Clicks a control as the mouse does, in a window tall enough to show the whole page.
fn click(h: &mut Harness, key: &str) {
    h.ui.resize((960.0, 4000.0), 1.0);
    let (x, y) = h.ui.laid().and_then(|l| find(l, key)).unwrap_or_else(|| panic!("no {key}"));
    h.ui.input(Input::Move(x, y));
    h.ui.input(Input::Down(Button::Left, x, y));
    h.ui.input(Input::Up(Button::Left, x, y));
    h.settle();
}

/// The name of what has the keyboard.
fn focused(h: &mut Harness) -> String {
    let tree = h.ui.accessibility("Remote Connect");
    tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label()).unwrap_or_default().to_string()
}

/// What a screen reader adds to the first control with this name.
fn reason(h: &mut Harness, name: &str) -> Option<String> {
    let tree = h.ui.accessibility("Remote Connect");
    tree.nodes.iter().find(|(_, n)| n.label() == Some(name) && n.is_disabled()).and_then(|(_, n)| n.description()).map(String::from)
}

/// The words on screen.
fn words(h: &mut Harness) -> String {
    fn walk(l: &Laid, out: &mut String) {
        if let Kind::Para(p) = &l.kind {
            p.runs.iter().for_each(|r| out.push_str(&r.text));
            out.push('\n');
        }
        l.children.iter().for_each(|c| walk(c, out));
    }
    let mut out = String::new();
    if let Some(l) = h.ui.laid() {
        walk(l, &mut out);
    }
    out
}

/// What stands beside a label on the page.
fn value(h: &mut Harness, label: &str) -> String {
    let all = words(h);
    all.lines().skip_while(|l| *l != label).nth(1).unwrap_or_else(|| panic!("no {label} in {all}")).to_string()
}

fn calls(h: &Harness, cmd: &str) -> Vec<serde_json::Value> {
    h.host.calls.lock().unwrap().iter().filter(|(c, _)| c == cmd).map(|(_, a)| a.clone()).collect()
}

#[test]
fn settings_apply_at_once_one_after_another() {
    let mut h = Harness::new("settings");
    // Two switches before the host answers the first.
    h.ui.send(Msg::AskFirst);
    h.ui.send(Msg::Sound);
    let s = h.ui.app.status.clone().unwrap().settings;
    assert!(s.ask_before_connect && !s.allow.audio, "shown before the host answers");
    assert_eq!(calls(&h, "save_settings").len(), 1, "the second waits for the first");
    // A status read before the last change is not shown over it.
    let old = h.ui.app.shown() - 1;
    h.ui.send(Msg::Reply(old, Op::Status, Ok(h.host.status())));
    assert!(!h.ui.app.status.as_ref().unwrap().settings.allow.audio);
    h.settle();
    let saved = calls(&h, "save_settings");
    assert_eq!(saved.len(), 2);
    assert_eq!((&saved[1]["settings"]["askBeforeConnect"], &saved[1]["settings"]["allow"]["audio"]), (&serde_json::json!(true), &serde_json::json!(false)));
    let s = h.ui.app.status.clone().unwrap().settings;
    assert!(s.ask_before_connect && !s.allow.audio);
}

#[test]
fn a_refused_change_goes_back_and_says_why() {
    let mut h = Harness::new("settings");
    *h.host.refuse.lock().unwrap() = Some("The disk is full.".into());
    h.send(Msg::KeepAwake);
    assert!(!h.ui.app.status.as_ref().unwrap().settings.keep_awake);
    let toast = h.ui.app.toasts.last().unwrap();
    assert_eq!((toast.title.as_str(), toast.description.as_deref()), ("Couldn't change that", Some("The disk is full.")));
}

#[test]
fn while_someone_is_connected_only_what_allows_less_can_be_switched() {
    let mut h = Harness::new("settings+streaming");
    h.send(Msg::Advanced);
    // On already: off allows less. Ask first is off: on allows less.
    click(&mut h, "sound");
    assert!(!h.ui.app.status.as_ref().unwrap().settings.allow.audio);
    click(&mut h, "ask-first");
    assert!(h.ui.app.status.as_ref().unwrap().settings.ask_before_connect);
    let before = calls(&h, "save_settings").len();
    // Back on, or not asking any more, would allow more.
    click(&mut h, "sound");
    click(&mut h, "ask-first");
    // Nor can someone here keep their own session from ending.
    click(&mut h, "auto-disconnect");
    assert_eq!(calls(&h, "save_settings").len(), before);
    // The quality of a hidden tab is only a look.
    click(&mut h, "lower-hidden");
    assert!(!h.ui.app.status.as_ref().unwrap().settings.lower_hidden);
    assert_eq!(calls(&h, "save_settings").len(), before + 1);
}

#[test]
fn ending_inactive_sessions_and_lowering_hidden_tabs_can_be_switched_off() {
    let mut h = Harness::new("settings");
    click(&mut h, "auto-disconnect");
    click(&mut h, "lower-hidden");
    let saved = calls(&h, "save_settings");
    let last = &saved.last().unwrap()["settings"];
    assert_eq!((&last["autoDisconnect"], &last["lowerHidden"]), (&serde_json::json!(false), &serde_json::json!(false)));
}

#[test]
fn home_refreshes_its_clock_without_polling_for_load() {
    let mut h = Harness::new("home");
    let wait = h.ui.next_wake().unwrap().duration_since(std::time::Instant::now());
    assert!(wait > std::time::Duration::from_millis(500), "the window wakes in {wait:?}");
    let before = h.host.calls.lock().unwrap().len();
    h.send(Msg::UptimeTick);
    assert_eq!(h.host.calls.lock().unwrap().len(), before);
    h.send(Msg::Changed);
    assert_eq!(h.host.calls.lock().unwrap().len(), before + 1, "one status read when the host says something changed");
}

#[test]
fn one_button_pairs_starts_and_stops() {
    fn pressed(h: &mut Harness) -> Vec<serde_json::Value> {
        click(h, "power");
        calls(h, "set_connections")
    }
    let mut h = Harness::new("unpaired");
    assert!(pressed(&mut h).is_empty() && h.ui.app.pair_open, "not paired: Pair");
    let mut h = Harness::new("closed");
    assert_eq!(pressed(&mut h)[0]["enabled"], true);
    assert_eq!(pressed(&mut h)[1]["enabled"], false, "nobody is connected: it stops at once");
    // Someone would be cut off: it asks first.
    let mut h = Harness::new("running+streaming");
    assert!(pressed(&mut h).is_empty() && h.ui.app.stop_open);
    click(&mut h, "stop-confirm");
    assert_eq!(calls(&h, "set_connections")[0]["enabled"], false);
    assert!(!h.ui.app.stop_open);
    // The dashboard can't be reached: Stop and Start still work, and Reconnect tries at once.
    for (flags, next) in [("offline+problem", false), ("offline+problem+closed", true), ("offline", false), ("offline+retrying+problem", false)] {
        let mut h = Harness::new(flags);
        assert_eq!(pressed(&mut h)[0]["enabled"], next, "{flags}");
        assert!(!h.ui.app.stop_open);
    }
    let mut h = Harness::new("offline+problem");
    click(&mut h, "reconnect");
    assert_eq!(calls(&h, "reconnect").len(), 1);
    // After remote-connect disconnect it is the same as after Stop.
    for flags in ["held+offline", "held+offline+closed", "held+offline+unpaired"] {
        let mut h = Harness::new(flags);
        assert_eq!(value(&mut h, "Status"), "Stopped", "{flags}");
        assert_eq!(pressed(&mut h)[0]["enabled"], true, "{flags}");
        assert!(!h.ui.app.status.as_ref().unwrap().held);
    }
}

#[test]
fn diagnostics_is_a_page_and_home_knows_the_result() {
    let mut h = Harness::new("home");
    assert!(!calls(&h, "run_checks").is_empty(), "tested when the window opens");
    assert_eq!(h.ui.app.issues(), Some(2));
    assert!(calls(&h, "health").is_empty());
    click(&mut h, "open-diagnostics");
    assert!(h.ui.app.checks.open);
    let tree = h.ui.accessibility("Remote Connect");
    assert!(!tree.nodes.iter().any(|(_, n)| n.role() == remote_ui::kumo_native::accesskit::Role::Dialog), "no dialog");
    press(&mut h, Key::Escape);
    h.settle();
    assert!(!h.ui.app.checks.open);
    // A change the tests look at tests again.
    let before = calls(&h, "run_checks").len();
    h.host.changed.lock().unwrap()["connected"] = serde_json::json!(false);
    h.send(Msg::Changed);
    assert_eq!(calls(&h, "run_checks").len(), before + 1);
}

#[test]
fn a_paired_computer_can_unpair_from_home() {
    let mut h = Harness::new("home");
    click(&mut h, "home-unpair");
    assert!(h.ui.app.unpair_open);
    assert!(calls(&h, "unpair").is_empty());
    click(&mut h, "unpair-cancel");
    assert!(!h.ui.app.unpair_open);
    click(&mut h, "home-unpair");
    click(&mut h, "unpair-confirm");
    assert_eq!(calls(&h, "unpair").len(), 1);
}

#[test]
fn an_answer_counts_only_for_the_request_it_was_shown_for() {
    let mut h = Harness::new("consent");
    let allow = |h: &mut Harness| {
        let tree = h.ui.accessibility("Remote Connect");
        tree.nodes.iter().find(|(_, n)| n.label() == Some("Approve")).map(|(id, _)| *id).unwrap()
    };
    let first = allow(&mut h);
    let mut status = h.host.status();
    status["prompt"]["id"] = serde_json::json!("c2");
    h.reply(Op::Status, Ok(status));
    assert_eq!(h.ui.app.consent.prompt.as_ref().unwrap().id, "c2");
    assert_ne!(allow(&mut h), first, "a new request has controls of its own");
    // A late message, and a late action on the old control.
    for late in [Msg::ConsentAnswer("c1".into(), true), Msg::ConsentElevated("c1".into())] { h.ui.send(late); }
    h.ui.accessibility_action(&ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: first, data: None });
    assert!(calls(&h, "consent_answer").is_empty() && !h.ui.app.consent.elevated);
    h.ui.send(Msg::ConsentAnswer("c2".into(), true));
    assert_eq!(calls(&h, "consent_answer")[0]["id"], "c2");
}

#[test]
fn a_prompt_arrives_with_the_status_and_escape_declines_it() {
    let mut h = Harness::new("consent");
    assert_eq!(h.ui.app.consent.prompt.as_ref().unwrap().viewer, "Ada Lovelace");
    press(&mut h, Key::Escape);
    h.settle();
    let answer = &calls(&h, "consent_answer")[0];
    assert_eq!((&answer["id"], &answer["allow"]), (&serde_json::json!("c1"), &serde_json::json!(false)));
}

#[test]
fn setup_starts_a_paired_computer_with_windows_and_leaves_awake_to_the_person() {
    let mut h = Harness::new("setup");
    h.send(Msg::SetupNext);
    let step = |h: &Harness| h.ui.app.setup.as_ref().unwrap().step;
    assert_eq!(step(&h), 2, "paired already: nothing to do on the step between");
    h.send(Msg::SetupBack);
    assert_eq!(step(&h), 0);
    h.send(Msg::SetupNext);
    assert!(h.ui.app.setup_startup() && !h.ui.app.setup_awake());
    h.send(Msg::SetupAwake);
    h.send(Msg::SetupNext);
    assert_eq!(calls(&h, "set_startup")[0]["enabled"], true);
    assert_eq!(calls(&h, "save_settings")[0]["settings"]["keepAwake"], true);
    assert!(h.ui.app.setup.is_none());

    // Not paired: nothing to start with Windows for.
    let mut h = Harness::new("setup+unpaired");
    for _ in 0..3 {
        h.send(Msg::SetupNext);
    }
    assert!(calls(&h, "set_startup").is_empty() && calls(&h, "finish_setup").len() == 1);

    // Pairing goes on by itself.
    let mut h = Harness::new("setup+unpaired");
    h.send(Msg::SetupNext);
    assert_eq!(step(&h), 1);
    h.host.changed.lock().unwrap()["paired"] = serde_json::json!(true);
    h.send(Msg::Changed);
    assert_eq!((step(&h), focused(&mut h).as_str()), (2, "Keep it reachable"));
}

#[test]
fn permission_prompts_are_offered_only_at_the_administrative_level() {
    let shown = |h: &mut Harness| h.ui.laid().is_some_and(|l| format!("{l:?}").contains("Answer Windows permission prompts remotely"));
    let mut h = Harness::new("settings");
    h.settle();
    assert!(!shown(&mut h));
    let mut h = Harness::new("settings+admin");
    h.settle();
    assert!(shown(&mut h));
    click(&mut h, "prompts");
    h.settle();
    assert_eq!(calls(&h, "set_permission_prompts")[0]["enabled"], true);
    click(&mut h, "prompts");
    h.settle();
    assert_eq!(calls(&h, "set_permission_prompts")[1]["enabled"], false);
    // Someone connected can't turn it on for themselves.
    let mut h = Harness::new("settings+admin+streaming");
    h.settle();
    click(&mut h, "prompts");
    assert!(calls(&h, "set_permission_prompts").is_empty());
}

/// It works through the helper for permission prompts, so it is offered only once that is on, and starts off.
#[test]
fn remote_use_of_the_lock_screen_is_a_choice_of_its_own() {
    let shown = |h: &mut Harness| h.ui.laid().is_some_and(|l| format!("{l:?}").contains("Use the lock screen remotely"));
    let mut h = Harness::new("settings+admin");
    h.settle();
    assert!(!shown(&mut h));
    click(&mut h, "prompts");
    h.settle();
    assert!(shown(&mut h) && calls(&h, "set_lock_screen").is_empty());
    for (at, enabled) in [true, false].into_iter().enumerate() {
        click(&mut h, "lock-screen");
        h.settle();
        assert_eq!(calls(&h, "set_lock_screen")[at]["enabled"], enabled);
    }
    click(&mut h, "prompts");
    h.settle();
    assert!(!shown(&mut h));
}

#[test]
fn the_report_is_shown_before_it_is_copied() {
    let mut h = Harness::new("home");
    h.send(Msg::ReportOpen(true));
    assert!(h.ui.app.report.text.as_deref().unwrap().starts_with("# Remote Connect report"));
    h.send(Msg::ReportCopy);
    assert!(!h.ui.app.report.open);
    assert_eq!(h.ui.app.toasts.last().unwrap().title, "Report copied");
}

#[test]
fn the_test_log_shows_what_it_copies() {
    let mut h = Harness::new("home");
    click(&mut h, "open-diagnostics");
    let results = h.ui.app.checks.results.take();
    h.send(Msg::None);
    assert_eq!(reason(&mut h, "View log").as_deref(), Some("Run the tests first"));
    h.ui.app.checks.results = results;
    h.send(Msg::None);
    click(&mut h, "view-log");
    assert!(h.ui.app.checks.log);
    let bare = |s: &str| s.split_whitespace().collect::<String>();
    let shown = bare(&words(&mut h));
    h.ui.take_effects();
    click(&mut h, "test-log-copy");
    let copied = h.ui.take_effects().into_iter().find_map(|e| if let Effect::Copy(t) = e { Some(t) } else { None }).expect("copied");
    assert!(copied.starts_with("Remote Connect 0.4.2, tests at 6:24 PM\n\nVirtual display driver: Needs attention\n"), "failures first: {copied}");
    assert!(copied.contains("\n  $ remote-engine.exe probe\n    Run once"), "{copied}");
    for line in copied.lines().skip(1).filter(|l| l.starts_with("  ")) {
        assert!(shown.contains(&bare(line)), "{line} isn't shown");
    }
    assert_eq!(h.ui.app.toasts.last().unwrap().title, "Log copied");
    assert!(!h.ui.app.checks.log);
    // The button has the focus again, and Escape closes only the dialog.
    assert_eq!(focused(&mut h), "View log");
    press(&mut h, Key::Enter);
    assert!(h.ui.app.checks.log);
    press(&mut h, Key::Escape);
    assert!(!h.ui.app.checks.log && h.ui.app.checks.open);
    assert_eq!(focused(&mut h), "View log");
}

#[test]
fn the_shortcut_is_the_keys_pressed() {
    let mut h = Harness::new("settings+bare");
    h.send(Msg::Advanced);
    click(&mut h, "shortcut");
    assert!(h.ui.app.recording);
    // A letter alone would lock the computer while typing.
    press(&mut h, Key::Char("l".into()));
    assert!(h.ui.app.recording);
    h.ui.input(Input::Key(KeyPress { key: Key::Char("l".into()), ctrl: true, shift: true, alt: true }));
    h.settle();
    assert!(!h.ui.app.recording);
    assert_eq!(calls(&h, "save_settings")[0]["settings"]["stopShortcut"], "Ctrl+Alt+Shift+L");
}

#[test]
fn picking_a_level_asks_and_cancelling_leaves_the_real_one() {
    for (from, to) in [("home", "administrative"), ("home", "view"), ("view", "control"), ("admin", "control")] {
        let mut h = Harness::new(from);
        let real = h.ui.app.status.as_ref().unwrap().level.clone();
        click(&mut h, &format!("access-{to}"));
        assert!(h.ui.app.level.open && h.ui.app.level.choice == to, "{from}: asks, with {to} picked");
        let raises = to == "administrative" || from == "view";
        let label = remote_host_view::level_label(to);
        let said = words(&mut h);
        assert!(said.contains(&if raises { format!("Allow {label}?") } else { format!("Change to {label}?") }), "{said}");
        assert_eq!(said.contains("when Remote"), raises, "{said}");
        assert!(calls(&h, "set_level").is_empty(), "{from}: nothing changes before the answer");
        click(&mut h, "level-cancel");
        assert!(!h.ui.app.level.open && calls(&h, "set_level").is_empty());
        assert_eq!(h.ui.app.status.as_ref().unwrap().level, real);
        assert_eq!(focused(&mut h), remote_host_view::level_label(&real), "back on the level in effect");
        // Escape is the same as Cancel.
        click(&mut h, &format!("access-{to}"));
        press(&mut h, Key::Escape);
        h.settle();
        assert!(!h.ui.app.level.open && calls(&h, "set_level").is_empty());
        click(&mut h, &format!("access-{to}"));
        click(&mut h, "level-save");
        assert_eq!(calls(&h, "set_level")[0]["level"], to);
        assert!(!h.ui.app.level.open);
    }
}

#[test]
fn the_level_in_effect_asks_nothing_unless_it_would_change_something() {
    let mut h = Harness::new("home");
    click(&mut h, "access-control");
    assert!(!h.ui.app.level.open);
    // An earlier version turned something off beside it: one button gives it back.
    let mut h = Harness::new("narrowed");
    assert!(words(&mut h).contains("An older version turned off some permissions\n"));
    click(&mut h, "access-control");
    assert!(!h.ui.app.level.open);
    click(&mut h, "level-restore");
    assert_eq!(calls(&h, "set_level")[0]["level"], "control");
    assert!(!h.ui.app.level.busy);
    let mut h = Harness::new("narrowed+streaming");
    click(&mut h, "level-restore");
    assert!(calls(&h, "set_level").is_empty(), "that allows more, so not while someone is connected");
    // A higher level waits for a restart: the control shows the real one, and picking that takes the raise back.
    let mut h = Harness::new("raised");
    assert!(words(&mut h).contains("Administrative after restart"));
    click(&mut h, "access-control");
    click(&mut h, "level-save");
    assert_eq!(calls(&h, "set_level")[0]["level"], "control");
}

#[test]
fn a_waiting_level_can_be_applied_with_a_restart() {
    let restarts = |h: &Harness| calls(h, "restart_app");
    let mut h = Harness::new("raised");
    click(&mut h, "restart");
    assert!(!h.ui.app.level.restart_open, "nobody is cut off: nothing to ask");
    assert_eq!(restarts(&h), [serde_json::json!({ "confirmed": false })]);
    click(&mut h, "restart");
    assert_eq!(restarts(&h).len(), 1, "it is restarting already");
    // Picking the level that waits asks for the restart, not for the level again.
    let mut h = Harness::new("raised");
    click(&mut h, "access-administrative");
    assert!(h.ui.app.level.restart_open && !h.ui.app.level.open && restarts(&h).is_empty());
    assert!(words(&mut h).contains("Administrative applies after that."));
    click(&mut h, "restart-cancel");
    assert!(!h.ui.app.level.restart_open && restarts(&h).is_empty());
    // Someone would be cut off: it asks first.
    let mut h = Harness::new("raised+running+streaming+participants");
    click(&mut h, "restart");
    assert!(h.ui.app.level.restart_open && restarts(&h).is_empty());
    assert!(words(&mut h).contains("ends the connection"));
    assert_eq!(focused(&mut h), "Cancel");
    click(&mut h, "restart-confirm");
    assert_eq!(restarts(&h), [serde_json::json!({ "confirmed": true })]);
    // The host couldn't: it can be tried again.
    h.reply(Op::Restart, Err("No.".into()));
    assert!(!h.ui.app.level.restarting && !h.ui.app.level.restart_open);
    assert_eq!(h.ui.app.toasts.last().unwrap().title, "Couldn't restart Remote Connect");
    // Diagnostics offers the same, with the same question.
    let mut h = Harness::new("raised");
    h.send(Msg::ChecksOpen(true));
    click(&mut h, "fix-level");
    assert_eq!(restarts(&h), [serde_json::json!({ "confirmed": false })]);
    let mut h = Harness::new("raised+running+streaming+participants");
    h.send(Msg::ChecksOpen(true));
    click(&mut h, "fix-level");
    assert!(h.ui.app.level.restart_open && h.ui.app.checks.asking.is_none() && restarts(&h).is_empty());
    click(&mut h, "restart-cancel");
    assert_eq!(focused(&mut h), "Restart now");
    // Nothing waits: nothing to restart for.
    let mut h = Harness::new("home");
    assert!(find(h.ui.laid().unwrap(), "restart").is_none());
}

#[test]
fn the_installers_offer_comes_first_and_settles_the_notice() {
    let mut h = Harness::new("notice+offer");
    let shown = words(&mut h);
    assert!(shown.contains("The installer chose Administrative") && !shown.contains("off for everyone"), "{shown}");
    click(&mut h, "offer-keep");
    assert_eq!((calls(&h, "answer_level_offer").len(), calls(&h, "dismiss_level_notice").len()), (1, 1));
    let mut h = Harness::new("notice");
    assert!(words(&mut h).contains("Allow Administrative\n"));
}

#[test]
fn while_someone_is_connected_the_level_only_goes_down() {
    let mut h = Harness::new("running+streaming+participants");
    assert_eq!(reason(&mut h, "Administrative").as_deref(), Some("You can only lower it while someone is connected."));
    let laid = h.ui.laid().unwrap();
    assert!(find(laid, "access-view").is_some() && find(laid, "access-administrative").is_none(), "a higher level is disabled");
    // Nor by another way in.
    h.send(Msg::LevelAsk("administrative"));
    h.send(Msg::LevelAsk("control"));
    assert!(!h.ui.app.level.open);
    click(&mut h, "access-view");
    assert!(h.ui.app.level.open);
    assert!(words(&mut h).contains("ends connections"));
    click(&mut h, "level-save");
    assert_eq!(calls(&h, "set_level")[0]["level"], "view");
    // Someone connects while it asks about a higher one: it can't be confirmed.
    let mut h = Harness::new("home");
    click(&mut h, "access-administrative");
    h.host.changed.lock().unwrap()["occupied"] = serde_json::json!(true);
    h.send(Msg::Changed);
    click(&mut h, "level-save");
    assert!(calls(&h, "set_level").is_empty());
}

#[test]
fn a_lowered_level_can_be_locked_from_home_and_settings_has_no_second_control() {
    let mut h = Harness::new("view+unlocked");
    assert!(words(&mut h).contains("Anyone using this Windows account can raise this level again\n"));
    click(&mut h, "level-lock");
    assert_eq!(calls(&h, "lock_level").len(), 1);
    let mut h = Harness::new("settings+view+unlocked");
    let shown = words(&mut h);
    assert!(!shown.contains("Maximum access") && !shown.contains("raise this level again"), "{shown}");
}

#[test]
fn people_are_listed_once_below_the_name_with_control_first() {
    let mut h = Harness::new("home");
    assert_eq!(words(&mut h).matches("Connected people\n").count(), 1, "nobody: no empty list");
    assert_eq!(value(&mut h, "Connected people"), "0");

    let mut h = Harness::new("running+streaming+many");
    let shown = words(&mut h);
    let at = |s: &str| shown.find(s).unwrap_or_else(|| panic!("no {s:?} in {shown}"));
    assert!(at("LIVING-ROOM-PC") < at("Connected people") && at("Connected people") < at("Connection\n") && at("Connection\n") < at("This computer\n"));
    assert!(at("Ada Lovelace") < at("Grace Hopper"), "whoever is in control comes first");
    assert_eq!(shown.matches("Ada Lovelace\n").count(), 1);
    assert_eq!((shown.matches("Connected people\n").count(), h.ui.app.people()), (1, 4), "the list says how many");
    // Each with initials and what they can do now.
    let list = &shown[at("Connected people")..at("Connection\n")];
    assert_eq!((list.matches("Control\n").count(), list.matches("View only\n").count()), (1, 3), "{list}");
    assert!(["AL\n", "GH\n", "MF\n", "W\n"].iter().all(|i| list.contains(i)), "{list}");
    click(&mut h, "disconnect-p2");
    assert_eq!(calls(&h, "end_participant")[0]["id"], "p2");

    let mut admin = Harness::new("running+streaming+participants+admin");
    let shown = words(&mut admin);
    assert!(shown[..shown.find("This computer\n").unwrap()].contains("Administrative"), "{shown}");

    // A terminal alone is someone on this computer too.
    let mut h = Harness::new("terminal");
    assert!(words(&mut h).contains("Terminal\n"));
    assert_eq!((h.ui.app.people(), value(&mut h, "Status").as_str()), (1, "Running"));
    // With a terminal and a session it is still one person.
    let both = Harness::new("running+streaming+participants+terminal");
    assert_eq!(both.ui.app.people(), 2);
    // The dashboard hasn't said yet who it is.
    let unnamed = Harness::new("running+streaming");
    assert_eq!(unnamed.ui.app.people(), 1);
    click(&mut h, "end-terminal");
    assert_eq!(calls(&h, "end_terminal").len(), 1);
}

#[test]
fn home_says_each_state_once() {
    let mut h = Harness::new("problem+offline");
    let shown = words(&mut h);
    assert!(shown.contains("Not reachable\n") && shown.matches("Remote Server isn't running").count() == 1, "{shown}");
    click(&mut h, "open-checks");
    let shown = words(&mut h);
    assert_eq!(shown.matches("Remote Server isn't running").count(), 1, "{shown}");
    assert!(!shown.contains("Link to the dashboard"), "{shown}");
    // The last stream failed: it isn't called ready.
    let mut h = Harness::new("engine");
    assert_eq!(value(&mut h, "Status"), "Needs attention");
}

#[test]
fn diagnostics_shows_without_scrolling_in_the_usual_window() {
    for flags in ["home", "unpaired", "held+offline", "engine"] {
        let mut h = Harness::new(flags);
        let (_, y) = find(h.ui.laid().unwrap(), "open-diagnostics").unwrap();
        assert!(y < 660.0, "{flags}: Diagnostics is at {y}");
    }
}

#[test]
fn every_dialog_can_be_answered_in_the_smallest_window() {
    for (flags, step, last) in [
        ("home", Msg::LevelAsk("administrative"), "level-save"),
        ("home", Msg::EditOpen(true), "edit-save"),
        ("engine", Msg::ReportOpen(true), "report-copy"),
        ("home", Msg::TestLog(true), "test-log-copy"),
        ("update+streaming", Msg::LogOpen(true), "log-update"),
        ("raised+streaming", Msg::RestartAsk, "restart-confirm"),
        ("running+streaming", Msg::StopAsk, "stop-confirm"),
    ] {
        let mut h = Harness::new(flags);
        if matches!(step, Msg::TestLog(_)) {
            h.send(Msg::ChecksOpen(true));
        }
        h.send(step);
        h.png_at(560, 420);
        // Scrolled to the end, as the wheel does.
        h.ui.input(Input::Move(280.0, 80.0));
        for dialog in ["level-dialog", "edit-dialog", "report-dialog", "log-dialog", "test-log-dialog"] {
            h.ui.scroll_to(dialog, 5000.0);
        }
        let (_, y) = find(h.ui.laid().unwrap(), last).unwrap();
        assert!(y < 400.0, "{last} is out of reach at {y}");
    }
}

/// A control that can't be used says why to the mouse, to the keyboard, which skips the control itself, and to a
/// screen reader.
#[test]
fn the_reason_a_control_is_off_can_be_reached() {
    const LESS: &str = "While someone is connected you can only allow less, so a remote person can't give themselves more access.";
    const LATER: &str = "You can't change this while someone is connected.";
    const WATCH: &str = "Off, because people may only watch. Change Maximum access on Home.";
    // One of each kind of control, as drawing each takes the time a tooltip does.
    let drawn = |flags: &str, key: &str| [("settings+streaming", "terminal"), ("settings+streaming", "files-way"), ("running+streaming", "edit-device")].contains(&(flags, key));
    for (flags, key, name, why) in [
        ("settings+streaming", "terminal", "Remote terminal with your Windows account", "Needs Administrative as the maximum access on Home."),
        ("settings+admin+streaming", "terminal", "Remote terminal with your Windows account", LESS),
        ("settings+streaming", "files-way", "From this computer", LESS),
        ("settings+streaming", "shortcut", "Change", LATER),
        ("settings+streaming", "driver-change", "Uninstall", LATER),
        ("settings+view", "clipboard", "Copy and paste", WATCH),
        ("settings+view", "power", "Restart, sleep or shut down this computer", WATCH),
        ("settings+temporary", "ask-first", "Ask me before each connection", "Always on while this computer is paired for a limited time."),
        ("settings+admin+offline", "prompts", "Answer Windows permission prompts remotely", "Connect to the dashboard first."),
        ("running+streaming", "edit-device", "Edit device", LATER),
        ("narrowed+streaming", "level-restore", "Restore the permissions", LATER),
    ] {
        let mut h = Harness::new(flags);
        h.send(Msg::Advanced);
        h.ui.resize((960.0, 4000.0), 1.0);
        assert_eq!(reason(&mut h, name).as_deref(), Some(why), "{flags}: {name}");
        assert!(!words(&mut h).contains(why), "{flags}: {name} says it only when asked");
        // The mouse, over the control.
        let stop = format!("{key}-why");
        let (x, y) = find(h.ui.laid().unwrap(), &stop).unwrap_or_else(|| panic!("no {stop}"));
        h.ui.input(Input::Move(x, y));
        assert!(!drawn(flags, key) || shows_a_tooltip(&mut h), "{flags}: nothing over {key}");
        // The keyboard.
        h.ui.input(Input::Move(1.0, 3000.0));
        assert!(!drawn(flags, key) || !shows_a_tooltip(&mut h), "{flags}: a tooltip away from {key}");
        for _ in 0..60 {
            let tree = h.ui.accessibility("Remote Connect");
            let at = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
            if at.description() == Some(why) && find(h.ui.laid().unwrap(), &stop).is_some_and(|c| near(at, c)) {
                break;
            }
            press(&mut h, Key::Tab);
        }
        let tree = h.ui.accessibility("Remote Connect");
        let at = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
        assert_eq!(at.description(), Some(why), "{flags}: Tab doesn't reach {key}");
        assert!(!drawn(flags, key) || shows_a_tooltip(&mut h), "{flags}: nothing at {key} with the keyboard");
    }
    // Some options are off: the one in effect says why.
    let mut h = Harness::new("running+streaming");
    let tree = h.ui.accessibility("Remote Connect");
    let control = &tree.nodes.iter().find(|(_, n)| n.label() == Some("Control")).unwrap().1;
    assert_eq!(control.description(), Some("You can only lower it while someone is connected."));
}

/// Whether the node is the control around this point.
fn near(n: &remote_ui::kumo_native::accesskit::Node, (x, y): (f32, f32)) -> bool {
    n.bounds().is_some_and(|b| b.x0 <= x as f64 && x as f64 <= b.x1 && b.y0 <= y as f64 && y as f64 <= b.y1)
}

/// Waits as long as a tooltip does, then whether drawing the window again changes it.
fn shows_a_tooltip(h: &mut Harness) -> bool {
    let mut pm = remote_ui::kumo_native::tiny_skia::Pixmap::new(960, 4000).unwrap();
    h.ui.render(&mut pm);
    let before = pm.data().to_vec();
    std::thread::sleep(std::time::Duration::from_millis(700));
    h.ui.tick();
    h.ui.render(&mut pm);
    pm.data() != before
}

#[test]
fn a_test_that_failed_says_what_is_wrong_on_its_one_line() {
    let mut h = Harness::new("home");
    h.send(Msg::ChecksOpen(true));
    let shown = words(&mut h);
    assert!(shown.contains("Virtual display driver: Windows stopped the driver\n"), "{shown}");
    assert!(shown.contains("Streaming engine: The engine is older than this app\n"), "{shown}");
    assert!(shown.contains("Dashboard reachable\n") && !shown.contains("answered in 42 ms") && shown.contains("Not needed"), "{shown}");
}

#[test]
fn the_appearance_applies_at_once_and_is_saved_here() {
    use remote_ui::{kumo_native::ui::Effect, Appearance};
    let drawn = |h: &mut Harness| -> Vec<Appearance> {
        h.ui.take_effects().into_iter().filter_map(|e| if let Effect::Appearance(a) = e { Some(a) } else { None }).collect()
    };
    let mut h = Harness::new("settings+streaming");
    assert_eq!(drawn(&mut h), [Appearance::System], "settings from before it had the choice");
    click(&mut h, "appearance-light");
    assert_eq!(drawn(&mut h), [Appearance::Light], "also while someone is connected");
    assert_eq!(calls(&h, "save_settings").last().unwrap()["settings"]["appearance"], "light");
    press(&mut h, Key::Right);
    h.settle();
    assert_eq!(h.ui.app.status.as_ref().unwrap().settings.appearance, "dark", "arrows move on from the one picked");
    assert_eq!(drawn(&mut h), [Appearance::Dark]);
    // The host couldn't save it: back to what it has.
    *h.host.refuse.lock().unwrap() = Some("No.".into());
    h.send(Msg::Appearance(Appearance::System));
    assert_eq!(drawn(&mut h), [Appearance::System, Appearance::Dark]);
    assert!(h.ui.app.toasts.last().unwrap().error);
}

/// The status as the host sends it while a remote-connect command waits.
fn asks(h: &mut Harness, ask: serde_json::Value) {
    let mut status = h.host.status();
    status["ask"] = ask;
    h.reply(Op::FirstStatus, Ok(status));
}

#[test]
fn a_terminal_command_opens_its_question_and_hears_a_no() {
    for (scenario, what, cancel, confirm, does) in [
        ("home", "unpair", "unpair-cancel", "unpair-confirm", "unpair"),
    ] {
        let mut h = Harness::new(scenario);
        asks(&mut h, serde_json::json!({ "id": 7, "what": what }));
        assert!(calls(&h, does).is_empty(), "{what} waits for the person");
        click(&mut h, cancel);
        assert_eq!(calls(&h, "decline_ask"), [serde_json::json!({ "id": 7 })]);
        assert!(calls(&h, does).is_empty());
        // The next one, confirmed.
        asks(&mut h, serde_json::json!({ "id": 8, "what": what }));
        click(&mut h, confirm);
        assert_eq!(calls(&h, does).len(), 1);
        assert_eq!(calls(&h, "decline_ask").len(), 1);
    }
}

#[test]
fn a_question_goes_with_its_command() {
    let mut h = Harness::new("home");
    asks(&mut h, serde_json::json!({ "id": 1, "what": "unpair" }));
    assert!(h.ui.app.unpair_open);
    asks(&mut h, serde_json::Value::Null);
    assert!(!h.ui.app.unpair_open && calls(&h, "decline_ask").is_empty());
    // Opened here, by the person: nobody else closes it or hears about it.
    h.send(Msg::UnpairOpen(true));
    asks(&mut h, serde_json::Value::Null);
    assert!(h.ui.app.unpair_open);
    h.send(Msg::UnpairOpen(false));
    assert!(calls(&h, "decline_ask").is_empty());
}

#[test]
fn a_problem_can_be_closed_only_while_people_can_still_connect() {
    let close = |h: &mut Harness| find(h.ui.laid().unwrap(), "close-problem").is_some();
    for flags in ["problem+offline", "engine"] {
        let mut h = Harness::new(flags);
        h.settle();
        assert!(!close(&mut h), "{flags} stops people from connecting");
    }
    let mut h = Harness::new("problem");
    let said = words(&mut h);
    assert!(said.contains("Remote Server isn't running on this computer\n"), "{said}");
    click(&mut h, "close-problem");
    assert!(!words(&mut h).contains("Remote Server isn't running"));
    // Another problem is shown again.
    h.host.changed.lock().unwrap()["problem"] = serde_json::json!("The clipboard stopped working.");
    h.send(Msg::Changed);
    h.settle();
    assert!(words(&mut h).contains("The clipboard stopped working\n"));
}

#[test]
fn the_x_of_a_dialog_cancels_it() {
    for (flags, step) in [("home", Msg::UnpairOpen(true)), ("home", Msg::EditOpen(true)), ("home", Msg::LevelAsk("administrative")), ("running+streaming", Msg::StopAsk)] {
        let mut h = Harness::new(flags);
        h.send(step);
        h.settle();
        let key = ["unpair-dialog-x", "edit-dialog-x", "level-dialog-x", "stop-dialog-x"].into_iter().find(|k| find(h.ui.laid().unwrap(), k).is_some()).expect("an x");
        let before = h.host.calls.lock().unwrap().iter().filter(|c| c.0 != "status").count();
        click(&mut h, key);
        let a = &h.ui.app;
        assert!(!a.unpair_open && !a.edit_open && !a.level.open && !a.stop_open, "{key} closes");
        assert_eq!(h.host.calls.lock().unwrap().iter().filter(|c| c.0 != "status").count(), before, "{key} does nothing else");
    }
}

/// Takes the answer to `op` out of the ones on their way.
fn held(h: &mut Harness, op: impl Fn(&Op) -> bool) -> Msg {
    let mut queue = h.queue.borrow_mut();
    let at = queue.iter().position(|m| matches!(m, Msg::Reply(_, o, _) if op(o))).expect("it was asked");
    queue.remove(at)
}

/// The spinner holds an answer back. What it says about the link is old by then.
#[test]
fn a_late_answer_never_replaces_a_newer_status() {
    let mut h = Harness::new("held+offline");
    h.ui.send(Msg::Connections);
    let late = held(&mut h, |op| matches!(op, Op::Act { .. }));
    // The link comes back meanwhile, and the host says so. Nothing more happens after that.
    h.host.changed.lock().unwrap()["connected"] = serde_json::json!(true);
    h.host.changed.lock().unwrap()["held"] = serde_json::json!(false);
    h.send(Msg::Changed);
    assert!(h.ui.app.status.as_ref().unwrap().connected && h.ui.app.busy.is_some());
    let reads = calls(&h, "status").len();
    h.ui.send(late);
    assert!(h.ui.app.status.as_ref().unwrap().connected, "the old answer isn't shown, not even for a moment");
    assert!(h.ui.app.busy.is_none(), "but it ends the wait");
    h.settle();
    assert_eq!(calls(&h, "status").len(), reads + 1, "and the status is read once more");
    assert_eq!(value(&mut h, "Status"), "Running");
}

/// The same the other way round: a read that began before a command must not undo what the command says.
#[test]
fn a_read_from_before_a_command_is_read_again() {
    let mut h = Harness::new("home");
    h.ui.send(Msg::Changed);
    let old = held(&mut h, |op| matches!(op, Op::Status));
    let stopped = |h: &Harness| !h.ui.app.status.as_ref().unwrap().settings.allow_connections;
    h.ui.send(Msg::Connections);
    h.settle();
    assert!(stopped(&h));
    h.ui.send(old);
    assert!(stopped(&h));
    h.settle();
    assert!(stopped(&h));
}

#[test]
fn every_command_is_followed_by_a_fresh_status() {
    for (flags, msg) in [
        ("running+streaming+participants", Msg::EndParticipant("p2".into(), "Grace Hopper".into())),
        ("terminal", Msg::EndTerminal),
        ("view+unlocked", Msg::LevelLock),
        ("offer", Msg::LevelOffer(true)),
        ("narrowed", Msg::LevelRestore),
        ("notice", Msg::LevelNotice(false)),
        ("home", Msg::Connections),
        ("home", Msg::Reconnect),
        ("home", Msg::UnpairConfirm),
        ("settings", Msg::KeepAwake),
    ] {
        let mut h = Harness::new(flags);
        let last = |h: &Harness| h.host.calls.lock().unwrap().iter().map(|(c, _)| c.clone()).rfind(|c| c != "run_checks" && c != "vdd_status");
        h.send(msg.clone());
        assert_eq!(last(&h).as_deref(), Some("status"), "{flags}: {msg:?}");
    }
}

/// The host says something changed while a setting is being saved: it is read once that is done.
#[test]
fn a_change_during_a_save_is_not_lost() {
    let mut h = Harness::new("settings");
    h.ui.send(Msg::KeepAwake);
    let saved = held(&mut h, |op| matches!(op, Op::Change));
    h.host.changed.lock().unwrap()["streaming"] = serde_json::json!(true);
    h.send(Msg::Changed);
    assert!(!h.ui.app.status.as_ref().unwrap().streaming);
    h.ui.send(saved);
    h.settle();
    let s = h.ui.app.status.as_ref().unwrap();
    assert!(s.streaming && s.settings.keep_awake);
}

#[test]
fn while_the_link_comes_back_it_says_connecting_and_can_be_stopped() {
    use remote_ui::kumo_native::accesskit::Role;
    // After Reconnect, also with what was wrong before still in the status, and before the first try ended.
    for flags in ["offline+retrying", "offline+retrying+problem", "offline"] {
        let mut h = Harness::new(flags);
        assert_eq!(value(&mut h, "Status"), "Connecting", "{flags}");
        assert!(!words(&mut h).contains("Remote Server isn't running"), "{flags}");
        let tree = h.ui.accessibility("Remote Connect");
        let named = |name: &str| tree.nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some(name) && !n.is_disabled());
        assert!(named("Stop connections to this computer") && !named("Start connections to this computer"), "{flags}");
    }
    let mut h = Harness::new("offline+problem");
    assert_eq!(value(&mut h, "Status"), "Not reachable");
}

#[test]
fn this_computer_comes_last() {
    let mut h = Harness::new("home");
    let shown = words(&mut h);
    assert!(shown.find("Connection\n").unwrap() < shown.find("This computer\n").unwrap(), "{shown}");
}

#[test]
fn the_dashboard_opens_from_home() {
    let mut h = Harness::new("home");
    assert_eq!(value(&mut h, "Dashboard"), "https://remote.example.com");
    click(&mut h, "open-dashboard");
    assert_eq!(calls(&h, "open_dashboard"), [serde_json::json!({})]);
    h.reply(Op::Open("The dashboard didn't open"), Err("This computer isn't paired.".into()));
    assert_eq!(h.ui.app.toasts.last().unwrap().title, "The dashboard didn't open");
    let mut h = Harness::new("unpaired");
    assert!(find(h.ui.laid().unwrap(), "open-dashboard").is_none() && !words(&mut h).contains("Connection\n"), "nothing to show yet");
}

#[test]
fn an_update_asks_once_and_says_when_it_would_cut_someone_off() {
    for (flags, cuts) in [("update", false), ("update+running+streaming", true)] {
        let mut h = Harness::new(flags);
        click(&mut h, "view-notes");
        let said = words(&mut h);
        assert!(said.contains("Update to 0.5.0?\n") && !said.contains("Latest\n"), "{said}");
        assert_eq!(said.contains("ends the connection"), cuts, "{said}");
        assert!(calls(&h, "install_update").is_empty());
        click(&mut h, "log-update");
        assert_eq!(calls(&h, "install_update").len(), 1, "{flags}");
        assert!(!h.ui.app.updates.log_open);
    }
    // Closing the banner puts it off. Settings still has it.
    let mut h = Harness::new("update");
    click(&mut h, "close-update");
    assert!(!words(&mut h).contains("is available"));
    h.send(Msg::OpenSettings);
    assert!(words(&mut h).contains("Version 0.5.0 is available"));
}

/// Row buttons are one size, on every page and at both widths.
#[test]
fn row_buttons_have_one_size() {
    fn boxes<'a>(n: &'a Laid, out: &mut Vec<(&'a str, &'a Laid)>) {
        const ROWS: &[&str] = &["home-unpair", "open-dashboard", "disconnect-", "end-terminal", "level-", "restart", "fix-", "shortcut", "open-settings", "setup-back", "setup-next", "setup-pair", "check-updates"];
        if let Kind::Box(b) = &n.kind
            && let Some(k) = b.key.as_deref().filter(|k| ROWS.iter().any(|r| k.starts_with(r)) && !k.ends_with("-why"))
        {
            out.push((k, n));
        }
        n.children.iter().for_each(|c| boxes(c, out));
    }
    let pages: [(&str, Option<Msg>); 8] = [
        ("home", None),
        ("running+streaming+participants+terminal", None),
        ("admin+unlocked+narrowed", None),
        ("raised", None),
        ("home", Some(Msg::ChecksOpen(true))),
        ("settings", None),
        ("settings+admin", Some(Msg::Advanced)),
        ("setup+unpaired", Some(Msg::SetupNext)),
    ];
    for (flags, step) in pages {
        for width in [960.0, 560.0] {
            let mut h = Harness::new(flags);
            step.iter().cloned().for_each(|m| h.send(m));
            h.settle();
            h.ui.resize((width, 3000.0), 1.0);
            let mut found = vec![];
            boxes(h.ui.laid().unwrap(), &mut found);
            assert!(!found.is_empty(), "{flags}");
            for (k, n) in found {
                assert_eq!(n.rect.h, 36.0, "{flags} {width}: {k}");
                if matches!(k, "open-dashboard" | "open-settings") {
                    assert_eq!(n.rect.w, 36.0, "{flags} {width}: {k}");
                }
            }
        }
    }
}
