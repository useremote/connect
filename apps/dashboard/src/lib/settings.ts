// What draws the settings controls. Keys and defaults come from types.ts.

import type { SettingScope, SettingValue } from "./types.js";

type Option = [value: string | number, label: string];

export interface Field {
  key: string;
  label: string;
  help?: string;
  section: string;
  control: "switch" | "select" | "number" | "text";
  /** Choices of a select. */
  options?: Option[];
  /** A number: the allowed whole values, shown divided by `scale` and followed by `unit`. */
  min?: number;
  max?: number;
  step?: number;
  scale?: number;
  unit?: string;
  placeholder?: string;
  maxLength?: number;
  /** The control is only live while this other key of the same scope has this value. */
  when?: { key: string; is: SettingValue | SettingValue[] };
  /** The browser has to offer this, or the control stays off and says why. */
  needs?: "touch" | "tearing" | "microphone";
  /** Shown under Advanced in the session settings rather than Basic. */
  advanced?: boolean;
}

const on = (key: string, is: SettingValue | SettingValue[]) => ({ key, is });
const fps: Option[] = [[0, "Match display"], [30, "30 fps"], [60, "60 fps"], [90, "90 fps"], [120, "120 fps"], [144, "144 fps"]];
const codec: Option[] = [["auto", "Auto"], ["h264", "H.264"], ["hevc", "HEVC"], ["av1", "AV1"]];
const heights: Option[] = [720, 1080, 1440, 2160].map(height => [height, `${height} px`]);
const pictureFields: Field[] = [
  { section: "Video", key: "stream_resolution", label: "Resolution", control: "select", options: [
    ["auto", "Auto (fit host to viewer)"], ["device", "Match viewer"], ["fixed", "Fixed height"], ["custom", "Custom dimensions"],
    ["auto-perf", "Auto (up to 768 px high)"], ["auto-balanced", "Auto (80% of fitted height)"],
  ] },
  { section: "Video", key: "stream_aspect", label: "Aspect ratio", control: "select", options: ["auto", "16:9", "16:10", "21:9", "4:3", "3:2", "32:9", "5:4"].map(r => [r, r === "auto" ? "Auto" : r]), when: on("stream_resolution", "fixed") },
  { section: "Video", key: "stream_height", label: "Fixed height", control: "select", options: heights, when: on("stream_resolution", "fixed") },
  { section: "Video", key: "stream_custom_width", label: "Custom width", control: "number", min: 360, max: 4096, step: 1, unit: "px", when: on("stream_resolution", "custom") },
  { section: "Video", key: "stream_custom_height", label: "Custom height", control: "number", min: 360, max: 4096, step: 1, unit: "px", when: on("stream_resolution", "custom") },
  { section: "Video", key: "stream_fps", label: "Frame rate", control: "select", options: fps },
  { section: "Video", key: "stream_bitrate_auto", label: "Choose the bitrate automatically", control: "switch" },
  { section: "Video", key: "stream_bitrate", label: "Maximum bitrate", control: "number", min: 1, max: 150, step: 1, scale: 1000, unit: "Mbps", when: on("stream_bitrate_auto", false) },
  { section: "Video", key: "stream_adaptive", label: "Adapt to the connection", help: "Each change briefly reconnects.", control: "switch" },
];

/** Accepted from older clients and saved settings. Individual controls are used in the UI. */
export const legacyStreamPreset: Field = {
  section: "Video", key: "stream_preset", label: "Preset", control: "select",
  options: [["performance", "Performance"], ["balanced", "Balanced"], ["quality", "Quality"], ["custom", "Custom"]],
};

export const globalFields: Field[] = [
  { section: "Server", key: "native_host_enabled", label: "Allow desktop streaming", help: "Turning this off ends active streams.", control: "switch" },
  { section: "Server", key: "instance_name", label: "Server name", control: "text", maxLength: 32, placeholder: "This computer's name" },
  { section: "Server", key: "check_updates", label: "Check for updates", control: "switch" },

  { section: "Limits", key: "session_idle_timeout_minutes", label: "Idle timeout", help: "0 disables the timeout.", control: "number", min: 0, max: 1440, unit: "min" },
  { section: "Limits", key: "max_allowed_frame_rate", label: "Maximum frame rate", help: "0 means no limit.", control: "number", min: 0, max: 240, unit: "fps" },
  { section: "Limits", key: "max_allowed_bitrate", label: "Maximum bitrate", help: "0 means no limit.", control: "number", min: 0, max: 250, unit: "Mbps" },
  { section: "Limits", key: "max_allowed_stream_resolution", label: "Maximum resolution", help: "Width x height. 0 removes the limit for that side.", control: "text", maxLength: 11, placeholder: "1920x1080" },

  ...pictureFields.map(field => ({ ...field, section: "Defaults for new devices" })),
  { section: "Defaults for new devices", key: "video_enhancement", label: "Video enhancement", control: "select", options: [["on", "On"], ["off", "Off"]] },
  { section: "Defaults for new devices", key: "video_codec", label: "Codec", control: "select", options: codec },
  { section: "Defaults for new devices", key: "hdr_enabled", label: "HDR", control: "switch" },
  { section: "Defaults for new devices", key: "chroma_444_enabled", label: "Full colour detail (4:4:4)", control: "switch" },
  { section: "Defaults for new devices", key: "mute_host_audio", label: "Mute the computer while streaming", control: "switch" },
  { section: "Defaults for new devices", key: "gaming_mode", label: "Gaming mode", control: "switch" },
  { section: "Defaults for new devices", key: "show_performance_stats", label: "Show performance statistics", control: "switch" },
];

export const deviceFields: Field[] = [
  { section: "Picture", key: "displayId", label: "Display ID", help: "-1 is the primary display.", control: "number", min: -1, max: 65535 },
  { section: "Picture", key: "native_video_pipeline", label: "Video pipeline", control: "select", options: [["auto", "Auto"], ["d3d11", "Direct3D 11"], ["d3d12", "Direct3D 12"]] },
  { section: "Picture", key: "encoder_gpu", label: "Encoder GPU", help: "A card other than the display's costs a copy of every frame. Auto is used when the chosen card can't encode for the viewer.", control: "select", options: [["auto", "Auto"]] },
  { section: "Picture", key: "native_tuning", label: "Encoder tuning", help: "Comma-separated overrides: gpu, preset, tu, vbv, dpb, winbrc, nvminqp.", placeholder: "preset=3,vbv=2", control: "text", maxLength: 160 },
  { section: "Picture", key: "intra_refresh", label: "Intra refresh", control: "switch" },
  { section: "Picture", key: "governor_floor_percent", label: "Bitrate floor", control: "number", min: 1, max: 100, unit: "%" },
  { section: "Picture", key: "video_codec", label: "Codec", control: "select", options: codec },
  { section: "Picture", key: "hdr_enabled", label: "HDR", help: "Needs a screen in HDR mode and HEVC or AV1.", control: "switch" },
  { section: "Picture", key: "chroma_444_enabled", label: "Full colour detail (4:4:4)", help: "Needs a decoder for it in this browser.", control: "switch" },
  {
    section: "Sound",
    key: "audio_source",
    label: "Stream sound from",
    help: "The app in focus needs the Windows 11 host.",
    control: "select",
    options: [["all", "Everything"], ["focused", "The app in focus"]],
  },
  { section: "Sound", key: "mute_host_audio", label: "Mute the computer while streaming", control: "switch" },
];

export const sessionFields: Field[] = [
  ...pictureFields.map(field => ({ ...field, advanced: field.key === "stream_aspect" })),
  { section: "Video", key: "stream_scale", label: "Scaling", control: "select", options: [["fit", "Fit to the window"], ["fill", "Fill the window"], ["native", "Actual size"]] },
  { section: "Video", advanced: true, key: "video_enhancement", label: "Video enhancement", control: "select", options: [["on", "On"], ["off", "Off"]] },
  { section: "Video", advanced: true, key: "video_enhancement_algo", label: "Enhancement algorithm", control: "select", options: [["auto", "Auto"], ["gl-mwsr", "MWSR"], ["gl-mwsr-q", "MWSR quality"], ["gl-fsr1", "FSR 1"], ["gl-nis", "NIS"], ["gl-sgsr", "SGSR"]], when: on("video_enhancement", "on") },
  { section: "Video", advanced: true, key: "tearing_enabled", label: "Allow tearing", control: "switch", needs: "tearing" },
  { section: "Video", key: "show_performance_stats", label: "Show performance statistics", control: "switch" },

  { section: "Sound", key: "playback_volume", label: "Volume", control: "number", min: 0, max: 100, step: 1, unit: "%" },
  { section: "Sound", key: "playback_muted", label: "Mute in this browser", control: "switch" },

  { section: "Window", key: "fullscreen_on_start", label: "Start in full screen", control: "switch" },
  { section: "Window", advanced: true, key: "hide_fs_handle", label: "Hide the full screen handle", control: "switch" },
  { section: "Window", advanced: true, key: "power_save", label: "Power saving", control: "switch" },

  { section: "Keyboard and mouse", key: "gaming_mode", label: "Gaming mode", control: "switch" },
  { section: "Keyboard and mouse", key: "mouse_sensitivity", label: "Mouse sensitivity", control: "number", min: 0.1, max: 3, step: 0.1, unit: "×" },
  { section: "Keyboard and mouse", advanced: true, key: "invert_wheel", label: "Reverse scrolling", control: "switch" },
  { section: "Keyboard and mouse", advanced: true, key: "cmd_ctrl_swap", label: "Swap Cmd and Ctrl", control: "switch" },
  { section: "Keyboard and mouse", advanced: true, key: "fullscreen_all_keys", label: "Send every key in full screen", control: "switch" },

  { section: "Touch", advanced: true, key: "touch_input", label: "Touch input", help: "Native touch needs Windows 10 or later, or Linux with one monitor.", control: "select", options: [["emulation", "Mouse emulation"], ["native", "Native touch"]], needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_screen", label: "Direct touch", control: "switch", when: on("touch_input", "emulation"), needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_sensitivity", label: "Pointer sensitivity", control: "number", min: 0.5, max: 5, step: 0.1, unit: "×", when: on("touch_input", "emulation"), needs: "touch" },
];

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

/** The keys of `fields` whose value differs from `defaults`. Fields with no default are never listed. */
export function differingKeys(fields: Field[], values: Record<string, SettingValue>, defaults: Record<string, SettingValue>): string[] {
  return fields.filter(f => Object.hasOwn(defaults, f.key) && values[f.key] !== defaults[f.key]).map(f => f.key);
}

export function changeSetting<T extends Record<string, SettingValue>>(current: T, key: string, value: SettingValue): T {
  const next: Record<string, SettingValue> = { ...current, [key]: value };
  if (key === "stream_preset" && value !== "custom") {
    next.stream_resolution = value === "performance" ? "auto-perf" : value === "balanced" ? "auto-balanced" : "auto";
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
