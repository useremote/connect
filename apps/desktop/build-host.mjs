// Builds the Windows host app with the engine beside it:
// target/release/remote-host.exe and target/release/remote-engine.exe.
// Needs Visual Studio Build Tools with C++ and CMake, and rustup. Run `npm run host` from the repo root.
// `npm run host -- --installer` builds a per-user NSIS installer instead, with the engine and
// ENGINE_COMMIT.txt bundled: apps/desktop/target/release/bundle/nsis/Remote_<version>_x64-setup.exe.
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { delimiter, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const desktop = join(root, "apps", "desktop");
const engineBuild = join(desktop, "target", "engine");
const installer = process.argv.includes("--installer");
for (const arg of process.argv.slice(2)) {
  if (arg !== "--installer") {
    console.error("Unknown option " + arg + ". The only option is --installer.");
    process.exit(1);
  }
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
  run(process.execPath, [tauri, "build", "--bundles", "nsis", "--config", "tauri.installer.conf.json", "--ci", "--", "--locked"], desktop);
  const dir = join(desktop, "target", "release", "bundle", "nsis");
  const setups = readdirSync(dir).filter((f) => f.endsWith("-setup.exe")).map((f) => join(dir, f));
  setups.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  if (setups.length === 0) {
    console.error("The bundler finished without an installer in " + dir + ".");
    process.exit(1);
  }
  console.log("\nBuilt installer " + setups[0] + " (engine " + commit + ").");
} else {
  run("cargo", ["build", "--release", "--locked"], desktop);
  for (const profile of ["release", "debug"]) {
    const dir = join(desktop, "target", profile);
    if (existsSync(join(dir, "remote-host.exe"))) copyFileSync(engine, join(dir, "remote-engine.exe"));
  }
  console.log("\nBuilt " + join(desktop, "target", "release", "remote-host.exe") + " with remote-engine.exe beside it.");
}