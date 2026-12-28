// Run only on an elevated, disposable Windows runner: it installs a SYSTEM service, moves the mouse pointer and locks the computer.
//
// Installs the helper the way Remote Connect does (installer-level.ps1), then talks to it as the server does
// (uac-peer.mts) over the real pipe: enrollment key, link, lease, input, replay, forgery, the lock screen and removal.
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { generateUacKeyPair, UacLink } from './uac-peer.mts';

assert.equal(process.platform, 'win32');
const [binaryArgument] = process.argv.slice(2);
assert.ok(binaryArgument, 'provide the path to the helper binary built from the trusted runner checkout');

const binary = resolve(binaryArgument);
const helperDir = join(process.env.ProgramFiles!, 'Remote UAC Helper');
const setupDir = join(process.env.ProgramFiles!, 'Remote UAC Setup');
assert.ok(!existsSync(helperDir), 'the runner must have no existing helper installation');
const powershell = join(process.env.SystemRoot!, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
const smokePipe = fileURLToPath(new URL('smoke-pipe.ps1', import.meta.url));
const smokeConfirm = fileURLToPath(new URL('smoke-confirm.ps1', import.meta.url));
const psArgs = ['-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass'];
const keys = generateUacKeyPair();
const device = '00112233445566778899aabbccddeeff';
const wait = (ms: number) => new Promise(done => setTimeout(done, ms));
const run = (command: string, env = {}) => execFileSync(powershell, [...psArgs, '-Command', command], {
  encoding: 'utf8', env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'inherit'], windowsHide: true, timeout: 30_000,
}).trim();

type Verb = 'uac-install' | 'uac-remove' | 'uac-lock-on' | 'uac-lock-off';
/** The arguments that run installer-level.ps1 as Remote Connect does (vdd.rs script_arguments), without the prompt: this is elevated. */
function scriptArguments(verb: Verb, source: string[]) {
  const path = Buffer.from(source.join('\n'), 'utf16le').toString('base64');
  const script = readFileSync(new URL('../installer-level.ps1', import.meta.url), 'utf8').split(/\r?\n/).map(line => line.trim())
    .filter(line => line && !line.startsWith('#')).join('\n');
  const text = `$verb='${verb}';$src=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('${path}'))\n${script}\n`;
  return ['-NoLogo', '-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(text, 'utf16le').toString('base64')];
}
// No pipes: the window with the code would keep them open.
const quietly = { stdio: 'ignore', windowsHide: true, timeout: 120_000 } as const;
const elevated = (verb: Verb, source: string[] = []) => spawnSync(powershell, scriptArguments(verb, source), quietly).status;

type Pipe = { ask(record: Buffer): Promise<Buffer | undefined>; tell(record: Buffer): void; cursor(): Promise<[number, number]> };
async function withPipe(use: (pipe: Pipe) => Promise<void>) {
  const child = spawn(powershell, [...psArgs, '-File', smokePipe], { stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true });
  const timer = setTimeout(() => child.kill(), 120_000);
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
  const state = { sent: [] as Buffer[], closed: false };
  let queue = Promise.resolve();
  const link = new UacLink(device, { secret: keys.secret, helper: pin }, (record, answered) => {
    state.sent.push(record);
    queue = queue.then(async () => {
      if (!answered) return pipe.tell(record);
      const answer = await pipe.ask(record);
      if (answer) link.receive(answer); else state.closed = true;
    });
  });
  // Answers cause more records, so once is not enough.
  const settled = async () => { for (let last; last !== queue;) await (last = queue); };
  const lease = async (on: boolean) => { link.lease = on; link.ping(); await settled(); };
  /** Pings until this is so. What the helper says on its own comes in the place of a pong, whose turn is the next one. */
  const until = async (done: () => boolean, ms: number) => {
    for (const end = Date.now() + ms; !done() && !state.closed && Date.now() < end; await wait(200)) await lease(link.lease);
    return done();
  };
  return { link, state, settled, lease, until, input: (line: string) => link.input(line) };
}

const lockSetting = () => run("(Get-ItemProperty 'HKLM:\\SOFTWARE\\Remote UAC Helper' -ErrorAction SilentlyContinue).LockScreen");
const signInShown = () => execFileSync('tasklist.exe', ['/fi', 'imagename eq LogonUI.exe', '/nh'], { encoding: 'utf8', windowsHide: true }).includes('LogonUI.exe');

/** The lock screen: nothing before an administrator allows it, then pictures while this computer is locked. It stays locked. */
async function lockScreen(pin: Buffer, digest: string) {
  assert.equal(lockSetting(), '', 'an installation never allows it by itself');
  assert.equal(elevated('uac-lock-on', ['0'.repeat(64)]), 6, 'a helper that is not the one of this release');
  assert.equal(lockSetting(), '');
  await withPipe(async pipe => {
    const { link, settled, lease, until } = connect(pipe, pin);
    link.start();
    await settled();
    await lease(true);
    /** Runs the script while the link stays alive, which it does for 5 seconds after a ping. */
    const change = async (verb: Verb, source: string[] = []) => {
      let status: number | null | undefined;
      spawn(powershell, scriptArguments(verb, source), quietly).once('close', code => { status = code; });
      await until(() => status !== undefined, 60_000);
      return status;
    };
    assert.ok(!await until(() => link.lockAllowed, 2000), 'the helper offers nothing without the setting');
    /** Turns it on, and answers the helper's question as someone at the computer would. */
    const allow = async (answer: 'yes' | 'no') => {
      spawn(powershell, [...psArgs, '-File', smokeConfirm, '-Answer', answer], quietly);
      return change('uac-lock-on', [digest]);
    };
    assert.equal(await allow('no'), 7, 'nothing changes without a yes at the computer');
    assert.equal(lockSetting(), '');
    assert.ok(!link.lockAllowed);
    assert.equal(await allow('yes'), 0);
    assert.match(run("(Get-Acl 'HKLM:\\SOFTWARE\\Remote UAC Helper').Sddl"), /^O:BAG:SYD:P(AI)?\(A;CI;KA;;;SY\)\(A;CI;KA;;;BA\)\(A;CI;KR;;;BU\)$/, 'users can only read it');
    assert.ok(await until(() => link.lockAllowed, 5000), 'the helper offers it once it is on');
    assert.equal(await change('uac-lock-off'), 0);
    assert.ok(await until(() => !link.lockAllowed, 5000), 'and says when it is off again');
    assert.equal(await allow('yes'), 0);
    assert.ok(await until(() => link.lockAllowed, 5000));
    console.log('The lock screen setting is off until someone at the computer says yes, and the helper follows it.');

    if (signInShown()) return console.log('NOT TESTED: the lock screen. This computer showed its sign-in screen before it was locked.');
    spawnSync('rundll32.exe', ['user32.dll,LockWorkStation'], quietly);
    for (let i = 0; i < 20 && !signInShown(); i++) await until(() => false, 500);
    if (!signInShown()) return console.log("NOT TESTED: the lock screen. This computer didn't lock.");
    assert.ok(await until(() => !!link.lock, 15_000), 'the lock screen is sent while the computer is locked');
    assert.equal(link.lock!.picture.readUInt16BE(0), 0xffd8, 'as a JPEG');
    console.log(`The lock screen arrived, ${link.lock!.picture.length} bytes.`);
    const { id, pictures } = link.lock!;
    for (const line of ['down 32', 'up 32']) link.input(line, id);
    const changed = await until(() => (link.lock?.pictures ?? 0) > pictures, 8000);
    console.log(changed ? 'Another picture followed a key.' : 'NOT TESTED: a key on the lock screen. No other picture followed it.');
    assert.equal(await change('uac-lock-off'), 0);
    assert.ok(await until(() => !link.lock && !link.lockAllowed, 5000), 'turning it off takes the lock screen away');
    assert.equal(await change('uac-lock-on', [digest]), 5, "the question isn't asked while the computer is locked");
  });
  // So that the removal has something to forget.
  run("$null = New-Item 'HKLM:\\SOFTWARE\\Remote UAC Helper' -Force; $null = New-ItemProperty 'HKLM:\\SOFTWARE\\Remote UAC Helper' LockScreen -Value 1 -PropertyType DWord");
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

  // Last, because nothing here can unlock the computer again.
  await lockScreen(pin, digest);
} finally {
  keys.secret.fill(0);
  // The window with the code is still open here, as it can be when someone changes their mind.
  removed = elevated('uac-remove');
}
assert.equal(removed, 0, 'removal');
assert.ok(!existsSync(helperDir) && !existsSync(setupDir), 'removal leaves no folder');
assert.equal(lockSetting(), '', 'removal forgets the lock screen setting');
run("if (Get-Service RemoteUacHelper -ErrorAction SilentlyContinue) { throw 'service remains after removal' }; if (Get-Process remote-uac-helper -ErrorAction SilentlyContinue) { throw 'process remains after removal' }");
console.log('Install, link, input, replay, forgery, pipe ACL and removal passed.');
