import assert from "node:assert/strict";
import test from "node:test";
import { defaultSessionSettings } from "../src/lib/types.ts";
import {
  bindingError, bindingFor, bindingsOf, combos, comboLines, duplicateTriggers, freeTrigger, maxBindings, parseBindings, serializeBindings, triggers,
} from "../src/lib/shortcuts.ts";

const none = { ctrlKey: false, altKey: false, metaKey: false, shiftKey: false };

test("a shortcut saved before the list existed becomes the first binding, until the list is saved", () => {
  assert.deepEqual(bindingsOf(defaultSessionSettings), []);
  assert.deepEqual(bindingsOf({ ...defaultSessionSettings, shortcut_key: "F8", shortcut_action: "Ctrl+Shift+Esc" }), [{ trigger: "F8", action: "Ctrl+Shift+Esc" }]);
  assert.deepEqual(bindingsOf({ ...defaultSessionSettings, shortcut_key: "F5", shortcut_action: "Alt+Tab" }), []);
  assert.deepEqual(bindingsOf({ ...defaultSessionSettings, shortcut_key: "F8", shortcut_bindings: "[]" }), []);
  assert.deepEqual(bindingsOf({ ...defaultSessionSettings, shortcut_key: "F8", shortcut_bindings: serializeBindings([{ trigger: "F9", action: "Win+D" }]) }), [{ trigger: "F9", action: "Win+D" }]);
});

test("stored bindings drop anything unknown, repeated or beyond the limit", () => {
  const raw = JSON.stringify([
    { trigger: "F7", action: "Alt+Tab" }, { trigger: "F7", action: "Win+D" }, { trigger: "F5", action: "Alt+Tab" },
    { trigger: "F8", action: "Format+C" }, { trigger: "F8", action: "Win+E" }, null, { trigger: "F9", action: "PrtSc" },
    { trigger: "F2", action: "Win" }, { trigger: "F4", action: "Alt+F4" },
  ]);
  assert.deepEqual(parseBindings(raw), [{ trigger: "F7", action: "Alt+Tab" }, { trigger: "F8", action: "Win+E" }, { trigger: "F9", action: "PrtSc" }, { trigger: "F2", action: "Win" }]);
  assert.equal(parseBindings(raw).length, maxBindings);
  assert.deepEqual(parseBindings("nope"), []);
  assert.deepEqual(parseBindings('{"trigger":"F7"}'), []);
});

test("repeated trigger keys are refused", () => {
  const dup = [{ trigger: "F8", action: "Alt+Tab" }, { trigger: "F8", action: "Win+D" }];
  assert.deepEqual(duplicateTriggers(dup), ["F8"]);
  assert.match(bindingError(dup) ?? "", /F8 is already used/);
  assert.equal(bindingError([{ trigger: "F8", action: "Alt+Tab" }, { trigger: "F9", action: "Alt+Tab" }]), undefined);
  assert.equal(freeTrigger([{ trigger: "F7", action: "Alt+Tab" }]), "F8");
  assert.equal(freeTrigger(triggers.map(t => ({ trigger: t.id, action: "Alt+Tab" }))), undefined);
});

test("triggers avoid browser keys and only an unmodified key with nothing held fires", () => {
  for (const key of ["F1", "F3", "F5", "F6", "F10", "F11", "F12"]) assert.ok(!triggers.some(t => t.id === key), key);
  const bindings = [{ trigger: "F8", action: "Alt+Tab" }];
  assert.equal(bindingFor(bindings, { code: "F8", ...none }, 0)?.action, "Alt+Tab");
  assert.equal(bindingFor(bindings, { code: "F9", ...none }, 0), undefined);
  assert.equal(bindingFor(bindings, { code: "F8", ...none, ctrlKey: true }, 0), undefined);
  assert.equal(bindingFor(bindings, { code: "F8", ...none, shiftKey: true }, 0), undefined);
  assert.equal(bindingFor(bindings, { code: "F8", ...none }, 1), undefined);
});

test("every combo sends keys the host accepts, in order, and releases them in reverse", () => {
  assert.deepEqual(comboLines("Alt+Tab"), ["down 18", "down 9", "up 9", "up 18"]);
  assert.deepEqual(comboLines("Win+Shift+S"), ["down 91", "down 16", "down 83", "up 83", "up 16", "up 91"]);
  assert.deepEqual(comboLines("Ctrl+Alt+Del"), ["attention"]);
  assert.equal(comboLines("Format+C"), undefined);
  for (const combo of combos) {
    const lines = comboLines(combo.id)!;
    assert.ok(lines.length > 0, combo.id);
    for (const line of lines) assert.match(line, /^(attention|(down|up) (\d+))$/);
    for (const code of combo.codes ?? []) assert.ok(code >= 8 && code <= 254, combo.id);
  }
});
