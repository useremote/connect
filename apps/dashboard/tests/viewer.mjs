// Run with node apps/dashboard/tests/viewer.mjs. No host or dashboard account required.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { existsSync, readdirSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const bundle = await build({
  absWorkingDir: root, bundle: true, write: false, jsx: "automatic", jsxImportSource: "preact",
  alias: { react: "preact/compat", "react-dom": "preact/compat", "react/jsx-runtime": "preact/jsx-runtime" },
  define: { "process.env.NODE_ENV": '"production"' },
  stdin: { resolveDir: root, contents: `
    import { render, h } from "preact";
    import { SessionPage } from "./src/pages/session";
    import { connectBackend } from "./src/lib/backend";
    import { connectStream, mountStream, selectDisplay } from "./src/lib/stream";
    import { getState, setState } from "./src/lib/store";
    import { defaultDeviceSettings, defaultSessionSettings } from "./src/lib/types";
    connectBackend({ mountStream });
    const device = { id: "test", name: "Office PC", type: "desktop", access: "view", path: "Relayed",
      settings: defaultDeviceSettings, displays: [{id:"0",label:"Desk"}, {id:"2",label:"Wide"}] };
    setState({ devices: [device], sessionDefaults: { ...defaultSessionSettings, video_enhancement:"off" } });
    window.stats = () => getState().streamStats.test;
    window.selectDisplay = selectDisplay;
    window.connect = () => connectStream("test");
    window.mount = () => render(h(SessionPage, {id:"test"}), document.body);
    window.unmount = () => render(null, document.body);
    window.mount();
  ` },
});
const browser = await chromium.launch({ executablePath: process.env.REMOTE_CHROMIUM });
try {
  const page = await browser.newPage({ reducedMotion: "reduce", hasTouch: true });
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.setDefaultTimeout(5000);
  await page.route("https://viewer.test/**", route => route.fulfill({ contentType: "text/html", body: "<!doctype html><body></body>" }));
  await page.goto("https://viewer.test/");
  const assets = resolve(root, "dist/assets");
  const css = existsSync(assets) && readdirSync(assets).find(name => /^app.*\.css$/.test(name));
  if (css) await page.addStyleTag({ path: resolve(assets, css) });
  await page.evaluate(() => {
    window.sockets = [];
    window.configured = 0;
    window.WebSocket = class {
      static OPEN = 1;
      readyState = 1;
      sent = [];
      constructor() { sockets.push(this); window.ws = this; queueMicrotask(() => this.onopen()); }
      send(text) { this.sent.push(text); }
      close() { this.readyState = 3; }
      receive(message) { this.onmessage({ data: JSON.stringify(message) }); }
      frame() { this.onmessage({data:new Uint8Array(125001).fill(1).buffer}); }
      start(access) { this.receive({access, codec:"h264", displayId:0}); this.frame(); }
      drop(code) { this.onclose({code}); }
    };
    window.AudioDecoder = undefined;
    window.VideoDecoder = class {
      constructor({output}) { this.output = output; }
      configure() { configured++; }
      decode() { this.output(new VideoFrame(new OffscreenCanvas(640,360).getContext("2d").canvas, {timestamp:0})); }
      close() {}
    };
  });
  await page.addScriptTag({ content: bundle.outputFiles[0].text });
  await page.waitForFunction(() => window.ws);
  await page.evaluate(() => ws.start("view"));
  const picker = page.getByRole("button", {name:"Select monitor"});
  await page.locator("canvas").waitFor();
  await picker.focus();
  await page.keyboard.press("Enter");
  await page.getByText("Primary monitor", {exact:true}).waitFor();
  await page.getByText("Wide", {exact:true}).click();
  assert.equal(await page.evaluate(() => ws.sent.includes("display 2")), true);
  assert.equal(await page.evaluate(() => stats().displayId), 0);
  await page.evaluate(() => {
    selectDisplay("test","7");
    selectDisplay("test","2\ndown 1");
    ws.receive({displayId:2});
    ws.frame();
  });
  await page.waitForFunction(() => ws.sent.includes("ping"));
  await page.evaluate(() => ws.receive({pong:true}));
  const stats = await page.evaluate(() => window.stats());
  assert.equal(stats.displayId, 2);
  assert.equal(stats.fps, 1);
  assert.ok(parseFloat(stats.bitrate) > 0);
  assert.ok(stats.latencyMs >= 0);
  assert.equal(stats.droppedFrames, "0");
  assert.equal(await page.evaluate(() => configured), 1);
  assert.deepEqual(await page.evaluate(() => ws.sent.filter(x => x.startsWith("display"))), ["display 2"]);
  await page.locator("canvas").press("a");
  assert.equal(await page.evaluate(() => ws.sent.includes("down 65")), false);
  if (css) {
    await page.getByRole("button",{name:"Statistics", exact:true}).click();
    await page.getByText("Viewer drops").waitFor();
    if (process.env.VIEWER_CAPTURE) await page.screenshot({path: resolve(process.env.VIEWER_CAPTURE,"viewer-wide.png")});
    await page.getByRole("button",{name:"Close statistics"}).click();
    await page.setViewportSize({width:375,height:667});
    await picker.tap();
    await page.getByText("Desk",{exact:true}).waitFor();
    if (process.env.VIEWER_CAPTURE) await page.screenshot({path: resolve(process.env.VIEWER_CAPTURE,"viewer-mobile.png")});
    await page.getByText("Desk",{exact:true}).tap();
  }
  await page.evaluate(() => ws.drop(4012));
  await page.getByText(/Connection lost/).waitFor();
  assert.equal(await page.evaluate(() => window.stats().fps), undefined);
  await page.waitForFunction(() => sockets.length === 2);
  await page.evaluate(() => ws.start("user"));
  await page.locator("canvas").press("a");
  assert.equal(await page.evaluate(() => ws.sent.includes("down 65")), true);
  await page.evaluate(() => ws.drop(4001));
  await page.getByText(/session ended/i).waitFor();
  await page.waitForTimeout(1200);
  assert.equal(await page.evaluate(() => sockets.length), 2);
  // A terminal close between the Connect page and Session page must survive mounting.
  await page.evaluate(async () => {
    unmount();
    const pending = connect();
    ws.start("full");
    await pending;
    selectDisplay("test", "2");
    ws.drop(4003);
    mount();
  });
  await page.getByText(/don't have access/).waitFor();
  assert.equal(await page.evaluate(() => ws.sent.includes("display 2")), true);
  assert.equal(await page.evaluate(() => sockets.length), 3);
  await page.evaluate(async () => {
    unmount();
    const pending = connect();
    ws.start("full");
    await pending;
    mount();
  });
  await page.locator("canvas").waitFor();
  await page.evaluate(() => ws.drop(1006));
  await page.getByText(/Connection lost/).waitFor();
  await page.evaluate(() => unmount());
  await page.waitForTimeout(1200);
  assert.equal(await page.evaluate(() => sockets.length), 4);
  assert.deepEqual(errors, []);
  console.log("Viewer checks passed");
} finally {
  await browser.close();
}

