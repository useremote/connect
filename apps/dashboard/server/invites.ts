import { activity, clientAddress, failedSignIn } from "./activity.ts";
import { randomBytes, randomInt, timingSafeEqual } from "node:crypto";
import nodemailer from "nodemailer";
import { config } from "./config.ts";
import { HttpError, cookie, cookies, jsonBody, send, text, type Routes } from "./http.ts";
import { active, hashToken, identity, load, memberSession, update, type Access, type AuthData, type Grant } from "./store.ts";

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
    const invite = d.grants.find(g => !g.email && g.digest === digest && active(g));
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
    const token = memberSession(item.email, item.invite
      ? d => { claimed = claim(d, item.invite!, item.email); }
      : undefined, ip);
    if (claimed) logClaim(claimed, item.email, ip);
    send(res, item.invite ? 200 : 204, item.invite ? { pendingApproval: true } : undefined,
      [cookie(config.sessionCookie, token, config.sessionMs / 1000)]);
  },
};

export function pruneSessions(d: AuthData) {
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

type Claimed = { owner: string; deviceId: string; pending: boolean };

/** Claims an invitation inside an update. Log the result with logClaim once the update is saved. */
function claim(d: AuthData, digest: string, email: string): Claimed {
  const g = d.grants.find(g => g.digest === digest);
  if (!d.owner || !email || d.owner.email.toLowerCase() === email || !g || !active(g) || g.accepted ||
      !d.devices.some(device => device.id === g.deviceId) || (g.email && g.email !== email)) throw invalid();
  if (g.email) {
    activate(g);
    return { owner: d.owner.id, deviceId: g.deviceId, pending: false };
  }
  if (d.grants.some(other => other.deviceId === g.deviceId && other.email === email && active(other))) throw invalid();
  g.email = email;
  g.pendingApproval = true;
  delete g.digest;
  return { owner: d.owner.id, deviceId: g.deviceId, pending: true };
}

function logClaim(c: Claimed, email: string, ip: string) {
  if (c.pending) activity(c.owner, email, "Invite", "Requested approval", email, c.deviceId, ip);
  else activity(c.owner, email, "User", "Invitation accepted", email, c.deviceId, ip);
}

export const acceptRoutes: Routes = {
  "POST /api/invitations/accept": async (req, res) => {
    const digest = hashToken(text((await jsonBody<{ token: string }>(req)).token));
    let email = "";
    const claimed = update(d => {
      const account = identity(cookies(req)[config.sessionCookie], d);
      if (!account || account.id === d.owner?.id) throw invalid();
      email = account.email;
      return claim(d, digest, account.email);
    });
    logClaim(claimed, email, clientAddress(req));
    const pending = claimed.pending;
    send(res, pending ? 200 : 204, pending ? { pendingApproval: true } : undefined);
  },
};

export const inviteRoutes: Routes = {
  "POST /api/invitations": async (req, res) => {
    const body = await jsonBody<{ email: string; deviceId: string; access: Access; hours: number; delivery: string; role: string }>(req);
    const email = body.email === undefined && body.delivery === "copy" ? "" : address(body.email);
    const { access, hours, delivery } = body;
    if (!access || !["full", "user", "view"].includes(access) || (body.role !== undefined && body.role !== "User") ||
        (delivery !== "email" && delivery !== "copy") ||
        (hours !== undefined && (!Number.isInteger(hours) || hours < 1 || hours > 8760))) throw new HttpError(400, "Choose access and enter valid hours.");
    const token = randomBytes(32).toString("base64url");
    const grant: Grant = {
      id: randomBytes(16).toString("hex"), deviceId: text(body.deviceId), email, access,
      digest: hashToken(token), inviteUntil: Date.now() + 7 * 86400_000,
      expiresAt: null, hours,
    };
    const owner = update(d => {
      if (!d.owner || identity(cookies(req)[config.sessionCookie], d)?.id !== d.owner.id) throw invalid();
      if (!d.devices.some(device => device.id === grant.deviceId)) throw new HttpError(404, "Device not found.");
      if (email && (email === d.owner.email.toLowerCase() || d.grants.some(g => g.email === email && g.deviceId === grant.deviceId && active(g)))) {
        throw new HttpError(409, "This person already has access or a pending invitation.");
      }
      pruneSessions(d);
      d.grants.push(grant);
      return d.owner;
    });
    activity(owner.id, owner.name, "Invite", "Invitation created", email || "Unaddressed link", grant.deviceId, clientAddress(req));
    const url = config.origin + "/invitation#" + token;
    if (delivery === "email") {
      try {
        await deliver(email, "Invitation to Remote", "Sign in with this email address to accept your invitation.\n\n" + url);
      } catch (error) {
        update(d => { d.grants = d.grants.filter(g => g.id !== grant.id); });
        throw error;
      }
    }
    send(res, 201, delivery === "copy" ? { url, emailAvailable: !!(process.env.REMOTE_SMTP_URL && process.env.REMOTE_MAIL_FROM) } : {});
  },
  "POST /api/invitations/:id/approve": async (req, res, params) => {
    const email = address((await jsonBody<{ email: string }>(req)).email);
    const approved = update(d => {
      if (!d.owner || identity(cookies(req)[config.sessionCookie], d)?.id !== d.owner.id) throw invalid();
      const g = d.grants.find(g => g.id === params.id);
      if (!g?.pendingApproval || g.email !== email || !active(g) || !d.devices.some(x => x.id === g.deviceId)) throw invalid();
      activate(g);
      return { owner: d.owner, deviceId: g.deviceId };
    });
    activity(approved.owner.id, approved.owner.name, "User", "Access approved", email, approved.deviceId, clientAddress(req));
    send(res, 204);
  },
  "POST /api/invitations/email": async (req, res) => {
    const body = await jsonBody<{ token: string; email: string }>(req);
    const email = address(body.email);
    const token = text(body.token);
    const digest = hashToken(token);
    update(d => {
      if (!d.owner || identity(cookies(req)[config.sessionCookie], d)?.id !== d.owner.id) throw invalid();
      const g = d.grants.find(g => g.digest === digest);
      if (!g || g.email || !active(g) || email === d.owner.email.toLowerCase() ||
          d.grants.some(x => x.email === email && x.deviceId === g.deviceId && active(x))) throw invalid();
      g.email = email;
    });
    try {
      await deliver(email, "Invitation to Remote", "Sign in with this email address to accept your invitation.\n\n" + config.origin + "/invitation#" + token);
    } catch (error) {
      update(d => {
        const g = d.grants.find(g => g.digest === digest && g.email === email);
        if (g) g.email = "";
      });
      throw error;
    }
    send(res, 204);
  },
  "DELETE /api/invitations/:id": async (req, res, params) => {
    const revoked = update(d => {
      if (!d.owner || identity(cookies(req)[config.sessionCookie], d)?.id !== d.owner.id) throw invalid();
      const grant = d.grants.find(g => g.id === params.id);
      if (!grant) throw new HttpError(404, "Invitation not found.");
      d.grants = d.grants.filter(g => g.id !== params.id);
      pruneSessions(d);
      return { owner: d.owner, grant };
    });
    activity(revoked.owner.id, revoked.owner.name, "User", "Access revoked", revoked.grant.email || "Unaddressed link", revoked.grant.deviceId, clientAddress(req));
    send(res, 204);
  },
};
