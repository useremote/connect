// Writes remote-release.json for a release build and, when a signing key is given, signs it.
//   node .github/release-manifest.mjs <dir>
// <dir> holds the built files. The manifest lists the host installer and ENGINE_COMMIT.txt with
// their sizes and SHA-256. The version comes from apps/desktop/tauri.conf.json, and the build stops
// when apps/desktop/Cargo.toml or apps/dashboard/package.json disagree with it.
//
// The manifest records BRIDGE_PROTOCOL (packages/shared/releases.ts), so host apps skip releases
// their dashboard can't serve.
//
// REMOTE_RELEASE_SIGNING_KEY, an Ed25519 private key in PKCS #8 PEM, signs the manifest into
// remote-release.json.sig (base64). Without it the manifest stays unsigned and no copy of Remote
// treats the build as installable. The signing key must match REMOTE_RELEASE_PUBLIC_KEY (base64 of
// the raw 32-byte public key, printed here), which the desktop build embeds with
// option_env!("REMOTE_RELEASE_PUBLIC_KEY") and the dashboard server reads from its environment at
// runtime. See docs/configuration.md. Format: packages/shared/releases.ts.
//
// REMOTE_RELEASE_SIGN_LATER=1 marks the build job, which never has the key. It says the sign job signs the
// manifest only when REMOTE_RELEASE_PUBLIC_KEY is set, since the sign job is skipped without it, and warns
// otherwise. The public key is not part of the manifest, so build and sign write the same bytes.
import { createHash, createPrivateKey, createPublicKey, sign } from "node:crypto";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { BRIDGE_PROTOCOL } from "../packages/shared/releases.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
export const MANIFEST_NAME = "remote-release.json";
export const SIGNATURE_NAME = "remote-release.json.sig";
export const SIGNATURE_CONTEXT = "remote-release-manifest-v1\n";

function fail(message) {
  console.error(message);
  process.exit(1);
}

export function releaseVersion(repo = root) {
  const tauri = JSON.parse(readFileSync(join(repo, "apps/desktop/tauri.conf.json"), "utf8")).version;
  const dashboard = JSON.parse(readFileSync(join(repo, "apps/dashboard/package.json"), "utf8")).version;
  const cargo = /^version\s*=\s*"([^"]+)"/m.exec(readFileSync(join(repo, "apps/desktop/Cargo.toml"), "utf8"))?.[1];
  if (!/^\d+\.\d+\.\d+$/.test(tauri ?? "")) throw new Error(`tauri.conf.json has version ${tauri}, which isn't a stable release version.`);
  if (dashboard !== tauri || cargo !== tauri) throw new Error(`Versions disagree: tauri.conf.json ${tauri}, Cargo.toml ${cargo}, dashboard package.json ${dashboard}.`);
  return tauri;
}

export function buildManifest({ dir, version, commit, engineCommit }) {
  const files = [`Remote_${version}_x64-setup.exe`, "ENGINE_COMMIT.txt"].map((name) => {
    const path = join(dir, name);
    if (!existsSync(path)) throw new Error(`${name} is missing from ${dir}.`);
    const data = readFileSync(path);
    if (name === "ENGINE_COMMIT.txt" && data.toString("utf8").trim() !== engineCommit) throw new Error("Engine marker does not match the pinned engine commit.");
    if (!data.length || data.length > (name === "ENGINE_COMMIT.txt" ? 128 : 256 * 1024 * 1024)) throw new Error("Invalid release file size.");
    return { name, size: data.length, sha256: createHash("sha256").update(data).digest("hex") };
  });
  for (const [what, sha] of [["commit", commit], ["engine commit", engineCommit]]) if (!/^[0-9a-f]{40}$/.test(sha)) throw new Error(`The ${what} ${sha} isn't a full SHA-1.`);
  return { schema: 1, product: "remote", channel: "stable", version, commit, engineCommit, protocol: BRIDGE_PROTOCOL, files };
}

/** Signs the manifest bytes. Returns the base64 signature and the base64 raw public key. */
export function signManifest(bytes, privatePem) {
  const key = createPrivateKey(privatePem);
  if (key.asymmetricKeyType !== "ed25519") throw new Error("The release signing key must be Ed25519.");
  const signature = sign(null, Buffer.concat([Buffer.from(SIGNATURE_CONTEXT, "utf8"), bytes]), key).toString("base64");
  const publicKey = createPublicKey(key).export({ format: "der", type: "spki" }).subarray(-32).toString("base64");
  return { signature, publicKey };
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const dir = process.argv[2];
  if (!dir || process.argv.length > 3) fail("Usage: node .github/release-manifest.mjs <dir>");
  try {
    const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
    const version = releaseVersion();
    const manifest = buildManifest({ dir, version, commit: git("rev-parse", "HEAD"), engineCommit: git("rev-parse", "HEAD:engine") });
    if (process.env.GITHUB_REF !== "refs/heads/main") manifest.channel = "development";
    const bytes = Buffer.from(JSON.stringify(manifest, null, 2) + "\n", "utf8");
    writeFileSync(join(dir, MANIFEST_NAME), bytes);
    console.log(`Wrote ${MANIFEST_NAME} for Remote ${version}.`);
    const pem = process.env.REMOTE_RELEASE_SIGNING_KEY;
    if (manifest.channel !== "stable") {
      console.log(`::notice::This is a development build (not main), so the manifest is left unsigned. Remote won't treat it as installable.`);
    } else if (!pem && process.env.REMOTE_RELEASE_SIGN_LATER === "1" && process.env.REMOTE_RELEASE_PUBLIC_KEY) {
      console.log(`The build job leaves the manifest unsigned. The sign job signs this same manifest.`);
    } else if (!pem) {
      // Also the build job's answer without REMOTE_RELEASE_PUBLIC_KEY: the sign job is skipped then.
      console.log(`::warning::REMOTE_RELEASE_SIGNING_KEY isn't set, so the manifest is unsigned. Remote won't treat this build as installable.`);
    } else {
      const { signature, publicKey } = signManifest(bytes, pem);
      if (publicKey !== process.env.REMOTE_RELEASE_PUBLIC_KEY) throw new Error("Signing key does not match the public key bundled in Remote.");
      writeFileSync(join(dir, SIGNATURE_NAME), signature + "\n");
      console.log(`Signed ${MANIFEST_NAME}. Public key: ${publicKey}`);
    }
  } catch (e) {
    fail(e instanceof Error ? e.message : String(e));
  }
}
