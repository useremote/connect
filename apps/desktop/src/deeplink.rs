//! `remote-host://pair?k=<code>`: the link Add device's Pair on this device opens. The installer registers the scheme
//! for this user; a second launch forwards the link to the running copy (tray.rs). `k` is the same pairing code a
//! person can paste (pairing_code.rs).
//!
//! Any web page can open such a link, so a link is only a suggestion, like a pasted code: the window shows
//! "Pair with <host>?" and pairing takes only the one-use id that confirmation gives (dashboard.rs). Nothing connects
//! before that. Parsing is strict: exactly the one parameter, once, and a well-formed code.

use crate::pairing_code::{self, PairingCode};

const SCHEME: &str = "remote-host";
/// Longer than any link the dashboard makes, short enough that nothing large is ever parsed.
const MAX_LENGTH: usize = 1024;
const INVALID: &str = "This link isn't a Remote Connect pairing link. Get a new one from Add device in the dashboard.";

/// Whether a command-line argument looks like one of these links, so it can be passed on.
pub fn is_link(arg: &str) -> bool {
    arg.len() <= MAX_LENGTH && arg.get(..SCHEME.len() + 3).is_some_and(|s| s.eq_ignore_ascii_case("remote-host://"))
}

/// Reads a link exactly as Windows passed it: nothing around it, one `k`, and a code pairing_code::parse accepts.
pub fn parse(raw: &str) -> Result<PairingCode, String> {
    if !is_link(raw) || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(INVALID.into());
    }
    let url = reqwest::Url::parse(raw).map_err(|_| INVALID)?;
    if url.scheme() != SCHEME || url.host_str() != Some("pair") || !url.username().is_empty() || url.password().is_some()
        || url.port().is_some() || url.fragment().is_some() || !matches!(url.path(), "" | "/") {
        return Err(INVALID.into());
    }
    let mut code = None;
    for (key, value) in url.query_pairs() {
        // Decoded values: the URL parser drops tabs and line breaks it meets later, so none may hide in them.
        if key != "k" || value.chars().any(|c| c.is_control() || c.is_whitespace()) || code.replace(value.into_owned()).is_some() {
            return Err(INVALID.into());
        }
    }
    pairing_code::parse(&code.ok_or(INVALID)?)
}

/// The first link among command-line arguments, if any.
pub fn from_args(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().find(|a| is_link(a))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pairing_code::tests::{EC_PIN, LOCAL, PINNED};

    #[test]
    fn reads_pairing_links() {
        let code = parse(&format!("remote-host://pair?k={PINNED}")).unwrap();
        assert_eq!((code.origin.as_str(), code.pin.as_deref()), ("https://192.168.1.20:8443", Some(EC_PIN)));
        assert_eq!(code, pairing_code::parse(PINNED).unwrap(), "a link and a pasted code are the same code");
        // A trailing slash and the scheme in capitals, as Windows may pass them.
        assert_eq!(parse(&format!("REMOTE-HOST://pair/?k={LOCAL}")).unwrap().origin, "http://127.0.0.1:5173");
    }

    #[test]
    fn refuses_anything_else() {
        let bad = [
            String::new(),
            format!("https://pair?k={PINNED}"),
            format!("remote-host://help?k={PINNED}"),
            format!("remote-host://other?k={PINNED}"),
            format!("remote-host://pair/extra?k={PINNED}"),
            format!("remote-host://user@pair?k={PINNED}"),
            format!("remote-host://pair:1?k={PINNED}"),
            format!("remote-host://pair?k={PINNED}#x"),
            format!("remote-host://pair?k={PINNED}&x=1"),
            format!("remote-host://pair?k={PINNED}&k={PINNED}"),
            format!("remote-host://pair?K={PINNED}"),
            "remote-host://pair".into(),
            "remote-host://pair?k=".into(),
            format!("remote-host://pair?k={}", &PINNED[..PINNED.len() - 1]),
            format!("remote-host://pair?k={PINNED}%0a"),
            format!("remote-host://pair?k=%20{PINNED}"),
            format!("remote-host://pair?k={PINNED}\n"),
            format!("remote-host://pair?k={PINNED}&{}", "x".repeat(1100)),
            // The old link shape, with the address and a short code in the clear.
            format!("remote-host://pair?o=https%3A%2F%2F192.168.1.20%3A8443&c=K7QM2-XPA4R&p={EC_PIN}"),
        ];
        for link in bad {
            assert!(parse(&link).is_err(), "{link}");
        }
    }

    #[test]
    fn finds_links_among_arguments() {
        let args = ["--minimized".to_string(), "remote-host://pair?k=x".into()];
        assert_eq!(from_args(args).as_deref(), Some("remote-host://pair?k=x"));
        assert_eq!(from_args(["--set-level".to_string()]), None);
        assert!(!is_link(&format!("remote-host://{}", "x".repeat(1100))));
        assert!(is_link("Remote-Host://pair"));
        assert!(!is_link("remote-host:/pair") && !is_link("ré"));
    }
}
