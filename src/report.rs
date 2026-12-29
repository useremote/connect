//! Copy report: plain Markdown for whoever helps with this computer. The window shows all of it before copying, and
//! redact.rs takes names, addresses and secrets out of the finished text, whatever part they came from.
use crate::{Status, bridge, checks::{Check, Outcome}, elevation, log, platform, redact, transfer, vdd};

const LOG_LINES: usize = 50;

fn yes(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

/// Every name this computer knows of right now, so the report and the log lines from here on never carry one.
pub fn remember(s: &Status) {
    redact::remember(&s.device.name, redact::DEVICE);
    redact::remember(&s.system_name, redact::DEVICE);
    if let Some(origin) = &s.dashboard { remember_dashboard(origin); }
    for name in s.link.viewer.iter().chain(s.link.participants.iter().map(|p| &p.name)) {
        redact::remember(name, redact::PERSON);
    }
    if let Some(terminal) = &s.terminal.active {
        redact::remember(&terminal.owner, redact::PERSON);
    }
}

pub fn remember_dashboard(origin: &str) {
    if let Ok(url) = reqwest::Url::parse(origin) {
        redact::remember(url.host_str().unwrap_or_default(), redact::ADDRESS);
    }
}

pub fn markdown(s: &Status, checks: &[Check], log: &[String]) -> String {
    let mut out = String::from("# Remote Connect report\n\nWhat I was trying to do: \n\n## Problem\n\n");
    let problems: Vec<&String> = [&s.link.engine_problem, &s.link.problem, &s.settings_problem].into_iter().flatten().collect();
    if problems.is_empty() { out.push_str("No problem shown right now.\n"); }
    for problem in problems { out.push_str(&format!("- {problem}\n")); }

    out.push_str("\n## Checks\n\n");
    let mut passed = 0;
    for c in checks {
        match c.status {
            Outcome::Pass | Outcome::Skip => passed += 1,
            Outcome::Warn => out.push_str(&format!("- Attention: {}. {}\n", c.title, c.detail)),
            Outcome::Fail => out.push_str(&format!("- Failed: {}. {}\n", c.title, c.detail)),
        }
    }
    out.push_str(&format!("- {passed} of {} passed or don't apply.\n", checks.len()));

    out.push_str("\n## Versions\n\n");
    let engine = s.engine_version.as_deref().map_or("not found", |e| &e[..12]);
    for (name, value) in [
        ("Remote Connect", format!("{} ({})", crate::VERSION, s.build_channel)),
        ("Engine", engine.into()),
        ("Windows", platform::os_name().unwrap_or_else(|| std::env::consts::OS.into())),
        ("Dashboard protocol", s.link.dashboard_protocol.map_or("not connected yet".into(), |p| format!("{p}, this app {}", bridge::BRIDGE_PROTOCOL))),
    ] { out.push_str(&format!("- {name}: {value}\n")); }

    out.push_str("\n## State\n\n");
    for (name, on) in [
        ("Paired", s.link.paired), ("Connected to the dashboard", s.link.connected), ("Allows connections", s.link.running),
        ("Someone is connected", s.link.streaming), ("Disconnected here", s.held),
        ("Runs as administrator", elevation::is_elevated()),
    ] { out.push_str(&format!("- {name}: {}\n", yes(on))); }
    if let Some(screen) = s.link.secure_desktop { out.push_str(&format!("- Windows shows a secure screen: {screen}\n")); }
    out.push_str(&format!("- Virtual display driver: {}\n", vdd::vdd_status().replace('_', " ")));

    out.push_str("\n## Settings\n\n");
    let (set, files) = (&s.settings, transfer::status().policy);
    out.push_str(&format!("- What people may do: {}\n", s.level.name()));
    if s.level_saved != s.level { out.push_str(&format!("- After a restart: {}\n", s.level_saved.name())); }
    for (name, on) in [
        ("Start with Windows", s.startup), ("Ask before each connection", s.ask_first),
        ("Disconnect inactive people", set.auto_disconnect), ("Lower quality in hidden tabs", set.lower_hidden),
        ("Keyboard and mouse", set.allow.input), ("Administrator windows", set.allow.elevated),
        ("Switch displays", set.allow.displays), ("Sound", set.allow.audio),
        ("Clipboard to this computer", files.clipboard_in), ("Clipboard from this computer", files.clipboard_out),
        ("Files to this computer", files.files_in), ("Files from this computer", files.files_out),
        ("Remote terminal", s.terminal.allowed), ("Share system details", set.share_health), ("Wake other computers", set.wake_others),
        ("Check for updates automatically", set.check_updates),
    ] { out.push_str(&format!("- {name}: {}\n", yes(on))); }

    out.push_str(&format!("\n## Last {} log lines (UTC)\n\n```\n", log.len()));
    for line in log { out.push_str(&line.replace("```", "'''")); out.push('\n'); }
    out.push_str("```\n");
    redact::redact(&out)
}

/// The report as of now, with checks run for it.
pub fn build(s: &Status, checks: &[Check]) -> String {
    remember(s);
    markdown(s, checks, &log::recent(LOG_LINES))
}
