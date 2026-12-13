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

## Pairing and device credentials

- **Code.** Pair in the host app opens `/api/enroll` and the dashboard returns a 10-character code (Crockford base32, about 50 bits) that is valid for 10 minutes. The dashboard keeps only its SHA-256 hash. A new code, Stop or expiry ends the previous one.
- **Redemption.** The owner enters the code in Add device. It works once. The dashboard creates the device with a random id and a 256-bit credential, sends both to the waiting app over the same socket and keeps only the credential's hash. There is no shared host key.
- **Storage.** The host app keeps the credential in Windows Credential Manager, encrypted for the signed-in Windows user. It sends it with its device id as a bearer token to `/api/host`. Requests from browsers, which carry an `Origin` header, are refused there. A new connection for the same device replaces the old one.
- **Removal.** Removing a device closes its host connection and its stream at once, the host app deletes its credential, and the old credential is refused from then on. The host app forgets its credential only on that close or on a 401 marked `X-Remote-Credential: revoked`, which the dashboard sends only once it has an owner. Any other refusal, such as from a proxy, is retried.
- **Discovery.** The host app never connects to a dashboard it found by itself until the person confirms the address. Plain http is allowed only for `127.0.0.1`, and `localhost` is pinned to it. The host app always shows when someone is streaming, whatever the dashboard asks.
- **Limits.** In any 10 minutes: 10 wrong codes per sign-in session, 30 per client address and 20 codes issued per address. At most 5 pairings wait per address and 500 in total. Behind a proxy, set `REMOTE_TRUST_PROXY=1` so these apply to the client address.
- **Streams.** Every input line is checked against the viewer's access level before it reaches the host. View Only sends none, and Ctrl+Alt+Del needs Full Access. Revoking access, an expired grant or sign-in, or removing the device ends the stream right after the change, and within 250 ms when the change comes from outside the server.

## Deployment gateway

`deploy/Caddyfile` binds to `127.0.0.1`, uses TLS with a certificate you supply, verifies the engine's local certificate on the way to it, strips a Cloudflare Access token header and cookie before forwarding, and sets `no-store` on responses. With the loopback patch applied, the engine's own listeners are not reachable from the network. See [configuration.md](configuration.md#deployment-files).

## Known limitations

- Guest links and access without an account are disabled. An invited person signs in with the invited email address.
- Pairing limits and failed attempts are kept in server memory, so they reset when the dashboard restarts.
- The update checks read GitHub releases of `useremote/remote`, which is private. They find no releases unless `REMOTE_UPDATE_TOKEN` can read the repository or `REMOTE_UPDATE_REPO` points elsewhere. Neither app installs updates.
- The dashboard supports one owner account.
- Failed password attempts are counted across all clients in server memory, so they reset on restart and a flood of failures pauses password sign-in for everyone.
- The license status of distributing the engine alongside the apps is unresolved, see [engine.md](engine.md#licensing).
