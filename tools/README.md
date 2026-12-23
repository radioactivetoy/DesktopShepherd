# tools

PowerShell helpers for measuring and for taking pictures. They run on a Windows PC with DesktopShepherd
installed (PowerShell 7 for the picture scripts). None of them changes the program's source.

## Measuring

| Script | What it does |
|---|---|
| `compare_versions.ps1` | Memory and CPU of two versions side by side (`-Old`, `-New`), each with a copy of the saved layout; also the new one with every edge effect and with frosted glass. Checks its own runs (log, screen capture, shadow windows). ~20 min. |
| `capture_screen.ps1` | Saves the main monitor in real pixels (used by `compare_versions.ps1`). |
| `measure_hover_cpu.ps1` | CPU while the mouse circles over a box, then while idle. |
| `measure_show_desktop_gap.ps1` | Presses Win+D and measures how long the boxes are below the desktop. |
| `test_show_desktop.ps1`, `probe_show_desktop_events.ps1` | Show-desktop checks: window order, and which events Explorer sends. |
| `profile_over_time.ps1` | Records memory, CPU, handles and GDI/USER objects for hours to a CSV, to spot slow leaks. |
| `leak_test.ps1` | Repeats one periodic job fast (`DESKTOPSHEPHERD_LEAKTEST`) and samples memory. |

## Pictures (`pictures/`)

| Script | What it does |
|---|---|
| `take-pictures.ps1` | Takes the README pictures (`-Only overview,...`) and the four 1920x1080 Microsoft Store pictures (`-Only store-overview,store-games,store-looks,store-widgets`) with a portable demo copy, made-up sample files and the scene layouts in `layouts\`. Close-down and restart of the installed program is automatic; your own layout is checked unchanged at the end. Put the Portable program in `pictures\app\`. |
| `make-scenes.ps1` | Builds the scene layouts from the look of two boxes of your own layout (colours and fonts only; every name, path and link is made up). |
| `make-looks.ps1` | Builds the scene that shows the built-in looks. |
| `ui.ps1` | Mouse and keyboard helpers for the pictures of the program's own windows (taken by hand). |
| `capture_screen.ps1` | Same screen capture as above. |
| `store-wallpaper.png` | Desktop picture used for the Store pictures (put back when the script ends). |
