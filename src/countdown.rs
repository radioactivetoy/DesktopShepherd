//! The countdown widget: up to five dates with a title each ("Holiday - 12 days"). Entries are
//! typed (YYYY-MM-DD, optional HH:MM) or picked from a small calendar in the widget settings, and
//! can repeat every year (birthdays). It only redraws at midnight (or each
//! minute when "Show hours too" is on), nothing in between.

use crate::i18n::{t, tf};
use crate::widgets::{look_settings, text_scale, widget_accent, DeskWidget, WidgetOutput};
use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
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

/// The day of a yearly date in `year` (29 February is 28 February where there is none).
fn anniversary(date: NaiveDate, year: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, date.month(), date.day()).or_else(|| NaiveDate::from_ymd_opt(year, 2, 28)).unwrap_or(date)
}

/// The day counted to: the date itself, or for a yearly one that has passed, its next return.
pub fn next_date(date: NaiveDate, yearly: bool, today: NaiveDate) -> NaiveDate {
    if !yearly || date >= today {
        return date;
    }
    let this_year = anniversary(date, today.year());
    if this_year >= today {
        this_year
    } else {
        anniversary(date, today.year() + 1)
    }
}

/// "Nearest first": as chosen; without a choice, on while no date has been added yet (new boxes),
/// off for dates already there, whose order was made by hand.
fn nearest_first(data: &Value) -> bool {
    data.get("nearest").and_then(|v| v.as_bool()).unwrap_or_else(|| data.get("items").and_then(|v| v.as_array()).map(|a| a.is_empty()).unwrap_or(true))
}

/// One line of the face: the title and the moment counted to (None: what was typed isn't a date;
/// the line stays and says so).
#[derive(Debug, PartialEq)]
struct Entry {
    title: String,
    when: Option<NaiveDateTime>,
}

/// The saved entries as shown: yearly ones moved to their next return and, with `nearest`, the
/// coming ones soonest first, then past ones (latest first), then wrong ones.
fn entries(data: &Value, today: NaiveDate) -> Vec<Entry> {
    let text = |e: &Value, key: &str| e.get(key).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mut out: Vec<Entry> = data
        .get("items")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|e| match parse_entry(e) {
                    Some((title, at)) => {
                        let yearly = e.get("yearly").and_then(|v| v.as_bool()).unwrap_or(false);
                        Some(Entry { title, when: Some(next_date(at.date(), yearly, today).and_time(at.time())) })
                    }
                    None => {
                        let (title, date) = (text(e, "title"), text(e, "date"));
                        let title = if title.is_empty() { date } else { title };
                        (!title.is_empty()).then_some(Entry { title, when: None })
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    if nearest_first(data) {
        out.sort_by_key(|e| match e.when {
            Some(at) if at.date() >= today => (0, day_diff(at.date(), today), at.time()),
            Some(at) => (1, -day_diff(at.date(), today), at.time()),
            None => (2, 0, NaiveTime::MIN),
        });
    }
    out
}

/// A small month to pick a date from: `shown` is the month on view. Returns the day clicked.
fn date_picker(ui: &mut Ui, shown: &mut NaiveDate, chosen: Option<NaiveDate>) -> Option<NaiveDate> {
    let mut picked = None;
    let months = |d: NaiveDate, by: i32| {
        let m = d.year() * 12 + d.month0() as i32 + by;
        NaiveDate::from_ymd_opt(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1).unwrap_or(d)
    };
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.horizontal(|ui| {
            // ("«" and "»" go a whole year: birthdays can be far back.)
            for (glyph, by) in [("«", -12), ("‹", -1)] {
                if ui.small_button(glyph).clicked() {
                    *shown = months(*shown, by);
                }
            }
            ui.label(egui::RichText::new(crate::i18n::month_year(*shown)).strong());
            for (glyph, by) in [("›", 1), ("»", 12)] {
                if ui.small_button(glyph).clicked() {
                    *shown = months(*shown, by);
                }
            }
        });
        let first_day = crate::regional::get().first_day;
        let first = months(*shown, 0);
        let lead = crate::regional::week_column(first, first_day) as i64;
        egui::Grid::new("countdown-picker").spacing(egui::vec2(2.0, 2.0)).min_col_width(26.0).show(ui, |ui| {
            for i in 0..7 {
                ui.label(egui::RichText::new(crate::i18n::weekday_short(first_day + i)).weak());
            }
            ui.end_row();
            for cell in 0..42i64 {
                let day = first + chrono::Duration::days(cell - lead);
                if day.month() != first.month() {
                    ui.label("");
                } else if ui.selectable_label(chosen == Some(day), day.day().to_string()).clicked() {
                    picked = Some(day);
                }
                if cell % 7 == 6 {
                    ui.end_row();
                }
            }
        });
    });
    picked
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
        let mut entries = entries(data, now.date_naive());
        entries.truncate(MAX_ENTRIES);
        let rect = ui.max_rect();
        if entries.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t("Right-click here and choose \"Widget settings…\" to add dates.")).size(13.0 * sc).color(crate::ink::gray(220)));
        } else {
            let naive_now = now.naive_local();
            let p = ui.painter_at(rect);
            let mut y = rect.min.y + 4.0;
            for (i, Entry { title, when }) in entries.iter().enumerate() {
                let text = match when {
                    Some(target) => left_text(*target, naive_now, with_hours),
                    None => t("Check the date").to_string(),
                };
                if i == 0 && when.is_some() {
                    // The first one is big, as large as the box allows.
                    let big = ((rect.height() * 0.3).min(rect.width() * 0.16)).clamp(20.0, 52.0) * sc;
                    p.text(Pos2::new(rect.center().x, y + 8.0 * sc), egui::Align2::CENTER_CENTER, title, egui::FontId::proportional(14.0 * sc), crate::ink::gray(215));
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
        let mut nearest = nearest_first(data);
        if ui.checkbox(&mut nearest, t("Nearest first")).changed() {
            data["nearest"] = json!(nearest);
            changed = true;
        }
        let mut remove: Option<usize> = None;
        // The row whose calendar is open, and the month it shows.
        let pid = ui.make_persistent_id("countdown-picker");
        let mut picker: Option<(usize, NaiveDate)> = ui.ctx().data(|d| d.get_temp(pid));
        let list_id = ui.make_persistent_id("countdown-dates");
        let mut moved = None;
        if let Some(arr) = data.get_mut("items").and_then(|v| v.as_array_mut()) {
            moved = crate::reorder::rows(ui, list_id, arr.len(), |ui, i| {
                let e = &mut arr[i];
                let mut title = e.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mut date = e.get("date").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mut time = e.get("time").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mut yearly = e.get("yearly").and_then(|v| v.as_bool()).unwrap_or(false);
                let valid = parse_entry(e).is_some();
                let mut edited = false;
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        edited |= ui.add(egui::TextEdit::singleline(&mut title).hint_text(t("Title")).desired_width(150.0)).changed();
                        let mut field = egui::TextEdit::singleline(&mut date).hint_text("2027-01-31").desired_width(90.0);
                        if !valid {
                            field = field.text_color(Color32::from_rgb(235, 110, 90));
                        }
                        edited |= ui.add(field).changed();
                        edited |= ui.add(egui::TextEdit::singleline(&mut time).hint_text("HH:MM").desired_width(52.0)).changed();
                    });
                    let chosen = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok();
                    let open = picker.is_some_and(|p| p.0 == i);
                    ui.horizontal_wrapped(|ui| {
                        if ui.selectable_label(open, t("Pick a date…")).clicked() {
                            picker = (!open).then(|| (i, chosen.unwrap_or_else(|| chrono::Local::now().date_naive())));
                        }
                        edited |= ui.checkbox(&mut yearly, t("Repeat every year")).changed();
                        if ui.small_button(t("Remove")).clicked() {
                            remove = Some(i);
                        }
                    });
                    if !valid {
                        ui.colored_label(Color32::from_rgb(235, 110, 90), t("Not a date: use YYYY-MM-DD (time as HH:MM)"));
                    }
                    if let Some((_, shown)) = picker.as_mut().filter(|p| p.0 == i) {
                        if let Some(day) = date_picker(ui, shown, chosen) {
                            date = day.format("%Y-%m-%d").to_string();
                            edited = true;
                            picker = None;
                        }
                    }
                });
                if edited {
                    title.truncate(title.char_indices().nth(40).map(|x| x.0).unwrap_or(title.len()));
                    if !e.is_object() {
                        *e = json!({});
                    }
                    e["title"] = json!(title);
                    e["date"] = json!(date);
                    e["time"] = json!(time);
                    // (Only stored when on, so old entries keep their shape.)
                    if yearly {
                        e["yearly"] = json!(true);
                    } else if let Some(o) = e.as_object_mut() {
                        o.remove("yearly");
                    }
                    changed = true;
                }
            });
        }
        // Dragging a row makes an order by hand, which then stays.
        if moved.is_some_and(|(from, to)| from != to) {
            data["nearest"] = json!(false);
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
        // (The open calendar belongs to a row number: rows that move or go close it.)
        if remove.is_some() || moved.is_some() {
            picker = None;
        }
        ui.ctx().data_mut(|d| match picker {
            Some(p) => d.insert_temp(pid, p),
            None => d.remove::<(usize, NaiveDate)>(pid),
        });
        let count = data.get("items").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        if count < MAX_ENTRIES && ui.button(t("Add a date")).clicked() {
            let tomorrow = chrono::Local::now().date_naive() + chrono::Duration::days(30);
            // (Keeps what the switch shows: the first date added would otherwise turn it off.)
            data["nearest"] = json!(nearest_first(data));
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
    fn yearly_dates_come_back() {
        let today = d(2027, 3, 1);
        assert_eq!(next_date(d(1990, 5, 3), true, today), d(2027, 5, 3));
        assert_eq!(next_date(d(1990, 1, 3), true, today), d(2028, 1, 3));
        assert_eq!(next_date(d(1990, 3, 1), true, today), today);
        assert_eq!(next_date(d(2030, 5, 3), true, today), d(2030, 5, 3));
        assert_eq!(next_date(d(1990, 1, 3), false, today), d(1990, 1, 3));
        // 29 February counts to 28 February in other years.
        assert_eq!(next_date(d(2024, 2, 29), true, d(2027, 1, 1)), d(2027, 2, 28));
        assert_eq!(next_date(d(2024, 2, 29), true, d(2027, 3, 1)), d(2028, 2, 29));
    }

    #[test]
    fn nearest_first_and_hand_made_order() {
        let today = d(2027, 3, 1);
        let items = json!([{"title": "past", "date": "2027-01-01"}, {"title": "bad", "date": "soon"}, {"title": "later", "date": "2027-06-01"}, {"title": "soon", "date": "2027-03-02"}]);
        let titles = |data: &Value| entries(data, today).into_iter().map(|e| e.title).collect::<Vec<_>>();
        // Dates saved before the switch existed keep their order.
        assert_eq!(titles(&json!({"items": items})), ["past", "bad", "later", "soon"]);
        assert_eq!(titles(&json!({"items": items, "nearest": true})), ["soon", "later", "past", "bad"]);
        assert!(nearest_first(&json!({})) && nearest_first(&json!({"items": []})));
        assert!(!nearest_first(&json!({"items": items})));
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
