//! The TLS configuration for every connection this app makes: the dashboard link (WSS) and the update check
//! (HTTPS). rustls with AWS-LC offers the hybrid post-quantum key exchange X25519MLKEM768 first, so a
//! recorded session can't later be decrypted with a quantum computer, and falls back to X25519 when the
//! server or proxy doesn't support it. Certificates are checked by Windows' own verifier, so enterprise
//! roots and revocation work as they did with Windows' TLS. See docs/post-quantum.md.
//!
//! Pinned dashboards (docs/security.md#pairing-and-device-credentials): a dashboard on this network may present its own self-signed
//! certificate, such as Remote Server in its home network mode. Such an origin is paired with a pin, the unpadded
//! base64url SHA-256 of its certificate's SubjectPublicKeyInfo, and from then on its connections accept only a leaf
//! certificate with exactly that public key ([`PinnedVerifier`]): the chain, names and dates are not checked, but the
//! handshake signature is, so only the holder of that key can connect. There is no fallback to Windows' verifier for a
//! pinned origin. Pins are used only for origins on this network ([`pinnable`]): a dashboard with a public name keeps
//! needing a certificate Windows trusts, so a man in the middle on the way to it can't offer a key of its own.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex, OnceLock},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::CryptoProvider,
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use rustls_platform_verifier::BuilderVerifierExt;
use sha2::{Digest, Sha256};

fn provider() -> Arc<CryptoProvider> {
    static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    PROVIDER.get_or_init(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider())).clone()
}

/// The shared client configuration, or an error when the platform verifier can't start.
pub fn client_config() -> Result<Arc<ClientConfig>, String> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_platform_verifier()
                .map(|b| Arc::new(b.with_no_client_auth()))
                .map_err(|e| format!("Couldn't set up certificate checks: {e}"))
        })
        .clone()
}

fn custom_config(verifier: Arc<dyn ServerCertVerifier>) -> Result<Arc<ClientConfig>, String> {
    Ok(Arc::new(
        ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth(),
    ))
}

/// A client configuration that accepts only a server holding the key `pin` names.
pub fn pinned_config(pin: &str) -> Result<Arc<ClientConfig>, String> {
    if !valid_pin(pin) {
        return Err("Invalid certificate pin.".into());
    }
    custom_config(Arc::new(PinnedVerifier { pin: pin.to_owned(), provider: provider() }))
}

/// A configuration for a first contact: it accepts any certificate whose handshake signature checks out and records
/// what it saw in `seen`, including whether Windows trusts it. Nothing secret may be sent over such a connection
/// until the dashboard has proved it holds that key (the pinned enroll in bridge.rs).
pub fn capturing_config(seen: Arc<Mutex<Option<Seen>>>) -> Result<Arc<ClientConfig>, String> {
    let platform = rustls_platform_verifier::Verifier::new(provider()).map_err(|e| format!("Couldn't set up certificate checks: {e}"))?;
    custom_config(Arc::new(CapturingVerifier { platform: Arc::new(platform), provider: provider(), seen }))
}

/// A pin: 32 bytes as unpadded base64url.
pub fn valid_pin(pin: &str) -> bool {
    pin.len() == 43 && pin.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && URL_SAFE_NO_PAD.decode(pin).is_ok_and(|bytes| bytes.len() == 32)
}

/// The pin of a certificate: base64url SHA-256 of its SubjectPublicKeyInfo DER, or None when it doesn't parse.
pub fn pin_of(certificate: &CertificateDer<'_>) -> Option<String> {
    let parsed = webpki::EndEntityCert::try_from(certificate).ok()?;
    Some(URL_SAFE_NO_PAD.encode(Sha256::digest(parsed.subject_public_key_info().as_ref())))
}

/// Whether two pins (or MACs) are equal, in constant time.
pub fn same(a: &str, b: &str) -> bool {
    aws_lc_rs::constant_time::verify_slices_are_equal(a.as_bytes(), b.as_bytes()).is_ok()
}

/// Whether an origin may be used with a pin: https on this network. That is a loopback or private IPv4 address
/// (10/8, 172.16/12, 192.168/16, link-local 169.254/16, shared 100.64/10 as private VPNs use), a unique local or
/// link-local IPv6 address, or a local name: one label, or ending in .local, .lan, .home, .home.arpa, .internal or
/// .localdomain, none of which can be a public name.
pub fn pinnable(origin: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(origin) else { return false };
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else { return false };
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        return local_ip(ip);
    }
    // The URL parser turned every numeric spelling of an IPv4 address into dotted form, so this is a name.
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    !name.is_empty() && (!name.contains('.') || [".local", ".lan", ".home", ".home.arpa", ".internal", ".localdomain"].iter().any(|s| name.ends_with(s)))
}

fn local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

// ---------- pins this app holds ----------

fn pins() -> std::sync::MutexGuard<'static, HashMap<String, String>> {
    static PINS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    PINS.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Connections to `origin` accept only the key `pin` names from now on, or Windows' verifier again with None.
/// Refused for origins that may not be pinned.
pub fn set_pin(origin: &str, pin: Option<&str>) -> Result<(), String> {
    match pin {
        Some(pin) if !valid_pin(pin) => Err("Invalid certificate pin.".into()),
        Some(_) if !pinnable(origin) => Err("Only a dashboard on this network can use its own certificate.".into()),
        Some(pin) => {
            pins().insert(origin.to_owned(), pin.to_owned());
            Ok(())
        }
        None => {
            pins().remove(origin);
            Ok(())
        }
    }
}

/// The pin connections to `origin` must match, if it has one.
pub fn pin_for(origin: &str) -> Option<String> {
    pins().get(origin).cloned()
}

/// The configuration for a connection to `origin` (an https origin): pinned when it has a pin, Windows' otherwise.
pub fn config_for(origin: &str) -> Result<Arc<ClientConfig>, String> {
    match pin_for(origin) {
        Some(pin) => pinned_config(&pin),
        None => client_config(),
    }
}

// ---------- verifiers ----------

/// What the pinned verifier refuses a different key with, so callers can tell it from other certificate problems.
#[derive(Debug)]
struct PinMismatch;

impl std::fmt::Display for PinMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the certificate's key isn't the pinned one")
    }
}

impl std::error::Error for PinMismatch {}

/// Whether a certificate was refused because its key isn't the pinned one.
pub fn pin_mismatch(error: &CertificateError) -> bool {
    matches!(error, CertificateError::Other(other) if other.0.downcast_ref::<PinMismatch>().is_some())
}

/// Accepts exactly one public key. The handshake signature is still checked against it, so a server that merely
/// copied the certificate can't complete the handshake.
#[derive(Debug)]
pub struct PinnedVerifier {
    pin: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime)
        -> Result<ServerCertVerified, rustls::Error> {
        match pin_of(end_entity) {
            Some(pin) if same(&pin, &self.pin) => Ok(ServerCertVerified::assertion()),
            Some(_) => Err(rustls::Error::InvalidCertificate(CertificateError::Other(rustls::OtherError(Arc::new(PinMismatch))))),
            None => Err(rustls::Error::InvalidCertificate(CertificateError::BadEncoding)),
        }
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// What a first contact saw: the server's pin, and whether Windows trusts its certificate for that name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub pin: String,
    pub trusted: bool,
}

#[derive(Debug)]
struct CapturingVerifier {
    platform: Arc<dyn ServerCertVerifier>,
    provider: Arc<CryptoProvider>,
    seen: Arc<Mutex<Option<Seen>>>,
}

impl ServerCertVerifier for CapturingVerifier {
    fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>], name: &ServerName<'_>, ocsp: &[u8], now: UnixTime)
        -> Result<ServerCertVerified, rustls::Error> {
        let pin = pin_of(end_entity).ok_or(rustls::Error::InvalidCertificate(CertificateError::BadEncoding))?;
        let trusted = self.platform.verify_server_cert(end_entity, intermediates, name, ocsp, now).is_ok();
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(Seen { pin, trusted });
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

// ---------- the enrollment's MACs (protocol/protocol.json has the dashboard's) ----------

const ENROLL_ID: &str = "remote-enroll-id-v2";
const ENROLL_PROOF: &str = "remote-enroll-proof-v2";

fn mac(secret: &[u8], label: &str, nonce: &str, origin: &str, pin: Option<&str>) -> String {
    use aws_lc_rs::hmac;
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    URL_SAFE_NO_PAD.encode(hmac::sign(&key, format!("{label}|{nonce}|{origin}|{}", pin.unwrap_or_default()).as_bytes()).as_ref())
}

/// What the host sends instead of the code's secret: proves it holds it, bound to this nonce, the origin the code names
/// and the pin it connected with (none for a certificate Windows trusts).
pub fn enroll_id(secret: &[u8], nonce: &str, origin: &str, pin: Option<&str>) -> String {
    mac(secret, ENROLL_ID, nonce, origin, pin)
}

/// The dashboard's proof, for tests that play the dashboard.
#[cfg(test)]
pub fn enroll_proof(secret: &[u8], nonce: &str, origin: &str, pin: Option<&str>) -> String {
    mac(secret, ENROLL_PROOF, nonce, origin, pin)
}

/// Whether the dashboard's proof shows it holds the secret too, for this nonce, origin and pin.
pub fn proof_matches(secret: &[u8], nonce: &str, origin: &str, pin: Option<&str>, proof: &str) -> bool {
    same(&mac(secret, ENROLL_PROOF, nonce, origin, pin), proof)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EC_PIN: &str = "Z4VEFU0mgUOi6Zg4g2Izym0BnD_JrfVlIxQ3j9kU4DE";
    const RSA_PIN: &str = "aFnvTDhS2ZHC3JKqCyGlTRfxhYLVopHL3I0eKFxlAts";
    fn ec() -> CertificateDer<'static> { CertificateDer::from(include_bytes!("../protocol/certificates/pinned-ec.der").to_vec()) }
    fn rsa() -> CertificateDer<'static> { CertificateDer::from(include_bytes!("../protocol/certificates/pinned-rsa.der").to_vec()) }

    #[test]
    fn the_hybrid_post_quantum_group_is_offered_first() {
        let config = client_config().unwrap();
        let groups: Vec<_> = config.crypto_provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups.first(), Some(&rustls::NamedGroup::X25519MLKEM768), "{groups:?}");
        assert!(groups.contains(&rustls::NamedGroup::X25519), "classical fallback stays: {groups:?}");
        let pinned = pinned_config(EC_PIN).unwrap();
        assert_eq!(pinned.crypto_provider().kx_groups.first().map(|g| g.name()), Some(rustls::NamedGroup::X25519MLKEM768));
    }

    #[test]
    fn pins_are_the_hash_of_the_public_key() {
        // Computed with openssl: x509 -pubkey | pkey -pubin -outform der | dgst -sha256 (protocol/certificates).
        let shared = &crate::shared_protocol()["certificates"];
        assert_eq!((&shared["pinned-ec.der"], &shared["pinned-rsa.der"]), (&EC_PIN.into(), &RSA_PIN.into()));
        assert_eq!(pin_of(&ec()).as_deref(), Some(EC_PIN));
        assert_eq!(pin_of(&rsa()).as_deref(), Some(RSA_PIN));
        assert_eq!(pin_of(&CertificateDer::from(vec![0x30, 0x03, 0x02, 0x01, 0x01])), None);
        assert!(valid_pin(EC_PIN));
        for bad in ["", "Z4VEFU0mgUOi6Zg4g2Izym0BnD_JrfVlIxQ3j9kU4D", "Z4VEFU0mgUOi6Zg4g2Izym0BnD+JrfVlIxQ3j9kU4DE", "Z4VEFU0mgUOi6Zg4g2Izym0BnD_JrfVlIxQ3j9kU4DE=",
            "Z4VEFU0mgUOi6Zg4g2Izym0BnD_JrfVlIxQ3j9kU4DF"] {
            assert!(!valid_pin(bad), "{bad}");
        }
        assert!(pinned_config("nope").is_err());
    }

    #[test]
    fn the_pinned_verifier_accepts_only_its_key() {
        let verifier = PinnedVerifier { pin: EC_PIN.into(), provider: provider() };
        let name = ServerName::try_from("192.168.1.20").unwrap();
        let now = UnixTime::now();
        assert!(verifier.verify_server_cert(&ec(), &[], &name, &[], now).is_ok());
        // Any name: a pinned origin is reached by address, and the key is what counts.
        assert!(verifier.verify_server_cert(&ec(), &[], &ServerName::try_from("other.example").unwrap(), &[], now).is_ok());
        let refused = |cert: &CertificateDer<'_>| match verifier.verify_server_cert(cert, &[], &name, &[], now) {
            Err(rustls::Error::InvalidCertificate(why)) => why,
            other => panic!("{other:?}"),
        };
        assert!(pin_mismatch(&refused(&rsa())), "another key");
        assert!(!pin_mismatch(&refused(&CertificateDer::from(vec![1, 2, 3]))), "garbage isn't a key mismatch");
        // An intermediate with the pinned key doesn't help a leaf without it.
        assert!(verifier.verify_server_cert(&rsa(), &[ec()], &name, &[], now).is_err());
        let rsa_verifier = PinnedVerifier { pin: RSA_PIN.into(), provider: provider() };
        assert!(rsa_verifier.verify_server_cert(&ec(), &[], &name, &[], now).is_err());
        assert!(!verifier.supported_verify_schemes().is_empty());
    }

    #[test]
    fn a_first_contact_records_the_key_and_whether_windows_trusts_it() {
        let seen = Arc::new(Mutex::new(None));
        let platform = rustls_platform_verifier::Verifier::new(provider()).unwrap();
        let verifier = CapturingVerifier { platform: Arc::new(platform), provider: provider(), seen: seen.clone() };
        let name = ServerName::try_from("127.0.0.1").unwrap();
        assert!(verifier.verify_server_cert(&ec(), &[], &name, &[], UnixTime::now()).is_ok());
        assert_eq!(*seen.lock().unwrap(), Some(Seen { pin: EC_PIN.into(), trusted: false }), "self-signed");
        assert!(verifier.verify_server_cert(&CertificateDer::from(vec![1, 2, 3]), &[], &name, &[], UnixTime::now()).is_err());
    }

    #[test]
    fn only_origins_on_this_network_take_a_pin() {
        for ok in ["https://192.168.1.20:8443", "https://10.0.0.2", "https://172.16.5.1:1", "https://172.31.255.255", "https://169.254.1.1",
            "https://100.100.1.2:8443", "https://127.0.0.1:8443", "https://desktop-7q2:8443", "https://nas.local", "https://box.home.arpa",
            "https://server.lan:8443", "https://[fd00::1]:8443", "https://[fe80::1]", "https://nas.home", "https://pc.localdomain:8443"] {
            assert!(pinnable(ok), "{ok}");
        }
        for bad in ["https://remote.example.com", "https://8.8.8.8", "https://172.32.0.1", "https://100.128.0.1", "http://192.168.1.20:8443",
            "https://[2001:db8::1]", "https://local.example.com", "wss://192.168.1.2", "not a url", "https://home.example.com",
            "https://evilhome.com", "https://localdomain.example"] {
            assert!(!pinnable(bad), "{bad}");
        }
        assert!(set_pin("https://remote.example.com", Some(EC_PIN)).is_err());
        assert!(set_pin("https://192.168.9.9", Some("short")).is_err());
        set_pin("https://192.168.9.9", Some(EC_PIN)).unwrap();
        assert_eq!(pin_for("https://192.168.9.9").as_deref(), Some(EC_PIN));
        set_pin("https://192.168.9.9", None).unwrap();
        assert_eq!(pin_for("https://192.168.9.9"), None);
    }

    #[test]
    fn enroll_macs_match_the_dashboard() {
        // The same values as the dashboard gives for the secret 0..15 and the nonce "bm9uY2U".
        let secret: [u8; 16] = core::array::from_fn(|i| i as u8);
        let origin = "https://192.168.1.20:8443";
        let id = enroll_id(&secret, "bm9uY2U", origin, Some(EC_PIN));
        assert_eq!(id, "Fb_PSvm24Rvwa2zsLKZOWxPXqnRmV7J1W3VC2C1_QSo");
        assert_eq!(enroll_id(&secret, "bm9uY2U", "http://localhost:5173", None), "DqVpxXfRIF6AJaxEANkTSe75EXa_YZmQWNpLdcCCXQw");
        let proof = "PHBf6uv2NWghdHWokt_nwtGMZMG-Njpl3a5fyXNMLpc";
        assert!(proof_matches(&secret, "bm9uY2U", origin, Some(EC_PIN), proof));
        let shared = &crate::shared_protocol()["pairing"];
        assert_eq!((&shared["nonce"], &shared["pinned"]["id"], &shared["pinned"]["proof"]), (&"bm9uY2U".into(), &id.as_str().into(), &proof.into()));
        assert_eq!(shared["local"]["id"], enroll_id(&secret, "bm9uY2U", "http://localhost:5173", None));
        assert_eq!(shared["idLabel"], ENROLL_ID);
        assert_eq!(shared["proofLabel"], ENROLL_PROOF);
        assert!(!proof_matches(&secret, "bm9uY2U", origin, Some(RSA_PIN), proof), "another key");
        assert!(!proof_matches(&secret, "bm9uY2U", origin, None, proof), "no key");
        assert!(!proof_matches(&secret, "bm9uY2U", "https://192.168.1.21:8443", Some(EC_PIN), proof), "another origin");
        assert!(!proof_matches(&[0u8; 16], "bm9uY2U", origin, Some(EC_PIN), proof), "another secret");
        assert!(!proof_matches(&secret, "bm9uY2U", origin, Some(EC_PIN), &id), "the id isn't the proof");
    }

    /// Needs the network: `cargo test -- --ignored negotiates_hybrid`.
    #[test]
    #[ignore]
    fn negotiates_hybrid_with_a_server_that_supports_it() {
        use std::io::{Read, Write};
        let name = "cloudflare.com".try_into().unwrap();
        let mut conn = rustls::ClientConnection::new(client_config().unwrap(), name).unwrap();
        let mut sock = std::net::TcpStream::connect("cloudflare.com:443").unwrap();
        let mut tls = rustls::Stream::new(&mut conn, &mut sock);
        tls.write_all(b"HEAD / HTTP/1.1\r\nHost: cloudflare.com\r\nConnection: close\r\n\r\n").unwrap();
        let mut buf = [0u8; 64];
        let _ = tls.read(&mut buf).unwrap();
        let group = conn.negotiated_key_exchange_group().map(|g| g.name());
        assert_eq!(group, Some(rustls::NamedGroup::X25519MLKEM768));
    }
}
