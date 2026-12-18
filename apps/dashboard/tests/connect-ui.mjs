// Build the dashboard first. Uses a local test account and a simulated host.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { randomBytes } from "node:crypto";
import { chromium } from "playwright-core";
import { WebSocket } from "ws";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { PowerIcon } from "@phosphor-icons/react";

// The Connect button uses the same power icon as Disconnect.
const powerPath = /<path d="([^"]+)"/.exec(renderToStaticMarkup(createElement(PowerIcon)))[1];

const temp = mkdtempSync(join(tmpdir(), "remote-connect-ui-"));
const origin = "http://localhost:52817";
process.env.REMOTE_AUTH_FILE = join(temp, "auth.json");
process.env.REMOTE_ORIGIN = origin;
// A denied person waits before asking again; short here so the retry below is allowed.
process.env.REMOTE_TEST_DENIAL_MS = "300";
const { createApp } = await import("../server/app.ts");
const { createSession, hashToken, load, memberSession, update } = await import("../server/store.ts");
const id = "a".repeat(32);
const name = "Lab desktop";
const credential = randomBytes(32).toString("base64url");
const modes = { full: "Administrative", user: "Control", view: "View only" };
const members = Object.keys(modes);
const username = access => access;
const expiry = Date.now() + 600_000;
update(d => {
  d.owner = { id: "owner", name: "Owner", username: "owner" };
  d.devices.push({ id, name, type: "desktop", credentialHash: hashToken(credential), settings: {} });
  d.server.video_enhancement = "off";
  for (const access of members) {
    // A User's stored Admin Control grant with elevated keys is from before they needed an Admin account: it is held to Control.
    (d.members ??= []).push({ id: username(access), username: username(access), name: access === "full" ? "Test Member" : access + " member", createdAt: new Date().toISOString() });
    d.grants.push({ id: access, deviceId: id, userId: username(access), access, accepted: true,
      expiresAt: access === "user" ? expiry : null, inviteUntil: 0, ...(access === "full" ? { permissions: { elevated: true } } : {}) });
  }
  // An Admin has Admin Control on every device without a grant.
  d.members.push({ id: "admin", username: "admin", name: "Admin member", role: "Admin", createdAt: new Date().toISOString() });
  d.grants.push({ id: "admin", deviceId: id, userId: "admin", access: "full", accepted: true, expiresAt: null, inviteUntil: 0, allDevices: true, role: "Admin" });
});
const ownerToken = createSession(load().revision);
const server = createApp().listen(52817, "127.0.0.1");
const starts = [];
const inputs = [];
let browser, host;

async function connectHost() {
  const socket = new WebSocket(origin.replace("http:", "ws:") + "/api/host", {
    headers: { authorization: "Bearer " + credential, "x-remote-device": id },
  });
  socket.on("message", (data, binary) => {
    if (binary) return;
    const message = JSON.parse(data);
    if (message.op === "input") inputs.push(message.line);
    if (message.op === "start") {
      starts.push(message);
      socket.send(Buffer.concat([Buffer.from(message.id, "hex"), Buffer.from([1, 0])]));
    }
  });
  await once(socket, "message", { signal: AbortSignal.timeout(5000) });
  // Hosts report health as soon as they are accepted; viewers are refused until then.
  socket.send(JSON.stringify({ op: "health", enabled: true, uptime: 1, monitors: [] }));
  return socket;
}

async function openPage(token, width) {
  const page = await browser.newPage({ viewport: { width, height: 800 }, hasTouch: width < 640, reducedMotion: "reduce" });
  page.setDefaultTimeout(8000);
  const signIn = origin + "/test-cookie";
  await page.route(signIn, route => route.fulfill({ body: "", headers: {
    "Set-Cookie": `__Host-remote_session=${token}; Path=/; Secure; HttpOnly; SameSite=Strict`,
  } }));
  await page.goto(signIn);
  await page.unroute(signIn);
  await page.route("**/api/update", route => route.fulfill({ json: { current: "0.1.0", releases: [] } }));
  await page.addInitScript(() => {
    window.AudioDecoder = undefined;
    window.VideoDecoder = class {
      state = "unconfigured";
      decodeQueueSize = 0;
      static async isConfigSupported(config) { return { supported: true, config }; }
      constructor({ output }) { this.output = output; }
      configure() { this.state = "configured"; }
      decode() { this.output(new VideoFrame(new OffscreenCanvas(640, 360).getContext("2d").canvas, { timestamp: 0 })); }
      close() { this.state = "closed"; }
    };
  });
  return page;
}

const chooseAccess = page => page.getByRole("button", { name: `Choose access for ${name}` });
const modeItem = (page, access) => page.getByRole("menuitem", { name: modes[access], exact: true });
const viewer = page => page.getByRole("application", { name: `Remote screen of ${name}` });
const disconnect = async page => {
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Disconnect", exact: true }).click();
};
// The viewer no longer names its access level. The start request, checked after each wait, carries it.
const activeMode = page => viewer(page).locator("canvas");
async function capture(page, file) {
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  if (process.env.REMOTE_EVIDENCE) await page.screenshot({ path: join(process.env.REMOTE_EVIDENCE, file + ".png"), animations: "disabled" });
}
const savePreference = (page, body) => page.evaluate(body => fetch("/api/preferences", {
  method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body),
}).then(res => res.status), body);

async function checkExpiryTooltip(page, timer, hour12, keyboard = false) {
  const expected = await page.evaluate(({ expiry, hour12 }) => {
    const end = new Date(expiry);
    const day = end.toDateString() === new Date().toDateString() ? "today" : "tomorrow";
    const time = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", hour12 }).format(end);
    return `Expires ${day} at ${time}`;
  }, { expiry, hour12 });
  if (keyboard) await timer.focus();
  else await timer.hover();
  const tooltip = page.locator(".kumo-tooltip-popup").filter({ visible: true });
  await tooltip.waitFor();
  assert.equal(await tooltip.innerText(), expected);
}

try {
  await once(server, "listening");
  host = await connectHost();
  browser = await chromium.launch({ executablePath: process.env.REMOTE_CHROMIUM });
  const breadcrumbs = page => page.getByRole("navigation", { name: /breadcrumb/i });
  {
    const page = await openPage(ownerToken, 1280);
    const devicePath = "/devices/" + id;
    await page.goto(origin + devicePath);
    await breadcrumbs(page).getByRole("link", { name: "Devices", exact: true }).click();
    await page.waitForURL(origin + "/devices");
    await page.goto(origin + devicePath + "/settings");
    const viewerSettings = page.locator("#viewer-settings");
    await viewerSettings.waitFor();
    assert.ok(await viewerSettings.evaluate(el => el.compareDocumentPosition(document.querySelector("#device-settings")) & Node.DOCUMENT_POSITION_FOLLOWING));
    await capture(page, "device-settings-order");
    await breadcrumbs(page).getByRole("link", { name, exact: true }).click();
    await page.waitForURL(origin + devicePath);
    await page.goto(origin + devicePath + "/settings");
    const devicesCrumb = breadcrumbs(page).getByRole("link", { name: "Devices", exact: true });
    await devicesCrumb.focus();
    await devicesCrumb.press("Enter");
    await page.waitForURL(origin + "/devices");
    await page.goto(origin + "/settings?from=devices");
    await breadcrumbs(page).getByRole("link", { name: "Settings", exact: true }).click();
    await page.waitForURL(origin + "/settings");
    await page.context().close();
  }
  const cases = [
    { key: "owner", grant: "full", access: "view", width: 1280, token: ownerToken },
    { key: "admin-member", grant: "full", access: "full", width: 1280, token: memberSession("admin") },
    { key: "full-member", grant: "user", access: "user", width: 1280, token: memberSession("full") },
    { key: "user-member", grant: "user", access: "user", width: 1280 },
    { key: "view-member", grant: "view", access: "view", width: 390 },
  ];
  for (const { key, grant, access, width, token = memberSession(username(grant)) } of cases) {
    const page = await openPage(token, width);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const trigger = chooseAccess(page);
    for (const [surface, path] of [["list", "/devices"], ["overview", "/devices/" + id]]) {
      await page.goto(origin + path);
      if (key === "user-member") {
        const timer = page.locator("header").getByTestId("access-countdown");
        if (surface === "list") {
          await checkExpiryTooltip(page, timer, true);
          await capture(page, "dashboard-expiry-12h");
          assert.equal(await savePreference(page, { clock: "24h" }), 200);
        } else {
          await checkExpiryTooltip(page, timer, false, true);
          await capture(page, "dashboard-expiry-24h");
          await page.keyboard.press("Escape");
        }
      }
      const connectIcon = page.getByRole("button", { name: /^Connect to .* in .* mode$/ }).locator("svg path").first();
      assert.equal(await connectIcon.getAttribute("d"), powerPath, `${key} ${surface}: Connect shows the power icon`);
      await trigger.focus();
      await page.keyboard.press("ArrowDown");
      const order = Object.keys(modes);
      for (const [index, mode] of order.entries()) {
        const item = modeItem(page, mode);
        await item.waitFor();
        const disabled = index < order.indexOf(grant);
        assert.equal(await item.isDisabled(), disabled, `${key} ${mode}`);
        if (disabled) {
          const description = await item.evaluate(el => document.getElementById(el.getAttribute("aria-describedby"))?.textContent);
          assert.equal(description, `Your access to this device is ${modes[grant]}.`);
        }
      }
      await capture(page, `${key}-${surface}`);
      await page.keyboard.press("Escape");
      await modeItem(page, "view").waitFor({ state: "hidden" });
      assert.ok(await trigger.evaluate(el => el === document.activeElement), "Escape restores focus");
    }
    // The search bar has one Connect entry for the device, at the default access and never above what this person has.
    await page.keyboard.press("Control+k");
    await page.getByPlaceholder("Search devices, pages and actions").fill(name);
    const entry = page.getByText(`Connect to ${name}`, { exact: true });
    await entry.first().waitFor();
    assert.equal(await entry.count(), 1, `${key}: one palette entry per device`);
    const entryText = await entry.evaluate(el => el.closest("[role=option]")?.textContent ?? "");
    assert.match(entryText, new RegExp(modes.view), `${key}: the palette connects at the default access`);
    const paletteIcon = await entry.evaluate(el => el.closest("[role=option]")?.querySelector("svg path")?.getAttribute("d"));
    assert.equal(paletteIcon, powerPath, `${key}: the palette's Connect entry shows the power icon`);
    for (const other of ["full", "user"]) assert.doesNotMatch(entryText, new RegExp(`${modes[other]}$`), `${key}: no ${modes[other]} entry`);
    await page.keyboard.press("Escape");
    await entry.first().waitFor({ state: "hidden" });
    assert.equal(await page.getByRole("button", { name: `More actions for ${name}` }).count(), key === "owner" || key === "admin-member" ? 1 : 0, "the Owner and Admins manage devices");
    if (key === "owner") {
      await page.getByRole("button", { name: `Connect to ${name} in View only mode` }).click();
    } else if (width < 640) {
      await trigger.tap();
      await modeItem(page, access).tap();
    } else {
      await trigger.focus();
      await page.keyboard.press("ArrowDown");
      const item = modeItem(page, access);
      await item.waitFor();
      const hasFocus = () => item.evaluate(el => el === document.activeElement);
      for (let step = 0; step < 3 && !(await hasFocus()); step++) await page.keyboard.press("ArrowDown");
      assert.ok(await hasFocus(), `Arrow keys reach ${modes[access]}`);
      await page.keyboard.press("Enter");
    }
    try {
      await page.waitForURL(`**/session/${id}?access=${access}`);
    } catch (cause) {
      throw new Error(`${key} connection stalled at ${page.url()}. ${errors.join(" ")} ${await page.locator("body").innerText()}`, { cause });
    }
    await activeMode(page, access).waitFor();
    const sessionTimer = page.locator("header").getByTestId("access-pill");
    if (key === "user-member") {
      await checkExpiryTooltip(page, sessionTimer, false);
      await capture(page, "session-expiry-24h");
      await page.mouse.move(640, 400);
      await page.setViewportSize({ width: 390, height: 800 });
      const disconnectButton = page.getByRole("button", { name: "Disconnect", exact: true });
      const [timerBox, buttonBox] = await Promise.all([sessionTimer.boundingBox(), disconnectButton.boundingBox()]);
      assert.ok(timerBox && buttonBox && timerBox.y + timerBox.height <= buttonBox.y && buttonBox.x + buttonBox.width <= 390);
      assert.ok(await page.locator("header h1").evaluate(el => el.clientWidth > 0));
      await capture(page, "session-expiry-mobile");
      await page.setViewportSize({ width, height: 800 });
    } else {
      assert.equal(await sessionTimer.count(), 0);
    }
    assert.equal(starts.at(-1).access, access);
    assert.equal(starts.at(-1).permissions.input, access !== "view");
    const canvas = viewer(page).locator("canvas");
    const inputCount = inputs.length;
    await canvas.press("a");
    if (access === "view") assert.equal(inputs.length, inputCount, "view only has no keyboard input");
    else assert.ok(inputs.slice(inputCount).includes("down 65"));
    if (key === "owner") {
      const startCount = starts.length;
      const disconnected = once(host, "close");
      host.terminate();
      await disconnected;
      await page.getByText("Reconnecting", { exact: true }).waitFor();
      host = await connectHost();
      await activeMode(page, "view").waitFor();
      assert.equal(starts.length, startCount + 1);
      assert.equal(starts.at(-1).access, "view", "reconnect keeps the selected cap");
    }
    await capture(page, `${key}-session`);
    await disconnect(page);
    await page.waitForURL(`**/devices/${id}`);
    assert.deepEqual(errors, []);
    await page.context().close();
  }

  // The personal "Default access" setting drives the main Connect button and the search bar, lowered per device.
  const paletteHint = async page => {
    await page.keyboard.press("Control+k");
    await page.getByPlaceholder("Search devices, pages and actions").fill(name);
    const entry = page.getByText(`Connect to ${name}`, { exact: true });
    await entry.first().waitFor();
    const text = await entry.evaluate(el => el.closest("[role=option]")?.textContent ?? "");
    await page.keyboard.press("Escape");
    await entry.first().waitFor({ state: "hidden" });
    return text;
  };
  {
    const page = await openPage(ownerToken, 1280);
    await page.goto(origin + "/settings");
    await page.getByRole("combobox", { name: "Default access" }).click();
    assert.deepEqual(await page.getByRole("option").allInnerTexts(), [modes.full, modes.user, modes.view], "an admin can pick every level");
    await page.getByRole("option", { name: modes.user, exact: true }).click();
    await page.getByRole("button", { name: "Save changes" }).click();
    await page.getByText("Settings saved").first().waitFor();
    await page.goto(origin + "/devices");
    await page.getByRole("button", { name: `Connect to ${name} in Control mode` }).waitFor();
    assert.match(await paletteHint(page), new RegExp(`${modes.user}$`), "the palette follows the default access");
    await page.getByRole("button", { name: `Connect to ${name} in Control mode` }).click();
    await page.waitForURL(`**/session/${id}?access=user`);
    await activeMode(page).waitFor();
    assert.equal(starts.at(-1).access, "user", "the main button connects at the default access");
    await disconnect(page);
    await page.waitForURL(`**/devices/${id}`);
    assert.equal(await savePreference(page, { connect_access: "view" }), 200);
    await page.context().close();

    // A person who may only view: their default of Control is lowered to View Only on this device, and they are never offered Admin Control.
    const viewer = await openPage(memberSession(username("view")), 1280);
    await viewer.goto(origin + "/settings");
    await viewer.getByRole("combobox", { name: "Default access" }).click();
    assert.deepEqual(await viewer.getByRole("option").allInnerTexts(), [modes.user, modes.view], "a user is not offered Admin Control");
    await viewer.keyboard.press("Escape");
    assert.equal(await savePreference(viewer, { connect_access: "full" }), 400, "the server refuses Admin Control for a user");
    assert.equal(await savePreference(viewer, { connect_access: "bogus" }), 400);
    assert.equal(await savePreference(viewer, { connect_access: "user" }), 200);
    await viewer.goto(origin + "/devices");
    await viewer.getByRole("button", { name: `Connect to ${name} in View only mode` }).waitFor();
    assert.match(await paletteHint(viewer), new RegExp(`${modes.view}$`), "the palette lowers the default to what the device allows");
    await viewer.getByRole("button", { name: `Connect to ${name} in View only mode` }).click();
    await viewer.waitForURL(`**/session/${id}?access=view`);
    await activeMode(viewer).waitFor();
    assert.equal(starts.at(-1).access, "view");
    await disconnect(viewer);
    await viewer.context().close();
  }

  const owner = await openPage(ownerToken, 1280);
  const member = await openPage(memberSession(username("full")), 1280);
  const policyStatus = await owner.evaluate(id => fetch(`/api/devices/${id}/policy`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ requireApproval: true, privacy: { clipboard: true, files: true, audio: true, elevated: true } }),
  }).then(res => res.status), id);
  assert.equal(policyStatus, 204);
  member.setDefaultTimeout(12000);
  await member.goto(origin + "/devices");
  await chooseAccess(member).waitFor();
  await chooseAccess(member).click();
  await modeItem(member, "user").click();
  await member.getByRole("heading", { name: "Waiting for approval" }).waitFor();
  await owner.goto(origin + "/sessions");
  await owner.getByText("Waiting for approval", { exact: true }).waitFor();
  for (const width of [1280, 390]) {
    await owner.setViewportSize({ width, height: 800 });
    for (const text of ["Test Member", username("full")])
      await owner.getByText(text, { exact: true }).filter({ visible: true }).waitFor();
    for (const name of ["Approve", "Deny"]) {
      const control = owner.getByRole("button", { name, exact: true });
      const box = await control.boundingBox();
      assert.ok(box && box.x >= 0 && box.x + box.width <= width, `${name} fits at ${width}px`);
    }
    await capture(owner, `owner-approval-${width}`);
  }
  await owner.getByRole("button", { name: "Deny", exact: true }).click();
  await owner.getByRole("button", { name: "Deny request" }).click();
  await member.getByRole("heading", { name: "Couldn't connect to " + name }).waitFor();
  await member.waitForTimeout(400);
  await member.getByRole("button", { name: "Try again" }).click();
  await member.getByRole("heading", { name: "Waiting for approval" }).waitFor();
  await owner.getByRole("button", { name: "Approve", exact: true }).click();
  await activeMode(member, "user").waitFor();
  // This User's stored elevated keys are ignored: only an Admin account gets them, so the engine runs in user mode.
  assert.equal(starts.at(-1).access, "user");
  assert.equal(starts.at(-1).admin, false);
  assert.equal(starts.at(-1).permissions.elevated, false);
  // From Devices the admin can cancel or confirm replacing this exact session.
  await owner.goto(origin + "/devices");
  const connect = owner.getByRole("button", { name: `Connect to ${name} in View only mode` });
  try {
    await connect.focus();
  } catch (cause) {
    throw new Error(`The takeover button did not appear at ${owner.url()}: ${await owner.locator("body").innerText()}`, { cause });
  }
  await owner.keyboard.press("Enter");
  const takeover = owner.getByRole("dialog", { name: "Disconnect and connect?" });
  await takeover.waitFor();
  await capture(owner, "takeover-confirmation-mobile");
  const before = starts.length;
  await owner.keyboard.press("Escape");
  await takeover.waitFor({ state: "hidden" });
  assert.equal(starts.length, before);
  await activeMode(member, "user").waitFor();
  await connect.click();
  await takeover.getByRole("button", { name: "Disconnect and connect" }).click();
  await owner.waitForURL(`**/session/${id}?access=view`);
  await activeMode(owner, "view").waitFor();
  assert.equal(starts.length, before + 1);
  await activeMode(member, "user").waitFor({ state: "hidden" });
  await disconnect(owner);
  await owner.goto(origin + `/devices/${id}/settings`);
  await owner.getByLabel("Device name").waitFor();
  // The save bar appears only once something changed.
  assert.equal(await owner.getByRole("button", { name: "Save changes" }).count(), 0);
  console.log("Connect access passed for the Owner, an Admin and three Users, including keyboard, touch, reconnect and owner approval.");
} finally {
  await browser?.close();
  host?.terminate();
  await new Promise(resolve => server.close(resolve));
  rmSync(temp, { recursive: true, force: true });
}
