// Builds Remote Connect with the engine beside it: target/release/remote-host.exe and target/release/remote-engine.exe.
// Needs Visual Studio Build Tools with C++ and CMake, and rustup. Run `npm run build` from the repository root.
// `npm run build -- --installer` builds a per-user NSIS installer instead, with the engine and
// ENGINE_COMMIT.txt bundled: target/release/bundle/nsis/Connect-Setup-<version>-x64.exe.
// Each release uses the same installation identity (src/channel.rs). `--channel-stamp <channel>` stamps
// what the build is made as: stable, dev or development, which takes no published updates. Without it, a build on the
// dev branch is dev and any other is development (local-stamp.mjs). Dev builds also need `--prerelease <N>` and carry
// the version 1.2.3-dev.N. The release workflow derives both from the branch (.github/workflows/release.yml).
// REMOTE_CHANNEL_STAMP and REMOTE_PRERELEASE work too.
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { delimiter, join } from "node:path";
import { fileURLToPath } from "node:url";
import { localStamp } from "./local-stamp.mjs";
import { installerName, stampVersion } from "./releases.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const engineBuild = join(root, "target", "engine");
const installer = process.argv.includes("--installer");
let { channel, prerelease } = process.env.REMOTE_CHANNEL_STAMP
  ? { channel: process.env.REMOTE_CHANNEL_STAMP, prerelease: process.env.REMOTE_PRERELEASE || undefined } : localStamp(root);
for (let i = 2; i < process.argv.length; i++) {
  const arg = process.argv[i];
  if (arg === "--channel-stamp" && ["stable", "dev", "development"].includes(process.argv[i + 1])) [channel, prerelease] = [process.argv[++i], undefined];
  else if (arg === "--prerelease" && /^\d+$/.test(process.argv[i + 1] ?? "")) prerelease = process.argv[++i];
  else if (arg !== "--installer") {
    console.error("Unknown option " + arg + ". Use --installer, --channel-stamp stable|dev|development and --prerelease <N>.");
    process.exit(1);
  }
}
const baseVersion = JSON.parse(readFileSync(join(root, "tauri.conf.json"), "utf8")).version;
let version;
try {
  version = stampVersion(baseVersion, channel, prerelease);
} catch (e) {
  console.error(e.message);
  process.exit(1);
}
// Read by cargo at build time (src/channel.rs). Anything but stable or dev is a development build.
process.env.REMOTE_BUILD_CHANNEL = channel === "development" ? "" : channel;
// The version the app reports and the installer is named by. build.rs and the Tauri bundler both merge this over
// tauri.conf.json, so the app and its installer agree.
const productName = channel === "dev" ? "Remote Connect (Dev)" : "Remote Connect";
const stamp = { version, productName };
process.env.TAURI_CONFIG = JSON.stringify(stamp);
console.log(`Building ${productName} ${version} (${channel}).`);

// Cargo inherits both release key sets' public pins for option_env! (src/main.rs release_trust):
// REMOTE_RELEASE_PUBLIC_KEY and REMOTE_RELEASE_MLDSA65_PUBLIC_KEY verify stable releases only, and
// REMOTE_PRERELEASE_PUBLIC_KEY and REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY Dev releases only. A build without
// the pre-release pair never accepts a Dev release. Say so when a set is only half there.
for (const [label, ed, ml] of [["stable", "REMOTE_RELEASE_PUBLIC_KEY", "REMOTE_RELEASE_MLDSA65_PUBLIC_KEY"], ["pre-release", "REMOTE_PRERELEASE_PUBLIC_KEY", "REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY"]]) {
  if (process.env[ed] && !process.env[ml]) console.warn(`Warning: the ${label} key set has ${ed} but no ${ml}, so this build checks those releases with Ed25519 only, not post-quantum.`);
  if (!process.env[ed] && process.env[ml]) console.warn(`Warning: the ${label} key set has ${ml} but no ${ed}, so this build trusts none of those releases.`);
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

// The engine built must be exactly the pinned commit: ENGINE_COMMIT.txt and the release manifest say so.
const pinnedEngine = execFileSync("git", ["rev-parse", "HEAD:engine"], { cwd: root, encoding: "utf8" }).trim();
function verifyEngineCheckout(when) {
  const head = execFileSync("git", ["-C", "engine", "rev-parse", "HEAD"], { cwd: root, encoding: "utf8" }).trim();
  const dirty = execFileSync("git", ["-C", "engine", "status", "--porcelain"], { cwd: root, encoding: "utf8" }).trim();
  if (head !== pinnedEngine || dirty) {
    console.error(`The engine checkout ${when} is not the pinned commit ${pinnedEngine}: it is at ${head}${dirty ? " with local changes:\n" + dirty : ""}.`);
    console.error("Run git submodule update --init --recursive engine, or commit a new pin (docs/engine.md).");
    process.exit(1);
  }
}
verifyEngineCheckout("before the build");

const cm = cmake();
run(cm, ["-S", join(root, "engine", "backend"), "-B", engineBuild, "-A", "x64"]);
run(cm, ["--build", engineBuild, "--config", "Release", "--target", "remote-engine", "--parallel"]);
const engine = join(engineBuild, "headless", "Release", "remote-engine.exe");
if (!existsSync(engine)) {
  console.error("The engine build finished without " + engine + ".");
  process.exit(1);
}

verifyEngineCheckout("after the build");
console.log(`Engine ${pinnedEngine} built.`);

const helperTarget = join(root, "target", "uac-helper");
run("cargo", ["build", "--release", "--locked", "--target-dir", helperTarget], join(root, "helper"));
const uacHelper = join(helperTarget, "release", "remote-uac-helper.exe");
// The Host only installs this exact helper (src/uac.rs, installer-level.ps1).
process.env.REMOTE_UAC_HELPER_SHA256 = createHash("sha256").update(readFileSync(uacHelper)).digest("hex");

// The terminal command, which goes on PATH from the installer's bin folder (cli/).
const cliTarget = join(root, "target", "cli");
run("cargo", ["build", "--release", "--locked", "--target-dir", cliTarget], join(root, "cli"));

if (installer) {
  // Tauri bundles the engine and this commit file through tauri.installer.conf.json.
  const commit = pinnedEngine;
  mkdirSync(join(root, "target", "installer"), { recursive: true });
  writeFileSync(join(root, "target", "installer", "ENGINE_COMMIT.txt"), commit + "\n");
  const tauri = join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
  if (!existsSync(tauri)) {
    console.error("The Tauri CLI is missing. Run npm ci first.");
    process.exit(1);
  }
  const configs = ["--config", "tauri.installer.conf.json"];
  const file = join(root, "target", "installer", "version.conf.json");
  writeFileSync(file, JSON.stringify(stamp, null, 2));
  configs.push("--config", file);
  // The app is plain Rust (no Tauri runtime), so cargo builds it and the Tauri CLI only bundles the installer.
  run("cargo", ["build", "--release", "--locked"], root);
  // The bundler packs mainBinaryName (Remote.exe). Without this copy it fails, or packs one left by an older build.
  copyFileSync(join(root, "target", "release", "remote-host.exe"), join(root, "target", "release", "Remote.exe"));
  run(process.execPath, [tauri, "bundle", "--bundles", "nsis", ...configs, "--ci"], root);
  const dir = join(root, "target", "release", "bundle", "nsis");
  const bundled = join(dir, `${productName}_${version}_x64-setup.exe`);
  if (!existsSync(bundled)) {
    console.error("The bundler finished without an installer in " + dir + ".");
    process.exit(1);
  }
  // The release manifest and updater use the same artifact name on both channels.
  const setup = join(dir, installerName(version));
  if (bundled !== setup) renameSync(bundled, setup);
  console.log(`\nBuilt installer ${setup} (${productName} ${version}, ${channel}, engine ${commit}).`);
} else {
  run("cargo", ["build", "--release", "--locked"], root);
  for (const profile of ["release", "debug"]) {
    const dir = join(root, "target", profile);
    if (!existsSync(join(dir, "remote-host.exe"))) continue;
    copyFileSync(engine, join(dir, "remote-engine.exe"));
    copyFileSync(uacHelper, join(dir, "remote-uac-helper.exe"));
  }
  console.log("\nBuilt " + join(root, "target", "release", "remote-host.exe") + " with remote-engine.exe beside it.");
}
