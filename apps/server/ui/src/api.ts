// The window's link to the remote-server CLI, through the app's Rust commands (apps/server/desktop/src/main.rs).
import { invoke } from "@tauri-apps/api/core";

export type Mode = "local" | "lan" | "proxy";
export type Settings = {
  schema: number; mode: Mode; port: number; publicUrl: string; lanAddress: string; trustProxy: boolean; discovery: boolean;
  startup: { atSignIn: boolean; minimized: boolean; keepRunningWhenClosed: boolean };
  backups: { daily: boolean; hour: number; keepDays: number };
};
export type Backup = { id: string; file: string; createdAt: string; kind: "manual" | "automatic" | "before-restore"; size: number };
export type Status = {
  name: string; state: "running" | "starting" | "stopped"; pid: number | null; startedAt: string | null; uptimeSeconds: number | null;
  mode: Mode; origin: string; listen: string | null; pin: string | null; connected: number; memoryBytes: number | null;
  systemMemoryBytes: number; cpuPercent: number | null; version: string; dataDir: string; database: { path: string; bytes: number };
  lastBackup: Backup | null; settingsError: string | null;
};
export type ConfigInfo = { settings: Settings; exists: boolean; error: string | null; file: string; addresses: string[]; primaryAddress: string | null };
export type Fix = { id: string; label: string; needsConfirmation: boolean; needsAdmin: boolean };
export type Check = { id: string; area: "server" | "network" | "data" | "security"; title: string; status: "pass" | "warn" | "fail" | "skip"; detail: string; fix?: Fix };
export type LogEntry = { at: string; level: "info" | "warn" | "error"; text: string };
export type DbInfo = { path: string; bytes: number; lastCheck?: { at: string; ok: boolean }; lastCompact?: { at: string; before: number; after: number } };

/** Runs `remote-server <args> --json`. Rejects with the CLI's own message. */
export const cli = <T>(...args: string[]) => invoke<T>("cli", { args });

export const api = {
  status: () => cli<Status>("status"),
  config: () => cli<ConfigInfo>("config", "get"),
  set: (pairs: [string, string | number | boolean][]) => cli<{ settings: Settings; restartNeeded: boolean }>("config", "set", ...pairs.flatMap(([k, v]) => [k, String(v)])),
  setup: (mode: Mode, publicUrl?: string) => cli<{ origin: string; pin: string | null }>("setup", "--mode", mode, "--start", ...(publicUrl ? ["--public-url", publicUrl] : [])),
  start: () => cli<{ status: { origin: string } }>("start"),
  stop: () => cli<{ stopped: boolean }>("stop"),
  restart: () => cli<{ status: { origin: string } }>("restart"),
  diagnose: () => cli<{ checks: Check[] }>("diagnose"),
  fix: (id: string) => cli<{ message: string }>("fix", id, "--yes"),
  exportDiagnostics: (file: string) => cli<{ file: string }>("diagnose", "export", file),
  logs: (count = 500) => cli<{ entries: LogEntry[] }>("logs", String(count)),
  backups: () => cli<{ backups: Backup[]; dir: string }>("backup", "list"),
  backup: () => cli<{ backup: Backup }>("backup", "create"),
  restore: (idOrFile: string) => cli<{ before: Backup | null; restarted: boolean }>("backup", "restore", idOrFile, "--yes"),
  exportBackup: (id: string, file: string) => cli<{ file: string }>("backup", "export", id, file),
  db: () => cli<DbInfo>("db"),
  dbCheck: () => cli<{ ok: boolean; at: string }>("db", "check"),
  dbCompact: () => cli<{ before: number; after: number; at: string }>("db", "compact"),
};

export const app = {
  reveal: (path: string) => invoke<void>("reveal_path", { path }),
  openFolder: (path: string) => invoke<void>("open_folder", { path }),
  openFile: (path: string) => invoke<"opened" | "open-with">("open_path", { path }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  openConsole: () => invoke<void>("open_console"),
  chooseBackupFile: () => invoke<string | null>("choose_backup_file"),
  chooseSavePath: (name: string, kind: string) => invoke<string | null>("choose_save_path", { name, kind }),
  saveText: (path: string, text: string) => invoke<void>("save_text", { path, text }),
  setKeepRunning: (on: boolean) => invoke<void>("set_keep_running", { on }),
};
