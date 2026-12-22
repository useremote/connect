import { createUacPeer, newUacContextId, type UacChannel } from './uac-channel.ts';

const prefix = Buffer.from('RUH1');
const lifetime = 5_000n;
const maxU64 = (1n << 64n) - 1n;
const monotonicMs = () => process.hrtime.bigint() / 1_000_000n;

/** One server-side probe per attempt. A health response never grants user or desktop permissions. */
export function createUacHealthProbe(
  device: Buffer, secret: Buffer, helperPin: Buffer, clock = monotonicMs,
) {
  const peer = createUacPeer('server', device, secret, helperPin);
  const challenge = newUacContextId();
  const started = clock();
  let response: UacChannel | undefined;
  let helperTime = 0n;
  let received = false;

  function elapsed() {
    const elapsed = clock() - started;
    if (elapsed < 0n || elapsed >= lifetime) throw new Error('UAC health probe expired');
    return elapsed;
  }

  return {
    challenge: Buffer.concat([prefix, challenge]),
    ping(hello: Buffer): Buffer {
      if (response) throw new Error('UAC health hello already accepted');
      const age = elapsed();
      const body = peer.context(challenge, maxU64).open(hello, 0n);
      if (body.length !== 33 || body[0] !== 1) throw new Error('Invalid UAC health hello');
      helperTime = body.readBigUInt64BE(17);
      const expires = body.readBigUInt64BE(25);
      if (expires !== helperTime + lifetime || expires <= helperTime + age) throw new Error('Invalid UAC health expiry');
      response = peer.context(body.subarray(1, 17), expires);
      return response.seal(Buffer.from([2]), expires);
    },
    verify(pong: Buffer) {
      if (!response || received) throw new Error('Unexpected UAC health response');
      const body = response.open(pong, helperTime + elapsed());
      if (body.length !== 2 || body[0] !== 3 || body[1] !== 0) throw new Error('Invalid UAC health response');
      received = true;
      return { connected: true, adminInput: false } as const;
    },
  };
}
