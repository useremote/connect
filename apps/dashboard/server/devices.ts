import { createHash, randomBytes, randomInt, timingSafeEqual } from "node:crypto";
import type { IncomingMessage, Server } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import { allowedInput, ENGINE_STATS_MAX, readDecoders, readEncoders, readEngineStats, streamConfig, STREAM_RESTART_CLOSE, type EncoderReport } from "@remote/engine-client";
import { config } from "./config.ts";
import { checkSameOrigin, cookies, HttpError, jsonBody, send, text, type Routes } from "./http.ts";
import { BRIDGE_PROTOCOL } from "@remote/shared/releases";
import { active, hashToken, identity, load, memberAccount, memberLabel, requireStepUp, update, type Access, type AuthData, type Grant } from "./store.ts";
import { checkedSettings, deviceDefaults, publicDefaults, viewerSettings } from "./settings.ts";
import { activity, beginStream, clientAddress, clientName, exactAddress, failureClient, failureNetwork, finishStream, recoverStreams, records } from "./activity.ts";
import { pruneSessions } from "./invites.ts";
import { closeRelay, hostTransfer, hostTransferFrame, openRelay, transferBacklog, viewerTransfer, VIEWER_MAX_PAYLOAD } from "./transfer.ts";
import { powerHost, powerMessage } from "./power.ts";
import { wakeHost, wakeMessage } from "./wake.ts";
import { revalidateTerminals, terminalHost, terminalMessage, terminalServer, terminalUpgrade } from "./terminal.ts";
import { accessUntil, capabilities, grantFor, grantPermissions, isAccess, lower, maxAccess, overrideRows, permitsLine, policy, prunePermissions, rank, type Capabilities } from "./permissions.ts";

// Close codes a viewer acts on. Only "host offline" and "access changed" are worth reconnecting after.
export const Close = {
  ended: 4001, // stopped, revoked, expired or idle
  denied: 4003, // refused, or approval denied
  accessChanged: 4005, // the person's maximum fell below this session's mode: reconnect, and the server lowers the mode
  busy: 4009,
  hostOffline: 4012,
  // To the host app.
  replaced: 4000,
  removed: 4401, // credential revoked: forget it
  codeExpired: 4408,
  pairingDenied: 4403, // the owner denied a pairing request in the browser
} as const;

/** `access` is this session's mode: the one the viewer chose, lowered to their maximum. `pending` holds a stream waiting for the owner. */
type Viewer = { user: string; /** The viewer's account id, fixed at connect so a later revocation can't change it. */ person: string; device: string; owner: string; lastSwitch?: number; /** When this viewer last asked to switch the virtual display. */ lastVirtual?: number; /** When this viewer last asked for engine statistics. */ lastStats?: number; socket: WebSocket; token: string; deviceId: string; access: Access; id: string; prefix: Buffer; started: number; lastInput: number; until: number; client: string; ip: string;
  grantId?: string; approved?: boolean; caps: Capabilities; pending?: { codec: string; options: string; displayId: unknown; expires: number };
  /** The mode the host's engine runs in: the session's, but never full without the elevated permission, so hosts that ignore permissions still cannot be elevated. */
  engine: Access };
/** `uptime` is the host computer's. Engine and app uptimes come from hosts that report them. */
/** `codecs` is what the host's engine encodes, from hosts that report it. `nativeTouch` is true only from hosts whose
 * app and engine take native touch lines; an older host drops them, so its viewers keep mouse emulation. */
type LocalAllow = Pick<Capabilities, "input" | "elevated" | "displays" | "audio">;
type Health = { localAllow?: LocalAllow; enabled: boolean; uptime: number; engineUptime?: number; appUptime?: number; cpu?: number; memory?: number; monitors: { id: number; name: string }[]; codecs?: EncoderReport; nativeTouch?: boolean;
  /** The virtual display the owner may switch, from hosts that offer it (apps/desktop/src/virtual_display.rs). */
  virtualDisplay?: VirtualDisplay };
type VirtualDisplay = { state: "on" | "off" | "unavailable"; mode?: string; savedMode?: string; modes: string[] };
const VIRTUAL_MODE = /^[1-9][0-9]{3}x[1-9][0-9]{2,3}@[1-9][0-9]{1,2}$/;
function readVirtualDisplay(raw: unknown): VirtualDisplay | undefined {
  const v = raw as { state?: unknown; mode?: unknown; savedMode?: unknown; modes?: unknown } | undefined;
  if (!v || (v.state !== "on" && v.state !== "off" && v.state !== "unavailable") || !Array.isArray(v.modes) || v.modes.length > 16 ||
      !v.modes.every(m => typeof m === "string" && VIRTUAL_MODE.test(m))) return;
  const modes = v.modes as string[];
  const known = (m: unknown) => typeof m === "string" && modes.includes(m) ? m : undefined;
  return { state: v.state, mode: known(v.mode), savedMode: known(v.savedMode), modes };
}
/** What the host app says about itself. Kept after it disconnects, until the dashboard restarts. */
type System = { os?: string; version?: string; hardware?: { processor?: string; graphics?: string; ramMiB?: number; engine?: string } };
// Reuse the control socket heartbeat. Keep the host leg separate from viewer RTT.
const hostTiming = new WeakMap<WebSocket, { sent: number; rtt?: number; measured?: number }>();
function probeHost(socket: WebSocket) {
  const timing = hostTiming.get(socket);
  if (!timing) return socket.ping();
  timing.sent = performance.now();
  socket.ping(String(timing.sent));
}
type Host = { socket: WebSocket; identity?: DeviceIdentity; viewer?: Viewer; health?: Health; seen: number; credentialHash: string };

function healthReport(raw: string): (Health & System) | undefined {
  let h: Health & System & { op: string };
  try { h = JSON.parse(raw); } catch { return; }
  if (h?.op !== "health" || typeof h.enabled !== "boolean" || !Number.isSafeInteger(h.uptime) || h.uptime < 0 ||
      !Array.isArray(h.monitors) || h.monitors.length > 64 ||
      !h.monitors.every((m, i) => m?.id === i && typeof m.name === "string" && m.name.length <= 100)) return;
  const percent = (x?: number) => typeof x === "number" && x >= 0 && x <= 100 ? x : undefined;
  const seconds = (x?: number) => Number.isSafeInteger(x) && x! >= 0 ? x : undefined;
  const label = (x: unknown, max: number) => typeof x === "string" && x.trim() && x.length <= max && !/[\u0000-\u001f]/.test(x) ? x.trim() : undefined;
  const local = h.localAllow;
  const localAllow = local === undefined ? undefined : { input: local?.input === true, elevated: local?.elevated === true,
    displays: local?.displays === true, audio: local?.audio === true };
  return { localAllow, enabled: h.enabled, uptime: h.uptime, engineUptime: h.enabled ? seconds(h.engineUptime) : undefined, appUptime: seconds(h.appUptime),
    cpu: percent(h.cpu), memory: percent(h.memory), monitors: h.monitors.map(({id, name}) => ({id, name})),
    hardware: { processor: label(h.hardware?.processor, 160), graphics: label(h.hardware?.graphics, 512),
      ramMiB: seconds(h.hardware?.ramMiB), engine: label(h.hardware?.engine, 40)?.match(/^[a-f0-9]{40}$/i)?.[0] },
    os: label(h.os, 100), version: label(h.version, 32), codecs: readEncoders((h as { codecs?: unknown }).codecs),
    nativeTouch: (h as { nativeTouch?: unknown }).nativeTouch === true,
    virtualDisplay: readVirtualDisplay((h as { virtualDisplay?: unknown }).virtualDisplay) };
}
/** `masked` is the code XOR a pad derived from the request id: readable only by someone presenting that id. */
type Enrollment = { socket: WebSocket; name: string; type: string; until: number; ip: string; masked: Buffer };

const hosts = new Map<string, Host>(); // by device id
const systems = new Map<string, System>(); // by device id
const enrollments = new Map<string, Enrollment>(); // by code digest
/**
 * Pair on device: the waiting computer opens /devices/pair?request=<id> in the owner's browser. The id is 256 random
 * bits, kept here only as a digest, and maps to the code digest of the enroll socket it was issued on. It lives exactly
 * as long as that socket and its code, and redeeming either the code or the request uses up both.
 */
const requests = new Map<string, string>(); // code digest by request digest
const REQUEST_PATTERN = /^[A-Za-z0-9_-]{43}$/;
const denied = () => new HttpError(403, "You don't have access to this device.");
const session = (req: IncomingMessage) => cookies(req)[config.sessionCookie];
const DEVICE_TYPES = ["desktop", "laptop", "server", "mini-pc", "monitor", "tv", "console", "tablet", "phone", "vm"];
const CODE_ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"; // Crockford base32: no I, L, O or U
const CODE_LENGTH = 10; // 50 bits
/** How long a pairing code stays valid while its computer waits, and how long that computer has to ask for one. */
const CODE_MS = 300_000;
const HELLO_MS = 5_000;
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
  /** Hits within the window. */
  count(key: string) {
    const now = Date.now();
    const list = (this.hits.get(key) ?? []).filter(t => t > now - this.windowMs);
    if (list.length) this.hits.set(key, list); else this.hits.delete(key);
    return list.length;
  }
  blocked(key: string) {
    return this.count(key) >= this.limit;
  }
  add(key: string) {
    this.blocked(key);
    this.hits.set(key, [...(this.hits.get(key) ?? []), Date.now()]);
  }
}
const failedBySession = new Limiter(10);
const failedByAddress = new Limiter(30);
// Pairing limits count by client: an IPv4 address or an IPv6 /64, so one host can't take many addresses' places.
// A wider cap per network (IPv6 /48) stops one site from filling the global limit on its own.
const codesByAddress = new Limiter(20);
/** REMOTE_ENROLL_SHARE: the percentage of open enrollments that networks' second and later ones may hold. Default 50. */
function enrollShare(raw: string | undefined) {
  const percent = Number(raw);
  return raw && Number.isFinite(percent) && percent >= 1 && percent <= 100 ? percent / 100 : 0.5;
}
/**
 * Computers waiting for their code to be entered (I-6). A network is an IPv6 /48 or an IPv4 address.
 * - perAddress, perNetwork: open at once per client (IPv4 address or IPv6 /64) and per network.
 * - perNetworkHourly: codes given to one network in an hour, across all its /64s, so closing and reopening can't churn.
 * - total: open at once in all.
 * - share: of `total`, what networks' second and later open enrollments may hold together. Each network's first always
 *   fits under `total`, so 25 networks of 20 can take at most share × total places, and the rest stay free for one
 *   computer per other network. A sender with more networks than total × (1 − share) can still fill it: an
 *   owner-issued enrollment token would close that, and the code still has to be entered by the signed-in owner.
 * Tests lower them.
 */
export const enrollLimits = { perAddress: 5, perNetwork: 20, perNetworkHourly: 100, total: 500, share: enrollShare(process.env.REMOTE_ENROLL_SHARE) };
const codesByNetwork = new Limiter(Infinity, 3600_000);
const enrollingByAddress = new Map<string, number>();
/** Open enrollments, and networks with at least one: their difference is what the networks' extra ones hold. */
const open = { total: 0, networks: 0 };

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

/** XORs a code with a pad only the request id gives, so the code itself is never kept: applying it twice undoes it. */
function maskCode(code: Buffer, request: string) {
  const pad = createHash("sha256").update("remote pairing request mask\0" + request).digest();
  return Buffer.from(code.map((byte, i) => byte ^ pad[i]!));
}

export const formatCode = (code: string) => code.slice(0, 5) + "-" + code.slice(5);

/**
 * Add device's code, the other way round: this dashboard issues it to the signed-in owner, and the Remote app enters it
 * with the dashboard's address in front, as host[:port]/XXXXX-XXXXX (src/dashboard.rs). https is implied, or http for
 * localhost and 127.0.0.1; any other combination keeps its scheme. One is valid at a time, once, for CODE_MS, and only
 * its digest is kept. The app confirms the address before it connects, so a code alone can't point it elsewhere.
 */
let issued: { digest: string; until: number } | undefined;
const failedRedeems = new Limiter(10);

export function setupCode(origin: string, code: string) {
  const url = new URL(origin);
  const implied = url.protocol === (["localhost", "127.0.0.1"].includes(url.hostname) ? "http:" : "https:");
  return (implied ? url.host : url.origin) + "/" + formatCode(code);
}

/** A Remote app entering Add device's code: a right one pairs it at once, as the owner who issued the code. */
function redeem(socket: WebSocket, ip: string, name: string, type: string, raw: unknown) {
  const client = failureClient(ip);
  if (failedRedeems.blocked(client)) return socket.close(1013, "Try again later");
  const code = normalizeCode(raw);
  const entry = issued;
  if (!code || !entry || entry.until <= Date.now() || hashToken(code) !== entry.digest) {
    failedRedeems.add(client);
    return socket.close(Close.denied, "Invalid or expired pairing code");
  }
  issued = undefined;
  const credential = randomBytes(32).toString("base64url");
  const id = randomBytes(16).toString("hex");
  let owner: { id: string; name: string };
  try {
    owner = update(d => {
      if (!d.owner) throw denied();
      d.devices.push({ id, credentialHash: hashToken(credential), name, type, settings: deviceDefaults(d.server) });
      return d.owner;
    });
  } catch { return socket.close(1011, "Pairing failed"); }
  activity(owner.id, owner.name, "Pairing", "Device paired", name, id, ip);
  socket.send(JSON.stringify({ op: "enrolled", deviceId: id, credential }), () => socket.close(1000));
}

/** The highest mode this browser session may stream in on the device now. A session's own mode may be lower. */
export const accessFor = maxAccess;

function localMode(mode: Access, local?: LocalAllow): Access {
  return !local ? mode : !local.input ? "view" : !local.elevated ? lower(mode, "user") : mode;
}

function sessionCaps(d: AuthData, token: string, id: string, mode: Access) {
  const local = hosts.get(id)?.health?.localAllow;
  const caps = capabilities(d, token, id, localMode(mode, local));
  if (local) {
    caps.displays &&= local.displays;
    caps.audio &&= local.audio;
  }
  return caps;
}

const APPROVAL_MS = Number(process.env.REMOTE_TEST_APPROVAL_MS) || 120_000;
const DENIAL_COOLDOWN_MS = Number(process.env.REMOTE_TEST_DENIAL_MS) || 60_000;
/** When each person may next ask to stream a device after the owner denied them, by person and device. */
const denials = new Map<string, number>();
const RESUME_MS = 300_000;
/**
 * Streams interrupted by a connection drop or restart, by session and device. A reconnect within five minutes keeps
 * the owner's approval and the time it had already been idle: an interruption is neither activity nor inactivity.
 */
const resumable = new Map<string, { approved?: Access; grantId?: string; idleFor: number; until: number }>();
const resumeKey = (token: string, deviceId: string) => hashToken(token) + ":" + deviceId;

function stop(host: Host, code: number = Close.ended, reason = code === Close.hostOffline ? "Host disconnected" : "Viewer disconnected") {
  const viewer = host.viewer;
  if (!viewer) return;
  delete host.viewer;
  closeRelay(viewer);
  const now = Date.now();
  for (const [key, entry] of resumable) if (entry.until <= now) resumable.delete(key);
  if (code === Close.hostOffline || code === Close.accessChanged || code === STREAM_RESTART_CLOSE || reason === "Viewer connection lost")
    resumable.set(resumeKey(viewer.token, viewer.deviceId), { approved: viewer.approved ? viewer.access : undefined, grantId: viewer.grantId, idleFor: now - viewer.lastInput, until: now + RESUME_MS });
  else resumable.delete(resumeKey(viewer.token, viewer.deviceId));
  finishStream(viewer.id, reason);
  activity(viewer.owner, viewer.user, "Session", reason, viewer.device, viewer.deviceId, viewer.ip);
  viewer.socket.close(code, reason === "Settings are open on this computer" ? reason : code === Close.hostOffline ? "Host offline" : code === Close.accessChanged ? "Access changed" : "Session ended");
  if (!viewer.pending && host.socket.readyState === WebSocket.OPEN) host.socket.send(JSON.stringify({ op: "stop", id: viewer.id }));
}

const sameCaps = (a: Capabilities, b: Capabilities) => (Object.keys(a) as (keyof Capabilities)[]).every(k => a[k] === b[k]);

/** Ends or adjusts one live stream against the account file: revocation, a lowered maximum, expiry, idle and approval time. */
function check(d: AuthData, host: Host, v: Viewer, idle: number) {
  const now = Date.now();
  const max = maxAccess(d, v.token, v.deviceId);
  if (d.server.native_host_enabled === false) return stop(host, Close.ended, "Hosting disabled");
  if (!max) return stop(host, Close.ended, now >= v.until ? "Access expired" : "Access revoked or signed out");
  // Never raised in place, and lowered only by reconnecting: the host shows the mode it started with.
  if (rank(v.access) > rank(localMode(max, host.health?.localAllow))) return stop(host, Close.accessChanged, "Access level lowered");
  if (v.pending) {
    if (now >= v.pending.expires) return stop(host, Close.ended, "Approval timed out");
    // Do not start with a permission snapshot that changed while the owner was deciding.
    if (!sameCaps(v.caps, sessionCaps(d, v.token, v.deviceId, v.access))) return stop(host, Close.ended, "Permissions changed while waiting");
    return;
  }
  const account = d.sessions[hashToken(v.token)];
  v.until = Math.min(account?.expiresAt ?? 0, accessUntil(d, v.token, v.deviceId, v.access));
  if (now >= v.until) return stop(host, Close.ended, "Access expired");
  if (idle > 0 && v.access !== "view" && now - v.lastInput >= idle) return stop(host, Close.ended, "Idle timeout");
  // Privacy and permission edits apply to the running stream. The viewer is told, and so is the host.
  const caps = sessionCaps(d, v.token, v.deviceId, v.access);
  // An engine started below full cannot use elevated keys, so they are never advertised until a reconnect.
  if (v.engine !== "full") caps.elevated = false;
  // The engine was started in full mode: losing elevated keys needs a restart in a lower one.
  if (v.engine === "full" && !caps.elevated) return stop(host, Close.accessChanged, "Elevated controls withdrawn");
  if (!sameCaps(caps, v.caps)) {
    v.caps = caps;
    if (v.socket.readyState === WebSocket.OPEN) v.socket.send(JSON.stringify({ permissions: caps }));
    if (host.socket.readyState === WebSocket.OPEN) host.socket.send(JSON.stringify({ op: "permissions", id: v.id, permissions: caps }));
  }
}

// Runs synchronously after every request that can change access (see app.ts) and on a timer
// that covers wall-clock expiry, idle limits and edits by the reset CLI. Input never reads the file.
export function revalidate() {
  revalidateTerminals();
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
      if (host.viewer) check(d, host, host.viewer, idle);
    }
  } catch {
    for (const host of hosts.values()) stop(host, Close.ended, "Authorization unavailable");
  }
}

/** A host app waiting for its code to be entered in the dashboard. */
function enroll(socket: WebSocket, ip: string) {
  const client = failureClient(ip), network = failureNetwork(ip);
  const timeout = setTimeout(() => socket.terminate(), HELLO_MS);
  socket.once("message", (data, binary) => {
    clearTimeout(timeout);
    let hello: { op?: unknown; name?: unknown; type?: unknown; code?: unknown };
    try { hello = JSON.parse(data.toString()); } catch { return socket.close(Close.denied); }
    if (binary || hello?.op !== "enroll") return socket.close(Close.denied);
    if (hello.code !== undefined) {
      const type = typeof hello.type === "string" && DEVICE_TYPES.includes(hello.type) ? hello.type : "desktop";
      return redeem(socket, ip, text(hello.name).slice(0, 60) || "Computer", type, hello.code);
    }
    if (codesByAddress.blocked(client) || codesByNetwork.count(network) >= enrollLimits.perNetworkHourly || enrollments.size >= enrollLimits.total)
      return socket.close(1013, "Try again later");
    codesByAddress.add(client);
    codesByNetwork.add(network);
    const name = text(hello.name).slice(0, 60) || "Computer";
    const type = typeof hello.type === "string" && DEVICE_TYPES.includes(hello.type) ? hello.type : "desktop";
    let code: string, digest: string;
    do { code = newCode(); digest = hashToken(code); } while (enrollments.has(digest));
    // The request id for Pair on device. 256 random bits, so it needs no attempt limit of its own.
    const request = randomBytes(32).toString("base64url"), requestDigest = hashToken(request);
    const entry: Enrollment = { socket, name, type, until: Date.now() + CODE_MS, ip, masked: maskCode(Buffer.from(code), request) };
    enrollments.set(digest, entry);
    requests.set(requestDigest, digest);
    const expiry = setTimeout(() => socket.close(Close.codeExpired, "Code expired"), CODE_MS);
    socket.once("close", () => {
      clearTimeout(expiry);
      if (enrollments.get(digest) === entry) enrollments.delete(digest);
      if (requests.get(requestDigest) === digest) requests.delete(requestDigest);
    });
    socket.on("message", () => socket.close(Close.denied));
    socket.send(JSON.stringify({ op: "code", code: formatCode(code), expiresIn: CODE_MS / 1000, request }));
  });
}

type DeviceIdentity = { name: string; type: string; changedAt: number };
function sendIdentity(host: Host, identity: DeviceIdentity) {
  host.identity = identity;
  if (host.socket.readyState === WebSocket.OPEN) host.socket.send(JSON.stringify({ op: "identity", ...identity }));
}

// Only the authenticated socket's own device can change. A delayed heartbeat cannot undo a later edit.
function syncIdentity(host: Host, id: string, incoming: DeviceIdentity & { synced: boolean }) {
  const { name, type, changedAt, synced } = incoming;
  if (typeof name !== "string" || !name.trim() || name.length > 60 || /[\x00-\x1f\x7f-\x9f]/.test(name) ||
      !DEVICE_TYPES.includes(type) || !Number.isSafeInteger(changedAt) || changedAt < 0 || typeof synced !== "boolean") return;
  const known = host.identity;
  if (synced && known && known.name === name && known.type === type && known.changedAt === changedAt) return;
  const device = load().devices.find(d => d.id === id && d.credentialHash === host.credentialHash);
  if (!device) return;
  const previous = device.identityChangedAt ?? 0;
  if (!synced && changedAt > previous && changedAt <= Date.now() + 60_000) {
    update(d => {
      const current = d.devices.find(item => item.id === id && item.credentialHash === host.credentialHash);
      if (!current) return;
      current.name = name.trim();
      current.type = type;
      current.identityChangedAt = changedAt;
    });
    sendIdentity(host, { name: name.trim(), type, changedAt });
  } else if (!synced || device.name !== name || device.type !== type || previous !== changedAt) {
    sendIdentity(host, { name: device.name, type: device.type, changedAt: previous });
  } else host.identity = { name, type, changedAt };
}

function register(socket: WebSocket, deviceId: string, owner: string, name: string, credentialHash: string, ip: string) {
  const previous = hosts.get(deviceId);
  if (previous) {
    stop(previous, Close.hostOffline);
    previous.socket.close(Close.replaced, "Replaced by a new connection");
  }
  const host: Host = { socket, seen: Date.now(), credentialHash };
  activity(owner, name, "Device", "Connected", name, deviceId, ip);
  const timing: NonNullable<ReturnType<typeof hostTiming.get>> = { sent: -1 };
  hostTiming.set(socket, timing);
  socket.on("pong", data => {
    host.seen = Date.now();
    if (timing.sent < 0 || data.toString() !== String(timing.sent)) return;
    timing.measured = performance.now();
    timing.rtt = Math.round(timing.measured - timing.sent);
    timing.sent = -1;
  });
  hosts.set(deviceId, host);
  powerHost(deviceId, socket, credentialHash);
  wakeHost(deviceId, socket, credentialHash);
  terminalHost(deviceId, socket, credentialHash);
  // The protocol lets the host app offer only updates this dashboard can serve.
  socket.send(JSON.stringify({ op: "paired", protocol: BRIDGE_PROTOCOL }));
  probeHost(socket);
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
      // Nothing reaches a viewer still waiting for approval.
      if (!viewer || viewer.pending || data.length < 18 || data.compare(viewer.prefix, 0, 16, 0, 16) !== 0) return;
      if (Date.now() >= viewer.until && !recheck(host, viewer)) return;
      if (data[16] === 4) {
        if (data.length === 21 && viewer.socket.readyState === WebSocket.OPEN)
          viewer.socket.send(JSON.stringify({ displayId: data.readInt32BE(17) }));
        return;
      }
      if (data[16] === 5) {
        // Engine statistics (type 5), asked for by the stats overlay. Like a host's encoders and load, they are the
        // owner's: other viewers never ask, and a record that reaches one anyway goes no further.
        if (viewer.person !== viewer.owner || data.length > 17 + ENGINE_STATS_MAX || viewer.socket.readyState !== WebSocket.OPEN) return;
        let engineStats;
        try { engineStats = readEngineStats(JSON.parse(data.subarray(17).toString("utf8"))); } catch { /* malformed: dropped */ }
        if (engineStats) viewer.socket.send(JSON.stringify({ engineStats }));
        return;
      }
      if (hostTransferFrame(viewer, data.subarray(16))) return;
      // Audio frames are dropped here when privacy blocks sound, so hosts that ignore permissions still send none on.
      if (data[16] === 3 && !viewer.caps.audio) return;
      if (viewer.socket.bufferedAmount > 8_388_608) return stop(host, Close.ended, "Viewer too slow");
      if (viewer.socket.readyState === WebSocket.OPEN) viewer.socket.send(data.subarray(16));
      return;
    }
    // Clipboard and file messages have their own size limit and checks (transfer.ts).
    // A deadline recheck may end the stream, but the message itself (health, unpair, power result) is still handled.
    if (!binary && host.viewer && Date.now() >= host.viewer.until) recheck(host, host.viewer);
    if (!binary && Buffer.isBuffer(data) && hostTransfer(host.viewer, host.viewer?.id, data)) return;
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
    // Power answers, and the actions a health report offers (power.ts). Terminal messages (terminal.ts).
    if (powerMessage(deviceId, socket, message)) return;
    if (wakeMessage(deviceId, socket, message)) return; // relay answers, and network details in health reports (wake.ts)
    if (terminalMessage(deviceId, socket, message)) return;
    const report = healthReport(message);
    if (report) {
      const identity = JSON.parse(message).identity;
      if (identity && typeof identity === "object") {
        try { syncIdentity(host, deviceId, identity); }
        catch { return socket.close(1011, "Could not sync device"); }
      }
      const { os, version, hardware, ...health } = report;
      if (os || version) systems.set(deviceId, { os, version, hardware });
      host.health = health;
      host.seen = Date.now();
      if (!health.enabled) stop(host, Close.ended, "Engine stopped");
      return;
    }
    if (message.startsWith("{")) {
      try {
        const reply = JSON.parse(message);
        if (reply?.op === "stream-refused") {
          if (host.viewer && reply.id === host.viewer.id) stop(host, Close.ended, "Settings are open on this computer");
          return;
        }
      } catch { /* invalid host message */ }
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
    const max = maxAccess(d, token, deviceId);
    if (!max || !device || binary || d.server.native_host_enabled === false) return socket.close(Close.denied);
    const host = hosts.get(deviceId);
    // Until the first health report the host's local lock and privacy limits are unknown, so nobody attaches.
    if (!host || host.credentialHash !== device.credentialHash || !host.health || host.health.enabled === false || host.socket.readyState !== WebSocket.OPEN) return socket.close(Close.hostOffline, "Host offline");
    const isOwner = identity(token, d)?.id === d.owner?.id;
    // A request still waiting for approval never keeps the owner out.
    if (host.viewer?.pending && isOwner) stop(host, Close.busy, "Owner connected");
    if (host.viewer) return socket.close(Close.busy, "Someone else is streaming this device");
    let prefs;
    try { prefs = JSON.parse(data.toString()); } catch { return socket.close(Close.denied); }
    if (!prefs || typeof prefs !== "object" || Array.isArray(prefs)) return socket.close(Close.denied);
    // The mode the viewer chose for this session, lowered to what they may use now and never raised.
    // Viewers from before the choice send none and get their maximum.
    if (prefs.access !== undefined && !isAccess(prefs.access)) return socket.close(Close.denied);
    const access = localMode(prefs.access === undefined ? max : lower(prefs.access, max), host.health?.localAllow);
    const prefix = randomBytes(16);
    const id = prefix.toString("hex");
    const person = identity(token, d)!;
    const now = Date.now();
    // After a denial the same person waits before asking again, so requests cannot flood the owner or hold the device.
    if (policy(d, deviceId).requireApproval && person.id !== d.owner!.id && (denials.get(person.id + ":" + deviceId) ?? 0) > now)
      return socket.close(Close.denied, "Request denied recently");
    const grantId = grantFor(d, person.email, deviceId)?.id;
    const prior = resumable.get(resumeKey(token, deviceId));
    const resumed = prior && prior.until > now && prior.grantId === grantId ? prior : undefined;
    const until = Math.min(d.sessions[hashToken(token)]!.expiresAt, accessUntil(d, token, deviceId, access));
    const viewer: Viewer = { grantId, prefix, user: person.name, person: person.id, device: device.name, owner: d.owner!.id, id, socket, deviceId, token, access, started: now,
      lastInput: now - (resumed?.idleFor ?? 0), until, client, ip, caps: sessionCaps(d, token, deviceId, access), engine: access };
    if (viewer.engine === "full" && !viewer.caps.elevated) viewer.engine = "user";
    let codec: string, options: string;
    try {
      ({ codec, config: options } = streamConfig(d.server, device.settings, viewerSettings(prefs), viewer.engine,
        { host: host.health?.codecs, viewer: readDecoders(prefs.decoders) }));
    } catch {
      return socket.close(Close.denied);
    }
    host.viewer = viewer;
    socket.on("close", code => {
      if (host.viewer !== viewer) return;
      if (code === STREAM_RESTART_CLOSE && !viewer.pending) stop(host, STREAM_RESTART_CLOSE, "Viewer restarted the stream");
      else stop(host, Close.ended, code === 1006 ? "Viewer connection lost" : "Viewer disconnected");
    });
    socket.on("message", (input, isBinary) => {
      // revalidate() removes the viewer the moment access changes, so input needs no file read.
      if (host.viewer !== viewer) return;
      const now = Date.now();
      if (now >= viewer.until && !recheck(host, viewer)) return;
      // Clipboard and file frames have their own checks and limits (transfer.ts). Their paced bytes don't count as an input backlog.
      const transfer = viewerTransfer(viewer, input, isBinary);
      if (transfer) return transfer === "invalid" ? stop(host, Close.ended, "Invalid transfer") : undefined;
      const line = isBinary ? "" : input.toString();
      if (isBinary || line.length > 64 || host.socket.bufferedAmount - transferBacklog(viewer) > 65536) return stop(host, Close.ended, "Invalid or excessive input");
      if (line === "ping") {
        const timing = hostTiming.get(host.socket);
        const hostRttMs = !viewer.pending && timing?.measured !== undefined && performance.now() - timing.measured < 2 * HEARTBEAT_MS ? timing.rtt : undefined;
        return socket.send(JSON.stringify({ pong: true, hostRttMs }));
      }
      // Nothing reaches the host before the owner approves, and waiting is not activity.
      if (viewer.pending) return;
      if (line === "stats") {
        // The stats overlay polls the engine (engine README, "Stream statistics"). Owner only, at most about once a
        // second, and not activity. Hosts and engines that don't answer simply leave the overlay's host rows empty.
        if (viewer.person !== viewer.owner || (viewer.lastStats !== undefined && now - viewer.lastStats < 900)) return;
        viewer.lastStats = now;
        return host.socket.send(JSON.stringify({ op: "stats", id }));
      }
      // The owner switching the host's virtual display: only a mode the host offers, only when the stream may switch
      // displays, and not more than every two seconds. The host checks its own opt-in, the lock and the permission again.
      if (line.startsWith("virtual ")) {
        const virtual = /^virtual (off|on (\S+))$/.exec(line);
        const offer = host.health?.virtualDisplay;
        if (!virtual || viewer.person !== viewer.owner || !viewer.caps.displays || !offer || offer.state === "unavailable") return;
        if (virtual[2] !== undefined && !offer.modes.includes(virtual[2])) return;
        if (viewer.lastVirtual && now - viewer.lastVirtual < 2000) return;
        viewer.lastVirtual = now;
        activity(viewer.owner, viewer.user, "Session", virtual[2] ? `Virtual display turned on at ${virtual[2]}` : "Virtual display turned off", viewer.device, viewer.deviceId, viewer.ip);
        viewer.lastInput = now;
        return host.socket.send(JSON.stringify({ op: "input", id, line }));
      }
      const selection = /^display (-1|0|[1-9][0-9]?)$/.exec(line);
      if (selection) {
        if (!viewer.caps.displays) return;
        const displayId = Number(selection[1]);
        if (!host.health || (displayId !== -1 && !host.health.monitors.some(m => m.id === displayId))) return;
        if (viewer.lastSwitch && now - viewer.lastSwitch < 500) return;
        viewer.lastSwitch = now;
      } else if (!allowedInput(viewer.access, line) || !permitsLine(viewer.caps, line)) return stop(host, Close.ended, "Input denied");
      // A host that didn't say it takes native touch would drop it: not sent, and not activity.
      else if (line.startsWith("touch ") && !host.health?.nativeTouch) return;
      viewer.lastInput = now;
      host.socket.send(JSON.stringify({ op: "input", id, line }));
    });
    const approved = resumed?.approved && rank(resumed.approved) >= rank(access);
    viewer.approved = !!approved;
    if (policy(d, deviceId).requireApproval && person.id !== d.owner!.id && !approved) {
      viewer.pending = { codec, options, displayId: device.settings.displayId ?? -1, expires: now + APPROVAL_MS };
      activity(viewer.owner, memberLabel(d, person.email), "Session", `Approval requested for ${access} access`, device.name, deviceId, ip);
      socket.send(JSON.stringify({ pending: "approval" }));
      return;
    }
    begin(host, viewer, codec, options, device.settings.displayId ?? -1);
  });
}

/** Starts a stream the viewer may run now: records it, tells the viewer its mode and permissions, and starts the host. */
function begin(host: Host, viewer: Viewer, codec: string, options: string, displayId: unknown) {
  // Waiting for the owner is neither part of the session nor inactivity.
  if (viewer.pending) viewer.started = viewer.lastInput = Date.now();
  delete viewer.pending;
  resumable.delete(resumeKey(viewer.token, viewer.deviceId));
  try {
    beginStream(viewer.owner, viewer.id, identity(viewer.token)?.id ?? "", viewer.user, viewer.device, viewer.started, viewer.client, viewer.access);
  } catch {
    delete host.viewer;
    return viewer.socket.close(1011, "Cannot record session");
  }
  activity(viewer.owner, viewer.user, "Session", viewer.access === "full" ? "Session started" : `Session started with ${viewer.access} access`, viewer.device, viewer.deviceId, viewer.ip);
  // `nativeTouch` tells the page whether fingers may go as native touch; otherwise they drive the mouse.
  viewer.socket.send(JSON.stringify({ codec, access: viewer.access, displayId, permissions: viewer.caps, nativeTouch: host.health?.nativeTouch === true }));
  host.socket.send(JSON.stringify({ op: "start", id: viewer.id, access: viewer.engine, options, viewer: viewer.user, permissions: viewer.caps }));
  openRelay(viewer, { id: viewer.id, viewer: viewer.socket, host: host.socket,
    allowed: () => host.viewer === viewer && !viewer.pending && Date.now() < viewer.until ? viewer.caps : undefined,
    log: text => activity(viewer.owner, viewer.user, "Session", text, viewer.device, viewer.deviceId, viewer.ip) });
}

const idleLimit = (d: AuthData) => Number(d.server.session_idle_timeout_minutes ?? 30) * 60000;

/** Checks one stream at once when its known limit has passed. Returns whether it still runs. */
function recheck(host: Host, viewer: Viewer) {
  try {
    const d = load();
    check(d, host, viewer, idleLimit(d));
  } catch {
    stop(host, Close.ended, "Authorization unavailable");
  }
  return host.viewer === viewer;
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
      probeHost(ws);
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
  const viewers = new WebSocketServer({ noServer: true, maxPayload: VIEWER_MAX_PAYLOAD });
  const timer = setInterval(revalidate, 250).unref();
  const pings = heartbeat(desktop, enrolling, viewers, terminalServer);
  server.on("close", () => {
    clearInterval(timer);
    clearInterval(pings);
    for (const socket of [...desktop.clients, ...enrolling.clients, ...viewers.clients, ...terminalServer.clients]) socket.terminate();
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
        const client = "client " + failureClient(ip), network = "network " + failureNetwork(ip);
        // An IPv4 address is its own client and network: count it once.
        const keys = client.slice(7) === network.slice(8) ? [client] : [client, network];
        const held = enrollingByAddress.get(keys.at(-1)!) ?? 0;
        if ((enrollingByAddress.get(client) ?? 0) >= enrollLimits.perAddress || held >= enrollLimits.perNetwork ||
            open.total >= enrollLimits.total || enrolling.clients.size >= enrollLimits.total ||
            (held > 0 && open.total - open.networks >= Math.floor(enrollLimits.total * enrollLimits.share))) return reject("429 Too Many Requests");
        for (const key of keys) enrollingByAddress.set(key, (enrollingByAddress.get(key) ?? 0) + 1);
        open.total++;
        if (!held) open.networks++;
        // Counted on the raw socket, so a handshake ws refuses still gives its place back.
        socket.once("close", () => {
          for (const key of keys) {
            const left = (enrollingByAddress.get(key) ?? 1) - 1;
            if (left > 0) enrollingByAddress.set(key, left); else enrollingByAddress.delete(key);
          }
          open.total--;
          if (!enrollingByAddress.has(keys.at(-1)!)) open.networks--;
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
      // The owner's terminal (terminal.ts): same origin and the owner's session, checked there.
      if (terminalUpgrade(req, socket, head, reject)) return;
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
  if (!name || name.length > 60 || /[\x00-\x1f\x7f-\x9f]/.test(name)) throw new HttpError(400, "Enter a device name of up to 60 characters.");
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
    const key = g.email ? "email " + g.email : "link " + (g.invite ?? g.id);
    groups.set(key, [...groups.get(key) ?? [], g]);
  }
  return [...groups.values()].map(list => {
    const email = list[0]!.email;
    const account = memberAccount(d, email);
    const grants = list.map(g => ({
      id: g.id, deviceId: g.deviceId, device: d.devices.find(x => x.id === g.deviceId)?.name, access: g.access,
      expires: g.expiresAt ? new Date(g.expiresAt).toISOString() : undefined, hours: g.hours,
      inviteUntil: g.accepted ? undefined : new Date(g.inviteUntil).toISOString(), pendingApproval: !!g.pendingApproval && active(g),
      status: grantStatus(g), permissions: grantPermissions(g),
    }));
    const statuses = grants.map(g => g.status);
    const status = ["Awaiting approval", "Active", "Invited", "Expired"].find(s => statuses.includes(s))!;
    // One grant keeps the flat fields older pages read; the row id is then that grant's.
    const single = grants.length === 1 ? grants[0]! : undefined;
    return {
      ...single, emailVerified: account ? !!account.emailVerified : undefined, id: single?.id ?? (email ? "person " + hashToken(email).slice(0, 16) : "link " + (list[0]!.invite ?? list[0]!.id)), email,
      initials: initial(account?.name || email), name: account?.name || email || "Unclaimed invitation",
      role: list.every(g => g.hours || g.expiresAt) ? "Temporary User" : "User", methods: email ? (account?.password ? "Password" : "Email") : "",
      you: only !== undefined, status, lastActive: email ? lastSignIn.get(email) : undefined, grants,
    };
  }).sort((a, b) => a.name.localeCompare(b.name));
}

function removeDevice(d: AuthData, id: string) {
  d.devices = d.devices.filter(dev => dev.id !== id);
  d.grants = d.grants.filter(g => g.deviceId !== id);
  pruneSessions(d);
  prunePermissions(d);
}

/** The computer waiting with this code, counting a wrong or expired code against the session and address. */
function waiting(req: IncomingMessage, token: string, raw: unknown) {
  const sessionKey = hashToken(token), ip = failureClient(clientAddress(req));
  if (failedBySession.blocked(sessionKey) || failedByAddress.blocked(ip)) throw new HttpError(429, "Too many attempts. Wait ten minutes.");
  const code = normalizeCode(raw);
  const digest = code && hashToken(code);
  const entry = digest ? enrollments.get(digest) : undefined;
  if (!entry || entry.until <= Date.now() || entry.socket.readyState !== WebSocket.OPEN) {
    failedBySession.add(sessionKey);
    failedByAddress.add(ip);
    throw new HttpError(400, "Invalid or expired pairing code.");
  }
  return { entry, digest };
}

/**
 * The computer waiting behind a Pair on device request, and its code, unmasked with the id. A wrong id counts against
 * the session and address like a wrong code, though at 256 bits it cannot be guessed.
 */
function requested(req: IncomingMessage, token: string, raw: unknown) {
  const sessionKey = hashToken(token), ip = failureClient(clientAddress(req));
  if (failedBySession.blocked(sessionKey) || failedByAddress.blocked(ip)) throw new HttpError(429, "Too many attempts. Wait ten minutes.");
  const request = typeof raw === "string" && REQUEST_PATTERN.test(raw) ? raw : "";
  const digest = request ? requests.get(hashToken(request)) : undefined;
  const entry = digest ? enrollments.get(digest) : undefined;
  if (!digest || !entry || entry.until <= Date.now() || entry.socket.readyState !== WebSocket.OPEN) {
    failedBySession.add(sessionKey);
    failedByAddress.add(ip);
    throw new HttpError(400, "This pairing request has expired or was already used. Select Pair on the computer again.");
  }
  return { entry, digest, code: formatCode(maskCode(entry.masked, request).toString()) };
}

/** Only the owner pairs, previews or denies. Checked before any lookup, so nobody else learns whether a request exists. */
function requireOwner(token: string) {
  const d = load();
  if (!d.owner || identity(token, d)?.id !== d.owner.id) throw denied();
}

/** Where the waiting computer connected from, as the owner sees it before pairing. */
function previewOf(req: IncomingMessage, entry: Enrollment) {
  const ip = clientAddress(req);
  // The same address only when it is exactly this browser's; an IPv6 address in the same /64 is the same network.
  const sameAddress = exactAddress(entry.ip) === exactAddress(ip);
  return { name: entry.name, type: entry.type, ip: entry.ip, sameAddress, sameNetwork: !sameAddress && failureClient(entry.ip) === failureClient(ip),
    expiresAt: new Date(entry.until).toISOString() };
}

/**
 * Pairs the computer behind a code or request: saves the device, uses up its code and request, and sends the credential
 * over its enroll socket. Callers look the entry up with no await before this, so two requests cannot both redeem it.
 * It is used up only once the device is saved: a refused or failed save leaves it valid.
 */
function pairWaiting(req: IncomingMessage, token: string, entry: Enrollment, digest: string, name: string) {
  const credential = randomBytes(32).toString("base64url");
  const id = randomBytes(16).toString("hex");
  const owner = update(d => {
    if (!d.owner || identity(token, d)?.id !== d.owner.id) throw denied();
    requireStepUp(d, token);
    d.devices.push({ id, credentialHash: hashToken(credential), name, type: entry.type, settings: deviceDefaults(d.server) });
    return d.owner;
  });
  activity(owner.id, owner.name, "Pairing", "Device paired", name, id, clientAddress(req));
  enrollments.delete(digest);
  entry.socket.send(JSON.stringify({ op: "enrolled", deviceId: id, credential }), () => entry.socket.close(1000));
  return { id, name };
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
      const maximum = accessFor(d, token, dev.id);
      if (!maximum) return [];
      const access = localMode(maximum, hosts.get(dev.id)?.health?.localAllow);
      const host = hosts.get(dev.id);
      const online = host?.socket.readyState === WebSocket.OPEN;
      // Members see whether the host is on and its monitors; load, uptimes, codecs and local limits are the owner's.
      const health = !online || !host.health ? undefined : owner ? host.health : { enabled: host.health.enabled, monitors: host.health.monitors } as Health;
      const system = systems.get(dev.id);
      const hw = owner ? system?.hardware : undefined;
      const details = [["CPU", hw?.processor], ["GPU", hw?.graphics], ["Memory", hw?.ramMiB ? (hw.ramMiB / 1024).toFixed(1) + " GiB" : undefined],
        ["Engine revision", hw?.engine?.slice(0, 12)], ["Connection", online ? "Dashboard relay" : undefined]].filter(([, value]) => value);
      // Fields nobody has reported stay empty, and the pages hide them. Streams always pass through this dashboard.
      return [{ id: dev.id, type: dev.type, name: dev.name, organization: owner ? dev.organization : undefined, access,
        permissions: sessionCaps(d, token, dev.id, access), policy: owner ? policy(d, dev.id) : undefined, settings: owner ? dev.settings : {},
        status: !online ? "offline" : host.viewer ? "connected" : "online", needsPairing: !dev.credentialHash, health,
        displays: health?.monitors.map(m => ({ id: String(m.id), label: m.name })),
        os: system?.os ?? "", host: system?.version ? "Remote " + system.version : "", pinned: false, address: "",
        lastUsed: online ? new Date(host.seen).toISOString() : lastSeen.get(dev.id) ?? "",
        path: "Relayed", details, activity: events.filter(e => e.deviceId === dev.id).slice(0, 10).map(e => [e.text, e.time]) }];
    });
    const users = [ownerRow(d, owner, lastSignIn.get("")), ...people(d, owner ? undefined : account.email, lastSignIn)];
    const sessions = [...hosts.values()].flatMap(h => {
      const v = h.viewer;
      if (!v || (!owner && token !== v.token)) return [];
      const person = identity(v.token, d);
      if (!person) return [];
      const member = memberAccount(d, person.email);
      return [{ email: person.email, emailVerified: member ? !!member.emailVerified : undefined, id: v.id, userId: person.id, deviceId: v.deviceId, user: person.name, initials: person.name[0],
        role: person.id === d.owner?.id ? "Admin" : "User", client: v.client, ip: v.ip, minutes: Math.floor((Date.now() - v.started) / 60000),
        since: new Date(v.started).toISOString(), access: v.access, permissions: v.caps, pending: !!v.pending }];
    });
    const up = Math.floor(process.uptime());
    const services = [{ id: "dashboard", name: "Remote", status: "running", version: config.version,
      uptime: Math.floor(up / 3600) + "h " + Math.floor(up / 60) % 60 + "m " + up % 60 + "s" }];
    const hostInfo = [["Registered devices", String(devices.length)], ["Online devices", String(devices.filter(dev => dev.status !== "offline").length)],
      ["Active sessions", String(sessions.length)]];
    const temporary = overrideRows(d, owner ? undefined : account.email);
    send(res, 200, { devices, users, sessions, overrides: temporary, history, events, services, hostInfo, server: owner ? d.server : publicDefaults(d.server) });
  },
  // Before pairing, the owner sees where the waiting computer connected from. The code is not used up.
  "POST /api/devices/preview": async (req, res) => {
    const body = await jsonBody<{ pairingCode: string }>(req);
    const token = session(req) ?? "";
    requireOwner(token);
    const { entry } = waiting(req, token, body.pairingCode);
    send(res, 200, previewOf(req, entry));
  },
  // The pairing code is the only input. It is single use, expires, and is limited per session and address.
  "POST /api/devices": async (req, res) => {
    const body = await jsonBody<{ pairingCode: string; name?: string }>(req);
    const token = session(req) ?? "";
    // Pairing creates lasting access to this dashboard: a fresh proof first, before a code is tried.
    requireStepUp(load(), token);
    const { entry, digest } = waiting(req, token, body.pairingCode);
    const name = body.name === undefined ? entry.name : label(body.name);
    send(res, 201, pairWaiting(req, token, entry, digest, name));
  },
  // Add device's code for the Remote app to enter. A new one replaces the last; closing the dialog withdraws it.
  "POST /api/devices/codes": async (req, res) => {
    const token = session(req) ?? "";
    requireOwner(token);
    // Whoever enters the code pairs a computer: a fresh proof first, as for entering the computer's code.
    requireStepUp(load(), token);
    const code = newCode();
    issued = { digest: hashToken(code), until: Date.now() + CODE_MS };
    send(res, 201, { code: setupCode(config.origin, code), expiresIn: CODE_MS / 1000 });
  },
  "DELETE /api/devices/codes": async (req, res) => {
    requireOwner(session(req) ?? "");
    issued = undefined;
    send(res, 204);
  },
  // Pair on device: the page the computer opened shows what is waiting, with its code to compare. Nothing is used up.
  "POST /api/devices/requests/preview": async (req, res) => {
    const body = await jsonBody<{ request: string }>(req);
    const token = session(req) ?? "";
    requireOwner(token);
    const { entry, code } = requested(req, token, body.request);
    send(res, 200, { ...previewOf(req, entry), code });
  },
  "POST /api/devices/requests/confirm": async (req, res) => {
    const body = await jsonBody<{ request: string }>(req);
    const token = session(req) ?? "";
    requireOwner(token);
    requireStepUp(load(), token);
    const { entry, digest } = requested(req, token, body.request);
    send(res, 201, pairWaiting(req, token, entry, digest, entry.name));
  },
  // Deny ends the request and its code at once; the computer is told and saves nothing.
  "POST /api/devices/requests/deny": async (req, res) => {
    const body = await jsonBody<{ request: string }>(req);
    const token = session(req) ?? "";
    requireOwner(token);
    const { entry, digest } = requested(req, token, body.request);
    enrollments.delete(digest);
    const owner = load().owner!;
    activity(owner.id, owner.name, "Pairing", "Pairing denied", entry.name, "", clientAddress(req));
    entry.socket.close(Close.pairingDenied, "Pairing denied");
    send(res, 204);
  },
  "PATCH /api/devices/:id": async (req, res, params) => {
    const body = await jsonBody<{ name: string; type: string; organization?: { group: string; notes: string; notify: boolean }; settings: Record<string, unknown> }>(req);
    const changed = update(d => {
      const device = d.devices.find(dev => dev.id === params.id);
      // Renaming and device-wide settings are the owner's, whatever access a member has to stream.
      const person = identity(session(req), d);
      if (!device || !person || person.id !== d.owner?.id) throw denied();
      if (body.organization !== undefined) {
        const info = body.organization;
        if (!info || typeof info.group !== "string" || info.group.length > 50 || typeof info.notes !== "string" || info.notes.length > 500 ||
            typeof info.notify !== "boolean" || /[\x00-\x1f]/.test(info.group + info.notes)) throw new HttpError(400, "Invalid device details.");
        device.organization = { group: info.group.trim(), notes: info.notes.trim(), notify: info.notify };
      }
      const before = { name: device.name, type: device.type };
      device.name = label(body.name);
      if (body.type !== undefined) {
        if (!DEVICE_TYPES.includes(body.type)) throw new HttpError(400, "Invalid device type.");
        device.type = body.type;
      }
      if (body.settings !== undefined) device.settings = checkedSettings("device", body.settings);
      const renamed = device.name !== before.name || device.type !== before.type;
      if (renamed) device.identityChangedAt = Math.max(Date.now(), (device.identityChangedAt ?? 0) + 1);
      return { owner: d.owner!.id, person: person.name, device: device.name,
        identity: renamed ? { name: device.name, type: device.type, changedAt: device.identityChangedAt! } : undefined };
    });
    const host = hosts.get(params.id!);
    if (host && changed.identity) sendIdentity(host, changed.identity);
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
  // A person may end their own sessions from any of their browsers. Only the owner ends, or refuses, someone else's.
  "DELETE /api/sessions/:id": async (req, res, params) => {
    const d = load();
    const you = identity(session(req), d);
    const host = [...hosts.values()].find(h => h.viewer?.id === params.id);
    const v = host?.viewer;
    if (!host || !v || !you) throw denied();
    const own = v.token === session(req) || identity(v.token, d)?.id === you.id;
    if (!own && you.id !== d.owner?.id) throw denied();
    if (own) stop(host, Close.ended, "Ended by viewer");
    else {
      const pending = !!v.pending;
      const person = identity(v.token, d);
      const label = person ? memberLabel(d, person.email) : v.user;
      const now = Date.now();
      for (const [key, until] of denials) if (until <= now) denials.delete(key);
      if (pending) denials.set(v.person + ":" + v.deviceId, now + DENIAL_COOLDOWN_MS);
      stop(host, pending ? Close.denied : Close.ended, pending ? "Approval denied" : "Ended by administrator");
      activity(d.owner!.id, d.owner!.name, "User", pending ? `Denied ${label} access` : `Ended ${label}'s session`, v.device, v.deviceId, clientAddress(req));
    }
    send(res, 204);
  },
  "POST /api/sessions/:id/approve": async (req, res, params) => {
    const d = load();
    if (!d.owner || identity(session(req), d)?.id !== d.owner.id) throw denied();
    const host = [...hosts.values()].find(h => h.viewer?.id === params.id);
    const v = host?.viewer;
    if (!host || !v?.pending) throw new HttpError(404, "That request is no longer waiting.");
    // Checked again now: access may have changed while the request waited.
    check(d, host, v, idleLimit(d));
    if (host.viewer !== v || !v.pending) throw new HttpError(409, "That request ended before it was approved.");
    v.approved = true;
    const label = memberLabel(d, identity(v.token, d)!.email);
    activity(d.owner.id, d.owner.name, "User", `Approved ${label} with ${v.access} access`, v.device, v.deviceId, clientAddress(req));
    begin(host, v, v.pending.codec, v.pending.options, v.pending.displayId);
    send(res, 204);
  },
};

export const memberDevices = new Set(["GET /api/dashboard", "DELETE /api/sessions/:id"]);
