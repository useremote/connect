// Repeatable check of signed, versioned updates, end to end through the real code but nowhere near a real install.
//   node apps/desktop/tests/update-verification/run.mjs [--keep]
//
// What runs for real:
// - .github/release-manifest.mjs, the release CLI, in throwaway git repositories whose versions are bumped (0.1.1,
//   and 0.2.0 with bridge protocol 2), and once on this checkout as is. It signs with disposable Ed25519 and ML-DSA-65 keys
//   made here, one pair per key set: stable releases with the stable set, Dev releases with the pre-release set.
//   It also has to refuse a signing key that doesn't match the public key of its channel's set and versions that disagree.
//   Both verifiers must refuse a stable manifest signed by the pre-release keys and a dev manifest signed by the stable
//   keys, and a client without pre-release keys must refuse every dev.
// - packages/update and apps/desktop/src/updates.rs, unchanged, built by ./harness without Tauri: updates::verify, Installer::download
//   and updates::clean_stale, over a fake GitHub (./fake-reqwest) that serves the fixture bytes.
// - apps/dashboard/server/update.ts verifyCandidate on the same releases, to compare the two verifiers.
//
// What does not run: the NSIS installer. It writes HKCU and %LOCALAPPDATA%, so it is never launched. The fake
// installers are inert bytes. main.rs (check_update, install_update) is not covered: it needs Tauri.
//
// Isolation: everything goes into one new folder in the OS temp folder, deleted at the end unless --keep. The
// cargo test process gets TEMP and TMP inside it, so staging and cleanup never touch the real temp folder. git runs
// with no global or system config. No production key, token or variable is read: REMOTE_RELEASE_*, REMOTE_UPDATE_*,
// GITHUB_* are removed from every child's environment. Nothing reaches the network.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = join(here, "..", "..", "..", "..");
const desktop = join(repoRoot, "apps", "desktop");
const keep = process.argv.includes("--keep");
const REPO = "useremote/remote";
const TOKEN = "fixture-token-not-a-real-credential";

// Nothing from the real environment that could name a key, a token, a repository or a branch.
const scrub = (env) => Object.fromEntries(Object.entries(env).filter(([k]) => !/^(REMOTE_RELEASE_|REMOTE_PRERELEASE_|REMOTE_UPDATE_|GITHUB_|GH_|GIT_)/i.test(k)));
for (const k of Object.keys(process.env)) if (/^(REMOTE_RELEASE_|REMOTE_PRERELEASE_|REMOTE_UPDATE_)/i.test(k)) delete process.env[k];

const root = mkdtempSync(join(tmpdir(), "remote-upgrade-test-"));
const temp = join(root, "temp");
mkdirSync(temp);
writeFileSync(join(root, "gitconfig"), "");
const gitEnv = { ...scrub(process.env), GIT_CONFIG_GLOBAL: join(root, "gitconfig"), GIT_CONFIG_NOSYSTEM: "1" };
const sha256 = (b) => createHash("sha256").update(b).digest("hex");
const keypair = (algorithm = "ed25519") => {
  const { privateKey, publicKey } = generateKeyPairSync(algorithm);
  return { privateKey, pem: privateKey.export({ format: "pem", type: "pkcs8" }).toString(), pub: publicKey.export({ format: "raw-public" }).toString("base64") };
};
const trusted = keypair();
const attacker = keypair();
const ml = keypair("ml-dsa-65");
const otherML = keypair("ml-dsa-65");
// The pre-release key set, for Dev releases.
const pre = keypair();
const preML = keypair("ml-dsa-65");
const mlName = "remote-release.json.mldsa65.sig";
// Both sets' public pins, as every build carries them.
const pinsEnv = {
  REMOTE_RELEASE_PUBLIC_KEY: trusted.pub, REMOTE_RELEASE_MLDSA65_PUBLIC_KEY: ml.pub,
  REMOTE_PRERELEASE_PUBLIC_KEY: pre.pub, REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY: preML.pub,
};
// The sign job in `release` (main) holds the stable keys; in `release-prerelease` (dev) the pre-release keys,
// under the same secret names.
const signingEnv = { ...pinsEnv, REMOTE_RELEASE_SIGNING_KEY: trusted.pem, REMOTE_RELEASE_MLDSA65_SIGNING_KEY: ml.pem };
const preSigningEnv = { ...pinsEnv, REMOTE_RELEASE_SIGNING_KEY: pre.pem, REMOTE_RELEASE_MLDSA65_SIGNING_KEY: preML.pem };
const CONTEXT = "remote-release-manifest-v1\n";
const signWith = (bytes, key, context = CONTEXT) => sign(null, Buffer.concat([Buffer.from(context), bytes]), key.privateKey).toString("base64") + "\n";
const evidence = [];
const log = (s) => { console.log(s); evidence.push(s); };

try {
  const engine = execFileSync("git", ["rev-parse", "HEAD:engine"], { cwd: repoRoot, encoding: "utf8" }).trim();

  /** A throwaway copy of the files the release CLI reads, at `version`, committed with `engine` as the submodule pin. */
  function releaseRepo(version, { protocol = 1, cargoVersion = version } = {}) {
    const dir = join(root, `repo-${version}-p${protocol}-${cargoVersion}`);
    for (const f of [".github/release-manifest.mjs", "packages/shared/releases.ts", "apps/desktop/tauri.conf.json", "apps/desktop/Cargo.toml", "apps/dashboard/package.json", "apps/server/desktop/tauri.conf.json", "apps/desktop/src/datadir.rs"]) {
      mkdirSync(dirname(join(dir, f)), { recursive: true });
      cpSync(join(repoRoot, f), join(dir, f));
    }
    const edit = (f, fn) => writeFileSync(join(dir, f), fn(readFileSync(join(dir, f), "utf8")));
    edit("apps/desktop/tauri.conf.json", (s) => s.replace(/"version":\s*"[^"]+"/, `"version": "${version}"`));
    edit("apps/server/desktop/tauri.conf.json", (s) => s.replace(/"version":\s*"[^"]+"/, `"version": "${version}"`));
    edit("apps/dashboard/package.json", (s) => s.replace(/"version":\s*"[^"]+"/, `"version": "${version}"`));
    edit("apps/desktop/Cargo.toml", (s) => s.replace(/^version\s*=\s*"[^"]+"/m, `version = "${cargoVersion}"`));
    edit("packages/shared/releases.ts", (s) => s.replace(/BRIDGE_PROTOCOL = \d+;/, `BRIDGE_PROTOCOL = ${protocol};`));
    const git = (...a) => execFileSync("git", a, { cwd: dir, env: gitEnv, stdio: ["ignore", "pipe", "pipe"] });
    git("init", "-q", "-b", "main");
    git("add", ".");
    git("update-index", "--add", "--cacheinfo", `160000,${engine},engine`);
    git("-c", "user.name=fixture", "-c", "user.email=fixture@invalid", "-c", "commit.gpgsign=false", "commit", "-q", "-m", `fixture ${version}`);
    return dir;
  }

  /** Runs the release CLI of `repo` on `out`, the way release.yml does. Returns its exit status and output. */
  function cli(repo, out, env) {
    const r = spawnSync(process.execPath, [join(repo, ".github", "release-manifest.mjs"), out], { cwd: repo, env: { ...gitEnv, ...env }, encoding: "utf8" });
    return { status: r.status, out: (r.stdout + r.stderr).trim() };
  }

  /** Built files for a release: an inert installer and ENGINE_COMMIT.txt. Returns the folder. */
  function built(name, version, { marker = `${engine}\n`, size = 70_000 } = {}) {
    const out = join(root, "out", name);
    mkdirSync(out, { recursive: true });
    // Inert bytes with an MZ prefix, never executed. Big enough to arrive in several chunks.
    const installer = Buffer.alloc(size, 0x5a);
    installer.write(`MZ fake Remote ${version} installer for update tests, never executed\n`);
    writeFileSync(join(out, `Remote-Host_${version}_x64-setup.exe`), installer);
    writeFileSync(join(out, `Remote-Server_${version}_x64-setup.exe`), Buffer.from(`MZ fake Remote Server ${version} installer, never executed\n`));
    writeFileSync(join(out, "ENGINE_COMMIT.txt"), marker);
    return out;
  }
  const signed = (repo, out) => cli(repo, out, { GITHUB_REF: "refs/heads/main", ...signingEnv });
  const read = (out, f) => readFileSync(join(out, f));

  // ---------- the release CLI ----------
  const v011 = releaseRepo("0.1.1");
  const out011 = built("0.1.1", "0.1.1");
  // release.yml: the build job writes the manifest unsigned, then the sign job rebuilds it, compares and signs.
  let r = cli(v011, out011, { GITHUB_REF: "refs/heads/main", REMOTE_RELEASE_SIGN_LATER: "1", REMOTE_RELEASE_PUBLIC_KEY: trusted.pub, REMOTE_RELEASE_MLDSA65_PUBLIC_KEY: ml.pub });
  assert.equal(r.status, 0, r.out);
  const buildJob = read(out011, "remote-release.json");
  r = signed(v011, out011);
  assert.equal(r.status, 0, r.out);
  assert.deepEqual(read(out011, "remote-release.json"), buildJob, "the sign job writes the same manifest bytes as the build job");
  assert.match(read(out011, "remote-release.json.sig").toString(), /^[A-Za-z0-9+/]{86}==\n$/);
  log(`cli: 0.1.1 built unsigned then signed, same ${buildJob.length} manifest bytes, signature verified below`);

  const v020 = releaseRepo("0.2.0", { protocol: 2 });
  const out020 = built("0.2.0", "0.2.0", { size: 200_000 });
  assert.equal(signed(v020, out020).status, 0);

  // On this checkout, unchanged: the real version and commit.
  const outHere = built("current", JSON.parse(readFileSync(join(desktop, "tauri.conf.json"), "utf8")).version);
  r = cli(repoRoot, outHere, { GITHUB_REF: "refs/heads/main", ...signingEnv });
  assert.equal(r.status, 0, r.out);
  const hereManifest = JSON.parse(read(outHere, "remote-release.json"));
  log(`cli: this checkout signed as ${hereManifest.version} commit ${hereManifest.commit.slice(0, 8)} engine ${hereManifest.engineCommit.slice(0, 8)} protocol ${hereManifest.protocol}`);

  // A feature branch build: development channel, never signed.
  const outDevelopment = built("feature", "0.1.1");
  r = cli(v011, outDevelopment, { GITHUB_REF: "refs/heads/feature/x", ...signingEnv });
  assert.equal(r.status, 0, r.out);
  assert.equal(JSON.parse(read(outDevelopment, "remote-release.json")).channel, "development");
  assert.throws(() => read(outDevelopment, "remote-release.json.sig"), "a development build is left unsigned even with the key present");

  // The dev branch produces Dev builds with version 0.1.1-dev.N, signed with the pre-release set, and its channel and suffix agree.
  const outDev = built("dev", "0.1.1-dev.4");
  r = cli(v011, built("dev-stablekeys", "0.1.1-dev.4"), { GITHUB_REF: "refs/heads/dev", REMOTE_PRERELEASE: "4", ...signingEnv });
  assert.equal(r.status, 1, "the stable keys never sign a dev");
  assert.match(r.out, /does not match the public key/);
  r = cli(v011, built("stable-prekeys", "0.1.1"), { GITHUB_REF: "refs/heads/main", ...preSigningEnv });
  assert.equal(r.status, 1, "the pre-release keys never sign a stable release");
  assert.match(r.out, /does not match the public key/);
  r = cli(v011, outDev, { GITHUB_REF: "refs/heads/dev", REMOTE_PRERELEASE: "4", ...preSigningEnv });
  assert.equal(r.status, 0, r.out);
  const devManifest = JSON.parse(read(outDev, "remote-release.json"));
  assert.deepEqual([devManifest.channel, devManifest.version], ["dev", "0.1.1-dev.4"]);
  assert.ok(Number.isSafeInteger(devManifest.dataSchema) && devManifest.dataSchema >= 1, "the manifest records the data schema");
  assert.ok(read(outDev, "remote-release.json.sig"));
  // Without its pre-release number a dev build is refused rather than stamped as stable.
  r = cli(v011, built("dev-nonumber", "0.1.1"), { GITHUB_REF: "refs/heads/dev", ...preSigningEnv });
  assert.equal(r.status, 1);
  assert.match(r.out, /needs a pre-release number/);

  // Refusals.
  let nextInvalid = 0;
  for (const [variable, value] of [
    ["REMOTE_RELEASE_SIGNING_KEY", ""], ["REMOTE_RELEASE_MLDSA65_SIGNING_KEY", ""],
    ["REMOTE_RELEASE_MLDSA65_SIGNING_KEY", otherML.pem], ["REMOTE_RELEASE_MLDSA65_SIGNING_KEY", trusted.pem],
    ["REMOTE_RELEASE_PUBLIC_KEY", ""], ["REMOTE_RELEASE_MLDSA65_PUBLIC_KEY", ""],
  ]) {
    const dir = built("invalid-" + nextInvalid++, "0.1.1");
    r = cli(v011, dir, { GITHUB_REF: "refs/heads/main", ...signingEnv, [variable]: value });
    assert.equal(r.status, 1, variable);
    for (const name of ["remote-release.json.sig", mlName]) assert.ok(!existsSync(join(dir, name)));
  }
  r = cli(v011, built("wrongkey", "0.1.1"), { GITHUB_REF: "refs/heads/main", ...signingEnv, REMOTE_RELEASE_SIGNING_KEY: attacker.pem });
  assert.equal(r.status, 1);
  assert.match(r.out, /does not match the public key/);
  r = cli(releaseRepo("0.1.1", { cargoVersion: "0.1.0" }), built("disagree", "0.1.1"), { GITHUB_REF: "refs/heads/main", ...signingEnv });
  assert.equal(r.status, 1);
  assert.match(r.out, /Versions disagree/);
  log("cli: refuses a signing key that isn't the bundled public key of its channel's set, and versions that disagree; feature-branch builds stay unsigned; dev builds carry their number");

  const outPin = built("pin", "0.1.1", { marker: `${"f".repeat(40)}\n` });
  assert.notEqual(signed(v011, outPin).status, 0);
  log("cli: rejects a mismatched engine marker before signing");

  // ---------- releases as GitHub lists them ----------
  let nextId = 1000;
  const cases = [];
  /** A GitHub release built from a CLI output folder, with damage applied by `edit`. */
  function release(name, out, version, expect, edit = () => {}) {
    const files = {};
    for (const f of [`Remote-Host_${version}_x64-setup.exe`, `Remote-Server_${version}_x64-setup.exe`, "ENGINE_COMMIT.txt",
      ...["remote-release.json", "remote-server-release.json"].flatMap((m) => [m, `${m}.sig`, `${m}.mldsa65.sig`])]) {
      try { files[f] = read(out, f); } catch { /* unsigned */ }
    }
    const assets = Object.entries(files).map(([n, data]) => ({ name: n, size: data.length, url: `https://api.github.com/repos/${REPO}/releases/assets/${nextId++}`, digest: `sha256:${sha256(data)}`, data }));
    const rel = { tag_name: `v${version}`, name: `Remote ${version}`, body: "fixture", html_url: `https://github.com/${REPO}/releases/tag/v${version}`, published_at: "2026-12-01T00:00:00Z", draft: false, prerelease: version.includes("-"), assets };
    const byName = (n) => assets.find((a) => a.name === n);
    edit({ rel, byName, assets, version });
    const serve = Object.fromEntries(assets.filter((a) => a.serve !== null).map((a) => [a.url, (a.serve ?? a.data).toString("base64")]));
    cases.push({ name, version: edit.version ?? version, release: { ...rel, assets: assets.map(({ name, size, url, digest }) => ({ name, size, url, digest })) }, serve, ...expect });
  }
  const resign = (a, bytes, key = trusted, mlKey = ml) => {
    const m = a.byName("remote-release.json");
    m.data = bytes;
    m.size = bytes.length;
    m.digest = "sha256:" + sha256(bytes);
    for (const [name, signer] of [["remote-release.json.sig", key], [mlName, mlKey]]) {
      const s = a.byName(name);
      s.data = Buffer.from(signWith(bytes, signer));
      s.size = s.data.length;
    }
  };
  const manifestOf = (a) => JSON.parse(a.byName("remote-release.json").data);
  const json = (m) => Buffer.from(JSON.stringify(m, null, 2) + "\n");
  const inst = (a) => a.byName(`Remote-Host_${a.version}_x64-setup.exe`);
  const okDownload = (out, version) => ({ download: { expect: "ok", sha256: sha256(read(out, `Remote-Host_${version}_x64-setup.exe`)) } });
  const UNTRUSTED = "Untrusted release.";

  // dashboard: what apps/dashboard/server/update.ts verifyCandidate should decide.
  release("upgrade 0.1.0 -> 0.1.1", out011, "0.1.1", { verify: "ok", protocol: 1, dashboard: "ok", ...okDownload(out011, "0.1.1") });
  release("upgrade 0.1.0 -> 0.2.0 (protocol 2)", out020, "0.2.0", { verify: "ok", protocol: 2, dashboard: "ok", ...okDownload(out020, "0.2.0") });
  release(`this checkout ${hereManifest.version}`, outHere, hereManifest.version, { verify: "ok", protocol: hereManifest.protocol, dashboard: "ok", ...okDownload(outHere, hereManifest.version) });
  release("development build, unsigned", outDevelopment, "0.1.1", { verify: "Invalid release asset.", dashboard: "reject" });
  release("development build, signed anyway", outDevelopment, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => {
    for (const name of ["remote-release.json.sig", mlName]) a.assets.push({ name, url: "https://api.github.com/repos/" + REPO + "/releases/assets/" + nextId++ });
    resign(a, a.byName("remote-release.json").data);
  });
  const invalidAsset = { verify: "Invalid release asset.", dashboard: "reject" };
  const untrusted = { verify: UNTRUSTED, dashboard: "reject" };
  const legacy = { legacy: true, verify: "ok", protocol: 1, dashboard: "ok" };
  const stripML = (a) => a.assets.splice(a.assets.indexOf(a.byName(mlName)), 1);
  release("Ed-only client, both signatures", out011, "0.1.1", legacy);
  release("Ed-only client, Ed-only release", out011, "0.1.1", legacy, stripML);
  release("dual client, Ed-only release", out011, "0.1.1", invalidAsset, stripML);
  release("ML-DSA sidecar unavailable", out011, "0.1.1", { verify: "Release asset unavailable.", dashboard: "reject" }, (a) => { a.byName(mlName).serve = null; });
  release("ML-DSA wrong signing key", out011, "0.1.1", untrusted, (a) => { a.byName(mlName).data = Buffer.from(signWith(a.byName("remote-release.json").data, otherML)); });
  release("ML-DSA without prefix", out011, "0.1.1", untrusted, (a) => { a.byName(mlName).data = Buffer.from(signWith(a.byName("remote-release.json").data, ml, "")); });
  release("ML-DSA oversized body", out011, "0.1.1", { verify: "Release asset too large.", dashboard: "reject" }, (a) => { a.byName(mlName).serve = Buffer.alloc(8193); });
  for (const name of ["remote-release.json.sig", mlName]) {
    release("duplicate " + name, out011, "0.1.1", invalidAsset, (a) => a.assets.push({ ...a.byName(name) }));
    release("noncanonical " + name, out011, "0.1.1", untrusted, (a) => { a.byName(name).data = Buffer.concat([Buffer.from(" "), a.byName(name).data]); });
  }
  release("signed by another key", out011, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => resign(a, a.byName("remote-release.json").data, attacker));
  release("manifest changed after signing", out011, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => { const m = a.byName("remote-release.json"); m.data = Buffer.concat([m.data, Buffer.from(" ")]); m.size++; });
  release("signature without the context", out011, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => { const s = a.byName("remote-release.json.sig"); s.data = Buffer.from(signWith(a.byName("remote-release.json").data, trusted, "")); });
  release("signature asset too large", out011, "0.1.1", { verify: "Release asset too large.", dashboard: "reject" }, (a) => { const s = a.byName("remote-release.json.sig"); s.serve = Buffer.concat([s.data, Buffer.alloc(1100, 0x20)]); });
  release("manifest not served (404)", out011, "0.1.1", { verify: "Release asset unavailable.", dashboard: "reject" }, (a) => { a.byName("remote-release.json").serve = null; });
  const retag = (a) => { a.rel.tag_name = "v0.1.2"; a.rel.html_url = `https://github.com/${REPO}/releases/tag/v0.1.2`; };
  retag.version = "0.1.2";
  release("0.1.1 assets moved to tag v0.1.2", out011, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, retag);
  release("release page in another repo", out011, "0.1.1", { verify: "Invalid release origin.", dashboard: "reject" }, (a) => { a.rel.html_url = "https://github.com/someone/remote/releases/tag/v0.1.1"; });
  release("installer served by another repo", out011, "0.1.1", { verify: "Invalid release asset.", dashboard: "reject" }, (a) => { inst(a).url = "https://api.github.com/repos/someone/remote/releases/assets/1"; });
  release("installer asset missing", out011, "0.1.1", { verify: "Invalid release asset.", dashboard: "reject" }, (a) => { a.assets.splice(a.assets.indexOf(inst(a)), 1); });
  release("installer has no GitHub digest", out011, "0.1.1", { verify: "Release metadata mismatch.", dashboard: "reject" }, (a) => { inst(a).digest = null; });
  release("installer listed at another size", out011, "0.1.1", { verify: "Release metadata mismatch.", dashboard: "reject" }, (a) => { inst(a).size += 1; });
  release("engine marker served altered", out011, "0.1.1", { verify: "Invalid engine pin.", dashboard: "reject" }, (a) => { const m = a.byName("ENGINE_COMMIT.txt"); m.serve = Buffer.from(`${"e".repeat(40)}\n`); });
  release("marker disagrees with signed pin", out011, "0.1.1", { verify: "Invalid engine pin.", dashboard: "reject" }, (a) => { const m = manifestOf(a); m.engineCommit = "0".repeat(40); resign(a, json(m)); });
  release("installer swapped at download", out011, "0.1.1", { verify: "ok", protocol: 1, dashboard: "ok", download: { expect: "Installer integrity check failed." } }, (a) => { const i = inst(a); i.serve = Buffer.from(i.data); i.serve[100] ^= 1; });
  release("installer longer at download", out011, "0.1.1", { verify: "ok", protocol: 1, dashboard: "ok", download: { expect: "Release asset too large." } }, (a) => { const i = inst(a); i.serve = Buffer.concat([i.data, Buffer.from("x")]); });
  release("installer over 256 MiB", out011, "0.1.1", { verify: "Installer too large.", dashboard: "reject" }, (a) => {
    const m = manifestOf(a); const big = 300 * 1024 * 1024; const f = m.files.find((x) => x.name.endsWith("-setup.exe")); f.size = big; inst(a).size = big; resign(a, json(m));
  });
  // Remote Server's own manifest, from the same release (packages/update; the dashboard only offers the host).
  const serverDownload = { download: { expect: "ok", sha256: sha256(read(out011, "Remote-Server_0.1.1_x64-setup.exe")) } };
  release("server upgrade to 0.1.1", out011, "0.1.1", { server: true, verify: "ok", protocol: 1, dashboard: "ok", ...serverDownload });
  release("server, host manifest in its place", out011, "0.1.1", { server: true, verify: UNTRUSTED, dashboard: "ok" }, (a) => {
    for (const end of ["", ".sig", ".mldsa65.sig"]) {
      const from = a.byName("remote-release.json" + end);
      Object.assign(a.byName("remote-server-release.json" + end), { data: from.data, size: from.size, digest: from.digest });
    }
  });
  // Where the two verifiers read the same signed manifest differently. Today's CLI writes neither.
  release("manifest lists a third file", out011, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => {
    const extra = Buffer.from("sums\n"); const m = manifestOf(a); m.files.push({ name: "SHA256SUMS.txt", size: extra.length, sha256: sha256(extra) });
    a.assets.push({ name: "SHA256SUMS.txt", size: extra.length, url: `https://api.github.com/repos/${REPO}/releases/assets/${nextId++}`, digest: `sha256:${sha256(extra)}`, data: extra }); resign(a, json(m));
  });
  release("manifest commit in upper case", out011, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => { const m = manifestOf(a); m.commit = m.commit.toUpperCase(); resign(a, json(m)); });
  // Key sets (review M-1): each channel verifies only against its own set.
  release("dev signed by the pre-release set", outDev, "0.1.1-dev.4", { verify: "ok", protocol: 1, dashboard: "ok", ...okDownload(outDev, "0.1.1-dev.4") });
  release("stable signed by the pre-release set", out011, "0.1.1", untrusted, (a) => resign(a, a.byName("remote-release.json").data, pre, preML));
  release("stable, pre-release Ed25519 only", out011, "0.1.1", untrusted, (a) => resign(a, a.byName("remote-release.json").data, pre, ml));
  release("stable, pre-release ML-DSA only", out011, "0.1.1", untrusted, (a) => resign(a, a.byName("remote-release.json").data, trusted, preML));
  release("dev signed by the stable set", outDev, "0.1.1-dev.4", untrusted, (a) => resign(a, a.byName("remote-release.json").data, trusted, ml));
  release("dev, stable ML-DSA only", outDev, "0.1.1-dev.4", untrusted, (a) => resign(a, a.byName("remote-release.json").data, pre, ml));
  release("dev relabelled stable, pre-release set", outDev, "0.1.1-dev.4", untrusted, (a) => { const m = manifestOf(a); m.channel = "stable"; resign(a, json(m), pre, preML); });
  release("dev, client without pre-release keys", outDev, "0.1.1-dev.4", { noPrerelease: true, verify: "No trusted key for this channel.", dashboard: "reject" });
  release("tag with a leading zero", out011, "0.1.1", { verify: "Invalid release version.", dashboard: "reject" }, (a) => { a.rel.tag_name = "v00.1.1"; a.rel.html_url = `https://github.com/${REPO}/releases/tag/v00.1.1`; });

  // ---------- the dashboard's verifier on the same releases ----------
  const { verifyCandidate } = await import(pathToFileURL(join(repoRoot, "apps/dashboard/server/update.ts")).href);
  const { releaseTrust } = await import(pathToFileURL(join(repoRoot, "apps/dashboard/server/update-trust.ts")).href);
  const { installableCandidates } = await import(pathToFileURL(join(repoRoot, "packages/shared/releases.ts")).href);
  const mismatched = [];
  for (const c of cases) {
    const served = new Map(Object.entries(c.serve).map(([u, b]) => [u, Buffer.from(b, "base64")]));
    const reader = async (asset, max) => {
      const data = served.get(asset.url);
      if (!data) throw new Error(`GitHub answered 404 for ${asset.name}.`);
      if (asset.size > max || data.length > max) throw new Error(`${asset.name} is larger than expected.`);
      return data;
    };
    const [candidate] = installableCandidates("0.0.0", [c.release], "dev");
    const trust = releaseTrust({
      stable: { ed: [trusted.pub], ml: c.legacy ? undefined : ml.pub },
      prerelease: { ed: c.noPrerelease ? [] : [pre.pub], ml: c.legacy || c.noPrerelease ? undefined : preML.pub },
    });
    const result = candidate ? await verifyCandidate(candidate, trust, reader).catch((e) => e.message) : "not a candidate";
    const verdict = typeof result === "string" ? "reject" : "ok";
    c.dashboardResult = typeof result === "string" ? result : "ok";
    if (verdict !== c.dashboard) mismatched.push(`${c.name}: dashboard ${verdict} (${c.dashboardResult}), expected ${c.dashboard}`);
  }
  for (const c of cases) log(`dashboard: ${c.name.padEnd(36)} ${c.dashboardResult}`);
  assert.deepEqual(mismatched, [], mismatched.join("\n"));

  // ---------- the host's verifier, staging and cleanup ----------
  const fixtures = join(root, "fixtures.json");
  writeFileSync(fixtures, JSON.stringify({ repo: REPO, publicKey: trusted.pub, mlPublicKey: ml.pub, prereleasePublicKey: pre.pub, prereleaseMlPublicKey: preML.pub, token: TOKEN, root, cases: cases.map(({ dashboard, dashboardResult, ...c }) => c) }, null, 1));
  const harness = join(here, "harness");
  const rustup = join(homedir(), ".cargo", "bin", process.platform === "win32" ? "cargo.exe" : "cargo");
  const cargo = spawnSync(process.env.CARGO ?? (existsSync(rustup) ? rustup : "cargo"), ["test", "--quiet", "--", "--nocapture", "--test-threads=1"], {
    cwd: harness, encoding: "utf8",
    env: { ...scrub(process.env), REMOTE_UPDATE_FIXTURES: fixtures, TEMP: temp, TMP: temp, CARGO_TARGET_DIR: join(desktop, "target", "update-harness") },
  });
  const output = (cargo.stdout ?? "") + (cargo.stderr ?? "");
  for (const line of output.split(/\r?\n/).filter((l) => /verify=|cases,|test result|^test /.test(l))) log(`host: ${line}`);
  if (cargo.status !== 0) { console.error(output); throw new Error(`cargo test failed (${cargo.status ?? cargo.error})`); }
  log(`PASS: ${cases.length} releases through both verifiers, release CLI checks, staging and cleanup in ${keep ? root : "a deleted temp folder"}`);
} finally {
  if (!keep) rmSync(root, { recursive: true, force: true });
}
