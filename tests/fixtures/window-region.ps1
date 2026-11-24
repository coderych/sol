param(
  [Parameter(Mandatory = $true)][int]$HostProcessId,
  [string]$Title = "Sol"
)
$ErrorActionPreference = "Stop"
Add-Type -Namespace SolE2E -Name Region -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint processId);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, System.Text.StringBuilder text, int maxCount);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
[DllImport("user32.dll")] public static extern int GetWindowRgn(IntPtr hWnd, IntPtr hRgn);
[DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hWnd, out RECT rect);
[DllImport("gdi32.dll")] public static extern IntPtr CreateRectRgn(int left, int top, int right, int bottom);
[DllImport("gdi32.dll")] public static extern int GetRgnBox(IntPtr hRgn, out RECT rect);
[DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr hObject);
public static IntPtr FindMain(int pid, string title) {
  IntPtr found = IntPtr.Zero;
  EnumWindows((hWnd, _) => {
    uint owner;
    GetWindowThreadProcessId(hWnd, out owner);
    if (owner != pid || !IsWindowVisible(hWnd)) return true;
    var text = new System.Text.StringBuilder(256);
    GetWindowText(hWnd, text, text.Capacity);
    if (text.ToString() == title) { found = hWnd; return false; }
    return true;
  }, IntPtr.Zero);
  return found;
}
'@
$hwnd = [SolE2E.Region]::FindMain($HostProcessId, $Title)
if ($hwnd -eq [IntPtr]::Zero) { throw "main window not found" }
$client = New-Object SolE2E.Region+RECT
[void][SolE2E.Region]::GetClientRect($hwnd, [ref]$client)
$region = [SolE2E.Region]::CreateRectRgn(0, 0, 0, 0)
$type = [SolE2E.Region]::GetWindowRgn($hwnd, $region)
$box = New-Object SolE2E.Region+RECT
[void][SolE2E.Region]::GetRgnBox($region, [ref]$box)
[void][SolE2E.Region]::DeleteObject($region)
@{
  clientWidth  = $client.Right
  clientHeight = $client.Bottom
  type         = $type
  width        = ($box.Right - $box.Left)
  height       = ($box.Bottom - $box.Top)
} | ConvertTo-Json -Compress
