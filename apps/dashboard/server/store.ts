import { activity } from "./activity.ts";
// The owner, their sign-in methods and active sessions, in one JSON file (mode 600).
// Passwords are stored as scrypt hashes and session tokens as SHA-256 hashes. The authenticator
// secret and the single sign-on client secret are stored as they are, so keep the file private.
// The file is read on every call so `npm run reset-passkeys` can change it while the server runs.
import { createHash, randomBytes } from "node:crypto";
import { closeSync, mkdirSync, openSync, readFileSync, renameSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { HttpError } from "./http.ts";
import { config } from "./config.ts";
import type { WakeInfo } from "@remote/shared/wake";
import type { Channel } from "@remote/shared/releases";
import { AUTH_SCHEMA } from "./data-dir.ts";

export interface Owner {
  /** WebAuthn user handle, base64url. */
  id: string;
  name: string;
  email: string;
}

export interface StoredPasskey {
  /** Credential ID, base64url. */
  id: string;
  /** Shown on Account > Authentication, e.g. "Passkey 12-12-2026 14:05". */
  name: string;
  /** "key" is a security key; the others are passkeys. */
  kind: "pc" | "phone" | "manager" | "key";
  /** COSE public key, base64url. */
  publicKey: string;
  counter: number;
  transports?: string[];
  createdAt: string;
  lastUsedAt?: string;
}

export interface SsoSettings {
  issuer: string;
  clientId: string;
  clientSecret: string;
  /** The identity provider's id for the owner, saved on the first single sign-on. */
  subject?: string;
}

export type Access = "full" | "user" | "view";
export interface PairedDevice {
  identityChangedAt?: number;
  organization?: { group: string; notes: string; notify: boolean };
  id: string;
  /** SHA-256 of the credential issued to this device at pairing. Removing the device revokes it. */
  credentialHash?: string;
  /** Pairings made before per-device credentials. They cannot connect and must be paired again. */
  fingerprint?: string;
  name: string;
  type: string;
  settings: Record<string, unknown>;
  /** Network details for Wake-on-LAN, as the computer last reported them (server/wake.ts). Owner-only. */
  wake?: WakeInfo;
}
export interface Grant {
  allDevices?: boolean;
  id: string;
  email: string;
  deviceId: string;
  access: Access;
  expiresAt: number | null;
  inviteUntil: number;
  digest?: string;
  accepted?: boolean;
  pendingApproval?: boolean;
  hours?: number;
  /** Grants made by one invitation share it: one link for several devices, claimed and spent together (invites.ts). */
  invite?: string;
  /** scrypt hash of the invitation's PIN, kept on each grant of the invitation until it is claimed. */
  pin?: string;
  /** Confirmed wrong PINs. The invitation is revoked at the limit. */
  pinTries?: number;
  /** Member switches (permissions.ts). New grants are saved with `elevated: false`; see normalizeElevated. */
  permissions?: { clipboard?: boolean; files?: boolean; elevated?: boolean };
}

/** An invited person's own sign-in, created when they accept an invitation. Their grants are found by email. */
export interface MemberAccount {
  /** Only a successful mailbox challenge proves a self-registered address. */
  emailVerified?: boolean;
  /** Lowercase. Unique among members and never the owner's. */
  email: string;
  name: string;
  /** scrypt hash (password.ts). Members without one sign in with an emailed code. */
  password?: { hash: string; changedAt: string };
  createdAt: string;
}

export interface AuthData {
  devices: PairedDevice[];
  grants: Grant[];
  /** Invited people's accounts. Missing in files written before member passwords. */
  members?: MemberAccount[];
  server: Record<string, unknown>;
  /** Changes on credential edits and recovery, including resets by the CLI. */
  revision: string;
  owner: Owner | null;
  /** Passkeys and security keys. */
  passkeys: StoredPasskey[];
  password: { hash: string; changedAt: string } | null;
  /** Authenticator app, asked for after the password. lastStep stops a code being used twice. */
  totp: { secret: string; enabledAt: string; lastStep: number } | null;
  sso: SsoSettings | null;
  sessions: Record<string, { createdAt: number; verifiedAt?: number; expiresAt: number; client?: string; member?: string }>;
  /**
   * Elevated keys are opt-in for members, like file transfers. Files written before that have no marker: their
   * grants are given `elevated: true` once, when loaded, so existing members keep what they had. Grants without a
   * value in a marked file are given `elevated: false` (normalizeElevated).
   */
  elevatedOptIn?: true;
  /** The data schema that wrote the file (data-dir.ts checks and migrates it at startup). */
  schema?: number;
  /** The release channel the owner follows (update.ts). Unset: REMOTE_UPDATE_CHANNEL, then the build's own. */
  updateChannel?: Channel;
}

const empty = (): AuthData => ({ devices: [], grants: [], server: {}, revision: "", owner: null, passkeys: [], password: null, totp: null, sso: null, sessions: {}, elevatedOptIn: true, schema: AUTH_SCHEMA });

/**
 * Every grant gets an explicit `elevated` value, so builds that read a missing value differently agree (A-1: dashboards
 * from before the marker read missing as on). Without the marker, a missing value meant on, and the grant keeps it.
 * With the marker, a missing value means off, and is written as false. Explicit values are never changed. Runs on
 * every load; the next save persists the result.
 */
export function normalizeElevated(data: Partial<AuthData>) {
  const legacy = data.elevatedOptIn !== true;
  for (const grant of data.grants ?? []) {
    const g = grant as Grant & { permissions?: Record<string, unknown> };
    if (typeof g.permissions?.elevated !== "boolean") g.permissions = { ...g.permissions, elevated: legacy };
  }
  data.elevatedOptIn = true;
}

const newToken = () => randomBytes(32).toString("base64url");
export const hashToken = (token: string) => createHash("sha256").update(token).digest("base64url");

// Streams revalidate several times a second. Parse the file again only when it changes,
// including writes by the reset CLI, and hand out copies so callers can mutate them.
let cached: { key: string; data: AuthData } | undefined;

/**
 * Changes whenever the account file does: what load() caches its copy by. Cheap (no read, no copy), for callers that
 * keep what they derived from load() until the file changes. Empty when there is no file or it can't be read.
 */
export function authStamp(): string {
  try {
    const stat = statSync(config.authFile);
    return `${config.authFile}:${stat.mtimeMs}:${stat.size}:${stat.ino}`;
  } catch { return ""; }
}

export function load(): AuthData {
  try {
    const stat = statSync(config.authFile);
    const key = `${config.authFile}:${stat.mtimeMs}:${stat.size}:${stat.ino}`;
    if (cached?.key !== key) {
      const data = JSON.parse(readFileSync(config.authFile, "utf8")) as Partial<AuthData>;
      const storedChannel: unknown = data.updateChannel;
      if (storedChannel === "beta" || storedChannel === "experimental") data.updateChannel = "dev";
      normalizeElevated(data);
      // Existing files predate revisions. Keep their sessions valid until an edit.
      cached = { key, data: { ...empty(), ...data, revision: data.revision ?? data.owner?.id ?? "" } };
    }
    return structuredClone(cached.data);
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code === "ENOENT") return empty();
    throw e;
  }
}

function save(data: AuthData) {
  data.schema = AUTH_SCHEMA;
  const now = Date.now();
  for (const [hash, s] of Object.entries(data.sessions)) if (s.expiresAt <= now) delete data.sessions[hash];
  const tmp = `${config.authFile}.${process.pid}.tmp`;
  writeFileSync(tmp, JSON.stringify(data, null, 2), { mode: 0o600 });
  renameSync(tmp, config.authFile);
  cached = undefined;
}

/** Read, change and write the file in one step. */
export function update<T>(change: (data: AuthData) => T): T {
  // The reset CLI can run in another process. Exclude concurrent writers
  // across the entire read, revision check and atomic rename.
  mkdirSync(dirname(config.authFile), { recursive: true });
  const lock = `${config.authFile}.lock`;
  try {
    closeSync(openSync(lock, "wx", 0o600));
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "EEXIST") {
      throw new HttpError(503, "Account data is busy. Try again.");
    }
    throw error;
  }
  try {
    const data = load();
    const result = change(data);
    save(data);
    return result;
  } finally {
    unlinkSync(lock);
  }
}

export function requireRevision(data: AuthData, revision: string) {
  if (data.revision !== revision) throw new HttpError(409, "Account settings changed. Start again.");
}

export function changeCredentials<T>(revision: string, change: (data: AuthData) => T): T {
  return update((data) => {
    requireRevision(data, revision);
    data.revision = newToken();
    return change(data);
  });
}

/**
 * Validate the sign-in and record its session in the same write. The sign-in is logged once saved. `verifiedAt` is
 * when the owner last proved who they are: now for a password or passkey, the provider's auth_time for single sign-on
 * (null when the provider didn't confirm a fresh sign-in, so the session must re-verify before sensitive changes).
 */
export function createSession(revision: string, finish?: (data: AuthData) => void, ip = "", client = "", verifiedAt: number | null = Date.now()): string {
  const token = newToken();
  const now = Date.now();
  const owner = update((d) => {
    requireRevision(d, revision);
    finish?.(d);
    if (!d.owner) throw new HttpError(401, "Sign in again.");
    d.sessions[hashToken(token)] = { client, createdAt: now, ...(verifiedAt === null ? {} : { verifiedAt }), expiresAt: now + config.sessionMs };
    return d.owner;
  });
  activity(owner.id, owner.name, "Sign-in", "Owner signed in", "", "", ip);
  return token;
}

export function identity(token: string | undefined, data = load()): Owner | null {
  if (!token || !data.owner) return null;
  const session = data.sessions[hashToken(token)];
  if (!session || session.expiresAt <= Date.now()) return null;
  if (session.member === undefined) return data.owner;
  const email = session.member;
  if (!email || !data.grants.some(g => g.email === email && active(g))) return null;
  return { id: hashToken(email), email, name: memberAccount(data, email)?.name || email };
}

export function memberAccount(data: AuthData, email: string): MemberAccount | undefined {
  return email ? data.members?.find(m => m.email === email) : undefined;
}

/** Use the current name and stable address together in approval events. */
export function memberLabel(data: AuthData, email: string) {
  const member = memberAccount(data, email);
  if (!member) return email;
  const label = member.name === email ? email : member.name + " <" + email + ">";
  return member.emailVerified ? label : label + " (Email not verified)";
}

export function active(g: Grant) {
  return (g.expiresAt === null || g.expiresAt > Date.now()) && (g.accepted || g.inviteUntil > Date.now());
}

export function memberSession(email: string, claim?: (d: AuthData) => void, ip = "", client = "", expectHash?: string) {
  const token = newToken();
  const owner = update(d => {
    if (expectHash !== undefined && memberAccount(d, email)?.password?.hash !== expectHash)
      throw new HttpError(401, "Sign in again with your current password.");
    claim?.(d);
    if (!d.owner || !d.grants.some(g => g.email === email && active(g))) throw new HttpError(403, "No current invitation.");
    const now = Date.now();
    d.sessions[hashToken(token)] = { client, member: email, createdAt: now, verifiedAt: now, expiresAt: now + config.sessionMs };
    return d.owner;
  });
  activity(owner.id, email, "Sign-in", "Member signed in", "", "", ip);
  return token;
}

export function sessionIsValid(token: string | undefined, data = load()): boolean {
  if (!token) return false;
  const s = data.sessions[hashToken(token)];
  return !!s && s.member === undefined && s.expiresAt > Date.now();
}

export function freshVerification(at: number | undefined) {
  const now = Date.now();
  return typeof at === "number" && at <= now && now - at < 5 * 60_000;
}

export function recentlyVerified(data: AuthData, token: string) {
  return freshVerification(data.sessions[hashToken(token)]?.verifiedAt);
}

/**
 * Actions that create lasting access (invitations, approvals, wider permissions, pairing) need the owner to have
 * proved who they are in the last few minutes, as the terminal does. The dashboard asks and retries on `reverify`.
 */
export function requireStepUp(data: AuthData, token: string | undefined) {
  if (!token || !recentlyVerified(data, token)) throw new HttpError(403, "Confirm it's you to continue.", { reverify: true });
}

export function endSession(token: string | undefined, ip = "") {
  if (!token) return;
  const ended = update((d) => {
    const person = identity(token, d);
    delete d.sessions[hashToken(token)];
    return person && d.owner ? { owner: d.owner.id, name: person.name } : null;
  });
  if (ended) activity(ended.owner, ended.name, "Sign-in", "Signed out", "", "", ip);
}

/** Sign out every other browser, keeping this one. */
export function endOtherSessions(data: AuthData, keep: string) {
  const kept = hashToken(keep);
  for (const hash of Object.keys(data.sessions)) if (hash !== kept) delete data.sessions[hash];
}
