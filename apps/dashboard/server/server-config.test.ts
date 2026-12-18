import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { defaultSettings, readSettings, resolveNetwork, SettingsError, validateSettings, writeSettings } from "./server-config.ts";

test("missing keys take the mode's defaults", () => {
  const s = validateSettings({ mode: "lan" });
  assert.equal(s.port, 5173);
  assert.equal(s.discovery, true);
  assert.equal(s.trustProxy, false);
  assert.deepEqual(validateSettings({}), defaultSettings());
});

test("unknown keys and wrong values are refused with their names", () => {
  assert.throws(() => validateSettings({ mode: "lan", prot: 1 }), /unknown setting prot/);
  assert.throws(() => validateSettings({ backups: { daly: true } }), /unknown setting backups\.daly/);
  assert.throws(() => validateSettings({ port: 0 }), /port must be a whole number from 1 to 65535/);
  assert.throws(() => validateSettings({ port: "5173" }), /port/);
  assert.throws(() => validateSettings({ mode: "public" }), /mode must be one of/);
  assert.throws(() => validateSettings({ discovery: "yes" }), /discovery must be true or false/);
  assert.throws(() => validateSettings({ backups: { keepDays: 400 } }), /keepDays/);
  assert.throws(() => validateSettings({ schema: 2 }), /schema 2/);
  assert.throws(() => validateSettings([]), SettingsError);
});

test("proxy mode needs an https origin as its public URL, and only proxy mode trusts the proxy", () => {
  assert.throws(() => validateSettings({ mode: "proxy" }), /needs publicUrl/);
  assert.throws(() => validateSettings({ mode: "proxy", publicUrl: "http://remote.example.com" }), /https/);
  assert.throws(() => validateSettings({ mode: "proxy", publicUrl: "https://remote.example.com/path" }), /no path/);
  assert.throws(() => validateSettings({ mode: "proxy", publicUrl: "https://localhost" }), /not localhost/);
  assert.equal(validateSettings({ mode: "proxy", publicUrl: "https://remote.example.com/" }).publicUrl, "https://remote.example.com");
  assert.throws(() => validateSettings({ mode: "lan", trustProxy: true }), /trustProxy only applies in proxy mode/);
  assert.throws(() => validateSettings({ mode: "local", lanAddress: "10.0.0.2" }), /lanAddress only applies in lan mode/);
  assert.throws(() => validateSettings({ mode: "lan", lanAddress: "10.0.0" }), /IPv4/);
});

test("readSettings gives defaults without a file and refuses a bad one; writeSettings round-trips", () => {
  const dir = mkdtempSync(join(tmpdir(), "remote-settings-"));
  assert.deepEqual(readSettings(dir), { settings: defaultSettings(), exists: false });
  writeSettings(dir, { ...defaultSettings("lan"), port: 8443, lanAddress: "192.168.1.20" });
  assert.equal(readSettings(dir).settings.port, 8443);
  assert.equal(JSON.parse(readFileSync(join(dir, "server.json"), "utf8")).lanAddress, "192.168.1.20");
  writeFileSync(join(dir, "server.json"), "{ nope");
  assert.throws(() => readSettings(dir), /isn't valid JSON/);
  assert.throws(() => writeSettings(dir, { ...defaultSettings(), port: -1 }), SettingsError);
});

test("resolveNetwork: each mode's origin and listener, with environment variables on top", () => {
  const lan = () => "192.168.1.20";
  assert.deepEqual(resolveNetwork(defaultSettings(), {}, lan), { mode: "local", origin: "http://localhost:5173", host: "127.0.0.1", extraHosts: [], port: 5173, tls: false, trustProxy: false, discovery: false, overridden: [] });
  const l = resolveNetwork({ ...defaultSettings("lan"), port: 8443 }, {}, lan);
  assert.equal(l.origin, "https://192.168.1.20:8443");
  // Only the chosen address and loopback, never every interface.
  assert.equal(l.host, "192.168.1.20");
  assert.deepEqual(l.extraHosts, ["127.0.0.1"]);
  assert.equal(l.tls, true);
  const chosen = resolveNetwork({ ...defaultSettings("lan"), lanAddress: "10.0.0.9" }, {}, lan);
  assert.deepEqual([chosen.origin, chosen.host], ["https://10.0.0.9:5173", "10.0.0.9"]);
  // No network at all: loopback only.
  const offline = resolveNetwork(defaultSettings("lan"), {}, () => null);
  assert.deepEqual([offline.host, offline.extraHosts], ["127.0.0.1", []]);
  const p = resolveNetwork({ ...defaultSettings("proxy"), publicUrl: "https://remote.example.com" }, {}, lan);
  assert.deepEqual([p.origin, p.host, p.trustProxy, p.tls], ["https://remote.example.com", "127.0.0.1", true, false]);
  // The old environment-only setup keeps working as before.
  const env = resolveNetwork(defaultSettings(), { REMOTE_ORIGIN: "https://remote.example.com", REMOTE_HOST: "127.0.0.1", REMOTE_TRUST_PROXY: "1", REMOTE_DISCOVERY: "1" }, lan);
  assert.deepEqual([env.origin, env.host, env.port, env.trustProxy, env.discovery], ["https://remote.example.com", "127.0.0.1", 5173, true, true]);
  // A forwarded address is only trusted when nothing but a local proxy can reach the listener.
  assert.throws(() => resolveNetwork(defaultSettings(), { REMOTE_HOST: "0.0.0.0", REMOTE_TRUST_PROXY: "1" }, lan), /loopback only/);
  assert.throws(() => resolveNetwork({ ...defaultSettings("proxy"), publicUrl: "https://r.example.com" }, { REMOTE_HOST: "192.168.1.20" }, lan), /loopback only/);
  assert.equal(resolveNetwork({ ...defaultSettings("lan") }, { REMOTE_HOST: "0.0.0.0" }, lan).extraHosts.length, 0);
  assert.equal(resolveNetwork(defaultSettings(), { REMOTE_ORIGIN: "http://localhost:8080" }, lan).port, 8080);
  assert.equal(resolveNetwork(defaultSettings(), { REMOTE_PORT: "9000" }, lan).port, 9000);
  assert.equal(resolveNetwork({ ...defaultSettings("proxy"), publicUrl: "https://r.example.com" }, { REMOTE_TRUST_PROXY: "0" }, lan).trustProxy, false);
});
