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
    // One code for the Remote app, carrying this dashboard's address.
    await add.getByTestId("setup-code").getByText(/^localhost:52791\/[0-9A-HJKMNP-TV-Z]{5}-[0-9A-HJKMNP-TV-Z]{5}$/).waitFor();
    assert.equal(await add.locator("input:not([readonly])").count(), 1, "the pairing code is the only field");
    await add.getByLabel("Pairing code", { exact: false }).fill("abcde fghjk");
    assert.equal(await add.getByLabel("Pairing code", { exact: false }).inputValue(), "ABCDE FGHJK");
    // The code is all pairing needs: no address, setup string or key to copy to the computer.
    for (const gone of ["Dashboard address", "Host key", "Dashboard setup", "Copy setup", "Download setup", "remote-setup:"])
      assert.equal(await add.getByText(gone).count() + await add.getByRole("button", { name: gone }).count(), 0, gone);
    await shot("add-device-" + width);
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
  // Pair on device: the computer opens /devices/pair?request=<id>. The page shows the same code as the computer, where
  // it connected from, and Confirm or Deny. Confirm sends the credential over the computer's own connection.
  const requestPage = async name => {
    const socket = new WebSocket(origin.replace("http:", "ws:") + "/api/enroll");
    await once(socket, "open");
    const reply = once(socket, "message");
    socket.send(JSON.stringify({ op: "enroll", name, type: "desktop" }));
    const { code, request } = JSON.parse((await reply)[0].toString());
    await page.goto(origin + "/devices/pair?request=" + encodeURIComponent(request));
    await page.getByTestId("pairing-request-code").getByText(code).waitFor();
    await page.getByTestId("pairing-ip").getByText("127.0.0.1").waitFor();
    await page.getByText(name, { exact: true }).waitFor();
    return { socket, request };
  };
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 800 });
    const { socket } = await requestPage("Denied laptop");
    await shot("pair-request-" + width);
    const closed = once(socket, "close");
    await button("Deny").click();
    assert.equal((await closed)[0], 4403);
    await page.getByText("Pairing denied").first().waitFor();
    assert.ok(!load().devices.some(d => d.name === "Denied laptop"));
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  const confirming = await requestPage("Studio desktop");
  update(d => { for (const s of Object.values(d.sessions)) delete s.verifiedAt; });
  const requestEnrolled = once(confirming.socket, "message");
  await button("Confirm").click();
  const stepUp = page.getByRole("dialog", { name: "Confirm it's you" });
  await stepUp.getByLabel("Password", { exact: false }).fill(password);
  await stepUp.getByRole("button", { name: "Confirm" }).click();
  assert.equal(JSON.parse((await requestEnrolled)[0].toString()).op, "enrolled");
  await page.getByText("Device paired").first().waitFor();
  assert.ok(load().devices.some(d => d.name === "Studio desktop"));
  // Used up: opening the same link again says so.
  await page.goto(origin + "/devices/pair?request=" + encodeURIComponent(confirming.request));
  await page.getByText("This pairing request isn't available").waitFor();
  confirming.socket.terminate();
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
  assert.ok(await button("Create invite").isDisabled());
  const accessSelect = dialog.getByRole("combobox", { name: "Access", exact: false }).first();
  const labels = await dialog.locator("label, [id$='-label']").allInnerTexts();
  assert.match(labels[0] ?? "", /Access/, "Access comes first");
  assert.match(await accessSelect.innerText(), /Choose access/);
  const duration = dialog.getByLabel("Access duration");
  assert.equal(await duration.getAttribute("inputmode"), "numeric");
  await shot("invite-empty");
  await accessSelect.click();
  await page.getByRole("option", { name: "User Access", exact: true }).waitFor();
  assert.deepEqual(await page.getByRole("option").allInnerTexts(), ["Full Access", "User Access", "View Only"]);
  await shot("invite-access-open");
  await page.getByRole("option", { name: "User Access", exact: true }).click();
  // Email, PIN and devices are optional: access is enough.
  assert.ok(await button("Create invite").isEnabled());
  const devicesButton = dialog.getByRole("button", { name: /^Devices/ });
  assert.match(await devicesButton.innerText(), /All devices/);
  await devicesButton.click();
  const deviceItems = page.getByRole("menuitemcheckbox");
  await deviceItems.first().waitFor();
  assert.deepEqual((await deviceItems.allInnerTexts()).sort(), ["Studio desktop", "Support laptop", "Test desktop"]);
  await page.getByRole("menuitemcheckbox", { name: "Test desktop" }).click();
  await page.getByRole("menuitemcheckbox", { name: "Studio desktop" }).click();
  await shot("invite-devices-open");
  await page.keyboard.press("Escape");
  assert.match(await devicesButton.innerText(), /2 devices/);
  // The latest poll loses a selection. Preserve it and block creation until the owner reselects or it returns.
  const removed = update(d => d.devices.splice(d.devices.findIndex(x => x.name === "Test desktop"), 1)[0]);
  await dialog.getByText(/A selected device is no longer available/).waitFor({ timeout: 15000 });
  assert.ok(await button("Create invite").isDisabled());
  update(d => d.devices.unshift(removed));
  await dialog.getByText(/A selected device is no longer available/).waitFor({ state: "hidden", timeout: 15000 });
  assert.match(await devicesButton.innerText(), /2 devices/);
  const pinField = dialog.getByLabel("PIN", { exact: true });
  await pinField.fill("ab12c");
  await dialog.getByText("6 letters or digits.", { exact: true }).waitFor();
  assert.ok(await button("Create invite").isDisabled());
  await pinField.fill("ab12cd");
  assert.equal(await pinField.inputValue(), "AB12CD");
  await duration.fill("0");
  await dialog.getByText("1 to 8760 hours.", { exact: true }).waitFor();
  assert.ok(await button("Create invite").isDisabled());
  await shot("invite-duration-error");
  await duration.fill("2");
  await shot("invite");
  await page.setViewportSize({ width: 390, height: 844 });
  await shot("invite-mobile");
  await button("Create invite").tap();
  await page.getByText("Invite link ready", { exact: true }).waitFor();
  await dialog.getByText("7 days", { exact: false }).waitFor();
  await shot("invite-mobile-link-ready");
  const link = await dialog.getByLabel("Invite link").inputValue();
  assert.equal(invitationBody.access, "user");
  assert.equal(invitationBody.hours, 2);
  assert.equal(invitationBody.allDevices, false);
  assert.equal(invitationBody.email, "");
  assert.equal(invitationBody.pin, "AB12CD");
  assert.deepEqual([...invitationBody.deviceIds].sort(), load().devices.filter(d => ["Test desktop", "Studio desktop"].includes(d.name)).map(d => d.id).sort());
  assert.equal("role" in invitationBody, false);
  assert.equal(await button("Send email").count(), 0, "no email delivery");
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  // The recipient has no account: they make one, with a password, and enter the PIN.
  const guest = await browser.newContext({ reducedMotion: "reduce" });
  const recipient = await guest.newPage();
  recipient.setDefaultTimeout(4500);
  await recipient.goto(link);
  await recipient.getByLabel("PIN", { exact: true }).waitFor();
  await recipient.getByLabel("Name", { exact: true }).fill("Invited Friend");
  await recipient.getByLabel("Email", { exact: true }).fill("friend@example.test");
  await recipient.getByLabel("Password", { exact: true }).fill("a long enough password");
  await recipient.getByLabel("Confirm password", { exact: true }).fill("a long enough password");
  await recipient.getByLabel("PIN", { exact: true }).fill("zzzzzz");
  await recipient.getByRole("button", { name: "Create account" }).click();
  await recipient.getByRole("alert").getByText("That PIN isn't right.").waitFor();
  await recipient.getByLabel("PIN", { exact: true }).fill("ab12cd");
  await recipient.getByRole("button", { name: "Create account" }).click();
  await recipient.getByText("Waiting for the owner to approve.").waitFor();
  await guest.close();
  const claimed = load().grants.filter(g => g.email === "friend@example.test");
  assert.equal(claimed.length, 2);
  assert.ok(claimed.every(g => g.pendingApproval && !g.pin));
  assert.equal(load().members.find(m => m.email === "friend@example.test").name, "Invited Friend");
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 800 });
    await page.getByText("Email not verified", { exact: true }).first().waitFor();
    await button("Approve").first().click();
    await page.getByText(/^Grant .*Invited Friend.*friend@example.test.*Email not verified/).waitFor();
    await shot("approval-" + width);
    await page.keyboard.press("Escape");
    await page.getByText("Approve device access?").waitFor({ state: "hidden" });
    await button("Invite user").click();
    await dialog.waitFor();
    await shot("invite-start-" + width);
    await dialog.getByRole("combobox", { name: "Access", exact: false }).first().click();
    await page.getByRole("option", { name: "View Only", exact: true }).waitFor();
    await shot("invite-select-open-" + width);
    await page.getByRole("option", { name: "View Only", exact: true }).click();
    await dialog.getByLabel("Email", { exact: true }).fill("friend" + width + "@example.test");
    await dialog.getByLabel("Access duration").fill("24");
    await shot("invite-filled-" + width);
    await button("Create invite").scrollIntoViewIfNeeded();
    assert.ok(await button("Create invite").isVisible());
    await button("Create invite").click();
    await page.getByText("Invite link ready", { exact: true }).waitFor();
    assert.ok(await button("Copy link").isVisible());
    await shot("invite-link-ready-" + width);
    assert.equal(invitationBody.email, "friend" + width + "@example.test");
    assert.deepEqual(invitationBody.deviceIds, []);
    assert.equal(invitationBody.allDevices, true);
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
  }
  // The account menu has only Account settings and Sign out; the page holds the profile and sign-in methods.
  await page.setViewportSize({ width: 1280, height: 800 });
  await button("Account menu").click();
  await page.getByRole("menuitem").first().waitFor();
  assert.deepEqual(await page.getByRole("menuitem").allInnerTexts(), ["Account settings", "Sign out"]);
  await shot("account-menu");
  await page.getByRole("menuitem", { name: "Account settings" }).click();
  await page.getByRole("heading", { name: "Account settings", level: 1 }).waitFor();
  await page.getByRole("heading", { name: "Profile" }).waitFor();
  await page.getByRole("heading", { name: "Sign-in methods" }).waitFor();
  await button("Edit").click();
  const profile = page.getByRole("dialog", { name: "Edit profile" });
  await profile.getByLabel("Name", { exact: false }).fill("Owner Renamed");
  await profile.getByRole("button", { name: "Save" }).click();
  await page.getByText("Profile saved").first().waitFor();
  assert.equal(load().owner.name, "Owner Renamed");
  await shot("account-settings");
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
