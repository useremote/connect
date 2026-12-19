//! Each scenario drawn by the native window, compared pixel by pixel with the earlier web window's screenshot of
//! the same state. The references come from a harness outside the repository (REMOTE_PARITY_REF names its folder);
//! without it the test only draws, into REMOTE_PARITY_OUT when set.

mod fixtures;
use fixtures::Harness;
use remote_host_view::Msg;

fn scenario(name: &str) -> Harness {
    let (flags, steps): (&str, &[Msg]) = match name {
        "home" => ("home", &[]),
        "home-unpaired" => ("unpaired", &[]),
        "home-running-participants" => ("running+streaming+participants+terminal+ask", &[]),
        "home-locked-problem" => ("locked+problem+offline", &[]),
        "home-notice-offer" => ("notice+offer", &[]),
        "home-update" => ("update", &[]),
        "settings" | "settings-scrolled" | "settings-bottom" => ("settings", &[]),
        "settings-running" => ("settings+running", &[]),
        "setup-0" => ("setup", &[]),
        "setup-1" => ("setup", &[Msg::SetupNext]),
        "dialog-pair" => ("unpaired", &[Msg::PairOpen(true)]),
        "dialog-edit" => ("home", &[Msg::EditOpen(true)]),
        "dialog-unpair" => ("home", &[Msg::UnpairOpen(true)]),
        "dialog-consent" => ("consent", &[]),
        "dialog-update" => ("update", &[Msg::LogOpen(true)]),
        "tests" => ("settings", &[Msg::RunChecks]),
        _ => panic!("{name}"),
    };
    let mut h = Harness::new(flags);
    // The reference clicked with the mouse.
    h.ui.set_keyboard_mode(steps.is_empty());
    for m in steps {
        h.send(m.clone());
    }
    match name {
        "dialog-pair-confirm" => {}
        "settings-scrolled" => h.ui.scroll_to("main-settings", 900.0),
        "settings-bottom" | "tests" => h.ui.scroll_to("main-settings", 5000.0),
        _ => {}
    }
    h
}

const SCENARIOS: [&str; 19] = [
    "home",
    "home-unpaired",
    "home-running-participants",
    "home-locked-problem",
    "home-notice-offer",
    "home-update",
    "settings",
    "settings-scrolled",
    "settings-bottom",
    "settings-running",
    "setup-0",
    "setup-1",
    "dialog-pair",
    "dialog-pair-confirm",
    "dialog-edit",
    "dialog-unpair",
    "dialog-consent",
    "dialog-update",
    "tests",
];

fn harness(name: &str) -> Harness {
    if name == "dialog-pair-confirm" {
        let mut h = Harness::new("unpaired");
        h.ui.set_keyboard_mode(false);
        h.send(Msg::PairOpen(true));
        h.send(Msg::PairText("RMT1-abc".into()));
        h.send(Msg::PairCheck);
        return h;
    }
    scenario(name)
}

/// Share of pixels whose channels differ by more than `tol`.
fn diff(a: &[u8], b: &[u8], tol: u8) -> f64 {
    let mut bad = 0usize;
    for (pa, pb) in a.chunks(4).zip(b.chunks(4)) {
        if pa.iter().zip(pb).take(3).any(|(x, y)| x.abs_diff(*y) > tol) {
            bad += 1;
        }
    }
    bad as f64 / (a.len() / 4) as f64
}

#[test]
fn scenarios_match_the_web_window() {
    let out = std::env::var_os("REMOTE_PARITY_OUT").map(std::path::PathBuf::from);
    let reference = std::env::var_os("REMOTE_PARITY_REF").map(std::path::PathBuf::from);
    let mut report = vec![];
    for name in SCENARIOS {
        let mut h = harness(name);
        let png = h.png();
        if let Some(o) = &out {
            std::fs::create_dir_all(o).unwrap();
            std::fs::write(o.join(format!("{name}.png")), &png).unwrap();
        }
        if let Some(r) = &reference {
            let Ok(want) = std::fs::read(r.join(format!("{name}.png"))) else { continue };
            let a = remote_ui::kumo_native::tiny_skia::Pixmap::decode_png(&png).unwrap();
            let b = remote_ui::kumo_native::tiny_skia::Pixmap::decode_png(&want).unwrap();
            // Premultiplied and opaque either way: compare the bytes.
            let share = diff(a.data(), b.data(), 24);
            if let Some(o) = &out {
                // Reference on the left, native on the right, differing pixels in red below.
                use remote_ui::kumo_native::tiny_skia::{Pixmap, PixmapPaint, Transform};
                let mut cmp = Pixmap::new(1920, 1360).unwrap();
                cmp.draw_pixmap(0, 0, b.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                cmp.draw_pixmap(960, 0, a.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                let mut d = a.clone();
                for (i, (pa, pb)) in a.data().chunks(4).zip(b.data().chunks(4)).enumerate() {
                    let bad = pa.iter().zip(pb).take(3).any(|(x, y)| x.abs_diff(*y) > 24);
                    let px = &mut d.data_mut()[i * 4..i * 4 + 4];
                    if bad {
                        px.copy_from_slice(&[255, 0, 0, 255]);
                    } else {
                        for c in &mut px[..3] {
                            *c /= 3;
                        }
                    }
                }
                cmp.draw_pixmap(0, 680, b.as_ref(), &PixmapPaint { opacity: 0.35, ..Default::default() }, Transform::identity(), None);
                cmp.draw_pixmap(960, 680, d.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                cmp.save_png(o.join(format!("{name}-cmp.png"))).unwrap();
            }
            report.push((name, share));
        }
    }
    for (n, s) in &report {
        println!("{n:32} {:6.2}% of pixels differ", s * 100.0);
    }
    if let Ok(limit) = std::env::var("REMOTE_PARITY_LIMIT") {
        let limit: f64 = limit.parse().unwrap();
        for (n, s) in &report {
            assert!(*s * 100.0 <= limit, "{n} differs in {:.2}% of pixels", s * 100.0);
        }
    }
}
