import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { applyFix, firewallFixCommand, FIXES, redact, redactText, runDiagnostics, SAFE_FIXES, type Context } from "./diagnostics.ts";
import { listBackups } from "./backup.ts";
import { writeSettings, defaultSettings } from "./server-config.ts";

const ctx = (dir: string, extra: Partial<Context> = {}): Context => ({ authFile: join(dir, "auth.json"), dataDir: dir, env: {}, running: null, inServer: false, version: "1", ...extra });

test("every check has the shared shape, and a fresh folder needs only the obvious", async () => {
  const dir = mkdtempSync(join(tmpdir(), "remote-diag-"));
  writeSettings(dir, { ...defaultSettings(), port: 5398 });
  const checks = await runDiagnostics(ctx(dir));
  for (const c of checks) {
    assert.ok(c.id && c.title && c.detail !== undefined, JSON.stringify(c));
    assert.ok(["server", "network", "data", "security"].includes(c.area));
    assert.ok(["pass", "warn", "fail", "skip"].includes(c.status));
    if (c.fix) assert.deepEqual(Object.keys(c.fix).sort(), ["id", "label", "needsAdmin", "needsConfirmation"]);
  }
  const by = Object.fromEntries(checks.map((c) => [c.id, c]));
  assert.equal(by.process!.status, "fail");
  assert.equal(by.process!.fix!.id, "start-server");
  assert.equal(by.settings!.status, "pass");
  assert.equal(by.certificate!.status, "skip");
  assert.equal(by.owner!.status, "warn");
  // In the server, the process and lock checks are left out.
  const inside = await runDiagnostics(ctx(dir, { inServer: true, running: { pid: process.pid } }));
  assert.ok(!inside.some((c) => c.id === "process" || c.id === "lock"));
});

test("a broken server.json fails its check and the reset fix recovers it", async () => {
  const dir = mkdtempSync(join(tmpdir(), "remote-diag-"));
  writeFileSync(join(dir, "server.json"), JSON.stringify({ mode: "lan", typo: 1 }));
  const settings = (await runDiagnostics(ctx(dir))).find((c) => c.id === "settings")!;
  assert.equal(settings.status, "fail");
  assert.match(settings.detail, /unknown setting typo/);
  assert.equal(settings.fix!.id, "reset-settings");
  await applyFix(ctx(dir), "reset-settings");
  assert.equal((await runDiagnostics(ctx(dir))).find((c) => c.id === "settings")!.status, "pass");
});

test("certificate and backup fixes", async () => {
  const dir = mkdtempSync(join(tmpdir(), "remote-diag-"));
  writeSettings(dir, { ...defaultSettings("lan"), lanAddress: "192.0.2.10", port: 5399 });
  writeFileSync(join(dir, "auth.json"), JSON.stringify({ schema: 4 }));
  let checks = await runDiagnostics(ctx(dir));
  assert.equal(checks.find((c) => c.id === "certificate")!.fix!.id, "reissue-certificate");
  assert.equal(checks.find((c) => c.id === "backups")!.fix!.id, "create-backup");
  let served = "";
  await applyFix(ctx(dir), "reissue-certificate", (c) => (served = c.cert));
  assert.match(served, /BEGIN CERTIFICATE/);
  await applyFix(ctx(dir), "create-backup");
  assert.equal(listBackups(join(dir, "auth.json")).length, 1);
  checks = await runDiagnostics(ctx(dir));
  assert.equal(checks.find((c) => c.id === "certificate")!.status, "pass");
  assert.equal(checks.find((c) => c.id === "backups")!.status, "pass");
  // The address isn't this computer's: the origin check says so and offers the new one.
  assert.equal(checks.find((c) => c.id === "origin")!.status, "warn");
  await assert.rejects(applyFix(ctx(dir), "no-such-fix"), /No fix called/);
});

test("the dashboard may only run fixes that need no administrator, restart or network change", () => {
  for (const id of SAFE_FIXES) {
    assert.equal(FIXES[id]!.needsAdmin, false);
    assert.equal(FIXES[id]!.needsConfirmation, false);
  }
  assert.ok(!(SAFE_FIXES as readonly string[]).includes("allow-firewall"));
  assert.ok(!(SAFE_FIXES as readonly string[]).includes("use-current-address"));
  assert.equal(FIXES["allow-firewall"]!.needsAdmin, true);
});

test("the firewall fix asks Windows for elevation and allows only private networks", () => {
  const { cmd, args } = firewallFixCommand(8443, true);
  assert.equal(cmd, "powershell.exe");
  const outer = args.join(" ");
  assert.match(outer, /Start-Process -FilePath powershell\.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden/);
  const encoded = /'-EncodedCommand','([^']+)'/.exec(outer)![1]!;
  const inner = Buffer.from(encoded, "base64").toString("utf16le");
  assert.match(inner, /New-NetFirewallRule -DisplayName 'Remote Server' -Direction Inbound -Action Allow -Protocol TCP -LocalPort 8443 -Profile Private/);
  assert.match(inner, /-Protocol UDP -LocalPort 47652 -Profile Private/);
  assert.doesNotMatch(Buffer.from(/'-EncodedCommand','([^']+)'/.exec(firewallFixCommand(80, false).args.join(" "))![1]!, "base64").toString("utf16le"), /UDP/);
});

test("exports remove secrets and keep what helps", () => {
  const pem = "-----BEGIN PRIVATE KEY-----\nMIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg\n-----END PRIVATE KEY-----";
  const out = redact({
    settings: { mode: "lan", port: 8443, publicUrl: "https://r.example.com", backups: { keepDays: 14 } },
    status: { pin: "_2GbcZKenzrO41npT6fg0QiwldgNvZx_4-hK4sqIi_o", origin: "https://10.0.0.2:8443" },
    auth: { passwordHash: "scrypt$abc", sessions: { a: 1 }, totp: { secret: "JBSWY3DPEHPK3PXP" }, devices: [{ id: "d1", credentialHash: "x" }] },
    token: "ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD",
    logs: [{ text: `key ${pem}` }, { text: "Authorization: Bearer abc.def.ghi" }, { text: "cookie __Host-remote_session=s3cr3t; Path=/" }, { text: "password=hunter2 ok" }],
  }) as Record<string, any>;
  const text = JSON.stringify(out);
  for (const secret of ["scrypt$abc", "JBSWY3DPEHPK3PXP", "MIGHAgEA", "abc.def.ghi", "s3cr3t", "hunter2", "ghp_abcdef"]) assert.ok(!text.includes(secret), secret);
  assert.equal(out.settings.port, 8443);
  assert.equal(out.settings.backups.keepDays, 14);
  assert.equal(out.status.pin, "_2GbcZKenzrO41npT6fg0QiwldgNvZx_4-hK4sqIi_o", "the pin is public");
  assert.equal(out.status.origin, "https://10.0.0.2:8443");
  assert.equal(out.auth.devices[0].id, "d1");
  assert.equal(redactText("a8f3c2d1e4b5a6978877665544332211aabbccddeeff00112233"), "[redacted]");
});
