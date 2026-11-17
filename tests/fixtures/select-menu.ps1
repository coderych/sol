param([uint32]$TargetProcessId, [string]$ItemName, [int]$TriggerX = -1, [int]$TriggerY = -1, [switch]$Tray)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class SolMenuProbe {
  [DllImport("user32.dll")]
  public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)]
  public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
  [DllImport("user32.dll")]
  public static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
  [DllImport("user32.dll")]
  public static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")]
  public static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
  [DllImport("user32.dll")]
  public static extern bool GetWindowRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")]
  public static extern IntPtr WindowFromPoint(Point point);
  [DllImport("user32.dll")]
  public static extern IntPtr GetAncestor(IntPtr window, uint flags);
  [DllImport("user32.dll")]
  public static extern bool ClientToScreen(IntPtr window, ref Point point);
  [DllImport("user32.dll")]
  public static extern int GetSystemMetrics(int index);
  [DllImport("user32.dll", SetLastError = true)]
  public static extern uint SendInput(uint count, Input[] inputs, int size);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)]
  public static extern int GetMenuString(IntPtr menu, uint item, System.Text.StringBuilder text, int count, uint flags);
  [DllImport("user32.dll")]
  public static extern int GetMenuItemCount(IntPtr menu);
  [StructLayout(LayoutKind.Sequential)]
  public struct Rect { public int left, top, right, bottom; }
  [StructLayout(LayoutKind.Sequential)]
  public struct Point { public int x, y; }
  [StructLayout(LayoutKind.Sequential)]
  public struct MouseInput { public int x, y; public uint data, flags, time; public UIntPtr extra; }
  [StructLayout(LayoutKind.Explicit)]
  public struct InputUnion { [FieldOffset(0)] public MouseInput mouse; }
  [StructLayout(LayoutKind.Sequential)]
  public struct Input { public uint type; public InputUnion value; }
  public static uint Click(int x, int y) {
    int left = GetSystemMetrics(76), top = GetSystemMetrics(77);
    int width = GetSystemMetrics(78), height = GetSystemMetrics(79);
    int absoluteX = (int)Math.Round((x - left) * 65535.0 / (width - 1));
    int absoluteY = (int)Math.Round((y - top) * 65535.0 / (height - 1));
    Input[] inputs = new Input[3];
    inputs[0].value.mouse = new MouseInput { x = absoluteX, y = absoluteY, flags = 0xC001 };
    inputs[1].value.mouse.flags = 2;
    inputs[2].value.mouse.flags = 4;
    return SendInput(3, inputs, Marshal.SizeOf(typeof(Input)));
  }
  [DllImport("user32.dll")]
  public static extern bool GetMenuItemRect(IntPtr window, IntPtr menu, uint item, out Rect rect);
  [StructLayout(LayoutKind.Sequential)]
  public struct IconIdentifier { public uint size; public IntPtr window; public uint id; public Guid guid; }
  [DllImport("shell32.dll")]
  public static extern int Shell_NotifyIconGetRect(ref IconIdentifier identifier, out Rect rect);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)]
  public static extern int GetClassName(IntPtr window, System.Text.StringBuilder name, int length);
  public static uint RightClick(int x, int y) {
    int left = GetSystemMetrics(76), top = GetSystemMetrics(77);
    int width = GetSystemMetrics(78), height = GetSystemMetrics(79);
    Input[] inputs = new Input[3];
    inputs[0].value.mouse = new MouseInput { x = (int)Math.Round((x-left)*65535.0/(width-1)),
      y = (int)Math.Round((y-top)*65535.0/(height-1)), flags = 0xC001 };
    inputs[1].value.mouse.flags = 8;
    inputs[2].value.mouse.flags = 16;
    return SendInput(3, inputs, Marshal.SizeOf(typeof(Input)));
  }
}
'@
$null = [SolMenuProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
if ($Tray) {
  $trayWindow = [IntPtr]::Zero
  do {
    $trayWindow = [SolMenuProbe]::FindWindowEx([IntPtr]::Zero, $trayWindow, 'tray_icon_app', $null)
    if ($trayWindow -eq [IntPtr]::Zero) { throw 'Target host tray window was unavailable' }
    [uint32]$trayProcessId = 0
    [void][SolMenuProbe]::GetWindowThreadProcessId($trayWindow, [ref]$trayProcessId)
  } while ($trayProcessId -ne $TargetProcessId)
  $identifier = [SolMenuProbe+IconIdentifier]::new()
  $identifier.size = [Runtime.InteropServices.Marshal]::SizeOf($identifier)
  $identifier.window = $trayWindow
  $rect = [SolMenuProbe+Rect]::new()
  $found = $false
  for ([uint32]$iconId = 1; $iconId -le 16; $iconId++) {
    $identifier.id = $iconId
    $result = [SolMenuProbe]::Shell_NotifyIconGetRect([ref]$identifier, [ref]$rect)
    if ($result -eq 0) { $found = $true; break }
  }
  if (!$found) {
    $taskbar = [SolMenuProbe]::FindWindowEx([IntPtr]::Zero, [IntPtr]::Zero, 'Shell_TrayWnd', $null)
    $notify = [SolMenuProbe]::FindWindowEx($taskbar, [IntPtr]::Zero, 'TrayNotifyWnd', $null)
    $overflow = [SolMenuProbe]::FindWindowEx($notify, [IntPtr]::Zero, 'Button', $null)
    $buttonRect = [SolMenuProbe+Rect]::new()
    if ($overflow -eq [IntPtr]::Zero -or ![SolMenuProbe]::GetWindowRect($overflow, [ref]$buttonRect)) { throw 'Tray overflow button was unavailable' }
    $overflowWindow = [SolMenuProbe]::FindWindowEx([IntPtr]::Zero, [IntPtr]::Zero, 'NotifyIconOverflowWindow', $null)
    if ($overflowWindow -ne [IntPtr]::Zero -and [SolMenuProbe]::IsWindowVisible($overflowWindow)) {
      if ([SolMenuProbe]::Click([int](($buttonRect.left+$buttonRect.right)/2), [int](($buttonRect.top+$buttonRect.bottom)/2)) -ne 3) { throw 'Tray overflow input injection failed' }
      for ($attempt = 0; $attempt -lt 20 -and [SolMenuProbe]::IsWindowVisible($overflowWindow); $attempt++) { Start-Sleep -Milliseconds 50 }
    }
    if ([SolMenuProbe]::Click([int](($buttonRect.left+$buttonRect.right)/2), [int](($buttonRect.top+$buttonRect.bottom)/2)) -ne 3) { throw 'Tray overflow input injection failed' }
    for ($attempt = 0; $attempt -lt 50 -and !$found; $attempt++) {
      Start-Sleep -Milliseconds 100
      for ([uint32]$iconId = 1; $iconId -le 16; $iconId++) {
        $identifier.id = $iconId
        $result = [SolMenuProbe]::Shell_NotifyIconGetRect([ref]$identifier, [ref]$rect)
        if ($result -eq 0) { $found = $true; break }
      }
    }
    if (!$found) { throw "Target host tray rectangle was unavailable: HRESULT=$result; identifierSize=$($identifier.size)" }
  }
  $point = [SolMenuProbe+Point]::new()
  $point.x = [int](($rect.left+$rect.right)/2); $point.y = [int](($rect.top+$rect.bottom)/2)
  $root = [SolMenuProbe]::GetAncestor([SolMenuProbe]::WindowFromPoint($point), 2)
  $className = [System.Text.StringBuilder]::new(256)
  [void][SolMenuProbe]::GetClassName($root, $className, $className.Capacity)
  if ($className.ToString() -notin @('Shell_TrayWnd', 'Shell_SecondaryTrayWnd', 'NotifyIconOverflowWindow', 'TopLevelWindowForOverflowXamlIsland')) { throw 'Target host tray icon was obscured' }
  if ([SolMenuProbe]::RightClick($point.x, $point.y) -ne 3) { throw 'Native tray trigger injection failed' }
}
if ($TriggerX -ge 0 -and $TriggerY -ge 0) {
  $hostWindow = (Get-Process -Id $TargetProcessId).MainWindowHandle
  $trigger = [SolMenuProbe+Point]::new()
  $trigger.x = $TriggerX; $trigger.y = $TriggerY
  if ($hostWindow -eq [IntPtr]::Zero -or -not [SolMenuProbe]::ClientToScreen($hostWindow, [ref]$trigger)) { throw 'Native host trigger was unavailable' }
  if ([SolMenuProbe]::GetAncestor([SolMenuProbe]::WindowFromPoint($trigger), 2) -ne $hostWindow) { throw 'Native host trigger was obscured' }
  if ([SolMenuProbe]::Click($trigger.x, $trigger.y) -ne 3) { throw 'Native host trigger injection failed' }
}
$deadline = [DateTime]::UtcNow.AddSeconds(10)
$items = $ItemName.Split('>')
$stage = 0
while ([DateTime]::UtcNow -lt $deadline) {
  $menuWindow = [IntPtr]::Zero
  do {
    $menuWindow = [SolMenuProbe]::FindWindowEx([IntPtr]::Zero, $menuWindow, '#32768', $null)
    if ($menuWindow -eq [IntPtr]::Zero) { break }
    [uint32]$menuProcessId = 0
    $null = [SolMenuProbe]::GetWindowThreadProcessId($menuWindow, [ref]$menuProcessId)
    if ($menuProcessId -eq $TargetProcessId -and [SolMenuProbe]::IsWindowVisible($menuWindow)) {
      $menu = [SolMenuProbe]::SendMessage($menuWindow, 0x01E1, [IntPtr]::Zero, [IntPtr]::Zero)
      for ([uint32]$index = 0; $index -lt [SolMenuProbe]::GetMenuItemCount($menu); $index++) {
        $text = [System.Text.StringBuilder]::new(1024)
        $null = [SolMenuProbe]::GetMenuString($menu, $index, $text, $text.Capacity, 0x400)
        if ($text.ToString().Split("`t")[0] -ne $items[$stage]) { continue }
        $itemRect = [SolMenuProbe+Rect]::new()
        if (-not [SolMenuProbe]::GetMenuItemRect([IntPtr]::Zero, $menu, $index, [ref]$itemRect)) { throw 'Native menu item rectangle was unavailable' }
        $windowRect = [SolMenuProbe+Rect]::new()
        if (-not [SolMenuProbe]::GetWindowRect($menuWindow, [ref]$windowRect)) { continue }
        if ($itemRect.right -le $itemRect.left -or $itemRect.bottom -le $itemRect.top -or $itemRect.left -lt $windowRect.left -or $itemRect.top -lt $windowRect.top -or $itemRect.right -gt $windowRect.right -or $itemRect.bottom -gt $windowRect.bottom) { continue }
        $x = [int](($itemRect.left + $itemRect.right) / 2)
        $y = [int](($itemRect.top + $itemRect.bottom) / 2)
        $point = [SolMenuProbe+Point]::new()
        $point.x = $x; $point.y = $y
        if ([SolMenuProbe]::WindowFromPoint($point) -ne $menuWindow) { continue }
        if ([SolMenuProbe]::Click($x, $y) -ne 3) { throw 'Native menu input injection failed' }
        $stage++
        if ($stage -lt $items.Length) { break }
        @{ processId = $TargetProcessId; x = $x; y = $y; item = $itemRect; window = $windowRect; injected = 3 } | ConvertTo-Json -Compress
        exit 0
      }
    }
  } while ($menuWindow -ne [IntPtr]::Zero)
  Start-Sleep -Milliseconds 50
}
throw 'Target host native menu did not appear'
