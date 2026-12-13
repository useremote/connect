// Local dashboard checks with a temporary, offline device. No external mail.
import { chromium } from "playwright-core";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";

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
const shot = async name => {
  await page.waitForTimeout(300);
  if (process.env.REMOTE_EVIDENCE) await page.screenshot({ path: join(process.env.REMOTE_EVIDENCE, name + ".png") });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
};
try {
  await page.route("**/api/update", route => route.fulfill({ json: { current: "0.1.0", releases: [] } }));
  await page.goto(origin);
  await page.evaluate(async () => fetch("/api/auth/setup/password", {
    method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ email: "owner@example.test", name: "Owner", password: crypto.randomUUID() })
  }).then(r => r.status));
  update(d => d.devices.push({ id: "a".repeat(32), fingerprint: "local", type: "desktop", name: "Test desktop", settings: {} }));
  await page.goto(origin + "/devices");
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 800 });
    await button("Add device").click();
    const add = page.getByRole("dialog");
    assert.equal(await add.getByRole("textbox").count(), 1, "the pairing code is the only field");
    await add.getByLabel("Pairing code", { exact: false }).fill("abcde fghjk");
    assert.equal(await add.getByLabel("Pairing code", { exact: false }).inputValue(), "ABCDE FGHJK");
    for (const gone of ["Dashboard address", "Host key"]) assert.equal(await add.getByText(gone).count(), 0, gone);
    await shot("add-device-" + width);
    await add.getByRole("button", { name: "Pair device" }).click();
    await page.getByText("Invalid or expired pairing code.").first().waitFor();
    await page.keyboard.press("Escape");
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  let invitationBody;
  page.on("request", r => { if (r.url().endsWith("/api/invitations") && r.method() === "POST") invitationBody = r.postDataJSON(); });
  await page.goto(origin + "/users");
  await button("Invite user").click();
  await page.getByPlaceholder("name@example.com").fill("friend@example.test");
  assert.ok(await button("Copy link").isDisabled());
  const dialog = page.getByRole("dialog");
  for (const gone of ["Role", "Temporary User", "They must sign in with the invited email address.", "Choose what they can do on the device.", "Leave empty for ongoing access."])
    assert.equal(await dialog.getByText(gone, { exact: true }).count(), 0, gone);
  const accessSelect = dialog.getByRole("combobox", { name: "Access", exact: false }).last();
  assert.match(await accessSelect.innerText(), /Choose access/);
  const duration = dialog.getByLabel("Access duration");
  assert.equal(await duration.getAttribute("type"), null);
  assert.equal(await duration.getAttribute("inputmode"), "numeric");
  assert.equal(await duration.getAttribute("placeholder"), "Never expires");
  for (const sub of ["They sign in with this email address to reach the device.", "Leave empty for access that never expires", "View and control, including elevated controls such as Ctrl+Alt+Del."])
    assert.equal(await dialog.getByText(sub).count(), 0, sub);
  await shot("invite-empty");
  await accessSelect.click();
  await page.getByRole("option", { name: "User Access", exact: true }).waitFor();
  assert.deepEqual(await page.getByRole("option").allInnerTexts(), ["Full Access", "User Access", "View Only"]);
  await shot("invite-access-open");
  await page.getByRole("option", { name: "User Access", exact: true }).click();
  assert.match(await accessSelect.innerText(), /User Access/);
  assert.ok(await button("Copy link").isEnabled());
  await duration.fill("0");
  await dialog.getByText("Enter a whole number of hours from 1 to 8760.", { exact: true }).waitFor();
  assert.ok(await button("Copy link").isDisabled());
  await shot("invite-duration-error");
  await duration.fill("2");
  assert.ok(await button("Copy link").isEnabled());
  await shot("invite");
  await page.setViewportSize({ width: 390, height: 844 });
  await shot("invite-mobile");
  await duration.fill("0");
  await shot("invite-mobile-duration-error");
  await duration.fill("2");
  await accessSelect.click();
  await page.getByRole("option", { name: "View Only", exact: true }).waitFor();
  await shot("invite-mobile-access-open");
  await page.getByRole("option", { name: "User Access", exact: true }).click();
  await button("Copy link").tap();
  await page.getByText("Invite link ready", { exact: true }).waitFor();
  await shot("invite-mobile-link-ready");
  assert.equal(load().grants[0].access, "user");
  assert.equal(invitationBody.access, "user");
  assert.equal(invitationBody.hours, 2);
  assert.equal("role" in invitationBody, false);
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 800 });
    await button("Invite user").click();
    await dialog.waitFor();
    await shot("invite-start-" + width);
    await dialog.getByPlaceholder("name@example.com").fill(`friend${width}@example.test`);
    await dialog.getByPlaceholder("name@example.com").focus();
    const order = [];
    for (let i = 0; i < 5; i++) {
      await page.keyboard.press("Tab");
      order.push(await page.evaluate(() => document.activeElement?.getAttribute("role") || document.activeElement?.tagName));
    }
    console.log("tab order after Email:", order.join(" > "));
    await dialog.getByRole("combobox", { name: "Access", exact: false }).last().click();
    await page.getByRole("option", { name: "View Only", exact: true }).waitFor();
    await shot("invite-select-open-" + width);
    await page.getByRole("option", { name: "View Only", exact: true }).click();
    await dialog.getByLabel("Access duration").fill("24");
    await shot("invite-filled-" + width);
    await button("Send invite").scrollIntoViewIfNeeded();
    assert.ok(await button("Send invite").isVisible());
    await button("Copy link").click();
    await page.getByText("Invite link ready", { exact: true }).waitFor();
    await shot("invite-link-ready-" + width);
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
  }
  await page.goto(origin + "/settings");
  await page.getByLabel("Server name").first().fill("Lab");
  await shot("global-mobile");
  await Promise.all([page.waitForResponse(r => r.url().endsWith("/api/dashboard")), button("Save changes").click()]);
  assert.equal(load().server.instance_name, "Lab");
  await page.setViewportSize({ width: 1440, height: 960 });
  await page.goto(origin + "/devices/" + "a".repeat(32) + "/settings");
  await page.getByText("Picture", { exact: true }).first().waitFor();
  await shot("device");
  assert.deepEqual(errors, []);
  console.log("Access select, duration field, copied invitation, keyboard dismissal, mobile and desktop settings passed");
} catch (e) {
  console.error(errors, (await page.locator("body").innerText()).replace(/#[\w-]{30,}/g, "#?").slice(-800));
  throw e;
} finally {
  await browser.close();
  server.close();
  rmSync(temp, { recursive: true, force: true });
}
