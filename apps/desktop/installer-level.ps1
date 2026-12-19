# Writes what people may do on this computer at most (src/level.rs): %ProgramData%\Remote\host-policy.json, or
# removes it for Control, the level without one.
# Runs from Remote or its installer, elevated, as an inline -EncodedCommand of Windows PowerShell from System32, like
# installer-vdd.ps1. Never saved to disk. A line in front sets $verb ('level') and $src (view, control or
# administrative, as base64 of UTF-16 like a path). Only built-in language and .NET calls.
# installer-level.nsh is generated from this file: `cargo test installer_script` checks it, and
# REMOTE_WRITE_INSTALLER_SCRIPT=1 rewrites it.
# Exit codes: 0 done, 3 unsafe folder, 1 anything else.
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
if ($verb -ne 'level') { exit 1 }
Set-Level $src
exit 0
} catch { exit 1 }
