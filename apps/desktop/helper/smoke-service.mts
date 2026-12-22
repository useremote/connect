// Run only on an elevated, disposable Windows runner. The service is health-only.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { generateUacKeyPair } from '../../dashboard/server/uac-channel.ts';
import { createUacHealthProbe } from '../../dashboard/server/uac-health.ts';

assert.equal(process.platform, 'win32');
const [binaryArgument] = process.argv.slice(2);
assert.ok(binaryArgument, 'provide the path to the helper binary built from the trusted runner checkout');
const binary = resolve(binaryArgument);
const helperDir = join(process.env.ProgramFiles!, 'Remote UAC Helper');
assert.ok(!existsSync(helperDir), 'the runner must have no existing helper installation');
const powershell = join(process.env.SystemRoot!, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
const smokePipe = fileURLToPath(new URL('smoke-pipe.ps1', import.meta.url));
const psArgs = ['-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass'];
const key = generateUacKeyPair();
const device = Buffer.from('00112233445566778899aabbccddeeff', 'ascii');

async function withPipe(run: (exchange: (frame: Buffer) => Promise<Buffer | undefined>) => Promise<void>) {
  const child = spawn(powershell, [...psArgs, '-File', smokePipe], {
    stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true,
  });
  const timer = setTimeout(() => child.kill(), 12_000);
  const exited = new Promise<void>((done) => child.once('close', () => done()));
  const stdout = createInterface({ input: child.stdout, crlfDelay: Infinity });
  const lines = stdout[Symbol.asyncIterator]();
  try {
    assert.equal((await lines.next()).value, 'ready');
    await run(async (frame) => {
      child.stdin.write(`${frame.toString('base64')}\n`);
      const { value } = await lines.next();
      if (typeof value !== 'string') throw new Error('pipe client exited without a reply');
      return value === 'closed' ? undefined : Buffer.from(value, 'base64');
    });
  } finally {
    child.stdin.end();
    stdout.close();
    await exited;
    clearTimeout(timer);
  }
}

function verifyFileSecurity(path: string) {
  execFileSync(powershell, [...psArgs, '-Command', `
    $ErrorActionPreference = 'Stop'
    $acl = Get-Acl -LiteralPath $env:REMOTE_SMOKE_ACL_PATH
    $expected = 'S-1-5-18', 'S-1-5-32-544'
    $owner = $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value
    $aces = @($acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
    if (!$acl.AreAccessRulesProtected -or $owner -notin $expected -or $aces.Count -ne 2) { throw 'unexpected helper ACL' }
    foreach ($sid in $expected) {
      $ace = @($aces | Where-Object { $_.IdentityReference.Value -eq $sid })
      if ($ace.Count -ne 1 -or $ace[0].AccessControlType -ne 'Allow' -or $ace[0].IsInherited -or $ace[0].FileSystemRights -ne 'FullControl') { throw 'unexpected helper ACL entry' }
    }
  `], { env: { ...process.env, REMOTE_SMOKE_ACL_PATH: path }, stdio: 'inherit', windowsHide: true });
}

let enrolled = false;
try {
  const digest = createHash('sha256').update(readFileSync(binary)).digest('hex');
  const out = execFileSync(binary, ['install', device.toString('ascii'), key.publicKey.toString('hex'), digest], {
    encoding: 'utf8', windowsHide: true, timeout: 25_000,
  });
  enrolled = true;
  assert.match(out.trim(), /^[0-9a-f]{64}$/);
  const pin = Buffer.from(out.trim(), 'hex');
  for (const path of [helperDir, join(helperDir, 'remote-uac-helper.exe'), join(helperDir, 'enrollment.bin')]) {
    verifyFileSecurity(path);
  }
  await withPipe(async (exchange) => {
    const probe = createUacHealthProbe(device, key.secret, pin);
    const acceptedPing = probe.ping((await exchange(probe.challenge))!);
    const pong = await exchange(acceptedPing);
    assert.ok(pong);
    assert.deepEqual(probe.verify(pong), { connected: true, adminInput: false });
    assert.equal(await exchange(acceptedPing), undefined, 'a replay must close the pipe');
  });
  await withPipe(async (exchange) => {
    const probe = createUacHealthProbe(device, key.secret, pin);
    const forged = probe.ping((await exchange(probe.challenge))!);
    forged[forged.length - 1] ^= 1;
    assert.equal(await exchange(forged), undefined, 'a forged frame must close the pipe');
  });
  execFileSync(powershell, [...psArgs, '-File', smokePipe, '-CheckAcl'], { stdio: 'inherit', windowsHide: true });
} finally {
  key.secret.fill(0);
  if (enrolled) execFileSync(binary, ['uninstall'], { stdio: 'inherit', windowsHide: true, timeout: 25_000 });
}
assert.ok(!existsSync(helperDir), 'uninstall must remove the protected directory');
execFileSync(powershell, [...psArgs, '-Command', "if (Get-Service RemoteUacHelper -ErrorAction SilentlyContinue) { throw 'service remains after uninstall' }"], { stdio: 'inherit', windowsHide: true });
console.log('Helper enrollment, authenticated health, pipe ACL, forgery, replay, and uninstall passed.');
