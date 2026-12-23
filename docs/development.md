# Development

## Prerequisites

- Node 26. CI and the author use it. The dashboard server runs TypeScript directly with `node server/main.ts`.
- Git with submodule support.
- For the host app, on Windows: Visual Studio Build Tools with the C++ workload, and rustup. `apps/desktop/rust-toolchain.toml` pins the MSVC toolchain `stable-x86_64-pc-windows-msvc`, which rustup installs on first use.

## Checkout

```sh
git clone --recurse-submodules https://github.com/useremote/remote.git
cd remote
npm ci
```

Use `git submodule update --init --recursive` if the clone was not recursive. The dashboard imports modules from `engine/backend/headless` through `packages/engine-client`, so `npm run check` and `npm run build` need the submodule checked out. The host installer also builds it, which needs CMake and the Visual Studio C++ tools (see below).

## Commands

Run from the repository root unless noted.

| Command | What it does |
| --- | --- |
| `npm ci` | Installs the workspaces `apps/dashboard`, `apps/server` and `packages/*` |
| `npm run host -- --installer` | Builds the per-user Windows installer, see [Windows installer](#windows-installer) |
| `npm run check` | `tsc` for the dashboard page, the dashboard server and the `remote-server` CLI |
| `node --test apps/dashboard/server/*.test.ts` | The dashboard server tests, see [Tests](#tests) |
| `npm run build` | Builds the dashboard into `apps/dashboard/dist` |
| `npm run server -- <command>` | The `remote-server` CLI, see [server.md](server.md#cli-reference) |
| `node --test apps/server/cli/*.test.ts` | CLI tests: starts a real server on port 5394 in a temporary data folder |
| `npm run dashboard` | Runs `node build.mjs --serve`: rebuilds on change and serves the page and API on `http://localhost:5173` |
| `npm run start -w apps/dashboard` | Serves a built dashboard. Run `npm run build` first |
| `npm run reset-passkeys -w apps/dashboard -- --yes` | Removes the owner account and every sign-in method, see [security.md](security.md#account-recovery) |

Host app, in `apps/desktop`:

```sh
cargo check --locked
cargo test --locked
cargo build --release --locked   # target/release/remote-host.exe
```

To build a host you can run, use `npm run host` from the repository root. It initializes the engine submodule, builds `remote-engine.exe` with CMake into `apps/desktop/target/engine`, builds the release app, and copies the engine beside `remote-host.exe` (and beside a debug build, if one exists). Start the dashboard with `npm run dashboard`, then open the app and select Start. It finds the dashboard on port 5173. In the dashboard, choose Add device and copy the pairing code, then select Pair in the app and paste it.

Remote Server app, in `apps/server/desktop`: `cargo check`, `cargo test`, `cargo build --release`. Debug builds use `REMOTE_SERVER_NODE` when set, then bundled Node if present, then Node from `PATH`. Release builds use only bundled Node.

The windows are native: each app's `view/` crate holds its pages and behavior over `packages/remote-ui` and the Kumo port in `kumo/`. `cargo test` in a `view/` folder runs them with fixed answers, and its parity test draws each scenario to PNG files when `REMOTE_PARITY_OUT` names a folder. A plain `cargo build` produces a debug binary at `target/debug/remote-host.exe`.

### Windows installer

`npm run host -- --installer` builds the engine the same way (refusing an `engine/` checkout that differs from the pin, see [engine.md](engine.md#updating-the-engine)), writes the pinned engine commit to `apps/desktop/target/installer/ENGINE_COMMIT.txt`, and runs the Tauri CLI (`@tauri-apps/cli`, a root dev dependency) to produce a per-user NSIS installer:

```text
apps/desktop/target/release/bundle/nsis/Connect-Setup-<version>-x64.exe
```

The version comes from `apps/desktop/tauri.conf.json`. The settings are in `bundle` there. `tauri.installer.conf.json` adds the bundled files, `remote-engine.exe`, `ENGINE_COMMIT.txt` and the Virtual Display Driver files under `vdd\`, and is only used by this command, so `cargo check` does not need the engine built. `installer-hooks.nsh` holds the NSIS hooks: the level page's result and the driver's removal on uninstall. Steps that need an administrator run `installer-vdd.ps1` and `installer-level.ps1`, compiled into the app; the installer starts the app with `--as-admin` for them. `cargo test` checks the script's pinned SHA-256 hashes against the bundled driver files. Installer switches: `/S` is silent (no level page, so Control or the level already saved). `/NOVDD` is accepted and does nothing, since the installer no longer installs the driver.

| Fact | Value |
| --- | --- |
| Installed program | `Remote.exe` (`mainBinaryName`), with `remote-engine.exe`, `ENGINE_COMMIT.txt` and `uninstall.exe` beside it |
| Install scope | Current user, no administrator prompt |
| Default folder | `%LOCALAPPDATA%\Remote`, or the folder of a previous installer-made install, which the installer remembers in `HKCU\Software\Remote\Remote` |
| Shortcuts | Start menu shortcut named Remote Connect (Stable) or Remote Connect (Dev). Silent and passive installs also create a desktop shortcut. Interactive installs offer one on the finish page. Upgrades rename existing shortcuts that target this installation. `/NS` skips shortcut creation |
| Silent install | `Connect-Setup-<version>-x64.exe /S`. Add `/D=<folder>` last on the command line, with no quotes, to choose the folder |
| Uninstall | Add or remove programs, or `<folder>\uninstall.exe /S` |
| Uninstall registry entry | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Remote` |
| User settings | `%APPDATA%\dev.remote.host` and the pairing credential in Credential Manager. Uninstalling keeps them unless "Delete the application data" is ticked (or `/DELETEAPPDATA` is passed), which removes both. Updates never remove them |

Installing a newer version over an existing one replaces the program files, the engine and `ENGINE_COMMIT.txt`, and keeps the install folder, settings and pairing. An existing install at `%LOCALAPPDATA%\Programs\Remote\Remote.exe` upgrades at that path. Add or Remove Programs shows the new name under the same registry key. A copy made by hand, for example `%LOCALAPPDATA%\Programs\Remote\Remote.exe`, is not tracked by the installer. To replace it, install with `/D=%LOCALAPPDATA%\Programs\Remote`. The installer is unsigned, so Windows SmartScreen may warn on first run.

### Release channels

Stable builds display **Remote Connect** and **Remote Server**, and Dev builds **Remote Connect (Dev)** and **Remote Server (Dev)**, in their windows, shortcuts and Add or Remove Programs. Installing one channel replaces the other. Remote Connect's channels share the identifier `dev.remote.host`, one settings folder in `%APPDATA%`, one Credential Manager entry, one startup entry and one running copy (a second launch shows and focuses the first). Switching channels keeps accounts, pairing, the device credential, settings, permissions and history. Nothing is paired again.

| Channel | Branch | Releases | Takes |
| --- | --- | --- | --- |
| Stable | `main` | `<app>-vX.Y.Z` | stable |
| Dev | `dev` | `<app>-vX.Y.Z-dev.N`, a GitHub pre-release | dev and stable |

Remote Connect (`connect-v`) and Remote Server (`server-v`) have their own versions and releases, so a change to one doesn't release the other. Remote Connect's version is in `apps/desktop/tauri.conf.json` and `Cargo.toml`. Remote Server's is in `apps/server/desktop/tauri.conf.json` and `Cargo.toml`, `apps/server/package.json` and `apps/dashboard/package.json`. Raise the version in the README's download links with it; a test compares them. The bridge protocol (`BRIDGE_PROTOCOL`) decides which versions work together, and Remote Connect skips releases its server can't serve.

The newest version among the channels a person follows wins. The channel is a setting: in the app's Updates section (saved in `settings.json`, defaulting to the build's own channel, or stable), and for the dashboard in Settings > Server > Updates (Owner or Admin, saved in `auth.json`, preset by `REMOTE_UPDATE_CHANNEL`). Both show the installed version and build channel. The dashboard header and desktop title also show the build channel. Existing saved Beta and Experimental preferences are read as Dev. The app installs verified updates; the dashboard only tells the owner about them. In the app, choosing a less stable channel is a widening change, so it waits until no dashboard link is up, like other permissions.

Each build is stamped with what it was made as. `release.yml` derives it from the branch: `main` for Stable, `dev` for Dev (`X.Y.Z-dev.<run number>`), and other branches for Development, which is never offered updates. A local build on the `dev` branch is a Dev build numbered by its commits (`X.Y.Z-dev.<commit count>`, `packages/shared/local-stamp.mjs`), and on any other branch a development build. To stamp it yourself: `npm run host -- --installer --channel-stamp dev --prerelease 3`, or for the dashboard `npm run build -w apps/dashboard -- --channel-stamp stable`. Remote Server takes its stamp from the dashboard build. A dashboard built from a checkout of a `server-v` release tag is stamped as that release by itself. The signed release manifest records the channel, and both verifiers refuse a manifest whose channel disagrees with its version's suffix or with GitHub's pre-release flag, so a signed dev can't be passed off as stable.

**Version order.** Versions are `X.Y.Z` with an optional `-dev.N`, with no leading zeros, and both the app and the dashboard refuse any other form. They compare as semantic versions: the numbers first, then a pre-release sorts before the release with the same numbers, and `N` compares as a number (`dev.10` is newer than `dev.9`). Bump an app's `X.Y.Z` on `dev` when work on its next release starts, so subsequent Dev builds sort above it. Each check reads at most the five newest releases of the followed channels.

**Dashboards run from a branch.** A dashboard built from a branch other than `dev`, not a release tag, is a development build and lists no updates, so its owner won't hear of security releases. Stamp it for the channel you follow, for example `REMOTE_CHANNEL_STAMP=dev REMOTE_PRERELEASE=1 npm run build -w apps/dashboard`.

Switching to a more stable channel never downgrades on its own. The current build stays until that channel has a newer version. Until then the app offers "Install <version> from <channel>", only when that release's manifest says it reads this computer's data (`dataSchema`).

### Data versions and rollback

The app writes `data-version.json` (data schema N, `apps/desktop/src/datadir.rs`) to its settings folder. The dashboard records `schema` in `auth.json` (`apps/dashboard/server/data-dir.ts`). At startup, a build that finds newer data refuses to start and says why, so an older build never rewrites data it doesn't understand. A build that finds older data backs it up before migrating it: the app copies its settings and opt-in files to `backups\<schema>-<time>\`, the dashboard copies `auth.json` to `auth.json.backup-<schema>-<time>`, and each keeps the newest five. The app's backups stay inside its settings folder: it refuses to back up (and so to migrate) when the folder, `backups\` or the new backup is a link or junction, copies only plain files, and leaves the obsolete key out of `connection.json`. The dashboard's backups are owner-only on POSIX systems and are deleted after 30 days (see [security](security.md#dashboard-server)). The dashboard's activity journal (`auth.json.activity.sqlite`) records its schema in SQLite's `user_version`; a build older than the journal refuses to start in the same way. The reset command (`npm run reset-passkeys`) also refuses newer data.

The dashboard also takes `dashboard.lock` in its data folder, so two dashboard servers never use the same `auth.json`. The lock is created atomically and records the process id, the computer and a random value; the running server touches it every 10 seconds. A lock whose process has ended, or that hasn't been touched for 60 seconds (so a process id reused after a crash doesn't keep it), is taken over, by one starting server at a time (`dashboard.lock.takeover` serializes it), so two servers starting together can't both run. A lock written on another computer (a shared folder) is never taken over: the error names that computer, and once no dashboard runs there, delete `dashboard.lock` by hand. A `dashboard.lock.takeover` older than a minute was left by a server that stopped while taking over; delete it when no dashboard is starting. The reset command takes the same lock when no dashboard runs, and otherwise writes beside the running one through the per-write lock.

To roll back, install the previous version. If it refuses to start because the data is newer, either install the newer version again, or stop Remote Connect and restore the backup made before the upgrade (copy the files from the backup folder over the settings folder, or the backup over `auth.json`), then start the older version. Changes made since that backup are lost.

## Tests

Run `node --test apps/dashboard/server/*.test.ts` from the root. The tests use temporary data and simulated hosts, and cover sign-in and account recovery (with a simulated identity provider), access modes and permissions, invitations, the activity journal and history, the device relay and stream viewer, power, Wake-on-LAN, the owner terminal and its re-verification, transfer, native touch, shortcuts, viewer preference backup and the release check. Single files work too, for example `node --test apps/dashboard/server/terminal.test.ts`.

`apps/dashboard/tests/*.mjs` are Playwright scripts and benchmarks (`access-ui`, `connect-ui`, `history-ui`, `power-ui`, `terminal-ui`, `transfer-ui`, `desktop-flow`, `viewer`, `engine-bench`, `relay-bench`). They drive a running dashboard, and some need a built engine or a paired host, so they are run by hand and not by CI. `desktop-flow` drove the old webview window and stops at once until it has a native driver.

Rust unit tests in `apps/desktop/src` cover version parsing, release filtering, signed release metadata, permissions, settings, the emergency lock, power, transfer, Wake-on-LAN and the terminal. `apps/desktop/tests/update-verification/run.mjs` exercises update verification against fixtures. `cargo test -- --ignored` adds a test that reads a public repository's releases over the network. It uses `tauri-apps/tauri` unless `REMOTE_UPDATE_TEST_REPO` is set.

## Continuous integration

The project uses two long-lived branches, `dev` for Dev pre-releases and `main` for Stable releases. `remote` and `remote-engine` use the same names. Both repositories run CI on pushes to those branches and on every pull request. Dependabot opens its weekly pull requests against `dev`. The active [Remote branch ruleset](https://github.com/useremote/remote/rules/29840106) blocks deletion and force pushes on `main` and `dev`.

`.github/workflows/ci.yml`:

| Job | Runner | Steps |
| --- | --- | --- |
| Dashboard | Ubuntu | `npm ci`, `npm run check`, `node --test apps/dashboard/server/*.test.ts`, `npm run build` |
| Desktop apps | Windows | `npm ci`, tests for both native views, `cargo check --locked` and `cargo test --locked` for each app, Server CLI tests |
| Engine submodule | Ubuntu | Recursive checkout, no missing or modified submodule, the pinned commit is in the history of `remote-engine` `main` for Stable, or `main` or `dev` for other targets |

`remote-engine` is public, so the submodule needs no token.

`.github/workflows/release.yml` is manual and releases one app: choose the branch and `connect` or `server`. It builds that app's installer on Windows Server 2022 with Visual Studio 2022 and CMake, with the engine from the pinned submodule. The signing job uses independent Stable and pre-release keys in protected environments. On public repositories it verifies build provenance before signing. A successful signed build prepares a draft for manual publication, whose only file is the installer, and puts the signed record for the update check on the `updates` branch. Publish right after merging to `main`, since the README links the new version. See [release signing](security.md#release-signing).

`.github/workflows/latest-release.yml` keeps Remote Connect's newest Stable release marked as the latest, which the dashboard's download link opens.

The two engine update workflows are described in [engine.md](engine.md#update-pipeline).

### Security scans

The repository workflow records GitHub settings for CodeQL default setup, secret scanning with push protection and Dependabot alerts and security updates. [Repository workflow](../.github/workflows/security.yml)

| Where | Scan | Notes |
| --- | --- | --- |
| `remote`, `security.yml` | `npm audit --omit=dev --audit-level=high` | Fails on high or critical advisories in production dependencies, which are what the dashboard server and the bundled pages run. A second, non-blocking run covers build tools too |
| `remote`, `security.yml` | `cargo audit` on both apps' and the helper's `Cargo.lock` | Fails on known vulnerabilities. Warnings such as unmaintained crates are listed only. The binary is downloaded from the RustSec release and checked against a pinned SHA-256 |
| both, `security.yml` | `gitleaks git` over the full history | The CLI from the gitleaks release, checked against a pinned SHA-256 and the release checksum file. `gitleaks-action` is not used because it needs a license for organizations. Reviewed false positives are allowed in `.github/gitleaks.toml` |
| both, repository settings | CodeQL default setup | A CodeQL job in a workflow is refused while it is on, so neither `security.yml` has one |
| both, `dependabot.yml` | Weekly updates | npm and cargo (`remote` only), GitHub Actions and submodules, targeting `dev` |

The scans also run every Monday. To run them locally, use `npm audit`, `cargo audit --file apps/desktop/Cargo.lock` and `gitleaks git --config .github/gitleaks.toml .`.
## Conventions

UI follows the Kumo design system with real `@cloudflare/kumo` components. Theme tokens live in `packages/ui/theme.css`. UI copy avoids dot separators, bullets and dashes as text separators. Never commit settings, credentials, `.data/` or tunnel configuration.
