// Remote Server backups: one .rsbak file holding everything needed to bring a server back.
//
// Container (format 1), built from Node's own zlib and crypto:
//   gzip( "RSBAK\n" | header length, 4 bytes big-endian | header, UTF-8 JSON | file bodies, back to back )
//   header = { format: 1, createdAt, kind, version, files: [{ name, size, sha256 }] }
// Names are fixed: auth.json, activity.sqlite, server.json, tls/server.key, tls/server.crt. Restore checks the magic,
// every size and SHA-256, and refuses any other name, so a crafted file can't write outside the data folder.
//
// The activity journal is copied with VACUUM INTO, a consistent snapshot even while the server writes to it. auth.json
// is replaced atomically by the server, so reading it gives one whole version.
//
// Backups hold every secret the server has (sessions, password hashes, device credentials, the TLS key). They are
// written owner-only where the platform has modes, into <data>/backups, which is owner-only too.
import { chmodSync, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { gunzipSync, gzipSync } from "node:zlib";
import { basename, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { AUTH_SCHEMA, activityFile } from "./data-dir.ts";
import { SERVER_FILE } from "./server-config.ts";
import { CERT_FILE, KEY_FILE, TLS_DIR } from "./tls.ts";

export const MAGIC = Buffer.from("RSBAK\n");
export const FORMAT = 1;
export const BACKUP_DIR = "backups";
export const KINDS = ["manual", "automatic", "before-restore"] as const;
export type Kind = (typeof KINDS)[number];

export type Backup = { id: string; file: string; createdAt: string; kind: Kind; size: number };
type Entry = { name: string; size: number; sha256: string };
export type Header = { format: number; createdAt: string; kind: Kind; version: string; files: Entry[] };

export class BackupError extends Error {}

const ID = /^remote-(\d{8})-(\d{6})(?:-(\d+))?-(manual|automatic|before-restore)$/;

/** Where each archived name lives, for an account file. */
function places(authFile: string): Record<string, string> {
  const dir = join(authFile, "..");
  return {
    "auth.json": authFile,
    "activity.sqlite": activityFile(authFile),
    [SERVER_FILE]: join(dir, SERVER_FILE),
    [`${TLS_DIR}/${KEY_FILE}`]: join(dir, TLS_DIR, KEY_FILE),
    [`${TLS_DIR}/${CERT_FILE}`]: join(dir, TLS_DIR, CERT_FILE),
  };
}

export const backupDir = (authFile: string) => join(authFile, "..", BACKUP_DIR);

function privateDir(dir: string) {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  if (process.platform !== "win32") chmodSync(dir, 0o700);
}

function writePrivate(file: string, body: Buffer) {
  const tmp = `${file}.${process.pid}.tmp`;
  writeFileSync(tmp, body, { mode: 0o600 });
  if (process.platform !== "win32") chmodSync(tmp, 0o600);
  renameSync(tmp, file);
}

const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");

/** A consistent copy of a SQLite file, taken with VACUUM INTO. */
function snapshot(db: string, scratch: string): Buffer {
  const out = join(scratch, `snapshot-${process.pid}-${Date.now()}.sqlite`);
  rmSync(out, { force: true });
  const conn = new DatabaseSync(db, { readOnly: true });
  try {
    conn.exec("PRAGMA busy_timeout = 5000");
    conn.prepare("VACUUM INTO ?").run(out);
  } finally {
    conn.close();
  }
  try {
    return readFileSync(out);
  } finally {
    rmSync(out, { force: true });
  }
}

/** Builds an archive of the data folder's current state. */
export function pack(authFile: string, kind: Kind, version: string, now = new Date()): Buffer {
  if (!existsSync(authFile)) throw new BackupError(`There is nothing to back up yet: ${authFile} doesn't exist.`);
  const scratch = backupDir(authFile);
  privateDir(scratch);
  const bodies: Buffer[] = [];
  const files: Entry[] = [];
  for (const [name, path] of Object.entries(places(authFile))) {
    if (!existsSync(path) || (name === "activity.sqlite" && statSync(path).size === 0)) continue;
    const body = name === "activity.sqlite" ? snapshot(path, scratch) : readFileSync(path);
    files.push({ name, size: body.length, sha256: sha(body) });
    bodies.push(body);
  }
  const header = Buffer.from(JSON.stringify({ format: FORMAT, createdAt: now.toISOString(), kind, version, files } satisfies Header));
  const length = Buffer.alloc(4);
  length.writeUInt32BE(header.length);
  return gzipSync(Buffer.concat([MAGIC, length, header, ...bodies]));
}

/** Reads and checks an archive. Throws BackupError when it isn't a whole, untampered Remote Server backup. */
export function unpack(archive: Buffer): { header: Header; files: Map<string, Buffer> } {
  let raw: Buffer;
  try {
    raw = gunzipSync(archive, { maxOutputLength: 4 * 1024 ** 3 });
  } catch {
    throw new BackupError("This isn't a Remote Server backup (.rsbak), or it is damaged.");
  }
  if (raw.length < MAGIC.length + 4 || !raw.subarray(0, MAGIC.length).equals(MAGIC)) throw new BackupError("This isn't a Remote Server backup (.rsbak).");
  const length = raw.readUInt32BE(MAGIC.length);
  const start = MAGIC.length + 4;
  if (length > 1024 * 1024 || start + length > raw.length) throw new BackupError("The backup's header is damaged.");
  let header: Header;
  try {
    header = JSON.parse(raw.subarray(start, start + length).toString("utf8")) as Header;
  } catch {
    throw new BackupError("The backup's header is damaged.");
  }
  if (header.format !== FORMAT) throw new BackupError(`This backup uses format ${String(header.format)}; this version reads format ${FORMAT}. Use a newer Remote Server.`);
  if (!Array.isArray(header.files)) throw new BackupError("The backup's header is damaged.");
  const allowed = Object.keys(places("auth.json"));
  const files = new Map<string, Buffer>();
  let at = start + length;
  for (const f of header.files) {
    if (!f || typeof f.name !== "string" || !allowed.includes(f.name) || files.has(f.name)) throw new BackupError(`The backup holds a file it shouldn't (${String(f?.name)}).`);
    if (!Number.isSafeInteger(f.size) || f.size < 0 || at + f.size > raw.length) throw new BackupError("The backup is cut short.");
    const body = raw.subarray(at, at + f.size);
    if (sha(body) !== f.sha256) throw new BackupError(`${f.name} in the backup doesn't match its checksum. The file is damaged.`);
    files.set(f.name, body);
    at += f.size;
  }
  if (at !== raw.length) throw new BackupError("The backup has unexpected data at its end.");
  if (!files.has("auth.json")) throw new BackupError("The backup has no auth.json.");
  let schema: unknown;
  try {
    schema = (JSON.parse(files.get("auth.json")!.toString("utf8")) as { schema?: unknown }).schema ?? 0;
  } catch {
    throw new BackupError("auth.json in the backup isn't valid JSON.");
  }
  if (typeof schema !== "number" || schema > AUTH_SCHEMA)
    throw new BackupError(`This backup was made by a newer Remote (data schema ${String(schema)}; this version reads up to ${AUTH_SCHEMA}). Use that version to restore it.`);
  return { header, files };
}

function stamp(now: Date) {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}${p(now.getMonth() + 1)}${p(now.getDate())}-${p(now.getHours())}${p(now.getMinutes())}${p(now.getSeconds())}`;
}

/** Creates a backup in <data>/backups and returns it. */
export function createBackup(authFile: string, kind: Kind, version: string, now = new Date()): Backup {
  const body = pack(authFile, kind, version, now);
  const dir = backupDir(authFile);
  privateDir(dir);
  let id = `remote-${stamp(now)}-${kind}`;
  for (let n = 2; existsSync(join(dir, `${id}.rsbak`)); n++) id = `remote-${stamp(now)}-${n}-${kind}`;
  const file = join(dir, `${id}.rsbak`);
  writePrivate(file, body);
  return { id, file, createdAt: now.toISOString(), kind, size: body.length };
}

/** The backups in <data>/backups, newest first. */
export function listBackups(authFile: string): Backup[] {
  const dir = backupDir(authFile);
  if (!existsSync(dir)) return [];
  const out: Backup[] = [];
  for (const name of readdirSync(dir)) {
    if (!name.endsWith(".rsbak")) continue;
    const id = name.slice(0, -6);
    const m = ID.exec(id);
    if (!m) continue;
    const [, d, t, , kind] = m;
    const at = new Date(Number(d!.slice(0, 4)), Number(d!.slice(4, 6)) - 1, Number(d!.slice(6, 8)), Number(t!.slice(0, 2)), Number(t!.slice(2, 4)), Number(t!.slice(4, 6)));
    out.push({ id, file: join(dir, name), createdAt: at.toISOString(), kind: kind as Kind, size: statSync(join(dir, name)).size });
  }
  return out.sort((a, b) => (a.createdAt < b.createdAt ? 1 : a.createdAt > b.createdAt ? -1 : a.id < b.id ? 1 : -1));
}

/** The backup with this id, or a BackupError naming how to list them. */
export function findBackup(authFile: string, id: string): Backup {
  const found = listBackups(authFile).find((b) => b.id === id);
  if (!found) throw new BackupError(`No backup ${id}. Run "remote-server backup list" to see them.`);
  return found;
}

/** Copies a backup to `target`, owner-only. */
export function exportBackup(authFile: string, id: string, target: string) {
  const b = findBackup(authFile, id);
  if (existsSync(target)) throw new BackupError(`${target} already exists. Choose another file name.`);
  copyFileSync(b.file, target);
  if (process.platform !== "win32") chmodSync(target, 0o600);
  return target;
}

/**
 * Puts an archive's files in place. The caller has stopped the server and taken a "before restore" backup. Every file
 * is checked before the first one is written; each is replaced atomically. The journal's -wal and -shm files are
 * removed so SQLite doesn't replay the old journal onto the restored one. server.json and the TLS files are replaced
 * only when the backup has them.
 */
export function restoreArchive(authFile: string, archive: Buffer): Header {
  const { header, files } = unpack(archive);
  const where = places(authFile);
  mkdirSync(join(authFile, ".."), { recursive: true });
  for (const [name, body] of files) {
    const path = where[name]!;
    if (name.startsWith(`${TLS_DIR}/`)) privateDir(join(authFile, "..", TLS_DIR));
    if (name === "activity.sqlite") for (const extra of ["-wal", "-shm", "-journal"]) rmSync(path + extra, { force: true });
    writePrivate(path, body);
  }
  // A backup without a journal (none had been written yet) leaves none behind.
  if (!files.has("activity.sqlite")) for (const extra of ["", "-wal", "-shm", "-journal"]) rmSync(where["activity.sqlite"]! + extra, { force: true });
  return header;
}

/** Deletes automatic backups older than keepDays. Manual and before-restore backups stay until deleted by hand. */
export function pruneBackups(authFile: string, keepDays: number, now = Date.now()): string[] {
  const removed: string[] = [];
  for (const b of listBackups(authFile)) {
    if (b.kind === "automatic" && now - Date.parse(b.createdAt) > keepDays * 86400_000) {
      try {
        unlinkSync(b.file);
        removed.push(b.id);
      } catch {}
    }
  }
  return removed;
}

/** Whether an automatic backup is due: daily backups on, past the hour, none yet today. */
export function backupDue(authFile: string, schedule: { daily: boolean; hour: number }, now = new Date()): boolean {
  if (!schedule.daily || now.getHours() < schedule.hour || !existsSync(authFile)) return false;
  const today = stamp(now).slice(0, 8);
  return !listBackups(authFile).some((b) => b.kind === "automatic" && basename(b.file).startsWith(`remote-${today}`));
}
