# Configuration

## Dashboard server

Read from the environment in `apps/dashboard/server/config.ts`.

| Variable | Default | Effect |
| --- | --- | --- |
| `REMOTE_ORIGIN` | `http://localhost:5173` | Address people open in the browser. Passkeys are bound to its hostname, so set it before creating one. Must be https except for `localhost` |
| `REMOTE_PORT` | `PORT`, then the origin's port, then `5173` | Port to listen on |
| `REMOTE_HOST` | `127.0.0.1` | Interface to listen on |
| `REMOTE_AUTH_FILE` | `apps/dashboard/.data/auth.json` | Stores the account, sign-in methods and sessions. The default path is git-ignored. See [file permissions](security.md#dashboard-server) |
| `REMOTE_SESSION_HOURS` | `24` | Lifetime of a sign-in |
| `REMOTE_TRUST_PROXY` | off | `1` takes the client address for pairing limits from the last `X-Forwarded-For` entry. Set it only behind a proxy that sets that header |
| `REMOTE_SMTP_URL`, `REMOTE_MAIL_FROM` | none | Mail server and sender for invitations and member sign-in codes. Without them, invitations can only be copied and invited people cannot sign in |
| `REMOTE_UPDATE_REPO` | `useremote/remote` | GitHub repository whose releases the update check reads |
| `REMOTE_UPDATE_TOKEN` | `GITHUB_TOKEN`, then none | Token that can read that repository's releases |

The dashboard server caches successful checks for 30 minutes and failed checks for 5 minutes. The next request after the cache expires checks GitHub again. It compares the `version` in `apps/dashboard/package.json` with published, stable releases. For a private repository, the check needs a token with read access. Without one, the dashboard displays an update warning. Set `REMOTE_UPDATE_REPO` to check another repository. `POST /api/update/install` returns 501.

Serve a built dashboard behind a reverse proxy with `REMOTE_ORIGIN` set to the public address. The proxy must keep `/api` on the same origin as the pages. If it adds its own content security policy, that policy must still allow `script-src 'self'`, `style-src 'self'` and `connect-src 'self'`.

Single sign-on is configured in the dashboard under Account, Authentication. The provider needs the redirect URI `<REMOTE_ORIGIN>/auth/oidc/callback`. To link the owner on first sign-in, the provider must return the owner's email and `email_verified: true` in the ID token. Enter a new client secret when changing the issuer or client ID.

## Host app

| Variable | Default | Effect |
| --- | --- | --- |
| `REMOTE_UPDATE_REPO` | `useremote/remote` | GitHub repository whose releases the update check reads |
| `REMOTE_UPDATE_TOKEN` | `GITHUB_TOKEN`, then none | Token that can read that repository's releases |
| `REMOTE_ENGINE` | `remote-engine.exe` beside the app | Absolute path of the engine, for development |
| `REMOTE_ORIGIN` | none | Fixes the dashboard address for one run. The Dashboard dialog is then unavailable |
| `REMOTE_DEFAULT_DASHBOARD` | none | Read when building the app, not at run time. The dashboard address Start uses when none is saved |

On Start the app uses the saved dashboard address, then `REMOTE_DEFAULT_DASHBOARD`. Without either it opens the Dashboard dialog once, filled in with a dashboard it finds on this computer at port 5173. That address is used only after Save, because any program on the computer could answer on that port. `localhost` is saved as `127.0.0.1`, where the dashboard listens. The address is saved to `connection.json` in the app config folder. An http address is accepted only for `localhost` and `127.0.0.1`.

A dashboard on another computer cannot be found automatically, because the host app has no account and must not trust whatever answers on the network. Enter its address once, or build the app with `REMOTE_DEFAULT_DASHBOARD` set to it. After that, the pairing code from Pair is the only thing to enter, in Add device in the dashboard. See [pairing](security.md#pairing-and-device-credentials).

The check runs every 30 minutes against the `version` in `apps/desktop/tauri.conf.json`. The same private-repository behavior applies as in the dashboard. Installing is not implemented: `install_update` returns an error that says so.

The installer from `npm run host -- --installer` puts `Remote.exe` and `remote-engine.exe` in one folder, which is where the app looks for the engine, so `REMOTE_ENGINE` is not needed. The settings below live outside that folder and survive installing, updating and uninstalling. See [development](development.md#windows-installer).

Device name and icon are saved to `device.json` in the app config folder, `%APPDATA%\dev.remote.host\` on Windows. Restore puts the Windows computer name back. The device credential from pairing is not in this folder. It is in Windows Credential Manager as `Remote host/<dashboard address>`. Removing the device in the dashboard deletes it, and the computer is then a new, unpaired device.

## Deployment files

The files in `deploy/` describe a front end for a Moonlight Web instance. They are examples tied to one deployment: replace the hostnames before use, and keep real certificates, keys and settings out of the repository. Nothing in the apps reads them.

`Caddyfile`:

| Variable | Default | Effect |
| --- | --- | --- |
| `GATEWAY_PORT` | `8470` | Listening port, always bound to `127.0.0.1` |
| `GATEWAY_CERT`, `GATEWAY_KEY` | required | Certificate and key for the gateway |
| `MOONLIGHT_ORIGIN_CERT` | required | Engine's local certificate, used to verify its HTTPS origin on `127.0.0.1:8472` |

It redirects the legacy `/moonlight` path to `/`, answers 404 for `/luminal` and `/mesh` and for other hosts, and proxies the configured host to the engine. It removes the `Cf-Access-Jwt-Assertion` header and the `CF_Authorization` cookie before forwarding and sets `Cache-Control: no-store` on responses. Edit the two `host` matchers to your own hostname.

`moonlight-web-settings.json.example` is a settings file for the engine's `--config` option: HTTP on 8471, HTTPS on 8472, native host enabled, WebSocket transport, and internet access, UPnP, session metrics and the update relay turned off. Copy it to a private file and set `domain`.

`moonlight-web-loopback.patch` changes the engine's HTTP and HTTPS listeners from all interfaces to loopback so only processes on the same machine can reach them directly. It applies to the engine source and is GPL-3.0, see [engine.md](engine.md#licensing). Apply it only when building the engine for this kind of deployment.
