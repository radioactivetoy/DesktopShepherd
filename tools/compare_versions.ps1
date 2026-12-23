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
    [string[]]$Only = @(),        # run names to do (default: all five)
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
    # An evening look (night_look / day_look) would replace the looks being measured.
    $l.settings['night_look'] = $null
    foreach ($b in $l.fences) { $b['day_look'] = $null; & $change $b }
    $l | ConvertTo-Json -Depth 100 | Set-Content (Join-Path $dir 'data\layout.json') -Encoding utf8NoBOM

    Start-Process $copy -WorkingDirectory $dir
    Start-Sleep 5
    (New-Object -ComObject Shell.Application).MinimizeAll()
    Start-Sleep $SettleSeconds
    # Proof that the boxes were showing: one capture of the main monitor, kept only on this PC (it shows the
    # desktop, so never upload or commit it), and the number of drop-shadow windows of this copy.
    $shot = Join-Path $OutDir ("shot-{0}.png" -f ($name -replace '[^A-Za-z0-9]+', '-'))
    pwsh -NoProfile -File (Join-Path $PSScriptRoot 'capture_screen.ps1') $shot
    $mainPid = [int]((Get-Copies | Where-Object CommandLine -match '--worker') | Select-Object -First 1).ProcessId
    $shadows = [Shadow]::Count($mainPid)
    $first = @{}
    foreach ($w in Get-Copies) { $first[[int]$w.ProcessId] = (Get-Process -Id $w.ProcessId).TotalProcessorTime.TotalMilliseconds }
    $dwm = Get-Process -Name dwm -ErrorAction SilentlyContinue | Select-Object -First 1
    $dwm0 = if ($dwm) { $dwm.TotalProcessorTime.TotalMilliseconds } else { 0 }
    $t0 = Get-Date
    Start-Sleep $MeasureSeconds
    if ($dwm) { $dwm.Refresh() }
    $dwmCpu = if ($dwm) { ($dwm.TotalProcessorTime.TotalMilliseconds - $dwm0) / ((Get-Date) - $t0).TotalMilliseconds / $cores * 100 } else { [double]::NaN }
    if (-not (Get-Copies | Where-Object CommandLine -match '--worker')) { throw "${name}: the program did not start or quit by itself; see its log" }
    # The run proves itself: its own log must show no pause (screen off, full-screen app) and no failed effect.
    $lg = Join-Path $dir 'data\log.txt'
    $bad = if (Test-Path $lg) { @(Select-String -Path $lg -Pattern 'paused: ', 'frosted glass:', 'box edge shader unavailable', 'Windows composition unavailable' | ForEach-Object { $_.Line }) } else { @('no log.txt') }
    if ($bad.Count) { $script:problems += "${name}: " + ($bad -join ' | ') }
    $pausedN = @($bad | Where-Object { $_ -match 'paused: ' }).Count
    foreach ($w in Get-Copies) {
        $p = Get-Process -Id $w.ProcessId
        $role = if ($w.CommandLine -match '--worker') { 'main' } elseif ($w.CommandLine -match '--shell-menu') { 'menu helper' } else { 'supervisor' }
        $cpu = if ($first.ContainsKey($p.Id)) { ($p.TotalProcessorTime.TotalMilliseconds - $first[$p.Id]) / ((Get-Date) - $t0).TotalMilliseconds / $cores * 100 } else { [double]::NaN }
        [pscustomobject]@{
            run = $name; process = $role
            private_mb = [math]::Round($p.PrivateMemorySize64 / 1MB, 1); in_ram_mb = [math]::Round($p.WorkingSet64 / 1MB, 1)
            graphics_mb = [math]::Round((Get-GpuMb $p.Id), 1); paused_lines = $pausedN; cpu_percent = [math]::Round($cpu, 4)
            handles = $p.HandleCount; threads = $p.Threads.Count
            shadow_windows = $(if ($role -eq 'main') { $shadows } else { '' }); log_problems = $bad.Count
        }
    }
    # Windows' own compositor draws the frosted glass: its cost shows in dwm.exe, not in our process.
    if ($dwm) {
        [pscustomobject]@{ run = $name; process = 'dwm.exe'; private_mb = ''; in_ram_mb = ''; graphics_mb = [math]::Round((Get-GpuMb $dwm.Id), 1)
            paused_lines = ''; cpu_percent = [math]::Round($dwmCpu, 4); handles = ''; threads = ''; shadow_windows = ''; log_problems = '' }
    }
    if ($HoverX -gt 0 -and $HoverY -gt 0) {
        Write-Host "$name, mouse over a box:"
        & (Join-Path $PSScriptRoot 'measure_hover_cpu.ps1') -X $HoverX -Y $HoverY -NoShowDesktop | Out-Host
    }
    & $stop | Out-Host
    # Keep the copy's log (the temporary folder is removed at the end). It holds file names of the desktop.
    if (Test-Path $lg) { Copy-Item $lg (Join-Path $OutDir ("log-{0}.txt" -f ($name -replace '[^A-Za-z0-9]+', '-'))) -Force }
}

Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class Shadow {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    public static int Count(int pid) {
        int n = 0; IntPtr h = IntPtr.Zero;
        while ((h = FindWindowEx(IntPtr.Zero, h, "DesktopShepherdShadow", null)) != IntPtr.Zero) { uint p; GetWindowThreadProcessId(h, out p); if (p == (uint)pid) n++; }
        return n;
    }
}
'@
$script:problems = @()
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
        if (-not $Only -or $Only -contains 'old') { Measure-Run 'old' $Old $same }
        if (-not $Only -or $Only -contains 'new') { Measure-Run 'new' $New $same }
        if (-not $Only -or $Only -contains 'new, all effects') { Measure-Run 'new, all effects' $New $effects }
        if (-not $Only -or $Only -contains 'new, frosted glass') { Measure-Run 'new, frosted glass' $New $frost }
        if (-not $Only -or $Only -contains 'old again') { Measure-Run 'old again' $Old $same }
    )
    $csv = Join-Path $OutDir ("compare-{0:yyyyMMdd-HHmm}.csv" -f (Get-Date))
    $rows | Export-Csv $csv -NoTypeInformation
    $rows | Format-Table -AutoSize | Out-String -Width 200 | Out-Host
    "Saved as $csv"
    if ($script:problems.Count) { Write-Warning ("Runs that did not prove themselves (not valid):`n" + ($script:problems -join "`n")); $script:failed = $true }
} finally {
    if (Get-Copies | Where-Object { $_.ExecutablePath -like "$work*" }) { & $stop | Out-Host }
    # Give back the windows that were minimized to show the desktop.
    try { (New-Object -ComObject Shell.Application).UndoMinimizeALL() } catch { }
    if ($installed) { Start-Process $installed -WorkingDirectory (Split-Path $installed) }
    # The copies hold the layout, which can contain private calendar links.
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
if ($script:failed) { exit 1 }
