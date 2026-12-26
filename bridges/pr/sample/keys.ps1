# Presses the keys a step asks for (results\press.json) in the Premiere opened here: by what they do
# (`cmd.edit.rippledelete`), with the keys the user of this computer has for that. Before every key it
# looks whether that Premiere is in front, waits a while for it, and otherwise presses nothing and
# says so. run.ps1 of ../check has it (a dot in front) and the class BaeWindows.
$script:keymap = $null

# What the keys are called for SendKeys. (Premiere numbers its own; from 2147483648 on a character.)
$script:named = @{ 1 = ' '; 2 = '{BACKSPACE}'; 3 = '{TAB}'; 4 = '{ENTER}'; 35 = '{DELETE}'; 36 = '{HOME}'; 37 = '{END}'
    38 = '{PGUP}'; 39 = '{PGDN}'; 42 = '{LEFT}'; 43 = '{RIGHT}'; 44 = '{UP}'; 45 = '{DOWN}' }

function Key-Name([long]$number) {
    if ($number -lt 2147483648) { return $script:named[[int]$number] }
    $c = ([string][char]($number - 2147483648)).ToLowerInvariant()
    if ('+^%~(){}[]'.Contains($c)) { return "{$c}" } else { return $c }
}

# Command -> keys, of a file of shortcuts. One that is for a panel only counts when no other is there.
function Read-Keymap([string]$file) {
    [xml]$x = [IO.File]::ReadAllText($file)
    $all = @{}
    foreach ($context in $x.PremiereData.shortcuts.ChildNodes) {
        if ($context.LocalName -notlike 'context.*') { continue }
        $wide = $context.LocalName -eq 'context.global'
        foreach ($i in $context.ChildNodes) {
            if ($i.LocalName -notlike 'item.*' -or -not $i.virtualkey) { continue }
            $key = Key-Name ([long]$i.virtualkey)
            if (-not $key) { continue }
            $with = ''
            if ($i.'modifier.ctrl' -eq 'true') { $with += '^' }
            if ($i.'modifier.alt' -eq 'true') { $with += '%' }
            if ($i.'modifier.shift' -eq 'true') { $with += '+' }
            if ($wide -or -not $all.ContainsKey($i.commandname)) { $all[$i.commandname] = $with + $key }
        }
    }
    return $all
}

# The shortcuts this computer's Premiere has now: its settings name the file, the user's own come first.
function Find-Keymap([string]$program) {
    $install = Split-Path $program
    $settings = Get-ChildItem (Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Adobe\Premiere Pro') -Recurse -File -Filter 'Adobe Premiere Pro Prefs' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime | Select-Object -Last 1
    $name = 'Adobe Premiere Pro Defaults.kys'
    $places = @()
    if ($settings) {
        $m = [regex]::Match([IO.File]::ReadAllText($settings.FullName), '<FE\.Prefs\.Shortcuts\.Filename>([^<]+)<')
        if ($m.Success) { $name = Split-Path ([Net.WebUtility]::HtmlDecode($m.Groups[1].Value)) -Leaf }
        $places += Get-ChildItem $settings.DirectoryName -Recurse -File -Filter $name -ErrorAction SilentlyContinue
    }
    $places += Get-ChildItem (Join-Path $install 'Keyboard Shortcuts') -Recurse -File -Filter $name -ErrorAction SilentlyContinue | Sort-Object { $_.DirectoryName -notmatch '\\zh$' }
    return @($places)[0]
}

function Press-Asked([int]$process, [string]$program, [string]$results, [int]$patience = 40) {
    $file = Join-Path $results 'press.json'
    if (-not (Test-Path $file)) { return }
    $asked = Get-Content $file -Raw -Encoding UTF8 | ConvertFrom-Json
    Remove-Item $file
    $done = @()
    $why = ''
    if (-not $script:keymap) {
        $own = Find-Keymap $program
        if ($own) { $script:keymap = Read-Keymap $own.FullName; Say "键位表：$($own.Name)，$($script:keymap.Count) 条" } else { $script:keymap = @{} }
    }
    Add-Type -AssemblyName System.Windows.Forms
    foreach ($command in $asked.commands) {
        $key = $script:keymap[$command]
        if (-not $key) { $why = "no key for $command"; break }
        $until = (Get-Date).AddSeconds($patience)
        while (-not [BaeWindows]::HasKeys($process) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 300 }
        if (-not [BaeWindows]::HasKeys($process)) { $why = 'Premiere is not in front'; Say "「$($asked.step)」：最前面不是这里打开的 Premiere，不按键，跳过。"; break }
        [System.Windows.Forms.SendKeys]::SendWait($key)
        $done += "$command=$key"
        Start-Sleep -Milliseconds 400
    }
    $answer = @{ ok = (-not $why); pressed = $done; why = $why } | ConvertTo-Json -Compress
    [IO.File]::WriteAllText((Join-Path $results 'pressed.json.part'), $answer, (New-Object System.Text.UTF8Encoding($false)))
    Move-Item -Force (Join-Path $results 'pressed.json.part') (Join-Path $results 'pressed.json')
}
