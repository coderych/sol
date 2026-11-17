param([uint32]$TargetProcessId, [string]$Title, [int]$X = 0, [int]$Y = 0, [switch]$Move)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SolRecordWindow {
  public delegate bool EnumProc(IntPtr window, IntPtr data);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr data);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int count);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll", SetLastError=true)] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
  [DllImport("user32.dll", SetLastError=true)] public static extern bool GetWindowDisplayAffinity(IntPtr window, out uint affinity);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr window, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int left, top, right, bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct Point { public int x, y; }
  public static IntPtr Find(uint process, string title) {
    IntPtr found=IntPtr.Zero;
    EnumWindows((window,data)=> {
      uint owner; GetWindowThreadProcessId(window,out owner);
      if(owner!=process)return true;
      var text=new StringBuilder(256); GetWindowText(window,text,text.Capacity);
      if(text.ToString()!=title)return true;
      found=window; return false;
    },IntPtr.Zero);
    return found;
  }
}
'@
$null = [SolRecordWindow]::SetThreadDpiAwarenessContext([IntPtr](-4))
$window = [SolRecordWindow]::Find($TargetProcessId, $Title)
if ($window -eq [IntPtr]::Zero) { throw 'Test recording window was unavailable' }
if ($Move -and ![SolRecordWindow]::SetWindowPos($window, [IntPtr](-1), $X, $Y, 0, 0, 0x51)) { throw 'Test recording window could not be positioned' }
[uint32]$affinity = 0
if (![SolRecordWindow]::GetWindowDisplayAffinity($window, [ref]$affinity)) { throw 'Test recording window affinity was unavailable' }
$rect = [SolRecordWindow+Rect]::new()
if (![SolRecordWindow]::GetWindowRect($window, [ref]$rect)) { throw 'Test recording window rectangle was unavailable' }
$point = [SolRecordWindow+Point]::new()
$point.x = $rect.left + 80; $point.y = $rect.top + 80
@{ affinity=$affinity; visible=[SolRecordWindow]::IsWindowVisible($window); unobscured=([SolRecordWindow]::GetAncestor([SolRecordWindow]::WindowFromPoint($point),2) -eq $window); rect=$rect } | ConvertTo-Json -Compress
