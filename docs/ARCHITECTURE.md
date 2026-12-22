# Architecture

## Processes

```
desktopshepherd.exe            supervisor (main.rs: supervise)
  └─ desktopshepherd.exe --worker   the real app (own Win32 loop + egui + DirectX windows)
```

- The supervisor claims a single-instance mutex, starts the worker and waits. Whenever the
  worker exits (quit, crash, kill) it restores Windows' desktop icons. Non-zero exit → restart
  with growing waits for failures in a row (2, 5, 15, 30, 60, 120, then every 300 s; a run of
  ≥ 60 s resets them). Only exit code 0 (a real quit) stops the supervisor. A failed start
  (no DirectX device at all) exits with code 2 and is retried the same way.
- Watchdog: after the worker's first minute the supervisor pings the worker's hidden window every
  10 s (`WATCHDOG_EVERY_MS` in `main.rs`, with a timeout, never blocking). After 3 failed pings in
  a row it kills the worker and restarts it; the icons come back in between like after any exit.
- Clean stop: the worker waits on a named event `Local\DesktopShepherd.Quit`
  (`desktop::watch_quit_signal`, hooked to `runloop::request_quit`). `scripts\stop.ps1` sets
  it, waits up to 5 s and only force-kills if the worker does not leave.
- The worker also has a panic hook that logs and restores icons.
- Log: `%APPDATA%\DesktopShepherd\log.txt`. Layout: `%APPDATA%\DesktopShepherd\layout.json` (written via
  `.tmp` + rename; rolling copies in `backups\`).

## The program's own loop (`runloop.rs`, since phase C)

There is no eframe, no GL and no main window to draw on any more.

- At start the process is set to per-monitor DPI aware v2 (eframe used to do that).
- A hidden top-level window, class/name `DesktopShepherdMain`, is created and **never shown**. It
  receives wake-ups (`WM_APP`) posted by other threads (desktop scan, icon loader, tray...) and
  Windows' shutdown notice (`WM_QUERYENDSESSION` / `WM_ENDSESSION`): on shutdown the app saves
  and puts the desktop icons back.
- The hidden window also handles two more things, both without any hook:
  - `WM_HOTKEY` for the quick-search shortcut (`RegisterHotKey`, chosen by
    pressing the keys, see `src/shortcuts.rs`): it only sets a flag, which `app.rs`
    reads with `take_search_request`.
  - Type to jump (`Settings.desktop_typing`: 0 nothing, 1 jump (default), 2 quick search). While
    the desktop itself is the foreground window (`desktop::foreground_is_desktop`: Progman/WorkerW)
    and Windows' icons are hidden, the window borrows the digit, letter and Enter keys with
    `RegisterHotKey` (`runloop::set_typing_keys`, ids 100+). `WM_HOTKEY` pushes the key to a queue
    that `app.rs` reads with `take_typed`. A foreground WinEvent callback wakes the app on every
    foreground change, so it re-checks each pass and gives the keys back as soon as another window
    (including our own settings, menu or search windows) comes forward. Safety: if a borrowed key
    arrives while the desktop is not in front (a race), the keys are released at once and that key
    is re-sent with `keybd_event`, so typing is never lost. Still no hook.
  - The same window is the owner of Windows' own item menu (see `shellmenu.rs`) and forwards
    `WM_INITMENUPOPUP` / `WM_DRAWITEM` / `WM_MEASUREITEM` / `WM_MENUCHAR` to it
    (`main_wndproc` -> `shellmenu::handle_menu_msg`) so the "Send to" and "Open with" submenus fill in.
  - `WM_DISPLAYCHANGE` (monitor switched off/on, resolution change): it sets a flag read with
    `take_display_changed`. The app then re-reads the monitors, re-places the boxes and puts
    every box back just above the desktop at once, after 1.5 s and after 4 s
    (`DeskApp.restack_at`; log line "display change: re-stacking N boxes").
  - Pausing: the window also gets the power-setting notice (screen off/on) and the session notice
    (lock/unlock); while the screen is off or the session locked all boxes pause
    (`runloop::display_asleep`). `desktop::poll_fullscreen` (run on foreground change,
    minimize/restore, display change, and again after 0.5 s and 1.5 s; no polling) finds a full-screen
    app or game (SHQueryUserNotificationState, or a window covering its whole monitor) or a maximized
    window on a monitor. Boxes centred on a covered monitor are not drawn and have no timer
    (`HostSystem::set_occluded`); a real full-screen app also gives back all global shortcuts
    (`runloop::set_hotkeys_paused`) and holds the toasts. Setting `Settings.pause_fullscreen`
    (default on) covers the full-screen part; maximized windows always pause their monitor.
- The loop sleeps in `MsgWaitForMultipleObjectsEx` until a message arrives or the next due
  pass. Idle = blocked in the wait = 0 % CPU.
- A "root" `egui::Context` is kept only for scheduling: its repaint callback calls
  `runloop::wake_after`. It draws nothing (the one exception is `--screenshot`), so it has no
  fonts (`FontDefinitions::empty()`); screenshot mode still gets fonts.
- The settings window can be resized by its edge with live redraw: `host.rs` tracks
  `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` per panel, and on `WM_SIZE` during that time calls
  `runloop::pass_now()`, which runs one pass right inside the window procedure (a `RefCell`
  `try_borrow` stops it from re-entering).
- Quit = `runloop::request_quit()` (exit code 0, so the supervisor stops).

## Windows inside the worker

- **Menus and settings**: `host::Panel` windows (class `DesktopShepherdPanel`): plain Win32 windows
  with an ordinary flip swap chain, drawn by the boxes' renderer and egui context
  (`HostSystem::panel`, ids `MENU_PANEL` / `SETTINGS_PANEL` / `SEARCH_PANEL` in `app.rs`). The quick
  search box (`show_search`) is such a topmost panel near the top of the main monitor; ranking
  is in `search.rs`. Same input mapping
  as boxes plus clipboard (Ctrl+C/X/V), close button (`WM_CLOSE` → egui close request) and a
  minimum size. The settings page scrolls.
- **Boxes (`host.rs` + `d3d.rs`)**: one plain Win32 window per box
  (`WS_EX_NOREDIRECTIONBITMAP`, no-activate). Content is built with Windows.UI.Composition:
  - `DesktopWindowTarget` → container visual with a rounded geometric clip
  - `HostBackdropBrush` layer (frosted desktop; opacity = blur/40, i.e. a strength
    approximation – the system blur radius is fixed)
  - `CompositionColorBrush` tint layer (box colour × alpha)
  - `SpriteVisual` whose brush is a composition **swap chain**; egui draws the box UI into it
    with our own small D3D11 renderer (`d3d.rs`, HLSL compiled at start-up with D3DCompile,
    premultiplied alpha).
  - All box windows share one egui `Context` (`HostSystem::ctx`), one viewport id per box.
    The wndproc turns Win32 mouse/keyboard messages into egui events, marks the box dirty
    and wakes the loop (grouped: at most one pass per `host::MIN_PASS_GAP`). On each pass
    `HostSystem::frame` draws a box only if it is dirty (input, resize), its look changed, its
    egui timer is due, or the app forces it (`DeskApp::redraw_all`: desktop files, icons,
    layout or shared selection changed; every pass during an icon drag). Skipped boxes run no
    egui pass and present nothing. After each pass the loop re-arms its wake-up with
    `HostSystem::next_due()`. Moving a box does not trigger redraws (only resizing does).
  - Moving a box by mouse: `host::move_with_mouse` runs a helper thread that follows the
    cursor with `SetWindowPos(…SWP_ASYNCWINDOWPOS)`; DWM moves the composed content, so the
    frosted backdrop never flickers.
  - Snapping (`snap.rs`, plain arithmetic with unit tests): within 10 points an edge jumps onto
    (a) another box's edge with a gap between (side by side / stacked), (b) another box's same
    edge (lined up), (c) the monitor's usable area, with the gap inside its edges. Other boxes
    only count when near in the other direction. Alt = no snapping. Settings: `Settings.snap`
    (default on) and `Settings.snap_gap` (default 8 pt, 0-40), both with serde defaults.
    Optional grid: `Settings.snap_grid` (default off) and `grid_size` (default 20 pt); when no
    box or screen edge is within reach, the moved box's top-left / resized edge lands on a
    multiple of the grid (needs snapping on). Moving:
    `host::move_with_mouse(hwnd, grab, Option<Snap>)` snaps in pixels on its helper thread, and
    keeps the exact spot where the box was grabbed (egui's press origin). Resizing: the grip code
    in `app.rs` snaps the right/bottom edge in points. `app.rs` `snap_targets()` gathers the other
    boxes' rectangles (`desktop::window_rect_px`) and the monitors' work areas
    (`desktop::work_areas_px`).
  - Monitor memory: when a move or resize ends, the box's monitor assignment (role index,
    monitor name, offset) is updated at once (`UiState.rebind` on drag stop), so a later monitor
    change cannot send it back to an old monitor.
  - Scales: box positions are always in app screen points (pixels / main display scale, like the
    monitor list and the saved layout); box sizes are in the box's own points (its monitor's
    scale) (`host.rs` `frame()` / `apply_to`, and box creation). Icon drops use the main scale.
    Mixed-scale setups are not tested.
  - Typing: characters outside the basic range (emoji, rare CJK) that arrive as two `WM_CHAR`
    halves are combined; the input method's composition and candidate windows are placed at the
    text cursor (`ImmSetCompositionWindow` / `ImmSetCandidateWindow`, from egui's
    `platform_output.ime`). Copy/paste also works in widgets inside boxes (the note).
  - Moving a box from the app (monitor relayout, "Bring every box back on screen", restoring a
    backup / importing, rolling up from the settings page):
    `DeskApp::place_box` / `place_all_boxes` push `OuterPosition` / `InnerSize` commands to the
    DirectX windows.
  - **GPU fallback**: `d3d::Renderer::new` tries the hardware device first, then
    `D3D_DRIVER_TYPE_WARP` (Windows' software DirectX; logged). WARP is slower but fine for
    small boxes and covers weak GPUs and Remote Desktop.
  - **No-glass fallback**: if Windows' composition cannot start (or env var
    `DESKTOPSHEPHERD_NO_COMPOSITION=1`, for testing), boxes are ordinary windows with their own flip
    swap chain; egui draws a solid dark background and the tint (`HostSystem::has_glass`,
    `Host.glass: Option<Glass>`, `UiState.glass`). Chain: hardware D3D11 + glass, WARP + glass,
    no glass. Only "no D3D device at all" exits with code 2 (the supervisor retries with growing
    waits). WARP and a real "no composition" machine are not testable on this PC; forced
    no-glass mode was tested.
  - Device lost (`DXGI_ERROR_DEVICE_REMOVED/RESET`, e.g. driver update or GPU reset):
    `HostSystem::lost` is set, `app.rs` calls `HostSystem::recover()` (new renderer, fresh
    egui context, box windows recreated); retries every 2 s if it fails.
- Boxes stay behind all windows: `desktop::prepare_box` subclasses them with
  `MA_NOACTIVATE`, and on focus loss they are sent to the bottom. **No hooks into Explorer**
  (the original injects with `SetWindowsHookExW`; we deliberately don't – it can freeze
  Explorer).

## Threads

| Thread | Job |
|---|---|
| main/UI | the loop in `runloop.rs`, egui passes, box frames, D3D rendering |
| folder watch | `desktop::watch_folders`: Windows change notifications on the desktop folders and folder-box folders (asleep otherwise); wakes the desktop reader; every 4 s re-hides Windows' desktop icons if Explorer showed them |
| desktop reader | re-reads the folders when the folder watch or the app wakes it (and once a minute as a safety net); monitors come from WM_DISPLAYCHANGE, not polling |
| short-lived helpers | agenda downloads, drive space (system monitor), picture decoding (picture frame), file pickers, "open file location", paste / Recycle Bin, autostart entry: each on its own thread so the boxes never wait |
| icon loader | SHGetFileInfo/IShellItemImageFactory → textures (cached in `icons.rs`, with a 5 s watchdog that replaces a stuck loader thread); icons are loaded at the size shown in real pixels (`IconCache::get(path, px)`, icon size × display scale), and textures of sizes no longer used are dropped (`IconCache::keep_only_sizes`, called from `app.rs` when the set of sizes changes) |
| `Poller` (`widgets/poller.rs`) | one long-lived helper for slow readings (laptop Wi-Fi/Bluetooth every 30 s, Bluetooth device batteries every 5 min, drive space every 60 s): runs only while a widget keeps asking, sleeps without waking otherwise. Never start a thread per reading |
| media helper | one long-lived thread owning the WinRT media-session manager (Now playing) and the Core Audio objects (`audio.rs`: volume, mute, output device); the UI only reads `audio::current()` and leaves commands for it |
| supervisor watchdog | in the supervisor process: pings the worker's window every 10 s (see Processes) |
| icon hide/show | toggles the desktop ListView asynchronously (never blocks on Explorer) |
| move helper | `host::move_with_mouse`, alive only during a box drag |
| flying icon | topmost layered window during icon drag (`ghost::begin_icon_drag(path, px) -> DragImage`); the picture loads its icon on its own thread and can be cancelled with `DragImage::destroy`, so a slow shortcut (network drive) cannot freeze the boxes |
| quit watcher | waits on the named event `Local\DesktopShepherd.Quit` (`desktop::watch_quit_signal`) |
| show-desktop guard | asleep except for ~0.4–1 s after Win+D (stops once the boxes stayed up for 300 ms; see STATUS) |

Idle the UI thread sleeps: it only wakes on input, a scan change, a widget timer (clock: once
a second) or a wake-up posted by another thread.

## Source files

| File | Contents |
|---|---|
| `main.rs` | arg parsing, supervisor, panic hook, start of the worker |
| `runloop.rs` | the Win32 message loop, hidden `DesktopShepherdMain` window, wake-ups, shutdown notice, quit |
| `app/` (folder) | `app/mod.rs`: `DeskApp` state, update pass, selection/drag/drop, `place_box` / `place_all_boxes`, layout migrations (v2/v3), `Act` command queue. `app/layout_plan.rs`: monitor binding and relayout, first-run planning (`plan_monitor_boxes`), `default_layout`, `sanitize`, `dedupe_items`, adopting loose items. `app/fence_window.rs`: `fence_window`, one box's window (title, tabs, widget content, icon grid / Details rows with the item loop, resize grips, drops from other programs). `app/personalize.rs`: the Personalize window (`show_personalize`, one `tab_*` function per category, look gallery). `app/nav.rs`: `nav_list`, the left list of categories (Personalize and Settings). `app/ui_kit.rs`: the drawn pieces both windows share (setting cards, switches, theme cards, `look_gallery`). `app/settings_find.rs`: the table behind "Find a setting". `app/shortcuts_ui.rs`: the shortcuts list. `app/backup_list.rs`: what each saved layout holds, with its small drawing. `app/gallery.rs`: the "Add a widget" gallery (`CARDS`). `app/lookfile.rs`: a look saved to or loaded from a file. `app/roll.rs`: the timing of the roll-up and open slide (pure). `app/tick.rs`: the steps of the per-pass `update_inner` (pause state, desktop typing via `fence_logic::typed_command`, hotkeys, pages, colours, fonts, tray, display changes, saving), called in a fixed order. `app/actions.rs`: one `act_*` method per `Act` (`process_actions` in mod.rs only dispatches). `app/menus.rs`: box / tab / item menus (`fence_menu`, `show_menu`) and the shared row helpers. `app/search_ui.rs`, `app/settings_pages.rs`, `app/rename.rs`, `app/file_actions.rs`, `app/toasts.rs` (incl. `show_toasts`), `app/boxes.rs` (`show_fences`, the per-pass drawing of all boxes, with tested helper rules), `app/style.rs`, `app/fence_logic.rs`: see CLAUDE.md "Where to start" for what each holds (quick search window and search/Recent widgets; Settings window pages and `rules_editor`; F2 rename; paste/delete/new/undo; toasts; style, accent, tray and icon glyphs; pure box-window rules with tests). Also: `type_ahead` (in `app/search_ui.rs`) (type to jump: open boxes in reading order, all tabs; same letter again = next match; letters within 1 s narrow the prefix; selects, switches tab, scrolls into view via `UiState.scroll_to`; Enter opens the selection within 30 s; mode 2 opens quick search with the typed letter) |
| `shellmenu.rs` | Windows' own context menu for desktop items. Normally one long-lived helper process (`desktopshepherd.exe --shell-menu-server --main <window>`, started 20 s after start) keeps other programs' menu add-ons loaded; requests arrive as WM_COPYDATA and the sender is checked with `runloop::sender_is_us`. A menu is built ahead (`PrepareMenu`) and shown on release. The one-off `--shell-menu` helper is only a fallback. Menu building: `IShellFolder::GetUIObjectOf(IContextMenu)` -> `QueryContextMenu` -> `TrackPopupMenuEx` -> `InvokeCommand` with `CMINVOKECOMMANDINFOEX`. Our own entries are added on top. Shell extensions load only into the helper, never into the app or Explorer. |
| `fileops.rs` | Recycle Bin delete, clipboard (copy/cut as files) and paste into a box (`SHFileOperationW`, undo-able, renames on collision), drops (`drop_into`), the undo stack; `sweep_old_temp` (run on a background thread at start) deletes our own leftover temp folders older than a day |
| `droptarget.rs` | drag and drop with other programs through OLE: boxes are `IDropTarget`s (pointer shows move / copy / shortcut, `choose_op`), files unpacked into %TEMP% by archive tools are copied out before `Drop` returns; `drag_out` starts Windows' own drag (`SHDoDragDrop`) for icons dragged out of a box |
| `store.rs` | Microsoft Store edition: `is_packaged` (running from the MSIX package) and `set_startup_task` (the package's startup task instead of the Run entry); in a package there is no desktop right-click entry and no built-in updater |
| `sysinfo.rs` | extra facts for the Computer widget: restart needed, power mode, signed-in user, hardware summary, sound output, screens, battery health (read by the widget's long-lived poller, hardware read once) |
| `install.rs` | installer (any copy named *setup*.exe) and `--uninstall`: per-user install to `%LOCALAPPDATA%ProgramsDesktopShepherd`, Start menu shortcut, Installed apps entry, Run value; stops a running copy through the quit event |
| `host.rs` | DirectX/composition box and panel windows, input mapping, look (`Look`), device-lost recovery, `move_with_mouse` |
| `d3d.rs` | D3D11 egui renderer (hardware or WARP device, textures, swap chains, draw, `render_offscreen` for `--screenshot`) |
| `desktop.rs` | Win32 helpers: desktop scan, open item, hide/show icons, autostart Run key, single instance, monitors, work areas, z-order, rounding |
| `fence_layout.rs` | what a box shows beyond the plain grid: Group by (`group_order`, `group_runs`, pure `date_group` / `name_group` / `size_group`), `layout_grid` (item rectangles for the icons grid and the details rows, with group headings; one layout path for both views), details rows and column header (`paint_row`, `paint_details_header`, `detail_columns`), group headings, the picture painter (`paint_box_picture`), `picture_brightness`; unit tests |
| `edge.rs` + `shaders/edge.hlsl` | the box's edge (borders, glass edge, hover glow, inner glow or shadow, mouse light) drawn pixel by pixel; an `Edge` travels through egui as a paint callback that `d3d.rs` draws. Compile the shader with `scripts/compile-shaders.ps1` and commit the `.cso` files |
| `frost.rs` | real frosted glass (trial, `Fence.frost`): a Windows composition blur and saturation effect behind the box; any error leaves the usual glass |
| `shortcuts.rs`, `settings_links.rs` | rules for the global shortcuts a person presses; the list of Windows settings pages for quick search |
| `regional.rs`, `reorder.rs` | Windows' clock, first weekday and units; reordering a list by dragging |
| `boxpic.rs` | picture behind a box's icons (`Fence.bg_image` / `bg_dim` / `bg_blur`): one-shot decode thread with the Picture widget's limits, shrink to the box (256 px size buckets, cap 2048, 512 when softened), one blur at load, average brightness; `sync` makes / frees the single texture per box (`UiState.box_pics`); file picker thread (`start_choose` / `take_picked`) |
| `imaging.rs` | the one picture decoder with safe limits (16384 px, 512 MB): `decode_bytes_limited`, `decode_file_limited`; used by boxpic, backdrop, Picture and Now playing |
| `fence_view.rs` | sorting/grid layout of items inside a box; the font list (`FONTS`, `family`, `set_loaded_fonts`): only installed fonts are offered, only fonts in use are loaded (`setup_style(ctx, extra_fonts)` in `app.rs`), each falling back to the default fonts |
| `fence_view.rs` (box outline) | everything that rounds or outlines a box goes through `Fence::corner_radii()` (`model::corner_radii`, per-corner, `square_corners` bitmask): `fv::scaled_radii`, `fv::corner_cr` (egui), `rounded_points(rect, [radii; 4], n)`; `paint_border` (solid / dashed / dotted / double) and `paint_hover_glow`; glass quadrants in `host.rs` (`Glass::shape`), shadow in `shadow.rs` (`rr_cover`) |
| `ghost.rs` | only the flying icon picture while dragging icons between boxes (`begin_icon_drag` returns a `DragImage`; `DragImage::destroy`) and `primary_button_down()` |
| `icons.rs` | icon cache (`get(path, px)`, `keep_only_sizes`); loader watchdog: a load over 5 s is marked failed (placeholder) and a fresh loader thread takes the other pending icons (at most one restart per 5 s) |
| `appicon.rs` | app icon as runtime HICONs (big and small) from the PNGs in `assets/icon`, used for the box windows' class icon and the tray/settings windows; the ico in the exe comes from `build.rs` (MSVC) |
| `shadow.rs` | optional drop shadow: one click-through layered window (`DesktopShepherdShadow`) directly below each box with `Fence.shadow` on (size and intensity per box: `Fence.shadow_size` / `shadow_strength`, percent, default 100), picture via UpdateLayeredWindow (freed right after), `sync` (UI pass), `follow` (move thread), `restack`, `set_visible`, `set_faded`, `destroy` (Host drop) |
| `audio.rs` | volume, mute and default output device name through Core Audio; all COM on the media helper thread, objects kept and recreated only when the output device changes; `set_level` / `set_mute` leave commands for the helper; the box menu's "Sound output" opens Windows' output picker |
| `net.rs` | WinHTTP downloads, the only network code: one shared `fetch(url, max, budget, allow_http)` with a size limit and a time budget; `get_bytes`, `get_bytes_within` and `get_text` wrap it (http or https); agenda calendars call `fetch` with http refused. Call from background threads only |
| `update.rs` | opt-in update check (at start and once a day); only accepts this repo's release assets. An update is installed only if `SHA256SUMS.txt.sig` is the project's ECDSA P-256 signature of `SHA256SUMS.txt` (`signed_by_project`, checked with CNG against the public key `RELEASE_KEY`) and the setup file's SHA-256 is in that list. The Store edition has no updater |
| `apps.rs` | Start menu programs for quick search (helper thread, re-read when 10 minutes old) |
| `vdesk.rs` | virtual desktops: registry change notification, `IVirtualDesktopManager` for our own windows |
| `drawbox.rs` | "Draw a new box" overlay (GDI layered window, only while drawing) |
| `timer.rs` | the timer widget (countdown / Pomodoro); `ring_due` rings timers whose box isn't drawn (other page, hidden, locked) on time |
| `import_original.rs` | reads the original organizer's saved layout so it can be imported |
| `snap.rs` | box snapping arithmetic (pure, 7 unit tests: `cargo test snap`) |
| `search.rs` | quick-search ranking (pure, 4 unit tests): name starts with text, then a word starts with it, then contains it (or file type), then letters in order; 12 results |
| `model.rs` | saved data types: `Layout`, `Fence`, `Tab`, `Settings`, `CategoryRule`, widgets config. Look fields on `Fence` (all with defaults; `sanitize()` repairs odd values): `border_width`, `text_color`, `text_shadow`, `font`, `title_size`, `caption_size`, `show_captions`, `icon_spacing`, `shadow_size`, `shadow_strength`, `bg_image`, `bg_dim`, `bg_blur` (picture behind the icons; part of the look); layout options that are not part of a look: `view` (0 icons, 1 details), `group_by` (0 none, 1 type, 2 date, 3 name, 4 size); the built-in look gallery (`builtin_look_presets`, 9 looks) lives in code and is never saved; `Layout::for_sync` is the copy used for export and OneDrive sync; `Fence::copy_look_from` backs "Apply this look to all boxes" (`Act::ApplyLookToAll`) |
| `agenda.rs` | the agenda widget's data: download of iCal links through `net::fetch` (https only, background thread, every 30 min while shown), iCal reading incl. repeating events (4 unit tests) |
| `storage.rs` | load/save/backups/log; `data_dir()` moves the old `%APPDATA%DeskBoxes` folder to `%APPDATA%DesktopShepherd` once |
| `theme.rs` | light/dark theme for menus and settings (`Settings.theme`; reads the Windows app mode from `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`; palette functions bg, bar, menu, card, text, soft, faint, line, hover, warn; `panel_visuals` for the panel pass in `host.rs`) |
| `backdrop.rs` | wallpaper brightness for adaptive text: helper thread (COM `IDesktopWallpaper`, checks file dates every 30 s and on `poke()`), per-monitor 48x27 luminance grid, `brightness(rect_px)`, `generation()` |
| `ink.rs` (night look) | `set_night(percent)` per box while it draws (box pass in `app.rs`, from `Settings.night_from/to`, `Fence.night_dim`, `model::night_active` / `night_next_switch`); `night_rgb` / `night_alpha` darken tints and fills; reset to 0 after the pass |
| `ink.rs` | text palette for boxes (`set(dark)` per box while it draws; `text`, `strong`, `soft`, `faint`, `line`, `halo`, `gray`, `white_alpha`, `halo_label`); `adapt` darkens a light-on-glass colour on a bright backdrop; `set_accent` / `accent_or` give widgets the wallpaper's intense shade when the box takes its colours from the wallpaper |
| `weather.rs` | weather widget: looks (Compact / Standard / Detailed / adaptive), Meteocons icons from `assets/meteocons/` (MIT, licence file there) embedded as 128 px PNGs |
| `widgets/mod.rs` | widget registry (clock, note, drawing pad, system monitor, calendar, to-do list, agenda, picture frame, recent files, countdown, stocks & currency; the search box is drawn by `search_widget` and the recent-files face by `recent_widget` in `app.rs`) – add new widgets here. The clock has a digital or analog face (`paint_analog`); the picture frame can run a folder slideshow (`slide_current`: one image decoded at a time, folder listed only when it advances). Recent files (`recent.rs`): one long-lived helper reads the Recent folder's shortcuts (change notification, only while drawn) Shelf (`shelf.rs` data + settings, face `shelf_widget` in `src/app/shelf_ui.rs`): paths only; files dropped from other programs arrive through `droptarget` (`Target::Shelf`, `take_shelf`), icons carried from another box through `DropDecision::IntoShelf`; dragging out uses `droptarget::drag_out` with copy only or move only (`Act::DragOut.effects`). Countdown is `countdown.rs`. Stocks & currency (`quotes.rs`) reads Yahoo's chart address through `net` on the shared `Poller` (every 15/30/60 min while shown, symbols one after another, back-off after failed rounds). The system monitor shares one reading for all monitors (CPU/RAM and network speed via `GetIfTable2` every 2 s, drives every 60 s) and reads only while shown. The clock has a world clock (other zones from Windows' list, converted by Windows with daylight saving). Now playing, laptop status and drive space use the long-lived media helper / `Poller` (see Threads) |
| `widgets/` | one folder for the widgets. `mod.rs`: the `DeskWidget` trait, `WidgetKind`, `REGISTRY`, `find`, the shared look helpers (`widget_accent`, `text_scale`, `look_settings`, `arrow_button`…) and the `Nothing` placeholder. `poller.rs`: the shared `Poller`. One file per widget (family): `clock.rs`, `note.rs`, `sketch.rs`, `sysmon.rs`, `calendar.rs`, `todo.rs`, `agenda_widget.rs` (the Agenda UI; its data is `agenda.rs`), `picture.rs`, `computer.rs` (battery, Bluetooth, name, uptime), `media.rs` (Now playing, media helper thread, volume), `netinfo.rs` (connection name, addresses, Wi-Fi). Weather, timer, recent, countdown and quotes live in their own top-level files |
| `i18n/` | `mod.rs`: language lookup, `t`/`tf`, date helpers and the consistency test; one table per language in `es.rs`, `ca.rs`, `fr.rs`, `de.rs`, `it.rs`, `pt.rs` |

(`wallpaper.rs` and the classic GL drawing path were deleted in phase C.)

## Adding a widget

1. In a new file `widgets/<name>.rs` (add `mod <name>;` in `widgets/mod.rs`), write a struct implementing `DeskWidget`
   (`fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput`).
2. Add one `WidgetKind { id, label, icon (Segoe Fluent glyph), default_size, make }` line to
   `REGISTRY`. It appears in the "New widget" menu automatically. State persists in
   `Fence::widget.data` (free-form JSON); no format change needed.
3. Keep it cheap: set `WidgetOutput::repaint_after` only as often as it really changes
   (`None` = redraw on input only); set `changed` when `data` must be saved.
