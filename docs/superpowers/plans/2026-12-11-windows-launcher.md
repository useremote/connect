# Windows launcher implementation plan

- [x] Inspect the running deployment and keep the launcher separate from MeshCentral configuration, Cloudflare settings, and deployment credentials.
- [x] Build a native Windows window with a Connect button, two readiness indicators, and a tray menu with Open and Quit.
- [x] Start the existing binaries under a private Windows job and handle MeshCentral console shutdown on Quit. Load the user-provisioned tunnel credential only during a connection attempt.
- [x] Verify the window and process lifecycle, then install the app and a per-user sign-in shortcut. Document the credential and one-time foreground-process handoff.
- [x] Add a Start menu shortcut and verify that Flow Launcher indexed it.
