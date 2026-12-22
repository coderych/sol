import { powershell } from "./native-host";

export const sendInputScript = (body: string) =>
  powershell(`
Add-Type -TypeDefinition '
using System;
using System.Runtime.InteropServices;
using System.Threading;
public static class SolKeyInput {
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public InputUnion U; }
  [StructLayout(LayoutKind.Explicit)] public struct InputUnion {
    [FieldOffset(0)] public KEYBDINPUT ki;
    [FieldOffset(0)] public MOUSEINPUT mi;
  }
  [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT {
    public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo;
  }
  [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT {
    public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr dwExtraInfo;
  }
  [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint n, INPUT[] inputs, int size);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint attach, uint attachTo, bool enabled);
  [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr window);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] static extern void SwitchToThisWindow(IntPtr window, bool altTab);
  [DllImport("user32.dll")] static extern bool IsWindow(IntPtr window);
  [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr window);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
  static extern IntPtr CreateWindowExW(uint exStyle, string className, string windowName, uint style, int x, int y, int width, int height, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr param);
  static IntPtr previousForeground;
  public static void Key(ushort vk, bool up) {
    var i = new INPUT[1];
    i[0].type = 1;
    i[0].U.ki.wVk = vk;
    i[0].U.ki.dwFlags = up ? 2u : 0u;
    if (SendInput(1, i, Marshal.SizeOf(typeof(INPUT))) != 1)
      throw new InvalidOperationException("Windows did not accept test keyboard input");
  }
  public static IntPtr Prepare(uint ownerPid) {
    var foreground = GetForegroundWindow();
    if (foreground != IntPtr.Zero) {
      uint foregroundPid;
      GetWindowThreadProcessId(foreground, out foregroundPid);
      if (foregroundPid == ownerPid) return IntPtr.Zero;
    }
    var window = CreateWindowExW(8u | 128u, "STATIC", "Sol E2E input", 0x80000000u | 0x10000000u, -32000, -32000, 1, 1, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
    if (window == IntPtr.Zero) return IntPtr.Zero;
    previousForeground = foreground;
    uint ignoredPid;
    uint foregroundThread = foreground == IntPtr.Zero ? 0 : GetWindowThreadProcessId(foreground, out ignoredPid);
    uint currentThread = GetCurrentThreadId();
    if (foregroundThread != 0 && foregroundThread != currentThread)
      AttachThreadInput(currentThread, foregroundThread, true);
    BringWindowToTop(window);
    SetForegroundWindow(window);
    if (foregroundThread != 0 && foregroundThread != currentThread)
      AttachThreadInput(currentThread, foregroundThread, false);
    if (GetForegroundWindow() != window) SwitchToThisWindow(window, true);
    Thread.Sleep(80);
    return window;
  }
  public static void Release(IntPtr window) {
    if (window == IntPtr.Zero) return;
    Thread.Sleep(80);
    // 快捷键唤起了 Sol 窗口时前景已切走，不能把焦点还给测试前的应用。
    if (GetForegroundWindow() == window
      && previousForeground != IntPtr.Zero
      && IsWindow(previousForeground))
      SetForegroundWindow(previousForeground);
    DestroyWindow(window);
    previousForeground = IntPtr.Zero;
  }
}
'
${body}
`);

export const sendGlobalShortcut = (functionKey: number, ownerPid: number) =>
  sendInputScript(`
$inputWindow = [SolKeyInput]::Prepare([uint32]${ownerPid})
try {
[SolKeyInput]::Key(0x11, $false) # Ctrl
[SolKeyInput]::Key(0x12, $false) # Alt
[SolKeyInput]::Key(0x10, $false) # Shift
Start-Sleep -Milliseconds 15
[SolKeyInput]::Key(${0x6f + functionKey}, $false)
Start-Sleep -Milliseconds 20
[SolKeyInput]::Key(${0x6f + functionKey}, $true)
[SolKeyInput]::Key(0x10, $true)
[SolKeyInput]::Key(0x12, $true)
[SolKeyInput]::Key(0x11, $true)
} finally {
[SolKeyInput]::Release($inputWindow)
}
`);
