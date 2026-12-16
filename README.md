<p align="center">
  <img src="docs/assets/useremote-wordmark.svg" alt="useremote" width="320">
</p>

<p align="center">
  <a href="https://github.com/useremote/remote/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/useremote/remote/ci.yml?branch=dev&label=ci&style=flat-square"></a>
  <a href="https://github.com/useremote/remote/actions/workflows/security.yml"><img alt="Security scans" src="https://img.shields.io/github/actions/workflow/status/useremote/remote/security.yml?branch=dev&label=security&style=flat-square"></a>
  <a href="https://github.com/useremote/remote/actions/workflows/release.yml"><img alt="Release build" src="https://img.shields.io/github/actions/workflow/status/useremote/remote/release.yml?label=release%20build&style=flat-square"></a>
  <a href="https://github.com/useremote/remote/commits/dev"><img alt="Last commit" src="https://img.shields.io/github/last-commit/useremote/remote/dev?style=flat-square"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue?style=flat-square"></a>
  <br>
  <img alt="Top language" src="https://img.shields.io/github/languages/top/useremote/remote?style=flat-square">
  <img alt="TypeScript" src="https://img.shields.io/badge/typescript-dashboard-3178C6?style=flat-square&logo=typescript&logoColor=white">
  <img alt="Rust" src="https://img.shields.io/badge/rust-host%20app-DEA584?style=flat-square&logo=rust&logoColor=black">
  <img alt="C++" src="https://img.shields.io/badge/c%2B%2B-engine-00599C?style=flat-square&logo=cplusplus&logoColor=white">
  <img alt="Node 26" src="https://img.shields.io/badge/node-26-5FA04E?style=flat-square&logo=nodedotjs&logoColor=white">
  <img alt="Host platform: Windows" src="https://img.shields.io/badge/host-windows-0078D4?style=flat-square">
</p>

<p align="center">
  <b>Self-hosted remote desktop: your own dashboard, your own computers, your own rules.</b>
</p>

<p align="center">
  <a href="#what-it-is">What it is</a> |
  <a href="#features">Features</a> |
  <a href="#architecture">Architecture</a> |
  <a href="#quick-start">Quick start</a> |
  <a href="#documentation">Documentation</a> |
  <a href="#streaming-engine-and-attribution">Engine</a> |
  <a href="#license">License</a>
</p>

---

## What it is

**Remote** is a self-hosted remote desktop product made of three parts:

- **Dashboard.** A web app and Node server you run yourself. It lists your computers, decides who may connect and how, and relays the stream to a browser.
- **Host app.** A Windows desktop app (Tauri 2 and Rust) that runs on each computer you want to reach. The person at that computer can always narrow what the dashboard allows.
- **Engine.** A headless C++ capture and encode process, a fork of [Moonlight Web](https://github.com/linckosz/moonlight-web), that the host app starts only while someone is streaming.

The host app connects **out** to the dashboard over an authenticated WebSocket, so the computers need no inbound ports. The dashboard relays video, audio and checked input between the host and the viewer's browser.

## Features

**Sign-in and accounts**

- **Owner account** created on first run, signed in with a **passkey**, a **password**, an **authenticator app** or **OpenID Connect** single sign-on. Locked out? A one-command [account recovery](docs/security.md#account-recovery) exists.
- **Invitations bound to an email address.** The invited person signs in with an emailed one-time code for that verified address, the owner approves the claimed account, and access can expire after a set number of hours. **There are no guest links** and no access without an account.
- **Browser sessions** list every browser a person is signed in on, and each can be signed out.

**Connecting**

- **Connect access modes.** Choose **Full Access**, **User Access** or **View Only** for each connection, up to your own maximum. The dashboard lowers a mode to what the host computer allows, and checks every input line again on the host.
- **Permissions per person and per device.** Input, administrator windows, displays, sound, clipboard and files, with device privacy switches, per-person grants, **temporary overrides** and optional **owner approval of each stream** from someone else.
- **Streaming controls.** Resolution, frame rate, bitrate, codec (AV1, HEVC, H.264, chosen from what the host's encoder and your browser decode), HDR and 4:4:4 where supported, and a live **monitor switch** without reconnecting. **Adapt to the connection** steps quality down and up and reconnects briefly.
- **Engine statistics.** An overlay shows capture and encode rates, drop counters, encode time and host-side input-to-encode time. The owner sees them, and the host shares them only with Share system details on.
- **Custom shortcuts.** Bind a local key (F2, F4, F7 to F9, Scroll Lock, Pause) to a combination such as Alt+Tab, Win+D or Ctrl+Alt+Del. The shortcut reference lists them.
- **Native touch (opt-in).** Send each finger, up to 10, to the computer as its own touch screen instead of mouse emulation. A host that does not report support keeps emulation.
- **Audio, clipboard and file transfer.** Stream sound with a per-browser volume and mute, choose all audio, the focused app or one app, share clipboard text (up to 64 KB), and send files (up to 256 MB) with the person at the computer in control of what leaves.
- **Viewer settings backup.** Export and import your portable viewer preferences as a small JSON file.

**Operating computers**

- **Remote terminal.** The **owner only** can open one PowerShell terminal on a computer that allows it, behind a **step-up re-verification** (a fresh sign-in within five minutes), a single-use ticket and strict input and output limits. Nothing typed or shown is kept.
- **Power controls.** Restart, Sleep and Shut down, each allowed separately on the computer, with a confirmation and an audit record.
- **Wake-on-LAN through a peer relay.** Another Remote computer on the same network sends the magic packet, or the dashboard itself when it shares the network (`REMOTE_WAKE_DIRECT=1`).
- **Health.** Each host reports capture state, uptime, load, displays, encoders, network adapters and versions, and the dashboard shows only what a host shares.

**Records and safety**

- **Activity and security history.** Session history, activity events and a separate **security audit** that is never pruned, including refused sign-ins, pairing, invitations, history deletions, power requests and terminal use.
- **Host controls.** **Emergency lock**, **Disconnect now**, a viewer allow list, notifications and a notification area icon. Widening any limit is refused while a dashboard link is up.
- **Updates.** Both apps check GitHub releases and offer only releases whose manifest is signed with your **Ed25519** key. The host app downloads, verifies and runs the installer. The dashboard shows the update to the owner, who updates the deployment.

## Architecture

```text
Browser (Preact + Kumo)  --HTTPS-->  Reverse proxy  --HTTP-->  Dashboard server (Node)
                                                                   ^
                                                                   | WSS /api/enroll, /api/host
                                                                   |
                                          Host app (Tauri + Rust)  --stdin/stdout-->  remote-engine.exe
```

| Part | Path | Role |
| --- | --- | --- |
| Dashboard page | `apps/dashboard/src` | Preact app using `@cloudflare/kumo` |
| Dashboard server | `apps/dashboard/server` | Sign-in, devices, permissions, invitations, relay, history and update API on one origin |
| Host app | `apps/desktop` | Tauri 2 shell: Rust in `src/`, window UI in `ui/` |
| Shared packages | `packages/ui`, `packages/shared`, `packages/engine-client` | Theme and list motion, release and wire-format logic, engine protocol helpers |
| Engine | `engine/` | Git submodule of [useremote/remote-engine](https://github.com/useremote/remote-engine) |
| Deployment examples | `deploy/` | Caddyfile, loopback patch and settings example for a stock Moonlight Web instance |

More in [docs/architecture.md](docs/architecture.md).

## Quick start

The engine has nested submodules, so clone recursively. You need **Node 26**.

```sh
git clone --recurse-submodules https://github.com/useremote/remote.git
cd remote
npm ci
npm run build
npm run dashboard          # http://localhost:5173
```

Open `/sign-in` and create the owner account. To run a host, use **Windows** with Visual Studio Build Tools (C++ workload), CMake, the WebView2 runtime and rustup, then:

```sh
npm run host               # builds the engine, the window UI and the host app
npm run host -- --installer   # per-user NSIS installer
```

In the host app choose **Pair**. Enter the code it shows in **Add device** in the dashboard, or choose **Pair on this device** to confirm in the browser, then choose **Start**. If the app hasn't found the dashboard, choose **Enter a code from the dashboard** in the pair dialog and enter the code **Add device** shows, such as `remote.example.com/K7QM2-XPA4R`. Full commands, tests and CI are in [docs/development.md](docs/development.md).

| Command | Purpose |
| --- | --- |
| `npm ci` | Install all workspaces |
| `npm run check` | Type-check the dashboard page and server and the desktop UI |
| `npm run build` | Build both UIs |
| `npm run dashboard` | Dashboard dev server with rebuild on change |
| `node --test apps/dashboard/server/*.test.ts` | Dashboard server tests |

## Configuration

The dashboard reads environment variables such as `REMOTE_ORIGIN`, `REMOTE_SMTP_URL` and `REMOTE_RELEASE_PUBLIC_KEY`. Put it behind a TLS-terminating proxy for real use. Every variable, the host app's settings files and the deployment examples are in [docs/configuration.md](docs/configuration.md). The engine's stream settings and the invitation contract are in [docs/settings.md](docs/settings.md).

## Security

The dashboard binds to loopback by default, requires a server-side session on every API route outside sign-in, enforces same-origin requests and sets a strict content security policy. The host app stores its credential in Windows Credential Manager and applies its own limits to every request. Details, trust boundaries and known limitations are in [docs/security.md](docs/security.md). It describes what the code does today and is not an audit.

## Documentation

- [Architecture](docs/architecture.md)
- [Development](docs/development.md)
- [Configuration](docs/configuration.md)
- [Settings and invitations](docs/settings.md)
- [Security](docs/security.md)
- [Streaming engine](docs/engine.md)
- [Dashboard app](apps/dashboard/README.md)
- [Host app](apps/desktop/README.md)

## Streaming engine and attribution

The engine is the headless `remote-engine.exe`, built from the `engine/` submodule, a fork of **[Moonlight Web](https://github.com/linckosz/moonlight-web)** by **Bruno Martin**. The fork keeps upstream's protocol libraries and native capture backend and removes the listener, web assets, account database and tray: Remote owns sign-in, pairing and authorization. A daily workflow keeps an `upstream-sync` branch of the fork current, and a person reviews each merge. See [docs/engine.md](docs/engine.md).

Moonlight Web and the engine are licensed **GPL-3.0**, and the copyright notice in `engine/COPYRIGHT` asks forks and redistributions to keep it and credit the author. Whether shipping the engine in one installer with the host app forms a combined work under the GPL is unresolved, see [docs/engine.md](docs/engine.md#licensing).

## License

Original Remote code is **MIT** licensed, see [LICENSE](LICENSE). The engine and `deploy/moonlight-web-loopback.patch`, which is derived from engine source, are **GPL-3.0** and stay under their own licenses.
