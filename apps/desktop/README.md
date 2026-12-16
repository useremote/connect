# Host app

The Windows app that runs on a host computer. It pairs the host with the dashboard, starts the headless engine for each authorized stream, enforces the host's own limits on every viewer request and keeps itself up to date from signed releases.

It is a Tauri 2 app. The Rust side in `src/main.rs` owns state and commands (`status`, `start`, `stop`, `pair`, `unpair`, `forget_pairing`, `edit_device`, `set_dashboard`, `set_startup`, `export_diagnostics`, `disconnect`, `reconnect`, `lock`, `unlock`, `save_settings`, `set_power_permission`, `set_terminal_permission`, `end_terminal`, `transfer_status`, `set_transfer_policy`, `cancel_transfer`, `send_file`, `quit_app`, `check_update`, `install_update`, `open_release`). The window contents in `ui/` use Kumo components and are built like the dashboard. The window has no system title bar: the app header drags the window and holds the minimize, maximize and close buttons. Theme, release notes parsing and list motion come from [`packages/ui`](../../packages/ui) and [`packages/shared`](../../packages/shared).

For build commands see [development](../../docs/development.md), for settings [configuration](../../docs/configuration.md), and for the capability and CSP setup [security](../../docs/security.md#host-app).

## Current behavior

The main window shows Health, Pair, Access and Updates. The gear beside Start opens Settings. Disconnect under Access to edit settings without unpairing. Close Settings to allow new streams, terminals and power requests. Remote also has a notification area icon whose tooltip and menu show what it is doing, with Open Remote, Disconnect now or Reconnect, End terminal (while one is open) and Emergency lock. Only one copy runs; a second launch shows the first one's window.

- Pair needs only a code. With a dashboard saved from before or found on the local network, the app shows its code to enter in Add device. Otherwise "Enter a code from the dashboard" takes the code Add device shows, such as `remote.example.com/K7QM2-XPA4R`, and asks you to confirm the address it carries (src/dashboard.rs). It can change only while unpaired, and `REMOTE_ORIGIN` fixes the address for a session. A dropped connection comes back on its own.
- Pair shows a one-time code to enter in Add device in the dashboard. Pairing stores this computer's own credential in Windows Credential Manager (`src/credstore.rs`). Unpair removes the pairing while connected. Removing the device in the dashboard deletes it too.
- Start accepts viewers. Stop ends streaming and keeps the dashboard link. The engine, `remote-engine.exe` beside the app, runs only while someone is streaming. `src/bridge.rs` relays its frames and the viewer's allowed input.
- The page header shows this computer's Windows name and an icon, a laptop when a battery is present and a desktop otherwise. Edit device changes both and syncs them with the dashboard in either direction. Restore puts the Windows name back.
- Access has Disconnect and the emergency lock. Settings includes automatic hosting, viewer notifications and an optional emergency lock shortcut. See [host controls](../../docs/security.md#host-controls).
- Health shows the connection, engine state and active viewer. `src/platform.rs` reads the load and the display list from Windows.
- This computer has Start with Windows, which writes the per-user Run registry key, Start in the notification area, Keep running when closed and Export, which saves a diagnostics report with scalar fields and settings only (it never holds identities, codes or credentials).
- Privacy limits what any viewer may do here (keyboard and mouse, administrator windows, displays, sound) and whether health reports share system details. The active viewer's resulting permissions show under Health.
- Wake on LAN has "Let this computer wake others on its network", on by default and editable while disconnected from the dashboard. With it on, the dashboard owner can ask this computer to send a Wake-on-LAN magic packet to another of their computers on the same network (`src/wake.rs` checks the request and sends only to its own subnet). The section also lists this computer's network adapters, whether Windows allows Wake on Magic Packet on each, and Fast Startup, so you can tell whether this computer can be woken. Waking also needs Wake on LAN in the BIOS or UEFI settings. In the dashboard, Wake in an offline device's menu says which computer sent the packet; the device showing as online is the only confirmation that it woke.
- Remote terminal has "Allow the dashboard owner to open a terminal", on by default and editable while disconnected from the dashboard. With it on, the dashboard owner can open one PowerShell terminal here, as this Windows account, started without administrator rights, in a Windows pseudoconsole (`src/terminal.rs`). That lets the owner run anything this account can, including changing Remote's own settings (so the rule that permissions can only be widened while disconnected no longer holds against them), and on an administrator account it includes administrator rights: User Account Control is not a security boundary. The shell runs in a job object, which ends the processes it starts directly when the terminal ends; programs started through Windows itself (scheduled tasks, WMI, COM) are outside it. Opening one shows a Windows notification, a banner at the top of the window and a row in this section, each with End terminal, and the notification area icon says who has it open. Turning the switch off, the emergency lock, Disconnect now, 15 minutes without input or 4 hours end it. Remote refuses the terminal while it runs as administrator. Nothing typed or shown is kept. See [host controls](../../docs/security.md#host-controls).
- Updates shows the installed Remote and engine versions, the last check and the result. It checks on its own every 30 minutes and on request. A release is listed only when its signed manifest and file checksums verify against the built-in signing key (`src/updates.rs`). Without a key nothing is listed and the section says so. When a release is listed, View notes shows every release since this version, and Update downloads the verified installer, runs it and closes the app. Installing is refused during a stream.
- Native touch: when the engine and Remote support it, the health report says so and the dashboard may send a viewer's fingers as touch input. Otherwise viewers keep mouse emulation. The viewer's input still goes through the same permission checks.
- Engine statistics: with Share system details on, the host answers the dashboard's statistics requests from the engine (`stats`, at most twice a second).
- Build a runnable copy with `npm run host` from the repository root.

## Layout

```text
src/main.rs         commands, device storage, dashboard setup, update check, tests
src/bridge.rs       dashboard connection, pairing, engine relay
src/credstore.rs    device credential storage
src/platform.rs     uptime, load, displays and Windows startup
src/policy.rs       viewer permissions: dashboard grant narrowed by this computer
src/power.rs        restart, sleep and shut down: local opt-in, replay and lock checks
src/wake.rs         Wake-on-LAN: adapter details for the dashboard, magic packets for others
src/terminal.rs     the owner's terminal: local opt-in, limits, ConPTY shell in a job object (direct children only)
src/transfer.rs     clipboard and file transfer: local opt-in, limits, file dialogs
src/settings.rs     settings.json and the fail-closed emergency lock
src/tray.rs         notification area icon, Windows notifications, single instance
src/updates.rs      signed release verification and installer download
src/virtual_display.rs  virtual display: detection, on and off, the dashboard opt-in
installer-hooks.nsh NSIS hooks: uninstall cleanup, the elevated Virtual Display Driver step
installer-vdd.ps1   the driver step's script (installer-vdd.nsh is generated from it)
ui/                 window UI: build.mjs, src/
capabilities/       Tauri permissions for the main window
tauri.conf.json     window, CSP and version
rust-toolchain.toml pinned MSVC toolchain
```

`cargo test` covers version parsing, release filtering, signed release metadata, permissions, the lock, settings, the Run value, holding the dashboard link and the terminal's opt-in, request checks, limits and relay (with a fake shell; one test runs `echo` in a real pseudoconsole). None of them touch the real Run key or settings folder. The binary embeds `ui/dist`, so build the UI before compiling.
