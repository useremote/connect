<p align="center"><img src="docs/assets/useremote-wordmark.svg" alt="useremote" width="320"></p>

<p align="center">
  <a href="https://github.com/useremote/connect/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/useremote/connect?label=release&style=flat-square"></a>
  <a href="https://github.com/useremote/connect/actions/workflows/ci.yml"><img alt="Build" src="https://img.shields.io/github/actions/workflow/status/useremote/connect/ci.yml?branch=main&label=build&style=flat-square"></a>
  <a href="https://github.com/useremote/connect/actions/workflows/security.yml"><img alt="Security" src="https://img.shields.io/github/actions/workflow/status/useremote/connect/security.yml?branch=main&label=security&style=flat-square"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-97CA00?style=flat-square"></a>
</p>

<p align="center"><b>Remote Connect</b> lets you control a Windows PC from your browser, through a server you run yourself.</p>

<p align="center">
  <a href="https://github.com/useremote/connect/releases/latest/download/Remote-Connect-Setup-x64.exe"><img alt="Download Remote Connect" src="https://img.shields.io/badge/Download-Remote%20Connect-0B62D6?style=for-the-badge"></a>
  &nbsp;
  <a href="https://discord.gg/sgU958CkMJ"><img alt="Join the Discord server" src="https://img.shields.io/badge/Join-Discord-5865F2?style=for-the-badge&logo=discord&logoColor=white"></a>
</p>

---

## What it does

- Shows every display of this PC in your browser, with sound.
- Copies and pastes, transfers files and opens a terminal, when this PC allows it.
- Restarts, sleeps, shuts down and wakes the PC from the dashboard.
- Adds a virtual display to a PC with no monitor.
- Shows who is connected, and can ask you before each connection or block them all.
- Needs no open ports, because the PC connects out to your server.

## Get started

1. Install [Remote Server](https://github.com/useremote/server) on a computer that stays on, and create your account in its dashboard.
2. [Download Remote Connect](https://github.com/useremote/connect/releases/latest/download/Remote-Connect-Setup-x64.exe) on the PC you want to control, and install it. Windows may warn you, because the installer isn't code-signed yet.
3. In the dashboard, choose **Add device** and copy the pairing code.
4. In Remote Connect, choose **Pair** and paste the code.
5. When the PC shows as online in the dashboard, choose **Connect**.

## Commands

```sh
remote-connect status        # show who is connected
remote-connect pair <code>   # pair with your dashboard
remote-connect stop          # disconnect everyone and let nobody connect
remote-connect start         # let people connect again
remote-connect update        # check for a new version
```

All commands are in [docs/commands.md](docs/commands.md).

## The three parts

| Part | What it does |
| --- | --- |
| [Remote Connect](https://github.com/useremote/connect) | Goes on each Windows PC you want to control |
| [Remote Server](https://github.com/useremote/server) | Runs your dashboard on one computer that stays on |
| [Remote Engine](https://github.com/useremote/engine) | Captures and streams the screen, included in Remote Connect |

## Documentation

- [Getting started](docs/getting-started.md): install, pair and connect
- [Commands](docs/commands.md): control it from a terminal
- [Configuration](docs/configuration.md): settings and files
- [Troubleshooting](docs/troubleshooting.md): fix common problems
- [Architecture](docs/architecture.md): how it works
- [Security](docs/security.md): what it protects and what it doesn't
- [Development](docs/development.md): build, test and release

## Credits

Remote's interface follows [Kumo](https://kumo-ui.com), the open source design system by [Cloudflare](https://www.cloudflare.com). This app uses our Rust version of its components, in `kumo/`. Cloudflare's own dashboard also shaped how Remote is laid out and how it behaves. Thank you to everyone who works on it.

Cloudflare doesn't make or endorse Remote.

## License

Remote Connect is [MIT](LICENSE) licensed. It includes Remote Engine, a fork of [Moonlight Web](https://github.com/linckosz/moonlight-web) by Bruno Martin, under GPL-3.0. See [licensing](docs/engine.md#licensing).
