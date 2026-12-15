// Touch input: Native touch (src/lib/native-touch.ts): each finger becomes the engine's one-contact `touch` line,
// numbered 0..9, every line one the server's input boundary accepts.
import assert from "node:assert/strict";
import test from "node:test";
import { allowedInput } from "@remote/engine-client";
import { MAX_CONTACTS, nativeTouchOn, NativeTouches, onPicture, touchPressure } from "../src/lib/native-touch.ts";
import { defaultSessionSettings } from "../src/lib/types.ts";

const record = () => {
  const lines: string[] = [];
  return { lines, fingers: new NativeTouches(line => lines.push(line)) };
};

test("mouse emulation stays the default", () => {
  assert.equal(defaultSessionSettings.touch_input, "emulation");
});

test("native touch is used only when the computer says it takes it, otherwise mouse emulation", () => {
  assert.equal(nativeTouchOn("native", true), true);
  assert.equal(nativeTouchOn("native", false), false, "an older computer");
  assert.equal(nativeTouchOn("native", undefined), false, "before the stream says");
  assert.equal(nativeTouchOn("emulation", true), false);
});

test("a finger is down, moves and lifts as one contact", () => {
  const { lines, fingers } = record();
  fingers.down(41, 5000, 2500, .5, true);
  fingers.move(41, 5000, 2500, .5); // unchanged: nothing sent
  fingers.move(41, 6000, 2600, .25);
  fingers.up(41, 6100, 2600);
  assert.deepEqual(lines, ["touch down 0 5000 2500", "touch move 0 6000 2600 256", "touch up 0 6100 2600"]);
  assert.equal(fingers.anyDown, false);
  for (const line of lines) assert.ok(allowedInput("user", line) && !allowedInput("view", line), line);
});

test("ten fingers at most, each with the smallest free number", () => {
  const { lines, fingers } = record();
  for (let p = 0; p < MAX_CONTACTS + 2; p++) fingers.down(100 + p, 10000, 10000, 1, true);
  assert.equal(lines.length, MAX_CONTACTS);
  assert.equal(lines[9], "touch down 9 10000 10000 1024");
  fingers.move(110, 1, 1, 0); // the eleventh is ignored until it lifts
  fingers.up(103, 0, 0);
  fingers.down(200, 7, 7, 0, true);
  assert.deepEqual(lines.slice(MAX_CONTACTS), ["touch up 3 0 0", "touch down 3 7 7"]);
  for (const line of lines) assert.ok(line.length <= 64 && allowedInput("user", line), line);
});

test("a finger over the bars is ignored, cancels are where the finger was", () => {
  const { lines, fingers } = record();
  fingers.down(1, 0, 5000, 0, false);
  fingers.move(1, 10, 5000, 0);
  fingers.up(1, 10, 5000);
  assert.deepEqual(lines, []);
  fingers.down(2, 100, 200, 0, true);
  fingers.down(3, 300, 400, 0, true);
  fingers.cancel(2);
  fingers.cancelAll();
  fingers.move(3, 500, 500, 0); // cancelled: stays gone until it lifts
  fingers.up(3, 500, 500);
  fingers.cancelAll(false);
  assert.deepEqual(lines, ["touch down 0 100 200", "touch down 1 300 400", "touch cancel 0 100 200", "touch cancel 1 300 400"]);
  for (const line of lines) assert.ok(allowedInput("full", line), line);
});

test("the picture and the pressure", () => {
  const rect = { left: 0, top: 0, width: 200, height: 100 };
  // A 100x100 picture fitted into 200x100: bars of 50 on each side.
  assert.equal(onPicture(100, 50, rect, 100, 100, false), true);
  assert.equal(onPicture(20, 50, rect, 100, 100, false), false);
  assert.equal(onPicture(150, 50, rect, 100, 100, false), true);
  assert.equal(onPicture(20, 50, rect, 100, 100, true), true);
  assert.equal(touchPressure(.5), 0);
  assert.equal(touchPressure(0), 0);
  assert.equal(touchPressure(NaN), 0);
  assert.equal(touchPressure(.0001), 1);
  assert.equal(touchPressure(1), 1024);
  assert.equal(touchPressure(.75), 768);
});
