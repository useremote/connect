# One hostname for Remote

| Path | Destination |
| --- | --- |
| `/` | A chooser for MeshCentral, LuminalShine, and Moonlight Web Stream |
| `/mesh/` | Existing MeshCentral HTTPS origin |
| `/luminal/` | LuminalShine web interface and prefixed API |
| `/moonlight/` | Moonlight Web Stream and its WebSocket API |

The [Caddy configuration](../frontend/Caddyfile) uses a separate loopback HTTPS gateway. Existing MeshCentral paths continue through the original origin so older links and relays can be tested during cutover. LuminalShine's API and client are routed under `/luminal/`. The adapter prepares a separate copy from the pinned release ZIP and leaves the installed package in place. The applications share a browser origin and should be available to the same trusted operators. Keep Cloudflare Access and each application's own sign-in enabled.

## Moonlight Web Stream

The bridge route is `/moonlight/`. It preserves the prefix when proxying to the bridge's HTTP/1 loopback listener on port 8472. Follow the [bridge setup](luminalshine.md#moonlight-web-stream-loopback-trial) to create the account and pair with LuminalShine locally. Disable `web_server.first_login_create_admin` before activating the route and use **Settings → Data Transport → Web Sockets** from an authorized client.

| Setting | Classification | Value and reason |
| --- | --- | --- |
| `MOONLIGHT_BROWSER_ORIGIN` | MUST | Exact external HTTPS origin without a trailing slash. Caddy checks it on WebSocket upgrades and requests that can change bridge state. |
| `stream_timeout` | MUST | `15m` caps each proxied stream. A stream already open at logout can remain open until that cap. Close the player when finished. |
| `/moonlight/api/host/stream/webrtc` | MUST | Block this handler and its subpaths at the gateway. The routed bridge uses WebSockets without a separate UDP media path. |

The isolated gateway served the chooser and bridge assets, blocked WebRTC, rejected cross-origin WebSocket and login requests, and returned HTTP 401 for signed-out same-origin host-list and upgrade requests. After activation, the gateway served the chooser and bridge and continued to reject unauthenticated WebSocket requests. The external chooser, bridge pages, host-list API, and WebSocket upgrade redirected signed-out requests to Cloudflare Access. External authenticated playback and open-stream expiry still require verification. Restore the gateway and chooser backups and restart the gateway to remove the new route. [Caddy stream timeouts](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy#streaming)

## Local staging

1. Obtain a verified Caddy release. The local check used Windows amd64 Caddy 2.11.9, release archive SHA-256 `ad93112d335ee687100c4c9f11bced16ca590377976b7fe7883882b9e797e472`. Use Python 3.11 or later to prepare the assets outside Git. [Caddy release](https://github.com/caddyserver/caddy/releases/tag/v2.11.9) [LuminalShine release](https://github.com/NortheBridge/luminalshine/releases/tag/26.12.0)

   ```powershell
   python .\frontend\prepare-luminal.py '<verified-portable-zip>' '<new-private-web-directory>'
   ```

2. Prepare a gateway certificate and a LuminalShine origin certificate with a `localhost` DNS SAN. Keep the corresponding keys private. Before changing LuminalShine's certificate, back up its current `pkey` and `cert` configuration and files and account for any Moonlight pairings. Keep MeshCentral's existing origin certificate and CA. Apply certificate and configuration changes manually.
3. Set the variables in the following example using absolute Windows paths written with forward slashes. Verify that the gateway port is unused and that both upstream services still listen only on loopback. [Caddy reverse proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy)

   ```powershell
   npm.cmd --prefix frontend ci
   npm.cmd --prefix frontend run build
   $env:CHOOSER_DIR = (Resolve-Path .\frontend\dist).Path.Replace('\','/')
   $env:LUMINAL_WEB_DIR = '<private-web-directory>'
   $env:MESH_ORIGIN_CA = '<existing-meshcentral-origin-ca>'
   $env:LUMINAL_ORIGIN_CA = '<new-luminalshine-origin-ca>'
   $env:GATEWAY_CERT = '<gateway-localhost-certificate>'
   $env:GATEWAY_KEY = '<gateway-private-key>'
   $env:DASHBOARD_GATEWAY_PORT = '8470'
   caddy validate --config .\frontend\Caddyfile --adapter caddyfile
   caddy run --config .\frontend\Caddyfile --adapter caddyfile
   ```

4. Verify gateway TLS using its CA at `https://localhost:8470/`. Exercise both sign-ins, MeshCentral desktop, terminal, file transfer and reconnect, and LuminalShine Play, audio and input from a separate authorized browser. Keep WebRTC media validation separate from successful HTTPS navigation. Leave gateway access local until these checks pass.

## Public cutover

Keep the existing whole-host Cloudflare Access application and owner-only passkey policy. After live testing and operator approval, point the existing published hostname's route to the gateway HTTPS listener. Set **Origin Server Name** to `localhost`, use the gateway issuer in **CA Pool**, and keep TLS verification and **Protect with Access** enabled for the existing application audience. Signed-out requests to every path must redirect to Access, and the origin must remain private. Roll back by restoring the existing MeshCentral HTTPS origin and its previous TLS settings on that route. [Cloudflare origin parameters](https://developers.cloudflare.com/tunnel/reference/origin-parameters/)

## Verified locally

The gateway listened on loopback. The chooser rendered at desktop and phone widths, keyboard focus followed the two links, and both paths navigated to the correct login UI. MeshCentral was reached over its existing verified local HTTPS connection. For the LuminalShine check, a temporary loopback relay verified and pinned its existing origin certificate and forwarded signed-out GET requests. The prefixed auth endpoint reported login required, the session-list endpoint returned HTTP 401, and a missing JavaScript asset returned HTTP 404. The production LuminalShine origin certificate, authenticated workflows and off-site video remain unverified. The existing MeshCentral connector stayed ready throughout.
