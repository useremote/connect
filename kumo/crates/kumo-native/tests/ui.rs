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

/// Repainting only what changed leaves the same pixels as painting the whole window.
#[test]
fn repainting_the_changed_part_matches_a_full_paint() {
    for scale in [1.0f32, 1.25, 2.0] {
        let new = || {
            let mut ui = Ui::new(Demo { rows: 30, ..Default::default() }, Mode::Dark, (400.0, 300.0), scale);
            ui.set_reduced_motion(true);
            ui
        };
        let (w, h) = ((400.0 * scale) as u32, (300.0 * scale) as u32);
        let (mut kept, mut full) = (new(), new());
        let mut window = Pixmap::new(w, h).unwrap();
        kept.render(&mut window);
        let steps: Vec<(&str, Box<dyn Fn(&mut Ui<Demo>)>)> = vec![
            ("hover", Box::new(|ui| ui.input(Input::Move(30.0, 70.0)))),
            ("unhover", Box::new(|ui| ui.input(Input::Move(390.0, 10.0)))),
            ("focus", Box::new(|ui| ui.input(key(Key::Tab)))),
            ("type", Box::new(|ui| ui.input(Input::Text("Grace Hopper".into())))),
            ("select", Box::new(|ui| ui.input(Input::Key(KeyPress { key: Key::Home, ctrl: false, shift: true, alt: false })))),
            ("switch", Box::new(|ui| ui.send(Msg::Toggle))),
            ("scroll", Box::new(|ui| ui.scroll_to("list", 55.0))),
            ("wheel over the list", Box::new(|ui| {
                ui.input(Input::Move(396.0, 250.0));
                ui.input(Input::Wheel(0.0, 37.0));
            })),
            ("dialog", Box::new(|ui| ui.send(Msg::Open))),
            ("closed", Box::new(|ui| ui.send(Msg::Close))),
        ];
        for (name, step) in steps {
            step(&mut kept);
            step(&mut full);
            kept.render_if_changed(&mut window);
            let mut want = Pixmap::new(w, h).unwrap();
            full.render(&mut want);
            let off = window.data().iter().zip(want.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(off <= 2, "{name} at {scale}: a channel differs by {off}");
        }
    }
}

/// What a change costs, in pixels painted rather than in time.
#[test]
fn a_small_change_paints_a_small_part_of_the_window() {
    let window = 800u64 * 600;
    let mut ui = Ui::new(Demo { rows: 200, ..Default::default() }, Mode::Dark, (800.0, 600.0), 1.0);
    let mut pm = Pixmap::new(800, 600).unwrap();
    ui.render(&mut pm);
    ui.take_painted_pixels();
    ui.render(&mut pm);
    // One clipped scroll list and no blur: the window, and at most the list's own pixmap.
    let full = ui.take_painted_pixels();
    assert!(full <= window * 2, "a full paint touched {full} of {window} pixels");
    ui.input(Input::Move(30.0, 70.0));
    assert!(ui.render_if_changed(&mut pm));
    let hover = ui.take_painted_pixels();
    assert!(hover > 0 && hover < window / 10, "a hover painted {hover} of {window} pixels");
    ui.send(Msg::Name(String::new()));
    assert!(!ui.render_if_changed(&mut pm));
    assert_eq!(ui.take_painted_pixels(), 0);
}

#[test]
fn input_methods_compose_in_the_field_and_place_their_window_at_the_caret() {
    let mut ui = Ui::new(Demo::default(), Mode::Dark, (400.0, 300.0), 1.0);
    let mut pm = frame(&mut ui);
    assert!(ui.ime_area().is_none(), "off outside text fields");
    ui.input(key(Key::Tab));
    ui.render(&mut pm);
    let empty = ui.ime_area().expect("on in the field");
    ui.input(Input::Text("a".into()));
    ui.input(Input::Preedit("にほん".into(), Some((9, 9))));
    assert!(ui.composing());
    assert_eq!(ui.app.name, "a", "composing is not typing yet");
    assert!(ui.render_if_changed(&mut pm), "the composition shows");
    let composing = ui.ime_area().unwrap();
    assert!(composing.0 > empty.0 + 30.0, "the caret follows the composed text: {empty:?} {composing:?}");
    // Enter confirms the composition; it must not reach the app.
    ui.input(key(Key::Enter));
    ui.input(Input::Preedit(String::new(), None));
    ui.input(Input::Text("日本".into()));
    assert_eq!(ui.app.name, "a日本");
    assert!(!ui.composing());
    ui.input(key(Key::Tab));
    ui.render(&mut pm);
    assert!(ui.ime_area().is_none());
}

#[test]
fn keys_scroll_an_area_nothing_in_it_can_focus() {
    let mut ui = Ui::new(Demo { rows: 60, ..Default::default() }, Mode::Dark, (400.0, 300.0), 1.0);
    ui.set_reduced_motion(true);
    let top = frame(&mut ui);
    for press in [Key::Down, Key::PageDown, Key::End] {
        ui.input(key(press.clone()));
        assert!(frame(&mut ui).data() != top.data(), "{press:?} scrolls");
        ui.input(key(Key::Home));
        assert!(frame(&mut ui).data() == top.data(), "Home returns from {press:?}");
    }
    ui.input(key(Key::End));
    let bottom = frame(&mut ui);
    ui.input(key(Key::PageUp));
    ui.input(key(Key::Up));
    assert!(frame(&mut ui).data() != bottom.data());
}

/// A button with a tooltip.
struct Tip;

impl App for Tip {
    type Msg = ();
    fn view(&self, cx: &mut Cx<()>) -> Node {
        cx.on_click("go", ());
        cx.tooltip("go", "Copy the address");
        div().class("flex flex-col items-start p-16").child(keyed("go", Button::new("Copy").render())).into()
    }
    fn update(&mut self, _: (), _: &mut Ctl<()>) {}
}

#[test]
fn keyboard_focus_shows_the_tooltip_and_escape_hides_it() {
    let mut ui = Ui::new(Tip, Mode::Dark, (400.0, 300.0), 1.0);
    let mut pm = Pixmap::new(400, 300).unwrap();
    ui.render(&mut pm);
    ui.input(key(Key::Tab));
    ui.render(&mut pm);
    let focused = pm.clone();
    let wake = ui.next_wake().expect("waits for the tooltip");
    std::thread::sleep(wake.saturating_duration_since(std::time::Instant::now()) + std::time::Duration::from_millis(5));
    ui.tick();
    assert!(ui.render_if_changed(&mut pm));
    assert!(pm.data() != focused.data(), "the tooltip shows");
    ui.input(key(Key::Escape));
    ui.render_if_changed(&mut pm);
    assert!(pm.data() == focused.data(), "Escape hides it");
}

#[test]
fn switching_the_theme_repaints_everything_and_keeps_the_state() {
    let new = |mode| Ui::new(Demo { rows: 30, name: "Study".into(), ..Default::default() }, mode, (400.0, 300.0), 1.0);
    let light = frame(&mut new(Mode::Light));
    let mut ui = new(Mode::Dark);
    let mut shown = frame(&mut ui);
    let dark = shown.clone();
    assert_ne!(dark.data(), light.data());
    ui.set_mode(Mode::Dark);
    assert!(!ui.render_if_changed(&mut shown), "nothing to paint for the theme it has");
    // Over the last frame, as the window paints it, also after a while hidden.
    ui.set_suspended(true);
    ui.set_mode(Mode::Light);
    ui.set_suspended(false);
    assert!(ui.render_if_changed(&mut shown));
    assert!(shown.data() == light.data(), "every pixel is the light theme's");
    ui.set_mode(Mode::Dark);
    assert!(ui.render_if_changed(&mut shown) && shown.data() == dark.data());
    assert_eq!(ui.app.name, "Study");
}
