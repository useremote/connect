//! The window as assistive technology sees it: an AccessKit tree read from the last laid out frame. Roles come
//! from `role` attributes and tags, names from `aria-label`, the element's text or the label before it, and keyed
//! elements answer actions. Boxes that mean nothing on their own are left out and their children move up.

use accesskit::{Action, Affine, Live, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate};
use kumo::layout::{BoxPaint, Kind, Laid};
use kumo::node::States;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

/// The window itself.
pub const ROOT: NodeId = NodeId(1);

/// What a keyed element does, as far as the tree cares.
#[derive(Default)]
pub(crate) struct Info<'a> {
    pub click: bool,
    /// The committed value of a text field.
    pub value: Option<&'a str>,
    pub focusable: bool,
    pub scroll: bool,
    pub modal: bool,
    pub disabled: bool,
    pub tooltip: Option<&'a str>,
}

pub(crate) struct Source<'a> {
    pub laid: &'a Laid,
    pub title: &'a str,
    pub scale: f32,
    pub focused: Option<&'a str>,
    pub info: &'a dyn Fn(&str) -> Info<'a>,
}

/// The tree, and which keyed element each node with actions stands for.
pub(crate) fn build(source: &Source) -> (TreeUpdate, HashMap<NodeId, String>) {
    let mut walk = Walk { source, nodes: Vec::new(), keys: HashMap::new(), used: HashSet::from([ROOT]), focus: None, modal: None };
    let children = walk.children(source.laid, ROOT, false);
    let mut root = Node::new(Role::Window);
    root.set_label(source.title);
    root.set_children(children);
    // Bounds are in layout pixels.
    root.set_transform(Affine::scale(source.scale as f64));
    walk.nodes.push((ROOT, root));
    // An open dialog with nothing focused in it has the focus itself, so it is announced.
    let focus = walk.focus.or(walk.modal).unwrap_or(ROOT);
    let update = TreeUpdate { nodes: walk.nodes, tree: Some(TreeInfo::new(ROOT)), tree_id: TreeId::ROOT, focus };
    (update, walk.keys)
}

struct Walk<'a, 'b> {
    source: &'b Source<'a>,
    nodes: Vec<(NodeId, Node)>,
    keys: HashMap<NodeId, String>,
    used: HashSet<NodeId>,
    focus: Option<NodeId>,
    modal: Option<NodeId>,
}

fn attr<'a>(b: &'a BoxPaint, name: &str) -> Option<&'a str> {
    b.semantics.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn boxed(l: &Laid) -> Option<&BoxPaint> {
    match &l.kind {
        Kind::Box(b) => Some(b),
        _ => None,
    }
}

/// All the text in a subtree, leaving out what is hidden and what names itself (nested controls).
fn text_of(l: &Laid, out: &mut String) {
    match &l.kind {
        Kind::Para(p) => {
            let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            let text = text.trim();
            if !text.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(text);
            }
        }
        Kind::Box(b) if attr(b, "aria-hidden") == Some("true") || !b.visible => {}
        _ => {
            for c in &l.children {
                if boxed(c).is_some_and(|b| b.tag == "button") {
                    continue;
                }
                text_of(c, out);
            }
        }
    }
}

fn text(l: &Laid) -> String {
    let mut out = String::new();
    text_of(l, &mut out);
    out
}

/// The first descendant (or the element itself) that is a checkbox, radio button or switch.
fn choice(l: &Laid) -> Option<&BoxPaint> {
    let b = boxed(l)?;
    if matches!(attr(b, "role"), Some("checkbox" | "radio" | "switch")) || matches!(attr(b, "type"), Some("checkbox" | "radio")) {
        return Some(b);
    }
    l.children.iter().find_map(choice)
}

fn role_of(b: &BoxPaint) -> Option<Role> {
    if let Some(role) = attr(b, "role") {
        let role = match role {
            "dialog" => Role::Dialog,
            "alertdialog" => Role::AlertDialog,
            "alert" => Role::Alert,
            "status" => Role::Status,
            "log" => Role::Log,
            "switch" => Role::Switch,
            "checkbox" => Role::CheckBox,
            "radio" => Role::RadioButton,
            "radiogroup" => Role::RadioGroup,
            "tab" => Role::Tab,
            "tablist" => Role::TabList,
            "tabpanel" => Role::TabPanel,
            "menu" => Role::Menu,
            "menuitem" => Role::MenuItem,
            "listbox" => Role::ListBox,
            "option" => Role::ListBoxOption,
            "combobox" => Role::EditableComboBox,
            "progressbar" => Role::ProgressIndicator,
            "meter" => Role::Meter,
            "slider" => Role::Slider,
            "img" => Role::Image,
            "group" => Role::Group,
            "grid" => Role::Grid,
            "button" => Role::Button,
            "link" => Role::Link,
            "tooltip" => Role::Tooltip,
            "region" => Role::Region,
            "banner" => Role::Banner,
            "navigation" => Role::Navigation,
            "main" => Role::Main,
            _ => return None,
        };
        return Some(role);
    }
    Some(match b.tag.as_str() {
        "button" => Role::Button,
        "a" => Role::Link,
        "textarea" => Role::MultilineTextInput,
        "input" => match attr(b, "type") {
            Some("checkbox") => Role::CheckBox,
            Some("radio") => Role::RadioButton,
            Some("password") => Role::PasswordInput,
            Some("hidden") => return None,
            _ => Role::TextInput,
        },
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Role::Heading,
        "ul" | "ol" => Role::List,
        "li" => Role::ListItem,
        "nav" => Role::Navigation,
        "header" => Role::Header,
        "main" => Role::Main,
        "table" => Role::Table,
        "tr" => Role::Row,
        "td" => Role::Cell,
        "th" => Role::ColumnHeader,
        "meter" => Role::Meter,
        "progress" => Role::ProgressIndicator,
        "fieldset" | "form" => Role::Group,
        _ => return None,
    })
}

/// Roles that are one thing to a screen reader: their content is their name, not children.
fn atomic(role: Role) -> bool {
    matches!(
        role,
        Role::Button | Role::Link | Role::Switch | Role::CheckBox | Role::RadioButton | Role::Tab | Role::MenuItem | Role::ListBoxOption
            | Role::TextInput | Role::PasswordInput | Role::MultilineTextInput | Role::EditableComboBox | Role::Meter | Role::ProgressIndicator
            | Role::Slider | Role::Image | Role::Heading
    )
}

/// Whether a role takes its name from a `label` element before it when it has none of its own.
fn labelled(role: Role) -> bool {
    matches!(role, Role::TextInput | Role::PasswordInput | Role::MultilineTextInput | Role::EditableComboBox | Role::CheckBox | Role::Switch | Role::RadioGroup)
}

impl Walk<'_, '_> {
    fn id(&mut self, parent: NodeId, key: Option<&str>, ordinal: usize) -> NodeId {
        let mut salt = 0u8;
        loop {
            let mut h = DefaultHasher::new();
            match key {
                Some(key) => key.hash(&mut h),
                None => (parent.0, ordinal).hash(&mut h),
            }
            salt.hash(&mut h);
            // Never the root's.
            let id = NodeId(h.finish() | 2);
            if self.used.insert(id) {
                return id;
            }
            salt += 1;
        }
    }

    /// The nodes for an element's children, in order.
    fn children(&mut self, l: &Laid, parent: NodeId, disabled: bool) -> Vec<NodeId> {
        let mut out = Vec::new();
        // The text of the last label before a control names it.
        let mut label: Option<String> = None;
        for (i, c) in l.children.iter().enumerate() {
            note_label(c, &mut label);
            self.node(c, parent, i + 1, disabled, &mut label, &mut out);
        }
        out
    }

    fn node(&mut self, l: &Laid, parent: NodeId, ordinal: usize, disabled: bool, label: &mut Option<String>, out: &mut Vec<NodeId>) {
        let bounds = Rect { x0: l.rect.x as f64, y0: l.rect.y as f64, x1: (l.rect.x + l.rect.w) as f64, y1: (l.rect.y + l.rect.h) as f64 };
        let b = match &l.kind {
            Kind::Para(_) => {
                let text = text(l);
                if !text.is_empty() {
                    let id = self.id(parent, None, ordinal);
                    let mut node = Node::new(Role::Label);
                    node.set_value(text);
                    node.set_bounds(bounds);
                    self.nodes.push((id, node));
                    out.push(id);
                }
                return;
            }
            // Kumo's loader: the only picture that means something by itself.
            Kind::Vector { body, .. } if body.contains("animateTransform") => {
                let id = self.id(parent, None, ordinal);
                let mut node = Node::new(Role::ProgressIndicator);
                node.set_label("Loading");
                node.set_bounds(bounds);
                self.nodes.push((id, node));
                out.push(id);
                return;
            }
            Kind::Vector { .. } | Kind::Icon { .. } => return,
            Kind::Box(b) => b,
        };
        if attr(b, "aria-hidden") == Some("true") || !b.visible {
            return;
        }
        let disabled = disabled || b.states.contains(States::DISABLED) || attr(b, "disabled").is_some() || attr(b, "aria-disabled") == Some("true");
        let info = b.key.as_deref().map(|k| (self.source.info)(k)).unwrap_or_default();
        // A keyed wrapper around a radio button, checkbox or switch is that control.
        let merged = if info.click && !matches!(attr(b, "role"), Some("checkbox" | "radio" | "switch")) { choice(l) } else { None };
        let mut role = merged.and_then(role_of).or_else(|| role_of(b));
        if role.is_none() {
            role = if info.value.is_some() {
                Some(Role::TextInput)
            } else if info.click {
                Some(Role::Button)
            } else if info.modal {
                Some(Role::Dialog)
            } else if info.scroll && l.scroll.1 > 0.5 {
                Some(Role::ScrollView)
            } else if info.focusable || b.label.is_some() {
                Some(Role::Group)
            } else {
                None
            };
        }
        let Some(role) = role else {
            // Means nothing on its own: its children belong to the parent.
            for (i, c) in l.children.iter().enumerate() {
                note_label(c, label);
                // Wrapping, so that each place in the tree keeps its own id.
                self.node(c, parent, ordinal.wrapping_mul(1009).wrapping_add(i + 1), disabled, label, out);
            }
            return;
        };
        let id = self.id(parent, b.key.as_deref(), ordinal);
        let mut node = Node::new(role);
        node.set_bounds(bounds);
        let state = merged.unwrap_or(b);
        let mut name = b.label.clone().or_else(|| merged.and_then(|m| m.label.clone())).filter(|n| !n.is_empty());
        if atomic(role) && !matches!(role, Role::TextInput | Role::PasswordInput | Role::MultilineTextInput | Role::EditableComboBox) {
            name = name.or_else(|| Some(text(l)).filter(|t| !t.is_empty()));
        }
        if labelled(role) {
            name = name.or_else(|| label.take().filter(|t| !t.is_empty()));
        }
        name = name.or_else(|| attr(b, "placeholder").map(String::from)).or_else(|| info.tooltip.map(String::from));
        match role {
            Role::Status => node.set_live(Live::Polite),
            Role::Alert => node.set_live(Live::Assertive),
            Role::Log => node.set_live(Live::Polite),
            Role::Dialog | Role::AlertDialog => {
                node.set_live(Live::Assertive);
                if info.modal {
                    node.set_modal();
                    self.modal = Some(id);
                }
                // Named by its heading, described by the rest of its text.
                name = name.or_else(|| heading(l).map(text));
                let all = text(l);
                if let Some(rest) = name.as_deref().and_then(|n| all.strip_prefix(n)).map(str::trim).filter(|r| !r.is_empty()) {
                    node.set_description(rest);
                }
            }
            _ => {}
        }
        // A live region is announced by its name.
        if matches!(role, Role::Status | Role::Alert) {
            name = name.or_else(|| Some(text(l)).filter(|t| !t.is_empty()));
        }
        if let Some(name) = &name {
            node.set_label(name.as_str());
        }
        if role == Role::Heading {
            node.set_level(b.tag.strip_prefix('h').and_then(|n| n.parse().ok()).unwrap_or(2));
        }
        if let Some(tip) = info.tooltip.filter(|t| name.as_deref() != Some(*t)) {
            node.set_description(tip);
        }
        if let Some(value) = info.value {
            // A password is never read out.
            if role != Role::PasswordInput {
                node.set_value(value);
            }
            if let Some(p) = attr(b, "placeholder") {
                node.set_placeholder(p);
            }
        }
        for (name, set) in [("aria-valuenow", 0), ("aria-valuemin", 1), ("aria-valuemax", 2)] {
            if let Some(v) = attr(b, name).and_then(|v| v.parse::<f64>().ok()) {
                match set {
                    0 => node.set_numeric_value(v),
                    1 => node.set_min_numeric_value(v),
                    _ => node.set_max_numeric_value(v),
                }
            }
        }
        if matches!(role, Role::CheckBox | Role::RadioButton | Role::Switch) {
            node.set_toggled(match attr(state, "aria-checked") {
                Some("mixed") => Toggled::Mixed,
                Some(v) => (v == "true").into(),
                None => state.states.contains(States::CHECKED).into(),
            });
        }
        if let Some(v) = attr(state, "aria-selected").or_else(|| attr(state, "aria-current")) {
            node.set_selected(v != "false");
        }
        if let Some(v) = attr(state, "aria-expanded") {
            node.set_expanded(v == "true");
        }
        if disabled || info.disabled {
            node.set_disabled();
        }
        if let Some(key) = &b.key {
            self.keys.insert(id, key.clone());
            node.add_action(Action::ScrollIntoView);
            if !info.disabled {
                if info.click {
                    node.add_action(Action::Click);
                }
                if info.focusable {
                    node.add_action(Action::Focus);
                }
                if info.value.is_some() {
                    node.add_action(Action::SetValue);
                }
            }
            if info.scroll && l.scroll.1 > 0.5 {
                node.add_action(Action::ScrollUp);
                node.add_action(Action::ScrollDown);
            }
            if self.source.focused == Some(key) {
                self.focus = Some(id);
            }
        }
        if !atomic(role) {
            let children = self.children(l, id, disabled);
            node.set_children(children);
        }
        self.nodes.push((id, node));
        out.push(id);
    }
}

/// Text on its own, or a `label` element: what a field after it is called.
fn note_label(l: &Laid, label: &mut Option<String>) {
    let is_label = match &l.kind {
        Kind::Para(_) => true,
        Kind::Box(b) => b.tag == "label" && b.key.is_none() && attr(b, "role").is_none() && choice(l).is_none(),
        _ => false,
    };
    if is_label {
        *label = Some(text(l));
    }
}

fn heading(l: &Laid) -> Option<&Laid> {
    if boxed(l).is_some_and(|b| matches!(b.tag.as_str(), "h1" | "h2" | "h3")) {
        return Some(l);
    }
    l.children.iter().find_map(heading)
}
