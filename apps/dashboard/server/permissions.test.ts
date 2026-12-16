// Session modes, owner-only administration, temporary overrides, granular permissions, approval and inactivity.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { WebSocket } from "ws";
import { STREAM_RESTART_CLOSE } from "@remote/engine-client";
import type { Grant } from "./store.ts";

const dir = mkdtempSync(join(tmpdir(), "remote-permissions-"));
const origin = "http://localhost:5173";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(dir, "auth.json"), REMOTE_TEST_HEARTBEAT_MS: "100", REMOTE_TEST_APPROVAL_MS: "1500", REMOTE_TEST_DENIAL_MS: "400" });
const { createApp } = await import("./app.ts");
const { load, update, createSession, memberSession } = await import("./store.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const base = "http://127.0.0.1:" + (server.address() as { port: number }).port;
const ws = base.replace("http:", "ws:");
update(d => { d.owner = { id: "owner", name: "Owner", email: "owner@example.test" }; });
const cookie = (token: string) => "__Host-remote_session=" + token;
const owner = cookie(createSession(load().revision));
const realNow = Date.now;
let offset = 0;
Date.now = () => realNow() + offset;

after(() => {
  Date.now = realNow;
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

/** These tests move the clock: keep the owner's sign-in recently verified, as the dashboard's "Confirm it's you" would. */
const fresh = () => update(d => { for (const s of Object.values(d.sessions)) if (s.member === undefined) s.verifiedAt = Date.now(); });
const api = (path: string, method = "GET", body?: object, as = owner) =>
  (method !== "GET" && fresh(), fetch(base + path, { method, headers: { origin, cookie: as, "content-type": "application/json" }, body: body && JSON.stringify(body) }));

async function receive(socket: WebSocket, ms = 3000) {
  const [payload] = await once(socket, "message", { signal: AbortSignal.timeout(ms) });
  return JSON.parse(payload.toString());
}

/** Resolves with the next message, or undefined if none arrives within `ms`. */
function quiet(socket: WebSocket, ms = 300) {
  return new Promise<unknown>(resolve => {
    const timer = setTimeout(() => { socket.off("message", on); resolve(undefined); }, ms);
    const on = (data: Buffer) => { clearTimeout(timer); resolve(JSON.parse(data.toString())); };
    socket.once("message", on);
  });
}

/** Every message a host gets, so back-to-back stop and start frames are never missed. */
function recorder(socket: WebSocket) {
  const queue: { op: string; [key: string]: unknown }[] = [];
  socket.on("message", (data: Buffer) => { try { queue.push(JSON.parse(data.toString())); } catch { /* binary */ } });
  const take = async (op: string, ms = 3000) => {
    for (const end = realNow() + ms; realNow() < end;) {
      const i = queue.findIndex(m => m.op === op);
      if (i >= 0) return queue.splice(i, 1)[0]!;
      await new Promise(resolve => setTimeout(resolve, 10));
    }
    throw new Error("The host got no " + op);
  };
  return { queue, take };
}

async function pair(name: string) {
  const enrolling = new WebSocket(ws + "/api/enroll");
  await once(enrolling, "open");
  const reply = receive(enrolling);
  enrolling.send(JSON.stringify({ op: "enroll", name, type: "desktop" }));
  const { code } = await reply;
  const enrolled = receive(enrolling);
  assert.equal((await api("/api/devices", "POST", { pairingCode: code })).status, 201);
  const { deviceId, credential } = await enrolled;
  const host = new WebSocket(ws + "/api/host", { headers: { authorization: "Bearer " + credential, "x-remote-device": deviceId } });
  assert.equal((await receive(host)).op, "paired");
  // Hosts report health as soon as they are accepted; viewers are refused until then.
  host.send(JSON.stringify({ op: "health", enabled: true, uptime: 1, monitors: [] }));
  await new Promise(r => setTimeout(r, 25));
  return { host, id: deviceId as string, ...recorder(host) };
}

function grant(email: string, deviceId: string, access: "full" | "user" | "view") {
  // Elevated keys are opt-in for members: these grants turn them on, as the owner would for Full Access.
  update(d => { d.grants.push({ id: "g-" + email + deviceId, email, deviceId, access, expiresAt: null, inviteUntil: Date.now() + 60_000, accepted: true,
    permissions: { elevated: true } } as Grant); });
  return cookie(memberSession(email));
}

/** Opens a stream asking for `mode` and returns the viewer with the first message the server sent it. */
async function connect(id: string, as: string, mode?: string) {
  const viewer = new WebSocket(ws + "/api/stream/" + id, { headers: { origin, cookie: as } });
  await once(viewer, "open");
  // A refused stream closes without a first message.
  let code: number | undefined;
  const first = Promise.race([receive(viewer), once(viewer, "close").then(([c]) => { code = c; return undefined; })]);
  viewer.send(JSON.stringify(mode === undefined ? {} : { access: mode }));
  return { viewer, first: await first, code };
}

const closeCode = async (socket: WebSocket) => (await once(socket, "close", { signal: AbortSignal.timeout(3000) }))[0] as number;

test("the chosen mode is enforced, never above the maximum, and View Only is genuine even for the owner", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Modes");
  // The owner asks for View Only: the host and the viewer both get view, and input ends the stream.
  const looking = await connect(id, owner, "view");
  assert.equal(looking.first.access, "view");
  assert.deepEqual(looking.first.permissions, { input: false, elevated: false, displays: true, clipboard: false, files: false, audio: true });
  assert.equal((await take("start")).access, "view");
  const ended = closeCode(looking.viewer);
  looking.viewer.send("move 1 2");
  assert.equal(await ended, 4001);

  // User Access in the owner's hands still has no elevated keys.
  const using = await connect(id, owner, "user");
  assert.equal(using.first.access, "user");
  await take("start");
  using.viewer.send("move 1 2");
  assert.equal((await take("input")).line, "move 1 2");
  const denied = closeCode(using.viewer);
  using.viewer.send("attention");
  assert.equal(await denied, 4001);

  // An unknown mode is refused outright, and viewers from before the choice get their maximum.
  const refused = await connect(id, owner, "admin");
  assert.equal(refused.first, undefined);
  assert.equal(refused.code, 4003);
  const legacy = await connect(id, owner);
  assert.equal(legacy.first.access, "full");
  legacy.viewer.close();
  await new Promise(resolve => setTimeout(resolve, 100));

  // A User Access member asking for Full gets User; a Full member asking for View gets View.
  const user = grant("user@example.test", id, "user");
  const clamped = await connect(id, user, "full");
  assert.equal(clamped.first.access, "user");
  clamped.viewer.close();
  await new Promise(resolve => setTimeout(resolve, 100));
  const full = grant("full@example.test", id, "full");
  const lowered = await connect(id, full, "view");
  assert.equal(lowered.first.access, "view");
  // A lower mode is not a revocation: the stream stays up across revalidation.
  assert.equal(await quiet(lowered.viewer, 600), undefined);
  assert.equal(lowered.viewer.readyState, WebSocket.OPEN);
  const snapshot = await (await api("/api/dashboard")).json() as { sessions: { access: string; user: string }[]; devices: { id: string; access: string }[] };
  assert.equal(snapshot.sessions.find(s => s.user === "full@example.test")?.access, "view", "sessions show the effective mode");
  const mine = await (await api("/api/dashboard", "GET", undefined, full)).json() as { devices: { id: string; access: string }[] };
  assert.equal(mine.devices.find(x => x.id === id)?.access, "full", "devices show the current maximum");
  lowered.viewer.close();
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
});

test("administration stays the owner's: Full Access members cannot end others' sessions or change device policy", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Admin");
  const full = grant("admin-full@example.test", id, "full");
  const own = await connect(id, owner, "full");
  await take("start");
  const sessions = async (as: string) => (await (await api("/api/dashboard", "GET", undefined, as)).json() as { sessions: { id: string }[] }).sessions;
  const [ownerSession] = await sessions(owner);
  assert.ok(ownerSession);
  assert.equal((await sessions(full)).length, 0, "members see only their own sessions");
  assert.equal((await api("/api/sessions/" + ownerSession.id, "DELETE", undefined, full)).status, 403);
  assert.equal(own.viewer.readyState, WebSocket.OPEN);
  for (const [path, method, body] of [
    ["/api/devices/" + id, "PATCH", { name: "Renamed" }],
    ["/api/devices/" + id + "/policy", "PUT", { requireApproval: false }],
    ["/api/grants/g-admin-full@example.test" + id + "/permissions", "PUT", { files: true }],
    ["/api/overrides", "POST", { deviceId: id, email: "admin-full@example.test", access: "full", minutes: 5 }],
    ["/api/sessions/" + ownerSession.id + "/approve", "POST", {}],
    ["/api/settings", "PUT", {}],
  ] as const) assert.equal((await api(path, method, body, full)).status, 404, path);
  const closed = closeCode(own.viewer);
  assert.equal((await api("/api/sessions/" + ownerSession.id, "DELETE")).status, 204);
  assert.equal(await closed, 4001);

  // A member ends their own session, and the owner ends a member's.
  const theirs = await connect(id, full, "user");
  await take("start");
  const [memberSessionRow] = await sessions(full);
  const byself = closeCode(theirs.viewer);
  assert.equal((await api("/api/sessions/" + memberSessionRow!.id, "DELETE", undefined, full)).status, 204);
  assert.equal(await byself, 4001);
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
});

test("temporary overrides raise access for a while, lower live sessions on expiry and never outlive the grant", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Temporary");
  const email = "temp@example.test";
  assert.equal((await api("/api/overrides", "POST", { deviceId: id, email, access: "full", minutes: 5 })).status, 400, "an override needs a grant");
  const member = grant(email, id, "user");
  assert.equal((await api("/api/overrides", "POST", { deviceId: id, email, access: "full", minutes: 0 })).status, 400);
  assert.equal((await api("/api/overrides", "POST", { deviceId: id, email, access: "admin", minutes: 5 })).status, 400);
  const created = await api("/api/overrides", "POST", { deviceId: id, email, access: "full", minutes: 5 });
  assert.equal(created.status, 201);
  const { id: overrideId } = await created.json() as { id: string };
  const listed = await (await api("/api/dashboard", "GET", undefined, member)).json() as { devices: { id: string; access: string }[]; overrides: { id: string }[] };
  assert.equal(listed.devices.find(x => x.id === id)?.access, "full");
  assert.deepEqual(listed.overrides.map(o => o.id), [overrideId]);

  const raised = await connect(id, member, "full");
  assert.equal(raised.first.access, "full");
  await take("start");
  raised.viewer.send("attention");
  assert.equal((await take("input")).line, "attention");
  // Expiry during the stream: the viewer is told to reconnect, and the reconnect is clamped.
  const lowered = closeCode(raised.viewer);
  offset += 5 * 60_000 + 1;
  assert.equal(await lowered, 4005);
  const again = await connect(id, member, "full");
  assert.equal(again.first.access, "user");
  again.viewer.close();
  await new Promise(resolve => setTimeout(resolve, 100));

  // Revoking the grant takes any override with it.
  await api("/api/overrides", "POST", { deviceId: id, email, access: "full", minutes: 5 });
  update(d => { d.grants = d.grants.filter(g => g.email !== email); });
  const gone = await (await api("/api/dashboard")).json() as { overrides: { email: string; active: boolean }[] };
  assert.ok(gone.overrides.filter(o => o.email === email).every(o => !o.active));
  update(d => d.grants.push({ id: "replacement", email, deviceId: id, access: "view", accepted: true, expiresAt: null, inviteUntil: Date.now() + 60000 }));
  const replacement = await (await api("/api/dashboard", "GET", undefined, member)).json() as { devices: { id: string; access: string }[] };
  assert.equal(replacement.devices.find(device => device.id === id)?.access, "view", "a new grant never inherits a revoked override");
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
  assert.ok(!JSON.stringify(load()).includes(id), "removing the device removes its policy and overrides");
});

test("granular permissions and device privacy apply to live sessions, the owner's included", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Private");
  const email = "granular@example.test";
  const member = grant(email, id, "full");
  const stream = await connect(id, member, "full");
  assert.equal(stream.first.permissions.files, false, "files need an explicit grant");
  assert.equal(stream.first.permissions.clipboard, true);
  const started = await take("start");
  assert.equal((started.permissions as { files: boolean }).files, false, "the host gets the same permissions");
  assert.equal((await api("/api/grants/g-" + email + id + "/permissions", "PUT", { files: true, bogus: true })).status, 400);
  assert.equal(started.access, "full");
  const update1 = receive(stream.viewer);
  assert.equal((await api("/api/grants/g-" + email + id + "/permissions", "PUT", { files: true })).status, 204);
  assert.equal((await update1).permissions.files, true);
  assert.equal((await take("permissions")).id, started.id, "the host is told too");
  // The engine runs in full mode, so losing elevated keys restarts the stream in a lower engine mode.
  const restarted = closeCode(stream.viewer);
  assert.equal((await api("/api/grants/g-" + email + id + "/permissions", "PUT", { elevated: false })).status, 204);
  assert.equal(await restarted, 4005);
  const again = await connect(id, member, "full");
  assert.deepEqual([again.first.access, again.first.permissions.elevated], ["full", false]);
  assert.equal((await take("start")).access, "user", "a host that ignores permissions never runs a full engine without elevated keys");
  const denied = closeCode(again.viewer);
  again.viewer.send("attention");
  assert.equal(await denied, 4001, "a withdrawn elevated permission blocks Ctrl+Alt+Del in Full Access");

  // Device privacy limits everyone.
  assert.equal((await api("/api/devices/" + id + "/policy", "PUT", { privacy: { clipboard: false, elevated: false, microphone: true } })).status, 400);
  assert.equal((await api("/api/devices/" + id + "/policy", "PUT", { privacy: { clipboard: false, elevated: false, audio: false } })).status, 204);
  const mine = await connect(id, owner, "full");
  assert.deepEqual([mine.first.permissions.clipboard, mine.first.permissions.elevated, mine.first.permissions.files, mine.first.permissions.audio], [false, false, true, false]);
  const mineStart = await take("start");
  assert.equal(mineStart.access, "user");
  // Audio frames stop at the dashboard; video still passes.
  const frame = (type: number) => Buffer.concat([Buffer.from(String(mineStart.id), "hex"), Buffer.from([type, 1, 2, 3])]);
  const relayed = once(mine.viewer, "message", { signal: AbortSignal.timeout(3000) });
  host.send(frame(3));
  host.send(frame(1));
  const [payload, isBinary] = await relayed;
  assert.ok(isBinary);
  assert.equal((payload as Buffer)[0], 1, "the audio frame sent first never arrived");
  const blocked = closeCode(mine.viewer);
  mine.viewer.send("attention");
  assert.equal(await blocked, 4001);
  const snapshot = await (await api("/api/dashboard")).json() as { devices: { id: string; policy?: { privacy: { clipboard: boolean } } }[]; events: { text: string }[] };
  assert.equal(snapshot.devices.find(x => x.id === id)?.policy?.privacy.clipboard, false);
  for (const change of ["files on", "elevated off"])
    assert.ok(snapshot.events.some(e => e.text === "Permissions changed for granular@example.test: " + change), "permission changes are recorded");
  assert.ok(snapshot.events.some(e => /clipboard blocked/.test(e.text)));
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
});

test("optional approval holds a member's stream until the owner decides, and survives a reconnect", { timeout: 15000 }, async () => {
  const { host, id, take, queue } = await pair("Approval");
  assert.equal((await api("/api/devices/" + id + "/policy", "PUT", { requireApproval: true })).status, 204);
  const member = grant("approve@example.test", id, "full");
  update(d => { (d.members ??= []).push({ email: "approve@example.test", name: "Same Name", emailVerified: false, createdAt: new Date().toISOString() }); });
  const waiting = await connect(id, member, "user");
  assert.deepEqual(waiting.first, { pending: "approval" });
  waiting.viewer.send("move 1 2");
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.equal(queue.length, 0, "nothing reaches the host before approval");
  const snapshot = await (await api("/api/dashboard")).json() as { sessions: { id: string; pending: boolean; email: string; emailVerified: boolean; user: string }[] };
  const pending = snapshot.sessions.find(s => s.pending)!;
  assert.ok(pending);
  assert.deepEqual([pending.user, pending.email, pending.emailVerified], ["Same Name", "approve@example.test", false]);
  assert.equal((await api("/api/sessions/" + pending.id + "/approve", "POST", {}, member)).status, 404);
  const intro = receive(waiting.viewer);
  assert.equal((await api("/api/sessions/" + pending.id + "/approve", "POST", {})).status, 204);
  assert.equal((await intro).access, "user");
  await take("start");
  const audit = await (await api("/api/dashboard")).json() as { events: { text: string }[] };
  assert.ok(audit.events.some(e => e.text.includes("Approved Same Name <approve@example.test> (Email not verified)")));
  // A dropped connection reconnects without asking again.
  waiting.viewer.terminate();
  await take("stop");
  const back = await connect(id, member, "user");
  assert.equal(back.first.access, "user");
  await take("start");
  back.viewer.close(STREAM_RESTART_CLOSE);
  await take("stop");
  const adjusted = await connect(id, member, "user");
  assert.equal(adjusted.first.access, "user", "a quality change keeps the approved access");
  await take("start");
  adjusted.viewer.close(STREAM_RESTART_CLOSE);
  await take("stop");
  const higher = await connect(id, member, "full");
  assert.deepEqual(higher.first, { pending: "approval" }, "the earlier consent cannot authorize higher access");
  const higherClosed = closeCode(higher.viewer);
  higher.viewer.close(STREAM_RESTART_CLOSE);
  await higherClosed;

  // A deliberate new session asks again; the owner can refuse it, or it times out.
  const refused = await connect(id, member, "user");
  assert.deepEqual(refused.first, { pending: "approval" });
  const [row] = (await (await api("/api/dashboard")).json() as { sessions: { id: string }[] }).sessions;
  const no = closeCode(refused.viewer);
  assert.equal((await api("/api/sessions/" + row!.id, "DELETE")).status, 204);
  assert.equal(await no, 4003);
  // Asking again at once is refused without bothering the owner, until the cooldown passes.
  const again = await connect(id, member, "user");
  assert.equal(again.first, undefined);
  assert.equal(again.code, 4003);
  await new Promise(r => setTimeout(r, 450));
  const slow = await connect(id, member, "user");
  assert.deepEqual(slow.first, { pending: "approval" });
  assert.equal(await closeCode(slow.viewer), 4001);
  // The owner never waits.
  const mine = await connect(id, owner, "full");
  assert.equal(mine.first.access, "full");
  mine.viewer.close();
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
});

test("inactivity ends control sessions, and an interrupted connection neither resets nor adds to it", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Idle");
  update(d => { d.server.session_idle_timeout_minutes = 1; });
  try {
    const first = await connect(id, owner, "user");
    await take("start");
    offset += 40_000;
    first.viewer.close(STREAM_RESTART_CLOSE);
    await take("stop");
    // Two minutes offline do not count, and the 40 seconds before still do.
    offset += 120_000;
    const back = await connect(id, owner, "user");
    await take("start");
    assert.equal(await quiet(back.viewer, 400), undefined);
    const ended = closeCode(back.viewer);
    offset += 21_000;
    assert.equal(await ended, 4001);
    // View Only has no input to wait for and is never idle.
    const looking = await connect(id, owner, "view");
    await take("start");
    offset += 120_000;
    assert.equal(await quiet(looking.viewer, 400), undefined);
    assert.equal(looking.viewer.readyState, WebSocket.OPEN);
    looking.viewer.close();
  } finally {
    update(d => { d.server.session_idle_timeout_minutes = 30; });
    host.terminate();
    await api("/api/devices/" + id, "DELETE");
  }
});

test("host privacy lowers even the owner stream without changing dashboard authority", async () => {
  const { host, id, take } = await pair("Local restrictions");
  host.send(JSON.stringify({ op: "health", enabled: true, uptime: 10, monitors: [],
    localAllow: { input: false, elevated: true, displays: false, audio: false } }));
  for (let i = 0; i < 50; i++) {
    const data = await (await api("/api/dashboard")).json() as { devices: { id: string; access: string }[] };
    if (data.devices.find(d => d.id === id)?.access === "view") break;
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  const session = await connect(id, owner, "full");
  assert.equal(session.first.access, "view");
  assert.deepEqual(session.first.permissions, { input: false, elevated: false, audio: false, displays: false, clipboard: false, files: false });
  assert.equal((await take("start")).access, "view");
  assert.equal((await api("/api/devices/" + id, "PATCH", { name: "Renamed" })).status, 204);
  session.viewer.close();
  host.terminate();
});
