// Who may do what on a device, apart from who may administer Remote.
// There are three roles. The Owner and Admins have every permission on every device, including devices paired later.
// A User has Control or View only, and extra permissions the Owner or an Admin turns on one by one: clipboard sync, file
// transfers and the terminal. Elevated keys require an administrator. File transfers and the terminal need Control: on a View only
// grant the server refuses them when they are set, and ignores them when they are stored. Only the Owner changes an Admin's role. A stream's mode is chosen per
// session and is never above the person's current maximum: their grant, raised by an active temporary override.
// Device privacy restricts every session on the device, the Owner's included.
// Policies and overrides live in the account file beside the grants, so the reset CLI and revocation see them.
import { randomBytes } from "node:crypto";
import type { IncomingMessage } from "node:http";
import { cookies, HttpError, jsonBody, send, text, type Routes } from "./http.ts";
import {
  accessEnd, active, administrator, identity, memberAccount, ownerUserId, pendingApproval, requireStepUp, roleOf, setAccessEnd, update, usernameOf,
  type Access, type AuthData, type Grant, type MemberRole, type Role,
} from "./store.ts";
import { config } from "./config.ts";
import { activity, clientAddress } from "./activity.ts";

export const ACCESS: readonly Access[] = ["view", "user", "full"];
export const rank = (access: Access) => ACCESS.indexOf(access);
export const isAccess = (value: unknown): value is Access => typeof value === "string" && (ACCESS as readonly string[]).includes(value);
export const lower = (a: Access, b: Access) => (rank(a) <= rank(b) ? a : b);
const higher = (a: Access, b: Access) => (rank(a) >= rank(b) ? a : b);

/** The extra permissions of a User, set per person and device. Every one is off until it is turned on. */
export type GrantPermissions = { clipboard?: boolean; files?: boolean; elevated?: boolean; terminal?: boolean };
/** Device-wide privacy: false blocks the capability for every session on the device. */
export type Privacy = { clipboard: boolean; files: boolean; audio: boolean; elevated: boolean };
export type DevicePolicy = { requireApproval: boolean; privacy: Privacy };
export type Override = { grantId: string; id: string; userId: string; deviceId: string; access?: Access; permissions?: GrantPermissions; expiresAt: number; createdAt: number };
/** What a session may do. Input covers keyboard and mouse; elevated is Ctrl+Alt+Del and other attention keys. */
export type Capabilities = { input: boolean; elevated: boolean; displays: boolean; clipboard: boolean; files: boolean; audio: boolean };

type Stored = AuthData & { policies?: Record<string, Partial<DevicePolicy>>; overrides?: Override[] };
type StoredGrant = Grant & { permissions?: GrantPermissions };

export const defaultPolicy = (): DevicePolicy => ({ requireApproval: false, privacy: { clipboard: true, files: true, audio: true, elevated: true } });
export const PERMISSION_KEYS = ["clipboard", "files", "elevated", "terminal"] as const;
const PRIVACY_KEYS = ["clipboard", "files", "audio", "elevated"] as const;
const MAX_OVERRIDE_MINUTES = 7 * 24 * 60;
const ALL_PERMISSIONS: Required<GrantPermissions> = { clipboard: true, files: true, elevated: true, terminal: true };
/** The permissions that act on the computer beyond watching it: they need Control. */
export const NEEDS_CONTROL = ["files", "elevated", "terminal"] as const;
/** The longest a person's access may be set to run: a year. */
const MAX_ACCESS_MINUTES = 365 * 24 * 60;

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

export function grantFor(d: AuthData, userId: string, deviceId: string): StoredGrant | undefined {
  return userId ? d.grants.find(g => g.accepted && g.deviceId === deviceId && g.userId === userId && active(g)) : undefined;
}

/** An override counts only on top of an active accepted grant, so revoking the grant ends it too. */
function overrideFor(d: AuthData, userId: string, deviceId: string) {
  const grant = grantFor(d, userId, deviceId);
  return grant ? overrides(d).filter(o => o.grantId === grant.id && o.userId === userId && o.deviceId === deviceId) : [];
}

/** The highest mode this browser session may stream in now, or undefined for none. */
export function maxAccess(d: AuthData, token: string | undefined, deviceId: string): Access | undefined {
  const person = identity(token, d);
  if (!person || pendingApproval(d, token) || !d.devices.some(device => device.id === deviceId)) return;
  if (administrator(d, token)) return "full";
  const grant = grantFor(d, person.id, deviceId);
  if (!grant) return;
  return lower("user", overrideFor(d, person.id, deviceId).reduce<Access>((max, o) => (o.access ? higher(max, o.access) : max), grant.access));
}

/** Recheck before forwarding any packet at the next permission deadline, including capability-only overrides. */
export function accessUntil(d: AuthData, token: string | undefined, deviceId: string, mode: Access): number {
  const person = identity(token, d);
  if (!person || administrator(d, token)) return Infinity;
  const grant = grantFor(d, person.id, deviceId);
  if (!grant) return 0;
  const active = overrideFor(d, person.id, deviceId);
  if (rank(grant.access) < rank(mode) && !active.some(o => o.access && rank(o.access) >= rank(mode))) return 0;
  return active.reduce((until, o) => Math.min(until, o.expiresAt), grant.expiresAt ?? Infinity);
}

/** The extra permissions a session has on the device: all of them for an Owner or Admin, the grant's and overrides' for a User. */
export function permissionsFor(d: AuthData, token: string | undefined, deviceId: string): Required<GrantPermissions> {
  const person = identity(token, d);
  if (!person) return { clipboard: false, files: false, elevated: false, terminal: false };
  if (administrator(d, token)) return { ...ALL_PERMISSIONS };
  const granted = grantPermissions(grantFor(d, person.id, deviceId) ?? ({} as Grant));
  for (const o of overrideFor(d, person.id, deviceId)) for (const key of PERMISSION_KEYS) if (o.permissions?.[key] === true) granted[key] = true;
  // File transfers, elevated keys and the terminal need Control, whatever is stored: a View only account has none of them.
  const max = maxAccess(d, token, deviceId);
  if (max !== "user" && max !== "full") for (const key of NEEDS_CONTROL) granted[key] = false;
  granted.elevated = false;
  return granted;
}

/** Capabilities of a session in `mode`. Privacy limits everyone; the person's permissions and overrides limit Users. */
export function capabilities(d: AuthData, token: string | undefined, deviceId: string, mode: Access): Capabilities {
  const { privacy } = policy(d, deviceId);
  const granted = permissionsFor(d, token, deviceId);
  const control = mode !== "view";
  return {
    input: control,
    elevated: mode === "full" && !!administrator(d, token) && privacy.elevated,
    displays: true,
    // Clipboard writes, file transfers and elevated keys act on the computer, so they need control.
    clipboard: control && granted.clipboard && privacy.clipboard,
    files: control && granted.files && privacy.files,
    audio: privacy.audio,
  };
}

/**
 * Whether this session may open a terminal on the device: always for the Owner and Admins, for a User only with the
 * terminal permission and Control. Like the file manager, a terminal can't ask someone at the computer first, so a
 * device that asks for approval per connection has none for Users.
 */
export function mayTerminal(d: AuthData, token: string | undefined, deviceId: string): boolean {
  const max = maxAccess(d, token, deviceId);
  if (!max) return false;
  if (administrator(d, token)) return true;
  return max !== "view" && !policy(d, deviceId).requireApproval && permissionsFor(d, token, deviceId).terminal;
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

/** Whoever holds the session may change who has access: the Owner or an Admin. */
function actorOf(d: AuthData, token: string | undefined) {
  const actor = administrator(d, token);
  if (!actor || !d.owner) throw new HttpError(403, "Only the Owner and Admins can change permissions.");
  return { actor, role: roleOf(d, actor.id) as Exclude<Role, "User"> };
}

/**
 * An Admin may change a User, never the Owner or another Admin (or themself): only the Owner changes an Admin.
 * `id` is the id of the account being changed. An invitation nobody has claimed has no account and counts as a User's.
 */
function mayChange(d: AuthData, actor: Exclude<Role, "User">, id: string) {
  if (!id) return true;
  if (ownerUserId(d) === id) throw new HttpError(403, "The server must keep its Owner.");
  if (actor !== "Owner" && roleOf(d, id) === "Admin") throw new HttpError(403, "Only the Owner can change an Admin.");
}

/** Drop policies and overrides of a removed device, and overrides that have ended. */
export function prunePermissions(d: AuthData) {
  const s = d as Stored;
  const ids = new Set(d.devices.map(x => x.id));
  if (s.policies) for (const id of Object.keys(s.policies)) if (!ids.has(id)) delete s.policies[id];
  if (s.overrides) s.overrides = s.overrides.filter(o => ids.has(o.deviceId) && o.expiresAt > Date.now() && grantFor(d, o.userId, o.deviceId)?.id === o.grantId);
}

/** The switches of a grant. Everything is off unless the grant says otherwise, and a View only grant has no file transfers, elevated keys or terminal. */
export function grantPermissions(g: Grant): Required<GrantPermissions> {
  const own = (g as StoredGrant).permissions ?? {};
  const control = g.access !== "view";
  return { clipboard: own.clipboard === true, files: control && own.files === true, elevated: control && own.elevated === true, terminal: control && own.terminal === true };
}

const session = (req: IncomingMessage) => cookies(req)[config.sessionCookie];

function settle(grant: Grant) {
  grant.permissions = { ...grant.permissions, elevated: false };
  if (grant.access !== "view") grant.access = "user";
}

function editGrant(d: AuthData, token: string | undefined, grant: Grant, access: Access | undefined, perms: GrantPermissions) {
  if (access === "full" || perms.elevated) throw new HttpError(400, "Elevated keys require an Admin account.");
  const current = grantPermissions(grant);
  // File transfers, elevated keys and the terminal need Control: refused on a View only grant, and when switching to it.
  if ((access ?? grant.access) === "view" && NEEDS_CONTROL.some(k => perms[k] === true))
    throw new HttpError(400, "File transfers, elevated keys and the terminal need Control access.");
  const raising = (access && rank(access) > rank(grant.access)) || PERMISSION_KEYS.some(k => perms[k] === true && !current[k]);
  if (raising) requireStepUp(d, token);
  if (access !== undefined) {
    grant.access = access;
    // Explicit access edits replace an older temporary elevation of that grant.
    const s = d as Stored;
    s.overrides = s.overrides?.filter(o => o.grantId !== grant.id);
  }
  grant.permissions = { ...grant.permissions, ...perms };
  // Moving to View only drops what needs Control, so it doesn't come back by itself with Control later.
  if (grant.access === "view") for (const key of NEEDS_CONTROL) grant.permissions[key] = false;
  settle(grant);
}

const newId = () => randomBytes(16).toString("hex");

/**
 * Gives the person grants for exactly these devices, or for every device and every one paired later. Devices they no
 * longer reach lose their grants; new ones copy the access, permissions and end of the grants they have. A person left
 * with no device keeps one grant with none, so their account stays (devices.ts keepPeople).
 */
function setDevices(d: AuthData, id: string, devices: "all" | string[]) {
  const mine = d.grants.filter(g => g.userId === id);
  const template = mine.find(g => g.accepted) ?? mine[0];
  if (!template) throw new HttpError(404, "User not found.");
  const wanted = devices === "all" ? d.devices.map(x => x.id) : [...new Set(devices)];
  if (wanted.some(id => !d.devices.some(x => x.id === id))) throw new HttpError(404, "Device not found.");
  const all = devices === "all";
  d.grants = d.grants.filter(g => g.userId !== id || (g.deviceId !== "" && wanted.includes(g.deviceId)));
  for (const g of d.grants) if (g.userId === id) g.allDevices = all;
  for (const deviceId of wanted) {
    if (d.grants.some(g => g.userId === id && g.deviceId === deviceId)) continue;
    d.grants.push({ ...template, id: newId(), deviceId, allDevices: all, permissions: { ...template.permissions } });
  }
  if (!d.grants.some(g => g.userId === id)) d.grants.push({ ...template, id: newId(), deviceId: "", allDevices: all, permissions: { ...template.permissions } });
  prunePermissions(d);
}

/** An Admin has full access and every permission, and their grants say so. A User gets the defaults: Control and nothing extra. */
function applyRole(d: AuthData, id: string, role: MemberRole) {
  const account = (d.members ??= []).find(m => m.id === id);
  if (!account) throw new HttpError(409, "This person needs to sign in before their role can be changed.");
  if (role === "Admin") account.role = "Admin"; else delete account.role;
  delete account.helpOthers;
  for (const g of d.grants) {
    if (g.userId !== id) continue;
    if (role === "Admin") {
      g.access = "full";
      g.permissions = { ...ALL_PERMISSIONS };
    } else {
      g.access = "user";
      g.permissions = { clipboard: false, files: false, elevated: false, terminal: false };
    }
  }
  if (role === "Admin") setDevices(d, id, "all");
  const s = d as Stored;
  if (s.overrides) s.overrides = s.overrides.filter(o => o.userId !== id);
}

export const permissionRoutes: Routes = {
  // One call for everything the permissions panel edits: role, access and permissions for all of a User's devices,
  // which devices they reach, and when their access ends. Every rule is checked here, never only in the page.
  "PUT /api/users/:id/permissions": async (req, res, params) => {
    const body = await jsonBody<{ role?: unknown; access?: unknown; permissions?: unknown; devices?: unknown; expiresInMinutes?: unknown; grants?: unknown; helpOthers?: unknown }>(req);
    const role = body.role;
    if (role !== undefined && role !== "Admin" && role !== "User") throw new HttpError(400, "Choose Admin or User.");
    if (body.access !== undefined && !isAccess(body.access)) throw new HttpError(400, "Choose an access level.");
    const permissions = permissionsBody(body.permissions);
    const devices = body.devices;
    if (devices !== undefined && devices !== "all" && (!Array.isArray(devices) || devices.length > 500 || devices.some(x => typeof x !== "string")))
      throw new HttpError(400, "Choose devices.");
    const minutes = body.expiresInMinutes;
    if (minutes !== undefined && minutes !== null && (typeof minutes !== "number" || !Number.isInteger(minutes) || minutes < 1 || minutes > MAX_ACCESS_MINUTES))
      throw new HttpError(400, "Choose a time from 1 minute to 1 year, or none.");
    const edits = body.grants === undefined ? [] : Array.isArray(body.grants) ? body.grants.map((raw: unknown) => {
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) throw new HttpError(400, "Invalid device permissions.");
      const { id, access, permissions } = raw as Record<string, unknown>;
      if (typeof id !== "string" || (access !== undefined && !isAccess(access))) throw new HttpError(400, "Invalid device permissions.");
      return { id, access: access as Access | undefined, permissions: permissionsBody(permissions) };
    }) : (() => { throw new HttpError(400, "Invalid device permissions."); })();
    const token = session(req);
    const changed = update(d => {
      const { actor, role: actorRole } = actorOf(d, token);
      if (params.id === ownerUserId(d)) throw new HttpError(403, "The server must keep its Owner.");
      // The person's grants, read again after every change below: some of them add or remove grants.
      const belongs = (g: Grant) => g.userId ? g.userId === params.id : "link " + (g.invite ?? g.id) === params.id;
      const first = d.grants.find(belongs);
      if (!first) throw new HttpError(404, "User not found.");
      const userId = first.userId;
      // An unused invitation belongs to its maker: another Admin can't see it, so they can't edit it either.
      if (!userId && actorRole !== "Owner" && first.createdBy !== actor.id) throw new HttpError(404, "User not found.");
      mayChange(d, actorRole, userId);
      if (userId && actor.id === userId) throw new HttpError(403, "You can't change your own access.");
      const current = userId ? roleOf(d, userId) as MemberRole : "User";
      if (role !== undefined && (!userId || (!memberAccount(d, userId) && !d.grants.some(g => belongs(g) && g.accepted))))
        throw new HttpError(409, "This person needs to sign in before their role can be changed.");
      const target = role ?? current;
      if (role !== undefined && role !== current) {
        // Only the Owner promotes or demotes an Admin, and promoting someone is lasting access.
        if (actorRole !== "Owner") throw new HttpError(403, "Only the Owner can promote or demote Admins.");
        requireStepUp(d, token);
        applyRole(d, userId, role);
      }
      if (body.helpOthers !== undefined) {
        const account = memberAccount(d, userId);
        if (!account || target !== "User" || typeof body.helpOthers !== "boolean") throw new HttpError(400, "Choose a User account.");
        if (body.helpOthers && !account.helpOthers) requireStepUp(d, token);
        account.helpOthers = body.helpOthers;
      }
      const touches = body.access !== undefined || Object.keys(permissions).length > 0 || devices !== undefined || edits.length > 0;
      if (target === "Admin" && touches) throw new HttpError(400, "Admins have every permission on every device.");
      if (body.access !== undefined || Object.keys(permissions).length) {
        for (const grant of d.grants.filter(g => belongs(g) && active(g))) editGrant(d, token, grant, body.access as Access | undefined, permissions);
      }
      for (const entry of edits) {
        const grant = d.grants.find(g => g.id === entry.id && belongs(g) && active(g));
        if (!grant) throw new HttpError(404, "Device access not found.");
        editGrant(d, token, grant, entry.access, entry.permissions);
      }
      if (devices !== undefined) {
        if (!userId) throw new HttpError(409, "This invitation isn't claimed yet.");
        const reach = new Set(d.grants.filter(g => g.userId === userId).map(g => g.deviceId));
        const widens = devices === "all" ? true : (devices as string[]).some(id => !reach.has(id));
        if (widens) requireStepUp(d, token);
        setDevices(d, userId, devices as "all" | string[]);
      }
      if (minutes !== undefined) {
        if (!userId || !d.grants.some(g => g.userId === userId && g.accepted)) throw new HttpError(409, "Approve this person's access before setting when it ends.");
        const before = accessEnd(d, userId);
        const until = minutes === null ? null : Date.now() + minutes * 60_000;
        // Ending access sooner narrows it; a later end or none is lasting access and needs a fresh confirmation.
        if (until === null ? before !== null : before === null ? false : until > before) requireStepUp(d, token);
        setAccessEnd(d, userId, until);
      }
      return { journal: d.owner!.id, actor, username: usernameOf(d, userId), userId };
    });
    activity(changed.journal, changed.actor.name, "User", "Permissions changed", changed.username, "", clientAddress(req), changed.userId);
    send(res, 204);
  },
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
      const { actor } = actorOf(d, session(req));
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
      return { owner: d.owner!, actor, device, changes };
    });
    if (done.changes.length)
      activity(done.owner.id, done.actor.name, "User", "Privacy and approval changed: " + done.changes.join(", "), done.device.name, done.device.id, clientAddress(req));
    send(res, 204);
  },
  "PUT /api/grants/:id/permissions": async (req, res, params) => {
    const body = await jsonBody<Record<string, unknown>>(req);
    const { access, ...switches } = body;
    if (access !== undefined && !isAccess(access)) throw new HttpError(400, "Choose an access level.");
    const perms = permissionsBody(switches);
    const done = update(d => {
      const { actor, role } = actorOf(d, session(req));
      const grant = d.grants.find(g => g.id === params.id) as StoredGrant | undefined;
      if (!grant) throw new HttpError(404, "Not found.");
      if (!grant.userId && role !== "Owner" && grant.createdBy !== actor.id) throw new HttpError(404, "Not found.");
      mayChange(d, role, grant.userId);
      if (grant.userId && roleOf(d, grant.userId) === "Admin") throw new HttpError(400, "Admins have every permission on every device.");
      editGrant(d, session(req), grant, access, perms);
      return { owner: d.owner!, actor, grant, username: usernameOf(d, grant.userId), device: d.devices.find(x => x.id === grant.deviceId) };
    });
    const changes = [access && access + " access", describe(perms)].filter(Boolean).join(", ");
    if (changes)
      activity(done.owner.id, done.actor.name, "User", `Permissions changed for ${done.username || "an unclaimed invitation"}: ${changes}`,
        done.device?.name ?? "", done.grant.deviceId, clientAddress(req), done.grant.userId);
    send(res, 204);
  },
  "POST /api/overrides": async (req, res) => {
    const body = await jsonBody<{ deviceId: unknown; userId: unknown; access: unknown; permissions: unknown; minutes: unknown }>(req);
    const userId = text(body.userId);
    const deviceId = text(body.deviceId);
    const minutes = body.minutes;
    if (body.access !== undefined && !isAccess(body.access)) throw new HttpError(400, "Choose an access level.");
    if (typeof minutes !== "number" || !Number.isInteger(minutes) || minutes < 1 || minutes > MAX_OVERRIDE_MINUTES)
      throw new HttpError(400, "Choose a duration from 1 minute to 7 days.");
    const permissions = permissionsBody(body.permissions);
    if (!body.access && !Object.values(permissions).some(Boolean)) throw new HttpError(400, "Choose what to grant.");
    const done = update(d => {
      const { actor, role } = actorOf(d, session(req));
      const device = d.devices.find(x => x.id === deviceId);
      const grant = device && grantFor(d, userId, device.id);
      if (!device || !grant) throw new HttpError(400, "Overrides add to an active grant. Invite this person to the device first.");
      mayChange(d, role, userId);
      if (permissions.elevated || body.access === "full") throw new HttpError(400, "Elevated keys require an Admin account.");
      if (roleOf(d, userId) === "Admin") throw new HttpError(400, "Admins already have every permission.");
      // Control is what file transfers, elevated keys and the terminal need: a temporary permission can't add them to View only.
      if ((body.access && rank(body.access as Access) > rank(grant.access) ? body.access : grant.access) === "view" && NEEDS_CONTROL.some(k => permissions[k] === true))
        throw new HttpError(400, "File transfers, elevated keys and the terminal need Control access.");
      if (body.access && rank(body.access as Access) <= rank(grant.access) && !Object.values(permissions).some(Boolean))
        throw new HttpError(400, "That person already has this access.");
      // An override only ever adds access.
      requireStepUp(d, session(req));
      const now = Date.now();
      const entry: Override = { grantId: grant.id, id: randomBytes(12).toString("hex"), userId, deviceId: device.id, createdAt: now, expiresAt: now + minutes * 60_000,
        ...(body.access ? { access: body.access as Access } : {}), ...(Object.keys(permissions).length ? { permissions } : {}) };
      prunePermissions(d);
      const s = d as Stored;
      s.overrides = [...s.overrides ?? [], entry];
      return { owner: d.owner!, actor, device, entry, username: usernameOf(d, userId) };
    });
    const what = [done.entry.access && done.entry.access + " access", done.entry.permissions && describe(done.entry.permissions)].filter(Boolean).join(", ");
    activity(done.owner.id, done.actor.name, "User", `Temporary permission for ${done.username} for ${minutes} min: ${what}`, done.device.name, done.device.id, clientAddress(req), userId);
    send(res, 201, { id: done.entry.id, expiresAt: new Date(done.entry.expiresAt).toISOString() });
  },
  "DELETE /api/overrides/:id": async (req, res, params) => {
    const done = update(d => {
      const { actor, role } = actorOf(d, session(req));
      const s = d as Stored;
      const entry = s.overrides?.find(o => o.id === params.id);
      if (!entry) throw new HttpError(404, "Not found.");
      mayChange(d, role, entry.userId);
      s.overrides = s.overrides!.filter(o => o !== entry);
      return { owner: d.owner!, actor, entry, username: usernameOf(d, entry.userId), device: d.devices.find(x => x.id === entry.deviceId) };
    });
    activity(done.owner.id, done.actor.name, "User", `Temporary permission for ${done.username} deleted`, done.device?.name ?? "", done.entry.deviceId, clientAddress(req), done.entry.userId);
    send(res, 204);
  },
};

/** Overrides in the dashboard snapshot: all for the Owner and Admins, a User's own otherwise. */
export function overrideRows(d: AuthData, userId: string | undefined) {
  return overrides(d).filter(o => userId === undefined || o.userId === userId).map(o => ({
    id: o.id, userId: o.userId, username: usernameOf(d, o.userId), deviceId: o.deviceId, device: d.devices.find(x => x.id === o.deviceId)?.name, access: o.access,
    permissions: o.permissions, expires: new Date(o.expiresAt).toISOString(), active: grantFor(d, o.userId, o.deviceId)?.id === o.grantId,
  }));
}
