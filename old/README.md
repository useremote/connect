# Remote

A self-hosted Windows desktop using MeshCentral and MeshAgent, with Cloudflare Access and Tunnel as the browser entry point. The initial deployment uses MeshCentral's built-in web interface. The Windows machine hosts both MeshCentral and the managed session.

## Prerequisites

- A supported Windows PC you administer and a standard Windows user session for daily use.
- A patched Node.js LTS release supported by MeshCentral, npm, and a browser with WebAuthn support.
- A Cloudflare-managed domain, a Zero Trust account, and an identity method suitable for passkey or security-key authentication.
- Local access to the Windows console for enrollment, elevation, and recovery.

## Quick start

1. Review the releases and installation gates in [SETUP.md](SETUP.md). Start with loopback-only validation.
2. Test the native desktop, Secure Desktop, display power behavior, and privilege boundaries.
3. Prepare Access and the tunnel, then follow the approval and verification gates in [docs/verification.md](docs/verification.md).

Read [SECURITY.md](SECURITY.md) for the architecture and limitations. Keep deployment state and credentials in operator-controlled storage outside this repository. This repository documents a proposed deployment. See the [verification record](docs/verification.md) for test status.

For the optional gaming and everyday desktop backend, see the [LuminalShine runbook](docs/luminalshine.md). MeshCentral remains the independent management and recovery path.

The [shared-host dashboard chooser](docs/dashboard-paths.md) is staged locally. It serves the chooser at `/` and the two dashboards under separate paths.

The [Remote dashboard](dashboard/README.md) is a separate web app. Its sign-in flow and device management screens require a real backend adapter before they can be used with a host.
