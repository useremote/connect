import { test } from "node:test";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gunzipSync, gzipSync } from "node:zlib";
import { DatabaseSync } from "node:sqlite";
import { backupDue, BackupError, createBackup, exportBackup, listBackups, MAGIC, pack, pruneBackups, restoreArchive, unpack } from "./backup.ts";
import { ensureCertificate } from "./tls.ts";

function folder() {
  const dir = mkdtempSync(join(tmpdir(), "remote-backup-"));
  const auth = join(dir, "auth.json");
  writeFileSync(auth, JSON.stringify({ schema: 4, owner: { id: "o1", name: "Sam" }, devices: [] }));
  const db = new DatabaseSync(auth + ".activity.sqlite");
  db.exec("PRAGMA journal_mode = WAL; CREATE TABLE activity (id INTEGER PRIMARY KEY, text TEXT); INSERT INTO activity (text) VALUES ('first')");
  db.close();
  writeFileSync(join(dir, "server.json"), JSON.stringify({ mode: "lan", port: 8443 }));
  ensureCertificate(dir);
  return { dir, auth };
}

const rows = (auth: string) => {
  const db = new DatabaseSync(auth + ".activity.sqlite", { readOnly: true });
  try { return (db.prepare("SELECT text FROM activity ORDER BY id").all() as { text: string }[]).map((r) => r.text); } finally { db.close(); }
};

test("backup and restore round trip: account data, database, settings and certificate", () => {
  const { dir, auth } = folder();
  const before = { auth: readFileSync(auth, "utf8"), settings: readFileSync(join(dir, "server.json"), "utf8"), key: readFileSync(join(dir, "tls", "server.key"), "utf8") };
  // The database is copied consistently while a writer holds it open.
  const writer = new DatabaseSync(auth + ".activity.sqlite");
  writer.exec("INSERT INTO activity (text) VALUES ('second')");
  const b = createBackup(auth, "manual", "1.2.3", new Date(2026, 11, 18, 9, 30, 0));
  writer.close();
  assert.equal(b.id, "remote-20261218-093000-manual");
  if (process.platform !== "win32") assert.equal(statSync(b.file).mode & 0o777, 0o600);
  const { header, files } = unpack(readFileSync(b.file));
  assert.deepEqual(header.files.map((f) => f.name).sort(), ["activity.sqlite", "auth.json", "server.json", "tls/server.crt", "tls/server.key"]);
  assert.equal(header.version, "1.2.3");
  assert.ok(files.get("tls/server.key")!.toString().includes("PRIVATE KEY"));

  // Change everything, then restore.
  writeFileSync(auth, JSON.stringify({ schema: 4, owner: { id: "o2", name: "Other" } }));
  const db = new DatabaseSync(auth + ".activity.sqlite");
  db.exec("DELETE FROM activity; INSERT INTO activity (text) VALUES ('changed')");
  db.close();
  writeFileSync(join(dir, "server.json"), JSON.stringify({ mode: "local" }));
  writeFileSync(join(dir, "tls", "server.key"), "nope");
  restoreArchive(auth, readFileSync(b.file));
  assert.equal(readFileSync(auth, "utf8"), before.auth);
  assert.equal(readFileSync(join(dir, "server.json"), "utf8"), before.settings);
  assert.equal(readFileSync(join(dir, "tls", "server.key"), "utf8"), before.key);
  assert.deepEqual(rows(auth), ["first", "second"]);
  assert.ok(!existsSync(auth + ".activity.sqlite-wal") || statSync(auth + ".activity.sqlite-wal").size === 0);
});

test("list, export, prune and the daily schedule", () => {
  const { dir, auth } = folder();
  const now = Date.now();
  const old = createBackup(auth, "automatic", "1", new Date(now - 20 * 86400_000));
  const recent = createBackup(auth, "automatic", "1", new Date(now - 86400_000));
  const manual = createBackup(auth, "manual", "1", new Date(now - 40 * 86400_000));
  assert.deepEqual(listBackups(auth).map((b) => b.id), [recent.id, old.id, manual.id]);
  assert.deepEqual(pruneBackups(auth, 14, now), [old.id]);
  assert.deepEqual(listBackups(auth).map((b) => b.id), [recent.id, manual.id], "manual backups stay");
  const out = join(dir, "copy.rsbak");
  exportBackup(auth, recent.id, out);
  assert.deepEqual(readFileSync(out), readFileSync(recent.file));
  assert.throws(() => exportBackup(auth, recent.id, out), /already exists/);
  assert.throws(() => exportBackup(auth, "remote-nope", join(dir, "x.rsbak")), /No backup/);
  const at = new Date(2030, 0, 2, 4, 0, 0);
  assert.equal(backupDue(auth, { daily: true, hour: 3 }, at), true);
  assert.equal(backupDue(auth, { daily: true, hour: 5 }, at), false, "not before the hour");
  assert.equal(backupDue(auth, { daily: false, hour: 3 }, at), false);
  createBackup(auth, "automatic", "1", new Date(2030, 0, 2, 3, 0, 5));
  assert.equal(backupDue(auth, { daily: true, hour: 3 }, at), false, "one a day");
});

test("restore refuses damaged, foreign, newer or crafted archives before writing anything", () => {
  const { auth } = folder();
  const good = pack(auth, "manual", "1");
  assert.throws(() => unpack(Buffer.from("hello")), BackupError);
  const raw = gunzipSync(good);
  const flipped = Buffer.from(raw);
  flipped[flipped.length - 10]! ^= 0xff;
  assert.throws(() => unpack(gzipSync(flipped)), /checksum|damaged/);
  assert.throws(() => unpack(gzipSync(raw.subarray(0, raw.length - 5))), /cut short/);
  const craft = (files: { name: string; body: Buffer }[], auth = true, authBody = '{"schema":4}') => {
    const all = auth ? [{ name: "auth.json", body: Buffer.from(authBody) }, ...files] : files;
    const { createHash } = require("node:crypto") as typeof import("node:crypto");
    const header = Buffer.from(JSON.stringify({ format: 1, createdAt: new Date().toISOString(), kind: "manual", version: "1",
      files: all.map((f) => ({ name: f.name, size: f.body.length, sha256: createHash("sha256").update(f.body).digest("hex") })) }));
    const len = Buffer.alloc(4);
    len.writeUInt32BE(header.length);
    return gzipSync(Buffer.concat([MAGIC, len, header, ...all.map((f) => f.body)]));
  };
  assert.throws(() => unpack(craft([{ name: "../../evil.txt", body: Buffer.from("x") }])), /shouldn't/);
  assert.throws(() => unpack(craft([{ name: "C:\\evil", body: Buffer.from("x") }])), /shouldn't/);
  assert.throws(() => unpack(craft([], false)), /no auth.json/);
  assert.ok(unpack(craft([])));
  assert.throws(() => unpack(craft([], true, '{"schema":9}')), /newer Remote/);
  const before = readFileSync(auth, "utf8");
  assert.throws(() => restoreArchive(auth, craft([{ name: "../x", body: Buffer.from("x") }])));
  assert.equal(readFileSync(auth, "utf8"), before);
  mkdirSync(join(auth, "..", "unused"), { recursive: true });
});
