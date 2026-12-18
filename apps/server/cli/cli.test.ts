// Runs the real CLI against a temporary data folder: setup, start, status, backup and restore while running, stop.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs, parseLog, setSetting } from "./main.ts";
import { autostartPlan, openFileCommand, openFolderCommand, openWithCommand, revealCommand, signInCommand, RUN_KEY } from "./system.ts";
import { defaultSettings } from "../../dashboard/server/server-config.ts";

const cli = fileURLToPath(new URL("./main.ts", import.meta.url));
const PORT = 5394;

function rs(dir: string, ...args: string[]): Promise<Record<string, any>> {
  return new Promise((resolve) => {
    execFile(process.execPath, [cli, ...args, "--json", "--data-dir", dir], { windowsHide: true, env: { ...process.env, REMOTE_AUTH_FILE: "" } }, (_e, stdout) => {
      resolve(JSON.parse(stdout.trim().split("\n").at(-1)!));
    });
  });
}

test("start, status, backup and restore while running, stop", { timeout: 120_000 }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "remote-cli-"));
  const setup = await rs(dir, "setup", "--mode", "local", "--port", String(PORT));
  assert.equal(setup.ok, true);
  assert.equal(setup.origin, `http://localhost:${PORT}`);
  assert.equal((await rs(dir, "status")).state, "stopped");

  const started = await rs(dir, "start");
  assert.equal(started.ok, true, started.error);
  assert.equal(started.status.origin, `http://localhost:${PORT}`);
  try {
    const res = await fetch(`http://localhost:${PORT}/api/auth/session`);
    assert.equal((await res.json() as { setupNeeded: boolean }).setupNeeded, true);
    const status = await rs(dir, "status");
    assert.equal(status.state, "running");
    assert.equal(status.pid, started.status.pid);
    assert.equal(status.pin, null);
    assert.equal((await rs(dir, "start")).already, true, "a second start finds the running server");

    // Account data to back up.
    writeFileSync(join(dir, "auth.json"), JSON.stringify({ schema: 4, owner: null, marker: "before" }));
    const made = await rs(dir, "backup", "create");
    assert.equal(made.ok, true, made.error);
    writeFileSync(join(dir, "auth.json"), JSON.stringify({ schema: 4, owner: null, marker: "after" }));
    assert.equal((await rs(dir, "backup", "restore", made.backup.id)).ok, false, "restoring a running server needs confirmation");
    const restored = await rs(dir, "backup", "restore", made.backup.id, "--yes");
    assert.equal(restored.ok, true, restored.error);
    assert.equal(restored.restarted, true);
    assert.equal(JSON.parse(readFileSync(join(dir, "auth.json"), "utf8")).marker, "before");
    const list = (await rs(dir, "backup", "list")).backups as { kind: string }[];
    assert.deepEqual(list.map((b) => b.kind).sort(), ["before-restore", "manual"]);
    assert.equal((await rs(dir, "status")).state, "running");

    const logs = await rs(dir, "logs", "20");
    assert.ok(logs.entries.some((e: { text: string }) => e.text.includes(`http://localhost:${PORT}`)));
  } finally {
    const stopped = await rs(dir, "stop");
    assert.equal(stopped.ok, true);
  }
  assert.equal((await rs(dir, "status")).state, "stopped");
  assert.equal((await rs(dir, "stop")).stopped, false);
  assert.ok(!existsSync(join(dir, "dashboard.lock")), "a clean stop releases the lock");
  await assert.rejects(fetch(`http://localhost:${PORT}/`));
});

test("errors come back as JSON with ok false", async () => {
  const dir = mkdtempSync(join(tmpdir(), "remote-cli-"));
  writeFileSync(join(dir, "server.json"), JSON.stringify({ mode: "proxy" }));
  const r = await rs(dir, "start");
  assert.equal(r.ok, false);
  assert.match(r.error, /proxy mode needs publicUrl/);
  assert.match((await rs(dir, "nope")).error, /Unknown command/);
  assert.match((await rs(dir, "config", "set", "port", "99999")).error, /server.json|port/);
});

test("config set applies a mode switch's follow-on settings", () => {
  const lan = setSetting(defaultSettings(), "mode", "lan");
  assert.equal(lan.discovery, true);
  const proxy = setSetting({ ...defaultSettings(), publicUrl: "https://r.example.com" }, "mode", "proxy");
  assert.deepEqual([proxy.trustProxy, proxy.discovery, proxy.lanAddress], [true, false, ""]);
  assert.equal(setSetting(defaultSettings(), "backups.keepDays", "30").backups.keepDays, 30);
  assert.equal(setSetting(defaultSettings(), "startup.atSignIn", "on").startup.atSignIn, true);
  assert.throws(() => setSetting(defaultSettings(), "mode", "proxy"), /publicUrl/);
  assert.throws(() => setSetting(defaultSettings(), "colour", "red"), /Unknown setting/);
});

test("arguments and log lines", () => {
  assert.deepEqual(parseArgs(["backup", "restore", "x", "--yes", "--data-dir=C:\\d"]).flags.values, { "data-dir": "C:\\d" });
  assert.throws(() => parseArgs(["--bogus"]), /Unknown option/);
  const entries = parseLog("2026-12-18T10:00:00.000Z INFO  Started\n2026-12-18T10:00:01.000Z ERROR Boom\n    at x\n");
  assert.deepEqual(entries, [{ at: "2026-12-18T10:00:00.000Z", level: "info", text: "Started" }, { at: "2026-12-18T10:00:01.000Z", level: "error", text: "Boom\n    at x" }]);
});

// These build the commands without running them: nothing opens on the machine running the tests.
test("show in folder, open and open with commands per platform", () => {
  const db = "C:\\Data\\auth.json.activity.sqlite";
  assert.deepEqual(revealCommand(db, "win32"), { cmd: "explorer.exe", args: [`/select,${db}`] });
  assert.deepEqual(revealCommand("/home/a/db.sqlite", "darwin"), { cmd: "open", args: ["-R", "/home/a/db.sqlite"] });
  assert.deepEqual(revealCommand("/home/a/db.sqlite", "linux"), { cmd: "xdg-open", args: ["/home/a"] });
  assert.deepEqual(openFolderCommand("C:\\Data", "win32"), { cmd: "explorer.exe", args: ["C:\\Data"] });
  assert.deepEqual(openFileCommand(db, "win32"), { cmd: "explorer.exe", args: [db] });
  assert.deepEqual(openFileCommand("/a/b", "linux"), { cmd: "xdg-open", args: ["/a/b"] });
  assert.deepEqual(openWithCommand(db), { cmd: "rundll32.exe", args: ["shell32.dll,OpenAs_RunDLL", db] });
});

test("start at sign-in: the app when it called, the CLI otherwise", () => {
  assert.deepEqual(signInCommand({ REMOTE_SERVER_APP: "C:\\Apps\\Remote Server.exe" }, "cli.ts", true), ["C:\\Apps\\Remote Server.exe", "--autostart", "--minimized"]);
  assert.deepEqual(signInCommand({}, "cli.ts", true), [process.execPath, "cli.ts", "start"]);
  const on = autostartPlan(true, ["C:\\Apps\\Remote Server.exe", "--autostart"], "win32");
  assert.deepEqual(on, { kind: "registry", args: ["add", RUN_KEY, "/v", "Remote Server", "/t", "REG_SZ", "/d", '"C:\\Apps\\Remote Server.exe" --autostart', "/f"] });
  assert.deepEqual(autostartPlan(false, [], "win32"), { kind: "registry", args: ["delete", RUN_KEY, "/v", "Remote Server", "/f"] });
  const linux = autostartPlan(true, ["/usr/bin/node", "/opt/cli.ts", "start"], "linux", "/home/a");
  assert.equal(linux.kind, "file");
  assert.match((linux as { body: string }).body, /Exec=\/usr\/bin\/node \/opt\/cli\.ts start/);
  assert.match((autostartPlan(true, ["/x"], "darwin", "/Users/a") as { path: string }).path, /LaunchAgents[\\/]dev\.remote\.server\.plist$/);
});
