// Local dashboard checks with a temporary, offline device. No external mail.
import { chromium } from "playwright-core";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";
import { WebSocket } from "ws";

const temp = mkdtempSync(join(tmpdir(), "remote-ui-"));
process.env.REMOTE_AUTH_FILE = join(temp, "auth.json");
process.env.REMOTE_ORIGIN = "http://localhost:52791";
const { createApp } = await import("../server/app.ts");
const { update, load } = await import("../server/store.ts");
const server = createApp().listen(52791, "127.0.0.1");
await once(server, "listening");
const browser = await chromium.launch({ executablePath: process.env.REMOTE_CHROMIUM });
const page = await browser.newPage({ reducedMotion: "reduce", hasTouch: true });
page.setDefaultTimeout(4500);
const origin = process.env.REMOTE_ORIGIN;
const button = name => page.getByRole("button", { name, exact: true }).first();
const errors = [];
page.on("pageerror", e => errors.push(e.message));
// Console errors and update requests, collected only while the page plays a member.
let asMember = false;
const memberConsole = [], memberUpdateCalls = [];
page.on("console", m => { if (asMember && m.type() === "error") memberConsole.push(m.text()); });
page.on("request", r => { if (asMember && /^\/api\/update(\/|$)/.test(new URL(r.url()).pathname)) memberUpdateCalls.push(r.method() + " " + r.url()); });
const shot = async name => {
  await page.waitForTimeout(300);
  if (process.env.REMOTE_EVIDENCE) await page.screenshot({ path: join(process.env.REMOTE_EVIDENCE, name + ".png") });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
};
try {
  await page.route("**/api/update", route => route.fulfill({ json: { current: "0.1.0", releases: [] } }));
  await page.goto(origin);
  const password = crypto.randomUUID();
  await page.evaluate(async password => fetch("/api/auth/setup/password", {
    method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ email: "owner@example.test", name: "Owner", password })
  }).then(r => r.status), password);
  update(d => d.devices.push({ id: "a".repeat(32), fingerprint: "local", type: "desktop", name: "Test desktop", settings: {} }));
  await page.goto(origin + "/devices");
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 800 });
    await button("Add device").click();
    const add = page.getByRole("dialog");
    assert.equal(await add.locator("input:not([readonly])").count(), 1, "the pairing code is the only field");
    await add.getByLabel("Pairing code", { exact: false }).fill("abcde fghjk");
    assert.equal(await add.getByLabel("Pairing code", { exact: false }).inputValue(), "ABCDE FGHJK");
    for (const gone of ["Dashboard address", "Host key"]) assert.equal(await add.getByText(gone).count(), 0, gone);
    await shot("add-device-" + width);
    const download = page.waitForEvent("download");
    await button("Download setup").click();
    const file = await download;
    assert.equal(file.suggestedFilename(), "dashboard.remote-setup");
    assert.equal((await import("node:fs")).readFileSync(await file.path(), "utf8"), "remote-setup:" + origin);
    await add.getByRole("button", { name: "Continue" }).click();
    await add.getByRole("alert").getByText("Invalid or expired pairing code.").waitFor();
    await page.keyboard.press("Escape");
  }
  // A real code first shows where the waiting computer connected from, with a warning. A sign-in more than a few
  // minutes old is confirmed in "Confirm it's you", then pairing goes ahead.
  const enrolling = new WebSocket(origin.replace("http:", "ws:") + "/api/enroll");
  await once(enrolling, "open");
  const codeReply = once(enrolling, "message");
  enrolling.send(JSON.stringify({ op: "enroll", name: "Support laptop", type: "laptop" }));
  const { code } = JSON.parse((await codeReply)[0].toString());
  await page.setViewportSize({ width: 1280, height: 800 });
  await button("Add device").click();
  const pairing = page.getByRole("dialog");
  await pairing.getByLabel("Pairing code", { exact: false }).fill(code);
  await pairing.getByRole("button", { name: "Continue" }).click();
  await pairing.getByTestId("pairing-ip").getByText("127.0.0.1").waitFor();
  await pairing.getByText("Only pair a code from your own computer").waitFor();
  await pairing.getByText("Support laptop").waitFor();
  await shot("add-device-preview");
  update(d => { for (const s of Object.values(d.sessions)) delete s.verifiedAt; });
  const enrolled = once(enrolling, "message");
  await pairing.getByRole("button", { name: "Pair device" }).click();
  const confirm = page.getByRole("dialog", { name: "Confirm it's you" });
  await confirm.getByLabel("Password", { exact: false }).fill(password);
  await shot("add-device-confirm");
  await confirm.getByRole("button", { name: "Confirm" }).click();
  assert.equal(JSON.parse((await enrolled)[0].toString()).op, "enrolled");
  await page.getByText("Device paired").first().waitFor();
  assert.ok(load().devices.some(d => d.name === "Support laptop"));
  enrolling.terminate();
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.goto(origin + "/devices/" + "a".repeat(32));
  await button("Edit Test desktop").click();
  await page.getByLabel("Group", { exact: true }).fill("Workshop");
  await page.getByLabel("Private notes").fill("Assembly desk");
  await page.getByRole("switch", { name: /online and offline/ }).click();
  await page.setViewportSize({ width: 390, height: 800 });
  await shot("device-organization");
  await button("Save").click();
  await page.getByText("Assembly desk", { exact: true }).waitFor();
  assert.equal(load().devices[0].organization.notify, true);
  await page.goto(origin + "/devices");
  await page.getByLabel("Search devices").fill("Assembly");
  await page.getByText("Workshop", { exact: true }).first().waitFor();
  await page.goto(origin + "/sessions");
  await page.getByText(/this browser/).waitFor();
  await shot("browser-sessions");
  await page.setViewportSize({ width: 1280, height: 720 });
  let invitationBody;
  page.on("request", r => { if (r.url().endsWith("/api/invitations") && r.method() === "POST") invitationBody = r.postDataJSON(); });
  await page.goto(origin + "/users");
  await button("Invite user").click();
  const dialog = page.getByRole("dialog");
  await dialog.waitFor();
  assert.equal(await dialog.getByPlaceholder("name@example.com").count(), 1, "email in the first step");
  assert.ok(await button("Create invite").isDisabled());
  const accessSelect = dialog.getByRole("combobox", { name: "Access", exact: false }).first();
  const labels = await dialog.locator("label, [id$='-label']").allInnerTexts();
  assert.match(labels[0] ?? "", /Access/, "Access comes first");
  assert.match(await accessSelect.innerText(), /Choose access/);
  const duration = dialog.getByLabel("Access duration");
  assert.equal(await duration.getAttribute("inputmode"), "numeric");
  await dialog.getByText("Leave empty for no expiration.", { exact: false }).waitFor();
  await shot("invite-empty");
  await accessSelect.click();
  await page.getByRole("option", { name: "User Access", exact: true }).waitFor();
  assert.deepEqual(await page.getByRole("option").allInnerTexts(), ["Full Access", "User Access", "View Only"]);
  await shot("invite-access-open");
  await page.getByRole("option", { name: "User Access", exact: true }).click();
  assert.ok(await button("Create invite").isDisabled());
  await dialog.getByPlaceholder("name@example.com").fill("friend@example.test");
  assert.ok(await button("Create invite").isEnabled());
  await duration.fill("0");
  await dialog.getByText("Enter a whole number of hours from 1 to 8760.", { exact: true }).waitFor();
  assert.ok(await button("Create invite").isDisabled());
  await shot("invite-duration-error");
  await duration.fill("2");
  await shot("invite");
  await page.setViewportSize({ width: 390, height: 844 });
  await shot("invite-mobile");
  await button("Create invite").tap();
  await page.getByText("Invite link ready", { exact: true }).waitFor();
  assert.equal(await dialog.getByPlaceholder("name@example.com").count(), 0, "email stays hidden until requested");
  await dialog.getByText("7 days", { exact: false }).waitFor();
  await shot("invite-mobile-link-ready");
  assert.equal(load().grants[0].access, "user");
  assert.equal(invitationBody.access, "user");
  assert.equal(invitationBody.hours, 2);
  assert.equal(invitationBody.email, "friend@example.test");
  assert.equal("role" in invitationBody, false);
  assert.ok(await button("Send email").isDisabled());
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 800 });
    await button("Invite user").click();
    await dialog.waitFor();
    await shot("invite-start-" + width);
    await dialog.getByRole("combobox", { name: "Access", exact: false }).first().click();
    await page.getByRole("option", { name: "View Only", exact: true }).waitFor();
    await shot("invite-select-open-" + width);
    await page.getByRole("option", { name: "View Only", exact: true }).click();
    await dialog.getByPlaceholder("name@example.com").fill("friend" + width + "@example.test");
    await dialog.getByLabel("Access duration").fill("24");
    await shot("invite-filled-" + width);
    await button("Create invite").scrollIntoViewIfNeeded();
    assert.ok(await button("Create invite").isVisible());
    await button("Create invite").click();
    await page.getByText("Invite link ready", { exact: true }).waitFor();
    assert.ok(await button("Copy link").isVisible());
    await shot("invite-link-ready-" + width);
    assert.ok(await button("Send email").isDisabled());
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
  }
  await page.goto(origin + "/settings", { waitUntil: "networkidle" });
  await page.getByLabel("Server name", { exact: true }).first().fill("Lab");
  await shot("global-mobile");
  await Promise.all([page.waitForResponse(r => r.url().endsWith("/api/dashboard")), button("Save changes").click()]);
  assert.equal(load().server.instance_name, "Lab");
  await page.setViewportSize({ width: 1440, height: 960 });
  await page.goto(origin + "/devices/" + "a".repeat(32) + "/settings");
  await page.getByText("Picture", { exact: true }).first().waitFor();
  await shot("device");
  // Update dialog: a newer release the dashboard cannot install is information only.
  const id = "a".repeat(32);
  const newer = { version: "0.2.0", name: "Remote 0.2.0", notes: "## Changes\n- Faster pairing", url: "https://github.com/example/remote/releases/tag/v0.2.0", publishedAt: "2026-12-01T00:00:00Z", verified: true };
  const reply = releases => route => route.fulfill({ json: { current: "0.1.0", channel: "stable", checkedAt: Date.now(), releases, blocked: "Update the deployment to the new release tag and restart the dashboard server." } });
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 800 });
    for (const [name, releases] of [["none", []], ["newer", [newer]]]) {
      await page.unroute("**/api/update");
      await page.unroute("**/api/update/check");
      await page.route("**/api/update", reply(releases));
      await page.route("**/api/update/check", reply(releases));
      await page.goto(origin + "/devices");
      const trigger = page.getByRole("button", { name: releases.length ? "Update available: 0.2.0" : "Check for updates", exact: true });
      // The sidebar is a drawer on narrow screens; its trigger sits in the top bar.
      await page.getByText("Test desktop").first().waitFor();
      if (width < 768) await page.mouse.click(32, 29);
      await trigger.click();
      const updates = page.getByRole("dialog");
      await updates.waitFor();
      await updates.getByText("Installed", { exact: true }).waitFor();
      assert.equal(await updates.getByRole("button", { name: "Update", exact: true }).count(), 0, "no install action");
      assert.equal(await updates.getByText("Settings and devices stay").count(), 0);
      assert.equal(await updates.getByText("Update the deployment", { exact: true }).count(), releases.length);
      assert.equal(await updates.getByRole("link", { name: "View on GitHub" }).count(), releases.length);
      await shot(`update-${name}-${width}`);
      await page.keyboard.press("Escape");
      await updates.waitFor({ state: "hidden" });
    }
    // Features Remote lacks stay disabled and explain themselves on hover and focus.
    await page.goto(origin + "/devices/" + id);
    await button("More actions for Test desktop").click();
    // Open terminal is a real item now (server/terminal.ts); Transfer files from the menu is not.
    assert.equal(await page.getByRole("menuitem", { name: "Open terminal" }).isDisabled(), false);
    const transfer = page.getByRole("menuitem", { name: "Transfer files" });
    await transfer.locator("xpath=..").hover();
    await page.getByText("Not available yet in Remote.", { exact: true }).waitFor();
    await shot("disabled-tooltip-" + width);
    await page.keyboard.press("Escape");
    await page.goto(origin + "/settings/health");
    const restart = page.getByRole("button", { name: "Restart", exact: true });
    assert.ok(await restart.isDisabled());
    await restart.locator("xpath=..").focus();
    await page.getByText("Not available yet in Remote.", { exact: false }).waitFor();
    await shot("disabled-restart-" + width);
  }
  // Device-wide settings belong to the owner, including when a member can use Full Access mode.
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(origin + "/devices/" + id);
  await page.getByRole("button", { name: "Edit Test desktop" }).waitFor();
  await shot("device-owner");
  await page.route("**/api/auth/session", async route => {
    const res = await route.fetch();
    const body = await res.json();
    await route.fulfill({ response: res, json: { ...body, me: { ...body.me, role: "User" } } });
  });
  asMember = true;
  await page.goto(origin + "/devices/" + id);
  await page.getByRole("heading", { name: "Test desktop" }).waitFor();
  assert.equal(await page.getByRole("button", { name: "Edit Test desktop" }).count(), 0, "member cannot rename");
  assert.equal(await page.getByRole("button", { name: "More actions for Test desktop" }).count(), 0, "member sees no host administration menu");
  // The update check is the owner's: no button, and the page never asks the server.
  await page.getByRole("button", { name: "Settings", exact: true }).waitFor();
  assert.equal(await page.getByRole("button", { name: /^(Check for updates|Update available)/ }).count(), 0, "member sees no update button");
  await shot("device-member");
  await page.goto(origin + "/devices/" + id + "/settings");
  await page.getByText("Device settings are managed by the owner").waitFor();
  assert.equal(await page.getByLabel("Device name").count(), 0, "member has no name field");
  await shot("device-settings-member");
  asMember = false;
  assert.deepEqual(memberUpdateCalls, [], "a member's page makes no update requests");
  assert.deepEqual(memberConsole, [], "no console errors as a member");
  await page.unroute("**/api/auth/session");
  assert.deepEqual(errors, []);
  console.log("Two step invite, access select, duration field, copied invitation, keyboard dismissal, mobile and desktop settings passed");
} catch (e) {
  console.error(errors, (await page.locator("body").innerText()).replace(/#[\w-]{30,}/g, "#?").slice(-800));
  throw e;
} finally {
  await browser.close();
  server.close();
  rmSync(temp, { recursive: true, force: true });
}
