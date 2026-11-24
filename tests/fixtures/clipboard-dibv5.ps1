$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class SolDibV5Clipboard {
  [DllImport("user32.dll", SetLastError = true)] public static extern bool OpenClipboard(IntPtr owner);
  [DllImport("user32.dll", SetLastError = true)] public static extern bool CloseClipboard();
  [DllImport("user32.dll", SetLastError = true)] public static extern bool EmptyClipboard();
  [DllImport("user32.dll", SetLastError = true)] public static extern IntPtr SetClipboardData(uint format, IntPtr memory);
  [DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr GlobalAlloc(uint flags, UIntPtr bytes);
  [DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr GlobalLock(IntPtr memory);
  [DllImport("kernel32.dll", SetLastError = true)] public static extern bool GlobalUnlock(IntPtr memory);
  [DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr GlobalFree(IntPtr memory);
  const uint GMEM_MOVEABLE = 0x0002;
  const uint CF_DIBV5 = 17;
  public static void Set() {
    // 2x2 24bpp bottom-up DIBV5: bottom row blue/green, top row red/white.
    int width = 2, height = 2, row = 8;
    int headerSize = 124;
    var bytes = new byte[headerSize + row * height];
    BitConverter.GetBytes(124).CopyTo(bytes, 0);
    BitConverter.GetBytes(width).CopyTo(bytes, 4);
    BitConverter.GetBytes(height).CopyTo(bytes, 8);
    BitConverter.GetBytes((short)1).CopyTo(bytes, 12);
    BitConverter.GetBytes((short)24).CopyTo(bytes, 14);
    BitConverter.GetBytes(0).CopyTo(bytes, 16);
    BitConverter.GetBytes(row * height).CopyTo(bytes, 20);
    byte[] pixels = {
      255, 0, 0, 0, 255, 0, 0, 0,
      0, 0, 255, 255, 255, 255, 0, 0
    };
    Array.Copy(pixels, 0, bytes, headerSize, pixels.Length);
    if (!OpenClipboard(IntPtr.Zero)) throw new Exception("OpenClipboard " + Marshal.GetLastWin32Error());
    try {
      if (!EmptyClipboard()) throw new Exception("EmptyClipboard " + Marshal.GetLastWin32Error());
      var memory = GlobalAlloc(GMEM_MOVEABLE, (UIntPtr)bytes.Length);
      if (memory == IntPtr.Zero) throw new Exception("GlobalAlloc " + Marshal.GetLastWin32Error());
      var pointer = GlobalLock(memory);
      if (pointer == IntPtr.Zero) throw new Exception("GlobalLock " + Marshal.GetLastWin32Error());
      Marshal.Copy(bytes, 0, pointer, bytes.Length);
      GlobalUnlock(memory);
      if (SetClipboardData(CF_DIBV5, memory) == IntPtr.Zero) {
        GlobalFree(memory);
        throw new Exception("SetClipboardData " + Marshal.GetLastWin32Error());
      }
    } finally {
      CloseClipboard();
    }
  }
}
'@
[SolDibV5Clipboard]::Set()
