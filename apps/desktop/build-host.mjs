// Builds the Windows host app with the engine beside it:
// target/release/remote-host.exe and target/release/remote-engine.exe.
// Needs Visual Studio Build Tools with C++ and CMake, and rustup. Run `npm run host` from the repo root.
// `npm run host -- --installer` builds a per-user NSIS installer instead, with the engine and
// ENGINE_COMMIT.txt bundled: apps/desktop/target/release/bundle/nsis/Remote_<version>_x64-setup.exe.
// There is one app, "Remote", whichever release channel it follows (src/channel.rs). `--channel-stamp <channel>` stamps
// what the build is made as: stable, dev or development (the default, which takes no published
// updates). Dev builds also need `--prerelease <N>` and carry the version 1.2.3-dev.N. The release
// workflow derives both from the branch (.github/workflows/release.yml). REMOTE_CHANNEL_STAMP and REMOTE_PRERELEASE
// work too.
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { delimiter, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const desktop = join(root, "apps", "desktop");
const engineBuild = join(desktop, "target", "engine");
const installer = process.argv.includes("--installer");
let channel = process.env.REMOTE_CHANNEL_STAMP || "development";
let prerelease = process.env.REMOTE_PRERELEASE || undefined;
for (let i = 2; i < process.argv.length; i++) {
  const arg = process.argv[i];
  if (arg === "--channel-stamp" && ["stable", "dev", "development"].includes(process.argv[i + 1])) channel = process.argv[++i];
  else if (arg === "--prerelease" && /^\d+$/.test(process.argv[i + 1] ?? "")) prerelease = process.argv[++i];
  else if (arg !== "--installer") {
    console.error("Unknown option " + arg + ". Use --installer, --channel-stamp stable|dev|development and --prerelease <N>.");
    process.exit(1);
  }
}
const { stampVersion } = await import("../../packages/shared/releases.ts");
const baseVersion = JSON.parse(readFileSync(join(desktop, "tauri.conf.json"), "utf8")).version;
let version;
try {
  version = stampVersion(baseVersion, channel, prerelease);
} catch (e) {
  console.error(e.message);
  process.exit(1);
}
// Read by cargo at build time (src/channel.rs). Anything but stable or dev is a development build.
process.env.REMOTE_BUILD_CHANNEL = channel === "development" ? "" : channel;
// The version the app reports and the installer is named by. Tauri merges this over tauri.conf.json.
const stamp = { version };
if (version !== baseVersion) process.env.TAURI_CONFIG = JSON.stringify(stamp);
console.log(`Building Remote ${version} (${channel}).`);

// Cargo and Tauri inherit both release key sets' public pins for option_env! (src/main.rs release_trust):
// REMOTE_RELEASE_PUBLIC_KEY and REMOTE_RELEASE_MLDSA65_PUBLIC_KEY verify stable releases only, and
// REMOTE_PRERELEASE_PUBLIC_KEY and REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY Dev releases only. A build without
// the pre-release pair never accepts a Dev release. Say so when a set is only half there.
for (const [label, ed, ml] of [["stable", "REMOTE_RELEASE_PUBLIC_KEY", "REMOTE_RELEASE_MLDSA65_PUBLIC_KEY"], ["pre-release", "REMOTE_PRERELEASE_PUBLIC_KEY", "REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY"]]) {
  if (process.env[ed] && !process.env[ml]) console.warn(`Warning: the ${label} key set has ${ed} but no ${ml}, so this build checks those releases with Ed25519 only, not post-quantum.`);
  if (!process.env[ed] && process.env[ml]) console.warn(`Warning: the ${label} key set has ${ml} but no ${ed}, so this build trusts none of those releases.`);
}
// REMOTE_DASHBOARD_ORIGIN builds the dashboard address into the app (src/dashboard.rs): pairing then needs only a code,
// and the app can't be pointed at another dashboard. It must be an https origin, or http on this computer.
const dashboardOrigin = process.env.REMOTE_DASHBOARD_ORIGIN?.trim();
if (dashboardOrigin) {
  let url;
  try { url = new URL(dashboardOrigin); } catch {}
  const loopback = url?.protocol === "http:" && ["localhost", "127.0.0.1"].includes(url.hostname);
  if (!url || (url.protocol !== "https:" && !loopback) || url.origin !== dashboardOrigin.replace(/\/$/, "")) {
    console.error("REMOTE_DASHBOARD_ORIGIN must be an https origin without a path, such as https://remote.example.com, or http://localhost:<port>.");
    process.exit(1);
  }
  process.env.REMOTE_DASHBOARD_ORIGIN = url.origin;
  console.log(`Pairing with ${url.origin}, built in.`);
} else {
  delete process.env.REMOTE_DASHBOARD_ORIGIN;
}
function run(cmd, args, cwd = root) {
  console.log("> " + [cmd, ...args].join(" "));
  // npm is a .cmd script on Windows, which only a shell can start. Its arguments here are fixed words.
  const result = cmd === "npm"
    ? spawnSync([cmd, ...args].join(" "), { cwd, stdio: "inherit", shell: true })
    : spawnSync(cmd, args, { cwd, stdio: "inherit" });
  if (result.status !== 0) {
    console.error(`${cmd} failed with exit code ${result.status ?? result.error?.message}.`);
    process.exit(1);
  }
}

function cmake() {
  if (spawnSync("cmake", ["--version"]).status === 0) return "cmake";
  const vswhere = join(process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)", "Microsoft Visual Studio", "Installer", "vswhere.exe");
  if (existsSync(vswhere)) {
    const found = execFileSync(vswhere, ["-latest", "-products", "*", "-find", "**\\CMake\\bin\\cmake.exe"], { encoding: "utf8" }).trim().split(/\r?\n/)[0];
    if (found && existsSync(found)) return found;
  }
  console.error("CMake was not found. Install Visual Studio Build Tools with the C++ workload, or add cmake to PATH.");
  process.exit(1);
}

if (process.platform !== "win32") {
  console.error("The host app and engine build on Windows only.");
  process.exit(1);
}
const cargoBin = join(process.env.USERPROFILE ?? "", ".cargo", "bin");
if (!process.env.PATH?.split(delimiter).includes(cargoBin)) process.env.PATH = cargoBin + delimiter + process.env.PATH;

run("git", ["submodule", "update", "--init", "engine"]);
run("git", ["-C", "engine", "submodule", "update", "--init", "backend/native-host/third_party/openh264", "backend/native-host/third_party/opus"]);

const cm = cmake();
run(cm, ["-S", join(root, "engine", "backend"), "-B", engineBuild, "-A", "x64"]);
run(cm, ["--build", engineBuild, "--config", "Release", "--target", "remote-engine", "--parallel"]);
const engine = join(engineBuild, "headless", "Release", "remote-engine.exe");
if (!existsSync(engine)) {
  console.error("The engine build finished without " + engine + ".");
  process.exit(1);
}

run("npm", ["run", "build", "-w", "apps/desktop/ui"]);

if (installer) {
  // Tauri bundles the engine and this commit file through tauri.installer.conf.json.
  const commit = execFileSync("git", ["rev-parse", "HEAD:engine"], { cwd: root, encoding: "utf8" }).trim();
  mkdirSync(join(desktop, "target", "installer"), { recursive: true });
  writeFileSync(join(desktop, "target", "installer", "ENGINE_COMMIT.txt"), commit + "\n");
  const tauri = join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
  if (!existsSync(tauri)) {
    console.error("The Tauri CLI is missing. Run npm ci first.");
    process.exit(1);
  }
  const configs = ["--config", "tauri.installer.conf.json"];
  if (version !== baseVersion) {
    const file = join(desktop, "target", "installer", "version.conf.json");
    writeFileSync(file, JSON.stringify(stamp, null, 2));
    configs.push("--config", file);
  }
  run(process.execPath, [tauri, "build", "--bundles", "nsis", ...configs, "--ci", "--", "--locked"], desktop);
  const dir = join(desktop, "target", "release", "bundle", "nsis");
  const setups = readdirSync(dir).filter((f) => f === `Remote_${version}_x64-setup.exe`).map((f) => join(dir, f));
  setups.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  if (setups.length === 0) {
    console.error("The bundler finished without an installer in " + dir + ".");
    process.exit(1);
  }
  console.log("\nBuilt installer " + setups[0] + " (Remote " + version + ", " + channel + ", engine " + commit + ").");
} else {
  run("cargo", ["build", "--release", "--locked"], desktop);
  for (const profile of ["release", "debug"]) {
    const dir = join(desktop, "target", profile);
    if (!existsSync(join(dir, "remote-host.exe"))) continue;
    copyFileSync(engine, join(dir, "remote-engine.exe"));
  }
  console.log("\nBuilt " + join(desktop, "target", "release", "remote-host.exe") + " with remote-engine.exe beside it.");
}