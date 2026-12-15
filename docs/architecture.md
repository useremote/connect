# Architecture

## Components

| Component | Path | Runs on | Role |
| --- | --- | --- | --- |
| Dashboard page | `apps/dashboard/src` | Browser | Preact app using `@cloudflare/kumo` through `preact/compat` |
| Dashboard server | `apps/dashboard/server` | Node | Serves the built page and the sign-in and update API on one origin |
| Host app | `apps/desktop` | Windows host | Tauri 2 shell. Rust in `src/` owns state and commands, `ui/` is the window |
| Shared UI | `packages/ui` | Both UIs | `theme.css` and `list-motion.ts` |
| Shared logic | `packages/shared` | Dashboard server, dashboard page and desktop UI | `releases.ts`, version comparison and release notes |
| Streaming engine | `engine/` | Host | Moonlight Web, built and run separately |

The apps share code only through the two packages. Add code to a package when both apps use it.

## Data flow behind a TLS-terminating proxy

```text
Browser (Preact) ---- HTTPS ----> Reverse proxy ---- HTTP ----> Dashboard server (Node)
                                                              /api/auth/*  sign-in and owner setup
                                                              /api/passkeys/*  passkey management
                                                              /api/update  GitHub release check, owner only
                                                              /api/devices, /api/invitations
                                                              /api/stream/:id  viewer WebSocket
                                                              /           built page
                                                              state: .data/auth.json, activity journal beside it

Host app window ---- Tauri IPC ----> Rust commands
                                     status, start, stop, pair, unpair, forget_pairing, edit_device,
                                     set_dashboard, set_startup, export_diagnostics, disconnect, reconnect,
                                     lock, unlock, save_settings, set_power_permission, transfer_status,
                                     set_transfer_policy, cancel_transfer, send_file, quit_app,
                                     check_update, install_update, open_release
                                     state: device.json, connection.json, settings.json, power.json,
                                     transfer.json, emergency-lock, Credential Manager

Host app ---- WSS ----> Dashboard server  /api/enroll (pairing), /api/host (device credential)
Host app ---- pipes ----> remote-engine.exe  capture, encode, input

Dashboard server, Host app ---- HTTPS ----> api.github.com (release check)
```

The host app connects out to the dashboard over WebSocket: `/api/enroll` while pairing, then `/api/host` with its device credential. The dashboard relays frames from the host to the viewer's browser and checked input back. See [pairing](security.md#pairing-and-device-credentials). Each heartbeat carries a health report: whether capture is on, host uptime, engine and app uptime while they run, CPU and memory load, the monitors, and the OS name and Remote version. The dashboard shows the fields a host reports and hides the rest.

## Modules

Dashboard server (`apps/dashboard/server`), beyond sign-in and the device relay in `devices.ts`:

- `permissions.ts`: access modes, per-device privacy policy, per-person permissions and temporary overrides.
- `power.ts`: owner-only restart, sleep and shut down requests relayed to a host.
- `transfer.ts`: clipboard and file transfer relayed between viewer and host.
- `history.ts`: the owner's deletion of ended session history. `activity.ts` holds the journal and its retention.
- `browsers.ts`: a signed-in person's own browser sessions, which they can sign out.

Host app (`apps/desktop/src`): `policy.rs` (viewer permissions), `power.rs` (power actions), `settings.rs` (`settings.json` and the emergency lock), `transfer.rs` (clipboard and files) and `tray.rs` (notification area icon, notifications, single instance), beside `bridge.rs`, `credstore.rs`, `platform.rs` and `updates.rs`.

## Trust boundaries

1. Browser to dashboard server. Every `/api` route except the public sign-in routes requires a valid server-side session cookie. State-changing requests must come from the dashboard's own origin. See [security.md](security.md).
2. Dashboard server to disk. Account data lives in one file, `.data/auth.json`, outside version control.
3. Window to Rust in the host app. The window can call only the registered commands, and its CSP allows connections to Tauri IPC alone.
4. Host to GitHub. Both apps read public release metadata and may send a token from the environment, see [configuration.md](configuration.md).
5. Engine to the network. The engine is a separate program. [deploy/Caddyfile](../deploy/Caddyfile) shows a reverse proxy in front of it that binds to loopback.

## Where the engine attaches

Streams are carried by the dashboard. `apps/dashboard/src/lib/remote-backend.ts` implements the `Backend` interface in `apps/dashboard/src/lib/backend.ts` against the server API, and `connect` there starts a viewer stream with `connectStream` in `src/lib/stream.ts`. The server relays frames and checked input between the viewer's WebSocket and the host app (`devices.ts`).

The page loads real data through `hydrate()` in `src/lib/store.ts`, which accepts any subset of state, and never guesses device status. The data shapes are in `src/lib/types.ts`.

`packages/engine-client` holds the code both the server and page use to talk to the engine's protocol: allowed input lines per access level, stream settings and bitrate estimates. How the engine is built, packaged and updated is covered in [engine.md](engine.md).
