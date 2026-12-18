import { randomBytes } from "node:crypto";
import type { WebSocket } from "ws";
import { activity, clientAddress, failureClient, failureNetwork } from "./activity.ts";
import { config } from "./config.ts";
import { cookies, HttpError, jsonBody, send, type Routes } from "./http.ts";
import { enrollId, enrollProof, PIN_PATTERN, sameMac, serverPin } from "./pairing-pin.ts";
import { deviceDefaults } from "./settings.ts";
import {
  active, hashToken, identity, load, memberAccount, ownerUserId, pendingApproval, roleOf,
  type AuthData, type PairedDevice,
} from "./store.ts";

type Mode = "view" | "user";
export type SupportDevice = PairedDevice & {
  kind: "support"; helper: string; expiresAt: number; mode: Mode;
  helperName: string; journal: string; invitationId: string; claimUntil: number;
  socket?: WebSocket;
  onEnd?: () => void;
};
type Invitation = {
  id: string; helper: string; journal: string; mode: Mode; minutes: number;
  expiresAt: number; codeDigest: string; tokenDigest: string; code?: string;
};
const invitations = new Map<string, Invitation>();
const devices = new Map<string, SupportDevice>();
const failures = new Map<string, number[]>();
let nextFailureSweep = 0;
const inviteMs = 600_000;
export const consentMs = 60_000;

export function hasSupport() {
  return invitations.size > 0 || devices.size > 0;
}

export function mayHelp(d: AuthData, id: string) {
  const role = roleOf(d, id);
  if (role === "Owner") return !!d.owner;
  const member = memberAccount(d, id);
  return !!member && (role === "Admin" || member.helpOthers === true) &&
    d.grants.some(grant => grant.userId === id && grant.accepted && !grant.pendingApproval && active(grant));
}

function helperAvailable(d: AuthData, row: { helper: string; journal: string }) {
  return d.owner?.id === row.journal && d.server.native_host_enabled !== false && mayHelp(d, row.helper);
}

export function supportDevice(id: string) {
  const row = devices.get(id);
  return row && row.expiresAt > Date.now() ? row : undefined;
}

export function visibleSupport(d: AuthData, id: string, row: SupportDevice) {
  return helperAvailable(d, row) && (id === row.helper || id === ownerUserId(d));
}

export function supportAccess(d: AuthData, token: string | undefined, id: string) {
  const row = supportDevice(id), actor = identity(token, d);
  if (row?.socket && actor?.id === row.helper && !pendingApproval(d, token) && helperAvailable(d, row))
    return row.mode;
}

export function supportDevices(d: AuthData, id: string) {
  return [...devices.values()].filter(row => supportDevice(row.id) && visibleSupport(d, id, row));
}

export function supportAudit(row: SupportDevice, event: string, ip = "") {
  activity(row.journal, row.helperName, "Security", "Support " + event, row.name, row.id, ip, row.helper);
}

export function endSupport(row: SupportDevice, event = "ended", by?: { name: string; ip: string }) {
  if (!devices.delete(row.id)) return;
  // Removing the credential first makes any pending stream or new upgrade fail authorization.
  row.onEnd?.();
  row.socket?.close(4401, "Support ended");
  if (by) activity(row.journal, by.name, "Security", "Support " + event, row.name, row.id, by.ip, row.helper);
  else supportAudit(row, event);
}

export function sweepSupport(d: AuthData, now = Date.now()) {
  for (const row of invitations.values()) {
    if (row.expiresAt <= now || !helperAvailable(d, row)) {
      invitations.delete(row.id);
      activity(row.journal, "", "Security", row.expiresAt <= now ? "Support invitation expired" : "Support invitation ended", "", "", "", row.helper);
    }
  }
  for (const row of devices.values()) {
    if (row.expiresAt <= now) endSupport(row, "expired");
    else if (!row.socket && row.claimUntil <= now) {
      supportAudit(row, "denied");
      endSupport(row);
    } else if (!helperAvailable(d, row)) endSupport(row);
  }
}

function activeInvitations(d: AuthData) {
  return [...invitations.values()].filter(row => row.expiresAt > Date.now() && helperAvailable(d, row));
}

export function supportPreview(token: string) {
  if (!PIN_PATTERN.test(token)) return;
  const d = load();
  const row = activeInvitations(d).find(row => row.tokenDigest === hashToken(token));
  if (!row) return;
  const helper = row.helper === ownerUserId(d) ? d.owner : memberAccount(d, row.helper);
  if (!helper) return;
  const query = new URLSearchParams({ o: config.origin, c: token });
  const pin = serverPin();
  if (pin) query.set("p", pin);
  return { helper: helper.name, link: "remote-host://help?" + query };
}

type CodeTools = { newCode: () => string; setupCode: (origin: string, code: string) => string; normalizeCode: (raw: unknown) => string };

export function supportRoutes({ newCode, setupCode }: CodeTools): Routes {
  return {
    "POST /api/support": async (req, res) => {
      const body = await jsonBody<{ access: unknown; minutes: unknown }>(req);
      const d = load(), actor = identity(cookies(req)[config.sessionCookie], d);
      if (!actor || !d.owner || !mayHelp(d, actor.id) || d.server.native_host_enabled === false) throw new HttpError(403, "You don't have permission to help others.");
      const access = body.access, minutes = body.minutes ?? 60;
      if ((access !== "view" && access !== "user") || typeof minutes !== "number" || ![30, 60, 240, 480].includes(minutes))
        throw new HttpError(400, "Choose access and a duration.");
      sweepSupport(d);
      if (invitations.size >= 500 || devices.size >= 500 ||
          [...invitations.values(), ...devices.values()].filter(row => row.helper === actor.id).length >= 5)
        throw new HttpError(429, "End an existing invitation or support session first.");
      let code: string, codeDigest: string;
      do {
        code = newCode();
        codeDigest = hashToken(code);
      } while ([...invitations.values()].some(row => row.codeDigest === codeDigest));
      const token = randomBytes(32).toString("base64url");
      const id = randomBytes(16).toString("hex"), expiresAt = Date.now() + inviteMs;
      invitations.set(id, { id, helper: actor.id, journal: d.owner.id, mode: access, minutes, expiresAt,
        codeDigest, tokenDigest: hashToken(token), code: serverPin() ? code : undefined });
      activity(d.owner.id, actor.name, "Security", "Support created", "", "", clientAddress(req), actor.id);
      send(res, 201, { id, code: setupCode(config.origin, code), link: config.origin + "/help/" + token, expiresAt });
    },
    "GET /api/support": async (req, res) => {
      const d = load(), actor = identity(cookies(req)[config.sessionCookie], d);
      if (!d.owner || !actor || actor.id !== ownerUserId(d)) throw new HttpError(403, "Only the Owner can list support invitations.");
      send(res, 200, activeInvitations(d).map(invite => ({
        id: invite.id, helper: invite.helper === actor.id ? actor.name : memberAccount(d, invite.helper)?.name,
        access: invite.mode, expiresAt: invite.expiresAt,
      })));
    },
    "GET /api/support/:id": async (req, res, params) => {
      const d = load(), actor = identity(cookies(req)[config.sessionCookie], d);
      const invite = invitations.get(params.id!);
      const row = [...devices.values()].find(row => row.invitationId === params.id);
      if (actor && row && supportDevice(row.id) && visibleSupport(d, actor.id, row)) {
        return send(res, 200, { status: row.socket ? "ready" : "waiting", deviceId: row.socket ? row.id : undefined });
      }
      if (actor && invite && (invite.helper === actor.id || actor.id === ownerUserId(d)) && helperAvailable(d, invite) && invite.expiresAt > Date.now())
        return send(res, 200, { status: "waiting" });
      send(res, 200, { status: "ended" });
    },
    "DELETE /api/support/:id": async (req, res, params) => {
      const d = load(), actor = identity(cookies(req)[config.sessionCookie], d);
      const invite = invitations.get(params.id!);
      const row = devices.get(params.id!) ?? [...devices.values()].find(row => row.invitationId === params.id);
      if (actor && invite && d.owner?.id === invite.journal && (invite.helper === actor.id || actor.id === ownerUserId(d))) {
        invitations.delete(invite.id);
        const helper = invite.helper === ownerUserId(d) ? d.owner?.name : memberAccount(d, invite.helper)?.name;
        activity(invite.journal, actor.name, "Security", "Support invitation cancelled", helper ?? "", invite.id, clientAddress(req), invite.helper);
      } else if (actor && row && visibleSupport(d, actor.id, row)) endSupport(row, "ended", { name: actor.name, ip: clientAddress(req) });
      else throw new HttpError(404, "Support session ended.");
      send(res, 204);
    },
  };
}

export function redeemSupport(socket: WebSocket, ip: string, raw: unknown, pinned: boolean, normalizeCode: CodeTools["normalizeCode"]) {
  const keys = [["address:" + failureClient(ip), 10], ["network:" + failureNetwork(ip), 30]] as const;
  const blocked = () => keys.some(([key, limit]) => (failures.get(key) ?? []).filter(at => at > Date.now() - inviteMs).length >= limit);
  const now = Date.now();
  if (now >= nextFailureSweep) {
    for (const [key, times] of failures) if (times.at(-1)! <= now - inviteMs) failures.delete(key);
    nextFailureSweep = now + 60_000;
  }
  const fail = () => {
    for (const [key] of keys) failures.set(key, [...(failures.get(key) ?? []).filter(at => at > Date.now() - inviteMs), Date.now()]);
    socket.close(4003, "Invalid or expired support code");
  };
  if (blocked()) return socket.close(1013, "Try again later");
  const redeem = (d: AuthData, invitation: Invitation | undefined, proof?: string) => {
    if (!invitation || !d.owner || devices.size >= 500) return fail();
    const helper = invitation.helper === ownerUserId(d) ? d.owner : memberAccount(d, invitation.helper);
    if (!helper) return fail();
    invitations.delete(invitation.id);
    const credential = randomBytes(32).toString("base64url"), id = randomBytes(16).toString("hex");
    const row: SupportDevice = {
      id, kind: "support", type: "desktop", name: "Support session", settings: deviceDefaults(d.server),
      credentialHash: hashToken(credential), expiresAt: Date.now() + invitation.minutes * 60_000, mode: invitation.mode,
      helper: invitation.helper, helperName: helper.name, journal: invitation.journal, invitationId: invitation.id,
      claimUntil: Date.now() + consentMs + 15_000,
    };
    devices.set(id, row);
    supportAudit(row, "redeemed", ip);
    socket.send(JSON.stringify({ op: "enrolled", deviceId: id, credential, helper: helper.name,
      access: row.mode, expiresAt: row.expiresAt, serverTime: Date.now(), proof }), () => socket.close(1000));
  };
  if (!pinned) {
    const code = typeof raw === "string" && PIN_PATTERN.test(raw) ? raw : normalizeCode(raw);
    if (!code) return fail();
    const digest = hashToken(code), d = load();
    return redeem(d, activeInvitations(d).find(row => row.codeDigest === digest || row.tokenDigest === digest));
  }
  const pin = serverPin();
  if (!pin || raw !== undefined) return fail();
  const nonce = randomBytes(32).toString("base64url");
  const timer = setTimeout(() => socket.terminate(), 10_000).unref();
  socket.once("close", () => clearTimeout(timer));
  socket.once("message", (data, binary) => {
    clearTimeout(timer);
    if (blocked()) return socket.close(1013, "Try again later");
    let reply;
    try { reply = JSON.parse(data.toString()); } catch { return fail(); }
    if (binary || reply?.op !== "redeem" || typeof reply.id !== "string" || !PIN_PATTERN.test(reply.id) || serverPin() !== pin)
      return fail();
    const d = load();
    const row = activeInvitations(d).find(row => row.code && sameMac(enrollId(row.code, nonce, pin), reply.id));
    redeem(d, row, row?.code && enrollProof(row.code, nonce, pin));
  });
  socket.send(JSON.stringify({ op: "challenge", nonce }));
}
