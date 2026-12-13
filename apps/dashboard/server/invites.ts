import { randomBytes, randomInt } from "node:crypto";
import nodemailer from "nodemailer";
import { config } from "./config.ts";
import { HttpError, cookie, cookies, jsonBody, send, text, type Routes } from "./http.ts";
import { active, hashToken, identity, load, memberSession, update, type Access, type AuthData, type Grant } from "./store.ts";

function address(value: unknown) {
  const email = text(value).toLowerCase();
  if (email.length > 254 || !/^[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}$/i.test(email)) throw new HttpError(400, "Enter one email address.");
  return email;
}

async function deliver(to: string, subject: string, body: string) {
  const smtp = process.env.REMOTE_SMTP_URL;
  const from = process.env.REMOTE_MAIL_FROM;
  if (!smtp || !from) throw new HttpError(503, "Configure Remote email delivery first.");
  try {
    await nodemailer.createTransport(smtp).sendMail({ to: { address: to, name: "" }, from, subject, text: body });
  } catch {
    throw new HttpError(503, "Remote could not send the email.");
  }
}

const challenges = new Map<string, { email: string; digest: string; until: number; attempts: number }>();
const sent = new Map<string, number>();
const invalid = () => new HttpError(403, "That code or invitation is invalid or expired.");

// Email ownership is proved independently of possession of the invitation URL.
export const loginRoutes: Routes = {
  "POST /api/member/code": async (req, res) => {
    const email = address((await jsonBody<{ email: string }>(req)).email);
    const id = randomBytes(32).toString("base64url");
    const now = Date.now();
    for (const [key, item] of challenges) if (item.until <= now) challenges.delete(key);
    for (const [key, until] of sent) if (until <= now) sent.delete(key);
    if (!sent.has(email) && load().grants.some(g => g.email === email && active(g))) {
      for (const [key, previous] of challenges) if (previous.email === email) challenges.delete(key);
      sent.set(email, now + 60_000);
      const code = String(randomInt(100_000_000)).padStart(8, "0");
      challenges.set(id, { email, digest: hashToken(code), until: now + 300_000, attempts: 5 });
      try {
        await deliver(email, "Sign in to Remote", "Your Remote sign-in code is " + code + ". It expires in five minutes.");
      } catch (error) {
        challenges.delete(id);
        sent.delete(email);
        throw error;
      }
    }
    send(res, 200, { id });
  },
  "POST /api/member/sign-in": async (req, res) => {
    const body = await jsonBody<{ id: string; code: string }>(req);
    const id = text(body.id);
    const item = challenges.get(id);
    if (!item || item.until <= Date.now()) throw invalid();
    if (--item.attempts <= 0) challenges.delete(id);
    if (hashToken(text(body.code)) !== item.digest) throw invalid();
    challenges.delete(id);
    const token = memberSession(item.email);
    send(res, 204, undefined, [cookie(config.sessionCookie, token, config.sessionMs / 1000)]);
  },
};

export function pruneSessions(d: AuthData) {
  for (const [id, s] of Object.entries(d.sessions)) {
    if (s.member && !d.grants.some(g => g.email === s.member && active(g))) delete d.sessions[id];
  }
}

export const acceptRoutes: Routes = {
  "POST /api/invitations/accept": async (req, res) => {
    const digest = hashToken(text((await jsonBody<{ token: string }>(req)).token));
    update(d => {
      const account = identity(cookies(req)[config.sessionCookie], d);
      const grant = d.grants.find(g => g.digest === digest);
      if (!account || account.id === d.owner?.id || !grant || grant.email !== account.email ||
          grant.accepted || !active(grant) || !d.devices.some(device => device.id === grant.deviceId)) throw invalid();
      grant.accepted = true;
      delete grant.digest;
    });
    send(res, 204);
  },
};

export const inviteRoutes: Routes = {
  "POST /api/invitations": async (req, res) => {
    const body = await jsonBody<{ email: string; deviceId: string; access: Access; hours: number; delivery: string; role: string }>(req);
    const email = address(body.email);
    const { access, hours, delivery } = body;
    if (!access || !["full", "user", "view"].includes(access) || (body.role !== undefined && body.role !== "User") ||
        (delivery !== "email" && delivery !== "copy") ||
        (hours !== undefined && (!Number.isInteger(hours) || hours < 1 || hours > 8760))) throw new HttpError(400, "Choose access and enter valid hours.");
    const token = randomBytes(32).toString("base64url");
    const grant: Grant = {
      id: randomBytes(16).toString("hex"), deviceId: text(body.deviceId), email, access,
      digest: hashToken(token), inviteUntil: Date.now() + 7 * 86400_000,
      expiresAt: hours ? Date.now() + hours * 3600_000 : null,
    };
    update(d => {
      if (!d.owner || identity(cookies(req)[config.sessionCookie], d)?.id !== d.owner.id) throw invalid();
      if (!d.devices.some(device => device.id === grant.deviceId)) throw new HttpError(404, "Device not found.");
      if (email === d.owner?.email.toLowerCase() || d.grants.some(g => g.email === email && g.deviceId === grant.deviceId && active(g))) {
        throw new HttpError(409, "This person already has access or a pending invitation.");
      }
      pruneSessions(d);
      d.grants.push(grant);
    });
    const url = config.origin + "/invitation#" + token;
    if (delivery === "email") {
      try {
        await deliver(email, "Invitation to Remote", "Sign in with this email address to accept your invitation.\n\n" + url);
      } catch (error) {
        update(d => { d.grants = d.grants.filter(g => g.id !== grant.id); });
        throw error;
      }
    }
    send(res, 201, delivery === "copy" ? { url } : {});
  },
  "DELETE /api/invitations/:id": async (_req, res, params) => {
    update(d => {
      if (!d.grants.some(g => g.id === params.id)) throw new HttpError(404, "Invitation not found.");
      d.grants = d.grants.filter(g => g.id !== params.id);
      pruneSessions(d);
    });
    send(res, 204);
  },
};
