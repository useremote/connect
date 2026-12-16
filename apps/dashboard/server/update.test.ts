// Release checks without the network: signed manifests, installable-only filtering and fail-closed paths.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { acceptsChannel, channelForBranch, channelMismatch, channelOfVersion, compareVersions, hostInstallerName, installableCandidates, isCanonicalVersion, isReleaseAsset, parseManifest, parseTag, parseVersion, stampVersion, type Channel, type GitHubAsset, type GitHubRelease, type ReleaseCheck } from "@remote/shared/releases";
import { DASHBOARD_INSTALL, DEVELOPMENT_BUILD, NO_KEY, buildCheck, checkForUpdates, resetUpdateChecks, runCheck } from "./update.ts";
import { sha256, trustWarnings, trustedKeys, verifyManifest, type ReleasePins } from "./update-trust.ts";
import { releasePins } from "./config.ts";
import { buildManifest, releaseVersion, signManifest } from "../../../.github/release-manifest.mjs";

const repo = "useremote/remote";
const { privateKey } = generateKeyPairSync("ed25519");
const pem = privateKey.export({ format: "pem", type: "pkcs8" }).toString();
const other = generateKeyPairSync("ed25519").privateKey.export({ format: "pem", type: "pkcs8" }).toString();
const ml = generateKeyPairSync("ml-dsa-65");
const mlPem = ml.privateKey.export({ format: "pem", type: "pkcs8" }).toString();
const mlPin = ml.publicKey.export({ format: "raw-public" }).toString("base64");
// The pre-release key set: its own Ed25519 and ML-DSA-65 pair, for beta and experimental releases.
const prePem = generateKeyPairSync("ed25519").privateKey.export({ format: "pem", type: "pkcs8" }).toString();
const preMl = generateKeyPairSync("ml-dsa-65");
const preMlPem = preMl.privateKey.export({ format: "pem", type: "pkcs8" }).toString();
const preMlPin = preMl.publicKey.export({ format: "raw-public" }).toString("base64");
const commit = "a".repeat(40);

let nextId = 1;
const asset = (name: string, data: Buffer | string, digest?: string): GitHubAsset & { data: Buffer } => {
  const bytes = Buffer.from(data);
  return { name, size: bytes.length, url: `https://api.github.com/repos/${repo}/releases/assets/${nextId++}`, digest: digest ?? `sha256:${sha256(bytes)}`, data: bytes };
};

/** A release as the workflow would publish it, signed with `key`, with optional damage applied. */
function release(version: string, opts: { dual?: boolean; key?: string; mlKey?: string; tag?: string; channel?: string; prerelease?: boolean; installer?: Buffer; digest?: string; noSig?: boolean } = {}) {
  // By default each release is signed by its own channel's key set, as release.yml does.
  const pre = (channelOfVersion(version) ?? "stable") !== "stable";
  const installer = opts.installer ?? Buffer.from(`installer ${version}`);
  const dir = mkdtempSync(join(tmpdir(), "remote-release-"));
  try {
    writeFileSync(join(dir, hostInstallerName(version)), installer);
    writeFileSync(join(dir, "ENGINE_COMMIT.txt"), `${commit}\n`);
    const manifest = { ...buildManifest({ dir, version, commit, engineCommit: commit, channel: channelOfVersion(version) ?? "stable" }), ...(opts.channel && { channel: opts.channel }) };
    const bytes = Buffer.from(JSON.stringify(manifest, null, 2) + "\n");
    const assets = [
      asset(hostInstallerName(version), installer, opts.digest),
      asset("ENGINE_COMMIT.txt", `${commit}\n`),
      asset("remote-release.json", bytes),
      ...(opts.dual ? [asset("remote-release.json.mldsa65.sig", signManifest(bytes, opts.mlKey ?? (pre ? preMlPem : mlPem), "ml-dsa-65").signature + "\n")] : []),
      ...(opts.noSig ? [] : [asset("remote-release.json.sig", signManifest(bytes, opts.key ?? (pre ? prePem : pem)).signature + "\n")]),
    ];
    const r: GitHubRelease = { tag_name: opts.tag ?? `v${version}`, name: `Remote ${version}`, body: `Notes for ${version}`, html_url: `https://github.com/${repo}/releases/tag/v${version}`, published_at: "2026-12-01T00:00:00Z", draft: false, prerelease: !!opts.prerelease, assets };
    return r;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function reader(list: GitHubRelease[]) {
  const all = new Map(list.flatMap((r) => (r.assets ?? []).map((a) => [a.url, (a as GitHubAsset & { data: Buffer }).data] as const)));
  return async (a: GitHubAsset) => {
    assert.ok(isReleaseAsset(a.url, repo), `fetched only from the asset API: ${a.url}`);
    return all.get(a.url) ?? Buffer.alloc(0);
  };
}

const publicKey = () => signManifest(Buffer.from("x"), pem).publicKey;
const prePublicKey = () => signManifest(Buffer.from("x"), prePem).publicKey;
/** Both key sets, Ed25519 only unless ML-DSA pins are given. `noPre` leaves the pre-release set out. */
const trust = (o: { ml?: string; preMl?: string; noPre?: boolean } = {}): ReleasePins =>
  ({ stable: { ed: [publicKey()], ml: o.ml }, prerelease: { ed: o.noPre ? [] : [prePublicKey()], ml: o.preMl } });

test("strict tags: only plain versions count", () => {
  assert.ok(parseTag("v1.2.3"));
  assert.ok(parseTag("1.2.3-rc.1"));
  for (const t of ["remote-1.2.3", "v1.2", "v1.2.3 ", "v1.2.3+x", "nightly"]) assert.equal(parseTag(t), null, t);
});

// Review I-3: the same canonical grammar as canonical_version in apps/desktop/src/channel.rs.
test("versions must be canonical: no leading zeros, at most 9 digits, no empty identifiers", () => {
  for (const ok of ["0.0.0", "1.2.3", "10.20.30", "999999999.0.0", "1.2.3-beta.0", "1.2.3-beta.10", "1.2.3-rc-1.x7", "1.2.3-0a"]) {
    assert.ok(isCanonicalVersion(ok), ok);
    assert.ok(parseTag("v" + ok), ok);
  }
  for (const bad of ["01.2.3", "1.02.3", "1.2.03", "1.2.3-beta.01", "1.2.3-00", "1000000000.0.0", "1.2.3-beta.1234567890", "1.2.3-", "1.2.3-beta..1", "1.2.3-beta.", "1.2", "vv1.2.3", " 1.2.3"]) {
    assert.ok(!isCanonicalVersion(bad), bad);
    assert.equal(parseTag(bad), null, bad);
  }
  assert.equal(parseTag("v01.2.3"), null, "a tag with a leading zero names no release");
  assert.throws(() => stampVersion("01.4.0", "stable"));
  const good = { schema: 1, product: "remote", channel: "stable", version: "1.0.0", commit, engineCommit: commit, files: [{ name: "a.exe", size: 1, sha256: "b".repeat(64) }] };
  assert.equal(typeof parseManifest(JSON.stringify({ ...good, version: "1.00.0" })), "string", "a manifest version must be canonical");
});

// Review M-1: stable releases are signed only by the stable key set, beta and experimental only by the pre-release set.
test("each channel verifies only against its own key set", async () => {
  const list = [
    release("2.0.0", { dual: true }),
    release("2.0.1", { dual: true, key: prePem, mlKey: preMlPem }),
    release("2.0.2", { dual: true, mlKey: preMlPem }),
    release("2.1.0-beta.1", { dual: true, prerelease: true }),
    release("2.1.0-beta.2", { dual: true, prerelease: true, key: pem, mlKey: mlPem }),
    release("2.1.0-beta.3", { dual: true, prerelease: true, mlKey: mlPem }),
    release("2.2.0-experimental.1", { dual: true, prerelease: true }),
    release("2.2.0-experimental.2", { dual: true, prerelease: true, key: pem, mlKey: mlPem }),
  ];
  const pins = trust({ ml: mlPin, preMl: preMlPin });
  const versions = async (p: ReleasePins, channel: Channel = "experimental") => (await buildCheck("1.0.0", list, p, reader(list), channel)).releases.map((r) => r.version);
  // At most five candidates are read per check, so stable and pre-release are checked apart.
  assert.deepEqual(await versions(pins, "stable"), ["2.0.0"], "a stable manifest signed by pre-release keys is refused");
  assert.deepEqual(await versions(pins), ["2.2.0-experimental.1", "2.1.0-beta.1"], "beta and experimental manifests signed by stable keys are refused");
  // A copy with no pre-release keys simply never lists beta or experimental releases.
  const stableOnly = await buildCheck("1.0.0", list, trust({ ml: mlPin, noPre: true }), reader(list), "experimental");
  assert.deepEqual(stableOnly.releases.map((r) => r.version), ["2.0.0"]);
  assert.equal(stableOnly.blocked, DASHBOARD_INSTALL);
  // Without stable keys, stable releases aren't listed either.
  assert.deepEqual(await versions({ stable: { ed: [] }, prerelease: pins.prerelease }, "stable"), []);
});

test("partly configured key sets are reported at startup (L-4)", () => {
  assert.deepEqual(trustWarnings(trust({ ml: mlPin, preMl: preMlPin })), []);
  const warnings = trustWarnings(trust({ ml: mlPin }));
  assert.equal(warnings.length, 1);
  assert.match(warnings[0]!, /pre-release.*REMOTE_PRERELEASE_PUBLIC_KEY but no REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY.*not post-quantum/);
  assert.match(trustWarnings(trust())[0]!, /stable.*REMOTE_RELEASE_PUBLIC_KEY but no REMOTE_RELEASE_MLDSA65_PUBLIC_KEY.*not post-quantum/);
  assert.match(trustWarnings({ stable: { ed: [], ml: mlPin }, prerelease: { ed: [] } })[0]!, /trusts no release/);
  assert.deepEqual(trustWarnings({ stable: { ed: [] }, prerelease: { ed: [] } }), [], "nothing configured is reported by the check itself (NO_KEY)");
  const env = { REMOTE_RELEASE_PUBLIC_KEY: "a", REMOTE_PRERELEASE_PUBLIC_KEY: "b", REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY: "c" };
  assert.deepEqual(releasePins(env), { stable: { ed: ["a"], ml: undefined }, prerelease: { ed: ["b"], ml: "c" } });
});

// Review A-5: a check started for one channel must never answer a request made after the channel changed.
test("concurrent checks are kept per channel", async () => {
  resetUpdateChecks();
  try {
    let open!: () => void;
    const gate = new Promise<void>((resolve) => (open = resolve));
    let runs = 0;
    const run = async (channel: Channel): Promise<ReleaseCheck> => {
      runs++;
      if (channel === "stable") await gate;
      return { current: "1.0.0", channel, releases: [] };
    };
    const stable = checkForUpdates(false, run, "stable");
    const sameStable = checkForUpdates(false, run, "stable");
    const beta = checkForUpdates(false, run, "beta");
    assert.equal((await beta).channel, "beta", "the beta request doesn't wait for or take the stable one");
    open();
    assert.equal((await stable).channel, "stable");
    assert.equal(await sameStable, await stable, "requests for the same channel share one check");
    assert.equal(runs, 2);
    // Finished checks are cached per channel too.
    await runCheck("stable", async () => [], "development");
    await runCheck("beta", async () => [], "development");
    const never = async (): Promise<ReleaseCheck> => assert.fail("a cached channel is not checked again");
    assert.equal((await checkForUpdates(false, never, "stable")).channel, "stable");
    assert.equal((await checkForUpdates(false, never, "beta")).channel, "beta");
  } finally {
    resetUpdateChecks();
  }
});

test("asset addresses must be this repository's asset API", () => {
  assert.ok(isReleaseAsset(`https://api.github.com/repos/${repo}/releases/assets/12`, repo));
  for (const u of [`http://api.github.com/repos/${repo}/releases/assets/12`, `https://github.com/${repo}/releases/download/v1/x`, `https://api.github.com/repos/evil/remote/releases/assets/12`, `https://api.github.com/repos/${repo}/releases/assets/12/../../x`, `https://api.github.com/repos/${repo}/releases/assets/12?x=1`])
    assert.equal(isReleaseAsset(u, repo), false, u);
});

test("installable-only: drafts, pre-releases, odd tags, older versions and unsigned builds are left out", () => {
  const list = [release("0.2.0"), release("0.3.0"), release("0.1.0"), release("0.4.0", { prerelease: true }), release("0.5.0", { tag: "remote-0.5.0" }), release("0.6.0", { noSig: true }), { ...release("0.7.0"), draft: true }];
  assert.deepEqual(installableCandidates("0.1.0", list).map((c) => c.version), ["0.3.0", "0.2.0"]);
});

test("without a trusted key, no release is offered", async () => {
  const list = [release("0.2.0")];
  const check = await buildCheck("0.1.0", list, { stable: { ed: [] }, prerelease: { ed: [] } }, reader(list));
  assert.equal(check.blocked, NO_KEY);
  assert.equal(check.channel, "stable");
  assert.ok(check.checkedAt);
  assert.deepEqual(check.releases, []);
});

test("with a trusted key, only releases whose signature, tag, channel and checksums agree are listed", async () => {
  const list = [
    release("0.2.0"),
    release("0.3.0", { key: other }),
    release("0.4.0", { channel: "beta" }),
    release("0.5.0", { digest: `sha256:${"0".repeat(64)}` }),
  ];
  const check = await buildCheck("0.1.0", list, trust(), reader(list));
  assert.deepEqual(check.releases.map((r) => r.version), ["0.2.0"]);
  const [r] = check.releases;
  assert.equal(r!.verified, true);
  assert.equal(r!.installer?.name, hostInstallerName("0.2.0"));
  assert.equal(r!.installer?.sha256, sha256(Buffer.from("installer 0.2.0")));
  // The dashboard never installs itself.
  assert.equal(check.blocked, DASHBOARD_INSTALL);
});

test("a manifest moved to another tag is rejected", async () => {
  const moved = release("0.9.0");
  const list = [{ ...moved, tag_name: "v0.8.0" }];
  const check = await buildCheck("0.1.0", list, trust(), reader(list));
  assert.deepEqual(check.releases, []);
});

test("a pinned ML-DSA key requires both signatures regardless of release metadata", async () => {
  const check = async (list: GitHubRelease[], pin = mlPin) =>
    (await buildCheck("0.1.0", list, trust({ ml: pin || undefined }), reader(list), "stable", "stable")).releases.map((r) => r.version);
  const both = release("1.0.0", { dual: true });
  const edOnly = release("1.0.1");
  assert.deepEqual(await check([both, edOnly, release("1.0.2", { dual: true, noSig: true }), release("1.0.3", { dual: true, key: other })]), ["1.0.0"]);
  assert.deepEqual(await check([both, edOnly], ""), ["1.0.1", "1.0.0"]);
  assert.deepEqual(await check([both], generateKeyPairSync("ml-dsa-65").publicKey.export({ format: "raw-public" }).toString("base64")), []);
  assert.throws(() => trustedKeys([publicKey()], "invalid"));
  for (const sig of both.assets!.filter((a) => a.name.endsWith(".sig"))) {
    assert.deepEqual(await check([{ ...both, assets: [...both.assets!, sig] }]), []);
  }
});

test("signature sidecars allow one final LF and require canonical base64", () => {
  const bytes = Buffer.from("{}\n");
  const keys = trustedKeys([publicKey()], mlPin);
  const ed = signManifest(bytes, pem).signature;
  const pq = signManifest(bytes, mlPem, "ml-dsa-65").signature;
  assert.ok(verifyManifest(bytes, ed, keys, pq));
  assert.ok(!verifyManifest(bytes, ed, keys));
  assert.ok(!verifyManifest(bytes, ed.slice(0, -2), keys, pq));
  for (const bad of [pq + "\n\n", " " + pq, pq + "=", "A".repeat(8193), pq.slice(4)]) {
    assert.ok(!verifyManifest(bytes, ed, keys, bad));
  }
});

test("signatures bind the exact manifest bytes and a context", () => {
  const bytes = Buffer.from('{"a":1}\n');
  const { signature } = signManifest(bytes, pem);
  const keys = trustedKeys([publicKey()]);
  assert.ok(verifyManifest(bytes, signature, keys));
  assert.equal(verifyManifest(Buffer.from('{"a":2}\n'), signature, keys), false);
  assert.equal(verifyManifest(bytes, "not base64 at all", keys), false);
  assert.equal(verifyManifest(bytes, signature, []), false);
  assert.throws(() => trustedKeys(["abc"]));
});

test("manifests with bad fields are refused", () => {
  const good = { schema: 1, product: "remote", channel: "stable", version: "1.0.0", commit, engineCommit: commit, files: [{ name: "a.exe", size: 1, sha256: "b".repeat(64) }] };
  assert.equal(typeof parseManifest(JSON.stringify(good)), "object");
  for (const bad of [
    { ...good, schema: 2 },
    { ...good, product: "other" },
    { ...good, version: "v1.0.0" },
    { ...good, commit: "abc" },
    { ...good, files: [] },
    { ...good, files: [{ name: "../a.exe", size: 1, sha256: "b".repeat(64) }] },
    { ...good, files: [{ name: "a.exe", size: 0, sha256: "b".repeat(64) }] },
    { ...good, files: [{ name: "a.exe", size: 1, sha256: "B".repeat(64) }] },
  ])
    assert.equal(typeof parseManifest(JSON.stringify(bad)), "string", JSON.stringify(bad));
  assert.equal(typeof parseManifest("{"), "string");
});

// The release workflow's two jobs, as they run the script: build has no signing key, and sign runs only when
// at least one public pin is configured.
test("the build job says the sign job will sign only when the public key lets that job run, and both write the same manifest", () => {
  const script = fileURLToPath(new URL("../../../.github/release-manifest.mjs", import.meta.url));
  const dir = mkdtempSync(join(tmpdir(), "remote-manifest-"));
  const inherited = Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^(REMOTE_RELEASE_|GITHUB_REF$)/i.test(name)));
  const run = (env: Record<string, string>) => {
    rmSync(join(dir, "remote-release.json.sig"), { force: true });
    const out = execFileSync(process.execPath, [script, dir], { env: { ...inherited, GITHUB_REF: "refs/heads/main", ...env }, encoding: "utf8" });
    return { out, bytes: readFileSync(join(dir, "remote-release.json")), signed: existsSync(join(dir, "remote-release.json.sig")) };
  };
  try {
    writeFileSync(join(dir, hostInstallerName(releaseVersion())), "installer");
    const pin = execFileSync("git", ["rev-parse", "HEAD:engine"], { cwd: fileURLToPath(new URL("../../../", import.meta.url)), encoding: "utf8" }).trim();
    writeFileSync(join(dir, "ENGINE_COMMIT.txt"), pin + "\n");
    const key = publicKey();
    const build = run({ REMOTE_RELEASE_SIGN_LATER: "1", REMOTE_RELEASE_PUBLIC_KEY: key, REMOTE_RELEASE_MLDSA65_PUBLIC_KEY: mlPin });
    assert.match(build.out, /The sign job signs this same manifest\./);
    assert.doesNotMatch(build.out, /::warning::/);
    const skipped = run({ REMOTE_RELEASE_SIGN_LATER: "1", REMOTE_RELEASE_PUBLIC_KEY: "" });
    assert.doesNotMatch(skipped.out, /sign job/);
    assert.match(skipped.out, /::warning::REMOTE_RELEASE_SIGNING_KEY isn't set, so the manifest is unsigned\./);
    const sign = run({ REMOTE_RELEASE_SIGNING_KEY: pem, REMOTE_RELEASE_PUBLIC_KEY: key, REMOTE_RELEASE_MLDSA65_SIGNING_KEY: mlPem, REMOTE_RELEASE_MLDSA65_PUBLIC_KEY: mlPin });
    assert.ok(existsSync(join(dir, "remote-release.json.mldsa65.sig")));
    assert.deepEqual([build.signed, skipped.signed, sign.signed], [false, false, true]);
    assert.ok(build.bytes.equals(skipped.bytes) && build.bytes.equals(sign.bytes), "build and sign write the same bytes");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ---------- release channels ----------

test("versions name their channel, and each channel takes itself and the more stable ones", () => {
  assert.equal(channelOfVersion("1.2.3"), "stable");
  assert.equal(channelOfVersion("1.2.3-beta.4"), "beta");
  assert.equal(channelOfVersion("v1.2.3-experimental.12"), "experimental");
  for (const odd of ["1.2.3-rc.1", "1.2.3-beta", "1.2.3-beta.01", "1.2.3-dev.1", "1.2.3-beta.1.2"]) assert.equal(channelOfVersion(odd), null, odd);
  assert.deepEqual([acceptsChannel("stable", "stable"), acceptsChannel("stable", "beta"), acceptsChannel("stable", "experimental")], [true, false, false]);
  assert.deepEqual([acceptsChannel("beta", "stable"), acceptsChannel("beta", "beta"), acceptsChannel("beta", "experimental")], [true, true, false]);
  assert.deepEqual([acceptsChannel("experimental", "stable"), acceptsChannel("experimental", "beta"), acceptsChannel("experimental", "experimental")], [true, true, true]);
  assert.deepEqual(["main", "dev", "experimental", "feature/x"].map(channelForBranch), ["stable", "beta", "experimental", "development"]);
  assert.ok(compareVersions(parseVersion("1.0.0-beta.10")!, parseVersion("1.0.0-beta.9")!) > 0, "numeric pre-release parts");
  assert.ok(compareVersions(parseVersion("1.0.0")!, parseVersion("1.0.0-beta.9")!) > 0);
});

test("build stamps: beta and experimental carry their number, stable and development none", () => {
  assert.equal(stampVersion("1.4.0", "stable"), "1.4.0");
  assert.equal(stampVersion("1.4.0", "beta", 7), "1.4.0-beta.7");
  assert.equal(stampVersion("1.4.0", "experimental", "3"), "1.4.0-experimental.3");
  assert.equal(stampVersion("1.4.0", "development"), "1.4.0");
  assert.throws(() => stampVersion("1.4.0", "beta"));
  assert.throws(() => stampVersion("1.4.0", "stable", 2));
  assert.throws(() => stampVersion("1.4.0-beta.1", "stable"));
});

test("candidates follow the selected channel, and GitHub's pre-release flag must match it", () => {
  const list = [release("1.0.1"), release("1.1.0-beta.2", { prerelease: true }), release("1.1.0-beta.10", { prerelease: true }), release("1.2.0-experimental.1", { prerelease: true }),
    release("1.3.0-beta.1"), release("1.3.0", { prerelease: true })];
  const versions = (channel: "stable" | "beta" | "experimental") => installableCandidates("1.0.0", list, channel).map((c) => c.version);
  assert.deepEqual(versions("stable"), ["1.0.1"]);
  assert.deepEqual(versions("beta"), ["1.1.0-beta.10", "1.1.0-beta.2", "1.0.1"]);
  assert.deepEqual(versions("experimental"), ["1.2.0-experimental.1", "1.1.0-beta.10", "1.1.0-beta.2", "1.0.1"]);
});

test("a signed manifest whose channel disagrees with its version suffix is refused", async () => {
  assert.match(channelMismatch("stable", "1.2.0-beta.1"), /isn't a stable version/);
  assert.match(channelMismatch("beta", "1.2.0"), /isn't a beta version/);
  assert.match(channelMismatch("development", "1.2.0"), /no copy of Remote takes/);
  assert.match(channelMismatch("beta", "1.2.0-beta.1", false), /full release/);
  assert.equal(channelMismatch("experimental", "1.2.0-experimental.1", true), "");
  // A beta, signed and published as a pre-release, whose manifest was relabelled stable.
  const relabelled = release("0.2.0-beta.1", { prerelease: true, channel: "stable" });
  const good = release("0.2.0-beta.2", { prerelease: true });
  const list = [relabelled, good];
  const check = await buildCheck("0.1.0", list, trust(), reader(list), "beta");
  assert.deepEqual(check.releases.map((r) => [r.version, r.channel]), [["0.2.0-beta.2", "beta"]]);
  assert.equal(check.channel, "beta");
});

test("switching to a more stable channel never offers an older release", async () => {
  const list = [release("1.0.0"), release("1.0.1"), release("1.1.0-beta.3", { prerelease: true })];
  const onBeta = await buildCheck("1.1.0-beta.3", list, trust(), reader(list), "stable", "beta");
  assert.deepEqual(onBeta.releases, [], "the beta build stays until stable is newer");
  const newer = [...list, release("1.1.0")];
  const later = await buildCheck("1.1.0-beta.3", newer, trust(), reader(newer), "stable", "beta");
  assert.deepEqual(later.releases.map((r) => r.version), ["1.1.0"]);
});

test("a development build is never offered updates", async () => {
  const list = [release("9.0.0")];
  const check = await buildCheck("0.1.0", list, trust(), reader(list), "experimental", "development");
  assert.deepEqual(check.releases, []);
  assert.equal(check.blocked, DEVELOPMENT_BUILD);
  assert.equal(check.buildChannel, "development");
});
