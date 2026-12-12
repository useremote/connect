# Remote launcher redesign implementation plan

> Use checkbox steps to track progress.

**Goal**  Keep the launcher responsive and expose service status and lifecycle controls.

**Architecture**  A Rust worker owns the existing backend and publishes lifecycle snapshots. Win32 renders the window and tray. GDI+ draws anti-aliased indicators and button outlines.

**Tech stack**  Rust, windows-sys, Win32, and Kumo button styling adapted to native controls.

**Spec**  The launcher redesign requested in this conversation.

## Work

- [x] Move `Backend::connect`, `poll`, and `disconnect` into a serialized worker in `launcher/src/worker.rs`. Publish starting, running, stopping, and stopped states.
- [x] Replace the native caption and checkbox in `launcher/src/main.rs`. Verify the Start and Stop variants, service status, keyboard focus, and reduced motion.
- [x] Tie the tray action to the same lifecycle and verify close, reopen, and hard quit with the four services running. Compare window-response probes during normal shutdown before and after the change.
