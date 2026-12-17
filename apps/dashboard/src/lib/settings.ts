// What draws the settings controls. Keys and defaults come from types.ts.

import type { SettingScope, SettingValue } from "./types.js";

type Option = [value: SettingValue, label: string];

export type TimeUnit = "s" | "min" | "h";
/** Seconds in each unit a duration can be shown in. */
export const UNIT_SECONDS: Record<TimeUnit, number> = { s: 1, min: 60, h: 3600 };

export interface Field {
  key: string;
  label: string;
  /** Always shown under the label. Keep for security effects, dependencies and disruptive changes. */
  help?: string;
  /** Extra help behind an info button next to the label. */
  tip?: string;
  section: string;
  control: "switch" | "select" | "number" | "text";
  /**
   * How the value is drawn, when a plain control would not do. The stored value and its validation stay those of
   * `control`, so older saved files and clients keep working.
   * duration: a number in `unit` (s or min) with a unit picker; `off` adds Never.
   * size-limit: "WxH" text, "0x0" meaning Unlimited, as a picker with width and height inputs.
   * resolution: stream_resolution with its custom width and height on the same row.
   * bitrate: Automatic or a custom number, which also sets stream_bitrate_auto.
   * enhancement: Off or an algorithm, which sets video_enhancement and video_enhancement_algo together.
   * display: the device's displays, with -1 as the primary display.
   */
  ui?: "duration" | "size-limit" | "resolution" | "bitrate" | "enhancement" | "display";
  /** Choices of a select. */
  options?: Option[];
  /** A number: the allowed whole values, shown divided by `scale` and followed by `unit`. */
  min?: number;
  max?: number;
  step?: number;
  scale?: number;
  unit?: string;
  /** A duration's units on offer, smallest first. */
  units?: TimeUnit[];
  /** A value outside min and max that the control offers by name, such as 0 for Never. Stored as is. */
  off?: { value: number; label: string };
  /** Other keys this control sets. Reset and "differs from default" look at them too. */
  with?: string[];
  placeholder?: string;
  maxLength?: number;
  /** The control is only shown while this other key of the same scope has this value. */
  when?: { key: string; is: SettingValue | SettingValue[] };
  /** The browser has to offer this, or the control stays off and says why. */
  needs?: "touch" | "tearing" | "microphone";
  /** Never drawn on its own. The server still accepts it: adaptation, or another field's control, sets it. */
  hidden?: boolean;
  /** Values a select still accepts but does not list. */
  accepts?: string[];
  /** Kept for older callers. Settings no longer fold anything away. */
  advanced?: boolean;
  /** A select that ends in Custom: any whole number in this range is accepted too. */
  custom?: { min: number; max: number; unit: string };
}

const on = (key: string, is: SettingValue | SettingValue[]) => ({ key, is });
export const FPS_PRESETS = [24, 30, 48, 50, 60, 75, 90, 100, 120, 144, 165, 240];
const fps: Option[] = [[0, "Match display"], ...FPS_PRESETS.map((n): Option => [n, `${n} fps`])];
const codec: Option[] = [["auto", "Automatic"], ["h264", "H.264"], ["hevc", "HEVC"], ["av1", "AV1"]];
const autoOff: Option[] = [[true, "Automatic"], [false, "Off"]];
/** Common sizes. Each one is sent as that exact width and height. */
export const commonSizes: Option[] = ["854x480", "1280x720", "1366x768", "1600x900", "1920x1080", "1920x1200", "2560x1080", "2560x1440", "2560x1600", "3440x1440", "3840x2160"]
  .map((size): Option => [size, size.replace("x", " × ")]);
export const SIZE_MIN = 360;
export const SIZE_MAX = 4096;
/** The algorithms behind Video enhancement. "auto" lets the viewer pick. */
export const ENHANCEMENTS: Option[] = [["auto", "Automatic"], ["gl-mwsr", "MWSR"], ["gl-mwsr-q", "MWSR quality"], ["gl-fsr1", "FSR 1"], ["gl-nis", "NIS"], ["gl-sgsr", "SGSR"]];
const adaptTip = "Lowers and raises bitrate, size and frame rate as the connection allows. Hosts that can't change a running stream reconnect briefly on each change.";
const pictureFields: Field[] = [
  { section: "Video", ui: "resolution", with: ["stream_custom_width", "stream_custom_height"], key: "stream_resolution", label: "Resolution", control: "select", options: [["device", "Match this screen"], ...commonSizes, ["custom", "Custom"]],
    /** Saved by older versions, or set by adaptation. Still accepted. */ accepts: ["fixed", "auto", "auto-perf", "auto-balanced"] },
  { section: "Video", hidden: true, key: "stream_aspect", label: "Aspect ratio", control: "select", options: ["auto", "16:9", "16:10", "21:9", "4:3", "3:2", "32:9", "5:4"].map(r => [r, r]) },
  { section: "Video", hidden: true, key: "stream_height", label: "Height", control: "select", options: [720, 1080, 1440, 2160].map(h => [h, `${h} px`]) },
  { section: "Video", hidden: true, key: "stream_custom_width", label: "Width", control: "number", min: SIZE_MIN, max: SIZE_MAX, step: 1, unit: "px", when: on("stream_resolution", "custom") },
  { section: "Video", hidden: true, key: "stream_custom_height", label: "Height", control: "number", min: SIZE_MIN, max: SIZE_MAX, step: 1, unit: "px", when: on("stream_resolution", "custom") },
  { section: "Video", key: "stream_fps", label: "Frame rate", control: "select", options: fps, custom: { min: 1, max: 240, unit: "fps" } },
  { section: "Video", hidden: true, key: "stream_bitrate_auto", label: "Automatic bitrate", control: "switch" },
  { section: "Video", ui: "bitrate", with: ["stream_bitrate_auto"], key: "stream_bitrate", label: "Bitrate", control: "number", min: 1, max: 150, step: 1, scale: 1000, unit: "Mbps" },
  { section: "Video", key: "stream_adaptive", label: "Adapt to the connection", tip: adaptTip, control: "switch" },
];

/** Whether `value` is one this select knows, including values kept for older settings. */
export function allows(field: Field, value: unknown) {
  if (field.custom && typeof value === "number" && Number.isInteger(value) && value >= field.custom.min && value <= field.custom.max) return true;
  return !!field.options?.some(([id]) => id === value) || !!field.accepts?.includes(value as string);
}

/** Accepted from older clients and saved settings. Individual controls are used in the UI. */
export const legacyStreamPreset: Field = {
  section: "Video", key: "stream_preset", label: "Preset", control: "select",
  options: [["performance", "Performance"], ["balanced", "Balanced"], ["quality", "Quality"], ["custom", "Custom"]],
};

const hiddenTabTip = "A background tab first gets a lighter stream, then a paused one, then lets the device go. Each step must come after the one before.";

export const globalFields: Field[] = [
  { section: "General", key: "instance_name", label: "Server name", control: "text", maxLength: 32, placeholder: "This computer's name" },
  { section: "General", key: "native_host_enabled", label: "Allow desktop streaming", help: "Turning this off ends active streams.", control: "switch" },
  { section: "General", key: "check_updates", label: "Check for updates", control: "switch" },
  { section: "General", key: "reverify_minutes", label: "Ask for passkey again after", help: "Sensitive actions skip the passkey or authenticator prompt for this long after you confirm it's you.", control: "select",
    options: [[0, "Every time"], [1, "1 minute"], [5, "5 minutes"], [15, "15 minutes"]] },
  { section: "When a session starts", key: "fullscreen_on_start", label: "Start in full screen", control: "switch" },

  { section: "Sessions", ui: "duration", key: "session_idle_timeout_minutes", label: "End idle sessions after", tip: "View-only sessions never time out.", control: "number", min: 1, max: 1440, unit: "min", units: ["min", "h"], off: { value: 0, label: "Never" } },
  { section: "Sessions", ui: "duration", key: "focus_throttle_after_seconds", label: "Lower quality of hidden tabs after", tip: hiddenTabTip, control: "number", min: 5, max: 300, unit: "s", units: ["s", "min"] },
  { section: "Sessions", ui: "duration", key: "focus_pause_after_seconds", label: "Pause hidden tabs after", tip: "Ends the live stream but keeps the session for that person.", control: "number", min: 15, max: 1800, unit: "s", units: ["s", "min"] },
  { section: "Sessions", ui: "duration", key: "focus_release_after_minutes", label: "Free the device after", tip: "Ends the held session so others can connect. Never applies to the Owner.", control: "number", min: 1, max: 120, unit: "min", units: ["min", "h"] },

  { section: "Stream limits", ui: "size-limit", key: "max_allowed_stream_resolution", label: "Maximum resolution", control: "text", maxLength: 11 },
  { section: "Stream limits", key: "max_allowed_frame_rate", label: "Maximum frame rate", control: "select", options: [[0, "Unlimited"], [30, "30 fps"], [60, "60 fps"], [120, "120 fps"]], custom: { min: 1, max: 240, unit: "fps" } },
  { section: "Stream limits", key: "max_allowed_bitrate", label: "Maximum bitrate", control: "select", options: [[0, "Unlimited"], [10, "10 Mbps"], [20, "20 Mbps"], [50, "50 Mbps"], [100, "100 Mbps"]], custom: { min: 1, max: 250, unit: "Mbps" } },

  ...pictureFields.map(field => ({ ...field, section: "Stream defaults" })),
  { section: "Stream defaults", key: "video_enhancement", label: "Video enhancement", control: "select", options: [["on", "On"], ["off", "Off"]] },
  { section: "Stream defaults", key: "video_codec", label: "Codec", control: "select", options: codec },
  { section: "Stream defaults", key: "hdr_enabled", label: "HDR", control: "select", options: autoOff },
  { section: "Stream defaults", key: "chroma_444_enabled", label: "Full colour detail (4:4:4)", control: "select", options: autoOff },
  { section: "Stream defaults", key: "mute_host_audio", label: "Mute the computer while streaming", control: "switch" },
  { section: "Stream defaults", key: "show_performance_stats", label: "Show performance statistics", control: "switch" },
];

export const personalFields: Field[] = [
  { section: "General", key: "theme", label: "Theme", control: "select", options: [["dark", "Dark"], ["light", "Light"]] },
  { section: "General", key: "clock", label: "Time format", tip: "Used in History, Sessions and hover details.", control: "select", options: [["12h", "12-hour"], ["24h", "24-hour"]] },
  { section: "General", key: "check_updates", label: "Show available updates", control: "switch" },
  { section: "General", key: "fullscreen_on_start", label: "Start sessions in full screen", control: "switch" },
  { section: "General", key: "connect_access", label: "Default access", tip: "What Connect asks for. A device that allows less lowers it.", control: "select",
    options: [["full", "Admin Control"], ["user", "Control"], ["view", "View Only"]] },
];

/** The default access levels a role can ever have: Users never get Admin Control. */
export const connectAccessOptions = (admin: boolean) => admin ? ["full", "user", "view"] : ["user", "view"];

export const deviceFields: Field[] = [
  { section: "Picture", ui: "display", key: "displayId", label: "Display", control: "number", min: -1, max: 65535 },
  { section: "Picture", key: "video_codec", label: "Codec", control: "select", options: codec },
  { section: "Picture", key: "hdr_enabled", label: "HDR", tip: "Uses 10-bit video when the host display is in HDR.", control: "select", options: autoOff },
  { section: "Picture", key: "chroma_444_enabled", label: "Full colour detail (4:4:4)", tip: "Keeps fine colour detail on SDR streams.", control: "select", options: autoOff },
  { section: "Picture", key: "focus_throttle", label: "Lower quality in hidden tabs", tip: "Lowers the stream while a viewer's tab is in the background, pauses it, then frees the device. The timings are in server settings.", help: "Off keeps every stream at full quality.", control: "switch" },
  {
    section: "Sound",
    key: "audio_source",
    label: "Stream sound from",
    tip: "The app in focus needs Windows 11.",
    control: "select",
    options: [["all", "Everything"], ["focused", "The app in focus"]],
  },
  { section: "Sound", key: "mute_host_audio", label: "Mute the computer while streaming", control: "switch" },
  { section: "Encoder", key: "encoder_gpu", label: "Encoder GPU", tip: "A GPU other than the display's copies every frame.", control: "select", options: [["auto", "Automatic"]] },
  { section: "Encoder", key: "native_video_pipeline", label: "Video pipeline", control: "select", options: [["auto", "Automatic"], ["d3d11", "Direct3D 11"], ["d3d12", "Direct3D 12"]] },
  { section: "Encoder", key: "intra_refresh", label: "Intra refresh", tip: "Refreshes the picture in stripes instead of whole keyframes, which smooths bitrate spikes.", control: "switch" },
  { section: "Encoder", key: "governor_floor_percent", label: "Lowest bitrate", tip: "How far the encoder may lower the bitrate when the connection struggles, as a share of the target.", control: "number", min: 1, max: 100, unit: "%" },
  { section: "Encoder", key: "native_tuning", label: "Encoder tuning", tip: "Comma-separated key=value pairs. Keys: gpu, preset, tu, vbv, dpb, winbrc, nvminqp.", placeholder: "preset=3,vbv=2", control: "text", maxLength: 160 },
];

export const sessionFields: Field[] = [
  ...pictureFields,
  { section: "Video", key: "stream_scale", label: "Scaling", control: "select", options: [["fit", "Fit to window"], ["fill", "Fill window"], ["native", "Actual size"]] },
  { section: "Video", ui: "enhancement", with: ["video_enhancement_algo"], key: "video_enhancement", label: "Video enhancement", tip: "Upscales and sharpens the picture in this browser.", control: "select", options: [["on", "On"], ["off", "Off"]] },
  { section: "Video", hidden: true, key: "video_enhancement_algo", label: "Enhancement algorithm", control: "select", options: ENHANCEMENTS, when: on("video_enhancement", "on") },
  { section: "Video", key: "tearing_enabled", label: "Allow tearing", tip: "Shows frames sooner, which can split the picture for a moment.", control: "switch", needs: "tearing" },
  { section: "Video", key: "show_performance_stats", label: "Show performance statistics", control: "switch" },
  { section: "Video", key: "power_save", label: "Power saving", tip: "Turns off video enhancement and trades a little latency for lower power use.", control: "switch" },

  { section: "Sound", key: "playback_volume", label: "Volume", control: "number", min: 0, max: 100, step: 1, unit: "%" },
  { section: "Sound", key: "playback_muted", label: "Mute in this browser", control: "switch" },

  { section: "Keyboard, mouse and touch", key: "mouse_sensitivity", label: "Mouse sensitivity", tip: "Applies while the mouse is locked.", control: "number", min: 0.1, max: 3, step: 0.1, unit: "×" },
  { section: "Keyboard, mouse and touch", key: "invert_wheel", label: "Reverse scrolling", control: "switch" },
  { section: "Keyboard, mouse and touch", key: "cmd_ctrl_swap", label: "Swap Cmd and Ctrl", control: "switch" },
  { section: "Keyboard, mouse and touch", key: "fullscreen_all_keys", label: "Send every key in full screen", control: "switch" },
  { section: "Keyboard, mouse and touch", key: "hide_fs_handle", label: "Hide the full screen handle", control: "switch" },
  { section: "Keyboard, mouse and touch", key: "touch_input", label: "Touch input", tip: "Native touch needs Windows 10 or later.", control: "select", options: [["emulation", "Mouse emulation"], ["native", "Native touch"]], needs: "touch" },
  { section: "Keyboard, mouse and touch", key: "touch_screen", label: "Direct touch", control: "switch", when: on("touch_input", "emulation"), needs: "touch" },
  { section: "Keyboard, mouse and touch", key: "touch_sensitivity", label: "Pointer sensitivity", control: "number", min: 0.5, max: 5, step: 0.1, unit: "×", when: on("touch_input", "emulation"), needs: "touch" },
];

/** What the stream settings popover in the viewer toolbar holds. The session settings popup leaves these out. */
export const streamPopoverKeys = ["stream_resolution", "stream_custom_width", "stream_custom_height", "stream_fps", "stream_scale", "playback_volume", "playback_muted"];
export const sessionDialogFields = sessionFields.filter(f => !streamPopoverKeys.includes(f.key));

/** The fields a person sees. */
export const shown = (fields: Field[]) => fields.filter(f => !f.hidden);

export const scopeFields: Record<SettingScope, Field[]> = { global: globalFields, device: deviceFields, session: sessionFields };

/** Whether `field` is live given the other values of its scope. */
export function isActive(field: Field, values: Record<string, SettingValue>): boolean {
  if (!field.when) return true;
  const is = field.when.is;
  return Array.isArray(is) ? is.includes(values[field.when.key]) : values[field.when.key] === is;
}

/** Fields grouped by section, in order. */
export function sectionsOf(fields: Field[]): { title: string; fields: Field[] }[] {
  const out: { title: string; fields: Field[] }[] = [];
  for (const f of fields) {
    const s = out.find((x) => x.title === f.section) ?? out[out.push({ title: f.section, fields: [] }) - 1];
    s.fields.push(f);
  }
  return out;
}

/** The keys one field's control sets: its own and those it carries along. */
export const fieldKeys = (field: Field) => [field.key, ...(field.with ?? [])];

/** The keys of `fields` whose value differs from `defaults`. Keys with no default are never listed. */
export function differingKeys(fields: Field[], values: Record<string, SettingValue>, defaults: Record<string, SettingValue>): string[] {
  return fields.flatMap(fieldKeys).filter(k => Object.hasOwn(defaults, k) && values[k] !== defaults[k]);
}

export function changeSetting<T extends Record<string, SettingValue>>(current: T, key: string, value: SettingValue): T {
  const next: Record<string, SettingValue> = { ...current, [key]: value };
  if (key === "stream_preset" && value !== "custom") {
    next.stream_resolution = "device";
    next.stream_fps = 0;
    next.stream_bitrate_auto = true;
    next.video_enhancement = value === "performance" ? "off" : "on";
    if ("video_codec" in next) next.video_codec = "auto";
    if ("stream_bitrate_preset" in next) next.stream_bitrate_preset = value;
  } else if (["stream_resolution", "stream_fps", "stream_bitrate_auto", "video_enhancement", "video_codec"].includes(key) && "stream_preset" in next) {
    next.stream_preset = "custom";
  }
  return next as T;
}
