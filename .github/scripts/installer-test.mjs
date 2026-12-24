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

// The user's PATH as the registry has it, unexpanded, with its type.
const powershell = (command, env = {}) => {
  const r = spawnSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", command], { encoding: "utf8", env: { ...process.env, ...env } });
  assert.equal(r.status, 0, r.stderr);
  return r.stdout.replace(/\r?\n$/, "");
};
const userPath = () => powershell(`$k = Get-Item HKCU:\\Environment; "$($k.GetValueKind('Path'))=$($k.GetValue('Path', '', 'DoNotExpandEnvironmentNames'))"`);
/** Runs a command by name with the PATH a terminal opened now would get. */
const command = (line) => {
  const Path = powershell("[Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')");
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => key.toLowerCase() !== "path"));
  return spawnSync(process.env.ComSpec, ["/d", "/s", "/c", `"${line}"`], { windowsVerbatimArguments: true, encoding: "utf8", timeout: MINUTES, env: { ...env, Path } });
};
// Entries of every kind another program could have left there, longer than an NSIS string.
const others = ["%USERPROFILE%\\Some Tools", "", "C:\\With Space\\", "relative", ...Array.from({ length: 60 }, (_, i) => `C:\\Tools\\Another program ${i}`)].join(";");
powershell("Set-ItemProperty -Path HKCU:\\Environment -Name Path -Type ExpandString -Value $env:OTHERS", { OTHERS: others });
const onPath = `ExpandString=${others};${join(dir, "bin")}`;

step("Install beside Remote Server's data");
mkdirSync(join(serverData, "backups"), { recursive: true });
const kept = [join(serverData, "auth.json"), join(serverData, "backups", "one.rsbak")];
for (const file of kept) writeFileSync(file, "server data");
const keeps = (when) => { for (const file of kept) assert.ok(existsSync(file) && readFileSync(file, "utf8") === "server data", `${when} leaves the server's ${file}`); };
install();
for (const file of ["Remote.exe", "remote-engine.exe", "ENGINE_COMMIT.txt", "bin\\remote-connect.exe", "bin\\remote-engine.cmd"]) assert.ok(existsSync(join(dir, file)), `${file} is installed`);
keeps("installing");
assert.equal(listed("Remote"), name);
assert.ok(shortcut(name), "the Start menu shortcut has the app's name");

step("Commands");
assert.equal(userPath(), onPath, "PATH has the bin folder at its end and keeps the rest");
const named = command("remote-connect version");
assert.equal(named.status, 0, named.stderr);
assert.match(named.stdout, /^Remote Connect \d+\.\d+\.\d+/);
// A runner may have no encoder. Either way it is the engine that answers.
const probe = command("remote-engine probe");
assert.match(probe.stdout, /^\{.*\}\s*$/s, `remote-engine probe gave ${probe.status}: ${probe.stdout}${probe.stderr}`);
const quoted = command('"remote-engine" probe');
assert.match(quoted.stdout, /^\{.*\}\s*$/s, `a quoted name gave ${quoted.status}: ${quoted.stdout}${quoted.stderr}`);
const closed = command("remote-connect status --json");
assert.deepEqual([closed.status, JSON.parse(closed.stdout).running], [0, false], "the app isn't running yet");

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

const running = command("remote-connect status --json");
assert.equal(running.status, 0, running.stdout + running.stderr);
const status = JSON.parse(running.stdout);
assert.deepEqual([status.ok, status.running, status.paired], [true, true, false], running.stdout);
const start = command("remote-connect start --json");
assert.deepEqual([start.status, JSON.parse(start.stdout).ok], [1, false], "nothing starts before pairing");

step("Upgrade while it runs");
install("/UPDATE");
assert.ok(existsSync(join(dir, "Remote.exe")), "the upgrade left the app installed");
assert.ok(!alive(host.pid), "the upgrade stopped the running app");
keeps("an upgrade");
assert.equal(userPath(), onPath, "an upgrade adds nothing twice");

step("Uninstall");
uninstall();
assert.ok(!existsSync(join(dir, "Remote.exe")), "the app is gone");
assert.ok(!existsSync(join(dir, "bin")), "the commands are gone");
assert.equal(userPath(), `ExpandString=${others}`, "PATH is as it was before");
keeps("uninstalling");

console.log("\nThe installer passed.");
process.exit(0);
