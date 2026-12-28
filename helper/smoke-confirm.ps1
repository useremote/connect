# Run only on a disposable Windows runner (smoke-service.mts). Presses Yes or No in the helper's question about the lock
# screen, as someone at the computer would. Only an administrator can: the question has a desktop of its own.
param([Parameter(Mandatory)][ValidateSet('yes', 'no')][string]$Answer, [string]$Prefix = 'RemoteQuestion')
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
public static class Question {
    [UnmanagedFunctionPointer(CallingConvention.Winapi, CharSet = CharSet.Unicode)] delegate bool Name(string name, IntPtr data);
    delegate bool Window(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern IntPtr GetProcessWindowStation();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDesktopsW(IntPtr station, Name each, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr OpenDesktopW(string name, uint flags, bool inherit, uint access);
    [DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr desktop);
    [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr desktop, Window each, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr window, StringBuilder name, int length);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint message, IntPtr w, IntPtr l);
    /// Whether a question was found and answered. 6 is Yes, 7 is No.
    public static bool Press(string prefix, int id) {
        bool pressed = false;
        // A thread without windows, as SetThreadDesktop wants.
        var thread = new Thread(() => {
            string found = null;
            EnumDesktopsW(GetProcessWindowStation(), (name, _) => { if (name.StartsWith(prefix)) found = name; return true; }, IntPtr.Zero);
            if (found == null) return;
            // Read objects, enumerate, write objects.
            var desktop = OpenDesktopW(found, 0, false, 0x1 | 0x40 | 0x80);
            if (desktop == IntPtr.Zero || !SetThreadDesktop(desktop)) return;
            EnumDesktopWindows(desktop, (window, _) => {
                var name = new StringBuilder(64);
                GetClassNameW(window, name, name.Capacity);
                if (name.ToString() == "#32770" && GetDlgItem(window, id) != IntPtr.Zero) pressed |= PostMessageW(window, 0x111, (IntPtr)id, GetDlgItem(window, id));
                return true;
            }, IntPtr.Zero);
        });
        thread.Start();
        thread.Join();
        return pressed;
    }
}
'@
for ($i = 0; $i -lt 150; $i++) {
  if ([Question]::Press($Prefix, $(if ($Answer -eq 'yes') { 6 } else { 7 }))) { exit 0 }
  Start-Sleep -Milliseconds 200
}
exit 1
