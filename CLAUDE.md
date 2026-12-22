# DesktopShepherd – instructions for AI coding agents

Read `README.md`, then `docs/ARCHITECTURE.md`, `docs/BUILDING.md` and `docs/STATUS.md` before
changing anything. The owner does not code: explain results in plain words, no jargon.
In the code a box is called a "fence" (type `Fence`) – the UI says "box".

## Hard rules

1. **Stability first.** The app runs all day on the desktop. Never:
   - inject into or hook Explorer (`SetWindowsHookEx`, DLL injection, global hooks);
   - send blocking (`SendMessage` without timeout) calls to Explorer windows – use
     `PostMessage`/`SendMessageTimeout` or a helper thread;
   - `unwrap()`/`expect()` on anything that can fail at runtime (Win32, D3D, files) – return
     errors and fall back;
   - leave the desktop icons hidden: any new exit path must go through the supervisor or call
     `desktop::restore_desktop_icons()`.
2. **Performance.** Idle CPU must stay ~0 %. Don't add per-frame polling or continuous
   repaints; repaint only on input, data changes or a widget's `repaint_after`. Measure memory
   and CPU before/after big changes (see "Measuring"). Never start a new thread or create a new
   COM/WinRT object for every periodic reading (that leaked ~4.6 MB/h in Now playing); use one
   long-lived helper: the shared `Poller` in `widgets/poller.rs` or the media helper thread.
3. **No web engine, no telemetry.** Online features are allowed since 2026-11-22 (owner's
   decision), on these terms: only for a feature the person turns on or adds (e.g. agenda links),
   with Windows' own WinHTTP (no extra network crates), on a background thread, never blocking the
   UI, rate-limited and only while the feature is shown, and nothing sent about the person.
4. **Never `cargo update`.** Pinned crates keep the GNU build working (see `docs/BUILDING.md`).
5. Keep the fallback chain working: hardware DirectX + glass, then software DirectX (WARP) +
   glass (`d3d::Renderer::new`), then no glass (plain windows, solid dark background; test with
   env var `DESKTOPSHEPHERD_NO_COMPOSITION=1`). Never add GL, a web engine or eframe back.
6. Saved layout (`model.rs`) must stay backward compatible: new fields use `#[serde(default)]`;
   breaking changes get a migration in `src/app/mod.rs` (`version` field, see v2/v3).

## Workflow

```powershell
.\scripts\stop.ps1            # asks the worker to quit cleanly (waits up to 5 s, kills only if
                              # needed), then stops the supervisor (exe is locked while running)
cargo build
Start-Process .\target\debug\desktopshepherd.exe
```

- Quick visual check without touching the live desktop:
  `.\target\debug\desktopshepherd.exe --screenshot C:\temp\shot.png` (draws the settings view
  off-screen with the D3D renderer, no window at all, ~4 s, exits by itself; uses the default
  layout, not your saved one).
- README screenshots: `tools\pictures\take-pictures.ps1` takes the box scenes by itself (sample files and layouts beside it);
  the program's own windows are taken by hand with `ui.ps1`. By hand: run a portable copy (`portable.txt` + its own `data\layout.json`) with
  `DESKTOPSHEPHERD_DEMO_DESKTOP=<folder of sample files>`, so no real desktop shows; capture the main
  screen DPI-aware, with the chat window moved off it, and above the taskbar.
- Logs: `%APPDATA%\DesktopShepherd\log.txt`. Layout: `%APPDATA%\DesktopShepherd\layout.json` (back it up
  before experiments; backups are in `backups\`).
- Synthetic mouse tests: add waits of ≥150 ms between press/move/release, or egui won't start
  a drag. Display scale is 125 %: from a (DPI-unaware) PowerShell, `SetCursorPos` and
  `GetWindowRect` use scaled coordinates, but `CopyFromScreen` captures real pixels (×1.25).
  That mapping proved unreliable: call `SetProcessDPIAware()` first, then use real pixels
  everywhere (screenshot pixel = cursor position), and check with `GetCursorPos`. Monitors are
  2560×1440 px (2048×1152 points): capture the full 2560×1440, not 2048×1152.
- CPU while hovering: `tools\measure_hover_cpu.ps1`; Win+D: `tools\measure_show_desktop_gap.ps1`
  (start with the desktop not shown).

## Measuring

```powershell
Get-CimInstance Win32_Process -Filter "Name='desktopshepherd.exe'" | % {
  $p = Get-Process -Id $_.ProcessId; $a = $p.TotalProcessorTime.TotalMilliseconds
  Start-Sleep 10; $p.Refresh(); $b = $p.TotalProcessorTime.TotalMilliseconds
  "{0} ws={1:N0}MB cpu={2:N2}%" -f $_.CommandLine, ($p.WorkingSet64/1MB), (($b-$a)/10000/[Environment]::ProcessorCount*100) }
```

Current baseline (2026-12-03, 9 boxes, 2 monitors): worker ~80 MB private, ~117-122 MB working
set, ~0.02 % CPU idle; menu server ~20 MB private; supervisor ~2 MB. (A release build is no
smaller, so the debug build, which is opt-level 3, is fine for daily use.)

- Over hours: `tools\profile_over_time.ps1` records memory, CPU, handles, GDI/USER objects and
  threads every N seconds to `profile\*.csv` (run it hidden for hours).
- Two versions side by side: `tools\compare_versions.ps1 -Old <exe> -New <exe>` (portable copies with a copy of the saved
  layout, desktop showing, also with every edge effect and with frosted glass on; ~20 min).
- Leaks: `tools\leak_test.ps1` runs the app with `DESKTOPSHEPHERD_LEAKTEST=<mode>` so one periodic
  job repeats much faster and samples private memory. Modes: `agenda`, `weather`, `backdrop`
  (1/min), `media` (0.1 s), `poller` (x100). Pass a single mode per `-Modes` argument, e.g.
  `-Modes media`.
- `DESKTOPSHEPHERD_DEBUG_INK=1` logs each box's adaptive-text decisions.

## Gotchas learned the hard way

- PowerShell: `"$name"` immediately followed by letters expands to nothing; here-strings
  written to `.rs` files may carry CR characters (breaks doc comments) – strip `` `r ``.
- History: GL transparency never worked on this PC; real glass comes only from the composition
  path. The GL path and eframe are gone (phase C), so this no longer matters.
- There is no main window any more. `src/runloop.rs` is the program's own message loop (hidden
  window `DesktopShepherdMain`, never shown). Other threads wake it with `runloop::wake_after` /
  WM_APP; quit with `runloop::request_quit()` (the stop script reaches it through the named
  event `Local\DesktopShepherd.Quit`, `desktop::watch_quit_signal`).
- App-driven box moves (relayout, bring back on screen, restore backup) must go through
  `DeskApp::place_box` / `place_all_boxes`, otherwise the DirectX windows don't move.
- Moving boxes by re-rendering every frame caused jitter/flashes; boxes move themselves via
  `SetWindowPos` on a helper thread – keep it that way.
- Right-click on empty box area is handled by the selection band (`secondary_clicked`).
- `TrackPopupMenu` (Windows' own menu, `shellmenu.rs`) needs its owner window in front. Our own
  menu panel is closed first, which would hand focus to another app, so `runloop::bring_main_to_front()`
  is called while our menu still has focus (`show_menu` in `src/app/menus.rs`). Also: any window of ours
  that activates ends "Show desktop" mode, and destroying our foreground panel hands focus to
  another app.
- Type to jump borrows keys with `RegisterHotKey` only while the desktop is in front; give them
  back the moment another window (even our own) comes forward, and re-send a key that arrives
  late (`keybd_event`) so typing is never lost. Still no hooks: `RegisterHotKey` and a foreground
  WinEvent callback only.
- Icon boxes never take the focus (MA_NOACTIVATE); a left click in one calls
  `desktop::focus_desktop()` so the keyboard goes to the desktop (type to jump / quick search),
  not to whatever had it before (e.g. a sticky note). Keep that when changing box clicks.
- First-run icon positions: `desktop::desktop_icon_positions` reads Windows' icon positions through the official shell API (IShellWindows -> IFolderView, read-only, own COM thread, 3 s timeout, None on any error); never replace it with list-view messages or reading Explorer's memory.
- Desktop changes come from `desktop::watch_folders` (change notifications), not polling; the
  reader thread in `src/app/mod.rs` re-reads only when woken (or once a minute).
- Hotkey ids (`runloop.rs`): 1 search, 2 hide/show, 3/4 pages, 5 draw a box (Ctrl+Alt+B), 21..29 box shortcuts
  (Ctrl+Alt+F2..F10; not Ctrl+Alt+digits = AltGr on many keyboards; F1 is often taken), 100+
  typing keys.
- PowerShell: `FindWindow(class, $null)` passes an empty title, not NULL, so it finds nothing –
  use `[NullString]::Value` or enumerate the windows instead.
- Boxes must never come in front of other programs' windows: box windows refuse z-order changes
  that don't carry SWP_NOACTIVATE (host.rs WM_WINDOWPOSCHANGING); our own restacking
  (desktop::send_to_bottom, shadow::restack) always passes SWP_NOACTIVATE.

## Where to start for common tasks

- Adaptive text (dark ink on bright wallpapers) → `src/backdrop.rs` (wallpaper brightness grid per
  monitor, helper thread) + `src/ink.rs` (palette for text drawn on boxes; `ink::set` per box in
  the box loop of `show_fences` in `src/app/boxes.rs`; the dark/light decision is the pure `decide_ink` there: dark text above 0.60 with no memory of the last answer (same spot, same colour), always seen through the box's tint (a background picture covers the tint by day); the maps are `InkCache` = `self.ink` in mod.rs). New text/line colours on boxes must use `ink::` (or `ink::adapt`,
  which darkens colours on bright backdrops). Widget accents use `ink::accent_or(default)`; the box
  loop sets it per box with `ink::set_accent` (the wallpaper's intense shade when the box's background colour
  comes from the wallpaper, `wallpaper_tint`; not for the border alone).
- Every visible text goes through `crate::i18n::t("English")` / `tf("… {} …", &[&x])` with
  entries in all six files `src/i18n/{es,ca,fr,de,it,pt}.rs` (ES, CA, FR, DE, IT, PT; a test checks every table has the same keys as ES). Dates:
  `i18n::long_date`, `month_year`, `weekday_short`…
- New widget → a new file `src/widgets/<name>.rs` plus one line in `REGISTRY` in `src/widgets/mod.rs` and a card in `src/app/gallery.rs` (`CARDS`). Times, first weekday and units follow Windows through `src/regional.rs`; lists reorder with `src/reorder.rs`; online trouble is drawn with `widgets::problem_line`. Widget options go in `DeskWidget::settings` (shown in the
  Personalize window's "Widget settings" category, opened from the box menu): **no buttons or edit
  views on the widgets themselves**, and no right-click menus inside them (the box menu takes the
  right-click). Widgets that need the desktop's items (search box) are
  drawn in `src/app/search_ui.rs` (`search_widget`).
- Box look (tint/blur/corners) → `host.rs` `Look` + `HostSystem::apply`; settings UI in
  `src/app/personalize.rs` (Personalize window, `show_personalize`).
- Box look options (colour, border, fonts, text, icon size/spacing) → `Fence` fields in
  `model.rs`, drawing in `fence_view.rs`, Personalize window in `src/app/personalize.rs` (`show_personalize`: a left list of categories (`PTab`, drawn by the shared `nav_list` in `src/app/nav.rs`), one category at a time on the right: `presets_row` (looks, "Apply this look to all boxes"), `tab_colour` (with `picture_options`), `tab_shape` (with shadow and 3D edge), `tab_title`, `tab_text`, `tab_icons`, `tab_hover`, `tab_evening`, widget settings, sorting rules. A new look option must be listed under its page in `PAGE_FIELDS` ("Reset this page"; a test checks it). Pages are made of named `group`s; an option that only matters while another is on is drawn under it and only then (no greyed lines, no "More options": owner's decision).
- Tabs by kind, called "Sorting rules" in the UI (auto-sort boxes and folder boxes with `kind_tabs`) → rules `CategoryRule` in
  `model.rs` (`Fence.categories` per box, None = `Settings.categories`; `Fence::rule_tabs()`),
  grouping in `fence_view::visible_tabs`, editor `rules_editor` in `src/app/settings_pages.rs`; built-in tab names are
  translated only when drawn (`i18n::tab_name`), never in saved data.
- Details view (`Fence.view`: 0 icons, 1 details) and Group by (`Fence.group_by`: 0 none, 1 type, 2 date, 3 name, 4 size) →
  `src/fence_layout.rs`: `layout_grid` gives every item's rectangle for both views (icons grid or one full-width row per
  item, with group headings), and the item loop in `fence_window` (`src/app/fence_window.rs`) is the only copy of click / select / drag /
  drop / rename / menu code, so keep it that way; `paint_row` / `paint_details_header` draw the rows (column header click
  sets `Fence.sort`), `detail_columns` hides size, then date, when narrow. Grouping only reorders the shown list:
  `fv::visible_tabs` calls `group_order` (stable, the sort or manual order applies inside a group), `TabsData.runs`
  (`group_runs`) tells the loop where headings go; `tabs_key` includes the grouping and, for date groups, today's date.
  Pages-and-dots boxes (`overflow == 1`) show no groups (`grouping()`). Menus: `MenuPage::View` / `MenuPage::Sort`; Personalize "Icons and layout":
  `tab_icons`. Pure functions with unit tests: `date_group`, `name_group`, `size_group`, `layout_grid`, `detail_columns`.
- Built-in look gallery → `model::builtin_look_presets` / `BUILTIN_LOOK_NAMES` (defined in code, never saved), `LOOK_GROUPS` (which ones are offered, by group; a look in no group is retired
  but stays defined, a layout may use it by name), drawn by `ui_kit::look_gallery` (shared by `presets_row` in `src/app/personalize.rs` and Settings > Appearance; applying one keeps the box's own picture, `apply_look_entry`).
- Picture behind the icons (`Fence.bg_image`, `bg_dim`, `bg_blur`) → `src/boxpic.rs`: helper thread decodes with the same limits as the
  Picture widget, shrinks to the box (size bucket of 256 px, cap 2048; 512 px when softened) and blurs once; `sync` (called per box in
  the pass loop in `src/app/boxes.rs`) makes the one texture per box in `UiState.box_pics` and frees it when the box is hidden / on another page /
  paused; drawn by `fence_layout::paint_box_picture` (rounded mesh, cover, dimmed by vertex colour); its average brightness (dim
  applied, `picture_brightness`) replaces the wallpaper reading for the box's adaptive text (`self.ink.pic`, see `src/app/boxes.rs`). Chooser:
  `picture_options` (the lower part of the "Background" category, below colour, opacity and blur; file picker on its own thread, `boxpic::start_choose`).
- Quick search → `src/search.rs` (ranking, unit tests) + `show_search` in `src/app/search_ui.rs`; the shortcut
  is in `runloop.rs` (`take_search_request`).
- Global shortcuts chosen by pressing them → rules in `src/shortcuts.rs`, waiting for the keys in `runloop.rs` (`start_capture` gives all our
  shortcuts back, `end_capture` registers them again), list in `src/app/shortcuts_ui.rs`; saved as an index into `SEARCH_HOTKEYS` or as
  `Settings.search_keys` / `hide_keys` / `reveal_keys`.
- Our menus work with the keyboard: every row goes through `row` / `sub` / `back` in `src/app/menus.rs` with the `MenuNav`.
- OneDrive sync is off by default and only its switch turns it on: `Settings::keep_this_pcs_choices`.
- Drop shadow -> `src/shadow.rs`: separate click-through layered window under each box, only exists when `Fence.shadow` is on (synced from the box pass in `src/app/boxes.rs`, restacked in `desktop::send_to_bottom`). Per-box size and intensity: `Fence.shadow_size` /
  `shadow_strength` (percent, default 100); Personalize "Depth" section shows them as 0..100 sliders
  mapped to 50..400 % and 25..300 %.
- Corner rounding: anything that rounds or clips to the box shape (egui painting, glass clip in `host.rs`, drop shadow, picture,
  raised look, header band) must use `Fence::corner_radii()` (per corner; `square_corners` bitmask), never `fence.corner` alone.
  Border style and hover glow: `fence_view::paint_border` / `paint_hover_glow`. Night look: `Settings.night_from/to` +
  `Fence.night_dim`; tints go through `ink::night_rgb` / `night_alpha` (set per box by `ink::set_night` in the box pass).
- Raised look (bevel round the inner edge plus sheen, `Fence.raised`) → `fence_view.rs` `paint_raised`, switch in the Personalize window (`show_personalize` in `src/app/personalize.rs`); also drawn on glass boxes.
- Windows' right-click menu → `src/shellmenu.rs`: one long-lived helper process (`--shell-menu-server`,
  started 20 s after start, ~20 MB) keeps other programs' menu add-ons loaded; requests go by WM_COPYDATA,
  the menu is built ahead (`PrepareMenu`: mouse rests 0.4 s on an icon or right button down) so it opens at
  once; a new right-click closes an open menu first. The one-off `--shell-menu` helper is only a fallback.
- Typing on the desktop → `runloop.rs` `set_typing_keys` + `src/app/search_ui.rs` `type_ahead`.
- Icon selection/drag/drop → `src/app/fence_window.rs` `fence_window` (item loop inline; the pieces around it are small functions in the same file), `ghost::begin_icon_drag`; drag and drop with other
  programs (both ways, OLE) → `src/droptarget.rs`.
- Monitor handling → `src/app/layout_plan.rs` (bind/relayout, `plan_monitor_boxes`; box menus are in `src/app/menus.rs`, e.g. `fence_menu`), `desktop::monitors`.
- Snapping (incl. optional grid) → `src/snap.rs` (+ `snap_targets` in `src/app/mod.rs`).
- Releases: `.github/workflows/release.yml` (tag vX.Y.Z = GitHub Release with installer and
  portable zip; built with MSVC on GitHub, so this PC's GNU workarounds don't apply there).
  Release process: bump `version` in Cargo.toml (the workflow refuses a tag that doesn't match),
  write `docs/release-notes/<tag>.md`, push the tag, and when the workflow has finished check the
  release has SHA256SUMS.txt.sig (the publish job signs it with the repository secret
  RELEASE_SIGNING_KEY; without it the in-app updater won't install the release; the key's backup is
  in `%USERPROFILE%\DesktopShepherd-signing\` and `.\scripts\sign-release.ps1 <tag>` signs by hand
  if needed), then run `gh release edit <tag> --title "DesktopShepherd X.Y.Z" --notes-file
  docs/release-notes/<tag>.md --prerelease=false --latest` (beta/rc tags start as pre-releases).
- winget → `packaging/winget/` (manifests, `make-manifest.ps1`, README).
- Microsoft Store (MSIX) → `packaging/msix/` (`AppxManifest.xml` with the Partner Center identity, `make-msix.ps1`;
  the release workflow uploads the unsigned .msix as the "DesktopShepherd-Store" artifact; the `store` job
  submits it with the Microsoft Store Developer CLI (`msstore publish`) when the PARTNER_CENTER_* secrets and the
  STORE_PRODUCT_ID variable are set, otherwise it is uploaded to Partner Center by hand; the Store signs it). Store-edition behaviour → `src/store.rs` (`is_packaged`: startup
  task instead of the Run entry, no desktop right-click entry, no built-in updater). Privacy policy: `docs/PRIVACY.md`.
- Installer / uninstaller → `src/install.rs` (`--silent`, `--uninstall --silent`); build the setup file with `scripts\make-setup.ps1`.
- Now playing volume, mute, sound output → `src/audio.rs` (Core Audio objects live on the media
  helper thread in `widgets/media.rs`; the UI only reads `audio::current()` and sends commands).
- Command queue (`Act`) → `process_actions` in `src/app/mod.rs` dispatches, the work is in `src/app/actions.rs` (`act_*`); pure parts: `Layout::move_item` (model.rs), `fence_logic::drop_items_decision`.
- Pages of boxes → `Fence.page`, `Layout.current_page`, `update_pages` in `src/app/tick.rs` (the pages block of `update_inner`).
- Light or dark menus and settings → `src/theme.rs` (`Settings.theme`: 0 like Windows, 1 dark,
  2 light; use its palette functions in panel UI, not fixed colours; the panel pass in `host.rs`
  swaps in `theme::panel_visuals`).
- Weather looks and icons → `src/weather.rs` (looks via the widget settings, which may set
  `resize_to` in the widget data) and `assets/meteocons/` (PNG icons, embedded with `include_bytes!`).
- App icon → `assets/icon` (ico built from the icon-1024 cut-out + `icon-small.svg` for ≤24 px), embedded by
  `build.rs` on MSVC (rc.exe); runtime HICONs from the PNGs (`src/appicon.rs`), tray icon from icon-32.png.
- Pausing for full-screen apps / maximized windows / screen off or lock -> `desktop::poll_fullscreen`, `runloop::set_hotkeys_paused`, `runloop::display_asleep`, per-box check in `src/app/boxes.rs` (`box_is_hidden_from_view`, `occ_rect`, `occluded`). Boxes wholly under
  other programs' windows pause too (`box_under_windows`, `desktop::rect_covered` over `desktop::other_windows`, looked at on
  foreground / minimize / move-size events and every 2 s while one is covered; during a window drag nothing counts as covered).
- Files of `src/app/` beyond mod.rs: `toasts.rs` (undo / update / updates-ask / note toasts), `style.rs` (`setup_style`, accent colour, `make_tray`, `TrayCmd`, the `icon` glyph consts), `rename.rs` (F2 rename: `start_rename`, `finish_rename`, `show_rename`, `rename_in_place`), `file_actions.rs` (paste, delete, create new, undo, `selected_paths`, `item_menu_parts`, `item_homes`), `search_ui.rs` (quick search window, search / Recent widgets, type to jump), `nav.rs` (`nav_list`: the left list of categories used by the Personalize and Settings windows), `settings_pages.rs` (Settings window: a left list of nine pages (`PAGES`, `page_name`); `page_settings(ui, page)` builds a `SettingsView`, calls the page's free `settings_*` function (general, behaviour, icons, search, appearance, monitors, rules, backup) which reports what the app must do in `SettingsOut`, applied in `apply_settings_outcome`; also `rules_editor`), `settings_find.rs` ("Find a setting": a new line on a page needs an entry in its table), `backup_list.rs` (saved layouts with a small drawing, read on a helper thread), `boxes.rs` (`show_fences`: the per-pass box loop and its tested helpers `desk_revision`, `night_state`, `box_is_hidden_from_view`, `box_look`, `decide_ink`, `fade_target`; inside the loop no helper takes `self`), `fence_window.rs` (`fence_window`, one box's window: an orchestrator calling small functions for hover-to-open, background, title, tabs, widget content, Back row, Details header, pages, resize grips; the item loop is still inline in it), `fence_logic.rs` (small pure decision rules of the box window with unit tests: click selection, drop key mapping, icon size steps, paging, reorder, resize, page count).
- Games box (a box that fills itself with the games Steam, Epic, GOG, Ubisoft, EA, Battle.net and the Xbox app installed) → `src/games.rs` (readers with unit tests, `scan_items`, `launch_target`, `icon_source`); items are `game:<store>:<id>` (`desktop::is_virtual` is true for them, so no file operations); `Fence.games`, tabs in `fence_view::games_tabs`, page in `personalize::games_settings`.
- Next suggested work: see "Improvement ideas" in `docs/STATUS.md`.
