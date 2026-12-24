// The release scripts, and that the README and protocol/ agree with them.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createPublicKey, generateKeyPairSync, verify } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { releaseVersion, signManifest } from "./release-manifest.mjs";
import { PRODUCT, SIGNATURE_CONTEXT, channelForBranch, channelOfVersion, installerName, stampVersion } from "./releases.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const pemOf = (type) => generateKeyPairSync(type).privateKey.export({ format: "pem", type: "pkcs8" });
const publicOf = (pem) => createPublicKey(pem).export({ format: "raw-public" }).toString("base64");
const message = (bytes) => Buffer.concat([Buffer.from(SIGNATURE_CONTEXT), bytes]);

test("the README's download is the version the app is at", () => {
  const version = releaseVersion();
  const downloads = read("README.md").match(/https:\/\/github\.com\/useremote\/connect\/releases\/download\/[^")\s]+/g);
  assert.deepEqual(downloads, [`https://github.com/useremote/connect/releases/download/v${version}/${installerName(version)}`]);
});

test("release names are the ones in protocol/", () => {
  const { releases } = JSON.parse(read("protocol/protocol.json"));
  assert.equal(PRODUCT, releases.products.connect.product);
  assert.equal(installerName("1.2.3"), `${releases.products.connect.installer}-1.2.3-x64.exe`);
  assert.equal(SIGNATURE_CONTEXT, releases.signatureContext);
  for (const odd of releases.notVersions) assert.equal(channelOfVersion(odd), null, odd);
});

test("versions and branches name their channel", () => {
  assert.equal(channelOfVersion("1.2.3"), "stable");
  assert.equal(channelOfVersion("1.2.3-dev.4"), "dev");
  for (const odd of ["1.2.3-rc.1", "1.2.3-dev", "1.2.3-dev.01", "1.2.3-beta.1", "1.2.3-experimental.1", "1.2.3-dev.1.2"]) assert.equal(channelOfVersion(odd), null, odd);
  assert.deepEqual(["main", "dev", "experimental", "feature/x"].map(channelForBranch), ["stable", "dev", "development", "development"]);
});

test("build stamps: Dev builds carry their number, stable and development none", () => {
  assert.equal(stampVersion("1.4.0", "stable"), "1.4.0");
  assert.equal(stampVersion("1.4.0", "dev", 7), "1.4.0-dev.7");
  assert.equal(stampVersion("1.4.0", "dev", "3"), "1.4.0-dev.3");
  assert.equal(stampVersion("1.4.0", "development"), "1.4.0");
  assert.throws(() => stampVersion("1.4.0", "dev"));
  assert.throws(() => stampVersion("1.4.0", "stable", 2));
  assert.throws(() => stampVersion("1.4.0-dev.1", "stable"));
});

test("a signing key must be the expected kind and match its public key", () => {
  const bytes = Buffer.from("{}\n");
  const pem = pemOf("ed25519");
  assert.equal(signManifest(bytes, pem, "ed25519", publicOf(pem)).publicKey, publicOf(pem));
  assert.throws(() => signManifest(bytes, pem, "ed25519", publicOf(pemOf("ed25519"))));
  assert.throws(() => signManifest(bytes, pem, "ml-dsa-65"));
});

// The release workflow's two jobs, as they run the script: build has no signing key, and sign runs only when
// at least one public pin is configured.
test("the build job says the sign job will sign only when the public key lets that job run, and both write the same manifest", () => {
  const script = fileURLToPath(new URL("./release-manifest.mjs", import.meta.url));
  const inherited = Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^(REMOTE_(PRE)?RELEASE|GITHUB_REF$)/i.test(name)));
  const [pem, mlPem] = [pemOf("ed25519"), pemOf("ml-dsa-65")];
  const pins = { REMOTE_RELEASE_PUBLIC_KEY: publicOf(pem), REMOTE_RELEASE_MLDSA65_PUBLIC_KEY: publicOf(mlPem) };
  const dir = mkdtempSync(join(tmpdir(), "remote-manifest-"));
  const run = (env) => {
    rmSync(join(dir, "record.json"), { force: true });
    const out = execFileSync(process.execPath, [script, dir], { env: { ...inherited, GITHUB_REF: "refs/heads/main", ...env }, encoding: "utf8" });
    return { out, bytes: readFileSync(join(dir, "manifest.json")), signed: existsSync(join(dir, "record.json")) };
  };
  try {
    writeFileSync(join(dir, installerName(releaseVersion())), "installer");
    const build = run({ REMOTE_RELEASE_SIGN_LATER: "1", ...pins });
    assert.match(build.out, /The sign job signs this same manifest\./);
    assert.doesNotMatch(build.out, /::warning::/);
    const skipped = run({ REMOTE_RELEASE_SIGN_LATER: "1", REMOTE_RELEASE_PUBLIC_KEY: "" });
    assert.doesNotMatch(skipped.out, /sign job/);
    assert.match(skipped.out, /::warning::REMOTE_RELEASE_SIGNING_KEY isn't set, so the manifest is unsigned\./);
    const sign = run({ REMOTE_RELEASE_SIGNING_KEY: pem, REMOTE_RELEASE_MLDSA65_SIGNING_KEY: mlPem, ...pins });
    assert.deepEqual([build.signed, skipped.signed, sign.signed], [false, false, true]);
    assert.ok(build.bytes.equals(skipped.bytes) && build.bytes.equals(sign.bytes), "build and sign write the same bytes");
    const record = JSON.parse(readFileSync(join(dir, "record.json"), "utf8"));
    assert.equal(record.manifest, build.bytes.toString("utf8"));
    assert.ok(verify(null, message(build.bytes), createPublicKey(pem), Buffer.from(record.ed25519, "base64")));
    assert.ok(verify(null, message(build.bytes), createPublicKey(mlPem), Buffer.from(record.mldsa65, "base64")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
