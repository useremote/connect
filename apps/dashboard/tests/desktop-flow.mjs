// Local Windows integration test. Run `npm run host`, `cargo build` in apps/desktop and
// `npm run build` first, so target/debug holds remote-host.exe with remote-engine.exe beside it.
// The host gets no key or engine path from the environment: it uses the Dashboard dialog and the
// generated key, as a person would. The browser decodes the real desktop, no video is recorded.
import nodemailer from "nodemailer";
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";

const temp = mkdtempSync(join(tmpdir(), "remote-loopback-"));
const binary = fileURLToPath(new URL("../../desktop/target/debug/remote-host.exe", import.meta.url));
async function freePort() {
  const listener = createServer().listen(0, "127.0.0.1");
  await once(listener, "listening");
  const port = listener.address().port;
  listener.close();
  return port;
}
const origin = "http://localhost:" + await freePort();
const debug = await freePort();
Object.assign(process.env, {
  REMOTE_ORIGIN: origin, REMOTE_TEST_DIR: temp, REMOTE_AUTH_FILE: join(temp, "auth.json"),
  REMOTE_HOST: "127.0.0.1", REMOTE_PORT: new URL(origin).port,
});
delete process.env.REMOTE_HOST_KEY;
delete process.env.REMOTE_ENGINE;
assert.ok(existsSync(binary.replace("remote-host.exe", "remote-engine.exe")), "Run npm run host first");
process.env.REMOTE_SMTP_URL = "smtp://localhost";
process.env.REMOTE_MAIL_FROM = "remote@example.test";
let mail = "";
nodemailer.createTransport = () => ({ async sendMail(message) { mail = message.text; } });
const { startServer } = await import("../server/app.ts");
const server = await startServer();
const host = spawn(binary, [], {
  windowsHide: true, stdio: ["ignore", "ignore", "inherit"],
  env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: join(temp, "wv"),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=" + debug + " --remote-debugging-address=127.0.0.1" },
});
let browser, webview, app, page;
const button = (p, name) => p.getByRole("button", { name, exact: true }).first();
try {
  for (let i = 0; i < 80; i++) {
    if (host.exitCode != null) throw Error("Host exited " + host.exitCode);
    try {
      const tabs = await (await fetch("http://127.0.0.1:" + debug + "/json/list")).json();
      if (tabs.some(t => t.type === "page" && t.url.includes("tauri.localhost"))) break;
    } catch {}
    await delay(200);
  }
  webview = await chromium.connectOverCDP("http://127.0.0.1:" + debug);
  app = webview.contexts()[0].pages().find(p => p.url().includes("tauri.localhost"));
  assert.ok(app, "Tauri webview not found");
  app.setDefaultTimeout(8000);
  browser = await chromium.launch({ headless: true, executablePath: process.env.REMOTE_CHROMIUM });
  page = await browser.newPage({ viewport: { width: 1280, height: 800 }, reducedMotion: "reduce" });
  page.setDefaultTimeout(8000);
  page.on("pageerror", e => console.error(e.name, e.message.slice(0, 180)));
  await page.route("**/api/update", route => route.fulfill({ json: { current: "0.1.0", releases: [] } }));
  await page.goto(origin);
  const status = await page.evaluate(async () => (await fetch("/api/auth/setup/password", {
    method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ email: "owner@example.test", name: "Owner", password: crypto.randomUUID() })
  })).status);
  assert.equal(status, 200);
  await page.goto(origin + "/devices");
  await button(page, "Add device").click();
  const keyField = page.getByLabel("Host key", { exact: true });
  await page.waitForFunction(() => document.querySelector("input[type=password]")?.value);
  const connection = { address: await page.getByLabel("Dashboard address", { exact: true }).inputValue(), key: await keyField.inputValue() };
  assert.equal(connection.address, origin);
  assert.ok(connection.key.length >= 32);
  await page.keyboard.press("Escape");
  await button(app, "Start").click();
  await app.getByLabel("Dashboard address", { exact: false }).fill(connection.address);
  await app.getByLabel("Host key", { exact: false }).fill("wrong-key-" + "x".repeat(32));
  await button(app, "Save").click();
  await app.getByText("The dashboard refused the host key", { exact: false }).waitFor();
  await button(app, "Close").click();
  await button(app, "Change").click();
  await app.getByLabel("Host key", { exact: false }).fill(connection.key);
  await button(app, "Save").click();
  await button(app, "Start").click();
  await button(app, "Pair").waitFor();
  console.log("Desktop connected through the Dashboard dialog");
  for (let i = 1; i <= 3; i++) {
    const name = "Test computer " + i;
    await button(app, "Pair").click();
    const code = await app.getByText(/^\d{3}-\d{3}$/).innerText();
    await button(page, "Add device").click();
    await page.getByLabel("Device name", { exact: false }).first().fill(name);
    await page.getByLabel("Pairing code", { exact: false }).first().fill(code);
    await button(page, "Pair device").click();
    await button(page, "Connect to " + name).waitFor();
    await app.getByText("Paired", { exact: true }).first().waitFor();
    const device = await page.evaluate(async () => (await (await fetch("/api/dashboard")).json()).devices[0]);
    console.log(i, "paired");
    await button(page, "Connect to " + name).click();
    const canvas = page.locator("canvas");
    await canvas.waitFor({ timeout: 24000 });
    const dims = await canvas.evaluate(c => [c.width, c.height]);
    assert.ok(dims[0] >= 320 && dims[1] >= 240);
    console.log(i, "decoded", await canvas.getAttribute("data-decoded-size"));
    await button(page, "Session settings").click();
    await page.getByText("Video", { exact: true }).first().waitFor();
    if (i === 1 && process.env.REMOTE_EVIDENCE) {
      await page.waitForTimeout(300);
      await page.screenshot({ path: join(process.env.REMOTE_EVIDENCE, "session.png"), style: "canvas { visibility: hidden !important; }" });
    }
    await page.keyboard.press("Escape");
    await button(page, "Stop").click();
    await page.waitForURL("**/devices/" + device.id);
    const access = ["view", "user", "full"][i-1];
    const email = access + "@example.test";
    const invite = await page.evaluate(async ({ email, access, deviceId }) => {
      const res = await fetch("/api/invitations", { method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ email, access, deviceId, delivery: "copy" }) });
      return (await res.json()).url;
    }, { email, access, deviceId: device.id });
    const member = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    member.setDefaultTimeout(8000);
    await member.goto(invite);
    assert.equal(new URL(member.url()).hash, "");
    await member.getByLabel("Invited email address").fill(email);
    await button(member, "Send sign-in code").click();
    await member.getByLabel("Email code").fill(mail.match(/\d{8}/)[0]);
    await button(member, "Sign in").click();
    await button(member, "Accept invitation").click();
    await button(member, "Connect to " + name).click();
    await member.locator("canvas").waitFor({ timeout: 24000 });
    assert.equal(await button(member, "Send keys").isVisible(), access === "full");
    await page.goto(origin + "/users");
    await button(page, "Revoke").click();
    await page.getByRole("dialog").getByRole("button", { name: /Revoke/ }).click();
    await member.locator("canvas").waitFor({ state: "detached" });
    assert.equal(await member.evaluate(async () => (await fetch("/api/dashboard")).status), 401);
    console.log(i, access, "signed in, accepted, decoded, revoked live");
    await member.close();
    await page.goto(origin + "/devices");
    await button(page, "More actions for " + name).click();
    await page.getByRole("menuitem", { name: "Remove device" }).click();
    await button(page, "Remove device").click();
    await button(page, "Connect to " + name).waitFor({ state: "detached" });
    await app.getByText("Not paired", { exact: true }).first().waitFor();
    const denied = await page.evaluate(id => new Promise(resolve => {
      const ws = new WebSocket("/api/stream/" + id);
      ws.onopen = () => { ws.close(); resolve(false); };
      ws.onerror = () => resolve(true);
    }), device.id);
    assert.equal(denied, true);
    console.log(i, "removed, reconnect denied");
  }
} catch (error) {
  if (page) console.error("Dashboard stopped at", new URL(page.url()).pathname);
  throw error;
} finally {
  await browser?.close();
  await webview?.close();
  host.kill();
  for (let i = 0; i < 50 && host.exitCode == null; i++) await delay(100);
  server.close();
  rmSync(temp, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
