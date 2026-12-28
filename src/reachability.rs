//! Short, credential-free checks of the saved dashboard address.
use crate::{steps::{note, took}, tls};
use reqwest::{Url, header};
use std::{
    io::ErrorKind,
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{net::{TcpStream, lookup_host}, time::timeout};

#[derive(Debug)]
pub enum Finding {
    InvalidAddress,
    DnsMissing,
    DnsUnavailable,
    NoNetwork,
    NoInternet,
    LocalStopped,
    RemoteStopped,
    ProxyUnavailable(u16),
    TunnelUnavailable,
    NoRoute,
    PeerSilent,
    PortFiltered,
    TimedOut,
    OtherService,
    SignIn(bool),
    AccessDenied,
    ResponseTimedOut,
    PlainHttp,
    TlsFailed,
    WrongKey,
    Untrusted { pinnable: bool },
    Clock(String),
    Http(u16),
    Reached,
}

impl Finding {
    pub fn detail(&self, host: &str, port: u16) -> String {
        match self {
            Self::InvalidAddress => "The saved dashboard address can't be read. Pair again.".into(),
            Self::DnsMissing => format!("This computer couldn't find {host}. Check the dashboard address and network."),
            Self::DnsUnavailable => format!("DNS didn't answer for {host}. Check this computer's network."),
            Self::NoNetwork => "Windows reports that this computer has no network connection.".into(),
            Self::NoInternet => "Windows reports limited or no internet access on this computer.".into(),
            Self::LocalStopped => "Remote Server isn't running on this computer.".into(),
            Self::RemoteStopped => format!("The server's computer refused the connection on port {port}. Start Remote Server there, then try again."),
            Self::ProxyUnavailable(code) => format!("The dashboard address returned HTTP {code}. Remote Server may be stopped or unreachable from its proxy."),
            Self::TunnelUnavailable => "Cloudflare reports that the dashboard tunnel is offline (error 1033).".into(),
            Self::NoRoute => "There's no network route to the server's computer. Check that it's on and connected to the network.".into(),
            Self::PeerSilent => "The server's computer didn't answer on the local network. It may be off or disconnected.".into(),
            Self::PortFiltered => format!("The server's computer answered, but port {port} timed out. A firewall may be blocking it."),
            Self::TimedOut => format!("The connection to port {port} timed out. Check the server's address and network."),
            Self::OtherService => format!("Something other than the dashboard answered on port {port}. Check the address and port."),
            Self::SignIn(true) => "Cloudflare Access requires a sign-in. Ask the owner for a dashboard address Remote Connect can use without a browser.".into(),
            Self::SignIn(false) => "A sign-in page blocks Remote Connect. Ask the owner for a dashboard address that works without a browser.".into(),
            Self::AccessDenied => "The dashboard refused access. Ask the owner to check whether a sign-in page blocks Remote Connect.".into(),
            Self::ResponseTimedOut => format!("Port {port} opened, but the dashboard didn't answer the request."),
            Self::PlainHttp => format!("Port {port} answers over HTTP. Check the dashboard's HTTPS address and port."),
            Self::TlsFailed => format!("The secure connection on port {port} failed. Check the dashboard's HTTPS address and certificate."),
            Self::WrongKey => "The dashboard's certificate key changed. If you replaced its certificate, forget this pairing and pair again.".into(),
            Self::Untrusted { pinnable: true } => "The dashboard uses its own certificate. Pair with a code or link from Add device to verify it.".into(),
            Self::Untrusted { pinnable: false } => "Windows doesn't trust the dashboard's certificate. Check its certificate and this computer's date and time.".into(),
            Self::Clock(detail) => detail.clone(),
            Self::Http(code) => format!("The dashboard address returned HTTP {code}. Check Remote Server and its proxy."),
            Self::Reached => "Remote Server answered at the saved address.".into(),
        }
    }
}

#[derive(Clone, Copy)]
enum Access { Unknown, None, Local, Internet }

#[derive(Clone, Copy)]
enum Peer { Unknown, OnLinkSilent, Answers, NoRoute }

#[derive(Clone, Copy)]
enum Transport { Refused, NetworkDown, NoRoute, TimedOut, Other }

fn classify_transport(error: Transport, access: Access, peer: Peer, local: bool, public: bool) -> Finding {
    use Transport::*;
    match (error, access, peer, local, public) {
        (Refused, _, _, true, _) => Finding::LocalStopped,
        (Refused, _, _, false, _) => Finding::RemoteStopped,
        (TimedOut, _, Peer::Answers, _, _) => Finding::PortFiltered,
        (TimedOut, _, Peer::OnLinkSilent, _, _) => Finding::PeerSilent,
        (NetworkDown, _, _, false, _) | (_, Access::None, _, false, _) => Finding::NoNetwork,
        (_, Access::Local, _, false, true) => Finding::NoInternet,
        (NoRoute, _, _, _, _) | (_, _, Peer::NoRoute, _, _) => Finding::NoRoute,
        _ => Finding::TimedOut,
    }
}

fn classify_http(status: u16, location: &str, challenge: bool, body: &str) -> Finding {
    let lower = body.to_ascii_lowercase();
    let location = location.to_ascii_lowercase();
    if location.contains("/cdn-cgi/access/") || location.contains(".cloudflareaccess.com")
        || (matches!(status, 200 | 401 | 403) && lower.contains("cloudflare access"))
    {
        Finding::SignIn(true)
    } else if challenge || (matches!(status, 301 | 302 | 303 | 307 | 308)
        && ["/login", "/signin", "/sign-in", "/oauth", "/saml", "/authorize", "/sso"].iter().any(|path| location.contains(path)))
        || (status == 200 && lower.contains("<form") && (lower.contains("password") || lower.contains("sign in")))
    {
        Finding::SignIn(false)
    } else if status == 530 && lower.contains("1033") {
        Finding::TunnelUnavailable
    } else if matches!(status, 502..=504 | 520..=529) {
        Finding::ProxyUnavailable(status)
    } else if status == 200 && serde_json::from_str::<serde_json::Value>(body).is_ok_and(|data|
        data.get("me").is_some_and(|me| me.is_null()) && data["setupNeeded"].is_boolean() && data["methods"].is_object())
    {
        Finding::Reached
    } else if matches!(status, 401 | 403 | 407) {
        Finding::AccessDenied
    } else if status >= 500 {
        Finding::Http(status)
    } else {
        Finding::OtherService
    }
}

pub fn upgrade_problem(response: &tokio_tungstenite::tungstenite::handshake::client::Response) -> Option<String> {
    let location = response.headers().get(header::LOCATION).and_then(|value| value.to_str().ok()).unwrap_or_default();
    let challenge = response.headers().contains_key(header::WWW_AUTHENTICATE);
    let body = response.body().as_deref().unwrap_or_default();
    let body = String::from_utf8_lossy(&body[..body.len().min(8192)]);
    let finding = classify_http(response.status().as_u16(), location, challenge, &body);
    matches!(finding, Finding::ProxyUnavailable(_) | Finding::TunnelUnavailable | Finding::SignIn(_) | Finding::AccessDenied)
        .then(|| finding.detail("", 0))
}

fn on_this_computer(mut address: SocketAddr) -> bool {
    address.set_port(0);
    address.ip().is_loopback() || UdpSocket::bind(address).is_ok()
}

fn public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => !ip.is_loopback() && !ip.is_link_local() && !ip.is_private()
            && !matches!(ip.octets(), [100, 64..=127, ..]),
        IpAddr::V6(ip) => !ip.is_loopback() && !ip.is_unique_local() && !ip.is_unicast_link_local(),
    }
}

pub struct Probe {
    pub host: String,
    pub port: u16,
    pub finding: Finding,
}

impl Probe {
    pub fn detail(&self) -> String { self.finding.detail(&self.host, self.port) }
}

pub async fn probe(origin: &str, pin: Option<&str>) -> Probe {
    let parsed = Url::parse(origin).ok().filter(|url| matches!(url.scheme(), "http" | "https")
        && url.username().is_empty() && url.password().is_none());
    let Some((url, host, port)) = parsed.and_then(|url| {
        let host = url.host_str()?.trim_matches(['[', ']']).to_owned();
        let port = url.port_or_known_default()?;
        Some((url, host, port))
    }) else {
        return Probe { host: String::new(), port: 0, finding: Finding::InvalidAddress };
    };
    let finding = inspect(url, &host, port, pin).await;
    Probe { host, port, finding }
}

async fn inspect(url: Url, host: &str, port: u16, pin: Option<&str>) -> Finding {
    let access = network_access();
    note(format!("Ask Windows about the network: {}", match access {
        Access::Internet => "internet access",
        Access::Local => "local network only",
        Access::None => "no connection",
        Access::Unknown => "no clear answer",
    }));
    let origin = url.origin().ascii_serialization();
    let started = Instant::now();
    let looked = timeout(Duration::from_secs(2), lookup_host((host, port))).await
        .map(|found| found.map(|addresses| addresses.take(8).collect::<Vec<_>>()));
    note(format!("Look up {host}: {}{}", match &looked {
        Ok(Ok(all)) if all.len() == 1 => "1 address".into(),
        Ok(Ok(all)) => format!("{} addresses", all.len()),
        Ok(Err(e)) => e.raw_os_error().map_or("not found".into(), |code| format!("not found, Windows error {code}")),
        Err(_) => "no answer".into(),
    }, took(started)));
    let addresses = match looked {
        Ok(Ok(addresses)) => addresses,
        result => {
            if matches!(access, Access::None) { return Finding::NoNetwork; }
            if matches!(&result, Ok(Err(e)) if matches!(e.raw_os_error(), Some(11001 | 11004))
                || e.to_string().contains("Name or service not known"))
            {
                return Finding::DnsMissing;
            }
            if matches!(access, Access::Local) && !tls::pinnable(&origin) { return Finding::NoInternet; }
            return Finding::DnsUnavailable;
        }
    };
    let mut loss = None;
    let mut connected = None;
    for address in addresses.into_iter().take(3) {
        let started = Instant::now();
        let tried = |how: &str| note(format!("Connect to {}, port {port}: {how}{}", address.ip(), took(started)));
        let error = match timeout(Duration::from_millis(600), TcpStream::connect(address)).await {
            Ok(Ok(_)) => { tried("connected"); connected = Some(address); break; }
            Ok(Err(error)) => match error.kind() {
                ErrorKind::ConnectionRefused => Transport::Refused,
                ErrorKind::NetworkDown => Transport::NetworkDown,
                ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable => Transport::NoRoute,
                ErrorKind::TimedOut => Transport::TimedOut,
                _ => Transport::Other,
            },
            Err(_) => Transport::TimedOut,
        };
        tried(match error {
            Transport::Refused => "refused",
            Transport::NetworkDown => "no network",
            Transport::NoRoute => "no route",
            Transport::TimedOut => "no answer",
            Transport::Other => "failed",
        });
        if loss.is_none() || matches!(error, Transport::Refused | Transport::TimedOut) {
            loss = Some((address, error));
        }
    }
    if let Some(address) = connected {
        return http_probe(url, host, address, pin).await;
    }
    if let Some((address, error)) = loss {
        let public = public_ip(address.ip());
        let local = on_this_computer(address);
        let peer = if matches!(error, Transport::TimedOut | Transport::Other) && !local {
            let started = Instant::now();
            let peer = tokio::task::spawn_blocking(move || peer_status(address)).await.unwrap_or(Peer::Unknown);
            note(format!("Ask Windows for the way to {}, then ping it: {}{}", address.ip(), match peer {
                Peer::Answers => "it answers",
                Peer::OnLinkSilent => "on this network, no answer",
                Peer::NoRoute => "no way there",
                Peer::Unknown => "no answer",
            }, took(started)));
            peer
        } else {
            Peer::Unknown
        };
        classify_transport(error, access, peer, local, public)
    } else {
        Finding::DnsMissing
    }
}

async fn http_probe(mut url: Url, host: &str, address: SocketAddr, pin: Option<&str>) -> Finding {
    let secure = url.scheme() == "https";
    let origin = url.origin().ascii_serialization();
    url.set_path("/api/auth/session");
    url.set_query(None);
    url.set_fragment(None);
    let mut builder = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2)).http1_only().resolve(host, address);
    let seen = Arc::new(Mutex::new(None));
    if secure {
        let Ok(config) = tls::capturing_config(seen.clone()) else { return Finding::TlsFailed };
        builder = builder.tls_backend_preconfigured((*config).clone());
    }
    let Ok(client) = builder.build() else { return Finding::TlsFailed };
    let started = Instant::now();
    let response = client.get(url.clone()).send().await;
    note(format!("GET {} from {origin}: {}{}", url.path(), match &response {
        Ok(response) => format!("HTTP {}", response.status().as_u16()),
        Err(error) if error.is_timeout() => "no answer".into(),
        Err(_) => "failed".into(),
    }, took(started)));
    let seen = seen.lock().unwrap().take();
    let mut response = match response {
        Ok(response) => response,
        Err(error) if error.is_timeout() && (!secure || seen.is_some()) => return Finding::ResponseTimedOut,
        Err(error) if secure && seen.is_none() => {
            if !error.is_timeout() && answers_over_http(url, host, address).await { return Finding::PlainHttp; }
            return Finding::TlsFailed;
        }
        Err(_) => return Finding::OtherService,
    };
    if let Some(seen) = seen {
        note(format!("Check its certificate: {}", match pin {
            Some(pin) if tls::same(pin, &seen.pin) => "the one from pairing",
            Some(_) => "not the one from pairing",
            None if seen.trusted => "Windows trusts it",
            None => "Windows doesn't trust it",
        }));
        if pin.is_some_and(|pin| !tls::same(pin, &seen.pin)) { return Finding::WrongKey; }
        if pin.is_none() && !seen.trusted {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
            if let Some(problem) = response.headers().get(header::DATE).and_then(|date| date.to_str().ok())
                .and_then(crate::checks::http_date_value).and_then(|date| crate::checks::wrong_clock(now - date))
            {
                return Finding::Clock(problem);
            }
            return Finding::Untrusted { pinnable: tls::pinnable(&origin) };
        }
    }
    let status = response.status().as_u16();
    let location = response.headers().get(header::LOCATION).and_then(|value| value.to_str().ok()).unwrap_or_default().to_owned();
    let challenge = response.headers().contains_key(header::WWW_AUTHENTICATE) || response.headers().contains_key(header::PROXY_AUTHENTICATE);
    let mut body = Vec::new();
    while body.len() < 8192 {
        let Ok(Some(chunk)) = response.chunk().await else { break };
        body.extend_from_slice(&chunk[..chunk.len().min(8192 - body.len())]);
    }
    let finding = classify_http(status, &location, challenge, &String::from_utf8_lossy(&body));
    note(format!("Look for Remote Server in the answer: {}", if matches!(finding, Finding::Reached) { "found" } else { "not there" }));
    finding
}

async fn answers_over_http(mut url: Url, host: &str, address: SocketAddr) -> bool {
    if url.set_scheme("http").is_err() || url.set_port(Some(address.port())).is_err() { return false; }
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_millis(650)).http1_only().resolve(host, address).build();
    let Ok(client) = client else { return false };
    let answers = client.head(url).send().await.is_ok();
    note(format!("Ask again without HTTPS: {}", if answers { "it answers" } else { "no answer" }));
    answers
}

#[cfg(windows)]
fn network_access() -> Access {
    use windows_sys::Win32::{NetworkManagement::IpHelper::GetNetworkConnectivityHint, Networking::WinSock::*};
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: Windows writes to this initialized connectivity record.
    if unsafe { GetNetworkConnectivityHint(&mut hint) } != 0 { return Access::Unknown; }
    match hint.ConnectivityLevel {
        level if level == NetworkConnectivityLevelHintNone => Access::None,
        level if level == NetworkConnectivityLevelHintLocalAccess
            || level == NetworkConnectivityLevelHintConstrainedInternetAccess => Access::Local,
        level if level == NetworkConnectivityLevelHintInternetAccess => Access::Internet,
        _ => Access::Unknown,
    }
}

#[cfg(not(windows))]
fn network_access() -> Access { Access::Unknown }

#[cfg(windows)]
fn peer_status(address: SocketAddr) -> Peer {
    use std::{mem::size_of, ptr::null};
    use windows_sys::Win32::{Foundation::{ERROR_NOT_FOUND, INVALID_HANDLE_VALUE}, NetworkManagement::IpHelper::*, Networking::WinSock::*};
    // This Windows probe uses ICMP for IPv4, and the neighbor cache for directly routed IPv6.
    let destination = match address {
        SocketAddr::V4(a) => SOCKADDR_INET { Ipv4: SOCKADDR_IN {
            sin_family: AF_INET,
            sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(a.ip().octets()) } },
            ..Default::default()
        } },
        SocketAddr::V6(a) => SOCKADDR_INET { Ipv6: SOCKADDR_IN6 {
            sin6_family: AF_INET6,
            sin6_addr: IN6_ADDR { u: IN6_ADDR_0 { Byte: a.ip().octets() } },
            Anonymous: SOCKADDR_IN6_0 { sin6_scope_id: a.scope_id() },
            ..Default::default()
        } },
    };
    let mut route = MIB_IPFORWARD_ROW2::default();
    let mut source = SOCKADDR_INET::default();
    // SAFETY: null asks Windows to select the interface and source. All out parameters are valid.
    match unsafe { GetBestRoute2(null(), 0, null(), &destination, 0, &mut route, &mut source) } {
        0 => {}
        ERROR_NOT_FOUND => return Peer::NoRoute,
        _ => return Peer::Unknown,
    }
    if let SocketAddr::V4(a) = address {
        let dest = u32::from_ne_bytes(a.ip().octets());
        // SAFETY: the echo handle is closed on every path and the aligned reply buffer is valid.
        let answered = unsafe {
            let handle = IcmpCreateFile();
            if handle == INVALID_HANDLE_VALUE { false } else {
                let mut reply = [ICMP_ECHO_REPLY::default(); 2];
                let count = IcmpSendEcho(handle, dest, null(), 0, null(), reply.as_mut_ptr().cast(), size_of::<[ICMP_ECHO_REPLY; 2]>() as u32, 500);
                IcmpCloseHandle(handle);
                count != 0 && reply[0].Status == 0 && reply[0].Address == dest
            }
        };
        if answered { return Peer::Answers; }
    }
    // SAFETY: GetBestRoute2 sets the family of NextHop and its corresponding union member.
    let on_link = unsafe { match route.NextHop.si_family {
        AF_INET => route.NextHop.Ipv4.sin_addr.S_un.S_addr == 0,
        AF_INET6 => route.NextHop.Ipv6.sin6_addr.u.Byte == [0; 16],
        _ => false,
    } };
    if !on_link { return Peer::Unknown; }
    let mut neighbor = MIB_IPNET_ROW2 { Address: destination, InterfaceIndex: route.InterfaceIndex, ..Default::default() };
    // SAFETY: Windows reads the address and interface index, then fills the caller-owned record.
    if unsafe { GetIpNetEntry2(&mut neighbor) } == 0 && neighbor.State == NlnsReachable {
        Peer::Answers
    } else {
        Peer::OnLinkSilent
    }
}

#[cfg(not(windows))]
fn peer_status(_: SocketAddr) -> Peer { Peer::Unknown }

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpListener};

    #[test]
    fn connection_messages_match_the_available_evidence() {
        use Access::*;
        use Transport::*;
        for (error, access, peer, local, public, expected) in [
            (Refused, Internet, Peer::Unknown, true, false, "isn't running on this computer"),
            (Refused, Internet, Peer::Unknown, false, false, "refused the connection"),
            (TimedOut, Internet, Peer::OnLinkSilent, false, false, "may be off or disconnected"),
            (TimedOut, Internet, Peer::Answers, false, false, "firewall may be blocking"),
            (NoRoute, Internet, Peer::NoRoute, false, false, "no network route"),
            (NetworkDown, None, Peer::Unknown, false, false, "no network connection"),
            (TimedOut, Local, Peer::Unknown, false, true, "no internet access"),
            (TimedOut, Internet, Peer::Unknown, false, true, "connection to port 443 timed out"),
        ] {
            let message = classify_transport(error, access, peer, local, public).detail("remote.example", 443);
            assert!(message.contains(expected), "{message}");
        }
    }

    #[tokio::test]
    async fn dashboard_probe_distinguishes_local_http_responses_without_credentials() {
        for (status, headers, body, expected) in [
            ("200 OK", "", "Hello", "something other than"),
            ("502 Bad Gateway", "", "", "returned HTTP 502"),
            ("530 Error", "", "Cloudflare error 1033", "error 1033"),
            ("302 Found", "Location: https://test.cloudflareaccess.com/cdn-cgi/access/login\r\n", "", "Cloudflare Access"),
            ("302 Found", "Location: /oauth2/sign_in\r\n", "", "sign-in page"),
            ("200 OK", "", r#"{"me":null,"setupNeeded":false,"methods":{}}"#, "saved address"),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (_, _) = listener.accept().await.unwrap(); // TCP reachability check
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.starts_with("get /api/auth/session http/1.1"));
                assert!(!request.contains("authorization:") && !request.contains("cookie:"));
                socket.write_all(format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            });
            let (probe, log) = timeout(Duration::from_secs(5), crate::steps::recorded(probe(&origin, None))).await.unwrap();
            let message = probe.detail();
            assert!(message.to_ascii_lowercase().contains(&expected.to_ascii_lowercase()), "{message}");
            // The log says what was asked and the status, never what came back or where it leads.
            let log = crate::steps::finish(log, &message).join("\n");
            assert!(log.contains(&format!("GET /api/auth/session from <address>: HTTP {}", &status[..3])), "{log}");
            assert!(log.contains("Connect to <address>, port ") && log.contains(": connected"), "{log}");
            for private in ["127.0.0.1", "cloudflareaccess", "oauth2", "Hello", "setupNeeded"] { assert!(!log.contains(private), "{log}"); }
            server.await.unwrap();
        }
    }
}
