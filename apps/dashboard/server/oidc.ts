import { clientName, clientAddress } from "./activity.ts";
// Single sign-on with OpenID Connect: the authorization code flow with PKCE, state and nonce.
// The ID token comes straight from the provider's token endpoint over TLS, which OpenID Connect
// Core 3.1.3.7 accepts in place of checking its signature. Its issuer, audience, expiry and nonce
// are still checked. The owner is matched by email on first use, then by the provider's subject id.
import { createHash, randomBytes } from "node:crypto";
import type { IncomingMessage, ServerResponse } from "node:http";
import { config } from "./config.ts";
import { HttpError, cookie, cookies, redirect, safeNext, send } from "./http.ts";
import { startPending } from "./pending.ts";
import { recordFailure, sessionHash } from "./reverify.ts";
import { createSession, freshVerification, load, requireRevision, type SsoSettings } from "./store.ts";

export const redirectUri = `${config.origin}/auth/oidc/callback`;
const SSO_COOKIE = "__Host-remote_sso";
const FLOW_MS = 10 * 60 * 1000;

interface Discovery {
  issuer: string;
  authorization_endpoint: string;
  token_endpoint: string;
  token_endpoint_auth_methods_supported?: string[];
}

function checkUrl(value: string, what: string): URL {
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    throw new HttpError(400, `The ${what} isn't a valid address.`);
  }
  const local = url.hostname === "localhost" || url.hostname === "127.0.0.1";
  if (url.protocol !== "https:" && !(local && url.protocol === "http:")) throw new HttpError(400, `The ${what} must use https.`);
  return url;
}

const cache = new Map<string, { doc: Discovery; until: number }>();

/** Reads the provider's settings from <issuer>/.well-known/openid-configuration. */
export async function discover(issuer: string): Promise<Discovery> {
  const hit = cache.get(issuer);
  if (hit && hit.until > Date.now()) return hit.doc;
  checkUrl(issuer, "issuer URL");
  let doc: Discovery;
  try {
    const res = await fetch(`${issuer.replace(/\/$/, "")}/.well-known/openid-configuration`, { signal: AbortSignal.timeout(8000), redirect: "error" });
    if (!res.ok) throw new Error();
    doc = (await res.json()) as Discovery;
  } catch {
    throw new HttpError(400, "Remote couldn't read the provider's OpenID settings at that issuer URL.");
  }
  if (typeof doc.issuer !== "string" || doc.issuer.replace(/\/$/, "") !== issuer.replace(/\/$/, "")) {
    throw new HttpError(400, "The provider reports a different issuer URL. Copy it exactly from the provider.");
  }
  checkUrl(doc.authorization_endpoint, "provider's sign-in address");
  checkUrl(doc.token_endpoint, "provider's token address");
  cache.set(issuer, { doc, until: Date.now() + 10 * 60 * 1000 });
  return doc;
}

const flows = new Map<string, { revision: string; verifier: string; nonce: string; next: string; expiresAt: number; session?: string; started: number }>();
const b64 = (bytes: Buffer) => bytes.toString("base64url");

export async function start(res: ServerResponse, next: unknown, session?: string) {
  const { sso, revision } = load();
  if (session && !sso?.subject) throw new HttpError(409, "Sign in with your provider first to link the account.");
  if (!sso) return redirect(res, `/sign-in?sso_error=${encodeURIComponent("Single sign-on isn't set up yet.")}`);
  const doc = await discover(sso.issuer);
  const now = Date.now();
  for (const [k, f] of flows) if (f.expiresAt <= now) flows.delete(k);
  const state = b64(randomBytes(24));
  const verifier = b64(randomBytes(32));
  const nonce = b64(randomBytes(24));
  flows.set(state, { revision, verifier, nonce, next: safeNext(next), expiresAt: now + FLOW_MS, session, started: now });
  const url = new URL(doc.authorization_endpoint);
  url.search = new URLSearchParams({
    response_type: "code",
    client_id: sso.clientId,
    redirect_uri: redirectUri,
    scope: "openid email profile",
    state,
    nonce,
    code_challenge: b64(createHash("sha256").update(verifier).digest()),
    code_challenge_method: "S256",
    ...(session ? { prompt: "login", max_age: "0" } : {}),
  }).toString();
  // Lax, because the provider sends the browser back here from another site.
  const setCookies = [cookie(SSO_COOKIE, state, FLOW_MS / 1000, "Lax")];
  if (session) return send(res, 200, { url: url.toString() }, setCookies);
  redirect(res, url.toString(), setCookies);
}

function claims(idToken: unknown): Record<string, unknown> {
  const part = typeof idToken === "string" ? idToken.split(".")[1] : undefined;
  if (!part) throw new Error("The provider didn't send an ID token.");
  try {
    return JSON.parse(Buffer.from(part, "base64url").toString("utf8")) as Record<string, unknown>;
  } catch {
    throw new Error("The provider's ID token couldn't be read.");
  }
}

async function exchange(sso: SsoSettings, doc: Discovery, code: string, verifier: string) {
  const body = new URLSearchParams({ grant_type: "authorization_code", code, redirect_uri: redirectUri, code_verifier: verifier, client_id: sso.clientId });
  const headers: Record<string, string> = { "Content-Type": "application/x-www-form-urlencoded", Accept: "application/json" };
  const methods = doc.token_endpoint_auth_methods_supported;
  if (!methods || methods.includes("client_secret_basic")) {
    headers.Authorization = `Basic ${Buffer.from(`${encodeURIComponent(sso.clientId)}:${encodeURIComponent(sso.clientSecret)}`).toString("base64")}`;
  } else {
    body.set("client_secret", sso.clientSecret);
  }
  let res: Response;
  try {
    res = await fetch(doc.token_endpoint, { method: "POST", headers, body, signal: AbortSignal.timeout(8000), redirect: "error" });
  } catch {
    throw new Error("Remote couldn't reach the provider.");
  }
  const data = (await res.json().catch(() => ({}))) as { id_token?: string; error?: string };
  if (!res.ok) throw new Error(data.error === "invalid_client" ? "The provider rejected the client ID or secret." : "The provider didn't accept the sign-in.");
  return claims(data.id_token);
}

export async function callback(req: IncomingMessage, res: ServerResponse, url: URL) {
  const clear = cookie(SSO_COOKIE, "", 0, "Lax");
  const state = url.searchParams.get("state") ?? "";
  const flow = flows.get(state);
  flows.delete(state);
  const fail = (message: string) => {
    if (flow?.session) {
      const { owner } = load();
      if (owner) recordFailure("Single sign-on", req, owner.id, owner.email || owner.name, "Single sign-on re-verification failed");
      return redirect(res, flow.next + "?reverify=failed", [clear]);
    }
    redirect(res, `/sign-in?sso_error=${encodeURIComponent(message)}`, [clear]);
  };
  if (!state || state !== cookies(req)[SSO_COOKIE] || !flow || flow.expiresAt <= Date.now()) return fail("Single sign-on expired. Try again.");
  if (url.searchParams.get("error")) return fail("Single sign-on was cancelled or refused.");
  if (flow.session && cookies(req)[config.sessionCookie] && flow.session !== sessionHash(req)) return fail("Session changed.");
  const { sso, owner, revision } = load();
  if (flow.revision !== revision) return fail("Account settings changed. Start again.");
  if (!sso || !owner) return fail("Single sign-on isn't set up yet.");
  try {
    const doc = await discover(sso.issuer);
    if (doc.issuer !== sso.issuer) return fail("The provider issuer changed. Check your settings.");
    requireRevision(load(), revision);
    const c = await exchange(sso, doc, url.searchParams.get("code") ?? "", flow.verifier);
    const aud = Array.isArray(c.aud) ? c.aud : [c.aud];
    if (c.iss !== doc.issuer || !aud.includes(sso.clientId) || (aud.length > 1 && c.azp !== sso.clientId)) throw new Error("The ID token wasn't meant for Remote.");
    if (typeof c.exp !== "number" || c.exp * 1000 < Date.now() - 60_000) throw new Error("The ID token has expired.");
    if (c.nonce !== flow.nonce) throw new Error("Single sign-on expired. Try again.");
    if (typeof c.sub !== "string" || !c.sub) throw new Error("The provider didn't say who you are.");
    const subject = c.sub;
    if (sso.subject) {
      if (c.sub !== sso.subject) throw new Error("That account isn't the one linked to Remote.");
    } else {
      const email = typeof c.email === "string" ? c.email.toLowerCase() : "";
      if (!owner.email) throw new Error("Add your email in Edit profile, then try single sign-on again.");
      if (!email || email !== owner.email.toLowerCase() || c.email_verified !== true) throw new Error("The provider must verify your Remote email address.");
    }
    // A provider that keeps its own session can sign the owner in without asking for anything, so a sign-in counts as
    // a fresh verification only when the provider says it authenticated them during this flow (as re-verification requires).
    const authTime = typeof c.auth_time === "number" ? c.auth_time * 1000 : NaN;
    const fresh = freshVerification(authTime) && authTime >= Math.floor(flow.started / 1000) * 1000;
    if (flow.session) {
      if (!fresh) return fail("The provider didn't confirm a fresh sign-in.");
      // The Strict session cookie can be absent on a cross-site return. Only a same-origin POST
      // with both that original cookie and this single-use proof may update the session.
      const proof = startPending({ kind: "reverify-sso", revision, session: flow.session, sso: { subject, authTime, next: flow.next } });
      return redirect(res, flow.next + "?reverify=sso", [clear, proof]);
    }
    const token = createSession(revision, (data) => {
      if (!data.sso || (data.sso.subject && data.sso.subject !== subject)) {
        throw new HttpError(409, "The linked account changed. Start again.");
      }
      data.sso.subject = subject;
    }, clientAddress(req), clientName(req.headers["user-agent"]), fresh ? authTime : null);
    redirect(res, flow.next, [clear, cookie(config.sessionCookie, token, config.sessionMs / 1000)]);
  } catch (e) {
    if (e instanceof Error && "code" in e) throw e;
    return fail(e instanceof Error ? e.message : "Single sign-on failed.");
  }
}
