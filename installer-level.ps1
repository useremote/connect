# Writes what people may do on this computer at most (src/level.rs): %ProgramData%\Remote\host-policy.json, or
# removes it for Control, the level without one. Also installs and removes the helper that answers Windows permission
# prompts remotely (helper/, docs/uac.md), which goes with any level below Administrative.
# Compiled into Remote Connect, which runs it hidden after a UAC prompt that names Remote Connect (src/elevation.rs). Never
# saved to disk. A line in front sets $verb and $src, as base64 of UTF-16 like a path:
#   level         view, control or administrative
#   uac-install   four lines: the bundled helper's path, its SHA-256, the device's id and the server's public key
#   uac-remove    nothing
#   uac-lock-on   the bundled helper's SHA-256: allows the lock screen to be used through that helper (docs/uac.md),
#                 once someone at this computer said so in the window the helper shows for it
#   uac-lock-off  nothing
# Only built-in language and .NET calls.
# Exit codes: 0 done, 3 unsafe folder, 4 not the helper of this release, 5 the helper failed, 6 an older helper is
# installed, 7 nobody at this computer said yes, 1 anything else.
$PSModuleAutoloadingPreference = 'None'
$ErrorActionPreference = 'Stop'
try {
function Test-Exists($p) { [IO.File]::Exists($p) -or [IO.Directory]::Exists($p) }
function Test-Link($p) { ([IO.File]::GetAttributes($p) -band [IO.FileAttributes]::ReparsePoint) -ne 0 }
# Deletes a tree without following links: a link is removed itself, never its target.
function Remove-Tree($p) {
  if (-not (Test-Exists $p)) { return }
  $dir = ([IO.File]::GetAttributes($p) -band [IO.FileAttributes]::Directory) -ne 0
  if ($dir -and -not (Test-Link $p)) {
    foreach ($c in [IO.Directory]::GetFileSystemEntries($p)) { Remove-Tree $c }
  }
  if ($dir) { [IO.Directory]::Delete($p) } else { [IO.File]::Delete($p) }
}
# What people may do on this computer at most (src/level.rs). The folder and file are recreated owned by
# Administrators, changeable only by SYSTEM and Administrators, readable by users, and never through a link: anyone
# can create a folder under ProgramData first, so a folder someone else owns is deleted, not re-permissioned.
function Test-AdminOwned($p) {
  $owner = if ([IO.Directory]::Exists($p)) { [IO.Directory]::GetAccessControl($p) } else { [IO.File]::GetAccessControl($p) }
  -not (Test-Link $p) -and $owner.GetOwner([Security.Principal.SecurityIdentifier]).Value -in 'S-1-5-32-544','S-1-5-18'
}
function Set-Level($l) {
  if ($l -notin 'view','control','administrative') { exit 1 }
  $dir = [IO.Path]::Combine([Environment]::GetFolderPath('CommonApplicationData'), 'Remote')
  if ((Test-Exists $dir) -and ((Test-Link $dir) -or [IO.File]::Exists($dir) -or -not (Test-AdminOwned $dir))) { Remove-Tree $dir }
  $sec = [System.Security.AccessControl.DirectorySecurity]::new()
  $sec.SetSecurityDescriptorSddlForm('O:BAG:SYD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)')
  if (Test-Exists $dir) { [IO.Directory]::SetAccessControl($dir, $sec) } else { $null = [IO.Directory]::CreateDirectory($dir, $sec) }
  if (-not (Test-AdminOwned $dir)) { exit 3 }
  $file = [IO.Path]::Combine($dir, 'host-policy.json')
  Remove-Tree $file
  # Control is the default without a file, so a later lower level needs no administrator again (src/level.rs).
  if ($l -eq 'control') { return }
  $fsec = [Security.AccessControl.FileSecurity]::new()
  $fsec.SetSecurityDescriptorSddlForm('O:BAG:SYD:PAI(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;BU)')
  $stream = [IO.FileStream]::new($file,[IO.FileMode]::CreateNew,[Security.AccessControl.FileSystemRights]::Write,[IO.FileShare]::None,4096,[IO.FileOptions]::None,$fsec)
  try {
    $bytes = [Text.Encoding]::UTF8.GetBytes('{"level":"' + $l + '"}')
    $stream.Write($bytes,0,$bytes.Length)
  } finally { $stream.Dispose() }
  if (-not (Test-AdminOwned $dir) -or -not (Test-AdminOwned $file)) { Remove-Tree $file; exit 3 }
}
# The 64-bit Program Files, also from the installer's 32-bit PowerShell. Never from the environment, which the user sets.
$programs = [Microsoft.Win32.Registry]::GetValue('HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion', 'ProgramW6432Dir', $null)
if (-not $programs) { exit 1 }
$helper = [IO.Path]::Combine($programs, 'Remote UAC Helper\remote-uac-helper.exe')
function Start-Helper($exe, $words) {
  $info = [Diagnostics.ProcessStartInfo]::new($exe, $words)
  $info.UseShellExecute = $false
  $info.CreateNoWindow = $true
  $info.WorkingDirectory = [Environment]::SystemDirectory
  [Diagnostics.Process]::Start($info)
}
# Runs a copy of the helper from a folder only administrators can change. What was checked is what runs, and the
# installed copy can be deleted.
function Get-Hash($bytes) { [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes)).Replace('-', '') }
function Invoke-Helper($from, $hash, $words) {
  $bytes = [IO.File]::ReadAllBytes($from)
  if ($hash -and (Get-Hash $bytes) -ne $hash) { exit 4 }
  $dir = [IO.Path]::Combine($programs, 'Remote UAC Setup')
  Remove-Tree $dir
  $sec = [System.Security.AccessControl.DirectorySecurity]::new()
  $sec.SetSecurityDescriptorSddlForm('O:BAG:SYD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)')
  $null = [IO.Directory]::CreateDirectory($dir, $sec)
  if (-not (Test-AdminOwned $dir)) { exit 3 }
  try {
    $exe = [IO.Path]::Combine($dir, 'remote-uac-helper.exe')
    [IO.File]::WriteAllBytes($exe, $bytes)
    $run = Start-Helper $exe $words
    if (-not $run.WaitForExit(60000)) { $run.Kill(); $run.WaitForExit(); exit 5 }
    if ($run.ExitCode -ne 0) { exit 5 }
  } finally {
    # Windows can hold a program for a moment after it ended.
    for ($i = 0; $i -lt 30; $i++) { try { Remove-Tree $dir; break } catch { [Threading.Thread]::Sleep(100) } }
  }
}
# Whether the lock screen may be used remotely. The helper asks here itself (helper/src/observation.rs), and only
# administrators can write here. It goes with the helper, so installing one never brings an earlier choice back.
# The key is always a new one that users can only read, whatever its parent allows or was there before.
function Test-LockKey($key) {
  $sid = [Security.Principal.SecurityIdentifier]
  $acl = $key.GetAccessControl('Owner,Access')
  if (-not $acl.AreAccessRulesProtected -or $acl.GetOwner($sid).Value -ne 'S-1-5-32-544') { return $false }
  foreach ($rule in $acl.GetAccessRules($true, $true, $sid)) {
    $reads = $rule.IdentityReference.Value -eq 'S-1-5-32-545' -and $rule.RegistryRights -eq 'ReadKey'
    if (-not $reads -and $rule.IdentityReference.Value -notin 'S-1-5-18','S-1-5-32-544') { return $false }
  }
  $true
}
function Set-LockScreen($on) {
  $path = 'SOFTWARE\Remote UAC Helper'
  $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64')
  try {
    $machine.DeleteSubKeyTree($path, $false)
    if (-not $on) { return }
    $sec = [Security.AccessControl.RegistrySecurity]::new()
    $sec.SetSecurityDescriptorSddlForm('O:BAG:SYD:PAI(A;CI;KA;;;SY)(A;CI;KA;;;BA)(A;CI;KR;;;BU)')
    $key = $machine.CreateSubKey($path, 'ReadWriteSubTree', $sec)
    try {
      $safe = Test-LockKey $key
      if ($safe) { $key.SetValue('LockScreen', 1, 'DWord') }
    } finally { $key.Dispose() }
    if (-not $safe) { $machine.DeleteSubKeyTree($path, $false); exit 3 }
  } finally { $machine.Dispose() }
}
function Remove-Helper {
  Set-LockScreen $false
  if (-not (Test-Exists $helper)) {
    # Without its program, for example in quarantine, the service and its key can still be there.
    $run = Start-Helper ([IO.Path]::Combine([Environment]::SystemDirectory, 'sc.exe')) 'delete RemoteUacHelper'
    $null = $run.WaitForExit(10000)
    Remove-Tree ([IO.Path]::GetDirectoryName($helper))
    return
  }
  # The window with the code runs from the installed copy, which Windows doesn't delete while it is open.
  foreach ($p in [Diagnostics.Process]::GetProcessesByName('remote-uac-helper')) {
    try { if ($p.MainWindowHandle -ne [IntPtr]::Zero) { $p.Kill(); $null = $p.WaitForExit(5000) } } catch {}
  }
  Invoke-Helper $helper '' 'uninstall'
}
if ($verb -eq 'level') {
  Set-Level $src
  if ($src -ne 'administrative') { Remove-Helper }
} elseif ($verb -eq 'uac-install') {
  $path, $hash, $device, $key = $src -split "`n"
  if ($hash -notmatch '^[0-9a-f]{64}\z' -or $device -notmatch '^[0-9a-f]{32}\z' -or $key -notmatch '^[0-9a-f]{64}\z') { exit 1 }
  Remove-Helper
  Invoke-Helper $path $hash "install $device $key $hash"
  $null = Start-Helper $helper 'code'
} elseif ($verb -eq 'uac-remove') { Remove-Helper
} elseif ($verb -eq 'uac-lock-on') {
  if ($src -notmatch '^[0-9a-f]{64}\z' -or -not [IO.File]::Exists($helper)) { exit 1 }
  # A helper from before this couldn't do it. It is replaced only with the owner's code, as when it was installed.
  if ((Get-Hash ([IO.File]::ReadAllBytes($helper))) -ne $src) { exit 6 }
  # Whoever answers permission prompts remotely may have approved this one. Nobody can answer the helper's question
  # from elsewhere (helper/src/confirm.rs), and it ends by itself after a minute.
  $run = Start-Helper $helper 'allow-lock'
  # Still there after that, it waits for the computer to be unlocked to put the desktop back, so it isn't ended here.
  # Its answer no longer counts: only the line below turns this on.
  if (-not $run.WaitForExit(90000)) { exit 5 }
  if ($run.ExitCode -eq 2) { exit 7 }
  if ($run.ExitCode -ne 0) { exit 5 }
  Set-LockScreen $true
} elseif ($verb -eq 'uac-lock-off') { Set-LockScreen $false } else { exit 1 }
exit 0
} catch { exit 1 }
