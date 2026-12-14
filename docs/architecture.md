# Architecture

## Components

| Component | Path | Runs on | Role |
| --- | --- | --- | --- |
| Dashboard page | `apps/dashboard/src` | Browser | Preact app using `@cloudflare/kumo` through `preact/compat` |
| Dashboard server | `apps/dashboard/server` | Node | Serves the built page and the sign-in and update API on one origin |
| Host app | `apps/desktop` | Windows host | Tauri 2 shell. Rust in `src/` owns state and commands, `ui/` is the window |
| Shared UI | `packages/ui` | Both UIs | `theme.css` and `list-motion.ts` |
| Shared logic | `packages/shared` | Dashboard server, dashboard page and desktop UI | `releases.ts`, version comparison and release notes |
| Streaming engine | `engine/` | Host (planned) | Moonlight Web, built and run separately |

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
                                     status, start, stop, pair, unpair, edit_device, set_dashboard,
                                     set_startup, export_diagnostics,
                                     check_update, install_update, open_release
                                     state: device.json, connection.json, Credential Manager

Host app ---- WSS ----> Dashboard server  /api/enroll (pairing), /api/host (device credential)
Host app ---- pipes ----> remote-engine.exe  capture, encode, input

Dashboard server, Host app ---- HTTPS ----> api.github.com (release check)
```

The host app connects out to the dashboard over WebSocket: `/api/enroll` while pairing, then `/api/host` with its device credential. The dashboard relays frames from the host to the viewer's browser and checked input back. See [pairing](security.md#pairing-and-device-credentials). Each heartbeat carries a health report: whether capture is on, host uptime, engine and app uptime while they run, CPU and memory load, the monitors, and the OS name and Remote version. The dashboard shows the fields a host reports and hides the rest.

## Trust boundaries

1. Browser to dashboard server. Every `/api` route except the public sign-in routes requires a valid server-side session cookie. State-changing requests must come from the dashboard's own origin. See [security.md](security.md).
2. Dashboard server to disk. Account data lives in one file, `.data/auth.json`, outside version control.
3. Window to Rust in the host app. The window can call only the registered commands, and its CSP allows connections to Tauri IPC alone.
4. Host to GitHub. Both apps read public release metadata and may send a token from the environment, see [configuration.md](configuration.md).
5. Engine to the network. The engine is a separate program. [deploy/Caddyfile](../deploy/Caddyfile) shows a reverse proxy in front of it that binds to loopback.

## Where the engine attaches

Engine integration is not implemented. The planned seam is the `Backend` interface in `apps/dashboard/src/lib/backend.ts`. `apps/dashboard/src/lib/remote-backend.ts` implements the sign-in, account and update methods against the server API. Its device, session, stream, guest link, user, service and backup methods are stubs that report that nothing is connected, and `main.tsx` connects it with `authOnly: true` so the session page keeps showing its placeholder.

The page loads real data through `hydrate()` in `src/lib/store.ts`, which accepts any subset of state, and never guesses device status. The data shapes are in `src/lib/types.ts`.

When code that talks to the engine exists, it will live in a new package, `packages/engine-client`, and the dashboard's `Backend` implementation will call it. That package does not exist yet. How the engine is built, packaged and updated is covered in [engine.md](engine.md).
