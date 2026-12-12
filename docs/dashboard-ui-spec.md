# Remote dashboard: UI spec and build notes

These are notes for turning the Figma prototype into the real dashboard. They cover the behaviour the prototype can only fake and the settings to add. They draw on [LuminalShine](https://github.com/NortheBridge/luminalshine) and [MeshCentral](https://github.com/Ylianst/MeshCentral) for features.

- Figma file, page "Relay · OLED": https://www.figma.com/design/ENbMD9Hcq16CFSfq9uTNf5/Remote-Desktop-Dashboard?node-id=8-2
- Design system: Kumo (`@cloudflare/kumo`), dark theme. The page canvas is OLED black (`#000`) and surfaces use Kumo tokens.
- Icons: Phosphor, regular weight (the set Kumo uses). The user also likes Iconify `andrsrxn/icons`.
- Product shape: FOSS and self-hosted. One workspace, owned by the admin account. No help or support links, and no workspace switcher.

## Copy rules

- Don't use a middle dot or bullet to separate text. Don't use an em dash either.
- Ways to separate text, depending on context:
  - Run-on metadata, such as latency, resolution and fps: a 1×12 px vertical rule in the `line` colour, with an 8 px gap.
  - Short phrases: a comma, as in "5 users, 3 connected now".
  - A qualifier: parentheses, as in "Safari on iPad (view only)".
- Status words: Online (green), Connected (orange), Offline (neutral). Use "In use" for the activity of a device someone is connected to, in a light grey (`#D4D4D4`, token `text/muted`) rather than pure white.

## Interaction rules

- **Undo toast for reversible confirmations.** When a confirmed action can be reversed, show a toast at the bottom centre, roughly 5 s long, with **Undo**. Wait to commit until the toast closes, or commit and revert if Undo is pressed. This applies to:
  - Reset to defaults
  - Remove device
  - Remove user
  - Change role
  - any future bulk change
- Actions that can't be undone keep a plain confirm dialog with no toast:
  - Disconnect
  - Restart
  - Shut down
  - Delete passkey
- **Destructive confirms** use the Kumo `destructive` button: Restart, Disconnect, Remove, Delete. Wake and Reset use `primary`.
- **Outlines must never be clipped.**
  - Kumo rings are box-shadows outside the element, so don't put `overflow: hidden` on wrappers around inputs, buttons or cards.
  - In Figma the rings are now inside strokes.
- **Sidebar footer:** the Account trigger, with a single up caret because it opens upward. A ghost gear icon button sits to its right and opens Settings. Settings is no longer a nav item. The gear shows its active state while you are on Settings.

## Devices table

| Column | Content |
| --- | --- |
| Name | Type icon, then the name and OS. A small ghost star toggle (Kumo `sm`, 26 px) sits right of the name. It pins the device to the sidebar Pinned group (filled star when pinned, outline when not). |
| Status | Kumo dot badge. |
| Address | The IP, plus a small copy button to its right. Clicking it changes the icon to a green check for about 1.5 s, then it reverts. Use `navigator.clipboard.writeText`. |
| Activity | On connected devices, "In use" is itself a ghost button: 14 px regular text in `text/muted`, with a trailing arrow-up-right icon and the cell's left padding offset so the text lines up with other rows. It opens Sessions with that device's row highlighted: a brand tint at 12 % plus a 2 px brand left edge, and the row scrolled into view. Pass `?highlight=<deviceId>` and clear the highlight after a few seconds or on the next interaction. Other devices show "Last used …". |
| Actions | **Connect** (power icon), a ghost Device settings button, and a More menu, with an 8 px gap between them (Kumo `gap-2`). Connect is `primary` for online and connected devices. Offline devices use a "secondary primary" variant: the secondary button's base fill with the brand colour for text, icon and outline (the same idea as secondary destructive). It wakes the device first. |

- **More menu (online or connected):** Open terminal, Transfer files, Share access link, then a separator, Restart, Sleep and Shut down, then a separator and Remove device (danger).
- **More menu (offline):** the same items, with Wake in place of Restart. Open terminal, Transfer files, Sleep and Shut down are disabled (50 % opacity, no hover). Wake, Share access link and Remove device stay enabled.
- **Restart and Wake** open confirm dialogs. Restart warns who will be disconnected. Wake sends Wake-on-LAN through another online device on the same LAN.
- **Menu placement:** open below the button, and flip above it if the menu would pass the bottom of the viewport. Kumo's floating-UI positioning handles this.
- Removed from the menu because a button now covers them: Copy address, Device settings, View in Sessions, and Connect or Take over.
- **Connect on a connected device** opens an "is in use" dialog. It offers Take over, and could also offer Join (view only) or Request access, so the remote user can approve.
- **Summary line:** "6 devices", a vertical rule, then a green dot with "2 available" and a blue dot with "3 connected".

## Sessions

- Columns: Device, User (with role badge), Client (browser and public IP), Duration (with start time), Latency, and Disconnect.
- **Disconnect** uses the Kumo `destructive` button variant (filled red). It opens a confirm dialog. After a disconnect, show a banner that the session ended.
- Admins can disconnect anyone. Other roles see only their own sessions.
- Ideas for later: Message user (a toast on the remote side), and Watch, which joins view only.

## In-session view

- **Toolbar:** device name, Connected badge, and stats split by vertical rules (latency, resolution, fps). Then Send keys, Clipboard, Audio, Full screen, Session settings, and a destructive Disconnect.
- **Full screen hides the toolbar and locks the mouse.**
  - On click, call `element.requestFullscreen()`, then `element.requestPointerLock({ unadjustedMovement: true })`.
  - Also call `navigator.keyboard.lock()`, so Esc, Alt+Tab and the Windows key go to the remote instead of the browser.
  - The toolbar is hidden. A toast shows for about 5 s: "Full screen. Hold Esc to show the toolbar and free the mouse."
  - **Hold Esc for about 1 s** to bring the toolbar back and release the pointer lock. While Esc is held, show a small pill at the top with a progress ring ("Keep holding Esc"). A short press of Esc goes to the remote as usual.
  - The returned toolbar has **Exit full screen** (arrows-in icon). Clicking the remote screen hides the toolbar and locks the mouse again.
  - Handle `pointerlockchange` and `fullscreenchange`.
  - This follows the "Lock mouse in full screen" setting (on by default).
  - In Figma, a single Esc press stands in for the hold.
- **Session settings** is a centred Kumo dialog (`xl`, 768 px, top 64 px). It has a fixed header and footer, a body that scrolls, and two columns of sections. The footer holds Reset to defaults, Cancel and Done. Changes apply live to the session.
  - **Backdrop:** a medium blur (CSS `backdrop-filter: blur(8px)`, Figma radius 12) with almost no tint. Other dialogs keep Kumo's recessed backdrop at 80 %.
  - The description says how many settings differ from the server defaults.
  - **Reset to defaults:**
    - It opens a nested confirm: "Reset session settings?" with Cancel and Reset.
    - It then sets every session setting to the global **Session defaults** in Settings.
    - It shows the undo toast. Undo restores the previous values.
    - The button is disabled while the settings already match the defaults.

## Account and Authentication

- **Passkeys:** below the Passkeys row there's a nested list, built into the same card with a darker background (`elevated`) and hairline dividers.
  - Each passkey shows a device icon, its name, and "Added <date>, last used <date>".
  - Rename (pencil) opens a dialog with a name field. Delete (trash, danger colour) opens a destructive confirm, with no undo.
  - Map these to WebAuthn credential records: id, name, created, last used, transports.
- The Authentication and Settings pages scroll inside their content area. The top bar stays fixed.

## Settings brainstorm

These go beyond what is in Figma. The "Source" column shows where a backend already has the feature:
- **LS** is LuminalShine. Config key names are taken from its configuration docs.
- **MC** is MeshCentral.
- **New** means the dashboard would have to add it.

### Session settings (per session, saved as the user's default for that device)

| Group | Setting | Values | Source |
| --- | --- | --- | --- |
| Display | Quality preset | Low latency, Balanced, Best quality, Custom | New, mapping to LS bitrate and fps |
| Display | Bitrate | Auto, or 5 to 150 Mbps | LS `max_bitrate` |
| Display | Resolution | Match window, Native, 1080p, 1440p, 4K | LS `dd_resolution_option`, `dd_manual_resolution` |
| Display | Frame rate | 30, 60, 90, 120, 144, Match display | LS `dd_refresh_rate_option`, `minimum_fps_target` |
| Display | Scaling | Fit to window, Fill, Actual size | New (client side) |
| Display | Monitor | Display 1 of N, All displays, Virtual display | MC multi-monitor, LS virtual display |
| Display | HDR | Auto, On, Off | LS `dd_hdr_option`, `dd_hdr_request_override` |
| Display | 4:4:4 colour (sharper text) | On or off | LS `yuv444_streaming` |
| Display | Show remote cursor | On or off | New |
| Input | Mouse mode | Absolute (desktop), Relative (games) | New, tied to pointer lock |
| Input | Lock mouse in full screen | On or off | New |
| Input | Send system shortcuts | On or off | `navigator.keyboard.lock` |
| Input | Keyboard layout | Match remote, or a list | LS `always_send_scancodes` |
| Input | Right Alt as Windows key | On or off | LS `key_rightalt_to_key_win` |
| Input | Swap mouse buttons, Reverse scrolling, High resolution scrolling | On or off | MC desktop options, LS `high_resolution_scrolling` |
| Input | Gamepads and controller type | Auto, Xbox, DualSense, DS4, Switch Pro | LS `gamepad`, `motion_as_ds4`, `touchpad_as_ds4` |
| Input | Pen and touch | Native or emulated | LS `native_pen_touch` |
| Audio | Play audio, Output device, Send microphone | | LS `stream_audio`, `audio_sink`; mic is new |
| Clipboard and files | Clipboard sync | Both ways, To remote only, From remote only, Off | MC clipboard |
| Clipboard and files | File transfer by drag and drop | On or off | MC files |
| Privacy | View only | On or off | MC view-only desktop |
| Privacy | Blank remote screen | On or off | MC privacy or blank screen |
| Privacy | Block local input at the device | On or off | MC input lock |
| Advanced | Codec | Auto, AV1, HEVC, H.264 | LS `av1_mode`, `hevc_mode` |
| Advanced | Transport | WebRTC, WebSocket | LS `/webrtc`, Moonlight Web Stream WebSockets |
| Advanced | Statistics overlay | On or off | New, using WebRTC `getStats` |

### Device settings (per device, admin)

- **General:** name, icon or type, tags, notes (MC notes and tags), and the group or folder it belongs to.
- **Connection:**
  - The backend to use: LuminalShine (game-grade stream) or MeshCentral (agent desktop, RDP, VNC).
  - Address and ports.
  - Wake-on-LAN MAC address, and which online device acts as the WoL relay.
- **Access:**
  - Who can connect: by role, or by named users.
  - Require the remote user's consent: prompt, notify only, or never (MC consent and notification bits).
  - Allow take over.
  - Max concurrent viewers.
- **Defaults:** the session defaults above, used when a user has none saved.
- **Display host (LS):**
  - Virtual display mode: off, per client or shared (`virtual_display_mode`).
  - Layout: exclusive or extended (`virtual_display_layout`).
  - Revert the display config on disconnect (`dd_config_revert_on_disconnect`).
  - HDR peak nits (`vgd_hdr_peak_nits`).
- **Encoding (LS, advanced):** encoder (`encoder`), capture method (`capture`), and the NVENC, AMF or QSV preset.
- **Power:**
  - Allow Restart, Sleep and Shut down from the dashboard.
  - Lock the screen on disconnect.
  - Idle disconnect after N minutes.
- **Danger zone:** unpair client certificates (LS `/api/clients/unpair`), and Remove device.

### Server settings (admin)

- **Server:** name, public URL, locale, update channel (pre-release or GA, as in LS), and update checks.
- **Security:**
  - Require two-step sign-in. Approve new devices.
  - Session token lifetime and "remember me" lifetime (LS `session_token_ttl_seconds`, `remember_me_refresh_token_ttl_seconds`).
  - Login rate limit (MC `_maxInvalidLogin`).
  - Password rules (MC `PasswordRequirements`).
  - Allowed IP ranges (MC `UserAllowedIP`).
  - Who can reach the web UI: PC only, LAN or WAN (LS `origin_web_ui_allowed`).
- **Sign-in methods:** password, passkeys, authenticator app, security key, and single sign-on (OIDC). Later, possibly LDAP, SAML or Duo (MC lists these).
- **Users:**
  - Allow sign-up, or invite only.
  - Default role for invited users.
  - Temporary user expiry.
  - Guest access link lifetime and whether guests are view only (MC sharing links).
- **Sessions:**
  - Idle timeout, and maximum session length (as with `stream_timeout` on the Moonlight bridge).
  - Record sessions, and recording retention (MC recordings).
  - Allow file transfer server wide.
- **Network:**
  - Bind address, ports and UPnP (LS `bind_address`, `port`, `upnp`).
  - LAN and WAN encryption (LS `lan_encryption_mode`, `wan_encryption_mode`).
  - WebRTC on or off, and TURN or STUN servers.
- **Notifications:** SMTP for invites and password reset (MC `smtp`). Email or webhook when a device goes offline, a new device asks to join, or someone signs in from a new place.
- **Data:** history retention, audit log export, and backup and restore of config.
- **API tokens:** scoped tokens, shown once and stored hashed (LS `/api/token` scopes).

### Features worth adding (from the two projects)

- **Terminal and Files tabs per device**, with SSH and SFTP for agentless devices (MC).
- **Power actions:** restart, sleep, shut down, and Wake-on-LAN through a relay agent (MC).
- **Share access link:** a time-limited guest link, optionally view only, with consent required (MC sharing).
- **Events and audit log:** sign-ins, connects, disconnects, power actions and setting changes, per device and per user (MC events). This could replace or extend History.
- **Session recording** with playback in History (MC recordings).
- **Signed-in devices list** with revoke, on the Account page (LS `/api/auth/sessions`).
- **Server health page:** encoder in use, capture method, GPU, logs with export (LS `/api/logs/export`), and update status.
- **App library** for LS hosts: launch a specific app or game instead of the full desktop (LS Library, Playnite and Steam sync).
- **Multi-monitor switcher** in the session toolbar, plus a virtual display toggle (LS LuminalVGD).

### Feature brainstorm, round 2

These ideas come from LuminalShine, MeshCentral, Apache Guacamole, RustDesk, Parsec, Chrome Remote Desktop, AnyDesk and TeamViewer. Priority: **Next** is worth building early, **Later** is valuable after that, and **Maybe** is nice to have.

**Connecting**

| Feature | Notes | Priority | From |
| --- | --- | --- | --- |
| Wake on Connect | Connect on an offline device sends Wake-on-LAN, shows "Waking up…" with a timer, then connects when it comes online. | Next | MeshCentral, Parsec |
| Connection path badge | Shows "Direct", "LAN" or "Relayed (TURN)" plus the round-trip time in the toolbar, so you know why it's slow. | Next | RustDesk, Parsec |
| Command palette | Ctrl+K or Cmd+K to search devices, then Enter to connect. It also jumps to settings and users. | Next | Common pattern |
| Favourites and recents | Pin devices to the top, and add a "Recent" list to the sidebar or Devices. | Next | AnyDesk, Chrome Remote Desktop |
| Device groups and tags | Folders such as Home or Office, and tags to filter by. Permissions can be set per group. | Later | MeshCentral device groups |
| LAN discovery and pairing | Find hosts with mDNS. Pair with a PIN shown on the host, as Moonlight and Sunshine do. Adding a device can also give you a one-line install command or a QR code. | Later | LuminalShine, RustDesk |
| Open in new window | Each session gets its own browser window or PWA window. Each monitor can also get its own window. | Later | Parsec |

**In-session**

| Feature | Notes | Priority | From |
| --- | --- | --- | --- |
| Send keys menu | Ctrl+Alt+Del, Win+L, Alt+Tab, PrintScreen, and custom shortcuts you save. | Next | Guacamole, MeshCentral |
| Type clipboard as keystrokes | For login screens and BIOS, where paste doesn't work. | Next | Guacamole |
| Monitor switcher | Show monitor 1, 2 or all, and add a virtual display that matches your window size and DPI. | Next | LuminalShine LuminalVGD, MeshCentral |
| Live stats overlay | Latency, bitrate, fps, dropped frames, codec, and decoder (hardware or software). | Next | LuminalShine, Parsec |
| File transfer panel | Drag and drop, with a queue that shows progress and lets you cancel. Also lets you browse the remote's files. | Later | MeshCentral Files, Guacamole |
| Touch and mobile | Trackpad and direct-touch modes, an on-screen keyboard, two-finger scroll, and pinch to zoom. | Later | RustDesk, Chrome Remote Desktop |
| Share the session | Invite a second viewer, with a coloured cursor for each person and a "hand over control" button. Add text chat, and a laser pointer for help sessions. | Later | Parsec, TeamViewer |
| Clipboard history | The last ten clipboard items, including images. | Maybe | AnyDesk |
| Microphone and webcam | Redirect them to the remote, for calls on the remote machine. | Maybe | RDP, Guacamole |
| Launch an app instead of the desktop | Stream one app or game, using the LuminalShine Library and Playnite or Steam. | Maybe | LuminalShine, Guacamole RemoteApp |

**Device management**

| Feature | Notes | Priority | From |
| --- | --- | --- | --- |
| Device health | CPU, RAM, disk, temperature, battery, uptime and pending OS updates. Shown as a small summary in the row and in full on the device page. | Next | MeshCentral |
| Terminal and Files tabs | A per-device web terminal (PowerShell or bash) and a file browser. Agentless devices use SSH and SFTP. | Later | MeshCentral |
| Processes and services | List and end processes, and start or stop services. | Later | MeshCentral |
| Run a script on many devices | Choose devices, run a saved script, and see the results for each device. Scripts can also be scheduled. | Later | MeshCentral |
| Hardware and software inventory | A list of installed apps and hardware for each device. | Maybe | MeshCentral |
| Out-of-band KVM | BIOS-level control through Intel AMT where it's available. | Maybe | MeshCentral |

**Access and safety**

| Feature | Notes | Priority | From |
| --- | --- | --- | --- |
| Consent prompt | The person at the device sees "Alex wants to connect" with Allow or Deny and a countdown. Set per device or per role. | Next | MeshCentral, TeamViewer |
| Privacy bar | While connected, the remote screen shows a small bar saying who is connected, with an option to end the session from the remote side. | Next | MeshCentral |
| Access schedules | Users or roles can connect only during set hours. | Later | TeamViewer, Guacamole |
| Guest links | Time-limited, one-time or view-only links that can be revoked from a list. | Next | MeshCentral sharing |
| Session recording and playback | Recordings appear in History with a timeline, and the file transfer log sits next to them. | Later | Guacamole, MeshCentral |
| Audit log | Every sign-in, connect, file transfer, power action and setting change, with filters and export. | Next | MeshCentral events |

**Self-hosting**

| Feature | Notes | Priority | From |
| --- | --- | --- | --- |
| Health page | Encoder and GPU, capture method, service status, versions, and log export. | Next | LuminalShine |
| Backup and restore | Config, users and devices in one file. | Next | Common pattern |
| Notifications to ntfy, Discord or webhooks | For a device going offline, a new sign-in, or a failed login burst. | Later | Common pattern |
| Prometheus metrics endpoint | Sessions, bitrate and errors, for Grafana. | Maybe | Common pattern |
| Docker image and one-command install | | Later | Common pattern |
| Network integrations | Optional Tailscale or WireGuard addresses, and Cloudflare Tunnel or Access, which this repo already uses. | Later | This repo |

### Prototyped on the "Relay · OLED · Features" page

This is now the only page in the Figma file. The original "Relay · OLED" page was deleted on 2026-12-11, after its shared components were moved here. Every **Next** item above is mocked up on it.

- **Command palette:** opens from Ctrl+K or the sidebar search. It has Devices, Pages and Actions groups and a footer with key hints. The sidebar also has a Pinned group.
- **Device overview page:** has Overview and Settings tabs. Health has CPU, memory, disk and temperature meters, which turn warning at 85% or more. Below that sit Recent activity and Details, with pending updates shown as a warning badge. An offline device gets an empty state with Wake.
- **Connect states:**
  - Waking goes to Connecting, then to the session.
  - Waiting for approval shows a countdown, then goes to Connecting.
  - All three states keep the icon at the same height.
- **Session toolbar:**
  - Path badge (Direct or Relayed).
  - Send keys menu: presets, Type clipboard as keystrokes, and Add a shortcut.
  - Displays menu: Display 1, Display 2, All displays, and Virtual display.
  - Statistics panel, using the heartbeat icon.
  - Privacy bar on the remote screen.
- **Guest links:**
  - A Share access link dialog: label, expiry, use count, a view-only switch and an ask-at-device switch.
  - After Create link, a state with a Copy button.
  - A Guest links table on Users, with Revoke and a destructive confirm.
- **History:** Sessions and Events tabs. Events is an audit log with time, user, event tag, target and source IP, plus Export CSV.
- **Settings:**
  - General, Health and Backups tabs.
  - Health has an update banner, a services list with Restart, and the streaming encoder and capture details. Each service Restart and Update opens a destructive confirm.
  - Backups has a schedule, retention, a location, Back up now, and a backup list. Restore opens a destructive confirm.

### Device page header (overview and settings)

Both tabs share one header, so it does not jump when you switch tabs.

- **Breadcrumb:** "Devices > name". Devices goes back to the Devices page, and so does the Devices item in the sidebar.
- **Title row:** the type icon at 20 px, the name, a ghost pencil **Edit** button (`sm`), then the status badge.
- **Meta row:** OS, address and host software, split by vertical rules.
- **Actions, right-aligned:**
  - A star pin toggle (secondary icon button).
  - A More menu (secondary icon button). It holds the same items as the row menu, opens below the button and is right-aligned to it.
  - Connect, on the Overview tab only. Device settings has no Connect.
- **Edit device dialog:** a Name field and an icon picker. The picker is a fixed set in a 5 by 2 grid of tiles, each with an icon and a label: Desktop, Laptop, Server, Mini PC, Monitor, TV, Console, Tablet, Phone and VM. Emoji and custom uploads aren't allowed. The selected tile gets a tint fill and a 2 px brand outline.

### Search

- **Sessions:** a search field right of the summary line, matching Devices and History.
- **Settings:** a 320 px search field under the tabs, on server settings (General tab) and on device settings.
- **Session settings dialog:** a full-width search field between the header and the scrolling body.
- **Behaviour:** filter the setting rows as you type and hide any section that ends up empty.

Open questions from the design review:
- Should status words be unified across the app? The options are Available, In use and Offline, or the current Online, Connected and In use.
- Orange "Connected" shares its colour with warning tags.
- Should Disconnect drop to the secondary variant?

## Prototype limits

- These are faked in the prototype:
  - Save, Invite and Remove only close their dialogs.
  - Removed rows stay in the table.
  - Menu items other than Remove device do nothing.
  - Clipboard copy is visual only.
  - Pointer lock is shown as a toast.
- Unverified claims about MeshCentral:
  - The research could not read the MeshCentral user guide PDF.
  - These points come from general knowledge of MeshCentral, so check them against its docs before relying on them: the desktop options (view only, consent bits, blank screen, input lock, recordings) and sharing-link expiry.
