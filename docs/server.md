# Remote Server

Remote Server is the computer that runs the dashboard. It is three pieces in `apps/server` and `apps/dashboard`:

- The dashboard server (`apps/dashboard/server`), the Node process people's browsers and every Remote Host connect to.
- The `remote-server` CLI (`apps/server/cli`), which starts, stops, configures, checks, repairs and backs up that process. It works whether or not the server is running.
- The Remote Server app (`apps/server/desktop`, window UI in `apps/server/ui`), a Tauri window over the CLI with a notification area icon. Every button runs a CLI command with `--json`.

People, devices, invitations and sessions are managed in the dashboard. The app and CLI only manage the server and the computer it runs on.

## Install

Which computer: one that stays on while you want to connect, usually a desktop at home. It can also be one of the computers you control.

From a checkout (Node 26):

```sh
npm ci
npm run build                 # the dashboard page and both windows
npm run server -- setup       # asks how the dashboard is reached
npm run server -- start
```

`npm run server --` is `node apps/server/cli/main.ts`. Link it as `remote-server` with `npm link -w apps/server` if you want the short name.

The app: build the window UI, then the Tauri app in `apps/server/desktop`:

```sh
npm run build -w apps/server/ui
cd apps/server/desktop && cargo build --release   # target/release/Remote Server.exe
```

The app runs the CLI with Node from PATH. Release packaging still needs a bundled Node: put `node.exe` in a `node` folder beside the app and the CLI and dashboard server beside it (`cli/main.ts`), or set `REMOTE_SERVER_NODE` and `REMOTE_SERVER_CLI`. Until that ships, install Node 26 on the server computer.

## Choosing how it is reached

`remote-server setup`, or the app's first page, offers three modes. Change them later with `remote-server config set mode <mode>` or in the app's Settings, then restart the server.

| Mode | Choose it when | Address | Listens on |
| --- | --- | --- | --- |
| `local` | Only this computer opens the dashboard | `http://localhost:<port>` | `127.0.0.1` |
| `lan` | Computers on your home network connect | `https://<this computer's LAN address>:<port>` | every IPv4 interface, HTTPS |
| `proxy` | You have your own address through Tailscale Serve, Cloudflare Tunnel or a reverse proxy | your `publicUrl` | `127.0.0.1`, plain HTTP for the proxy |

`lan` mode:

- Remote Server makes a self-signed certificate (ECDSA P-256) in `<data>/tls` the first time. It names the computer's hostname, `hostname.local`, `localhost`, every LAN IPv4 address and `127.0.0.1`, for two years. It is reissued with the same key when it expires within 30 days or stops naming one of the computer's addresses, at start and every 10 minutes while running. Hosts pin that key when they pair, so reissuing never breaks a paired computer. Deleting `tls/server.key` does: every computer then has to pair again.
- The address uses the LAN address chosen at setup (`lanAddress`). If the router gives the computer another address, the Dashboard address check says so and offers the new one; paired computers then need pairing again. Reserve the address in your router to avoid this.
- Browsers show a certificate warning once per device. Passkeys need a trusted certificate, so in `lan` mode people sign in with a password and an authenticator app.
- LAN discovery is on, so Remote Host finds the server without typing an address. It answers only with the https address (see [security](security.md#pairing-and-device-credentials)).
- On Windows the Windows Firewall check offers to allow the port on private networks (one UAC prompt). A network Windows treats as public stays blocked; set it to private in Windows settings.

`proxy` mode: point the proxy or tunnel at `http://127.0.0.1:<port>`, keep `/api` on the same origin as the pages, and pass WebSocket upgrades. The server trusts the last `X-Forwarded-For` hop for client addresses. The Public address check fetches `<publicUrl>/api/auth/session` to confirm the proxy reaches this server.

## Files

Everything is in the data folder, beside `auth.json` (see `REMOTE_AUTH_FILE` in [configuration](configuration.md#dashboard-server)):

| File | What |
| --- | --- |
| `server.json` | Mode, port, address, discovery, startup and backup schedule. See [configuration](configuration.md#serverjson) |
| `auth.json`, `auth.json.activity.sqlite` | Accounts, devices and sessions; the activity journal ("database") |
| `tls/server.key`, `tls/server.crt` | `lan` mode certificate. The key is owner-only where the platform has modes |
| `backups/*.rsbak` | Backups |
| `server.log`, `server.log.1` to `.3` | The server's log, rotated at 5 MB |
| `server-start.log` | Errors from the last start, before logging began |
| `server-status.json` | Written by the running server every 5 seconds for `status` |
| `dashboard.lock` | Held by the running server; its process id is how the CLI finds it |
| `maintenance.json` | When the database was last checked and compacted |

## CLI reference

Every command takes `--json` (one JSON object, `{ "ok": true, ... }` or `{ "ok": false, "error": "..." }`, exit code 1 on error) and `--data-dir <folder>` (instead of the default data folder).

| Command | Does |
| --- | --- |
| `start` | Starts the server in the background and waits until it serves. Refuses a bad `server.json`, a port in use (naming the program using it) or an unbuilt dashboard |
| `stop` | Asks the server to stop, then ends it by force after 10 seconds |
| `restart` | `stop`, then `start` |
| `status` | State, address, mode, uptime, connected computers, CPU and memory, certificate pin, version, data folder |
| `setup [--mode local\|lan\|proxy] [--port n] [--public-url url] [--lan-address ip] [--start]` | Writes `server.json` for a mode; asks when run in a terminal without `--mode` |
| `diagnose [--fix] [--yes]` | Runs the checks below. `--fix` applies fixes that need no confirmation; with `--yes`, all of them |
| `diagnose export [file]` | Saves a JSON report with checks, settings, status and the last 300 log lines, secrets removed |
| `fix <id> [--yes]` | Runs one fix |
| `logs [count] [--follow]` | The last lines of `server.log` (50 by default), or keeps printing new ones |
| `backup create` | A manual backup |
| `backup list` | Backups, newest first |
| `backup restore <id\|file> [--yes]` | Restores one; see below |
| `backup export <id> <file>` | Copies a backup out of the data folder |
| `db` | Database path, size and last check and compact |
| `db check` | Full SQLite integrity check |
| `db compact` | `VACUUM`. Works while the server runs |
| `db path` | Where the database is |
| `config get [key]` | `server.json`, the effective network settings and environment overrides |
| `config set <key> <value> [...]` | Changes settings; several pairs are checked together. Keys: `mode`, `port`, `publicUrl`, `lanAddress`, `trustProxy`, `discovery`, `startup.atSignIn`, `startup.minimized`, `startup.keepRunningWhenClosed`, `backups.daily`, `backups.hour`, `backups.keepDays` |
| `open data`, `open db` | Shows the data folder, or the database file in its folder |
| `version` | Versions and data folder |

Changing `mode` resets `trustProxy`, `discovery` and `lanAddress` to that mode's defaults. `startup.atSignIn` writes `HKCU\...\Run\Remote Server` on Windows, `~/.config/autostart/remote-server.desktop` on Linux or `~/Library/LaunchAgents/dev.remote.server.plist` on macOS. It starts the Remote Server app (which starts the server) when the app made the change, otherwise `remote-server start`, which on Windows shows a console briefly.

## Diagnostics and repairs

Each check is `{ id, area, title, status: pass|warn|fail|skip, detail, fix?: { id, label, needsConfirmation, needsAdmin } }`, from `apps/dashboard/server/diagnostics.ts`.

| Check | Fix |
| --- | --- |
| `settings`: `server.json` is valid | `reset-settings`: moves the bad file aside as `server.json.bad-<time>` and writes the defaults (confirm) |
| `process`: the server runs | `start-server` |
| `lock`: no lock left by a server that stopped while starting | `clear-stale-lock` (confirm) |
| `disk`: free space (warn under 1 GB, fail under 200 MB) | |
| `port`: free, in use and by which program, or answering | `restart-server` when the server runs but doesn't answer (confirm) |
| `origin`: the address matches the mode and this computer's addresses; the running server uses the current settings | `use-current-address` (confirm), `restart-server` |
| `firewall`: Windows Firewall allows the port in `lan` mode, and the network isn't public | `allow-firewall`: inbound rules "Remote Server" (TCP port) and "Remote Server discovery" (UDP 47652), private profile only (confirm, administrator) |
| `public-url`: `proxy` mode address reaches this server | |
| `certificate`: present, not expiring, names every current address | `reissue-certificate`: same key, served without a restart |
| `data-folder`: writable | |
| `auth-file`: readable, schema this version reads | |
| `database`: SQLite quick check | |
| `backups`: a recent backup | `create-backup` |
| `owner`: the owner account exists | |

The dashboard runs the same checks for the owner: `GET /api/diagnostics` answers `{ generatedAt, checks }` to the owner's session (Admins and Users get 403). `POST /api/diagnostics/fix` with `{ "id": "<fix>" }` runs only `reissue-certificate` and `create-backup`, needs a recent identity confirmation (403 with `reverify: true` otherwise, as other sensitive actions), records "Server repair" in the activity journal and answers `{ message, checks }`. Fixes that need administrator rights, a restart or a new address run only on the server computer. Inside the server the `process` and `lock` checks are left out.

Diagnostics exports remove passwords, password hashes, tokens, sessions, authenticator secrets, cookies, private keys and long random strings. The certificate pin is public and stays.

## Backups

A backup is one `.rsbak` file in `<data>/backups`: a gzip stream of `RSBAK\n`, a 4-byte big-endian header length, a JSON header (`format`, `createdAt`, `kind`, `version`, and each file's `name`, `size` and `sha256`), then the files. It holds `auth.json`, a consistent copy of the activity database (`VACUUM INTO`, safe while the server writes), `server.json` and the TLS key and certificate.

Backups hold every secret the server has: password hashes, authenticator secrets, session and device credential hashes, and the TLS private key. They are written owner-only where the platform has modes; on Windows they inherit the data folder's permissions, so keep that folder private. Keep exported copies private too.

- Daily: while the server runs it makes an `automatic` backup once a day after `backups.hour` (3:00 by default) and deletes automatic backups older than `backups.keepDays` (14). Manual and before-restore backups stay until you delete them.
- Restore: the CLI checks the whole file first (magic, format, sizes, checksums, only the five known names, a data schema this version reads), stops the server if it runs (asking first, or `--yes`), saves the current data as a `before-restore` backup, puts each file in place atomically, removes the journal's `-wal` and `-shm` files and starts the server again if it was running. `server.json` and the TLS files are replaced only when the backup has them. Restoring brings back anything revoked since the backup was made: remove devices and sign out sessions again if that matters.

The dashboard's own `auth.json.backup-*` copies, made before a data migration, are separate (see [development](development.md#data-versions-and-rollback)).

## Recovery

- The server won't start: `remote-server start` prints why. `remote-server diagnose` names port conflicts, a bad `server.json` and stale locks, and `remote-server diagnose --fix --yes` repairs what it can. `server-start.log` has errors from before logging began.
- It won't stop: `stop` ends it by force after 10 seconds. A server ended by force leaves its lock; the next start takes it over once the process is gone.
- Forgotten password: see [account recovery](security.md#account-recovery).
- Broken or lost data: `remote-server backup list`, then `remote-server backup restore <id>`.
- Moving to another computer: `remote-server backup export <id> <file>` on the old one, then `setup` and `backup restore <file>` on the new one. In `lan` mode the address changes, so computers need pairing again unless you give the new computer the old address.
