# Configuration

Every setting of Remote Connect, the files it keeps and the environment variables it reads. The dashboard has [its own page](https://github.com/useremote/server/blob/main/docs/configuration.md).

## Settings

Changes apply at once, unless the table says otherwise. While someone is connected, you can only make changes that allow less.

### Home

| Setting | Default | What it does |
| --- | --- | --- |
| **Start** and **Stop** | Started | Whether people can connect. **Stop** ends every connection. Kept after a restart |
| **Maximum access** | Control | The most anyone may do here: **View only**, **Control** or **Administrative**. Lowering it applies at once. Raising it applies when Remote Connect restarts, with **Restart now** beside it, and Windows asks for an administrator when the level saved for the PC doesn't allow it |
| **Lock**, beside "Anyone using this Windows account can raise this level again" | | Saves a lowered level for the whole PC, so deleting a file can't undo it. Windows asks for an administrator |
| **Edit device** | The Windows name | The name and icon in the dashboard. They stay the same on both sides |

### General

| Setting | Default | What it does |
| --- | --- | --- |
| **Start with Windows** | Offered in setup | Opens Remote Connect in the notification area when you sign in |
| **Keep this computer awake while plugged in** | Off | Prevents sleep while people can connect |
| **Tell me when someone connects** | On | A Windows notification when someone starts or ends a session |
| **Appearance** | System | System, Light or Dark |

### People who connect

| Setting | Default | What it does |
| --- | --- | --- |
| **Answer Windows permission prompts remotely** | Off | See [permission prompts](uac.md). Shown at the Administrative level only |
| **Use the lock screen remotely** | Off | See [the lock screen](uac.md#use-the-lock-screen). Shown once permission prompts are on |
| **Ask me before each connection** | Off | Each session waits up to 60 seconds for your answer. The dashboard can't turn it off. While it's on, the terminal, file manager, power actions and wake requests are off. Always on for a PC paired for a limited time |
| **Disconnect inactive people** | On | The dashboard ends a session after a time without input, and pauses one whose browser tab stays hidden. Its settings hold the times. Switched off, neither happens on this PC. You can't switch it off while someone is connected |
| **Lower quality in hidden tabs** | On | The dashboard lowers the picture while the viewer's browser tab is hidden |
| **Copy and paste** | On | Text, up to 64 KB |
| **Send and receive files** | On | Files up to 256 MB, and the dashboard's Files tab |
| **Automatically check for updates** | On | Looks for a newer version at start and about once a day. It never installs one by itself. Switched off, only **Check for updates** looks. You can't switch it off while someone is connected |

### Advanced settings

| Setting | Default | What it does |
| --- | --- | --- |
| **Hear this computer's sound** | On | Sends sound with the picture |
| **Switch between displays** | On | Lets people choose which display they see |
| **Direction of copy and paste**, **Direction of files** | Both ways | Allows one direction only, to or from this PC |
| **Remote terminal with your Windows account** | On | One PowerShell terminal, at the Administrative level only. See [remote terminal](security.md#remote-terminal) |
| **Restart, sleep or shut down this computer** | On | The dashboard's owner can ask for these |
| **Wake other computers on this network** | On | This PC sends wake packets for the owner's other PCs |
| **Share system details with the dashboard** | On | Sends load, uptime, hardware names, the Windows version, statistics during a session and what the dashboard needs to wake this PC. See [system details](security.md#system-details) |
| **Let the dashboard add virtual displays** | On | See [virtual display](virtual-display.md) |
| **Virtual display driver** | Not installed | Installs or removes the driver. Windows asks for an administrator |
| **Shortcut to stop connections** | Not set | Does what **Stop** does. Ctrl or Alt with a letter or number |
| "The dashboard can't wake this computer" | | Shows only when that is so, with the reason |

## Dashboard address

No address is built in. The pairing code carries it, together with the certificate key of a dashboard on your network that uses its own certificate. The address changes only while the PC is unpaired.

- The address must be HTTPS, or HTTP on this same PC.
- A dashboard at a public address needs a certificate Windows trusts.
- A dashboard on your network can use its own certificate. Remote Connect then connects only to the key in the code. [Pins](security.md#pins) lists the addresses this covers.

**Unpair**, on Home, removes the PC from the dashboard. If the dashboard can't be reached, the PC forgets its credential at once and tells the dashboard later.

## Files

Settings are in `%APPDATA%\dev.remote.host`. They survive installing, updating and, unless you choose to delete them, uninstalling.

| File | Contents |
| --- | --- |
| `settings.json` | Start and Stop, notifications, awake, system details, waking others, what viewers may do, whether to check for updates and appearance |
| `device.json` | Name and icon |
| `connection.json` | Dashboard address and certificate key |
| `host-level.json` | This Windows user's own lower level |
| `power.json` | Allowed power actions |
| `terminal.json` | Whether the terminal is allowed |
| `transfer.json` | Clipboard and file directions |
| `virtual-display.json` | Whether the dashboard may add virtual displays |
| `data-version.json` | Version of the data format. See [data versions](releases.md#data-versions-and-rollback) |
| `closed-once` | Empty. Made the first time you close the window, so Windows says only once that Remote Connect keeps running |
| `backups\` | Copies made before a newer version changes the files |
| `logs\` | A small log without names, addresses or secrets |

If `settings.json` can't be read, the most restrictive settings count until you change one.

Stored elsewhere:

| Place | Contents |
| --- | --- |
| `%LOCALAPPDATA%\Remote` | The program: `Remote.exe`, `remote-engine.exe`, `remote-uac-helper.exe` and `bin`, the folder on your PATH |
| `%ProgramData%\Remote\host-policy.json` | The level for the whole PC: `{"level":"view"}`, `"control"` or `"administrative"`. It counts only when Administrators or SYSTEM own the file and its folder. If it exists but doesn't count, the level is View only. Without it, the level is Control |
| Windows Credential Manager, `Remote host/<dashboard address>` | The credential from pairing. Removing the PC in the dashboard deletes it |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | Start with Windows. It opens `Remote.exe --minimized`, without a window |

## Environment variables

Read when Remote Connect runs:

| Variable | Default | What it does |
| --- | --- | --- |
| `REMOTE_ORIGIN` | none | Fixes the dashboard address for one run. A code from another dashboard is then refused |
| `REMOTE_UPDATE_REPO` | `useremote/connect` | GitHub repository to look for updates in |
| `REMOTE_UPDATE_TOKEN` | `GITHUB_TOKEN`, then none | Token to read that repository's releases with |
| `REMOTE_ENGINE` | `remote-engine.exe` beside the app | Absolute path of the engine, for development |
| `REMOTE_POWER_DRY_RUN` | off | `1` logs restart, sleep and shut down requests without doing them, for development |

Read when building Remote Connect:

| Variable | Default | What it does |
| --- | --- | --- |
| `REMOTE_RELEASE_PUBLIC_KEY`, `REMOTE_RELEASE_MLDSA65_PUBLIC_KEY` | none | Public keys for Stable releases. Without the first, the app offers no Stable updates |
| `REMOTE_PRERELEASE_PUBLIC_KEY`, `REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY` | none | The same for Dev releases |
| `REMOTE_CHANNEL_STAMP`, `REMOTE_PRERELEASE` | from the branch | The [channel](releases.md#channels) and Dev number of a build |

Never put a private key in these. See [release signing](releases.md#signing-keys).
