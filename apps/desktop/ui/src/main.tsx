import { render } from "preact";
import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { CSPProvider } from "@cloudflare/kumo/primitives/csp-provider";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import { InputGroup } from "@cloudflare/kumo/components/input-group";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip, TooltipProvider } from "@cloudflare/kumo/components/tooltip";
import {
  ArrowCircleUpIcon,
  ArrowCounterClockwiseIcon,
  CloudIcon,
  CpuIcon,
  DesktopIcon,
  DeviceMobileIcon,
  DeviceTabletIcon,
  DownloadSimpleIcon,
  GameControllerIcon,
  WarningCircleIcon,
  HardDrivesIcon,
  LaptopIcon,
  LinkIcon,
  MonitorIcon,
  PencilSimpleIcon,
  PowerIcon,
  TelevisionSimpleIcon,
  type Icon,
} from "@phosphor-icons/react";
import { startListMotion } from "@remote/ui/list-motion";
import { parseNotes, type Inline, type Release, type ReleaseCheck } from "@remote/shared/releases";

/** What the Rust side reports. */
type DeviceType = "desktop" | "laptop" | "server" | "mini-pc" | "monitor" | "tv" | "console" | "tablet" | "phone" | "vm";
type Device = { name: string; type: DeviceType; synced: boolean };
type Status = {
  device: Device;
  systemName: string;
  running: boolean;
  connected: boolean;
  paired: boolean;
  streaming: boolean;
  code: string | null;
  codeExpiresIn: number | null;
  problem: string | null;
  dashboard: string | null;
  dashboardFixed: boolean;
};
type Problem = { title: string; message: string };

const appWindow = getCurrentWindow();

/** The same icon set, order and labels as the dashboard's Edit device dialog. */
const deviceIcons: { type: DeviceType; label: string; icon: Icon }[] = [
  { type: "desktop", label: "Desktop", icon: DesktopIcon },
  { type: "laptop", label: "Laptop", icon: LaptopIcon },
  { type: "server", label: "Server", icon: HardDrivesIcon },
  { type: "mini-pc", label: "Mini PC", icon: CpuIcon },
  { type: "monitor", label: "Monitor", icon: MonitorIcon },
  { type: "tv", label: "TV", icon: TelevisionSimpleIcon },
  { type: "console", label: "Console", icon: GameControllerIcon },
  { type: "tablet", label: "Tablet", icon: DeviceTabletIcon },
  { type: "phone", label: "Phone", icon: DeviceMobileIcon },
  { type: "vm", label: "VM", icon: CloudIcon },
];

const deviceIcon = (type: DeviceType) => deviceIcons.find((d) => d.type === type)?.icon ?? DesktopIcon;

/** Rust answers at once; keep a spinner up long enough to be seen. */
/** Keep in step with NAME_LIMIT in src/main.rs. */
const NAME_LIMIT = 32;

const MIN_BUSY_MS = 600;
async function atLeast<T>(work: Promise<T>): Promise<T> {
  const [result] = await Promise.allSettled([work, new Promise((r) => setTimeout(r, MIN_BUSY_MS))]);
  if (result.status === "rejected") throw result.reason;
  return result.value;
}

function message(error: unknown) {
  return typeof error === "string" ? error : error instanceof Error ? error.message : "Something went wrong.";
}

function BrandMark() {
  return (
    <span className="inline-flex size-6 shrink-0 items-center justify-center rounded-md bg-kumo-brand text-white" aria-hidden>
      <MonitorIcon size={14} />
    </span>
  );
}

/**
 * Window control glyphs drawn on a 12px grid with 1px strokes on pixel edges, so they stay crisp at this size.
 * (Phosphor's icons are drawn on 256 units and blur when shrunk to 12px.)
 */
const glyph = { width: 12, height: 12, viewBox: "0 0 12 12", fill: "none", stroke: "currentColor", strokeWidth: 1, "aria-hidden": true } as const;
const MinimizeGlyph = () => (
  <svg {...glyph}>
    <path d="M1 6.5h10" />
  </svg>
);
const MaximizeGlyph = () => (
  <svg {...glyph}>
    <rect x="1.5" y="1.5" width="9" height="9" rx="1" />
  </svg>
);
const RestoreGlyph = () => (
  <svg {...glyph}>
    <path d="M3.5 3.5v-1a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-1" />
    <rect x="1.5" y="3.5" width="7" height="7" rx="1" />
  </svg>
);
const CloseGlyph = () => (
  <svg {...glyph} strokeLinecap="round">
    <path d="M2 2l8 8M10 2l-8 8" />
  </svg>
);

/** One size and shape for all three controls. Close turns into Kumo's destructive button only while hovered. */
function WindowButton({ label, icon, danger, onClick }: { label: string; icon: ReactNode; danger?: boolean; onClick: () => void }) {
  const [hover, setHover] = useState(false);
  return (
    <Button
      variant={danger && hover ? "destructive" : "ghost"}
      shape="square"
      size="sm"
      aria-label={label}
      icon={icon}
      onClick={onClick}
      onPointerEnter={() => setHover(true)}
      onPointerLeave={() => setHover(false)}
    />
  );
}

/** The window has no system title bar, so the header drags the window and holds its controls. */
function TitleBar({ update, paired }: { update?: ReactNode; paired: boolean }) {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    const sync = () => void appWindow.isMaximized().then(setMaximized);
    sync();
    const unlisten = appWindow.onResized(sync);
    return () => void unlisten.then((stop) => stop());
  }, []);
  return (
    <header data-tauri-drag-region className="flex h-[58px] shrink-0 items-center gap-2.5 border-b border-kumo-line pr-3 pl-6">
      <BrandMark />
      <span data-tauri-drag-region className="text-base font-semibold text-kumo-default">
        Remote
      </span>
      <div data-tauri-drag-region className="flex-1 self-stretch" />
      <Badge appearance="dot" variant="neutral">
        {paired ? "Paired" : "Not paired"}
      </Badge>
      {update}
      <span aria-hidden className="mx-1.5 h-4 w-px bg-kumo-line" />
      <div className="flex items-center gap-1">
        <WindowButton label="Minimize" icon={<MinimizeGlyph />} onClick={() => void appWindow.minimize()} />
        <WindowButton
          label={maximized ? "Restore" : "Maximize"}
          icon={maximized ? <RestoreGlyph /> : <MaximizeGlyph />}
          onClick={() => void appWindow.toggleMaximize()}
        />
        <WindowButton label="Close" danger icon={<CloseGlyph />} onClick={() => void appWindow.close()} />
      </div>
    </header>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="grid gap-3">
      <div className="flex min-h-9 items-center">
        <Text as="h2" variant="heading">
          {title}
        </Text>
      </div>
      {/* Rows added to or removed from it animate (packages/ui/list-motion.ts). */}
      <LayerCard data-motion-list="" className="p-0">
        {children}
      </LayerCard>
    </section>
  );
}

function Row({ children }: { children: ReactNode }) {
  return <div className="flex min-h-15 items-center gap-4 border-t border-kumo-hairline px-4 py-3 first:border-t-0">{children}</div>;
}

/** This computer's name as the dashboard will show it, with its icon and an edit button. */
function DeviceHeading({ device, onEdit }: { device: Device; onEdit: () => void }) {
  const I = deviceIcon(device.type);
  return (
    <div className="flex min-w-0 flex-1 items-center gap-2.5">
      <I size={24} aria-hidden className="shrink-0 text-kumo-default" />
      <Text as="h1" variant="heading" size="lg" DANGEROUS_className="min-w-0 truncate text-2xl leading-8">
        {device.name}
      </Text>
      <Button variant="ghost" shape="square" size="sm" aria-label="Edit device" icon={<PencilSimpleIcon />} onClick={onEdit} />
    </div>
  );
}

/** A label with the red required marker, as in the dashboard's forms. */
function req(label: string) {
  return (
    <span>
      {label}
      <span aria-hidden className="ml-0.5 text-kumo-danger">
        *
      </span>
    </span>
  );
}

/** The dashboard's address. Pairing then needs only the code this app shows. */
function DashboardDialog({ open, saved, onOpenChange, onSaved }: { open: boolean; saved: string | null; onOpenChange: (open: boolean) => void; onSaved: (s: Status) => void }) {
  const [address, setAddress] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (!open) return;
    setAddress(saved ?? "");
    setError("");
    // A dashboard running on this computer is offered, never used until Save.
    if (!saved) void invoke<string | null>("suggest_dashboard").then((found) => found && setAddress((a) => a || found));
  }, [open]);
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Dashboard</Dialog.Title>
          <Dialog.Description className="text-base text-kumo-subtle">The address you open the Remote dashboard at.</Dialog.Description>
        </div>
        <form
          id="dashboard"
          className="grid gap-4"
          onSubmit={async (e) => {
            e.preventDefault();
            setSaving(true);
            try {
              onSaved(await invoke<Status>("set_dashboard", { address }));
              onOpenChange(false);
            } catch (err) {
              setError(message(err));
            } finally {
              setSaving(false);
            }
          }}
        >
          <Input
            label={req("Dashboard address")}
            type="url"
            placeholder="https://remote.example.com"
            value={address}
            onChange={(e) => setAddress(e.currentTarget.value)}
            required
            autoComplete="off"
            error={error || undefined}
          />
        </form>
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" type="submit" form="dashboard" loading={saving}>
            Save
          </Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

/** Paired and connected, paired and reconnecting, a code to enter, or not paired. */
function PairingStatus({ status }: { status: Status | null }) {
  if (status?.paired)
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2 text-base font-medium text-kumo-default" aria-live="polite">
        <span>Paired</span>
        {status.running && <Badge variant={status.connected ? "primary" : "secondary"}>{status.connected ? "Connected" : "Reconnecting"}</Badge>}
      </span>
    );
  if (status?.code) {
    const left = status.codeExpiresIn ?? 0;
    return (
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span className="font-mono text-2xl font-semibold text-kumo-default" aria-live="polite">{status.code}</span>
        <span className="text-base text-kumo-subtle">Enter it in Add device. Expires in {Math.floor(left / 60)}:{String(left % 60).padStart(2, "0")}</span>
      </span>
    );
  }
  return <span className="min-w-0 flex-1 truncate text-base font-medium text-kumo-default" aria-live="polite">Not paired</span>;
}

function EditDeviceDialog({
  open,
  device,
  systemName,
  onOpenChange,
  onSaved,
}: {
  open: boolean;
  device: Device | null;
  systemName: string;
  onOpenChange: (open: boolean) => void; onSaved: (s: Status) => void }) {
  const [name, setName] = useState("");
  const [type, setType] = useState<DeviceType>("desktop");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  useEffect(() => {
    if (open && device) {
      setName(device.name);
      setType(device.type);
      setError("");
    }
  }, [open]);

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = deviceIcons.findIndex((x) => x.type === type);
    const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: 5, ArrowUp: -5 }[e.key];
    if (!step) return;
    e.preventDefault();
    const next = (i + step + deviceIcons.length) % deviceIcons.length;
    setType(deviceIcons[next].type);
    refs.current[next]?.focus();
  };

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        <Dialog.Title className="text-lg font-semibold">Edit device</Dialog.Title>
        <form
          id="edit-device"
          className="grid gap-5"
          onSubmit={async (e) => {
            e.preventDefault();
            setSaving(true);
            try {
              onSaved(await invoke<Status>("edit_device", { name, kind: type }));
              onOpenChange(false);
            } catch (err) {
              setError(message(err));
            } finally {
              setSaving(false);
            }
          }}
        >
          <InputGroup label={req("Name")} error={error ? { message: error, match: true } : undefined}>
            <InputGroup.Input value={name} onChange={(e) => setName(e.currentTarget.value)} required minLength={1} maxLength={NAME_LIMIT} />
            <InputGroup.Addon align="end">
              <InputGroup.Button
                icon={<ArrowCounterClockwiseIcon />}
                aria-label="Restore device name"
                tooltip="Restore device name"
                disabled={name === systemName}
                onClick={() => {
                  setName(systemName);
                  setError("");
                }}
              />
            </InputGroup.Addon>
          </InputGroup>
          <div className="grid gap-1.5">
            <span id="icon-label" className="text-base font-medium text-kumo-default">
              {req("Icon")}
            </span>
            <div role="radiogroup" aria-labelledby="icon-label" className="grid grid-cols-5 gap-2" onKeyDown={onKey}>
              {deviceIcons.map((opt, i) => {
                const selected = opt.type === type;
                const I = opt.icon;
                return (
                  <button
                    key={opt.type}
                    ref={(el) => {
                      refs.current[i] = el;
                    }}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    tabIndex={selected ? 0 : -1}
                    onClick={() => setType(opt.type)}
                    className={
                      "flex flex-col items-center gap-1.5 rounded-lg px-1 pt-3 pb-2.5 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-kumo-brand " +
                      (selected ? "bg-kumo-tint text-kumo-default ring-2 ring-kumo-brand" : "bg-kumo-base text-kumo-subtle ring ring-kumo-line hover:bg-kumo-tint")
                    }
                  >
                    <I size={20} className="text-kumo-default" />
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>
        </form>
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" type="submit" form="edit-device" loading={saving}>
            Save
          </Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

// ---------- updates ----------
// The same release log as the dashboard's update dialog (apps/dashboard/src/components/update.tsx).

const CHECK_EVERY_MS = 30 * 60 * 1000;
const dateFormat = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });

function NoteText({ parts }: { parts: Inline[] }) {
  return (
    <>
      {parts.map((p, i) =>
        p.code ? (
          <code key={i} className="rounded bg-kumo-tint px-1 py-px font-mono text-[0.9em]">
            {p.text}
          </code>
        ) : (
          <Fragment key={i}>{p.text}</Fragment>
        ),
      )}
    </>
  );
}

function Notes({ markdown }: { markdown: string }) {
  const blocks = parseNotes(markdown);
  if (!blocks.length) return <p className="m-0 text-base text-kumo-subtle">No notes for this release.</p>;
  return (
    <div className="grid gap-2 text-base text-kumo-default">
      {blocks.map((b, i) =>
        b.kind === "heading" ? (
          <h4 key={i} className="m-0 pt-1 text-base font-semibold">
            <NoteText parts={b.text} />
          </h4>
        ) : b.kind === "list" ? (
          <ul key={i} className="m-0 grid list-disc gap-1 pl-5 marker:text-kumo-subtle">
            {b.items.map((item, j) => (
              <li key={j}>
                <NoteText parts={item} />
              </li>
            ))}
          </ul>
        ) : (
          <p key={i} className="m-0">
            <NoteText parts={b.text} />
          </p>
        ),
      )}
    </div>
  );
}

function ReleaseLog({ releases }: { releases: Release[] }) {
  return (
    <div className="selectable max-h-[min(50vh,380px)] overflow-y-auto rounded-lg bg-kumo-recessed ring ring-kumo-line">
      {releases.map((r, i) => (
        <section key={r.version} className="grid gap-2 border-t border-kumo-hairline px-4 py-3 first:border-t-0">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="m-0 text-base font-semibold text-kumo-default">{r.name}</h3>
            {i === 0 && <Badge variant="info">Latest</Badge>}
            <span className="flex-1" />
            {r.publishedAt && <span className="text-sm text-kumo-subtle">{dateFormat.format(new Date(r.publishedAt))}</span>}
          </div>
          <Notes markdown={r.notes} />
        </section>
      ))}
    </div>
  );
}

/**
 * The update button sits right of the pairing status and shows only while GitHub has a newer release.
 * Updating resets running services, so that asks first. With nothing running it updates straight away.
 */
function useUpdates(running: boolean, onStatus: (s: Status) => void, report: (title: string, error: unknown) => void) {
  const [check, setCheck] = useState<ReleaseCheck | null>(null);
  const [shown, setShown] = useState<Release[]>([]);
  const [logOpen, setLogOpen] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [installing, setInstalling] = useState(false);

  useEffect(() => {
    // A failed check (offline, or a private repository without a token) shows the button, which says why.
    const run = () => invoke<ReleaseCheck>("check_update").then(setCheck, (e) => setCheck({ current: "", releases: [], error: message(e) }));
    void run();
    const timer = setInterval(run, CHECK_EVERY_MS);
    return () => clearInterval(timer);
  }, []);
  useEffect(() => {
    // Keep the last list while the dialogs animate closed, even if a later check clears it.
    if (check?.releases.length) setShown(check.releases);
  }, [check]);

  const releases = check?.releases ?? [];
  const latest = shown[0];
  const error = releases.length ? "" : (check?.error ?? "");

  const install = async () => {
    if (!latest) return;
    setInstalling(true);
    try {
      onStatus(await atLeast(invoke<Status>("install_update", { version: latest.version })));
    } catch (e) {
      report("Couldn't update Remote", e);
    } finally {
      setInstalling(false);
      setLogOpen(false);
      setConfirmOpen(false);
    }
  };

  const button = error ? (
    <Tooltip
      content="Couldn't check for updates"
      render={<Button variant="ghost" shape="square" size="sm" aria-label="Couldn't check for updates" icon={<WarningCircleIcon className="text-kumo-warning" />} onClick={() => report("Couldn't check for updates", error)} />}
    />
  ) : releases.length > 0 ? (
      <Tooltip
        content={`Update to ${releases[0]!.version}`}
        render={
          <Button variant="ghost" shape="square" size="sm" aria-label={`Update available: ${releases[0]!.version}`} icon={<ArrowCircleUpIcon className="text-kumo-brand" />} onClick={() => setLogOpen(true)} />
        }
      />
    ) : null;

  const dialogs = (
    <>
      <Dialog.Root open={logOpen} onOpenChange={setLogOpen}>
        <Dialog size="lg" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Update available</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">
              {latest ? `Remote ${latest.version} is out. You're on ${check?.current ?? "an older version"}.` : ""}
            </Dialog.Description>
          </div>
          <ReleaseLog releases={shown} />
          <div className="flex flex-wrap items-center gap-2">
            {latest && (
              <Button variant="ghost" onClick={() => void invoke("open_release", { url: latest.url }).catch((e) => report("Couldn't open GitHub", e))}>
                View on GitHub
              </Button>
            )}
            <span className="flex-1" />
            <Button onClick={() => setLogOpen(false)}>Cancel</Button>
            <Button
              variant="primary"
              icon={<DownloadSimpleIcon />}
              loading={installing && !confirmOpen}
              onClick={() => {
                if (running) {
                  setLogOpen(false);
                  setConfirmOpen(true);
                } else void install();
              }}
            >
              Update
            </Button>
          </div>
        </Dialog>
      </Dialog.Root>
      <Dialog.Root open={confirmOpen} onOpenChange={setConfirmOpen}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{`Update to ${latest?.version ?? "the latest version"}?`}</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">Your running services will reset while Remote updates.</Dialog.Description>
          </div>
          <div className="flex justify-end gap-2">
            <Button onClick={() => setConfirmOpen(false)}>Cancel</Button>
            <Button variant="primary" loading={installing} onClick={() => void install()}>
              Update
            </Button>
          </div>
        </Dialog>
      </Dialog.Root>
    </>
  );

  return { button, dialogs };
}

function App() {
  const [status, setStatus] = useState<Status | null>(null);
  useEffect(() => {
    if (!status?.running) return;
    const timer = setInterval(() => void invoke<Status>("status").then(setStatus), 1000);
    return () => clearInterval(timer);
  }, [status?.running]);
  const [busy, setBusy] = useState<"power" | "pair" | null>(null);
  const [problem, setProblem] = useState<Problem>({ title: "", message: "" });
  const [problemOpen, setProblemOpen] = useState(false);
  const [editOpen, setEditOpen] = useState(false);
  const [dashboardOpen, setDashboardOpen] = useState(false);
  const [startAfterSave, setStartAfterSave] = useState(false);

  const report = (title: string, error: unknown) => {
    setProblem({ title, message: message(error) });
    setProblemOpen(true);
  };

  useEffect(() => {
    invoke<Status>("status").then(setStatus, (e) => report("Couldn't read this computer's status", e));
  }, []);

  const running = status?.running ?? false;
  const updates = useUpdates(running, setStatus, report);

  const power = async () => {
    setBusy("power");
    try {
      setStatus(await atLeast(invoke<Status>(running ? "stop" : "start")));
    } catch (e) {
      // No saved dashboard and none found on this computer: ask for its address once.
      if (!running && !status?.dashboard) {
        setStartAfterSave(true);
        setDashboardOpen(true);
      } else report(running ? "Couldn't stop" : "Couldn't start", e);
    } finally {
      setBusy(null);
    }
  };

  const pair = async () => {
    setBusy("pair");
    try {
      setStatus(await atLeast(invoke<Status>("pair")));
    } catch (e) {
      report("Couldn't get a pairing code", e);
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <TitleBar paired={!!status?.paired} update={updates.button} />
      <main className="grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8">
        <div className="flex min-h-9 items-center gap-4">
          {status && <DeviceHeading device={status.device} onEdit={() => setEditOpen(true)} />}
          {status &&
            (running ? (
              <Button variant="destructive" icon={<PowerIcon />} loading={busy === "power"} onClick={power}>
                Stop
              </Button>
            ) : (
              <Button variant="primary" icon={<PowerIcon />} loading={busy === "power"} onClick={power}>
                Start
              </Button>
            ))}
        </div>
        <Section title="Dashboard">
          <Row>
            <span className="min-w-0 flex-1 truncate text-base text-kumo-default">{status?.dashboard ?? <span className="text-kumo-subtle">Not set</span>}</span>
            {status && !status.dashboardFixed && (
              <Tooltip content="Stop Remote to change the dashboard" disabled={!running} render={
                <span>
                  <Button disabled={running} onClick={() => { setStartAfterSave(false); setDashboardOpen(true); }}>
                    {status.dashboard ? "Change" : "Set address"}
                  </Button>
                </span>
              } />
            )}
          </Row>
          <Row>
            <PairingStatus status={status} />
            {status?.paired ? null : running ? (
              <Button variant={status?.code ? "secondary" : "primary"} icon={<LinkIcon />} loading={busy === "pair"} onClick={pair}>
                {status?.code ? "New code" : "Pair"}
              </Button>
            ) : (
              <span className="text-base text-kumo-subtle">Start to pair</span>
            )}
          </Row>
          {status?.problem && (
            <Row>
              <span role="status" className="flex min-w-0 flex-1 items-start gap-2 text-base text-kumo-default">
                <span className="flex h-lh items-center"><WarningCircleIcon aria-hidden className="text-kumo-warning" /></span>
                {status.problem}
              </span>
            </Row>
          )}
        </Section>
        <Section title="Services">
          <Row>
            <span className="text-base text-kumo-subtle"><span role="status">{status?.streaming ? "Someone is streaming this computer" : running ? "Remote Engine ready" : "Remote Engine stopped"}</span></span>
          </Row>
        </Section>
      </main>
      {updates.dialogs}
      <DashboardDialog
        open={dashboardOpen}
        saved={status?.dashboard ?? null}
        onOpenChange={setDashboardOpen}
        onSaved={(s) => {
          setStatus(s);
          if (startAfterSave) {
            setStartAfterSave(false);
            setBusy("power");
            atLeast(invoke<Status>("start")).then(setStatus, (e) => report("Couldn't start", e)).finally(() => setBusy(null));
          }
        }}
      />
      <EditDeviceDialog open={editOpen} device={status?.device ?? null} systemName={status?.systemName ?? ""} onOpenChange={setEditOpen} onSaved={setStatus} />
      <Dialog.Root open={problemOpen} onOpenChange={setProblemOpen}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{problem.title}</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">{problem.message}</Dialog.Description>
          </div>
          <div className="flex justify-end gap-2">
            <Button onClick={() => setProblemOpen(false)}>Close</Button>
          </div>
        </Dialog>
      </Dialog.Root>
    </div>
  );
}

startListMotion();
render(
  <CSPProvider disableStyleElements>
    <TooltipProvider>
      <App />
    </TooltipProvider>
  </CSPProvider>,
  document.getElementById("root")!,
);
