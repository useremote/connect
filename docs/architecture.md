# Architecture

How Remote Connect is put together, and how it talks to the dashboard, the engine and Windows.

## Components

| Component | Path | What it does |
| --- | --- | --- |
| App | `src/` | State, commands, the link to the dashboard and every check this PC makes |
| Window | `view/` | The app's pages, drawn natively with Kumo |
| Commands | `cli/` | `remote-connect`, which asks the running app, and the installer's change to PATH |
| Permission prompt helper | `helper/` | Windows service that answers permission prompts and shows the lock screen remotely, off by default. See [permission prompt internals](uac-internals.md) |
| Streaming engine | `engine/` | `remote-engine.exe`, a fork of Moonlight Web, started for each session. See [streaming engine](engine.md) |
| Window parts | `crates/remote-ui`, `kumo/` | Kumo components in Rust, drawn with winit, softbuffer and tiny-skia, and the parts shared with Remote Server's window |
| Updater | `crates/update` | Finds, verifies and downloads signed releases |
| Protocol | `protocol/` | What this app and Remote Server must agree on, checked by the tests of both |

`crates/`, `kumo/` and `protocol/` are the same in [Remote Server](https://github.com/useremote/server). See [protocol/README.md](../protocol/README.md#changing-it).

## Data flow

```text
Window, remote-connect  ---->  App  ---- HTTPS ---->  api.github.com (updates)
                                |
                                |---- WSS ---->  Dashboard server  ---->  Browser
                                |                /api/enroll (pairing), /api/host (device credential)
                                |
                                |---- stdin, stdout ---->  remote-engine.exe (one for each session)
                                |
                                '---- named pipe ---->  Permission prompt helper (optional)
```

- **The window** is native code in the app's own process and calls its commands by name (`dispatch` in `src/main.rs`). It reads the state when the app says something changed, so nothing polls while it is hidden or idle.
- **The `remote-connect` command** (`cli/`) asks the running app over a local pipe. The app does what the window's buttons do, by the same rules (`src/commands.rs`). See [commands](commands.md).
- **The dashboard** gets one outgoing WebSocket. The server relays frames from the app to the viewer's browser, and checked input back.
- **The engine** runs only while someone is connected.

A health report goes to the dashboard every five seconds and after a change: whether people can connect, uptimes, load, the displays, the Windows edition and the app version. [System details](security.md#system-details) says what is optional.

A dropped connection comes back by itself. The installer registers `remote-host://` links, which open the running app. A second start shows the running copy's window.

## Source layout

| File | Contents |
| --- | --- |
| `src/main.rs` | Commands, device storage, dashboard setup, update check, tests |
| `src/commands.rs` | The app's end of the `remote-connect` command |
| `src/bridge.rs` | Dashboard connection, pairing, engine relay |
| `src/bridge/stream.rs` | The running session and its limits |
| `src/bridge/gate.rs` | When remote input may pass |
| `src/bridge/withhold.rs` | When the picture and sound may leave the PC |
| `src/bridge/engine.rs` | The engine process |
| `src/tls.rs` | TLS: Windows' verifier, certificate pins and the pairing proofs |
| `src/pairing_code.rs`, `src/deeplink.rs` | Strict parsing of pairing codes and links |
| `src/dashboard.rs` | Dashboard address and the "Pair with" confirmation |
| `src/credstore.rs`, `src/revocations.rs` | The device credential, and notices for removed pairings |
| `src/consent.rs` | Ask me before each connection |
| `src/level.rs`, `src/policy.rs` | Maximum access, and the dashboard's permissions narrowed by this PC |
| `src/settings.rs` | `settings.json` and whether connections are stopped |
| `src/datadir.rs` | Data versions and backups |
| `src/channel.rs`, `src/updates.rs` | Release channels, and verified updates |
| `src/checks.rs`, `src/steps.rs` | The tests and repairs of Diagnostics, and the log of what a test did |
| `src/elevation.rs` | Administrator steps and the fixed list of them |
| `src/platform.rs` | Uptime, load, displays and Start with Windows |
| `src/power.rs`, `src/awake.rs`, `src/wake.rs` | Power actions, staying awake and Wake on LAN |
| `src/terminal.rs` | The PowerShell terminal |
| `src/transfer.rs`, `src/files.rs` | Clipboard and file transfer, and the Files tab |
| `src/secure_desktop.rs`, `src/uac.rs` | Windows' own screens, and the link to the helper |
| `src/virtual_display.rs`, `src/vdd.rs` | Virtual displays and their driver |
| `src/shell.rs`, `src/tray.rs` | The window, and the notification area icon, notifications and single copy |
| `src/log.rs`, `src/redact.rs`, `src/report.rs` | A small local log and Copy report, without names, addresses and secrets |
| `src/rt.rs` | The async runtime |
| `installer.nsi`, `installer-hooks.nsh` | The installer |
| `installer-level.ps1`, `installer-vdd.ps1` | Scripts of the administrator steps, compiled into the app |
| `build.rs`, `app.rc`, `version.rc`, `app.manifest` | Version, app id, publisher, icon and Windows manifest |
| `tauri.conf.json`, `tauri.installer.conf.json` | Version, app id and installer settings |

## Shared sessions

One person controls a PC and any number of others watch the same stream. The engine encodes once, and the server copies the video to each viewer.

- **Joining.** A new viewer needs a keyframe. The server asks with `{"op":"keyframe","id"}`, and the app passes on at most one request a second.
- **Who is there.** The server sends `{"op":"participants","list"}` with each person's id, name, seat (`control` or `view`) and what they can do now (`view`, `control` or `administrative`). The window shows them, and the person at the PC can disconnect anyone with `participant-end`.
- **Touch.** When the engine and app support it, a viewer's fingers arrive as touch input. Otherwise they act as a mouse. The same permission checks apply.

The server closes the app's WebSocket with one of these codes. All of them are in `protocol/protocol.json`.

| Code | Sent to | Meaning |
| --- | --- | --- |
| 4000 | App | Another connection from the same PC replaced this one |
| 4003 | Pairing | A wrong, used, withdrawn or expired code |
| 4401 | App | The PC was removed: forget the credential |
| 4426 | Pairing | Remote Connect or the dashboard needs an update |

## Windows' own screens and local prompts

Windows shows permission prompts, the lock screen and other security screens on a desktop that Remote Connect's input can't reach. While a stream runs, the app looks at which desktop receives input, about three times a second and whenever Windows reports a switch (`src/secure_desktop.rs`).

- At the first look that isn't the ordinary desktop, input stops reaching the engine and held keys and buttons are released. They are released again when the ordinary desktop is back. An engine that doesn't take the release is ended.
- At the second look in a row, the app sends `{"op":"secure-desktop","reason"}` with `uac`, `locked` or `other`, and `null` when input goes on. The health report carries the same as `secureDesktop`. The server also drops input meanwhile and tells viewers.
- While the PC is locked, a stream whose `start` says `waitLocked` waits without an engine and starts after the unlock. `lockScreen` in the health report says whether the [helper may show the lock screen](uac-internals.md#the-lock-screen). A server that doesn't send `waitLocked` gets the stream as before.
- An engine that keeps running while the PC is locked could capture the clock of the lock screen, so its picture and sound stay on this PC from the lock until a keyframe asked for after the unlock (`src/bridge/withhold.rs`). A permission prompt keeps nothing back.
- A stream keeps the displays on until the last viewer leaves (`src/awake.rs`). If they are off, it turns them on with the smallest mouse movement and waits up to four seconds for one before the engine starts. Everything else goes on meanwhile, and ending the stream ends the wait. For the lock screen, the helper does this.
- `adminInput` in the health report says whether remote input reaches administrator windows. The app doesn't start itself as administrator, because it runs from a folder the user can write to. The [helper](uac-internals.md) takes that input once the setting is on. While the server can't reach it, `adminInput` is false and the server lowers Administrative sessions to Control.

Input also waits, with held keys released first, while the window asks about a connection and for half a second after. An answer names the request it was shown for and counts for no other.

## Installer

`npm run build -- --installer` makes a per-user NSIS installer with the Tauri CLI. `tauri.conf.json` holds its settings. `tauri.installer.conf.json` adds `remote-engine.exe`, `ENGINE_COMMIT.txt` and the virtual display driver's files, and is used only by that command.

| Fact | Value |
| --- | --- |
| Scope | Current user, no administrator |
| Default folder | `%LOCALAPPDATA%\Remote`, or the folder of an earlier install, remembered in `HKCU\Software\Remote\Remote` |
| Program | `Remote.exe`, with `remote-engine.exe`, `remote-uac-helper.exe`, `ENGINE_COMMIT.txt` and `uninstall.exe` beside it |
| Commands | `bin`, with `remote-connect` and `remote-engine`. Only this folder is added to the user's PATH, and uninstalling removes exactly that entry |
| Shortcuts | Start menu, and the desktop: offered on the last page, always made by silent installs. Updates rename the shortcuts that point to this install |
| Uninstall entry | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Remote` |

| Switch | Effect |
| --- | --- |
| `/S` | Silent. No level page, so Control or the level already saved |
| `/D=<folder>` | Install folder. Must be last, without quotes |
| `/NS` | No shortcuts |
| `/P /UPDATE /R` | What an update uses: progress only, then start again |
| `/DELETEAPPDATA` | For `uninstall.exe`: also deletes settings and pairing |
| `/NOVDD` | Accepted and ignored. The driver isn't installed by the installer |

Installing over an earlier version replaces the program files and keeps the folder, settings and pairing. A copy made by hand isn't tracked: install with `/D=` and its folder to replace it.

Uninstalling with **Delete the application data** first runs `Remote.exe --unpair`, which opens no window and tells the dashboard to remove the PC, waiting up to 10 seconds. `%ProgramData%\Remote\host-policy.json` always stays.

## Trust boundaries

1. **App and dashboard.** The app decides what the dashboard may do here. Every request passes this PC's own level, its switches and **Stop**. See [host controls](security.md#host-controls).
2. **App and GitHub.** It reads public release information and may send a token from the environment. It trusts only signed records.
3. **App and engine.** The engine has no listener. It is a child process that talks over stdin and stdout, and the app relays its records over the dashboard connection.
4. **App and helper.** The helper trusts only records the server sealed for it, never the app that passes them on. See [permission prompt internals](uac-internals.md).
