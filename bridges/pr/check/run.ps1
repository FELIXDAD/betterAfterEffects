# Runs the check in Premiere on its own: starts it, watches it, writes down what it says, ends it.
# 说明见 README.md。只结束自己打开的 Premiere 和 After Effects；它们已经开着时不开始。
# (PowerShell takes curly quotes for quotes: none in here.)
param(
    [string]$Premiere,
    [string]$AfterEffects,
    [switch]$NoAfterEffects,
    [int]$Restarts = 3,
    # Only these steps, by name.
    [string[]]$Only,
    # After how long a window without a button to go on is closed.
    [double]$WindowSeconds = 20,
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
using System.Text.RegularExpressions;
public static class BaeWindows {
    delegate bool Each(IntPtr window, IntPtr more);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr more);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int most);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int most);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr window, Each each, IntPtr more);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr a, StringBuilder text, uint flags, uint wait, out IntPtr result);
    // (#32770: a dialog. It may be called what the program is called.)
    static bool Own(string title, string kind, string main) { return title.StartsWith(main) && kind != "#32770"; }
    // What is written in the windows that are not the program's own.
    public static string Texts(int process, string main) {
        var all = new StringBuilder();
        Look(process, (window, title, kind) => {
            if (Own(title, kind, main)) return;
            all.Append("[" + title + "]\r\n");
            EnumChildWindows(window, delegate(IntPtr child, IntPtr more) {
                var text = new StringBuilder(8000); IntPtr result;
                SendMessageTimeout(child, 0x0D, new IntPtr(8000), text, 2, 500, out result);
                if (text.Length > 0) all.Append("  " + text.ToString().Replace("\r", "").Replace("\n", "\r\n  ") + "\r\n");
                return true;
            }, IntPtr.Zero);
        });
        return all.ToString();
    }
    static IntPtr asking = IntPtr.Zero, answer = IntPtr.Zero;
    // The first window with a button that says yes: its title and the button. It waits for
    // somebody; one that shows how far something is has none.
    public static string Asks(int process, string main, string yes) {
        asking = answer = IntPtr.Zero;
        string found = "";
        Look(process, (window, title, kind) => {
            if (Own(title, kind, main) || found != "") return;
            EnumChildWindows(window, delegate(IntPtr child, IntPtr more) {
                var text = new StringBuilder(200); IntPtr result;
                SendMessageTimeout(child, 0x0D, new IntPtr(200), text, 2, 500, out result);
                if (!Regex.IsMatch(text.ToString().Replace("&", ""), yes, RegexOptions.IgnoreCase)) return true;
                asking = window; answer = child; found = title + ": " + text;
                return false;
            }, IntPtr.Zero);
        });
        return found;
    }
    // Presses that button: as a click, as what the click tells the window, or (false) by a key
    // that the caller sends.
    public static bool Press(int time) {
        if (!IsWindow(answer)) return true;
        if (time == 1) PostMessage(answer, 0xF5, IntPtr.Zero, IntPtr.Zero);
        else if (time == 2) PostMessage(asking, 0x111, new IntPtr(GetDlgCtrlID(answer) & 0xFFFF), answer);
        else { SetForegroundWindow(asking); return false; }
        return true;
    }
    // Whether keys go to this process now. (Windows may refuse to bring a window forward.)
    public static bool HasKeys(int process) {
        uint owner; GetWindowThreadProcessId(GetForegroundWindow(), out owner);
        return owner == (uint)process;
    }
    static void Look(int process, Action<IntPtr, string, string> f) {
        EnumWindows(delegate(IntPtr window, IntPtr more) {
            uint owner; GetWindowThreadProcessId(window, out owner);
            if (owner == (uint)process && IsWindowVisible(window)) {
                var title = new StringBuilder(300); var kind = new StringBuilder(100);
                GetWindowText(window, title, 300); GetClassName(window, kind, 100);
                if (title.Length > 0) f(window, title.ToString(), kind.ToString());
            }
            return true;
        }, IntPtr.Zero);
    }
    public static string[] Of(int process) {
        var all = new List<string>();
        Look(process, (window, title, kind) => all.Add(title + " [" + kind + "]"));
        return all.ToArray();
    }
    // Asks the windows that are not the program's own to close; or brings the first of them
    // forward, for a key. Not the ones to leave alone.
    public static void Close(int process, string main, string leave, bool forward) {
        bool done = false;
        Look(process, (window, title, kind) => {
            if (Own(title, kind, main) || done || Regex.IsMatch(title, leave, RegexOptions.IgnoreCase)) return;
            if (forward) { SetForegroundWindow(window); done = true; }
            else PostMessage(window, 0x10, IntPtr.Zero, IntPtr.Zero);
        });
    }
}
'@
}

function Windows($process) {
    try { return [BaeWindows]::Of($process.Id) } catch { return @() }
}

# How far something is, and what lies over the program: to close one of these would call off what
# the step is about. (Closing the first of them did: no sequence came of any XML.)
$progress = '^(OS_|DroverLord|导入文件|打开项目|保存项目|正在|编码|import(ing)? files?|open(ing)? project|sav(e|ing) project|encoding|exporting|导出)'

# What waits for somebody: not the program itself. (Its own title begins with its name.)
function Dialogs($windows) { return @($windows | Where-Object { $_ -notmatch '^Adobe Premiere.*[[](?!#32770)' -and $_ -notmatch $progress }) }

# One that only its owner may answer.
$private = 'sign in|log in|licen|creative cloud|登录|许可|授权|试用|订阅'
# What a button says that goes on.
$yes = '^(确定|是|继续|ok|yes|continue)( *[(][a-z][)])?$'

$dialogs = ''
$dialogSince = Get-Date
$asked = 0
# A window that stands there is written down and answered: where it has a button to go on, that is
# pressed after a moment. Another one after a while is closed, politely first, then with Esc, then
# with Enter.
function Tend($process, $windows, [string]$at, [double]$patience) {
    if ($Rehearsal) { return }
    $asks = try { [BaeWindows]::Asks($process.Id, 'Adobe Premiere', $yes) } catch { '' }
    $now = if ($asks) { $asks } else { (Dialogs $windows) -join '|' }
    if ($now -ne $script:dialogs) { $script:dialogs = $now; $script:dialogSince = Get-Date; $script:asked = 0; return }
    if ($asks) { $patience = [Math]::Min(3, $patience) }
    if (-not $now -or ((Get-Date) - $script:dialogSince).TotalSeconds -lt $patience * (1 + $script:asked)) { return }
    if ($script:asked -ge 3) { return }
    $text = try { [BaeWindows]::Texts($process.Id, 'Adobe Premiere') } catch { $_.Exception.Message }
    if ($now -match $private -or $text -match $private) { Picture 'private'; Finish 2 "停了：Premiere 在等人登录或者确认授权，这个脚本不碰。窗口：$now" }
    $script:asked++
    Picture "$at-window"
    Say $(if ($asks) { "「$at」时有窗口在问，按它的按钮（第 $($script:asked) 次）：$now" } else { "「$at」时有窗口挡着，关掉它（第 $($script:asked) 次）：$now" })
    [IO.File]::AppendAllText((Join-Path $results 'windows.txt'), "$at`t$now`r`n$text`r`n", $plain)
    try {
        if ($asks) { if ([BaeWindows]::Press($script:asked)) { return } }
        else {
            [BaeWindows]::Close($process.Id, 'Adobe Premiere', $progress, $script:asked -ne 1)
            if ($script:asked -eq 1) { return }
        }
        Start-Sleep -Milliseconds 300
        Add-Type -AssemblyName System.Windows.Forms
        # The key goes to whatever is in front: only where that is the Premiere opened here.
        if (-not [BaeWindows]::HasKeys($process.Id)) { Say '最前面不是这里打开的 Premiere，不按键。'; return }
        [System.Windows.Forms.SendKeys]::SendWait($(if (-not $asks -and $script:asked -eq 2) { '{ESC}' } else { '{ENTER}' }))
    } catch { Say "关不掉：$($_.Exception.Message)" }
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
# (`powershell -File` hands "a,b,c" over as one name.)
$Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ } | ForEach-Object { $_.Trim() })
if ($Only.Count) { [IO.File]::WriteAllText((Join-Path $results 'only.json'), (ConvertTo-Json @($Only)), $plain) }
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
    $starts = 0
    $withProject = $false
    $over = $false
    # Another check can bring something to look at in the open Premiere, a step's keys, and
    # something to do with the results at the end (../sample).
    $look = Join-Path $root 'menus.ps1'
    $keys = Join-Path $root 'keys.ps1'
    if (Test-Path $keys) { . $keys } else { $keys = $null }
    while (-not $over) {
        if ($starts -gt $Restarts) { Finish 2 "停了：Premiere 重开了 $Restarts 次还是不行，原因见下面没成的那几步。" }
        $starts++
        Remove-Item $now -ErrorAction SilentlyContinue
        Get-ChildItem $results -Filter 'runner-*.lock' | Remove-Item
        Say "打开 Premiere（第 $starts 次）：$Premiere"
        # Without a project: a path after the program's name it does not take (26.0.2: "does not
        # exist"). Should the check not start that way, once with a project, as a double click does.
        $dialogs = ''
        if ($PremiereArguments) { $ours = Start-Process $Premiere -ArgumentList $PremiereArguments -PassThru }
        elseif (-not $withProject) { $ours = Start-Process $Premiere -PassThru }
        else {
            Start-Process (Join-Path $root 'files\ae.prproj')
            $ours = $null
            foreach ($i in 1..60) {
                Start-Sleep 1
                $ours = @(Get-Process 'Adobe Premiere Pro' -ErrorAction SilentlyContinue)[0]
                if ($ours) { break }
            }
            if (-not $ours) { Finish 2 '停了：打开 .prproj 以后没有看到 Premiere。' }
        }
        $began = Get-Date
        $seen = ''
        while ($true) {
            Start-Sleep -Milliseconds 1000
            if (Test-Path (Join-Path $results 'finished.json')) { $over = $true; break }
            $broken = Read-Json (Join-Path $results 'broken.json')
            if ($broken) { Finish 2 "停了：脚本没有加载。Premiere 的回答：$($broken.answer)" }
            $step = Read-Json $now
            $windows = @(Windows $ours)
            if (($windows -join '|') -ne $seen) {
                $seen = $windows -join '|'
                Say ('窗口：' + $seen)
                if ($windows.Count -gt 1) { Picture $(if ($step) { $step.step } else { 'start' }) }
            }
            # (A movie that is written has a window of its own with how far it is.)
            $writes = $step -and $step.step -match '^(movie|sound)_'
            Tend $ours $windows $(if ($step) { $step.step } else { 'start' }) $(if ($writes) { 240 } else { $WindowSeconds })
            if ($ours.HasExited) {
                # (The step it was in when it ended: another one may have begun since the look above.)
                $step = Read-Json $now
                if (-not $step) { Finish 2 "停了：Premiere 打开后自己退出了（退出码 $($ours.ExitCode)），一步都没开始。" }
                Say "Premiere 在「$($step.step)」这一步自己退出了。"
                Write-Step $step.step 'Premiere 自己退出了' $windows
                break
            }
            if (-not $step) {
                if (((Get-Date) - $began).TotalMinutes -gt $StartMinutes) {
                    Picture 'not-started'
                    if ($withProject) {
                        Finish 2 "停了：Premiere 开着，但里面的检查没有启动。看截图里是不是有窗口在等人（登录、更新、欢迎页）。没有的话，在 Premiere 里点「窗口 > 扩展 > BAE check」，会从头跑。"
                    }
                    $withProject = $true
                    Say '检查没有启动，带着一个工程再开一次。'
                    break
                }
                continue
            }
            if ($look -and (Test-Path $look) -and (Test-Path (Join-Path $steps 'about.json'))) {
                try { & $look -ProcessId $ours.Id -To (Join-Path $results 'menus.txt') } catch { Say "没能读菜单：$($_.Exception.Message)" }
                $look = $null
            }
            if ($keys) { Press-Asked $ours.Id $Premiere $results }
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
    # (With -Only: the project of an earlier run, put into files.)
    $given = Join-Path $root 'files\check.prproj'
    if (-not (Test-Path (Join-Path $results 'check.prproj')) -and (Test-Path $given)) { Copy-Item $given $results }
    if (-not $NoAfterEffects -and (Test-Path (Join-Path $results 'check.prproj'))) {
        if (-not $AfterEffects) { $AfterEffects = Newest 'Adobe After Effects*' 'AfterFX.exe' }
        if (-not $AfterEffects) { Say '没有找到 After Effects，跳过。' }
        elseif (Get-Process 'AfterFX' -ErrorAction SilentlyContinue) { Say 'After Effects 正开着，跳过它这一半。' }
        else {
            $run = Join-Path $results 'ae_run.jsx'
            $slashes = $root -replace '\\', '/'
            $first = "var f = new File(`"$slashes/results/ae0.txt`"); f.open(`"w`"); f.write(`"started`"); f.close();"
            [IO.File]::WriteAllText($run, "$first `$.global.BAECheckRoot = `"$slashes`"; `$.evalFile(new File(`"$slashes/ae.jsx`"));", $plain)
            Say "打开 After Effects：$AfterEffects"
            $ours = Start-Process $AfterEffects -ArgumentList '-r', ('"' + $run + '"') -PassThru
            $began = Get-Date
            while (-not $ours.HasExited -and ((Get-Date) - $began).TotalMinutes -lt $AfterEffectsMinutes) { Start-Sleep 2 }
            if (-not $ours.HasExited) {
                Picture 'after-effects'
                Say ('After Effects 没有做完，窗口：' + (@(Windows $ours) -join '|'))
            } else {
                Say "After Effects 自己退出了，退出码 $($ours.ExitCode)，开了 $([int]((Get-Date) - $began).TotalSeconds) 秒。"
            }
            if (-not (Test-Path (Join-Path $results 'ae.txt'))) {
                Say "After Effects 没有写下任何结果。脚本开始跑了没有：$(Test-Path (Join-Path $results 'ae0.txt'))"
            }
            End-Ours
        }
    }
    $after = Join-Path $root 'after.ps1'
    if (Test-Path $after) { try { & $after -Results $results } catch { Say "没能整理结果：$($_.Exception.Message)" } }
    Finish 0 '跑完了。'
} catch {
    Finish 2 "停了：脚本自己出错。$($_.Exception.Message)（第 $($_.InvocationInfo.ScriptLineNumber) 行）"
}
