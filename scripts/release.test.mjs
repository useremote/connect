// The release scripts, and that the README and protocol/ agree with them.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash, createPublicKey, generateKeyPairSync, verify } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { releaseVersion, signManifest } from "./release-manifest.mjs";
import { INSTALLER, PRODUCT, SIGNATURE_CONTEXT, channelForBranch, channelOfVersion, stampVersion } from "./releases.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const pemOf = (type) => generateKeyPairSync(type).privateKey.export({ format: "pem", type: "pkcs8" });
const publicOf = (pem) => createPublicKey(pem).export({ format: "raw-public" }).toString("base64");
const message = (bytes) => Buffer.concat([Buffer.from(SIGNATURE_CONTEXT), bytes]);

test("the README downloads the newest installer, and no fixed version", () => {
  const files = read("README.md").match(/https:\/\/github\.com\/useremote\/connect\/releases\/[^"')\s]*download[^"')\s]*/g) ?? [];
  assert.ok(files.length, "the README has a download link");
  for (const file of files) assert.equal(file, `https://github.com/useremote/connect/releases/latest/download/${INSTALLER}`);
});

test("release names are the ones in protocol/", () => {
  const { releases } = JSON.parse(read("protocol/protocol.json"));
  assert.equal(PRODUCT, releases.products.connect.product);
  assert.equal(INSTALLER, releases.products.connect.installer);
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
    writeFileSync(join(dir, INSTALLER), "installer");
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

// The draft job's own script from release.yml, with a stand-in for GitHub's command line (gh). CI's runners have jq.
const bash = process.platform === "win32" ? "C:\\Program Files\\Git\\bin\\bash.exe" : "bash";
const canDraft = spawnSync(bash, ["-c", "jq --version"]).status === 0;
test("the draft job leaves a draft only when its notes hold exactly the signed record", { skip: !canDraft && !process.env.CI && "needs bash and jq" }, () => {
  const { releases } = JSON.parse(read("protocol/protocol.json"));
  const job = read(".github/workflows/release.yml").replaceAll("\r\n", "\n").split("- name: Create the draft release with its signed record\n")[1];
  const script = job.slice(job.indexOf("        run: |\n") + "        run: |\n".length).replace(/^ {10}/gm, "");
  const gh = `#!/usr/bin/env bash
echo "$*" >> calls.txt
case "$2" in
  view) if [ "$4" != --json ]; then exit 1; fi; cat view.json ;;
  create)
    while [ $# -gt 0 ]; do if [ "$1" = --notes-file ]; then notes="$2"; fi; shift; done
    eval "$EDIT" < "$notes" | jq -Rs --argjson draft "$DRAFT" '{isDraft: $draft, body: .}' > view.json ;;
  delete) echo deleted ;;
esac
`;
  const dir = mkdtempSync(join(tmpdir(), "remote-draft-"));
  let n = 0;
  /** Runs the job for a release. `EDIT` changes the notes on their way to GitHub. */
  const draft = ({ version = "1.2.3", channel = "stable", product = PRODUCT, installer = "installer", padding, EDIT = "cat", DRAFT = "true", CHANNEL = channel } = {}) => {
    const cwd = join(dir, String(n++));
    mkdirSync(join(cwd, "out"), { recursive: true });
    mkdirSync(join(cwd, "bin"));
    writeFileSync(join(cwd, "bin", "gh"), gh, { mode: 0o755 });
    writeFileSync(join(cwd, "out", INSTALLER), installer);
    const manifest = JSON.stringify({ product, channel, version, files: [{ name: INSTALLER, sha256: createHash("sha256").update("installer").digest("hex") }] });
    const record = Buffer.from(JSON.stringify({ manifest, ed25519: "a", mldsa65: "b", padding }, null, 2) + "\n");
    writeFileSync(join(cwd, "out", "record.json"), record);
    writeFileSync(join(cwd, "draft.sh"), `export PATH="$PWD/bin:$PATH"\n${script}`);
    const r = spawnSync(bash, ["draft.sh"], { cwd, encoding: "utf8", env: { ...process.env, EDIT, DRAFT, CHANNEL, SHA: "c".repeat(40) } });
    const calls = existsSync(join(cwd, "calls.txt")) ? readFileSync(join(cwd, "calls.txt"), "utf8") : "";
    const body = existsSync(join(cwd, "view.json")) ? JSON.parse(readFileSync(join(cwd, "view.json"), "utf8")).body : null;
    return { status: r.status, out: r.stdout + r.stderr, created: / create /.test(` ${calls}`), deleted: /^release delete /m.test(calls), calls, body, record };
  };
  try {
    const good = draft();
    assert.equal(good.status, 0, good.out);
    assert.match(good.calls, /^release create v1\.2\.3 --draft --target c{40} --title v1\.2\.3 --notes-file notes\.md out\/Remote-Connect-Setup-x64\.exe$/m);
    assert.ok(!good.deleted);
    const lines = good.body.replaceAll("\r\n", "\n").trimEnd().split("\n");
    assert.equal(lines.at(-1), releases.recordPrefix + good.record.toString("base64") + releases.recordSuffix);
    assert.equal(good.body.split(releases.recordMark).length, 2, "one record");
    assert.equal(lines.filter((line) => line.startsWith("- ")).length, 12);
    assert.match(draft({ version: "1.2.3-dev.4", channel: "dev" }).calls, /^release create v1\.2\.3-dev\.4 --draft --prerelease /m);
    assert.equal(draft({ EDIT: "sed 's/$/\\r/'" }).status, 0, "GitHub may return CRLF line breaks");

    for (const [what, options] of [
      ["no record", { EDIT: "grep -v remote-release-record" }],
      ["two records", { EDIT: "sed 'p'" }],
      ["a cut off record", { EDIT: "sed 's/.. -->$//'" }],
      ["another record", { EDIT: "sed 's/record:..../record:AAAA/'" }],
      ["an indented record", { EDIT: "sed 's/^<!--/ <!--/'" }],
      ["empty notes", { EDIT: "head -c 0" }],
      ["a published release", { DRAFT: "false" }],
    ]) {
      const r = draft(options);
      assert.equal(r.status, 1, what);
      assert.ok(r.created && r.deleted, `${what}: the draft is deleted`);
    }
    for (const [what, options] of [
      ["the other app", { product: "remote-server" }],
      ["another channel", { channel: "dev", version: "1.2.3-dev.4", CHANNEL: "stable" }],
      ["a stable release with a Dev version", { version: "1.2.3-dev.4" }],
      ["another installer", { installer: "other" }],
      ["a record larger than apps read", { padding: "x".repeat(releases.recordMaxBytes) }],
    ]) {
      const r = draft(options);
      assert.notEqual(r.status, 0, what);
      assert.ok(!r.created, `${what}: nothing is created`);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
