//! The month Calendar widget.

use super::*;

pub(super) struct Calendar;

impl DeskWidget for Calendar {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        use chrono::{Datelike, NaiveDate};
        let sc = text_scale(data);
        let accent = widget_accent(data, Color32::from_rgb(70, 140, 230));
        let mut out = WidgetOutput::default();
        let today = chrono::Local::now().date_naive();
        let sunday_first = data_bool(data, "sunday", false);
        // Months away from this one (arrows), not saved.
        let mid = ui.make_persistent_id("cal-month");
        let mut shift: i32 = ui.ctx().data(|d| d.get_temp(mid)).unwrap_or(0);
        let months = today.year() * 12 + today.month0() as i32 + shift;
        let (y, m) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
        let Some(first) = NaiveDate::from_ymd_opt(y, m, 1) else { return out };
        ui
            .vertical(|ui| {
                ui.horizontal(|ui| {
                    if arrow_button(ui, "‹", sc) {
                        shift -= 1;
                    }
                    let title = egui::RichText::new(crate::i18n::month_year(first)).size(15.0 * sc).color(crate::ink::strong());
                    let w = (ui.available_width() - 24.0 * sc).max(40.0);
                    if ui.add_sized([w, 20.0 * sc], egui::Button::new(title).frame(false)).on_hover_text(t("Back to today")).clicked() {
                        shift = 0;
                    }
                    if arrow_button(ui, "›", sc) {
                        shift += 1;
                    }
                });
                let names: [&str; 7] = if sunday_first {
                    [6, 0, 1, 2, 3, 4, 5].map(crate::i18n::weekday_short)
                } else {
                    [0, 1, 2, 3, 4, 5, 6].map(crate::i18n::weekday_short)
                };
                let cw = ui.available_width() / 7.0;
                let ch = ((ui.available_height() - 20.0) / 6.0).clamp(14.0, 34.0);
                let (head, _) = ui.allocate_exact_size(egui::vec2(cw * 7.0, 18.0 * sc), Sense::hover());
                for (i, n) in names.iter().enumerate() {
                    let c = Pos2::new(head.min.x + cw * (i as f32 + 0.5), head.center().y);
                    ui.painter().text(c, egui::Align2::CENTER_CENTER, *n, egui::FontId::proportional(11.5 * sc), crate::ink::gray(215));
                }
                let lead = if sunday_first { first.weekday().num_days_from_sunday() } else { first.weekday().num_days_from_monday() } as i64;
                let (grid, _) = ui.allocate_exact_size(egui::vec2(cw * 7.0, ch * 6.0), Sense::hover());
                for cell in 0..42i64 {
                    let day = first + chrono::Duration::days(cell - lead);
                    let c = Pos2::new(grid.min.x + cw * ((cell % 7) as f32 + 0.5), grid.min.y + ch * ((cell / 7) as f32 + 0.5));
                    let this_month = day.month() == m;
                    if !this_month {
                        continue; // only this month's days
                    }
                    if day == today {
                        ui.painter().circle_filled(c, (ch.min(cw) / 2.0 - 1.0).max(7.0), accent);
                    }
                    let col = if day == today { on_accent(accent, crate::ink::strong()) } else { crate::ink::gray(230) };
                    ui.painter().text(c, egui::Align2::CENTER_CENTER, day.day().to_string(), egui::FontId::proportional(13.0 * sc), col);
                }
            });
        ui.ctx().data_mut(|d| d.insert_temp(mid, shift));
        // Next redraw: just after midnight (the day changes), nothing in between.
        let now = chrono::Local::now().naive_local();
        let next = (today + chrono::Duration::days(1)).and_hms_opt(0, 0, 5).unwrap_or(now);
        out.repaint_after = Some((next - now).to_std().unwrap_or(Duration::from_secs(3600)));
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = look_settings(ui, data, true);
        let mut sunday = data_bool(data, "sunday", false);
        if ui.checkbox(&mut sunday, t("Week starts on Sunday")).changed() {
            data["sunday"] = json!(sunday);
            changed = true;
        }
        changed
    }
}

