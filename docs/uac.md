# Remote Windows permission prompts

Windows shows permission (UAC) prompts on a separate secure desktop that ordinary programs can't see or reach. Remote Host can install a helper that runs as SYSTEM and does two things there:

- The device's owner gets a notification with a picture of the prompt and presses **Approve** or **Deny**.
- An Administrative session sees the prompt and uses it with mouse and keyboard. The same helper takes its input for administrator windows on the ordinary desktop.

It is off until someone turns on **Answer Windows permission prompts remotely** in Remote Host settings. The setting appears at the Administrative level.

## Who may do what

| | Notification with Approve and Deny | The prompt and administrator windows in a session |
| --- | --- | --- |
| The device's owner | Yes, after confirming their identity | In an Administrative session |
| Administrative session in control, with administrator windows allowed | No | Yes |
| Other managers of the device, Control and View only sessions | No | No. They see that a prompt waits |
| Remote Host and other programs of the Windows user | No | No. They carry sealed records |

A prompt that asks for a password, or whose layout the helper doesn't know, can't be approved from a notification. It needs an Administrative session or someone at the computer. A prompt can be answered remotely for two minutes and only once, whoever is first.

## Turning it on and off

1. Someone at the computer turns the setting on while nobody is connected. Remote Host asks the server for a new public key and starts the elevated step (`installer-level.ps1`), which shows one local permission prompt.
2. The script checks the bundled helper against the SHA-256 built into Remote Host, runs a copy from a folder only administrators can change, and the helper installs itself in `%ProgramFiles%\Remote UAC Helper` as the service `RemoteUacHelper`. It makes its own key there. The folder is open to SYSTEM and Administrators only.
3. The helper shows a 12-character code in a window of its own. The code covers the device, the server's key and the helper's key.
4. The device's owner enters the code on the device's page in the dashboard, after confirming their identity. If Remote Host had swapped a key, the codes would differ. Five wrong tries or 30 minutes end it. If the code is refused although it was typed correctly, turn the setting off at once and treat the computer as compromised: the helper already answers to the key it was given.

Turning the setting off, choosing a level below Administrative, and uninstalling Remote Host remove the service, its folder and its key. The server forgets its half when Remote Host reports the helper gone or the device is removed. Without the administrator's permission nothing is removed, and the setting stays on.

An update of Remote Host doesn't replace an installed helper. Turn the setting off and on to get the new one.

## What the helper checks

**Finding a prompt.** The foreground window on the Winlogon desktop must belong to `consent.exe` from System32, running as SYSTEM, in the unlocked console session. Its process ID, creation time and window are fixed for as long as the prompt counts. A new process is a new prompt.

**Approve and Deny** press the prompt's own Yes or No button with UI Automation, inside that process. No click or key is sent, so another screen that takes its place can't be answered. The buttons are found by their internal names, `OkButton` and `CancelButton`, which don't depend on the language. If there is anything to type or choose, or either button is missing, disabled or there twice, the helper presses nothing.

**Session input** is mouse and keyboard only, one event at a time. Right before each one the helper checks the desktop, the prompt and the lock again. Keys and buttons still held are released when the prompt, the desktop or the session ends, and again until the ordinary desktop shows them up. The Windows and menu keys are left out on a prompt. The lock screen and the sign-in screen never take input this way.

**Pictures** show the prompt's window and nothing around it. Without one a prompt can be denied but not approved from a notification. The server keeps the latest in memory while the prompt is open and never writes it to disk. History says that a prompt opened, who answered it and how. It holds no picture and nothing typed.

## Accepted risks

- Windows has no way to bind typed or clicked input to one window. If the screen changes in the few milliseconds between the check and the event, the event lands on what came next. The sender is an authenticated administrator, and the sign-in screen still asks for its password. Approve and Deny don't have this gap.
- The server decides who may answer, so whoever controls the server or its key can answer prompts on devices that turned this on. The server also reads what is typed into a prompt in a session.
- If the server runs under the same Windows account as Remote Host on the same computer, other programs of that account can read its key.
- A computer that was already taken over when the setting was turned on can't be protected by it. The local prompt names Windows PowerShell, not Remote.
- Remote Host can hold records back, so it can stop the feature. It can't use it.

## How it works

| Process | Runs in | Does |
| --- | --- | --- |
| `run` | Session 0, the service | Keeps one worker in the console session |
| `worker` | The console session, ordinary desktop | The pipe, the conversation with the server, input for the ordinary desktop |
| `prompt` | The secure desktop, while a prompt is up | The picture, Yes and No, input for the prompt |

The worker opens `\\.\pipe\Remote.Uac.v1`, with one connection, for SYSTEM and the Windows user signed in at the console. Remote Host (`apps/desktop/src/uac.rs`) passes each record on to the server (`apps/dashboard/server/uac.ts`) in a binary WebSocket message that starts with `remote-uac-relay`. Being connected to the pipe proves nothing. Every message below the first two is sealed.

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
cargo test --locked --manifest-path apps/desktop/helper/Cargo.toml
node --test apps/desktop/helper/uac-channel.test.mts apps/dashboard/server/uac.test.ts
node apps/dashboard/tests/permission-prompts.mjs
```

They use fakes for the desktop and the helper, and never open a prompt, capture a screen or send input. Rust and Node read the same `channel-vectors.json`.

The CI job **Windows UAC helper service** runs `smoke-service.mts` on a throwaway computer: the elevated script installs the real service, the server's code links with it and moves the pointer, replayed and forged records are refused, and the script removes everything. Don't run it on a computer you use. GitHub's runners have UAC off, so no test covers a real prompt. Check that by hand after a change to the helper or a new Windows version.

### By hand, in five minutes

You need the computer, a phone or second computer signed in to the dashboard as the device's owner, and Remote Host from an installer.

1. On the computer, open Remote Host settings, choose **Administrative** under what people may do here, and restart Remote Host if it asks.
2. Turn on **Answer Windows permission prompts remotely** and approve the Windows prompt. A window shows a code.
3. On the phone, open the device in the dashboard, choose **Enter code** and enter it.
4. On the computer, right-click Notepad in the Start menu and choose **Run as administrator**. Don't answer. On the phone, open the notifications, check the picture and choose **Approve**. Confirm your identity if asked. Notepad opens.
5. Do the same again and choose **Deny**. Notepad doesn't open.
6. From the second computer, connect in **Administrative** mode and start Notepad as administrator inside the session. The prompt appears over the stream. Click **Yes** in it, then type in Notepad.
7. Connect in **Control** mode and do the same. The session says **Waiting for approval** and shows no picture.
8. In an Administrative session, start something that asks for a password, press Win+L and sign in again, and start two administrator programs in a row. The password can be typed in the session, no key stays down afterwards, and each prompt is answered on its own.
9. Turn the setting off and approve the Windows prompt. `C:\Program Files\Remote UAC Helper` is gone, and the next prompt can only be answered at the computer.
