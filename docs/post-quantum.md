# Post-quantum protection

What Remote Connect does today against an attacker who will have a quantum computer, and what is left. Remote as a whole can't claim quantum resistance: the browser's connection, sign-in and stored secrets are the server's side, see [Remote Server's security page](https://github.com/useremote/server/blob/main/docs/security.md).

## Why

- **Recorded traffic.** An adversary can retain today's classical ECDHE handshakes and encrypted traffic, then use a sufficiently capable future quantum computer to recover session keys. Forward secrecy against later theft of a certificate key does not prevent this. Screen contents, files, clipboard data, terminal output, passwords and long-lived device tokens can remain valuable after a session expires.
- **Future impersonation.** The same capability could recover signing keys from RSA, ECDSA or Ed25519 public keys and forge certificates, passkey assertions or releases. A forged signature alone does not decrypt an old forward-secret session. A hybrid key exchange alone does not prevent future active impersonation.
- **Symmetric secrets.** Shor's algorithm does not target SHA-256 preimages, HMAC or scrypt. Idealized quantum search takes roughly 2^128 queries for a uniform 256-bit secret. That estimate does not extend to human passwords or imply that an attacker can query a rate-limited online service in superposition. [NIST recommendations](https://csrc.nist.gov/projects/post-quantum-cryptography/faqs)

[NIST FIPS 203](https://csrc.nist.gov/pubs/fips/203/final) specifies ML-KEM for establishing secrets. [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) specifies ML-DSA for signatures. [RFC 10024](https://datatracker.ietf.org/doc/rfc10024/) combines X25519 with ML-KEM-768 in TLS 1.3 as `X25519MLKEM768` (group 4588, `0x11ec`). Use the final group, avoiding obsolete Kyber draft identifiers. Using a standardized algorithm does not establish FIPS module validation.

## Connections

`src/tls.rs` configures every connection the app makes, to the dashboard (WSS) and to GitHub (HTTPS): rustls with AWS-LC, which offers the hybrid group `X25519MLKEM768` first and falls back to X25519 when the other side doesn't support it. Certificates are checked by Windows' own verifier, or against the pin for a dashboard on this network. They still use classical signatures. The server decides which group is used on its side, so check the negotiated group at whatever terminates TLS there.

The hybrid share adds about 2 KB to a handshake and nothing to a video frame.

Two paths need no change. The engine is a child process that talks over pipes. The Wake-on-LAN packet is unauthenticated by design and stays on the local network.

## Pairing and the device credential

The code's secret has 128 random bits, works once for 10 minutes and never crosses the wire. The device credential has 256 random bits, is kept in Windows Credential Manager and is sent as a bearer token inside TLS. Neither needs replacing. A session recorded over classical TLS could one day reveal a credential that is still valid, so pair a computer again if its server only recently gained hybrid TLS and that matters to you. See [pairing](security.md#pairing-and-device-credentials).

The permission prompt helper seals its records with X25519 keys, inside the TLS connection. That layer is classical. See [sealed records](uac-internals.md#sealed-records).

## Releases

Every release manifest is signed with Ed25519 and pure ML-DSA-65. An app built with both public keys requires both signatures before it reads the manifest, so forging Ed25519 alone can't authorize another installer. An app built with only the Ed25519 key has no post-quantum protection. See [release signing](security.md#release-signing).

The ML-DSA check uses `aws-lc-rs`, the library TLS already uses. No independent audit of this exact version and path is known.

### GitHub and Windows

The public-repository build uses GitHub's [Sigstore-based attestations](https://docs.github.com/en/actions/concepts/security/artifact-attestations) for the installer and manifest. The workflow does not select the service signing algorithm. Inspect published bundles before attributing a specific algorithm. GitHub identity, runner integrity, HTTPS, tag controls and classical provenance signatures remain separate dependencies. Preserve pinned actions, environment review and provenance checks. Provider-wide post-quantum signing is externally controlled. Two keys accessible to the same compromised job can both be misused. Separate signing authority where practical.

No Authenticode signing step was evident in the reviewed workflow or Tauri configuration. A signed manifest does not give Windows a verified publisher. If a trusted code-signing identity is available, sign embedded executables before packaging and the installer before hashing or attesting. Use [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) with SHA-256 file and timestamp digests, an RFC 3161 timestamp and `verify /pa`. This adds certificate data and timestamp service latency. Classical publisher and timestamp keys still face future forgery. Defer ML-DSA Authenticode until the CA, signer, timestamp service and Windows trust policy interoperate across supported systems.
