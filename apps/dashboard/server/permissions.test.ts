// Session modes, who may administer what, temporary overrides, granular permissions, approval and inactivity.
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
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(dir, "auth.json"), REMOTE_TEST_HEARTBEAT_MS: "100000", REMOTE_TEST_APPROVAL_MS: "1500", REMOTE_TEST_DENIAL_MS: "400" });
const { createApp } = await import("./app.ts");
const { pairDevice } = await import("./pair-for-tests.ts");
const { load, update, createSession, memberSession } = await import("./store.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const base = "http://127.0.0.1:" + (server.address() as { port: number }).port;
const ws = base.replace("http:", "ws:");
update(d => { d.owner = { id: "owner", name: "Owner", username: "owner" }; });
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
  update(d => { for (const s of Object.values(d.sessions)) if (s.member === undefined) s.verifiedAt = Date.now(); });
  const { deviceId, credential } = await pairDevice(base, origin, owner, name);
  const host = new WebSocket(ws + "/api/host", { headers: { authorization: "Bearer " + credential, "x-remote-device": deviceId } });
  assert.equal((await receive(host)).op, "paired");
  // Hosts report health as soon as they are accepted; viewers are refused until then.
  host.send(JSON.stringify({ op: "health", enabled: true, files: { restricted: true }, uptime: 1, monitors: [] }));
  await new Promise(r => setTimeout(r, 25));
  return { host, id: deviceId as string, ...recorder(host) };
}

function grant(username: string, deviceId: string, access: "full" | "user" | "view") {
  // Deliberately store a legacy elevated grant.
  update(d => { d.grants.push({ id: "g-" + username + deviceId, userId: username, deviceId, access, expiresAt: null, inviteUntil: Date.now() + 60_000, accepted: true,
    permissions: { elevated: true } } as Grant);
    if (!d.members?.some(m => m.username === username)) (d.members ??= []).push({ id: username, username, name: username, createdAt: new Date().toISOString() }); });
  return cookie(memberSession(username));
}

/** Opens a stream asking for `mode` and returns the viewer with the first message the server sent it. */
async function connect(id: string, as: string, mode?: string, replaceSession?: string) {
  const viewer = new WebSocket(ws + "/api/stream/" + id, { headers: { origin, cookie: as } });
  await once(viewer, "open");
  // A refused stream closes without a first message.
  let code: number | undefined;
  const first = Promise.race([receive(viewer), once(viewer, "close").then(([c]) => { code = c; return undefined; })]);
  viewer.send(JSON.stringify({ access: mode, replaceSession }));
  return { viewer, first: await first, code };
}

const closeCode = async (socket: WebSocket, ms = 3000) => (await once(socket, "close", { signal: AbortSignal.timeout(ms) }))[0] as number;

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
  const user = grant("user", id, "user");
  const clamped = await connect(id, user, "full");
  assert.equal(clamped.first.access, "user");
  clamped.viewer.close();
  await new Promise(resolve => setTimeout(resolve, 100));
  const full = grant("full", id, "full");
  const lowered = await connect(id, full, "view");
  assert.equal(lowered.first.access, "view");
  // A lower mode is not a revocation: the stream stays up across revalidation.
  assert.equal(await quiet(lowered.viewer, 600), undefined);
  assert.equal(lowered.viewer.readyState, WebSocket.OPEN);
  const snapshot = await (await api("/api/dashboard")).json() as { sessions: { access: string; user: string }[]; devices: { id: string; access: string }[] };
  assert.equal(snapshot.sessions.find(s => s.user === "full")?.access, "view", "sessions show the effective mode");
  const mine = await (await api("/api/dashboard", "GET", undefined, full)).json() as { devices: { id: string; access: string }[] };
  assert.equal(mine.devices.find(x => x.id === id)?.access, "user", "devices show the current maximum");
  lowered.viewer.close();
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
});

test("Users see every session but end only their own; device policy and settings stay with Admins", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Admin");
  const full = grant("admin-full", id, "full");
  const own = await connect(id, owner, "full");
  await take("start");
  const sessions = async (as: string) => (await (await api("/api/dashboard", "GET", undefined, as)).json() as { sessions: { id: string; canDisconnect: boolean; role: string; ip?: string }[] }).sessions;
  const [ownerSession] = await sessions(owner);
  assert.ok(ownerSession);
  assert.equal(Object.hasOwn(await (await api("/api/dashboard", "GET", undefined, full)).json() as object, "server"), false);
  const seen = await sessions(full);
  assert.deepEqual(seen.map(s => [s.id, s.role, s.canDisconnect]), [[ownerSession.id, "Owner", false]], "a User sees the Owner's session but can't end it");
  assert.ok(!seen[0]!.ip, "network details stay with Admins");
  assert.equal((await api("/api/sessions/" + ownerSession.id, "DELETE", undefined, full)).status, 403);
  assert.equal(own.viewer.readyState, WebSocket.OPEN);
  for (const [path, method, body] of [
    ["/api/devices/" + id, "PATCH", { name: "Renamed" }],
    ["/api/devices/" + id + "/policy", "PUT", { requireApproval: false }],
    ["/api/grants/g-admin-full" + id + "/permissions", "PUT", { files: true }],
    ["/api/overrides", "POST", { deviceId: id, userId: "admin-full", access: "full", minutes: 5 }],
    ["/api/sessions/" + ownerSession.id + "/approve", "POST", {}],
    ["/api/settings", "PUT", { role: "Owner", native_host_enabled: false }],
    ["/api/invitations", "POST", { role: "Admin", allDevices: true, delivery: "copy", access: "full" }],
    ["/api/users/admin-full/permissions", "PUT", { role: "Admin", permissions: { elevated: true } }],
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
  const username = "temp";
  assert.equal((await api("/api/overrides", "POST", { deviceId: id, userId: username, access: "full", minutes: 5 })).status, 400, "an override needs a grant");
  const member = grant(username, id, "view");
  assert.equal((await api("/api/overrides", "POST", { deviceId: id, userId: username, access: "full", minutes: 0 })).status, 400);
  assert.equal((await api("/api/overrides", "POST", { deviceId: id, userId: username, access: "admin", minutes: 5 })).status, 400);
  assert.equal((await api("/api/overrides", "POST", { deviceId: id, userId: username, access: "full", minutes: 5 })).status, 400);
  const created = await api("/api/overrides", "POST", { deviceId: id, userId: username, access: "user", minutes: 5 });
  assert.equal(created.status, 201);
  const { id: overrideId } = await created.json() as { id: string };
  const listed = await (await api("/api/dashboard", "GET", undefined, member)).json() as { devices: { id: string; access: string }[]; overrides: { id: string }[] };
  assert.equal(listed.devices.find(x => x.id === id)?.access, "user");
  assert.deepEqual(listed.overrides.map(o => o.id), [overrideId]);

  const raised = await connect(id, member, "full");
  assert.equal(raised.first.access, "user");
  await take("start");
  assert.equal(raised.first.permissions.elevated, false);
  // Expiry during the stream: the viewer is told to reconnect, and the reconnect is clamped.
  const lowered = closeCode(raised.viewer);
  offset += 5 * 60_000 + 1;
  assert.equal(await lowered, 4005);
  const again = await connect(id, member, "full");
  assert.equal(again.first.access, "view");
  again.viewer.close();
  await new Promise(resolve => setTimeout(resolve, 100));

  // Revoking the grant takes any override with it.
  await api("/api/overrides", "POST", { deviceId: id, userId: username, access: "user", minutes: 5 });
  update(d => { d.grants = d.grants.filter(g => g.userId !== username); });
  const gone = await (await api("/api/dashboard")).json() as { overrides: { username: string; active: boolean }[] };
  assert.ok(gone.overrides.filter(o => o.username === username).every(o => !o.active));
  update(d => d.grants.push({ id: "replacement", userId: username, deviceId: id, access: "view", accepted: true, expiresAt: null, inviteUntil: Date.now() + 60000 }));
  const replacement = await (await api("/api/dashboard", "GET", undefined, member)).json() as { devices: { id: string; access: string }[] };
  assert.equal(replacement.devices.find(device => device.id === id)?.access, "view", "a new grant never inherits a revoked override");
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
  assert.ok(!JSON.stringify(load()).includes(id), "removing the device removes its policy and overrides");
});

test("User streams reject elevated input even with legacy full grants", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Elevated on Control");
  // Simulate a legacy full grant.
  const allowed = grant("elevated-user", id, "full");
  const on = await connect(id, allowed, "user");
  assert.deepEqual([on.first.access, on.first.permissions.input, on.first.permissions.elevated], ["user", true, false]);
  const start = await take("start");
  assert.deepEqual([start.access, start.admin], ["user", false]);
  const blocked = closeCode(on.viewer);
  on.viewer.send("attention");
  assert.equal(await blocked, 4001);
  await new Promise(resolve => setTimeout(resolve, 100));

  // Without the permission the same Control stream rejects them, and the engine stays in user mode.
  const plain = grant("plain-user", id, "user");
  update(d => { d.grants.find(g => g.id === "g-plain-user" + id)!.permissions = { elevated: false }; });
  const off = await connect(id, plain, "user");
  assert.deepEqual([off.first.access, off.first.permissions.elevated], ["user", false]);
  assert.equal((await take("start")).access, "user");
  const refused = closeCode(off.viewer);
  off.viewer.send("attention");
  assert.equal(await refused, 4001);

  // View Only sends no input at all, permission or not.
  const looking = await connect(id, allowed, "view");
  assert.deepEqual([looking.first.access, looking.first.permissions.input, looking.first.permissions.elevated], ["view", false, false]);
  await take("start");
  const stopped = closeCode(looking.viewer);
  looking.viewer.send("attention");
  assert.equal(await stopped, 4001);
  host.close();
});

test("granular permissions and device privacy apply to live sessions, the owner's included", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Private");
  const username = "granular";
  const member = grant(username, id, "full");
  const stream = await connect(id, member, "full");
  assert.equal(stream.first.permissions.files, false, "files need an explicit grant");
  assert.equal(stream.first.permissions.clipboard, false, "clipboard sync is opt-in");
  const started = await take("start");
  assert.equal((started.permissions as { files: boolean }).files, false, "the host gets the same permissions");
  assert.equal((await api("/api/grants/g-" + username + id + "/permissions", "PUT", { files: true, bogus: true })).status, 400);
  assert.equal(started.access, "user");
  const update1 = receive(stream.viewer);
  assert.equal((await api("/api/grants/g-" + username + id + "/permissions", "PUT", { files: true })).status, 204);
  assert.equal((await update1).permissions.files, true);
  assert.equal((await take("permissions")).id, started.id, "the host is told too");
  assert.equal((await api("/api/grants/g-" + username + id + "/permissions", "PUT", { elevated: true })).status, 400);
  assert.equal((await api("/api/grants/g-" + username + id + "/permissions", "PUT", { elevated: false })).status, 204);
  stream.viewer.close();
  await take("stop");
  const again = await connect(id, member, "full");
  assert.deepEqual([again.first.access, again.first.permissions.elevated], ["user", false], "Control without elevated keys is User access");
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
    assert.ok(snapshot.events.some(e => e.text === "Permissions changed for granular: " + change), "permission changes are recorded");
  assert.ok(snapshot.events.some(e => /clipboard blocked/.test(e.text)));
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
});

test("optional approval holds a member's stream until the owner decides, and survives a reconnect", { timeout: 15000 }, async () => {
  const { host, id, take, queue } = await pair("Approval");
  assert.equal((await api("/api/devices/" + id + "/policy", "PUT", { requireApproval: true })).status, 204);
  const member = grant("approve", id, "full");
  update(d => { d.members!.find(m => m.username === "approve")!.name = "Same Name"; });
  const waiting = await connect(id, member, "user");
  assert.deepEqual(waiting.first, { pending: "approval" });
  waiting.viewer.send("move 1 2");
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.equal(queue.length, 0, "nothing reaches the host before approval");
  const snapshot = await (await api("/api/dashboard")).json() as { sessions: { id: string; pending: boolean; username: string; user: string }[] };
  const pending = snapshot.sessions.find(s => s.pending)!;
  assert.ok(pending);
  assert.deepEqual([pending.user, pending.username], ["Same Name", "approve"]);
  assert.equal((await api("/api/sessions/" + pending.id + "/approve", "POST", {}, member)).status, 404);
  const intro = receive(waiting.viewer);
  assert.equal((await api("/api/sessions/" + pending.id + "/approve", "POST", {})).status, 204);
  assert.equal((await intro).access, "user");
  await take("start");
  const audit = await (await api("/api/dashboard")).json() as { events: { text: string }[] };
  assert.ok(audit.events.some(e => e.text.includes("Approved Same Name (approve)")));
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
  assert.equal(higher.first.access, "user", "full is clamped to the previously approved Control level");
  const higherClosed = closeCode(higher.viewer);
  higher.viewer.close();
  await higherClosed;

  // A deliberate new session asks again; the owner can refuse it, or it times out.
  const refused = await connect(id, member, "user");
  assert.deepEqual(refused.first, { pending: "approval" });
  const rows = (await (await api("/api/dashboard")).json() as { sessions: { id: string; pending: boolean }[] }).sessions;
  const row = rows.find(s => s.pending);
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

test("only the Owner promotes or demotes Admins, and Admins edit Users but not the Owner or each other", async () => {
  const { host, id, take } = await pair("Role controls");
  const [delegate, other, direct] = ["delegate", "other-admin", "direct-access"];
  const admin = grant(delegate, id, "user");
  const demoted = grant(other, id, "user");
  const member = grant(direct, id, "full");
  const path = (username: string) => "/api/users/" + username + "/permissions";
  const grantId = "g-" + direct + id;
  try {
    // A User has no access to the endpoint at all.
    assert.equal((await api(path(direct), "PUT", { role: "Admin" }, member)).status, 404);
    assert.equal((await api(path(delegate), "PUT", { role: "Admin" })).status, 204);
    assert.equal((await api(path(other), "PUT", { role: "Admin" })).status, 204);
    assert.equal(load().members?.find(m => m.username === delegate)?.role, "Admin");
    // An Admin has every permission on every device, so nothing is edited one by one.
    const full = load().grants.find(g => g.userId === delegate)!;
    assert.deepEqual([full.access, full.allDevices, full.permissions], ["full", true, { clipboard: true, files: true, elevated: true, terminal: true }]);
    assert.equal((await api(path(delegate), "PUT", { permissions: { files: false } })).status, 400);
    // Admins can't change the Owner, other Admins, or anyone's role.
    assert.equal((await api("/api/users/owner/permissions", "PUT", { role: "User" }, admin)).status, 403);
    assert.equal((await api(path(other), "PUT", { role: "User" }, admin)).status, 403);
    assert.equal((await api(path(other), "PUT", { expiresInMinutes: 30 }, admin)).status, 403);
    assert.equal((await api(path(direct), "PUT", { role: "Admin" }, admin)).status, 403);
    assert.equal(load().members?.find(m => m.username === direct)?.role, undefined);
    assert.equal((await api(path(direct), "PUT", { role: "Owner" }, admin)).status, 400);
    assert.equal((await api(path(direct), "PUT", { grants: [{ id: "another grant", access: "view" }] }, admin)).status, 404);
    // They do edit Users: access, then permissions one by one.
    assert.equal((await api(path(direct), "PUT", { access: "view", permissions: { files: true } }, admin)).status, 400, "file transfer needs Control");
    assert.equal((await api(path(direct), "PUT", { access: "view", permissions: { terminal: true } }, admin)).status, 400, "so does the terminal");
    assert.equal(load().grants.find(g => g.id === grantId)!.access, "user", "a refused change changes nothing");
    assert.equal((await api(path(direct), "PUT", { access: "view" }, admin)).status, 204);
    const current = await connect(id, member, "full");
    assert.equal((await take("start")).access, "view");
    assert.equal(current.first.permissions.files, false, "View Only never has file transfer");
    assert.equal(current.first.permissions.clipboard, false);
    current.viewer.terminate();
    await take("stop");
    assert.equal(load().grants.find(g => g.id === grantId)!.access, "view");
    host.send(JSON.stringify({ op: "health", enabled: true, liveAccess: true, uptime: 2, monitors: [] }));
    const elevated = await connect(id, demoted, "full");
    assert.equal((await take("start")).admin, true);
    const reduced = receive(elevated.viewer);
    assert.equal((await api(path(other), "PUT", { role: "User" })).status, 204);
    assert.equal(load().members?.find(m => m.username === other)?.role, undefined);
    const hostChange = await take("access");
    assert.deepEqual([hostChange.admin, hostChange.access, (await reduced).permissions.elevated], [false, "user", false]);
    elevated.viewer.close();
    await take("stop");
    const reconnect = await connect(id, demoted, "full");
    assert.deepEqual([reconnect.first.access, reconnect.first.permissions.elevated, (await take("start")).admin], ["user", false, false]);
    reconnect.viewer.close();
    await take("stop");
    assert.equal((await api(path(direct), "PUT", { role: "Admin" }, member)).status, 404);
  } finally {
    host.terminate();
    await api("/api/devices/" + id, "DELETE");
  }
});

test("a busy-device takeover requires an admin and confirmation of the live session", async () => {
  const { host, id, take } = await pair("Takeover");
  const adminName = "takeover-admin";
  const member = grant("watching", id, "user");
  const admin = grant(adminName, id, "user");
  const adminPath = "/api/users/" + adminName + "/permissions";
  assert.equal((await api(adminPath, "PUT", { role: "Admin", grants: [] })).status, 204);
  try {
    const prior = await connect(id, member, "user");
    const start = await take("start");
    // Without a confirmed takeover by someone who may end the session, a second connection only joins as a viewer.
    for (const [as, replace] of [[member, String(start.id)], [admin, undefined], [admin, "stale-session-id"]] as const) {
      const joined = await connect(id, as, "user", replace);
      assert.equal(joined.code, undefined);
      assert.equal(joined.first.shared, true);
      assert.equal(joined.first.access, "view");
      joined.viewer.terminate();
    }
    assert.equal(prior.viewer.readyState, WebSocket.OPEN);
    const ended = closeCode(prior.viewer);
    const winner = await connect(id, admin, "view", String(start.id));
    // The previous controller is told to connect again: it comes back as a viewer of the new stream.
    assert.equal(await ended, 4014);
    assert.equal((await take("stop")).id, start.id);
    assert.equal((await take("start")).access, "view");
    assert.equal(winner.first.access, "view");
    const snapshot = await (await api("/api/dashboard")).json() as { history: { result: string }[]; events: { text: string }[] };
    assert.ok(snapshot.history.some(row => row.result === "Ended by administrator takeover"));
    assert.ok(snapshot.events.some(event => event.text === "Took over watching's session"));
    winner.viewer.terminate();
  } finally {
    host.terminate();
    await api("/api/devices/" + id, "DELETE");
  }
});

test("personal settings are validated and isolated from the server and other users", async () => {
  const { host, id } = await pair("Personal settings");
  const member = grant("pref-viewer", id, "user");
  const other = grant("pref-other", id, "user");
  update(d => {
    d.server.max_allowed_frame_rate = 45;
    d.members = [...d.members ?? [], { id: "pref-viewer", username: "pref-viewer", name: "Viewer", createdAt: new Date().toISOString() }];
  });
  try {
    assert.equal((await api("/api/preferences", "PUT", { theme: "light", max_allowed_frame_rate: 120 }, member)).status, 400);
    assert.equal((await api("/api/preferences", "PUT", { theme: "light", fullscreen_on_start: true, check_updates: true, stream_fps: 30, mouse_sensitivity: 1.2 }, member)).status, 200);
    assert.equal((await api("/api/settings", "PUT", { instance_name: "Changed" }, member)).status, 404);
    assert.equal((await api("/api/devices/" + id, "PATCH", { name: "Changed" }, member)).status, 404);
    const dashboard = async (as: string) => (await api("/api/dashboard", "GET", undefined, as)).json() as Promise<{ personal: Record<string, unknown> }>;
    const personal = (await dashboard(member)).personal;
    assert.deepEqual([personal.theme, personal.fullscreen_on_start, personal.check_updates, personal.stream_fps, personal.mouse_sensitivity], ["light", true, true, 30, 1.2]);
    assert.equal((await dashboard(other)).personal.theme, "dark");
    assert.equal((await dashboard(owner)).personal.theme, "dark");
    // Touchscreen input was removed. Its old keys are ignored, whether a page sends them or they are saved.
    assert.equal((await api("/api/preferences", "PUT", { touch_input: "native", touch_screen: true, touch_sensitivity: 3, stream_fps: 30 }, member)).status, 200);
    update(d => { const m = d.members?.find(m => m.id === "pref-viewer"); if (m) m.preferences = { ...m.preferences, touch_input: "native", touch_screen: true }; });
    const cleaned = (await dashboard(member)).personal;
    for (const key of ["touch_input", "touch_screen", "touch_sensitivity"]) assert.equal(key in cleaned, false, key);
    assert.equal(cleaned.stream_fps, 30);
    assert.equal(load().devices.find(d => d.id === id)?.name, "Personal settings");
    assert.equal(load().server.max_allowed_frame_rate, 45);
  } finally {
    host.terminate();
    await api("/api/devices/" + id, "DELETE");
  }
});

test("the default connection access is validated per role and stays personal", async () => {
  const { host, id } = await pair("Default access");
  const member = grant("access-user", id, "user");
  update(d => {
    d.members = [...d.members ?? [], { id: "access-user", username: "access-user", name: "Access user", createdAt: new Date().toISOString() }];
  });
  try {
    const dashboard = async (as: string) => (await api("/api/dashboard", "GET", undefined, as)).json() as Promise<{ personal: Record<string, unknown> }>;
    assert.equal((await dashboard(member)).personal.connect_access, "view", "View Only until chosen");
    assert.equal((await api("/api/preferences", "PUT", { connect_access: "bogus" }, member)).status, 400);
    assert.equal((await api("/api/preferences", "PUT", { connect_access: 3 }, member)).status, 400);
    assert.equal((await api("/api/preferences", "PUT", { connect_access: "full" }, member)).status, 400, "a user never gets Admin Control as the default");
    assert.equal((await dashboard(member)).personal.connect_access, "view");
    assert.equal((await api("/api/preferences", "PUT", { connect_access: "user" }, member)).status, 200);
    assert.equal((await dashboard(member)).personal.connect_access, "user");
    assert.equal((await dashboard(owner)).personal.connect_access, "view", "other people keep their own");
    assert.equal((await api("/api/preferences", "PUT", { connect_access: "full" })).status, 200, "the owner may choose Admin Control");
    assert.equal((await dashboard(owner)).personal.connect_access, "full");
    assert.equal((await dashboard(member)).personal.connect_access, "user");
    assert.equal((await api("/api/preferences", "PUT", { connect_access: "view" })).status, 200);
  } finally {
    host.terminate();
    await api("/api/devices/" + id, "DELETE");
  }
});

test("who can end whose session: the Owner anyone, an Admin only Users, a User only their own", { timeout: 20000 }, async () => {
  const { host, id, take } = await pair("Hierarchy");
  const people = { boss: grant("boss", id, "user"), peer: grant("peer", id, "user"), guest: grant("guest", id, "user"), other: grant("other-user", id, "user") };
  const path = (username: string) => "/api/users/" + username + "/permissions";
  for (const username of ["boss", "peer"]) assert.equal((await api(path(username), "PUT", { role: "Admin" })).status, 204);
  const sessionsFor = async (as: string) => (await (await api("/api/dashboard", "GET", undefined, as)).json() as { sessions: { id: string; role: string; canDisconnect: boolean }[] }).sessions;
  /** `target` streams; `actor` tries to end it. */
  async function tryEnd(target: string, actor: string, expected: number, role: string) {
    const stream = await connect(id, target, "user");
    await take("start");
    const [row] = await sessionsFor(actor);
    assert.ok(row);
    assert.equal(row.role, role, "the list says whose session it is");
    assert.equal(row.canDisconnect, expected === 204, "and whether you can end it");
    const closed = closeCode(stream.viewer);
    assert.equal((await api("/api/sessions/" + row.id, "DELETE", undefined, actor)).status, expected);
    if (expected === 204) assert.equal(await closed, 4001);
    else {
      assert.equal(stream.viewer.readyState, WebSocket.OPEN, "refused: the session carries on");
      stream.viewer.close();
      await closed;
    }
    await take("stop");
  }
  await tryEnd(owner, people.guest, 403, "Owner");
  await tryEnd(owner, people.boss, 403, "Owner");
  await tryEnd(people.peer, people.guest, 403, "Admin");
  await tryEnd(people.peer, people.boss, 403, "Admin");
  await tryEnd(people.peer, owner, 204, "Admin");
  await tryEnd(people.guest, people.other, 403, "User");
  await tryEnd(people.guest, people.boss, 204, "User");
  await tryEnd(people.guest, owner, 204, "User");
  await tryEnd(people.guest, people.guest, 204, "User");
  await tryEnd(people.boss, people.boss, 204, "Admin");
  await tryEnd(owner, owner, 204, "Owner");
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
});

test("a User chosen for all devices reaches devices paired later, a chosen list doesn't, and Admins always do", { timeout: 20000 }, async () => {
  const first = await pair("Earlier");
  const picky = grant("picky", first.id, "user");
  const roamer = grant("roamer", first.id, "user");
  const boss = grant("boss-all", first.id, "user");
  const path = (username: string) => "/api/users/" + username + "/permissions";
  assert.equal((await api(path("picky"), "PUT", { devices: [first.id] })).status, 204);
  assert.equal((await api(path("roamer"), "PUT", { devices: "all" })).status, 204);
  assert.equal((await api(path("boss-all"), "PUT", { role: "Admin" })).status, 204);
  const second = await pair("Later");
  const reach = async (as: string) => ((await (await api("/api/dashboard", "GET", undefined, as)).json()) as { devices: { id: string }[] }).devices.map(d => d.id);
  assert.deepEqual((await reach(picky)).filter(x => [first.id, second.id].includes(x)), [first.id]);
  assert.deepEqual((await reach(roamer)).filter(x => [first.id, second.id].includes(x)).sort(), [first.id, second.id].sort());
  assert.deepEqual((await reach(boss)).filter(x => [first.id, second.id].includes(x)).sort(), [first.id, second.id].sort());
  // The server refuses a stream to a device outside the list, too.
  const refusedSocket = new WebSocket(ws + "/api/stream/" + second.id, { headers: { origin, cookie: picky } });
  const [error] = await once(refusedSocket, "error", { signal: AbortSignal.timeout(3000) });
  assert.match(String(error), /40[34]/);
  for (const { host, id } of [first, second]) { host.terminate(); await api("/api/devices/" + id, "DELETE"); }
});

test("a stream ends the moment its account is deleted or its access ends, and the page can ask first", { timeout: 15000 }, async () => {
  const { host, id, take } = await pair("Revocation");
  const ask = (as: string, action?: string) => api("/api/devices/" + id + "/allowed" + (action ? "?action=" + action : ""), "GET", undefined, as);
  const person = grant("revoked-account", id, "full");
  update(d => { d.grants.find(g => g.userId === "revoked-account")!.permissions = { clipboard: true, files: true, elevated: true, terminal: true }; });
  assert.equal((await ask(person, "clipboard")).status, 204, "allowed while it is");
  assert.equal((await ask(person, "terminal")).status, 204);
  assert.equal((await ask(person, "files")).status, 204);
  assert.equal((await ask(person, "elevated")).status, 403);
  assert.equal((await ask(person, "nonsense")).status, 400, "an unknown question is refused");
  assert.equal((await ask("", "files")).status, 401);
  const picture = await (await ask(person)).json() as { access: string; permissions: Record<string, boolean>; terminal: boolean };
  assert.deepEqual([picture.access, picture.permissions.files, picture.terminal], ["user", true, true]);

  // Taking one permission away shows at once, even though the stream stays open.
  const stream = await connect(id, person, "full");
  // Listened for from here: the server's own check may end the stream while access is lowered below.
  const ended = closeCode(stream.viewer, 10_000);
  await take("start");
  update(d => { d.grants.find(g => g.userId === "revoked-account")!.permissions = { clipboard: false, files: true, elevated: true, terminal: true }; });
  assert.equal((await ask(person, "clipboard")).status, 403, "the clipboard is refused as soon as it is withdrawn");
  assert.equal((await ask(person, "files")).status, 204, "the rest stays");

  // Moving to View Only: file transfer, terminal and elevated keys go together, whatever is stored.
  update(d => { d.grants.find(g => g.userId === "revoked-account")!.access = "view"; });
  for (const action of ["files", "terminal", "elevated", "input"]) assert.equal((await ask(person, action)).status, 403, action + " needs Control");
  update(d => { d.grants.find(g => g.userId === "revoked-account")!.access = "full"; });
  await api("/api/dashboard");

  // The account itself going: the stream is closed, the session is over, every question is refused.
  update(d => {
    d.grants = d.grants.filter(g => g.userId !== "revoked-account");
    d.members = d.members!.filter(m => m.id !== "revoked-account");
    for (const [key, s] of Object.entries(d.sessions)) if (s.member === "revoked-account") delete d.sessions[key];
  });
  await api("/api/dashboard");
  await ended;
  assert.equal((await ask(person, "files")).status, 401);
  assert.equal((await api("/api/devices/" + id + "/files", "GET", undefined, person)).status, 401);

  // Access that ends on its date.
  const temp = grant("ends-soon", id, "full");
  const second = await connect(id, temp, "full");
  await take("start");
  const over = closeCode(second.viewer);
  update(d => { d.grants.find(g => g.userId === "ends-soon")!.expiresAt = Date.now() - 1; });
  await api("/api/dashboard");
  await over;
  assert.notEqual((await ask(temp, "files")).status, 204);
  host.terminate();
  await api("/api/devices/" + id, "DELETE");
});
