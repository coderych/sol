param([string]$Directory, [string]$Archive)
$ErrorActionPreference = 'Stop'
$files = @('dist', 'public', 'sol.plugin.json') | ForEach-Object { Join-Path $Directory $_ } | Where-Object { Test-Path $_ }
Compress-Archive -LiteralPath $files -DestinationPath $Archive -CompressionLevel Optimal
