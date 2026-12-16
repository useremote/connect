// An invited member's own account settings: name and password. The owner's are in auth.ts.
//   GET   /api/member/account    { name, email, password }
//   PATCH /api/member/profile    name
//   PUT   /api/member/password   set or change the password: the current one, or a sign-in in the last few minutes
import type { IncomingMessage } from "node:http";
import { config } from "./config.ts";
import { HttpError, cookies, jsonBody, send, text, type Routes } from "./http.ts";
import { checkNewPassword, hashPassword, verifyPassword } from "./password.ts";
import { countFailure, reserve } from "./reverify.ts";
import { hashToken, identity, load, memberAccount, recentlyVerified, update, type AuthData, type MemberAccount } from "./store.ts";

/** The signed-in member's email and session token. The owner has no member account. */
function signedInMember(req: IncomingMessage, d: AuthData) {
  const token = cookies(req)[config.sessionCookie];
  const email = token ? d.sessions[hashToken(token)]?.member : undefined;
  if (!token || !email || !identity(token, d)) throw new HttpError(404, "Not found.");
  return { token, email };
}

/** Members from before member accounts have only their grants. Their account is made on first change. */
function accountFor(d: AuthData, email: string): MemberAccount {
  let account = memberAccount(d, email);
  if (!account) (d.members ??= []).push(account = { email, emailVerified: true, name: email, createdAt: new Date().toISOString() });
  return account;
}

const view = (d: AuthData, email: string) => {
  const account = memberAccount(d, email);
  return { name: account?.name || email, email, password: account?.password ? { changedAt: account.password.changedAt } : null };
};

export const memberRoutes: Routes = {
  "GET /api/member/account": async (req, res) => {
    const d = load();
    send(res, 200, view(d, signedInMember(req, d).email));
  },

  "PATCH /api/member/profile": async (req, res) => {
    const name = text((await jsonBody<{ name: string }>(req)).name);
    if (!name || name.length > 80) throw new HttpError(400, "Enter a name of up to 80 characters.");
    const result = update(d => {
      const { email } = signedInMember(req, d);
      accountFor(d, email).name = name;
      return view(d, email);
    });
    send(res, 200, result);
  },

  "PUT /api/member/password": async (req, res) => {
    const body = await jsonBody<{ current: string; next: string }>(req);
    const d0 = load();
    const { token, email } = signedInMember(req, d0);
    const before = memberAccount(d0, email)?.password?.hash;
    if (before) {
      const release = reserve("Password");
      try {
        if (!(await verifyPassword(typeof body.current === "string" ? body.current : "", before))) {
          countFailure("Password");
          throw new HttpError(401, "Your current password isn't right.");
        }
      } finally {
        release();
      }
    } else if (!recentlyVerified(d0, token)) {
      // A first password needs a fresh sign-in, as the owner's sign-in changes do.
      throw new HttpError(403, "Sign out and sign in again before changing your sign-in details.");
    }
    const hash = await hashPassword(checkNewPassword(body.next));
    const result = update(d => {
      if (signedInMember(req, d).email !== email) throw new HttpError(401, "Sign in again.");
      const account = accountFor(d, email);
      if (account.password?.hash !== before) throw new HttpError(409, "Your password changed. Start again.");
      account.password = { hash, changedAt: new Date().toISOString() };
      // Every other browser signed in to this account signs out.
      const kept = hashToken(token);
      for (const [key, s] of Object.entries(d.sessions)) if (s.member === email && key !== kept) delete d.sessions[key];
      return view(d, email);
    });
    send(res, 200, result);
  },
};
