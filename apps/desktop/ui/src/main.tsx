import { Meter } from "@cloudflare/kumo/components/meter";
import { render } from "preact";
import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { CSPProvider } from "@cloudflare/kumo/primitives/csp-provider";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Banner } from "@cloudflare/kumo/components/banner";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { Input } from "@cloudflare/kumo/components/input";
import { InputGroup } from "@cloudflare/kumo/components/input-group";
import { LayerCard } from "@cloudflare/kumo/components/layer-card";
import { Select } from "@cloudflare/kumo/components/select";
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
  LockIcon,
  LockOpenIcon,
  PlugsIcon,
  PlugsConnectedIcon,
  GearIcon,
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
  TerminalWindowIcon,
  type Icon,
} from "@phosphor-icons/react";
import { startListMotion } from "@remote/ui/list-motion";
import { CHANNELS, CHANNEL_INFO, isChannel, parseNotes, type BuildChannel, type Channel, type Inline, type Release, type ReleaseCheck } from "@remote/shared/releases";

/** What the Rust side reports. */
type DeviceType = "desktop" | "laptop" | "server" | "mini-pc" | "monitor" | "tv" | "console" | "tablet" | "phone" | "vm";
type Device = { name: string; type: DeviceType; synced: boolean };
/** What a viewer may do. The dashboard grants it per stream; this computer's allow list narrows it. */
type Permissions = { input: boolean; elevated: boolean; displays: boolean; clipboard: boolean; files: boolean; audio: boolean };
/** This computer's own choices (src/settings.rs). */
type Settings = { lockShortcut?: string | null; autoEngine: boolean; keepInTray: boolean; notifyViewers: boolean; shareHealth: boolean; wakeOthers: boolean; allow: Permissions; updateChannel: Channel };
/** This computer's network adapters and Windows' wake settings, as last read (src/wake.rs). Adapters are null until read. */
type WakeStatus = { adapters: { mac: string; media: "wired" | "wifi" | "other"; ipv4: string; prefix: number; magic: "enabled" | "disabled" | "unsupported" | "unknown"; armed: boolean | null }[] | null; fastStartup: boolean | null };
const powerActions = [["restart", "Allow restart"], ["sleep", "Allow sleep"], ["shutdown", "Allow shut down"]] as const;
type PowerAction = (typeof powerActions)[number][0];
/** The owner's remote terminal (src/terminal.rs). Never anything typed or shown in it. */
type TerminalSettings = { editable: boolean; allowed: boolean; supported: boolean; elevated: boolean; active: { owner: string; since: number } | null };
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
  /** What the active viewer may do, after this computer's limits. */
  permissions?: Permissions | null;
  /** Whether Remote starts with Windows, and whether it then starts in the notification area. */
  startup: boolean;
  startupMinimized: boolean;
  /** The emergency lock, kept after a restart until unlocked here. */
  locked: boolean;
  /** The dashboard link is down on purpose: Disconnect or the lock. */
  held: boolean;
  settings: Settings;
  settingsProblem: string | null;
  /** What this build was made as (src/channel.rs). */
  buildChannel: BuildChannel;
  powerSettings: { editable: boolean; allowed: PowerAction[]; supported: PowerAction[] };
  terminal?: TerminalSettings;
  wake?: WakeStatus;
  engineVersion?: string;
  code: string | null;
  codeExpiresIn: number | null;
  /** The dashboard can confirm this code in the browser (Pair on this device). */
  pairInBrowser?: boolean;
  problem: string | null;
  dashboard: string | null;
  dashboardFixed: boolean;
};

const appWindow = getCurrentWindow();
const isSettings = appWindow.label === "settings";
for (const event of ["contextmenu", "dragstart", "dragover", "drop", "auxclick"]) {
  window.addEventListener(event, e => e.preventDefault(), true);
}
window.addEventListener("click", e => {
  if (e.target instanceof Element && e.target.closest("a[href]")) e.preventDefault();
}, true);
window.addEventListener("wheel", e => {
  if (e.ctrlKey) e.preventDefault();
}, { passive: false, capture: true });
window.addEventListener("keydown", e => {
  const key = e.key.toLowerCase();
  if (["f3", "f5", "f7", "f12", "browserback", "browserforward"].includes(key) ||
      (e.altKey && ["arrowleft", "arrowright"].includes(key)) ||
      ((e.ctrlKey || e.metaKey) && ["r", "p", "f", "g", "u", "s", "o", "j", "i", "0", "=", "+", "-", "_"].includes(key)) ||
      (e.ctrlKey && e.shiftKey && key === "c")) e.preventDefault();
}, true);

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
const NAME_LIMIT = 60;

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
function TitleBar({ paired, keepInTray, buildChannel }: { paired: boolean; keepInTray: boolean; buildChannel?: BuildChannel }) {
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
        Remote{isSettings ? " settings" : buildChannel && (" (" + CHANNEL_INFO[buildChannel].label + ")")}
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
        <Tooltip
          content={keepInTray ? "Close to the notification area" : "Close"}
          render={
            <span className="inline-flex">
              <WindowButton label={keepInTray ? "Close to the notification area" : "Close"} danger icon={<CloseGlyph />} onClick={() => void appWindow.close()} />
            </span>
          }
        />
      </div>
    </header>
  );
}

function Section({ title, children, action }: { title: string; children: ReactNode; action?: ReactNode }) {
  return (
    <section className="grid gap-3">
      <div className="flex min-h-9 items-center justify-between gap-2">
        <Text as="h2" variant="heading">
          {title}
        </Text>
        {action}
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
function DeviceHeading({ device, linked, onEdit }: { device: Device; linked: boolean; onEdit: () => void }) {
  const I = deviceIcon(device.type);
  return (
    <div className="flex min-w-0 flex-1 items-center gap-2.5">
      <I size={24} aria-hidden className="shrink-0 text-kumo-default" />
      <Text as="h1" variant="heading" size="lg" DANGEROUS_className="min-w-0 truncate text-2xl leading-8">
        {device.name}
      </Text>
      <Button variant="ghost" shape="square" size="sm" disabled={linked} aria-label="Edit device" icon={<PencilSimpleIcon />} onClick={onEdit} />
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

// ---------- pairing ----------
// Pairing needs only a code. A dashboard saved from before or found on the local network shows this computer's code
// (src/dashboard.rs). Otherwise the owner enters the code from the dashboard's Add device, which carries its address
// (host[:port]/XXXXX-XXXXX). Every new address is confirmed before the app connects to it. Pair on this device opens
// the dashboard's confirmation page in the browser; the request id behind it stays in Rust.

type PairView = "code" | "find" | "enter" | "trust";

/** host[:port] of an origin, as the confirmation names it. */
const hostOf = (origin: string) => { try { return new URL(origin).host; } catch { return origin; } };

function PairDialog({ open, status, onOpenChange, onStatus }: { open: boolean; status: Status | null; onOpenChange: (open: boolean) => void; onStatus: (s: Status) => void }) {
  const [view, setView] = useState<PairView>("code");
  const [found, setFound] = useState<string[] | null>(null);
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const [origin, setOrigin] = useState<string | null>(null);
  // The confirmation id of the Add device code waiting for its address to be confirmed (src/dashboard.rs). Null when
  // the address came from discovery.
  const [pending, setPending] = useState<string | null>(null);
  const [busy, setBusy] = useState<"pair" | "browser" | "trust" | "check" | null>(null);
  const dashboard = status?.dashboard ?? null;

  const pair = async () => {
    setBusy("pair");
    try {
      onStatus(await atLeast(invoke<Status>("pair")));
    } catch (e) {
      fail("Couldn't get a pairing code", e);
    } finally {
      setBusy(null);
    }
  };

  const find = async () => {
    setView("find");
    setFound(null);
    try {
      setFound(await invoke<string[]>("discover_dashboards"));
    } catch {
      setFound([]);
    }
  };

  // Opening shows the code at once when the dashboard is known, and looks for one when it isn't.
  useEffect(() => {
    if (!open) return;
    setText("");
    setError("");
    setOrigin(null);
    setPending(null);
    if (dashboard) {
      setView("code");
      if (!status?.code && !status?.held) void pair();
    } else void find();
  }, [open]);

  // Paired, by code or in the browser: nothing left to do here.
  useEffect(() => {
    if (open && status?.paired) onOpenChange(false);
  }, [open, status?.paired]);

  const trust = async () => {
    if (!origin) return;
    setBusy("trust");
    if (pending) {
      try {
        onStatus(await invoke<Status>("pair_with_code", { confirmation: pending }));
      } catch (e) {
        setError(message(e));
        setView("enter");
      } finally {
        setBusy(null);
      }
      return;
    }
    try {
      onStatus(await invoke<Status>("set_dashboard", { address: origin }));
      setView("code");
      setBusy(null);
      await pair();
    } catch (e) {
      fail("Couldn't use that dashboard", e);
      setView("find");
      setBusy(null);
    }
  };

  const enter = !status?.paired && (
    <Button variant="ghost" size="sm" className="justify-self-start" onClick={() => { setError(""); setView("enter"); }}>
      Enter a code from the dashboard
    </Button>
  );

  let body: ReactNode;
  if (view === "trust" && origin) {
    body = (
      <>
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Pair with {hostOf(origin)}?</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            After you pair and start Remote, this dashboard can view and control your computer. Continue only if it's yours and you recognize this address.
          </Dialog.Description>
        </div>
        <div className="selectable rounded-lg bg-kumo-recessed px-4 py-3 ring ring-kumo-line">
          <span className="font-mono text-base break-all text-kumo-default">{origin}</span>
        </div>
        {dashboard && dashboard !== origin && <p className="m-0 text-sm text-kumo-subtle">It replaces {dashboard}.</p>}
        <div className="flex justify-end gap-2">
          <Button onClick={() => setView(pending ? "enter" : "find")}>Back</Button>
          <Button variant="primary" loading={busy === "trust"} onClick={() => void trust()}>Pair</Button>
        </div>
      </>
    );
  } else if (view === "find") {
    body = (
      <>
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Pair with your dashboard</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            {found === null ? "Looking for your dashboard on this network…" : found.length ? "Choose your dashboard." : "No dashboard answered on this network."}
          </Dialog.Description>
        </div>
        {found && found.length > 0 && (
          <div className="grid gap-2">
            {found.map(o => (
              <Button key={o} className="justify-start font-mono" onClick={() => { setOrigin(o); setPending(null); setView("trust"); }}>{o}</Button>
            ))}
          </div>
        )}
        {enter}
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button loading={found === null} onClick={() => void find()}>Search again</Button>
        </div>
      </>
    );
  } else if (view === "enter") {
    body = (
      <>
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Enter a code from the dashboard</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">In your dashboard, choose Add device and copy the code it shows.</Dialog.Description>
        </div>
        <form
          id="pairing-code"
          onSubmit={async (e) => {
            e.preventDefault();
            setBusy("check");
            try {
              const checked = await invoke<{ origin: string | null; confirmation: string }>("check_pairing_code", { code: text });
              setError("");
              if (checked.origin) {
                // A code can name any dashboard: confirm its address before connecting.
                setOrigin(checked.origin);
                setPending(checked.confirmation);
                setView("trust");
              } else {
                setBusy("trust");
                onStatus(await invoke<Status>("pair_with_code", { confirmation: checked.confirmation }));
              }
            } catch (err) {
              setError(message(err));
            } finally {
              setBusy(null);
            }
          }}
        >
          <Input
            label="Pairing code"
            placeholder="remote.example.com/XXXXX-XXXXX"
            value={text}
            onChange={(e) => { setText(e.currentTarget.value); setError(""); }}
            required
            autoComplete="off"
            spellCheck={false}
            error={error || undefined}
          />
        </form>
        <div className="flex justify-end gap-2">
          <Button onClick={() => (dashboard ? setView("code") : void find())}>Back</Button>
          <Button variant="primary" type="submit" form="pairing-code" loading={busy === "check" || busy === "trust"}>Continue</Button>
        </div>
      </>
    );
  } else {
    const code = status?.code;
    body = (
      <>
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Pair this computer</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            In the dashboard, choose Add device and enter this code. Or confirm it in your browser.
          </Dialog.Description>
        </div>
        <div className="grid justify-items-center gap-1 rounded-lg bg-kumo-recessed px-4 py-5 ring ring-kumo-line">
          <span className="selectable font-mono text-3xl font-semibold tracking-wider text-kumo-default" aria-label={code ? `Pairing code ${code.split("").join(" ")}` : undefined}>
            {code ?? "     -     "}
          </span>
          <span role="timer" className="text-sm text-kumo-subtle">
            {code ? `Expires in ${clock(status?.codeExpiresIn ?? 0)}` : busy === "pair" ? "Getting a code…" : status?.held ? "Reconnect to pair." : "No code yet."}
          </span>
        </div>
        {dashboard && <p className="m-0 truncate text-sm text-kumo-subtle">Dashboard: {dashboard}</p>}
        {enter}
        <div className="flex flex-wrap justify-end gap-2">
          <Button icon={<ArrowsClockwiseIcon />} disabled={status?.held} loading={busy === "pair"} onClick={() => void pair()}>
            New code
          </Button>
          <Button
            variant="primary"
            icon={<LinkIcon />}
            disabled={!code || !status?.pairInBrowser}
            title={code && !status?.pairInBrowser ? "This dashboard only takes the code" : undefined}
            loading={busy === "browser"}
            onClick={async () => {
              setBusy("browser");
              try {
                await invoke("open_pair_page");
              } catch (e) {
                fail("Couldn't open the dashboard", e);
              } finally {
                setBusy(null);
              }
            }}
          >
            Pair on this device
          </Button>
        </div>
      </>
    );
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="lg" className="grid gap-6 p-8">
        {body}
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
      <span className="flex min-w-0 flex-1 items-center gap-2 text-sm font-medium text-kumo-default" aria-live="polite">
        <span>Paired</span>
      </span>
    );
  if (status?.code)
    return (
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span className="font-mono text-2xl font-semibold text-kumo-default" aria-label={`Pairing code ${status.code.split("").join(" ")}`}>
          {status.code}
        </span>
        <span role="timer" className="text-sm text-kumo-subtle">
          Enter it in Add device. Expires in {clock(status.codeExpiresIn ?? 0)}
        </span>
      </span>
    );
  return (
    <span className="min-w-0 flex-1 truncate text-sm font-medium text-kumo-default" aria-live="polite">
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
          <Dialog.Description className="text-sm text-kumo-subtle">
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
            <span id="icon-label" className="text-sm font-medium text-kumo-default">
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
  if (!blocks.length) return <p className="m-0 text-sm text-kumo-subtle">No notes for this release.</p>;
  return (
    <div className="grid gap-2 text-sm text-kumo-default">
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
 * The shared check, plus whether this build can install the update itself (without it, the release is only shown) and
 * which check it was. An install names that check, so a confirmation never outlives the check it was made from.
 */
type Check = ReleaseCheck & { installable?: boolean; check?: number };

const timeFormat = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

/**
 * The Updates section is always visible: versions, the last check and a refresh button. Notes open when a newer release
 * exists. Installing is offered only when the check says it can be done, and asks first. Nothing is installed otherwise.
 */
function useUpdates(running: boolean, engineVersion: string | undefined, onStatus: (s: Status) => void, report: (title: string, error: unknown) => void, tell: (title: string, description?: string) => void,
  channel: Channel | undefined, buildChannel: BuildChannel | undefined, onChannel: (channel: Channel) => void) {
  const [check, setCheck] = useState<Check | null>(null);
  const [installed, setInstalled] = useState("");
  useEffect(() => { void getVersion().then(setInstalled, () => {}); }, []);
  const [checkedAt, setCheckedAt] = useState<Date | null>(null);
  const [checking, setChecking] = useState(false);
  const [shown, setShown] = useState<Release[]>([]);
  const [logOpen, setLogOpen] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [downgradeOpen, setDowngradeOpen] = useState(false);

  /** A failed check (offline, or a private repository without a token) is shown in the section, which says why. */
  // Only the newest check's answer counts: an earlier one may finish later, for a channel no longer followed.
  const runs = useRef(0);
  const run = async (manual: boolean) => {
    const id = ++runs.current;
    setChecking(true);
    let result: Check;
    try {
      result = await (manual ? atLeast(invoke<Check>("check_update")) : invoke<Check>("check_update"));
    } catch (e) {
      result = { current: "", releases: [], error: message(e) };
    }
    if (id !== runs.current) return;
    setCheck((before) => (result.error && before?.current ? { ...result, current: before.current } : result));
    setCheckedAt(new Date());
    setChecking(false);
    if (!manual) return;
    if (result.error) report("Couldn't check for updates", result.error);
    else if (!result.releases.length) tell("No verified update is available", result.blocked);
  };
  useEffect(() => {
    if (isSettings) return;
    void run(false);
    const timer = setInterval(() => void run(false), CHECK_EVERY_MS);
    return () => clearInterval(timer);
  }, []);
  // A new channel means a new check: the releases it takes differ.
  const firstChannel = useRef(channel);
  useEffect(() => {
    if (isSettings || channel === firstChannel.current) return;
    firstChannel.current = channel;
    // What was offered belonged to the old channel: close any open confirmation, so installing asks again.
    setCheck((before) => (before ? { ...before, installable: false, releases: [], downgrade: undefined } : before));
    setConfirmOpen(false);
    setDowngradeOpen(false);
    void run(false);
  }, [channel]);
  const downgrade = check?.installable ? check.downgrade : undefined;
  useEffect(() => {
    // Keep the last list while the dialogs animate closed, even if a later check clears it.
    setShown(check?.installable ? check.releases : []);
  }, [check]);

  const releases = check?.installable ? check.releases : [];
  const latest = shown[0];
  const error = releases.length ? "" : (check?.error ?? "");
  const installable = check?.installable === true;

  const install = async (target = latest, older = false) => {
    if (!target) return;
    setInstalling(true);
    try {
      onStatus(await atLeast(invoke<Status>("install_update", { version: target.version, downgrade: older, check: check?.check })));
    } catch (e) {
      report("Couldn't update Remote", e);
    } finally {
      setInstalling(false);
      setLogOpen(false);
      setConfirmOpen(false);
      setDowngradeOpen(false);
    }
  };

  const state = error ? (
    <span role="status" className="flex min-w-0 items-start gap-2 text-sm text-kumo-default">
      <span className="flex h-lh items-center">
        <WarningCircleIcon aria-hidden className="text-kumo-warning" />
      </span>
      {error}
    </span>
  ) : releases.length ? (
    <span role="status" className="flex items-center gap-2 text-sm font-medium text-kumo-default">
      <ArrowCircleUpIcon aria-hidden className="text-kumo-brand" />
      {`Remote ${releases[0]!.version} is available`}
    </span>
  ) : check ? (
    <span role="status" className="flex items-center gap-2 text-sm font-medium text-kumo-default">
      {check.blocked ? <WarningCircleIcon aria-hidden className="text-kumo-warning" /> : <CheckCircleIcon aria-hidden className="text-kumo-success" />}
      {check.blocked ?? "No verified update available"}
    </span>
  ) : (
    <span role="status" className="text-sm text-kumo-subtle">
      Checking
    </span>
  );

  const build = buildChannel ?? check?.buildChannel ?? "development";
  const version = installed || check?.current;
  const section = (
    <Section title="Updates">
      <Fact label="Remote">
        <span className="inline-flex flex-wrap items-center gap-2">
          {version ?? <span className="text-kumo-subtle">Unknown</span>}
          <Badge variant={build === "dev" ? "info" : "secondary"}>{CHANNEL_INFO[build].label}</Badge>
        </span>
      </Fact>
      <Fact label="Engine">{engineVersion?.slice(0, 12) || <span className="text-kumo-subtle">Not available</span>}</Fact>
      <Row>
        <div className="grid min-w-0 flex-1 gap-0.5">
          {state}
          <span className="text-sm text-kumo-subtle">{checkedAt ? `Last checked at ${timeFormat.format(checkedAt)}` : "Not checked yet"}</span>
        </div>
        {releases.length > 0 && <Button onClick={() => setLogOpen(true)}>View notes</Button>}
        {!releases.length && downgrade && (
          <Button onClick={() => setDowngradeOpen(true)}>{`Install ${downgrade.version} from ${CHANNEL_INFO[downgrade.channel ?? "stable"].label}`}</Button>
        )}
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
            <Dialog.Description className="text-sm text-kumo-subtle">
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
      <Dialog.Root open={downgradeOpen} onOpenChange={setDowngradeOpen}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{`Install ${downgrade?.version ?? "the older version"}?`}</Dialog.Title>
            <Dialog.Description className="text-sm text-kumo-subtle">
              {`This replaces Remote ${check?.current ?? ""} with an older release from ${CHANNEL_INFO[downgrade?.channel ?? "stable"].label}. Your settings, pairing and history stay. ${running ? "Remote will reset while it installs." : ""}`}
            </Dialog.Description>
          </div>
          <div className="flex justify-end gap-2">
            <Button onClick={() => setDowngradeOpen(false)}>Cancel</Button>
            <Button variant="primary" loading={installing} onClick={() => void install(downgrade, true)}>
              Install
            </Button>
          </div>
        </Dialog>
      </Dialog.Root>
      <Dialog.Root open={confirmOpen} onOpenChange={setConfirmOpen}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{`Update to ${latest?.version ?? "the latest version"}?`}</Dialog.Title>
            <Dialog.Description className="text-sm text-kumo-subtle">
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

  const channelPicker = (
      <Row>
        <Select<Channel>
          label="Update channel"
          className="w-full max-w-80"
          value={channel ?? "stable"}
          disabled={!channel}
          renderValue={(value) => CHANNEL_INFO[value].label}
          description={buildChannel === "development" ? CHANNEL_INFO.development.description : CHANNEL_INFO[channel ?? "stable"].description}
          onValueChange={(value) => isChannel(value) && value !== channel && onChannel(value)}
        >
          {CHANNELS.map((c) => (
            <Select.Option key={c} value={c}>
              <span className="grid gap-0.5 py-0.5">
                <span>{CHANNEL_INFO[c].label}</span>
                <span className="text-sm text-kumo-subtle">{CHANNEL_INFO[c].description}</span>
              </span>
            </Select.Option>
          ))}
        </Select>
      </Row>
  );
  return { section, dialogs, channelPicker };
}

/** A labelled value in a section. */
function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <Row>
      <span className="w-32 shrink-0 text-sm text-kumo-subtle">{label}</span>
      <div className="flex min-w-0 flex-1 items-center gap-2 text-sm text-kumo-default">{children}</div>
    </Row>
  );
}

const percent = (n: number) => Math.min(100, Math.max(0, Math.round(n)));

function SettingRow({ id, label, description, checked, disabled, onChange }: { id: string; label: string; description: string; checked: boolean; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <Row>
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span id={`${id}-label`} className="text-sm text-kumo-default">
          {label}
        </span>
        <span id={`${id}-description`} className="sr-only">
          {description}
        </span>
      </span>
      <Switch aria-labelledby={`${id}-label`} aria-describedby={`${id}-description`} checked={checked} disabled={disabled} onCheckedChange={onChange} />
    </Row>
  );
}

/** The owner's remote terminal. */
function TerminalSection({ status, running, busy, onAllow, onEnd }: { status: Status | null; running: boolean; busy: boolean; onAllow: (on: boolean) => void; onEnd: () => void }) {
  const config = status?.terminal;
  const allowed = config?.allowed ?? false;
  const linked = running || !!status?.connected;
  const hint = !config ? undefined
    : !config.editable ? "Remote couldn't locate its settings."
    : !config.supported ? "Unavailable on this computer."
    : config.elevated ? "Remote is running as administrator, so the terminal is refused. Restart Remote without administrator rights to use it."
    : undefined;
  return (
    <Section title="Remote terminal">
      <Row>
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span id="terminal-allow-label" className="text-sm text-kumo-default">Allow the dashboard owner to open a terminal</span>
          <span id="terminal-allow-description" className="text-sm text-kumo-subtle">
            The owner can run commands as your Windows account.
            {hint && ` ${hint}`}
          </span>
        </span>
        <Switch aria-labelledby="terminal-allow-label" aria-describedby="terminal-allow-description" checked={allowed}
          disabled={busy || !config?.editable || (!allowed && (linked || !config?.supported))}
          onCheckedChange={onAllow} />
      </Row>
      {config?.active && (
        <ActionRow label={`Open now, by ${config.active.owner}`} description={`Since ${new Date(config.active.since * 1000).toLocaleTimeString()}. Nothing typed or shown is recorded.`}>
          <Button variant="destructive" icon={<TerminalWindowIcon />} onClick={onEnd}>
            End terminal
          </Button>
        </ActionRow>
      )}
    </Section>
  );
}

/** A labelled action with its explanation. */
function ActionRow({ label, description, children }: { label: string; description: string; children: ReactNode }) {
  return (
    <Row>
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span className="text-sm text-kumo-default">{label}</span>
        <span className="sr-only">{description}</span>
      </span>
      {children}
    </Row>
  );
}

const WAKE_MEDIA = { wired: "Wired", wifi: "Wi-Fi", other: "Network" } as const;
const WAKE_MAGIC = { enabled: "Wake on Magic Packet on", disabled: "Wake on Magic Packet off", unsupported: "Can't wake on a magic packet", unknown: "Wake setting unknown" } as const;

/** Wake-on-LAN: what this computer reports, and whether it sends wake packets for others (src/wake.rs). */
function WakeSection({ status, running, busy, onChange }: { status: Status | null; running: boolean; busy: boolean; onChange: (on: boolean) => void }) {
  const on = status?.settings.wakeOthers ?? false;
  const wake = status?.wake;
  return (
    <Section title="Wake on LAN">
      <SettingRow
        id="wake-others"
        label="Let this computer wake others on its network"
        description={`The dashboard owner can ask this computer to send a Wake-on-LAN packet to another of their computers on this network. Nothing else is sent, and the emergency lock blocks it.${!on && (running || status?.connected) ? " Disconnect from the dashboard to turn this on." : ""}`}
        checked={on}
        disabled={busy || (!on && (running || !!status?.connected))}
        onChange={onChange}
      />
      <Row>
        <div className="grid min-w-0 flex-1 gap-0.5 text-sm">
          <span>This computer</span>
          {wake?.adapters == null && <span className="text-kumo-subtle">Reading network settings…</span>}
          {wake?.adapters?.length === 0 && <span className="text-kumo-subtle">No wired or Wi-Fi adapter with an IPv4 address is connected.</span>}
          {wake?.adapters?.map(a => (
            <span key={a.mac} className="text-kumo-subtle">
              {WAKE_MEDIA[a.media]} <span className="font-mono text-sm">{a.mac}</span> on {a.ipv4}/{a.prefix} · {WAKE_MAGIC[a.magic]}
              {a.armed === false && " · not allowed to wake the computer"}
            </span>
          ))}
          {wake?.fastStartup && <span className="text-kumo-subtle">Fast Startup is on: after Shut down, many adapters can't wake this computer. Sleep works better.</span>}
        </div>
      </Row>
    </Section>
  );
}

/** The active viewer's permissions in words, most important first. */
function permissionLabels(p: Permissions) {
  return [
    p.input ? (p.elevated ? "Keyboard and mouse, administrator" : "Keyboard and mouse") : "Watch only",
    p.displays && "Displays",
    p.audio && "Sound",
    p.clipboard && "Clipboard",
    p.files && "Files",
  ].filter((x): x is string => !!x);
}

/** Unlocking reopens this computer to the dashboard, so it asks first. */
/** What src/settings.rs `Settings::default()` holds for the Privacy switches. Keep in step with it. */
const privacyDefaults: Pick<Settings, "shareHealth" | "allow"> = {
  shareHealth: true,
  allow: { input: true, elevated: true, displays: true, clipboard: true, files: true, audio: true },
};

function ResetPrivacyDialog({ open, onOpenChange, onConfirm }: { open: boolean; onOpenChange: (open: boolean) => void; onConfirm: () => void }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="base" className="grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Reset privacy settings?</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            Keyboard and mouse, administrator windows, displays, sound and system details go back to their defaults, which allow all of them. Pairing and sign-in are not changed.
          </Dialog.Description>
        </div>
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" onClick={() => { onConfirm(); onOpenChange(false); }}>
            Reset
          </Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

function UnlockDialog({ open, onOpenChange, busy, onConfirm }: { open: boolean; onOpenChange: (open: boolean) => void; busy: boolean; onConfirm: () => void }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="base" className="grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Unlock remote access?</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            Remote reconnects to the dashboard. Viewers can connect again once you select Start.
          </Dialog.Description>
        </div>
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" icon={<LockOpenIcon />} loading={busy} onClick={onConfirm}>
            Unlock
          </Button>
        </div>
      </Dialog>
    </Dialog.Root>
  );
}

/** Clipboard and file transfer switches (src/transfer.rs). */
type TransferPolicy = { clipboardIn: boolean; clipboardOut: boolean; filesIn: boolean; filesOut: boolean };
type TransferStatus = {
  policy: TransferPolicy;
  inbox: string;
  effective: TransferPolicy;
  active: { name: string; size: number; bytes: number; incoming: boolean; waiting: boolean } | null;
  recent: [number, string][];
};
const sizeText = (bytes: number) => (bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`);

type VirtualDisplay = {
  state: "missing" | "unavailable" | "off" | "on";
  mode: string | null;
  savedMode: string;
  modes: string[];
  dashboard: boolean;
  supported: boolean;
};
const modeLabel = (mode: string) => mode.replace("x", " × ").replace("@", " at ") + " Hz";

/** The virtual display (src/virtual_display.rs). Minimal for now: a switch, the mode and the dashboard opt-in. */
function VirtualDisplaySection({ linked }: { linked: boolean }) {
  const [vd, setVd] = useState<VirtualDisplay | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    const read = () => void invoke<VirtualDisplay>("virtual_display_status").then(setVd, () => {});
    read();
    const timer = setInterval(read, 3000);
    return () => clearInterval(timer);
  }, []);
  const run = async (command: string, failure: string, args?: Record<string, unknown>) => {
    setBusy(true);
    try {
      setVd(await invoke<VirtualDisplay>(command, args));
    } catch (e) {
      fail(failure, e);
    } finally {
      setBusy(false);
    }
  };
  if (!vd?.supported) return null;
  const on = vd.state === "on";
  const usable = on || vd.state === "off";
  const mode = vd.mode ?? vd.savedMode;
  return (
    <Section title="Virtual display">
      {vd.state === "missing" ? (
        <Row>
          <p className="text-sm text-kumo-subtle">
            The virtual display driver isn't installed. Run the Remote installer again to add it. Windows asks for permission.
          </p>
        </Row>
      ) : (
        <>
          {!usable && <Row><p className="text-sm text-kumo-subtle">Windows hasn't started the driver. Restart this computer.</p></Row>}
          <SettingRow id="virtual-display-on" label="Virtual display" description={on ? `On at ${modeLabel(mode)}.` : "Off."}
            checked={on} disabled={busy || !usable} onChange={(next) => void run("set_virtual_display", "Couldn't change the virtual display", { on: next, mode: null })} />
          <Row>
            <Select<string>
              label="Resolution and refresh rate"
              className="w-full max-w-80"
              value={mode}
              disabled={busy || !usable}
              renderValue={modeLabel}
              onValueChange={(value) => typeof value === "string" && value !== mode && void run("set_virtual_display", "Couldn't change the virtual display", { on, mode: value })}
            >
              {vd.modes.map((m) => <Select.Option key={m} value={m}>{modeLabel(m)}</Select.Option>)}
            </Select>
          </Row>
          <SettingRow id="virtual-display-dashboard" label="Let the dashboard switch it"
            description="During a session the dashboard owner can turn it on or off from the display list, when the stream may switch displays. The emergency lock blocks this."
            checked={vd.dashboard} disabled={busy || (!vd.dashboard && linked)}
            onChange={(enabled) => void run("set_virtual_display_dashboard", "Couldn't save the setting", { enabled })} />
        </>
      )}
    </Section>
  );
}

function TransferSection({ locked }: { locked: boolean }) {
  const [transfer, setTransfer] = useState<TransferStatus | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    const read = () => void invoke<TransferStatus>("transfer_status").then(setTransfer, () => {});
    read();
    const timer = setInterval(read, 1000);
    return () => clearInterval(timer);
  }, []);
  const run = async (command: string, failure: string, args?: Record<string, unknown>) => {
    setBusy(true);
    try {
      setTransfer(await invoke<TransferStatus>(command, args));
    } catch (e) {
      fail(failure, e);
    } finally {
      setBusy(false);
    }
  };
  const change = (part: Partial<TransferPolicy>) => transfer && void run("set_transfer_policy", "Couldn't save the setting", { policy: { ...transfer.policy, ...part } });
  const active = transfer?.active;
  const rows = [
    ["clipboard-in", "Let viewers replace the clipboard", "A viewer can set the text on this computer's clipboard. It stays out of clipboard history.", "clipboardIn"],
    ["clipboard-out", "Let viewers read the clipboard", "A viewer can copy the text on this computer's clipboard, unless an app marked it private.", "clipboardOut"],
    ["files-in", "Let viewers send files here", "Files arrive in the Remote folder inside Downloads, never replace a file, and are never opened.", "filesIn"],
    ["files-out", "Let me send files to viewers", "You choose each file in a Windows dialog and the viewer accepts it.", "filesOut"],
  ] as const;
  return (
    <Section title="Clipboard and files">
      <Row>
        <p className="text-sm text-kumo-subtle">
          {transfer && "Received files: " + transfer.inbox}
        </p>
      </Row>
      {rows.map(([id, label, description, key]) => (
        <SettingRow key={id} id={id} label={label} description={description} checked={transfer?.policy[key] ?? false} disabled={!transfer || busy} onChange={(on) => change({ [key]: on })} />
      ))}
      {transfer?.effective.filesOut && !active && !locked && (
        <ActionRow label="Send a file" description="Pick one file to offer to the person viewing this computer.">
          <Button icon={<ArrowCircleUpIcon />} disabled={busy} onClick={() => void run("send_file", "Couldn't send the file")}>
            Choose a file
          </Button>
        </ActionRow>
      )}
      {active && (
        <Row>
          <div className="grid w-full gap-1.5">
            <Meter label={`${active.incoming ? "Receiving" : active.waiting ? "Waiting for the viewer to accept" : "Sending"} ${active.name}`} value={active.size ? percent((active.bytes / active.size) * 100) : 0} />
            <div className="flex items-center justify-between gap-2">
              <span className="text-sm text-kumo-subtle">{sizeText(active.bytes)} of {sizeText(active.size)}</span>
              <Button variant="destructive" disabled={busy} onClick={() => void run("cancel_transfer", "Couldn't cancel the transfer")}>
                Cancel transfer
              </Button>
            </div>
          </div>
        </Row>
      )}
      {transfer?.recent.slice(0, 5).map(([at, text]) => (
        <Row key={`${at}-${text}`}>
          <span className="min-w-0 flex-1 text-sm text-kumo-default">{text}</span>
          <span className="text-sm text-kumo-subtle">{new Date(at * 1000).toLocaleTimeString()}</span>
        </Row>
      ))}
    </Section>
  );
}

function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const refresh = () => invoke<Status>("status").then(setStatus, () => {});
  useEffect(() => {
    const timer = setInterval(() => void refresh(), 1000);
    return () => clearInterval(timer);
  }, []);
  const [busy, setBusy] = useState<"power" | "pair" | "unpair" | "startup" | "export" | "link" | "lock" | "settings" | null>(null);
  const [unlockOpen, setUnlockOpen] = useState(false);
  const [resetPrivacyOpen, setResetPrivacyOpen] = useState(false);
  const [editOpen, setEditOpen] = useState(false);
  const [dashboardOpen, setDashboardOpen] = useState(false);
  const [unpairOpen, setUnpairOpen] = useState(false);
  const [exported, setExported] = useState<string | null>(null);

  useEffect(() => {
    invoke<Status>("status").then(setStatus, (e) => fail("Couldn't read this computer's status", e));
  }, []);

  const running = status?.running ?? false;
  const updates = useUpdates(running, status?.engineVersion, setStatus, fail, tell, status?.settings.updateChannel, status?.buildChannel,
    (updateChannel) => saveSettings({ updateChannel }));

  // Said here as well as in Windows notifications, for when the window is open.
  const streamingBefore = useRef<boolean | null>(null);
  useEffect(() => {
    if (!status) return;
    const was = streamingBefore.current;
    streamingBefore.current = status.streaming;
    if (was === null || was === status.streaming) return;
    if (status.streaming) tell("Someone is viewing this computer", status.viewer ? `${status.viewer} connected.` : undefined);
    else tell("Viewing ended", "No one is viewing this computer now.");
  }, [status?.streaming]);

  /** Runs a command that answers with the new status, with the busy state and a failure notice. */
  const act = async (kind: NonNullable<typeof busy>, command: string, failure: string, args?: Record<string, unknown>, success?: string) => {
    setBusy(kind);
    try {
      setStatus(await atLeast(invoke<Status>(command, args)));
      if (success) tell(success);
      return true;
    } catch (e) {
      fail(failure, e);
      await refresh();
      return false;
    } finally {
      setBusy(null);
    }
  };

  /** Locking is immediate: no confirmation, no minimum spinner. */
  const lock = async () => {
    setBusy("lock");
    try {
      setStatus(await invoke<Status>("lock"));
      tell("Emergency lock is on", "Remote disconnected and won't connect again until you unlock it here.");
    } catch (e) {
      // The lock is on for this run even when it couldn't be saved. The status says so.
      fail("The lock is on, but wasn't saved", e);
      await refresh();
    } finally {
      setBusy(null);
    }
  };

  const unlock = async () => {
    if (await act("lock", "unlock", "Couldn't unlock", undefined, "Emergency lock is off")) setUnlockOpen(false);
  };

  const saveSettings = (change: Partial<Settings>) => {
    if (!status) return;
    void act("settings", "save_settings", "Couldn't save the setting", { settings: { ...status.settings, ...change } });
  };
  const allow = (change: Partial<Permissions>) => status && saveSettings({ allow: { ...status.settings.allow, ...change } });
  const allowPower = (action: PowerAction, enabled: boolean) => {
    void act("settings", "set_power_permission", "Couldn't save the power setting", { action, enabled });
  };

  const allowTerminal = (enabled: boolean) => {
    void act("settings", "set_terminal_permission", "Couldn't save the terminal setting", { enabled },
      enabled ? undefined : "Remote terminal turned off");
  };
  const endTerminal = () => {
    void invoke<Status>("end_terminal").then(next => { setStatus(next); tell("Terminal ended"); }, e => fail("Couldn't end the terminal", e));
  };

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
      await invoke("set_startup", { enabled, minimized: status?.startupMinimized ?? false });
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

  const engine = status?.locked ? "Locked" : !running ? "Stopped" : !status?.connected ? "Waiting for dashboard" : status.streaming ? "Streaming" : "Ready";
  const settings = status?.settings;
  const linked = running || !!status?.connected;
  const settingsBusy = !status || linked || busy === "settings";
  const [shortcut, setShortcut] = useState<string | undefined>();
  const savedShortcut = settings?.lockShortcut ?? "";

  return (
    <div className="flex h-full flex-col">
      <TitleBar paired={!!status?.paired} keepInTray={!isSettings && (status?.settings.keepInTray ?? true)} buildChannel={status?.buildChannel} />
      {isSettings && linked && <p role="status" className="border-b border-kumo-line px-8 py-3 text-sm text-kumo-default">Read-only. Disconnect from the dashboard to change settings.</p>}
      <main className="grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pt-6 pb-8">
        {status?.locked && (
          <Banner
            variant="error"
            icon={<LockIcon />}
            title="Emergency lock is on"
            description="Remote won't connect to the dashboard, stream or pair until you unlock it here. It stays on after a restart."
            action={
              <Banner.Action variant="secondary" icon={<LockOpenIcon />} onClick={() => setUnlockOpen(true)}>
                Unlock
              </Banner.Action>
            }
          />
        )}
        {status?.terminal?.active && (
          <Banner
            variant="alert"
            icon={<TerminalWindowIcon />}
            title={`${status.terminal.active.owner} has a terminal open on this computer`}
            description="It can do anything your Windows account can. End it to close the shell and everything started in it."
            action={
              <Banner.Action variant="primary" icon={<TerminalWindowIcon />} onClick={endTerminal}>
                End terminal
              </Banner.Action>
            }
          />
        )}
        {!isSettings && <>
        <div className="flex min-h-9 items-center gap-2">
          {status && <DeviceHeading linked={linked} device={status.device} onEdit={() => setEditOpen(true)} />}
          {status &&
            (running ? (
              <Button variant="destructive" icon={<PowerIcon />} loading={busy === "power"} onClick={power}>
                Stop
              </Button>
            ) : (
              <Button variant="primary" disabled={!status.connected || !status.paired || status.locked} title={status.locked ? "Unlock first" : !status.connected ? "Connect to a paired dashboard first" : undefined} icon={<PowerIcon />} loading={busy === "power"} onClick={power}>
                Start
              </Button>
            ))}
          <Button shape="square" aria-label="Settings" title="Settings" icon={<GearIcon />}
            onClick={() => void invoke("open_settings").catch(e => fail("Couldn't open settings", e))} />
        </div>
        <Section title="Health">
          <Row>
            <Badge variant={status?.connected ? "primary" : "secondary"}>{status?.connected ? "Connected" : "Disconnected"}</Badge>
            <span role="status" className="truncate text-sm">{engine}{status?.viewer && " ? " + status.viewer}</span>
            {status?.permissions && <span className="truncate text-sm text-kumo-subtle">{permissionLabels(status.permissions).join(", ")}</span>}
          </Row>
        </Section>
        <Section title="Pair">
          <Row>
            <span className="min-w-0 flex-1 truncate text-sm text-kumo-default">{status?.dashboard ?? <span className="text-kumo-subtle">Not set</span>}</span>
          </Row>
          <Row>
            <PairingStatus status={status} />
            {status?.paired ? (
              <Button variant="destructive" icon={<LinkBreakIcon />} onClick={() => setUnpairOpen(true)}>
                Unpair
              </Button>
            ) : status ? (
              <>
                {status.code && <CopyButton text={status.code} label="Copy" onFail={fail} />}
                <Button variant={status.code ? "secondary" : "primary"} disabled={status.held} title={status.locked ? "Unlock first" : status.held ? "Reconnect first" : undefined} icon={<LinkIcon />} onClick={() => setDashboardOpen(true)}>
                  {status.code ? "Show code" : "Pair"}
                </Button>
              </>
            ) : null}
          </Row>
          {status?.problem && (
            <Row>
              <span role="status" className="flex min-w-0 flex-1 items-start gap-2 text-sm text-kumo-default">
                <span className="flex h-lh items-center"><WarningCircleIcon aria-hidden className="text-kumo-warning" /></span>
                {status.problem}
              </span>
            </Row>
          )}
        </Section>
        <Section title="Access">
          <ActionRow
            label="Dashboard link"
            description={
              status?.locked
                ? "The emergency lock keeps Remote disconnected."
                : status?.held
                  ? "No one can connect until you reconnect. Restarting Remote also reconnects."
                  : "Ends any stream and drops the dashboard connection at once."
            }
          >
            {status?.held && !status.locked ? (
              <Button icon={<PlugsConnectedIcon />} loading={busy === "link"} onClick={() => void act("link", "reconnect", "Couldn't reconnect")}>
                Reconnect
              </Button>
            ) : (
              <Button icon={<PlugsIcon />} disabled={!status?.dashboard || status.locked} loading={busy === "link"} onClick={() => void act("link", "disconnect", "Couldn't disconnect")}>
                Disconnect
              </Button>
            )}
          </ActionRow>
          <ActionRow label="Emergency lock" description="Ends any stream and blocks the dashboard connection, streams and pairing until you unlock it here. It stays on after a restart.">
            {status?.locked ? (
              <Button icon={<LockOpenIcon />} onClick={() => setUnlockOpen(true)}>
                Unlock
              </Button>
            ) : (
              <Button variant="destructive" icon={<LockIcon />} disabled={!status} loading={busy === "lock"} onClick={() => void lock()}>
                Lock
              </Button>
            )}
          </ActionRow>
        </Section>
        {updates.section}
        </>}
        {isSettings && <>
        <fieldset disabled={linked || !status} className="grid min-w-0 gap-5 disabled:opacity-75">
        <Section title="Access">
          <SettingRow
            id="auto-engine"
            label="Start automatically"
            description="Accept viewers as soon as the dashboard confirms this paired computer after Remote starts. Never while locked or disconnected."
            checked={settings?.autoEngine ?? false}
            disabled={settingsBusy}
            onChange={(autoEngine) => saveSettings({ autoEngine })}
          />
          <SettingRow
            id="notify"
            label="Notify me when someone connects"
            description="Shows a Windows notification when a stream starts or ends. Remote always shows active viewers here and in the notification area."
            checked={settings?.notifyViewers ?? true}
            disabled={settingsBusy}
            onChange={(notifyViewers) => saveSettings({ notifyViewers })}
          />
          <Row>
            <Input label="Emergency lock shortcut" placeholder="Ctrl+Alt+Shift+L" value={shortcut ?? savedShortcut}
              onChange={e => setShortcut(e.currentTarget.value)} />
            <Button disabled={settingsBusy || (shortcut ?? savedShortcut) === savedShortcut}
              onClick={() => saveSettings({ lockShortcut: shortcut?.trim() || null })}>Save</Button>
          </Row>
        </Section>
        <Section title="This computer">
          {updates.channelPicker}
          <SettingRow
            id="startup"
            label="Start with Windows"
            description="Remote starts when you sign in to Windows."
            checked={status?.startup ?? false}
            disabled={!status || busy === "startup"}
            onChange={(enabled) => void setStartup(enabled)}
          />
          <SettingRow
            id="start-minimized"
            label="Start in the notification area"
            description="When Windows starts Remote, it opens without its window."
            checked={status?.startupMinimized ?? false}
            disabled={!status?.startup || busy === "startup"}
            onChange={(minimized) => {
              setBusy("startup");
              invoke("set_startup", { enabled: true, minimized })
                .then(refresh, (e) => fail("Couldn't change startup", e))
                .finally(() => setBusy(null));
            }}
          />
          <SettingRow
            id="keep-in-tray"
            label="Keep running when closed"
            description="Keep Remote in the notification area."
            checked={settings?.keepInTray ?? true}
            disabled={settingsBusy}
            onChange={(keepInTray) => saveSettings({ keepInTray })}
          />
          <Row>
            <span className="grid min-w-0 flex-1 gap-0.5">
              <span className="text-sm text-kumo-default">Diagnostics</span>
              <span className="truncate text-sm text-kumo-subtle selectable">{exported ? `Saved to ${exported}` : ""}</span>
            </span>
            <Button icon={<FileArrowDownIcon />} loading={busy === "export"} onClick={() => void exportDiagnostics()}>
              Export
            </Button>
          </Row>
        </Section>
        <Section title="Privacy" action={
          <Button variant="ghost" size="sm" aria-label="Reset Privacy section to defaults" disabled={settingsBusy || !settings || running || !!status?.connected || (settings.shareHealth === privacyDefaults.shareHealth && (Object.keys(privacyDefaults.allow) as (keyof Permissions)[]).every(k => settings.allow[k] === privacyDefaults.allow[k]))}
            onClick={() => setResetPrivacyOpen(true)}>
            Reset section
          </Button>
        }>
          {status?.settingsProblem && (
            <Row>
              <span role="status" className="flex min-w-0 flex-1 items-start gap-2 text-sm text-kumo-default">
                <span className="flex h-lh items-center"><WarningCircleIcon aria-hidden className="text-kumo-warning" /></span>
                {status.settingsProblem}
              </span>
            </Row>
          )}
          <SettingRow
            id="allow-input"
            label="Allow keyboard and mouse"
            description="Off means every viewer can only watch, whatever the dashboard allows."
            checked={settings?.allow.input ?? false}
            disabled={settingsBusy}
            onChange={(input) => allow({ input })}
          />
          <SettingRow
            id="allow-elevated"
            label="Allow administrator windows"
            description="Input in elevated apps, sign-in prompts and Ctrl+Alt+Del. Needs keyboard and mouse."
            checked={(settings?.allow.elevated ?? false) && (settings?.allow.input ?? false)}
            disabled={settingsBusy || !settings?.allow.input}
            onChange={(elevated) => allow({ elevated })}
          />
          <SettingRow
            id="allow-displays"
            label="Allow switching displays"
            description="Viewers can move between this computer's displays during a stream."
            checked={settings?.allow.displays ?? false}
            disabled={settingsBusy}
            onChange={(displays) => allow({ displays })}
          />
          <SettingRow
            id="allow-audio"
            label="Allow sound"
            description="Viewers hear this computer's sound."
            checked={settings?.allow.audio ?? false}
            disabled={settingsBusy}
            onChange={(audio) => allow({ audio })}
          />
          <SettingRow
            id="share-health"
            label="Share system details"
            description="CPU and memory load, app uptime, the Windows edition, hardware and the network adapter used to wake this computer, in the dashboard. Off sends only what streaming needs: uptime, displays and the app version."
            checked={settings?.shareHealth ?? false}
            disabled={settingsBusy}
            onChange={(shareHealth) => saveSettings({ shareHealth })}
          />
        </Section>
        <Section title="Remote power">
          {status?.powerSettings?.editable === false && <Row>Remote couldn't locate its settings.</Row>}
          {powerActions.map(([action, label]) => {
            const config = status?.powerSettings;
            const allowed = config?.allowed.includes(action) ?? false;
            const supported = config?.supported.includes(action) ?? false;
            const unavailable = config && !supported;
            return (
              <Row key={action}>
                <div className="grid min-w-0 flex-1 gap-0.5 text-sm">
                  <span id={`power-${action}-label`}>{label}</span>
                  {unavailable && <span id={`power-${action}-hint`} className="text-kumo-subtle">Unavailable on this computer</span>}
                </div>
                <Switch aria-labelledby={`power-${action}-label`} aria-describedby={unavailable ? `power-${action}-hint` : undefined}
                  checked={allowed} disabled={settingsBusy || !config?.editable || (!allowed && (running || status?.connected || !supported))}
                  onCheckedChange={enabled => allowPower(action, enabled)} />
              </Row>
            );
          })}
        </Section>
        <WakeSection status={status} running={running} busy={settingsBusy} onChange={wakeOthers => saveSettings({ wakeOthers })} />
        <TerminalSection status={status} running={running} busy={settingsBusy} onAllow={allowTerminal} onEnd={endTerminal} />
        <TransferSection locked={status?.locked ?? false} />
        <VirtualDisplaySection linked={linked} />
        </fieldset>
        </>}
      </main>
      {updates.dialogs}
      <PairDialog open={dashboardOpen} status={status} onOpenChange={setDashboardOpen} onStatus={setStatus} />
      <EditDeviceDialog open={editOpen} device={status?.device ?? null} systemName={status?.systemName ?? ""} onOpenChange={setEditOpen} onSaved={setStatus} />
      <ResetPrivacyDialog open={resetPrivacyOpen} onOpenChange={setResetPrivacyOpen} onConfirm={() => saveSettings(privacyDefaults)} />
      <UnlockDialog open={unlockOpen} onOpenChange={setUnlockOpen} busy={busy === "lock"} onConfirm={() => void unlock()} />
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
