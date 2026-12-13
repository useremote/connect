# Remote host app

The Windows app that runs on a host: start its services and pair it with the Remote dashboard. It follows the App page of the Remote Figma file.

It is a Tauri app. The Rust side in `src/` owns state and commands. The window contents in `ui/` use Kumo components, built the same way as the dashboard. The window has no system title bar. The app header drags the window and holds the minimize, maximize and close buttons.

Nothing is wired to real services yet. The service list is empty, Start and Stop only switch state, and Pair returns an error from Rust.

## Build

Requires Node.js, Visual Studio Build Tools (C++ workload) and the WebView2 runtime. `rust-toolchain.toml` selects the MSVC Rust toolchain, which rustup installs on first use.

```sh
cd ui
npm install
npm run build      # writes ui/dist, which the binary embeds
cd ..
cargo build        # target/debug/remote-host.exe
```

Rebuild `ui/` before `cargo build` whenever the window contents change.

## Device name and icon

The page header shows this computer's Windows name and an icon (Laptop when a battery is present, otherwise Desktop). Edit device changes both and saves them to `%APPDATA%\dev.remote.host\device.json`. `synced` stays false until pairing exists and sends them to the dashboard. Restore puts the Windows name back.

## Updates

The app checks the GitHub releases of `matthmir/remote` (override with `REMOTE_UPDATE_REPO`) every 30 minutes and compares them with `version` in `tauri.conf.json`. The repository is private, so set `REMOTE_UPDATE_TOKEN` to a token that can read its releases; otherwise the button shows a warning that says the repository is private. While a newer release exists, an update button sits right of the pairing status. It shows every release since this version with its notes. Updating asks first when services are running, because they reset; otherwise it goes straight ahead. Installing isn't wired up yet, so `install_update` returns an error that says so.

`cargo test` covers version parsing and release filtering. `cargo test -- --ignored` also reads a public repository's releases over the network.

The window shares its theme, release notes parser and list animations with the dashboard through `../shared/`.
