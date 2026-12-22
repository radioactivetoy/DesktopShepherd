//! The To-do list widget.

use super::*;

pub(super) struct Todo;

/// Tasks just taken off a list, with the place each had: kept for "Undo" (never saved).
pub(crate) type RemovedTasks = Vec<(usize, Value)>;

fn removed_id() -> egui::Id {
    egui::Id::new("todo-removed")
}

/// What the To-do list drawn last took off, for the app's "Undo" note.
pub(crate) fn take_removed_tasks(ctx: &egui::Context) -> Option<RemovedTasks> {
    ctx.data_mut(|d| d.remove_temp::<RemovedTasks>(removed_id()))
}

/// Puts removed tasks back at the places they had. Tasks added since stay (they are at the end).
pub(crate) fn put_back_tasks(data: &mut Value, tasks: &RemovedTasks) -> bool {
    let Some(a) = data.get_mut("items").and_then(|v| v.as_array_mut()) else { return false };
    // (In the order of their places, so each lands where it was.)
    for (at, task) in tasks {
        a.insert((*at).min(a.len()), task.clone());
    }
    !tasks.is_empty()
}

fn task_text(task: &Value) -> &str {
    task["t"].as_str().unwrap_or("")
}

fn is_done(task: &Value) -> bool {
    task["d"].as_bool().unwrap_or(false)
}

/// Where the task reading `text` is now: at `at` if it is still there (the list may have changed).
fn find_task(items: &[Value], at: usize, text: &str) -> Option<usize> {
    if items.get(at).map(|t| task_text(t) == text).unwrap_or(false) {
        return Some(at);
    }
    items.iter().position(|t| task_text(t) == text)
}

/// Ticks or re-opens a task; finished ones go to the end, re-opened ones to the end of the open ones.
fn toggle_task(a: &mut Vec<Value>, i: usize) -> bool {
    if i >= a.len() {
        return false;
    }
    let mut it = a.remove(i);
    let d = is_done(&it);
    it["d"] = json!(!d);
    if d {
        let pos = a.iter().rposition(|x| !is_done(x)).map(|p| p + 1).unwrap_or(0);
        a.insert(pos, it);
    } else {
        a.push(it);
    }
    true
}

/// A click on "+", with `typed` in the add field: adds it and stays open for the next one; with
/// nothing typed it opens the field or closes it again.
/// Returns (the field is open, a task was added).
fn plus_clicked(data: &mut Value, typed: &str, open: bool) -> (bool, bool) {
    let Some(a) = data.get_mut("items").and_then(|v| v.as_array_mut()) else { return (true, false) };
    let typed = typed.trim();
    if typed.is_empty() {
        return (!open, false);
    }
    a.push(json!({ "t": typed, "d": false }));
    (true, true)
}

/// A task corrected in place: empty or the same text leaves it as it was.
fn apply_edit(a: &mut [Value], at: usize, old: &str, new: &str) -> bool {
    let new = new.trim();
    match find_task(a, at, old) {
        Some(i) if !new.is_empty() && new != old => {
            a[i]["t"] = json!(new);
            true
        }
        _ => false,
    }
}

/// Takes the tasks at `places` (ascending) off the list.
fn take_tasks(a: &mut Vec<Value>, places: &[usize]) -> RemovedTasks {
    let mut out = RemovedTasks::new();
    for &i in places.iter().rev() {
        if i < a.len() {
            out.push((i, a.remove(i)));
        }
    }
    out.reverse();
    out
}

/// Drag to reorder. `group` = stored places (ascending) of the rows shown together (the open ones, or
/// the finished ones); the row `group[from]` is dropped into gap `gap` (0 = above the first row,
/// `group.len()` = below the last).
fn move_task(a: &mut Vec<Value>, group: &[usize], from: usize, gap: usize) -> bool {
    if from >= group.len() || gap > group.len() || gap == from || gap == from + 1 || group.iter().any(|&i| i >= a.len()) {
        return false;
    }
    let src = group[from];
    let target = if gap < group.len() { group[gap] } else { group[group.len() - 1] + 1 };
    let it = a.remove(src);
    a.insert(if src < target { target - 1 } else { target }, it);
    true
}

/// A task being corrected in place (temporary, never saved).
#[derive(Clone)]
struct Editing {
    at: usize,
    old: String,
    buf: String,
    /// The field still has to take the keyboard.
    fresh: bool,
    /// The box's window has had the keyboard since the edit began.
    in_front: bool,
}

impl DeskWidget for Todo {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = text_scale(data);
        let mut out = WidgetOutput::default();
        if !data.get("items").map(|s| s.is_array()).unwrap_or(false) {
            data["items"] = json!([]);
        }
        // The task being typed (not saved until it is added).
        // (All temporary state is per box: every box's widget has the same egui ids.)
        let bid = current_box(ui.ctx());
        let nid = egui::Id::new(("todo-new", bid));
        let mut new: String = ui.ctx().data(|d| d.get_temp(nid)).unwrap_or_default();
        // The add field is hidden until the "+" in the footer is clicked, so it takes no room most of
        // the time; an empty list says so instead.
        let aid = egui::Id::new(("todo-adding", bid));
        let empty = data["items"].as_array().map(|a| a.is_empty()).unwrap_or(true);
        let mut adding: bool = ui.ctx().data(|d| d.get_temp(aid)).unwrap_or(false);
        let mut focus_now = false;
        if empty && !adding {
            let line = egui::RichText::new(t("Click + to add a task")).size(13.0 * sc).color(crate::ink::soft());
            let r = ui.add(egui::Label::new(line).selectable(false).sense(egui::Sense::click()));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                adding = true;
                focus_now = true;
            }
        } else if adding {
            let hint = egui::RichText::new(t("Add a task, then Enter")).color(crate::ink::soft());
            let r = egui::Frame::new()
                .fill(crate::ink::field())
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::TextEdit::singleline(&mut new)
                            .frame(false)
                            .font(egui::FontId::proportional(13.0 * sc))
                            .text_color(crate::ink::text())
                            .hint_text(hint)
                            .desired_width(f32::INFINITY),
                    )
                })
                .inner;
            // Esc counts only while this field has the keyboard (not for the whole window).
            let has_kb = r.has_focus() || r.lost_focus();
            let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), has_kb && i.key_pressed(egui::Key::Escape)));
            // The pointer is on the "+" (its place from the last pass): a click there closes the
            // field itself, so losing the focus must not close it first.
            let over_plus = ui
                .ctx()
                .data(|d| d.get_temp::<egui::Rect>(aid.with("plus")))
                .zip(ui.input(|i| i.pointer.hover_pos()))
                .map(|(r, p)| r.contains(p))
                .unwrap_or(false);
            if ui.ctx().data(|d| d.get_temp::<bool>(aid.with("focus"))).unwrap_or(false) {
                r.request_focus();
                ui.ctx().data_mut(|d| d.remove::<bool>(aid.with("focus")));
            }
            // A click on the desktop or in another window: this window no longer has the keyboard, but the
            // field isn't told (egui keeps it for when the window comes back).
            let front = ui.input(|i| i.viewport().focused.unwrap_or(false));
            let fid = aid.with("front");
            let was_front = ui.ctx().data(|d| d.get_temp::<bool>(fid)).unwrap_or(false);
            let left = was_front && !front;
            ui.ctx().data_mut(|d| d.insert_temp(fid, front));
            if r.lost_focus() && enter && !new.trim().is_empty() {
                if let Some(a) = data["items"].as_array_mut() {
                    a.push(json!({ "t": new.trim(), "d": false }));
                }
                new.clear();
                out.changed = true;
                // Stays open for the next one.
                r.request_focus();
            } else if esc || (new.trim().is_empty() && (left || (r.lost_focus() && !over_plus))) {
                r.surrender_focus();
                ui.ctx().data_mut(|d| d.remove::<bool>(fid));
                new.clear();
                adding = false;
            }
            ui.add_space(4.0);
        }
        ui.ctx().data_mut(|d| d.insert_temp(nid, new));

        // Display order: open tasks first, then finished ones (stored order is kept).
        let (order, left, done_count): (Vec<usize>, usize, usize) = {
            let items = data["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            let is_done = |i: usize| items[i]["d"].as_bool().unwrap_or(false);
            let mut o: Vec<usize> = (0..items.len()).filter(|&i| !is_done(i)).collect();
            let left = o.len();
            o.extend((0..items.len()).filter(|&i| is_done(i)));
            (o, left, items.len() - left)
        };

        let mut remove: Option<usize> = None;
        let eid = egui::Id::new(("todo-edit", bid));
        let pid = egui::Id::new(("todo-click", bid));
        let did = egui::Id::new(("todo-drag", bid));
        let mut editing: Option<Editing> = ui.ctx().data(|d| d.get_temp(eid));
        // A click on a task's text waits to see whether it is a double-click: (place, text, when).
        let mut pending: Option<(usize, String, f64)> = ui.ctx().data(|d| d.get_temp(pid));
        // The task being dragged: (place, text).
        let mut dragged: Option<(usize, String)> = ui.ctx().data(|d| d.get_temp(did));
        let now = ui.input(|i| i.time);
        let wait = ui.ctx().options(|o| o.input_options.max_double_click_delay) + 0.02;
        // (The correction being typed ends: the new text and the place it was for.)
        let mut commit: Option<(usize, String, String)> = None;
        let mut flip_now: Option<(usize, String)> = None;
        // Each row's place in the stored list and where it was drawn (for dragging).
        let mut rows: Vec<(usize, egui::Rect)> = Vec::new();
        let accent = widget_accent(data, crate::app::accent());
        let check_col = on_accent(accent, Color32::WHITE);
        let list_h = (ui.available_height() - 52.0 * sc.max(1.0)).max(20.0);
        egui::ScrollArea::vertical().id_salt(("todo-list", bid)).max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let items = data["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            // The task being corrected is gone (the list changed under it).
            if editing.as_ref().map(|e| find_task(items, e.at, &e.old).is_none()).unwrap_or(false) {
                editing = None;
            }
            for &i in &order {
                let done = is_done(&items[i]);
                let text = task_text(&items[i]);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0 * sc.max(1.0)), egui::Sense::click_and_drag());
                rows.push((i, rect));
                let in_edit = editing.as_ref().map(|e| find_task(items, e.at, &e.old) == Some(i)).unwrap_or(false);
                let x_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - 14.0, rect.center().y), egui::vec2(22.0, 22.0));
                let x_resp = ui.interact(x_rect, resp.id.with("x"), egui::Sense::click());
                let hovered = ui.rect_contains_pointer(rect);
                let held = dragged.as_ref().map(|d| d.0 == i).unwrap_or(false);
                let p = ui.painter();
                if hovered || held {
                    p.rect_filled(rect, 7, crate::ink::row_hover());
                }
                // Round check box.
                let c = egui::pos2(rect.left() + 16.0, rect.center().y);
                if done {
                    p.circle_filled(c, 8.0, accent);
                    let st = egui::Stroke::new(1.8_f32, check_col);
                    p.line_segment([c + egui::vec2(-3.6, 0.2), c + egui::vec2(-1.0, 2.9)], st);
                    p.line_segment([c + egui::vec2(-1.0, 2.9), c + egui::vec2(3.8, -2.8)], st);
                } else {
                    p.circle_stroke(c, 7.5, egui::Stroke::new(1.5_f32, if hovered { crate::ink::text() } else { crate::ink::soft() }));
                }
                // Text.
                let col = if done { crate::ink::soft() } else { crate::ink::text() };
                let tw = (rect.width() - 34.0 - 28.0).max(20.0);
                if let Some(e) = editing.as_mut().filter(|_| in_edit) {
                    let field = egui::Rect::from_min_max(egui::pos2(rect.left() + 30.0, rect.top() + 2.0), egui::pos2(rect.left() + 34.0 + tw, rect.bottom() - 2.0));
                    ui.painter().rect_filled(field, 6.0, crate::ink::field());
                    let font = egui::FontId::proportional(14.0 * sc);
                    let h = ui.fonts(|f| f.row_height(&font));
                    let inner = egui::Rect::from_min_max(egui::pos2(rect.left() + 34.0, rect.center().y - h / 2.0), egui::pos2(field.right() - 4.0, rect.center().y + h / 2.0));
                    // (A child ui: `put` would move the next row up.)
                    let field_ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(inner));
                    let r = field_ui.add(egui::TextEdit::singleline(&mut e.buf).id(eid).frame(false).margin(egui::Margin::ZERO).desired_width(inner.width()).font(font).text_color(crate::ink::text()));
                    let front = ui.input(|i| i.viewport().focused.unwrap_or(false));
                    if e.fresh {
                        r.request_focus();
                        e.fresh = false;
                        ui.ctx().request_repaint();
                    } else if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        editing = None;
                    } else if !ui.memory(|m| m.has_focus(eid)) || (e.in_front && !front) {
                        // Enter, or a click elsewhere (in this box or outside it).
                        r.surrender_focus();
                        commit = Some((e.at, e.old.clone(), e.buf.clone()));
                        editing = None;
                    } else {
                        e.in_front |= front;
                    }
                } else {
                    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), egui::FontId::proportional(14.0 * sc), col);
                    job.wrap.max_width = tw;
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let galley = ui.fonts(|f| f.layout_job(job));
                    let tp = egui::pos2(rect.left() + 34.0, rect.center().y - galley.size().y / 2.0);
                    let gw = galley.size().x;
                    let gh = galley.size().y;
                    let cut = galley.elided;
                    let p = ui.painter();
                    p.galley(tp, galley, col);
                    if done {
                        let y = tp.y + gh * 0.55;
                        p.line_segment([egui::pos2(tp.x, y), egui::pos2(tp.x + gw, y)], egui::Stroke::new(1.0_f32, col));
                    }
                    // A task cut with "…" shows whole on hover.
                    if cut && dragged.is_none() {
                        resp.clone().on_hover_text(text);
                    }
                }
                // Remove "x" while hovered.
                if hovered && !in_edit && dragged.is_none() {
                    let xc = if x_resp.hovered() { crate::ink::strong() } else { crate::ink::faint() };
                    let xs = egui::Stroke::new(1.5_f32, xc);
                    let xcp = x_rect.center();
                    ui.painter().line_segment([xcp + egui::vec2(-4.0, -4.0), xcp + egui::vec2(4.0, 4.0)], xs);
                    ui.painter().line_segment([xcp + egui::vec2(-4.0, 4.0), xcp + egui::vec2(4.0, -4.0)], xs);
                }
                // The check box ticks at once; a click on the text waits for a possible second one.
                let on_check = resp.interact_pointer_pos().map(|p| p.x < rect.left() + 30.0).unwrap_or(false);
                if in_edit {
                    if resp.clicked() && on_check {
                        flip_now = Some((i, text.to_string()));
                    }
                } else if x_resp.clicked() {
                    remove = Some(i);
                } else if resp.double_clicked() && !on_check {
                    pending = None;
                    editing = Some(Editing { at: i, old: text.to_string(), buf: text.to_string(), fresh: true, in_front: false });
                    ui.ctx().request_repaint();
                } else if resp.clicked() {
                    if on_check {
                        flip_now = Some((i, text.to_string()));
                    } else {
                        // (A click already waiting on another task counts now.)
                        flip_now = pending.take().map(|p| (p.0, p.1));
                        pending = Some((i, text.to_string(), now + wait));
                    }
                }
                // A long list scrolls while a task is dragged along its top or bottom edge.
                if held && resp.dragged() && ui.input(|i| i.pointer.delta().y) != 0.0 {
                    if let Some(p) = resp.interact_pointer_pos() {
                        let view = ui.clip_rect();
                        if p.y < view.top() + 12.0 {
                            ui.scroll_with_delta(egui::vec2(0.0, 8.0));
                        } else if p.y > view.bottom() - 12.0 {
                            ui.scroll_with_delta(egui::vec2(0.0, -8.0));
                        }
                    }
                }
                if resp.drag_started_by(egui::PointerButton::Primary) && !in_edit && !x_resp.hovered() {
                    dragged = Some((i, text.to_string()));
                    pending = None;
                }
            }
        });
        // Dragging: a line shows where the task would land among its kind (open or finished).
        let mut drop: Option<(Vec<usize>, usize, usize)> = None;
        if let Some((at, text)) = dragged.clone() {
            let items = data["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            let (down, pos) = ui.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
            let found = find_task(items, at, &text);
            if let (Some(at), Some(pos)) = (found, pos) {
                let done = is_done(&items[at]);
                let group: Vec<(usize, egui::Rect)> = rows.iter().copied().filter(|r| r.0 < items.len() && is_done(&items[r.0]) == done).collect();
                let gap = group.iter().filter(|r| r.1.center().y < pos.y).count();
                let from = group.iter().position(|r| r.0 == at);
                let inside = ui.max_rect().expand(40.0).contains(pos);
                if let (Some(from), Some(first), Some(last), true) = (from, group.first(), group.last(), inside) {
                    if down {
                        let y = group.get(gap).map(|r| r.1.top() - 1.0).unwrap_or(last.1.bottom() + 1.0);
                        ui.painter().line_segment([egui::pos2(first.1.left() + 8.0, y), egui::pos2(first.1.right() - 8.0, y)], egui::Stroke::new(2.0_f32, accent));
                    } else {
                        drop = Some((group.iter().map(|r| r.0).collect(), from, gap));
                    }
                }
            }
            if !down || found.is_none() {
                dragged = None;
            }
        }
        // The waiting click was not a double-click after all.
        let mut wake = None;
        if let Some((at, text, due)) = pending.clone() {
            if now >= due && !ui.input(|i| i.pointer.any_down()) && flip_now.is_none() {
                flip_now = Some((at, text));
                pending = None;
            } else {
                wake = Some(Duration::from_secs_f64((due - now).max(0.05)));
            }
        }
        out.repaint_after = wake;
        ui.ctx().data_mut(|d| {
            match editing {
                Some(e) => d.insert_temp(eid, e),
                None => d.remove::<Editing>(eid),
            }
            match pending {
                Some(p) => d.insert_temp(pid, p),
                None => d.remove::<(usize, String, f64)>(pid),
            }
            match dragged {
                Some(x) => d.insert_temp(did, x),
                None => d.remove::<(usize, String)>(did),
            }
        });
        if let Some(a) = data["items"].as_array_mut() {
            // (Changes that keep every task's place go first.)
            if let Some((at, old, new)) = commit {
                out.changed |= apply_edit(a, at, &old, &new);
            }
            if let Some((group, from, gap)) = drop {
                out.changed |= move_task(a, &group, from, gap);
            } else if let Some(i) = remove {
                let gone = take_tasks(a, &[i]);
                if !gone.is_empty() {
                    ui.ctx().data_mut(|d| d.insert_temp(removed_id(), gone));
                    out.changed = true;
                }
            }
            if let Some(i) = flip_now.and_then(|(at, text)| find_task(a, at, &text)) {
                out.changed |= toggle_task(a, i);
            }
        }

        // A thin, quiet progress track (only once something is done), inset like the check boxes.
        ui.add_space(4.0);
        let (lr, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 2.0), egui::Sense::hover());
        if done_count > 0 {
            let lr = lr.shrink2(egui::vec2(8.0, 0.0));
            ui.painter().rect_filled(lr, 1.0, crate::ink::white_alpha(14));
            let mut f = lr;
            f.set_width(lr.width() * done_count as f32 / (left + done_count) as f32);
            ui.painter().rect_filled(f, 1.0, accent.linear_multiply(0.8));
        }
        ui.add_space(4.0);

        // Footer.
        let footer_w = (ui.available_width() - 8.0).max(40.0);
        ui.allocate_ui_with_layout(egui::vec2(footer_w, 22.0 * sc.max(1.0)), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // The "+" sits under the check boxes and "N left" under the task text.
            ui.add_space(7.0);
            // "+": shows the add field, or adds what is typed in it.
            let (pr, presp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
            let pc = if presp.hovered() { crate::ink::strong() } else { crate::ink::soft() };
            if presp.hovered() {
                ui.painter().circle_filled(pr.center(), 9.0, crate::ink::row_hover());
                ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
            }
            let ps = egui::Stroke::new(1.6_f32, pc);
            ui.painter().line_segment([pr.center() - egui::vec2(5.0, 0.0), pr.center() + egui::vec2(5.0, 0.0)], ps);
            ui.painter().line_segment([pr.center() - egui::vec2(0.0, 5.0), pr.center() + egui::vec2(0.0, 5.0)], ps);
            ui.ctx().data_mut(|d| d.insert_temp(aid.with("plus"), pr));
            if presp.clicked() {
                let typed: String = ui.ctx().data_mut(|d| d.remove_temp(nid)).unwrap_or_default();
                let (open, added) = plus_clicked(data, &typed, adding);
                adding = open;
                focus_now = open;
                out.changed |= added;
            }
            ui.add_space(9.0);
            ui.label(egui::RichText::new(crate::i18n::tf("{} left", &[&left])).size(12.0 * sc).color(crate::ink::faint()));
            if done_count > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = ui.add(egui::Label::new(egui::RichText::new(t("Remove finished tasks")).size(12.0 * sc).color(crate::ink::soft())).sense(egui::Sense::click()));
                    if r.hovered() {
                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                        let y = r.rect.bottom();
                        ui.painter().line_segment([egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)], egui::Stroke::new(1.0_f32, crate::ink::soft()));
                    }
                    if r.clicked() {
                        if let Some(a) = data["items"].as_array_mut() {
                            let finished: Vec<usize> = (0..a.len()).filter(|&i| is_done(&a[i])).collect();
                            let gone = take_tasks(a, &finished);
                            ui.ctx().data_mut(|d| d.insert_temp(removed_id(), gone));
                            out.changed = true;
                        }
                    }
                });
            }
        });
        ui.add_space(8.0);
        ui.ctx().data_mut(|d| {
            d.insert_temp(aid, adding);
            if focus_now {
                d.insert_temp(aid.with("focus"), true);
            }
        });
        if focus_now {
            ui.ctx().request_repaint();
        }
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        look_settings(ui, data, true)
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &str) -> Vec<Value> {
        names.chars().map(|c| json!({ "t": c.to_string(), "d": false })).collect()
    }

    fn names(a: &[Value]) -> String {
        a.iter().map(task_text).collect()
    }

    #[test]
    fn removed_tasks_go_back_to_their_places_also_after_adding() {
        let mut a = list("abcde");
        let gone = take_tasks(&mut a, &[1, 3]);
        assert_eq!(names(&a), "ace");
        a.push(json!({ "t": "f", "d": false }));
        let mut data = json!({ "items": a });
        assert!(put_back_tasks(&mut data, &gone));
        assert_eq!(names(data["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[])), "abcdef");
        assert!(!put_back_tasks(&mut json!({}), &gone));
    }

    #[test]
    fn dragging_moves_within_the_shown_group() {
        // Open tasks at places 0, 2 and 3 (1 is finished).
        let group = [0, 2, 3];
        let mut a = list("axbc");
        assert!(move_task(&mut a, &group, 0, 3));
        assert_eq!(names(&a), "xbca");
        let mut a = list("axbc");
        assert!(move_task(&mut a, &group, 2, 0));
        assert_eq!(names(&a), "caxb");
        let mut a = list("axbc");
        assert!(!move_task(&mut a, &group, 1, 1));
        assert!(!move_task(&mut a, &group, 1, 2));
        assert!(!move_task(&mut a, &group, 3, 0));
        assert_eq!(names(&a), "axbc");
    }

    #[test]
    fn a_correction_needs_new_text_and_finds_its_task() {
        let mut a = list("ab");
        assert!(!apply_edit(&mut a, 0, "a", "  "));
        assert!(!apply_edit(&mut a, 0, "a", "a"));
        assert!(!apply_edit(&mut a, 0, "gone", "z"));
        assert!(apply_edit(&mut a, 0, "b", " z "));
        assert_eq!(names(&a), "az");
    }

    #[test]
    fn plus_adds_what_is_typed_or_opens_and_closes_the_field() {
        let mut data = json!({ "items": [] });
        assert_eq!(plus_clicked(&mut data, "", false), (true, false));
        assert_eq!(plus_clicked(&mut data, " ", true), (false, false));
        assert_eq!(plus_clicked(&mut data, " milk ", true), (true, true));
        assert_eq!(data["items"], json!([{ "t": "milk", "d": false }]));
        assert_eq!(plus_clicked(&mut data, "", true), (false, false));
        assert_eq!(plus_clicked(&mut data, "", false), (true, false));
    }

    #[test]
    fn ticking_moves_to_the_end_and_back() {
        let mut a = list("abc");
        assert!(toggle_task(&mut a, 0));
        assert_eq!(names(&a), "bca");
        assert!(toggle_task(&mut a, 2));
        assert_eq!(names(&a), "bca");
        assert!(!is_done(&a[2]));
        assert!(!toggle_task(&mut a, 9));
    }
}
