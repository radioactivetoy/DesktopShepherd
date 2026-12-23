//! Drawing one box (fence): background, title, tabs, icon grid. Used both by the box's own
//! window (interactive) and by the layout preview (scaled, read-only).

use crate::edge::{self, Edge};
use crate::icons::IconCache;
use crate::model::{tab_name_for, CategoryRule, DeskItem, Fence, SortKind, TabPos, TitlePos};
use egui::{self, text::LayoutJob, Align, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, Vec2};
use std::collections::HashMap;

pub const TITLE_STRIP: f32 = 26.0; // width of the vertical title strip / height of a top title
pub const TAB_STRIP: f32 = 26.0;
pub const ROLLED_HEIGHT: f32 = 30.0;

/// Fonts a box can use: the name shown in the menu and its file in the Windows Fonts folder.
/// Only the fonts boxes actually use are loaded (see `setup_style` in app.rs).
pub const FONTS: &[(&str, &str)] = &[
    ("Segoe UI", "segoeui.ttf"),
    ("Segoe UI Light", "segoeuil.ttf"),
    ("Segoe UI Semibold", "seguisb.ttf"),
    ("Bahnschrift", "bahnschrift.ttf"),
    ("Calibri", "calibri.ttf"),
    ("Arial", "arial.ttf"),
    ("Verdana", "verdana.ttf"),
    ("Tahoma", "tahoma.ttf"),
    ("Trebuchet MS", "trebuc.ttf"),
    ("Georgia", "georgia.ttf"),
    ("Consolas", "consola.ttf"),
    ("Segoe Print", "segoepr.ttf"),
];

/// Fonts already loaded into the drawing context. A box asking for one that isn't loaded yet
/// draws in the default font: egui must never be asked for a font it doesn't have.
static LOADED_FONTS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

pub fn set_loaded_fonts(names: &[String]) {
    if let Ok(mut l) = LOADED_FONTS.write() {
        *l = names.to_vec();
    }
}

/// The font family a box's text uses.
pub fn family(fence: &Fence) -> egui::FontFamily {
    if !fence.font.is_empty() && LOADED_FONTS.read().map(|l| l.iter().any(|n| *n == fence.font)).unwrap_or(false) {
        egui::FontFamily::Name(fence.font.as_str().into())
    } else {
        egui::FontFamily::Proportional
    }
}

/// How a box draws its icon captions.
#[derive(Clone)]
pub struct TextStyle {
    pub family: egui::FontFamily,
    pub color: Color32,
    pub shadow: bool,
    pub captions: bool,
    pub size: f32,
    pub backing: bool,
    pub zoom: bool,
    pub calm: bool,
    /// How an icon looks under the mouse (`Fence.item_hover`).
    pub hover: u8,
    /// Colour of the patch behind a selected icon (None = the usual veil).
    pub sel: Option<Color32>,
    /// Most lines of an icon's name.
    pub lines: usize,
    /// Opacity of the names, 0.2..1.
    pub name_alpha: f32,
    /// Names go to the right of the icon instead of under it.
    pub name_right: bool,
    /// Windows' preview pictures instead of icons (`Fence.previews`).
    pub previews: bool,
    /// The tone the icons are drawn in until hovered or selected (None = their own colours).
    pub icon_tint: Option<Color32>,
    /// A Games box with the store's name on each game's icon.
    pub store_labels: bool,
}

pub fn text_style(fence: &Fence) -> TextStyle {
    let [r, g, b] = ink_rgb(fence.name_color.unwrap_or(fence.text_color));
    TextStyle { family: family(fence), color: Color32::from_rgb(r, g, b), shadow: fence.text_shadow, captions: fence.show_captions, size: fence.caption_size, backing: fence.name_backing, zoom: fence.hover_zoom,
        calm: fence.calm_icons,
        hover: fence.item_hover,
        sel: fence.sel_color.map(|[r, g, b]| Color32::from_rgba_unmultiplied(r, g, b, 120)),
        lines: fence.caption_lines.clamp(1, 3) as usize,
        name_alpha: (fence.name_alpha.clamp(20, 100) as f32) / 100.0,
        name_right: fence.caption_pos == 1,
        previews: fence.previews,
        icon_tint: icon_tint(fence),
        store_labels: fence.games.as_ref().is_some_and(|g| g.labels),
    }
}

/// The tone of the box's tinted icons (`Fence.icon_tint`); the shader multiplies each icon's
/// brightness by it, so white gives plain grey.
pub fn icon_tint(fence: &Fence) -> Option<Color32> {
    let own = |rgb| {
        let [r, g, b] = crate::ink::night_rgb(rgb);
        Color32::from_rgb(r, g, b)
    };
    match fence.icon_tint {
        1 => Some(Color32::WHITE),
        2 => Some(own(fence.icon_tint_color)),
        // Lifted a third of the way to white: the intense shade alone leaves icons murky.
        // Grey while the wallpaper's colour is not known yet.
        3 => Some(fence.wall_rgb.map_or(Color32::WHITE, |rgb| {
            let v = vivid(rgb);
            own([v.r(), v.g(), v.b()].map(|c| c + (255 - c) / 3))
        })),
        _ => None,
    }
}

/// Added to a picture's u texture coordinate to have the pixel shader draw it tinted (egui.hlsl).
pub const TINT_UV: f32 = 16.0;

/// A plain colour as the shader would tint it (for drawings that are not pictures).
pub fn tinted(c: Color32, tone: Option<Color32>) -> Color32 {
    let Some(tone) = tone else { return c };
    let l = 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
    let f = |t: u8| (l * t as f32 / 255.0).round() as u8;
    Color32::from_rgba_premultiplied(f(tone.r()), f(tone.g()), f(tone.b()), c.a())
}

/// The vertex colour of a tinted icon: the tone, with the icon's dimming (calm, hidden) on top.
fn mul_colour(a: Color32, b: Color32) -> Color32 {
    let m = |x: u8, y: u8| ((x as u16 * y as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

/// Draws an icon's picture. `dim` is the calm / hidden fading. With a tone the icon is tinted, and
/// gets its own colours back (in a short fade) while `full` (under the mouse, or selected).
#[allow(clippy::too_many_arguments)]
pub fn paint_icon(painter: &egui::Painter, tex: egui::TextureId, rect: Rect, dim: Color32, tone: Option<Color32>, full: bool, key: &str) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let Some(tone) = tone else {
        painter.image(tex, rect, uv, dim);
        return;
    };
    // Asks for frames only while the fade runs.
    let k = painter.ctx().animate_bool_with_time(egui::Id::new(("icon-tint", key)), full, 0.12);
    if k < 1.0 {
        painter.image(tex, rect, uv.translate(Vec2::new(TINT_UV, 0.0)), mul_colour(tone, dim));
    }
    if k > 0.0 {
        painter.image(tex, rect, uv, dim.gamma_multiply(k));
    }
}

/// The patch behind an icon or row that is selected or under the mouse (`highlight` is 50 for a
/// selected one, 22 for one under the mouse, 0 for neither), in the box's chosen style.
pub fn paint_highlight(painter: &egui::Painter, rect: Rect, radius: u8, scale: f32, highlight: u8, style: &TextStyle, selected: bool) {
    if highlight == 0 {
        return;
    }
    let cr = CornerRadius::same(radius);
    let veil = if crate::ink::is_dark() { Color32::from_black_alpha(highlight) } else { Color32::from_white_alpha(highlight) };
    if selected {
        painter.rect_filled(rect, cr, style.sel.unwrap_or(veil));
        return;
    }
    match style.hover {
        1 => {
            let y = rect.max.y - 1.5 * scale;
            painter.line_segment([Pos2::new(rect.min.x + 6.0 * scale, y), Pos2::new(rect.max.x - 6.0 * scale, y)], Stroke::new(1.5 * scale, crate::ink::soft()));
        }
        2 => {
            painter.rect_stroke(rect, cr, Stroke::new(1.0 * scale, crate::ink::soft().gamma_multiply(0.7)), egui::StrokeKind::Inside);
        }
        3 => {}
        _ => {
            painter.rect_filled(rect, cr, veil);
        }
    }
}

/// Everything about the desktop a box needs to draw itself.
pub struct DeskState<'a> {
    pub items: &'a HashMap<String, DeskItem>,
    /// Paths held by boxes that are not auto-sort (lower-case), for the auto-sort box.
    pub claimed: &'a std::collections::HashSet<String>,
    pub spacing: (f32, f32),
    pub rules: &'a [CategoryRule],
    pub open_counts: &'a HashMap<String, u32>,
    /// Changes whenever anything `visible_tabs` reads changes (scan result, which items the
    /// boxes hold, the rules; once a minute while an age rule exists). See `tabs_key`.
    pub rev: u64,
}

/// Sorts items the way the original's menu offers (0x180223170): name, size, type, date
/// modified, times opened; ascending by default (sort_upper = 1 in the constructor 0x180197810).
pub fn sort_items(v: &mut [DeskItem], sort: SortKind, open_counts: &HashMap<String, u32>) {
    // Keys are built once per item (not inside the comparator, which would lower-case names
    // over and over).
    let name = |a: &DeskItem| a.name.to_lowercase();
    match sort {
        SortKind::Manual => {}
        SortKind::Name => v.sort_by_cached_key(name),
        SortKind::Size => v.sort_by_cached_key(|a| (a.is_dir, a.size, name(a))),
        SortKind::Type => v.sort_by_cached_key(|a| (!a.is_dir, a.ext.clone(), name(a))),
        SortKind::Modified => v.sort_by_cached_key(|a| (std::cmp::Reverse(a.modified), name(a))),
        SortKind::OpenCount => v.sort_by_cached_key(|a| (std::cmp::Reverse(open_counts.get(&a.path.to_lowercase()).copied().unwrap_or(0)), name(a))),
    }
}

/// Sorts one tab's items: by the rule's own order when it has one (name A to Z, newest first,
/// biggest first, type A to Z; `sort_reverse` turns it round), else like the box.
pub fn sort_for_rule(v: &mut [DeskItem], rule: Option<&crate::model::CategoryRule>, box_sort: SortKind, open_counts: &HashMap<String, u32>) {
    match rule.filter(|r| (1..=4).contains(&r.sort)) {
        Some(r) => {
            let kind = match r.sort {
                1 => SortKind::Name,
                2 => SortKind::Modified,
                3 => SortKind::Size,
                _ => SortKind::Type,
            };
            sort_items(v, kind, open_counts);
            if kind == SortKind::Size {
                v.reverse(); // sort_items puts the smallest first; the rule's natural order is biggest first
            }
            if r.sort_reverse {
                v.reverse();
            }
        }
        None => sort_items(v, box_sort, open_counts),
    }
}

/// A fingerprint of everything `visible_tabs` depends on for this box, to tell whether a
/// result kept from an earlier frame is still right.
pub fn tabs_key(fence: &Fence, desk: &DeskState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (desk.rev, std::mem::discriminant(&fence.sort), fence.sort_reverse, fence.auto_sort, fence.kind_tabs, &fence.folder, &fence.browse).hash(&mut h);
    // Groups: which kind, and for date groups the day (they roll over at midnight).
    let g = crate::fence_layout::grouping(fence);
    g.hash(&mut h);
    if g == crate::fence_layout::GROUP_DATE {
        crate::fence_layout::today().hash(&mut h);
    }
    if fence.sort == SortKind::OpenCount {
        // Order-independent sum over the counts.
        let mut sum: u64 = 0;
        for (k, v) in desk.open_counts.iter() {
            let mut eh = std::collections::hash_map::DefaultHasher::new();
            (k, v).hash(&mut eh);
            sum = sum.wrapping_add(eh.finish());
        }
        (sum, desk.open_counts.len()).hash(&mut h);
    }
    if let Some(sm) = &fence.smart {
        (&sm.root, sm.depth).hash(&mut h);
    }
    // (A Games box also hashes its own tabs, the programs added by hand, just below.)
    fence.games.hash(&mut h);
    if fence.folder.is_none() && !fence.auto_sort && fence.smart.is_none() {
        for t in &fence.tabs {
            (&t.name, &t.items).hash(&mut h);
        }
    } else if fence.rule_tabs() {
        if let Some(rs) = &fence.categories {
            for r in rs {
                (&r.name, &r.exts, &r.pattern, r.days, &r.target, r.min_mb, r.max_mb, r.kind, r.sort, r.sort_reverse).hash(&mut h);
            }
        }
    }
    h.finish()
}

/// Splits `items` into tabs by the box's tab rules (rules in order, then Folders, then Other),
/// each sorted with the box's sort (Manual counts as Name). No items: one empty tab `empty_name`.
fn group_by_rules(fence: &Fence, desk: &DeskState, items: Vec<DeskItem>, empty_name: String) -> Vec<(String, Vec<DeskItem>)> {
    let rules = fence.rules(desk.rules);
    let mut by_tab: HashMap<String, Vec<DeskItem>> = HashMap::new();
    for it in items {
        by_tab.entry(tab_name_for(&it, rules)).or_default().push(it);
    }
    let mut order: Vec<String> = rules.iter().map(|r| r.name.clone()).collect();
    order.push("Folders".into());
    order.push("Other".into());
    let sort = if fence.sort == SortKind::Manual { SortKind::Name } else { fence.sort };
    let mut tabs = Vec::new();
    for name in order {
        if let Some(mut v) = by_tab.remove(&name) {
            sort_for_rule(&mut v, rules.iter().find(|r| r.name == name), sort, desk.open_counts);
            tabs.push((name, v));
        }
    }
    if tabs.is_empty() {
        tabs.push((empty_name, vec![]));
    }
    tabs
}

/// The tabs as shown: names and the items in each, already filtered, sorted and, when the box
/// groups its items (Group by), in group order (inside a group the sort still applies).
pub fn visible_tabs(fence: &Fence, desk: &DeskState) -> Vec<(String, Vec<DeskItem>)> {
    let mut tabs = visible_tabs_plain(fence, desk);
    // Reverse order: turn every tab round before grouping, so the groups keep their own order
    // and the items inside each group come out reversed. (Manual order has nothing to turn,
    // except where an auto-sort / folder / smart box sorts by name on its own.)
    if fence.sort_reverse && (fence.sort != SortKind::Manual || fence.rule_tabs() || fence.folder.is_some()) {
        for (_, v) in tabs.iter_mut() {
            v.reverse();
        }
    }
    let g = crate::fence_layout::grouping(fence);
    if g != crate::fence_layout::GROUP_NONE {
        let (rules, today) = (fence.rules(desk.rules), crate::fence_layout::today());
        for (_, v) in tabs.iter_mut() {
            crate::fence_layout::group_order(g, v, rules, today);
        }
    }
    tabs
}

/// The tabs of a Games box: All (the stores' games and the programs added by hand), one tab per
/// store that has games, and "Added by me" for the programs the person dropped on the box.
fn games_tabs(fence: &Fence, spec: &crate::model::GamesSpec, desk: &DeskState) -> Vec<(String, Vec<DeskItem>)> {
    use crate::games::{is_game_path, store_of};
    let sort = if fence.sort == SortKind::Manual { SortKind::Name } else { fence.sort };
    let found: Vec<DeskItem> = desk
        .items
        .values()
        .filter(|it| is_game_path(&it.path) && store_of(&it.path).is_some_and(|s| spec.has_store(s)) && !spec.hidden.iter().any(|h| h.eq_ignore_ascii_case(&it.path)))
        .cloned()
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut mine: Vec<DeskItem> = fence.tabs.iter().flat_map(|t| t.items.iter()).filter_map(|p| {
        let k = p.to_lowercase();
        if seen.insert(k.clone()) { desk.items.get(&k).cloned() } else { None }
    }).collect();
    let mut tabs = Vec::new();
    let mut all: Vec<DeskItem> = found.iter().chain(mine.iter()).cloned().collect();
    sort_items(&mut all, sort, desk.open_counts);
    tabs.push((crate::i18n::t("All").to_string(), all));
    for store in crate::games::STORES {
        let mut v: Vec<DeskItem> = found.iter().filter(|it| store_of(&it.path) == Some(store)).cloned().collect();
        if !v.is_empty() {
            sort_items(&mut v, sort, desk.open_counts);
            tabs.push((store.short().to_string(), v));
        }
    }
    if !mine.is_empty() {
        sort_items(&mut mine, sort, desk.open_counts);
        tabs.push((crate::i18n::t("Added by me").to_string(), mine));
    }
    tabs
}

fn visible_tabs_plain(fence: &Fence, desk: &DeskState) -> Vec<(String, Vec<DeskItem>)> {
    if let Some(spec) = &fence.games {
        return games_tabs(fence, spec, desk);
    }
    if let Some(sm) = &fence.smart {
        // A smart box: what lies under its folder and is taken by one of its searches (tab rules).
        let root = sm.root.trim_end_matches(['\\', '/']).to_lowercase();
        let prefix_a = format!("{root}\\");
        let prefix_b = format!("{root}/");
        let rules = fence.rules(desk.rules);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut by_tab: Vec<Vec<DeskItem>> = vec![Vec::new(); rules.len()];
        for it in desk.items.values() {
            let pl = it.path.to_lowercase();
            if !(pl.starts_with(&prefix_a) || pl.starts_with(&prefix_b)) {
                continue;
            }
            // Every search that takes the file shows it (a fresh big file is in both tabs).
            for i in crate::model::rules_matching(it, rules, now) {
                by_tab[i].push(it.clone());
            }
        }
        let sort = if fence.sort == SortKind::Manual { SortKind::Modified } else { fence.sort };
        let mut tabs = Vec::new();
        for (r, mut v) in rules.iter().zip(by_tab) {
            sort_for_rule(&mut v, Some(r), sort, desk.open_counts);
            tabs.push((r.name.clone(), v));
        }
        if tabs.is_empty() {
            tabs.push((fence.name.clone(), vec![]));
        }
        return tabs;
    }
    if let Some(dir) = fence.shown_folder() {
        // A folder box: whatever is in the folder (or the subfolder opened in it) right now.
        let dir_l = dir.trim_end_matches(['\\', '/']).to_lowercase();
        let mut v: Vec<DeskItem> = desk
            .items
            .values()
            .filter(|it| std::path::Path::new(&it.path).parent().map(|p| p.to_string_lossy().to_lowercase() == dir_l).unwrap_or(false))
            .cloned()
            .collect();
        let name = std::path::Path::new(dir).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dir.clone());
        if fence.kind_tabs {
            return group_by_rules(fence, desk, v, name);
        }
        let sort = if fence.sort == SortKind::Manual { SortKind::Name } else { fence.sort };
        sort_items(&mut v, sort, desk.open_counts);
        return vec![(name, v)];
    }
    if fence.auto_sort {
        let v: Vec<DeskItem> = desk.items.iter().filter(|(key, it)| !desk.claimed.contains(*key) && it.on_desktop).map(|(_, it)| it.clone()).collect();
        return group_by_rules(fence, desk, v, "Desktop".to_string());
    }
    fence
        .tabs
        .iter()
        .map(|t| {
            // Each file once, even if the layout lists it twice (see dedupe_items in app.rs).
            let mut seen = std::collections::HashSet::new();
            let mut v: Vec<DeskItem> = t
                .items
                .iter()
                .filter_map(|p| {
                    let k = p.to_lowercase();
                    if seen.insert(k.clone()) { desk.items.get(&k).cloned() } else { None }
                })
                .collect();
            sort_items(&mut v, fence.sort, desk.open_counts);
            (t.name.clone(), v)
        })
        .collect()
}
pub fn cell_size(fence: &Fence, spacing: (f32, f32)) -> Vec2 {
    let icon = fence.icon_size as f32;
    // Horizontal pitch = the box's own spacing, or Windows desktop icon spacing (75 px by
    // default); vertical pitch fits the icon plus the lines of caption (two by default) (≈100 px at 48 px icons
    // and 12 pt text, measured on the original's layout picture), or just the icon without captions.
    if fence.show_captions && fence.caption_pos == 1 {
        // Name to the right of the icon: a wide, low cell.
        let x = if fence.icon_spacing > 0.0 { fence.icon_spacing.max(icon + 60.0) } else { (spacing.0 * 2.0).max(icon + 110.0) };
        let y = (icon + 16.0).max(fence.caption_lines.clamp(1, 3) as f32 * fence.caption_size * 1.3 + 16.0);
        return Vec2::new(x, y);
    }
    let x = if fence.icon_spacing > 0.0 { fence.icon_spacing.max(icon + 8.0) } else { spacing.0.max(icon + 20.0) };
    let y = if fence.show_captions { icon + 28.0 + fence.caption_lines.clamp(1, 3) as f32 * fence.caption_size } else { icon + 16.0 };
    Vec2::new(x, y)
}

/// Areas of a box: where title, tabs and content go.
pub struct FenceAreas {
    pub title: Rect,
    pub tabs: Option<Rect>,
    pub content: Rect,
}

/// Tabs share the title row (option, top title, top tabs, several tabs).
pub fn tabs_in_title_row(fence: &Fence, tab_count: usize) -> bool {
    fence.tabs_in_title && fence.title_pos == TitlePos::Top && fence.tab_pos == TabPos::Top && tab_count > 1
}

pub fn areas(fence: &Fence, rect: Rect, tab_count: usize, scale: f32) -> FenceAreas {
    areas_x(fence, fence.expanded, rect, tab_count, scale)
}

/// `areas` for a box shown open (or rolled up) regardless of its saved `expanded` flag (hover-open).
pub fn areas_x(fence: &Fence, expanded: bool, rect: Rect, tab_count: usize, scale: f32) -> FenceAreas {
    let ts = TITLE_STRIP * scale;
    let tb = TAB_STRIP * scale;
    if !expanded {
        return FenceAreas { title: rect, tabs: None, content: Rect::NOTHING };
    }
    let (title, mut rest) = match fence.title_pos {
        TitlePos::Left => (
            Rect::from_min_max(rect.min, Pos2::new(rect.min.x + ts, rect.max.y)),
            Rect::from_min_max(Pos2::new(rect.min.x + ts, rect.min.y), rect.max),
        ),
        TitlePos::Top => (
            Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + ts)),
            Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + ts), rect.max),
        ),
        TitlePos::Bottom => (
            Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - ts), rect.max),
            Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.max.y - ts)),
        ),
        TitlePos::Hidden => {
            // A thin grab strip at the top (no text).
            let g = 10.0 * scale;
            (Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + g)), Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + g), rect.max))
        }
    };
    let tabs = if tabs_in_title_row(fence, tab_count) {
        Some(title)
    } else if tab_count > 1 {
        Some(match fence.tab_pos {
            TabPos::Right => {
                let r = Rect::from_min_max(Pos2::new(rest.max.x - tb, rest.min.y), rest.max);
                rest.max.x -= tb;
                r
            }
            TabPos::Top => {
                let r = Rect::from_min_max(rest.min, Pos2::new(rest.max.x, rest.min.y + tb));
                rest.min.y += tb;
                r
            }
        })
    } else {
        None
    };
    FenceAreas { title, tabs, content: rest.shrink(4.0 * scale) }
}

pub fn paint_background(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32) {
    paint_background_h(painter, fence, rect, scale, false)
}

/// `paint_background` with the mouse-over state (for the accent border and the hover lift).
pub fn paint_background_h(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32, hover: bool) {
    let [r, g, b] = crate::ink::night_rgb(fence.color);
    let fill = Color32::from_rgba_unmultiplied(r, g, b, crate::ink::night_alpha(fence.alpha));
    painter.rect_filled(rect, corner_cr(fence, scale, 0.0), fill);
    paint_body_overlays(painter, fence, rect, scale);
    paint_border(painter, fence, rect, scale, hover);
    if fence.raised {
        paint_raised(painter, rect.shrink(0.5 * scale), scaled_radii(fence, scale), scale);
    }
}

/// The corner radii of a box in drawing units (points x `scale`), top left, top right, bottom
/// right, bottom left; square corners are 0. The one place that turns the box's corner setting into
/// what is painted.
pub fn scaled_radii(fence: &Fence, scale: f32) -> [f32; 4] {
    fence.corner_radii().map(|r| r * scale)
}

/// egui corner radii for the box's rectangle shrunk by `inset` (drawing units): each corner's
/// radius less the inset, square corners staying square.
pub fn corner_cr(fence: &Fence, scale: f32, inset: f32) -> CornerRadius {
    let [nw, ne, se, sw] = scaled_radii(fence, scale).map(|r| (r - inset).round().clamp(0.0, 40.0) as u8);
    CornerRadius { nw, ne, se, sw }
}

/// The box's border line in the chosen style (solid, dashed, dotted, double), following the
/// rounded corners, preceded by the hover glow and followed by the mouse light when they are on.
pub fn paint_border(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32, hover: bool) {
    paint_hover_glow(painter, fence, rect, scale, hover);
    paint_border_line(painter, fence, rect, scale, hover);
    paint_mouse_light(painter, fence, rect, scale, hover);
}

fn paint_border_line(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32, hover: bool) {
    let stroke = border_stroke_h(fence, scale, hover);
    if stroke.width <= 0.0 {
        return;
    }
    let w = stroke.width;
    // A border that fades from one colour to another (solid style; not with the accent edge).
    if let (0, Some(c2)) = (fence.border_style, fence.border_gradient) {
        if fence.accent_border == 0 {
            paint_gradient_border(painter, fence, rect, scale, w, stroke.color, c2);
            return;
        }
    }
    let radii = scaled_radii(fence, scale);
    let line = |rect: Rect, radii: [f32; 4], width: f32| {
        let color = edge::floats(stroke.color);
        edge::paint(painter, rect, Edge { kind: edge::Kind::Border { width }, radii, color, color2: color });
    };
    match fence.border_style {
        4 => paint_glass_edge(painter, fence, rect, scale, w, stroke.color),
        1 | 2 => {
            // A closed path along the middle of the line (the stroke sits inside the edge).
            let path_rect = rect.shrink(w / 2.0);
            let radii = scaled_radii(fence, scale).map(|r| if r > 0.0 { (r - w / 2.0).max(0.01) } else { 0.0 });
            let mut pts = rounded_points(path_rect, radii, 10);
            pts.dedup_by(|a, b| (*a - *b).length() < 0.01);
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }
            if fence.border_style == 1 {
                let (dash, gap) = ((w * 3.0).max(5.0 * scale), (w * 2.0).max(3.5 * scale));
                painter.extend(egui::Shape::dashed_line(&pts, stroke, dash, gap));
            } else {
                let (radius, spacing) = ((w / 2.0).max(0.8 * scale), (w * 2.6).max(3.2 * scale));
                painter.extend(egui::Shape::dotted_line(&pts, stroke.color, spacing, radius));
            }
        }
        3 => {
            // Two thin lines with a little gap: the outer on the edge, the inner inside it.
            let t = (w * 0.4).max(scale);
            let gap = (t * 1.2).max(1.5 * scale);
            line(rect, radii, t);
            let inset = t + gap;
            line(rect.shrink(inset), radii.map(|r| (r - inset).max(0.0)), t);
        }
        _ => line(rect, radii, w),
    }
}

/// The solid border with its colour running from `c1` (top left) to `c2` (bottom right), keeping
/// `c1`'s opacity.
fn paint_gradient_border(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32, width: f32, c1: Color32, c2: [u8; 3]) {
    let a = c1.to_srgba_unmultiplied()[3];
    let color2 = edge::floats(Color32::from_rgba_unmultiplied(c2[0], c2[1], c2[2], a));
    edge::paint(painter, rect, Edge { kind: edge::Kind::Border { width }, radii: scaled_radii(fence, scale), color: edge::floats(c1), color2 });
}

/// The "glass" edge, drawn like the cut edge of a pane of crystal: a clear hairline on the very
/// outside (so the line keeps a smooth edge), a thin bright specular line just inside
/// it, and a short soft glow that fades into the glass. The light comes from the top left, with a
/// weaker reflection from the bottom right; how bright a point is depends on which way the edge
/// faces there (so corners catch the light as a curve, not as a straight gradient), and a faint
/// minimum keeps the whole outline visible. No dark outline: it read as a black border on light
/// wallpapers. Nothing moves in it, so nothing repaints for it.
fn paint_glass_edge(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32, width: f32, base: Color32) {
    // Light colours only: the border colour pushed almost to white.
    let [cr, cg, cb, ca] = base.to_srgba_unmultiplied();
    let mix = |c: u8| (c as f32 + (255.0 - c as f32) * 0.92).round() / 255.0;
    let strength = (ca as f32 / 255.0).clamp(0.6, 1.0);
    let kind = edge::Kind::Glass { hair: 1.3 * scale, rim: width.clamp(1.2 * scale, 1.8 * scale), band: 4.0 * scale };
    edge::paint(painter, rect, Edge { kind, radii: scaled_radii(fence, scale), color: [mix(cr), mix(cg), mix(cb), strength], color2: [0.0; 4] });
}

/// A soft glow just inside the border while the mouse is over the box (`Fence.hover_glow`), in
/// the box's accent colour, fading in and out over about 150 ms. egui repaints the box only while
/// the fade runs.
pub fn paint_hover_glow(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32, hover: bool) {
    if !fence.hover_glow {
        return;
    }
    let k = painter.ctx().animate_bool_with_time(egui::Id::new(("hover-glow", fence.id)), hover, 0.15);
    if k <= 0.0 {
        return;
    }
    let [r, g, b, _] = edge::floats(crate::ink::accent_or(crate::app::accent()));
    let kind = edge::Kind::Glow { width: 12.0 * scale };
    edge::paint(painter, rect, Edge { kind, radii: scaled_radii(fence, scale), color: [r, g, b, 150.0 / 255.0 * k], color2: [0.0; 4] });
}

/// The border lights up around the mouse pointer (`Fence.mouse_light`), fading out over about
/// 150 ms once the mouse has left. A mouse move over a box redraws it anyway, so this adds no
/// repaints beyond the fade.
fn paint_mouse_light(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32, hover: bool) {
    if !fence.mouse_light {
        return;
    }
    let ctx = painter.ctx();
    // (per window: a preview of the same box elsewhere has a fade of its own)
    let id = egui::Id::new(("mouse-light", fence.id, ctx.viewport_id()));
    let now = if hover { ctx.input(|i| i.pointer.latest_pos()) } else { None };
    if let Some(p) = now {
        ctx.data_mut(|d| d.insert_temp(id, p));
    }
    let k = ctx.animate_bool_with_time(id, now.is_some(), 0.15);
    if k <= 0.0 {
        return;
    }
    // While fading out, where the mouse was last.
    let Some(at) = now.or_else(|| ctx.data(|d| d.get_temp::<Pos2>(id))) else { return };
    let accented = fence.accent_border == 1 || (fence.accent_border == 2 && hover);
    // The border's colour, well on the way to white.
    let color = crate::ink::night_rgb(border_rgb(fence, accented).map(|v| v + ((255 - v) as f32 * 0.6) as u8));
    let [r, g, b] = color.map(|v| v as f32 / 255.0);
    let kind = edge::Kind::Light { width: fence.border_width.max(1.5) * scale, at, radius: 120.0 * scale };
    edge::paint(painter, rect, Edge { kind, radii: scaled_radii(fence, scale), color: [r, g, b, k], color2: [0.0; 4] });
}

/// The border's colour without its opacity: Windows' accent when `accented`, a strong shade of
/// the wallpaper's when the border takes its colour from it, else the box's own.
fn border_rgb(fence: &Fence, accented: bool) -> [u8; 3] {
    let [r, g, b, _] = match (fence.wallpaper_border, fence.wall_rgb) {
        (true, Some(rgb)) => vivid(rgb).to_array(),
        _ if accented => crate::app::accent().to_array(),
        _ => fence.border_color,
    };
    [r, g, b]
}

/// The box's tint colour over what is behind it (used above the program's own blurred wallpaper;
/// otherwise Windows draws the tint under the box). It is the tint the box pass worked out for this
/// box (`ink::tint`: the wallpaper's colour when chosen, the night look), plus the acrylic
/// brightness: a veil of black (darker) or white (lighter) between the wallpaper and the tint.
pub fn paint_tint(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32) {
    let [r, g, b, a] = crate::ink::tint();
    let cr = corner_cr(fence, scale, 0.0);
    let k = fence.blur_bright.clamp(-100, 100) as i32;
    if k != 0 {
        let veil = if k < 0 { Color32::from_black_alpha((-k * 2) as u8) } else { Color32::from_white_alpha((k * 2 * 3 / 4) as u8) };
        painter.rect_filled(rect, cr, veil);
    }
    painter.rect_filled(rect, cr, Color32::from_rgba_unmultiplied(r, g, b, a));
}

/// The optional colour fade and acrylic noise over the box body (on top of the glass tint).
pub fn paint_body_overlays(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32) {
    if let Some(g) = &fence.gradient {
        let pts = rounded_points(rect, scaled_radii(fence, scale), 8);
        // The fade's colour: its own, or the wallpaper's main colour behind the box when asked.
        let c2 = crate::ink::night_rgb(match (g.wallpaper, fence.wall_rgb) {
            (true, Some(rgb)) => rgb,
            _ => g.color2,
        });
        let t_at = |p: Pos2| {
            let u = ((p.x - rect.min.x) / rect.width().max(1.0)).clamp(0.0, 1.0);
            let v = ((p.y - rect.min.y) / rect.height().max(1.0)).clamp(0.0, 1.0);
            match g.angle {
                1 => u,
                2 => (u + v) / 2.0,
                _ => v,
            }
        };
        // The fade follows the box's Opacity (at 0 % the box is clear glass and shows no fade).
        let k = fence.alpha as f32 / 255.0;
        let col = |p: Pos2| Color32::from_rgba_unmultiplied(c2[0], c2[1], c2[2], (g.alpha2 as f32 * k * t_at(p)).round().clamp(0.0, 255.0) as u8);
        let mut mesh = egui::Mesh::default();
        let c = rect.center();
        mesh.colored_vertex(c, col(c));
        for p in &pts {
            mesh.colored_vertex(*p, col(*p));
        }
        let n = pts.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
    if fence.texture {
        // Fainter on a see-through box (the backdrop's own texture shows there), full on a solid one.
        let k = 0.5 + 0.5 * (fence.alpha as f32 / 255.0);
        let [tr, tg, tb, _] = crate::ink::tint();
        paint_noise(painter, rect.shrink(1.0 * scale), (fence.texture_strength.min(100) as f32 * k).round() as u8, [tr, tg, tb]);
    }
    paint_inner_glow(painter, fence, rect, scale);
}

/// The inner light or shadow to draw, if any: its colour, how far in it reaches (points) and how
/// strong it is at the edge (0..1). The light has its own colour or else the border's.
fn inner_glow_look(mode: u8, own: Option<[u8; 3]>, border: [u8; 3], size: u8, strength: u8) -> Option<([u8; 3], f32, f32)> {
    let color = match mode {
        1 => own.unwrap_or(border),
        2 => [0, 0, 0],
        _ => return None,
    };
    let k = strength.min(100) as f32 / 100.0;
    (k > 0.0).then_some((color, 2.0 + size.min(100) as f32 * 0.48, k * 0.85))
}

/// The box's inner glow or inner shadow, over its background and under everything on it.
fn paint_inner_glow(painter: &egui::Painter, fence: &Fence, rect: Rect, scale: f32) {
    let border = border_rgb(fence, fence.accent_border == 1);
    let Some((color, width, alpha)) = inner_glow_look(fence.inner_glow, fence.inner_glow_color, border, fence.inner_glow_size, fence.inner_glow_strength) else { return };
    let [r, g, b] = crate::ink::night_rgb(color).map(|v| v as f32 / 255.0);
    // A light in the border's own colour follows a border that runs from one colour to another.
    let second = match (fence.inner_glow, fence.inner_glow_color, fence.border_style, fence.accent_border) {
        (1, None, 0, 0) => fence.border_gradient,
        _ => None,
    };
    let [r2, g2, b2] = second.map(|c| crate::ink::night_rgb(c).map(|v| v as f32 / 255.0)).unwrap_or([r, g, b]);
    let kind = edge::Kind::Inner { width: width * scale };
    edge::paint(painter, rect, Edge { kind, radii: scaled_radii(fence, scale), color: [r, g, b, alpha], color2: [r2, g2, b2, alpha] });
}

#[cfg(test)]
mod inner_glow_tests {
    use super::inner_glow_look;

    #[test]
    fn colour_reach_and_strength_of_the_inner_glow() {
        assert_eq!(inner_glow_look(0, None, [1, 2, 3], 40, 50), None);
        assert_eq!(inner_glow_look(1, None, [1, 2, 3], 0, 100), Some(([1, 2, 3], 2.0, 0.85)));
        assert_eq!(inner_glow_look(1, Some([9, 9, 9]), [1, 2, 3], 100, 100), Some(([9, 9, 9], 50.0, 0.85)));
        assert_eq!(inner_glow_look(2, Some([9, 9, 9]), [1, 2, 3], 0, 100), Some(([0, 0, 0], 2.0, 0.85)));
        assert_eq!(inner_glow_look(2, None, [1, 2, 3], 40, 0), None);
    }
}

/// Side of the noise tile in pixels.
const NOISE: usize = 128;

/// The noise picture: fine monochrome grain like Windows' acrylic. Each texel is a soft (bell-shaped)
/// amount of white or black, so most texels are nearly invisible and a few stand out a little: this
/// reads as fine film grain, where one fixed strength for every texel read as coarse salt and pepper.
/// White and black are equally likely, so the box's overall colour does not change. This is the
/// strongest version (about 1-2 % on average, never more than 4 %); `paint_noise` scales it down.
fn noise_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("acrylic-noise-v3");
    if let Some(h) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return h;
    }
    let mut s: u32 = 0x9E37_79B9;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let mut px = Vec::with_capacity(NOISE * NOISE);
    for _ in 0..NOISE * NOISE {
        // Sum of four uniform numbers = a bell curve around 0, scaled to about -1..1.
        let mut n = 0.0f32;
        for _ in 0..4 {
            n += (next() >> 8) as f32 / 16_777_216.0 - 0.5;
        }
        let n = (n / 2.0).clamp(-0.8, 0.8); // no bright outliers
        let a = (n.abs().powf(1.5) * 18.0 + 0.5) as u8; // 0..10 of 255
        let v = if n >= 0.0 { 255 } else { 0 };
        px.push(Color32::from_rgba_unmultiplied(v, v, v, a));
    }
    let img = egui::ColorImage { size: [NOISE, NOISE], pixels: px };
    let h = ctx.load_texture("acrylic-noise", img, egui::TextureOptions::NEAREST);
    ctx.data_mut(|d| d.insert_temp(id, h.clone()));
    h
}

/// Tiles the noise over `rect`, one texel per screen pixel. Tiles start on whole screen pixels and are
/// whole pixels wide, and the texture is sampled without smoothing, so the grain looks the same on
/// every monitor (a tile edge between two pixels, or smoothing, turned it into soft blotches on one
/// scale). The renderer clamps texture coordinates, so each tile is its own quad; all tiles go
/// into one mesh.
fn paint_noise(painter: &egui::Painter, rect: Rect, strength: u8, rgb: [u8; 3]) {
    if strength == 0 {
        return;
    }
    let tex = noise_texture(painter.ctx());
    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let to_px = |v: f32| (v * ppp).round();
    let (x0, y0) = (to_px(rect.min.x), to_px(rect.min.y));
    let (x1, y1) = (to_px(rect.max.x), to_px(rect.max.y));
    let tile = NOISE as f32;
    // The light specks are the box's own colour, lightened, so they lift the surface instead of adding
    // white dots; the dark specks stay black. Premultiplied, so this also scales colour and opacity by
    // strength / 100.
    let k = strength.min(100) as f32 / 100.0;
    let light = |c: u8| ((c as f32 + (255.0 - c as f32) * 0.5) * k).round() as u8;
    let tint = Color32::from_rgba_premultiplied(light(rgb[0]), light(rgb[1]), light(rgb[2]), (255.0 * k).round() as u8);
    let mut mesh = egui::Mesh::with_texture(tex.id());
    let mut y = y0;
    while y < y1 {
        let h = tile.min(y1 - y);
        let mut x = x0;
        while x < x1 {
            let w = tile.min(x1 - x);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(w / tile, h / tile));
            let r = Rect::from_min_size(Pos2::new(x / ppp, y / ppp), Vec2::new(w / ppp, h / ppp));
            mesh.add_rect_with_uv(r, uv, tint);
            x += tile;
        }
        y += tile;
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The points of a rounded rectangle, clockwise from the start of the top-left corner. `radii`:
/// each corner's radius (top left, top right, bottom right, bottom left); a corner with radius 0 is
/// one point, a round one `n` points.
pub(crate) fn rounded_points(r: Rect, radii: [f32; 4], n: usize) -> Vec<Pos2> {
    rounded_path(r, radii, n).0
}

/// `rounded_points` plus the index where each corner's points start.
fn rounded_path(r: Rect, radii: [f32; 4], n: usize) -> (Vec<Pos2>, [usize; 4]) {
    let lim = (r.width() / 2.0).min(r.height() / 2.0).max(0.0);
    let pi = std::f32::consts::PI;
    let mut pts = Vec::with_capacity(4 * n);
    let mut starts = [0usize; 4];
    for (k, start) in [pi, 1.5 * pi, 0.0, 0.5 * pi].into_iter().enumerate() {
        let rad = radii[k].min(lim).max(0.0);
        let c = match k {
            0 => Pos2::new(r.min.x + rad, r.min.y + rad),
            1 => Pos2::new(r.max.x - rad, r.min.y + rad),
            2 => Pos2::new(r.max.x - rad, r.max.y - rad),
            _ => Pos2::new(r.min.x + rad, r.max.y - rad),
        };
        starts[k] = pts.len();
        if radii[k] <= 0.0 {
            pts.push(match k {
                0 => r.left_top(),
                1 => r.right_top(),
                2 => r.right_bottom(),
                _ => r.left_bottom(),
            });
            continue;
        }
        for i in 0..n {
            let a = start + (i as f32 / (n - 1).max(1) as f32) * std::f32::consts::FRAC_PI_2;
            pts.push(Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin()));
        }
    }
    (pts, starts)
}

/// "Raised look": a bevel all round the inside edge (top brightest, sides softly lit, bottom dark,
/// blending through the corners), a soft sheen on the upper glass and a thin top highlight, so the
/// box reads as a raised panel. Drawn with the box (no extra windows, nothing kept in memory).
pub fn paint_raised(painter: &egui::Painter, rect: Rect, radii: [f32; 4], scale: f32) {
    let (pts, starts) = rounded_path(rect, radii, 8);
    // Sheen: a fan from the centre; each point's brightness fades from the top to 60 % height.
    let shade = |p: Pos2| {
        let t = ((p.y - rect.min.y) / (rect.height() * 0.6)).clamp(0.0, 1.0);
        Color32::from_white_alpha(((1.0 - t) * (1.0 - t) * 40.0) as u8)
    };
    let mut mesh = egui::Mesh::default();
    let c = rect.center();
    mesh.colored_vertex(c, shade(c));
    for p in &pts {
        mesh.colored_vertex(*p, shade(*p));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(egui::Shape::mesh(mesh));
    // Bevel: a band inside the edge, lit from the top-left. Each edge point gets its colour from
    // which way the edge faces (light where it faces the light, dark on the far side) and fades to
    // nothing towards the inside, like a raised button.
    let d = (10.0 * scale).max(4.0);
    // (a round corner keeps its points even when the inset eats its radius: same point count)
    let inner = rounded_points(rect.shrink(d), radii.map(|r| if r > 0.0 { (r - d).max(0.01) } else { 0.0 }), 8);
    let mut bevel = egui::Mesh::default();
    for (o, i) in pts.iter().zip(inner.iter()) {
        let n = (*o - *i).normalized();
        // Top brightest, both sides softly lit (the same left and right, so no seams), bottom
        // dark; continuous all the way round, so the corners blend.
        let f = if n.y <= 0.0 { 0.45 + 0.55 * -n.y } else { 0.45 - 1.45 * n.y };
        let c = if f >= 0.0 { Color32::from_white_alpha((f * 150.0) as u8) } else { Color32::from_black_alpha((-f * 130.0) as u8) };
        bevel.colored_vertex(*o, c);
        bevel.colored_vertex(*i, Color32::TRANSPARENT);
    }
    let m = pts.len() as u32;
    for k in 0..m {
        let (a, b) = (2 * k, 2 * ((k + 1) % m));
        bevel.add_triangle(a, a + 1, b);
        bevel.add_triangle(b, a + 1, b + 1);
    }
    painter.add(egui::Shape::mesh(bevel));
    // A crisp highlight on the very top edge.
    // (only the straight part and the start of each top corner, so it fades into the sides)
    let q = starts[1];
    let (before, after) = (q - starts[0], starts[2] - q);
    let top: Vec<Pos2> = pts[q - before.min(3)..q + after.min(3)].to_vec();
    painter.add(egui::Shape::line(top, Stroke::new((1.5 * scale).max(1.0), Color32::from_white_alpha(170))));
}

/// The least opacity of a border coloured from the wallpaper (of 255).
const WALL_BORDER_MIN_ALPHA: u8 = 100;

/// The colours the box border works out: (plain, accented). The plain one is the border colour
/// (from the wallpaper when the box takes its border from it); the accented one is Windows' accent
/// colour, or the more intense shade of the wallpaper's colour. Tabs use the same two.
pub fn border_colours(fence: &Fence) -> (Color32, Color32) {
    let [mut br, mut bg, mut bb, mut ba] = fence.border_color;
    if let (true, Some(rgb)) = (fence.wallpaper_border, fence.wall_rgb) {
        [br, bg, bb, _] = vivid(rgb).to_srgba_unmultiplied();
        ba = ba.max(WALL_BORDER_MIN_ALPHA);
    }
    let accent = match (fence.wallpaper_border, fence.wall_rgb) {
        (true, Some(rgb)) => vivid(rgb),
        _ => crate::app::accent(),
    };
    (Color32::from_rgba_unmultiplied(br, bg, bb, ba), accent)
}

/// The box border (colour, thickness; none at thickness 0) with the optional accent colour and hover lift (brighter while the mouse is over).
pub fn border_stroke_h(fence: &Fence, scale: f32, hover: bool) -> Stroke {
    let [mut br, mut bg, mut bb, mut ba] = fence.border_color;
    // From the wallpaper: a stronger, bright shade of its main colour (a mere lighter shade of a
    // muted wallpaper colour came out the same pale grey for every wallpaper). Never fainter than
    // 40 %: a faint border (chosen for white) would vanish against the wallpaper it matches.
    if let (true, Some(rgb)) = (fence.wallpaper_border, fence.wall_rgb) {
        [br, bg, bb, _] = vivid(rgb).to_srgba_unmultiplied();
        ba = ba.max(WALL_BORDER_MIN_ALPHA);
    }
    let accent = fence.accent_border == 1 || (fence.accent_border == 2 && hover);
    if fence.border_width <= 0.0 && !accent {
        return Stroke::NONE;
    }
    let width = if accent { fence.border_width.max(1.0) } else { fence.border_width };
    // The accent edge: Windows' accent colour, or, with the border coloured from the wallpaper, a
    // more intense shade of the wallpaper's colour.
    let accent_colour = match (fence.wallpaper_border, fence.wall_rgb) {
        (true, Some(rgb)) => vivid(rgb),
        _ => crate::app::accent(),
    };
    let mut c = if accent { accent_colour } else { Color32::from_rgba_unmultiplied(br, bg, bb, ba) };
    if let (true, false, Some([hr, hg, hb, ha])) = (hover, accent, fence.border_hover_color) {
        c = Color32::from_rgba_unmultiplied(hr, hg, hb, ha);
    }
    if hover && fence.hover_lift {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        let up = |v: u8| (v as f32 + (255.0 - v as f32) * 0.35).round() as u8;
        c = Color32::from_rgba_unmultiplied(up(r), up(g), up(b), (a as u16 + 90).min(255) as u8);
    }
    Stroke::new(width * scale, c)
}

/// On a bright backdrop (dark ink) a light text colour turns dark; a dark or coloured choice stays.
fn ink_rgb(c: [u8; 3]) -> [u8; 3] {
    if crate::ink::is_dark() && c.iter().all(|v| *v > 170) {
        [20, 20, 20]
    } else {
        c
    }
}

/// The box's text colour, dimmed (`f` < 1) for less important text.
fn text_color(fence: &Fence, f: f32) -> Color32 {
    let [r, g, b] = ink_rgb(fence.text_color);
    if crate::ink::is_dark() && [r, g, b] == [20, 20, 20] {
        // Dark ink: dimming means lighter, towards the backdrop.
        let v = (20.0 + (1.0 - f) * 90.0).round().clamp(0.0, 255.0) as u8;
        return Color32::from_rgb(v, v, v);
    }
    let m = |v: u8| (v as f32 * f).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(m(r), m(g), m(b))
}

/// Text rotated a quarter turn clockwise, centred in `strip`, read top to bottom
/// (like the original's vertical titles and tabs).
pub fn vertical_text(painter: &egui::Painter, strip: Rect, text: &str, font: FontId, color: Color32) {
    // A name longer than its strip ends in "…" instead of being cut through a letter.
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((strip.height() - 6.0).max(1.0));
    let galley = painter.layout_job(job);
    vertical_galley(painter, strip, galley, color, Vec2::ZERO);
}

/// How tall each side tab is: at least the usual height and as tall as its name needs while they all
/// fit in the strip; when they don't, short names keep what they need and the long ones share the rest.
fn side_tab_heights(avail: f32, usual: f32, needs: &[f32]) -> Vec<f32> {
    let n = needs.len().max(1) as f32;
    let avail = avail.max(0.0);
    let base = (avail / n).min(usual);
    let mut h: Vec<f32> = needs.iter().map(|w| w.max(base)).collect();
    if h.iter().sum::<f32>() > avail {
        let mut order: Vec<usize> = (0..needs.len()).collect();
        order.sort_by(|a, b| needs[*a].total_cmp(&needs[*b]));
        let mut left = avail;
        for (k, i) in order.iter().enumerate() {
            let share = left / (needs.len() - k) as f32;
            h[*i] = needs[*i].min(share);
            left -= h[*i];
        }
    }
    h
}

fn vertical_galley(painter: &egui::Painter, strip: Rect, galley: std::sync::Arc<egui::Galley>, color: Color32, nudge: Vec2) {
    let w = galley.size().x.min(strip.height() - 6.0);
    let h = galley.size().y;
    let pos = Pos2::new(strip.center().x + h / 2.0, strip.center().y - w / 2.0) + nudge;
    let clip = painter.with_clip_rect(strip);
    clip.add(egui::epaint::TextShape::new(pos, galley, color).with_angle(std::f32::consts::FRAC_PI_2));
}

pub fn paint_title(painter: &egui::Painter, fence: &Fence, title: Rect, scale: f32, hovered: bool) {
    // (the layout preview has no mouse: a title that shows on hover is drawn)
    paint_title_x(painter, fence, fence.expanded, title, scale, hovered, true, None, false)
}

/// The title's colour: the box's text colour (or the title's own), dimmed when not hovered
/// and for the light weight.
fn title_color(fence: &Fence, hovered: bool) -> Color32 {
    let f = if hovered { 1.0 } else { 0.85 } * if fence.title_weight == 2 { 0.7 } else { 1.0 };
    match fence.title_color {
        Some([r, g, b]) => {
            let m = |v: u8| (v as f32 * f).round().clamp(0.0, 255.0) as u8;
            Color32::from_rgb(m(r), m(g), m(b))
        }
        None => text_color(fence, f),
    }
}

/// The header band or line behind / under the title.
fn paint_header(painter: &egui::Painter, fence: &Fence, title: Rect, scale: f32) {
    match fence.header_style {
        1 => {
            // The band always contrasts with the title: darker behind light text, lighter behind
            // dark text (adaptive ink, or a dark title colour chosen in Personalize).
            let tc = fence.title_color.unwrap_or(fence.text_color);
            let dark_text = crate::ink::is_dark() || (tc[0] as u32 + tc[1] as u32 + tc[2] as u32) < 300;
            let fill = if dark_text { Color32::from_white_alpha(90) } else { Color32::from_black_alpha(70) };
            let bw = fence.border_width.max(0.0) * scale;
            let all = corner_cr(fence, scale, bw);
            let cr = match fence.title_pos {
                TitlePos::Left => CornerRadius { nw: all.nw, sw: all.sw, ne: 0, se: 0 },
                TitlePos::Top => CornerRadius { nw: all.nw, ne: all.ne, sw: 0, se: 0 },
                TitlePos::Bottom => CornerRadius { sw: all.sw, se: all.se, nw: 0, ne: 0 },
                TitlePos::Hidden => return,
            };
            painter.rect_filled(title.shrink(bw), cr, fill);
        }
        2 => {
            let m = 8.0 * scale;
            let (a, b) = match fence.title_pos {
                TitlePos::Left => (Pos2::new(title.max.x, title.min.y + m), Pos2::new(title.max.x, title.max.y - m)),
                TitlePos::Top => (Pos2::new(title.min.x + m, title.max.y), Pos2::new(title.max.x - m, title.max.y)),
                TitlePos::Bottom => (Pos2::new(title.min.x + m, title.min.y), Pos2::new(title.max.x - m, title.min.y)),
                TitlePos::Hidden => return,
            };
            painter.line_segment([a, b], Stroke::new(scale.max(1.0), crate::ink::white_alpha(50)));
        }
        _ => {}
    }
}

/// `paint_title` with the open/rolled-up state given separately (see `areas_x`), whether the
/// mouse is over the whole box (`box_hover`, for titles that only show on hover) and the number of
/// items for the count badge (None = no badge).
#[allow(clippy::too_many_arguments)]
pub fn paint_title_x(painter: &egui::Painter, fence: &Fence, expanded: bool, title: Rect, scale: f32, hovered: bool, box_hover: bool, count: Option<usize>, hide_text: bool) {
    let color = title_color(fence, hovered);
    if expanded && fence.title_pos == TitlePos::Hidden {
        // No title: only a faint handle while the mouse is over the strip.
        if hovered {
            let w = (title.width() * 0.2).clamp(24.0 * scale, 80.0 * scale);
            let bar = Rect::from_center_size(title.center(), Vec2::new(w, 3.0 * scale));
            painter.rect_filled(bar, 2.0 * scale, text_color(fence, 0.6));
        }
        return;
    }
    if expanded {
        paint_header(painter, fence, title, scale);
    }
    // Optional hover style: a rounded pill with a thin outline, and an arrow showing "roll up".
    if hovered && fence.title_hover_pill && matches!(fence.title_pos, TitlePos::Top | TitlePos::Bottom) {
        let r = title.shrink2(Vec2::new(4.0 * scale, 2.0 * scale));
        let radius = r.height() / 2.0;
        painter.rect_filled(r, radius, color.linear_multiply(0.11));
        painter.rect_stroke(r, radius, egui::Stroke::new(scale.max(1.0), color.linear_multiply(0.35)), egui::StrokeKind::Inside);
        let (cx, cy, h) = (r.max.x - 16.0 * scale, r.center().y, 2.5 * scale);
        let (low, high) = if fence.expanded { (h, -h) } else { (-h, h) }; // ^ when it can roll up, v when it can open
        let stroke = egui::Stroke::new(1.6 * scale, color);
        painter.line_segment([Pos2::new(cx - 5.0 * scale, cy + low), Pos2::new(cx, cy + high)], stroke);
        painter.line_segment([Pos2::new(cx, cy + high), Pos2::new(cx + 5.0 * scale, cy + low)], stroke);
    }
    let show_text = !hide_text && !(fence.title_on_hover && expanded && !box_hover);
    if show_text {
        let font = FontId::new(fence.title_size * scale, family(fence));
        let mut text = if fence.title_caps { fence.name.to_uppercase() } else { fence.name.clone() };
        if !fence.title_icon.is_empty() {
            text = format!("{}  {}", fence.title_icon, text);
        } else if !fence.no_widget_icon {
            // A widget box: the widget's own small icon (the one its menu entry shows).
            if let Some(k) = fence.widget.as_ref().and_then(|w| crate::widgets::find(&w.kind)) {
                text = format!("{}  {}", k.icon, text);
            }
        }
        let spacing = if fence.title_caps { 1.2 * scale } else { 0.0 };
        let mut job = LayoutJob::default();
        job.append(&text, 0.0, egui::TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
        let galley = painter.layout_job(job);
        // The count badge: a small rounded pill with the number.
        let badge = count.filter(|_| fence.show_count && fence.widget.is_none()).map(|n| {
            let g = painter.layout_no_wrap(n.to_string(), FontId::new((fence.title_size * 0.7).max(8.0) * scale, family(fence)), color);
            let pill = Vec2::new((g.size().x + 8.0 * scale).max(g.size().y + 2.0 * scale), g.size().y + 2.0 * scale);
            (g, pill)
        });
        let bold = fence.title_weight == 1;
        let pill_at = |painter: &egui::Painter, rect: Rect, g: std::sync::Arc<egui::Galley>| {
            // Contrasting pill: dark behind light text, light behind dark text.
            let light_text = color.r() as u32 + color.g() as u32 + color.b() as u32 > 380;
            let fill = if light_text { Color32::from_black_alpha(110) } else { Color32::from_white_alpha(150) };
            painter.rect_filled(rect, rect.height() / 2.0, fill);
            painter.galley(rect.center() - g.size() / 2.0, g, color);
        };
        if expanded && fence.title_pos == TitlePos::Left {
            let mut strip = title;
            if let Some((g, pill)) = badge {
                let pill = Vec2::new(pill.x.min(title.width() - 2.0), pill.y);
                strip.max.y -= pill.y + 8.0 * scale;
                let r = Rect::from_center_size(Pos2::new(title.center().x, title.max.y - pill.y / 2.0 - 4.0 * scale), pill);
                pill_at(&painter.with_clip_rect(title), r, g);
            }
            if bold {
                vertical_galley(painter, strip, galley.clone(), color, Vec2::new(0.0, 0.5 * scale));
            }
            vertical_galley(painter, strip, galley, color, Vec2::ZERO);
        } else {
            let gap = 6.0 * scale;
            let total = galley.size().x + badge.as_ref().map(|(_, p)| gap + p.x).unwrap_or(0.0);
            let lock_pad = if fence.locked { 14.0 * scale } else { 0.0 };
            let x0 = match fence.title_align {
                1 => title.min.x + 10.0 * scale,
                2 => title.max.x - 10.0 * scale - lock_pad - total,
                _ => title.center().x - total / 2.0,
            }
            .max(title.min.x + 2.0 * scale);
            let clip = painter.with_clip_rect(title);
            let pos = Pos2::new(x0, title.center().y - galley.size().y / 2.0);
            if bold {
                clip.galley(pos + Vec2::new(0.5 * scale, 0.0), galley.clone(), color);
            }
            let end = pos.x + galley.size().x;
            clip.galley(pos, galley, color);
            if let Some((g, pill)) = badge {
                let r = Rect::from_min_size(Pos2::new(end + gap, title.center().y - pill.y / 2.0), pill);
                pill_at(&clip, r, g);
            }
        }
    }
    if fence.locked {
        let p = Pos2::new(title.max.x - 9.0 * scale, title.min.y + 9.0 * scale);
        painter.circle_stroke(p, 3.0 * scale, Stroke::new(1.0_f32, text_color(fence, 0.65)));
    }
}

/// Paints the tab strip and returns each tab's rectangle.
pub fn paint_tabs(painter: &egui::Painter, fence: &Fence, strip: Rect, names: &[String], sel: usize, scale: f32) -> Vec<Rect> {
    let n = names.len().max(1) as f32;
    let mut rects = Vec::new();
    let font = FontId::new(fence.caption_size * scale, family(fence));
    // Tabs along the top: each is at least the usual width and as wide as its name needs (a long
    // name is not cut) while they all fit in the strip; when they don't, they share it.
    let widths: Vec<f32> = if fence.tab_pos == TabPos::Top {
        let inset = if fence.tab_style > 0 { 8.0 * scale } else { 0.0 };
        let avail = (strip.width() - 2.0 * inset).max(1.0);
        let base = (avail / n).min(if fence.tab_icons { 120.0 } else { 90.0 } * scale);
        let icon_w = if fence.tab_icons { 14.0 * scale } else { 0.0 };
        let mut w: Vec<f32> = names.iter().map(|nm| base.max(painter.layout_no_wrap(nm.clone(), font.clone(), Color32::WHITE).size().x + icon_w + 16.0 * scale)).collect();
        let total: f32 = w.iter().sum();
        if total > avail {
            let k = avail / total;
            w.iter_mut().for_each(|x| *x *= k);
        }
        w
    } else {
        Vec::new()
    };
    // Tabs along the side: the same idea, for the turned names (the short labels and letters fit anyway).
    let heights: Vec<f32> = if fence.tab_pos == TabPos::Right {
        let turned = !matches!(fence.side_tabs, 1 | 2);
        let icon_h = if fence.tab_icons { 16.0 * scale } else { 0.0 };
        let needs: Vec<f32> = names
            .iter()
            .map(|nm| if turned { painter.layout_no_wrap(nm.clone(), font.clone(), Color32::WHITE).size().x + icon_h + 14.0 * scale } else { 0.0 })
            .collect();
        if turned { side_tab_heights(strip.height(), 70.0 * scale, &needs) } else { vec![(strip.height() / n).min(70.0 * scale); names.len()] }
    } else {
        Vec::new()
    };
    let mut x_acc = 0.0f32;
    let mut y_acc = 0.0f32;
    for (i, name) in names.iter().enumerate() {
        let r = match fence.tab_pos {
            TabPos::Right => {
                let h = heights.get(i).copied().unwrap_or(1.0);
                let r = Rect::from_min_size(Pos2::new(strip.min.x, strip.min.y + y_acc), Vec2::new(strip.width(), h));
                y_acc += h;
                r
            }
            TabPos::Top => {
                // Shaped tabs use the same side insets as the header's separator line (8), so the row
                // and the line start and end together.
                let inset = if fence.tab_style > 0 { 8.0 * scale } else { 0.0 };
                let (x0, x1) = (strip.min.x + inset, strip.max.x - inset);
                let w = widths.get(i).copied().unwrap_or(1.0);
                // Right aligned: the group of tabs ends at the strip's right end.
                let start = if fence.tab_align == 1 { x1 - widths.iter().sum::<f32>() } else { x0 };
                let r = Rect::from_min_size(Pos2::new(start + x_acc, strip.min.y), Vec2::new(w, strip.height()));
                x_acc += w;
                r
            }
        };
        let active = i == sel;
        let mut color = if active { text_color(fence, 1.0) } else { text_color(fence, 0.67) };
        let mark = text_color(fence, 0.9);
        // Rounded / pill tabs sit on shapes: every tab on a soft backing that contrasts with the text
        // (dark behind light text, light behind dark text, so unshown tabs stay readable on any
        // backdrop), the shown tab on the box's accent colour with its own readable text.
        let filled = fence.tab_style > 0;
        if filled {
            let inner = r.shrink2(Vec2::new(2.0 * scale, 2.0 * scale));
            let rad = CornerRadius::same(if fence.tab_style == 2 { (inner.width().min(inner.height()) / 2.0).min(255.0) as u8 } else { (6.0 * scale) as u8 });
            // The border's own two colours as light tints, like the glass itself: the accented one for
            // the shown tab (with a thin edge), the plain one, fainter, for the others. The text keeps
            // the box's own (adaptive) colour, so it reads as it does elsewhere on the box.
            let (plain, acc) = border_colours(fence);
            if active {
                let [ar, ag, ab, _] = acc.to_srgba_unmultiplied();
                painter.rect_filled(inner, rad, Color32::from_rgba_unmultiplied(ar, ag, ab, 105));
                painter.rect_stroke(inner, rad, Stroke::new(1.0 * scale, Color32::from_rgba_unmultiplied(ar, ag, ab, 210)), egui::StrokeKind::Inside);
                color = text_color(fence, 1.0);
            } else {
                let [pr, pg, pb, _] = plain.to_srgba_unmultiplied();
                painter.rect_filled(inner, rad, Color32::from_rgba_unmultiplied(pr, pg, pb, 38));
                color = text_color(fence, 0.85);
            }
        }
        match fence.tab_pos {
            TabPos::Right => {
                let accent = if filled && active { Color32::from_white_alpha(90) } else { crate::ink::accent_or(Color32::from_rgb(90, 150, 255)).linear_multiply(if active { 1.0 } else { 0.6 }) };
                let clip = painter.with_clip_rect(r);
                match fence.side_tabs {
                    // Icon only: a coloured rounded square with the tab's first letter.
                    2 => {
                        let side = (r.width() - 8.0 * scale).clamp(12.0, 20.0 * scale);
                        let ir = Rect::from_center_size(r.center(), Vec2::splat(side));
                        clip.rect_filled(ir, CornerRadius::same((4.0 * scale) as u8), accent);
                        let letter: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                        let g = painter.layout_no_wrap(letter, FontId::new(side * 0.6, family(fence)), Color32::from_white_alpha(if active { 245 } else { 200 }));
                        clip.galley(ir.center() - g.size() / 2.0, g, Color32::WHITE);
                    }
                    // Upright short label: the first letters, written horizontally.
                    1 => {
                        let short: String = name.chars().take(3).collect();
                        let mut f = font.clone();
                        let mut g = painter.layout_no_wrap(short.clone(), f.clone(), color);
                        let room = r.width() - 4.0 * scale;
                        if g.size().x > room {
                            f.size *= (room / g.size().x).max(0.5);
                            g = painter.layout_no_wrap(short, f, color);
                        }
                        let off = if fence.tab_icons { 7.0 * scale } else { 0.0 };
                        if fence.tab_icons {
                            let ir = Rect::from_center_size(Pos2::new(r.center().x, r.center().y - g.size().y / 2.0 - 2.0 * scale), Vec2::splat(8.0 * scale));
                            clip.rect_filled(ir, CornerRadius::same((2.0 * scale) as u8), accent);
                        }
                        clip.galley(Pos2::new(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0 + off), g, color);
                    }
                    _ => {
                        let mut tr = r;
                        if fence.tab_icons {
                            let ir = Rect::from_min_size(Pos2::new(r.center().x - 5.0 * scale, r.min.y + 8.0 * scale), Vec2::splat(10.0 * scale));
                            clip.rect_filled(ir, CornerRadius::same((2.5 * scale) as u8), accent);
                            tr.min.y += 16.0 * scale;
                        }
                        vertical_text(painter, tr, name, font.clone(), color);
                    }
                }
                if active && !filled {
                    painter.line_segment(
                        [Pos2::new(r.min.x + 1.0, r.min.y + 4.0), Pos2::new(r.min.x + 1.0, r.max.y - 4.0)],
                        Stroke::new(1.5 * scale, mark),
                    );
                }
            }
            TabPos::Top => {
                let g = painter.layout_no_wrap(name.clone(), font.clone(), color);
                // Optional small icon before the name: a little rounded square in the accent colour.
                let icon_w = if fence.tab_icons { 14.0 * scale } else { 0.0 };
                let total = g.size().x + icon_w;
                let left = r.center().x - total / 2.0;
                if fence.tab_icons {
                    let ir = Rect::from_min_size(Pos2::new(left, r.center().y - 5.0 * scale), Vec2::splat(10.0 * scale));
                    painter.with_clip_rect(r).rect_filled(ir, CornerRadius::same((2.5 * scale) as u8), if filled && active { Color32::from_white_alpha(120) } else { crate::ink::accent_or(Color32::from_rgb(90, 150, 255)).linear_multiply(if active { 1.0 } else { 0.6 }) });
                }
                let pos = Pos2::new(left + icon_w, r.center().y - g.size().y / 2.0);
                painter.with_clip_rect(r).galley(pos, g, color);
                if active && !filled {
                    painter.line_segment(
                        [Pos2::new(r.min.x + 6.0, r.max.y - 1.0), Pos2::new(r.max.x - 6.0, r.max.y - 1.0)],
                        Stroke::new(1.5 * scale, mark),
                    );
                }
            }
        }
        rects.push(r);
    }
    rects
}

pub fn caption_galley(painter: &egui::Painter, text: &str, width: f32, font: FontId, lines: usize, centred: bool) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple(text.to_string(), font, Color32::WHITE, width);
    // One to three lines (two by default), broken between words (a word too long for a whole line is
    // still split); a name longer than that ends with "…".
    job.wrap.max_rows = lines.clamp(1, 3);
    job.wrap.break_anywhere = false;
    job.wrap.overflow_character = Some('…');
    job.halign = if centred { Align::Center } else { Align::LEFT };
    painter.layout_job(job)
}

/// Paints one icon cell (icon + caption). Returns nothing; interaction is done by the caller.
#[allow(clippy::too_many_arguments)]
pub fn paint_item(painter: &egui::Painter, icons: &mut IconCache, item: &DeskItem, cell: Rect, icon: f32, scale: f32, highlight: u8, style: &TextStyle, hot: bool, selected: bool) {
    paint_highlight(painter, cell.shrink(2.0 * scale), (4.0 * scale) as u8, scale, highlight, style, selected);
    let right = style.name_right && style.captions;
    let icon_rect = if right {
        Rect::from_center_size(Pos2::new(cell.min.x + 8.0 * scale + icon / 2.0, cell.center().y), Vec2::splat(icon))
    } else {
        Rect::from_center_size(Pos2::new(cell.center().x, cell.min.y + 6.0 * scale + icon / 2.0), Vec2::splat(icon))
    };
    // Hover zoom: the icon under the mouse a little larger (the caption stays where it was).
    let draw_rect = if style.zoom && hot { Rect::from_center_size(icon_rect.center(), icon_rect.size() * 1.08) } else { icon_rect };
    // Calm icons: slightly dimmed until hovered or selected.
    let tint = if style.calm && !hot && !selected { Color32::from_rgba_unmultiplied(200, 200, 200, 210) } else { Color32::WHITE };
    // Hidden files look faded, like on the desktop.
    let tint = if item.hidden { tint.gamma_multiply(0.5) } else { tint };
    // In real pixels at the box's own size (the layout preview reuses the boxes' icons).
    let px = (icon / scale.max(0.01) * painter.ctx().pixels_per_point()).round() as u32;
    match if style.previews { icons.get_preview(&item.path, px) } else { icons.get(&item.path, px) } {
        Some(tex) => {
            paint_icon(painter, tex, draw_rect, tint, style.icon_tint, hot || selected, &item.path);
        }
        None => {
            // Placeholder while the real icon loads.
            let c = if item.is_dir { Color32::from_rgb(232, 190, 80) } else { Color32::from_gray(120) };
            painter.rect_filled(draw_rect.shrink(icon * 0.12), CornerRadius::same((3.0 * scale) as u8), if tint == Color32::WHITE { c } else { c.gamma_multiply(0.85) });
        }
    }
    // A Games box: the store's name in a small tag at the icon's corner.
    if style.store_labels {
        if let Some(store) = crate::games::store_of(&item.path) {
            paint_store_tag(painter, draw_rect, store.short(), scale);
        }
    }
    if !style.captions {
        return;
    }
    let font = FontId::new(style.size * scale, style.family.clone());
    let (width, pos) = if right {
        (cell.max.x - icon_rect.max.x - 10.0 * scale, Pos2::ZERO)
    } else {
        (cell.width() - 4.0 * scale, Pos2::new(cell.center().x, icon_rect.max.y + 4.0 * scale))
    };
    let galley = caption_galley(painter, &item.name, width, font, style.lines, !right);
    // To the right of the icon the name starts at the icon's edge and is centred on its height.
    let pos = if right { Pos2::new(icon_rect.max.x + 6.0 * scale, cell.center().y - galley.size().y / 2.0) } else { pos };
    let clip = painter.with_clip_rect(cell);
    if style.backing {
        // A soft rounded backing behind the caption: dark behind light text, light behind dark ink.
        let r = galley.rect.translate(pos.to_vec2()).expand2(Vec2::new(4.0 * scale, 1.0 * scale));
        clip.rect_filled(r, CornerRadius::same((5.0 * scale) as u8), if crate::ink::is_dark() { Color32::from_white_alpha(110) } else { Color32::from_black_alpha(110) });
    }
    let pos = if style.shadow { crate::ink::text_shadow(&clip, pos, &galley, scale) } else { pos };
    // The galley is laid out white: the colour is given here (the box's text colour, or dark ink).
    clip.galley_with_override_text_color(pos, galley, style.color.gamma_multiply(style.name_alpha));
}

/// The small store tag on a game's icon (bottom right corner, a dark rounded patch with light text).
fn paint_store_tag(painter: &egui::Painter, icon: Rect, text: &str, scale: f32) {
    let font = FontId::proportional((icon.width() / 5.2).clamp(8.0 * scale, 11.0 * scale));
    let galley = painter.layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let pad = Vec2::new(3.0 * scale, 1.0 * scale);
    let size = galley.size() + pad * 2.0;
    // Never wider than the icon.
    let size = Vec2::new(size.x.min(icon.width()), size.y);
    let r = Rect::from_min_size(Pos2::new(icon.max.x - size.x + 2.0 * scale, icon.max.y - size.y + 2.0 * scale), size);
    painter.rect_filled(r, CornerRadius::same((3.0 * scale) as u8), Color32::from_rgba_unmultiplied(15, 15, 20, 215));
    painter.with_clip_rect(r).galley(r.min + pad, galley, Color32::WHITE);
}

/// Non-interactive drawing of a whole box at `rect` (used by the layout preview).
pub fn paint_static(painter: &egui::Painter, icons: &mut IconCache, fence: &Fence, desk: &DeskState, rect: Rect, scale: f32) {
    paint_background(painter, fence, rect, scale);
    if let Some(wc) = &fence.widget {
        let a = areas(fence, rect, 1, scale);
        paint_title(painter, fence, a.title, scale, false);
        let label = crate::widgets::find(&wc.kind).map(|k| crate::i18n::t(k.label)).unwrap_or(crate::i18n::t("Widget"));
        let g = painter.layout_no_wrap(label.to_string(), FontId::proportional(14.0 * scale), Color32::from_gray(200));
        painter.galley(a.content.center() - g.size() / 2.0, g, Color32::from_gray(200));
        return;
    }
    let tabs = visible_tabs(fence, desk);
    let a = areas(fence, rect, tabs.len(), scale);
    paint_title_x(painter, fence, fence.expanded, a.title, scale, false, true, None, tabs_in_title_row(fence, tabs.len()));
    if !fence.expanded {
        return;
    }
    let sel = fence.sel_tab.min(tabs.len().saturating_sub(1));
    if let Some(strip) = a.tabs {
        let names: Vec<String> = tabs.iter().map(|t| crate::i18n::box_tab_name(&t.0, fence.rule_tabs())).collect();
        paint_tabs(painter, fence, strip, &names, sel, scale);
    }
    let cell = cell_size(fence, desk.spacing) * scale;
    let style = text_style(fence);
    let cols = ((a.content.width() / cell.x).floor() as usize).max(1);
    let clip = painter.with_clip_rect(a.content);
    if let Some((_, items)) = tabs.get(sel) {
        for (i, it) in items.iter().enumerate() {
            let (c, r) = (i % cols, i / cols);
            let min = a.content.min + Vec2::new(c as f32 * cell.x, r as f32 * cell.y);
            if min.y > a.content.max.y {
                break;
            }
            paint_item(&clip, icons, it, Rect::from_min_size(min, cell), fence.icon_size as f32 * scale, scale, 0, &style, false, false);
        }
    }
}


/// Windows' fonts folder (normally C:\Windows\Fonts).
pub fn fonts_dir() -> std::path::PathBuf {
    std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows")).join("Fonts")
}

/// The names in `FONTS` whose file is on this PC (checked once, not on every redraw).
pub fn installed_fonts() -> &'static [&'static str] {
    static LIST: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let dir = fonts_dir();
        FONTS.iter().filter(|(n, f)| *n == "Segoe UI" || dir.join(f).exists()).map(|(n, _)| *n).collect()
    })
}

#[cfg(test)]
mod side_tab_tests {
    use super::side_tab_heights;

    #[test]
    fn a_long_name_gets_the_room_it_needs() {
        // Room for all: the usual height, and more for the long name.
        assert_eq!(side_tab_heights(400.0, 70.0, &[50.0, 95.0, 60.0]), [70.0, 95.0, 70.0]);
        // Tight: the short names give up their spare room before the long one is shortened.
        assert_eq!(side_tab_heights(210.0, 70.0, &[50.0, 95.0, 60.0]), [50.0, 95.0, 60.0]);
        assert_eq!(side_tab_heights(170.0, 70.0, &[50.0, 95.0, 60.0]), [50.0, 60.0, 60.0]);
        assert_eq!(side_tab_heights(-5.0, 70.0, &[50.0]), [0.0]);
        assert!(side_tab_heights(100.0, 70.0, &[]).is_empty());
    }
}

#[cfg(test)]
mod kind_tab_tests {
    use super::*;
    use crate::model::Category;

    fn item(dir: &str, name: &str, ext: &str) -> (String, DeskItem) {
        let path = format!("{dir}\\{name}.{ext}");
        (path.to_lowercase(), DeskItem { path, name: name.into(), ext: ext.into(), is_dir: false, category: Category::Other, on_desktop: false, size: 0, modified: 0, hidden: false })
    }

    #[test]
    fn a_rule_can_have_its_own_order() {
        let mk = |n: &str, size: u64, modified: u64| {
            let (_, mut it) = item("C:\\D", n, "txt");
            it.size = size;
            it.modified = modified;
            it
        };
        let base = vec![mk("b", 20, 100), mk("a", 30, 300), mk("c", 10, 200)];
        let names = |v: &[DeskItem]| v.iter().map(|i| i.name.clone()).collect::<Vec<_>>().join("");
        let counts = HashMap::new();
        let rule = |sort: u8, reverse: bool| crate::model::CategoryRule { name: "r".into(), sort, sort_reverse: reverse, ..Default::default() };
        let run = |sort: u8, reverse: bool| {
            let mut v = base.clone();
            sort_for_rule(&mut v, Some(&rule(sort, reverse)), SortKind::Manual, &counts);
            names(&v)
        };
        assert_eq!(run(1, false), "abc");
        assert_eq!(run(1, true), "cba");
        assert_eq!(run(2, false), "acb"); // newest first
        assert_eq!(run(2, true), "bca");
        assert_eq!(run(3, false), "abc"); // biggest first
        assert_eq!(run(3, true), "cba");
        // No own order: the box's order counts.
        let mut v = base.clone();
        sort_for_rule(&mut v, Some(&rule(0, true)), SortKind::Name, &counts);
        assert_eq!(names(&v), "abc");
    }

    #[test]
    fn kind_tabs_folder_box_splits_by_rules() {
        let items: HashMap<String, DeskItem> = [
            item("C:\\Dl", "b", "png"),
            item("C:\\Dl", "a", "png"),
            item("C:\\Dl", "notes", "zzz"),
            item("C:\\Other", "elsewhere", "png"),
        ]
        .into_iter()
        .collect();
        let claimed = std::collections::HashSet::new();
        let rules = vec![crate::model::CategoryRule { name: "Pictures".into(), exts: vec!["png".into()], ..Default::default() }];
        let counts = HashMap::new();
        let desk = DeskState { items: &items, claimed: &claimed, spacing: (75.0, 100.0), rules: &rules, open_counts: &counts, rev: 0 };
        let mut f = Fence { folder: Some("C:\\Dl".into()), ..Fence::default() };
        let plain = visible_tabs(&f, &desk);
        assert_eq!(plain.len(), 1);
        assert_eq!(plain[0].1.len(), 3);
        let k0 = tabs_key(&f, &desk);
        f.kind_tabs = true;
        assert_ne!(k0, tabs_key(&f, &desk));
        let tabs = visible_tabs(&f, &desk);
        let names: Vec<&str> = tabs.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(names, ["Pictures", "Other"]);
        assert_eq!(tabs[0].1.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn a_games_box_has_one_tab_per_store_and_hides_what_was_hidden() {
        use crate::model::{Category, GamesSpec, Tab};
        let game = |path: &str, name: &str| (path.to_lowercase(), DeskItem { path: path.into(), name: name.into(), ext: String::new(), is_dir: false, category: Category::Apps, on_desktop: false, size: 0, modified: 0, hidden: false });
        let items: HashMap<String, DeskItem> = [
            game("game:steam:570", "Dota 2"),
            game("game:steam:220", "Half-Life 2"),
            game("game:epic:Fortnite", "Fortnite"),
            game("game:battlenet:Pro", "Overwatch 2"),
            item("C:\\Emu", "retro", "exe"),
        ]
        .into_iter()
        .collect();
        let claimed = std::collections::HashSet::new();
        let counts = HashMap::new();
        let desk = DeskState { items: &items, claimed: &claimed, spacing: (75.0, 100.0), rules: &[], open_counts: &counts, rev: 0 };
        let mut f = Fence { games: Some(GamesSpec::default()), tabs: vec![Tab { name: "Main".into(), items: vec!["C:\\Emu\\retro.exe".into()] }], ..Fence::default() };
        let tabs = visible_tabs(&f, &desk);
        let names: Vec<&str> = tabs.iter().map(|t| t.0.as_str()).collect();
        // Battle.net is off in a new box; the program added by hand has its own tab; All has everything shown.
        assert_eq!(names, ["All", "Steam", "Epic", "Added by me"]);
        assert_eq!(tabs[0].1.len(), 4);
        assert_eq!(tabs[1].1.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Dota 2", "Half-Life 2"]);
        // Hiding a game and turning a store off both take it out of every tab, and change the key.
        let k0 = tabs_key(&f, &desk);
        f.games.as_mut().unwrap().hidden.push("game:steam:570".into());
        f.games.as_mut().unwrap().set_store(crate::games::Store::Epic, false);
        assert_ne!(k0, tabs_key(&f, &desk));
        let tabs = visible_tabs(&f, &desk);
        assert_eq!(tabs.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["All", "Steam", "Added by me"]);
        assert_eq!(tabs[1].1.len(), 1);
        assert_eq!(tabs[0].1.len(), 2);
    }
}

/// A more intense shade of a colour (more saturated and bright), for the accent edge of a box
/// coloured from the wallpaper.
pub fn vivid([r, g, b]: [u8; 3]) -> Color32 {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    // Hue (0..6), saturation and value.
    let h = if d <= f32::EPSILON {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let s = if mx > 0.0 { d / mx } else { 0.0 };
    // (A grey has no colour to strengthen: it only gets brighter.)
    let (s, v) = (if s < 0.04 { 0.0 } else { (s * 1.5 + 0.15).min(1.0) }, mx.max(0.9));
    let c = v * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(to(r1), to(g1), to(b1))
}

#[cfg(test)]
mod vivid_tests {
    #[test]
    fn a_dull_teal_becomes_a_bright_teal() {
        let [r, g, b, _] = super::vivid([84, 165, 186]).to_array();
        assert!(b > 220 && g > 170 && r < 80, "{r} {g} {b}");
        // A grey stays a grey (no hue to strengthen), just brighter.
        let [r, g, b, _] = super::vivid([100, 100, 100]).to_array();
        assert!(r == g && g == b && r >= 200, "{r} {g} {b}");
    }
}

#[cfg(test)]
mod name_position_tests {
    use super::*;

    #[test]
    fn names_to_the_right_make_a_wide_low_cell() {
        let under = Fence::default();
        let right = Fence { caption_pos: 1, ..Fence::default() };
        let (u, r) = (cell_size(&under, (75.0, 0.0)), cell_size(&right, (75.0, 0.0)));
        assert!(r.x > u.x && r.y < u.y, "{u:?} {r:?}");
        // Without names the position does not matter.
        let none = Fence { caption_pos: 1, show_captions: false, ..Fence::default() };
        assert_eq!(cell_size(&none, (75.0, 0.0)), cell_size(&Fence { show_captions: false, ..Fence::default() }, (75.0, 0.0)));
        // Three lines of names are taller than one.
        let tall = Fence { caption_lines: 3, ..Fence::default() };
        let short = Fence { caption_lines: 1, ..Fence::default() };
        assert!(cell_size(&tall, (75.0, 0.0)).y > cell_size(&short, (75.0, 0.0)).y);
    }

    #[test]
    fn icon_tint_follows_its_choice() {
        let mut f = Fence { icon_tint_color: [10, 200, 30], ..Fence::default() };
        assert_eq!(text_style(&f).icon_tint, None);
        f.icon_tint = 1;
        assert_eq!(icon_tint(&f), Some(Color32::WHITE));
        f.icon_tint = 2;
        assert_eq!(icon_tint(&f), Some(Color32::from_rgb(10, 200, 30)));
        f.icon_tint = 3;
        assert_eq!(icon_tint(&f), Some(Color32::WHITE), "wallpaper not read yet");
        f.wall_rgb = Some([20, 40, 120]);
        assert!(icon_tint(&f).is_some_and(|c| c.b() > c.r()));
        assert!(f.uses_wallpaper_colour());
        assert_eq!(tinted(Color32::from_rgb(255, 0, 0), Some(Color32::WHITE)), Color32::from_rgb(54, 54, 54));
    }

    #[test]
    fn name_colour_and_position_reach_the_text_style() {
        let f = Fence { name_color: Some([10, 20, 30]), caption_pos: 1, name_alpha: 50, ..Fence::default() };
        let st = text_style(&f);
        assert!(st.name_right);
        assert_eq!(st.color, Color32::from_rgb(10, 20, 30));
        assert!((st.name_alpha - 0.5).abs() < 0.001);
        assert!(!text_style(&Fence::default()).name_right);
    }
}
