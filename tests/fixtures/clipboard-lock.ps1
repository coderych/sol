param([string]$Directory, [string]$Text)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public class ClipboardLock {
    [DllImport("user32.dll")] public static extern bool OpenClipboard(IntPtr window);
    [DllImport("user32.dll")] public static extern bool CloseClipboard();
    [DllImport("user32.dll")] public static extern bool EmptyClipboard();
    [DllImport("user32.dll")] public static extern IntPtr SetClipboardData(uint format, IntPtr memory);
    [DllImport("kernel32.dll")] public static extern IntPtr GlobalAlloc(uint flags, UIntPtr size);
    [DllImport("kernel32.dll")] public static extern IntPtr GlobalLock(IntPtr memory);
    [DllImport("kernel32.dll")] public static extern bool GlobalUnlock(IntPtr memory);
    [DllImport("kernel32.dll")] public static extern IntPtr GlobalFree(IntPtr memory);
}
'@
$form = [System.Windows.Forms.Form]::new()
$opened = $false
$memory = [IntPtr]::Zero
try {
    for ($attempt = 0; $attempt -lt 30; $attempt++) {
        if ([ClipboardLock]::OpenClipboard($form.Handle)) { $opened = $true; break }
        Start-Sleep -Milliseconds 100
    }
    if (!$opened) { throw 'Cannot acquire test clipboard lock' }
    $bytes = [System.Text.Encoding]::Unicode.GetBytes($Text + [char]0)
    $memory = [ClipboardLock]::GlobalAlloc(2, [UIntPtr]::new($bytes.Length))
    if ($memory -eq [IntPtr]::Zero) { throw 'Cannot allocate test clipboard data' }
    $pointer = [ClipboardLock]::GlobalLock($memory)
    if ($pointer -eq [IntPtr]::Zero) { throw 'Cannot lock test clipboard data' }
    [Runtime.InteropServices.Marshal]::Copy($bytes, 0, $pointer, $bytes.Length)
    [void][ClipboardLock]::GlobalUnlock($memory)
    if (![ClipboardLock]::EmptyClipboard()) { throw 'Cannot write test clipboard' }
    if ([ClipboardLock]::SetClipboardData(13, $memory) -eq [IntPtr]::Zero) { throw 'Cannot publish test clipboard' }
    $memory = [IntPtr]::Zero
    [System.IO.File]::WriteAllText((Join-Path $Directory 'clipboard-locked'), 'ready')
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    while (!(Test-Path -LiteralPath (Join-Path $Directory 'clipboard-unlock')) -and [DateTime]::UtcNow -lt $deadline) {
        Start-Sleep -Milliseconds 50
    }
} finally {
    if ($memory -ne [IntPtr]::Zero) { [void][ClipboardLock]::GlobalFree($memory) }
    if ($opened) { [void][ClipboardLock]::CloseClipboard() }
    $form.Dispose()
}
