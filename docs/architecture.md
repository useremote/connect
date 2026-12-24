# Architecture

## Components

| Component | Path | Role |
| --- | --- | --- |
| App | `src/` | Rust: state, commands, the link to the dashboard and every check this computer makes |
| Window | `view/` | The app's pages, drawn natively with Kumo |
| Permission prompt helper | `helper/` | Windows service that answers permission prompts remotely, off by default. See [uac.md](uac.md) |
| Streaming engine | `engine/` | Headless `remote-engine.exe`, a fork of Moonlight Web, started per stream. See [engine.md](engine.md) |
| Window parts | `crates/remote-ui`, `kumo/` | Kumo components ported to Rust, drawn with winit, softbuffer and tiny-skia, and the pieces shared with Remote Server's window |
| Updater | `crates/update` | Finds, verifies and downloads signed releases |
| Protocol | `protocol/` | What this app and Remote Server must agree on, checked by the tests of both |

`crates/`, `kumo/` and `protocol/` are the same in [useremote/server](https://github.com/useremote/server). See [protocol/README.md](../protocol/README.md#changing-it).

## Data flow

```text
App window      ---- in process ----> Rust commands
                                     status, set_connections, disconnect, reconnect, lock, unlock,
                                     check_pairing_code, pair_with_code, take_pair_link, unpair, edit_device,
                                     consent_answer, end_participant, end_terminal,
                                     save_settings, set_startup, set_level, set_power_permission,
                                     set_terminal_permission, set_transfer_policy, cancel_transfer, send_file,
                                     run_checks, apply_fix, report, check_update, install_update, open_release
                                     (the full list is dispatch in src/main.rs)
                                     state: device.json, connection.json, settings.json, power.json,
                                     terminal.json, transfer.json, emergency-lock, Credential Manager

App ---- WSS ----> Dashboard server  /api/enroll (pairing), /api/host (device credential)
App ---- stdin/stdout ----> remote-engine.exe  capture, encode, input (one child per stream)
App ---- HTTPS ----> api.github.com (release check)
```

The app connects out to the dashboard over WebSocket: `/api/enroll` while pairing, then `/api/host` with its device credential. The dashboard relays frames from the app to the viewer's browser and checked input back. See [pairing](security.md#pairing-and-device-credentials) and [the dashboard's side](https://github.com/useremote/server/blob/main/docs/architecture.md). Each heartbeat carries a health report: whether capture is on, uptime, engine and app uptime while they run, CPU and memory load, the monitors, and the OS name and Remote Connect version.

The window reads `status` when the app says something changed, so nothing polls while it is hidden or idle. Settings apply as they are switched, one after another. While someone is connected, or a request to connect waits, the app only takes changes that allow less.

`src/` is listed file by file in [app.md](app.md#layout). The link to the dashboard is `bridge.rs`, with `bridge/stream.rs` (the running stream and its limits), `bridge/gate.rs` (when remote input may pass) and `bridge/engine.rs` (the engine process). `secure_desktop.rs` watches for Windows' own screens, `awake.rs` keeps the computer awake while it is plugged in and takes connections, if that is on, and `log.rs`, `redact.rs` and `report.rs` make a small local log and Copy report, both without names, addresses and secrets.

## Shared sessions

One person controls a computer and any number of others watch the same stream. The engine encodes once and the server copies the video to each viewer.

- **Joining.** A new viewer needs a keyframe. The server asks for one with `{"op":"keyframe","id"}`, and the app passes on at most one request a second, as the engine line `keyframe`.
- **Who is there.** The server sends `{"op":"participants","list"}` with each person's id, name, seat (`control` or `view`) and `access`, what they can do now (`view`, `control` or `administrative`). The window and the notification area show them, and the person at the computer can disconnect anyone with `participant-end`.

The server closes the app's WebSocket with one of these codes. All of them are in `protocol/protocol.json`.

| Code | Sent to | Meaning |
| --- | --- | --- |
| 4000 | App | Another connection from the same computer replaced this one |
| 4003 | Pairing | A wrong, used, withdrawn or expired code |
| 4401 | App | The computer was removed: forget the credential |
| 4426 | Pairing | Remote Connect or the dashboard needs an update |

## Windows' own screens and local prompts

Windows shows permission prompts, the lock screen and other security screens on a desktop that Remote Connect's input can't reach. While a stream runs, the host app looks at which desktop receives input, about three times a second and whenever Windows reports a switch (`secure_desktop.rs`).

- At the first look that isn't the ordinary desktop, input stops reaching the engine and held keys and buttons are released. They are released again when the ordinary desktop is back. An engine that doesn't take the release is ended.
- At the second look in a row, the host sends `{"op":"secure-desktop","reason"}` with `uac`, `locked` or `other`, and `null` when input goes on. The health report carries the same as `secureDesktop`. The server also drops input meanwhile and tells viewers `{"secureDesktop": reason}`.
- The health report's `adminInput` says whether remote input reaches administrator windows. Remote Connect doesn't start itself as administrator, because it runs from a folder the user can write to. A separate helper takes that input and answers permission prompts once the setting is on ([remote permission prompts](uac.md)). While the server can't reach the helper, `adminInput` is false and the server lowers Administrative sessions to Control.

Input also waits, with held keys released first, while the window asks about a connection and for half a second after, so someone already connected can't answer for the person at the computer. An answer names the request it was shown for and counts for no other.

## Virtual display

The host app can add a screen that isn't a physical monitor. Viewers stream it as another display, or as the only display while the monitors are off. Engines list it like any other display: the host re-reads Windows' display list at every health report (every five seconds, and right after a change), and the engine looks up the display again at every switch, so no restart is needed.

- **Driver installation.** The Remote Connect installer bundles [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) (MIT, catalog signed by SignPath Foundation) from the pinned engine's `backend/installer/drivers/vdd` but doesn't install it. Remote Connect installs per user without administrator rights (unless the level page chooses Administrative). Settings installs the driver on demand, with one UAC prompt for Remote Connect, and offers to remove it when the level is lowered. See [security](security.md#virtual-display-driver) for the steps. Updates never prompt. The new virtual monitor is detached right after installation, so installing adds no screen. Remote Connect writes no driver settings file; the driver uses its defaults.
- **On, off and modes.** Turning it on attaches the virtual monitor to the desktop, to the right of the others, at 1920 × 1080, 2560 × 1440 or 3840 × 2160 and 60, 120 or 144 Hz. Turning it off detaches it, like Windows' "Disconnect this display". Both are ordinary display settings for the signed-in user, with no administrator rights and no driver restart. The app won't turn it off while it is the only display on.
- **From the dashboard.** During a session the dashboard's owner can turn it on at a mode or off from the session's monitor menu. The request is the viewer line `virtual on WIDTHxHEIGHT@HZ` or `virtual off`. The dashboard passes it only from the owner, only when the stream may switch displays, only for a mode the host offers, and at most every two seconds. The host checks again: the stream's `displays` permission after this computer's own limit, the host opt-in `virtual-display.json` beside `settings.json` (on unless turned off in the window; launch pins it, like `power.json`, so edits behind the window's back can't widen it), the emergency lock, an installed driver, and one change at a time. These lines never reach the engine. The health report has `virtualDisplay` only when the driver is installed and the opt-in is on, outside the lock.
- **The monitor menu.** The viewer's monitor button lists physical monitors and virtual displays as two groups. The owner can add or delete a virtual display while the stream allows display changes. Click the trash icon on the display row twice to delete it.
- **Size and orientation.** A size the viewer names is the size of the stream. The engine only streams a frame larger than its display when asked to, and the dashboard asks for every named size (an older build clamped a 1080p monitor asked for 2560 x 1440 to 1080p). On a virtual display the owner's choice also remakes the display at that size, with any width and height from 480 to 4096 pixels, and can turn it (landscape or portrait). A physical monitor is never remade: its orientation is shown and the other choices say why they are off. A portrait display takes the sizes turned.
- **The host's pointer.** A viewer's relative pointer motion stops at the edge of the streamed display, and switching displays leaves the host's pointer where it is.
- **Uninstall.** Uninstalling Remote Connect removes the driver it installed (another UAC prompt), its folder under Program Files, and `C:\VirtualDisplayDriver` if an administrator owns it and nothing but the driver's settings file is in it. Updates leave it alone. A driver installed some other way is left installed; to remove it by hand: in Device Manager, open **Display adapters**, right-click **Virtual Display Driver**, choose **Uninstall device**, and select the option to remove the driver. Or, in an administrator terminal, run `pnputil /enum-devices /class Display` and `pnputil /remove-device <instance id>` for the Virtual Display Driver, then `pnputil /enum-drivers`, find the `oemNN.inf` whose original name is `mttvdd.inf`, and run `pnputil /delete-driver oemNN.inf /uninstall /force`. Then delete `C:\VirtualDisplayDriver` if it exists.

## Updating and uninstalling the app

An update runs the installer quietly (`/P /UPDATE /R`): it shows progress, asks nothing, starts Remote Connect again and never changes what people may do on the computer. Uninstalling keeps the settings and the pairing unless the person ticks the box to delete them. Then the uninstaller runs `remote-host.exe --unpair`, which opens no window and tells the dashboard to remove the computer, waiting up to 10 seconds. `%ProgramData%\Remote\host-policy.json` always stays, so installing again can't allow more than an administrator chose.

## Trust boundaries

1. App to dashboard. The app decides what the dashboard may do here: every request passes this computer's own level, switches and lock. See [host controls](security.md#host-controls).
2. Window to Rust. The window is native code in the same process: there is no web page, IPC bridge or CSP, and it calls the same named commands.
3. App to GitHub. It reads public release metadata and may send a token from the environment, see [configuration.md](configuration.md).
4. Engine to the network. The engine has no listener: it is a child process that talks over stdin and stdout, and the app relays its records over the authenticated dashboard connection.
5. App to helper. The helper trusts only records the server sealed for it, never the app that passes them on. See [uac-internals.md](uac-internals.md).
