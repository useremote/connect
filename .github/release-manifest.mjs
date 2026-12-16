// Writes remote-release.json for a release build and, when both signing keys are given, signs it.
//   node .github/release-manifest.mjs <dir>
// <dir> holds the built files. The manifest lists the host installer and ENGINE_COMMIT.txt with
// their sizes and SHA-256. The version comes from apps/desktop/tauri.conf.json, and the build stops
// when apps/desktop/Cargo.toml or apps/dashboard/package.json disagree with it.
//
// The channel comes from the branch (GITHUB_REF): main is stable (v1.2.3), dev is beta and experimental is
// experimental, whose versions carry REMOTE_PRERELEASE as 1.2.3-beta.N. Any other branch is a development build,
// whose manifest is never signed. The manifest also records the host's data schema (apps/desktop/src/datadir.rs), so
// an app only offers an older release that can read its data.
//
// The manifest records BRIDGE_PROTOCOL (packages/shared/releases.ts), so host apps skip releases
// their dashboard can't serve.
//
// The protected sign job supplies both PKCS#8 secrets and the same raw public pins as the build. There are two key sets:
// stable releases are signed with the stable set (environment `release`, main only) and checked against
// REMOTE_RELEASE_PUBLIC_KEY and REMOTE_RELEASE_MLDSA65_PUBLIC_KEY; beta and experimental releases with the pre-release
// set (environment `release-prerelease`) and checked against REMOTE_PRERELEASE_PUBLIC_KEY and
// REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY. Both environments name their secrets REMOTE_RELEASE_SIGNING_KEY and
// REMOTE_RELEASE_MLDSA65_SIGNING_KEY. Run --generate-keys [stable|prerelease] only offline. See docs/security.md#release-signing.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from "node:crypto";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { BRIDGE_PROTOCOL, channelForBranch, channelMismatch, stampVersion } from "../packages/shared/releases.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
export const MANIFEST_NAME = "remote-release.json";
export const SIGNATURE_NAME = "remote-release.json.sig";
export const ML_SIGNATURE_NAME = "remote-release.json.mldsa65.sig";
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

/** DATA_SCHEMA in apps/desktop/src/datadir.rs: the newest host data schema this release reads. */
export function dataSchema(repo = root) {
  const n = Number(/pub const DATA_SCHEMA: u32 = (\d+);/.exec(readFileSync(join(repo, "apps/desktop/src/datadir.rs"), "utf8"))?.[1]);
  if (!Number.isSafeInteger(n) || n < 1) throw new Error("apps/desktop/src/datadir.rs has no DATA_SCHEMA.");
  return n;
}

export function buildManifest({ dir, version, commit, engineCommit, channel = "stable", schema = dataSchema() }) {
  const files = [`Remote_${version}_x64-setup.exe`, "ENGINE_COMMIT.txt"].map((name) => {
    const path = join(dir, name);
    if (!existsSync(path)) throw new Error(`${name} is missing from ${dir}.`);
    const data = readFileSync(path);
    if (name === "ENGINE_COMMIT.txt" && data.toString("utf8").trim() !== engineCommit) throw new Error("Engine marker does not match the pinned engine commit.");
    if (!data.length || data.length > (name === "ENGINE_COMMIT.txt" ? 128 : 256 * 1024 * 1024)) throw new Error("Invalid release file size.");
    return { name, size: data.length, sha256: createHash("sha256").update(data).digest("hex") };
  });
  for (const [what, sha] of [["commit", commit], ["engine commit", engineCommit]]) if (!/^[0-9a-f]{40}$/.test(sha)) throw new Error(`The ${what} ${sha} isn't a full SHA-1.`);
  const mismatch = channelMismatch(channel, version);
  if (mismatch) throw new Error(mismatch);
  return { schema: 1, product: "remote", channel, version, commit, engineCommit, protocol: BRIDGE_PROTOCOL, dataSchema: schema, files };
}

/** Signs the manifest bytes. Returns the base64 signature and the base64 raw public key. */
export function signManifest(bytes, privatePem, algorithm = "ed25519", expectedPublicKey) {
  const key = createPrivateKey(privatePem);
  if (key.asymmetricKeyType !== algorithm) throw new Error("Expected a " + algorithm + " release signing key.");
  const pub = createPublicKey(key);
  const publicKey = pub.export({ format: "raw-public" }).toString("base64");
  if (expectedPublicKey !== undefined && publicKey !== expectedPublicKey) throw new Error(algorithm + " signing key does not match the public key bundled in Remote.");
  const message = Buffer.concat([Buffer.from(SIGNATURE_CONTEXT, "utf8"), bytes]);
  const signature = sign(null, message, key);
  if (!verify(null, message, pub, signature)) throw new Error(algorithm + " signature failed verification.");
  return { signature: signature.toString("base64"), publicKey };
}

/** The raw public pins a channel's signatures must match: the stable set for stable, the pre-release set otherwise. */
export function expectedPins(channel, env = process.env) {
  const prefix = channel === "stable" ? "REMOTE_RELEASE" : "REMOTE_PRERELEASE";
  return { ed: env[prefix + "_PUBLIC_KEY"] ?? "", ml: env[prefix + "_MLDSA65_PUBLIC_KEY"] ?? "" };
}

function generateKeys(set = "stable") {
  if (set !== "stable" && set !== "prerelease") fail("Choose the stable or prerelease key set.");
  const pub = set === "stable" ? "REMOTE_RELEASE" : "REMOTE_PRERELEASE";
  console.log(`# The ${set} key set. Public keys are repository variables; signing keys are secrets of the ${set === "stable" ? "release" : "release-prerelease"} environment.`);
  for (const [algorithm, suffix] of [["ed25519", ""], ["ml-dsa-65", "_MLDSA65"]]) {
    const { privateKey, publicKey } = generateKeyPairSync(algorithm);
    console.log(pub + suffix + "_PUBLIC_KEY=" + publicKey.export({ format: "raw-public" }).toString("base64"));
    console.log("REMOTE_RELEASE" + suffix + "_SIGNING_KEY=\n" + privateKey.export({ format: "pem", type: "pkcs8" }));
  }
}

function main() {
  const dir = process.argv[2];
  if (dir === "--generate-keys" && process.argv.length <= 4) return generateKeys(process.argv[3]);
  if (!dir || process.argv.length > 3) fail("Usage: node .github/release-manifest.mjs <dir> | --generate-keys [stable|prerelease]");
  try {
    const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
    const ref = process.env.GITHUB_REF ?? "";
    const build = channelForBranch(ref.startsWith("refs/heads/") ? ref.slice("refs/heads/".length) : "");
    const channel = build === "development" ? "stable" : build;
    const version = stampVersion(releaseVersion(), channel, channel === "stable" ? undefined : process.env.REMOTE_PRERELEASE);
    const manifest = buildManifest({ dir, version, channel, commit: git("rev-parse", "HEAD"), engineCommit: git("rev-parse", "HEAD:engine") });
    if (build === "development") manifest.channel = "development";
    const bytes = Buffer.from(JSON.stringify(manifest, null, 2) + "\n", "utf8");
    writeFileSync(join(dir, MANIFEST_NAME), bytes);
    console.log(`Wrote ${MANIFEST_NAME} for Remote ${version} (${manifest.channel}).`);
    const pem = process.env.REMOTE_RELEASE_SIGNING_KEY;
    const mlPem = process.env.REMOTE_RELEASE_MLDSA65_SIGNING_KEY;
    const pins = expectedPins(manifest.channel);
    if (manifest.channel === "development") {
      console.log(`::notice::This is a development build (not main, dev or experimental), so the manifest is left unsigned. Remote won't treat it as installable.`);
    } else if (!!pem !== !!mlPem) {
      throw new Error("Both Ed25519 and ML-DSA-65 signing keys are required.");
    } else if (!pem && process.env.REMOTE_RELEASE_SIGN_LATER === "1" && (pins.ed || pins.ml)) {
      console.log(`The build job leaves the manifest unsigned. The sign job signs this same manifest.`);
    } else if (!pem) {
      console.log(`::warning::REMOTE_RELEASE_SIGNING_KEY isn't set, so the manifest is unsigned. Remote won't treat this build as installable.`);
    } else {
      // The keys must be the pins of this channel's own set, so the stable environment's keys never sign a beta and the
      // pre-release environment's keys never sign a stable release.
      const set = manifest.channel === "stable" ? "stable" : "pre-release";
      const ed = signManifest(bytes, pem, "ed25519", pins.ed);
      const ml = signManifest(bytes, mlPem, "ml-dsa-65", pins.ml);
      writeFileSync(join(dir, SIGNATURE_NAME), ed.signature + "\n");
      writeFileSync(join(dir, ML_SIGNATURE_NAME), ml.signature + "\n");
      console.log(`Signed and verified both manifest signatures with the ${set} key set.`);
    }
  } catch (e) {
    fail(e instanceof Error ? e.message : String(e));
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
