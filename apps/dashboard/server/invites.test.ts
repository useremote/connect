// Member sign-in codes: a wrong code gets the same reply after the same work whether or not the id is a live
// challenge, so neither the answer nor its timing tells anyone which addresses are invited. The refusal is
// recorded only after the reply is sent. The work is compared step by step rather than by wall-clock time.
import assert from "node:assert/strict";
import crypto from "node:crypto";
import { once } from "node:events";
import fs, { mkdtempSync, rmSync } from "node:fs";
import { ServerResponse } from "node:http";
import { syncBuiltinESMExports } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { after, mock, test } from "node:test";
import nodemailer from "nodemailer";

const dir = mkdtempSync(join(tmpdir(), "remote-invites-"));
const file = join(dir, "auth.json");
const origin = "http://localhost:5173";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: file, REMOTE_SMTP_URL: "smtp://localhost", REMOTE_MAIL_FROM: "remote@example.test" });
const inbox = new Map<string, string>();
type Mail = { to: { address: string }; text: string };
mock.method(nodemailer, "createTransport", () => ({ sendMail: async (mail: Mail) => { inbox.set(mail.to.address, mail.text); } }));
const realNow = Date.now;
let offset = 0;
Date.now = () => realNow() + offset;

// The steps a sign-in can take, in order, while `steps` is set: reading the account file, hashing, a
// constant-time comparison, any use of the activity journal, and the reply.
type Step = "load" | "hash" | "compare" | "journal" | "reply";
let steps: Step[] | undefined;
function watch<T extends object>(target: T, key: keyof T, step: Step, when: (...args: unknown[]) => boolean = () => true) {
  const original = target[key] as (...args: unknown[]) => unknown;
  (target as Record<keyof T, unknown>)[key] = function (this: unknown, ...args: unknown[]) {
    if (steps && when(...args)) steps.push(step);
    return original.apply(this, args);
  };
}
watch(fs, "statSync", "load", path => resolve(String(path)) === resolve(file));
watch(Object.getPrototypeOf(crypto.createHash("sha256")), "digest", "hash");
watch(crypto, "timingSafeEqual", "compare");
watch(DatabaseSync.prototype, "prepare", "journal");
watch(ServerResponse.prototype, "end", "reply");
// Named imports of node:fs and node:crypto in the server's modules follow the patched functions.
syncBuiltinESMExports();

const { createApp } = await import("./app.ts");
const { update } = await import("./store.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const address = server.address();
assert.ok(address && typeof address === "object");
const base = "http://127.0.0.1:" + address.port;
const invited = ["one@example.test", "two@example.test", "three@example.test"];
update(d => {
  d.owner = { id: "owner", name: "Owner", email: "owner@example.test" };
  for (const email of invited) d.grants.push({ id: email, email, deviceId: "desk", access: "view", expiresAt: null, inviteUntil: Date.now() + 86400_000, accepted: true });
});

after(() => {
  Date.now = realNow;
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

const post = (path: string, body: object) =>
  fetch(base + path, { method: "POST", headers: { origin, "content-type": "application/json" }, body: JSON.stringify(body) });

/** Asks for a code. Only invited addresses are mailed one, after the reply. */
async function challenge(email: string) {
  inbox.delete(email);
  const response = await post("/api/member/code", { email });
  assert.equal(response.status, 200);
  const { id } = await response.json() as { id: string };
  await new Promise(resolve => setImmediate(resolve));
  return { id, code: inbox.get(email)?.match(/\d{8}/)?.[0] };
}

/** Signs in and lists the steps taken, through the work that runs once the reply is sent. */
async function signIn(id: string, code: string) {
  steps = [];
  try {
    const response = await post("/api/member/sign-in", { id, code });
    const body = await response.text();
    for (let i = 0; i < 3; i++) await new Promise(resolve => setImmediate(resolve));
    return { status: response.status, body, steps };
  } finally {
    steps = undefined;
  }
}

const beforeReply = (taken: Step[]) => taken.slice(0, taken.indexOf("reply"));

function refusals() {
  const db = new DatabaseSync(file + ".activity.sqlite", { readOnly: true });
  try {
    return db.prepare("SELECT user, ip FROM activity WHERE text='Member sign-in code refused' ORDER BY rowid").all().map(row => ({ user: row.user, ip: row.ip }));
  } finally { db.close(); }
}

test("a wrong code does the same work before the reply for invited and unknown addresses, and is recorded after it", async () => {
  const live = await challenge(invited[0]!);
  const unknown = await challenge("nobody@example.test");
  assert.ok(live.code, "an invited address is mailed a code");
  assert.equal(unknown.code, undefined, "an unknown address is not");
  const wrong = live.code === "00000000" ? "00000001" : "00000000";

  const a = await signIn(live.id, wrong);
  const b = await signIn(unknown.id, wrong);
  assert.deepEqual([a.status, a.body], [b.status, b.body], "the same reply");
  assert.equal(a.status, 403);
  assert.deepEqual(beforeReply(a.steps), beforeReply(b.steps), "the same steps before the reply");
  for (const step of ["load", "hash", "compare"] as const) assert.ok(beforeReply(b.steps).includes(step), `an unknown id still does "${step}"`);
  assert.ok(!beforeReply(a.steps).includes("journal"), "nothing is written to the journal before the reply");
  assert.ok(a.steps.lastIndexOf("journal") > a.steps.indexOf("reply"), "the refusal is recorded after the reply");
  assert.ok(!b.steps.includes("journal"), "an id with no challenge records nothing");
  assert.deepEqual(refusals(), [{ user: invited[0], ip: "127.0.0.1" }]);

  // An expired challenge takes the same path as an unknown id, and is not recorded.
  const expiring = await challenge(invited[1]!);
  offset += 300_001;
  try {
    const c = await signIn(expiring.id, expiring.code!);
    assert.deepEqual([c.status, c.body, beforeReply(c.steps)], [b.status, b.body, beforeReply(b.steps)]);
    assert.equal(refusals().length, 1);
  } finally {
    offset -= 300_001;
  }
});

test("a challenge still allows five attempts in all, and a right code still signs in", async () => {
  const { id, code } = await challenge(invited[2]!);
  const wrong = code === "00000000" ? "00000001" : "00000000";
  const before = refusals().length;
  for (let i = 0; i < 4; i++) assert.equal((await signIn(id, wrong)).status, 403);
  assert.equal(refusals().length, before + 4, "each wrong code is recorded");
  assert.equal((await signIn(id, wrong)).status, 403);
  assert.equal((await signIn(id, code!)).status, 403, "the fifth wrong code ends the challenge");

  offset += 60_001;
  try {
    const again = await challenge(invited[2]!);
    const right = await signIn(again.id, again.code!);
    assert.equal(right.status, 204);
    assert.ok(beforeReply(right.steps).includes("compare"));
  } finally {
    offset -= 60_001;
  }
});
