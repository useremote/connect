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

The window runs under a CSP that allows only its own files and Tauri IPC (`connect-src ipc: http://ipc.localhost`). It blocks form submission, plugins and inline scripts. Its capability file grants the main window event access and the minimize, maximize, close, drag and maximized-state window commands, and nothing else. The Rust side makes one outbound request, the GitHub release check, and opens a release page only if its URL came from the last check.

## Deployment gateway

`deploy/Caddyfile` binds to `127.0.0.1`, uses TLS with a certificate you supply, verifies the engine's local certificate on the way to it, strips a Cloudflare Access token header and cookie before forwarding, and sets `no-store` on responses. With the loopback patch applied, the engine's own listeners are not reachable from the network. See [configuration.md](configuration.md#deployment-files).

## Known limitations

- Engine integration is not implemented, so the dashboard has no access control over streams yet. Roles, guest links and invitations exist in the interface only.
- The update checks read GitHub releases of `useremote/remote`, which is private. They find no releases unless `REMOTE_UPDATE_TOKEN` can read the repository or `REMOTE_UPDATE_REPO` points elsewhere. Neither app installs updates.
- The dashboard supports one owner account.
- Failed password attempts are counted across all clients in server memory, so they reset on restart and a flood of failures pauses password sign-in for everyone.
- The license status of distributing the engine alongside the apps is unresolved, see [engine.md](engine.md#licensing).
