# Browser Remote Desktop Implementation Plan

> **For implementers:** Use checkbox steps to track progress.

**Goal:** Establish an operator-approved, browser-based path to one Windows 11 Home desktop.

**Architecture:** Cloudflare Access protects the native MeshCentral UI and all browser requests. The same-host MeshAgent uses a dedicated loopback TLS listener.

**Tech Stack:** MeshCentral, MeshAgent, Node.js LTS, Cloudflare Access and Tunnel, Gitleaks.

**Spec:** [Sanitized project prompt](../../../PROMPT.md).

## Global constraints

The operator applies manual settings, handles credentials and authorizes network exposure. Keep Secure Desktop, UAC, Defender and the firewall enabled. Keep deployment state outside Git and the repository private. Use MeshCentral's native UI.

## Review focus

Agent and relay endpoint selection, Access coverage for all hostnames and paths, reauthentication after session expiry, monitor-off capture, and Secure Desktop behavior under a standard Windows account.

## Execution gates

- [x] Review upstream releases, architecture and Windows diagnostics.
- [x] Draft reusable documentation and the verification record.
- [x] Create an empty private repository using the authorized GitHub account.
- [x] Verify the patched runtime and install the MeshCentral candidate in a separate test directory.
- [x] Prepare a native Windows loopback candidate and document its residual dependency risk and foreground-only test boundary.
- [x] Apply the local configuration and verify the operator-enrolled MeshAgent connection.
- [ ] Test native browser desktop, monitor-off, Secure Desktop and device permissions.
- [ ] Verify cloudflared and prepare the staged Access and Tunnel settings with the operator.
- [ ] Complete verification and independent review before asking for authorization to enable external access. Use a separately authorized protected validation endpoint if live testing is required for review.
- [ ] Verify the authorized external hostname, finalize sanitized documentation, inspect staged changes, scan and commit.
- [ ] Complete release readiness review and stop with repository visibility private.
