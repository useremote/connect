# Security

## Architecture and trust

Browser → Cloudflare Access → Cloudflare Tunnel → MeshCentral browser listener on loopback.

MeshAgent → dedicated MeshCentral agent listener on loopback. Both apply MeshCentral's native authorization and agent authentication. The browser and agent hold separate WebSocket connections to MeshCentral for remote desktop relay. This topology is a candidate until verified on the installed release.

Cloudflare handles identity at the edge. Cover the entire public browser hostname with Access and require JWT validation in cloudflared for the same application audience. MeshCentral maintains its own accounts, device rights, and relay authorization. Keep the origin private, restrict listeners to loopback, disable unused listeners, and preserve certificate validation. Protect MeshCentral account recovery and the Cloudflare administrator account as separate high-value entry points. [Cloudflare identity-gated edge reference](https://developers.cloudflare.com/reference-architecture/architectures/identity-gated-edge/)

## Threat model and deployment gates

| Risk | Control and verification |
| --- | --- |
| Unauthenticated visitor probes device status or a relay | Protect every browser path and test a fresh browser against representative UI, data and WebSocket endpoints. |
| Valid identity lacks device rights | Allow only approved identities at Access. Check server-side MeshCentral denial with a restricted account. |
| Alternate hostname reaches the origin | Publish one approved route. Check connector and DNS inventories, host routing, and origin binding. |
| Stolen session or active remote connection | Use passkeys or FIDO2, short token lifetime, native logout and Access logout. Test fresh connections and existing sockets separately. |
| Agent impersonation or leaked enrollment | Keep default agent certificate checks, protect enrollment artifacts, and keep the agent between loopback peers. |
| Privileged agent or origin compromise | The installed agent service can access Windows Secure Desktop. Apply upstream patches promptly, restrict device and operator permissions, and treat the host and MeshCentral server as highly trusted. |
| Repository disclosure | Keep deployment configuration, enrollment material, and logs outside Git. Review staged content and complete history before release. |

## Known limits

- Cloudflare Free supports small Access deployments. Confirm passkey enrollment, MFA rules, identity isolation and any plan-specific availability on the target account before publishing. [Cloudflare Access plans](https://www.cloudflare.com/sase/products/access/) [Cloudflare passkeys](https://developers.cloudflare.com/cloudflare-one/integrations/identity-providers/passkeys/)
- Access evaluates requests and the WebSocket handshake. An already upgraded socket can have a different lifetime. Session limits, Cloudflare identity reuse, upstream identity sessions, and MeshCentral cookie refresh can all affect when a new prompt appears. End the desktop connection, log out of MeshCentral, and visit the application's `/cdn-cgi/access/logout`. Verify reentry and revocation behavior. [Session management](https://developers.cloudflare.com/cloudflare-one/access-controls/access-settings/session-management/) [Cloudflare WebSockets](https://developers.cloudflare.com/network/websockets/)
- MeshCentral's Windows agent uses browser-based console capture independent of Windows RDP hosting. Windows 11 Home compatibility, fullscreen, keyboard input, monitor-off capture, and native UAC interaction require local tests. Windows UAC credentials belong to Windows. The remote browser's Access or WebAuthn session does not supply them. [MeshAgent](https://github.com/Ylianst/MeshAgent) [MeshCentral maintainer's Secure Desktop explanation](https://github.com/Ylianst/MeshCentral/issues/2677) [Microsoft UAC settings](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/user-account-control/settings-and-configuration)
- A powered-off PC cannot serve MeshCentral in this topology. Monitor power-off and system sleep are separately tested states. Additional devices will require a separate review of private agent connectivity and group rights.
- Future Pages integration must keep public content independent of origin status. Authenticate before invoking any device API and authorize every data operation on the server. Protect custom and production hostnames, branch aliases, and unique preview URLs. Pages' preview Access toggle covers previews only. Verify or disable all alternate paths before publication. [Cloudflare Pages preview protection](https://developers.cloudflare.com/pages/configuration/preview-deployments/) [Pages custom domains](https://developers.cloudflare.com/pages/configuration/custom-domains/)

## Vulnerability reporting

Contact the deployment operator directly through an established private channel for deployment incidents. For an upstream defect, use the applicable project's private security-reporting process. Include versions, impact and sanitized evidence. Omit credentials, tokens, private logs, IPs and enrollment material. Use the isolation and revocation steps in [SETUP.md](SETUP.md).
