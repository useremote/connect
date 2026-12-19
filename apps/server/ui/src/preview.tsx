// A browser-only build of the window (`npm run preview -w apps/server/ui`) for visual checks. Every CLI answer here
// is MOCKED: fixed sample data shaped like the real `remote-server --json` output. It is never part of the app.
// Open preview/index.html#<page>?setup to see the first-run page.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";

const now = Date.now();
const iso = (msAgo: number) => new Date(now - msAgo).toISOString();
const first = location.search.includes("setup");
const settings = {
  schema: 1, mode: "lan", port: 5173, publicUrl: "", lanAddress: "192.168.1.20", trustProxy: false, discovery: true,
  startup: { atSignIn: true, minimized: true, keepRunningWhenClosed: true }, backups: { daily: true, hour: 3, keepDays: 14 },
};
const backups = [
  { id: "remote-20261218-030012-automatic", file: "", createdAt: iso(7 * 3600e3), kind: "automatic", size: 2_412_000 },
  { id: "remote-20261217-030009-automatic", file: "", createdAt: iso(31 * 3600e3), kind: "automatic", size: 2_398_000 },
  { id: "remote-20261216-141530-manual", file: "", createdAt: iso(48 * 3600e3), kind: "manual", size: 2_380_000 },
];
const checks = [
  { id: "settings", area: "server", title: "Settings file", status: "pass", detail: "server.json is valid" },
  { id: "process", area: "server", title: "Server process", status: "pass", detail: "Process 8124, running since 9:12 AM" },
  { id: "lock", area: "server", title: "Data folder lock", status: "pass", detail: "Held by the running server" },
  { id: "disk", area: "server", title: "Disk space", status: "pass", detail: "182.4 GB free" },
  { id: "port", area: "network", title: "Port 5173", status: "pass", detail: "Remote Server is listening on 192.168.1.20:5173" },
  { id: "origin", area: "network", title: "Dashboard address", status: "pass", detail: "https://192.168.1.20:5173" },
  { id: "firewall", area: "network", title: "Windows Firewall", status: "warn", detail: "Other computers may be blocked from port 5173",
    fix: { id: "allow-firewall", label: "Allow", needsConfirmation: true, needsAdmin: true } },
  { id: "public-url", area: "network", title: "Public address", status: "skip", detail: "Not used" },
  { id: "certificate", area: "security", title: "HTTPS certificate", status: "pass", detail: "Valid until 12/17/2028, self-signed, pinned by paired hosts" },
  { id: "data-folder", area: "data", title: "Data folder", status: "pass", detail: "C:\\Users\\you\\AppData\\Local\\Remote\\dashboard" },
  { id: "auth-file", area: "data", title: "Account data", status: "pass", detail: "auth.json, data schema 4 of 4" },
  { id: "database", area: "data", title: "Database", status: "pass", detail: "1.2 MB, no problems found" },
  { id: "backups", area: "data", title: "Backups", status: "pass", detail: "Last backup today at 3:00 AM" },
  { id: "owner", area: "security", title: "Owner account", status: "pass", detail: "Created" },
];
const logs = [
  ["info", "Remote 0.1.0 (Development) on https://192.168.1.20:5173 (listening on 192.168.1.20 and 127.0.0.1 port 5173, lan mode)"],
  ["info", "Certificate pin _2GbcZKenzrO41npT6fg0QiwldgNvZx_4-hK4sqIi_o, valid until 2028-12-17."],
  ["info", "LAN discovery is on: answering Remote Host on UDP port 47652 with https://192.168.1.20:5173."],
  ["warn", "Update check failed: no release signing key is configured"],
  ["info", "Automatic backup remote-20261218-030012-automatic created."],
].map(([level, text], i) => ({ at: iso((40 - i * 8) * 60e3), level, text }));

const pendingOwner = location.search.includes("owner-pending");
const answers: Record<string, unknown> = {
  status: {
    name: "LIVING-ROOM-PC", state: "running", pid: 8124, startedAt: iso(2 * 86400e3 + 14 * 3600e3), uptimeSeconds: 2 * 86400 + 14 * 3600 + 7 * 60,
    mode: "lan", origin: "https://192.168.1.20:5173", listen: "192.168.1.20:5173, 127.0.0.1:5173", pin: "_2GbcZKenzrO41npT6fg0QiwldgNvZx_4-hK4sqIi_o", connected: 3,
    stoppedUnexpectedly: false, lastCrash: null, cpuPercent: 0.5, memoryPercent: 0.6, diskPercent: 58, version: "0.1.0",
    dataDir: "C:\\Users\\you\\AppData\\Local\\Remote\\dashboard", database: { path: "C:\\Users\\you\\AppData\\Local\\Remote\\dashboard\\auth.json.activity.sqlite", bytes: 1_245_184 },
    lastBackup: backups[0], settingsError: null,
    // ?owner-pending: no Owner yet, so the app shows the setup code.
    setupCode: pendingOwner ? "7K2M-QX4T-9RHV-B3NP-W8CJ-5FZD-YA6G-1EKS" : null,
    setupUrl: pendingOwner ? "https://192.168.1.20:5173/#setup=7K2M-QX4T-9RHV-B3NP-W8CJ-5FZD-YA6G-1EKS" : null,
  },
  "config get": { settings, exists: !first, error: null, file: "server.json", addresses: ["192.168.1.20"], primaryAddress: "192.168.1.20" },
  diagnose: { checks },
  logs: { entries: logs },
  "backup list": { backups, dir: "backups" },
  db: { path: "C:\\Users\\you\\AppData\\Local\\Remote\\dashboard\\auth.json.activity.sqlite", bytes: 1_245_184,
    lastCheck: { at: iso(41 * 60e3), ok: true }, lastCompact: { at: iso(6 * 86400e3), before: 1_512_000, after: 1_245_184 } },
  setup: { origin: "http://localhost:5173", pin: null, setupCode: null, setupUrl: null },
};

mockWindows("main");
mockIPC(async (cmd, payload) => {
  if (cmd === "cli") {
    const args = (payload as { args: string[] }).args;
    await new Promise((r) => setTimeout(r, 150));
    const key = [args.join(" "), `${args[0]} ${args[1] ?? ""}`.trim(), args[0]!].find((k) => k in answers);
    return key ? answers[key] : { ok: true };
  }
  if (cmd === "plugin:window|is_maximized") return false;
  return null;
});

await import("./main");
