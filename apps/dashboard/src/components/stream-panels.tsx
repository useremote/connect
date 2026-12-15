import { useRef, type ReactNode } from "react";
import { Button } from "@cloudflare/kumo/components/button";
import { Loader } from "@cloudflare/kumo/components/loader";
import { Popover } from "@cloudflare/kumo/components/popover";
import { Select } from "@cloudflare/kumo/components/select";
import { Slider } from "@cloudflare/kumo/components/slider";
import { Switch } from "@cloudflare/kumo/components/switch";
import { Tabs } from "@cloudflare/kumo/components/tabs";
import { Text } from "@cloudflare/kumo/components/text";
import { Tooltip } from "@cloudflare/kumo/components/tooltip";
import { SlidersHorizontalIcon, SpeakerHighIcon, SpeakerSlashIcon, XIcon } from "@phosphor-icons/react";
import { hasPendingStreamSettings, restartStream, type ViewerStats } from "../lib/stream";
import { actions, useStore } from "../lib/store";
import { sessionFields } from "../lib/settings";
import type { SessionSettings } from "../lib/types";

type Row = [label: string, value: string | undefined, unavailable?: string];

const ms = (n: number | undefined) => (n === undefined ? undefined : `${n} ms`);
const tenths = (n: number) => `${Math.round(n * 10) / 10}`;
const fps = (n: number | undefined) => (n === undefined ? undefined : `${Math.round(n)} fps`);
const pressureText = { network: "network delay", decoder: "this device falling behind" };

export function dashboardPathStatus(stats: ViewerStats | undefined) {
  const t = stats?.telemetry;
  if (t?.pingStalled) return "Dashboard reply overdue";
  if (t?.queueDelayMs !== undefined) return t.queueDelayMs > 150 ? "High dashboard delay" : "Dashboard responding";
  return "Measuring dashboard connection";
}

/** Live measurements, grouped by where the time goes. Stages nobody measures say so instead of hiding. */
export function StreamStatsPanel({ stats, onClose }: { stats: ViewerStats | undefined; onClose: () => void }) {
  const isOwner = useStore((s) => s.me?.role === "Admin");
  const t = stats?.telemetry;
  const live = stats?.phase === "Connected" || stats?.phase === "Adapting";
  const adapt = stats?.adapt;
  // The host engine's counters (engine README, "Stream statistics"). Like encoders and load, they are the owner's.
  // Older engines and hosts, and hosts without Share system details, report none.
  const e = stats?.engine;
  const fromHost = (value: string | undefined, why: string): [string | undefined, string] =>
    [e ? value : undefined, e ? why : isOwner ? "Not reported by the host" : "Shown to the owner only"];
  const groups: [string, Row[], note?: string][] = [
    ["Latency", [
      ["Host encode", ...fromHost(e && e.encodeMsAvg !== null ? `${tenths(e.encodeMsAvg)} ms, p95 ${tenths(e.encodeMsP95 ?? e.encodeMsAvg)} ms` : undefined, "No frames encoded just now")],
      ["Input to encode, host only", ...fromHost(e && e.hostInputToEncodeMs !== null ? `${tenths(e.hostInputToEncodeMs)} ms` : undefined, "Needs input and a fresh picture")],
      ["Host round trip to dashboard", ms(t?.hostRttMs), "Waiting for a reply"],
      ["Dashboard round trip", ms(t?.rttMs), "Waiting for a reply"],
      ["Added dashboard delay", t?.pingStalled ? "Reply overdue" : ms(t?.queueDelayMs), "Waiting for a reply"],
      ["Decode", ms(t?.decodeMs), "No frames decoded yet"],
      ["Draw", ms(t?.renderMs), "No frames drawn yet"],
      ["Input to display", undefined, "Not reported by the browser"],
    ], e && "Host rows are measured inside the host computer only. They leave out the network, decoding and the display, so they are not end-to-end latency."],
    ["Frames", [
      ["Received", t && `${t.receivedFps} fps`],
      ["Shown", t && `${t.shownFps} fps`],
      ["Dropped by this browser", t && `${t.droppedFrames} now, ${t.droppedTotal} this connection`],
      ["Captured by the host", ...fromHost(fps(e?.capturedFps), "")],
      ["Encoded by the host", ...fromHost(fps(e?.encodedFps), "")],
      ["Missed by host capture", ...fromHost(e?.captureMissed === null ? undefined : String(e?.captureMissed), "Not counted by this capture method")],
      ["Host encoder failures", ...fromHost(e && String(e.encoderDrops), "")],
      ["Replaced in encoder queue", ...fromHost(e && String(e.encoderQueueOverflows), "")],
      ["Waiting to decode", t && String(t.decodeQueue)],
      ["Arrival jitter", ms(t?.jitterMs), "Needs a moving picture"],
    ], e && "Host counts are totals since the stream or its display started."],
    ["Network", [
      ["Dashboard connection", dashboardPathStatus(stats)],
      ["Received bitrate", t && `${(t.receivedKbps / 1000).toFixed(2)} Mbps`],
      ["Connection type", stats?.network?.type, "Not offered by this browser"],
      ["Browser estimate", stats?.network?.downlinkMbps !== undefined ? `${stats.network.downlinkMbps} Mbps` : undefined, "Not offered by this browser"],
    ]],
    ["Stream", [
      ["Resolution", stats?.resolution],
      ["Codec", stats?.codec],
      ["Decoder", stats?.decoder],
      ["Hardware preference", stats?.hardwareDecode === undefined ? undefined : stats.hardwareDecode ? "Supported configuration" : "Unsupported configuration"],
      ["Time to first picture", ms(stats?.startupMs)],
      ["Bitrate ceiling", adapt && adapt.ceilingKbps > 0 ? `${adapt.ceilingKbps / 1000} Mbps, ${adapt.manualCeiling ? "manual" : "estimated"}` : undefined, "Waiting for the first sample"],
      ["Adaptation", !adapt ? undefined : !adapt.enabled ? "Off" : adapt.held ? `${adapt.held} for ${pressureText[adapt.pressure ?? "network"]}` : "At configured quality", "Waiting for the first sample"],
    ]],
  ];
  return (
    <section aria-label="Stream statistics" tabIndex={0} className="absolute top-12 right-4 z-10 max-h-[calc(100%-4rem)] w-80 max-w-[calc(100%-2rem)] overflow-y-auto rounded-xl bg-kumo-base shadow-lg ring ring-kumo-line">
      <div className="sticky top-0 flex items-center justify-between border-b border-kumo-line bg-kumo-base py-2 pr-2 pl-4">
        <Text variant="heading" as="h2">
          Statistics
        </Text>
        <Button variant="ghost" size="sm" shape="square" aria-label="Close statistics" icon={<XIcon />} onClick={onClose} />
      </div>
      {!live && <p className="px-4 py-3 text-base text-kumo-subtle">No live measurements available.</p>}
      {live && groups.map(([title, rows, note]) => (
        <section key={title} className="grid gap-1.5 border-b border-kumo-hairline px-4 py-3 last:border-b-0">
          <Text as="h3" bold>{title}</Text>
          <dl className="grid gap-1 text-base">
            {rows.map(([label, value, why]) => (
              <div key={label} className="flex justify-between gap-4">
                <dt className="text-kumo-subtle">{label}</dt>
                <dd className={value === undefined ? "text-right text-kumo-subtle" : "text-right text-kumo-default tabular-nums"}>{value ?? (why || "Unavailable")}</dd>
              </div>
            ))}
          </dl>
          {note && <p className="text-sm text-kumo-subtle">{note}</p>}
        </section>
      ))}
    </section>
  );
}

/** What covers the screen while there is no picture, and the note shown while a restart keeps the old one. */
export function StreamStatus({ stats }: { stats: ViewerStats | undefined }) {
  const phase = stats?.phase ?? "Connecting";
  if (phase === "Connected") return null;
  if (phase === "Adapting")
    return (
      <div className="absolute bottom-4 left-1/2 z-10 flex -translate-x-1/2 items-center gap-2 rounded-full bg-kumo-base/90 px-3 py-1.5 text-sm text-kumo-default ring ring-kumo-line" role="status">
        <Loader size="sm" aria-label="Restarting the stream" />
        {stats?.message}
      </div>
    );
  const busy = phase !== "Disconnected";
  return (
    <div className="absolute inset-0 z-[5] grid place-items-center p-6" role={busy ? "status" : "alert"}>
      <div className="grid max-w-sm justify-items-center gap-3 text-center text-base text-white">
        {busy && <Loader size="lg" aria-label={phase === "Approval" ? "Waiting for approval" : "Connecting"} />}
        <p>{stats?.message ?? (busy ? "Connecting" : "The session ended.")}</p>
      </div>
    </div>
  );
}

const optionsOf = (key: keyof SessionSettings) => Object.fromEntries((sessionFields.find(f => f.key === key)?.options ?? []).map(([v, label]) => [String(v), label]));

function ControlRow({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4">
      <span className="text-base text-kumo-default">{label}</span>
      {children}
    </div>
  );
}

/** Personal stream controls in the toolbar: quality, scaling and sound, for this device in this browser. */
export function StreamControls({ deviceId, stats }: { deviceId: string; stats: ViewerStats | undefined }) {
  const s = useStore(st => st.sessionSettings[deviceId] ?? st.sessionDefaults);
  const selectPortal = useRef<HTMLDivElement>(null);
  const set = <K extends keyof SessionSettings>(key: K, value: SessionSettings[K]) => actions.setSessionSetting(deviceId, key, value);
  // Bitrate, resolution and frame rate reach the host only when the stream starts again.
  const pending = hasPendingStreamSettings(stats, s);
  return (
    <Popover>
      <Tooltip content="Stream controls" side="bottom" render={<Popover.Trigger render={<Button variant="ghost" shape="square" aria-label="Stream controls" icon={<SlidersHorizontalIcon />} />} />} />
      <Popover.Content side="bottom" align="end" className="w-80 max-w-[calc(100vw-2rem)] p-0 motion-reduce:transition-none">
        {/* The menus must stay above the scrolling controls and inside the popover's focus boundary. */}
        <div ref={selectPortal} className="relative z-10" />
        <div className="max-h-[var(--available-height)] overflow-y-auto">
          <div className="grid gap-4 px-4 py-3">
            <Popover.Title className="text-base font-semibold">Stream</Popover.Title>
            <div className="grid gap-3">
              <ControlRow label="Adapt to the connection">
                <Switch aria-label="Adapt to the connection" checked={s.stream_adaptive} onCheckedChange={v => set("stream_adaptive", v)} />
              </ControlRow>
              <ControlRow label="Automatic maximum bitrate">
                <Switch aria-label="Automatic maximum bitrate" checked={s.stream_bitrate_auto} onCheckedChange={v => set("stream_bitrate_auto", v)} />
              </ControlRow>
              {!s.stream_bitrate_auto && (
                <Slider size="sm" label="Maximum bitrate" min={1} max={150} step={1} value={Math.round(s.stream_bitrate / 1000)}
                  format={{ style: "unit", unit: "megabit-per-second", unitDisplay: "short" }} getAriaLabel={() => "Maximum bitrate"}
                  onValueChange={v => set("stream_bitrate", (Array.isArray(v) ? v[0] : (v as number)) * 1000)} />
              )}
              <ControlRow label="Resolution">
                <Select aria-label="Resolution" container={selectPortal} className="w-44" value={s.stream_resolution}
                  items={{ ...optionsOf("stream_resolution"), custom: `${s.stream_custom_width} × ${s.stream_custom_height} px` }} onValueChange={v => set("stream_resolution", String(v))} />
              </ControlRow>
              {s.stream_resolution === "fixed" && <ControlRow label="Fixed height">
                <Select aria-label="Fixed height" container={selectPortal} className="w-44" value={String(s.stream_height)} items={optionsOf("stream_height")} onValueChange={v => set("stream_height", Number(v))} />
              </ControlRow>}
              <ControlRow label="Frame rate">
                <Select aria-label="Frame rate" container={selectPortal} className="w-44" value={String(s.stream_fps)} items={optionsOf("stream_fps")} onValueChange={v => set("stream_fps", Number(v))} />
              </ControlRow>
            </div>
            <div className="grid gap-2">
              <span className="text-base text-kumo-default">Scaling</span>
              <Tabs size="sm" aria-label="Scaling" value={s.stream_scale} onValueChange={v => set("stream_scale", v)}
                tabs={[{ value: "fit", label: "Fit" }, { value: "fill", label: "Fill" }, { value: "native", label: "Actual size" }]} />
            </div>
            <div className="flex items-end gap-2">
              <Slider size="sm" label="Volume" className="flex-1" min={0} max={100} step={1} value={s.playback_volume} disabled={s.playback_muted}
                format={{ style: "unit", unit: "percent" }} getAriaLabel={() => "Volume"} onValueChange={v => set("playback_volume", Array.isArray(v) ? v[0] : (v as number))} />
              <Button variant="ghost" shape="square" className="mb-6" aria-label={s.playback_muted ? "Unmute" : "Mute"} aria-pressed={s.playback_muted}
                icon={s.playback_muted ? <SpeakerSlashIcon /> : <SpeakerHighIcon />} onClick={() => set("playback_muted", !s.playback_muted)} />
            </div>
          </div>
          <div className="flex items-center justify-between gap-3 border-t border-kumo-line px-4 py-3">
            <span className="text-base text-kumo-subtle" role="status">{pending ? "Changes apply when the stream restarts." : stats?.phase === "Connected" ? "Up to date." : "Changes apply on connection."}</span>
            <Button size="sm" variant="primary" disabled={!pending} onClick={() => restartStream(deviceId)}>
              Apply now
            </Button>
          </div>
        </div>
      </Popover.Content>
    </Popover>
  );
}
