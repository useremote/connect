# Configuration

## Dashboard server

Read by `apps/dashboard/server/config.ts` from `server.json` in the data folder, then from the environment. An environment variable wins over its part of `server.json`. Without `server.json` the server behaves as with the defaults below. Remote Server's CLI and app write `server.json`; see [Remote Server](server.md).

| Variable | Default | Effect |
| --- | --- | --- |
| `REMOTE_ORIGIN` | from `server.json`: `http://localhost:<port>`, `https://<lanAddress>:<port>` or `publicUrl` | Address people open in the browser. Passkeys are bound to its hostname, so set it before creating one. Must be https except for `localhost` |
| `REMOTE_PORT` | `PORT`, then `server.json`'s `port`, then the origin's port, then `5173` | Port to listen on |
| `REMOTE_HOST` | `127.0.0.1`, or in `lan` mode the chosen LAN address plus `127.0.0.1` | Interface to listen on. Setting it replaces both `lan` mode listeners with this one |
| `REMOTE_AUTH_FILE` | `%LOCALAPPDATA%\Remote\dashboard\auth.json` (Windows), `~/Library/Application Support/Remote/dashboard/auth.json` (macOS), `$XDG_DATA_HOME/remote/dashboard/auth.json` (Linux) | Stores the account, sign-in methods and sessions. The default is outside the checkout, so deleting the dashboard keeps it; delete that folder to remove the data. See [file permissions](security.md#dashboard-server) |
| `REMOTE_SESSION_HOURS` | `24` | Lifetime of a sign-in |
| `REMOTE_TRUST_PROXY` | on in `proxy` mode, off otherwise | `1` takes the client address from the last `X-Forwarded-For` entry, for pairing limits, the activity log and session details. Set it only behind a proxy that sets that header. Refused (the server doesn't start) unless the server listens on loopback only. `0` turns it off |
| `REMOTE_UPDATE_REPO` | `useremote/remote` | GitHub repository whose releases the update check reads |
| `REMOTE_UPDATE_TOKEN` | `GITHUB_TOKEN`, then none | Token that can read that repository's releases |
| `REMOTE_UPDATE_CHANNEL` | the build's channel, or `stable` | `stable` or `dev`: the release channel to follow until the Owner or an Admin picks one in Settings > Server > Updates. The saved choice is kept in `auth.json` and wins |
| `REMOTE_RELEASE_PUBLIC_KEY` | none | Read at run time. Base64 of the raw 32-byte Ed25519 public key that signs release manifests. Required for Stable releases |
| `REMOTE_RELEASE_MLDSA65_PUBLIC_KEY` | none | Base64 of the raw 1,952-byte ML-DSA-65 public key. When set, both signatures are required. Ed25519 alone provides no post-quantum protection |
| `REMOTE_PRERELEASE_PUBLIC_KEY` | none | Separate 32-byte Ed25519 public key in base64 for Dev. Without it, pre-releases are unavailable |
| `REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY` | none | Separate 1,952-byte ML-DSA-65 public key in base64 for Dev. When set, both signatures are required |
| `REMOTE_ENROLL_SHARE` | `50` | The percentage (1–100) of the 500 waiting pairings that networks' second and later ones may hold together. Each network's first always fits. See [pairing limits](security.md#pairing-and-device-credentials) |
| `REMOTE_DISCOVERY` | on in `lan` mode (`discovery` in `server.json`), off otherwise | `1` answers Remote Host apps on the local network that look for a dashboard (UDP port 47652) with `REMOTE_ORIGIN`, so the owner can pick it instead of typing it. `0` turns it off. Off by default outside `lan` mode because it advertises the dashboard to everyone on the network. Only an https origin is advertised; an http one is answered only on this computer. See [LAN discovery](security.md#pairing-and-device-credentials) |
| `REMOTE_WAKE_DIRECT` | off | `1` lets the dashboard server send Wake-on-LAN packets itself, to the computer's subnet broadcast address on UDP ports 9 and 7, when no relay computer is on that network. Set it only when the dashboard runs on the same network as the computers: routers don't forward broadcasts. See [host controls](security.md#host-controls) |
| `REMOTE_LOG_FILE` | none | Set by `remote-server start`: the server writes its output to this file with a time and level, rotated at 5 MB |
| `REMOTE_SERVER_MAIN` | `apps/dashboard/server/main.ts` | For the CLI: the dashboard server entry point, for packaged builds |
| `REMOTE_SERVER_NODE`, `REMOTE_SERVER_CLI` | Node from PATH, `apps/server/cli/main.ts` | For the Remote Server app: the Node and CLI it runs |

### server.json

Beside `auth.json`. Validated strictly: an unknown key or a wrong value stops the server with a message naming it, and `remote-server diagnose` offers to reset the file. Missing keys take their defaults.

| Key | Default | Effect |
| --- | --- | --- |
| `schema` | `1` | File format |
| `mode` | `local` | `local` (this computer, http on 127.0.0.1), `lan` (built-in HTTPS on the LAN address and 127.0.0.1 with a self-signed certificate), `proxy` (behind your proxy or tunnel on 127.0.0.1). See [Remote Server](server.md#choosing-how-it-is-reached) |
| `port` | `5173` | Port to listen on |
| `publicUrl` | empty | `proxy` mode, required: the https address people open, with no path |
| `lanAddress` | empty | `lan` mode: the IPv4 address in the dashboard address and the one the server listens on (with 127.0.0.1). Empty uses this computer's main LAN address at each start; setup fills it in |
| `trustProxy` | `true` in `proxy` mode | Client addresses from `X-Forwarded-For`. Refused outside `proxy` mode |
| `discovery` | `true` in `lan` mode | Answer Remote Host's LAN discovery |
| `startup.atSignIn` | `false` | Start Remote Server when the user signs in |
| `startup.minimized` | `true` | At sign-in, start the app in the notification area |
| `startup.keepRunningWhenClosed` | `true` | Closing the app's window keeps it in the notification area |
| `backups.daily` | `true` | One automatic backup a day while the server runs |
| `backups.hour` | `3` | Hour (0 to 23, local time) after which the day's backup runs |
| `backups.keepDays` | `14` | Automatic backups older than this are deleted (1 to 365) |

The dashboard server caches successful checks for 30 minutes and failed checks for 5 minutes. The next request after the cache expires checks GitHub again. It compares the dashboard's version (from `dist/build-info.json`, see [release channels](development.md#release-channels)) with published releases of the configured channels. A development build, one not made from a release tag or stamped with `--channel-stamp`, is never offered updates. For a private repository, the check needs a token with read access. Without one, the dashboard displays an update warning. Set `REMOTE_UPDATE_REPO` to check another repository. There is no install route. Only the Owner and Admins can see update status, check for updates and change the server's update channel. See [update checks](security.md#update-checks).

Serve a built dashboard behind a reverse proxy with `proxy` mode in `server.json`, or `REMOTE_ORIGIN` set to the public address. The proxy must keep `/api` on the same origin as the pages. If it adds its own content security policy, that policy must still allow `script-src 'self'`, `style-src 'self'` and `connect-src 'self'`.

## Host app

| Variable | Default | Effect |
| --- | --- | --- |
| `REMOTE_UPDATE_REPO` | `useremote/remote` | GitHub repository whose releases the update check reads |
| `REMOTE_UPDATE_TOKEN` | `GITHUB_TOKEN`, then none | Token that can read that repository's releases |
| `REMOTE_ENGINE` | `remote-engine.exe` beside the app | Absolute path of the engine, for development |
| `REMOTE_ORIGIN` | none | Fixes the dashboard address for one run, ahead of the saved one. A code from another dashboard is then refused |
| `REMOTE_POWER_DRY_RUN` | off | Development only. `1` logs accepted restart, sleep and shut down requests without performing them |
| `REMOTE_RELEASE_PUBLIC_KEY` | none | Read when building the app (`option_env!`), not at run time. The same key as the dashboard's. Without it the app offers no updates |

The release workflow signs `remote-release.json` with both Ed25519 and ML-DSA-65 in protected environments. Stable uses `release` on `main`, and Dev uses `release-prerelease` on `dev`. Set both public variables for desktop builds and dashboard deployments. Keep private keys exclusively in the signing environment. See [release signing](security.md#release-signing).

On the computer, select Pair. No dashboard address is built into the app, since each self-hoster runs their own. The app finds its dashboard in this order: `REMOTE_ORIGIN`, the address saved in connection.json, then dashboards on the local network that have `REMOTE_DISCOVERY=1`, and shows its own code to enter in Add device. Otherwise choose "Enter a code from the dashboard" and enter the code Add device shows. It carries the dashboard's address as `host[:port]/XXXXX-XXXXX`, such as `remote.example.com/K7QM2-XPA4R` or `localhost:5173/K7QM2-XPA4R`: https is implied, or http for `localhost` and `127.0.0.1`, and any other scheme is written out (`https://localhost:8443/...`). The app asks "Pair with remote.example.com?" before it connects. The code works once, for five minutes, and a new one or closing Add device withdraws it. The origin is public routing information and contains no secret. The host accepts HTTPS and local loopback HTTP, pins localhost to 127.0.0.1 and saves the origin in connection.json.

A dashboard on this network with its own certificate, such as Remote Server in `lan` mode, works without a domain or a certificate Windows trusts. Enter its code, such as `192.168.1.20:8443/K7QM2-XPA4R`: the app proves it knows the code without sending it and remembers the certificate's key (its pin) in connection.json, so later connections accept only that key. When Add device shows **Open in Remote Host**, the `remote-host://pair` link carries the address, code and pin, and the app still asks before pairing. Add device shows the certificate's fingerprint under the code, and Remote Host shows the one it saw under Pairing: they should match. Only https addresses on this network can be pinned: private, link-local and 100.64/10 addresses, single-label names such as `nas`, and names ending in `.local`, `.lan`, `.home`, `.home.arpa`, `.internal` or `.localdomain`. If the dashboard is reinstalled with a new key, choose Settings > Tests > Run tests, then Forget this pairing, and pair again. A public address needs a certificate Windows trusts. See [pairing](security.md#pairing-and-device-credentials).

The app shows a code as `XXXXX-XXXXX`. Either enter it in Add device in the dashboard, or choose Pair on this device: the dashboard opens in the default browser, shows the computer's name, address and the same code, and the owner confirms or denies there. Once the dashboard confirms registration, choose Start to enable capture. Stop disables capture while the control connection keeps checking registration. Use Unpair while connected, or remove the computer in the dashboard. Unpair while the dashboard can't be reached only deletes the credential on this computer, after a confirmation. The dashboard lists the device until you remove it there, and the forgotten credential can no longer connect. See [pairing](security.md#pairing-and-device-credentials).

Session history and activity use a SQLite file beside the configured account file with the suffix `.activity.sqlite`. Keep the directory private and back up both files. Run a single dashboard process per account file. The dashboard shows the latest 500 completed streams and the latest 500 events, plus 100 refused sign-ins listed with them, so refused sign-ins cannot push other events out of the list. Refused sign-ins are deleted after 30 days, and at most 5,000 are kept (see [invitations](security.md#invitations)). Session history and other events are never deleted automatically. An interrupted stream with no recorded end is marked with the restart time as an estimate.

The check runs every 30 minutes against the `version` in `apps/desktop/tauri.conf.json`. The same private-repository behavior applies as in the dashboard. Each signed manifest records the host-to-dashboard protocol (`BRIDGE_PROTOCOL` in `packages/shared/releases.ts`), and the dashboard sends its protocol when the app connects. The app offers only releases with that protocol. Until the dashboard has connected, it offers only releases with its own protocol. Manifests without the field count as protocol 1.

The Remote Host installer from `npm run host -- --installer` puts `Remote.exe` and `remote-engine.exe` in one folder, which is where the app looks for the engine, so `REMOTE_ENGINE` is not needed. The settings below live outside that folder and survive installing and updating, and uninstalling unless "Delete the application data" is ticked. See [development](development.md#windows-installer).

Device name and icon are saved to `device.json` in the app config folder, `%APPDATA%\dev.remote.host\` on Windows. Restore puts the Windows computer name back. The same folder holds `settings.json` (Start automatically, notifications, Keep running when closed, Share system details, waking others and the viewer allow list), `power.json` (allowed power actions), `terminal.json` (the remote terminal opt-in) and `transfer.json` (clipboard and file transfer opt-ins) and, while the emergency lock is on, `emergency-lock`. A `settings.json` that can't be read counts as the most restrictive settings until one is changed. See [host controls](security.md#host-controls).

What people may do on this computer is set per computer, not per user, in `%ProgramData%\Remote\host-policy.json`: `{"level":"view"}`, `"control"` or `"administrative"`. The installer asks, with Control preselected, and Settings > What people may do here changes it after a Windows administrator approves. The file counts only when Administrators or SYSTEM own it and its folder; one that exists but doesn't count is View only. Without it the level is Control. Installs from before this setting have no file, so after updating, the terminal and administrator windows are off: the first launch says so once, in a Windows notification and in the window, with Allow administrative control. Choose Administrative there, in Settings or in the installer to turn them back on. Silent installs (`/S`) keep Control. See [host controls](security.md#host-controls).

Settings > Tests > Run tests checks the dashboard connection, pairing, engine, display driver, lock and updates, and Fix issues offers the matching repairs. `remote-host://` links open the running app; the installer registers them for the current user and the uninstaller removes them.

Start with Windows writes `"<path>\Remote.exe"` to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, or `"<path>\Remote.exe" --minimized` when Start in the notification area is on. `--minimized` starts Remote Host without its window if the notification area icon can be created. The device credential from pairing is not in this folder. It is in Windows Credential Manager as `Remote host/<dashboard address>`. Removing the device in the dashboard deletes it, and the computer is then a new, unpaired device.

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
