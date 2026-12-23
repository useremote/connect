//! Every screen of the window, drawn from fixed answers. With REMOTE_PARITY_OUT set, each is saved there as a PNG.

mod fixtures;
use fixtures::Harness;
use remote_host_view::Msg;

const SCENARIOS: &[(&str, &str, &[Msg])] = &[
    ("home", "home", &[]),
    ("home-unpaired", "unpaired", &[]),
    ("home-closed", "closed", &[]),
    ("home-streaming", "running+streaming+participants+terminal+ask", &[]),
    ("home-one-person", "running+streaming+one", &[]),
    ("home-two-people", "running+streaming+participants", &[]),
    ("home-many-people", "running+streaming+many", &[]),
    ("home-admin-person", "running+streaming+participants+admin+terminal", &[]),
    ("home-viewer-unnamed", "running+streaming", &[]),
    ("home-level-states", "admin+unlocked+narrowed", &[]),
    ("home-level-waiting", "raised", &[]),
    ("home-locked", "locked+problem+offline", &[]),
    ("home-held", "held+offline", &[]),
    ("home-offline", "problem+offline", &[]),
    ("home-engine-problem", "engine", &[]),
    ("home-notice-offer", "notice+offer", &[]),
    ("home-update", "update", &[]),
    ("settings", "settings", &[]),
    ("settings-bottom", "settings", &[]),
    ("settings-admin", "settings+admin", &[]),
    ("settings-streaming", "settings+running+streaming", &[]),
    ("settings-view-only", "settings+view+unlocked", &[]),
    ("settings-advanced", "settings+admin", &[Msg::Advanced]),
    ("settings-advanced-bottom", "settings+admin", &[Msg::Advanced]),
    ("settings-recording", "settings+bare", &[Msg::Advanced, Msg::ShortcutRecord(true)]),
    ("settings-advanced-streaming", "settings+admin+streaming", &[Msg::Advanced]),
    ("setup-name", "setup+unpaired", &[]),
    ("setup-pair", "setup+unpaired", &[Msg::SetupNext]),
    ("setup-paired", "setup", &[Msg::SetupNext]),
    ("setup-reachable", "setup", &[Msg::SetupNext, Msg::SetupNext]),
    ("dialog-pair", "unpaired", &[Msg::PairOpen(true)]),
    ("dialog-pair-confirm", "unpaired", &[Msg::PairOpen(true)]),
    ("dialog-edit", "home", &[Msg::EditOpen(true)]),
    ("dialog-unpair", "settings", &[Msg::UnpairOpen(true)]),
    ("dialog-unlock", "locked", &[Msg::UnlockOpen(true)]),
    ("dialog-level", "home", &[Msg::LevelAsk("administrative")]),
    ("dialog-level-streaming", "streaming", &[Msg::LevelAsk("view")]),
    ("dialog-consent", "consent", &[]),
    ("dialog-update", "update", &[Msg::LogOpen(true)]),
    ("diagnostics", "home", &[Msg::ChecksOpen(true)]),
    ("dialog-stop", "running+streaming+participants", &[Msg::StopAsk]),
    ("dialog-report", "engine", &[Msg::ReportOpen(true)]),
];

#[test]
fn every_screen_draws() {
    let out = std::env::var_os("REMOTE_PARITY_OUT").map(std::path::PathBuf::from);
    for (name, flags, steps) in SCENARIOS {
        let mut h = Harness::new(flags);
        // As after a mouse click.
        h.ui.set_keyboard_mode(steps.is_empty());
        for m in *steps {
            h.send(m.clone());
        }
        match *name {
            "dialog-pair-confirm" => {
                h.send(Msg::PairText("RMT1-abc".into()));
                h.send(Msg::PairCheck);
            }
            "settings-bottom" | "settings-advanced-bottom" | "settings-recording" => {
                // Laid out once, so the scroll area knows its length.
                h.png();
                h.ui.scroll_to("main-settings", 5000.0);
            }
            "settings-advanced" | "settings-advanced-streaming" => {
                h.png();
                h.ui.scroll_to("main-settings", 1000.0);
            }
            _ => {}
        }
        let png = h.png();
        assert!(png.len() > 5000, "{name} drew next to nothing");
        if let Some(o) = &out {
            std::fs::create_dir_all(o).unwrap();
            std::fs::write(o.join(format!("{name}.png")), &png).unwrap();
        }
    }
}

/// The window's smallest size and a large one.
#[test]
fn screens_draw_at_other_sizes() {
    let out = std::env::var_os("REMOTE_PARITY_OUT").map(std::path::PathBuf::from);
    for (name, flags, steps) in SCENARIOS.iter().filter(|s| !matches!(s.0, "settings-bottom" | "settings-advanced-bottom" | "dialog-pair-confirm")) {
        for (size, w, h) in [("small", 560, 420), ("tall", 560, 1400), ("large", 1600, 1000)] {
            let mut host = Harness::new(flags);
            for m in *steps {
                host.send(m.clone());
            }
            let png = host.png_at(w, h);
            assert!(png.len() > 3000, "{name} at {w}x{h} drew next to nothing");
            if let Some(o) = &out {
                let dir = o.join(size);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join(format!("{name}.png")), &png).unwrap();
            }
        }
    }
}
