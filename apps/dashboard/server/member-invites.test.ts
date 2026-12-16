// Invitations without email: an optional PIN (hashed, five wrong guesses revoke the link), optional email binding,
// device restriction, and member accounts with a password made while accepting. No invitation sends email.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, mock, test } from "node:test";
import nodemailer from "nodemailer";

const dir = mkdtempSync(join(tmpdir(), "remote-member-invites-"));
const file = join(dir, "auth.json");
const origin = "http://localhost:5173";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: file, REMOTE_SMTP_URL: "smtp://localhost", REMOTE_MAIL_FROM: "remote@example.test" });
let mailed = "";
const transports = mock.method(nodemailer, "createTransport", () => ({ sendMail: async ({ text }: { text: string }) => { mailed = text; } }));
const { createApp } = await import("./app.ts");
const { load, update, createSession, memberSession } = await import("./store.ts");
const { PIN_TRIES } = await import("./invites.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const addr = server.address();
assert.ok(addr && typeof addr === "object");
const base = "http://127.0.0.1:" + addr.port;
update(d => {
  d.owner = { id: "owner", name: "Owner", email: "owner@example.test" };
  for (const id of ["desk", "den", "lab"]) d.devices.push({ id, name: id, type: "laptop", settings: {} });
});
const owner = "__Host-remote_session=" + createSession(load().revision);

after(() => {
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

function api(path: string, method = "GET", body?: object, cookie = owner) {
  // The dashboard's "Confirm it's you" step-up, done.
  if (method !== "GET") update(d => { for (const s of Object.values(d.sessions)) if (s.member === undefined) s.verifiedAt = Date.now(); });
  return fetch(base + path, { method, headers: { origin, cookie, "content-type": "application/json" }, body: body && JSON.stringify(body) });
}
const cookieOf = (response: Response) => response.headers.get("set-cookie")!.split(";")[0]!;

async function invite(body: object) {
  const response = await api("/api/invitations", "POST", { access: "user", delivery: "copy", ...body });
  assert.equal(response.status, 201, await response.clone().text());
  const token = new URL((await response.json() as { url: string }).url).hash.slice(1);
  return { token, grants: load().grants.filter(g => g.digest && g.digest === load().grants.at(-1)!.digest) };
}

const register = (token: string, fields: Record<string, string>) =>
  api("/api/member/register", "POST", { token, name: "New Person", password: "correct horse battery", ...fields }, "");

test("invitations never send email", async () => {
  await invite({ email: "mailless@example.test", deviceIds: ["desk"] });
  await invite({ allDevices: true });
  assert.equal(transports.mock.callCount(), 0);
});

test("a PIN is stored only as a hash and five wrong guesses revoke the invitation", async () => {
  assert.equal((await api("/api/invitations", "POST", { access: "user", delivery: "copy", allDevices: true, pin: "12345" })).status, 400);
  assert.equal((await api("/api/invitations", "POST", { access: "user", delivery: "copy", allDevices: true, pin: "12-456" })).status, 400);
  const { token, grants } = await invite({ deviceIds: ["desk"], pin: "ab12cd" });
  assert.match(grants[0]!.pin!, /^scrypt\$/);
  const saved = readFileSync(file, "utf8");
  assert.ok(!saved.includes("AB12CD") && !saved.includes("ab12cd"));
  assert.deepEqual(await (await api("/api/invitations/preview", "POST", { token }, "")).json(), { email: null, pin: true });

  for (let i = 1; i < PIN_TRIES; i++) {
    const wrong = await register(token, { email: "guess@example.test", pin: "ZZZZZ" + i });
    assert.equal(wrong.status, 403);
    assert.match((await wrong.json() as { error: string }).error, /PIN/);
    assert.equal(load().grants.find(g => g.id === grants[0]!.id)?.pinTries, i);
  }
  const last = await register(token, { email: "guess@example.test", pin: "ZZZZZZ" });
  assert.equal(last.status, 403);
  assert.match((await last.json() as { error: string }).error, /Too many/);
  assert.ok(!load().grants.some(g => g.id === grants[0]!.id), "revoked");
  // Even the right PIN can't use it now.
  assert.equal((await register(token, { email: "guess@example.test", pin: "AB12CD" })).status, 403);
  assert.ok(!load().members?.some(m => m.email === "guess@example.test"));
});

test("a right PIN, in any case, resets the count and lets the first account claim an unaddressed link", async () => {
  const { token, grants } = await invite({ deviceIds: ["den"], pin: "QW12ER" });
  assert.equal((await register(token, { email: "pinned@example.test", pin: "000000" })).status, 403);
  const response = await register(token, { email: "pinned@example.test", pin: "qw12er" });
  assert.equal(response.status, 200);
  const grant = load().grants.find(g => g.id === grants[0]!.id)!;
  assert.equal(grant.email, "pinned@example.test");
  assert.ok(grant.pendingApproval && !grant.digest && !grant.pin && grant.pinTries === undefined);
  // Single use: nobody else can claim it, PIN or not.
  assert.equal((await register(token, { email: "second@example.test", pin: "QW12ER" })).status, 403);
});

test("without email or devices, a link covers every device and binds to the first account; it signs in by password", async () => {
  const { token, grants } = await invite({ allDevices: true });
  assert.deepEqual(grants.map(g => g.deviceId).sort(), ["den", "desk", "lab"]);
  assert.ok(grants.every(g => g.email === "" && g.invite === grants[0]!.invite));
  assert.deepEqual(await (await api("/api/invitations/preview", "POST", { token }, "")).json(), { email: null, pin: false });
  // Weak passwords and taken emails are refused before anything is spent.
  assert.equal((await register(token, { email: "fresh@example.test", password: "short" })).status, 400);
  assert.equal((await register(token, { email: "owner@example.test" })).status, 409);
  assert.equal((await register(token, { email: "pinned@example.test" })).status, 409);
  const response = await register(token, { email: "Fresh@Example.test", name: "Fresh Person" });
  assert.equal(response.status, 200);
  assert.deepEqual(await response.json(), { pendingApproval: true });
  const member = cookieOf(response);
  const account = load().members!.find(m => m.email === "fresh@example.test")!;
  assert.equal(account.name, "Fresh Person");
  assert.match(account.password!.hash, /^scrypt\$/);
  assert.ok(!readFileSync(file, "utf8").includes("correct horse battery"));
  assert.ok(load().grants.filter(g => g.email === "fresh@example.test").every(g => g.pendingApproval && !g.accepted));
  // An account, but no device until the owner approves.
  const session = await (await api("/api/auth/session", "GET", undefined, member)).json() as { me: { name: string; role: string } };
  assert.deepEqual([session.me.name, session.me.role], ["Fresh Person", "User"]);
  for (const g of grants) assert.equal((await api("/api/invitations/" + g.id + "/approve", "POST", { email: "fresh@example.test" })).status, 204);

  const login = (password: string) => api("/api/auth/login/password", "POST", { email: "fresh@example.test", password }, "");
  assert.equal((await login("wrong password here")).status, 401);
  const signedIn = await login("correct horse battery");
  assert.equal(signedIn.status, 200);
  assert.equal((await signedIn.json() as { me: { role: string } }).me.role, "User");
  const dashboard = await (await api("/api/dashboard", "GET", undefined, cookieOf(signedIn))).json() as { devices: { id: string }[] };
  assert.deepEqual(dashboard.devices.map(d => d.id).sort(), ["den", "desk", "lab"]);
});

test("device restriction and email binding", async () => {
  assert.equal((await api("/api/invitations", "POST", { access: "user", delivery: "copy", deviceIds: ["nowhere"] })).status, 404);
  const { token, grants } = await invite({ email: "bound@example.test", deviceIds: ["lab", "desk", "lab"] });
  assert.deepEqual(grants.map(g => g.deviceId).sort(), ["desk", "lab"]);
  assert.deepEqual(await (await api("/api/invitations/preview", "POST", { token }, "")).json(), { email: "bound@example.test", pin: false });
  assert.equal((await register(token, { email: "someone@example.test" })).status, 400);
  assert.equal((await register(token, { email: "bound@example.test" })).status, 200);
  assert.ok(load().grants.filter(g => g.email === "bound@example.test").every(g => ["desk", "lab"].includes(g.deviceId)));
  // An existing member accepts a link while signed in, with its PIN.
  const signedIn = await api("/api/auth/login/password", "POST", { email: "bound@example.test", password: "correct horse battery" }, "");
  const member = cookieOf(signedIn);
  const second = await invite({ deviceIds: ["den"], pin: "777777" });
  assert.equal((await api("/api/invitations/accept", "POST", { token: second.token, pin: "777778" }, member)).status, 403);
  assert.equal((await api("/api/invitations/accept", "POST", { token: second.token, pin: "777777" }, member)).status, 200);
  assert.equal(load().grants.find(g => g.id === second.grants[0]!.id)!.email, "bound@example.test");
});

test("members change their own name and password; the owner has no member account", async () => {
  const login = (password: string) => api("/api/auth/login/password", "POST", { email: "bound@example.test", password }, "");
  const previous = load().members!.find(m => m.email === "bound@example.test")!.password!.hash;
  const member = cookieOf(await login("correct horse battery"));
  const other = cookieOf(await login("correct horse battery"));
  assert.equal((await api("/api/member/account", "GET", undefined, owner)).status, 404);
  assert.equal((await api("/api/member/account", "GET", undefined, "")).status, 401);
  const account = await (await api("/api/member/account", "GET", undefined, member)).json() as { email: string; password: object | null };
  assert.equal(account.email, "bound@example.test");
  assert.ok(account.password);
  assert.equal((await api("/api/member/profile", "PATCH", { name: "Bound Person" }, member)).status, 200);
  assert.equal(load().members!.find(m => m.email === "bound@example.test")!.name, "Bound Person");
  assert.equal((await api("/api/member/password", "PUT", { current: "not my password", next: "another long password" }, member)).status, 401);
  assert.equal((await api("/api/member/password", "PUT", { current: "correct horse battery", next: "another long password" }, member)).status, 200);
  // Finish a password login whose verification started before rotation.
  assert.throws(() => memberSession("bound@example.test", undefined, "", "", previous), { status: 401 });
  // Other browsers of that account sign out; this one stays.
  assert.equal((await api("/api/member/account", "GET", undefined, other)).status, 401);
  assert.equal((await api("/api/member/account", "GET", undefined, member)).status, 200);
  assert.equal((await login("correct horse battery")).status, 401);
  assert.equal((await login("another long password")).status, 200);
});

test("mailbox proof replaces an invite password and every earlier session", async () => {
  const email = "proof@example.test";
  const { token } = await invite({ email, deviceIds: ["desk"] });
  const old = cookieOf(await register(token, { email }));
  const login = () => api("/api/auth/login/password", "POST", { email, password: "correct horse battery" }, "");
  const other = cookieOf(await login());
  assert.equal(load().members!.find(m => m.email === email)!.emailVerified, false);
  const addressed = { email, deviceIds: ["lab"], delivery: "copy", access: "user" };
  assert.equal((await api("/api/invitations", "POST", addressed)).status, 409);
  const { id } = await (await api("/api/member/code", "POST", { email }, "")).json() as { id: string };
  await new Promise(resolve => setImmediate(resolve));
  const code = mailed.match(/[0-9]{8}/)![0];
  const proof = await api("/api/member/sign-in", "POST", { id, code }, "");
  assert.equal(proof.status, 204);
  const account = load().members!.find(m => m.email === email)!;
  assert.equal(account.emailVerified, true);
  assert.equal(account.password, undefined);
  for (const cookie of [old, other]) assert.equal((await api("/api/member/account", "GET", undefined, cookie)).status, 401);
  assert.equal((await api("/api/member/account", "GET", undefined, cookieOf(proof))).status, 200);
  assert.equal((await login()).status, 401);
  assert.equal((await api("/api/invitations", "POST", addressed)).status, 201);
});

test("denying the last grant frees the unverified address and signs it out", async () => {
  const email = "denied@example.test";
  const { token, grants } = await invite({ deviceIds: ["lab", "desk"] });
  const cookie = cookieOf(await register(token, { email }));
  for (const [i, grant] of grants.entries()) {
    assert.equal((await api("/api/invitations/" + grant.id, "DELETE")).status, 204);
    assert.equal(load().members!.some(m => m.email === email), i === 0);
  }
  assert.equal((await api("/api/member/account", "GET", undefined, cookie)).status, 401);
  await invite({ email, deviceIds: ["lab"] });
});

test("only explicit all-devices invites can omit the device list", async () => {
  for (const scope of [{}, { deviceIds: [] }, { allDevices: true, deviceIds: "desk" }, { allDevices: true, deviceIds: ["desk"] }])
    assert.equal((await api("/api/invitations", "POST", { delivery: "copy", access: "user", ...scope })).status, 400);
  assert.equal((await api("/api/invitations", "POST", { delivery: "copy", access: "user", deviceIds: ["desk", "gone"] })).status, 404);
  assert.ok((await invite({ allDevices: true })).grants.every(g => g.allDevices === true));
  assert.equal((await invite({ deviceIds: ["desk"] })).grants[0]!.allDevices, false);
});

test("an owner cannot shadow members or legacy grants, and an empty owner email permits open links", async () => {
  for (const email of ["BOUND@example.test", "MAILLESS@example.test"])
    assert.equal((await api("/api/profile", "PATCH", { name: "Owner", email })).status, 409);
  update(d => { d.owner!.email = ""; });
  await invite({ deviceIds: ["desk"] });
});

test("four concurrent failures cannot revoke the fifth, correct PIN", async () => {
  const { token } = await invite({ deviceIds: ["desk"], pin: "ABC123" });
  const results = await Promise.all(["WRONG1", "WRONG2", "WRONG3", "WRONG4", "ABC123"]
    .map((pin, i) => register(token, { email: "parallel" + i + "@example.test", pin })));
  assert.deepEqual(results.map(r => r.status), [403, 403, 403, 403, 200]);
});
