param([string]$Path, [string]$Destination)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($Path)
try {
    if ($Destination) {
        [System.IO.Compression.ZipFileExtensions]::ExtractToDirectory($archive, $Destination)
    } else {
        $entries = @{}
        foreach ($entry in $archive.Entries) {
            $stream = $entry.Open()
            $memory = New-Object System.IO.MemoryStream
            try {
                $stream.CopyTo($memory)
                $entries[$entry.FullName] = [Convert]::ToBase64String($memory.ToArray())
            } finally {
                $stream.Dispose()
                $memory.Dispose()
            }
        }
        $entries | ConvertTo-Json -Compress
    }
} finally {
    $archive.Dispose()
}
