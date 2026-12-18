// Pinned pairing: how a Remote Host pairs with a dashboard whose certificate no platform trusts, such as Remote
// Server's own self-signed one on a home network (docs/security.md#pinned-pairing).
//
// The pin is the unpadded base64url SHA-256 of the leaf certificate's SubjectPublicKeyInfo DER. It is public: it
// names the server's key, it doesn't unlock anything. A host that saved it accepts only that key for that origin.
import { createHash, createHmac, timingSafeEqual, X509Certificate } from "node:crypto";

export const PIN_PATTERN = /^[A-Za-z0-9_-]{43}$/;

let pin: string | null = null;

/** Set by the server once its own HTTPS listener runs (lan mode), null otherwise (local and proxy modes). */
export function setServerPin(next: string | null) {
  if (next !== null && !PIN_PATTERN.test(next)) throw new Error("A pin is the base64url SHA-256 of a public key.");
  pin = next;
}

/** The pin of the certificate this server presents itself, or null when a proxy or nothing terminates TLS here. */
export function serverPin() {
  return pin;
}

/** One DER element at `at`: where its content starts and where the element ends. Definite lengths only. */
function element(der: Buffer, at: number) {
  if (at + 2 > der.length) throw new Error("Truncated certificate.");
  let length = der[at + 1]!, start = at + 2;
  if (length & 0x80) {
    const bytes = length & 0x7f;
    if (bytes === 0 || bytes > 4 || start + bytes > der.length) throw new Error("Unsupported certificate length.");
    length = 0;
    for (let i = 0; i < bytes; i++) length = length * 256 + der[start + i]!;
    start += bytes;
  }
  if (start + length > der.length) throw new Error("Truncated certificate.");
  return { tag: der[at]!, start, end: start + length };
}

/** The SubjectPublicKeyInfo element of an X.509 certificate, tag and length included, exactly as it was signed. */
export function spkiOf(certificate: Buffer) {
  const cert = element(certificate, 0), tbs = element(certificate, cert.start);
  let at = tbs.start;
  if (element(certificate, at).tag === 0xa0) at = element(certificate, at).end; // [0] version
  for (let skip = 0; skip < 5; skip++) at = element(certificate, at).end; // serial, signature, issuer, validity, subject
  const spki = element(certificate, at);
  if (spki.tag !== 0x30) throw new Error("No public key in the certificate.");
  return certificate.subarray(at, spki.end);
}

/** The pin of a PEM or DER certificate. With a chain in PEM, the first (leaf) certificate counts. */
export function pinOf(certificate: string | Buffer) {
  const der = new X509Certificate(certificate).raw;
  return createHash("sha256").update(spkiOf(der)).digest("base64url");
}

/**
 * The pinned enroll's MACs, keyed by the normalized pairing code (10 characters, no dash):
 * - id, sent by the host: proves it knows the code, bound to this connection's nonce and the key it saw.
 * - proof, sent back with the credential: proves this server knows the code and holds the pinned key.
 * A man in the middle has a different key, so neither MAC it relays matches, and it learns no code it could replay.
 */
export function enrollId(code: string, nonce: string, pinSeen: string) {
  return createHmac("sha256", code).update(`remote-enroll-id-v1|${nonce}|${pinSeen}`).digest("base64url");
}

export function enrollProof(code: string, nonce: string, pinHeld: string) {
  return createHmac("sha256", code).update(`remote-enroll-proof-v1|${nonce}|${pinHeld}`).digest("base64url");
}

/** Constant-time comparison of two MACs or pins. */
export function sameMac(a: string, b: string) {
  const x = Buffer.from(a), y = Buffer.from(b);
  return x.length === y.length && timingSafeEqual(x, y);
}

/**
 * The link Add device offers: Remote Host opens it, shows "Pair with <host>?", and pairs over a connection that accepts
 * only the pinned key. Same parameters as apps/desktop/src/deeplink.rs reads.
 */
export function pairLink(origin: string, code: string, linkPin: string) {
  const query = new URLSearchParams({ o: origin, c: code, p: linkPin });
  return "remote-host://pair?" + query.toString();
}

/**
 * A short form of the pin for people to compare: the first 80 bits of its hash in Crockford base32,
 * `XXXX-XXXX-XXXX-XXXX`. Add device shows it; Remote Host shows the one it saw or was given (tls.rs fingerprint).
 */
export function pinFingerprint(value: string) {
  if (!PIN_PATTERN.test(value)) throw new Error("Invalid certificate pin.");
  const alphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
  let bits = BigInt("0x" + Buffer.from(value, "base64url").subarray(0, 10).toString("hex"));
  let out = "";
  for (let i = 0; i < 16; i++) {
    out = alphabet[Number(bits & 31n)] + out;
    bits >>= 5n;
  }
  return out.match(/.{4}/g)!.join("-");
}
