// Run with node apps/dashboard/tests/viewer.mjs. No host or dashboard account required.
// Covers the stream transport (requested and granted access, permissions, approval, retries), adaptation,
// personal controls, statistics, and the per-frame cost of the viewer. VIEWER_CAPTURE=<dir> saves screenshots.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const bundle = await build({
  absWorkingDir: root, bundle: true, write: false, metafile: true, jsx: "automatic", jsxImportSource: "preact",
  alias: { react: "preact/compat", "react-dom": "preact/compat", "react-dom/client": "preact/compat/client", "react/jsx-runtime": "preact/jsx-runtime" },
  define: { "process.env.NODE_ENV": '"production"' },
  stdin: { resolveDir: root, contents: `
    import { render, h } from "preact";
    import { SessionPage } from "./src/pages/session";
    import { connectBackend } from "./src/lib/backend";
    import { connectStream, mountStream, selectDisplay } from "./src/lib/stream";
    import { timing } from "./src/lib/stream-adapt";
    import { WebGlRenderer } from "../../engine/backend/headless/stream/renderers/WebGlRenderer.js";
    import { getState, setState } from "./src/lib/store";
    import { defaultDeviceSettings, defaultSessionSettings } from "./src/lib/types";
    connectBackend({ mountStream });
    const device = { id: "test", name: "Office PC", type: "desktop", access: "full", path: "Relayed",
      settings: defaultDeviceSettings, displays: [{id:"0",label:"Desk"}, {id:"2",label:"Wide"}] };
    setState({ devices: [device], sessionDefaults: { ...defaultSessionSettings, video_enhancement:"off" } });
    window.timing = timing;
    window.WebGlRenderer = WebGlRenderer;
    window.setState = setState;
    window.defaults = defaultSessionSettings;
    window.settings = () => getState().sessionSettings.test ?? getState().sessionDefaults;
    window.stats = () => getState().streamStats.test;
    window.selectDisplay = selectDisplay;
    window.connect = (access, phases) => connectStream("test", access, undefined, p => phases?.push(p));
    const app = document.getElementById("root");
    window.mount = access => render(h(SessionPage, {id:"test", requestedAccess: access}), app);
    window.unmount = () => render(null, app);
  ` },
});
// Compile the CSS from this test's sources using the production build's Tailwind inputs.
const require = createRequire(import.meta.url);
const tailwind = resolve(dirname(require.resolve("@tailwindcss/cli/package.json")), "dist/index.mjs");
const kumoSources = Object.keys(bundle.metafile.inputs).filter(file => file.includes("node_modules/@cloudflare/kumo/dist/"));
const css = execFileSync(process.execPath, [tailwind, "-i", "-", "-o", "-", "--minify"], {
  cwd: root, encoding: "utf8",
  input: ['@import "./src/app.css";', ...kumoSources.map(file => `@source "./${file}";`)].join("\n"),
});
const all = { input: true, elevated: true, displays: true, clipboard: false, files: false, audio: true };
const browser = await chromium.launch({ executablePath: process.env.REMOTE_CHROMIUM });
try {
  const page = await browser.newPage({ reducedMotion: "reduce", hasTouch: true });
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.setDefaultTimeout(8000);
  await page.route("https://viewer.test/**", route => route.fulfill({ contentType: "text/html",
    body: '<!doctype html><html lang="en" data-mode="dark" data-theme="kumo"><body><div id="root"></div></body></html>' }));
  await page.goto("https://viewer.test/");
  await page.addStyleTag({ content: css });
  await page.evaluate(() => {
    window.sockets = [];
    window.configured = 0;
    window.autoPong = undefined;
    const picture = new OffscreenCanvas(640, 360).getContext("2d").canvas;
    // connectStream asks the browser what it decodes before it opens the socket.
    window.opened = async () => {
      const n = sockets.length;
      while (sockets.length === n) await new Promise(r => setTimeout(r, 5));
      return ws;
    };
    window.WebSocket = class {
      static OPEN = 1;
      readyState = 1;
      sent = [];
      constructor() { sockets.push(this); window.ws = this; queueMicrotask(() => this.onopen()); }
      send(text) {
        this.sent.push(text);
        if (text === "ping" && autoPong !== undefined) setTimeout(() => this.readyState === 1 && this.receive({ pong: true }), autoPong);
      }
      close(code) { this.closeCode = code; this.readyState = 3; }
      get hello() { return JSON.parse(this.sent[0]); }
      receive(message) { this.onmessage({ data: JSON.stringify(message) }); }
      frame() { this.onmessage({data:new Uint8Array(125001).fill(1).buffer}); }
      start(access, permissions) { this.receive({access, codec:"h264", displayId:0, permissions}); this.frame(); }
      drop(code) { this.readyState = 3; this.onclose({code}); }
    };
    window.AudioDecoder = undefined;
    window.VideoDecoder = class {
      decodeQueueSize = 0;
      static isConfigSupported(config) { return Promise.resolve({ supported: true, config }); }
      constructor({output}) { this.output = output; }
      configure() { configured++; }
      decode(chunk) { this.output(new VideoFrame(picture, { timestamp: chunk.timestamp })); }
      close() {}
    };
  });
  await page.addScriptTag({ content: bundle.outputFiles[0].text });
  // Pings go out every second on their own, so they are left out of comparisons.
  const sent = () => page.evaluate(() => ws.sent.filter(x => x !== "ping"));
  const sockets = () => page.evaluate(() => sockets.length);

  // Loading: the page says it is connecting until the first picture.
  await page.evaluate(() => mount("user"));
  await page.getByRole("status").getByText("Connecting").waitFor();
  await page.waitForFunction(() => window.ws);
  assert.equal(await page.evaluate(() => ws.hello.access), "user", "the handshake carries the mode asked for");
  await page.evaluate(all => ws.start("user", all), all);
  await page.locator("canvas").waitFor();
  assert.equal(await page.getByText("Connecting").count(), 0);
  assert.equal(await page.locator("canvas").getAttribute("data-decoded-size"), "640x360");

  // Monitors and input under the granted permissions.
  const picker = page.getByRole("button", {name:"Select monitor"});
  await picker.focus();
  await page.keyboard.press("Enter");
  await page.getByText("Primary monitor", {exact:true}).waitFor();
  await page.getByText("Wide", {exact:true}).click();
  assert.ok((await sent()).includes("display 2"));
  assert.equal(await page.evaluate(() => stats().displayId), 0);
  await page.evaluate(() => {
    selectDisplay("test","7");
    selectDisplay("test","2\ndown 1");
    ws.receive({displayId:2});
    ws.frame();
  });
  await page.evaluate(() => ws.receive({ pong: true, hostRttMs: 12 }));
  await page.waitForFunction(() => stats().telemetry?.rttMs !== undefined);
  const stats = await page.evaluate(() => window.stats());
  assert.equal(stats.displayId, 2);
  assert.equal(stats.access, "user");
  assert.deepEqual(stats.permissions, all);
  assert.ok(stats.fps >= 1);
  assert.ok(parseFloat(stats.bitrate) > 0);
  assert.ok(stats.latencyMs >= 0);
  assert.equal(stats.telemetry.hostRttMs, 12);
  assert.equal(stats.droppedFrames, "0");
  assert.equal(stats.hardwareDecode, true);
  assert.ok(stats.startupMs >= 0);
  assert.equal(await page.evaluate(() => configured), 1);
  assert.deepEqual((await sent()).filter(x => x.startsWith("display")), ["display 2"]);
  await page.locator("canvas").press("a");
  assert.ok((await sent()).includes("down 65"));

  // A live revoke: input stops at once and nothing is sent, not even releases. A grant brings it back.
  await page.evaluate(all => ws.receive({ permissions: { ...all, input: false, displays: false } }), all);
  const before = (await sent()).length;
  await page.locator("canvas").press("b");
  await page.locator("canvas").click();
  await page.evaluate(() => selectDisplay("test", "0"));
  assert.equal((await sent()).length, before, "nothing crosses after a revoke");
  assert.equal(await page.evaluate(() => stats().permissions.input), false);
  assert.equal(await picker.isDisabled(), true);
  await page.evaluate(all => ws.receive({ permissions: all }), all);
  await page.locator("canvas").press("c");
  assert.ok((await sent()).includes("down 67"));

  // Statistics: measured stages and the ones nobody measures.
  {
    await page.getByRole("button",{name:"Statistics", exact:true}).click();
    await page.getByText("Dropped by this browser").waitFor();
    await page.getByText("Shown to the owner only").first().waitFor();
    await page.getByText("Not reported by the browser").waitFor();
    // Host engine statistics: only the owner asks, about once a second while the overlay is open.
    await page.waitForTimeout(1200);
    assert.ok(!(await sent()).includes("stats"), "only the owner polls the engine");
    await page.evaluate(() => setState({ me: { id: "owner", name: "Owner", initials: "O", email: "o@example.test", role: "Admin" } }));
    await page.getByText("Not reported by the host").first().waitFor();
    await page.waitForFunction(() => ws.sent.includes("stats"));
    await page.evaluate(() => ws.receive({ engineStats: { version: 1, displayId: 2, windowMs: 1000, captured: 3000, encoded: 3010,
      capturedFps: 59.6, encodedFps: 60, captureMissed: 7, captureDuplicates: 0, captureTimeouts: 3, encodedRepeats: 10,
      preEncodeDrops: 1, cadenceSkips: 1, encoderDrops: 2, encoderQueueOverflows: 4, encoderQueueDepth: 1, encodeSamples: 60,
      encodeMsAvg: 3.24, encodeMsP95: 5.06, hostInputToEncodeMs: 21.5 } }));
    const row = label => page.getByText(label, {exact:true}).locator("xpath=following-sibling::dd").textContent();
    await page.getByText("3.2 ms, p95 5.1 ms").waitFor();
    assert.equal(await row("Input to encode, host only"), "21.5 ms");
    assert.equal(await row("Captured by the host"), "60 fps");
    assert.equal(await row("Encoded by the host"), "60 fps");
    assert.equal(await row("Missed by host capture"), "7");
    assert.equal(await row("Host encoder failures"), "2");
    assert.equal(await row("Replaced in encoder queue"), "4");
    await page.getByText(/not end-to-end latency/).waitFor();
    // A malformed report changes nothing; an engine that stops answering is shown as not reporting.
    await page.evaluate(() => ws.receive({ engineStats: { version: 1, displayId: 2, encodedFps: "fast" } }));
    assert.equal(await row("Input to encode, host only"), "21.5 ms");
    if (process.env.VIEWER_CAPTURE) await page.screenshot({path: resolve(process.env.VIEWER_CAPTURE,"viewer-stats.png")});
    await page.getByRole("button",{name:"Close statistics"}).click();
    await page.evaluate(() => setState({ me: null }));
  }

  // 4005: access changed. The retry asks for no more than was granted, and the server may lower it.
  await page.evaluate(() => ws.drop(4005));
  await page.getByText(/Connection lost/).waitFor();
  await page.waitForFunction(() => sockets.length === 2);
  assert.equal(await page.evaluate(() => ws.hello.access), "user");
  await page.evaluate(all => ws.start("view", { ...all, input: false, elevated: false }), all);
  await page.locator("canvas").waitFor();
  const quiet = (await sent()).length;
  await page.locator("canvas").press("a");
  assert.equal((await sent()).length, quiet, "view only sends no input");
  await page.evaluate(() => ws.drop(4012));
  await page.getByText(/Connection lost/).waitFor();
  assert.equal(await page.evaluate(() => window.stats().fps), undefined);
  await page.waitForFunction(() => sockets.length === 3);
  assert.equal(await page.evaluate(() => ws.hello.access), "view", "retries keep the lowered mode");
  // An intro granting more than was asked for is refused.
  await page.evaluate(() => ws.start("full"));
  await page.getByText("Invalid stream response.").waitFor();
  await page.evaluate(() => unmount());

  // Approval: the owner has to approve, and the page waits without timing out.
  const phases = await page.evaluate(async all => {
    const phases = [];
    const pending = connect("full", phases);
    await opened();
    ws.receive({ pending: "approval" });
    const waiting = window.stats().phase;
    ws.start("full", all);
    await pending;
    return [...phases, waiting];
  }, all);
  assert.deepEqual(phases, ["connecting", "approval", "connecting", "Approval"]);
  await page.evaluate(() => mount("full"));
  await page.locator("canvas").waitFor();
  assert.equal(await sockets(), 4, "mounting reuses the approved stream");
  await page.evaluate(() => setState({ sessionSettings: { test: { ...settings(), shortcut_key: "F8", shortcut_action: "Alt+Tab" } } }));
  const beforeShortcut = (await sent()).length;
  await page.locator("canvas").press("F8");
  assert.deepEqual((await sent()).slice(beforeShortcut), ["down 18", "down 9", "up 9", "up 18"]);
  await page.evaluate(() => unmount());
  await page.evaluate(async () => {
    const pending = connect("full").catch(e => e.message);
    await opened();
    ws.receive({ pending: "approval" });
    ws.drop(4003);
    window.declined = await pending;
  });
  assert.equal(await page.evaluate(() => window.declined), "The owner declined this session.");

  // A terminal close between the Connect page and Session page must survive mounting.
  await page.evaluate(async all => {
    const pending = connect("full");
    await opened();
    ws.start("full", all);
    await pending;
    selectDisplay("test", "2");
    ws.drop(4003);
    mount("full");
  }, all);
  await page.getByText(/don't have access/).waitFor();
  assert.ok((await sent()).includes("display 2"));
  await page.evaluate(() => unmount());

  // Adaptation: queueing lowers the bitrate by reconnecting and keeps the old picture until approval or new video.
  await page.evaluate(() => {
    Object.assign(timing, { graceMs: 0, window: 2, downAfter: 2, cooldownMs: 0 });
    setState({ streamStats: {}, sessionSettings: { test: { ...defaults, video_enhancement: "off", stream_bitrate_auto: false, stream_bitrate: 20000 } } });
    autoPong = 0;
    mount("full");
  });
  await page.waitForFunction(() => sockets.length === 7);
  await page.evaluate(all => ws.start("user", all), all);
  await page.locator("canvas").waitFor();
  await page.waitForFunction(() => window.stats().telemetry?.rttBaseMs !== undefined);
  await page.evaluate(() => { autoPong = 400; });
  await page.waitForFunction(() => sockets.length === 8, null, { timeout: 15000 });
  await page.getByText("Adjusting the stream to this connection.").waitFor();
  assert.equal(await page.locator("canvas").count(), 1, "the last picture stays while the new stream starts");
  const adapted = await page.evaluate(() => ws.hello);
  assert.equal(adapted.stream_bitrate_auto, false);
  assert.equal(adapted.stream_bitrate, 14000);
  assert.equal(adapted.access, "user", "adaptation keeps the granted access cap");
  assert.equal(await page.evaluate(() => sockets.at(-2).closeCode), 4008, "the old socket identifies a planned restart");
  await page.evaluate(() => ws.receive({ pending: "approval" }));
  await page.getByText("Waiting for the owner to approve this session.").waitFor();
  assert.equal(await page.locator("canvas").count(), 0, "approval hides the old picture");
  assert.deepEqual(await sent(), [JSON.stringify(adapted)], "approval sends neither input nor telemetry pings");
  await page.evaluate(all => { autoPong = 0; ws.start("user", all); }, all);
  await page.waitForFunction(() => window.stats().phase === "Connected");
  assert.equal(await page.locator("canvas").count(), 1, "the old picture is gone once the new one shows");
  await page.waitForFunction(() => window.stats().adapt?.held === "14 Mbps");
  await page.evaluate(() => {
    setState({ sessionSettings: { test: { ...settings(), stream_bitrate: 12000 } } });
    autoPong = 400;
  });
  await page.waitForFunction(() => window.stats().telemetry?.queueDelayMs > 150);
  await page.waitForTimeout(2200);
  assert.equal(await sockets(), 8, "adaptation leaves pending bitrate edits for the viewer to apply");
  assert.equal(await page.evaluate(() => stats().adapt.ceilingKbps), 20000, "telemetry reports the applied ceiling");
  await page.evaluate(() => {
    setState({ sessionSettings: { test: { ...settings(), stream_bitrate: 20000 } } });
    autoPong = 0;
  });
  await page.evaluate(() => Object.assign(timing, { graceMs: 1e9 }));

  // Personal controls: a video change waits for Apply now, which restarts the stream with it.
  {
    await page.getByRole("button", { name: "Stream controls" }).click();
    await page.getByText("Up to date.").waitFor();
    await page.getByRole("tab", { name: "Fill" }).click();
    await page.waitForFunction(() => document.querySelector("canvas").classList.contains("object-cover"));
    await page.getByRole("switch", { name: "Adapt to the connection" }).click();
    const bitrate = page.getByRole("slider", { name: "Maximum bitrate" });
    await bitrate.press("ArrowLeft");
    await page.getByRole("combobox", { name: "Resolution" }).click();
    await page.getByRole("option", { name: "Fixed height" }).click();
    await page.getByRole("combobox", { name: "Fixed height" }).click();
    await page.getByRole("option", { name: "1440 px" }).click();
    assert.equal(await sockets(), 8, "pending controls leave the active stream running");
    await page.getByText("Changes apply when the stream restarts.").waitFor();
    if (process.env.VIEWER_CAPTURE) await page.screenshot({path: resolve(process.env.VIEWER_CAPTURE,"viewer-controls.png")});
    await page.getByRole("button", { name: "Apply now" }).click();
    await page.waitForFunction(() => sockets.length === 9);
    const applied = await page.evaluate(() => ws.hello);
    assert.equal(applied.stream_bitrate, 19000, "the new manual ceiling goes out on apply");
    assert.equal(applied.stream_height, 1440);
    assert.equal(applied.access, "user");
    assert.equal(applied.stream_adaptive, false);
    await page.evaluate(all => ws.start("user", all), all);
    await page.waitForFunction(() => window.stats().phase === "Connected");
    await page.keyboard.press("Escape");
    await page.evaluate(() => setState({ sessionSettings: { test: { ...settings(), shortcut_key: "F8", shortcut_action: "Alt+Tab" } } }));
    await page.getByRole("button", { name: "Session settings" }).click();
    const dialog = page.getByRole("dialog", { name: "Session settings" });
    await dialog.getByRole("heading", { name: "Viewer settings backup" }).waitFor();
    assert.equal(await dialog.getByText("Preset", { exact: true }).count(), 0);
    const [download] = await Promise.all([page.waitForEvent("download"), dialog.getByRole("button", { name: "Export settings" }).click()]);
    const backup = JSON.parse(await readFile(await download.path(), "utf8"));
    assert.equal(backup.format, "remote-viewer-v1");
    assert.equal(backup.preferences.stream_bitrate, 19000);
    assert.equal(backup.preferences.shortcut_key, undefined);
    const file = dialog.locator('input[type="file"]');
    const upload = preferences => file.setInputFiles({ name: "remote-viewer.json", mimeType: "application/json",
      buffer: Buffer.from(JSON.stringify({ ...backup, preferences })) });
    await upload({ video_codec: "hevc" });
    await dialog.getByText("Choose a valid Remote viewer settings backup.").waitFor();
    await upload({ stream_bitrate: 12000 });
    await dialog.getByText(/Preferences imported/).waitFor();
    assert.equal(await page.evaluate(() => settings().stream_bitrate), 12000);
    // Remote shortcuts: the old single shortcut is the first row, a repeated key is refused, the reference lists them.
    const bindings = () => page.evaluate(() => settings().shortcut_bindings);
    assert.equal(await bindings(), "");
    await dialog.getByRole("button", { name: "Add a shortcut" }).click();
    assert.equal(await bindings(), '[{"trigger":"F8","action":"Alt+Tab"},{"trigger":"F7","action":"Alt+Tab"}]');
    await dialog.getByRole("combobox", { name: "Shortcut 2 key" }).click();
    await page.getByRole("option", { name: "F8", exact: true }).click();
    await dialog.getByRole("alert").getByText(/F8 is already used.*not saved/).waitFor();
    assert.equal(await bindings(), '[{"trigger":"F8","action":"Alt+Tab"},{"trigger":"F7","action":"Alt+Tab"}]');
    await dialog.getByRole("combobox", { name: "Shortcut 2 key" }).click();
    await page.getByRole("option", { name: "F9", exact: true }).click();
    assert.equal(await dialog.getByRole("alert").count(), 0);
    assert.equal(await page.evaluate(() => settings().shortcut_key), "off");
    await dialog.getByRole("button", { name: "Keyboard shortcut reference" }).click();
    const reference = page.getByRole("dialog", { name: "Keyboard shortcuts" });
    await reference.getByRole("table", { name: "Remote shortcuts" }).getByText("F9").waitFor();
    await reference.getByRole("table", { name: "Session shortcuts" }).getByText("Hold Esc for 1 second").waitFor();
    await reference.getByRole("button", { name: "Done" }).click();
    await reference.waitFor({ state: "hidden" });
    await dialog.getByRole("button", { name: "Cancel" }).click();
    assert.equal(await bindings(), "");
    assert.equal(await page.evaluate(() => settings().shortcut_key), "F8");
    assert.equal(await page.evaluate(() => settings().stream_bitrate), 19000);
    // ? opens the reference outside the picture; inside the picture it is typed on the computer instead.
    await dialog.waitFor({ state: "hidden" });
    await page.evaluate(() => document.activeElement?.blur());
    await page.keyboard.press("?");
    await page.getByRole("dialog", { name: "Keyboard shortcuts" }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("dialog", { name: "Keyboard shortcuts" }).waitFor({ state: "hidden" });
    await page.getByRole("button", { name: "Keyboard shortcuts" }).click();
    await page.getByRole("dialog", { name: "Keyboard shortcuts" }).waitFor();
    await page.keyboard.press("Escape");
    await page.getByRole("dialog", { name: "Keyboard shortcuts" }).waitFor({ state: "hidden" });
    await page.locator("canvas").focus();
    await page.keyboard.press("?");
    assert.equal(await page.getByRole("dialog", { name: "Keyboard shortcuts" }).count(), 0);
    await page.setViewportSize({ width: 700, height: 700 });
    const disconnect = page.getByRole("button", { name: "Disconnect", exact: true });
    const disconnectBounds = await disconnect.boundingBox();
    assert.ok(disconnectBounds.x + disconnectBounds.width <= 700);
    await page.setViewportSize({ width: 375, height: 667 });
    const streamControls = page.getByRole("button", { name: "Stream controls" });
    await streamControls.tap();
    const controls = page.getByRole("dialog", { name: "Stream", exact: true });
    await controls.waitFor();
    const bounds = await controls.boundingBox();
    assert.ok(bounds.x >= 0 && bounds.x + bounds.width <= 375 && bounds.y + bounds.height <= 667);
    if (process.env.VIEWER_CAPTURE) await page.screenshot({path: resolve(process.env.VIEWER_CAPTURE,"viewer-mobile.png")});
    await page.keyboard.press("Escape");
    await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "Stream controls");
    await page.setViewportSize({ width: 1280, height: 720 });
  }

  // Per-frame cost of receive, decode hand-off, draw and measurement on the main thread.
  const perFrame = await page.evaluate(() => {
    for (let i = 0; i < 30; i++) ws.frame();
    const t = performance.now();
    for (let i = 0; i < 300; i++) ws.frame();
    return (performance.now() - t) / 300;
  });
  console.log(`Viewer main thread: ${perFrame.toFixed(3)} ms per 125 kB frame, mock decoder included`);
  assert.ok(perFrame < 4, `per-frame cost ${perFrame} ms`);

  await page.evaluate(() => unmount());
  await page.waitForTimeout(1200);
  assert.equal(await sockets(), 9, "nothing reconnects after leaving the page");

  // A lower intro must cap retries even if the connection drops before showing a frame.
  await page.evaluate(() => mount("full"));
  await page.waitForFunction(() => sockets.length === 10);
  await page.evaluate(all => {
    ws.receive({ access: "user", codec: "h264", permissions: all });
    ws.drop(4012);
  }, all);
  await page.waitForFunction(() => sockets.length === 11);
  assert.equal(await page.evaluate(() => ws.hello.access), "user");
  await page.evaluate(() => unmount());

  // WebGL can skip a frame without rejecting draw(). The picture is ready only when afterDraw fires.
  await page.evaluate(() => {
    setState({ sessionSettings: { test: { ...settings(), video_enhancement: "on" } } });
    WebGlRenderer.create = async () => ({
      setAlgo() {}, setOutputSize() {}, dispose() {},
      async draw(frame) {
        frame.close();
        if (window.drawSucceeds) this.afterDraw?.();
      },
    });
    mount("view");
  });
  await page.waitForFunction(() => sockets.length === 12);
  await page.evaluate(() => ws.start("view"));
  await page.getByRole("status").getByText("Connecting").waitFor();
  assert.equal(await page.locator("canvas").count(), 0);
  await page.evaluate(() => { window.drawSucceeds = true; ws.frame(); });
  await page.locator("canvas").waitFor();
  await page.evaluate(() => unmount());
  assert.deepEqual(errors, []);
  console.log("Viewer checks passed");
} finally {
  await browser.close();
}
