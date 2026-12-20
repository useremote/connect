# Agent instructions

Remote is a self-hosted remote desktop product: a desktop host app, a web dashboard, and a streaming engine (Moonlight Web). Read `README.md` for the layout and `docs/` for detail.

## Layout and boundaries

- `apps/dashboard` is the web dashboard: Preact UI in `src/`, Node server in `server/`.
- `apps/desktop` and `apps/server/desktop` are the native Host and Server apps. Each has Rust in `src/` and its window in `view/`, using `packages/remote-ui` and the Kumo port in `kumo/`.
- `packages/ui` holds the shared theme and list motion. `packages/shared` holds shared non-UI logic (release checks). Add to a package only when both apps use the code.
- `engine/` is a Git submodule of `useremote/remote-engine`, pinned to one commit. Do not edit files inside it or apply `deploy/moonlight-web-loopback.patch` outside an engine task. The engine and the loopback patch are GPL-3.0. Original Remote code is MIT, and third-party code keeps its own license.
- The only engine seam today is the `Backend` interface in `apps/dashboard/src/lib/backend.ts`. There is no `engine-client` package yet; create it when real engine communication code exists.
- Deployment examples live in `deploy/`. Never commit settings, credentials, `.data/` or tunnel configuration.

## Engine updates

Upstream changes reach `useremote/remote-engine` through a pull request from `.github/workflows/sync-upstream.yml`. Approved engine commits reach this repository through a pull request from `.github/workflows/update-engine.yml`. Both are reviewed by a person and never merged automatically. See `docs/engine.md`.

## Commands

Run from the repository root after `git submodule update --init --recursive` and `npm ci`.

- `npm run check` type-checks the dashboard (page and server).
- `npm run build` builds the dashboard.
- Run `cargo test --locked` in each desktop app and its `view/` folder.
- `npm run dashboard` starts the dashboard dev server.

## Design

All UI follows the Kumo design system (`@cloudflare/kumo`, real components, never look-alikes) as set out in the user's global instructions. Theme tokens live in `packages/ui/theme.css`. Do not redesign when moving or refactoring code. Write UI copy without dot separators, bullets or em dashes as text separators.

## Documentation

English, concise, no emojis, badges, screenshots or community sections. Each topic has one home in `docs/`; link instead of repeating.
