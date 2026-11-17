param([string]$Directory, [string]$File)
$ErrorActionPreference = 'Stop'
$handle = [System.IO.File]::Open($File, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::Read)
try {
  [System.IO.File]::WriteAllText((Join-Path $Directory 'config-locked'), 'ready')
  while (!(Test-Path -LiteralPath (Join-Path $Directory 'config-unlock'))) { Start-Sleep -Milliseconds 50 }
} finally {
  $handle.Dispose()
}
