// The owner, their sign-in methods and active sessions, in one JSON file (mode 600).
// Passwords are stored as scrypt hashes and session tokens as SHA-256 hashes. The authenticator
// secret and the single sign-on client secret are stored as they are, so keep the file private.
// The file is read on every call so `npm run reset-passkeys` can change it while the server runs.
import { createHash, randomBytes } from "node:crypto";
import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { config } from "./config.ts";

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

export interface AuthData {
  owner: Owner | null;
  /** Passkeys and security keys. */
  passkeys: StoredPasskey[];
  password: { hash: string; changedAt: string } | null;
  /** Authenticator app, asked for after the password. lastStep stops a code being used twice. */
  totp: { secret: string; enabledAt: string; lastStep: number } | null;
  sso: SsoSettings | null;
  sessions: Record<string, { createdAt: number; expiresAt: number }>;
}

const empty = (): AuthData => ({ owner: null, passkeys: [], password: null, totp: null, sso: null, sessions: {} });

const newToken = () => randomBytes(32).toString("base64url");
const hashToken = (token: string) => createHash("sha256").update(token).digest("base64url");

export function load(): AuthData {
  try {
    return { ...empty(), ...(JSON.parse(readFileSync(config.authFile, "utf8")) as Partial<AuthData>) };
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code === "ENOENT") return empty();
    throw e;
  }
}

function save(data: AuthData) {
  mkdirSync(dirname(config.authFile), { recursive: true });
  const now = Date.now();
  for (const [hash, s] of Object.entries(data.sessions)) if (s.expiresAt <= now) delete data.sessions[hash];
  const tmp = `${config.authFile}.${process.pid}.tmp`;
  writeFileSync(tmp, JSON.stringify(data, null, 2), { mode: 0o600 });
  renameSync(tmp, config.authFile);
}

/** Read, change and write the file in one step. */
export function update<T>(change: (data: AuthData) => T): T {
  const data = load();
  const result = change(data);
  save(data);
  return result;
}

/** Start a session and return the token for the cookie. */
export function createSession(): string {
  const token = newToken();
  const now = Date.now();
  update((d) => {
    d.sessions[hashToken(token)] = { createdAt: now, expiresAt: now + config.sessionMs };
  });
  return token;
}

export function sessionIsValid(token: string | undefined): boolean {
  if (!token) return false;
  const s = load().sessions[hashToken(token)];
  return !!s && s.expiresAt > Date.now();
}

export function endSession(token: string | undefined) {
  if (!token) return;
  update((d) => {
    delete d.sessions[hashToken(token)];
  });
}

/** Sign out every other browser, keeping this one. */
export function endOtherSessions(keep: string | undefined) {
  const kept = keep ? hashToken(keep) : "";
  update((d) => {
    for (const hash of Object.keys(d.sessions)) if (hash !== kept) delete d.sessions[hash];
  });
}
