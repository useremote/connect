//! The interactive part: an [`App`] draws its window as a Kumo tree and names the elements people can use with a
//! `data-key`. [`Ui`] keeps hover, press and focus, edits text fields, scrolls, shows tooltips and turns input
//! into the app's messages. It knows nothing about windows: [`crate::window`] feeds it input and shows its frames,
//! and tests drive it directly.

use crate::a11y;
use crate::paint::{self, Cache, Painter};
use kumo::color::Color;
use kumo::layout::{Kind, Laid, Rect};
use kumo::node::{El, Node, States};
use kumo::text::{self, TextStyle};
use kumo::{Mode, Opts};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tiny_skia::{Pixmap, Transform};

/// A window's contents and behavior.
pub trait App: 'static {
    type Msg: Clone + 'static;
    /// The whole window for the current state. Register what each keyed element does on `cx`.
    fn view(&self, cx: &mut Cx<Self::Msg>) -> Node;
    /// Apply a message. Ask for window changes, focus, timers or the clipboard on `ctl`.
    fn update(&mut self, msg: Self::Msg, ctl: &mut Ctl<Self::Msg>);
    /// The close button or Alt+F4. Return true to let the window close.
    fn close_requested(&mut self, _ctl: &mut Ctl<Self::Msg>) -> bool {
        true
    }
    /// The window was activated or deactivated.
    fn focus_changed(&mut self, _focused: bool, _ctl: &mut Ctl<Self::Msg>) {}
}

/// A key press, with the modifiers held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Tab,
    Enter,
    Escape,
    Space,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// A printable key, lowercase for letters (shortcuts); typed text arrives as [`Input::Text`].
    Char(String),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// Input in layout pixels.
#[derive(Clone, Debug)]
pub enum Input {
    Move(f32, f32),
    Leave,
    Down(Button, f32, f32),
    Up(Button, f32, f32),
    /// Wheel movement in pixels, positive down and right.
    Wheel(f32, f32),
    Key(KeyPress),
    Text(String),
    /// Text an input method is still composing, with its cursor as byte offsets. Empty when it ends.
    Preedit(String, Option<(usize, usize)>),
    Focus(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Default,
    Pointer,
    Text,
    NotAllowed,
    Resize(ResizeEdge),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

/// What the window should do, collected from the app and the runtime.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    DragWindow,
    Resize(ResizeEdge),
    Minimize,
    ToggleMaximize,
    /// Ask to close: runs [`App::close_requested`] first.
    Close,
    Hide,
    /// Show, restore and bring to the front.
    Show,
    Exit,
    /// Flash the taskbar button; `true` keeps flashing until the window is used.
    Attention(bool),
    Title(String),
    Copy(String),
    /// Draw in this appearance from now on.
    Appearance(kumo::Appearance),
}

/// What an app may ask for while handling a message.
pub struct Ctl<M> {
    pub(crate) effects: Vec<Effect>,
    pub(crate) timers: Vec<(Duration, M)>,
    pub(crate) focus: Option<Option<String>>,
    pub(crate) maximized: bool,
    pub(crate) visible: bool,
}

impl<M> Ctl<M> {
    fn new(maximized: bool, visible: bool) -> Self {
        Ctl { effects: vec![], timers: vec![], focus: None, maximized, visible }
    }
    pub fn effect(&mut self, e: Effect) {
        self.effects.push(e);
    }
    /// Send `msg` after `delay`.
    pub fn after(&mut self, delay: Duration, msg: M) {
        self.timers.push((delay, msg));
    }
    /// Move keyboard focus to a keyed element (shown with a focus ring), or clear it.
    pub fn focus(&mut self, key: Option<&str>) {
        self.focus = Some(key.map(String::from));
    }
    pub fn copy(&mut self, text: impl Into<String>) {
        self.effects.push(Effect::Copy(text.into()));
    }
    pub fn is_maximized(&self) -> bool {
        self.maximized
    }
    pub fn is_visible(&self) -> bool {
        self.visible
    }
}

type KeyFn<M> = Rc<dyn Fn(&KeyPress) -> Option<M>>;
type InputFn<M> = Rc<dyn Fn(String) -> M>;

/// What one keyed element does.
pub struct Handlers<M> {
    click: Option<M>,
    double_click: Option<M>,
    input: Option<(String, InputFn<M>)>,
    submit: Option<M>,
    blur: Option<M>,
    key: Option<KeyFn<M>>,
    tooltip: Option<String>,
    drag: bool,
    scroll: bool,
    focusable: bool,
    skip_tab: bool,
    modal: Option<Option<M>>,
    selectable: bool,
}

impl<M> Default for Handlers<M> {
    fn default() -> Self {
        Handlers { click: None, double_click: None, input: None, submit: None, blur: None, key: None, tooltip: None, drag: false, scroll: false, focusable: false, skip_tab: false, modal: None, selectable: false }
    }
}

/// Collects handlers while an app builds its view, and answers what is hovered, pressed or focused.
pub struct Cx<M> {
    handlers: HashMap<String, Handlers<M>>,
    escape: Option<M>,
    hovered: Option<String>,
    pressed: Option<String>,
    focused: Option<String>,
    time: f32,
}

impl<M: Clone> Cx<M> {
    fn h(&mut self, key: &str) -> &mut Handlers<M> {
        self.handlers.entry(key.to_string()).or_default()
    }
    /// A click, or Enter and Space while focused.
    pub fn on_click(&mut self, key: &str, msg: M) {
        let h = self.h(key);
        h.click = Some(msg);
        h.focusable = true;
    }
    /// Only the selected option in a radio group is a Tab stop. Pointer clicks still focus any option.
    pub fn on_radio(&mut self, key: &str, selected: bool, msg: M) {
        self.on_click(key, msg);
        self.h(key).skip_tab = !selected;
    }
    /// A second click within the double-click time (title bars).
    pub fn on_double_click(&mut self, key: &str, msg: M) {
        self.h(key).double_click = Some(msg);
    }
    /// A text field (an `input` element with this key) showing `value`. Edits send `change(new value)`.
    pub fn on_input(&mut self, key: &str, value: &str, change: impl Fn(String) -> M + 'static) {
        let h = self.h(key);
        h.input = Some((value.to_string(), Rc::new(change)));
        h.focusable = true;
    }
    /// Enter in the text field `key`.
    pub fn on_submit(&mut self, key: &str, msg: M) {
        self.h(key).submit = Some(msg);
    }
    /// Focus leaves `key` (another element takes it, or none does).
    pub fn on_blur(&mut self, key: &str, msg: M) {
        self.h(key).blur = Some(msg);
    }
    /// Keys pressed while `key` or something inside it has focus. Return a message to take the key.
    pub fn on_key(&mut self, key: &str, f: impl Fn(&KeyPress) -> Option<M> + 'static) {
        self.h(key).key = Some(Rc::new(f));
    }
    /// Escape when nothing focused takes it, and no dialog is open.
    pub fn on_escape(&mut self, msg: M) {
        self.escape = Some(msg);
    }
    pub fn tooltip(&mut self, key: &str, text: impl Into<String>) {
        self.h(key).tooltip = Some(text.into());
    }
    /// Pressing here moves the window (a title bar).
    pub fn drag_region(&mut self, key: &str) {
        self.h(key).drag = true;
    }
    /// This element scrolls vertically when its content overflows.
    pub fn scroll(&mut self, key: &str) {
        self.h(key).scroll = true;
    }
    /// A modal dialog: focus stays inside it, and a press outside it or Escape sends `dismiss`.
    pub fn modal(&mut self, key: &str, dismiss: Option<M>) {
        self.h(key).modal = Some(dismiss);
    }
    /// Text inside this element can be selected and copied.
    pub fn selectable(&mut self, key: &str) {
        self.h(key).selectable = true;
    }
    /// Focusable without a click handler (radio groups that take arrow keys).
    pub fn focusable(&mut self, key: &str) {
        self.h(key).focusable = true;
    }
    pub fn is_hovered(&self, key: &str) -> bool {
        self.hovered.as_deref() == Some(key)
    }
    pub fn is_pressed(&self, key: &str) -> bool {
        self.pressed.as_deref() == Some(key)
    }
    pub fn is_focused(&self, key: &str) -> bool {
        self.focused.as_deref() == Some(key)
    }
    /// Seconds since the window opened.
    pub fn time(&self) -> f32 {
        self.time
    }
}

/// Put `key` on the root element of `node`, so handlers registered under that key apply to it.
pub fn keyed(key: &str, node: impl Into<Node>) -> Node {
    match node.into() {
        Node::El(e) => Node::El(e.attr("data-key", key)),
        other => Node::El(kumo::node::div().class("contents").attr("data-key", key).child(other)),
    }
}

/// What the runtime learned about a keyed element from the tree.
#[derive(Clone, Debug, Default)]
struct KeyInfo {
    disabled: bool,
    tag: String,
    /// Keys of keyed ancestors, nearest first.
    ancestors: Vec<String>,
}

struct Frame<M> {
    laid: Laid,
    handlers: HashMap<String, Handlers<M>>,
    infos: HashMap<String, KeyInfo>,
    /// Keyed elements in tree order.
    order: Vec<String>,
    escape: Option<M>,
    animating: bool,
    /// Everything this frame's picture depends on.
    stamp: Stamp,
    /// This frame was painted, so a caller that kept the pixmap has nothing to draw.
    painted: bool,
}

/// What a frame looks like: two equal stamps paint the same pixels.
#[derive(PartialEq)]
struct Stamp {
    node: Node,
    size: (f32, f32),
    scale: f32,
    mode: Mode,
    /// Counts [`Ui::invalidate`], for changes the tree cannot show (theme, system colors).
    generation: u64,
    scroll: HashMap<String, f32>,
    scrolling: Vec<String>,
    overflowing: HashSet<String>,
    lit_thumbs: Vec<String>,
    /// The focused field: key, value, caret, anchor, sideways scroll and whether the caret blinks on.
    edit: Option<(String, String, usize, usize, f32, bool)>,
    window_focused: bool,
    tooltip: Option<(String, String)>,
    /// Animation time, fixed with reduced motion.
    time: f32,
}

impl Stamp {
    /// Whether `next` differs only in what needs no new layout: scroll offsets, the thumbs and animation time.
    fn same_layout(&self, next: &Stamp) -> bool {
        self.size == next.size
            && self.scale == next.scale
            && self.mode == next.mode
            && self.generation == next.generation
            && self.scrolling == next.scrolling
            && self.overflowing == next.overflowing
            && self.edit == next.edit
            && self.window_focused == next.window_focused
            && self.tooltip == next.tooltip
            && self.node == next.node
    }
}

#[derive(Clone, Debug)]
struct Edit {
    key: String,
    caret: usize,
    anchor: usize,
    scroll: f32,
    /// When the caret last moved, for the blink.
    moved: Instant,
}

impl Edit {
    fn for_field<M>(key: &str, handlers: &HashMap<String, Handlers<M>>, select_all: bool) -> Option<Self> {
        let len = handlers.get(key)?.input.as_ref()?.0.chars().count();
        Some(Self { key: key.into(), caret: len, anchor: if select_all { 0 } else { len }, scroll: 0.0, moved: Instant::now() })
    }
}

#[derive(Clone, Debug)]
struct Smooth {
    from: f32,
    to: f32,
    start: Instant,
}

/// A text field's value as it shows: characters, not bytes.
struct Composed {
    text: String,
    caret: usize,
    anchor: usize,
    preedit: Option<(usize, usize)>,
}

/// What the runtime draws over the app's tree, in layout pixels.
#[derive(PartialEq)]
enum Overlay {
    /// A scrollbar thumb.
    Thumb(Rect, Color),
    /// The selection or caret of a text field, clipped to the field.
    Field { clip: Rect, rect: Rect, color: Color },
    /// The tooltip and its arrow.
    Popup(Box<Laid>, f32, f32),
}

impl Overlay {
    fn bounds(&self) -> Rect {
        match self {
            Overlay::Thumb(r, _) => *r,
            Overlay::Field { clip, .. } => *clip,
            Overlay::Popup(laid, x, y) => {
                let b = paint::bounds(laid);
                Rect { x: b.x + x, y: b.y + y, ..b }
            }
        }
    }
}

/// What the last painted pixmap holds.
struct Shown {
    pixels: (u32, u32),
    size: (f32, f32),
    scale: f32,
    mode: Mode,
    generation: u64,
    time: f32,
    laid: Laid,
    /// Which layout `laid` came from, and how far it is scrolled.
    layout: u64,
    scroll: HashMap<String, f32>,
    overlays: Vec<Overlay>,
}

/// Window chrome the runtime draws and handles itself.
#[derive(Clone, Copy, Debug)]
pub struct Chrome {
    /// Width of the resize band along the window edges, 0 for none.
    pub resize_border: f32,
}

impl Default for Chrome {
    fn default() -> Self {
        Chrome { resize_border: 6.0 }
    }
}

const SCROLLBAR: f32 = 10.0;
const SCROLL_TIME: f32 = 0.15;
const TOOLTIP_DELAY: Duration = Duration::from_millis(600);
/// Painted around a changed area and then thrown away: a curve cut by a pixmap's edge is drawn slightly
/// differently there, so that edge must not be copied back.
const REPAINT_MARGIN: f32 = 32.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
/// The loader's frame with reduced motion: a still arc.
const STILL: f32 = 0.75;

/// The runtime for one window.
pub struct Ui<A: App> {
    pub app: A,
    pub mode: Mode,
    pub chrome: Chrome,
    size: (f32, f32),
    scale: f32,
    maximized: bool,
    visible: bool,
    reduced_motion: bool,
    pointer: Option<(f32, f32)>,
    hovered: Option<String>,
    pressed: Option<String>,
    focused: Option<String>,
    focus_visible: bool,
    /// The keyboard was used last (or nothing yet): focus moved by the app shows its ring.
    keyboard_mode: bool,
    /// An app-requested focus change, resolved against the next view.
    pending_focus: Option<Option<String>>,
    /// Focus before the open dialog took it, to give back when it closes.
    focus_before_modal: Option<Option<String>>,
    edit: Option<Edit>,
    /// What an input method is composing in the focused field, and its cursor in characters.
    preedit: Option<(String, usize)>,
    selecting: bool,
    scroll: HashMap<String, f32>,
    smooth: HashMap<String, Smooth>,
    overflowing: HashSet<String>,
    thumb_drag: Option<(String, f32, f32)>,
    hover_since: Option<(String, Instant)>,
    tooltip_suppressed: Option<String>,
    /// The element keyboard focus last reached, and when: its tooltip shows after a moment.
    focus_since: Option<(String, Instant)>,
    tooltip_dismissed: bool,
    last_click: Option<(String, Instant)>,
    frame: Option<Frame<A::Msg>>,
    shown: Option<Shown>,
    timers: Vec<(Instant, A::Msg)>,
    queue: VecDeque<A::Msg>,
    effects: Vec<Effect>,
    cursor: Cursor,
    dirty: bool,
    /// Nothing can be shown (minimized, hidden or zero size): no animation frames.
    suspended: bool,
    generation: u64,
    start: Instant,
    cache: Cache,
    last_modal: Option<String>,
    window_focused: bool,
    /// Counts layouts. Scrolling keeps the last one.
    layout: u64,
    /// The time between animation frames, and when the last one was made.
    frame_time: Duration,
    frame_at: Instant,
    /// Counts frames built, so the accessibility tree is read again only after one changed.
    version: u64,
    /// The elements the last accessibility tree's nodes stand for.
    a11y_keys: HashMap<accesskit::NodeId, String>,
}

impl<A: App> Ui<A> {
    pub fn new(app: A, mode: Mode, size: (f32, f32), scale: f32) -> Self {
        Ui {
            app,
            mode,
            chrome: Chrome::default(),
            size,
            scale,
            maximized: false,
            visible: true,
            reduced_motion: false,
            pointer: None,
            hovered: None,
            pressed: None,
            focused: None,
            focus_visible: false,
            keyboard_mode: true,
            pending_focus: None,
            focus_before_modal: None,
            edit: None,
            preedit: None,
            selecting: false,
            scroll: HashMap::new(),
            smooth: HashMap::new(),
            overflowing: HashSet::new(),
            thumb_drag: None,
            hover_since: None,
            tooltip_suppressed: None,
            focus_since: None,
            tooltip_dismissed: false,
            last_click: None,
            frame: None,
            shown: None,
            timers: vec![],
            queue: VecDeque::new(),
            effects: vec![],
            cursor: Cursor::Default,
            dirty: true,
            suspended: false,
            generation: 0,
            start: Instant::now(),
            cache: Cache::default(),
            last_modal: None,
            window_focused: true,
            layout: 0,
            frame_time: Duration::from_millis(16),
            frame_at: Instant::now(),
            version: 0,
            a11y_keys: HashMap::new(),
        }
    }

    pub fn resize(&mut self, size: (f32, f32), scale: f32) {
        if size != self.size || scale != self.scale {
            self.size = size;
            self.scale = scale;
            self.dirty = true;
        }
    }
    /// How long the monitor shows one frame.
    pub fn set_frame_time(&mut self, t: Duration) {
        self.frame_time = t;
    }
    pub fn size(&self) -> (f32, f32) {
        self.size
    }
    pub fn scale(&self) -> f32 {
        self.scale
    }
    pub fn set_maximized(&mut self, m: bool) {
        if m != self.maximized {
            self.maximized = m;
            self.dirty = true;
        }
    }
    /// Draw in the light or the dark theme from the next frame on.
    pub fn set_mode(&mut self, mode: Mode) {
        if mode != self.mode {
            self.mode = mode;
            self.dirty = true;
        }
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn set_visible(&mut self, v: bool) {
        self.visible = v;
    }
    /// Skip smooth scrolling and other motion (Windows' "Animation effects" off).
    pub fn set_reduced_motion(&mut self, r: bool) {
        self.reduced_motion = r;
    }
    pub fn cursor(&self) -> Cursor {
        self.cursor
    }
    /// Window changes the app or runtime asked for since the last call.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }
    /// Queue a window change from outside the app (a tray menu, another thread).
    pub fn push_effect(&mut self, e: Effect) {
        self.effects.push(e);
    }
    /// Something may have changed since the last paint. [`Ui::prepare`] tells whether it did.
    pub fn needs_redraw(&self) -> bool {
        self.dirty || self.frame.as_ref().is_none_or(|f| !f.painted)
    }
    /// Paint again even if the view is unchanged.
    pub fn invalidate(&mut self) {
        self.dirty = true;
        self.generation += 1;
    }
    /// While nothing can be shown, animations, the caret and tooltips ask for no frames. Timers still run.
    pub fn set_suspended(&mut self, suspended: bool) {
        if self.suspended != suspended {
            self.suspended = suspended;
            self.dirty |= !suspended;
        }
    }

    /// As if the pointer (false) or the keyboard (true) was used last: tests that stand in for clicks.
    pub fn set_keyboard_mode(&mut self, keyboard: bool) {
        self.keyboard_mode = keyboard;
    }

    /// The last frame's layout, for tests and tools.
    pub fn laid(&mut self) -> Option<&Laid> {
        if self.frame.is_none() || self.dirty {
            self.build();
        }
        self.frame.as_ref().map(|f| &f.laid)
    }

    /// Scroll a keyed scroll container to `y` at once (clamped to its range at the next layout).
    pub fn scroll_to(&mut self, key: &str, y: f32) {
        self.smooth.remove(key);
        self.scroll.insert(key.to_string(), y.max(0.0));
        self.dirty = true;
    }

    /// Deliver a message from outside (a background task, a tray menu).
    pub fn send(&mut self, msg: A::Msg) {
        self.queue.push_back(msg);
        self.pump();
    }

    fn ctl(&self) -> Ctl<A::Msg> {
        Ctl::new(self.maximized, self.visible)
    }

    fn apply_ctl(&mut self, ctl: Ctl<A::Msg>) {
        let now = Instant::now();
        for (d, m) in ctl.timers {
            self.timers.push((now + d, m));
        }
        if let Some(f) = ctl.focus {
            self.pending_focus = Some(f);
        }
        for e in ctl.effects {
            if e == Effect::Close {
                let mut c = self.ctl();
                if self.app.close_requested(&mut c) {
                    self.effects.push(Effect::Exit);
                }
                for e in c.effects.drain(..) {
                    self.effects.push(e);
                }
                self.apply_timers(c.timers);
            } else {
                self.effects.push(e);
            }
        }
        self.dirty = true;
    }

    fn apply_timers(&mut self, timers: Vec<(Duration, A::Msg)>) {
        let now = Instant::now();
        for (d, m) in timers {
            self.timers.push((now + d, m));
        }
    }

    /// Run queued messages through the app.
    fn pump(&mut self) {
        while let Some(msg) = self.queue.pop_front() {
            let mut ctl = self.ctl();
            self.app.update(msg, &mut ctl);
            self.apply_ctl(ctl);
        }
    }

    /// The close button or Alt+F4 from the window.
    pub fn close_requested(&mut self) -> bool {
        let mut ctl = self.ctl();
        let close = self.app.close_requested(&mut ctl);
        // Its effects (hide, a notice) apply either way; an Exit from it is the same as closing.
        let exit = ctl.effects.iter().any(|e| *e == Effect::Exit);
        ctl.effects.retain(|e| *e != Effect::Exit);
        self.apply_ctl(ctl);
        close || exit
    }

    /// When the runtime next needs to run without input: a timer, the caret blink, an animation.
    pub fn next_wake(&self) -> Option<Instant> {
        let mut next = self.timers.iter().map(|t| t.0).min();
        if self.suspended {
            return next;
        }
        let mut at = |i: Instant| next = Some(next.map_or(i, |n| n.min(i)));
        let spinning = !self.reduced_motion && self.frame.as_ref().is_some_and(|f| f.animating);
        if spinning || !self.smooth.is_empty() {
            // From the last frame's start, so the time it took to draw doesn't slow the motion.
            at(self.frame_at + self.frame_time);
        }
        if let Some(e) = &self.edit {
            if self.window_focused {
                let ms = 530u128;
                let since = e.moved.elapsed().as_millis();
                at(Instant::now() + Duration::from_millis((ms - since % ms) as u64));
            }
        }
        for (k, since) in self.hover_since.iter().chain(&self.focus_since) {
            if self.tooltip_for(k).is_some() && since.elapsed() < TOOLTIP_DELAY {
                at(*since + TOOLTIP_DELAY);
            }
        }
        next
    }

    /// Fire due timers and advance animations. Call when [`Ui::next_wake`] passes.
    pub fn tick(&mut self) {
        let now = Instant::now();
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.timers).into_iter().partition(|t| t.0 <= now);
        self.timers = later;
        for (_, m) in due {
            self.queue.push_back(m);
        }
        self.pump();
        if self.frame.as_ref().is_some_and(|f| f.animating) || !self.smooth.is_empty() || self.edit.is_some() || self.hover_since.is_some() || self.focus_since.is_some() {
            self.dirty = true;
        }
    }

    fn tooltip_for(&self, key: &str) -> Option<&str> {
        self.frame.as_ref()?.handlers.get(key)?.tooltip.as_deref()
    }

    // ------------------------------------------------------------------ frame

    fn post_process(&self, node: &mut Node, infos: &mut HashMap<String, KeyInfo>, order: &mut Vec<String>, ancestors: &mut Vec<String>, disabled: bool) {
        let Node::El(e) = node else { return };
        let key = e.get_attr("data-key").map(String::from);
        let self_disabled = disabled || e.states.contains(States::DISABLED) || e.get_attr("disabled").is_some() || e.get_attr("aria-disabled") == Some("true");
        if let Some(k) = &key {
            infos.insert(k.clone(), KeyInfo { disabled: self_disabled, tag: e.tag.clone(), ancestors: ancestors.iter().rev().cloned().collect() });
            order.push(k.clone());
            let k = k.as_str();
            if !self_disabled {
                if self.hovered.as_deref() == Some(k) && self.thumb_drag.is_none() {
                    e.states |= States::HOVER;
                }
                if self.pressed.as_deref() == Some(k) && self.hovered.as_deref() == Some(k) {
                    e.states |= States::ACTIVE;
                }
            }
            if self.focused.as_deref() == Some(k) {
                e.states |= States::FOCUS;
                if self.focus_visible || e.tag == "input" || e.tag == "textarea" {
                    e.states |= States::FOCUS_VISIBLE;
                }
                if e.tag == "input" || e.tag == "textarea" {
                    set_attr(e, "data-kumo-editing", "");
                    if self.preedit.is_some() {
                        let shown = self.composed(e.get_attr("value").unwrap_or_default());
                        set_attr(e, "value", &shown.text);
                    }
                }
            }
            if self.overflowing.contains(k) && e.get_attr("data-kumo-scrollbar") != Some("stable-both") {
                let (l, r) = gutter(e);
                set_attr(e, "data-kumo-gutter", &format!("{l} {r}"));
            }
            ancestors.push(k.to_string());
        }
        let n = e.children.len();
        for i in 0..n {
            self.post_process(&mut e.children[i], infos, order, ancestors, self_disabled && e.tag == "fieldset" || disabled);
        }
        if key.is_some() {
            ancestors.pop();
        }
    }

    /// The app's view of the current state, with what it registered.
    fn describe(&self) -> (Node, HashMap<String, Handlers<A::Msg>>, Option<A::Msg>) {
        let mut cx = Cx { handlers: HashMap::new(), escape: None, hovered: self.hovered.clone(), pressed: self.pressed.clone(), focused: self.focused.clone(), time: self.start.elapsed().as_secs_f32() };
        let node = self.app.view(&mut cx);
        (node, cx.handlers, cx.escape)
    }

    /// Move smooth scrolls to where they are now.
    fn advance_scrolls(&mut self) {
        let now = Instant::now();
        let scroll = &mut self.scroll;
        self.smooth.retain(|k, s| {
            let t = ((now - s.start).as_secs_f32() / SCROLL_TIME).min(1.0);
            let e = 1.0 - (1.0 - t).powi(3);
            scroll.insert(k.clone(), s.from + (s.to - s.from) * e);
            t < 1.0
        });
    }

    fn lit_thumbs(&self, laid: &Laid) -> Vec<String> {
        let mut lit: Vec<String> = self.overflowing.iter().filter(|k| {
            let Some(thumb) = find_key(laid, k).and_then(|b| thumb_rect(b, *self.scroll.get(*k).unwrap_or(&0.0))) else { return false };
            self.thumb_drag.as_ref().is_some_and(|t| &t.0 == *k)
                || self.pointer.is_some_and(|(x, y)| x >= thumb.x - 3.0 && x <= thumb.x + thumb.w + 3.0 && y >= thumb.y && y <= thumb.y + thumb.h)
        }).cloned().collect();
        lit.sort();
        lit
    }

    /// The tooltip showing now: its element and text.
    fn shown_tooltip(&self, handlers: &HashMap<String, Handlers<A::Msg>>) -> Option<(String, String)> {
        if self.pressed.is_some() || self.tooltip_dismissed {
            return None;
        }
        let hover = self.hover_since.as_ref().filter(|(key, _)| self.tooltip_suppressed.as_ref() != Some(key));
        let focus = self.focus_since.as_ref().filter(|(key, _)| self.focus_visible && self.focused.as_ref() == Some(key));
        hover.into_iter().chain(focus).find_map(|(key, since)| {
            if since.elapsed() < TOOLTIP_DELAY {
                return None;
            }
            Some((key.clone(), handlers.get(key)?.tooltip.clone()?))
        })
    }

    fn stamp(&self, node: Node, handlers: &HashMap<String, Handlers<A::Msg>>, laid: &Laid, animating: bool) -> Stamp {
        let mut scrolling: Vec<String> = handlers.iter().filter(|(_, h)| h.scroll).map(|(k, _)| k.clone()).collect();
        scrolling.sort();
        let edit = self.edit.as_ref().map(|e| {
            let value = handlers.get(&e.key).and_then(|h| h.input.as_ref()).map(|i| i.0.clone()).unwrap_or_default();
            let blink = !self.window_focused || (e.moved.elapsed().as_millis() / 530) % 2 == 0;
            (e.key.clone(), value, e.caret, e.anchor, e.scroll, blink)
        });
        let time = match animating {
            true if !self.reduced_motion => self.start.elapsed().as_secs_f32(),
            true => STILL,
            false => 0.0,
        };
        Stamp {
            node,
            size: self.size,
            scale: self.scale,
            mode: self.mode,
            generation: self.generation,
            scroll: self.scroll.clone(),
            scrolling,
            overflowing: self.overflowing.clone(),
            lit_thumbs: self.lit_thumbs(laid),
            edit,
            window_focused: self.window_focused,
            tooltip: self.shown_tooltip(handlers),
            time,
        }
    }

    /// Bring the frame up to date without painting. True when the picture differs from the last painted one; a
    /// view that came out the same costs no layout and no paint.
    pub fn prepare(&mut self) -> bool {
        if !self.dirty {
            return self.frame.as_ref().is_none_or(|f| !f.painted);
        }
        if self.frame.is_some() && self.pending_focus.is_none() {
            let (mut node, handlers, escape) = self.describe();
            self.advance_scrolls();
            self.post_process(&mut node, &mut HashMap::new(), &mut Vec::new(), &mut vec![], false);
            let frame = self.frame.as_ref().expect("checked");
            let stamp = self.stamp(node, &handlers, &frame.laid, frame.animating);
            if frame.stamp.same_layout(&stamp) {
                let frame = self.frame.as_mut().expect("checked");
                frame.handlers = handlers;
                frame.escape = escape;
                self.dirty = false;
                self.frame_at = Instant::now();
                self.rescroll(stamp.time);
                return self.frame.as_ref().is_some_and(|f| !f.painted);
            }
        }
        self.frame_at = Instant::now();
        self.build();
        self.dirty = false;
        self.frame.as_ref().is_some_and(|f| !f.painted)
    }

    /// Move the last layout to the current scroll offsets, which needs no new one.
    fn rescroll(&mut self, time: f32) {
        let Some(mut frame) = self.frame.take() else { return };
        let mut moved = false;
        for (key, off) in &mut self.scroll {
            let was = frame.stamp.scroll.get(key).copied().unwrap_or(0.0);
            if *off == was {
                continue;
            }
            if let Some(l) = find_key_mut(&mut frame.laid, key) {
                *off = snap(*off, l.scroll.1, self.scale);
                if *off != was {
                    l.children.iter_mut().for_each(|c| shift(c, 0.0, was - *off));
                    moved = true;
                }
            }
        }
        let lit = self.lit_thumbs(&frame.laid);
        if moved || lit != frame.stamp.lit_thumbs || time != frame.stamp.time {
            frame.painted = false;
        }
        if moved {
            // Assistive technology reads where things are.
            self.version += 1;
        }
        frame.stamp.scroll = self.scroll.clone();
        frame.stamp.lit_thumbs = lit;
        frame.stamp.time = time;
        self.frame = Some(frame);
    }

    /// [`Ui::render`] into a pixmap that still holds the last frame painted into it: nothing to do, and false,
    /// when the picture is unchanged; otherwise only the part that changed is painted.
    pub fn render_if_changed(&mut self, pixmap: &mut Pixmap) -> bool {
        if !self.prepare() {
            return false;
        }
        self.paint(pixmap, true);
        true
    }

    /// Changes when the accessibility tree may have.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The window for assistive technology, from the current frame. `title` names the window.
    pub fn accessibility(&mut self, title: &str) -> accesskit::TreeUpdate {
        if self.frame.is_none() || self.dirty {
            self.prepare();
        }
        let Some(frame) = &self.frame else { unreachable!("prepare builds a frame") };
        let info = |key: &str| {
            let h = frame.handlers.get(key);
            a11y::Info {
                click: h.is_some_and(|h| h.click.is_some()),
                value: h.and_then(|h| h.input.as_ref()).map(|i| i.0.as_str()),
                focusable: h.is_some_and(|h| h.focusable),
                scroll: h.is_some_and(|h| h.scroll),
                modal: h.is_some_and(|h| h.modal.is_some()),
                disabled: frame.infos.get(key).is_some_and(|i| i.disabled),
                tooltip: h.and_then(|h| h.tooltip.as_deref()),
            }
        };
        let (update, keys) = a11y::build(&a11y::Source { laid: &frame.laid, title, scale: self.scale, focused: self.focused.as_deref(), info: &info });
        self.a11y_keys = keys;
        update
    }

    /// Do what assistive technology asked of a node in the last tree.
    pub fn accessibility_action(&mut self, request: &accesskit::ActionRequest) {
        use accesskit::{Action, ActionData};
        if self.frame.is_none() || self.dirty {
            self.prepare();
        }
        let Some(key) = self.a11y_keys.get(&request.target_node).cloned() else { return };
        match request.action {
            Action::ScrollIntoView => self.reveal(&key),
            Action::ScrollUp | Action::ScrollDown => {
                let Some(height) = self.frame.as_ref().and_then(|f| find_key(&f.laid, &key)).map(|l| l.rect.h) else { return };
                let page = height * 0.875;
                self.scroll_by(&key, if request.action == Action::ScrollUp { -page } else { page });
            }
            _ if !self.enabled(&key) => return,
            Action::Focus => {
                self.set_focus(Some(key.clone()), true);
                self.reveal(&key);
            }
            Action::Click => {
                // Not behind an open dialog.
                if self.modal().is_some_and(|m| !self.inside(&key, &m)) {
                    return;
                }
                match self.handlers(&key).and_then(|h| h.click.clone()) {
                    Some(msg) => self.emit(msg),
                    None => self.set_focus(Some(key), true),
                }
            }
            Action::SetValue => {
                let Some(ActionData::Value(value)) = &request.data else { return };
                if self.modal().is_some_and(|m| !self.inside(&key, &m)) {
                    return;
                }
                let value: String = value.chars().filter(|c| !c.is_control()).collect();
                if let Some((old, change)) = self.handlers(&key).and_then(|h| h.input.clone()) {
                    if old != value {
                        self.emit(change(value));
                    }
                }
            }
            _ => return,
        }
        self.dirty = true;
        self.pump();
    }

    /// Pixels painted since the last call, for tests of what a change costs.
    pub fn take_painted_pixels(&mut self) -> u64 {
        self.cache.take_pixels()
    }

    fn build(&mut self) {
        let (node, handlers, escape) = self.describe();
        // Lay out; when a scroll container starts or stops overflowing, its scrollbar takes or gives back room.
        let mut laid;
        let mut infos;
        let mut order;
        let mut processed;
        let mut pass = 0;
        loop {
            let mut n = node.clone();
            infos = HashMap::new();
            order = Vec::new();
            self.post_process(&mut n, &mut infos, &mut order, &mut vec![], false);
            let opts = Opts { mode: self.mode, width: Some(self.size.0), height: Some(self.size.1), viewport: self.size.0, viewport_h: self.size.1, ..Default::default() };
            laid = kumo::layout(&n, &opts);
            processed = n;
            let mut over = HashSet::new();
            find_overflow(&laid, &handlers, &mut over, &self.overflowing);
            pass += 1;
            if over == self.overflowing || pass > 2 {
                self.overflowing = over;
                break;
            }
            self.overflowing = over;
        }
        // Scroll offsets, clamped to what each container can scroll now.
        self.advance_scrolls();
        apply_scroll(&mut laid, &mut self.scroll, self.scale);
        let modal = topmost_modal(&order, &handlers);
        let modal_changed = modal != self.last_modal;
        let eligible = |key: &str| {
            handlers.get(key).is_some_and(|h| h.focusable)
                && infos.get(key).is_some_and(|i| !i.disabled && modal.as_ref().is_none_or(|m| i.ancestors.contains(m)))
        };
        let requested = self.pending_focus.take().filter(|f| f.as_deref().is_none_or(&eligible));
        let default = if modal_changed {
            if modal.is_some() {
                if self.last_modal.is_none() {
                    self.focus_before_modal = Some(self.focused.clone());
                }
                // A modal with only actions waits for a deliberate Tab or click.
                Some(order.iter().find(|k| eligible(k) && handlers.get(*k).is_some_and(|h| h.input.is_some())).cloned())
            } else {
                self.focus_before_modal.take().map(|f| f.filter(|k| eligible(k)))
            }
        } else {
            None
        };
        let show_focus = requested.is_some() && self.keyboard_mode;
        let select_all = modal_changed && modal.is_some();
        self.last_modal = modal;
        if let Some(next) = requested.or(default) {
            if self.move_focus(next, show_focus) || modal_changed {
                if select_all {
                    self.edit = self.focused.as_ref().and_then(|key| Edit::for_field(key, &handlers, true));
                }
                self.pump();
                // Rebuild interaction states and text with the input focused.
                self.build();
                return;
            }
        }
        // Resolve app-requested focus against the new handlers, with the caret at the end.
        if self.edit.is_none() {
            self.edit = self.focused.as_ref().and_then(|key| Edit::for_field(key, &handlers, false));
        }
        // The focused text field scrolls sideways to keep its caret in view.
        if let Some(value) = self.edit.as_ref().and_then(|e| handlers.get(&e.key)?.input.as_ref()).map(|i| i.0.clone()) {
            let shown = self.composed(&value);
            if let Some(edit) = &mut self.edit {
                let len = value.chars().count();
                edit.caret = edit.caret.min(len);
                edit.anchor = edit.anchor.min(len);
                if let Some(field) = find_key_mut(&mut laid, &edit.key) {
                    let mut at = Edit { caret: shown.caret, ..edit.clone() };
                    scroll_field(field, &shown.text, &mut at);
                    edit.scroll = at.scroll;
                }
            }
        }
        let animating = has_animation(&laid);
        // Focus on something that went away is dropped.
        if let Some(f) = &self.focused {
            if !infos.contains_key(f) {
                self.focused = None;
                self.edit = None;
            }
        }
        self.version += 1;
        self.layout += 1;
        let stamp = self.stamp(processed, &handlers, &laid, animating);
        let painted = self.frame.as_ref().is_some_and(|f| f.painted && f.stamp == stamp);
        self.frame = Some(Frame { laid, handlers, infos, order, escape, animating, stamp, painted });
    }

    /// Lay out and paint the current state into `pixmap` (window size times scale).
    pub fn render(&mut self, pixmap: &mut Pixmap) {
        self.build();
        self.dirty = false;
        self.paint(pixmap, false);
    }

    /// Paint the frame, or with `keep` only where it differs from what `pixmap` already shows.
    fn paint(&mut self, pixmap: &mut Pixmap, keep: bool) {
        let overlays = self.overlays();
        let Some(frame) = &mut self.frame else { return };
        frame.painted = true;
        let next = Shown {
            pixels: (pixmap.width(), pixmap.height()),
            size: self.size,
            scale: self.scale,
            mode: self.mode,
            generation: self.generation,
            time: frame.stamp.time,
            laid: frame.laid.clone(),
            layout: self.layout,
            scroll: frame.stamp.scroll.clone(),
            overlays,
        };
        if let Some(rest) = self.shown.as_ref().filter(|_| keep).and_then(|last| scrolled(last, &next, pixmap)) {
            for r in rest {
                self.repaint(pixmap, r, &next);
            }
            self.shown = Some(next);
            return;
        }
        let changed = self.shown.as_ref().filter(|_| keep).and_then(|last| damage(last, &next));
        match changed {
            Some(r) => self.repaint(pixmap, r, &next),
            None => {
                pixmap.fill(self.canvas());
                self.scene(pixmap, (0, 0), &next);
            }
        }
        self.shown = Some(next);
    }

    fn canvas(&self) -> tiny_skia::Color {
        paint::color(kumo::Theme::get(self.mode).utility_color("bg", "kumo-canvas").unwrap_or(Color::BLACK))
    }

    /// Paint the part `r` of the window anew.
    fn repaint(&mut self, pixmap: &mut Pixmap, r: Rect, shown: &Shown) {
        let ts = Transform::from_scale(self.scale, self.scale);
        let (pw, ph) = (pixmap.width(), pixmap.height());
        let around = Rect { x: r.x - REPAINT_MARGIN, y: r.y - REPAINT_MARGIN, w: r.w + 2.0 * REPAINT_MARGIN, h: r.h + 2.0 * REPAINT_MARGIN };
        let Some(((x, y, w, h), (ox, oy, ow, oh))) = paint::device_region(r, ts, pw, ph).zip(paint::device_region(around, ts, pw, ph)) else { return };
        // A change over most of the window costs less painted in place.
        if (ow as u64 * oh as u64) * 10 >= pw as u64 * ph as u64 * 7 {
            pixmap.fill(self.canvas());
            self.scene(pixmap, (0, 0), shown);
        } else if let Some(mut part) = Pixmap::new(ow, oh) {
            part.fill(self.canvas());
            self.scene(&mut part, (ox, oy), shown);
            paint::paste_part(pixmap, &part, (ox, oy), (x, y, w, h));
        }
    }

    /// Draw the tree and what lies over it into `pixmap`, whose top left is at device pixel `origin`.
    fn scene(&mut self, pixmap: &mut Pixmap, origin: (i32, i32), shown: &Shown) {
        self.cache.count(pixmap.width() as u64 * pixmap.height() as u64);
        let ts = Transform::from_scale(shown.scale, shown.scale).post_translate(-origin.0 as f32, -origin.1 as f32);
        let mut p = Painter { pixmap, scale: shown.scale, mode: shown.mode, cache: &mut self.cache, time: shown.time };
        p.paint_region(&shown.laid, origin, 0.0, 0.0);
        for overlay in &shown.overlays {
            match overlay {
                Overlay::Thumb(r, color) => {
                    if let Some(path) = paint::rrect(*r, [r.w / 2.0; 4]) {
                        p.pixmap.fill_path(&path, &paint::solid(*color), tiny_skia::FillRule::Winding, ts, None);
                    }
                }
                Overlay::Field { clip, rect, color } => {
                    if let Some(rect) = tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.w, rect.h) {
                        p.clipped(*clip, [0.0; 4], ts, None, |p, ts| p.pixmap.fill_rect(rect, &paint::solid(*color), ts, None));
                    }
                }
                Overlay::Popup(laid, x, y) => p.paint_region(laid, origin, *x, *y),
            }
        }
    }

    fn overlays(&self) -> Vec<Overlay> {
        let mut out = Vec::new();
        let Some(frame) = &self.frame else { return out };
        let theme = kumo::Theme::get(self.mode);
        self.scrollbars(frame, theme.utility_color("bg", "kumo-line").unwrap_or(Color::BLACK), &mut out);
        self.caret(frame, &mut out);
        self.tooltip(frame, &mut out);
        out
    }

    fn scrollbars(&self, frame: &Frame<A::Msg>, line: Color, out: &mut Vec<Overlay>) {
        let hot = match kumo::Theme::get(self.mode).var("color-white") {
            // High contrast: the grabbed thumb takes the highlight color.
            Some(_) => kumo::Theme::get(self.mode).utility_color("bg", "kumo-brand").unwrap_or(line),
            None => Color { r: 0x52 as f32 / 255.0, g: 0x52 as f32 / 255.0, b: 0x52 as f32 / 255.0, a: 1.0 },
        };
        let mut keys: Vec<&String> = self.overflowing.iter().collect();
        keys.sort();
        for k in keys {
            let Some(b) = find_key(&frame.laid, k) else { continue };
            let Some(thumb) = thumb_rect(b, *self.scroll.get(k).unwrap_or(&0.0)) else { continue };
            out.push(Overlay::Thumb(thumb, if frame.stamp.lit_thumbs.contains(k) { hot } else { line }));
        }
    }

    fn caret(&self, frame: &Frame<A::Msg>, out: &mut Vec<Overlay>) {
        let Some(edit) = &self.edit else { return };
        let Some(field) = find_key(&frame.laid, &edit.key) else { return };
        let Some((value, _)) = frame.handlers.get(&edit.key).and_then(|h| h.input.as_ref()) else { return };
        let shown = self.composed(value);
        let Some((ts, x0, top, h, color)) = field_text(field, &shown.text) else { return };
        let clip = content_rect(field);
        let x_at = |i: usize| x0 + text::measure(&shown.text.chars().take(i).collect::<String>(), &ts);
        if shown.anchor != shown.caret {
            let (a, b) = (shown.anchor.min(shown.caret), shown.anchor.max(shown.caret));
            let mut sel = kumo::Theme::get(self.mode).utility_color("bg", "kumo-brand").unwrap_or(Color::BLACK);
            sel.a = 0.4;
            out.push(Overlay::Field { clip, rect: Rect { x: x_at(a), y: top, w: x_at(b) - x_at(a), h }, color: sel });
        }
        // Text still being composed is underlined.
        if let Some((a, b)) = shown.preedit {
            out.push(Overlay::Field { clip, rect: Rect { x: x_at(a), y: top + h - 2.0, w: x_at(b) - x_at(a), h: 1.0 }, color });
        }
        if frame.stamp.edit.as_ref().is_some_and(|e| e.5) && self.window_focused {
            out.push(Overlay::Field { clip, rect: Rect { x: x_at(shown.caret).round(), y: top, w: 1.0, h }, color });
        }
    }

    fn tooltip(&self, frame: &Frame<A::Msg>, out: &mut Vec<Overlay>) {
        let Some((key, text)) = &frame.stamp.tooltip else { return };
        let Some(anchor) = find_key(&frame.laid, key).map(|l| l.rect) else { return };
        // Kumo's tooltip: Base UI's default side (top), 10px from the trigger, flipped below when there is no room,
        // kept 5px inside the window. The arrow overlaps the popup by 2px and points at the trigger's center.
        let opts = Opts { mode: self.mode, viewport: self.size.0, viewport_h: self.size.1, ..Default::default() };
        let popup = layout_tooltip(text, &opts);
        let (w, h) = (popup.rect.w, popup.rect.h);
        let above = anchor.y - 10.0 - h >= 5.0 || anchor.y + anchor.h + 10.0 + h > self.size.1 - 5.0;
        let y = if above { anchor.y - 10.0 - h } else { anchor.y + anchor.h + 10.0 };
        let x = (anchor.x + anchor.w / 2.0 - w / 2.0).clamp(5.0, (self.size.0 - w - 5.0).max(5.0));
        let arrow = kumo::layout(&tooltip_arrow(above), &opts);
        let ax = (anchor.x + anchor.w / 2.0 - 10.0).clamp(x + 4.0, x + w - 24.0);
        let ay = if above { y + h - 2.0 } else { y - 8.0 };
        out.push(Overlay::Popup(Box::new(popup), x, y));
        out.push(Overlay::Popup(Box::new(arrow), ax, ay));
    }

    // ------------------------------------------------------------------ input

    fn handlers(&self, key: &str) -> Option<&Handlers<A::Msg>> {
        self.frame.as_ref()?.handlers.get(key)
    }

    fn info(&self, key: &str) -> Option<&KeyInfo> {
        self.frame.as_ref()?.infos.get(key)
    }

    fn enabled(&self, key: &str) -> bool {
        self.info(key).is_some_and(|i| !i.disabled)
    }

    fn modal(&self) -> Option<String> {
        let f = self.frame.as_ref()?;
        topmost_modal(&f.order, &f.handlers)
    }

    fn inside(&self, key: &str, root: &str) -> bool {
        key == root || self.info(key).is_some_and(|i| i.ancestors.iter().any(|a| a == root))
    }

    /// Keyed elements under a point, topmost first, limited to the open dialog.
    fn hits(&self, x: f32, y: f32) -> Vec<String> {
        let Some(f) = &self.frame else { return vec![] };
        let mut out = Vec::new();
        hit(&f.laid, x, y, &mut out);
        out.reverse();
        if let Some(m) = self.modal() {
            out.retain(|k| self.inside(k, &m));
        }
        out
    }

    /// The element a pointer interacts with: the topmost one that does something.
    fn target(&self, hits: &[String]) -> Option<String> {
        hits.iter()
            .find(|k| {
                self.handlers(k).is_some_and(|h| h.click.is_some() || h.input.is_some() || h.drag || h.tooltip.is_some() || h.double_click.is_some() || h.selectable)
            })
            .cloned()
    }

    fn edge(&self, x: f32, y: f32) -> Option<ResizeEdge> {
        let b = self.chrome.resize_border;
        if b <= 0.0 || self.maximized {
            return None;
        }
        let (w, h) = self.size;
        let (l, r, t, bo) = (x < b, x > w - b, y < b, y > h - b);
        Some(match (l, r, t, bo) {
            (true, _, true, _) => ResizeEdge::NW,
            (_, true, true, _) => ResizeEdge::NE,
            (true, _, _, true) => ResizeEdge::SW,
            (_, true, _, true) => ResizeEdge::SE,
            (true, ..) => ResizeEdge::W,
            (_, true, ..) => ResizeEdge::E,
            (_, _, true, _) => ResizeEdge::N,
            (.., true) => ResizeEdge::S,
            _ => return None,
        })
    }

    fn move_focus(&mut self, key: Option<String>, visible: bool) -> bool {
        if key == self.focused {
            return false;
        }
        if let Some(msg) = self.focused.as_ref().and_then(|k| self.handlers(k)).and_then(|h| h.blur.clone()) {
            self.emit(msg);
        }
        self.focused = key;
        self.focus_visible = visible;
        self.focus_since = self.focused.clone().filter(|_| visible).map(|k| (k, Instant::now()));
        self.tooltip_dismissed = false;
        self.edit = None;
        self.preedit = None;
        self.dirty = true;
        true
    }

    fn set_focus(&mut self, key: Option<String>, visible: bool) {
        if !self.move_focus(key.clone(), visible) {
            return;
        }
        if let (Some(key), Some(frame)) = (&key, &self.frame) {
            self.edit = Edit::for_field(key, &frame.handlers, visible);
        }
    }

    fn emit(&mut self, msg: A::Msg) {
        self.queue.push_back(msg);
    }

    /// Handle one input event.
    pub fn input(&mut self, ev: Input) {
        if self.frame.is_none() || self.dirty {
            self.prepare();
        }
        match ev {
            Input::Move(x, y) => self.moved(x, y),
            Input::Leave => {
                self.pointer = None;
                if self.hovered.take().is_some() {
                    self.dirty = true;
                }
                self.hover_since = None;
                self.cursor = Cursor::Default;
            }
            Input::Down(Button::Left, x, y) => {
                self.keyboard_mode = false;
                self.down(x, y)
            }
            Input::Up(Button::Left, x, y) => self.up(x, y),
            Input::Down(..) | Input::Up(..) => {}
            Input::Wheel(_, dy) => self.wheel(dy),
            Input::Key(k) => {
                self.keyboard_mode = true;
                self.key(k)
            }
            Input::Text(t) => {
                self.preedit = None;
                self.dirty = true;
                self.text(&t)
            }
            Input::Preedit(text, cursor) => {
                if self.edit.is_some() {
                    let cursor = cursor.and_then(|(_, end)| text.get(..end)).map_or(text.chars().count(), |before| before.chars().count());
                    self.preedit = (!text.is_empty()).then_some((text, cursor));
                    if let Some(e) = &mut self.edit {
                        e.moved = Instant::now();
                    }
                    self.dirty = true;
                }
            }
            Input::Focus(f) => {
                self.window_focused = f;
                let mut ctl = self.ctl();
                self.app.focus_changed(f, &mut ctl);
                self.apply_ctl(ctl);
                if !f {
                    self.pressed = None;
                }
                self.dirty = true;
            }
        }
        self.pump();
    }

    fn moved(&mut self, x: f32, y: f32) {
        let before_pointer = self.pointer;
        self.pointer = Some((x, y));
        if let Some((k, grab, start)) = self.thumb_drag.clone() {
            if let Some(b) = self.frame.as_ref().and_then(|f| find_key(&f.laid, &k)).map(|l| (l.rect, l.scroll.1)) {
                let (r, range) = b;
                let track = r.h - thumb_len(r.h, range);
                if track > 0.0 {
                    let v = (start + (y - grab) / track * range).clamp(0.0, range);
                    self.scroll.insert(k, v);
                    self.smooth.clear();
                    self.dirty = true;
                }
            }
            return;
        }
        if self.selecting {
            if let Some(i) = self.caret_at(x) {
                if let Some(e) = &mut self.edit {
                    if e.caret != i {
                        e.caret = i;
                        e.moved = Instant::now();
                        self.dirty = true;
                    }
                }
            }
            return;
        }
        let hits = self.hits(x, y);
        let target = self.target(&hits);
        if target != self.hovered {
            self.hovered = target.clone();
            self.tooltip_dismissed = false;
            self.hover_since = target.clone().map(|k| (k, Instant::now()));
            if self.tooltip_suppressed != target {
                self.tooltip_suppressed = None;
            }
            self.dirty = true;
        }
        // Scrollbar thumbs light up under the pointer.
        if !self.overflowing.is_empty() && before_pointer != self.pointer {
            self.dirty = true;
        }
        self.cursor = match self.edge(x, y) {
            Some(e) => Cursor::Resize(e),
            None => match &target {
                Some(k) => {
                    let h = self.handlers(k);
                    let disabled = !self.enabled(k);
                    if h.is_some_and(|h| h.input.is_some()) {
                        if disabled { Cursor::NotAllowed } else { Cursor::Text }
                    } else if h.is_some_and(|h| h.click.is_some()) {
                        if disabled {
                            if self.info(k).is_some_and(|i| i.tag == "button") { Cursor::NotAllowed } else { Cursor::Default }
                        } else {
                            Cursor::Pointer
                        }
                    } else {
                        Cursor::Default
                    }
                }
                None => Cursor::Default,
            },
        };
    }

    fn caret_at(&self, x: f32) -> Option<usize> {
        let e = self.edit.as_ref()?;
        let f = self.frame.as_ref()?;
        let field = find_key(&f.laid, &e.key)?;
        let (value, _) = f.handlers.get(&e.key)?.input.as_ref()?;
        let (ts, x0, ..) = field_text(field, value)?;
        let mut best = (0usize, f32::MAX);
        let mut acc = String::new();
        for (i, c) in std::iter::once(None).chain(value.chars().map(Some)).enumerate() {
            if let Some(c) = c {
                acc.push(c);
            }
            let d = (x0 + text::measure(&acc, &ts) - x).abs();
            if d < best.1 {
                best = (i, d);
            }
        }
        Some(best.0)
    }

    fn down(&mut self, x: f32, y: f32) {
        if let Some(e) = self.edge(x, y) {
            self.effects.push(Effect::Resize(e));
            return;
        }
        // A scrollbar thumb.
        for k in self.overflowing.clone() {
            let Some(l) = self.frame.as_ref().and_then(|f| find_key(&f.laid, &k)) else { continue };
            let off = *self.scroll.get(&k).unwrap_or(&0.0);
            if let Some(t) = thumb_rect(l, off) {
                if x >= l.rect.x + l.rect.w - SCROLLBAR && x <= l.rect.x + l.rect.w && y >= l.rect.y && y <= l.rect.y + l.rect.h {
                    if y < t.y || y > t.y + t.h {
                        // Track press: jump a page toward the pointer.
                        let page = l.rect.h * 0.875 * if y < t.y { -1.0 } else { 1.0 };
                        self.scroll_by(&k, page);
                        return;
                    }
                    self.thumb_drag = Some((k, y, off));
                    self.dirty = true;
                    return;
                }
            }
        }
        let hits = self.hits(x, y);
        let modal = self.modal();
        if let Some(m) = modal.as_ref().filter(|m| hits.iter().all(|k| k == *m)) {
            // Pressed outside the dialog panel (on its backdrop).
            let outside = self.frame.as_ref().and_then(|f| find_key(&f.laid, m)).is_none_or(|l| !contains(l.rect, x, y));
            if outside {
                if let Some(Some(dismiss)) = self.handlers(m).and_then(|h| h.modal.clone()) {
                    self.emit(dismiss);
                }
                return;
            }
        }
        let target = self.target(&hits);
        self.tooltip_suppressed = target.clone();
        let Some(k) = target else {
            self.set_focus(None, false);
            return;
        };
        if !self.enabled(&k) {
            return;
        }
        let h = self.handlers(&k).unwrap();
        if h.drag {
            let dbl = self.last_click.as_ref().is_some_and(|(lk, t)| lk == &k && t.elapsed() < DOUBLE_CLICK);
            if dbl {
                if let Some(m) = h.double_click.clone() {
                    self.last_click = None;
                    self.emit(m);
                    return;
                }
            }
            self.last_click = Some((k.clone(), Instant::now()));
            self.effects.push(Effect::DragWindow);
            return;
        }
        let is_input = h.input.is_some();
        let focusable = h.focusable;
        self.pressed = Some(k.clone());
        if focusable {
            self.set_focus(Some(k.clone()), false);
        }
        if is_input {
            if let Some(i) = self.caret_at(x) {
                if let Some(e) = &mut self.edit {
                    e.caret = i;
                    e.anchor = i;
                    e.moved = Instant::now();
                }
            }
            self.selecting = true;
        }
        self.dirty = true;
    }

    fn up(&mut self, x: f32, y: f32) {
        self.selecting = false;
        if self.thumb_drag.take().is_some() {
            self.dirty = true;
            return;
        }
        let Some(p) = self.pressed.take() else { return };
        self.dirty = true;
        let hits = self.hits(x, y);
        if self.target(&hits).as_deref() == Some(p.as_str()) && self.enabled(&p) {
            if let Some(m) = self.handlers(&p).and_then(|h| h.click.clone()) {
                self.emit(m);
            }
        }
    }

    fn wheel(&mut self, dy: f32) {
        let Some((x, y)) = self.pointer else { return };
        let hits = self.hits(x, y);
        let mut all = hits.clone();
        for k in &hits {
            if let Some(i) = self.info(k) {
                all.extend(i.ancestors.iter().cloned());
            }
        }
        if let Some(k) = all.into_iter().find(|k| self.overflowing.contains(k)) {
            self.scroll_by(&k, dy);
        }
    }

    fn scroll_by(&mut self, key: &str, d: f32) {
        let Some(range) = self.frame.as_ref().and_then(|f| find_key(&f.laid, key)).map(|l| l.scroll.1) else { return };
        let target = self.smooth.get(key).map(|s| s.to).unwrap_or(*self.scroll.get(key).unwrap_or(&0.0));
        let to = (target + d).clamp(0.0, range);
        let from = *self.scroll.get(key).unwrap_or(&0.0);
        if self.reduced_motion {
            self.scroll.insert(key.to_string(), to);
        } else {
            self.smooth.insert(key.to_string(), Smooth { from, to, start: Instant::now() });
        }
        self.dirty = true;
    }

    /// Bring the focused element into view in its scroll container.
    fn reveal(&mut self, key: &str) {
        let Some(f) = &self.frame else { return };
        let Some(info) = f.infos.get(key) else { return };
        let Some(container) = info.ancestors.iter().find(|a| self.overflowing.contains(*a)).cloned() else { return };
        let (Some(c), Some(e)) = (find_key(&f.laid, &container), find_key(&f.laid, key)) else { return };
        let (cr, er) = (c.rect, e.rect);
        let d = if er.y < cr.y { er.y - cr.y - 8.0 } else if er.y + er.h > cr.y + cr.h { er.y + er.h - (cr.y + cr.h) + 8.0 } else { 0.0 };
        if d != 0.0 {
            self.scroll_by(&container, d);
        }
    }

    fn focus_order(&self) -> Vec<String> {
        let Some(f) = &self.frame else { return vec![] };
        let modal = self.modal();
        f.order
            .iter()
            .filter(|k| f.handlers.get(*k).is_some_and(|h| h.focusable && !h.skip_tab) && !f.infos.get(*k).is_some_and(|i| i.disabled))
            .filter(|k| modal.as_ref().is_none_or(|m| self.inside(k, m)))
            .cloned()
            .collect()
    }

    fn key(&mut self, k: KeyPress) {
        if self.preedit.is_some() {
            return;
        }
        // The focused text field takes editing keys first.
        if self.edit.is_some() && self.edit_key(&k) {
            return;
        }
        // Then keyed handlers from the focused element outward.
        if let Some(f) = self.focused.clone() {
            let mut chain = vec![f.clone()];
            if let Some(i) = self.info(&f) {
                chain.extend(i.ancestors.iter().cloned());
            }
            for c in chain {
                if let Some(m) = self.handlers(&c).and_then(|h| h.key.as_ref()).and_then(|f| f(&k)) {
                    self.emit(m);
                    return;
                }
            }
        }
        match k.key {
            Key::Tab => {
                let order = self.focus_order();
                if order.is_empty() {
                    return;
                }
                let at = self.focused.as_ref().and_then(|f| order.iter().position(|o| o == f));
                let next = match (at, k.shift) {
                    (None, false) => 0,
                    (None, true) => order.len() - 1,
                    (Some(i), false) => (i + 1) % order.len(),
                    (Some(i), true) => (i + order.len() - 1) % order.len(),
                };
                let key = order[next].clone();
                self.set_focus(Some(key.clone()), true);
                self.reveal(&key);
            }
            Key::Enter | Key::Space => {
                if let Some(f) = self.focused.clone() {
                    let is_input = self.handlers(&f).is_some_and(|h| h.input.is_some());
                    if is_input {
                        if k.key == Key::Enter {
                            if let Some(m) = self.handlers(&f).and_then(|h| h.submit.clone()) {
                                self.emit(m);
                            }
                        }
                        return;
                    }
                    if self.enabled(&f) {
                        self.tooltip_dismissed = true;
                        self.dirty = true;
                        if let Some(m) = self.handlers(&f).and_then(|h| h.click.clone()) {
                            self.focus_visible = true;
                            self.emit(m);
                        }
                    }
                }
            }
            Key::Escape => {
                // A tooltip goes first.
                if self.frame.as_ref().is_some_and(|f| f.stamp.tooltip.is_some()) {
                    self.tooltip_dismissed = true;
                    self.dirty = true;
                    return;
                }
                if let Some(m) = self.modal() {
                    if let Some(Some(d)) = self.handlers(&m).and_then(|h| h.modal.clone()) {
                        self.emit(d);
                    }
                    return;
                }
                if let Some(m) = self.frame.as_ref().and_then(|f| f.escape.clone()) {
                    self.emit(m);
                }
            }
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Home | Key::End if self.edit.is_none() && !k.ctrl && !k.alt => {
                let Some(container) = self.scroll_target() else { return };
                let Some(height) = self.frame.as_ref().and_then(|f| find_key(&f.laid, &container)).map(|l| l.rect.h) else { return };
                let by = match k.key {
                    Key::Up => -40.0,
                    Key::Down => 40.0,
                    Key::PageUp => -0.875 * height,
                    Key::PageDown => 0.875 * height,
                    Key::Home => -f32::MAX,
                    _ => f32::MAX,
                };
                self.scroll_by(&container, by);
            }
            _ => {}
        }
    }

    /// What the scrolling keys move: the scroll area around the focused element, else the one under the pointer,
    /// else the largest that overflows, so content nothing can focus is still within reach.
    fn scroll_target(&self) -> Option<String> {
        let frame = self.frame.as_ref()?;
        let modal = self.modal();
        let scrollable = |k: &String| self.overflowing.contains(k) && modal.as_ref().is_none_or(|m| self.inside(k, m));
        let around = |key: &String| {
            std::iter::once(key).chain(self.info(key).into_iter().flat_map(|i| &i.ancestors)).find(|k| scrollable(k)).cloned()
        };
        let size = |k: &String| find_key(&frame.laid, k).map_or(0.0, |l| l.rect.w * l.rect.h);
        self.focused
            .as_ref()
            .and_then(around)
            .or_else(|| self.pointer.and_then(|(x, y)| self.hits(x, y).iter().find_map(around)))
            .or_else(|| frame.order.iter().filter(|k| scrollable(k)).max_by(|a, b| size(a).total_cmp(&size(b))).cloned())
    }

    /// Whether an input method is composing: the keys it takes are not the app's.
    pub fn composing(&self) -> bool {
        self.preedit.is_some()
    }

    /// Where the caret of the focused text field is, in layout pixels: input belongs to an input method only
    /// while this is some, and its candidate window goes there.
    pub fn ime_area(&self) -> Option<(f32, f32, f32, f32)> {
        let edit = self.edit.as_ref()?;
        let frame = self.frame.as_ref()?;
        if !self.enabled(&edit.key) {
            return None;
        }
        let field = find_key(&frame.laid, &edit.key)?;
        let value = &frame.handlers.get(&edit.key)?.input.as_ref()?.0;
        let shown = self.composed(value);
        let (ts, x0, top, h, _) = field_text(field, &shown.text)?;
        let x = x0 + text::measure(&shown.text.chars().take(shown.caret).collect::<String>(), &ts);
        Some((x, top, 1.0, h))
    }

    /// The focused field's value as it shows, with what is being composed in place of the selection.
    fn composed(&self, value: &str) -> Composed {
        let (caret, anchor) = self.edit.as_ref().map_or((0, 0), |e| (e.caret, e.anchor));
        let len = value.chars().count();
        let (caret, anchor) = (caret.min(len), anchor.min(len));
        let Some((preedit, cursor)) = &self.preedit else {
            return Composed { text: value.to_string(), caret, anchor, preedit: None };
        };
        let (a, b) = (caret.min(anchor), caret.max(anchor));
        let text = value.chars().take(a).chain(preedit.chars()).chain(value.chars().skip(b)).collect();
        let caret = a + cursor;
        Composed { text, caret, anchor: caret, preedit: Some((a, a + preedit.chars().count())) }
    }

    /// Editing keys in the focused text field. Returns false for keys it leaves alone.
    fn edit_key(&mut self, k: &KeyPress) -> bool {
        let Some(e) = self.edit.clone() else { return false };
        let Some((value, change)) = self.handlers(&e.key).and_then(|h| h.input.clone()) else { return false };
        let chars: Vec<char> = value.chars().collect();
        let len = chars.len();
        let (a, b) = (e.anchor.min(e.caret), e.anchor.max(e.caret));
        let selected: String = chars[a..b].iter().collect();
        let word_left = |i: usize| {
            let mut j = i;
            while j > 0 && chars[j - 1] == ' ' {
                j -= 1;
            }
            while j > 0 && chars[j - 1] != ' ' {
                j -= 1;
            }
            j
        };
        let word_right = |i: usize| {
            let mut j = i;
            while j < len && chars[j] != ' ' {
                j += 1;
            }
            while j < len && chars[j] == ' ' {
                j += 1;
            }
            j
        };
        let mut caret = e.caret;
        let mut anchor = e.anchor;
        let mut new_value: Option<String> = None;
        let replace = |with: &str| -> (String, usize) {
            let mut s: String = chars[..a].iter().collect();
            s.push_str(with);
            let c = s.chars().count();
            s.extend(chars[b..].iter());
            (s, c)
        };
        match (&k.key, k.ctrl) {
            (Key::Left, ctrl) => {
                caret = if a != b && !k.shift { a } else if ctrl { word_left(caret) } else { caret.saturating_sub(1) };
                if !k.shift {
                    anchor = caret;
                }
            }
            (Key::Right, ctrl) => {
                caret = if a != b && !k.shift { b } else if ctrl { word_right(caret) } else { (caret + 1).min(len) };
                if !k.shift {
                    anchor = caret;
                }
            }
            (Key::Home, _) => {
                caret = 0;
                if !k.shift {
                    anchor = 0;
                }
            }
            (Key::End, _) => {
                caret = len;
                if !k.shift {
                    anchor = len;
                }
            }
            (Key::Backspace, ctrl) => {
                if a != b {
                    let (s, c) = replace("");
                    new_value = Some(s);
                    caret = c;
                } else if caret > 0 {
                    let from = if ctrl { word_left(caret) } else { caret - 1 };
                    let mut s: String = chars[..from].iter().collect();
                    s.extend(chars[caret..].iter());
                    new_value = Some(s);
                    caret = from;
                }
                anchor = caret;
            }
            (Key::Delete, ctrl) => {
                if a != b {
                    let (s, c) = replace("");
                    new_value = Some(s);
                    caret = c;
                } else if caret < len {
                    let to = if ctrl { word_right(caret) } else { caret + 1 };
                    let mut s: String = chars[..caret].iter().collect();
                    s.extend(chars[to..].iter());
                    new_value = Some(s);
                }
                anchor = caret;
            }
            (Key::Char(c), true) if c == "a" => {
                anchor = 0;
                caret = len;
            }
            (Key::Char(c), true) if c == "c" || c == "x" => {
                if a != b {
                    self.effects.push(Effect::Copy(selected));
                    if c == "x" {
                        let (s, cc) = replace("");
                        new_value = Some(s);
                        caret = cc;
                        anchor = cc;
                    }
                }
            }
            (Key::Char(c), true) if c == "v" => {
                if let Some(t) = clipboard_text() {
                    let t: String = t.chars().filter(|c| *c != '\r' && *c != '\n').collect();
                    let (s, cc) = replace(&t);
                    new_value = Some(s);
                    caret = cc;
                    anchor = cc;
                }
            }
            (Key::Char(c), true) if c == "z" => return true,
            _ => return false,
        }
        if let Some(v) = new_value {
            if v != value {
                self.emit(change(v));
            }
        }
        if let Some(ed) = &mut self.edit {
            ed.caret = caret;
            ed.anchor = anchor;
            ed.moved = Instant::now();
        }
        self.dirty = true;
        true
    }

    fn text(&mut self, t: &str) {
        let t: String = t.chars().filter(|c| !c.is_control()).collect();
        if t.is_empty() {
            return;
        }
        let Some(e) = self.edit.clone() else { return };
        if !self.enabled(&e.key) {
            return;
        }
        let Some((value, change)) = self.handlers(&e.key).and_then(|h| h.input.clone()) else { return };
        let chars: Vec<char> = value.chars().collect();
        let (a, b) = (e.anchor.min(e.caret).min(chars.len()), e.anchor.max(e.caret).min(chars.len()));
        let mut s: String = chars[..a].iter().collect();
        s.push_str(&t);
        let c = s.chars().count();
        s.extend(chars[b..].iter());
        self.emit(change(s));
        if let Some(ed) = &mut self.edit {
            ed.caret = c;
            ed.anchor = c;
            ed.moved = Instant::now();
        }
        self.dirty = true;
    }
}

fn set_attr(e: &mut El, k: &str, v: &str) {
    if let Some(a) = e.attrs.iter_mut().find(|a| a.0 == k) {
        a.1 = v.to_string();
    } else {
        e.attrs.push((k.to_string(), v.to_string()));
    }
}

/// Where a scroll container's scrollbar goes: `data-kumo-scrollbar="both"` reserves room on both sides.
fn gutter(e: &El) -> (f32, f32) {
    match e.get_attr("data-kumo-scrollbar") {
        Some("both" | "stable-both") => (SCROLLBAR, SCROLLBAR),
        Some("none") => (0.0, 0.0),
        _ => (0.0, SCROLLBAR),
    }
}

fn contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

fn key_of(l: &Laid) -> Option<&str> {
    match &l.kind {
        Kind::Box(b) => b.key.as_deref(),
        _ => None,
    }
}

pub(crate) fn find_key<'a>(l: &'a Laid, key: &str) -> Option<&'a Laid> {
    if key_of(l) == Some(key) {
        return Some(l);
    }
    l.children.iter().find_map(|c| find_key(c, key))
}

fn find_key_mut<'a>(l: &'a mut Laid, key: &str) -> Option<&'a mut Laid> {
    if key_of(l) == Some(key) {
        return Some(l);
    }
    l.children.iter_mut().find_map(|c| find_key_mut(c, key))
}

/// Keyed boxes under a point in paint order (later is on top), skipping what clipping hides.
fn hit(l: &Laid, x: f32, y: f32, out: &mut Vec<String>) {
    let inside = contains(l.rect, x, y);
    if let Kind::Box(b) = &l.kind {
        if b.clip && !inside {
            return;
        }
        if inside {
            if let Some(k) = &b.key {
                out.push(k.clone());
            }
        }
    }
    let mut order: Vec<&Laid> = l.children.iter().collect();
    order.sort_by_key(|c| match &c.kind {
        Kind::Box(cb) if cb.positioned => (1, cb.z),
        _ => (0, 0),
    });
    for c in order {
        hit(c, x, y, out);
    }
}

fn find_overflow<M>(l: &Laid, handlers: &HashMap<String, Handlers<M>>, out: &mut HashSet<String>, before: &HashSet<String>) {
    if let Some(k) = key_of(l) {
        if handlers.get(k).is_some_and(|h| h.scroll) {
            // With its scrollbar's room taken, content may just fit: keep the bar until it clearly does.
            let range = l.scroll.1;
            if range > 0.5 || (before.contains(k) && range > 0.0) {
                out.insert(k.to_string());
            }
        }
    }
    for c in &l.children {
        find_overflow(c, handlers, out, before);
    }
}

fn shift(l: &mut Laid, dx: f32, dy: f32) {
    l.rect.x += dx;
    l.rect.y += dy;
    if let Kind::Para(p) = &mut l.kind {
        for piece in &mut p.pieces {
            piece.x += dx;
            piece.baseline += dy;
        }
    }
    for c in &mut l.children {
        shift(c, dx, dy);
    }
}

/// A scroll offset within `range` that moves content by whole device pixels, so what was drawn can be moved too.
fn snap(off: f32, range: f32, scale: f32) -> f32 {
    ((off * scale).round().min((range * scale).floor()) / scale).max(0.0)
}

fn apply_scroll(l: &mut Laid, offsets: &mut HashMap<String, f32>, scale: f32) {
    if let Some(k) = key_of(l).map(String::from) {
        if let Some(off) = offsets.get_mut(&k) {
            *off = snap(*off, l.scroll.1, scale);
            let d = *off;
            if d != 0.0 {
                for c in &mut l.children {
                    shift(c, 0.0, -d);
                }
            }
        }
    }
    for c in &mut l.children {
        apply_scroll(c, offsets, scale);
    }
}

fn thumb_len(h: f32, range: f32) -> f32 {
    (h * h / (h + range)).max(18.0).min(h)
}

/// The scrollbar thumb: 10px track inside the right edge, 3px transparent border, fully rounded.
fn thumb_rect(l: &Laid, offset: f32) -> Option<Rect> {
    let (r, range) = (l.rect, l.scroll.1);
    if range <= 0.0 {
        return None;
    }
    let len = thumb_len(r.h, range);
    let y = r.y + (r.h - len) * (offset / range).clamp(0.0, 1.0);
    Some(Rect { x: r.x + r.w - SCROLLBAR + 3.0, y: y + 3.0, w: SCROLLBAR - 6.0, h: (len - 6.0).max(4.0) })
}

fn content_rect(field: &Laid) -> Rect {
    // The text sits in the field's padding box; Kumo inputs pad 12px or less, borders are rings.
    let first = first_para(field).map(|p| p.rect);
    match first {
        Some(t) => Rect { x: field.rect.x.max(t.x.min(field.rect.x + 12.0)), y: field.rect.y, w: field.rect.w - 2.0 * (t.x - field.rect.x).clamp(0.0, 12.0), h: field.rect.h },
        None => field.rect,
    }
}

fn first_para(l: &Laid) -> Option<&Laid> {
    if matches!(l.kind, Kind::Para(_)) {
        return Some(l);
    }
    l.children.iter().find_map(first_para)
}

fn first_para_mut(l: &mut Laid) -> Option<&mut Laid> {
    if matches!(l.kind, Kind::Para(_)) {
        return Some(l);
    }
    l.children.iter_mut().find_map(first_para_mut)
}

/// The text style, start x, line top, line height and color of a text field's value.
fn field_text(field: &Laid, value: &str) -> Option<(TextStyle, f32, f32, f32, Color)> {
    let para = first_para(field)?;
    let Kind::Para(p) = &para.kind else { return None };
    let run = p.runs.first()?;
    let mut ts = run.ts;
    ts.line_height = p.line_height;
    let x0 = p.pieces.first().map(|pc| pc.x).unwrap_or(para.rect.x);
    let top = para.rect.y + (para.rect.h - p.line_height).max(0.0) / 2.0;
    let theme_text = run.color;
    // Placeholder text shows in the placeholder color: the caret uses the field's own text color.
    let color = if value.is_empty() { Color { a: 1.0, ..theme_text } } else { theme_text };
    Some((ts, x0, top, p.line_height, color))
}

/// Shift a focused field's text so the caret stays inside it.
fn scroll_field(field: &mut Laid, value: &str, edit: &mut Edit) {
    let inner = content_rect(field);
    let Some(para) = first_para_mut(field) else { return };
    let Kind::Para(p) = &para.kind else { return };
    let Some(run) = p.runs.first() else { return };
    let mut ts = run.ts;
    ts.line_height = p.line_height;
    let x0 = p.pieces.first().map(|pc| pc.x).unwrap_or(para.rect.x);
    let caret_x = text::measure(&value.chars().take(edit.caret).collect::<String>(), &ts);
    let full = text::measure(value, &ts);
    let room = (inner.x + inner.w - x0 - 1.0).max(1.0);
    if caret_x - edit.scroll > room {
        edit.scroll = caret_x - room;
    }
    if caret_x < edit.scroll {
        edit.scroll = caret_x;
    }
    edit.scroll = edit.scroll.clamp(0.0, (full - room).max(0.0));
    if edit.scroll > 0.0 {
        shift(para, -edit.scroll, 0.0);
    }
}

fn has_animation(l: &Laid) -> bool {
    if let Kind::Vector { body, .. } = &l.kind {
        if body.contains("animateTransform") {
            return true;
        }
    }
    l.children.iter().any(has_animation)
}

fn topmost_modal<M>(order: &[String], handlers: &HashMap<String, Handlers<M>>) -> Option<String> {
    order.iter().rev().find(|k| handlers.get(*k).is_some_and(|h| h.modal.is_some())).cloned()
}

/// The part of the window that differs between two painted frames, in layout pixels. None when everything has to
/// be painted again; an empty rectangle when nothing changed.
/// When all that changed is one scroll offset: moves the pixels already drawn and returns what is left to paint.
/// None when they can't simply be moved, because something else lies over or under them.
fn scrolled(last: &Shown, next: &Shown, pixmap: &mut Pixmap) -> Option<Vec<Rect>> {
    if last.layout != next.layout || last.time != next.time || (last.pixels, last.scale, last.generation) != (next.pixels, next.scale, next.generation) {
        return None;
    }
    let thumbs = |s: &Shown| s.overlays.iter().all(|o| matches!(o, Overlay::Thumb(..)));
    if !thumbs(last) || !thumbs(next) {
        return None;
    }
    let mut moved = next.scroll.iter().filter(|(k, v)| last.scroll.get(*k).copied().unwrap_or(0.0) != **v);
    let ((key, to), None) = (moved.next()?, moved.next()) else { return None };
    let area = plain_viewport(&next.laid, key)?;
    let scale = next.scale;
    let by = (to - last.scroll.get(key).copied().unwrap_or(0.0)) * scale;
    let down = by.round() as i32;
    if (by - down as f32).abs() > 0.02 {
        return None;
    }
    let (x, y, w, h) = paint::device_region(area, Transform::from_scale(scale, scale), next.pixels.0, next.pixels.1)?;
    // More than half is new: painting it once costs less.
    if down.unsigned_abs() * 2 > h {
        return None;
    }
    let (stride, from, row) = (next.pixels.0 as usize * 4, x as usize * 4, w as usize * 4);
    let mut copy = |to: i32| {
        let (src, dst) = ((to + down) as usize * stride + from, to as usize * stride + from);
        pixmap.data_mut().copy_within(src..src + row, dst);
    };
    let n = down.abs();
    if down > 0 {
        (y..y + h as i32 - n).for_each(&mut copy);
    } else {
        (y + n..y + h as i32).rev().for_each(&mut copy);
    }
    // The new strip, the edges where content was cut before, and the scrollbar. A cut corner is drawn slightly
    // differently over its whole height, a card's 8px.
    let edge = 8.0;
    let strip = n as f32 / scale + edge;
    let (top, bottom) = if down > 0 { (edge, strip) } else { (strip, edge) };
    Some(vec![
        Rect { h: top, ..area },
        Rect { y: area.y + area.h - bottom, h: bottom, ..area },
        Rect { x: area.x + area.w - SCROLLBAR - 1.0, w: SCROLLBAR + 1.0, ..area },
    ])
}

/// The box of the scroll container `key`, when nothing but plain color shows around its content and nothing lies over it.
fn plain_viewport(l: &Laid, key: &str) -> Option<Rect> {
    let Kind::Box(b) = &l.kind else { return None };
    if b.opacity < 0.999 || b.backdrop_blur > 0.0 || b.gradient.is_some() || paint::box_transform(l.rect, b, Transform::identity()) != Transform::identity() {
        return None;
    }
    if b.key.as_deref() == Some(key) {
        let bare = b.radius == [0.0; 4] && b.border == [0.0; 4] && b.ring == 0.0 && b.shadows.is_empty();
        return bare.then_some(l.rect);
    }
    let (at, area) = l.children.iter().enumerate().find_map(|(i, c)| find_key(c, key).map(|_| (i, plain_viewport(c, key))))?;
    let area = area?;
    let clear = l.children.iter().enumerate().all(|(i, c)| {
        let over = intersect(paint::bounds(c), area);
        i == at || over.w <= 0.0 || over.h <= 0.0
    });
    clear.then_some(area)
}

fn damage(last: &Shown, next: &Shown) -> Option<Rect> {
    if (last.pixels, last.size, last.generation) != (next.pixels, next.size, next.generation) || last.scale != next.scale || last.mode != next.mode {
        return None;
    }
    // A backdrop blur reads the pixels around it, which a part of the window does not have.
    if has_backdrop(&last.laid) || has_backdrop(&next.laid) {
        return None;
    }
    let everywhere = Rect { x: 0.0, y: 0.0, w: next.size.0, h: next.size.1 };
    let mut all = Rect::default();
    changed(&last.laid, &next.laid, Transform::identity(), everywhere, last.time != next.time, &mut all);
    for o in last.overlays.iter().filter(|o| !next.overlays.contains(o)).chain(next.overlays.iter().filter(|o| !last.overlays.contains(o))) {
        all = paint::union(all, o.bounds());
    }
    if all.w > 0.0 && all.h > 0.0 {
        // Antialiasing reaches into the next pixel.
        all = Rect { x: all.x - 2.0, y: all.y - 2.0, w: all.w + 4.0, h: all.h + 4.0 };
    }
    Some(all)
}

/// Add to `all` where two trees painted under the same transform differ.
fn changed(a: &Laid, b: &Laid, ts: Transform, clip: Rect, ticked: bool, all: &mut Rect) {
    if a.rect == b.rect && a.kind == b.kind && a.children.len() == b.children.len() {
        let (mut ts, mut clip) = (ts, clip);
        match &b.kind {
            Kind::Box(bx) => {
                ts = paint::box_transform(b.rect, bx, ts);
                if bx.clip {
                    clip = intersect(clip, paint::transformed(b.rect, ts));
                }
            }
            Kind::Vector { body, .. } if ticked && body.contains("animateTransform") => {
                *all = paint::union(*all, intersect(paint::transformed(paint::bounds(b), ts), clip));
            }
            _ => {}
        }
        for (a, b) in a.children.iter().zip(&b.children) {
            changed(a, b, ts, clip, ticked, all);
        }
    } else {
        for n in [a, b] {
            *all = paint::union(*all, intersect(paint::transformed(paint::bounds(n), ts), clip));
        }
    }
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect { x, y, w: ((a.x + a.w).min(b.x + b.w) - x).max(0.0), h: ((a.y + a.h).min(b.y + b.h) - y).max(0.0) }
}

fn has_backdrop(l: &Laid) -> bool {
    matches!(&l.kind, Kind::Box(b) if b.backdrop_blur > 0.0) || l.children.iter().any(has_backdrop)
}

/// Layout normally wraps at spaces. Split oversized tokens too, such as a Windows path
/// or a log entry containing a long address, without losing any of their characters.
fn layout_tooltip(value: &str, opts: &Opts) -> Laid {
    let popup = kumo::layout(&tooltip_popup(value), opts);
    let width = content_rect(&popup).w;
    let Some(Laid { kind: Kind::Para(para), .. }) = first_para(&popup) else { return popup };
    if para.pieces.iter().all(|p| p.width <= width + 1.0) {
        return popup;
    }
    let ts = &para.runs[0].ts;
    let mut wrapped = String::with_capacity(value.len());
    for word in value.split_inclusive([' ', '\n']) {
        let mut start = 0;
        for (i, ch) in word.char_indices() {
            if i > start && !ch.is_whitespace() && text::measure(&word[start..i + ch.len_utf8()], ts) > width {
                wrapped.push('\n');
                start = i;
            }
            wrapped.push(ch);
        }
    }
    kumo::layout(&tooltip_popup(&wrapped), opts)
}

#[cfg(test)]
#[test]
fn long_tooltip_paths_fit_and_keep_every_character() {
    let path = format!("C:/{}file.sqlite", "long-directory/".repeat(10));
    let popup = layout_tooltip(&path, &Opts { viewport: 560.0, viewport_h: 420.0, ..Default::default() });
    let Kind::Para(para) = &first_para(&popup).unwrap().kind else { unreachable!() };
    assert!(popup.rect.w < 560.0);
    assert!(para.pieces.iter().all(|p| p.width <= content_rect(&popup).w + 1.0));
    assert_eq!(para.pieces.iter().map(|p| p.text.as_str()).collect::<String>(), path);
}

/// Kumo's tooltip popup (`kumo-tooltip-popup`).
pub fn tooltip_popup(text: &str) -> Node {
    kumo::node::div()
        .class("flex flex-col min-w-7 max-w-[calc(100vw-2rem)] rounded-md bg-kumo-base px-2.5 py-1.5 text-sm text-kumo-default shadow-md outline outline-kumo-line")
        .text(text.to_string())
        .into()
}

/// Kumo's tooltip arrow, pointing down at the trigger when the popup is `above` it.
pub fn tooltip_arrow(above: bool) -> Node {
    kumo::components::arrow().class("m-0").class_if(above, "rotate-180").into()
}

fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// Put text on the clipboard.
pub fn set_clipboard(text: &str) {
    if let Ok(mut c) = arboard::Clipboard::new() {
        let _ = c.set_text(text.to_string());
    }
}
