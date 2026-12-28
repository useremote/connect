import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  createUacPeer, generateUacKeyPair, MAX_UAC_FRAME, MAX_UAC_PAYLOAD, newUacContextId, UacLink,
} from './uac-peer.mts';

const { uac } = JSON.parse(readFileSync(new URL('../protocol/protocol.json', import.meta.url), 'utf8'));
const vectors = JSON.parse(readFileSync(new URL('../protocol/uac-channel.json', import.meta.url), 'utf8'));
const bytes = (name: string) => Buffer.from(vectors[name], 'hex');
const device = bytes('device');
const id = bytes('context');
const expires = BigInt(vectors.expires);
const helper = () => createUacPeer('helper', device, bytes('helperSecret'), bytes('serverPublic'));
const server = () => createUacPeer('server', device, bytes('serverSecret'), bytes('helperPublic'));

test('opens both directions of the shared vectors', () => {
  const h = helper().context(id, expires);
  const s = server().context(id, expires);
  assert.deepEqual(s.open(bytes('helperFrame'), 1n), Buffer.from('0053797374656dff', 'hex'));
  assert.deepEqual(h.open(bytes('serverFrame'), 1n), Buffer.from('fb120043', 'hex'));
  assert.deepEqual(h.open(bytes('serverSecond'), 1n), Buffer.from('90', 'hex'));
});

test('refuses forged, replayed, reordered, misbound, expired, reflected, truncated and oversized frames', () => {
  const h = helper().context(id, expires);
  const first = bytes('serverFrame');
  const second = bytes('serverSecond');
  const forged = Buffer.from(first);
  forged[85] ^= 1;
  assert.throws(() => h.open(forged, 1n));
  assert.throws(() => h.open(first.subarray(0, -1), 1n));
  assert.throws(() => h.open(first.subarray(0, 85), 1n), /size/);
  assert.throws(() => h.open(Buffer.alloc(MAX_UAC_FRAME + 1), 1n), /size/);
  assert.throws(() => h.open(first, expires), /Expired/);
  assert.throws(() => h.open(bytes('helperFrame'), 1n), /context/);
  assert.throws(() => h.open(second, 1n), /sequence/);
  const wrongDevice = createUacPeer('helper', Buffer.alloc(32, 1), bytes('helperSecret'), bytes('serverPublic'));
  assert.throws(() => wrongDevice.context(id, expires).open(first, 1n), /context/);
  assert.throws(() => helper().context(Buffer.alloc(16, 2), expires).open(first, 1n), /context/);
  assert.throws(() => helper().context(id, expires - 1n).open(first, 1n), /Expired/);
  const wrongPin = createUacPeer('helper', device, bytes('helperSecret'), generateUacKeyPair().publicKey);
  assert.throws(() => wrongPin.context(id, expires).open(first, 1n));
  assert.doesNotThrow(() => h.open(first, 1n));
  assert.throws(() => h.open(first, 1n), /sequence/);
  assert.doesNotThrow(() => h.open(second, 1n));
});

test('validates pins, generates interoperable keys, and enforces the outgoing frame limit', () => {
  assert.throws(() => createUacPeer('helper', device, bytes('helperSecret'), Buffer.alloc(32)));
  assert.throws(() => createUacPeer('helper', device, bytes('helperSecret'), bytes('helperPublic')));
  const key = generateUacKeyPair();
  const pin = generateUacKeyPair();
  const context = newUacContextId();
  const h = createUacPeer('helper', device, key.secret, pin.publicKey).context(context, 20n);
  const s = createUacPeer('server', device, pin.secret, key.publicKey).context(context, 20n);
  const largest = Buffer.alloc(MAX_UAC_PAYLOAD, 0x80);
  assert.throws(() => s.seal(largest, 21n), /expiry/);
  assert.throws(() => s.seal(Buffer.alloc(MAX_UAC_PAYLOAD + 1), 20n), /size/);
  const frame = s.seal(largest, 20n);
  assert.equal(frame.length, MAX_UAC_FRAME);
  assert.deepEqual(h.open(frame, 19n), largest);
});

test('a link opens with a helper, holds the lease and sends input', () => {
  const name = '00112233445566778899aabbccddeeff';
  const keys = { helper: generateUacKeyPair(), server: generateUacKeyPair() };
  const peer = createUacPeer('helper', Buffer.from(name), keys.helper.secret, keys.server.publicKey);
  const clock = (body: number[]) => { const b = Buffer.alloc(8); b.writeBigUInt64BE(1_000n); return Buffer.concat([Buffer.from(body), b]); };
  const context = newUacContextId();
  const heard: Buffer[] = [];
  let channel: ReturnType<typeof peer.context> | undefined;
  const link = new UacLink(name, { secret: keys.server.secret, helper: keys.helper.publicKey }, record => {
    if (!channel) {
      assert.equal(record.subarray(0, 4).toString(), uac.challenge);
      channel = peer.context(context, 1n << 63n);
      const answer = peer.context(record.subarray(4), 1n << 63n);
      return link.receive(answer.seal(clock([uac.messages.hello, ...context]), 2_000n));
    }
    const body = channel.open(record, 1_000n);
    heard.push(body);
    if (body[0] === uac.messages.ping) link.receive(channel.seal(clock([uac.messages.pong]), 10_000n));
  });
  link.start();
  assert.ok(link.ready);
  link.lease = true;
  link.ping();
  link.input('move 1 2');
  assert.deepEqual(heard.map(b => [...b.subarray(0, 2)]), [[uac.messages.ping, 0], [uac.messages.ping, 1], [uac.messages.input, 0]]);
  assert.deepEqual(heard[2]!.subarray(17), Buffer.from('\xffmove 1 2', 'latin1'));

  // The lock screen: asked for only once the helper says it may be used, confirmed for each picture, typed on by its id.
  const { ping, refused, lock, seen, closed, input } = uac.messages;
  const say = (...body: (Buffer | string)[]) => link.receive(channel!.seal(Buffer.concat(body.map(b => Buffer.from(b as string))), 10_000n));
  const id = Buffer.alloc(16, 7);
  heard.length = 0;
  say(Buffer.of(refused), Buffer.alloc(16), Buffer.of(uac.lockNotice | 1));
  link.ping();
  say(Buffer.of(lock), id, 'picture');
  assert.deepEqual([link.lock?.id, link.lock?.picture.toString()], [id, 'picture']);
  link.input('down 49', id);
  assert.deepEqual(heard.map(b => [...b.subarray(0, 2)]), [[ping, uac.lockPing], [seen, 7], [input, 7]]);
  say(Buffer.of(closed), id, Buffer.of(0));
  say(Buffer.of(refused), Buffer.alloc(16), Buffer.of(uac.lockNotice));
  link.ping();
  assert.ok(!link.lock);
  assert.deepEqual([...heard.at(-1)!], [ping, 1]);
});
