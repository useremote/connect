# Security

What Remote Connect protects on the PC it runs on, and what it doesn't. Sign-in, accounts, invitations, roles and the activity log belong to the dashboard: see [Remote Server's security page](https://github.com/useremote/server/blob/main/docs/security.md).

This describes what the code does today. It is not an audit.

## In short

- The PC connects out to your server and has no open port.
- Every request from the dashboard also has to pass this PC's own limits, which the dashboard can't change.
- Whoever runs the server can see and do what the people using it can. Pair a PC only with a server whose operator you trust with it.
- Someone with keyboard control or a terminal acts as the signed-in Windows user. Give those only to people you would trust with that account.

## The app

The window is drawn in the app's own process, with no web page, script engine or bridge to reach. The app connects to the dashboard it is paired with and to GitHub for updates, and opens a release page only if its address came from the last check.

## Commands

`remote-connect` talks to the running app over a local pipe, and does only what the window does by the same rules.

- `pair`, `unpair` and `unblock` happen only after someone confirms in the window. `start` is refused while someone is connected.
- No command changes the maximum access, or turns on the terminal, files or permission prompts.
- Only the signed-in Windows user and SYSTEM can open the pipe, never over the network. Any program this user runs can use it, as it can use the window.
- The pipe has a new random name at each start, and the command checks that the installed app is at the other end before it sends anything.
- The pairing code is never logged or sent back.

## Host controls

The person at the PC can disconnect people and limit what the dashboard allows. The dashboard can't change any of these.

### Maximum access

**View only**, **Control** or **Administrative** caps everything else on the PC, whatever the dashboard grants. View only refuses input, clipboard writes, file writes, the terminal and power actions. Control refuses the terminal and administrator windows.

Two files set the level, and the lower one wins:

| File | Rules |
| --- | --- |
| `%ProgramData%\Remote\host-policy.json`, for the whole PC | Counts only when the file and its folder are owned by Administrators or SYSTEM and neither is a link, since Users can create folders in ProgramData. Missing means Control. A file that exists but can't count means View only |
| `host-level.json` beside the settings, for this Windows user | Can only lower the level. One that can't be read means View only, and so does a launch that can't find the settings folder. Anyone with the account can delete it, so it never keeps the level low by itself |

The level is read at launch and again at most every 5 seconds while in use. A lower level applies then, a higher one after a restart. **Restart now** on Home only ends Remote Connect and starts it again, and asks first while someone is connected. It doesn't change the level: the next launch reads what an administrator approved, as always.

**Lowering it** writes the user file at once, with no Windows prompt, and ends sessions the new level doesn't allow. If the PC's file says more, Remote Connect then asks Windows for an administrator and saves the level there too (Control removes the file). If that is declined, the lower level holds and Home says "Anyone using this Windows account can raise this level again" with **Lock**, which asks again. It then offers to remove the virtual display driver.

**Raising it** needs an administrator whenever the PC's file doesn't allow the new level. That file is written first and the user file goes after, so someone in a Control session, whose input never reaches the Windows prompt, can't raise it past what an administrator allowed. When the PC's file already allows it, only the user file changes. Remote Connect never raises the level by itself.

**The installer** asks "What may people do on this computer?" with Control, or an earlier View only, already chosen. It writes nothing into a profile, since it may run as another account. Administrative goes into the PC's file after a Windows prompt. The choice waits in `host-level.pending` beside the program, and Remote Connect applies it as the signed-in user: a lower level at once, a higher one after that user confirms. If the prompt is declined, nothing changes.

**Writing the PC's file** uses the same [administrator step](#administrator-steps) as the virtual display driver. A `Remote` folder someone else owns is deleted and made again, and the owner is checked after writing. SYSTEM and Administrators have full control, and Users can read.

An install from before levels existed has no file and is at Control, so its terminal and administrator windows are off after the update. The first launch says so once and offers **Allow Administrative**.

Health reports carry the level, so the dashboard offers only what it allows and says why.

### Stop

**Stop**, in the window, with `remote-connect stop` or with an optional shortcut, ends every session, terminal and file transfer and refuses new ones until **Start**. The PC stays connected to the dashboard, which shows it as stopped. The dashboard can still ask it to wake other PCs, if that is on.

It takes effect before it is saved. If saving fails, connections stay stopped until Remote Connect restarts, and the window says so. From launch until the settings have been read, connections count as stopped. It survives restarts.

A PC on which **Block all connections** was on, in a version that had it, starts as stopped after the update.

### Permissions

Each session starts with an access level and the permissions `input`, `elevated`, `displays`, `clipboard`, `files` and `audio`. A permission holds only when the dashboard grants it as `true` and this PC allows it. Missing or malformed fields count as refused. A session started without permissions, by an older dashboard, keeps its level with displays and sound, and no clipboard or files.

The engine gets `view`, `user` or `full` from the result, sound is left out when it isn't allowed, and Remote Connect drops input and display requests the session may not send before they reach the engine.

### Ask before each connection

**Ask me before each connection** is off by default, on when the settings can't be read, and always on for a PC paired for a limited time.

- The dashboard holds each new session and sends the viewer's name and access. Remote Connect asks for 60 seconds, with clipboard and administrator input off unless the person chooses them.
- The answer can only narrow what the dashboard granted and this PC allows. A later change of access stays within it.
- An allow holds for 15 seconds, and only for the same session, name and settings with no more access than was shown.
- No answer, a refusal, the block, or a second request while one waits all count as refused. The dashboard ends the request after 65 seconds.
- While it's on, the terminal, file manager, power actions and wake requests are off, since they open without a session to ask about.

Input from people already connected waits while the window asks, and for half a second after, so they can't answer for the person at the PC.

### Start and Stop

Started by default. Stop ends the session, the remote terminal and file access at once, and refuses them and power actions until someone selects Start, also after a restart.

### Local settings

While someone is connected or waiting to be allowed, only changes that allow less are accepted. While Settings is on screen, new terminals and power requests are refused.

The terminal, power actions and virtual displays are pinned at launch: later edits of `terminal.json`, `power.json` and `virtual-display.json` can only narrow them while Remote Connect runs. `settings.json` and `transfer.json` are read only at launch.

This doesn't hold against someone with keyboard control. They act as this Windows user, so they can edit the files and restart Remote Connect. A file only this user can write can't be protected from this user, so each launch with the terminal or a power action allowed shows a Windows notification that says so, whatever the notification setting. Check the settings after a session if in doubt.

### Remote terminal

One PowerShell terminal at a time, at the Administrative level, for the device's owner and anyone given the terminal permission on it. On a device that requires session approval, only its managers can open one.

**What it grants.** A terminal can do anything the Windows account can, including editing Remote Connect's own files. That turns on permissions, power actions or waking others without anyone at the PC. On an account in the Administrators group, User Account Control is not a security boundary, so treat a terminal there as administrator access. Use a standard account where that matters.

**On this PC** (`src/terminal.rs`):

- It is refused while connections are stopped, while disconnected, while Remote Connect runs as administrator, and for repeated or expired requests. An unreadable `terminal.json` allows nothing.
- It runs Windows PowerShell from the system folder (`cmd.exe` if missing) as the same Windows user, with Remote Connect's own rights and without the update tokens in its environment.
- Processes it starts directly end with it. This tidies up and is not a sandbox: a program started through a scheduled task, WMI, a COM server or a service can outlive the terminal.
- Input is limited to 4 KB a message and 16 KB a second after a 64 KB burst, output to 256 KB a second. It ends after 15 minutes without input and after 4 hours whatever happens.
- Windows shows a notification, the window shows **End terminal**, and the notification area icon says so.

**On the server:** only the person's own signed-in session can ask, with a single-use ticket that expires after 10 seconds, at most ten times per device in ten minutes. Access is checked on every message and four times a second, so signing out, removing the device or losing access ends the terminal. Openings, endings and refusals are recorded, and a terminal whose opening can't be recorded is closed first. Nothing typed or shown is stored on either side.

Browser messages are limited to 100 a second after a burst of 400, and resizes reach the PC at most every 100 ms. The page's automatic answers to the shell, such as the cursor position, don't count as input for the idle limit, and only answers of that shape may be marked automatic.

### Power

Restart, sleep and shut down are offered only when `power.json` allows them. A missing file allows all three, and an unreadable one allows nothing. The dashboard names one of three fixed actions, never a command. Remote Connect refuses repeated or expired requests and runs the action as the signed-in user, without forcing apps to close.

In the dashboard only the Owner can ask, after confirming, a few times per device in ten minutes. Each request and its answer is recorded.

### Wake on LAN

- **What is reported.** The PC's active physical adapters (MAC and IPv4 address, wired or Wi-Fi, whether Windows lets them wake the PC) and whether Fast Startup is on, read every 15 minutes. They are sent only with **Share system details** or **Wake other computers on this network** on. The server keeps the last ones to wake the PC while it is offline, and shows them only to the owner.
- **Waking others.** The owner can ask this PC to send wake packets for an offline PC on the same network. Remote Connect refuses repeated and expired requests, accepts up to four well-formed MAC addresses that aren't its own, only the broadcast address of one of its own adapters, and at most six requests a minute. It sends only 102-byte magic packets, to that address on UDP ports 9 and 7 and to 255.255.255.255 on port 9.
- **On the server.** Only the Owner can ask, at most four times per device and twenty times in all in ten minutes. The request is recorded first, and one that can't be recorded isn't sent. A sent packet is reported as sent, never as a wake.

The server can also send the packet itself, see `REMOTE_WAKE_DIRECT` in [its configuration](https://github.com/useremote/server/blob/main/docs/configuration.md).

### Clipboard and files

A transfer needs the dashboard's permission for that session, this PC's own switch, and connections not stopped.

- Clipboard is text only, up to 64 KB, and is read only when the viewer asks.
- Files are limited to 256 MB. Files from the viewer go to `Downloads\Remote` under a checked name, never over an existing file, and are never opened. Files to the viewer need the person at this PC to pick the file and the viewer to accept.
- The dashboard's **Files** tab works without a session. It shows the Windows user's Desktop, Documents, Downloads, Music, Pictures and Videos, checks separate read and write permissions, and can upload, download, rename and create folders. It can't delete. File operations are recorded.

### System details

With **Share system details** on, health reports add CPU and memory load, app and engine uptime, the Windows edition and hardware names, and the engine answers when the dashboard asks for statistics during a session. The server doesn't keep the hardware names. With it off, they carry whether people can connect, the PC's uptime, the display list and the app version.

Some fields are sent either way: what this PC allows, which encoders it has, whether it takes touch, and which power actions it allows. Only the owner sees more than whether people can connect and the display list.

The same switch covers stream statistics. They are asked for only while the owner's statistics are open, at most about once a second, and only known numeric fields are passed on.

### Visibility

A session shows in the window and in the notification area icon's tooltip. For people with Control or View only, Remote Connect's own windows are covered with **Hidden during stream**. Windows notifications say when a session starts and ends, if they are on.

Closing the window hides Remote Connect in the notification area, where **Force Quit** ends it and the engine. Without a notification area icon, closing ends it.

### Diagnostics

Copy report and the log of the tests go through the same redaction, which replaces names, addresses, codes and credentials. The log names each step and its result, never the contents or the redirect address of an answer. **Fix issues** never undoes a disconnect made at the PC.

## Administrator steps

Remote Connect never runs as administrator. A step that needs one starts Remote Connect again with `--as-admin <verb> <value>` (`src/elevation.rs`), after one Windows prompt that names Remote Connect.

- That copy accepts only a fixed list of steps, opens no window and reads no settings.
- It runs PowerShell from the system folder, hidden, with a script compiled into the app, passed as `-EncodedCommand`. Paths are passed as base64, so no folder name can add code. No script is read from a folder the user can write.
- The script uses only language features and .NET, with module loading off. It resets `PSModulePath` and clears `COR_*`, `COMPLUS_*` and `DOTNET_*` for the processes it starts.

**What this doesn't cover.** Remote Connect is installed in a folder this Windows user can write to, so a program already running as that user could replace it and wait for an approved prompt. Until releases are code-signed, Windows shows the publisher as unknown.

### Virtual display driver

[Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) is included but installed only from Settings, while no session runs. The old switches `--install-virtual-display` (refused) and `/NOVDD` (ignored) install nothing.

- **Install.** The script makes `%ProgramFiles%\Remote Virtual Display Driver` again, writable only by SYSTEM and Administrators, and refuses links. It copies the four files there and checks their SHA-256 against hashes fixed at build time. On any mismatch it deletes the folder and stops. Then it installs the verified driver with `pnputil` and records its name in `published.txt`.
- **Uninstall.** Settings and the uninstaller remove the device and the recorded driver (or, with no record, those whose file matches the fixed hash), then the folder, without following links. Updates don't remove it.
- **Trust.** The driver runs with the rights Windows gives display drivers. Its catalog is signed by SignPath Foundation, and Windows may ask once whether to trust that publisher.

What it does is on [its own page](virtual-display.md).

## Windows permission prompts and the lock screen

While Windows shows a permission prompt, the lock screen or another secure screen, Remote Connect reports it and pauses remote input. The server drops input too, tells everyone in the session, and records when it starts and ends. The person in control can ask for help, which sends one notification to the others who manage the device. Asking approves nothing.

With **Answer Windows permission prompts remotely** on, the owner can approve or deny a prompt from a notification after confirming their identity, and an Administrative session can use the prompt itself. It is off by default, needs an administrator at the PC and a code only the owner can enter, and installs a service that runs as SYSTEM. Whoever controls the server can then answer prompts on that PC.

The lock screen waits for someone at the PC, unless an administrator also turns on **Use the lock screen remotely** and someone at the PC confirms it on a screen that no session can see or answer. An Administrative session then sees the lock screen and can type the PIN or password. Windows still checks it and counts wrong tries. Nothing typed and no picture is logged or stored, but both pass through the server, so whoever controls the server can read them. An update never turns this on. Nobody else sees the lock screen: the ordinary picture and sound stop while the PC is locked.

See [how to use it](uac.md), and [its checks and accepted risks](uac-internals.md).

## Pairing and device credentials

Who may make pairing codes, and the limits on wrong ones, are on [the server's page](https://github.com/useremote/server/blob/main/docs/security.md).

### The code

`RMT1-` followed by unpadded base64url of:

| Part | Size |
| --- | --- |
| Flags. Bit 0 says a pin follows, the others must be 0 | 1 byte |
| Random secret | 16 bytes |
| The dashboard's certificate pin, when it has one | 32 bytes |
| The dashboard's address, ASCII | at most 255 bytes |
| Start of the SHA-256 of all that, which catches typos | 4 bytes |

It works once, for 10 minutes. The server keeps the secret in memory only for that time and never writes it to disk, logs or history. A restart withdraws every code. Codes and links are secrets: anyone who has one can pair a PC until it is used or expires. Windows passes a pairing link, `remote-host://pair?k=<code>`, on Remote Connect's command line, which other programs of the same user can read while it starts. A code typed as `remote-connect pair <code>` is on a command line too.

### Reading a code

Remote Connect accepts only canonical base64url, known flags, matching check bytes, a bare HTTPS or loopback HTTP address, and a pin only where one may be used. A link must be exactly `remote-host://pair?k=<code>`. A link naming another key for a dashboard this PC has already pinned is refused.

Then the window asks "Pair with" and the address. Any web page can open a pairing link, so continue only after choosing **Pair on this device** yourself. The answer is tied to one confirmation, valid for two minutes. The new address is saved only after pairing succeeded, and changes only while the PC is unpaired.

### The exchange

For an unpinned code that names this computer's proxy dashboard, Remote Connect shows the address in the code and says that it connects directly. It uses the loopback address for both proofs and saves it after pairing. A status file can suggest only a loopback port.

1. The PC connects to the confirmed address at `/api/enroll`. With a pin it accepts only that key. Without one, Windows must trust the certificate.
2. It sends its name and icon, and the server answers with a random 256-bit value.
3. The PC sends an HMAC-SHA256 over that value, the address and the pin, keyed with the secret.
4. The server compares it in constant time with each waiting code. On a match it deletes the code, creates the device with a random id and a 256-bit credential, and sends both with its own proof.
5. The PC saves nothing until that proof checks.

The secret never crosses the wire. A used, withdrawn or wrong code is refused with close code 4003, and a Remote Connect from before this exchange is told to update with 4426. Pairings made before keep working.

Without a pin, a party that ends TLS on the way with a certificate Windows trusts, such as a company's inspection proxy, could relay the exchange and see the session.

### Pins

A dashboard on your network with its own certificate puts its pin in the code: the SHA-256 of the certificate's public key. Only HTTPS addresses on this network can be pinned:

- loopback, private, link-local and 100.64/10 IPv4 addresses
- unique-local and link-local IPv6 addresses
- names without a dot, and names ending in `.local`, `.lan`, `.home`, `.home.arpa`, `.internal` or `.localdomain`

Anything else needs a certificate Windows trusts. The pin is kept in `connection.json` and checked on every connection. Unpairing, **Forget this pairing** and removal in the dashboard drop it, so a dashboard installed again with a new key can be paired again.

### The credential

It is kept in Windows Credential Manager, encrypted for the signed-in Windows user, and sent with the device id as a bearer token to `/api/host`. That address refuses requests from browsers. A new connection for the same device replaces the old one. The device belongs to the account that made its code, or to the server's Owner when that account is gone.

Removing a device closes its connection and session at once, and its credential is refused from then on. The PC forgets the credential only on that close or on a 401 marked `X-Remote-Credential: revoked`, so a refusal from a proxy is just retried. **Unpair** forgets it at once and queues a notice for the server. The notice survives restarts and keeps a key that can only revoke, in Credential Manager, until the server confirms.

### Temporary devices

New devices stay paired until removed. An existing removal time still applies. A computer originally paired for a limited time asks before every connection until paired again, even if its removal time changes.

### Accepted risk

A code can point Remote Connect at any dashboard, so someone talked into pasting another person's code and confirming its address pairs with that dashboard. The confirmation, which names the address, is the defence. Remote Connect always shows when someone is connected.

A PC paired with a server on the same computer uses a loopback address without TLS, and sends its credential there on each connection. While that server is stopped, another program on this computer, also one of another Windows account, could take its port and receive the credential. It could then act as this PC's dashboard, within the limits set in Remote Connect. This matters only where other people or programs you don't trust run on the same computer.

## Release signing

Each release has one file, the installer, with the same name in every release. The version, channel, size and SHA-256 come only from a manifest that both an Ed25519 and an ML-DSA-65 key signed. The signed record is one line in the release's notes.

- The notes need no trust. A changed record fails the check, and a missing, damaged or repeated one only stops that update.
- Remote Connect takes a release only when it is published, its record verifies for this product and channel, and GitHub lists the same installer. It checks the download again before running it.
- A build with both public keys requires both signatures. A build with only the Ed25519 key has no post-quantum protection. A build without keys offers no updates.
- Never install a release whose record can't be verified.

Keys, setup and what to do when a key is lost are in [releases](releases.md#signing-keys).

## What the server's operator can do

These rules bind people who use the dashboard. They don't bind whoever controls the computer it runs on. That person can edit `auth.json`, replace the server's program, and read what passes through: streams, input, clipboard, files and terminals are encrypted on each connection, not from end to end.

What Remote Connect enforces by itself still holds against the server: its level, its switches, **Ask me before each connection** and **Stop**.

## Limits of privilege separation

The modes separate what Remote forwards, not what Windows allows. Windows takes input for administrator windows only from a program with enough rights, so **Administrative** is offered only while the [helper for permission prompts](uac.md) is installed and connected. From any other PC the server lowers it to Control. Ctrl+Alt+Del also depends on what Windows allows there.

Anyone with keyboard control of a desktop where an administrator is signed in effectively has that user's rights. Don't give Administrative to anyone you would not trust with that account. Control doesn't limit what an ordinary signed-in, unlocked desktop already allows.

## Known limitations

- **Wake on LAN** depends on the PC's firmware, its adapter settings, Fast Startup and sleep versus shut down, which Remote Connect can partly report but not change. It has been tested against a local UDP socket, not by waking a real computer.
- **The terminal** has been tested by running `echo` in a real pseudoconsole, not interactively against a live PC. Open terminals are kept in the server's memory, so a server restart ends them.
- **Code signing.** The installer isn't code-signed, so Windows can't show a verified publisher.
- **Licensing** of shipping the engine with the app is [unresolved](engine.md#licensing).
