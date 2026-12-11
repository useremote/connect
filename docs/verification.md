# Verification record

The [LuminalShine runbook](luminalshine.md#verification) records release integrity, the MeshCentral baseline, and pending streaming checks.

## Windows launcher

| Check | Result |
| --- | --- |
| Locked Rust release build and Clippy with warnings denied | Passed |
| Toggle starts the deployed MeshCentral server and Cloudflare connector | Passed. Both labels turned green, all listeners remained loopback-only, and cloudflared readiness returned HTTP 200. The signed-out public URL redirected to Cloudflare Access during the initial launcher handoff. |
| Toggling off stops both services and keeps the launcher open | Passed. All three listeners stopped and both labels turned red. Toggling on again restored both services. |
| Unified launcher handoff and toggle | Passed. With the six extra settings present, the launcher started MeshCentral, LuminalShine, Caddy and cloudflared. Turning off closed all five configured listeners. Turning on restored all five on loopback, the chooser served HTTPS using the expected certificate, and the public URL redirected signed-out requests to Access. |
| Closing the window preserves a live connection | Passed. The native window hid and all three loopback listeners remained active. |
| Quit stops the processes the launcher started | Passed with local fixtures, including a Node child process that received Ctrl+C. Live Quit was left unverified to keep the approved session available. |
| Sign-in startup | Shortcut target verified. Actual sign-out and sign-in remain unverified. |
| Flow Launcher discovery | Passed. The Program plugin indexed the Start menu shortcut and its expected executable. |


Test on operator-owned or explicitly authorized systems. Record exact versions, test date, result, and sanitized evidence after each run. Use **Passed**, **Failed**, or **Unverified**. Keep deployment-specific evidence outside Git.

| Check | Method and acceptance | Status |
| --- | --- | --- |
| Windows baseline | Read edition, security protection flags, firewall profiles and Secure Desktop settings. The initial diagnostic detected Windows 11 Home with firewall, Defender real-time protection, UAC and Secure Desktop enabled. | Passed |
| GitHub privacy baseline | Use the authenticated GitHub API to confirm the new repository is private and empty. | Passed |
| Node.js security baseline | Compare installed version with current vendor security release. The installed runtime predates the December 9, 2026 security release. | Failed |
| Portable Node.js runtime integrity | Verified the official signed checksum manifest and the Windows archive's SHA-256. Ran the extracted Node.js 26.15.0 binary to confirm its version. | Passed |
| MeshCentral package integrity | Matched the registry integrity for 1.3.2 and verified registry signatures for all 153 installed packages. | Passed |
| Initial Windows dependency audit | Five moderate, two high and three critical package findings, including dependency rollups. The initial `ws` 8.21.1 and `node-windows` 0.1.14 were in affected ranges. The initial tree was superseded by the loopback candidate below. See the [WebSocket advisory](https://github.com/advisories/GHSA-37g9-w4hg-h9qr) and [Windows dependency advisory](https://github.com/advisories/GHSA-53xv-c2hx-5w6q). | Failed |
| Native Windows loopback candidate audit | All 153 registry signatures verified. The patched tree has one residual finding in the explicitly pinned `node-windows`. Two source reviews found no foreground call to the affected process-management helper. This supports a bounded local test. The dependency finding remains open for external deployment. | Failed |
| MeshCentral Linux candidate dependency audit | Registry signature checks passed for all 146 dependencies and npm reported zero known vulnerabilities for the Linux-targeted tree with the documented overrides. This was a package-level check from Windows. | Passed |
| MeshCentral Linux runtime on WSL 2 | Confirm service startup, verify dependency versions after startup, check listener isolation, and repeat application tests with a native Windows agent. WSL is unavailable in the initial environment. | Unverified |
| Native Windows first startup | Started MeshCentral 1.3.2 under the non-elevated portable runtime. The server process owned only the expected IPv4 loopback TCP listeners on 8443 and 8444 and had no UDP listeners. The native page returned HTTP 200 over HTTPS with its hostname and generated certificate chain verified. No Windows trust-store change was needed for the test. | Passed |
| Native MeshAgent enrollment | The operator reported the PC online. Windows showed the Mesh Agent service running and connected to the dedicated loopback listener. UAC and Secure Desktop remained enabled. | Passed |
| Connector inventory | A pre-existing cloudflared process was running from a tool-managed directory. Its binary differs from the staged official candidate. Its routes and credentials were left untouched. | Passed |
| Staged connector and sample ingress | Checked the official x64 cloudflared 2026.12.0 release digest and ran `--version`. Offline ingress validation matched the example browser and relay URLs to the HTTPS loopback origin. An alternate example hostname matched the 404 rule. No Cloudflare account configuration or live route was used in this test. | Passed |
| Test connector startup | The operator reported the dedicated tunnel connected. The staged official connector process was running locally. MeshCentral listeners and the enrolled agent connection remained loopback-only, and the origin CA file was available. | Passed |
| Access application configuration review | Operator-provided screenshots showed a whole-host self-hosted application with no public path overrides and an Allow policy requiring passkeys for explicitly listed addresses. Confirm each address is intentional. The policy duration is 15 minutes. Live authentication and duration behavior still require testing. | Unverified |
| Local origin allowlist and restart | Applied the exact approved browser hostnames and preserved the prior configuration. After restart, HTTPS returned 200 locally with both HTTP Host values while verifying the unchanged loopback certificate. Both listeners remained loopback-only and MeshAgent reconnected. | Passed |
| Origin listener isolation | Confirm MeshCentral bind addresses and deny direct origin access from another owned system. A broadly bound origin can bypass the edge gate. | Unverified |
| Local Windows desktop connection | The operator reported that the device was online and the MeshCentral desktop connection worked. | Passed |
| Fullscreen and standard account | Check browser fullscreen, keyboard and mouse, disconnect, and confirm the captured Windows session is a standard user. | Unverified |
| Monitor off | While the host remains awake, turn off physical monitors and confirm fresh and established sessions can display and accept input. Document display detection changes and sleep separately. | Unverified |
| Secure Desktop UAC | With the installed agent and operator present, invoke a harmless signed elevation prompt from the standard Windows session. Verify visibility, native administrator credential entry by the operator, cancellation, return to desktop, and unchanged Secure Desktop policy. | Unverified |
| Unauthenticated browser and desktop relay | Cookie-free requests for the homepage, browser control WebSocket, and desktop relay WebSocket returned redirects to the Cloudflare Access login. Neither WebSocket upgrade succeeded. | Passed |
| Device privacy with connector unavailable | Repeat signed-out checks with the connector unavailable and verify that the application does not disclose device status. | Unverified |
| Unauthorized identities and device rights | Test a legitimate unlisted identity, then a listed identity without MeshCentral device rights. Both must be denied at their respective layer. | Unverified |
| Alternate hostname | Review all tunnel and DNS routes. Test authorized alternate hostnames for denial and ensure future Pages production and preview hostnames are covered. | Unverified |
| Session expiration and logout | Check Access and MeshCentral timeouts, logout in both layers, fresh sign-in, and a socket held open through expiration and revocation. Record exact observed behavior. | Unverified |
| Document and frontend privacy | Inspect the sanitized project tree, staged files and scanner output. Review any future frontend bundles and complete Git history before public release. | Unverified |
| External desktop | Operator reported that the published route worked after saving it. An independent authenticated desktop test remains pending. | Passed (operator report) |
| Recovery | Documented in SETUP.md. Exercise isolation, account recovery and restore in a controlled environment before depending on remote-only access. | Unverified |
