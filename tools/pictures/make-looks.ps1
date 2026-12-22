# Scenes that show the built-in looks. The look values are copied from model::builtin_look_presets
# (src/model.rs). The base is a box of a first-run layout (the app's default look).
param([string]$Out = "$PSScriptRoot\layouts")
$ErrorActionPreference = 'Stop'
[System.Threading.Thread]::CurrentThread.CurrentCulture = [cultureinfo]::InvariantCulture
function Copy-Deep($o) { $o | ConvertTo-Json -Depth 100 | ConvertFrom-Json -AsHashtable }
$first = Get-Content "$Out\default-first-run.json" -Raw | ConvertFrom-Json -AsHashtable
$baseBox = $first.fences[0]
$container = Get-Content "$Out\scene-overview.json" -Raw | ConvertFrom-Json -AsHashtable
$grad = { param($c, $a, $ang) @{ color2 = $c; alpha2 = $a; angle = $ang; wallpaper = $false } }
$looks = @{
    'Frosted'    = @{ color = @(62, 76, 94); alpha = 190; blur = 36; corner = 14.0; border_color = @(255, 255, 255, 60); texture = $true; texture_strength = 18; inner_glow = 1; inner_glow_color = @(225, 238, 255); inner_glow_size = 45; inner_glow_strength = 40; text_mode = 1 }
    'Graphite'   = @{ color = @(34, 35, 38); alpha = 235; blur = 12; corner = 10.0; border_color = @(255, 255, 255, 38); border_width = 1.0; texture = $true; texture_strength = 14; inner_glow = 1; inner_glow_color = @(255, 255, 255); inner_glow_size = 45; inner_glow_strength = 10; shadow = $true; shadow_size = 170; shadow_strength = 120; calm_icons = $true; tab_style = 2; text_mode = 1 }
    'Midnight'   = @{ color = @(12, 20, 40); alpha = 225; blur = 20; corner = 14.0; border_color = @(190, 208, 240, 150); border_gradient = @(60, 96, 170); border_width = 1.0; gradient = (& $grad @(28, 44, 84) 110 0); inner_glow = 1; inner_glow_color = @(120, 160, 235); inner_glow_size = 60; inner_glow_strength = 22; shadow = $true; shadow_size = 170; shadow_strength = 110; mouse_light = $true; text_mode = 1 }
    'Rose gold'  = @{ color = @(38, 28, 34); alpha = 230; blur = 16; corner = 16.0; border_color = @(240, 198, 178, 210); border_gradient = @(170, 112, 104); border_width = 1.0; inner_glow = 1; inner_glow_color = @(232, 176, 160); inner_glow_size = 55; inner_glow_strength = 20; shadow = $true; shadow_size = 160; shadow_strength = 100; header_style = 2; mouse_light = $true; text_color = @(246, 232, 226); text_mode = 1 }
    'Aurora'     = @{ color = @(10, 38, 44); alpha = 225; blur = 20; corner = 18.0; border_color = @(94, 234, 200, 190); border_gradient = @(150, 110, 240); border_width = 1.0; gradient = (& $grad @(44, 28, 84) 215 2); inner_glow = 1; inner_glow_size = 80; inner_glow_strength = 32; shadow = $true; shadow_size = 170; shadow_strength = 100; text_mode = 1 }
    'Ember'      = @{ color = @(26, 18, 16); alpha = 235; blur = 10; corner = 12.0; border_color = @(255, 196, 120, 130); border_gradient = @(226, 84, 40); border_width = 1.0; gradient = (& $grad @(74, 32, 20) 95 0); inner_glow = 1; inner_glow_size = 55; inner_glow_strength = 25; shadow = $true; shadow_size = 150; shadow_strength = 100; mouse_light = $true; text_color = @(250, 236, 224); text_mode = 1 }
    'Pearl'      = @{ color = @(248, 246, 242); alpha = 238; blur = 20; corner = 16.0; border_color = @(255, 255, 255, 255); border_gradient = @(206, 198, 188); border_width = 1.0; inner_glow = 2; inner_glow_size = 45; inner_glow_strength = 7; shadow = $true; shadow_size = 190; shadow_strength = 80; text_color = @(48, 46, 44); text_shadow = $false; text_mode = 2 }
    'Sea glass'  = @{ color = @(18, 62, 66); alpha = 205; blur = 30; corner = 20.0; border_color = @(214, 255, 246, 255); border_style = 4; border_width = 1.0; gradient = (& $grad @(12, 44, 62) 170 0); inner_glow = 1; inner_glow_color = @(140, 232, 214); inner_glow_size = 65; inner_glow_strength = 20; mouse_light = $true; text_color = @(236, 250, 247); text_mode = 1 }
    'Neon edge'  = @{ color = @(14, 10, 28); alpha = 230; blur = 10; corner = 14.0; border_color = @(255, 60, 200, 255); border_gradient = @(0, 220, 255); border_width = 1.5; inner_glow = 1; inner_glow_size = 60; inner_glow_strength = 70; shadow = $true; shadow_from = 1; shadow_color = @(255, 60, 200); shadow_dir = 1; shadow_size = 150; shadow_strength = 120; mouse_light = $true; title_weight = 1; text_mode = 1 }
    'Kraft paper' = @{ color = @(212, 186, 146); alpha = 240; blur = 0; corner = 4.0; border_color = @(100, 72, 40, 150); texture = $true; texture_strength = 45; gradient = (& $grad @(150, 116, 76) 90 2); inner_glow = 2; inner_glow_size = 50; inner_glow_strength = 30; shadow = $true; shadow_size = 130; header_style = 2; text_color = @(44, 30, 18); text_shadow = $false; text_mode = 2 }
}
$script:id = 300
function Wear($tpl, $look, $name, $x, $y, $w, $h) {
    $f = Copy-Deep $tpl
    foreach ($k in $looks[$look].Keys) { $f[$k] = $looks[$look][$k] }
    $script:id++
    $f.id = $script:id; $f.name = $name; $f.rect = @([double]$x, [double]$y, [double]$w, [double]$h)
    $f.expanded = $true; $f.locked = $false; $f.auto_sort = $false; $f.sel_tab = 0; $f.page = 0; $f.hotkey = 0
    $f.monitor_role = 0; $f.monitor_name = '\\.\DISPLAY1'; $f.monitor_offset = @([double]$x, [double]$y)
    $f.widget = $null; $f.folder = $null; $f.smart = $null; $f.kind_tabs = $false; $f.Remove('categories'); $f.title_pos = 'Top'
    $f.tabs = @(@{ name = $name; items = @() })
    $f
}
function Icons($f, $files) { $f.tabs = @(@{ name = $f.name; items = @($files | ForEach-Object { "{SAMPLE}\$_" }) }); $f }
function Spare { $g = Copy-Deep $first.fences[1]; $g.id = 399; $g.name = 'Spare'; $g.rect = @(30.0, 1000.0, 300.0, 120.0); $g.monitor_offset = @(30.0, 1000.0); $g }
function Save-Scene($name, $boxes) {
    $l = Copy-Deep $container
    $l.fences = @($boxes) + @(Spare); $l.next_id = 900
    $l | ConvertTo-Json -Depth 100 | Set-Content (Join-Path $Out "scene-$name.json") -Encoding utf8NoBOM
}
# 1. Eight looks, a 4 x 2 grid.
$names = 'Midnight', 'Rose gold', 'Aurora', 'Ember', 'Pearl', 'Sea glass', 'Neon edge', 'Kraft paper'
$sets = @(@('Documents\Budget 2027.xlsx', 'Documents\Contract draft.docx', 'Documents\Invoice 0042.pdf'), @('Documents\Team slides.pptx', 'Documents\Meeting notes.txt', 'Documents\Sales 2026.xlsx'))
$boxes = @(); $i = 0
foreach ($n in $names) {
    $x = 30 + ($i % 4) * 330; $y = 30 + [math]::Floor($i / 4) * 250
    $boxes += , (Icons (Wear $baseBox $n $n $x $y 310 230) $sets[$i % 2]); $i++
}
Save-Scene 'looks-boxes' $boxes
# 2. The overview again, with a few looks that go together.
$ov = (Copy-Deep $container).fences
$pick = @{ 'Apps' = 'Frosted'; 'Documents' = 'Frosted'; 'Website project' = 'Frosted'; 'Clock' = 'Midnight'; 'Calendar' = 'Midnight'; 'Weather' = 'Midnight'; 'Stocks & currency' = 'Graphite'; 'To do' = 'Graphite'; 'Note' = 'Pearl' }
$new = @()
foreach ($f in $ov) {
    $g = Copy-Deep $baseBox
    foreach ($k in $looks[$pick[$f.name]].Keys) { $g[$k] = $looks[$pick[$f.name]][$k] }
    foreach ($k in 'id', 'name', 'rect', 'tabs', 'widget', 'folder', 'smart', 'kind_tabs', 'expanded', 'locked', 'sel_tab', 'page', 'monitor_role', 'monitor_name', 'monitor_offset') { $g[$k] = $f[$k] }
    $g.Remove('categories'); $g.title_pos = 'Top'; $new += , $g
}
Save-Scene 'overview-looks' $new
'done'
