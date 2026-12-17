// Pair on device: the computer opens /devices/pair?request=<id> and the owner confirms in the browser.
import assert from "node:assert/strict";
import { createHash, createHmac, randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { WebSocket } from "ws";

const dir = mkdtempSync(join(tmpdir(), "remote-pairing-"));
const origin = "http://localhost:5173";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(dir, "auth.json") });
const { createApp } = await import("./app.ts");
const { load, update, createSession, memberSession } = await import("./store.ts");
const { discoveryReply, PROBE_PREFIX, PROBE_SIZE } = await import("./discovery.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const addr = server.address();
assert.ok(addr && typeof addr === "object");
const base = "http://127.0.0.1:" + addr.port;
const ws = base.replace("http:", "ws:");
update(d => {
  d.owner = { id: "owner", name: "Owner", username: "owner" };
  d.devices.push({ id: "b".repeat(32), name: "Shared", type: "desktop", settings: {} } as never);
  (d.members ??= []).push({ id: "member", username: "member", name: "member", createdAt: new Date().toISOString() });
  d.grants.push({ id: "member", userId: "member", deviceId: "b".repeat(32), access: "full", expiresAt: null, inviteUntil: Date.now() + 60_000, accepted: true });
});
const owner = "__Host-remote_session=" + createSession(load().revision);
const member = "__Host-remote_session=" + memberSession("member");
const realNow = Date.now;
let offset = 0;
Date.now = () => realNow() + offset;

after(() => {
  Date.now = realNow;
  server.close();
  server.closeAllConnections();
  rmSync(dir, { recursive: true, force: true });
});

const verify = (when: number | undefined) => update(d => { for (const s of Object.values(d.sessions)) if (s.member === undefined) s.verifiedAt = when; });

function api(path: string, body: object, cookie = owner) {
  return fetch(base + path, { method: "POST", headers: { origin, cookie, "content-type": "application/json" }, body: JSON.stringify(body) });
}

async function receive(socket: WebSocket) {
  const [payload] = await once(socket, "message", { signal: AbortSignal.timeout(3000) });
  return JSON.parse(payload.toString());
}

async function waiting(name = "Workshop PC") {
  const socket = new WebSocket(ws + "/api/enroll");
  await once(socket, "open");
  const reply = receive(socket);
  socket.send(JSON.stringify({ op: "enroll", name, type: "desktop" }));
  const { op, code, request, expiresIn } = await reply;
  assert.equal(op, "code");
  assert.match(code, /^[0-9A-HJKMNP-TV-Z]{5}-[0-9A-HJKMNP-TV-Z]{5}$/, "10 Crockford base32 characters");
  assert.match(request, /^[A-Za-z0-9_-]{43}$/, "256 random bits");
  assert.equal(expiresIn, 300);
  return { socket, code: code as string, request: request as string };
}

test("the owner previews a request with the same code the computer shows, then confirms it once", async () => {
  verify(Date.now());
  const { socket, code, request } = await waiting();
  const preview = await api("/api/devices/requests/preview", { request });
  assert.equal(preview.status, 200);
  const shown = await preview.json() as { name: string; ip: string; code: string; sameAddress: boolean };
  assert.equal(shown.name, "Workshop PC");
  assert.equal(shown.ip, "127.0.0.1");
  assert.equal(shown.code, code, "both sides show the same code");
  assert.equal(shown.sameAddress, true);
  // Nothing in the stored data holds the code or the request id.
  const saved = JSON.stringify(load());
  assert.ok(!saved.includes(code.replace("-", "")) && !saved.includes(request));

  const enrolled = receive(socket);
  const confirmed = await api("/api/devices/requests/confirm", { request });
  assert.equal(confirmed.status, 201);
  const { op, deviceId, credential } = await enrolled;
  assert.equal(op, "enrolled");
  assert.match(credential, /^[A-Za-z0-9_-]{43}$/);
  assert.equal(load().devices.find(d => d.id === deviceId)?.name, "Workshop PC");
  // Single use: neither the request nor its code pairs again.
  assert.equal((await api("/api/devices/requests/confirm", { request })).status, 400);
  assert.equal((await api("/api/devices", { pairingCode: code })).status, 400);
});

test("pairing by code uses the request up too", async () => {
  verify(Date.now());
  const { socket, code, request } = await waiting("By code");
  const enrolled = receive(socket);
  assert.equal((await api("/api/devices", { pairingCode: code })).status, 201);
  assert.equal((await enrolled).op, "enrolled");
  assert.equal((await api("/api/devices/requests/preview", { request })).status, 400);
  assert.equal((await api("/api/devices/requests/confirm", { request })).status, 400);
});

test("a queued unpair requires the old pairing and confirms retries after revocation", async () => {
  verify(Date.now());
  const { socket, code } = await waiting("Offline computer");
  const enrolled = receive(socket);
  assert.equal((await api("/api/devices", { pairingCode: code })).status, 201);
  const { deviceId, credential } = await enrolled;
  const hash = createHash("sha256").update(credential).digest("base64url");
  const key = createHash("sha256").update("remote host revocation v1\0" + hash).digest();
  const headers = { "x-remote-device": deviceId, authorization: `Bearer ${credential}` };
  const connected = new WebSocket(ws + "/api/host", { headers });
  try {
    assert.equal((await receive(connected)).op, "paired");
    const attempt = async (valid: boolean) => {
      const client = randomBytes(32).toString("base64url");
      const notice = new WebSocket(ws + "/api/host/revoke", { headers: {
        "x-remote-device": deviceId, "x-remote-challenge": client,
      } });
      try {
        const { challenge, proof } = await receive(notice);
        const tag = (label: string) => createHmac("sha256", key)
          .update(`${label}:${deviceId}:${client}:${challenge}`).digest("base64url");
        assert.equal(proof, tag("dashboard"));
        const confirmation = valid ? receive(notice) : once(notice, "close");
        notice.send(JSON.stringify({ proof: valid ? tag("unpair") : proof }));
        if (valid) assert.deepEqual(await confirmation, { confirmation: tag("confirmed") });
        else assert.equal((await confirmation)[0], 1008);
      } finally {
        notice.terminate();
      }
    };

    await attempt(false);
    assert.ok(load().devices.some(device => device.id === deviceId));
    const closed = once(connected, "close", { signal: AbortSignal.timeout(3000) });
    await attempt(true);
    assert.equal((await closed)[0], 4401);
    assert.ok(!load().devices.some(device => device.id === deviceId));
    await attempt(true); // Handles a lost acknowledgement without recreating the device.

    const reconnect = new WebSocket(ws + "/api/host", { headers });
    await new Promise<void>((resolve, reject) => {
      reconnect.once("error", reject);
      reconnect.once("open", () => { reconnect.terminate(); reject(Error("Revoked host was accepted")); });
      reconnect.once("unexpected-response", (_request, response) => {
        response.resume();
        try {
          assert.equal(response.statusCode, 401);
          assert.equal(response.headers["x-remote-credential"], "revoked");
          resolve();
        } catch (error) { reject(error); }
      });
    });
  } finally {
    connected.terminate();
  }
});

test("only the owner may preview, confirm or deny, and confirming needs a recent sign-in", async () => {
  verify(Date.now());
  const { socket, request } = await waiting("Owner only");
  const devices = load().devices.length;
  for (const path of ["preview", "confirm", "deny"]) {
    // Members never reach owner routes (404); a missing or unknown session is refused (401 or 403).
    assert.equal((await api("/api/devices/requests/" + path, { request }, member)).status, 404, path + " as a member");
    for (const cookie of ["", "__Host-remote_session=" + "x".repeat(43)]) {
      const status = (await api("/api/devices/requests/" + path, { request }, cookie)).status;
      assert.ok(status === 401 || status === 403, path + " as " + (cookie ? "an unknown session" : "nobody") + ": " + status);
    }
  }
  // A sign-in older than the step-up window must confirm it's the owner first.
  verify(Date.now() - 24 * 3600_000);
  const stale = await api("/api/devices/requests/confirm", { request });
  assert.equal(stale.status, 403);
  assert.equal((await stale.json() as { reverify?: boolean }).reverify, true);
  assert.equal(load().devices.length, devices, "nothing was paired");
  assert.equal(socket.readyState, WebSocket.OPEN, "the request is still waiting");
  verify(Date.now());
  const enrolled = receive(socket);
  assert.equal((await api("/api/devices/requests/confirm", { request })).status, 201);
  assert.equal((await enrolled).op, "enrolled");
});

test("deny ends the request and tells the computer", async () => {
  verify(Date.now());
  const { socket, code, request } = await waiting("Denied");
  const closed = once(socket, "close");
  assert.equal((await api("/api/devices/requests/deny", { request })).status, 204);
  const [status] = await closed;
  assert.equal(status, 4403);
  assert.equal((await api("/api/devices/requests/confirm", { request })).status, 400);
  assert.equal((await api("/api/devices", { pairingCode: code })).status, 400);
  assert.ok(!load().devices.some(d => d.name === "Denied"));
});

test("a request expires with its socket or after five minutes, and wrong ids are refused", async () => {
  // Its own sign-in, so the failures counted by earlier tests don't reach the attempt limit.
  const owner = "__Host-remote_session=" + createSession(load().revision);
  const api = (path: string, body: object) => fetch(base + path, { method: "POST", headers: { origin, cookie: owner, "content-type": "application/json" }, body: JSON.stringify(body) });
  verify(Date.now());
  const first = await waiting("Closed");
  first.socket.close();
  await once(first.socket, "close");
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.equal((await api("/api/devices/requests/preview", { request: first.request })).status, 400);

  const second = await waiting("Late");
  offset += 300_001;
  verify(Date.now());
  assert.equal((await api("/api/devices/requests/confirm", { request: second.request })).status, 400);
  offset = 0;
  second.socket.terminate();

  for (const request of ["", "short", "A".repeat(43), 42, null]) {
    assert.equal((await api("/api/devices/requests/preview", { request })).status, 400);
  }
});

test("Add device's code carries the dashboard's address and pairs the app that enters it, once", async () => {
  const { setupCode } = await import("./devices.ts");
  assert.equal(setupCode("https://remote.example.com", "K7QM2XPA4R"), "remote.example.com/K7QM2-XPA4R");
  assert.equal(setupCode("https://remote.example.com:8443", "K7QM2XPA4R"), "remote.example.com:8443/K7QM2-XPA4R");
  assert.equal(setupCode("http://localhost:5173", "K7QM2XPA4R"), "localhost:5173/K7QM2-XPA4R");
  assert.equal(setupCode("https://localhost:8443", "K7QM2XPA4R"), "https://localhost:8443/K7QM2-XPA4R", "a scheme that isn't implied stays");

  // Only the owner, with a recent sign-in, gets one.
  verify(Date.now());
  assert.equal((await api("/api/devices/codes", {}, member)).status, 404);
  verify(Date.now() - 24 * 3600_000);
  const stale = await api("/api/devices/codes", {});
  assert.equal(stale.status, 403);
  assert.equal((await stale.json() as { reverify?: boolean }).reverify, true);
  verify(Date.now());

  const issue = async () => {
    const response = await api("/api/devices/codes", {});
    assert.equal(response.status, 201);
    const { code, expiresIn } = await response.json() as { code: string; expiresIn: number };
    assert.match(code, /^localhost:5173\/[0-9A-HJKMNP-TV-Z]{5}-[0-9A-HJKMNP-TV-Z]{5}$/);
    assert.equal(expiresIn, 300);
    return code.split("/")[1]!;
  };
  const enter = async (code: string, name = "By dashboard code") => {
    const socket = new WebSocket(ws + "/api/enroll");
    await once(socket, "open");
    const closed = once(socket, "close", { signal: AbortSignal.timeout(3000) });
    const reply = new Promise<{ op?: string; deviceId?: string; credential?: string }>(resolve => socket.once("message", data => resolve(JSON.parse(data.toString()))));
    socket.send(JSON.stringify({ op: "enroll", name, type: "laptop", code }));
    const [status] = await closed;
    type Reply = { op?: string; deviceId?: string; credential?: string };
    return { status: status as number, message: await Promise.race([reply, Promise.resolve({} as Reply)]) };
  };

  const replaced = await issue();
  const code = await issue();
  assert.equal((await enter(replaced)).status, 4003, "a new code replaces the last");
  const saved = JSON.stringify(load());
  assert.ok(!saved.includes(code.replace("-", "")), "only a digest is kept");
  const paired = await enter(code.toLowerCase());
  assert.equal(paired.status, 1000);
  assert.equal(paired.message.op, "enrolled");
  assert.match(paired.message.credential!, /^[A-Za-z0-9_-]{43}$/);
  const device = load().devices.find(d => d.id === paired.message.deviceId);
  assert.equal(device?.name, "By dashboard code");
  assert.equal(device?.type, "laptop");
  assert.equal((await enter(code)).status, 4003, "single use");

  // Withdrawn when the dialog closes, and expired after five minutes.
  const withdrawn = await issue();
  assert.equal((await fetch(base + "/api/devices/codes", { method: "DELETE", headers: { origin, cookie: owner } })).status, 204);
  assert.equal((await enter(withdrawn)).status, 4003);
  const late = await issue();
  offset += 300_001;
  assert.equal((await enter(late)).status, 4003);
  offset = 0;
});

test("LAN discovery answers only full-size probes, with https or loopback origins", () => {
  const probe = Buffer.alloc(PROBE_SIZE, 0x20);
  probe.write(PROBE_PREFIX);
  const reply = discoveryReply(probe, "192.168.1.20", "https://remote.example.com");
  assert.deepEqual(JSON.parse(reply!.toString()), { service: "remote-dashboard", v: 1, origin: "https://remote.example.com" });
  assert.ok(reply!.length <= probe.length, "never amplifies");
  assert.equal(discoveryReply(probe.subarray(0, PROBE_SIZE - 1), "192.168.1.20", "https://remote.example.com"), null, "short probe");
  assert.equal(discoveryReply(Buffer.alloc(PROBE_SIZE), "192.168.1.20", "https://remote.example.com"), null, "not a probe");
  assert.equal(discoveryReply(probe, "192.168.1.20", "http://localhost:5173"), null, "http only for this computer");
  assert.equal(JSON.parse(discoveryReply(probe, "127.0.0.1", "http://localhost:5173")!.toString()).origin, "http://localhost:5173");
});

test("host and dashboard sync names and icons and reject stale or invalid writes", async () => {
  verify(Date.now());
  const { socket, code } = await waiting();
  const enrolled = receive(socket);
  assert.equal((await api("/api/devices", { pairingCode: code })).status, 201);
  const { deviceId, credential } = await enrolled;
  const host = new WebSocket(ws + "/api/host", { headers: { authorization: "Bearer " + credential, "x-remote-device": deviceId } });
  try {
    assert.equal((await receive(host)).op, "paired");
    const report = (type: string) => host.send(JSON.stringify({ op: "health", enabled: false, uptime: 1, monitors: [],
      identity: { name: "Local", type, changedAt: Date.now() - 1000, synced: false } }));
    const ack = receive(host);
    report("vm");
    assert.equal((await ack).type, "vm");
    assert.equal(load().devices.find(d => d.id === deviceId)?.name, "Local");
    const push = receive(host);
    const response = await fetch(base + "/api/devices/" + deviceId, { method: "PATCH", headers: {
      origin, cookie: owner, "content-type": "application/json" }, body: JSON.stringify({ name: "Office", type: "server" }) });
    assert.equal(response.status, 204);
    const remote = await push;
    assert.equal(remote.name, "Office");
    assert.equal(remote.type, "server");
    const stale = receive(host);
    report("bad-icon");
    report("phone");
    assert.deepEqual(await stale, remote);
    assert.equal(load().devices.find(d => d.id === deviceId)?.type, "server");
    host.send(JSON.stringify({ op: "health", enabled: true, uptime: 1, monitors: [{ id: 0, name: "One" }] }));
    const viewer = new WebSocket(ws + "/api/stream/" + deviceId, { headers: { origin, cookie: owner } });
    try {
      const start = receive(host);
      await once(viewer, "open");
      const closed = once(viewer, "close", { signal: AbortSignal.timeout(3000) });
      viewer.send(JSON.stringify({ access: "view" }));
      host.send(JSON.stringify({ op: "stream-refused", id: (await start).id }));
      assert.equal((await closed)[1].toString(), "Settings are open on this computer");
    } finally { viewer.terminate(); }
  } finally { host.terminate(); socket.terminate(); }
});

test("discovery drops port zero and contains both kinds of send failure", async () => {
  const { startDiscovery } = await import("./discovery.ts");
  const socket = startDiscovery("https://remote.example.com", 0);
  await once(socket, "listening");
  try {
    const probe = Buffer.alloc(PROBE_SIZE);
    probe.write(PROBE_PREFIX);
    let calls = 0;
    Object.assign(socket, { send(_data: Buffer, _port: number, _ip: string, done: (e: Error) => void) {
      if (++calls === 1) throw new Error("closed");
      setImmediate(done, new Error("send failed"));
    } });
    for (const port of [0, 1234, 1234]) socket.emit("message", probe, { address: "127.0.0.1", port });
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(calls, 2);
  } finally {
    socket.close();
  }
});

test("changes are accepted only from the dashboard's own origin, never from another spelling of this computer", async () => {
  // The Remote app reaches a local dashboard at 127.0.0.1, so the page it opens for Pair on device must be on the
  // dashboard's own origin (localhost), or signing in there is refused. The check itself stays strict.
  const send = (from: string) => fetch(base + "/api/devices/requests/preview", {
    method: "POST", headers: { origin: from, cookie: owner, "content-type": "application/json" }, body: JSON.stringify({ request: "x".repeat(43) }),
  });
  const refused = await send(base);
  assert.equal(refused.status, 403);
  assert.equal(((await refused.json()) as { error: string }).error, "This request didn't come from Remote.");
  assert.equal((await send("http://127.0.0.1:5173")).status, 403);
  assert.equal((await send("http://evil.example")).status, 403);
  assert.notEqual((await send(origin)).status, 403, "the configured origin is accepted");
});
