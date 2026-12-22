//! The countdown widget: up to five dates with a title each ("Holiday - 12 days"). Entries are
//! typed in the widget settings (YYYY-MM-DD, optional HH:MM). It only redraws at midnight (or each
//! minute when "Show hours too" is on), nothing in between.

use crate::i18n::{t, tf};
use crate::widgets::{look_settings, text_scale, widget_accent, DeskWidget, WidgetOutput};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use egui::{Color32, Pos2, Sense, Ui};
use serde_json::{json, Value};
use std::time::Duration;

pub const MAX_ENTRIES: usize = 5;

/// How far a date is from today, in whole calendar days (negative = in the past).
pub fn day_diff(target: NaiveDate, today: NaiveDate) -> i64 {
    (target - today).num_days()
}

/// What the face says for a day difference (with the name of the language in use).
pub fn days_text(days: i64) -> String {
    match days {
        0 => t("Today").to_string(),
        1 => t("Tomorrow").to_string(),
        -1 => t("Yesterday").to_string(),
        d if d > 1 => tf("{} days", &[&d]),
        d => tf("{} days ago", &[&-d]),
    }
}

/// Whole days and hours left until `target` (None if it is already past).
pub fn days_hours_left(target: NaiveDateTime, now: NaiveDateTime) -> Option<(i64, i64, i64)> {
    let mins = (target - now).num_minutes();
    if mins <= 0 {
        return None;
    }
    Some((mins / 1440, (mins % 1440) / 60, mins % 60))
}

fn left_text(target: NaiveDateTime, now: NaiveDateTime, with_hours: bool) -> String {
    if with_hours {
        if let Some((d, h, m)) = days_hours_left(target, now) {
            return if d > 0 {
                tf("{} d {} h", &[&d, &h])
            } else if h > 0 {
                tf("{} h {} min", &[&h, &m])
            } else {
                tf("{} min", &[&m])
            };
        }
    }
    days_text(day_diff(target.date(), now.date()))
}

/// One saved entry: its title, date and (optional) time. None if the date isn't valid.
pub fn parse_entry(e: &Value) -> Option<(String, NaiveDateTime)> {
    let title = e.get("title").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let date = NaiveDate::parse_from_str(e.get("date").and_then(|v| v.as_str()).unwrap_or("").trim(), "%Y-%m-%d").ok()?;
    let time = e.get("time").and_then(|v| v.as_str()).unwrap_or("").trim();
    let time = if time.is_empty() { NaiveTime::MIN } else { NaiveTime::parse_from_str(time, "%H:%M").ok()? };
    Some((title, date.and_time(time)))
}

pub struct Countdown;

impl DeskWidget for Countdown {
    fn needs_setup(&self) -> bool {
        true
    }

    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = text_scale(data);
        let with_hours = data.get("hours").and_then(|v| v.as_bool()).unwrap_or(false);
        let accent = widget_accent(data, Color32::from_rgb(110, 190, 255));
        let now = chrono::Local::now();
        let entries: Vec<(String, NaiveDateTime)> = data.get("items").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(parse_entry).take(MAX_ENTRIES).collect()).unwrap_or_default();
        let rect = ui.max_rect();
        if entries.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t("Right-click here and choose \"Widget settings…\" to add dates.")).size(13.0 * sc).color(crate::ink::gray(220)));
        } else {
            let naive_now = now.naive_local();
            let p = ui.painter_at(rect);
            let mut y = rect.min.y + 4.0;
            for (i, (title, target)) in entries.iter().enumerate() {
                let text = left_text(*target, naive_now, with_hours);
                if i == 0 {
                    // The first one is big, as large as the box allows.
                    let big = ((rect.height() * 0.3).min(rect.width() * 0.16)).clamp(20.0, 52.0) * sc;
                    p.text(Pos2::new(rect.center().x, y + 8.0 * sc), egui::Align2::CENTER_CENTER, &title.clone(), egui::FontId::proportional(14.0 * sc), crate::ink::gray(215));
                    let r = p.text(Pos2::new(rect.center().x, y + 16.0 * sc + big * 0.55), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(big), accent);
                    y = r.max.y + 8.0;
                } else {
                    let row_h = 20.0 * sc;
                    if y + row_h > rect.max.y + 1.0 {
                        break;
                    }
                    let row = egui::Rect::from_min_size(Pos2::new(rect.min.x, y), egui::vec2(rect.width(), row_h));
                    let right = p.text(Pos2::new(row.max.x - 6.0, row.center().y), egui::Align2::RIGHT_CENTER, text, egui::FontId::proportional(14.0 * sc), crate::ink::strong());
                    let mut job = egui::text::LayoutJob::simple_singleline(title.clone(), egui::FontId::proportional(14.0 * sc), crate::ink::gray(215));
                    job.wrap.max_width = (right.min.x - row.min.x - 14.0).max(20.0);
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    job.wrap.overflow_character = Some('…');
                    let g = p.layout_job(job);
                    p.galley(Pos2::new(row.min.x + 6.0, row.center().y - g.size().y / 2.0), g, crate::ink::gray(215));
                    y += row_h;
                }
            }
            ui.allocate_rect(rect, Sense::hover());
        }
        // Next midnight (or the next minute with hours); nothing in between.
        let secs = if with_hours {
            60 - now.second() as u64
        } else {
            let left = 86_400 - now.num_seconds_from_midnight() as u64;
            left.max(1)
        };
        WidgetOutput { changed: false, repaint_after: Some(Duration::from_secs(secs) + Duration::from_millis(500)) }
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        let mut hours = data.get("hours").and_then(|v| v.as_bool()).unwrap_or(false);
        if ui.checkbox(&mut hours, t("Show hours too")).changed() {
            data["hours"] = json!(hours);
            changed = true;
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new(t("Dates")).strong());
        ui.label(egui::RichText::new(t("Date as YYYY-MM-DD; time (optional) as HH:MM")).weak());
        if !data.get("items").map(|v| v.is_array()).unwrap_or(false) {
            data["items"] = json!([]);
        }
        let mut remove: Option<usize> = None;
        let list_id = ui.make_persistent_id("countdown-dates");
        let mut moved = None;
        if let Some(arr) = data.get_mut("items").and_then(|v| v.as_array_mut()) {
            moved = crate::reorder::rows(ui, list_id, arr.len(), |ui, i| {
                let e = &mut arr[i];
                let mut title = e.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mut date = e.get("date").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mut time = e.get("time").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let valid = parse_entry(e).is_some();
                let mut edited = false;
                edited |= ui.add(egui::TextEdit::singleline(&mut title).hint_text(t("Title")).desired_width(150.0)).changed();
                let mut field = egui::TextEdit::singleline(&mut date).hint_text("2027-01-31").desired_width(90.0);
                if !valid {
                    field = field.text_color(Color32::from_rgb(235, 110, 90));
                }
                edited |= ui.add(field).changed();
                edited |= ui.add(egui::TextEdit::singleline(&mut time).hint_text("HH:MM").desired_width(52.0)).changed();
                if ui.small_button(t("Remove")).clicked() {
                    remove = Some(i);
                }
                if edited {
                    title.truncate(title.char_indices().nth(40).map(|x| x.0).unwrap_or(title.len()));
                    *e = json!({ "title": title, "date": date, "time": time });
                    changed = true;
                }
            });
        }
        changed |= crate::reorder::apply(data, "items", moved);
        if let Some(i) = remove {
            if let Some(arr) = data.get_mut("items").and_then(|v| v.as_array_mut()) {
                if i < arr.len() {
                    arr.remove(i);
                    changed = true;
                }
            }
        }
        let count = data.get("items").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        if count < MAX_ENTRIES && ui.button(t("Add a date")).clicked() {
            let tomorrow = chrono::Local::now().date_naive() + chrono::Duration::days(30);
            if let Some(arr) = data.get_mut("items").and_then(|v| v.as_array_mut()) {
                arr.push(json!({ "title": "", "date": tomorrow.format("%Y-%m-%d").to_string(), "time": "" }));
                changed = true;
            }
        }
        ui.separator();
        changed |= look_settings(ui, data, true);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn day_differences() {
        let today = d(2026, 12, 30);
        assert_eq!(day_diff(d(2026, 12, 30), today), 0);
        assert_eq!(day_diff(d(2026, 12, 31), today), 1);
        assert_eq!(day_diff(d(2027, 1, 11), today), 12); // across the new year
        assert_eq!(day_diff(d(2026, 12, 27), today), -3);
        assert_eq!(day_diff(d(2028, 3, 1), d(2028, 2, 28)), 2); // leap year
    }

    #[test]
    fn hours_left() {
        let now = d(2026, 12, 1).and_hms_opt(10, 0, 0).unwrap();
        let t1 = d(2026, 12, 3).and_hms_opt(15, 30, 0).unwrap();
        assert_eq!(days_hours_left(t1, now), Some((2, 5, 30)));
        assert_eq!(days_hours_left(now, now), None);
    }

    #[test]
    fn entries_are_validated() {
        let ok = json!({"title": " Trip ", "date": "2027-02-03", "time": "08:15"});
        let (title, at) = parse_entry(&ok).unwrap();
        assert_eq!(title, "Trip");
        assert_eq!(at, d(2027, 2, 3).and_hms_opt(8, 15, 0).unwrap());
        assert!(parse_entry(&json!({"title": "x", "date": "2027-13-01"})).is_none());
        assert!(parse_entry(&json!({"title": "x", "date": "2027-01-01", "time": "25:00"})).is_none());
        assert!(parse_entry(&json!({"title": "x", "date": "2027-01-01", "time": ""})).is_some());
    }
}
