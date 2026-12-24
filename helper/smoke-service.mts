// Run only on an elevated, disposable Windows runner: it installs a SYSTEM service and moves the mouse pointer.
//
// Installs the helper the way Remote Connect does (installer-level.ps1), then talks to it with the server's own code
// (uac.ts) over the real pipe: enrollment key, link, lease, input, replay, forgery and removal.
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { generateUacKeyPair } from '../../dashboard/server/uac-channel.ts';

assert.equal(process.platform, 'win32');
const [binaryArgument] = process.argv.slice(2);
assert.ok(binaryArgument, 'provide the path to the helper binary built from the trusted runner checkout');
// The server's modules read their settings when they load.
process.env.REMOTE_AUTH_FILE = join(mkdtempSync(join(tmpdir(), 'remote-uac-smoke-')), 'auth.json');
const { UacLink } = await import('../../dashboard/server/uac.ts');

const binary = resolve(binaryArgument);
const helperDir = join(process.env.ProgramFiles!, 'Remote UAC Helper');
const setupDir = join(process.env.ProgramFiles!, 'Remote UAC Setup');
assert.ok(!existsSync(helperDir), 'the runner must have no existing helper installation');
const powershell = join(process.env.SystemRoot!, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
const smokePipe = fileURLToPath(new URL('smoke-pipe.ps1', import.meta.url));
const psArgs = ['-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass'];
const keys = generateUacKeyPair();
const device = '00112233445566778899aabbccddeeff';
const wait = (ms: number) => new Promise(done => setTimeout(done, ms));
const run = (command: string, env = {}) => execFileSync(powershell, [...psArgs, '-Command', command], {
  encoding: 'utf8', env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'inherit'], windowsHide: true, timeout: 30_000,
}).trim();

/** Runs installer-level.ps1 as Remote Connect does (vdd.rs script_arguments), without the prompt: this is elevated. */
function elevated(verb: 'uac-install' | 'uac-remove', source: string[] = []) {
  const path = Buffer.from(source.join('\n'), 'utf16le').toString('base64');
  const script = readFileSync(new URL('../installer-level.ps1', import.meta.url), 'utf8').split(/\r?\n/).map(line => line.trim())
    .filter(line => line && !line.startsWith('#')).join('\n');
  const text = `$verb='${verb}';$src=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('${path}'))\n${script}\n`;
  // No pipes: the window with the code would keep them open.
  const done = spawnSync(powershell, ['-NoLogo', '-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(text, 'utf16le').toString('base64')],
    { stdio: 'ignore', windowsHide: true, timeout: 120_000 });
  return done.status;
}

type Pipe = { ask(record: Buffer): Promise<Buffer | undefined>; tell(record: Buffer): void; cursor(): Promise<[number, number]> };
async function withPipe(use: (pipe: Pipe) => Promise<void>) {
  const child = spawn(powershell, [...psArgs, '-File', smokePipe], { stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true });
  const timer = setTimeout(() => child.kill(), 40_000);
  const exited = new Promise<void>(done => child.once('close', () => done()));
  const stdout = createInterface({ input: child.stdout, crlfDelay: Infinity });
  const lines = stdout[Symbol.asyncIterator]();
  const reply = async (line: string) => {
    child.stdin.write(line + '\n');
    const { value } = await lines.next();
    if (typeof value !== 'string') throw new Error('pipe client exited without a reply');
    return value;
  };
  try {
    assert.equal((await lines.next()).value, 'ready');
    await use({
      ask: async record => {
        const value = await reply(record.toString('base64'));
        return value === 'closed' ? undefined : Buffer.from(value, 'base64');
      },
      tell: record => { child.stdin.write(`tell ${record.toString('base64')}\n`); },
      cursor: async () => {
        const [x, y] = (await reply('cursor')).split(' ').map(Number);
        assert.ok(Number.isInteger(x) && Number.isInteger(y), 'the pointer has a position');
        return [x!, y!];
      },
    });
  } finally {
    child.stdin.end();
    stdout.close();
    await exited;
    clearTimeout(timer);
  }
}

/** The server's side of a link over this pipe. Every record it sends is answered with one, except input. */
function connect(pipe: Pipe, pin: Buffer) {
  const state = { lease: false, input: false, sent: [] as Buffer[], closed: false };
  let queue = Promise.resolve();
  const link = new UacLink(device, { secret: keys.secret, helper: pin }, record => {
    const quiet = state.input;
    state.sent.push(record);
    queue = queue.then(async () => {
      if (quiet) return pipe.tell(record);
      const answer = await pipe.ask(record);
      if (answer) link.receive(answer); else state.closed = true;
    });
  }, { lease: () => state.lease, ready() {}, prompt() {}, closed() {} });
  // Answers cause more records, so once is not enough.
  const settled = async () => { for (let last; last !== queue;) await (last = queue); };
  const lease = async (on: boolean) => { state.lease = on; link.tick(); await settled(); };
  const input = (line: string) => { state.input = true; try { link.input(line); } finally { state.input = false; } };
  return { link, state, settled, lease, input };
}

function verifyFileSecurity(path: string) {
  run(`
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
  `, { REMOTE_SMOKE_ACL_PATH: path });
}

let removed: number | null;
try {
  const digest = createHash('sha256').update(readFileSync(binary)).digest('hex');
  const server = keys.publicKey.toString('hex');
  assert.equal(elevated('uac-install', [binary, '0'.repeat(64), device, server]), 4, 'another program is refused');
  assert.ok(!existsSync(helperDir) && !existsSync(setupDir), 'and leaves nothing');
  assert.equal(elevated('uac-install', [binary, digest, device, server]), 0);
  assert.ok(!existsSync(setupDir), 'the temporary copy is gone');
  for (const path of [helperDir, join(helperDir, 'remote-uac-helper.exe'), join(helperDir, 'enrollment.bin')]) verifyFileSecurity(path);
  console.log('Installed by the elevated script.');

  let pin!: Buffer;
  await withPipe(async pipe => {
    const answer = await pipe.ask(Buffer.from('RUK1'));
    assert.ok(answer?.length === 36 && answer.subarray(0, 4).toString() === 'RUK1');
    pin = answer.subarray(4);
    const { link, state, settled, lease, input } = connect(pipe, pin);
    link.start();
    await settled();
    assert.ok(link.ready, 'the worker in the console session answers the server');
    console.log('Linked with the worker in the console session.');

    await lease(true);
    const places: [number, number][] = [];
    for (const at of [2500, 7500]) {
      input(`move ${at} ${at}`);
      await wait(300);
      places.push(await pipe.cursor());
    }
    assert.ok(places[1]![0] > places[0]![0] && places[1]![1] > places[0]![1], `input under a lease moves the pointer: ${places.join(' then ')}`);
    await lease(false);
    console.log('Input under a lease reached the desktop.');

    assert.equal(await pipe.ask(state.sent[1]!), undefined, 'a replay must close the pipe');
  });
  await withPipe(async pipe => {
    const { link, state, settled } = connect({ ...pipe, ask: record => {
      // Everything after the clear challenge is sealed.
      if (record.length > 20) record.writeUInt8(record.readUInt8(record.length - 1) ^ 1, record.length - 1);
      return pipe.ask(record);
    } }, pin);
    link.start();
    await settled();
    assert.ok(state.closed && !link.ready, 'a forged record must close the pipe');
  });
  run(`& '${smokePipe.replaceAll("'", "''")}' -CheckAcl`);

  // EnableLUA 0 means Windows shows no prompt at all, and changing it takes a restart.
  const lua = run("(Get-ItemProperty 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System').EnableLUA");
  console.log(`NOT TESTED: a real permission prompt. EnableLUA is ${lua || 'not set'} here, and this job already runs elevated, so Windows asks nothing.`);
} finally {
  keys.secret.fill(0);
  // The window with the code is still open here, as it can be when someone changes their mind.
  removed = elevated('uac-remove');
}
assert.equal(removed, 0, 'removal');
assert.ok(!existsSync(helperDir) && !existsSync(setupDir), 'removal leaves no folder');
run("if (Get-Service RemoteUacHelper -ErrorAction SilentlyContinue) { throw 'service remains after removal' }; if (Get-Process remote-uac-helper -ErrorAction SilentlyContinue) { throw 'process remains after removal' }");
console.log('Install, link, input, replay, forgery, pipe ACL and removal passed.');
