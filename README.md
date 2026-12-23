<p align="center"><img src="docs/assets/useremote-wordmark.svg" alt="useremote" width="320"></p>

<p align="center">
  <a href="https://github.com/useremote/remote/releases/latest"><img alt="Remote Connect release" src="https://img.shields.io/github/v/release/useremote/remote?filter=connect-v*&label=release&style=flat-square"></a>
  <a href="https://github.com/useremote/remote/actions/workflows/ci.yml"><img alt="CI workflow" src="https://img.shields.io/github/actions/workflow/status/useremote/remote/ci.yml?branch=main&label=build&style=flat-square"></a>
  <a href="https://github.com/useremote/remote/actions/workflows/security.yml"><img alt="Security workflow" src="https://img.shields.io/github/actions/workflow/status/useremote/remote/security.yml?branch=main&label=security%20scans&style=flat-square"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-97CA00?style=flat-square"></a>
  <a href="https://github.com/useremote/remote/commits/main"><img alt="Last commit" src="https://img.shields.io/github/last-commit/useremote/remote/main?style=flat-square"></a>
  <img alt="Languages: Rust and TypeScript" src="https://img.shields.io/badge/language-Rust%20%2B%20TypeScript-B7410E?style=flat-square">
  <img alt="Platform: Windows" src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat-square">
  <a href="https://github.com/useremote/remote-engine"><img alt="Engine: remote-engine" src="https://img.shields.io/badge/engine-remote--engine-8957E5?style=flat-square"></a>
</p>

<p align="center">
  <em><b>Remote</b> is a <b>self-hosted remote desktop</b>: control your Windows PCs from any browser, through a server you run yourself.</em>
</p>

<p align="center">
  <a href="https://github.com/useremote/remote/releases/download/connect-v1.0.0/Connect-Setup-1.0.0-x64.exe"><img alt="Download Remote Connect, for each PC you want to control" src="https://img.shields.io/badge/Download-Remote%20Connect-0B62D6?style=for-the-badge"></a>
  &nbsp;
  <a href="https://github.com/useremote/remote/releases/download/server-v1.0.0/Server-Setup-1.0.0-x64.exe"><img alt="Download Remote Server, for one computer that stays on" src="https://img.shields.io/badge/Download-Remote%20Server-6E40C9?style=for-the-badge"></a>
</p>

<p align="center">
  <b>Remote Connect</b> goes on each PC you want to control. <b>Remote Server</b> goes on one computer that stays on.
</p>

---

## What it is

**Remote** is a self-hosted remote desktop product made of three parts:

- **Dashboard.** A web app and Node server you run yourself. It lists your computers, decides who may connect and how, and relays the stream to a browser.
- **Remote Connect.** A Windows desktop app (Rust, with a native Kumo window) that runs on each computer you want to reach. The person at that computer can always narrow what the dashboard allows.
- **Engine.** A headless C++ capture and encode process, a fork of [Moonlight Web](https://github.com/linckosz/moonlight-web), that the host app starts only while someone is streaming.

The host app connects **out** to the dashboard over an authenticated WebSocket, so the computers need no inbound ports. The dashboard relays video, audio and checked input between the host and the viewer's browser.

## Install

Two kinds of computer: **the server**, one that stays on (usually at home), and **each Windows computer you want to control**. Each app has its own [releases](https://github.com/useremote/remote/releases).

1. On the server, install [**Remote Server**](https://github.com/useremote/remote/releases/download/server-v1.0.0/Server-Setup-1.0.0-x64.exe), open it, choose **Start Remote Server**, then **Done**. To use it from other computers at home, open Settings, turn on **Let devices on my home network connect directly** and choose **Save changes**. For access from anywhere, connect [your own domain](docs/server.md).
2. Choose **Open dashboard** and create the owner account. At home the browser warns once about the server's own certificate.
3. On each computer you want to control, install [**Remote Connect**](https://github.com/useremote/remote/releases/download/connect-v1.0.0/Connect-Setup-1.0.0-x64.exe).
4. In the dashboard choose **Add device**. Choose **Pair on this device**, or copy the pairing code and paste it under **Pair** in Remote Connect.

Both apps check for signed updates. Details are in [docs/server.md](docs/server.md).

## Features

- Sign in with a username and password, passkey or security key, with an optional authenticator code.
- Invite users, approve them and choose which devices they may use. See [accounts and invitations](docs/settings.md#accounts-roles-and-invitations).
- Connect to control or only view, switch displays and adjust stream quality. See [streaming settings](docs/settings.md#streaming).
- Browse, upload and download files, and open a PowerShell terminal when permitted. See [host controls](docs/security.md#host-controls).
- Restart, sleep, shut down or wake a device when its settings allow it.
- See who is connected, end connections and review history.

Features set aside for now, such as guest links and single sign-on, are on [the scrapped branch](https://github.com/useremote/remote/tree/scrapped).

## Architecture

```text
Browser (Preact + Kumo)  --HTTPS-->  Reverse proxy  --HTTP-->  Dashboard server (Node)
                                                                   ^
                                                                   | WSS /api/enroll, /api/host
                                                                   |
                                          Host app (Rust)          --stdin/stdout-->  remote-engine.exe
```

| Part | Path | Role |
| --- | --- | --- |
| Dashboard page | `apps/dashboard/src` | Preact app using `@cloudflare/kumo` |
| Dashboard server | `apps/dashboard/server` | Sign-in, devices, permissions, invitations, relay, history and update API on one origin |
| Host app | `apps/desktop` | Rust app: state and commands in `src/`, the native window in `view/` |
| Server app | `apps/server` | The `remote-server` CLI and the native Remote Server app |
| Shared packages | `packages/ui`, `packages/shared`, `packages/engine-client`, `packages/update` | Theme and list motion, release and wire-format logic, engine protocol helpers, the verified updater |
| Native windows | `packages/remote-ui`, `kumo/` | Kumo components in Rust and the pieces both desktop windows share |
| Engine | `engine/` | Git submodule of [useremote/remote-engine](https://github.com/useremote/remote-engine) |

More in [docs/architecture.md](docs/architecture.md).

## Build from source

With **Node 26** (the engine has nested submodules, so clone recursively):

```sh
git clone --recurse-submodules https://github.com/useremote/remote.git
cd remote
npm ci
npm run build
npm run server -- setup
npm run server -- start
```

Remote Connect needs Windows with Visual Studio Build Tools (C++ workload), CMake and rustup:

```sh
npm run host                  # builds the engine and the app
npm run host -- --installer   # per-user installer
```

Commands, tests and CI are in [docs/development.md](docs/development.md).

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
- [Remote Connect](apps/desktop/README.md)

## Streaming engine and attribution

The engine is the headless `remote-engine.exe`, built from the `engine/` submodule, a fork of **[Moonlight Web](https://github.com/linckosz/moonlight-web)** by **Bruno Martin**. The fork keeps upstream's protocol libraries and native capture backend and removes the listener, web assets, account database and tray: Remote owns sign-in, pairing and authorization. A daily workflow keeps an `upstream-sync` branch of the fork current, and a person reviews each merge. See [docs/engine.md](docs/engine.md).

Moonlight Web and the engine are licensed **GPL-3.0**, and the copyright notice in `engine/COPYRIGHT` asks forks and redistributions to keep it and credit the author. Whether shipping the engine in one installer with the host app forms a combined work under the GPL is unresolved, see [docs/engine.md](docs/engine.md#licensing).

## License

Original Remote code is **MIT** licensed, see [LICENSE](LICENSE). The engine is **GPL-3.0** and stays under its own license.
