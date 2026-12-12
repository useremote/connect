# Remote dashboard

Remote?s web control panel uses Kumo components and Inter. Its design reference is the ?Relay ? OLED ? Features? page in Figma.

## Stack

- **Preact with `preact/compat`** runs `@cloudflare/kumo` in place of React, at about two thirds of React's size.
- **esbuild** bundles the JS and splits each page into its own chunk. **Tailwind v4** builds the CSS.
- There is no router or state library. `src/lib/router.tsx` is a small History API router and `src/lib/store.ts` is a single external store.
- The build drops the Phosphor icon weights that are never used. Tailwind scans only the Kumo files that end up in the bundle.
- `index.html` sets a strict CSP: `script-src 'self'` and `style-src 'self'`, with no inline scripts or styles.

## Commands

```sh
npm install
npm run dev     # rebuilds on change, http://localhost:5173
npm run build   # production build in dist/, prints sizes
npm run check   # type-check
```

## Connecting real data

The app ships with no data. Every screen shows an empty state until real data is loaded.

1. **Load data with `hydrate()`** from `src/lib/store.ts`. It takes any subset of state: `me`, `devices`, `sessions`, `users`, `guestLinks`, `events`, `history`, `passkeys`, `services`, `update`, `hostInfo`, `backups`, `backupSettings` and `server`. Call it at startup, and again whenever something changes (a device goes online, a session starts). Device status always comes from here; the UI never guesses it.
2. **Implement `Backend`** in `src/lib/backend.ts` and call `connectBackend(impl)` before render in `src/main.tsx`. The interface covers device actions (wake, restart, power, pair, remove), connecting and streaming (`connect` reports the waking, approval and connecting phases; `mountStream` renders the remote screen into the session page), access (guest links, invites, roles, passkeys, sign-in), and server settings, services and backups.
3. **Sign-in.** Nobody can see anything but the sign-in page until someone is signed in. At startup the app calls `backend.restoreSession()`; resolve it with the signed-in user (`Me`) if a session cookie or token is still valid, or `null`. `backend.signIn()` must resolve with the user. After signing in, people land on the page they first asked for.
4. **Stream statistics** go into `streamStats[deviceId]` through `hydrate()`, if the stream client reports them.

The data shapes are in `src/lib/types.ts`. Until a backend is connected, every action shows "No backend is connected yet" instead of pretending to succeed. Pins and per-device stream preferences are stored in the browser's localStorage.

## Serving behind the gateway

`dist/` is a static single-page app. The gateway needs to:

1. Serve `dist/assets/*` with long cache headers (the file names are hashed).
2. Fall back to `dist/index.html` for every other path that isn't `/mesh/`, `/luminal/` or `/moonlight/`.
3. Allow the CSP in `index.html`. If the gateway sets its own CSP header, it must include `script-src 'self'` and `style-src 'self'`.

The links inside the app already pass `/mesh/`, `/luminal/` and `/moonlight/` through to the gateway instead of handling them in the app router.
