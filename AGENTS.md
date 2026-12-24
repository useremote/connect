# Agent instructions

Remote Connect is the Windows app on each computer you control with Remote, a self-hosted remote desktop. The dashboard and server are in [useremote/server](https://github.com/useremote/server). Read `README.md` for the layout and `docs/` for detail.

## Layout and boundaries

- The app is the repository root: Rust in `src/`, its window in `view/`, the permission prompt service in `helper/`.
- `kumo/`, `crates/remote-ui`, `crates/update` and `protocol/` are byte for byte the same in useremote/server. Change both repositories, see `protocol/README.md`.
- `protocol/` holds what the two apps must agree on. Change it together with the code that uses it.
- `engine/` is a Git submodule of `useremote/engine`, pinned to one commit. Do not edit files inside it outside an engine task. The engine is GPL-3.0. Original Remote code is MIT, and third-party code keeps its own license.
- Installed copies update in place. Never change the app id, install folder, registry names, data files or the product id `remote`.
- Never commit settings or credentials.

## Engine updates

Upstream changes reach `useremote/engine` through a pull request from `.github/workflows/sync-upstream.yml`. Approved engine commits reach this repository through a pull request from `.github/workflows/update-engine.yml`. Both are reviewed by a person and never merged automatically. See `docs/engine.md`.

## Commands

Run from the repository root after `git submodule update --init --recursive` and `npm ci`.

- `cargo test --locked` tests the app. Run it in `view/`, `helper/` and `crates/*` too when they change.
- `npm run check` type-checks the scripts.
- `npm run build` builds the app with the engine, and `npm run build -- --installer` the installer.

Never run a built installer or `helper/smoke-service.mts` on a computer someone uses. CI runs both.

## Design

All UI follows the Kumo design system through the Rust port in `kumo/`. The theme is in `crates/remote-ui`. Do not redesign when moving or refactoring code. Write UI copy without dot separators, bullets or em dashes as text separators.

## Documentation

English, concise, no emojis, screenshots or community sections. Badges only in the README header. Each topic has one home in `docs/`; link instead of repeating.
