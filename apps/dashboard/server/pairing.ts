// Add device: pairing codes and the enrollment that redeems them (docs/security.md#pairing-and-device-credentials).
//
// The Owner, or an Admin while the "Admins can add devices" policy is on, asks for a code after a recent sign-in. The
// code (pairing-code.ts) carries this dashboard's origin, a one-time 128-bit secret and, when this server presents its
// own certificate on this network, its pin. Remote Host reads it from a pasted code or a remote-host://pair link,
// confirms "Pair with <host>?" and opens /api/enroll, where it proves it holds the secret without sending it.
//
// A code works once, for 10 minutes, and only while its issuer may still add devices. The secret stays in this process's
// memory and nowhere else: it is never written to disk, logs or the journal. Restarting the server withdraws every code.
import { randomBytes } from "node:crypto";
import type { Duplex } from "node:stream";
import type { IncomingMessage } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import { activity, clientAddress, failureClient, failureNetwork } from "./activity.ts";
import { config } from "./config.ts";
import { cookies, HttpError, jsonBody, send, text, type Routes } from "./http.ts";
import { encodeCode, enrollId, enrollProof, pairLink, pinnable, SECRET_BYTES } from "./pairing-code.ts";
import { PIN_PATTERN, sameMac, serverPin } from "./pairing-pin.ts";
import { deviceDefaults } from "./settings.ts";
import { active, hashToken, identity, load, memberAccount, ownerUserId, requireStepUp, roleOf, update, type AuthData, type Grant } from "./store.ts";
import { administrators, notify } from "./notifications.ts";

/** Close codes on /api/enroll, which Remote Host reads (apps/desktop/src/bridge.rs). */
export const EnrollClose = { refused: 4003, update: 4426 };

export const CODE_MS = 600_000;
const HELLO_MS = 5_000;
/** How long a host has to answer the challenge. It computes one HMAC, so this is generous. */
const REDEEM_MS = 10_000;
const WINDOW_MS = 600_000;
/** Codes waiting at once, over all issuers. Each issuer has at most one. */
const MAX_CODES = 100;
/** Remove this device automatically after: the choices Add device offers. */
export const REMOVE_AFTER = { "1h": 3_600_000, "1d": 86_400_000, "7d": 604_800_000 } as const;
export type RemoveAfter = keyof typeof REMOVE_AFTER;
const DEVICE_TYPES = ["desktop", "laptop", "server", "mini-pc", "monitor", "tv", "console", "tablet", "phone", "vm"];

type Issued = { id: string; issuer: string; digest: string; secret: Buffer; origin: string; pin?: string; until: number; removeAfter: RemoveAfter | null };
const codes = new Map<string, Issued>(); // by id
/** What became of a code, for its issuer's dialog, kept for as long as the code itself would have lasted. */
const results = new Map<string, { issuer: string; deviceId?: string; until: number }>();

/** Sliding-window counters, one per key, so one client cannot lock out another. */
class Limiter {
  private hits = new Map<string, number[]>();
  private limit: number;
  private windowMs: number;
  constructor(limit: number, windowMs = WINDOW_MS) {
    this.limit = limit;
    this.windowMs = windowMs;
  }
  blocked(key: string) {
    const now = Date.now();
    const list = (this.hits.get(key) ?? []).filter(t => t > now - this.windowMs);
    if (list.length) this.hits.set(key, list); else this.hits.delete(key);
    return list.length >= this.limit;
  }
  add(key: string) {
    this.blocked(key);
    this.hits.set(key, [...(this.hits.get(key) ?? []), Date.now()]);
  }
}
/** Wrong answers per client address (an IPv4 address or an IPv6 /64). A 128-bit secret can't be guessed; this stops noise. */
const failedRedeems = new Limiter(10);

/** Open enrollment sockets per client, per network (an IPv4 address or an IPv6 /48) and in all. Tests lower them. */
export const enrollLimits = { perAddress: 5, perNetwork: 20, total: 500 };
const enrollingBy = new Map<string, number>();

const denied = () => new HttpError(403, "You can't add devices.");
const session = (req: IncomingMessage) => cookies(req)[config.sessionCookie];

/** The Owner's policy (Settings, Server). Admins can add devices unless the Owner turned it off. */
export const adminsAddDevices = (d: AuthData) => d.policies?.adminsAddDevices !== false;

/** Whether this account may add devices now: the Owner, or an Admin with approved, current access while the policy is on. */
export function mayAddDevices(d: AuthData, accountId: string) {
  if (!d.owner || !accountId) return false;
  const role = roleOf(d, accountId);
  if (role === "Owner") return true;
  return role === "Admin" && adminsAddDevices(d) && !!memberAccount(d, accountId) &&
    d.grants.some(g => g.userId === accountId && g.accepted && active(g));
}

function sweep() {
  const now = Date.now();
  for (const [id, entry] of codes) if (entry.until <= now) codes.delete(id);
  for (const [id, entry] of results) if (entry.until <= now) results.delete(id);
}

/** Withdraws every code an account issued, such as when it can no longer add devices. */
export function withdrawCodes(accountId: string) {
  for (const [id, entry] of codes) if (entry.issuer === accountId) codes.delete(id);
}

/**
 * A new computer is given to everyone who has access to all devices (Admins always do), with the access, permissions
 * and end they already have, and the grant with no device that kept their place is replaced. Called inside the update
 * that saves the device.
 */
const personKey = (g: Grant) => g.userId ? "user " + g.userId : "link " + (g.invite ?? g.id);
export function grantAllDevices(d: AuthData, deviceId: string) {
  const groups = new Map<string, Grant>();
  for (const g of d.grants) if (g.allDevices && g.deviceId !== deviceId && !groups.has(personKey(g))) groups.set(personKey(g), g);
  for (const [key, template] of groups) {
    d.grants = d.grants.filter(g => !(g.deviceId === "" && personKey(g) === key));
    d.grants.push({ ...template, id: randomBytes(16).toString("hex"), deviceId, permissions: { ...template.permissions } });
  }
}

/** Creates the device for a redeemed code, owned by its issuer. Undefined when the issuer can no longer add devices. */
function pair(entry: Issued, ip: string, name: string, type: string) {
  const credential = randomBytes(32).toString("base64url");
  const id = randomBytes(16).toString("hex");
  const now = Date.now();
  const expiresAt = entry.removeAfter ? now + REMOVE_AFTER[entry.removeAfter] : undefined;
  let done: { journal: string; issuer: string };
  try {
    done = update(d => {
      if (!d.owner || !mayAddDevices(d, entry.issuer)) throw denied();
      d.devices.push({ id, credentialHash: hashToken(credential), name, type, settings: deviceDefaults(d.server), ownerId: entry.issuer, ...(expiresAt ? { expiresAt } : {}) });
      grantAllDevices(d, id);
      const person = identityName(d, entry.issuer);
      return { journal: d.owner.id, issuer: person };
    });
  } catch { return undefined; }
  try {
    const d = load();
    notify(administrators(d).filter(p => p !== entry.issuer), { kind: "device", deviceId: id, title: `${done.issuer} added ${name}`, body: expiresAt ? `Removed after ${removeAfterLabel(entry.removeAfter!)}` : undefined });
  } catch { /* the device is paired either way */ }
  activity(done.journal, done.issuer, "Pairing", expiresAt ? `Temporary device paired, removed after ${removeAfterLabel(entry.removeAfter!)}` : "Device paired", name, id, ip, entry.issuer);
  results.set(entry.id, { issuer: entry.issuer, deviceId: id, until: entry.until });
  return { deviceId: id, credential, ...(expiresAt ? { expiresAt } : {}) };
}

const identityName = (d: AuthData, id: string) => id === ownerUserId(d) ? d.owner!.name : memberAccount(d, id)?.name ?? "";
export const removeAfterLabel = (value: RemoveAfter) => ({ "1h": "1 hour", "1d": "1 day", "7d": "7 days" })[value];

function readRemoveAfter(raw: unknown): RemoveAfter | null {
  if (raw === undefined || raw === null || raw === "never") return null;
  if (typeof raw === "string" && raw in REMOVE_AFTER) return raw as RemoveAfter;
  throw new HttpError(400, "Choose 1 hour, 1 day, 7 days or never.");
}

/**
 * Remote Host redeeming a code. It says hello, this server sends a fresh nonce, and the host answers with
 * HMAC(secret, nonce, origin, pin). A match pairs it at once, and the reply carries this server's own HMAC, which the host
 * checks before it saves anything. Behind a man in the middle with another key, the pin in the HMAC differs, so neither
 * side's MAC matches. Each attempt costs one HMAC per waiting code, and there are at most MAX_CODES.
 */
function enroll(socket: WebSocket, ip: string) {
  const client = failureClient(ip);
  const hello = setTimeout(() => socket.terminate(), HELLO_MS);
  socket.once("message", (data, binary) => {
    clearTimeout(hello);
    let message: { op?: unknown; v?: unknown; name?: unknown; type?: unknown } | null = null;
    try { message = JSON.parse(data.toString()); } catch { /* refused below */ }
    if (binary || message?.op !== "enroll") return socket.close(EnrollClose.refused);
    // Remote Host from before pairing codes: it can't pair here, and is told why.
    if (message.v !== 2) return socket.close(EnrollClose.update, "Update Remote Host to pair with this dashboard");
    if (failedRedeems.blocked(client)) return socket.close(1013, "Try again later");
    const name = text(message.name).replace(/[\x00-\x1f\x7f-\x9f]/g, "").slice(0, 60).trim() || "Computer";
    const type = typeof message.type === "string" && DEVICE_TYPES.includes(message.type) ? message.type : "desktop";
    const nonce = randomBytes(32).toString("base64url");
    const timeout = setTimeout(() => socket.terminate(), REDEEM_MS);
    socket.once("message", (answer, isBinary) => {
      clearTimeout(timeout);
      if (failedRedeems.blocked(client)) return socket.close(1013, "Try again later");
      let reply: { op?: unknown; id?: unknown } | null = null;
      try { reply = JSON.parse(answer.toString()); } catch { /* counted below */ }
      const id = typeof reply?.id === "string" ? reply.id : "";
      sweep();
      const pin = serverPin() ?? undefined;
      const entry = !isBinary && reply?.op === "redeem" && PIN_PATTERN.test(id)
        ? [...codes.values()].find(c => (!c.pin || c.pin === pin) && sameMac(enrollId(c.secret, nonce, c.origin, c.pin), id)) : undefined;
      if (!entry) {
        failedRedeems.add(client);
        return socket.close(EnrollClose.refused, "Invalid or expired pairing code");
      }
      // One use: gone before anything else can look it up.
      codes.delete(entry.id);
      const paired = pair(entry, ip, name, type);
      if (!paired) {
        results.set(entry.id, { issuer: entry.issuer, until: entry.until });
        return socket.close(EnrollClose.refused, "This pairing code was withdrawn");
      }
      socket.send(JSON.stringify({ op: "enrolled", ...paired, serverTime: Date.now(), proof: enrollProof(entry.secret, nonce, entry.origin, entry.pin) }), () => socket.close(1000));
    });
    socket.send(JSON.stringify({ op: "challenge", nonce }));
  });
}

/**
 * Upgrades /api/enroll after the caller refused browsers. Counted on the raw socket, so a handshake ws refuses still gives
 * its place back. Returns false when the limits refuse it.
 */
export function enrollUpgrade(server: WebSocketServer, req: IncomingMessage, socket: Duplex, head: Buffer) {
  const ip = clientAddress(req);
  const client = "client " + failureClient(ip), network = "network " + failureNetwork(ip);
  // An IPv4 address is its own client and network: count it once.
  const keys = client.slice(7) === network.slice(8) ? [client] : [client, network];
  const total = enrollingBy.get("total") ?? 0;
  if ((enrollingBy.get(client) ?? 0) >= enrollLimits.perAddress || (enrollingBy.get(network) ?? 0) >= enrollLimits.perNetwork ||
      total >= enrollLimits.total || server.clients.size >= enrollLimits.total) return false;
  for (const key of [...keys, "total"]) enrollingBy.set(key, (enrollingBy.get(key) ?? 0) + 1);
  socket.once("close", () => {
    for (const key of [...keys, "total"]) {
      const left = (enrollingBy.get(key) ?? 1) - 1;
      if (left > 0) enrollingBy.set(key, left); else enrollingBy.delete(key);
    }
  });
  server.handleUpgrade(req, socket, head, ws => {
    ws.on("error", () => ws.terminate());
    enroll(ws, ip);
  });
  return true;
}

/** The signed-in account that may add devices, or 403. */
function issuer(req: IncomingMessage) {
  const d = load();
  const token = session(req);
  const who = identity(token, d);
  if (!who || !mayAddDevices(d, who.id)) throw denied();
  return { d, token, who };
}

/** A code of this account's, or 404: nobody learns whether someone else's code exists. */
function own(req: IncomingMessage, id: string | undefined) {
  const { who } = issuer(req);
  sweep();
  const entry = id ? codes.get(id) : undefined;
  return { who, entry: entry?.issuer === who.id ? entry : undefined };
}

export const pairingRoutes: Routes = {
  // The Owner's server policies. Letting Admins add devices widens who can create lasting access: a fresh proof first.
  "PUT /api/policies": async (req, res) => {
    const body = await jsonBody<{ adminsAddDevices?: unknown }>(req);
    if (typeof body.adminsAddDevices !== "boolean") throw new HttpError(400, "Invalid policy.");
    const token = session(req);
    const done = update(d => {
      const who = identity(token, d);
      if (!d.owner || !who || who.id !== ownerUserId(d)) throw new HttpError(403, "Only the Owner can change server policies.");
      const before = adminsAddDevices(d);
      if (body.adminsAddDevices && !before) requireStepUp(d, token);
      (d.policies ??= {}).adminsAddDevices = body.adminsAddDevices as boolean;
      return { journal: d.owner.id, who, changed: before !== body.adminsAddDevices };
    });
    if (done.changed) {
      if (!body.adminsAddDevices) for (const entry of codes.values()) if (entry.issuer !== ownerUserId(load())) codes.delete(entry.id);
      activity(done.journal, done.who.name, "Settings", body.adminsAddDevices ? "Admins can add devices" : "Only the Owner can add devices", "", "", clientAddress(req), done.who.id);
    }
    send(res, 204);
  },
  // A new code for Add device. It replaces this account's previous one. Pairing creates lasting access: a fresh proof first.
  "POST /api/devices/codes": async (req, res) => {
    const body = await jsonBody<{ removeAfter?: unknown }>(req);
    const { d, token, who } = issuer(req);
    requireStepUp(d, token);
    const removeAfter = readRemoveAfter(body.removeAfter);
    sweep();
    withdrawCodes(who.id);
    if (codes.size >= MAX_CODES) throw new HttpError(429, "Too many pairing codes are waiting. Try again in a few minutes.");
    // A pin only for an origin Remote Host may pin; any other needs a certificate Windows trusts.
    const pin = pinnable(config.origin) ? serverPin() ?? undefined : undefined;
    const secret = randomBytes(SECRET_BYTES);
    const id = randomBytes(16).toString("hex");
    const code = encodeCode({ origin: config.origin, secret, pin });
    codes.set(id, { id, issuer: who.id, digest: hashToken(secret.toString("base64url")), secret, origin: config.origin, pin, until: Date.now() + CODE_MS, removeAfter });
    activity(d.owner!.id, who.name, "Pairing", "Pairing code created", "", "", clientAddress(req), who.id);
    send(res, 201, { id, code, link: pairLink(code), expiresIn: CODE_MS / 1000, removeAfter: removeAfter ?? "never", pinned: !!pin });
  },
  "GET /api/devices/codes/:id": async (req, res, params) => {
    const { who, entry } = own(req, params.id);
    if (entry) return send(res, 200, { status: "waiting", expiresIn: Math.ceil((entry.until - Date.now()) / 1000) });
    const result = results.get(params.id!);
    if (result?.issuer === who.id) return send(res, 200, result.deviceId ? { status: "added", deviceId: result.deviceId } : { status: "failed" });
    send(res, 200, { status: "expired" });
  },
  // Remove this device automatically after: may change while the code waits. It applies when the code is used.
  "PATCH /api/devices/codes/:id": async (req, res, params) => {
    const body = await jsonBody<{ removeAfter?: unknown }>(req);
    const { entry } = own(req, params.id);
    if (!entry) throw new HttpError(404, "This pairing code has expired or was used.");
    entry.removeAfter = readRemoveAfter(body.removeAfter);
    send(res, 204);
  },
  "DELETE /api/devices/codes/:id": async (req, res, params) => {
    const { entry } = own(req, params.id);
    if (entry) codes.delete(entry.id);
    send(res, 204);
  },
};

/** Test hooks: whether a secret's digest is all this process would show of it. */
export const waitingCodes = () => [...codes.values()].map(c => ({ id: c.id, issuer: c.issuer, digest: c.digest, until: c.until }));
