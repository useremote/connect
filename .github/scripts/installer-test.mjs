// Installs, starts, upgrades and uninstalls the Remote Server and Remote Connect installers silently, on a throwaway
// Windows runner only: it writes %LOCALAPPDATA% and the firewall. CI's "Installers" job runs it.
//   node .github/scripts/installer-test.mjs <Server-Setup.exe> <Connect-Setup.exe>
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

if (process.platform !== "win32" || process.env.CI !== "true") throw new Error("Only a throwaway CI runner runs this: it installs both apps.");
const [serverSetup, hostSetup] = process.argv.slice(2).map((p) => resolve(p));
assert.ok(existsSync(serverSetup) && existsSync(hostSetup), "Give the two installers.");

const local = process.env.LOCALAPPDATA;
const serverDir = join(local, "Remote Server");
const hostDir = join(local, "Remote");
const data = join(local, "Remote", "dashboard");
const MINUTES = 60_000;
const step = (text) => console.log(`\n== ${text}`);

/** Runs a program to its end. No output is piped, so a server it leaves running can't hold this open. */
function run(exe, args, options = {}) {
  const r = spawnSync(exe, args, { stdio: "ignore", timeout: 6 * MINUTES, ...options });
  assert.equal(r.status, 0, `${exe} ${args.join(" ")} gave ${r.status ?? r.error?.message ?? r.signal}`);
}
const install = (setup, ...more) => run(setup, ["/S", ...more]);
// `_?=` keeps the uninstaller from handing over to a copy and returning early. NSIS needs it last and unquoted.
const uninstall = (dir) => run(join(dir, "uninstall.exe"), ["/S", `_?=${dir}`], { windowsVerbatimArguments: true, argv0: `"${join(dir, "uninstall.exe")}"` });

/** One CLI command of the installed Remote Server, with its bundled Node. */
function cli(...args) {
  const r = spawnSync(join(serverDir, "node", "node.exe"), [join(serverDir, "server", "apps", "server", "cli", "main.ts"), ...args, "--json"], {
    encoding: "utf8", timeout: 3 * MINUTES,
  });
  const line = (r.stdout ?? "").trim().split(/\r?\n/).reverse().find((l) => l.startsWith("{"));
  assert.ok(line, `${args.join(" ")} gave no answer: ${r.stderr ?? r.error?.message}`);
  const answer = JSON.parse(line);
  assert.equal(answer.ok, true, `${args.join(" ")}: ${answer.error}`);
  return answer;
}

async function running(what) {
  const status = cli("status");
  assert.equal(status.state, "running", `${what}: the server is ${status.state}`);
  const page = await fetch(status.origin);
  assert.equal(page.status, 200, `${what}: ${status.origin} answered ${page.status}`);
  console.log(`Running at ${status.origin}, process ${status.pid}.`);
  return status;
}

const firewallRule = () => spawnSync("netsh", ["advfirewall", "firewall", "show", "rule", "name=Remote Server"], { stdio: "ignore" }).status === 0;
const backups = () => readdirSync(join(data, "backups")).filter((f) => f.endsWith(".rsbak"));
const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

step("Install and start Remote Server");
install(serverSetup);
assert.ok(existsSync(join(serverDir, "Remote Server.exe")), "the app is installed");
// A build from dev says so in its shortcut and in Add or Remove Programs, in the same folder as any other build.
const named = (setup, stable) => (/-dev\.\d+-x64\.exe$/.test(setup) ? `${stable} (Dev)` : stable);
const listed = (key) => spawnSync("reg", ["query", `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${key}`, "/v", "DisplayName"], { encoding: "utf8" }).stdout.trim().split("REG_SZ").pop().trim();
const shortcut = (name) => existsSync(join(process.env.APPDATA, "Microsoft", "Windows", "Start Menu", "Programs", `${name}.lnk`));
assert.equal(listed("Remote Server"), named(serverSetup, "Remote Server"));
assert.ok(shortcut(named(serverSetup, "Remote Server")), "the Start menu shortcut has the app's name");
// What the app asks first, with no data folder yet.
assert.equal(cli("status").state, "stopped", "a new install answers before it is set up");
cli("setup", "--mode", "local", "--start");
let first = await running("after install");
// The Owner account is made the way the setup page does it, so there is something to back up and to lose.
const owner = { name: "Owner", username: "owner", password: randomUUID() };
const made = await fetch(`${first.origin}/api/auth/setup/password`, {
  method: "POST", headers: { "content-type": "application/json", origin: first.origin }, body: JSON.stringify({ ...owner, setupCode: first.setupCode }),
});
assert.ok(made.ok, `the Owner account: ${made.status} ${await made.text()}`);
cli("backup", "create");
const [backup] = backups();
assert.ok(backup, "the backup is in the data folder");

step("Install, start, upgrade and uninstall Remote Connect beside the server's data");
install(hostSetup);
for (const file of ["Remote.exe", "remote-engine.exe", "ENGINE_COMMIT.txt"]) assert.ok(existsSync(join(hostDir, file)), `${file} is installed`);
assert.equal(listed("Remote"), named(hostSetup, "Remote Connect"));
assert.ok(shortcut(named(hostSetup, "Remote Connect")), "the Start menu shortcut has the app's name");
// Settings from a version before access levels, with the terminal on: the first start then has a notice to show.
const hostData = join(process.env.APPDATA, "dev.remote.host");
mkdirSync(hostData, { recursive: true });
writeFileSync(join(hostData, "device.json"), JSON.stringify({ name: "runner", type: "desktop", synced: true, changedAt: 1 }));
writeFileSync(join(hostData, "terminal.json"), JSON.stringify({ allow: true }));
const host = spawn(join(hostDir, "Remote.exe"), [], { stdio: "ignore", detached: true });
// Staying alive isn't enough: a start that hangs does too.
const title = () => spawnSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", `(Get-Process -Id ${host.pid}).MainWindowTitle`], { encoding: "utf8" }).stdout.trim();
let shown = "";
for (let i = 0; i < 30 && !shown; i++) { await wait(1000); shown = title(); }
assert.ok(alive(host.pid), "Remote Connect stays running");
assert.match(shown, /^Remote/, "Remote Connect opens its window");
install(hostSetup, "/UPDATE");
assert.ok(existsSync(join(hostDir, "Remote.exe")), "the upgrade left the app installed");
assert.ok(!alive(host.pid), "the upgrade stopped the running app");
uninstall(hostDir);
assert.ok(!existsSync(join(hostDir, "Remote.exe")), "the app is gone");
assert.ok(backups().includes(backup), "Remote Connect's uninstaller leaves the server's data");
await running("after Remote Connect came and went");

step("An update whose installer fails reopens the app, which starts the server again");
const app = join(serverDir, "Remote Server.exe");
cli("stop", "--remember");
run(app, ["--watch-update", join(local, "no-such-installer.exe"), app]);
for (let i = 0; i < 60 && cli("status").state !== "running"; i++) await wait(2000);
await running("after a failed update");
assert.ok(!existsSync(join(data, "resume.json")), "the note is gone once the server is ready");
run("taskkill", ["/F", "/IM", "Remote Server.exe"]);
first = cli("status");

step("Upgrade Remote Server while it runs");
const runKey = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const startsWithWindows = () => spawnSync("reg", ["query", runKey, "/v", "Remote Server"], { stdio: "ignore" }).status === 0;
run("reg", ["add", runKey, "/v", "Remote Server", "/d", `"${app}" --minimized`, "/f"]);
run("netsh", ["advfirewall", "firewall", "add", "rule", "name=Remote Server", "dir=in", "action=allow", "protocol=TCP", `localport=${new URL(first.origin).port}`]);
install(serverSetup, "/UPDATE");
const upgraded = await running("after the upgrade");
assert.notEqual(upgraded.pid, first.pid, "the old server was stopped and a new one started");
assert.ok(firewallRule(), "an upgrade keeps the firewall rule");
assert.ok(startsWithWindows(), "an upgrade keeps Start with Windows");
assert.ok(backups().includes(backup), "an upgrade keeps backups");
const signIn = await fetch(`${upgraded.origin}/api/auth/login/password`, {
  method: "POST", headers: { "content-type": "application/json", origin: upgraded.origin }, body: JSON.stringify(owner),
});
assert.ok(signIn.ok, `the Owner signs in after the upgrade: ${signIn.status}`);

step("Uninstall Remote Server silently");
uninstall(serverDir);
assert.ok(!existsSync(join(serverDir, "node", "node.exe")), "the files are gone");
assert.ok(!alive(upgraded.pid), "the server was stopped");
await assert.rejects(fetch(upgraded.origin), "nothing answers any more");
assert.ok(!firewallRule(), "the firewall rule is removed");
assert.ok(!startsWithWindows(), "Start with Windows is removed");
assert.ok(existsSync(join(data, "auth.json")) && backups().includes(backup), "a silent uninstall never deletes accounts or backups");

console.log("\nBoth installers passed.");
process.exit(0);
