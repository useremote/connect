# LuminalShine alongside MeshCentral

LuminalShine provides the built-in browser Play client and native Moonlight streaming. MeshCentral retains file transfer, terminal, device management, and recovery desktop. The two backends use separate configuration, processes and routes. LuminalShine's browser and Moonlight modes share capture resources, and Moonlight can preempt the browser stream. [Upstream architecture](https://appdocs.northebridge.com/projects/luminalshine/en/latest/architecture.html)

## Obtain and verify the Windows package

1. Download the official x64 portable ZIP and `SHA256SUMS`. For 26.12.0, the expected ZIP SHA-256 is `3ca6cfdb2c9f95f123bf607293372cbf7de223a8f8aab32a3b2326b9807c053d`. Match it against both the release listing and the manifest before extraction. The release commit is `8be224f9c95c4ead8bdb3021486b34ed44466306`, which GitHub reports as verified. [Release and checksums](https://github.com/NortheBridge/luminalshine/releases/tag/26.12.0)
2. Extract into a dedicated per-user directory outside Git. Check the Authenticode signatures on the host and helper executables. The reviewed ZIP contains eight valid, timestamped NortheBridge Foundation executables including `luminalshine.exe` at version 26.12.0. Replace the whole package during an upgrade.

   ```powershell
   Get-FileHash -LiteralPath .\LuminalShine_x64-portable.zip -Algorithm SHA256
   Expand-Archive -LiteralPath .\LuminalShine_x64-portable.zip -DestinationPath .\portable
   Get-ChildItem .\portable -Filter *.exe -File -Recurse |
       ForEach-Object { Get-AuthenticodeSignature -LiteralPath $_.FullName } |
       Select-Object Path, Status, SignerCertificate, TimeStamperCertificate
   ```

3. Review current upstream advisories. Both published CVEs (CVE-2026-32253 and CVE-2026-50544) list 26.05.0-rc4 as fixed. The crash-diagnostics and pairing availability advisories list 26.11.0 as fixed. The deployed candidate's bundled `libwebrtc.dll` matched the DLL in the checksum-pinned `luminalshine-m150.1` dependency ZIP. The host binary identifies OpenSSL 4.1.1, the December 1 security release. A complete versioned inventory for statically linked dependencies including FFmpeg, and their advisory coverage, remains unverified. Recheck before exposure. [LuminalShine advisories](https://github.com/NortheBridge/luminalshine/security/advisories) [Pinned build dependency](https://github.com/NortheBridge/luminalshine/blob/8be224f9c95c4ead8bdb3021486b34ed44466306/cmake/dependencies/webrtc.cmake) [OpenSSL advisories](https://openssl-library.org/news/vulnerabilities/)

## First local test

1. Have physical console access or a tested recovery path independent of Windows graphics and the current remote session. Use the portable build under a standard account. Initial D3D11/NVENC probing can ask the display helper to reset the Windows graphics stack on a health-check failure. The virtual-display settings below leave that startup path reachable. Leave the MSI, Windows service scripts, firewall scripts, and bundled display and gamepad drivers unused during the trial. [Tagged startup code](https://github.com/NortheBridge/luminalshine/blob/8be224f9c95c4ead8bdb3021486b34ed44466306/src/main.cpp#L869-L933)
2. Back up any existing LuminalShine configuration and Windows display settings before testing. Keep the backup private and out of Git. Store editable runtime configuration, credentials, paired-client state, certificates and logs in the separate deployment directory. Copy the [loopback example](examples/luminalshine.conf.example) to a private `sunshine.conf`. In a standard-user trial, set `pkey`, `cert`, `log_path`, `file_state`, `luminalshine_file_state`, `credentials_file`, and `file_apps` to absolute paths under that private directory. The upstream build also initializes its Windows application data under ProgramData. From the portable directory, run `.\luminalshine.exe "<private-config-directory>\sunshine.conf"` in a non-elevated terminal when recovery is available.
3. Check TCP and UDP endpoints belonging to the host and its children, before and during a stream. Treat unexpected listeners as a failed isolation check and stop the trial. Windows mDNS registration runs separately from the bind setting in this release. Review discovery on a trusted network. Verify the origin certificate before first use. Open `https://localhost:47990` and create the administrator login locally at first-run setup before any external routing. Use a unique password. Keep the normal Windows firewall protections in place.

| Setting | Recommended value | Classification | Reason |
| --- | --- | --- | --- |
| `bind_address`, `address_family` | `127.0.0.1`, `ipv4` for first start | MUST | Restrict documented host listeners for the local trial. Check all actual listeners and WebRTC candidates. |
| `origin_web_ui_allowed` | `pc` | MUST | Keep the management UI local, including requests proxied by a colocated authenticated connector. Recheck this control after any bind change. |
| `upnp` | `disabled` | MUST | Prevent automatic router mappings. Keep manual public port forwards absent as well. |
| `lan_encryption_mode`, `wan_encryption_mode` | `2` (Forced) for each | MUST | Require encryption for native Moonlight connections. Test with a current client. |
| `virtual_display_mode`, `dd_configuration_option`, `dd_activate_virtual_display` | `disabled`, `disabled`, `false` | MUST for first test | Use the physical output and avoid session-driven display changes. Do not override these options in individual apps or clients. |
| `install_steam_audio_drivers` | `false` | MUST for first test | Use the existing audio output for stereo and avoid driver changes. |
| `session_monitor` | `false` | MUST | Disable the optional local metrics sidecar feed and history. Use browser and Moonlight client statistics. |
| `steam_auto_sync`, `nonsteam_shortcuts_auto_sync` | `false` | SHOULD | Keep optional library synchronization disabled. |
| `update_check_interval` | `0` | SHOULD | Disable periodic external checks. Review releases and advisories manually before use and on a regular schedule. |
| `encoder`, `nvenc_preset`, `nvenc_twopass` | `nvenc`, `1` (P1), `quarter_res` | SHOULD | Start with low encoding latency and tighter bitrate control. Confirm NVENC in the host log. |
| Browser Play and Moonlight quality | 1920×1080, 60 FPS initially, 20–30 Mbps, H.264 SDR; then test 120 and 144 FPS at 30–45 Mbps | SHOULD | Change one setting at a time. Use HEVC if both ends handle it with hardware acceleration. Align stream FPS with physical and client display refresh. If the client or path drops frames, prefer the highest stable setting. |
| AV1 and HDR | Only where host and client explicitly support them | OPTIONAL | Ampere GeForce NVENC supports H.264 and HEVC encoding. Leave AV1 encoding disabled on that generation. |
| Public native ports, blanket inbound firewall rules, long-lived TURN credentials | Disabled or absent | AVOID | Maintain a private data path and avoid publishing reusable credentials. |

[Configuration reference](https://appdocs.northebridge.com/projects/luminalshine/en/latest/configuration.html) · [NVIDIA codec support](https://developer.nvidia.com/video-encode-and-decode-gpu-support-matrix-new)

### Portable capture helper cannot find `libicuuc78.dll`

The 26.12.0 ZIP places the capture helper under `tools` and its runtime DLLs one directory above it. On the verified Windows host, this caused the helper to exit with `0xC0000135` before it could start. Stop only LuminalShine and its workers, then copy the following six files from the verified archive's application directory into its own `tools` directory. Verify that the copies match the official archive.

```text
libgcc_s_seh-1.dll
libicudt78.dll
libicuin78.dll
libicuuc78.dll
libstdc++-6.dll
libwinpthread-1.dll
```

This keeps the workaround inside the portable package. After copying, the capture helper reached its expected argument check, and LuminalShine restarted with the existing account and loopback TLS origin. MeshCentral and cloudflared kept running, and the operator confirmed browser playback. Recheck the package layout when updating. [Windows DLL search order](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order)

## External connectivity after the local test

### Prepare the website sign-in

1. In Cloudflare Zero Trust, go to **Access controls → Applications → Create new application**. Select **Self-hosted and private** and add the dedicated streaming hostname under **Public hostnames**. Leave **Path** blank and **Public path overrides** empty.
2. Add an **Allow** policy with **Include → Emails** limited to the approved owner identity and **Require → Login Methods → Passkeys**. Set the policy session to 15 minutes. Under **Login methods**, verify that **Passkeys** is available to this application. Save the Access application and record its separate audience for the future streaming connector.
3. Keep the new DNS record and tunnel route pending until a compatible media path is ready. The [ingress example](examples/luminalshine-cloudflared.yml.example) maps the future hostname to the HTTPS loopback origin and requires this application's audience. For a remotely managed route, use the equivalent **Protect with Access**, **Origin Server Name**, **CA Pool**, and **No TLS Verify** settings. The generated LuminalShine certificate on the trial host had no subject alternative names. Before connecting the tunnel, provision an origin certificate with a `localhost` DNS SAN, trust its issuer in the dedicated connector's CA pool, and verify the TLS chain and hostname locally. Keep the old certificate and key backed up and separate from Git.

[Cloudflare public Access application](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/self-hosted-public-app/) · [Origin parameters](https://developers.cloudflare.com/tunnel/reference/origin-parameters/) · [Passkeys](https://developers.cloudflare.com/cloudflare-one/integrations/identity-providers/passkeys/)

### Validate the media path

- **Browser.** Use a dedicated streaming hostname, connector and Access application. Require the existing owner identity allowlist, passkeys, and short sessions. Protect the whole hostname and use connector-side Access audience validation and verified origin TLS. Keep the MeshCentral hostname, policies, route and connector untouched. The built-in Play client shares its origin with the native Web UI and authenticated API, so grant this hostname only to trusted operators. Verify the signed-out homepage and API redirects and test native login, revoked identity, logout and a stream held through Access expiration. Keep the application private until those checks pass.
- **Media.** A published HTTPS Tunnel carries signaling and the UI. Browser WebRTC needs a separate reachable ICE media path. Test direct UDP over a trusted LAN first, then use a privately enrolled Cloudflare Mesh client pair for off-site clients already allowed to use it. The Cloudflare One Client is required on those devices. If a client must stay browser-only with no private network client, WAN playback is pending a compatible, authenticated ICE path within the zero-cost budget. Leave `SUNSHINE_WEBRTC_ICE_SERVERS` unset for first testing. The tagged API returns configured ICE-server data to the browser. Any later TURN design needs short-lived scoped client credentials, separate server-held keys, host compatibility and a verified zero-cost arrangement. [Tunnel protocols](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/routing-to-tunnel/protocols/) [ICE configuration source](https://github.com/NortheBridge/luminalshine/blob/8be224f9c95c4ead8bdb3021486b34ed44466306/src/confighttp.cpp#L344-L360) [TURN credential model](https://developers.cloudflare.com/realtime/turn/generate-credentials/)
- **Moonlight.** Cloudflare Mesh supports private client-to-client networking on the Free plan, including a Windows host participating as an enrolled device. After local recovery is available, verify owner-only, passkey-backed enrollment and a split tunnel that avoids changing the existing MeshCentral path. Limit network policy and Windows firewall ingress to the approved peer, private interface and actually needed ports. Use the private host IP and pair inside Mission Control with the PIN shown by Moonlight. Moonlight pairing is a separate authorization layer. Recheck that the web UI is inaccessible from the private peer and that any hosted signaling proxy and private native listeners can coexist before publishing either route. Verify ICE separately from Moonlight TCP and UDP. [Cloudflare Mesh platform](https://developers.cloudflare.com/mesh/platform/) [Device-to-device setup](https://developers.cloudflare.com/mesh/guides/connect-client-devices/) [Moonlight pairing](https://appdocs.northebridge.com/projects/luminalshine/en/latest/quick_start.html)

## Verification

| Check | Result and acceptance |
| --- | --- |
| Official release, archive and signer | Passed. Verified GitHub commit, ZIP SHA-256 and all eight executable signatures and timestamps. |
| Dependency and advisory review | Partial. Verified the pinned WebRTC DLL byte-for-byte and found the expected OpenSSL version. Reviewed the four published project advisories and their patched versions. Complete static dependency inventory and vulnerability coverage remain unverified. |
| MeshCentral baseline and startup continuity | Passed for loopback binding, connector readiness HTTP 200, and an unauthenticated external HTTP 302 to Access. The same MeshCentral and connector processes stayed running through the LuminalShine launch. The active desktop was operator-reported. |
| LuminalShine startup and idle isolation | Passed. The unelevated portable process opened four IPv4 loopback TCP listeners and no observed UDP sockets at idle. The first-run page returned HTTP 200 over HTTPS with the generated origin public key pinned, and protected configuration and WebRTC session-list APIs rejected unauthenticated requests. Streaming-time socket isolation remains unverified. |
| Authenticated browser stream and Moonlight | Browser playback passed by operator report in a browser running on the host and viewed through MeshCentral. Moonlight and independent client playback remain unverified. |
| NVENC, audio, input and performance | NVIDIA reported an active 1920×1080 H.264 encoder session owned by the LuminalShine worker. Delivered FPS, audio, keyboard, mouse, gamepad and latency remain unverified. Use the client directly on a second device to measure frame drops, latency, jitter, bitrate and direct versus relayed transport. |
| MeshCentral independence after streaming deployment | Unverified. Test its desktop, file transfer and terminal while streaming. Repeat after stopping only LuminalShine. |

### Remote session starts and then closes

An off-site attempt through the chooser initialized the encoder, negotiated H.264, and delivered a first packet from Windows Graphics Capture. ICE stayed in `connecting` until the session closed. The host recorded captured packets and zero successful pushes to libwebrtc for the reported egress window. This identifies an incomplete WebRTC peer connection after signaling and capture setup. Compare with local Play or an authorized independent client on a reachable private media path.

The same attempt requested an exclusive display configuration and logged a missing virtual-display driver. Restore the physical-display values in the [loopback profile](examples/luminalshine.conf.example) when that driver is absent. Preserve the chosen encoder preset. This removes the display configuration failure while the separate off-site ICE problem remains. The tagged build configures the WebRTC host peer without ICE servers, and its ICE server environment setting supplies the browser's configuration. Verify a reachable video path before relying on WAN playback. [WebRTC host configuration](https://github.com/NortheBridge/luminalshine/blob/8be224f9c95c4ead8bdb3021486b34ed44466306/src/webrtc_stream.cpp#L3783-L3816)

The later logs show two different results after restoring the physical-display configuration. One session reached ICE connected and pushed approximately 1,800 packets in each 30-second interval. Another captured its first packet but stayed in ICE connecting until it closed. The working capture was on the primary Windows display. If the viewer is on the same display it captures, the preview can repeat browser UI inside the video. Turn off **Input** and leave fullscreen for a same-device picture check. Verify keyboard and mouse from a separate authorized client to avoid feeding inputs back into the same desktop.

### Moonlight Web Stream loopback trial

The bridge is a separate browser client and talks to LuminalShine as a native Moonlight client on the same PC. Set **Data Transport** to **Web Sockets** in the browser client. This carries stream data over the browser's existing HTTP connection and avoids a separate ICE media path. Use HTTPS/WSS for any future routed deployment. Start the trial with H.264, 1080p at 60 FPS, and 10–15 Mbps. Confirm frames and audio before increasing quality. TCP packet loss can stall audio and video together. [Upstream WebSocket transport](https://github.com/MrCreativ3001/moonlight-web-stream#using-websocket-transport) [Cloudflare WebSockets](https://developers.cloudflare.com/network/websockets/)

The v3.0.2 Windows archive matched the GitHub release digest. Its unsigned executable and advisories in its lockfile ruled it out for the trial. The staged source is commit `c4949f3ec4376e0b0b36402dda5c31f605e647f9`. This revision updates Actix Web, Actix HTTP, and Actix Files. The trial also updates `url` to 2.5.9 and `form_urlencoded` to 1.2.3. Review remaining advisories before considering external routing. The single-host HTTP trial avoids the affected HTTP/2 body handling path by using Actix's plain HTTP/1 listener. [Pinned source](https://github.com/MrCreativ3001/moonlight-web-stream/tree/c4949f3ec4376e0b0b36402dda5c31f605e647f9) [Actix advisory](https://rustsec.org/advisories/RUSTSEC-2026-0446.html) [HTTP/2 advisory](https://rustsec.org/advisories/RUSTSEC-2026-0258.html)

Build from the pinned source in a scratch directory with Node 26, the upstream Rust 1.100.0 Windows GNU toolchain and `wasm32-unknown-unknown` target, MSYS2 UCRT64 GCC, and wasm-bindgen CLI 0.2.128. Use a short scratch `CARGO_TARGET_DIR` for the browser bindings build to avoid GNU tools' Windows path length limits. Set `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER` to the verified GCC executable for the build shell. The commands used for staging are below. Check the resulting lockfile versions and re-run advisory scans before reusing a build.

```powershell
cargo update -p url --precise 2.5.9
npm.cmd ci --ignore-scripts --no-audit
npm.cmd audit fix --ignore-scripts --no-fund
cargo fetch --locked
cargo build --release --locked --offline -j2
cargo test --release --locked --offline -j2 export_bindings
npm.cmd run build-moonlight-common
node .\node_modules\webpack\bin\webpack.js --mode=production
```

The npm lockfile updates for this trial were `cross-spawn` 7.1.2, `fast-uri` 3.1.9, `serialize-javascript` 7.1.5, and `terser` 5.51.4. The backend lockfile scan still reports `bincode`, `cookie`, `h2`, and `rsa`. The generated WebAssembly lockfile reports `basic-toml` and `rsa`. Build-time matches in the npm and Rust tooling need separate review. Keep the toolchain and package caches separate from the serving directory. [MSYS2 build environment](https://www.msys2.org/docs/environments/)

Copy the [bridge example](examples/moonlight-web-loopback.json.example) to `server/config.json` in a private trial directory alongside the locally built server executable and its `static/` assets. Keep the directory out of Git. The bridge's `server/data.json` can contain account state, session tokens, and Moonlight pairing keys once used. Launch `.\web-server.exe run` from the trial directory as a standard user. The test URL is `http://127.0.0.1:8472/moonlight/`. Skip public ingress during local testing.

| Setting | Recommended value | Classification | Reason |
| --- | --- | --- | --- |
| `web_server.bind_address` | `127.0.0.1:8472` or a free loopback port | MUST | Keep traffic on the host. Verify the actual listener. |
| `web_server.certificate` | `null` for the loopback HTTP/1 trial | MUST for this trial | The trial uses cleartext only on loopback. A future external HTTPS proxy needs a separate review and an HTTP/1-only bridge hop. |
| `web_server.url_path_prefix` | `/moonlight` | MUST for this route | Scope application paths and the login cookie. Open the browser URL with a trailing slash. |
| `web_server.session_cookie_secure`, `web_server.session_cookie_expiration` | `true`, 900 seconds | MUST, SHOULD respectively | Use a Secure, HttpOnly, SameSite=Strict session cookie and a short login window. Test browser acceptance and verify an open stream closes on logout and expiry before external use. |
| `web_server.first_login_create_admin` | `false` except during supervised localhost initialization | MUST | With this flag enabled, the first successful login can create the administrator. Disable it immediately after local onboarding. |
| `web_server.first_login_assign_global_hosts` | `false` | SHOULD | Prevent claiming existing global hosts during initial setup. |
| `web_server.forwarded_header` | `null` | MUST | Preserve the bridge's own account authentication. Keep Cloudflare Access as an independent gate if later deployed. |
| `webrtc.ice_servers`, `webrtc.include_loopback_candidates` | `[]`, `false` | SHOULD | Use the WebSocket transport without external ICE services for this trial. |
| Bridge host and port | `127.0.0.1:47989` for default LuminalShine ports | MUST for this topology | Pair with the local LuminalShine host through its native browser UI. Keep the pairing PIN and stored client keys private. |

Before publishing any route, verify valid Cloudflare Access and bridge authentication, deny unauthorized HTTP and WebSocket requests, check origin and session enforcement, and confirm video, audio, and input from an independent authorized client. The upstream WebSocket handler authenticates at upgrade and checks permissions before starting the stream. The active stream loop has no periodic session revalidation. Treat forced termination of an active stream on expiry or logout as unverified and require a server-side limit before relying on short sessions over the tunnel. [WebSocket stream handler](https://github.com/MrCreativ3001/moonlight-web-stream/blob/c4949f3ec4376e0b0b36402dda5c31f605e647f9/src/api/stream/web_socket/mod.rs)

Stop only the bridge process to roll back the trial. If the device was paired, remove its pairing in LuminalShine. Back up or remove only the dedicated private trial files.

| Trial check | Result |
| --- | --- |
| Native server and browser builds | Passed. The pinned Windows source compiled, 56 API binding export tests passed, and the WebAssembly and production browser assets built. Webpack reported bundle size warnings. |
| Listener and browser page | Passed. One IPv4 loopback TCP listener, no idle UDP socket, and Chromium rendered the login form in a secure context and advertised H.264 decoding support. |
| Unauthenticated requests | Passed. The host list, authentication check and WebSocket upgrade returned HTTP 401. The unprefixed host list returned HTTP 404. |
| Existing services | Passed for the original MeshCentral loopback listener and the tunnel connector readiness endpoint. There are no bridge changes in the live gateway, launcher, or Access policy. |
| Client secret scan | Gitleaks reported no findings in the staged browser assets it scanned. Account configuration and client pairing material remain in private server-side storage. |
| Owner onboarding and streaming | Unverified. Create the bridge account during supervised loopback setup and pair with LuminalShine. Test video, audio, input and stream statistics on a separate authorized client. |
| External Access, active-stream expiry and Chromebook playback | Unverified. The bridge trial has no external route. |

## Rollback

For the portable trial, stop only the LuminalShine process using its own terminal or tray, then verify its listeners closed. Restore its private configuration from backup if needed. For a future routed deployment, disable only the new streaming hostname and connector, revoke test client pairings, and remove only dedicated private ingress rules. Check MeshCentral reachability and existing Access authentication after each change. Keep Windows recovery available during any graphics or network changes.

## Future integration

Use separate authenticated backend origins and treat video streaming and management as separate capabilities. Keep native backend authorization and protect all control and signaling APIs. Verify media rights and session termination independently of the frontend. Keep origin credentials, TURN keys and pairing material server-side.
