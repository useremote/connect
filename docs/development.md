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

Use `git submodule update --init --recursive` if the clone was not recursive. The repository is private for now, so cloning needs access to it. The apps build without the engine, but CI verifies that it is initialized.

## Commands

Run from the repository root unless noted.

| Command | What it does |
| --- | --- |
| `npm ci` | Installs the workspaces `apps/dashboard`, `apps/desktop/ui` and `packages/*` |
| `npm run check` | `tsc` for the dashboard page, the dashboard server and the desktop UI |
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

To build a host you can run, use `npm run host` from the repository root. It initializes the engine submodule, builds `remote-engine.exe` with CMake into `apps/desktop/target/engine`, builds the window UI and the release app, and copies the engine beside `remote-host.exe` (and beside a debug build, if one exists). Start the dashboard with `npm run dashboard`, then open the app, select Start and paste the address and host key from Add device.

Rebuild `ui/` whenever the window contents change. A plain `cargo build` produces a debug binary at `target/debug/remote-host.exe`.

## Tests

Run `node --test apps/dashboard/server/auth.test.ts` from the root to check sign-in and account recovery with temporary data and a simulated identity provider.

Rust unit tests in `apps/desktop/src/main.rs` cover version parsing, ordering and release filtering. `cargo test -- --ignored` adds a test that reads a public repository's releases over the network. It uses `tauri-apps/tauri` unless `REMOTE_UPDATE_TEST_REPO` is set.

## Continuous integration

`.github/workflows/ci.yml` runs on every push to `main` and every pull request.

| Job | Runner | Steps |
| --- | --- | --- |
| Dashboard and desktop UI | Ubuntu | `npm ci`, `npm run check`, dashboard authentication tests, `npm run build` |
| Desktop host | Windows | `npm ci`, desktop UI build, `cargo check --locked`, `cargo test --locked` |
| Engine submodule | Ubuntu | Recursive checkout, no missing or modified submodule, pinned commit is in the history of `remote-engine` main |

`.github/workflows/release.yml` is manual. It builds `remote-host.exe` from the pinned source on Windows and uploads it with `SHA256SUMS.txt` and `ENGINE_COMMIT.txt` as a workflow artifact. It attests build provenance only when the repository is public, because attestations are not available for private repositories on the current plan. It does not publish a release and does not build the engine, because the engine is not integrated yet.

The two engine update workflows are described in [engine.md](engine.md#update-pipeline).

## Conventions

UI follows the Kumo design system with real `@cloudflare/kumo` components. Theme tokens live in `packages/ui/theme.css`. UI copy avoids dot separators, bullets and dashes as text separators. Never commit settings, credentials, `.data/` or tunnel configuration.
