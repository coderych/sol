param([int]$ProcessId, [string]$Directory, [int]$ButtonId = 1)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class FolderDialogInput {
    [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT { public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Explicit)] public struct INPUTUNION { [FieldOffset(0)] public KEYBDINPUT ki; [FieldOffset(0)] public MOUSEINPUT mi; }
    [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public INPUTUNION U; }
    [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    public static void TypeText(string text) {
        foreach (char ch in text) {
            var inputs = new INPUT[2];
            inputs[0].type = 1;
            inputs[0].U.ki.wScan = ch;
            inputs[0].U.ki.dwFlags = 4;
            inputs[1].type = 1;
            inputs[1].U.ki.wScan = ch;
            inputs[1].U.ki.dwFlags = 6;
            if (SendInput(2, inputs, Marshal.SizeOf(typeof(INPUT))) != 2)
                throw new InvalidOperationException("Windows did not accept test keyboard text");
            System.Threading.Thread.Sleep(8);
        }
    }
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wparam, string text);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet=CharSet.Unicode)] public static extern IntPtr ReadText(IntPtr window, uint message, IntPtr count, System.Text.StringBuilder text);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr window);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint attach, uint attachTo, bool enabled);
    [DllImport("user32.dll")] public static extern bool AllowSetForegroundWindow(uint processId);
    [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr hwnd; public uint message; public IntPtr wParam; public IntPtr lParam; public uint time; public int ptX; public int ptY; }
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern bool PeekMessageW(out MSG msg, IntPtr hwnd, uint min, uint max, uint remove);
    public static bool AllowOwner(uint ownerPid) {
        return AllowSetForegroundWindow(ownerPid);
    }
    // Background-hosted test processes cannot always call SetForegroundWindow directly; attach to the
    // current foreground thread and fall back to SwitchToThisWindow so the dialog reliably receives keys.
    public static bool Activate(IntPtr window) {
        if (IsWindow(window) == false) return false;
        // AttachThreadInput requires the calling thread to own a message queue.
        MSG peek;
        PeekMessageW(out peek, IntPtr.Zero, 0, 0, 0);
        uint ignored;
        uint foregroundThread = GetForegroundWindow() == IntPtr.Zero ? 0 : GetWindowThreadProcessId(GetForegroundWindow(), out ignored);
        uint currentThread = GetCurrentThreadId();
        for (int attempt = 0; attempt < 12; attempt++) {
            if (GetForegroundWindow() == window) return true;
            if (attempt == 3) {
                // Releasing the foreground lock keeps simulated input targeted at the dialog.
                keybd_event(0x12, 0, 0, IntPtr.Zero);
                keybd_event(0x12, 0, 2, IntPtr.Zero);
            }
            bool attached = foregroundThread != 0 && foregroundThread != currentThread && AttachThreadInput(currentThread, foregroundThread, true);
            ShowWindow(window, 5);
            BringWindowToTop(window);
            SetForegroundWindow(window);
            SwitchToThisWindow(window, true);
            if (attached) {
                foregroundThread = GetForegroundWindow() == IntPtr.Zero ? 0 : GetWindowThreadProcessId(GetForegroundWindow(), out ignored);
                AttachThreadInput(currentThread, foregroundThread, false);
            }
            System.Threading.Thread.Sleep(40);
        }
        return GetForegroundWindow() == window;
    }
    [DllImport("user32.dll")] public static extern void SwitchToThisWindow(IntPtr window, bool altTab);
    [DllImport("user32.dll", EntryPoint="SendMessageW")] public static extern IntPtr Click(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, IntPtr extraInfo);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
}
'@
$deadline = [DateTime]::UtcNow.AddSeconds(12)
$dialog = $null
$condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
while ([DateTime]::UtcNow -lt $deadline -and -not $dialog) {
    $windows = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $condition)
    foreach ($window in $windows) {
        if ($window.Current.ClassName -eq '#32770') { $dialog = $window; break }
        $dialog = $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty, '#32770'))
        if ($dialog) { break }
    }
    if (-not $dialog) { Start-Sleep -Milliseconds 100 }
}
if (-not $dialog) {
    $windows | ForEach-Object { Write-Output ($_.Current.Name + ' class=' + $_.Current.ClassName + ' id=' + $_.Current.ProcessId) }
    throw 'Native folder dialog did not appear'
}
if ($ButtonId -eq 2) {
    $cancelWindow = [FolderDialogInput]::GetDlgItem([IntPtr]$dialog.Current.NativeWindowHandle, 2)
    if ($cancelWindow -eq [IntPtr]::Zero) { throw 'Native cancel button not found' }
    [void][FolderDialogInput]::Click($cancelWindow, 245, [IntPtr]::Zero, [IntPtr]::Zero)
    exit 0
}
function Get-EditLabel([System.Windows.Automation.AutomationElement]$candidate, [System.Windows.Automation.TreeWalker]$walker) {
    $names = New-Object System.Collections.Generic.List[string]
    try { $names.Add([string]$candidate.Current.Name) } catch { }
    try { $names.Add([string]$candidate.Current.AutomationId) } catch { }
    try { $names.Add([string]$candidate.Current.ClassName) } catch { }
    $node = $candidate
    for ($depth = 0; $depth -lt 6; $depth++) {
        try { $node = $walker.GetParent($node) } catch { break }
        if (-not $node) { break }
        try { $names.Add([string]$node.Current.Name) } catch { }
    }
    return ($names -join ' ')
}
$edit = $null
$walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
# The file name field receives keyboard focus by default; Alt+N reliably focuses it across old and new dialog layouts.
$dialogHandle = [IntPtr]$dialog.Current.NativeWindowHandle
[void][FolderDialogInput]::AllowOwner([uint32]$ProcessId)
[void][FolderDialogInput]::Activate($dialogHandle)
Start-Sleep -Milliseconds 120
[FolderDialogInput]::keybd_event(0x12, 0, 0, [IntPtr]::Zero)
[FolderDialogInput]::keybd_event(0x4E, 0, 0, [IntPtr]::Zero)
[FolderDialogInput]::keybd_event(0x4E, 0, 2, [IntPtr]::Zero)
[FolderDialogInput]::keybd_event(0x12, 0, 2, [IntPtr]::Zero)
Start-Sleep -Milliseconds 100
try {
    $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
    if ($focused) {
        $fc = $focused.Current
        $flabel = Get-EditLabel $focused $walker
        Write-Output ("FOCUS: pid=" + $fc.ProcessId + "; name=" + $fc.Name + "; class=" + $fc.ClassName + "; type=" + $fc.ControlType.ProgrammaticName + "; id=" + $fc.AutomationId + "; hwnd=" + $fc.NativeWindowHandle + "; label=" + $flabel)
        $searchKey = ([string][char]0x641C) + ([string][char]0x7D22)
        $focusedId = [string]$fc.AutomationId
        if ($fc.ProcessId -eq $ProcessId -and ([string]$fc.ClassName -ne 'UIProperty') -and ($focusedId -notmatch '^System\.') -and ($fc.ControlType -eq [System.Windows.Automation.ControlType]::Edit -or $fc.ClassName -eq 'Edit') -and -not ($flabel -match '(?i)search' -or $flabel.Contains($searchKey))) {
            $edit = $focused
        }
    }
} catch { Write-Output ("FOCUS error: " + $_.Exception.Message) }
# Modern dialogs expose virtualized list cells as Edit control types without an HWND; only real edit windows accept input.
$editCondition = [System.Windows.Automation.OrCondition]::new(
    [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit),
    [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Edit'))
$fallbackDeadline = [DateTime]::UtcNow.AddMilliseconds(1200)
$diagnostics = New-Object System.Collections.Generic.List[string]
while ([DateTime]::UtcNow -lt $deadline -and -not $edit) {
    $edits = $dialog.FindAll([System.Windows.Automation.TreeScope]::Descendants, $editCondition)
    $fallback = $null
    $bestBottom = [double]::NegativeInfinity
    $diagnostics.Clear()
    foreach ($candidate in $edits) {
        try {
            $current = $candidate.Current
            $rect = $current.BoundingRectangle
            $className = [string]$current.ClassName
            $automationId = [string]$current.AutomationId
            $label = Get-EditLabel $candidate $walker
            $diagnostics.Add(("name={0}; class={1}; id={2}; hwnd={3}; rect={4},{5},{6},{7}; offscreen={8}; enabled={9}; label={10}" -f $current.Name, $className, $automationId, $current.NativeWindowHandle, $rect.Left, $rect.Top, $rect.Width, $rect.Height, $current.IsOffscreen, $current.IsEnabled, $label))
            # Modern dialogs expose virtualized list cells as Edit/UIProperty elements; they are not input fields.
            if ($className -eq 'UIProperty' -or $automationId -match '^System\.') { continue }
            if (-not $current.IsEnabled -or $current.IsOffscreen -or $rect.Width -le 40 -or $rect.Height -le 8) { continue }
            $searchKey = ([string][char]0x641C) + ([string][char]0x7D22)
            $fileNameKey = ([string][char]0x6587) + ([string][char]0x4EF6) + ([string][char]0x540D)
            if ($label -match '(?i)search' -or $label.Contains($searchKey)) { continue }
            if ($label -match '(?i)file name' -or $label.Contains($fileNameKey) -or @('1001', '1148', '1152') -contains $automationId) {
                $edit = $candidate
                break
            }
            if ($rect.Top -gt $bestBottom) {
                $bestBottom = $rect.Top
                $fallback = $candidate
            }
        } catch { }
    }
    if (-not $edit -and $fallback -and [DateTime]::UtcNow -ge $fallbackDeadline) { $edit = $fallback }
    if (-not $edit) { Start-Sleep -Milliseconds 100 }
}
if (-not $edit) {
    $allEdits = $dialog.FindAll([System.Windows.Automation.TreeScope]::Descendants, $editCondition)
    Write-Output ("DIALOG: " + $dialog.Current.Name + "; edits=" + $allEdits.Count)
    foreach ($anyEdit in $allEdits) {
        try {
            $ac = $anyEdit.Current
            $ar = $ac.BoundingRectangle
            Write-Output ("ANY: name=" + $ac.Name + "; class=" + $ac.ClassName + "; type=" + $ac.ControlType.ProgrammaticName + "; id=" + $ac.AutomationId + "; hwnd=" + $ac.NativeWindowHandle + "; rect=" + $ar.Left + "," + $ar.Top + "," + $ar.Width + "," + $ar.Height + "; off=" + $ac.IsOffscreen + "; en=" + $ac.IsEnabled)
        } catch { }
    }
    throw 'Native folder name field not found'
}
Write-Output ("CHOSEN: name=" + $edit.Current.Name + "; class=" + $edit.Current.ClassName + "; id=" + $edit.Current.AutomationId + "; hwnd=" + $edit.Current.NativeWindowHandle + "; rectTop=" + $edit.Current.BoundingRectangle.Top + "; rectHeight=" + $edit.Current.BoundingRectangle.Height)
$dialogWindow = [IntPtr]$dialog.Current.NativeWindowHandle
$editWindow = [IntPtr]$edit.Current.NativeWindowHandle
function Read-EditValue {
    if ($editWindow -ne [IntPtr]::Zero) {
        $buffer = New-Object System.Text.StringBuilder 4096
        [void][FolderDialogInput]::ReadText($editWindow, 13, [IntPtr]4096, $buffer)
        $value = $buffer.ToString()
        if ($value.Length -gt 0) { return $value }
    }
    try {
        $pattern = $null
        if ($edit.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
            return [string]$pattern.Current.Value
        }
    } catch { }
    return ''
}
function Set-EditValue([string]$value) {
    # Prefer direct UIA ValuePattern / WM_SETTEXT so headless CI runners never drop keystrokes on focus loss.
    try {
        $pattern = $null
        if ($edit.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
            $pattern.SetValue($value)
            Start-Sleep -Milliseconds 60
            if ((Read-EditValue) -eq $value) { return $true }
        }
    } catch { }
    if ($editWindow -ne [IntPtr]::Zero) {
        [void][FolderDialogInput]::SendMessageW($editWindow, 12, [IntPtr]::Zero, $value)
        Start-Sleep -Milliseconds 60
        if ((Read-EditValue) -eq $value) { return $true }
    }
    return $false
}
# List items also use AutomationId=1. IDOK must be the native dialog child.
$buttonWindow = [FolderDialogInput]::GetDlgItem($dialogWindow, $ButtonId)
if ($buttonWindow -eq [IntPtr]::Zero) { throw 'Native selection button not found' }
while ([DateTime]::UtcNow -lt $deadline -and [FolderDialogInput]::IsWindow($dialogWindow)) {
    $actual = ''
    if (Set-EditValue $Directory) {
        $actual = $Directory
        Write-Output ("DIRECT: actual=[" + $actual + "]")
    } else {
        if (-not [FolderDialogInput]::Activate($dialogWindow)) {
            Write-Output ("ACTIVATE failed: foreground=" + [FolderDialogInput]::GetForegroundWindow() + "; dialog=" + $dialogWindow)
            Start-Sleep -Milliseconds 100
            continue
        }
        try { $edit.SetFocus() } catch { }
        Start-Sleep -Milliseconds 80
        for ($attempt = 0; $attempt -lt 3; $attempt++) {
            if (-not [FolderDialogInput]::Activate($dialogWindow)) { Start-Sleep -Milliseconds 100; continue }
            [FolderDialogInput]::keybd_event(0x11, 0, 0, [IntPtr]::Zero)
            Start-Sleep -Milliseconds 30
            [FolderDialogInput]::keybd_event(0x41, 0, 0, [IntPtr]::Zero)
            Start-Sleep -Milliseconds 30
            [FolderDialogInput]::keybd_event(0x41, 0, 2, [IntPtr]::Zero)
            Start-Sleep -Milliseconds 30
            [FolderDialogInput]::keybd_event(0x11, 0, 2, [IntPtr]::Zero)
            Start-Sleep -Milliseconds 50
            [FolderDialogInput]::TypeText($Directory)
            Start-Sleep -Milliseconds 300
            $actual = Read-EditValue
            Write-Output ("TRY: attempt=" + $attempt + "; foreground=" + [FolderDialogInput]::GetForegroundWindow() + "; actual=[" + $actual + "]")
            if ($actual -eq $Directory) { break }
        }
    }
    if ($actual -ne $Directory) {
        $diagnostics | ForEach-Object { Write-Output $_ }
        throw ('Native edit did not accept directory, value=' + $actual)
    }
    [void][FolderDialogInput]::PostMessageW($buttonWindow, 245, [IntPtr]::Zero, [IntPtr]::Zero)
    for ($wait = 0; $wait -lt 20 -and [FolderDialogInput]::IsWindow($dialogWindow); $wait++) {
        Start-Sleep -Milliseconds 100
    }
}
if ([FolderDialogInput]::IsWindow($dialogWindow)) {
    $diagnostics | ForEach-Object { Write-Output $_ }
    throw 'Native folder selection did not complete'
}
