// What draws the settings controls. Keys and defaults come from types.ts, which follows the
// Moonlight Web engine. docs/settings.md lists every key, including the ones with no control here.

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
  { section: "Video", key: "stream_bitrate_auto", label: "Choose the bitrate automatically", help: "Follow the resolution. Turn off to set your own maximum.", control: "switch" },
  { section: "Video", key: "stream_bitrate", label: "Maximum bitrate", help: "Adaptation stays at or below this limit.", control: "number", min: 1, max: 150, step: 1, scale: 1000, unit: "Mbps", when: on("stream_bitrate_auto", false) },
  { section: "Video", key: "stream_adaptive", label: "Adapt to the connection", help: "Adjust bitrate, resolution, or frame rate when the connection or decoder falls behind. Each change briefly reconnects.", control: "switch" },
];

/** Accepted from older clients and saved settings. Individual controls are used in the UI. */
export const legacyStreamPreset: Field = {
  section: "Video", key: "stream_preset", label: "Preset", control: "select",
  options: [["performance", "Performance"], ["balanced", "Balanced"], ["quality", "Quality"], ["custom", "Custom"]],
};

export const globalFields: Field[] = [
  { section: "Server", key: "native_host_enabled", label: "Allow desktop streaming", help: "Turning this off ends active streams.", control: "switch" },
  { section: "Limits", key: "session_idle_timeout_minutes", label: "Idle timeout", help: "Minutes without input before ending a control session. Zero disables the timeout.", control: "number", min: 0, max: 1440, unit: "min" },
  { section: "Limits", key: "max_allowed_frame_rate", label: "Maximum frame rate", help: "Zero allows the display rate.", control: "number", min: 0, max: 240, unit: "fps" },
  { section: "Limits", key: "max_allowed_bitrate", label: "Maximum bitrate", help: "Zero removes this limit.", control: "number", min: 0, max: 250, unit: "Mbps" },
  { section: "Limits", key: "max_allowed_stream_resolution", label: "Maximum resolution", help: "Enter width x height, such as 1920x1080. Zero removes the limit for that side.", control: "text", maxLength: 11 },
  { section: "Server", key: "instance_name", label: "Server name", help: "Shown in the header of every paired browser. Leave empty to show Remote.", control: "text", maxLength: 32, placeholder: "This computer's name" },
  { section: "Server", key: "http_port", label: "HTTP port", control: "number", min: 1, max: 65535, step: 1 },
  { section: "Server", key: "https_port", label: "HTTPS port", help: "Changing it reconnects every browser.", control: "number", min: 1, max: 65535, step: 1 },
  { section: "Server", key: "autostart_enabled", label: "Start at sign-in", help: "Start the host when you sign in to the computer.", control: "switch" },
  { section: "Server", key: "cert_auth_enabled", label: "Certificate sign-in", help: "Browsers prove who they are with a certificate.", control: "switch" },
  { section: "Server", key: "pair_request_internet", label: "Pairing requests from the internet", help: "Let a device ask to pair with its QR code from outside the network.", control: "switch" },
  { section: "Server", key: "check_updates", label: "Check for updates", control: "switch" },

  { section: "Network", key: "internet_access_enabled", label: "Internet access", control: "switch" },
  { section: "Network", key: "upnp_enabled", label: "UPnP port mapping", control: "switch" },
  { section: "Network", key: "ice_udp_mux", label: "One shared port for streams", help: "Takes effect when the server restarts.", control: "switch" },
  { section: "Network", key: "stun_server", label: "STUN server", control: "text", placeholder: "stun.example.com:3478" },
  {
    section: "Network",
    key: "transport_mode",
    label: "Transport",
    control: "select",
    options: [
      ["auto", "Automatic"],
      ["webrtc-media-udp", "WebRTC media (UDP)"],
      ["webrtc-dc-udp", "WebRTC data channel (UDP)"],
      ["webrtc-media-tcp", "WebRTC media (TCP)"],
      ["webrtc-dc-tcp", "WebRTC data channel (TCP)"],
      ["wss", "WebSocket Secure"],
    ],
  },
  { section: "Network", key: "packet_marking", label: "Network priority", help: "Mark stream packets so Wi-Fi gives them its video queue.", control: "switch" },
  { section: "Network", key: "auto_ip_detection", label: "Detect the address automatically", control: "switch" },
  { section: "Network", key: "lan_http_short_approval", label: "Let in a TV over plain HTTP for a while", help: "A paired device approves it.", control: "switch" },
  { section: "Network", key: "lan_http_short_hours", label: "TV access lasts", control: "select", options: [[2, "2 hours"], [4, "4 hours"], [8, "8 hours"], [12, "12 hours"]], when: on("lan_http_short_approval", true) },

  { section: "Sessions", key: "multi_session_enabled", label: "Several devices on one stream", control: "switch" },
  {
    section: "Sessions",
    key: "multi_session_level",
    label: "What the extra devices may do",
    control: "select",
    options: [["viewer", "Watch"], ["gamer", "Play"], ["desktop", "Use the desktop"], ["full", "Everything"]],
    when: on("multi_session_enabled", true),
  },
  { section: "Sessions", key: "viewer_mic_allowed", label: "Allow a viewer's microphone", control: "switch" },
  { section: "Sessions", key: "virtual_display_exclusive", label: "Turn off other screens on the virtual display", control: "switch" },
  { section: "Sessions", key: "remote_desktop_return", label: "Lock the screen after Remote Desktop", control: "switch" },
  { section: "Sessions", key: "keyboard_host_layout", label: "Use this computer's keyboard layout for the touch keyboard", control: "switch" },

  ...pictureFields.map(field => ({ ...field, section: "Defaults for new devices" })),
  { section: "Defaults for new devices", key: "video_enhancement", label: "Video enhancement", help: "Upscale and sharpen the picture.", control: "select", options: [["on", "On"], ["off", "Off"]] },
  { section: "Defaults for new devices", key: "video_codec", label: "Codec", control: "select", options: codec },
  { section: "Defaults for new devices", key: "hdr_enabled", label: "HDR", control: "switch" },
  { section: "Defaults for new devices", key: "chroma_444_enabled", label: "Full colour detail (4:4:4)", control: "switch" },
  { section: "Defaults for new devices", key: "mute_host_audio", label: "Mute the computer while streaming", control: "switch" },
  { section: "Defaults for new devices", key: "gaming_mode", label: "Gaming mode", help: "Lock the pointer for camera control.", control: "switch" },
  { section: "Defaults for new devices", key: "show_performance_stats", label: "Show performance statistics", control: "switch" },

  { section: "Diagnostics", key: "debug_mode", label: "Debug mode", control: "switch" },
  { section: "Diagnostics", key: "verbose_logs", label: "Detailed logs", control: "switch" },
];

export const deviceFields: Field[] = [
  { section: "Picture", key: "displayId", label: "Display ID", help: "Use -1 for the primary display.", control: "number", min: -1, max: 65535 },
  { section: "Picture", key: "native_video_pipeline", label: "Video pipeline", control: "select", options: [["auto", "Auto"], ["d3d11", "Direct3D 11"], ["d3d12", "Direct3D 12"]] },
  { section: "Picture", key: "encoder_gpu", label: "Encoder GPU", help: "Which graphics card encodes the stream. Auto uses the one the display is connected to. Another card costs a copy of every frame, and Auto is used whenever the chosen card can't encode for the viewer.", control: "select", options: [["auto", "Auto"]] },
  { section: "Picture", key: "native_tuning", label: "Encoder tuning", help: "Optional comma-separated overrides. Supported keys are gpu, preset, tu, vbv, dpb, winbrc and nvminqp.", placeholder: "preset=3,vbv=2", control: "text", maxLength: 160 },
  { section: "Picture", key: "intra_refresh", label: "Intra refresh", help: "Refresh the picture over several frames on supported encoders.", control: "switch" },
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
  { section: "On the device", key: "quit_app_on_stop", label: "Quit the app when the stream ends", control: "switch" },
  { section: "On the device", key: "others_off", label: "Turn off other screens", help: "While this device streams its virtual display.", control: "switch" },
];

export const sessionFields: Field[] = [
  ...pictureFields.map(field => ({ ...field, advanced: field.key === "stream_aspect" })),
  { section: "Video", key: "stream_scale", label: "Scaling", control: "select", options: [["fit", "Fit to the window"], ["fill", "Fill the window"], ["native", "Actual size"]] },
  { section: "Video", advanced: true, key: "video_enhancement", label: "Video enhancement", help: "Upscale and sharpen the picture.", control: "select", options: [["on", "On"], ["off", "Off"]] },
  { section: "Video", advanced: true, key: "video_enhancement_algo", label: "Enhancement algorithm", control: "select", options: [["auto", "Auto"], ["gl-mwsr", "MWSR"], ["gl-mwsr-q", "MWSR quality"], ["gl-fsr1", "FSR 1"], ["gl-nis", "NIS"], ["gl-sgsr", "SGSR"]], when: on("video_enhancement", "on") },
  { section: "Video", advanced: true, key: "tearing_enabled", label: "Allow tearing", help: "Show each frame as soon as it decodes. Chromium on a computer only.", control: "switch", needs: "tearing" },
  { section: "Video", key: "show_performance_stats", label: "Show performance statistics", control: "switch" },

  { section: "Sound", key: "playback_volume", label: "Volume", help: "In this browser. The computer's own volume is unchanged.", control: "number", min: 0, max: 100, step: 1, unit: "%" },
  { section: "Sound", key: "playback_muted", label: "Mute in this browser", control: "switch" },

  { section: "Window", key: "fullscreen_on_start", label: "Start in full screen", control: "switch" },
  { section: "Window", advanced: true, key: "hide_fs_handle", label: "Hide the full screen handle", control: "switch" },
  { section: "Window", advanced: true, key: "power_save", label: "Power saving", help: "Use the lightest pipeline to spare the battery.", control: "switch" },

  { section: "Keyboard and mouse", key: "gaming_mode", label: "Gaming mode", help: "Lock the pointer for camera control.", control: "switch" },
  { section: "Keyboard and mouse", advanced: true, key: "mouse_sensitivity", label: "Mouse sensitivity", control: "number", min: 0.25, max: 4, step: 0.05, unit: "×" },
  { section: "Keyboard and mouse", advanced: true, key: "invert_wheel", label: "Reverse scrolling", control: "switch" },
  { section: "Keyboard and mouse", advanced: true, key: "cmd_ctrl_swap", label: "Swap Cmd and Ctrl", control: "switch" },
  { section: "Keyboard and mouse", advanced: true, key: "fullscreen_all_keys", label: "Send every key in full screen", control: "switch" },

  { section: "Touch", advanced: true, key: "touch_input", label: "Touch input", help: "Native touch sends each finger, up to 10, to the computer as its own touch screen. Needs Windows 10 or later, and Linux with one monitor.", control: "select", options: [["emulation", "Mouse emulation"], ["native", "Native touch"]], needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_screen", label: "Direct touch", help: "Use the screen as a touch screen instead of a trackpad.", control: "switch", when: on("touch_input", "emulation"), needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_sensitivity", label: "Pointer sensitivity", control: "number", min: 0.5, max: 5, step: 0.1, unit: "×", when: on("touch_input", "emulation"), needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_pad_mode", label: "On-screen controller", control: "select", options: [["auto", "When a controller is needed"], ["always", "Always"], ["never", "Never"]], needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_pad_scale", label: "Controller size", control: "number", min: 0.8, max: 1.4, step: 0.05, unit: "×", needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_pad_opacity", label: "Controller opacity", control: "number", min: 0.2, max: 1, step: 0.05, needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_pad_vibrate", label: "Vibrate on press", control: "switch", needs: "touch" },
  { section: "Touch", advanced: true, key: "touch_pad_outside", label: "Touch outside the controller", control: "select", options: [["mouse", "Moves the mouse"], ["ignore", "Does nothing"]], needs: "touch" },

  { section: "Microphone", advanced: true, key: "mic_enabled", label: "Send this device's microphone", control: "switch", needs: "microphone" },
  { section: "Microphone", advanced: true, key: "mic_quality", label: "Microphone quality", control: "select", options: [["voice", "Voice, with cleanup"], ["clean", "Clean, at a higher bitrate"]], when: on("mic_enabled", true), needs: "microphone" },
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

// These upstream controls require services absent from the native process.
// Keep the inventory discoverable without claiming a saved change took effect.
export const unavailableKeys = new Set([
  "http_port", "https_port", "autostart_enabled", "cert_auth_enabled", "pair_request_internet",
  "internet_access_enabled", "upnp_enabled", "ice_udp_mux", "stun_server", "transport_mode",
  "packet_marking", "auto_ip_detection", "lan_http_short_approval", "lan_http_short_hours",
  "multi_session_enabled", "multi_session_level", "viewer_mic_allowed", "virtual_display_exclusive",
  "remote_desktop_return", "keyboard_host_layout", "debug_mode", "verbose_logs", "quit_app_on_stop",
  "others_off", "mic_enabled", "mic_quality", "touch_pad_mode", "touch_pad_scale", "touch_pad_opacity",
  "touch_pad_vibrate", "touch_pad_outside",
]);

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
