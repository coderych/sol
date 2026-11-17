param([string]$Directory, [string]$Archive)
$ErrorActionPreference = 'Stop'
$files = @('dist', 'assets', 'sol.plugin.json') | ForEach-Object { Join-Path $Directory $_ }
Compress-Archive -LiteralPath $files -DestinationPath $Archive -CompressionLevel Optimal
