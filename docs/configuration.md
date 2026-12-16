# Configuration

## Dashboard server

Read from the environment in `apps/dashboard/server/config.ts`.

| Variable | Default | Effect |
| --- | --- | --- |
| `REMOTE_ORIGIN` | `http://localhost:5173` | Address people open in the browser. Passkeys are bound to its hostname, so set it before creating one. Must be https except for `localhost` |
| `REMOTE_PORT` | `PORT`, then the origin's port, then `5173` | Port to listen on |
| `REMOTE_HOST` | `127.0.0.1` | Interface to listen on |
| `REMOTE_AUTH_FILE` | `%LOCALAPPDATA%\Remote\dashboard\auth.json` (Windows), `~/Library/Application Support/Remote/dashboard/auth.json` (macOS), `$XDG_DATA_HOME/remote/dashboard/auth.json` (Linux) | Stores the account, sign-in methods and sessions. The default is outside the checkout, so deleting the dashboard keeps it; delete that folder to remove the data. An existing `apps/dashboard/.data/auth.json` is still used. See [file permissions](security.md#dashboard-server) |
| `REMOTE_SESSION_HOURS` | `24` | Lifetime of a sign-in |
| `REMOTE_TRUST_PROXY` | off | `1` takes the client address from the last `X-Forwarded-For` entry, for pairing limits, the activity log and session details. Set it only behind a proxy that sets that header |
| `REMOTE_SMTP_URL`, `REMOTE_MAIL_FROM` | none | Mail server and sender for optional member sign-in codes. Invitations are shared by link. Password registration and sign-in work without mail. The owner must confirm each recipient's identity before approval. |
| `REMOTE_UPDATE_REPO` | `useremote/remote` | GitHub repository whose releases the update check reads |
| `REMOTE_UPDATE_TOKEN` | `GITHUB_TOKEN`, then none | Token that can read that repository's releases |
| `REMOTE_UPDATE_CHANNEL` | the build's channel, or `stable` | `stable` or `dev`: the release channel to follow until the owner picks one in Settings, General, Updates. The owner's choice is kept in `auth.json` and wins |
| `REMOTE_RELEASE_PUBLIC_KEY` | none | Read at run time. Base64 of the raw 32-byte Ed25519 public key that signs release manifests. Required for Stable releases |
| `REMOTE_RELEASE_MLDSA65_PUBLIC_KEY` | none | Base64 of the raw 1,952-byte ML-DSA-65 public key. When set, both signatures are required. Ed25519 alone provides no post-quantum protection |
| `REMOTE_PRERELEASE_PUBLIC_KEY` | none | Separate 32-byte Ed25519 public key in base64 for Dev. Without it, pre-releases are unavailable |
| `REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY` | none | Separate 1,952-byte ML-DSA-65 public key in base64 for Dev. When set, both signatures are required |
| `REMOTE_ENROLL_SHARE` | `50` | The percentage (1–100) of the 500 waiting pairings that networks' second and later ones may hold together. Each network's first always fits. See [pairing limits](security.md#pairing-and-device-credentials) |
| `REMOTE_DISCOVERY` | off | `1` answers Remote apps on the local network that look for a dashboard (UDP port 47652) with `REMOTE_ORIGIN`, so the owner can pick it instead of typing it. Off by default because it advertises the dashboard to everyone on the network. Only an https origin is advertised; an http one is answered only on this computer. See [LAN discovery](security.md#pairing-and-device-credentials) |
| `REMOTE_WAKE_DIRECT` | off | `1` lets the dashboard server send Wake-on-LAN packets itself, to the computer's subnet broadcast address on UDP ports 9 and 7, when no relay computer is on that network. Set it only when the dashboard runs on the same network as the computers: routers don't forward broadcasts. See [host controls](security.md#host-controls) |

The dashboard server caches successful checks for 30 minutes and failed checks for 5 minutes. The next request after the cache expires checks GitHub again. It compares the dashboard's version (from `dist/build-info.json`, see [release channels](development.md#release-channels)) with published releases of the channels the owner follows. A development build, one not made from a release tag or stamped with `--channel-stamp`, is never offered updates. For a private repository, the check needs a token with read access. Without one, the dashboard displays an update warning. Set `REMOTE_UPDATE_REPO` to check another repository. There is no install route. The check belongs to the owner: `GET /api/update`, `POST /api/update/check` and `PUT /api/update/channel` answer members with 404, like other owner routes, and only the owner sees the update button.

**Optional email sign-in.** Configure the SMTP URL and sender to let members prove their address by emailed code. Without them, code requests return 503. Owners share a seven-day link with an optional address and PIN. Recipients can register with a password, and the owner approves access in Users.

Serve a built dashboard behind a reverse proxy with `REMOTE_ORIGIN` set to the public address. The proxy must keep `/api` on the same origin as the pages. If it adds its own content security policy, that policy must still allow `script-src 'self'`, `style-src 'self'` and `connect-src 'self'`.

Single sign-on is configured in the dashboard under Account, Authentication. The provider needs the redirect URI `<REMOTE_ORIGIN>/auth/oidc/callback`. To link the owner on first sign-in, the provider must return the owner's email and `email_verified: true` in the ID token. Enter a new client secret when changing the issuer or client ID.

## Host app

| Variable | Default | Effect |
| --- | --- | --- |
| `REMOTE_UPDATE_REPO` | `useremote/remote` | GitHub repository whose releases the update check reads |
| `REMOTE_UPDATE_TOKEN` | `GITHUB_TOKEN`, then none | Token that can read that repository's releases |
| `REMOTE_ENGINE` | `remote-engine.exe` beside the app | Absolute path of the engine, for development |
| `REMOTE_ORIGIN` | none | Fixes the dashboard address for one run, ahead of the built-in one. "Use a different dashboard" is then unavailable |
| `REMOTE_POWER_DRY_RUN` | off | Development only. `1` logs accepted restart, sleep and shut down requests without performing them |
| `REMOTE_DASHBOARD_ORIGIN` | none | Read when building the app (`option_env!`), not at run time. The dashboard address built into the app: an https origin, or `http://localhost:<port>`. Pairing then needs only a code, and the app can't be pointed at another dashboard. The release workflow sets it from the repository variable `REMOTE_DASHBOARD_ORIGIN`; `build-host.mjs` refuses an invalid one |
| `REMOTE_RELEASE_PUBLIC_KEY` | none | Read when building the app (`option_env!`), not at run time. The same key as the dashboard's. Without it the app offers no updates |

The release workflow signs `remote-release.json` with both Ed25519 and ML-DSA-65 in protected environments. Stable uses `release` on `main`, and Dev uses `release-prerelease` on `dev`. Set both public variables for desktop builds and dashboard deployments. Keep private keys exclusively in the signing environment. See [release signing](security.md#release-signing).

On the computer, select Pair. The app finds its dashboard in this order: `REMOTE_ORIGIN`, the address built into the app (`REMOTE_DASHBOARD_ORIGIN`), the address saved in connection.json, then dashboards on the local network that have `REMOTE_DISCOVERY=1`. Without any of these, for example a self-built app with no built-in address, choose "Use a different dashboard" in the pair dialog and enter the dashboard's address (or a long `remote-setup:` code from an older dashboard), then confirm the address shown. The origin is public routing information and contains no secret. The host accepts HTTPS and local loopback HTTP, pins localhost to 127.0.0.1 and saves the origin in connection.json.

The app shows a code as `XXXXX-XXXXX`. Either enter it in Add device in the dashboard, or choose Pair on this device: the dashboard opens in the default browser, shows the computer's name, address and the same code, and the owner confirms or denies there. Once the dashboard confirms registration, choose Start to enable capture. Stop disables capture while the control connection keeps checking registration. Use Unpair while connected, or remove the computer in the dashboard. Unpair while the dashboard can't be reached only deletes the credential on this computer, after a confirmation. The dashboard lists the device until you remove it there, and the forgotten credential can no longer connect. See [pairing](security.md#pairing-and-device-credentials).

Session history and activity use a SQLite file beside the configured account file with the suffix `.activity.sqlite`. Keep the directory private and back up both files. Run a single dashboard process per account file. The dashboard shows the latest 500 completed streams and the latest 500 events, plus 100 refused sign-ins listed with them, so refused sign-ins cannot push other events out of the list. Refused sign-ins are deleted after 30 days, and at most 5,000 are kept (see [invitations](security.md#invitations)). Session history and other events are never deleted automatically. An interrupted stream with no recorded end is marked with the restart time as an estimate.

The check runs every 30 minutes against the `version` in `apps/desktop/tauri.conf.json`. The same private-repository behavior applies as in the dashboard. Each signed manifest records the host-to-dashboard protocol (`BRIDGE_PROTOCOL` in `packages/shared/releases.ts`), and the dashboard sends its protocol when the app connects. The app offers only releases with that protocol. Until the dashboard has connected, it offers only releases with its own protocol. Manifests without the field count as protocol 1.

The installer from `npm run host -- --installer` puts `Remote.exe` and `remote-engine.exe` in one folder, which is where the app looks for the engine, so `REMOTE_ENGINE` is not needed. The settings below live outside that folder and survive installing and updating, and uninstalling unless "Delete the application data" is ticked. See [development](development.md#windows-installer).

Device name and icon are saved to `device.json` in the app config folder, `%APPDATA%\dev.remote.host\` on Windows. Restore puts the Windows computer name back. The same folder holds `settings.json` (Start automatically, notifications, Keep running when closed, Share system details, waking others and the viewer allow list), `power.json` (allowed power actions), `terminal.json` (the remote terminal opt-in) and `transfer.json` (clipboard and file transfer opt-ins) and, while the emergency lock is on, `emergency-lock`. A `settings.json` that can't be read counts as the most restrictive settings until one is changed. See [host controls](security.md#host-controls).

Start with Windows writes `"<path>\Remote.exe"` to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, or `"<path>\Remote.exe" --minimized` when Start in the notification area is on. `--minimized` starts Remote without its window if the notification area icon can be created. The device credential from pairing is not in this folder. It is in Windows Credential Manager as `Remote host/<dashboard address>`. Removing the device in the dashboard deletes it, and the computer is then a new, unpaired device.

## Deployment files

The files in `deploy/` describe a front end for a stock Moonlight Web server with its own listeners. Remote's headless `remote-engine.exe` has no listener, so they are not part of the dashboard and host app path. They are examples tied to one deployment: replace the hostnames before use, and keep real certificates, keys and settings out of the repository. Nothing in the apps reads them.

`Caddyfile`:

| Variable | Default | Effect |
| --- | --- | --- |
| `GATEWAY_PORT` | `8470` | Listening port, always bound to `127.0.0.1` |
| `GATEWAY_CERT`, `GATEWAY_KEY` | required | Certificate and key for the gateway |
| `MOONLIGHT_ORIGIN_CERT` | required | Engine's local certificate, used to verify its HTTPS origin on `127.0.0.1:8472` |

It redirects the legacy `/moonlight` path to `/`, answers 404 for `/luminal` and `/mesh` and for other hosts, and proxies the configured host to the engine. It removes the `Cf-Access-Jwt-Assertion` header and the `CF_Authorization` cookie before forwarding and sets `Cache-Control: no-store` on responses. Edit the two `host` matchers to your own hostname.

`moonlight-web-settings.json.example` is a settings file for the engine's `--config` option: HTTP on 8471, HTTPS on 8472, native host enabled, WebSocket transport, and internet access, UPnP, session metrics and the update relay turned off. Copy it to a private file and set `domain`.

`moonlight-web-loopback.patch` changes a Moonlight Web server's HTTP and HTTPS listeners from all interfaces to loopback so only processes on the same machine can reach them directly. It applies to the engine source and is GPL-3.0, see [engine.md](engine.md#licensing). Apply it only when building the engine for this kind of deployment.
