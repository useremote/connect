import { randomBytes, randomInt, timingSafeEqual } from "node:crypto";
import type { IncomingMessage, Server } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import { allowedInput, streamConfig } from "@remote/engine-client";
import { config } from "./config.ts";
import { checkSameOrigin, cookies, HttpError, jsonBody, send, text, type Routes } from "./http.ts";
import { BRIDGE_PROTOCOL } from "@remote/shared/releases";
import { active, hashToken, identity, load, update, type Access, type AuthData, type Grant } from "./store.ts";
import { checkedSettings, deviceDefaults, publicDefaults, viewerSettings } from "./settings.ts";
import { activity, beginStream, clientAddress, clientName, finishStream, recoverStreams, records } from "./activity.ts";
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

type Viewer = { user: string; device: string; owner: string; lastSwitch?: number; socket: WebSocket; token: string; deviceId: string; access: Access; id: string; started: number; lastInput: number; until: number; client: string; ip: string };
/** `uptime` is the host computer's. Engine and app uptimes come from hosts that report them. */
type Health = { enabled: boolean; uptime: number; engineUptime?: number; appUptime?: number; cpu?: number; memory?: number; monitors: { id: number; name: string }[] };
/** What the host app says about itself. Kept after it disconnects, until the dashboard restarts. */
type System = { os?: string; version?: string };
type Host = { socket: WebSocket; viewer?: Viewer; health?: Health; seen: number; credentialHash: string };

function healthReport(raw: string): (Health & System) | undefined {
  let h: Health & System & { op: string };
  try { h = JSON.parse(raw); } catch { return; }
  if (h?.op !== "health" || typeof h.enabled !== "boolean" || !Number.isSafeInteger(h.uptime) || h.uptime < 0 ||
      !Array.isArray(h.monitors) || h.monitors.length > 64 ||
      !h.monitors.every((m, i) => m?.id === i && typeof m.name === "string" && m.name.length <= 100)) return;
  const percent = (x?: number) => typeof x === "number" && x >= 0 && x <= 100 ? x : undefined;
  const seconds = (x?: number) => Number.isSafeInteger(x) && x! >= 0 ? x : undefined;
  const label = (x: unknown, max: number) => typeof x === "string" && x.trim() && x.length <= max && !/[\u0000-\u001f]/.test(x) ? x.trim() : undefined;
  return { enabled: h.enabled, uptime: h.uptime, engineUptime: h.enabled ? seconds(h.engineUptime) : undefined, appUptime: seconds(h.appUptime),
    cpu: percent(h.cpu), memory: percent(h.memory), monitors: h.monitors.map(({id, name}) => ({id, name})),
    os: label(h.os, 100), version: label(h.version, 32) };
}
type Enrollment = { socket: WebSocket; name: string; type: string; until: number; ip: string };

const hosts = new Map<string, Host>(); // by device id
const systems = new Map<string, System>(); // by device id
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

export { clientAddress };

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

function stop(host: Host, code: number = Close.ended, reason = code === Close.hostOffline ? "Host disconnected" : "Viewer disconnected") {
  const viewer = host.viewer;
  if (!viewer) return;
  delete host.viewer;
  finishStream(viewer.id, reason);
  activity(viewer.owner, viewer.user, "Session", reason, viewer.device, viewer.deviceId, viewer.ip);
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
      if (!device?.credentialHash || device.credentialHash !== host.credentialHash) {
        stop(host, Close.ended, "Device removed");
        // Without an owner the account file is missing or new: that says nothing about this device, so the
        // host is told to retry, not to forget its credential.
        if (d.owner) host.socket.close(Close.removed, "Device removed");
        else host.socket.close(1012, "Dashboard has no account");
        continue;
      }
      const v = host.viewer;
      if (!v) continue;
      if (d.server.native_host_enabled === false) stop(host, Close.ended, "Hosting disabled");
      else if (Date.now() >= v.until) stop(host, Close.ended, "Access expired");
      else if (idle > 0 && v.access !== "view" && Date.now() - v.lastInput >= idle) stop(host, Close.ended, "Idle timeout");
      else if (v.access !== accessFor(d, v.token, v.deviceId)) stop(host, Close.ended, "Access revoked or signed out");
    }
  } catch {
    for (const host of hosts.values()) stop(host, Close.ended, "Authorization unavailable");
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

function register(socket: WebSocket, deviceId: string, owner: string, name: string, credentialHash: string, ip: string) {
  const previous = hosts.get(deviceId);
  if (previous) {
    stop(previous, Close.hostOffline);
    previous.socket.close(Close.replaced, "Replaced by a new connection");
  }
  const host: Host = { socket, seen: Date.now(), credentialHash };
  activity(owner, name, "Device", "Connected", name, deviceId, ip);
  socket.on("pong", () => { host.seen = Date.now(); });
  hosts.set(deviceId, host);
  // The protocol lets the host app offer only updates this dashboard can serve.
  socket.send(JSON.stringify({ op: "paired", protocol: BRIDGE_PROTOCOL }));
  socket.on("close", () => {
    stop(host, Close.hostOffline);
    if (hosts.get(deviceId) === host) {
      hosts.delete(deviceId);
      activity(owner, name, "Device", "Disconnected", name, deviceId, ip);
    }
  });
  socket.on("message", (data, binary) => {
    if (hosts.get(deviceId) !== host || socket.readyState !== WebSocket.OPEN) return;
    if (binary && Buffer.isBuffer(data)) {
      const viewer = host.viewer;
      if (!viewer || data.length < 18 || data.subarray(0, 16).toString("hex") !== viewer.id) return;
      if (Date.now() >= viewer.until) return stop(host, Close.ended, "Access expired");
      if (data[16] === 4) {
        if (data.length === 21 && viewer.socket.readyState === WebSocket.OPEN)
          viewer.socket.send(JSON.stringify({ displayId: data.readInt32BE(17) }));
        return;
      }
      if (viewer.socket.bufferedAmount > 8_388_608) return stop(host, Close.ended, "Viewer too slow");
      if (viewer.socket.readyState === WebSocket.OPEN) viewer.socket.send(data.subarray(16));
      return;
    }
    if (binary || !Buffer.isBuffer(data) || data.length > 16384) return socket.close(Close.denied);
    const message = data.toString();
    if (message === "unpair") {
      try {
        update(d => {
          const dev = d.devices.find(x => x.id === deviceId && x.credentialHash === host.credentialHash);
          if (!dev || d.owner?.id !== owner) throw denied();
          removeDevice(d, deviceId);
        });
        systems.delete(deviceId);
        activity(owner, name, "Pairing", "Unpaired from computer", name, deviceId, ip);
        revalidate();
      } catch { socket.close(1011, "Unpair failed"); }
      return;
    }
    const report = healthReport(message);
    if (report) {
      const { os, version, ...health } = report;
      if (os || version) systems.set(deviceId, { os, version });
      host.health = health;
      host.seen = Date.now();
      if (!health.enabled) stop(host, Close.ended, "Engine stopped");
      return;
    }
    if (message.startsWith("ended ")) {
      if (message.slice(6) === host.viewer?.id) stop(host, Close.ended, "Engine stopped");
      return;
    }
    socket.close(Close.denied);
  });
}

function attach(socket: WebSocket, token: string, deviceId: string, client: string, ip: string) {
  const timeout = setTimeout(() => socket.terminate(), 10_000);
  socket.once("close", () => clearTimeout(timeout));
  socket.once("message", (data, binary) => {
    clearTimeout(timeout);
    let d: AuthData;
    try { d = load(); } catch { return socket.close(1011, "Authorization unavailable"); }
    const device = d.devices.find(x => x.id === deviceId);
    const access = accessFor(d, token, deviceId);
    if (!access || !device || binary || d.server.native_host_enabled === false) return socket.close(Close.denied);
    const host = hosts.get(deviceId);
    if (!host || host.credentialHash !== device.credentialHash || host.health?.enabled === false || host.socket.readyState !== WebSocket.OPEN) return socket.close(Close.hostOffline, "Host offline");
    if (host.viewer) return socket.close(Close.busy, "Someone else is streaming this device");
    let prefs;
    try { prefs = JSON.parse(data.toString()); } catch { return socket.close(Close.denied); }
    if (!prefs || typeof prefs !== "object" || Array.isArray(prefs)) return socket.close(Close.denied);
    const id = randomBytes(16).toString("hex");
    const account = d.sessions[hashToken(token)]!;
    const grant = d.grants.find(g => g.deviceId === deviceId && g.email === account.member && g.accepted && active(g));
    const until = Math.min(account.expiresAt, grant?.expiresAt ?? Infinity);
    const person = identity(token, d)!;
    const viewer: Viewer = { user: person.name, device: device.name, owner: d.owner!.id, id, socket, deviceId, token, access, started: Date.now(), lastInput: Date.now(), until, client, ip };
    let codec: string, options: string;
    try {
      ({ codec, config: options } = streamConfig(d.server, device.settings, viewerSettings(prefs), access));
    } catch {
      return socket.close(Close.denied);
    }
    try {
      beginStream(viewer.owner, id, person.id, person.name, device.name, viewer.started, client);
    } catch { return socket.close(1011, "Cannot record session"); }
    activity(viewer.owner, person.name, "Session", "Session started", device.name, deviceId, ip);
    host.viewer = viewer;
    socket.send(JSON.stringify({ codec, access, displayId: device.settings.displayId ?? -1 }));
    host.socket.send(JSON.stringify({ op: "start", id, access, options, viewer: person.name }));
    socket.on("close", code => { if (host.viewer === viewer) stop(host, Close.ended, code === 1006 ? "Viewer connection lost" : "Viewer disconnected"); });
    socket.on("message", (input, isBinary) => {
      // revalidate() removes the viewer the moment access changes, so input needs no file read.
      if (host.viewer !== viewer) return;
      const line = input.toString();
      const now = Date.now();
      if (now >= viewer.until) return stop(host, Close.ended, "Access expired");
      if (isBinary || line.length > 64 || host.socket.bufferedAmount > 65536) return stop(host, Close.ended, "Invalid or excessive input");
      if (line === "ping") return socket.send('{"pong":true}');
      const selection = /^display (-1|0|[1-9][0-9]?)$/.exec(line);
      if (selection) {
        const displayId = Number(selection[1]);
        if (!host.health || (displayId !== -1 && !host.health.monitors.some(m => m.id === displayId))) return;
        if (viewer.lastSwitch && now - viewer.lastSwitch < 500) return;
        viewer.lastSwitch = now;
      } else if (!allowedInput(access, line)) return stop(host, Close.ended, "Input denied");
      viewer.lastInput = now;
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
  server.once("listening", recoverStreams);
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
        if (!d.owner || !device || !credentialMatches(device.credentialHash, credential))
          return reject("401 Unauthorized", d.owner ? "X-Remote-Credential: revoked\r\n" : "");
        desktop.handleUpgrade(req, socket, head, ws => {
          ws.on("error", () => ws.terminate());
          register(ws, deviceId, d.owner!.id, device.name, device.credentialHash!, clientAddress(req));
        });
        return;
      }
      const id = /^\/api\/stream\/([a-f0-9]{32})$/.exec(url)?.[1];
      checkSameOrigin(req);
      const token = session(req);
      if (!id || !token || !accessFor(load(), token, id)) return reject();
      viewers.handleUpgrade(req, socket, head, ws => {
        ws.on("error", () => ws.terminate());
        attach(ws, token, id, clientName(req.headers["user-agent"]), clientAddress(req));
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

const initial = (name: string) => name.slice(0, 1).toUpperCase() || "?";

/** The owner, for everyone. Members see only the name. */
function ownerRow(d: AuthData, you: boolean, lastActive?: string) {
  const o = d.owner!;
  const base = { id: o.id, name: o.name, initials: initial(o.name), role: "Admin", you };
  if (!you) return base;
  return { ...base, email: o.email, lastActive,
    methods: [d.password && "Password", d.passkeys.length && "Passkey", d.totp && "Authenticator", d.sso?.subject && "SSO"].filter(Boolean).join(", ") };
}

const grantStatus = (g: Grant) => !active(g) ? "Expired" : g.accepted ? "Active" : g.pendingApproval ? "Awaiting approval" : "Invited";

/** Invited people, one row each with their access per device. Unclaimed links are a row each. `only` limits it to one member. */
function people(d: AuthData, only: string | undefined, lastSignIn: Map<string, string>) {
  const groups = new Map<string, Grant[]>();
  for (const g of d.grants) {
    if (only !== undefined && g.email !== only) continue;
    const key = g.email ? "email " + g.email : "link " + g.id;
    groups.set(key, [...groups.get(key) ?? [], g]);
  }
  return [...groups.values()].map(list => {
    const email = list[0]!.email;
    const grants = list.map(g => ({
      id: g.id, deviceId: g.deviceId, device: d.devices.find(x => x.id === g.deviceId)?.name, access: g.access,
      expires: g.expiresAt ? new Date(g.expiresAt).toISOString() : undefined, hours: g.hours,
      inviteUntil: g.accepted ? undefined : new Date(g.inviteUntil).toISOString(), pendingApproval: !!g.pendingApproval && active(g),
      status: grantStatus(g),
    }));
    const statuses = grants.map(g => g.status);
    const status = ["Awaiting approval", "Active", "Invited", "Expired"].find(s => statuses.includes(s))!;
    // One grant keeps the flat fields older pages read; the row id is then that grant's.
    const single = grants.length === 1 ? grants[0]! : undefined;
    return {
      ...single, id: single?.id ?? "person " + hashToken(email).slice(0, 16), email, initials: initial(email), name: email || "Unclaimed invitation",
      role: list.every(g => g.hours || g.expiresAt) ? "Temporary User" : "User", methods: email ? "Email" : "",
      you: only !== undefined, status, lastActive: email ? lastSignIn.get(email) : undefined, grants,
    };
  }).sort((a, b) => a.name.localeCompare(b.name));
}

function removeDevice(d: AuthData, id: string) {
  d.devices = d.devices.filter(dev => dev.id !== id);
  d.grants = d.grants.filter(g => g.deviceId !== id);
  pruneSessions(d);
}

export const deviceRoutes: Routes = {
  "GET /api/dashboard": async (req, res) => {
    const d = load();
    const token = session(req);
    const account = identity(token, d);
    if (!account || !d.owner) throw denied();
    const owner = account.id === d.owner.id;
    const { history, events, lastSeen, lastSignIn } = records(d.owner.id, owner ? undefined : account.id);
    const devices = d.devices.flatMap(dev => {
      const access = accessFor(d, token, dev.id);
      if (!access) return [];
      const host = hosts.get(dev.id);
      const online = host?.socket.readyState === WebSocket.OPEN;
      const health = online ? host.health : undefined;
      const system = systems.get(dev.id);
      // Fields nobody has reported stay empty, and the pages hide them. Streams always pass through this dashboard.
      return [{ id: dev.id, type: dev.type, name: dev.name, access, settings: access === "full" ? dev.settings : {},
        status: !online ? "offline" : host.viewer ? "connected" : "online", needsPairing: !dev.credentialHash, health,
        displays: health?.monitors.map(m => ({ id: String(m.id), label: m.name })),
        os: system?.os ?? "", host: system?.version ? "Remote " + system.version : "", pinned: false, address: "",
        lastUsed: online ? new Date(host.seen).toISOString() : lastSeen.get(dev.id) ?? "",
        path: "Relayed", details: [], activity: events.filter(e => e.deviceId === dev.id).slice(0, 10).map(e => [e.text, e.time]) }];
    });
    const users = [ownerRow(d, owner, lastSignIn.get("")), ...people(d, owner ? undefined : account.email, lastSignIn)];
    const sessions = [...hosts.values()].flatMap(h => {
      const v = h.viewer;
      if (!v || (!owner && token !== v.token)) return [];
      const person = identity(v.token, d);
      if (!person) return [];
      return [{ id: v.id, userId: person.id, deviceId: v.deviceId, user: person.name, initials: person.name[0],
        role: person.id === d.owner?.id ? "Admin" : "User", client: v.client, ip: v.ip, minutes: Math.floor((Date.now() - v.started) / 60000),
        since: new Date(v.started).toISOString(), access: v.access }];
    });
    const up = Math.floor(process.uptime());
    const services = [{ id: "dashboard", name: "Remote", status: "running", version: config.version,
      uptime: Math.floor(up / 3600) + "h " + Math.floor(up / 60) % 60 + "m " + up % 60 + "s" }];
    const hostInfo = [["Registered devices", String(devices.length)], ["Online devices", String(devices.filter(dev => dev.status !== "offline").length)],
      ["Active sessions", String(sessions.length)]];
    send(res, 200, { devices, users, sessions, history, events, services, hostInfo, server: owner ? d.server : publicDefaults(d.server) });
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
    const owner = update(d => {
      if (!d.owner || identity(token, d)?.id !== d.owner.id) throw denied();
      d.devices.push({ id, credentialHash: hashToken(credential), name, type: entry.type, settings: deviceDefaults(d.server) });
      return d.owner;
    });
    activity(owner.id, owner.name, "Pairing", "Device paired", name, id, ip);
    enrollments.delete(digest);
    entry.socket.send(JSON.stringify({ op: "enrolled", deviceId: id, credential }), () => entry.socket.close(1000));
    send(res, 201, { id, name });
  },
  "PATCH /api/devices/:id": async (req, res, params) => {
    const body = await jsonBody<{ name: string; type: string; settings: Record<string, unknown> }>(req);
    const changed = update(d => {
      const device = d.devices.find(dev => dev.id === params.id);
      if (!device || accessFor(d, session(req), device.id) !== "full") throw denied();
      const person = identity(session(req), d)!;
      if (person.id !== d.owner?.id && body.name !== device.name) throw denied();
      device.name = label(body.name);
      if (body.type !== undefined) {
        if (!DEVICE_TYPES.includes(body.type)) throw new HttpError(400, "Invalid device type.");
        device.type = body.type;
      }
      if (body.settings !== undefined) device.settings = checkedSettings("device", body.settings);
      return { owner: d.owner!.id, person: person.name, device: device.name };
    });
    activity(changed.owner, changed.person, "Device", "Device updated", changed.device, params.id!, clientAddress(req));
    send(res, 204);
  },
  "DELETE /api/devices/:id": async (req, res, params) => {
    const removed = update(d => {
      const device = d.devices.find(dev => dev.id === params.id);
      if (!device || !d.owner || identity(session(req), d)?.id !== d.owner.id) throw denied();
      removeDevice(d, device.id);
      return { owner: d.owner, device };
    });
    systems.delete(removed.device.id);
    activity(removed.owner.id, removed.owner.name, "Pairing", "Device removed", removed.device.name, removed.device.id, clientAddress(req));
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
    stop(host, Close.ended, session(req) === host.viewer.token ? "Ended by viewer" : "Ended by administrator");
    send(res, 204);
  },
};

export const memberDevices = new Set(["GET /api/dashboard", "PATCH /api/devices/:id", "DELETE /api/sessions/:id"]);
