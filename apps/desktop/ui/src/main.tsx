import { GetHelp, type SupportLink } from "./support";
import { render } from "preact";
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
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
import { Radio } from "@cloudflare/kumo/components/radio";
import { Switch } from "@cloudflare/kumo/components/switch";
import { Toasty, createKumoToastManager } from "@cloudflare/kumo/components/toast";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip, TooltipProvider } from "@cloudflare/kumo/components/tooltip";
import {
  ArrowCircleUpIcon,
  ArrowCounterClockwiseIcon,
  ArrowClockwiseIcon,
  CheckCircleIcon,
  CheckIcon,
  CopyIcon,
  LinkBreakIcon,
  LockIcon,
  LockOpenIcon,
  GearSixIcon,
  CloudIcon,
  CpuIcon,
  DesktopIcon,
  DeviceMobileIcon,
  DeviceTabletIcon,
  DownloadSimpleIcon,
  GameControllerIcon,
  WarningCircleIcon,
  HardDrivesIcon,
  ArrowLeftIcon,
  LaptopIcon,
  LinkIcon,
  MinusCircleIcon,
  ShieldWarningIcon,
  MonitorIcon,
  PencilSimpleIcon,
  PlayIcon,
  StopCircleIcon,
  TelevisionSimpleIcon,
  TerminalWindowIcon,
  XCircleIcon,
  type Icon,
} from "@phosphor-icons/react";
import { startListMotion } from "@remote/ui/list-motion";
import { CHANNELS, CHANNEL_INFO, parseNotes, type BuildChannel, type Channel, type Inline, type Release, type ReleaseCheck } from "@remote/shared/releases";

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
  setupComplete: boolean;
  connected: boolean;
  paired: boolean;
  streaming: boolean;
  /** Who is streaming, and what they may do. */
  viewer?: string;
  /** Whether Remote Host starts with Windows, and whether it then starts in the notification area. */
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
  /** What people may do here at most (src/level.rs), and what an administrator saved, applied at the next launch. */
  level: Level;
  levelSaved: Level;
  /** A remote-host:// pairing link waits for take_pair_link. */
  pendingLink: boolean;
  /** A short form of the dashboard's certificate pin, to compare with Add device's (src/tls.rs). */
  dashboardFingerprint?: string | null;
  /** What the level turned off that this user had on, until dismissed (src/level.rs). */
  levelNotice?: string[];
};
type Level = "view" | "control" | "administrative";
const levels: { value: Level; label: string; hint: string }[] = [
  { value: "view", label: "View only", hint: "People can watch the screen. No keyboard, mouse, file changes, terminal or power actions." },
  { value: "control", label: "Control", hint: "Keyboard, mouse, clipboard and files as allowed in Settings. No administrator windows or terminal." },
  { value: "administrative", label: "Administrative", hint: "Also administrator windows, Ctrl+Alt+Del and the remote terminal, when allowed in Settings." },
];
const levelLabel = (level: Level | undefined) => levels.find(l => l.value === level)?.label ?? "Control";
/** A pairing link checked by Rust and waiting for "Pair with <host>?" (src/deeplink.rs). */
type PairLink = { origin: string; confirmation: string; pinned: boolean; fingerprint?: string | null };
/** One result of Run tests (src/checks.rs). */
type TestResult = { id: string; area: string; title: string; status: "pass" | "warn" | "fail" | "skip"; detail: string;
  fix?: { id: string; label: string; needsConfirmation: boolean; needsAdmin: boolean } };
/** The start of src/bridge.rs UNTRUSTED: this dashboard on this network needs the code from its Add device. */
const UNTRUSTED = "Windows doesn't trust this dashboard's certificate. If it runs on this network";

const appWindow = getCurrentWindow();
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
        {buildChannel === "dev" ? "Remote Host (Dev)" : "Remote Host"}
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
    <section className="grid grid-cols-1 gap-2">
      <div className="flex min-h-7 items-end justify-between gap-2">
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
  return <div className="flex min-h-12 items-center gap-4 border-t border-kumo-hairline px-4 py-2.5 first:border-t-0">{children}</div>;
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <Row>
      <span className="w-32 shrink-0 text-sm text-kumo-subtle">{label}</span>
      <div className="flex min-w-0 flex-1 items-center gap-2 text-sm">{children}</div>
    </Row>
  );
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
const PAIR_ATTEMPTS = 3;

/** host[:port] of an origin, as the confirmation names it. */
const hostOf = (origin: string) => { try { return new URL(origin).host; } catch { return origin; } };

function PairDialog({ open, status, link, onOpenChange, onStatus }: { open: boolean; status: Status | null; link: PairLink | null; onOpenChange: (open: boolean) => void; onStatus: (s: Status) => void }) {
  const [view, setView] = useState<PairView>("code");
  const [found, setFound] = useState<string[] | null>(null);
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const [wrongCodes, setWrongCodes] = useState(0);
  const [origin, setOrigin] = useState<string | null>(null);
  // The confirmation id of the Add device code waiting for its address to be confirmed (src/dashboard.rs). Null when
  // the address came from discovery.
  const [pending, setPending] = useState<string | null>(null);
  const [busy, setBusy] = useState<"pair" | "browser" | "trust" | "check" | null>(null);
  // The confirmation came from a link that carries the dashboard's certificate pin.
  const [pinned, setPinned] = useState(false);
  // This dashboard uses its own certificate: only the code from its Add device pairs.
  const [ownCertificate, setOwnCertificate] = useState(false);
  const dashboard = status?.dashboard ?? null;
  const exhausted = wrongCodes >= PAIR_ATTEMPTS;
  const pairingError = (error: unknown) => {
    const detail = message(error);
    // This is the rejection reported by the dashboard through bridge.rs.
    if (detail.startsWith("That code is wrong, used or expired.")) setWrongCodes(n => n + 1);
    setError(detail);
  };

  const pair = async () => {
    setBusy("pair");
    try {
      onStatus(await atLeast(invoke<Status>("pair")));
    } catch (e) {
      // A dashboard with its own certificate can't show this computer a code: its Add device code pairs instead.
      if (message(e).startsWith(UNTRUSTED)) {
        setOwnCertificate(true);
        setError("");
        setView("enter");
      } else fail("Couldn't get a pairing code", e);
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
    setWrongCodes(0);
    setOrigin(null);
    setPending(null);
    setPinned(false);
    setOwnCertificate(false);
    if (link) {
      setOrigin(link.origin);
      setPending(link.confirmation);
      setPinned(link.pinned);
      setView("trust");
    } else if (dashboard) {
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
        pairingError(e);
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
            Pair only with a dashboard you trust. It can control this computer when Remote Host starts.
          </Dialog.Description>
        </div>
        <div className="selectable rounded-lg bg-kumo-recessed px-4 py-3 ring ring-kumo-line">
          <span className="font-mono text-base break-all text-kumo-default">{origin}</span>
        </div>
        {pinned && (
          <div className="grid gap-1.5 text-sm text-kumo-subtle">
            <p className="m-0">Only continue if you just chose Open in Remote Host in Add device. Any web page can open a pairing link.</p>
            {link?.fingerprint && (
              <p className="m-0">
                Certificate fingerprint <span className="selectable font-mono text-kumo-default">{link.fingerprint}</span>. It should match the one under the code in Add device.
              </p>
            )}
          </div>
        )}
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
          <Dialog.Description className="text-sm text-kumo-subtle">
            {ownCertificate ? "This dashboard uses its own certificate. Open Add device in the dashboard and enter its code here, or use Open in Remote Host there." : "Copy the code from Add device in your dashboard."}
          </Dialog.Description>
        </div>
        <form
          id="pairing-code"
          onSubmit={async (e) => {
            e.preventDefault();
            if (exhausted || busy) return;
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
              pairingError(err);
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
            disabled={exhausted}
            autoComplete="off"
            spellCheck={false}
            error={exhausted ? "No attempts left. Get a new code and reopen pairing." : error || undefined}
          />
        </form>
        <div role="status" className="flex gap-1.5">
          <span className="sr-only">{Math.max(0, PAIR_ATTEMPTS - wrongCodes)} of {PAIR_ATTEMPTS} attempts left</span>
          {Array.from({ length: PAIR_ATTEMPTS }, (_, i) => (
            <span key={i} aria-hidden className={`size-1.5 rounded-full ${i < wrongCodes ? "bg-kumo-danger" : "bg-kumo-line"}`} />
          ))}
        </div>
        <div className="flex justify-end gap-2">
          <Button onClick={() => (dashboard && !ownCertificate ? setView("code") : void find())}>Back</Button>
          <Button variant="primary" type="submit" form="pairing-code" disabled={exhausted} loading={busy === "check" || busy === "trust"}>Continue</Button>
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
            Enter this code under Add device in the dashboard.
          </Dialog.Description>
        </div>
        <div className="grid justify-items-center gap-1 rounded-lg bg-kumo-recessed px-4 py-5 ring ring-kumo-line">
          <span className="selectable font-mono text-3xl font-semibold text-kumo-default" aria-label={code ? `Pairing code ${code.split("").join(" ")}` : undefined}>
            {code ?? "     -     "}
          </span>
          <span role="timer" className="text-sm text-kumo-subtle">
            {code ? `Expires in ${clock(status?.codeExpiresIn ?? 0)}` : busy === "pair" ? "Getting a code…" : status?.held ? "Reconnect to pair." : "No code yet."}
          </span>
        </div>
        {dashboard && <p className="m-0 truncate text-sm text-kumo-subtle">{dashboard}</p>}
        {enter}
        <div className="flex flex-wrap justify-end gap-2">
          <Button icon={<ArrowClockwiseIcon />} disabled={status?.held} loading={busy === "pair"} onClick={() => void pair()}>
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
      <Dialog size="lg" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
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

function UnpairDialog({ open, onOpenChange, busy, offline, onConfirm }: { open: boolean; onOpenChange: (open: boolean) => void; busy: boolean; offline: boolean; onConfirm: () => void }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="base" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Unpair this computer?</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            {offline
              ? "This computer will unpair now and notify the dashboard when it is reachable."
              : "This dashboard will lose access to this computer."}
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
      <Dialog size="lg" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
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
  channel: Channel | undefined, buildChannel: BuildChannel | undefined) {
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
    void run(false);
    const timer = setInterval(() => void run(false), CHECK_EVERY_MS);
    return () => clearInterval(timer);
  }, []);
  // A new channel means a new check: the releases it takes differ.
  const firstChannel = useRef(channel);
  useEffect(() => {
    if (channel === firstChannel.current) return;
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
      report("Couldn't update Remote Host", e);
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
      {`Remote Host ${releases[0]!.version} is available`}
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
      <Fact label="Remote Host">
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
          render={<Button variant="secondary" shape="square" aria-label="Check for updates" icon={<ArrowClockwiseIcon />} loading={checking} disabled={checking} onClick={() => void run(true)} />}
        />
      </Row>
    </Section>
  );

  const dialogs = (
    <>
      <Dialog.Root open={logOpen} onOpenChange={setLogOpen}>
        <Dialog size="lg" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Update available</Dialog.Title>
          {latest && <Dialog.Description className="text-sm text-kumo-subtle">Remote Host {latest.version} is available.</Dialog.Description>}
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
        <Dialog size="base" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{`Install ${downgrade?.version ?? "the older version"}?`}</Dialog.Title>
            <Dialog.Description className="text-sm text-kumo-subtle">
              Remote Host will install an older version and keep your settings. {running && "The host will restart."}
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
        <Dialog size="base" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{`Update to ${latest?.version ?? "the latest version"}?`}</Dialog.Title>
            {running && <Dialog.Description className="text-sm text-kumo-subtle">The host will restart.</Dialog.Description>}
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

function SettingRow({ id, label, hint, checked, disabled, onChange }: { id: string; label: string; hint?: string; checked: boolean; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <Row>
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span id={`${id}-label`} className="text-sm">{label}</span>
        {hint && <span id={`${id}-hint`} className="text-sm text-kumo-subtle">{hint}</span>}
      </span>
      <Switch aria-labelledby={`${id}-label`} aria-describedby={hint ? `${id}-hint` : undefined} checked={checked} disabled={disabled} onCheckedChange={onChange} />
    </Row>
  );
}

const terminalHint = "The dashboard owner can run commands as your Windows account.";

function TerminalSection({ status, allowed, busy, onAllow }: { status: Status | null; allowed: boolean; busy: boolean; onAllow: (on: boolean) => void }) {
  const config = status?.terminal;
  const hint = config && (config.elevated ? "Run Remote Host without administrator rights to use the terminal."
    : !config.supported ? "Unavailable on this computer." : terminalHint);
  return (
    <Section title="Remote terminal">
      <SettingRow id="terminal-allow" label="Allow remote terminal" hint={hint} checked={allowed}
        disabled={busy || !config?.editable || (!config.allowed && !config.supported)} onChange={onAllow} />
    </Section>
  );
}

function ActionRow({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <Row>
      <span className="grid min-w-0 flex-1 gap-0.5 text-sm">
        <span>{label}</span>
        {hint && <span role="status" className="text-kumo-subtle">{hint}</span>}
      </span>
      {children}
    </Row>
  );
}

const WAKE_MEDIA = { wired: "Wired", wifi: "Wi-Fi", other: "Network" } as const;
const WAKE_MAGIC = { enabled: "Wake on Magic Packet on", disabled: "Wake on Magic Packet off", unsupported: "Can't wake on a magic packet", unknown: "Wake setting unknown" } as const;

/** Wake-on-LAN: what this computer reports, and whether it sends wake packets for others (src/wake.rs). */
function WakeSection({ status, enabled, busy, onChange }: { status: Status | null; enabled: boolean; busy: boolean; onChange: (on: boolean) => void }) {
  const wake = status?.wake;
  return (
    <Section title="Wake on LAN">
      <SettingRow
        id="wake-others"
        label="Wake other computers"
        checked={enabled}
        disabled={busy}
        onChange={onChange}
      />
      <Row>
        <div className="grid min-w-0 flex-1 gap-0.5 text-sm">
          <span>This computer</span>
          {wake?.adapters == null && <span className="text-kumo-subtle">Reading network settings…</span>}
          {wake?.adapters?.length === 0 && <span className="text-kumo-subtle">No wired or Wi-Fi adapter with an IPv4 address is connected.</span>}
          {wake?.adapters?.map(a => (
            <span key={a.mac} className="text-kumo-subtle">
              {WAKE_MEDIA[a.media]} <span className="font-mono text-sm">{a.mac}</span> at {a.ipv4}/{a.prefix}. {WAKE_MAGIC[a.magic]}.
              {a.armed === false && " Wake is disarmed."}
            </span>
          ))}
          {wake?.fastStartup && <span className="text-kumo-subtle">Fast Startup can prevent wake after shutdown. Use sleep instead.</span>}
        </div>
      </Row>
    </Section>
  );
}

/** What src/settings.rs `Settings::default()` holds for the Privacy switches. Keep in step with it. */
const privacyDefaults: Pick<Settings, "shareHealth" | "allow"> = {
  shareHealth: true,
  allow: { input: true, elevated: true, displays: true, clipboard: true, files: true, audio: true },
};

function ResetPrivacyDialog({ open, onOpenChange, onConfirm }: { open: boolean; onOpenChange: (open: boolean) => void; onConfirm: () => void }) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog size="base" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Reset access settings?</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            Keyboard and mouse, administrator windows, displays, sound and system details go back to their defaults.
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
      <Dialog size="base" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
        <div className="grid gap-1.5">
          <Dialog.Title className="text-lg font-semibold">Unlock remote access?</Dialog.Title>
          <Dialog.Description className="text-sm text-kumo-subtle">
            Remote Host reconnects to the dashboard. Viewers can connect again once you select Start.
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

type TransferPolicy = { clipboardIn: boolean; clipboardOut: boolean; filesIn: boolean; filesOut: boolean };
type TransferStatus = { policy: TransferPolicy };
const transferRows = [
  ["clipboardIn", "Let viewers change the clipboard"],
  ["clipboardOut", "Let viewers read the clipboard"],
  ["filesOut", "Let the dashboard browse and download files"],
  ["filesIn", "Let the dashboard add and change files"],
] as const;

function TransferSection({ policy, disabled, onChange }: {
  policy: TransferPolicy | null; disabled: boolean; onChange: (key: keyof TransferPolicy, checked: boolean) => void;
}) {
  return (
    <Section title="Clipboard and files">
      {transferRows.map(([key, label]) => (
        <SettingRow key={key} id={key} label={label} checked={policy?.[key] ?? false} disabled={disabled || !policy}
          onChange={checked => onChange(key, checked)} />
      ))}
    </Section>
  );
}

type VirtualDisplayPolicy = { dashboard: boolean; supported: boolean };
type DriverStatus = "installed" | "not_installed" | "not_supported" | "failed" | "disabled" | "needs_restart";
type DriverResult = { status: DriverStatus | "uninstalled" | "declined" | "failed"; code?: number; restart?: boolean };
type RestartResult = { status: "restarted" | "failed" | "not_supported"; message?: string };

/** Installed in every state but missing: Windows has it bound, working or not. */
const driverLabels: Record<DriverStatus, string> = {
  installed: "Installed",
  failed: "Stopped working",
  disabled: "Turned off in Device Manager",
  needs_restart: "Restart this computer to start it",
  not_installed: "Not installed",
  not_supported: "Unavailable on this computer",
};

function DriverRow({ disabled, onBusy }: { disabled: boolean; onBusy?: (busy: boolean) => void }) {
  const [status, setStatus] = useState<DriverStatus | "unavailable" | null>(null);
  const [busy, setBusy] = useState<"change" | "restart" | null>(null);
  const [notice, setNotice] = useState("");
  const read = () => invoke<DriverStatus>("vdd_status").then(setStatus, () => setStatus("unavailable"));
  useEffect(() => {
    void read();
    // Windows can stop the driver at any time, so the row follows it while the window is in use.
    const onFocus = () => void read();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  const installed = status !== null && status !== "unavailable" && status !== "not_installed" && status !== "not_supported";
  const run = async (kind: "change" | "restart", work: () => Promise<void>) => {
    setBusy(kind);
    onBusy?.(true);
    setNotice("");
    try {
      await work();
    } finally {
      await read();
      setBusy(null);
      onBusy?.(false);
    }
  };
  const change = () => run("change", async () => {
    try {
      const result = await invoke<DriverResult>(installed ? "vdd_uninstall" : "vdd_install");
      if (result.status === "failed") throw new Error(`Windows returned error ${result.code ?? "unknown"}.`);
      if (result.status === "declined") setNotice("Administrator approval was declined.");
      if (result.restart) setNotice("Restart Windows to finish.");
    } catch (e) {
      fail(installed ? "Couldn't uninstall the driver" : "Couldn't install the driver", e);
    }
  });
  const restart = () => run("restart", async () => {
    try {
      const result = await invoke<RestartResult>("vdd_restart");
      if (result.status === "failed") setNotice(result.message ?? "Couldn't restart the driver.");
    } catch (e) {
      fail("Couldn't restart the driver", e);
    }
  });

  const label = status === null ? "Checking driver…" : status === "unavailable" ? "Driver controls unavailable" : driverLabels[status];
  const hint = notice || (status === "failed" ? "Windows stopped the driver after it crashed." : "");
  return (
    <ActionRow label={label} hint={hint}>
      {status === "failed" && (
        <Button type="button" variant="secondary" disabled={!!busy} loading={busy === "restart"} onClick={() => void restart()}>
          Restart driver
        </Button>
      )}
      {(installed || status === "not_installed") && (
        <Button type="button" variant={installed ? "destructive" : "secondary"} disabled={disabled || !!busy} loading={busy === "change"} onClick={() => void change()}>
          {installed ? "Uninstall" : "Install"}
        </Button>
      )}
    </ActionRow>
  );
}

function VirtualDisplayPermission({ disabled }: { disabled: boolean }) {
  const [policy, setPolicy] = useState<VirtualDisplayPolicy | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    const read = () => void invoke<VirtualDisplayPolicy>("virtual_display_status").then(setPolicy, () => {});
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, []);
  const change = async (enabled: boolean) => {
    setBusy(true);
    try {
      setPolicy(await invoke<VirtualDisplayPolicy>("set_virtual_display_dashboard", { enabled }));
    } catch (e) {
      fail("Couldn't save the virtual display setting", e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <SettingRow id="virtual-displays" label="Allow dashboard virtual displays" checked={policy?.dashboard ?? false}
      disabled={disabled || busy || !policy?.supported} onChange={enabled => void change(enabled)} />
  );
}

const setupSteps = ["Set up Remote Host", "Choose permissions", "Virtual display driver", "Pair with a dashboard", "Setup complete"];
const setupPermissions = [
  ["terminal", "Remote terminal"],
  ["clipboard", "Clipboard sharing"],
  ["files", "Dashboard file manager"],
  ["power", "Remote power controls"],
  ["wake", "Wake on LAN"],
  ["displays", "Virtual displays"],
] as const;
type SetupPermission = (typeof setupPermissions)[number][0];
type SetupChoices = Partial<Record<SetupPermission, boolean>>;
const presets = { full: ["terminal", "clipboard", "files", "power", "wake", "displays"], balanced: ["clipboard", "files", "wake"], minimal: [] } satisfies Record<string, SetupPermission[]>;
type Preset = keyof typeof presets;

async function saveSetupPermissions(status: Status, choices: SetupChoices, onStatus: (next: Status) => void) {
  if (choices.wake !== undefined && choices.wake !== status.settings.wakeOthers) {
    onStatus(await invoke<Status>("save_settings", { settings: { ...status.settings, wakeOthers: choices.wake } }));
  }
  if (choices.clipboard !== undefined || choices.files !== undefined) {
    const { policy } = await invoke<TransferStatus>("transfer_status");
    const clipboard = choices.clipboard;
    const files = choices.files;
    await invoke<TransferStatus>("set_transfer_policy", { policy: {
      clipboardIn: clipboard ?? policy.clipboardIn, clipboardOut: clipboard ?? policy.clipboardOut,
      filesIn: files ?? policy.filesIn, filesOut: files ?? policy.filesOut,
    } });
  }
  if (choices.terminal !== undefined && choices.terminal !== status.terminal?.allowed) {
    onStatus(await invoke<Status>("set_terminal_permission", { enabled: choices.terminal }));
  }
  const power = choices.power;
  if (power !== undefined) {
    for (const action of status.powerSettings.supported) {
      if (status.powerSettings.allowed.includes(action) !== power) {
        onStatus(await invoke<Status>("set_power_permission", { action, enabled: power }));
      }
    }
  }
  if (choices.displays !== undefined) {
    await invoke<VirtualDisplayPolicy>("set_virtual_display_dashboard", { enabled: choices.displays });
  }
}

function SetupWalkthrough({ status, onStatus, onPair, onFinish, onCancel, stop }: {
  status: Status;
  onStatus: (next: Status) => void;
  onPair: () => void;
  onFinish: () => void;
  onCancel?: () => void;
  stop: ReactNode;
}) {
  const [step, setStep] = useState(0);
  const [name, setName] = useState(status.device.name);
  const [busy, setBusy] = useState(false);
  const [driverBusy, setDriverBusy] = useState(false);
  const [error, setError] = useState("");
  const [presetChoice, setPreset] = useState<Preset | "">("");
  const [choices, setChoices] = useState<SetupChoices>({});
  const [transfer, setTransfer] = useState<TransferPolicy | null>(null);
  const [displays, setDisplays] = useState<VirtualDisplayPolicy | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => { heading.current?.focus(); }, [step]);

  const allowedPower = status.powerSettings.supported.filter(action => status.powerSettings.allowed.includes(action)).length;
  const current: Record<SetupPermission, boolean> = {
    terminal: status.terminal?.allowed ?? false,
    clipboard: !!(transfer?.clipboardIn || transfer?.clipboardOut),
    files: !!(transfer?.filesIn || transfer?.filesOut),
    power: allowedPower > 0,
    wake: status.settings.wakeOthers,
    displays: displays?.dashboard ?? false,
  };
  const hints: Partial<Record<SetupPermission, string>> = {
    terminal: terminalHint,
    clipboard: transfer && transfer.clipboardIn !== transfer.clipboardOut ? "Allowed in one direction." : undefined,
    files: transfer && transfer.filesIn !== transfer.filesOut ? "Allowed in one direction." : undefined,
    power: allowedPower > 0 && allowedPower < status.powerSettings.supported.length ? "Some power actions are allowed." : undefined,
  };
  const unavailable: Partial<Record<SetupPermission, boolean>> = {
    terminal: !status.terminal?.editable || (!status.terminal.supported && !status.terminal.allowed),
    clipboard: !transfer,
    files: !transfer,
    power: !status.powerSettings.editable || !status.powerSettings.supported.length,
    displays: !displays?.supported,
  };

  const choosePreset = (preset: Preset) => {
    setPreset(preset);
    const enabled: readonly SetupPermission[] = presets[preset];
    setChoices(Object.fromEntries(setupPermissions.filter(([key]) => !unavailable[key]).map(([key]) => [key, enabled.includes(key)])));
  };
  const move = (next: number) => { setError(""); setStep(next); };
  const advance = async () => {
    setBusy(true);
    setError("");
    try {
      if (step === 0) {
        if (name.trim() !== status.device.name) {
          onStatus(await invoke<Status>("edit_device", { name: name.trim(), kind: status.device.type }));
        }
        const [transferStatus, displayStatus] = await Promise.all([
          invoke<TransferStatus>("transfer_status"),
          invoke<VirtualDisplayPolicy>("virtual_display_status"),
        ]);
        setTransfer(transferStatus.policy);
        setDisplays(displayStatus);
      } else if (step === 1) {
        await saveSetupPermissions(await invoke<Status>("status"), choices, onStatus);
        // Reload saved choices when returning to this step.
        const [transferStatus, displayStatus] = await Promise.all([
          invoke<TransferStatus>("transfer_status"),
          invoke<VirtualDisplayPolicy>("virtual_display_status"),
        ]);
        setTransfer(transferStatus.policy);
        setDisplays(displayStatus);
      } else if (step === setupSteps.length - 1) {
        onStatus(await invoke<Status>("finish_setup"));
        onFinish();
        return;
      }
      move(step + 1);
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };
  const needsStop = status.running && step < 3;
  const blocked = busy || driverBusy || (needsStop && step !== 2) || (step === 0 && !name.trim());

  return (
    <section aria-labelledby="setup-heading" className="mx-auto grid w-full max-w-xl gap-5">
      <div className="grid gap-1">
        <p className="text-sm text-kumo-subtle">Step {step + 1} of {setupSteps.length}</p>
        <h1 ref={heading} tabIndex={-1} id="setup-heading" className="text-xl font-semibold">{setupSteps[step]}</h1>
      </div>
      {needsStop && (
        <div className="flex items-center justify-between gap-3 rounded-lg bg-kumo-recessed p-3 text-sm">
          <span role="status">Click Stop to change settings.</span>
          {stop}
        </div>
      )}
      <form className="grid gap-5" onSubmit={e => { e.preventDefault(); if (!blocked) void advance(); }}>
        {step === 0 && (
          <Input label="Device name" required maxLength={NAME_LIMIT} disabled={busy || needsStop}
            value={name} onChange={e => setName(e.currentTarget.value)} />
        )}
        {step === 1 && (
          <>
            <Radio<Preset | ""> legend="Permission preset" appearance="segmented" orientation="horizontal" value={presetChoice}
              disabled={busy || needsStop} onValueChange={preset => { if (preset) choosePreset(preset); }}>
              <Radio.Item label="Full" value="full" />
              <Radio.Item label="Balanced" value="balanced" />
              <Radio.Item label="Minimal" value="minimal" />
            </Radio>
            <LayerCard className="p-0">
              {setupPermissions.map(([key, label]) => (
                <SettingRow key={key} id={`setup-${key}`} label={label}
                  hint={unavailable[key] ? "Unavailable on this computer." : key === "terminal" || choices[key] === undefined ? hints[key] : undefined}
                  checked={choices[key] ?? current[key]} disabled={busy || needsStop || unavailable[key]}
                  onChange={enabled => { setPreset(""); setChoices({ ...choices, [key]: enabled }); }} />
              ))}
            </LayerCard>
          </>
        )}
        {step === 2 && (
          <>
            <LayerCard className="p-0"><DriverRow disabled={needsStop} onBusy={setDriverBusy} /></LayerCard>
          </>
        )}
        {step === 3 && (
          <LayerCard className="p-0">
            <Row>
              <PairingStatus status={status} />
              {!status.paired && <Button type="button" disabled={status.held} icon={<LinkIcon />} onClick={onPair}>Pair</Button>}
            </Row>
          </LayerCard>
        )}
        {step === 4 && <p className="text-sm text-kumo-subtle">{status.paired ? "Your dashboard is paired." : "You can pair from Home any time."}</p>}
        {error && <p role="alert" className="text-sm text-kumo-danger">{error}</p>}
        <div className="flex justify-between gap-2 border-t border-kumo-line pt-4">
          {step > 0 ? <Button type="button" disabled={busy || driverBusy} onClick={() => move(step - 1)}>Back</Button>
            : onCancel ? <Button type="button" onClick={onCancel}>Cancel</Button> : <span />}
          <Button type="submit" variant="primary" loading={busy} disabled={blocked}>
            {step === 4 ? "Finish" : step === 3 && !status.paired ? "Skip for now" : "Continue"}
          </Button>
        </div>
      </form>
    </section>
  );
}

type SettingsDraft = {
  local?: Partial<Omit<Settings, "allow">>;
  allow?: Partial<Permissions>;
  transfer?: Partial<TransferPolicy>;
  power?: Partial<Record<PowerAction, boolean>>;
  terminal?: boolean;
  startup?: boolean;
  minimized?: boolean;
};

/** Once, after an update: what the level turned off that this user had on (src/level.rs). */
function LevelNotice({ status, onStatus }: { status: Status; onStatus: (s: Status) => void }) {
  const [busy, setBusy] = useState<"allow" | "dismiss" | null>(null);
  const [error, setError] = useState("");
  const lost = status.levelNotice ?? [];
  const run = async (which: "allow" | "dismiss") => {
    setBusy(which);
    setError("");
    try {
      if (which === "allow") await invoke<Status>("set_level", { level: "administrative" });
      onStatus(await invoke<Status>("dismiss_level_notice"));
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(null);
    }
  };
  return (
    <Banner
      variant="alert"
      icon={<ShieldWarningIcon />}
      title={`This computer now allows ${levelLabel(status.level)} at most`}
      description={
        <>
          Since this update, {lost.join(" and ")} {lost.length > 1 ? "are" : "is"} off for everyone, whatever Settings allow. To turn {lost.length > 1 ? "them" : "it"} back on, allow administrative control. Windows asks for an administrator, and it applies when Remote Host restarts.
          {error && <span role="alert" className="block text-kumo-danger">{error}</span>}
        </>
      }
      action={
        <>
          <Banner.Action variant="secondary" loading={busy === "dismiss"} disabled={busy !== null} onClick={() => void run("dismiss")}>Keep {levelLabel(status.level)}</Banner.Action>
          <Banner.Action variant="primary" loading={busy === "allow"} disabled={busy !== null} onClick={() => void run("allow")}>Allow administrative control</Banner.Action>
        </>
      }
    />
  );
}

function LevelSection({ status, onStatus }: { status: Status | null; onStatus: (s: Status) => void }) {
  const [open, setOpen] = useState(false);
  const [choice, setChoice] = useState<Level>("control");
  const [busy, setBusy] = useState(false);
  const [offerRemoval, setOfferRemoval] = useState(false);
  const [removing, setRemoving] = useState(false);
  const current = status?.level ?? "control";
  const waiting = status && status.levelSaved !== status.level ? status.levelSaved : null;
  const rank = (l: Level) => levels.findIndex(x => x.value === l);
  const raising = rank(choice) > rank(waiting ?? current);
  const change = async () => {
    setBusy(true);
    try {
      onStatus(await invoke<Status>("set_level", { level: choice }));
      setOpen(false);
      if (raising) tell("Saved", "Restart Remote Host to apply it.");
      else {
        tell("Saved", "Sessions that need more than this have ended.");
        // A lower level is a good moment to take the driver away again, when one is installed.
        const driver = await invoke<DriverStatus>("vdd_status").catch(() => "not_supported" as const);
        setOfferRemoval(driver !== "not_installed" && driver !== "not_supported");
      }
    } catch (e) {
      fail("Couldn't change what people may do", e);
    } finally {
      setBusy(false);
    }
  };
  const removeDriver = async () => {
    setRemoving(true);
    try {
      const result = await invoke<DriverResult>("vdd_uninstall");
      if (result.status === "failed") throw new Error(`Windows returned error ${result.code ?? "unknown"}.`);
      if (result.status === "declined") tell("The driver is still installed", "Administrator approval was declined.");
      else tell("Driver removed", result.restart ? "Restart Windows to finish." : undefined);
      setOfferRemoval(false);
    } catch (e) {
      fail("Couldn't remove the driver", e);
    } finally {
      setRemoving(false);
    }
  };
  return (
    <Section title="What people may do here">
      <Row>
        <span className="grid min-w-0 flex-1 gap-0.5 text-sm">
          <span className="text-kumo-default">{levelLabel(current)} at most</span>
          <span className="text-kumo-subtle">
            {waiting ? `${levelLabel(waiting)} after Remote Host restarts.` : levels.find(l => l.value === current)?.hint}
          </span>
        </span>
        <Button disabled={!status} onClick={() => { setChoice(waiting ?? current); setOpen(true); }}>Change</Button>
      </Row>
      <Dialog.Root open={open} onOpenChange={setOpen}>
        <Dialog size="lg" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">What may people do on this computer?</Dialog.Title>
            <Dialog.Description className="text-sm text-kumo-subtle">
              This applies to everyone who connects. A lower level applies at once and ends sessions that need more. A higher one needs an administrator's permission from Windows and applies after Remote Host restarts.
            </Dialog.Description>
          </div>
          <Radio<Level> aria-label="Level" value={choice} onValueChange={setChoice}>
            {levels.map(l => <Radio.Item key={l.value} value={l.value} label={l.label} description={l.hint} />)}
          </Radio>
          <div className="flex justify-end gap-2">
            <Button onClick={() => setOpen(false)}>Cancel</Button>
            <Button variant="primary" loading={busy} disabled={choice === (waiting ?? current)} onClick={() => void change()}>
              {raising ? "Ask for permission" : "Change"}
            </Button>
          </div>
        </Dialog>
      </Dialog.Root>
      <Dialog.Root open={offerRemoval} onOpenChange={setOfferRemoval}>
        <Dialog size="base" className="grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">Remove the virtual display driver?</Dialog.Title>
            <Dialog.Description className="text-sm text-kumo-subtle">
              It lets people stream from this computer without a monitor. Remove it if nobody needs that. Windows asks for an administrator's permission, and you can install it again in Settings.
            </Dialog.Description>
          </div>
          <div className="flex justify-end gap-2">
            <Button disabled={removing} onClick={() => setOfferRemoval(false)}>Keep it</Button>
            <Button variant="destructive" loading={removing} onClick={() => void removeDriver()}>Remove driver</Button>
          </div>
        </Dialog>
      </Dialog.Root>
    </Section>
  );
}

const checkIcons: Record<TestResult["status"], ReactNode> = {
  pass: <CheckCircleIcon aria-hidden className="text-kumo-success" />,
  warn: <WarningCircleIcon aria-hidden className="text-kumo-warning" />,
  fail: <XCircleIcon aria-hidden className="text-kumo-danger" />,
  skip: <MinusCircleIcon aria-hidden className="text-kumo-subtle" />,
};
const checkWords: Record<TestResult["status"], string> = { pass: "Passed", warn: "Needs attention", fail: "Failed", skip: "Skipped" };
const fixQuestions: Record<string, { title: string; description: string; confirm: string }> = {
  "clear-pairing": { title: "Forget this pairing?", confirm: "Forget",
    description: "This computer deletes its credential for the dashboard. Remove it from the dashboard's device list too, then pair again." },
  unlock: { title: "Unlock remote access?", confirm: "Unlock", description: "Remote Host reconnects to the dashboard. Viewers can connect again once you select Start." },
};

/** Run tests and Fix issues (src/checks.rs). Fixes that end something ask first. */
function ChecksSection({ onStatus }: { onStatus: (s: Status) => void }) {
  const [checks, setChecks] = useState<TestResult[] | null>(null);
  const [busy, setBusy] = useState<"run" | "fix" | null>(null);
  const [asking, setAsking] = useState<TestResult["fix"] | null>(null);
  const run = async () => {
    setBusy("run");
    try {
      setChecks(await atLeast(invoke<TestResult[]>("run_checks")));
    } catch (e) {
      fail("Couldn't run the tests", e);
    } finally {
      setBusy(null);
    }
  };
  const apply = async (ids: string[]) => {
    setBusy("fix");
    try {
      for (const id of ids) onStatus(await invoke<Status>("apply_fix", { id }));
      setChecks(await atLeast(invoke<TestResult[]>("run_checks")));
    } catch (e) {
      fail("Couldn't fix that", e);
    } finally {
      setBusy(null);
    }
  };
  // Fix issues applies what needs no confirmation, each once.
  const quick = [...new Set((checks ?? []).flatMap(c => c.fix && !c.fix.needsConfirmation && c.status !== "pass" ? [c.fix.id] : []))];
  const question = asking ? fixQuestions[asking.id] : undefined;
  return (
    <Section title="Tests">
      <Row>
        <span className="min-w-0 flex-1 text-sm text-kumo-default" role="status">
          {checks === null ? "Check the connection to the dashboard and this computer's setup."
            : checks.some(c => c.status === "fail") ? "Some tests failed." : checks.some(c => c.status === "warn") ? "Some things need attention." : "Everything passed."}
        </span>
        <Button loading={busy === "run"} disabled={busy === "fix"} onClick={() => void run()}>Run tests</Button>
        <Button variant="primary" loading={busy === "fix"} disabled={!quick.length || busy === "run"} onClick={() => void apply(quick)}>Fix issues</Button>
      </Row>
      {checks?.map(c => (
        <Row key={c.id}>
          <span className="flex min-w-0 flex-1 items-start gap-2 text-sm">
            <span className="flex h-lh items-center">{checkIcons[c.status]}</span>
            <span className="grid min-w-0 gap-0.5">
              <span className="text-kumo-default">{c.title}<span className="sr-only">: {checkWords[c.status]}</span></span>
              <span className="text-kumo-subtle selectable">{c.detail}</span>
            </span>
          </span>
          {c.fix && c.status !== "pass" && (
            <Button size="sm" disabled={busy !== null} onClick={() => (c.fix!.needsConfirmation ? setAsking(c.fix) : void apply([c.fix!.id]))}>{c.fix.label}</Button>
          )}
        </Row>
      ))}
      <Dialog.Root open={!!asking} onOpenChange={open => !open && setAsking(null)}>
        <Dialog size="base" className="max-h-[calc(100dvh-2rem)] overflow-y-auto grid gap-6 p-8">
          <div className="grid gap-1.5">
            <Dialog.Title className="text-lg font-semibold">{question?.title ?? asking?.label}</Dialog.Title>
            <Dialog.Description className="text-sm text-kumo-subtle">{question?.description}</Dialog.Description>
          </div>
          <div className="flex justify-end gap-2">
            <Button onClick={() => setAsking(null)}>Cancel</Button>
            <Button variant={asking?.id === "unlock" ? "primary" : "destructive"} onClick={() => { const id = asking!.id; setAsking(null); void apply([id]); }}>{question?.confirm ?? asking?.label}</Button>
          </div>
        </Dialog>
      </Dialog.Root>
    </Section>
  );
}

function App() {
  const [settingsOpen, setSettingsOpen] = useState(false);
  const settingsHeading = useRef<HTMLHeadingElement>(null);
  const settingsButton = useRef<HTMLButtonElement>(null);
  const previousSettingsOpen = useRef(false);
  const viewChange = useRef(0);
  const navigate = async (openSettings: boolean) => {
    const change = ++viewChange.current;
    try {
      await invoke("set_settings_tab_active", { active: openSettings });
      if (change === viewChange.current) setSettingsOpen(openSettings);
    } catch (e) {
      fail(openSettings ? "Couldn't open settings" : "Couldn't return to Home", e);
    }
  };
  useLayoutEffect(() => {
    if (settingsOpen !== previousSettingsOpen.current) {
      previousSettingsOpen.current = settingsOpen;
      (settingsOpen ? settingsHeading.current : settingsButton.current)?.focus();
    }
  }, [settingsOpen]);
  useEffect(() => {
    if (!settingsOpen) return;
    const onEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.repeat) return;
      if (event.target instanceof Element && event.target.closest('[role="dialog"], [role="alertdialog"]')) return;
      event.preventDefault();
      void navigate(false);
    };
    window.addEventListener("keydown", onEscape);
    return () => window.removeEventListener("keydown", onEscape);
  }, [settingsOpen]);
  const [status, setStatus] = useState<Status | null>(null);
  const [draft, setDraft] = useState<SettingsDraft>({});
  const [savingSettings, setSavingSettings] = useState(false);
  const [saveProblem, setSaveProblem] = useState("");
  const [transfer, setTransfer] = useState<TransferPolicy | null>(null);
  const saving = useRef(false);
  const statusVersion = useRef(0);
  const refresh = () => {
    if (saving.current) return Promise.resolve();
    const version = statusVersion.current;
    return invoke<Status>("status").then(next => {
      if (version === statusVersion.current) setStatus(next);
    }, () => {});
  };
  useEffect(() => {
    const timer = setInterval(() => void refresh(), 1000);
    return () => clearInterval(timer);
  }, []);
  const [busy, setBusy] = useState<"power" | "pair" | "unpair" | "export" | "lock" | null>(null);
  const [unlockOpen, setUnlockOpen] = useState(false);
  const [resetPrivacyOpen, setResetPrivacyOpen] = useState(false);
  const [editOpen, setEditOpen] = useState(false);
  const [dashboardOpen, setDashboardOpen] = useState(false);
  const [setupOpen, setSetupOpen] = useState(false);
  const [unpairOpen, setUnpairOpen] = useState(false);
  const [exported, setExported] = useState<string | null>(null);
  const [supportLink, setSupportLink] = useState<SupportLink | null>(null);
  const [pairLink, setPairLink] = useState<PairLink | null>(null);
  // A remote-host:// link arrived (src/main.rs receive_link): check it in Rust and ask "Pair with <host>?".
  useEffect(() => {
    if (!status?.pendingLink) return;
    invoke<(PairLink & { support?: boolean }) | null>("take_pair_link").then(next => {
      if (!next) return;
      if (next.support) { setSupportLink(next); return; }
      setPairLink(next);
      setDashboardOpen(true);
    }, e => fail("Couldn't use that link", e));
  }, [status?.pendingLink]);

  useEffect(() => {
    invoke<Status>("status").then(setStatus, (e) => fail("Couldn't read this computer's status", e));
  }, []);
  useEffect(() => {
    let active = true;
    const selectSettings = async () => {
      if (await invoke<boolean>("take_settings_request") && active) {
        await navigate(true);
      }
    };
    const report = (e: unknown) => fail("Couldn't open settings", e);
    const unlisten = appWindow.listen("show-settings", () => void selectSettings().catch(report));
    void unlisten.then(selectSettings).catch(report);
    return () => {
      active = false;
      void unlisten.then(stop => stop(), () => {});
    };
  }, []);
  useEffect(() => {
    if (!settingsOpen || saving.current) return;
    let active = true;
    const version = statusVersion.current;
    void invoke<TransferStatus>("transfer_status").then(
      next => { if (active && version === statusVersion.current && !saving.current) setTransfer(next.policy); },
      e => { if (active) fail("Couldn't read transfer settings", e); },
    );
    return () => { active = false; };
  }, [settingsOpen]);

  const running = status?.running ?? false;
  const updates = useUpdates(running, status?.engineVersion, setStatus, fail, tell, status?.settings.updateChannel, status?.buildChannel);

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
      tell("Emergency lock is on", "Remote Host disconnected and won't connect again until you unlock it here.");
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

  const editLocal = (change: SettingsDraft["local"]) => setDraft(d => ({ ...d, local: { ...d.local, ...change } }));
  const allow = (change: Partial<Permissions>) => setDraft(d => ({ ...d, allow: { ...d.allow, ...change } }));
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
    try {
      await atLeast(invoke("unpair"));
      await refresh();
      setUnpairOpen(false);
      tell("Unpaired");
    } catch (e) {
      setUnpairOpen(false);
      fail("Couldn't unpair", e);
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

  const saved = status?.settings;
  const settings = saved && { ...saved, ...draft.local, allow: { ...saved.allow, ...draft.allow } };
  const settingsBusy = !status || running || savingSettings;
  const startup = draft.startup ?? status?.startup ?? false;
  const minimized = draft.minimized ?? status?.startupMinimized ?? false;
  const terminal = draft.terminal ?? status?.terminal?.allowed ?? false;
  const transferPolicy = transfer && { ...transfer, ...draft.transfer };
  const localChanged = JSON.stringify(settings && { ...settings, lockShortcut: settings.lockShortcut?.trim() || null })
    !== JSON.stringify(saved && { ...saved, lockShortcut: saved.lockShortcut ?? null });
  const startupChanged = !!status && (startup !== status.startup || (startup && minimized !== status.startupMinimized));
  const terminalChanged = !!status?.terminal && terminal !== status.terminal.allowed;
  const transferChanged = !!transfer && transferRows.some(([key]) => transferPolicy?.[key] !== transfer[key]);
  const powerChanges = powerActions.flatMap(([action]) => {
    const enabled = draft.power?.[action];
    return enabled !== undefined && enabled !== status?.powerSettings?.allowed.includes(action) ? [{ action, enabled }] : [];
  });
  const dirty = localChanged || startupChanged || terminalChanged || transferChanged || powerChanges.length > 0;

  const saveChanges = async () => {
    if (!status || settingsBusy || saving.current || !dirty) return;
    saving.current = true;
    statusVersion.current++;
    setSavingSettings(true);
    setSaveProblem("");
    const remaining = { ...draft, power: { ...draft.power } };
    const save = async (command: string, args: Record<string, unknown>) => setStatus(await invoke<Status>(command, args));
    try {
      if (localChanged && settings) {
        await save("save_settings", { settings: { ...settings, lockShortcut: settings.lockShortcut?.trim() || null } });
        delete remaining.local;
        delete remaining.allow;
      }
      if (startupChanged) {
        await save("set_startup", { enabled: startup, minimized });
        delete remaining.startup;
        delete remaining.minimized;
      }
      if (terminalChanged) {
        await save("set_terminal_permission", { enabled: terminal });
        delete remaining.terminal;
      }
      for (const change of powerChanges) {
        await save("set_power_permission", change);
        delete remaining.power[change.action];
      }
      if (transferChanged) {
        const current = await invoke<TransferStatus>("transfer_status");
        const next = await invoke<TransferStatus>("set_transfer_policy", { policy: { ...current.policy, ...draft.transfer } });
        setTransfer(next.policy);
      }
      setDraft({});
    } catch (e) {
      setDraft(remaining);
      setSaveProblem(message(e));
    } finally {
      saving.current = false;
      setSavingSettings(false);
      void refresh();
    }
  };
  const showSetup = !!status && (settingsOpen ? setupOpen : !status.setupComplete);
  const startStop = status && (running ? (
    <Button type="button" variant="destructive" icon={<StopCircleIcon />} loading={busy === "power"} onClick={power}>Stop</Button>
  ) : (
    <Button type="button" variant="primary" disabled={!status.connected || !status.paired || status.locked}
      title={status.locked ? "Unlock first" : !status.connected ? "Connect to a paired dashboard first" : undefined}
      icon={<PlayIcon />} loading={busy === "power"} onClick={power}>Start</Button>
  ));

  return (
    <div className="flex h-full flex-col">
      <TitleBar paired={!!status?.paired} keepInTray={status?.settings.keepInTray ?? true} buildChannel={status?.buildChannel} />
      {settingsOpen && (
        <div className="settings-width grid shrink-0 overflow-hidden px-8 pt-4">
          <header className="grid gap-2">
            <div className="flex items-center gap-1.5">
              <Button type="button" variant="ghost" shape="square" aria-label="Back to Remote Host" title="Back"
                className="-ml-2 text-kumo-subtle" icon={<ArrowLeftIcon />} onClick={() => void navigate(false)} />
              <h1 id="settings-heading" ref={settingsHeading} tabIndex={-1} className="w-fit rounded-sm text-xl font-semibold outline-none">Settings</h1>
            </div>
            {running && !showSetup && <p role="status" className="text-sm text-kumo-default">Click Stop on Home to change settings.</p>}
          </header>
        </div>
      )}
      <main key={settingsOpen ? "settings" : "home"} aria-labelledby={settingsOpen ? "settings-heading" : undefined}
        className={`grid min-h-0 flex-1 content-start gap-6 overflow-y-auto px-8 pb-8 ${settingsOpen ? "settings-width pt-4" : "grid-cols-1 pt-6"}`}>
        <GetHelp link={supportLink} clearLink={() => setSupportLink(null)} locked={!!status?.locked} />
        {status?.locked && (
          <Banner
            variant="error"
            icon={<LockIcon />}
            title="Emergency lock is on"
            action={
              <Banner.Action variant="secondary" icon={<LockOpenIcon />} onClick={() => setUnlockOpen(true)}>
                Unlock
              </Banner.Action>
            }
          />
        )}
        {!!status?.levelNotice?.length && <LevelNotice status={status} onStatus={setStatus} />}
        {status?.terminal?.active && (
          <Banner
            variant="alert"
            icon={<TerminalWindowIcon />}
            title={`${status.terminal.active.owner} has a terminal open on this computer`}
            action={
              <Banner.Action variant="primary" icon={<XCircleIcon />} onClick={endTerminal}>
                End terminal
              </Banner.Action>
            }
          />
        )}
        {showSetup && (
          <SetupWalkthrough status={status} onStatus={setStatus} onPair={() => setDashboardOpen(true)}
            onFinish={() => setSetupOpen(false)} onCancel={settingsOpen ? () => setSetupOpen(false) : undefined} stop={startStop} />
        )}
        {!settingsOpen && !showSetup && <>
        <div className="flex min-h-9 items-center gap-2">
          {status && <DeviceHeading linked={running} device={status.device} onEdit={() => setEditOpen(true)} />}
          {startStop}
          <Button ref={settingsButton} shape="square" aria-label="Settings" title="Settings" icon={<GearSixIcon />}
            onClick={() => void navigate(true)} />
        </div>
        <Section title="Pairing">
          <Row>
            <span className="min-w-0 flex-1 truncate text-sm text-kumo-default">{status?.dashboard ?? <span className="text-kumo-subtle">Not set</span>}</span>
          </Row>
          {status?.dashboardFingerprint && (
            <Row>
              <span className="min-w-0 flex-1 text-sm text-kumo-subtle">
                Certificate fingerprint <span className="selectable font-mono text-kumo-default">{status.dashboardFingerprint}</span>. It should match the one under the code in Add device.
              </span>
            </Row>
          )}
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
          <ActionRow label="Emergency lock">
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
          <VirtualDisplayPermission disabled={settingsBusy} />
        </Section>
        {updates.section}
        </>}
        {settingsOpen && !showSetup && (
        <fieldset disabled={settingsBusy} className="grid min-w-0 gap-6 disabled:opacity-75">
        <Section title="General">
          <SettingRow
            id="startup"
            label="Start with Windows"
            checked={startup}
            disabled={settingsBusy}
            onChange={startup => setDraft(d => ({ ...d, startup }))}
          />
          {startup && (
            <SettingRow
              id="start-minimized"
              label="Start in the notification area"
              checked={minimized}
              disabled={settingsBusy}
              onChange={minimized => setDraft(d => ({ ...d, minimized }))}
            />
          )}
          <SettingRow
            id="auto-engine"
            label="Start hosting when Remote Host opens"
            checked={settings?.autoEngine ?? false}
            disabled={settingsBusy}
            onChange={autoEngine => editLocal({ autoEngine })}
          />
          <SettingRow
            id="keep-in-tray"
            label="Keep running when closed"
            checked={settings?.keepInTray ?? true}
            disabled={settingsBusy}
            onChange={keepInTray => editLocal({ keepInTray })}
          />
          <SettingRow
            id="notify"
            label="Notify me when someone connects"
            checked={settings?.notifyViewers ?? true}
            disabled={settingsBusy}
            onChange={notifyViewers => editLocal({ notifyViewers })}
          />
          <Row>
            <span id="update-channel-label" className="min-w-0 flex-1 text-sm">Update channel</span>
            <Radio<Channel> aria-labelledby="update-channel-label" appearance="segmented" orientation="horizontal"
              disabled={settingsBusy} value={settings?.updateChannel ?? "stable"} onValueChange={updateChannel => editLocal({ updateChannel })}>
              {CHANNELS.map(c => <Radio.Item key={c} value={c} label={CHANNEL_INFO[c].label} />)}
            </Radio>
          </Row>
        </Section>
        <Section title="Access" action={
          <Button variant="ghost" size="sm" aria-label="Reset Access section to defaults" disabled={settingsBusy || !settings || running || (settings.shareHealth === privacyDefaults.shareHealth && (Object.keys(privacyDefaults.allow) as (keyof Permissions)[]).every(k => settings.allow[k] === privacyDefaults.allow[k]))}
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
            checked={settings?.allow.input ?? false}
            disabled={settingsBusy}
            onChange={(input) => allow({ input })}
          />
          <SettingRow
            id="allow-elevated"
            label="Allow administrator windows"
            hint={settings && !settings.allow.input ? "Needs keyboard and mouse." : undefined}
            checked={(settings?.allow.elevated ?? false) && (settings?.allow.input ?? false)}
            disabled={settingsBusy || !settings?.allow.input}
            onChange={(elevated) => allow({ elevated })}
          />
          <SettingRow
            id="allow-displays"
            label="Allow switching displays"
            checked={settings?.allow.displays ?? false}
            disabled={settingsBusy}
            onChange={(displays) => allow({ displays })}
          />
          <SettingRow
            id="allow-audio"
            label="Allow sound"
            checked={settings?.allow.audio ?? false}
            disabled={settingsBusy}
            onChange={(audio) => allow({ audio })}
          />
          <SettingRow
            id="share-health"
            label="Share system details"
            checked={settings?.shareHealth ?? false}
            disabled={settingsBusy}
            onChange={shareHealth => editLocal({ shareHealth })}
          />
        </Section>
        <TransferSection policy={transferPolicy} disabled={settingsBusy}
          onChange={(key, checked) => setDraft(d => ({ ...d, transfer: { ...d.transfer, [key]: checked } }))} />
        <TerminalSection status={status} allowed={terminal} busy={settingsBusy}
          onAllow={terminal => setDraft(d => ({ ...d, terminal }))} />
        <Section title="Remote power">
          {status?.powerSettings?.editable === false && <Row><span className="text-sm">Remote Host couldn't locate its settings.</span></Row>}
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
                  checked={draft.power?.[action] ?? allowed} disabled={settingsBusy || !config?.editable || (!allowed && !supported)}
                  onCheckedChange={enabled => setDraft(d => ({ ...d, power: { ...d.power, [action]: enabled } }))} />
              </Row>
            );
          })}
        </Section>
        <WakeSection status={status} enabled={settings?.wakeOthers ?? false} busy={settingsBusy} onChange={wakeOthers => editLocal({ wakeOthers })} />
        <Section title="Emergency lock">
          <Row>
            <span id="lock-shortcut-label" className="min-w-0 flex-1 text-sm">Lock shortcut</span>
            <Input aria-labelledby="lock-shortcut-label" className="w-44" placeholder="Ctrl+Alt+Shift+L"
              value={settings?.lockShortcut ?? ""} disabled={settingsBusy}
              onChange={e => editLocal({ lockShortcut: e.currentTarget.value || null })} />
          </Row>
        </Section>
        <Section title="Virtual display driver"><DriverRow disabled={settingsBusy} /></Section>
        <LevelSection status={status} onStatus={setStatus} />
        <ChecksSection onStatus={setStatus} />
        <Section title="Troubleshooting">
          <ActionRow label="Setup walkthrough">
            <Button onClick={() => setSetupOpen(true)}>Open setup</Button>
          </ActionRow>
          <Row>
            <span className="grid min-w-0 flex-1 gap-0.5">
              <span className="text-sm text-kumo-default">Diagnostics</span>
              {exported && <span className="truncate text-sm text-kumo-subtle selectable">{`Saved to ${exported}`}</span>}
            </span>
            <Button icon={<DownloadSimpleIcon />} loading={busy === "export"} onClick={() => void exportDiagnostics()}>
              Export
            </Button>
          </Row>
        </Section>
        </fieldset>
        )}
      </main>
      {settingsOpen && !showSetup && (
        <footer className="settings-width grid shrink-0 overflow-hidden px-8">
          <div className="flex flex-wrap items-center justify-end gap-2 border-t border-kumo-line py-3">
            <span role="status" className={`mr-auto text-sm ${saveProblem ? "text-kumo-danger" : "text-kumo-subtle"}`}>
              {saveProblem || (status && (dirty ? "Unsaved changes" : "All changes saved"))}
            </span>
            <Button disabled={savingSettings || !dirty} onClick={() => { setDraft({}); setSaveProblem(""); }}>Discard</Button>
            <Button variant="primary" loading={savingSettings} disabled={settingsBusy || !dirty}
              onClick={() => void saveChanges()}>Save changes</Button>
          </div>
        </footer>
      )}
      {updates.dialogs}
      <PairDialog open={dashboardOpen} status={status} link={pairLink} onStatus={setStatus}
        onOpenChange={open => { setDashboardOpen(open); if (!open) setPairLink(null); }} />
      <EditDeviceDialog open={editOpen} device={status?.device ?? null} systemName={status?.systemName ?? ""} onOpenChange={setEditOpen} onSaved={setStatus} />
      <ResetPrivacyDialog open={resetPrivacyOpen} onOpenChange={setResetPrivacyOpen} onConfirm={() => {
        editLocal({ shareHealth: privacyDefaults.shareHealth });
        allow(privacyDefaults.allow);
      }} />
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
