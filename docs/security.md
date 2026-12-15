# Security

This describes what the code does today. It is not an audit.

## Dashboard server

- **Session required.** Every `/api` request outside the public sign-in routes needs a valid server-side session and gets 401 otherwise, whatever headers a proxy in front of it adds. Any identity provider or access gateway in front of the dashboard is an extra layer, not something the server trusts.
- **Cookies.** The session cookie is `__Host-remote_session`, Secure, HttpOnly and SameSite=Strict, valid for 24 hours by default. The passkey prompt cookie uses the same attributes. Only the single sign-on round trip uses SameSite=Lax.
- **Same origin.** POST and other state-changing requests must carry an `Origin` header equal to `REMOTE_ORIGIN` and, when present, `Sec-Fetch-Site: same-origin`. Request bodies are limited to 64 KiB and must be JSON.
- **Headers.** The server sets `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY` and a CSP with `script-src 'self'`, `style-src 'self'`, `connect-src 'self'`, `object-src 'none'` and `frame-ancestors 'none'`. The built page repeats the policy in a meta tag. There are no inline scripts or styles.
- **Listening address.** The server listens on `127.0.0.1` unless `REMOTE_HOST` says otherwise. Put a TLS-terminating proxy in front of it. `REMOTE_ORIGIN` must be https except on localhost.
- **Sign-in methods.** Passkeys and security keys use WebAuthn with user verification required. Passwords are at least 12 characters and hashed with scrypt. After 10 wrong passwords in 15 minutes, password sign-in pauses for the rest of that window, and a password change signs out other browsers. An authenticator app (TOTP, six digits) is asked for after the password when enabled, and codes cannot be reused. Single sign-on uses OpenID Connect authorization code flow with PKCE, state and nonce. Remote checks the verified email on first sign-in and the linked provider subject on later sign-ins. Credential changes and account recovery invalidate pending sign-ins.
- **Storage.** The server writes account data to one JSON file with mode `0600` on POSIX systems. On Windows, use filesystem permissions to restrict access to the file and its backups. Passwords and session tokens are hashed. The authenticator secret and the single sign-on client secret are stored in plain text.

The server and reset command use a temporary lock beside the account file. If a crash leaves `auth.json.lock` behind, stop the dashboard and confirm the reset command has exited before removing the lock.

## Account recovery

The dashboard supports one owner account. While none exists, the sign-in page offers setup. The first person to successfully complete setup becomes the owner. Restrict who can reach a new deployment until setup is complete.

If you are locked out, run this on the server:

```sh
npm run reset-passkeys -w apps/dashboard -- --yes
```

It removes the owner, every sign-in method and every session. The next visitor can create a new account, so restrict access to the page while you do this.

## Host app

The window runs under a CSP that allows only its own files and Tauri IPC (`connect-src ipc: http://ipc.localhost`). It blocks form submission, plugins and inline scripts. Its capability file grants the main window event access and the minimize, maximize, close, drag and maximized-state window commands, and nothing else. The Rust side connects to the dashboard it is set up with and to GitHub for the release check, and opens a release page only if its URL came from the last check.

### Host controls

The person at the host computer can always narrow what the dashboard allows. The dashboard cannot change any of these.

- **Emergency lock.** Ends any stream, drops the dashboard connection and blocks streams, pairing and reconnection until it is unlocked in the window, which asks first. It fails closed: the lock counts as on from launch until `emergency-lock` has been read and found absent, any file at that path keeps it on whatever it holds, and Unlock turns it off only after the file is removed. It survives restarts. Locking also works from the notification area menu; unlocking does not.
- **Disconnect now.** Ends any stream and drops the dashboard connection at once, until Reconnect or the next launch.
- **Permissions.** Each stream start carries `access` and `permissions` (`input`, `elevated`, `displays`, `clipboard`, `files`, `audio`). A permission holds only when the dashboard grants it as a boolean `true` and this computer's allow list permits it. Missing or malformed fields count as refused. Starts without `permissions`, from older dashboards, keep their `access` level with displays and sound, and no clipboard or files. The engine gets `view`, `user` or `full` from the result, the options line has sound removed when it is not allowed, and the host drops input, `attention` and `display` lines the stream may not send before they reach the engine. Clipboard and file transfer have their own local opt-in (`src/transfer.rs`).
- **Start automatically.** Starts the engine once per launch, when the dashboard confirms a paired computer, and never while locked or disconnected. Stop cancels it for that launch.
- **Share system details.** When on, health reports add CPU and memory load, app uptime, engine uptime while the engine runs, the Windows edition and hardware (processor, graphics, memory size and engine revision). When off, they carry only capture state, computer uptime (the protocol requires it), the display list and the app version. Some fields are sent either way: which of input, administrator windows, displays and sound this computer allows (`localAllow`, so the dashboard offers only modes that can work), which encoders it offers (from `remote-engine probe`, which captures nothing), and which power actions it currently allows. The owner sees everything a host reports. Invited people see only whether capture is on and the display list; load, uptimes, hardware, encoders and local limits are the owner's.
- **Narrowing, not widening, while linked.** Turning an opt-in off always works. Turning one on (Start automatically, Share system details, any permission, clipboard or file switch, or a power action) is refused while a dashboard link is up (`save_settings`, `set_transfer_policy` and `set_power_permission` check this), so a viewer driving this computer's mouse cannot widen its own limits. Use Disconnect now first.
- **Power controls.** Restart, Sleep and Shut down are offered only for actions listed in `power.json` on this computer, each turned on separately here. No file, or an unreadable one, allows nothing, and the file is read at each request. Nothing is offered or run under the emergency lock. The dashboard names one of three fixed actions, never a command. The host refuses repeated or expired request ids and runs the action as the signed-in user without forcing apps closed. On the dashboard only the owner's own session can ask, after a confirmation dialog, with at most a few requests per device in ten minutes. Each request and the computer's answer or silence is recorded in the activity log. Wake is unavailable: it needs a sender on the computer's own network, and Remote has none.
- **Clipboard and files.** A transfer needs three things at once: the dashboard's permission for that stream, the switch for it on this computer (`transfer.json`, all off by default and never set by the dashboard), and no emergency lock. The dashboard's permission combines the device's privacy switches, the person's grant (clipboard on by default, files only when granted explicitly) and any temporary override. Clipboard is text only, up to 64 KB, and is read only when the viewer asks. Files from the viewer go to Downloads\Remote under a checked name, never over an existing file, and are never opened. Files to the viewer need the person at this computer to pick the file and the viewer to accept. Files are limited to 256 MB.
- **Visibility.** A stream always shows in the window and in the notification area icon's tooltip and menu. With notifications on, Windows notifications announce when a stream starts and ends. They use the app id the installer gives its shortcuts, so a copy run without the installer may not show them.
- **Closing.** With Keep running when closed on, the window's close button hides Remote to the notification area and says so; Quit Remote in that menu or in This computer ends any stream and exits. A second launch shows the running copy's window instead of starting another.

## Pairing and device credentials

- **Code.** Pair in the host app opens `/api/enroll` and the dashboard returns a 10-character code (Crockford base32, about 50 bits) that is valid for 10 minutes. The dashboard keeps only its SHA-256 hash. Regeneration, closing the app or expiry invalidates the previous code.
- **Redemption.** The owner enters the code in Add device. It works once. The dashboard creates the device with a random id and a 256-bit credential, sends both to the waiting app over the same socket and keeps only the credential's hash. There is no shared host key.
- **Storage.** The host app keeps the credential in Windows Credential Manager, encrypted for the signed-in Windows user. It sends it with its device id as a bearer token to `/api/host`. Requests from browsers, which carry an `Origin` header, are refused there. A new connection for the same device replaces the old one.
- **Removal.** Removing a device closes its host connection and its stream at once, the host app deletes its credential, and the old credential is refused from then on. The host app forgets its credential only on that close or on a 401 marked `X-Remote-Credential: revoked`, which the dashboard sends only once it has an owner. Any other refusal, such as from a proxy, is retried. While the dashboard can't be reached, Unpair in the host app deletes the credential locally after a confirmation. The dashboard keeps the device listed until it is removed there, but no copy of its credential remains to connect with.
- **Discovery.** The host imports a setup string and requires confirmation of the exact dashboard origin. Plain http is allowed only for `127.0.0.1`, and `localhost` is pinned to it. The host app always shows when someone is streaming, whatever the dashboard asks.
- **Limits.** In any 10 minutes: 10 wrong codes per sign-in session, 30 per client address and 20 codes issued per address. At most 5 pairings wait per address and 500 in total. Behind a proxy, set `REMOTE_TRUST_PROXY=1` so these apply to the client address.
- **Ending a stream.** Disconnect now and the emergency lock on the host end any stream at once (see [host controls](#host-controls)). In the dashboard the owner can end or refuse anyone's session, and a person can end their own.
- **Streams.** Every input line is checked against the viewer's access level before it reaches the host. View Only may change displays but cannot send control input, and Ctrl+Alt+Del needs Full Access. Revoking access, an expired grant or sign-in, or removing the device ends the stream right after the change, and within 250 ms when the change comes from outside the server.

## Invitations

An invitation is bound to an email address, which the owner must enter when creating it. The recipient signs in with an emailed one-time code for that verified address, so `REMOTE_SMTP_URL` and `REMOTE_MAIL_FROM` must be configured before anyone can accept. The owner copies the link and sends it; the Send email button is disabled, so Remote does not mail invitations. The link holds a random 256-bit token in the URL fragment, and only its hash is stored. A link works for seven days and is consumed once. Claiming it consumes the link and starts owner approval: the owner has seven days from the claim to approve that exact account in Users. Optional access hours start only when the owner approves, so the seven-day link expiry is separate from the length of access. The same address cannot be invited twice for one device. Owners can revoke pending or active grants.

### Session access modes

Full, User and View are chosen per connection, not stored on the account. A person may pick any mode up to their current maximum (their grant, raised by an active temporary override); the owner's maximum is Full. View sends no keyboard or mouse input, User allows input but not Ctrl+Alt+Del or other attention keys, and Full allows both. The server lowers a requested mode that exceeds the maximum, lowers it further to what the host computer itself allows, and never raises it in place. Each input line is checked against the mode and permissions on the server and again on the host, and the engine runs in the mode it was started with, never Full without the elevated permission. When a person's maximum falls, an override ends or the host narrows its limits, the stream is closed with a code that makes the viewer reconnect, and the server lowers the mode then. A dropped connection can resume within a short window with the mode and owner approval it already had, not a higher one. A device can also require the owner to approve each stream from someone else.

### Limits of privilege separation

The modes separate what Remote forwards, not what Windows allows. With the elevated permission, input can reach administrator windows and Ctrl+Alt+Del. Anyone with keyboard control of a desktop where an administrator is signed in effectively has that user's operating system rights. Leave Elevated off for anyone you would not trust with that account, and use the device privacy switches or the host's Privacy settings to block it for everyone. User mode does not limit what an ordinary signed-in, unlocked desktop already allows.

A request for a sign-in code gets the same answer, just as quickly, whether or not the address is invited. The code is mailed after the reply, and a failed delivery is logged on the server by its error code only. A wrong code gets the same answer after the same work whether or not a code was sent: the server reads the account file and hashes and compares the code in constant time either way, and records the refusal after the reply. Without `REMOTE_SMTP_URL` and `REMOTE_MAIL_FROM`, every request gets the same 503 saying email sign-in isn't set up.

Device and account names can appear in the owner activity log, with the client address of the request (see `REMOTE_TRUST_PROXY`). It records owner and member sign-ins and sign-outs, and refused sign-ins with only the email or account that was tried. In any 10 minutes, refused sign-ins are recorded one by one at most 10 times per client address and 20 times per network. An IPv6 /64 counts as one address and an IPv6 /48 as one network, so rotating through the /64s of a /48 gains nothing. An IPv4 address is its own network. Further attempts are counted in one event per address or network, which says how many were not recorded and is updated as more arrive. Past 1,000 addresses and networks at once, new ones share one such allowance and count. Refused sign-ins are kept apart from other events, for 30 days and at most 5,000, so they cannot fill the journal or push other events out of the owner's list (see [configuration](configuration.md#host-app)). Past 5,000, the networks with the most refused sign-ins lose their oldest first, and the owner's list takes the newest of each network in turn, so one network's attempts cannot push out another's. Events are recorded after the change is saved.

Security audit history is kept apart from ordinary history. Security events (sign-ins, pairing, invitations, user changes, history deletions, power requests and settings changes) are never pruned, so a flood of sessions cannot push them out. Ordinary activity, such as connections and session events, is capped at 50,000 rows, oldest dropped first. The owner can delete ended sessions from the session history, one at a time or all at once, and that never touches audit events: each deletion writes its own audit event, in the same transaction, saying who did it and from where, and a deletion that cannot be recorded does not happen. Sessions still running are never deleted. Refused sign-ins follow the separate limits above. Passwords, authentication codes, tokens, credential hashes, pairing codes and invitation links are excluded. Connected host apps report their Windows edition and app version, which the owner and invited people see on the device. Desktop diagnostics export an allowlist of status fields and recent connection events.

## Release signing

The update checks offer only releases whose `remote-release.json` is signed with the Ed25519 key that matches `REMOTE_RELEASE_PUBLIC_KEY`. `.github/workflows/release.yml` builds in one job that never sees the private key, `REMOTE_RELEASE_SIGNING_KEY`. A second job, `sign`, runs only for `main` in the GitHub Environment `release`. It checks out the same commit, runs no npm install or build, and signs the manifest only if it is identical to the one the build job wrote.

The branch checks in the workflow file are a second line only. Anyone who can push a branch can change the workflow on that branch and run it, so the key is safe only if the environment's rules guard it and no other copy is stored in GitHub. A repository admin sets this up once, in the repository's Settings:

1. Under Environments, create `release` before the next release run. A run that names a missing environment creates it with no protection rules.
2. In `release`, under Deployment branches and tags, choose Selected branches and tags and add the branch rule `main`.
3. Under Required reviewers, add the people who approve releases, then save the protection rules. With more than one maintainer, also turn on Prevent self-review, so the person who starts a run can't approve it.
4. Under Environment secrets, add `REMOTE_RELEASE_SIGNING_KEY`, the Ed25519 private key in PKCS #8 PEM.
5. Under Secrets and variables, Actions, delete the repository secret `REMOTE_RELEASE_SIGNING_KEY`. Any job on any branch can read a repository secret, whatever the environment allows.
6. Keep `REMOTE_RELEASE_PUBLIC_KEY` as a repository variable. It is public, and the build job embeds it in the host app.

After that, a run on `main` waits for a reviewer before `sign` starts. Runs on other branches never ask for the environment and leave the manifest unsigned. Protect `main` so that changes, including to the workflow, reach it only through review.

A private repository needs GitHub Pro or Team for environments, and on those plans required reviewers work only in public repositories, so the branch rule alone guards the key. Without an environment, don't store the signing key in GitHub. The `sign` job then stops with an error and the build stays unsigned.

## Deployment gateway

`deploy/Caddyfile` binds to `127.0.0.1`, uses TLS with a certificate you supply, verifies the engine's local certificate on the way to it, strips a Cloudflare Access token header and cookie before forwarding, and sets `no-store` on responses. With the loopback patch applied, the engine's own listeners are not reachable from the network. See [configuration.md](configuration.md#deployment-files).

## Known limitations

- Guest links and access without an account do not exist. An invited person must sign in with the invited, verified email address.
- Remote does not send invitation emails. The owner copies the link.
- Wake is unavailable.
- Pairing limits and failed attempts are kept in server memory, so they reset when the dashboard restarts.
- Public release checks do not require a token. Never install a release whose manifest cannot be authenticated.
- The dashboard supports one owner account.
- Failed password attempts are counted across all clients in server memory, so they reset on restart and a flood of failures pauses password sign-in for everyone.
- Refused sign-in allowances and counts are kept in server memory. A count is written when it starts, then at most once a second and whenever the owner opens the list, so a restart can lose up to a second of it. With refused sign-ins from more than 100 networks, the owner's list shows only the newest of each.
- A refused sign-in code is recorded after the reply, but the journal write can still delay the server's next reply by a few milliseconds, mostly while refusals from that address are recorded one by one.
- The license status of distributing the engine alongside the apps is unresolved, see [engine.md](engine.md#licensing).
