param([int]$ProcessId, [string]$ScreenshotPath)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class SolWindowRegion {
  public delegate bool EnumProc(IntPtr h, IntPtr data);
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr data);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern int GetWindowRgn(IntPtr h, IntPtr region);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int attribute, out uint value, int size);
  [DllImport("gdi32.dll")] public static extern IntPtr CreateRectRgn(int left, int top, int right, int bottom);
  [DllImport("gdi32.dll")] public static extern bool PtInRegion(IntPtr region, int x, int y);
  [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
}
'@
$windows = [Collections.Generic.List[object]]::new()
$nativeCorners = [int](Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').CurrentBuildNumber -ge 22000
[void][SolWindowRegion]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
[SolWindowRegion]::EnumWindows({
  param($h, $data)
  $owner = [uint32]0
  [void][SolWindowRegion]::GetWindowThreadProcessId($h, [ref]$owner)
  if ($owner -eq $ProcessId -and [SolWindowRegion]::IsWindowVisible($h)) {
    $rect = [SolWindowRegion+Rect]::new()
    [void][SolWindowRegion]::GetWindowRect($h, [ref]$rect)
    $region = [SolWindowRegion]::CreateRectRgn(0, 0, 0, 0)
    try {
      $kind = [SolWindowRegion]::GetWindowRgn($h, $region)
      $cornerPreference = [uint32]0
      $borderColor = [uint32]0
      $nonClientRendering = [uint32]0
      if ($nativeCorners) {
        [void][SolWindowRegion]::DwmGetWindowAttribute($h, 33, [ref]$cornerPreference, 4)
        [void][SolWindowRegion]::DwmGetWindowAttribute($h, 34, [ref]$borderColor, 4)
      }
      [void][SolWindowRegion]::DwmGetWindowAttribute($h, 1, [ref]$nonClientRendering, 4)
      if ($ScreenshotPath -and $h -eq [SolWindowRegion]::GetForegroundWindow()) {
        Add-Type -AssemblyName System.Drawing
        $bitmap = [System.Drawing.Bitmap]::new($rect.Right - $rect.Left, $rect.Bottom - $rect.Top)
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        try {
          $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
          $bitmap.Save($ScreenshotPath)
        } finally { $graphics.Dispose(); $bitmap.Dispose() }
      }
      $windows.Add(@{ x = $rect.Left; y = $rect.Top; width = $rect.Right - $rect.Left; height = $rect.Bottom - $rect.Top; kind = $kind; nativeCorners = $nativeCorners; cornerPreference = $cornerPreference; borderColor = $borderColor; nonClientRendering = $nonClientRendering; corner = [SolWindowRegion]::PtInRegion($region, 0, 0); bottomLeft = [SolWindowRegion]::PtInRegion($region, 0, $rect.Bottom - $rect.Top - 1); bottomRight = [SolWindowRegion]::PtInRegion($region, $rect.Right - $rect.Left - 1, $rect.Bottom - $rect.Top - 1); center = [SolWindowRegion]::PtInRegion($region, ($rect.Right - $rect.Left) / 2, ($rect.Bottom - $rect.Top) / 2) })
    } finally { [void][SolWindowRegion]::DeleteObject($region) }
  }
  return $true
}, [IntPtr]::Zero) | Out-Null
if ($ScreenshotPath -and !(Test-Path -LiteralPath $ScreenshotPath)) {
  throw 'The test window must be in the foreground for a composed screenshot'
}
ConvertTo-Json -InputObject @($windows) -Compress
