#[allow(dead_code)]
mod fixtures;
use fixtures::Harness;
use remote_host_view::Msg;
use remote_ui::kumo_native::ui::{Input, Key, KeyPress};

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
    h.send(Msg::Reply(remote_host_view::Op::Unpair, Ok(serde_json::json!(true))));
    let wake = h.ui.next_wake();
    // Make a duplicate timer observable before the existing polling timers.
    h.ui.app.toasts.last_mut().unwrap().until = Some(std::time::Instant::now());
    h.send(Msg::None);
    assert_eq!(h.ui.next_wake(), wake);
}
