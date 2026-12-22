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
$editClass = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Edit')
# 对话框布局完成前搜索框可能先出现；短暂等待按名称命中文件名输入框，超时后回退到最下方可见输入框。
$fallbackDeadline = [DateTime]::UtcNow.AddMilliseconds(1200)
$walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
while ([DateTime]::UtcNow -lt $deadline -and -not $edit) {
    $edits = $dialog.FindAll([System.Windows.Automation.TreeScope]::Descendants, $editClass)
    $fallback = $null
    $bestBottom = [double]::NegativeInfinity
    foreach ($candidate in $edits) {
        try {
            $current = $candidate.Current
            $rect = $current.BoundingRectangle
            if (-not $current.IsEnabled -or $current.IsOffscreen -or $rect.Width -le 40 -or $rect.Height -le 8) { continue }
            $name = [string]$current.Name
            $id = [string]$current.AutomationId
            if ($name -match '(?i)search|搜索' -or $id -match '(?i)search') { continue }
            $label = $name
            try {
                $parent = $walker.GetParent($candidate)
                if ($parent) { $label = ([string]$parent.Current.Name) + ' ' + $label }
            } catch { }
            if ($label -match '(?i)文件名|file name' -or @('1001', '1148', '1152') -contains $id) {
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
