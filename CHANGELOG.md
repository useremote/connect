# Changelog

## Unreleased

- Added Moonlight Web Stream to the chooser, activated its gateway route, and verified that Cloudflare Access challenges signed-out browser and WebSocket requests.
- Built Moonlight Web Stream from pinned source and verified its loopback login page and signed-out API and WebSocket denials. Local pairing and playback remain pending.
- Extended the native launcher to manage LuminalShine and the Caddy gateway. Verified the live four-service handoff and toggle, leaving all four services online.
- Added a locally verified chooser at `/` with `/mesh/` and `/luminal/` routes behind a loopback HTTPS gateway. Public cutover and authenticated streaming through the new paths remain pending.
- Verified and started the LuminalShine portable release on loopback after confirming an independent recovery path. The operator confirmed browser playback and the host showed a 1080p H.264 NVENC session. Direct client tests and external access remain pending.

- Added a native Rust Windows launcher with loopback readiness checks and a system tray Quit action. Verified the handoff from the initial foreground connector and added sign-in and Start menu shortcuts.
- Added **Toggle On/Off** and verified that it starts and stops both services while the launcher stays open.
- Documented the native MeshCentral deployment, with separate loopback listeners proposed for browser and same-host agent traffic.
- Documented independent Access and MeshCentral authentication, a patched-runtime requirement, manual configuration gates, rollback, and endpoint verification.
- Added the complete sanitized project brief and repository exclusions for deployment state.
- Created and verified the empty private documentation repository.
- Verified and extracted a portable patched Node.js runtime, installed the MeshCentral candidate with lifecycle scripts disabled, and checked npm signatures.
- Paused first startup after the Windows dependency audit reported high and critical findings.
- Prepared a Linux-targeted MeshCentral dependency tree with verified registry signatures and zero npm audit findings. WSL 2 startup awaits operator installation and validation.
- Prepared and verified a native Windows loopback build. The operator created the first account, enabled 2FA, enrolled MeshAgent, and confirmed the browser desktop connection. Service state and loopback transport were verified independently.
- Staged the official Windows cloudflared binary, validated example ingress rules offline, and documented whole-host Access and origin TLS settings for the next stage.
- Reviewed the operator's Access policy and verified an approved two-host MeshCentral origin allowlist update and restart. Public route activation is pending.
- Confirmed that the operator's dedicated connector is running. Public routing awaits explicit approval and live verification.
- Recorded the operator's reported success through the approved Access-protected route. Independently verified that signed-out browser and WebSocket requests are redirected to Access.
- Recorded research and read-only diagnostics. Runtime and deployment tests are pending.
