import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test, mock } from "node:test";
import { WebSocket } from "ws";
import { connect } from "node:net";
import nodemailer from "nodemailer";
import { allowedInput, encoderTuning, resolutionLimit, streamConfig } from "@remote/engine-client";

const dir = mkdtempSync(join(tmpdir(), "remote-access-"));
const file = join(dir, "auth.json");
const origin = "http://localhost:5173";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: file, REMOTE_TEST_HEARTBEAT_MS: "100",
  REMOTE_SMTP_URL: "smtp://localhost", REMOTE_MAIL_FROM: "remote@example.test" });
const { createApp } = await import("./app.ts");
const { load, update, createSession } = await import("./store.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const addr = server.address();
assert.ok(addr && typeof addr === "object");
const base = "http://127.0.0.1:" + addr.port;
const ws = base.replace("http:", "ws:");
update(d => { d.owner = { id: "owner", name: "Owner", email: "owner@example.test" }; });
const owner = "__Host-remote_session=" + createSession(load().revision);
const inbox = new Map<string, string>();
mock.method(nodemailer, "createTransport", () => ({
  async sendMail(mail: { to: { address: string }; text: string }) { inbox.set(mail.to.address, mail.text); },
}));
const realNow = Date.now;
let offset = 0;
Date.now = () => realNow() + offset;

after(() => {
  Date.now = realNow;
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

function api(path: string, method = "GET", body?: object, cookie = owner) {
  return fetch(base + path, { method, headers: { origin, cookie, "content-type": "application/json" }, body: JSON.stringify(body) });
}

async function member(email: string) {
  const { id } = await (await api("/api/member/code", "POST", { email }, "")).json() as { id: string };
  const code = inbox.get(email)?.match(/\d{8}/)?.[0];
  assert.ok(code);
  const response = await api("/api/member/sign-in", "POST", { id, code }, "");
  assert.equal(response.status, 204);
  assert.equal((await api("/api/member/sign-in", "POST", { id, code }, "")).status, 403);
  return response.headers.get("set-cookie")!.split(";")[0]!;
}

async function receive(socket: WebSocket) {
  const [payload] = await once(socket, "message", { signal: AbortSignal.timeout(3000) });
  return JSON.parse(payload.toString());
}

async function enrollHost(name = "Lab", headers: Record<string, string> = {}) {
  const socket = new WebSocket(ws + "/api/enroll", { headers });
  await once(socket, "open");
  const reply = receive(socket);
  socket.send(JSON.stringify({ op: "enroll", name, type: "laptop" }));
  const { op, code } = await reply;
  assert.equal(op, "code");
  assert.match(code, /^[0-9A-HJKMNP-TV-Z]{5}-[0-9A-HJKMNP-TV-Z]{5}$/);
  return { socket, code: code as string };
}

function hostSocket(deviceId: string, credential: string, headers: Record<string, string> = {}) {
  return new WebSocket(ws + "/api/host", { headers: { authorization: "Bearer " + credential, "x-remote-device": deviceId, ...headers } });
}

async function connectHost(deviceId: string, credential: string) {
  const host = hostSocket(deviceId, credential);
  assert.equal((await receive(host)).op, "paired");
  return host;
}

async function rejected(socket: WebSocket, status = /403/) {
  const [error] = await once(socket, "error", { signal: AbortSignal.timeout(3000) });
  assert.match(String(error), status);
}

async function pair(name = "Lab", cookie = owner) {
  const { socket, code } = await enrollHost(name);
  const enrolled = receive(socket);
  const res = await api("/api/devices", "POST", { pairingCode: code.toLowerCase() }, cookie);
  assert.equal(res.status, 201);
  const { deviceId, credential } = await enrolled;
  assert.equal(load().devices.find(d => d.id === deviceId)?.name, name);
  return { host: await connectHost(deviceId, credential), id: deviceId as string, credential: credential as string, code };
}

async function refused(id: string, cookie: string, source = origin) {
  const socket = new WebSocket(ws + "/api/stream/" + id, { headers: { origin: source, cookie } });
  const [error] = await once(socket, "error", { signal: AbortSignal.timeout(3000) });
  assert.match(error.message, /403/);
}

async function open(host: WebSocket, id: string, cookie: string, access: string) {
  const socket = new WebSocket(ws + "/api/stream/" + id, { headers: { origin, cookie } });
  const message = receive(host);
  await once(socket, "open");
  const hello = receive(socket);
  socket.send(JSON.stringify({ access: "full", allowElevatedInput: true }));
  const start = await message;
  assert.equal(start.op, "start");
  assert.equal(start.access, access);
  assert.equal((await hello).access, access);
  return socket;
}

test("pairing codes are single use, expire, bind one credential and are limited per session", { timeout: 15000 }, async () => {
  const claim = (pairingCode: string, cookie = owner) => api("/api/devices", "POST", { pairingCode }, cookie);
  const stale = await enrollHost();
  offset += 600001;
  assert.equal((await claim(stale.code)).status, 400);
  stale.socket.terminate();

  const { host, id, credential, code } = await pair("Lab");
  assert.equal(credential.length, 43);
  assert.ok(!readFileSync(file, "utf8").includes(credential), "only a hash of the credential is stored");
  assert.equal((await claim(code)).status, 400, "a redeemed code cannot be replayed");
  await rejected(hostSocket(id, credential.replace(/^./, c => (c === "A" ? "B" : "A"))), /401/);
  await rejected(hostSocket("f".repeat(32), credential), /401/);
  await rejected(hostSocket(id, credential, { origin }));
  await rejected(new WebSocket(ws + "/api/enroll", { headers: { origin } }));
  await refused(id, "");
  await refused(id, owner, "https://other.example.test");

  // A second connection with the same credential replaces the first.
  const [closedOld, replacement] = [once(host, "close"), await connectHost(id, credential)];
  assert.equal((await closedOld)[0], 4000);

  const viewer = await open(replacement, id, owner, "full");
  const viewerClosed = once(viewer, "close");
  const hostClosed = once(replacement, "close");
  assert.equal((await api("/api/devices/" + id, "DELETE")).status, 204);
  assert.equal((await viewerClosed)[0], 4001);
  assert.equal((await hostClosed)[0], 4401, "removal revokes the device credential");
  await rejected(hostSocket(id, credential), /401/);
  await refused(id, owner);

  // Removal made outside the API (the reset CLI) also disconnects the host.
  const second = await pair("Second");
  const gone = once(second.host, "close");
  update(d => { d.devices = d.devices.filter(x => x.id !== second.id); });
  assert.equal((await gone)[0], 4401);

  // Failed codes lock out the session that made them, not the owner's other sessions.
  offset += 600001;
  for (let i = 0; i < 10; i++) assert.equal((await claim("0000000000")).status, 400);
  assert.equal((await claim("0000000000")).status, 429);
  const otherOwner = "__Host-remote_session=" + createSession(load().revision);
  assert.equal((await claim("ABCDEFGHJK", otherOwner)).status, 400);
  const third = await pair("Third", otherOwner);
  third.host.terminate();

  // At most five codes wait per address at once.
  const waiting = await Promise.all([1, 2, 3, 4, 5].map(() => enrollHost()));
  await rejected(new WebSocket(ws + "/api/enroll"), /429/);
  for (const w of waiting) w.socket.terminate();
  offset += 600001;
});

test("mail-bound invitations, member isolation, live expiry and revocation", { timeout: 18000 }, async () => {
  const { host, id } = await pair("Lab");
  const { host: other, id: different } = await pair("Other");
  const invite = (email: string, access: string, delivery = "copy", hours = 1) =>
    api("/api/invitations", "POST", { deviceId: id, email, access, delivery, hours });
  assert.equal((await invite("nobody@example.test", "")).status, 400);
  assert.equal((await invite("nobody@example.test", "admin")).status, 400);
  assert.equal((await invite("nobody@example.test", "full", "copy", -1)).status, 400);
  const wrong = "wrong@example.test";
  await invite(wrong, "view", "copy", 12);
  const otherUser = await member(wrong);
  for (const access of ["view", "user", "full"]) {
    const email = access + "@example.test";
    const result = await invite(email, access, access === "full" ? "email" : "copy");
    assert.equal(result.status, 201);
    const link = access === "full" ? inbox.get(email)!.split("\n").at(-1) : (await result.json() as { url: string }).url;
    assert.ok(link);
    const token = new URL(link).hash.slice(1);
    assert.ok(token.length > 32 && !readFileSync(file, "utf8").includes(token));
    const grant = load().grants.find(g => g.email === email)!;
    const accept = (cookie: string) => api("/api/invitations/accept", "POST", { token }, cookie);
    assert.equal((await accept("")).status, 401);
    assert.equal((await accept(otherUser)).status, 403);
    const signed = await member(email);
    await refused(id, signed);
    assert.equal((await accept(signed)).status, 204);
    assert.equal((await accept(signed)).status, 403);
    assert.equal((await api("/api/invitations", "POST", {}, signed)).status, 404);
    assert.equal((await api("/api/auth/settings", "GET", undefined, signed)).status, 404);
    assert.equal((await api("/api/settings", "PUT", {}, signed)).status, 404);
    assert.equal((await api("/api/devices/" + different, "DELETE", undefined, signed)).status, 404);
    assert.equal((await api("/api/devices/" + id, "DELETE", undefined, signed)).status, 404);
    assert.equal((await api("/api/devices/" + different, "PATCH", { name: "Other" }, signed)).status, 403);
    assert.equal((await api("/api/devices/" + id, "PATCH", { name: "Lab" }, signed)).status, access === "full" ? 204 : 403);
    await refused(different, signed);
    const viewer = await open(host, id, signed, access);
    if (access !== "view") {
      for (const line of ["down 65", "move 100 200", ...(access === "full" ? ["attention"] : [])]) {
        viewer.send(line);
        assert.equal((await receive(host)).line, line);
      }
    }
    const closed = once(viewer, "close");
    const stopped = receive(host);
    if (access === "view") viewer.send("down 65");
    if (access === "user") viewer.send("attention");
    if (access === "full") assert.equal((await api("/api/invitations/" + grant.id, "DELETE")).status, 204);
    assert.equal((await stopped).op, "stop");
    await closed;
    if (access !== "full") {
      const active = await open(host, id, signed, access);
      const ended = once(active, "close");
      const stop = receive(host);
      if (access === "user") offset += 3600001;
      else await api("/api/invitations/" + grant.id, "DELETE");
      assert.equal((await stop).op, "stop");
      await ended;
    }
    await refused(id, signed);
  }
  const email = "late@example.test";
  const token = new URL((await (await invite(email, "user")).json() as { url: string }).url).hash.slice(1);
  const signed = await member(email);
  offset += 3600001;
  assert.equal((await api("/api/invitations/accept", "POST", { token }, signed)).status, 401);
  for (const path of ["/guest/token", "/join/token", "/share/old", "/api/guest/token", "/api/share/old"]) {
    assert.equal((await api(path)).status, 410);
  }
  host.terminate();
  other.terminate();
});

test("several devices stream at once and input reaches only its own device", { timeout: 10000 }, async () => {
  const a = await pair("Desk A"), b = await pair("Desk B");
  const va = await open(a.host, a.id, owner, "full");
  const vb = await open(b.host, b.id, owner, "full");
  const busy = new WebSocket(ws + "/api/stream/" + a.id, { headers: { origin, cookie: owner } });
  await once(busy, "open");
  const busyClosed = once(busy, "close");
  busy.send("{}");
  assert.equal((await busyClosed)[0], 4009, "one viewer per device");
  const toB = receive(b.host);
  vb.send("move 10 20");
  assert.equal((await toB).line, "move 10 20");
  const toA = receive(a.host);
  va.send("move 30 40");
  assert.equal((await toA).line, "move 30 40");
  // The host dropping ends its viewer with a code the browser reconnects after.
  const offline = once(va, "close");
  a.host.terminate();
  assert.equal((await offline)[0], 4012);
  for (const s of [vb, b.host]) s.terminate();
  for (const id of [a.id, b.id]) await api("/api/devices/" + id, "DELETE");
});

test("the heartbeat keeps answering hosts and viewers and closes silent ones", { timeout: 10000 }, async () => {
  // Regression: sockets accepted by handleUpgrade were never marked alive, so every host and stream
  // was cut at the first heartbeat.
  const a = await pair("Steady");
  const viewer = await open(a.host, a.id, owner, "full");
  await new Promise(resolve => setTimeout(resolve, 700));
  assert.equal(a.host.readyState, WebSocket.OPEN);
  assert.equal(viewer.readyState, WebSocket.OPEN);
  const listed = await (await api("/api/dashboard", "GET", undefined)).json() as { devices: { id: string; status: string }[] };
  assert.equal(listed.devices.find(d => d.id === a.id)?.status, "online");
  const toHost = receive(a.host);
  viewer.send("move 1 2");
  assert.equal((await toHost).line, "move 1 2");
  viewer.terminate();
  a.host.terminate();
  const b = await pair("Silent");
  b.host.terminate();
  const silent = new WebSocket(ws + "/api/host", { autoPong: false, headers: { authorization: "Bearer " + b.credential, "x-remote-device": b.id } });
  assert.equal((await receive(silent)).op, "paired");
  const [code] = await once(silent, "close", { signal: AbortSignal.timeout(3000) });
  assert.equal(code, 1006, "a host that stops answering pings is dropped");
  for (const id of [a.id, b.id]) await api("/api/devices/" + id, "DELETE");
});

test("audit regressions: explicit revocation, socket cleanup, enroll slots and unspent codes", { timeout: 10000 }, async () => {
  // Only a refused credential on a dashboard with an owner tells the host app to forget it.
  const removed = new WebSocket(ws + "/api/host", { headers: { authorization: "Bearer " + "x".repeat(43), "x-remote-device": "e".repeat(32) } });
  const [, response] = await once(removed, "unexpected-response", { signal: AbortSignal.timeout(3000) });
  assert.equal(response.statusCode, 401);
  assert.equal(response.headers["x-remote-credential"], "revoked");
  response.destroy();

  // A refused upgrade is closed by the server even when the client never closes its side.
  // Measured on a server of its own, so other tests' connections cannot hide a held socket.
  const fresh = createApp().listen(0, "127.0.0.1");
  await once(fresh, "listening");
  const freshPort = (fresh.address() as { port: number }).port;
  const connections = () => new Promise<number>(resolve => fresh.getConnections((_e, n) => resolve(n)));
  const open: ReturnType<typeof connect>[] = [];
  const raw = (path: string, key = "dGhlIHNhbXBsZSBub25jZQ==", port = Number(new URL(base).port)) => new Promise<string>((resolve, reject) => {
    const socket = connect({ host: "127.0.0.1", port, allowHalfOpen: true });
    open.push(socket);
    let reply = "";
    socket.on("data", d => { reply += d; });
    socket.on("error", () => {});
    socket.on("end", () => resolve(reply));
    socket.write(`GET ${path} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: ${key}\r\n\r\n`);
    setTimeout(() => reject(new Error("no reply")), 3000).unref();
  });
  try {
    for (let i = 0; i < 5; i++) assert.match(await raw("/api/host", undefined, freshPort), /^HTTP\/1.1 401/);
    await new Promise(resolve => setTimeout(resolve, 1500));
    assert.equal(await connections(), 0, "the server destroyed every refused socket");
  } finally {
    // Cleaned up even when the check fails, so a regression fails the run instead of hanging it.
    for (const socket of open.splice(0)) socket.destroy();
    fresh.closeAllConnections();
    fresh.close();
  }

  // Handshakes ws refuses give their enroll slot back, so they cannot lock pairing out.
  for (let i = 0; i < 6; i++) assert.match(await raw("/api/enroll", "bad"), /^HTTP\/1.1 400/);
  const { socket, code } = await enrollHost("After bad handshakes");

  // A refused redemption does not use the code up.
  assert.equal((await api("/api/devices", "POST", { pairingCode: code, name: "x".repeat(61) })).status, 400);
  const enrolled = receive(socket);
  assert.equal((await api("/api/devices", "POST", { pairingCode: code })).status, 201);
  const { deviceId } = await enrolled;
  await api("/api/devices/" + deviceId, "DELETE");
  for (const socket of open) socket.destroy();
});

test("the owner can save every global setting the dashboard sends", async () => {
  // Regression: a default with no settings field made every save of the global settings fail.
  const { defaultGlobalSettings } = await import("../src/lib/types.ts");
  const res = await api("/api/settings", "PUT", { ...defaultGlobalSettings });
  assert.equal(res.status, 204, await res.text());
});

test("a dashboard without an owner tells hosts to retry, not to forget their credential", { timeout: 8000 }, async () => {
  const { host, id } = await pair("Kept");
  const closed = once(host, "close");
  let saved: ReturnType<typeof load> | undefined;
  update(d => { saved = structuredClone(d); d.owner = null; d.devices = []; });
  assert.equal((await closed)[0], 1012);
  update(d => { Object.assign(d, saved); });
  await api("/api/devices/" + id, "DELETE");
});

test("engine boundary rejects injected, binary-equivalent and elevated commands", () => {
  for (const line of ["move -1 0", "up 91\nattention", "press 8", "attention", "paste text", "power", "input", "down 500"]) {
    assert.equal(allowedInput("user", line), false);
  }
  assert.equal(allowedInput("view", "wheel 120"), false);
  assert.equal(allowedInput("full", "attention"), true);
  const result = streamConfig({ max_allowed_frame_rate: 30 }, { video_codec: "h264" }, {
    stream_resolution: "custom", stream_custom_width: 1280, stream_custom_height: 720, stream_fps: 60,
    stream_bitrate_auto: false, stream_bitrate: 5000, codec: "untrusted", mute_host_audio: true,
  }, "user");
  assert.match(result.config, /^1280 720 30 5000 1 1 -1 h264 0 0 0 all /);
  assert.equal(result.config.split(" ").length, 25);
  const tuned = streamConfig({}, { audio_source: "app:a b.exe", native_tuning: "preset=3,vbv=2" }, {}, "full").config.split(" ");
  assert.equal(tuned[11], "all");
  assert.equal(tuned[10], "0", "Full Access leaves the computer's sound on by default");
  assert.equal(streamConfig({}, { mute_host_audio: true }, {}, "full").config.split(" ")[10], "1");
  assert.equal(streamConfig({}, { mute_host_audio: true }, {}, "user").config.split(" ")[10], "0");
  assert.deepEqual(tuned.slice(18), ["-1", "3", "0", "2", "0", "0", "0"]);
  for (const bad of ["preset=9", "gpu=1,gpu=2", "rc=cbr", "preset=3 x"]) assert.throws(() => encoderTuning(bad));
  for (const bad of ["100x100", "1920x1080x1", "-1"]) assert.throws(() => resolutionLimit(bad));
  assert.deepEqual(resolutionLimit("1921x0"), [1920, 0]);
});
