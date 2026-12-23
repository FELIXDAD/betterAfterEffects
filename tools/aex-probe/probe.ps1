# The probe in BAE on Windows without Python (what run.py bae does): scenes in
# three projects through BAE's MCP server, then each scene's frames rendered,
# two at a time at idle priority, on the software rasterizer (no graphics card),
# never while less than 12 GB of commit memory is free. Writes below -Work only.
#   powershell -ExecutionPolicy Bypass -File probe.ps1 -Bae <bae.exe> -Runner <bae-aex-runner.exe> -Aex <probe .aex> -Work <folder>
param([string]$Bae, [string]$Runner, [string]$Aex, [string]$Work, [string]$Scene = "$PSScriptRoot\scene.js", [int]$AtOnce = 2)
$ErrorActionPreference = 'Stop'
$plug = "$Work\plug-ins\BAE Probe"; $pics = "$Work\bae"
foreach ($f in 'bae.txt', 'bae.at') { Remove-Item "$Work\$f" -ErrorAction SilentlyContinue }
Remove-Item -Recurse -Force $plug, $pics -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $plug, $pics, "$Work\tmp" | Out-Null
Copy-Item $Aex "$plug\BAE Probe.aex"; Set-Content "$plug\bae-probe-dir.txt" $Work -NoNewline
Set-Content "$Work\only.txt" ''
$env:BAE_AEX_PLUGIN_PATH = "$Work\plug-ins"; $env:BAE_AEX_RUNNER = $Runner; $env:BAE_PROBE_DIR = $Work
$env:BAE_GPU_ADAPTER = 'software'; $env:TEMP = "$Work\tmp"; $env:TMP = "$Work\tmp"
$scene = [IO.File]::ReadAllText($Scene)
$listed = "var said = []; for (var i = 0; i < scenes.length; i += 1) said.push(scenes[i].name + ' ' + scenes[i].times.join(' ')); said.join('|');"
$jobs = @()
foreach ($depth in 8, 16, 32) {
  $project = "$Work\probe$depth.bae"; Remove-Item $project -ErrorAction SilentlyContinue
  $source = "app.project.bitsPerChannel = $depth;`n$scene`n$listed"
  $msgs = @(
    @{ jsonrpc = '2.0'; id = 1; method = 'initialize'; params = @{ protocolVersion = '2025-03-26'; capabilities = @{}; clientInfo = @{ name = 'probe'; version = '1' } } },
    @{ jsonrpc = '2.0'; method = 'notifications/initialized'; params = @{} },
    @{ jsonrpc = '2.0'; id = 2; method = 'tools/call'; params = @{ name = 'script_run'; arguments = @{ source = $source } } })
  $in = "$Work\mcp$depth.in"
  [IO.File]::WriteAllLines($in, [string[]]($msgs | ForEach-Object { $_ | ConvertTo-Json -Depth 8 -Compress }))
  $p = Start-Process $Bae -ArgumentList 'mcp', '--permission', 'any-layer', '--create', "`"$project`"" -PassThru -WindowStyle Hidden -RedirectStandardInput $in -RedirectStandardOutput "$Work\mcp$depth.out" -RedirectStandardError "$Work\mcp$depth.err"
  $null = $p.Handle; $p.PriorityClass = 'Idle'
  if (-not $p.WaitForExit(200000)) { $p.Kill(); throw "the scenes at $depth bit took too long" }
  $answer = Get-Content "$Work\mcp$depth.out" | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.id -eq 2 }
  $said = ($answer.result.content[0].text | ConvertFrom-Json).output
  if ($said.error) { throw "the scenes were not built: $($said.error)" }
  foreach ($line in $said.result -split '\|') { $name, $times = $line -split ' '; foreach ($t in $times) { $jobs += , @($project, $depth, $name, $t) } }
}
"$($jobs.Count) frames"
$running = @(); $failed = @()
foreach ($j in @($jobs) + @($null) * $AtOnce) {
  while ($running.Count -ge $AtOnce -or ($null -eq $j -and $running.Count) -or ($null -ne $j -and (Get-CimInstance Win32_OperatingSystem).FreeVirtualMemory -lt 12MB)) {
    Start-Sleep -Milliseconds 300
    $still = @(); foreach ($r in $running) { if ($r.p.HasExited) { $r.p.WaitForExit(); if ($r.p.ExitCode) { $failed += $r.out } } else { $still += $r } }; $running = $still
  }
  if ($null -eq $j) { break }
  $out = "$pics\$($j[2])-$($j[1])-$($j[3]).png"
  $p = Start-Process $Bae -ArgumentList 'render', "`"$($j[0])`"", '--comp', $j[2], '--time', $j[3], '-o', "`"$out`"", '--json', '--log', 'error' -PassThru -WindowStyle Hidden -RedirectStandardOutput "$out.json" -RedirectStandardError "$out.err"
  $null = $p.Handle; $p.PriorityClass = 'Idle'; $running += [pscustomobject]@{ p = $p; out = $out }
}
"$($failed.Count) failed"; $failed | Select-Object -First 5 | ForEach-Object { Split-Path -Leaf $_ }
$lines = [IO.File]::ReadAllLines("$Work\bae.txt"); "bae $($lines.Count) answers, $(($lines | ForEach-Object { ($_ -split "`t")[0] } | Sort-Object -Unique).Count) names"
