# Launcher gateway implementation plan

> **For implementers:** Use checkbox steps to track progress.

**Goal:** Use the existing native toggle for the website gateway and streaming host alongside MeshCentral and cloudflared.

**Architecture:** The launcher starts only explicitly configured executables and owns their process trees. It waits for local origins before starting the gateway and for the gateway before starting cloudflared. The externally managed tunnel uses its stored credential, so its display name is independent of the launcher.

**Tech stack:** Rust, Windows job objects and the existing loopback services.

- [x] Extend the launcher configuration with a paired gateway and streaming section.
- [x] Show separate dashboard gateway and LuminalShine states.
- [x] Verify the approved live handoff, restart and shutdown.
- [x] Document the handoff and streaming diagnostic findings.
