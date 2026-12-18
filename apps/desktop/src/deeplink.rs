//! `remote-host://` links, which the dashboard offers and Windows hands to this app (the installer registers the
//! scheme for this user; a second launch forwards the link to the running copy, tray.rs).
//!
//! - `remote-host://pair?o=<origin>&c=<code>&p=<pin>`: pair with the dashboard at `o` using Add device's code `c`.
//!   `p`, when present, is the dashboard's certificate pin (tls.rs): the app then connects only to that key and sends
//!   the code over that connection, with no further proof needed.
//! - `remote-host://help?o=<origin>&c=<code>&p=<pin>`: opens temporary remote support. Its code may be a one-use link token.
//!
//! Anyone can make a link, and a web page can open one, so a link is only a suggestion, like a typed code: the window
//! shows "Pair with <host>?" and pairing takes only the one-use id that confirmation gives (dashboard.rs). Nothing
//! connects before that. Parsing is strict: exactly the known parameters, each once, a bare origin, a well-formed code
//! and pin, and nothing else.

use crate::{bridge, dashboard, tls};

/// What a link asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Pair,
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub action: Action,
    /// The dashboard's origin, as dashboard::normalize gives it.
    pub origin: String,
    /// The code as XXXXX-XXXXX.
    pub code: String,
    pub pin: Option<String>,
}

const SCHEME: &str = "remote-host";
/// Longer than any link the dashboard makes, short enough that nothing large is ever parsed.
const MAX_LENGTH: usize = 1024;
const INVALID: &str = "This link isn't a Remote Host link. Copy it again from the dashboard.";

/// Whether a command-line argument looks like one of these links, so it can be passed on.
pub fn is_link(arg: &str) -> bool {
    arg.len() <= MAX_LENGTH && arg.get(..SCHEME.len() + 3).is_some_and(|s| s.eq_ignore_ascii_case("remote-host://"))
}

pub fn parse(raw: &str) -> Result<Link, String> {
    let raw = raw.trim();
    if !is_link(raw) || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(INVALID.into());
    }
    let url = reqwest::Url::parse(raw).map_err(|_| INVALID)?;
    if url.scheme() != SCHEME || !url.username().is_empty() || url.password().is_some() || url.port().is_some()
        || url.fragment().is_some() || !matches!(url.path(), "" | "/") {
        return Err(INVALID.into());
    }
    let action = match url.host_str() {
        Some("pair") => Action::Pair,
        Some("help") => Action::Help,
        _ => return Err(INVALID.into()),
    };
    let (mut origin, mut code, mut pin) = (None, None, None);
    for (key, value) in url.query_pairs() {
        let slot = match key.as_ref() {
            "o" => &mut origin,
            "c" => &mut code,
            "p" => &mut pin,
            _ => return Err(INVALID.into()),
        };
        // Decoded values: the URL parser drops tabs and line breaks it meets later, so none may hide in them.
        if value.chars().any(|c| c.is_control() || c.is_whitespace()) || slot.replace(value.into_owned()).is_some() {
            return Err(INVALID.into());
        }
    }
    let origin = origin.ok_or(INVALID)?;
    // A bare origin only: no path, query or credentials, https or http on this computer.
    let parsed = reqwest::Url::parse(&origin).map_err(|_| INVALID)?;
    if parsed.path() != "/" || parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(INVALID.into());
    }
    let origin = dashboard::normalize(&origin)?;
    let raw_code = code.ok_or(INVALID)?;
    let code = if action == Action::Help && tls::valid_pin(&raw_code) {
        raw_code
    } else {
        bridge::format_code(&raw_code).ok_or(INVALID)?
    };
    let pin = match pin {
        None => None,
        Some(pin) if !tls::valid_pin(&pin) => return Err(INVALID.into()),
        Some(_) if !tls::pinnable(&origin) => return Err("Only a dashboard on this network can use its own certificate.".into()),
        Some(pin) => Some(pin),
    };
    Ok(Link { action, origin, code, pin })
}

/// The first link among command-line arguments, if any.
pub fn from_args(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().find(|a| is_link(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = "Z4VEFU0mgUOi6Zg4g2Izym0BnD_JrfVlIxQ3j9kU4DE";

    #[test]
    fn reads_pairing_links() {
        let link = parse(&format!("remote-host://pair?o=https%3A%2F%2F192.168.1.20%3A8443&c=K7QM2-XPA4R&p={PIN}")).unwrap();
        assert_eq!(link, Link { action: Action::Pair, origin: "https://192.168.1.20:8443".into(), code: "K7QM2-XPA4R".into(), pin: Some(PIN.into()) });
        // The dashboard's URLSearchParams spelling, a trailing slash, lower case code and no pin.
        let link = parse("REMOTE-HOST://pair/?o=https://remote.example.com&c=k7qm2xpa4r").unwrap();
        assert_eq!((link.origin.as_str(), link.code.as_str(), link.pin), ("https://remote.example.com", "K7QM2-XPA4R", None));
        let help = parse(&format!("remote-host://help?o=https://192.168.1.20:8443&c=K7QM2-XPA4R&p={PIN}")).unwrap();
        assert_eq!(help.action, Action::Help);
        assert_eq!(parse("remote-host://pair?o=http://localhost:5173&c=K7QM2-XPA4R").unwrap().origin, "http://127.0.0.1:5173");
    }

    #[test]
    fn a_support_link_accepts_a_separate_high_entropy_token() {
        let token = "Ab69_2".repeat(7) + "s";
        let query = format!("o=https://192.168.1.20:8443&c={token}&p={PIN}");
        let link = parse(&format!("remote-host://help?{query}")).unwrap();
        assert_eq!(link.action, Action::Help);
        assert_eq!(link.code, token);
        assert!(parse(&format!("remote-host://pair?{query}")).is_err());
    }

    #[test]
    fn refuses_anything_else() {
        let ok = format!("o=https://192.168.1.20:8443&c=K7QM2-XPA4R&p={PIN}");
        let bad = [
            String::new(),
            format!("https://pair?{ok}"),
            format!("remote-host://other?{ok}"),
            format!("remote-host://pair/extra?{ok}"),
            format!("remote-host://user@pair?{ok}"),
            format!("remote-host://pair:1?{ok}"),
            format!("remote-host://pair?{ok}#x"),
            format!("remote-host://pair?{ok}&x=1"),
            format!("remote-host://pair?{ok}&c=K7QM2-XPA4R"),
            format!("remote-host://pair?o=https://192.168.1.20:8443&c=K7QM2-XPA4R&p={PIN}&p={PIN}"),
            "remote-host://pair?c=K7QM2-XPA4R".into(),
            "remote-host://pair?o=https://192.168.1.20".into(),
            "remote-host://pair?o=https://192.168.1.20&c=K7QM2-XPA4".into(),
            "remote-host://pair?o=https://192.168.1.20&c=K7QM2-XPA4U".into(),
            "remote-host://pair?o=http://192.168.1.20&c=K7QM2-XPA4R".into(),
            "remote-host://pair?o=https://192.168.1.20/path&c=K7QM2-XPA4R".into(),
            "remote-host://pair?o=https://192.168.1.20/?x=1&c=K7QM2-XPA4R".into(),
            "remote-host://pair?o=https://a@192.168.1.20&c=K7QM2-XPA4R".into(),
            "remote-host://pair?o=javascript:alert(1)&c=K7QM2-XPA4R".into(),
            "remote-host://pair?o=https://192.168.1.20&c=K7QM2-XPA4R&p=short".into(),
            format!("remote-host://pair?o=https://192.168.1.20&c=K7QM2-XPA4R&p={PIN}="),
            format!("remote-host://pair?o=https://192.168.1.20&c=K7QM2-XPA4R&p={}", PIN.replace('_', "/")),
            format!("remote-host://pair?o=https://192.168.1.20%0a&c=K7QM2-XPA4R&p={PIN}"),
            format!("remote-host://pair?o=https://192.168.1.20&c=K7QM2-XPA4R%20&p={PIN}"),
            format!("remote-host://pair?o=https://192.168.1.20&c=K7QM2 XPA4R&p={PIN}"),
            format!("remote-host://pair?o=https://192.168.1.20&c=K7QM2-XPA4R\n&p={PIN}"),
            format!("remote-host://pair?o=https://192.168.1.20&c=K7QM2-XPA4R&p={PIN}&{}", "x".repeat(1100)),
        ];
        for link in bad {
            assert!(parse(&link).is_err(), "{link}");
        }
        // A pin is only for a dashboard on this network: a public name keeps needing a trusted certificate.
        assert!(parse(&format!("remote-host://pair?o=https://remote.example.com&c=K7QM2-XPA4R&p={PIN}")).unwrap_err().contains("this network"));
    }

    #[test]
    fn finds_links_among_arguments() {
        let args = ["--minimized".to_string(), "remote-host://pair?o=x".into()];
        assert_eq!(from_args(args).as_deref(), Some("remote-host://pair?o=x"));
        assert_eq!(from_args(["--set-level".to_string()]), None);
        assert!(!is_link(&format!("remote-host://{}", "x".repeat(1100))));
        assert!(is_link("Remote-Host://pair"));
        assert!(!is_link("remote-host:/pair") && !is_link("ré"));
    }
}
