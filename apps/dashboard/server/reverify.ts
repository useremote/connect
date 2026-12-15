import type { IncomingMessage } from "node:http";
import { activity, clientAddress, failedSignIn } from "./activity.ts";
import { config } from "./config.ts";
import { cookies, HttpError } from "./http.ts";
import { hashToken, load, requireRevision, sessionIsValid, update, type AuthData } from "./store.ts";

type Method = "Password" | "Passkey" | "Single sign-on";

// One owner. Share password failures with ordinary sign-in, keeping other methods available.
const failures: Record<Method, number[]> = { Password: [], Passkey: [], "Single sign-on": [] };
const checking: Record<Method, number> = { Password: 0, Passkey: 0, "Single sign-on": 0 };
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
      : "Too many attempts. Wait 15 minutes or use another method.");
  }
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
  checkRate(method);
  const { owner } = load();
  checking[method]++;
  try {
    return await verify();
  } catch (e) {
    if (owner && e instanceof HttpError && e.status < 500) {
      recordFailure(method, req, owner.id, owner.email || owner.name, `${method} re-verification failed`);
    }
    throw e;
  } finally {
    checking[method]--;
  }
}

export function sessionHash(req: IncomingMessage) {
  const token = cookies(req)[config.sessionCookie];
  if (!token) throw new HttpError(401, "Sign in again.");
  return hashToken(token);
}

/** Commit the proof and any credential counter together, without issuing or extending a session. */
export function reverified(req: IncomingMessage, revision: string, method: Method, finish?: (data: AuthData) => void, at = Date.now()) {
  const token = cookies(req)[config.sessionCookie];
  const owner = update(d => {
    requireRevision(d, revision);
    if (!token || !d.owner || !sessionIsValid(token, d)) throw new HttpError(401, "Sign in again.");
    finish?.(d);
    d.sessions[hashToken(token)]!.verifiedAt = at;
    return d.owner;
  });
  activity(owner.id, owner.name, "Sign-in", "Owner re-verified", method, "", clientAddress(req));
}
