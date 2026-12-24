# Development

## Prerequisites

- Windows with Visual Studio Build Tools (C++ workload, which includes CMake).
- rustup. `rust-toolchain.toml` pins the MSVC toolchain `stable-x86_64-pc-windows-msvc`, which rustup installs on first use.
- Node 26, for the build and release scripts. The app has no JavaScript.
- Git with submodule support.

## Checkout

```sh
git clone --recurse-submodules https://github.com/useremote/connect.git
cd connect
npm ci
```

Use `git submodule update --init --recursive` if the clone was not recursive. The app's tests read files of the engine, and the build compiles it.

## Commands

Run from the repository root.

| Command | What it does |
| --- | --- |
| `npm run build` | Builds the engine, the helper and the app: `target/release/remote-host.exe` with `remote-engine.exe` beside it |
| `npm run build -- --installer` | Builds the per-user Windows installer, see [Windows installer](#windows-installer) |
| `npm run check` | Type-checks the scripts and the helper's test peer |
| `cargo check --locked` | Checks the app. It doesn't need the engine built |
| `cargo test --locked` | The app's tests. See [Tests](#tests) for the others |

To try a build, run a [Remote Server](https://github.com/useremote/server), start `target/release/remote-host.exe` and select Start. In the dashboard, choose Add device and copy the pairing code, then select Pair in the app and paste it. The build also copies the engine beside a debug build, if `target/debug/remote-host.exe` exists.

The window is native: `view/` holds its pages and behavior over `crates/remote-ui` and the Kumo port in `kumo/`. `cargo test` in `view/` runs it with fixed answers, and its parity test draws each scenario to PNG files when `REMOTE_PARITY_OUT` names a folder.

### Windows installer

`npm run build -- --installer` builds the engine the same way (refusing an `engine/` checkout that differs from the pin, see [engine.md](engine.md#updating-the-engine)), writes the pinned engine commit to `target/installer/ENGINE_COMMIT.txt`, and runs the Tauri CLI (`@tauri-apps/cli`) to produce a per-user NSIS installer:

```text
target/release/bundle/nsis/Connect-Setup-<version>-x64.exe
```

The version comes from `tauri.conf.json`. The settings are in `bundle` there. `tauri.installer.conf.json` adds the bundled files, `remote-engine.exe`, `ENGINE_COMMIT.txt` and the Virtual Display Driver files under `vdd\`, and is only used by this command, so `cargo check` does not need the engine built. `installer-hooks.nsh` holds the NSIS hooks: the level page's result and the driver's removal on uninstall. Steps that need an administrator run `installer-vdd.ps1` and `installer-level.ps1`, compiled into the app; the installer starts the app with `--as-admin` for them. `cargo test` checks the script's pinned SHA-256 hashes against the bundled driver files. Installer switches: `/S` is silent (no level page, so Control or the level already saved). `/NOVDD` is accepted and does nothing, since the installer no longer installs the driver.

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

Stable builds display **Remote Connect** and Dev builds **Remote Connect (Dev)**, in the window, shortcuts and Add or Remove Programs. Installing one channel replaces the other. The channels share the identifier `dev.remote.host`, one settings folder in `%APPDATA%`, one Credential Manager entry, one startup entry and one running copy (a second launch shows and focuses the first). Switching channels keeps accounts, pairing, the device credential, settings, permissions and history. Nothing is paired again.

| Channel | Branch | Releases | Takes |
| --- | --- | --- | --- |
| Stable | `main` | `vX.Y.Z` | stable |
| Dev | `dev` | `vX.Y.Z-dev.N`, a GitHub pre-release | dev and stable |

The version is in `tauri.conf.json` and `Cargo.toml`. Raise it in the README's download link too; a test compares them. The bridge protocol (`BRIDGE_PROTOCOL` in `src/bridge.rs`) decides which versions of Remote Connect and Remote Server work together, and Remote Connect skips releases its server can't serve.

The newest version among the channels a person follows wins. The channel is a setting in the app's Updates section, saved in `settings.json` and defaulting to the build's own channel, or stable. Existing saved Beta and Experimental preferences are read as Dev. Choosing a less stable channel is a widening change, so it waits until no dashboard link is up, like other permissions.

Each build is stamped with what it was made as. `release.yml` derives it from the branch: `main` for Stable, `dev` for Dev (`X.Y.Z-dev.<run number>`), and other branches for Development, which is never offered updates. A local build on the `dev` branch is a Dev build numbered by its commits (`X.Y.Z-dev.<commit count>`, `scripts/local-stamp.mjs`), and on any other branch a development build. To stamp it yourself: `npm run build -- --installer --channel-stamp dev --prerelease 3`. The signed release manifest records the channel, and the app refuses a manifest whose channel disagrees with its version's suffix or with GitHub's pre-release flag, so a signed dev can't be passed off as stable.

**Version order.** Versions are `X.Y.Z` with an optional `-dev.N`, with no leading zeros, and the app refuses any other form. They compare as semantic versions: the numbers first, then a pre-release sorts before the release with the same numbers, and `N` compares as a number (`dev.10` is newer than `dev.9`). Bump `X.Y.Z` on `dev` when work on its next release starts, so subsequent Dev builds sort above it. Each check reads at most the five newest releases of the followed channels.

Switching to a more stable channel never downgrades on its own. The current build stays until that channel has a newer version. Until then the app offers "Install <version> from <channel>", only when that release's manifest says it reads this computer's data (`dataSchema`).

### Data versions and rollback

The app writes `data-version.json` (data schema N, `src/datadir.rs`) to its settings folder. At startup, a build that finds newer data refuses to start and says why, so an older build never rewrites data it doesn't understand. A build that finds older data copies its settings and opt-in files to `backups\<schema>-<time>\` before migrating them, and keeps the newest five backups. They stay inside the settings folder: the app refuses to back up (and so to migrate) when the folder, `backups\` or the new backup is a link or junction, copies only plain files, and leaves the obsolete key out of `connection.json`.

To roll back, install the previous version. If it refuses to start because the data is newer, either install the newer version again, or stop Remote Connect, copy the files from the backup made before the upgrade over the settings folder, then start the older version. Changes made since that backup are lost.

## Tests

| Command | Covers |
| --- | --- |
| `cargo test --locked` | The app: versions, permissions, settings, the emergency lock, pairing, power, transfer, Wake-on-LAN, the terminal and `protocol/` |
| `cargo test --locked` in `view/`, `crates/remote-ui/` and `kumo/` | The window and its components, drawn headlessly |
| `cargo test --locked` in `crates/update/` | The updater |
| `node tests/update-verification/run.mjs` | The updater and `src/updates.rs` against a fake GitHub: good, altered, stripped and misplaced releases |
| `cargo test --locked` in `helper/` and `node --test helper/uac-channel.test.mts` | The permission prompt helper. See [uac-internals.md](uac-internals.md#tests) |
| `node --test "scripts/*.test.mjs"` | The release scripts, and that the README links the current version |

`cargo test -- --ignored` adds a test that reads a public repository's releases over the network. It uses `tauri-apps/tauri` unless `REMOTE_UPDATE_TEST_REPO` is set.

Tests that need both apps running live in [useremote/server](https://github.com/useremote/server) and take this checkout from `REMOTE_CONNECT_DIR`.

## Continuous integration

There are two long-lived branches, `dev` for Dev pre-releases and `main` for Stable releases. The engine repository uses the same names. CI runs on pushes to those branches and on every pull request.

`.github/workflows/ci.yml`:

| Job | Runner | Steps |
| --- | --- | --- |
| Remote Connect | Windows | The type check and every test above except the helper's |
| Windows UAC helper service | Windows | The helper's tests, then the real service, installed and removed on the throwaway runner |
| Installer | Windows | Builds the installer, then installs, starts, upgrades and uninstalls it silently |
| Folders shared with Remote Server | Ubuntu | Warns when `kumo/`, `crates/` or `protocol/` differ from useremote/server |
| Engine submodule | Ubuntu | Recursive checkout, no missing or modified submodule, and the pinned commit is on an [engine branch this target may use](engine.md#updating-the-engine) |

`.github/workflows/release.yml` is manual and releases the branch it is started on. It stops if the shared folders differ from Remote Server's branch of the same name. It builds the installer on Windows Server 2022 with the engine from the pinned submodule. The signing job uses independent Stable and pre-release keys in protected environments, and on public repositories it verifies build provenance before signing. A successful signed build prepares a draft for manual publication, whose only file is the installer, and puts the signed record for the update check on the `updates` branch. Publish right after merging to `main`, since the README links the new version. See [release signing](security.md#release-signing).

The two engine workflows are described in [engine.md](engine.md#update-pipeline).

`.github/workflows/security.yml` also runs every Monday:

| Scan | Notes |
| --- | --- |
| `cargo audit` on the app's and the helper's `Cargo.lock` | Fails on known vulnerabilities. Warnings such as unmaintained crates are listed only |
| `npm audit` | Fails on high or critical advisories in production dependencies, of which there are none. Build tools are listed only |
| `gitleaks git` over the full history | Reviewed false positives are allowed in `.github/gitleaks.toml` |

CodeQL default setup, secret scanning with push protection, Dependabot alerts and security updates are repository settings. CodeQL refuses a workflow job while its default setup is on, so there is none.

## Conventions

The window follows the Kumo design system through the Rust port in `kumo/`. UI copy avoids dot separators, bullets and dashes as text separators. Never commit settings or credentials.
