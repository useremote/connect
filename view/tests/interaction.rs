#[allow(dead_code)]
mod fixtures;
use fixtures::Harness;
use remote_host_view::{Msg, Op};
use remote_ui::kumo::layout::{Kind, Laid};
use remote_ui::kumo_native::accesskit::{Action, ActionRequest, TreeId};
use remote_ui::kumo_native::ui::{Button, Input, Key, KeyPress};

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
fn access_level_arrows_ask_with_the_choice_picked_and_wrap() {
    let mut h = Harness::new("home");
    // From the control on Home, the arrow asks instead of changing the level.
    for _ in 0..10 {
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
    assert!(focused(&mut h).starts_with("Administrative"));
    press(&mut h, Key::Right);
    assert_eq!(h.ui.app.level.choice, "view");
}

#[test]
fn unrelated_messages_do_not_rearm_toast_timers() {
    let mut h = Harness::new("home");
    h.send(Msg::Reply(Op::Unpair, Ok(serde_json::json!(true))));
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
    h.ui.send(Msg::Reply(Op::Status(0), Ok(h.host.status())));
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
    assert!(h.ui.app.toasts.last().unwrap().title.ends_with("The disk is full."));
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
    assert_eq!(calls(&h, "save_settings").len(), before);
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
    // Locked: only Unlock helps.
    let mut h = Harness::new("locked");
    assert!(pressed(&mut h).is_empty());
    // The dashboard can't be reached: Start is off, and Reconnect tries at once.
    for flags in ["offline+problem", "offline+problem+closed"] {
        let mut h = Harness::new(flags);
        assert!(pressed(&mut h).is_empty() && !h.ui.app.stop_open);
        click(&mut h, "reconnect");
        assert_eq!(calls(&h, "reconnect").len(), 1);
    }
    let mut h = Harness::new("held+offline");
    click(&mut h, "power");
    assert_eq!(calls(&h, "reconnect").len(), 1);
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
    let mut status = h.host.status();
    status["connected"] = serde_json::json!(false);
    h.send(Msg::Reply(Op::Act { failure: "", success: None }, Ok(status)));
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
        tree.nodes.iter().find(|(_, n)| n.label() == Some("Allow")).map(|(id, _)| *id).unwrap()
    };
    let first = allow(&mut h);
    let mut status = h.host.status();
    status["prompt"]["id"] = serde_json::json!("c2");
    h.ui.send(Msg::Reply(Op::Status(0), Ok(status)));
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
fn a_prompt_arrives_with_the_status_and_escape_refuses_it() {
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
    assert_eq!(calls(&h, "save_settings")[0]["settings"]["lockShortcut"], "Ctrl+Alt+Shift+L");
}

#[test]
fn picking_a_level_asks_and_cancelling_leaves_the_real_one() {
    for (from, to) in [("home", "administrative"), ("home", "view"), ("view", "control"), ("admin", "control")] {
        let mut h = Harness::new(from);
        let real = h.ui.app.status.as_ref().unwrap().level.clone();
        click(&mut h, &format!("access-{to}"));
        assert!(h.ui.app.level.open && h.ui.app.level.choice == to, "{from}: asks, with {to} picked");
        assert!(words(&mut h).contains("What may people do on this computer?"));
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
    // An earlier version turned something off beside it: choosing it again turns that on.
    let mut h = Harness::new("narrowed");
    assert!(words(&mut h).contains("Choose the level again to restore them."));
    click(&mut h, "access-control");
    click(&mut h, "level-save");
    assert_eq!(calls(&h, "set_level")[0]["level"], "control");
    // A higher level waits for a restart: the control shows the real one, and picking that takes the raise back.
    let mut h = Harness::new("raised");
    assert!(words(&mut h).contains("Administrative after restart"));
    click(&mut h, "access-control");
    click(&mut h, "level-save");
    assert_eq!(calls(&h, "set_level")[0]["level"], "control");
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
    // Raised inside the dialog: it can't be confirmed.
    click(&mut h, "level-administrative");
    click(&mut h, "level-save");
    assert!(calls(&h, "set_level").is_empty());
    click(&mut h, "level-view");
    click(&mut h, "level-save");
    assert_eq!(calls(&h, "set_level")[0]["level"], "view");
}

#[test]
fn a_lowered_level_can_be_locked_from_home_and_settings_has_no_second_control() {
    let mut h = Harness::new("view+unlocked");
    click(&mut h, "level-lock");
    assert_eq!(calls(&h, "lock_level").len(), 1);
    let mut h = Harness::new("settings+view+unlocked");
    let shown = words(&mut h);
    assert!(!shown.contains("Maximum access") && !shown.contains("isn't locked on this computer"), "{shown}");
}

#[test]
fn people_are_listed_once_below_the_name_with_control_first() {
    let mut h = Harness::new("home");
    assert!(!words(&mut h).contains("Connected now"), "nobody: no empty list");
    assert!(words(&mut h).contains("Nobody is connected."));

    let mut h = Harness::new("running+streaming+many");
    let shown = words(&mut h);
    let at = |s: &str| shown.find(s).unwrap_or_else(|| panic!("no {s:?} in {shown}"));
    assert!(at("LIVING-ROOM-PC") < at("Connected now") && at("Connected now") < at("Connection\n"));
    assert!(at("Ada Lovelace") < at("Grace Hopper"), "whoever is in control comes first");
    assert_eq!(shown.matches("Ada Lovelace").count(), 1);
    // Each with initials and what they can do now.
    let list = &shown[at("Connected now")..at("Connection\n")];
    assert_eq!((list.matches("Control\n").count(), list.matches("View only\n").count()), (1, 3), "{list}");
    assert!(["AL\n", "GH\n", "MF\n", "W\n"].iter().all(|i| list.contains(i)), "{list}");
    click(&mut h, "disconnect-p2");
    assert_eq!(calls(&h, "end_participant")[0]["id"], "p2");

    let mut admin = Harness::new("running+streaming+participants+admin");
    let shown = words(&mut admin);
    assert!(shown[..shown.find("Connection\n").unwrap()].contains("Administrative"), "{shown}");

    // A terminal alone is someone on this computer too.
    let mut h = Harness::new("terminal");
    assert!(words(&mut h).contains("Terminal\n") && !words(&mut h).contains("Nobody is connected."));
    click(&mut h, "end-terminal");
    assert_eq!(calls(&h, "end_terminal").len(), 1);
}

#[test]
fn home_says_each_state_once() {
    let mut h = Harness::new("held+offline");
    assert_eq!(words(&mut h).matches("until you reconnect").count(), 1);
    let mut h = Harness::new("locked+problem+offline");
    assert_eq!(words(&mut h).matches("until you unlock this computer").count(), 1);
    let mut h = Harness::new("problem+offline");
    let shown = words(&mut h);
    assert!(shown.contains("Offline\n") && shown.matches("Remote Server isn't running").count() == 1, "{shown}");
    click(&mut h, "open-checks");
    let shown = words(&mut h);
    assert_eq!(shown.matches("Remote Server isn't running").count(), 1, "{shown}");
    assert!(!shown.contains("Link to the dashboard"), "{shown}");
    // The last stream failed: it isn't called ready.
    let mut h = Harness::new("engine");
    assert!(!words(&mut h).contains("Ready. "));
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
        ("update", Msg::LogOpen(true), "log-update"),
        ("running+streaming", Msg::StopAsk, "stop-confirm"),
    ] {
        let mut h = Harness::new(flags);
        h.send(step);
        h.png_at(560, 420);
        // Scrolled to the end, as the wheel does.
        h.ui.input(Input::Move(280.0, 80.0));
        for dialog in ["level-dialog", "edit-dialog", "report-dialog", "log-dialog"] {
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
        ("offline+problem", "power", "Start connections to this computer", "This computer can't reach the dashboard."),
        ("locked", "power", "Start connections to this computer", "Unlock this computer first."),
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
    assert!(shown.contains("Dashboard reachable\n") && !shown.contains("answered in 42 ms") && !shown.contains("Not needed"), "{shown}");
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
    h.ui.send(Msg::Reply(Op::FirstStatus, Ok(status)));
}

#[test]
fn a_terminal_command_opens_its_question_and_hears_a_no() {
    for (scenario, what, cancel, confirm, does) in [
        ("home", "unpair", "unpair-cancel", "unpair-confirm", "unpair"),
        ("locked", "unblock", "unlock-cancel", "unlock-confirm", "unlock"),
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
    assert!(words(&mut h).contains("Remote Server isn't running"));
    click(&mut h, "close-problem");
    assert!(!words(&mut h).contains("Remote Server isn't running"));
    // Another problem is shown again.
    h.host.changed.lock().unwrap()["problem"] = serde_json::json!("The clipboard stopped working.");
    h.send(Msg::Changed);
    h.settle();
    assert!(words(&mut h).contains("The clipboard stopped working."));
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
