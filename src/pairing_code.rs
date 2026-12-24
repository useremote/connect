//! The pairing code from the dashboard's Add device, `RMT1-<base64url>` (the dashboard writes it; the
//! same codes are in protocol/protocol.json). After the prefix: one flags byte (bit 0: a certificate pin follows; every other bit zero),
//! the 16-byte one-time secret, the 32-byte pin when flagged, the dashboard's origin in ASCII, and the first 4 bytes of
//! the SHA-256 of everything before them.
//!
//! Anyone can make a code, so a code is only a suggestion: parsing is strict, the window asks "Pair with <host>?"
//! before anything connects (dashboard.rs holds the code for that one confirmation), and the secret never leaves this
//! app. It proves itself with an HMAC (tls.rs `enroll_id`) and stays out of the window, logs and files.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

pub const PREFIX: &str = "RMT1-";
const SECRET: usize = 16;
const PIN: usize = 32;
const CHECK: usize = 4;
const MAX_ORIGIN: usize = 255;
/// The longest code the format allows. Anything longer is refused before it is decoded.
pub const MAX_LENGTH: usize = PREFIX.len() + (1 + SECRET + PIN + MAX_ORIGIN + CHECK).div_ceil(3) * 4;
const INVALID: &str = "This isn't a whole pairing code. Copy it again from Add device in the dashboard.";

#[derive(Clone, PartialEq, Eq)]
pub struct PairingCode {
    /// The origin as the code spells it: the HMAC is bound to exactly this text.
    pub named: String,
    /// The same origin as this app connects to it (dashboard::normalize).
    pub origin: String,
    pub secret: [u8; SECRET],
    /// The dashboard's certificate pin (tls.rs), only for a dashboard on this network.
    pub pin: Option<String>,
}

/// Never shows the secret, so a code can't leak into a log or panic message.
impl std::fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingCode").field("origin", &self.origin).field("pin", &self.pin).finish_non_exhaustive()
    }
}

impl PairingCode {
    /// The host and port the confirmation names: "Pair with <host>?".
    pub fn host(&self) -> String {
        reqwest::Url::parse(&self.named).ok().and_then(|u| u.host_str().map(|h| match u.port() {
            Some(port) => format!("{h}:{port}"),
            None => h.to_owned(),
        })).unwrap_or_else(|| self.origin.clone())
    }
}

/// Reads a code pasted in the window or carried by a link. Whitespace around it is ignored; nothing else is.
pub fn parse(input: &str) -> Result<PairingCode, String> {
    let text = input.trim();
    if text.len() > MAX_LENGTH || !text.starts_with(PREFIX) {
        return Err(INVALID.into());
    }
    let encoded = &text[PREFIX.len()..];
    if encoded.is_empty() || !encoded.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(INVALID.into());
    }
    let bytes = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| INVALID)?;
    // One spelling per code: trailing bits that decoding ignores would let two strings mean the same thing.
    if URL_SAFE_NO_PAD.encode(&bytes) != encoded {
        return Err(INVALID.into());
    }
    let flags = *bytes.first().ok_or(INVALID)?;
    if flags & !1 != 0 {
        return Err("This pairing code is from a newer dashboard. Update Remote Connect.".into());
    }
    let origin_at = 1 + SECRET + if flags == 1 { PIN } else { 0 };
    if bytes.len() < origin_at + 1 + CHECK {
        return Err(INVALID.into());
    }
    let (body, check) = bytes.split_at(bytes.len() - CHECK);
    if Sha256::digest(body)[..CHECK] != *check {
        return Err(INVALID.into());
    }
    let named = std::str::from_utf8(&body[origin_at..]).map_err(|_| INVALID)?;
    if named.len() > MAX_ORIGIN || !named.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(INVALID.into());
    }
    // A bare origin: no path, query, fragment or credentials. normalize then allows only https, or http on this computer.
    let url = reqwest::Url::parse(named).map_err(|_| INVALID)?;
    if url.path() != "/" || named.ends_with('/') || url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return Err(INVALID.into());
    }
    let origin = crate::dashboard::normalize(named)?;
    let mut secret = [0u8; SECRET];
    secret.copy_from_slice(&body[1..1 + SECRET]);
    let pin = (flags == 1).then(|| URL_SAFE_NO_PAD.encode(&body[1 + SECRET..origin_at]));
    if pin.is_some() && !crate::tls::pinnable(&origin) {
        return Err("Only a dashboard on this network can use its own certificate. Ask for a certificate Windows trusts.".into());
    }
    Ok(PairingCode { named: named.to_owned(), origin, secret, pin })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const EC_PIN: &str = "Z4VEFU0mgUOi6Zg4g2Izym0BnD_JrfVlIxQ3j9kU4DE";
    /// Made by the dashboard with the secret 0..15. The same codes are in protocol/protocol.json.
    pub const PINNED: &str = "RMT1-AQABAgMEBQYHCAkKCwwNDg9nhUQVTSaBQ6LpmDiDYjPKbQGcP8mt9WUjFDeP2RTgMWh0dHBzOi8vMTkyLjE2OC4xLjIwOjg0NDPjBZo2";
    pub const LOCAL: &str = "RMT1-AAABAgMEBQYHCAkKCwwNDg9odHRwOi8vbG9jYWxob3N0OjUxNzOIrFmB";

    /// A code as the dashboard would write it, for tests that play the dashboard.
    pub fn encode(origin: &str, secret: [u8; 16], pin: Option<&str>) -> String {
        let mut body = vec![u8::from(pin.is_some())];
        body.extend_from_slice(&secret);
        if let Some(pin) = pin { body.extend(URL_SAFE_NO_PAD.decode(pin).unwrap()); }
        body.extend_from_slice(origin.as_bytes());
        let check = Sha256::digest(&body);
        body.extend_from_slice(&check[..4]);
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(body))
    }

    #[test]
    fn codes_match_the_protocol_folder() {
        let shared = &crate::shared_protocol()["pairing"];
        assert_eq!(shared["codePrefix"], PREFIX);
        for (name, size) in [("secretBytes", SECRET), ("pinBytes", PIN), ("checkBytes", CHECK), ("originMaxBytes", MAX_ORIGIN)] {
            assert_eq!(shared[name], size, "{name}");
        }
        assert_eq!((&shared["pinned"]["code"], &shared["pinned"]["pin"], &shared["local"]["code"]), (&PINNED.into(), &EC_PIN.into(), &LOCAL.into()));
        for (code, name) in [(PINNED, "pinned"), (LOCAL, "local")] {
            let code = parse(code).unwrap();
            assert_eq!(shared[name]["origin"], code.named);
            assert_eq!(shared["secret"], code.secret.iter().map(|b| format!("{b:02x}")).collect::<String>());
        }
    }

    #[test]
    fn reads_codes_the_dashboard_writes() {
        let code = parse(PINNED).unwrap();
        assert_eq!(code.origin, "https://192.168.1.20:8443");
        assert_eq!(code.named, "https://192.168.1.20:8443");
        assert_eq!(code.secret, core::array::from_fn::<u8, 16, _>(|i| i as u8));
        assert_eq!(code.pin.as_deref(), Some(EC_PIN));
        assert_eq!(code.host(), "192.168.1.20:8443");
        let local = parse(&format!("  {LOCAL}\n")).unwrap();
        assert_eq!((local.named.as_str(), local.origin.as_str(), local.pin.as_deref()), ("http://localhost:5173", "http://127.0.0.1:5173", None));
        assert_eq!(local.host(), "localhost:5173");
        assert_eq!(encode("https://192.168.1.20:8443", code.secret, Some(EC_PIN)), PINNED);
        assert!(!format!("{code:?}").contains("secret"), "the secret never reaches a log");
    }

    #[test]
    fn any_changed_character_is_refused() {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        for i in PREFIX.len()..PINNED.len() {
            let mut bytes = PINNED.as_bytes().to_vec();
            let at = ALPHABET.iter().position(|&c| c == bytes[i]).unwrap();
            bytes[i] = ALPHABET[(at + 1) % 64];
            let changed = String::from_utf8(bytes).unwrap();
            assert!(parse(&changed).is_err(), "changed at {i}: {changed}");
        }
        for cut in PREFIX.len()..PINNED.len() {
            assert!(parse(&PINNED[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn refuses_anything_but_one_well_formed_code() {
        let secret = [7u8; 16];
        let long = format!("https://{}.local", "a".repeat(250));
        let bad = [
            String::new(), "RMT1-".into(), "rmt1-".to_string() + &PINNED[5..], "RMT2-".to_string() + &PINNED[5..], PINNED.replace('-', ":"),
            format!("{PINNED}="), format!("{PINNED} {PINNED}"), format!("{PINNED}\u{0}"), format!("x{PINNED}"), "RMT1-".to_string() + &"A".repeat(MAX_LENGTH),
            PINNED.replacen('A', "+", 1), PINNED.replacen('A', "/", 1),
            encode("https://192.168.1.20/path", secret, None), encode("https://192.168.1.20/", secret, None),
            encode("https://192.168.1.20?x=1", secret, None), encode("https://user@192.168.1.20", secret, None),
            encode("http://192.168.1.20", secret, None), encode("javascript:alert(1)", secret, None), encode("ftp://192.168.1.20", secret, None),
            encode("https://192.168.1.20 ", secret, None), encode("https://\u{e9}.local", secret, None), encode(&long, secret, None),
            encode("", secret, None),
        ];
        for code in bad {
            assert!(parse(&code).is_err(), "{code}");
        }
        // A pin is only for a dashboard on this network: a public name keeps needing a trusted certificate.
        assert!(parse(&encode("https://remote.example.com", secret, Some(EC_PIN))).unwrap_err().contains("this network"));
        assert_eq!(parse(&encode("https://remote.example.com", secret, None)).unwrap().pin, None);
        // Flags from a newer format say so.
        let mut newer = URL_SAFE_NO_PAD.decode(&LOCAL[5..]).unwrap();
        newer[0] = 2;
        let len = newer.len();
        let check = Sha256::digest(&newer[..len - 4]);
        newer[len - 4..].copy_from_slice(&check[..4]);
        assert!(parse(&format!("RMT1-{}", URL_SAFE_NO_PAD.encode(newer))).unwrap_err().contains("newer"));
    }

    #[test]
    fn survives_arbitrary_input() {
        // Fuzz-like: random bytes, random base64url and random codes with a valid check never panic.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
        for _ in 0..4000 {
            let len = (next() % 200) as usize;
            let raw: Vec<u8> = (0..len).map(|_| (next() % 256) as u8).collect();
            let _ = parse(&String::from_utf8_lossy(&raw));
            let _ = parse(&format!("RMT1-{}", URL_SAFE_NO_PAD.encode(&raw)));
            let mut body = raw.clone();
            let check = Sha256::digest(&body);
            body.extend_from_slice(&check[..4]);
            if let Ok(code) = parse(&format!("RMT1-{}", URL_SAFE_NO_PAD.encode(&body))) {
                assert!(code.origin.starts_with("https://") || code.origin.starts_with("http://127.0.0.1"), "{}", code.origin);
            }
        }
    }
}
