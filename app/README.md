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
