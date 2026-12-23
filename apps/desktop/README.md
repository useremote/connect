# Host app

The Windows app that runs on a host computer. It pairs the host with the dashboard, starts the headless engine for each authorized stream, enforces the host's own limits on every viewer request and keeps itself up to date from signed releases.

It is a native Rust app with no webview. `src/main.rs` owns state and commands (`status`, `start`, `stop`, `pair`, `unpair`, `edit_device`, `set_dashboard`, `set_startup`, `export_diagnostics`, `disconnect`, `reconnect`, `lock`, `unlock`, `save_settings`, `set_power_permission`, `set_terminal_permission`, `end_terminal`, `transfer_status`, `set_transfer_policy`, `cancel_transfer`, `send_file`, `quit_app`, `check_update`, `install_update`, `open_release`, `take_pair_link`, `set_level`, `run_checks`, `apply_fix`). The window is drawn natively: `view/` builds it from the Kumo Rust port (`kumo/`) and the shared Remote widgets (`packages/remote-ui`), and `src/shell.rs` shows it in one winit window and runs each command on a thread of its own. The window has no system title bar: the app header drags the window and holds the minimize, maximize and close buttons. `view/tests/parity.rs` renders each screen headlessly and can compare it with reference images.

For build commands see [development](../../docs/development.md), for settings [configuration](../../docs/configuration.md), and for the host's protections [security](../../docs/security.md#host-app).

## Current behavior

Dev builds are named **Remote Host (Dev)**. The main window and Settings each have a minimum size of 560 by 420. First launch opens a setup walkthrough for permissions, the optional virtual display driver and pairing. To run it again, open **Settings > Setup walkthrough > Open setup**.

Home shows who is connected, the connection with the maximum access, this computer's load and the latest diagnostics result. The button at the top right is **Pair**, **Start**, **Stop** or **Reconnect**, whichever applies. **Diagnostics** and Settings are their own pages; the gear opens Settings. Streams and Files work while Settings is visible. Return to Home or hide the window to accept new terminal or power requests.

- The notification area menu has **Start** or **Stop** and **Force Quit**. Clicking the icon opens the window. Lock and unlock from the window, or lock with the keyboard shortcut. Lock and unlock events appear in dashboard History after the host reports them.
- On Control and View Only streams, the host protects Remote Host windows, including Settings. The stream shows **Hidden during stream** over their captured areas.

- Pairing takes the code from the dashboard's Add device: select **Pair** and paste it, or choose **Pair on this device** there, which opens a `remote-host://pair?k=` link in the running app (`src/deeplink.rs`, forwarded by `src/tray.rs`). Rust reads the code (`src/pairing_code.rs`) and asks "Pair with <host>?" before anything is sent (`src/dashboard.rs`). The code carries the dashboard's address, a one-time secret and, for a dashboard on this network with its own certificate, that certificate's key. The app proves it holds the secret without sending it, checks the dashboard's proof, and pins the key (`bridge::redeem`, `src/tls.rs`). A link naming another key for a dashboard this computer has pinned is refused. The address can change only while unpaired, and `REMOTE_ORIGIN` fixes it for a session. Unpairing, or removal in the dashboard, forgets the pin. A dropped connection comes back on its own.
- **Ask me before each connection** (Settings, Access): each stream waits for Allow in a prompt here, with clipboard and administrator input left off unless chosen, and is refused after 60 seconds (`src/consent.rs`). The dashboard can't turn it off. A computer paired for a limited time always asks. The tray menu shows whether it asks.
- **Maximum access** on Home shows the computer's level, View only, Control or Administrative, and changes it after a confirmation. The level is the lower of `%ProgramData%\Remote\host-policy.json` and this user's `host-level.json` (`src/level.rs`). It caps viewer permissions, the terminal, power actions and file writes. Lowering applies at once, ends sessions that need more and offers to remove the virtual display driver; when the machine file says more, it also asks a Windows administrator to lock it there, and shows "Lowered, but not locked" until that happens. Raising asks for an administrator through the elevated `installer-level.ps1` step only when the machine file doesn't allow it, and applies after a restart. The installer asks too and leaves its choice in `host-level.pending`, which the app applies as the signed-in user, asking before a raise. See [security](../../docs/security.md). After updating from a version without levels, a one-time notice says what the level turned off and offers Allow administrative control.
- **Answer Windows permission prompts remotely** (Settings, at the Administrative level) installs the helper in `helper/` through the same elevated script, and passes its sealed records on to the dashboard (`src/uac.rs`). It is off by default, needs nobody connected, and goes when the level drops or Remote Host is uninstalled. See [remote permission prompts](../../docs/uac.md).
- **Diagnostics** runs checks on the dashboard connection, pairing, engine, display driver, lock and updates, and Fix issues applies the safe repairs (`src/checks.rs`). Clearing a stale pairing and unlocking ask first, and Fix issues never undoes Disconnect.
- Pair shows a one-time code that lasts five minutes. Enter it in Add device or choose **Pair on this device** to confirm it in the browser. Pairing stores a device credential in Windows Credential Manager (`src/credstore.rs`). Unpair removes local access immediately and queues a notice for the dashboard that issued the pairing. The queue survives restarts and keeps a revocation-only key in Credential Manager until the dashboard confirms.
- Start accepts viewers. Stop ends streaming and keeps the dashboard link; it asks first while someone is connected. The engine, `remote-engine.exe` beside the app, runs only while someone is streaming. `src/bridge.rs` relays its frames and the viewer's allowed input.
- The page header shows this computer's Windows name and an icon, a laptop when a battery is present and a desktop otherwise. Edit device changes both and syncs them with the dashboard in either direction. Restore puts the Windows name back.
- Access has Disconnect and the emergency lock. Settings includes the appearance (System, Light or Dark), automatic hosting, viewer notifications and an optional emergency lock shortcut. See [host controls](../../docs/security.md#host-controls).
- Home lists everyone connected below the computer's name, whether each controls or watches, and any open terminal, with Disconnect and End terminal. Below that are the connection, the engine state, CPU, memory and disk. `src/platform.rs` reads the load and the display list from Windows.
- This computer has Start with Windows, which writes the per-user Run registry key, Start in the notification area, Keep running when closed and Export, which saves a diagnostics report with scalar fields and settings only (it never holds identities, codes or credentials).
- Viewer permissions limit what any viewer may do here (keyboard and mouse, administrator windows, displays, sound) and whether health reports share system details. The active viewer's resulting permissions show under Health.
- Wake on LAN has "Let this computer wake others on its network", on by default and editable while disconnected from the dashboard. With it on, the dashboard owner can ask this computer to send a Wake-on-LAN magic packet to another of their computers on the same network (`src/wake.rs` checks the request and sends only to its own subnet). The section also lists this computer's network adapters, whether Windows allows Wake on Magic Packet on each, and Fast Startup, so you can tell whether this computer can be woken. Waking also needs Wake on LAN in the BIOS or UEFI settings. In the dashboard, Wake in an offline device's menu says which computer sent the packet; the device showing as online is the only confirmation that it woke.
- Remote terminal lets authorized accounts open one PowerShell terminal. The terminal runs as the Windows user running Remote Host. End it from the app. See [host controls](../../docs/security.md#host-controls).
- File access lets authorized accounts browse the Windows user's folders without starting a stream. The host has separate switches for reading and for adding or changing files.
- Updates shows the installed Remote Host and engine versions, the last check and the result. It checks on its own every 30 minutes and on request. A release is listed only when its signed manifest and file checksums verify against the built-in signing key (`src/updates.rs`). Without a key nothing is listed and the section says so. When a release is listed, View notes shows every release since this version, and Update downloads the verified installer, runs it and closes the app. Installing is refused during a stream.
- Native touch: when the engine and Remote Host support it, the health report says so and the dashboard may send a viewer's fingers as touch input. Otherwise viewers keep mouse emulation. The viewer's input still goes through the same permission checks.
- Engine statistics: with Share system details on, the host answers the dashboard's statistics requests from the engine (`stats`, at most twice a second).
- Build a runnable copy with `npm run host` from the repository root.

## Layout

```text
src/main.rs         commands, device storage, dashboard setup, update check, tests
src/bridge.rs       dashboard connection, pairing, engine relay
src/tls.rs          TLS: platform verifier, certificate pins and the enroll MACs
src/pairing_code.rs pairing codes from Add device: strict parsing
src/deeplink.rs     remote-host://pair links: strict parsing
src/dashboard.rs    dashboard address and the "Pair with <host>?" confirmation
src/consent.rs      Ask me before each connection
src/level.rs        capability level: the machine file and this user's narrowing
src/checks.rs       the Diagnostics page's tests and repairs
src/elevation.rs    administrator steps: the UAC prompt and the fixed list it may run
src/credstore.rs    device credential storage
src/platform.rs     uptime, load, displays and Windows startup
src/policy.rs       viewer permissions: dashboard grant narrowed by this computer
src/power.rs        restart, sleep and shut down: local opt-in, replay and lock checks
src/wake.rs         Wake-on-LAN: adapter details for the dashboard, magic packets for others
src/terminal.rs     PowerShell terminal: local opt-in, limits, ConPTY shell in a job object (direct children only)
src/transfer.rs     clipboard and stream file transfer: opt-ins, limits and file dialogs
src/files.rs        file manager: user folders and checked file operations
src/lock_events.rs  emergency lock event queue
src/settings.rs     settings.json and the fail-closed emergency lock
src/shell.rs        the window, the lock shortcut and the commands the window calls
src/rt.rs           the async runtime
src/tray.rs         notification area icon, Windows notifications, single instance
src/updates.rs      signed release verification and installer download
src/virtual_display.rs  display layout, virtual outputs, modes and host permission
installer-hooks.nsh NSIS hooks: the level page's result, uninstall cleanup and driver removal
installer-vdd.ps1   the driver step's script (compiled into the app)
installer-level.ps1 the elevated level step's script (compiled into the app)
view/               the window: Kumo views over the commands, with headless parity tests
build.rs            version and app id from tauri.conf.json, icon and manifest (app.rc, app.manifest)
tauri.conf.json     version, app id and installer settings, read by build.rs and the installer bundler
rust-toolchain.toml pinned MSVC toolchain
```

`cargo test` covers version parsing, release filtering, signed release metadata, permissions, the lock, settings, the Run value, holding the dashboard link, pinned pairing against an in-process self-signed dashboard, link parsing, level clamping and the terminal's opt-in, request checks, limits and relay (with a fake shell; one test runs `echo` in a real pseudoconsole). None of them touch the real Run key or settings folder. `cargo test` in `view/` covers the window: release notes parsing and the parity renders.
