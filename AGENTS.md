# Agent instructions

Remote Connect is the Windows app on each PC you control with Remote, a self-hosted remote desktop. Read `README.md` first and `docs/` for detail.

## Layout

- The app is the repository root: Rust in `src/`, its window in `view/`, the `remote-connect` command in `cli/`, the permission prompt service in `helper/`. `docs/architecture.md` lists the files.
- `engine/` is a Git submodule of `useremote/engine`, pinned to one commit.
- The dashboard and server are in [useremote/server](https://github.com/useremote/server).

## Rules

- `kumo/`, `crates/remote-ui`, `crates/update` and `protocol/` are byte for byte the same in useremote/server. Change both repositories, see `protocol/README.md`.
- `protocol/` holds what the two apps must agree on. Change it together with the code that uses it.
- Don't edit files in `engine/` outside an engine task. See `docs/engine.md`.
- Installed copies update in place. Never change the app id, install folder, registry names, data files or the product id `remote`.
- The engine is GPL-3.0. Original Remote code is MIT, and third-party code keeps its own license.
- Engine and upstream pull requests are reviewed by a person and never merged automatically.
- Never commit settings or credentials.

## Commands

Run from the repository root after `git submodule update --init --recursive` and `npm ci`.

- `cargo test --locked` tests the app. Run it in `view/`, `cli/`, `helper/` and `crates/*` too when they change.
- `npm run check` type-checks the scripts.
- `npm run build` builds the app with the engine, and `npm run build -- --installer` the installer.

Never run a built installer or `helper/smoke-service.mts` on a computer someone uses. CI runs both.

## Design

All UI follows the Kumo design system through the Rust port in `kumo/`. The theme is in `crates/remote-ui`. Don't redesign when moving or refactoring code. Write UI copy without dot separators, bullets or em dashes as text separators.

## Documentation

- English, short and plain. No emojis, screenshots or community sections. Badges only in the README header.
- The README, `docs/`, `SECURITY.md`, `CONTRIBUTING.md` and this file have the same structure in useremote/connect, useremote/server and useremote/engine. Keep it.
- Each topic has one page in `docs/`. Link to it instead of repeating it, and list new pages in `docs/README.md`.
- A page starts with a title and one or two sentences on what it covers.
