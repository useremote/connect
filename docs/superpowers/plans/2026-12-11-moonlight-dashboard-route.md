# Moonlight dashboard route implementation plan

**Goal** — Add Moonlight Web Stream to the existing remote desktop chooser.

**Architecture** — Keep the existing Cloudflare Access gate and give the bridge its own path and login. Forward WebSockets to the local bridge with an origin check and a stream time limit.

**Spec** — Add Moonlight Web Stream as a third option on the current site.

- [x] Add a native chooser link and the prefixed Caddy route. The existing link pattern matches the navigation examples in [shadcn](https://ui.shadcn.com/docs/components/base/card) and [21st](https://preview.21st.dev/blog/react-card-components).
- [x] Test the link, path redirect, login page, signed-out host list, WebSocket origin check and signed-out upgrade through an isolated gateway.
- [x] Disable first-account setup before activation. Back up the private deployment before replacing its gateway and chooser files.
- [x] Activate during an approved service restart and verify Cloudflare Access still challenges signed-out requests.
- [ ] Test authenticated playback on an authorized client.
