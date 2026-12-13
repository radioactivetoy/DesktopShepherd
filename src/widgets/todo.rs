//! The To-do list widget.

use super::*;

pub(super) struct Todo;
impl DeskWidget for Todo {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = text_scale(data);
        let mut out = WidgetOutput::default();
        if !data.get("items").map(|s| s.is_array()).unwrap_or(false) {
            data["items"] = json!([]);
        }
        // The task being typed (not saved until it is added).
        let nid = ui.make_persistent_id("todo-new");
        let mut new: String = ui.ctx().data(|d| d.get_temp(nid)).unwrap_or_default();
        // The add field is hidden until the "+" in the footer is clicked (always shown while the
        // list is empty), so it takes no room most of the time.
        let aid = ui.make_persistent_id("todo-adding");
        let empty = data["items"].as_array().map(|a| a.is_empty()).unwrap_or(true);
        let mut adding: bool = ui.ctx().data(|d| d.get_temp(aid)).unwrap_or(false);
        let mut focus_now = false;
        if adding || empty {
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
            if r.lost_focus() && enter && !new.trim().is_empty() {
                if let Some(a) = data["items"].as_array_mut() {
                    a.push(json!({ "t": new.trim(), "d": false }));
                }
                new.clear();
                out.changed = true;
                // Keep the field open (also when it was only shown because the list was empty).
                adding = true;
                r.request_focus();
            } else if esc || (r.lost_focus() && new.trim().is_empty() && !over_plus) {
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
        let mut toggle: Option<usize> = None;
        let accent = widget_accent(data, crate::app::accent());
        let check_col = on_accent(accent, Color32::WHITE);
        let list_h = (ui.available_height() - 52.0 * sc.max(1.0)).max(20.0);
        egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let items = data["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            for &i in &order {
                let done = items[i]["d"].as_bool().unwrap_or(false);
                let text = items[i]["t"].as_str().unwrap_or("");
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0 * sc.max(1.0)), egui::Sense::click());
                let x_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - 14.0, rect.center().y), egui::vec2(22.0, 22.0));
                let x_resp = ui.interact(x_rect, resp.id.with("x"), egui::Sense::click());
                let hovered = ui.rect_contains_pointer(rect);
                let p = ui.painter();
                if hovered {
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
                let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), egui::FontId::proportional(14.0 * sc), col);
                job.wrap.max_width = tw;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let galley = ui.fonts(|f| f.layout_job(job));
                let tp = egui::pos2(rect.left() + 34.0, rect.center().y - galley.size().y / 2.0);
                let gw = galley.size().x;
                let gh = galley.size().y;
                let p = ui.painter();
                p.galley(tp, galley, col);
                if done {
                    let y = tp.y + gh * 0.55;
                    p.line_segment([egui::pos2(tp.x, y), egui::pos2(tp.x + gw, y)], egui::Stroke::new(1.0_f32, col));
                }
                // Remove "x" while hovered.
                if hovered {
                    let xc = if x_resp.hovered() { crate::ink::strong() } else { crate::ink::faint() };
                    let xs = egui::Stroke::new(1.5_f32, xc);
                    let xcp = x_rect.center();
                    p.line_segment([xcp + egui::vec2(-4.0, -4.0), xcp + egui::vec2(4.0, 4.0)], xs);
                    p.line_segment([xcp + egui::vec2(-4.0, 4.0), xcp + egui::vec2(4.0, -4.0)], xs);
                }
                if x_resp.clicked() {
                    remove = Some(i);
                } else if resp.clicked() {
                    toggle = Some(i);
                }
            }
        });
        if let Some(a) = data["items"].as_array_mut() {
            if let Some(i) = toggle {
                if let Some(mut it) = (i < a.len()).then(|| a.remove(i)) {
                    let d = it["d"].as_bool().unwrap_or(false);
                    it["d"] = json!(!d);
                    if d {
                        // Re-opened: back to the end of the open tasks.
                        let pos = a.iter().rposition(|x| !x["d"].as_bool().unwrap_or(false)).map(|p| p + 1).unwrap_or(0);
                        a.insert(pos, it);
                    } else {
                        a.push(it);
                    }
                    out.changed = true;
                }
            }
            if let Some(i) = remove {
                if i < a.len() {
                    a.remove(i);
                    out.changed = true;
                }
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
            // "+": shows the add field.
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
                adding = !adding;
                focus_now = adding;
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
                            a.retain(|it| !it["d"].as_bool().unwrap_or(false));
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


