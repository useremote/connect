import { allows, sessionFields } from "./settings.ts";
import type { SessionSettings } from "./types.ts";

// Only portable presentation and input preferences. Never serialize an account, device, or server object.
const portable = new Set([
  "stream_resolution", "stream_height", "stream_aspect", "stream_fps", "stream_bitrate", "stream_bitrate_auto",
  "stream_custom_width", "stream_custom_height", "show_performance_stats", "invert_wheel", "mouse_sensitivity",
  "stream_scale", "playback_volume", "playback_muted", "stream_adaptive", "stream_preset", "stream_latency",
]);

function valid(key: string, value: unknown) {
  if (!portable.has(key)) return false;
  const field = sessionFields.find(f => f.key === key);
  if (!field) return false;
  if (field.control === "switch") return typeof value === "boolean";
  if (field.control === "select") return allows(field, value);
  if (field.control !== "number" || typeof value !== "number" || !Number.isFinite(value)) return false;
  if (field.off && value === field.off.value) return true;
  const n = value / (field.scale ?? 1);
  const steps = (n - (field.min ?? 0)) / (field.step ?? 1);
  return n >= (field.min ?? 0) && n <= (field.max ?? 16384) && Math.abs(steps - Math.round(steps)) < 1e-7;
}

export function exportPreferences(settings: SessionSettings) {
  const preferences = Object.fromEntries(Object.entries(settings).filter(([key, value]) => valid(key, value)));
  return JSON.stringify({ format: "remote-viewer-v1", preferences }, null, 2);
}

export function importPreferences(raw: string, previous: SessionSettings): SessionSettings {
  const invalid = new Error("Choose a valid Remote viewer settings backup.");
  if (raw.length > 16384) throw invalid;
  let data;
  try { data = JSON.parse(raw); } catch { throw invalid; }
  const prefs = data?.preferences;
  if (data?.format !== "remote-viewer-v1" || !prefs || typeof prefs !== "object" || Array.isArray(prefs) ||
      !Object.keys(prefs).length || Object.entries(prefs).some(([key, value]) => !valid(key, value))) throw invalid;
  return { ...previous, ...prefs };
}
