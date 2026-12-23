# What every installed AE plug-in asks of its host: each one is tried in BAE's
# runner with every call recorded. Writes only below $Out.
#   powershell -ExecutionPolicy Bypass -File survey.ps1 [-Runner <bae-aex-runner.exe>] [-Out <folder>]
param(
  [string]$Runner = "",
  [string]$Search = "E:\bae-test",
  [string]$Out = "E:\bae-test\survey",
  [int]$AtOnce = 6,
  [int]$Seconds = 90
)
if (-not $Runner) {
  $Runner = (Get-ChildItem $Search -Recurse -Filter bae-aex-runner.exe -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
}
New-Item -ItemType Directory -Force $Out, "$Out\raw", "$Out\tmp" | Out-Null
$env:TEMP = "$Out\tmp"; $env:TMP = "$Out\tmp"
"runner $Runner  $((Get-Item $Runner).LastWriteTime)"
& $Runner scan 2>$null | Out-File -Encoding utf8 "$Out\scan.txt"
$files = Get-Content "$Out\scan.txt" | Where-Object { $_ -match ' \| ' -and $_ -notmatch 'mocha|cineware' } |
  ForEach-Object { ($_ -split ' \| ')[3] -replace '#\d+$', '' } | Sort-Object -Unique
"plug-in files $($files.Count)"
$env:BAE_AEX_TRACE = "calls"
$running = @(); $i = 0; $late = 0
foreach ($f in @($files) + @($null) * $AtOnce) {
  while ($running.Count -ge $AtOnce -or ($null -eq $f -and $running.Count)) {
    Start-Sleep -Milliseconds 100
    $still = @()
    foreach ($r in $running) {
      if ($r.p.HasExited) { Add-Content "$($r.o).err" "EXIT $($r.p.ExitCode)" }
      elseif (((Get-Date) - $r.t).TotalSeconds -gt $Seconds) {
        # Only the one started here.
        $r.p.Kill(); $late++; Add-Content "$($r.o).err" "EXIT timeout"
      } else { $still += $r }
    }
    $running = $still
  }
  if ($null -eq $f) { break }
  $i++; $o = "$Out\raw\{0:d4}" -f $i
  Set-Content -Encoding utf8 "$o.name" $f
  $p = Start-Process $Runner -ArgumentList 'try', "`"$f`"" -PassThru -WindowStyle Hidden -RedirectStandardOutput "$o.out" -RedirectStandardError "$o.err"
  $running += [pscustomobject]@{ p = $p; o = $o; t = Get-Date }
}
# One file: each kind of line once for each plug-in.
$w = New-Object IO.StreamWriter "$Out\survey.txt", $false, ([Text.UTF8Encoding]::new($false))
foreach ($n in Get-ChildItem "$Out\raw\*.name" | Sort-Object Name) {
  $b = $n.FullName -replace '\.name$', ''
  $w.WriteLine("FILE " + (Get-Content $n.FullName))
  $seen = @{}
  foreach ($e in 'out', 'err') { if (Test-Path "$b.$e") { foreach ($l in [IO.File]::ReadLines("$b.$e")) {
    $k = $l -replace '0x[0-9a-f]+|\(.*|\d+\.\d+', ''
    if ($l -match 'runner call' -and $seen.ContainsKey($k)) { continue }
    $seen[$k] = 1
    $w.WriteLine($l.Substring(0, [Math]::Min(260, $l.Length)))
  } } }
}
$w.Close()
Compress-Archive -Force "$Out\survey.txt", "$Out\scan.txt" "$Out\survey.zip"
"done $i, too slow $late, $Out\survey.zip $((Get-Item "$Out\survey.zip").Length) bytes"
