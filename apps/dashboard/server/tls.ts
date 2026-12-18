// The self-signed certificate Remote Server serves in lan mode (server-config.ts).
//
// - One ECDSA P-256 key, made once and kept in <data>/tls/server.key (PKCS#8 PEM, owner-only where the platform has
//   modes). Hosts pin its public key when they pair, so the key is never replaced automatically: reissuing the
//   certificate (new addresses, near expiry) signs a new one with the same key, and the pin and paired hosts stay valid.
// - The certificate names this computer's hostname, hostname.local, localhost, every LAN IPv4 address and 127.0.0.1,
//   for two years. It is reissued when it expires within 30 days or stops naming a current address.
// - The pin is base64url (no padding) SHA-256 of the SubjectPublicKeyInfo DER (pairing-pin.ts, docs/security.md).
//
// Node parses certificates (X509Certificate) but can't write one. @peculiar/asn1-x509 encodes it: it is already in the
// dependency tree through @simplewebauthn/server, pure TypeScript with no native code, and needs no global polyfill
// (@peculiar/x509 would need reflect-metadata installed on the global Reflect). Node's crypto makes the key and signs.
import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { X509Certificate, createHash, createPrivateKey, createPublicKey, generateKeyPairSync, randomBytes, sign, type KeyObject } from "node:crypto";
import { hostname } from "node:os";
import { join } from "node:path";
import { AsnConvert, OctetString } from "@peculiar/asn1-schema";
import * as asn from "@peculiar/asn1-x509";
import { lanAddresses } from "./server-config.ts";

export const TLS_DIR = "tls";
export const KEY_FILE = "server.key";
export const CERT_FILE = "server.crt";
export const VALID_DAYS = 730;
export const RENEW_DAYS = 30;

export const keyPath = (dataDir: string) => join(dataDir, TLS_DIR, KEY_FILE);
export const certPath = (dataDir: string) => join(dataDir, TLS_DIR, CERT_FILE);

/** base64url (no padding) SHA-256 of a key's SubjectPublicKeyInfo DER. */
export function spkiPin(key: KeyObject | string): string {
  const pub = typeof key === "string" ? (key.includes("CERTIFICATE") ? new X509Certificate(key).publicKey : createPublicKey(key)) : key.type === "private" ? createPublicKey(key) : key;
  return createHash("sha256").update(pub.export({ type: "spki", format: "der" })).digest("base64url");
}

/** The names a certificate for this computer should carry now. */
export function currentNames(extraIps: string[] = []): { dns: string[]; ips: string[] } {
  const host = hostname().toLowerCase().replace(/[^a-z0-9-]/g, "");
  const dns = [...new Set([host, host && `${host}.local`, "localhost"].filter(Boolean))];
  const ips = [...new Set([...lanAddresses(), ...extraIps.filter(Boolean), "127.0.0.1"])];
  return { dns, ips };
}

export type CertInfo = { notBefore: Date; notAfter: Date; dns: string[]; ips: string[]; pin: string; fingerprint: string };

/** Reads the certificate in the data folder, or null when there is none or it can't be parsed. */
export function inspectCertificate(dataDir: string): CertInfo | null {
  try {
    return describe(readFileSync(certPath(dataDir), "utf8"));
  } catch {
    return null;
  }
}

function describe(pem: string): CertInfo {
  const cert = new X509Certificate(pem);
  const dns: string[] = [];
  const ips: string[] = [];
  for (const part of (cert.subjectAltName ?? "").split(/,\s*/)) {
    if (part.startsWith("DNS:")) dns.push(part.slice(4));
    else if (part.startsWith("IP Address:")) ips.push(part.slice(11));
  }
  return { notBefore: new Date(cert.validFrom), notAfter: new Date(cert.validTo), dns, ips, pin: spkiPin(cert.publicKey), fingerprint: cert.fingerprint256 };
}

/** Why a certificate should be reissued now, or "" when it is fine. */
export function renewalReason(info: CertInfo | null, names: { dns: string[]; ips: string[] }, now = new Date()): string {
  if (!info) return "there is no certificate yet";
  if (info.notAfter.getTime() <= now.getTime()) return "the certificate has expired";
  if (info.notAfter.getTime() - now.getTime() < RENEW_DAYS * 86400_000) return `the certificate expires within ${RENEW_DAYS} days`;
  const missing = [...names.ips.filter((ip) => !info.ips.includes(ip)), ...names.dns.filter((d) => !info.dns.includes(d))];
  if (missing.length) return `the certificate doesn't name ${missing.join(", ")}`;
  return "";
}

const pemOf = (label: string, der: Uint8Array) => `-----BEGIN ${label}-----\n${Buffer.from(der).toString("base64").match(/.{1,64}/g)!.join("\n")}\n-----END ${label}-----\n`;

const ext = (id: string, critical: boolean, value: object) => new asn.Extension({ extnID: id, critical, extnValue: new OctetString(AsnConvert.serialize(value)) });

/** A self-signed server certificate for `key`. Exported for tests. */
export function issueCertificate(key: KeyObject, names: { dns: string[]; ips: string[] }, now = new Date()): string {
  const spki = createPublicKey(key).export({ type: "spki", format: "der" });
  const name = new asn.Name([new asn.RelativeDistinguishedName([
    new asn.AttributeTypeAndValue({ type: "2.5.4.3", value: new asn.AttributeValue({ utf8String: `Remote Server on ${hostname()}`.slice(0, 64) }) }),
  ])]);
  const algorithm = new asn.AlgorithmIdentifier({ algorithm: "1.2.840.10045.4.3.2" }); // ecdsa-with-SHA256
  const serial = new Uint8Array(randomBytes(16));
  serial[0] = (serial[0]! & 0x7f) | 0x01;
  const keyId = createHash("sha1").update(spki).digest();
  const tbs = new asn.TBSCertificate({
    version: asn.Version.v3,
    serialNumber: serial.buffer,
    signature: algorithm,
    issuer: name,
    subject: name,
    validity: new asn.Validity({ notBefore: new Date(now.getTime() - 60_000), notAfter: new Date(now.getTime() + VALID_DAYS * 86400_000) }),
    subjectPublicKeyInfo: AsnConvert.parse(spki, asn.SubjectPublicKeyInfo),
    extensions: new asn.Extensions([
      ext(asn.id_ce_subjectAltName, false, new asn.SubjectAlternativeName([
        ...names.dns.map((d) => new asn.GeneralName({ dNSName: d })),
        ...names.ips.map((ip) => new asn.GeneralName({ iPAddress: ip })),
      ])),
      ext(asn.id_ce_basicConstraints, true, new asn.BasicConstraints({ cA: false })),
      ext(asn.id_ce_keyUsage, true, new asn.KeyUsage(asn.KeyUsageFlags.digitalSignature)),
      ext(asn.id_ce_extKeyUsage, false, new asn.ExtendedKeyUsage(["1.3.6.1.5.5.7.3.1"])), // serverAuth
      ext(asn.id_ce_subjectKeyIdentifier, false, new asn.SubjectKeyIdentifier(keyId)),
    ]),
  });
  const signature = sign("sha256", Buffer.from(AsnConvert.serialize(tbs)), key);
  const cert = new asn.Certificate({ tbsCertificate: tbs, signatureAlgorithm: algorithm, signatureValue: new Uint8Array(signature).buffer });
  return pemOf("CERTIFICATE", new Uint8Array(AsnConvert.serialize(cert)));
}

function writePrivate(file: string, body: string) {
  const tmp = `${file}.${process.pid}.tmp`;
  writeFileSync(tmp, body, { mode: 0o600 });
  if (process.platform !== "win32") chmodSync(tmp, 0o600);
  renameSync(tmp, file);
}

/** The key in the data folder, made the first time. Never replaced once it exists: hosts pin it. */
export function loadOrCreateKey(dataDir: string): KeyObject {
  const file = keyPath(dataDir);
  if (existsSync(file)) return createPrivateKey(readFileSync(file, "utf8"));
  mkdirSync(join(dataDir, TLS_DIR), { recursive: true, mode: 0o700 });
  const { privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  writePrivate(file, privateKey.export({ type: "pkcs8", format: "pem" }) as string);
  return privateKey;
}

export type Certificate = { key: string; cert: string; pin: string; info: CertInfo; reissued: string };

/**
 * The key and certificate to serve, reissuing the certificate with the same key when it is missing, expiring or stops
 * naming one of this computer's addresses (`force` reissues anyway). `reissued` says why, or is "".
 */
export function ensureCertificate(dataDir: string, { force = false, extraIps = [] as string[], now = new Date() } = {}): Certificate {
  const key = loadOrCreateKey(dataDir);
  const names = currentNames(extraIps);
  let info = inspectCertificate(dataDir);
  // A certificate made for another key (a restored or hand-copied file) is never served with this one.
  if (info && info.pin !== spkiPin(key)) info = null;
  let reason = force ? "a new certificate was asked for" : renewalReason(info, names, now);
  if (reason) {
    // Keep names the old certificate had (an address that is away for now) unless it is being replaced for them.
    const merged = info && !force ? { dns: [...new Set([...names.dns, ...info.dns])], ips: [...new Set([...names.ips, ...info.ips])] } : names;
    writeFileSync(certPath(dataDir), issueCertificate(key, merged, now));
    info = inspectCertificate(dataDir)!;
  }
  return { key: key.export({ type: "pkcs8", format: "pem" }) as string, cert: readFileSync(certPath(dataDir), "utf8"), pin: info!.pin, info: info!, reissued: reason };
}
