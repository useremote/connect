import { randomBytes, randomInt, timingSafeEqual } from "node:crypto";
import type { IncomingMessage, Server } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import { allowedInput, streamConfig } from "@remote/engine-client";
import { config } from "./config.ts";
import { checkSameOrigin, cookies, HttpError, jsonBody, send, text, type Routes } from "./http.ts";
import { active, hashToken, identity, load, update, type Access, type AuthData } from "./store.ts";
import { checkedSettings, deviceDefaults, publicDefaults, viewerSettings } from "./settings.ts";
import { pruneSessions } from "./invites.ts";

// Close codes a viewer acts on. Only "host offline" is worth reconnecting after.
export const Close = {
  ended: 4001, // stopped, revoked, expired or idle
  denied: 4003,
  busy: 4009,
  hostOffline: 4012,
  // To the host app.
  replaced: 4000,
  removed: 4401, // credential revoked: forget it
  codeExpired: 4408,
} as const;

type Viewer = { socket: WebSocket; token: string; deviceId: string; access: Access; id: string; started: number; lastInput: number; until: number };
type Host = { socket: WebSocket; viewer?: Viewer };
type Enrollment = { socket: WebSocket; name: string; type: string; until: number; ip: string };

const hosts = new Map<string, Host>(); // by device id
const enrollments = new Map<string, Enrollment>(); // by code digest
const denied = () => new HttpError(403, "You don't have access to this device.");
const session = (req: IncomingMessage) => cookies(req)[config.sessionCookie];
const DEVICE_TYPES = ["desktop", "laptop", "server", "mini-pc", "monitor", "tv", "console", "tablet", "phone", "vm"];
const CODE_ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"; // Crockford base32: no I, L, O or U
const CODE_LENGTH = 10; // 50 bits
const CODE_MS = 600_000;
const WINDOW_MS = 600_000;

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
const failedBySession = new Limiter(10);
const failedByAddress = new Limiter(30);
const codesByAddress = new Limiter(20);
const MAX_ENROLLING_PER_ADDRESS = 5;
const MAX_ENROLLING = 500;
const enrollingByAddress = new Map<string, number>();

/** The peer address. Behind a reverse proxy set REMOTE_TRUST_PROXY=1 to use the last X-Forwarded-For hop. */
export function clientAddress(req: IncomingMessage) {
  const forwarded = req.headers["x-forwarded-for"];
  if (process.env.REMOTE_TRUST_PROXY === "1" && typeof forwarded === "string") {
    const last = forwarded.split(",").at(-1)?.trim();
    if (last) return last;
  }
  return req.socket.remoteAddress ?? "unknown";
}

export function normalizeCode(raw: unknown) {
  const code = text(raw).toUpperCase().replace(/[\s-]/g, "").replace(/[IL]/g, "1").replace(/O/g, "0");
  return new RegExp(`^[${CODE_ALPHABET}]{${CODE_LENGTH}}$`).test(code) ? code : "";
}

function newCode() {
  let code = "";
  for (let i = 0; i < CODE_LENGTH; i++) code += CODE_ALPHABET[randomInt(CODE_ALPHABET.length)];
  return code;
}

export function accessFor(d: AuthData, token: string | undefined, deviceId: string): Access | undefined {
  const person = identity(token, d);
  if (!person || !d.devices.some(device => device.id === deviceId)) return;
  if (person.id === d.owner?.id) return "full";
  return d.grants.find(g => g.accepted && g.deviceId === deviceId && g.email === person.email && active(g))?.access;
}

function stop(host: Host, code: number = Close.ended) {
  const viewer = host.viewer;
  if (!viewer) return;
  delete host.viewer;
  viewer.socket.close(code, code === Close.hostOffline ? "Host offline" : "Session ended");
  if (host.socket.readyState === WebSocket.OPEN) host.socket.send(JSON.stringify({ op: "stop", id: viewer.id }));
}

// Runs synchronously after every request that can change access (see app.ts) and on a timer
// that covers wall-clock expiry, idle limits and edits by the reset CLI. Input never reads the file.
export function revalidate() {
  if (!hosts.size) return;
  try {
    const d = load();
    const idle = Number(d.server.session_idle_timeout_minutes ?? 30) * 60000;
    for (const [deviceId, host] of hosts) {
      const device = d.devices.find(dev => dev.id === deviceId);
      if (!device?.credentialHash) {
        stop(host);
        // Without an owner the account file is missing or new: that says nothing about this device, so the
        // host is told to retry, not to forget its credential.
        if (d.owner) host.socket.close(Close.removed, "Device removed");
        else host.socket.close(1012, "Dashboard has no account");
        continue;
      }
      const v = host.viewer;
      if (v && (d.server.native_host_enabled === false || Date.now() >= v.until ||
          (idle > 0 && v.access !== "view" && Date.now() - v.lastInput >= idle) ||
          v.access !== accessFor(d, v.token, v.deviceId))) stop(host);
    }
  } catch {
    for (const host of hosts.values()) stop(host);
  }
}

/** A host app waiting for its code to be entered in the dashboard. */
function enroll(socket: WebSocket, ip: string) {
  const timeout = setTimeout(() => socket.terminate(), 10_000);
  socket.once("message", (data, binary) => {
    clearTimeout(timeout);
    let hello: { op?: unknown; name?: unknown; type?: unknown };
    try { hello = JSON.parse(data.toString()); } catch { return socket.close(Close.denied); }
    if (binary || hello?.op !== "enroll") return socket.close(Close.denied);
    if (codesByAddress.blocked(ip) || enrollments.size >= MAX_ENROLLING) return socket.close(1013, "Try again later");
    codesByAddress.add(ip);
    const name = text(hello.name).slice(0, 60) || "Computer";
    const type = typeof hello.type === "string" && DEVICE_TYPES.includes(hello.type) ? hello.type : "desktop";
    let code: string, digest: string;
    do { code = newCode(); digest = hashToken(code); } while (enrollments.has(digest));
    const entry: Enrollment = { socket, name, type, until: Date.now() + CODE_MS, ip };
    enrollments.set(digest, entry);
    const expiry = setTimeout(() => socket.close(Close.codeExpired, "Code expired"), CODE_MS);
    socket.once("close", () => {
      clearTimeout(expiry);
      if (enrollments.get(digest) === entry) enrollments.delete(digest);
    });
    socket.on("message", () => socket.close(Close.denied));
    socket.send(JSON.stringify({ op: "code", code: code.slice(0, 5) + "-" + code.slice(5), expiresIn: CODE_MS / 1000 }));
  });
}

function register(socket: WebSocket, deviceId: string) {
  const previous = hosts.get(deviceId);
  if (previous) {
    stop(previous, Close.hostOffline);
    previous.socket.close(Close.replaced, "Replaced by a new connection");
  }
  const host: Host = { socket };
  hosts.set(deviceId, host);
  socket.send(JSON.stringify({ op: "paired" }));
  socket.on("close", () => {
    stop(host, Close.hostOffline);
    if (hosts.get(deviceId) === host) hosts.delete(deviceId);
  });
  socket.on("message", (data, binary) => {
    if (binary && Buffer.isBuffer(data)) {
      const viewer = host.viewer;
      if (!viewer || data.length < 18 || data.subarray(0, 16).toString("hex") !== viewer.id) return;
      if (Date.now() >= viewer.until) return stop(host);
      if (viewer.socket.bufferedAmount > 8_388_608) return stop(host);
      if (viewer.socket.readyState === WebSocket.OPEN) viewer.socket.send(data.subarray(16));
      return;
    }
    if (binary || !Buffer.isBuffer(data) || data.length > 256) return socket.close(Close.denied);
    const message = data.toString();
    if (message.startsWith("ended ")) {
      if (message.slice(6) === host.viewer?.id) stop(host);
      return;
    }
    socket.close(Close.denied);
  });
}

function attach(socket: WebSocket, token: string, deviceId: string) {
  const timeout = setTimeout(() => socket.terminate(), 10_000);
  socket.once("close", () => clearTimeout(timeout));
  socket.once("message", (data, binary) => {
    clearTimeout(timeout);
    const d = load();
    const device = d.devices.find(x => x.id === deviceId);
    const access = accessFor(d, token, deviceId);
    if (!access || !device || binary || d.server.native_host_enabled === false) return socket.close(Close.denied);
    const host = hosts.get(deviceId);
    if (!host || host.socket.readyState !== WebSocket.OPEN) return socket.close(Close.hostOffline, "Host offline");
    if (host.viewer) return socket.close(Close.busy, "Someone else is streaming this device");
    let prefs;
    try { prefs = JSON.parse(data.toString()); } catch { return socket.close(Close.denied); }
    if (!prefs || typeof prefs !== "object" || Array.isArray(prefs)) return socket.close(Close.denied);
    const id = randomBytes(16).toString("hex");
    const account = d.sessions[hashToken(token)]!;
    const grant = d.grants.find(g => g.deviceId === deviceId && g.email === account.member && g.accepted && active(g));
    const until = Math.min(account.expiresAt, grant?.expiresAt ?? Infinity);
    const viewer: Viewer = { id, socket, deviceId, token, access, started: Date.now(), lastInput: Date.now(), until };
    let codec: string, options: string;
    try {
      ({ codec, config: options } = streamConfig(d.server, device.settings, viewerSettings(prefs), access));
    } catch {
      return socket.close(Close.denied);
    }
    host.viewer = viewer;
    socket.send(JSON.stringify({ codec, access }));
    host.socket.send(JSON.stringify({ op: "start", id, access, options }));
    socket.on("close", () => { if (host.viewer === viewer) stop(host); });
    socket.on("message", (input, isBinary) => {
      // revalidate() removes the viewer the moment access changes, so input needs no file read.
      if (host.viewer !== viewer) return;
      const line = input.toString();
      if (isBinary || line.length > 64 || !allowedInput(access, line) || Date.now() >= viewer.until ||
          host.socket.bufferedAmount > 65536) return stop(host);
      viewer.lastInput = Date.now();
      host.socket.send(JSON.stringify({ op: "input", id, line }));
    });
  });
}

/** Ping every socket so dead connections close and both ends can reconnect. */
// Sockets from handleUpgrade never emit "connection", so each one is first seen here: it gets its pong
// listener and one interval to answer. Only a socket that missed a ping is closed.
const HEARTBEAT_MS = Number(process.env.REMOTE_TEST_HEARTBEAT_MS) || 15_000;
function heartbeat(...servers: WebSocketServer[]) {
  const seen = new WeakSet<WebSocket>();
  const alive = new WeakSet<WebSocket>();
  return setInterval(() => {
    for (const server of servers) for (const ws of server.clients) {
      if (!seen.has(ws)) {
        seen.add(ws);
        ws.on("pong", () => alive.add(ws));
      } else if (!alive.has(ws)) {
        ws.terminate();
        continue;
      }
      alive.delete(ws);
      ws.ping();
    }
  }, HEARTBEAT_MS).unref();
}

function credentialMatches(stored: string | undefined, presented: string) {
  if (!stored) return false;
  const a = Buffer.from(stored), b = Buffer.from(hashToken(presented));
  return a.length === b.length && timingSafeEqual(a, b);
}

export function mountEngine(server: Server) {
  const desktop = new WebSocketServer({ noServer: true, maxPayload: 17 * 1024 * 1024 });
  const enrolling = new WebSocketServer({ noServer: true, maxPayload: 1024 });
  const viewers = new WebSocketServer({ noServer: true, maxPayload: 16384 });
  const timer = setInterval(revalidate, 250).unref();
  const pings = heartbeat(desktop, enrolling, viewers);
  server.on("close", () => {
    clearInterval(timer);
    clearInterval(pings);
    for (const socket of [...desktop.clients, ...enrolling.clients, ...viewers.clients]) socket.terminate();
  });
  server.on("upgrade", (req, socket, head) => {
    // Node removes its own error listener before "upgrade": without one, a reset socket would crash the server.
    socket.on("error", () => socket.destroy());
    const reject = (status = "403 Forbidden", headers = "") => {
      socket.end(`HTTP/1.1 ${status}\r\n${headers}Connection: close\r\n\r\n`, () => socket.destroy());
      setTimeout(() => socket.destroy(), 1000).unref();
    };
    try {
      const url = req.url ?? "";
      // Host apps are not browsers: refuse anything a web page could open.
      if (url === "/api/enroll" || url === "/api/host") {
        if (req.headers.origin || req.headers.cookie) return reject();
      }
      if (url === "/api/enroll") {
        const ip = clientAddress(req);
        if ((enrollingByAddress.get(ip) ?? 0) >= MAX_ENROLLING_PER_ADDRESS || enrolling.clients.size >= MAX_ENROLLING) return reject("429 Too Many Requests");
        enrollingByAddress.set(ip, (enrollingByAddress.get(ip) ?? 0) + 1);
        // Counted on the raw socket, so a handshake ws refuses still gives its place back.
        socket.once("close", () => {
          const left = (enrollingByAddress.get(ip) ?? 1) - 1;
          if (left > 0) enrollingByAddress.set(ip, left); else enrollingByAddress.delete(ip);
        });
        enrolling.handleUpgrade(req, socket, head, ws => {
          ws.on("error", () => ws.terminate());
          enroll(ws, ip);
        });
        return;
      }
      if (url === "/api/host") {
        const deviceId = req.headers["x-remote-device"];
        const auth = req.headers.authorization ?? "";
        const credential = auth.startsWith("Bearer ") ? auth.slice(7) : "";
        if (typeof deviceId !== "string" || !/^[a-f0-9]{32}$/.test(deviceId) || !/^[A-Za-z0-9_-]{43}$/.test(credential)) return reject("401 Unauthorized");
        const d = load();
        const device = d.devices.find(x => x.id === deviceId);
        // Only this answer makes a host app forget its credential. An account file without an owner (wrong path,
        // fresh install) says nothing about the device, so hosts keep their credential and retry.
        if (!device || !credentialMatches(device.credentialHash, credential))
          return reject("401 Unauthorized", d.owner ? "X-Remote-Credential: revoked\r\n" : "");
        desktop.handleUpgrade(req, socket, head, ws => {
          ws.on("error", () => ws.terminate());
          register(ws, deviceId);
        });
        return;
      }
      const id = /^\/api\/stream\/([a-f0-9]{32})$/.exec(url)?.[1];
      checkSameOrigin(req);
      const token = session(req);
      if (!id || !token || !accessFor(load(), token, id)) return reject();
      viewers.handleUpgrade(req, socket, head, ws => {
        ws.on("error", () => ws.terminate());
        attach(ws, token, id);
      });
    } catch (error) {
      // A refusal stays one; anything unexpected (a locked account file) is a fault, not a verdict on the client.
      reject(error instanceof HttpError && error.status < 500 ? "403 Forbidden" : "503 Service Unavailable");
    }
  });
}

function label(value: unknown) {
  const name = text(value);
  if (!name || name.length > 60) throw new HttpError(400, "Enter a device name of up to 60 characters.");
  return name;
}

export const deviceRoutes: Routes = {
  "GET /api/dashboard": async (req, res) => {
    const d = load();
    const token = session(req);
    const owner = identity(token, d)?.id === d.owner?.id;
    const devices = d.devices.filter(dev => accessFor(d, token, dev.id)).map(({ fingerprint: _f, credentialHash, ...dev }) => ({
      ...dev, settings: accessFor(d, token, dev.id) === "full" ? dev.settings : {}, access: accessFor(d, token, dev.id),
      status: hosts.has(dev.id) ? "online" : "offline", needsPairing: !credentialHash,
      os: "Windows", host: "Remote Engine", pinned: false, address: "", lastUsed: "", path: "Relayed", details: [], activity: [],
    }));
    const users = owner ? d.grants.map(g => ({
      id: g.id, email: g.email, initials: g.email[0]!.toUpperCase(), name: d.devices.find(device => device.id === g.deviceId)?.name ?? g.email, access: g.access, deviceId: g.deviceId,
      role: g.expiresAt ? "Temporary User" : "User", expires: g.expiresAt ? new Date(g.expiresAt).toLocaleString() : undefined,
      methods: "Email", lastActive: !active(g) ? "Expired" : g.accepted ? "Accepted" : "Pending",
    })) : [];
    const sessions = [...hosts.values()].flatMap(h => {
      const v = h.viewer;
      if (!v || (!owner && token !== v.token)) return [];
      const person = identity(v.token, d);
      if (!person) return [];
      return [{ id: v.id, userId: person.id, deviceId: v.deviceId, user: person.name, initials: person.name[0],
        role: person.id === d.owner?.id ? "Admin" : "User", client: "Browser", ip: "", minutes: Math.floor((Date.now() - v.started) / 60000),
        since: new Date(v.started).toISOString(), latency: 0 }];
    });
    send(res, 200, { devices, users, sessions, server: owner ? d.server : publicDefaults(d.server) });
  },
  // The pairing code is the only input. It is single use, expires, and is limited per session and address.
  "POST /api/devices": async (req, res) => {
    const body = await jsonBody<{ pairingCode: string; name?: string }>(req);
    const token = session(req) ?? "";
    const sessionKey = hashToken(token), ip = clientAddress(req);
    if (failedBySession.blocked(sessionKey) || failedByAddress.blocked(ip)) throw new HttpError(429, "Too many attempts. Wait ten minutes.");
    const code = normalizeCode(body.pairingCode);
    const digest = code && hashToken(code);
    const entry = digest ? enrollments.get(digest) : undefined;
    if (!entry || entry.until <= Date.now() || entry.socket.readyState !== WebSocket.OPEN) {
      failedBySession.add(sessionKey);
      failedByAddress.add(ip);
      throw new HttpError(400, "Invalid or expired pairing code.");
    }
    const name = body.name === undefined ? entry.name : label(body.name);
    const credential = randomBytes(32).toString("base64url");
    const id = randomBytes(16).toString("hex");
    // No await between the lookup above and this point, so two requests cannot both redeem the code.
    // It is used up only once the device is saved: a refused or failed save leaves it valid.
    update(d => {
      if (!d.owner || identity(token, d)?.id !== d.owner.id) throw denied();
      d.devices.push({ id, credentialHash: hashToken(credential), name, type: entry.type, settings: deviceDefaults(d.server) });
    });
    enrollments.delete(digest);
    entry.socket.send(JSON.stringify({ op: "enrolled", deviceId: id, credential }), () => entry.socket.close(1000));
    send(res, 201, { id, name });
  },
  "PATCH /api/devices/:id": async (req, res, params) => {
    const body = await jsonBody<{ name: string; type: string; settings: Record<string, unknown> }>(req);
    update(d => {
      const device = d.devices.find(dev => dev.id === params.id);
      if (!device || accessFor(d, session(req), device.id) !== "full") throw denied();
      device.name = label(body.name);
      if (body.type !== undefined) {
        if (!DEVICE_TYPES.includes(body.type)) throw new HttpError(400, "Invalid device type.");
        device.type = body.type;
      }
      if (body.settings !== undefined) device.settings = checkedSettings("device", body.settings);
    });
    send(res, 204);
  },
  "DELETE /api/devices/:id": async (req, res, params) => {
    update(d => {
      const device = d.devices.find(dev => dev.id === params.id);
      if (!device || !d.owner || identity(session(req), d)?.id !== d.owner.id) throw denied();
      d.devices = d.devices.filter(dev => dev !== device);
      d.grants = d.grants.filter(g => g.deviceId !== device.id);
      pruneSessions(d);
    });
    // revalidate() (run after this request) closes the host with Close.removed and ends its stream.
    send(res, 204);
  },
  "PUT /api/settings": async (req, res) => {
    const settings = await jsonBody<Record<string, unknown>>(req);
    update(d => {
      if (!d.owner || identity(session(req), d)?.id !== d.owner.id) throw denied();
      d.server = checkedSettings("global", settings);
    });
    send(res, 204);
  },
  "DELETE /api/sessions/:id": async (req, res, params) => {
    const host = [...hosts.values()].find(h => h.viewer?.id === params.id);
    if (!host?.viewer || (host.viewer.token !== session(req) && accessFor(load(), session(req), host.viewer.deviceId) !== "full")) throw denied();
    stop(host);
    send(res, 204);
  },
};

export const memberDevices = new Set(["GET /api/dashboard", "PATCH /api/devices/:id", "DELETE /api/sessions/:id"]);
