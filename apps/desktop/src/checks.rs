//! Run tests and Fix issues in the window: what stands between this computer and its dashboard, and the repairs
//! the person here can make. Every result has the shape the dashboard and Remote Server use too:
//! `{ id, area, title, status: pass|warn|fail|skip, detail, fix?: { id, label, needsConfirmation, needsAdmin } }`.
//!
//! The tests only read: they resolve and connect to the dashboard (a TLS handshake, and one request without
//! credentials whose answer names the time), and look at this app's own state. Fixes change only this computer, and those that end something ask first in the window.
use crate::{level::Level, tls};
use serde::Serialize;
use std::{
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Pass,
    Warn,
    Fail,
    Skip,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fix {
    pub id: &'static str,
    pub label: &'static str,
    pub needs_confirmation: bool,
    pub needs_admin: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: &'static str,
    pub area: &'static str,
    pub title: &'static str,
    pub status: Outcome,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

fn check(id: &'static str, area: &'static str, title: &'static str, status: Outcome, detail: impl Into<String>) -> Check {
    Check { id, area, title, status, detail: detail.into(), fix: None }
}

pub const RECONNECT: Fix = Fix { id: "reconnect", label: "Reconnect", needs_confirmation: false, needs_admin: false };
pub const RESTART_ENGINE: Fix = Fix { id: "restart-engine", label: "Restart sharing", needs_confirmation: false, needs_admin: false };
pub const CLEAR_PAIRING: Fix = Fix { id: "clear-pairing", label: "Forget this pairing", needs_confirmation: true, needs_admin: false };
pub const UNLOCK: Fix = Fix { id: "unlock", label: "Unlock", needs_confirmation: true, needs_admin: false };

/// What the dashboard check found, for the checks that depend on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Unknown,
    Reached,
    Unreachable,
    WrongKey,
}

const TIMEOUT: Duration = Duration::from_secs(5);

/// Resolves, connects and shakes hands with the dashboard. Blocking: run it off the main thread.
pub fn dashboard(origin: Option<&str>, pin: Option<&str>) -> (Vec<Check>, Reach) {
    const AREA: &str = "Dashboard";
    let Some(origin) = origin else {
        return (vec![check("dashboard-address", AREA, "Dashboard address", Outcome::Warn, "No dashboard chosen yet. Select Pair to find yours.")], Reach::Unknown);
    };
    let Ok(url) = reqwest::Url::parse(origin) else {
        return (vec![check("dashboard-address", AREA, "Dashboard address", Outcome::Fail, "The saved address can't be read. Pair again.")], Reach::Unknown);
    };
    let (Some(host), Some(port)) = (url.host_str().map(|h| h.trim_start_matches('[').trim_end_matches(']').to_owned()), url.port_or_known_default()) else {
        return (vec![check("dashboard-address", AREA, "Dashboard address", Outcome::Fail, "The saved address can't be read. Pair again.")], Reach::Unknown);
    };
    let mut out = Vec::new();
    let addresses: Vec<SocketAddr> = match (host.as_str(), port).to_socket_addrs() {
        Ok(found) => found.collect(),
        Err(_) => vec![],
    };
    if addresses.is_empty() {
        out.push(check("dashboard-dns", AREA, "Find the dashboard", Outcome::Fail, format!("{host} can't be found. Check the address and this computer's network.")));
        return (out, Reach::Unreachable);
    }
    out.push(check("dashboard-dns", AREA, "Find the dashboard", Outcome::Pass, format!("{host} found.")));
    let Some(stream) = addresses.iter().find_map(|a| TcpStream::connect_timeout(a, TIMEOUT).ok()) else {
        out.push(check("dashboard-tcp", AREA, "Connect to the dashboard", Outcome::Fail,
            format!("Nothing answers on port {port}. Check that the dashboard is running and that its firewall allows this network.")));
        return (out, Reach::Unreachable);
    };
    out.push(check("dashboard-tcp", AREA, "Connect to the dashboard", Outcome::Pass, format!("Port {port} answers.")));
    if url.scheme() != "https" {
        out.push(check("dashboard-tls", AREA, "Secure connection", Outcome::Skip, "This computer's own dashboard, without encryption."));
        return (out, Reach::Reached);
    }
    let shaken = handshake(stream, &host);
    if let Ok((_, Some(ahead))) = &shaken {
        out.push(match wrong_clock(*ahead) {
            Some(problem) => check("clock", AREA, "Date and time", Outcome::Fail, problem),
            None => check("clock", AREA, "Date and time", Outcome::Pass, "This computer and the dashboard agree."),
        });
    }
    match shaken {
        Err(problem) => {
            out.push(check("dashboard-tls", AREA, "Secure connection", Outcome::Fail, problem));
            (out, Reach::Unreachable)
        }
        Ok((seen, _)) => match pin {
            Some(pin) if tls::same(pin, &seen.pin) => {
                out.push(check("dashboard-tls", AREA, "Secure connection", Outcome::Pass, "The dashboard holds the certificate key this computer paired with."));
                (out, Reach::Reached)
            }
            Some(_) => {
                out.push(Check { fix: Some(CLEAR_PAIRING), ..check("dashboard-tls", AREA, "Secure connection", Outcome::Fail,
                    "The dashboard's certificate key changed since this computer paired, so it won't connect. If you replaced the certificate, forget this pairing and pair again. Otherwise someone may be in the way.") });
                (out, Reach::WrongKey)
            }
            None if seen.trusted => {
                out.push(check("dashboard-tls", AREA, "Secure connection", Outcome::Pass, "Windows trusts the dashboard's certificate."));
                (out, Reach::Reached)
            }
            None if tls::pinnable(origin) => {
                out.push(check("dashboard-tls", AREA, "Secure connection", Outcome::Warn,
                    "The dashboard uses its own certificate. Pair with the code or link from its Add device, which checks it."));
                (out, Reach::Reached)
            }
            None => {
                out.push(check("dashboard-tls", AREA, "Secure connection", Outcome::Fail,
                    "Windows doesn't trust the dashboard's certificate. A dashboard with a public address needs a trusted certificate."));
                (out, Reach::Unreachable)
            }
        },
    }
}

/// How far this computer's clock is ahead of the dashboard's, in seconds. None when it gave no time. The connection
/// isn't trusted yet, so this only words a message.
pub fn clock_ahead(origin: &str) -> Option<i64> {
    let url = reqwest::Url::parse(origin).ok().filter(|u| u.scheme() == "https")?;
    let host = url.host_str()?.trim_start_matches('[').trim_end_matches(']').to_owned();
    let stream = (host.as_str(), url.port_or_known_default()?).to_socket_addrs().ok()?.find_map(|a| TcpStream::connect_timeout(&a, TIMEOUT).ok())?;
    handshake(stream, &host).ok()?.1
}

/// What to tell someone whose clock is off by enough to matter.
pub fn wrong_clock(ahead: i64) -> Option<String> {
    let off = ahead.unsigned_abs();
    let amount = match off {
        0..300 => return None,
        300..7200 => format!("{} minutes", off / 60),
        7200..172_800 => format!("{} hours", off / 3600),
        _ => format!("{} days", off / 86_400),
    };
    Some(format!("This computer's clock is {amount} {} the dashboard's. Check the date and time in Windows Settings.", if ahead > 0 { "ahead of" } else { "behind" }))
}

/// The time in an HTTP answer's Date header ("Tue, 22 Dec 2026 05:37:12 GMT") as seconds since 1970.
fn http_date(answer: &str) -> Option<i64> {
    let value = answer.lines().take_while(|l| !l.is_empty())
        .find_map(|l| l.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("date")))?.1;
    let mut parts = value.split_whitespace().skip(1);
    let day: i64 = parts.next()?.parse().ok().filter(|d| (1..=31).contains(d))?;
    let name = parts.next()?;
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|m| *m == name)? as i64 + 1;
    let year: i64 = parts.next()?.parse().ok().filter(|y| (1970..=9999).contains(y))?;
    let mut time = parts.next()?.split(':').map(|n| n.parse::<i64>().ok().filter(|n| (0..=60).contains(n)));
    let (h, m, s) = (time.next()??, time.next()??, time.next()??);
    // Days since 1970, with the year starting in March so a leap day comes last.
    let (y, shifted) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * shifted + 2) / 5 + day - 1 - 719_468;
    Some(days * 86_400 + h * 3600 + m * 60 + s)
}

/// A TLS handshake that records the server's key and whether Windows trusts it, then one request without credentials
/// for how far this computer's clock is ahead of the server's.
fn handshake(mut stream: TcpStream, host: &str) -> Result<(tls::Seen, Option<i64>), String> {
    let seen = Arc::new(Mutex::new(None));
    let config = tls::capturing_config(seen.clone())?;
    let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| "The dashboard's address isn't a valid name.")?;
    let mut connection = rustls::ClientConnection::new(config, name).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(TIMEOUT));
    let _ = stream.set_write_timeout(Some(TIMEOUT));
    while connection.is_handshaking() {
        if connection.complete_io(&mut stream).is_err() {
            return Err("The secure connection failed. The address may point at something other than the dashboard.".into());
        }
    }
    let mut answer = Vec::new();
    {
        use std::io::{Read, Write};
        let mut tls = rustls::Stream::new(&mut connection, &mut stream);
        let asked = tls.write_all(b"HEAD / HTTP/1.1\r\nHost: dashboard\r\nConnection: close\r\n\r\n");
        let mut chunk = [0; 2048];
        while asked.is_ok() && answer.len() < 16_384 && !answer.windows(4).any(|w| w == b"\r\n\r\n") {
            match tls.read(&mut chunk) { Ok(n @ 1..) => answer.extend_from_slice(&chunk[..n]), _ => break }
        }
    }
    connection.send_close_notify();
    let _ = connection.complete_io(&mut stream);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let ahead = http_date(&String::from_utf8_lossy(&answer)).map(|theirs| now - theirs);
    let seen = seen.lock().unwrap().take().ok_or("The dashboard sent no certificate.")?;
    Ok((seen, ahead))
}

/// What this app knows about itself, for the local checks.
pub struct Facts {
    pub has_dashboard: bool,
    pub paired: bool,
    pub connected: bool,
    pub held: bool,
    pub locked: bool,
    pub running: bool,
    pub problem: Option<String>,
    pub engine_present: bool,
    /// From `remote-engine probe`: None until it answered.
    pub encoders: Option<bool>,
    /// vdd::vdd_status.
    pub driver: &'static str,
    pub level: Level,
    pub level_saved: Level,
    /// Whether the last update check offered an update: None before any check.
    pub update: Option<bool>,
}

pub fn local(f: &Facts, reach: Reach) -> Vec<Check> {
    let mut out = Vec::new();
    out.push(if f.paired {
        check("credential", "Pairing", "Paired", Outcome::Pass, "This computer has its credential for the dashboard.")
    } else if f.has_dashboard {
        check("credential", "Pairing", "Paired", Outcome::Warn, "This computer isn't paired. Select Pair on Home.")
    } else {
        check("credential", "Pairing", "Paired", Outcome::Skip, "Choose a dashboard first.")
    });
    // Paired, but the dashboard can't be reached: the person here may want to start over. A changed key offers the
    // same fix on the dashboard check itself.
    if f.paired && reach == Reach::Unreachable {
        if let Some(c) = out.last_mut() { c.fix = Some(CLEAR_PAIRING); }
    }
    out.push(if f.locked {
        Check { fix: Some(UNLOCK), ..check("emergency-lock", "Access", "Emergency lock", Outcome::Warn, "The emergency lock is on: no one can connect until you unlock it.") }
    } else {
        check("emergency-lock", "Access", "Emergency lock", Outcome::Pass, "Off.")
    });
    out.push(if !f.paired {
        check("link", "Dashboard", "Link to the dashboard", Outcome::Skip, "Not paired.")
    } else if f.locked {
        check("link", "Dashboard", "Link to the dashboard", Outcome::Skip, "Down while the emergency lock is on.")
    } else if f.held {
        // Someone here chose Disconnect: no fix, so Fix issues never undoes it.
        check("link", "Dashboard", "Link to the dashboard", Outcome::Warn, "Disconnected on this computer. Choose Reconnect under Access to link again.")
    } else if f.connected {
        check("link", "Dashboard", "Link to the dashboard", Outcome::Pass, "Connected.")
    } else {
        Check { fix: Some(RECONNECT), ..check("link", "Dashboard", "Link to the dashboard", Outcome::Fail,
            f.problem.clone().unwrap_or_else(|| "Not connected. Remote Host keeps trying.".into())) }
    });
    out.push(if !f.engine_present {
        check("engine", "Sharing", "Streaming engine", Outcome::Fail, "remote-engine.exe is missing. Run the installer again.")
    } else {
        match f.encoders {
            Some(true) => check("engine", "Sharing", "Streaming engine", Outcome::Pass, "Installed, and it found a video encoder."),
            Some(false) => Check { fix: f.running.then_some(RESTART_ENGINE), ..check("engine", "Sharing", "Streaming engine", Outcome::Fail,
                crate::NO_ENCODER) },
            None => check("engine", "Sharing", "Streaming engine", Outcome::Warn, "Installed. Still asking it for encoders."),
        }
    });
    out.push(match f.driver {
        "installed" => check("virtual-display", "Sharing", "Virtual display driver", Outcome::Pass, "Installed."),
        "not_supported" => check("virtual-display", "Sharing", "Virtual display driver", Outcome::Skip, "Not available on this computer."),
        // Optional: installed from Settings when someone needs to stream without a monitor.
        "not_installed" => check("virtual-display", "Sharing", "Virtual display driver", Outcome::Skip, "Not installed. Install it in Settings to stream without a monitor."),
        "needs_restart" => check("virtual-display", "Sharing", "Virtual display driver", Outcome::Warn, "Installed. Restart this computer to finish."),
        _ => check("virtual-display", "Sharing", "Virtual display driver", Outcome::Warn, "Windows stopped the driver. Restart it in Settings."),
    });
    let level = match f.level {
        Level::View => "View only",
        Level::Control => "Control",
        Level::Administrative => "Administrative",
    };
    out.push(if f.level_saved > f.level {
        check("level", "Access", "What people may do here", Outcome::Warn, format!("{level} now. Restart Remote Host to apply the level an administrator chose."))
    } else {
        check("level", "Access", "What people may do here", Outcome::Pass, format!("{level} at most, set by an administrator of this computer."))
    });
    out.push(match f.update {
        Some(true) => check("update", "App", "Updates", Outcome::Warn, "An update is available. Install it from Settings."),
        Some(false) => check("update", "App", "Updates", Outcome::Pass, "Up to date."),
        None => check("update", "App", "Updates", Outcome::Skip, "Not checked yet. Check in Settings."),
    });
    out.push(check("outbound", "Network", "Incoming connections", Outcome::Pass,
        "None needed. This computer only connects out to the dashboard and opens no port."));
    out
}

/// What an export keeps of the last run: each check's id and status, never the details (they name addresses).
pub fn summary(checks: &[Check]) -> serde_json::Value {
    serde_json::Value::Object(checks.iter().map(|c| (c.id.to_owned(), serde_json::json!(c.status))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts { has_dashboard: true, paired: true, connected: true, held: false, locked: false, running: false, problem: None, engine_present: true,
            encoders: Some(true), driver: "installed", level: Level::Control, level_saved: Level::Control, update: Some(false) }
    }

    fn find<'a>(checks: &'a [Check], id: &str) -> &'a Check {
        checks.iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn a_healthy_computer_passes() {
        let checks = local(&facts(), Reach::Reached);
        assert!(checks.iter().all(|c| c.status == Outcome::Pass && c.fix.is_none()), "{checks:?}");
        let ids: Vec<_> = checks.iter().map(|c| c.id).collect();
        assert_eq!(ids, ["credential", "emergency-lock", "link", "engine", "virtual-display", "level", "update", "outbound"]);
    }

    #[test]
    fn problems_offer_their_fixes() {
        let checks = local(&Facts { locked: true, ..facts() }, Reach::Reached);
        assert_eq!(find(&checks, "emergency-lock").fix, Some(UNLOCK));
        assert!(UNLOCK.needs_confirmation, "unlocking asks first");
        let checks = local(&Facts { held: true, connected: false, ..facts() }, Reach::Reached);
        assert_eq!(find(&checks, "link").fix, None, "Fix issues never undoes Disconnect");
        let checks = local(&Facts { connected: false, problem: Some("Cannot reach the dashboard.".into()), ..facts() }, Reach::Unreachable);
        assert_eq!(find(&checks, "link").status, Outcome::Fail);
        assert_eq!(find(&checks, "credential").fix, Some(CLEAR_PAIRING));
        assert!(CLEAR_PAIRING.needs_confirmation);
        let checks = local(&Facts { encoders: Some(false), running: true, ..facts() }, Reach::Reached);
        assert_eq!(find(&checks, "engine").fix, Some(RESTART_ENGINE));
        let checks = local(&Facts { level_saved: Level::Administrative, ..facts() }, Reach::Reached);
        assert_eq!(find(&checks, "level").status, Outcome::Warn);
    }

    #[test]
    fn a_wrong_clock_is_named() {
        assert_eq!(http_date("HTTP/1.1 200 OK\r\nDate: Tue, 22 Dec 2026 05:37:12 GMT\r\n\r\n"), Some(1_797_917_832));
        assert_eq!(http_date("HTTP/1.1 200 OK\r\ndate: Tue, 29 Feb 2000 00:00:00 GMT\r\n\r\n"), Some(951_782_400));
        for odd in ["", "HTTP/1.1 200 OK\r\n\r\nDate: Tue, 22 Dec 2026 05:37:12 GMT", "Date: soon\r\n", "Date: Tue, 99 Dec 2026 05:37:12 GMT"] {
            assert_eq!(http_date(odd), None, "{odd}");
        }
        assert_eq!(wrong_clock(120), None);
        assert!(wrong_clock(-3 * 3600).unwrap().contains("3 hours behind the dashboard's"));
        assert!(wrong_clock(400 * 86_400).unwrap().contains("400 days ahead of the dashboard's"));
        // A dashboard that says when it is, over a certificate nobody trusts.
        let (origin, server) = crate::bridge::tests::self_signed_page("HTTP/1.1 404 Not Found\r\nDate: Sat, 01 Jan 2000 00:00:00 GMT\r\n\r\n");
        assert!(clock_ahead(&origin).unwrap() > 26 * 365 * 86_400);
        server.join().unwrap();
    }

    #[test]
    fn unpaired_computers_skip_what_needs_a_pairing() {
        let checks = local(&Facts { paired: false, connected: false, ..facts() }, Reach::Unknown);
        assert_eq!(find(&checks, "credential").status, Outcome::Warn);
        assert_eq!(find(&checks, "link").status, Outcome::Skip);
        assert_eq!(find(&local(&Facts { has_dashboard: false, paired: false, ..facts() }, Reach::Unknown), "credential").status, Outcome::Skip);
    }

    #[test]
    fn exports_keep_only_ids_and_statuses() {
        let checks = local(&Facts { connected: false, problem: Some("private-problem https://private-host".into()), ..facts() }, Reach::Unreachable);
        let summary = summary(&checks);
        assert!(!summary.to_string().contains("private"));
        assert_eq!(summary["link"], "fail");
        let shape = serde_json::to_value(find(&checks, "credential")).unwrap();
        assert_eq!(shape["fix"]["needsConfirmation"], true);
        assert_eq!(shape["status"], "pass");
    }

    #[test]
    fn the_dashboard_check_reports_what_is_missing() {
        let (checks, reach) = dashboard(None, None);
        assert_eq!((checks[0].status, reach), (Outcome::Warn, Reach::Unknown));
        // Nothing listens on port 1 of this computer.
        let (checks, reach) = dashboard(Some("https://127.0.0.1:1"), None);
        assert_eq!(reach, Reach::Unreachable);
        assert_eq!(find(&checks, "dashboard-dns").status, Outcome::Pass);
        assert_eq!(find(&checks, "dashboard-tcp").status, Outcome::Fail);
        let (checks, _) = dashboard(Some("https://name.invalid"), None);
        assert_eq!(find(&checks, "dashboard-dns").status, Outcome::Fail);
    }
}
