# Dashboard

The Remote web dashboard. The page in `src/` is a Preact app that runs `@cloudflare/kumo` through `preact/compat`. The server in `server/` is a same-origin Node server that serves the built page and the sign-in and update API. Design follows the Kumo system, with Inter as the typeface.

For commands see [development](../../docs/development.md), for environment variables [configuration](../../docs/configuration.md), and for the auth model [security](../../docs/security.md).

## Structure

```text
build.mjs         esbuild and Tailwind v4 build, --serve for development
server/           main, app, http, store, auth, activity, devices, invites, oidc, password, totp, pending, reset, settings, update, update-trust
src/lib/          backend (interface), remote-backend, store, router, types
src/pages/        sign-in, devices, device, sessions, session, history, users, settings, account, connect
src/components/   shell, dialogs, command palette, update
```

The build bundles each page into its own chunk, drops unused Phosphor icon weights, and lets Tailwind scan only the Kumo files that end up in the bundle. There is no router or state library: `src/lib/router.tsx` is a small History API router and `src/lib/store.ts` a single external store. Theme and list motion come from [`packages/ui`](../../packages/ui), release logic from [`packages/shared`](../../packages/shared). Any element with `data-motion-list` animates rows as they are added or removed. `Card` and every `Table.Body` have it.

## Sign-in and first run

While no account exists, `/sign-in` offers Create your account with a passkey or a password, and the creator becomes the owner. Methods are managed under Account, Authentication. Edit profile changes name and email, and email is required once a password is set. Locked out: see [account recovery](../../docs/security.md#account-recovery).

## Connecting real data

The app ships with no data, and every screen shows an empty state until data is loaded.

1. Load data with `hydrate()` from `src/lib/store.ts`. It takes any subset of state, such as `me`, `devices`, `sessions`, `users`, `guestLinks`, `events`, `history`, `services`, `releases`, `hostInfo`, `backups` and `server`. Device status always comes from here.
2. Implement `Backend` from `src/lib/backend.ts` and pass it to `connectBackend()` in `src/main.tsx`. `src/lib/remote-backend.ts` implements sign-in, account and update calls and reports that nothing is connected for the rest. It is connected with `authOnly: true`. Drop that option once devices and streaming are implemented, so the session page stops showing its placeholder.
3. Stream statistics go into `streamStats[deviceId]` through `hydrate()`.

Data shapes are in `src/lib/types.ts`. Until a backend is connected, actions show "No backend is connected yet". Pins and per-device stream preferences are stored in the browser's localStorage. The engine is the intended source of device and stream data, see [architecture](../../docs/architecture.md#where-the-engine-attaches).
