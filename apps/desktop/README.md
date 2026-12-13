# Host app

The Windows app that runs on a host computer. It shows the state of the host's services and is meant to pair the host with the dashboard.

It is a Tauri 2 app. The Rust side in `src/main.rs` owns state and commands (`status`, `start`, `stop`, `pair`, `edit_device`, `check_update`, `install_update`, `open_release`). The window contents in `ui/` use Kumo components and are built like the dashboard. The window has no system title bar: the app header drags the window and holds the minimize, maximize and close buttons. Theme, release notes parsing and list motion come from [`packages/ui`](../../packages/ui) and [`packages/shared`](../../packages/shared).

For build commands see [development](../../docs/development.md), for settings [configuration](../../docs/configuration.md), and for the capability and CSP setup [security](../../docs/security.md#host-app).

## Current behavior

- Start connects to the dashboard, finding one on this computer or asking for its address once. Stop disconnects and ends any stream. A dropped connection comes back on its own.
- Pair shows a one-time code to enter in Add device in the dashboard. Pairing stores this computer's own credential in Windows Credential Manager (`src/credstore.rs`). Removing the device in the dashboard deletes it. The engine, `remote-engine.exe` beside the app, runs only while someone is streaming. `src/bridge.rs` relays its frames and the viewer's allowed input.
- Build a runnable copy with `npm run host` from the repository root.
- The page header shows this computer's Windows name and an icon, a laptop when a battery is present and a desktop otherwise. Edit device changes both. Restore puts the Windows name back.
- An update button appears next to the pairing status while a newer stable release exists. It lists every release since this version with its notes, and asks first when services are running. Installing returns an error that says it is not set up.

## Layout

```text
src/main.rs         commands, device storage, dashboard discovery, update check, tests
src/bridge.rs       dashboard connection, pairing, engine relay
src/credstore.rs    device credential storage
ui/                 window UI: build.mjs, src/
capabilities/       Tauri permissions for the main window
tauri.conf.json     window, CSP and version
rust-toolchain.toml pinned MSVC toolchain
```

`cargo test` covers version parsing and release filtering. The binary embeds `ui/dist`, so build the UI before compiling.
