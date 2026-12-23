//! The Shelf widget's face: files put there for a moment (dropped from other programs or carried
//! from another box), shown as small tiles; dragging a tile (or the "Drag all" button) takes the
//! files out with Windows' own drag, to a folder, a mail, a chat... The list is kept in `shelf.rs`
//! (paths only; nothing is copied when a file is added). Nothing runs on its own: it is drawn
//! when something changes.

use super::search_ui::one_line_of;
use super::*;
use std::collections::HashSet;

const COPY: u32 = 1;
const MOVE: u32 = 2;

/// Draws the shelf (`here`: the box on the screen, points); returns true when its list changed (the layout is then saved).
pub(super) fn shelf_widget(ui: &mut egui::Ui, id: u64, data: &mut serde_json::Value, icons: &mut IconCache, actions: &mut Vec<Act>, here: Option<Rect>) -> bool {
    let ctx = ui.ctx().clone();
    let sc = widgets::text_scale(data);
    let mut changed = false;

    // Files dropped from other programs since the last frame.
    #[cfg(windows)]
    if let Some(dropped) = crate::droptarget::take_shelf(id) {
        changed |= crate::shelf::add(data, &dropped);
    }
    // Files that are gone (moved away, deleted) come off the shelf: when it is first drawn, and
    // after a drag out. Never asked every frame.
    let checked = egui::Id::new(("shelf-checked", id));
    let recheck = egui::Id::new(("shelf-recheck", id));
    if !ctx.data(|d| d.get_temp::<bool>(checked)).unwrap_or(false) || ctx.data_mut(|d| d.remove_temp::<bool>(recheck)).unwrap_or(false) {
        ctx.data_mut(|d| d.insert_temp(checked, true));
        changed |= crate::shelf::drop_missing(data);
    }

    let list = crate::shelf::files(data);
    let sel_id = egui::Id::new(("shelf-selected", id));
    let mut selected: HashSet<String> = ctx.data(|d| d.get_temp::<HashSet<String>>(sel_id)).unwrap_or_default();
    selected.retain(|p| list.iter().any(|q| q == p));

    if list.is_empty() {
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let r = rect.shrink(4.0);
        ui.painter().rect_stroke(r, 12.0, egui::Stroke::new(1.5_f32, crate::ink::faint()), egui::StrokeKind::Inside);
        let c = r.center();
        ui.painter().text(c - Vec2::new(0.0, 10.0 * sc), egui::Align2::CENTER_CENTER, t("Drop files here"), FontId::proportional(16.0 * sc), crate::ink::text());
        let g = ui.painter().layout(t("They wait here; the originals stay where they are.").to_string(), FontId::proportional(12.0 * sc), crate::ink::faint(), (r.width() - 24.0).max(40.0));
        ui.painter().galley(Pos2::new(c.x - g.size().x / 2.0, c.y + 8.0 * sc), g, crate::ink::faint());
        ctx.data_mut(|d| d.remove::<HashSet<String>>(sel_id));
        return changed;
    }

    let accent = widgets::widget_accent(data, crate::app::accent());
    let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
    let effects = if crate::shelf::drag_moves(data, shift, ctrl) { MOVE } else { COPY };
    let bar_h = 30.0 * sc;
    let mut remove: Option<String> = None;
    let mut out: Option<Vec<String>> = None;

    // The tiles.
    let tile = Vec2::new(78.0 * sc, 82.0 * sc);
    let area_h = (ui.available_height() - bar_h - 8.0).max(tile.y);
    egui::ScrollArea::vertical().max_height(area_h).auto_shrink([false, false]).show(ui, |ui| {
        let width = ui.available_width();
        let cols = ((width / tile.x).floor() as usize).max(1);
        let rows = list.len().div_ceil(cols);
        let (area, _) = ui.allocate_exact_size(Vec2::new(width, rows as f32 * tile.y), Sense::hover());
        let ppp = ui.ctx().pixels_per_point();
        let px = (34.0 * sc * ppp).round() as u32;
        for (i, path) in list.iter().enumerate() {
            let rect = Rect::from_min_size(area.min + Vec2::new((i % cols) as f32 * tile.x, (i / cols) as f32 * tile.y), tile).shrink(2.0);
            let resp = ui.interact(rect, egui::Id::new(("shelf-tile", id, i)), Sense::click_and_drag());
            let is_sel = selected.contains(path);
            let x_rect = Rect::from_min_size(Pos2::new(rect.max.x - 18.0, rect.min.y + 2.0), Vec2::splat(16.0));
            let x_resp = ui.interact(x_rect, egui::Id::new(("shelf-x", id, i)), Sense::click());
            let p = ui.painter();
            if is_sel {
                p.rect_filled(rect, 8.0, accent.gamma_multiply(0.35));
            } else if resp.hovered() || x_resp.hovered() {
                p.rect_filled(rect, 8.0, crate::ink::row_hover());
            }
            let ir = Rect::from_center_size(Pos2::new(rect.center().x, rect.min.y + 8.0 + 17.0 * sc), Vec2::splat(34.0 * sc));
            match icons.get(path, px) {
                Some(tex) => {
                    p.image(tex, ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    p.rect_filled(ir.shrink(5.0), 4.0, crate::ink::gray(110));
                }
            }
            let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.clone());
            let g = one_line_of(p, &name, 11.5 * sc, crate::ink::text(), rect.width() - 6.0);
            p.galley(Pos2::new(rect.center().x - g.size().x / 2.0, ir.max.y + 6.0), g, crate::ink::text());
            if resp.hovered() || x_resp.hovered() {
                p.circle_filled(x_rect.center(), 8.0, Color32::from_black_alpha(170));
                p.text(x_rect.center(), egui::Align2::CENTER_CENTER, "×", FontId::proportional(13.0), Color32::WHITE);
            }
            if x_resp.clicked() {
                remove = Some(path.clone());
                continue;
            }
            // (One tip at a time: the × has its own.)
            let resp = if x_resp.hovered() { resp } else { resp.on_hover_text(path.as_str()) };
            let _ = x_resp.on_hover_text(t("Take off the shelf"));
            if resp.double_clicked() {
                desktop::open_item(path);
            } else if resp.clicked() {
                if ctrl {
                    if !selected.remove(path) {
                        selected.insert(path.clone());
                    }
                } else if is_sel && selected.len() == 1 {
                    selected.clear();
                } else {
                    selected.clear();
                    selected.insert(path.clone());
                }
            }
            if resp.drag_started() {
                // Dragging a selected tile takes the whole selection; any other takes only itself.
                out = Some(if is_sel { list.iter().filter(|q| selected.contains(*q)).cloned().collect() } else { vec![path.clone()] });
            }
        }
    });

    // The bar: two quiet text actions. "Select all" selects every file (dragging any selected tile
    // then takes all of them); "Clear shelf" takes everything off (the files stay where they are).
    ui.add_space(4.0);
    let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), bar_h), Sense::hover());
    let all_selected = selected.len() == list.len();
    let sel_g = ui.painter().layout_no_wrap(t("Select all").to_string(), FontId::proportional(12.5 * sc), crate::ink::text());
    let clear_g = ui.painter().layout_no_wrap(t("Clear shelf").to_string(), FontId::proportional(12.5 * sc), crate::ink::text());
    let sel_rect = Rect::from_min_size(bar.min, Vec2::new(sel_g.size().x + 20.0, bar_h));
    let clear_rect = Rect::from_min_max(Pos2::new((bar.max.x - clear_g.size().x - 20.0).max(sel_rect.max.x), bar.min.y), bar.max);
    let sel_resp = ui.interact(sel_rect, egui::Id::new(("shelf-all", id)), Sense::click());
    let clear_resp = ui.interact(clear_rect, egui::Id::new(("shelf-clear", id)), Sense::click());
    for (r, resp, g, on) in [(sel_rect, &sel_resp, sel_g, all_selected), (clear_rect, &clear_resp, clear_g, false)] {
        let p = ui.painter();
        let pill = Rect::from_center_size(r.center(), Vec2::new(r.width(), bar_h - 8.0 * sc));
        if resp.hovered() {
            p.rect_filled(pill, pill.height() / 2.0, crate::ink::row_hover());
        }
        let col = if resp.hovered() || on { crate::ink::text() } else { crate::ink::faint() };
        let tg = p.layout_no_wrap(g.job.text.clone(), FontId::proportional(12.5 * sc), col);
        p.galley(r.center() - tg.size() / 2.0, tg, col);
    }
    if sel_resp.clicked() {
        selected.clear();
        if !all_selected {
            selected.extend(list.iter().cloned());
        }
    }
    if clear_resp.clicked() {
        changed |= crate::shelf::clear(data);
        selected.clear();
    }
    if let Some(p) = remove {
        changed |= crate::shelf::remove(data, &p);
        selected.remove(&p);
    }
    // A drag has begun: like the icons of a box, the files are handed to Windows' own drag once the
    // mouse leaves the box (then the program under it can take them). Until then a small badge
    // follows the mouse.
    let drag_id = egui::Id::new(("shelf-drag", id));
    if let Some(paths) = out {
        storage::log_line(&format!("shelf {id}: drag of {} file(s) started", paths.len()));
        ctx.data_mut(|d| d.insert_temp(drag_id, (paths, effects)));
    }
    if let Some((paths, effects)) = ctx.data(|d| d.get_temp::<(Vec<String>, u32)>(drag_id)) {
        let (down, pos) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos()));
        // Where the mouse is on the screen (not from the window's own coordinates: the box keeps the
        // mouse while the button is down, also outside its edge).
        let outside = match (here, desktop::cursor_points(desktop::system_scale())) {
            (Some(r), Some(c)) => !r.contains(c),
            _ => pos.is_some_and(|p| !ctx.screen_rect().contains(p)),
        };
        if !down {
            ctx.data_mut(|d| d.remove::<(Vec<String>, u32)>(drag_id));
        } else if outside {
            ctx.data_mut(|d| d.remove::<(Vec<String>, u32)>(drag_id));
            storage::log_line(&format!("shelf {id}: {} file(s) handed to Windows' drag", paths.len()));
            actions.push(Act::DragOut { from: id, paths, effects });
            // Afterwards the files that were moved away come off the shelf.
            ctx.data_mut(|d| d.insert_temp(recheck, true));
        } else if let Some(p) = pos {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            let label = if paths.len() == 1 { std::path::Path::new(&paths[0]).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() } else { tf("{} items", &[&paths.len()]) };
            let g = ui.painter().layout_no_wrap(label, FontId::proportional(12.0), Color32::WHITE);
            let r = Rect::from_min_size(p + Vec2::new(14.0, 14.0), g.size() + Vec2::new(12.0, 6.0));
            let top = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new(("shelf-badge", id))));
            top.rect_filled(r, egui::CornerRadius::same(4), Color32::from_rgba_unmultiplied(40, 40, 44, 230));
            top.galley(r.min + Vec2::new(6.0, 3.0), g, Color32::WHITE);
        }
    }
    ctx.data_mut(|d| d.insert_temp(sel_id, selected));
    changed
}
