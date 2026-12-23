# Architecture

## Components

| Component | Path | Runs on | Role |
| --- | --- | --- | --- |
| Dashboard page | `apps/dashboard/src` | Browser | Preact app using `@cloudflare/kumo` through `preact/compat` |
| Dashboard server | `apps/dashboard/server` | Node | Serves the built page and the sign-in and update API on one origin |
| Host app | `apps/desktop` | Windows host | Rust app. `src/` owns state and commands, `view/` is the window, drawn natively with Kumo |
| Remote Server CLI | `apps/server/cli` | Server computer, Node | `remote-server`: starts and stops the dashboard server, `server.json`, diagnostics, backups, logs. See [server.md](server.md) |
| Remote Server app | `apps/server/desktop` | Server computer | Native window (`view/`) over the CLI: every action runs `remote-server ... --json` |
| Native windows | `packages/remote-ui`, `kumo/` | Both apps | Kumo components ported to Rust, drawn with winit, softbuffer and tiny-skia, and the pieces both windows share |
| Shared UI | `packages/ui` | Dashboard page | `theme.css` and `list-motion.ts`. `packages/remote-ui` applies the same theme to the native windows |
| Shared logic | `packages/shared` | Dashboard server, dashboard page | `releases.ts` (version comparison and release notes), `terminal.ts`, `transfer.ts` and `wake.ts` (wire formats and limits shared by server and page) |
| Engine client | `packages/engine-client` | Dashboard server and page | Allowed input lines per access level, stream settings, bitrate estimates and encoder and decoder reports |
| Streaming engine | `engine/` | Host | Headless `remote-engine.exe`, a fork of Moonlight Web, started by the host app per stream |

The apps share code only through the packages. Add code to a package when both apps use it.

## Data flow

How browsers and hosts reach the dashboard server depends on Remote Server's mode ([server.md](server.md#choosing-how-it-is-reached)): `local` serves http on 127.0.0.1, `lan` serves HTTPS itself on the chosen LAN address and loopback with a self-signed certificate that hosts pin when they pair, and `proxy` sits behind the user's proxy or tunnel as below.

```text
Browser (Preact) ---- HTTPS ----> Reverse proxy ---- HTTP ----> Dashboard server (Node)
                                                              /api/auth/*  sign-in and owner setup
                                                              /api/passkeys/*  passkey management
                                                              /api/update  GitHub release check, owner only
                                                              /api/devices, /api/invitations
                                                              /api/stream/:id  viewer WebSocket
                                                              /api/terminal/*  owner terminal WebSocket (step-up re-verification)
                                                              /api/history, /api/browsers, /api/settings
                                                              /           built page
                                                              state: auth.json in a per-user data folder, activity journal beside it

Host app window ---- in process ----> Rust commands
                                     status, set_connections, disconnect, reconnect, lock, unlock,
                                     check_pairing_code, pair_with_code, take_pair_link, unpair, edit_device,
                                     consent_answer, end_participant, end_terminal,
                                     save_settings, set_startup, set_level, set_power_permission,
                                     set_terminal_permission, set_transfer_policy, cancel_transfer, send_file,
                                     run_checks, apply_fix, report, check_update, install_update, open_release
                                     (the full list is dispatch in src/main.rs)
                                     state: device.json, connection.json, settings.json, power.json,
                                     terminal.json, transfer.json, emergency-lock, Credential Manager

Remote Server app window ---- in process ----> Rust commands ---- runs ----> remote-server CLI (--json)
remote-server CLI ---- spawns, stops ----> Dashboard server (detached; pid from dashboard.lock)
                  ---- reads, writes ----> server.json, backups/*.rsbak, server.log, tls/, server-status.json

Host app ---- WSS ----> Dashboard server  /api/enroll (pairing), /api/host (device credential)
Host app ---- stdin/stdout ----> remote-engine.exe  capture, encode, input (one child per stream)

Dashboard server, Host app ---- HTTPS ----> api.github.com (release check)
```

The host app connects out to the dashboard over WebSocket: `/api/enroll` while pairing, then `/api/host` with its device credential. The dashboard relays frames from the host to the viewer's browser and checked input back. See [pairing](security.md#pairing-and-device-credentials). Each heartbeat carries a health report: whether capture is on, host uptime, engine and app uptime while they run, CPU and memory load, the monitors, and the OS name and Remote Connect version. The dashboard shows the fields a host reports and hides the rest.

The host app's window reads `status` when the host says something changed, so nothing polls while it is hidden or idle. Settings apply as they are switched, one after another. While someone is connected, or a request to connect waits, the host only takes changes that allow less.

## Shared sessions

One person controls a computer and any number of others watch the same stream (`sessions.ts`, `devices.ts`). The engine encodes once and the server copies the video to each viewer.

- **Joining.** A new viewer gets no video until a keyframe arrives, since it has nothing to decode against. The server asks the host with `{"op":"keyframe","id"}` until one comes. The host passes on at most one request a second, as the engine line `keyframe`.
- **Falling behind.** A watcher with more than 4 MB of unsent video skips ahead, and so does the person in control past about a quarter second of it: no video goes out until they have caught up and the next keyframe arrives. Nobody else is slowed down (`viewer-delivery.ts`).
- **Who is there.** The server sends the host `{"op":"participants","list"}` with each person's id, name, seat (`control` or `view`) and `access`, what they can do now (`view`, `control` or `administrative`). It sends the list again when that changes. The window and the notification area show them, and the person at the computer can disconnect anyone with `participant-end`.
- **Changing seats.** When the controller leaves or is taken over, the stream restarts and the others are told to rejoin.

The server closes a WebSocket with one of these codes (`Close` in `host-state.ts`):

| Code | Sent to | Meaning |
| --- | --- | --- |
| 4000 | Host | Another connection from the same computer replaced this one |
| 4001 | Viewer | Ended: stopped, revoked, expired or idle |
| 4003 | Viewer, pairing | Refused, or approval denied. While pairing: a wrong, used, withdrawn or expired code |
| 4005 | Viewer | Their access fell below this session's mode: connect again with the lower one |
| 4009 | Viewer | Someone else is connected |
| 4012 | Viewer | The computer is offline |
| 4013 | Viewer | The tab stayed in the background. The session is held for them |
| 4014 | Viewer | The shared stream restarted: connect again |
| 4401 | Host | The computer was removed: forget the credential |
| 4426 | Pairing | Remote Connect or the dashboard needs an update |

## Windows' own screens and local prompts

Windows shows permission prompts, the lock screen and other security screens on a desktop that Remote Connect's input can't reach. While a stream runs, the host app looks at which desktop receives input, about three times a second and whenever Windows reports a switch (`secure_desktop.rs`).

- At the first look that isn't the ordinary desktop, input stops reaching the engine and held keys and buttons are released. They are released again when the ordinary desktop is back. An engine that doesn't take the release is ended.
- At the second look in a row, the host sends `{"op":"secure-desktop","reason"}` with `uac`, `locked` or `other`, and `null` when input goes on. The health report carries the same as `secureDesktop`. The server also drops input meanwhile and tells viewers `{"secureDesktop": reason}`.
- The health report's `adminInput` says whether remote input reaches administrator windows. Remote Connect doesn't start itself as administrator, because it runs from a folder the user can write to. A separate helper takes that input and answers permission prompts once the setting is on ([remote permission prompts](uac.md)). While the server can't reach the helper, `adminInput` is false and the server lowers Administrative sessions to Control.

Input also waits, with held keys released first, while the window asks about a connection and for half a second after, so someone already connected can't answer for the person at the computer. An answer names the request it was shown for and counts for no other.

## Notifications

`notifications.ts` keeps a list for each member, in memory with a small copy on disk: at most 50 items each, for 30 days. The kinds are `assistance`, `approval`, `device`, `control`, `presence` and `security`. An item that asks for something starts pending and ends once, for everyone who got it. The page reads `GET /api/notifications`, marks items with `POST /api/notifications/read` and follows changes over server-sent events at `GET /api/notifications/stream`.

## Modules

Dashboard server (`apps/dashboard/server`), beyond sign-in, the device relay in `devices.ts` and the host connection in `host-link.ts`, which reads each host message once and gives every feature its part:

- `pairing.ts`, `pairing-code.ts`, `pairing-pin.ts`: Add device's one-time codes, the `/api/enroll` exchange, temporary devices and the policy on who may add devices. See [pairing](security.md#pairing-and-device-credentials).
- `permissions.ts`: access modes, per-device privacy policy, per-person permissions, roles and temporary overrides.
- `power.ts`: owner-only restart, sleep and shut down requests relayed to a host.
- `transfer.ts`: clipboard and file transfer relayed between viewer and host.
- `files.ts`: file browsing and transfers over the authenticated host link without a stream.
- `terminal.ts`: remote PowerShell terminal: single-use tickets, per-message session checks and limits, relayed bytes never stored. `reverify.ts` holds the step-up re-verification and sign-in failure limits that guard it.
- `wake.ts`: Wake-on-LAN requests, relay choice by network and the optional direct send.
- `invites.ts`, `pending.ts`: 10-minute invitations, registration with a passkey, security key or password, and approval of claimed accounts.
- `usernames.ts`, `accounts.ts`, `ownership.ts`: username rules and the one-time migrations (email to username, username to permanent account id), username changes with the 30 day reserve, account deletion, and the transfer of ownership. `scripts/rename-account.ts` renames an account from the command line.
- `update.ts`, `update-trust.ts`: the signed release check.
- `history.ts`: the Owner's removal of ended sessions and ordinary activity. `activity.ts` holds the journal and its retention.
- `browsers.ts`: a signed-in person's own browser sessions, which they can sign out.
- `server-config.ts`, `tls.ts`, `backup.ts`, `managed.ts`, `diagnostics.ts`, `diagnostics-routes.ts`: Remote Server's `server.json`, the `lan` mode certificate, `.rsbak` backups, what a running server does for the CLI (log file, status file, stop request, daily backup), and the checks and repairs shared with the CLI and the owner's `/api/diagnostics`.

Host app (`apps/desktop/src`): `policy.rs` (viewer permissions), `power.rs` (power actions), `wake.rs` (adapter reports and magic packets), `terminal.rs` (PowerShell terminal in a pseudoconsole), `settings.rs` (`settings.json` and the lock behind Block all connections), `transfer.rs` (clipboard and files), `virtual_display.rs` (the virtual display, see [below](#virtual-display)) and `tray.rs` (notification area icon, notifications, single instance), `pairing_code.rs` and `deeplink.rs` (pairing codes and links), `consent.rs` (ask before each connection), `secure_desktop.rs` and `elevation.rs` (see [above](#windows-own-screens-and-local-prompts)), `awake.rs` (keeps the computer awake while it is plugged in and takes connections, if that is on), `log.rs`, `redact.rs` and `report.rs` (a small local log and Copy report, both without names, addresses and secrets), beside `bridge.rs` (the dashboard link), `bridge/stream.rs` (the running stream and its limits), `bridge/gate.rs` (when remote input may pass) and `bridge/engine.rs` (the engine process), `credstore.rs`, `platform.rs` and `updates.rs`.

Dashboard page (`apps/dashboard/src`): `pages/` for devices, sessions, the connect and session pages, history, files, terminal, users, settings and account; `lib/stream.ts` and `lib/stream-adapt.ts` for the viewer and its adaptation; `lib/shortcuts.ts` (custom shortcuts), `lib/native-touch.ts`, `lib/preferences.ts` (viewer settings backup) and `lib/vt.ts` (the terminal's small VT emulator).

## Virtual display

The host app can add a screen that isn't a physical monitor. Viewers stream it as another display, or as the only display while the monitors are off. Engines list it like any other display: the host re-reads Windows' display list at every health report (every five seconds, and right after a change), and the engine looks up the display again at every switch, so no restart is needed.

- **Driver installation.** The Remote Connect installer bundles [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) (MIT, catalog signed by SignPath Foundation) from the pinned engine's `backend/installer/drivers/vdd` but doesn't install it. Remote Connect installs per user without administrator rights (unless the level page chooses Administrative). Settings installs the driver on demand, with one UAC prompt for Remote Connect, and offers to remove it when the level is lowered. See [security](security.md#virtual-display-driver) for the steps. Updates never prompt. The new virtual monitor is detached right after installation, so installing adds no screen. Remote Connect writes no driver settings file; the driver uses its defaults.
- **On, off and modes.** Turning it on attaches the virtual monitor to the desktop, to the right of the others, at 1920 × 1080, 2560 × 1440 or 3840 × 2160 and 60, 120 or 144 Hz. Turning it off detaches it, like Windows' "Disconnect this display". Both are ordinary display settings for the signed-in user, with no administrator rights and no driver restart. The app won't turn it off while it is the only display on.
- **From the dashboard.** During a session the dashboard's owner can turn it on at a mode or off from the session's monitor menu. The request is the viewer line `virtual on WIDTHxHEIGHT@HZ` or `virtual off`. The dashboard passes it only from the owner, only when the stream may switch displays, only for a mode the host offers, and at most every two seconds. The host checks again: the stream's `displays` permission after this computer's own limit, the host opt-in `virtual-display.json` beside `settings.json` (on unless turned off in the window; launch pins it, like `power.json`, so edits behind the window's back can't widen it), the emergency lock, an installed driver, and one change at a time. These lines never reach the engine. The health report has `virtualDisplay` only when the driver is installed and the opt-in is on, outside the lock.
- **The monitor menu.** The viewer's monitor button lists physical monitors and virtual displays as two groups. The owner can add or delete a virtual display while the stream allows display changes. Click the trash icon on the display row twice to delete it.
- **Size and orientation.** A size the viewer names is the size of the stream. The engine only streams a frame larger than its display when asked to, and the dashboard asks for every named size (an older build clamped a 1080p monitor asked for 2560 x 1440 to 1080p). On a virtual display the owner's choice also remakes the display at that size, with any width and height from 480 to 4096 pixels, and can turn it (landscape or portrait). A physical monitor is never remade: its orientation is shown and the other choices say why they are off. A portrait display takes the sizes turned.
- **The host's pointer.** A viewer's relative pointer motion stops at the edge of the streamed display, and switching displays leaves the host's pointer where it is.
- **Uninstall.** Uninstalling Remote Connect removes the driver it installed (another UAC prompt), its folder under Program Files, and `C:\VirtualDisplayDriver` if an administrator owns it and nothing but the driver's settings file is in it. Updates leave it alone. A driver installed some other way is left installed; to remove it by hand: in Device Manager, open **Display adapters**, right-click **Virtual Display Driver**, choose **Uninstall device**, and select the option to remove the driver. Or, in an administrator terminal, run `pnputil /enum-devices /class Display` and `pnputil /remove-device <instance id>` for the Virtual Display Driver, then `pnputil /enum-drivers`, find the `oemNN.inf` whose original name is `mttvdd.inf`, and run `pnputil /delete-driver oemNN.inf /uninstall /force`. Then delete `C:\VirtualDisplayDriver` if it exists.

## Updating and uninstalling the host app

An update runs the installer quietly (`/P /UPDATE /R`): it shows progress, asks nothing, starts Remote Connect again and never changes what people may do on the computer. Uninstalling keeps the settings and the pairing unless the person ticks the box to delete them. Then the uninstaller runs `remote-host.exe --unpair`, which opens no window and tells the dashboard to remove the computer, waiting up to 10 seconds. `%ProgramData%\Remote\host-policy.json` always stays, so installing again can't allow more than an administrator chose.

## Trust boundaries

1. Browser to dashboard server. Every `/api` route except the public sign-in routes requires a valid server-side session cookie. State-changing requests must come from the dashboard's own origin. See [security.md](security.md).
2. Dashboard server to disk. Account data lives in one file, `auth.json`, in a per-user data folder outside the checkout (see `REMOTE_AUTH_FILE`). `server.json`, the TLS key and backups sit beside it; the CLI and the Remote Server app act with the rights of the user who owns that folder.
3. Window to Rust in the host app. The window is native code in the same process: there is no web page, IPC bridge or CSP, and it calls the same named commands.
4. Host to GitHub. Both apps read public release metadata and may send a token from the environment, see [configuration.md](configuration.md).
5. Engine to the network. The shipped engine has no listener: it is a child process of the host app that talks over stdin and stdout, and the host app relays its records over the authenticated dashboard connection.
6. Terminal. Opening a terminal requires a recently verified session, a single-use ticket and host permission. Each host allows one terminal at a time. See [host controls](security.md#host-controls).

## Where the engine attaches

Streams are carried by the dashboard. `apps/dashboard/src/lib/remote-backend.ts` implements the `Backend` interface in `apps/dashboard/src/lib/backend.ts` against the server API, and `connect` there starts a viewer stream with `connectStream` in `src/lib/stream.ts`. `src/lib/snapshot.ts` owns the page's account data from sign-in to sign-out: loading, polling, dropping late answers and clearing. The server relays frames and checked input between the viewer's WebSocket and the host app (`devices.ts`).

The page loads real data from the server through `hydrate()` in `src/lib/store.ts`, which accepts any subset of state, and never guesses device status. The data shapes are in `src/lib/types.ts`.

`packages/engine-client` holds the code both the server and page use to talk to the engine's protocol: allowed input lines per access level (including native touch lines), stream settings, bitrate estimates and the encoder report from `remote-engine probe`. It imports the engine's own bitrate, resolution and preset modules from `engine/backend/headless`, so a checkout needs the submodule. How the engine is built, packaged and updated is covered in [engine.md](engine.md).
