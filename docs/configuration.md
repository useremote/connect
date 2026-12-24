# Configuration

Remote Connect is set up in its window. These are the environment variables it reads and the files it keeps. The server has [its own page](https://github.com/useremote/server/blob/main/docs/configuration.md).

## Environment variables

| Variable | Default | Effect |
| --- | --- | --- |
| `REMOTE_UPDATE_REPO` | `useremote/connect` | GitHub repository whose releases the update check reads |
| `REMOTE_UPDATE_TOKEN` | `GITHUB_TOKEN`, then none | Token that can read that repository's releases |
| `REMOTE_ENGINE` | `remote-engine.exe` beside the app | Absolute path of the engine, for development |
| `REMOTE_ORIGIN` | none | Fixes the dashboard address for one run, ahead of the saved one. A code from another dashboard is then refused |
| `REMOTE_POWER_DRY_RUN` | off | Development only. `1` logs accepted restart, sleep and shut down requests without performing them |
| `REMOTE_RELEASE_PUBLIC_KEY`, `REMOTE_RELEASE_MLDSA65_PUBLIC_KEY` | none | Public keys for Stable releases. Read when building the app, not at run time. Without the first, the app offers no Stable updates |
| `REMOTE_PRERELEASE_PUBLIC_KEY`, `REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY` | none | The same for Dev releases |

The release workflow signs each release manifest with both Ed25519 and ML-DSA-65 in protected environments. Stable uses `release` on `main`, and Dev uses `release-prerelease` on `dev`. Set the public variables when building the app. Keep private keys exclusively in the signing environment. See [release signing](security.md#release-signing).

## Dashboard address

No dashboard address is built into Remote Connect, since each self-hoster runs their own. In the dashboard choose **Add device**. On the computer you're adding, choose **Pair on this device** there, which opens Remote Connect with the code, or copy the pairing code and paste it under **Pair** in Remote Connect. The code (`RMT1-...`) carries the dashboard's address, a one-time secret and, for a dashboard on this network with its own certificate, that certificate's key. Remote Connect asks "Pair with <host>?" before it connects. The code works once, for 10 minutes, and a new one or closing Add device withdraws it. `REMOTE_ORIGIN` fixes the address for one run, and a code for another dashboard is then refused. The host accepts HTTPS and loopback HTTP, pins localhost to 127.0.0.1 and saves the origin in connection.json.

A dashboard on this network with its own certificate, such as Remote Server in `lan` mode, works without a domain or a certificate Windows trusts: the code carries its key, Remote Connect connects only to that key and remembers it in connection.json. Only https addresses on this network can be pinned: private, link-local and 100.64/10 addresses, single-label names such as `nas`, and names ending in `.local`, `.lan`, `.home`, `.home.arpa`, `.internal` or `.localdomain`. A public address needs a certificate Windows trusts. If the dashboard is reinstalled with a new key, open Diagnostics, select Run tests, then Forget this pairing, and pair again. See [pairing](security.md#pairing-and-device-credentials).

Once paired, choose Start to enable capture. Stop disables capture while the control connection keeps checking registration. Use Unpair while connected, or remove the computer in the dashboard. Unpair while the dashboard can't be reached only deletes the credential on this computer, after a confirmation. The dashboard lists the device until you remove it there, and the forgotten credential can no longer connect.

## Updates

The update check runs every 30 minutes against the `version` in `tauri.conf.json`. Each signed manifest records the host-to-dashboard protocol (`BRIDGE_PROTOCOL` in `src/bridge.rs`), and the dashboard sends its protocol when the app connects. The app offers only releases with that protocol. Until the dashboard has connected, it offers only releases with its own protocol. Manifests without the field count as protocol 1.

## Files

The Remote Connect installer from `npm run build -- --installer` puts `Remote.exe`, `remote-engine.exe` and `remote-uac-helper.exe` in one folder, which is where the app looks for the engine, so `REMOTE_ENGINE` is not needed. The settings below live outside that folder and survive installing and updating, and uninstalling unless "Delete the application data" is ticked. See [development](development.md#windows-installer).

Device name and icon are saved to `device.json` in the app config folder, `%APPDATA%\dev.remote.host\` on Windows. Restore puts the Windows computer name back. The same folder holds `settings.json` (Start automatically, notifications, Keep running when closed, Share system details, waking others and the viewer allow list), `power.json` (allowed power actions), `terminal.json` (the remote terminal opt-in) and `transfer.json` (clipboard and file transfer opt-ins) and, while the emergency lock is on, `emergency-lock`. A `settings.json` that can't be read counts as the most restrictive settings until one is changed. See [host controls](security.md#host-controls).

What people may do on this computer is set per computer, not per user, in `%ProgramData%\Remote\host-policy.json`: `{"level":"view"}`, `"control"` or `"administrative"`. The installer asks, with Control preselected, and **Maximum access** on Home changes it after a Windows administrator approves. The file counts only when Administrators or SYSTEM own it and its folder; one that exists but doesn't count is View only. Without it the level is Control. Installs from before this setting have no file, so after updating, the terminal and administrator windows are off: the first launch says so once, in a Windows notification and in the window, with Allow administrative control. Choose Administrative there, on Home or in the installer to turn them back on. Silent installs (`/S`) keep Control. See [host controls](security.md#host-controls).

The Diagnostics page checks the dashboard connection, pairing, engine, display driver, lock and updates, and Fix issues offers the matching repairs. `remote-host://` links open the running app; the installer registers them for the current user and the uninstaller removes them.

Start with Windows writes `"<path>\Remote.exe"` to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, or `"<path>\Remote.exe" --minimized` when Start in the notification area is on. `--minimized` starts Remote Connect without its window if the notification area icon can be created. The device credential from pairing is not in this folder. It is in Windows Credential Manager as `Remote host/<dashboard address>`. Removing the device in the dashboard deletes it, and the computer is then a new, unpaired device.
