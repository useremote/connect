// The server's end of the permission prompt channel, for the tests in this folder only: records as Remote Server makes
// them, and enough of its conversation with the helper to open the link, hold the lease and send input. The records are
// tested against protocol/uac-channel.json, like the helper's and the dashboard's own.
import {
  createCipheriv, createDecipheriv, createPrivateKey, createPublicKey,
  diffieHellman, generateKeyPairSync, hkdfSync, randomBytes,
} from 'node:crypto';
import { readFileSync } from 'node:fs';

const magic = Buffer.from('RUA1');
const label = Buffer.from('Remote UAC record v1\0');
const x25519Spki = Buffer.from('302a300506032b656e032100', 'hex');
const x25519Pkcs8 = Buffer.from('302e020100300506032b656e04220420', 'hex');
const headerSize = 85;
const tagSize = 16;
const nonce = Buffer.alloc(12);
const maxU64 = (1n << 64n) - 1n;
const directions = { helper: 1, server: 2 } as const;

export const MAX_UAC_PAYLOAD = 512 * 1024;
export const MAX_UAC_FRAME = headerSize + MAX_UAC_PAYLOAD + tagSize;

type Role = keyof typeof directions;

function fixedSize(bytes: Buffer, count: number): Buffer {
  if (bytes.length !== count) throw new Error('Invalid UAC channel parameter');
  return bytes;
}

export function generateUacKeyPair() {
  const { privateKey, publicKey } = generateKeyPairSync('x25519');
  const privateKeyInfo = privateKey.export({ type: 'pkcs8', format: 'der' });
  try {
    return {
      secret: Buffer.from(privateKeyInfo.subarray(-32)),
      publicKey: Buffer.from(publicKey.export({ type: 'spki', format: 'der' }).subarray(-32)),
    };
  } finally {
    privateKeyInfo.fill(0);
  }
}

export function newUacContextId(): Buffer {
  return randomBytes(16);
}

export interface UacChannel {
  seal(payload: Buffer, expires: bigint): Buffer;
  open(frame: Buffer, now: bigint): Buffer;
}

/** Each endpoint supplies its installed key and the other endpoint's enrollment pin. */
export function createUacPeer(role: Role, device: Buffer, secret: Buffer, pin: Buffer) {
  const deviceId = Buffer.from(fixedSize(device, 32));
  const privateKeyInfo = Buffer.concat([x25519Pkcs8, fixedSize(secret, 32)]);
  let privateKey;
  try {
    privateKey = createPrivateKey({ key: privateKeyInfo, format: 'der', type: 'pkcs8' });
  } finally {
    privateKeyInfo.fill(0);
  }
  const publicKey = createPublicKey(privateKey).export({ format: 'der', type: 'spki' }).subarray(-32);
  if (publicKey.equals(fixedSize(pin, 32))) throw new Error('Invalid UAC peer key');
  const pinnedKey = createPublicKey({ key: Buffer.concat([x25519Spki, pin]), format: 'der', type: 'spki' });
  const shared = diffieHellman({ privateKey, publicKey: pinnedKey });
  if (shared.equals(Buffer.alloc(32))) throw new Error('Invalid UAC peer key');
  const outgoing = directions[role];
  const incoming = role === 'server' ? directions.helper : directions.server;
  const [helperPublic, serverPublic] = role === 'helper' ? [publicKey, pin] : [pin, publicKey];
  const infoPrefix = Buffer.concat([label, helperPublic, serverPublic]);

  function derive(header: Buffer): Buffer {
    return Buffer.from(hkdfSync('sha256', shared, header.subarray(69, 85), Buffer.concat([infoPrefix, header]), 32));
  }

  // Allocate once per handshake, prompt or lease. Never reset counters in an existing context.
  function context(id: Buffer, deadline: bigint): UacChannel {
    const contextId = Buffer.from(fixedSize(id, 16));
    if (deadline <= 0n || deadline > maxU64) throw new Error('Invalid UAC channel deadline');
    let sent = 0n;
    let received = 0n;

    return {
      seal(payload, expires) {
        if (payload.length > MAX_UAC_PAYLOAD) throw new Error('Invalid UAC frame size');
        if (expires <= 0n || expires > deadline) throw new Error('Invalid UAC frame expiry');
        if (sent === maxU64) throw new Error('UAC sequence exhausted');
        const header = Buffer.alloc(headerSize);
        magic.copy(header);
        header[4] = outgoing;
        deviceId.copy(header, 5);
        contextId.copy(header, 37);
        header.writeBigUInt64BE(sent + 1n, 53);
        header.writeBigUInt64BE(expires, 61);
        randomBytes(16).copy(header, 69);
        const key = derive(header);
        try {
          const cipher = createCipheriv('aes-256-gcm', key, nonce, { authTagLength: tagSize });
          cipher.setAAD(header);
          const frame = Buffer.concat([header, cipher.update(payload), cipher.final(), cipher.getAuthTag()]);
          sent++;
          return frame;
        } finally {
          key.fill(0);
        }
      },
      open(frame, now) {
        if (frame.length < headerSize + tagSize || frame.length > MAX_UAC_FRAME) throw new Error('Invalid UAC frame size');
        const header = frame.subarray(0, headerSize);
        if (!header.subarray(0, 4).equals(magic) || header[4] !== incoming ||
          !header.subarray(5, 37).equals(deviceId) || !header.subarray(37, 53).equals(contextId)) {
          throw new Error('Wrong UAC frame context');
        }
        const sequence = header.readBigUInt64BE(53);
        if (sequence !== received + 1n) throw new Error('Wrong UAC frame sequence');
        const expires = header.readBigUInt64BE(61);
        if (now < 0n || expires <= now || expires > deadline) throw new Error('Expired UAC frame');
        const key = derive(header);
        try {
          const decipher = createDecipheriv('aes-256-gcm', key, nonce, { authTagLength: tagSize });
          decipher.setAAD(header);
          decipher.setAuthTag(frame.subarray(-tagSize));
          const plaintext = decipher.update(frame.subarray(headerSize, -tagSize));
          try {
            decipher.final();
          } catch (error) {
            plaintext.fill(0);
            throw error;
          }
          received = sequence;
          return plaintext;
        } finally {
          key.fill(0);
        }
      },
    };
  }

  return { context };
}

const { uac } = JSON.parse(readFileSync(new URL('../protocol/protocol.json', import.meta.url), 'utf8'));
const OP: Record<string, number> = uac.messages;
/** How long a record of ours counts, measured from a time the helper's clock has already passed. */
const OURS_MS = 3_000n;
const never = maxU64;

/** One conversation with one helper. A record it can't accept throws. */
export class UacLink {
  ready = false;
  /** Whether an Administrative session runs, whose input the helper may take. */
  lease = false;
  /** Whether the helper said that the lock screen may be used. Only then is it asked for, like Remote Server does. */
  lockAllowed = false;
  /** The newest picture of the lock screen, while there is one. */
  lock?: { id: Buffer; picture: Buffer; pictures: number };
  #peer;
  #send;
  #challenge?: UacChannel;
  #channel?: UacChannel;
  #asked = 0;
  /** When each ping without a pong yet left. */
  #pings: number[] = [];
  /** The helper's clock: at `at` of ours it had passed `low`, and at `from` it had not passed it yet. */
  #clock = { low: 0n, at: 0, from: 0 };

  /** `send` hears whether the helper answers the record: it doesn't answer input and confirmed pictures. */
  constructor(device: string, keys: { secret: Buffer; helper: Buffer }, send: (record: Buffer, answered: boolean) => void) {
    this.#peer = createUacPeer('server', Buffer.from(device, 'ascii'), keys.secret, keys.helper);
    this.#send = send;
  }

  start() {
    const id = newUacContextId();
    this.#challenge = this.#peer.context(id, never);
    this.#asked = performance.now();
    this.#send(Buffer.concat([Buffer.from(uac.challenge), id]), true);
  }

  ping() {
    this.#pings.push(performance.now());
    this.#seal(OP.ping!, Buffer.of(!this.lease ? 0 : this.lockAllowed ? uac.lockPing : 1));
  }

  /** One input line for the desktop, or for the lock screen `id`, on the primary display. */
  input(line: string, id: Buffer = Buffer.alloc(16)) {
    this.#seal(OP.input!, id, Buffer.of(255), Buffer.from(line));
  }

  receive(record: Buffer) {
    const now = performance.now();
    if (this.#challenge) {
      const body = this.#challenge.open(record, 0n);
      if (body.length !== 25 || body[0] !== OP.hello) throw new Error('Unexpected hello');
      this.#clock = { low: body.readBigUInt64BE(17), at: now, from: this.#asked };
      this.#channel = this.#peer.context(body.subarray(1, 17), never);
      this.#challenge = undefined;
      return this.ping();
    }
    const body = this.#channel!.open(record, this.#helperTime(this.#clock.from));
    const id = body.subarray(1, 17);
    if (body[0] === OP.refused && id.equals(Buffer.alloc(16)) && body[17]! >= uac.lockNotice) {
      this.lockAllowed = (body[17]! & 1) === 1;
    } else if (body[0] === OP.lock) {
      this.lock = { id: Buffer.from(id), picture: Buffer.from(body.subarray(17)), pictures: (this.lock?.pictures ?? 0) + 1 };
      this.#seal(OP.seen!, id);
    } else if (body[0] === OP.closed && this.lock?.id.equals(id)) this.lock = undefined;
    // A prompt on screen is news these tests have no use for.
    if (body[0] !== OP.pong) return;
    const from = this.#pings.shift();
    if (from === undefined || body.length !== 9) throw new Error('Unexpected pong');
    this.#clock = { low: body.readBigUInt64BE(1), at: now, from };
    this.ready = true;
  }

  #seal(op: number, ...body: Buffer[]) {
    const record = this.#channel!.seal(Buffer.concat([Buffer.of(op), ...body]), this.#helperTime(this.#clock.at) + OURS_MS);
    this.#send(record, op !== OP.input && op !== OP.seen);
  }

  /** The helper's clock now, counted from the last sample's arrival (the earliest it can be) or its request (the latest). */
  #helperTime(since: number) {
    return this.#clock.low + BigInt(Math.floor(performance.now() - since));
  }
}
