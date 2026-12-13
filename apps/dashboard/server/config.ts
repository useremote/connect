// Settings for the Remote auth server, read from the environment.
//   REMOTE_ORIGIN         The address people open in the browser, e.g. https://remote.example.com.
//                         Passkeys are bound to its hostname. Default http://localhost:5173.
//   REMOTE_PORT           Port to listen on. Default: the origin's port, or 5173.
//   REMOTE_HOST           Interface to listen on. Default 127.0.0.1.
//   REMOTE_AUTH_FILE      Where the owner, passkeys and sessions are stored. Default .data/auth.json.
//   REMOTE_SESSION_HOURS  How long a sign-in lasts. Default 24.
//   REMOTE_UPDATE_REPO    The GitHub repository whose releases the update check reads. Default useremote/remote.
//   REMOTE_UPDATE_TOKEN   A GitHub token that can read that repository's releases. Needed while it is private.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join, resolve } from "node:path";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const origin = new URL(process.env.REMOTE_ORIGIN || "http://localhost:5173");

if (origin.protocol !== "https:" && origin.hostname !== "localhost") {
  throw new Error("REMOTE_ORIGIN must use https, except for http://localhost.");
}

export const config = {
  origin: origin.origin,
  rpID: origin.hostname,
  rpName: "Remote",
  port: Number(process.env.REMOTE_PORT || process.env.PORT) || Number(origin.port) || 5173,
  host: process.env.REMOTE_HOST || "127.0.0.1",
  authFile: resolve(process.env.REMOTE_AUTH_FILE || join(root, ".data/auth.json")),
  dist: join(root, "dist"),
  sessionMs: (Number(process.env.REMOTE_SESSION_HOURS) || 24) * 60 * 60 * 1000,
  /** How long a passkey prompt can stay open. */
  ceremonyMs: 5 * 60 * 1000,
  /** The version this dashboard is, from package.json. The update check compares releases with it. */
  version: (JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as { version?: string }).version ?? "0.0.0",
  updateRepo: process.env.REMOTE_UPDATE_REPO || "useremote/remote",
  updateToken: process.env.REMOTE_UPDATE_TOKEN || process.env.GITHUB_TOKEN || "",
  sessionCookie: "__Host-remote_session",
  ceremonyCookie: "__Host-remote_ceremony",
};
