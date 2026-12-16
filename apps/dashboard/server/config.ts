// Settings for the Remote auth server, read from the environment.
//   REMOTE_ORIGIN         The address people open in the browser, e.g. https://remote.example.com.
//                         Passkeys are bound to its hostname. Default http://localhost:5173.
//   REMOTE_PORT           Port to listen on. Default: the origin's port, or 5173.
//   REMOTE_HOST           Interface to listen on. Default 127.0.0.1.
//   REMOTE_AUTH_FILE      Where the owner, passkeys and sessions are stored. Default: a per-user folder outside the
//                         checkout (see dataFile below), so deleting or replacing the dashboard keeps its data.
//   REMOTE_SESSION_HOURS  How long a sign-in lasts. Default 24.
//   REMOTE_UPDATE_REPO    The GitHub repository whose releases the update check reads. Default useremote/remote.
//   REMOTE_UPDATE_TOKEN   A GitHub token that can read that repository's releases. Needed while it is private.
//   REMOTE_UPDATE_CHANNEL stable or dev: the release channel to follow until the owner picks one in
//                         Settings. Default: the build's own channel, or stable.
//   REMOTE_RELEASE_PUBLIC_KEY, REMOTE_RELEASE_MLDSA65_PUBLIC_KEY
//                         The stable key set's raw public keys (base64): stable releases are listed only when both
//                         verify. Default: RELEASE_SIGNING_KEYS in packages/shared/releases.ts.
//   REMOTE_PRERELEASE_PUBLIC_KEY, REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY
//                         The pre-release key set, for Dev releases. Without it, they are never listed.
import { existsSync, readFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { dirname, join, resolve } from "node:path";
import { CHANNELS, PRERELEASE_SIGNING_KEYS, RELEASE_SIGNING_KEYS, isChannel, type BuildChannel, type Channel, type KeySet } from "@remote/shared/releases";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const packageVersion = (JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as { version?: string }).version ?? "0.0.0";

/** The build stamp `npm run build` writes (build.mjs). Without one, as in tests and `--serve`, this is a development build. */
function readBuild(): { version: string; channel: BuildChannel } {
  try {
    const raw = JSON.parse(readFileSync(join(root, "dist", "build-info.json"), "utf8")) as { version?: unknown; channel?: unknown };
    if (typeof raw.version === "string" && (isChannel(raw.channel) || raw.channel === "development")) return { version: raw.version, channel: raw.channel };
  } catch {}
  return { version: packageVersion, channel: "development" };
}
const build = readBuild();

function presetChannel(): Channel | undefined {
  const value = process.env.REMOTE_UPDATE_CHANNEL?.trim().toLowerCase();
  if (!value) return undefined;
  if (!isChannel(value)) throw new Error(`REMOTE_UPDATE_CHANNEL must be one of ${CHANNELS.join(", ")}.`);
  return value;
}
const origin = new URL(process.env.REMOTE_ORIGIN || "http://localhost:5173");

if (origin.protocol !== "https:" && origin.hostname !== "localhost") {
  throw new Error("REMOTE_ORIGIN must use https, except for http://localhost.");
}

/**
 * The default data file. An existing .data/auth.json in the checkout (where older versions kept it) is still used.
 * Otherwise it lives in the user's own data folder, which survives deleting the dashboard: %LOCALAPPDATA%\Remote\dashboard
 * on Windows, ~/Library/Application Support/Remote/dashboard on macOS, $XDG_DATA_HOME/remote/dashboard elsewhere. Delete
 * that folder to remove the data. Tests that don't choose a file get a temporary one, never the real data.
 */
function dataFile(): string {
  const legacy = join(root, ".data/auth.json");
  if (process.env.NODE_TEST_CONTEXT) return join(tmpdir(), `remote-test-${process.pid}`, "auth.json");
  if (existsSync(legacy)) return legacy;
  const home = homedir();
  const base = process.platform === "win32" ? join(process.env.LOCALAPPDATA || join(home, "AppData", "Local"), "Remote")
    : process.platform === "darwin" ? join(home, "Library", "Application Support", "Remote")
    : join(process.env.XDG_DATA_HOME || join(home, ".local", "share"), "remote");
  return join(base, "dashboard", "auth.json");
}

export const config = {
  origin: origin.origin,
  rpID: origin.hostname,
  rpName: "Remote",
  port: Number(process.env.REMOTE_PORT || process.env.PORT) || Number(origin.port) || 5173,
  host: process.env.REMOTE_HOST || "127.0.0.1",
  authFile: resolve(process.env.REMOTE_AUTH_FILE || dataFile()),
  dist: join(root, "dist"),
  sessionMs: (Number(process.env.REMOTE_SESSION_HOURS) || 24) * 60 * 60 * 1000,
  /** How long a passkey prompt can stay open. */
  ceremonyMs: 5 * 60 * 1000,
  /** The version this dashboard is, from its build stamp or package.json. The update check compares releases with it. */
  version: build.version,
  /** What this build was made as: stable, dev or development (build.mjs). */
  buildChannel: build.channel,
  /** REMOTE_UPDATE_CHANNEL: the channel to follow until the owner picks one. */
  updateChannel: presetChannel(),
  updateRepo: process.env.REMOTE_UPDATE_REPO || "useremote/remote",
  updateToken: process.env.REMOTE_UPDATE_TOKEN || process.env.GITHUB_TOKEN || "",
  sessionCookie: "__Host-remote_session",
  ceremonyCookie: "__Host-remote_ceremony",
};

/**
 * The release key sets' public pins, read from the environment each time (tests change it). A set's Ed25519 variable
 * replaces the built-in list; an empty one falls back to it.
 */
export function releasePins(env: NodeJS.ProcessEnv = process.env): Record<KeySet, { ed: readonly string[]; ml?: string }> {
  const pins = (ed: string, ml: string, builtIn: readonly string[]) => ({ ed: env[ed] ? [env[ed]] : builtIn, ml: env[ml] || undefined });
  return {
    stable: pins("REMOTE_RELEASE_PUBLIC_KEY", "REMOTE_RELEASE_MLDSA65_PUBLIC_KEY", RELEASE_SIGNING_KEYS),
    prerelease: pins("REMOTE_PRERELEASE_PUBLIC_KEY", "REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY", PRERELEASE_SIGNING_KEYS),
  };
}
