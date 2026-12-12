# Remote

[remote.mattmir.com](https://remote.mattmir.com/) serves MoonlightWeb at the root through the existing Cloudflare Access application. MoonlightWeb captures the Windows desktop using its built-in native host. The old gateway, chooser and launcher are in [old](old/).

## Source build

The deployment uses [MoonlightWeb v0.5.0](https://github.com/linckosz/moonlight-web/tree/v0.5.0) at commit `9c9f8f9839a7e866ff913edf607801f6d9c045c6`, with its pinned submodules. Build on Windows with Visual Studio 2022 C++ Build Tools, the Windows SDK, CMake, Ninja and Qt 6.11.2 MSVC x64 with Qt WebSockets. See the [upstream build instructions](https://github.com/linckosz/moonlight-web/blob/v0.5.0/CONTRIBUTING.md).

From the upstream checkout, apply [moonlightweb-loopback.patch](moonlightweb-loopback.patch) to bind the origin's web listeners to IPv4 loopback. Set `QTDIR` to the Qt kit, add its `bin` to `PATH`, set `MW_LAN_ONLY=1`, then run `backend\build_msvc.bat`. To stage a portable application, run `cmake --install build --prefix dist --component app` followed by `windeployqt --release dist\MoonlightWeb.exe`. Copy Qt's `plugins\tls\qopensslbackend.dll` into `dist\tls` as in the [upstream release workflow](https://github.com/linckosz/moonlight-web/blob/v0.5.0/.github/workflows/release.yml).

## Gateway

Start the compiled application in the signed-in Windows session with the [example settings](moonlightweb-settings.json.example) copied to a private settings file passed via `--config`. Use `https://localhost:8472/admin` for local administration. MoonlightWeb pairs remote browsers with its own access PIN after Cloudflare Access.

Run [Caddyfile](Caddyfile) with `GATEWAY_CERT` and `GATEWAY_KEY` set to the existing gateway certificate and key. Set `MOONLIGHT_ORIGIN_CERT` to the MoonlightWeb local certificate at `%APPDATA%\MoonlightWeb\MoonlightWeb\cert\local-cert.pem`. Caddy listens on `127.0.0.1:8470` and verifies MoonlightWeb's HTTPS origin. The Cloudflare Tunnel verifies the gateway certificate and validates Access for the hostname. The stream uses WebSockets through the tunnel.

On the deployment PC, the **Remote MoonlightWeb** scheduled task starts the compiled host, gateway and connector at Windows sign-in. Its files are under `%LOCALAPPDATA%\MoonlightWeb Standalone`.
