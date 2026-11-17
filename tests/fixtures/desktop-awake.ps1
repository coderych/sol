param([string]$Directory, [int]$ParentProcessId)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class SolDesktopAwake {
  [DllImport("kernel32.dll", SetLastError=true)]
  public static extern uint SetThreadExecutionState(uint flags);
}
'@
if ([SolDesktopAwake]::SetThreadExecutionState([uint32]2147483651) -eq 0) { throw 'Test desktop activity lease failed' }
try {
  [IO.File]::WriteAllText((Join-Path $Directory 'desktop-awake-ready'), 'ready')
  while (!(Test-Path -LiteralPath (Join-Path $Directory 'desktop-awake-stop')) -and (Get-Process -Id $ParentProcessId -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 100 }
} finally {
  $null = [SolDesktopAwake]::SetThreadExecutionState([uint32]2147483648)
}
