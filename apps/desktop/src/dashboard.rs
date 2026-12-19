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

/// Drops a code waiting for confirmation: the person chose Cancel.
pub fn cancel_confirmation() {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pairing_code::{parse, tests::{LOCAL, PINNED}};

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
        let cancelled = hold_for_confirmation(parse(LOCAL).unwrap()).unwrap();
        cancel_confirmation();
        assert_eq!(confirmed(&cancelled), None);
    }
}
