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
npm run dev            # rebuilds on change; serves the app and auth API on http://localhost:5173
npm run build          # production build in dist/, prints sizes
npm start              # serves dist/ and the auth API (run npm run build first)
npm run reset-passkeys # locked out: remove the account, its sign-in methods and sessions
npm run check          # type-check the app and the server
```

## Sign-in

Cloudflare Access is the first sign-in and is configured outside this repo. Remote's own sign-in is the second. One account (the owner) for now.

- `server/` is a small same-origin TypeScript server (Node runs it directly). It serves `dist/` and the sign-in API: `auth.ts` (routes), `oidc.ts` (single sign-on), `password.ts`, `totp.ts` and `pending.ts` (short-lived prompt state).
- Ways to sign in, all on `/sign-in` and managed in **Account > Authentication**:
  - **Passkeys** and **security keys** (WebAuthn, SimpleWebAuthn), with user verification required. New ones are named like `Passkey 12-12-2026 14:05` unless you name them.
  - **Password** with email, hashed with scrypt, at least 12 characters. After 10 wrong passwords in 15 minutes, password sign-in pauses. Changing it signs out every other browser.
  - **Authenticator app** (TOTP, six digits): once on, a code is asked for after the password. Codes can't be reused.
  - **Single sign-on** (OpenID Connect, code flow with PKCE). Give the provider the redirect URI shown in the Configure dialog, `<REMOTE_ORIGIN>/auth/oidc/callback`. The first single sign-on must come from the account whose email matches your Remote email; after that it's tied to that provider account.
- A sign-in starts a 24-hour server-side session in a `__Host-remote_session` cookie (Secure, HttpOnly, SameSite=Strict). Every other `/api` request needs it and gets 401 without it, whatever Cloudflare headers it carries. POSTs must come from Remote's own origin.
- Everything lives in `.data/auth.json` (mode 600, git-ignored). Passwords and session tokens are stored only as hashes; the authenticator secret and the single sign-on client secret are stored as they are, so keep the file private.

### First visit

While there's no account, `/sign-in` opens in **Create your account**: a name (and email), then **Create with passkey** or **Create with password**. That makes you the owner, signs you in and returns you to the page you first asked for. After that, the ghost button switches between signing in and creating an account, but a second account is refused. Cloudflare Access decides who reaches this page first.

- **Edit profile** in the account menu changes your name and email. Email is required once a password is set.
- Locked out of everything? On the server, `npm run reset-passkeys -- --yes` removes the account and every sign-in method and session, and the next visit offers Create your account again.

### Settings

| Variable | Default | What it does |
| --- | --- | --- |
| `REMOTE_ORIGIN` | `http://localhost:5173` | The address in the browser. Passkeys are bound to its hostname, so set it before creating the passkey. Must be https except on localhost. |
| `REMOTE_PORT` | the origin's port | Port to listen on. |
| `REMOTE_HOST` | `127.0.0.1` | Interface to listen on. |
| `REMOTE_AUTH_FILE` | `.data/auth.json` | Where auth data is kept. |
| `REMOTE_SESSION_HOURS` | `24` | How long a sign-in lasts. |
| `REMOTE_UPDATE_REPO` | `matthmir/remote` | GitHub repository whose releases the update check reads. |
| `REMOTE_UPDATE_TOKEN` | none | GitHub token that can read that repository's releases. Needed while the repository is private; without it the update button shows a warning that says so. |

### Updates

`server/update.ts` compares the `version` in `package.json` with the repository's published, stable releases (tags such as `v1.2.3`) at most every 30 minutes. While a newer release exists, an update button appears right of Settings in the sidebar. It opens every release since this version with its notes, then asks to confirm because the dashboard resets. Installing isn't wired up yet: `POST /api/update/install` answers that it isn't set up, and the page shows that message.

## Shared with the host app

`../shared/` holds what the dashboard and the host app (`../app/ui`) share: `theme.css` (font, OLED palette, icon sizes, scrollbars), `releases.ts` (version comparison and release notes) and `list-motion.ts`. Any element with `data-motion-list` animates rows as they are added or removed: `Card` and every `Table.Body` have it.

## Connecting real data

The app ships with no data. Every screen shows an empty state until real data is loaded.

1. **Load data with `hydrate()`** from `src/lib/store.ts`. It takes any subset of state: `me`, `devices`, `sessions`, `users`, `guestLinks`, `events`, `history`, `passkeys`, `services`, `update`, `hostInfo`, `backups`, `backupSettings` and `server`. Call it at startup, and again whenever something changes (a device goes online, a session starts). Device status always comes from here; the UI never guesses it.
2. **Implement `Backend`** in `src/lib/backend.ts` and call `connectBackend(impl)` before render in `src/main.tsx`. The interface covers device actions (wake, restart, power, pair, remove), connecting and streaming (`connect` reports the waking, approval and connecting phases; `mountStream` renders the remote screen into the session page), access (guest links, invites, roles, passkeys, sign-in), and server settings, services and backups.
3. **Sign-in** is real: `src/lib/remote-backend.ts` implements `restoreSession`, `authStatus`, `signIn`, `verifyCode`, `signOut`, `createAccount`, `updateProfile` and the passkey, password, authenticator and single sign-on methods against the auth API, and `main.tsx` connects it with `connectBackend(remoteBackend, { authOnly: true })`. Its other methods still report that nothing is connected. Drop `authOnly` once devices and streaming are wired in, so the session page stops showing its placeholder.
4. **Stream statistics** go into `streamStats[deviceId]` through `hydrate()`, if the stream client reports them.

The data shapes are in `src/lib/types.ts`. Until a backend is connected, every action shows "No backend is connected yet" instead of pretending to succeed. Pins and per-device stream preferences are stored in the browser's localStorage.

## Serving behind the gateway

Run `npm start` (after `npm run build`) with `REMOTE_ORIGIN` set to the public address, and have the gateway proxy every path that isn't `/mesh/`, `/luminal/` or `/moonlight/` to it. The server serves the hashed assets with long cache headers, falls back to `index.html` for app pages, sets the CSP and handles `/api`. The sign-in needs `/api` on the same origin as the pages.

If the gateway sets its own CSP header, it must still allow `script-src 'self'`, `style-src 'self'` and `connect-src 'self'`.

The links inside the app already pass `/mesh/`, `/luminal/` and `/moonlight/` through to the gateway instead of handling them in the app router.
