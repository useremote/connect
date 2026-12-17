import { useRef, useState, type ReactNode } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Loader } from "@cloudflare/kumo/components/loader";
import { Popover } from "@cloudflare/kumo/components/popover";
import { Slider } from "@cloudflare/kumo/components/slider";
import { Switch } from "@cloudflare/kumo/components/switch";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { SlidersHorizontalIcon, SpeakerHighIcon, SpeakerSlashIcon, XIcon } from "@phosphor-icons/react";
import { hasPendingStreamSettings, restartStream, resumeStream, type ViewerStats } from "../lib/stream";
import { isOwnerAccount } from "../lib/owner";
import { actions, failed, toasts, useStore } from "../lib/store";
import { backend } from "../lib/backend";
import { accessAtMost, accessLabel, accessModes } from "../lib/access";
import { ConfirmDialog } from "./common";
import { CustomSelect } from "./custom-select";
import { sessionFields } from "../lib/settings";
import { OrientationControl, ResolutionControl } from "./stream-display-controls";
import type { Access, SessionSettings } from "../lib/types";

type Row = [label: string, value: string | undefined];

const ms = (n: number | undefined) => (n === undefined ? undefined : `${n} ms`);
const tenths = (n: number) => Math.round(n * 10) / 10;
const fps = (n: number | undefined) => (n === undefined ? undefined : `${Math.round(n)} FPS`);

export function dashboardPathStatus(stats: ViewerStats | undefined) {
  const t = stats?.telemetry;
  if (t?.pingStalled) return "Dashboard reply overdue";
  if (t?.queueDelayMs !== undefined) return t.queueDelayMs > 150 ? "High dashboard delay" : "Dashboard responding";
  return "Measuring dashboard connection";
}

const ADVANCED_KEY = "remote.stats_advanced";
const readAdvanced = () => {
  try { return localStorage.getItem(ADVANCED_KEY) === "1"; } catch { return false; }
};

export function StreamStatsPanel({ stats, onClose }: { stats: ViewerStats | undefined; onClose: () => void }) {
  const owner = useStore(s => isOwnerAccount(s.me));
  const [advanced, setAdvanced] = useState(readAdvanced);
  const t = stats?.telemetry;
  const live = stats?.phase === "Connected" || stats?.phase === "Adapting";
  const toggle = (on: boolean) => {
    setAdvanced(on);
    try { localStorage.setItem(ADVANCED_KEY, on ? "1" : "0"); } catch { /* Storage may be unavailable. */ }
  };
  const host = stats?.engine;
  const picture = [stats?.resolution?.replace(" x ", " × "), stats?.codec].filter(Boolean).join(" · ");
  const simple: Row[] = [
    ["Connection", stats?.bitrate],
    ["Delay", ms(t?.rttMs)],
    ["Picture", picture || undefined],
    ["Smoothness", fps(t?.shownFps)],
  ];
  const details: Row[] = [
    ["Host round trip", ms(t?.hostRttMs)],
    ["Decode time", ms(t?.decodeMs)],
    ["Arrival jitter", ms(t?.jitterMs)],
    ["Dropped frames", t && String(t.droppedTotal)],
  ];
  if (owner) {
    details.push(
      ["Host encode", host?.encodeMsAvg == null ? undefined : ms(tenths(host.encodeMsAvg))],
      ["Host input to encode", host?.hostInputToEncodeMs == null ? undefined : ms(tenths(host.hostInputToEncodeMs))],
      ["Host capture", fps(host?.capturedFps)],
      ["Host encoder drops", host && String(host.encoderDrops)],
    );
  }
  const rows = (list: Row[]) => (
    <dl className="grid gap-1.5 text-sm">
      {list.map(([label, value]) => (
        <div key={label} className="flex justify-between gap-4">
          <dt className="text-kumo-subtle">{label}</dt>
          <dd className="text-right tabular-nums text-kumo-default">{value ?? "—"}</dd>
        </div>
      ))}
    </dl>
  );
  return (
    <section aria-label="Stream statistics" tabIndex={0} className="absolute top-12 right-4 z-10 max-h-[calc(100%-4rem)] w-80 max-w-[calc(100%-2rem)] overflow-y-auto rounded-xl bg-kumo-base shadow-lg ring ring-kumo-line">
      <div className="sticky top-0 flex items-center justify-between gap-2 border-b border-kumo-line bg-kumo-base py-2 pr-2 pl-4">
        <Text variant="heading" as="h2">
          Statistics
        </Text>
        <div className="flex items-center gap-2">
          <label className="flex items-center gap-2 text-sm text-kumo-subtle">
            Advanced
            <Switch aria-label="Advanced" checked={advanced} onCheckedChange={toggle} />
          </label>
          <Button variant="ghost" size="sm" shape="square" aria-label="Close statistics" icon={<XIcon />} onClick={onClose} />
        </div>
      </div>
      {!live && <p className="px-4 py-3 text-sm text-kumo-subtle">No live measurements available.</p>}
      {live && <div className="px-4 py-3" data-testid="stats-simple">{rows(simple)}</div>}
      {live && advanced && <div className="border-t border-kumo-line px-4 py-3" data-testid="stats-advanced">{rows(details)}</div>}
    </section>
  );
}

/** What covers the screen while there is no picture, and the note shown while a restart keeps the old one. */
export function StreamStatus({ stats, deviceId, ready = true, onReconnect }: { stats: ViewerStats | undefined; deviceId: string; ready?: boolean; onReconnect?: () => void }) {
  const phase = stats?.phase ?? "Connecting";
  if (phase === "Connected") return null;
  if (phase === "Adapting")
    return (
      <div className="absolute bottom-4 left-1/2 z-10 flex -translate-x-1/2 items-center gap-2 rounded-full bg-kumo-base/90 px-3 py-1.5 text-sm text-kumo-default ring ring-kumo-line" role="status">
        <Loader size="sm" aria-label="Restarting the stream" />
        {stats?.message}
      </div>
    );
  // The server ended the stream because this tab stayed in the background. It resumes by itself when the tab is back.
  if (phase === "Paused")
    return (
      <div className="absolute inset-0 z-[5] grid place-items-center p-6" role="status">
        <div className="grid max-w-sm justify-items-center gap-3 text-center text-base text-white">
          <p className="m-0 text-lg font-semibold">Paused</p>
          <p className="m-0" data-testid="stream-paused">{stats?.message}</p>
          <Button variant="primary" onClick={() => resumeStream(deviceId)}>Resume now</Button>
        </div>
      </div>
    );
  const busy = phase !== "Disconnected";
  // The stream ended. Whether the computer is back or not, one button starts a new stream to it.
  if (!busy && onReconnect)
    return (
      <div className="absolute inset-0 z-[5] grid place-items-center p-6" role="alert">
        <div className="grid max-w-sm justify-items-center gap-3 text-center text-base text-white">
          <p className="m-0 text-lg font-semibold">The stream ended</p>
          <p className="m-0" data-testid="stream-ended-reason">{stats?.message ?? "The session ended."}</p>
          <p className="m-0 text-sm text-white/70" data-testid="stream-ended-host">
            {ready ? "This computer is ready. Reconnect to start a new stream." : "This computer isn't sharing right now. Reconnect once it has started again."}
          </p>
          <Button variant={ready ? "primary" : "secondary"} onClick={onReconnect}>Reconnect</Button>
        </div>
      </div>
    );
  return (
    <div className="absolute inset-0 z-[5] grid place-items-center p-6" role={busy ? "status" : "alert"}>
      <div className="grid max-w-sm justify-items-center gap-3 text-center text-base text-white">
        {busy && <Loader size="lg" aria-label={phase === "Approval" ? "Waiting for approval" : "Connecting"} />}
        <p>{stats?.message ?? (busy ? "Connecting" : "The session ended.")}</p>
      </div>
    </div>
  );
}

/** One setting of the stream panel: its name above, its control below at the full width of the panel. */
function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div role="group" aria-label={label} className="grid gap-1.5">
      <span aria-hidden className="text-sm text-kumo-default">{label}</span>
      {children}
    </div>
  );
}

const accessText: Record<Access, string> = {
  view: "You can watch. Keyboard and mouse input stop.",
  user: "Keyboard and mouse work. Elevated keys and administrator windows stay off.",
  full: "Keyboard and mouse work, including elevated keys and administrator windows when the computer allows them.",
};

/** The levels this person may pick now, each with the reason it is off, or an empty string. */
function useAccessLevels(deviceId: string, stats: ViewerStats | undefined) {
  const maximum = useStore(st => st.devices.find(d => d.id === deviceId)?.access);
  const ready = stats?.phase === "Connected" && !!stats.sessionId;
  return (level: Access) => !ready ? "Connect to change the access level."
    : maximum && !accessAtMost(level, maximum) ? `Your access to this device is ${accessLabel[maximum]}.` : "";
}

const segmentTrack = "grid grid-cols-3 gap-1 rounded-xl bg-kumo-tint p-1";
const segmentButton = "h-8 w-full min-w-0 justify-center whitespace-nowrap rounded-lg px-1 text-sm aria-pressed:bg-kumo-base aria-pressed:text-kumo-default aria-pressed:shadow-sm aria-pressed:ring aria-pressed:ring-kumo-line";

const scalingOptions = [
  ["fit", "Fit"], ["fill", "Fill"], ["native", "Actual size"],
] as const;

/** The three session levels as buttons. Picking one opens a confirmation, which the caller owns. */
function AccessControl({ stats, reasonFor, onPick }: { stats: ViewerStats | undefined; reasonFor: (level: Access) => string; onPick: (level: Access) => void }) {
  const current = stats?.access;
  const blocked = accessModes.filter(level => reasonFor(level));
  return (
    <Field label="Access">
      <div role="group" aria-label="Access level" className={segmentTrack}>
        {accessModes.map(level => (
          <Button key={level} size="sm" variant="ghost" aria-pressed={current === level}
            className={segmentButton}
            disabled={!!reasonFor(level)} title={reasonFor(level) || undefined} onClick={() => { if (current !== level) onPick(level); }}>
            {accessLabel[level]}
          </Button>
        ))}
      </div>
      {blocked.length > 0 && <p className="text-sm text-kumo-subtle">{reasonFor(blocked[0])}</p>}
    </Field>
  );
}

/** Basic stream controls in the toolbar: picture, scaling, sound and access. Everything else is under Advanced. */
export function StreamControls({ deviceId, stats, onAdvanced }: { deviceId: string; stats: ViewerStats | undefined; onAdvanced: () => void }) {
  const s = useStore(st => st.sessionSettings[deviceId] ?? st.sessionDefaults);
  const selectPortal = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [target, setTarget] = useState<Access>();
  const reasonFor = useAccessLevels(deviceId, stats);
  const switchTo = async () => {
    if (!target || !stats?.sessionId) return;
    try {
      await backend.setSessionAccess(stats.sessionId, target);
      toasts.add({ title: `Switching to ${accessLabel[target]}`, timeout: 5000 });
    } catch (e) {
      failed("Couldn't change the access level", e);
    }
  };
  const set = <K extends keyof SessionSettings>(key: K, value: SessionSettings[K]) => actions.setSessionSetting(deviceId, key, value);
  // Resolution and frame rate reach the host only when the stream starts again.
  const pending = hasPendingStreamSettings(stats, s);
  return (
    <>
    <Popover open={open} onOpenChange={setOpen}>
      <Tooltip content="Stream settings" side="bottom" render={<Popover.Trigger render={<Button variant="ghost" shape="square" aria-label="Stream settings" icon={<SlidersHorizontalIcon />} />} />} />
      <Popover.Content side="bottom" align="end" className="w-[22rem] max-w-[calc(100vw-2rem)] p-0 motion-reduce:transition-none">
        {/* The menus must stay above the scrolling controls and inside the popover's focus boundary. */}
        <div ref={selectPortal} className="relative z-10" />
        <div className="max-h-[var(--available-height)] overflow-y-auto">
          <div className="grid gap-3 px-4 py-3">
            <Popover.Title className="text-base font-semibold">Stream</Popover.Title>
            <Field label="Resolution">
              <ResolutionControl deviceId={deviceId} stats={stats} s={s} container={selectPortal} />
            </Field>
            <Field label="Orientation">
              <OrientationControl deviceId={deviceId} stats={stats} container={selectPortal} />
            </Field>
            <Field label="Frame rate">
              <CustomSelect field={sessionFields.find(f => f.key === "stream_fps")!} container={selectPortal} className="w-full" value={s.stream_fps} onChange={v => set("stream_fps", Number(v))} />
            </Field>
            <Field label="Scaling">
              <div role="group" aria-label="Scaling mode" className={segmentTrack}>
                  {scalingOptions.map(([value, label]) => (
                    <Button key={value} variant="ghost" size="sm" className={segmentButton} aria-pressed={s.stream_scale === value}
                      onClick={() => set("stream_scale", value)}>{label}</Button>
                  ))}
              </div>
            </Field>
            <Field label="Volume">
              <div className="flex items-center gap-2">
                <Slider size="sm" className="flex-1" min={0} max={100} step={1} value={s.playback_volume} disabled={s.playback_muted}
                  format={{ style: "unit", unit: "percent" }} getAriaLabel={() => "Volume"} onValueChange={v => set("playback_volume", Array.isArray(v) ? v[0] : (v as number))} />
                <Button variant="ghost" shape="square" aria-label={s.playback_muted ? "Unmute" : "Mute"} aria-pressed={s.playback_muted}
                  icon={s.playback_muted ? <SpeakerSlashIcon /> : <SpeakerHighIcon />} onClick={() => set("playback_muted", !s.playback_muted)} />
              </div>
            </Field>
            <AccessControl stats={stats} reasonFor={reasonFor} onPick={level => { setOpen(false); setTarget(level); }} />
          </div>
          <div className="flex items-center justify-between gap-3 border-t border-kumo-line px-4 py-3">
            <span className="text-sm text-kumo-subtle" role="status">{pending ? "Changes apply when the stream restarts." : stats?.phase === "Connected" ? "Up to date." : "Changes apply on connection."}</span>
            <div className="flex items-center gap-2">
              <Button size="sm" onClick={() => { setOpen(false); onAdvanced(); }}>Advanced</Button>
              <Button size="sm" variant="primary" disabled={!pending} onClick={() => restartStream(deviceId)}>
                Apply now
              </Button>
            </div>
          </div>
        </div>
      </Popover.Content>
    </Popover>
    <ConfirmDialog open={!!target} onOpenChange={o => !o && setTarget(undefined)} tone="primary"
      title={`Switch to ${target ? accessLabel[target] : "this level"}?`}
      description={target && `${accessText[target]} The stream restarts. Raising the level may ask you to confirm it's you.`}
      confirm="Switch" onConfirm={() => void switchTo()} />
    </>
  );
}
