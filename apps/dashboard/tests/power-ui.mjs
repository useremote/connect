// Build both UIs first. The dashboard uses a loopback mock host and the desktop uses mocked Tauri IPC.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { WebSocket } from "ws";

const temp = mkdtempSync(join(tmpdir(), "remote-power-ui-"));
const port = Number(process.env.REMOTE_TEST_POWER_UI_PORT ?? 52821);
const origin = `http://localhost:${port}`;
process.env.REMOTE_ORIGIN = origin;
process.env.REMOTE_AUTH_FILE = join(temp, "auth.json");
const { createApp } = await import("../server/app.ts");
const { createSession, hashToken, load, memberSession, update } = await import("../server/store.ts");
const id = "b".repeat(32);
const name = "Lab desktop";
const credential = randomBytes(32).toString("base64url");
update(d => {
  d.owner = { id: "owner", name: "Owner", username: "owner" };
  d.devices.push({ id, name, type: "desktop", credentialHash: hashToken(credential), settings: {} });
  d.members = [{ id: "member", username: "member", name: "Member", createdAt: new Date().toISOString() }];
  d.grants.push({ id: "member", deviceId: id, userId: "member", access: "full", accepted: true, expiresAt: null, inviteUntil: 0 });
});
const ownerToken = createSession(load().revision);
const memberToken = memberSession("member");
const server = createApp().listen(port, "127.0.0.1");
const requests = [];
let browser, host;

async function pageFor(width, token) {
  const page = await browser.newPage({ viewport: { width, height: 800 }, hasTouch: width < 640, reducedMotion: "reduce" });
  page.setDefaultTimeout(6500);
  if (token) {
    await page.route(`${origin}/test-cookie`, route => route.fulfill({ body: "", headers: {
      "Set-Cookie": `__Host-remote_session=${token}; Path=/; Secure; HttpOnly; SameSite=Strict`,
    } }));
    await page.goto(`${origin}/test-cookie`);
  }
  await page.route("**/api/update**", route => route.fulfill({ json: { current: "0.1.0", releases: [] } }));
  return page;
}

async function capture(page, name) {
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  if (process.env.REMOTE_EVIDENCE) await page.screenshot({ path: join(process.env.REMOTE_EVIDENCE, name + ".png"), animations: "disabled" });
}

async function dashboard() {
  const page = await pageFor(1280, ownerToken);
  await page.goto(origin + "/devices");
  const more = page.getByRole("button", { name: `More actions for ${name}` });
  const restart = page.getByRole("menuitem", { name: "Restart", exact: true });
  const wake = page.getByRole("menuitem", { name: "Wake", exact: true });
  const dialog = page.getByRole("alertdialog", { name: `Restart ${name}?` });
  const confirm = dialog.getByRole("button", { name: "Restart", exact: true });
  await more.focus();
  await page.keyboard.press("ArrowDown");
  await page.waitForFunction(() => [...document.querySelectorAll('[role="menuitem"]')].some(el => el.textContent === "Restart" && el.getAttribute("aria-disabled") !== "true"));
  assert.equal(await wake.isDisabled(), true);
  const reason = await wake.evaluate(el => document.getElementById(el.getAttribute("aria-describedby"))?.textContent);
  // Wake-on-LAN (server/wake.ts) is offered for offline computers only. This one is online, so the item says why.
  assert.equal(reason, `${name} is already on.`);
  await capture(page, "dashboard-power-menu");
  for (let step = 0; step < 5 && !(await restart.evaluate(el => el === document.activeElement)); step++) await page.keyboard.press("ArrowDown");
  assert.ok(await restart.evaluate(el => el === document.activeElement), "Arrow keys reach the enabled action");
  await page.keyboard.press("Enter");
  await dialog.waitFor();
  assert.equal(requests.length, 0, "opening confirmation never sends a power command");
  await capture(page, "dashboard-power-dialog");
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  assert.equal(requests.length, 0);
  assert.ok(await more.evaluate(el => el === document.activeElement), "Escape restores focus to the More actions button");
  await more.click();
  await restart.click();
  await confirm.click();
  await page.getByText(`${name} accepted the restart request`, { exact: true }).waitFor();
  assert.deepEqual(requests.map(request => request.action), ["restart"]);
  await page.close();

  const mobile = await pageFor(390, ownerToken);
  await mobile.goto(`${origin}/devices/${id}`);
  await mobile.getByRole("button", { name: `More actions for ${name}` }).tap();
  assert.equal(await mobile.getByRole("menuitem", { name: "Wake", exact: true }).isDisabled(), true);
  await mobile.getByRole("menuitem", { name: "Restart", exact: true }).tap();
  const mobileDialog = mobile.getByRole("alertdialog", { name: `Restart ${name}?` });
  await mobileDialog.waitFor();
  await capture(mobile, "dashboard-power-mobile");
  await mobileDialog.getByRole("button", { name: "Cancel" }).tap();
  await mobileDialog.waitFor({ state: "hidden" });
  assert.equal(requests.length, 1);
  await mobile.close();

  const member = await pageFor(1280, memberToken);
  await member.goto(origin + "/devices");
  await member.getByText(name, { exact: true }).waitFor();
  assert.equal(await member.getByRole("button", { name: `More actions for ${name}` }).count(), 0);
  await member.close();
}

async function desktop(running, width, height = 800) {
  const page = await pageFor(width);
  await page.setViewportSize({ width, height });
  const dist = fileURLToPath(new URL("../../desktop/ui/dist/", import.meta.url));
  await page.route("**/mock-desktop-power", route => route.fulfill({ path: join(dist, "index.html") }));
  await page.route(/\/assets\/(app\.js|app\.css|inter\.woff2)$/, route => route.fulfill({ path: join(dist, "assets", new URL(route.request().url()).pathname.split("/").at(-1)) }));
  await page.addInitScript(({ running, name }) => {
    const status = {
      device: { name, type: "desktop", synced: true }, systemName: name,
      running, connected: running, paired: true, setupComplete: true, streaming: false, uptime: 0, appUptime: 0, startup: false,
      startupMinimized: false, locked: false, held: false, dashboard: location.origin, dashboardFixed: false,
      settings: { autoEngine: false, keepInTray: true, notifyViewers: true, shareHealth: false, allow: {} },
      settingsProblem: null, powerSettings: { editable: true, allowed: [], supported: ["restart", "shutdown"] },
    };
    window.powerChanges = [];
    window.transferReads = 0;
    window.updateChecks = 0;
    const callbacks = new Map();
    let settingsRequested = false;
    let showSettings;
    window.requestSettings = () => {
      settingsRequested = true;
      showSettings?.();
    };
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" } },
      transformCallback: callback => {
        const id = callbacks.size + 1;
        callbacks.set(id, callback);
        return id;
      },
      invoke: async (command, args) => {
        if (command === "set_settings_tab_active") {
          window.settingsTabActive = args.active;
          return;
        }
        if (command === "take_settings_request") {
          const requested = settingsRequested;
          settingsRequested = false;
          return requested;
        }
        if (command === "status") return structuredClone(status);
        if (command === "vdd_status") return "not_installed";
        if (command === "virtual_display_status") return { supported: true, state: "missing" };
        if (command === "set_power_permission") {
          window.powerChanges.push(args);
          status.powerSettings.allowed = args.enabled ? [args.action] : [];
          return structuredClone(status);
        }
        if (command === "plugin:app|version") return "0.1.0";
        if (command === "check_update") {
          window.updateChecks += 1;
          return { current: "0.1.0", releases: [] };
        }
        if (command === "transfer_status") {
          window.transferReads += 1;
          return { policy: {}, effective: {}, inbox: "", active: null, recent: [] };
        }
        if (command === "plugin:window|is_maximized") return false;
        if (command === "plugin:event|listen") {
          if (args.event === "show-settings") showSettings = callbacks.get(args.handler);
          return args.handler;
        }
        throw Error(`Unexpected desktop command ${command}`);
      },
    };
  }, { running, name });
  await page.goto(origin + "/mock-desktop-power");
  const gear = page.getByRole("button", { name: "Settings", exact: true });
  const heading = page.getByRole("heading", { name: "Settings", exact: true });
  const breadcrumb = page.getByRole("navigation", { name: "breadcrumb" });
  const back = breadcrumb.getByRole("button", { name: "Remote Host" });
  await gear.waitFor();
  assert.equal(await page.getByRole("tablist").count(), 0);
  await page.waitForFunction(() => window.updateChecks > 0);
  assert.equal(await page.getByRole("button", { name: "Edit device" }).isDisabled(), running);
  assert.deepEqual(await page.locator("main section h2").allTextContents(), ["Pairing", "Access", "Updates"]);
  assert.equal(await page.evaluate(() => window.transferReads), 0);
  assert.equal(await page.evaluate(() => [
    new MouseEvent("contextmenu"), new WheelEvent("wheel", { ctrlKey: true }), new Event("drop"),
    ...["F5", "r", "p", "f", "+", "-"].map(key => new KeyboardEvent("keydown", { key, ctrlKey: true })),
  ].every(e => !window.dispatchEvent(new e.constructor(e.type, { key: e.key, ctrlKey: e.ctrlKey, cancelable: true })))), true);
  if (height === 420) await capture(page, "remote-host-home-560x420");

  await gear.focus();
  await page.keyboard.press("Enter");
  await heading.waitFor();
  await page.waitForFunction(() => window.transferReads > 0);
  assert.equal(await heading.evaluate(el => el === document.activeElement), true);
  assert.equal(await page.evaluate(() => window.settingsTabActive), true);
  assert.equal(await breadcrumb.locator('[aria-current="page"]:visible').textContent(), "Settings");
  assert.equal(await gear.count(), 0);
  if (height === 420) await capture(page, "remote-host-settings-560x420");

  await page.keyboard.press("Escape");
  await gear.waitFor();
  assert.equal(await gear.evaluate(el => el === document.activeElement), true);
  assert.equal(await page.evaluate(() => window.settingsTabActive), false);
  // This is the event emitted by both native Settings entry points.
  await page.evaluate(() => window.requestSettings());
  await heading.waitFor();
  assert.equal(await heading.evaluate(el => el === document.activeElement), true);
  await page.waitForFunction(() => window.transferReads === 2);
  const restart = page.getByRole("switch", { name: "Allow restart" });
  // Settings is one page: nothing waits behind Advanced.
  assert.equal(await page.getByRole("button", { name: "Advanced" }).count(), 0);
  await page.getByText("Remote power", { exact: true }).waitFor();
  await restart.scrollIntoViewIfNeeded();
  assert.equal(await restart.isChecked(), false, "saved opt-out");
  assert.equal(await page.getByRole("switch", { name: "Allow sleep" }).isDisabled(), true);
  if (running) {
    assert.equal(await restart.isDisabled(), true);
    await page.getByText(/Click Stop/).first().waitFor();
  } else {
    await page.getByRole("button", { name: "Reset Access section to defaults" }).click();
    const reset = page.getByRole("dialog", { name: "Reset access settings?" });
    await reset.waitFor();
    await page.keyboard.press("Escape");
    await reset.waitFor({ state: "hidden" });
    assert.equal(await heading.isVisible(), true);
    assert.equal(await page.evaluate(() => window.settingsTabActive), true);
    await restart.focus();
    await page.keyboard.press("Space");
    await page.getByText("Unsaved changes", { exact: true }).waitFor();
    await back.tap();
    await gear.waitFor();
    assert.equal(await gear.evaluate(el => el === document.activeElement), true);
    await gear.tap();
    await page.getByText("Unsaved changes", { exact: true }).waitFor();
    assert.equal(await restart.isChecked(), true, "draft survives returning to Home");
    assert.equal(await page.evaluate(() => window.powerChanges.length), 0);
    await page.getByRole("button", { name: "Save changes", exact: true }).click();
    await page.waitForFunction(() => window.powerChanges.length === 1);
    assert.deepEqual(await page.evaluate(() => window.powerChanges), [{ action: "restart", enabled: true }]);
    await page.getByRole("switch", { name: "Allow restart", checked: true }).waitFor();
    assert.equal(await restart.isChecked(), true);
  }
  await capture(page, `desktop-power-${running ? "running" : "opted-in"}`);
  // Settings has one driver row: its status and Install or Delete.
  const install = page.getByRole("button", { name: "Install", exact: true });
  await install.scrollIntoViewIfNeeded();
  await page.getByText("Not installed", { exact: true }).waitFor();
  assert.equal(await install.isDisabled(), running);
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await capture(page, "driver-missing-" + width);
  await page.close();
}

try {
  await once(server, "listening");
  host = new WebSocket(origin.replace("http:", "ws:") + "/api/host", {
    headers: { authorization: `Bearer ${credential}`, "x-remote-device": id },
  });
  host.on("message", data => {
    const message = JSON.parse(data);
    if (message.op !== "power") return;
    requests.push(message);
    host.send(JSON.stringify({ op: "power-result", id: message.id, result: "accepted" }));
  });
  await once(host, "message", { signal: AbortSignal.timeout(5000) });
  host.send(JSON.stringify({ op: "health", enabled: false, uptime: 1, monitors: [], power: ["restart"] }));
  browser = await chromium.launch({ headless: true, executablePath: process.env.REMOTE_CHROMIUM });
  await dashboard();
  await desktop(true, 960);
  await desktop(false, 560, 420);
  console.log("Power UI verified with mock host and mock desktop IPC.");
} finally {
  await browser?.close();
  host?.terminate();
  await new Promise(resolve => server.close(resolve));
  rmSync(temp, { recursive: true, force: true });
}
