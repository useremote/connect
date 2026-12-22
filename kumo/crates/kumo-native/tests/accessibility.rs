//! The accessibility tree and the actions on it, without a window.

use kumo::prelude::*;
use kumo_native::accesskit::{Action, ActionData, ActionRequest, Live, Node as A11y, NodeId, Role, Toggled, TreeId, TreeUpdate};
use kumo_native::ui::{keyed, App, Ctl, Cx, Ui};

#[derive(Default)]
struct Form {
    name: String,
    on: bool,
    dialog: bool,
    saved: u32,
}

#[derive(Clone)]
enum Msg {
    Name(String),
    Toggle,
    Open,
    Close,
    Save,
}

impl App for Form {
    type Msg = Msg;
    fn view(&self, cx: &mut Cx<Msg>) -> Node {
        cx.on_input("name", &self.name, Msg::Name);
        cx.on_click("share", Msg::Toggle);
        cx.on_click("open", Msg::Open);
        cx.scroll("page");
        let mut root = div()
            .class("flex h-full flex-col")
            .child(keyed(
                "page",
                div()
                    .class("flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-4")
                    .child(el("h1").class("text-xl").text("Settings"))
                    .child(div().class("grid gap-2").child(el("label").text("Device name")).child(keyed("name", el("input").class("h-9 ring").attr("value", self.name.clone()))))
                    .child(keyed("share", Switch::new("Share sound").checked(self.on).render()))
                    .child(keyed("open", Button::new("Remove").render()))
                    .child(div().attr("role", "status").text("Saved"))
                    .children((0..30).map(|i| div().class("h-10").text(format!("Log line {i}")))),
            ));
        if self.dialog {
            cx.modal("dialog", Some(Msg::Close));
            cx.on_click("yes", Msg::Save);
            root = root.child(div().class("absolute inset-0").child(keyed(
                "dialog",
                div()
                    .attr("role", "dialog")
                    .class("absolute top-8 left-8 w-64 bg-kumo-base p-4")
                    .child(el("h2").text("Allow Ada to connect?"))
                    .child(el("p").text("They will see your screen."))
                    .child(keyed("yes", Button::new("Allow").render())),
            )));
        }
        root.into()
    }
    fn update(&mut self, msg: Msg, _: &mut Ctl<Msg>) {
        match msg {
            Msg::Name(n) => self.name = n,
            Msg::Toggle => self.on = !self.on,
            Msg::Open => self.dialog = true,
            Msg::Close => self.dialog = false,
            Msg::Save => self.saved += 1,
        }
    }
}

fn find<'a>(tree: &'a TreeUpdate, role: Role, name: &str) -> (NodeId, &'a A11y) {
    let found = tree.nodes.iter().find(|(_, n)| n.role() == role && (n.label() == Some(name) || n.value() == Some(name)));
    let (id, node) = found.unwrap_or_else(|| panic!("no {role:?} named {name:?} in {:#?}", tree.nodes.iter().map(|(_, n)| (n.role(), n.label(), n.value())).collect::<Vec<_>>()));
    (*id, node)
}

fn ask(ui: &mut Ui<Form>, target_node: NodeId, action: Action, data: Option<ActionData>) {
    ui.accessibility_action(&ActionRequest { action, target_tree: TreeId::ROOT, target_node, data });
}

#[test]
fn roles_names_states_and_actions() {
    let mut ui = Ui::new(Form::default(), Mode::Dark, (400.0, 300.0), 1.5);
    ui.set_reduced_motion(true);
    let tree = ui.accessibility("Demo");
    find(&tree, Role::Window, "Demo");
    find(&tree, Role::Heading, "Settings");
    let (name, field) = find(&tree, Role::TextInput, "Device name");
    assert!(field.supports_action(Action::SetValue));
    let (share, switch) = find(&tree, Role::Switch, "Share sound");
    assert_eq!(switch.toggled(), Some(Toggled::False));
    assert_eq!(find(&tree, Role::Status, "Saved").1.live(), Some(Live::Polite));
    let (page, scroller) = find_scroller(&tree);
    assert!(scroller.supports_action(Action::ScrollDown));
    // Every child is in the tree exactly once.
    let mut children: Vec<NodeId> = tree.nodes.iter().flat_map(|(_, n)| n.children().iter().copied()).collect();
    assert_eq!(children.len(), tree.nodes.len() - 1);
    children.sort_by_key(|i| i.0);
    children.dedup();
    assert_eq!(children.len(), tree.nodes.len() - 1);

    ask(&mut ui, share, Action::Click, None);
    assert!(ui.app.on);
    ask(&mut ui, name, Action::SetValue, Some(ActionData::Value("Study".into())));
    assert_eq!(ui.app.name, "Study");
    ask(&mut ui, name, Action::Focus, None);
    let tree = ui.accessibility("Demo");
    assert_eq!(tree.focus, name, "the same element keeps its id across frames");
    assert_eq!(find(&tree, Role::Switch, "Share sound").1.toggled(), Some(Toggled::True));
    assert_eq!(find(&tree, Role::TextInput, "Device name").1.value(), Some("Study"));

    // A line far below the fold comes into view.
    let before = find(&tree, Role::Label, "Log line 29").1.bounds().unwrap().y0;
    ask(&mut ui, page, Action::ScrollDown, None);
    let tree = ui.accessibility("Demo");
    assert!(find(&tree, Role::Label, "Log line 29").1.bounds().unwrap().y0 < before);
}

fn find_scroller(tree: &TreeUpdate) -> (NodeId, &A11y) {
    let (id, node) = tree.nodes.iter().find(|(_, n)| n.role() == Role::ScrollView).expect("a scroll view");
    (*id, node)
}

#[test]
fn an_open_dialog_is_announced_and_keeps_actions_inside() {
    let mut ui = Ui::new(Form::default(), Mode::Dark, (400.0, 300.0), 1.0);
    let tree = ui.accessibility("Demo");
    let (share, _) = find(&tree, Role::Switch, "Share sound");
    ui.send(Msg::Open);
    let tree = ui.accessibility("Demo");
    let (dialog, node) = find(&tree, Role::Dialog, "Allow Ada to connect?");
    assert!(node.is_modal());
    assert_eq!(node.live(), Some(Live::Assertive));
    assert_eq!(node.description(), Some("They will see your screen."));
    assert_eq!(tree.focus, dialog);
    ask(&mut ui, share, Action::Click, None);
    assert!(!ui.app.on, "nothing behind the dialog can be worked");
    let (allow, _) = find(&tree, Role::Button, "Allow");
    ask(&mut ui, allow, Action::Click, None);
    assert_eq!(ui.app.saved, 1);
}
