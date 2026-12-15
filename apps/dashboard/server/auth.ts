// Remote's sign-in routes. Cloudflare Access is the first sign-in; this is the second.
//
// Public:
//   GET  /api/auth/session           { me, setupNeeded, methods }: me is null without a valid session
//   POST /api/auth/login/options     passkey or security key, step 1
//   POST /api/auth/login/verify      passkey or security key, step 2: starts a session
//   POST /api/auth/login/password    email and password; may answer { needsCode } for the authenticator step
//   POST /api/auth/login/code        six-digit authenticator code after the password
//   GET  /api/auth/sso/start         single sign-on: off to the identity provider (callback in oidc.ts)
//   POST /api/auth/setup/options     create the account with a passkey, step 1 (only while there is no owner)
//   POST /api/auth/setup/verify      create the account with a passkey, step 2
//   POST /api/auth/setup/password    create the account with a password
//   POST /api/auth/logout            ends the session
// Signed in only:
//   PATCH  /api/profile              name and email
//   GET    /api/auth/settings        what Account > Authentication shows
//   POST   /api/passkeys/options     add a passkey or security key, step 1
//   POST   /api/passkeys/verify      add a passkey or security key, step 2
//   PATCH  /api/passkeys/:id         rename
//   DELETE /api/passkeys/:id         delete, unless it's the last way to sign in
//   PUT    /api/password             set or change the password
//   POST   /api/totp/setup           authenticator app, step 1: secret and QR code
//   POST   /api/totp/verify          authenticator app, step 2: confirm a code to turn it on
//   DELETE /api/totp                 turn the authenticator app off
//   PUT    /api/sso                  configure single sign-on
//   DELETE /api/sso                  turn single sign-on off
import type { IncomingMessage, ServerResponse } from "node:http";
import { randomBytes } from "node:crypto";
import {
  generateAuthenticationOptions,
  generateRegistrationOptions,
  verifyAuthenticationResponse,
  verifyRegistrationResponse,
  type AuthenticationResponseJSON,
  type RegistrationResponseJSON,
} from "@simplewebauthn/server";
import { config } from "./config.ts";
import { HttpError, cookie, cookies, jsonBody, send, text, type Routes } from "./http.ts";
import { clearPending, peekPending, startPending, takePending, type Pending } from "./pending.ts";
import { checkNewPassword, DUMMY_HASH, hashPassword, verifyPassword } from "./password.ts";
import { accountLabel, groupSecret, newSecret, qrDataUrl, verifyCode } from "./totp.ts";
import { discover, redirectUri, start as startSso } from "./oidc.ts";
import { clientName, clientAddress, failedSignIn } from "./activity.ts";
import { changeCredentials, createSession, requireRevision, endOtherSessions, endSession, load, identity, sessionIsValid, update, type AuthData, type Owner, type StoredPasskey } from "./store.ts";

// ---------- helpers ----------

function me(owner: Owner) {
  const initials =
    owner.name
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((w) => w[0]!.toUpperCase())
      .join("") || "?";
  return { id: owner.id, name: owner.name, initials, email: owner.email, role: "Admin" as const };
}

function profile(body: { name?: unknown; email?: unknown }, emailRequired = false): { name: string; email: string } {
  const name = text(body.name);
  const email = text(body.email);
  if (!name || name.length > 80) throw new HttpError(400, "Enter a name of up to 80 characters.");
  if (emailRequired && !email) throw new HttpError(400, "Enter your email. You'll sign in with it.");
  if (email && (email.length > 254 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email))) throw new HttpError(400, "Enter a valid email address.");
  return { name, email };
}

const pad = (n: number) => String(n).padStart(2, "0");
/** The browser names new credentials in its own time zone; this is the fallback. */
function credentialName(value: unknown, kind: "passkey" | "key"): string {
  const name = text(value);
  if (name && name.length <= 64) return name;
  const d = new Date();
  return `${kind === "key" ? "Security key" : "Passkey"} ${pad(d.getMonth() + 1)}-${pad(d.getDate())}-${d.getFullYear()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

const listCredentials = (passkeys: StoredPasskey[]) =>
  passkeys.map(({ id, name, kind, createdAt, lastUsedAt }) => ({ id, name, kind, createdAt, lastUsedAt: lastUsedAt ?? null }));

function settings(d: AuthData) {
  return {
    passkeys: listCredentials(d.passkeys),
    password: d.password ? { changedAt: d.password.changedAt } : null,
    totp: d.totp ? { enabledAt: d.totp.enabledAt } : null,
    sso: d.sso ? { issuer: d.sso.issuer, clientId: d.sso.clientId, linked: !!d.sso.subject } : null,
    redirectUri,
  };
}

function signedIn(req: IncomingMessage, res: ServerResponse, owner: Owner, revision: string, finish?: (data: AuthData) => void) {
  const token = createSession(revision, finish, clientAddress(req), clientName(req.headers["user-agent"]));
  send(res, 200, { me: me(owner) }, [cookie(config.sessionCookie, token, config.sessionMs / 1000), clearPending]);
}

function registrationOptions(owner: Owner, existing: StoredPasskey[], kind: "passkey" | "key") {
  return generateRegistrationOptions({
    rpName: config.rpName,
    rpID: config.rpID,
    userID: Buffer.from(owner.id, "base64url"),
    userName: owner.email || owner.name,
    userDisplayName: owner.name,
    attestationType: "none",
    excludeCredentials: existing.map((p) => ({ id: p.id, transports: p.transports })),
    // Passkeys are discoverable and usually built in or synced. Security keys are separate hardware.
    authenticatorSelection:
      kind === "key"
        ? { authenticatorAttachment: "cross-platform", residentKey: "discouraged", userVerification: "required" }
        : { residentKey: "required", userVerification: "required" },
    preferredAuthenticatorType: kind === "key" ? "securityKey" : undefined,
    timeout: config.ceremonyMs,
  });
}

async function verifyNew(response: RegistrationResponseJSON | undefined, p: Pending): Promise<StoredPasskey> {
  let result;
  try {
    result = await verifyRegistrationResponse({
      response: response!,
      expectedChallenge: p.challenge!,
      expectedOrigin: config.origin,
      expectedRPID: config.rpID,
      requireUserVerification: true,
    });
  } catch {
    throw new HttpError(400, "Remote couldn't save that passkey.");
  }
  if (!result.verified) throw new HttpError(400, "Remote couldn't save that passkey.");
  const { credential, credentialBackedUp } = result.registrationInfo;
  const kind = p.credentialKind ?? "passkey";
  return {
    id: credential.id,
    name: credentialName(p.name, kind),
    // Synced passkeys live in a password manager; hybrid ones on a phone; the rest on this computer.
    kind: kind === "key" ? "key" : credentialBackedUp ? "manager" : credential.transports?.includes("hybrid") ? "phone" : "pc",
    publicKey: Buffer.from(credential.publicKey).toString("base64url"),
    counter: credential.counter,
    transports: credential.transports,
    createdAt: new Date().toISOString(),
  };
}

// Wrong passwords: after 10 in 15 minutes, password sign-in pauses for the rest of that window.
const failures: number[] = [];
function checkRate() {
  const now = Date.now();
  while (failures.length && failures[0]! < now - 15 * 60 * 1000) failures.shift();
  if (failures.length >= 10) throw new HttpError(429, "Too many wrong passwords. Wait 15 minutes, or sign in with a passkey.");
}

const noOwner = () => new HttpError(409, "There's no account yet. Create one first.");
const ownerExists = () => new HttpError(409, "Remote already has an account. Sign in instead.");

// ---------- public routes ----------

export const publicRoutes: Routes = {
  "GET /api/auth/session": async (req, res) => {
    const d = load();
    const account = identity(cookies(req)[config.sessionCookie], d);
    send(res, 200, {
      me: account ? { ...me(account), role: account.id === d.owner?.id ? "Admin" : "User" } : null,
      setupNeeded: !d.owner,
      methods: { passkey: d.passkeys.length > 0, password: !!d.password, sso: !!d.sso },
    });
  },

  "POST /api/auth/login/options": async (_req, res) => {
    const { owner, passkeys, revision } = load();
    if (!owner) throw noOwner();
    if (!passkeys.length) throw new HttpError(409, "No passkey is set up yet. Sign in another way, then add one in Account > Authentication.");
    const options = await generateAuthenticationOptions({
      rpID: config.rpID,
      allowCredentials: passkeys.map((p) => ({ id: p.id, transports: p.transports })),
      userVerification: "required",
      timeout: config.ceremonyMs,
    });
    send(res, 200, options, [startPending({ kind: "login", revision, challenge: options.challenge })]);
  },

  "POST /api/auth/login/verify": async (req, res) => {
    const response = (await jsonBody<AuthenticationResponseJSON>(req)) as AuthenticationResponseJSON;
    const p = takePending(req, "login");
    const { owner, passkeys } = load();
    const passkey = passkeys.find((x) => x.id === response.id);
    const refuse = (message: string) => {
      if (owner) failedSignIn(owner.id, "Passkey", "Passkey sign-in failed", clientAddress(req));
      return new HttpError(401, message);
    };
    if (!owner || !passkey) throw refuse("That passkey isn't registered with Remote.");
    let result;
    try {
      result = await verifyAuthenticationResponse({
        response,
        expectedChallenge: p.challenge!,
        expectedOrigin: config.origin,
        expectedRPID: config.rpID,
        requireUserVerification: true,
        credential: { id: passkey.id, publicKey: Buffer.from(passkey.publicKey, "base64url"), counter: passkey.counter, transports: passkey.transports },
      });
    } catch {
      throw refuse("Remote couldn't verify that passkey.");
    }
    if (!result.verified) throw refuse("Remote couldn't verify that passkey.");
    signedIn(req, res, owner, p.revision, (d) => {
      const current = d.passkeys.find((key) => key.id === passkey.id);
      if (!current || current.counter !== passkey.counter) throw new HttpError(409, "Passkey changed. Sign in again.");
      current.counter = result.authenticationInfo.newCounter;
      current.lastUsedAt = new Date().toISOString();
    });
  },

  "POST /api/auth/login/password": async (req, res) => {
    const body = await jsonBody<{ email: string; password: string }>(req);
    checkRate();
    const { owner, password, totp, revision } = load();
    const email = text(body.email).toLowerCase();
    const given = typeof body.password === "string" ? body.password : "";
    const emailMatches = !!owner?.email && owner.email.toLowerCase() === email;
    const ok = (await verifyPassword(given, password && emailMatches ? password.hash : DUMMY_HASH)) && !!password && emailMatches;
    if (!ok) {
      failures.push(Date.now());
      // Only the email that was tried is kept, never the password.
      if (owner) failedSignIn(owner.id, email, "Password sign-in failed", clientAddress(req));
      throw new HttpError(401, password ? "That email and password don't match." : "Password sign-in isn't set up. Sign in with a passkey, then set a password in Account > Authentication.");
    }
    if (totp) {
      requireRevision(load(), revision);
      return send(res, 200, { needsCode: true }, [startPending({ kind: "code", revision })]);
    }
    signedIn(req, res, owner!, revision);
  },

  "POST /api/auth/login/code": async (req, res) => {
    const { code } = await jsonBody<{ code: string }>(req);
    const step = peekPending(req, "code");
    const { owner, totp } = load();
    if (!owner || !totp) throw new HttpError(409, "The authenticator app was turned off. Sign in again.");
    const used = verifyCode(totp.secret, code, totp.lastStep);
    if (used === null) {
      failedSignIn(owner.id, owner.email || owner.name, "Authenticator code refused", clientAddress(req));
      step.fail("That code isn't right. Check your authenticator app and try again.");
    }
    step.done();
    signedIn(req, res, owner, step.p.revision, (d) => {
      if (!d.totp || d.totp.lastStep !== totp.lastStep) throw new HttpError(409, "Sign in again.");
      d.totp.lastStep = used!;
    });
  },

  "GET /api/auth/sso/start": async (_req, res, _params, url) => {
    await startSso(res, url.searchParams.get("next"));
  },

  "POST /api/auth/setup/options": async (req, res) => {
    const details = profile(await jsonBody<{ name: string; email: string }>(req));
    const account = load();
    if (account.owner) throw ownerExists();
    const owner: Owner = { id: randomBytes(32).toString("base64url"), ...details };
    const options = await registrationOptions(owner, [], "passkey");
    send(res, 200, options, [startPending({ kind: "first", revision: account.revision, challenge: options.challenge, owner })]);
  },

  "POST /api/auth/setup/verify": async (req, res) => {
    const { response, passkeyName } = await jsonBody<{ response: RegistrationResponseJSON; passkeyName: string }>(req);
    const p = takePending(req, "first");
    const passkey = await verifyNew(response, { ...p, name: passkeyName });
    const account = changeCredentials(p.revision, (d) => {
      if (d.owner) throw ownerExists();
      d.owner = p.owner!;
      d.passkeys = [{ ...passkey, lastUsedAt: passkey.createdAt }]; // creating it is the first sign-in
      d.sessions = {};
      return d;
    });
    signedIn(req, res, account.owner!, account.revision);
  },

  "POST /api/auth/setup/password": async (req, res) => {
    const body = await jsonBody<{ name: string; email: string; password: string }>(req);
    const details = profile(body, true);
    const current = load();
    if (current.owner) throw ownerExists();
    const hash = await hashPassword(checkNewPassword(body.password));
    const account = changeCredentials(current.revision, (d) => {
      if (d.owner) throw ownerExists();
      d.owner = { id: randomBytes(32).toString("base64url"), ...details };
      d.password = { hash, changedAt: new Date().toISOString() };
      d.sessions = {};
      return d;
    });
    signedIn(req, res, account.owner!, account.revision);
  },

  "POST /api/auth/logout": async (req, res) => {
    endSession(cookies(req)[config.sessionCookie], clientAddress(req));
    send(res, 204, undefined, [cookie(config.sessionCookie, "", 0)]);
  },
};

// ---------- signed in only ----------

/** Signing in must stay possible: keep at least one passkey, security key or password. */
function keepsAWayIn(d: AuthData) {
  if (d.passkeys.length === 0 && !d.password) throw new HttpError(409, "This is your last way to sign in. Add a passkey or a password first.");
}

/** Recheck the session at write time, after any asynchronous verification. */
function changeAccount<T>(req: IncomingMessage, revision: string, change: (data: AuthData, token: string) => T): T {
  const token = cookies(req)[config.sessionCookie];
  return changeCredentials(revision, (data) => {
    if (!token || !sessionIsValid(token, data)) throw new HttpError(401, "Sign in again.");
    return change(data, token);
  });
}

export const protectedRoutes: Routes = {
  "PATCH /api/profile": async (req, res) => {
    const d0 = load();
    const details = profile(await jsonBody<{ name: string; email: string }>(req), !!d0.password);
    const owner = changeAccount(req, d0.revision, (d) => (d.owner = { ...d.owner!, ...details }));
    send(res, 200, { me: me(owner) });
  },

  "GET /api/auth/settings": async (_req, res) => {
    send(res, 200, settings(load()));
  },

  "POST /api/passkeys/options": async (req, res) => {
    const body = await jsonBody<{ kind: string; name: string }>(req);
    const kind = body.kind === "key" ? "key" : "passkey";
    const { owner, passkeys, revision } = load();
    if (!owner) throw noOwner();
    const options = await registrationOptions(owner, passkeys, kind);
    send(res, 200, options, [startPending({ kind: "add", revision, challenge: options.challenge, credentialKind: kind, name: text(body.name) })]);
  },

  "POST /api/passkeys/verify": async (req, res) => {
    const { response, passkeyName } = await jsonBody<{ response: RegistrationResponseJSON; passkeyName: string }>(req);
    const p = takePending(req, "add");
    const passkey = await verifyNew(response, { ...p, name: p.name || passkeyName });
    const d = changeAccount(req, p.revision, (d) => {
      if (d.passkeys.some((x) => x.id === passkey.id)) throw new HttpError(409, "That passkey is already added.");
      d.passkeys.push(passkey);
      return d;
    });
    send(res, 200, settings(d), [clearPending]);
  },

  "PATCH /api/passkeys/:id": async (req, res, { id }) => {
    const { revision } = load();
    const name = text((await jsonBody<{ name: string }>(req)).name);
    if (!name || name.length > 64) throw new HttpError(400, "Enter a name of up to 64 characters.");
    update((d) => {
      requireRevision(d, revision);
      if (!sessionIsValid(cookies(req)[config.sessionCookie], d)) throw new HttpError(401, "Sign in again.");
      const p = d.passkeys.find((x) => x.id === id);
      if (!p) throw new HttpError(404, "That passkey doesn't exist any more.");
      p.name = name;
    });
    send(res, 204);
  },

  "DELETE /api/passkeys/:id": async (req, res, { id }) => {
    changeAccount(req, load().revision, (d) => {
      if (!d.passkeys.some((p) => p.id === id)) throw new HttpError(404, "That passkey doesn't exist any more.");
      d.passkeys = d.passkeys.filter((p) => p.id !== id);
      keepsAWayIn(d);
    });
    send(res, 204);
  },

  "PUT /api/password": async (req, res) => {
    const body = await jsonBody<{ current: string; next: string }>(req);
    const { password, owner, revision } = load();
    if (!owner?.email) throw new HttpError(409, "Add your email in Edit profile first. You'll sign in with it.");
    if (password && !(await verifyPassword(typeof body.current === "string" ? body.current : "", password.hash))) {
      throw new HttpError(401, "Your current password isn't right.");
    }
    const hash = await hashPassword(checkNewPassword(body.next));
    const d = changeAccount(req, revision, (d, token) => {
      endOtherSessions(d, token);
      d.password = { hash, changedAt: new Date().toISOString() };
      return d;
    });
    send(res, 200, settings(d));
  },

  "POST /api/totp/setup": async (_req, res) => {
    const { owner, password, revision } = load();
    if (!owner || !password) throw new HttpError(409, "Set a password first. The authenticator app adds a code after it.");
    const secret = newSecret();
    send(res, 200, { secret: groupSecret(secret), qr: await qrDataUrl(secret, accountLabel(owner.email, owner.name)) }, [startPending({ kind: "totp-setup", revision, secret })]);
  },

  "POST /api/totp/verify": async (req, res) => {
    const { code } = await jsonBody<{ code: string }>(req);
    const step = peekPending(req, "totp-setup");
    const used = verifyCode(step.p.secret!, code);
    if (used === null) step.fail("That code isn't right. Check the time on your phone and try again.");
    step.done();
    const d = changeAccount(req, step.p.revision, (d) => {
      d.totp = { secret: step.p.secret!, enabledAt: new Date().toISOString(), lastStep: used! };
      return d;
    });
    send(res, 200, settings(d), [clearPending]);
  },

  "DELETE /api/totp": async (req, res) => {
    const data = changeAccount(req, load().revision, (d) => {
      d.totp = null;
      return d;
    });
    send(res, 200, settings(data));
  },

  "PUT /api/sso": async (req, res) => {
    const body = await jsonBody<{ issuer: string; clientId: string; clientSecret: string }>(req);
    const issuer = text(body.issuer);
    const clientId = text(body.clientId);
    const { sso, revision } = load();
    const suppliedSecret = text(body.clientSecret);
    const sameClient = sso?.issuer === issuer && sso.clientId === clientId;
    if (!issuer || !clientId) throw new HttpError(400, "Fill in the issuer URL and client ID.");
    if (!sameClient && !suppliedSecret) throw new HttpError(400, "Enter a client secret for this issuer and client ID.");
    if (clientId.length > 256 || suppliedSecret.length > 1024) throw new HttpError(400, "The client ID or secret is too long.");
    const doc = await discover(issuer);
    const d = changeAccount(req, revision, (d) => {
      const saved = sameClient && doc.issuer === issuer ? d.sso : null;
      const clientSecret = suppliedSecret || saved?.clientSecret;
      if (!clientSecret) throw new HttpError(400, "Enter a secret for the new issuer.");
      d.sso = { issuer: doc.issuer, clientId, clientSecret, subject: saved?.subject };
      return d;
    });
    send(res, 200, settings(d));
  },

  "DELETE /api/sso": async (req, res) => {
    const data = changeAccount(req, load().revision, (d) => {
      d.sso = null;
      return d;
    });
    send(res, 200, settings(data));
  },
};
