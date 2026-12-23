//! Takes names, addresses and secrets out of text before it is logged or copied (log.rs, report.rs).
//!
//! Two ways at once. Names this app has met (this computer's, the Windows user's, viewers', the dashboard's) are
//! remembered and replaced wherever they stand as whole words. Anything shaped like an address, an email, a user
//! folder or a key is replaced whatever it says.
use std::{net::IpAddr, sync::Mutex};

static NAMES: Mutex<Vec<(String, &'static str)>> = Mutex::new(Vec::new());
/// The oldest names are forgotten beyond this many.
const NAMES_MAX: usize = 256;

pub const USER: &str = "<windows user>";
pub const DEVICE: &str = "<this computer>";
pub const PERSON: &str = "<person>";
pub const ADDRESS: &str = "<address>";
const EMAIL: &str = "<email>";
const SECRET: &str = "<secret>";

/// Remembers a name to replace. Call when a name first shows up, before anything about it can be logged.
pub fn remember(name: &str, placeholder: &'static str) {
    let name = name.trim();
    if name.is_empty() { return; }
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if names.iter().any(|(n, _)| n == name) { return; }
    if names.len() >= NAMES_MAX { names.remove(0); }
    names.push((name.to_owned(), placeholder));
    // The longest first, so "Ada Lovelace" goes before "Ada".
    names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
}

/// `text` without names, addresses, emails or anything that looks like a secret.
pub fn redact(text: &str) -> String {
    let names = NAMES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // Names first: one may contain spaces or stand inside a path. Then user folders, whoever they belong to.
    let text = names.iter().fold(text.to_owned(), |text, (name, placeholder)| replace_word(&text, name, placeholder));
    words(&user_folders(&text))
}

/// Replaces `name` where no letter or digit touches it. Names of one or two letters only in their own case, so a
/// viewer called "A" doesn't take every article with them.
fn replace_word(text: &str, name: &str, placeholder: &str) -> String {
    let fold = |s: &str| if name.chars().count() < 3 { s.to_owned() } else { s.to_lowercase() };
    let wanted = fold(name);
    let mut out = String::with_capacity(text.len());
    let mut before = None::<char>;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let end = rest.char_indices().map(|(i, _)| i).chain([rest.len()]).nth(name.chars().count());
        let hit = end.filter(|&end| {
            !before.is_some_and(char::is_alphanumeric) && fold(&rest[..end]) == wanted
                && !rest[end..].chars().next().is_some_and(char::is_alphanumeric)
        });
        if let Some(end) = hit {
            out.push_str(placeholder);
            before = Some('>');
            rest = &rest[end..];
        } else {
            out.push(c);
            before = Some(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// `C:\Users\<name>` with any name, which may hold spaces.
fn user_folders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // ASCII lowercase keeps every byte position.
    while let Some(at) = rest.to_ascii_lowercase().replace('\\', "/").find("/users/") {
        let start = at + "/users/".len();
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(['\\', '/', '"', '\'', '\n', ':', '|', '<']).unwrap_or(rest.len());
        if end > 0 {
            out.push_str(USER);
            rest = &rest[end..];
        }
    }
    out + rest
}

/// Replaces words shaped like an address, an email or a key.
fn words(text: &str) -> String {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '.' | ':' | '-' | '_' | '@' | '/' | '[' | ']' | '%' | '+' | '=' | '?' | '&' | '#' | '~');
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    for c in text.chars().chain(['\0']) {
        if part(c) { word.push(c); continue; }
        out.push_str(&judge(&word));
        word.clear();
        if c != '\0' { out.push(c); }
    }
    out
}

fn judge(word: &str) -> String {
    let core = word.trim_end_matches(['.', ':', '?', '/', '-']);
    let tail = &word[core.len()..];
    let placeholder = if core.contains("://") || address(core) { ADDRESS }
        else if core.contains('@') { EMAIL }
        else if secret(core) { SECRET }
        else { return word.to_owned() };
    format!("{placeholder}{tail}")
}

/// An IP address, a hardware address, or a host name with a dot in it, any of them with a port or a path.
fn address(word: &str) -> bool {
    let host = word.split('/').next().unwrap_or_default();
    let bare = host.trim_start_matches('[');
    let bare = bare.split(']').next().unwrap_or_default().split('%').next().unwrap_or_default();
    if bare.parse::<IpAddr>().is_ok() || host.rsplit_once(':').is_some_and(|(h, _)| h.parse::<IpAddr>().is_ok()) { return true; }
    let hardware = |separator: char| {
        let parts: Vec<&str> = host.split(separator).collect();
        parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    if hardware(':') || hardware('-') { return true; }
    let name = host.split(':').next().unwrap_or_default();
    let Some((first, last)) = name.rsplit_once('.') else {
        // One label with a port: "SERVER:5173". A time such as 12:30 has digits only.
        return host.split_once(':').is_some_and(|(h, port)| !h.is_empty() && h.bytes().any(|b| b.is_ascii_alphabetic())
            && port.parse::<u16>().is_ok());
    };
    // Program and settings files, and versions such as 1.2.0-dev.4, aren't addresses.
    const FILES: [&str; 14] = ["exe", "dll", "json", "log", "txt", "ps1", "inf", "cat", "sys", "xml", "rs", "cpp", "nsi", "lnk"];
    let labels = !first.is_empty() && !last.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'));
    labels && last.chars().any(char::is_alphabetic) && !FILES.contains(&last.to_ascii_lowercase().as_str())
}

/// A long run of letters and digits, such as a credential, a pairing code, a pin or a session id.
fn secret(word: &str) -> bool {
    let letters = word.chars().filter(|c| c.is_ascii_alphanumeric()).count();
    word.split(['/', '.', ':', '=']).any(|part| part.len() >= 20 && part.bytes().any(|b| b.is_ascii_digit()) && part.bytes().any(|b| b.is_ascii_alphabetic()))
        || (letters >= 24 && !word.contains(['-', '/', '.']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_go_wherever_they_stand_alone() {
        remember("Zoë Quimby", PERSON);
        remember("QUIMBY-DESK", DEVICE);
        remember("zq", USER);
        assert_eq!(redact("zoë quimby connected to Quimby-Desk."), "<person> connected to <this computer>.");
        assert_eq!(redact("QUIMBY-DESKTOP"), "QUIMBY-DESKTOP", "part of another word stays");
        assert_eq!(redact("zq and ZQ and zqx"), "<windows user> and ZQ and zqx", "short names in their own case only");
        assert_eq!(redact("Zoë Quimby"), PERSON);
    }

    #[test]
    fn addresses_emails_and_keys_go_whatever_they_say() {
        for text in ["https://remote.example.com:8443/path?x=1", "192.168.1.20", "192.168.1.20:8443", "fe80::1%12", "[::1]:5173", "00-11-22-AA-BB-CC",
            "00:11:22:aa:bb:cc", "remote.example.com", "desk.local:8443", "SERVER:5173", "ws://127.0.0.1:5173"] {
            assert_eq!(redact(&format!("Nothing answers at {text}.")), "Nothing answers at <address>.", "{text}");
        }
        assert_eq!(redact("someone@example.com signed in"), "<email> signed in");
        for key in ["0123456789abcdef0123456789abcdef", "aFnvTDhS2ZHC3JKqCyGlTRfxhYLVopHL3I0eKFxlAts", "ghp_a1b2c3d4e5f6a7b8c9d0e1f2"] {
            assert_eq!(redact(&format!("key {key}")), "key <secret>");
        }
        assert_eq!(redact(r#"Couldn't open "C:\Users\Some One\AppData\x.json""#), r#"Couldn't open "C:\Users\<windows user>\AppData\x.json""#);
        assert_eq!(redact("C:/Users/kim/x.json"), "C:/Users/<windows user>/x.json");
        assert_eq!(redact(r"c:\users\kim and C:\Users\lou\x"), r"c:\users\<windows user>:\Users\<windows user>\x", "to the next separator when unquoted");
    }

    #[test]
    fn ordinary_words_stay() {
        for text in ["Remote Connect 0.1.0-dev.15 on Windows 11 Pro 24H2", "remote-engine.exe is missing. Run the installer again.",
            "2026-12-22 05:37:12 dashboard connected", "code 0x80070005, 12% of 1920x1080", "Port 5173 answers.", "host-policy.json"] {
            assert_eq!(redact(text), text);
        }
    }
}
