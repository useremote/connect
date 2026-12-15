// Run with node apps/dashboard/tests/transfer-ui.mjs. Fake sockets and in-memory files only: no host, no
// dashboard, and the system clipboard is never read or written.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { existsSync, readdirSync, readFileSync } from "node:fs";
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
    import { mountStream } from "./src/lib/stream";
    import { setState, toasts } from "./src/lib/store";
    window.toastTitles = [];
    const add = toasts.add.bind(toasts);
    toasts.add = t => (window.toastTitles.push(t.title), add(t));
    import { defaultDeviceSettings, defaultSessionSettings } from "./src/lib/types";
    connectBackend({ mountStream });
    const device = { id: "test", name: "Office PC", type: "desktop", access: "full", path: "Relayed", settings: defaultDeviceSettings, displays: [] };
    setState({ devices: [device], sessionDefaults: { ...defaultSessionSettings, video_enhancement: "off" } });
    render(h(SessionPage, { id: "test", requestedAccess: "full" }), document.body);
  ` },
});

const browser = await chromium.launch({ executablePath: process.env.REMOTE_CHROMIUM });
try {
  const context = await browser.newContext({ reducedMotion: "reduce", acceptDownloads: true });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.setDefaultTimeout(5000);
  // TRANSFER_SHOTS=<folder> saves screenshots of each step at the current width.
  const shot = async name => process.env.TRANSFER_SHOTS && await page.waitForTimeout(400) === undefined && page.screenshot({ path: resolve(process.env.TRANSFER_SHOTS, `${name}-${page.viewportSize().width}.png`) });
  await page.setViewportSize({ width: Number(process.env.TRANSFER_WIDTH) || 1280, height: 800 });
  await page.route("https://viewer.test/**", route => route.fulfill({ contentType: "text/html", body: "<!doctype html><body></body>" }));
  await page.goto("https://viewer.test/");
  const assets = resolve(root, "dist/assets");
  const css = existsSync(assets) && readdirSync(assets).find(name => /^app.*\.css$/.test(name));
  if (css) await page.addStyleTag({ path: resolve(assets, css) });
  await page.evaluate(() => {
    // The clipboard is never touched: any use fails the test.
    Object.defineProperty(navigator, "clipboard", { value: { readText: () => { window.clipboardUsed = true; return Promise.reject(); }, writeText: () => { window.clipboardUsed = true; return Promise.reject(); } } });
    window.WebSocket = class {
      static OPEN = 1;
      readyState = 1;
      bufferedAmount = 0;
      sent = [];
      listeners = [];
      constructor() { window.ws = this; queueMicrotask(() => this.onopen()); }
      send(data) { this.sent.push(typeof data === "string" ? data : Array.from(data)); }
      close() { this.readyState = 3; }
      addEventListener(type, fn) { if (type === "close") this.listeners.push(fn); }
      receive(message) { this.onmessage({ data: JSON.stringify(message) }); }
      binary(bytes) { this.onmessage({ data: new Uint8Array(bytes).buffer }); }
      transfers() { return this.sent.filter(s => typeof s === "string" && s.startsWith('{"transfer"')).map(s => JSON.parse(s).transfer); }
      frames() { return this.sent.filter(s => typeof s !== "string"); }
    };
    window.AudioDecoder = undefined;
    window.VideoDecoder = class {
      static isConfigSupported() { return Promise.resolve({ supported: false }); }
      constructor({ output }) { this.output = output; }
      get decodeQueueSize() { return 0; }
      configure() {}
      decode() { this.output(new VideoFrame(new OffscreenCanvas(640, 360).getContext("2d").canvas, { timestamp: 0 })); }
      close() {}
    };
  });
  await page.addScriptTag({ content: bundle.outputFiles[0].text });
  await page.waitForFunction(() => window.ws);
  const permissions = { input: true, elevated: true, displays: true, clipboard: true, files: true, audio: true };
  await page.evaluate(p => {
    ws.receive({ access: "full", codec: "h264", displayId: 0, permissions: p });
    ws.binary([1, ...new Array(64).fill(1)]);
  }, permissions);
  await page.locator("canvas").waitFor();

  const menu = page.getByRole("button", { name: "Clipboard and files" });
  await menu.click();
  await page.getByText("has not turned on clipboard or file sharing").waitFor();
  await shot("menu-off");
  assert.equal(await page.getByRole("menuitem", { name: "Send text to the computer" }).getAttribute("aria-disabled"), "true", "off until the host says so");
  await page.keyboard.press("Escape");

  await page.evaluate(() => ws.receive({ transfer: { t: "hello", v: 1, clipboardIn: true, clipboardOut: true, filesIn: true, filesOut: true } }));

  // Text to the computer: typed into the dialog, sent only on Send.
  await menu.click();
  await page.getByRole("menuitem", { name: "Send text to the computer" }).click();
  const dialog = page.getByRole("dialog", { name: "Send text to the computer" });
  await dialog.getByLabel("Text").fill("line one\nline two");
  await shot("send-text");
  assert.equal(await page.evaluate(() => ws.transfers().length), 0);
  await dialog.getByRole("button", { name: "Send" }).click();
  assert.deepEqual(await page.evaluate(() => ws.transfers().at(-1)), { t: "clip-put", text: "line one\nline two" });
  await page.evaluate(() => ws.receive({ transfer: { t: "clip-done" } }));
  await page.waitForFunction(() => toastTitles.includes("Text sent to the computer's clipboard"));

  // The computer's clipboard: shown for the person to copy, never written by itself.
  await menu.click();
  await page.getByRole("menuitem", { name: "Get the computer's clipboard" }).click();
  assert.deepEqual(await page.evaluate(() => ws.transfers().at(-1)), { t: "clip-get" });
  await page.evaluate(() => ws.receive({ transfer: { t: "clip", text: "from the host" } }));
  const shown = page.getByRole("dialog", { name: "Clipboard of Office PC" });
  assert.equal(await shown.getByLabel("Text").inputValue(), "from the host");
  await shot("clipboard");
  await shown.getByRole("button", { name: "Close" }).click();
  await shown.waitFor({ state: "hidden" });

  // A file to the computer: picked in the browser, offered, then sent in window-limited chunks.
  const size = 80 * 1024;
  const payload = Buffer.alloc(size, 0x5a);
  await menu.click();
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("menuitem", { name: "Send a file" }).click();
  await (await chooser).setFiles({ name: "../notes:v2.txt", mimeType: "text/plain", buffer: payload });
  const offer = await page.evaluate(() => ws.transfers().at(-1));
  assert.equal(offer.t, "offer");
  assert.equal(offer.name, "notes_v2.txt");
  assert.equal(offer.size, size);
  await page.getByText("Waiting for the computer to accept").waitFor();
  await shot("progress");
  assert.equal(await page.evaluate(() => ws.frames().length), 0, "no bytes before the computer accepts");
  await page.evaluate(xid => ws.receive({ transfer: { t: "accept", xid } }), offer.xid);
  await page.waitForFunction(() => ws.transfers().at(-1).t === "done");
  const frames = await page.evaluate(() => ws.frames());
  assert.equal(frames.length, 3);
  assert.ok(frames.every(f => f[0] === 0x10 && f.length <= 32 * 1024 + 9));
  assert.equal(frames.reduce((n, f) => n + f.length - 9, 0), size);
  await page.evaluate(xid => { ws.receive({ transfer: { t: "ack", xid, bytes: 80 * 1024 } }); ws.receive({ transfer: { t: "complete", xid, name: "notes_v2 (1).txt" } }); }, offer.xid);
  await page.waitForFunction(() => toastTitles.includes("notes_v2.txt was saved on the computer as notes_v2 (1).txt"));

  // A file from the computer: nothing is received before the viewer accepts, and it only downloads.
  const xid = "00112233445566ff";
  await page.evaluate(xid => ws.receive({ transfer: { t: "offer", xid, name: "report.pdf", size: 5 } }), xid);
  const ask = page.getByRole("dialog", { name: "Download a file from Office PC?" });
  await ask.getByText("nothing opens it").waitFor();
  await shot("offer");
  await ask.getByRole("button", { name: "Download" }).click();
  assert.deepEqual(await page.evaluate(() => ws.transfers().at(-1)), { t: "accept", xid });
  const download = page.waitForEvent("download");
  await page.evaluate(xid => {
    const id = xid.match(/../g).map(h => parseInt(h, 16));
    ws.binary([0x11, ...id, 104, 101, 108, 108, 111]);
    ws.receive({ transfer: { t: "done", xid } });
  }, xid);
  const file = await download;
  assert.equal(file.suggestedFilename(), "report.pdf");
  assert.equal(readFileSync(await file.path(), "utf8"), "hello");
  const answers = await page.evaluate(() => ws.transfers().slice(-2));
  assert.deepEqual(answers, [{ t: "ack", xid, bytes: 5 }, { t: "complete", xid, name: "report.pdf" }]);

  // Declining sends nothing back but the refusal, and a lost permission hides the menu.
  await page.evaluate(() => ws.receive({ transfer: { t: "offer", xid: "aaaaaaaaaaaaaaaa", name: "setup.exe", size: 10 } }));
  await page.getByRole("dialog", { name: "Download a file from Office PC?" }).getByRole("button", { name: "Decline" }).click();
  assert.deepEqual(await page.evaluate(() => ws.transfers().at(-1)), { t: "reject", xid: "aaaaaaaaaaaaaaaa", reason: "cancelled" });
  await page.evaluate(p => ws.receive({ permissions: { ...p, clipboard: false, files: false } }), permissions);
  await menu.waitFor({ state: "detached" });

  assert.equal(await page.evaluate(() => !!window.clipboardUsed), false, "the system clipboard was not used");
  assert.deepEqual(errors, []);
  console.log("transfer UI: ok");
} finally {
  await browser.close();
}
