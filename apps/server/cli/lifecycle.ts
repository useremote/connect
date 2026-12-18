// Starting, stopping and finding the dashboard server process for the remote-server CLI.
//
// The server runs detached from the CLI (apps/dashboard/server/main.ts under the same Node). Its process id comes from
// the data folder's lock file (data-dir.ts lockDataDir), not a second pid file: the lock is the one record that a
// server holds the folder. While it runs it also writes server-status.json (managed.ts) with its address and load.
// Stopping writes the pid into dashboard.stop, which the server answers by closing cleanly; after STOP_GRACE_MS the CLI
// ends it by force (TerminateProcess on Windows, SIGTERM then SIGKILL elsewhere).
import { spawn } from "node:child_process";
import { closeSync, existsSync, openSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { hostname } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { LOCK_FILE, LOCK_STALE_MS } from "../../dashboard/server/data-dir.ts";
import { LOG_FILE, START_LOG, STATUS_FILE, STOP_FILE, type Status } from "../../dashboard/server/managed.ts";
import { tryListen, portOwner } from "../../dashboard/server/diagnostics.ts";
import { readSettings, resolveNetwork } from "../../dashboard/server/server-config.ts";

const here = dirname(fileURLToPath(import.meta.url));
/** The dashboard server's entry point. A packaged build sets REMOTE_SERVER_MAIN. */
export const serverMain = () => resolve(process.env.REMOTE_SERVER_MAIN || join(here, "..", "..", "dashboard", "server", "main.ts"));
export const START_TIMEOUT_MS = 30_000;
export const STOP_GRACE_MS = 10_000;

export class CliError extends Error {}

export type Paths = { authFile: string; dataDir: string };

export function alive(pid: number) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (e) {
    return (e as NodeJS.ErrnoException).code === "EPERM";
  }
}

const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** The lock's holder when it is a live process on this computer, or null. */
export function lockHolder(dataDir: string): { pid: number; startedAt: string } | null {
  const file = join(dataDir, LOCK_FILE);
  try {
    const age = Date.now() - statSync(file).mtimeMs;
    const h = JSON.parse(readFileSync(file, "utf8")) as { pid?: unknown; host?: unknown; startedAt?: unknown };
    if (typeof h.pid !== "number" || h.host !== hostname() || age > LOCK_STALE_MS || !alive(h.pid)) return null;
    return { pid: h.pid, startedAt: typeof h.startedAt === "string" ? h.startedAt : "" };
  } catch {
    return null;
  }
}

/** The lock file's holder on another computer (a shared folder), for a clear refusal. */
export function foreignHolder(dataDir: string): string {
  try {
    const h = JSON.parse(readFileSync(join(dataDir, LOCK_FILE), "utf8")) as { host?: unknown };
    const age = Date.now() - statSync(join(dataDir, LOCK_FILE)).mtimeMs;
    return typeof h.host === "string" && h.host !== hostname() && age <= LOCK_STALE_MS ? h.host : "";
  } catch {
    return "";
  }
}

/** The running server's own report, when it belongs to the lock's holder and is recent. */
export function readStatus(dataDir: string, pid?: number): Status | null {
  try {
    const s = JSON.parse(readFileSync(join(dataDir, STATUS_FILE), "utf8")) as Status;
    if (pid !== undefined && s.pid !== pid) return null;
    if (Date.now() - Date.parse(s.updatedAt) > 30_000) return null;
    return s;
  } catch {
    return null;
  }
}

export type State = {
  state: "running" | "starting" | "stopped";
  pid: number | null;
  startedAt: string | null;
  status: Status | null;
};

export function serverState(dataDir: string): State {
  const holder = lockHolder(dataDir);
  if (!holder) return { state: "stopped", pid: null, startedAt: null, status: null };
  const status = readStatus(dataDir, holder.pid);
  return { state: status ? "running" : "starting", pid: holder.pid, startedAt: status?.startedAt ?? holder.startedAt, status };
}

function tail(file: string, lines = 20) {
  try {
    return readFileSync(file, "utf8").trim().split(/\r?\n/).slice(-lines).join("\n");
  } catch {
    return "";
  }
}

/** Starts the server in the background and waits until it serves. Returns its status. */
export async function startServer(paths: Paths, env: NodeJS.ProcessEnv = process.env): Promise<{ already: boolean; status: Status }> {
  const current = serverState(paths.dataDir);
  if (current.state !== "stopped") {
    const status = current.status ?? (await waitForStatus(paths.dataDir, current.pid!, null));
    return { already: true, status };
  }
  const other = foreignHolder(paths.dataDir);
  if (other) throw new CliError(`A Remote dashboard on ${other} is using ${paths.dataDir}. Stop it there first.`);
  // Refuse a bad server.json here, with its message, rather than in a background process.
  const settings = readSettings(paths.dataDir).settings;
  const net = resolveNetwork(settings, env);
  const main = serverMain();
  if (!existsSync(main)) throw new CliError(`Can't find the dashboard server at ${main}.`);
  const dist = join(dirname(main), "..", "dist", "index.html");
  if (!existsSync(dist)) throw new CliError(`The dashboard isn't built yet. Run "npm run build" in the Remote folder first.`);
  const busy = await tryListen(net.port, net.host);
  if (busy === "EADDRINUSE") {
    const who = await portOwner(net.port);
    throw new CliError(`Port ${net.port} is in use by ${who || "another program"}. Stop it, or run "remote-server config set port <number>".`);
  }
  rmSync(join(paths.dataDir, STOP_FILE), { force: true });
  const { mkdirSync } = await import("node:fs");
  mkdirSync(paths.dataDir, { recursive: true });
  const startLog = join(paths.dataDir, START_LOG);
  const err = openSync(startLog, "w", 0o600);
  let exited: number | null = null;
  try {
    const child = spawn(process.execPath, [main], {
      cwd: dirname(main),
      detached: true,
      windowsHide: true,
      stdio: ["ignore", "ignore", err],
      env: { ...env, REMOTE_AUTH_FILE: paths.authFile, REMOTE_LOG_FILE: join(paths.dataDir, LOG_FILE), REMOTE_MANAGED: "1", NODE_TEST_CONTEXT: "" },
    });
    child.once("exit", (code) => (exited = code ?? 1));
    child.unref();
    const status = await waitForStatus(paths.dataDir, child.pid!, () => exited, startLog);
    return { already: false, status };
  } finally {
    closeSync(err);
  }
}

async function waitForStatus(dataDir: string, pid: number, exited: (() => number | null) | null, startLog = join(dataDir, START_LOG)): Promise<Status> {
  const deadline = Date.now() + START_TIMEOUT_MS;
  while (Date.now() < deadline) {
    const status = readStatus(dataDir, pid);
    if (status) return status;
    if ((exited && exited() !== null) || !alive(pid)) {
      const why = tail(startLog) || tail(join(dataDir, LOG_FILE), 5);
      throw new CliError(`Remote Server stopped while starting.${why ? `\n${why}` : ""}`);
    }
    await pause(200);
  }
  throw new CliError(`Remote Server didn't finish starting in ${START_TIMEOUT_MS / 1000} seconds. See "remote-server logs".`);
}

/** Stops the server: asks first, then by force. Returns false when it wasn't running. */
export async function stopServer(paths: Paths, graceMs = STOP_GRACE_MS): Promise<{ stopped: boolean; forced: boolean; pid: number | null }> {
  const current = serverState(paths.dataDir);
  if (current.state === "stopped") {
    const other = foreignHolder(paths.dataDir);
    if (other) throw new CliError(`The server using ${paths.dataDir} runs on ${other}. Stop it there.`);
    return { stopped: false, forced: false, pid: null };
  }
  const pid = current.pid!;
  const stopFile = join(paths.dataDir, STOP_FILE);
  writeFileSync(stopFile, String(pid), { mode: 0o600 });
  const gone = async (ms: number) => {
    const until = Date.now() + ms;
    while (Date.now() < until) {
      if (!alive(pid)) return true;
      await pause(100);
    }
    return !alive(pid);
  };
  let forced = false;
  if (!(await gone(graceMs))) {
    forced = true;
    try {
      process.kill(pid, "SIGTERM");
    } catch {}
    if (!(await gone(5000))) {
      try {
        process.kill(pid, "SIGKILL");
      } catch {}
      if (!(await gone(5000))) throw new CliError(`Process ${pid} didn't stop. End it in Task Manager.`);
    }
  }
  rmSync(stopFile, { force: true });
  // A server ended by force can't tidy up after itself.
  try {
    const s = JSON.parse(readFileSync(join(paths.dataDir, STATUS_FILE), "utf8")) as { pid?: number };
    if (s.pid === pid) rmSync(join(paths.dataDir, STATUS_FILE), { force: true });
  } catch {}
  return { stopped: true, forced, pid };
}
