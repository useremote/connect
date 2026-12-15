// Session history: only the owner deletes ended sessions or clears them, running sessions stay, each deletion is
// recorded as a security event that survives clearing, and the mode a stream ran with is listed.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";

const dir = mkdtempSync(join(tmpdir(), "remote-history-"));
const origin = "http://localhost:5173";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(dir, "auth.json") });
const { createApp } = await import("./app.ts");
const { load, update, createSession, memberSession, hashToken } = await import("./store.ts");
const { beginStream, finishStream, records } = await import("./activity.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const addr = server.address();
assert.ok(addr && typeof addr === "object");
const base = "http://127.0.0.1:" + addr.port;

update(d => {
  d.owner = { id: "owner", name: "Owner", email: "owner@example.test" };
  d.devices.push({ id: "desk", name: "Desk", type: "desktop", credentialHash: "", settings: {} } as never);
  d.grants.push({ id: "grant", deviceId: "desk", email: "member@example.test", access: "view", accepted: true, expiresAt: null, inviteUntil: 0 } as never);
});
const owner = "__Host-remote_session=" + createSession(load().revision);
const member = "__Host-remote_session=" + memberSession("member@example.test");

after(() => {
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

function api(path: string, method = "GET", body?: object, cookie = owner, from = origin) {
  return fetch(base + path, { method, headers: { origin: from, cookie, "content-type": "application/json" }, body: body && JSON.stringify(body) });
}

let n = 0;
function stream(access?: "full" | "user" | "view", ended = true, userId = "owner") {
  const id = (++n).toString(16).padStart(32, "0");
  beginStream("owner", id, userId, userId === "owner" ? "Owner" : "member@example.test", "Desk", Date.now() - 60_000, "Edge on Windows", access);
  if (ended) finishStream(id, "Viewer disconnected");
  return id;
}

const historyIds = () => records("owner").history.map(h => h.id);
const historyEvents = () => records("owner").events.filter(e => e.tag === "History");

test("ended sessions list the mode they ran with, and older or invalid modes are left blank", async () => {
  const full = stream("full"), view = stream("view"), none = stream(undefined), bad = stream("admin" as never);
  const listed = new Map(records("owner").history.map(h => [h.id, h.access]));
  assert.deepEqual([full, view, none, bad].map(id => listed.get(id)), ["full", "view", "", ""]);
  const body = await (await api("/api/dashboard")).json() as { history: { id: string; access: string }[]; events: { kind: string; tag: string }[] };
  assert.equal(body.history.find(h => h.id === view)?.access, "view");
  assert.ok(body.events.every(e => e.kind === (["Sign-in", "Pairing", "Invite", "User", "History"].includes(e.tag) ? "security" : "activity")));
  assert.ok(body.events.some(e => e.kind === "security"), "the owner's sign-in is a security event");
});

test("members cannot delete or clear history, and their own list still shows only their sessions", async () => {
  const mine = stream("view", true, hashToken("member@example.test"));
  const ownerOnly = stream("full");
  assert.equal((await api("/api/history/sessions/" + ownerOnly, "DELETE", undefined, member)).status, 404, "members never reach the route");
  assert.equal((await api("/api/history/sessions", "DELETE", { confirm: "clear" }, member)).status, 404);
  assert.equal((await api("/api/history/sessions/" + mine, "DELETE", undefined, "")).status, 401);
  assert.ok(historyIds().includes(ownerOnly) && historyIds().includes(mine));
  const body = await (await api("/api/dashboard", "GET", undefined, member)).json() as { history: { id: string; access: string }[]; events: unknown[] };
  assert.deepEqual(body.history.map(h => [h.id, h.access]), [[mine, "view"]]);
  assert.deepEqual(body.events, []);
});

test("the owner deletes one ended session, and the deletion is recorded with who and where", async () => {
  const id = stream("user");
  const before = historyEvents().length;
  assert.equal((await api("/api/history/sessions/" + id, "DELETE", undefined, owner, "https://evil.example")).status, 403, "cross-origin is refused");
  assert.equal((await api("/api/history/sessions/" + id, "DELETE")).status, 204);
  assert.ok(!historyIds().includes(id));
  const events = historyEvents();
  assert.equal(events.length, before + 1);
  assert.deepEqual([events[0]!.user, events[0]!.text, events[0]!.target, events[0]!.kind], ["Owner", "Session record deleted", "Desk", "security"]);
  assert.ok(String(events[0]!.ip));
  assert.equal((await api("/api/history/sessions/" + id, "DELETE")).status, 404, "a second delete finds nothing and records nothing");
  assert.equal(historyEvents().length, before + 1);
  assert.equal((await api("/api/history/sessions/" + "x".repeat(65), "DELETE")).status, 404);
});

test("a running session is never deleted or cleared", async () => {
  const running = stream("full", false);
  assert.equal((await api("/api/history/sessions/" + running, "DELETE")).status, 404);
  assert.equal((await api("/api/history/sessions", "DELETE", { confirm: "clear" })).status, 200);
  finishStream(running, "Viewer disconnected");
  assert.deepEqual(historyIds(), [running], "it is listed once it ends");
});

test("clearing needs confirmation, keeps every event, and records how many sessions it removed", async () => {
  stream("full");
  stream("view");
  const kept = historyIds().length;
  assert.equal((await api("/api/history/sessions", "DELETE", {})).status, 400);
  assert.equal((await api("/api/history/sessions", "DELETE", { confirm: "yes" })).status, 400);
  assert.equal(historyIds().length, kept);
  const eventsBefore = records("owner").events.map(e => e.id);
  const response = await api("/api/history/sessions", "DELETE", { confirm: "clear" });
  assert.equal(response.status, 200);
  assert.deepEqual(await response.json(), { deleted: kept });
  assert.deepEqual(historyIds(), []);
  const after = records("owner").events;
  assert.ok(eventsBefore.every(id => after.some(e => e.id === id)), "no event is removed");
  assert.deepEqual([after[0]!.text, after[0]!.target], ["Session history cleared", `${kept} sessions`]);
  const count = historyEvents().length;
  assert.equal((await api("/api/history/sessions", "DELETE", { confirm: "clear" })).status, 200, "clearing an empty history succeeds");
  assert.equal(historyEvents().length, count, "and records nothing");
});
