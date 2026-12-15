// Release checks without the network: signed manifests, installable-only filtering and fail-closed paths.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { hostInstallerName, installableCandidates, isReleaseAsset, parseManifest, parseTag, type GitHubAsset, type GitHubRelease } from "@remote/shared/releases";
import { DASHBOARD_INSTALL, NO_KEY, buildCheck } from "./update.ts";
import { sha256, trustedKeys, verifyManifest } from "./update-trust.ts";
import { buildManifest, releaseVersion, signManifest } from "../../../.github/release-manifest.mjs";

const repo = "useremote/remote";
const { privateKey } = generateKeyPairSync("ed25519");
const pem = privateKey.export({ format: "pem", type: "pkcs8" }).toString();
const other = generateKeyPairSync("ed25519").privateKey.export({ format: "pem", type: "pkcs8" }).toString();
const commit = "a".repeat(40);

let nextId = 1;
const asset = (name: string, data: Buffer | string, digest?: string): GitHubAsset & { data: Buffer } => {
  const bytes = Buffer.from(data);
  return { name, size: bytes.length, url: `https://api.github.com/repos/${repo}/releases/assets/${nextId++}`, digest: digest ?? `sha256:${sha256(bytes)}`, data: bytes };
};

/** A release as the workflow would publish it, signed with `key`, with optional damage applied. */
function release(version: string, opts: { key?: string; tag?: string; channel?: string; prerelease?: boolean; installer?: Buffer; digest?: string; noSig?: boolean } = {}) {
  const installer = opts.installer ?? Buffer.from(`installer ${version}`);
  const dir = mkdtempSync(join(tmpdir(), "remote-release-"));
  try {
    writeFileSync(join(dir, hostInstallerName(version)), installer);
    writeFileSync(join(dir, "ENGINE_COMMIT.txt"), `${commit}\n`);
    const manifest = { ...buildManifest({ dir, version, commit, engineCommit: commit }), ...(opts.channel && { channel: opts.channel }) };
    const bytes = Buffer.from(JSON.stringify(manifest, null, 2) + "\n");
    const assets = [
      asset(hostInstallerName(version), installer, opts.digest),
      asset("ENGINE_COMMIT.txt", `${commit}\n`),
      asset("remote-release.json", bytes),
      ...(opts.noSig ? [] : [asset("remote-release.json.sig", signManifest(bytes, opts.key ?? pem).signature + "\n")]),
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

test("strict tags: only plain versions count", () => {
  assert.ok(parseTag("v1.2.3"));
  assert.ok(parseTag("1.2.3-rc.1"));
  for (const t of ["remote-1.2.3", "v1.2", "v1.2.3 ", "v1.2.3+x", "nightly"]) assert.equal(parseTag(t), null, t);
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
  const check = await buildCheck("0.1.0", list, [], reader(list));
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
  const check = await buildCheck("0.1.0", list, [publicKey()], reader(list));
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
  const check = await buildCheck("0.1.0", list, [publicKey()], reader(list));
  assert.deepEqual(check.releases, []);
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
// the REMOTE_RELEASE_PUBLIC_KEY variable is set.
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
    const build = run({ REMOTE_RELEASE_SIGN_LATER: "1", REMOTE_RELEASE_PUBLIC_KEY: key });
    assert.match(build.out, /The sign job signs this same manifest\./);
    assert.doesNotMatch(build.out, /::warning::/);
    const skipped = run({ REMOTE_RELEASE_SIGN_LATER: "1", REMOTE_RELEASE_PUBLIC_KEY: "" });
    assert.doesNotMatch(skipped.out, /sign job/);
    assert.match(skipped.out, /::warning::REMOTE_RELEASE_SIGNING_KEY isn't set, so the manifest is unsigned\./);
    const sign = run({ REMOTE_RELEASE_SIGNING_KEY: pem, REMOTE_RELEASE_PUBLIC_KEY: key });
    assert.deepEqual([build.signed, skipped.signed, sign.signed], [false, false, true]);
    assert.ok(build.bytes.equals(skipped.bytes) && build.bytes.equals(sign.bytes), "build and sign write the same bytes");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
