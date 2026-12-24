# Isolated GitHub runner only. Files placed here are outside both distributions.
param(
    [Parameter(Mandatory)][ValidateSet('prepare', 'compact', 'scan', 'crash', 'compare')][string]$Phase,
    [switch]$Direct
)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Requires a GitHub runner' }
$root = if ($env:TINY_TRIAL_DIR) { $env:TINY_TRIAL_DIR } else { Join-Path $PWD 'trial' }
$base = Join-Path $root 'base'
$trial = Join-Path $root 'candidate'
if ($Direct -and $Phase -notin 'crash','scan') { throw 'Only crash and scan accept a direct build' }
$inner = if ($Direct) { $trial } else { Join-Path $trial 'program' }
$exe = Join-Path $trial 'bae.exe'

switch ($Phase) {
    prepare {
        $zip = Get-Item 'reference/dist/BAE-*-windows.zip'
        Expand-Archive -LiteralPath $zip.FullName -DestinationPath $base
        New-Item -ItemType Directory -Path $trial | Out-Null
        Copy-Item -LiteralPath $base -Destination $inner -Recurse
        Copy-Item -LiteralPath 'launcher.exe' -Destination $exe
        Get-Item -LiteralPath $exe | Select-Object Name, Length
    }
    compact {
        $before = Get-FileHash -LiteralPath "$base/bae.exe"
        Get-Volume -DriveLetter (Get-Item -LiteralPath $exe).PSDrive.Name |
            Select-Object DriveLetter, FileSystem
        & compact.exe /C /EXE:LZX "$inner/bae.exe"
        $code = $LASTEXITCODE
        $after = Get-FileHash -LiteralPath "$inner/bae.exe"
        if ($before.Hash -ne $after.Hash) { throw 'Body changed' }
        if ($code) { throw "No LZX storage on the test volume (exit $code)" }
        Get-Item -LiteralPath "$inner/bae.exe" -Stream * | Select-Object Stream, Length
        & compact.exe "$inner/bae.exe"
    }
    scan {
        $status = Get-MpComputerStatus
        if (!$status.AntivirusEnabled -or !$status.AMServiceEnabled) {
            throw 'No active Defender on this runner'
        }
        $status | Select-Object AMEngineVersion, AntivirusSignatureVersion
        $start = Get-Date
        $scanner = Join-Path $env:ProgramFiles 'Windows Defender/MpCmdRun.exe'
        & $scanner -Scan -ScanType 3 -File $trial
        if ($LASTEXITCODE) { throw 'Defender scan did not complete cleanly' }
        $hits = Get-MpThreatDetection | Where-Object {
            $_.InitialDetectionTime -ge $start -and ($_.Resources -like "*$trial*")
        }
        if ($hits -or !(Test-Path $exe) -or !(Test-Path "$inner/bae.exe")) {
            throw 'Defender detection or missing executable'
        }
        Write-Output 'Defender scan complete, no detections reported for this directory.'
    }
    crash {
        $env:BAE_HOME = Join-Path $root 'crash-home'
        $env:BAE_DEBUG_PANIC = 'ui'
        $env:RUST_BACKTRACE = '1'
        $p = Start-Process -FilePath $exe -ArgumentList '--headless' -WindowStyle Hidden -Wait -PassThru
        if (!$p.ExitCode) { throw 'Expected controlled crash' }
        Remove-Item Env:BAE_DEBUG_PANIC
        $report = Get-Item "$env:BAE_HOME/logs/crashes/crash-*.txt"
        if (!$report -or !(Select-String -LiteralPath $report.FullName -SimpleMatch 'BAE_DEBUG_PANIC=ui')) {
            throw 'Missing crash report'
        }
        if ($Direct) {
            $symbols = 'target/release'
            if ((Get-FileHash "$inner/bae.exe").Hash -ne (Get-FileHash "$symbols/bae.exe").Hash) {
                throw 'Installed program differs from build'
            }
        } else {
            $symbols = 'reference/release'
            Copy-Item -LiteralPath "$inner/bae.exe" -Destination "$symbols/bae.exe"
        }
        $lines = python tools/crash/symbolize.py $report.FullName --symbols $symbols
        if ($LASTEXITCODE -or !($lines -match 'debug_panic|emergency\.rs')) { throw 'Symbolization failed' }
        Write-Output 'Panic site resolved from matching PDB.'
    }
    compare {
        python tools/tiny/registry.py "$base/bae.exe"
        if ($LASTEXITCODE) { throw 'Registry test failed' }
        Copy-Item -LiteralPath "$base/bae.exe.tiny.json" -Destination "$inner/bae.exe.tiny.json"
        python tools/tiny/compare.py "$base/bae.exe" $exe --launcher
        if ($LASTEXITCODE) { throw 'Comparison did not pass' }
    }
}
