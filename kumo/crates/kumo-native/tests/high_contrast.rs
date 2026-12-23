//! A contrast theme replaces the app's colors everywhere. Its own test binary: theme colors are process wide.

use kumo::prelude::*;
use kumo_native::system::Contrast;
use kumo_native::ui::{keyed, App, Ctl, Cx, Ui};
use tiny_skia::Pixmap;

struct Page;

impl App for Page {
    type Msg = ();
    fn view(&self, cx: &mut Cx<()>) -> Node {
        cx.on_click("go", ());
        div()
            .class("flex h-full flex-col items-start gap-3 bg-kumo-base p-4")
            .child(div().class("text-kumo-subtle").text("Ready for connections"))
            .child(keyed("go", Button::new("Allow").variant(ButtonVariant::Primary).render()))
            .into()
    }
    fn update(&mut self, _: (), _: &mut Ctl<()>) {}
}

#[test]
fn contrast_colors_replace_the_theme_and_can_be_left_again() {
    let mut ui = Ui::new(Page, Mode::Dark, (240.0, 120.0), 1.0);
    let mut pm = Pixmap::new(240, 120).unwrap();
    ui.render(&mut pm);
    let normal = pm.clone();
    let colors = Contrast {
        window: "#000000".into(),
        window_text: "#ffffff".into(),
        highlight: "#ffff00".into(),
        highlight_text: "#0000ff".into(),
        gray_text: "#00ff00".into(),
        link: "#00ffff".into(),
    };
    assert!(kumo::theme::set_system_colors(Some(colors.tokens())));
    assert!(!kumo::theme::set_system_colors(Some(colors.tokens())), "unchanged");
    ui.invalidate();
    assert!(ui.render_if_changed(&mut pm));
    let has = |pm: &Pixmap, rgb: [u8; 3]| pm.data().chunks(4).any(|p| p[..3] == rgb);
    assert!(has(&pm, [0, 0, 0]), "window color");
    assert!(has(&pm, [255, 255, 0]), "the primary button is filled with the highlight color");
    assert!(!has(&normal, [255, 255, 0]));
    if let Some(dir) = std::env::var_os("KUMO_UI_OUT") {
        pm.save_png(std::path::Path::new(&dir).join("contrast.png")).unwrap();
    }
    assert!(kumo::theme::set_system_colors(None));
    ui.invalidate();
    ui.render(&mut pm);
    assert_eq!(pm.data(), normal.data());
}
