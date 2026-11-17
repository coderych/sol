param([uint32]$OwnerPid, [string]$Action = 'inspect', [Int64]$WindowHandle = 0)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class SolPinWindow {
  public delegate bool Visitor(IntPtr window, IntPtr data);
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct MonitorInfo { public uint Size; public Rect Monitor, Work; public uint Flags; }
  public class State { public long Handle; public bool Visible, Topmost, Resizable; public int LeftInset, TopInset; public Rect Bounds, Work; }
  [DllImport("user32.dll")] static extern bool EnumWindows(Visitor visitor, IntPtr data);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr window, ref Point point);
  [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr window, uint flags);
  [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr monitor, ref MonitorInfo info);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
  [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  static void Owned(uint pid, IntPtr window) {
    uint actual; GetWindowThreadProcessId(window, out actual);
    var title=new StringBuilder(256); GetWindowText(window,title,title.Capacity);
    if(actual!=pid || title.ToString()!="Sol Image Pin Target") throw new Exception("Not this test's pin window");
  }
  public static State[] Read(uint pid, string action, long handle) {
    var previous=SetThreadDpiAwarenessContext(new IntPtr(-4));
    try {
      var target=new IntPtr(handle);
      if(action!="inspect") {
        Owned(pid,target);
        if(action=="close") { if(!PostMessage(target,0x0010,IntPtr.Zero,IntPtr.Zero)) throw new Exception("Close failed"); }
        else if(action=="resize") {
          Rect bounds; if(!GetWindowRect(target,out bounds) || !SetWindowPos(target,IntPtr.Zero,bounds.Left,bounds.Top,bounds.Right-bounds.Left+80,bounds.Bottom-bounds.Top+60,0x0014)) throw new Exception("Resize failed");
        } else throw new Exception("Unknown action");
      }
      var result=new List<State>();
      EnumWindows((window,data)=>{
        uint actual; GetWindowThreadProcessId(window,out actual);
        var title=new StringBuilder(256); GetWindowText(window,title,title.Capacity);
        if(actual!=pid || title.ToString()!="Sol Image Pin Target") return true;
        var info=new MonitorInfo(); info.Size=(uint)Marshal.SizeOf(typeof(MonitorInfo));
        Rect bounds; if(!GetWindowRect(window,out bounds) || !GetMonitorInfo(MonitorFromWindow(window,2),ref info)) throw new Exception("Geometry failed");
        var origin=new Point(); if(!ClientToScreen(window,ref origin)) throw new Exception("Client geometry failed");
        long style=GetWindowLongPtr(window,-16).ToInt64();
        result.Add(new State { Handle=window.ToInt64(),Visible=IsWindowVisible(window),Topmost=(GetWindowLongPtr(window,-20).ToInt64()&8)!=0,Resizable=(style&0x40000)!=0,LeftInset=origin.X-bounds.Left,TopInset=origin.Y-bounds.Top,Bounds=bounds,Work=info.Work });
        return true;
      },IntPtr.Zero);
      return result.ToArray();
    } finally { if(previous!=IntPtr.Zero) SetThreadDpiAwarenessContext(previous); }
  }
}
'@
ConvertTo-Json -InputObject @([SolPinWindow]::Read($OwnerPid, $Action, $WindowHandle)) -Depth 4 -Compress
