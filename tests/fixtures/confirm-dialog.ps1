param([int]$ProcessId, [string]$Title, [int]$ButtonId = 1)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ConfirmDialogInput {
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
}
'@
$deadline = [DateTime]::UtcNow.AddSeconds(12)
[void][ConfirmDialogInput]::SetThreadDpiAwarenessContext([IntPtr](-4))
$condition = [System.Windows.Automation.AndCondition]::new(
    [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId),
    [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty, '#32770'),
    [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, $Title))
while ([DateTime]::UtcNow -lt $deadline) {
    $dialog = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
    if ($dialog) {
        if ($ButtonId -eq 0) { exit 0 }
        $button = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty, "CommandButton_$ButtonId"))
        if ($button -and $button.Current.NativeWindowHandle -ne 0) {
            # The native dialog class filter excludes a launcher with the same title.
            $window = [IntPtr]$dialog.Current.NativeWindowHandle
            $ownerProcess = [uint32]0
            [void][ConfirmDialogInput]::GetWindowThreadProcessId($window, [ref]$ownerProcess)
            if ($ownerProcess -ne $ProcessId) { throw 'Test confirmation button belongs to another process' }
            [void][ConfirmDialogInput]::SetForegroundWindow($window)
            $focusDeadline = [DateTime]::UtcNow.AddMilliseconds(500)
            while ([ConfirmDialogInput]::GetForegroundWindow() -ne $window -and [DateTime]::UtcNow -lt $focusDeadline) {
                Start-Sleep -Milliseconds 10
            }
            if ([ConfirmDialogInput]::GetForegroundWindow() -ne $window) { throw 'Could not focus test confirmation dialog' }
            $bounds = $button.Current.BoundingRectangle
            if ($bounds.Width -le 0 -or $bounds.Height -le 0) { throw 'Test confirmation button is not visible' }
            if (-not [ConfirmDialogInput]::SetCursorPos([int]($bounds.X + $bounds.Width / 2), [int]($bounds.Y + $bounds.Height / 2))) { throw 'Could not locate test confirmation button' }
            [ConfirmDialogInput]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
            [ConfirmDialogInput]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
            while ([ConfirmDialogInput]::IsWindow($window)) {
                if ([DateTime]::UtcNow -ge $deadline) { throw 'Test confirmation dialog did not close' }
                Start-Sleep -Milliseconds 50
            }
            exit 0
        }
    }
    Start-Sleep -Milliseconds 100
}
throw 'Expected native confirmation dialog did not appear'
