// Release signature checks for the update check. Kept apart from update.ts so tests can call it
// without the network. See packages/shared/releases.ts for what makes a release installable.
import { createHash, createPublicKey, verify } from "node:crypto";
import { SIGNATURE_CONTEXT } from "@remote/shared/releases";

// An Ed25519 SubjectPublicKeyInfo is this fixed prefix followed by the raw 32-byte key.
const ED25519_SPKI_PREFIX = Buffer.from("302a300506032b6570032100", "hex");

/** Parses trusted keys (base64 of the raw 32 bytes). An invalid entry is an error, not a skipped key. */
export function trustedKeys(list: readonly string[]) {
  return list.map((b64, i) => {
    const raw = Buffer.from(b64, "base64");
    if (raw.length !== 32 || raw.toString("base64") !== b64) throw new Error(`Release signing key ${i + 1} isn't a base64 Ed25519 public key.`);
    return createPublicKey({ key: Buffer.concat([ED25519_SPKI_PREFIX, raw]), format: "der", type: "spki" });
  });
}

/** True when `signature` (base64 text, as in remote-release.json.sig) signs the manifest's exact bytes under one of the keys. */
export function verifyManifest(manifest: Buffer, signature: string, keys: ReturnType<typeof trustedKeys>) {
  const sig = Buffer.from(signature.trim(), "base64");
  if (sig.length !== 64) return false;
  const signed = Buffer.concat([Buffer.from(SIGNATURE_CONTEXT, "utf8"), manifest]);
  return keys.some((key) => verify(null, signed, key, sig));
}

export const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");
