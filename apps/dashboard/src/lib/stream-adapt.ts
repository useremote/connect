// Picks lower or higher stream settings from the viewer's measurements, with hysteresis. Pure, so Node
// tests can drive it. The host takes its settings once, when the stream starts, so every change here is
// applied by reconnecting. That costs a fraction of a second of picture, which is why stepping down
// needs most of the last few seconds to be bad and stepping up needs a long quiet spell that grows after
// every failed attempt. The codec comes from the device settings and is never changed here.

import type { TelemetrySample } from "./stream-telemetry.js";
import { streamBitrateKbps } from "@remote/engine-client";
import type { Tune } from "./stream-focus.js";

export type Pressure = "network" | "decoder";
export type Knob = "bitrate" | "resolution" | "fps";

export interface AdaptLimits {
  /** What the stream would use without adaptation: the manual bitrate, or the automatic estimate, in kbps. */
  ceilingKbps: number;
  /** Height of the stream before adaptation. */
  baseHeight: number;
  /** Frame rate asked for. Zero follows the host display. */
  baseFps: number;
}

/** The session settings that carry an adapted stream to the dashboard, laid over the saved ones. */
export interface AdaptOverrides {
  stream_bitrate_auto?: false;
  stream_bitrate?: number;
  stream_resolution?: "fixed";
  stream_aspect?: "auto";
  stream_height?: number;
  stream_fps?: number;
}

export interface AdaptDecision {
  direction: "down" | "up";
  knob: Knob;
  pressure?: Pressure;
  overrides: AdaptOverrides;
}

/** Bitrate as a share of the ceiling, one entry per step. */
export const BITRATE_STEPS = [1, 0.7, 0.5, 0.35, 0.25];
export const MIN_KBPS = 2000;
/** The engine's fixed heights, which are also its congestion ladder (StreamResolution FIXED_HEIGHTS). */
export const HEIGHTS = [720, 1080, 1440, 2160];
export const FPS_STEPS = [60, 30];

export const timing = {
  /** Samples ignored after each connect: the first keyframe arrives in a burst. */
  graceMs: 5000,
  /** Samples remembered, and how many of them must show one pressure to step down. */
  window: 6,
  downAfter: 4,
  /** Least time between two changes. */
  cooldownMs: 8000,
  /** Quiet time before the first step up. Doubles when a step up is undone soon after, to `maxHoldMs`. */
  holdMs: 30000,
  maxHoldMs: 480000,
  /** A step up undone within this time counts as failed. One that lasts four times as long halves the hold. */
  probeMs: 30000,
};

const order: Record<Pressure, Knob[]> = {
  // Queueing on the way here: send fewer bits first.
  network: ["bitrate", "resolution", "fps"],
  // The browser cannot keep up: fewer pixels and frames help more than fewer bits.
  decoder: ["resolution", "fps", "bitrate"],
};

/** Heights below `base`, highest first. */
export function heightRungs(base: number) {
  return HEIGHTS.filter(h => h < base).reverse();
}

/** Frame rates below `base`, highest first. A base of zero follows the display, so every step is lower. */
export function fpsRungs(base: number) {
  return FPS_STEPS.filter(f => base === 0 || f < base);
}

/** Whole Mbps, as the dashboard accepts, at least MIN_KBPS and at most the ceiling. */
export function bitrateAt(ceilingKbps: number, step: number) {
  const target = Math.max(MIN_KBPS, ceilingKbps * BITRATE_STEPS[step]);
  return Math.max(1000, Math.floor(Math.min(target, ceilingKbps) / 1000) * 1000);
}

/**
 * The automatic bitrate ceiling the dashboard computes for a height, in kbps: the engine's measured rule
 * for streams outside the host's network (engine/backend/headless/AutoBitrate.js), 9.5 Mbps at 1080p
 * growing with the pixels to the power 0.75, scaled by the preset.
 */
export function autoBitrateKbps(width: number, height: number, preset: string, hdr = false) {
  return streamBitrateKbps(height, `${width}:${height}`, preset, hdr);
}

export function classify(s: TelemetrySample): Pressure | "good" | undefined {
  if (s.pingStalled || (s.queueDelayMs ?? 0) > 150) return "network";
  const decoded = s.shownFps + s.droppedFps;
  if (s.decodeQueue > 4 || (s.decodeMs ?? 0) > 50 || (s.dropPct > 25 && decoded >= 20)) return "decoder";
  if (s.queueDelayMs !== undefined && s.queueDelayMs < 60 && s.decodeQueue <= 2 && s.dropPct < 10) return "good";
  return undefined;
}

export class Adapter {
  level: Record<Knob, number> = { bitrate: 0, resolution: 0, fps: 0 };
  /** The last pressure that stepped down, while any step is held. */
  pressure?: Pressure;
  private history: (Pressure | "good" | undefined)[] = [];
  private undo: Knob[] = [];
  private connectedAt = -Infinity;
  private changedAt = -Infinity;
  private upAt?: number;
  private goodSince?: number;
  private observedFps = 0;
  hold = timing.holdMs;

  limits: AdaptLimits;

  constructor(limits: AdaptLimits) {
    this.limits = limits;
  }

  /** A stream, new or reconnected, showed its first frame. */
  connected(now: number) {
    this.connectedAt = now;
    this.history = [];
    this.goodSince = undefined;
  }

  get adapted() {
    return this.undo.length > 0;
  }

  /** Feed one sample. Returns a change to apply by reconnecting, or nothing. */
  next(sample: TelemetrySample, now: number): AdaptDecision | undefined {
    if (now - this.connectedAt < timing.graceMs) return;
    if (!this.level.fps) this.observedFps = Math.max(this.observedFps, sample.receivedFps);
    const kind = classify(sample);
    this.history.push(kind);
    if (this.history.length > timing.window) this.history.shift();
    if (this.upAt !== undefined && now - this.upAt > timing.probeMs * 4) {
      this.hold = Math.max(timing.holdMs, this.hold / 2);
      this.upAt = undefined;
    }
    for (const pressure of ["network", "decoder"] as const) {
      if (this.history.filter(k => k === pressure).length < timing.downAfter || now - this.changedAt < timing.cooldownMs) continue;
      const knob = order[pressure].find(k => this.room(k));
      if (!knob) continue;
      if (this.upAt !== undefined && now - this.upAt < timing.probeMs) this.hold = Math.min(timing.maxHoldMs, this.hold * 2);
      this.upAt = undefined;
      this.level[knob]++;
      this.undo.push(knob);
      this.pressure = pressure;
      return this.changed(now, { direction: "down", knob, pressure, overrides: this.overrides() });
    }
    if (kind !== "good" || (this.pressure === "decoder" && sample.decodeMs === undefined)) {
      this.goodSince = undefined;
      return;
    }
    this.goodSince ??= now;
    if (!this.undo.length || now - this.goodSince < this.hold || now - this.changedAt < this.hold) return;
    const knob = this.undo.pop()!;
    this.level[knob]--;
    if (!this.undo.length) this.pressure = undefined;
    this.upAt = now;
    return this.changed(now, { direction: "up", knob, overrides: this.overrides() });
  }

  private changed(now: number, decision: AdaptDecision) {
    this.changedAt = now;
    this.history = [];
    this.goodSince = undefined;
    return decision;
  }

  private room(knob: Knob) {
    const { ceilingKbps, baseHeight } = this.limits;
    const step = this.level[knob];
    if (knob === "bitrate") return step + 1 < BITRATE_STEPS.length && bitrateAt(ceilingKbps, step + 1) < bitrateAt(ceilingKbps, step);
    if (knob === "resolution") return step < heightRungs(baseHeight).length;
    return step < this.frameRateRungs().length;
  }

  private frameRateRungs() {
    // An automatic rate can follow a 30 Hz screen. Leave room for counting jitter
    // and only request a rung below a rate the stream has actually reached.
    return fpsRungs(this.limits.baseFps || Math.max(1, this.observedFps - 5));
  }

  overrides(): AdaptOverrides {
    const out: AdaptOverrides = {};
    const { bitrate, resolution, fps } = this.level;
    if (bitrate) Object.assign(out, { stream_bitrate_auto: false, stream_bitrate: bitrateAt(this.limits.ceilingKbps, bitrate) });
    if (resolution) Object.assign(out, { stream_resolution: "fixed", stream_aspect: "auto", stream_height: heightRungs(this.limits.baseHeight)[resolution - 1] });
    if (fps) out.stream_fps = this.frameRateRungs()[fps - 1];
    return out;
  }

  /**
   * What adaptation holds as a live quality line, for hosts that change a running stream: the bitrate ceiling, a
   * frame-rate cap (0 for none) and the picture's size as a percent of where the stream started.
   */
  tune(): Tune {
    const { ceilingKbps, baseHeight } = this.limits;
    const { bitrate, resolution, fps } = this.level;
    const height = resolution ? heightRungs(baseHeight)[resolution - 1] : undefined;
    return {
      kbps: bitrate ? bitrateAt(ceilingKbps, bitrate) : Math.max(500, Math.round(ceilingKbps)),
      fps: fps ? this.frameRateRungs()[fps - 1] : 0,
      scale: height && baseHeight ? Math.max(25, Math.round((100 * height) / baseHeight)) : 100,
    };
  }

  /** Back to full quality, as when the person turns adaptation off while the stream is lowered. */
  reset() {
    this.level = { bitrate: 0, resolution: 0, fps: 0 };
    this.undo = [];
    this.pressure = undefined;
    this.history = [];
    this.goodSince = undefined;
    this.upAt = undefined;
  }

  /** What adaptation holds now, for people: "6 Mbps, 720p, 30 fps", or undefined at full quality. */
  describe(): string | undefined {
    const o = this.overrides();
    const parts = [
      o.stream_bitrate && `${o.stream_bitrate / 1000} Mbps`,
      o.stream_height && `${o.stream_height}p`,
      o.stream_fps && `${o.stream_fps} fps`,
    ].filter(Boolean);
    return parts.length ? parts.join(", ") : undefined;
  }
}
