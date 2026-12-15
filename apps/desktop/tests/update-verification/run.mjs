// Repeatable check of signed, versioned updates, end to end through the real code but nowhere near a real install.
//   node apps/desktop/tests/update-verification/run.mjs [--keep]
//
// What runs for real:
// - .github/release-manifest.mjs, the release CLI, in throwaway git repositories whose versions are bumped (0.1.1,
//   and 0.2.0 with bridge protocol 2), and once on this checkout as is. It signs with a disposable Ed25519 key
//   made here. It also has to refuse a signing key that doesn't match the public key and versions that disagree.
// - apps/desktop/src/updates.rs, unchanged, built by ./harness without Tauri: updates::verify, Installer::download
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
import { createHash, generateKeyPairSync, sign as edSign } from "node:crypto";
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
const scrub = (env) => Object.fromEntries(Object.entries(env).filter(([k]) => !/^(REMOTE_RELEASE_|REMOTE_UPDATE_|GITHUB_|GH_|GIT_)/i.test(k)));
for (const k of Object.keys(process.env)) if (/^(REMOTE_RELEASE_|REMOTE_UPDATE_)/i.test(k)) delete process.env[k];

const root = mkdtempSync(join(tmpdir(), "remote-upgrade-test-"));
const temp = join(root, "temp");
mkdirSync(temp);
writeFileSync(join(root, "gitconfig"), "");
const gitEnv = { ...scrub(process.env), GIT_CONFIG_GLOBAL: join(root, "gitconfig"), GIT_CONFIG_NOSYSTEM: "1" };
const sha256 = (b) => createHash("sha256").update(b).digest("hex");
const keypair = () => {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  return { privateKey, pem: privateKey.export({ format: "pem", type: "pkcs8" }).toString(), pub: publicKey.export({ format: "der", type: "spki" }).subarray(-32).toString("base64") };
};
const trusted = keypair();
const attacker = keypair();
const CONTEXT = "remote-release-manifest-v1\n";
const signWith = (bytes, key, context = CONTEXT) => edSign(null, Buffer.concat([Buffer.from(context), bytes]), key.privateKey).toString("base64") + "\n";
const evidence = [];
const log = (s) => { console.log(s); evidence.push(s); };

try {
  const engine = execFileSync("git", ["rev-parse", "HEAD:engine"], { cwd: repoRoot, encoding: "utf8" }).trim();

  /** A throwaway copy of the files the release CLI reads, at `version`, committed with `engine` as the submodule pin. */
  function releaseRepo(version, { protocol = 1, cargoVersion = version } = {}) {
    const dir = join(root, `repo-${version}-p${protocol}-${cargoVersion}`);
    for (const f of [".github/release-manifest.mjs", "packages/shared/releases.ts", "apps/desktop/tauri.conf.json", "apps/desktop/Cargo.toml", "apps/dashboard/package.json"]) {
      mkdirSync(dirname(join(dir, f)), { recursive: true });
      cpSync(join(repoRoot, f), join(dir, f));
    }
    const edit = (f, fn) => writeFileSync(join(dir, f), fn(readFileSync(join(dir, f), "utf8")));
    edit("apps/desktop/tauri.conf.json", (s) => s.replace(/"version":\s*"[^"]+"/, `"version": "${version}"`));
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
    writeFileSync(join(out, `Remote_${version}_x64-setup.exe`), installer);
    writeFileSync(join(out, "ENGINE_COMMIT.txt"), marker);
    return out;
  }
  const signed = (repo, out) => cli(repo, out, { GITHUB_REF: "refs/heads/main", REMOTE_RELEASE_SIGNING_KEY: trusted.pem, REMOTE_RELEASE_PUBLIC_KEY: trusted.pub });
  const read = (out, f) => readFileSync(join(out, f));

  // ---------- the release CLI ----------
  const v011 = releaseRepo("0.1.1");
  const out011 = built("0.1.1", "0.1.1");
  // release.yml: the build job writes the manifest unsigned, then the sign job rebuilds it, compares and signs.
  let r = cli(v011, out011, { GITHUB_REF: "refs/heads/main", REMOTE_RELEASE_SIGN_LATER: "1", REMOTE_RELEASE_PUBLIC_KEY: trusted.pub });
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
  r = cli(repoRoot, outHere, { GITHUB_REF: "refs/heads/main", REMOTE_RELEASE_SIGNING_KEY: trusted.pem, REMOTE_RELEASE_PUBLIC_KEY: trusted.pub });
  assert.equal(r.status, 0, r.out);
  const hereManifest = JSON.parse(read(outHere, "remote-release.json"));
  log(`cli: this checkout signed as ${hereManifest.version} commit ${hereManifest.commit.slice(0, 8)} engine ${hereManifest.engineCommit.slice(0, 8)} protocol ${hereManifest.protocol}`);

  // A dev branch build: development channel, never signed.
  const outDev = built("dev", "0.1.1");
  r = cli(v011, outDev, { GITHUB_REF: "refs/heads/dev", REMOTE_RELEASE_SIGNING_KEY: trusted.pem, REMOTE_RELEASE_PUBLIC_KEY: trusted.pub });
  assert.equal(r.status, 0, r.out);
  assert.equal(JSON.parse(read(outDev, "remote-release.json")).channel, "development");
  assert.throws(() => read(outDev, "remote-release.json.sig"), "a development build is left unsigned even with the key present");

  // Refusals.
  r = cli(v011, built("wrongkey", "0.1.1"), { GITHUB_REF: "refs/heads/main", REMOTE_RELEASE_SIGNING_KEY: attacker.pem, REMOTE_RELEASE_PUBLIC_KEY: trusted.pub });
  assert.equal(r.status, 1);
  assert.match(r.out, /does not match the public key/);
  r = cli(releaseRepo("0.1.1", { cargoVersion: "0.1.0" }), built("disagree", "0.1.1"), { GITHUB_REF: "refs/heads/main", REMOTE_RELEASE_SIGNING_KEY: trusted.pem, REMOTE_RELEASE_PUBLIC_KEY: trusted.pub });
  assert.equal(r.status, 1);
  assert.match(r.out, /Versions disagree/);
  log("cli: refuses a signing key that isn't the bundled public key, and versions that disagree; dev builds stay unsigned");

  const outPin = built("pin", "0.1.1", { marker: `${"f".repeat(40)}\n` });
  assert.notEqual(signed(v011, outPin).status, 0);
  log("cli: rejects a mismatched engine marker before signing");

  // ---------- releases as GitHub lists them ----------
  let nextId = 1000;
  const cases = [];
  /** A GitHub release built from a CLI output folder, with damage applied by `edit`. */
  function release(name, out, version, expect, edit = () => {}) {
    const files = {};
    for (const f of [`Remote_${version}_x64-setup.exe`, "ENGINE_COMMIT.txt", "remote-release.json", "remote-release.json.sig"]) {
      try { files[f] = read(out, f); } catch { /* unsigned */ }
    }
    const assets = Object.entries(files).map(([n, data]) => ({ name: n, size: data.length, url: `https://api.github.com/repos/${REPO}/releases/assets/${nextId++}`, digest: `sha256:${sha256(data)}`, data }));
    const rel = { tag_name: `v${version}`, name: `Remote ${version}`, body: "fixture", html_url: `https://github.com/${REPO}/releases/tag/v${version}`, published_at: "2026-12-01T00:00:00Z", draft: false, prerelease: false, assets };
    const byName = (n) => assets.find((a) => a.name === n);
    edit({ rel, byName, assets, version });
    const serve = Object.fromEntries(assets.filter((a) => a.serve !== null).map((a) => [a.url, (a.serve ?? a.data).toString("base64")]));
    cases.push({ name, version: edit.version ?? version, release: { ...rel, assets: assets.map(({ name, size, url, digest }) => ({ name, size, url, digest })) }, serve, ...expect });
  }
  const resign = (a, bytes, key = trusted) => { const m = a.byName("remote-release.json"); m.data = bytes; m.size = bytes.length; m.digest = `sha256:${sha256(bytes)}`; const s = a.byName("remote-release.json.sig"); s.data = Buffer.from(signWith(bytes, key)); s.size = s.data.length; };
  const manifestOf = (a) => JSON.parse(a.byName("remote-release.json").data);
  const json = (m) => Buffer.from(JSON.stringify(m, null, 2) + "\n");
  const inst = (a) => a.byName(`Remote_${a.version}_x64-setup.exe`);
  const okDownload = (out, version) => ({ download: { expect: "ok", sha256: sha256(read(out, `Remote_${version}_x64-setup.exe`)) } });
  const UNTRUSTED = "Untrusted release.";

  // dashboard: what apps/dashboard/server/update.ts verifyCandidate should decide.
  release("upgrade 0.1.0 -> 0.1.1", out011, "0.1.1", { verify: "ok", protocol: 1, dashboard: "ok", ...okDownload(out011, "0.1.1") });
  release("upgrade 0.1.0 -> 0.2.0 (protocol 2)", out020, "0.2.0", { verify: "ok", protocol: 2, dashboard: "ok", ...okDownload(out020, "0.2.0") });
  release(`this checkout ${hereManifest.version}`, outHere, hereManifest.version, { verify: "ok", protocol: hereManifest.protocol, dashboard: "ok", ...okDownload(outHere, hereManifest.version) });
  release("dev build, unsigned", outDev, "0.1.1", { verify: "Invalid release asset.", dashboard: "reject" });
  release("dev build, signed anyway", outDev, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => { a.assets.push({ name: "remote-release.json.sig", url: `https://api.github.com/repos/${REPO}/releases/assets/${nextId++}`, digest: null, data: Buffer.from(signWith(a.byName("remote-release.json").data, trusted)) }); a.assets.at(-1).size = a.assets.at(-1).data.length; });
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
  // Where the two verifiers read the same signed manifest differently. Today's CLI writes neither.
  release("manifest lists a third file", out011, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => {
    const extra = Buffer.from("sums\n"); const m = manifestOf(a); m.files.push({ name: "SHA256SUMS.txt", size: extra.length, sha256: sha256(extra) });
    a.assets.push({ name: "SHA256SUMS.txt", size: extra.length, url: `https://api.github.com/repos/${REPO}/releases/assets/${nextId++}`, digest: `sha256:${sha256(extra)}`, data: extra }); resign(a, json(m));
  });
  release("manifest commit in upper case", out011, "0.1.1", { verify: UNTRUSTED, dashboard: "reject" }, (a) => { const m = manifestOf(a); m.commit = m.commit.toUpperCase(); resign(a, json(m)); });

  // ---------- the dashboard's verifier on the same releases ----------
  const { verifyCandidate } = await import(pathToFileURL(join(repoRoot, "apps/dashboard/server/update.ts")).href);
  const { trustedKeys } = await import(pathToFileURL(join(repoRoot, "apps/dashboard/server/update-trust.ts")).href);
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
    const [candidate] = installableCandidates("0.0.0", [c.release]);
    const result = candidate ? await verifyCandidate(candidate, trustedKeys([trusted.pub]), reader).catch((e) => e.message) : "not a candidate";
    const verdict = typeof result === "string" ? "reject" : "ok";
    c.dashboardResult = typeof result === "string" ? result : "ok";
    if (verdict !== c.dashboard) mismatched.push(`${c.name}: dashboard ${verdict} (${c.dashboardResult}), expected ${c.dashboard}`);
  }
  for (const c of cases) log(`dashboard: ${c.name.padEnd(36)} ${c.dashboardResult}`);
  assert.deepEqual(mismatched, [], mismatched.join("\n"));

  // ---------- the host's verifier, staging and cleanup ----------
  const fixtures = join(root, "fixtures.json");
  writeFileSync(fixtures, JSON.stringify({ repo: REPO, publicKey: trusted.pub, token: TOKEN, root, cases: cases.map(({ dashboard, dashboardResult, ...c }) => c) }, null, 1));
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
