# Installs or removes Virtual Display Driver. Runs from Remote or its installer, elevated, as an
# inline -EncodedCommand of Windows PowerShell from System32. Never saved to disk.
# The installer puts a line in front setting $verb ('install' or 'uninstall') and $src (the bundled copy in the
# per-user install folder, which the signed-in user can write, so nothing is trusted until it is hashed in $dst).
# $src arrives as base64 of UTF-16 and is decoded here, so no path text is ever parsed as PowerShell.
# Only built-in language and .NET calls: no module cmdlets, so nothing loads from the user's PSModulePath.
# installer-vdd.nsh is generated from this file: `cargo test installer_script` checks it, and
# REMOTE_WRITE_INSTALLER_SCRIPT=1 rewrites it.
# Exit codes: 0 done, 3010 done and Windows wants a restart, 2 hash mismatch, 3 unsafe folder or file,
# 4 not 64-bit Windows, 5 pnputil failed, 1 anything else.
$PSModuleAutoloadingPreference = 'None'
$ErrorActionPreference = 'Stop'
try {
# Children (64-bit relaunch, csc, pnputil) get no user-set module path, CLR profiler or runtime overrides.
$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')
foreach ($v in [Environment]::GetEnvironmentVariables().Keys) {
  if ($v -like 'COR_*' -or $v -like 'COMPLUS_*' -or $v -like 'DOTNET_*') { [Environment]::SetEnvironmentVariable($v, $null) }
}
$files = [ordered]@{
  'MttVDD.inf' = '550D211FE481E74DFE3F9D724ED78BE48B3A9113405965D683D9373E8D672F5D'
  'MttVDD.dll' = 'C9CA837F57A98FBD43BC416A7F535A95843626E7759EAF85CF0CD7CE334DBB05'
  'mttvdd.cat' = '08A0093FC9B2E32B287A6F8A77CA4DE0A31830D29FC33D2B13A918DC859468F6'
  'LICENSE' = '18410203392D42D8DAC0AC33A727D04696BB6FFBFF8493975466FA8AEDC2CB27'
}
if (-not [Environment]::Is64BitOperatingSystem) { exit 4 }
if (-not [Environment]::Is64BitProcess) {
  # Started as 32-bit: run the same command again in 64-bit PowerShell, which device installation needs.
  $ps = [IO.Path]::Combine([IO.Path]::GetDirectoryName([Environment]::SystemDirectory), 'Sysnative\WindowsPowerShell\v1.0\powershell.exe')
  # The command's text includes the line the installer added.
  $self = $MyInvocation.MyCommand.ScriptBlock.ToString()
  & $ps -NoLogo -NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($self)))
  exit $LASTEXITCODE
}
$sys = [Environment]::SystemDirectory
$pnputil = [IO.Path]::Combine($sys, 'pnputil.exe')
$dst = [IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'), 'Remote Virtual Display Driver')
$record = [IO.Path]::Combine($dst, 'published.txt')

function Test-Exists($p) { [IO.File]::Exists($p) -or [IO.Directory]::Exists($p) }
function Get-Sha($p) {
  $h = [Security.Cryptography.SHA256]::Create()
  try { [BitConverter]::ToString($h.ComputeHash([IO.File]::ReadAllBytes($p))).Replace('-', '') } finally { $h.Dispose() }
}
# Driver-store copies (oemNN.inf) of the pinned INF.
function Find-Published {
  $inf = [IO.Path]::Combine([Environment]::GetFolderPath('Windows'), 'INF')
  foreach ($f in [IO.Directory]::GetFiles($inf, 'oem*.inf')) {
    if ((Get-Sha $f) -eq $files['MttVDD.inf']) { [IO.Path]::GetFileName($f) }
  }
}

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
# SetupAPI for the device node, user32 to leave the new monitor detached. Compiled into the admin-only folder.
function Import-Native {
  $tmp = [IO.Path]::Combine($dst, 'tmp')
  $null = [IO.Directory]::CreateDirectory($tmp)
  if (Test-Link $tmp) { exit 3 }
  $env:TEMP = $tmp; $env:TMP = $tmp
  $code = @'
using System; using System.Collections.Generic; using System.ComponentModel; using System.Runtime.InteropServices; using System.Text;
public static class RemoteVdd {
  [StructLayout(LayoutKind.Sequential)] public struct Info { public int cb; public Guid Class; public int Inst; public IntPtr R; }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] public struct Dev { public int cb;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Name; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Text;
    public int Flags; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Id; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Key; }
  [DllImport("setupapi.dll", SetLastError = true)] static extern IntPtr SetupDiGetClassDevsW(ref Guid g, IntPtr e, IntPtr w, int f);
  [DllImport("setupapi.dll", SetLastError = true)] static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid g, IntPtr w);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiCreateDeviceInfoW(IntPtr s, string n, ref Guid g, string d, IntPtr w, int f, ref Info i);
  [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiEnumDeviceInfo(IntPtr s, int n, ref Info i);
  [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiGetDeviceRegistryPropertyW(IntPtr s, ref Info i, int p, IntPtr t, byte[] b, int n, IntPtr r);
  [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiSetDeviceRegistryPropertyW(IntPtr s, ref Info i, int p, byte[] b, int n);
  [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiCallClassInstaller(int f, IntPtr s, ref Info i);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool SetupDiGetDeviceInstanceIdW(IntPtr s, ref Info i, StringBuilder b, int n, IntPtr r);
  [DllImport("setupapi.dll")] static extern bool SetupDiDestroyDeviceInfoList(IntPtr s);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevicesW(string d, int n, ref Dev v, int f);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsExW(string d, byte[] m, IntPtr w, int f, IntPtr p);
  static Guid Display = new Guid("4d36e968-e325-11ce-bfc1-08002be10318");
  const string Hwid = "Root\\MttVDD";
  static Info New() { Info i = new Info(); i.cb = Marshal.SizeOf(i); return i; }
  // Instance ids of every Root\MttVDD device node, present or not.
  public static List<string> Find() {
    List<string> found = new List<string>();
    IntPtr s = SetupDiGetClassDevsW(ref Display, IntPtr.Zero, IntPtr.Zero, 0);
    if (s == new IntPtr(-1)) throw new Win32Exception();
    try {
      for (int n = 0; ; n++) {
        Info i = New();
        if (!SetupDiEnumDeviceInfo(s, n, ref i)) break;
        byte[] b = new byte[4096];
        if (!SetupDiGetDeviceRegistryPropertyW(s, ref i, 1, IntPtr.Zero, b, b.Length, IntPtr.Zero)) continue;
        foreach (string h in Encoding.Unicode.GetString(b).Split('\0')) {
          if (!string.Equals(h, Hwid, StringComparison.OrdinalIgnoreCase)) continue;
          StringBuilder id = new StringBuilder(512);
          if (SetupDiGetDeviceInstanceIdW(s, ref i, id, id.Capacity, IntPtr.Zero)) found.Add(id.ToString());
          break;
        }
      }
    } finally { SetupDiDestroyDeviceInfoList(s); }
    return found;
  }
  public static void Create() {
    IntPtr s = SetupDiCreateDeviceInfoList(ref Display, IntPtr.Zero);
    if (s == new IntPtr(-1)) throw new Win32Exception();
    try {
      Info i = New();
      byte[] id = Encoding.Unicode.GetBytes(Hwid + "\0\0");
      if (!SetupDiCreateDeviceInfoW(s, "Display", ref Display, null, IntPtr.Zero, 1, ref i)
        || !SetupDiSetDeviceRegistryPropertyW(s, ref i, 1, id, id.Length)
        || !SetupDiCallClassInstaller(0x19, s, ref i)) throw new Win32Exception();
    } finally { SetupDiDestroyDeviceInfoList(s); }
  }
  // -1 no virtual monitor yet, 0 detached, 1 left on because it is the only display, 2 Windows refused.
  public static int Detach() {
    string vdd = null; bool on = false; int others = 0;
    for (int n = 0; n < 64; n++) {
      Dev d = new Dev(); d.cb = Marshal.SizeOf(d);
      if (!EnumDisplayDevicesW(null, n, ref d, 0)) break;
      bool attached = (d.Flags & 1) != 0;
      if (vdd == null && ((d.Id ?? "").ToLowerInvariant().Contains("mttvdd") || d.Text == "Virtual Display Driver")) { vdd = d.Name; on = attached; }
      else if (attached) others++;
    }
    if (vdd == null) return -1;
    if (!on) return 0;
    if (others == 0) return 1;
    byte[] m = new byte[220];
    BitConverter.GetBytes((short)220).CopyTo(m, 68);
    BitConverter.GetBytes(0x180020).CopyTo(m, 72);
    int r = ChangeDisplaySettingsExW(vdd, m, IntPtr.Zero, 0x10000001, IntPtr.Zero);
    if (r == 0) r = ChangeDisplaySettingsExW(null, null, IntPtr.Zero, 0, IntPtr.Zero);
    return r == 0 ? 0 : 2;
  }
}
'@
  # CodeDom directly rather than Add-Type (a module cmdlet), in memory, temporary files in the admin-only folder.
  $opt = [System.CodeDom.Compiler.CompilerParameters]::new()
  $opt.GenerateInMemory = $true
  $null = $opt.ReferencedAssemblies.Add('System.dll')
  $opt.TempFiles = [System.CodeDom.Compiler.TempFileCollection]::new($tmp, $false)
  $built = [Microsoft.CSharp.CSharpCodeProvider]::new().CompileAssemblyFromSource($opt, $code)
  if ($built.Errors.HasErrors) { exit 1 }
  $script:vdd = $built.CompiledAssembly.GetType('RemoteVdd')
}

if ($verb -eq 'uninstall') {
  if (-not (Test-Exists $dst)) { exit 5 }
  if (Test-Link $dst) { [IO.Directory]::Delete($dst); exit 3 }
  Import-Native
  foreach ($id in $vdd::Find()) { $null = & $pnputil /remove-device $id; if ($LASTEXITCODE -notin 0,3010) { exit 5 } }
  # The package this installer published, as recorded at install; without a record, every copy of the pinned INF.
  $names = @()
  if ([IO.File]::Exists($record) -and -not (Test-Link $record)) {
    $names = @([IO.File]::ReadAllLines($record) | Where-Object { $_ -match '^oem[0-9]{1,5}\.inf$' })
  } else { $names = @(Find-Published) }
  foreach ($n in $names) { $null = & $pnputil /delete-driver $n /uninstall /force; if ($LASTEXITCODE -notin 0,3010) { exit 5 } }
  Remove-Tree $dst
  # The driver's settings, when an administrator owns the folder. Only the file made here: anything else in it stays.
  $configDir = 'C:\VirtualDisplayDriver'
  try {
    if ([IO.Directory]::Exists($configDir) -and -not (Test-Link $configDir) -and
      [IO.Directory]::GetAccessControl($configDir).GetOwner([Security.Principal.SecurityIdentifier]).Value -in 'S-1-5-32-544','S-1-5-18') {
      [IO.File]::Delete([IO.Path]::Combine($configDir, 'vdd_settings.xml'))
      [IO.Directory]::Delete($configDir)
    }
  } catch {}
  exit 0
}
if ($verb -notin 'install','settings') { exit 1 }

# A fresh folder that only SYSTEM and Administrators can change.
$acl = [System.Security.AccessControl.DirectorySecurity]::new()
$acl.SetSecurityDescriptorSddlForm('O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)')
function Initialize-Settings {
# Give interactive users write access only to a newly provisioned XML file.
# Existing installations and custom driver settings retain their permissions.
$configDir = 'C:\VirtualDisplayDriver'
if (-not (Test-Exists $configDir)) {
  $null = [IO.Directory]::CreateDirectory($configDir, $acl)
}
$config = [IO.Path]::Combine($configDir, 'vdd_settings.xml')
if (-not (Test-Exists $config)) {
  if ((Test-Link $configDir) -or [IO.Directory]::GetAccessControl($configDir).GetOwner([Security.Principal.SecurityIdentifier]).Value -notin 'S-1-5-32-544','S-1-5-18') { exit 3 }
  $permissions = [Security.AccessControl.FileSecurity]::new()
  $permissions.SetSecurityDescriptorSddlForm('O:BAG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;BU)(A;;FRFW;;;IU)')
  $stream = [IO.FileStream]::new($config,[IO.FileMode]::CreateNew,[Security.AccessControl.FileSystemRights]::Write,[IO.FileShare]::None,4096,[IO.FileOptions]::None,$permissions)
  try {
    $xml = '<vdd_settings><monitors><count>1</count></monitors><gpu><friendlyname>default</friendlyname></gpu><global><g_refresh_rate>60</g_refresh_rate><g_refresh_rate>120</g_refresh_rate><g_refresh_rate>144</g_refresh_rate></global><resolutions>'
    foreach ($size in @('1920,1080','2560,1440','3840,2160')) {
      $w,$h = $size.Split(',')
      $xml += "<resolution><width>$w</width><height>$h</height><refresh_rate>60</refresh_rate></resolution>"
    }
    $bytes = [Text.Encoding]::UTF8.GetBytes($xml + '</resolutions></vdd_settings>')
    $stream.Write($bytes,0,$bytes.Length)
  } finally { $stream.Dispose() }
}

}
if ($verb -eq 'settings') { Initialize-Settings; exit 0 }
Remove-Tree $dst
$null = [IO.Directory]::CreateDirectory($dst, $acl)
$owner = [IO.Directory]::GetAccessControl($dst).GetOwner([Security.Principal.SecurityIdentifier]).Value
if ((Test-Link $dst) -or ($owner -ne 'S-1-5-32-544' -and $owner -ne 'S-1-5-18')) { exit 3 }
foreach ($n in $files.Keys) {
  $from = [IO.Path]::Combine($src, $n)
  if (Test-Link $from) { Remove-Tree $dst; exit 3 }
  [IO.File]::WriteAllBytes([IO.Path]::Combine($dst, $n), [IO.File]::ReadAllBytes($from))
}
# Hash the copies Windows will read, not the user-writable originals.
foreach ($n in $files.Keys) {
  $p = [IO.Path]::Combine($dst, $n)
  if ((Test-Link $p) -or (Get-Sha $p) -ne $files[$n]) { Remove-Tree $dst; exit 2 }
}

Initialize-Settings

Import-Native
$created = $false
$before = @(Find-Published)
if ($vdd::Find().Count -eq 0) { $vdd::Create(); $created = $true }
$null = & $pnputil /add-driver ([IO.Path]::Combine($dst, 'MttVDD.inf')) /install
$rc = $LASTEXITCODE
if ($rc -ne 0 -and $rc -ne 3010 -and $rc -ne 259) {
  if ($created) { foreach ($id in $vdd::Find()) { $null = & $pnputil /remove-device $id } }
  exit 5
}
# Record the package published now, so uninstalling removes that one. An already-published identical package
# (a reinstall) is recorded too, since pnputil reuses it.
$after = @(Find-Published)
$new = @($after | Where-Object { $before -notcontains $_ })
if ($new.Count -eq 0) { $new = $after }
[IO.File]::WriteAllLines($record, [string[]]$new)
# Windows may extend the desktop onto the new monitor. Detach it, so installing adds no screen.
# Up to 30 seconds for the monitor to appear, then 5 more in case Windows attaches it late.
$left = 30
while ($left-- -gt 0) {
  [Threading.Thread]::Sleep(1000)
  if ($vdd::Detach() -ge 0 -and $left -gt 5) { $left = 5 }
}
try { Remove-Tree ([IO.Path]::Combine($dst, 'tmp')) } catch {}
if ($rc -eq 3010) { exit 3010 }
exit 0
} catch { exit 1 }
