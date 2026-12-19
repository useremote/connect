import { Keys } from "@remote/ui/keys";
import { PreferenceBackup } from "../components/preference-backup";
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
  ChartLineIcon,
  CommandIcon,
  DotsThreeIcon,
  GearSixIcon,
  KeyboardIcon,
  MouseSimpleIcon,
  PowerIcon,
  SpeakerHighIcon,
  SpeakerSlashIcon,
  XIcon,
} from "@phosphor-icons/react";
import type { Access, SessionSettings } from "../lib/types";
import { defaultConnectAccess } from "../lib/access";
import { MonitorPicker } from "../components/monitor-picker";
import { Participants } from "../components/participants";
import { applyViewerSettings, hasPendingStreamSettings, restartStream, type ViewerPhase, type ViewerStats } from "../lib/stream";
import { backend } from "../lib/backend";
import { Redirect, navigate } from "../lib/router";
import { actions, deviceById, differsFromDefaults, getState, setState, toasts, useStore } from "../lib/store";
import { deviceIcon } from "../lib/icons";
import { AdvancedSection, ConfirmDialog, Meta, SearchInput, cx } from "../components/common";
import { ScopeSettings } from "../components/scope-settings";
import { AccessPill } from "../components/access-countdown";
import { ShortcutReferenceDialog, ShortcutSettings } from "../components/shortcut-reference";
import { TransferMenu, TransferOverlay } from "../components/transfer";
import { StreamControls, StreamStatsPanel, StreamStatus } from "../components/stream-panels";
import { sessionAdvancedFields, sessionDialogFields } from "../lib/settings";
import { combos } from "../lib/shortcuts";
import { BRAND } from "../lib/brand";

const keys: [string, string][] = combos.map(c => [c.label, c.id]);

function ToolButton({ label, icon, onClick, pressed, disabled, reason }: { disabled?: boolean; label: string; icon: ReactNode; onClick?: () => void; pressed?: boolean; reason?: string }) {
  const button = <Button variant="ghost" shape="square" aria-label={label} aria-description={disabled ? reason : undefined} disabled={disabled} aria-pressed={pressed} icon={icon} onClick={onClick} className={cx(pressed && "bg-kumo-tint")} />;
  return (
    <Tooltip
      content={disabled && reason ? `${label}. ${reason}` : label}
      side="bottom"
      render={disabled && reason ? <span className="inline-flex" tabIndex={0} aria-label={label + ". " + reason} title={reason}>{button}</span> : button}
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
      </DropdownMenu.Content>
    </DropdownMenu>
  );
}

// ---------- session settings dialog ----------

function SessionSettingsDialog({ open, onOpenChange, deviceId, deviceName, stats }: { open: boolean; onOpenChange: (o: boolean) => void; deviceId: string; deviceName: string; stats: ViewerStats | undefined }) {
  const settings = useStore((s) => s.sessionSettings[deviceId] ?? s.sessionDefaults);
  const defaults = useStore((s) => s.sessionDefaults);
  const [query, setQuery] = useState("");
  const [confirmReset, setConfirmReset] = useState(false);
  const [referenceOpen, setReferenceOpen] = useState(false);
  const snapshot = useRef<SessionSettings | null>(null);
  useEffect(() => {
    if (open) {
      snapshot.current = settings;
      setQuery("");
    }
  }, [open]);
  const differ = differsFromDefaults(settings, defaults);
  const pending = hasPendingStreamSettings(stats, settings);

  const cancel = () => {
    const snap = snapshot.current;
    if (snap) actions.restoreSessionSettings(deviceId, snap);
    onOpenChange(false);
  };

  return (
    <>
      <Dialog.Root open={open} onOpenChange={(o) => (o ? onOpenChange(true) : cancel())}>
        <Dialog size="xl" className="session-settings flex max-h-[min(672px,calc(100svh-96px))] flex-col p-0">
          <div className="flex items-start justify-between gap-4 px-8 pt-7 pb-5">
            <div className="grid gap-1.5">
              <Dialog.Title className="text-lg font-semibold">Session settings</Dialog.Title>
              <Dialog.Description className="text-base text-kumo-subtle">{deviceName}</Dialog.Description>
            </div>
            <Button variant="ghost" shape="square" aria-label="Close" icon={<XIcon />} onClick={cancel} />
          </div>
          <div className="flex flex-wrap items-center gap-3 px-8 pb-4">
            <div className="min-w-48 flex-1">
              <SearchInput label="Search session settings" value={query} onChange={setQuery} />
            </div>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto border-t border-kumo-hairline px-8 py-5">
            <div className="grid gap-6">
            <ScopeSettings fields={sessionDialogFields} extra={<AdvancedSection forceOpen={!!query.trim()}>
              <ScopeSettings fields={sessionAdvancedFields} showNoMatches={false} values={settings} query={query} onChange={(k, v) => actions.setSessionSetting(deviceId, k as keyof SessionSettings, v as never)} defaults={getState().sessionDefaults} onResetMany={entries => actions.restoreSessionSettings(deviceId, { ...settings, ...entries } as SessionSettings)} />
              <ShortcutSettings deviceId={deviceId} onReference={() => setReferenceOpen(true)} />
              <PreferenceBackup deviceId={deviceId} />
            </AdvancedSection>} values={settings} query={query} onChange={(k, v) => actions.setSessionSetting(deviceId, k as keyof SessionSettings, v as never)} defaults={getState().sessionDefaults} onResetMany={entries => actions.restoreSessionSettings(deviceId, { ...settings, ...entries } as SessionSettings)} />
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2 border-t border-kumo-hairline px-4 py-4 sm:px-8">
            <Button variant="ghost" disabled={differ === 0} onClick={() => setConfirmReset(true)}>
              Reset to defaults
            </Button>
            <span className="flex-1" />
            <Button onClick={cancel}>Cancel</Button>
            <Button variant={pending ? "secondary" : "primary"} onClick={() => onOpenChange(false)}>Done</Button>
            {pending && <Button variant="primary" onClick={() => {
              onOpenChange(false);
              restartStream(deviceId);
            }}>
              Apply & reconnect
            </Button>}
          </div>
        </Dialog>
      </Dialog.Root>
      <ShortcutReferenceDialog open={referenceOpen} onOpenChange={setReferenceOpen} deviceId={deviceId} />
      <ConfirmDialog
        open={confirmReset}
        onOpenChange={setConfirmReset}
        tone="primary"
        title="Reset session settings?"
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

const phaseVariant = (phase: ViewerPhase) => (phase === "Connected" ? "success" : phase === "Disconnected" ? "neutral" : "warning");
const phaseLabel: Partial<Record<ViewerPhase, string>> = { Approval: "Waiting for approval", Adapting: "Restarting" };

export function SessionPage({ id, requestedAccess = defaultConnectAccess }: { id: string; requestedAccess?: Access }) {
  useEffect(() => {
    try {
      for (let i = localStorage.length - 1; i >= 0; i--) {
        const key = localStorage.key(i);
        if (key?.startsWith("remote.monitors.")) localStorage.removeItem(key);
      }
    } catch { /* Storage may be unavailable. */ }
  }, []);

  const device = useStore((s) => s.devices.find((d) => d.id === id));
  const expiresAt = useStore((s) => s.me?.expiresAt);
  const settings = useStore((s) => s.sessionSettings[id] ?? s.sessionDefaults);
  const stats = useStore((s) => s.streamStats[id]) as ViewerStats | undefined;
  const connected = stats?.phase === "Connected";
  const access = stats?.access;
  const canInput = connected && stats.permissions?.input === true;
  const canSendKeys = canInput && access !== "view" && stats.permissions?.elevated === true;
  const virtualDisplay = device?.health?.virtualDisplay;
  const selected = stats?.displayId ?? device?.settings.displayId ?? -1;
  const streamRef = useRef<HTMLDivElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const screenRef = useRef<HTMLDivElement>(null);
  const [fullscreen, setFullscreen] = useState(!!document.fullscreenElement);
  const [locked, setLocked] = useState(false);
  const [toolbarHidden, setToolbarHidden] = useState(!!document.fullscreenElement);
  const [hint, setHint] = useState(false);
  const [holding, setHolding] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [referenceOpen, setReferenceOpen] = useState(false);
  // Local mute is independent of the host speaker setting.
  const playAudio = !settings.playback_muted;
  const setPlayAudio = (on: boolean) => actions.setSessionSetting(id, "playback_muted", !on);
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  const holdTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    document.title = `${device?.name ?? "Session"} | ${BRAND}`;
  }, [device?.name]);

  const lockUnavailable = !connected ? "Connect first." : !canInput ? "This session cannot send input." : !screenRef.current?.requestPointerLock ? "This browser cannot lock the mouse." : "";
  const lockMouse = useCallback(async () => {
    const el = screenRef.current;
    if (!el || !canInput) return;
    try {
      await (el.requestPointerLock as (o?: { unadjustedMovement?: boolean }) => Promise<void>)({ unadjustedMovement: true });
    } catch {
      try {
        await el.requestPointerLock();
      } catch {
        toasts.add({ title: "The browser did not lock the mouse", timeout: 5000 });
      }
    }
  }, [canInput]);
  const toggleLock = () => {
    if (document.pointerLockElement) document.exitPointerLock?.();
    else void lockMouse();
  };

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
      setToolbarHidden(true);
    } catch {
      toasts.add({ title: "Full screen isn't available in this browser", timeout: 5000 });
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

  // Ctrl+Shift+Alt+X leaves full screen. Holding Esc for 1 s brings the toolbar back and frees a locked mouse.
  useEffect(() => {
    if (!fullscreen && !locked) return;
    const down = (e: KeyboardEvent) => {
      if (fullscreen && e.code === "KeyX" && e.ctrlKey && e.shiftKey && e.altKey) {
        e.preventDefault();
        exitFullscreen();
        return;
      }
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
  }, [fullscreen, locked]);

  // ? opens the shortcut reference, but never while typing in a field, inside the picture or over a dialog.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "?" || e.ctrlKey || e.altKey || e.metaKey || e.defaultPrevented) return;
      const t = e.target instanceof Element ? e.target : null;
      if (t?.closest("input, textarea, select, canvas, [contenteditable], [role=textbox], [role=combobox], [role=dialog], [role=alertdialog]")) return;
      if (document.querySelector("[role=dialog], [role=alertdialog]")) return;
      e.preventDefault();
      setReferenceOpen(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Volume, mute, scaling and enhancement apply to the open stream without reconnecting.
  useEffect(() => applyViewerSettings(id), [id, settings, connected]);

  useEffect(() => {
    if (!canInput && document.pointerLockElement && document.pointerLockElement === screenRef.current) document.exitPointerLock?.();
  }, [canInput]);

  // A new stream after this one ended, at the access level the last one had.
  const lastAccess = useRef<Access>(requestedAccess);
  if (access) lastAccess.current = access;
  const [again, setAgain] = useState(0);
  const reconnect = () => {
    // Forget how the last stream ended, or mounting would show it again.
    setState((s) => ({ streamStats: Object.fromEntries(Object.entries(s.streamStats).filter(([key]) => key !== id)) }));
    setAgain((n) => n + 1);
  };

  // A stream that ran out of retries because the computer went away starts again by itself once it is back.
  const ready = !!device && device.status !== "offline" && device.health?.enabled !== false;
  const wasReady = useRef(ready);
  useEffect(() => {
    if (ready && !wasReady.current && stats?.phase === "Disconnected" && stats.retryable) reconnect();
    wasReady.current = ready;
  }, [ready, stats?.phase, stats?.retryable]);

  // The stream client renders into this element.
  useEffect(() => {
    if (!streamRef.current || !deviceById(id)) return;
    return backend.mountStream(id, streamRef.current, again ? lastAccess.current : requestedAccess) ?? undefined;
  }, [id, requestedAccess, again]);

  if (!device) return <Redirect to="/devices" />;

  const DevIcon = deviceIcon(device.type);
  const end = async () => {
    await actions.endOwnSession(device.id);
    exitFullscreen();
    navigate(`/devices/${device.id}`);
  };
  const statsOpen = settings.show_performance_stats;
  const phase = stats?.phase ?? "Connecting";

  return (
    <div ref={rootRef} className="flex h-svh flex-col bg-kumo-canvas">
      {fullscreen && toolbarHidden && !settings.hide_fs_handle && (
        <div className="absolute left-1/2 top-0 z-20 -translate-x-1/2">
          <Button size="sm" onClick={() => { document.exitPointerLock?.(); setToolbarHidden(false); }}>Show toolbar</Button>
        </div>
      )}
      {!toolbarHidden && (
        <header className={cx("flex h-[52px] shrink-0 items-center gap-1.5 border-b border-kumo-line px-2 sm:gap-3 sm:px-4",
          expiresAt && "max-sm:h-auto max-sm:flex-wrap max-sm:py-2")}>
          <DevIcon size={16} className="shrink-0 text-kumo-subtle" aria-hidden />
          <Text as="h1" bold truncate DANGEROUS_className="min-w-0">
            {device.name}
          </Text>
          <Badge appearance="dot" variant={phaseVariant(phase)} className="shrink-0">{phaseLabel[phase] ?? phase}</Badge>
          {connected && (
            <Meta className="hidden md:flex">
              {stats.resolution}
              {stats.fps != null && `${stats.fps} fps`}
              {stats.latencyMs != null && `${stats.latencyMs} ms`}
            </Meta>
          )}
          <span className="flex-1" />
          <AccessPill expiresAt={expiresAt} />
          <div className={cx("contents", expiresAt && "max-sm:flex max-sm:w-full max-sm:items-center max-sm:justify-end max-sm:gap-1.5")}>
          {/* One group, so every button sits the same distance from the next and only the dividers add room. */}
          <div className="flex items-center gap-1">
          <MonitorPicker id={id} selected={selected} offer={virtualDisplay} onAdvanced={() => setSettingsOpen(true)} reason={!connected ? "Connect to change displays." :
            stats.permissions?.displays !== true ? "Display changes are not allowed." : ""} />
          <TransferMenu deviceId={device.id} permissions={stats?.permissions} connected={connected} />
          <Participants stats={stats} />
          {/* Compact screens group secondary tools in one menu. */}
          <DropdownMenu>
            <DropdownMenu.Trigger render={<Button variant="ghost" shape="square" aria-label="Session tools" icon={<DotsThreeIcon />} className="lg:hidden" />} />
            <DropdownMenu.Content align="end" className="w-60">
              {canSendKeys && <DropdownMenu.Sub>
                <DropdownMenu.SubTrigger icon={<KeyboardIcon />}>Send keys</DropdownMenu.SubTrigger>
                <DropdownMenu.SubContent>
                  {keys.map(([label, combo]) => (
                    <DropdownMenu.Item key={label} onClick={() => actions.sendKeys(device.id, combo)}>
                      {label}
                    </DropdownMenu.Item>
                  ))}
                </DropdownMenu.SubContent>
              </DropdownMenu.Sub>}
              <DropdownMenu.Item disabled={!locked && !!lockUnavailable} icon={<MouseSimpleIcon />} selected={locked} onClick={toggleLock}>
                {locked ? "Unlock mouse" : lockUnavailable ? `Lock mouse. ${lockUnavailable}` : "Lock mouse"}
              </DropdownMenu.Item>
              <DropdownMenu.Item disabled={!stats?.audioAvailable} icon={playAudio ? <SpeakerSlashIcon /> : <SpeakerHighIcon />} onClick={() => setPlayAudio(!playAudio)}>
                {playAudio ? "Mute audio" : "Play audio"}
              </DropdownMenu.Item>
              <DropdownMenu.Item icon={<ChartLineIcon />} selected={statsOpen} onClick={() => actions.setSessionSetting(device.id, "show_performance_stats", !statsOpen)}>
                Statistics
              </DropdownMenu.Item>
              <DropdownMenu.Item disabled={!fullscreen && !document.fullscreenEnabled} icon={fullscreen ? <ArrowsInIcon /> : <ArrowsOutIcon />} onClick={fullscreen ? exitFullscreen : enterFullscreen}>
                {fullscreen ? "Exit full screen" : "Full screen"}
              </DropdownMenu.Item>
              <DropdownMenu.Separator />
              <DropdownMenu.Item icon={<CommandIcon />} onClick={() => setReferenceOpen(true)}>
                Keyboard shortcuts
              </DropdownMenu.Item>
              <DropdownMenu.Item icon={<GearSixIcon />} onClick={() => setSettingsOpen(true)}>
                Session settings
              </DropdownMenu.Item>
            </DropdownMenu.Content>
          </DropdownMenu>
          <div className="hidden items-center gap-1 lg:contents">
            {canSendKeys && <SendKeysMenu deviceId={device.id} />}
            <ToolButton label={locked ? "Unlock mouse" : "Lock mouse"} icon={<MouseSimpleIcon />} pressed={locked} disabled={!locked && !!lockUnavailable} reason={lockUnavailable} onClick={toggleLock} />
            <ToolButton
              disabled={!stats?.audioAvailable}
              label={playAudio ? "Mute audio" : "Play audio"}
              icon={playAudio ? <SpeakerHighIcon /> : <SpeakerSlashIcon />}
              onClick={() => setPlayAudio(!playAudio)}
            />
            <span aria-hidden className="mx-1 h-5 w-px bg-kumo-line" />
            <ToolButton label="Statistics" icon={<ChartLineIcon />} pressed={statsOpen} onClick={() => actions.setSessionSetting(device.id, "show_performance_stats", !statsOpen)} />
            {fullscreen ? (
              <ToolButton label="Exit full screen" icon={<ArrowsInIcon />} onClick={exitFullscreen} />
            ) : (
              <ToolButton disabled={!document.fullscreenEnabled} label="Full screen" icon={<ArrowsOutIcon />} onClick={enterFullscreen} />
            )}
            <span aria-hidden className="mx-1 h-5 w-px bg-kumo-line" />
            <ToolButton label="Keyboard shortcuts" icon={<CommandIcon />} onClick={() => setReferenceOpen(true)} />
            <ToolButton label="Session settings" icon={<GearSixIcon />} onClick={() => setSettingsOpen(true)} />
          </div>
          <StreamControls deviceId={device.id} stats={stats} onAdvanced={() => setSettingsOpen(true)} />
          </div>
          <Button variant="destructive" icon={<PowerIcon />} onClick={() => setConfirmDisconnect(true)} className="hidden lg:inline-flex">
            Disconnect
          </Button>
          <Button variant="destructive" shape="square" aria-label="Disconnect" icon={<PowerIcon />} onClick={() => setConfirmDisconnect(true)} className="lg:hidden" />
          </div>
        </header>
      )}

      <div
        ref={screenRef}
        className={cx("relative z-0 min-h-0 flex-1 overflow-hidden bg-black", locked && "cursor-none")}
        onClick={() => {
          if (fullscreen && toolbarHidden === false) setToolbarHidden(true);
        }}
        aria-label={`Remote screen of ${device.name}`}
        role="application"
      >
        {hint && (
          <div className="absolute top-14 left-1/2 z-10 -translate-x-1/2 rounded-lg bg-kumo-base px-4 py-2.5 text-base text-kumo-default shadow-lg ring ring-kumo-line" role="status">
            <div className="grid gap-2">
              <span className="font-medium">Full screen</span>
              <span className="flex items-center gap-2"><Keys keys="Ctrl+Shift+Alt+X" /> exits full screen</span>
              <span className="flex items-center gap-2">Hold <Keys keys="Esc" /> to free the mouse</span>
            </div>
          </div>
        )}
        {locked && !fullscreen && !holding && (
          <div className="absolute top-3 left-1/2 z-10 -translate-x-1/2 rounded-full bg-kumo-base px-3 py-1.5 text-sm text-kumo-default ring ring-kumo-line" role="status">
            <span className="flex items-center gap-2">Mouse locked. Press <Keys keys="Esc" /> to release it.</span>
          </div>
        )}
        {holding && (
          <div className="absolute top-14 left-1/2 z-20 flex -translate-x-1/2 items-center gap-2 rounded-full bg-kumo-base px-3 py-1.5 text-sm text-kumo-default ring ring-kumo-line" role="status">
            <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden className="-rotate-90">
              <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeOpacity="0.2" strokeWidth="2" />
              <circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" strokeWidth="2" strokeDasharray="37.7" className="motion-safe:animate-[esc-hold_1s_linear_forwards]" />
            </svg>
            Keep holding Esc
          </div>
        )}

        {statsOpen && <StreamStatsPanel onClose={() => actions.setSessionSetting(device.id, "show_performance_stats", false)} stats={stats} />}

        <StreamStatus stats={stats} deviceId={device.id} ready={ready} onReconnect={reconnect} />
        <TransferOverlay deviceId={device.id} deviceName={device.name} />
        {/* Flex with auto margins centres an actual-size picture and still scrolls to every edge of a larger one. */}
        <div ref={streamRef} className="absolute inset-0 flex overflow-auto" />
      </div>

      <ShortcutReferenceDialog open={referenceOpen} onOpenChange={setReferenceOpen} deviceId={device.id} />
      <SessionSettingsDialog open={settingsOpen} onOpenChange={setSettingsOpen} deviceId={device.id} deviceName={device.name} stats={stats} />
      <ConfirmDialog
        open={confirmDisconnect}
        onOpenChange={setConfirmDisconnect}
        title={`Disconnect from ${device.name}?`}
        confirm="Disconnect"
        onConfirm={end}
      />
    </div>
  );
}
