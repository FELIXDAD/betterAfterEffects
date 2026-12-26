# Runs the check in Premiere on its own: starts it, watches it, writes down what it says, ends it.
# 说明见 README.md。只结束自己打开的 Premiere 和 After Effects；它们已经开着时不开始。
# (PowerShell takes curly quotes for quotes: none in here.)
param(
    [string]$Premiere,
    [string]$AfterEffects,
    [switch]$NoAfterEffects,
    [int]$Restarts = 3,
    [double]$StartMinutes = 6,
    [double]$AfterEffectsMinutes = 15,
    # A slow computer: 2 waits twice as long for every step.
    [double]$Patience = 1,
    # For the test of this script: a stand-in that is no Adobe program.
    [string[]]$PremiereArguments,
    [string]$Extensions = (Join-Path $env:APPDATA 'Adobe\CEP\extensions'),
    [switch]$Rehearsal
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$results = Join-Path $root 'results'
$steps = Join-Path $results 'steps'
$extension = Join-Path $Extensions 'org.bae.prcheck'
$ours = $null
$debugBefore = @{}
$plain = New-Object System.Text.UTF8Encoding($false)

function Say([string]$text) {
    $line = '{0:HH:mm:ss}  {1}' -f (Get-Date), $text
    Write-Host $line
    if (Test-Path $results) { [IO.File]::AppendAllText((Join-Path $results 'log.txt'), $line + "`r`n", $plain) }
}

function Read-Json([string]$file) {
    try { return [IO.File]::ReadAllText($file) | ConvertFrom-Json } catch { return $null }
}

function Write-Step([string]$name, [string]$why, $windows) {
    $file = Join-Path $steps ($name + '.json')
    if (Test-Path $file) { return }
    $text = @{ step = $name; error = $why; windows = @($windows) } | ConvertTo-Json
    [IO.File]::WriteAllText($file, $text, $plain)
}

if (-not ('BaeWindows' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class BaeWindows {
    delegate bool Each(IntPtr window, IntPtr more);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr more);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int most);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int most);
    public static string[] Of(int process) {
        var all = new List<string>();
        EnumWindows(delegate(IntPtr window, IntPtr more) {
            uint owner; GetWindowThreadProcessId(window, out owner);
            if (owner == (uint)process && IsWindowVisible(window)) {
                var title = new StringBuilder(300); var kind = new StringBuilder(100);
                GetWindowText(window, title, 300); GetClassName(window, kind, 100);
                if (title.Length > 0) all.Add(title + " [" + kind + "]");
            }
            return true;
        }, IntPtr.Zero);
        return all.ToArray();
    }
}
'@
}

function Windows($process) {
    try { return [BaeWindows]::Of($process.Id) } catch { return @() }
}

$pictures = 0
function Picture([string]$name) {
    if ($Rehearsal -or $script:pictures -ge 40) { return }
    $script:pictures++
    try {
        Add-Type -AssemblyName System.Windows.Forms, System.Drawing
        $all = [System.Windows.Forms.SystemInformation]::VirtualScreen
        $image = New-Object System.Drawing.Bitmap $all.Width, $all.Height
        $draw = [System.Drawing.Graphics]::FromImage($image)
        $draw.CopyFromScreen($all.Location, [System.Drawing.Point]::Empty, $all.Size)
        $image.Save((Join-Path $results ('screen-{0:00}-{1}.png' -f $script:pictures, $name)))
        $draw.Dispose(); $image.Dispose()
    } catch { Say "没能截屏（屏幕可能锁着）：$($_.Exception.Message)" }
}

function End-Ours {
    $p = $script:ours
    $script:ours = $null
    if (-not $p -or $p.HasExited) { return }
    # Its projects are copies in the results: nothing of the user's is lost.
    try { [void]$p.CloseMainWindow() } catch { }
    if (-not $p.WaitForExit(30000)) { $p.Kill(); [void]$p.WaitForExit(30000) }
}

function Restore {
    End-Ours
    if (Test-Path $extension) { Remove-Item -Recurse -Force $extension }
    foreach ($key in $debugBefore.Keys) {
        if ($null -eq $debugBefore[$key]) { Remove-ItemProperty -Path $key -Name PlayerDebugMode -ErrorAction SilentlyContinue }
        else { Set-ItemProperty -Path $key -Name PlayerDebugMode -Value $debugBefore[$key] }
    }
    $debugBefore.Clear()
}

function Finish([int]$code, [string]$why) {
    Restore
    $lines = @($why, '')
    foreach ($f in @(Get-ChildItem $steps -Filter *.json -ErrorAction SilentlyContinue | Sort-Object LastWriteTime)) {
        $s = Read-Json $f.FullName
        $what = if ($s.error) { "没成：$($s.error)" } elseif ($s.skipped) { "没做：$($s.skipped)" } else { "做完，$($s.seconds) 秒" }
        $lines += '{0}  {1}' -f $f.BaseName.PadRight(18), $what
    }
    if (Test-Path (Join-Path $results 'ae.txt')) { $lines += ''; $lines += 'After Effects:'; $lines += [IO.File]::ReadAllLines((Join-Path $results 'ae.txt')) }
    [IO.File]::WriteAllLines((Join-Path $results 'RESULT.txt'), [string[]]$lines, (New-Object System.Text.UTF8Encoding($true)))
    Say $why
    Say "结果在 $results，看 RESULT.txt；整个文件夹交回来。"
    exit $code
}

# --- before anything is changed -------------------------------------------------------------

function Newest([string]$pattern, [string]$exe) {
    $all = Get-ChildItem (Join-Path $env:ProgramFiles 'Adobe') -Directory -Filter $pattern -ErrorAction SilentlyContinue |
        ForEach-Object { Get-ChildItem $_.FullName -Filter $exe -Recurse -Depth 2 -ErrorAction SilentlyContinue } |
        Sort-Object { [version]$_.VersionInfo.FileVersionRaw }
    if ($all) { return @($all)[-1].FullName }
}

if (Test-Path $results) { Rename-Item $results ('results-{0:MMdd-HHmmss}' -f (Get-Date)) }
[void](New-Item -ItemType Directory -Force $steps)
if (-not $Premiere) { $Premiere = Newest 'Adobe Premiere Pro*' 'Adobe Premiere Pro.exe' }
if (-not $Premiere) { Finish 3 '没有找到 Premiere。用 -Premiere 指出它的 .exe。' }
if (-not $Rehearsal) {
    if (Get-Process 'Adobe Premiere Pro' -ErrorAction SilentlyContinue) { Finish 3 'Premiere 正开着。存好工程，关掉它，再运行一次。' }
    if ($root -match '[^\x20-\x7e]') { Finish 3 '文件夹的路径里有中文或特殊字符。换到例如 D:\AITEMP\bae-pr-check 再运行。' }
    $drive = Get-PSDrive ($root.Substring(0, 1))
    if ($drive.Free -lt 8GB) { Finish 3 ('磁盘只剩 {0:0.0} GB，要 8 GB。' -f ($drive.Free / 1GB)) }
}

try {
    # The projects say where their footage is: here.
    $url = ($root -replace '\\', '/') -replace ' ', '%20' -replace '^([A-Za-z]):', '$1%3a'
    foreach ($f in Get-ChildItem (Join-Path $root 'files') -Filter *.template) {
        $text = [IO.File]::ReadAllText($f.FullName).Replace('@ROOTURL@', $url).Replace('@ROOT@', $root)
        $to = Join-Path $f.DirectoryName $f.BaseName
        $bytes = $plain.GetBytes($text)
        if ($to -like '*.prproj') {
            $out = [IO.File]::Create($to)
            $zip = New-Object IO.Compression.GZipStream($out, [IO.Compression.CompressionMode]::Compress)
            $zip.Write($bytes, 0, $bytes.Length); $zip.Dispose(); $out.Dispose()
        } else { [IO.File]::WriteAllBytes($to, $bytes) }
    }
    $live = Join-Path $root 'files\live\a.mov'
    if ((Test-Path "$live.keep") -and -not (Test-Path $live)) { Copy-Item "$live.keep" $live }

    if (Test-Path $extension) { Remove-Item -Recurse -Force $extension }
    [void](New-Item -ItemType Directory -Force $Extensions)
    Copy-Item -Recurse (Join-Path $root 'extension') $extension
    [IO.File]::WriteAllText((Join-Path $extension 'root.txt'), $root, $plain)
    if (-not $Rehearsal) {
        # Adobe loads an extension that is not signed only with this.
        foreach ($n in 8..14) {
            $key = "HKCU:\Software\Adobe\CSXS.$n"
            if (-not (Test-Path $key)) { [void](New-Item -Force $key) }
            $debugBefore[$key] = (Get-ItemProperty $key).PlayerDebugMode
            Set-ItemProperty -Path $key -Name PlayerDebugMode -Value '1'
        }
    }

    # --- Premiere --------------------------------------------------------------------------
    $now = Join-Path $results 'now.json'
    $first = '"' + (Join-Path $root 'files\ae.prproj') + '"'
    $starts = 0
    $over = $false
    while (-not $over) {
        if ($starts -gt $Restarts) { Finish 2 "停了：Premiere 重开了 $Restarts 次还是不行，原因见下面没成的那几步。" }
        $starts++
        Remove-Item $now -ErrorAction SilentlyContinue
        Get-ChildItem $results -Filter 'runner-*.lock' | Remove-Item
        Say "打开 Premiere（第 $starts 次）：$Premiere"
        # (The second time without a project, should that be what it does not like.)
        $with = if ($PremiereArguments) { $PremiereArguments } elseif ($starts -ne 2) { @($first) } else { @() }
        $ours = if ($with.Count) { Start-Process $Premiere -ArgumentList $with -PassThru } else { Start-Process $Premiere -PassThru }
        $began = Get-Date
        $seen = ''
        while ($true) {
            Start-Sleep -Milliseconds 1000
            if (Test-Path (Join-Path $results 'finished.json')) { $over = $true; break }
            $broken = Read-Json (Join-Path $results 'broken.json')
            if ($broken) { Finish 2 "停了：$($broken.error)。Premiere 的回答：$($broken.answer)" }
            $step = Read-Json $now
            $windows = @(Windows $ours)
            if (($windows -join '|') -ne $seen) {
                $seen = $windows -join '|'
                Say ('窗口：' + $seen)
                if ($windows.Count -gt 1) { Picture $(if ($step) { $step.step } else { 'start' }) }
            }
            if ($ours.HasExited) {
                if (-not $step) { Finish 2 "停了：Premiere 打开后自己退出了（退出码 $($ours.ExitCode)），一步都没开始。" }
                Say "Premiere 在「$($step.step)」这一步自己退出了。"
                Write-Step $step.step 'Premiere 自己退出了' $windows
                break
            }
            if (-not $step) {
                if (((Get-Date) - $began).TotalMinutes -gt $StartMinutes) {
                    Picture 'not-started'
                    if ($starts -ge 2) {
                        Finish 2 "停了：Premiere 开着，但里面的检查没有启动。看截图里是不是有窗口在等人（登录、更新、欢迎页）。没有的话，在 Premiere 里点「窗口 > 扩展 > BAE check」，会从头跑。"
                    }
                    Say '检查没有启动，换一种方式再开一次。'
                    break
                }
                continue
            }
            $minutes = ([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() - $step.began) / 60000
            if ($minutes -gt $step.minutes * $Patience -and -not (Test-Path (Join-Path $steps ($step.step + '.json')))) {
                Picture $step.step
                Say "「$($step.step)」过了 $($step.minutes) 分钟没有做完。"
                Write-Step $step.step "过了 $($step.minutes) 分钟没有做完，多半是有窗口在等人，看截图" $windows
                break
            }
        }
        End-Ours
    }

    # --- After Effects ---------------------------------------------------------------------
    if (-not $NoAfterEffects -and (Test-Path (Join-Path $results 'check.prproj'))) {
        if (-not $AfterEffects) { $AfterEffects = Newest 'Adobe After Effects*' 'AfterFX.exe' }
        if (-not $AfterEffects) { Say '没有找到 After Effects，跳过。' }
        elseif (Get-Process 'AfterFX' -ErrorAction SilentlyContinue) { Say 'After Effects 正开着，跳过它这一半。' }
        else {
            $run = Join-Path $results 'ae_run.jsx'
            $slashes = $root -replace '\\', '/'
            [IO.File]::WriteAllText($run, "`$.global.BAECheckRoot = `"$slashes`"; `$.evalFile(new File(`"$slashes/ae.jsx`"));", $plain)
            Say "打开 After Effects：$AfterEffects"
            $ours = Start-Process $AfterEffects -ArgumentList '-r', ('"' + $run + '"') -PassThru
            $began = Get-Date
            while (-not $ours.HasExited -and ((Get-Date) - $began).TotalMinutes -lt $AfterEffectsMinutes) { Start-Sleep 2 }
            if (-not $ours.HasExited) {
                Picture 'after-effects'
                Say ('After Effects 没有做完，窗口：' + (@(Windows $ours) -join '|'))
            }
            End-Ours
        }
    }
    Finish 0 '跑完了。'
} catch {
    Finish 2 "停了：脚本自己出错。$($_.Exception.Message)（第 $($_.InvocationInfo.ScriptLineNumber) 行）"
}
