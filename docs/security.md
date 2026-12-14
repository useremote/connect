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

- **Code.** Pair in the host app opens `/api/enroll` and the dashboard returns a 10-character code (Crockford base32, about 50 bits) that is valid for 10 minutes. The dashboard keeps only its SHA-256 hash. Regeneration, closing the app or expiry invalidates the previous code.
- **Redemption.** The owner enters the code in Add device. It works once. The dashboard creates the device with a random id and a 256-bit credential, sends both to the waiting app over the same socket and keeps only the credential's hash. There is no shared host key.
- **Storage.** The host app keeps the credential in Windows Credential Manager, encrypted for the signed-in Windows user. It sends it with its device id as a bearer token to `/api/host`. Requests from browsers, which carry an `Origin` header, are refused there. A new connection for the same device replaces the old one.
- **Removal.** Removing a device closes its host connection and its stream at once, the host app deletes its credential, and the old credential is refused from then on. The host app forgets its credential only on that close or on a 401 marked `X-Remote-Credential: revoked`, which the dashboard sends only once it has an owner. Any other refusal, such as from a proxy, is retried. While the dashboard can't be reached, Unpair in the host app deletes the credential locally after a confirmation. The dashboard keeps the device listed until it is removed there, but no copy of its credential remains to connect with.
- **Discovery.** The host imports a setup string and requires confirmation of the exact dashboard origin. Plain http is allowed only for `127.0.0.1`, and `localhost` is pinned to it. The host app always shows when someone is streaming, whatever the dashboard asks.
- **Limits.** In any 10 minutes: 10 wrong codes per sign-in session, 30 per client address and 20 codes issued per address. At most 5 pairings wait per address and 500 in total. Behind a proxy, set `REMOTE_TRUST_PROXY=1` so these apply to the client address.
- **Streams.** Every input line is checked against the viewer's access level before it reaches the host. View Only may change displays but cannot send control input, and Ctrl+Alt+Del needs Full Access. Revoking access, an expired grant or sign-in, or removing the device ends the stream right after the change, and within 250 ms when the change comes from outside the server.

## Invitations

Every recipient signs in with an email code. Configure `REMOTE_SMTP_URL` and `REMOTE_MAIL_FROM` for delivery, including sign-in codes for copied links. An invitation contains a random 256-bit token in the URL fragment. Only its hash is stored. A link lasts seven days and is consumed once. A verified recipient who claims an unaddressed link must wait for the owner to approve that exact account in Users. Sending a link through Remote binds it to the specified address before delivery. Owners can revoke pending or active grants. Optional access hours start at acceptance or approval. Existing grants keep their original expiration.

A request for a sign-in code gets the same answer, just as quickly, whether or not the address is invited. The code is mailed after the reply, and a failed delivery is logged on the server by its error code only. A wrong code gets the same answer after the same work whether or not a code was sent: the server reads the account file and hashes and compares the code in constant time either way, and records the refusal after the reply. Without `REMOTE_SMTP_URL` and `REMOTE_MAIL_FROM`, every request gets the same 503 saying email sign-in isn't set up.

Device and account names can appear in the owner activity log, with the client address of the request (see `REMOTE_TRUST_PROXY`). It records owner and member sign-ins and sign-outs, and refused sign-ins with only the email or account that was tried. In any 10 minutes, refused sign-ins are recorded one by one at most 10 times per client address and 20 times per network. An IPv6 /64 counts as one address and an IPv6 /48 as one network, so rotating through the /64s of a /48 gains nothing. An IPv4 address is its own network. Further attempts are counted in one event per address or network, which says how many were not recorded and is updated as more arrive. Past 1,000 addresses and networks at once, new ones share one such allowance and count. Refused sign-ins are kept apart from other events, for 30 days and at most 5,000, so they cannot fill the journal or push other events out of the owner's list (see [configuration](configuration.md#host-app)). Past 5,000, the networks with the most refused sign-ins lose their oldest first, and the owner's list takes the newest of each network in turn, so one network's attempts cannot push out another's. Events are recorded after the change is saved. Passwords, authentication codes, tokens, credential hashes, pairing codes and invitation links are excluded. Connected host apps report their Windows edition and app version, which the owner and invited people see on the device. Desktop diagnostics export an allowlist of status fields and recent connection events.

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

- Guest links and access without an account are disabled. An invited person signs in with the invited email address.
- Pairing limits and failed attempts are kept in server memory, so they reset when the dashboard restarts.
- Public release checks do not require a token. Never install a release whose manifest cannot be authenticated.
- The dashboard supports one owner account.
- Failed password attempts are counted across all clients in server memory, so they reset on restart and a flood of failures pauses password sign-in for everyone.
- Refused sign-in allowances and counts are kept in server memory. A count is written when it starts, then at most once a second and whenever the owner opens the list, so a restart can lose up to a second of it. With refused sign-ins from more than 100 networks, the owner's list shows only the newest of each.
- A refused sign-in code is recorded after the reply, but the journal write can still delay the server's next reply by a few milliseconds, mostly while refusals from that address are recorded one by one.
- The license status of distributing the engine alongside the apps is unresolved, see [engine.md](engine.md#licensing).
