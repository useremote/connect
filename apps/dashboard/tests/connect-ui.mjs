// Build the dashboard first. Uses a local test account and a simulated host.
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { randomBytes } from "node:crypto";
import { chromium } from "playwright-core";
import { WebSocket } from "ws";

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
const modes = { full: "Full Access", user: "User Access", view: "View Only" };
const members = Object.keys(modes);
const email = access => `${access}@example.test`;
update(d => {
  d.owner = { id: "owner", name: "Owner", email: "owner@example.test" };
  d.devices.push({ id, name, type: "desktop", credentialHash: hashToken(credential), settings: {} });
  d.server.video_enhancement = "off";
  for (const access of members) {
    // Elevated keys are opt-in for members: the Full Access member has them turned on.
    d.grants.push({ id: access, deviceId: id, email: email(access), access, accepted: true,
      expiresAt: access === "user" ? Date.now() + 600_000 : null, inviteUntil: 0, ...(access === "full" ? { permissions: { elevated: true } } : {}) });
  }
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
const activeMode = (page, access) => viewer(page).getByText(modes[access], { exact: true });
async function capture(page, file) {
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  if (process.env.REMOTE_EVIDENCE) await page.screenshot({ path: join(process.env.REMOTE_EVIDENCE, file + ".png"), animations: "disabled" });
}

try {
  await once(server, "listening");
  host = await connectHost();
  browser = await chromium.launch({ executablePath: process.env.REMOTE_CHROMIUM });
  const cases = [
    { key: "owner", grant: "full", access: "view", width: 1280, token: ownerToken },
    { key: "full-member", grant: "full", access: "full", width: 1280 },
    { key: "user-member", grant: "user", access: "user", width: 1280 },
    { key: "view-member", grant: "view", access: "view", width: 390 },
  ];
  for (const { key, grant, access, width, token = memberSession(email(grant)) } of cases) {
    const page = await openPage(token, width);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const trigger = chooseAccess(page);
    for (const [surface, path] of [["list", "/devices"], ["overview", "/devices/" + id]]) {
      await page.goto(origin + path);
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
    assert.equal(await page.getByRole("button", { name: `More actions for ${name}` }).count(), key === "owner" ? 1 : 0);
    if (key === "owner") {
      await page.getByRole("button", { name: `Connect to ${name} in View Only mode` }).click();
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
    await viewer(page).getByRole("button", { name: "Stop", exact: true }).click();
    await page.waitForURL(`**/devices/${id}`);
    assert.deepEqual(errors, []);
    await page.context().close();
  }

  const owner = await openPage(ownerToken, 1280);
  update(d => { d.members = [{ email: email("full"), name: "Test Member", emailVerified: false, createdAt: new Date().toISOString() }]; });
  const member = await openPage(memberSession(email("full")), 1280);
  const policyStatus = await owner.evaluate(id => fetch(`/api/devices/${id}/policy`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ requireApproval: true, privacy: { clipboard: true, files: true, audio: true, elevated: true } }),
  }).then(res => res.status), id);
  assert.equal(policyStatus, 204);
  member.setDefaultTimeout(12000);
  await member.goto(origin + "/devices");
  await chooseAccess(member).waitFor();
  await member.keyboard.press("Control+k");
  await member.getByPlaceholder("Search devices, pages and actions").fill("User Access");
  await member.keyboard.press("ArrowDown");
  await member.keyboard.press("Enter");
  await member.getByRole("heading", { name: "Waiting for approval" }).waitFor();
  await owner.goto(origin + "/sessions");
  await owner.getByText("Awaiting approval", { exact: true }).waitFor();
  for (const width of [1280, 390]) {
    await owner.setViewportSize({ width, height: 800 });
    for (const text of ["Test Member", email("full"), "Email not verified"])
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
  assert.equal(starts.at(-1).access, "user");
  await viewer(member).getByRole("button", { name: "Stop", exact: true }).click();
  await owner.goto(origin + `/devices/${id}/settings`);
  await owner.getByRole("button", { name: "Save changes" }).waitFor();
  console.log("Connect access passed for all four roles, including keyboard, touch, reconnect and owner approval.");
} finally {
  await browser?.close();
  host?.terminate();
  await new Promise(resolve => server.close(resolve));
  rmSync(temp, { recursive: true, force: true });
}
