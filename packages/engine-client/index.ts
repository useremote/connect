import { computeAutoBitrate } from "../../engine/backend/headless/AutoBitrate.js";
import { readResolutionChoice, resolveStreamSize } from "../../engine/backend/headless/StreamResolution.js";
import { bitratePresetOf } from "../../engine/backend/headless/StreamPreset.js";

// The only control messages that can cross from a viewer to the native process.
// Power, configuration and arbitrary native events have no wire representation.
export type Access = "full" | "user" | "view";

export function allowedInput(level: Access, line: string): boolean {
  if (level !== "full" && level !== "user") return false;
  if (line === "attention") return level === "full";
  if (!/^[a-z]+ -?\d{1,5}( -?\d{1,5})?$/.test(line)) return false;
  const [op, ...args] = line.split(" ");
  const [a, b] = args.map(Number);
  switch (op) {
    case "move": return args.length === 2 && a >= 0 && b >= 0 && a <= 10000 && b <= 10000;
    case "relative": return args.length === 2 && Math.abs(a) <= 32767 && Math.abs(b) <= 32767;
    case "up": case "down": return args.length === 1 && a >= 8 && a <= 254;
    case "press": case "release": return args.length === 1 && a >= 1 && a <= 5;
    case "wheel": return args.length === 1 && Math.abs(a) <= 1200;
    default: return false;
  }
}

export type Settings = Record<string, unknown>;
export function streamConfig(server: Settings, device: Settings, viewer: Settings, access: Access) {
  const integer = (value: unknown, min: number, max: number, fallback: number) =>
    typeof value === "number" && Number.isInteger(value) && value >= min && value <= max ? value : fallback;
  const codec = device.video_codec === "hevc" || device.video_codec === "av1" ? device.video_codec : "h264";
  const screen = { width: integer(viewer.screenWidth, 320, 8192, 1920), height: integer(viewer.screenHeight, 320, 8192, 1080) };
  const choice = { ...readResolutionChoice(viewer), height: integer(viewer.stream_height, 360, 4096, 1080) };
  const size = resolveStreamSize(choice, { nativeHost: true, device: screen, touch: viewer.touch === true, lan: false });
  const manual = choice.mode === "fixed" && typeof viewer.stream_aspect === "string" && /^(16:9|16:10|21:9|4:3|3:2|32:9|5:4)$/.test(viewer.stream_aspect);
  const aspect = manual ? String(viewer.stream_aspect) : size.aspect || "16:9";
  const [w, h] = aspect.split(":").map(Number);
  const width = Math.round(size.height * w / h / 2) * 2;
  const [maxWidth, maxHeight] = resolutionLimit(server.max_allowed_stream_resolution ?? "0x0");
  const ratio = Math.min(1, (maxWidth || 8192) / width, (maxHeight || 8192) / size.height);
  const height = Math.floor(size.height * ratio / 2) * 2;
  const auto = computeAutoBitrate(height, aspect, device.chroma_444_enabled, device.hdr_enabled, false, bitratePresetOf(viewer)) * 1000;
  const fps = integer(viewer.stream_fps, 0, 240, 0);
  const maxFps = integer(server.max_allowed_frame_rate, 1, 240, 0);
  const settings = [
    Math.floor(width * ratio / 2) * 2, height, maxFps ? Math.min(maxFps, fps || maxFps) : fps,
    Math.min(integer(server.max_allowed_bitrate, 1, 250, 250) * 1000,
      viewer.stream_bitrate_auto === false ? integer(viewer.stream_bitrate, 1000, 150000, 20000) : auto),
    1, 1, integer(device.displayId, -1, 65535, -1), codec, Number(device.hdr_enabled === true),
    Number(device.chroma_444_enabled === true), Number(access === "full" && device.mute_host_audio !== false),
    typeof device.audio_source === "string" && /^(?:focused|app:[a-z0-9_.-]{1,96}\.exe)$/i.test(device.audio_source) ? device.audio_source.toLowerCase() : "all", Number(size.fitBox || ratio < 1), Number(size.allowUpscale), Number(!manual),
    Number(device.intra_refresh === true), integer(device.governor_floor_percent, 1, 100, 20),
    device.native_video_pipeline === "d3d11" ? 11 : device.native_video_pipeline === "d3d12" ? 12 : 0,
    ...encoderTuning(device.native_tuning ?? ""),
  ];
  return { codec, config: settings.join(" ") };
}

export function resolutionLimit(raw: unknown) {
  if (typeof raw !== "string" || !/^\d{1,4}(x\d{1,4})?$/i.test(raw.trim())) throw new Error("Use width x height.");
  const [width, height = 0] = raw.trim().toLowerCase().split("x").map(Number);
  if ([width, height].some(n => n !== 0 && (n < 320 || n > 8192))) throw new Error("Use 320 to 8192 pixels, or zero for no limit.");
  return [width & ~1, height & ~1];
}

// Numeric subset of NativeBench::applyTuningKey. Never pass arbitrary text to the host.
export function encoderTuning(raw: unknown) {
  const bounds = { gpu: [-1, 63], preset: [1, 7], tu: [1, 7], vbv: [1, 16], dpb: [1, 16], winbrc: [1, 600], nvminqp: [1, 255] };
  const values = new Map<string, number>();
  if (typeof raw !== "string") throw new Error("Enter encoder settings as key=value.");
  for (const part of raw.trim() ? raw.split(",") : []) {
    const match = /^([a-z]+)=(-?\d+)$/.exec(part.trim());
    const key = match?.[1] as keyof typeof bounds;
    if (!match || !Object.hasOwn(bounds, key) || values.has(key)) throw new Error("Unknown or repeated encoder setting.");
    const value = Number(match[2]);
    const [min, max] = bounds[key];
    if ((value < min || value > max) && !(key === "nvminqp" && value === -1)) throw new Error("Invalid encoder setting.");
    values.set(key, value);
  }
  return Object.keys(bounds).map(k => values.get(k) ?? (k === "gpu" ? -1 : 0));
}
