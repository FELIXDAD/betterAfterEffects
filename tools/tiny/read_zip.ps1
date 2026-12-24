# Probe the stock .NET ZIP reader without extracting or starting a program.
param(
    [Parameter(Mandatory)][string]$Baseline,
    [Parameter(Mandatory)][string]$Candidates
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Get-TinyProgramDigest([string]$Path) {
    $zip = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        $entry = $zip.GetEntry('bae.exe')
        if (!$entry) { throw 'Missing bae.exe' }
        $stream = $entry.Open()
        $hash = [Security.Cryptography.SHA256]::Create()
        try {
            return [BitConverter]::ToString($hash.ComputeHash($stream))
        } finally {
            $hash.Dispose()
            $stream.Dispose()
        }
    } finally {
        $zip.Dispose()
    }
}

$expected = Get-TinyProgramDigest (Get-Item -LiteralPath $Baseline).FullName
Write-Output "Baseline readable, PowerShell $($PSVersionTable.PSVersion)"
foreach ($name in 'bzip2', 'lzma', 'zstd') {
    $path = (Get-Item -LiteralPath (Join-Path $Candidates "$name.zip")).FullName
    try {
        $digest = Get-TinyProgramDigest $path
    } catch {
        $reason = $_.Exception.GetBaseException()
        Write-Output "$name rejected $($reason.GetType().Name) $($reason.Message)"
        continue
    }
    if ($digest -ne $expected) { throw "$name digest mismatch" }
    Write-Output "$name readable"
}
