//! The saved layout: boxes (fences), their tabs and items, and app-wide settings.
//! Field set follows the original's per-box record (see MECHANICS.md).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TitlePos {
    #[default]
    Left,
    Top,
    Bottom,
    /// No title shown: a thin strip at the top still moves the box (and rolls it up).
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TabPos {
    #[default]
    Right,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortKind {
    /// The order the person arranged by hand.
    #[default]
    Manual,
    Name,
    /// Item size (original: STRID_DESK_SORT_SIZE, menu 0x180223170).
    Size,
    Type,
    /// Date modified (STRID_DESK_SORT_TIME).
    Modified,
    /// How often it was opened from a box (STRID_DESK_SORT_OPEN_COUNT).
    OpenCount,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Tab {
    pub name: String,
    /// Full paths of the files/folders/shortcuts shown in this tab.
    #[serde(default)]
    pub items: Vec<String>,
}

/// A widget living in a box instead of icons. `kind` names an entry of the widget registry,
/// `data` is that widget's own saved state (free-form, so new widgets need no format change).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WidgetConfig {
    pub kind: String,
    #[serde(default)]
    pub data: serde_json::Value,
}

/// Where a box was, how big and how it looked, remembered while it is in a group.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Place {
    pub rect: [f32; 4],
    pub monitor_role: usize,
    pub monitor_name: String,
    pub monitor_offset: [f32; 2],
    /// A Fence used only for its look fields, as in `LookPreset`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<Box<Fence>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Fence {
    pub id: u64,
    pub name: String,
    /// Outer rectangle in screen points: x, y, width, height.
    pub rect: [f32; 4],
    /// false = rolled up to its title bar.
    pub expanded: bool,
    pub locked: bool,
    /// Catches every desktop item no other box holds, split into tabs by kind.
    pub auto_sort: bool,
    pub title_pos: TitlePos,
    pub tab_pos: TabPos,
    pub tabs: Vec<Tab>,
    pub sel_tab: usize,
    pub sort: SortKind,
    /// Turns the box's sort round (Z to A, oldest first...). Ignored while the order is manual.
    #[serde(default)]
    pub sort_reverse: bool,
    /// Background colour (RGB) and its opacity 0..255.
    pub color: [u8; 3],
    /// The colour comes from the wallpaper's main colour instead (the opacity stays the box's).
    #[serde(default)]
    pub wallpaper_tint: bool,
    /// The border colour also comes from the wallpaper's main colour (a lighter shade of it).
    #[serde(default)]
    pub wallpaper_border: bool,
    /// The wallpaper's main colour behind this box now (worked out each pass; not saved).
    #[serde(skip)]
    pub wall_rgb: Option<[u8; 3]>,
    pub alpha: u8,
    pub border_color: [u8; 4],
    pub corner: f32,
    pub icon_size: u32,
    pub widget: Option<WidgetConfig>,
    /// Which monitor the box belongs to: its role (0 = main, 1 = second, ...; like the
    /// original's per-box `primary` field), its device name, and its offset from that
    /// monitor's top-left corner. Empty name = not assigned yet.
    /// Frosted glass for this box: how strongly the desktop behind it is blurred (0 = clear),
    /// like the original's per-box effectDegree.
    pub blur: u8,
    /// Real frosted glass (trial): its own blur strength (0..60) and colour intensity (percent,
    /// 0 grey .. 200 rich) of what is behind the box, instead of `blur`.
    #[serde(default)]
    pub frost: bool,
    #[serde(default = "default_frost_blur")]
    pub frost_blur: u8,
    #[serde(default = "default_frost_colour")]
    pub frost_colour: u8,
    /// The frosted glass is on and works here (worked out each pass; not saved).
    #[serde(skip)]
    pub frost_shown: bool,
    pub monitor_role: usize,
    pub monitor_name: String,
    pub monitor_offset: [f32; 2],
    /// Border thickness in points (0 = no border).
    pub border_width: f32,
    /// Colour of the title, tabs and icon captions.
    pub text_color: [u8; 3],
    /// A dark shadow behind captions (easier to read on light glass).
    pub text_shadow: bool,
    /// Font name from `fence_view::FONTS` (empty = Segoe UI, the default).
    pub font: String,
    /// Text sizes in points: the title, and the tabs and icon captions.
    pub title_size: f32,
    pub caption_size: f32,
    /// Show the names under the icons (false = icons only).
    pub show_captions: bool,
    /// Horizontal distance between icons in points (0 = Windows' own desktop spacing).
    pub icon_spacing: f32,
    /// A folder box: shows the live contents of this folder instead of its own tabs.
    pub folder: Option<String>,
    /// A smart box: a live search through a folder and its subfolders; the tab rules (`categories`)
    /// are the searches, one tab each, and only what a rule takes is shown.
    #[serde(default)]
    pub smart: Option<SmartSpec>,
    /// A Games box: it fills itself with the games the stores have installed (see games.rs).
    /// The box's own tabs hold the programs the person added by hand ("Mine").
    #[serde(default)]
    pub games: Option<GamesSpec>,
    /// A folder box showing one of its subfolders now (opened by double-clicking it; Back returns).
    /// Not saved: after a restart the box shows its own folder again.
    #[serde(skip)]
    pub browse: Option<String>,
    /// Folder boxes: a double-clicked folder opens in File Explorer instead of inside the box.
    #[serde(default)]
    pub open_in_explorer: bool,
    /// The page this box is on (0 = the first). Only the current page's boxes are shown.
    pub page: u32,
    /// When the icons don't fit: 0 = scroll up/down, 1 = pages with dots (wheel or dots flip).
    pub overflow: u8,
    /// Keyboard shortcut of this box: 0 = none, 1..9 = Ctrl+Alt+F2..F10 (brings it into view, then
    /// rolls it up or down).
    pub hotkey: u8,
    /// A soft shadow under the box (a click-through window below it, see shadow.rs).
    pub shadow: bool,
    /// Drop shadow size in percent of the standard size (50..250, default 100).
    pub shadow_size: u16,
    /// Drop shadow darkness in percent of the standard (25..200, default 100).
    pub shadow_strength: u16,
    /// Drop shadow colour: 0 black, 1 `shadow_color`, 2 Windows' accent colour, 3 the wallpaper's.
    pub shadow_from: u8,
    pub shadow_color: [u8; 3],
    /// Which way the shadow falls, see `shadow::direction` (0 below, 1 all round).
    pub shadow_dir: u8,
    /// "Raised look": edge lighting and a sheen on the glass.
    #[serde(default)]
    pub raised: bool,
    /// Header: 0 none, 1 tinted band behind the title, 2 thin line under it.
    pub header_style: u8,
    /// Title placement along a top or bottom title: 0 centre, 1 left, 2 right.
    pub title_align: u8,
    /// A symbol before the title: a Segoe Fluent Icons character or a typed emoji (empty = none).
    pub title_icon: String,
    /// A widget box shows the widget's own small icon before its title unless this is set.
    pub no_widget_icon: bool,
    /// Own colour of the title (None = the box's text colour).
    pub title_color: Option<[u8; 3]>,
    /// 0 normal, 1 bold, 2 light.
    pub title_weight: u8,
    /// A small badge with the number of items at the end of the title.
    pub show_count: bool,
    /// The title only shows while the mouse is over the box.
    pub title_on_hover: bool,
    /// While the mouse is over the title: a rounded pill with a thin outline behind it, and a small
    /// arrow at the right that shows the box rolls up (like PecoFence).
    #[serde(default)]
    pub title_hover_pill: bool,
    /// UPPERCASE title with a little letter spacing.
    pub title_caps: bool,
    /// A colour fade over the box (None = off).
    pub gradient: Option<Gradient>,
    /// Faint acrylic noise over the box.
    pub texture: bool,
    /// How strong the grain is, 0..100 (default 10).
    pub texture_strength: u8,
    /// While the mouse is over the box: brighter border and stronger drop shadow.
    pub hover_lift: bool,
    /// Border in Windows' accent colour: 0 off, 1 always, 2 only while hovered.
    pub accent_border: u8,
    /// A soft backing behind each icon caption.
    pub name_backing: bool,
    /// The icon under the mouse is drawn a little larger.
    pub hover_zoom: bool,
    /// Icons slightly dimmed until hovered or selected.
    pub calm_icons: bool,
    /// Icons in one tone until hovered or selected: 0 as they are, 1 grey, 2 `icon_tint_color`,
    /// 3 the wallpaper's colour.
    #[serde(default)]
    pub icon_tint: u8,
    #[serde(default = "default_icon_tint_color")]
    pub icon_tint_color: [u8; 3],
    /// This box's own auto-sort tab rules (None = follow the default list in Settings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<CategoryRule>>,
    /// A folder box split into tabs by kind (using the auto-sort tab rules). Folder boxes only.
    #[serde(default)]
    pub kind_tabs: bool,
    /// The box hides itself while it holds nothing (and shows again when something arrives).
    #[serde(default)]
    pub hide_when_empty: bool,
    /// Show Windows' preview picture (picture, PDF, video, document...) instead of the file's icon
    /// where there is one. Off by default (previews cost a little memory and loading time).
    #[serde(default)]
    pub previews: bool,
    /// How the items are laid out: 0 icons, 1 details (a row per item: name, date modified, size).
    pub view: u8,
    /// Group the items under headings: 0 none, 1 type, 2 date modified, 3 name, 4 size.
    pub group_by: u8,
    /// A picture behind the icons (path to a PNG / JPEG; None = no picture).
    pub bg_image: Option<String>,
    /// How much the picture is darkened, 0..100 (default 40).
    pub bg_dim: u8,
    /// Soften the picture (blur it once when it is loaded).
    pub bg_blur: bool,
    /// A soft glow along the border while the mouse is over the box.
    pub hover_glow: bool,
    /// The border lights up near the mouse pointer while it is over the box.
    pub mouse_light: bool,
    /// Shading from the edge inwards: 0 none, 1 soft light, 2 dark (a sunken "well").
    pub inner_glow: u8,
    /// The light's own colour (None = the border's colour).
    pub inner_glow_color: Option<[u8; 3]>,
    /// How far the light or shadow reaches, 0..100 (default 40).
    pub inner_glow_size: u8,
    /// How strong it is, 0..100 (default 50).
    pub inner_glow_strength: u8,
    /// Old acrylic switch, no longer used: `Layout::fold_acrylic` turns it into the maximum Blur
    /// when a saved layout is loaded. Kept only so old layouts still read.
    pub wall_blur: bool,
    /// Tab look: 0 underline (the original), 1 rounded, 2 pill.
    pub tab_style: u8,
    /// In a box group: dots and a "1/3" counter beside the names (off by default).
    pub group_dots: bool,
    /// Tabs sit in the title row (top title and top tabs), with a menu button at the right.
    pub tabs_in_title: bool,
    /// A small icon before each tab's name.
    pub tab_icons: bool,
    /// Tabs on the right side: 0 sideways text, 1 upright short label, 2 icon only (a coloured
    /// square with the first letter).
    pub side_tabs: u8,
    /// Tabs on top: 0 start at the left, 1 line up at the right end of the strip.
    pub tab_align: u8,
    /// Border line: 0 solid, 1 dashed, 2 dotted, 3 double.
    pub border_style: u8,
    /// Corners drawn square instead of round (bits: 1 top left, 2 top right, 4 bottom right,
    /// 8 bottom left; 0 = all round, the default).
    pub square_corners: u8,
    /// How much darker the box gets between the night times of Settings, 0..100 (0 = off).
    pub night_dim: u8,
    /// Text colour mode: 0 follows Settings > Adaptive text, 1 always light text, 2 always dark text.
    pub text_mode: u8,
    /// How an icon looks while the mouse is over it: 0 soft patch (the original), 1 underline,
    /// 2 outline, 3 none (a selected icon always shows).
    pub item_hover: u8,
    /// Colour of the patch behind selected icons (None = the usual white or black veil).
    pub sel_color: Option<[u8; 3]>,
    /// Most lines of an icon's name (1..3).
    pub caption_lines: u8,
    /// How opaque the icon names are, 20..100 %.
    pub name_alpha: u8,
    /// Acrylic look (Blur at the maximum): -100 darker .. +100 lighter wallpaper behind the tint.
    pub blur_bright: i8,
    /// Acrylic look: how much of the wallpaper's colour is taken out, 0..100 % (0 = none).
    pub blur_gray: u8,
    /// Second colour of the border: the border fades from `border_color` to this one, left to right
    /// and top to bottom (None = one colour; solid border style only).
    pub border_gradient: Option<[u8; 3]>,
    /// Where an icon's name goes: 0 under the icon, 1 to its right.
    pub caption_pos: u8,
    /// Own colour of the icon names (None = the box's text colour).
    pub name_color: Option<[u8; 3]>,
    /// Own border colour while the mouse is over the box (None = the usual one).
    pub border_hover_color: Option<[u8; 4]>,
    /// The box's look from the day, kept while the night look is on (None = not on).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day_look: Option<Box<Fence>>,
    /// The box's own place, size and look from before it joined a group (None = not in one);
    /// they come back when it leaves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_group: Option<Place>,
}

impl Fence {
    /// Remembers the present place, size and look, unless they are remembered already.
    fn remember_place(&mut self) {
        if self.before_group.is_none() {
            self.before_group = Some(Place {
                rect: self.rect,
                monitor_role: self.monitor_role,
                monitor_name: self.monitor_name.clone(),
                monitor_offset: self.monitor_offset,
                look: Some(Box::new(LookPreset::from_fence("", self).look)),
            });
        }
    }

    /// Goes back to the remembered place, size and look. False when none was remembered.
    fn restore_place(&mut self) -> bool {
        let Some(p) = self.before_group.take() else { return false };
        self.rect = p.rect;
        self.monitor_role = p.monitor_role;
        self.monitor_name = p.monitor_name;
        self.monitor_offset = p.monitor_offset;
        if let Some(look) = p.look {
            self.copy_look_from(&look);
        }
        true
    }

    /// The folder a folder box shows now: a subfolder opened in it, or its own folder.
    pub fn shown_folder(&self) -> Option<&String> {
        self.folder.as_ref().map(|f| self.browse.as_ref().unwrap_or(f))
    }

    /// Takes the place, size, page and monitor of `src` (boxes in one group share them).
    pub fn copy_place_from(&mut self, src: &Fence) {
        self.rect = src.rect;
        self.expanded = src.expanded;
        self.page = src.page;
        self.monitor_role = src.monitor_role;
        self.monitor_name = src.monitor_name.clone();
        self.monitor_offset = src.monitor_offset;
    }

    /// Whether this box already has the place, size, page and monitor of `src`.
    pub fn has_place_of(&self, src: &Fence) -> bool {
        self.rect == src.rect
            && self.expanded == src.expanded
            && self.page == src.page
            && self.monitor_role == src.monitor_role
            && self.monitor_name == src.monitor_name
            && self.monitor_offset == src.monitor_offset
    }

    /// True when this box's tabs come from the tab rules: an auto-sort box, or a folder box
    /// split by kind.
    pub fn rule_tabs(&self) -> bool {
        self.auto_sort || self.smart.is_some() || (self.folder.is_some() && self.kind_tabs)
    }

    /// A folder box can't also be a collector: older layouts that had both become "by kind".
    pub fn normalize_kind_tabs(&mut self) {
        if self.folder.is_some() && self.auto_sort {
            self.auto_sort = false;
            self.kind_tabs = true;
        }
    }


    /// The auto-sort rules this box uses: its own list, or `default` (the app setting).
    pub fn rules<'a>(&'a self, default: &'a [CategoryRule]) -> &'a [CategoryRule] {
        self.categories.as_deref().unwrap_or(default)
    }
}

/// Where a smart box searches: this folder and the folders inside it, at most `depth` levels down.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct SmartSpec {
    pub root: String,
    #[serde(default = "default_smart_depth")]
    pub depth: u8,
}

fn default_smart_depth() -> u8 {
    3
}

impl SmartSpec {
    /// Deepest level that can be asked for (the search stays cheap and bounded).
    pub const MAX_DEPTH: u8 = 6;
}

/// What a Games box shows: the stores that are on (keys from `games::Store::key`), the games the
/// person hid, and whether each icon carries a small store label.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct GamesSpec {
    pub stores: Vec<String>,
    /// Item paths (`game:steam:220`) of the games hidden from this box.
    #[serde(default)]
    pub hidden: Vec<String>,
    #[serde(default = "default_true")]
    pub labels: bool,
}

fn default_true() -> bool {
    true
}

impl Default for GamesSpec {
    fn default() -> Self {
        Self { stores: crate::games::STORES.iter().filter(|s| s.on_by_default()).map(|s| s.key().to_string()).collect(), hidden: Vec::new(), labels: true }
    }
}

impl GamesSpec {
    pub fn has_store(&self, store: crate::games::Store) -> bool {
        self.stores.iter().any(|k| k == store.key())
    }

    pub fn set_store(&mut self, store: crate::games::Store, on: bool) {
        self.stores.retain(|k| k != store.key());
        if on {
            self.stores.push(store.key().to_string());
        }
    }
}

/// Radius of each corner (top left, top right, bottom right, bottom left) for a box with corner
/// radius `corner` whose corners in the bitmask `square` are square.
pub fn corner_radii(corner: f32, square: u8) -> [f32; 4] {
    let r = if corner.is_finite() { corner.clamp(0.0, 40.0) } else { 0.0 };
    std::array::from_fn(|i| if square >> i & 1 == 1 { 0.0 } else { r })
}

/// A box's look as text, to compare two looks.
fn look_text(f: &Fence) -> String {
    let mut l = Fence::default();
    l.copy_look_from(f);
    l.title_icon = f.title_icon.clone();
    serde_json::to_string(&l).unwrap_or_default()
}

/// Whether the night look is on `secs` seconds after midnight (it runs from `from` to `to`
/// minutes, over midnight when `from` > `to`; equal times = never).
pub fn night_active(from: u16, to: u16, secs: u32) -> bool {
    let (f, t) = (from as u32 * 60, to as u32 * 60);
    if f == t {
        false
    } else if f < t {
        secs >= f && secs < t
    } else {
        secs >= f || secs < t
    }
}

/// Seconds from `secs` after midnight until the night look next switches on or off (always > 0).
pub fn night_next_switch(from: u16, to: u16, secs: u32) -> u32 {
    const DAY: u32 = 86_400;
    let until = |b: u32| {
        let d = (b % DAY + DAY - secs % DAY) % DAY;
        if d == 0 {
            DAY
        } else {
            d
        }
    };
    until(from as u32 * 60).min(until(to as u32 * 60))
}

/// Moves the element at `from` so it ends up at index `to` (both indices of the list as it is now
/// before the move; `to` is clamped). Returns false when nothing moved.
pub fn move_item<T>(v: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= v.len() {
        return false;
    }
    let to = to.min(v.len() - 1);
    if from == to {
        return false;
    }
    let x = v.remove(from);
    v.insert(to, x);
    true
}

/// A fade from clear (at the top / left) to `color2` with opacity `alpha2` (at the bottom / right).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Gradient {
    pub color2: [u8; 3],
    pub alpha2: u8,
    /// 0 vertical, 1 horizontal, 2 diagonal.
    pub angle: u8,
    /// The fade takes the wallpaper's main colour behind the box instead of `color2`.
    pub wallpaper: bool,
}

impl Default for Gradient {
    fn default() -> Self {
        Self { color2: [60, 90, 160], alpha2: 90, angle: 0, wallpaper: false }
    }
}

impl Default for Fence {
    fn default() -> Self {
        Self {
            id: 0,
            name: "New box".into(),
            rect: [80.0, 80.0, 520.0, 300.0],
            expanded: true,
            locked: false,
            auto_sort: false,
            title_pos: TitlePos::Left,
            tab_pos: TabPos::Right,
            tabs: vec![Tab { name: "Main".into(), items: vec![] }],
            sel_tab: 0,
            sort: SortKind::Manual,
            sort_reverse: false,
            color: [0, 0, 0],
            wallpaper_tint: false,
            wallpaper_border: false,
            wall_rgb: None,
            // App-wide defaults read by the original: box_color 0xFF000000 (0x1801e4470),
            // box_alpha 50 of 255 (0x1801e43f0), show_border on (0x1801e44f0).
            alpha: 50,
            border_color: [255, 255, 255, 40],
            // roundCorner is 0 unless Windows reports a major version above 10 (0x1801e40f0 /
            // 0x1802aea40); we use Windows 11's own 8 px so boxes match the system look.
            corner: 8.0,
            icon_size: 48,
            widget: None,
            blur: 16,
            frost: false,
            frost_blur: default_frost_blur(),
            frost_colour: default_frost_colour(),
            frost_shown: false,
            monitor_role: 0,
            monitor_name: String::new(),
            monitor_offset: [0.0, 0.0],
            border_width: 1.0,
            text_color: [255, 255, 255],
            text_shadow: true,
            font: String::new(),
            title_size: 13.0,
            caption_size: 12.0,
            show_captions: true,
            icon_spacing: 0.0,
            folder: None,
            smart: None,
            games: None,
            browse: None,
            open_in_explorer: false,
            page: 0,
            overflow: 0,
            hotkey: 0,
            shadow: false,
            shadow_size: 100,
            shadow_strength: 100,
            shadow_from: 0,
            shadow_color: [90, 170, 255],
            shadow_dir: 0,
            raised: false,
            header_style: 0,
            title_align: 0,
            title_icon: String::new(),
            no_widget_icon: false,
            title_color: None,
            title_weight: 0,
            show_count: false,
            title_on_hover: false,
            title_hover_pill: false,
            title_caps: false,
            gradient: None,
            texture: false,
            texture_strength: 10,
            hover_lift: false,
            accent_border: 0,
            name_backing: false,
            hover_zoom: false,
            calm_icons: false,
            icon_tint: 0,
            icon_tint_color: default_icon_tint_color(),
            categories: None,
            kind_tabs: false,
            hide_when_empty: false,
            previews: false,
            view: 0,
            group_by: 0,
            bg_image: None,
            bg_dim: 40,
            bg_blur: true,
            hover_glow: false,
            mouse_light: false,
            inner_glow: 0,
            inner_glow_color: None,
            inner_glow_size: 50,
            inner_glow_strength: 40,
            wall_blur: false,
            tab_style: 0,
            group_dots: false,
            tabs_in_title: false,
            tab_icons: false,
            side_tabs: 0,
            tab_align: 0,
            border_style: 0,
            square_corners: 0,
            night_dim: 0,
            text_mode: 0,
            item_hover: 0,
            sel_color: None,
            caption_lines: 2,
            name_alpha: 100,
            blur_bright: 0,
            blur_gray: 0,
            border_gradient: None,
            caption_pos: 0,
            name_color: None,
            border_hover_color: None,
            day_look: None,
            before_group: None,
        }
    }
}

/// The Blur slider's top value: there the box shows the program's own steady blurred wallpaper
/// (the old "acrylic" look) instead of Windows' live backdrop blur.
pub const MAX_BLUR: u8 = 40;

/// The strongest blur of the real frosted glass (trial).
pub const MAX_FROST_BLUR: u8 = 60;

fn default_frost_blur() -> u8 {
    20
}

fn default_frost_colour() -> u8 {
    125
}

fn default_icon_tint_color() -> [u8; 3] {
    [140, 200, 255]
}

impl Fence {
    /// The drop shadow's colour now; `accent` is Windows' accent colour, `wall` the wallpaper's
    /// (black while that is not known yet).
    pub fn shadow_rgb(&self, accent: [u8; 3], wall: Option<[u8; 3]>) -> [u8; 3] {
        match self.shadow_from {
            1 => self.shadow_color,
            2 => accent,
            3 => wall.unwrap_or([0; 3]),
            _ => [0; 3],
        }
    }

    /// True when something about the box takes its colour from the wallpaper (box, border, shadow, colour fade or icons).
    pub fn uses_wallpaper_colour(&self) -> bool {
        self.wallpaper_tint || self.wallpaper_border || (self.shadow && self.shadow_from == 3) || self.icon_tint == 3 || self.gradient.as_ref().is_some_and(|g| g.wallpaper)
    }

    /// True when the box shows the program's blurred wallpaper (Blur at its maximum).
    pub fn uses_wall_blur(&self) -> bool {
        self.blur >= MAX_BLUR && !self.frost_shown
    }

    /// The real frosted glass to show: [blur amount, saturation 0..2], None = the usual glass.
    pub fn frost_amounts(&self) -> Option<[f32; 2]> {
        self.frost_shown.then(|| [self.frost_blur.min(MAX_FROST_BLUR) as f32, self.frost_colour.min(200) as f32 / 100.0])
    }

    /// Takes over another box's whole look (colours, glass, border, text, icon size and
    /// spacing, title and tab placement) — for "Apply this look to all boxes".
    pub fn copy_look_from(&mut self, o: &Fence) {
        self.color = o.color;
        self.wallpaper_tint = o.wallpaper_tint;
        self.wallpaper_border = o.wallpaper_border;
        self.alpha = o.alpha;
        self.border_color = o.border_color;
        self.border_width = o.border_width;
        self.corner = o.corner;
        self.blur = o.blur;
        self.frost = o.frost;
        self.frost_blur = o.frost_blur;
        self.frost_colour = o.frost_colour;
        self.text_color = o.text_color;
        self.text_shadow = o.text_shadow;
        self.font = o.font.clone();
        self.title_size = o.title_size;
        self.caption_size = o.caption_size;
        self.show_captions = o.show_captions;
        self.icon_size = o.icon_size;
        self.icon_spacing = o.icon_spacing;
        self.title_pos = o.title_pos;
        self.tab_pos = o.tab_pos;
        self.overflow = o.overflow;
        self.shadow = o.shadow;
        self.shadow_size = o.shadow_size;
        self.shadow_strength = o.shadow_strength;
        self.shadow_from = o.shadow_from;
        self.shadow_color = o.shadow_color;
        self.shadow_dir = o.shadow_dir;
        self.raised = o.raised;
        self.header_style = o.header_style;
        self.title_align = o.title_align;
        self.title_icon = o.title_icon.clone();
        self.title_color = o.title_color;
        self.title_weight = o.title_weight;
        self.show_count = o.show_count;
        self.title_on_hover = o.title_on_hover;
        self.title_hover_pill = o.title_hover_pill;
        self.title_caps = o.title_caps;
        self.gradient = o.gradient.clone();
        self.texture = o.texture;
        self.texture_strength = o.texture_strength;
        self.hover_lift = o.hover_lift;
        self.accent_border = o.accent_border;
        self.name_backing = o.name_backing;
        self.hover_zoom = o.hover_zoom;
        self.calm_icons = o.calm_icons;
        self.icon_tint = o.icon_tint;
        self.icon_tint_color = o.icon_tint_color;
        self.bg_image = o.bg_image.clone();
        self.bg_dim = o.bg_dim;
        self.bg_blur = o.bg_blur;
        self.hover_glow = o.hover_glow;
        self.mouse_light = o.mouse_light;
        self.inner_glow = o.inner_glow;
        self.inner_glow_color = o.inner_glow_color;
        self.inner_glow_size = o.inner_glow_size;
        self.inner_glow_strength = o.inner_glow_strength;
        self.wall_blur = o.wall_blur;
        self.tab_style = o.tab_style;
        self.group_dots = o.group_dots;
        self.tabs_in_title = o.tabs_in_title;
        self.tab_icons = o.tab_icons;
        self.side_tabs = o.side_tabs;
        self.tab_align = o.tab_align;
        self.border_style = o.border_style;
        self.square_corners = o.square_corners;
        self.night_dim = o.night_dim;
        self.text_mode = o.text_mode;
        self.item_hover = o.item_hover;
        self.sel_color = o.sel_color;
        self.caption_lines = o.caption_lines;
        self.name_alpha = o.name_alpha;
        self.blur_bright = o.blur_bright;
        self.blur_gray = o.blur_gray;
        self.border_gradient = o.border_gradient;
        self.caption_pos = o.caption_pos;
        self.name_color = o.name_color;
        self.border_hover_color = o.border_hover_color;
    }

    /// `copy_look_from`, but optionally keeping this box's own title symbol and / or its title
    /// placement (position, alignment along the top or bottom, hidden, only on hover) — the
    /// "When applying a look, keep" options.
    pub fn copy_look_keeping(&mut self, o: &Fence, keep_icon: bool, keep_title_pos: bool) {
        let icon = self.title_icon.clone();
        let (pos, align, hover) = (self.title_pos, self.title_align, self.title_on_hover);
        self.copy_look_from(o);
        if keep_icon {
            self.title_icon = icon;
        }
        if keep_title_pos {
            self.title_pos = pos;
            self.title_align = align;
            self.title_on_hover = hover;
        }
    }

    /// The radius of each corner in points (top left, top right, bottom right, bottom left): the
    /// box's corner radius, or 0 for the corners made square. Everything that rounds the box
    /// (glass, painting, shadow, picture, raised look) must use this.
    pub fn corner_radii(&self) -> [f32; 4] {
        corner_radii(self.corner, self.square_corners)
    }

    pub fn remove_item(&mut self, path: &str) {
        for t in &mut self.tabs {
            t.items.retain(|p| !p.eq_ignore_ascii_case(path));
        }
    }
}

/// A key combination: modifier bits as in `shortcuts` and a Windows virtual-key code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyCombo {
    pub mods: u32,
    pub vk: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Frosted glass: how strongly the desktop behind the boxes is blurred (0 = clear glass;
    /// like the original's blur effect, `effectDegree`).
    pub blur: u8,
    /// How boxes follow monitors when displays change.
    pub monitor_mode: MonitorMode,
    /// Rules that name the auto-sort box's tabs: a name and the file extensions it takes
    /// (like the original's user categories: STRID_DESK_CATEGORY_TMP_NAME / _EXT, 0x1801ecbc0).
    pub categories: Vec<CategoryRule>,
    /// Hide Windows' own desktop icons while boxes show them (restored on exit or crash).
    pub hide_desktop_icons: bool,
    /// Pause (no redraws, shortcuts given back) while a full-screen app or game is running.
    pub pause_fullscreen: bool,
    /// Rolled-up boxes open while the mouse is over them.
    pub expand_on_hover: bool,
    /// How they then open: 0 at once, 1 after a short pause, 2 only on a click on the title.
    pub hover_opens: u8,
    /// Boxes slide open and rolled up instead of jumping (off too when Windows' animations are).
    pub animate_boxes: bool,
    pub start_with_windows: bool,
    /// Lower this program's CPU priority so it never competes with other apps.
    pub low_priority: bool,
    /// How often the desktop folder is re-read, in seconds.
    pub rescan_secs: u64,
    /// Moving or resizing a box snaps its edges to other boxes and the screen edges (hold Alt
    /// to place it freely).
    pub snap: bool,
    /// Space left between snapped boxes and inside the screen edges, in points.
    pub snap_gap: f32,
    /// Also snap to an invisible grid (when no box or screen edge is close), and its size in
    /// points.
    pub snap_grid: bool,
    pub grid_size: f32,
    /// Quick-search shortcut: index into `runloop::SEARCH_HOTKEYS` (0 = off).
    pub search_hotkey: usize,
    /// Typing on the desktop (while it has the focus and Windows' icons are hidden):
    /// 0 = nothing, 1 = jump to the icon whose name starts with what was typed, 2 = quick search.
    pub desktop_typing: u8,
    /// Hide/show-all-boxes shortcut: index into `runloop::SEARCH_HOTKEYS` (0 = off; 5 = Ctrl+Alt+D).
    pub hide_hotkey: usize,
    /// Quick Reveal shortcut (boxes above the windows for a moment): index into `runloop::SEARCH_HOTKEYS`, 0 = off.
    pub reveal_hotkey: usize,
    /// Shortcuts the person pressed themselves; they win over the three indexes above, which stay
    /// valid for an older version of the program.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_keys: Option<KeyCombo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_keys: Option<KeyCombo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reveal_keys: Option<KeyCombo>,
    /// Remember box positions separately for each monitor setup (laptop alone, docked, …).
    pub per_setup: bool,
    /// With no auto-sort box, desktop items in no box (new downloads, installer shortcuts...)
    /// go to this box, so they are never hidden. None (or a box that is gone) = the first box made.
    pub default_box: Option<u64>,
    /// Shortcuts never show ".lnk" / ".url", even when File Explorer shows other extensions
    /// (Windows' own behaviour).
    pub hide_shortcut_ext: bool,
    /// Keep the icon pictures on disk so they show at once after a restart (`icons.rs`).
    pub icon_cache: bool,
    /// "DesktopShepherd ▸" in the desktop's right-click menu (new box / widget there).
    pub desktop_menu: bool,
    /// Quick search also lists Start menu programs.
    pub search_apps: bool,
    /// Quick search also lists Windows settings pages (Display, Bluetooth...).
    pub search_settings: bool,
    /// Boxes fade while the mouse is away from them.
    pub fade_idle: bool,
    /// How visible a faded box stays (percent) and after how many seconds away it fades.
    pub fade_opacity: u8,
    pub fade_delay: u32,
    /// Each Windows virtual desktop shows its own page of boxes (desktop 1 = page 1…).
    pub link_vdesks: bool,
    /// Language: 0 = automatic (Windows), 1 = English, 2 = Spanish, 3 = Catalan.
    pub language: u8,
    /// Look for new versions on GitHub (at start and once a day).
    pub check_updates: bool,
    /// The person was asked once whether to look for new versions (nothing is checked before).
    pub updates_asked: bool,
    /// A version the person chose to skip ("Later" on the update note).
    pub skipped_version: String,
    /// Highlights use Windows' accent colour.
    pub follow_accent: bool,
    /// Dark text in boxes that sit on a bright wallpaper.
    pub auto_ink: bool,
    /// Menus and settings windows: 0 = like Windows, 1 = dark, 2 = light.
    pub theme: u8,
    /// Keep the layout in OneDrive, shared by this user's PCs.
    pub sync_onedrive: bool,
    /// The night look (a box's "Darker in the evening") runs from `night_from` to `night_to`,
    /// in minutes after midnight.
    pub night_from: u16,
    pub night_to: u16,
    /// Applying a look (a preset, a built-in look, or "Apply this look to all boxes") keeps
    /// each box's own title symbol.
    pub look_keep_title_icon: bool,
    /// ... and keeps where its title is (top / side / hidden) and "title only on hover".
    pub look_keep_title_pos: bool,
    /// The look every new box starts with (Personalize > "Use for new boxes"); None = the
    /// program's own look. A Fence used only for its look fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_look: Option<Box<Fence>>,
    /// Name of a built-in or saved look every box wears between the night times (None = only the
    /// darkening each box asks for). The day looks come back in the morning (`Fence.day_look`).
    pub night_look: Option<String>,
    /// Name of the saved or built-in look `default_look` came from, to mark it in the list.
    pub default_look_name: Option<String>,
}

impl Settings {
    /// For a layout about to replace the one in use. Whether this PC syncs through OneDrive is only
    /// ever changed by its switch: no backup, snapshot or imported file turns it on. A copy that
    /// came from another PC (`from_sync`) also leaves the other choices that belong to this PC.
    pub fn keep_this_pcs_choices(&mut self, mine: &Settings, from_sync: bool) {
        self.sync_onedrive = mine.sync_onedrive;
        if from_sync {
            self.start_with_windows = mine.start_with_windows;
            self.low_priority = mine.low_priority;
            self.desktop_menu = mine.desktop_menu;
            self.check_updates = mine.check_updates;
            self.updates_asked = mine.updates_asked;
            self.skipped_version = mine.skipped_version.clone();
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            blur: 16,
            monitor_mode: MonitorMode::Role,
            categories: default_categories(),
            // The boxes replace the desktop icons while DesktopShepherd runs (original: organize_hide).
            hide_desktop_icons: true,
            pause_fullscreen: true,
            expand_on_hover: true,
            hover_opens: 0,
            animate_boxes: true,
            start_with_windows: false,
            low_priority: true,
            rescan_secs: 4,
            snap: true,
            snap_gap: 8.0,
            snap_grid: false,
            grid_size: 20.0,
            search_hotkey: 1,
            desktop_typing: 1,
            hide_hotkey: 5,
            reveal_hotkey: 0,
            search_keys: None,
            hide_keys: None,
            reveal_keys: None,
            per_setup: false,
            default_box: None,
            hide_shortcut_ext: true,
            icon_cache: true,
            desktop_menu: true,
            search_apps: true,
            search_settings: true,
            fade_idle: false,
            fade_opacity: 30,
            fade_delay: 3,
            link_vdesks: false,
            language: 0,
            check_updates: false,
            updates_asked: false,
            skipped_version: String::new(),
            follow_accent: true,
            auto_ink: true,
            theme: 0,
            sync_onedrive: false,
            night_from: 20 * 60,
            night_to: 7 * 60,
            look_keep_title_icon: false,
            look_keep_title_pos: false,
            default_look: None,
            night_look: None,
            default_look_name: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Layout {
    /// The night look the boxes wear right now (not saved), to notice a change of the chosen one.
    #[serde(skip)]
    pub night_applied: Option<String>,
    pub version: u32,
    pub next_id: u64,
    pub settings: Settings,
    pub fences: Vec<Fence>,
    /// Times each item was opened from a box (lower-case path), for 'Sort by times opened'.
    pub open_counts: std::collections::HashMap<String, u32>,
    /// Box positions remembered per monitor setup (see `desktop::setup_key`): setup ->
    /// box id -> rectangle. Used when Settings.per_setup is on.
    pub setup_positions: std::collections::HashMap<String, std::collections::HashMap<u64, [f32; 4]>>,
    /// The page of boxes shown (0 = the first).
    pub current_page: u32,
    /// The person's own saved looks (Personalize > Presets). Built-in ones live in code.
    pub look_presets: Vec<LookPreset>,
    /// Boxes merged into one place: only the active one shows, a strip of names switches
    /// (Box menu > Group with...). Older layouts have none.
    pub groups: Vec<BoxGroup>,
}

/// Two or more boxes that share one place on the desktop. They keep their own icons, look and
/// widgets; the group only decides which one is shown. All members always have the active
/// member's place, size, page and monitor (`Layout::sync_group_places`).
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct BoxGroup {
    pub id: u64,
    /// Box ids, in the order the strip shows them.
    pub members: Vec<u64>,
    /// The member shown now.
    pub active: u64,
}

/// A saved box look. `look` is a Fence used only for its look fields (no items, no widget).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LookPreset {
    pub name: String,
    pub look: Fence,
}

/// Most looks the person can save.
pub const MAX_LOOK_PRESETS: usize = 30;

impl LookPreset {
    /// A preset holding the look of `f` (everything else cleared).
    pub fn from_fence(name: &str, f: &Fence) -> LookPreset {
        let mut look = f.clone();
        look.name = String::new();
        look.tabs = Vec::new();
        look.widget = None;
        look.folder = None;
        look.sel_tab = 0;
        LookPreset { name: name.to_string(), look }
    }
}

/// The looks that come with the program (not saved in the layout, can't be deleted).
pub const BUILTIN_LOOK_NAMES: [&str; 26] = [
    "Glass",
    "Solid dark",
    "Minimal",
    "Light frost",
    "Accent",
    "Paper",
    "Neon outline",
    "Soft shadow",
    "Wallpaper colours",
    "Blueprint",
    "Glow edge",
    "Dark card",
    "Acrylic",
    "Bright edge",
    "Frosted",
    "Neon edge",
    "Soft well",
    "Kraft paper",
    "Midnight",
    "Rose gold",
    "Aurora",
    "Ember",
    "Graphite",
    "Pearl",
    "Lavender",
    "Sea glass",
];

/// The built-in looks offered on the Looks pages, by group and in the order shown. The names in
/// `BUILTIN_LOOK_NAMES` that are in no group are no longer offered (too much like another one), but
/// they stay defined: a layout may still use one as its evening look, by name.
pub const LOOK_GROUPS: [(&str, &[&str]); 4] = [
    ("Glass", &["Glass", "Minimal", "Acrylic", "Wallpaper colours", "Bright edge", "Frosted"]),
    ("Dark", &["Graphite", "Midnight", "Rose gold", "Soft well"]),
    ("Light", &["Pearl", "Light frost", "Lavender", "Kraft paper"]),
    ("Colourful", &["Aurora", "Sea glass", "Ember", "Neon edge", "Neon outline", "Blueprint"]),
];

/// The built-in looks of a group (0 = all of them, 1.. = `LOOK_GROUPS`), as places in
/// `builtin_look_presets`.
pub fn looks_in_group(group: usize) -> Vec<usize> {
    LOOK_GROUPS
        .iter()
        .enumerate()
        .filter(|(g, _)| group == 0 || group == g + 1)
        .flat_map(|(_, (_, names))| names.iter())
        .filter_map(|n| BUILTIN_LOOK_NAMES.iter().position(|b| b == n))
        .collect()
}

pub fn builtin_look_presets() -> Vec<LookPreset> {
    let base = Fence::default();
    let glass = base.clone();
    let solid_dark = Fence {
        color: [24, 26, 32],
        alpha: 235,
        blur: 0,
        border_color: [255, 255, 255, 30],
        border_width: 1.0,
        ..base.clone()
    };
    let minimal = Fence {
        alpha: 20,
        blur: 8,
        border_width: 0.0,
        title_on_hover: true,
        header_style: 0,
        name_backing: true,
        ..base.clone()
    };
    let light_frost = Fence {
        color: [236, 241, 248],
        alpha: 150,
        blur: 24,
        border_color: [255, 255, 255, 120],
        text_color: [24, 28, 36],
        text_shadow: false,
        ..base.clone()
    };
    let accent = Fence {
        accent_border: 1,
        border_width: 1.5,
        header_style: 2,
        title_weight: 1,
        raised: true,
        ..base.clone()
    };
    // Light paper card with dark text and a raised edge.
    let paper = Fence {
        color: [246, 242, 232],
        alpha: 235,
        blur: 0,
        border_color: [120, 110, 90, 90],
        text_color: [32, 30, 26],
        text_shadow: false,
        raised: true,
        header_style: 2,
        ..base.clone()
    };
    // Dark and quiet, with a thin bright accent edge.
    let neon = Fence {
        color: [10, 12, 20],
        alpha: 215,
        blur: 0,
        border_color: [0, 229, 255, 255],
        border_width: 1.0,
        title_weight: 1,
        title_caps: true,
        ..base.clone()
    };
    let soft_shadow = Fence { alpha: 90, shadow: true, shadow_size: 200, shadow_strength: 120, hover_lift: true, ..base.clone() };
    let wallpaper = Fence { wallpaper_tint: true, wallpaper_border: true, alpha: 110, blur: 20, ..base.clone() };
    // Dark blue with a dashed light-blue outline and square corners, like a drawing.
    let blueprint = Fence {
        color: [14, 40, 92],
        alpha: 200,
        blur: 0,
        border_color: [150, 200, 255, 220],
        border_width: 1.5,
        border_style: 1,
        corner: 0.0,
        ..base.clone()
    };
    // Clear glass whose edge lights up while the mouse is over it.
    let glow_edge = Fence { hover_glow: true, accent_border: 2, alpha: 70, ..base.clone() };
    // Near-black navy card with a faint blue glow at the top, a thin bluish edge, pill tabs and
    // group dots with a counter.
    let dark_card = Fence {
        color: [8, 10, 16],
        alpha: 240,
        blur: 0,
        corner: 16.0,
        border_color: [90, 130, 200, 70],
        border_width: 1.0,
        gradient: Some(Gradient { color2: [26, 48, 96], alpha2: 240, angle: 0, wallpaper: false }),
        tab_style: 2,
        group_dots: true,
        header_style: 2,
        title_weight: 1,
        show_count: true,
        view: 0,
        ..base.clone()
    };
    // Like Windows acrylic: the desktop behind blurred as much as Windows' backdrop allows, a dark
    // smoky tint over it (light enough to let the blurred colours show). The grain is off by
    // default: on a smooth blur it reads as speckle; the "Grain texture" switch adds it.
    let acrylic = Fence {
        color: [22, 24, 32],
        alpha: 130,
        blur: MAX_BLUR,
        corner: 8.0,
        border_color: [255, 255, 255, 40],
        border_width: 1.0,
        texture: false,
        ..base.clone()
    };
    // Frosted pale glass with a lit, translucent rim (brightest at the top left) and dark text.
    let bright_edge = Fence {
        color: [226, 244, 250],
        alpha: 24,
        blur: 30,
        corner: 16.0,
        border_color: [255, 255, 255, 255],
        border_width: 1.0,
        border_style: 4,
        ..base.clone()
    };
    // The next four fix their text colour: their tints are chosen so it reads on any wallpaper.
    // Misted slate glass: strong live blur, fine grain and a soft light round the inner edge.
    let frosted = Fence {
        color: [62, 76, 94],
        alpha: 190,
        blur: 36,
        corner: 14.0,
        border_color: [255, 255, 255, 60],
        texture: true,
        texture_strength: 18,
        inner_glow: 1,
        inner_glow_color: Some([225, 238, 255]),
        inner_glow_size: 45,
        inner_glow_strength: 40,
        text_mode: 1,
        ..base.clone()
    };
    // Near-black violet with a thin pink-to-cyan border that glows inwards in its own colours, a soft
    // pink halo all round and a light under the mouse.
    let neon_edge = Fence {
        color: [14, 10, 28],
        alpha: 230,
        blur: 10,
        corner: 14.0,
        border_color: [255, 60, 200, 255],
        border_gradient: Some([0, 220, 255]),
        border_width: 1.5,
        inner_glow: 1,
        inner_glow_size: 60,
        inner_glow_strength: 70,
        shadow: true,
        shadow_from: 1,
        shadow_color: [255, 60, 200],
        shadow_dir: 1,
        shadow_size: 150,
        shadow_strength: 120,
        mouse_light: true,
        title_weight: 1,
        text_mode: 1,
        ..base.clone()
    };
    // A very round, sunken box with calm grey icons.
    let soft_well = Fence {
        color: [40, 45, 55],
        alpha: 205,
        blur: 18,
        corner: 22.0,
        border_color: [255, 255, 255, 22],
        inner_glow: 2,
        inner_glow_size: 70,
        inner_glow_strength: 80,
        icon_tint: 1,
        tab_style: 2,
        text_mode: 1,
        ..base.clone()
    };
    // Brown wrapping paper with a strong grain, darker towards one corner, and dark ink.
    let kraft_paper = Fence {
        color: [212, 186, 146],
        alpha: 240,
        blur: 0,
        corner: 4.0,
        border_color: [100, 72, 40, 150],
        texture: true,
        texture_strength: 45,
        gradient: Some(Gradient { color2: [150, 116, 76], alpha2: 90, angle: 2, wallpaper: false }),
        inner_glow: 2,
        inner_glow_size: 50,
        inner_glow_strength: 30,
        shadow: true,
        shadow_size: 130,
        header_style: 2,
        text_color: [44, 30, 18],
        text_shadow: false,
        text_mode: 2,
        ..base.clone()
    };
    // Eight quiet looks made with the inner light, two-colour borders, soft coloured shadows and the
    // light that follows the mouse. Like the four above, each fixes its text colour.
    // Deep navy with a hairline that runs from silver to blue.
    let midnight = Fence {
        color: [12, 20, 40],
        alpha: 225,
        blur: 20,
        corner: 14.0,
        border_color: [190, 208, 240, 150],
        border_gradient: Some([60, 96, 170]),
        border_width: 1.0,
        gradient: Some(Gradient { color2: [28, 44, 84], alpha2: 110, angle: 0, wallpaper: false }),
        inner_glow: 1,
        inner_glow_color: Some([120, 160, 235]),
        inner_glow_size: 60,
        inner_glow_strength: 22,
        shadow: true,
        shadow_size: 170,
        shadow_strength: 110,
        mouse_light: true,
        text_mode: 1,
        ..base.clone()
    };
    // Dark plum with a thin rose-gold line and a breath of warm light.
    let rose_gold = Fence {
        color: [38, 28, 34],
        alpha: 230,
        blur: 16,
        corner: 16.0,
        border_color: [240, 198, 178, 210],
        border_gradient: Some([170, 112, 104]),
        border_width: 1.0,
        inner_glow: 1,
        inner_glow_color: Some([232, 176, 160]),
        inner_glow_size: 55,
        inner_glow_strength: 20,
        shadow: true,
        shadow_size: 160,
        shadow_strength: 100,
        header_style: 2,
        mouse_light: true,
        text_color: [246, 232, 226],
        text_mode: 1,
        ..base.clone()
    };
    // Dark teal fading to violet; the border and the light inside follow the same colours.
    let aurora = Fence {
        color: [10, 38, 44],
        alpha: 225,
        blur: 20,
        corner: 18.0,
        border_color: [94, 234, 200, 190],
        border_gradient: Some([150, 110, 240]),
        border_width: 1.0,
        gradient: Some(Gradient { color2: [44, 28, 84], alpha2: 215, angle: 2, wallpaper: false }),
        inner_glow: 1,
        inner_glow_size: 80,
        inner_glow_strength: 32,
        shadow: true,
        shadow_size: 170,
        shadow_strength: 100,
        text_mode: 1,
        ..base.clone()
    };
    // Warm near-black with the glow of embers rising from below.
    let ember = Fence {
        color: [26, 18, 16],
        alpha: 235,
        blur: 10,
        corner: 12.0,
        border_color: [255, 196, 120, 130],
        border_gradient: Some([226, 84, 40]),
        border_width: 1.0,
        gradient: Some(Gradient { color2: [74, 32, 20], alpha2: 95, angle: 0, wallpaper: false }),
        inner_glow: 1,
        inner_glow_size: 55,
        inner_glow_strength: 25,
        shadow: true,
        shadow_size: 150,
        shadow_strength: 100,
        mouse_light: true,
        text_color: [250, 236, 224],
        text_mode: 1,
        ..base.clone()
    };
    // Neutral dark grey with a very fine grain; grey icons that take their colours under the mouse.
    let graphite = Fence {
        color: [34, 35, 38],
        alpha: 235,
        blur: 12,
        corner: 10.0,
        border_color: [255, 255, 255, 38],
        border_width: 1.0,
        texture: true,
        texture_strength: 14,
        inner_glow: 1,
        inner_glow_color: Some([255, 255, 255]),
        inner_glow_size: 45,
        inner_glow_strength: 10,
        shadow: true,
        shadow_size: 170,
        shadow_strength: 120,
        calm_icons: true,
        tab_style: 2,
        text_mode: 1,
        ..base.clone()
    };
    // Warm white with a hairline and a soft shadow, dark text.
    let pearl = Fence {
        color: [248, 246, 242],
        alpha: 238,
        blur: 20,
        corner: 16.0,
        border_color: [255, 255, 255, 255],
        border_gradient: Some([206, 198, 188]),
        border_width: 1.0,
        inner_glow: 2,
        inner_glow_size: 45,
        inner_glow_strength: 7,
        shadow: true,
        shadow_size: 190,
        shadow_strength: 80,
        text_color: [48, 46, 44],
        text_shadow: false,
        text_mode: 2,
        ..base.clone()
    };
    // Pale lavender with a light inner edge, dark text.
    let lavender = Fence {
        color: [218, 210, 240],
        alpha: 236,
        blur: 24,
        corner: 18.0,
        border_color: [255, 255, 255, 230],
        border_gradient: Some([164, 146, 214]),
        border_width: 1.0,
        inner_glow: 1,
        inner_glow_color: Some([255, 255, 255]),
        inner_glow_size: 50,
        inner_glow_strength: 55,
        shadow: true,
        shadow_size: 180,
        shadow_strength: 80,
        text_color: [48, 40, 72],
        text_shadow: false,
        text_mode: 2,
        ..base.clone()
    };
    // Green-blue glass with a cut-glass edge.
    let sea_glass = Fence {
        color: [18, 62, 66],
        alpha: 205,
        blur: 30,
        corner: 20.0,
        border_color: [214, 255, 246, 255],
        border_style: 4,
        border_width: 1.0,
        gradient: Some(Gradient { color2: [12, 44, 62], alpha2: 170, angle: 0, wallpaper: false }),
        inner_glow: 1,
        inner_glow_color: Some([140, 232, 214]),
        inner_glow_size: 65,
        inner_glow_strength: 20,
        mouse_light: true,
        text_color: [236, 250, 247],
        text_mode: 1,
        ..base
    };
    [glass, solid_dark, minimal, light_frost, accent, paper, neon, soft_shadow, wallpaper, blueprint, glow_edge, dark_card, acrylic, bright_edge, frosted, neon_edge, soft_well, kraft_paper, midnight, rose_gold, aurora, ember, graphite, pearl, lavender, sea_glass]
        .into_iter()
        .zip(BUILTIN_LOOK_NAMES)
        .map(|(f, n)| LookPreset::from_fence(n, &f))
        .collect()
}

impl Layout {
    /// Version 4 of the saved layout: the look options that changed meaning since older versions,
    /// for every box and every saved look. Run once, when a layout older than version 4 is loaded.
    /// The colour fade used to be drawn at its own strength whatever the box's Opacity; now it follows
    /// the Opacity, so the strength is raised to give the same fade as before. Blur above the
    /// slider's maximum (a damaged or hand-made file) is cut to it. The old acrylic switch is
    /// `fold_acrylic`; the old grain, a plain on/off, keeps its switch and takes the default
    /// strength; every look option added later starts from its default.
    pub fn migrate_looks(&mut self) {
        let fix = |f: &mut Fence| {
            if let Some(g) = f.gradient.as_mut() {
                if f.alpha > 0 && f.alpha < 255 {
                    g.alpha2 = ((g.alpha2 as f32 * 255.0 / f.alpha as f32).round()).min(255.0) as u8;
                }
            }
            f.blur = f.blur.min(MAX_BLUR);
            f.texture_strength = f.texture_strength.min(100);
        };
        self.fences.iter_mut().for_each(fix);
        for p in &mut self.look_presets {
            fix(&mut p.look);
        }
    }

    /// Old layouts had a separate acrylic switch (`wall_blur`); it is now the Blur slider at its
    /// maximum. Boxes and saved looks that had it on get the maximum Blur. Run on every load.
    pub fn fold_acrylic(&mut self) {
        let fold = |f: &mut Fence| {
            if f.wall_blur {
                f.blur = MAX_BLUR;
                f.wall_blur = false;
            }
        };
        self.fences.iter_mut().for_each(fold);
        for p in &mut self.look_presets {
            fold(&mut p.look);
        }
    }

    /// The look called `name`: one of the person's own, else a built-in one.
    pub fn find_look(&self, name: &str) -> Option<Fence> {
        self.look_presets
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.look.clone())
            .or_else(|| builtin_look_presets().into_iter().find(|p| p.name == name).map(|p| p.look))
    }

    /// The night look (Settings): while it is night every box wears the chosen look (keeping its own
    /// title symbol and placement), and its day look is kept in `day_look` and put back in the
    /// morning. True when any box changed.
    pub fn sync_night_look(&mut self, night: bool) -> bool {
        // Nothing to do (the usual case, every pass): all boxes already are as they should be.
        let on = night && self.settings.night_look.is_some();
        let look_changed = on && self.night_applied != self.settings.night_look;
        if !look_changed && !self.fences.iter().any(|f| f.day_look.is_some() != on) {
            return false;
        }
        // The night look was swapped for another while it is night: the boxes take the new one
        // (their day looks stay). Right after start-up nothing is known yet: just note it.
        let reapply = look_changed && self.night_applied.is_some();
        let want = if on { self.settings.night_look.clone().and_then(|n| self.find_look(&n)) } else { None };
        if on && want.is_none() {
            return false; // the chosen look is gone: leave the boxes alone (and don't look again every pass)
        }
        // What a box looked like when the night look went on, to tell later edits from it.
        let night_look = self.settings.night_look.clone().and_then(|n| self.find_look(&n));
        let mut changed = false;
        for f in &mut self.fences {
            match (&want, f.day_look.is_some()) {
                (Some(look), false) => {
                    let mut day = Fence::default();
                    day.copy_look_from(f);
                    f.day_look = Some(Box::new(day));
                    f.copy_look_keeping(look, true, true);
                    changed = true;
                }
                (None, true) => {
                    if let Some(day) = f.day_look.take() {
                        // A look the person changed during the evening is theirs: keep it.
                        let edited = night_look.as_ref().is_some_and(|nl| {
                            let mut applied = (*day).clone();
                            applied.copy_look_keeping(nl, true, true);
                            look_text(&applied) != look_text(f)
                        });
                        if !edited {
                            f.copy_look_keeping(&day, true, true);
                        }
                    }
                    changed = true;
                }
                (Some(look), true) if reapply => {
                    f.copy_look_keeping(look, true, true);
                    changed = true;
                }
                _ => {}
            }
        }
        self.night_applied = if on { self.settings.night_look.clone() } else { None };
        changed
    }

    /// The index of the group box `id` belongs to.
    pub fn group_index(&self, id: u64) -> Option<usize> {
        self.groups.iter().position(|g| g.members.contains(&id))
    }

    /// Boxes that are in a group but not its active member: not shown.
    pub fn inactive_members(&self) -> std::collections::HashSet<u64> {
        self.groups.iter().flat_map(|g| g.members.iter().copied().filter(move |m| *m != g.active)).collect()
    }

    /// Makes the groups consistent after any change to the boxes (a box deleted, a layout loaded):
    /// members that no longer exist go, a box stays in the first group that lists it, a group
    /// left with fewer than two boxes is dissolved, and the active member is one of the members.
    pub fn repair_groups(&mut self) {
        let ids: std::collections::HashSet<u64> = self.fences.iter().map(|f| f.id).collect();
        let mut taken = std::collections::HashSet::new();
        for g in &mut self.groups {
            g.members.retain(|m| ids.contains(m) && taken.insert(*m));
            if !g.members.contains(&g.active) {
                g.active = g.members.first().copied().unwrap_or(0);
            }
        }
        self.groups.retain(|g| g.members.len() >= 2);
        let grouped: std::collections::HashSet<u64> = self.groups.iter().flat_map(|g| g.members.iter().copied()).collect();
        for f in self.fences.iter_mut().filter(|f| !grouped.contains(&f.id)) {
            f.before_group = None;
        }
    }

    /// Box `join` joins box `keep`'s group (a new one when `keep` has none) and takes its place.
    /// `keep` stays the active member. A box in another group leaves it first. False when either
    /// box is missing or they are the same.
    pub fn group_boxes(&mut self, keep: u64, join: u64) -> bool {
        if keep == join || !self.fences.iter().any(|f| f.id == keep) || !self.fences.iter().any(|f| f.id == join) {
            return false;
        }
        if self.group_index(join).is_some() && self.group_index(join) != self.group_index(keep) {
            self.ungroup_box(join);
        }
        // A box already in the group has its place remembered, or is in a group saved without
        // one; what it has now is the group's place, not its own.
        let grouped = self.group_index(keep).is_some();
        for f in self.fences.iter_mut().filter(|f| f.id == join || (f.id == keep && !grouped)) {
            f.remember_place();
        }
        match self.group_index(keep) {
            Some(i) => {
                if !self.groups[i].members.contains(&join) {
                    self.groups[i].members.push(join);
                }
                self.groups[i].active = keep;
            }
            None => {
                let id = self.groups.iter().map(|g| g.id).max().unwrap_or(0) + 1;
                self.groups.push(BoxGroup { id, members: vec![keep, join], active: keep });
            }
        }
        self.sync_group_places();
        true
    }

    /// Takes box `id` out of its group; it goes back to the place and size it had before joining
    /// (without one remembered: beside the group). A group left with one box is dissolved, and
    /// that box goes back too. False when the box was in no group.
    pub fn ungroup_box(&mut self, id: u64) -> bool {
        let Some(i) = self.group_index(id) else { return false };
        self.groups[i].members.retain(|m| *m != id);
        if self.groups[i].active == id {
            self.groups[i].active = self.groups[i].members.first().copied().unwrap_or(0);
        }
        let last = match self.groups[i].members[..] {
            [only] => Some(only),
            _ => None,
        };
        for f in self.fences.iter_mut() {
            if f.id == id && !f.restore_place() {
                f.rect[0] += 40.0;
                f.rect[1] += 40.0;
            } else if Some(f.id) == last {
                f.restore_place();
            }
        }
        self.repair_groups();
        true
    }

    /// Shows member `id` of its group (it takes the place the shown one had). True when the shown
    /// box changed.
    pub fn select_in_group(&mut self, id: u64) -> bool {
        let Some(i) = self.group_index(id) else { return false };
        if self.groups[i].active == id {
            return false;
        }
        self.sync_group_places();
        let from = self.groups[i].active;
        if let Some(src) = self.fences.iter().find(|f| f.id == from).cloned() {
            if let Some(f) = self.fences.iter_mut().find(|f| f.id == id) {
                f.copy_place_from(&src);
            }
        }
        self.groups[i].active = id;
        true
    }

    /// Every member gets the active member's place, size, page and monitor. Returns the boxes
    /// that changed (the app moves their windows).
    pub fn sync_group_places(&mut self) -> Vec<u64> {
        let mut changed = Vec::new();
        for gi in 0..self.groups.len() {
            let (active, members) = (self.groups[gi].active, self.groups[gi].members.clone());
            let Some(src) = self.fences.iter().find(|f| f.id == active).cloned() else { continue };
            for f in self.fences.iter_mut().filter(|f| f.id != active && members.contains(&f.id)) {
                if !f.has_place_of(&src) {
                    f.copy_place_from(&src);
                    changed.push(f.id);
                }
            }
        }
        changed
    }

    /// A new box with the person's default look (if one is set), keeping the title placement
    /// and symbol the caller chose for it.
    pub fn with_default_look(&self, mut f: Fence) -> Fence {
        if let Some(look) = &self.settings.default_look {
            f.copy_look_keeping(look, true, true);
        }
        f
    }

    /// "Apply this look to all boxes": every other box gets the look of box `id`, keeping its own
    /// title symbol / title placement when the Settings "keep" options say so. False if there is
    /// no box `id`.
    pub fn apply_look_to_all(&mut self, id: u64) -> bool {
        let Some(src) = self.fences.iter().find(|f| f.id == id).cloned() else {
            return false;
        };
        let (icon, pos) = (self.settings.look_keep_title_icon, self.settings.look_keep_title_pos);
        for f in self.fences.iter_mut().filter(|f| f.id != id) {
            f.copy_look_keeping(&src, icon, pos);
        }
        true
    }

    /// Put an item into tab `tab` of box `to` (the tab is clamped; a box without tabs gets a
    /// "Main" tab). It first leaves every box that is not an auto-sort box.
    pub fn move_item(&mut self, path: &str, to: u64, tab: usize) {
        // Nothing is moved into a smart box (it only shows what its searches find).
        if self.fences.iter().any(|f| f.id == to && f.smart.is_some()) {
            return;
        }
        for f in &mut self.fences {
            if !f.auto_sort {
                f.remove_item(path);
            }
        }
        if let Some(f) = self.fences.iter_mut().find(|f| f.id == to) {
            let t = tab.min(f.tabs.len().saturating_sub(1));
            if f.tabs.is_empty() {
                f.tabs.push(Tab { name: "Main".into(), items: vec![] });
            }
            f.tabs[t].items.push(path.to_string());
        }
    }

    pub fn new_id(&mut self) -> u64 {
        self.next_id = self.next_id.max(1) + 1;
        self.next_id
    }

    /// Whether an auto-sort box collects the desktop items no other box holds.
    pub fn has_auto_box(&self) -> bool {
        self.fences.iter().any(|f| f.auto_sort)
    }

    /// The box that takes desktop items in no box when there is no auto-sort box: the one
    /// chosen in Settings, or else the first box made. Only plain icon boxes qualify (not
    /// widgets or folder boxes).
    pub fn default_box_id(&self) -> Option<u64> {
        let plain = |f: &&Fence| !f.auto_sort && f.widget.is_none() && f.folder.is_none();
        self.settings
            .default_box
            .filter(|id| self.fences.iter().filter(plain).any(|f| f.id == *id))
            .or_else(|| self.fences.iter().filter(plain).map(|f| f.id).min())
    }

    /// A copy for the OneDrive sync file: agenda links can hold secret calendar addresses, so
    /// they never leave this PC.
    pub fn for_sync(&self) -> Layout {
        let mut l = self.clone();
        for f in &mut l.fences {
            if let Some(w) = f.widget.as_mut().filter(|w| w.kind == "agenda") {
                if let Some(o) = w.data.as_object_mut() {
                    o.remove("urls");
                }
            }
        }
        l
    }

    /// After loading a synced layout: agenda boxes keep this PC's own links (by box id).
    pub fn keep_agenda_urls_from(&mut self, local: &Layout) {
        for f in &mut self.fences {
            let Some(w) = f.widget.as_mut().filter(|w| w.kind == "agenda") else { continue };
            let mine = local
                .fences
                .iter()
                .find(|g| g.id == f.id)
                .and_then(|g| g.widget.as_ref())
                .filter(|lw| lw.kind == "agenda")
                .and_then(|lw| lw.data.get("urls").cloned());
            if let Some(u) = mine {
                if !w.data.is_object() {
                    w.data = serde_json::json!({});
                }
                if let Some(o) = w.data.as_object_mut() {
                    o.insert("urls".to_string(), u);
                }
            }
        }
    }
}

/// What kind of desktop item a file is; used by auto-sort boxes for their tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Apps,
    Folders,
    Files,
    Archives,
    Pictures,
    Other,
}

impl Category {
    pub fn of(ext: &str, is_dir: bool) -> Category {
        if is_dir {
            return Category::Folders;
        }
        match ext {
            "lnk" | "url" | "exe" | "appref-ms" | "msi" | "bat" | "cmd" | "website" => Category::Apps,
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "cab" | "zst" => Category::Archives,
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" | "heic" | "tif" | "tiff"
            | "avif" | "psd" => Category::Pictures,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf" | "odt"
            | "ods" | "csv" | "json" | "xml" | "ini" | "cfg" | "log" | "html" | "htm" | "epub" => {
                Category::Files
            }
            _ => Category::Other,
        }
    }
}

/// One file, folder or shortcut found on the desktop (or referenced by a box).
#[derive(Clone, Debug)]
pub struct DeskItem {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub is_dir: bool,
    pub category: Category,
    /// Found in a desktop folder (as opposed to a file dropped into a box from elsewhere).
    pub on_desktop: bool,
    pub size: u64,
    /// Seconds since 1970, for sorting by date.
    pub modified: u64,
    /// Marked hidden (shown only when File Explorer shows hidden items; drawn faded, like there).
    pub hidden: bool,
}

/// A rule for the auto-sort box: one tab per rule that has items. An item matches when every
/// condition that is set matches: its file type, its name (pattern with * and ?), and how
/// recently it changed. Rules are checked in order; the first match wins.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct CategoryRule {
    pub name: String,
    /// Lower-case extensions without the dot, e.g. ["zip", "rar"] (empty = any type).
    pub exts: Vec<String>,
    /// Name pattern, e.g. "*invoice*" or "screenshot*" (empty = any name).
    #[serde(default)]
    pub pattern: String,
    /// Only items changed in the last this-many days (0 = any age).
    #[serde(default)]
    pub days: u32,
    /// Only shortcuts that point to a place matching this text (a part of the target's path, or a
    /// pattern with * and ?), e.g. "steamapps" or "*\\games\\*" (empty = any).
    #[serde(default)]
    pub target: String,
    /// Only files at least / at most this many MB (0 = no limit). Folders never match a size limit.
    #[serde(default)]
    pub min_mb: u32,
    #[serde(default)]
    pub max_mb: u32,
    /// 0 = files and folders, 1 = files only, 2 = folders only.
    #[serde(default)]
    pub kind: u8,
    /// How this search's tab is ordered: 0 = like the box, 1 name, 2 date modified, 3 size, 4 type.
    #[serde(default)]
    pub sort: u8,
    /// Turns the order round (name Z to A, oldest first, smallest first). Only with `sort` 1..=4.
    #[serde(default)]
    pub sort_reverse: bool,
}

impl CategoryRule {
    /// Whether `item` belongs to this rule's tab (`now`: seconds since 1970). A rule with a
    /// shortcut target never takes an item here: use `matches_with`.
    #[cfg(test)]
    pub fn matches(&self, item: &DeskItem, now: u64) -> bool {
        self.matches_with(item, now, &|| None)
    }

    /// Like `matches`; `target` gives where the item's shortcut points (lower case), asked only
    /// when the rule has a target condition and every cheaper condition already fits.
    pub fn matches_with(&self, item: &DeskItem, now: u64, target: &dyn Fn() -> Option<String>) -> bool {
        if self.exts.is_empty() && self.pattern.trim().is_empty() && self.days == 0 && self.target.trim().is_empty() && self.min_mb == 0 && self.max_mb == 0 && self.kind == 0 {
            return false; // an empty rule takes nothing
        }
        let ext_ok = self.exts.is_empty() || self.exts.iter().any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&item.ext));
        let name_ok = self.pattern.trim().is_empty() || wildcard(&self.pattern.trim().to_lowercase(), &item.name.to_lowercase());
        let age_ok = self.days == 0 || now.saturating_sub(item.modified) <= self.days as u64 * 86_400;
        let kind_ok = match self.kind {
            1 => !item.is_dir,
            2 => item.is_dir,
            _ => true,
        };
        let mb = 1_048_576u64;
        let size_ok = (self.min_mb == 0 && self.max_mb == 0)
            || (!item.is_dir && item.size >= self.min_mb as u64 * mb && (self.max_mb == 0 || item.size <= self.max_mb as u64 * mb));
        if !(ext_ok && name_ok && age_ok && kind_ok && size_ok) {
            return false;
        }
        let want = self.target.trim().to_lowercase();
        want.is_empty() || target().map(|t| target_matches(&want, &t)).unwrap_or(false)
    }
}

/// Whether a shortcut's target path `target` fits the rule text `want` (both lower case): a text
/// without * or ? means "contains it", otherwise it is a pattern for the whole path.
pub fn target_matches(want: &str, target: &str) -> bool {
    let want = want.replace('/', "\\");
    if want.contains('*') || want.contains('?') {
        wildcard(&want, target)
    } else {
        target.contains(&want)
    }
}

/// Where the shortcut `item` points, lower case (None: not a shortcut, or not read yet; the
/// shortcut reader runs in the background and wakes the app when it knows).
fn shortcut_target(item: &DeskItem) -> Option<String> {
    #[cfg(windows)]
    {
        crate::fileops::link_target(&item.path, item.modified).flatten().map(|t| t.path.to_lowercase())
    }
    #[cfg(not(windows))]
    {
        let _ = item;
        None
    }
}

/// Simple wildcard match: `*` = any run of characters, `?` = one character.
pub fn wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn rule(name: &str, exts: &[&str]) -> CategoryRule {
    CategoryRule { name: name.into(), exts: exts.iter().map(|e| e.to_string()).collect(), ..Default::default() }
}

pub fn default_categories() -> Vec<CategoryRule> {
    vec![
        rule("Apps", &["lnk", "url", "exe", "appref-ms", "msi", "bat", "cmd", "website"]),
        rule("Files", &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "odt", "ods", "csv", "json", "xml", "ini", "cfg", "log", "html", "htm", "epub"]),
        rule("Archives", &["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "iso", "cab", "zst"]),
        rule("Pictures", &["png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "ico", "heic", "tif", "tiff", "avif", "psd"]),
    ]
}

/// The auto-sort tab an item belongs to: the first rule listing its extension; folders go to
/// "Folders" and everything else to "Other" (original item kinds: 0x1801942f0).
pub fn tab_name_for(item: &DeskItem, rules: &[CategoryRule]) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    match rule_index_for(item, rules, now) {
        Some(i) => rules[i].name.clone(),
        None if item.is_dir => "Folders".into(),
        None => "Other".into(),
    }
}

/// The first rule that takes `item` (the one `tab_name_for` names), `now` in seconds since 1970.
/// Folders only match rules without file types (name or date rules).
pub fn rule_index_for(item: &DeskItem, rules: &[CategoryRule], now: u64) -> Option<usize> {
    rules.iter().position(|r| (!item.is_dir || r.exts.is_empty()) && r.matches_with(item, now, &|| shortcut_target(item)))
}

/// Every rule that takes `item` (a smart box shows a file in each tab whose search it meets).
pub fn rules_matching(item: &DeskItem, rules: &[CategoryRule], now: u64) -> Vec<usize> {
    rules.iter().enumerate().filter(|(_, r)| (!item.is_dir || r.exts.is_empty()) && r.matches_with(item, now, &|| shortcut_target(item))).map(|(i, _)| i).collect()
}

/// What one rule takes now: how many items and the first few names (see `rule_preview`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RulePreview {
    pub count: usize,
    pub sample: Vec<String>,
}

/// How many of `items` each rule takes, in the rules' order, with the same first-match-wins choice
/// the tabs use. `sample` holds at most 5 names, in the order the items came.
pub fn rule_preview<'a>(rules: &[CategoryRule], items: impl IntoIterator<Item = &'a DeskItem>, now: u64) -> Vec<RulePreview> {
    let mut out = vec![RulePreview::default(); rules.len()];
    for it in items {
        if let Some(i) = rule_index_for(it, rules, now) {
            out[i].count += 1;
            if out[i].sample.len() < 5 {
                out[i].sample.push(it.name.clone());
            }
        }
    }
    out
}

/// Like `rule_preview`, but every rule counts all the items it takes (a smart box shows a file in each
/// tab whose search it meets).
pub fn rule_preview_each<'a>(rules: &[CategoryRule], items: impl IntoIterator<Item = &'a DeskItem>, now: u64) -> Vec<RulePreview> {
    let mut out = vec![RulePreview::default(); rules.len()];
    for it in items {
        for i in rules_matching(it, rules, now) {
            out[i].count += 1;
            if out[i].sample.len() < 5 {
                out[i].sample.push(it.name.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod group_tests {
    use super::*;

    fn layout(n: u64) -> Layout {
        let fences = (1..=n).map(|id| Fence { id, name: format!("B{id}"), rect: [id as f32 * 100.0, 50.0, 300.0, 200.0], ..Fence::default() }).collect();
        Layout { fences, ..Layout::default() }
    }

    #[test]
    fn grouping_two_boxes_hides_the_joiner_and_gives_it_the_place() {
        let mut l = layout(3);
        assert!(l.group_boxes(1, 2));
        assert_eq!(l.groups.len(), 1);
        assert_eq!(l.groups[0].active, 1);
        assert_eq!(l.inactive_members().into_iter().collect::<Vec<_>>(), vec![2]);
        assert_eq!(l.fences[1].rect, l.fences[0].rect);
        // A third box joins the same group.
        assert!(l.group_boxes(1, 3));
        assert_eq!(l.groups[0].members, vec![1, 2, 3]);
        assert!(!l.group_boxes(1, 1));
        assert!(!l.group_boxes(1, 99));
    }

    #[test]
    fn a_box_is_only_ever_in_one_group() {
        let mut l = layout(4);
        l.group_boxes(1, 2);
        l.group_boxes(3, 4);
        l.group_boxes(3, 2); // 2 moves from the first group to the second
        assert_eq!(l.groups.len(), 1, "the first group was left with one box");
        assert_eq!(l.groups[0].members, vec![3, 4, 2]);
    }

    #[test]
    fn selecting_a_member_moves_it_to_the_shown_place() {
        let mut l = layout(2);
        l.group_boxes(1, 2);
        l.fences[0].rect = [500.0, 400.0, 320.0, 240.0]; // the shown box was moved and resized
        assert!(l.select_in_group(2));
        assert_eq!(l.groups[0].active, 2);
        assert_eq!(l.fences[1].rect, [500.0, 400.0, 320.0, 240.0]);
        assert!(!l.select_in_group(2), "already shown");
        assert!(!l.select_in_group(7), "not in a group");
    }

    #[test]
    fn sync_copies_the_active_place_to_the_others_and_reports_them() {
        let mut l = layout(3);
        l.group_boxes(1, 2);
        l.group_boxes(1, 3);
        l.fences[0].rect[0] = 900.0;
        l.fences[0].page = 2;
        assert_eq!(l.sync_group_places(), vec![2, 3]);
        assert_eq!(l.fences[2].rect[0], 900.0);
        assert_eq!(l.fences[1].page, 2);
        assert!(l.sync_group_places().is_empty());
    }

    #[test]
    fn leaving_a_group_dissolves_a_pair() {
        let mut l = layout(2);
        l.group_boxes(1, 2);
        assert!(l.ungroup_box(2));
        assert!(l.groups.is_empty());
        assert!(l.inactive_members().is_empty());
        assert!(!l.ungroup_box(2));
        // The shown box leaves a group of three: another one is shown.
        let mut l = layout(3);
        l.group_boxes(1, 2);
        l.group_boxes(1, 3);
        l.ungroup_box(1);
        assert_eq!(l.groups[0].members, vec![2, 3]);
        assert_eq!(l.groups[0].active, 2);
    }

    #[test]
    fn ungrouping_gives_each_box_its_own_place_and_size_back() {
        let mut l = layout(2);
        l.fences[1].rect = [900.0, 600.0, 180.0, 420.0];
        l.group_boxes(1, 2);
        l.select_in_group(2);
        l.fences[1].rect = [10.0, 20.0, 800.0, 500.0]; // the group was moved and resized
        l.sync_group_places();
        assert!(l.ungroup_box(2));
        assert_eq!(l.fences[1].rect, [900.0, 600.0, 180.0, 420.0]);
        // The other one is no longer grouped either, so it goes back too.
        assert_eq!(l.fences[0].rect, [100.0, 50.0, 300.0, 200.0]);
    }

    #[test]
    fn ungrouping_gives_each_box_its_own_look_back() {
        let mut l = layout(2);
        l.fences[1].color = [10, 20, 30];
        l.fences[1].corner = 3.0;
        l.group_boxes(1, 2);
        // Both looks are changed while grouped.
        for f in &mut l.fences {
            f.color = [200, 0, 0];
            f.corner = 16.0;
            f.name = format!("new {}", f.id);
        }
        let json = serde_json::to_string(&l).expect("save");
        let mut l: Layout = serde_json::from_str(&json).expect("load");
        l.ungroup_box(2);
        assert_eq!((l.fences[1].color, l.fences[1].corner), ([10, 20, 30], 3.0));
        assert_eq!((l.fences[0].color, l.fences[0].corner), (Fence::default().color, 8.0));
        // Only the look goes back: a new name stays.
        assert_eq!(l.fences[1].name, "new 2");
    }

    #[test]
    fn boxes_still_grouped_stay_where_the_group_is() {
        let mut l = layout(3);
        l.group_boxes(1, 2);
        l.group_boxes(1, 3);
        l.fences[0].rect = [700.0, 300.0, 400.0, 300.0];
        l.sync_group_places();
        l.ungroup_box(3);
        assert_eq!(l.fences[2].rect, [300.0, 50.0, 300.0, 200.0]);
        assert_eq!(l.fences[0].rect, [700.0, 300.0, 400.0, 300.0]);
        assert_eq!(l.fences[1].rect, [700.0, 300.0, 400.0, 300.0]);
    }

    #[test]
    fn the_original_place_survives_saving_and_changing_group() {
        let mut l = layout(4);
        l.group_boxes(1, 2);
        l.group_boxes(3, 4);
        l.group_boxes(3, 2); // 2 moves to the other group
        // Box 1 was left alone, so it is back where it was.
        assert_eq!(l.fences[0].rect, [100.0, 50.0, 300.0, 200.0]);
        let json = serde_json::to_string(&l).expect("save");
        let mut l: Layout = serde_json::from_str(&json).expect("load");
        l.ungroup_box(2);
        assert_eq!(l.fences[1].rect, [200.0, 50.0, 300.0, 200.0]);
    }

    #[test]
    fn a_group_saved_without_original_places_sets_the_box_beside_the_other() {
        let mut l = layout(2);
        l.fences[1].rect = l.fences[0].rect;
        l.groups = vec![BoxGroup { id: 1, members: vec![1, 2], active: 1 }];
        l.ungroup_box(2);
        assert_eq!(l.fences[1].rect, [140.0, 90.0, 300.0, 200.0]);
        assert_eq!(l.fences[0].rect, [100.0, 50.0, 300.0, 200.0]);
    }

    #[test]
    fn repair_drops_deleted_boxes_and_small_groups() {
        let mut l = layout(3);
        l.group_boxes(1, 2);
        l.group_boxes(1, 3);
        l.fences.retain(|f| f.id != 2);
        l.repair_groups();
        assert_eq!(l.groups[0].members, vec![1, 3]);
        l.fences.retain(|f| f.id != 3);
        l.repair_groups();
        assert!(l.groups.is_empty());
        // A saved group with a missing active member or a box listed twice is straightened out.
        let mut l = layout(3);
        l.groups = vec![BoxGroup { id: 1, members: vec![1, 2], active: 9 }, BoxGroup { id: 2, members: vec![2, 3], active: 2 }];
        l.repair_groups();
        assert_eq!(l.groups.len(), 1);
        assert_eq!(l.groups[0].active, 1);
    }

    #[test]
    fn a_layout_saved_before_groups_still_loads() {
        let l: Layout = serde_json::from_str(r#"{"fences":[]}"#).expect("old layout");
        assert!(l.groups.is_empty());
        let json = serde_json::to_string(&layout(2)).expect("save");
        let back: Layout = serde_json::from_str(&json).expect("load");
        assert_eq!(back.fences.len(), 2);
    }
}

#[cfg(test)]
mod rule_tests {
    #[test]
    fn smart_box_saves_and_old_layouts_have_none() {
        let f = Fence { smart: Some(SmartSpec { root: "C:\\Work".into(), depth: 4 }), ..Fence::default() };
        let back: Fence = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!(back.smart, f.smart);
        assert!(back.rule_tabs(), "a smart box sorts into the tabs of its searches");
        let spec: SmartSpec = serde_json::from_str(r#"{"root":"D:\\x"}"#).unwrap();
        assert_eq!(spec.depth, 3, "a missing depth is the default");
        let mut v = serde_json::to_value(Fence::default()).unwrap();
        v.as_object_mut().unwrap().remove("smart");
        let old: Fence = serde_json::from_value(v).unwrap();
        assert!(old.smart.is_none());
    }

    #[test]
    fn a_games_box_saves_and_old_layouts_have_none() {
        let f = Fence { games: Some(GamesSpec::default()), ..Fence::default() };
        let back: Fence = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!(back.games, f.games);
        let spec = back.games.unwrap();
        // A new box reads every store but Battle.net, and shows the store labels.
        assert!(spec.has_store(crate::games::Store::Steam) && spec.has_store(crate::games::Store::Xbox));
        assert!(!spec.has_store(crate::games::Store::Battlenet));
        assert!(spec.labels && spec.hidden.is_empty());
        // Only the stores are needed to read one; the rest has its usual values.
        let min: GamesSpec = serde_json::from_str(r#"{"stores":["gog"]}"#).unwrap();
        assert!(min.labels && min.hidden.is_empty() && min.has_store(crate::games::Store::Gog));
        let mut v = serde_json::to_value(Fence::default()).unwrap();
        v.as_object_mut().unwrap().remove("games");
        let old: Fence = serde_json::from_value(v).unwrap();
        assert!(old.games.is_none());
        let mut s2 = GamesSpec::default();
        s2.set_store(crate::games::Store::Battlenet, true);
        s2.set_store(crate::games::Store::Steam, false);
        assert!(s2.has_store(crate::games::Store::Battlenet) && !s2.has_store(crate::games::Store::Steam));
    }

    use super::*;

    fn item(name: &str, ext: &str, days_old: u64) -> DeskItem {
        DeskItem { path: format!("C:\\D\\{name}.{ext}"), name: name.into(), ext: ext.into(), is_dir: false, category: Category::Other, on_desktop: true, size: 0, modified: 1_000_000_000 - days_old * 86_400, hidden: false }
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*invoice*", "my invoice 2024"));
        assert!(wildcard("screenshot*", "screenshot 12"));
        assert!(!wildcard("screenshot*", "my screenshot"));
        assert!(wildcard("a?c", "abc"));
        assert!(!wildcard("a?c", "abbc"));
    }

    #[test]
    fn size_kind_and_target_conditions() {
        let now = 1_000_000_000;
        let mut big = item("movie", "mkv", 1);
        big.size = 3 * 1_048_576;
        let small = item("note", "txt", 1);
        let mut folder = item("stuff", "", 1);
        folder.is_dir = true;
        let over2 = CategoryRule { name: "Big".into(), min_mb: 2, ..Default::default() };
        assert!(over2.matches(&big, now) && !over2.matches(&small, now) && !over2.matches(&folder, now));
        let under1 = CategoryRule { name: "Tiny".into(), max_mb: 1, ..Default::default() };
        assert!(under1.matches(&small, now) && !under1.matches(&big, now));
        let files = CategoryRule { name: "F".into(), kind: 1, ..Default::default() };
        let dirs = CategoryRule { name: "D".into(), kind: 2, ..Default::default() };
        assert!(files.matches(&big, now) && !files.matches(&folder, now));
        assert!(dirs.matches(&folder, now) && !dirs.matches(&big, now));
        let games = CategoryRule { name: "Games".into(), target: "SteamApps".into(), ..Default::default() };
        let at = |p: &'static str| move || Some(p.to_string());
        assert!(games.matches_with(&small, now, &at("c:\\program files\\steam\\steamapps\\x.exe")));
        assert!(!games.matches_with(&small, now, &at("c:\\tools\\a.exe")));
        assert!(!games.matches_with(&small, now, &|| None), "a shortcut not read yet takes nothing");
        assert!(!games.matches(&small, now));
        assert!(target_matches("*\\games\\*", "d:\\games\\a\\b.exe"));
        assert!(target_matches("d:/games", "d:\\games\\a.exe"));
    }

    #[test]
    fn preview_counts_follow_first_match_wins() {
        let now = 1_000_000_000;
        let rules = vec![
            CategoryRule { name: "Invoices".into(), pattern: "*invoice*".into(), ..Default::default() },
            CategoryRule { name: "PDFs".into(), exts: vec!["pdf".into()], ..Default::default() },
            CategoryRule { name: "Nothing".into(), ..Default::default() },
        ];
        let items = [item("March invoice", "pdf", 1), item("Manual", "pdf", 1), item("Notes", "txt", 1)];
        let p = rule_preview(&rules, items.iter(), now);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].count, p[0].sample.clone()), (1, vec!["March invoice".to_string()]));
        assert_eq!((p[1].count, p[1].sample.clone()), (1, vec!["Manual".to_string()]));
        assert_eq!(p[2], RulePreview::default());
    }

    #[test]
    fn preview_sample_holds_five_names_and_the_age_limit_uses_now() {
        let now = 1_000_000_000;
        let rules = vec![CategoryRule { name: "Week".into(), days: 7, ..Default::default() }];
        let mut items: Vec<DeskItem> = (0..8).map(|i| item(&format!("n{i}"), "txt", 1)).collect();
        items.push(item("old", "txt", 30));
        let p = rule_preview(&rules, items.iter(), now);
        assert_eq!(p[0].count, 8);
        assert_eq!(p[0].sample.len(), 5);
    }

    #[test]
    fn preview_agrees_with_the_tab_names() {
        let now = 1_000_000_000;
        let rules = vec![CategoryRule { name: "Zips".into(), exts: vec!["zip".into()], ..Default::default() }];
        let mut folder = item("Stuff", "", 1);
        folder.is_dir = true;
        // A folder never matches a rule that lists file types.
        assert_eq!(rule_index_for(&folder, &rules, now), None);
        assert_eq!(rule_index_for(&item("a", "zip", 1), &rules, now), Some(0));
    }

    #[test]
    fn rules_by_type_name_and_age() {
        let now = 1_000_000_000;
        let week = CategoryRule { name: "This week".into(), days: 7, ..Default::default() };
        let inv = CategoryRule { name: "Invoices".into(), pattern: "*invoice*".into(), exts: vec!["pdf".into()], ..Default::default() };
        assert!(week.matches(&item("x", "txt", 2), now));
        assert!(!week.matches(&item("x", "txt", 10), now));
        assert!(inv.matches(&item("March invoice", "pdf", 100), now));
        assert!(!inv.matches(&item("March invoice", "docx", 100), now));
        assert!(!CategoryRule::default().matches(&item("x", "txt", 0), now));
    }
}
/// How boxes are tied to monitors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MonitorMode {
    /// Boxes belong to a monitor role (main, second, ...): if the main monitor changes, the
    /// boxes move with the role.
    #[default]
    Role,
    /// Boxes stay on their physical monitor, whatever its role.
    Fixed,
}
/// Where the entry that was at `sel` ends up after `move_item(v, from, to)`.
pub fn follow_index(sel: usize, from: usize, to: usize) -> usize {
    if sel == from {
        to
    } else if from < sel && sel <= to {
        sel - 1
    } else if to <= sel && sel < from {
        sel + 1
    } else {
        sel
    }
}

#[cfg(test)]
mod move_tests {
    use super::*;

    #[test]
    fn shadow_colour_follows_its_choice() {
        let mut f = Fence { shadow_color: [1, 2, 3], ..Fence::default() };
        let pick = |f: &Fence, wall| f.shadow_rgb([4, 5, 6], wall);
        assert_eq!(pick(&f, Some([7, 8, 9])), [0; 3]);
        f.shadow_from = 1;
        assert_eq!(pick(&f, None), [1, 2, 3]);
        f.shadow_from = 2;
        assert_eq!(pick(&f, None), [4, 5, 6]);
        f.shadow_from = 3;
        assert_eq!((pick(&f, Some([7, 8, 9])), pick(&f, None)), ([7, 8, 9], [0; 3]));
        assert!(!f.uses_wallpaper_colour(), "no shadow, nothing to read");
        f.shadow = true;
        assert!(f.uses_wallpaper_colour());
    }

    /// A saved look, written to the layout file and read back, gives a box every look option
    /// of the box it was saved from (corners, border, glass, text, effects…).
    #[test]
    fn frosted_glass_replaces_the_blur_only_while_it_works() {
        let mut f = Fence { blur: MAX_BLUR, frost: true, frost_blur: 200, frost_colour: 250, ..Fence::default() };
        // Not working here (or no glass): the box is as if the switch were off.
        assert_eq!((f.frost_amounts(), f.uses_wall_blur()), (None, true));
        f.frost_shown = true;
        assert_eq!((f.frost_amounts(), f.uses_wall_blur()), (Some([60.0, 2.0]), false));
        let old: Fence = serde_json::from_str("{}").expect("old box");
        assert_eq!((old.frost, old.frost_blur, old.frost_colour), (false, 20, 125));
    }

    #[test]
    fn preset_keeps_every_look_option() {
        let mut src = Fence::default();
        src.color = [10, 20, 30];
        src.alpha = 77;
        src.border_color = [1, 2, 3, 4];
        src.border_width = 2.5;
        src.corner = 13.0;
        src.blur = 33;
        src.frost = true;
        src.frost_blur = 45;
        src.frost_colour = 180;
        src.text_color = [40, 50, 60];
        src.text_shadow = !src.text_shadow;
        src.shadow_size = 180;
        src.shadow_strength = 60;
        src.shadow_from = 1;
        src.shadow_color = [11, 12, 13];
        src.shadow_dir = 3;
        src.icon_tint = 2;
        src.icon_tint_color = [21, 22, 23];
        src.font = "Bahnschrift".into();
        src.title_size = 21.0;
        src.caption_size = 9.5;
        src.show_captions = !src.show_captions;
        src.icon_size = 72;
        src.icon_spacing = 101.0;
        src.title_pos = TitlePos::Bottom;
        src.tab_pos = TabPos::Top;
        src.overflow = 1;
        src.shadow = !src.shadow;
        src.raised = !src.raised;
        src.header_style = 2;
        src.title_align = 1;
        src.title_icon = "★".into();
        src.title_color = Some([7, 8, 9]);
        src.title_weight = 1;
        src.show_count = !src.show_count;
        src.title_on_hover = !src.title_on_hover;
        src.title_hover_pill = !src.title_hover_pill;
        src.title_caps = !src.title_caps;
        src.gradient = Some(Gradient { color2: [9, 9, 9], alpha2: 99, angle: 2, wallpaper: true });
        src.texture = !src.texture;
        src.texture_strength = 77;
        src.hover_lift = !src.hover_lift;
        src.accent_border = 2;
        src.name_backing = !src.name_backing;
        src.hover_zoom = !src.hover_zoom;
        src.calm_icons = !src.calm_icons;
        src.bg_image = Some("C:\\Pictures\\wall.jpg".into());
        src.bg_dim = 65;
        src.bg_blur = !src.bg_blur;
        // Layout options (not part of a look) are taken over below like the other non-look fields.
        src.view = 1;
        src.group_by = 2;
        src.hover_glow = !src.hover_glow;
        src.mouse_light = !src.mouse_light;
        src.inner_glow = 2;
        src.inner_glow_color = Some([4, 5, 6]);
        src.inner_glow_size = 70;
        src.inner_glow_strength = 15;
        src.wall_blur = !src.wall_blur;
        src.tab_style = 2;
        src.group_dots = !src.group_dots;
        src.tabs_in_title = !src.tabs_in_title;
        src.tab_icons = !src.tab_icons;
        src.side_tabs = 2;
        src.tab_align = 1;
        src.border_style = 3;
        src.square_corners = 0b0110;
        src.night_dim = 55;
        src.text_mode = 2;
        src.item_hover = 2;
        src.sel_color = Some([1, 2, 3]);
        src.caption_lines = 3;
        src.name_alpha = 60;
        src.blur_bright = -30;
        src.blur_gray = 45;
        src.border_gradient = Some([7, 8, 9]);
        src.caption_pos = 1;
        src.name_color = Some([9, 8, 7]);
        src.border_hover_color = Some([4, 5, 6, 200]);

        let saved = serde_json::to_string(&LookPreset::from_fence("Mine", &src)).expect("save");
        let preset: LookPreset = serde_json::from_str(&saved).expect("load");
        let mut dst = Fence::default();
        dst.copy_look_from(&preset.look);

        // Everything that isn't part of the look is taken from the source too, so any look
        // option that the preset forgets shows up as a difference.
        dst.id = src.id;
        dst.name = src.name.clone();
        dst.rect = src.rect;
        dst.expanded = src.expanded;
        dst.locked = src.locked;
        dst.auto_sort = src.auto_sort;
        dst.tabs = src.tabs.clone();
        dst.sel_tab = src.sel_tab;
        dst.sort = src.sort;
        dst.sort_reverse = src.sort_reverse;
        dst.widget = src.widget.clone();
        dst.monitor_role = src.monitor_role;
        dst.monitor_name = src.monitor_name.clone();
        dst.monitor_offset = src.monitor_offset;
        dst.folder = src.folder.clone();
        dst.page = src.page;
        dst.hotkey = src.hotkey;
        dst.categories = src.categories.clone();
        dst.kind_tabs = src.kind_tabs;
        dst.view = src.view;
        dst.group_by = src.group_by;
        assert_eq!(serde_json::to_value(&dst).expect("dst"), serde_json::to_value(&src).expect("src"));
    }

    #[test]
    fn copy_look_keeping_keeps_title_symbol_and_place() {
        let mut src = Fence::default();
        src.title_icon = "★".into();
        src.title_pos = TitlePos::Hidden;
        src.title_on_hover = true;
        src.corner = 3.0;
        let mut own = Fence::default();
        own.title_icon = "♪".into();
        own.title_pos = TitlePos::Top;
        let mut a = own.clone();
        a.copy_look_keeping(&src, true, false);
        assert_eq!((a.title_icon.as_str(), a.title_pos, a.title_on_hover, a.corner), ("♪", TitlePos::Hidden, true, 3.0));
        let mut b = own.clone();
        b.copy_look_keeping(&src, false, true);
        assert_eq!((b.title_icon.as_str(), b.title_pos, b.title_on_hover, b.corner), ("★", TitlePos::Top, false, 3.0));
    }

    /// A box with its own title symbol and placement, and a look that sets different ones (and
    /// other look options) — for the "keep" tests below.
    fn own_and_look() -> (Fence, Fence) {
        let look = Fence {
            title_icon: "★".into(),
            title_pos: TitlePos::Bottom,
            title_align: 2,
            title_on_hover: true,
            corner: 3.0,
            color: [200, 10, 10],
            title_weight: 1,
            ..Fence::default()
        };
        let own = Fence {
            id: 7,
            name: "Work".into(),
            title_icon: "♪".into(),
            title_pos: TitlePos::Top,
            title_align: 1,
            title_on_hover: false,
            ..Fence::default()
        };
        (own, look)
    }

    fn json(f: &Fence) -> serde_json::Value {
        serde_json::to_value(f).expect("fence to json")
    }

    /// With both options off, applying a look is exactly the old full copy.
    #[test]
    fn copy_look_keeping_nothing_is_a_full_copy() {
        let (own, look) = own_and_look();
        let mut a = own.clone();
        a.copy_look_keeping(&look, false, false);
        let mut b = own.clone();
        b.copy_look_from(&look);
        assert_eq!(json(&a), json(&b));
        assert_eq!((a.title_icon.as_str(), a.title_pos, a.title_align, a.title_on_hover), ("★", TitlePos::Bottom, 2, true));
    }

    /// With both options on, the box keeps its title symbol, position, alignment and "only on
    /// hover", and takes everything else from the look; its name stays its own either way.
    #[test]
    fn copy_look_keeping_both_keeps_only_the_title_bits() {
        let (own, look) = own_and_look();
        let mut a = own.clone();
        a.copy_look_keeping(&look, true, true);
        assert_eq!((a.title_icon.as_str(), a.title_pos, a.title_align, a.title_on_hover), ("♪", TitlePos::Top, 1, false));
        assert_eq!((a.name.as_str(), a.id), ("Work", 7));
        // Everything else is the look's: put the kept bits back and it matches a full copy.
        let mut full = own.clone();
        full.copy_look_from(&look);
        full.title_icon = "♪".into();
        full.title_pos = TitlePos::Top;
        full.title_align = 1;
        full.title_on_hover = false;
        assert_eq!(json(&a), json(&full));
        assert_eq!((a.corner, a.color, a.title_weight), (3.0, [200, 10, 10], 1));
    }

    /// "Title position" includes where the title sits along a top or bottom title (left /
    /// centre / right): a look must not move a kept top title to the centre.
    #[test]
    fn keeping_title_position_keeps_its_alignment() {
        let (own, look) = own_and_look();
        let mut a = own.clone();
        a.copy_look_keeping(&look, false, true);
        assert_eq!((a.title_pos, a.title_align), (TitlePos::Top, 1));
        assert_eq!(a.title_icon, "★");
        // Built-in looks leave the title at its defaults; keeping still wins over them.
        for preset in builtin_look_presets() {
            let mut b = own.clone();
            b.copy_look_keeping(&preset.look, true, true);
            assert_eq!((b.title_icon.as_str(), b.title_pos, b.title_align, b.title_on_hover), ("♪", TitlePos::Top, 1, false), "{}", preset.name);
        }
    }

    #[test]
    fn old_acrylic_switch_becomes_max_blur() {
        let (mut own, _) = own_and_look();
        own.blur = 10;
        own.wall_blur = true;
        let mut preset = LookPreset::from_fence("Old", &own);
        preset.look.wall_blur = true;
        let mut l = Layout { fences: vec![own], look_presets: vec![preset], ..Layout::default() };
        l.fold_acrylic();
        assert!(l.fences[0].uses_wall_blur() && !l.fences[0].wall_blur);
        assert!(l.look_presets[0].look.uses_wall_blur());
        // A box without the old switch keeps its blur.
        let mut plain = Fence::default();
        plain.blur = 12;
        let mut l2 = Layout { fences: vec![plain], ..Layout::default() };
        l2.fold_acrylic();
        assert_eq!(l2.fences[0].blur, 12);
        // The built-in Acrylic look is at the maximum.
        let acrylic = builtin_look_presets().into_iter().find(|p| p.name == "Acrylic").unwrap();
        assert!(acrylic.look.uses_wall_blur());
    }

    #[test]
    fn newer_looks_read_on_light_and_dark_wallpapers() {
        let lum = |c: [f32; 3]| {
            let l = c.map(|v| if v / 255.0 <= 0.04045 { v / 255.0 / 12.92 } else { ((v / 255.0 + 0.055) / 1.055).powf(2.4) });
            0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
        };
        for name in &BUILTIN_LOOK_NAMES[14..] {
            let look = builtin_look_presets().into_iter().find(|p| p.name == *name).expect("look").look;
            // Text mode 1: the box's own (light) colour. 2: dark ink.
            let ink = if look.text_mode == 2 { [20.0; 3] } else { look.text_color.map(f32::from) };
            let a = look.alpha as f32 / 255.0;
            for wall in [0.0, 255.0] {
                let back = lum(look.color.map(|c| c as f32 * a + wall * (1.0 - a)));
                let (hi, lo) = (back.max(lum(ink)), back.min(lum(ink)));
                assert!((hi + 0.05) / (lo + 0.05) >= 4.0, "{name} over {wall}");
            }
        }
    }

    #[test]
    fn new_boxes_get_the_default_look() {
        let (own, look) = own_and_look();
        let mut l = Layout::default();
        let plain = l.with_default_look(own.clone());
        assert_eq!(plain.color, own.color);
        l.settings.default_look = Some(Box::new(look.clone()));
        let b = l.with_default_look(Fence { id: 9, name: "N".into(), ..Fence::default() });
        assert_eq!((b.color, b.alpha, b.corner), (look.color, look.alpha, look.corner));
        assert_eq!((b.id, b.name.as_str()), (9, "N"));
    }

    fn three_boxes(keep_icon: bool, keep_pos: bool) -> Layout {
        let (own, look) = own_and_look();
        let mut src = look;
        src.id = 1;
        src.name = "Source".into();
        let mut b = own.clone();
        b.id = 2;
        let mut c = own;
        c.id = 3;
        c.title_icon = String::new();
        Layout {
            settings: Settings { look_keep_title_icon: keep_icon, look_keep_title_pos: keep_pos, ..Settings::default() },
            fences: vec![b, src, c],
            ..Layout::default()
        }
    }

    /// "Apply this look to all boxes" follows the Settings "keep" options for every other box
    /// and leaves the source box as it is.
    #[test]
    fn apply_look_to_all_follows_the_keep_options() {
        let mut l = three_boxes(true, true);
        let before_src = json(&l.fences[1]);
        assert!(l.apply_look_to_all(1));
        assert_eq!(json(&l.fences[1]), before_src);
        let b = &l.fences[0];
        assert_eq!((b.title_icon.as_str(), b.title_pos, b.title_align, b.title_on_hover), ("♪", TitlePos::Top, 1, false));
        assert_eq!((b.corner, b.color, b.name.as_str()), (3.0, [200, 10, 10], "Work"));
        // A box with no symbol keeps having none.
        assert_eq!(l.fences[2].title_icon, "");
        assert_eq!(l.fences[2].color, [200, 10, 10]);

        let mut l = three_boxes(false, false);
        assert!(l.apply_look_to_all(1));
        for f in [&l.fences[0], &l.fences[2]] {
            assert_eq!((f.title_icon.as_str(), f.title_pos, f.title_align, f.title_on_hover), ("★", TitlePos::Bottom, 2, true));
        }

        let mut l = three_boxes(true, false);
        assert!(l.apply_look_to_all(1));
        assert_eq!((l.fences[0].title_icon.as_str(), l.fences[0].title_pos), ("♪", TitlePos::Bottom));
        let mut l = three_boxes(false, true);
        assert!(l.apply_look_to_all(1));
        assert_eq!((l.fences[0].title_icon.as_str(), l.fences[0].title_pos), ("★", TitlePos::Top));
    }

    /// An unknown box changes nothing (and says so, so nothing is saved).
    #[test]
    fn apply_look_to_all_unknown_box_changes_nothing() {
        let mut l = three_boxes(false, false);
        let before: Vec<_> = l.fences.iter().map(json).collect();
        assert!(!l.apply_look_to_all(99));
        let after: Vec<_> = l.fences.iter().map(json).collect();
        assert_eq!(before, after);
    }

    /// Layout files saved before 1.0.15 have no "keep" options: they load as off (the old
    /// behaviour), and once turned on they are saved and read back.
    #[test]
    fn keep_options_load_off_from_old_files_and_round_trip() {
        let old: Layout = serde_json::from_str(r#"{"version":3,"settings":{"language":0}}"#).expect("old layout");
        assert!(!old.settings.look_keep_title_icon);
        assert!(!old.settings.look_keep_title_pos);
        let l = Layout { settings: Settings { look_keep_title_icon: true, look_keep_title_pos: true, ..Settings::default() }, ..Layout::default() };
        let back: Layout = serde_json::from_str(&serde_json::to_string(&l).expect("save")).expect("load");
        assert!(back.settings.look_keep_title_icon);
        assert!(back.settings.look_keep_title_pos);
    }

    #[test]
    fn moves_and_follows() {
        let mut v = vec!['a', 'b', 'c', 'd'];
        assert!(move_item(&mut v, 0, 2));
        assert_eq!(v, vec!['b', 'c', 'a', 'd']);
        assert!(move_item(&mut v, 3, 0));
        assert_eq!(v, vec!['d', 'b', 'c', 'a']);
        assert!(!move_item(&mut v, 1, 1));
        assert!(!move_item(&mut v, 9, 0));
        assert!(move_item(&mut v, 0, 99));
        assert_eq!(v, vec!['b', 'c', 'a', 'd']);
        // The selected entry keeps pointing at the same tab.
        for from in 0..4 {
            for to in 0..4 {
                for sel in 0..4 {
                    let names = ['a', 'b', 'c', 'd'];
                    let mut w = names.to_vec();
                    move_item(&mut w, from, to);
                    assert_eq!(w[follow_index(sel, from, to)], names[sel]);
                }
            }
        }
    }

    #[test]
    fn box_without_own_rules_deserializes_to_none() {
        let f: Fence = serde_json::from_str(r#"{"id": 3, "name": "x"}"#).unwrap();
        assert!(f.categories.is_none());
        let def = default_categories();
        assert_eq!(f.rules(&def).len(), def.len());
        assert!(!serde_json::to_string(&f).unwrap().contains("categories"));
    }

    #[test]
    fn folder_box_with_auto_sort_becomes_kind_tabs() {
        let mut f = Fence { folder: Some("C://x".into()), auto_sort: true, ..Fence::default() };
        f.normalize_kind_tabs();
        assert!(!f.auto_sort && f.kind_tabs && f.rule_tabs());
        let mut c = Fence { auto_sort: true, ..Fence::default() };
        c.normalize_kind_tabs();
        assert!(c.auto_sort && !c.kind_tabs && c.rule_tabs());
        let g: Fence = serde_json::from_str(r#"{"id": 3}"#).unwrap();
        assert!(!g.kind_tabs && !g.rule_tabs());
    }
}

#[cfg(test)]
mod default_box_tests {
    use super::*;

    fn plain(id: u64) -> Fence {
        Fence { id, ..Fence::default() }
    }

    #[test]
    fn chosen_box_or_first_made() {
        let mut l = Layout::default();
        l.fences = vec![plain(7), plain(3), Fence { id: 2, folder: Some("C:/x".into()), ..Fence::default() }];
        assert_eq!(l.default_box_id(), Some(3), "first made = lowest id, folder boxes skipped");
        l.settings.default_box = Some(7);
        assert_eq!(l.default_box_id(), Some(7));
        l.settings.default_box = Some(99);
        assert_eq!(l.default_box_id(), Some(3), "a deleted choice falls back to the first box");
        assert!(!l.has_auto_box());
    }
}

#[cfg(test)]
mod look_option_tests {
    use super::*;

    #[test]
    fn square_corners_are_zero_radius() {
        assert_eq!(corner_radii(8.0, 0), [8.0; 4]);
        assert_eq!(corner_radii(8.0, 0b0001), [0.0, 8.0, 8.0, 8.0]);
        assert_eq!(corner_radii(8.0, 0b1010), [8.0, 0.0, 8.0, 0.0]);
        assert_eq!(corner_radii(99.0, 0b1111), [0.0; 4]);
        assert_eq!(corner_radii(f32::NAN, 0), [0.0; 4]);
    }

    #[test]
    fn night_runs_over_midnight() {
        let h = |x: u32| x * 3600;
        assert!(night_active(20 * 60, 7 * 60, h(23)));
        assert!(night_active(20 * 60, 7 * 60, h(3)));
        assert!(!night_active(20 * 60, 7 * 60, h(12)));
        assert!(night_active(20 * 60, 7 * 60, h(20)));
        assert!(!night_active(20 * 60, 7 * 60, h(7)));
        // A window inside one day, and equal times = never.
        assert!(night_active(60, 5 * 60, h(2)) && !night_active(60, 5 * 60, h(6)));
        assert!(!night_active(600, 600, h(10)));
    }

    #[test]
    fn next_switch_is_the_nearest_boundary() {
        let h = |x: u32| x * 3600;
        assert_eq!(night_next_switch(20 * 60, 7 * 60, h(12)), h(8));
        assert_eq!(night_next_switch(20 * 60, 7 * 60, h(23)), h(8));
        assert_eq!(night_next_switch(20 * 60, 7 * 60, h(6)), h(1));
        // Exactly on a boundary: the next one, never 0.
        assert_eq!(night_next_switch(20 * 60, 7 * 60, h(20)), h(11));
        assert!(night_next_switch(600, 600, h(10)) > 0);
    }

    #[test]
    fn old_layout_gets_default_looks() {
        let f: Fence = serde_json::from_str(r#"{"id": 3}"#).unwrap();
        assert!(!f.hover_glow && f.border_style == 0 && f.square_corners == 0 && f.night_dim == 0);
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!((s.night_from, s.night_to), (1200, 420));
    }
}

#[cfg(test)]
mod move_item_tests {
    use super::*;

    fn boxed(id: u64, auto: bool, items: &[&str]) -> Fence {
        let mut f = Fence::default();
        f.id = id;
        f.auto_sort = auto;
        f.tabs = vec![Tab { name: "Main".into(), items: items.iter().map(|s| s.to_string()).collect() }];
        f
    }

    #[test]
    fn leaves_plain_boxes_and_joins_target() {
        let mut l = Layout::default();
        l.fences = vec![boxed(1, false, &["C:\\a.txt"]), boxed(2, false, &[]), boxed(3, true, &["C:\\a.txt"])];
        l.move_item("c:\\A.TXT", 2, 0);
        assert!(l.fences[0].tabs[0].items.is_empty());
        assert_eq!(l.fences[1].tabs[0].items, vec!["c:\\A.TXT".to_string()]);
        // Auto-sort boxes keep their copy.
        assert_eq!(l.fences[2].tabs[0].items.len(), 1);
    }

    #[test]
    fn tab_is_clamped_and_main_tab_created() {
        let mut l = Layout::default();
        l.fences = vec![boxed(1, false, &[])];
        l.move_item("x", 1, 7);
        assert_eq!(l.fences[0].tabs[0].items, vec!["x".to_string()]);
        l.fences[0].tabs.clear();
        l.move_item("y", 1, 3);
        assert_eq!(l.fences[0].tabs.len(), 1);
        assert_eq!(l.fences[0].tabs[0].name, "Main");
        assert_eq!(l.fences[0].tabs[0].items, vec!["y".to_string()]);
    }

    #[test]
    fn unknown_target_only_removes() {
        let mut l = Layout::default();
        l.fences = vec![boxed(1, false, &["x"])];
        l.move_item("x", 99, 0);
        assert!(l.fences[0].tabs[0].items.is_empty());
    }
}

#[cfg(test)]
mod old_look_tests {
    use super::*;

    /// A look saved by an older version: only the fields that existed then.
    const OLD_PRESET: &str = r#"{"name":"Old","look":{"color":[10,20,30],"alpha":100,"blur":40,"texture":true,
        "wall_blur":true,"gradient":{"color2":[1,2,3],"alpha2":50,"angle":0},"hover_glow":true,"border_width":2.0}}"#;

    #[test]
    fn old_saved_look_loads_and_maps_every_changed_option() {
        let p: LookPreset = serde_json::from_str(OLD_PRESET).expect("old preset reads");
        let mut l = Layout { version: 3, look_presets: vec![p], ..Layout::default() };
        l.fold_acrylic();
        l.migrate_looks();
        let look = &l.look_presets[0].look;
        // The acrylic switch became the maximum Blur.
        assert!(look.uses_wall_blur() && !look.wall_blur);
        // The plain grain switch stays on and takes the default strength.
        assert!(look.texture);
        assert_eq!(look.texture_strength, Fence::default().texture_strength);
        // The fade followed no Opacity before: its strength is raised so it looks the same (50 at
        // opacity 100/255 becomes 128).
        assert_eq!(look.gradient.as_ref().map(|g| g.alpha2), Some(128));
        // Options that were already there are kept, new ones start from their defaults.
        assert!(look.hover_glow);
        assert_eq!((look.color, look.alpha, look.border_width), ([10, 20, 30], 100, 2.0));
        assert_eq!((look.text_mode, look.item_hover, look.caption_lines, look.name_alpha, look.blur_bright), (0, 0, 2, 100, 0));
        assert_eq!((look.blur_gray, look.caption_pos), (0, 0));
        assert!(look.border_gradient.is_none() && look.name_color.is_none());
        assert!(!look.gradient.as_ref().is_some_and(|g| g.wallpaper));
        assert!(look.sel_color.is_none() && look.border_hover_color.is_none() && look.day_look.is_none());
    }

    #[test]
    fn migration_clamps_odd_values_and_keeps_clear_or_solid_boxes() {
        let mut clear = Fence { alpha: 0, gradient: Some(Gradient { color2: [0; 3], alpha2: 80, angle: 0, wallpaper: false }), ..Fence::default() };
        clear.blur = 200;
        let solid = Fence { alpha: 255, gradient: Some(Gradient { color2: [0; 3], alpha2: 80, angle: 0, wallpaper: false }), ..Fence::default() };
        let mut l = Layout { fences: vec![clear, solid], ..Layout::default() };
        l.migrate_looks();
        assert_eq!(l.fences[0].blur, MAX_BLUR);
        assert_eq!(l.fences[0].gradient.as_ref().map(|g| g.alpha2), Some(80));
        assert_eq!(l.fences[1].gradient.as_ref().map(|g| g.alpha2), Some(80));
    }

    #[test]
    fn every_offered_look_exists_once_and_the_retired_ones_are_still_found() {
        let all = looks_in_group(0);
        let named: usize = LOOK_GROUPS.iter().map(|(_, n)| n.len()).sum();
        assert_eq!(all.len(), named, "a name in LOOK_GROUPS is not a built-in look");
        let mut once = all.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), all.len(), "a look is in two groups");
        assert_eq!((1..=LOOK_GROUPS.len()).flat_map(looks_in_group).collect::<Vec<_>>(), all);
        let retired: Vec<&str> = (0..BUILTIN_LOOK_NAMES.len()).filter(|i| !all.contains(i)).map(|i| BUILTIN_LOOK_NAMES[i]).collect();
        assert_eq!(retired, ["Solid dark", "Accent", "Paper", "Soft shadow", "Glow edge", "Dark card"]);
        for n in retired {
            assert!(Layout::default().find_look(n).is_some(), "{n}");
        }
    }

    #[test]
    fn night_look_keeps_an_edit_made_in_the_evening() {
        let a = Fence { id: 1, color: [9, 9, 9], ..Fence::default() };
        let mut l = Layout { fences: vec![a], ..Layout::default() };
        l.settings.night_look = Some("Solid dark".into());
        assert!(l.sync_night_look(true));
        l.fences[0].icon_size = 77; // the person changes the look in the evening
        assert!(l.sync_night_look(false));
        assert!(l.fences[0].day_look.is_none());
        assert_eq!(l.fences[0].icon_size, 77, "the evening edit survives the morning");
    }

    #[test]
    fn night_look_changed_in_the_evening_is_applied() {
        let a = Fence { id: 1, color: [9, 9, 9], ..Fence::default() };
        let mut l = Layout { fences: vec![a], ..Layout::default() };
        l.settings.night_look = Some("Solid dark".into());
        assert!(l.sync_night_look(true));
        l.settings.night_look = Some("Paper".into());
        let light = l.find_look("Paper");
        assert!(l.sync_night_look(true), "the new night look is put on");
        assert_eq!(l.fences[0].color, light.map(|p| p.color).unwrap_or_default());
        assert!(!l.sync_night_look(true), "and then nothing more");
        assert!(l.sync_night_look(false));
        assert_eq!(l.fences[0].color, [9, 9, 9], "the day look is still the original");
    }

    #[test]
    fn night_look_swaps_in_and_back() {
        let mut a = Fence { id: 1, name: "A".into(), color: [9, 9, 9], title_icon: "★".into(), ..Fence::default() };
        a.corner = 3.0;
        let mut l = Layout { fences: vec![a], ..Layout::default() };
        l.settings.night_look = Some("Solid dark".into());
        assert!(!l.sync_night_look(false), "by day nothing happens");
        assert!(l.sync_night_look(true));
        assert!(l.fences[0].day_look.is_some());
        assert_eq!(l.fences[0].title_icon, "★", "keeps its own title symbol");
        assert!(!l.sync_night_look(true), "already on");
        let dark = l.find_look("Solid dark").unwrap();
        assert_eq!(l.fences[0].color, dark.color);
        assert!(l.sync_night_look(false));
        assert!(l.fences[0].day_look.is_none());
        assert_eq!((l.fences[0].color, l.fences[0].corner), ([9, 9, 9], 3.0));
        assert_eq!(l.fences[0].name, "A");
        // Without a chosen look nothing is swapped, and an unknown name is ignored.
        l.settings.night_look = Some("No such look".into());
        assert!(!l.sync_night_look(true));
    }

    #[test]
    fn wallpaper_colour_is_asked_for_by_box_border_or_fade() {
        let mut f = Fence::default();
        assert!(!f.uses_wallpaper_colour());
        f.gradient = Some(Gradient::default());
        assert!(!f.uses_wallpaper_colour());
        f.gradient = Some(Gradient { wallpaper: true, ..Gradient::default() });
        assert!(f.uses_wallpaper_colour());
        let b = Fence { wallpaper_border: true, ..Fence::default() };
        assert!(b.uses_wallpaper_colour());
    }

    /// A fade saved before the fade could take the wallpaper's colour reads with that off.
    #[test]
    fn old_fade_has_no_wallpaper_colour() {
        let g: Gradient = serde_json::from_str(r#"{"color2":[1,2,3],"alpha2":50,"angle":1}"#).expect("old fade");
        assert!(!g.wallpaper);
        assert_eq!((g.color2, g.alpha2, g.angle), ([1, 2, 3], 50, 1));
    }
}

#[cfg(test)]
mod this_pc_tests {
    use super::*;

    #[test]
    fn only_the_switch_turns_sync_on() {
        assert!(!Settings::default().sync_onedrive);
        let mine = Settings::default();
        for from_sync in [false, true] {
            let mut other = Settings { sync_onedrive: true, low_priority: !mine.low_priority, ..Default::default() };
            other.keep_this_pcs_choices(&mine, from_sync);
            assert!(!other.sync_onedrive);
            assert_eq!(other.low_priority == mine.low_priority, from_sync);
        }
    }
}
