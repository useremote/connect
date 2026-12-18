// Build the dashboard first. The browser and simulated hosts never launch Remote Host.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { WebSocket } from "ws";

const temp = mkdtempSync(join(tmpdir(), "remote-devices-ui-"));
const origin = "http://localhost:52839";
Object.assign(process.env, { REMOTE_ORIGIN: origin, REMOTE_AUTH_FILE: join(temp, "auth.json") });
const { createApp } = await import("../server/app.ts");
const { setServerPin } = await import("../server/pairing-pin.ts");
const { createSession, load, update } = await import("../server/store.ts");
update(d => { d.owner = { id: "journal", name: "Jordan", username: "jordan" }; });
const token = createSession(load().revision);
const server = createApp().listen(52839, "127.0.0.1");
const receive = socket => once(socket, "message", { signal: AbortSignal.timeout(5000) })
  .then(([bytes]) => JSON.parse(bytes.toString()));
let browser, host, enroll;

try {
  await once(server, "listening");
  browser = await chromium.launch({ headless: true, executablePath: process.env.REMOTE_CHROMIUM });
  for (const [width, height] of [[1280, 800], [390, 844]]) {
    const page = await browser.newPage({ viewport: { width, height }, hasTouch: width === 390, reducedMotion: "reduce" });
    page.setDefaultTimeout(8000);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.route("**/test-cookie", route => route.fulfill({ body: "", headers: {
      "Set-Cookie": `__Host-remote_session=${token}; Path=/; Secure; HttpOnly; SameSite=Strict`,
    } }));
    await page.route("**/api/update", route => route.fulfill({ json: { current: "0.1.0", releases: [] } }));
    const capture = async name => {
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      if (process.env.REMOTE_EVIDENCE) await page.screenshot({
        path: join(process.env.REMOTE_EVIDENCE, `${name}-${width}.png`), animations: "disabled",
      });
    };
    await page.goto(origin + "/test-cookie");
    await page.goto(origin + "/devices");
    const add = page.getByRole("button", { name: "Add your first computer" });
    await add.waitFor();
    assert.equal(await page.getByRole("button", { name: "Add device", exact: true }).count(), 0);
    assert.equal(await page.getByRole("button", { name: "Help someone" }).count(), 1);
    await capture("first-computer");

    await page.route("**/api/devices/codes", route => route.fulfill({
      status: 503, json: { error: "Couldn't get a code." },
    }), { times: 1 });
    await add.focus();
    await page.keyboard.press("Enter");
    const dialog = page.getByRole("dialog", { name: "Add device" });
    const code = dialog.getByTestId("setup-code");
    await dialog.getByRole("alert").getByText("Couldn't get a code.").waitFor();
    await capture("code-failure");
    setServerPin("A".repeat(43));
    await dialog.getByRole("button", { name: "Get a new code" }).click();
    await dialog.getByRole("button", { name: "Open in Remote Host" }).waitFor();
    await dialog.getByTestId("setup-fingerprint").waitFor();
    assert.equal(await code.isVisible(), false);
    await capture("open-in-remote-host");
    await dialog.getByText("Enter a code instead", { exact: true }).click();
    await code.waitFor();
    await page.keyboard.press("Escape");
    setServerPin(null);
    await dialog.waitFor({ state: "hidden" });
    await page.waitForFunction(() => document.activeElement?.id === "add-computer");
    await page.keyboard.press("Enter");
    await code.waitFor();
    // Issue a second code outside the dialog so its first code is no longer valid.
    const second = await page.evaluate(() => fetch("/api/devices/codes", { method: "POST" }).then(r => r.json()));
    await dialog.getByText("Code expired or replaced", { exact: true }).waitFor();
    await dialog.getByRole("link", { name: "Troubleshoot" }).waitFor();
    await capture("code-expired");
    const renewal = page.waitForResponse(r => r.url().endsWith("/api/devices/codes") && r.request().method() === "POST");
    await dialog.getByRole("button", { name: "Get a new code" }).click();
    const issued = await (await renewal).json();
    await code.waitFor();
    assert.notEqual(issued.id, second.id);
    await page.evaluate(id => fetch("/api/devices/codes/" + id, { method: "DELETE" }), second.id);
    await capture("waiting-for-host");

    const name = "Office workstation";
    enroll = new WebSocket(origin.replace("http:", "ws:") + "/api/enroll");
    await once(enroll, "open");
    const redemption = receive(enroll);
    enroll.send(JSON.stringify({ op: "enroll", code: issued.code.split("/").at(-1), name }));
    const paired = await redemption;
    assert.equal(paired.op, "enrolled");
    await dialog.getByText("Computer added", { exact: true }).waitFor();
    await capture("computer-added");
    host = new WebSocket(origin.replace("http:", "ws:") + "/api/host", { headers: {
      "x-remote-device": paired.deviceId, authorization: "Bearer " + paired.credential,
    } });
    assert.equal((await receive(host)).op, "paired");
    host.send(JSON.stringify({ op: "health", enabled: true, uptime: 1, monitors: [], level: "control", localAllow: { input: true, elevated: false } }));
    await dialog.getByRole("button", { name: "Connect (View only)" }).waitFor();
    await capture("computer-online");
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
    const choose = page.getByRole("button", { name: "Choose access for " + name });
    if (width === 390) await choose.tap();
    else {
      await choose.focus();
      await page.keyboard.press("ArrowDown");
    }
    const administrative = page.getByRole("menuitem", { name: "Administrative" });
    await administrative.waitFor();
    assert.equal(await administrative.isDisabled(), true);
    await page.getByText(/This computer allows Control at most/).waitFor();
    await capture("host-mode-menu");
    await page.keyboard.press("Escape");

    await page.goto(origin + "/devices/" + paired.deviceId);
    const breadcrumbs = page.getByRole("navigation", { name: /breadcrumb/i });
    await breadcrumbs.getByRole("link", { name: "Computers" }).waitFor();
    await capture("computer-overview");
    await breadcrumbs.getByRole("link", { name: "Computers" }).click();
    await page.waitForURL(origin + "/devices");
    await page.goto(origin + "/devices/" + paired.deviceId + "/settings");
    await breadcrumbs.getByRole("link", { name }).waitFor();
    await breadcrumbs.getByRole("link", { name: "Settings" }).waitFor();
    await page.getByRole("button", { name: "Edit device" }).click();
    const editor = page.getByRole("dialog", { name: "Edit device" });
    await editor.getByRole("textbox", { name: /Name/ }).fill("Office computer");
    await editor.getByRole("button", { name: "Save", exact: true }).click();
    await page.getByRole("heading", { name: "Office computer" }).waitFor();
    await capture("computer-settings");
    const otherId = "b".repeat(32);
    update(d => {
      d.devices.push({ id: otherId, type: "desktop", name: "Other computer", settings: {} });
      d.members ??= [];
      if (!d.members.some(member => member.id === "member"))
        d.members.push({ id: "member", username: "member", name: "Test Member", createdAt: new Date().toISOString() });
      d.grants.push({ id: "existing", deviceId: otherId, userId: "member", access: "view", accepted: true, expiresAt: null, inviteUntil: 0 });
    });
    await page.reload();
    await page.getByRole("button", { name: "Share this computer" }).click();
    const share = page.getByRole("dialog", { name: "Share Office computer" });
    await share.getByRole("combobox", { name: "Person" }).click();
    await page.getByRole("option", { name: "Test Member" }).click();
    await share.getByRole("button", { name: "Share computer", exact: true }).click();
    await share.waitFor({ state: "hidden" });
    const granted = load().grants.filter(grant => grant.userId === "member");
    assert.deepEqual(new Set(granted.map(grant => grant.deviceId)), new Set([otherId, paired.deviceId]));
    assert.ok(granted.every(grant => grant.access === "view"));
    await page.getByRole("button", { name: "Share this computer" }).click();
    await share.getByRole("button", { name: "Invite someone" }).click();
    const invite = page.getByRole("dialog", { name: "Invite someone" });
    await invite.getByRole("button", { name: /Computers.*Office computer/ }).waitFor();
    await capture("share-invitation");
    await page.keyboard.press("Escape");
    const disconnected = once(host, "close");
    host.terminate();
    await disconnected;
    await page.goto(origin + "/connect/" + paired.deviceId + "?access=view");
    await page.getByRole("heading", { name: "Couldn't connect to Office computer" }).waitFor();
    await page.getByRole("link", { name: "Troubleshoot" }).waitFor();
    await capture("connect-offline");
    await page.goto(origin + "/devices/" + paired.deviceId + "/settings");
    await page.getByRole("button", { name: "Remove computer" }).click();
    const remove = page.getByRole("dialog", { name: "Remove Office computer?" });
    await remove.getByRole("button", { name: "Remove computer" }).click();
    await page.waitForURL(origin + "/devices");
    const removedOther = await page.evaluate(id => fetch("/api/devices/" + id, { method: "DELETE" }).then(r => r.status), otherId);
    assert.equal(removedOther, 204);
    await page.reload();
    await page.getByRole("button", { name: "Add your first computer" }).waitFor();
    assert.deepEqual(errors, []);
    host.terminate();
    await page.context().close();
  }
  console.log("Headless device onboarding, pairing progress, access limits, settings and sharing passed");
} finally {
  await browser?.close();
  host?.terminate();
  enroll?.terminate();
  await new Promise(resolve => server.close(resolve));
  rmSync(temp, { recursive: true, force: true });
}
