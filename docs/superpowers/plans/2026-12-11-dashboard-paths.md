# Dashboard paths implementation plan

> **For implementers:** Use checkbox steps to track progress.

**Goal** — Serve a chooser at `/` with both remote dashboards under the same hostname.

**Architecture** — A loopback Caddy gateway serves the chooser and routes the two dashboard paths independently. Cloudflare Access continues to protect the entire hostname. MeshCentral remains the fallback for legacy request paths and its active connector stays in place until an approved cutover.

**Tech stack** — Caddy, static HTML and CSS, the tagged LuminalShine web bundle, and Cloudflare Tunnel.

## Constraints

Keep the live MeshCentral service and Cloudflare route available during staging. Preserve application authentication, HTTPS verification and private origin bindings. Keep generated application assets and certificates outside Git.

## Review focus

Test the exact root, both canonical redirects, deep links, unauthorized API handling, legacy MeshCentral paths and streaming transports. A shared hostname is one browser origin. Both dashboards and their scripts must be trusted under the same access policy.

- [x] Inspect both native routes and the live listeners.
- [x] Add the chooser, gateway configuration and version-specific bundle adapter.
- [x] Verify routing with no public route change and exercise the chooser at desktop and phone widths.
- [ ] Verify authenticated MeshCentral and LuminalShine paths and media before asking the operator to cut over the public route.

## Design references

Public examples from [Minimal Gallery](https://minimal.gallery/) and [SaaSFrame](https://www.saasframe.io/) informed the compact layout. [shadcn Button](https://ui.shadcn.com/docs/components/button) and [coss Button](https://coss.com/ui/docs/components/button) informed the navigation affordance. The chooser uses native links because it needs two destinations and the repository has no React runtime. It follows the clear hierarchy and familiar controls of [Apple's button guidance](https://developer.apple.com/design/human-interface-guidelines/buttons).
