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
  <b>Self-hosted remote desktop</b>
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
- **Remote Host.** A Windows desktop app (Tauri 2 and Rust) that runs on each computer you want to reach. The person at that computer can always narrow what the dashboard allows.
- **Engine.** A headless C++ capture and encode process, a fork of [Moonlight Web](https://github.com/linckosz/moonlight-web), that the host app starts only while someone is streaming.

The host app connects **out** to the dashboard over an authenticated WebSocket, so the computers need no inbound ports. The dashboard relays video, audio and checked input between the host and the viewer's browser.

## Features

- Set up the Owner on first run. Sign in with a username and a password, passkey or security key. Enter an authenticator code when configured.
- Add a computer from **Computers** and follow its pairing progress. Open that computer's settings to share it. See [add and share computers](docs/settings.md#add-and-share-computers).
- Invite people from **People** and approve them after they claim the link. Choose their computers and access; role, extra permissions, computers added later and an end time are under Advanced. See [accounts and invitations](docs/settings.md#accounts-roles-and-invitations).
- Choose **Administrative**, **Control** or **View only** when connecting. Switch displays and adjust stream quality from the toolbar. See [streaming settings](docs/settings.md#streaming).
- Open a device's **Files** tab to browse, upload or download files. Open **Terminal** to start a PowerShell session when permitted. Both use the host link and work without a stream. See [host controls](docs/security.md#host-controls).
- The Owner can restart, sleep, shut down or wake a device when its settings allow it.
- Use **Active connections** to see who is connected now and end your own connection. Use **History** to review past connections and audit events.
- As the Owner, run **Settings > Server > Diagnostics** to test the server and fix what can be fixed from the dashboard. See [diagnostics](docs/settings.md#diagnostics).
- Use the host app's notification area menu to lock or disconnect the computer. Both apps check for signed releases.

## Changes

- Added permanent account IDs, username changes, account deletion and ownership transfer. Existing account data upgrades to schema 4.
- Updated dashboard settings, per-person permissions and the Windows setup walkthrough. Added a Files tab and extended Terminal access to accounts with permission.
- Added automatic reconnection, live quality tuning, hidden-tab handling, color reporting and virtual display controls.
- Archived OIDC/SSO, gaming mode, guest links, Moonlight Web settings, privacy mode, monitor arrangement and the multiple-monitors view on [the scrapped branch](https://github.com/useremote/remote/tree/scrapped). The branch also holds ideas for organizations with multiple owners and multi-use View only invites.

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

Two kinds of computer:

- **The server**: one computer that stays on, usually at home. It runs Remote Server, which serves the dashboard.
- **Each computer you want to control**: runs Remote Host (Windows).

On the server, with **Node 26** installed (the engine has nested submodules, so clone recursively):

```sh
git clone --recurse-submodules https://github.com/useremote/remote.git
cd remote
npm ci
npm run build
npm run server -- setup    # choose: this computer only, your home network, or your own address
npm run server -- start    # prints the dashboard address
```

Open the address it prints and create the owner account. "Your home network" serves HTTPS with its own certificate, so browsers warn once. The Remote Server app (`apps/server/desktop`) does the same with buttons, see [docs/server.md](docs/server.md).

To build Remote Host, use **Windows** with Visual Studio Build Tools (C++ workload), CMake, the WebView2 runtime and rustup, then:

```sh
npm run host               # builds the engine, the window UI and the host app
npm run host -- --installer   # per-user NSIS installer
```

In the dashboard choose **Add device**, and in the host app choose **Pair**. On a home network the host finds the server on its own. Otherwise choose **Enter a code from the dashboard** in the pair dialog and enter the code **Add device** shows, such as `192.168.1.20:5173/K7QM2-XPA4R`. Full commands, tests and CI are in [docs/development.md](docs/development.md).

| Command | Purpose |
| --- | --- |
| `npm ci` | Install all workspaces |
| `npm run check` | Type-check the dashboard page and server and the desktop UI |
| `npm run build` | Build both UIs |
| `npm run dashboard` | Dashboard dev server with rebuild on change |
| `npm run server -- <command>` | The `remote-server` CLI: start, stop, status, setup, diagnose, backups, logs |
| `node --test apps/dashboard/server/*.test.ts` | Dashboard server tests |

## Configuration

Remote Server keeps its settings in `server.json` in the data folder (written by `remote-server setup` and `config set`); environment variables such as `REMOTE_ORIGIN`, `REMOTE_TRUST_PROXY` and `REMOTE_RELEASE_PUBLIC_KEY` still win over it. Every variable, the host app's settings files and the deployment examples are in [docs/configuration.md](docs/configuration.md). The engine's stream settings and the invitation contract are in [docs/settings.md](docs/settings.md).

## Security

The dashboard binds to loopback by default (every interface, over HTTPS, only in `lan` mode), requires a server-side session on every API route outside sign-in, enforces same-origin requests and sets a strict content security policy. The host app stores its credential in Windows Credential Manager and applies its own limits to every request. Details, trust boundaries and known limitations are in [docs/security.md](docs/security.md). It describes what the code does today and is not an audit.

## Documentation

- [Architecture](docs/architecture.md)
- [Development](docs/development.md)
- [Remote Server](docs/server.md)
- [Configuration](docs/configuration.md)
- [Settings and invitations](docs/settings.md)
- [Security](docs/security.md)
- [Streaming engine](docs/engine.md)
- [Dashboard app](apps/dashboard/README.md)
- [Remote Host](apps/desktop/README.md)

## Streaming engine and attribution

The engine is the headless `remote-engine.exe`, built from the `engine/` submodule, a fork of **[Moonlight Web](https://github.com/linckosz/moonlight-web)** by **Bruno Martin**. The fork keeps upstream's protocol libraries and native capture backend and removes the listener, web assets, account database and tray: Remote owns sign-in, pairing and authorization. A daily workflow keeps an `upstream-sync` branch of the fork current, and a person reviews each merge. See [docs/engine.md](docs/engine.md).

Moonlight Web and the engine are licensed **GPL-3.0**, and the copyright notice in `engine/COPYRIGHT` asks forks and redistributions to keep it and credit the author. Whether shipping the engine in one installer with the host app forms a combined work under the GPL is unresolved, see [docs/engine.md](docs/engine.md#licensing).

## License

Original Remote code is **MIT** licensed, see [LICENSE](LICENSE). The engine and `deploy/moonlight-web-loopback.patch`, which is derived from engine source, are **GPL-3.0** and stay under their own licenses.
