import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { WebSocket } from "ws";

const dir = mkdtempSync(join(tmpdir(), "remote-support-"));
const origin = "https://192.168.1.20:8443";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(dir, "auth.json") });
const { createApp } = await import("./app.ts");
const { createSession, load, memberSession, update } = await import("./store.ts");
const { enrollId, enrollProof, setServerPin } = await import("./pairing-pin.ts");
const { supportDevice, supportPreview, sweepSupport } = await import("./support.ts");
const { records } = await import("./activity.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const address = server.address();
assert.ok(address && typeof address === "object");
const base = "http://127.0.0.1:" + address.port;
const ws = base.replace("http:", "ws:");
const cookie = (token: string) => "__Host-remote_session=" + token;
const pin = "p".repeat(43);
const openSockets = new Set<WebSocket>();
const wait = (socket: WebSocket, event: "message" | "open" | "close") => once(socket, event, { signal: AbortSignal.timeout(5000) });

update(d => {
  d.owner = { id: "journal", name: "Owner", username: "owner" };
  for (const id of ["helper", "viewer", "admin"]) {
    (d.members ??= []).push({ id, name: id, username: id, createdAt: new Date().toISOString(),
      role: id === "admin" ? "Admin" : "User", helpOthers: id === "helper" });
    d.grants.push({ id, deviceId: "", userId: id, access: "view", accepted: true, expiresAt: null, inviteUntil: 0 });
  }
});
const owner = cookie(createSession(load().revision));
const helper = cookie(memberSession("helper"));
const viewer = cookie(memberSession("viewer"));
const admin = cookie(memberSession("admin"));

after(async () => {
  setServerPin(null);
  for (const socket of openSockets) socket.terminate();
  server.close();
  server.closeAllConnections();
  await once(server, "close");
  rmSync(dir, { recursive: true, force: true });
});

function request(path: string, account: string, method = "GET", body?: object) {
  return fetch(base + path, { method, headers: { origin, cookie: account, "content-type": "application/json" },
    body: body && JSON.stringify(body) });
}

async function issue(account = owner, access = "user", minutes = 60) {
  const response = await request("/api/support", account, "POST", { access, minutes });
  assert.equal(response.status, 201);
  const result = await response.json() as { id: string; link: string; code: string; expiresAt: number };
  assert.ok(result.expiresAt > Date.now() + 590_000 && result.expiresAt <= Date.now() + 600_000);
  assert.match(result.code, /\/[0-9A-Z]{5}-[0-9A-Z]{5}$/);
  return { ...result, token: result.link.split("/").at(-1)!, typed: result.code.split("/").at(-1)! };
}

function connect(path: string, headers?: Record<string, string>) {
  const socket = new WebSocket(ws + path, { headers });
  openSockets.add(socket);
  socket.once("close", () => openSockets.delete(socket));
  socket.on("error", () => {});
  return socket;
}

async function redeem(code: string, pinned = false, key = pin) {
  const socket = connect("/api/enroll");
  await wait(socket, "open");
  const closed = wait(socket, "close");
  let nonce = "";
  let enrolled: { deviceId: string; credential: string; proof?: string; helper: string; access: string } | undefined;
  socket.on("message", bytes => {
    const data = JSON.parse(bytes.toString());
    if (data.op === "challenge") {
      nonce = data.nonce;
      socket.send(JSON.stringify({ op: "redeem", id: enrollId(code.replace("-", ""), nonce, key) }));
    }
    if (data.op === "enrolled") enrolled = data;
  });
  socket.send(JSON.stringify({ op: "enroll", support: true, code: pinned ? undefined : code, pinned }));
  const [status] = await closed;
  return { status, enrolled, nonce };
}

function receive(socket: WebSocket) {
  return wait(socket, "message").then(([bytes]) => JSON.parse(bytes.toString()));
}

async function register(enrolled: { deviceId: string; credential: string }) {
  const headers = { authorization: "Bearer " + enrolled.credential, "x-remote-device": enrolled.deviceId };
  const host = connect("/api/host", headers);
  assert.equal((await receive(host)).op, "paired");
  host.send(JSON.stringify({ op: "health", enabled: true, uptime: 0, monitors: [],
    liveAccess: true, level: "administrative", localAllow: { input: true, elevated: true, displays: true, audio: true } }));
  return { host, headers };
}

async function refused(path: string, headers: Record<string, string>) {
  const socket = connect(path, headers);
  const [error] = await once(socket, "error", { signal: AbortSignal.timeout(5000) });
  assert.match(error.message, /Unexpected server response: (401|403)/);
}

test("issuance, public preview, trusted redeem and one-use link and code", async () => {
  assert.equal((await request("/api/support", viewer, "POST", { access: "view" })).status, 403);
  assert.equal((await request("/api/support", owner, "POST", { access: "full" })).status, 400);
  assert.equal((await request("/api/support", owner, "POST", { access: "view", minutes: 1 })).status, 400);
  const invitation = await issue(admin, "view", 30);
  const preview = supportPreview(invitation.token)!;
  assert.deepEqual(Object.keys(preview).sort(), ["helper", "link"]);
  assert.equal(preview.helper, "admin");
  const link = new URL(preview.link);
  assert.equal(link.host, "help");
  assert.equal(link.searchParams.get("c"), invitation.token);
  assert.equal(link.searchParams.get("p"), null);
  const result = await redeem(invitation.token);
  assert.equal(result.status, 1000);
  assert.equal(result.enrolled?.access, "view");
  assert.equal(supportPreview(invitation.token), undefined);
  assert.equal((await redeem(invitation.typed)).status, 4003);
  assert.ok(!load().devices.length, "support credentials never enter auth.json");
  assert.equal((await request("/api/support/" + invitation.id, admin, "DELETE")).status, 204);
});

test("pinned typed code is bound to the certificate and single use", async () => {
  setServerPin(pin);
  try {
    const invitation = await issue();
    assert.equal(new URL(supportPreview(invitation.token)!.link).searchParams.get("p"), pin);
    assert.equal((await redeem(invitation.typed, true, "x".repeat(43))).status, 4003);
    const result = await redeem(invitation.typed, true);
    assert.equal(result.status, 1000);
    assert.equal(result.enrolled?.proof, enrollProof(invitation.typed.replace("-", ""), result.nonce, pin));
    assert.equal((await redeem(invitation.token)).status, 4003);
    assert.equal((await request("/api/support/" + invitation.id, owner, "DELETE")).status, 204);
  } finally { setServerPin(null); }
});

test("only helper and owner see the device, only helper connects, and consent gates the relay", async () => {
  const invitation = await issue(helper);
  const { enrolled } = await redeem(invitation.typed);
  const { deviceId } = enrolled!;
  const { host, headers } = await register(enrolled!);
  for (const [who, visible] of [[helper, true], [owner, true], [admin, false], [viewer, false]] as const) {
    const result = await (await request("/api/dashboard", who)).json() as { devices: { id: string }[] };
    assert.equal(result.devices.some((row: { id: string }) => row.id === deviceId), visible);
    if (who !== helper) await refused("/api/stream/" + deviceId, { origin, cookie: who });
  }
  const browser = connect("/api/stream/" + deviceId, { origin, cookie: helper });
  await wait(browser, "open");
  const pending = receive(browser), approval = receive(host);
  browser.send(JSON.stringify({ access: "user" }));
  assert.equal((await pending).pending, "approval");
  const ask = await approval;
  assert.equal(ask.op, "support-request");
  assert.equal((await request("/api/sessions/" + ask.id + "/approve", owner, "POST")).status, 404);
  host.send(JSON.stringify({ op: "support-consent", id: "not-the-request", allow: true }));
  const started = receive(host), initial = receive(browser);
  host.send(JSON.stringify({ op: "support-consent", id: ask.id, allow: true, clipboard: true, elevated: true }));
  const start = await started;
  assert.equal(start.op, "start");
  assert.equal(start.access, "elevated");
  assert.deepEqual((await initial).permissions, { audio: false, clipboard: true, displays: false, elevated: true, files: false, input: true });
  const browserClosed = wait(browser, "close"), hostClosed = wait(host, "close");
  assert.equal((await request("/api/support/" + deviceId, owner, "DELETE")).status, 204);
  assert.equal((await browserClosed)[0], 4001);
  await hostClosed;
  await refused("/api/stream/" + deviceId, { origin, cookie: helper });
  await refused("/api/host", headers);
  const events = records("journal").events.filter(row => row.tag === "Security").map(row => row.text);
  for (const event of ["created", "redeemed", "approved", "stream approved", "connected", "ended"])
    assert.ok(events.includes("Support " + event), event);
  const adminSnapshot = await (await request("/api/dashboard", admin)).json() as { events: { deviceId: string }[] };
  assert.ok(adminSnapshot.events.every((row: { deviceId: string }) => row.deviceId !== deviceId));
});

test("denying or dropping a stream requires fresh consent, and expiry refuses further connections", async () => {
  const invitation = await issue();
  const { enrolled } = await redeem(invitation.typed);
  const { deviceId } = enrolled!;
  const { host } = await register(enrolled!);
  const browser = connect("/api/stream/" + deviceId, { origin, cookie: owner });
  await wait(browser, "open");
  const approval = receive(host), pending = receive(browser);
  browser.send("{}");
  await pending;
  const ask = await approval;
  const browserClosed = wait(browser, "close"), denied = receive(host);
  host.send(JSON.stringify({ op: "support-consent", id: ask.id, allow: false }));
  assert.equal((await browserClosed)[0], 4003);
  assert.deepEqual(await denied, { op: "stop", id: ask.id });
  assert.ok(supportDevice(deviceId));

  let oldRequest = ask.id;
  for (const end of ["cancel pending", "network loss", "viewer disconnect"]) {
    const next = connect("/api/stream/" + deviceId, { origin, cookie: owner });
    await wait(next, "open");
    const prompt = receive(host), waiting = receive(next);
    next.send("{}");
    assert.equal((await waiting).pending, "approval");
    const attempt = await prompt;
    assert.notEqual(attempt.id, oldRequest);
    if (end !== "cancel pending") {
      const start = receive(host), intro = receive(next);
      host.send(JSON.stringify({ op: "support-consent", id: oldRequest, allow: true }));
      host.send(JSON.stringify({ op: "support-consent", id: attempt.id, allow: true }));
      assert.equal((await start).id, attempt.id);
      assert.equal((await intro).sessionId, attempt.id);
    }
    const stopped = receive(host);
    if (end === "viewer disconnect") {
      assert.equal((await request("/api/sessions/" + attempt.id, owner, "DELETE")).status, 204);
    } else next.terminate();
    assert.deepEqual(await stopped, { op: "stop", id: attempt.id });
    assert.ok(supportDevice(deviceId), end);
    oldRequest = attempt.id;
  }
  const hostEnded = wait(host, "close");
  host.send("support-end");
  await hostEnded;
  await refused("/api/stream/" + deviceId, { origin, cookie: owner });
  assert.ok(records("journal").events.some(row => row.deviceId === deviceId && row.text === "Support denied"));

  const expiring = await issue();
  const temporary = (await redeem(expiring.typed)).enrolled!;
  const registered = await register(temporary);
  const closed = wait(registered.host, "close");
  supportDevice(temporary.deviceId)!.expiresAt = Date.now() - 1;
  sweepSupport(load());
  await closed;
  await refused("/api/stream/" + temporary.deviceId, { origin, cookie: owner });
  await refused("/api/host", registered.headers);
  assert.ok(records("journal").events.some(row => row.deviceId === temporary.deviceId && row.text === "Support expired"));

  const unused = await issue();
  sweepSupport(load(), unused.expiresAt);
  assert.equal((await redeem(unused.typed)).status, 4003);
});


test("the help permission can be granted and revoked while a session is active", async () => {
  const path = "/api/users/viewer/permissions";
  assert.equal((await request(path, viewer, "PUT", { helpOthers: true })).status, 404);
  update(d => { for (const session of Object.values(d.sessions)) session.verifiedAt = Date.now(); });
  assert.equal((await request(path, owner, "PUT", { helpOthers: true })).status, 204);
  const invitation = await issue(viewer, "user");
  const { enrolled } = await redeem(invitation.typed);
  const { host } = await register(enrolled!);
  const deviceId = enrolled!.deviceId;
  const browser = connect("/api/stream/" + deviceId, { origin, cookie: viewer });
  await wait(browser, "open");
  const approval = receive(host), pending = receive(browser);
  browser.send("{}");
  await pending;
  const ask = await approval;
  const intro = receive(browser), start = receive(host);
  host.send(JSON.stringify({ op: "support-consent", id: ask.id, allow: true }));
  assert.equal((await start).op, "start");
  assert.deepEqual((await intro).permissions, { audio: false, clipboard: false, displays: false, elevated: false, files: false, input: true });
  const ended = wait(browser, "close"), stopped = wait(host, "close");
  assert.equal((await request(path, owner, "PUT", { helpOthers: false })).status, 204);
  assert.equal((await ended)[0], 4001);
  await stopped;
  await refused("/api/stream/" + deviceId, { origin, cookie: viewer });
});


test("the Owner can see and cancel another helper's pending invitation", async () => {
  const invite = await issue(helper);
  const response = await request("/api/support", owner);
  assert.equal(response.status, 200);
  assert.deepEqual(await response.json(), [{ id: invite.id, helper: "helper", access: "user", expiresAt: invite.expiresAt }]);
  assert.equal((await request("/api/support", admin)).status, 403);
  const path = "/api/support/" + invite.id;
  assert.deepEqual(await (await request(path, owner)).json(), { status: "waiting" });
  assert.deepEqual(await (await request(path, admin)).json(), { status: "ended" });
  assert.equal((await request(path, admin, "DELETE")).status, 404);
  assert.equal((await request(path, owner, "DELETE")).status, 204);
  assert.equal((await redeem(invite.typed)).status, 4003);
  assert.equal(supportPreview(invite.token), undefined);
  assert.ok(records("journal").events.some(event => event.user === "Owner" && event.text === "Support invitation cancelled"));
});

test("promoting and demoting a helper clears their User permission", async () => {
  const path = "/api/users/helper/permissions";
  for (const role of ["Admin", "User"]) {
    assert.equal((await request(path, owner, "PUT", { role })).status, 204);
  }
  assert.equal(load().members?.find(member => member.id === "helper")?.helpOthers, undefined);
  const signedIn = cookie(memberSession("helper"));
  assert.equal((await request("/api/support", signedIn, "POST", { access: "view" })).status, 403);
});
