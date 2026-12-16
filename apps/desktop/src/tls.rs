//! The TLS configuration for every connection this app makes: the dashboard link (WSS) and the update check
//! (HTTPS). rustls with AWS-LC offers the hybrid post-quantum key exchange X25519MLKEM768 first, so a
//! recorded session can't later be decrypted with a quantum computer, and falls back to X25519 when the
//! server or proxy doesn't support it. Certificates are checked by Windows' own verifier, so enterprise
//! roots and revocation work as they did with Windows' TLS. See docs/post-quantum.md.

use std::sync::{Arc, OnceLock};

use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt;

/// The shared client configuration, or an error when the platform verifier can't start.
pub fn client_config() -> Result<Arc<ClientConfig>, String> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_platform_verifier()
                .map(|b| Arc::new(b.with_no_client_auth()))
                .map_err(|e| format!("Couldn't set up certificate checks: {e}"))
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hybrid_post_quantum_group_is_offered_first() {
        let config = client_config().unwrap();
        let groups: Vec<_> = config.crypto_provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups.first(), Some(&rustls::NamedGroup::X25519MLKEM768), "{groups:?}");
        assert!(groups.contains(&rustls::NamedGroup::X25519), "classical fallback stays: {groups:?}");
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
