import { encoderTuning, readEncoderGpu, resolutionLimit } from "@remote/engine-client";
import { deviceFields, globalFields, legacyStreamPreset, sessionFields, type Field } from "../src/lib/settings.ts";
import { defaultDeviceSettings, normalizeSettings, defaultSessionSettings, type SettingValue } from "../src/lib/types.ts";
import { HttpError } from "./http.ts";

// Settings of the old Moonlight Web engine. Old clients and saved files may still send them; they are dropped.
const removedKeys = new Set(["http_port", "https_port", "autostart_enabled", "cert_auth_enabled", "pair_request_internet", "internet_access_enabled", "upnp_enabled", "ice_udp_mux", "stun_server", "transport_mode", "packet_marking", "auto_ip_detection", "lan_http_short_approval", "lan_http_short_hours", "multi_session_enabled", "multi_session_level", "viewer_mic_allowed", "virtual_display_exclusive", "remote_desktop_return", "keyboard_host_layout", "debug_mode", "verbose_logs", "quit_app_on_stop", "others_off", "mic_enabled", "mic_quality", "touch_pad_mode", "touch_pad_scale", "touch_pad_opacity", "touch_pad_vibrate", "touch_pad_outside"]);

function valid(field: Field, value: unknown) {
  switch (field.control) {
    case "number": {
      if (typeof value !== "number") return false;
      const n = value / (field.scale ?? 1);
      return Number.isInteger(n) && n >= (field.min ?? 0) && n <= (field.max ?? 16384);
    }
    case "select": return (field.key === "encoder_gpu" && readEncoderGpu(value) !== undefined) || (field.key === "audio_source" && typeof value === "string" && /^app:[a-z0-9_.-]{1,96}\.exe$/i.test(value)) || field.options?.some(([option]) => value === option);
    case "switch": return typeof value === "boolean";
    case "text": return typeof value === "string" && value.length <= (field.maxLength ?? 256);
  }
}

// Viewer preferences are untrusted even when the dashboard supplied valid defaults.
// Strip every host-only option before evaluating the upstream sizing helpers.
export function viewerSettings(raw: Record<string, unknown>) {
  const prefs = normalizeSettings(defaultSessionSettings, raw);
  const safe: Record<string, SettingValue> = {};
  for (const field of [...sessionFields, legacyStreamPreset]) {
    const v = prefs[field.key as keyof typeof prefs];
    if (valid(field, v)) safe[field.key] = v;
  }
  safe.stream_bitrate_preset = prefs.stream_bitrate_preset;
  safe.touch = raw.touch === true;
  for (const key of ["screenWidth", "screenHeight"]) {
    const value = raw[key];
    if (typeof value === "number" && Number.isInteger(value)) safe[key] = value;
  }
  return safe;
}

export function checkedSettings(scope: "global" | "device", raw: unknown) {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) throw new HttpError(400, "Invalid settings.");
  const fields = scope === "global" ? [...globalFields, legacyStreamPreset] : deviceFields;
  const out: Record<string, SettingValue> = {};
  for (const [key, value] of Object.entries(raw)) {
    if (removedKeys.has(key)) continue;
    const field = fields.find(f => f.key === key);
    if (!field || !valid(field, value)) throw new HttpError(400, "Unknown or invalid setting.");
    try {
      if (key === "max_allowed_stream_resolution") resolutionLimit(value);
      if (key === "native_tuning") encoderTuning(value);
    } catch (e) {
      throw new HttpError(400, e instanceof Error ? e.message : "Invalid settings.");
    }
    out[key] = value;
  }
  return out;
}

export function deviceDefaults(server: Record<string, unknown>) {
  return normalizeSettings(defaultDeviceSettings, server);
}

export function publicDefaults(server: Record<string, unknown>) {
  return { ...normalizeSettings(defaultSessionSettings, server), instance_name: server.instance_name ?? "", check_updates: false };
}
