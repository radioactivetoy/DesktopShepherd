<p align="center"><img src="assets/icon/logo-512.png" width="128" alt="DesktopShepherd logo"></p>

# DesktopShepherd

**Tidy, frosted-glass boxes for your Windows 11 desktop icons. Light on resources, safe by design.**

[Download the latest release](https://github.com/radioactivetoy/DesktopShepherd/releases/latest)
(Setup or Portable) - current version: 2.1.1

<img src="docs/screenshots/overview.png" alt="DesktopShepherd boxes with different looks on a Windows 11 desktop: apps, documents in tabs by kind, a project box, and clock, calendar, weather, stocks, to-do and note widgets" width="100%">

*Translucent boxes hold your icons and widgets, and sit right on the desktop.*

Wallpaper in the screenshots: artwork by Simon Stålenhag (https://www.simonstalenhag.se/).

## What it is

DesktopShepherd puts translucent, frosted-glass boxes on your Windows 11 desktop. Boxes hold your
desktop files, folders and shortcuts, or small widgets such as a clock, weather or a calendar.
The boxes sit behind your windows, like the desktop itself, and the program uses very little
memory and almost no processor time while you work. Its behaviour follows the idea of the
commercial desktop organizers, but it is an original program written in Rust.

## Principles

These rules decide what goes in and what stays out.

- **Stability first.** DesktopShepherd never hooks into or injects code into Explorer, so it
  cannot freeze it. Windows' own desktop icons are hidden while it runs, and a tiny supervisor
  process always gives them back, even after a crash. If the app crashes it is restarted
  (waiting a bit longer after each failure in a row). Your layout is saved atomically, with
  dated backups.
- **Performance.** About 0 % CPU when idle, and no continuous redrawing: a box is redrawn only
  when something changes. Measured on a Windows 11 PC: the main process uses about 80 MB of
  private memory (about 120 MB as Task Manager shows it) and about 0.02 % CPU at idle; the
  supervisor uses about 2 MB and the helper that keeps Windows' right-click menu ready about 20 MB. Memory stays flat over hours (checked with 9 boxes, 2 monitors and
  music playing). While a full-screen app or game runs, or the screen is off or locked, the
  boxes stop drawing and give the shortcuts back (can be turned off in Settings).
- **Privacy.** No telemetry, ever. Online features only work when you turn them on or add them:
  weather, stock prices, agenda calendar links, website icons, your internet address, layout sync
  through your own OneDrive, and a once-a-day check for new versions. They run in the background and
  send nothing about you; the [privacy policy](docs/PRIVACY.md) lists exactly what each one asks for.
- **Native look.** Real Windows glass (the same effect as the taskbar and Start menu), Segoe UI
  and Fluent icons, your Windows accent colour, light and dark menus.
- **No web engine, no Electron.** It is Rust with its own small DirectX 11 renderer and egui for
  the interface. If your graphics card is weak (or over Remote Desktop) it falls back to
  software DirectX (WARP), and if glass cannot start at all, to plain windows with a solid dark
  background.

## Features

### Boxes

- Title on the left, top, bottom, or off; tabs inside a box; lock; rename; delete.
- Roll up a box to its title bar. Hovering opens it again: at once, after a short pause, or only on a click
  (Settings > Box behaviour). Boxes slide open and closed; that can be turned off.
- Pages of boxes (dots show the page; Ctrl+Alt+PageDown / PageUp or the tray icon switch pages).
- When icons do not fit: scroll, or "pages with dots".
- **Folder boxes** show the live contents of a folder, for example Downloads, and can split it
  into tabs by kind (Apps, Files, Pictures…). Inside a subfolder, each part of the path is a click
  away. "Open folders in File Explorer" opens subfolders there instead.
- **Auto-sort box** with your own category rules: by file type, name pattern (`*invoice*`) or age.
  The rules in Settings are the default; any auto-sort or folder box can have its own
  (Personalize > Sorting rules).
- **Group boxes by dragging:** drop a box's title on another box's title and they become tabs of
  one box (the target lights up blue first). Pull a name off the strip to take its box out again;
  it follows the mouse and can be dropped on the desktop or into a third box. Ctrl+Tab and
  Ctrl+Shift+Tab step through the tabs of the box under the mouse.
- **Smart boxes:** "New smart box..." searches a folder and its subfolders. Each tab is a search
  (age, size, type, name, shortcut target); a file shows in every tab it matches, and new files
  appear within seconds. Examples: "Changed this week", "Big files".
- **Games box:** fills itself with the games installed from Steam, Epic, GOG, Ubisoft Connect, the EA app and the Xbox app
  (Battle.net can be turned on), with a tab per store. A double-click starts a game through its store. Drop a program on the box to add a game
  yourself, or hide the ones you don't want. It reads only the lists the stores keep on your PC: no sign-in, nothing sent.
- **Hide when empty:** a box that has nothing to show can disappear until it has again.
- **Drag to reorder:** drag a tab along the box, or a rule by its handle, to change the order.
- **Snapping** to other boxes and screen edges, with an adjustable gap, and an optional grid.
  Hold Alt to place a box freely.
- **Draw a box anywhere:** press Ctrl+Alt+B, drag a rectangle, choose Box, Folder box or a widget.
  Or use "New" in the desktop right-click menu: the box appears where you clicked.
- A keyboard shortcut per box (Ctrl+Alt+F2 to F10) brings it into view; press again to roll it
  up or down.
- Hide or show all boxes with one shortcut (default Ctrl+Alt+D) or from the tray menu.
- Multi-monitor: a box follows a monitor's role (main, second...) or stays on one fixed
  monitor. Positions are remembered separately for each monitor setup (for example laptop alone
  or docked). When a box's monitor is unplugged, the box is hidden (never piled onto another
  screen) and comes back in its place when that monitor returns. Need one meanwhile? Settings > Monitors and layout
  lists them with "Show here for now", which puts the box on the main screen until monitors
  change (it still belongs to its own monitor).
- Optional: boxes fade while the mouse is away.
- Optional: each Windows virtual desktop shows its own page of boxes.

### Icons

- Select with a click, Ctrl/Shift or a rubber band; drag icons between boxes, or out to File
  Explorer and other programs (they move or copy them, as from the desktop; if your desktop is in
  OneDrive, Windows copies by default, hold Shift to move). Files dragged in
  from other programs, archive tools like 7-Zip or NanaZip included, land on the desktop in that
  box; the pointer shows move / copy / shortcut, and Ctrl, Shift and Alt work as on the desktop.
  Dropped on a folder icon in a box, or on a folder box, they go into that folder.
- Explorer-style Ctrl+C / Ctrl+X / Ctrl+V. Files copied anywhere (also from Explorer) paste into
  the box under the mouse (into its folder, for a folder box).
- F2 renames in place, Delete sends to the Recycle Bin (Shift+Delete deletes for good, Windows asks
  first), Enter opens, Alt+Enter shows Properties, Shift+F10 or the menu key opens the right-click
  menu, Ctrl+Shift+N makes a new folder, arrow keys move the selection.
- Ctrl+Z undoes the last move, copy, rename, new item or delete done in the boxes (deleted files
  come back from the Recycle Bin), like on the desktop, and Ctrl+Y does it again. Both are also in the
  box menu, with Paste and Paste shortcut.
- Right-click a box > New > Folder, Text document or Shortcut: made on the desktop (or in a folder box's
  folder), placed in the box and ready to name.
- Rest the mouse on an icon to see its type, size and date modified (a shortcut: where it points);
  Ctrl + mouse wheel makes a box's icons bigger or smaller. Files dropped on a program's icon open
  in that program.
- File extensions show or hide as set in File Explorer; shortcuts never show ".lnk" (can be changed
  in Settings).
- Windows' own desktop icons (Recycle Bin, This PC, your user folder, Network, Control Panel) appear
  in boxes when they are switched on in Windows' "Desktop icon settings". They open, have their own
  right-click menu (Empty Recycle Bin...), and files dropped on the Recycle Bin are deleted (Ctrl+Z
  brings them back). The Recycle Bin shows empty or full.
- Hidden files show (faded) only when File Explorer shows hidden items. Apps dragged from the Start
  menu (Store apps too) become shortcuts, as on the desktop. In a folder box, double-click a subfolder
  to open it inside the box; the Back row or the mouse's back button returns.
- Settings > Desktop icons > "Look for broken shortcuts" finds desktop shortcuts whose program or file is gone and sends the
  ticked ones to the Recycle Bin (never shortcuts to network folders or unplugged drives).
- A box's colour, and its border, can come from the wallpaper's main colour (Personalize).
- No file is ever hidden: with Windows' icons hidden and no auto-sort box, anything that lands on
  the desktop outside a box (a download, an installer's shortcut) goes to a box you pick in
  Settings (default: the first box you made), with a short note.
- Windows' own right-click menu on every icon, with 7-Zip, Send to, Open with... Shift + right-click
  shows its longer version, as in File Explorer. It runs in a separate helper process (never inside Explorer) that keeps it ready, so it
  opens at once.
- Type to jump: with the desktop in front, type a letter to jump to the next icon starting with
  it. Alternatively typing starts a quick search, or does nothing (Settings).
- Icon names wrap at word boundaries.

### Quick search

Press **Ctrl+Shift+Space** (press your own keys in Settings to change it, or turn it off). A search box appears at the top of the main
monitor and finds desktop items by name, file type, or letters in order ("vsc" finds Visual
Studio Code). Optionally it also lists Start menu programs and the pages of Windows' settings. Each result shows which box the item is
in. **Enter** opens it, **Ctrl+Enter** opens its folder, **Esc** closes.

<p>
<img src="docs/screenshots/search.png" alt="Quick search finding two Word documents by file type" width="600">
</p>

### Widgets

**Add widget** (in a box's "New" menu, or after drawing a box) opens a gallery with a small picture
of each one.

| Widget | What it does |
|---|---|
| Clock | Time and date (24-hour option), digital or analog face (optional second hand), plus a world clock: other time zones from Windows' list, with your own labels |
| Sticky note | Free text on a paper-look note, with **bold**, bullets and tick boxes; a long note scrolls |
| Drawing pad | Quick sketches, with colours, three pen widths, an eraser and undo |
| System monitor | CPU, memory, drive space and network speed (with a graph); the connection and the PC's address. Optional: the Wi-Fi name (needs Windows' Location permission; your location is never read or kept) and the internet address (asks api.ipify.org every 30 minutes) |
| Computer | For laptops and desktop PCs. Lines you can turn on or off: computer name, signed-in user, time since Windows started, Windows version, processor / memory / graphics, "restart to finish updates" (only when pending), power mode, battery and battery health (laptops), network connection and each network's address, screens, sound output and input (click either line to choose another device), Bluetooth devices (including Low Energy ones like game controllers) and their batteries |
| Now playing | Current track with cover, play/pause/next/previous; click or drag the progress bar to seek; volume slider and mute appear when you hover; several players switch with dots. The box menu has "Sound output" to pick the speakers |
| Weather | Several places (dots to switch), Meteocons icons, feels-like, humidity, wind, chance of rain, sunrise/sunset, UV, hourly strip and 7 days. Looks: Compact, Standard, Detailed or adapts to the box size |
| Timer | Countdown / Pomodoro timer with a ring that empties; click the timer to type the minutes. The lengths of work and rest can be changed, and a small note says when the time is up |
| Calendar | Month view, optional week numbers; days with events from your Agenda widget get dots, click one to see them |
| To-do list | Checklist: double-click a task to change it, drag to reorder, undo after deleting |
| Agenda | Online calendars from iCal (.ics) links such as Google or Outlook, including repeating events. Month, week and list views, with event details; week events wrap, month view shows a preview of the chosen day, and a Today button jumps back. Each calendar has its own name and colour, and links in an event open with a click |
| Picture frame | PNG, JPEG, GIF, WebP, BMP or TIFF, fit or fill; or a slideshow of all the pictures in a folder (changes every 1, 5, 15 or 60 minutes, optional random order; the mouse wheel moves on or back) |
| Shelf | Drop files on it for a moment (from Explorer or from another box), then select some or all of them and drag them out together into a folder, a mail or a chat. It only remembers where the files are: adding one copies nothing. Dragging out copies (Shift moves); a setting makes moving the default |
| Recent files | The files and folders you opened lately (Windows' own recent list), newest first, with how long ago; click to open, Ctrl + click to open its folder; can show one type only. Read locally, nothing leaves the PC |
| Countdown | Up to five dates with a title ("12 days", "Tomorrow", "Today"); optional hours, dates that repeat every year. Set in the widget settings |
| Stocks & currency | Prices and the change since yesterday for the stocks, currencies and indexes you type in (for example MSFT, EURUSD=X, ^GSPC), from Yahoo Finance every 15, 30 or 60 minutes. Off until you add the widget and symbols; only the symbols are sent. Unofficial source, for information only |
| Links | Web links you choose; click one to open it, or drop an address from your browser to add it. Site icons are optional and off by default |
| Search box | A quick search of your desktop, right in a box; rounded, with the matching part highlighted, and your recent files shown while it is empty |

Widgets stay clean. Their options are in the box's right-click
menu under **"Widget settings..."**, where the box's look can be changed too.

<p>
<img src="docs/screenshots/gallery.png" alt="Add a widget: a gallery with a picture of each widget" width="700">
</p>
<p>
<img src="docs/screenshots/widgets.png" alt="Clock, weather, calendar, timer, note, stocks and to-do widgets" width="700">
</p>
<p>
<img src="docs/screenshots/weather-settings.png" alt="Weather widget settings" width="700">
</p>

### Look and personalization

- Per box: colour with opacity, blur, rounded corners, border thickness and colour, text colour
  and shadow, fonts, title and text size, icon size and spacing, names under icons on or off.
- **Looks:** twenty ready-made looks (Glass, Acrylic, Frosted, Midnight, Rose gold, Pearl, Aurora, Neon edge...),
  each drawn as a small box on a crop of your own wallpaper. Your own saved looks come first; buttons
  show only the glass, dark, light or colourful ones. One click applies a look.
- Give a look to all boxes, or use it for new ones. Copy a look from one box and paste it on another,
  or save it to a file to share it.
- **Inner glow or shadow:** a soft light or a sunken shadow along the inside of the edge.
- **Two-colour borders and backgrounds**, and a drop shadow with its own colour and direction.
- **Light that follows the mouse:** the border lights up near the pointer.
- **Icons in one colour:** grey or tinted, with their own colours back under the mouse.
- **Reset this page:** one button on each page of Personalize puts its options back to their starting values.
- **Details view** (right-click a box > View > Details): one row per item with a small icon, the
  name, date modified and size, like File Explorer. Click a column heading to sort by it; the
  size and then the date column hide when the box is narrow. Selecting, dragging, renaming and
  the Windows menu work exactly as with icons.
- **Group by** (right-click a box > Group by): type, date modified, name or size. Each group gets
  a heading with a thin line, in both views. It only changes what you see, never the saved order.
- **Border styles:** solid, dashed, dotted, double or **glass** (a thin bright crystal edge, lit from
  the top left), following the rounded corners. The drop shadow fades in softly next to the box.
- **Square or round corners, one by one:** click a corner to make it square or round; the glass,
  the drop shadow, the raised look and the picture follow.
- **Glow on hover:** a soft glow along the border (in the accent colour) while the mouse is over
  the box, fading in and out.
- **Darker in the evening:** each box can get darker (and slightly more solid) between evening
  hours you choose once in Settings; the text colour adapts and the switch happens on time
  without anything running in between.
- **Acrylic look:** with Blur at its maximum the glass shows your wallpaper softly blurred, like
  Windows' acrylic. It is made once per wallpaper and kept, so it costs a few MB and no CPU. The
  optional "Grain texture" adds a fine grain.
- **Real frosted glass (trial, off by default):** Windows itself blurs what is behind the box, as strongly
  as you choose.
- **Widget title icons:** a small icon next to a widget's title, chosen in the widget settings.
- **Picture behind the icons:** Personalize > Background. Choose a picture (PNG, JPEG, GIF, WebP, BMP or TIFF), say how
  dark it should be and whether to soften it; the text turns dark or light to stay readable.
- Follows the Windows accent colour for highlights.
- Menus and settings: Light, Dark, or like Windows.
- Adaptive text (optional, on by default): text turns dark by itself over bright parts of the
  wallpaper. It also works with wallpaper slideshows.

<p>
<img src="docs/screenshots/looks-boxes.png" alt="Eight of the built-in looks side by side: Midnight, Rose gold, Aurora, Ember, Pearl, Sea glass, Neon edge and Kraft paper" width="100%">
</p>
<p>
<img src="docs/screenshots/looks.png" alt="The Looks page of Personalize: every look drawn as a real box on the wallpaper" width="700">
</p>
<p>
<img src="docs/screenshots/tab-merge-drag.gif" alt="Dragging a box onto another box's title makes it a tab; pulling the name off the strip takes it out again" width="700">
</p>
<p>
<img src="docs/screenshots/smart-box.png" alt="A smart box searching a folder and its subfolders, with its editor" width="700">
</p>
<p>
<img src="docs/screenshots/personalize.png" alt="Personalize window" width="700">
</p>
<p>
<img src="docs/screenshots/menu-dark.png" alt="Dark menu" width="300">
<img src="docs/screenshots/menu-light.png" alt="Light menu" width="300">
</p>

### Settings and safety net

- Settings has nine pages by subject, and a "Find a setting" box that searches every line and jumps to it.
- The Monitors page shows every monitor with its boxes, and can bring boxes back onto the screen.
- Saved layouts show their date, their boxes and a small drawing, so you know what you restore. You can
  save your own snapshots, and export or import your layout as a file.
- The global shortcuts are changed by pressing the keys you want.
- Personalize works the same way: a list of pages on the left, and an effect's details appear only while
  the effect is on.
- Deleted a box by mistake? Undo it (a note appears for a few seconds; also in the tray and in
  Settings).
- Automatic layout backups, at least one a day while things change. A damaged layout file is kept aside, never
  overwritten, and the newest backup is used.
- Optional, off by default: keep your layout in sync between PCs through OneDrive. Each PC keeps the boxes on its
  own monitors.
- Optional: check for new versions (once a day). An update is installed only if the release's
  checksum list carries the project's own signature.
- Start with Windows: through a Windows scheduled task at logon (no administrator rights), and the
  desktop icons are hidden right after the saved layout is read, so a start is fast and calm.
  Turning the setting off, or uninstalling, removes the task.
- Remembers the pictures of your icons between starts (Settings > Desktop icons, on by default), so
  they show at once instead of one by one. They are kept in one file in the program's data
  folder and never leave your PC.
- Languages: English, Spanish, Catalan, French, German, Italian and Portuguese (follows Windows by default). Native speakers: if a translation reads badly, please suggest better wording in a GitHub issue.

<p>
<img src="docs/screenshots/settings.png" alt="Settings window" width="700">
</p>
<p>
<img src="docs/screenshots/settings-appearance.png" alt="The Appearance page of Settings with theme cards and look cards" width="700">
</p>

## Install

Get the latest files from the
[Releases page](https://github.com/radioactivetoy/DesktopShepherd/releases/latest).

- **Setup (.exe):** installs for your user only, no administrator rights needed. It adds a
  Start menu shortcut and an entry in Windows' Installed apps, where you can uninstall it
  (you are asked whether to keep your saved boxes). Running a newer Setup updates it.
- **Portable (.zip):** unzip anywhere and run `DesktopShepherd.exe`. Because of the
  `portable.txt` file next to it, all settings live in a `data` folder beside the program.
  Delete `portable.txt` to use your user profile instead.

- **Scripted install:** run the Setup with `--install --silent` for an install with no questions
  (works whatever the file is called), and
  `desktopshepherd.exe --uninstall --silent` to remove it (your boxes are kept).
- **winget:** in a terminal run `winget install radioactivetoy.DesktopShepherd` (and
  `winget upgrade radioactivetoy.DesktopShepherd` to update later).
- **Microsoft Store:** a Store version was submitted and is waiting for certification; it is not
  available yet.

Requires **Windows 11**. Other versions have not been tested.

The program is still not code-signed, so Windows SmartScreen may say "unknown publisher". Choose
"More info", then "Run anyway". Updates are checked with the project's own signature (not a
Windows code-signing certificate).

## Quick start

1. Run it. On the first start your Windows desktop icons are hidden and appear inside boxes.
2. **Right-click a box** for its menu: Personalize, Widget settings, New, rename, delete...
3. To add a box: right-click an empty spot of the desktop, choose "Show more options", then
   **DesktopShepherd > New...**, or press **Ctrl+Alt+B** and draw one.
4. Settings are in the **tray icon** menu (and in the box menu).
5. To quit, use the tray menu: the icons come back right away.

## Where your data lives

`%APPDATA%\DesktopShepherd` holds `layout.json` (your boxes), `backups\` (older copies of the
layout) and `log.txt`. The portable version keeps the same files in its `data` folder.
Nothing is ever sent anywhere unless you turn on an online feature: see the
[privacy policy](docs/PRIVACY.md).

## Building from source

Short version:

```powershell
cargo build
.\target\debug\desktopshepherd.exe
```

Read [docs/BUILDING.md](docs/BUILDING.md) first. In particular, never run `cargo update`: some
crates are pinned. Releases are built by GitHub Actions on MSVC (`.github/workflows/release.yml`).
Pushing a tag like `v2.0.0` publishes a Release; the tag must equal the version in `Cargo.toml`
or the workflow stops. The release holds the Setup, the Portable zip, `SHA256SUMS.txt` and
`SHA256SUMS.txt.sig`. Tags containing `beta` or `rc` are marked as pre-releases.

`desktopshepherd.exe --screenshot out.png` draws the settings view off-screen and saves a PNG.

## Project layout (for developers)

| File | Contents |
|---|---|
| `src/main.rs` | start-up, supervisor, panic hook |
| `src/runloop.rs` | the program's own Win32 message loop and hotkeys |
| `src/app/` | application state, boxes UI, menus, settings, drag and drop |
| `src/host.rs`, `src/d3d.rs`, `src/edge.rs` | DirectX / Windows composition box windows and the renderer |
| `src/desktop.rs` | Win32 helpers: desktop scan, hide/show icons, monitors, z-order |
| `src/widgets/` | widget registry (`mod.rs`) and one file per widget (add new widgets here) |
| `src/search.rs`, `src/snap.rs` | quick-search ranking and snapping |
| `src/shellmenu.rs` | Windows' own context menu in a helper process |
| `src/model.rs`, `src/storage.rs` | saved layout and settings, backups |
| `src/install.rs` | built-in installer and uninstaller |
| `src/audio.rs` | volume, mute and sound output for Now playing |
| `src/i18n/` | English, Spanish, Catalan, French, German, Italian and Portuguese texts |

More in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (processes, threads, rendering, every
source file) and [docs/STATUS.md](docs/STATUS.md) (measurements, known issues, ideas).

## Credits and licences

- Weather icons: [Meteocons](https://meteocons.com/) by Bas Milius, MIT licence
  (`assets/meteocons/LICENSE`).
- Weather data: [Open-Meteo.com](https://open-meteo.com/).
- User interface: [egui](https://github.com/emilk/egui).
- Wallpaper in the screenshots: artwork by Simon Stålenhag (https://www.simonstalenhag.se/).
- App icon: based on an image generated with Google Gemini, adapted for DesktopShepherd.

## License

DesktopShepherd is free software under the [GNU General Public License v3.0 or later](LICENSE):
you may use, study, share and change it; if you share a changed version, it must stay under the
same licence, with its source code available.
