//! The Clock widget: digital and analog faces, time zones, moon, and the time zone helpers.

use super::*;

pub(super) struct Clock;

/// Windows' own list of time zones and the conversion of a moment to a zone's local time
/// (daylight saving is handled by Windows; no time-zone crate).
#[cfg(windows)]
mod tz {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::{EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx, DYNAMIC_TIME_ZONE_INFORMATION};

    pub struct Zone {
        /// Windows' key name ("W. Europe Standard Time").
        pub key: String,
        /// The name shown to people ("(UTC+01:00) Amsterdam, Berlin, ...").
        pub display: String,
        info: DYNAMIC_TIME_ZONE_INFORMATION,
    }

    /// The display name of a zone from the registry, in the language of Windows when possible.
    fn display_name(key: &str) -> String {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::SHLoadIndirectString;
        use winreg::enums::HKEY_LOCAL_MACHINE;
        let path = format!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Time Zones\\{key}");
        let Ok(k) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path) else { return key.to_string() };
        if let Ok(mui) = k.get_value::<String, _>("MUI_Display") {
            let src: Vec<u16> = mui.encode_utf16().chain(Some(0)).collect();
            let mut buf = [0u16; 256];
            if unsafe { SHLoadIndirectString(PCWSTR(src.as_ptr()), &mut buf, None) }.is_ok() {
                let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let s = String::from_utf16_lossy(&buf[..n]);
                if !s.trim().is_empty() {
                    return s;
                }
            }
        }
        k.get_value::<String, _>("Display").unwrap_or_else(|_| key.to_string())
    }

    /// All zones, read once (the first time they are needed) and kept.
    pub fn list() -> &'static [Zone] {
        static LIST: std::sync::OnceLock<Vec<Zone>> = std::sync::OnceLock::new();
        LIST.get_or_init(|| {
            let mut out = Vec::new();
            for i in 0..1000u32 {
                let mut info = DYNAMIC_TIME_ZONE_INFORMATION {
                    Bias: 0,
                    StandardName: [0; 32],
                    StandardDate: SYSTEMTIME::default(),
                    StandardBias: 0,
                    DaylightName: [0; 32],
                    DaylightDate: SYSTEMTIME::default(),
                    DaylightBias: 0,
                    TimeZoneKeyName: [0; 128],
                    DynamicDaylightTimeDisabled: Default::default(),
                };
                // 0 = found one; anything else (259 = no more) ends the list.
                if unsafe { EnumDynamicTimeZoneInformation(i, &mut info) } != 0 {
                    break;
                }
                let n = info.TimeZoneKeyName.iter().position(|&c| c == 0).unwrap_or(info.TimeZoneKeyName.len());
                let key = String::from_utf16_lossy(&info.TimeZoneKeyName[..n]);
                if key.is_empty() {
                    continue;
                }
                let display = display_name(&key);
                out.push(Zone { key, display, info });
            }
            out.sort_by(|a, b| a.display.cmp(&b.display));
            out
        })
    }

    /// The local time in zone `key` at the moment `utc`; `None` if the zone is unknown.
    pub fn local_time(key: &str, utc: chrono::DateTime<chrono::Utc>) -> Option<chrono::NaiveDateTime> {
        use chrono::{Datelike, Timelike};
        let zone = list().iter().find(|z| z.key == key)?;
        let src = SYSTEMTIME {
            wYear: utc.year().try_into().ok()?,
            wMonth: utc.month() as u16,
            wDayOfWeek: 0,
            wDay: utc.day() as u16,
            wHour: utc.hour() as u16,
            wMinute: utc.minute() as u16,
            wSecond: utc.second() as u16,
            wMilliseconds: 0,
        };
        let mut dst = SYSTEMTIME::default();
        unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&zone.info), &src, &mut dst) }.ok()?;
        chrono::NaiveDate::from_ymd_opt(dst.wYear as i32, dst.wMonth as u32, dst.wDay as u32)?.and_hms_opt(dst.wHour as u32, dst.wMinute as u32, 0)
    }
}

#[cfg(not(windows))]
mod tz {
    pub struct Zone {
        pub key: String,
        pub display: String,
    }
    pub fn list() -> &'static [Zone] {
        &[]
    }
    pub fn local_time(_key: &str, _utc: chrono::DateTime<chrono::Utc>) -> Option<chrono::NaiveDateTime> {
        None
    }
}

/// The cities of a Windows zone name: "(UTC+09:00) Osaka, Sapporo, Tokyo" -> "Osaka, Sapporo,
/// Tokyo" (all of them: the first alone is often not the one the person picked it for; a long
/// list is cut with "…" when drawn, and a short label can be set instead).
fn zone_city(display: &str) -> String {
    display.split_once(") ").map(|x| x.1).unwrap_or(display).trim().to_string()
}

/// "+6 h", "-5:30" (a real minus sign), "0 h".
fn zone_diff(minutes: i64) -> String {
    if minutes == 0 {
        return "0 h".to_string();
    }
    let sign = if minutes < 0 { '\u{2212}' } else { '+' };
    let (h, m) = (minutes.abs() / 60, minutes.abs() % 60);
    if m == 0 {
        format!("{sign}{h} h")
    } else {
        format!("{sign}{h}:{m:02}")
    }
}

/// A small crescent (an open arc) for "it is night there".
fn paint_moon(p: &egui::Painter, c: Pos2, color: Color32) {
    let r = 4.5_f32;
    let pts: Vec<Pos2> = (0..=10)
        .map(|i| {
            let a = (60.0 + 240.0 * i as f32 / 10.0).to_radians();
            Pos2::new(c.x + r * a.cos() * 0.8 + 1.0, c.y - r * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(2.0_f32, color)));
}

const MAX_ZONES: usize = 8;

/// The other-time-zone rows of the clock, as many as fit in the height left.
fn paint_zones(ui: &mut Ui, zones: &[(String, String)], h24: bool, sc: f32, now: chrono::DateTime<chrono::Local>) {
    if zones.is_empty() {
        return;
    }
    ui.add_space(4.0);
    let row_h = 18.0 * sc;
    let fit = ((ui.available_height() / row_h).floor() as usize).min(zones.len());
    let utc = chrono::Utc::now();
    let local = now.naive_local();
    for (id, label) in zones.iter().take(fit) {
        let Some(there) = tz::local_time(id, utc) else { continue };
        // Both clocks compared minute by minute; rounded to a quarter hour.
        let diff = (there - local).num_minutes();
        let diff = ((diff as f64 / 15.0).round() as i64) * 15;
        let night = {
            use chrono::Timelike;
            there.hour() >= 20 || there.hour() < 7
        };
        let name = if label.trim().is_empty() {
            tz::list().iter().find(|z| &z.key == id).map(|z| zone_city(&z.display)).unwrap_or_else(|| id.clone())
        } else {
            label.trim().to_string()
        };
        let text = crate::regional::time_of_day(chrono::Timelike::hour(&there), chrono::Timelike::minute(&there), h24);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(300.0), row_h), Sense::hover());
        let p = ui.painter_at(rect);
        let col = if night { crate::ink::gray(150) } else { crate::ink::gray(225) };
        let font = egui::FontId::proportional(13.0 * sc);
        let diff_r = p.text(Pos2::new(rect.max.x - 2.0, rect.center().y), egui::Align2::RIGHT_CENTER, zone_diff(diff), egui::FontId::proportional(12.0 * sc), crate::ink::gray(170));
        let time_r = p.text(Pos2::new(rect.max.x - 10.0 - diff_r.width().max(42.0), rect.center().y), egui::Align2::RIGHT_CENTER, text, font.clone(), col);
        if night {
            paint_moon(&p, Pos2::new(time_r.min.x - 9.0, rect.center().y), crate::ink::gray(170));
        }
        // The name gets the room left of the time (cut with "…" if longer).
        let room = (time_r.min.x - if night { 22.0 } else { 10.0 } - rect.min.x - 2.0).max(20.0);
        let mut job = egui::text::LayoutJob::simple_singleline(name, font, crate::ink::gray(205));
        job.wrap.max_width = room;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let g = p.layout_job(job);
        p.galley(Pos2::new(rect.min.x + 2.0, rect.center().y - g.size().y / 2.0), g, crate::ink::gray(205));
    }
}

/// The hands' angles (clockwise from 12, in turns 0..1): (hour, minute, second). The minute hand
/// creeps with the seconds only when the second hand shows (otherwise nothing redraws between
/// minutes).
fn clock_angles(hour: u32, minute: u32, second: u32, with_seconds: bool) -> (f32, f32, f32) {
    let s = if with_seconds { second as f32 } else { 0.0 };
    let min = (minute as f32 + s / 60.0) / 60.0;
    let hr = ((hour % 12) as f32 + minute as f32 / 60.0) / 12.0;
    (hr, min, second as f32 / 60.0)
}

/// The digital time's size: as large as fits `room` (width, height), given what it measures at
/// size 44, within limits.
fn digital_size(at_44: (f32, f32), room: (f32, f32)) -> f32 {
    (44.0 * (room.0 / at_44.0.max(1.0)).min(room.1 / at_44.1.max(1.0))).clamp(20.0, 160.0)
}

/// A round clock face: ticks, hour and minute hands, a second hand when `seconds` is on.
fn paint_analog(ui: &mut Ui, d: f32, now: chrono::DateTime<chrono::Local>, seconds: bool, accent: Color32, sc: f32) {
    use chrono::Timelike;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(d, d), Sense::hover());
    let p = ui.painter_at(rect.expand(2.0));
    let c = rect.center();
    let r = d / 2.0 - 2.0;
    // The face sets the hands off: a touch darker behind white hands (a white wash left them
    // hard to see on a pale box), a touch darker than the box behind black ones too.
    let face = if crate::ink::is_dark() { crate::ink::white_alpha(14) } else { Color32::from_black_alpha(55) };
    p.circle_filled(c, r, face);
    p.circle_stroke(c, r, Stroke::new(1.5_f32, crate::ink::gray(190)));
    let at = |turn: f32, len: f32| {
        let a = turn * std::f32::consts::TAU;
        Pos2::new(c.x + r * len * a.sin(), c.y - r * len * a.cos())
    };
    for i in 0..12 {
        let major = i % 3 == 0;
        let t = i as f32 / 12.0;
        let w = if major { 2.2 * sc.min(1.3) } else { 1.2 };
        p.line_segment([at(t, if major { 0.82 } else { 0.89 }), at(t, 0.96)], Stroke::new(w, crate::ink::gray(if major { 235 } else { 175 })));
    }
    let (hr, min, sec) = clock_angles(now.hour(), now.minute(), now.second(), seconds);
    let k = (d / 120.0).clamp(0.6, 2.5);
    p.line_segment([at(hr, -0.08), at(hr, 0.5)], Stroke::new(3.6 * k, crate::ink::strong()));
    p.line_segment([at(min, -0.1), at(min, 0.8)], Stroke::new(2.4 * k, crate::ink::strong()));
    if seconds {
        p.line_segment([at(sec, -0.16), at(sec, 0.88)], Stroke::new(1.3 * k, accent));
    }
    p.circle_filled(c, 3.0 * k, if seconds { accent } else { crate::ink::strong() });
}

impl DeskWidget for Clock {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let now = chrono::Local::now();
        let h24 = data_bool(data, "h24", crate::regional::get().h24);
        let time = crate::regional::time_of_day(chrono::Timelike::hour(&now), chrono::Timelike::minute(&now), h24);
        let sc = text_scale(data);
        let changed = false;
        let analog = data.get("face").and_then(|v| v.as_str()) == Some("analog");
        let seconds = analog && data_bool(data, "seconds", false);
        let zones: Vec<(String, String)> = data
            .get("zones")
            .and_then(|z| z.as_array())
            .map(|a| a.iter().filter_map(|z| Some((z.get("id")?.as_str()?.to_string(), z.get("label").and_then(|l| l.as_str()).unwrap_or("").to_string()))).collect())
            .unwrap_or_default();
        ui
            .vertical_centered(|ui| {
                ui.add_space(4.0);
                if analog {
                    let date_h = 14.0 * sc * 1.4 + 4.0;
                    let row_h = 18.0 * sc;
                    let (aw, ah) = (ui.available_width(), ui.available_height());
                    // The face gets what the date line and (as many as fit of) the zones leave.
                    let rows = zones.len().min(((ah - date_h - 70.0) / row_h).floor().max(0.0) as usize);
                    let extra = if rows > 0 { rows as f32 * row_h + 4.0 } else { 0.0 };
                    let d = aw.min(ah - date_h - extra - 4.0).clamp(36.0, 420.0);
                    paint_analog(ui, d, now, seconds, widget_accent(data, Color32::from_rgb(235, 80, 80)), sc);
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(crate::i18n::long_date(now.date_naive())).size(14.0 * sc).color(crate::ink::gray(200)));
                } else {
                    // The time grows with the box; a text size chosen in the settings is kept.
                    let size = if data.get("text_scale").is_some() {
                        44.0 * sc
                    } else {
                        // (Measured with zeros, so the size doesn't change from minute to minute.)
                        let sample: String = time.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
                        let at_44 = ui.painter().layout_no_wrap(sample, egui::FontId::proportional(44.0), crate::ink::strong()).size();
                        // The date line and (as many as fit of) the zones keep their room.
                        let date_h = 14.0 * sc * 1.4 + 8.0;
                        let row_h = 18.0 * sc;
                        let rows = zones.len().min(((ui.available_height() - date_h - 50.0) / row_h).floor().max(0.0) as usize);
                        let extra = if rows > 0 { rows as f32 * row_h + 10.0 } else { 0.0 };
                        digital_size((at_44.x, at_44.y), (ui.available_width() - 12.0, ui.available_height() - date_h - extra))
                    };
                    crate::ink::halo_label(ui, time, size, crate::ink::strong());
                    ui.label(egui::RichText::new(crate::i18n::long_date(now.date_naive())).size(14.0 * sc).color(crate::ink::gray(200)));
                }
                paint_zones(ui, &zones, h24, sc, now);
            });
        // Wake up exactly when the minute (or, with a second hand, the second) changes.
        let wait_ms = if seconds { 1000 - now.timestamp_subsec_millis() as u64 } else { (60 - (now.timestamp() % 60) as u64) * 1000 };
        WidgetOutput { changed, repaint_after: Some(Duration::from_millis(wait_ms + 50)) }
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        let analog = data.get("face").and_then(|v| v.as_str()) == Some("analog");
        ui.label(egui::RichText::new(t("Other time zones")).strong());
        let mut remove: Option<usize> = None;
        let mut moved = None;
        if let Some(arr) = data.get("zones").and_then(|z| z.as_array()) {
            let list_id = ui.make_persistent_id("clock-zones");
            moved = crate::reorder::rows(ui, list_id, arr.len(), |ui, i| {
                let z = &arr[i];
                let id = z.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let label = z.get("label").and_then(|v| v.as_str()).unwrap_or("").trim();
                let shown = tz::list().iter().find(|x| x.key == id).map(|x| x.display.clone()).unwrap_or_else(|| id.to_string());
                if ui.small_button(t("Remove")).clicked() {
                    remove = Some(i);
                }
                ui.label(if label.is_empty() { shown } else { format!("{label}  ({shown})") });
            });
        }
        changed |= crate::reorder::apply(data, "zones", moved);
        if let Some(i) = remove {
            if let Some(arr) = data.get_mut("zones").and_then(|z| z.as_array_mut()) {
                if i < arr.len() {
                    arr.remove(i);
                    changed = true;
                }
            }
        }
        let count = data.get("zones").and_then(|z| z.as_array()).map(|a| a.len()).unwrap_or(0);
        if count < MAX_ZONES {
            let list = tz::list();
            let sid = ui.make_persistent_id("clock-add-zone");
            let mut sel: usize = ui.ctx().data(|d| d.get_temp(sid)).unwrap_or(usize::MAX);
            let mut label: String = ui.ctx().data(|d| d.get_temp(sid.with("label"))).unwrap_or_default();
            let shown = list.get(sel).map(|z| z.display.clone()).unwrap_or_else(|| t("Choose a time zone…").to_string());
            egui::ComboBox::from_id_salt("clock-zone-pick").selected_text(shown).width(300.0).height(320.0).show_ui(ui, |ui| {
                for (i, z) in list.iter().enumerate() {
                    ui.selectable_value(&mut sel, i, z.display.as_str());
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut label).hint_text(t("Short label (optional)")).desired_width(150.0));
                label.truncate(label.char_indices().nth(12).map(|x| x.0).unwrap_or(label.len()));
                if ui.add_enabled(sel < list.len(), egui::Button::new(t("Add"))).clicked() {
                    if let Some(z) = list.get(sel) {
                        let entry = json!({ "id": z.key, "label": label.trim() });
                        match data.get_mut("zones").and_then(|z| z.as_array_mut()) {
                            Some(a) => a.push(entry),
                            None => data["zones"] = json!([entry]),
                        }
                        changed = true;
                        sel = usize::MAX;
                        label.clear();
                    }
                }
            });
            ui.ctx().data_mut(|d| {
                d.insert_temp(sid, sel);
                d.insert_temp(sid.with("label"), label);
            });
        }
        let mut h24 = data_bool(data, "h24", crate::regional::get().h24);
        if ui.checkbox(&mut h24, t("24-hour clock")).changed() {
            data["h24"] = json!(h24);
            changed = true;
        }
        ui.separator();
        ui.label(egui::RichText::new(t("Look")).strong());
        ui.horizontal(|ui| {
            ui.label(t("Face"));
            for (v, label) in [(false, t("Digital")), (true, t("Analog"))] {
                if ui.selectable_label(analog == v, label).clicked() && analog != v {
                    if v {
                        data["face"] = json!("analog");
                    } else if let Some(o) = data.as_object_mut() {
                        o.remove("face");
                    }
                    changed = true;
                }
            }
        });
        if analog {
            let mut seconds = data_bool(data, "seconds", false);
            if ui.checkbox(&mut seconds, t("Second hand")).changed() {
                data["seconds"] = json!(seconds);
                changed = true;
            }
        }
        // (Only the analog face has a highlight colour: the second hand.)
        if data.get("face").and_then(|v| v.as_str()) == Some("analog") {
            changed |= accent_setting(ui, data);
        }
        changed |= text_size_setting(ui, data);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_fills_the_box_within_limits() {
        assert_eq!(digital_size((100.0, 50.0), (200.0, 300.0)), 88.0);
        assert_eq!(digital_size((100.0, 50.0), (300.0, 50.0)), 44.0);
        assert_eq!(digital_size((100.0, 50.0), (2000.0, 2000.0)), 160.0);
        assert_eq!(digital_size((100.0, 50.0), (10.0, -5.0)), 20.0);
    }
}
