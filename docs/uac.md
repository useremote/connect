# Remote Windows permission prompts

The helper can install a protected Windows service and answer an authenticated health probe. It also provides a prompt and lease guard and read-only Windows prompt verification. The service advertises zero desktop capabilities. Remote Host still uses local assistance for permission prompts.

## Trust boundary

The locally approved installer and Windows are trusted. The paired server authorizes each action, and the helper enforces its scope and lifetime. Remote Host, the Windows user session, and the network can relay, delay, reorder, or drop records. Protect the server key and authorized dashboard sessions from that Windows user. A server running under the same account as Remote Host cannot provide that separation. The server sees decrypted content and is trusted with it. Compromise of either pinned private key allows past captures to be decrypted and requires re-enrollment. The relay can deny service and suppress revocation, so leases expire on the helper's own clock after at most five seconds.

Install through a locally verified package or an installer already in a protected location. The helper copies itself to a new protected file, verifies the supplied release digest from that same open file, then registers the quoted absolute path. Verify the running installer itself before elevation. Hashing its copy leaves the trust of the bootstrap unchanged. Transfer the device ID and pinned public keys over an authenticated enrollment path outside Remote Host's authority, or have the administrator verify the fingerprints in the trusted installer before committing enrollment. `ProtectedDir::create`, `create_file`, `open`, and `read` use fixed names and verify SYSTEM/Administrators ACLs, owners and links. The enrolled key and server pin stay in that directory. The per-user installer bundles the helper as a file. A trusted elevation and enrollment flow for Remote Host settings is still pending.

## Authenticated records

Use `Peer::new(role, device, secret, pin)` in Rust and `createUacPeer(role, device, secret, pin)` in Node. Device is the 32 ASCII bytes of the pairing ID used in the dashboard. Secret and pin are raw 32-byte X25519 keys. Rust exposes `random::<32>()` and `public_key` for key generation. Node exposes `generateUacKeyPair`. Keep the private keys in the endpoints.

The endpoints use static X25519 and reject noncontributory or reflected peer keys. A record has the following byte layout. Integers are unsigned and big-endian.

| Bytes | Field |
| --- | --- |
| 0–3 | `RUA1` |
| 4 | Sender, `1` helper or `2` server |
| 5–36 | Device ID |
| 37–52 | Single-use random context ID |
| 53–60 | Sequence, exactly 1 then incremented by 1 per sender per context |
| 61–68 | Exclusive expiry, milliseconds on the helper's monotonic clock |
| 69–84 | Fresh random 16-byte record salt |
| 85 onward | Ciphertext, at most 512 KiB, then a 16-byte authentication tag |

HKDF-SHA256 uses the X25519 shared secret, record salt, and info `Remote UAC record v1\0 || helper public key || server public key || header`. The derived 32-byte key encrypts one AES-256-GCM record with an all-zero 12-byte nonce. The entire header is associated data. The random salt and context, direction, and sequence in the key derivation separate the record keys. Invalid records leave receive counters unchanged. The helper always passes its own monotonic time to `open`. `context(id, deadline)` caps every authenticated expiry, and must be allocated once for each accepted context. Drop contexts and revoke leases on link failure. Discard an unusable context instead of restarting its sequence.

## Service health

The administrator CLI is `remote-uac-helper.exe install DEVICE SERVER_PUBLIC_KEY RELEASE_SHA256`. The server public key and the trusted release digest are 64-character hex strings. It prints the newly generated public pin in hex. The Service Control Manager invokes `run`. Use a separate trusted copy of the executable to run `uninstall` so Windows can remove the installed image.

`createUacHealthProbe(device, secret, helperPin)` sends `RUH1` followed by a 16-byte random challenge. `Health::reply` returns an authenticated record in that challenge context. Its payload starts with byte `1`, then a fresh 16-byte control context, the helper's current monotonic time and its expiry, as two big-endian `u64` values. The server calls `ping(hello)` to send byte `2` in the new context. The helper replies with `[3, 0]`, a health response with zero enabled capabilities. `verify(pong)` authenticates that response. The challenge and hello are single-use on the server. The helper checks a five-second expiry and refuses replayed or forged commands. This probe grants no lease and sets no page capability.

## Prompt integration contract

- **Host transport.** `Pipe::for_active_console` opens `\\.\pipe\Remote.Uac.v1` with one instance and a DACL for SYSTEM and the active console logon SID. Open with `FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE` and identification-level security quality of service. Select message read mode and relay one complete record at a time, in order. `poll(now)` limits incoming messages to 4 KiB and 120 records per second. `send(frame)` allows a full-size outgoing record. The Host treats both directions as opaque. A connected pipe alone never sets `adminInput`.
- **Link establishment to implement.** The server issues a fresh 16-byte random challenge on every connection, usable once. The helper's authenticated `hello` on that challenge echoes a helper boot nonce, a helper monotonic sample, and a helper-issued control context and deadline. The helper activates that control context only on an authenticated acknowledgement. The server accepts only a `hello` bound to its pending challenge. The server derives conservative helper-clock estimates using elapsed local monotonic time since sending the challenge. The helper independently enforces expiry. Reconnects start with fresh challenges and discard old contexts.
- **Prompts.** After activation, publish `prompt-open` (`id`, `kind`, `expires`) on the control context and `prompt-image` on that prompt's context. Each prompt ID is a fresh random nonce tied in the helper to the console logon, live prompt process ID, process creation time and window. `Guard::observe` expires the binding after two minutes and invalidates it on desktop or target change. `prompt-closed` retires its context. The server exposes consent images only to the device owner and the active Administrative controller. Restrict credential images to that controller. The page otherwise shows the existing waiting state.
- **Decisions.** The server handles `approve` and `deny` in the prompt context only after checking current device ownership and step-up. `Guard::decide(id, decision, fresh, now)` consumes an accepted decision and returns the bound prompt, `NeedsPassword`, or `Stale`. Return `approved`, `denied`, `needs-password`, or `stale` only after the platform reports the corresponding outcome. Log request and outcome metadata in History. Keep images and typed input out of logs.
- **Administrative input.** `Guard::offer_lease` generates the ID and deadline for `lease-offer`. The server sends `lease-grant` on that context only for an active `full` controller, binding a fresh 16-byte controller ID to the remote session. `Guard::grant_lease` accepts the offer once. Send `session-input` on that lease context, with controller and a prompt ID for secure-desktop input. Call `Guard::input_target` on every event with a fresh observation. `lease-revoke`, a desktop lock, disable, transport failure, or a new logon invalidates the lease. The server stops issuing grants as soon as the full session ends or its authorization changes. Set `adminInput` only after the enrolled helper and its actual Windows capabilities are verified.

The application message names above reserve the integration roles. The health exchange is implemented separately. Neither endpoint dispatches the prompt or lease messages yet.

## Windows verification still needed

`Candidate::foreground` verifies the foreground window's live process, exact System32 image path, SYSTEM token, and active, unlocked console logon from a thread already on `WinSta0\Winlogon`. It leaves prompt kind undecided. `SendInput` queues input globally. Even an immediate foreground-window check leaves a gap in which Windows can show a different screen before the queued input arrives. Require a target-bound Windows mechanism for pointing, typing, and capture. Require locale-independent evidence for consent versus credentials and for the intended Yes or Cancel action. Verify all of this on isolated Windows systems across supported builds, display languages, prompt types, and lock/switch races before enabling any native action. [Windows SendInput documentation](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput) and [Windows secure desktop policy](https://learn.microsoft.com/en-us/windows/security/threat-protection/security-policy-settings/user-account-control-switch-to-the-secure-desktop-when-prompting-for-elevation).

Tests read `apps/desktop/helper/channel-vectors.json` in both Rust and Node. Run `cargo test --locked --manifest-path apps/desktop/helper/Cargo.toml` and `node --test apps/desktop/helper/uac-channel.test.mts` from the repository root. The fake desktop and temporary filesystem checks never start a service, open a live prompt, capture a desktop, or inject input.

## Five-minute service smoke test

On a disposable Windows VM, sign in at its console and open an elevated terminal. Use a trusted checkout, Node 26, and Rust. From the repository root run:

```powershell
cargo build --locked --manifest-path apps/desktop/helper/Cargo.toml
node apps/desktop/helper/smoke-service.mts apps/desktop/helper/target/debug/remote-uac-helper.exe
```

The script installs with a disposable server key, checks the ACLs, authenticates the helper, tests forgery and replay rejection, and removes the service and enrollment. It exercises no desktop actions. CI runs the same check in the **Windows UAC helper service** job.
