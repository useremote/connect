# Development

## Prerequisites

- Node 26. CI and the author use it. The dashboard server runs TypeScript directly with `node server/main.ts`.
- Git with submodule support.
- For the host app, on Windows: Visual Studio Build Tools with the C++ workload, the WebView2 runtime, and rustup. `apps/desktop/rust-toolchain.toml` pins the MSVC toolchain `stable-x86_64-pc-windows-msvc`, which rustup installs on first use.

## Checkout

```sh
git clone --recurse-submodules https://github.com/useremote/remote.git
cd remote
npm ci
```

Use `git submodule update --init --recursive` if the clone was not recursive. The repository is private for now, so cloning needs access to it. The dashboard imports modules from `engine/backend/headless` through `packages/engine-client`, so `npm run check` and `npm run build` need the submodule checked out. The host installer also builds it, which needs CMake and the Visual Studio C++ tools (see below).

## Commands

Run from the repository root unless noted.

| Command | What it does |
| --- | --- |
| `npm ci` | Installs the workspaces `apps/dashboard`, `apps/desktop/ui` and `packages/*` |
| `npm run host -- --installer` | Builds the per-user Windows installer, see [Windows installer](#windows-installer) |
| `npm run check` | `tsc` for the dashboard page, the dashboard server and the desktop UI |
| `node --test apps/dashboard/server/*.test.ts` | The dashboard server tests, see [Tests](#tests) |
| `npm run build` | Builds the dashboard into `apps/dashboard/dist` and the desktop UI into `apps/desktop/ui/dist` |
| `npm run dashboard` | Runs `node build.mjs --serve`: rebuilds on change and serves the page and API on `http://localhost:5173` |
| `npm run start -w apps/dashboard` | Serves a built dashboard. Run `npm run build` first |
| `npm run reset-passkeys -w apps/dashboard -- --yes` | Removes the owner account and every sign-in method, see [security.md](security.md#account-recovery) |

Host app, in `apps/desktop` after `npm run build -w apps/desktop/ui` (the binary embeds `ui/dist`):

```sh
cargo check --locked
cargo test --locked
cargo build --release --locked   # target/release/remote-host.exe
```

To build a host you can run, use `npm run host` from the repository root. It initializes the engine submodule, builds `remote-engine.exe` with CMake into `apps/desktop/target/engine`, builds the window UI and the release app, and copies the engine beside `remote-host.exe` (and beside a debug build, if one exists). Start the dashboard with `npm run dashboard`, then open the app and select Start. It finds the dashboard on port 5173. Select Pair and enter the code in Add device.

Rebuild `ui/` whenever the window contents change. A plain `cargo build` produces a debug binary at `target/debug/remote-host.exe`.

### Windows installer

`npm run host -- --installer` builds the engine the same way, writes the pinned engine commit to `apps/desktop/target/installer/ENGINE_COMMIT.txt`, and runs the Tauri CLI (`@tauri-apps/cli`, a root dev dependency) to produce a per-user NSIS installer:

```text
apps/desktop/target/release/bundle/nsis/Remote_<version>_x64-setup.exe
```

The version comes from `apps/desktop/tauri.conf.json`. The settings are in `bundle` there. `tauri.installer.conf.json` adds the bundled files, `remote-engine.exe` and `ENGINE_COMMIT.txt`, and is only used by this command, so `cargo check` does not need the engine built. `installer-hooks.nsh` holds the NSIS hooks.

| Fact | Value |
| --- | --- |
| Installed program | `Remote.exe` (`mainBinaryName`), with `remote-engine.exe`, `ENGINE_COMMIT.txt` and `uninstall.exe` beside it |
| Install scope | Current user, no administrator prompt |
| Default folder | `%LOCALAPPDATA%\Remote`, or the folder of a previous installer-made install, which the installer remembers in `HKCU\Software\Remote\Remote` |
| Shortcuts | Start Menu `Remote.lnk` always. A Desktop `Remote.lnk` for silent and passive installs, and on the finish page of an interactive one. `/NS` creates none |
| Silent install | `Remote_<version>_x64-setup.exe /S`. Add `/D=<folder>` last on the command line, with no quotes, to choose the folder |
| Uninstall | Add or remove programs, or `<folder>\uninstall.exe /S` |
| Uninstall registry entry | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Remote` |
| User settings | `%APPDATA%\dev.remote.host`, never removed. The hooks turn the uninstaller's "delete app data" option off, so `/DELETEAPPDATA` and the check box do nothing |

Installing a newer version over an existing one replaces the program files, the engine and `ENGINE_COMMIT.txt`, and keeps the folder, the settings and the shortcut. A copy made by hand, for example `%LOCALAPPDATA%\Programs\Remote\Remote.exe`, is not tracked by the installer. To replace it, install with `/D=%LOCALAPPDATA%\Programs\Remote`. The installer is unsigned, so Windows SmartScreen may warn on first run.

### Install channels

Stable, dev and experimental builds can be installed side by side, so one computer can keep the stable app and try a dev build. Build a channel with `npm run host -- --installer --channel dev` or `--channel experimental`. Without `--channel` the build is the stable app.

| | Stable | Dev | Experimental |
| --- | --- | --- | --- |
| App and Start Menu name | Remote | Remote (dev) | Remote (experimental) |
| Executable | `Remote.exe` | `Remote-dev.exe` | `Remote-experimental.exe` |
| Identifier and settings folder | `dev.remote.host` | `dev.remote.host.dev` | `dev.remote.host.experimental` |
| Received files | `Downloads\Remote` | `Downloads\Remote (dev)` | `Downloads\Remote (experimental)` |

Each channel also has its own Windows startup entry and single-instance event, so each pairs, starts and runs on its own. Channel builds take no published updates, which are stable builds. The channel is compiled in from `REMOTE_CHANNEL` (`apps/desktop/src/channel.rs`); the window title comes from the build's Tauri config.

The dashboard names its channel the same way when built with `REMOTE_CHANNEL=dev npm run build -w apps/dashboard`: the sidebar and page titles read "Remote (dev)". To run dashboards side by side, give each its own `REMOTE_PORT`, `REMOTE_ORIGIN` and `REMOTE_AUTH_FILE`, and pair each channel's app with its own dashboard.

## Tests

Run `node --test apps/dashboard/server/*.test.ts` from the root. The tests use temporary data and simulated hosts, and cover sign-in and account recovery (with a simulated identity provider), access modes and permissions, invitations, the activity journal and history, the device relay and stream viewer, power, Wake-on-LAN, the owner terminal and its re-verification, transfer, native touch, shortcuts, viewer preference backup and the release check. Single files work too, for example `node --test apps/dashboard/server/terminal.test.ts`.

`apps/dashboard/tests/*.mjs` are Playwright scripts and benchmarks (`access-ui`, `connect-ui`, `history-ui`, `power-ui`, `terminal-ui`, `transfer-ui`, `desktop-flow`, `viewer`, `engine-bench`, `relay-bench`). They drive a running dashboard, and some need a built engine or a paired host, so they are run by hand and not by CI.

Rust unit tests in `apps/desktop/src` cover version parsing, release filtering, signed release metadata, permissions, settings, the emergency lock, power, transfer, Wake-on-LAN and the terminal. `apps/desktop/tests/update-verification/run.mjs` exercises update verification against fixtures. `cargo test -- --ignored` adds a test that reads a public repository's releases over the network. It uses `tauri-apps/tauri` unless `REMOTE_UPDATE_TEST_REPO` is set.

## Continuous integration

The project uses three long-lived branches: `dev` for development, `main` for stable releases and `experimental` for experiments. `remote` and `remote-engine` use the same names. Both repositories run CI on pushes to those branches and on every pull request. Dependabot opens its weekly pull requests against `dev`.

`.github/workflows/ci.yml`:

| Job | Runner | Steps |
| --- | --- | --- |
| Dashboard and desktop UI | Ubuntu | `npm ci`, `npm run check`, `node --test apps/dashboard/server/*.test.ts`, `npm run build` |
| Desktop host | Windows | `npm ci`, desktop UI build, `cargo check --locked`, `cargo test --locked` |
| Engine submodule | Ubuntu | Recursive checkout, no missing or modified submodule, pinned commit is in the history of `remote-engine` `main`, `dev` or `experimental` |

`remote-engine` is public, so the submodule needs no token.

`.github/workflows/release.yml` is manual. It runs `npm run host -- --installer` on Windows Server 2022 with Visual Studio 2022 and CMake, so the engine is built from the pinned submodule and bundled into the installer. It uploads the installer, `SHA256SUMS.txt`, `ENGINE_COMMIT.txt` and an unsigned `remote-release.json` as the `remote-windows-installer` workflow artifact. For `main`, a second job in the `release` environment signs the manifest and replaces the artifact with the signed copy. See [release signing](security.md#release-signing). It attests build provenance only when the repository is public, because attestations are not available for private repositories on the current plan. It does not publish a release.

The two engine update workflows are described in [engine.md](engine.md#update-pipeline).

### Security scans

All scans use free tools. `remote` is private without GitHub Advanced Security, so CodeQL and GitHub secret scanning are not available there.

| Where | Scan | Notes |
| --- | --- | --- |
| `remote`, `security.yml` | `npm audit --omit=dev --audit-level=high` | Fails on high or critical advisories in production dependencies, which are what the dashboard server and the bundled pages run. A second, non-blocking run covers build tools too |
| `remote`, `security.yml` | `cargo audit` on `apps/desktop/Cargo.lock` | Fails on known vulnerabilities. Warnings such as unmaintained crates are listed only. The binary is downloaded from the RustSec release and checked against a pinned SHA-256 |
| both, `security.yml` | `gitleaks git` over the full history | The CLI from the gitleaks release, checked against a pinned SHA-256 and the release checksum file. `gitleaks-action` is not used because it needs a license for organizations. Reviewed false positives are allowed in `.github/gitleaks.toml` |
| `remote-engine`, `security.yml` | CodeQL for `actions` and `c-cpp` | `c-cpp` builds only the headless engine target after initializing the openh264 and opus submodules |
| both, `dependabot.yml` | Weekly updates | npm and cargo (`remote` only), GitHub Actions and submodules, targeting `dev` |

The scans also run every Monday. To run them locally, use `npm audit`, `cargo audit --file apps/desktop/Cargo.lock` and `gitleaks git --config .github/gitleaks.toml .`.
## Conventions

UI follows the Kumo design system with real `@cloudflare/kumo` components. Theme tokens live in `packages/ui/theme.css`. UI copy avoids dot separators, bullets and dashes as text separators. Never commit settings, credentials, `.data/` or tunnel configuration.
