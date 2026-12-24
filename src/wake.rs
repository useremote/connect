//! Wake-on-LAN: this computer's network details for the dashboard, and sending magic packets for it.
//!
//! **Reporting.** The dashboard can only wake a computer it knows the MAC address and IPv4 network of, so each
//! health report carries this computer's active, physical adapters: MAC, IPv4 address and prefix, wired or Wi-Fi,
//! what Windows says about "Wake on Magic Packet" and whether Windows lets the adapter wake the computer, and
//! whether Fast Startup is on. They are read with Windows PowerShell from the system folder, in the background,
//! every fifteen minutes. They are sent only when Share system details is on, or when this computer wakes others
//! (which needs its network known). Only the dashboard's owner sees them.
//!
//! **Relaying.** A magic packet is a UDP broadcast, so it has to come from the sleeping computer's own network.
//! With "Let this computer wake others on its network" on (settings.rs, on by default and editable while
//! disconnected), the dashboard may ask this computer to send one. Nothing
//! else is sent, and this computer decides:
//!
//! - **Opt-in and lock.** Off, or under the emergency lock, refuses every request.
//! - **Replay and expiry.** Each request has a random id and a lifetime of at most a minute. An id seen before,
//!   or an expired request, is refused.
//! - **Only its own network.** The broadcast address must be the subnet-directed broadcast of one of this
//!   computer's own adapters, and the packet leaves from that adapter. The dashboard can't aim it anywhere else.
//! - **Only magic packets.** The payload is built here from a well-formed MAC address (not zero, broadcast or
//!   multicast, and not this computer's), at most four per request.
//! - **Rate.** At most six requests a minute.
//!
//! The answer says how many datagrams were sent. Nobody can tell from here whether the other computer woke.
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io,
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const PACKET_BYTES: usize = 102;
/// Discard and echo: the ports magic packets are conventionally sent to.
pub const PORTS: [u16; 2] = [9, 7];
/// The dashboard has the same limits (a test checks them against protocol/).
const MAX_ADAPTERS: usize = 8;
const MAX_MACS: usize = 4;
const MAX_LIFETIME_MS: u64 = 60_000;
const PER_MINUTE: usize = 6;
const REMEMBERED: usize = 64;
const REFRESH: Duration = Duration::from_secs(15 * 60);

/// "Let this computer wake others on its network". Set by main.rs from the saved settings.
static OPT_IN: AtomicBool = AtomicBool::new(false);

pub fn set_opt_in(on: bool) {
    OPT_IN.store(on, Ordering::SeqCst);
}

/// Whether to offer the dashboard this computer as a relay now.
pub fn relaying() -> bool {
    OPT_IN.load(Ordering::SeqCst) && !crate::settings::locked()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Media {
    Wired,
    Wifi,
    Other,
}

/// What Windows says about the adapter's Wake on Magic Packet setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Support {
    Enabled,
    Disabled,
    Unsupported,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub mac: [u8; 6],
    pub media: Media,
    pub ipv4: Ipv4Addr,
    pub prefix: u8,
    pub magic: Support,
    pub armed: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub adapters: Vec<Adapter>,
    pub fast_startup: Option<bool>,
}

/// aa:bb:cc:dd:ee:ff, AA-BB-CC-DD-EE-FF or aabbccddeeff. Never the zero address or a broadcast or multicast one.
pub fn parse_mac(text: &str) -> Option<[u8; 6]> {
    let hex: String = match text.len() {
        12 => text.to_owned(),
        17 => {
            let sep = text.as_bytes()[2];
            if !matches!(sep, b':' | b'-') || (2..17).step_by(3).any(|i| text.as_bytes()[i] != sep) {
                return None;
            }
            text.split(sep as char).collect()
        }
        _ => return None,
    };
    if hex.len() != 12 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut mac = [0u8; 6];
    for (i, byte) in mac.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    (mac != [0; 6] && mac[0] & 1 == 0).then_some(mac)
}

pub fn format_mac(mac: &[u8; 6]) -> String {
    mac.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")
}

/// Six bytes of 0xFF, then the MAC address sixteen times.
pub fn magic_packet(mac: &[u8; 6]) -> [u8; PACKET_BYTES] {
    let mut packet = [0xffu8; PACKET_BYTES];
    for chunk in packet[6..].chunks_exact_mut(6) {
        chunk.copy_from_slice(mac);
    }
    packet
}

/// The subnet-directed broadcast address of `ip/prefix`. None for loopback, link-local, multicast, the unspecified
/// address and prefixes with no room for a broadcast address.
pub fn broadcast(ip: Ipv4Addr, prefix: u8) -> Option<Ipv4Addr> {
    if !(1..=30).contains(&prefix) || ip.is_loopback() || ip.is_link_local() || ip.is_multicast() || ip.is_unspecified() || ip.is_broadcast() {
        return None;
    }
    let mask = u32::MAX << (32 - prefix);
    Some(Ipv4Addr::from(u32::from(ip) | !mask))
}

/// Sends one magic packet per MAC address to each destination, from `from`. Returns the datagrams sent. A destination
/// that fails (often the last-resort 255.255.255.255, which some networks refuse) doesn't undo the others: it is an
/// error only when nothing could be sent.
pub fn send(macs: &[[u8; 6]], from: Ipv4Addr, to: &[SocketAddrV4]) -> io::Result<usize> {
    let socket = UdpSocket::bind(SocketAddrV4::new(from, 0))?;
    socket.set_broadcast(true)?;
    send_each(macs, to, |packet, address| socket.send_to(packet, address))
}

fn send_each(macs: &[[u8; 6]], to: &[SocketAddrV4], mut send_to: impl FnMut(&[u8], SocketAddrV4) -> io::Result<usize>) -> io::Result<usize> {
    let mut sent = 0;
    let mut failure = None;
    for mac in macs {
        let packet = magic_packet(mac);
        for &address in to {
            match send_to(&packet, address) {
                Ok(PACKET_BYTES) => sent += 1,
                Ok(_) => {}
                Err(e) => failure = Some(e),
            }
        }
    }
    match failure {
        Some(e) if sent == 0 => Err(e),
        _ => Ok(sent),
    }
}

// ---------- what this computer reports ----------

/// The probe's JSON (see `SCRIPT`), checked: anything malformed is left out.
fn parse_probe(raw: &str) -> Option<Network> {
    let value: Value = serde_json::from_str(raw.trim().trim_start_matches('\u{feff}')).ok()?;
    let fast_startup = match value["fastStartup"].as_u64() {
        Some(1) => Some(true),
        Some(0) => Some(false),
        _ => value["fastStartup"].as_bool(),
    };
    let list = match &value["adapters"] {
        Value::Array(list) => list.clone(),
        Value::Object(_) => vec![value["adapters"].clone()],
        _ => Vec::new(),
    };
    let mut adapters: Vec<Adapter> = Vec::new();
    for a in list.iter().take(MAX_ADAPTERS) {
        let (Some(mac), Some(ipv4), Some(prefix)) = (
            a["mac"].as_str().and_then(parse_mac),
            a["ipv4"].as_str().and_then(|s| s.parse::<Ipv4Addr>().ok()),
            a["prefix"].as_u64().and_then(|p| u8::try_from(p).ok()),
        ) else {
            continue;
        };
        if broadcast(ipv4, prefix).is_none() || adapters.iter().any(|x| x.mac == mac) {
            continue;
        }
        let media = match a["media"].as_str().unwrap_or_default() {
            "802.3" => Media::Wired,
            m if m.contains("802.11") || m.eq_ignore_ascii_case("Wireless LAN") => Media::Wifi,
            _ => Media::Other,
        };
        let magic = match a["magic"].as_str().unwrap_or_default().to_ascii_lowercase().as_str() {
            "enabled" => Support::Enabled,
            "disabled" => Support::Disabled,
            "unsupported" => Support::Unsupported,
            _ => Support::Unknown,
        };
        adapters.push(Adapter { mac, media, ipv4, prefix, magic, armed: a["armed"].as_bool() });
    }
    Some(Network { adapters, fast_startup })
}

/// Read-only: lists the adapters that are up, their IPv4 address, and Windows' wake settings. Changes nothing.
#[cfg(windows)]
const SCRIPT: &str = r#"$ErrorActionPreference = 'SilentlyContinue'
$armed = @(powercfg.exe /devicequery wake_armed); $armedKnown = $LASTEXITCODE -eq 0
$fast = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power').HiberbootEnabled
$list = foreach ($a in @(Get-NetAdapter -Physical | Where-Object Status -eq 'Up')) {
  $ip = Get-NetIPAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4 | Where-Object { $_.IPAddress -notlike '169.254.*' } | Select-Object -First 1
  if (-not $ip) { continue }
  $magic = 'unknown'
  $adv = Get-NetAdapterAdvancedProperty -Name $a.Name -RegistryKeyword '*WakeOnMagicPacket'
  if ($adv) { $magic = if ([string]$adv.RegistryValue -eq '1') { 'enabled' } else { 'disabled' } }
  else { $pm = Get-NetAdapterPowerManagement -Name $a.Name; if ($pm) { $magic = ([string]$pm.WakeOnMagicPacket).ToLower() } }
  $isArmed = if ($armedKnown) { [bool]($armed -contains $a.InterfaceDescription) } else { $null }
  [pscustomobject]@{ mac = [string]$a.MacAddress; media = [string]$a.PhysicalMediaType; ipv4 = [string]$ip.IPAddress; prefix = [int]$ip.PrefixLength; magic = $magic; armed = $isArmed }
}
ConvertTo-Json -Compress -Depth 3 -InputObject @{ fastStartup = $fast; adapters = @($list) }"#;

/// Runs the probe with Windows PowerShell from the system folder, hidden, and gives up after 30 seconds.
#[cfg(windows)]
fn probe() -> Option<Network> {
    use base64::Engine;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is writable for its stated length.
    let n = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if n == 0 || n >= buffer.len() {
        return None;
    }
    let exe = std::path::PathBuf::from(String::from_utf16_lossy(&buffer[..n])).join(r"WindowsPowerShell\v1.0\powershell.exe");
    let script: Vec<u8> = SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut child = Command::new(exe)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand"])
        .arg(base64::engine::general_purpose::STANDARD.encode(script))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < Duration::from_secs(30) => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
    parse_probe(&out)
}

#[cfg(not(windows))]
fn probe() -> Option<Network> {
    Some(Network::default())
}

/// The last probe and when it finished. None until the first one has.
static NETWORK: Mutex<Option<(Network, Instant)>> = Mutex::new(None);
static PROBING: AtomicBool = AtomicBool::new(false);

/// This computer's network now, as last read. Starts a fresh read in the background when it is stale.
pub fn network() -> Option<Network> {
    let current = NETWORK.lock().unwrap().clone();
    let stale = current.as_ref().is_none_or(|(_, at)| at.elapsed() >= REFRESH);
    if stale && !cfg!(test) && !PROBING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(|| {
            let found = probe();
            if let Some(found) = found {
                *NETWORK.lock().unwrap() = Some((found, Instant::now()));
            }
            PROBING.store(false, Ordering::SeqCst);
        });
    }
    current.map(|(n, _)| n)
}

fn adapter_json(a: &Adapter) -> Value {
    json!({ "mac": format_mac(&a.mac), "media": a.media, "ipv4": a.ipv4.to_string(), "prefix": a.prefix, "magic": a.magic, "armed": a.armed })
}

/// The health report's `wake` field. None when nothing is shared. `adapters` is null until the first read finishes.
pub fn report(share_details: bool) -> Option<Value> {
    let relay = relaying();
    if !share_details && !relay {
        return None;
    }
    Some(match network() {
        Some(n) => json!({ "relay": relay, "fastStartup": n.fast_startup, "adapters": n.adapters.iter().map(adapter_json).collect::<Vec<_>>() }),
        None => json!({ "relay": relay, "adapters": null }),
    })
}

/// What the window shows about this computer.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalStatus {
    /// None until the first read finishes.
    adapters: Option<Vec<Value>>,
    fast_startup: Option<bool>,
}

pub fn local_status() -> LocalStatus {
    match network() {
        Some(n) => LocalStatus { adapters: Some(n.adapters.iter().map(adapter_json).collect()), fast_startup: n.fast_startup },
        None => LocalStatus { adapters: None, fast_startup: None },
    }
}

// ---------- requests from the dashboard ----------

#[derive(Debug, PartialEq)]
struct Plan {
    macs: Vec<[u8; 6]>,
    from: Ipv4Addr,
    to: Vec<SocketAddrV4>,
}

/// Request ids already answered, and when requests were accepted.
#[derive(Default)]
struct Limits {
    seen: HashMap<String, u64>,
    accepted: Vec<u64>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_device(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Checks one request. `linked` is false before the dashboard confirms this computer or while it is removing it.
fn decide(data: &Value, linked: bool, opted_in: bool, locked: bool, own: Option<&Network>, limits: &mut Limits, now: u64) -> Result<Plan, &'static str> {
    let id = data["id"].as_str().unwrap_or_default();
    if !valid_id(id) {
        return Err("Invalid request.");
    }
    // `ttlMs` counts from arrival, so this computer's clock needn't agree with the dashboard's.
    let expires = match data["ttlMs"].as_u64() {
        Some(ttl) => now.saturating_add(ttl),
        None => data["expiresAt"].as_u64().ok_or("Invalid request.")?,
    };
    if expires <= now || data["expiresAt"].as_u64().is_some_and(|sent| sent.saturating_add(300_000) < now) {
        return Err("The request expired.");
    }
    if expires > now.saturating_add(MAX_LIFETIME_MS) {
        return Err("Invalid request.");
    }
    limits.seen.retain(|_, until| *until > now);
    if limits.seen.contains_key(id) {
        return Err("This request was already answered.");
    }
    if limits.seen.len() >= REMEMBERED {
        return Err("Too many wake requests.");
    }
    limits.seen.insert(id.to_owned(), now.saturating_add(MAX_LIFETIME_MS));
    if !linked {
        return Err("This computer is not connected to the dashboard.");
    }
    if locked {
        return Err("\"Block all connections\" is on.");
    }
    if !opted_in {
        return Err("This computer doesn't wake others.");
    }
    if !data["target"].as_str().is_some_and(valid_device) {
        return Err("Invalid request.");
    }
    let Some(list) = data["macs"].as_array().filter(|l| (1..=MAX_MACS).contains(&l.len())) else {
        return Err("Invalid MAC address.");
    };
    let macs = list.iter().map(|m| m.as_str().and_then(parse_mac)).collect::<Option<Vec<_>>>().ok_or("Invalid MAC address.")?;
    let own = own.ok_or("This computer hasn't read its network settings yet. Try again in a minute.")?;
    if macs.iter().any(|m| own.adapters.iter().any(|a| a.mac == *m)) {
        return Err("That is this computer.");
    }
    let target = data["broadcast"].as_str().and_then(|s| s.parse::<Ipv4Addr>().ok()).ok_or("Invalid request.")?;
    let Some(adapter) = own.adapters.iter().find(|a| broadcast(a.ipv4, a.prefix) == Some(target)) else {
        return Err("That computer isn't on this computer's network.");
    };
    limits.accepted.retain(|t| *t > now.saturating_sub(60_000));
    if limits.accepted.len() >= PER_MINUTE {
        return Err("Too many wake requests.");
    }
    limits.accepted.push(now);
    let mut to: Vec<SocketAddrV4> = PORTS.iter().map(|&p| SocketAddrV4::new(target, p)).collect();
    to.push(SocketAddrV4::new(Ipv4Addr::BROADCAST, PORTS[0]));
    Ok(Plan { macs, from: adapter.ipv4, to })
}

static LIMITS: OnceLock<Mutex<Limits>> = OnceLock::new();

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// The answer to send, and the event for this computer's log when a packet went out. Used by bridge.rs for
/// `{"op":"wake"}`.
pub fn handle(data: &Value, linked: bool) -> (String, Option<&'static str>) {
    let own = network();
    let decision = {
        let mut limits = LIMITS.get_or_init(Mutex::default).lock().unwrap();
        decide(data, linked, OPT_IN.load(Ordering::SeqCst), crate::settings::locked(), own.as_ref(), &mut limits, now_ms())
    };
    // The id is echoed only when it is well formed, so nothing else reaches the dashboard.
    let id = data["id"].as_str().filter(|id| valid_id(id)).unwrap_or_default();
    let refused = |reason: &str| json!({ "op": "wake-result", "id": id, "result": "refused", "reason": reason }).to_string();
    match decision {
        Err(reason) => (refused(reason), None),
        Ok(plan) => match send(&plan.macs, plan.from, &plan.to) {
            Ok(packets) if packets > 0 => (
                json!({ "op": "wake-result", "id": id, "result": "sent", "packets": packets }).to_string(),
                Some("sent a wake packet for another computer"),
            ),
            _ => (refused("Couldn't send the wake packet."), None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> Network {
        Network {
            adapters: vec![Adapter {
                mac: [0x02, 0, 0, 0, 0, 0x10],
                media: Media::Wired,
                ipv4: Ipv4Addr::new(192, 168, 1, 10),
                prefix: 24,
                magic: Support::Enabled,
                armed: Some(true),
            }],
            fast_startup: Some(false),
        }
    }

    fn request(id: &str) -> Value {
        json!({ "op": "wake", "id": id, "target": "dev-1", "macs": ["02:11:22:33:44:55"], "broadcast": "192.168.1.255", "ttlMs": 10_000 })
    }

    fn id(n: u8) -> String {
        format!("{n:032x}")
    }

    #[test]
    fn magic_packet_is_six_ff_then_the_mac_sixteen_times() {
        let mac = [0x02, 0x23, 0x45, 0x67, 0x89, 0xab];
        let packet = magic_packet(&mac);
        assert_eq!(packet.len(), 102);
        assert_eq!(&packet[..6], &[0xff; 6]);
        for i in 0..16 {
            assert_eq!(&packet[6 + i * 6..12 + i * 6], &mac);
        }
        // The same bytes the dashboard builds.
        let hex: String = packet.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, format!("ffffffffffff{}", "0223456789ab".repeat(16)));
        let shared = &crate::shared_protocol()["wake"];
        assert_eq!((shared["mac"].as_str().unwrap(), shared["packet"].as_str().unwrap()), (format_mac(&mac).as_str(), hex.as_str()));
    }

    #[test]
    fn mac_addresses_are_checked() {
        assert_eq!(parse_mac("AA-BB-CC-DD-EE-00"), Some([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0]));
        assert_eq!(parse_mac("aa:bb:cc:dd:ee:00"), parse_mac("aabbccddee00"));
        assert_eq!(format_mac(&parse_mac("AA-BB-CC-DD-EE-0F").unwrap()), "aa:bb:cc:dd:ee:0f");
        for bad in ["", "aa:bb:cc:dd:ee", "aa:bb-cc:dd:ee:ff", "aa:bb:cc:dd:ee:fg", "00:00:00:00:00:00", "ff:ff:ff:ff:ff:ff",
            "01:00:5e:00:00:01", "aa:bb:cc:dd:ee:ff:00", "aa;bb;cc;dd;ee;ff", "+a:bb:cc:dd:ee:ff", "ａa:bb:cc:dd:ee:f"] {
            assert_eq!(parse_mac(bad), None, "{bad}");
        }
    }

    #[test]
    fn broadcast_addresses() {
        assert_eq!(broadcast(Ipv4Addr::new(192, 168, 1, 20), 24), Some(Ipv4Addr::new(192, 168, 1, 255)));
        assert_eq!(broadcast(Ipv4Addr::new(172, 16, 4, 1), 22), Some(Ipv4Addr::new(172, 16, 7, 255)));
        assert_eq!(broadcast(Ipv4Addr::new(10, 0, 0, 1), 31), None);
        assert_eq!(broadcast(Ipv4Addr::new(10, 0, 0, 1), 0), None);
        assert_eq!(broadcast(Ipv4Addr::LOCALHOST, 8), None);
        assert_eq!(broadcast(Ipv4Addr::new(169, 254, 1, 1), 16), None);
        assert_eq!(broadcast(Ipv4Addr::new(224, 0, 0, 1), 4), None);
    }

    #[test]
    fn a_valid_request_sends_to_its_own_network_only() {
        let mut limits = Limits::default();
        let plan = decide(&request(&id(1)), true, true, false, Some(&home()), &mut limits, 1_000).unwrap();
        assert_eq!(plan.macs, vec![[0x02, 0x11, 0x22, 0x33, 0x44, 0x55]]);
        assert_eq!(plan.from, Ipv4Addr::new(192, 168, 1, 10), "leaves from the adapter on that network");
        let to: Vec<String> = plan.to.iter().map(ToString::to_string).collect();
        assert_eq!(to, ["192.168.1.255:9", "192.168.1.255:7", "255.255.255.255:9"]);
    }

    #[test]
    fn requests_are_refused_unless_every_check_passes() {
        let own = home();
        let check = |data: &Value, linked: bool, opted: bool, locked: bool, own: Option<&Network>| {
            decide(data, linked, opted, locked, own, &mut Limits::default(), 1_000_000).unwrap_err()
        };
        let ok = request(&id(2));
        assert_eq!(check(&ok, true, false, false, Some(&own)), "This computer doesn't wake others.");
        assert_eq!(check(&ok, true, true, true, Some(&own)), "\"Block all connections\" is on.");
        assert_eq!(check(&ok, false, true, false, Some(&own)), "This computer is not connected to the dashboard.");
        assert!(check(&ok, true, true, false, None).contains("hasn't read"));
        let with = |key: &str, value: Value| {
            let mut r = ok.clone();
            r[key] = value;
            r
        };
        for (key, value, want) in [
            ("id", json!("not-an-id"), "Invalid request."),
            ("id", json!("A".repeat(32)), "Invalid request."),
            ("macs", json!([]), "Invalid MAC address."),
            ("macs", json!("02:11:22:33:44:55"), "Invalid MAC address."),
            ("macs", json!(["02:11:22:33:44:55", "ff:ff:ff:ff:ff:ff"]), "Invalid MAC address."),
            ("macs", json!(["02:00:00:00:00:01", "02:00:00:00:00:02", "02:00:00:00:00:03", "02:00:00:00:00:04", "02:00:00:00:00:05"]), "Invalid MAC address."),
            ("macs", json!(["02:00:00:00:00:10"]), "That is this computer."),
            ("broadcast", json!("8.8.8.8"), "That computer isn't on this computer's network."),
            ("broadcast", json!("192.168.2.255"), "That computer isn't on this computer's network."),
            ("broadcast", json!("192.168.1.10"), "That computer isn't on this computer's network."),
            ("broadcast", json!("255.255.255.255"), "That computer isn't on this computer's network."),
            ("broadcast", json!("192.168.1.255:80"), "Invalid request."),
            ("target", json!("../etc"), "Invalid request."),
            ("target", json!(null), "Invalid request."),
            ("ttlMs", json!(0), "The request expired."),
            ("ttlMs", json!(MAX_LIFETIME_MS + 1), "Invalid request."),
            ("expiresAt", json!(1), "The request expired."),
        ] {
            assert_eq!(check(&with(key, value.clone()), true, true, false, Some(&own)), want, "{key} = {value}");
        }
        let mut old = ok.clone();
        old.as_object_mut().unwrap().remove("ttlMs");
        old["expiresAt"] = json!(999_000u64);
        assert_eq!(check(&old, true, true, false, Some(&own)), "The request expired.");
    }

    #[test]
    fn replays_and_floods_are_refused() {
        let own = home();
        let mut limits = Limits::default();
        assert!(decide(&request(&id(3)), true, true, false, Some(&own), &mut limits, 1_000).is_ok());
        assert_eq!(decide(&request(&id(3)), true, true, false, Some(&own), &mut limits, 1_001), Err("This request was already answered."));
        for n in 4..(4 + PER_MINUTE as u8 - 1) {
            assert!(decide(&request(&id(n)), true, true, false, Some(&own), &mut limits, 2_000).is_ok());
        }
        assert_eq!(decide(&request(&id(50)), true, true, false, Some(&own), &mut limits, 3_000), Err("Too many wake requests."));
        assert!(decide(&request(&id(51)), true, true, false, Some(&own), &mut limits, 62_000).is_ok(), "a minute later");
    }

    #[test]
    fn the_probe_output_is_checked() {
        let raw = "\u{feff}{\"fastStartup\":1,\"adapters\":[\
            {\"mac\":\"02-AA-BB-CC-DD-01\",\"media\":\"802.3\",\"ipv4\":\"10.0.0.202\",\"prefix\":24,\"magic\":\"enabled\",\"armed\":true},\
            {\"mac\":\"02-AA-BB-CC-DD-02\",\"media\":\"Native 802.11\",\"ipv4\":\"10.0.1.5\",\"prefix\":24,\"magic\":\"Unsupported\",\"armed\":null},\
            {\"mac\":\"02-AA-BB-CC-DD-01\",\"media\":\"802.3\",\"ipv4\":\"10.0.0.203\",\"prefix\":24,\"magic\":\"enabled\"},\
            {\"mac\":\"FF-FF-FF-FF-FF-FF\",\"media\":\"802.3\",\"ipv4\":\"10.0.0.204\",\"prefix\":24,\"magic\":\"enabled\"},\
            {\"mac\":\"02-AA-BB-CC-DD-03\",\"media\":\"802.3\",\"ipv4\":\"127.0.0.1\",\"prefix\":8},\
            {\"mac\":\"02-AA-BB-CC-DD-04\",\"media\":\"802.3\",\"ipv4\":\"10.0.0.9\",\"prefix\":32}]}";
        let n = parse_probe(raw).unwrap();
        assert_eq!(n.fast_startup, Some(true));
        assert_eq!(n.adapters.len(), 2);
        assert_eq!((n.adapters[0].media, n.adapters[0].magic, n.adapters[0].armed), (Media::Wired, Support::Enabled, Some(true)));
        assert_eq!((n.adapters[1].media, n.adapters[1].magic, n.adapters[1].armed), (Media::Wifi, Support::Unsupported, None));
        assert_eq!(adapter_json(&n.adapters[0])["mac"], "02:aa:bb:cc:dd:01");
        assert_eq!(parse_probe("{\"fastStartup\":null,\"adapters\":[]}").unwrap(), Network::default());
        assert_eq!(parse_probe("not json"), None);
    }

    /// Sends real magic packets, but only to a socket this test opens on 127.0.0.1. Nothing is woken.
    #[test]
    fn sends_magic_packets_to_a_local_socket() {
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        listener.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let std::net::SocketAddr::V4(at) = listener.local_addr().unwrap() else { panic!() };
        let macs = [[0x02, 0x11, 0x22, 0x33, 0x44, 0x55], [0x02, 0x11, 0x22, 0x33, 0x44, 0x66]];
        assert_eq!(send(&macs, Ipv4Addr::LOCALHOST, &[at]).unwrap(), 2);
        for mac in &macs {
            let mut buffer = [0u8; 256];
            let (n, _) = listener.recv_from(&mut buffer).unwrap();
            assert_eq!(n, PACKET_BYTES);
            assert_eq!(buffer[..n], magic_packet(mac));
        }
    }

    #[test]
    fn a_failed_destination_fails_the_request_only_when_nothing_was_sent() {
        let macs = [[0x02, 0x11, 0x22, 0x33, 0x44, 0x55], [0x02, 0x11, 0x22, 0x33, 0x44, 0x66]];
        let subnet = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 255), 9);
        let everyone = SocketAddrV4::new(Ipv4Addr::BROADCAST, 9);
        // The network refuses the limited broadcast, as some do, after the subnet sends worked.
        let refusing = |packet: &[u8], to: SocketAddrV4| if to == everyone { Err(io::Error::from(io::ErrorKind::PermissionDenied)) } else { Ok(packet.len()) };
        assert_eq!(send_each(&macs, &[subnet, everyone], refusing).unwrap(), 2);
        assert!(send_each(&macs, &[everyone], refusing).is_err(), "nothing sent is an error");
        assert_eq!(send_each(&macs, &[subnet], |_, _| Ok(10)).unwrap(), 0, "a short send isn't counted");
    }

    #[test]
    fn limits_match_the_protocol_folder() {
        let shared = &crate::shared_protocol()["wake"];
        assert_eq!(shared["maxAdapters"], MAX_ADAPTERS);
        assert_eq!(shared["maxMacs"], MAX_MACS);
        assert_eq!(shared["packetBytes"], PACKET_BYTES);
        assert_eq!(shared["ports"], json!(PORTS));
    }
}
