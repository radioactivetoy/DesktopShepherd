# Builds the Microsoft Store package (MSIX) from a built desktopshepherd.exe.
#
#   pwsh -File packaging\msix\make-msix.ps1 -Exe target\release\desktopshepherd.exe -Version 1.0.11 -Out dist
#
# The package is not signed: the Store signs it when it is uploaded to Partner Center (to install
# it locally for a test, sign it with a test certificate first, or use Developer Mode with
# Add-AppxPackage -Register on the "layout" folder this script leaves next to the package).
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Out = "dist"
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$v = $Version.TrimStart('v') -replace '-.*$', ''
$parts = $v.Split('.')
while ($parts.Count -lt 3) { $parts += '0' }
$v4 = "{0}.{1}.{2}.0" -f $parts[0], $parts[1], $parts[2]   # the Store wants the last number 0

New-Item -ItemType Directory -Force $Out | Out-Null
$layout = Join-Path $Out "layout"
Remove-Item $layout -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force (Join-Path $layout "Assets") | Out-Null

Copy-Item $Exe (Join-Path $layout "desktopshepherd.exe")
(Get-Content (Join-Path $PSScriptRoot "AppxManifest.xml") -Raw).Replace('$VERSION$', $v4) |
    Set-Content (Join-Path $layout "AppxManifest.xml") -Encoding utf8

# Store icons, from the app's logo: the logo centred on a transparent square (or wide) picture.
$logo = [System.Drawing.Image]::FromFile((Join-Path $root "assets\icon\logo-512.png"))
function Save-Icon([int]$w, [int]$h, [double]$fill, [string]$name) {
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $s = [int]([Math]::Min($w, $h) * $fill)
    $g.DrawImage($logo, [int](($w - $s) / 2), [int](($h - $s) / 2), $s, $s)
    $g.Dispose()
    $bmp.Save((Join-Path $layout "Assets\$name"), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}
Save-Icon 50 50 1.0 "StoreLogo.png"
Save-Icon 44 44 1.0 "Square44x44Logo.png"
Save-Icon 150 150 0.66 "Square150x150Logo.png"
Save-Icon 310 150 0.66 "Wide310x150Logo.png"
$logo.Dispose()

# Windows' packaging tool, from the newest Windows SDK installed.
$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
    Sort-Object { [version]($_.Directory.Parent.Name -replace '[^0-9.]', '') } | Select-Object -Last 1
if (-not $makeappx) { throw "makeappx.exe not found: install the Windows SDK." }

$msix = Join-Path $Out "DesktopShepherd-$v.msix"
& $makeappx.FullName pack /o /d $layout /p $msix | Out-Host
if ($LASTEXITCODE -ne 0) { throw "makeappx failed ($LASTEXITCODE)" }
Write-Host "Package: $msix ($v4)"
