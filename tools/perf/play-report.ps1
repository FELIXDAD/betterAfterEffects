# Plays ten 4K movies in a 240 fps comp in the real window and prints what it got to show, the decoders, and how busy
# the graphics card was (docs/perf.md). Settings go to a folder of their own; a BAE that is already open stays as it is.
#   powershell -ExecutionPolicy Bypass -File tools\perf\play-report.ps1 -Footage D:\movies
param([Parameter(Mandatory)][string]$Footage, [int]$Seconds = 15, [int]$Fps = 240, [int]$Streams = 10,
    [string]$Exe, [string]$Settings)
$ErrorActionPreference = 'Stop'
if (-not $Exe) {
    cargo build --release -p bae
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
    $Exe = Join-Path $target 'release\bae.exe'
}
$work = Join-Path $env:TEMP "bae-play-report-$PID"
New-Item -ItemType Directory $work | Out-Null
# -Settings: a folder of its own that stays, with the decoder component for 10-bit 4:2:2 H.264 in data\Decoders.
$env:BAE_HOME = if ($Settings) { $Settings } else { Join-Path $work 'home' }
$env:BAE_PLAY_REPORT = $Seconds; $env:BAE_PLAY_FOOTAGE = $Footage; $env:BAE_PLAY_FPS = $Fps; $env:BAE_PLAY_STREAMS = $Streams
$query = '--query-gpu=utilization.gpu,utilization.decoder,memory.used', '--format=csv,noheader,nounits', '-lms', '500'
$smi = Start-Process nvidia-smi -ArgumentList $query -RedirectStandardOutput "$work\gpu.csv" -PassThru -WindowStyle Hidden
try {
    Start-Process $Exe -Wait -RedirectStandardOutput "$work\report.txt" -RedirectStandardError "$work\log.txt"
} finally { Stop-Process -Id $smi.Id }
$report = Get-Content "$work\report.txt" | Where-Object { $_ }
if ($report) { $report } else { 'no report; the end of the log:'; Get-Content "$work\log.txt" -Tail 30 }
# The run ends with the playback: its samples are the last ones.
$samples = Get-Content "$work\gpu.csv" | Select-Object -Last (2 * $Seconds) | ForEach-Object { , ($_ -split ',\s*') }
$mean = { param($i) ($samples | ForEach-Object { [double]$_[$i] } | Measure-Object -Average).Average }
'graphics card: {0:n0} % busy, decoder {1:n0} %, {2:n0} MiB in use' -f (& $mean 0), (& $mean 1), (& $mean 2)
Remove-Item -Recurse -Force $work
