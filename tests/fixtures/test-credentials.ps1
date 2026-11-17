param([Parameter(Mandatory=$true)][string]$Prefix, [switch]$Remove)
$ErrorActionPreference = 'Stop'
if ($Prefix -notmatch '^Sol/plugins/[0-9a-f]{64}/com\.sol\.test-credentials/$') {
  throw 'Only the isolated test credential namespace is allowed'
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class TestCredentials {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct Credential {
    public uint Flags, Type;
    public IntPtr TargetName, Comment;
    public System.Runtime.InteropServices.ComTypes.FILETIME LastWritten;
    public uint BlobSize;
    public IntPtr Blob;
    public uint Persist, AttributeCount;
    public IntPtr Attributes, Alias, UserName;
  }
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CredEnumerateW(string filter, uint flags, out uint count, out IntPtr credentials);
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CredDeleteW(string target, uint type, uint flags);
  [DllImport("advapi32.dll")]
  public static extern void CredFree(IntPtr memory);
}
'@
[uint32]$count = 0
[IntPtr]$entries = [IntPtr]::Zero
if (![TestCredentials]::CredEnumerateW($Prefix + '*', 0, [ref]$count, [ref]$entries)) {
  if ([Runtime.InteropServices.Marshal]::GetLastWin32Error() -eq 1168) { Write-Output 0; exit 0 }
  throw 'Cannot inspect isolated test credentials'
}
try {
  for ($i = 0; $i -lt $count; $i++) {
    $pointer = [Runtime.InteropServices.Marshal]::ReadIntPtr($entries, $i * [IntPtr]::Size)
    $entry = [Runtime.InteropServices.Marshal]::PtrToStructure($pointer, [type][TestCredentials+Credential])
    $name = [Runtime.InteropServices.Marshal]::PtrToStringUni($entry.TargetName)
    if (!$name.StartsWith($Prefix, [StringComparison]::Ordinal)) { throw 'Unexpected credential target' }
    if ($Remove -and ![TestCredentials]::CredDeleteW($name, 1, 0)) { throw 'Cannot remove test credential' }
  }
  Write-Output $count
} finally {
  [TestCredentials]::CredFree($entries)
}
