<p align="center"><img src="docs/assets/useremote-wordmark.svg" alt="useremote" width="320"></p>

<p align="center">
  <a href="https://github.com/useremote/connect/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/useremote/connect?label=release&style=flat-square"></a>
  <a href="https://github.com/useremote/connect/actions/workflows/ci.yml"><img alt="CI workflow" src="https://img.shields.io/github/actions/workflow/status/useremote/connect/ci.yml?branch=main&label=build&style=flat-square"></a>
  <a href="https://github.com/useremote/connect/actions/workflows/security.yml"><img alt="Security workflow" src="https://img.shields.io/github/actions/workflow/status/useremote/connect/security.yml?branch=main&label=security%20scans&style=flat-square"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-97CA00?style=flat-square"></a>
  <a href="https://github.com/useremote/connect/commits/main"><img alt="Last commit" src="https://img.shields.io/github/last-commit/useremote/connect/main?style=flat-square"></a>
  <img alt="Language: Rust" src="https://img.shields.io/badge/language-Rust-B7410E?style=flat-square">
  <img alt="Platform: Windows" src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat-square">
  <a href="https://github.com/useremote/engine"><img alt="Engine: useremote/engine" src="https://img.shields.io/badge/engine-useremote%2Fengine-8957E5?style=flat-square"></a>
</p>

<p align="center">
  <em><b>Remote Connect</b> goes on each Windows PC you want to control from a browser, through a <b>server you run yourself</b>.</em>
</p>

<p align="center">
  <a href="https://github.com/useremote/connect/releases/download/v1.0.0/Connect-Setup-1.0.0-x64.exe"><img alt="Download Remote Connect" src="https://img.shields.io/badge/Download-Remote%20Connect-0B62D6?style=for-the-badge"></a>
</p>

<p align="center">
  It needs <a href="https://github.com/useremote/server"><b>Remote Server</b></a>, which goes on one computer that stays on.
</p>

---

## What it is

Remote is a self-hosted remote desktop. Remote Connect is its Windows app: it pairs the PC with your server, captures the screen and sound while someone is connected, and passes on their keyboard and mouse. It connects **out** to the server, so the PC needs no open ports.

The person at the PC can always narrow what the dashboard allows.

- Share every display, with sound, and switch between them while connected.
- Copy and paste, send files, and open files or a PowerShell terminal in the browser, when this PC allows it.
- Restart, sleep, shut down and wake the PC from the dashboard.
- Add a virtual display to a PC with no monitor.
- See who is connected and end their connection, ask before each one, or block them all.
- Set the most anyone may do on this PC: View only, Control or Administrative.

## Set up

1. Install and open [Remote Server](https://github.com/useremote/server) on a computer that stays on, and create the owner account in its dashboard.
2. Install Remote Connect on the PC you want to control.
3. In the dashboard choose **Add device**. On that PC choose **Pair on this device**, or copy the pairing code and paste it under **Pair** in Remote Connect.
4. Select **Start**. The PC shows as online in the dashboard.

Remote Connect checks for signed updates by itself. The installer isn't code-signed yet, so Windows may warn when you first run it.

## Build from source

You need Windows with Visual Studio Build Tools (C++ workload), rustup and Node 26.

```sh
git clone --recurse-submodules https://github.com/useremote/connect.git
cd connect
npm ci
npm run build                  # the app, with the engine beside it
npm run build -- --installer   # the installer
```

Tests, release channels and CI are in [docs/development.md](docs/development.md).

## Layout

| Path | Contents |
| --- | --- |
| `src/` | The app: state, commands, the link to the server and this PC's own limits |
| `view/` | Its window, drawn natively |
| `helper/` | The optional service that answers Windows permission prompts remotely |
| `engine/` | The streaming engine, a Git submodule of [useremote/engine](https://github.com/useremote/engine) |
| `crates/`, `kumo/` | The updater and window components, shared with Remote Server |
| `protocol/` | What Remote Connect and Remote Server must agree on |
| `scripts/` | The build and release scripts |

## Documentation

- [The app](docs/app.md)
- [Configuration](docs/configuration.md)
- [Permission prompts](docs/uac.md)
- [Security](docs/security.md)
- [Architecture](docs/architecture.md)
- [Development](docs/development.md)
- [Streaming engine](docs/engine.md)

## Engine and license

The engine is a fork of **[Moonlight Web](https://github.com/linckosz/moonlight-web)** by **Bruno Martin**, under **GPL-3.0**. Its copyright notice asks forks and redistributions to keep it and credit the author. The app starts it as a separate program, only while someone is connected.

Remote Connect's own code is **MIT** licensed, see [LICENSE](LICENSE). Whether shipping the engine in one installer with the app forms a combined work under the GPL is unresolved, see [docs/engine.md](docs/engine.md#licensing).
