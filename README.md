<img src="docs/assets/logo.svg" width="64" alt="Remote">

# Remote

Remote is a self-hosted remote desktop product. It has a host app that runs on the computer you want to reach, a web dashboard that lists devices and manages access, and a streaming engine based on [Moonlight Web](https://github.com/linckosz/moonlight-web) that carries the desktop to a browser.

The Windows host launches the headless engine for each authorized stream. The dashboard relays video, audio and permitted input over authenticated WebSockets.

## Contents

- [Status](#status)
- [Repository layout](#repository-layout)
- [Getting started](#getting-started)
- [Development](#development)
- [Streaming engine](#streaming-engine)
- [Security](#security)
- [Documentation](#documentation)
- [License and attribution](#license-and-attribution)

## Status

| Area | State |
| --- | --- |
| Dashboard sign-in (passkey, password, authenticator app, OpenID Connect) | Implemented |
| Dashboard release check against signed GitHub releases | Implemented. The owner updates the deployment, the dashboard cannot install itself |
| Dashboard devices, streaming, invitations and access levels | Implemented |
| Guest links | Disabled |
| Host app window, device name and icon, health, verified update install | Implemented |
| Host app connection, pairing by code and automatic reconnection | Implemented |
| Streaming engine integration | Implemented, Windows only (`remote-engine.exe` from the submodule) |
| Release builds | Manual workflow that builds the Windows installer with the engine and signs the manifest on `main` |

## Repository layout

```text
apps/dashboard/   Web dashboard: Preact and Kumo UI in src/, Node server in server/
apps/desktop/     Host app: Tauri 2, Rust in src/, window UI in ui/
packages/ui/      @remote/ui, shared theme and list motion
packages/shared/  @remote/shared, release version checks
engine/           Git submodule of useremote/remote-engine (Moonlight Web fork)
deploy/           Caddyfile, loopback patch and settings example for the engine
docs/             Documentation
.github/workflows CI, release build, engine update automation
```

## Getting started

The engine has its own nested submodules, so clone recursively:

```sh
git clone --recurse-submodules https://github.com/useremote/remote.git
cd remote
npm ci
npm run build
```

If you cloned without submodules, run `git submodule update --init --recursive`. Building the host installer also builds the pinned engine.

Start the dashboard on `http://localhost:5173` with `npm run dashboard`. Open `/sign-in` and complete setup to create the owner account. The host app needs Windows and the Rust toolchain. See [docs/development.md](docs/development.md).

## Development

Run these from the repository root with Node 26.

| Command | Purpose |
| --- | --- |
| `npm ci` | Install all workspaces |
| `npm run check` | Type-check the dashboard page and server and the desktop UI |
| `npm run build` | Build both UIs |
| `npm run dashboard` | Dashboard dev server with rebuild on change |
| `npm run start -w apps/dashboard` | Serve a built dashboard |

Host app commands, tests and CI are in [docs/development.md](docs/development.md).

## Streaming engine

The engine is the submodule `engine/`, pinned to one commit of [useremote/remote-engine](https://github.com/useremote/remote-engine), an unmodified fork of Moonlight Web. Integration is the next phase. Submodule usage, the update pipeline and licensing questions are in [docs/engine.md](docs/engine.md).

## Security

The dashboard binds to loopback by default and sets a strict content security policy. Session checks protect the API outside the public authentication routes. The host app checks GitHub for updates. Details and known limitations are in [docs/security.md](docs/security.md).

## Documentation

- [Architecture](docs/architecture.md)
- [Development](docs/development.md)
- [Configuration](docs/configuration.md)
- [Streaming engine](docs/engine.md)
- [Security](docs/security.md)
- [Dashboard](apps/dashboard/README.md)
- [Host app](apps/desktop/README.md)

## License and attribution

Original Remote code is MIT licensed, see [LICENSE](LICENSE). The engine is GPL-3.0 and stays in its own repository with its own license. `deploy/moonlight-web-loopback.patch` is derived from engine source and is GPL-3.0.

Moonlight Web is written by Bruno Martin, whose copyright notice asks forks and redistributions to keep it and credit the author. Its README describes it as working with Sunshine, Apollo and other Moonlight-protocol hosts. Whether shipping the engine with the apps forms a combined work under the GPL is unresolved, see [docs/engine.md](docs/engine.md#licensing).
