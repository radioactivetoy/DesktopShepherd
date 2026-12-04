//! What a box shows beyond the plain icon grid: groups (Group by), the item layout shared by the
//! icons view and the details view, the details rows and header, and the picture behind the icons.
//! Pure arithmetic where possible (unit tests at the bottom); drawing helpers for `fence_window`.

use crate::fence_view::{text_style, TextStyle};
use crate::icons::IconCache;
use crate::model::{tab_name_for, CategoryRule, DeskItem, Fence, SortKind};
use egui::{self, text::LayoutJob, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, Vec2};
use std::collections::HashMap;

// ---- Group by -----------------------------------------------------------------------------

/// `Fence.group_by` values.
pub const GROUP_NONE: u8 = 0;
pub const GROUP_TYPE: u8 = 1;
pub const GROUP_DATE: u8 = 2;
pub const GROUP_NAME: u8 = 3;
pub const GROUP_SIZE: u8 = 4;

/// The grouping a box really uses: grouping is for scrolling boxes; "pages with dots" boxes cut
/// the list into screenfuls, where headings would break the pages, so they show no groups.
pub fn grouping(fence: &Fence) -> u8 {
    if fence.widget.is_some() || fence.overflow == 1 || fence.group_by > GROUP_SIZE {
        GROUP_NONE
    } else {
        fence.group_by
    }
}

/// Date groups, newest first: Today, Yesterday, Earlier this week, Last week, Earlier this month,
/// Last month, Earlier this year, A long time ago (weeks start on Monday). A date in the future
/// counts as today.
pub fn date_group(day: chrono::NaiveDate, today: chrono::NaiveDate) -> (u32, &'static str) {
    use chrono::Datelike;
    let week_start = today - chrono::Duration::days(today.weekday().num_days_from_monday() as i64);
    let prev_month = if today.month() == 1 { (today.year() - 1, 12) } else { (today.year(), today.month() - 1) };
    if day >= today {
        (0, "Today")
    } else if day == today - chrono::Duration::days(1) {
        (1, "Yesterday")
    } else if day >= week_start {
        (2, "Earlier this week")
    } else if day >= week_start - chrono::Duration::days(7) {
        (3, "Last week")
    } else if (day.year(), day.month()) == (today.year(), today.month()) {
        (4, "Earlier this month")
    } else if (day.year(), day.month()) == prev_month {
        (5, "Last month")
    } else if day.year() == today.year() {
        (6, "Earlier this year")
    } else {
        (7, "A long time ago")
    }
}

/// Name groups by first letter (accents ignored): A-H, I-P, Q-Z, Other (digits, symbols, other scripts).
pub fn name_group(name: &str) -> (u32, &'static str) {
    let c = name.chars().find(|c| !c.is_whitespace()).map(|c| c.to_lowercase().next().unwrap_or(c)).unwrap_or(' ');
    let c = match c {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' | 'ø' => 'o',
        'ù'..='ü' => 'u',
        'ý' | 'ÿ' => 'y',
        c => c,
    };
    match c {
        'a'..='h' => (0, "A-H"),
        'i'..='p' => (1, "I-P"),
        'q'..='z' => (2, "Q-Z"),
        _ => (3, "Other"),
    }
}

/// Size groups: folders, Tiny (< 16 KB), Small (< 1 MB), Medium (< 128 MB), Large (< 1 GB), Huge.
pub fn size_group(size: u64, is_dir: bool) -> (u32, &'static str) {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    if is_dir {
        (0, "Folders")
    } else if size < 16 * KB {
        (1, "Tiny")
    } else if size < MB {
        (2, "Small")
    } else if size < 128 * MB {
        (3, "Medium")
    } else if size < 1024 * MB {
        (4, "Large")
    } else {
        (5, "Huge")
    }
}

/// The group an item falls into: a sort number (groups appear in this order) and the heading in
/// English (or the tab name, for type groups; see `group_title`).
pub fn group_key(group_by: u8, it: &DeskItem, rules: &[CategoryRule], today: chrono::NaiveDate) -> (u32, String) {
    match group_by {
        GROUP_TYPE => {
            let name = tab_name_for(it, rules);
            let ord = rules.iter().position(|r| r.name == name).unwrap_or(if name == "Folders" { rules.len() } else { rules.len() + 1 });
            (ord as u32, name)
        }
        GROUP_DATE => {
            use chrono::TimeZone;
            let day = chrono::Local.timestamp_opt(it.modified as i64, 0).single().map(|d| d.date_naive()).unwrap_or(today);
            let (o, n) = date_group(day, today);
            (o, n.to_string())
        }
        GROUP_NAME => {
            let (o, n) = name_group(&it.name);
            (o, n.to_string())
        }
        GROUP_SIZE => {
            let (o, n) = size_group(it.size, it.is_dir);
            (o, n.to_string())
        }
        _ => (0, String::new()),
    }
}

/// A group heading in the person's language.
pub fn group_title(group_by: u8, name: &str) -> String {
    use crate::i18n::t;
    match (group_by, name) {
        (GROUP_TYPE, n) => crate::i18n::tab_name(n),
        (_, "Today") => t("Today").into(),
        (_, "Yesterday") => t("Yesterday").into(),
        (_, "Earlier this week") => t("Earlier this week").into(),
        (_, "Last week") => t("Last week").into(),
        (_, "Earlier this month") => t("Earlier this month").into(),
        (_, "Last month") => t("Last month").into(),
        (_, "Earlier this year") => t("Earlier this year").into(),
        (_, "A long time ago") => t("A long time ago").into(),
        (_, "A-H") => t("A-H").into(),
        (_, "I-P") => t("I-P").into(),
        (_, "Q-Z") => t("Q-Z").into(),
        (_, "Other") => t("Other").into(),
        (_, "Folders") => t("Folders").into(),
        (_, "Tiny") => t("Tiny (under 16 KB)").into(),
        (_, "Small") => t("Small (under 1 MB)").into(),
        (_, "Medium") => t("Medium (under 128 MB)").into(),
        (_, "Large") => t("Large (under 1 GB)").into(),
        (_, "Huge") => t("Huge (1 GB or more)").into(),
        (_, n) => n.to_string(),
    }
}

/// Puts `items` in group order (groups in their natural order; inside a group the items keep the
/// order they had, so the box's sort - or the manual order - still applies). Display only.
pub fn group_order(group_by: u8, items: &mut Vec<DeskItem>, rules: &[CategoryRule], today: chrono::NaiveDate) {
    if group_by == GROUP_NONE || items.len() < 2 {
        return;
    }
    let keys: Vec<u32> = items.iter().map(|it| group_key(group_by, it, rules, today).0).collect();
    let mut idx: Vec<usize> = (0..items.len()).collect();
    idx.sort_by_key(|&i| (keys[i], i));
    let mut old: Vec<Option<DeskItem>> = std::mem::take(items).into_iter().map(Some).collect();
    *items = idx.into_iter().filter_map(|i| old[i].take()).collect();
}

/// Where each group starts in an already grouped list: (index of its first item, heading in
/// English). Empty when the box doesn't group.
pub fn group_runs(group_by: u8, items: &[DeskItem], rules: &[CategoryRule], today: chrono::NaiveDate) -> Vec<(usize, String)> {
    let mut runs: Vec<(usize, String)> = Vec::new();
    if group_by == GROUP_NONE {
        return runs;
    }
    let mut last: Option<u32> = None;
    for (i, it) in items.iter().enumerate() {
        let (o, name) = group_key(group_by, it, rules, today);
        if last != Some(o) {
            runs.push((i, name));
            last = Some(o);
        }
    }
    runs
}

/// Today's date, for date groups (and the cache key that makes them roll over at midnight).
pub fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

// ---- Item layout: icons grid or details rows, with group headings ---------------------------

/// Where every item (and group heading) sits, relative to the top-left of the scrolling area.
pub struct GridLayout {
    /// One rectangle per item, in item order.
    pub slots: Vec<Rect>,
    /// Group headings: rectangle and the index into the `runs` it was made from.
    pub headings: Vec<(Rect, usize)>,
    pub height: f32,
    pub cols: usize,
}

/// Lays `count` items out in `width`: a grid of `cell`s (centred, like the desktop), or, with
/// `rows`, one full-width row (`cell.y` tall) per item. Each group in `runs` (first item index,
/// label) starts on a new row under a heading `heading_h` tall. Icons and details share this one
/// path, so selection, dragging and scrolling work the same for both.
pub fn layout_grid(count: usize, runs: &[(usize, String)], width: f32, cell: Vec2, rows: bool, heading_h: f32) -> GridLayout {
    let cols = if rows { 1 } else { ((width / cell.x).floor() as usize).max(1) };
    let pad = if rows { 0.0 } else { ((width - cols as f32 * cell.x) / 2.0).max(0.0).min(cell.x * 0.5) };
    let cell = if rows { Vec2::new(width, cell.y) } else { cell };
    let mut slots = vec![Rect::NOTHING; count];
    let mut headings = Vec::new();
    let mut y = 0.0f32;
    // Index ranges: each run to the start of the next; no runs = everything in one unlabelled range.
    let mut ranges: Vec<(usize, usize, Option<usize>)> = Vec::new();
    if runs.is_empty() || count == 0 {
        ranges.push((0, count, None));
    } else {
        for (k, (start, _)) in runs.iter().enumerate() {
            let end = runs.get(k + 1).map(|r| r.0).unwrap_or(count);
            ranges.push(((*start).min(count), end.min(count), Some(k)));
        }
    }
    for (start, end, head) in ranges {
        if let Some(k) = head {
            headings.push((Rect::from_min_size(Pos2::new(0.0, y), Vec2::new(width, heading_h)), k));
            y += heading_h;
        }
        for i in start..end {
            let (c, r) = ((i - start) % cols, (i - start) / cols);
            slots[i] = Rect::from_min_size(Pos2::new(pad + c as f32 * cell.x, y + r as f32 * cell.y), cell);
        }
        y += (end - start).div_ceil(cols) as f32 * cell.y;
    }
    GridLayout { slots, headings, height: y, cols }
}

/// The item to select when the Up (`down` false) or Down arrow is pressed on item `from`: in the
/// row above or below (as laid out by `layout_grid`, so groups and their headings are respected),
/// the item whose centre is nearest to the current item's centre across. None at the first or last
/// row. A partly filled last row of a group is fine: the nearest item is taken.
pub fn vertical_neighbour(slots: &[Rect], from: usize, down: bool) -> Option<usize> {
    let cur = *slots.get(from)?;
    if !cur.is_finite() {
        return None;
    }
    let (cx, cy) = (cur.center().x, cur.center().y);
    let usable = |r: &Rect| r.is_finite() && r.width() > 0.0;
    // The nearest row in that direction (rows differ by at least half an item's height).
    let gap = (cur.height() * 0.5).max(1.0);
    let row_y = slots
        .iter()
        .filter(|r| usable(r))
        .map(|r| r.center().y)
        .filter(|y| if down { *y > cy + gap } else { *y < cy - gap })
        .min_by(|a, b| if down { a.total_cmp(b) } else { b.total_cmp(a) })?;
    slots
        .iter()
        .enumerate()
        .filter(|(_, r)| usable(r) && (r.center().y - row_y).abs() <= gap)
        .min_by(|(_, a), (_, b)| (a.center().x - cx).abs().total_cmp(&(b.center().x - cx).abs()))
        .map(|(i, _)| i)
}

/// Height of a group heading in points.
pub const GROUP_HEADING_H: f32 = 30.0;

/// A group heading: its name with the number of items, and a thin line to the right (like File
/// Explorer).
pub fn paint_group_heading(painter: &egui::Painter, rect: Rect, text: &str, style: &TextStyle, scale: f32) {
    let font = FontId::new((style.size + 1.0) * scale, style.family.clone());
    let g = painter.layout_no_wrap(text.to_string(), font, crate::ink::text());
    let x = rect.min.x + 8.0 * scale;
    let y = rect.max.y - 7.0 * scale - g.size().y;
    let clip = painter.with_clip_rect(rect);
    let at = Pos2::new(x, y);
    if style.shadow {
        clip.galley_with_override_text_color(at + Vec2::splat(scale.max(0.6)), g.clone(), crate::ink::halo());
    }
    let end = x + g.size().x;
    let h = g.size().y;
    clip.galley_with_override_text_color(at, g, crate::ink::text());
    let ly = y + h * 0.55;
    if end + 10.0 * scale < rect.max.x - 8.0 * scale {
        clip.line_segment([Pos2::new(end + 8.0 * scale, ly), Pos2::new(rect.max.x - 8.0 * scale, ly)], Stroke::new(scale.max(1.0), crate::ink::line()));
    }
}

// ---- Details view ---------------------------------------------------------------------------

/// `Fence.view` values.
pub const VIEW_ICONS: u8 = 0;
pub const VIEW_DETAILS: u8 = 1;

/// Height of the column header row in points.
pub const DETAILS_HEADER_H: f32 = 22.0;

/// Height of one details row in points (grows with the text size).
pub fn details_row_h(fence: &Fence) -> f32 {
    (26.0f32).max(fence.caption_size * 1.5 + 8.0)
}

/// The small icon in a details row, in points.
pub const DETAILS_ICON: f32 = 20.0;

/// Where the columns of a details row are: x ranges relative to the row's left edge. The size and
/// then the date column are left out when the box is too narrow for them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetailCols {
    pub name: (f32, f32),
    pub date: Option<(f32, f32)>,
    pub size: Option<(f32, f32)>,
}

pub fn detail_columns(width: f32, scale: f32) -> DetailCols {
    let (pad, icon_gap) = (8.0 * scale, 8.0 * scale);
    let (date_w, size_w) = (132.0 * scale, 72.0 * scale);
    let name_x = pad + DETAILS_ICON * scale + icon_gap;
    let min_name = 110.0 * scale;
    let room = |used: f32| width - pad - used - name_x;
    let (show_date, show_size) = if room(date_w + size_w) >= min_name {
        (true, true)
    } else if room(date_w) >= min_name {
        (true, false)
    } else {
        (false, false)
    };
    let mut right = width - pad;
    let size = show_size.then(|| {
        let r = (right - size_w, right);
        right -= size_w;
        r
    });
    let date = show_date.then(|| {
        let r = (right - date_w, right);
        right -= date_w;
        r
    });
    DetailCols { name: (name_x, (right - 6.0 * scale).max(name_x + 20.0 * scale)), date, size }
}

/// Which sort each details column header sets (name, date, size).
pub const DETAIL_SORTS: [SortKind; 3] = [SortKind::Name, SortKind::Modified, SortKind::Size];

/// Paints the column header row at `rect` and returns the clickable rectangle of each column
/// (name, date, size; None when hidden).
pub fn paint_details_header(painter: &egui::Painter, fence: &Fence, rect: Rect, cols: &DetailCols, scale: f32) -> [Option<Rect>; 3] {
    let style = text_style(fence);
    let font = FontId::new((style.size - 0.5).max(8.0) * scale, style.family.clone());
    // Manual order shows no column as the sort (an auto-sort box counts as by name).
    let active = match fence.sort {
        SortKind::Manual if fence.auto_sort => Some(0),
        s => DETAIL_SORTS.iter().position(|d| *d == s),
    };
    let labels = [crate::i18n::t("Name"), crate::i18n::t("Date modified"), crate::i18n::t("Size")];
    let spans = [Some(cols.name), cols.date, cols.size];
    let mut out = [None; 3];
    for (i, (label, span)) in labels.iter().zip(spans).enumerate() {
        let Some((x0, x1)) = span else { continue };
        // The name header also covers the icon's room; the last visible header runs to the row's end.
        let left = if i == 0 { rect.min.x } else { rect.min.x + x0 - 4.0 * scale };
        let last = i == 2 || (i == 1 && cols.size.is_none());
        let right = if last { rect.max.x } else { rect.min.x + x1 + 2.0 * scale };
        let hit = Rect::from_min_max(Pos2::new(left, rect.min.y), Pos2::new(right, rect.max.y));
        out[i] = Some(hit);
        let strong = active == Some(i);
        let color = if strong { crate::ink::text() } else { crate::ink::soft() };
        let g = painter.layout_no_wrap(label.to_string(), font.clone(), color);
        let tx = rect.min.x + x0;
        let ty = rect.center().y - g.size().y / 2.0;
        let clip = painter.with_clip_rect(hit);
        if style.shadow {
            clip.galley_with_override_text_color(Pos2::new(tx, ty) + Vec2::splat(scale.max(0.6)), g.clone(), crate::ink::halo());
        }
        let w = g.size().x;
        clip.galley_with_override_text_color(Pos2::new(tx, ty), g, color);
        if strong {
            // A small triangle: up = A to Z / smallest first, down = newest first.
            let down = fence.sort == SortKind::Modified;
            let c = Pos2::new(tx + w + 8.0 * scale, rect.center().y);
            let s = 3.0 * scale;
            let pts = if down {
                vec![c + Vec2::new(-s, -s * 0.5), c + Vec2::new(s, -s * 0.5), c + Vec2::new(0.0, s * 0.7)]
            } else {
                vec![c + Vec2::new(-s, s * 0.5), c + Vec2::new(s, s * 0.5), c + Vec2::new(0.0, -s * 0.7)]
            };
            clip.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
    }
    painter.line_segment([Pos2::new(rect.min.x + 4.0 * scale, rect.max.y), Pos2::new(rect.max.x - 4.0 * scale, rect.max.y)], Stroke::new(scale.max(1.0), crate::ink::line()));
    out
}

/// One line of text cut with "…" to `width`.
fn one_line(painter: &egui::Painter, text: &str, width: f32, font: FontId) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple(text.to_string(), font, Color32::WHITE, width.max(8.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    painter.layout_job(job)
}

/// A file size the way File Explorer writes it ("12 KB", "3.4 MB"); empty for folders.
pub fn size_text(it: &DeskItem) -> String {
    if it.is_dir {
        return String::new();
    }
    #[cfg(windows)]
    {
        crate::fileops::size_text(it.size)
    }
    #[cfg(not(windows))]
    {
        format!("{} B", it.size)
    }
}

/// The date modified in Windows' short format with the time. Kept for the rows on screen so
/// Windows isn't asked for the same date every frame.
pub fn date_text(modified: u64) -> String {
    if modified == 0 {
        return String::new();
    }
    thread_local!(static CACHE: std::cell::RefCell<HashMap<u64, String>> = std::cell::RefCell::new(HashMap::new()));
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 4000 {
            c.clear();
        }
        c.entry(modified)
            .or_insert_with(|| {
                #[cfg(windows)]
                {
                    crate::fileops::date_text(modified)
                }
                #[cfg(not(windows))]
                {
                    modified.to_string()
                }
            })
            .clone()
    })
}

/// Paints one details row (icon, name, date modified, size). Same job as `paint_item` for the
/// icons view; interaction is done by the caller on the same rectangle. `with_name` false leaves
/// the name out (while it is being renamed in place).
#[allow(clippy::too_many_arguments)]
pub fn paint_row(painter: &egui::Painter, icons: &mut IconCache, item: &DeskItem, row: Rect, cols: &DetailCols, scale: f32, highlight: u8, style: &TextStyle, hot: bool, selected: bool, with_name: bool) {
    if highlight > 0 {
        painter.rect_filled(row.shrink2(Vec2::new(2.0 * scale, 1.0 * scale)), CornerRadius::same((4.0 * scale) as u8), if crate::ink::is_dark() { Color32::from_black_alpha(highlight) } else { Color32::from_white_alpha(highlight) });
    }
    let icon = DETAILS_ICON * scale;
    let icon_rect = Rect::from_center_size(Pos2::new(row.min.x + 8.0 * scale + icon / 2.0, row.center().y), Vec2::splat(icon));
    let tint = if style.calm && !hot && !selected { Color32::from_rgba_unmultiplied(200, 200, 200, 210) } else { Color32::WHITE };
    let tint = if item.hidden { tint.gamma_multiply(0.5) } else { tint };
    let px = (icon / scale.max(0.01) * painter.ctx().pixels_per_point()).round() as u32;
    match icons.get(&item.path, px) {
        Some(tex) => {
            painter.image(tex, icon_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
        }
        None => {
            let c = if item.is_dir { Color32::from_rgb(232, 190, 80) } else { Color32::from_gray(120) };
            painter.rect_filled(icon_rect.shrink(icon * 0.12), CornerRadius::same((3.0 * scale) as u8), c);
        }
    }
    let font = FontId::new(style.size * scale, style.family.clone());
    let clip = painter.with_clip_rect(row);
    let draw = |text: &str, x0: f32, x1: f32, color: Color32| {
        if text.is_empty() {
            return;
        }
        let g = one_line(painter, text, x1 - x0, font.clone());
        let pos = Pos2::new(row.min.x + x0, row.center().y - g.size().y / 2.0);
        if style.shadow {
            clip.galley_with_override_text_color(pos + Vec2::splat(scale.max(0.6)), g.clone(), crate::ink::halo());
        }
        clip.galley_with_override_text_color(pos, g, color);
    };
    if with_name {
        draw(&item.name, cols.name.0, cols.name.1, style.color);
    }
    let dim = style.color.gamma_multiply(0.78);
    if let Some((x0, x1)) = cols.date {
        draw(&date_text(item.modified), x0, x1, dim);
    }
    if let Some((x0, x1)) = cols.size {
        draw(&size_text(item), x0, x1, dim);
    }
}

// ---- Picture behind the icons -----------------------------------------------------------------

/// Dimming at 100 % darkens the picture by this fraction (so it never goes fully black).
pub const DIM_MAX: f32 = 0.85;

/// Draws a box's picture inside its rounded corners, scaled to cover `rect` (the edges that don't
/// fit are cropped) and darkened by the box's dim setting. One mesh, no overlay.
pub fn paint_box_picture(painter: &egui::Painter, fence: &Fence, rect: Rect, tex: &egui::TextureHandle, scale: f32) {
    let [tw, th] = tex.size().map(|v| v.max(1) as f32);
    let (rw, rh) = (rect.width().max(1.0), rect.height().max(1.0));
    let s = (rw / tw).max(rh / th);
    let (vw, vh) = (rw / (tw * s), rh / (th * s));
    let (u0, v0) = ((1.0 - vw) / 2.0, (1.0 - vh) / 2.0);
    let uv_of = |p: Pos2| Pos2::new(u0 + (p.x - rect.min.x) / rw * vw, v0 + (p.y - rect.min.y) / rh * vh);
    let k = 1.0 - (fence.bg_dim.min(100) as f32 / 100.0) * DIM_MAX;
    let tint = Color32::from_gray((255.0 * k).round() as u8);
    let pts = crate::fence_view::rounded_points(rect, crate::fence_view::scaled_radii(fence, scale), 8);
    let mut mesh = egui::Mesh::with_texture(tex.id());
    let c = rect.center();
    mesh.vertices.push(egui::epaint::Vertex { pos: c, uv: uv_of(c), color: tint });
    for p in &pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: uv_of(*p), color: tint });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// How bright a box with a picture reads, 0..1: the picture's average brightness with the
/// dimming applied (what the adaptive text decides on).
pub fn picture_brightness(avg: f32, dim: u8) -> f32 {
    (avg * (1.0 - (dim.min(100) as f32 / 100.0) * DIM_MAX)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn date_groups_follow_the_calendar() {
        // Thursday 2026-12-03.
        let today = d(2026, 12, 3);
        assert_eq!(date_group(today, today), (0, "Today"));
        assert_eq!(date_group(d(2026, 12, 4), today).1, "Today");
        assert_eq!(date_group(d(2026, 12, 2), today), (1, "Yesterday"));
        assert_eq!(date_group(d(2026, 11, 30), today), (2, "Earlier this week")); // Monday
        assert_eq!(date_group(d(2026, 11, 29), today), (3, "Last week")); // Sunday before
        assert_eq!(date_group(d(2026, 11, 23), today), (3, "Last week"));
        assert_eq!(date_group(d(2026, 11, 22), today), (5, "Last month"));
        assert_eq!(date_group(d(2026, 10, 31), today), (6, "Earlier this year"));
        assert_eq!(date_group(d(2025, 12, 31), today), (7, "A long time ago"));
        // Earlier this month: after the first of the month, before last week.
        let later = d(2026, 12, 20); // Sunday
        assert_eq!(date_group(d(2026, 12, 2), later), (4, "Earlier this month"));
        // January looks back to December of the year before.
        assert_eq!(date_group(d(2025, 12, 5), d(2026, 1, 20)), (5, "Last month"));
    }

    #[test]
    fn name_and_size_groups() {
        assert_eq!(name_group("Apple").1, "A-H");
        assert_eq!(name_group("hello").1, "A-H");
        assert_eq!(name_group("Ícono").1, "I-P");
        assert_eq!(name_group("Ñandú").1, "I-P");
        assert_eq!(name_group("zebra").1, "Q-Z");
        assert_eq!(name_group("7zip").1, "Other");
        assert_eq!(name_group("  _x").1, "Other");
        assert_eq!(size_group(0, true).1, "Folders");
        assert_eq!(size_group(100, false).1, "Tiny");
        assert_eq!(size_group(16 * 1024, false).1, "Small");
        assert_eq!(size_group(5 * 1024 * 1024, false).1, "Medium");
        assert_eq!(size_group(500 * 1024 * 1024, false).1, "Large");
        assert_eq!(size_group(2 * 1024 * 1024 * 1024, false).1, "Huge");
    }

    fn item(name: &str, size: u64, is_dir: bool) -> DeskItem {
        DeskItem { path: format!("C:\\D\\{name}"), name: name.into(), ext: String::new(), is_dir, category: crate::model::Category::Other, on_desktop: true, size, modified: 0, hidden: false }
    }

    #[test]
    fn grouping_keeps_the_order_inside_a_group() {
        let today = d(2026, 12, 3);
        let mut v = vec![item("Zed", 1, false), item("bob", 1, false), item("Yak", 1, false), item("alpha", 1, false), item("1st", 1, false)];
        group_order(GROUP_NAME, &mut v, &[], today);
        let names: Vec<&str> = v.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["bob", "alpha", "Zed", "Yak", "1st"]);
        let runs = group_runs(GROUP_NAME, &v, &[], today);
        assert_eq!(runs, vec![(0, "A-H".to_string()), (2, "Q-Z".to_string()), (4, "Other".to_string())]);
        assert!(group_runs(GROUP_NONE, &v, &[], today).is_empty());
        let mut w = vec![item("a", 5, false), item("dir", 0, true), item("b", 5_000_000, false)];
        group_order(GROUP_SIZE, &mut w, &[], today);
        assert_eq!(w.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["dir", "a", "b"]);
    }

    #[test]
    fn type_groups_use_the_tab_rules() {
        let rules = vec![CategoryRule { name: "Pictures".into(), exts: vec!["png".into()], ..Default::default() }];
        let mut a = item("a.png", 1, false);
        a.ext = "png".into();
        let dir = item("d", 0, true);
        let z = item("z.zzz", 1, false);
        let mut v = vec![z, dir, a];
        group_order(GROUP_TYPE, &mut v, &rules, d(2026, 12, 3));
        assert_eq!(v.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["a.png", "d", "z.zzz"]);
        let runs = group_runs(GROUP_TYPE, &v, &rules, d(2026, 12, 3));
        assert_eq!(runs.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["Pictures", "Folders", "Other"]);
    }

    #[test]
    fn layout_puts_each_group_on_a_new_row() {
        let cell = Vec2::new(100.0, 80.0);
        // 5 items in groups of 3 and 2; width for 2 columns.
        let runs = vec![(0, "A".to_string()), (3, "B".to_string())];
        let l = layout_grid(5, &runs, 200.0, cell, false, 30.0);
        assert_eq!(l.cols, 2);
        assert_eq!(l.headings.len(), 2);
        assert_eq!(l.slots[0].min, Pos2::new(0.0, 30.0));
        assert_eq!(l.slots[2].min, Pos2::new(0.0, 110.0)); // second row of group A
        // Group B: heading at y = 30 + 2 rows * 80 = 190, items from 220.
        assert_eq!(l.headings[1].0.min.y, 190.0);
        assert_eq!(l.slots[3].min.y, 220.0);
        assert_eq!(l.height, 220.0 + 80.0);
        // Rows (details): one per item, full width.
        let r = layout_grid(3, &[], 300.0, Vec2::new(0.0, 26.0), true, 30.0);
        assert_eq!(r.slots[2], Rect::from_min_size(Pos2::new(0.0, 52.0), Vec2::new(300.0, 26.0)));
        assert_eq!(r.height, 78.0);
        // No groups, no items: nothing breaks.
        assert_eq!(layout_grid(0, &[], 300.0, cell, false, 30.0).height, 0.0);
    }

    #[test]
    fn up_and_down_follow_the_real_rows_across_groups() {
        let cell = Vec2::new(100.0, 80.0);
        // Group A: 3 items (2 columns: a0 a1 / a2), group B: 3 items (b3 b4 / b5).
        let runs = vec![(0, "A".to_string()), (3, "B".to_string())];
        let l = layout_grid(6, &runs, 200.0, cell, false, 30.0);
        // Down from a1 (right column, first row): the row below has only a2 (left): nearest = a2.
        assert_eq!(vertical_neighbour(&l.slots, 1, true), Some(2));
        // Down from a2 (last row of A) crosses the heading to B's first row: the left item.
        assert_eq!(vertical_neighbour(&l.slots, 2, true), Some(3));
        // Down from a1 is not b4: only a plain "+ columns" step would have landed there.
        assert_ne!(vertical_neighbour(&l.slots, 1, true), Some(4));
        // Up from b4 (right column) goes to a2, the only item in the row above; up from b3 too.
        assert_eq!(vertical_neighbour(&l.slots, 4, false), Some(2));
        assert_eq!(vertical_neighbour(&l.slots, 3, false), Some(2));
        // Up from the first row, down from the last: nothing.
        assert_eq!(vertical_neighbour(&l.slots, 0, false), None);
        assert_eq!(vertical_neighbour(&l.slots, 5, true), None);
        // Up from b5 (second row of B) lands on the right column's neighbour above only if it is nearer.
        assert_eq!(vertical_neighbour(&l.slots, 5, false), Some(3));
        // Details rows: one per row.
        let r = layout_grid(3, &[], 300.0, Vec2::new(0.0, 26.0), true, 30.0);
        assert_eq!(vertical_neighbour(&r.slots, 0, true), Some(1));
        assert_eq!(vertical_neighbour(&r.slots, 2, false), Some(1));
        // A missing item or empty list breaks nothing.
        assert_eq!(vertical_neighbour(&[], 0, true), None);
    }

    #[test]
    fn columns_drop_out_from_the_right() {
        let wide = detail_columns(500.0, 1.0);
        assert!(wide.date.is_some() && wide.size.is_some());
        let mid = detail_columns(300.0, 1.0);
        assert!(mid.date.is_some() && mid.size.is_none());
        let narrow = detail_columns(200.0, 1.0);
        assert!(narrow.date.is_none() && narrow.size.is_none());
        assert!(narrow.name.1 > narrow.name.0);
    }

    #[test]
    fn picture_brightness_follows_dimming() {
        assert_eq!(picture_brightness(0.8, 0), 0.8);
        assert!(picture_brightness(0.8, 100) < 0.2);
        assert!(picture_brightness(0.8, 40) < 0.8 && picture_brightness(0.8, 40) > picture_brightness(0.8, 80));
    }
}
