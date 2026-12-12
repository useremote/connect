# Setup

Work through these stages in order. Operators apply changes and handle identity, enrollment, administrator approvals, and Cloudflare configuration. Keep generated deployment state outside Git.

## 1. Preparation

- Check the current [MeshCentral release notes](https://github.com/Ylianst/MeshCentral/releases), [MeshCentral advisories](https://github.com/Ylianst/MeshCentral/security/advisories), [MeshAgent advisories](https://github.com/Ylianst/MeshAgent/security/advisories), [cloudflared advisories](https://github.com/cloudflare/cloudflared/security/advisories), and [Node.js security releases](https://nodejs.org/en/blog/vulnerability).
- The initial candidate is MeshCentral 1.3.2. The project's npm package reports Node.js >=22.21.1. Use a currently patched LTS runtime. As of 2026-12-11, Node.js 26.15.0 supersedes 26.14.0 with security fixes. A portable official Windows archive can coexist with the existing runtime. Verify the archive against the signed checksums from Node.js. [Node.js 26.15.0 release](https://nodejs.org/en/blog/release/v26.15.0)
- The Windows server wizard adds inbound TCP firewall rules and may add a discovery rule. This architecture uses the project's documented advanced npm installation to control listener bindings from first startup. [Windows installer behavior](https://docs.meshcentral.com/install/windows/) [Advanced npm installation](https://docs.meshcentral.com/install/advanced/)
- Initial diagnostic commands used include `Get-CimInstance Win32_OperatingSystem`, `node --version`, `npm.cmd --version`, `Get-NetFirewallProfile`, `Get-MpComputerStatus`, `powercfg /a`, `Get-NetTCPConnection -State Listen`, `npm.cmd view meshcentral@1.3.2 version engines dist.integrity`, and read-only UAC registry inspection. Logs and machine-specific values belong outside Git.
- For the documentation repository, use private visibility and an empty remote. Use the platform's authenticated workflow as the operator. Inspect `git diff --cached --check` and the full `git diff --cached` before each commit. Run verified [Gitleaks](https://github.com/gitleaks/gitleaks/releases) with `gitleaks git --staged --redact=100 .` before committing and `gitleaks git --redact=100 --log-opts="--all" .` before pushing. Review the repo and history for personal data separately.

## 2. Local MeshCentral validation

**Native Windows foreground validation is prepared. External access requires a separate review.** The initial Windows audit reported ten package findings. A new native install using official registry packages and scoped npm overrides has one remaining finding in `node-windows@0.1.14`, the dependency required by MeshCentral's exact-version check. Two source reviews found that ordinary foreground startup constructs the event logger and never calls the affected `kill(pid)` helper. The review applies to a non-elevated, foreground server with loopback listeners and no plugins. [Verification record](docs/verification.md) [Version check and bootstrap](https://github.com/Ylianst/MeshCentral/blob/1.3.2/meshcentral.js#L4368-L4446) [Affected dependency advisory](https://github.com/advisories/GHSA-53xv-c2hx-5w6q)

For reproducibility, the following commands record the package evaluation. A temporary user-writable directory outside Git housed the portable Node runtime, package tree, lockfile and npm cache. Node's signed checksum manifest was verified using the official release keyring and the archive's SHA-256 matched the manifest. MeshCentral's registry integrity was checked against the previously reviewed metadata. The Windows and authentication dependencies are versions declared in the release's startup code. [Node.js release keys](https://github.com/nodejs/release-keys) [MeshCentral 1.3.2 startup source](https://github.com/Ylianst/MeshCentral/blob/1.3.2/meshcentral.js)

```powershell
node --version
npm.cmd view meshcentral@1.3.2 version engines dist.integrity
npm.cmd install --ignore-scripts --save-exact meshcentral@1.3.2 node-windows@0.1.14 loadavg-windows@1.1.1 otplib@13.4.1
npm.cmd audit signatures --omit=dev
npm.cmd audit --omit=dev
```

The first install above was the baseline. For native Windows validation, the reviewed lockfile adds the MeshCentral-scoped overrides listed below for the Linux candidate and an `optimist`-scoped `minimist@0.2.4` override. Preserve the root manifest and lockfile together. Use `npm ci --ignore-scripts --omit=dev` to reproduce the tree and rerun both audits. A similar Linux candidate is optional. [npm overrides](https://docs.npmjs.com/cli/v11/configuring-npm/package-json#overrides)

### First native Windows startup

The operator saves the following JSON as `meshcentral-data/config.json` inside the reviewed Windows installation directory. The IPv4 loopback address also supplies a dotted certificate name. A bare `localhost` certificate name would switch this release to LAN discovery. The server generates its local certificates and keys during first startup. [Candidate schema](https://github.com/Ylianst/MeshCentral/blob/1.3.2/meshcentral-config-schema.json) [Certificate and run-mode selection](https://github.com/Ylianst/MeshCentral/blob/1.3.2/meshcentral.js#L1989)

```json
{
  "settings": {
    "cert": "127.0.0.1",
    "port": 8443,
    "portBind": "127.0.0.1",
    "exactPorts": true,
    "WANonly": true,
    "redirPort": 0,
    "mpsPort": 0,
    "agentPort": 8444,
    "agentPortBind": "127.0.0.1",
    "agentAliasDNS": "127.0.0.1",
    "agentAliasPort": 8444,
    "agentPortTls": true,
    "selfUpdate": false,
    "webRTC": false,
    "sessionTime": 15
  },
  "domains": {
    "": {
      "newAccounts": false,
      "allowedOrigin": false,
      "guestDeviceSharing": false,
      "twoFactorCookieDurationDays": 0,
      "agentInviteCodes": false
    }
  }
}
```

In regular PowerShell, start the server from the installation directory by passing `./node_modules/meshcentral` to the verified absolute path of `node.exe`. Keep it in the foreground. If an installation, firewall, or elevation prompt appears, cancel it and stop the server. Before opening the browser, check `Get-NetTCPConnection -State Listen -LocalPort 8443,8444` in a separate PowerShell and confirm both listeners use `127.0.0.1`. If any unexpected address appears, stop with Ctrl+C. The local browser address will be `https://127.0.0.1:8443`. Verify the generated certificate from the console before trusting it and keep any trust scoped to the test. Stop after listener verification and confirm before creating an account, enrolling an agent, or changing Cloudflare.

### Linux server on WSL 2 candidate

Linux runs the published MeshCentral package without its Windows service dependency. MeshAgent still runs on the Windows desktop. A separate candidate lockfile resolved the official MeshCentral 1.3.2 package and `otplib@13.4.1` for Linux x64. The root npm manifest scoped overrides to MeshCentral: `ws@8.21.1` → `8.23.2`, `node-forge` → `1.4.4`, `express` → `qs@6.17.2`, and `express-handlebars` → `glob@14.0.6`. These are operator-maintained package selections. Reproduce them with `npm ci --ignore-scripts --omit=dev` using the reviewed lockfile. Verify signatures and rerun the production dependency audit before first startup. [MeshCentral npm installation](https://docs.meshcentral.com/install/advanced/) [npm overrides](https://docs.npmjs.com/cli/v11/configuring-npm/package-json#overrides)

WSL installation requires operator approval, administrative privileges, and a restart. On an eligible owned PC the operator can save open work and run `wsl --install -d Ubuntu` in an elevated PowerShell, then restart and complete the distro's account setup locally. Confirm WSL 2 with `wsl --list --verbose`. Consult Microsoft's uninstall instructions for rollback and export any existing Linux data before removing a distro. Before enrolling the agent, verify that required ports are reachable from Windows loopback and unreachable from the LAN. WSL forwarding behavior and MeshCentral runtime compatibility with the overrides remain unverified. [Install WSL](https://learn.microsoft.com/en-us/windows/wsl/install) [WSL networking](https://learn.microsoft.com/en-us/windows/wsl/networking)

| Exact setting | Value | Class | Reason |
| --- | --- | --- | --- |
| `settings.portBind` | Loopback address matching the browser origin target | MUST | Prevent direct network access to the browser listener. |
| `settings.port` | Available unprivileged TCP port | MUST | Isolate the local browser listener and verify its binding. |
| `settings.exactPorts` | `true` for the local test | MUST | Fail on port conflict so listener verification uses the intended ports. |
| `settings.redirPort` | `0` | MUST | Disable the separate HTTP listener. |
| `settings.mpsPort` | `0` | MUST | Disable the Intel AMT listener. |
| `settings.WANonly` | `true` | SHOULD | Use explicit server names and avoid discovery for this topology. |
| `settings.cert` | Local origin name for initial testing | MUST | Sets the server name used for initial TLS. Treat any later name change as a separately tested migration. |
| `domains[""].newAccounts` | `false` | MUST | Release 1.3.2 allows the first operator on an empty default domain. After bootstrap, verify that further public signups are denied. |
| `domains[""].allowedOrigin` | `false` for the built-in origin rules, or exact required hosts after testing | MUST | Preserve WebSocket origin restrictions. |
| `domains[""].guestDeviceSharing` | `false` | MUST | Disable guest desktop and terminal links. |
| `domains[""].twoFactorCookieDurationDays` | `0` | SHOULD | Remove the browser's option to remember its MeshCentral second factor. |
| `domains[""].agentInviteCodes` | `false` | SHOULD | Keep agent enrollment operator-controlled. |
| `settings.webRTC` | `false` | SHOULD | Keep desktop transport on the authenticated server relay. |
| `settings.sessionTime` | `15` minutes as a test baseline | SHOULD | Sets MeshCentral's cookie lifetime. Measure renewal and active connection behavior. |
| `settings.sessionSameSite` | `lax` or stricter if verified | SHOULD | Protects browser cookies in cross-site contexts. |
| `settings.selfUpdate` | `false` with a patch-review schedule | SHOULD | Keeps updates deliberate and reproducible. Critical fixes require prompt review. |
| `domains[""].title` | Generic or operator-selected | OPTIONAL | Cosmetic and unrelated to identity. |
| `settings.ignoreAgentHashCheck` | Disabled | AVOID enabling | Preserve agent validation. |

Create the initial operator from the physical console and secure it with MeshCentral's available WebAuthn security-key option. For everyday use assign the minimum device-group permissions to a separate user. Verify which functions the selected build grants with desktop rights. Install the MeshAgent build served by the pinned MeshCentral release as a Windows service through its normal installer with the operator present. Confirm the supported default pinned agent files are present before installing. The Windows build pinned by 1.3.2 predates a Secure Desktop transition fix. Test for prompt visibility, input, and delay on the installed build. [MeshAgent release integrity](https://github.com/Ylianst/MeshAgent/blob/master/docs/releases.md) [Pinned Windows builds](https://github.com/Ylianst/MeshCentral/blob/1.3.2/agents/agent-defaults.json) [Secure Desktop transition fix](https://github.com/Ylianst/MeshAgent/pull/348)

| Exact setting or action | Value | Class | Reason |
| --- | --- | --- | --- |
| `EnableLUA` | `1` | MUST | Preserve UAC. |
| `PromptOnSecureDesktop` | `1` | MUST | Windows forces elevation prompts onto Secure Desktop. |
| `ConsentPromptBehaviorUser` | Credential prompt with Secure Desktop enabled | MUST | Standard users must provide administrator credentials. |
| MeshAgent installer **Install** | Installed Windows service | MUST for Secure Desktop testing | The interactive agent lacks the service privileges needed to capture UAC. |
| MeshAgent console **uac interactive** | Leave unused | AVOID | Moves UAC prompts away from Secure Desktop. |
| Device group name | Operator-selected | OPTIONAL | A label. Permissions must be verified independently. |

Run the local tests in [docs/verification.md](docs/verification.md). If capture fails on Secure Desktop, use the physical Windows console for elevation. For monitor-off failures, test whether Windows still detects the display and consult the PC, GPU, or monitor vendor for supported display behavior.

## 3. Cloudflare preparation

Keep local validation on the loopback HTTPS address. The operator can prepare an Access application before the tunnel has an origin route. In the Cloudflare Zero Trust dashboard, open **Access controls → Applications → Create new application**, select **Self-hosted and private**, and enter the intended browser hostname under **Add public hostname**. Leave the path blank for whole-host coverage. Include just the operator's individual email address in the **Allow** policy. Use the **Passkeys** identity provider for the application where available and complete enrollment personally when the protected login page is reachable. Keep DNS and the tunnel's published application route pending until independent review and explicit operator approval. [Cloudflare Access public applications](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/self-hosted-public-app/) [Cloudflare Access passkeys](https://developers.cloudflare.com/cloudflare-one/integrations/identity-providers/passkeys/)

Inventory existing connectors before starting a new one. Use the official [cloudflared releases](https://github.com/cloudflare/cloudflared/releases) and validate the Windows artifact digest. Preserve pre-existing connector processes, services, credentials, and routes. Recheck both localhost bindings before publication. The reviewed candidate routes only the MeshCentral browser listener. The agent stays on its dedicated loopback listener.

| Exact setting | Value | Class | Reason |
| --- | --- | --- | --- |
| Access application type | **Self-hosted and private** | MUST | Protects this browser origin. |
| **Public hostname** | Exact browser hostname, entire host | MUST | Covers the UI, WebSockets, and all application paths. |
| Policy **Action** / **Include → Emails** | **Allow** / exact authorized email addresses | MUST | Restricts admission to the explicit identities. |
| Policy **Require → Login Methods** | **Passkeys** when using the native passkeys provider | MUST for this policy design | Applies the login-method requirement in addition to the email allowlist. |
| Application **Accept all available identity providers** | Off, with only **Passkeys** selected for this design | SHOULD | Offers only the method that can satisfy the policy and simplifies first-time enrollment. |
| **MFA settings** | FIDO2 where supported and appropriate for the selected login method | SHOULD | Verify interactive reauthentication and recovery. |
| **Global session duration** | **15 minutes** if compatible with other apps on the account | SHOULD | Bounds Access identity reuse across the account. Existing applications are affected. |
| Application **Session duration** | **15 minutes** to start | SHOULD | Limits the application token on new requests. |
| Policy **Action** | **Bypass** / broad **Service Auth** | AVOID | Keep the browser gate on every application path. |
| **Public path overrides** | None | MUST | Keep all MeshCentral routes subject to Access. |
| Tunnel **Protect with Access** | On for the exact application audience | MUST | Have cloudflared validate the Access JWT before proxying. |
| Tunnel service | Validated loopback origin | MUST | Preserve local isolation and certificate verification when using HTTPS. |
| Tunnel **CA Pool** (`caPool`) | Absolute local path to MeshCentral's public root CA file, readable by the connector | MUST for private origin CA | Gives cloudflared narrowly scoped trust for the origin without importing the CA system-wide. |
| Tunnel **Origin Server Name** (`originServerName`) | TLS identity in the origin certificate. For the local example, `127.0.0.1`. | MUST when overriding the default | Verify the local TLS endpoint while the browser uses the public hostname. |
| Tunnel **Match SNI to host** (`matchSNItoHost`) | Off for the local certificate | MUST | Prevents the public HTTP hostname from overriding the local TLS name. |
| Tunnel **Disable TLS certificate verification** (`noTLSVerify`) | Off | MUST | Preserve origin certificate verification. |
| Final catch-all tunnel ingress rule | `http_status:404` | MUST for a locally managed tunnel | Reject hostnames with no explicit route. |
| Cloudflare **WebSockets** | On | MUST | Required for the native remote protocol. |

[Cloudflare Access session management](https://developers.cloudflare.com/cloudflare-one/access-controls/access-settings/session-management/) · [Passkeys](https://developers.cloudflare.com/cloudflare-one/integrations/identity-providers/passkeys/) · [MFA policy](https://developers.cloudflare.com/cloudflare-one/access-controls/policies/mfa-requirements/) · [Tunnel origin parameters](https://developers.cloudflare.com/tunnel/reference/origin-parameters/)

For a locally managed tunnel, run `cloudflared tunnel --config <path-to-config> ingress validate` against the reviewed configuration file. Use `ingress rule <test-url>` to verify that the browser hostname and its relay path select the protected HTTPS origin and that another hostname selects the 404 rule. This local check exercises rule selection. Live Access enforcement requires a separate test after approval.

Before routing the public hostname, set `domains[""].allowedOrigin` to an array containing exactly `127.0.0.1` and the intended browser hostname without a scheme or port. Keep the default MeshCentral domain and its loopback certificate. This release checks the browser control WebSocket's Origin against the certificate hostname by default. Back up the existing configuration, restart, and verify both listener bindings and agent reconnection. For TLS, retain the local origin identity while forwarding the original public HTTP Host. [MeshCentral origin check](https://github.com/Ylianst/MeshCentral/blob/1.3.2/webserver.js#L6841-L6856)

### Same-host agent connection

Establish the separate TLS listener in local testing. The release source exposes both agent-control and relay WebSockets on it. The main listener also registers agent endpoints, so apply Access to the whole browser hostname. Use the MeshCentral default domain (`""`) so the browser hostname and loopback agent share one tenant. Avoid native push-to-device MFA in this topology because its browser flow uses the agent alias. Enroll WebAuthn on the intended browser hostname and retain the documented operator recovery method. Verify the agent endpoint, certificate checks, and relay behavior before approving public access. [MeshCentral 1.3.2 webserver](https://github.com/Ylianst/MeshCentral/blob/1.3.2/webserver.js)

| Exact setting | Value | Class | Reason |
| --- | --- | --- | --- |
| `settings.agentPort` | Another available unprivileged port | MUST for this design | Creates a separate listener for agents. |
| `settings.agentPortBind` | Loopback address | MUST | Keep the agent listener inaccessible from outside the host. |
| `settings.agentAliasDNS` | Loopback name resolving to the selected listener address | MUST | Direct the agent to its local endpoint. |
| `settings.agentAliasPort` | Dedicated listener port, or omit when it matches `agentPort` | SHOULD | Keeps downloaded enrollment artifacts aligned with the listener. |
| `settings.agentPortTls` | `true` | MUST | Keep agent TLS and native certificate checks. |

## 4. Recovery and rollback

- Local verification failure: stop the foreground server with Ctrl+C. The operator may uninstall the enrolled agent with its original installer if needed. Remove trust only for the temporary local certificate if it was added.
- Before changing versions, bindings, or TLS, back up the MeshCentral state and keys to private encrypted storage. Save the version and lockfile. Restore the matching application and state together while disconnected from the tunnel. Treat a private key or state disclosure as a credential incident.
- External access incident: the operator removes the specific published route or stops its dedicated connector, revokes Access sessions and MeshCentral access, then checks that existing desktop connections have ended. Preserve logs securely. Review other routes before stopping a shared connector.
- After any rollback, rerun binding, authorization and session tests. Keep emergency local console access available.
## Optional Windows launcher

Build the native launcher with `cargo build --release --locked --manifest-path launcher/Cargo.toml` on Windows. Copy `launcher/target/release/remote.exe` to a directory owned by your Windows user and rename it `Remote.exe`. Keep the launcher, its settings, and Windows Credential Manager entry outside the checkout.

Create `launcher.ini` next to the executable using the paths for your existing, verified installation. The MeshCentral directory is the directory containing `node_modules` and `meshcentral-data`. Use the actual loopback ports from that installation and an unused loopback port for the cloudflared readiness endpoint.

```ini
node=C:\path\to\node.exe
meshcentral=C:\path\to\meshcentral-install
cloudflared=C:\path\to\cloudflared.exe
browser_port=8443
agent_port=8444
metrics_port=49312
```

For the [shared-host chooser](docs/dashboard-paths.md), add all six settings below. Keep the existing ports, credential and tunnel configuration. The launcher uses the connector token independently of the tunnel's display name.

```ini
luminal=C:\path\to\luminalshine.exe
luminal_config=C:\path\to\sunshine.conf
luminal_port=47990
gateway=C:\path\to\caddy.exe
gateway_config=C:\path\to\gateway\Caddyfile
gateway_port=8470
```

Create `connector.yml` next to the executable with the single line `{}`. The remotely managed tunnel supplies the approved origin configuration. This file keeps the launcher from loading settings from an existing default cloudflared configuration.

| Setting | Recommended value | Classification | Reason |
| --- | --- | --- | --- |
| Credential Manager → Windows Credentials → Add a generic credential → Internet or network address | `Remote Launcher/cloudflared` | MUST | The launcher uses this credential first and also accepts the previous credential name on existing installations. |
| User name | `cloudflared` | OPTIONAL | This is a descriptive label. |
| Password | The tunnel connector token, entered directly by its owner | MUST | Windows stores the token for the signed-in user. Processes running as that user can read generic credentials. The launcher passes the token to cloudflared through its private child environment. |
| Windows Startup folder (`shell:startup`) | A shortcut to `Remote.exe` | OPTIONAL | Opens the window at sign-in. The toggle explicitly starts remote access. |

To hand off separately running services, stop the matching cloudflared, gateway, LuminalShine and MeshCentral instances through their original launchers or terminals. Leave other tunnels and the Mesh Agent service running. Click **Start**. MeshCentral becomes green when both of its loopback listeners accept connections. LuminalShine and Caddy become green when their respective local listeners accept connections. The connector starts after the configured origins and gateway are ready, and becomes green when its own readiness endpoint returns HTTP 200. These indicators describe local service state. A browser stream has its own WebRTC connection. Click **Stop** to stop the managed services. Closing the window leaves the launcher in the Windows notification area. Its right-click menu offers **Start** or **Stop** and **Quit**, which immediately terminates the launcher and its managed services.

The window’s X hides it in the system tray. Select **Quit** in the tray menu to stop the managed process trees. To undo sign-in startup, remove the launcher shortcut from `shell:startup`. To remove the saved credential, delete its entry in Windows Credential Manager and rotate the tunnel token in Cloudflare if you need to invalidate it.

For Flow Launcher, add a shortcut named `Remote` to the current user's Start menu Programs folder (`shell:programs`). Flow Launcher's Program plugin indexes that folder. [Flow Launcher usage tips](https://github.com/Flow-Launcher/docs/blob/main/usage-tips.md)
