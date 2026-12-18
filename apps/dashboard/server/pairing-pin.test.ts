// Pinned pairing: Remote Host enters Add device's code over a certificate it can't verify, and never sends the code.
import assert from "node:assert/strict";
import { createHash, X509Certificate } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { WebSocket } from "ws";

const dir = mkdtempSync(join(tmpdir(), "remote-pinned-"));
const origin = "https://192.168.1.20:8443";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(dir, "auth.json") });
const { createApp } = await import("./app.ts");
const { load, update, createSession } = await import("./store.ts");
const { enrollId, enrollProof, pinFingerprint, pinOf, setServerPin, spkiOf } = await import("./pairing-pin.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const addr = server.address();
assert.ok(addr && typeof addr === "object");
const base = "http://127.0.0.1:" + addr.port;
const ws = base.replace("http:", "ws:");
update(d => { d.owner = { id: "owner", name: "Owner", username: "owner" }; });
const owner = "__Host-remote_session=" + createSession(load().revision);
update(d => { for (const s of Object.values(d.sessions)) s.verifiedAt = Date.now(); });
const PIN = "pP".repeat(21) + "p";

after(() => {
  setServerPin(null);
  server.close();
  server.closeAllConnections();
  rmSync(dir, { recursive: true, force: true });
});

// Requests come from the test, not through the configured origin: same-origin checks read the Origin header.
const issue = async () => {
  const response = await fetch(base + "/api/devices/codes", { method: "POST", headers: { origin, cookie: owner, "content-type": "application/json" }, body: "{}" });
  assert.equal(response.status, 201);
  return await response.json() as { code: string; expiresIn: number; pin?: string; fingerprint?: string; link?: string; qr?: string };
};

/** A host's pinned enroll. `id` computes its answer from the code and nonce; the result is the close code and replies. */
async function pinned(id: (nonce: string) => string, hello: object = {}) {
  const socket = new WebSocket(ws + "/api/enroll");
  await once(socket, "open");
  const messages: Record<string, unknown>[] = [];
  const closed = once(socket, "close", { signal: AbortSignal.timeout(3000) });
  socket.on("message", data => {
    const message = JSON.parse(data.toString());
    messages.push(message);
    if (message.op === "challenge") socket.send(JSON.stringify({ op: "redeem", id: id(message.nonce) }));
  });
  socket.send(JSON.stringify({ op: "enroll", pinned: true, name: "Pinned PC", type: "laptop", ...hello }));
  const [status] = await closed;
  return { status: status as number, messages };
}

test("the pin is the SHA-256 of the certificate's SubjectPublicKeyInfo", () => {
  // The fixtures are kept as DER (the repository ignores *.pem); pinOf takes PEM as Remote Server stores it.
  for (const name of ["pinned-ec.der", "pinned-rsa.der"]) {
    const pem = new X509Certificate(readFileSync(new URL("../../desktop/tests/fixtures/" + name, import.meta.url))).toString();
    const cert = new X509Certificate(pem);
    const exported = cert.publicKey.export({ type: "spki", format: "der" });
    assert.deepEqual(spkiOf(cert.raw), exported, name);
    assert.equal(pinOf(pem), createHash("sha256").update(exported).digest("base64url"));
    assert.match(pinOf(cert.raw), /^[A-Za-z0-9_-]{43}$/);
  }
  assert.throws(() => setServerPin("not a pin"));
});

test("the fingerprint is the same short form Remote Host shows", () => {
  // apps/desktop/src/tls.rs checks the same value.
  assert.equal(pinFingerprint("Z4VEFU0mgUOi6Zg4g2Izym0BnD_JrfVlIxQ3j9kU4DE"), "CY2M-85AD-4T0M-78Q9");
  assert.match(pinFingerprint(PIN), /^([0-9A-HJKMNP-TV-Z]{4}-){3}[0-9A-HJKMNP-TV-Z]{4}$/);
  assert.throws(() => pinFingerprint("short"));
});

test("without its own certificate the server offers no link and refuses the pinned redeem", async () => {
  setServerPin(null);
  const setup = await issue();
  assert.equal(setup.link, undefined);
  assert.equal(setup.pin, undefined);
  const { status, messages } = await pinned(() => "x".repeat(43));
  assert.equal(status, 4003);
  assert.deepEqual(messages, [], "no challenge");
});

test("a host that knows the code and saw the server's key pairs, and checks the server's proof", async () => {
  setServerPin(PIN);
  const setup = await issue();
  assert.equal(setup.pin, PIN);
  const code = setup.code.split("/")[1]!;
  const link = new URL(setup.link!);
  assert.equal(link.protocol, "remote-host:");
  assert.equal(link.host, "pair");
  assert.deepEqual(Object.fromEntries(link.searchParams), { o: origin, c: code, p: PIN });
  assert.equal(setup.fingerprint, pinFingerprint(PIN));
  assert.equal(setup.qr, undefined, "no QR code: a phone can't open remote-host:// links");
  assert.ok(!JSON.stringify(load()).includes(code.replace("-", "")), "the code isn't saved");

  const key = code.replace("-", "");
  let nonce = "";
  const { status, messages } = await pinned(n => { nonce = n; return enrollId(key, n, PIN); });
  assert.equal(status, 1000);
  assert.match(nonce, /^[A-Za-z0-9_-]{43}$/, "32 random bytes");
  const enrolled = messages.find(m => m.op === "enrolled")!;
  assert.equal(enrolled.proof, enrollProof(key, nonce, PIN));
  assert.notEqual(enrollProof(key, nonce, "other".padEnd(43, "x")), enrolled.proof, "the proof names the key");
  const device = load().devices.find(d => d.id === enrolled.deviceId);
  assert.equal(device?.name, "Pinned PC");
  assert.equal(device?.type, "laptop");
  assert.ok(device?.credentialHash && !JSON.stringify(load()).includes(enrolled.credential as string));
  assert.equal((await pinned(n => enrollId(key, n, PIN))).status, 4003, "single use");
});

test("a host behind a man in the middle saw another key: refused, and the code still works for the real host", async () => {
  setServerPin(PIN);
  const key = (await issue()).code.split("/")[1]!.replace("-", "");
  const attacker = "mitm".padEnd(43, "M");
  const relayed = await pinned(n => enrollId(key, n, attacker));
  assert.equal(relayed.status, 4003);
  assert.ok(!relayed.messages.some(m => m.op === "enrolled"));
  // The code is never sent, so nothing a relay saw redeems it.
  assert.equal((await pinned(() => "x".repeat(43), {})).status, 4003);
  const real = await pinned(n => enrollId(key, n, PIN));
  assert.equal(real.status, 1000);
});

test("a pinned hello never carries the code", async () => {
  setServerPin(PIN);
  const code = (await issue()).code.split("/")[1]!;
  const { status, messages } = await pinned(() => "", { code });
  assert.equal(status, 4003);
  assert.deepEqual(messages, []);
});

test("wrong ids count against the wrong-code limit", async () => {
  setServerPin(PIN);
  const key = (await issue()).code.split("/")[1]!.replace("-", "");
  // Earlier tests used three of the ten wrong codes allowed from this address in ten minutes.
  for (let i = 0; i < 7; i++) assert.equal((await pinned(n => enrollId("WRONGCODE" + (i % 10), n, PIN))).status, 4003, `attempt ${i}`);
  const blocked = await pinned(n => enrollId(key, n, PIN));
  assert.equal(blocked.status, 1013, "the right code waits too, once the limit is reached");
  // The typed (unpinned) flow shares the limit.
  const socket = new WebSocket(ws + "/api/enroll");
  await once(socket, "open");
  const closed = once(socket, "close", { signal: AbortSignal.timeout(3000) });
  socket.send(JSON.stringify({ op: "enroll", name: "Typed", type: "desktop", code: key }));
  assert.equal((await closed)[0], 1013);
});
