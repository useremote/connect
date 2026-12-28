//! Which dashboard this computer pairs with. The address comes from, in order:
//!
//! 1. `REMOTE_ORIGIN` at run time, for development. It fixes the address for that run.
//! 2. The address saved in connection.json by an earlier pairing.
//! 3. The pairing code from the dashboard's Add device, pasted or carried by a remote-host://pair link
//!    (pairing_code.rs). The window shows the address for confirmation before anything connects.
//!
//! No address is built into the app: each self-hoster runs their own dashboard. Every address must be https, or http
//! on this computer only (bridge::endpoint).
use crate::{bridge, pairing_code::PairingCode};
use std::time::{Duration, Instant};

/// A dashboard address reduced to its origin, or why it can't be used.
pub fn normalize(address: &str) -> Result<String, String> {
    bridge::endpoint(address, "/api/host")?;
    Ok(bridge::pin_loopback(address)?.origin().ascii_serialization())
}

/// `REMOTE_ORIGIN`, if set and usable. The window cannot change it.
pub fn runtime(value: Option<&str>) -> Option<String> {
    normalize(value?).ok()
}

/// An address as people know it. The link to a dashboard on this computer is http://127.0.0.1:<port>, which Remote
/// Server shows as localhost, over https when it has a certificate for it.
pub fn shown(origin: &str, https_here: bool) -> String {
    let port = reqwest::Url::parse(origin).ok().filter(|u| u.scheme() == "http" && u.host_str() == Some("127.0.0.1")).and_then(|u| u.port_or_known_default());
    let Some(port) = port else { return origin.to_owned() };
    let scheme = if https_here { "https" } else { "http" };
    reqwest::Url::parse(&format!("{scheme}://localhost:{port}")).map_or_else(|_| origin.to_owned(), |u| u.origin().ascii_serialization())
}

/// The status file is only a hint. It may suggest a port on IPv4 loopback for the
/// exact unpinned proxy origin. Both proofs and the confirmation use the new address.
pub fn on_this_pc(code: PairingCode) -> PairingCode {
    use std::io::Read;
    let status = || {
        let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        let file = std::fs::File::open(dir.join("Remote/dashboard/server-status.json")).ok()?;
        let meta = file.metadata().ok()?;
        // Managed servers refresh this every five seconds. Ignore a crash remnant.
        if !meta.is_file() || meta.len() > 16384 || meta.modified().ok()?.elapsed().ok()? > Duration::from_secs(30) {
            return None;
        }
        serde_json::from_reader(file.take(16384)).ok()
    };
    if code.pin.is_some() || !code.origin.starts_with("https://") { return code; }
    status().and_then(|info| local_code(&code, &info)).unwrap_or(code)
}

fn local_code(code: &PairingCode, info: &serde_json::Value) -> Option<PairingCode> {
    if code.pin.is_some() || info["mode"] != "proxy" || info["origin"] != code.named
        || !code.named.starts_with("https://") { return None; }
    let listen = info["listen"].as_str()?.strip_prefix("127.0.0.1:")?;
    let port = listen.parse::<std::num::NonZeroU16>().ok()?;
    let named = reqwest::Url::parse(&format!("http://localhost:{port}")).ok()?.origin().ascii_serialization();
    Some(PairingCode { origin: normalize(&named).ok()?, named, ..code.clone() })
}

/// How long the window has to confirm "Pair with <host>?" after a code is checked.
const CONFIRM_FOR: Duration = Duration::from_secs(120);

/// The one code waiting for the person's confirmation, by a random id. Pairing takes only the id, once, so it connects
/// exactly where the confirmation said, whatever else the window sends. The code itself never reaches the window.
static PENDING: std::sync::Mutex<Option<(String, PairingCode, Instant)>> = std::sync::Mutex::new(None);

/// Holds a checked code for confirmation and returns its id. A newer code replaces it.
pub fn hold_for_confirmation(code: PairingCode) -> Result<String, String> {
    let mut bytes = [0u8; 32];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| "Couldn't prepare the pairing.")?;
    let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some((id.clone(), code, Instant::now() + CONFIRM_FOR));
    Ok(id)
}

/// The code a confirmation id stands for, used up whether it matches or not, or None when wrong or expired.
pub fn confirmed(id: &str) -> Option<PairingCode> {
    let (held, code, until) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    (held == id && Instant::now() < until).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pairing_code::{parse, tests::{LOCAL, PINNED}};

    #[test]
    fn status_can_only_suggest_the_matching_proxy_on_loopback() {
        let code = parse(&crate::pairing_code::tests::encode("https://remote.example.com", [3; 16], None)).unwrap();
        let mut info = serde_json::json!({"mode":"proxy","origin":code.named,"listen":"127.0.0.1:5391"});
        let local = local_code(&code, &info).unwrap();
        assert_eq!(local.host(), "localhost:5391");
        assert_eq!(local.origin, "http://127.0.0.1:5391");
        assert_eq!(local.secret, code.secret);
        assert!(local_code(&PairingCode { pin: Some("pin".into()), ..code.clone() }, &info).is_none());
        for bad in ["evil.test:53", "127.0.0.1:0", "127.0.0.1:65536", "127.0.0.1:80@evil.test"] {
            info["listen"] = bad.into();
            assert!(local_code(&code, &info).is_none());
        }
        info["listen"] = "127.0.0.1:5391".into();
        info["origin"] = "https://other.example.com".into();
        assert!(local_code(&code, &info).is_none());
    }

    #[test]
    fn shows_the_address_remote_server_shows() {
        assert_eq!(shown("http://127.0.0.1:5173", true), "https://localhost:5173");
        assert_eq!(shown("http://127.0.0.1:5173", false), "http://localhost:5173");
        // Browsers leave out only the scheme's own port.
        assert_eq!(shown("http://127.0.0.1", true), "https://localhost:80");
        assert_eq!(shown("http://127.0.0.1:443", true), "https://localhost");
        // Any other address is what it is, whatever a dashboard says about localhost.
        assert_eq!(shown("https://remote.example.com", true), "https://remote.example.com");
        assert_eq!(shown("https://192.168.1.5:5173", true), "https://192.168.1.5:5173");
    }

    #[test]
    fn reads_runtime_address() {
        assert_eq!(runtime(None), None);
        assert_eq!(runtime(Some("http://localhost:5173")), Some("http://127.0.0.1:5173".into()));
        // An unusable address is ignored, never trusted: plain http off this computer, or a path.
        assert_eq!(runtime(Some("http://remote.example.com")), None);
        assert_eq!(runtime(Some("https://x.example.com/path")), None);
    }

    #[test]
    fn a_confirmation_is_one_use_and_bound_to_its_code() {
        let id = hold_for_confirmation(parse(PINNED).unwrap()).unwrap();
        assert_eq!(id.len(), 64);
        assert_eq!(confirmed("wrong"), None);
        assert_eq!(confirmed(&id), None, "a wrong id uses it up");
        let id = hold_for_confirmation(parse(PINNED).unwrap()).unwrap();
        let replaced = hold_for_confirmation(parse(LOCAL).unwrap()).unwrap();
        assert_ne!(id, replaced);
        assert_eq!(confirmed(&id), None, "a newer code replaces it");
        let again = hold_for_confirmation(parse(LOCAL).unwrap()).unwrap();
        assert_eq!(confirmed(&again).unwrap().origin, "http://127.0.0.1:5173");
        assert_eq!(confirmed(&again), None, "once");
    }
}
