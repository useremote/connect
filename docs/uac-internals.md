# Permission prompt internals

How the helper that answers Windows permission prompts works, for people changing or reviewing the code. To use it, see [permission prompts](uac.md).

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

**Session input** is mouse and keyboard only, one event at a time. Right before each one the helper checks the desktop, the prompt and the lock again. Keys and buttons still held are released when the prompt, the desktop or the session ends, and again until the ordinary desktop shows them up. The Windows and menu keys are left out on a prompt. The lock screen and the sign-in screen never take input this way.

**Pictures** show the prompt's window and nothing around it. Without one a prompt can be denied but not approved from a notification. The server keeps the latest in memory while the prompt is open and never writes it to disk. History says that a prompt opened, who answered it and how. It holds no picture and nothing typed.

## Accepted risks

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

The worker opens `\\.\pipe\Remote.Uac.v1`, with one connection, for SYSTEM and the Windows user signed in at the console. Remote Connect (`src/uac.rs`) passes each record on to the server (`dashboard/server/uac.ts` in [useremote/server](https://github.com/useremote/server)) in a binary WebSocket message that starts with `remote-uac-relay`. Being connected to the pipe proves nothing. Every message below the first two is sealed.

| Record | From | Content |
| --- | --- | --- |
| `RUK1` | Both, in the clear | Asks for the helper's public key, and carries it |
| `RUH1` | Server, in the clear | A new 16-byte challenge |
| 1 hello | Helper | In the challenge's context: a new context and the helper's time |
| 2 ping | Server | About every two seconds: whether an Administrative session is running (the lease) |
| 3 pong | Helper | Its time |
| 4 answer | Server | Prompt, yes or no |
| 5 input | Server | Prompt or the desktop, display, one input line |
| 6 prompt | Helper | Prompt, kind, time left, JPEG |
| 7 closed | Helper | Prompt, and whether it was approved, denied, timed out or went away |
| 8 refused | Helper | Prompt, and why nothing was pressed |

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

They use fakes for the desktop and the helper, and never open a prompt, capture a screen or send input. Both read `protocol/uac-channel.json`, and so do the server's own tests.

The CI job **Windows UAC helper service** runs `smoke-service.mts` on a throwaway computer: the elevated script installs the real service, `uac-peer.mts` stands in for the server, links with it and moves the pointer, replayed and forged records are refused, and the script removes everything. Don't run it on a computer you use. GitHub's runners have UAC off, so no test covers a real prompt. After a change to the helper or a new Windows version, [try it by hand](uac.md#try-it).
