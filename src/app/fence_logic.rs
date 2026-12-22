//! Small decision rules of the box window, as plain functions without any egui types, so they can
//! be tested without a window. `fence_window` and `update_inner` call them; nothing here draws.

use crate::fence_view::ROLLED_HEIGHT;
use crate::model::Fence;
use std::collections::HashSet;

/// What dropping icons from box `from` at a screen point does (see `drop_items_decision`).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DropDecision {
    /// Into the folder a folder box shows (moved or copied like in File Explorer).
    IntoFolder(String),
    /// Onto a Shelf widget: only their paths are put on its list (nothing is copied or moved).
    IntoShelf(u64),
    /// Nothing changes.
    Ignore,
    /// Into this box and tab.
    MoveTo { id: u64, tab: usize },
    /// Out of their box (onto the auto-sort box or the bare desktop).
    RemoveFromSource,
}

fn box_contains(f: &Fence, at: (f32, f32)) -> bool {
    let h = if f.expanded { f.rect[3] } else { ROLLED_HEIGHT };
    at.0 >= f.rect[0] && at.0 <= f.rect[0] + f.rect[2] && at.1 >= f.rect[1] && at.1 <= f.rect[1] + h
}

/// Where icons dropped at `at` (points) from box `from` go. A folder box under the point (not
/// the source) wins when it shows a folder and `folders` is on (Windows only); otherwise the box
/// under the point decides: the source, widgets and folder boxes ignore the drop, a plain box
/// takes the items, the auto-sort box or the bare desktop take them out of their box (but the
/// bare desktop does nothing while Windows' icons are hidden and no auto-sort box exists).
pub(super) fn drop_items_decision(fences: &[Fence], from: u64, at: (f32, f32), hide_desktop_icons: bool, has_auto_box: bool, folders: bool) -> DropDecision {
    let folder_box = fences.iter().find(|f| f.id != from && f.folder.is_some() && box_contains(f, at));
    if folders {
        if let Some(dir) = folder_box.and_then(|f| f.shown_folder().cloned()) {
            return DropDecision::IntoFolder(dir);
        }
    }
    if let Some(shelf) = fences.iter().find(|f| f.id != from && box_contains(f, at) && f.widget.as_ref().is_some_and(|w| w.kind == "shelf")) {
        return DropDecision::IntoShelf(shelf.id);
    }
    let target = fences.iter().find(|f| box_contains(f, at)).map(|f| (f.id, f.auto_sort, f.widget.is_some() || f.folder.is_some(), f.sel_tab));
    match target {
        Some((id, _, _, _)) if id == from => DropDecision::Ignore,
        Some((_, _, true, _)) => DropDecision::Ignore,
        Some((id, false, false, tab)) => DropDecision::MoveTo { id, tab },
        None if hide_desktop_icons && !has_auto_box => DropDecision::Ignore,
        _ => DropDecision::RemoveFromSource,
    }
}

/// What a key typed on the desktop (borrowed with RegisterHotKey) does.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum TypedCmd {
    ShowProperties,
    DeletePermanently,
    /// Shift+F10 / the menu key: the right-click menu of the selected icon.
    ItemMenu,
    NewFolder,
    /// Ctrl+Tab / Ctrl+Shift+Tab: the next / previous tab (or box of a group) under the mouse.
    CycleTab(i32),
    /// Enter: open what is selected.
    OpenSelected,
    ClearSelection,
    /// An arrow key (the virtual-key code is the key pressed).
    Arrow,
    Delete,
    Rename,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    /// A letter or digit typed with no modifier, in "open search" mode.
    Search(char),
    /// A letter or digit typed with no modifier, in "type to jump" mode.
    TypeAhead(char),
    Nothing,
}

/// The desktop-typing key table. `mods`: 1 Alt, 2 Ctrl, 4 Shift (other bits ignored); `vk` the
/// virtual-key code; `mode` is `Settings.desktop_typing` (0 off, 1 jump to the icon, 2 search).
pub(super) fn typed_command(mods: u32, vk: u32, mode: u8) -> TypedCmd {
    match (mods & 0x7, vk) {
        (1, 0x0D) => TypedCmd::ShowProperties,
        (4, 0x2E) => TypedCmd::DeletePermanently,
        (4, 0x79) | (0, 0x5D) => TypedCmd::ItemMenu,
        (6, 0x4E) => TypedCmd::NewFolder,
        (2, 0x09) => TypedCmd::CycleTab(1),
        (6, 0x09) => TypedCmd::CycleTab(-1),
        (0, 0x0D) => TypedCmd::OpenSelected,
        (0, 0x1B) => TypedCmd::ClearSelection,
        (0, 0x25..=0x28) => TypedCmd::Arrow,
        (0, 0x2E) => TypedCmd::Delete,
        (0, 0x71) => TypedCmd::Rename,
        (2, 0x41) => TypedCmd::SelectAll,
        (2, 0x43) => TypedCmd::Copy,
        (2, 0x58) => TypedCmd::Cut,
        (2, 0x56) => TypedCmd::Paste,
        (2, 0x5A) => TypedCmd::Undo,
        (2, 0x59) => TypedCmd::Redo,
        (0, _) => {
            if let Some(c) = char::from_u32(vk).map(|c| c.to_ascii_lowercase()).filter(|c| c.is_ascii_alphanumeric()) {
                if mode == 2 {
                    return TypedCmd::Search(c);
                } else if mode == 1 {
                    return TypedCmd::TypeAhead(c);
                }
            }
            TypedCmd::Nothing
        }
        _ => TypedCmd::Nothing,
    }
}

/// What dropping icons on a folder icon does, from the held keys: Alt (or Ctrl+Shift) makes
/// shortcuts (3), Ctrl copies (2), Shift moves (1), nothing is "like the desktop" (0).
pub(super) fn drop_op_from_modifiers(alt: bool, ctrl: bool, shift: bool) -> u8 {
    if alt || (ctrl && shift) {
        3
    } else if ctrl {
        2
    } else if shift {
        1
    } else {
        0
    }
}

/// A click on an icon: just that icon is selected; Ctrl+click adds or removes it.
pub(super) fn apply_click(selection: &mut HashSet<String>, key: &String, ctrl: bool) {
    if ctrl {
        if !selection.remove(key) {
            selection.insert(key.clone());
        }
    } else {
        selection.clear();
        selection.insert(key.clone());
    }
}

/// The icon sizes Ctrl + wheel steps through.
const ICON_SIZES: [u32; 10] = [16, 24, 32, 40, 48, 56, 64, 80, 96, 128];

/// The next bigger (`up`) or smaller icon size from `now`; None at the ends of the list.
pub(super) fn next_icon_size(now: u32, up: bool) -> Option<u32> {
    if up {
        ICON_SIZES.iter().copied().find(|s| *s > now)
    } else {
        ICON_SIZES.iter().rev().copied().find(|s| *s < now)
    }
}

/// How a paged box divides its icons into screenfuls.
#[derive(Debug, PartialEq)]
pub(super) struct PageMetrics {
    pub(super) per_page: usize,
    pub(super) pages: usize,
    pub(super) page_h: f32,
}

/// Page layout from the content size, the cell size and the number of icons: whole rows only, at
/// least one column and one row, 16 points kept free for the dots.
pub(super) fn page_metrics(content_w: f32, content_h: f32, cell_x: f32, cell_y: f32, n_items: usize) -> PageMetrics {
    let cols = ((content_w / cell_x).floor() as usize).max(1);
    let rows_fit = (((content_h - 16.0) / cell_y).floor() as usize).max(1);
    let per_page = rows_fit * cols;
    PageMetrics { per_page, pages: n_items.div_ceil(per_page).max(1), page_h: rows_fit as f32 * cell_y }
}

/// Wheel over a paged box: `acc` is the stored amount plus this frame's scroll. Past -30 goes to
/// the next page, past +30 to the previous one (the amount then starts again at 0).
pub(super) fn wheel_page_step(page_n: usize, acc: f32) -> (usize, f32) {
    if acc <= -30.0 {
        (page_n + 1, 0.0)
    } else if acc >= 30.0 {
        (page_n.saturating_sub(1), 0.0)
    } else {
        (page_n, acc)
    }
}

/// Manual reorder: take `moving` out of the tab's list and put it at `target`'s place (after it
/// when the icon came from earlier in the shown list). Paths compare without case.
pub(super) fn apply_reorder(tab_items: &mut Vec<String>, moving: String, target: &str, moved_forward: bool) {
    tab_items.retain(|p| !p.eq_ignore_ascii_case(&moving));
    let pos = tab_items.iter().position(|p| p.eq_ignore_ascii_case(target)).unwrap_or(tab_items.len());
    let pos = if moved_forward { (pos + 1).min(tab_items.len()) } else { pos };
    tab_items.insert(pos, moving);
}

/// Dropped on empty space in a manual box: the icon goes last. Returns false when it already was
/// (or isn't in the list).
pub(super) fn move_to_end(tab_items: &mut Vec<String>, moving: &str) -> bool {
    if let Some(pos) = tab_items.iter().position(|p| p.eq_ignore_ascii_case(moving)) {
        if pos + 1 != tab_items.len() {
            let p = tab_items.remove(pos);
            tab_items.push(p);
            return true;
        }
    }
    false
}

/// The parts of a folder box's path: the box's own folder `root` first, then each subfolder down to
/// `now`. Each is (name, where a click goes: None = back to the box's own folder).
pub(super) fn path_parts(root: &str, now: &str) -> Vec<(String, Option<String>)> {
    let is_sep = |c: char| c == '\\' || c == '/';
    let last_name = |p: &str| p.trim_end_matches(is_sep).rsplit(is_sep).next().unwrap_or(p).to_string();
    let mut parts = vec![(last_name(root), None)];
    match now.strip_prefix(root) {
        Some(rest) => {
            let base = now.len() - rest.len();
            let mut start = 0;
            for piece in rest.split(is_sep) {
                let end = start + piece.len();
                if !piece.is_empty() {
                    parts.push((piece.to_string(), Some(now[..base + end].to_string())));
                }
                start = end + 1;
            }
        }
        // (Not under the box's folder as written: only the two ends.)
        None => parts.push((last_name(now), Some(now.to_string()))),
    }
    parts
}

/// Which parts of a path fit in `avail`: the first and last always, folders left out of the middle
/// (those nearest the box's own folder first) are one "…" (None). `widths` are the parts' widths,
/// `sep` the width between two, `ellipsis` the width of the "…".
pub(super) fn crumbs_shown(widths: &[f32], sep: f32, ellipsis: f32, avail: f32) -> Vec<Option<usize>> {
    let n = widths.len();
    let all = widths.iter().sum::<f32>() + sep * n.saturating_sub(1) as f32;
    if n <= 2 || all <= avail {
        return (0..n).map(Some).collect();
    }
    // `from` is the first part shown again after the "…".
    let fits = |from: usize| widths[0] + ellipsis + widths[from..].iter().sum::<f32>() + sep * (n - from + 1) as f32 <= avail;
    let from = (2..n - 1).find(|&from| fits(from)).unwrap_or(n - 1);
    [Some(0), None].into_iter().chain((from..n).map(Some)).collect()
}

/// Two names that must share `avail`: the shorter one stays whole if it takes less than half.
pub(super) fn share_width(a: f32, b: f32, avail: f32) -> (f32, f32) {
    let half = avail / 2.0;
    if a + b <= avail {
        (a, b)
    } else if a <= half {
        (a, avail - a)
    } else if b <= half {
        (avail - b, b)
    } else {
        (half, half)
    }
}

/// A folder box's Back row: the parent of the folder shown (`now`), or None (back to the box's own
/// folder `root`) when the parent would be the root or above it.
pub(super) fn back_target(root: &str, now: &str) -> Option<String> {
    let up = std::path::Path::new(now).parent().map(|p| p.to_string_lossy().to_string());
    up.filter(|u| u.len() > root.trim_end_matches(['\\', '/']).len())
}

/// The box rect to store after the window was moved or resized: `rect` is [x, y, w, h] as saved;
/// the window's outer position and size are given separately. A rolled-up box keeps its stored
/// height. None when nothing moved by more than half a point, or the window is under 10 wide.
pub(super) fn remembered_rect(rect: [f32; 4], outer_min: (f32, f32), outer_size: (f32, f32), expanded: bool) -> Option<[f32; 4]> {
    let mut nr = rect;
    nr[0] = outer_min.0;
    nr[1] = outer_min.1;
    nr[2] = outer_size.0;
    if expanded {
        nr[3] = outer_size.1;
    }
    if nr.iter().zip(rect.iter()).any(|(a, b)| (a - b).abs() > 0.5) && outer_size.0 > 10.0 {
        Some(nr)
    } else {
        None
    }
}

/// Size while dragging a resize grip, before snapping: kind bit 1 changes the width (right edge),
/// bit 2 the height (bottom edge); `d` is the mouse movement since the grab.
pub(super) fn grip_size(kind: u8, start: (f32, f32), d: (f32, f32)) -> (f32, f32) {
    let w = if kind & 1 != 0 { start.0 + d.0 } else { start.0 };
    let h = if kind & 2 != 0 { start.1 + d.1 } else { start.1 };
    (w, h)
}

/// The smallest a box can be resized to: 120 x 60 points.
pub(super) fn resized_size(w: f32, h: f32) -> (f32, f32) {
    (w.max(120.0), h.max(60.0))
}

/// Number of pages: one more than the highest page any box is on, and at least up to the page
/// shown now.
pub(super) fn page_count(box_pages: impl Iterator<Item = u32>, current: u32) -> u32 {
    box_pages.map(|p| p.saturating_add(1)).max().unwrap_or(1).max(current.saturating_add(1))
}

/// The page after stepping `step` pages from `cur` (wraps around both ways) among `count` pages.
pub(super) fn next_page(cur: u32, step: i32, count: u32) -> u32 {
    (cur as i64 + step as i64).rem_euclid(count as i64) as u32
}

/// Where a dragged tab would land when the pointer is over tab `hit`, or None when it can't be
/// moved or is not over a tab. In boxes with tabs by kind (`rule_tabs`) only rule tabs move, and
/// the tabs that are not rules (Folders / Other) always stay last: dropping on one puts the tab
/// after the last rule tab. `rule_names` are the names of the kind rules.
/// The box whose title a dragged box was dropped on (to group them): `cursor` and the boxes'
/// rectangles are in pixels as (id, [left, top, right, bottom]); `strip` is the
/// title strip's height in pixels. The dragged box itself never counts.
pub(super) fn title_drop_target(cursor: (i32, i32), boxes: &[(u64, [i32; 4])], own: u64, strip: i32) -> Option<u64> {
    boxes.iter().find_map(|(id, r)| {
        let inside = cursor.0 >= r[0] && cursor.0 < r[2] && cursor.1 >= r[1] && cursor.1 < r[1] + strip;
        (*id != own && inside).then_some(*id)
    })
}

/// A name of a group's strip was dragged and let go at `pos` (points, in the box's window of
/// `size`, the strip's row at `row_y`, 24 high): a few points off the row is enough to mean "take it out of
/// the group".
pub(super) fn dragged_out_of_strip(pos: (f32, f32), size: (f32, f32), row_y: f32) -> bool {
    pos.0 < -8.0 || pos.0 > size.0 + 8.0 || pos.1 < row_y - 10.0 || pos.1 > row_y + 34.0
}

pub(super) fn tab_drop_target(names: &[String], rule_names: &[&str], rule_tabs: bool, hit: Option<usize>, from: usize) -> Option<usize> {
    let hit = hit?;
    if !rule_tabs {
        return Some(hit);
    }
    let is_rule = |n: &String| rule_names.contains(&n.as_str());
    let target = if is_rule(&names[hit]) { hit } else { names.iter().rposition(is_rule).unwrap_or(hit) };
    is_rule(&names[from]).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_parts_start_at_the_box_folder() {
        let p = path_parts(r"C:\Users\a\Downloads", r"C:\Users\a\Downloads\Photos\2026");
        assert_eq!(p, vec![("Downloads".to_string(), None), ("Photos".to_string(), Some(r"C:\Users\a\Downloads\Photos".to_string())), ("2026".to_string(), Some(r"C:\Users\a\Downloads\Photos\2026".to_string()))]);
        // A drive root keeps its name and its separator.
        assert_eq!(path_parts(r"D:\", r"D:\Music"), vec![("D:".to_string(), None), ("Music".to_string(), Some(r"D:\Music".to_string()))]);
    }

    #[test]
    fn long_paths_drop_folders_from_the_middle() {
        let w = [50.0, 40.0, 40.0, 40.0, 60.0];
        assert_eq!(crumbs_shown(&w, 10.0, 15.0, 270.0), (0..5).map(Some).collect::<Vec<_>>());
        assert_eq!(crumbs_shown(&w, 10.0, 15.0, 250.0), vec![Some(0), None, Some(2), Some(3), Some(4)]);
        assert_eq!(crumbs_shown(&w, 10.0, 15.0, 100.0), vec![Some(0), None, Some(4)]);
        assert_eq!(crumbs_shown(&[50.0, 60.0], 10.0, 15.0, 20.0), vec![Some(0), Some(1)]);
        assert_eq!(share_width(30.0, 200.0, 100.0), (30.0, 70.0));
        assert_eq!(share_width(200.0, 30.0, 100.0), (70.0, 30.0));
        assert_eq!(share_width(200.0, 200.0, 100.0), (50.0, 50.0));
    }

    #[test]
    fn title_drop_finds_the_box_under_the_cursor_strip() {
        let boxes = [(1, [0, 0, 300, 200]), (2, [400, 100, 700, 400])];
        assert_eq!(title_drop_target((450, 120), &boxes, 1, 40), Some(2));
        assert_eq!(title_drop_target((450, 200), &boxes, 1, 40), None, "below the title strip");
        assert_eq!(title_drop_target((50, 10), &boxes, 2, 40), Some(1));
        assert_eq!(title_drop_target((50, 10), &boxes[..1], 1, 40), None, "never the box itself");
    }

    #[test]
    fn name_dragged_out_of_the_strip() {
        assert!(dragged_out_of_strip((100.0, 200.0), (300.0, 200.0), 20.0));
        assert!(dragged_out_of_strip((-30.0, 20.0), (300.0, 200.0), 20.0));
        assert!(!dragged_out_of_strip((120.0, 30.0), (300.0, 200.0), 20.0));
        // A small pull up or down is enough (the row runs from 20 to 44).
        assert!(dragged_out_of_strip((120.0, 9.0), (300.0, 200.0), 20.0));
        assert!(dragged_out_of_strip((120.0, 55.0), (300.0, 200.0), 20.0));
        assert!(!dragged_out_of_strip((120.0, 50.0), (300.0, 200.0), 20.0));
    }

    #[test]
    fn drop_op_keys() {
        assert_eq!(drop_op_from_modifiers(false, false, false), 0);
        assert_eq!(drop_op_from_modifiers(false, false, true), 1);
        assert_eq!(drop_op_from_modifiers(false, true, false), 2);
        assert_eq!(drop_op_from_modifiers(false, true, true), 3);
        assert_eq!(drop_op_from_modifiers(true, false, false), 3);
        assert_eq!(drop_op_from_modifiers(true, true, false), 3);
    }

    #[test]
    fn click_selects_one_ctrl_toggles() {
        let mut sel: HashSet<String> = HashSet::new();
        sel.insert("a".into());
        sel.insert("b".into());
        apply_click(&mut sel, &"c".to_string(), false);
        assert_eq!(sel.len(), 1);
        assert!(sel.contains("c"));
        apply_click(&mut sel, &"d".to_string(), true);
        assert_eq!(sel.len(), 2);
        apply_click(&mut sel, &"c".to_string(), true);
        assert_eq!(sel.len(), 1);
        assert!(sel.contains("d"));
    }

    #[test]
    fn icon_size_steps() {
        assert_eq!(next_icon_size(48, true), Some(56));
        assert_eq!(next_icon_size(48, false), Some(40));
        assert_eq!(next_icon_size(128, true), None);
        assert_eq!(next_icon_size(16, false), None);
        // A size between steps goes to the nearest step in that direction.
        assert_eq!(next_icon_size(50, true), Some(56));
        assert_eq!(next_icon_size(50, false), Some(48));
        assert_eq!(next_icon_size(10, true), Some(16));
        assert_eq!(next_icon_size(200, false), Some(128));
    }

    #[test]
    fn paging_numbers() {
        // 300 x 216 content, 100 x 100 cells: 3 columns, 2 rows fit (200 / 100) = 6 per page.
        let m = page_metrics(300.0, 216.0, 100.0, 100.0, 13);
        assert_eq!(m, PageMetrics { per_page: 6, pages: 3, page_h: 200.0 });
        // Always at least one page, one column and one row.
        let m = page_metrics(10.0, 10.0, 100.0, 100.0, 0);
        assert_eq!(m, PageMetrics { per_page: 1, pages: 1, page_h: 100.0 });
        // Exactly full pages do not add an empty one.
        assert_eq!(page_metrics(300.0, 216.0, 100.0, 100.0, 12).pages, 2);
    }

    #[test]
    fn wheel_flips_pages_at_30() {
        assert_eq!(wheel_page_step(1, -29.0), (1, -29.0));
        assert_eq!(wheel_page_step(1, -30.0), (2, 0.0));
        assert_eq!(wheel_page_step(1, 30.0), (0, 0.0));
        assert_eq!(wheel_page_step(0, 45.0), (0, 0.0));
        assert_eq!(wheel_page_step(1, 29.5), (1, 29.5));
    }

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn reorder_forward_and_back() {
        // Forward: the icon lands after the target.
        let mut l = v(&["a", "b", "c", "d"]);
        apply_reorder(&mut l, "a".into(), "c", true);
        assert_eq!(l, v(&["b", "c", "a", "d"]));
        // Back: the icon lands before the target.
        let mut l = v(&["a", "b", "c", "d"]);
        apply_reorder(&mut l, "d".into(), "b", false);
        assert_eq!(l, v(&["a", "d", "b", "c"]));
        // Paths match without regard to case.
        let mut l = v(&["C:\\A", "C:\\B"]);
        apply_reorder(&mut l, "c:\\a".into(), "c:\\b", true);
        assert_eq!(l, v(&["C:\\B", "c:\\a"]));
        // A target missing from the list: the icon goes last.
        let mut l = v(&["a", "b"]);
        apply_reorder(&mut l, "a".into(), "zzz", false);
        assert_eq!(l, v(&["b", "a"]));
    }

    #[test]
    fn move_to_end_rules() {
        let mut l = v(&["a", "b", "c"]);
        assert!(move_to_end(&mut l, "A"));
        assert_eq!(l, v(&["b", "c", "a"]));
        // Already last: nothing changes.
        assert!(!move_to_end(&mut l, "a"));
        assert_eq!(l, v(&["b", "c", "a"]));
        // Not in the list: nothing changes.
        assert!(!move_to_end(&mut l, "x"));
        assert_eq!(l, v(&["b", "c", "a"]));
    }

    #[test]
    fn back_goes_up_but_not_above_the_root() {
        assert_eq!(back_target("C:\\Docs", "C:\\Docs\\Photos\\2020"), Some("C:\\Docs\\Photos".to_string()));
        // One level below the root: back is the box's own folder (None).
        assert_eq!(back_target("C:\\Docs", "C:\\Docs\\Photos"), None);
        // A trailing slash on the root makes no difference.
        assert_eq!(back_target("C:\\Docs\\", "C:\\Docs\\Photos"), None);
        assert_eq!(back_target("C:\\Docs\\", "C:\\Docs\\Photos\\2020"), Some("C:\\Docs\\Photos".to_string()));
    }

    #[test]
    fn remembered_rect_rules() {
        let stored = [100.0, 100.0, 300.0, 200.0];
        // Nothing changed.
        assert_eq!(remembered_rect(stored, (100.0, 100.0), (300.0, 200.0), true), None);
        // Under half a point: ignored.
        assert_eq!(remembered_rect(stored, (100.4, 100.0), (300.0, 200.4), true), None);
        // Moved.
        assert_eq!(remembered_rect(stored, (150.0, 120.0), (300.0, 200.0), true), Some([150.0, 120.0, 300.0, 200.0]));
        // A rolled-up box keeps its stored height.
        assert_eq!(remembered_rect(stored, (100.0, 100.0), (320.0, 40.0), false), Some([100.0, 100.0, 320.0, 200.0]));
        assert_eq!(remembered_rect(stored, (100.0, 100.0), (300.0, 40.0), false), None);
        // A window narrower than 10 is not stored.
        assert_eq!(remembered_rect(stored, (100.0, 100.0), (8.0, 200.0), true), None);
    }

    #[test]
    fn grips_and_minimum_size() {
        assert_eq!(grip_size(1, (300.0, 200.0), (10.0, 20.0)), (310.0, 200.0));
        assert_eq!(grip_size(2, (300.0, 200.0), (10.0, 20.0)), (300.0, 220.0));
        assert_eq!(grip_size(3, (300.0, 200.0), (10.0, 20.0)), (310.0, 220.0));
        assert_eq!(resized_size(50.0, 20.0), (120.0, 60.0));
        assert_eq!(resized_size(500.0, 400.0), (500.0, 400.0));
    }

    #[test]
    fn page_numbers() {
        assert_eq!(page_count([0u32, 0].into_iter(), 0), 1);
        assert_eq!(page_count([0u32, 2].into_iter(), 0), 3);
        // The page shown now counts even when no box is on it.
        assert_eq!(page_count([0u32].into_iter(), 3), 4);
        assert_eq!(page_count(std::iter::empty(), 0), 1);
        assert_eq!(next_page(0, 1, 3), 1);
        assert_eq!(next_page(2, 1, 3), 0);
        assert_eq!(next_page(0, -1, 3), 2);
        assert_eq!(next_page(1, 5, 3), 0);
    }

    #[test]
    fn typed_key_table() {
        use TypedCmd::*;
        let t = |m, v| typed_command(m, v, 1);
        assert_eq!(t(1, 0x0D), ShowProperties);
        assert_eq!(t(4, 0x2E), DeletePermanently);
        assert_eq!(t(4, 0x79), ItemMenu);
        assert_eq!(t(0, 0x5D), ItemMenu);
        assert_eq!(t(6, 0x4E), NewFolder);
        assert_eq!(t(2, 0x09), CycleTab(1));
        assert_eq!(t(6, 0x09), CycleTab(-1));
        assert_eq!(t(0, 0x09), Nothing);
        assert_eq!(t(0, 0x0D), OpenSelected);
        assert_eq!(t(0, 0x1B), ClearSelection);
        for vk in 0x25..=0x28 {
            assert_eq!(t(0, vk), Arrow);
        }
        assert_eq!(t(0, 0x2E), Delete);
        assert_eq!(t(0, 0x71), Rename);
        assert_eq!(t(2, 0x41), SelectAll);
        assert_eq!(t(2, 0x43), Copy);
        assert_eq!(t(2, 0x58), Cut);
        assert_eq!(t(2, 0x56), Paste);
        assert_eq!(t(2, 0x5A), Undo);
        assert_eq!(t(2, 0x59), Redo);
        // Bits above Alt/Ctrl/Shift are ignored.
        assert_eq!(t(0x8 | 2, 0x56), Paste);
        // Other modified keys do nothing.
        assert_eq!(t(2, 0x42), Nothing);
        assert_eq!(t(1, 0x41), Nothing);
        assert_eq!(t(4, 0x41), Nothing);
        assert_eq!(t(2, 0x5D), Nothing);
        // Plain letters and digits depend on the mode, lower-cased.
        assert_eq!(typed_command(0, 'A' as u32, 1), TypeAhead('a'));
        assert_eq!(typed_command(0, '7' as u32, 2), Search('7'));
        assert_eq!(typed_command(0, 'A' as u32, 0), Nothing);
        assert_eq!(typed_command(0, 'A' as u32, 3), Nothing);
        // Non-alphanumeric plain keys do nothing.
        assert_eq!(t(0, 0x20), Nothing);
        // (The code is taken as a character: 0x70 is 'p', as it always was.)
        assert_eq!(t(0, 0x70), TypeAhead('p'));
    }

    fn fbox(id: u64, x: f32, auto: bool) -> Fence {
        Fence { id, rect: [x, 0.0, 100.0, 100.0], auto_sort: auto, ..Fence::default() }
    }

    #[test]
    fn drop_items_branches() {
        use DropDecision::*;
        let mut folder = fbox(3, 300.0, false);
        folder.folder = Some("C:\\Docs".into());
        let mut widget = fbox(4, 400.0, false);
        widget.widget = Some(crate::model::WidgetConfig { kind: "clock".into(), data: serde_json::json!({}) });
        let mut plain = fbox(2, 100.0, false);
        plain.sel_tab = 1;
        let mut shelf = fbox(6, 600.0, false);
        shelf.widget = Some(crate::model::WidgetConfig { kind: "shelf".into(), data: serde_json::json!({}) });
        let fences = vec![fbox(1, 0.0, false), plain, fbox(5, 200.0, true), folder, widget, shelf];
        let d = |from, x, hide, auto, folders| drop_items_decision(&fences, from, (x, 50.0), hide, auto, folders);
        // Onto a Shelf: their paths go on it; the shelf itself ignores its own icons.
        assert_eq!(d(1, 650.0, false, true, true), IntoShelf(6));
        assert_eq!(d(6, 650.0, false, true, true), Ignore);
        // Onto the source itself, a widget, or a folder box without folder support: nothing.
        assert_eq!(d(1, 50.0, false, true, true), Ignore);
        assert_eq!(d(1, 450.0, false, true, true), Ignore);
        assert_eq!(d(1, 350.0, false, true, false), Ignore);
        // Onto a folder box: into its folder.
        assert_eq!(d(1, 350.0, false, true, true), IntoFolder("C:\\Docs".into()));
        // The folder box it came from is not a folder target (and ignores the drop).
        assert_eq!(d(3, 350.0, false, true, true), Ignore);
        // Onto a plain box: into it, in its selected tab; the edge counts as inside.
        assert_eq!(d(1, 150.0, false, true, true), MoveTo { id: 2, tab: 1 });
        // Onto the auto-sort box or the bare desktop: out of their box.
        assert_eq!(d(1, 250.0, false, true, true), RemoveFromSource);
        assert_eq!(d(1, 900.0, false, true, true), RemoveFromSource);
        // Bare desktop with Windows' icons hidden and no auto-sort box: they stay.
        assert_eq!(d(1, 900.0, true, false, true), Ignore);
        assert_eq!(d(1, 900.0, true, true, true), RemoveFromSource);
    }

    #[test]
    fn tab_drop_targets() {
        let names: Vec<String> = ["Docs", "Pics", "Folders", "Other"].iter().map(|s| s.to_string()).collect();
        let rules = ["Docs", "Pics"];
        // Plain tabs: wherever the pointer is; not over a tab: nowhere.
        assert_eq!(tab_drop_target(&names, &[], false, Some(2), 0), Some(2));
        assert_eq!(tab_drop_target(&names, &[], false, None, 0), None);
        // Tabs by kind: a rule tab goes onto a rule tab as is...
        assert_eq!(tab_drop_target(&names, &rules, true, Some(1), 0), Some(1));
        // ...and onto Folders / Other it goes after the last rule tab.
        assert_eq!(tab_drop_target(&names, &rules, true, Some(3), 0), Some(1));
        // The tabs that are not rules never move.
        assert_eq!(tab_drop_target(&names, &rules, true, Some(0), 2), None);
        // No rule tab at all: stays on the tab it is over.
        assert_eq!(tab_drop_target(&names, &[], true, Some(3), 0), None);
    }
}
