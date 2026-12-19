// Remote Server's window. It manages the server process, how it is reached, its database, backups and logs. People,
// devices and sessions belong to the owner dashboard, which this window opens. Every action runs the remote-server CLI
// (api.ts); the layout follows Remote Host's window (apps/desktop/ui) with the same Kumo components.
import { render } from "preact";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { CSPProvider } from "@cloudflare/kumo/primitives/csp-provider";
import { startListMotion } from "@remote/ui/list-motion";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { Meter } from "@cloudflare/kumo/components/meter";
import { Radio } from "@cloudflare/kumo/components/radio";
import { Switch } from "@cloudflare/kumo/components/switch";
import { Table } from "@cloudflare/kumo/components/table";
import { Text } from "@cloudflare/kumo/components/text";
import { Toasty, createKumoToastManager } from "@cloudflare/kumo/components/toast";
import { Tooltip, TooltipProvider } from "@cloudflare/kumo/components/tooltip";
import {
  ArrowClockwiseIcon, ArrowCounterClockwiseIcon, ArrowLeftIcon, ArrowSquareOutIcon, CaretRightIcon, CheckIcon, CopyIcon,
  DownloadSimpleIcon, FileArrowUpIcon, FolderOpenIcon, GearSixIcon, HardDrivesIcon, PlayIcon, StopCircleIcon,
  TerminalWindowIcon, WarningCircleIcon, WrenchIcon,
} from "@phosphor-icons/react";
import { api, app, type Backup, type Check, type ConfigInfo, type DbInfo, type LogEntry, type Mode, type Settings, type Status } from "./api";

const toasts = createKumoToastManager();
const tell = (title: string, description?: string) => toasts.add({ title, description, timeout: 4000 });
const fail = (title: string, e: unknown) => toasts.add({ title, description: e instanceof Error ? e.message : String(e), timeout: 8000 });
const windows = navigator.userAgent.includes("Windows");

// ---------- window chrome (same as the host app) ----------

function BrandMark() {
  return (
    <span className="inline-flex size-6 shrink-0 items-center justify-center rounded-md bg-kumo-brand text-white" aria-hidden>
      <HardDrivesIcon size={14} />
    </span>
  );
}

const glyph = { width: 12, height: 12, viewBox: "0 0 12 12", fill: "none", stroke: "currentColor", strokeWidth: 1, "aria-hidden": true } as const;
const MinimizeGlyph = () => <svg {...glyph}><path d="M1 6.5h10" /></svg>;
const MaximizeGlyph = () => <svg {...glyph}><rect x="1.5" y="1.5" width="9" height="9" rx="1" /></svg>;
const RestoreGlyph = () => (
  <svg {...glyph}>
    <path d="M3.5 3.5v-1a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-1" />
    <rect x="1.5" y="3.5" width="7" height="7" rx="1" />
  </svg>
);
const CloseGlyph = () => <svg {...glyph} strokeLinecap="round"><path d="M2 2l8 8M10 2l-8 8" /></svg>;

function WindowButton({ label, icon, danger, onClick }: { label: string; icon: ReactNode; danger?: boolean; onClick: () => void }) {
  const [hover, setHover] = useState(false);
  return (
    <Button variant={danger && hover ? "destructive" : "ghost"} shape="square" size="sm" aria-label={label} icon={icon} onClick={onClick}
      onPointerEnter={() => setHover(true)} onPointerLeave={() => setHover(false)} />
  );
}

function TitleBar({ badge, closeLabel }: { badge: ReactNode; closeLabel: string }) {
  const win = getCurrentWindow();
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    const sync = () => void win.isMaximized().then(setMaximized, () => {});
    sync();
    addEventListener("resize", sync);
    return () => removeEventListener("resize", sync);
  }, []);
  return (
    <header className="flex h-[58px] shrink-0 items-center gap-2.5 border-b border-kumo-line pr-3 pl-6" data-tauri-drag-region
      onPointerDown={(e) => { if (e.button === 0 && !(e.target as HTMLElement).closest("button")) void win.startDragging().catch(() => {}); }}>
      <BrandMark />
      <span className="text-base font-semibold text-kumo-default">{document.title}</span>
      <div className="flex-1 self-stretch" />
      {badge}
      <span aria-hidden className="mx-1.5 h-4 w-px bg-kumo-line" />
      <div className="flex items-center gap-1">
        <WindowButton label="Minimize" icon={<MinimizeGlyph />} onClick={() => void win.minimize()} />
        <WindowButton label={maximized ? "Restore" : "Maximize"} icon={maximized ? <RestoreGlyph /> : <MaximizeGlyph />} onClick={() => void win.toggleMaximize()} />
        <Tooltip content={closeLabel} render={<span className="inline-flex"><WindowButton label={closeLabel} danger icon={<CloseGlyph />} onClick={() => void win.close()} /></span>} />
      </div>
    </header>
  );
}

// ---------- layout pieces (same as the host app) ----------

function Section({ title, children, action }: { title: string; children: ReactNode; action?: ReactNode }) {
  return (
    <section className="grid grid-cols-1 gap-2">
      <div className="flex min-h-7 items-end justify-between gap-2">
        <Text as="h2" variant="heading">{title}</Text>
        {action}
      </div>
      <LayerCard data-motion-list="" className="p-0">{children}</LayerCard>
    </section>
  );
}

function Row({ children }: { children: ReactNode }) {
  return <div className="flex min-h-12 items-center gap-4 border-t border-kumo-hairline px-4 py-2.5 first:border-t-0">{children}</div>;
}

function Fact({ label, children, action }: { label: string; children: ReactNode; action?: ReactNode }) {
  return (
    <Row>
      <span className="w-36 shrink-0 text-sm text-kumo-subtle">{label}</span>
      <div className="flex min-w-0 flex-1 items-center gap-2 text-sm">{children}</div>
      {action}
    </Row>
  );
}

function SettingRow({ id, label, checked, disabled, onChange }: { id: string; label: string; checked: boolean; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <Row>
      <span id={`${id}-label`} className="min-w-0 flex-1 text-sm">{label}</span>
      <Switch aria-labelledby={`${id}-label`} checked={checked} disabled={disabled} onCheckedChange={onChange} />
    </Row>
  );
}

function ActionRow({ label, value, children }: { label: ReactNode; value?: ReactNode; children?: ReactNode }) {
  return (
    <Row>
      <span className="grid min-w-0 flex-1 gap-0.5 text-sm">
        <span>{label}</span>
        {value && <span role="status" className="truncate text-kumo-subtle">{value}</span>}
      </span>
      {children}
    </Row>
  );
}

function PageHeading({ title, meta, onBack, children }: { title: string; meta?: ReactNode; onBack?: () => void; children?: ReactNode }) {
  return (
    <div className="flex min-h-9 items-center gap-2">
      {onBack && <Button type="button" variant="ghost" shape="square" aria-label="Back" title="Back"
        className="-ml-2 text-kumo-subtle" icon={<ArrowLeftIcon />} onClick={onBack} />}
      <div className="flex min-w-0 flex-1 items-baseline gap-3">
        <Text as="h1" variant="heading" size="lg" DANGEROUS_className="min-w-0 truncate text-2xl leading-8">{title}</Text>
        {meta && <span className="truncate text-sm text-kumo-subtle tabular-nums">{meta}</span>}
      </div>
      {children}
    </div>
  );
}

function NavRow({ label, value, tone, onClick }: { label: string; value: string; tone?: "ok" | "warn"; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick}
      className="flex min-h-12 w-full cursor-pointer items-center gap-4 border-t border-kumo-hairline px-4 py-2.5 text-left first:border-t-0 hover:bg-kumo-tint focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-kumo-brand">
      <span className="w-36 shrink-0 text-sm text-kumo-default">{label}</span>
      <span className="flex min-w-0 flex-1 items-center gap-2 text-sm text-kumo-subtle">
        {tone && <span aria-hidden className={`size-1.5 shrink-0 rounded-full ${tone === "ok" ? "bg-kumo-success" : "bg-kumo-warning"}`} />}
        <span className="truncate">{value}</span>
      </span>
      <CaretRightIcon aria-hidden className="shrink-0 text-kumo-subtle" />
    </button>
  );
}

function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(timer);
  }, [copied]);
  return (
    <Tooltip content={copied ? "Copied" : "Copy"} render={
      <Button variant="ghost" size="sm" shape="square" aria-label={copied ? "Copied" : "Copy address"} icon={copied ? <CheckIcon className="text-kumo-success" /> : <CopyIcon />}
        onClick={() => navigator.clipboard.writeText(text).then(() => setCopied(true), () => {})} />} />
  );
}

function ConfirmDialog({ open, onOpenChange, title, description, confirm, variant = "primary", onConfirm, children }: {
  open: boolean; onOpenChange: (open: boolean) => void; title: string; description?: ReactNode; confirm: string;
  variant?: "primary" | "destructive"; onConfirm: () => void; children?: ReactNode;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="base" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">{title}</Dialog.Title>
          {description && <Dialog.Description className="text-sm text-kumo-subtle">{description}</Dialog.Description>}
        </div>
        {children}
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant={variant} onClick={onConfirm}>{confirm}</Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

const checkBadge: Record<Check["status"] | "running", { variant: "success" | "warning" | "error" | "neutral"; label: string }> = {
  pass: { variant: "success", label: "Passed" },
  warn: { variant: "warning", label: "Warning" },
  fail: { variant: "error", label: "Failed" },
  skip: { variant: "neutral", label: "Skipped" },
  running: { variant: "neutral", label: "Checking" },
};

function CheckRow({ check, running, children }: { check: Check; running: boolean; children?: ReactNode }) {
  const state = running ? "running" : check.status;
  return (
    <Row>
      <span className="grid min-w-0 flex-1 gap-0.5 text-sm">
        <span>{check.title}</span>
        <span className="truncate text-kumo-subtle tabular-nums" title={check.detail}>{running ? "Checking…" : check.detail}</span>
      </span>
      {children}
      <Badge appearance="dot" variant={checkBadge[state].variant}>{checkBadge[state].label}</Badge>
    </Row>
  );
}

// ---------- formatting ----------

const timeFormat = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const clockFormat = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false });

function day(iso: string) {
  const d = new Date(iso);
  const today = new Date(); today.setHours(0, 0, 0, 0);
  const that = new Date(d); that.setHours(0, 0, 0, 0);
  const diff = Math.round((that.getTime() - today.getTime()) / 86400000);
  const name = diff === 0 ? "Today" : diff === -1 ? "Yesterday" : d.toLocaleDateString(undefined, { weekday: "long", month: "short", day: "numeric" });
  return `${name} at ${timeFormat.format(d)}`;
}
const lowerFirst = (s: string) => (/^(Today|Yesterday)\b/.test(s) ? s.charAt(0).toLowerCase() + s.slice(1) : s);

function duration(seconds: number) {
  let s = Math.max(0, Math.floor(seconds));
  const d = Math.floor(s / 86400); s -= d * 86400;
  const h = Math.floor(s / 3600); s -= h * 3600;
  const m = Math.floor(s / 60); s -= m * 60;
  return d ? `${d}d ${h}h ${m}m` : h ? `${h}h ${m}m` : m ? `${m}m ${s}s` : `${s}s`;
}

const size = (n: number) => (n >= 1024 ** 3 ? `${(n / 1024 ** 3).toFixed(1)} GB` : n >= 1024 ** 2 ? `${(n / 1024 ** 2).toFixed(1)} MB` : `${Math.max(1, Math.ceil(n / 1024))} KB`);
const hourLabel = (h: number) => timeFormat.format(new Date(2000, 0, 1, h, 0));
const kindLabel: Record<Backup["kind"], string> = { manual: "Manual", automatic: "Automatic", "before-restore": "Before restore" };

const MODE_COPY: Record<Mode, { label: string; description: string; short: string }> = {
  local: { label: "This computer only", description: "Open the dashboard on this computer. Other computers can't reach it.", short: "This computer only" },
  lan: { label: "Computers on my home network", description: "Computers on the same network open it over a secure connection. Browsers warn once about its certificate.", short: "Your home network" },
  proxy: { label: "From anywhere, through my own address", description: "Use your own web address with Tailscale, Cloudflare Tunnel or a reverse proxy pointed at this computer.", short: "Your own address" },
};

// ---------- the app ----------

type Page = "overview" | "diagnostics" | "logs" | "database" | "settings" | "backups";
const PAGES: Page[] = ["overview", "diagnostics", "logs", "database", "settings", "backups"];
const pageFromHash = (): Page => (PAGES.includes(location.hash.slice(1) as Page) ? (location.hash.slice(1) as Page) : "overview");
type Power = "starting" | "stopping" | "restarting" | "restoring" | null;
const powerLabel = { starting: "Starting", stopping: "Stopping", restarting: "Restarting", restoring: "Restoring" } as const;

function App() {
  const [page, setPage] = useState<Page>(pageFromHash);
  useEffect(() => {
    const follow = () => setPage(pageFromHash());
    addEventListener("hashchange", follow);
    return () => removeEventListener("hashchange", follow);
  }, []);
  const moved = useRef(0);
  const go = (next: Page) => { moved.current++; location.hash = next; };
  const back = () => { if (moved.current > 0) { moved.current--; history.back(); } else location.hash = "overview"; };

  const [status, setStatus] = useState<Status | null>(null);
  const [config, setConfig] = useState<ConfigInfo | null>(null);
  const [loadError, setLoadError] = useState("");
  const [power, setPower] = useState<Power>(null);
  const [checks, setChecks] = useState<Check[] | null>(null);
  const [checkedAt, setCheckedAt] = useState<Date | null>(null);
  const [checking, setChecking] = useState(false);
  const [backups, setBackups] = useState<Backup[]>([]);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [restartNeeded, setRestartNeeded] = useState(false);
  const [dialog, setDialog] = useState<null | "stop">(null);

  const [gaveUp, setGaveUp] = useState(false);
  const refreshStatus = () => {
    void app.recovery().then((r) => setGaveUp(r.gaveUp), () => {});
    return api.status().then(setStatus, (e) => setLoadError(String(e instanceof Error ? e.message : e)));
  };
  const refreshConfig = () => api.config().then((c) => { setConfig(c); void app.setKeepRunning(c.settings.startup.keepRunningWhenClosed).catch(() => {}); }, (e) => setLoadError(String(e instanceof Error ? e.message : e)));
  const refreshBackups = () => api.backups().then((b) => setBackups(b.backups), () => {});
  const refreshLogs = () => api.logs(500).then((l) => setLogs(l.entries), () => {});
  const runChecks = async () => {
    setChecking(true);
    try {
      setChecks((await api.diagnose()).checks);
      setCheckedAt(new Date());
    } catch (e) {
      fail("Diagnostics didn't run", e);
    } finally {
      setChecking(false);
    }
  };

  useEffect(() => {
    void refreshStatus(); void refreshConfig(); void refreshBackups(); void refreshLogs(); void runChecks();
    const timer = setInterval(() => void refreshStatus(), 3000);
    return () => clearInterval(timer);
  }, []);
  useEffect(() => {
    if (page !== "logs") return;
    const timer = setInterval(() => void refreshLogs(), 3000);
    return () => clearInterval(timer);
  }, [page]);

  const running = status?.state === "running";
  const busy = power !== null || status?.state === "starting";

  const act = async (kind: Exclude<Power, null>, work: () => Promise<unknown>, done: string, failed: string) => {
    setPower(kind);
    try {
      await work();
      tell(done);
      if (kind !== "stopping") setRestartNeeded(false);
    } catch (e) {
      fail(failed, e);
    } finally {
      setPower(null);
      void refreshStatus(); void refreshLogs();
    }
  };
  const start = () => act("starting", api.start, "Server started", "The server didn't start");
  const stop = () => { setDialog(null); return act("stopping", api.stop, "Server stopped", "The server didn't stop"); };
  const restart = () => act("restarting", api.restart, "Server restarted", "The server didn't restart");

  if (loadError && !status) {
    return (
      <Shell badge={null} keep={false}>
        <main className="grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8">
          <PageHeading title="Remote Server" />
          <Banner variant="error" icon={<WarningCircleIcon />} title="The remote-server command didn't answer" description={loadError} />
        </main>
      </Shell>
    );
  }
  if (!status || !config) return <Shell badge={null} keep={false}><div className="flex-1" /></Shell>;

  const badge = <Badge appearance="dot" variant={running ? "success" : busy ? "warning" : "neutral"}>{power ? powerLabel[power] : running ? "Running" : status.state === "starting" ? "Starting" : "Stopped"}</Badge>;
  const keep = config.settings.startup.keepRunningWhenClosed;

  // First run: nothing chosen yet.
  if (!config.exists) {
    return (
      <Shell badge={badge} keep={keep}>
        <SetupPage config={config} onDone={() => { void refreshConfig(); void refreshStatus(); }} />
      </Shell>
    );
  }

  const problems = (checks ?? []).filter((c) => c.status === "warn" || c.status === "fail");
  const startStop = busy ? <Button loading disabled>{power ? powerLabel[power] : "Starting"}</Button>
    : running ? <Button variant="destructive" icon={<StopCircleIcon />} onClick={() => (status.connected ? setDialog("stop") : void stop())}>Stop</Button>
    : <Button variant="primary" icon={<PlayIcon />} onClick={() => void start()}>Start</Button>;
  const restartBanner = restartNeeded && running && (
    <Banner variant="alert" icon={<WarningCircleIcon />} title="Restart the server to use the new network settings"
      action={<Banner.Action variant="secondary" icon={<ArrowClockwiseIcon />} onClick={() => void restart()}>Apply now</Banner.Action>} />
  );
  const settingsBanner = status.settingsError && (
    <Banner variant="error" icon={<WarningCircleIcon />} title="The settings file has a problem" description={status.settingsError}
      action={<Banner.Action variant="secondary" onClick={() => go("diagnostics")}>Open diagnostics</Banner.Action>} />
  );
  const meter = (value: number | null, stopped = "Not running") => ({ value: value ?? 0, customValue: value === null ? stopped : `${value}%` });

  const overview = (
    <>
      <PageHeading title={status.name}>
        {startStop}
        <Button shape="square" aria-label="Settings" title="Settings" icon={<GearSixIcon />} onClick={() => go("settings")} />
      </PageHeading>
      {settingsBanner}
      {restartBanner}
      {status.stoppedUnexpectedly && (
        <Banner variant="error" icon={<WarningCircleIcon />}
          title={gaveUp ? "The server keeps stopping, so Remote Server stopped restarting it" : "The server stopped unexpectedly"}
          description={gaveUp ? "It stopped three times in ten minutes. Check the logs and Diagnostics, then start it again."
            : "Remote Server starts it again when it stops like this while the app runs, up to three times in ten minutes. The logs say why."}
          action={<Banner.Action variant="secondary" onClick={() => go("logs")}>Open logs</Banner.Action>} />
      )}
      <Section title="Dashboard">
        <Row>
          <span className="flex min-w-0 flex-1 items-center gap-1">
            <span className="min-w-0 truncate text-sm text-kumo-default tabular-nums">{status.origin || "No address"}</span>
            {status.origin && <CopyButton text={status.origin} />}
          </span>
          <Button icon={<ArrowSquareOutIcon />} disabled={!running} title={running ? undefined : "Start the server first"}
            onClick={() => void app.openUrl(status.setupUrl ?? status.origin).catch((e) => fail("The dashboard didn't open", e))}>Open dashboard</Button>
        </Row>
        {status.setupCode && <SetupCodeFact code={status.setupCode} />}
        <Fact label="Reached from" action={<Button size="sm" onClick={() => go("settings")}>Change</Button>}>
          <span>{MODE_COPY[status.mode].short}</span>
        </Fact>
        <Fact label="Uptime"><span className={`tabular-nums ${running ? "" : "text-kumo-subtle"}`}>{running && status.uptimeSeconds !== null ? duration(status.uptimeSeconds) : "Stopped"}</span></Fact>
        <Fact label="Connected computers"><span className={`tabular-nums ${running ? "" : "text-kumo-subtle"}`}>{running ? status.connected : 0}</span></Fact>
      </Section>
      <Section title="Resources">
        <Row>
          <div className="grid flex-1 grid-cols-3 gap-6 py-1">
            <Meter label="CPU" {...meter(running ? status.cpuPercent : null)} />
            <Meter label="Memory" {...meter(running ? status.memoryPercent : null)} />
            <Meter label="Disk" {...meter(status.diskPercent, "Unknown")} />
          </div>
        </Row>
      </Section>
      <Section title="Maintenance">
        <NavRow label="Diagnostics" value={checks === null ? "Checking…" : problems.length ? `${problems.length} ${problems.length === 1 ? "issue" : "issues"}` : "All checks passed"}
          tone={checks === null ? undefined : problems.length ? "warn" : "ok"} onClick={() => go("diagnostics")} />
        <NavRow label="Database" value={status.database.bytes ? size(status.database.bytes) : "Not created yet"} onClick={() => go("database")} />
        <NavRow label="Logs" value={logs.at(-1)?.text.split("\n")[0] ?? "No entries"} onClick={() => go("logs")} />
        <NavRow label="Backups" value={backups[0] ? `Last backup ${lowerFirst(day(backups[0].createdAt))}` : "No backups yet"} onClick={() => go("backups")} />
      </Section>
    </>
  );

  return (
    <Shell badge={badge} keep={keep}>
      {page === "settings" ? (
        <SettingsPage onBack={back} config={config} status={status} banner={restartBanner}
          onSaved={(restart) => { void refreshConfig(); void refreshStatus(); if (restart) setRestartNeeded(true); }} />
      ) : (
        <main key={page} className="grid min-h-0 flex-1 grid-cols-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8">
          {page === "overview" ? overview
            : page === "diagnostics" ? <DiagnosticsPage onBack={back} go={go} checks={checks} checkedAt={checkedAt} checking={checking} onRun={runChecks} onChanged={() => { void refreshStatus(); void refreshBackups(); }} />
            : page === "logs" ? <LogsPage onBack={back} logs={logs} />
            : page === "database" ? <DatabasePage onBack={back} go={go} />
            : <BackupsPage onBack={back} backups={backups} settings={config.settings} running={running} busy={busy}
                onChanged={() => { void refreshBackups(); void refreshConfig(); void refreshStatus(); }} setPower={setPower} />}
        </main>
      )}
      <ConfirmDialog open={dialog === "stop"} onOpenChange={(o) => setDialog(o ? "stop" : null)} title="Stop the server?" variant="destructive" confirm="Stop"
        description={`${status.connected === 1 ? "1 computer disconnects" : `${status.connected} computers disconnect`} and the dashboard goes offline until you start the server again.`}
        onConfirm={() => void stop()} />
    </Shell>
  );
}

function Shell({ badge, keep, children }: { badge: ReactNode; keep: boolean; children: ReactNode }) {
  return (
    <div className="flex h-full flex-col overflow-hidden bg-kumo-canvas">
      <TitleBar badge={badge} closeLabel={keep ? "Close to the notification area" : "Close"} />
      <div className="flex min-h-0 flex-1 flex-col">{children}</div>
    </div>
  );
}

// ---------- first run ----------

function ModeChoice({ value, onChange }: { value: Mode; onChange: (m: Mode) => void }) {
  return (
    <Radio<Mode> legend="How should the dashboard be reached?" appearance="card" value={value} onValueChange={onChange}>
      {(Object.keys(MODE_COPY) as Mode[]).map((m) => <Radio.Item key={m} value={m} label={MODE_COPY[m].label} description={MODE_COPY[m].description} />)}
    </Radio>
  );
}

function urlError(v: string) {
  try {
    const u = new URL(v.trim());
    return u.protocol === "https:" && (u.pathname === "/" || !u.pathname) && !u.search ? "" : "Enter only the address, starting with https://.";
  } catch {
    return "Enter the address, such as https://remote.example.com.";
  }
}

/** The one-time code for creating the Owner. Open dashboard passes it along; this is for typing it on another computer. */
function SetupCodeFact({ code }: { code: string }) {
  return (
    <Fact label="Setup code" action={<CopyButton text={code} />}>
      <span className="font-mono text-sm tabular-nums" title="Open dashboard fills this in for you. On another computer, enter it when the dashboard asks.">{code}</span>
    </Fact>
  );
}

function SetupPage({ config, onDone }: { config: ConfigInfo; onDone: () => void }) {
  // This computer only unless the person picks otherwise: nothing is reachable from the network before they choose it.
  const [mode, setMode] = useState<Mode>("local");
  const [url, setUrl] = useState("");
  const [error, setError] = useState("");
  const [working, setWorking] = useState(false);
  const [result, setResult] = useState<{ origin: string; setupCode: string | null; setupUrl: string | null } | null>(null);
  const noNetwork = mode === "lan" && !config.primaryAddress;
  const go = async () => {
    if (mode === "proxy") {
      const e = urlError(url);
      setError(e);
      if (e) return;
    }
    setWorking(true);
    try {
      setResult(await api.setup(mode, mode === "proxy" ? url.trim() : undefined));
    } catch (e) {
      fail("Remote Server didn't start", e);
    } finally {
      setWorking(false);
    }
  };
  return (
    <main className="settings-width grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8">
      <PageHeading title="Set up Remote Server" />
      {result ? (
        <Section title="Remote Server is running">
          <Row>
            <span className="flex min-w-0 flex-1 items-center gap-1">
              <span className="min-w-0 truncate text-sm tabular-nums">{result.origin}</span>
              <CopyButton text={result.origin} />
            </span>
            <Button variant="primary" icon={<ArrowSquareOutIcon />} onClick={() => void app.openUrl(result.setupUrl ?? result.origin).catch((e) => fail("The dashboard didn't open", e))}>Open dashboard</Button>
          </Row>
          {result.setupCode && <SetupCodeFact code={result.setupCode} />}
          <ActionRow label="Create the owner account in the dashboard, then add your computers there.">
            <Button onClick={onDone}>Done</Button>
          </ActionRow>
        </Section>
      ) : (
        <>
          <LayerCard className="grid gap-4 p-4">
            <ModeChoice value={mode} onChange={(m) => { setMode(m); setError(""); }} />
            {mode === "proxy" && (
              <Input label="Your address" placeholder="https://remote.example.com" value={url} error={error ? { message: error, match: true } : undefined}
                onChange={(e) => { setUrl(e.currentTarget.value); setError(""); }} />
            )}
          </LayerCard>
          {noNetwork && <Banner variant="alert" icon={<WarningCircleIcon />} title="This computer isn't connected to a network" />}
          <div className="flex justify-end">
            <Button variant="primary" icon={<PlayIcon />} loading={working} disabled={noNetwork} onClick={() => void go()}>Start Remote Server</Button>
          </div>
        </>
      )}
    </main>
  );
}

// ---------- diagnostics ----------

const AREAS: { area: Check["area"]; title: string }[] = [
  { area: "server", title: "Server" }, { area: "network", title: "Network" }, { area: "data", title: "Data" }, { area: "security", title: "Security" },
];

function DiagnosticsPage({ onBack, go, checks, checkedAt, checking, onRun, onChanged }: {
  onBack: () => void; go: (p: Page) => void; checks: Check[] | null; checkedAt: Date | null; checking: boolean; onRun: () => Promise<void>; onChanged: () => void;
}) {
  const [fixing, setFixing] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<Check[] | null>(null);
  const fixable = (checks ?? []).filter((c) => c.fix && (c.status === "warn" || c.status === "fail"));
  const runFixes = async (list: Check[]) => {
    setConfirm(null);
    for (const c of list) {
      setFixing(c.fix!.id);
      try {
        const r = await api.fix(c.fix!.id);
        tell(c.title, r.message);
      } catch (e) {
        fail(`${c.title} wasn't fixed`, e);
      }
    }
    setFixing(null);
    onChanged();
    await onRun();
  };
  const ask = (list: Check[]) => (list.some((c) => c.fix!.needsConfirmation || c.fix!.needsAdmin) ? setConfirm(list) : void runFixes(list));
  const exportReport = async () => {
    try {
      if (!(await app.exportDiagnostics())) return;
      tell("Diagnostics exported", "Passwords, keys and sessions are left out.");
    } catch (e) {
      fail("Diagnostics weren't exported", e);
    }
  };
  return (
    <>
      <PageHeading title="Diagnostics" meta={checkedAt ? `Last run at ${timeFormat.format(checkedAt)}` : undefined} onBack={onBack}>
        <Button icon={<DownloadSimpleIcon />} onClick={() => void exportReport()}>Export</Button>
        <Button icon={<WrenchIcon />} disabled={!fixable.length || checking || !!fixing} loading={!!fixing} onClick={() => ask(fixable)}>Fix issues</Button>
        <Button variant="primary" icon={<ArrowClockwiseIcon />} loading={checking} onClick={() => void onRun()}>Run tests</Button>
      </PageHeading>
      {AREAS.map(({ area, title }) => {
        const list = (checks ?? []).filter((c) => c.area === area);
        if (checks && !list.length) return null;
        return (
          <Section key={area} title={title} action={area === "server" ? <Button variant="ghost" size="sm" onClick={() => go("logs")}>View logs</Button> : undefined}>
            {checks === null ? <Row><span className="text-sm text-kumo-subtle">Checking…</span></Row> : list.map((c) => (
              <CheckRow key={c.id} check={c} running={checking || fixing === c.fix?.id}>
                {c.id === "database" && <Button size="sm" onClick={() => go("database")}>Manage</Button>}
                {c.fix && (c.status === "warn" || c.status === "fail") && (
                  <Button size="sm" icon={<WrenchIcon />} disabled={checking || !!fixing} onClick={() => ask([c])}>{c.fix.label}</Button>
                )}
              </CheckRow>
            ))}
          </Section>
        );
      })}
      <ConfirmDialog open={!!confirm} onOpenChange={(o) => !o && setConfirm(null)} title={confirm?.length === 1 ? `${confirm[0]!.fix!.label}?` : "Fix these issues?"}
        confirm="Fix" onConfirm={() => confirm && void runFixes(confirm)}
        description={confirm?.some((c) => c.fix!.needsAdmin) ? "Windows asks for administrator approval to change the firewall." : undefined}>
        <ul className="m-0 grid list-none gap-1 p-0 text-sm">
          {confirm?.map((c) => <li key={c.id}>{`${c.title}: ${c.fix!.label}`}</li>)}
        </ul>
      </ConfirmDialog>
    </>
  );
}

// ---------- logs ----------

const levelLabel = { info: "Info", warn: "Warning", error: "Error" } as const;
const levelClass = { info: "text-kumo-subtle", warn: "text-kumo-warning", error: "text-kumo-danger" } as const;

function LogsPage({ onBack, logs }: { onBack: () => void; logs: LogEntry[] }) {
  const [query, setQuery] = useState("");
  const [level, setLevel] = useState<"all" | "warn" | "error">("all");
  const shown = useMemo(() => [...logs].reverse().filter((l) => (level === "all" || l.level === level) && l.text.toLowerCase().includes(query.toLowerCase())), [logs, level, query]);
  const exportLogs = async () => {
    try {
      if (!(await app.saveLogs(logs.map((l) => `${l.at} ${l.level.toUpperCase()} ${l.text}`).join("\n") + "\n"))) return;
      tell("Logs exported");
    } catch (e) {
      fail("Logs weren't exported", e);
    }
  };
  return (
    <>
      <PageHeading title="Logs" onBack={onBack}>
        <Button icon={<DownloadSimpleIcon />} onClick={() => void exportLogs()}>Export</Button>
        <Button icon={<TerminalWindowIcon />} onClick={() => void app.openConsole().catch((e) => fail("The console didn't open", e))}>Follow in console</Button>
      </PageHeading>
      <div className="flex flex-wrap items-center gap-2">
        <div className="min-w-48 flex-1"><Input aria-label="Search logs" placeholder="Search logs" value={query} onChange={(e) => setQuery(e.currentTarget.value)} /></div>
        <Radio<"all" | "warn" | "error"> aria-label="Level" appearance="segmented" orientation="horizontal" value={level} onValueChange={setLevel}>
          <Radio.Item value="all" label="All" />
          <Radio.Item value="warn" label="Warnings" />
          <Radio.Item value="error" label="Errors" />
        </Radio>
      </div>
      <LayerCard className="overflow-hidden p-0">
        {shown.length ? (
          <Table layout="fixed">
            <Table.Header>
              <Table.Row>
                <Table.Head className="w-24">Time</Table.Head>
                <Table.Head className="w-24">Level</Table.Head>
                <Table.Head>Message</Table.Head>
              </Table.Row>
            </Table.Header>
            <Table.Body>
              {shown.slice(0, 500).map((l, i) => (
                <Table.Row key={`${l.at}-${i}`}>
                  <Table.Cell className="tabular-nums text-kumo-subtle">{l.at ? clockFormat.format(new Date(l.at)) : ""}</Table.Cell>
                  <Table.Cell className={levelClass[l.level]}>{levelLabel[l.level]}</Table.Cell>
                  <Table.Cell className="truncate" title={l.text}>{l.text.split("\n")[0]}</Table.Cell>
                </Table.Row>
              ))}
            </Table.Body>
          </Table>
        ) : <p className="m-0 px-4 py-8 text-center text-sm text-kumo-subtle">{logs.length ? "No entries match." : "No entries yet."}</p>}
      </LayerCard>
    </>
  );
}

// ---------- database ----------

function DatabasePage({ onBack, go }: { onBack: () => void; go: (p: Page) => void }) {
  const [db, setDb] = useState<DbInfo | null>(null);
  const [missing, setMissing] = useState("");
  const [busy, setBusy] = useState<null | "check" | "compact">(null);
  const load = () => api.db().then(setDb, (e) => setMissing(e instanceof Error ? e.message : String(e)));
  useEffect(() => { void load(); }, []);
  const run = async (kind: "check" | "compact") => {
    setBusy(kind);
    try {
      if (kind === "check") { await api.dbCheck(); tell("No problems found"); }
      else { const r = await api.dbCompact(); tell("Database compacted", `${size(r.before)} to ${size(r.after)}`); }
    } catch (e) {
      fail(kind === "check" ? "The check found a problem" : "The database wasn't compacted", e);
    } finally {
      setBusy(null);
      void load();
    }
  };
  const open = async () => {
    if (!db) return;
    try {
      const how = await app.openDatabase();
      if (how === "open-with") tell("Choose an app", "No app opens .sqlite files yet. Pick one, such as DB Browser for SQLite.");
    } catch (e) {
      fail("The file didn't open", e);
    }
  };
  return (
    <>
      <PageHeading title="Database" onBack={onBack} />
      {missing && !db ? <Banner variant="default" title="No database yet" description={missing} /> : (
        <Section title="File" action={<Button variant="ghost" size="sm" onClick={() => go("backups")}>Backups</Button>}>
          <Fact label="Size"><span className="tabular-nums">{db ? size(db.bytes) : ""}</span></Fact>
          <Fact label="Location" action={
            <span className="flex gap-2">
              <Button size="sm" icon={<FolderOpenIcon />} disabled={!db} onClick={() => db && void app.showDatabase().catch((e) => fail("The folder didn't open", e))}>Show in folder</Button>
              <Button size="sm" icon={<ArrowSquareOutIcon />} disabled={!db} onClick={() => void open()}>Open file</Button>
            </span>}>
            <span className="truncate" title={db?.path}>{db?.path}</span>
          </Fact>
          <ActionRow label="Integrity" value={busy === "check" ? "Checking…" : db?.lastCheck ? `${db.lastCheck.ok ? "No problems found" : "Problems found"} ${lowerFirst(day(db.lastCheck.at))}` : "Not checked yet"}>
            <Button loading={busy === "check"} disabled={!!busy || !db} onClick={() => void run("check")}>Check now</Button>
          </ActionRow>
          <ActionRow label="Compact" value={busy === "compact" ? "Compacting…" : db?.lastCompact ? `Last compacted ${lowerFirst(day(db.lastCompact.at))}, ${size(db.lastCompact.before)} to ${size(db.lastCompact.after)}` : "Never compacted"}>
            <Button loading={busy === "compact"} disabled={!!busy || !db} onClick={() => void run("compact")}>Compact</Button>
          </ActionRow>
        </Section>
      )}
    </>
  );
}

// ---------- backups ----------

function BackupsPage({ onBack, backups, settings, running, busy, onChanged, setPower }: {
  onBack: () => void; backups: Backup[]; settings: Settings; running: boolean; busy: boolean; onChanged: () => void; setPower: (p: Power) => void;
}) {
  const [creating, setCreating] = useState(false);
  // source: a backup id, or null for a file the person picks after confirming.
  const [restoring, setRestoring] = useState<{ label: string; source: string | null } | null>(null);
  const preset = [7, 14, 30].includes(settings.backups.keepDays) ? String(settings.backups.keepDays) : "custom";
  const [keep, setKeep] = useState(preset);
  const [custom, setCustom] = useState(String(settings.backups.keepDays));
  const [customError, setCustomError] = useState("");
  useEffect(() => { setKeep(preset); setCustom(String(settings.backups.keepDays)); }, [settings.backups.keepDays]);
  const save = async (pairs: [string, string | number | boolean][], message: string) => {
    try {
      await api.set(pairs);
      tell(message);
    } catch (e) {
      fail("The schedule wasn't saved", e);
    }
    onChanged();
  };
  const create = async () => {
    setCreating(true);
    try {
      const r = await api.backup();
      tell("Backup created", `${size(r.backup.size)}. It holds passwords and keys, so keep copies private.`);
    } catch (e) {
      fail("The backup wasn't created", e);
    } finally {
      setCreating(false);
      onChanged();
    }
  };
  const restore = async () => {
    if (!restoring) return;
    const { source, label } = restoring;
    setRestoring(null);
    setPower("restoring");
    try {
      const r = source ? await api.restore(source) : await app.restoreFromFile();
      if (!r) return;
      tell(`Restored ${label}`, r.before ? "The data from before is saved as a Before restore backup." : undefined);
    } catch (e) {
      fail("The backup wasn't restored", e);
    } finally {
      setPower(null);
      onChanged();
    }
  };
  const exportOne = async (b: Backup) => {
    try {
      if (!(await app.exportBackup(b.id))) return;
      tell("Backup exported", "It holds passwords and keys, so keep it private.");
    } catch (e) {
      fail("The backup wasn't exported", e);
    }
  };
  const fromFile = () => setRestoring({ source: null, label: "the backup file you choose next" });
  return (
    <>
      <PageHeading title="Backups" onBack={onBack}>
        <Button icon={<FileArrowUpIcon />} disabled={busy} onClick={fromFile}>Restore from file</Button>
        <Button variant="primary" icon={<DownloadSimpleIcon />} loading={creating} onClick={() => void create()}>Create backup</Button>
      </PageHeading>
      <Section title="Schedule">
        <SettingRow id="daily" label={`Back up every day at ${hourLabel(settings.backups.hour)}`} checked={settings.backups.daily}
          onChange={(on) => void save([["backups.daily", on]], on ? "Daily backups on" : "Daily backups off")} />
        <Row>
          <span id="keep-label" className="min-w-0 flex-1 text-sm">Keep automatic backups for</span>
          <Radio<string> aria-labelledby="keep-label" appearance="segmented" orientation="horizontal" value={keep}
            onValueChange={(v) => { setKeep(v); if (v !== "custom") void save([["backups.keepDays", v]], `Automatic backups are kept for ${v} days`); }}>
            <Radio.Item value="7" label="7 days" />
            <Radio.Item value="14" label="14 days" />
            <Radio.Item value="30" label="30 days" />
            <Radio.Item value="custom" label="Custom" />
          </Radio>
        </Row>
        {keep === "custom" && (
          <Row key="keep-custom">
            <span id="keep-custom-label" className="min-w-0 flex-1 text-sm">Days to keep</span>
            <div className="w-28 [&_input]:w-full">
              <Input aria-labelledby="keep-custom-label" inputMode="numeric" value={custom} error={customError ? { message: customError, match: true } : undefined}
                onChange={(e) => { setCustom(e.currentTarget.value); setCustomError(""); }}
                onBlur={() => {
                  const n = Number(custom);
                  if (!Number.isInteger(n) || n < 1 || n > 365) return setCustomError("Enter 1 to 365 days.");
                  if (n !== settings.backups.keepDays) void save([["backups.keepDays", n]], `Automatic backups are kept for ${n} days`);
                }} />
            </div>
          </Row>
        )}
      </Section>
      <Section title="Saved backups" action={<Button variant="ghost" size="sm" icon={<FolderOpenIcon />} onClick={() => void app.openBackupsFolder().catch((e) => fail("The folder didn't open", e))}>Open folder</Button>}>
        {backups.length ? backups.map((b) => (
          <Row key={b.id}>
            <span className="grid min-w-0 flex-1 gap-0.5 text-sm">
              <span>{day(b.createdAt)}</span>
              <span className="text-kumo-subtle tabular-nums">{`${kindLabel[b.kind]}, ${size(b.size)}`}</span>
            </span>
            <Button icon={<DownloadSimpleIcon />} onClick={() => void exportOne(b)}>Export</Button>
            <Button icon={<ArrowCounterClockwiseIcon />} disabled={busy} onClick={() => setRestoring({ source: b.id, label: `the backup from ${lowerFirst(day(b.createdAt))}` })}>Restore</Button>
          </Row>
        )) : <Row><span className="text-sm text-kumo-subtle">No backups yet</span></Row>}
      </Section>
      <ConfirmDialog open={!!restoring} onOpenChange={(o) => !o && setRestoring(null)} title="Restore this backup?" variant="destructive" confirm="Restore"
        description={restoring ? `The server's data is replaced with ${restoring.label}. The current data is backed up first, so you can undo this.${running ? " The server stops and starts again, and computers reconnect." : ""}` : undefined}
        onConfirm={() => void restore()} />
    </>
  );
}

// ---------- settings ----------

type Draft = { mode: Mode; port: string; publicUrl: string; lanAddress: string; discovery: boolean; atSignIn: boolean; minimized: boolean; keep: boolean };
const draftOf = (s: Settings): Draft => ({ mode: s.mode, port: String(s.port), publicUrl: s.publicUrl, lanAddress: s.lanAddress, discovery: s.discovery,
  atSignIn: s.startup.atSignIn, minimized: s.startup.minimized, keep: s.startup.keepRunningWhenClosed });

function SettingsPage({ onBack, config, status, banner, onSaved }: { onBack: () => void; config: ConfigInfo; status: Status; banner: ReactNode; onSaved: (restartNeeded: boolean) => void }) {
  const saved = draftOf(config.settings);
  const [d, setD] = useState<Draft>(saved);
  const [errors, setErrors] = useState<{ port?: string; publicUrl?: string }>({});
  const [saving, setSaving] = useState(false);
  useEffect(() => { setD(draftOf(config.settings)); }, [config]);
  const dirty = JSON.stringify(d) !== JSON.stringify(saved);
  const edit = (patch: Partial<Draft>) => { setD((x) => ({ ...x, ...patch })); setErrors({}); };
  const save = async () => {
    const e: typeof errors = {};
    const port = Number(d.port);
    if (!Number.isInteger(port) || port < 1 || port > 65535) e.port = "Enter a port from 1 to 65535.";
    if (d.mode === "proxy" && urlError(d.publicUrl)) e.publicUrl = urlError(d.publicUrl);
    setErrors(e);
    if (Object.keys(e).length) return;
    // Order matters: a mode switch resets the address, discovery and proxy trust, so later pairs override it.
    const pairs: [string, string | number | boolean][] = [];
    if (d.mode === "proxy") pairs.push(["publicUrl", d.publicUrl.trim()]);
    if (d.mode !== saved.mode) pairs.push(["mode", d.mode]);
    if (d.mode === "lan" && d.lanAddress && (d.mode !== saved.mode || d.lanAddress !== saved.lanAddress)) pairs.push(["lanAddress", d.lanAddress]);
    pairs.push(["port", port]);
    if (d.mode === "lan") pairs.push(["discovery", d.discovery]);
    pairs.push(["startup.atSignIn", d.atSignIn], ["startup.minimized", d.minimized], ["startup.keepRunningWhenClosed", d.keep]);
    setSaving(true);
    try {
      const r = await api.set(pairs);
      tell("Settings saved", r.restartNeeded ? "Restart the server to use the new network settings." : undefined);
      onSaved(r.restartNeeded);
    } catch (err) {
      fail("Settings weren't saved", err);
    } finally {
      setSaving(false);
    }
  };
  const addresses = config.addresses.length ? config.addresses : d.lanAddress ? [d.lanAddress] : [];
  return (
    <>
      <main className="settings-width grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8">
        <PageHeading title="Settings" onBack={onBack} />
        {banner}
        <Section title="Network">
          <div className="grid gap-4 px-4 py-4">
            <ModeChoice value={d.mode} onChange={(mode) => edit({ mode, lanAddress: mode === "lan" ? d.lanAddress || config.primaryAddress || "" : d.lanAddress })} />
            {(() => {
              const port = <div className="min-w-0 [&_input]:w-full"><Input label="Port" inputMode="numeric" value={d.port} error={errors.port ? { message: errors.port, match: true } : undefined}
                onChange={(e) => edit({ port: e.currentTarget.value })} /></div>;
              const left = d.mode === "proxy" ? (
                <div className="min-w-0"><Input label="Your address" placeholder="https://remote.example.com" value={d.publicUrl}
                  error={errors.publicUrl ? { message: errors.publicUrl, match: true } : undefined} onChange={(e) => edit({ publicUrl: e.currentTarget.value })} /></div>
              ) : d.mode === "lan" && addresses.length > 1 ? (
                <Radio<string> legend="This computer's address" appearance="segmented" orientation="horizontal" value={d.lanAddress} onValueChange={(lanAddress) => edit({ lanAddress })}>
                  {addresses.map((a) => <Radio.Item key={a} value={a} label={a} />)}
                </Radio>
              ) : null;
              return left ? <div className="grid grid-cols-[minmax(0,1fr)_8rem] items-start gap-3">{left}{port}</div> : <div className="w-32">{port}</div>;
            })()}
          </div>
          {d.mode === "lan" && <SettingRow id="discovery" label="Let Remote Host find this server on the network" checked={d.discovery} onChange={(discovery) => edit({ discovery })} />}
        </Section>
        <Section title="Startup">
          <SettingRow id="startup" label={windows ? "Start with Windows" : "Start when I sign in"} checked={d.atSignIn} onChange={(atSignIn) => edit({ atSignIn })} />
          {d.atSignIn && <SettingRow id="start-minimized" label="Start in the notification area" checked={d.minimized} onChange={(minimized) => edit({ minimized })} />}
          <SettingRow id="keep-in-tray" label="Keep running when closed" checked={d.keep} onChange={(keep) => edit({ keep })} />
        </Section>
        <Section title="Storage">
          <ActionRow label="Data folder" value={status.dataDir}>
            <Tooltip content="Open folder" render={<Button variant="ghost" shape="square" aria-label="Open folder" icon={<FolderOpenIcon />}
              onClick={() => void app.openDataFolder().catch((e) => fail("The folder didn't open", e))} />} />
          </ActionRow>
        </Section>
        <Section title="About">
          <Fact label="Remote Server"><span className="tabular-nums">{status.version}</span></Fact>
          {status.pin && <Fact label="Certificate pin"><span className="truncate font-mono text-xs" title={status.pin}>{status.pin}</span></Fact>}
        </Section>
      </main>
      <footer className="settings-width grid shrink-0 overflow-hidden px-8">
        <div className="flex flex-wrap items-center justify-end gap-2 border-t border-kumo-line py-3">
          <span role="status" className="mr-auto text-sm text-kumo-subtle">{dirty ? "Unsaved changes" : "All changes saved"}</span>
          <Button disabled={!dirty || saving} onClick={() => { setD(saved); setErrors({}); }}>Discard</Button>
          <Button variant="primary" disabled={!dirty} loading={saving} onClick={() => void save()}>Save changes</Button>
        </div>
      </footer>
    </>
  );
}

startListMotion();

render(
  <CSPProvider disableStyleElements>
    <TooltipProvider>
      <Toasty toastManager={toasts}>
        <App />
      </Toasty>
    </TooltipProvider>
  </CSPProvider>,
  document.getElementById("root")!,
);
