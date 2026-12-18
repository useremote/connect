import { createHash, createHmac, randomBytes, randomInt, timingSafeEqual } from "node:crypto";
import type { IncomingMessage, Server } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import { allowedInput, ENGINE_STATS_MAX, type EngineMode, readDecoders, readEncoders, readEngineStats, streamConfig, STREAM_RESTART_CLOSE, type EncoderReport } from "@remote/engine-client";
import { config } from "./config.ts";
import { checkSameOrigin, cookies, HttpError, jsonBody, send, text, type Routes } from "./http.ts";
import { BRIDGE_PROTOCOL } from "@remote/shared/releases";
import { administrator, active, authStamp, expireAccess, hashToken, identity, load, mayDisconnect, memberAccount, memberLabel, ownerUserId, pendingApproval, requireStepUp, reverifyMinutes, roleOf, accessEnd, accessHours, sessionRole, update, type Access, type AuthData, type Grant, type Role } from "./store.ts";
import { selfView } from "./auth.ts";
import { checkedSettings, deviceDefaults, preferences, viewerSettings } from "./settings.ts";
import { activity, beginStream, clientAddress, clientName, exactAddress, failureClient, failureNetwork, finishStream, recoverStreams, records, recordEmergencyLock } from "./activity.ts";
import { pruneSessions } from "./invites.ts";
import { closeRelay, hostTransfer, hostTransferFrame, openRelay, transferBacklog, viewerTransfer, VIEWER_MAX_PAYLOAD } from "./transfer.ts";
import { powerHost, powerMessage } from "./power.ts";
import { wakeHost, wakeMessage } from "./wake.ts";
import { revalidateTerminals, terminalHost, terminalMessage, terminalServer, terminalUpgrade } from "./terminal.ts";
import { filesDenied, filesFrame, filesHost, filesMessage, filesServer, filesUpgrade, revalidateFiles } from "./files.ts";
import { backgroundTune, focusStage, focusTimings, fullTune, HELD_REASON, Holds, readTune, sameTune, type Tune, type TuneCeiling } from "../src/lib/stream-focus.ts";
import { enrollId, enrollProof, pairLink, PIN_PATTERN, pinFingerprint, sameMac, serverPin } from "./pairing-pin.ts";
import { accessUntil, capabilities, grantFor, grantPermissions, isAccess, lower, maxAccess, mayTerminal, overrideRows, permissionsFor, permitsLine, policy, prunePermissions, rank, type Capabilities } from "./permissions.ts";

import { consentMs, endSupport, hasSupport, mayHelp, redeemSupport, supportAccess, supportAudit, supportDevice, supportDevices, supportPreview, supportRoutes, sweepSupport, visibleSupport, type SupportDevice } from "./support.ts";

// Close codes a viewer acts on. Only "host offline" and "access changed" are worth reconnecting after.
export const Close = {
  ended: 4001, // stopped, revoked, expired or idle
  denied: 4003, // refused, or approval denied
  accessChanged: 4005, // the person's maximum fell below this session's mode: reconnect, and the server lowers the mode
  busy: 4009,
  hostOffline: 4012,
  /** The live stream ended because the tab stayed in the background. The session is held for that person. */
  away: 4013,
  // To the host app.
  replaced: 4000,
  removed: 4401, // credential revoked: forget it
  codeExpired: 4408,
  pairingDenied: 4403, // the owner denied a pairing request in the browser
} as const;

/** `access` is this session's mode: the one the viewer chose, lowered to their maximum. `pending` holds a stream waiting for the owner. */
type Viewer = { support?: SupportDevice; consent?: { clipboard: boolean; elevated: boolean }; admin: boolean; user: string; /** The viewer's permanent account id, fixed at connect so a later revocation can't change it. */ person: string; /** Whether they were the Owner when they connected: the Owner's stream has controls others' don't. */ primary: boolean; device: string; /** The server's journal key (Owner.id), not an account. */ owner: string; lastSwitch?: number; /** When this viewer last asked to switch the virtual display. */ lastVirtual?: number; /** When this viewer last asked for engine statistics. */ lastStats?: number; socket: WebSocket; token: string; deviceId: string; access: Access; id: string; prefix: Buffer; started: number; lastInput: number; until: number; client: string; ip: string;
  /** When the account file and permissions were last checked for this stream (permitted). */
  checked?: { stamp: string; at: number };
  inputGraceUntil?: number; grantId?: string; approved?: Access; caps: Capabilities; pending?: { codec: string; options: string; displayId: unknown; expires: number };
  /** The mode the host's engine runs in: the session's, but never full without the elevated permission, so hosts that ignore permissions still cannot be elevated. */
  engine: EngineMode;
  /** What the stream started with, from its settings line: a runtime `tune` never goes above it. */
  ceiling: TuneCeiling;
  /** The quality the viewer last asked for, the host's last `tune`, and when the viewer last asked. */
  tune?: Tune; sentTune?: Tune; lastTune?: number;
  /** When the tab left the front, and whether the stream is lowered for it now. */
  away?: number; throttled?: boolean;
  /** When a stream ended for the tab being away is no longer held. */
  holdUntil?: number };
/** `uptime` is the host computer's. Engine and app uptimes come from hosts that report them. */
/** `codecs` is what the host's engine encodes, from hosts that report it. */
type LocalAllow = Pick<Capabilities, "input" | "elevated" | "displays" | "audio">;
/** The host computer's machine-wide ceiling (apps/desktop/src/level.rs), from hosts that report it. */
export type HostLevel = "view" | "control" | "administrative";
type Health = { level?: HostLevel; restrictedFiles?: boolean; liveAccess?: boolean; localAllow?: LocalAllow; enabled: boolean; uptime: number; engineUptime?: number; appUptime?: number; cpu?: number; memory?: number; monitors: { id: number; name: string; hdr?: boolean; primary?: boolean }[]; codecs?: EncoderReport; /** The host takes `tune` lines: bitrate, frame rate and picture size on a running stream. */ liveTune?: boolean;
  /** The virtual display the owner may switch, from hosts that offer it (apps/desktop/src/virtual_display.rs). */
  virtualDisplay?: VirtualDisplay };
import { viewDisplays, type Screen as DisplayRow } from "@remote/shared/displays";
function integer(n: unknown, min: number, max: number): n is number {
  return typeof n === "number" && Number.isInteger(n) && n >= min && n <= max;
}
function displayRows(rows: unknown): rows is DisplayRow[] {
  return Array.isArray(rows) && rows.length <= 64 && new Set(rows.map(r => r?.id)).size === rows.length &&
    rows.every(r => integer(r?.id, 1, 65535) && typeof r.virtualized === "boolean" &&
      integer(r.x, -32767, 32767) && integer(r.y, -32767, 32767) && integer(r.width, 1, 16384) &&
      integer(r.height, 1, 16384) && integer(r.hz, 1, 1000) && integer(r.rotation, 0, 3) &&
      (r.stream == null || integer(r.stream, 0, 63)));
}
function canEdit(raw: string, offer: VirtualDisplay) {
  const screens = offer.screens;
  if (!screens || /[\r\n]/.test(raw)) return false;
  const enabled = offer.state !== "unavailable" && !offer.reason;
  let change;
  try { change = JSON.parse(raw); } catch { return false; }
  if (change === "add") return enabled && screens.length < 64;
  if (!change || Object.keys(change).length !== 1) return false;
  if (integer(change.remove, 1, 65535)) return enabled && screens.length > 1 &&
    screens.some(r => r.id === change.remove && r.virtualized);
  const rows: unknown = change.arrange;
  return displayRows(rows) && rows.length > 0 && rows.every(r => screens.some(s =>
    s.id === r.id && s.virtualized === r.virtualized && (s.virtualized ? enabled && virtualSize(r, s) : s.rotation === r.rotation)));
}
/** The driver's bounds for a virtual display's mode (display-modes.ts MODE_MIN, MODE_MAX; layout.rs on the host). */
const VIRTUAL_MIN = 480, VIRTUAL_MAX = 4096;
/** A virtual display keeps its size (or the same size turned), or takes a new one inside the driver's bounds. */
function virtualSize(r: DisplayRow, s: DisplayRow) {
  const kept = (r.width === s.width && r.height === s.height) || (r.width === s.height && r.height === s.width);
  return kept || [r.width, r.height].every(n => n >= VIRTUAL_MIN && n <= VIRTUAL_MAX);
}
/** `driver` is how Windows has the host's driver (virtual_display.rs Driver::name). */
type VirtualDisplay = { screens?: DisplayRow[]; reason?: string; error?: string; state: "on" | "off" | "unavailable"; mode?: string; savedMode?: string; modes: string[];
  driver?: VirtualDriver };
const VIRTUAL_DRIVERS = ["ready", "missing", "failed", "disabled", "restart"] as const;
type VirtualDriver = typeof VIRTUAL_DRIVERS[number];
const VIRTUAL_MODE = /^[1-9][0-9]{3}x[1-9][0-9]{2,3}@[1-9][0-9]{1,2}$/;
/** Whether the display the stream starts on is turned upright: the sizes on offer are landscape and follow it. */
function isPortraitDisplay(health: Health, id: number | undefined) {
  const shape = id === undefined ? undefined : viewDisplays(health.monitors, health.virtualDisplay?.screens).find(d => d.id === String(id));
  return !!shape && shape.height > shape.width;
}
function readVirtualDisplay(raw: unknown): VirtualDisplay | undefined {
  const v = raw as { screens?: unknown; reason?: unknown; error?: unknown; state?: unknown; mode?: unknown; savedMode?: unknown; modes?: unknown; driver?: unknown } | undefined;
  if (!v || (v.state !== "on" && v.state !== "off" && v.state !== "unavailable") || !Array.isArray(v.modes) || v.modes.length > 16 ||
      !v.modes.every(m => typeof m === "string" && VIRTUAL_MODE.test(m))) return;
  const modes = v.modes as string[];
  const known = (m: unknown) => typeof m === "string" && modes.includes(m) ? m : undefined;
  const message = (s: unknown) => typeof s === "string" ? s.slice(0, 240) : undefined;
  return { state: v.state, mode: known(v.mode), savedMode: known(v.savedMode), modes,
    screens: displayRows(v.screens) ? v.screens.map(({ id, virtualized, x, y, width, height, hz, rotation, stream }) =>
      ({ id, virtualized, x, y, width, height, hz, rotation, stream })) : undefined,
    reason: message(v.reason), error: message(v.error),
    driver: VIRTUAL_DRIVERS.find(d => d === v.driver) };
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
type Host = { support?: SupportDevice; socket: WebSocket; identity?: DeviceIdentity; viewer?: Viewer; health?: Health; seen: number; credentialHash: string };

function healthReport(raw: string): (Health & System) | undefined {
  let h: Health & System & { op: string; files?: { restricted?: boolean } };
  try { h = JSON.parse(raw); } catch { return; }
  if (h?.op !== "health" || typeof h.enabled !== "boolean" || !Number.isSafeInteger(h.uptime) || h.uptime < 0 ||
      !Array.isArray(h.monitors) || h.monitors.length > 64 ||
      !h.monitors.every((m, i) => m?.id === i && typeof m.name === "string" && m.name.length <= 100)) return;
  const percent = (x?: number) => typeof x === "number" && x >= 0 && x <= 100 ? x : undefined;
  const seconds = (x?: number) => Number.isSafeInteger(x) && x! >= 0 ? x : undefined;
  const label = (x: unknown, max: number) => typeof x === "string" && x.trim() && x.length <= max && !/[\u0000-\u001f]/.test(x) ? x.trim() : undefined;
  const local = h.localAllow;
  const level = (["view", "control", "administrative"] as const).find(l => l === h.level);
  // The level is the computer's ceiling: it narrows the allow list it came with, whatever that says.
  const localAllow = local === undefined ? undefined : { input: local?.input === true && level !== "view",
    elevated: local?.elevated === true && level !== "view" && level !== "control",
    displays: local?.displays === true, audio: local?.audio === true };
  return { level, localAllow, enabled: h.enabled, uptime: h.uptime, engineUptime: h.enabled ? seconds(h.engineUptime) : undefined, appUptime: seconds(h.appUptime),
    cpu: percent(h.cpu), memory: percent(h.memory), monitors: h.monitors.map(({id, name, hdr, primary}) => ({id, name,
      hdr: typeof hdr === "boolean" ? hdr : undefined, primary: primary === true ? true : undefined })),
    hardware: { processor: label(h.hardware?.processor, 160), graphics: label(h.hardware?.graphics, 512),
      ramMiB: seconds(h.hardware?.ramMiB), engine: label(h.hardware?.engine, 40)?.match(/^[a-f0-9]{40}$/i)?.[0] },
    os: label(h.os, 100), version: label(h.version, 32), codecs: readEncoders((h as { codecs?: unknown }).codecs),
    restrictedFiles: h.files?.restricted === true,
    liveAccess: h.liveAccess === true,
    liveTune: (h as { liveTune?: unknown }).liveTune === true,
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
 * Add device's code, the other way round: this dashboard issues it to the signed-in owner, and Remote Host enters it
 * with the dashboard's address in front, as host[:port]/XXXXX-XXXXX (src/dashboard.rs). https is implied, or http for
 * localhost and 127.0.0.1; any other combination keeps its scheme. One is valid at a time, once, for CODE_MS. The app
 * confirms the address before it connects, so a code alone can't point it elsewhere.
 *
 * Only its digest is saved anywhere. The code itself stays in this process's memory for its five minutes, and only
 * while this server presents its own certificate (serverPin): the pinned redeem keys an HMAC with it, which a digest
 * can't do. It is dropped when used, replaced, withdrawn or expired, and never written to disk or logs.
 */
let issued: { id: string; digest: string; until: number; code?: string } | undefined;
// Keep only the last result alongside the single outstanding code.
let issuedResult: { id: string; deviceId?: string; until: number } | undefined;
const failedRedeems = new Limiter(10);

export function setupCode(origin: string, code: string) {
  const url = new URL(origin);
  const implied = url.protocol === (["localhost", "127.0.0.1"].includes(url.hostname) ? "http:" : "https:");
  return (implied ? url.host : url.origin) + "/" + formatCode(code);
}

/** Remote Host entering Add device's code: a right one pairs it at once, as the owner who issued the code. */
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
  const paired = pairIssued(entry, ip, name, type);
  if (!paired) return socket.close(1011, "Pairing failed");
  socket.send(JSON.stringify({ op: "enrolled", ...paired }), () => socket.close(1000));
}

/** How long a host has to answer the pinned redeem's challenge. It computes one HMAC, so this is generous. */
const REDEEM_MS = 10_000;

/**
 * Add device's code entered in a Remote Host that can't verify this server's certificate (pairing-pin.ts). The host
 * never sends the code: it proves it knows it with an HMAC bound to a fresh nonce and the key it saw, and this server
 * answers with the credential and its own HMAC over the key it holds. Behind a man in the middle the keys differ, so the
 * id doesn't match here (and counts as a wrong code) and the host refuses the proof. Only one code is issued at a time,
 * so each attempt costs one HMAC.
 */
function pinnedRedeem(socket: WebSocket, ip: string, name: string, type: string) {
  const client = failureClient(ip);
  const pin = serverPin();
  if (!pin) return socket.close(Close.denied, "This dashboard doesn't present its own certificate");
  if (failedRedeems.blocked(client)) return socket.close(1013, "Try again later");
  const nonce = randomBytes(32).toString("base64url");
  const timeout = setTimeout(() => socket.terminate(), REDEEM_MS);
  socket.once("message", (data, binary) => {
    clearTimeout(timeout);
    if (failedRedeems.blocked(client)) return socket.close(1013, "Try again later");
    let reply: { op?: unknown; id?: unknown } | null = null;
    try { reply = JSON.parse(data.toString()); } catch { /* counted below */ }
    const id = typeof reply?.id === "string" ? reply.id : "";
    const entry = issued;
    const code = entry?.code;
    if (binary || reply?.op !== "redeem" || !PIN_PATTERN.test(id) || !entry || !code || entry.until <= Date.now() || serverPin() !== pin ||
        !sameMac(enrollId(code, nonce, pin), id)) {
      failedRedeems.add(client);
      return socket.close(Close.denied, "Invalid or expired pairing code");
    }
    issued = undefined;
    const paired = pairIssued(entry, ip, name, type);
    if (!paired) return socket.close(1011, "Pairing failed");
    socket.send(JSON.stringify({ op: "enrolled", ...paired, proof: enrollProof(code, nonce, pin) }), () => socket.close(1000));
  });
  socket.send(JSON.stringify({ op: "challenge", nonce }));
}

/** Creates the device for a redeemed Add device code, as the owner who issued it. Undefined when that fails. */
function pairIssued(entry: NonNullable<typeof issued>, ip: string, name: string, type: string) {
  issuedResult = { id: entry.id, until: Date.now() + CODE_MS };
  const credential = randomBytes(32).toString("base64url");
  const id = randomBytes(16).toString("hex");
  let owner: { id: string; name: string };
  try {
    owner = update(d => {
      if (!d.owner) throw denied();
      d.devices.push({ id, credentialHash: hashToken(credential), name, type, settings: deviceDefaults(d.server) });
      grantAllDevices(d, id);
      return d.owner;
    });
  } catch { return undefined; }
  activity(owner.id, owner.name, "Pairing", "Device paired", name, id, ip);
  issuedResult.deviceId = id;
  return { deviceId: id, credential };
}

/** The highest mode this browser session may stream in on the device now. A session's own mode may be lower. */
export const accessFor = (d: AuthData, token: string | undefined, id: string) => supportAccess(d, token, id) ?? maxAccess(d, token, id);
const streamUntil = (d: AuthData, token: string, id: string, access: Access) =>
  Math.min(d.sessions[hashToken(token)]?.expiresAt ?? 0, supportDevice(id)?.expiresAt ?? accessUntil(d, token, id, access));

function localMode(mode: Access, local?: LocalAllow): Access {
  return !local ? mode : !local.input ? "view" : !local.elevated ? lower(mode, "user") : mode;
}

/** The engine mode of a stream: Full only for Admin Control with elevated keys. Control with the permission runs "elevated", which keeps the host's cover and input filter. */
function engineMode(access: Access, caps: Capabilities): EngineMode {
  if (access === "view") return "view";
  if (!caps.elevated) return access === "full" ? "user" : access;
  return access === "full" ? "full" : "elevated";
}

function sessionCaps(d: AuthData, token: string, id: string, mode: Access) {
  const health = hosts.get(id)?.health;
  const local = health?.localAllow;
  const support = hosts.get(id)?.support ?? supportDevice(id);
  if (support) {
    const consent = hosts.get(id)?.viewer?.consent;
    const input = mode === "user" && local?.input === true;
    return { input, clipboard: input && consent?.clipboard === true, elevated: input && health?.level === "administrative" && local?.elevated === true && consent?.elevated === true,
      files: false, displays: false, audio: false };
  }
  const caps = capabilities(d, token, id, localMode(mode, local));
  if (health && !health.restrictedFiles && !administrator(d, token)) caps.files = false;
  if (local) {
    caps.displays &&= local.displays;
    caps.audio &&= local.audio;
    // The computer's own input switch limits every session to viewing; that never includes files, whatever the grant.
    caps.files &&= local.input;
    caps.elevated &&= local.elevated && local.input;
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
/**
 * Devices held for the person whose live stream ended because their tab stayed in the background (stream-focus.ts).
 * Nobody else may stream a held device, and the person comes back to the same slot, until the hold ends: the
 * release time the owner set, or never for the owner's own. An administrator may still take over, naming the session.
 */
export const holds = new Holds();
/** The stream each hold kept, for the sessions list. Dropped once the hold ends. */
const heldViewers = new Map<string, Viewer>();

function stop(host: Host, code: number = Close.ended, reason = code === Close.hostOffline ? "Host disconnected" : "Viewer disconnected") {
  const viewer = host.viewer;
  if (!viewer) return;
  delete host.viewer;
  closeRelay(viewer);
  const now = Date.now();
  for (const [key, entry] of resumable) if (entry.until <= now) resumable.delete(key);
  if (!viewer.support && (code === Close.hostOffline || code === Close.accessChanged || code === Close.away || code === STREAM_RESTART_CLOSE || reason === "Viewer connection lost"))
    resumable.set(resumeKey(viewer.token, viewer.deviceId), { approved: viewer.approved, grantId: viewer.grantId, idleFor: now - viewer.lastInput,
      until: code === Close.away && viewer.holdUntil ? Math.max(viewer.holdUntil, now + RESUME_MS) : now + RESUME_MS });
  else resumable.delete(resumeKey(viewer.token, viewer.deviceId));
  if (!viewer.support && code === Close.away && viewer.holdUntil)
    {
    holds.hold({ deviceId: viewer.deviceId, person: viewer.person, sessionId: viewer.id, until: viewer.holdUntil, owner: viewer.owner, user: viewer.user, device: viewer.device, ip: viewer.ip });
    heldViewers.set(viewer.id, viewer);
  }
  if (!viewer.support) {
    finishStream(viewer.id, reason);
    activity(viewer.owner, viewer.user, "Session", reason, viewer.device, viewer.deviceId, viewer.ip);
  } else if (viewer.pending && (code === Close.denied || reason === "Approval timed out")) {
    supportAudit(viewer.support, "denied", viewer.ip);
  }
  viewer.socket.close(code, reason === "Settings are open on this computer" ? reason : code === Close.hostOffline ? "Host offline" : code === Close.accessChanged ? "Access changed" : code === Close.away ? "Paused while away" : "Session ended");
  if ((viewer.support || !viewer.pending) && host.socket.readyState === WebSocket.OPEN)
    host.socket.send(JSON.stringify({ op: "stop", id: viewer.id }));
}

/** What the host should run at: the quality the viewer asked for, lowered while its tab is away. */
function applyTune(host: Host, v: Viewer) {
  if (v.pending || !host.health?.liveTune || host.socket.readyState !== WebSocket.OPEN) return;
  const wanted = v.tune ?? fullTune(v.ceiling);
  const next = v.throttled ? backgroundTune(wanted, v.ceiling) : wanted;
  if (sameTune(next, v.sentTune) || (!v.sentTune && sameTune(next, fullTune(v.ceiling)))) return;
  v.sentTune = next;
  host.socket.send(JSON.stringify({ op: "tune", id: v.id, ...next }));
}

/**
 * A tab that stays away costs the host and the network for nothing (stream-focus.ts). After the owner's first time
 * the stream is lowered, after the second it ends and is held for that person, and after the third a person other
 * than the owner is let go and the device is free. The clock is the viewer's own report of when its tab left the
 * front (`focus 0`), so a viewer that never reports is never lowered. Returns whether the stream ended.
 */
function focusCheck(d: AuthData, host: Host, v: Viewer, now: number) {
  const device = d.devices.find(x => x.id === v.deviceId);
  const timings = focusTimings(d.server);
  const owner = v.primary;
  const stage = device?.settings.focus_throttle === false || v.away === undefined ? "active" : focusStage(now - v.away, timings, owner);
  if (stage === "released") {
    stop(host, Close.ended, "Released after being away");
    return true;
  }
  if (stage === "paused") {
    // The owner's hold lasts as long as their session; anyone else's ends when the owner's release time has passed.
    v.holdUntil = owner ? v.until : v.away! + timings.releaseMs;
    stop(host, Close.away, "Paused while the tab was away");
    return true;
  }
  const throttled = stage === "throttled";
  if (throttled !== !!v.throttled) {
    v.throttled = throttled;
    applyTune(host, v);
    if (v.socket.readyState === WebSocket.OPEN) v.socket.send(JSON.stringify({ throttled }));
  }
  return false;
}

const sameCaps = (a: Capabilities, b: Capabilities) => (Object.keys(a) as (keyof Capabilities)[]).every(k => a[k] === b[k]);

/** Ends or adjusts one live stream against the account file: revocation, a lowered maximum, expiry, idle and approval time. */
function check(d: AuthData, host: Host, v: Viewer, idle: number) {
  const now = Date.now();
  const max = accessFor(d, v.token, v.deviceId);
  if (d.server.native_host_enabled === false) return stop(host, Close.ended, "Hosting disabled");
  if (!max) return stop(host, Close.ended, now >= v.until ? "Access expired" : "Access deleted or signed out");
  // Ownership moved (ownership.ts): the Owner's controls belong to the Owner's seat, so a stream that had them ends.
  if (v.primary !== (v.person === ownerUserId(d))) return stop(host, Close.accessChanged, "Role changed");
  if (v.admin && !administrator(d, v.token)) {
    if (v.pending || !host.health?.liveAccess || policy(d, v.deviceId).requireApproval)
      return stop(host, Close.accessChanged, "Role changed");
    const access = lower(v.access, localMode(max, host.health.localAllow));
    const caps = sessionCaps(d, v.token, v.deviceId, access);
    const engine = engineMode(access, caps);
    Object.assign(v, { admin: false, access, caps, engine, inputGraceUntil: now + 1500 });
    host.socket.send(JSON.stringify({ op: "access", id: v.id, admin: false, access: engine, permissions: caps }));
    v.socket.send(JSON.stringify({ access, permissions: caps }));
  }
  // Policy changes still revoke the old mode immediately.
  if (rank(v.access) > rank(localMode(max, host.health?.localAllow))) return stop(host, Close.accessChanged, "Access level lowered");
  if (v.pending) {
    if (now >= v.pending.expires) return stop(host, v.support ? Close.denied : Close.ended, "Approval timed out");
    // Do not start with a permission snapshot that changed while the owner was deciding.
    if (!sameCaps(v.caps, sessionCaps(d, v.token, v.deviceId, v.access))) return stop(host, Close.ended, "Permissions changed while waiting");
    return;
  }
  v.until = streamUntil(d, v.token, v.deviceId, v.access);
  if (now >= v.until) return stop(host, Close.ended, "Access expired");
  if (idle > 0 && v.access !== "view" && now - v.lastInput >= idle) return stop(host, Close.ended, "Idle timeout");
  if (!v.support && focusCheck(d, host, v, now)) return;
  // Privacy and permission edits apply to the running stream. The viewer is told, and so is the host.
  const caps = sessionCaps(d, v.token, v.deviceId, v.access);
  // An engine started below full cannot use elevated keys, so they are never advertised until a reconnect.
  if (v.engine !== "full" && v.engine !== "elevated") caps.elevated = false;
  // The engine was started in full mode: losing elevated keys needs a restart in a lower one.
  if ((v.engine === "full" || v.engine === "elevated") && !caps.elevated) return stop(host, Close.accessChanged, "Elevated controls withdrawn");
  if (!sameCaps(caps, v.caps)) {
    v.caps = caps;
    if (v.socket.readyState === WebSocket.OPEN) v.socket.send(JSON.stringify({ permissions: caps }));
    if (host.socket.readyState === WebSocket.OPEN) host.socket.send(JSON.stringify({ op: "permissions", id: v.id, permissions: caps }));
  }
}

/**
 * Revokes access that has ended. An account's expired grants go, and with the last of them the account and its
 * sessions. A live stream of theirs has already ended by itself at its deadline (check). Also drops sessions of people
 * who have no access left, so nothing signed in lingers.
 */
function sweepExpired() {
  try {
    const d = load();
    const now = Date.now();
    const lapsed = d.grants.some(g => g.accepted && g.expiresAt !== null && g.expiresAt <= now);
    if (!lapsed && !Object.values(d.sessions).some(s => s.member && !d.grants.some(g => g.userId === s.member && active(g)))) return;
    const done = update(x => {
      const ended = expireAccess(x);
      pruneSessions(x);
      prunePermissions(x);
      return x.owner ? { owner: x.owner.id, ended } : undefined;
    });
    for (const p of done?.ended ?? []) activity(done!.owner, p.name, "User", p.removed ? "Access expired and was deleted" : "Access to a device expired and was deleted", p.username, p.removed ? "" : p.devices[0] ?? "", "", p.id);
  } catch { /* the account file is busy or unreadable: the next pass tries again */ }
}

// Runs synchronously after every request that can change access (see app.ts) and on a timer
// that covers wall-clock expiry, idle limits and edits by the reset CLI. Input never reads the file.
export function revalidate() {
  sweepExpired();
  revalidateTerminals();
  revalidateFiles();
  for (const h of holds.expired(Date.now())) activity(h.owner, h.user, "Session", "Released the device after being away", h.device, h.deviceId, h.ip);
  const kept = new Set(holds.sessionIds());
  for (const id of heldViewers.keys()) if (!kept.has(id)) heldViewers.delete(id);
  if (!hosts.size && !hasSupport()) return;
  try {
    const d = load();
    sweepSupport(d);
    const idle = Number(d.server.session_idle_timeout_minutes ?? 30) * 60000;
    for (const [deviceId, host] of hosts) {
      const device = supportDevice(deviceId) ?? d.devices.find(dev => dev.id === deviceId);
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
    let hello: { op?: unknown; name?: unknown; type?: unknown; code?: unknown; pinned?: unknown; support?: unknown };
    try { hello = JSON.parse(data.toString()); } catch { return socket.close(Close.denied); }
    if (binary || hello?.op !== "enroll") return socket.close(Close.denied);
    if (hello.support === true) return redeemSupport(socket, ip, hello.code, hello.pinned === true, normalizeCode);
    if (hello.pinned === true) {
      if (hello.code !== undefined) return socket.close(Close.denied);
      const type = typeof hello.type === "string" && DEVICE_TYPES.includes(hello.type) ? hello.type : "desktop";
      return pinnedRedeem(socket, ip, text(hello.name).slice(0, 60) || "Computer", type);
    }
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

function register(socket: WebSocket, deviceId: string, owner: string, name: string, credentialHash: string, ip: string, support?: SupportDevice) {
  const previous = hosts.get(deviceId);
  if (previous) {
    stop(previous, Close.hostOffline);
    previous.socket.close(Close.replaced, "Replaced by a new connection");
  }
  const host: Host = { socket, seen: Date.now(), credentialHash, support };
  if (!support) activity(owner, name, "Device", "Connected", name, deviceId, ip);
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
  if (support) {
    support.socket = socket;
    support.onEnd = () => stop(host, Close.ended, "Support ended");
    supportAudit(support, "approved", ip);
  } else {
    powerHost(deviceId, socket, credentialHash);
    wakeHost(deviceId, socket, credentialHash);
    terminalHost(deviceId, socket, credentialHash);
    filesHost(deviceId, socket, credentialHash, () => hosts.get(deviceId)?.health?.localAllow?.input);
  }
  // The protocol lets the host app offer only updates this dashboard can serve.
  socket.send(JSON.stringify({ op: "paired", protocol: BRIDGE_PROTOCOL }));
  probeHost(socket);
  socket.on("close", () => {
    stop(host, Close.hostOffline);
    if (hosts.get(deviceId) === host) {
      hosts.delete(deviceId);
      if (support) endSupport(support);
      else activity(owner, name, "Device", "Disconnected", name, deviceId, ip);
    }
  });
  socket.on("message", (data, binary) => {
    if (hosts.get(deviceId) !== host || socket.readyState !== WebSocket.OPEN || support && !supportDevice(deviceId)) return;
    if (binary && Buffer.isBuffer(data)) {
      // File manager downloads (files.ts) carry their own session id and need no stream.
      if (!support && filesFrame(deviceId, socket, data)) return;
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
        if (support || !viewer.primary || data.length > 17 + ENGINE_STATS_MAX || viewer.socket.readyState !== WebSocket.OPEN) return;
        let engineStats;
        try { engineStats = readEngineStats(JSON.parse(data.subarray(17).toString("utf8"))); } catch { /* malformed: dropped */ }
        if (engineStats) viewer.socket.send(JSON.stringify({ engineStats }));
        return;
      }
      if (data[16] === 6) {
        if (data.length === 18 && data[17] <= 2 && viewer.socket.readyState === WebSocket.OPEN)
          viewer.socket.send(JSON.stringify({ colorFormat: data[17] === 1 ? "hdr" : data[17] === 2 ? "444" : "sdr" }));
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
    // File manager messages (files.ts) have their own size limit: a folder listing can be long. Health reports go on.
    if (!support && !binary && Buffer.isBuffer(data) && filesMessage(deviceId, socket, data)) return;
    if (binary || !Buffer.isBuffer(data) || data.length > 16384) return socket.close(Close.denied);
    const message = data.toString();
    if (support && message === "support-end") return endSupport(support);
    if (!support && message === "unpair") {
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
    if (!support && powerMessage(deviceId, socket, message)) return;
    if (!support && wakeMessage(deviceId, socket, message)) return; // relay answers, and network details in health reports (wake.ts)
    if (!support && terminalMessage(deviceId, socket, message)) return;
    const report = healthReport(message);
    if (report) {
      const identity = JSON.parse(message).identity;
      if (!support && identity && typeof identity === "object") {
        try { syncIdentity(host, deviceId, identity); }
        catch { return socket.close(1011, "Could not sync device"); }
      }
      const { os, version, hardware, ...health } = report;
      if (!support && (os || version)) systems.set(deviceId, { os, version, hardware });
      if (support) {
        delete health.virtualDisplay;
        if (health.localAllow) health.localAllow.displays = false;
      }
      host.health = health;
      host.seen = Date.now();
      if (!health.enabled) stop(host, Close.ended, "Engine stopped");
      return;
    }
    if (message.startsWith("{")) {
      try {
        const reply = JSON.parse(message);
        if (support && reply?.op === "support-consent") {
          const viewer = host.viewer;
          if (!viewer?.pending || reply.id !== viewer.id) return;
          const d = load();
          check(d, host, viewer, idleLimit(d));
          if (host.viewer !== viewer || !viewer.pending) return;
          if (reply.allow !== true) return stop(host, Close.denied, "Approval denied");
          viewer.consent = { clipboard: reply.clipboard === true, elevated: reply.elevated === true };
          viewer.caps = sessionCaps(d, viewer.token, deviceId, viewer.access);
          viewer.engine = engineMode(viewer.access, viewer.caps);
          supportAudit(support, "stream approved", ip);
          begin(host, viewer, viewer.pending.codec, viewer.pending.options, viewer.pending.displayId);
          return;
        }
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
    const support = supportDevice(deviceId);
    const device = support ?? d.devices.find(x => x.id === deviceId);
    const max = accessFor(d, token, deviceId);
    if (!max || !device || binary || d.server.native_host_enabled === false) return socket.close(Close.denied);
    const host = hosts.get(deviceId);
    // Until the first health report the host's local lock and privacy limits are unknown, so nobody attaches.
    if (!host || host.credentialHash !== device.credentialHash || !host.health || host.health.enabled === false || host.socket.readyState !== WebSocket.OPEN) return socket.close(Close.hostOffline, "Host offline");
    const admin = administrator(d, token);
    let prefs;
    try { prefs = JSON.parse(data.toString()); } catch { return socket.close(Close.denied); }
    if (!prefs || typeof prefs !== "object" || Array.isArray(prefs)) return socket.close(Close.denied);
    const previous = host.viewer;
    // An administrator may take over a session they could end: the Owner anyone's, an Admin a User's.
    const mayEnd = (v: Viewer | undefined) => !!admin && (!v || mayDisconnect(roleOf(d, admin.id), sessionRole(d, v.token) ?? "User", v.person === admin.id));
    const takeover = !!previous && mayEnd(previous) && prefs.replaceSession === previous.id;
    if (previous && support) return socket.close(Close.busy, "Support session already requested");
    if (previous && !takeover && !(previous.pending && mayEnd(previous))) return socket.close(Close.busy, "Someone else is streaming this device");
    // The mode the viewer chose for this session, lowered to what they may use now and never raised.
    // Viewers from before the choice send none and get their maximum.
    if (prefs.access !== undefined && !isAccess(prefs.access)) return socket.close(Close.denied);
    const access = localMode(prefs.access === undefined ? max : lower(prefs.access, max), host.health?.localAllow);
    const prefix = randomBytes(16);
    const id = prefix.toString("hex");
    const person = identity(token, d)!;
    const now = Date.now();
    // After a denial the same person waits before asking again, so requests cannot flood the owner or hold the device.
    if (policy(d, deviceId).requireApproval && !admin && (denials.get(person.id + ":" + deviceId) ?? 0) > now)
      return socket.close(Close.denied, "Request denied recently");
    // A device held for someone whose tab went away is theirs until the hold ends: only they, or an administrator
    // naming the held session, may stream it meanwhile.
    if (!holds.allows(deviceId, person.id, now, { administrator: !!admin && mayEnd(heldViewers.get(holds.get(deviceId, now)?.sessionId ?? "")), replaceSession: prefs.replaceSession })) return socket.close(Close.busy, HELD_REASON);
    const held = holds.get(deviceId, now);
    if (held && held.person !== person.id) {
      holds.release(deviceId);
      activity(d.owner!.id, person.name, "Session", `Took over ${held.user}'s held session`, device.name, deviceId, ip);
    }
    const grantId = grantFor(d, person.id, deviceId)?.id;
    const prior = resumable.get(resumeKey(token, deviceId));
    const resumed = prior && prior.until > now && prior.grantId === grantId ? prior : undefined;
    const until = streamUntil(d, token, deviceId, access);
    const viewer: Viewer = { support, admin: !!admin, grantId, prefix, user: person.name, person: person.id, primary: person.id === ownerUserId(d), device: device.name, owner: d.owner!.id, id, socket, deviceId, token, access, started: now,
      lastInput: now - (resumed?.idleFor ?? 0), until, client, ip, caps: sessionCaps(d, token, deviceId, access), engine: access, ceiling: { kbps: 0, fps: 0 } };
    viewer.engine = engineMode(viewer.access, viewer.caps);
    let codec: string, options: string;
    try {
      const displays = host.health.monitors;
      const display = device.settings.displayId === -1 || device.settings.displayId === undefined
        ? displays.find(m => m.primary) ?? displays[0] : displays.find(m => m.id === device.settings.displayId);
      ({ codec, config: options } = streamConfig(d.server, device.settings, viewerSettings(prefs), viewer.engine,
        { host: host.health.codecs, viewer: readDecoders(prefs.decoders), displayHdr: display?.hdr,
          portrait: isPortraitDisplay(host.health, display?.id) }));
    } catch {
      return socket.close(Close.denied);
    }
    // The settings line starts with width, height, frame rate and bitrate: what a runtime `tune` may not exceed.
    { const [, , fps, kbps] = options.split(" ").map(Number); viewer.ceiling = { fps: fps || 0, kbps: kbps || 0 }; }
    if (previous) {
      stop(host, Close.ended, takeover ? "Ended by administrator takeover" : "Administrator connected");
      if (takeover) activity(d.owner!.id, person.name, "Session", `Took over ${previous.user}'s session`, device.name, deviceId, ip);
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
      if (isBinary || line.length > (line.startsWith("virtual edit ") ? 12301 : 64) || host.socket.bufferedAmount - transferBacklog(viewer) > 65536) return stop(host, Close.ended, "Invalid or excessive input");
      if (line === "ping") {
        const timing = hostTiming.get(host.socket);
        const hostRttMs = !viewer.pending && timing?.measured !== undefined && performance.now() - timing.measured < 2 * HEARTBEAT_MS ? timing.rtt : undefined;
        return socket.send(JSON.stringify({ pong: true, hostRttMs }));
      }
      // Nothing reaches the host before the owner approves, and waiting is not activity.
      if (viewer.pending) return;
      // Whether the tab is in front. Not input: it neither counts as activity nor needs input permission.
      if (line === "focus 0" || line === "focus 1") {
        const front = line === "focus 1";
        viewer.away = front ? undefined : viewer.away ?? now;
        if (front && viewer.throttled) {
          // Back in front: the full quality returns at once, not at the next check.
          viewer.throttled = false;
          applyTune(host, viewer);
          socket.send(JSON.stringify({ throttled: false }));
        }
        return;
      }
      // The quality the viewer wants now, held to what the stream started with and not more than about four times
      // a second. Any session may ask: it can only lower the stream. Old hosts ignore it (health `liveTune`).
      if (line.startsWith("tune ")) {
        const tune = readTune(line, viewer.ceiling);
        if (!tune || (viewer.lastTune !== undefined && now - viewer.lastTune < 250)) return;
        viewer.lastTune = now;
        viewer.tune = tune;
        return applyTune(host, viewer);
      }
      if (line === "stats") {
        // The stats overlay polls the engine (engine README, "Stream statistics"). Owner only, at most about once a
        // second, and not activity. Hosts and engines that don't answer simply leave the overlay's host rows empty.
        if (support || !viewer.primary || (viewer.lastStats !== undefined && now - viewer.lastStats < 900)) return;
        viewer.lastStats = now;
        return host.socket.send(JSON.stringify({ op: "stats", id }));
      }
      // The owner switching the host's virtual display: only a mode the host offers, only when the stream may switch
      // displays, and not more than every two seconds. The host checks its own opt-in, the lock and the permission again.
      if (line.startsWith("virtual ")) {
        const virtual = /^virtual (off|on (\S+))$/.exec(line);
        const offer = host.health?.virtualDisplay;
        if (!viewer.primary || !viewer.caps.displays || !offer) return;
        if (virtual) {
          if (offer.state === "unavailable" || (virtual[2] !== undefined && !offer.modes.includes(virtual[2]))) return;
        } else if (!line.startsWith("virtual edit ") || !canEdit(line.slice(13), offer)) return;
        if (viewer.lastVirtual && now - viewer.lastVirtual < 2000) return;
        viewer.lastVirtual = now;
        activity(viewer.owner, viewer.user, "Session", !virtual ? "Display change requested" : virtual[2] ? `Virtual display turned on at ${virtual[2]}` : "Virtual display turned off", viewer.device, viewer.deviceId, viewer.ip);
        viewer.lastInput = now;
        return host.socket.send(JSON.stringify({ op: "input", id, line }));
      }
      // Elevated keys are strong and rare: they are checked against the account file now, not the last snapshot, so a
      // revocation is felt on the very next key.
      if (line === "attention" && !permitted(host, viewer)) return;
      const selection = /^display (-1|0|[1-9][0-9]?)$/.exec(line);
      if (selection) {
        if (!viewer.caps.displays) return;
        const displayId = Number(selection[1]);
        if (!host.health || (displayId !== -1 && !host.health.monitors.some(m => m.id === displayId))) return;
        if (viewer.lastSwitch && now - viewer.lastSwitch < 500) return;
        viewer.lastSwitch = now;
      } else if (!allowedInput(viewer.access, line, viewer.caps.elevated) || !permitsLine(viewer.caps, line)) {
        // Input already in flight when the viewer chose a lower level must not end the stream.
        if (now < (viewer.inputGraceUntil ?? 0)) return;
        return stop(host, Close.ended, "Input denied");
      }
      viewer.lastInput = now;
      host.socket.send(JSON.stringify({ op: "input", id, line }));
    });
    if (support) {
      viewer.pending = { codec, options, displayId: -1, expires: Math.min(until, now + consentMs) };
      socket.send(JSON.stringify({ pending: "approval" }));
      host.socket.send(JSON.stringify({ op: "support-request", id, access, viewer: person.name }));
      return;
    }
    const approved = resumed?.approved && rank(resumed.approved) >= rank(access);
    viewer.approved = approved ? resumed?.approved : undefined;
    if (policy(d, deviceId).requireApproval && !admin && !approved) {
      viewer.pending = { codec, options, displayId: device.settings.displayId ?? -1, expires: now + APPROVAL_MS };
      activity(viewer.owner, memberLabel(d, person.id), "User", `Approval requested for ${access} access`, device.name, deviceId, ip);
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
  // Back from being away: the held slot is theirs again.
  if (holds.get(viewer.deviceId, Date.now())?.person === viewer.person) holds.release(viewer.deviceId);
  try {
    if (!viewer.support) beginStream(viewer.owner, viewer.id, viewer.person, viewer.user, viewer.device, viewer.started, viewer.client, viewer.access);
  } catch {
    delete host.viewer;
    return viewer.socket.close(1011, "Cannot record session");
  }
  if (!viewer.support) activity(viewer.owner, viewer.user, "Session", viewer.access === "full" ? "Session started" : `Session started with ${viewer.access} access`, viewer.device, viewer.deviceId, viewer.ip);
  if (viewer.support) supportAudit(viewer.support, "connected", viewer.ip);
  viewer.socket.send(JSON.stringify({ codec, sessionId: viewer.id, access: viewer.access, displayId, permissions: viewer.caps, liveTune: host.health?.liveTune === true }));
  host.socket.send(JSON.stringify({ op: "start", id: viewer.id, admin: viewer.admin, access: viewer.engine, options, viewer: viewer.user, permissions: viewer.caps }));
  openRelay(viewer, { id: viewer.id, viewer: viewer.socket, host: host.socket,
    // Asked for every clipboard message and file chunk: a revocation applies to the very next one, not at the next timer pass.
    allowed: () => permitted(host, viewer),
    log: text => viewer.support ? supportAudit(viewer.support, text, viewer.ip) :
      activity(viewer.owner, viewer.user, "Session", text, viewer.device, viewer.deviceId, viewer.ip) });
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

/**
 * What this stream may do right now, or undefined when it may do nothing (ended, waiting for approval, expired). Checks the
 * stream against the account file again, the same check the timer and every changing request run (check), so a clipboard
 * message, a file chunk or an elevated key is refused or the stream ended the moment permission is gone. The file is read
 * again only when it changed or a quarter of a second has passed (grants and temporary permissions also end by the clock).
 */
function permitted(host: Host, viewer: Viewer): Capabilities | undefined {
  if (host.viewer !== viewer || viewer.pending || Date.now() >= viewer.until) return undefined;
  const stamp = authStamp(), now = Date.now();
  if (!stamp || viewer.checked?.stamp !== stamp || now - viewer.checked.at >= 250) {
    try { const d = load(); check(d, host, viewer, idleLimit(d)); }
    catch { stop(host, Close.ended, "Authorization unavailable"); }
    viewer.checked = { stamp, at: now };
  }
  return host.viewer === viewer && !viewer.pending ? viewer.caps : undefined;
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

function revocationKey(hash: string) {
  return createHash("sha256").update("remote host revocation v1\0" + hash).digest("base64url");
}

function deviceRevocationKey(data: AuthData, id: string) {
  const hash = data.devices.find(device => device.id === id)?.credentialHash;
  return hash ? revocationKey(hash) : data.deviceRevocations?.[hashToken(id)];
}

function receiveRevocation(socket: WebSocket, id: string, client: string, key: string, ip: string) {
  const challenge = randomBytes(32).toString("base64url");
  const proof = (label: string) => createHmac("sha256", Buffer.from(key, "base64url"))
    .update(`${label}:${id}:${client}:${challenge}`).digest();
  const deadline = setTimeout(() => socket.terminate(), 5000).unref();
  socket.once("close", () => clearTimeout(deadline));
  socket.once("message", (message, binary) => {
    try {
      if (binary) return socket.close(1008);
      const raw = JSON.parse(message.toString())?.proof;
      if (typeof raw !== "string" || !/^[A-Za-z0-9_-]{43}$/.test(raw) ||
          !timingSafeEqual(Buffer.from(raw, "base64url"), proof("unpair"))) return socket.close(1008);
      const removed = update(data => {
        if (!data.owner || deviceRevocationKey(data, id) !== key) throw denied();
        const device = data.devices.find(device => device.id === id);
        if (!device) return;
        removeDevice(data, id);
        return { owner: data.owner.id, name: device.name };
      });
      if (removed) {
        systems.delete(id);
        activity(removed.owner, removed.name, "Pairing", "Unpaired from computer", removed.name, id, ip);
        revalidate();
      }
      socket.send(JSON.stringify({ confirmation: proof("confirmed").toString("base64url") }), () => socket.close(1000));
    } catch {
      socket.close(1011, "Unpair failed");
    }
  });
  socket.send(JSON.stringify({ challenge, proof: proof("dashboard").toString("base64url") }));
}

// This authenticated host link carries a single audit event and cannot register a streaming host.
const emergencyLockPath = "/api/host/emergency-lock";
function receiveEmergencyLock(socket: WebSocket, deviceId: string, owner: string, credentialHash: string, ip: string) {
  const deadline = setTimeout(() => socket.terminate(), 5000).unref();
  socket.once("close", () => clearTimeout(deadline));
  socket.once("message", (frame, binary) => {
    if (binary) return socket.close(Close.denied);
    try {
      const event = JSON.parse(frame.toString());
      if (event?.op !== "emergency-lock" || typeof event.id !== "string" || !/^[a-f0-9]{32}$/.test(event.id) ||
          typeof event.locked !== "boolean" || !Number.isSafeInteger(event.at) || event.at < 0 || event.at > 8.64e15)
        return socket.close(Close.denied);
      const data = load();
      const device = data.devices.find(device => device.id === deviceId);
      if (data.owner?.id !== owner || device?.credentialHash !== credentialHash) return socket.close(Close.denied);
      recordEmergencyLock(owner, deviceId, device.name, event.id, event.locked, event.at, ip);
      socket.send(JSON.stringify({ op: "emergency-lock-recorded", id: event.id }), () => socket.close());
    } catch {
      socket.close(1011, "Unable to record emergency lock event");
    }
  });
}

export function mountEngine(server: Server) {
  server.once("listening", recoverStreams);
  const desktop = new WebSocketServer({ noServer: true, maxPayload: 17 * 1024 * 1024 });
  const lockEvents = new WebSocketServer({ noServer: true, maxPayload: 1024 });
  const enrolling = new WebSocketServer({ noServer: true, maxPayload: 1024 });
  const revocations = new WebSocketServer({ noServer: true, maxPayload: 1024 });
  const viewers = new WebSocketServer({ noServer: true, maxPayload: VIEWER_MAX_PAYLOAD });
  const timer = setInterval(revalidate, 250).unref();
  const pings = heartbeat(desktop, enrolling, viewers, terminalServer, filesServer);
  server.on("close", () => {
    clearInterval(timer);
    clearInterval(pings);
    for (const socket of [...desktop.clients, ...lockEvents.clients, ...enrolling.clients, ...revocations.clients, ...viewers.clients, ...terminalServer.clients, ...filesServer.clients]) socket.terminate();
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
      if (url === "/api/support-preview") {
        checkSameOrigin(req);
        if (enrolling.clients.size >= enrollLimits.total) return reject("429 Too Many Requests");
        enrolling.handleUpgrade(req, socket, head, ws => {
          ws.on("error", () => ws.terminate());
          const timer = setTimeout(() => ws.terminate(), HELLO_MS).unref();
          ws.once("close", () => clearTimeout(timer));
          ws.once("message", (data, binary) => {
            clearTimeout(timer);
            try {
              const preview = !binary && supportPreview(data.toString());
              ws.send(JSON.stringify(preview || null), () => ws.close(1000));
            } catch { ws.close(1011); }
          });
        });
        return;
      }
      // Host apps are not browsers: refuse anything a web page could open.
      if (url === "/api/enroll" || url === "/api/host" || url === "/api/host/revoke" || url === emergencyLockPath) {
        if (req.headers.origin || req.headers.cookie) return reject();
      }
      if (url === "/api/host/revoke") {
        const id = req.headers["x-remote-device"], challenge = req.headers["x-remote-challenge"];
        if (typeof id !== "string" || !/^[a-f0-9]{32}$/.test(id) ||
            typeof challenge !== "string" || !/^[A-Za-z0-9_-]{43}$/.test(challenge)) return reject("401 Unauthorized");
        const data = load();
        const key = data.owner && deviceRevocationKey(data, id);
        if (!key) return reject("401 Unauthorized");
        revocations.handleUpgrade(req, socket, head, ws => {
          ws.on("error", () => ws.terminate());
          receiveRevocation(ws, id, challenge, key, clientAddress(req));
        });
        return;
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
      if (url === "/api/host" || url === emergencyLockPath) {
        const deviceId = req.headers["x-remote-device"];
        const auth = req.headers.authorization ?? "";
        const credential = auth.startsWith("Bearer ") ? auth.slice(7) : "";
        if (typeof deviceId !== "string" || !/^[a-f0-9]{32}$/.test(deviceId) || !/^[A-Za-z0-9_-]{43}$/.test(credential)) return reject("401 Unauthorized");
        const d = load();
        const support = url === "/api/host" ? supportDevice(deviceId) : undefined;
        if (support && (support.socket || support.claimUntil <= Date.now() || !visibleSupport(d, support.helper, support)))
          return reject("401 Unauthorized");
        const device = support ?? d.devices.find(x => x.id === deviceId);
        // Only this answer makes a host app forget its credential. An account file without an owner (wrong path,
        // fresh install) says nothing about the device, so hosts keep their credential and retry.
        if (!d.owner || !device || !credentialMatches(device.credentialHash, credential))
          return reject("401 Unauthorized", d.owner ? "X-Remote-Credential: revoked\r\n" : "");
        if (support && req.headers["x-remote-support"] === "deny") {
          supportAudit(support, "denied", clientAddress(req));
          endSupport(support);
          return reject();
        }
        (url === emergencyLockPath ? lockEvents : desktop).handleUpgrade(req, socket, head, ws => {
          ws.on("error", () => ws.terminate());
          const ip = clientAddress(req);
          if (url === emergencyLockPath) receiveEmergencyLock(ws, deviceId, d.owner!.id, device.credentialHash!, ip);
          else register(ws, deviceId, d.owner!.id, device.name, device.credentialHash!, ip, support);
        });
        return;
      }
      if (pendingApproval(load(), session(req))) return reject();
      // The owner's terminal (terminal.ts): same origin and the owner's session, checked there.
      if (terminalUpgrade(req, socket, head, reject)) return;
      // The file manager (files.ts): same origin and a signed-in session, then access checked there.
      if (filesUpgrade(req, socket, head, reject)) return;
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

/** The Owner, for everyone. Members see the name and username. */
function ownerRow(d: AuthData, you: boolean, lastActive?: string) {
  const o = d.owner!;
  const base = { id: ownerUserId(d), accountId: ownerUserId(d), primaryOwner: true, name: o.name, username: o.username, initials: initial(o.name), role: "Owner", you };
  if (!you) return base;
  return { ...base, lastActive,
    methods: [d.password && "Password", d.passkeys.some(p => p.kind !== "key") && "Passkey", d.passkeys.some(p => p.kind === "key") && "Security key", d.totp && "Authenticator"].filter(Boolean).join(", ") };
}

const grantStatus = (g: Grant) => !active(g) ? "Expired" : g.accepted ? "Active" : g.pendingApproval ? "Awaiting approval" : "Invited";

/** Invited people, one row each with their access per device. Unclaimed links are a row each. `only` limits it to one account, by id. */
function people(d: AuthData, only: string | undefined, lastSignIn: Map<string, string>) {
  const groups = new Map<string, Grant[]>();
  for (const g of d.grants) {
    if (only !== undefined && g.userId !== only) continue;
    const key = g.userId ? "user " + g.userId : "link " + (g.invite ?? g.id);
    groups.set(key, [...groups.get(key) ?? [], g]);
  }
  return [...groups.values()].map(list => {
    const userId = list[0]!.userId;
    const account = memberAccount(d, userId);
    const username = account?.username ?? "";
    const role: Role = userId ? roleOf(d, userId) : list[0]!.role ?? "User";
    const end = userId ? accessEnd(d, userId) : null;
    // A grant with no device only keeps a person listed after their last device was removed (keepPeople).
    const grants = list.filter(g => g.deviceId || list.every(other => !other.deviceId)).map(g => ({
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
      ...single, accountId: userId || "link " + (list[0]!.invite ?? list[0]!.id),
      canChangeRole: !!userId && (!!account || list.some(g => g.accepted)), id: single?.id ?? (userId ? "person " + userId : "link " + (list[0]!.invite ?? list[0]!.id)), username,
      initials: initial(account?.name || username), name: account?.name || username || "Unclaimed invitation",
      role, helpOthers: account?.helpOthers === true,
      // When access ends, and for a person not yet approved the hours it will last from approval.
      expiresAt: end === null ? null : new Date(end).toISOString(), pendingHours: userId ? accessHours(d, userId) : list[0]!.hours,
      allDevices: list.some(g => g.allDevices) || role === "Admin",
      methods: userId ? [account?.password && "Password", account?.passkeys?.some(p => p.kind !== "key") && "Passkey",
        account?.passkeys?.some(p => p.kind === "key") && "Security key", account?.totp && "Authenticator"].filter(Boolean).join(", ") || "None" : "",
      you: only !== undefined, status, lastActive: userId ? lastSignIn.get(userId) : undefined, grants,
    };
  }).sort((a, b) => a.name.localeCompare(b.name));
}

/** The row a grant belongs to: one person by account id, or one unclaimed link. */
const personKey = (g: Grant) => g.userId ? "user " + g.userId : "link " + (g.invite ?? g.id);

/**
 * Removing a device must not remove the people who had access to it. Someone left with no grant at all keeps one with no
 * device (deviceId ""): their account stays, with an empty device list, and a person with access to all devices keeps
 * that scope for the next one (grantAllDevices). Unclaimed links to a single device are not people and go with it.
 */
function keepPeople(d: AuthData, id: string) {
  const elsewhere = new Set(d.grants.filter(g => g.deviceId !== id).map(personKey));
  const kept = new Map<string, Grant>();
  for (const g of d.grants) {
    if (g.deviceId !== id || elsewhere.has(personKey(g)) || kept.has(personKey(g))) continue;
    if (g.userId || g.allDevices) kept.set(personKey(g), g);
  }
  for (const g of kept.values()) d.grants.push({ ...g, deviceId: "" });
}

/**
 * A new computer is given to everyone who has access to all devices (Admins always do), with the access, permissions
 * and end they already have, and the grant with no device that kept their place is replaced. Called inside the update
 * that saves the device.
 */
function grantAllDevices(d: AuthData, deviceId: string) {
  const groups = new Map<string, Grant>();
  for (const g of d.grants) if (g.allDevices && g.deviceId !== deviceId && !groups.has(personKey(g))) groups.set(personKey(g), g);
  for (const [key, template] of groups) {
    d.grants = d.grants.filter(g => !(g.deviceId === "" && personKey(g) === key));
    d.grants.push({ ...template, id: randomBytes(16).toString("hex"), deviceId, permissions: { ...template.permissions } });
  }
}

function removeDevice(d: AuthData, id: string) {
  const hash = d.devices.find(device => device.id === id)?.credentialHash;
  if (hash) (d.deviceRevocations ??= {})[hashToken(id)] = revocationKey(hash);
  keepPeople(d, id);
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
  if (!d.owner || !administrator(d, token)) throw denied();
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
    if (!d.owner || !administrator(d, token)) throw denied();
    requireStepUp(d, token);
    d.devices.push({ id, credentialHash: hashToken(credential), name, type: entry.type, settings: deviceDefaults(d.server) });
    grantAllDevices(d, id);
    return d.owner;
  });
  activity(owner.id, owner.name, "Pairing", "Device paired", name, id, clientAddress(req));
  enrollments.delete(digest);
  entry.socket.send(JSON.stringify({ op: "enrolled", deviceId: id, credential }), () => entry.socket.close(1000));
  return { id, name };
}

export const deviceRoutes: Routes = {
  ...supportRoutes({ newCode, setupCode, normalizeCode }),
  "GET /api/dashboard": async (req, res) => {
    const d = load();
    const token = session(req);
    const account = identity(token, d);
    if (!account || !d.owner) throw denied();
    const owner = !!administrator(d, token);
    const { history, events, lastSeen, lastSignIn } = records(d.owner.id, owner ? undefined : account.id,
      account.id === ownerUserId(d) ? undefined : account.id);
    const support = supportDevices(d, account.id);
    const devices = [...d.devices, ...support].flatMap(dev => {
      const temporary = "kind" in dev ? dev as SupportDevice : undefined;
      const maximum = temporary?.mode ?? accessFor(d, token, dev.id);
      if (!maximum) return [];
      const access = localMode(maximum, hosts.get(dev.id)?.health?.localAllow);
      const host = hosts.get(dev.id);
      const online = host?.socket.readyState === WebSocket.OPEN && (!temporary || !!host.health);
      // Members see whether the host is on and its monitors; load, uptimes, codecs and local limits are the owner's.
      const health = !online || !host.health ? undefined : owner ? host.health : { enabled: host.health.enabled, monitors: host.health.monitors, liveTune: host.health.liveTune } as Health;
      const system = systems.get(dev.id);
      const hw = owner ? system?.hardware : undefined;
      const details = [["CPU", hw?.processor], ["GPU", hw?.graphics], ["Memory", hw?.ramMiB ? (hw.ramMiB / 1024).toFixed(1) + " GiB" : undefined],
        ["Engine revision", hw?.engine?.slice(0, 12)], ["Connection", online ? "Dashboard relay" : undefined]].filter(([, value]) => value);
      // Fields nobody has reported stay empty, and the pages hide them. Streams always pass through this dashboard.
      return [{ id: dev.id, type: dev.type, name: dev.name,
        support: temporary && { helper: temporary.helperName, expiresAt: temporary.expiresAt, canConnect: temporary.helper === account.id }, organization: owner ? dev.organization : undefined, access, accountAccess: maximum,
        permissions: sessionCaps(d, token, dev.id, access), terminal: mayTerminal(d, token, dev.id),
        // Whether this person's account includes file transfer on the device, whatever its privacy settings say now.
        fileTransfer: !temporary && permissionsFor(d, token, dev.id).files, policy: policy(d, dev.id), settings: dev.settings,
        status: !online ? "offline" : host.viewer || holds.get(dev.id, Date.now()) ? "connected" : "online", needsPairing: !dev.credentialHash, health,
        // Every viewer sees what kind each display is and where it sits, so they can group and arrange them. The
        // owner-only virtual display offer is not part of it.
        displays: health && host?.health ? viewDisplays(host.health.monitors, host.health.virtualDisplay?.screens).map(d => ({ ...d, resolution: `${d.width} x ${d.height}` })) : undefined,
        os: system?.os ?? "", host: system?.version ? "Remote " + system.version : "", pinned: false, address: "",
        lastUsed: online ? new Date(host.seen).toISOString() : lastSeen.get(dev.id) ?? "",
        path: "Relayed", details, activity: events.filter(e => e.deviceId === dev.id).slice(0, 10).map(e => [e.text, e.time]) }];
    });
    const users = [ownerRow(d, account.id === ownerUserId(d), lastSignIn.get(ownerUserId(d))), ...people(d, owner ? undefined : account.id, lastSignIn).map(u => ({ ...u, you: u.accountId === account.id }))];
    // A device held for someone whose tab went away still has their session: it is listed, marked `held`, so an
    // administrator can see and take it over (connecting names its id) and the person can end it.
    const parked = d.devices.flatMap(dev => {
      const h = holds.get(dev.id, Date.now());
      const kept = h && !hosts.get(dev.id)?.viewer ? heldViewers.get(h.sessionId) : undefined;
      return kept ? [kept] : [];
    });
    // Everyone sees who is connected, including an Admin or the Owner, with their role. Whether this person may end a
    // session is decided here, and again when they try (DELETE /api/sessions/:id). Another person's address and client
    // are for Admins and the Owner.
    const myRole = roleOf(d, account.id);
    const sessions = [...[...hosts.values()].map(h => h.viewer), ...parked].flatMap(v => {
      if (!v || v.support && !visibleSupport(d, account.id, v.support)) return [];
      const person = identity(v.token, d);
      if (!person) return [];
      const their = roleOf(d, person.id);
      const mine = person.id === account.id;
      return [{ username: person.username, id: v.id, userId: person.id, deviceId: v.deviceId, user: person.name, initials: person.name[0],
        role: their, client: owner || mine ? v.client : "", ip: owner || mine ? v.ip : "", minutes: Math.floor((Date.now() - v.started) / 60000),
        since: new Date(v.started).toISOString(), access: v.access, permissions: v.caps, pending: !!v.pending, held: parked.includes(v) || undefined,
        canDisconnect: mayDisconnect(myRole, their, mine) }];
    });
    const up = Math.floor(process.uptime());
    const services = [{ id: "dashboard", name: "Remote", status: "running", version: config.version,
      uptime: Math.floor(up / 3600) + "h " + Math.floor(up / 60) % 60 + "m " + up % 60 + "s" }];
    const permanent = devices.filter(dev => !dev.support);
    const hostInfo = [["Registered devices", String(permanent.length)], ["Online devices", String(permanent.filter(dev => dev.status !== "offline").length)],
      ["Active sessions", String(sessions.length)]];
    const temporary = overrideRows(d, owner ? undefined : account.id);
    send(res, 200, { devices, mayHelp: mayHelp(d, account.id), users, sessions, overrides: temporary, history, events, services, hostInfo, me: selfView(d, account, token),
      personal: preferences(d, account), ...(owner ? { server: d.server } : {}) });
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
  // Add device's code for Remote Host to enter. A new one replaces the last; closing the dialog withdraws it.
  "POST /api/devices/codes": async (req, res) => {
    const token = session(req) ?? "";
    requireOwner(token);
    // Whoever enters the code pairs a computer: a fresh proof first, as for entering the computer's code.
    requireStepUp(load(), token);
    const code = newCode();
    // With its own certificate, this server can pair hosts that can't verify it (pinnedRedeem), and offers a link that
    // carries the pin, and the pin's fingerprint to compare with the host's. The pin is public; the code is not, and stays in memory only (see `issued`).
    const pin = serverPin();
    const id = randomBytes(16).toString("hex");
    issued = { id, digest: hashToken(code), until: Date.now() + CODE_MS, ...(pin ? { code } : {}) };
    const link = pin ? pairLink(config.origin, formatCode(code), pin) : undefined;
    send(res, 201, { id, code: setupCode(config.origin, code), expiresIn: CODE_MS / 1000,
      ...(pin && link ? { pin, fingerprint: pinFingerprint(pin), link } : {}) });
  },
  "GET /api/devices/codes/:id": async (req, res, params) => {
    requireOwner(session(req) ?? "");
    const now = Date.now();
    if (issued && issued.id === params.id && issued.until > now) {
      send(res, 200, { status: "waiting" });
    } else if (issuedResult && issuedResult.id === params.id && issuedResult.until > now) {
      const deviceId = issuedResult.deviceId;
      send(res, 200, deviceId ? { status: "added", deviceId } : { status: "failed" });
    } else {
      send(res, 200, { status: "expired" });
    }
  },
  "DELETE /api/devices/codes/:id": async (req, res, params) => {
    requireOwner(session(req) ?? "");
    if (issued?.id === params.id) issued = undefined;
    send(res, 204);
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
      const person = administrator(d, session(req));
      if (!device || !person) throw denied();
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
      if (!device || !d.owner || !administrator(d, session(req))) throw denied();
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
      if (!d.owner || !administrator(d, session(req))) throw denied();
      const next = checkedSettings("global", settings);
      // A longer grace period weakens every step-up, so it needs one itself.
      if (reverifyMinutes({ server: next }) > reverifyMinutes(d)) requireStepUp(d, session(req));
      d.server = next;
    });
    send(res, 204);
  },
  // Whether this session may do something on the device now. The page asks before it opens a terminal or the file manager,
  // starts a transfer, uses the clipboard, sends elevated keys or changes the access of a stream, and does nothing when the
  // answer is no. The server enforces every one of these again on the request, the socket and each message; this only lets
  // the page know first. With ?action=terminal|files|clipboard|elevated|input the answer is 204 or 403; without it, the
  // whole picture.
  "GET /api/devices/:id/allowed": async (req, res, params, url) => {
    const d = load();
    const token = session(req);
    const person = identity(token, d);
    if (!person || !d.owner || pendingApproval(d, token)) throw denied();
    const max = accessFor(d, token, params.id!);
    if (!max) throw denied();
    const access = localMode(max, hosts.get(params.id!)?.health?.localAllow);
    const caps = sessionCaps(d, token!, params.id!, access);
    const table = { terminal: mayTerminal(d, token, params.id!), files: caps.files && !filesDenied(d, token, params.id!), clipboard: caps.clipboard,
      elevated: caps.elevated, input: caps.input };
    const action = url.searchParams.get("action");
    if (action === null) return send(res, 200, { access, maxAccess: max, permissions: caps, ...table });
    if (!(action in table)) throw new HttpError(400, "Unknown action.");
    if (!table[action as keyof typeof table]) throw new HttpError(403, "Your account doesn't allow this on this device any more.");
    send(res, 204);
  },
  "POST /api/sessions/:id/access": async (req, res, params) => {
    const body = await jsonBody<{ level?: unknown }>(req);
    const level = body?.level;
    if (!isAccess(level)) throw new HttpError(400, "Choose an access level.");
    const d = load();
    const token = session(req);
    const host = [...hosts.values()].find(h => h.viewer?.id === params.id);
    const v = host?.viewer;
    if (!token || !host || !v || v.pending || v.token !== token || identity(token, d)?.id !== v.person) throw denied();
    if (v.support) throw denied();
    const max = maxAccess(d, token, v.deviceId);
    if (!max || d.server.native_host_enabled === false ||
        rank(level) > rank(localMode(max, host.health?.localAllow))) throw denied();
    if (!host.health?.liveAccess) throw new HttpError(409, "Update Remote on the host first.");
    if (rank(level) > rank(v.access)) {
      if (administrator(d, token)) requireStepUp(d, token);
      else if (policy(d, v.deviceId).requireApproval && (!v.approved || rank(level) > rank(v.approved)))
        throw new HttpError(403, "Reconnect to request approval for this level.");
    }
    if (level !== v.access) {
      const caps = sessionCaps(d, token, v.deviceId, level);
      const engine = engineMode(level, caps);
      const until = Math.min(d.sessions[hashToken(token)]!.expiresAt, accessUntil(d, token, v.deviceId, level));
      if (until <= Date.now() || host.socket.readyState !== WebSocket.OPEN || v.socket.readyState !== WebSocket.OPEN) throw denied();
      v.inputGraceUntil = rank(level) < rank(v.access) ? Date.now() + 1500 : undefined;
      Object.assign(v, { admin: !!administrator(d, token), access: level, engine, caps, until, lastInput: Date.now() });
      host.socket.send(JSON.stringify({ op: "access", id: v.id, admin: v.admin, access: engine, permissions: caps }));
      v.socket.send(JSON.stringify({ access: level, permissions: caps }));
      activity(v.owner, v.user, "User", "Changed session access to " + level, v.device, v.deviceId, clientAddress(req));
    }
    send(res, 204);
  },
  // A person may end their own sessions from any of their browsers. Someone else's is ended, or refused, by the Owner
  // (anyone's) or an Admin (a User's). A User can end no one else's, and nobody ends the Owner's but the Owner.
  "DELETE /api/sessions/:id": async (req, res, params) => {
    const d = load();
    const you = identity(session(req), d);
    const myRole = you ? roleOf(d, you.id) : "User";
    const host = [...hosts.values()].find(h => h.viewer?.id === params.id);
    const v = host?.viewer;
    // A held session (its tab was away) has no stream to stop: ending it frees the device.
    const heldOn = !v && you ? d.devices.find(x => holds.get(x.id, Date.now())?.sessionId === params.id) : undefined;
    if (heldOn) {
      const h = holds.get(heldOn.id, Date.now())!;
      const heldBy = heldViewers.get(h.sessionId);
      if (!mayDisconnect(myRole, heldBy ? sessionRole(d, heldBy.token) ?? "User" : "User", h.person === you!.id)) throw denied();
      holds.release(heldOn.id);
      activity(h.owner, you!.name, "Session", h.person === you!.id ? "Ended a held session" : `Ended ${h.user}'s held session`, h.device, heldOn.id, clientAddress(req));
      return send(res, 204);
    }
    if (!host || !v || !you) throw denied();
    if (v.support && !visibleSupport(d, you.id, v.support)) throw denied();
    const own = v.token === session(req) || identity(v.token, d)?.id === you.id;
    if (!mayDisconnect(myRole, sessionRole(d, v.token) ?? "User", own)) throw denied();
    if (own) stop(host, Close.ended, "Ended by viewer");
    else {
      const pending = !!v.pending;
      const person = identity(v.token, d);
      const label = person ? memberLabel(d, person.id) : v.user;
      const now = Date.now();
      for (const [key, until] of denials) if (until <= now) denials.delete(key);
      if (pending) denials.set(v.person + ":" + v.deviceId, now + DENIAL_COOLDOWN_MS);
      stop(host, pending ? Close.denied : Close.ended, pending ? "Approval denied" : "Ended by administrator");
      if (!v.support) activity(d.owner!.id, you.name, "User", pending ? `Denied ${label} access` : `Ended ${label}'s session`, v.device, v.deviceId, clientAddress(req));
    }
    send(res, 204);
  },
  "POST /api/sessions/:id/approve": async (req, res, params) => {
    const d = load();
    if (!d.owner || !administrator(d, session(req))) throw denied();
    const host = [...hosts.values()].find(h => h.viewer?.id === params.id);
    const v = host?.viewer;
    if (!host || !v?.pending || v.support) throw new HttpError(404, "That request is no longer waiting.");
    // Checked again now: access may have changed while the request waited.
    check(d, host, v, idleLimit(d));
    if (host.viewer !== v || !v.pending) throw new HttpError(409, "That request ended before it was approved.");
    v.approved = v.access;
    const label = memberLabel(d, identity(v.token, d)!.id);
    activity(d.owner.id, identity(session(req), d)?.name ?? d.owner.name, "User", `Approved ${label} with ${v.access} access`, v.device, v.deviceId, clientAddress(req));
    begin(host, v, v.pending.codec, v.pending.options, v.pending.displayId);
    send(res, 204);
  },
};

export const memberDevices = new Set(["POST /api/support", "GET /api/support/:id", "DELETE /api/support/:id", "POST /api/sessions/:id/access", "GET /api/dashboard", "DELETE /api/sessions/:id", "GET /api/devices/:id/allowed"]);
