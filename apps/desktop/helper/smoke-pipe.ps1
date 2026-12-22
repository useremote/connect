# Used by smoke-service.mts on an isolated Windows runner. No UI or elevation requests.
# Each input line is a record in base64, answered with the helper's next record or "closed". With "tell " in front it
# has no answer, and "cursor" asks where the mouse pointer is.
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

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafePipeHandle CreateNamedPipeW(
         string name, uint open, uint mode, uint instances, uint output, uint input, uint timeout, IntPtr security);

    // Asks for a message pipe in both directions, like the helper's. The error, or 0 when Windows allowed it.
    public static int SecondInstance(string name) {
        using (var handle = CreateNamedPipeW(name, 3, 6, 1, 4096, 4096, 0, IntPtr.Zero)) {
            var error = Marshal.GetLastWin32Error();
            return handle.IsInvalid ? error : 0;
        }
    }

    [DllImport("user32.dll")]
    private static extern bool GetCursorPos(out long point);

    public static string Cursor() {
        long point;
        return GetCursorPos(out point) ? (int)(point & 0xffffffff) + " " + (int)(point >> 32) : "unknown";
    }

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

$wait = [Diagnostics.Stopwatch]::StartNew()
do {
    $handle = [RemotePipeSmoke]::Open($name, 0x100183, [ref] $errorCode)
    if (-not $handle.IsInvalid) { break }
    $handle.Dispose()
    Start-Sleep -Milliseconds 100
} while ($wait.ElapsedMilliseconds -lt 7000)
if ($handle.IsInvalid) { throw "The helper pipe did not become ready for the runner console logon ($errorCode)" }

if ($CheckAcl) {
    # While the pipe is held open, so it exists: another program must not be able to stand in for the helper with an
    # instance of its own. Windows checks that before the instance limit, which would give 231. Opening the pipe with
    # FILE_CREATE_PIPE_INSTANCE proves nothing, because Windows ignores that right there.
    try {
        $errorCode = [RemotePipeSmoke]::SecondInstance($name)
        if ($errorCode -ne 5) { throw "Another instance of the helper's pipe was not refused by its permissions ($errorCode)" }
    } finally { $handle.Dispose() }
    exit 0
}

$pipe = [IO.Pipes.NamedPipeClientStream]::new([IO.Pipes.PipeDirection]::InOut, $false, $true, $handle)
try {
    $pipe.ReadMode = [IO.Pipes.PipeTransmissionMode]::Message
    [Console]::WriteLine('ready')
    $buffer = [byte[]]::new(524389)
    while ($null -ne ($line = [Console]::ReadLine())) {
        if ($line -eq 'cursor') { [Console]::WriteLine([RemotePipeSmoke]::Cursor()); continue }
        $quiet = $line.StartsWith('tell ')
        $data = [Convert]::FromBase64String($line.Substring($(if ($quiet) { 5 } else { 0 })))
        try {
            $pipe.Write($data, 0, $data.Length)
            if ($quiet) { continue }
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
