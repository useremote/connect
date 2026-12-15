import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, beforeEach, test } from "node:test";
import { fileURLToPath } from "node:url";

const directory = mkdtempSync(join(tmpdir(), "remote-auth-"));
const authFile = join(directory, "auth.json");
process.env.REMOTE_AUTH_FILE = authFile;
process.env.REMOTE_ORIGIN = "http://localhost:5173";
const { createApp } = await import("./app.ts");
const { load, createSession, changeCredentials } = await import("./store.ts");
const { newSecret } = await import("./totp.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const address = server.address();
assert.ok(address && typeof address === "object");
const base = "http://127.0.0.1:" + address.port;
const localFetch = globalThis.fetch;
const email = "owner@example.test";
const password = "temporary test password";
let session: string;

after(() => {
  server.close();
  rmSync(directory, { recursive: true, force: true });
});

function request(path: string, method = "GET", body?: object, cookie = session) {
  return localFetch(base + path, {
    method,
    redirect: "manual",
    headers: { origin: "http://localhost:5173", cookie, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
}

function firstCookie(response: Response) {
  return response.headers.getSetCookie()[0]!.split(";")[0]!;
}

beforeEach(async () => {
  rmSync(authFile, { force: true });
  const setup = await request("/api/auth/setup/password", "POST", { name: "Owner", email, password }, "");
  assert.equal(setup.status, 200);
  session = firstCookie(setup);
});

test("a competing writer cannot overwrite account data during recovery", () => {
  const before = load();
  const lock = authFile + ".lock";
  writeFileSync(lock, "");
  try {
    assert.throws(() => createSession(before.revision), /Account data is busy/);
    assert.deepEqual(load(), before);
  } finally {
    rmSync(lock);
  }
});

test("password changes invalidate pending codes and other sessions", async () => {
  const other = await request("/api/auth/login/password", "POST", { email, password });
  assert.equal(other.status, 200);
  changeCredentials(load().revision, (data) => {
    data.totp = { secret: newSecret(), lastStep: -1, enabledAt: new Date().toISOString() };
  });
  const pending = await request("/api/auth/login/password", "POST", { email, password });
  assert.deepEqual(await pending.json(), { needsCode: true });
  const previous = load().revision;
  const change = await request("/api/password", "PUT", { current: password, next: password + " changed" });
  assert.equal(change.status, 200);
  assert.equal((await request("/api/auth/settings")).status, 200);
  assert.equal((await request("/api/auth/settings", "GET", undefined, firstCookie(other))).status, 401);
  assert.equal((await request("/api/auth/login/code", "POST", { code: "000000" }, firstCookie(pending))).status, 409);
  assert.throws(() => createSession(previous), /Account settings changed/);
});

test("recovery invalidates outstanding ceremonies and legacy accounts remain readable", async () => {
  const { revision, ...legacy } = load();
  assert.ok(revision);
  writeFileSync(authFile, JSON.stringify(legacy));
  assert.equal((await request("/api/auth/settings")).status, 200);
  const pending = await request("/api/totp/setup", "POST", {});
  assert.equal(pending.status, 200);
  const old = load().revision;
  execFileSync(process.execPath, [fileURLToPath(new URL("./reset.ts", import.meta.url)), "--yes"]);
  assert.throws(() => createSession(old), /Account settings changed/);
  const replacement = await request("/api/auth/setup/password", "POST", { name: "New owner", email, password });
  assert.equal(replacement.status, 200);
  const cookies = firstCookie(replacement) + "; " + firstCookie(pending);
  assert.equal((await request("/api/totp/verify", "POST", { code: "000000" }, cookies)).status, 409);
  assert.equal(load().totp, null);
});

test("SSO binds a verified email once and isolates credentials by issuer and client", async (t) => {
  const issuer = "https://issuer.example.test";
  const clientId = "dashboard";
  let claims: Record<string, unknown> = {};
  let duringExchange: (() => void) | undefined;
  t.mock.method(globalThis, "fetch", async (url: string) => {
    if (url === issuer + "/.well-known/openid-configuration") {
      return Response.json({ issuer, authorization_endpoint: issuer + "/authorize", token_endpoint: issuer + "/token" });
    }
    assert.equal(url, issuer + "/token");
    duringExchange?.();
    return Response.json({ id_token: "test." + Buffer.from(JSON.stringify(claims)).toString("base64url") + ".test" });
  });

  const settings = { issuer, clientId };
  assert.equal((await request("/api/sso", "PUT", { ...settings, clientSecret: "fixture" })).status, 200);
  assert.equal((await request("/api/sso", "PUT", settings)).status, 200);
  assert.equal((await request("/api/sso", "PUT", { ...settings, issuer: issuer + "/other" })).status, 400);
  assert.equal((await request("/api/sso", "PUT", { ...settings, clientId: "other" })).status, 400);
  assert.equal(load().sso?.clientSecret, "fixture");

  async function signIn(extra: Record<string, unknown>) {
    const start = await request("/api/auth/sso/start");
    const params = new URL(start.headers.get("location")!).searchParams;
    claims = { iss: issuer, aud: clientId, exp: Date.now() / 1000 + 60, sub: "owner", nonce: params.get("nonce"), ...extra };
    const response = await request("/auth/oidc/callback?code=test&state=" + params.get("state"), "GET", undefined, firstCookie(start));
    return response.headers.get("location");
  }

  for (const verified of [undefined, false, "true"]) {
    assert.match((await signIn({ email, email_verified: verified }))!, /^\/sign-in/);
    assert.equal(load().sso?.subject, undefined);
  }
  assert.equal(await signIn({ email, email_verified: true }), "/devices");
  assert.equal((await request("/api/sso", "PUT", { ...settings, clientSecret: "rotated" })).status, 200);
  assert.equal(load().sso?.subject, "owner");
  assert.equal(await signIn({}), "/devices");
  assert.match((await signIn({ sub: "other", email, email_verified: true }))!, /^\/sign-in/);
  const count = Object.keys(load().sessions).length;
  duringExchange = () => changeCredentials(load().revision, (data) => { data.sso = null; });
  assert.match((await signIn({}))!, /^\/sign-in/);
  assert.equal(Object.keys(load().sessions).length, count);
});

test("sign-ins, refused attempts and sign-outs are logged with the address, after the session is saved", async () => {
  type Event = { user: string; tag: string; text: string; ip: string };
  const events = async () => ((await (await request("/api/dashboard")).json()) as { events: Event[] }).events;
  const tried = "someone@example.test";
  assert.equal((await request("/api/auth/login/password", "POST", { email: tried, password: "not it" }, "")).status, 401);
  assert.equal((await request("/api/auth/login/password", "POST", { email, password: "wrong " + password }, "")).status, 401);
  const lock = authFile + ".lock";
  writeFileSync(lock, "");
  try {
    assert.equal((await request("/api/auth/login/password", "POST", { email, password }, "")).status, 503);
  } finally {
    rmSync(lock);
  }
  const signIn = await request("/api/auth/login/password", "POST", { email, password }, "");
  assert.equal(signIn.status, 200);
  assert.equal((await request("/api/auth/logout", "POST", {}, firstCookie(signIn))).status, 204);
  const log = await events();
  const signIns = log.filter(e => e.text === "Owner signed in");
  // Setup and one successful password sign-in. The attempt that couldn't be saved isn't one.
  assert.equal(signIns.length, 2);
  const failed = log.filter(e => e.text === "Password sign-in failed");
  assert.deepEqual(failed.map(e => e.user).sort(), [email, tried].sort());
  assert.ok(log.some(e => e.text === "Signed out" && e.user === "Owner"));
  for (const e of [...signIns, ...failed]) assert.match(e.ip, /127\.0\.0\.1/);
  assert.ok(!JSON.stringify(log).includes(password), "no password reaches the log");
  assert.ok(log.every(e => e.tag === "Sign-in"));
});

// Last in the file: it fills the shared password limit for the rest of this process.
test("wrong passwords count towards the limit even when there is no owner yet", async (t) => {
  const later = Date.now() + 16 * 60_000; // past any failures earlier tests left
  t.mock.method(Date, "now", () => later);
  rmSync(authFile, { force: true });
  assert.equal(load().owner, null);
  for (let i = 0; i < 10; i++)
    assert.equal((await request("/api/auth/login/password", "POST", { email, password: "wrong" }, "")).status, 401);
  assert.equal((await request("/api/auth/login/password", "POST", { email, password: "wrong" }, "")).status, 429);
});
