# Used by smoke-service.mts on an isolated Windows runner. No UI or elevation requests.
param([switch] $CheckAcl)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

public static class RemotePipeSmoke {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafePipeHandle CreateFile(
         string path, uint access, uint share, IntPtr security, uint disposition, uint flags, IntPtr template);

    public static SafePipeHandle Open(string path, uint access, out int error) {
        // SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION permits identification only.
        var handle = CreateFile(path, access, 0, IntPtr.Zero, 3, 0x110000, IntPtr.Zero);
        error = Marshal.GetLastWin32Error();
        return handle;
    }
}
'@

$name = '\\.\pipe\Remote.Uac.v1'
$errorCode = 0

if ($CheckAcl) {
    # FILE_APPEND_DATA is also FILE_CREATE_PIPE_INSTANCE. Requesting it must fail even with the logon SID.
    $handle = [RemotePipeSmoke]::Open($name, 0x100187, [ref] $errorCode)
    try {
        if (-not $handle.IsInvalid -or $errorCode -ne 5) { throw "Unexpected pipe ACL result ($errorCode)" }
    } finally { $handle.Dispose() }
    exit 0
}

$wait = [Diagnostics.Stopwatch]::StartNew()
do {
    $handle = [RemotePipeSmoke]::Open($name, 0x100183, [ref] $errorCode)
    if (-not $handle.IsInvalid) { break }
    $handle.Dispose()
    Start-Sleep -Milliseconds 100
} while ($wait.ElapsedMilliseconds -lt 7000)
if ($handle.IsInvalid) { throw "The helper pipe did not become ready for the runner console logon ($errorCode)" }

$pipe = [IO.Pipes.NamedPipeClientStream]::new([IO.Pipes.PipeDirection]::InOut, $false, $true, $handle)
try {
    $pipe.ReadMode = [IO.Pipes.PipeTransmissionMode]::Message
    [Console]::WriteLine('ready')
    $buffer = [byte[]]::new(524389)
    while ($null -ne ($line = [Console]::ReadLine())) {
        $data = [Convert]::FromBase64String($line)
        try {
            $pipe.Write($data, 0, $data.Length)
            $len = $pipe.Read($buffer, 0, $buffer.Length)
            if ($len -eq 0) { [Console]::WriteLine('closed'); break }
            if (-not $pipe.IsMessageComplete) { throw 'fragmented helper reply' }
            [Console]::WriteLine([Convert]::ToBase64String($buffer, 0, $len))
        } catch [IO.IOException] {
            [Console]::WriteLine('closed')
            break
        }
    }
} finally { $pipe.Dispose() }
