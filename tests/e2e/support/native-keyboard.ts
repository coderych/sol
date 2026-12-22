import { powershell } from "./native-host";

export const sendInputScript = (body: string) =>
  powershell(`
Add-Type -TypeDefinition '
using System;
using System.Runtime.InteropServices;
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
  [DllImport("user32.dll", SetLastError=true)] public static extern uint SendInput(uint n, INPUT[] inputs, int size);
  public static void Key(ushort vk, bool up) {
    var i = new INPUT[1];
    i[0].type = 1;
    i[0].U.ki.wVk = vk;
    i[0].U.ki.dwFlags = up ? 2u : 0u;
    if (SendInput(1, i, Marshal.SizeOf(typeof(INPUT))) != 1)
      throw new InvalidOperationException("Windows did not accept test keyboard input");
  }
}
'
${body}
`);

export const sendGlobalShortcut = (functionKey: number) =>
  sendInputScript(`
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
`);
