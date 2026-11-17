param([uint32]$OwnerPid)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class SolContentBounds {
  public delegate bool Visitor(IntPtr window, IntPtr data);
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int left, top, right, bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct Point { public int x, y; }
  public class Bounds { public int x, y, width, height; public long windowId, parentId, rootId; public bool child; }
  [DllImport("user32.dll")] static extern bool EnumWindows(Visitor visitor, IntPtr data);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Visitor visitor, IntPtr data);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr window);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr window, int index);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] static extern int MapWindowPoints(IntPtr from, IntPtr to, ref Point point, uint count);
  [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  public static Bounds[] Read(uint pid) {
    var previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
    try {
      var result = new List<Bounds>();
      EnumWindows((parent, data) => {
        uint actual; GetWindowThreadProcessId(parent, out actual);
        if (actual != pid || !IsWindowVisible(parent)) return true;
        EnumChildWindows(parent, (child, ignored) => {
          if (GetParent(child) != parent || !IsWindowVisible(child)) return true;
          Rect rect; if (!GetClientRect(child, out rect)) throw new Exception("Cannot read child bounds");
          var point = new Point(); MapWindowPoints(child, parent, ref point, 1);
          result.Add(new Bounds { x = point.x, y = point.y, width = rect.right - rect.left, height = rect.bottom - rect.top, windowId = child.ToInt64(), parentId = parent.ToInt64(), rootId = GetAncestor(child, 2).ToInt64(), child = (GetWindowLong(child, -16) & 0x40000000) != 0 });
          return true;
        }, IntPtr.Zero);
        return true;
      }, IntPtr.Zero);
      return result.ToArray();
    } finally { SetThreadDpiAwarenessContext(previous); }
  }
}
'@
ConvertTo-Json -InputObject @([SolContentBounds]::Read($OwnerPid)) -Compress
