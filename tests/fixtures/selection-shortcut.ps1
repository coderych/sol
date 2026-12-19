param([int]$ProcessId, [int]$DragRight = 0, [int]$DragBottom = 0)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class SelectionShortcut {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
  [StructLayout(LayoutKind.Sequential)]
  struct GuiThreadInfo {
    public int size, flags;
    public IntPtr active, focus, capture, menu, move, caret;
    public int left, top, right, bottom;
  }
  [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint id, ref GuiThreadInfo info);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, int msg, IntPtr wp, IntPtr lp);
  [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
  public static bool InSystemMenu(uint pid) {
    var info = new GuiThreadInfo();
    info.size = Marshal.SizeOf(info);
    uint owner;
    if (!GetGUIThreadInfo(0, ref info) || GetWindowThreadProcessId(info.active, out owner) == 0 || owner != pid)
      throw new Exception("Sol must have foreground focus");
    if ((info.flags & 8) == 0) return false; // GUI_SYSTEMMENUMODE
    PostMessage(info.active, 0x1f, IntPtr.Zero, IntPtr.Zero); // WM_CANCELMODE
    return true;
  }
}
'@
if ([SelectionShortcut]::InSystemMenu($ProcessId)) { throw "Unexpected initial menu" }
if ($DragRight -gt 0) {
  [void][SelectionShortcut]::SetProcessDPIAware()
  [void][SelectionShortcut]::SetCursorPos(120, 100)
  [SelectionShortcut]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
  try {
    Start-Sleep -Milliseconds 40
    [void][SelectionShortcut]::SetCursorPos($DragRight, $DragBottom)
    Start-Sleep -Milliseconds 40
  } finally {
    [SelectionShortcut]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
  }
  return
}
# Release Alt before J. SendKeys releases J first and misses the system menu case.
[SelectionShortcut]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)
[SelectionShortcut]::keybd_event(0x4a, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 150
[SelectionShortcut]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 40
[SelectionShortcut]::keybd_event(0x4a, 0, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 80
[SelectionShortcut]::InSystemMenu($ProcessId)
