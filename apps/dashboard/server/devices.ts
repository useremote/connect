import { randomBytes, timingSafeEqual } from "node:crypto";
import type { IncomingMessage, Server } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import { allowedInput, streamConfig } from "@remote/engine-client";
import { config } from "./config.ts";
import { checkSameOrigin, cookies, HttpError, jsonBody, send, text, type Routes } from "./http.ts";
import { active, hashToken, hostKey, identity, load, update, type Access, type AuthData } from "./store.ts";
import { checkedSettings, deviceDefaults, publicDefaults, viewerSettings } from "./settings.ts";
import { pruneSessions } from "./invites.ts";

type Viewer = { socket: WebSocket; token: string; deviceId: string; access: Access; id: string; started: number; lastInput: number; until: number };
type Host = {
  socket: WebSocket;
  pairing?: { digest: string; until: number };
  viewer?: Viewer;
};
const hosts = new Map<string, Host>();
const failures: number[] = [];
const denied = () => new HttpError(403, "You don't have access to this device.");
const session = (req: IncomingMessage) => cookies(req)[config.sessionCookie];

export function accessFor(d: AuthData, token: string | undefined, deviceId: string): Access | undefined {
  const person = identity(token, d);
  if (!person || !d.devices.some(device => device.id === deviceId)) return;
  if (person.id === d.owner?.id) return "full";
  return d.grants.find(g => g.accepted && g.deviceId === deviceId && g.email === person.email && active(g))?.access;
}

function stop(host: Host) {
  const viewer = host.viewer;
  if (!viewer) return;
  delete host.viewer;
  viewer.socket.close(4001, "Session ended");
  if (host.socket.readyState === WebSocket.OPEN) host.socket.send(JSON.stringify({ op: "stop", id: viewer.id }));
}

// Also called synchronously on every local auth/access write. The timer covers
// CLI recovery and wall-clock expiry. Never trust a viewer to disconnect itself.
export function revalidate() {
  if (!hosts.size) return;
  try {
    const d = load();
    for (const [key, host] of hosts) {
      const v = host.viewer;
      const idle = Number(d.server.session_idle_timeout_minutes ?? 30) * 60000;
      if (v && (d.server.native_host_enabled === false ||
          (idle > 0 && v.access !== "view" && Date.now() - v.lastInput >= idle) ||
          v.access !== accessFor(d, v.token, v.deviceId) ||
          !d.devices.some(dev => dev.id === v.deviceId && dev.fingerprint === key))) stop(host);
    }
  } catch {
    for (const host of hosts.values()) stop(host);
  }
}

function register(socket: WebSocket, fingerprint: string) {
  if (hosts.has(fingerprint)) return socket.close(4003);
  const host: Host = { socket };
  hosts.set(fingerprint, host);
  const paired = () => load().devices.some(d => d.fingerprint === fingerprint);
  socket.send(JSON.stringify({ op: paired() ? "paired" : "ready" }));
  socket.on("close", () => {
    stop(host);
    hosts.delete(fingerprint);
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
    if (binary || !Buffer.isBuffer(data) || data.length > 256) return socket.close(4003);
    const message = data.toString();
    if (message.startsWith("ended ")) {
      if (message.slice(6) === host.viewer?.id) stop(host);
      return;
    }
    if (!/^pair [a-f0-9]{64}$/.test(message) || paired()) return socket.close(4003);
    const digest = message.slice(5);
    if ([...hosts.values()].some(h => h.pairing?.digest === digest)) return socket.close(4003);
    host.pairing = { digest, until: Date.now() + 600_000 };
    socket.send(JSON.stringify({ op: "code" }));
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
    if (!access || !device || binary || d.server.native_host_enabled === false) return socket.close(4003);
    const host = hosts.get(device.fingerprint);
    if (!host || host.viewer || host.socket.readyState !== WebSocket.OPEN) return socket.close(4009);
    let prefs;
    try { prefs = JSON.parse(data.toString()); } catch { return socket.close(4003); }
    if (!prefs || typeof prefs !== "object" || Array.isArray(prefs)) return socket.close(4003);
    const id = randomBytes(16).toString("hex");
    const account = d.sessions[hashToken(token)]!;
    const grant = d.grants.find(g => g.deviceId === deviceId && g.email === account.member && g.accepted && active(g));
    const until = Math.min(account.expiresAt, grant?.expiresAt ?? Infinity);
    const viewer = { id, socket, deviceId, token, access, started: Date.now(), lastInput: Date.now(), until };
    let codec: string, options: string;
    try {
      ({ codec, config: options } = streamConfig(d.server, device.settings, viewerSettings(prefs), access));
    } catch {
      return socket.close(4003);
    }
    host.viewer = viewer;
    socket.send(JSON.stringify({ codec, access }));
    host.socket.send(JSON.stringify({ op: "start", id, access, options, notify: d.server.stream_notifications !== false }));
    socket.on("close", () => { if (host.viewer === viewer) stop(host); });
    socket.on("message", (input, isBinary) => {
      if (host.viewer !== viewer) return;
      const line = input.toString();
      if (isBinary || line.length > 64 || !allowedInput(access, line) ||
          accessFor(load(), token, deviceId) !== access || host.socket.bufferedAmount > 65536) return stop(host);
      viewer.lastInput = Date.now();
      host.socket.send(JSON.stringify({ op: "input", id, line }));
    });
  });
}

export function mountEngine(server: Server) {
  const desktop = new WebSocketServer({ noServer: true, maxPayload: 17 * 1024 * 1024 });
  const viewers = new WebSocketServer({ noServer: true, maxPayload: 16384 });
  const timer = setInterval(revalidate, 250).unref();
  server.on("close", () => {
    clearInterval(timer);
    for (const socket of [...desktop.clients, ...viewers.clients]) socket.terminate();
  });
  server.on("upgrade", (req, socket, head) => {
    const reject = () => socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n");
    try {
      const url = req.url ?? "";
      if (url === "/api/host") {
        const key = hostKey();
        const secret = req.headers["x-remote-device"];
        const auth = req.headers.authorization ?? "";
        if (req.headers.origin || !key || key.length < 32 || typeof secret !== "string" || !/^[a-f0-9]{64}$/.test(secret) ||
            !timingSafeEqual(Buffer.from(hashToken(auth)), Buffer.from(hashToken("Bearer " + key)))) return reject();
        desktop.handleUpgrade(req, socket, head, ws => {
          ws.on("error", () => ws.terminate());
          register(ws, hashToken(secret));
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
    } catch { reject(); }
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
    const devices = d.devices.filter(dev => accessFor(d, token, dev.id)).map(({ fingerprint, ...dev }) => ({
      ...dev, settings: accessFor(d, token, dev.id) === "full" ? dev.settings : {}, access: accessFor(d, token, dev.id), status: hosts.has(fingerprint) ? "online" : "offline",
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
  "POST /api/devices": async (req, res) => {
    const body = await jsonBody<{ name: string; pairingCode: string }>(req);
    const name = label(body.name);
    const code = text(body.pairingCode).replace("-", "");
    const now = Date.now();
    while (failures.length && failures[0]! <= now - 600_000) failures.shift();
    if (failures.length >= 5) throw new HttpError(429, "Too many attempts. Wait ten minutes.");
    const digest = Buffer.from(hashToken(code), "base64url").toString("hex");
    const found = [...hosts].find(([, h]) => h.pairing?.digest === digest && h.pairing.until > now && h.socket.readyState === WebSocket.OPEN);
    if (!found || !/^\d{6}$/.test(code)) {
      failures.push(now);
      throw new HttpError(400, "Invalid or expired pairing code.");
    }
    const [fingerprint, host] = found;
    update(d => {
      if (identity(session(req), d)?.id !== d.owner?.id || !d.owner || d.devices.some(dev => dev.fingerprint === fingerprint)) throw denied();
      d.devices.push({ id: randomBytes(16).toString("hex"), fingerprint, name, type: "desktop", settings: deviceDefaults(d.server) });
    });
    delete host.pairing;
    host.socket.send(JSON.stringify({ op: "paired" }));
    send(res, 204);
  },
  "PATCH /api/devices/:id": async (req, res, params) => {
    const body = await jsonBody<{ name: string; type: string; settings: Record<string, unknown> }>(req);
    update(d => {
      const device = d.devices.find(dev => dev.id === params.id);
      if (!device || accessFor(d, session(req), device.id) !== "full") throw denied();
      device.name = label(body.name);
      if (body.type !== undefined) {
        if (!["desktop", "laptop", "server", "mini-pc", "monitor", "tv", "console", "tablet", "phone", "vm"].includes(body.type)) {
          throw new HttpError(400, "Invalid device type.");
        }
        device.type = body.type;
      }
      if (body.settings !== undefined) device.settings = checkedSettings("device", body.settings);
    });
    send(res, 204);
  },
  "DELETE /api/devices/:id": async (req, res, params) => {
    const key = update(d => {
      const device = d.devices.find(dev => dev.id === params.id);
      if (!device || accessFor(d, session(req), device.id) !== "full") throw denied();
      if (!d.owner || identity(session(req), d)?.id !== d.owner.id) throw denied();
      d.devices = d.devices.filter(dev => dev !== device);
      d.grants = d.grants.filter(g => g.deviceId !== device.id);
      pruneSessions(d);
      return device.fingerprint;
    });
    const host = hosts.get(key);
    if (host) {
      stop(host);
      host.socket.send(JSON.stringify({ op: "ready" }));
    }
    send(res, 204);
  },
  "GET /api/host-connection": async (req, res) => {
    const d = load();
    if (!d.owner || identity(session(req), d)?.id !== d.owner.id) throw denied();
    send(res, 200, { address: config.origin, key: hostKey() });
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
