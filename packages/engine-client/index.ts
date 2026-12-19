import { computeAutoBitrate } from "../../engine/backend/headless/AutoBitrate.js";
import { readResolutionChoice, resolveStreamSize } from "../../engine/backend/headless/StreamResolution.js";
import { bitratePresetOf } from "../../engine/backend/headless/StreamPreset.js";

// The only control messages that can cross from a viewer to the native process.
// Power, configuration and arbitrary native events have no wire representation.
export type Access = "full" | "user" | "view";
/** What the host runs the engine as: "elevated" is Control plus elevated keys, keeping the host cover and input filter. */
export type EngineMode = Access | "elevated";

export function allowedInput(level: Access, line: string, elevated = false): boolean {
  if (level !== "full" && level !== "user") return false;
  if (line === "attention") return level === "full" || elevated;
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

/** The viewer is reconnecting to apply stream settings. */
export const STREAM_RESTART_CLOSE = 4008;

/** Engine bitrate profile and estimate for streams carried through the dashboard. */
export function streamBitratePreset(settings: Settings): string {
  return bitratePresetOf(settings);
}

export function streamBitrateKbps(height: number, aspect: string, preset: string, hdr: boolean): number {
  return computeAutoBitrate(height, aspect, false, hdr, false, preset) * 1000;
}

export type Codec = "av1" | "hevc" | "h264";
/** Best first, the engine's own order (native-host Capabilities.h): AV1, then HEVC, then H.264. */
export const CODECS: readonly Codec[] = ["av1", "hevc", "h264"];
const isCodec = (x: unknown): x is Codec => typeof x === "string" && (CODECS as readonly string[]).includes(x);

/** What the host's engine encodes, from `remote-engine probe` in its health report. */
export type EncoderReport = { codecs: Codec[]; hardware: boolean; yuv444: Codec[]; hdr: boolean; hdrCodecs?: Codec[]; gpus?: EncoderGpu[] };
/**
 * A GPU that can encode, as the engine's probe lists it (engines with the encoder GPU choice; older ones list none).
 * `number` is its rank among GPUs of the same name, which is how the settings line names it.
 */
export type EncoderGpu = { name: string; number: number; codecs: Codec[]; hdrCodecs?: Codec[]; yuv444?: Codec[] };
/** Longest GPU name the settings line carries, in UTF-8 bytes (engine gpu_choice.h kGpuNameMax). */
export const GPU_NAME_MAX = 128;
const isGpuName = (x: unknown): x is string =>
  typeof x === "string" && x.length > 0 && new TextEncoder().encode(x).length <= GPU_NAME_MAX && !/[\u0000-\u001f\u007f]/.test(x);

/** The device setting `encoder_gpu`: "auto", or "<number>:<name>" naming a GPU from the probe. Undefined for Auto. */
export function readEncoderGpu(raw: unknown): { number: number; name: string } | undefined {
  if (typeof raw !== "string") return;
  const match = /^([1-9]|1[0-6]):(.+)$/s.exec(raw);
  return match && isGpuName(match[2]) ? { number: Number(match[1]), name: match[2] } : undefined;
}
/** What the viewer's browser decodes: "hardware" when it decodes in hardware and smoothly at its screen size. Absent: not at all. */
export const COLOR_PROFILES = {
  hevcHdr: "hev1.2.4.L153.B0",
  av1Hdr: "av01.0.12M.10.0.110.09.16.09.0",
  hevc444: "hev1.4.10.L153.9E.08",
} as const;
export type ColorProfile = keyof typeof COLOR_PROFILES;
export type DecoderReport = Partial<Record<Codec | ColorProfile, "hardware" | "software">>;

export function readEncoders(raw: unknown): EncoderReport | undefined {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return;
  const r = raw as Record<string, unknown>;
  const list = (x: unknown) => Array.isArray(x) && x.length <= 3 && x.every(isCodec) && new Set(x).size === x.length ? CODECS.filter(c => x.includes(c)) : undefined;
  const codecs = list(r.codecs), yuv444 = list(r.yuv444);
  if (!codecs || !yuv444 || typeof r.hardware !== "boolean" || typeof r.hdr !== "boolean") return;
  const report: EncoderReport = { codecs, hardware: r.hardware, yuv444, hdr: r.hdr };
  const hdrCodecs = list(r.hdrCodecs);
  if (hdrCodecs) report.hdrCodecs = hdrCodecs;
  // A malformed GPU list costs only the choice, never the report.
  if (Array.isArray(r.gpus) && r.gpus.length <= 8) {
    const gpus = r.gpus.map(g => {
      const x = (g && typeof g === "object" ? g : {}) as Record<string, unknown>;
      const own = list(x.codecs);
      const number = x.number;
      if (!isGpuName(x.name) || typeof number !== "number" || !Number.isInteger(number) || number < 1 || number > 16 || !own?.length) return;
      const gpu: EncoderGpu = { name: x.name, number, codecs: own };
      const hdr = list(x.hdrCodecs), chroma = list(x.yuv444);
      if (hdr) gpu.hdrCodecs = hdr;
      if (chroma) gpu.yuv444 = chroma;
      return gpu;
    });
    if (gpus.every(g => g !== undefined)) report.gpus = gpus as EncoderGpu[];
  }
  return report;
}

export function readDecoders(raw: unknown): DecoderReport | undefined {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return;
  const out: DecoderReport = {};
  for (const [codec, value] of Object.entries(raw)) {
    if ((!isCodec(codec) && !Object.hasOwn(COLOR_PROFILES, codec)) || (value !== "hardware" && value !== "software")) return;
    out[codec as keyof DecoderReport] = value;
  }
  return out;
}

/** Auto's order, the engine's measured one (frontend util/CodecAuto.js upstream): HEVC, then AV1, then H.264. */
const AUTO_ORDER: readonly Codec[] = ["hevc", "av1", "h264"];

/**
 * The codec a stream uses. A device set to H.264, HEVC or AV1 keeps it. Auto, the default, takes the first of HEVC,
 * AV1 and H.264 that the host encodes in hardware and the viewer decodes in hardware, smoothly at its screen size,
 * frame rate and bitrate. Upstream measured that order: HEVC is the recommended codec, and AV1 at Auto's bitrate is
 * faster from click to photon than H.264, but only where the hardware decodes it. The Performance preset asks H.264
 * first, the codec the most hardware decodes, as upstream does. HDR needs HEVC or AV1, which carry 10 bits, and
 * 4:4:4 a codec whose encoder has it. Without both reports, on a host encoding in software, or when nothing else
 * qualifies, auto is H.264: the codec every encoder and browser has, and a viewer's fallback after a decoder failure.
 */
export function chooseCodec(setting: unknown, host?: EncoderReport, viewer?: DecoderReport,
  want: { hdr?: boolean; yuv444?: boolean; performance?: boolean } = {}): Codec {
  if (setting !== undefined && setting !== "auto") return setting === "hevc" || setting === "av1" ? setting : "h264";
  if (!host?.hardware || !viewer) return "h264";
  const usable = AUTO_ORDER.filter(c => host.codecs.includes(c) && viewer[c] === "hardware");
  const rank = (c: Codec) => (want.hdr && host.hdr ? (c === "h264" ? 4 : 0) : want.performance && c === "h264" ? -4 : 0) +
    (want.yuv444 && !host.yuv444.includes(c) ? 1 : 0);
  return usable.sort((a, b) => rank(a) - rank(b) || AUTO_ORDER.indexOf(a) - AUTO_ORDER.indexOf(b))[0] ?? "h264";
}

/** The presets that steer automatic streaming, Balanced first: the default and the settings of before presets. */
export const STREAM_PRESETS = ["balanced", "performance", "quality"] as const;
export type StreamPreset = typeof STREAM_PRESETS[number];
export const isStreamPreset = (x: unknown): x is StreamPreset => (STREAM_PRESETS as readonly unknown[]).includes(x);

/**
 * The tallest picture Automatic resolution asks for under a preset, in lines of its shorter side, or 0 for the viewer's
 * own screen. Performance stays at 1080 lines, the size every hardware encoder and decoder keeps up with at high frame
 * rates. A resolution the person picks is never capped by this.
 */
export function presetMaxHeight(preset: unknown) {
  return preset === "performance" ? 1080 : 0;
}

/** `codecs` carries the host's and the viewer's reports for an automatic codec. */
export function colorCapabilities(device: Settings, host?: EncoderReport, viewer?: DecoderReport) {
  const wish = readEncoderGpu(device.encoder_gpu);
  const gpu = wish && host?.gpus?.find(g => g.name === wish.name && g.number === wish.number) || undefined;
  const allowed = (codec: Codec) => device.video_codec === undefined || device.video_codec === "auto" || device.video_codec === codec;
  const hdrHost = (gpu ? gpu.hdrCodecs : host?.hdrCodecs)?.filter(c => c !== "h264" && allowed(c)) ?? [];
  // Older engines have no way to tell the decoder which color format they actually chose.
  const chromaHost = (gpu ? gpu.hdrCodecs && gpu.yuv444 : host?.hdrCodecs && host.yuv444)?.includes("hevc") === true && allowed("hevc");
  const hdr = AUTO_ORDER.filter(c => hdrHost.includes(c) &&
    (c === "hevc" ? viewer?.hevcHdr : c === "av1" ? viewer?.av1Hdr : undefined));
  return { gpu, hdrHost, chromaHost, hdr, chroma: chromaHost && !!viewer?.hevc444 };
}

export function streamConfig(server: Settings, device: Settings, viewer: Settings, access: EngineMode,
  codecs: { host?: EncoderReport; viewer?: DecoderReport; displayHdr?: boolean; portrait?: boolean } = {}) {
  const integer = (value: unknown, min: number, max: number, fallback: number) =>
    typeof value === "number" && Number.isInteger(value) && value >= min && value <= max ? value : fallback;
  // The owner's encoder GPU, only for an engine that lists GPUs (older engines reject the two extra fields), and only
  // while its probe still lists it. That GPU's codecs then decide Auto, so the engine can keep the choice.
  const color = colorCapabilities(device, codecs.host, codecs.viewer);
  const { gpu } = color;
  const host = gpu && codecs.host ? { ...codecs.host, codecs: gpu.codecs } : codecs.host;
  const hdr = device.hdr_enabled !== false && color.hdr.length > 0;
  const chroma = device.chroma_444_enabled !== false && color.chroma;
  const codec = (hdr && codecs.displayHdr !== false ? color.hdr[0] : undefined) ??
    (chroma ? "hevc" : chooseCodec(device.video_codec, host, codecs.viewer, { performance: viewer.stream_preset === "performance" }));
  const requestHdr = hdr && color.hdr.includes(codec);
  const requestChroma = chroma && codec === "hevc";
  const screen = { width: integer(viewer.screenWidth, 320, 8192, 1920), height: integer(viewer.screenHeight, 320, 8192, 1080) };
  // A common size ("1920x1080") is a custom size: both its width and its height reach the request.
  const sized = typeof viewer.stream_resolution === "string" ? /^(\d{3,4})x(\d{3,4})$/.exec(viewer.stream_resolution) : null;
  const picked = sized ? { ...viewer, stream_resolution: "custom", stream_custom_width: Number(sized[1]), stream_custom_height: Number(sized[2]) } : viewer;
  // The sizes on offer are landscape. A portrait display takes the same size turned, so 2560 x 1440 asks it for 1440 x 2560.
  const turned = codecs.portrait === true && picked.stream_resolution === "custom" ? orient(picked, true) : picked;
  const choice = { ...readResolutionChoice(turned), height: integer(viewer.stream_height, 360, 4096, 1080) };
  const size = resolveStreamSize(choice, { nativeHost: true, device: screen, lan: false });
  // A size the viewer names is the size of the stream. The engine only lets a frame exceed its display for the viewer's
  // own screen, so a 1080p monitor asked for 2560 x 1440 streamed 1080p: the viewer's choice was dropped without a word.
  const upscale = size.allowUpscale || choice.mode === "custom";
  const manual = choice.mode === "fixed" && typeof viewer.stream_aspect === "string" && /^(16:9|16:10|21:9|4:3|3:2|32:9|5:4)$/.test(viewer.stream_aspect);
  const aspect = manual ? String(viewer.stream_aspect) : size.aspect || "16:9";
  const [w, h] = aspect.split(":").map(Number);
  const width = Math.round(size.height * w / h / 2) * 2;
  const [maxWidth, maxHeight] = resolutionLimit(server.max_allowed_stream_resolution ?? "0x0");
  // Automatic resolution under a preset with a ceiling: the screen's size, scaled down to it on its shorter side.
  const presetLines = choice.mode === "device" ? presetMaxHeight(viewer.stream_preset) : 0;
  const ratio = Math.min(1, (maxWidth || 8192) / width, (maxHeight || 8192) / size.height,
    presetLines ? presetLines / Math.min(width, size.height) : 1);
  const height = Math.floor(size.height * ratio / 2) * 2;
  const auto = streamBitrateKbps(height, aspect, streamBitratePreset(viewer), requestHdr && codecs.displayHdr !== false);
  const fps = integer(viewer.stream_fps, 0, 240, 0);
  const maxFps = integer(server.max_allowed_frame_rate, 1, 240, 0);
  const settings = [
    Math.floor(width * ratio / 2) * 2, height, maxFps ? Math.min(maxFps, fps || maxFps) : fps,
    Math.min(integer(server.max_allowed_bitrate, 1, 250, 250) * 1000,
      viewer.stream_bitrate_auto === false ? integer(viewer.stream_bitrate, 1000, 150000, 20000) : auto),
    1, 1, integer(device.displayId, -1, 65535, -1), codec, Number(requestHdr),
    Number(requestChroma), Number(access === "full" && device.mute_host_audio === true),
    typeof device.audio_source === "string" && /^(?:focused|app:[a-z0-9_.-]{1,96}\.exe)$/i.test(device.audio_source) ? device.audio_source.toLowerCase() : "all", Number(size.fitBox || ratio < 1), Number(upscale), Number(!manual),
    Number(device.intra_refresh === true), integer(device.governor_floor_percent, 1, 100, 20),
    device.native_video_pipeline === "d3d11" ? 11 : device.native_video_pipeline === "d3d12" ? 12 : 0,
    ...encoderTuning(device.native_tuning ?? ""),
  ];
  // Fields 26 and 27: the name as hex of its UTF-8 bytes, so spaces survive the line, then its rank.
  if (gpu) settings.push([...new TextEncoder().encode(gpu.name)].map(b => b.toString(16).padStart(2, "0")).join(""), gpu.number);
  return { codec, config: settings.join(" ") };
}

/** A custom size with its longer side on the side the display's orientation wants. */
export function orient<T extends Settings>(settings: T, portrait: boolean): T {
  const w = Number(settings.stream_custom_width), h = Number(settings.stream_custom_height);
  if (!Number.isFinite(w) || !Number.isFinite(h) || (portrait ? h >= w : w >= h)) return settings;
  return { ...settings, stream_custom_width: h, stream_custom_height: w };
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

/**
 * The engine's stream statistics (type 5 record, version 1; engine README "Stream statistics"). Counters are
 * cumulative for the native session, rates and timings cover the window since the previous poll. Nullable fields are
 * null while the engine has no observation. `hostInputToEncodeMs` is measured inside the host only: from accepting an
 * input command to encoding the first fresh capture after it. It is not end-to-end latency.
 */
export type EngineStats = {
  /** Always 1: kept so a relayed report still reads as this version to the next reader (the viewer re-checks it). */
  version: 1; displayId: number; windowMs: number; captured: number; encoded: number; capturedFps: number; encodedFps: number;
  captureMissed: number | null; captureDuplicates: number; captureTimeouts: number; encodedRepeats: number;
  preEncodeDrops: number; cadenceSkips: number; encoderDrops: number; encoderQueueOverflows: number;
  encoderQueueDepth: number; encodeSamples: number; encodeMsAvg: number | null; encodeMsP95: number | null;
  hostInputToEncodeMs: number | null;
};
const STAT_NUMBERS = ["windowMs", "captured", "encoded", "capturedFps", "encodedFps", "captureDuplicates", "captureTimeouts",
  "encodedRepeats", "preEncodeDrops", "cadenceSkips", "encoderDrops", "encoderQueueOverflows", "encoderQueueDepth", "encodeSamples"] as const;
const STAT_NULLABLE = ["captureMissed", "encodeMsAvg", "encodeMsP95", "hostInputToEncodeMs"] as const;
/** The longest statistics record a host may send, in bytes of JSON. */
export const ENGINE_STATS_MAX = 2048;

/** Reads a statistics report, keeping only the known fields. Undefined for another version or any malformed field. */
export function readEngineStats(raw: unknown): EngineStats | undefined {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return;
  const r = raw as Record<string, unknown>;
  const count = (x: unknown): x is number => typeof x === "number" && Number.isFinite(x) && x >= 0 && x <= 1e12;
  if (r.version !== 1 || !Number.isInteger(r.displayId) || (r.displayId as number) < -1 || (r.displayId as number) > 1e6) return;
  const out: Record<string, number | null> = { version: 1, displayId: r.displayId as number };
  for (const key of STAT_NUMBERS) {
    if (!count(r[key])) return;
    out[key] = r[key];
  }
  for (const key of STAT_NULLABLE) {
    const value = r[key] ?? null;
    if (value !== null && !count(value)) return;
    out[key] = value;
  }
  return out as EngineStats;
}
