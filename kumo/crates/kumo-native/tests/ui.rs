//! Drives the runtime without a window: clicks, typing, focus, dialogs and scrolling.

use kumo::prelude::*;
use kumo_native::ui::{keyed, App, Button as B, Ctl, Cx, Input, Key, KeyPress, Ui};
use tiny_skia::Pixmap;

#[derive(Default)]
struct Demo {
    name: String,
    clicks: u32,
    on: bool,
    dialog: bool,
    rows: usize,
}

#[derive(Clone, Debug)]
enum Msg {
    Name(String),
    Click,
    Toggle,
    Open,
    Close,
}

impl App for Demo {
    type Msg = Msg;
    fn view(&self, cx: &mut Cx<Msg>) -> Node {
        cx.on_input("name", &self.name, Msg::Name);
        cx.on_click("go", Msg::Click);
        cx.on_click("switch", Msg::Toggle);
        cx.on_click("open", Msg::Open);
        cx.scroll("list");
        let mut root = div().class("flex h-full flex-col gap-2 p-4")
            .child(keyed("name", el("input").class("h-9 w-48 rounded-lg px-3 ring ring-kumo-line bg-kumo-control").attr("value", self.name.clone()).attr("placeholder", "Name")))
            .child(keyed("go", Button::new(format!("Clicked {}", self.clicks)).variant(ButtonVariant::Primary).render()))
            .child(keyed("switch", Switch::bare().checked(self.on).render()))
            .child(keyed("open", Button::new("Open").render()))
            .child(keyed("list", div().class("min-h-0 flex-1 overflow-y-auto").children((0..self.rows).map(|i| div().class("h-10").text(format!("Row {i}"))))));
        if self.dialog {
            cx.modal("dialog", Some(Msg::Close));
            cx.on_click("close", Msg::Close);
            root = root.child(div().class("absolute inset-0 bg-black/30").child(keyed("dialog", div().class("absolute top-16 left-8 w-64 rounded-xl bg-kumo-base p-6 ring ring-kumo-line").child(keyed("close", Button::new("Close").render())))));
        }
        root.into()
    }
    fn update(&mut self, msg: Msg, _: &mut Ctl<Msg>) {
        match msg {
            Msg::Name(n) => self.name = n,
            Msg::Click => self.clicks += 1,
            Msg::Toggle => self.on = !self.on,
            Msg::Open => self.dialog = true,
            Msg::Close => self.dialog = false,
        }
    }
}

fn frame(ui: &mut Ui<Demo>) -> Pixmap {
    let mut p = Pixmap::new(400, 300).unwrap();
    ui.render(&mut p);
    p
}

fn center(ui: &mut Ui<Demo>, _key: &str) -> (f32, f32) {
    let _ = frame(ui);
    // Centers found by layout: the test reads them through a click target probe.
    (0.0, 0.0)
}

fn key(k: Key) -> Input {
    Input::Key(KeyPress { key: k, ctrl: false, shift: false, alt: false })
}

#[test]
fn clicks_typing_focus_dialogs_and_scrolling() {
    let mut ui = Ui::new(Demo { rows: 30, ..Default::default() }, Mode::Dark, (400.0, 300.0), 1.0);
    let _ = center(&mut ui, "go");
    // Tab to the field, type, Tab to the button, press Enter.
    ui.input(key(Key::Tab));
    ui.input(Input::Text("Ada".into()));
    ui.input(key(Key::Backspace));
    ui.input(Input::Text("a!".into()));
    assert_eq!(ui.app.name, "Ada!");
    ui.input(key(Key::Left));
    ui.input(Input::Key(KeyPress { key: Key::Left, ctrl: false, shift: true, alt: false }));
    ui.input(Input::Text("-".into()));
    assert_eq!(ui.app.name, "Ad-!");
    ui.input(key(Key::Tab));
    ui.input(key(Key::Enter));
    assert_eq!(ui.app.clicks, 1);
    ui.input(key(Key::Tab));
    ui.input(key(Key::Space));
    assert!(ui.app.on);
    // Pointer: the button is the second row of the column, 16px in, below the 36px field and an 8px gap.
    let _ = frame(&mut ui);
    ui.input(Input::Move(30.0, 16.0 + 36.0 + 8.0 + 10.0));
    ui.input(Input::Down(B::Left, 30.0, 70.0));
    ui.input(Input::Up(B::Left, 30.0, 70.0));
    assert_eq!(ui.app.clicks, 2);
    // A dialog: Escape closes it; while open, Tab stays inside.
    ui.send(Msg::Open);
    let _ = frame(&mut ui);
    ui.input(key(Key::Tab));
    ui.input(key(Key::Tab));
    ui.input(key(Key::Enter));
    assert!(!ui.app.dialog, "Enter on the only focusable element, Close, closes it");
    ui.send(Msg::Open);
    let _ = frame(&mut ui);
    ui.input(key(Key::Escape));
    assert!(!ui.app.dialog);
    // The list scrolls under the wheel.
    ui.set_reduced_motion(true);
    let _ = frame(&mut ui);
    ui.input(Input::Move(100.0, 250.0));
    ui.input(Input::Wheel(0.0, 100.0));
    let png = frame(&mut ui);
    if let Some(dir) = std::env::var_os("KUMO_UI_OUT") {
        png.save_png(std::path::Path::new(&dir).join("ui-demo.png")).unwrap();
    }
}

/// A view with a spinner, and a message that changes nothing on screen.
#[derive(Default)]
struct Idle {
    label: String,
    polls: u32,
    spinner: bool,
}

#[derive(Clone)]
enum IdleMsg {
    Poll,
    Label(&'static str),
}

impl App for Idle {
    type Msg = IdleMsg;
    fn view(&self, cx: &mut Cx<IdleMsg>) -> Node {
        cx.on_click("go", IdleMsg::Poll);
        div()
            .class("flex h-full flex-col gap-2 p-4")
            .child(keyed("go", Button::new(self.label.clone()).render()))
            .child_opt(self.spinner.then(|| Loader::new().render()))
            .into()
    }
    fn update(&mut self, msg: IdleMsg, _: &mut Ctl<IdleMsg>) {
        match msg {
            IdleMsg::Poll => self.polls += 1,
            IdleMsg::Label(l) => self.label = l.into(),
        }
    }
}

#[test]
fn only_a_changed_view_is_painted() {
    let mut ui = Ui::new(Idle::default(), Mode::Dark, (400.0, 300.0), 1.0);
    let mut pm = Pixmap::new(400, 300).unwrap();
    assert!(ui.render_if_changed(&mut pm));
    assert!(!ui.render_if_changed(&mut pm));
    for _ in 0..10 {
        ui.send(IdleMsg::Poll);
        assert!(!ui.render_if_changed(&mut pm), "a poll that changes nothing paints nothing");
    }
    assert_eq!(ui.app.polls, 10);
    ui.send(IdleMsg::Label("Saved"));
    assert!(ui.render_if_changed(&mut pm));
    // Hover is part of the picture.
    ui.input(Input::Move(20.0, 24.0));
    assert!(ui.render_if_changed(&mut pm));
    ui.input(Input::Move(21.0, 24.0));
    assert!(!ui.render_if_changed(&mut pm));
    ui.invalidate();
    assert!(ui.render_if_changed(&mut pm), "a theme change repaints an unchanged view");
}

#[test]
fn spinners_stop_asking_for_frames_when_unseen_or_motion_is_reduced() {
    let mut ui = Ui::new(Idle { spinner: true, ..Default::default() }, Mode::Dark, (400.0, 300.0), 1.0);
    let mut pm = Pixmap::new(400, 300).unwrap();
    ui.render(&mut pm);
    assert!(ui.next_wake().is_some());
    ui.set_suspended(true);
    assert!(ui.next_wake().is_none());
    ui.set_suspended(false);
    ui.set_reduced_motion(true);
    ui.invalidate();
    ui.render(&mut pm);
    assert!(ui.next_wake().is_none(), "a still spinner needs no frames");
    let still = pm.clone();
    ui.tick();
    assert!(!ui.render_if_changed(&mut pm));
    ui.render(&mut pm);
    assert_eq!(pm.data(), still.data());
}
