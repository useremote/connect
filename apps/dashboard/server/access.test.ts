import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createHash, randomBytes } from "node:crypto";
import { after, test, mock } from "node:test";
import { WebSocket } from "ws";
import nodemailer from "nodemailer";
import { allowedInput, encoderTuning, resolutionLimit, streamConfig } from "@remote/engine-client";

const dir = mkdtempSync(join(tmpdir(), "remote-access-"));
const file = join(dir, "auth.json");
const origin = "http://localhost:5173";
const key = randomBytes(32).toString("hex");
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: file, REMOTE_HOST_KEY: key,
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

async function register() {
  const host = new WebSocket(ws + "/api/host", { headers: { authorization: "Bearer " + key, "x-remote-device": randomBytes(32).toString("hex") } });
  assert.equal((await receive(host)).op, "ready");
  return host;
}

async function offer(host: WebSocket, code: string) {
  host.send("pair " + createHash("sha256").update(code).digest("hex"));
  assert.equal((await receive(host)).op, "code");
}

async function pair(host: WebSocket, code: string) {
  await offer(host, code);
  const paired = receive(host);
  assert.equal((await api("/api/devices", "POST", { pairingCode: code, name: "Desktop" })).status, 204);
  assert.equal((await paired).op, "paired");
  return load().devices.at(-1)!.id;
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

test("one-time, expiring pairing binds exactly one host and device; removal ends the stream", { timeout: 12000 }, async () => {
  const host = await register();
  const claim = (pairingCode: string) => api("/api/devices", "POST", { pairingCode, name: "Lab" });
  await offer(host, "111222");
  offset += 600001;
  assert.equal((await claim("111222")).status, 400);
  const id = await pair(host, "234567");
  assert.equal((await claim("234567")).status, 400);
  await refused(id, "");
  await refused(id, owner, "https://other.example.test");
  const viewer = await open(host, id, owner, "full");
  const closed = once(viewer, "close");
  const stopped = receive(host);
  assert.equal((await api("/api/devices/" + id, "DELETE")).status, 204);
  assert.equal((await stopped).op, "stop");
  await closed;
  await refused(id, owner);
  assert.equal((await claim("234567")).status, 400);
  await claim("000000");
  await claim("000001");
  assert.equal((await claim("000002")).status, 429);
  offset += 600001;
  host.terminate();
});

test("mail-bound invitations, member isolation, live expiry and revocation", { timeout: 18000 }, async () => {
  const host = await register();
  const id = await pair(host, "129034");
  const other = await register();
  const different = await pair(other, "453212");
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
  assert.deepEqual(tuned.slice(18), ["-1", "3", "0", "2", "0", "0", "0"]);
  for (const bad of ["preset=9", "gpu=1,gpu=2", "rc=cbr", "preset=3 x"]) assert.throws(() => encoderTuning(bad));
  for (const bad of ["100x100", "1920x1080x1", "-1"]) assert.throws(() => resolutionLimit(bad));
  assert.deepEqual(resolutionLimit("1921x0"), [1920, 0]);
});

test("the host key is owner-only, generated once and replaced by the environment", async () => {
  const { hostKey } = await import("./store.ts");
  const res = await api("/api/host-connection");
  assert.equal(res.status, 200);
  assert.deepEqual(await res.json(), { address: origin, key });
  assert.equal((await api("/api/host-connection", "GET", undefined, "")).status, 401);
  delete process.env.REMOTE_HOST_KEY;
  try {
    const generated = hostKey();
    assert.ok(generated.length >= 32 && generated !== key);
    assert.equal(hostKey(), generated);
    assert.equal(JSON.parse(readFileSync(file, "utf8")).hostKey, generated);
    const host = new WebSocket(ws + "/api/host", { headers: { authorization: "Bearer " + key, "x-remote-device": "a".repeat(64) } });
    const [error] = await once(host, "error");
    assert.match(String(error), /403/);
  } finally {
    process.env.REMOTE_HOST_KEY = key;
  }
});
