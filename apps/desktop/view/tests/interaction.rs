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
fn access_level_tab_starts_at_the_saved_choice_and_arrows_wrap() {
    let mut h = Harness::new("home");
    h.send(Msg::LevelOpen(true));
    press(&mut h, Key::Tab);
    press(&mut h, Key::Down);
    assert_eq!(h.ui.app.level.choice, "administrative");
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

/// Clicks a control as the mouse does, in a window tall enough to show the whole page.
fn click(h: &mut Harness, key: &str) {
    fn find(l: &Laid, key: &str) -> Option<(f32, f32)> {
        if matches!(&l.kind, Kind::Box(b) if b.key.as_deref() == Some(key)) {
            return Some((l.rect.x + l.rect.w / 2.0, l.rect.y + l.rect.h / 2.0));
        }
        l.children.iter().find_map(|c| find(c, key))
    }
    h.ui.resize((960.0, 4000.0), 1.0);
    let (x, y) = h.ui.laid().and_then(|l| find(l, key)).unwrap_or_else(|| panic!("no {key}"));
    h.ui.input(Input::Move(x, y));
    h.ui.input(Input::Down(Button::Left, x, y));
    h.ui.input(Input::Up(Button::Left, x, y));
    h.settle();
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
    assert_eq!(h.ui.app.toasts.last().unwrap().description.as_deref(), Some("The disk is full."));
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
fn nothing_runs_while_idle_but_the_load_on_home() {
    let mut h = Harness::new("home");
    let wait = h.ui.next_wake().unwrap().duration_since(std::time::Instant::now());
    assert!(wait > std::time::Duration::from_millis(500), "the window wakes in {wait:?}");
    let before = h.host.calls.lock().unwrap().len();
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
    let mut h = Harness::new("held+offline");
    click(&mut h, "power");
    assert_eq!(calls(&h, "reconnect").len(), 1);
}

#[test]
fn diagnostics_is_a_page_and_home_knows_the_result() {
    let mut h = Harness::new("home");
    assert!(!calls(&h, "run_checks").is_empty(), "tested when the window opens");
    assert_eq!(h.ui.app.issues(), Some(2));
    assert!(h.ui.app.health.cpu.is_some());
    click(&mut h, "open-diagnostics");
    assert!(h.ui.app.checks.open);
    let tree = h.ui.accessibility("Remote Host");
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
fn an_answer_counts_only_for_the_request_it_was_shown_for() {
    let mut h = Harness::new("consent");
    let allow = |h: &mut Harness| {
        let tree = h.ui.accessibility("Remote Host");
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

#[test]
fn the_report_is_shown_before_it_is_copied() {
    let mut h = Harness::new("home");
    h.send(Msg::ReportOpen(true));
    assert!(h.ui.app.report.text.as_deref().unwrap().starts_with("# Remote Host report"));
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
