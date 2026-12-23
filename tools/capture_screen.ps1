# Saves a picture of the main monitor in real pixels: capture_screen.ps1 <file.png>
param([Parameter(Mandatory = $true)][string]$Path)
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type 'using System.Runtime.InteropServices; public static class Dpi { [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }'
[void][Dpi]::SetProcessDPIAware()
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$m = New-Object System.Drawing.Bitmap $b.Width, $b.Height
$g = [System.Drawing.Graphics]::FromImage($m)
$g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
$m.Save($Path)
$g.Dispose(); $m.Dispose()
