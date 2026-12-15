//! The install channel this build belongs to, fixed at build time by REMOTE_CHANNEL (`npm run host -- --installer
//! --channel dev`). The stable build has none and keeps the plain "Remote" identity. A dev or experimental build is a
//! separate app beside it: its own name, identifier, settings folder, Start Menu entry, single-instance event, startup
//! entry and download folder, so any of them can be installed and paired on one computer.

pub const CHANNEL: Option<&str> = option_env!("REMOTE_CHANNEL");

/// The app's name as people see it: "Remote", "Remote (dev)" or "Remote (experimental)".
pub fn name() -> &'static str {
    match CHANNEL {
        Some("dev") => "Remote (dev)",
        Some("experimental") => "Remote (experimental)",
        _ => "Remote",
    }
}

/// Appended to machine-wide names that must not collide between channels.
pub fn suffix() -> &'static str {
    match CHANNEL {
        Some("dev") => ".dev",
        Some("experimental") => ".experimental",
        _ => "",
    }
}

/// Channel builds take no published release: those are stable builds, and installing one would replace this app's
/// identity rather than update it.
pub fn updates() -> bool {
    name() == "Remote"
}
