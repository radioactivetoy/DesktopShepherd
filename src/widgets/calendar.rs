//! The month Calendar widget.

use super::*;

pub(super) struct Calendar;

/// The first day of the week (0 = Monday): the person's saved "Week starts on Sunday" choice,
/// else what Windows says.
fn first_day(data: &Value) -> u32 {
    match data.get("sunday").and_then(|v| v.as_bool()) {
        Some(true) => 6,
        Some(false) => 0,
        None => crate::regional::get().first_day,
    }
}

/// The number of the week in the row starting on `start`: the US way for weeks starting on
/// Sunday (week 1 holds 1 January), else the ISO number of the row's Thursday.
fn week_number(start: chrono::NaiveDate, first_day: u32) -> u32 {
    use chrono::{Datelike, Duration as Days, NaiveDate};
    if first_day == 6 {
        let year = (start + Days::days(6)).year();
        let Some(jan1) = NaiveDate::from_ymd_opt(year, 1, 1) else { return 1 };
        let first_row = jan1 - Days::days(jan1.weekday().num_days_from_sunday() as i64);
        ((start - first_row).num_days() / 7 + 1).max(1) as u32
    } else {
        (start + Days::days(((3 + 7 - first_day % 7) % 7) as i64)).iso_week().week()
    }
}

/// One line of text cut with "…" at `width`.
fn line(p: &egui::Painter, text: String, size: f32, colour: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text, egui::FontId::proportional(size), colour);
    job.wrap.max_width = width.max(10.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    p.layout_job(job)
}

/// The events of a clicked day, in a small list over the half of the grid away from it. Returns
/// true when the list was clicked (it closes).
fn day_list(ui: &mut Ui, grid: egui::Rect, low: bool, day: chrono::NaiveDate, events: &[([u8; 3], &crate::agenda::Occurrence)], sc: f32) -> bool {
    let row = 16.0 * sc;
    // A heading, then as many events as the grid holds, the last line saying how many are left.
    let room = (((grid.height() - 8.0) / row).floor() as usize).saturating_sub(1).max(1);
    let shown = if events.len() > room { room.saturating_sub(1) } else { events.len() };
    let lines = 1 + shown + usize::from(events.len() > shown);
    let h = lines as f32 * row + 8.0;
    let top = if low { grid.min.y } else { grid.max.y - h };
    let r = egui::Rect::from_min_size(Pos2::new(grid.min.x, top), egui::vec2(grid.width(), h));
    let resp = ui.interact(r, ui.id().with("cal-day-list"), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, 6.0, crate::theme::menu());
    p.rect_stroke(r, 6.0, Stroke::new(1.0_f32, crate::theme::line()), egui::StrokeKind::Inside);
    let mut y = r.min.y + 4.0;
    let text_w = r.width() - 20.0;
    let mut put = |x: f32, width: f32, text: String, size: f32, colour: Color32| {
        let g = line(p, text, size, colour, width);
        p.galley(Pos2::new(x, y + (row - g.size().y) / 2.0), g, colour);
        y += row;
    };
    put(r.min.x + 8.0, text_w, crate::i18n::long_date(day), 12.0 * sc, crate::theme::strong());
    for (_, e) in events.iter().take(shown) {
        let when = if e.all_day || e.start.date() != day { String::new() } else { format!("{}  ", crate::regional::time(&e.start)) };
        put(r.min.x + 14.0, text_w - 6.0, format!("{when}{}", e.title), 12.0 * sc, crate::theme::strong());
    }
    if events.len() > shown {
        put(r.min.x + 14.0, text_w, format!("+{}", events.len() - shown), 11.5 * sc, crate::theme::soft());
    }
    for (k, ([cr, cg, cb], _)) in events.iter().take(shown).enumerate() {
        p.circle_filled(Pos2::new(r.min.x + 8.0, r.min.y + 4.0 + row * (k as f32 + 1.5)), 2.5, Color32::from_rgb(*cr, *cg, *cb));
    }
    resp.clicked()
}

impl DeskWidget for Calendar {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        use chrono::{Datelike, NaiveDate};
        let sc = text_scale(data);
        let accent = widget_accent(data, Color32::from_rgb(70, 140, 230));
        let mut out = WidgetOutput::default();
        let today = chrono::Local::now().date_naive();
        let first_day = first_day(data);
        // Months away from this one (arrows), not saved.
        let mid = ui.make_persistent_id("cal-month");
        let mut shift: i32 = ui.ctx().data(|d| d.get_temp(mid)).unwrap_or(0);
        let shift_before = shift;
        // The clicked day whose events are listed, not saved.
        let did = ui.make_persistent_id("cal-chosen");
        let mut chosen: Option<NaiveDate> = ui.ctx().data(|d| d.get_temp(did));
        let weeks = data_bool(data, "weeks", false);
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
                let names: [&str; 7] = [0, 1, 2, 3, 4, 5, 6].map(|i| crate::i18n::weekday_short(first_day + i));
                // Week numbers take a narrow column on the left.
                let wk = if weeks { 20.0 * sc } else { 0.0 };
                let cw = (ui.available_width() - wk) / 7.0;
                let ch = ((ui.available_height() - 20.0) / 6.0).clamp(14.0, 34.0);
                let (head, _) = ui.allocate_exact_size(egui::vec2(wk + cw * 7.0, 18.0 * sc), Sense::hover());
                for (i, n) in names.iter().enumerate() {
                    let c = Pos2::new(head.min.x + wk + cw * (i as f32 + 0.5), head.center().y);
                    ui.painter().text(c, egui::Align2::CENTER_CENTER, *n, egui::FontId::proportional(11.5 * sc), crate::ink::gray(215));
                }
                let lead = crate::regional::week_column(first, first_day) as i64;
                let (area, _) = ui.allocate_exact_size(egui::vec2(wk + cw * 7.0, ch * 6.0), Sense::hover());
                let grid = egui::Rect::from_min_max(Pos2::new(area.min.x + wk, area.min.y), area.max);
                let grid_first = first - chrono::Duration::days(lead);
                // What an Agenda widget has loaded (nothing is downloaded for this).
                let calendars = crate::agenda::loaded();
                let days = crate::agenda::by_day(calendars.iter().map(|(c, e)| (*c, e.as_slice())), grid_first, 42);
                let marked = days.iter().any(|d| !d.is_empty());
                if weeks {
                    for row in 0..6 {
                        let n = week_number(grid_first + chrono::Duration::days(row * 7), first_day);
                        let c = Pos2::new(area.min.x + wk / 2.0, grid.min.y + ch * (row as f32 + 0.5));
                        ui.painter().text(c, egui::Align2::CENTER_CENTER, n.to_string(), egui::FontId::proportional(10.0 * sc), crate::ink::gray(150));
                    }
                }
                // (A new month closes the list.)
                if shift != shift_before {
                    chosen = None;
                }
                for cell in 0..42i64 {
                    let day = grid_first + chrono::Duration::days(cell);
                    let r = egui::Rect::from_min_size(Pos2::new(grid.min.x + cw * (cell % 7) as f32, grid.min.y + ch * (cell / 7) as f32), egui::vec2(cw, ch));
                    // With events about, numbers sit a little higher to leave room for the dots.
                    let c = r.center() - egui::vec2(0.0, if marked { 2.0 } else { 0.0 });
                    let this_month = day.month() == m;
                    let is_today = this_month && day == today;
                    if is_today {
                        ui.painter().circle_filled(c, (ch.min(cw) / 2.0 - if marked { 3.0 } else { 1.0 }).max(7.0), accent);
                    }
                    let col = if is_today { on_accent(accent, crate::ink::strong()) } else { crate::ink::gray(if this_month { 230 } else { 130 }) };
                    ui.painter().text(c, egui::Align2::CENTER_CENTER, day.day().to_string(), egui::FontId::proportional(13.0 * sc), col);
                    // One dot per calendar colour with events that day (at most three).
                    let mut dots: Vec<[u8; 3]> = Vec::new();
                    for (colour, _) in &days[cell as usize] {
                        if !dots.contains(colour) && dots.len() < 3 {
                            dots.push(*colour);
                        }
                    }
                    for (k, [cr, cg, cb]) in dots.iter().enumerate() {
                        let x = r.center().x + (k as f32 - (dots.len() as f32 - 1.0) / 2.0) * 5.0;
                        ui.painter().circle_filled(Pos2::new(x, r.max.y - 2.0), 1.8, Color32::from_rgb(*cr, *cg, *cb));
                    }
                    if ui.interact(r, ui.id().with(("cal-day", cell)), Sense::click()).clicked() {
                        chosen = (!dots.is_empty() && chosen != Some(day)).then_some(day);
                        ui.ctx().request_repaint();
                    }
                }
                if let Some(day) = chosen {
                    let cell = (day - grid_first).num_days();
                    match usize::try_from(cell).ok().and_then(|c| days.get(c)).filter(|d| !d.is_empty()) {
                        Some(events) => {
                            if day_list(ui, grid, cell / 7 >= 3, day, events, sc) || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                chosen = None;
                                ui.ctx().request_repaint();
                            }
                        }
                        None => chosen = None,
                    }
                }
            });
        ui.ctx().data_mut(|d| match chosen {
            Some(day) => d.insert_temp(did, day),
            None => d.remove::<NaiveDate>(did),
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
        let mut changed = false;
        let mut sunday = first_day(data) == 6;
        if ui.checkbox(&mut sunday, t("Week starts on Sunday")).changed() {
            data["sunday"] = json!(sunday);
            changed = true;
        }
        let mut weeks = data_bool(data, "weeks", false);
        if ui.checkbox(&mut weeks, t("Week numbers")).changed() {
            data["weeks"] = json!(weeks);
            changed = true;
        }
        ui.separator();
        changed |= look_settings(ui, data, true);
        changed
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn week_numbers() {
        let d = |y, m, day| chrono::NaiveDate::from_ymd_opt(y, m, day).unwrap();
        // ISO: 2026 has 53 weeks; its last one holds 1 January 2027.
        assert_eq!(week_number(d(2026, 12, 28), 0), 53);
        assert_eq!(week_number(d(2027, 1, 4), 0), 1);
        // A week starting on Saturday takes the number of the Monday in it.
        assert_eq!(week_number(d(2027, 1, 2), 5), 1);
        // US: the week holding 1 January is week 1.
        assert_eq!(week_number(d(2026, 12, 27), 6), 1);
        assert_eq!(week_number(d(2026, 12, 20), 6), 52);
        assert_eq!(week_number(d(2027, 1, 3), 6), 2);
    }

    #[test]
    fn a_saved_week_start_wins() {
        assert_eq!(first_day(&json!({"sunday": true})), 6);
        assert_eq!(first_day(&json!({"sunday": false})), 0);
        assert_eq!(first_day(&json!({})), crate::regional::get().first_day);
    }
}
