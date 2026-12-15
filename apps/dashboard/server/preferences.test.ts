import assert from "node:assert/strict";
import test from "node:test";
import { defaultSessionSettings } from "../src/lib/types.ts";
import { exportPreferences, importPreferences } from "../src/lib/preferences.ts";

test("viewer backups copy valid personal values and never restore host, account or capture settings", () => {
  const settings = { ...defaultSessionSettings, stream_bitrate: 35000, stream_scale: "fill", token: "private", fullscreen_all_keys: true };
  const backup = exportPreferences(settings);
  assert.doesNotMatch(backup, /private|token|fullscreen_all_keys|mic_enabled|shortcut_action/);
  const restored = importPreferences(backup, defaultSessionSettings);
  assert.equal(restored.stream_bitrate, 35000);
  assert.equal(restored.stream_scale, "fill");
  assert.equal(restored.fullscreen_all_keys, false);
  for (const preferences of [{ stream_bitrate: 150001 }, { stream_bitrate: "20" }, { stream_scale: "wrong" }, { token: "private" }, { fullscreen_all_keys: true }]) {
    assert.throws(() => importPreferences(JSON.stringify({ format: "remote-viewer-v1", preferences }), defaultSessionSettings));
  }
  assert.throws(() => importPreferences("x".repeat(16385), defaultSessionSettings));
});
