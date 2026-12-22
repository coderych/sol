import { powershell } from "./native-host";

export const sendInputScript = (body: string) =>
  powershell(`
Add-Type -TypeDefinition '
using System;
using System.Runtime.InteropServices;
using System.Text;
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
  delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint n, INPUT[] inputs, int size);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint attach, uint attachTo, bool enabled);
  [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr window);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] static extern void SwitchToThisWindow(IntPtr window, bool altTab);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
  [DllImport("user32.dll")] static extern bool IsWindow(IntPtr window);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr window);
  [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr hwnd; public uint message; public IntPtr wParam; public IntPtr lParam; public uint time; public int ptX; public int ptY; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern bool PeekMessageW(out MSG msg, IntPtr hwnd, uint min, uint max, uint remove);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr window, int command);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr window, StringBuilder name, int count);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int left, top, right, bottom; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out RECT rect);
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
  static bool OwnedBy(uint pid) {
    var foreground = GetForegroundWindow();
    if (foreground == IntPtr.Zero) return false;
    // WebView2 焦点窗口属于渲染子进程；按根窗口归属判断是否已是可见的 Sol 前台。
    var root = GetAncestor(foreground, 2u);
    if (root == IntPtr.Zero) root = foreground;
    if (!IsWindowVisible(root)) return false;
    uint foregroundPid;
    GetWindowThreadProcessId(root, out foregroundPid);
    return foregroundPid == pid;
  }
  // tauri global-shortcut 在本进程创建 global_hotkey_app 隐藏窗口处理 WM_HOTKEY。
  // 直接投递与真实按键相同的消息，避免 CI 中前台窗口/UIPI 阻止 SendInput。
  static uint hotkeyOwnerPid;
  static IntPtr hotkeyTarget;
  static bool FindHotkeyWindow(IntPtr hwnd, IntPtr lParam) {
    uint pid;
    GetWindowThreadProcessId(hwnd, out pid);
    if (pid != hotkeyOwnerPid) return true;
    var name = new StringBuilder(64);
    GetClassNameW(hwnd, name, name.Capacity);
    if (name.ToString() != "global_hotkey_app") return true;
    hotkeyTarget = hwnd;
    return false;
  }
  public static bool TriggerHotkey(uint ownerPid, int functionKey) {
    hotkeyOwnerPid = ownerPid;
    hotkeyTarget = IntPtr.Zero;
    EnumWindows(FindHotkeyWindow, IntPtr.Zero);
    if (hotkeyTarget == IntPtr.Zero) return false;
    uint modifiers = 0x209u; // CONTROL | ALT | SHIFT
    uint code = (uint)(160 + functionKey - 1);
    uint id = (modifiers << 16) | code;
    uint vk = (uint)(0x70 + functionKey - 1);
    IntPtr lParam = (IntPtr)(long)((vk << 16) | 7u);
    return PostMessageW(hotkeyTarget, 0x0312u, (IntPtr)id, lParam);
  }
  static uint focusOwnerPid;
  static IntPtr focusTarget;
  static long focusArea;
  static bool FindVisibleOwned(IntPtr hwnd, IntPtr lParam) {
    uint pid;
    GetWindowThreadProcessId(hwnd, out pid);
    if (pid != focusOwnerPid || !IsWindowVisible(hwnd)) return true;
    RECT rect;
    if (!GetWindowRect(hwnd, out rect)) return true;
    long area = (long)(rect.right - rect.left) * (long)(rect.bottom - rect.top);
    if (area <= 0 || area <= focusArea) return true;
    focusArea = area;
    focusTarget = hwnd;
    return true;
  }
  public static void FocusOwnedWindow(uint ownerPid) {
    focusOwnerPid = ownerPid;
    focusTarget = IntPtr.Zero;
    focusArea = 0;
    EnumWindows(FindVisibleOwned, IntPtr.Zero);
    if (focusTarget != IntPtr.Zero) {
      BringWindowToTop(focusTarget);
      SetForegroundWindow(focusTarget);
    }
  }
  public static IntPtr Prepare(uint ownerPid) {
    if (OwnedBy(ownerPid)) return IntPtr.Zero;
    // 先创建消息队列，AttachThreadInput 依赖当前线程拥有消息队列才能生效。
    MSG peek;
    PeekMessageW(out peek, IntPtr.Zero, 0, 0, 0);
    var foreground = GetForegroundWindow();
    var window = CreateWindowExW(8u | 128u, "STATIC", "Sol E2E input", 0x80000000u | 0x10000000u, -32000, -32000, 1, 1, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
    if (window == IntPtr.Zero) return IntPtr.Zero;
    ShowWindow(window, 5);
    previousForeground = foreground;
    uint ignoredPid;
    uint foregroundThread = foreground == IntPtr.Zero ? 0 : GetWindowThreadProcessId(foreground, out ignoredPid);
    uint currentThread = GetCurrentThreadId();
    for (var attempt = 0; attempt < 8 && GetForegroundWindow() != window; attempt++) {
      if (foregroundThread != 0 && foregroundThread != currentThread)
        AttachThreadInput(currentThread, foregroundThread, true);
      BringWindowToTop(window);
      SetForegroundWindow(window);
      if (foregroundThread != 0 && foregroundThread != currentThread)
        AttachThreadInput(currentThread, foregroundThread, false);
      if (GetForegroundWindow() != window) SwitchToThisWindow(window, true);
      if (GetForegroundWindow() != window) Thread.Sleep(30);
    }
    Thread.Sleep(80);
    if (GetForegroundWindow() != window) {
      DestroyWindow(window);
      previousForeground = IntPtr.Zero;
      return IntPtr.Zero;
    }
    return window;
  }
  public static void Release(IntPtr window) {
    if (window == IntPtr.Zero) return;
    Thread.Sleep(120);
    // 不把焦点还给测试前的应用：快捷键唤起 Sol 时需由 Sol 接管前台。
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
$posted = [SolKeyInput]::TriggerHotkey([uint32]${ownerPid}, ${functionKey})
if (-not $posted) {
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
} else {
Start-Sleep -Milliseconds 160
[SolKeyInput]::FocusOwnedWindow([uint32]${ownerPid})
Start-Sleep -Milliseconds 80
}
} finally {
[SolKeyInput]::Release($inputWindow)
}
`);
