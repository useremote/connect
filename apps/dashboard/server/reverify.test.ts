import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { isoCBOR } from "@simplewebauthn/server/helpers";

const dir = mkdtempSync(join(tmpdir(), "remote-reverify-"));
const origin = "http://localhost:5173";
Object.assign(process.env, { REMOTE_AUTH_FILE: join(dir, "auth.json"), REMOTE_ORIGIN: origin });
const { createApp } = await import("./app.ts");
const { createSession, hashToken, load, update } = await import("./store.ts");
const { codeAt, newSecret } = await import("./totp.ts");
const server = createApp().listen(0, "127.0.0.1");
await once(server, "listening");
const address = server.address();
assert.ok(address && typeof address === "object");
const base = "http://127.0.0.1:" + address.port;
const localFetch = globalThis.fetch;
const email = "owner@example.test";
const password = "temporary test password";

after(() => {
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

function request(path: string, cookie: string, body?: object, method = body ? "POST" : "GET") {
  return localFetch(base + path, { method, redirect: "manual", headers: { origin, cookie, "content-type": "application/json" }, body: JSON.stringify(body) });
}
function cookie(res: Response, index = 0) {
  return res.headers.getSetCookie()[index]!.split(";")[0]!;
}
const session = cookie(await request("/api/auth/setup/password", "", { name: "Owner", email, password }));
const other = "__Host-remote_session=" + createSession(load().revision);
const key = hashToken(session.split("=")[1]!);
const stale = () => update(d => { for (const s of Object.values(d.sessions)) delete s.verifiedAt; });
const post = (path: string, body = {}, cookies = session) => request("/api/auth/reverify/" + path, cookies, body);

test("password plus an unused authenticator code refreshes only the current session and logs the result", async () => {
  const before = load().sessions[key]!;
  assert.equal(before.createdAt, before.verifiedAt);
  const secret = newSecret();
  update(d => { d.totp = { secret, enabledAt: new Date().toISOString(), lastStep: -1 }; });
  stale();
  assert.equal((await request("/api/totp", session, {}, "DELETE")).status, 403, "a stale session cannot remove the second factor");
  assert.equal((await post("password", { password: "wrong" })).status, 401);
  assert.equal((await post("password", { password })).status, 401);
  assert.equal(load().sessions[key]!.verifiedAt, undefined);
  const code = codeAt(secret, Math.floor(Date.now() / 30_000));
  const verified = await post("password", { password, code });
  assert.equal(verified.status, 204);
  assert.equal(verified.headers.has("set-cookie"), false);
  const now = load().sessions[key]!;
  assert.ok(now.verifiedAt);
  assert.equal(now.expiresAt, before.expiresAt);
  assert.equal((await post("password", { password, code }, other)).status, 401);
  assert.deepEqual(Object.keys(load().sessions).filter(k => load().sessions[k]!.verifiedAt), [key]);
  const { events } = await (await request("/api/dashboard", session)).json() as { events: { kind: string; text: string }[] };
  for (const text of ["Owner re-verified", "Password re-verification failed"])
    assert.ok(events.some(e => e.kind === "security" && e.text === text));
  assert.ok(!JSON.stringify(events).includes(password));
});

test("a valid passkey assertion is single use and bound to its session and purpose", async () => {
  stale();
  const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  const { x, y } = publicKey.export({ format: "jwk" });
  const cose = isoCBOR.encode(new Map<number, number | Buffer>([
    [1, 2], [3, -7], [-1, 1], [-2, Buffer.from(x!, "base64url")], [-3, Buffer.from(y!, "base64url")],
  ]));
  const id = randomBytes(32).toString("base64url");
  update(d => { d.passkeys.push({ id, publicKey: Buffer.from(cose).toString("base64url"), counter: 0, kind: "key", name: "Test", createdAt: new Date().toISOString() }); });
  const hash = (data: string | Buffer) => createHash("sha256").update(data).digest();
  async function assertion() {
    const options = await post("options");
    const { challenge } = await options.json() as { challenge: string };
    const client = Buffer.from(JSON.stringify({ type: "webauthn.get", origin, challenge }));
    const auth = Buffer.concat([hash("localhost"), Buffer.from([5, 0, 0, 0, 1])]);
    const signature = sign("sha256", Buffer.concat([auth, hash(client)]), privateKey);
    const response = { clientDataJSON: client.toString("base64url"), authenticatorData: auth.toString("base64url"), signature: signature.toString("base64url") };
    return { ceremony: "; " + cookie(options), body: { id, rawId: id, type: "public-key", response, clientExtensionResults: {} } };
  }
  const a = await assertion();
  assert.equal((await post("verify", a.body, other + a.ceremony)).status, 403);
  assert.equal((await post("verify", a.body, session + a.ceremony)).status, 400);
  const b = await assertion();
  assert.equal((await request("/api/auth/login/verify", session + b.ceremony, b.body)).status, 400);
  assert.ok(Object.values(load().sessions).every(s => !s.verifiedAt));
  const c = await assertion();
  assert.equal((await post("verify", c.body, session + c.ceremony)).status, 204);
  assert.equal((await post("verify", c.body, session + c.ceremony)).status, 400);
  assert.equal(load().passkeys[0]!.counter, 1);
  assert.ok(load().sessions[key]!.verifiedAt);
});

test("SSO requires a fresh provider sign-in and a single-use return to the original Strict session", async t => {
  stale();
  const issuer = "https://id.example.test";
  const next = "/devices/test/terminal";
  update(d => { d.sso = { issuer, clientId: "remote", clientSecret: "fixture", subject: "owner" }; });
  let claims: object;
  t.mock.method(globalThis, "fetch", async (url: string) => url.endsWith("/token")
    ? Response.json({ id_token: "test." + Buffer.from(JSON.stringify(claims)).toString("base64url") + ".test" })
    : Response.json({ issuer, authorization_endpoint: issuer + "/authorize", token_endpoint: issuer + "/token" }));
  async function callback(age: number | undefined, sub = "owner") {
    const start = await post("sso", { next });
    const params = new URL((await start.json() as { url: string }).url).searchParams;
    assert.equal(params.get("prompt"), "login");
    assert.equal(params.get("max_age"), "0");
    const now = Math.floor(Date.now() / 1000);
    claims = { iss: issuer, aud: "remote", exp: now + 60, nonce: params.get("nonce"), sub, auth_time: age === undefined ? undefined : now - age };
    return request("/auth/oidc/callback?code=test&state=" + params.get("state"), cookie(start));
  }
  for (const age of [undefined, 60, -60])
    assert.equal((await callback(age)).headers.get("location"), next + "?reverify=failed");
  assert.equal((await callback(0, "other")).headers.get("location"), next + "?reverify=failed");
  const foreign = cookie(await callback(0), 1);
  assert.equal((await post("sso/finish", { next }, other + "; " + foreign)).status, 403);
  const res = await callback(0);
  assert.equal(res.headers.get("location"), next + "?reverify=sso");
  assert.ok(Object.values(load().sessions).every(s => !s.verifiedAt));
  const proof = session + "; " + cookie(res, 1);
  assert.equal((await post("sso/finish", { next }, proof)).status, 204);
  assert.equal((await post("sso/finish", { next }, proof)).status, 400);
  assert.ok(load().sessions[key]!.verifiedAt);
  assert.equal(Object.keys(load().sessions).length, 2);
});

test("an SSO sign-in counts as a fresh verification only when the provider authenticated during the flow", async t => {
  const issuer = "https://id.example.test";
  update(d => { d.sso = { issuer, clientId: "remote", clientSecret: "fixture", subject: "owner" }; });
  let claims: object;
  t.mock.method(globalThis, "fetch", async (url: string) => url.endsWith("/token")
    ? Response.json({ id_token: "test." + Buffer.from(JSON.stringify(claims)).toString("base64url") + ".test" })
    : Response.json({ issuer, authorization_endpoint: issuer + "/authorize", token_endpoint: issuer + "/token" }));
  async function signIn(age: number | undefined) {
    const start = await request("/api/auth/sso/start", "");
    const params = new URL(start.headers.get("location")!).searchParams;
    const now = Math.floor(Date.now() / 1000);
    claims = { iss: issuer, aud: "remote", exp: now + 60, nonce: params.get("nonce"), sub: "owner", auth_time: age === undefined ? undefined : now - age };
    const res = await request("/auth/oidc/callback?code=test&state=" + params.get("state"), cookie(start));
    const signedIn = res.headers.getSetCookie().map(c => c.split(";")[0]!).find(c => c.startsWith("__Host-remote_session=") && c.length > 25);
    assert.ok(signedIn, "the sign-in itself succeeds either way");
    return load().sessions[hashToken(signedIn.split("=")[1]!)]!;
  }
  // No auth_time, an earlier provider session (before this flow started), or one too old: signed in, but not verified.
  for (const age of [undefined, 60, 10 * 60]) assert.equal((await signIn(age)).verifiedAt, undefined, `auth_time ${age} isn't fresh`);
  const fresh = await signIn(0);
  assert.ok(fresh.verifiedAt && Date.now() - fresh.verifiedAt < 5000, "a sign-in the provider just checked is fresh");
});

test("wrong passwords share the sign-in rate limit", async t => {
  stale();
  const later = Date.now() + 16 * 60_000;
  t.mock.method(Date, "now", () => later);
  for (let i = 0; i < 10; i++) assert.equal((await post("password", { password: "wrong" })).status, 401);
  assert.equal((await post("password", { password })).status, 429);
  assert.equal((await request("/api/auth/login/password", "", { email, password })).status, 429);
  assert.equal(load().sessions[key]!.verifiedAt, undefined);
});
