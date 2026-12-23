# Takes the README pictures with a portable demo copy of DesktopShepherd, sample files and made-up scene layouts.
# Put the released Portable program in .\app first (or pass -App). It needs PowerShell 7.
# Scenes (overview, looks-boxes, widgets, smart-box) and layout are automatic; the program's own windows are taken by hand.
#   pwsh -File take-pictures.ps1                    all automatic pictures
#   pwsh -File take-pictures.ps1 -Only overview     one or more, by name (comma list needs -Command)
#   pwsh -File take-pictures.ps1 -Only store-overview,store-games,store-looks,store-widgets
#       full-size pictures for the Microsoft Store (1920x1080 pixels, the taskbar left out). They use made-up
#       games (fake Epic manifests under the sample folder; ProgramData is pointed there for the demo copy only)
#       and store-wallpaper.png as the desktop picture, put back when the script ends.
# The installed program is closed first (scripts\stop.ps1) and started again at the end, also after an error.
# Only the demo copy started here is closed by this script. The pictures are written to .\out.
param([string[]]$Only = @(), [string]$App = "$PSScriptRoot\app\DesktopShepherd.exe", [string]$Out = "$PSScriptRoot\out", [int]$Settle = 14)
$ErrorActionPreference = 'Stop'
[System.Threading.Thread]::CurrentThread.CurrentCulture = [cultureinfo]::InvariantCulture
$sampleSrc = Join-Path $PSScriptRoot 'sample'; $sample = 'C:\Users\Public\ShepherdDemo'   # a path without anyone's name, because some windows show it
$stop = Join-Path $PSScriptRoot '..\..\scripts\stop.ps1'
$scale = 1.25          # this PC: 2560x1440 pixels = 2048x1152 points
$run = Join-Path $env:TEMP 'ds-pictures-run'
New-Item -ItemType Directory -Force $Out | Out-Null
$scenePics = @{ overview = 'overview-looks'; 'looks-boxes' = 'looks-boxes'; widgets = 'widgets'; 'smart-box' = 'smart' }
$storeScenes = 'store-overview', 'store-games', 'store-looks', 'store-widgets'   # scene-<name>.json, picture <name>.png
Add-Type 'using System; using System.Text; using System.Runtime.InteropServices; public static class Wall { [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfo(int a, int b, StringBuilder s, int c); [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfo(int a, int b, string s, int c); }'
function Get-Wallpaper { $sb = New-Object System.Text.StringBuilder 520; [void][Wall]::SystemParametersInfo(0x73, 520, $sb, 0); $sb.ToString() }
function Set-Wallpaper([string]$path) { [void][Wall]::SystemParametersInfo(0x14, 0, $path, 3) }

function Get-Copies { @(Get-CimInstance Win32_Process -Filter "Name='desktopshepherd.exe'") }
function Start-Demo([string]$scene) {
    Remove-Item $run -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force "$run\data" | Out-Null
    Copy-Item $App "$run\DesktopShepherd.exe"; Set-Content "$run\portable.txt" ''
    (Get-Content (Join-Path $PSScriptRoot "layouts\scene-$scene.json") -Raw).Replace('{SAMPLE}', ($sample -replace '\\', '\\')) | Set-Content "$run\data\layout.json" -Encoding utf8NoBOM
    $env:DESKTOPSHEPHERD_DEMO_DESKTOP = "$sample\Desktop"
    Start-Process "$run\DesktopShepherd.exe" -WorkingDirectory $run
    Start-Sleep 3
    (New-Object -ComObject Shell.Application).MinimizeAll()
    Start-Sleep $Settle
}
function Stop-Demo { if (Get-Copies | Where-Object { $_.ExecutablePath -like "$run*" }) { & $stop | Out-Host } }
function Take-Shot([string]$name, $crop) {
    $raw = Join-Path $Out "$name-full.png"
    pwsh -NoProfile -File (Join-Path $PSScriptRoot 'capture_screen.ps1') $raw
    Add-Type -AssemblyName System.Drawing
    $img = [System.Drawing.Bitmap]::FromFile($raw)
    $r = New-Object System.Drawing.Rectangle ([int]($crop[0] * $scale)), ([int]($crop[1] * $scale)), ([int]($crop[2] * $scale)), ([int]($crop[3] * $scale))
    $bmp = $img.Clone($r, $img.PixelFormat); $img.Dispose()
    $bmp.Save((Join-Path $Out "$name.png")); $bmp.Dispose()
    Remove-Item $raw
}
function Want($n) { -not $Only -or $Only -contains $n }

$realProgramData = $env:ProgramData
$oldWall = $null
$installed = (Get-Copies | Where-Object { $_.CommandLine -notmatch '--worker|--shell-menu' } | Select-Object -First 1).ExecutablePath
$realLayout = Join-Path $env:APPDATA 'DesktopShepherd\layout.json'
$hash0 = (Get-FileHash $realLayout).Hash
try {
    if ($installed) { & $stop | Out-Host }
    Remove-Item $sample -Recurse -Force -ErrorAction SilentlyContinue; Copy-Item $sampleSrc $sample -Recurse
    # Shortcuts are made here, not kept in the repository: Windows writes the PC's name into them.
    New-Item -ItemType Directory -Force "$sample\Apps", "$sample\Desktop" | Out-Null
    $sh = New-Object -ComObject WScript.Shell
    foreach ($a in @('Calculator', 'calc'), @('Character Map', 'charmap'), @('Command Prompt', 'cmd'), @('Disk Cleanup', 'cleanmgr'), @('Magnifier', 'Magnify'), @('Notepad', 'notepad'), @('Resource Monitor', 'resmon'), @('Task Manager', 'Taskmgr')) {
        $k = $sh.CreateShortcut("$sample\Apps\$($a[0]).lnk"); $k.TargetPath = "$env:SystemRoot\System32\$($a[1]).exe"; $k.Save()
    }
    # Made-up games for the Games box: a manifest per game in a fake Epic folder, and a folder for each game.
    if ($Only | Where-Object { $_ -like 'store-*' }) {
        $manifests = "$sample\ProgramData\Epic\EpicGamesLauncher\Data\Manifests"
        New-Item -ItemType Directory -Force $manifests | Out-Null
        $i = 0
        foreach ($g in 'Starfall Odyssey', 'Hollow Pines', 'Neon Drift', 'Tiny Harbor', 'Kingdom of Ash', 'Rally Cross 2', 'Pixel Farmers', 'Void Runner', 'Lantern Keep', 'Skyline Tycoon', 'Moss and Mortar', 'Deep Signal') {
            $dir = "$sample\Games\$g"; New-Item -ItemType Directory -Force $dir | Out-Null; $i++
            @{ DisplayName = $g; AppName = "demo$i"; InstallLocation = $dir } | ConvertTo-Json | Set-Content "$manifests\demo$i.item" -Encoding utf8NoBOM
        }
        $oldWall = Get-Wallpaper; Set-Wallpaper (Join-Path $PSScriptRoot 'store-wallpaper.png'); Start-Sleep 2
    }
    if (Want 'layout') {   # off-screen, no window: Settings > Monitors and layout
        Start-Process $App -ArgumentList '--screenshot', (Join-Path $Out 'layout.png') -Wait -WindowStyle Hidden
    }
    foreach ($n in 'overview', 'looks-boxes', 'widgets', 'smart-box') {
        if (Want $n) {
            Start-Demo $scenePics[$n]
            $l = Get-Content "$run\data\layout.json" -Raw | ConvertFrom-Json; $l.fences = @($l.fences | Where-Object { $_.name -ne 'Spare' })
            $x0 = ($l.fences | % { $_.rect[0] } | Measure-Object -Minimum).Minimum - 20
            $y0 = ($l.fences | % { $_.rect[1] } | Measure-Object -Minimum).Minimum - 20
            $x1 = ($l.fences | % { $_.rect[0] + $_.rect[2] } | Measure-Object -Maximum).Maximum + 20
            $y1 = ($l.fences | % { $_.rect[1] + $_.rect[3] } | Measure-Object -Maximum).Maximum + 20
            Take-Shot $n @([math]::Max(0, $x0), [math]::Max(0, $y0), ($x1 - [math]::Max(0, $x0)), ($y1 - [math]::Max(0, $y0)))
            Stop-Demo
        }
    }
    foreach ($n in $storeScenes) {
        if ($Only -contains $n) {
            $env:ProgramData = "$sample\ProgramData"
            Start-Demo $n
            Take-Shot $n @(0, 0, 1536, 864)   # 1920x1080 pixels at 125 %, above the taskbar
            Stop-Demo
            Remove-Item Env:\ProgramData -ErrorAction SilentlyContinue
            $env:ProgramData = $realProgramData
        }
    }
    $window = 'looks', 'personalize', 'menu-dark', 'menu-light', 'settings', 'settings-appearance', 'weather-settings', 'gallery'
    foreach ($n in $window) { if ($Only -contains $n) { Write-Warning "${n}: taken by hand: open the window in the demo copy, then use Snap from ui.ps1" } }
} finally {
    Stop-Demo
    try { (New-Object -ComObject Shell.Application).UndoMinimizeALL() } catch { }
    Remove-Item Env:\DESKTOPSHEPHERD_DEMO_DESKTOP -ErrorAction SilentlyContinue
    $env:ProgramData = $realProgramData
    if ($oldWall) { Set-Wallpaper $oldWall }
    if ($installed) { Start-Process $installed -WorkingDirectory (Split-Path $installed) }
    Remove-Item $run, $sample -Recurse -Force -ErrorAction SilentlyContinue
    "Real layout unchanged: " + ((Get-FileHash $realLayout).Hash -eq $hash0)
}
