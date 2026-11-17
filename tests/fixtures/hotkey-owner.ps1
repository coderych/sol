param([string]$ReadyPath, [switch]$Probe)
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class SolHotkeyOwner {
  [DllImport("user32.dll", SetLastError=true)] public static extern bool RegisterHotKey(IntPtr h, int id, uint modifiers, uint key);
  [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr h, int id);
}
'@
$registered = [SolHotkeyOwner]::RegisterHotKey([IntPtr]::Zero, 1, 7, 0x79)
if ($Probe) {
  if ($registered) { [void][SolHotkeyOwner]::UnregisterHotKey([IntPtr]::Zero, 1); 'free' } else { 'held' }
  return
}
if (-not $registered) { throw 'F10 shortcut already owned' }
try {
  [System.IO.File]::WriteAllText($ReadyPath, 'held')
  while ($true) { Start-Sleep -Milliseconds 100 }
} finally {
  [void][SolHotkeyOwner]::UnregisterHotKey([IntPtr]::Zero, 1)
}
