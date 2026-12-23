# Twenty installed AE plug-ins, picked at random, each loaded in BAE's runner and
# drawn once at each depth: which do not load, take too long or end the runner.
# Writes only below $Out.
#   powershell -ExecutionPolicy Bypass -File pick.ps1 [-Runner <bae-aex-runner.exe>] [-Count 20] [-Seed 1] [-Without "^S_"]
param(
  [string]$Runner = "",
  [string]$Search = "E:\bae-test",
  [string]$Out = "E:\bae-test\pick",
  [int]$Count = 20,
  [int]$Seed = 1,
  [int]$AtOnce = 4,
  [int]$Seconds = 90,
  # File names to leave out (a regular expression), e.g. "^S_" for Sapphire.
  [string]$Without = ""
)
if (-not $Runner) {
  $Runner = (Get-ChildItem $Search -Recurse -Filter bae-aex-runner.exe -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
}
Remove-Item -Recurse -Force $Out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $Out, "$Out\raw", "$Out\tmp" | Out-Null
$env:TEMP = "$Out\tmp"; $env:TMP = "$Out\tmp"
"runner $Runner  $((Get-Item $Runner).LastWriteTime)"
& $Runner scan 2>$null | Out-File -Encoding utf8 "$Out\scan.txt"
$all = Get-Content "$Out\scan.txt" | Where-Object { $_ -match ' \| ' } |
  ForEach-Object { ($_ -split ' \| ')[3] -replace '#\d+$', '' } | Sort-Object -Unique |
  Where-Object { -not $Without -or (Split-Path -Leaf $_) -notmatch $Without }
$files = $all | Get-Random -Count ([Math]::Min($Count, @($all).Count)) -SetSeed $Seed
"plug-in files $(@($all).Count), trying $(@($files).Count)"
$env:BAE_AEX_TRACE = "calls"
$running = @(); $i = 0
foreach ($f in @($files) + @($null) * $AtOnce) {
  while ($running.Count -ge $AtOnce -or ($null -eq $f -and $running.Count)) {
    Start-Sleep -Milliseconds 100
    $still = @()
    foreach ($r in $running) {
      if ($r.p.HasExited) { $r.p.WaitForExit(); Set-Content "$($r.o).exit" "$($r.p.ExitCode) $([int]((Get-Date) - $r.t).TotalSeconds)s" }
      elseif (((Get-Date) - $r.t).TotalSeconds -gt $Seconds) {
        # Only the one started here.
        $r.p.Kill(); Set-Content "$($r.o).exit" "timeout"
      } else { $still += $r }
    }
    $running = $still
  }
  if ($null -eq $f) { break }
  $i++; $o = "$Out\raw\{0:d2}" -f $i
  Set-Content -Encoding utf8 "$o.name" $f
  $p = Start-Process $Runner -ArgumentList 'try', "`"$f`"" -PassThru -WindowStyle Hidden -RedirectStandardOutput "$o.out" -RedirectStandardError "$o.err"
  # Without its handle taken now, PowerShell forgets the exit code.
  $null = $p.Handle
  $running += [pscustomobject]@{ p = $p; o = $o; t = Get-Date }
}
foreach ($n in Get-ChildItem "$Out\raw\*.name" | Sort-Object Name) {
  $b = $n.FullName -replace '\.name$', ''
  $tail = if (Test-Path "$b.err") { (Get-Content "$b.err" -Tail 1) } else { "" }
  "{0} | exit {1} | {2} | {3}" -f (Split-Path -Leaf $b), (Get-Content "$b.exit"), (Split-Path -Leaf (Get-Content $n.FullName)), $tail
}
