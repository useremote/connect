//! What a screen reader finds on each screen of the Remote Server window.

mod fixtures;
use fixtures::Harness;
use remote_server_view::Msg;
use remote_ui::kumo_native::accesskit::{Node, NodeId, Role, TreeUpdate};

fn tree(page: &str, flags: &str, steps: Vec<Msg>) -> TreeUpdate {
    let mut h = Harness::new(page, flags);
    for m in steps {
        h.send(m);
    }
    h.png();
    h.ui.accessibility("Remote Server")
}

#[test]
fn setup_badge_reflects_whether_the_fixture_has_started() {
    let mut h = Harness::new("overview", "setup");
    let title = |h: &mut Harness, state: &str| {
        let tree = h.ui.accessibility("Remote Server");
        tree.nodes.iter().any(|(_, node)| node.value() == Some(state))
    };
    assert!(title(&mut h, "Stopped"));
    assert!(!title(&mut h, "Running"));
    h.send(Msg::SetupGo);
    h.send(Msg::Tick);
    assert!(title(&mut h, "Running"));
}

fn controls(tree: &TreeUpdate) -> impl Iterator<Item = &(NodeId, Node)> {
    tree.nodes.iter().filter(|(_, n)| {
        matches!(n.role(), Role::Button | Role::Link | Role::Switch | Role::CheckBox | Role::RadioButton | Role::Tab | Role::TextInput | Role::MultilineTextInput)
    })
}

#[test]
fn every_control_on_every_screen_has_a_name() {
    let screens: [(&str, &str, Vec<Msg>); 11] = [
        ("overview", "", vec![]),
        ("overview", "stopped+crash+gaveup", vec![]),
        ("overview", "settingserror+crash", vec![]),
        ("overview", "setup", vec![]),
        ("help", "", vec![]),
        ("backups", "", vec![]),
        ("settings", "", vec![]),
        ("settings", "custom", vec![]),
        ("settings", "proxy", vec![]),
        ("overview", "", vec![Msg::StopAsk]),
        ("help", "", vec![Msg::CopyReport]),
    ];
    for (page, flags, steps) in screens {
        let tree = tree(page, flags, steps);
        for (_, node) in controls(&tree) {
            assert!(node.label().is_some_and(|l| !l.trim().is_empty()), "{page} {flags}: a {:?} has no name", node.role());
        }
        assert!(controls(&tree).count() > 0, "{page} {flags}: nothing to work");
    }
}

#[test]
fn the_stop_confirmation_is_a_named_modal_dialog() {
    let tree = tree("overview", "", vec![Msg::StopAsk]);
    let dialog = &tree.nodes.iter().find(|(_, n)| n.role() == Role::Dialog).expect("a dialog").1;
    assert!(dialog.is_modal());
    assert!(dialog.label().is_some_and(|l| !l.is_empty()));
}
