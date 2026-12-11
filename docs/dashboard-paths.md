# One hostname for both dashboards

| Path | Destination |
| --- | --- |
| `/` | A two-link chooser for MeshCentral and LuminalShine |
| `/mesh/` | Existing MeshCentral HTTPS origin |
| `/luminal/` | LuminalShine web interface and prefixed API |

The [Caddy configuration](../frontend/Caddyfile) uses a separate loopback HTTPS gateway. Existing MeshCentral paths continue through the original origin so older links and relays can be tested during cutover. LuminalShine's API and client are routed under `/luminal/`. The adapter prepares a separate copy from the pinned release ZIP and leaves the installed package in place. Caddy filters each app's known session cookies before forwarding to the other app. Both paths still share a browser origin and should be available to the same trusted operators. Keep Cloudflare Access and both native application sign-ins enabled.

## Local staging

1. Obtain a verified Caddy release. The local check used Windows amd64 Caddy 2.11.9, release archive SHA-256 `ad93112d335ee687100c4c9f11bced16ca590377976b7fe7883882b9e797e472`. Use Python 3.11 or later to prepare the assets outside Git. [Caddy release](https://github.com/caddyserver/caddy/releases/tag/v2.11.9) [LuminalShine release](https://github.com/NortheBridge/luminalshine/releases/tag/26.12.0)

   ```powershell
   python .\frontend\prepare-luminal.py '<verified-portable-zip>' '<new-private-web-directory>'
   ```

2. Prepare a gateway certificate and a LuminalShine origin certificate with a `localhost` DNS SAN. Keep the corresponding keys private. Before changing LuminalShine's certificate, back up its current `pkey` and `cert` configuration and files and account for any Moonlight pairings. Keep MeshCentral's existing origin certificate and CA. Apply certificate and configuration changes manually.
3. Set the variables in the following example using absolute Windows paths written with forward slashes. Verify that the gateway port is unused and that both upstream services still listen only on loopback. [Caddy reverse proxy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy)

   ```powershell
   $env:CHOOSER_DIR = (Resolve-Path .\frontend).Path.Replace('\','/')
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
