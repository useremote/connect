//! What a screen reader finds on each screen of the Remote Connect window.

mod fixtures;
use fixtures::Harness;
use remote_host_view::Msg;
use remote_ui::kumo_native::accesskit::{Action, Node, NodeId, Role, Toggled, TreeUpdate};

fn tree(flags: &str, steps: &[Msg]) -> TreeUpdate {
    let mut h = Harness::new(flags);
    for m in steps {
        h.send(m.clone());
    }
    h.png();
    h.ui.accessibility("Remote Connect")
}

fn controls(tree: &TreeUpdate) -> impl Iterator<Item = &(NodeId, Node)> {
    tree.nodes.iter().filter(|(_, n)| {
        matches!(n.role(), Role::Button | Role::Link | Role::Switch | Role::CheckBox | Role::RadioButton | Role::Tab | Role::TextInput | Role::MultilineTextInput)
    })
}

fn named<'a>(tree: &'a TreeUpdate, role: Role, name: &str) -> &'a Node {
    let found = tree.nodes.iter().find(|(_, n)| n.role() == role && n.label().is_some_and(|l| l.contains(name)));
    let all: Vec<_> = tree.nodes.iter().filter_map(|(_, n)| n.label().map(|l| (n.role(), l))).collect();
    &found.unwrap_or_else(|| panic!("no {role:?} named {name:?} in {all:?}")).1
}

#[test]
fn every_control_on_every_screen_has_a_name() {
    let screens: [(&str, &[Msg]); 18] = [
        ("home", &[]),
        ("unpaired", &[]),
        ("running+streaming+participants+terminal+ask", &[]),
        ("held+offline", &[]),
        ("notice+offer+unlocked+streaming+many", &[]),
        ("update", &[]),
        ("settings", &[]),
        ("settings+admin", &[Msg::Advanced]),
        ("setup+unpaired", &[]),
        ("setup+unpaired", &[Msg::SetupNext]),
        ("unpaired", &[Msg::PairOpen(true)]),
        ("home", &[Msg::EditOpen(true)]),
        ("home", &[Msg::UnpairOpen(true)]),
        ("home", &[Msg::LevelAsk("view")]),
        ("home", &[Msg::ChecksOpen(true)]),
        ("home", &[Msg::ChecksOpen(true), Msg::TestLog(true)]),
        ("consent", &[]),
        ("update", &[Msg::LogOpen(true)]),
    ];
    for (flags, steps) in screens {
        let tree = tree(flags, steps);
        for (_, node) in controls(&tree) {
            assert!(node.label().is_some_and(|l| !l.trim().is_empty()), "{flags}: a {:?} has no name", node.role());
        }
        assert!(controls(&tree).count() > 2, "{flags}: hardly anything to work");
    }
}

#[test]
fn dialogs_are_modal_named_and_hold_the_focus() {
    for (flags, step) in [
        ("unpaired", Msg::PairOpen(true)),
        ("home", Msg::EditOpen(true)),
        ("home", Msg::UnpairOpen(true)),
        ("home", Msg::LevelAsk("view")),
        ("home", Msg::LevelAsk("administrative")),
        ("raised", Msg::LevelAsk("administrative")),
        ("running+streaming", Msg::StopAsk),
    ] {
        let tree = tree(flags, &[step]);
        let (id, dialog) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Dialog).unwrap_or_else(|| panic!("{flags}: no dialog"));
        assert!(dialog.is_modal(), "{flags}");
        assert!(dialog.label().is_some_and(|l| !l.is_empty()), "{flags}: the dialog has no name");
        // The dialog itself or something in it.
        let inside = |root: NodeId, wanted: NodeId| {
            let mut queue = vec![root];
            while let Some(next) = queue.pop() {
                if next == wanted {
                    return true;
                }
                queue.extend(tree.nodes.iter().find(|n| n.0 == next).into_iter().flat_map(|n| n.1.children().iter().copied()));
            }
            false
        };
        assert!(inside(*id, tree.focus), "{flags}: focus is outside the dialog");
    }
}

#[test]
fn the_consent_prompt_names_who_asks_and_offers_both_answers() {
    let tree = tree("consent", &[]);
    let dialog = &tree.nodes.iter().find(|(_, n)| n.role() == Role::Dialog).expect("the prompt is a dialog").1;
    assert!(dialog.label().unwrap().contains("Ada Lovelace"), "{:?}", dialog.label());
    assert!(dialog.description().is_some_and(|d| d.contains("screen")), "{:?}", dialog.description());
    for answer in ["Approve", "Decline"] {
        assert!(named(&tree, Role::Button, answer).supports_action(Action::Click));
    }
}

#[test]
fn settings_switches_say_what_they_are_and_whether_they_are_on() {
    let tree = tree("settings", &[]);
    let switches: Vec<_> = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Switch).collect();
    assert!(switches.len() > 3);
    for (_, s) in &switches {
        assert!(s.toggled().is_some() && s.label().is_some_and(|l| l != "Switch"), "{:?}", s.label());
    }
}

#[test]
fn text_fields_are_labelled() {
    let tree = tree("home", &[Msg::EditOpen(true)]);
    let field = named(&tree, Role::TextInput, "Name");
    assert_eq!(field.value(), Some("LIVING-ROOM-PC"));
    assert!(field.supports_action(Action::SetValue));
}

#[test]
fn each_level_says_what_it_allows() {
    let home = tree("home", &[]);
    for (_, label, hint) in remote_host_view::LEVELS {
        assert_eq!(named(&home, Role::RadioButton, label).description(), Some(hint));
    }
}

/// The page shows who is here. A screen reader hears that it changed.
#[test]
fn who_comes_and_goes_is_said_aloud() {
    let mut h = Harness::new("home");
    let said = |h: &mut Harness, words: &str| h.ui.accessibility("Remote Connect").nodes.iter().any(|(_, n)| n.role() == Role::Status && (n.label() == Some(words) || n.value() == Some(words)));
    for (streaming, words) in [(true, "Someone is viewing this computer"), (false, "Nobody is viewing this computer now")] {
        assert!(!said(&mut h, words));
        h.host.changed.lock().unwrap()["streaming"] = serde_json::json!(streaming);
        h.send(Msg::Changed);
        assert!(said(&mut h, words), "{words}");
        assert!(h.ui.app.toasts.is_empty(), "and nothing covers the page");
    }
}

#[test]
fn home_names_who_is_connected_and_the_access_control() {
    let tree = tree("running+streaming+participants+terminal", &[]);
    for name in ["Disconnect Ada Lovelace", "Disconnect Grace Hopper", "End Ada Lovelace's terminal"] {
        assert!(named(&tree, Role::Button, name).supports_action(Action::Click));
    }
    named(&tree, Role::RadioGroup, "Maximum access");
    let picked: Vec<_> = tree.nodes.iter().filter(|(_, n)| n.role() == Role::RadioButton && n.toggled() == Some(Toggled::True)).filter_map(|(_, n)| n.label()).collect();
    assert_eq!(picked, ["Control"]);
    assert_eq!(tree.nodes.iter().filter(|(_, n)| n.role() == Role::RadioButton).count(), 3);
    // Someone is connected: more access can't be picked.
    let more = named(&tree, Role::RadioButton, "Administrative");
    assert!(more.is_disabled() && !more.supports_action(Action::Click));
}
