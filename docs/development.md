# Development

How to build Remote Connect, run its tests and what CI checks. To send a change in, see [CONTRIBUTING.md](../CONTRIBUTING.md).

## What you need

- Windows with Visual Studio Build Tools (C++ workload, which includes CMake).
- rustup. `rust-toolchain.toml` pins the toolchain `stable-x86_64-pc-windows-msvc`, which rustup installs on first use.
- Node 26, for the build and release scripts. The app has no JavaScript.
- Git.

## Get the code

```sh
git clone --recurse-submodules https://github.com/useremote/connect.git
cd connect
npm ci
```

For a clone without submodules, run `git submodule update --init --recursive`. The build compiles the engine, and the app's tests read its files.

## Build

Run these from the repository root.

| Command | What it does |
| --- | --- |
| `npm run build` | Builds the engine, the helper and the app: `target/release/remote-host.exe`, with `remote-engine.exe` beside it |
| `npm run build -- --installer` | Builds the installer, `Remote-Connect-Setup-x64.exe`, in `target/release/bundle/nsis/` |
| `npm run check` | Type-checks the scripts and the helper's test peer |
| `cargo check --locked` | Checks the app. It doesn't need the engine built |

To try a build, run a [Remote Server](https://github.com/useremote/server), start `target/release/remote-host.exe` and [pair it](getting-started.md#pair). The build also copies the engine beside a debug build, if `target/debug/remote-host.exe` exists.

`--installer` refuses an `engine/` checkout that differs from the pin, and writes the pinned commit to `target/installer/ENGINE_COMMIT.txt`. What the installer does is in [architecture](architecture.md#installer). Never run a built installer or `helper/smoke-service.mts` on a computer someone uses.

## Test

| Command | What it covers |
| --- | --- |
| `cargo test --locked` | The app: versions, permissions, settings, the emergency lock, pairing, power, transfer, Wake on LAN, the terminal, the driver files' hashes and `protocol/` |
| `cargo test --locked` in `view/`, `crates/remote-ui/` and `kumo/` | The window and its components, drawn without a screen |
| `cargo test --locked` in `crates/update/` | The updater |
| `node tests/update-verification/run.mjs` | The updater and `src/updates.rs` against a fake GitHub: good, altered, stripped and misplaced releases |
| `cargo test --locked` in `cli/` | The `remote-connect` command, its pipe and the change to PATH |
| `cargo test --locked` in `helper/`, and `node --test helper/uac-channel.test.mts` | The permission prompt helper. See [its tests](uac-internals.md#tests) |
| `node --test "scripts/*.test.mjs"` | The release scripts, and the README's download link, and the draft job of the release workflow |

- No test touches the real startup entry or settings folder. One runs `echo` in a real pseudoconsole.
- The parity test in `view/` draws each screen to PNG files when `REMOTE_PARITY_OUT` names a folder.
- `cargo test -- --ignored` adds a test that reads a public repository's releases over the network. It uses `tauri-apps/tauri` unless `REMOTE_UPDATE_TEST_REPO` is set.
- Tests that need both apps running are in [Remote Server](https://github.com/useremote/server), and take this checkout from `REMOTE_CONNECT_DIR`.

## Continuous integration

`dev` is for Dev releases and `main` for Stable releases. The engine repository uses the same names. CI runs on pushes to both and on every pull request.

`.github/workflows/ci.yml`:

| Job | Runner | What it does |
| --- | --- | --- |
| Remote Connect | Windows | The type check and every test above except the helper's |
| Windows UAC helper service | Windows | The helper's tests, then the real service, installed and removed on the throwaway runner |
| Installer | Windows | Builds the installer, then installs, starts, upgrades and uninstalls it silently |
| Folders shared with Remote Server | Ubuntu | Warns when `kumo/`, `crates/` or `protocol/` differ from Remote Server |
| Engine submodule | Ubuntu | Checks that no submodule is missing or modified, and [the engine pin](engine.md#the-pin-check) |

`.github/workflows/security.yml`, which also runs every Monday:

| Scan | Notes |
| --- | --- |
| `cargo audit` on the `Cargo.lock` of the app, the helper and the commands | Fails on known vulnerabilities. Warnings such as unmaintained crates are only listed |
| `npm audit` | Fails on high or critical advisories in production dependencies, of which there are none. Build tools are only listed |
| `gitleaks git` over the full history | Reviewed false positives are in `.github/gitleaks.toml` |

CodeQL, secret scanning with push protection, Dependabot alerts and security updates are repository settings. CodeQL refuses a workflow job while its default setup is on, so there is none.

The release workflow is in [releases](releases.md#publish-a-release), and the two engine workflows are in [streaming engine](engine.md#how-updates-arrive).

## Conventions

The window follows the Kumo design system through the Rust port in `kumo/`. Text in the app has no dot separators, bullets or dashes between words. Never commit settings or credentials.
