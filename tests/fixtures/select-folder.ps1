param([int]$ProcessId, [string]$Directory, [int]$ButtonId = 1)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class FolderDialogInput {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wparam, string text);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet=CharSet.Unicode)] public static extern IntPtr ReadText(IntPtr window, uint message, IntPtr count, System.Text.StringBuilder text);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll", EntryPoint="SendMessageW")] public static extern IntPtr Click(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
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
$edit = $null
$editCondition = [System.Windows.Automation.AndCondition]::new(
    [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Edit'),
    [System.Windows.Automation.OrCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty, '1152'),
        [System.Windows.Automation.OrCondition]::new(
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty, '1001'),
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty, '1148'))))
$fileNameCondition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty, '1148')
$editClass = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Edit')
while ([DateTime]::UtcNow -lt $deadline -and -not $edit) {
    $fileName = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $fileNameCondition)
    if ($fileName) {
        $edit = if ($fileName.Current.ClassName -eq 'Edit') { $fileName } else {
            $fileName.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $editClass)
        }
    }
    if (-not $edit) { $edit = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $editCondition) }
    if (-not $edit) { Start-Sleep -Milliseconds 100 }
}
if (-not $edit) {
    $dialog.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { Write-Output ($_.Current.Name + ' class=' + $_.Current.ClassName + ' id=' + $_.Current.AutomationId) }
    throw 'Native folder name field not found'
}
$dialogWindow = [IntPtr]$dialog.Current.NativeWindowHandle
$editWindow = [IntPtr]$edit.Current.NativeWindowHandle
# List items also use AutomationId=1. IDOK must be the native dialog child.
$buttonWindow = [FolderDialogInput]::GetDlgItem($dialogWindow, $ButtonId)
if ($buttonWindow -eq [IntPtr]::Zero) { throw 'Native selection button not found' }
while ([DateTime]::UtcNow -lt $deadline -and [FolderDialogInput]::IsWindow($dialogWindow)) {
    [void][FolderDialogInput]::SetForegroundWindow($dialogWindow)
    try { $edit.SetFocus() } catch { }
    $valuePattern = $null
    $assigned = $false
    try {
        if ($edit.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$valuePattern)) {
            $valuePattern.SetValue($Directory)
            $assigned = $true
        }
    } catch { }
    if (-not $assigned) {
        [void][FolderDialogInput]::SendMessageW($editWindow, 12, [IntPtr]::Zero, $Directory)
    }
    $actual = New-Object System.Text.StringBuilder 4096
    [void][FolderDialogInput]::ReadText($editWindow, 13, [IntPtr]4096, $actual)
    if ($actual.ToString() -ne $Directory) {
        [void][FolderDialogInput]::SendMessageW($editWindow, 12, [IntPtr]::Zero, $Directory)
        $actual = New-Object System.Text.StringBuilder 4096
        [void][FolderDialogInput]::ReadText($editWindow, 13, [IntPtr]4096, $actual)
        if ($actual.ToString() -ne $Directory) { throw ('Native edit did not accept directory, value=' + $actual.ToString()) }
    }
    [void][FolderDialogInput]::Click($buttonWindow, 245, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 300
}
if ([FolderDialogInput]::IsWindow($dialogWindow)) { throw 'Native folder selection did not complete' }
