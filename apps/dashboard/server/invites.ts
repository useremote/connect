// Invitations. The Owner or an Admin copies a link and sends it privately; nothing is ever mailed. The link works for
// ten minutes and once. Whoever opens it chooses a username and sets up a way to sign in (a password, a passkey or a
// security key), then waits for approval in Users. There are no guest links and no access without an account.
import { prunePermissions } from "./permissions.ts";
import { activity, clientName, clientAddress, failedSignIn } from "./activity.ts";
import { randomBytes } from "node:crypto";
import {
  generateRegistrationOptions, verifyRegistrationResponse, type RegistrationResponseJSON,
} from "@simplewebauthn/server";
import { config } from "./config.ts";
import type { IncomingMessage } from "node:http";
import { HttpError, cookie, cookies, jsonBody, send, text, type Routes } from "./http.ts";
import { checkNewPassword, hashPassword, verifyPassword } from "./password.ts";
import { clearPending, startPending, takePending } from "./pending.ts";
import { isUsername, normalizeUsername, USERNAME_HELP } from "./usernames.ts";
import { usernameProblem } from "./accounts.ts";
import {
  active, administrator, hashToken, identity, load, memberAccount, memberLabel, memberSession, newAccountId, ownerIdentity, ownerUserId, requireStepUp, update, usernameOf,
  type Access, type AuthData, type Grant, type MemberRole, type StoredPasskey,
} from "./store.ts";

const invalid = () => new HttpError(403, "That invitation is invalid or expired.");

/** How long an invitation link works. The Owner then has a week to approve the person who used it. */
export const INVITE_MS = 10 * 60_000;
/** Wrong PINs an invitation takes before it is revoked. */
export const PIN_TRIES = 3;
const PIN = /^[A-Z0-9]{6}$/;
const pinOf = (value: unknown) => text(value).toUpperCase();

/** The grants one invitation link made: they share its digest until it is claimed. */
const linked = (d: AuthData, digest: string) => d.grants.filter(g => g.digest === digest);

/** The invitation's grants, while its link is still unclaimed and in date. */
function openInvite(d: AuthData, digest: string) {
  const list = linked(d, digest);
  if (!list[0]?.pin || list.some(g => g.accepted || !active(g))) throw invalid();
  return list;
}

// In-flight checks count against the limit, but only confirmed failures survive restart.
// One dashboard owns the data directory, and no await separates checking from reserving.
const checking = new Map<string, number>();
async function checkPin(req: IncomingMessage, digest: string, given: unknown) {
  const data = load();
  const first = openInvite(data, digest)[0]!;
  if (!first.pin) throw invalid();
  const pending = checking.get(digest) ?? 0;
  if ((first.pinTries ?? 0) + pending >= PIN_TRIES)
    throw new HttpError(429, "Wait for the previous PIN checks to finish.");
  checking.set(digest, pending + 1);
  try {
    const pin = pinOf(given);
    const right = PIN.test(pin) && await verifyPassword(digest + pin, first.pin);
    const failures = update(d => {
      const list = openInvite(d, digest);
      const failures = (list[0]!.pinTries ?? 0) + Number(!right);
      if (failures < PIN_TRIES) {
        for (const g of list) g.pinTries = failures;
        return failures;
      }
      d.grants = d.grants.filter(g => g.digest !== digest);
      prunePermissions(d);
      return failures;
    });
    if (right) return;
    const revoked = failures >= PIN_TRIES;
    if (data.owner) failedSignIn(data.owner.id, "Invitation", revoked ? "Invitation deleted after wrong PINs" : "Invitation PIN refused", clientAddress(req));
    throw new HttpError(403, revoked ? "Too many wrong PINs. Ask for a new invitation." : "That PIN isn't right.", { pinTries: failures });
  } finally {
    const left = checking.get(digest)! - 1;
    if (left) checking.set(digest, left);
    else checking.delete(digest);
  }
}

/** A username that is in use, or reserved by an account that just gave it up (accounts.ts), can't open a new account. */
function freeUsername(d: AuthData, username: string) {
  const problem = usernameProblem(d, username);
  if (problem) throw new HttpError(409, problem);
}

function cleanName(value: unknown) {
  const name = text(value);
  if (!name || name.length > 80) throw new HttpError(400, "Enter a name of up to 80 characters.");
  return name;
}

function cleanUsername(value: unknown) {
  const username = normalizeUsername(value);
  if (!isUsername(username)) throw new HttpError(400, USERNAME_HELP);
  return username;
}

type Claimed = { owner: string; deviceIds: string[] };

/** Makes the account, with its permanent id, and claims the invitation in one write. Log the result with logClaim once saved. */
function createAccount(d: AuthData, digest: string, id: string, username: string, name: string, credentials: Pick<NonNullable<AuthData["members"]>[number], "password" | "passkeys">): Claimed {
  freeUsername(d, username);
  const role = linked(d, digest)[0]?.role;
  const claimed = claim(d, digest, id);
  (d.members ??= []).push({ id, username, name, ...credentials, createdAt: new Date().toISOString(), ...(role === "Admin" ? { role } : {}) });
  return claimed;
}

// Registration. The same three ways to sign in as everywhere else; all of them end in a session that waits for approval.
export const loginRoutes: Routes = {
  // What the invitation page asks for. Only the link's holder can ask, and nothing is spent.
  "POST /api/invitations/preview": async (req, res) => {
    const digest = hashToken(text((await jsonBody<{ token: string }>(req)).token));
    const first = openInvite(load(), digest)[0]!;
    send(res, 200, { pin: true, pinTries: first.pinTries ?? 0 });
  },
  // A new account with a password. The person chooses their username; the invitation is spent as the account is made.
  "POST /api/member/register": async (req, res) => {
    const body = await jsonBody<{ token: string; pin: string; name: string; username: string; password: string }>(req);
    const digest = hashToken(text(body.token));
    const name = cleanName(body.name);
    const username = cleanUsername(body.username);
    const password = checkNewPassword(body.password);
    freeUsername(load(), username);
    openInvite(load(), digest);
    await checkPin(req, digest, body.pin);
    const hash = await hashPassword(password);
    const ip = clientAddress(req);
    let claimed: Claimed | undefined;
    const id = newAccountId();
    const token = memberSession(id, d => {
      claimed = createAccount(d, digest, id, username, name, { password: { hash, changedAt: new Date().toISOString() } });
    }, ip, clientName(req.headers["user-agent"]), undefined, "password");
    logClaim(claimed!, username, ip, id);
    send(res, 200, { pendingApproval: true }, [cookie(config.sessionCookie, token, config.sessionMs / 1000)]);
  },
  // A new account with a passkey or a security key: step 1, the browser's prompt. The PIN is checked here, so a wrong
  // one is refused before anything is asked of the authenticator.
  "POST /api/member/register/options": async (req, res) => {
    const body = await jsonBody<{ token: string; pin: string; name: string; username: string; kind: string }>(req);
    const digest = hashToken(text(body.token));
    const name = cleanName(body.name);
    const username = cleanUsername(body.username);
    const kind = body.kind === "key" ? "key" : "passkey";
    const d = load();
    freeUsername(d, username);
    openInvite(d, digest);
    await checkPin(req, digest, body.pin);
    // The account's permanent id is made now, so the passkey's user handle is the id it will keep.
    const id = newAccountId();
    const options = await generateRegistrationOptions({
      rpName: config.rpName,
      rpID: config.rpID,
      userID: Buffer.from(id, "base64url"),
      userName: username,
      userDisplayName: name,
      attestationType: "none",
      // Passkeys are discoverable and usually built in or synced. Security keys are separate hardware.
      authenticatorSelection: kind === "key"
        ? { authenticatorAttachment: "cross-platform", residentKey: "discouraged", userVerification: "required" }
        : { residentKey: "required", userVerification: "required" },
      preferredAuthenticatorType: kind === "key" ? "securityKey" : undefined,
      timeout: config.ceremonyMs,
    });
    send(res, 200, options, [startPending({ kind: "register", revision: d.revision, challenge: options.challenge, credentialKind: kind, name,
      username, digest, userId: id })]);
  },
  // Step 2: the authenticator's answer makes the account, spends the invitation and signs the person in to wait.
  "POST /api/member/register/verify": async (req, res) => {
    const { response, passkeyName } = await jsonBody<{ response: RegistrationResponseJSON; passkeyName: string }>(req);
    const p = takePending(req, "register");
    const kind = p.credentialKind ?? "passkey";
    let result;
    try {
      result = await verifyRegistrationResponse({ response: response!, expectedChallenge: p.challenge!, expectedOrigin: config.origin, expectedRPID: config.rpID, requireUserVerification: true });
    } catch {
      throw new HttpError(400, "Remote couldn't save that passkey.");
    }
    if (!result.verified) throw new HttpError(400, "Remote couldn't save that passkey.");
    const { credential, credentialBackedUp } = result.registrationInfo;
    const given = text(passkeyName);
    const passkey: StoredPasskey = {
      id: credential.id,
      name: given && given.length <= 64 ? given : kind === "key" ? "Security key" : "Passkey",
      kind: kind === "key" ? "key" : credentialBackedUp ? "manager" : credential.transports?.includes("hybrid") ? "phone" : "pc",
      publicKey: Buffer.from(credential.publicKey).toString("base64url"),
      counter: credential.counter,
      transports: credential.transports,
      createdAt: new Date().toISOString(),
    };
    const username = p.username!;
    const id = p.userId!;
    const ip = clientAddress(req);
    let claimed: Claimed | undefined;
    const token = memberSession(id, d => {
      if (d.passkeys.some(x => x.id === passkey.id) || d.members?.some(m => m.passkeys?.some(x => x.id === passkey.id)))
        throw new HttpError(409, "That passkey is already added.");
      claimed = createAccount(d, p.digest!, id, username, p.name!, { passkeys: [{ ...passkey, lastUsedAt: passkey.createdAt }] });
    }, ip, clientName(req.headers["user-agent"]), undefined, "passkey");
    logClaim(claimed!, username, ip, id);
    send(res, 200, { pendingApproval: true }, [cookie(config.sessionCookie, token, config.sessionMs / 1000), clearPending]);
  },
};

/**
 * Drops sessions of people with no access left, and accounts with no grant at all: someone whose last grant was
 * revoked, or whose access ended, is removed rather than left behind with a name nobody can use.
 */
export function pruneSessions(d: AuthData) {
  if (d.members) {
    const remaining = new Set(d.grants.map(g => g.userId));
    d.members = d.members.filter(m => remaining.has(m.id));
  }
  for (const [id, s] of Object.entries(d.sessions)) {
    if (s.member && !d.grants.some(g => g.userId === s.member && active(g))) delete d.sessions[id];
  }
}

function activate(grant: Grant) {
  grant.accepted = true;
  delete grant.digest;
  delete grant.pendingApproval;
  if (grant.hours) grant.expiresAt = Date.now() + grant.hours * 3600_000;
  delete grant.hours;
}

/**
 * Claims an invitation, every device it names, inside an update. Log the result with logClaim once the update is
 * saved. The link is spent either way: the account that claims it gets the access.
 */
function claim(d: AuthData, digest: string, userId: string): Claimed {
  const list = linked(d, digest);
  const first = list[0];
  if (!d.owner || !userId || ownerUserId(d) === userId || !first || list.some(g => g.accepted || !active(g))) throw invalid();
  // Devices removed since, and devices the account already has access to, drop out.
  const usable = list.filter(g => d.devices.some(device => device.id === g.deviceId) &&
    !d.grants.some(other => other !== g && other.userId === userId && other.deviceId === g.deviceId && active(other)));
  if (!usable.length) throw invalid();
  d.grants = d.grants.filter(g => g.digest !== digest || usable.includes(g));
  for (const g of usable) {
    g.userId = userId;
    // Consume the link now. Granted hours start only after approval.
    g.pendingApproval = true;
    delete g.digest;
    delete g.pin;
    delete g.pinBound;
    delete g.pinTries;
    // A link claimed just before it expired still leaves the Owner a full week to approve. The link itself is spent.
    g.inviteUntil = Math.max(g.inviteUntil, Date.now() + 7 * 86400_000);
  }
  return { owner: d.owner.id, deviceIds: usable.map(g => g.deviceId) };
}

function logClaim(c: Claimed, username: string, ip: string, id: string) {
  for (const deviceId of c.deviceIds) activity(c.owner, username, "Invite", "Requested approval", username, deviceId, ip, id);
}

export const acceptRoutes: Routes = {
  // A signed-in User who is given another invitation claims it here. Admin invitations make new accounts instead.
  "POST /api/invitations/accept": async (req, res) => {
    const body = await jsonBody<{ token: string; pin: string }>(req);
    const digest = hashToken(text(body.token));
    const d0 = load();
    const person = identity(cookies(req)[config.sessionCookie], d0);
    if (!person || person.id === ownerUserId(d0)) throw invalid();
    if (linked(d0, digest)[0]?.role === "Admin") throw invalid();
    await checkPin(req, digest, body.pin);
    let username = "", id = "";
    const claimed = update(d => {
      const account = identity(cookies(req)[config.sessionCookie], d);
      if (!account || account.id === ownerUserId(d)) throw invalid();
      username = account.username;
      id = account.id;
      return claim(d, digest, account.id);
    });
    logClaim(claimed, username, clientAddress(req), id);
    send(res, 200, { pendingApproval: true });
  },
};

const PERMISSION_NAMES = ["clipboard", "files", "elevated", "terminal"] as const;

export const inviteRoutes: Routes = {
  "POST /api/invitations": async (req, res) => {
    const body = await jsonBody<{ deviceId: string; deviceIds: string[]; allDevices?: boolean; access: Access; permissions?: Record<string, unknown>; hours: number; delivery: string; role?: string; pin: string }>(req);
    const { access, hours, delivery } = body;
    const role: MemberRole = body.role === "Admin" ? "Admin" : "User";
    if (body.role !== undefined && body.role !== "Admin" && body.role !== "User") throw new HttpError(400, "Choose Admin or User.");
    if (!access || !["full", "user", "view"].includes(access) || delivery !== "copy" ||
        (hours !== undefined && (!Number.isInteger(hours) || hours < 1 || hours > 8760))) throw new HttpError(400, "Choose access and enter valid hours.");
    const given = body.permissions;
    if (given !== undefined && (!given || typeof given !== "object" || Array.isArray(given) ||
        Object.entries(given).some(([k, v]) => !(PERMISSION_NAMES as readonly string[]).includes(k) || typeof v !== "boolean")))
      throw new HttpError(400, "Invalid permissions.");
    if ((body.deviceIds !== undefined && !Array.isArray(body.deviceIds)) ||
        (body.deviceId !== undefined && body.deviceIds !== undefined) ||
        (body.allDevices !== undefined && typeof body.allDevices !== "boolean"))
      throw new HttpError(400, "Choose devices.");
    const named = body.deviceIds?.map(text) ?? (body.deviceId !== undefined ? [text(body.deviceId)] : []);
    // Admins reach every device, now and later.
    const allDevices = body.allDevices === true || role === "Admin";
    if (allDevices === (named.length > 0) || named.length > 500 || named.some(id => !id))
      throw new HttpError(400, "Choose devices or select all devices.");
    if (body.pin !== undefined) throw new HttpError(400, "Remote generates the PIN.");
    if (!administrator(load(), cookies(req)[config.sessionCookie])) throw invalid();
    const pin = randomBytes(3).toString("hex").toUpperCase();
    const token = randomBytes(32).toString("base64url");
    const invite = randomBytes(16).toString("hex");
    const now = Date.now();
    const digest = hashToken(token);
    const pinHash = await hashPassword(digest + pin);
    const view = role === "User" && access === "view";
    // File transfers, elevated keys and the terminal need Control: View only never carries them.
    const switches = role === "Admin"
      ? { clipboard: true, files: true, elevated: true, terminal: true }
      : { clipboard: given?.clipboard === true, files: !view && given?.files === true, elevated: false, terminal: !view && given?.terminal === true };
    const { owner, actor, grants } = update(d => {
      const session = cookies(req)[config.sessionCookie];
      const who = administrator(d, session);
      if (!d.owner || !who) throw invalid();
      // Only the Owner invites an Admin.
      if (role === "Admin" && !ownerIdentity(d, session)) throw new HttpError(403, "Only the Owner can invite an Admin.");
      requireStepUp(d, session);
      const ids = named.length ? [...new Set(named)] : d.devices.map(device => device.id);
      if (!ids.length) throw new HttpError(400, "Add a device first.");
      if (ids.some(id => !d.devices.some(device => device.id === id))) throw new HttpError(404, "Device not found.");
      const grants: Grant[] = ids.map(deviceId => ({
        id: randomBytes(16).toString("hex"), deviceId, userId: "", access: role === "Admin" ? "full" : view ? "view" : "user", invite, allDevices,
        digest, inviteUntil: now + INVITE_MS, role,
        expiresAt: null, hours, pin: pinHash, pinTries: 0, pinBound: true,
        // Explicit, so a dashboard that reads a missing value as on (before elevated keys were opt-in) agrees (A-1).
        permissions: { ...switches },
      }));
      pruneSessions(d);
      d.grants.push(...grants);
      return { owner: d.owner, actor: who, grants };
    });
    for (const grant of grants) activity(owner.id, actor.name, "Invite", `${role} invitation created`, "Link", grant.deviceId, clientAddress(req));
    const url = config.origin + "/invitation#" + token;
    send(res, 201, { url, pin, expiresAt: new Date(now + INVITE_MS).toISOString() });
  },
  "POST /api/invitations/:id/approve": async (req, res, params) => {
    const userId = text((await jsonBody<{ userId: string }>(req)).userId);
    const approved = update(d => {
      const token = cookies(req)[config.sessionCookie];
      const who = administrator(d, token);
      if (!d.owner || !who) throw invalid();
      const g = d.grants.find(g => g.id === params.id);
      if (!g?.pendingApproval || !userId || g.userId !== userId || !active(g) || !d.devices.some(x => x.id === g.deviceId)) throw invalid();
      // Only the Owner lets in a person who asked to be an Admin.
      if (memberAccount(d, g.userId)?.role === "Admin" && !ownerIdentity(d, token)) throw new HttpError(403, "Only the Owner can approve an Admin.");
      requireStepUp(d, token);
      activate(g);
      return { owner: d.owner, who, deviceId: g.deviceId, label: memberLabel(d, userId) };
    });
    activity(approved.owner.id, approved.who.name, "User", "Access approved", approved.label, approved.deviceId, clientAddress(req), userId);
    send(res, 204);
  },
  "DELETE /api/invitations/:id": async (req, res, params) => {
    const revoked = update(d => {
      const token = cookies(req)[config.sessionCookie];
      const who = administrator(d, token);
      if (!d.owner || !who) throw invalid();
      const grant = d.grants.find(g => g.id === params.id);
      if (!grant) throw new HttpError(404, "Invitation not found.");
      // Once claimed, deletion must go through the typed confirmation and strong step-up in accounts.ts.
      if (grant.userId || !grant.digest) throw new HttpError(409, "Use Delete account for a claimed invitation.");
      if (grant.role === "Admin" && !ownerIdentity(d, token)) throw new HttpError(403, "Only the Owner can cancel an Admin invitation.");
      d.grants = d.grants.filter(g => g.digest !== grant.digest);
      pruneSessions(d);
      prunePermissions(d);
      return { owner: d.owner, who, grant, username: usernameOf(d, grant.userId) };
    });
    activity(revoked.owner.id, revoked.who.name, "User", "Invitation cancelled", revoked.username || "Unclaimed link", revoked.grant.deviceId, clientAddress(req), revoked.grant.userId);
    send(res, 204);
  },
};
