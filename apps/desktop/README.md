# Host app

The Windows app that runs on a host computer. It shows the state of the host's services and is meant to pair the host with the dashboard.

It is a Tauri 2 app. The Rust side in `src/main.rs` owns state and commands (`status`, `start`, `stop`, `pair`, `unpair`, `forget_pairing`, `edit_device`, `set_dashboard`, `set_startup`, `export_diagnostics`, `disconnect`, `reconnect`, `lock`, `unlock`, `save_settings`, `set_power_permission`, `transfer_status`, `set_transfer_policy`, `cancel_transfer`, `send_file`, `quit_app`, `check_update`, `install_update`, `open_release`). The window contents in `ui/` use Kumo components and are built like the dashboard. The window has no system title bar: the app header drags the window and holds the minimize, maximize and close buttons. Theme, release notes parsing and list motion come from [`packages/ui`](../../packages/ui) and [`packages/shared`](../../packages/shared).

For build commands see [development](../../docs/development.md), for settings [configuration](../../docs/configuration.md), and for the capability and CSP setup [security](../../docs/security.md#host-app).

## Current behavior

The window has six sections: Dashboard, Access, Health, This computer, Privacy and Updates. Remote also has a notification area icon whose tooltip and menu show what it is doing, with Open Remote, Disconnect now or Reconnect, Emergency lock and Quit Remote. Only one copy runs; a second launch shows the first one's window.

- Dashboard: Set up stores the dashboard address from the setup string that Add device in the dashboard offers, after you confirm it. Change is available only while unpaired, and `REMOTE_ORIGIN` fixes the address for a session. A dropped connection comes back on its own.
- Pair shows a one-time code to enter in Add device in the dashboard. Pairing stores this computer's own credential in Windows Credential Manager (`src/credstore.rs`). Unpair removes the pairing while connected. Removing the device in the dashboard deletes it too.
- Start connects this computer to the dashboard, and Stop disconnects and ends any stream. The engine, `remote-engine.exe` beside the app, runs only while someone is streaming. `src/bridge.rs` relays its frames and the viewer's allowed input.
- The page header shows this computer's Windows name and an icon, a laptop when a battery is present and a desktop otherwise. Edit device changes both. Restore puts the Windows name back.
- Access has Disconnect now, the emergency lock, Start automatically and viewer notifications. See [host controls](../../docs/security.md#host-controls).
- Health shows the connection, engine state and version, system uptime, CPU and memory load, and the active viewer. `src/platform.rs` reads the load and the display list from Windows.
- This computer has Start with Windows, which writes the per-user Run registry key, Start in the notification area, Keep running when closed, Export, which saves a diagnostics report with scalar fields and settings only (it never holds identities, codes or credentials), and Quit.
- Privacy limits what any viewer may do here (keyboard and mouse, administrator windows, displays, sound) and whether health reports share system details. The active viewer's resulting permissions show under Health.
- Updates shows the installed Remote and engine versions, the last check and the result. It checks on its own every 30 minutes and on request. A release is listed only when its signed manifest and file checksums verify against the built-in signing key (`src/updates.rs`). Without a key nothing is listed and the section says so. When a release is listed, View notes shows every release since this version, and Update downloads the verified installer, runs it and closes the app. Installing is refused during a stream.
- Build a runnable copy with `npm run host` from the repository root.

## Layout

```text
src/main.rs         commands, device storage, dashboard setup, update check, tests
src/bridge.rs       dashboard connection, pairing, engine relay
src/credstore.rs    device credential storage
src/platform.rs     uptime, load, displays and Windows startup
src/policy.rs       viewer permissions: dashboard grant narrowed by this computer
src/power.rs        restart, sleep and shut down: local opt-in, replay and lock checks
src/transfer.rs     clipboard and file transfer: local opt-in, limits, file dialogs
src/settings.rs     settings.json and the fail-closed emergency lock
src/tray.rs         notification area icon, Windows notifications, single instance
src/updates.rs      signed release verification and installer download
ui/                 window UI: build.mjs, src/
capabilities/       Tauri permissions for the main window
tauri.conf.json     window, CSP and version
rust-toolchain.toml pinned MSVC toolchain
```

`cargo test` covers version parsing, release filtering, signed release metadata, permissions, the lock, settings, the Run value and holding the dashboard link. None of them touch the real Run key or settings folder. The binary embeds `ui/dist`, so build the UI before compiling.
