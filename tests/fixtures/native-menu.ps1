param([uint32]$TargetProcessId, [string]$Action = 'inspect', [string]$Screenshot = '')
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SolNativeMenu {
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr window, uint command);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
  [DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr menu);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetMenuString(IntPtr menu, uint index, StringBuilder text, int count, uint flags);
  [DllImport("user32.dll")] public static extern uint GetMenuState(IntPtr menu, uint index, uint flags);
  [DllImport("user32.dll")] public static extern IntPtr GetSubMenu(IntPtr menu, int index);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
  [DllImport("user32.dll")] public static extern uint SendInput(uint count, Input[] inputs, int size);
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int left, top, right, bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct Point { public int x, y; }
  [StructLayout(LayoutKind.Sequential)] public struct MouseInput { public int x, y; public uint data, flags, time; public UIntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct KeyInput { public ushort key, scan; public uint flags, time; public UIntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] public struct InputUnion { [FieldOffset(0)] public MouseInput mouse; [FieldOffset(0)] public KeyInput keyboard; }
  [StructLayout(LayoutKind.Sequential)] public struct Input { public uint type; public InputUnion value; }
  public static void Escape() {
    var inputs = new Input[2];
    inputs[0].type = inputs[1].type = 1;
    inputs[0].value.keyboard.key = inputs[1].value.keyboard.key = 0x1B;
    inputs[1].value.keyboard.flags = 2;
    if (SendInput(2, inputs, Marshal.SizeOf(typeof(Input))) != 2) throw new Exception("Escape injection failed");
  }
  public static void Click(int x, int y) {
    var inputs = new Input[3];
    inputs[0].value.mouse.x = (int)Math.Round((x-GetSystemMetrics(76))*65535.0/(GetSystemMetrics(78)-1));
    inputs[0].value.mouse.y = (int)Math.Round((y-GetSystemMetrics(77))*65535.0/(GetSystemMetrics(79)-1));
    inputs[0].value.mouse.flags = 0xC001;
    inputs[1].value.mouse.flags = 2;
    inputs[2].value.mouse.flags = 4;
    if (SendInput(3, inputs, Marshal.SizeOf(typeof(Input))) != 3) throw new Exception("Click injection failed");
  }
}
'@
[void][SolNativeMenu]::SetThreadDpiAwarenessContext([IntPtr](-4))
function Read-Items([IntPtr]$Menu) {
  $items = @()
  for ($index=0; $index -lt [SolNativeMenu]::GetMenuItemCount($Menu); $index++) {
    $text = [Text.StringBuilder]::new(1024)
    [void][SolNativeMenu]::GetMenuString($Menu, $index, $text, $text.Capacity, 0x400)
    $flags = [SolNativeMenu]::GetMenuState($Menu, $index, 0x400)
    $children = [SolNativeMenu]::GetSubMenu($Menu, $index)
    $items += @{
      text = $text.ToString()
      separator = ($flags -band 0x800) -ne 0
      enabled = ($flags -band 3) -eq 0
      checked = ($flags -band 8) -ne 0
      children = @(if ($children -ne [IntPtr]::Zero) { Read-Items $children })
    }
  }
  return $items
}
function Get-TargetWindow {
  $window = [SolNativeMenu]::GetForegroundWindow()
  [uint32]$windowProcessId = 0
  [void][SolNativeMenu]::GetWindowThreadProcessId($window, [ref]$windowProcessId)
  if ($windowProcessId -eq $TargetProcessId) { return $window }
  $window = (Get-Process -Id $TargetProcessId).MainWindowHandle
  if ($window -eq [IntPtr]::Zero) { throw 'Target host was unavailable' }
  return $window
}
if ($Action -eq 'place') {
  $window = Get-TargetWindow
  if (![SolNativeMenu]::SetWindowPos($window, [IntPtr]::Zero, 80, 80, 0, 0, 0x15)) { throw 'Cannot position target host' }
  exit 0
}
$menus = @()
$menuWindow = [IntPtr]::Zero
do {
  $menuWindow = [SolNativeMenu]::FindWindowEx([IntPtr]::Zero, $menuWindow, '#32768', $null)
  if ($menuWindow -eq [IntPtr]::Zero) { break }
  [uint32]$menuProcessId = 0
  [void][SolNativeMenu]::GetWindowThreadProcessId($menuWindow, [ref]$menuProcessId)
  if ($menuProcessId -ne $TargetProcessId -or ![SolNativeMenu]::IsWindowVisible($menuWindow)) { continue }
  $bounds = [SolNativeMenu+Rect]::new()
  [void][SolNativeMenu]::GetWindowRect($menuWindow, [ref]$bounds)
  $owner = [SolNativeMenu]::GetWindow($menuWindow, 4)
  if ($owner -eq [IntPtr]::Zero) { $owner = Get-TargetWindow }
  $ownerBounds = [SolNativeMenu+Rect]::new()
  if (![SolNativeMenu]::GetWindowRect($owner, [ref]$ownerBounds)) { throw 'Target host bounds were unavailable' }
  $menu = [SolNativeMenu]::SendMessage($menuWindow, 0x01E1, [IntPtr]::Zero, [IntPtr]::Zero)
  $menus += @{ bounds=$bounds; ownerBounds=$ownerBounds; items=@(Read-Items $menu) }
} while ($menuWindow -ne [IntPtr]::Zero)
if ($Action -in @('escape', 'outside', 'external')) {
  if (!$menus.Length -and $Action -eq 'outside') {
    $ownerWindow = [SolNativeMenu]::GetWindow((Get-TargetWindow), 4)
    $ownerBounds = [SolNativeMenu+Rect]::new()
    if ($ownerWindow -eq [IntPtr]::Zero -or ![SolNativeMenu]::GetWindowRect($ownerWindow, [ref]$ownerBounds)) { throw 'Target menu owner was unavailable' }
    $menus = @(@{ ownerBounds=$ownerBounds })
  }
  [uint32]$foregroundProcessId = 0
  [void][SolNativeMenu]::GetWindowThreadProcessId([SolNativeMenu]::GetForegroundWindow(), [ref]$foregroundProcessId)
  if ($foregroundProcessId -ne $TargetProcessId) { throw 'Target native menu was not foreground' }
  if ($Action -eq 'escape') { [SolNativeMenu]::Escape() }
  elseif ($Action -eq 'outside') {
    $owner = $menus[0].ownerBounds
    [SolNativeMenu]::Click([int](($owner.left+$owner.right)/2), $owner.bottom-30)
  } else {
    Add-Type -AssemblyName System.Windows.Forms
    $form = New-Object Windows.Forms.Form
    $form.Text = 'Sol menu focus probe'
    $form.StartPosition = 'Manual'
    $form.Location = New-Object Drawing.Point(10, 10)
    $form.Size = New-Object Drawing.Size(300, 180)
    $form.TopMost = $true
    $form.Show()
    # windowsHide supplies SW_HIDE for the process's first ShowWindow call.
    [void][SolNativeMenu]::ShowWindow($form.Handle, 8)
    [void][SolNativeMenu]::SetWindowPos($form.Handle, [IntPtr](-1), 0, 0, 0, 0, 0x43)
    [Windows.Forms.Application]::DoEvents()
    [void][SolNativeMenu]::SetThreadDpiAwarenessContext([IntPtr](-4))
    $formBounds = [SolNativeMenu+Rect]::new()
    [void][SolNativeMenu]::GetWindowRect($form.Handle, [ref]$formBounds)
    $point = [SolNativeMenu+Point]::new()
    $point.x = $formBounds.left+40; $point.y = $formBounds.top+60
    [uint32]$pointProcessId = 0
    [void][SolNativeMenu]::GetWindowThreadProcessId([SolNativeMenu]::WindowFromPoint($point), [ref]$pointProcessId)
    if ($pointProcessId -ne $PID) {
      $diagnostic = @{ bounds=$formBounds; point=$point; pointProcessId=$pointProcessId; pointProcess=(Get-Process -Id $pointProcessId).ProcessName; probeProcessId=$PID; handle=$form.Handle.ToInt64() } | ConvertTo-Json -Compress
      $form.Dispose()
      throw "Focus probe was obscured: $diagnostic"
    }
    [SolNativeMenu]::Click($point.x, $point.y)
    Start-Sleep -Milliseconds 500
    [uint32]$focusedProcessId = 0
    [void][SolNativeMenu]::GetWindowThreadProcessId([SolNativeMenu]::GetForegroundWindow(), [ref]$focusedProcessId)
    @{ focusedProcessId=$focusedProcessId; probeProcessId=$PID } | ConvertTo-Json -Compress
    $form.Dispose()
    exit 0
  }
}
if ($Screenshot) {
  if (!$menus.Length) { throw 'Target native menu was unavailable' }
  Add-Type -AssemblyName System.Drawing
  $rects = @($menus | ForEach-Object { $_.bounds; $_.ownerBounds })
  $left = ($rects.left | Measure-Object -Minimum).Minimum - 12
  $top = ($rects.top | Measure-Object -Minimum).Minimum - 12
  $right = ($rects.right | Measure-Object -Maximum).Maximum + 12
  $bottom = ($rects.bottom | Measure-Object -Maximum).Maximum + 12
  $bitmap = [Drawing.Bitmap]::new([int]($right-$left), [int]($bottom-$top))
  $graphics = [Drawing.Graphics]::FromImage($bitmap)
  try {
    $graphics.CopyFromScreen($left, $top, 0, 0, $bitmap.Size)
    $bitmap.Save($Screenshot, [Drawing.Imaging.ImageFormat]::Png)
  } finally { $graphics.Dispose(); $bitmap.Dispose() }
}
@{ menus=$menus } | ConvertTo-Json -Depth 12 -Compress
