# Compares the memory and processor use of two versions of DesktopShepherd on this PC, each with a copy of
# the same saved layout, and the new version again with every edge effect and with real frosted glass
# switched on for all boxes.
#
#   pwsh -File tools\compare_versions.ps1 -Old C:\t\1.0.32\DesktopShepherd.exe -New C:\t\2.0.0\DesktopShepherd.exe
#
# Leave the PC alone while it runs (about 20 minutes): it shows the desktop, because covered boxes pause,
# and the screen must stay on. It works on portable copies in a temporary folder and never changes the
# real layout. The installed program is asked to quit first and started again at the end, also after an error.
param(
    [Parameter(Mandatory = $true)][string]$Old,
    [Parameter(Mandatory = $true)][string]$New,
    [string]$Layout = (Join-Path $env:APPDATA 'DesktopShepherd\layout.json'),
    [int]$SettleSeconds = 90,     # start-up work (icons, menu helper after 20 s) is over by then
    [int]$MeasureSeconds = 120,
    [int]$HoverX = 0,             # a point inside a box, in pixels: also measures while the mouse circles there
    [int]$HoverY = 0,
    [string]$OutDir = (Join-Path (Split-Path $PSScriptRoot -Parent) 'profile')
)
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion.Major -lt 7) { throw 'Run it with pwsh (PowerShell 7): older versions change the layout file when they write it.' }
[System.Threading.Thread]::CurrentThread.CurrentCulture = [cultureinfo]::InvariantCulture
foreach ($f in $Old, $New, $Layout) { if (-not (Test-Path $f)) { throw "Not found: $f" } }
$stop = Join-Path (Split-Path $PSScriptRoot -Parent) 'scripts\stop.ps1'
$cores = [Environment]::ProcessorCount

function Get-Copies { @(Get-CimInstance Win32_Process -Filter "Name='desktopshepherd.exe'") }

function Get-GpuMb([int]$id) {
    try {
        $s = (Get-Counter "\GPU Process Memory(pid_${id}_*)\Dedicated Usage").CounterSamples
        ($s | Measure-Object CookedValue -Sum).Sum / 1MB
    } catch { [double]::NaN }
}

function Measure-Run([string]$name, [string]$exe, [scriptblock]$change) {
    $dir = Join-Path $work ($name -replace '[^A-Za-z0-9]+', '-')
    New-Item -ItemType Directory -Force (Join-Path $dir 'data') | Out-Null
    $copy = Join-Path $dir 'DesktopShepherd.exe'
    Copy-Item $exe $copy
    Set-Content (Join-Path $dir 'portable.txt') ''
    $l = Get-Content $Layout -Raw | ConvertFrom-Json -AsHashtable
    # A test copy must not register itself, share its layout or go looking for updates.
    foreach ($k in 'start_with_windows', 'desktop_menu', 'check_updates', 'sync_onedrive') { $l.settings[$k] = $false }
    foreach ($b in $l.fences) { & $change $b }
    $l | ConvertTo-Json -Depth 100 | Set-Content (Join-Path $dir 'data\layout.json') -Encoding utf8NoBOM

    Start-Process $copy -WorkingDirectory $dir
    Start-Sleep 5
    (New-Object -ComObject Shell.Application).MinimizeAll()
    Start-Sleep $SettleSeconds
    $first = @{}
    foreach ($w in Get-Copies) { $first[[int]$w.ProcessId] = (Get-Process -Id $w.ProcessId).TotalProcessorTime.TotalMilliseconds }
    $t0 = Get-Date
    Start-Sleep $MeasureSeconds
    foreach ($w in Get-Copies) {
        $p = Get-Process -Id $w.ProcessId
        $role = if ($w.CommandLine -match '--worker') { 'main' } elseif ($w.CommandLine -match '--shell-menu') { 'menu helper' } else { 'supervisor' }
        $cpu = if ($first.ContainsKey($p.Id)) { ($p.TotalProcessorTime.TotalMilliseconds - $first[$p.Id]) / ((Get-Date) - $t0).TotalMilliseconds / $cores * 100 } else { [double]::NaN }
        [pscustomobject]@{
            run = $name; process = $role
            private_mb = [math]::Round($p.PrivateMemorySize64 / 1MB, 1); in_ram_mb = [math]::Round($p.WorkingSet64 / 1MB, 1)
            graphics_mb = [math]::Round((Get-GpuMb $p.Id), 1); cpu_percent = [math]::Round($cpu, 4)
            handles = $p.HandleCount; threads = $p.Threads.Count
        }
    }
    if ($HoverX -gt 0 -and $HoverY -gt 0) {
        Write-Host "$name, mouse over a box:"
        & (Join-Path $PSScriptRoot 'measure_hover_cpu.ps1') -X $HoverX -Y $HoverY | Out-Host
    }
    & $stop | Out-Host
}

$work = Join-Path $env:TEMP ("shepherd-compare-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$installed = (Get-Copies | Where-Object { $_.CommandLine -notmatch '--worker|--shell-menu' } | Select-Object -First 1).ExecutablePath
New-Item -ItemType Directory -Force $work, $OutDir | Out-Null
$same = { param($b) }
$effects = {
    param($b)
    $b.border_width = 1.5; $b.border_style = 0; $b.inner_glow = 1; $b.inner_glow_size = 60; $b.inner_glow_strength = 50
    $b.mouse_light = $true; $b.hover_glow = $true; $b.shadow = $true
}
$frost = { param($b) $b.frost = $true; $b.frost_blur = 30; $b.alpha = [math]::Min([int]$b.alpha, 120) }
try {
    if ($installed) { & $stop | Out-Host }
    # The old version twice, first and last: the difference between the two is the noise.
    $rows = @(
        Measure-Run 'old' $Old $same
        Measure-Run 'new' $New $same
        Measure-Run 'new, all effects' $New $effects
        Measure-Run 'new, frosted glass' $New $frost
        Measure-Run 'old again' $Old $same
    )
    $csv = Join-Path $OutDir ("compare-{0:yyyyMMdd-HHmm}.csv" -f (Get-Date))
    $rows | Export-Csv $csv -NoTypeInformation
    $rows | Format-Table -AutoSize | Out-String -Width 200 | Out-Host
    "Saved as $csv"
} finally {
    if (Get-Copies | Where-Object { $_.ExecutablePath -like "$work*" }) { & $stop | Out-Host }
    if ($installed) { Start-Process $installed -WorkingDirectory (Split-Path $installed) }
    # The copies hold the layout, which can contain private calendar links.
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
