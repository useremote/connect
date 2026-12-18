//! Which dashboard this computer pairs with. The address comes from, in order:
//!
//! 1. `REMOTE_ORIGIN` at run time, for development. It fixes the address for that run.
//! 2. The address saved in connection.json by an earlier pairing.
//! 3. LAN discovery: the window asks dashboards on the local network that have REMOTE_DISCOVERY=1 (apps/dashboard/
//!    server/discovery.ts), and the owner picks one.
//! 4. The code from the dashboard's Add device, which carries the address: `host[:port]/XXXXX-XXXXX`, such as
//!    `remote.example.com/K7QM2-XPA4R` or `localhost:5173/K7QM2-XPA4R`. https is implied, or http for localhost and
//!    127.0.0.1; a code may also spell the scheme out. The window shows the address for confirmation before it connects.
//!
//! No address is built into the app: each self-hoster runs their own dashboard. Every address must be https, or http
//! on this computer only (bridge::endpoint).
use crate::bridge;
use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

/// A dashboard address reduced to its origin, or why it can't be used.
pub fn normalize(address: &str) -> Result<String, String> {
    bridge::endpoint(address, "/api/host")?;
    Ok(bridge::pin_loopback(address)?.origin().ascii_serialization())
}

/// `REMOTE_ORIGIN`, if set and usable. The window cannot change it.
pub fn runtime(value: Option<&str>) -> Option<String> {
    normalize(value?).ok()
}

/// A pairing code the owner entered: the dashboard's origin when the code carries one, and the code as XXXXX-XXXXX.
/// `pin` is the dashboard's certificate pin when the code came in a link that carries one (deeplink.rs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingCode {
    pub origin: Option<String>,
    pub code: String,
    pub pin: Option<String>,
}

impl PairingCode {
    /// The code of a pairing link: its origin, code and pin, if it has one.
    pub fn from_link(link: crate::deeplink::Link) -> Self {
        Self { origin: Some(link.origin), code: link.code, pin: link.pin }
    }
}

/// Reads `host[:port]/XXXXX-XXXXX` from Add device, or a bare `XXXXX-XXXXX` for the dashboard already chosen.
pub fn parse_code(input: &str) -> Result<PairingCode, String> {
    const INVALID: &str = "Enter the code from the dashboard's Add device, such as remote.example.com/K7QM2-XPA4R.";
    let text = input.trim();
    let (address, code) = match text.rsplit_once('/') {
        Some((address, code)) => (Some(address.trim()), code),
        None => (None, text),
    };
    let code = bridge::format_code(code).ok_or(INVALID)?;
    let Some(address) = address else { return Ok(PairingCode { origin: None, code, pin: None }) };
    let address = if address.contains("://") {
        address.to_owned()
    } else {
        let host = address.rsplit_once(':').map_or(address, |(host, _)| host).to_ascii_lowercase();
        let scheme = if host == "localhost" || host == "127.0.0.1" { "http" } else { "https" };
        format!("{scheme}://{address}")
    };
    let url = reqwest::Url::parse(&address).map_err(|_| INVALID)?;
    if url.host_str().is_none_or(str::is_empty) || !url.username().is_empty() || url.password().is_some() || url.query().is_some()
        || url.fragment().is_some() || url.path() != "/" {
        return Err(INVALID.into());
    }
    Ok(PairingCode { origin: Some(normalize(&address)?), code, pin: None })
}

/// How long the window has to confirm "Pair with <host>?" after a code is checked.
const CONFIRM_FOR: Duration = Duration::from_secs(120);

/// The one code waiting for the owner's confirmation, by a random id. Pairing takes only the id, once, so it connects
/// exactly where the confirmation said, whatever else the window sends.
type PendingCode = std::sync::Mutex<Option<(String, PairingCode, Instant)>>;
static PENDING: PendingCode = std::sync::Mutex::new(None);
static SUPPORT: PendingCode = std::sync::Mutex::new(None);

/// Holds a checked code for confirmation and returns its id. A newer code replaces it.
pub fn hold_for_confirmation(code: PairingCode) -> Result<String, String> {
    hold(&PENDING, code)
}

pub fn hold_support(code: PairingCode) -> Result<String, String> {
    hold(&SUPPORT, code)
}

fn hold(pending: &PendingCode, code: PairingCode) -> Result<String, String> {
    let mut bytes = [0u8; 32];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| "Couldn't prepare the pairing.")?;
    let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    *pending.lock().unwrap() = Some((id.clone(), code, Instant::now() + CONFIRM_FOR));
    Ok(id)
}

/// The code a confirmation id stands for, used up whether it matches or not, or None when wrong or expired.
pub fn confirmed(id: &str) -> Option<PairingCode> {
    take(&PENDING, id)
}

pub fn confirmed_support(id: &str) -> Option<PairingCode> {
    take(&SUPPORT, id)
}

fn take(pending: &PendingCode, id: &str) -> Option<PairingCode> {
    let (held, code, until) = pending.lock().unwrap().take()?;
    (held == id && Instant::now() < until).then_some(code)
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
    fn reads_runtime_address() {
        assert_eq!(runtime(None), None);
        assert_eq!(runtime(Some("http://localhost:5173")), Some("http://127.0.0.1:5173".into()));
        // An unusable address is ignored, never trusted: plain http off this computer, or a path.
        assert_eq!(runtime(Some("http://remote.example.com")), None);
        assert_eq!(runtime(Some("https://x.example.com/path")), None);
    }

    #[test]
    fn reads_pairing_codes_with_and_without_an_address() {
        let code = |origin: Option<&str>| PairingCode { origin: origin.map(str::to_owned), code: "K7QM2-XPA4R".into(), pin: None };
        assert_eq!(parse_code("remote.example.com/K7QM2-XPA4R").unwrap(), code(Some("https://remote.example.com")));
        assert_eq!(parse_code(" Remote.Example.com:8443/k7qm2xpa4r ").unwrap(), code(Some("https://remote.example.com:8443")));
        assert_eq!(parse_code("localhost:5173/K7QM2-XPA4R").unwrap(), code(Some("http://127.0.0.1:5173")));
        assert_eq!(parse_code("127.0.0.1:5173/K7QM2-XPA4R").unwrap(), code(Some("http://127.0.0.1:5173")));
        assert_eq!(parse_code("https://localhost:8443/K7QM2-XPA4R").unwrap(), code(Some("https://localhost:8443")));
        assert_eq!(parse_code("K7QM2-XPA4R").unwrap(), code(None));
        for bad in ["", "remote.example.com", "remote.example.com/", "/K7QM2-XPA4R", "remote.example.com/K7QM2-XPA4", "http://remote.example.com/K7QM2-XPA4R",
            "a@remote.example.com/K7QM2-XPA4R", "remote.example.com/path/K7QM2-XPA4R", "remote.example.com?x=1/K7QM2-XPA4R",
            "ftp://remote.example.com/K7QM2-XPA4R", "192.168.1.5:5173/K7QM2-XPA4R".replace("192", "http://192").as_str()] {
            assert!(parse_code(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_confirmation_is_one_use_and_bound_to_its_code() {
        let code = parse_code("remote.example.com/K7QM2-XPA4R").unwrap();
        let id = hold_for_confirmation(code).unwrap();
        assert_eq!(id.len(), 64);
        assert_eq!(confirmed("wrong"), None);
        assert_eq!(confirmed(&id), None, "a wrong id uses it up");
        let id = hold_for_confirmation(parse_code("remote.example.com/K7QM2-XPA4R").unwrap()).unwrap();
        let replaced = hold_for_confirmation(parse_code("other.example.com/K7QM2-XPA4R").unwrap()).unwrap();
        assert_ne!(id, replaced);
        assert_eq!(confirmed(&id), None, "a newer code replaces it");
        let replaced_again = hold_for_confirmation(parse_code("other.example.com/K7QM2-XPA4R").unwrap()).unwrap();
        assert_eq!(confirmed(&replaced_again).unwrap().origin.as_deref(), Some("https://other.example.com"));
        assert_eq!(confirmed(&replaced_again), None, "once");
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
