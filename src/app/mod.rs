//! The running program: each box is its own small borderless window kept at the bottom of the
//! window stack (on the desktop, under every app), plus a settings window opened on demand.
//!
//! Performance rules followed here:
//! * nothing redraws unless the mouse/keyboard touches a box, a file changes, or a widget asks
//!   (a clock wakes once a minute);
//! * reading the desktop folder and loading icons happen on background threads;
//! * saving waits until changes settle, then writes once.

use crate::desktop;
use crate::i18n::{t, tf};
use crate::fence_view::{self as fv, DeskState, ROLLED_HEIGHT};
use crate::fence_layout as fv_layout;
use crate::ghost;
use crate::icons::IconCache;
use crate::model::{Category, DeskItem, Fence, Layout, SortKind, Tab, TabPos, TitlePos, WidgetConfig};
use crate::storage;
use crate::widgets;
use egui::{self, Align, Color32, CursorIcon, FontId, Pos2, Rect, ScrollArea, Sense, UiBuilder, Vec2, ViewportCommand};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod layout_plan;
mod menus;
mod nav;
mod actions;
mod backup_list;
mod boxes;
mod tick;
mod fence_logic;
mod roll;
mod fence_window;
use fence_window::fence_window;
mod file_actions;
mod gallery;
mod personalize;
mod rename;
mod search_ui;
mod shelf_ui;
mod settings_find;
mod settings_pages;
#[cfg(windows)]
mod shortcuts_ui;
mod style;
mod toasts;
mod ui_kit;
#[cfg(test)]
pub(crate) fn colour_names() -> Vec<&'static str> {
    personalize::colour_names()
}

#[cfg(test)]
pub(crate) fn widget_abouts() -> Vec<&'static str> {
    gallery::abouts()
}

/// Ids of the program's own panel windows (box ids are small numbers, so these count down from the top).
#[allow(dead_code)]
pub(crate) mod panel_ids {
    /// The box / item right-click menu.
    pub const MENU_PANEL: u64 = u64::MAX - 1;
    /// The settings window.
    pub const SETTINGS_PANEL: u64 = u64::MAX - 2;
    /// The quick search window.
    pub const SEARCH_PANEL: u64 = u64::MAX - 3;
    /// The rename-an-icon window.
    pub const RENAME_PANEL: u64 = u64::MAX - 4;
    /// The Personalize window of a box.
    pub const PERSONALIZE_PANEL: u64 = u64::MAX - 5;
    /// The "undo delete" toast.
    pub const UNDO_PANEL: u64 = u64::MAX - 6;
    /// The "new version available" toast.
    pub const UPDATE_PANEL: u64 = u64::MAX - 7;
    /// The one-time "check for updates?" question toast.
    pub const UPDATES_ASK_PANEL: u64 = u64::MAX - 8;
    /// The note toast.
    pub const NOTE_PANEL: u64 = u64::MAX - 9;
    /// The "Add a widget" gallery.
    pub const GALLERY_PANEL: u64 = u64::MAX - 10;

    #[cfg(test)]
    mod tests {
        #[test]
        fn ids_are_distinct() {
            use super::*;
            let ids = [MENU_PANEL, SETTINGS_PANEL, SEARCH_PANEL, RENAME_PANEL, PERSONALIZE_PANEL, UNDO_PANEL, UPDATE_PANEL, UPDATES_ASK_PANEL, NOTE_PANEL, GALLERY_PANEL];
            let set: std::collections::HashSet<u64> = ids.iter().copied().collect();
            assert_eq!(set.len(), ids.len());
        }
    }
}

mod lookfile;
use layout_plan::{bind_to_monitor, dedupe_items, default_layout, sanitize};
use nav::nav_list;
/// The saved looks, the default look and its name (what Personalize's Cancel puts back).
type LookSnapshot = (Vec<crate::model::LookPreset>, Option<Box<Fence>>, Option<String>);

pub(crate) use panel_ids::*;
pub use style::{accent, TrayCmd};
use style::{icon, make_tray, refresh_accent, setup_style};
use fence_logic::{drop_items_decision, typed_command, DropDecision, TypedCmd};
use rename::{rename_in_place, RenameState};
use shelf_ui::shelf_widget;
use search_ui::{recent_widget, search_widget, SearchCache, SearchState};
use settings_pages::rules_editor;
#[cfg(test)]
pub(crate) use settings_find::search_keys;

const SAVE_DELAY: Duration = Duration::from_millis(1500);
/// After a save that failed (disk full, file held by another program), the next try.
const SAVE_RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Boxes,
    Behaviour,
    Icons,
    Search,
    Appearance,
    Monitors,
    Rules,
    Backup,
}

enum Act {
    /// Icons dropped at a screen point (points): move them to the box there, or out of their box.
    DropItems { from: u64, paths: Vec<String>, at: Pos2 },
    /// An item was opened from a box (counts for 'Sort by times opened').
    Opened(String),
    MoveItem { path: String, to: u64, tab: usize },
    /// Files dropped on a box from another program: desktop items are placed in the box, others
    /// are first moved or copied onto the desktop (like dropping them there in Explorer).
    DropFiles { paths: Vec<String>, to: u64, tab: usize, op: u8, folder: Option<String> },
    /// Icons dragged out of box `from` over another program's window: Windows' drag takes over.
    /// `effects`: what the other program may do (`DROPEFFECT` bits: 1 copy, 2 move, 4 link; 7 = any).
    DragOut { from: u64, paths: Vec<String>, effects: u32 },
    /// A new folder (or text file) in box `in_box` (0 = the default box), then its name is edited.
    NewFile { folder: bool, in_box: u64 },
    /// A new shortcut to a file (or folder) the person picks, put in box `in_box`.
    NewShortcut { folder: bool, in_box: u64 },
    /// Build Windows' right-click menu for an icon ahead (the mouse rests on it, or the right
    /// button went down), so it opens at once.
    PrepareMenu { from: u64, path: String, extended: bool },
    /// Files dropped onto a program's icon: that program opens them.
    OpenWith { program: String, paths: Vec<String> },
    /// Files dropped on the Recycle Bin: to the Recycle Bin (can be undone).
    RecycleFiles(Vec<String>),
    /// Box menu > Paste / Paste shortcut into this box.
    PasteHere { into: u64, shortcut: bool },
    /// A folder box shows another folder (a subfolder; None = its own folder again).
    Browse { id: u64, to: Option<String> },
    /// Undo the last file operation (Ctrl+Z, box menu > Undo).
    Undo,
    /// Do again what Undo reversed (Ctrl+Y, box menu > Redo).
    Redo,
    MoveToNewFence { path: String },
    NewFence { auto: bool },
    NewWidget(&'static str),
    /// "Widget…": open the gallery to pick one (it takes the waiting `new_place`).
    OpenGallery,
    DeleteFence(u64),
    /// Box menu > Group with...: box `join` joins `keep`'s group (a new one if `keep` has none).
    GroupWith { keep: u64, join: u64 },
    /// Box menu > Remove from group.
    Ungroup(u64),
    /// A name was dragged off a group's strip: the box leaves the group and comes under the mouse, which keeps carrying it.
    TearOut(u64),
    /// A name in a group's strip was clicked: show that box.
    GroupSelect(u64),
    OpenManager,
    RestoreBackup(PathBuf),
    /// Give every box the look of this one (Personalize > Apply this look to all boxes).
    ApplyLookToAll(u64),
    /// Box menu > Paste look: the copied look, on this box.
    PasteLook(u64),
    /// Open the Personalize window for this box.
    Personalize(u64),
    /// Open the settings window of this widget box on its "Widget settings" tab.
    WidgetSettings(u64),
    /// Bring back a deleted box (by its id, looked up in `deleted` when the command runs).
    RestoreDeleted(u64),
    /// A To-do box took tasks off its list: offer "Undo".
    TasksRemoved(u64, widgets::RemovedTasks),
    /// Save the layout to a file / load one (Settings > Layout).
    ExportLayout,
    ImportLayout,
    /// Give this box a keyboard shortcut (0 = none); no other box keeps the same one.
    SetBoxHotkey(u64, u8),
    /// Pick a folder (Windows' folder picker, on its own thread) and make a folder box for it.
    NewFolderBox,
    /// Pick a folder and make a smart box (a live search through it) for it.
    NewSmartBox,
    /// Make a Games box: it fills itself with the games the stores have installed.
    NewGamesBox,
    /// Hide a game (its item path) from a Games box.
    HideGame { from: u64, path: String },
    /// The folders boxes read changed (a smart box searches deeper): tell the reader.
    RefreshWatched,
    /// Right-click on an item: Windows' own menu (and the other selected items with it), with
    /// DesktopShepherd' entries on top, shown by a helper process.
    ItemMenu { from: u64, path: String, extended: bool },
    /// An icon renamed in place (F2): its path and the new name.
    RenameItem { path: String, name: String },
    Quit,
}

/// F2 on an icon: its name becomes editable right under the icon, like Explorer.
struct IconRename {
    path: String,
    box_id: u64,
    text: String,
    /// The whole name was selected once (typing replaces it).
    selected_once: bool,
    /// How many characters of the name are selected at first: the name without its extension,
    /// when the extension shows (like File Explorer).
    select_chars: usize,
    /// The box had the keyboard at least once (losing it afterwards keeps the new name).
    had_focus: bool,
}

#[derive(Default)]
struct UiState {
    selected: Option<String>,
    /// Selected icons (lower-case paths): click, Ctrl+click, or a selection rectangle.
    selection: HashSet<String>,
    /// Icons being dragged: source box and their paths.
    item_drag: Option<(u64, Vec<String>)>,
    /// The folder (a folder icon, or a folder shortcut such as one to a NAS) the dragged icons
    /// are over in their own box: dropping there puts them into it.
    drag_into: Option<Spot>,
    /// The icon the mouse rests on: path, since when, and whether its menu was prepared.
    menu_hover: Option<(String, Instant, Option<bool>)>,
    /// Ctrl + wheel movement not yet turned into an icon size step (less than one click).
    zoom_wheel: f32,
    /// Selection rectangle in progress: box id and where it started (window points).
    band: Option<(u64, Pos2)>,
    /// The icon picture flying with the mouse during an icon drag (window handle).
    drag_image: Option<ghost::DragImage>,
    /// Safety net: when an icon drag was first seen with the mouse button up.
    drag_up_since: Option<Instant>,
    /// (box id, tab index or None for the box title, text being typed)
    renaming: Option<(u64, Option<usize>, String)>,
    /// An icon being renamed in place.
    icon_rename: Option<IconRename>,
    confirm_delete: Option<u64>,
    hover_open: HashSet<u64>,
    /// Rolled-up boxes waiting out the short pause before they open: since when.
    hover_since: HashMap<u64, Instant>,
    /// Each box's roll-up / opening: where it is heading and how far it is.
    rolls: HashMap<u64, roll::Roll>,
    /// The "Animate boxes when they open and roll up" setting.
    animate: bool,
    /// The height the box being drawn shows, when less than its window's (for the glass).
    drawn_height: Option<f32>,
    menu: Option<OpenMenu>,
    /// Boxes whose window corners Windows already rounds, with the radius asked for.
    rounded: HashMap<u64, i32>,
    /// Each box's window handle, once prepared (no-activate, sent behind all windows).
    hwnds: HashMap<u64, isize>,
    /// Boxes that currently have keyboard focus (sent back behind windows when they lose it).
    focused: HashSet<u64>,
    /// Frames left to redraw after a size change, so a grown box never shows a black area.
    burst: HashMap<u64, u8>,
    /// Last known size of each box window.
    sizes: HashMap<u64, Rect>,
    /// A move (kind 0) or resize (1 right, 2 bottom, 3 corner) in progress: box, kind,
    /// mouse position at the start, box rectangle at the start (screen points).
    drag: Option<(u64, u8, Pos2, Rect)>,
    /// Boxes the person just moved or resized: re-read which monitor they're on.
    rebind: HashSet<u64>,
    /// Boxes have Windows' glass (false = no-glass fallback: they paint a solid background).
    glass: bool,
    /// Snapping while moving/resizing (from the settings) and the gap between boxes (points).
    snap_on: bool,
    /// Boxes a Ctrl + drag can take along (shown, unlocked: id and window), the ones moving along
    /// in the drag now, and whether such a drag just ended (their saved places are read next pass).
    movable: Vec<(u64, isize)>,
    /// Every box (id, name) for the "Group with..." list, and the groups (members with names, and
    /// the shown one) for the strip of names; both refreshed each pass.
    box_names: Vec<(u64, String)>,
    groups: Vec<(Vec<(u64, String)>, u64)>,
    move_group: Vec<u64>,
    /// The box whose title the dragged box is over right now (it shows a highlight: drop to group).
    drop_hint: Option<u64>,
    /// The name on a group's strip that is being dragged out (so the box is only pulled out once).
    tear_sent: Option<u64>,
    /// The highlight changed: every box draws once more.
    hint_redraw: bool,
    group_moved: bool,
    snap_gap: f32,
    /// Grid size in points (0 = grid snapping off).
    snap_grid: f32,
    /// Open the quick-search window on the next pass (box menu, tray, shortcut).
    open_search: bool,
    /// Hide or show all boxes on the next pass (tray).
    toggle_hidden: bool,
    /// Tray: Quick Reveal.
    toggle_reveal: bool,
    /// Where the next new box goes (and when that was decided).
    new_place: Option<(NewPlace, Instant)>,
    /// Where the open box menu was opened (screen points).
    menu_at: Pos2,
    /// Start drawing a new box on the next pass (menu, tray).
    start_draw: bool,
    /// When the mouse was last over each box (for fading).
    hover_at: HashMap<u64, Instant>,
    /// Boxes the mouse is over right now (for the hover lift of the drop shadow).
    hot_boxes: std::collections::HashSet<u64>,
    /// Pages: how many there are and which is shown (for the box menu), and a switch asked
    /// for from the tray.
    page_count: u32,
    current_page: u32,
    page_step: i32,
    /// Scroll this icon (lower-case path) into view in its box (type to jump).
    scroll_to: Option<String>,
    /// Each box's icons as last drawn (paths, in order), how many fit in a row and where each one sits, for the arrow
    /// keys and Ctrl+A.
    grid_order: HashMap<u64, (Vec<String>, usize, Vec<Rect>)>,
    /// The look taken with "Copy look" in a box menu, until the program closes.
    copied_look: Option<Box<Fence>>,
    /// Commands for box windows from elsewhere (menus, monitor changes): box id, command.
    box_cmds: Vec<(u64, ViewportCommand)>,
    /// Boxes whose next position update comes from a move or resize by the person.
    moved_by_person: HashSet<u64>,
    /// Each box's `visible_tabs` result with the fingerprint it was made for (see `fv::tabs_key`).
    tabs_cache: HashMap<u64, (u64, Arc<TabsData>)>,
    /// Each box's picture behind the icons (textures; see `boxpic.rs`), held only while the box is drawn.
    box_pics: crate::boxpic::Pics,
    /// The boxes that held a widget at the last pass (to free the textures of one that went away).
    widget_boxes: Vec<u64>,
    /// The blurred wallpaper (Acrylic look), one texture per monitor, only while a box uses it.
    wall_blur: crate::backdrop::WallBlur,
    /// A widget changed its data (typing in a note): save soon, but only that box redraws.
    save_soon: bool,
    /// Each search box widget's last answer (see `search_widget`).
    search_cache: HashMap<u64, (u64, Arc<Vec<DeskItem>>)>,
}

/// A box's tabs as drawn: names and items, plus each item's lower-case path (made once, not per frame).
struct TabsData {
    tabs: Vec<(String, Vec<DeskItem>)>,
    keys: Vec<Vec<String>>,
    /// Per tab: where each group starts (first item index, English heading); empty = no groups.
    runs: Vec<Vec<(usize, String)>>,
}

/// Adaptive text: what was decided per box (by box id) and what it was decided for.
#[derive(Default)]
struct InkCache {
    /// Does the box draw dark ink now.
    dark: HashMap<u64, bool>,
    /// The rectangle (pixels) the decision was made for.
    rects: HashMap<u64, [i32; 4]>,
    /// The wallpaper reading (backdrop generation) its text colour was chosen for. A box that
    /// was hidden (other page, covered, screen off) when the wallpaper changed is re-checked when shown.
    gen: HashMap<u64, u64>,
    /// The picture brightness (thousandths, None = no picture) its text colour was chosen for.
    pic: HashMap<u64, Option<i32>>,
    /// The box tint (colour and opacity, night look included) its text colour was chosen for.
    tint: HashMap<u64, [u8; 4]>,
}

impl InkCache {
    /// Forget the dark/rect/generation decisions (adaptive text switched off). The picture and
    /// tint readings are kept, as they always were.
    fn clear_decisions(&mut self) {
        self.dark.clear();
        self.rects.clear();
        self.gen.clear();
    }
}

/// The boxes icons can be moved to (plain boxes): id, name and tab names.
type MoveTargets = Arc<Vec<(u64, String, Vec<String>)>>;
/// What the box windows were shown or hidden for: page, all hidden, each box's (id, page, away).
type ShownFor = (u32, bool, Vec<(u64, u32, bool)>);
/// A broken shortcut found in Settings > Desktop icons > Broken shortcuts: its path and name.
type BrokenShortcut = (String, String);

pub struct DeskApp {
    layout: Layout,
    items: HashMap<String, DeskItem>,
    /// Counts scan results, so caches built from `items` know when they are out of date.
    items_rev: u64,
    /// The quick search's last result list, with what it was made for (query, desktop items,
    /// boxes, program list): searching again only when one of those changed.
    search_cache: Option<SearchCache>,
    /// What the boxes hold (fingerprint), the paths of boxes that are not auto-sort (lower-case)
    /// and the box list for menus: rebuilt only when that fingerprint changes.
    claimed_cache: Option<(u64, Arc<HashSet<String>>, MoveTargets)>,
    scan_rx: Receiver<HashMap<String, DeskItem>>,
    scan_wake: Sender<()>,
    extra_paths: Arc<Mutex<Vec<String>>>,
    icons: IconCache,
    spacing: (f32, f32),
    ui: UiState,
    actions: Vec<Act>,
    dirty_at: Option<Instant>,
    persist: bool,
    manager_open: bool,
    page: Page,
    /// Drawing the settings view off-screen for `--screenshot` (no windows, nothing saved).
    screenshot: bool,
    tray_cmds: Arc<Mutex<Vec<TrayCmd>>>,
    #[cfg(windows)]
    tray: Option<style::Tray>,
    icons_hidden: bool,
    backups: Vec<PathBuf>,
    /// When the last automatic backup was made or looked at (so a save doesn't list the folder).
    backup_checked: Option<std::time::SystemTime>,
    /// Displays, ordered by role (main first), and a flag the watcher sets when they change.
    monitors: Vec<desktop::Monitor>,
    monitors_shared: Arc<Mutex<Vec<desktop::Monitor>>>,
    monitors_changed: Arc<std::sync::atomic::AtomicBool>,
    /// The DirectX/composition box windows (None only for `--screenshot`).
    #[cfg(windows)]
    hosts: Option<crate::host::HostSystem>,
    /// This pass draws every box (`redraw_all` was set): menu and settings draw too.
    panel_force: bool,
    /// Bring the settings window to the front on its next pass (tray "Open" while it's open).
    focus_settings: bool,
    /// The "Add a widget" gallery, while it is open.
    gallery: Option<gallery::Gallery>,
    /// The box whose Personalize window is open, and whether to bring that window forward.
    personalize: Option<u64>,
    focus_personalize: bool,
    /// Which tab of that window: 0 = look, 1 = widget settings.
    personalize_tab: personalize::PTab,
    /// The box as it was when Personalize opened (Cancel puts it back).
    personalize_before: Option<Fence>,
    /// The saved looks and the default look as they were when Personalize opened, for Cancel.
    personalize_before_looks: Option<LookSnapshot>,
    /// Widget settings the Personalize window changed (Cancel undoes only these, not what was
    /// typed into the widget meanwhile, like a note's text).
    personalize_touched: HashSet<String>,
    /// The name of a look just loaded from a file, for the Looks page to show as picked.
    loaded_look: Option<String>,
    /// "Apply this look to all boxes…" was clicked once and waits for the second click.
    personalize_ask_all: bool,
    /// Every box's look as it was before it was given to all boxes (empty = it wasn't), for Cancel.
    personalize_before_all: Vec<(u64, Fence)>,
    /// Shared data changed (files, icons, layout, selection): every box draws on the next pass.
    /// Otherwise a DirectX box draws only for its own reasons (see `HostSystem::frame`).
    redraw_all: bool,
    /// Icon sizes (pixels) the boxes showed last pass (see `IconCache::keep_only_sizes`).
    icon_sizes: Vec<u32>,
    /// Fingerprint of the box settings that hotkeys, icon sizes and fonts are worked out from.
    cfg_fp: Option<u64>,
    /// The quick search or the settings window was open last pass (they use extra icon sizes).
    extra_icons_open: bool,
    /// When unused icons were last dropped.
    icon_sweep_at: Instant,
    /// Fonts the boxes use, loaded into the drawing context (see `setup_style`).
    font_names: Vec<String>,
    /// When to put all boxes back just above the desktop after a display change.
    restack_at: Vec<Instant>,
    /// A look at the window stack found a program under the boxes: look again then (it may still be settling).
    stack_recheck: Option<Instant>,
    /// The quick-search window, while open.
    search: Option<SearchState>,
    /// A folder chosen in the folder picker (New > Folder box…), waiting to become a box.
    picked_folder: Arc<Mutex<Option<String>>>,
    /// A box just pulled out of a group by dragging its name: (box, where on the box the mouse holds it in
    /// pixels, since when, already carried by the mouse). It follows the mouse until the button is let go.
    tear: Option<(u64, (i32, i32), Instant, bool)>,
    /// The rename window (F2), while open: the item and the new name being typed.
    rename: Option<RenameState>,
    /// Files pasted with Ctrl+V that landed on the desktop, to put in the box worked in:
    /// (path, box, tab). Filled by the paste thread.
    pasted: Arc<Mutex<Vec<(String, u64, usize)>>>,
    /// What an open Windows menu is for: clicked path, all paths, "Move to" box ids by position.
    menu_ctx: Option<(String, Vec<String>, Vec<u64>)>,
    /// The icon whose Windows menu was asked for (box, path): DesktopShepherd's own menu opens for it
    /// if the menu helper does not answer.
    menu_fallback: Option<(u64, String)>,
    /// The quick-search shortcut registered with Windows (modifiers and key; None = register again) and
    /// whether Windows accepted it.
    hotkey_applied: Option<(u32, u32)>,
    hotkey_ok: bool,
    /// The hide/show shortcut registered (index), whether Windows accepted it, and whether the
    /// boxes are hidden right now.
    hide_hotkey_applied: Option<(u32, u32)>,
    hide_hotkey_ok: bool,
    /// Quick Reveal: the shortcut registered (modifiers and key) and accepted, and since when the boxes are
    /// above the windows (None = normal).
    reveal_hotkey_applied: Option<(u32, u32)>,
    reveal_hotkey_ok: bool,
    revealed: Option<Instant>,
    group_redraw_at: Option<Instant>,
    boxes_hidden: bool,
    /// Boxes whose monitor isn't connected (by role or physical display, per the setting): not
    /// shown and not moved, back when that monitor returns. Never saved.
    away: HashSet<u64>,
    /// The part of `away` that is boxes whose monitor isn't connected (the rest of `away` is
    /// boxes in a group that are not the one shown).
    monitor_away: HashSet<u64>,
    /// Boxes with "Hide when empty" that hold nothing now (hidden like boxes of a missing monitor).
    empty_hidden: HashSet<u64>,
    /// The `desk_rev` the empty check last ran for.
    empty_rev: u64,
    /// Boxes whose monitor isn't connected but that the person chose to show on the main screen
    /// for now (Layout page). Their monitor assignment is kept; cleared when monitors change.
    visiting: HashSet<u64>,
    /// The monitor setup the boxes are placed for (see `desktop::setup_key`).
    current_setup: String,
    /// What the box windows were last shown or hidden for (page, hidden, each box: page and away).
    shown_for: Option<ShownFor>,
    page_hotkeys_set: bool,
    /// Paused because a full-screen app or game is in front (see `desktop::poll_fullscreen`).
    fs_paused: bool,
    /// Screen off or session locked (nothing is drawn), and the monitor (pixels) covered by a
    /// full-screen or maximized window of another program.
    asleep: bool,
    occ_rect: Option<[i32; 4]>,
    /// Other programs' windows (pixels): a box wholly under them is not drawn.
    other_windows: Vec<[i32; 4]>,
    /// How many boxes windows covered at the last pass (logged when it changes).
    covered_count: usize,
    /// Boxes not drawn right now because nobody can see them (redrawn at once when they can be seen).
    occluded: HashSet<u64>,
    /// Deleted boxes (for Undo) and when they were deleted.
    deleted: Vec<(Fence, Instant)>,
    /// Tasks taken off To-do lists (for Undo): the box, the tasks and when.
    removed_tasks: Vec<(u64, widgets::RemovedTasks, Instant)>,
    /// A layout file chosen in "Import layout…", waiting to be loaded.
    picked_layout: Arc<Mutex<Option<String>>>,
    /// Box shortcuts registered now (numbers 1..9 = Ctrl+Alt+F2..F10).
    box_hotkeys_applied: Option<Vec<u8>>,
    /// A request left from before the start (desktop menu while not running) was looked for.
    pending_checked: bool,
    /// When this run started (the first update check waits a little).
    started_at: Instant,
    /// The accent setting last applied.
    accent_applied: Option<bool>,
    /// Adaptive text decisions per box (see `InkCache`).
    ink: InkCache,
    /// The adaptive-text setting last applied.
    ink_applied: Option<bool>,
    /// OneDrive sync: the shared file's time we last wrote or loaded, and when it was checked.
    sync_seen: Option<std::time::SystemTime>,
    sync_check_at: Instant,
    /// The next RestoreBackup comes from the OneDrive copy: keep this PC's agenda links.
    restoring_sync: bool,
    /// Keeps a layout just loaded from OneDrive from being sent straight back.
    sync_echo: tick::SyncEcho,
    /// The whole layout was replaced this pass (backup, import, OneDrive): boxes keep their pages.
    layout_replaced: bool,
    /// A short message at the bottom of the main monitor (e.g. a refused rename), with its start time.
    note: Option<(String, Instant)>,
    /// A folder or file just made with New: its name is edited as soon as its box shows it.
    pending_rename: Option<(String, Instant)>,
    /// The desktop read (`items_rev`) last checked for items in no box (`adopt_loose_items`).
    adopted_rev: u64,
    /// Settings > Broken shortcuts: the last search (None = not looked yet), the ticked ones, and
    /// whether a search is running.
    broken: Arc<Mutex<Option<Vec<BrokenShortcut>>>>,
    broken_ticked: HashSet<String>,
    broken_busy: Arc<std::sync::atomic::AtomicBool>,
    /// The menu server was started ahead of the first right-click.
    menu_warmed: bool,
    /// The virtual desktop last seen (index).
    vdesk_seen: Option<usize>,
    /// The desktop menu entries were written for this run.
    desktop_menu_applied: Option<bool>,
    /// Type to jump: what was typed recently on the desktop and when (a pause starts over).
    ta_buf: String,
    ta_last: Option<Instant>,
}

/// Debug switches from the environment, read once (0 repaint, 1 ink, 2 draws, 3 drag).
fn debug_flag(i: usize) -> bool {
    static FLAGS: std::sync::OnceLock<[bool; 4]> = std::sync::OnceLock::new();
    let f = FLAGS.get_or_init(|| {
        let on = |n: &str| std::env::var_os(n).is_some();
        [on("DESKTOPSHEPHERD_DEBUG_REPAINT"), on("DESKTOPSHEPHERD_DEBUG_INK"), on("DESKTOPSHEPHERD_DEBUG_DRAWS"), on("DESKTOPSHEPHERD_DEBUG_DRAG")]
    });
    f.get(i).copied().unwrap_or(false)
}

/// Passes and box frames drawn (for DESKTOPSHEPHERD_DEBUG_DRAWS).
static DRAW_STATS: (std::sync::atomic::AtomicU64, std::sync::atomic::AtomicU64) =
    (std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0));
static DRAW_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static UPDATE_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A cheap fingerprint of the UI state that several boxes show (selection, renaming, an icon
/// drag): when it changes in one box, the others draw again too.
/// What the desktop read holds: name, size, date and hidden flag of every item, so a changed file
/// (or an emptied Recycle Bin) is noticed too. Order-independent, no allocation.
fn scan_fingerprint(found: &HashMap<String, DeskItem>) -> (u64, usize) {
    use std::hash::{Hash, Hasher};
    let mut sum: u64 = 0;
    for (k, v) in found {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (k, &v.name, v.size, v.modified, v.hidden).hash(&mut h);
        sum = sum.wrapping_add(h.finish());
    }
    (sum, found.len())
}

fn shared_ui_fingerprint(st: &UiState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // Order-independent sum over the selection set.
    let mut sel: u64 = 0;
    for p in &st.selection {
        let mut ph = std::collections::hash_map::DefaultHasher::new();
        p.hash(&mut ph);
        sel = sel.wrapping_add(ph.finish());
    }
    (sel, st.selection.len(), &st.selected, st.renaming.as_ref().map(|r| (r.0, r.1)), st.item_drag.is_some()).hash(&mut h);
    h.finish()
}

/// A cheap fingerprint of what the boxes hold (ids, kinds, names, tabs and their items), and
/// whether an auto-sort rule depends on file age. No allocation: just hashing.
fn layout_fingerprint(layout: &Layout) -> (u64, bool) {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in &layout.fences {
        (f.id, f.auto_sort, f.kind_tabs, f.widget.is_some(), &f.name, &f.folder, &f.browse, f.hide_when_empty, &f.smart, &f.games).hash(&mut h);
        if let Some(rs) = &f.categories {
            for r in rs {
                (&r.name, &r.exts, &r.pattern, r.days, &r.target, r.min_mb, r.max_mb, r.kind, r.sort, r.sort_reverse).hash(&mut h);
            }
        }
        for t in &f.tabs {
            (&t.name, &t.items).hash(&mut h);
        }
    }
    (h.finish(), layout.settings.categories.iter().any(|r| r.days > 0) || layout.fences.iter().any(|f| (f.auto_sort || f.kind_tabs) && f.categories.as_ref().is_some_and(|rs| rs.iter().any(|r| r.days > 0))))
}

/// A fingerprint of the box settings that shortcuts, icon sizes and fonts come from.
fn boxes_config_fingerprint(layout: &Layout, scale: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    scale.to_bits().hash(&mut h);
    for f in &layout.fences {
        (f.hotkey, f.icon_size, &f.font, f.widget.as_ref().map(|w| w.kind == "search").unwrap_or(false)).hash(&mut h);
    }
    h.finish()
}

fn clean_paths(layout: &Layout) -> Vec<String> {
    let mut v: Vec<String> = layout.fences.iter().flat_map(|f| f.tabs.iter().flat_map(|t| t.items.iter().cloned())).collect();
    // Folder boxes: the scanner lists these folders too.
    v.extend(layout.fences.iter().filter_map(|f| f.shown_folder()).map(|d| format!("dir:{d}")));
    v.extend(layout.fences.iter().filter_map(|f| f.smart.as_ref()).map(|s| format!("smart:{}:{}", s.depth, s.root)));
    // Games boxes: one entry holding every store any of them has on (nothing is read for a store
    // that is off everywhere).
    let games = layout.fences.iter().filter_map(|f| f.games.as_ref()).fold(0, |m, g| m | crate::games::mask_of(&g.stores));
    if games != 0 {
        v.push(format!("games:{games}"));
    }
    v
}

impl DeskApp {
    /// `root`: the run loop's scheduling context (see runloop.rs); in `--screenshot` mode it
    /// also draws the settings view. Returns None when the boxes can't be shown at all.
    pub fn new(root: &egui::Context, screenshot: Option<PathBuf>) -> Option<Self> {
        let ctx = root.clone();
        let persist = screenshot.is_none();
        if !persist {
            setup_style(&ctx, &[]);
        }
        if persist {
            // Keep the boxes visible when Show desktop (Win+D) brings the desktop forward.
            desktop::watch_show_desktop();
        }

        let loaded = if persist { storage::load() } else { None };
        let first_run = loaded.is_none();
        let mut layout = loaded.unwrap_or_default();

        desktop::set_hide_shortcut_ext(layout.settings.hide_shortcut_ext);
        crate::icons::set_disk_cache(layout.settings.icon_cache);
        // The first desktop read happens right away (it is quick) so boxes start filled.
        let initial = desktop::scan(&clean_paths(&layout));
        if first_run {
            crate::i18n::set_lang(layout.settings.language); // the first boxes get their names in this language
            // Read where Windows' icons sit before anything else (a short read-only shell call on
            // its own thread, at most 3 s; None = keep the simple layout).
            let icon_positions = desktop::desktop_icon_positions(Duration::from_secs(3));
            storage::log_line(&format!(
                "first run: {} icon position(s) read from Windows",
                icon_positions.as_ref().map(|v| v.len() as i64).unwrap_or(-1)
            ));
            layout = default_layout(&initial, icon_positions.as_deref());
            // Just installed by the setup: start with Windows (the setup asked for it).
            if std::env::var_os("DESKTOPSHEPHERD_INSTALLED").is_some() {
                layout.settings.start_with_windows = true;
            }
        }
        sanitize(&mut layout);
        // Hide Windows' own icons as early as possible (at logon this is seconds before the boxes
        // are ready: the graphics start-up below is the slow part). Only for an existing layout
        // with boxes, never on the first run. If the start fails, the icons are given back.
        let mut icons_hidden_early = false;
        if persist && !first_run && layout.settings.hide_desktop_icons && !layout.fences.is_empty() {
            desktop::set_desktop_icons_visible(false);
            icons_hidden_early = true;
        }
        // The language, before any text is made (tray menu, windows).
        crate::i18n::set_lang(layout.settings.language);
        refresh_accent(layout.settings.follow_accent);
        crate::theme::refresh();
        crate::theme::set_choice(layout.settings.theme);
        if persist {
            storage::backup_now(&layout);
            if first_run {
                let _ = storage::save(&layout);
            }
        }

        // Background desktop reader: re-reads the folders when the folder watcher (below) or the app
        // wakes it, and only reports when something actually changed.
        let extra_paths = Arc::new(Mutex::new(clean_paths(&layout)));
        let monitors_now = desktop::monitors();
        let monitors_shared = Arc::new(Mutex::new(monitors_now.clone()));
        let monitors_changed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (scan_tx, scan_rx) = channel();
        let (wake_tx, wake_rx) = channel::<()>();
        {
            let extra = extra_paths.clone();
            let ctx = ctx.clone();
            let mut last: (u64, usize) = scan_fingerprint(&initial);
            // Woken by the folder watcher (a file was added, removed, renamed or changed) or by the
            // app; once a minute anyway as a safety net (monitors: WM_DISPLAYCHANGE). Ends when the
            // app is gone.
            let _ = std::thread::Builder::new().name("desktop-scan".into()).spawn(move || {
                while let Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) = wake_rx.recv_timeout(Duration::from_secs(60)) {
                    while wake_rx.try_recv().is_ok() {} // several changes at once: one read
                    let extras = extra.lock().map(|e| e.clone()).unwrap_or_default();
                    let found = match std::panic::catch_unwind(|| desktop::scan(&extras)) {
                        Ok(f) => f,
                        Err(_) => continue,
                    };
                    // A smart box reads whole folder trees: at most one read every 5 s while one exists.
                    let has_smart = extras.iter().any(|p| p.starts_with("smart:"));
                    let keys = scan_fingerprint(&found);
                    if keys != last {
                        last = keys;
                        if scan_tx.send(found).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                    if has_smart {
                        std::thread::sleep(Duration::from_secs(5));
                    }
                }
            });
        }
        // Folder watcher: Windows tells us when something in the desktop folders (or a folder
        // box's folder) changes; the thread sleeps otherwise. It also keeps Windows' own desktop
        // icons hidden (Explorer can show them again) with a cheap check every 4 s.
        {
            let extra = extra_paths.clone();
            let wake = wake_tx.clone();
            desktop::watch_folders(
                move || {
                    let mut dirs: Vec<(std::path::PathBuf, bool)> = desktop::desktop_dirs().into_iter().map(|d| (d, false)).collect();
                    if let Ok(e) = extra.lock() {
                        dirs.extend(e.iter().filter_map(|p| p.strip_prefix("dir:")).map(|d| (std::path::PathBuf::from(d), false)));
                        // A smart box also hears about changes in the folders inside its folder.
                        dirs.extend(e.iter().filter_map(|p| p.strip_prefix("smart:")).filter_map(|r| r.split_once(':')).map(|(_, d)| (std::path::PathBuf::from(d), true)));
                        // A Games box also hears about games installed or removed (the stores' folders).
                        if e.iter().any(|p| p.starts_with("games:")) {
                            dirs.extend(crate::games::watch_dirs().into_iter().map(|d| (d, false)));
                        }
                    }
                    dirs
                },
                move || wake.send(()).is_ok(),
            );
        }

        // Boxes drawn by Windows' composition system with DirectX (software DirectX if the
        // graphics card can't). Without it there is nothing to show: the supervisor retries later.
        #[cfg(windows)]
        let hosts = if persist {
            match crate::host::HostSystem::new(&ctx) {
                Ok(h) => {
                    setup_style(&h.ctx, &[]);
                    Some(h)
                }
                Err(e) => {
                    storage::log_line(&format!("DirectX boxes unavailable: {e:?}"));
                    if icons_hidden_early {
                        desktop::restore_desktop_icons();
                    }
                    return None;
                }
            }
        } else {
            None
        };
        let tray_cmds = Arc::new(Mutex::new(Vec::new()));
        #[cfg(windows)]
        let tray = if persist { make_tray(&ctx, tray_cmds.clone()) } else { None };

        if persist {
            desktop::set_low_priority(layout.settings.low_priority);
        }
        let mut app = Self {
            items: initial,
            scan_rx,
            scan_wake: wake_tx,
            extra_paths,
            icons: IconCache::new(&ctx),
            spacing: desktop::icon_spacing(),
            ui: UiState::default(),
            items_rev: 0,
            search_cache: None,
            claimed_cache: None,
            actions: Vec::new(),
            dirty_at: None,
            persist,
            manager_open: !persist || first_run || layout.fences.is_empty(),
            page: if persist { Page::Boxes } else { Page::Monitors },
            screenshot: screenshot.is_some(),
            tray_cmds,
            #[cfg(windows)]
            tray,
            icons_hidden: icons_hidden_early,
            backups: storage::list_backups(),
            backup_checked: storage::last_auto_backup(),
            monitors: monitors_now,
            monitors_shared,
            monitors_changed,
            #[cfg(windows)]
            hosts,
            panel_force: true,
            focus_settings: false,
            gallery: None,
            personalize: None,
            focus_personalize: false,
            personalize_tab: personalize::PTab::Looks,
            personalize_before: None,
            personalize_before_looks: None,
            personalize_touched: HashSet::new(),
            loaded_look: None,
            personalize_ask_all: false,
            personalize_before_all: Vec::new(),
            redraw_all: true,
            icon_sizes: Vec::new(),
            cfg_fp: None,
            extra_icons_open: false,
            icon_sweep_at: Instant::now(),
            font_names: Vec::new(),
            restack_at: Vec::new(),
            stack_recheck: None,
            search: None,
            menu_ctx: None,
            menu_fallback: None,
            rename: None,
            picked_folder: Arc::new(Mutex::new(None)),
            tear: None,
            pasted: Arc::new(Mutex::new(Vec::new())),
            hotkey_applied: None,
            hotkey_ok: true,
            hide_hotkey_applied: None,
            hide_hotkey_ok: true,
            reveal_hotkey_applied: None,
            reveal_hotkey_ok: true,
            revealed: None,
            group_redraw_at: None,
            boxes_hidden: false,
            away: HashSet::new(),
            monitor_away: HashSet::new(),
            empty_hidden: HashSet::new(),
            empty_rev: 0,
            visiting: HashSet::new(),
            current_setup: String::new(),
            shown_for: None,
            page_hotkeys_set: false,
            fs_paused: false,
            asleep: false,
            occ_rect: None,
            other_windows: Vec::new(),
            covered_count: 0,
            occluded: HashSet::new(),
            deleted: Vec::new(),
            removed_tasks: Vec::new(),
            picked_layout: Arc::new(Mutex::new(None)),
            box_hotkeys_applied: None,
            pending_checked: false,
            started_at: Instant::now(),
            accent_applied: None,
            ink: InkCache::default(),
            ink_applied: None,
            sync_seen: None,
            sync_check_at: Instant::now() - Duration::from_secs(60),
            restoring_sync: false,
            sync_echo: Default::default(),
            layout_replaced: false,
            note: None,
            pending_rename: None,
            adopted_rev: u64::MAX,
            broken: Arc::new(Mutex::new(None)),
            broken_ticked: HashSet::new(),
            broken_busy: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            menu_warmed: false,
            vdesk_seen: None,
            desktop_menu_applied: None,
            ta_buf: String::new(),
            ta_last: None,
            layout,
        };
        if app.persist {
            app.bind_unassigned();
            app.switch_setup_or_relayout();
            // Keep the start-with-Windows entry pointing at this copy of the program (after a
            // rename, a move or an update), off a helper thread so the start isn't slowed.
            if app.layout.settings.start_with_windows {
                let _ = std::thread::Builder::new().name("autostart".into()).spawn(|| desktop::set_start_with_windows(true));
            }
        }
        app.apply_icon_hiding();
        Some(app)
    }

    /// Icons still loading (the screenshot waits for them).
    pub fn icons_busy(&self) -> bool {
        self.icons.busy()
    }

    /// Before the program ends (quit, Windows shutting down): save and give the icons back.
    pub fn shutdown(&mut self) {
        #[cfg(windows)]
        crate::shellmenu::stop_server();
        if self.dirty_at.is_some() {
            self.save_now();
        }
        if self.icons_hidden {
            desktop::set_desktop_icons_visible(true);
            self.icons_hidden = false;
        }
    }

    /// Moves a box window to where its saved rectangle says (after the app itself changed it:
    /// monitors, "bring back on screen", a restored layout). Windows the person moves update
    /// the rectangle the other way round, in `fence_window`.
    fn place_box(&mut self, id: u64) {
        if let Some(f) = self.layout.fences.iter().find(|f| f.id == id) {
            let h = if f.expanded { f.rect[3] } else { ROLLED_HEIGHT };
            self.ui.box_cmds.push((id, ViewportCommand::OuterPosition(Pos2::new(f.rect[0], f.rect[1]))));
            self.ui.box_cmds.push((id, ViewportCommand::InnerSize(Vec2::new(f.rect[2], h))));
        }
    }

    fn place_all_boxes(&mut self) {
        let ids: Vec<u64> = self.layout.fences.iter().map(|f| f.id).collect();
        for id in ids {
            self.place_box(id);
        }
    }

    fn mark_dirty(&mut self) {
        // The layout changed: boxes show it right away (saving waits until changes settle).
        self.redraw_all = true;
        if self.dirty_at.is_none() {
            self.dirty_at = Some(Instant::now());
        }
    }

    fn save_now(&mut self) {
        self.dirty_at = None;
        if !self.persist {
            return;
        }
        dedupe_items(&mut self.layout);
        if self.layout.settings.per_setup && !self.current_setup.is_empty() {
            let map = self.layout.fences.iter().map(|f| (f.id, f.rect)).collect();
            self.layout.setup_positions.insert(self.current_setup.clone(), map);
        }
        if let Ok(mut e) = self.extra_paths.lock() {
            *e = clean_paths(&self.layout);
        }
        if let Err(e) = storage::save(&self.layout) {
            storage::log_line(&format!("save failed: {e}"));
            // Still unsaved: try again in a while (not at once: the reason may last).
            self.dirty_at = Some(Instant::now() + SAVE_RETRY);
            #[cfg(windows)]
            crate::runloop::wake_after(SAVE_RETRY + SAVE_DELAY);
        } else if storage::backup_due(self.backup_checked, std::time::SystemTime::now()) {
            // Backups at start only would leave a PC that is never restarted with old ones.
            self.backup_checked = Some(std::time::SystemTime::now());
            storage::backup_now(&self.layout);
            self.backups = storage::list_backups();
        }
        if self.layout.settings.sync_onedrive {
            // (Only a layout that came from OneDrive needs comparing.)
            let share = !self.sync_echo.active() || self.sync_echo.share(storage::sync_fingerprint(&self.layout));
            if share {
                self.sync_seen = storage::write_sync(&self.layout);
            }
        }
    }

    fn apply_icon_hiding(&mut self) {
        if !self.persist {
            return;
        }
        let want_hidden = self.layout.settings.hide_desktop_icons;
        if want_hidden != self.icons_hidden {
            desktop::set_desktop_icons_visible(!want_hidden);
            self.icons_hidden = want_hidden;
            #[cfg(windows)]
            if want_hidden {
                let t = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } as f64 / 1000.0;
                if t < 600.0 {
                    crate::storage::log_line(&format!("startup: desktop icons hidden {t:.1} s after Windows started"));
                }
            }
        }
    }

    /// Where a new box goes: the rectangle just drawn, or next to where the person right-clicked
    /// (box menu / desktop menu), else a free spot near the top-left of the main monitor.
    fn new_fence_rect(&mut self, size: [f32; 2]) -> [f32; 4] {
        match fresh_place(self.ui.new_place.take()) {
            Some(NewPlace::Rect(r)) if r.width() >= 120.0 && r.height() >= 60.0 => [r.min.x, r.min.y, r.width(), r.height()],
            Some(NewPlace::Rect(r)) => self.rect_at(r.min, size),
            Some(NewPlace::At(p)) => self.rect_at(p, size),
            None => {
                let n = self.layout.fences.len() as f32;
                [120.0 + 30.0 * (n % 8.0), 120.0 + 30.0 * (n % 8.0), size[0], size[1]]
            }
        }
    }

    /// A box of `size` with its corner at `p`, kept inside that monitor's work area.
    fn rect_at(&self, p: Pos2, size: [f32; 2]) -> [f32; 4] {
        let work = desktop::work_area_at(p, desktop::system_scale());
        let w = size[0].min(work.width());
        let h = size[1].min(work.height());
        let x = p.x.clamp(work.min.x, (work.max.x - w).max(work.min.x));
        let y = p.y.clamp(work.min.y, (work.max.y - h).max(work.min.y));
        [x, y, w, h]
    }

    /// The folders the desktop reader also watches (folder boxes) changed: tell it, and wake it.
    fn refresh_watched_paths(&mut self) {
        if let Ok(mut e) = self.extra_paths.lock() {
            *e = clean_paths(&self.layout);
        }
        let _ = self.scan_wake.send(());
    }

    fn process_actions(&mut self) {
        let acts = std::mem::take(&mut self.actions);
        for a in acts {
            match a {
                Act::MoveItem { path, to, tab } => {
                    self.layout.move_item(&path, to, tab);
                    self.mark_dirty();
                }
                Act::NewFile { folder, in_box } => self.create_new(folder, in_box),
                Act::NewShortcut { folder, in_box } => self.create_shortcut(folder, in_box),
                Act::DragOut { from, paths, effects } => self.act_drag_out(from, paths, effects),
                Act::DropFiles { paths, to, tab, op, folder } => self.act_drop_files(paths, to, tab, op, folder),
                Act::MoveToNewFence { path } => self.act_move_to_new_box(path),
                Act::NewFence { auto } => self.act_new_box(auto),
                Act::NewWidget(kind) => self.act_new_widget(kind),
                Act::OpenGallery => self.open_gallery(),
                Act::DeleteFence(id) => self.act_delete_box(id),
                Act::GroupWith { keep, join } => self.act_group_with(keep, join),
                Act::Ungroup(id) => self.act_ungroup(id),
                Act::TearOut(id) => self.act_tear_out(id),
                Act::GroupSelect(id) => self.act_group_select(id),
                Act::RestoreDeleted(id) => self.act_restore_deleted(id),
                Act::TasksRemoved(id, tasks) => self.act_tasks_removed(id, tasks),
                Act::ExportLayout => self.act_export_layout(),
                Act::ImportLayout => self.act_import_layout(),
                Act::OpenManager => self.manager_open = true,
                Act::DropItems { from, paths, at } => self.act_drop_items(from, paths, at),
                Act::RenameItem { path, name } => {
                    self.finish_rename(&path, &name);
                    // The keyboard goes back to the desktop (F2, Ctrl+C... work again on the icons).
                    desktop::focus_desktop();
                }
                Act::Opened(p) => {
                    *self.layout.open_counts.entry(p.to_lowercase()).or_insert(0) += 1;
                    self.mark_dirty();
                }
                Act::RestoreBackup(p) => self.act_restore_backup(p),
                Act::ItemMenu { from, path, extended } => self.act_item_menu(from, path, extended),
                Act::PasteHere { into, shortcut } => self.paste_files(Some(into), shortcut),
                Act::Browse { id, to } => self.act_browse(id, to),
                Act::Undo => self.undo_last(),
                Act::Redo => self.redo_last(),
                Act::RecycleFiles(paths) => self.act_recycle(paths),
                Act::OpenWith { program, paths } => self.act_open_with(program, paths),
                Act::PrepareMenu { from, path, extended } => self.act_prepare_menu(from, path, extended),
                Act::NewFolderBox => self.act_new_folder_box(false),
                Act::NewSmartBox => self.act_new_folder_box(true),
                Act::NewGamesBox => self.act_new_games_box(),
                Act::HideGame { from, path } => self.act_hide_game(from, path),
                Act::RefreshWatched => self.refresh_watched_paths(),
                Act::Personalize(id) => {
                    // A window already open (for another box) keeps its page.
                    if self.personalize.is_none() {
                        self.personalize_tab = personalize::PTab::Looks;
                    }
                    self.personalize = Some(id);
                    self.focus_personalize = true;
                }
                Act::SetBoxHotkey(id, n) => self.act_set_box_hotkey(id, n),
                Act::WidgetSettings(id) => {
                    self.personalize = Some(id);
                    self.personalize_tab = personalize::PTab::Widget;
                    self.focus_personalize = true;
                }
                Act::ApplyLookToAll(id) => self.act_apply_look_to_all(id),
                Act::PasteLook(id) => self.act_paste_look(id),
                Act::Quit => {
                    self.save_now();
                    // Ends the run loop cleanly (exit code 0: the supervisor stops too).
                    #[cfg(windows)]
                    crate::runloop::request_quit();
                }
            }
        }
    }
}

impl DeskApp {
    /// One pass of the app (called by the run loop; see runloop.rs).
    pub fn update(&mut self, ctx: &egui::Context) {
        let update_start = Instant::now();
        self.update_inner(ctx);
        UPDATE_US.fetch_add(update_start.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
    }

    fn update_inner(&mut self, ctx: &egui::Context) {
        if debug_flag(0) && ctx.cumulative_pass_nr().is_multiple_of(120) {
            storage::log_line(&format!("repaint causes: {:?}", ctx.repaint_causes()));
        }
        self.check_pause_state(ctx);
        // ---- inputs from background threads and the tray icon
        let changed_files = self.drain_scan_results();
        self.desktop_typing();
        self.apply_desktop_menu_setting();
        self.warm_up_menu_helper();
        self.schedule_update_check();
        self.check_onedrive_sync();
        self.take_picked_layout();
        self.take_look_file();
        self.handle_new_box_requests();
        // The box settings the shortcut, icon size and font lists come from: those lists are only
        // worked out again when this fingerprint changes.
        let cfg_fp = boxes_config_fingerprint(&self.layout, desktop::system_scale());
        let cfg_changed = self.cfg_fp != Some(cfg_fp);
        self.cfg_fp = Some(cfg_fp);
        self.handle_box_shortcuts(cfg_changed);
        self.follow_virtual_desktop();
        self.update_pages();
        self.handle_hide_hotkey();
        self.handle_reveal();
        self.sync_groups();
        self.handle_search_hotkey();
        self.update_icon_sizes(cfg_changed);
        let colour_changed = self.refresh_colours();
        self.refresh_wallpaper_colours();
        self.sync_night_look();
        self.sync_adaptive_text(colour_changed);
        self.refresh_theme(colour_changed);
        self.update_fonts(ctx, cfg_changed);
        self.poll_icons_and_sweep(ctx);
        self.handle_tray_commands();
        self.handle_display_changes(ctx);

        // ---- the boxes (not drawn as real windows while taking a check picture)
        if self.persist {
            self.show_fences(ctx);
        }

        // ---- settings window
        if self.manager_open {
            self.show_manager(ctx);
        } else {
            #[cfg(windows)]
            if let Some(h) = self.hosts.as_mut() {
                h.close_panel(SETTINGS_PANEL);
            }
        }

        // ---- Personalize window
        if self.personalize.is_some() {
            self.show_personalize();
        } else {
            #[cfg(windows)]
            if let Some(h) = self.hosts.as_mut() {
                h.close_panel(PERSONALIZE_PANEL);
            }
        }

        // ---- "Add a widget" gallery
        if self.gallery.is_some() {
            self.show_gallery();
        } else {
            #[cfg(windows)]
            if let Some(h) = self.hosts.as_mut() {
                h.close_panel(GALLERY_PANEL);
            }
        }

        self.handle_shell_menu_results();
        self.drain_background_inboxes();
        let ids_before: HashSet<u64> = self.layout.fences.iter().map(|f| f.id).collect();
        if !self.actions.is_empty() {
            self.redraw_all = true;
        }
        let had_actions = !self.actions.is_empty();
        self.process_actions();
        // (Also once at start: the first desktop read happens before the first pass.)
        if had_actions || changed_files || self.adopted_rev != self.items_rev {
            self.adopted_rev = self.items_rev;
            self.adopt_loose_items();
        }
        if self.pending_rename.is_some() {
            self.rename_new_when_shown();
        }
        let cur_page = self.layout.current_page;
        if !std::mem::take(&mut self.layout_replaced) {
            for f in self.layout.fences.iter_mut().filter(|f| !ids_before.contains(&f.id)) {
                f.page = cur_page;
            }
        }
        // Something shared changed during this pass: draw every box once more, right away.
        if self.redraw_all && self.persist {
            ctx.request_repaint();
        }

        // ---- saving, once changes settle
        self.save_if_settled(ctx);
    }
}

/// `Act::DropFiles` codes for what a drop does: 0 like the desktop, 1 move, 2 copy, 3 shortcut.
#[cfg(windows)]
fn drop_op_code(op: crate::droptarget::DropOp) -> u8 {
    match op {
        crate::droptarget::DropOp::Move => 1,
        crate::droptarget::DropOp::Copy => 2,
        crate::droptarget::DropOp::Link => 3,
    }
}

/// A place in a box files can be dropped on: a folder (or a shortcut to one), or a program.
#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    Folder(String),
    Program(String),
    /// The Recycle Bin: dropped files are deleted (to the Recycle Bin, can be undone).
    RecycleBin,
}

/// What dropping files on this icon does, like on the desktop: into a folder (a folder icon, or
/// a shortcut to a folder such as a NAS share), or open them with a program (a program, or a
/// shortcut to one). None for other icons. A shortcut not read yet counts as none (it is read in
/// the background and the box drawn again).
fn drop_spot(it: &DeskItem) -> Option<Spot> {
    // Of Windows' own desktop icons only the Recycle Bin takes files (This PC, Network... don't).
    if desktop::is_virtual(&it.path) {
        return (it.path == desktop::RECYCLE_BIN).then_some(Spot::RecycleBin);
    }
    if it.is_dir {
        return Some(Spot::Folder(it.path.clone()));
    }
    if it.ext.eq_ignore_ascii_case("exe") {
        return Some(Spot::Program(it.path.clone()));
    }
    #[cfg(windows)]
    if let Some(Some(t)) = crate::fileops::link_target(&it.path, it.modified) {
        if t.is_dir {
            return Some(Spot::Folder(t.path));
        }
        if t.path.to_lowercase().ends_with(".exe") {
            return Some(Spot::Program(t.path));
        }
    }
    None
}

#[cfg(windows)]
fn drop_op_of(code: u8) -> Option<crate::droptarget::DropOp> {
    match code {
        1 => Some(crate::droptarget::DropOp::Move),
        2 => Some(crate::droptarget::DropOp::Copy),
        3 => Some(crate::droptarget::DropOp::Link),
        _ => None,
    }
}

// ---- Menus -----------------------------------------------------------------------------
// Right-click menus open in their own small always-on-top window at the mouse, so they are
// never cut off by a small box. Sub-menus open as pages inside it (with a Back row), Windows
// 11 rounds its corners, and it closes when it loses focus, on Escape, or after a choice.

#[derive(Clone, PartialEq, Debug)]
pub enum MenuTarget {
    Fence(u64),
    Tab(u64, usize),
    Item(u64, String),
    /// After drawing a rectangle: what to create there.
    Create,
}

/// The waiting place for a new box, unless it was decided so long ago that it no longer counts.
fn fresh_place(waiting: Option<(NewPlace, Instant)>) -> Option<NewPlace> {
    waiting.filter(|(_, t)| t.elapsed() < Duration::from_secs(120)).map(|(p, _)| p)
}

/// Where a new box should go (see `DeskApp::new_fence_rect`).
#[derive(Clone, Copy, Debug)]
pub enum NewPlace {
    At(Pos2),
    Rect(Rect),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MenuPage {
    Main,
    View,
    /// "Sort and group".
    Sort,
    New,
    MoveTo,
    GroupWith,
    MoveToTabs(u64),
    Pages,
    Shortcut,
    /// Sound output devices (media boxes).
    Output,
    /// Sound output (false) or input (true) devices, for Computer boxes.
    Devices(bool),
    /// The box's less used entries.
    More,
    /// A new folder or shortcut (under "New").
    Desktop,
}

pub struct OpenMenu {
    target: MenuTarget,
    page: MenuPage,
    /// Where the person clicked, in screen points.
    at: Pos2,
    size: Vec2,
    frames: u32,
    was_focused: bool,
    rounded: bool,
    /// Its contents don't fit on the screen: it scrolls.
    tall: bool,
    /// The page drawn last, to start a new one at its top.
    shown_page: MenuPage,
    /// The keyboard's highlight.
    nav: menus::MenuNav,
}

impl OpenMenu {
    /// The usual first size of a menu (it grows to fit once drawn).
    const START_SIZE: Vec2 = Vec2::new(270.0, 120.0);

    /// A menu for `target` on its main page, opened at `at` (screen points) with a first `size`.
    fn new(target: MenuTarget, at: Pos2, size: Vec2) -> Self {
        OpenMenu { target, page: MenuPage::Main, at, size, frames: 0, was_focused: false, rounded: false, tall: false, shown_page: MenuPage::Main, nav: Default::default() }
    }
}

fn open_menu(ctx: &egui::Context, st: &mut UiState, target: MenuTarget) {
    let local = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos())).unwrap_or_default();
    let origin = ctx.input(|i| i.viewport().inner_rect.map(|r| r.min)).unwrap_or_default();
    st.confirm_delete = None;
    st.menu = Some(OpenMenu::new(target, origin + local.to_vec2(), OpenMenu::START_SIZE));
}

/// The "Group by" choices: value of `Fence.group_by` and its label.
fn group_choices() -> [(u8, &'static str); 5] {
    [
        (fv_layout::GROUP_NONE, t("None")),
        (fv_layout::GROUP_TYPE, t("Item type")),
        (fv_layout::GROUP_DATE, t("Date modified")),
        (fv_layout::GROUP_NAME, t("Name")),
        (fv_layout::GROUP_SIZE, t("Size")),
    ]
}

// ---- Helpers ---------------------------------------------------------------------------

/// What a box being moved or resized can snap to: the other boxes and every monitor's usable
/// area, converted to the caller's unit (`px_per_unit` = 1 for pixels, the display scale for
/// points). None when snapping is off.
fn snap_targets(st: &UiState, own: u64, px_per_unit: f32) -> Option<crate::snap::Snap> {
    if !st.snap_on {
        return None;
    }
    let k = px_per_unit.max(0.1);
    let to = |r: [i32; 4]| crate::snap::R::new(r[0] as f32 / k, r[1] as f32 / k, r[2] as f32 / k, r[3] as f32 / k);
    let boxes = st.hwnds.iter().filter(|(id, _)| **id != own && !st.move_group.contains(*id)).filter_map(|(_, h)| desktop::window_rect_px(*h)).map(to).collect();
    let screens = desktop::work_areas_px().into_iter().map(to).collect();
    let s = desktop::system_scale();
    Some(crate::snap::Snap { boxes, screens, dist: 10.0 * s / k, gap: st.snap_gap.max(0.0) * s / k, grid: st.snap_grid * s / k })
}

impl DeskApp {
    /// The box holding the selected icon (as last drawn), with its icons and row length.
    fn active_box(&self) -> Option<(u64, Vec<String>, usize)> {
        let sel = self.ui.selected.as_ref()?;
        self.ui
            .grid_order
            .iter()
            .find(|(_, (paths, _, _))| paths.iter().any(|p| p.eq_ignore_ascii_case(sel)))
            .map(|(id, (paths, cols, _))| (*id, paths.clone(), *cols))
    }

    fn select_one(&mut self, path: String) {
        let key = path.to_lowercase();
        self.ui.selection.clear();
        self.ui.selection.insert(key.clone());
        self.ui.selected = Some(path);
        self.ui.scroll_to = Some(key);
        self.redraw_all = true;
    }

    /// Arrow keys: move the selection between icons of the same box (left/right one step,
    /// up/down one row).
    fn arrow_key(&mut self, vk: u32) {
        let Some((id, paths, _)) = self.active_box() else { return };
        let Some(sel) = self.ui.selected.clone() else { return };
        let Some(i) = paths.iter().position(|p| p.eq_ignore_ascii_case(&sel)) else { return };
        let j = match vk {
            0x25 => i.checked_sub(1),
            0x27 => Some(i + 1),
            // Up and down use where the items really are (group headings start new rows, so a plain
            // "one row = columns items" step would land off by one at the edges of a group).
            _ => self.ui.grid_order.get(&id).and_then(|(_, _, slots)| fv_layout::vertical_neighbour(slots, i, vk != 0x26)),
        };
        if let Some(j) = j.filter(|j| *j < paths.len()) {
            self.select_one(paths[j].clone());
        }
    }

    /// Ctrl+A: every icon in the box of the selected one.
    fn select_all_in_box(&mut self) {
        let Some((_, paths, _)) = self.active_box() else { return };
        self.ui.selection = paths.iter().map(|p| p.to_lowercase()).collect();
        self.redraw_all = true;
    }

    /// The box shown under the mouse pointer now, if any.
    fn box_under_mouse(&self) -> Option<u64> {
        let c = desktop::cursor_points(desktop::system_scale())?;
        let page = self.layout.current_page;
        self.layout
            .fences
            .iter()
            .filter(|f| !self.boxes_hidden && f.page == page && !self.away.contains(&f.id))
            .find(|f| {
                let h = if f.expanded { f.rect[3] } else { ROLLED_HEIGHT };
                egui::Rect::from_min_size(Pos2::new(f.rect[0], f.rect[1]), Vec2::new(f.rect[2], h)).contains(c)
            })
            .map(|f| f.id)
    }

    /// Ctrl+Tab / Ctrl+Shift+Tab: the box under the mouse shows its next / previous tab; a box
    /// with one tab that is in a group shows the group's next / previous box.
    fn cycle_tab(&mut self, step: i32) {
        let Some(id) = self.box_under_mouse() else { return };
        let n = self.ui.tabs_cache.get(&id).map(|(_, d)| d.tabs.len()).unwrap_or(0) as i32;
        if n > 1 {
            if let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == id) {
                f.sel_tab = (f.sel_tab.min(n as usize - 1) as i32 + step).rem_euclid(n) as usize;
                self.redraw_all = true;
                self.mark_dirty();
            }
        } else if let Some(g) = self.layout.group_index(id).map(|i| &self.layout.groups[i]) {
            let m = g.members.len() as i32;
            let at = g.members.iter().position(|x| *x == g.active).unwrap_or(0) as i32;
            let next = g.members[(at + step).rem_euclid(m) as usize];
            self.act_group_select(next);
        }
    }

    /// Alt+Enter: Windows' Properties window for the selected item.
    fn show_properties(&mut self) {
        #[cfg(windows)]
        if let Some(p) = self.ui.selected.clone().filter(|p| !desktop::is_virtual(p)) {
            crate::fileops::show_properties(&p);
        }
    }

}

impl DeskApp {
    /// Hides every box (a clean desktop) or shows them again, just above the desktop.
    fn set_boxes_hidden(&mut self, hidden: bool) {
        // The windows are shown or hidden by the page/visibility step on this pass.
        self.boxes_hidden = hidden;
        self.redraw_all = true;
    }
}

impl DeskApp {
    /// After monitors changed (and at start): with "remember per monitor setup" on, put every
    /// box back where it was the last time this setup was used; otherwise (or for a new setup)
    /// re-place boxes by monitor role / fixed monitor as before.
    fn switch_setup_or_relayout(&mut self) {
        let key = desktop::setup_key(&self.monitors);
        let per_setup = self.layout.settings.per_setup;
        if per_setup && !self.current_setup.is_empty() && key != self.current_setup {
            // Keep the positions of the setup we are leaving.
            let map = self.layout.fences.iter().map(|f| (f.id, f.rect)).collect();
            self.layout.setup_positions.insert(self.current_setup.clone(), map);
        }
        let saved = if per_setup { self.layout.setup_positions.get(&key).cloned() } else { None };
        let new_setup = key != self.current_setup;
        self.current_setup = key;
        // Monitors changed: boxes shown "for now" go back to their own monitor, or hide again.
        if new_setup && !self.visiting.is_empty() {
            self.visiting.clear();
            self.redraw_all = true;
        }
        // Boxes whose monitor isn't connected are hidden (and keep their place for when it is).
        self.update_away();
        match saved {
            Some(map) => {
                let mut moved = false;
                let away = self.away.clone();
                for f in self.layout.fences.iter_mut().filter(|f| !away.contains(&f.id)) {
                    if let Some(r) = map.get(&f.id) {
                        if f.rect != *r {
                            f.rect = *r;
                            moved = true;
                        }
                    }
                }
                // Boxes made since this setup was last used have no saved place here: place them on
                // their monitor (those whose monitor isn't connected stay hidden).
                if self.layout.fences.iter().any(|f| !map.contains_key(&f.id)) {
                    let keep: HashSet<u64> = map.keys().copied().collect();
                    self.relayout_monitors_except(&keep);
                }
                if moved {
                    self.place_all_boxes();
                    // (Hidden boxes keep their monitor: rebinding them would move them to another one.)
                    self.ui.rebind.extend(self.layout.fences.iter().map(|f| f.id).filter(|id| !self.away.contains(id)));
                    self.mark_dirty();
                }
            }
            None => self.relayout_monitors(),
        }
    }
}

