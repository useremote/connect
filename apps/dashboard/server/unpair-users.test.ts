// Unpairing a computer must not remove the people who had access to it: a person with access to all devices keeps it
// for the next computer, and a person with access to named devices stays listed with an empty device list.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { WebSocket } from "ws";

const dir = mkdtempSync(join(tmpdir(), "remote-unpair-users-"));
const origin = "http://localhost:5173";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(dir, "auth.json") });
const { createApp } = await import("./app.ts");
const { load, update, createSession } = await import("./store.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const addr = server.address();
assert.ok(addr && typeof addr === "object");
const base = "http://127.0.0.1:" + addr.port;
update(d => {
  d.owner = { id: "owner", name: "Owner", username: "owner" };
  d.devices.push({ id: "desk", name: "desk", type: "laptop", settings: {} });
  const grant = (username: string, deviceId: string, allDevices: boolean) => ({
    id: username + deviceId, userId: username, deviceId, access: "user" as const, expiresAt: null, inviteUntil: 0, accepted: true, allDevices,
    permissions: { elevated: false },
  });
  d.grants.push(grant("everything", "desk", true), grant("some", "desk", false));
  d.members = [
    { id: "everything", username: "everything", name: "Everything", createdAt: "2026-01-01T00:00:00Z" },
    { id: "some", username: "some", name: "Some", createdAt: "2026-01-01T00:00:00Z" },
  ];
});
const owner = "__Host-remote_session=" + createSession(load().revision);

after(() => {
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

function api(path: string, method = "GET") {
  if (method !== "GET") update(d => { for (const s of Object.values(d.sessions)) if (s.member === undefined) s.verifiedAt = Date.now(); });
  return fetch(base + path, { method, headers: { origin, cookie: owner, "content-type": "application/json" } });
}

type Person = { username: string; name: string; grants: { id: string; deviceId: string; device?: string }[] };
const people = async () => ((await (await api("/api/dashboard")).json()) as { users: Person[] }).users.filter(u => u.username && u.username !== "owner");

test("unpairing the only device keeps both people, with their scope", async () => {
  assert.equal((await api("/api/devices/desk", "DELETE")).status, 204);
  assert.deepEqual(load().devices, []);
  const list = await people();
  assert.deepEqual(list.map(u => u.username).sort(), ["everything", "some"]);
  for (const u of list) for (const g of u.grants) assert.equal(g.device, undefined, "no device is named");
  assert.ok(load().members?.some(m => m.username === "some"), "the account stays");
  assert.equal(load().grants.find(g => g.userId === "everything")?.allDevices, true, "all devices stays all devices");
  assert.equal(load().grants.find(g => g.userId === "some")?.allDevices, false);
  // A kept person has no access to any device, and nothing can reach the empty one.
  assert.ok(load().grants.every(g => g.deviceId === ""));
});

/** Pairs a computer the way the owner does, with its code, and returns its id. */
async function pair(name: string) {
  const socket = new WebSocket(base.replace("http:", "ws:") + "/api/enroll");
  await once(socket, "open");
  const code = once(socket, "message", { signal: AbortSignal.timeout(3000) });
  socket.send(JSON.stringify({ op: "enroll", name, type: "desktop" }));
  const shown = JSON.parse(((await code)[0] as Buffer).toString()) as { code: string };
  const enrolled = once(socket, "message", { signal: AbortSignal.timeout(3000) });
  update(d => { for (const s of Object.values(d.sessions)) if (s.member === undefined) s.verifiedAt = Date.now(); });
  const response = await fetch(base + "/api/devices", { method: "POST", headers: { origin, cookie: owner, "content-type": "application/json" }, body: JSON.stringify({ pairingCode: shown.code }) });
  assert.equal(response.status, 201);
  return (JSON.parse(((await enrolled)[0] as Buffer).toString()) as { deviceId: string }).deviceId;
}

test("a computer paired later is shared with the person who has all devices, and only with them", async () => {
  const den = await pair("den");
  const grants = load().grants;
  assert.deepEqual(grants.filter(g => g.deviceId === den).map(g => g.userId), ["everything"]);
  assert.ok(!grants.some(g => g.userId === "everything" && g.deviceId === ""), "the placeholder is replaced");
  assert.ok(grants.some(g => g.userId === "some" && g.deviceId === ""), "the named-devices person stays empty");
  const list = await people();
  assert.deepEqual(list.find(u => u.username === "everything")?.grants.map(g => g.device), ["den"]);
  assert.deepEqual(list.find(u => u.username === "some")?.grants.map(g => g.device), [undefined]);
});

test("one of two devices going leaves the person's other access alone", async () => {
  const lab = await pair("lab");
  const den = load().devices.find(d => d.name === "den")!.id;
  assert.equal((await api("/api/devices/" + den, "DELETE")).status, 204);
  const mine = load().grants.filter(g => g.userId === "everything");
  assert.deepEqual(mine.map(g => g.deviceId), [lab], "no placeholder beside a real grant");
});
