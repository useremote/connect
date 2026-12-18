// Build the dashboard first. This test uses headless Chromium and a simulated Remote Host.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { WebSocket } from "ws";

const dir = mkdtempSync(join(tmpdir(), "remote-support-ui-"));
const origin = "http://localhost:52838";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(dir, "auth.json") });
const { createApp } = await import("../server/app.ts");
const { createSession, load, update } = await import("../server/store.ts");
update(d => { d.owner = { id: "journal", name: "Jordan", username: "jordan" }; });
const owner = createSession(load().revision);
const server = createApp().listen(52838, "127.0.0.1");
const ws = origin.replace("http:", "ws:");
const receive = socket => once(socket, "message", { signal: AbortSignal.timeout(5000) })
  .then(([bytes]) => JSON.parse(bytes.toString()));
let browser, host, enroll;

try {
  await once(server, "listening");
  browser = await chromium.launch({ headless: true, executablePath: process.env.REMOTE_CHROMIUM });
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, reducedMotion: "reduce" });
  const setup = origin + "/test-cookie";
  await context.route(setup, route => route.fulfill({ body: "", headers: {
    "Set-Cookie": `__Host-remote_session=${owner}; Path=/; Secure; HttpOnly; SameSite=Strict`,
  } }));
  await context.route("**/api/update", route => route.fulfill({ json: { current: "0.1.0", releases: [] } }));
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  page.on("pageerror", error => console.error(error));
  await page.goto(setup);
  await context.unroute(setup);
  await page.goto(origin + "/devices");
  const help = page.getByRole("button", { name: "Help someone" });
  await help.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Help someone" });
  await dialog.waitFor();
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  await help.click();
  await dialog.getByRole("button", { name: "Create invitation" }).click();
  await dialog.getByText("Waiting for them", { exact: true }).waitFor();
  const link = await dialog.getByRole("textbox", { name: "Support link" }).inputValue();
  const code = await dialog.getByRole("textbox", { name: "Support code" }).inputValue();
  assert.match(code, /\/\w{5}-\w{5}$/);
  assert.equal(await dialog.getByRole("button", { name: /^Copy (code|link)$/ }).count(), 2);

  const friend = await browser.newContext({ viewport: { width: 360, height: 740 }, isMobile: true, hasTouch: true, reducedMotion: "reduce" });
  const publicPage = await friend.newPage();
  publicPage.setDefaultTimeout(8000);
  const violations = [];
  await publicPage.addInitScript(() => {
    window.remoteCspViolations = [];
    document.addEventListener("securitypolicyviolation", event => window.remoteCspViolations.push(event.violatedDirective));
  });
  publicPage.on("pageerror", error => violations.push(error.message));
  const response = await publicPage.goto(link);
  assert.match(response.headers()["content-security-policy"], /script-src 'self'; style-src 'self'/);
  await publicPage.getByRole("heading", { name: "Get help with Remote" }).waitFor();
  await publicPage.getByText("Jordan invited you to a temporary support session.").waitFor();
  assert.equal(await publicPage.getByRole("listitem").count(), 3);
  const openHost = publicPage.getByRole("link", { name: "Open in Remote Host" });
  const deepLink = new URL(await openHost.getAttribute("href"));
  assert.equal(deepLink.host, "help");
  assert.equal(deepLink.searchParams.get("c"), link.split("/").at(-1));
  assert.equal(await publicPage.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  assert.deepEqual(await publicPage.evaluate(() => window.remoteCspViolations), []);
  assert.deepEqual(violations, []);

  // The browser never activates the native link. Simulate the host's redemption and approval.
  enroll = new WebSocket(ws + "/api/enroll");
  await once(enroll, "open");
  const reply = receive(enroll);
  enroll.send(JSON.stringify({ op: "enroll", support: true, code: deepLink.searchParams.get("c") }));
  const credential = await reply;
  const headers = { "x-remote-device": credential.deviceId, authorization: "Bearer " + credential.credential };
  host = new WebSocket(ws + "/api/host", { headers });
  assert.equal((await receive(host)).op, "paired");
  host.send(JSON.stringify({ op: "health", enabled: true, uptime: 1, monitors: [] }));
  await dialog.getByText("Ready to connect", { exact: true }).waitFor();
  await page.setViewportSize({ width: 390, height: 740 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  const ask = receive(host);
  await dialog.getByRole("button", { name: "Connect", exact: true }).click();
  assert.equal((await ask).op, "support-request");
  await page.getByText("The person receiving help needs to approve this connection in Remote Host.").waitFor();

  await publicPage.reload();
  await publicPage.getByText("This invitation has expired or has already been used.").waitFor();
  console.log("Headless support dialog and public help page passed");
} finally {
  host?.terminate();
  enroll?.terminate();
  await browser?.close();
  const closed = once(server, "close");
  server.close();
  server.closeAllConnections();
  await closed;
  rmSync(dir, { recursive: true, force: true });
}
