//! Every screen of the window, drawn from fixed answers. With REMOTE_PARITY_OUT set, each is saved there as a PNG.

mod fixtures;
use fixtures::Harness;
use remote_host_view::Msg;
use remote_ui::kumo::Mode;

const SCENARIOS: &[(&str, &str, &[Msg])] = &[
    ("home", "home", &[]),
    ("home-available", "running", &[]),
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
    ("home-held", "held+offline", &[]),
    ("home-problem", "problem", &[]),
    ("home-offline", "problem+offline", &[]),
    ("home-engine-problem", "engine", &[]),
    ("home-notice", "notice", &[]),
    ("home-notice-offer", "notice+offer", &[]),
    ("home-update", "update", &[]),
    ("settings", "settings", &[]),
    ("settings-bottom", "settings", &[]),
    ("settings-admin", "settings+admin", &[]),
    ("settings-lock-screen", "settings+admin", &[Msg::Prompts]),
    ("settings-streaming", "settings+running+streaming", &[]),
    ("settings-view-only", "settings+view+unlocked", &[]),
    ("settings-advanced", "settings+admin", &[Msg::Advanced]),
    ("settings-advanced-bottom", "settings+admin", &[Msg::Advanced]),
    ("settings-no-wake", "settings+nowake", &[Msg::Advanced]),
    ("settings-recording", "settings+bare", &[Msg::Advanced, Msg::ShortcutRecord(true)]),
    ("settings-advanced-streaming", "settings+admin+streaming", &[Msg::Advanced]),
    ("setup-name", "setup+unpaired", &[]),
    ("setup-pair", "setup+unpaired", &[Msg::SetupNext]),
    ("setup-reachable", "setup", &[Msg::SetupNext]),
    ("dialog-pair", "unpaired", &[Msg::PairOpen(true)]),
    ("dialog-pair-confirm", "unpaired", &[Msg::PairOpen(true)]),
    ("dialog-pair-local", "unpaired+here", &[Msg::PairOpen(true)]),
    ("dialog-edit", "home", &[Msg::EditOpen(true)]),
    ("dialog-unpair", "home", &[Msg::UnpairOpen(true)]),
    ("dialog-level", "home", &[Msg::LevelAsk("administrative")]),
    ("dialog-level-streaming", "streaming", &[Msg::LevelAsk("view")]),
    ("dialog-restart", "raised", &[Msg::LevelAsk("administrative")]),
    ("dialog-restart-streaming", "raised+streaming", &[Msg::RestartAsk]),
    ("dialog-consent", "consent", &[]),
    ("dialog-update", "update", &[Msg::LogOpen(true)]),
    ("dialog-update-streaming", "update+streaming", &[Msg::LogOpen(true)]),
    ("diagnostics", "home", &[Msg::ChecksOpen(true)]),
    ("dialog-stop", "running+streaming+participants", &[Msg::StopAsk]),
    ("dialog-report", "engine", &[Msg::ReportOpen(true)]),
    ("dialog-test-log", "home", &[Msg::ChecksOpen(true), Msg::TestLog(true)]),
];

/// Where to save what is drawn in a theme: the light theme's pictures go in a folder of their own.
fn out(mode: Mode) -> Option<std::path::PathBuf> {
    let out = std::path::PathBuf::from(std::env::var_os("REMOTE_PARITY_OUT")?);
    Some(if mode == Mode::Light { out.join("light") } else { out })
}

#[test]
fn every_screen_draws() {
    for mode in [Mode::Dark, Mode::Light] {
        draw_every_screen(mode);
    }
}

fn draw_every_screen(mode: Mode) {
    let out = out(mode);
    for (name, flags, steps) in SCENARIOS {
        let mut h = Harness::new(flags);
        h.ui.set_mode(mode);
        // As after a mouse click.
        h.ui.set_keyboard_mode(steps.is_empty());
        for m in *steps {
            h.send(m.clone());
        }
        match *name {
            "dialog-pair-confirm" | "dialog-pair-local" => {
                h.send(Msg::PairText("RMT1-abc".into()));
                h.send(Msg::PairCheck);
            }
            "settings-bottom" | "settings-advanced-bottom" | "settings-no-wake" | "settings-recording" => {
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
    for mode in [Mode::Dark, Mode::Light] {
        draw_at_other_sizes(mode);
    }
}

#[test]
fn offline_home_and_diagnostics_draw_at_both_window_sizes() {
    for mode in [Mode::Dark, Mode::Light] {
        for (size, w, h) in [("", 960, 680), ("small", 560, 420)] {
            let mut host = Harness::new("problem+offline");
            host.ui.set_mode(mode);
            for name in ["home-offline", "diagnostics-offline"] {
                if name == "diagnostics-offline" { host.send(Msg::ChecksOpen(true)); }
                let png = host.png_at(w, h);
                assert!(png.len() > 3000, "{name} at {w}x{h} drew next to nothing");
                if let Some(dir) = out(mode).map(|dir| dir.join(size)) {
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(dir.join(format!("{name}.png")), &png).unwrap();
                }
            }
        }
    }
}

fn draw_at_other_sizes(mode: Mode) {
    let out = out(mode);
    for (name, flags, steps) in SCENARIOS.iter().filter(|s| !matches!(s.0, "settings-bottom" | "settings-advanced-bottom" | "dialog-pair-confirm" | "dialog-pair-local")) {
        for (size, w, h) in [("small", 560, 420), ("tall", 560, 1400), ("large", 1600, 1000)] {
            let mut host = Harness::new(flags);
            host.ui.set_mode(mode);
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
