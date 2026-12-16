// Who may do what on a device, apart from who may administer Remote.
// The owner administers Remote whatever mode they stream in. A stream's mode is chosen per session and is
// never above the person's current maximum: their grant, raised by an active temporary override.
// Device privacy restricts every session on the device, the owner's included.
// Policies and overrides live in the account file beside the grants, so the reset CLI and revocation see them.
import { randomBytes } from "node:crypto";
import type { IncomingMessage } from "node:http";
import { cookies, HttpError, jsonBody, send, text, type Routes } from "./http.ts";
import { active, identity, requireStepUp, update, type Access, type AuthData, type Grant } from "./store.ts";
import { config } from "./config.ts";
import { activity, clientAddress } from "./activity.ts";

export const ACCESS: readonly Access[] = ["view", "user", "full"];
export const rank = (access: Access) => ACCESS.indexOf(access);
export const isAccess = (value: unknown): value is Access => typeof value === "string" && (ACCESS as readonly string[]).includes(value);
export const lower = (a: Access, b: Access) => (rank(a) <= rank(b) ? a : b);
const higher = (a: Access, b: Access) => (rank(a) >= rank(b) ? a : b);

/** Grant-level switches the owner sets per person and device. Missing keys take the defaults below. */
export type GrantPermissions = { clipboard?: boolean; files?: boolean; elevated?: boolean };
/** Device-wide privacy: false blocks the capability for every session on the device. */
export type Privacy = { clipboard: boolean; files: boolean; audio: boolean; elevated: boolean };
export type DevicePolicy = { requireApproval: boolean; privacy: Privacy };
export type Override = { grantId: string; id: string; email: string; deviceId: string; access?: Access; permissions?: GrantPermissions; expiresAt: number; createdAt: number };
/** What a session may do. Input covers keyboard and mouse; elevated is Ctrl+Alt+Del and other attention keys. */
export type Capabilities = { input: boolean; elevated: boolean; displays: boolean; clipboard: boolean; files: boolean; audio: boolean };

type Stored = AuthData & { policies?: Record<string, Partial<DevicePolicy>>; overrides?: Override[] };
type StoredGrant = Grant & { permissions?: GrantPermissions };

export const defaultPolicy = (): DevicePolicy => ({ requireApproval: false, privacy: { clipboard: true, files: true, audio: true, elevated: true } });
const PERMISSION_KEYS = ["clipboard", "files", "elevated"] as const;
const PRIVACY_KEYS = ["clipboard", "files", "audio", "elevated"] as const;
const MAX_OVERRIDE_MINUTES = 7 * 24 * 60;

export function policy(d: AuthData, deviceId: string): DevicePolicy {
  const raw = (d as Stored).policies?.[deviceId];
  const base = defaultPolicy();
  if (!raw) return base;
  const privacy = { ...base.privacy };
  for (const key of PRIVACY_KEYS) if (typeof raw.privacy?.[key] === "boolean") privacy[key] = raw.privacy[key];
  return { requireApproval: raw.requireApproval === true, privacy };
}

export function overrides(d: AuthData): Override[] {
  return ((d as Stored).overrides ?? []).filter(o => o.expiresAt > Date.now());
}

const isOwner = (d: AuthData, token: string | undefined) => !!d.owner && identity(token, d)?.id === d.owner.id;

export function grantFor(d: AuthData, email: string, deviceId: string): StoredGrant | undefined {
  return d.grants.find(g => g.accepted && g.deviceId === deviceId && g.email === email && active(g));
}

/** An override counts only on top of an active accepted grant, so revoking the grant ends it too. */
function overrideFor(d: AuthData, email: string, deviceId: string) {
  const grant = grantFor(d, email, deviceId);
  return grant ? overrides(d).filter(o => o.grantId === grant.id && o.email === email && o.deviceId === deviceId) : [];
}

/** The highest mode this browser session may stream in now, or undefined for none. */
export function maxAccess(d: AuthData, token: string | undefined, deviceId: string): Access | undefined {
  const person = identity(token, d);
  if (!person || !d.devices.some(device => device.id === deviceId)) return;
  if (person.id === d.owner?.id) return "full";
  const grant = grantFor(d, person.email, deviceId);
  if (!grant) return;
  return overrideFor(d, person.email, deviceId).reduce<Access>((max, o) => (o.access ? higher(max, o.access) : max), grant.access);
}

/** Recheck before forwarding any packet at the next permission deadline, including capability-only overrides. */
export function accessUntil(d: AuthData, token: string | undefined, deviceId: string, mode: Access): number {
  const person = identity(token, d);
  if (!person || person.id === d.owner?.id) return Infinity;
  const grant = grantFor(d, person.email, deviceId);
  if (!grant) return 0;
  const active = overrideFor(d, person.email, deviceId);
  if (rank(grant.access) < rank(mode) && !active.some(o => o.access && rank(o.access) >= rank(mode))) return 0;
  return active.reduce((until, o) => Math.min(until, o.expiresAt), grant.expiresAt ?? Infinity);
}

/** Capabilities of a session in `mode`. Privacy limits everyone; grant switches and overrides limit members. */
export function capabilities(d: AuthData, token: string | undefined, deviceId: string, mode: Access): Capabilities {
  const { privacy } = policy(d, deviceId);
  const person = identity(token, d);
  const control = mode !== "view";
  let granted: Required<GrantPermissions> = { clipboard: true, files: true, elevated: true };
  if (person && person.id !== d.owner?.id) {
    const grant = grantFor(d, person.email, deviceId);
    // Least privilege for files and elevated keys: only an explicit grant or override allows them.
    // Grants from before elevated keys were opt-in were given elevated: true when loaded (store.ts).
    granted = grantPermissions(grant ?? ({} as Grant));
    for (const o of overrideFor(d, person.email, deviceId)) for (const key of PERMISSION_KEYS) if (o.permissions?.[key] === true) granted[key] = true;
  }
  return {
    input: control,
    elevated: mode === "full" && granted.elevated && privacy.elevated,
    displays: true,
    clipboard: control && granted.clipboard && privacy.clipboard,
    files: control && granted.files && privacy.files,
    audio: privacy.audio,
  };
}

/** Whether one viewer line may pass, on top of the engine's own allowedInput check. */
export function permitsLine(caps: Capabilities, line: string) {
  if (line === "attention") return caps.elevated;
  return caps.input;
}

function permissionsBody(raw: unknown): GrantPermissions {
  if (raw === undefined) return {};
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) throw new HttpError(400, "Invalid permissions.");
  const out: GrantPermissions = {};
  for (const [key, value] of Object.entries(raw)) {
    if (!(PERMISSION_KEYS as readonly string[]).includes(key) || typeof value !== "boolean") throw new HttpError(400, "Unknown or invalid permission.");
    out[key as keyof GrantPermissions] = value;
  }
  return out;
}

const describe = (perms: GrantPermissions) => Object.entries(perms).map(([k, v]) => `${k} ${v ? "on" : "off"}`).join(", ");

function ownerOnly(d: AuthData, token: string | undefined) {
  if (!isOwner(d, token)) throw new HttpError(403, "Only the owner can change permissions.");
  return d.owner!;
}

/** Drop policies and overrides of a removed device, and overrides that have ended. */
export function prunePermissions(d: AuthData) {
  const s = d as Stored;
  const ids = new Set(d.devices.map(x => x.id));
  if (s.policies) for (const id of Object.keys(s.policies)) if (!ids.has(id)) delete s.policies[id];
  if (s.overrides) s.overrides = s.overrides.filter(o => ids.has(o.deviceId) && o.expiresAt > Date.now() && grantFor(d, o.email, o.deviceId)?.id === o.grantId);
}

export function grantPermissions(g: Grant): Required<GrantPermissions> {
  const own = (g as StoredGrant).permissions ?? {};
  return { clipboard: own.clipboard !== false, files: own.files === true, elevated: own.elevated === true };
}

const session = (req: IncomingMessage) => cookies(req)[config.sessionCookie];

export const permissionRoutes: Routes = {
  "PUT /api/devices/:id/policy": async (req, res, params) => {
    const body = await jsonBody<{ requireApproval: unknown; privacy: Record<string, unknown> }>(req);
    const next = defaultPolicy();
    if (body.requireApproval !== undefined && typeof body.requireApproval !== "boolean") throw new HttpError(400, "Invalid approval setting.");
    next.requireApproval = body.requireApproval === true;
    if (body.privacy !== undefined) {
      if (!body.privacy || typeof body.privacy !== "object" || Array.isArray(body.privacy)) throw new HttpError(400, "Invalid privacy settings.");
      for (const [key, value] of Object.entries(body.privacy)) {
        if (!(PRIVACY_KEYS as readonly string[]).includes(key) || typeof value !== "boolean") throw new HttpError(400, "Unknown or invalid privacy setting.");
        next.privacy[key as keyof Privacy] = value;
      }
    }
    const done = update(d => {
      const owner = ownerOnly(d, session(req));
      const device = d.devices.find(x => x.id === params.id);
      if (!device) throw new HttpError(404, "Not found.");
      const before = policy(d, device.id);
      if (body.requireApproval === undefined) next.requireApproval = before.requireApproval;
      for (const key of PRIVACY_KEYS) if (body.privacy?.[key] === undefined) next.privacy[key] = before.privacy[key];
      // Narrowing needs no fresh verification. Dropping approval or allowing a blocked capability does.
      if ((before.requireApproval && !next.requireApproval) || PRIVACY_KEYS.some(k => !before.privacy[k] && next.privacy[k]))
        requireStepUp(d, session(req));
      const s = d as Stored;
      s.policies = { ...s.policies, [device.id]: next };
      const changes = [
        before.requireApproval !== next.requireApproval && `approval ${next.requireApproval ? "required" : "not required"}`,
        ...PRIVACY_KEYS.filter(k => before.privacy[k] !== next.privacy[k]).map(k => `${k} ${next.privacy[k] ? "allowed" : "blocked"}`),
      ].filter(Boolean);
      return { owner, device, changes };
    });
    if (done.changes.length)
      activity(done.owner.id, done.owner.name, "User", "Privacy and approval changed: " + done.changes.join(", "), done.device.name, done.device.id, clientAddress(req));
    send(res, 204);
  },
  "PUT /api/grants/:id/permissions": async (req, res, params) => {
    const perms = permissionsBody(await jsonBody(req));
    const done = update(d => {
      const owner = ownerOnly(d, session(req));
      const grant = d.grants.find(g => g.id === params.id) as StoredGrant | undefined;
      if (!grant) throw new HttpError(404, "Not found.");
      const current = grantPermissions(grant);
      if (PERMISSION_KEYS.some(k => perms[k] === true && !current[k])) requireStepUp(d, session(req));
      grant.permissions = { ...grant.permissions, ...perms };
      return { owner, grant, device: d.devices.find(x => x.id === grant.deviceId) };
    });
    if (Object.keys(perms).length)
      activity(done.owner.id, done.owner.name, "User", `Permissions changed for ${done.grant.email || "an unclaimed invitation"}: ${describe(perms)}`,
        done.device?.name ?? "", done.grant.deviceId, clientAddress(req));
    send(res, 204);
  },
  "POST /api/overrides": async (req, res) => {
    const body = await jsonBody<{ deviceId: unknown; email: unknown; access: unknown; permissions: unknown; minutes: unknown }>(req);
    const email = text(body.email).toLowerCase();
    const deviceId = text(body.deviceId);
    const minutes = body.minutes;
    if (body.access !== undefined && !isAccess(body.access)) throw new HttpError(400, "Choose an access level.");
    if (typeof minutes !== "number" || !Number.isInteger(minutes) || minutes < 1 || minutes > MAX_OVERRIDE_MINUTES)
      throw new HttpError(400, "Choose a duration from 1 minute to 7 days.");
    const permissions = permissionsBody(body.permissions);
    if (!body.access && !Object.values(permissions).some(Boolean)) throw new HttpError(400, "Choose what to grant.");
    const done = update(d => {
      const owner = ownerOnly(d, session(req));
      const device = d.devices.find(x => x.id === deviceId);
      const grant = device && grantFor(d, email, device.id);
      if (!device || !grant) throw new HttpError(400, "Overrides add to an active grant. Invite this person to the device first.");
      if (body.access && rank(body.access as Access) <= rank(grant.access) && !Object.values(permissions).some(Boolean))
        throw new HttpError(400, "That person already has this access.");
      // An override only ever adds access.
      requireStepUp(d, session(req));
      const now = Date.now();
      const entry: Override = { grantId: grant.id, id: randomBytes(12).toString("hex"), email, deviceId: device.id, createdAt: now, expiresAt: now + minutes * 60_000,
        ...(body.access ? { access: body.access as Access } : {}), ...(Object.keys(permissions).length ? { permissions } : {}) };
      prunePermissions(d);
      const s = d as Stored;
      s.overrides = [...s.overrides ?? [], entry];
      return { owner, device, entry };
    });
    const what = [done.entry.access && done.entry.access + " access", done.entry.permissions && describe(done.entry.permissions)].filter(Boolean).join(", ");
    activity(done.owner.id, done.owner.name, "User", `Temporary permission for ${email} for ${minutes} min: ${what}`, done.device.name, done.device.id, clientAddress(req));
    send(res, 201, { id: done.entry.id, expiresAt: new Date(done.entry.expiresAt).toISOString() });
  },
  "DELETE /api/overrides/:id": async (req, res, params) => {
    const done = update(d => {
      const owner = ownerOnly(d, session(req));
      const s = d as Stored;
      const entry = s.overrides?.find(o => o.id === params.id);
      if (!entry) throw new HttpError(404, "Not found.");
      s.overrides = s.overrides!.filter(o => o !== entry);
      return { owner, entry, device: d.devices.find(x => x.id === entry.deviceId) };
    });
    activity(done.owner.id, done.owner.name, "User", `Temporary permission for ${done.entry.email} revoked`, done.device?.name ?? "", done.entry.deviceId, clientAddress(req));
    send(res, 204);
  },
};

/** Overrides in the dashboard snapshot: all for the owner, a member's own otherwise. */
export function overrideRows(d: AuthData, email: string | undefined) {
  return overrides(d).filter(o => email === undefined || o.email === email).map(o => ({
    id: o.id, email: o.email, deviceId: o.deviceId, device: d.devices.find(x => x.id === o.deviceId)?.name, access: o.access,
    permissions: o.permissions, expires: new Date(o.expiresAt).toISOString(), active: grantFor(d, o.email, o.deviceId)?.id === o.grantId,
  }));
}
