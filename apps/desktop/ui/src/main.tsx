import { render } from "preact";
import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { CSPProvider } from "@cloudflare/kumo/primitives/csp-provider";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import { InputGroup } from "@cloudflare/kumo/components/input-group";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { Meter } from "@cloudflare/kumo/components/meter";
import { Switch } from "@cloudflare/kumo/components/switch";
import { Toasty, createKumoToastManager } from "@cloudflare/kumo/components/toast";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip, TooltipProvider } from "@cloudflare/kumo/components/tooltip";
import {
  ArrowCircleUpIcon,
  ArrowCounterClockwiseIcon,
  ArrowsClockwiseIcon,
  CheckCircleIcon,
  CheckIcon,
  CopyIcon,
  FileArrowDownIcon,
  LinkBreakIcon,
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
  /** Seconds since Windows started. */
  uptime: number;
  /** Seconds since this app started. */
  appUptime: number;
  /** Seconds since the engine was started. Missing while it is stopped. */
  engineUptime?: number | null;
  /** System CPU and memory use in percent. Missing when the host can't read them. */
  cpu?: number;
  memory?: number;
  /** Who is streaming, and what they may do. */
  viewer?: string;
  access?: string;
  /** Whether Remote starts with Windows. */
  startup: boolean;
  engineVersion?: string;
  code: string | null;
  codeExpiresIn: number | null;
  problem: string | null;
  dashboard: string | null;
  dashboardFixed: boolean;
};

const appWindow = getCurrentWindow();

/** Ordinary notices go after 5 seconds, as in the dashboard. Failures stay until closed. */
const toasts = createKumoToastManager();
const tell = (title: string, description?: string) => toasts.add({ title, description, timeout: 5000 });
const fail = (title: string, error: unknown) => toasts.add({ title, description: message(error), variant: "error", timeout: 0 });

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
function TitleBar({ paired }: { paired: boolean }) {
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

// ---------- dashboard setup ----------
// The Add device dialog in the dashboard gives out "remote-setup:" plus its canonical origin. Pasting that string
// replaces typing an address. The origin it carries is shown for a trust decision before anything is saved.

const SETUP_PREFIX = "remote-setup:";

/** The origin a setup string carries, or why the string can't be used. */
function parseSetup(input: string): { origin: string } | { error: string } {
  const text = input.trim();
  if (!text.startsWith(SETUP_PREFIX)) return { error: `Paste the setup string from Add device. It starts with ${SETUP_PREFIX}` };
  let url: URL;
  try {
    url = new URL(text.slice(SETUP_PREFIX.length));
  } catch {
    return { error: "The setup string doesn't hold a valid address. Copy it again from Add device." };
  }
  if (url.protocol !== "https:" && url.protocol !== "http:") return { error: "The setup string must hold an http or https address." };
  if (url.username || url.password || url.search || url.hash || url.pathname !== "/") return { error: "The setup string must hold only the dashboard's origin. Copy it again from Add device." };
  return { origin: url.origin };
}

/**
 * Pairing needs only the code this app shows once the dashboard is known. The saved dashboard stays untouched until the
 * origin in a pasted setup string is confirmed.
 */
function DashboardDialog({ open, saved, onOpenChange, onSaved }: { open: boolean; saved: string | null; onOpenChange: (open: boolean) => void; onSaved: (s: Status) => void }) {
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const [origin, setOrigin] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (!open) return;
    setText("");
    setError("");
    setOrigin(null);
  }, [open]);

  const save = async () => {
    if (!origin) return;
    setSaving(true);
    try {
      onSaved(await invoke<Status>("set_dashboard", { address: origin }));
      onOpenChange(false);
    } catch (err) {
      setError(message(err));
      setOrigin(null);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        {origin ? (
          <>
            <div className="grid gap-1.5">
              <Dialog.Title className="text-lg font-semibold">Trust this dashboard?</Dialog.Title>
              <Dialog.Description className="text-base text-kumo-subtle">
                After you pair and start Remote, this dashboard can view and control your computer. Continue only if you trust its owner and recognize this address.
              </Dialog.Description>
            </div>
            <div className="selectable rounded-lg bg-kumo-recessed px-4 py-3 ring ring-kumo-line">
              <span className="font-mono text-base break-all text-kumo-default">{origin}</span>
            </div>
            {saved && saved !== origin && <p className="m-0 text-base text-kumo-subtle">It replaces {saved}.</p>}
            <div className="flex justify-end gap-2">
              <Button onClick={() => setOrigin(null)}>Back</Button>
              <Button variant="primary" loading={saving} onClick={() => void save()}>
                Trust and save
              </Button>
            </div>
          </>
        ) : (
          <>
            <div className="grid gap-1.5">
              <Dialog.Title className="text-lg font-semibold">Dashboard</Dialog.Title>
              <Dialog.Description className="text-base text-kumo-subtle">Copy the setup string from Add device in your dashboard and paste it here.</Dialog.Description>
            </div>
            <form
              id="dashboard"
              className="grid gap-4"
              onSubmit={(e) => {
                e.preventDefault();
                const parsed = parseSetup(text);
                if ("error" in parsed) setError(parsed.error);
                else {
                  setError("");
                  setOrigin(parsed.origin);
                }
              }}
            >
              <Input
                label={req("Setup string")}
                placeholder={`${SETUP_PREFIX}https://remote.example.com`}
                value={text}
                onChange={(e) => {
                  setText(e.currentTarget.value);
                  setError("");
                }}
                required
                autoComplete="off"
                spellCheck={false}
                error={error || undefined}
              />
            </form>
            <div className="flex justify-end gap-2">
              <Button onClick={() => onOpenChange(false)}>Cancel</Button>
              <Button variant="primary" type="submit" form="dashboard">
                Continue
              </Button>
            </div>
          </>
        )}
      </Dialog>
    </Dialog.Root>
  );
}

/** Copies text and says so. The icon turns into a check for a moment. */
function CopyButton({ text, label, onFail }: { text: string; label: string; onFail: (title: string, error: unknown) => void }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(timer);
  }, [copied]);
  return (
    <Button
      variant="secondary"
      icon={copied ? <CheckIcon className="text-kumo-success" /> : <CopyIcon />}
      onClick={() =>
        navigator.clipboard.writeText(text).then(
          () => setCopied(true),
          (e) => onFail("Couldn't copy", e),
        )
      }
    >
      {copied ? "Copied" : label}
    </Button>
  );
}

const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;

/** Paired and connected, paired and reconnecting, a code to enter with its countdown, or not paired. */
function PairingStatus({ status }: { status: Status | null }) {
  if (status?.paired)
    return (
      <span className="flex min-w-0 flex-1 items-center gap-2 text-base font-medium text-kumo-default" aria-live="polite">
        <span>Paired</span>
      </span>
    );
  if (status?.code)
    return (
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span className="font-mono text-2xl font-semibold text-kumo-default" aria-label={`Pairing code ${status.code.split("").join(" ")}`}>
          {status.code}
        </span>
        <span role="timer" className="text-base text-kumo-subtle">
          Enter it in Add device. Expires in {clock(status.codeExpiresIn ?? 0)}
        </span>
      </span>
    );
  return (
    <span className="min-w-0 flex-1 truncate text-base font-medium text-kumo-default" aria-live="polite">
      Not paired
    </span>
  );
}

/** Removing the pairing signs this computer out of the dashboard, so it asks first. Offline, only this computer forgets it. */
function UnpairDialog({ open, onOpenChange, busy, offline, onConfirm }: { open: boolean; onOpenChange: (open: boolean) => void; busy: boolean; offline: boolean; onConfirm: () => void }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="base" className="grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">{offline ? "Unpair without the dashboard?" : "Unpair this computer?"}</Dialog.Title>
          <Dialog.Description className="text-base text-kumo-subtle">
            {offline
              ? "The dashboard can't be reached, so only this computer forgets the pairing. The dashboard still lists it until you remove it there, but it can no longer connect. Pair again with a new code to bring it back."
              : "The dashboard will no longer be able to reach it. Pair again with a new code to bring it back."}
          </Dialog.Description>
        </div>
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="destructive" loading={busy} onClick={onConfirm}>
            Unpair
          </Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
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

/** The shared check, plus whether this build can install the update itself. Without it, the release is only shown. */
type Check = ReleaseCheck & { installable?: boolean };

const timeFormat = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

/**
 * The Updates section is always visible: versions, the last check and a refresh button. Notes open when a newer release
 * exists. Installing is offered only when the check says it can be done, and asks first. Nothing is installed otherwise.
 */
function useUpdates(running: boolean, engineVersion: string | undefined, onStatus: (s: Status) => void, report: (title: string, error: unknown) => void, tell: (title: string, description?: string) => void) {
  const [check, setCheck] = useState<Check | null>(null);
  const [installed, setInstalled] = useState("");
  useEffect(() => { void getVersion().then(setInstalled, () => {}); }, []);
  const [checkedAt, setCheckedAt] = useState<Date | null>(null);
  const [checking, setChecking] = useState(false);
  const [shown, setShown] = useState<Release[]>([]);
  const [logOpen, setLogOpen] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [installing, setInstalling] = useState(false);

  /** A failed check (offline, or a private repository without a token) is shown in the section, which says why. */
  const run = async (manual: boolean) => {
    setChecking(true);
    let result: Check;
    try {
      result = await (manual ? atLeast(invoke<Check>("check_update")) : invoke<Check>("check_update"));
    } catch (e) {
      result = { current: "", releases: [], error: message(e) };
    }
    setCheck((before) => (result.error && before?.current ? { ...result, current: before.current } : result));
    setCheckedAt(new Date());
    setChecking(false);
    if (!manual) return;
    if (result.error) report("Couldn't check for updates", result.error);
    else if (!result.releases.length) tell("No verified update is available", result.blocked);
  };
  useEffect(() => {
    void run(false);
    const timer = setInterval(() => void run(false), CHECK_EVERY_MS);
    return () => clearInterval(timer);
  }, []);
  useEffect(() => {
    // Keep the last list while the dialogs animate closed, even if a later check clears it.
    setShown(check?.installable ? check.releases : []);
  }, [check]);

  const releases = check?.installable ? check.releases : [];
  const latest = shown[0];
  const error = releases.length ? "" : (check?.error ?? "");
  const installable = check?.installable === true;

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

  const state = error ? (
    <span role="status" className="flex min-w-0 items-start gap-2 text-base text-kumo-default">
      <span className="flex h-lh items-center">
        <WarningCircleIcon aria-hidden className="text-kumo-warning" />
      </span>
      {error}
    </span>
  ) : releases.length ? (
    <span role="status" className="flex items-center gap-2 text-base font-medium text-kumo-default">
      <ArrowCircleUpIcon aria-hidden className="text-kumo-brand" />
      {`Remote ${releases[0]!.version} is available`}
    </span>
  ) : check ? (
    <span role="status" className="flex items-center gap-2 text-base font-medium text-kumo-default">
      {check.blocked ? <WarningCircleIcon aria-hidden className="text-kumo-warning" /> : <CheckCircleIcon aria-hidden className="text-kumo-success" />}
      {check.blocked ?? "No verified update available"}
    </span>
  ) : (
    <span role="status" className="text-base text-kumo-subtle">
      Checking
    </span>
  );

  const section = (
    <Section title="Updates">
      <Fact label="Remote">{installed || check?.current || <span className="text-kumo-subtle">Unknown</span>}</Fact>
      <Fact label="Engine">{engineVersion?.slice(0, 12) || <span className="text-kumo-subtle">Not available</span>}</Fact>
      <Row>
        <div className="grid min-w-0 flex-1 gap-0.5">
          {state}
          <span className="text-sm text-kumo-subtle">{checkedAt ? `Last checked at ${timeFormat.format(checkedAt)}` : "Not checked yet"}</span>
        </div>
        {releases.length > 0 && <Button onClick={() => setLogOpen(true)}>View notes</Button>}
        <Tooltip
          content="Check for updates"
          render={<Button variant="secondary" shape="square" aria-label="Check for updates" icon={<ArrowsClockwiseIcon />} loading={checking} disabled={checking} onClick={() => void run(true)} />}
        />
      </Row>
    </Section>
  );

  const dialogs = (
    <>
      <Dialog.Root open={logOpen} onOpenChange={setLogOpen}>
        <Dialog size="lg" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Update available</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">
              {latest ? `Remote ${latest.version} is out. You're on ${check?.current || "an older version"}.` : ""}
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
            <Button onClick={() => setLogOpen(false)}>{installable ? "Cancel" : "Close"}</Button>
            {installable && (
              <Button
                variant="primary"
                icon={<DownloadSimpleIcon />}
                onClick={() => {
                  setLogOpen(false);
                  setConfirmOpen(true);
                }}
              >
                Update
              </Button>
            )}
          </div>
        </Dialog>
      </Dialog.Root>
      <Dialog.Root open={confirmOpen} onOpenChange={setConfirmOpen}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{`Update to ${latest?.version ?? "the latest version"}?`}</Dialog.Title>
            <Dialog.Description className="text-base text-kumo-subtle">
              {running ? "Remote will reset while it updates." : "Remote will install the update."}
            </Dialog.Description>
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

  return { section, dialogs };
}

/** A labelled value in a section. */
function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <Row>
      <span className="w-32 shrink-0 text-base text-kumo-subtle">{label}</span>
      <div className="flex min-w-0 flex-1 items-center gap-2 text-base text-kumo-default">{children}</div>
    </Row>
  );
}

function uptimeText(seconds: number) {
  const s = Math.max(0, Math.floor(seconds));
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (d) return `${d}d ${h}h ${m}m`;
  if (h) return `${h}h ${m}m`;
  return m ? `${m}m ${s % 60}s` : `${s}s`;
}

const percent = (n: number) => Math.min(100, Math.max(0, Math.round(n)));

/** System load as the host reports it. A reading the host can't take is said so, not drawn as zero. */
function LoadMeter({ label, value }: { label: string; value?: number }) {
  return value === undefined ? (
    <div className="grid gap-1.5">
      <span className="text-base text-kumo-default">{label}</span>
      <span className="text-base text-kumo-subtle">Not available</span>
    </div>
  ) : (
    <Meter label={label} value={percent(value)} />
  );
}

function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const refresh = () => invoke<Status>("status").then(setStatus, () => {});
  useEffect(() => {
    const timer = setInterval(() => void refresh(), 1000);
    return () => clearInterval(timer);
  }, []);
  const [busy, setBusy] = useState<"power" | "pair" | "unpair" | "startup" | "export" | null>(null);
  const [editOpen, setEditOpen] = useState(false);
  const [dashboardOpen, setDashboardOpen] = useState(false);
  const [unpairOpen, setUnpairOpen] = useState(false);
  const [exported, setExported] = useState<string | null>(null);

  useEffect(() => {
    invoke<Status>("status").then(setStatus, (e) => fail("Couldn't read this computer's status", e));
  }, []);

  const running = status?.running ?? false;
  const updates = useUpdates(running, status?.engineVersion, setStatus, fail, tell);

  const power = async () => {
    setBusy("power");
    try {
      setStatus(await atLeast(invoke<Status>(running ? "stop" : "start")));
    } catch (e) {
      fail(running ? "Couldn't stop" : "Couldn't start", e);
    } finally {
      setBusy(null);
    }
  };

  const pair = async () => {
    setBusy("pair");
    try {
      setStatus(await atLeast(invoke<Status>("pair")));
    } catch (e) {
      fail("Couldn't get a pairing code", e);
    } finally {
      setBusy(null);
    }
  };

  const unpair = async () => {
    setBusy("unpair");
    const offline = !status?.connected;
    try {
      await atLeast(invoke(offline ? "forget_pairing" : "unpair"));
      await refresh();
      setUnpairOpen(false);
      tell("Unpaired", offline ? "This computer forgot the pairing. Remove it in the dashboard too." : "This computer is no longer paired with the dashboard.");
    } catch (e) {
      setUnpairOpen(false);
      fail("Couldn't unpair", e);
    } finally {
      setBusy(null);
    }
  };

  const setStartup = async (enabled: boolean) => {
    setBusy("startup");
    try {
      await invoke("set_startup", { enabled });
      await refresh();
      tell(enabled ? "Remote will start with Windows" : "Remote won't start with Windows");
    } catch (e) {
      fail("Couldn't change startup", e);
      await refresh();
    } finally {
      setBusy(null);
    }
  };

  const exportDiagnostics = async () => {
    setBusy("export");
    try {
      const path = await atLeast(invoke<string>("export_diagnostics"));
      setExported(path);
      tell("Diagnostics exported", path);
    } catch (e) {
      fail("Couldn't export diagnostics", e);
    } finally {
      setBusy(null);
    }
  };

  const engine = !running ? "Stopped" : !status?.connected ? "Waiting for dashboard" : status.streaming ? "Streaming" : "Ready";

  return (
    <div className="flex h-full flex-col">
      <TitleBar paired={!!status?.paired} />
      <main className="grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8">
        <div className="flex min-h-9 items-center gap-4">
          {status && <DeviceHeading device={status.device} onEdit={() => setEditOpen(true)} />}
          {status &&
            (running ? (
              <Button variant="destructive" icon={<PowerIcon />} loading={busy === "power"} onClick={power}>
                Stop
              </Button>
            ) : (
              <Button variant="primary" disabled={!status.connected || !status.paired} title={!status.connected ? "Connect to a paired dashboard first" : undefined} icon={<PowerIcon />} loading={busy === "power"} onClick={power}>
                Start
              </Button>
            ))}
        </div>
        <Section title="Dashboard">
          <Row>
            <span className="min-w-0 flex-1 truncate text-base text-kumo-default">{status?.dashboard ?? <span className="text-kumo-subtle">Not set</span>}</span>
            {status && !status.dashboardFixed && (
              <Tooltip content="Unpair before changing dashboards" disabled={!status.paired} render={
                <span>
                  <Button disabled={status.paired} onClick={() => setDashboardOpen(true)}>
                    {status.dashboard ? "Change" : "Set up"}
                  </Button>
                </span>
              } />
            )}
          </Row>
          <Row>
            <PairingStatus status={status} />
            {status?.paired ? (
              <Button variant="destructive" icon={<LinkBreakIcon />} onClick={() => setUnpairOpen(true)}>
                Unpair
              </Button>
            ) : status?.dashboard ? (
              <>
                {status?.code && <CopyButton text={status.code} label="Copy" onFail={fail} />}
                <Button variant={status?.code ? "secondary" : "primary"} icon={status?.code ? <ArrowsClockwiseIcon /> : <LinkIcon />} loading={busy === "pair"} onClick={pair}>
                  {status?.code ? "Regenerate" : "Pair"}
                </Button>
              </>
            ) : (
              <span className="text-base text-kumo-subtle">Set up the dashboard to pair</span>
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
        <Section title="Health">
          <Fact label="Connection">
            {!status?.paired ? <span className="text-kumo-subtle">Not connected</span> : <Badge variant={status?.connected ? "primary" : "secondary"}>{status?.connected ? "Connected" : "Reconnecting"}</Badge>}
          </Fact>
          <Fact label="Engine">
            <span role="status">{engine}</span>
            {status?.engineVersion && <span className="text-kumo-subtle">{status.engineVersion.slice(0, 12)}</span>}
          </Fact>
          {running && status?.engineUptime != null && <Fact label="Engine uptime">{uptimeText(status.engineUptime)}</Fact>}
          <Fact label="System uptime">{status ? uptimeText(status.uptime) : <span className="text-kumo-subtle">Not available</span>}</Fact>
          <Row>
            <div className="grid min-w-0 flex-1 grid-cols-2 gap-6">
              <LoadMeter label="CPU" value={status?.cpu} />
              <LoadMeter label="Memory" value={status?.memory} />
            </div>
          </Row>
          <Fact label="Active viewer">
            {!running ? (
              <span className="text-kumo-subtle">Not running</span>
            ) : status?.viewer ? (
              <>
                <span className="truncate">{status.viewer}</span>
                {status.access && <Badge variant="secondary">{status.access}</Badge>}
              </>
            ) : status?.streaming ? (
              "Someone is streaming this computer"
            ) : (
              <span className="text-kumo-subtle">No one is connected</span>
            )}
          </Fact>
        </Section>
        <Section title="This computer">
          <Row>
            <Switch
              label="Start with Windows"
              checked={status?.startup ?? false}
              disabled={!status || busy === "startup"}
              onCheckedChange={(enabled) => void setStartup(enabled)}
            />
          </Row>
          <Row>
            <span className="grid min-w-0 flex-1 gap-0.5">
              <span className="text-base text-kumo-default">Diagnostics</span>
              <span className="truncate text-sm text-kumo-subtle selectable">{exported ? `Saved to ${exported}` : "Save a report of this computer's status to a file."}</span>
            </span>
            <Button icon={<FileArrowDownIcon />} loading={busy === "export"} onClick={() => void exportDiagnostics()}>
              Export
            </Button>
          </Row>
        </Section>
        {updates.section}
      </main>
      {updates.dialogs}
      <DashboardDialog
        open={dashboardOpen}
        saved={status?.dashboard ?? null}
        onOpenChange={setDashboardOpen}
        onSaved={setStatus}
      />
      <EditDeviceDialog open={editOpen} device={status?.device ?? null} systemName={status?.systemName ?? ""} onOpenChange={setEditOpen} onSaved={setStatus} />
      <UnpairDialog open={unpairOpen} onOpenChange={setUnpairOpen} busy={busy === "unpair"} offline={!status?.connected} onConfirm={() => void unpair()} />
    </div>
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
