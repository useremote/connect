# Architecture

## Components

| Component | Path | Runs on | Role |
| --- | --- | --- | --- |
| Dashboard page | `apps/dashboard/src` | Browser | Preact app using `@cloudflare/kumo` through `preact/compat` |
| Dashboard server | `apps/dashboard/server` | Node | Serves the built page and the sign-in and update API on one origin |
| Host app | `apps/desktop` | Windows host | Tauri 2 shell. Rust in `src/` owns state and commands, `ui/` is the window |
| Shared UI | `packages/ui` | Both UIs | `theme.css` and `list-motion.ts` |
| Shared logic | `packages/shared` | Dashboard server, dashboard page, desktop UI | `releases.ts` (version comparison and release notes), `terminal.ts`, `transfer.ts` and `wake.ts` (wire formats and limits shared by server and page) |
| Engine client | `packages/engine-client` | Dashboard server and page | Allowed input lines per access level, stream settings, bitrate estimates and encoder and decoder reports |
| Streaming engine | `engine/` | Host | Headless `remote-engine.exe`, a fork of Moonlight Web, started by the host app per stream |

The apps share code only through the packages. Add code to a package when both apps use it.

## Data flow behind a TLS-terminating proxy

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
                                                              state: .data/auth.json, activity journal beside it

Host app window ---- Tauri IPC ----> Rust commands
                                     status, start, stop, pair, unpair, forget_pairing, edit_device,
                                     set_dashboard, set_startup, export_diagnostics, disconnect, reconnect,
                                     lock, unlock, save_settings, set_power_permission,
                                     set_terminal_permission, end_terminal, transfer_status,
                                     set_transfer_policy, cancel_transfer, send_file, quit_app,
                                     check_update, install_update, open_release
                                     state: device.json, connection.json, settings.json, power.json,
                                     terminal.json, transfer.json, emergency-lock, Credential Manager

Host app ---- WSS ----> Dashboard server  /api/enroll (pairing), /api/host (device credential)
Host app ---- stdin/stdout ----> remote-engine.exe  capture, encode, input (one child per stream)

Dashboard server, Host app ---- HTTPS ----> api.github.com (release check)
```

The host app connects out to the dashboard over WebSocket: `/api/enroll` while pairing, then `/api/host` with its device credential. The dashboard relays frames from the host to the viewer's browser and checked input back. See [pairing](security.md#pairing-and-device-credentials). Each heartbeat carries a health report: whether capture is on, host uptime, engine and app uptime while they run, CPU and memory load, the monitors, and the OS name and Remote version. The dashboard shows the fields a host reports and hides the rest.

## Modules

Dashboard server (`apps/dashboard/server`), beyond sign-in and the device relay in `devices.ts`:

- `permissions.ts`: access modes, per-device privacy policy, per-person permissions and temporary overrides.
- `power.ts`: owner-only restart, sleep and shut down requests relayed to a host.
- `transfer.ts`: clipboard and file transfer relayed between viewer and host.
- `terminal.ts`: the owner's remote terminal: single-use tickets, per-message session checks and limits, relayed bytes never stored. `reverify.ts` holds the step-up re-verification and sign-in failure limits that guard it.
- `wake.ts`: Wake-on-LAN requests, relay choice by network and the optional direct send.
- `invites.ts`, `pending.ts`: invitations bound to an email address and owner approval of claimed accounts.
- `update.ts`, `update-trust.ts`: the signed release check.
- `history.ts`: the owner's deletion of ended session history. `activity.ts` holds the journal and its retention.
- `browsers.ts`: a signed-in person's own browser sessions, which they can sign out.

Host app (`apps/desktop/src`): `policy.rs` (viewer permissions), `power.rs` (power actions), `wake.rs` (adapter reports and magic packets), `terminal.rs` (the owner's terminal in a pseudoconsole), `settings.rs` (`settings.json` and the emergency lock), `transfer.rs` (clipboard and files) and `tray.rs` (notification area icon, notifications, single instance), beside `bridge.rs`, `credstore.rs`, `platform.rs` and `updates.rs`.

Dashboard page (`apps/dashboard/src`): `pages/` for devices, sessions, the connect and session pages, history, users, settings and account; `lib/stream.ts` and `lib/stream-adapt.ts` for the viewer and its adaptation; `lib/shortcuts.ts` (custom shortcuts), `lib/native-touch.ts`, `lib/preferences.ts` (viewer settings backup) and `lib/vt.ts` (the terminal's small VT emulator).

## Trust boundaries

1. Browser to dashboard server. Every `/api` route except the public sign-in routes requires a valid server-side session cookie. State-changing requests must come from the dashboard's own origin. See [security.md](security.md).
2. Dashboard server to disk. Account data lives in one file, `.data/auth.json`, outside version control.
3. Window to Rust in the host app. The window can call only the registered commands, and its CSP allows connections to Tauri IPC alone.
4. Host to GitHub. Both apps read public release metadata and may send a token from the environment, see [configuration.md](configuration.md).
5. Engine to the network. The shipped engine has no listener: it is a child process of the host app that talks over stdin and stdout, and the host app relays its records over the authenticated dashboard connection. [deploy/Caddyfile](../deploy/Caddyfile) is for a stock Moonlight Web server and is not part of this path.
6. Owner terminal. A terminal needs the owner's fresh session (re-verified within five minutes), a single-use ticket, the computer's own opt-in and no other open terminal. See [security.md](security.md#host-controls).

## Where the engine attaches

Streams are carried by the dashboard. `apps/dashboard/src/lib/remote-backend.ts` implements the `Backend` interface in `apps/dashboard/src/lib/backend.ts` against the server API, and `connect` there starts a viewer stream with `connectStream` in `src/lib/stream.ts`. The server relays frames and checked input between the viewer's WebSocket and the host app (`devices.ts`).

The page loads real data from the server through `hydrate()` in `src/lib/store.ts`, which accepts any subset of state, and never guesses device status. The data shapes are in `src/lib/types.ts`.

`packages/engine-client` holds the code both the server and page use to talk to the engine's protocol: allowed input lines per access level (including native touch lines), stream settings, bitrate estimates and the encoder report from `remote-engine probe`. It imports the engine's own bitrate, resolution and preset modules from `engine/backend/headless`, so a checkout needs the submodule. How the engine is built, packaged and updated is covered in [engine.md](engine.md).
