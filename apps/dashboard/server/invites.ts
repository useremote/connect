import { prunePermissions } from "./permissions.ts";
import { activity, clientName, clientAddress, failedSignIn } from "./activity.ts";
import { randomBytes, randomInt, timingSafeEqual } from "node:crypto";
import nodemailer from "nodemailer";
import { config } from "./config.ts";
import type { IncomingMessage } from "node:http";
import { HttpError, cookie, cookies, jsonBody, send, text, type Routes } from "./http.ts";
import { checkNewPassword, hashPassword, verifyPassword } from "./password.ts";
import { active, hashToken, identity, load, memberAccount, memberLabel, memberSession, requireStepUp, update, type Access, type AuthData, type Grant } from "./store.ts";

function address(value: unknown) {
  const email = text(value).toLowerCase();
  if (email.length > 254 || !/^[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}$/i.test(email)) throw new HttpError(400, "Enter one email address.");
  return email;
}

const mailConfigured = () => !!(process.env.REMOTE_SMTP_URL && process.env.REMOTE_MAIL_FROM);

async function deliver(to: string, subject: string, body: string) {
  if (!mailConfigured()) throw new HttpError(503, "Configure Remote email delivery first.");
  try {
    await nodemailer.createTransport(process.env.REMOTE_SMTP_URL!).sendMail({ to: { address: to, name: "" }, from: process.env.REMOTE_MAIL_FROM!, subject, text: body });
  } catch (e) {
    // Only the error code, such as EAUTH or ETIMEDOUT: messages can quote the mail server URL or the recipient.
    const code = (e as { code?: unknown } | null)?.code;
    console.error("Remote could not send an email:", typeof code === "string" && /^[A-Z_]{2,32}$/.test(code) ? code : "unknown error");
    throw new HttpError(503, "Remote could not send the email.");
  }
}

const challenges = new Map<string, { email: string; digest: string; until: number; attempts: number; invite?: string }>();
// What a code is compared with when the id has no live challenge, so that path does the same work. Never accepted.
const NO_CHALLENGE = hashToken(randomBytes(32).toString("base64url"));
const sent = new Map<string, number>();
const invalid = () => new HttpError(403, "That code or invitation is invalid or expired.");

/** Wrong PINs an invitation takes before it is revoked. */
export const PIN_TRIES = 5;
const PIN = /^[A-Z0-9]{6}$/;
const pinOf = (value: unknown) => text(value).toUpperCase();

/** The grants one invitation link made: they share its digest until it is claimed. */
const linked = (d: AuthData, digest: string) => d.grants.filter(g => g.digest === digest);

/** The invitation's grants, while its link is still unclaimed and in date. */
function openInvite(d: AuthData, digest: string) {
  const list = linked(d, digest);
  if (!list.length || list.some(g => g.accepted || !active(g))) throw invalid();
  return list;
}

// In-flight checks count against the limit, but only confirmed failures survive restart.
// One dashboard owns the data directory, and no await separates checking from reserving.
const checking = new Map<string, number>();
async function checkPin(req: IncomingMessage, digest: string, given: unknown) {
  const data = load();
  const first = openInvite(data, digest)[0]!;
  if (!first.pin) return;
  const pending = checking.get(digest) ?? 0;
  if ((first.pinTries ?? 0) + pending >= PIN_TRIES)
    throw new HttpError(429, "Wait for the previous PIN checks to finish.");
  checking.set(digest, pending + 1);
  try {
    const pin = pinOf(given);
    const right = PIN.test(pin) && await verifyPassword(pin, first.pin);
    const revoked = update(d => {
      const list = openInvite(d, digest);
      const failures = right ? 0 : (list[0]!.pinTries ?? 0) + 1;
      if (failures < PIN_TRIES) {
        for (const g of list) g.pinTries = failures;
        return false;
      }
      d.grants = d.grants.filter(g => g.digest !== digest);
      prunePermissions(d);
      return true;
    });
    if (right) return;
    if (data.owner) failedSignIn(data.owner.id, "Invitation", revoked ? "Invitation revoked after wrong PINs" : "Invitation PIN refused", clientAddress(req));
    throw new HttpError(403, revoked ? "Too many wrong PINs. Ask for a new invitation." : "That PIN isn't right.");
  } finally {
    const left = checking.get(digest)! - 1;
    if (left) checking.set(digest, left);
    else checking.delete(digest);
  }
}

/** An email that already belongs to the owner, a member account or someone else's access can't open a new account. */
function freeEmail(d: AuthData, email: string, digest: string) {
  if (d.owner?.email.toLowerCase() === email || memberAccount(d, email) || d.grants.some(g => g.email === email && g.digest !== digest)) {
    throw new HttpError(409, "That email already has an account. Sign in instead.");
  }
}

// Email ownership is proved independently of possession of the invitation URL.
export const loginRoutes: Routes = {
  // The answer is the same, and as quick, for every address: the code is mailed after the response is sent,
  // and a failed delivery is only logged on the server. Otherwise the status or timing would tell anyone which
  // addresses are invited. Without mail configured, every address gets the same 503.
  "POST /api/member/code": async (req, res) => {
    const body = await jsonBody<{ email: string; token: string }>(req);
    const email = address(body.email);
    if (!mailConfigured()) throw new HttpError(503, "Email sign-in isn't set up on this Remote server. Ask the person who runs it.");
    const digest = hashToken(text(body.token));
    const d = load();
    // An invitation with a PIN is claimed after sign-in, with the PIN (POST /api/invitations/accept).
    const invite = d.grants.find(g => g.email === email && g.digest === digest && active(g) && !g.pin);
    const id = randomBytes(32).toString("base64url");
    const code = String(randomInt(100_000_000)).padStart(8, "0");
    const codeDigest = hashToken(code);
    const now = Date.now();
    for (const [key, item] of challenges) if (item.until <= now) challenges.delete(key);
    for (const [key, until] of sent) if (until <= now) sent.delete(key);
    const inviteKey = invite && "invite/" + invite.id;
    let mail: (() => Promise<void>) | undefined;
    if (!sent.has(email) && sent.size < 500 && challenges.size < 1000 && !(inviteKey && sent.has(inviteKey)) &&
        (invite || d.grants.some(g => g.email === email && active(g)))) {
      if (inviteKey) sent.set(inviteKey, now + 60_000);
      for (const [key, previous] of challenges) if (previous.email === email) challenges.delete(key);
      sent.set(email, now + 60_000);
      challenges.set(id, { email, digest: codeDigest, until: now + 300_000, attempts: 5, invite: invite?.digest });
      mail = () => deliver(email, "Sign in to Remote", "Your Remote sign-in code is " + code + ". It expires in five minutes.").catch(() => {
        // deliver logged why. Let the person ask again at once.
        challenges.delete(id);
        if (sent.get(email) === now + 60_000) sent.delete(email);
      });
    }
    send(res, 200, { id });
    if (mail) setImmediate(mail);
  },
  // A wrong code is refused after the same work whether or not the id is a live challenge, so the timing
  // doesn't tell anyone which addresses are invited either: both load the account file, hash the code and
  // compare it in constant time, and the refusal is recorded only after the reply is sent.
  "POST /api/member/sign-in": async (req, res) => {
    const body = await jsonBody<{ id: string; code: string }>(req);
    const id = text(body.id);
    const found = challenges.get(id);
    const item = found && found.until > Date.now() ? found : undefined;
    if (item && --item.attempts <= 0) challenges.delete(id);
    const owner = load().owner;
    const ip = clientAddress(req);
    const given = Buffer.from(hashToken(text(body.code)));
    const expected = Buffer.from(item?.digest ?? NO_CHALLENGE);
    const right = given.length === expected.length && timingSafeEqual(given, expected);
    if (!item || !right) {
      // setImmediate runs after the 403 is sent: the error below reaches the reply through promise callbacks only.
      if (item && owner) setImmediate(failedSignIn, owner.id, item.email, "Member sign-in code refused", ip);
      throw invalid();
    }
    challenges.delete(id);
    let claimed: Claimed | undefined;
    const token = memberSession(item.email, d => {
      const account = memberAccount(d, item.email);
      if (account && !account.emailVerified) {
        delete account.password;
        account.emailVerified = true;
        for (const [key, session] of Object.entries(d.sessions))
          if (session.member === item.email) delete d.sessions[key];
      }
      if (item.invite) claimed = claim(d, item.invite, item.email);
    }, ip, clientName(req.headers["user-agent"]));
    if (claimed) logClaim(claimed, item.email, ip);
    send(res, item.invite ? 200 : 204, item.invite ? { pendingApproval: true } : undefined,
      [cookie(config.sessionCookie, token, config.sessionMs / 1000)]);
  },
  // What the invitation page asks for. Only the link's holder can ask, and nothing is spent.
  "POST /api/invitations/preview": async (req, res) => {
    const digest = hashToken(text((await jsonBody<{ token: string }>(req)).token));
    const first = openInvite(load(), digest)[0]!;
    send(res, 200, { email: first.email || null, pin: !!first.pin });
  },
  // Accepting without an account creates one, with a password, and claims the invitation in the same write. The
  // account's email is the invitation's when it has one; otherwise the first account to accept it claims it.
  "POST /api/member/register": async (req, res) => {
    const body = await jsonBody<{ token: string; pin: string; name: string; email: string; password: string }>(req);
    const digest = hashToken(text(body.token));
    const name = text(body.name);
    if (!name || name.length > 80) throw new HttpError(400, "Enter a name of up to 80 characters.");
    const email = address(body.email);
    const password = checkNewPassword(body.password);
    const d0 = load();
    const first = openInvite(d0, digest)[0]!;
    if (first.email && first.email !== email) throw new HttpError(400, "Use the email this invitation is for.");
    freeEmail(d0, email, digest);
    await checkPin(req, digest, body.pin);
    const hash = await hashPassword(password);
    const ip = clientAddress(req);
    let claimed: Claimed | undefined;
    const token = memberSession(email, d => {
      freeEmail(d, email, digest);
      claimed = claim(d, digest, email);
      const now = new Date().toISOString();
      (d.members ??= []).push({ email, name, emailVerified: false, password: { hash, changedAt: now }, createdAt: now });
    }, ip, clientName(req.headers["user-agent"]));
    logClaim(claimed!, email, ip);
    send(res, 200, { pendingApproval: true }, [cookie(config.sessionCookie, token, config.sessionMs / 1000)]);
  },
};

export function pruneSessions(d: AuthData) {
  // Removing the last grant, including by deleting a device, frees a self-asserted address.
  if (d.members) {
    const remaining = new Set(d.grants.map(g => g.email));
    d.members = d.members.filter(m => m.emailVerified || remaining.has(m.email));
  }
  for (const [id, s] of Object.entries(d.sessions)) {
    if (s.member && !d.grants.some(g => g.email === s.member && active(g))) delete d.sessions[id];
  }
}

function activate(grant: Grant) {
  grant.accepted = true;
  delete grant.digest;
  delete grant.pendingApproval;
  if (grant.hours) grant.expiresAt = Date.now() + grant.hours * 3600_000;
}

type Claimed = { owner: string; deviceIds: string[] };

/**
 * Claims an invitation, every device it names, inside an update. Log the result with logClaim once the update is
 * saved. An invitation with an email binds to that account only; one without binds to the first account that claims
 * it. Either way the link is spent.
 */
function claim(d: AuthData, digest: string, email: string): Claimed {
  const list = linked(d, digest);
  const first = list[0];
  if (!d.owner || !email || d.owner.email.toLowerCase() === email || !first || list.some(g => g.accepted || !active(g)) ||
      (first.email && first.email !== email)) throw invalid();
  // Devices removed since, and devices the account already has access to, drop out.
  const usable = list.filter(g => d.devices.some(device => device.id === g.deviceId) &&
    !d.grants.some(other => other !== g && other.email === email && other.deviceId === g.deviceId && active(other)));
  if (!usable.length) throw invalid();
  d.grants = d.grants.filter(g => g.digest !== digest || usable.includes(g));
  for (const g of usable) {
    g.email = email;
    // Consume the link now. Granted hours start only after owner approval.
    g.pendingApproval = true;
    delete g.digest;
    delete g.pin;
    delete g.pinTries;
    // A link claimed just before it expired still leaves the owner a full week to approve. The link itself is spent.
    g.inviteUntil = Math.max(g.inviteUntil, Date.now() + 7 * 86400_000);
  }
  return { owner: d.owner.id, deviceIds: usable.map(g => g.deviceId) };
}

function logClaim(c: Claimed, email: string, ip: string) {
  for (const deviceId of c.deviceIds) activity(c.owner, email, "Invite", "Requested approval", email, deviceId, ip);
}

export const acceptRoutes: Routes = {
  "POST /api/invitations/accept": async (req, res) => {
    const body = await jsonBody<{ token: string; pin: string }>(req);
    const digest = hashToken(text(body.token));
    const d0 = load();
    const person = identity(cookies(req)[config.sessionCookie], d0);
    if (!person || person.id === d0.owner?.id) throw invalid();
    await checkPin(req, digest, body.pin);
    let email = "";
    const claimed = update(d => {
      const account = identity(cookies(req)[config.sessionCookie], d);
      if (!account || account.id === d.owner?.id) throw invalid();
      email = account.email;
      return claim(d, digest, account.email);
    });
    logClaim(claimed, email, clientAddress(req));
    send(res, 200, { pendingApproval: true });
  },
};

export const inviteRoutes: Routes = {
  "POST /api/invitations": async (req, res) => {
    const body = await jsonBody<{ email: string; deviceId: string; deviceIds: string[]; allDevices?: boolean; access: Access; hours: number; delivery: string; role: string; pin: string }>(req);
    // Optional: without one, the first account to accept the link claims it.
    const email = text(body.email) ? address(body.email) : "";
    const { access, hours, delivery } = body;
    if (!access || !["full", "user", "view"].includes(access) || (body.role !== undefined && body.role !== "User") ||
        delivery !== "copy" ||
        (hours !== undefined && (!Number.isInteger(hours) || hours < 1 || hours > 8760))) throw new HttpError(400, "Choose access and enter valid hours.");
    if ((body.deviceIds !== undefined && !Array.isArray(body.deviceIds)) ||
        (body.deviceId !== undefined && body.deviceIds !== undefined) ||
        (body.allDevices !== undefined && typeof body.allDevices !== "boolean"))
      throw new HttpError(400, "Choose devices.");
    const named = body.deviceIds?.map(text) ?? (body.deviceId !== undefined ? [text(body.deviceId)] : []);
    const allDevices = body.allDevices === true;
    if (allDevices === (named.length > 0) || named.length > 500 || named.some(id => !id))
      throw new HttpError(400, "Choose devices or select all devices.");
    const pin = pinOf(body.pin);
    if (pin && !PIN.test(pin)) throw new HttpError(400, "Enter a PIN of 6 letters or digits.");
    const pinHash = pin ? await hashPassword(pin) : undefined;
    const token = randomBytes(32).toString("base64url");
    const invite = randomBytes(16).toString("hex");
    const now = Date.now();
    const digest = hashToken(token);
    const { owner, grants } = update(d => {
      const session = cookies(req)[config.sessionCookie];
      if (!d.owner || identity(session, d)?.id !== d.owner.id) throw invalid();
      requireStepUp(d, session);
      const ids = named.length ? [...new Set(named)] : d.devices.map(device => device.id);
      if (!ids.length) throw new HttpError(400, "Add a device first.");
      if (ids.some(id => !d.devices.some(device => device.id === id))) throw new HttpError(404, "Device not found.");
      if (email && email === d.owner.email.toLowerCase()) throw new HttpError(409, "This person already has access or a pending invitation.");
      const account = memberAccount(d, email);
      if (account && !account.emailVerified)
        throw new HttpError(409, "An unverified account already uses this email. Remove it in Users first.");
      const wanted = ids.filter(id => !email || !d.grants.some(g => g.email === email && g.deviceId === id && active(g)));
      if (!wanted.length) throw new HttpError(409, "This person already has access or a pending invitation.");
      const grants: Grant[] = wanted.map(deviceId => ({
        id: randomBytes(16).toString("hex"), deviceId, email, access, invite, allDevices,
        digest, inviteUntil: now + 7 * 86400_000,
        expiresAt: null, hours, ...(pinHash ? { pin: pinHash, pinTries: 0 } : {}),
        // Explicit, so a dashboard that reads a missing value as on (before elevated keys were opt-in) agrees (A-1).
        permissions: { elevated: false },
      }));
      pruneSessions(d);
      d.grants.push(...grants);
      return { owner: d.owner, grants };
    });
    for (const grant of grants) activity(owner.id, owner.name, "Invite", "Invitation created", email || "Unaddressed link", grant.deviceId, clientAddress(req));
    const url = config.origin + "/invitation#" + token;
    send(res, 201, { url, emailAvailable: false });
  },
  "POST /api/invitations/:id/approve": async (req, res, params) => {
    const email = address((await jsonBody<{ email: string }>(req)).email);
    const approved = update(d => {
      const token = cookies(req)[config.sessionCookie];
      if (!d.owner || identity(token, d)?.id !== d.owner.id) throw invalid();
      const g = d.grants.find(g => g.id === params.id);
      if (!g?.pendingApproval || g.email !== email || !active(g) || !d.devices.some(x => x.id === g.deviceId)) throw invalid();
      requireStepUp(d, token);
      activate(g);
      return { owner: d.owner, deviceId: g.deviceId, label: memberLabel(d, email) };
    });
    activity(approved.owner.id, approved.owner.name, "User", "Access approved", approved.label, approved.deviceId, clientAddress(req));
    send(res, 204);
  },
  "DELETE /api/invitations/:id": async (req, res, params) => {
    const revoked = update(d => {
      if (!d.owner || identity(cookies(req)[config.sessionCookie], d)?.id !== d.owner.id) throw invalid();
      const grant = d.grants.find(g => g.id === params.id);
      if (!grant) throw new HttpError(404, "Invitation not found.");
      d.grants = d.grants.filter(g => g.id !== params.id);
      pruneSessions(d);
      prunePermissions(d);
      return { owner: d.owner, grant };
    });
    activity(revoked.owner.id, revoked.owner.name, "User", "Access revoked", revoked.grant.email || "Unaddressed link", revoked.grant.deviceId, clientAddress(req));
    send(res, 204);
  },
};
