import type { IncomingMessage } from "node:http";
import { activity, clientAddress, failedSignIn, failureClient } from "./activity.ts";
import { config } from "./config.ts";
import { cookies, HttpError } from "./http.ts";
import { hashToken, load, requireRevision, identity, ownerUserId, pendingApproval, update, type AuthData, type Verified } from "./store.ts";

type Method = "Password" | "Passkey" | "Single sign-on" | "Authenticator";

// One owner. Share password failures with ordinary sign-in, keeping other methods available.
// Wrong authenticator codes at sign-in have their own limits by network (checkCodeRate).
const failures: Record<Method, number[]> = { Password: [], Passkey: [], "Single sign-on": [], Authenticator: [] };
const checking: Record<Method, number> = { Password: 0, Passkey: 0, "Single sign-on": 0, Authenticator: 0 };
const starts = { Passkey: [] as number[], "Single sign-on": [] as number[] };

/** Also bound outstanding challenges when the browser never answers them. */
export function checkStart(method: keyof typeof starts) {
  const times = starts[method];
  const now = Date.now();
  while (times.length && times[0]! <= now - 60_000) times.shift();
  if (times.length >= 10) throw new HttpError(429, "Too many prompts. Wait a minute and try again.");
  times.push(now);
}

export function checkRate(method: Method) {
  const times = failures[method];
  const now = Date.now();
  while (times.length && times[0]! < now - 15 * 60_000) times.shift();
  if (times.length + checking[method] >= 10) {
    throw new HttpError(429, method === "Password" ? "Too many wrong passwords. Wait 15 minutes, or sign in with a passkey."
      : method === "Authenticator" ? "Too many wrong authenticator codes. Wait 15 minutes, or sign in with a passkey."
      : "Too many attempts. Wait 15 minutes or use another method.");
  }
}

/**
 * Checks the limit and holds a place in it while a slow check (scrypt) runs, so concurrent guesses count before any
 * of them fails. Call the returned function once the outcome is known, after counting any failure.
 */
export function reserve(method: Method): () => void {
  checkRate(method);
  checking[method]++;
  let released = false;
  return () => {
    if (released) return;
    released = true;
    checking[method]--;
  };
}

/**
 * Wrong authenticator codes after a correct password, at sign-in (I-5). Counted per network (an IPv4 address or an
 * IPv6 /64, as refused sign-ins are), so someone who has the password can spend only their own network's budget, not
 * lock the owner out of code sign-in everywhere. A higher per-account limit and a global ceiling bound how fast
 * guesses from many networks can go. All are rolling windows kept in memory, so a restart clears them. Passkeys are
 * never limited by them. Re-verification counts wrong codes against Password instead (attempt). Tests lower them.
 */
export const codeLimits = { perNetwork: 10, perAccount: 30, global: 100, windowMs: 15 * 60_000 };
const codeFailures = new Map<string, number[]>();

function recentCodeFailures(key: string, now: number) {
  const times = codeFailures.get(key);
  if (!times) return 0;
  while (times.length && times[0]! <= now - codeLimits.windowMs) times.shift();
  if (!times.length) codeFailures.delete(key);
  return times.length;
}

const codeKeys = (req: IncomingMessage, account: string) => ["network:" + failureClient(clientAddress(req)), "account:" + account, "all"];

/** Refuses a code step or code check while this network, this account or every sign-in together has spent its budget. */
export function checkCodeRate(req: IncomingMessage, account: string) {
  const now = Date.now();
  const [network, owner, all] = codeKeys(req, account).map(key => recentCodeFailures(key, now));
  if (network! >= codeLimits.perNetwork || owner! >= codeLimits.perAccount || all! >= codeLimits.global)
    throw new HttpError(429, "Too many wrong authenticator codes. Wait 15 minutes, or sign in with a passkey.");
}

/** Counts a wrong code against its network, its account and the global ceiling, and records it. */
export function recordCodeFailure(req: IncomingMessage, account: string, who: string) {
  const now = Date.now();
  // Networks that stopped guessing are forgotten, so the map stays as small as the recent failures.
  if (codeFailures.size > 1000) for (const key of [...codeFailures.keys()]) recentCodeFailures(key, now);
  for (const key of codeKeys(req, account)) {
    const times = codeFailures.get(key) ?? [];
    times.push(now);
    codeFailures.set(key, times);
  }
  failedSignIn(account, who, "Authenticator code refused", clientAddress(req));
}

/** Counts a failure towards the limit without logging it: there may be no owner yet to log it for. */
export function countFailure(method: Method) {
  failures[method].push(Date.now());
}

export function recordFailure(method: Method, req: IncomingMessage, owner: string, who: string, message: string) {
  countFailure(method);
  failedSignIn(owner, who, message, clientAddress(req));
}

/** Count concurrent attempts while an asynchronous check is in progress. */
export async function attempt<T>(method: Method, req: IncomingMessage, verify: () => Promise<T>): Promise<T> {
  const release = reserve(method);
  let owner: ReturnType<typeof load>["owner"] = null;
  try {
    // Inside the try, so a failing read still gives the reserved place back (final review N-4).
    owner = load().owner;
    return await verify();
  } catch (e) {
    if (owner && e instanceof HttpError && e.status < 500) {
      recordFailure(method, req, owner.id, owner.username, `${method} re-verification failed`);
    }
    throw e;
  } finally {
    release();
  }
}

export function sessionHash(req: IncomingMessage) {
  const token = cookies(req)[config.sessionCookie];
  if (!token) throw new HttpError(401, "Sign in again.");
  return hashToken(token);
}

/** Commit the proof and any credential counter together, without issuing or extending a session. */
export function reverified(req: IncomingMessage, revision: string, method: Method, finish?: (data: AuthData) => void, at = Date.now(), how?: Verified) {
  const token = cookies(req)[config.sessionCookie];
  const owner = update(d => {
    requireRevision(d, revision);
    const who = identity(token, d);
    if (!token || !d.owner || !who || pendingApproval(d, token)) throw new HttpError(401, "Sign in again.");
    finish?.(d);
    d.sessions[hashToken(token)]!.verifiedAt = at;
    if (how) d.sessions[hashToken(token)]!.verifiedWith = how;
    return { id: d.owner.id, name: who.name, person: who.id, primary: who.id === ownerUserId(d) };
  });
  activity(owner.id, owner.name, "Sign-in", owner.primary ? "Owner re-verified" : "Account re-verified", method, "", clientAddress(req), owner.person);
}
