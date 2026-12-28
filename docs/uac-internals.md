# Permission prompt internals

How the helper that answers Windows permission prompts and shows the lock screen works, for people changing or reviewing the code. To use it, see [permission prompts and the lock screen](uac.md).

## Overview

Windows shows a permission prompt on a separate desktop that ordinary programs can't see or reach. A helper that runs as SYSTEM can, so Remote Connect installs one when the setting is turned on.

## Installing the helper

1. Someone at the computer turns the setting on while nobody is connected. Remote Connect asks the server for a new public key and starts the elevated step (`installer-level.ps1`), which shows one local permission prompt.
2. The script checks the bundled helper against the SHA-256 built into Remote Connect, runs a copy from a folder only administrators can change, and the helper installs itself in `%ProgramFiles%\Remote UAC Helper` as the service `RemoteUacHelper`. It makes its own key there. The folder is open to SYSTEM and Administrators only.
3. The helper shows a 12-character code in a window of its own. The code covers the device, the server's key and the helper's key.
4. The device's owner enters the code on the device's page in the dashboard, after confirming their identity. If Remote Connect had swapped a key, the codes would differ. Five wrong tries or 30 minutes end it. If the code is refused although it was typed correctly, turn the setting off at once and treat the computer as compromised: the helper already answers to the key it was given.

Without the administrator's permission nothing is removed, and the setting stays on. The server forgets its half when Remote Connect reports the helper gone or the device is removed.

## What the helper checks

**Finding a prompt.** The foreground window on the Winlogon desktop must belong to `consent.exe` from System32, running as SYSTEM, in the unlocked console session. Its process ID, creation time and window are fixed for as long as the prompt counts. A new process is a new prompt.

**Approve and Deny** press the prompt's own Yes or No button with UI Automation, inside that process. No click or key is sent, so another screen that takes its place can't be answered. The buttons are found by their internal names, `OkButton` and `CancelButton`, which don't depend on the language. If there is anything to type or choose, or either button is missing, disabled or there twice, the helper presses nothing.

**Session input** is mouse and keyboard only, one event at a time. Right before each one the helper checks the desktop, the prompt and the lock again. Keys and buttons still held are released when the prompt, the desktop or the session ends, and again until the ordinary desktop shows them up. The Windows and menu keys are left out on a prompt. The lock screen takes input only as described below.

**Pictures** show the prompt's window and nothing around it. Without one a prompt can be denied but not approved from a notification. The server keeps the latest in memory while the prompt is open and never writes it to disk. History says that a prompt opened, who answered it and how. It holds no picture and nothing typed.

## The lock screen

**Who may use it.** All of these are needed, and each is checked where it counts:

- The helper is installed and paired, and its link to the server is alive.
- An administrator turned on **Use the lock screen remotely**, and someone at the computer confirmed it. That writes `LockScreen` = 1 under `HKLM\SOFTWARE\Remote UAC Helper`. The key is made anew each time, belongs to Administrators, and users can only read it. The script checks that before it writes the value. The helper reads it every time it matters, so turning it off counts at once and neither Remote Connect nor the server can claim it. Installing and removing the helper clear it, and an older helper is refused.
- The person in control has an Administrative session, which is the same lease that prompts need. The server gives pictures to that session alone, not to viewers and not to the owner outside a session.

**The question at the computer.** Someone who may answer permission prompts remotely could approve the one that turns this on. So the elevated step then has the installed helper ask by itself (`helper/src/confirm.rs`). It shows a plain Yes or No on a new desktop with a random name that only administrators and SYSTEM can open, with No as the default, and gives up after a minute. Windows gives input only to the desktop in front and only from programs that belong to it. The engine, Remote Connect and a remote terminal run without administrator rights and can't open it. The helper's own processes send input only to the ordinary desktop, a permission prompt or the lock screen. If the computer locks meanwhile, the helper puts the desktop back as soon as it is unlocked. It isn't asked while the computer is locked, and a Yes counts only while that desktop is in front.

**How it works.** While Windows says that the console session is locked, the worker runs a `lock` process as SYSTEM. Windows shows the clock on the ordinary desktop and the sign-in on the Winlogon desktop, so the process follows whichever desktop takes input. It sends the display people sign in on as a JPEG of at most 1280 pixels wide, only when something changed: up to ten times a second after input, otherwise two or three times. At most one picture is on its way, and only the newest waits. A picture too detailed for one record is made smaller from what was captured. It asks Windows whether the session is still locked after taking each picture and before each event, and ends at once when it isn't. It turns on displays that are off with the smallest mouse movement, and doesn't move the mouse otherwise.

**Input doesn't outlive what it was for.** The worker gives each event the time it left and how long it counts: until the lease ends, and two seconds at most. The process checks that, the setting and the lock right before it sends the event. At most 256 events wait. More presses are left out, and a release that doesn't fit ends the process, which lets go of everything. When the worker closes the process's input, it ends before anything that still waits.

**From the clock to the PIN.** When another desktop takes input, the process releases what is held and forgets the picture. Keys then wait in order until the new desktop was captured, usually about a tenth of a second, so someone who types quickly loses only what Windows itself drops while it dismisses the clock. That is the same at the computer. Clicks and movements made before that picture are dropped, because they were aimed at the one before. Shift has to be pressed again.

**Whose it is.** The server keeps the ID of the session that has the lease. When the lease ends or moves to another session, it forgets the picture and tells the helper that there was no lease in between, so the helper starts over with a new ID. Pictures that arrive before the helper's answer to that belong to the earlier session and are dropped.

**The ordinary stream.** An Administrative engine can capture the clock and its notifications, since Windows draws them on the ordinary desktop. Remote Connect asks Windows before it passes on each packet, and keeps back picture and sound while the computer is locked or shows another security screen (`src/bridge/withhold.rs`). After the unlock it lets what was captured before run out, asks the engine for a keyframe and goes on from that. This holds for any server.

**What it can't do.** It doesn't unlock anything itself. Windows checks the PIN or password and counts wrong tries. The Windows and menu keys are left out, and Ctrl+Alt+Del isn't sent. Each time the computer locks gets a new random ID. Input names that ID, so a late or repeated key for an earlier lock screen is dropped. Held keys are released whenever the lock screen comes, goes or loses its session.

**What is kept.** Nothing. Pictures stay in memory until the next one or the end of the lock screen. Typed input is never logged or stored by the helper, Remote Connect or the server. History says that someone opened the lock screen and that the computer was unlocked during a session.

**Older versions.** The helper says that the lock screen may be used in a *refused* record without a prompt, with the value 129, or 128 once it may not. Older servers skip that. Only a server that knows it then sends pings with the value 3 and gets pictures, and a helper only hears 3 after it offered them. Everything else works as before in any combination. While the computer is locked, Remote Connect starts no engine for a server that asks it to wait (`waitLocked` in `start`), and starts it after the unlock.

## Accepted risks

- With the lock screen on, the server can read what is typed there, including the PIN or password, and see the pictures. Whoever controls the server could keep them and use them while the computer is locked. That is why it has its own switch.
- The question at the computer protects against someone in a session, not against an administrator. Whoever already runs programs of their choice as administrator there can write the setting directly. That includes someone who approves a permission prompt for such a program remotely. With UAC turned off in Windows, every program of an administrator has those rights. Screen readers don't run on the question's desktop.
- Everything on the lock screen can be used by an Administrative session, including Power, Accessibility and notifications that Windows shows there.
- The check that the computer is still locked and the event are a few milliseconds apart. A key typed right at the unlock can reach the desktop of the person who just signed in, which the same session controls anyway.
- Windows has no way to bind typed or clicked input to one window. If the screen changes in the few milliseconds between the check and the event, the event lands on what came next. The sender is an authenticated administrator, and the sign-in screen still asks for its password. Approve and Deny don't have this gap.
- The server decides who may answer, so whoever controls the server or its key can answer prompts on devices that turned this on. The server also reads what is typed into a prompt in a session.
- If the server runs under the same Windows account as Remote Connect on the same computer, other programs of that account can read its key.
- A computer that was already taken over when the setting was turned on can't be protected by it. The local prompt names Remote Connect, but with an unknown publisher until releases are code-signed.
- Remote Connect can hold records back, so it can stop the feature. It can't use it.

## Processes and records

| Process | Runs in | Does |
| --- | --- | --- |
| `run` | Session 0, the service | Keeps one worker in the console session |
| `worker` | The console session, ordinary desktop | The pipe, the conversation with the server, input for the ordinary desktop |
| `prompt` | The secure desktop, while a prompt is up | The picture, Yes and No, input for the prompt |
| `lock` | The desktop that takes input, while the computer is locked and its lock screen may be used | Pictures of the lock screen, input for it, and keeping the display on |
| `allow-lock` | A desktop of its own, once | The question at the computer before the lock screen may be used |

The worker opens `\\.\pipe\Remote.Uac.v1`, with one connection, for SYSTEM and the Windows user signed in at the console. Remote Connect (`src/uac.rs`) passes each record on to the server (`dashboard/server/uac.ts` in [useremote/server](https://github.com/useremote/server)) in a binary WebSocket message that starts with `remote-uac-relay`. Being connected to the pipe proves nothing. Every message below the first two is sealed.

| Record | From | Content |
| --- | --- | --- |
| `RUK1` | Both, in the clear | Asks for the helper's public key, and carries it |
| `RUH1` | Server, in the clear | A new 16-byte challenge |
| 1 hello | Helper | In the challenge's context: a new context and the helper's time |
| 2 ping | Server | About every two seconds: whether an Administrative session is running (the lease). 0 no, 1 yes, 3 yes and the lock screen is wanted |
| 3 pong | Helper | Its time |
| 4 answer | Server | Prompt, yes or no |
| 5 input | Server | Prompt, lock screen or the desktop, display, one input line |
| 6 prompt | Helper | Prompt, kind, time left, JPEG |
| 7 closed | Helper | Prompt or lock screen, and whether it was approved, denied, timed out or went away |
| 8 refused | Helper | Prompt, and why nothing was pressed. Without a prompt: whether the lock screen may be used |
| 9 lock | Helper | Lock screen, JPEG |
| 10 seen | Server | Lock screen, after each picture. The next one waits for it |

Everything ends on the helper's own clock. A record counts for at most five seconds. Five seconds without a ping end the connection and the lease, and release what is held. A lost connection starts over with a new challenge.

`adminInput` in the health report, which lets the server start Administrative sessions, is true only while the helper is installed and the server has reached it over the current connection.

### Sealed records

Each side has a static X25519 key and the other's public key. Integers are big-endian.

| Bytes | Field |
| --- | --- |
| 0 to 3 | `RUA1` |
| 4 | Sender, `1` helper or `2` server |
| 5 to 36 | Device ID |
| 37 to 52 | Context ID, random and used once |
| 53 to 60 | Sequence, from 1, one more for each record per sender and context |
| 61 to 68 | Expiry in milliseconds on the helper's clock |
| 69 to 84 | Random salt |
| 85 on | Ciphertext, at most 512 KiB, and a 16-byte tag |

HKDF-SHA256 over the shared secret, the salt and `Remote UAC record v1\0 || helper public key || server public key || header` gives each record its own AES-256-GCM key, used with a zero nonce. The header is authenticated. A replayed, forged, late or reordered record is refused and closes the pipe. The keys are static, so someone who recorded the traffic and later gets either private key can read it.

## Tests

From the repository root:

```powershell
cargo test --locked --manifest-path helper/Cargo.toml
node --test helper/uac-channel.test.mts
```

They use fakes for the desktop and the helper, and never open a prompt or send input. One takes a picture of the desktop and drops it. Both read `protocol/uac-channel.json`, and so do the server's own tests.

The CI job **Windows UAC helper service** runs `smoke-service.mts` on a throwaway computer: the elevated script installs the real service, `uac-peer.mts` stands in for the server, links with it and moves the pointer, replayed and forged records are refused. It then turns the lock screen setting on and off, with `smoke-confirm.ps1` pressing No and Yes in the question as an administrator, checks who can write the key, locks that computer and waits for a picture of its lock screen, and the script removes everything. It prints `NOT TESTED` when that computer doesn't lock. Don't run it on a computer you use. GitHub's runners have UAC off, so no test covers a real prompt. After a change to the helper or a new Windows version, [try it by hand](uac.md#try-it).
