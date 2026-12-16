//! Which dashboard this computer pairs with. Pairing itself needs only a code, so the address comes from, in order:
//!
//! 1. `REMOTE_ORIGIN` at run time, for development. It fixes the address for that run.
//! 2. The address built into the app: `REMOTE_DASHBOARD_ORIGIN` at build time (build-host.mjs, release.yml). It fixes
//!    the address too, so nobody can talk the owner into pairing an official build with another dashboard.
//! 3. The address saved in connection.json by an earlier pairing.
//! 4. LAN discovery: the window asks dashboards on the local network that have REMOTE_DISCOVERY=1 (apps/dashboard/
//!    server/discovery.ts), and the owner picks one.
//! 5. Last resort, hidden behind "Use a different dashboard": the owner types the address or pastes a long code
//!    (`remote-setup:` and the address) from an older dashboard.
//!
//! Every address must be https, or http on this computer only (bridge::endpoint).
use crate::bridge;
use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

/// Where the address in use came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Runtime,
    BuiltIn,
    Saved,
}

impl Source {
    /// The window cannot change a runtime or built-in address.
    pub fn fixed(self) -> bool {
        matches!(self, Self::Runtime | Self::BuiltIn)
    }
}

/// A dashboard address reduced to its origin, or why it can't be used.
pub fn normalize(address: &str) -> Result<String, String> {
    bridge::endpoint(address, "/api/host")?;
    Ok(bridge::pin_loopback(address)?.origin().ascii_serialization())
}

/// The address built into this app, if any.
pub fn built_in() -> Option<String> {
    option_env!("REMOTE_DASHBOARD_ORIGIN").filter(|o| !o.trim().is_empty()).and_then(|o| normalize(o).ok())
}

/// The first usable address of the run-time, built-in and saved ones, in that order.
pub fn resolve(runtime: Option<&str>, built_in: Option<&str>, saved: Option<&str>) -> Option<(String, Source)> {
    [(runtime, Source::Runtime), (built_in, Source::BuiltIn), (saved, Source::Saved)]
        .into_iter()
        .find_map(|(address, source)| Some((normalize(address?).ok()?, source)))
}

/// The long code older dashboards gave out: this prefix and the dashboard's origin.
const LONG_CODE_PREFIX: &str = "remote-setup:";

/// What the owner typed under "Use a different dashboard": an address, with or without https://, or a long code.
pub fn parse_input(input: &str) -> Result<String, String> {
    let text = input.trim();
    let address = match text.get(..LONG_CODE_PREFIX.len()) {
        Some(prefix) if prefix.eq_ignore_ascii_case(LONG_CODE_PREFIX) => text[LONG_CODE_PREFIX.len()..].trim(),
        _ => text,
    };
    if address.is_empty() {
        return Err("Enter the dashboard address, such as remote.example.com.".into());
    }
    let address = if address.contains("://") { address.to_owned() } else { format!("https://{address}") };
    let url = reqwest::Url::parse(&address).map_err(|_| "That isn't a dashboard address. Enter one such as remote.example.com.")?;
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() || url.path() != "/" {
        return Err("Enter only the dashboard address, without a path.".into());
    }
    normalize(&address)
}

// ---------- LAN discovery ----------

/// Keep equal to DISCOVERY_PORT, PROBE_PREFIX and PROBE_SIZE in apps/dashboard/server/discovery.ts.
pub const DISCOVERY_PORT: u16 = 47652;
const PROBE_PREFIX: &[u8] = b"remote-discover/1";
const PROBE_SIZE: usize = 256;
/// How long the window waits for answers.
const LISTEN: Duration = Duration::from_millis(1500);

/// The probe: the prefix padded to full size, so a dashboard's answer is never larger than what it was sent.
pub fn probe() -> Vec<u8> {
    let mut probe = vec![b' '; PROBE_SIZE];
    probe[..PROBE_PREFIX.len()].copy_from_slice(PROBE_PREFIX);
    probe
}

/// The origin in a dashboard's answer, if it is one and usable. Anyone on the network can answer, so this is only a
/// suggestion: the owner still picks it, sees its address and confirms pairing there.
pub fn parse_reply(reply: &[u8]) -> Option<String> {
    let data: serde_json::Value = serde_json::from_slice(reply).ok()?;
    if data["service"] != "remote-dashboard" || data["v"] != 1 {
        return None;
    }
    // normalize takes only a bare https origin, or http on this computer: no path, query or credentials.
    normalize(data["origin"].as_str()?).ok()
}

/// Asks the local network, and this computer, for dashboards with discovery on. Blocking: about 1.5 seconds.
pub fn discover() -> Vec<String> {
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return vec![] };
    let _ = socket.set_broadcast(true);
    let probe = probe();
    for target in [Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST] {
        let _ = socket.send_to(&probe, SocketAddr::from((target, DISCOVERY_PORT)));
    }
    let until = Instant::now() + LISTEN;
    let mut found: Vec<String> = Vec::new();
    let mut buffer = [0u8; 1024];
    while let Some(left) = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        if socket.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match socket.recv_from(&mut buffer) {
            Ok((size, _)) => {
                if let Some(origin) = parse_reply(&buffer[..size]) {
                    if !found.contains(&origin) && found.len() < 16 {
                        found.push(origin);
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
            // Windows reports an unreachable port on loopback as a failed read: keep listening.
            Err(_) => continue,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_runtime_then_built_in_then_saved() {
        let saved = Some("https://saved.example.com");
        let built = Some("https://built.example.com");
        assert_eq!(resolve(None, None, None), None);
        assert_eq!(resolve(None, None, saved), Some(("https://saved.example.com".into(), Source::Saved)));
        assert_eq!(resolve(None, built, saved), Some(("https://built.example.com".into(), Source::BuiltIn)));
        assert_eq!(resolve(Some("http://localhost:5173"), built, saved), Some(("http://127.0.0.1:5173".into(), Source::Runtime)));
        // An unusable address is skipped, never trusted: plain http off this computer, or a path.
        assert_eq!(resolve(None, Some("http://built.example.com"), saved).map(|r| r.1), Some(Source::Saved));
        assert_eq!(resolve(Some("https://x.example.com/path"), None, saved).map(|r| r.1), Some(Source::Saved));
        assert!(Source::BuiltIn.fixed() && Source::Runtime.fixed() && !Source::Saved.fixed());
    }

    #[test]
    fn reads_addresses_and_long_codes() {
        assert_eq!(parse_input("remote.example.com").unwrap(), "https://remote.example.com");
        assert_eq!(parse_input(" https://Remote.Example.com/ ").unwrap(), "https://remote.example.com");
        assert_eq!(parse_input("remote-setup:https://remote.example.com:8443").unwrap(), "https://remote.example.com:8443");
        assert_eq!(parse_input("REMOTE-SETUP: https://remote.example.com").unwrap(), "https://remote.example.com");
        assert_eq!(parse_input("http://localhost:5173").unwrap(), "http://127.0.0.1:5173");
        for bad in ["", "remote-setup:", "http://remote.example.com", "https://remote.example.com/path", "https://a@remote.example.com",
            "https://remote.example.com/?x=1", "remote-setup:https://bad.example.test/path", "ftp://remote.example.com"] {
            assert!(parse_input(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_discovery_replies() {
        let reply = |origin: &str| serde_json::json!({ "service": "remote-dashboard", "v": 1, "origin": origin }).to_string();
        assert_eq!(parse_reply(reply("https://remote.example.com").as_bytes()), Some("https://remote.example.com".into()));
        assert_eq!(parse_reply(reply("http://localhost:5173").as_bytes()), Some("http://127.0.0.1:5173".into()));
        for bad in ["http://192.168.1.5:5173", "https://remote.example.com/evil", "https://user@remote.example.com", "javascript:alert(1)", ""] {
            assert_eq!(parse_reply(reply(bad).as_bytes()), None, "{bad}");
        }
        assert_eq!(parse_reply(br#"{"service":"other","v":1,"origin":"https://remote.example.com"}"#), None);
        assert_eq!(parse_reply(br#"{"service":"remote-dashboard","v":2,"origin":"https://remote.example.com"}"#), None);
        assert_eq!(parse_reply(b"not json"), None);
        let probe = probe();
        assert_eq!(probe.len(), 256);
        assert!(probe.starts_with(b"remote-discover/1"));
    }
}
