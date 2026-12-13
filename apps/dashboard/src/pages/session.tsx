import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Badge } from "@cloudflare/kumo/components/badge";
import { Button } from "@cloudflare/kumo/components/button";
import { Dialog } from "@cloudflare/kumo/components/dialog";
import { DropdownMenu } from "@cloudflare/kumo/components/dropdown";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import {
  ArrowsInIcon,
  ArrowsOutIcon,
  ClipboardTextIcon,
  DotsThreeVerticalIcon,
  GearSixIcon,
  HeartbeatIcon,
  KeyboardIcon,
  MonitorIcon,
  PlusIcon,
  PowerIcon,
  SpeakerHighIcon,
  SpeakerSlashIcon,
  XIcon,
} from "@phosphor-icons/react";
import type { Display, SessionSettings, StreamStats } from "../lib/types";
import { backend, backendConnected } from "../lib/backend";
import { Redirect, navigate } from "../lib/router";
import { actions, deviceById, differsFromDefaults, getState, toasts, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { ConfirmDialog, Meta, SearchInput, StatusBadge, cx } from "../components/common";
import { ScopeSettings } from "../components/scope-settings";
import { sessionFields } from "../lib/settings";

const keys: [string, string][] = [
  ["Security screen", "Ctrl+Alt+Del"],
  ["Task manager", "Ctrl+Shift+Esc"],
  ["Switch apps", "Alt+Tab"],
  ["Lock screen", "Win+L"],
  ["Screenshot", "PrtSc"],
];

function ToolButton({ label, icon, onClick, pressed }: { label: string; icon: ReactNode; onClick?: () => void; pressed?: boolean }) {
  return (
    <Tooltip
      content={label}
      side="bottom"
      render={<Button variant="ghost" shape="square" aria-label={label} aria-pressed={pressed} icon={icon} onClick={onClick} className={cx(pressed && "bg-kumo-tint")} />}
    />
  );
}

function SendKeysMenu({ deviceId }: { deviceId: string }) {
  const send = (k: string) => actions.sendKeys(deviceId, k);
  return (
    <DropdownMenu>
      <Tooltip content="Send keys" side="bottom" render={<DropdownMenu.Trigger render={<Button variant="ghost" shape="square" aria-label="Send keys" icon={<KeyboardIcon />} />} />} />
      <DropdownMenu.Content align="end" className="w-72">
        {keys.map(([label, combo]) => (
          <DropdownMenu.Item key={label} onClick={() => send(combo)}>
            <span className="flex w-full items-center justify-between gap-4">
              {label}
              <span className="text-sm text-kumo-subtle">{combo}</span>
            </span>
          </DropdownMenu.Item>
        ))}
        <DropdownMenu.Separator />
        <DropdownMenu.Item icon={<ClipboardTextIcon />} onClick={() => send("the clipboard as keystrokes")}>
          Type clipboard as keystrokes
        </DropdownMenu.Item>
        <DropdownMenu.Item icon={<PlusIcon />} onClick={() => toasts.add({ title: "Custom shortcuts come with the backend", timeout: 3000 })}>
          Add a shortcut
        </DropdownMenu.Item>
      </DropdownMenu.Content>
    </DropdownMenu>
  );
}

/** Monitor choices for a device: its reported displays, then all displays and a virtual display. */
function monitorOptions(displays: Display[] | undefined): [value: string, label: string, detail: string][] {
  const list: [string, string, string][] = displays?.length ? displays.map((d) => [d.label, d.label, d.resolution ?? ""]) : [["Primary display", "Primary display", ""]];
  return [...list, ["All displays", "All displays", ""]];
}

function DisplaysMenu({ displays, value, onChange }: { displays: Display[] | undefined; value: string; onChange: (v: string) => void }) {
  return (
    <DropdownMenu>
      <Tooltip content="Displays" side="bottom" render={<DropdownMenu.Trigger render={<Button variant="ghost" shape="square" aria-label="Displays" icon={<MonitorIcon />} />} />} />
      <DropdownMenu.Content align="end" className="w-64">
        {monitorOptions(displays).map(([v, label, res]) => (
          <DropdownMenu.Item key={v} selected={value === v} onClick={() => onChange(v)}>
            <span className="flex w-full items-center justify-between gap-4">
              {label}
              <span className="text-sm text-kumo-subtle">{res}</span>
            </span>
          </DropdownMenu.Item>
        ))}
        <DropdownMenu.Separator />
        <DropdownMenu.Item icon={<PlusIcon />} selected={value === "Virtual display"} onClick={() => onChange("Virtual display")}>
          <span className="flex w-full items-center justify-between gap-4">
            Virtual display
            <span className="text-sm text-kumo-subtle">Fits window</span>
          </span>
        </DropdownMenu.Item>
      </DropdownMenu.Content>
    </DropdownMenu>
  );
}

function StatsPanel({ onClose, stats }: { onClose: () => void; stats: StreamStats | undefined }) {
  const rows = (
    [
      ["Connection", stats?.connection],
      ["Latency", stats?.latencyMs != null ? `${stats.latencyMs} ms` : undefined],
      ["Bitrate", stats?.bitrate],
      ["Frame rate", stats?.fps != null ? `${stats.fps} fps` : undefined],
      ["Dropped frames", stats?.droppedFrames],
      ["Resolution", stats?.resolution],
      ["Codec", stats?.codec],
      ["Decoder", stats?.decoder],
    ] as [string, string | undefined][]
  ).filter((r): r is [string, string] => !!r[1]);
  return (
    <div className="absolute top-4 right-4 z-10 w-72 rounded-xl bg-kumo-base shadow-lg ring ring-kumo-line">
      <div className="flex items-center justify-between border-b border-kumo-hairline py-2 pr-2 pl-4">
        <Text variant="heading" as="h2">
          Statistics
        </Text>
        <Button variant="ghost" size="sm" shape="square" aria-label="Close statistics" icon={<XIcon />} onClick={onClose} />
      </div>
      {rows.length === 0 && <p className="px-4 py-3 text-base text-kumo-subtle">No numbers yet. They appear once the stream reports them.</p>}
      <dl className="grid gap-1.5 px-4 py-3 text-base empty:hidden">
        {rows.map(([k, v]) => (
          <div key={k} className="flex justify-between gap-4">
            <dt className="text-kumo-subtle">{k}</dt>
            <dd className="text-kumo-default">{v}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

// ---------- session settings dialog ----------

function SessionSettingsDialog({ open, onOpenChange, deviceId, deviceName }: { open: boolean; onOpenChange: (o: boolean) => void; deviceId: string; deviceName: string }) {
  const settings = useStore((s) => s.sessionSettings[deviceId] ?? s.sessionDefaults);
  const defaults = useStore((s) => s.sessionDefaults);
  const [query, setQuery] = useState("");
  const [confirmReset, setConfirmReset] = useState(false);
  const snapshot = useRef<SessionSettings | null>(null);
  useEffect(() => {
    if (open) {
      snapshot.current = settings;
      setQuery("");
    }
  }, [open]);
  const differ = differsFromDefaults(settings, defaults);

  const cancel = () => {
    const snap = snapshot.current;
    if (snap) for (const k of Object.keys(snap) as (keyof SessionSettings)[]) if (snap[k] !== getState().sessionSettings[deviceId]?.[k]) actions.setSessionSetting(deviceId, k, snap[k]);
    onOpenChange(false);
  };

  return (
    <>
      <Dialog.Root open={open} onOpenChange={(o) => (o ? onOpenChange(true) : cancel())}>
        <Dialog size="xl" className="session-settings flex max-h-[min(672px,calc(100svh-96px))] flex-col p-0">
          <div className="flex items-start justify-between gap-4 px-8 pt-7 pb-5">
            <div className="grid gap-1.5">
              <Dialog.Title className="text-lg font-semibold">Session settings</Dialog.Title>
              <Dialog.Description className="text-base text-kumo-subtle">
                {deviceName}. {differ === 0 ? "Everything matches your server defaults." : `${differ} ${differ === 1 ? "setting differs" : "settings differ"} from your server defaults.`}
              </Dialog.Description>
            </div>
            <Button variant="ghost" shape="square" aria-label="Close" icon={<XIcon />} onClick={cancel} />
          </div>
          <div className="px-8 pb-4">
            <SearchInput label="Search session settings" value={query} onChange={setQuery} />
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto border-t border-kumo-hairline px-8 py-5">
            <ScopeSettings fields={sessionFields} values={settings} query={query} onChange={(k, v) => actions.setSessionSetting(deviceId, k as keyof SessionSettings, v as never)} />
          </div>
          <div className="flex items-center gap-2 border-t border-kumo-hairline px-8 py-4">
            <Button variant="ghost" disabled={differ === 0} onClick={() => setConfirmReset(true)}>
              Reset to defaults
            </Button>
            <span className="flex-1" />
            <Button onClick={cancel}>Cancel</Button>
            <Button variant="primary" onClick={() => onOpenChange(false)}>
              Done
            </Button>
          </div>
        </Dialog>
      </Dialog.Root>
      <ConfirmDialog
        open={confirmReset}
        onOpenChange={setConfirmReset}
        tone="primary"
        title="Reset session settings?"
        description="Every session setting goes back to the defaults in Settings."
        confirm="Reset"
        onConfirm={() => {
          actions.resetSessionSettings(deviceId);
          snapshot.current = getState().sessionDefaults;
        }}
      />
    </>
  );
}

// ---------- page ----------

export function SessionPage({ id }: { id: string }) {
  const device = useStore((s) => s.devices.find((d) => d.id === id));
  const settings = useStore((s) => s.sessionSettings[id] ?? s.sessionDefaults);
  const stats = useStore((s) => s.streamStats[id]);
  const me = useStore((s) => s.me);
  const streamRef = useRef<HTMLDivElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const screenRef = useRef<HTMLDivElement>(null);
  const [fullscreen, setFullscreen] = useState(false);
  const [locked, setLocked] = useState(false);
  const [toolbarHidden, setToolbarHidden] = useState(false);
  const [hint, setHint] = useState(false);
  const [holding, setHolding] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  // Toolbar choices for this visit. The engine has no setting for them, so they are not saved.
  const [playAudio, setPlayAudio] = useState(true);
  const [monitor, setMonitor] = useState("Primary display");
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  const holdTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    document.title = `${device?.name ?? "Session"} | Remote`;
  }, [device?.name]);

  const lock = useCallback(async () => {
    const el = screenRef.current;
    if (!el) return;
    if (settings.gaming_mode) {
      try {
        await (el.requestPointerLock as (o?: { unadjustedMovement?: boolean }) => Promise<void>)({ unadjustedMovement: true });
      } catch {
        try {
          await el.requestPointerLock();
        } catch {
          /* pointer lock unavailable */
        }
      }
    }
    setToolbarHidden(true);
  }, [settings.gaming_mode]);

  const enterFullscreen = async () => {
    try {
      await rootRef.current?.requestFullscreen();
      const kb = (navigator as Navigator & { keyboard?: { lock?: (keys?: string[]) => Promise<void> } }).keyboard;
      // Always hold Escape so a single press doesn't drop full screen. With system shortcuts on, hold every key.
      const held = await (kb?.lock?.(settings.fullscreen_all_keys ? undefined : ["Escape"]) ?? Promise.reject())
        .then(() => true)
        .catch(() => false);
      if (held) {
        setHint(true);
        setTimeout(() => setHint(false), 5000);
      }
      await lock();
    } catch {
      toasts.add({ title: "Full screen isn't available in this browser", timeout: 3000 });
    }
  };

  const exitFullscreen = () => {
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  };

  useEffect(() => {
    const onFs = () => {
      const on = !!document.fullscreenElement;
      setFullscreen(on);
      if (!on) {
        setToolbarHidden(false);
        (navigator as Navigator & { keyboard?: { unlock?: () => void } }).keyboard?.unlock?.();
      }
    };
    const onLock = () => setLocked(document.pointerLockElement === screenRef.current);
    document.addEventListener("fullscreenchange", onFs);
    document.addEventListener("pointerlockchange", onLock);
    return () => {
      document.removeEventListener("fullscreenchange", onFs);
      document.removeEventListener("pointerlockchange", onLock);
    };
  }, []);

  // Hold Esc for 1 s in full screen to bring the toolbar back and free the mouse.
  useEffect(() => {
    if (!fullscreen) return;
    const down = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.repeat || holdTimer.current) return;
      setHolding(true);
      holdTimer.current = setTimeout(() => {
        document.exitPointerLock?.();
        setToolbarHidden(false);
        setHolding(false);
        holdTimer.current = null;
      }, 1000);
    };
    const up = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (holdTimer.current) clearTimeout(holdTimer.current);
      holdTimer.current = null;
      setHolding(false);
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
    };
  }, [fullscreen]);

  // The stream client renders into this element.
  useEffect(() => {
    if (!streamRef.current || !deviceById(id)) return;
    return backend.mountStream(id, streamRef.current) ?? undefined;
  }, [id]);

  if (!device) return <Redirect to="/devices" />;

  const DevIcon = deviceIcon(device.type);
  const end = async () => {
    if (!(await actions.endOwnSession(device.id)) && backendConnected) return;
    exitFullscreen();
    navigate(`/devices/${device.id}`);
  };
  const statsOpen = settings.show_performance_stats;

  return (
    <div ref={rootRef} className="flex h-svh flex-col bg-kumo-canvas">
      {!toolbarHidden && (
        <header className="flex h-[52px] shrink-0 items-center gap-3 border-b border-kumo-line px-4">
          <DevIcon size={16} className="text-kumo-subtle" aria-hidden />
          <Text as="h1" bold truncate DANGEROUS_className="min-w-0">
            {device.name}
          </Text>
          <span className="hidden sm:contents">
            <StatusBadge status="connected" />
            <Badge variant="secondary">{device.path}</Badge>
          </span>
          {stats && (
            <Meta className="hidden lg:flex">
              {stats.latencyMs != null && `${stats.latencyMs} ms`}
              {stats.resolution}
              {stats.fps != null && `${stats.fps} fps`}
            </Meta>
          )}
          <span className="flex-1" />
          {/* Phones get one More menu instead of a row of tools that would not fit. */}
          <DropdownMenu>
            <DropdownMenu.Trigger render={<Button variant="ghost" shape="square" aria-label="Session tools" icon={<DotsThreeVerticalIcon weight="bold" />} className="sm:hidden" />} />
            <DropdownMenu.Content align="end" className="w-60">
              <DropdownMenu.Sub>
                <DropdownMenu.SubTrigger icon={<KeyboardIcon />}>Send keys</DropdownMenu.SubTrigger>
                <DropdownMenu.SubContent>
                  {keys.map(([label, combo]) => (
                    <DropdownMenu.Item key={label} onClick={() => actions.sendKeys(device.id, combo)}>
                      {label}
                    </DropdownMenu.Item>
                  ))}
                </DropdownMenu.SubContent>
              </DropdownMenu.Sub>
              <DropdownMenu.Item icon={<ClipboardTextIcon />} onClick={() => actions.sendClipboard(device.id)}>
                Send clipboard
              </DropdownMenu.Item>
              <DropdownMenu.Item icon={playAudio ? <SpeakerSlashIcon /> : <SpeakerHighIcon />} onClick={() => setPlayAudio(!playAudio)}>
                {playAudio ? "Mute audio" : "Play audio"}
              </DropdownMenu.Item>
              <DropdownMenu.Item icon={<HeartbeatIcon />} selected={statsOpen} onClick={() => actions.setSessionSetting(device.id, "show_performance_stats", !statsOpen)}>
                Statistics
              </DropdownMenu.Item>
              <DropdownMenu.Item icon={fullscreen ? <ArrowsInIcon /> : <ArrowsOutIcon />} onClick={fullscreen ? exitFullscreen : enterFullscreen}>
                {fullscreen ? "Exit full screen" : "Full screen"}
              </DropdownMenu.Item>
              <DropdownMenu.Separator />
              <DropdownMenu.Item icon={<GearSixIcon />} onClick={() => setSettingsOpen(true)}>
                Session settings
              </DropdownMenu.Item>
            </DropdownMenu.Content>
          </DropdownMenu>
          <div className="hidden items-center gap-1 sm:flex">
            <SendKeysMenu deviceId={device.id} />
            <ToolButton label="Send clipboard" icon={<ClipboardTextIcon />} onClick={() => actions.sendClipboard(device.id)} />
            <ToolButton
              label={playAudio ? "Mute audio" : "Play audio"}
              icon={playAudio ? <SpeakerHighIcon /> : <SpeakerSlashIcon />}
              onClick={() => setPlayAudio(!playAudio)}
            />
            <DisplaysMenu displays={device.displays} value={monitor} onChange={setMonitor} />
            <ToolButton label="Statistics" icon={<HeartbeatIcon />} pressed={statsOpen} onClick={() => actions.setSessionSetting(device.id, "show_performance_stats", !statsOpen)} />
            {fullscreen ? (
              <ToolButton label="Exit full screen" icon={<ArrowsInIcon />} onClick={exitFullscreen} />
            ) : (
              <ToolButton label="Full screen" icon={<ArrowsOutIcon />} onClick={enterFullscreen} />
            )}
            <ToolButton label="Session settings" icon={<GearSixIcon />} onClick={() => setSettingsOpen(true)} />
          </div>
          <Button variant="destructive" icon={<PowerIcon />} onClick={() => setConfirmDisconnect(true)} className="hidden sm:inline-flex">
            Disconnect
          </Button>
          <Button variant="destructive" shape="square" aria-label="Disconnect" icon={<PowerIcon />} onClick={() => setConfirmDisconnect(true)} className="sm:hidden" />
        </header>
      )}

      <div
        ref={screenRef}
        className={cx("relative min-h-0 flex-1 overflow-hidden bg-[radial-gradient(ellipse_at_top_left,#1b1e4a_0%,#0b0b1f_45%,#000_100%)]", locked && "cursor-none")}
        onClick={() => fullscreen && toolbarHidden === false && lock()}
        aria-label={`Remote screen of ${device.name}`}
        role="application"
      >
        <div className="absolute top-3 left-1/2 z-10 flex -translate-x-1/2 items-center gap-2.5 rounded-full bg-kumo-base/90 py-1 pr-1 pl-3 text-sm text-kumo-default ring ring-kumo-line">
          <span className="size-2 rounded-full bg-kumo-success" aria-hidden />
          {me ? `${me.name} is controlling this computer` : "You are controlling this computer"}
          <Button size="xs" onClick={end}>
            Stop
          </Button>
        </div>

        {hint && (
          <div className="absolute top-14 left-1/2 z-10 -translate-x-1/2 rounded-lg bg-kumo-base px-4 py-2.5 text-base text-kumo-default shadow-lg ring ring-kumo-line" role="status">
            Full screen. Hold Esc to show the toolbar and free the mouse.
          </div>
        )}
        {holding && (
          <div className="absolute top-14 left-1/2 z-20 flex -translate-x-1/2 items-center gap-2 rounded-full bg-kumo-base px-3 py-1.5 text-sm text-kumo-default ring ring-kumo-line" role="status">
            <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden className="-rotate-90">
              <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeOpacity="0.2" strokeWidth="2" />
              <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeWidth="2" strokeDasharray="37.7" className="animate-[esc-hold_1s_linear_forwards]" />
            </svg>
            Keep holding Esc
          </div>
        )}

        {statsOpen && <StatsPanel onClose={() => actions.setSessionSetting(device.id, "show_performance_stats", false)} stats={stats} />}

        <div ref={streamRef} className="absolute inset-0" />
        {!backendConnected && (
          <div className="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
            <MonitorIcon size={32} className="text-kumo-subtle" aria-hidden />
            <Text variant="secondary">No stream. Connect a backend to show the remote screen here.</Text>
          </div>
        )}
      </div>

      <SessionSettingsDialog open={settingsOpen} onOpenChange={setSettingsOpen} deviceId={device.id} deviceName={device.name} />
      <ConfirmDialog
        open={confirmDisconnect}
        onOpenChange={setConfirmDisconnect}
        title={`Disconnect from ${device.name}?`}
        description="The session ends. You can connect again from Devices."
        confirm="Disconnect"
        onConfirm={end}
      />
    </div>
  );
}
