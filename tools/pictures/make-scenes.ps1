# Builds the scene layouts from the look of two boxes of the real layout (colours, glass, fonts only):
# every name, path, link and widget setting is made up. {SAMPLE} is replaced by the sample folder at run time.
param([string]$Src = "$env:APPDATA\DesktopShepherd\layout.json", [string]$Out = "$PSScriptRoot\layouts")
$ErrorActionPreference = 'Stop'
[System.Threading.Thread]::CurrentThread.CurrentCulture = [cultureinfo]::InvariantCulture
$real = Get-Content $Src -Raw | ConvertFrom-Json -AsHashtable
$iconT = $real.fences | Where-Object { $_.name -eq 'Games' } | Select-Object -First 1
$widT = $real.fences | Where-Object { $_.name -eq 'Weather' } | Select-Object -First 1
function Copy-Deep($o) { $o | ConvertTo-Json -Depth 100 | ConvertFrom-Json -AsHashtable }
$id = 100
function New-Box($tpl, $name, $x, $y, $w, $h, $change) {
    $f = Copy-Deep $tpl
    $script:id++
    $f.id = $script:id; $f.name = $name; $f.rect = @([double]$x, [double]$y, [double]$w, [double]$h)
    $f.expanded = $true; $f.locked = $false; $f.auto_sort = $false; $f.sel_tab = 0; $f.hotkey = 0; $f.page = 0
    $f.widget = $null; $f.folder = $null; $f.smart = $null; $f.kind_tabs = $false; $f.Remove('categories')
    $f.alpha = 150; $f.view = 0; $f.group_by = 0; $f.monitor_role = 0; $f.monitor_offset = @([double]$x, [double]$y)
    $f.tabs = @(@{ name = $name; items = @() })
    & $change $f
    $f
}
function Widget($kind, $data) { @{ kind = $kind; data = $data } }
$sys = 'C:\Windows\System32\'
$apps0 = @("${sys}calc.exe", "${sys}charmap.exe", "${sys}cmd.exe", "${sys}cleanmgr.exe", "${sys}magnify.exe", "C:\Windows\notepad.exe", "${sys}resmon.exe", "${sys}taskmgr.exe")
$apps = @('Calculator','Character Map','Command Prompt','Disk Cleanup','Magnifier','Notepad','Resource Monitor','Task Manager') | ForEach-Object { '{SAMPLE}\Apps\' + $_ + '.lnk' }
$london = @{ place = 'London'; lat = 51.5074; lon = -0.1278 }
function Scene-Overview {
    @(
        (New-Box $iconT 'Apps' 30 30 380 230 { param($f) $f.tabs = @(@{ name = 'Apps'; items = $apps }) }),
        (New-Box $iconT 'Documents' 30 280 380 330 { param($f) $f.folder = '{SAMPLE}\Documents'; $f.kind_tabs = $true; $f.tabs = @() }),
        (New-Box $iconT 'Website project' 30 630 380 260 { param($f) $f.folder = '{SAMPLE}\Website project'; $f.kind_tabs = $true; $f.tabs = @() }),
        (New-Box $widT 'Clock' 430 30 320 120 { param($f) $f.widget = Widget 'clock' @{} }),
        (New-Box $widT 'Calendar' 430 170 320 290 { param($f) $f.widget = Widget 'calendar' @{} }),
        (New-Box $widT 'Weather' 770 30 340 350 { param($f) $f.widget = Widget 'weather' @{ fahrenheit = $false; lat = $london.lat; lon = $london.lon; place = 'London'; places = @($london) } }),
        (New-Box $widT 'Stocks & currency' 770 400 340 220 { param($f) $f.widget = Widget 'quotes' @{ symbols = @(@{ name = 'Microsoft'; symbol = 'MSFT' }, @{ name = 'Apple'; symbol = 'AAPL' }, @{ name = 'Nvidia'; symbol = 'NVDA' }, @{ name = 'Euro in dollars'; symbol = 'EURUSD=X' }) } }),
        (New-Box $widT 'To do' 1130 30 300 230 { param($f) $f.widget = Widget 'todo' @{ items = @(@{ t = 'Book the train tickets'; d = $false }, @{ t = 'Call the garage'; d = $false }, @{ t = 'Water the plants'; d = $false }) } }),
        (New-Box $widT 'Note' 1130 280 300 250 { param($f) $f.widget = Widget 'note' @{ text = "Weekend`n- Book the train tickets`n- Call the garage`n- Finish the slides"; formatting = $true; paper = $true } })
    )
}
function Scene-Widgets {
    @(
        (New-Box $widT 'Clock' 30 30 300 140 { param($f) $f.widget = Widget 'clock' @{ face = 'analog' } }),
        (New-Box $widT 'Timer' 30 190 300 190 { param($f) $f.widget = Widget 'timer' @{} }),
        (New-Box $widT 'Note' 30 400 300 230 { param($f) $f.widget = Widget 'note' @{ text = "Shopping`n- Bread`n- Coffee`n- Tomatoes"; formatting = $true; paper = $true } }),
        (New-Box $widT 'Weather' 350 30 340 350 { param($f) $f.widget = Widget 'weather' @{ fahrenheit = $false; lat = $london.lat; lon = $london.lon; place = 'London'; places = @($london) } }),
        (New-Box $widT 'Stocks & currency' 350 400 340 230 { param($f) $f.widget = Widget 'quotes' @{ symbols = @(@{ name = 'Microsoft'; symbol = 'MSFT' }, @{ name = 'Nvidia'; symbol = 'NVDA' }, @{ name = 'Euro in dollars'; symbol = 'EURUSD=X' }) } }),
        (New-Box $widT 'Calendar' 710 30 320 290 { param($f) $f.widget = Widget 'calendar' @{} }),
        (New-Box $widT 'To do' 710 340 320 290 { param($f) $f.widget = Widget 'todo' @{ items = @(@{ t = 'Book the train tickets'; d = $true }, @{ t = 'Call the garage'; d = $false }, @{ t = 'Water the plants'; d = $false }) } })
    )
}
function Scene-Smart {
    @(
        (New-Box $iconT 'Reports (smart box)' 30 30 420 330 { param($f) $f.smart = @{ root = '{SAMPLE}\Documents'; depth = 3 }; $f.kind_tabs = $true; $f.sel_tab = 0; $f.categories = @(@{ name = 'Invoices'; exts = @('pdf'); pattern = '*invoice*'; days = 0; target = ''; min_mb = 0; max_mb = 0; kind = 0; sort = 0; sort_reverse = $false }, @{ name = 'Spreadsheets'; exts = @('xls', 'xlsx'); pattern = ''; days = 0; target = ''; min_mb = 0; max_mb = 0; kind = 0; sort = 0; sort_reverse = $false }, @{ name = 'Documents'; exts = @('doc', 'docx', 'txt'); pattern = ''; days = 0; target = ''; min_mb = 0; max_mb = 0; kind = 0; sort = 0; sort_reverse = $false }, @{ name = 'Slides'; exts = @('ppt', 'pptx'); pattern = ''; days = 0; target = ''; min_mb = 0; max_mb = 0; kind = 0; sort = 0; sort_reverse = $false }); $f.tabs = @() }),
        (New-Box $iconT 'Documents' 480 30 380 330 { param($f) $f.folder = '{SAMPLE}\Documents'; $f.kind_tabs = $true; $f.tabs = @() })
    )
}
function Save-Scene($name, $boxes) {
    $l = Copy-Deep $real
    $l.fences = @($boxes); $l.groups = @(); $l.look_presets = @(); $l.open_counts = @{}; $l.setup_positions = @{}
    $l.current_page = 0; $l.next_id = $script:id + 100
    $s = $l.settings
    foreach ($k in 'start_with_windows', 'desktop_menu', 'check_updates', 'sync_onedrive') { $s[$k] = $false }
    $s.language = 1; $s.theme = 1; $s.night_look = $null
    $l | ConvertTo-Json -Depth 100 | Set-Content (Join-Path $Out "scene-$name.json") -Encoding utf8NoBOM
}
New-Item -ItemType Directory -Force $Out | Out-Null
Save-Scene 'overview' (Scene-Overview); Save-Scene 'widgets' (Scene-Widgets); Save-Scene 'smart' (Scene-Smart)
Get-ChildItem $Out | ForEach-Object { '{0} {1}' -f $_.Name, $_.Length }
