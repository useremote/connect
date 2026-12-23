//! The renderer-agnostic element tree every Kumo component builds.
//!
//! Components keep Kumo's original Tailwind class strings, so the same tree
//! renders to HTML (styled by Kumo's own CSS) or to self-contained SVG (laid
//! out and painted by this crate).

use std::fmt;

/// Interaction and data states that drive Tailwind variants such as
/// `hover:`, `disabled:`, `data-[checked]:` and `data-[state=open]:`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct States(u32);

impl States {
    pub const NONE: States = States(0);
    pub const HOVER: States = States(1 << 0);
    pub const FOCUS: States = States(1 << 1);
    pub const FOCUS_VISIBLE: States = States(1 << 2);
    pub const ACTIVE: States = States(1 << 3);
    pub const DISABLED: States = States(1 << 4);
    pub const CHECKED: States = States(1 << 5);
    pub const INDETERMINATE: States = States(1 << 6);
    pub const OPEN: States = States(1 << 7);
    pub const SELECTED: States = States(1 << 8);
    pub const INVALID: States = States(1 << 9);
    pub const HIGHLIGHTED: States = States(1 << 10);
    pub const PRESSED: States = States(1 << 11);
    pub const CURRENT: States = States(1 << 12);
    pub const ACTIVE_ITEM: States = States(1 << 13);
    pub const PLACEHOLDER: States = States(1 << 14);

    pub const fn contains(self, o: States) -> bool {
        self.0 & o.0 == o.0
    }
    pub const fn union(self, o: States) -> States {
        States(self.0 | o.0)
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
    /// The state name used by HTML data attributes and docs.
    pub fn names(self) -> Vec<&'static str> {
        const N: [&str; 15] = [
            "hover", "focus", "focus-visible", "active", "disabled", "checked", "indeterminate", "open",
            "selected", "invalid", "highlighted", "pressed", "current", "active-item", "placeholder",
        ];
        (0..15).filter(|i| self.0 & (1 << i) != 0).map(|i| N[i]).collect()
    }
}

impl std::ops::BitOr for States {
    type Output = States;
    fn bitor(self, o: States) -> States {
        self.union(o)
    }
}
impl std::ops::BitOrAssign for States {
    fn bitor_assign(&mut self, o: States) {
        self.0 |= o.0
    }
}
impl fmt::Debug for States {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "States({:?})", self.names())
    }
}

/// A node in the tree.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    El(El),
    Text(String),
    /// A Phosphor icon. Size and color come from the parent's classes or `class`.
    Icon(Icon),
    /// Raw vector content with a fixed box, drawn into a `viewBox`.
    Vector(Vector),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub name: String,
    pub weight: IconWeight,
    pub class: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum IconWeight {
    #[default]
    Regular,
    Fill,
    Bold,
}

/// Inline SVG content. `body` uses `currentColor` for the inherited text color.
#[derive(Clone, Debug, PartialEq)]
pub struct Vector {
    pub width: f32,
    pub height: f32,
    pub view_box: (f32, f32, f32, f32),
    pub body: String,
    pub class: String,
}

/// An element: tag, Kumo classes, attributes, states and children.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct El {
    pub tag: String,
    pub class: String,
    pub attrs: Vec<(String, String)>,
    /// Inline custom properties (`--kumo-button-emphasis-bg` and the like).
    pub vars: Vec<(String, String)>,
    /// Inline style declarations that the layout engine also honors
    /// (`width`, `height`, `left`, `top`, `transform: rotate()` ...).
    pub style: Vec<(String, String)>,
    pub states: States,
    pub children: Vec<Node>,
}

impl El {
    pub fn new(tag: &str) -> Self {
        El { tag: tag.to_string(), ..Default::default() }
    }
    pub fn class(mut self, c: impl AsRef<str>) -> Self {
        let c = c.as_ref().trim();
        if !c.is_empty() {
            if !self.class.is_empty() {
                self.class.push(' ');
            }
            self.class.push_str(c);
        }
        self
    }
    pub fn class_if(self, cond: bool, c: impl AsRef<str>) -> Self {
        if cond { self.class(c) } else { self }
    }
    pub fn attr(mut self, k: &str, v: impl Into<String>) -> Self {
        self.attrs.push((k.to_string(), v.into()));
        self
    }
    pub fn attr_if(self, cond: bool, k: &str, v: impl Into<String>) -> Self {
        if cond { self.attr(k, v) } else { self }
    }
    pub fn var(mut self, k: &str, v: impl Into<String>) -> Self {
        self.vars.push((k.trim_start_matches("--").to_string(), v.into()));
        self
    }
    pub fn style(mut self, k: &str, v: impl Into<String>) -> Self {
        self.style.push((k.to_string(), v.into()));
        self
    }
    pub fn state(mut self, s: States) -> Self {
        self.states |= s;
        self
    }
    pub fn state_if(self, cond: bool, s: States) -> Self {
        if cond { self.state(s) } else { self }
    }
    pub fn child(mut self, n: impl Into<Node>) -> Self {
        self.children.push(n.into());
        self
    }
    pub fn child_opt(mut self, n: Option<impl Into<Node>>) -> Self {
        if let Some(n) = n {
            self.children.push(n.into());
        }
        self
    }
    pub fn children<I: IntoIterator<Item = N>, N: Into<Node>>(mut self, it: I) -> Self {
        self.children.extend(it.into_iter().map(Into::into));
        self
    }
    pub fn text(self, t: impl Into<String>) -> Self {
        self.child(Node::Text(t.into()))
    }
    pub fn get_attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    pub fn get_style(&self, k: &str) -> Option<&str> {
        self.style.iter().rev().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
}

impl From<El> for Node {
    fn from(e: El) -> Node {
        Node::El(e)
    }
}
impl From<&str> for Node {
    fn from(s: &str) -> Node {
        Node::Text(s.to_string())
    }
}
impl From<String> for Node {
    fn from(s: String) -> Node {
        Node::Text(s)
    }
}
impl From<Icon> for Node {
    fn from(i: Icon) -> Node {
        Node::Icon(i)
    }
}
impl From<Vector> for Node {
    fn from(v: Vector) -> Node {
        Node::Vector(v)
    }
}

/// Shorthand constructors.
pub fn el(tag: &str) -> El {
    El::new(tag)
}
pub fn div() -> El {
    El::new("div")
}
pub fn span() -> El {
    El::new("span")
}
pub fn icon(name: &str) -> Icon {
    Icon { name: name.to_string(), weight: IconWeight::Regular, class: String::new() }
}

impl Icon {
    pub fn class(mut self, c: &str) -> Self {
        if !self.class.is_empty() {
            self.class.push(' ');
        }
        self.class.push_str(c);
        self
    }
    pub fn fill(mut self) -> Self {
        self.weight = IconWeight::Fill;
        self
    }
    pub fn bold(mut self) -> Self {
        self.weight = IconWeight::Bold;
        self
    }
}

/// Anything that can become a [`Node`]: implemented by every component builder.
pub trait Component {
    fn render(&self) -> Node;
}

impl<T: Component> From<&T> for Node {
    fn from(c: &T) -> Node {
        c.render()
    }
}
