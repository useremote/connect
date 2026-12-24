// Installs, starts, upgrades and uninstalls the Remote Connect installer silently, on a throwaway Windows runner only: it
// writes %LOCALAPPDATA%. CI's "Installer" job runs it.
//   node .github/scripts/installer-test.mjs <Remote-Connect-Setup-x64.exe>
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

if (process.platform !== "win32" || process.env.CI !== "true") throw new Error("Only a throwaway CI runner runs this: it installs the app.");
const setup = resolve(process.argv[2] ?? "");
assert.ok(process.argv[2] && existsSync(setup), "Give the installer.");

const local = process.env.LOCALAPPDATA;
const dir = join(local, "Remote");
// Remote Server keeps its data inside this app's install folder.
const serverData = join(dir, "dashboard");
const MINUTES = 60_000;
const step = (text) => console.log(`\n== ${text}`);

/** Runs a program to its end. No output is piped, so an app it leaves running can't hold this open. */
function run(exe, args, options = {}) {
  const r = spawnSync(exe, args, { stdio: "ignore", timeout: 6 * MINUTES, ...options });
  assert.equal(r.status, 0, `${exe} ${args.join(" ")} gave ${r.status ?? r.error?.message ?? r.signal}`);
}
const install = (...more) => run(setup, ["/S", ...more]);
// `_?=` keeps the uninstaller from handing over to a copy and returning early. NSIS needs it last and unquoted.
const uninstall = () => run(join(dir, "uninstall.exe"), ["/S", `_?=${dir}`], { windowsVerbatimArguments: true, argv0: `"${join(dir, "uninstall.exe")}"` });

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

// A build from dev says so in its shortcut and in Add or Remove Programs, in the same folder as any other build.
const version = spawnSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", "(Get-Item -LiteralPath $env:SETUP).VersionInfo.ProductVersion"],
  { encoding: "utf8", env: { ...process.env, SETUP: setup } }).stdout.trim();
assert.match(version, /^\d+\.\d+\.\d+(-dev\.\d+)?$/, "the installer says its version");
const name = version.includes("-dev.") ? "Remote Connect (Dev)" : "Remote Connect";
const listed = (key) => spawnSync("reg", ["query", `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${key}`, "/v", "DisplayName"], { encoding: "utf8" }).stdout.trim().split("REG_SZ").pop().trim();
const shortcut = (name) => existsSync(join(process.env.APPDATA, "Microsoft", "Windows", "Start Menu", "Programs", `${name}.lnk`));

step("Install beside Remote Server's data");
mkdirSync(join(serverData, "backups"), { recursive: true });
const kept = [join(serverData, "auth.json"), join(serverData, "backups", "one.rsbak")];
for (const file of kept) writeFileSync(file, "server data");
const keeps = (when) => { for (const file of kept) assert.ok(existsSync(file) && readFileSync(file, "utf8") === "server data", `${when} leaves the server's ${file}`); };
install();
for (const file of ["Remote.exe", "remote-engine.exe", "ENGINE_COMMIT.txt"]) assert.ok(existsSync(join(dir, file)), `${file} is installed`);
keeps("installing");
assert.equal(listed("Remote"), name);
assert.ok(shortcut(name), "the Start menu shortcut has the app's name");

step("Start");
// Settings from a version before access levels, with the terminal on: the first start then has a notice to show.
const hostData = join(process.env.APPDATA, "dev.remote.host");
mkdirSync(hostData, { recursive: true });
writeFileSync(join(hostData, "device.json"), JSON.stringify({ name: "runner", type: "desktop", synced: true, changedAt: 1 }));
writeFileSync(join(hostData, "terminal.json"), JSON.stringify({ allow: true }));
const host = spawn(join(dir, "Remote.exe"), [], { stdio: "ignore", detached: true });
// Staying alive isn't enough: a start that hangs does too.
const title = () => spawnSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", `(Get-Process -Id ${host.pid}).MainWindowTitle`], { encoding: "utf8" }).stdout.trim();
let shown = "";
for (let i = 0; i < 30 && !shown; i++) { await wait(1000); shown = title(); }
assert.ok(alive(host.pid), "Remote Connect stays running");
assert.match(shown, /^Remote/, "Remote Connect opens its window");

step("Upgrade while it runs");
install("/UPDATE");
assert.ok(existsSync(join(dir, "Remote.exe")), "the upgrade left the app installed");
assert.ok(!alive(host.pid), "the upgrade stopped the running app");
keeps("an upgrade");

step("Uninstall");
uninstall();
assert.ok(!existsSync(join(dir, "Remote.exe")), "the app is gone");
keeps("uninstalling");

console.log("\nThe installer passed.");
process.exit(0);
