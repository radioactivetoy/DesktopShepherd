//! One box's window (`fence_window`): hover-to-open, move/resize bookkeeping, title, tabs, content (icon grid,
//! Details rows, widgets), grips and the drop reports for files dragged in from other programs.

use super::*;

/// One box's window. Returns (layout changed, desktop should be re-read).
#[allow(clippy::too_many_arguments)]
pub(super) fn fence_window(
    ctx: &egui::Context,
    fence: &mut Fence,
    desk: &DeskState,
    icons: &mut IconCache,
    st: &mut UiState,
    actions: &mut Vec<Act>,
    hover: roll::HoverOpen,
) -> (bool, bool) {
    let mut dirty = false;
    let mut wake = false;

    log_frame_debug(ctx, fence, st);
    // Files from another program are being dragged over this box: where in it (box points).
    #[cfg(windows)]
    let ole_hover = crate::droptarget::hover_in(fence.id);
    #[cfg(not(windows))]
    let ole_hover: Option<Pos2> = None;
    #[cfg(windows)]
    let link_for_widget = links_room(fence) && crate::droptarget::link_hover(fence.id);
    #[cfg(not(windows))]
    let link_for_widget = false;
    let hovering_files = ole_hover.is_some() && (fence.widget.is_none() || link_for_widget || is_shelf(fence));
    let files_over = hovering_files || icons_dragged_over(ctx, fence, st);
    let (pointer_inside, any_down, open) = update_hover_open(ctx, fence, st, hover, files_over);
    let roll = roll_box(ctx, fence, st, open);
    // While it rolls up it is still drawn as an open box, cut off at the height reached.
    let showing_full = open || roll.moving;
    track_focus_and_size(ctx, fence, st);
    if remember_box_rect(ctx, fence, st, any_down, roll.unsettled) {
        dirty = true;
    }
    if take_ole_drops(ctx, fence, actions) {
        wake = true;
    }
    // The folder icon under those files (filled in by the icon grid below).
    let mut drop_folder: Option<Spot> = None;

    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        let ppp = ctx.pixels_per_point();
        // The part of the window the box shows, and its full size (the contents are laid out in that,
        // so they stay put while the box rolls). Both are the window itself at rest.
        let seen = Rect::from_min_size(rect.min, Vec2::new(rect.width(), roll.height.unwrap_or(rect.height())));
        let full = if roll.unsettled { Rect::from_min_size(rect.min, Vec2::new(rect.width(), rect.height().max(fence.rect[3]))) } else { rect };
        // Where the box is on screen right now (points).
        let mut current = current_box_rect(ctx, fence, st, rect, ppp);
        let screen = current;
        current.max.y = current.min.y + seen.height();
        paint_box_background(&painter, fence, st, seen, full, current, ppp, showing_full, pointer_inside, hovering_files);
        clear_stale_icon_drag(ctx, st);
        paint_landing_outline(&painter, fence, st, seen, current, ppp);
        box_background_click(ctx, ui, fence, st, seen, current, ppp);

        let tabs_data = tabs_for(fence, desk, st);
        let tabs = &tabs_data.tabs;
        let tab_count = if fence.widget.is_some() { 1 } else { tabs.len() };
        let mut a = fv::areas_x(fence, showing_full, seen, tab_count, 1.0);
        // Rolling: the title follows the edge; the tabs and contents keep their open places.
        let mut content_clip = None;
        if showing_full && roll.unsettled {
            let open_areas = fv::areas_x(fence, true, full, tab_count, 1.0);
            let mut clip = seen;
            if fence.title_pos == TitlePos::Bottom {
                clip.max.y = a.title.min.y;
            }
            content_clip = Some(clip);
            a.content = open_areas.content;
            a.tabs = if fv::tabs_in_title_row(fence, tab_count) { Some(a.title) } else { open_areas.tabs };
        }

        if title_bar(ctx, ui, &painter, fence, st, a.title, tabs, showing_full, pointer_inside, current, ppp, hover, actions) {
            dirty = true;
        }
        if rename_box_or_tab(ui, fence, st, seen) {
            dirty = true;
        }

        if !showing_full {
            return;
        }
        // Nothing below the rolling edge is drawn or can be clicked.
        let painter = match content_clip {
            Some(clip) => {
                ui.set_clip_rect(ui.clip_rect().intersect(clip));
                painter.with_clip_rect(clip)
            }
            None => painter,
        };

        // The strip of names when this box is in a group (takes its height off the top of the content).
        group_row(ctx, ui, fence.id, (fence.tab_style, fence.group_dots), st, actions, &mut a.content);

        // Tabs.
        let sel = fence.sel_tab.min(tabs.len().saturating_sub(1));
        if let Some(strip) = a.tabs {
            if tabs_strip(ctx, ui, &painter, fence, desk, st, strip, tabs, sel) {
                dirty = true;
            }
        }

        // Widget content.
        if let Some(wc) = fence.widget.as_mut() {
            widget_content(ctx, ui, wc, fence.id, a.content, desk, icons, st, actions);
        } else if let Some((_, items)) = tabs.get(sel) {
            let item_keys: &[String] = tabs_data.keys.get(sel).map(|k| k.as_slice()).unwrap_or(&[]);
            if ctrl_wheel_zoom(ui, fence, st) {
                dirty = true;
            }
            // Icon grid, or (Details view) one row per item. Both go through `fv_layout::layout_grid`
            // and the one item loop below, so selecting, dragging, dropping, renaming and scrolling
            // are the same code for both.
            let GridMetrics { details, cell, group, style, icon, manual, paged } = grid_metrics(fence, desk.spacing, a.content.width());
            let group_runs: &[(usize, String)] = tabs_data.runs.get(sel).map(|r| r.as_slice()).unwrap_or(&[]);
            let mut content = a.content;
            path_row(ui, fence, actions, &mut content, a.content);
            if details && details_header_row(ui, fence, &mut content) {
                dirty = true;
            }
            let PageInfo { page_n, page_h, pages } = if paged { paging(ctx, ui, fence.id, sel, st, items, &mut content, a.content, cell) } else { PageInfo::default() };
            let mut child = ui.new_child(UiBuilder::new().max_rect(content).layout(egui::Layout::top_down(Align::Min)));
            let area = scroll_area_for(fence.id, sel, paged, page_n, page_h);
            area
                .show(&mut child, |ui| {
                    let width = ui.available_width();
                    // Where every item and group heading goes (icons grid or details rows).
                    let lay = fv_layout::layout_grid(items.len(), group_runs, width, cell, details, fv_layout::GROUP_HEADING_H);
                    let cols = lay.cols;
                    let dcols = fv_layout::detail_columns(width, 1.0);
                    // The whole grid area also takes drags on empty space: a selection rectangle.
                    let grid_h = lay.height.max(ui.available_height()).max(pages as f32 * page_h);
                    let (grid, band) = ui.allocate_exact_size(Vec2::new(width, grid_h), Sense::click_and_drag());
                    // Alt + drag on empty space carries the box instead of drawing the rectangle.
                    let alt_move = band.drag_started() && ui.input(|i| i.modifiers.alt) && !fence.locked;
                    if alt_move {
                        start_box_move(ctx, fence.id, st, current, ppp);
                    }
                    if band.drag_stopped() && st.drag.as_ref().map(|d| d.0) == Some(fence.id) {
                        finish_box_move(st, fence.id);
                    }
                    if band.drag_started() && !alt_move {
                        if let Some(p) = band.interact_pointer_pos() {
                            st.band = Some((fence.id, p));
                            if !ui.input(|i| i.modifiers.ctrl) {
                                st.selection.clear();
                            }
                        }
                    }
                    if band.clicked() {
                        st.selection.clear();
                        st.selected = None;
                    }
                    // Right-click on empty space: the box menu.
                    if band.secondary_clicked() {
                        open_menu(ctx, st, MenuTarget::Fence(fence.id));
                    }
                    let band_rect = match (st.band, band.dragged(), band.interact_pointer_pos()) {
                        (Some((id, start)), true, Some(now)) if id == fence.id => Some(Rect::from_two_pos(start, now)),
                        _ => None,
                    };
                    if band.drag_stopped() {
                        st.band = None;
                    }
                    // Only rebuilt when the order or the column count changed.
                    let same = st.grid_order.get(&fence.id).map(|(old, c, slots)| *c == cols && *slots == lay.slots && old.len() == items.len() && old.iter().zip(items.iter()).all(|(a, b)| *a == b.path)).unwrap_or(false);
                    if !same {
                        st.grid_order.insert(fence.id, (items.iter().map(|i| i.path.clone()).collect(), cols, lay.slots.clone()));
                    }
                    let mut reorder: Option<(String, String)> = None;
                    // Icons dragged inside this box: the folder (or folder shortcut) under them,
                    // whether they were dropped into it this frame, and where the icons are.
                    let own_drag = st.item_drag.as_ref().filter(|d| d.0 == fence.id).map(|d| d.1.clone());
                    let mut drag_found: Option<Spot> = None;
                    let mut dropped_into = false;
                    let mut item_rects: Vec<Rect> = Vec::new();
                    let clip = ui.clip_rect();
                    // Group headings (name, count, a thin line), only those in view.
                    for (hr, k) in &lay.headings {
                        let hr = hr.translate(grid.min.to_vec2());
                        if !hr.intersects(clip) {
                            continue;
                        }
                        let end = group_runs.get(k + 1).map(|r| r.0).unwrap_or(items.len());
                        let label = format!("{} ({})", fv_layout::group_title(group, &group_runs[*k].1), end.saturating_sub(group_runs[*k].0));
                        fv_layout::paint_group_heading(ui.painter(), hr, &label, &style, 1.0);
                    }
                    for (i, it) in items.iter().enumerate() {
                        let cr = lay.slots[i].translate(grid.min.to_vec2());
                        if st.scroll_to.as_deref().map(|k| it.path.eq_ignore_ascii_case(k)).unwrap_or(false) {
                            ui.scroll_to_rect(cr, Some(Align::Center));
                            st.scroll_to = None;
                        }
                        if !cr.intersects(clip) {
                            continue; // off-screen: skip work
                        }
                        let resp = ui.interact(cr, ui.id().with(("item", &it.path)), Sense::click_and_drag());
                        item_rects.push(cr);
                        // Files from another program, or icons dragged in this box, over a folder (or a
                        // shortcut to one, e.g. a NAS share): they would go into it; over a program:
                        // it would open them.
                        let dragged_self = own_drag.as_ref().map(|d| d.iter().any(|p| p.eq_ignore_ascii_case(&it.path))).unwrap_or(false);
                        let over = ole_hover.or_else(|| own_drag.as_ref().filter(|_| !dragged_self).and_then(|_| ui.ctx().pointer_latest_pos()));
                        if over.map(|p| cr.contains(p) && clip.contains(p)).unwrap_or(false) {
                            if let Some(t) = drop_spot(it) {
                                if ole_hover.is_some() {
                                    drop_folder = Some(t);
                                } else {
                                    drag_found = Some(t);
                                }
                                ui.painter().rect(cr.shrink(2.0), egui::CornerRadius::same(6), Color32::from_rgba_unmultiplied(76, 194, 255, 50), egui::Stroke::new(2.0_f32, accent()), egui::StrokeKind::Inside);
                            }
                        }
                        let fallback_key;
                        let key: &String = match item_keys.get(i) {
                            Some(k) => k,
                            None => {
                                fallback_key = it.path.to_lowercase();
                                &fallback_key
                            }
                        };
                        if let Some(b) = band_rect {
                            if b.intersects(if details { cr.shrink2(Vec2::new(8.0, 4.0)) } else { cr.shrink(8.0) }) {
                                st.selection.insert(key.clone());
                            }
                        }
                        let selected = st.selection.contains(key);
                        let hl = if selected { 50 } else if resp.hovered() { 22 } else { 0 };
                        let renaming_this = st.icon_rename.as_ref().map(|r| r.box_id == fence.id && r.path.eq_ignore_ascii_case(&it.path)).unwrap_or(false);
                        if details {
                            fv_layout::paint_row(ui.painter(), icons, it, cr, &dcols, 1.0, hl, &style, resp.hovered(), selected, !renaming_this);
                            if renaming_this {
                                // The name's own place in the row.
                                let h = style.size * 1.45 + 6.0;
                                let name_box = Rect::from_min_max(Pos2::new(cr.min.x + dcols.name.0 - 3.0, cr.center().y - h / 2.0), Pos2::new(cr.min.x + dcols.name.1 + 4.0, cr.center().y + h / 2.0));
                                rename_in_place(ui, st, actions, name_box, Align::LEFT, &style);
                            }
                        } else if renaming_this {
                            let plain = fv::TextStyle { captions: false, ..style.clone() };
                            fv::paint_item(ui.painter(), icons, it, cr, icon, 1.0, hl, &plain, resp.hovered(), selected);
                            if style.name_right {
                                // To the right of the icon, as wide as what is left of the cell.
                                let h = style.size * 1.45 + 6.0;
                                let name_box = Rect::from_min_max(Pos2::new(cr.min.x + 8.0 + icon + 4.0, cr.center().y - h / 2.0), Pos2::new(cr.max.x - 2.0, cr.center().y + h / 2.0));
                                rename_in_place(ui, st, actions, name_box, Align::LEFT, &style);
                            } else {
                                // Under the icon, as wide as the cell.
                                let top = cr.min.y + 6.0 + icon + 2.0;
                                let name_box = Rect::from_min_max(Pos2::new(cr.min.x + 1.0, top), Pos2::new(cr.max.x - 1.0, top + style.size * 1.45 + 6.0));
                                rename_in_place(ui, st, actions, name_box, Align::Center, &style);
                            }
                        } else {
                            fv::paint_item(ui.painter(), icons, it, cr, icon, 1.0, hl, &style, resp.hovered(), selected);
                        }
                        if resp.clicked() {
                            // Click: just this icon; Ctrl+click: add or remove it.
                            let ctrl = ui.input(|i| i.modifiers.ctrl);
                            fence_logic::apply_click(&mut st.selection, key, ctrl);
                            st.selected = Some(it.path.clone());
                        }
                        // Drag icons into another box (or onto the desktop to take them out).
                        if resp.drag_started() {
                            if !st.selection.contains(key) {
                                st.selection.clear();
                                st.selection.insert(key.clone());
                            }
                            let paths: Vec<String> = items.iter().filter(|x| st.selection.contains(&x.path.to_lowercase())).map(|x| x.path.clone()).collect();
                            if debug_flag(3) {
                                storage::log_line(&format!("icon drag start from box {}: {:?}", fence.id, paths));
                            }
                            st.item_drag = Some((fence.id, paths));
                            // A see-through picture of the icon flies with the mouse while dragging.
                            // Loaded on the picture's own thread: a slow shortcut (network drive)
                            // never freezes the boxes.
                            let ppp = ctx.pixels_per_point();
                            let px = (icon * ppp).round() as u32;
                            if let Some(old) = st.drag_image.take() {
                                old.destroy();
                            }
                            st.drag_image = Some(ghost::begin_icon_drag(it.path.clone(), px));
                        }
                        if resp.dragged() && st.item_drag.as_ref().map(|d| d.1.len() > 1 || st.drag_image.is_none()).unwrap_or(false) {
                            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                            if let Some(p) = resp.interact_pointer_pos() {
                                let n = st.item_drag.as_ref().map(|d| d.1.len()).unwrap_or(1);
                                let label = if n == 1 { it.name.clone() } else { tf("{} items", &[&n]) };
                                let g = ui.painter().layout_no_wrap(label, egui::FontId::proportional(12.0), Color32::WHITE);
                                let r = Rect::from_min_size(p + Vec2::new(14.0, 14.0), g.size() + Vec2::new(12.0, 6.0));
                                let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.id().with("dragbadge")));
                                top.rect_filled(r, egui::CornerRadius::same(4), Color32::from_rgba_unmultiplied(40, 40, 44, 230));
                                top.galley(r.min + Vec2::new(6.0, 3.0), g, Color32::WHITE);
                            }
                        }
                        // Dragged out over another program's window (File Explorer, mail...): hand the
                        // files to Windows' own drag, so that program can take them.
                        if resp.dragged() && st.item_drag.is_some() {
                            let h = if fence.expanded { fence.rect[3] } else { ROLLED_HEIGHT };
                            let here = Rect::from_min_size(Pos2::new(fence.rect[0], fence.rect[1]), Vec2::new(fence.rect[2], h));
                            let outside = desktop::cursor_points(desktop::system_scale()).map(|c| !here.contains(c)).unwrap_or(false);
                            if outside && desktop::other_program_under_cursor() {
                                if let Some(img) = st.drag_image.take() {
                                    img.destroy();
                                }
                                if let Some((from, paths)) = st.item_drag.take() {
                                    actions.push(Act::DragOut { from, paths, effects: 7 });
                                }
                            }
                        }
                        if resp.drag_stopped() {
                            if let Some(img) = st.drag_image.take() {
                                img.destroy();
                            }
                            if let Some((from, paths)) = st.item_drag.take() {
                                if let Some(spot) = st.drag_into.take() {
                                    match spot {
                                        // Onto a folder (or folder shortcut) in this box: into it, like on
                                        // the desktop (Ctrl copies, Shift moves, Alt makes shortcuts).
                                        Spot::Folder(dir) => {
                                            let m = ui.input(|i| i.modifiers);
                                            let op = fence_logic::drop_op_from_modifiers(m.alt, m.ctrl, m.shift);
                                            actions.push(Act::DropFiles { paths, to: from, tab: fence.sel_tab, op, folder: Some(dir) });
                                        }
                                        // Onto a program: it opens them.
                                        Spot::Program(program) => actions.push(Act::OpenWith { program, paths }),
                                        Spot::RecycleBin => actions.push(Act::RecycleFiles(paths)),
                                    }
                                    dropped_into = true;
                                } else if let Some(at) = desktop::cursor_points(desktop::system_scale()) {
                                    if debug_flag(3) {
                                        storage::log_line(&format!("icon drop from box {from} at {at:?}"));
                                    }
                                    actions.push(Act::DropItems { from, paths, at });
                                }
                            }
                        }
                        if resp.double_clicked() {
                            if fence.folder.is_some() && !fence.open_in_explorer && it.is_dir && !desktop::is_virtual(&it.path) {
                                // A folder in a folder box opens inside the box, like in a File Explorer window.
                                actions.push(Act::Browse { id: fence.id, to: Some(it.path.clone()) });
                            } else {
                                desktop::open_item(&it.path);
                                actions.push(Act::Opened(it.path.clone()));
                            }
                        }
                        if manual {
                            // The payload is the item's path, so a changed list can't break it.
                            resp.dnd_set_drag_payload(it.path.clone());
                            if let Some(src) = resp.dnd_release_payload::<String>() {
                                // (Not when the icons went into a folder.)
                                if !dropped_into && st.drag_into.is_none() {
                                    reorder = Some(((*src).clone(), it.path.clone()));
                                }
                            }
                        }
                        // Windows' right-click menu is built ahead when the mouse rests on the icon
                        // (0.5 s) or the right button goes down, so it opens at once on release.
                        #[cfg(windows)]
                        if resp.hovered() && own_drag.is_none() {
                            let pressed = ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary));
                            let shift = right_click_shift(ui);
                            let same = st.menu_hover.as_ref().map(|(p, _, _)| p.eq_ignore_ascii_case(&it.path)).unwrap_or(false);
                            if !same {
                                st.menu_hover = Some((it.path.clone(), Instant::now(), None));
                            }
                            if let Some((_, since, sent)) = st.menu_hover.as_mut() {
                                let rest = Duration::from_millis(500);
                                // (Sent again when the button goes down with Shift changed: the other menu.)
                                if (sent.is_none() && (pressed || since.elapsed() >= rest)) || (pressed && sent.is_some_and(|s| s != shift)) {
                                    *sent = Some(shift);
                                    actions.push(Act::PrepareMenu { from: fence.id, path: it.path.clone(), extended: shift });
                                    wake = true;
                                } else if sent.is_none() {
                                    ctx.request_repaint_after(rest.saturating_sub(since.elapsed()) + Duration::from_millis(10));
                                }
                            }
                        }
                        if resp.secondary_clicked() {
                            st.selected = Some(it.path.clone());
                            if !st.selection.contains(key) {
                                st.selection.clear();
                                st.selection.insert(key.clone());
                            }
                            // Windows' own menu with DesktopShepherd' entries on top (falls back to ours).
                            actions.push(Act::ItemMenu { from: fence.id, path: it.path.clone(), extended: right_click_shift(ui) });
                        }
                        // Resting on an icon: its name, type, size and date modified, like the desktop.
                        if resp.hovered() {
                            #[cfg(windows)]
                            let tip = if desktop::is_virtual(&it.path) {
                                it.name.clone()
                            } else {
                                // Built at most once a second per icon (a shortcut's target arrives a moment later).
                                thread_local!(static TIP: std::cell::RefCell<Option<(String, u64, Instant, String)>> = const { std::cell::RefCell::new(None) });
                                TIP.with(|c| {
                                    let mut c = c.borrow_mut();
                                    match c.as_ref() {
                                        Some((p, m, at, s)) if *p == it.path && *m == it.modified && at.elapsed() < Duration::from_secs(1) => s.clone(),
                                        _ => {
                                            let s = format!("{}\n{}", it.name, crate::fileops::info_tip(&it.path, &it.ext, it.is_dir, it.size, it.modified));
                                            *c = Some((it.path.clone(), it.modified, Instant::now(), s.clone()));
                                            s
                                        }
                                    }
                                })
                            };
                            #[cfg(not(windows))]
                            let tip = it.name.clone();
                            resp.on_hover_text_at_pointer(tip.trim_end());
                        }
                    }
                    if own_drag.is_some() && !dropped_into {
                        st.drag_into = drag_found;
                    }
                    // An icon dropped on empty space in a box sorted by hand: it moves to the end.
                    let mut to_end: Option<String> = None;
                    if manual && reorder.is_none() && !dropped_into {
                        let pointer = ui.ctx().pointer_latest_pos();
                        if let Some(src) = band.dnd_release_payload::<String>() {
                            if pointer.map(|p| !item_rects.iter().any(|r| r.contains(p))).unwrap_or(false) {
                                to_end = Some((*src).clone());
                            }
                        }
                    }
                    if let Some(moving) = to_end {
                        if let Some(tab) = fence.tabs.get_mut(sel) {
                            if fence_logic::move_to_end(&mut tab.items, &moving) {
                                dirty = true;
                            }
                        }
                    }
                    if let Some(b) = band_rect {
                        ui.painter().rect(
                            b,
                            egui::CornerRadius::same(2),
                            Color32::from_rgba_unmultiplied(76, 194, 255, 40),
                            egui::Stroke::new(1.0_f32, accent()),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if let Some((moving, target)) = reorder {
                        // Look the items up by path in the shown list; if either is gone, do nothing.
                        let from = items.iter().position(|x| x.path.eq_ignore_ascii_case(&moving));
                        let to = items.iter().position(|x| x.path.eq_ignore_ascii_case(&target));
                        if let (Some(from), Some(to)) = (from, to) {
                            if from != to {
                                if let Some(tab) = fence.tabs.get_mut(sel) {
                                    fence_logic::apply_reorder(&mut tab.items, moving, &target, from < to);
                                    dirty = true;
                                }
                            }
                        }
                    }
                    if items.is_empty() {
                        let msg = if fence.auto_sort {
                            t("Everything on the desktop is in a box.")
                        } else {
                            t("Drag files here, or right-click an icon › Move to.")
                        };
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(msg).color(crate::ink::faint()).size(12.0));
                    }
                });
        }

        if !fence.locked && showing_full && !roll.unsettled {
            resize_grips(ctx, ui, fence, st, rect, screen, ppp);
        }
    });

    report_drop_target(fence, ole_hover, drop_folder);

    (dirty, wake)
}

/// Debug logging (flags 0 and 3), only when switched on.
fn log_frame_debug(ctx: &egui::Context, fence: &Fence, st: &UiState) {
    if debug_flag(0) && ctx.cumulative_pass_nr().is_multiple_of(120) {
        storage::log_line(&format!(
            "box {} causes: {:?} burst={:?} rect={:?}",
            fence.id,
            ctx.repaint_causes(),
            st.burst.get(&fence.id),
            ctx.input(|i| i.viewport().inner_rect)
        ));
    }
    if debug_flag(3) && ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
        storage::log_line(&format!("box {} pointer pressed={} released={} at {:?} hovered_any={} dragged={:?}", fence.id, ctx.input(|i| i.pointer.any_pressed()), ctx.input(|i| i.pointer.any_released()), ctx.input(|i| i.pointer.interact_pos()), ctx.is_pointer_over_area(), ctx.dragged_id()));
    }
}

/// Whether Shift is held for a right click: what came with the click itself (as it was at that
/// moment), else what is held now.
fn right_click_shift(ui: &egui::Ui) -> bool {
    ui.input(|i| {
        let click = i.events.iter().rev().find_map(|e| match e {
            egui::Event::PointerButton { button: egui::PointerButton::Secondary, modifiers, .. } => Some(modifiers.shift),
            _ => None,
        });
        click.unwrap_or(i.modifiers.shift)
    })
}

/// Icons carried from another box are over this one (that box holds the mouse, so this one gets
/// no mouse messages).
fn icons_dragged_over(ctx: &egui::Context, fence: &Fence, st: &UiState) -> bool {
    if (fence.widget.is_some() && !is_shelf(fence)) || !st.item_drag.as_ref().is_some_and(|d| d.0 != fence.id) {
        return false;
    }
    let ppp = ctx.pixels_per_point();
    let current = current_box_rect(ctx, fence, st, ctx.screen_rect(), ppp);
    desktop::cursor_points(ppp).is_some_and(|c| current.contains(c))
}

/// Hover-to-open for rolled-up boxes. Returns (the mouse is over this box, a mouse button is down,
/// the box is to be open, or opened by hovering).
fn update_hover_open(ctx: &egui::Context, fence: &Fence, st: &mut UiState, how: roll::HoverOpen, files_over: bool) -> (bool, bool, bool) {
    let pointer_inside = ctx.input(|i| i.pointer.has_pointer() && i.pointer.latest_pos().is_none_or(|p| roll::pointer_counts(p.y, st.rolls.get(&fence.id))));
    let any_down = ctx.input(|i| i.pointer.any_down());
    let step = if fence.expanded {
        roll::HoverStep::Close
    } else {
        let waited = st.hover_since.get(&fence.id).map(|t| t.elapsed());
        roll::hover_step(how, st.hover_open.contains(&fence.id), pointer_inside, any_down, files_over, waited)
    };
    if let roll::HoverStep::Wait(left) = step {
        // One wake at the end of the pause; leaving before that drops it.
        st.hover_since.entry(fence.id).or_insert_with(Instant::now);
        ctx.request_repaint_after(left);
    } else {
        st.hover_since.remove(&fence.id);
    }
    match step {
        roll::HoverStep::Open => {
            st.hover_open.insert(fence.id);
        }
        roll::HoverStep::Close => {
            st.hover_open.remove(&fence.id);
        }
        _ => {}
    }
    let open = fence.expanded || st.hover_open.contains(&fence.id);
    // The mouse over this box (the box redraws when it enters and leaves).
    if pointer_inside {
        st.hot_boxes.insert(fence.id);
    } else {
        st.hot_boxes.remove(&fence.id);
    }
    (pointer_inside, any_down, open)
}

/// What `roll_box` found for this frame.
#[derive(Clone, Copy)]
struct Rolling {
    /// The height to draw (None = the whole window).
    height: Option<f32>,
    /// The edge is moving.
    moving: bool,
    /// Moving, or the window is not its final size yet.
    unsettled: bool,
}

/// Rolls the box towards open or rolled up: the window grows before the box opens and shrinks after
/// it has closed, and the height drawn moves in between. Asks for frames only while it moves.
fn roll_box(ctx: &egui::Context, fence: &Fence, st: &mut UiState, open: bool) -> Rolling {
    let now = Instant::now();
    let window_h = ctx.screen_rect().height();
    let width = fence.rect[2];
    // A box seen for the first time is as its window is.
    let roll = st.rolls.entry(fence.id).or_insert_with(|| roll::Roll::settled(window_h > ROLLED_HEIGHT + 1.0));
    if roll.open != open {
        // (Without glass, over Remote Desktop or with Windows' animations off, it just jumps.)
        let animate = st.animate && st.glass && crate::regional::animations() && !crate::regional::remote_session();
        roll.turn(open, animate, now);
        st.burst.insert(fence.id, 15);
        if open {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(width, fence.rect[3])));
        }
    }
    roll.window_full(window_h >= fence.rect[3] - 2.0, now);
    let (moving, unsettled) = (roll.moving(now), roll.unsettled(now));
    let height = if unsettled {
        Some(roll.height(ROLLED_HEIGHT, fence.rect[3], now).min(window_h))
    } else if !open && window_h > ROLLED_HEIGHT + 1.0 {
        // Closed: the window gets its small size now.
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(width, ROLLED_HEIGHT)));
        Some(ROLLED_HEIGHT)
    } else {
        None
    };
    roll.drawn = height.unwrap_or(window_h);
    roll.busy = moving;
    st.drawn_height = height;
    if moving {
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    Rolling { height, moving, unsettled }
}

/// Keeps the hover time, the focus state and the size-change redraw burst of this box up to date.
fn track_focus_and_size(ctx: &egui::Context, fence: &Fence, st: &mut UiState) {
    // Part of the desktop: clicking doesn't bring it forward; after typing in it, back down.
    if ctx.input(|i| i.pointer.has_pointer()) {
        st.hover_at.insert(fence.id, Instant::now());
    }
    let has_focus = ctx.input(|i| i.viewport().focused).unwrap_or(false);
    if has_focus {
        st.focused.insert(fence.id);
    } else if st.focused.remove(&fence.id) {
        if let Some(h) = st.hwnds.get(&fence.id) {
            desktop::send_to_bottom(*h);
        }
    }
    // After a size change, redraw a few frames so new areas are painted at once. (Moving needs
    // no redraw: Windows moves the composed box as it is.)
    if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
        let resized = st.sizes.get(&fence.id).map(|o| (o.size() - r.size()).length() > 0.5).unwrap_or(true);
        st.sizes.insert(fence.id, r);
        if resized {
            st.burst.insert(fence.id, 12);
        }
    }
    if let Some(b) = st.burst.get_mut(&fence.id) {
        if *b > 0 {
            *b -= 1;
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    // The box draws its own rounded corners (with the glass behind them), so Windows must not
    // re-round or outline the window: then the box looks exactly the same at rest as its
    // see-through copy does while being dragged.
    // (done by handle in show_fences, right after the box's frame)
}

/// Remember where the person moved or resized the box. Returns true when the saved rectangle changed.
fn remember_box_rect(ctx: &egui::Context, fence: &mut Fence, st: &mut UiState, any_down: bool, rolling: bool) -> bool {
    let mut dirty = false;
    if !any_down {
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            if let Some(nr) = fence_logic::remembered_rect(fence.rect, (r.min.x, r.min.y), (r.width(), r.height()), fence.expanded && !rolling) {
                fence.rect = nr;
                dirty = true;
                if st.moved_by_person.remove(&fence.id) {
                    st.rebind.insert(fence.id);
                }
            }
        }
    }
    dirty
}

/// Files dragged in from another program (Explorer, 7-Zip...) join the current tab; ones not on
/// the desktop yet are moved or copied there first (`Act::DropFiles`). Returns true when the
/// desktop should be re-read.
fn take_ole_drops(ctx: &egui::Context, fence: &Fence, actions: &mut Vec<Act>) -> bool {
    let dropped: Vec<String> = ctx.input(|i| {
        i.raw.dropped_files.iter().filter_map(|f| f.path.as_ref().map(|p| p.to_string_lossy().to_string())).collect()
    });
    if !dropped.is_empty() && fence.widget.is_none() {
        // What to do and where (a folder icon, or a folder box's folder), as the pointer showed.
        #[cfg(windows)]
        let (op, spot) = crate::droptarget::take_last_drop(fence.id).map(|(o, s)| (drop_op_code(o), s)).unwrap_or((0, None));
        #[cfg(not(windows))]
        let (op, spot): (u8, Option<Spot>) = (0, None);
        match spot {
            Some(Spot::Program(program)) => actions.push(Act::OpenWith { program, paths: dropped }),
            Some(Spot::RecycleBin) => actions.push(Act::RecycleFiles(dropped)),
            Some(Spot::Folder(dir)) => actions.push(Act::DropFiles { paths: dropped, to: fence.id, tab: fence.sel_tab, op, folder: Some(dir) }),
            None => actions.push(Act::DropFiles { paths: dropped, to: fence.id, tab: fence.sel_tab, op, folder: fence.shown_folder().cloned() }),
        }
        return true;
    }
    false
}

/// A Shelf widget with room for another file.
fn is_shelf(fence: &Fence) -> bool {
    fence.widget.as_ref().is_some_and(|w| w.kind == "shelf" && !crate::shelf::is_full(&w.data))
}

/// A Links widget with room for another link.
#[cfg(windows)]
fn links_room(fence: &Fence) -> bool {
    fence.widget.as_ref().is_some_and(|w| w.kind == "links" && !crate::widgets::links_full(&w.data))
}

/// Files from another program over this box: tell the drop where they would go (the pointer
/// then shows move / copy / shortcut for that place).
fn report_drop_target(fence: &Fence, ole_hover: Option<Pos2>, drop_folder: Option<Spot>) {
    #[cfg(windows)]
    if ole_hover.is_some() {
        use crate::droptarget::Target;
        let target = if is_shelf(fence) {
            Target::Shelf
        } else if links_room(fence) {
            Target::Links
        } else if fence.widget.is_some() {
            Target::Refuse
        } else if drop_folder == Some(Spot::RecycleBin) {
            Target::RecycleBin
        } else if let Some(Spot::Program(p)) = &drop_folder {
            Target::Program(p.clone())
        } else if let Some(f) = drop_folder.and_then(|s| if let Spot::Folder(f) = s { Some(f) } else { None }).or_else(|| fence.shown_folder().cloned()) {
            Target::Folder(f)
        } else {
            Target::Desktop
        };
        crate::droptarget::set_target(fence.id, target);
    }
    #[cfg(not(windows))]
    let _ = (fence, ole_hover, drop_folder);
}

/// Where the box is on screen right now (points).
fn current_box_rect(ctx: &egui::Context, fence: &Fence, st: &UiState, rect: Rect, ppp: f32) -> Rect {
    st.hwnds
        .get(&fence.id)
        .and_then(|h| desktop::client_rect_points(*h, ppp))
        .or_else(|| ctx.input(|i| i.viewport().inner_rect))
        .unwrap_or_else(|| Rect::from_min_size(Pos2::new(fence.rect[0], fence.rect[1]), rect.size()))
}

/// The box's background: with glass only the border (Windows draws the glass), without glass a
/// solid dark background with the tint and border; the picture behind the icons, and the blue
/// outline while files from another program are dragged over the box.
#[allow(clippy::too_many_arguments)]
fn paint_box_background(painter: &egui::Painter, fence: &Fence, st: &UiState, rect: Rect, full: Rect, current: Rect, ppp: f32, showing_full: bool, pointer_inside: bool, hovering_files: bool) {
    // The picture behind the icons (inside the rounded corners, under everything else the box draws).
    let box_picture = if showing_full { st.box_pics.get(&fence.id).and_then(|e| e.tex.clone()) } else { None };
    if st.glass {
        // Only the border: Windows draws the glass, tint and rounded corners. Drawn on the very
        // edge, so no glass shows outside it.
        // Acrylic look: the program's own blurred wallpaper and the tint over it, under everything.
        if fence.uses_wall_blur() {
            let px = [current.min.x * ppp, current.min.y * ppp, current.max.x * ppp, current.max.y * ppp];
            if crate::backdrop::paint_wall_blur(painter, fence, rect, px, &st.wall_blur, 1.0) {
                // "Greyer background": a veil of the wallpaper's own average grey takes some colour out of the
                // blurred picture (a light wallpaper gets a light veil, a dark one a dark veil).
                if fence.blur_gray > 0 {
                    let g = crate::backdrop::brightness([px[0] as i32, px[1] as i32, px[2] as i32, px[3] as i32]).unwrap_or(0.4).clamp(0.0, 1.0);
                    let v = (g * 255.0).round() as u8;
                    painter.rect_filled(rect, fv::corner_cr(fence, 1.0, 0.0), Color32::from_rgba_unmultiplied(v, v, v, (fence.blur_gray.min(100) as f32 * 2.55).round() as u8));
                }
                fv::paint_tint(painter, fence, rect, 1.0);
            }
        }
        // (The picture keeps the open box's size, so it does not zoom while the box rolls.)
        if let Some(tex) = &box_picture {
            fv_layout::paint_box_picture(&painter.with_clip_rect(rect), fence, full, tex, 1.0);
        }
        fv::paint_body_overlays(painter, fence, rect, 1.0);
        fv::paint_border(painter, fence, rect, 1.0, pointer_inside);
        if fence.raised {
            fv::paint_raised(painter, rect.shrink(0.5), fv::scaled_radii(fence, 1.0), 1.0);
        }
    } else {
        // No glass available: a solid dark background with the box's tint and border.
        painter.rect_filled(rect, 0.0, Color32::from_rgb(30, 30, 34));
        if let Some(tex) = &box_picture {
            fv_layout::paint_box_picture(painter, fence, rect, tex, 1.0);
        }
        fv::paint_background_h(painter, fence, rect, 1.0, pointer_inside);
    }
    if hovering_files && !fence.auto_sort {
        painter.rect_stroke(
            rect.shrink(2.0),
            egui::CornerRadius::same(6),
            egui::Stroke::new(2.0_f32, Color32::from_rgb(90, 170, 255)),
            egui::StrokeKind::Inside,
        );
    }
}

/// Safety net: an icon drag whose end was never reported (icon vanished mid-drag) is
/// cleared once the button has been up for half a second, so a normal drop (handled on
/// drag_stopped, within a frame or two) always goes first. Wall time, not pass numbers:
/// every box's frame is a pass of the shared context.
fn clear_stale_icon_drag(ctx: &egui::Context, st: &mut UiState) {
    if st.item_drag.is_some() || st.drag_image.is_some() {
        if ghost::primary_button_down() {
            st.drag_up_since = None;
        } else {
            let since = *st.drag_up_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_millis(500) {
                st.item_drag = None;
                if let Some(img) = st.drag_image.take() {
                    img.destroy();
                }
                st.drag_up_since = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(550));
            }
        }
    } else {
        st.drag_up_since = None;
    }
}

/// Icons being dragged over this box from another one: show where they will land.
fn paint_landing_outline(painter: &egui::Painter, fence: &Fence, st: &UiState, rect: Rect, current: Rect, ppp: f32) {
    if let Some((from, _)) = st.item_drag.as_ref() {
        let accepts = *from != fence.id && !fence.auto_sort && (fence.widget.is_none() || is_shelf(fence)) && fence.folder.is_none();
        if accepts && desktop::cursor_points(ppp).map(|c| current.contains(c)).unwrap_or(false) {
            painter.rect_stroke(
                rect.shrink(1.5),
                fv::corner_cr(fence, 1.0, 1.5),
                egui::Stroke::new(2.5_f32, accent()),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// Start carrying a box with the mouse: a helper thread moves the DirectX box itself (Windows
/// moves the composed box as it is; nothing is redrawn). Used by the title and by empty space.
fn start_box_move(ctx: &egui::Context, id: u64, st: &mut UiState, current: Rect, ppp: f32) {
    let Some(c) = desktop::cursor_points(ppp) else { return };
    st.drag = Some((id, 0, c, current));
    #[cfg(windows)]
    if let Some(&bh) = st.hwnds.get(&id) {
        // Keep the exact spot the person grabbed (where the button went down, not where
        // the mouse was once egui recognised the drag a few pixels later).
        let local = ctx.input(|i| i.pointer.press_origin()).unwrap_or(c - current.min.to_vec2());
        let grab = (local.x * ppp, local.y * ppp);
        // Ctrl: every other unlocked box on this page moves along.
        st.move_group = if ctx.input(|i| i.modifiers.ctrl) { st.movable.iter().map(|(bid, _)| *bid).filter(|bid| *bid != id).collect() } else { Vec::new() };
        let followers: Vec<isize> = st.movable.iter().filter(|(bid, _)| st.move_group.contains(bid)).map(|(_, h)| *h).collect();
        let snap = snap_targets(st, id, 1.0);
        // The box being moved goes to the top of the box stack (still behind every program's
        // window), so it never slides under the other boxes while it is carried.
        desktop::raise_above_boxes(bh);
        crate::host::move_with_mouse(bh, (grab.0.round() as i32, grab.1.round() as i32), snap, followers);
    }
    #[cfg(not(windows))]
    let _ = ctx;
}

/// The mouse was let go after carrying a box: remember where it (and any box that moved along) went.
fn finish_box_move(st: &mut UiState, id: u64) {
    st.drag = None;
    if st.drop_hint.take().is_some() {
        st.hint_redraw = true;
    }
    // Boxes that moved along: their new places are remembered like the dragged box's own.
    for other in std::mem::take(&mut st.move_group) {
        st.moved_by_person.insert(other);
        st.rebind.insert(other);
        st.group_moved = true;
    }
    // Remember the monitor the person left it on (by role or fixed monitor, per the
    // settings) right away, and once more when its final position arrives.
    st.moved_by_person.insert(id);
    st.rebind.insert(id);
}

/// Background: right-click menu for the box; a click on it clears the selected icon; dragging
/// empty space (nothing clickable under the mouse) carries the box.
fn box_background_click(ctx: &egui::Context, ui: &mut egui::Ui, fence: &Fence, st: &mut UiState, rect: Rect, current: Rect, ppp: f32) {
    let bg = ui.interact(rect, ui.id().with("bg"), Sense::click_and_drag());
    if bg.drag_started() && !fence.locked {
        start_box_move(ctx, fence.id, st, current, ppp);
    }
    if bg.drag_stopped() && st.drag.as_ref().map(|d| d.0) == Some(fence.id) {
        finish_box_move(st, fence.id);
    }
    if bg.secondary_clicked() {
        open_menu(ctx, st, MenuTarget::Fence(fence.id));
    }
    if bg.clicked() {
        st.selected = None;
    }
}

/// The tabs are rebuilt only when something they depend on changed (see `fv::tabs_key`).
fn tabs_for(fence: &Fence, desk: &DeskState, st: &mut UiState) -> Arc<TabsData> {
    if fence.widget.is_some() {
        Arc::new(TabsData { tabs: vec![(fence.name.clone(), vec![])], keys: vec![vec![]], runs: vec![vec![]] })
    } else {
        let tk = fv::tabs_key(fence, desk);
        match st.tabs_cache.get(&fence.id) {
            Some((k, d)) if *k == tk => d.clone(),
            _ => {
                let tabs = fv::visible_tabs(fence, desk);
                let keys = tabs.iter().map(|(_, v)| v.iter().map(|i| i.path.to_lowercase()).collect()).collect();
                let g = fv_layout::grouping(fence);
                let (rules, today) = (fence.rules(desk.rules), fv_layout::today());
                let runs = tabs.iter().map(|(_, v)| fv_layout::group_runs(g, v, rules, today)).collect();
                let d = Arc::new(TabsData { tabs, keys, runs });
                st.tabs_cache.insert(fence.id, (tk, d.clone()));
                d
            }
        }
    }
}

/// Title: drag to move, double-click to roll up / open, right-click for the box menu; draws the
/// title. Returns true when the layout changed (rolled up or opened).
#[allow(clippy::too_many_arguments)]
fn title_bar(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    fence: &mut Fence,
    st: &mut UiState,
    title_rect: Rect,
    tabs: &[(String, Vec<DeskItem>)],
    showing_full: bool,
    pointer_inside: bool,
    current: Rect,
    ppp: f32,
    hover: roll::HoverOpen,
    actions: &mut Vec<Act>,
) -> bool {
    let mut dirty = false;
    let title = ui.interact(title_rect, ui.id().with("title"), Sense::click_and_drag());
    // Moving: a helper thread moves the DirectX box itself with the mouse (Windows moves
    // the composed box as it is; nothing is redrawn).
    if title.drag_started() && !fence.locked {
        start_box_move(ctx, fence.id, st, current, ppp);
    }
    // While carried over another box's title, that title lights up: let go there to group them.
    if title.dragged() && !fence.locked && st.move_group.is_empty() {
        let over = box_under_cursor(st, fence.id);
        if over != st.drop_hint {
            st.drop_hint = over;
            st.hint_redraw = true;
            #[cfg(windows)]
            crate::runloop::wake_after(Duration::ZERO);
        }
    }
    if title.drag_stopped() {
        // Dropped on another box's title: the two become one group (names in a strip on top).
        if st.move_group.is_empty() {
            let other = box_under_cursor(st, fence.id);
            crate::storage::log_line(&format!("box {} dropped; box under the pointer: {other:?}", fence.id));
            if let Some(other) = other {
                actions.push(Act::GroupWith { keep: other, join: fence.id });
            }
        }
        finish_box_move(st, fence.id);
    }
    if title.double_clicked() {
        // The next pass rolls it (see `roll_box`).
        fence.expanded = !fence.expanded;
        st.hover_open.remove(&fence.id);
        ctx.request_repaint();
        dirty = true;
    } else if title.clicked() && hover == roll::HoverOpen::Click && !fence.expanded {
        // "Only on click": one click opens it until the mouse leaves.
        st.hover_open.insert(fence.id);
        ctx.request_repaint();
    }
    if title.secondary_clicked() {
        open_menu(ctx, st, MenuTarget::Fence(fence.id));
    }
    let item_count = if fence.widget.is_some() { None } else { Some(tabs.iter().map(|t| t.1.len()).sum::<usize>()) };
    fv::paint_title_x(painter, fence, showing_full, title_rect, 1.0, title.hovered(), pointer_inside, item_count, fv::tabs_in_title_row(fence, tabs.len()));
    if st.drop_hint == Some(fence.id) {
        let r = title_rect.shrink2(Vec2::new(3.0, 1.0));
        let c = crate::app::style::accent();
        painter.rect_filled(r, r.height() / 2.0, c.gamma_multiply(0.30));
        painter.rect_stroke(r, r.height() / 2.0, egui::Stroke::new(2.0_f32, c), egui::StrokeKind::Inside);
        // The whole box gets an outline too: the box being carried can cover the title itself.
        painter.rect_stroke(ctx.screen_rect(), fv::corner_cr(fence, 1.0, 0.0), egui::Stroke::new(3.0_f32, c), egui::StrokeKind::Inside);
    }
    dirty
}

/// The other shown box whose title strip the mouse is on (a box was just dropped there).
pub(super) fn box_under_cursor(st: &UiState, own: u64) -> Option<u64> {
    #[cfg(windows)]
    {
        let c = desktop::cursor_points(1.0)?;
        let boxes: Vec<(u64, [i32; 4])> = st.hwnds.iter().filter(|(id, h)| **id != own && desktop::window_visible(**h)).filter_map(|(id, h)| desktop::window_rect_px(*h).map(|r| (*id, r))).collect();
        let k = desktop::system_scale();
        let at = (c.x as i32, c.y as i32);
        // A grouped box also takes the drop on its strip of names, under the title.
        let grouped: Vec<(u64, [i32; 4])> = boxes.iter().filter(|(id, _)| st.groups.iter().any(|(m, _)| m.iter().any(|(mid, _)| mid == id))).copied().collect();
        crate::app::fence_logic::title_drop_target(at, &grouped, own, (68.0 * k).round() as i32)
            .or_else(|| crate::app::fence_logic::title_drop_target(at, &boxes, own, (40.0 * k).round() as i32))
    }
    #[cfg(not(windows))]
    {
        let _ = (st, own);
        None
    }
}

/// Renaming box or tab (the name field over the title). Returns true when a name changed.
fn rename_box_or_tab(ui: &mut egui::Ui, fence: &mut Fence, st: &mut UiState, rect: Rect) -> bool {
    let mut dirty = false;
    if let Some((rid, tab, mut text)) = st.renaming.take() {
        if rid == fence.id {
            let edit_rect = Rect::from_min_size(rect.min + Vec2::new(30.0, 4.0), Vec2::new((rect.width() - 60.0).max(80.0), 22.0));
            let resp = ui.put(edit_rect, egui::TextEdit::singleline(&mut text).hint_text(t("Name")));
            resp.request_focus();
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if esc {
                // dropped: keep old name
            } else if enter || resp.lost_focus() {
                let t = text.trim().to_string();
                if !t.is_empty() {
                    match tab {
                        None => fence.name = t,
                        Some(i) => {
                            if let Some(tab) = fence.tabs.get_mut(i) {
                                tab.name = crate::i18n::renamed_tab(&tab.name, &crate::i18n::box_tab_name(&tab.name, false), t);
                            }
                        }
                    }
                    dirty = true;
                }
            } else {
                st.renaming = Some((rid, tab, text));
            }
        } else {
            st.renaming = Some((rid, tab, text));
        }
    }
    dirty
}

/// Tabs: click to select, right-click for the menu, drag to a new place (only boxes with several
/// tabs, not widgets; folders only when split by kind). Returns true when the layout changed.
#[allow(clippy::too_many_arguments)]
fn tabs_strip(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    fence: &mut Fence,
    desk: &DeskState,
    st: &mut UiState,
    strip: Rect,
    tabs: &[(String, Vec<DeskItem>)],
    sel: usize,
) -> bool {
    let mut dirty = false;
    let names: Vec<String> = tabs.iter().map(|t| t.0.clone()).collect();
    // The program's own tab names are drawn in the chosen language (`names` keeps the saved ones).
    let shown: Vec<String> = names.iter().map(|n| crate::i18n::box_tab_name(n, fence.rule_tabs())).collect();
    let rects = fv::paint_tabs(painter, fence, strip, &shown, sel, 1.0);
    // Tabs can be dragged to a new place (only boxes with several tabs, not widgets; folders only when split by kind).
    let can_reorder = rects.len() > 1 && fence.widget.is_none() && (fence.folder.is_none() || fence.rule_tabs());
    let mut dragging: Option<usize> = None;
    let mut dropped: Option<usize> = None;
    for (i, r) in rects.iter().enumerate() {
        let resp = ui.interact(*r, ui.id().with(("tab", i)), if can_reorder { Sense::click_and_drag() } else { Sense::click() });
        // Hover: a faint shape under the tab the mouse is over (not the shown one), matching the tab style.
        if resp.hovered() && i != sel {
            let inner = r.shrink2(Vec2::new(2.0, 2.0));
            let rad = match fence.tab_style { 2 => (inner.width().min(inner.height()) / 2.0).min(255.0) as u8, _ => 6 };
            painter.rect_filled(inner, egui::CornerRadius::same(rad), crate::ink::text().linear_multiply(0.08));
        }
        if resp.clicked() && fence.sel_tab != i {
            fence.sel_tab = i;
            dirty = true;
        }
        if resp.secondary_clicked() {
            let t = if fence.rule_tabs() { MenuTarget::Fence(fence.id) } else { MenuTarget::Tab(fence.id, i) };
            open_menu(ctx, st, t);
        }
        if can_reorder {
            if resp.dragged() {
                dragging = Some(i);
            }
            if resp.drag_stopped() {
                dropped = Some(i);
            }
        }
    }
    if let Some(from) = dragging.or(dropped) {
        let hit = ctx.pointer_interact_pos().and_then(|p| rects.iter().position(|r| r.contains(p)));
        // Where the dragged tab would land: Folders / Other (not rules) always stay last.
        let rule_names: Vec<&str> = if fence.rule_tabs() { fence.rules(desk.rules).iter().map(|r| r.name.as_str()).collect() } else { Vec::new() };
        let target = fence_logic::tab_drop_target(&names, &rule_names, fence.rule_tabs(), hit, from);
        if let Some(to) = target {
            if to != from {
                if dragging.is_some() {
                    // Insertion marker on the side the tab would go to.
                    let r = rects[to];
                    let (a1, a2) = match (fence.tab_pos, to > from) {
                        (TabPos::Right, false) => (r.left_top(), r.right_top()),
                        (TabPos::Right, true) => (r.left_bottom(), r.right_bottom()),
                        (TabPos::Top, false) => (r.left_top(), r.left_bottom()),
                        (TabPos::Top, true) => (r.right_top(), r.right_bottom()),
                    };
                    painter.line_segment([a1, a2], egui::Stroke::new(2.5_f32, accent()));
                } else {
                    let done = if fence.rule_tabs() {
                        let mut rules = fence.rules(desk.rules).to_vec();
                        let pos = |n: &str| rules.iter().position(|r| r.name == n);
                        match (pos(&names[from]), pos(&names[to])) {
                            (Some(rf), Some(rt)) => {
                                crate::model::move_item(&mut rules, rf, rt);
                                // Only this box changes: it gets its own list.
                                fence.categories = Some(rules);
                                true
                            }
                            _ => false,
                        }
                    } else {
                        crate::model::move_item(&mut fence.tabs, from, to)
                    };
                    if done {
                        fence.sel_tab = crate::model::follow_index(sel, from, to);
                        dirty = true;
                    }
                }
            }
        }
    }
    dirty
}

/// Widget content: the widget draws itself in the content area of the box.
#[allow(clippy::too_many_arguments)]
fn widget_content(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    wc: &mut WidgetConfig,
    fence_id: u64,
    content: Rect,
    desk: &DeskState,
    icons: &mut IconCache,
    st: &mut UiState,
    actions: &mut Vec<Act>,
) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(content).layout(egui::Layout::top_down(Align::Min)));
    if crate::ink::is_dark() {
        // Bright wallpaper: plain text in widgets turns dark too.
        let v = child.visuals_mut();
        v.override_text_color = Some(crate::ink::text());
        // Entry fields and small controls turn light, so the dark text reads on them.
        v.extreme_bg_color = Color32::from_white_alpha(150);
        v.widgets.inactive.weak_bg_fill = Color32::from_white_alpha(110);
        v.widgets.inactive.bg_fill = Color32::from_white_alpha(110);
        v.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(160);
        v.widgets.active.weak_bg_fill = Color32::from_white_alpha(190);
    }
    match widgets::find(&wc.kind) {
        Some(_) if wc.kind == "search" => search_widget(&mut child, fence_id, desk, icons, actions, &mut st.search_cache),
        Some(_) if wc.kind == "recent" => recent_widget(&mut child, &wc.data, icons),
        Some(_) if wc.kind == "shelf" => {
            #[cfg(windows)]
            let here = st.hwnds.get(&fence_id).and_then(|h| desktop::client_rect_points(*h, ctx.pixels_per_point()));
            #[cfg(not(windows))]
            let here: Option<Rect> = None;
            if shelf_widget(&mut child, fence_id, &mut wc.data, icons, actions, here) {
                st.save_soon = true;
            }
        }
        Some(kind) => {
            widgets::set_current_box(ctx, fence_id);
            let out = (kind.make)().ui(&mut child, &mut wc.data);
            if out.changed {
                // Typing in a note and the like: save, but only this box needs drawing again.
                st.save_soon = true;
            }
            if let Some(d) = out.repaint_after {
                ctx.request_repaint_after(d);
            }
            if let Some(input) = widgets::take_sound_menu() {
                open_menu(ctx, st, MenuTarget::Fence(fence_id));
                if let Some(m) = st.menu.as_mut() {
                    m.page = MenuPage::Devices(input);
                }
            }
            if let Some(tasks) = widgets::take_removed_tasks(ctx) {
                actions.push(Act::TasksRemoved(fence_id, tasks));
            }
        }
        None => {
            child.label(tf("Unknown widget \"{}\"", &[&wc.kind]));
        }
    }
}

/// Ctrl + mouse wheel over the box: bigger or smaller icons, like on the desktop (the
/// spacing follows the size). One step per wheel click: the clicks are counted from the
/// wheel itself (a click can arrive spread over several frames), finer touchpad
/// scrolling adds up to whole clicks. Returns true when the icon size changed.
fn ctrl_wheel_zoom(ui: &mut egui::Ui, fence: &mut Fence, st: &mut UiState) -> bool {
    let mut dirty = false;
    let notches: f32 = ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel { delta, modifiers, .. } if modifiers.ctrl => delta.y,
                _ => 0.0,
            })
            .sum()
    });
    if notches != 0.0 && ui.rect_contains_pointer(ui.max_rect()) {
        st.zoom_wheel += notches;
        while st.zoom_wheel.abs() >= 1.0 {
            let up = st.zoom_wheel > 0.0;
            st.zoom_wheel -= if up { 1.0 } else { -1.0 };
            let now = fence.icon_size;
            let next = fence_logic::next_icon_size(now, up);
            if let Some(s) = next {
                fence.icon_size = s;
                fence.icon_spacing = 0.0;
                dirty = true;
            }
        }
    }
    dirty
}

/// How a box's items are laid out and drawn: icon grid or Details rows, cell size, grouping, text
/// style, icon size, manual order, pages with dots.
struct GridMetrics {
    details: bool,
    cell: Vec2,
    group: u8,
    style: fv::TextStyle,
    icon: f32,
    manual: bool,
    paged: bool,
}

/// Works out the `GridMetrics` of a box; `content_w` is the width of its content area.
fn grid_metrics(fence: &Fence, spacing: (f32, f32), content_w: f32) -> GridMetrics {
    let details = fence.view == fv_layout::VIEW_DETAILS;
    let cell = if details { Vec2::new(content_w.max(40.0), fv_layout::details_row_h(fence)) } else { fv::cell_size(fence, spacing) };
    let group = fv_layout::grouping(fence);
    let style = fv::text_style(fence);
    let icon = fence.icon_size as f32;
    let manual = fence.sort == SortKind::Manual && !fence.auto_sort;
    // "Pages with dots": one screenful of icons at a time; the wheel or the dots flip.
    let paged = fence.overflow == 1;
    GridMetrics { details, cell, group, style, icon, manual, paged }
}

/// Boxes in a group: a row of their names on top of the content; the shown one is underlined, a
/// click on another shows that one (`Act::GroupSelect`). Takes its height off the top of `content`.
fn group_row(ctx: &egui::Context, ui: &mut egui::Ui, id: u64, (tab_style, dots): (u8, bool), st: &mut UiState, actions: &mut Vec<Act>, content: &mut Rect) {
    let Some((members, active)) = st.groups.iter().find(|(m, _)| m.iter().any(|(mid, _)| *mid == id)) else { return };
    let row = Rect::from_min_size(content.min, Vec2::new(content.width(), 24.0));
    content.min.y += 28.0;
    let mut x = row.min.x + 4.0;
    for (mid, name) in members {
        let is_active = mid == active;
        let color = if is_active && tab_style > 0 { egui::Color32::WHITE } else if is_active { crate::ink::text() } else { crate::ink::text().linear_multiply(0.8) };
        let galley = ctx.fonts(|f| f.layout_no_wrap(name.clone(), FontId::proportional(13.0), color));
        let r = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(galley.size().x + 16.0, row.height()));
        if r.max.x > row.max.x {
            break; // no room for more names
        }
        let resp = ui.interact(r, ui.id().with(("group-name", id, *mid)), Sense::click_and_drag());
        let p = ui.painter();
        let radius = if tab_style == 2 { (r.height() / 2.0) as u8 } else { 5 };
        if tab_style > 0 && is_active {
            let acc = accent();
            p.rect_filled(r.shrink2(Vec2::new(0.0, 1.0)), egui::CornerRadius::same(radius), egui::Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 215));
        } else if resp.hovered() && !is_active {
            p.rect_filled(r, egui::CornerRadius::same(radius), accent().linear_multiply(0.18));
        }
        p.galley(Pos2::new(r.min.x + 8.0, r.center().y - galley.size().y / 2.0), galley, color);
        if is_active && tab_style == 0 {
            p.line_segment([Pos2::new(r.min.x + 6.0, r.max.y - 1.0), Pos2::new(r.max.x - 6.0, r.max.y - 1.0)], egui::Stroke::new(2.0_f32, accent()));
        }
        if resp.clicked() && !is_active {
            actions.push(Act::GroupSelect(*mid));
        }
        // Dragging a name off the strip takes that box out of the group.
        // Pulled off while the button is still down: the box comes out at once and the mouse carries it.
        if resp.dragged() && st.tear_sent != Some(*mid) {
            if let Some(p) = ctx.input(|i| i.pointer.latest_pos()) {
                let size = ctx.screen_rect().size();
                if crate::app::fence_logic::dragged_out_of_strip((p.x, p.y), (size.x, size.y), row.min.y) {
                    st.tear_sent = Some(*mid);
                    actions.push(Act::TearOut(*mid));
                }
            }
        }
        if resp.drag_stopped() {
            if st.tear_sent == Some(*mid) {
                st.tear_sent = None;
            } else if let Some(p) = ctx.input(|i| i.pointer.latest_pos()) {
                let size = ctx.screen_rect().size();
                if crate::app::fence_logic::dragged_out_of_strip((p.x, p.y), (size.x, size.y), row.min.y) {
                    actions.push(Act::Ungroup(*mid));
                }
            }
        }
        x = r.max.x + 2.0;
    }
    // Dots (the shown one is a short accent bar) and "1/3" at the right end of the row.
    if dots {
        let n = members.len();
        let at = members.iter().position(|(mid, _)| mid == active).unwrap_or(0);
        let col = crate::ink::text();
        let g = ctx.fonts(|f| f.layout_no_wrap(format!("{}/{}", at + 1, n), FontId::proportional(12.0), col.linear_multiply(0.6)));
        let right = row.max.x - 4.0;
        let p = ui.painter();
        let tx = right - g.size().x;
        p.galley(Pos2::new(tx, row.center().y - g.size().y / 2.0), g, col);
        let mut dx = tx - 10.0;
        for i in (0..n).rev() {
            let on = i == at;
            let w = if on { 14.0 } else { 6.0 };
            let r = Rect::from_min_size(Pos2::new(dx - w, row.center().y - 3.0), Vec2::new(w, 6.0));
            p.rect_filled(r, egui::CornerRadius::same(3), if on { accent() } else { col.linear_multiply(0.3) });
            dx -= w + 4.0;
        }
    }
}

/// A folder box showing a subfolder: its path on top ("‹  Downloads › Photos › 2026"), like the
/// address bar of a File Explorer window. A click on a part goes to that folder; "‹" goes up one.
/// Nothing leads above the box's own folder. Takes the row's height off the top of `content`;
/// `area` is the whole content area of the box.
fn path_row(ui: &mut egui::Ui, fence: &Fence, actions: &mut Vec<Act>, content: &mut Rect, area: Rect) {
    let (Some(root), Some(now)) = (fence.folder.as_deref(), fence.browse.as_deref()) else { return };
    let row = Rect::from_min_size(content.min, Vec2::new(content.width(), 24.0));
    content.min.y += 26.0;
    let parts = fence_logic::path_parts(root, now);
    let font = FontId::proportional(12.5);
    let col = crate::ink::text();
    let painter = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
    let line = |text: &str| painter.layout_no_wrap(text.to_owned(), font.clone(), col);
    let mut go: Option<Option<String>> = None;
    // One clickable piece of the row, with a soft patch under the mouse.
    let piece = |ui: &mut egui::Ui, key: usize, rect: Rect, tip: &str| {
        let resp = ui.interact(rect, ui.id().with(("path", fence.id, key)), Sense::click()).on_hover_text(tip);
        if resp.hovered() {
            painter.rect_filled(rect.shrink2(Vec2::new(0.0, 2.0)), egui::CornerRadius::same(3), if crate::ink::is_dark() { Color32::from_black_alpha(16) } else { Color32::from_white_alpha(16) });
        }
        resp.clicked()
    };
    let put = |x: f32, g: std::sync::Arc<egui::Galley>, colour: Color32| painter.galley(Pos2::new(x, row.center().y - g.size().y / 2.0), g, colour);

    let back = Rect::from_min_size(row.min, Vec2::new(20.0, row.height()));
    if piece(ui, usize::MAX, back, t("Back (up one folder)")) {
        go = Some(fence_logic::back_target(root, now));
    }
    let arrow = line("‹");
    put(back.center().x - arrow.size().x / 2.0, arrow, col);

    let sep = line(" › ");
    let widths: Vec<f32> = parts.iter().map(|p| line(&p.0).size().x + 6.0).collect();
    let avail = (row.max.x - back.max.x - 2.0).max(0.0);
    let shown = fence_logic::crumbs_shown(&widths, sep.size().x, line("…").size().x + 6.0, avail);
    // Still too wide: the first and the last name share what is left and end in "…".
    let width_of = |i: &Option<usize>| i.map_or(line("…").size().x + 6.0, |i| widths[i]);
    let total: f32 = shown.iter().map(width_of).sum::<f32>() + sep.size().x * shown.len().saturating_sub(1) as f32;
    let (first, last) = (0, parts.len() - 1);
    let fixed = total - widths[first] - widths[last];
    let (first_w, last_w) = fence_logic::share_width(widths[first], widths[last], avail - fixed);
    let mut x = back.max.x + 2.0;
    for (n, i) in shown.iter().enumerate() {
        if n > 0 {
            put(x, sep.clone(), col.linear_multiply(0.6));
            x += sep.size().x;
        }
        // "…" stands for the folders left out; a click goes to the deepest of them.
        let (at, name, w) = match *i {
            Some(i) => (i, parts[i].0.as_str(), if i == first { first_w } else if i == last { last_w } else { widths[i] }),
            None => (shown.get(n + 1).copied().flatten().unwrap_or(last).saturating_sub(1), "…", width_of(&None)),
        };
        let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), font.clone(), col);
        job.wrap = egui::text::TextWrapping::truncate_at_width((w - 6.0).max(12.0));
        let g = painter.layout_job(job);
        let rect = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(g.size().x + 6.0, row.height()));
        // The folder shown now is only a label.
        if at != last && piece(ui, at, rect, &parts[at].0) {
            go = Some(parts[at].1.clone());
        }
        put(x + 3.0, g, col);
        x = rect.max.x;
    }
    if ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Extra1)) && ui.rect_contains_pointer(area) {
        go = Some(fence_logic::back_target(root, now));
    }
    if let Some(to) = go {
        actions.push(Act::Browse { id: fence.id, to });
    }
}

/// Details: the column header row (a click sets the box's sort to that column). Takes its height
/// off the top of `content`. Returns true when the sort changed.
fn details_header_row(ui: &mut egui::Ui, fence: &mut Fence, content: &mut Rect) -> bool {
    let mut dirty = false;
    let hdr = Rect::from_min_size(content.min, Vec2::new(content.width(), fv_layout::DETAILS_HEADER_H));
    content.min.y += fv_layout::DETAILS_HEADER_H + 2.0;
    let dcols = fv_layout::detail_columns(content.width(), 1.0);
    let hits = fv_layout::paint_details_header(ui.painter(), fence, hdr, &dcols, 1.0);
    for (i, hit) in hits.iter().enumerate() {
        let Some(hit) = hit else { continue };
        let resp = ui.interact(*hit, ui.id().with(("col-head", fence.id, i)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(hit.shrink2(Vec2::new(0.0, 1.0)), egui::CornerRadius::same(3), if crate::ink::is_dark() { Color32::from_black_alpha(16) } else { Color32::from_white_alpha(16) });
        }
        if resp.clicked() {
            // A click on the column already sorting turns the order round; another column starts afresh.
            let active = fence.sort == fv_layout::DETAIL_SORTS[i] || (i == 0 && fence.sort == SortKind::Manual && fence.auto_sort);
            if active {
                fence.sort_reverse = !fence.sort_reverse;
                if fence.sort == SortKind::Manual {
                    fence.sort = fv_layout::DETAIL_SORTS[i];
                }
            } else {
                fence.sort = fv_layout::DETAIL_SORTS[i];
                fence.sort_reverse = false;
            }
            dirty = true;
        }
    }
    dirty
}

/// Which page a "pages with dots" box shows, how tall a page is and how many pages there are.
struct PageInfo {
    page_n: usize,
    page_h: f32,
    pages: usize,
}

impl Default for PageInfo {
    /// A box that is not paged: one page, nothing to scroll.
    fn default() -> Self {
        PageInfo { page_n: 0, page_h: 0.0, pages: 1 }
    }
}

/// The paged block of a "pages with dots" box: works out the pages, follows an icon asked for
/// (search, arrow keys, typing), flips with the wheel, draws the dots and remembers the page.
/// `content` is cut to one page when there are several; `area` is the whole content area.
#[allow(clippy::too_many_arguments)]
fn paging(ctx: &egui::Context, ui: &mut egui::Ui, fence_id: u64, sel: usize, st: &mut UiState, items: &[DeskItem], content: &mut Rect, area: Rect, cell: Vec2) -> PageInfo {
    let m = fence_logic::page_metrics(content.width(), content.height(), cell.x, cell.y, items.len());
    let per_page = m.per_page;
    let pages = m.pages;
    let page_h = m.page_h;
    if pages > 1 {
        content.max.y = content.min.y + page_h;
    }
    let pid = egui::Id::new(("box-page", fence_id, sel));
    let mut page_n = ctx.data(|d| d.get_temp::<usize>(pid)).unwrap_or(0);
    // An icon asked for (search, arrow keys, typing): go to its page.
    if let Some(i) = st.scroll_to.as_deref().and_then(|k| items.iter().position(|it| it.path.eq_ignore_ascii_case(k))) {
        page_n = i / per_page;
        st.scroll_to = None;
    }
    if pages > 1 && ui.rect_contains_pointer(area) {
        let dy = ui.input(|i| i.raw_scroll_delta.y);
        if dy != 0.0 {
            let mut acc = ctx.data(|d| d.get_temp::<f32>(pid.with("acc"))).unwrap_or(0.0) + dy;
            (page_n, acc) = fence_logic::wheel_page_step(page_n, acc);
            ctx.data_mut(|d| d.insert_temp(pid.with("acc"), acc));
        }
    }
    page_n = page_n.min(pages - 1);
    if pages > 1 {
        // The dots, centred under the icons; click one to go to that page.
        let gap = 12.0;
        let y = area.max.y - 8.0;
        let x0 = area.center().x - (pages - 1) as f32 * gap / 2.0;
        for p in 0..pages {
            let c = Pos2::new(x0 + p as f32 * gap, y);
            let r = Rect::from_center_size(c, Vec2::new(gap, 16.0));
            let resp = ui.interact(r, ui.id().with(("dot", fence_id, p)), Sense::click());
            if resp.clicked() {
                page_n = p;
            }
            let alpha = if p == page_n { 235 } else if resp.hovered() { 160 } else { 90 };
            ui.painter().circle_filled(c, if p == page_n { 3.5 } else { 3.0 }, if crate::ink::is_dark() { Color32::from_black_alpha(alpha) } else { Color32::from_white_alpha(alpha) });
        }
    }
    ctx.data_mut(|d| d.insert_temp(pid, page_n));
    PageInfo { page_n, page_h, pages }
}

/// The scroll area of the icon grid. A paged box doesn't scroll: it shows the page `page_n`.
fn scroll_area_for(fence_id: u64, sel: usize, paged: bool, page_n: usize, page_h: f32) -> ScrollArea {
    let mut area = ScrollArea::vertical()
        .id_salt(("grid", fence_id, sel))
        .auto_shrink([false, false])
        .drag_to_scroll(false);
    if paged {
        area = area
            .enable_scrolling(false)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .vertical_scroll_offset(page_n as f32 * page_h);
    }
    area
}

/// Resize grips (right edge, bottom edge, corner). Resizing is done here too, a step at
/// a time with a redraw each step, so no unpainted (black) area ever shows.
fn resize_grips(ctx: &egui::Context, ui: &mut egui::Ui, fence: &Fence, st: &mut UiState, rect: Rect, screen: Rect, ppp: f32) {
    let g = 6.0;
    let grips = [
        (Rect::from_min_max(Pos2::new(rect.max.x - 14.0, rect.max.y - 14.0), rect.max), 3u8, CursorIcon::ResizeSouthEast),
        (Rect::from_min_max(Pos2::new(rect.max.x - g, rect.min.y + 8.0), Pos2::new(rect.max.x, rect.max.y - 14.0)), 1u8, CursorIcon::ResizeHorizontal),
        (Rect::from_min_max(Pos2::new(rect.min.x + 8.0, rect.max.y - g), Pos2::new(rect.max.x - 14.0, rect.max.y)), 2u8, CursorIcon::ResizeVertical),
    ];
    for (i, (r, kind, cur)) in grips.into_iter().enumerate() {
        let resp = ui.interact(r, ui.id().with(("grip", i)), Sense::drag());
        if resp.hovered() || resp.dragged() {
            ctx.set_cursor_icon(cur);
        }
        if resp.drag_started() {
            if let Some(c) = desktop::cursor_points(ppp) {
                st.drag = Some((fence.id, kind, c, screen));
            }
        }
        if resp.dragged() {
            if let (Some((id, k, grab, start)), Some(c)) = (st.drag, desktop::cursor_points(ppp)) {
                if id == fence.id && k == kind {
                    let d = c - grab;
                    let (mut w, mut h) = fence_logic::grip_size(k, (start.width(), start.height()), (d.x, d.y));
                    // The moving edges snap to other boxes and the screen edges (Alt: freely).
                    if !ui.input(|i| i.modifiers.alt) {
                        if let Some(s) = snap_targets(st, fence.id, ppp) {
                            if k & 1 != 0 {
                                w = s.snap_right(start.min.x + w, start.min.y, start.min.y + h) - start.min.x;
                            }
                            if k & 2 != 0 {
                                h = s.snap_bottom(start.min.y + h, start.min.x, start.min.x + w) - start.min.y;
                            }
                        }
                    }
                    let (w, h) = fence_logic::resized_size(w, h);
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(w, h)));
                    st.burst.insert(fence.id, 6);
                    ctx.request_repaint();
                }
            }
        }
        if resp.drag_stopped() {
            st.drag = None;
            st.moved_by_person.insert(fence.id);
            st.rebind.insert(fence.id);
        }
    }
}
