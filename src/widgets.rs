//! Desktop widgets: a box can show a widget instead of icons.
//!
//! Adding a new widget later = write one struct implementing `DeskWidget` and add one line to
//! `REGISTRY`. Each widget keeps its own saved state in a free-form JSON value, so the layout
//! file never needs a format change, and a widget only repaints when it asks to (`repaint_after`),
//! so idle widgets cost nothing.

use crate::i18n::{t, tf};
use egui::{self, Color32, Pos2, Sense, Stroke, Ui};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Default)]
pub struct WidgetOutput {
    /// The widget's saved data changed: save the layout.
    pub changed: bool,
    /// Ask to be drawn again after this long (a clock); `None` = only on input.
    pub repaint_after: Option<Duration>,
}

pub trait DeskWidget {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput;
    /// Whether the widget has options for the settings window (Personalize > Widget settings).
    fn has_settings(&self) -> bool {
        false
    }
    /// The widget's options, drawn in the settings window. Returns true if `data` changed.
    fn settings(&self, _ui: &mut Ui, _data: &mut Value) -> bool {
        false
    }
}

pub struct WidgetKind {
    pub id: &'static str,
    pub label: &'static str,
    /// A Segoe Fluent Icons glyph shown in menus.
    pub icon: char,
    pub default_size: [f32; 2],
    pub make: fn() -> Box<dyn DeskWidget>,
}

pub const REGISTRY: &[WidgetKind] = &[
    WidgetKind { id: "clock", label: "Clock", icon: '\u{E823}', default_size: [260.0, 130.0], make: || Box::new(Clock) },
    WidgetKind { id: "note", label: "Sticky note", icon: '\u{E70B}', default_size: [280.0, 220.0], make: || Box::new(Note) },
    WidgetKind { id: "sketch", label: "Drawing pad", icon: '\u{E70F}', default_size: [360.0, 280.0], make: || Box::new(Sketch) },
    WidgetKind { id: "sysmon", label: "System monitor", icon: '\u{E9D9}', default_size: [310.0, 270.0], make: || Box::new(SysMon) },
    // (Saved as "laptop": it began as "Laptop status".)
    WidgetKind { id: "laptop", label: "Computer", icon: '\u{E7F8}', default_size: [300.0, 210.0], make: || Box::new(Laptop) },
    WidgetKind { id: "media", label: "Now playing", icon: '\u{E8D6}', default_size: [360.0, 140.0], make: || Box::new(Media) },
    WidgetKind { id: "weather", label: "Weather", icon: '\u{E706}', default_size: [340.0, 330.0], make: || Box::new(crate::weather::Weather) },
    WidgetKind { id: "timer", label: "Timer", icon: '\u{E916}', default_size: [260.0, 190.0], make: || Box::new(crate::timer::Timer) },
    WidgetKind { id: "calendar", label: "Calendar", icon: '\u{E787}', default_size: [290.0, 270.0], make: || Box::new(Calendar) },
    WidgetKind { id: "todo", label: "To-do list", icon: '\u{E73A}', default_size: [290.0, 280.0], make: || Box::new(Todo) },
    WidgetKind { id: "agenda", label: "Agenda (online calendars)", icon: '\u{E8BF}', default_size: [320.0, 300.0], make: || Box::new(Agenda) },
    WidgetKind { id: "picture", label: "Picture frame", icon: '\u{EB9F}', default_size: [320.0, 240.0], make: || Box::new(Picture) },
    // Drawn by the box itself (it needs the icon cache): see `recent_widget` in app.rs.
    WidgetKind { id: "recent", label: "Recent files", icon: '\u{E81C}', default_size: [300.0, 300.0], make: || Box::new(crate::recent::Recent) },
    WidgetKind { id: "countdown", label: "Countdown", icon: '\u{E7C1}', default_size: [260.0, 200.0], make: || Box::new(crate::countdown::Countdown) },
    WidgetKind { id: "quotes", label: "Stocks & currency", icon: '\u{E9D2}', default_size: [300.0, 240.0], make: || Box::new(crate::quotes::Quotes) },
    // Drawn by the box itself (it needs the desktop's icons): see `search_widget` in app.rs.
    WidgetKind { id: "search", label: "Search box", icon: '\u{E721}', default_size: [380.0, 280.0], make: || Box::new(Nothing) },
];


pub fn find(id: &str) -> Option<&'static WidgetKind> {
    REGISTRY.iter().find(|k| k.id == id)
}

// ---- Clock --------------------------------------------------------------------------------

struct Clock;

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
        let text = if h24 { there.format("%H:%M").to_string() } else { there.format("%I:%M %p").to_string() };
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

/// A round clock face: ticks, hour and minute hands, a second hand when `seconds` is on.
fn paint_analog(ui: &mut Ui, d: f32, now: chrono::DateTime<chrono::Local>, seconds: bool, accent: Color32, sc: f32) {
    use chrono::Timelike;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(d, d), Sense::hover());
    let p = ui.painter_at(rect.expand(2.0));
    let c = rect.center();
    let r = d / 2.0 - 2.0;
    p.circle_filled(c, r, crate::ink::white_alpha(14));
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
        let h24 = data.get("h24").and_then(|v| v.as_bool()).unwrap_or(true);
        let time = if h24 { now.format("%H:%M").to_string() } else { now.format("%I:%M %p").to_string() };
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
                    crate::ink::halo_label(ui, time, 44.0 * sc, crate::ink::strong());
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
        changed |= look_settings(ui, data, analog);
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
        let mut h24 = data_bool(data, "h24", true);
        if ui.checkbox(&mut h24, t("24-hour clock")).changed() {
            data["h24"] = json!(h24);
            changed = true;
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new(t("Other time zones")).strong());
        let mut remove: Option<usize> = None;
        if let Some(arr) = data.get("zones").and_then(|z| z.as_array()) {
            for (i, z) in arr.iter().enumerate() {
                let id = z.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let label = z.get("label").and_then(|v| v.as_str()).unwrap_or("").trim();
                let shown = tz::list().iter().find(|x| x.key == id).map(|x| x.display.clone()).unwrap_or_else(|| id.to_string());
                ui.horizontal(|ui| {
                    if ui.small_button(t("Remove")).clicked() {
                        remove = Some(i);
                    }
                    ui.label(if label.is_empty() { shown } else { format!("{label}  ({shown})") });
                });
            }
        }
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
        changed
    }
}

fn data_bool(data: &Value, key: &str, default: bool) -> bool {
    data.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

// ---- Shared look options (accent colour, text size) ----------------------------------------------

/// "#RRGGBB" to a colour.
fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// The widget's accent colour (`data["accent"]`, "#RRGGBB"), or `default` when none is chosen.
/// The widget's accent: the one picked for it, else the box's wallpaper shade (when the box takes
/// its colours from the wallpaper), else `default`.
pub fn widget_accent(data: &Value, default: Color32) -> Color32 {
    data.get("accent").and_then(|v| v.as_str()).and_then(parse_hex).unwrap_or_else(|| crate::ink::accent_or(default))
}

/// Whether the person picked an accent colour for this widget.
pub fn has_accent(data: &Value) -> bool {
    data.get("accent").and_then(|v| v.as_str()).and_then(parse_hex).is_some()
}

/// The widget's text scale (`data["text_scale"]`: 0.85, 1.0, 1.15 or 1.3; missing = 1.0).
pub fn text_scale(data: &Value) -> f32 {
    data.get("text_scale").and_then(|v| v.as_f64()).map(|v| (v as f32).clamp(0.5, 2.0)).unwrap_or(1.0)
}

/// Text on an accent-coloured fill: `normal` unless the accent is light, then dark.
fn on_accent(accent: Color32, normal: Color32) -> Color32 {
    let lum = 0.2126 * accent.r() as f32 + 0.7152 * accent.g() as f32 + 0.0722 * accent.b() as f32;
    if lum > 150.0 {
        Color32::from_gray(20)
    } else {
        normal
    }
}

const ACCENT_SWATCHES: [[u8; 3]; 10] = [
    [70, 140, 230],  // blue
    [40, 190, 190],  // teal
    [90, 200, 110],  // green
    [170, 215, 70],  // lime
    [255, 205, 60],  // yellow
    [255, 150, 60],  // orange
    [235, 80, 80],   // red
    [240, 110, 170], // pink
    [160, 110, 235], // purple
    [245, 245, 245], // white
];

/// "Accent colour": Default, ten swatches and a colour picker. Returns true if `data` changed.
pub fn accent_setting(ui: &mut Ui, data: &mut Value) -> bool {
    let mut changed = false;
    let current = data.get("accent").and_then(|v| v.as_str()).and_then(parse_hex);
    ui.horizontal_wrapped(|ui| {
        ui.label(t("Accent colour"));
        if ui.selectable_label(current.is_none(), t("Default")).clicked() && current.is_some() {
            if let Some(o) = data.as_object_mut() {
                o.remove("accent");
            }
            changed = true;
        }
        for [r, g, b] in ACCENT_SWATCHES {
            let c = Color32::from_rgb(r, g, b);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
            ui.painter().circle_filled(rect.center(), 7.5, c);
            if current == Some(c) {
                ui.painter().circle_stroke(rect.center(), 9.0, Stroke::new(1.5_f32, ui.visuals().text_color()));
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                data["accent"] = json!(format!("#{r:02X}{g:02X}{b:02X}"));
                changed = true;
            }
        }
        let mut rgb = current.map(|c| [c.r(), c.g(), c.b()]).unwrap_or([70, 140, 230]);
        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
            data["accent"] = json!(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]));
            changed = true;
        }
    });
    changed
}

/// "Text size": Small / Normal / Large / Extra large. Returns true if `data` changed.
pub fn text_size_setting(ui: &mut Ui, data: &mut Value) -> bool {
    let mut changed = false;
    let cur = text_scale(data);
    ui.horizontal_wrapped(|ui| {
        ui.label(t("Text size"));
        for (v, label) in [(0.85_f32, t("Small")), (1.0, t("Normal")), (1.15, t("Large")), (1.3, t("Extra large"))] {
            if ui.selectable_label((cur - v).abs() < 0.01, label).clicked() && (cur - v).abs() >= 0.01 {
                if (v - 1.0).abs() < 0.01 {
                    if let Some(o) = data.as_object_mut() {
                        o.remove("text_scale");
                    }
                } else {
                    data["text_scale"] = json!(v);
                }
                changed = true;
            }
        }
    });
    changed
}

/// The "Look" block at the top of a widget's settings: accent colour (when the widget has
/// highlight colours) and text size.
pub fn look_settings(ui: &mut Ui, data: &mut Value, with_accent: bool) -> bool {
    let mut changed = false;
    ui.label(egui::RichText::new(t("Look")).strong());
    if with_accent {
        changed |= accent_setting(ui, data);
    }
    changed |= text_size_setting(ui, data);
    ui.separator();
    changed
}

// ---- Sticky note --------------------------------------------------------------------------

struct Note;

impl DeskWidget for Note {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut text = data.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let sc = text_scale(data);
        let r = ui.add_sized(
            ui.available_size(),
            egui::TextEdit::multiline(&mut text)
                .hint_text(t("Type a note…"))
                .frame(false)
                .font(egui::FontId::proportional(egui::TextStyle::Body.resolve(ui.style()).size * sc))
                .text_color(crate::ink::gray(235)),
        );
        let mut out = WidgetOutput::default();
        if r.changed() {
            data["text"] = json!(text);
            out.changed = true;
        }
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        look_settings(ui, data, false)
    }
}

// ---- Drawing pad --------------------------------------------------------------------------

struct Sketch;

/// Cached parsed strokes: ((stroke count, total points), [(pen colour, points as 0..1 fractions)]).
type SketchCache = ((usize, usize), std::sync::Arc<Vec<(usize, Vec<[f32; 2]>)>>);

impl DeskWidget for Sketch {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        if !data.get("strokes").map(|s| s.is_array()).unwrap_or(false) {
            data["strokes"] = json!([]);
        }
        let colors = [
            crate::ink::strong(),
            Color32::from_rgb(255, 99, 99),
            Color32::from_rgb(255, 210, 80),
            Color32::from_rgb(110, 220, 120),
            Color32::from_rgb(90, 170, 255),
        ];
        let sel = data.get("pen").and_then(|v| v.as_u64()).unwrap_or(0) as usize % colors.len();
        ui.horizontal(|ui| {
            for (i, c) in colors.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
                ui.painter().circle_filled(rect.center(), if i == sel { 7.5 } else { 5.5 }, *c);
                if r.clicked() {
                    data["pen"] = json!(i);
                    out.changed = true;
                }
            }
            if ui.small_button(t("Clear")).clicked() {
                data["strokes"] = json!([]);
                out.changed = true;
            }
        });
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::drag());
        let painter = ui.painter_at(rect);
        if resp.drag_started() {
            if let Some(arr) = data["strokes"].as_array_mut() {
                arr.push(json!({ "c": sel, "p": [] }));
                // At most 300 strokes: the oldest go first.
                if arr.len() > 300 {
                    let extra = arr.len() - 300;
                    arr.drain(..extra);
                }
            }
        }
        if resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                let ny = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                if let Some(last) = data["strokes"].as_array_mut().and_then(|a| a.last_mut()) {
                    if let Some(pts) = last["p"].as_array_mut() {
                        // Keep the saved drawing small: skip points closer than ~2 px to the last
                        // one, and at most 2000 points per stroke.
                        let (px, py) = ((nx * 1000.0).round() / 1000.0, (ny * 1000.0).round() / 1000.0);
                        let near = pts.last().and_then(|l| l.as_array()).map(|l| {
                            let (lx, ly) = (l.first().and_then(|v| v.as_f64()).unwrap_or(-1.0) as f32, l.get(1).and_then(|v| v.as_f64()).unwrap_or(-1.0) as f32);
                            ((px - lx) * rect.width()).abs() < 2.0 && ((py - ly) * rect.height()).abs() < 2.0
                        });
                        if !near.unwrap_or(false) && pts.len() < 2000 {
                            pts.push(json!([px, py]));
                        }
                    }
                }
            }
        }
        if resp.drag_stopped() {
            out.changed = true;
        }
        if let Some(strokes) = data["strokes"].as_array() {
            // The parsed points are cached (per box) and rebuilt only when the strokes change.
            let total: usize = strokes.iter().map(|s| s["p"].as_array().map(|a| a.len()).unwrap_or(0)).sum();
            let key = (strokes.len(), total);
            let cache_id = ui.make_persistent_id("sketch-points");
            let cached: Option<SketchCache> = ui.ctx().data(|d| d.get_temp(cache_id));
            let parsed = match cached.filter(|c| c.0 == key) {
                Some(c) => c.1,
                None => {
                    let v: Vec<(usize, Vec<[f32; 2]>)> = strokes
                        .iter()
                        .map(|s| {
                            let pts = s["p"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|p| {
                                            let a = p.as_array()?;
                                            Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32])
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            (s["c"].as_u64().unwrap_or(0) as usize, pts)
                        })
                        .collect();
                    let v = std::sync::Arc::new(v);
                    ui.ctx().data_mut(|d| d.insert_temp(cache_id, (key, v.clone())));
                    v
                }
            };
            for (ci, raw) in parsed.iter() {
                let c = colors[*ci % colors.len()];
                let pts: Vec<Pos2> = raw.iter().map(|p| Pos2::new(rect.min.x + p[0] * rect.width(), rect.min.y + p[1] * rect.height())).collect();
                if pts.len() == 1 {
                    painter.circle_filled(pts[0], 1.5, c);
                } else if pts.len() > 1 {
                    painter.add(egui::Shape::line(pts, Stroke::new(2.5_f32, c)));
                }
            }
        }
        out
    }
}

// ---- (search box placeholder) -------------------------------------------------------------

struct Nothing;

impl DeskWidget for Nothing {
    fn ui(&self, _ui: &mut Ui, _data: &mut Value) -> WidgetOutput {
        WidgetOutput::default()
    }
}

// ---- System monitor -----------------------------------------------------------------------

/// The last readings, shared by every monitor widget. Read at most every 2 s, and only while a
/// monitor is on screen (a hidden widget isn't drawn, so it reads nothing).
struct Readings {
    at: std::time::Instant,
    idle: u64,
    total: u64,
    cpu: f32,
    history: std::collections::VecDeque<f32>,
    mem_load: f32,
    mem_used_gb: f32,
    mem_total_gb: f32,
    disks: std::sync::Arc<Vec<(String, f32, f32)>>, // drive, used fraction, free GB
    /// Network counters of the last reading: per interface (id, bytes in, bytes out), and when.
    net_prev: Vec<(u64, u64, u64)>,
    net_at: Option<std::time::Instant>,
    /// Bytes per second, received and sent, and the last 60 of them.
    net_down: f64,
    net_up: f64,
    net_hist: std::collections::VecDeque<(f32, f32)>,
}

/// Total bytes received and sent per network interface that is really connected: up, not
/// loopback (type 24), not a tunnel (131), and a hardware adapter that is not an endpoint
/// (so virtual switches, VPN tunnels and WSL do not count the same traffic twice).
#[cfg(windows)]
fn net_octets() -> Option<Vec<(u64, u64, u64)>> {
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) }.0 != 0 || table.is_null() {
        return None;
    }
    let mut out = Vec::new();
    unsafe {
        let n = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), n);
        for row in rows {
            // Flag bits: 0 hardware interface, 7 end-point interface.
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            if row.OperStatus == IfOperStatusUp && row.Type != 24 && row.Type != 131 && flags & 1 != 0 && flags & 0x80 == 0 {
                out.push((row.InterfaceLuid.Value, row.InOctets, row.OutOctets));
            }
        }
        FreeMibTable(table as *const core::ffi::c_void);
    }
    Some(out)
}
#[cfg(not(windows))]
fn net_octets() -> Option<Vec<(u64, u64, u64)>> {
    None
}

static READINGS: std::sync::Mutex<Option<Readings>> = std::sync::Mutex::new(None);
/// Reads drive space once a minute on one long-lived thread while a system monitor shows.
static DISKS_POLL: Poller = Poller::new();

const SAMPLE_EVERY: Duration = Duration::from_secs(2);

#[cfg(windows)]
fn cpu_times() -> Option<(u64, u64)> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetSystemTimes;
    let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).ok()? };
    let f = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    // Kernel time includes idle time.
    Some((f(i), f(k) + f(u)))
}
#[cfg(not(windows))]
fn cpu_times() -> Option<(u64, u64)> {
    None
}

#[cfg(windows)]
fn memory() -> Option<(f32, f32, f32)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
    let gb = 1024.0 * 1024.0 * 1024.0;
    Some((m.dwMemoryLoad as f32 / 100.0, (m.ullTotalPhys - m.ullAvailPhys) as f32 / gb, m.ullTotalPhys as f32 / gb))
}
#[cfg(not(windows))]
fn memory() -> Option<(f32, f32, f32)> {
    None
}

/// Every fixed (local) drive: name, used fraction, free GB.
#[cfg(windows)]
fn disks() -> Vec<(String, f32, f32)> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain(Some(0)).collect();
        // 3 = DRIVE_FIXED: no network, CD or card readers (they can be slow to answer).
        if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } != 3 {
            continue;
        }
        let (mut free, mut total) = (0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut total), None) }.is_ok() && total > 0 {
            out.push((format!("{letter}:"), 1.0 - free as f32 / total as f32, free as f32 / (1024.0 * 1024.0 * 1024.0)));
        }
    }
    out
}
#[cfg(not(windows))]
fn disks() -> Vec<(String, f32, f32)> {
    Vec::new()
}

type Snapshot = (f32, Vec<f32>, f32, f32, f32, std::sync::Arc<Vec<(String, f32, f32)>>);

/// Takes new readings if the last ones are 2 s old (disks every 60 s), and returns a copy.
fn read_now(want_net: bool) -> Snapshot {
    let Ok(mut g) = READINGS.lock() else { return (0.0, Vec::new(), 0.0, 0.0, 0.0, Default::default()) };
    let now = std::time::Instant::now();
    let r = g.get_or_insert_with(|| {
        let (idle, total) = cpu_times().unwrap_or((0, 0));
        Readings {
            at: now.checked_sub(SAMPLE_EVERY).unwrap_or(now),
            idle,
            total,
            cpu: 0.0,
            history: Default::default(),
            mem_load: 0.0,
            mem_used_gb: 0.0,
            mem_total_gb: 0.0,
            disks: Default::default(),
            net_prev: Vec::new(),
            net_at: None,
            net_down: 0.0,
            net_up: 0.0,
            net_hist: Default::default(),
        }
    });
    if now.duration_since(r.at) >= SAMPLE_EVERY - Duration::from_millis(150) {
        if let Some((idle, total)) = cpu_times() {
            let (di, dt) = (idle.saturating_sub(r.idle), total.saturating_sub(r.total));
            if dt > 0 {
                r.cpu = (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0);
                if r.history.len() >= 60 {
                    r.history.pop_front();
                }
                r.history.push_back(r.cpu);
            }
            r.idle = idle;
            r.total = total;
        }
        if let Some((load, used, total)) = memory() {
            r.mem_load = load;
            r.mem_used_gb = used;
            r.mem_total_gb = total;
        }
        if want_net {
            if let Some(cur) = net_octets() {
                let secs = r.net_at.map(|t| now.duration_since(t).as_secs_f64()).unwrap_or(0.0);
                // After a long pause (the option was off) there is no speed to compute yet.
                if secs > 0.2 && secs < 10.0 {
                    // Only interfaces that were in the last reading too: a new adapter's total
                    // since boot must not show up as one huge burst.
                    let (mut down, mut up) = (0u64, 0u64);
                    for (id, i, o) in &cur {
                        if let Some((_, pi, po)) = r.net_prev.iter().find(|p| p.0 == *id) {
                            down += i.saturating_sub(*pi);
                            up += o.saturating_sub(*po);
                        }
                    }
                    r.net_down = down as f64 / secs;
                    r.net_up = up as f64 / secs;
                    if r.net_hist.len() >= 60 {
                        r.net_hist.pop_front();
                    }
                    r.net_hist.push_back((r.net_down as f32, r.net_up as f32));
                }
                r.net_prev = cur;
                r.net_at = Some(now);
            }
        } else {
            r.net_prev.clear();
            r.net_at = None;
        }
        r.at = now;
    }
    // A sleeping or stuck drive can take seconds to answer: drive space is read once a minute on
    // the long-lived helper, never here on the thread that draws every box.
    DISKS_POLL.ask("drive-space", Duration::from_secs(60), || {
        let found = disks();
        if let Ok(mut g) = READINGS.lock() {
            if let Some(r) = g.as_mut() {
                r.disks = std::sync::Arc::new(found);
            }
        }
    });
    (r.cpu, r.history.iter().copied().collect(), r.mem_load, r.mem_used_gb, r.mem_total_gb, r.disks.clone())
}

fn level_color(f: f32) -> Color32 {
    crate::ink::adapt(level_color_raw(f))
}

/// Like `level_color`, but the calm colour (below 70 %) is `base` (the widget's accent when one is chosen).
fn level_color_base(f: f32, base: Option<Color32>) -> Color32 {
    match base {
        Some(b) if f < 0.7 => b,
        _ => level_color(f),
    }
}

fn level_color_raw(f: f32) -> Color32 {
    if f >= 0.9 {
        Color32::from_rgb(255, 110, 100)
    } else if f >= 0.7 {
        Color32::from_rgb(255, 200, 90)
    } else {
        Color32::from_rgb(110, 190, 255)
    }
}

/// One line: label, a bar, and the text on the right.
fn meter(ui: &mut Ui, label: &str, frac: f32, text: &str, sc: f32, base: Option<Color32>) {
    ui.horizontal(|ui| {
        ui.add_sized([40.0 * sc, 18.0 * sc], egui::Label::new(egui::RichText::new(label).size(13.0 * sc).color(crate::ink::gray(210))));
        let w = (ui.available_width() - 100.0 * sc).max(30.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 8.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 4.0, crate::ink::white_alpha(28));
        let mut fill = r;
        fill.set_width(r.width() * frac.clamp(0.0, 1.0));
        p.rect_filled(fill, 4.0, level_color_base(frac, base));
        ui.label(egui::RichText::new(text).size(12.5 * sc).color(crate::ink::gray(225)));
    });
}

struct SysMon;

impl DeskWidget for SysMon {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = text_scale(data);
        let base = has_accent(data).then(|| widget_accent(data, Color32::WHITE));
        let show_net = data_bool(data, "net", true);
        let bits = data_bool(data, "bits", false);
        let (cpu, hist, load, used, total, disks) = read_now(show_net);
        ui.add_space(2.0);
        meter(ui, "CPU", cpu, &format!("{:.0} %", cpu * 100.0), sc, base);
        // The last two minutes of CPU use.
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 3.0, Color32::from_black_alpha(45));
        if hist.len() > 1 {
            let step = r.width() / 59.0;
            let x0 = r.max.x - step * (hist.len() - 1) as f32;
            let pts: Vec<Pos2> = hist.iter().enumerate().map(|(i, v)| Pos2::new(x0 + i as f32 * step, r.max.y - 2.0 - v * (r.height() - 4.0))).collect();
            p.add(egui::Shape::line(pts, Stroke::new(1.5_f32, base.unwrap_or_else(|| Color32::from_rgb(110, 190, 255)))));
        }
        ui.add_space(4.0);
        meter(ui, "RAM", load, &format!("{used:.1}/{total:.0} GB"), sc, base);
        if show_net {
            net_rows(ui, bits, sc, base);
            if data_bool(data, "ip", true) {
                netinfo_rows(ui, sc, data_bool(data, "public_ip", false), data_bool(data, "wifi_name", false));
            }
        }
        // Many drives: the list scrolls.
        egui::ScrollArea::vertical().id_salt("disks").auto_shrink([false, true]).show(ui, |ui| {
            for (name, frac, free) in disks.iter() {
                meter(ui, name, *frac, &tf("{} GB free", &[&format!("{free:.0}")]), sc, base);
            }
        });
        WidgetOutput { changed: false, repaint_after: Some(SAMPLE_EVERY) }
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        changed |= look_settings(ui, data, true);
        let mut net = data_bool(data, "net", true);
        if ui.checkbox(&mut net, t("Show network speed")).changed() {
            data["net"] = json!(net);
            changed = true;
        }
        let mut bits = data_bool(data, "bits", false);
        if ui.add_enabled(net, egui::Checkbox::new(&mut bits, t("Bits per second (Mb/s)"))).changed() {
            data["bits"] = json!(bits);
            changed = true;
        }
        let mut ip = data_bool(data, "ip", true);
        if ui.add_enabled(net, egui::Checkbox::new(&mut ip, t("Show the connection and the PC's address"))).changed() {
            data["ip"] = json!(ip);
            changed = true;
        }
        let mut wifi = data_bool(data, "wifi_name", false);
        if ui.add_enabled(net && ip, egui::Checkbox::new(&mut wifi, t("Show the Wi-Fi network's name"))).changed() {
            data["wifi_name"] = json!(wifi);
            changed = true;
        }
        ui.label(egui::RichText::new(t("Windows only gives the Wi-Fi name to apps with the Location permission (Settings > Privacy & security > Location). DesktopShepherd uses it only to read the name: it never reads or keeps your location, and stores nothing.")).size(11.5).color(crate::theme::faint()));
        let mut public = data_bool(data, "public_ip", false);
        if ui.add_enabled(net && ip, egui::Checkbox::new(&mut public, t("Also show the internet address (asks api.ipify.org every 30 minutes)"))).changed() {
            data["public_ip"] = json!(public);
            changed = true;
        }
        changed
    }
}

/// "12.3 MB/s" (bytes, steps of 1024) or "98.4 Mb/s" (bits, steps of 1000).
fn speed_text(bytes_per_sec: f64, bits: bool) -> String {
    let (mut v, step, units): (f64, f64, [&str; 4]) =
        if bits { (bytes_per_sec * 8.0, 1000.0, ["b/s", "Kb/s", "Mb/s", "Gb/s"]) } else { (bytes_per_sec, 1024.0, ["B/s", "KB/s", "MB/s", "GB/s"]) };
    let mut u = 0;
    while v >= step && u < 3 {
        v /= step;
        u += 1;
    }
    if u == 0 {
        format!("{v:.0} {}", units[0])
    } else {
        format!("{v:.1} {}", units[u])
    }
}

/// The network line (download and upload speed) and the two-line history graph.
fn net_rows(ui: &mut Ui, bits: bool, sc: f32, base: Option<Color32>) {
    let (down, up, hist) = match READINGS.lock() {
        Ok(g) => match g.as_ref() {
            Some(r) => (r.net_down, r.net_up, r.net_hist.iter().copied().collect::<Vec<_>>()),
            None => (0.0, 0.0, Vec::new()),
        },
        Err(_) => (0.0, 0.0, Vec::new()),
    };
    let down_col = base.unwrap_or_else(|| crate::ink::adapt(Color32::from_rgb(110, 190, 255)));
    let up_col = crate::ink::adapt(Color32::from_rgb(255, 170, 90));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_sized([40.0 * sc, 18.0 * sc], egui::Label::new(egui::RichText::new(t("Network")).size(13.0 * sc).color(crate::ink::gray(210))));
        ui.label(egui::RichText::new(format!("\u{2193} {}", speed_text(down, bits))).size(12.5 * sc).color(down_col));
        ui.label(egui::RichText::new(format!("\u{2191} {}", speed_text(up, bits))).size(12.5 * sc).color(up_col));
    });
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 3.0, Color32::from_black_alpha(45));
    if hist.len() > 1 {
        // Scaled to the highest value in view (at least 10 KB/s, so idle noise stays flat).
        let top = hist.iter().fold(10_240.0_f32, |m, (d, u)| m.max(*d).max(*u));
        let step = r.width() / 59.0;
        let x0 = r.max.x - step * (hist.len() - 1) as f32;
        let line = |pick: fn(&(f32, f32)) -> f32| -> Vec<Pos2> {
            hist.iter().enumerate().map(|(i, v)| Pos2::new(x0 + i as f32 * step, r.max.y - 2.0 - pick(v) / top * (r.height() - 4.0))).collect()
        };
        p.add(egui::Shape::line(line(|v| v.0), Stroke::new(1.5_f32, down_col)));
        p.add(egui::Shape::line(line(|v| v.1), Stroke::new(1.5_f32, up_col)));
    }
}

// ---- Calendar -----------------------------------------------------------------------------

fn arrow_button(ui: &mut Ui, glyph: &str, sc: f32) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(glyph).size(20.0 * sc).color(crate::ink::strong())).frame(false)).clicked()
}

struct Calendar;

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

// ---- To-do list ---------------------------------------------------------------------------

struct Todo;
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
        let list_h = (ui.available_height() - 30.0 * sc.max(1.0)).max(20.0);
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

        // Footer.
        ui.horizontal(|ui| {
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


// ---- Agenda (online calendars) --------------------------------------------------------------

/// A colour per calendar link (dots in the list).
const CAL_COLORS: [Color32; 6] = [
    Color32::from_rgb(90, 170, 255),
    Color32::from_rgb(110, 220, 120),
    Color32::from_rgb(255, 170, 80),
    Color32::from_rgb(240, 110, 170),
    Color32::from_rgb(180, 140, 255),
    Color32::from_rgb(255, 220, 90),
];

struct Agenda;

fn agenda_urls(data: &Value) -> Vec<String> {
    data.get("urls").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|u| u.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

impl DeskWidget for Agenda {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = text_scale(data);
        let acc = widget_accent(data, Color32::from_rgb(70, 140, 230));
        let mut out = WidgetOutput { changed: false, repaint_after: Some(Duration::from_secs(60)) };
        let urls = agenda_urls(data);
        let days = data.get("days").and_then(|v| v.as_u64()).unwrap_or(7).clamp(1, 14) as i64;
        let force = crate::agenda::take_refresh();
        let cals = crate::agenda::view(&urls, force);
        if force || cals.iter().any(|c| c.loading) {
            // Look again soon for the download's result (it also wakes the app when done).
            out.repaint_after = Some(Duration::from_secs(2));
        }
        if urls.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t("Right-click here and choose \"Widget settings…\" to add a calendar link (iCal / .ics).")).size( 13.0 * sc).color(crate::ink::gray(220)));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(t("Google Calendar: Settings > your calendar > \"Secret address in iCal format\". Outlook: Settings > Calendar > Shared calendars > Publish."))
                    .size(11.5 * sc)
                    .color(crate::ink::gray(170)),
            );
            return out;
        }
        let names: Vec<String> = cals
            .iter()
            .zip(urls.iter())
            .map(|(c, u)| c.name.clone().unwrap_or_else(|| u.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or(u).to_string()))
            .collect();
        // 0 = month, 1 = week, 2 = agenda list (the dots at the bottom switch).
        let view = data.get("view").and_then(|v| v.as_u64()).unwrap_or(2).min(2) as usize;
        let full = ui.max_rect();
        let content = egui::Rect::from_min_max(full.min, Pos2::new(full.max.x, full.max.y - 16.0));
        let did = ui.make_persistent_id("agenda-details");
        let details: Option<AgendaDetails> = ui.ctx().data(|d| d.get_temp(did));
        let mut open: Option<AgendaDetails> = None;
        let mut close_details = false;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(content).layout(egui::Layout::top_down(egui::Align::Min)));
        match &details {
            Some(d) => close_details = agenda_details(&mut child, d, &names, sc),
            None => {
                match view {
                    0 => agenda_month(&mut child, &cals, &mut open, sc, acc),
                    1 => agenda_week(&mut child, &cals, &mut open, sc, acc),
                    _ => agenda_list(&mut child, &cals, days, &mut open, sc),
                }
                let failed = cals.iter().filter(|c| c.error.is_some()).count();
                if failed > 0 {
                    let first = cals.iter().find_map(|c| c.error.clone()).unwrap_or_default();
                    child.label(egui::RichText::new(tf("⚠ {} calendar(s) not updated: {}", &[&failed, &first])).size(11.0 * sc).color(crate::ink::adapt(Color32::from_rgb(255, 190, 130)))).on_hover_text(first);
                } else if cals.iter().any(|c| c.loading && c.events.is_empty()) {
                    child.label(egui::RichText::new(t("Loading…")).size(11.5 * sc).color(crate::ink::gray(170)));
                }
                if cals.iter().any(|c| c.truncated) {
                    child.label(egui::RichText::new(t("The calendar is too large; only the first events are shown.")).size(11.0 * sc).color(crate::ink::gray(170)));
                }
            }
        }
        if close_details || (details.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
            ui.ctx().data_mut(|d| d.remove::<AgendaDetails>(did));
            ui.ctx().request_repaint();
        }
        if let Some(d) = open {
            ui.ctx().data_mut(|m| m.insert_temp(did, d));
            ui.ctx().request_repaint();
        }
        // The three dots: month, week, agenda.
        let gap = 14.0;
        let y = full.max.y - 7.0;
        for (i, name) in [t("Month"), t("Week"), t("Agenda")].iter().enumerate() {
            let c = Pos2::new(full.center().x + (i as f32 - 1.0) * gap, y);
            let r = egui::Rect::from_center_size(c, egui::vec2(gap, 14.0));
            let resp = ui.interact(r, ui.id().with(("agenda-dot", i)), Sense::click()).on_hover_text(*name);
            if resp.clicked() {
                data["view"] = json!(i);
                out.changed = true;
                ui.ctx().data_mut(|d| d.remove::<AgendaDetails>(did));
                ui.ctx().request_repaint();
            }
            let alpha = if i == view { 235 } else if resp.hovered() { 160 } else { 90 };
            ui.painter().circle_filled(c, if i == view { 3.5 } else { 3.0 }, crate::ink::white_alpha(alpha));
        }
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let urls = agenda_urls(data);
        let days = data.get("days").and_then(|v| v.as_u64()).unwrap_or(7).clamp(1, 14) as i64;
        let cals = crate::agenda::view(&urls, false);
        let changed = look_settings(ui, data, true);
        agenda_edit(ui, data, &urls, &cals, days) | changed
    }
}

/// The agenda's settings (in the settings window): calendar links and options. Returns true if
/// the saved data changed.
fn agenda_edit(ui: &mut Ui, data: &mut Value, urls: &[String], cals: &[crate::agenda::CalView], days: i64) -> bool {
    let mut out = WidgetOutput::default();
    egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.label(egui::RichText::new(t("Calendar links (iCal / .ics)")).strong());
            let mut remove = None;
            for (i, u) in urls.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, CAL_COLORS[i % CAL_COLORS.len()]);
                    let name = cals.get(i).and_then(|c| c.name.clone()).unwrap_or_else(|| {
                        // The server name is enough to tell links apart (the rest is a secret).
                        u.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or(u).to_string()
                    });
                    ui.add(egui::Label::new(name).truncate()).on_hover_text(t("The full link stays on this PC only: in your layout file and its backups."));
                    if ui.small_button(t("Remove")).clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                if let Some(a) = data.get_mut("urls").and_then(|v| v.as_array_mut()) {
                    if i < a.len() {
                        a.remove(i);
                        out.changed = true;
                    }
                }
            }
            let nid = ui.make_persistent_id("agenda-new");
            let mut new: String = ui.ctx().data(|d| d.get_temp(nid)).unwrap_or_default();
            let mut add = false;
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut new).hint_text(t("Paste a link: https://… or webcal://…")).desired_width(420.0));
                add |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                add |= ui.button(t("Add")).clicked();
            });
            let link = new.trim().to_string();
            if add && !link.is_empty() {
                let ok = ["https://", "http://", "webcal://", "webcals://"].iter().any(|p| link.to_ascii_lowercase().starts_with(p));
                if ok {
                    if !data.get("urls").map(|v| v.is_array()).unwrap_or(false) {
                        data["urls"] = json!([]);
                    }
                    if let Some(a) = data["urls"].as_array_mut() {
                        if !a.iter().any(|x| x.as_str() == Some(link.as_str())) {
                            a.push(json!(link));
                            out.changed = true;
                        }
                    }
                    new.clear();
                }
            }
            ui.ctx().data_mut(|d| d.insert_temp(nid, new));
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(t("Show the next"));
                for n in [3u64, 7, 14] {
                    if ui.selectable_label(days as u64 == n, tf("{} days", &[&n])).clicked() {
                        data["days"] = json!(n);
                        out.changed = true;
                    }
                }
            });
            if ui.button(t("Refresh now")).clicked() {
                crate::agenda::request_refresh();
            }
            ui.label(egui::RichText::new(t("Calendars are downloaded every 30 minutes while this widget is shown.")).size(11.0).color(crate::ink::gray(150)));
    });
    out.changed
}

// ---- Picture frame --------------------------------------------------------------------------

/// Pictures being read or ready, by file: decoded on a helper thread (a big photo would freeze
/// the boxes), made at most 1280 px wide or tall, then turned into a texture once and dropped.
static PICTURES: std::sync::Mutex<Option<std::collections::HashMap<String, Result<Option<egui::ColorImage>, String>>>> = std::sync::Mutex::new(None);
/// A picture chosen in Windows' file picker (opened from the settings window), not yet used.
static PICKED_PICTURE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static PICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn start_picture_load(path: String) {
    let p = path.clone();
    let spawned = std::thread::Builder::new().name("picture".into()).spawn(move || {
        let result = std::panic::catch_unwind(|| -> Result<egui::ColorImage, String> {
            // Size limits stop a tiny file that claims a gigantic picture from eating the memory.
            let img = (|| -> Result<image::DynamicImage, String> {
                let mut reader = image::ImageReader::open(&p).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(16384);
                limits.max_image_height = Some(16384);
                limits.max_alloc = Some(512 * 1024 * 1024);
                reader.limits(limits);
                reader.decode().map_err(|e| e.to_string())
            })()
            .map_err(|e| tf("can't open the picture ({})", &[&e]))?;
            // Only the small copy is kept: the full photo is dropped before the texture data is built.
            let small = if img.width().max(img.height()) > 1280 { img.thumbnail(1280, 1280) } else { img };
            let rgba = small.to_rgba8();
            drop(small);
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            drop(rgba);
            Ok(color)
        })
        .unwrap_or_else(|_| Err(t("can't read that picture").to_string()));
        if let Ok(mut g) = PICTURES.lock() {
            // Only if still wanted (the picture wasn't changed meanwhile): else it is dropped here.
            let map = g.get_or_insert_with(Default::default);
            if matches!(map.get(&p), Some(Ok(None))) {
                map.insert(p.clone(), result.map(Some));
                // Pictures of widgets that are not shown stay unclaimed: keep only 2 ready ones.
                let ready: Vec<String> = map.iter().filter(|(k, v)| **k != p && matches!(v, Ok(Some(_)))).map(|(k, _)| k.clone()).collect();
                if ready.len() > 1 {
                    for k in ready.iter().skip(1) {
                        map.remove(k);
                    }
                }
            }
        }
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    });
    if spawned.is_err() {
        if let Ok(mut g) = PICTURES.lock() {
            g.get_or_insert_with(Default::default).remove(&path);
        }
    }
}

/// A folder chosen in Windows' folder picker (from the settings window), not yet used.
static PICKED_FOLDER: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The slideshow of one picture frame (kept in the box's temporary memory, not saved).
#[derive(Clone)]
struct Slide {
    folder: String,
    random: bool,
    /// The picture on show.
    current: String,
    since: std::time::Instant,
    /// Move on at the next draw (the picture could not be read).
    due: bool,
}

/// The pictures of a folder (PNG and JPEG, the types the frame accepts), sorted by name.
fn folder_pictures(folder: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(folder)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|x| x.to_str()).map(|x| matches!(x.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg")).unwrap_or(false))
                .map(|p| p.to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.to_lowercase());
    v
}

/// A cheap random number (the order of a slideshow needs no more).
fn rand_below(n: usize) -> usize {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    (h.finish() % n.max(1) as u64) as usize
}

/// The picture after `current` in `files`: the next by name, or (random) any other one.
fn next_picture(files: &[String], current: &str, random: bool) -> String {
    if files.is_empty() {
        return String::new();
    }
    let pos = files.iter().position(|f| f == current);
    if random {
        if files.len() == 1 {
            return files[0].clone();
        }
        // Any but the current one.
        let mut i = rand_below(files.len() - 1);
        if let Some(p) = pos {
            if i >= p {
                i += 1;
            }
        }
        return files[i].clone();
    }
    files[pos.map(|p| (p + 1) % files.len()).unwrap_or(0)].clone()
}

/// Minutes between two pictures of a slideshow (setting: 1, 5, 15 or 60).
fn slide_minutes(data: &Value) -> u64 {
    data.get("interval").and_then(|v| v.as_u64()).map(|v| v.clamp(1, 1440)).unwrap_or(5)
}

/// The picture a folder slideshow shows now. The folder is listed only when the slideshow starts
/// and when it moves on; in between nothing is read. Asks to be drawn when the next change is due.
fn slide_current(ui: &mut Ui, data: &Value, out: &mut WidgetOutput) -> String {
    let folder = data.get("folder").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let random = data_bool(data, "random", false);
    let every = Duration::from_secs(slide_minutes(data) * 60);
    let sid = ui.make_persistent_id("picture-slide");
    let state: Option<Slide> = ui.ctx().data(|d| d.get_temp(sid));
    if folder.is_empty() {
        ui.ctx().data_mut(|d| d.remove::<Slide>(sid));
        return String::new();
    }
    let now = std::time::Instant::now();
    let next = match state {
        Some(s) if s.folder == folder && s.random == random && !s.due && now.duration_since(s.since) < every => s,
        Some(s) if s.folder == folder => {
            // Time to move on (or the first one could not be read): list the folder now.
            let files = folder_pictures(&folder);
            Slide { current: next_picture(&files, &s.current, random), folder, random, since: now, due: false }
        }
        _ => {
            let files = folder_pictures(&folder);
            let first = if random { next_picture(&files, "", true) } else { files.first().cloned().unwrap_or_default() };
            Slide { current: first, folder, random, since: now, due: false }
        }
    };
    let left = every.saturating_sub(now.duration_since(next.since));
    out.repaint_after = Some(left + Duration::from_millis(50));
    let current = next.current.clone();
    ui.ctx().data_mut(|d| d.insert_temp(sid, next));
    current
}

/// The picture on show can't be read: move on at the next draw.
fn slide_skip(ui: &mut Ui) {
    let sid = ui.make_persistent_id("picture-slide");
    let state: Option<Slide> = ui.ctx().data(|d| d.get_temp(sid));
    if let Some(mut s) = state {
        s.due = true;
        ui.ctx().data_mut(|d| d.insert_temp(sid, s));
    }
}

struct Picture;

impl DeskWidget for Picture {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        let folder_mode = data.get("mode").and_then(|v| v.as_str()) == Some("folder");
        let path = if folder_mode { slide_current(ui, data, &mut out) } else { data.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string() };
        let fill = data_bool(data, "fill", false);
        let rect = ui.max_rect();
        if path.is_empty() {
            // Picture cleared: free the old texture.
            let tid = ui.make_persistent_id("picture-tex");
            ui.ctx().data_mut(|d| d.remove::<(String, egui::TextureHandle)>(tid));
            ui.add_space(6.0);
            let hint = if folder_mode { t("Right-click here and choose \"Widget settings…\" to pick a folder of pictures.") } else { t("Right-click here and choose \"Widget settings…\" to pick a picture.") };
            ui.label(egui::RichText::new(hint).size(13.0).color(crate::ink::gray(220)));
            return out;
        }
        // The texture, once made, lives in this box's memory; the decoded copy is dropped.
        // One texture per picture frame: replaced (the old one freed) when the picture changes.
        let tid = ui.make_persistent_id("picture-tex");
        let held: Option<(String, egui::TextureHandle)> = ui.ctx().data(|d| d.get_temp(tid));
        let tex = match held.clone().filter(|(p, _)| *p == path).map(|(_, t)| t) {
            Some(t) => Some(t),
            None => {
                // The picture changed: the old one stays on show until the new one is ready (then
                // its texture is freed, replaced below).
                let mut error = None;
                let mut made = None;
                if let Ok(mut g) = PICTURES.lock() {
                    let map = g.get_or_insert_with(Default::default);
                    match map.get_mut(&path) {
                        None => {
                            map.insert(path.clone(), Ok(None));
                            start_picture_load(path.clone());
                        }
                        Some(Ok(slot)) => {
                            if let Some(img) = slot.take() {
                                let t = ui.ctx().load_texture(format!("picture:{path}"), img, egui::TextureOptions::LINEAR);
                                ui.ctx().data_mut(|d| d.insert_temp(tid, (path.clone(), t.clone())));
                                map.remove(&path);
                                made = Some(t);
                            }
                        }
                        Some(Err(e)) => error = Some(e.clone()),
                    }
                }
                if let Some(e) = error {
                    ui.ctx().data_mut(|d| d.remove::<(String, egui::TextureHandle)>(tid));
                    ui.label(egui::RichText::new(format!("⚠ {e}")).size(12.5).color(crate::ink::adapt(Color32::from_rgb(255, 190, 130))));
                    if folder_mode {
                        // A picture that can't be read is skipped: on to the next one.
                        slide_skip(ui);
                        out.repaint_after = Some(Duration::from_secs(1));
                    }
                    return out;
                }
                if made.is_none() {
                    out.repaint_after = Some(Duration::from_millis(300)); // still being read
                }
                made.or(held.map(|(_, t)| t))
            }
        };
        let Some(tex) = tex else { return out };
        let [tw, th] = tex.size().map(|v| v.max(1) as f32);
        let (rw, rh) = (rect.width().max(1.0), rect.height().max(1.0));
        let full = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let (draw, uv) = if fill {
            // Fill the box, cropping the picture's edges.
            let scale = (rw / tw).max(rh / th);
            let (vw, vh) = (rw / (tw * scale), rh / (th * scale));
            (rect, egui::Rect::from_center_size(Pos2::new(0.5, 0.5), egui::vec2(vw, vh)))
        } else {
            // The whole picture, as big as fits.
            let scale = (rw / tw).min(rh / th);
            (egui::Rect::from_center_size(rect.center(), egui::vec2(tw * scale, th * scale)), full)
        };
        ui.painter().with_clip_rect(rect).image(tex.id(), draw, uv, Color32::WHITE);
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        if let Some(p) = PICKED_PICTURE.lock().ok().and_then(|mut p| p.take()) {
            data["path"] = json!(p);
            changed = true;
        }
        if let Some(f) = PICKED_FOLDER.lock().ok().and_then(|mut p| p.take()) {
            data["folder"] = json!(f);
            changed = true;
        }
        let folder_mode = data.get("mode").and_then(|v| v.as_str()) == Some("folder");
        ui.horizontal(|ui| {
            if ui.radio(!folder_mode, t("One picture")).clicked() && folder_mode {
                if let Some(o) = data.as_object_mut() {
                    o.remove("mode");
                }
                changed = true;
            }
            if ui.radio(folder_mode, t("All pictures in a folder (slideshow)")).clicked() && !folder_mode {
                data["mode"] = json!("folder");
                changed = true;
            }
        });
        ui.add_space(4.0);
        let folder_mode = data.get("mode").and_then(|v| v.as_str()) == Some("folder");
        if folder_mode {
            let mut folder = data.get("folder").and_then(|v| v.as_str()).unwrap_or("").to_string();
            ui.label(egui::RichText::new(t("Folder with pictures (PNG or JPEG)")).strong());
            ui.horizontal(|ui| {
                if ui.add(egui::TextEdit::singleline(&mut folder).hint_text("C:\\Users\\…\\Pictures\\Holidays").desired_width(420.0)).changed() {
                    data["folder"] = json!(folder.trim());
                    changed = true;
                }
                let picking = PICKING.load(std::sync::atomic::Ordering::SeqCst);
                if ui.add_enabled(!picking, egui::Button::new(t("Choose…"))).clicked() {
                    PICKING.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = std::thread::Builder::new().name("picture-picker".into()).spawn(|| {
                        let picked = crate::desktop::pick_folder("Choose a folder of pictures");
                        if let (Some(p), Ok(mut slot)) = (picked, PICKED_FOLDER.lock()) {
                            *slot = Some(p);
                        }
                        PICKING.store(false, std::sync::atomic::Ordering::SeqCst);
                        #[cfg(windows)]
                        crate::runloop::wake_after(Duration::ZERO);
                    });
                }
            });
            let cur = slide_minutes(data);
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Change picture every"));
                for (m, label) in [(1u64, tf("{} min", &[&1])), (5, tf("{} min", &[&5])), (15, tf("{} min", &[&15])), (60, t("1 hour").to_string())] {
                    if ui.selectable_label(cur == m, label).clicked() && cur != m {
                        data["interval"] = json!(m);
                        changed = true;
                    }
                }
            });
            let mut random = data_bool(data, "random", false);
            if ui.checkbox(&mut random, t("Random order")).changed() {
                data["random"] = json!(random);
                changed = true;
            }
        }
        let mut path = data.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if !folder_mode {
            ui.label(egui::RichText::new(t("Picture (PNG or JPEG)")).strong());
        }
        if !folder_mode { ui.horizontal(|ui| {
            if ui.add(egui::TextEdit::singleline(&mut path).hint_text("C:\\Users\\…\\Pictures\\photo.jpg").desired_width(420.0)).changed() {
                data["path"] = json!(path.trim());
                changed = true;
            }
            let picking = PICKING.load(std::sync::atomic::Ordering::SeqCst);
            if ui.add_enabled(!picking, egui::Button::new(t("Choose…"))).clicked() {
                PICKING.store(true, std::sync::atomic::Ordering::SeqCst);
                // Windows' file picker waits for the person: on its own thread, never the boxes'.
                let _ = std::thread::Builder::new().name("picture-picker".into()).spawn(|| {
                    let picked = crate::desktop::pick_picture();
                    if let (Some(p), Ok(mut slot)) = (picked, PICKED_PICTURE.lock()) {
                        *slot = Some(p);
                    }
                    PICKING.store(false, std::sync::atomic::Ordering::SeqCst);
                    #[cfg(windows)]
                    crate::runloop::wake_after(Duration::ZERO);
                });
            }
        }); }
        let mut fill = data_bool(data, "fill", false);
        ui.horizontal(|ui| {
            if ui.radio(!fill, t("Show the whole picture")).clicked() && fill {
                fill = false;
                changed = true;
            }
            if ui.radio(fill, t("Fill the box (edges may be cut)")).clicked() && !fill {
                fill = true;
                changed = true;
            }
        });
        data["fill"] = json!(fill);
        if changed {
            // Read the (new) file again on the next draw.
            if let Ok(mut g) = PICTURES.lock() {
                g.get_or_insert_with(Default::default).clear();
            }
            ui.ctx().request_repaint();
        }
        changed
    }
}

/// What the agenda's details view shows: a heading and the events (calendar index, event).
type AgendaDetails = (String, Vec<(usize, crate::agenda::Occurrence)>);

/// One day's events for a view: (calendar index, event).
type DayEvents<'a> = Vec<(usize, &'a crate::agenda::Occurrence)>;

/// The events touching each of `count` days from `first`, built in one pass over the events: all-day
/// ones first, then by start time, then title.
fn agenda_days(cals: &[crate::agenda::CalView], first: chrono::NaiveDate, count: usize) -> Vec<DayEvents<'_>> {
    use chrono::NaiveTime;
    let mut days: Vec<DayEvents<'_>> = vec![Vec::new(); count];
    if count == 0 {
        return days;
    }
    let last = first + chrono::Duration::days(count as i64 - 1);
    for (ci, c) in cals.iter().enumerate() {
        for e in c.events.iter() {
            // Only the days the event can touch (and that are shown), each checked exactly.
            let mut day = e.start.date().max(first);
            let hi = e.end.date().max(e.start.date()).min(last);
            while day <= hi {
                let (d0, d1) = (day.and_time(NaiveTime::MIN), (day + chrono::Duration::days(1)).and_time(NaiveTime::MIN));
                let touches = if e.all_day { e.start < d1 && e.end > d0 } else { (e.start >= d0 && e.start < d1) || (e.start < d0 && e.end > d0) };
                if touches {
                    days[(day - first).num_days() as usize].push((ci, e));
                }
                day += chrono::Duration::days(1);
            }
        }
    }
    for v in days.iter_mut() {
        v.sort_by(|a, b| b.1.all_day.cmp(&a.1.all_day).then(a.1.start.cmp(&b.1.start)).then(a.1.title.cmp(&b.1.title)));
    }
    days
}

/// Owned copies, for the details view.
fn own_events(evs: &[(usize, &crate::agenda::Occurrence)]) -> Vec<(usize, crate::agenda::Occurrence)> {
    evs.iter().map(|(ci, e)| (*ci, (*e).clone())).collect()
}

/// "Sun" in the language in use.
fn wd_abbr(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    crate::i18n::weekday_name(d.weekday().num_days_from_monday()).chars().take(3).collect()
}

/// "Sun 22 Nov" in the language in use.
fn wd_date(d: chrono::NaiveDate) -> String {
    format!("{} {}", wd_abbr(d), crate::i18n::short_date(d))
}

fn agenda_day_title(day: chrono::NaiveDate) -> String {
    let today = chrono::Local::now().date_naive();
    match (day - today).num_days() {
        0 => tf("Today, {}", &[&crate::i18n::day_month(day)]),
        1 => tf("Tomorrow, {}", &[&crate::i18n::day_month(day)]),
        _ => crate::i18n::long_date(day),
    }
}

/// A small "‹ title ›" header; returns -1 / 0 / +1 for the arrows (0 also for a click on the
/// title, meaning "back to now", returned as Some(0)).
fn agenda_nav(ui: &mut Ui, title: &str, sc: f32) -> Option<i32> {
    let mut step = None;
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new(egui::RichText::new("‹").size(18.0 * sc).color(crate::ink::strong())).frame(false)).clicked() {
            step = Some(-1);
        }
        let w = (ui.available_width() - 24.0 * sc).max(40.0);
        if ui.add_sized([w, 20.0 * sc], egui::Button::new(egui::RichText::new(title).size(14.0 * sc).color(crate::ink::strong())).frame(false)).on_hover_text(t("Back to today")).clicked() {
            step = Some(0);
        }
        if ui.add(egui::Button::new(egui::RichText::new("›").size(18.0 * sc).color(crate::ink::strong())).frame(false)).clicked() {
            step = Some(1);
        }
    });
    step
}

/// Month view: the days of a month; dots under days with events (one per calendar, at most
/// three); a click on a day shows its events.
fn agenda_month(ui: &mut Ui, cals: &[crate::agenda::CalView], open: &mut Option<AgendaDetails>, sc: f32, acc: Color32) {
    use chrono::{Datelike, NaiveDate};
    let today = chrono::Local::now().date_naive();
    let sid = ui.make_persistent_id("agenda-month");
    let mut shift: i32 = ui.ctx().data(|d| d.get_temp(sid)).unwrap_or(0);
    let months = today.year() * 12 + today.month0() as i32 + shift;
    let (y, m) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
    let Some(first) = NaiveDate::from_ymd_opt(y, m, 1) else { return };
    match agenda_nav(ui, &crate::i18n::month_year(first), sc) {
        Some(0) => shift = 0,
        Some(s) => shift += s,
        None => {}
    }
    ui.ctx().data_mut(|d| d.insert_temp(sid, shift));
    let cw = ui.available_width() / 7.0;
    let ch = ((ui.available_height() - 40.0) / 6.0).clamp(18.0, 44.0);
    let (head, _) = ui.allocate_exact_size(egui::vec2(cw * 7.0, 16.0 * sc), Sense::hover());
    for (i, n) in [0, 1, 2, 3, 4, 5, 6].map(crate::i18n::weekday_short).iter().enumerate() {
        ui.painter().text(Pos2::new(head.min.x + cw * (i as f32 + 0.5), head.center().y), egui::Align2::CENTER_CENTER, *n, egui::FontId::proportional(11.0 * sc), crate::ink::gray(200));
    }
    let lead = first.weekday().num_days_from_monday() as i64;
    let (grid, _) = ui.allocate_exact_size(egui::vec2(cw * 7.0, ch * 6.0), Sense::hover());
    let grid_first = first - chrono::Duration::days(lead);
    let day_lists = agenda_days(cals, grid_first, 42);
    for cell in 0..42i64 {
        let day = grid_first + chrono::Duration::days(cell);
        if day.month() != m {
            continue;
        }
        let r = egui::Rect::from_min_size(Pos2::new(grid.min.x + cw * (cell % 7) as f32, grid.min.y + ch * (cell / 7) as f32), egui::vec2(cw, ch));
        let evs = &day_lists[cell as usize];
        let resp = ui.interact(r, ui.id().with(("agenda-day", day)), Sense::click());
        if resp.hovered() && !evs.is_empty() {
            ui.painter().rect_filled(r.shrink(1.0), 4.0, crate::ink::white_alpha(22));
        }
        let num_c = Pos2::new(r.center().x, r.min.y + (ch * 0.42).min(14.0));
        if day == today {
            ui.painter().circle_filled(num_c, 9.5, acc);
        }
        ui.painter().text(num_c, egui::Align2::CENTER_CENTER, day.day().to_string(), egui::FontId::proportional(12.5 * sc), if day == today { on_accent(acc, crate::ink::gray(255)) } else { crate::ink::gray(230) });
        // One dot per calendar with events that day (at most three).
        let mut seen: Vec<usize> = Vec::new();
        for (ci, _) in evs.iter() {
            if !seen.contains(ci) && seen.len() < 3 {
                seen.push(*ci);
            }
        }
        let dy = (num_c.y + 11.0).min(r.max.y - 3.0);
        for (k, ci) in seen.iter().enumerate() {
            let x = r.center().x + (k as f32 - (seen.len() as f32 - 1.0) / 2.0) * 6.0;
            ui.painter().circle_filled(Pos2::new(x, dy), 2.2, CAL_COLORS[ci % CAL_COLORS.len()]);
        }
        if resp.clicked() && !evs.is_empty() {
            *open = Some((agenda_day_title(day), own_events(evs)));
        }
    }
}

/// Week view: seven columns, each day's events as small coloured chips; a click on a chip shows
/// that event, a click on a day's name shows the whole day.
fn agenda_week(ui: &mut Ui, cals: &[crate::agenda::CalView], open: &mut Option<AgendaDetails>, sc: f32, acc: Color32) {
    use chrono::Datelike;
    let today = chrono::Local::now().date_naive();
    let sid = ui.make_persistent_id("agenda-week");
    let mut shift: i64 = ui.ctx().data(|d| d.get_temp(sid)).unwrap_or(0);
    let monday = today - chrono::Duration::days(today.weekday().num_days_from_monday() as i64) + chrono::Duration::weeks(shift);
    let sunday = monday + chrono::Duration::days(6);
    let title = if monday.month() == sunday.month() {
        format!("{} – {} {}", monday.day(), sunday.day(), crate::i18n::month_name(sunday.month()))
    } else {
        format!("{} – {}", crate::i18n::short_date(monday), crate::i18n::short_date(sunday))
    };
    match agenda_nav(ui, &title, sc) {
        Some(0) => shift = 0,
        Some(s) => shift += s as i64,
        None => {}
    }
    ui.ctx().data_mut(|d| d.insert_temp(sid, shift));
    let cw = ui.available_width() / 7.0;
    let top = ui.cursor().min.y;
    let height = (ui.available_height() - 4.0).max(40.0);
    let (area, _) = ui.allocate_exact_size(egui::vec2(cw * 7.0, height), Sense::hover());
    let chip_h = 17.0 * sc;
    let day_lists = agenda_days(cals, monday, 7);
    for i in 0..7 {
        let day = monday + chrono::Duration::days(i);
        let col = egui::Rect::from_min_size(Pos2::new(area.min.x + cw * i as f32, top), egui::vec2(cw, height));
        if i > 0 {
            ui.painter().line_segment([col.left_top(), col.left_bottom()], egui::Stroke::new(1.0_f32, crate::ink::white_alpha(18)));
        }
        let evs = &day_lists[i as usize];
        // Day name and number (today highlighted); click = the whole day.
        let head = egui::Rect::from_min_size(col.min, egui::vec2(cw, 30.0));
        let hresp = ui.interact(head, ui.id().with(("agenda-wday", day)), Sense::click());
        if day == today {
            ui.painter().rect_filled(head.shrink(2.0), 4.0, acc.linear_multiply(0.6));
        } else if hresp.hovered() && !evs.is_empty() {
            ui.painter().rect_filled(head.shrink(2.0), 4.0, crate::ink::white_alpha(22));
        }
        ui.painter().text(Pos2::new(head.center().x, head.min.y + 8.0), egui::Align2::CENTER_CENTER, wd_abbr(day), egui::FontId::proportional(10.5 * sc), crate::ink::gray(205));
        ui.painter().text(Pos2::new(head.center().x, head.min.y + 21.0), egui::Align2::CENTER_CENTER, day.day().to_string(), egui::FontId::proportional(13.0 * sc), crate::ink::strong());
        if hresp.clicked() && !evs.is_empty() {
            *open = Some((agenda_day_title(day), own_events(evs)));
        }
        // The events, as many as fit; then "+n".
        let fit = (((height - 34.0) / (chip_h + 2.0)).floor() as usize).max(1);
        let shown = if evs.len() > fit { fit.saturating_sub(1) } else { evs.len() };
        for (k, (ci, e)) in evs.iter().take(shown).enumerate() {
            let r = egui::Rect::from_min_size(Pos2::new(col.min.x + 2.0, col.min.y + 34.0 + k as f32 * (chip_h + 2.0)), egui::vec2(cw - 4.0, chip_h));
            let color = CAL_COLORS[ci % CAL_COLORS.len()];
            let resp = ui.interact(r, ui.id().with(("agenda-chip", day, k)), Sense::click());
            ui.painter().rect_filled(r, 3.0, color.linear_multiply(if resp.hovered() { 0.75 } else { 0.5 }));
            let text = if e.all_day || e.start.date() != day { e.title.clone() } else { format!("{} {}", e.start.format("%H:%M"), e.title) };
            let g = ui.painter().layout_no_wrap(text, egui::FontId::proportional(11.0 * sc), crate::ink::strong());
            ui.painter().with_clip_rect(r.shrink(2.0)).galley(Pos2::new(r.min.x + 3.0, r.center().y - g.size().y / 2.0), g, crate::ink::strong());
            if resp.clicked() {
                *open = Some((agenda_day_title(day), vec![(*ci, (**e).clone())]));
            }
            resp.on_hover_text(&e.title);
        }
        if evs.len() > shown {
            let r = egui::Rect::from_min_size(Pos2::new(col.min.x + 2.0, col.min.y + 34.0 + shown as f32 * (chip_h + 2.0)), egui::vec2(cw - 4.0, chip_h));
            let resp = ui.interact(r, ui.id().with(("agenda-more", day)), Sense::click());
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, format!("+{}", evs.len() - shown), egui::FontId::proportional(11.5 * sc), crate::ink::gray(if resp.hovered() { 255 } else { 200 }));
            if resp.clicked() {
                *open = Some((agenda_day_title(day), own_events(evs)));
            }
        }
    }
}

/// Agenda view: the coming days as a list, each day under its heading; a click on an event shows it.
fn agenda_list(ui: &mut Ui, cals: &[crate::agenda::CalView], days: i64, open: &mut Option<AgendaDetails>, sc: f32) {
    use chrono::{Duration as CDuration, NaiveTime};
    let today = chrono::Local::now().date_naive();
    let now = chrono::Local::now().naive_local();
    let end = (today + CDuration::days(days)).and_time(NaiveTime::MIN);
    let mut rows: Vec<(chrono::NaiveDate, usize, &crate::agenda::Occurrence)> = Vec::new();
    for (ci, c) in cals.iter().enumerate() {
        for e in c.events.iter() {
            let over = e.end <= now && !(e.end == e.start && e.start >= now);
            if over || e.start >= end {
                continue;
            }
            if e.all_day {
                // A trip over several days is listed on each day it covers.
                let mut day = e.start.date().max(today);
                while day < e.end.date() && day.and_time(NaiveTime::MIN) < end {
                    rows.push((day, ci, e));
                    day += CDuration::days(1);
                }
            } else {
                rows.push((e.start.date().max(today), ci, e));
            }
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0).then(b.2.all_day.cmp(&a.2.all_day)).then(a.2.start.cmp(&b.2.start)));
    let status_h = if cals.iter().any(|c| c.error.is_some() || c.truncated || (c.loading && c.events.is_empty())) { 20.0 } else { 0.0 };
    egui::ScrollArea::vertical().max_height((ui.available_height() - status_h).max(30.0)).auto_shrink([false, true]).show(ui, |ui| {
        if rows.is_empty() && cals.iter().all(|c| !c.loading) {
            ui.label(egui::RichText::new(tf("Nothing in the next {} days.", &[&days])).size(13.0 * sc).color(crate::ink::gray(190)));
        }
        let mut last_day = None;
        for (k, (day, ci, e)) in rows.iter().enumerate() {
            if last_day != Some(*day) {
                last_day = Some(*day);
                let label = match (*day - today).num_days() {
                    0 => t("Today").to_string(),
                    1 => t("Tomorrow").to_string(),
                    _ => crate::i18n::long_date(*day),
                };
                ui.add_space(3.0);
                ui.label(egui::RichText::new(label).size(12.0 * sc).strong().color(crate::ink::gray(200)));
            }
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 19.0 * sc), Sense::click());
            let resp = ui.interact(r, ui.id().with(("agenda-row", k)), Sense::click()).union(resp);
            if resp.hovered() {
                ui.painter().rect_filled(r, 3.0, crate::ink::white_alpha(22));
            }
            ui.painter().circle_filled(Pos2::new(r.min.x + 5.0, r.center().y), 3.5, CAL_COLORS[ci % CAL_COLORS.len()]);
            let when = if e.all_day { t("all day").to_string() } else { e.start.format("%H:%M").to_string() };
            ui.painter().text(Pos2::new(r.min.x + 14.0, r.center().y), egui::Align2::LEFT_CENTER, when, egui::FontId::proportional(12.5 * sc), crate::ink::gray(185));
            let happening = !e.all_day && e.start <= now && now < e.end;
            let g = ui.painter().layout_no_wrap(e.title.clone(), egui::FontId::proportional(13.0 * sc), if happening { crate::ink::strong() } else { crate::ink::gray(230) });
            let text_r = egui::Rect::from_min_max(Pos2::new(r.min.x + 62.0, r.min.y), r.max);
            ui.painter().with_clip_rect(text_r).galley(Pos2::new(text_r.min.x, r.center().y - g.size().y / 2.0), g, crate::ink::strong());
            if resp.clicked() {
                *open = Some((agenda_day_title(*day), vec![(*ci, (*e).clone())]));
            }
        }
    });
}

/// The details of one or more events. Returns true when "‹ Back" was clicked.
fn agenda_details(ui: &mut Ui, (heading, evs): &AgendaDetails, names: &[String], sc: f32) -> bool {
    let mut back = false;
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new(egui::RichText::new(t("‹ Back")).size(13.0 * sc).color(crate::ink::gray(220))).frame(false)).clicked() {
            back = true;
        }
        ui.label(egui::RichText::new(heading).size(13.0 * sc).strong().color(crate::ink::strong()));
    });
    ui.add_space(2.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for (i, (ci, e)) in evs.iter().enumerate() {
            if i > 0 {
                ui.add_space(4.0);
                ui.separator();
            }
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, CAL_COLORS[ci % CAL_COLORS.len()]);
                ui.add(egui::Label::new(egui::RichText::new(&e.title).size(14.5 * sc).strong().color(crate::ink::strong())).wrap());
            });
            let when = if e.all_day {
                let last = e.end.date() - chrono::Duration::days(1);
                if last > e.start.date() {
                    tf("All day, {} to {}", &[&wd_date(e.start.date()), &wd_date(last)])
                } else {
                    tf("All day, {}", &[&crate::i18n::long_date(e.start.date())])
                }
            } else if e.end.date() != e.start.date() {
                tf(
                    "{} to {}",
                    &[&format!("{}, {}", wd_date(e.start.date()), e.start.format("%H:%M")), &format!("{}, {}", wd_date(e.end.date()), e.end.format("%H:%M"))],
                )
            } else if e.end > e.start {
                format!("{}, {} – {}", wd_date(e.start.date()), e.start.format("%H:%M"), e.end.format("%H:%M"))
            } else {
                format!("{}, {}", wd_date(e.start.date()), e.start.format("%H:%M"))
            };
            ui.label(egui::RichText::new(when).size(12.5 * sc).color(crate::ink::gray(215)));
            if let Some(n) = names.get(*ci) {
                ui.label(egui::RichText::new(n).size(11.5 * sc).color(crate::ink::gray(165)));
            }
            if !e.location.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(tf("Where: {}", &[&e.location])).size(12.5 * sc).color(crate::ink::gray(225))).wrap());
            }
            if !e.description.is_empty() {
                ui.add_space(2.0);
                ui.add(egui::Label::new(egui::RichText::new(&*e.description).size(12.5 * sc).color(crate::ink::gray(205))).wrap());
            }
        }
    });
    back
}

// ---- Laptop status (battery, Wi-Fi, Bluetooth) -----------------------------------------------

#[derive(Clone, Default)]
struct LaptopInfo {
    /// Battery: percent, charging (plugged in), minutes left (if Windows knows). None = no battery.
    battery: Option<(u8, bool, Option<u32>)>,
    /// Connection: Some((wired, link speed in bit/s)) when a network adapter is connected, None = not connected.
    connection: Option<(bool, u64)>,
    /// Bluetooth: None = no Bluetooth, Some((on, connected device names)).
    bluetooth: Option<(bool, Vec<String>)>,
    /// Connected Bluetooth devices that report a battery: (name, percent). Read every 5 minutes.
    bt_batteries: Vec<(String, u8)>,
    /// Connected networks: (name, IPv4 address, Wi-Fi).
    addresses: Vec<(String, String, bool)>,
    /// Windows waits for a restart to finish updates.
    restart: bool,
    /// Power mode ("Balanced"...).
    power: Option<String>,
    /// Each screen: "2560×1440 · 165 Hz".
    screens: Vec<String>,
    /// Default sound output.
    sound: Option<String>,
    /// Battery health in percent (laptops).
    battery_health: Option<u8>,
}

/// Last reading (and when), Wi-Fi/Bluetooth read on a helper thread at most every 30 s while a laptop widget shows
/// (the battery is a cheap call, read directly).
static LAPTOP: std::sync::Mutex<Option<(std::time::Instant, LaptopInfo)>> = std::sync::Mutex::new(None);
/// Reads Wi-Fi and Bluetooth every 30 s on one long-lived thread while a laptop widget shows.
static LAPTOP_POLL: Poller = Poller::new();

/// One long-lived helper thread for a widget's slow readings: it runs `job` every `every` while a
/// widget keeps asking (`ask`, called when the widget draws) and sleeps without waking once no
/// widget has asked for a while. (A new thread for every reading — what the media widget used to
/// do every 2 s — slowly grew memory inside Windows' services.)
pub(crate) struct Poller {
    asked: std::sync::Mutex<Option<std::time::Instant>>,
    wake: std::sync::Mutex<bool>,
    cv: std::sync::Condvar,
    started: std::sync::atomic::AtomicBool,
}

impl Poller {
    pub(crate) const fn new() -> Self {
        Poller { asked: std::sync::Mutex::new(None), wake: std::sync::Mutex::new(false), cv: std::sync::Condvar::new(), started: std::sync::atomic::AtomicBool::new(false) }
    }

    /// A widget wants fresh readings: start the thread the first time, wake it if it was asleep.
    pub(crate) fn ask(&'static self, name: &'static str, every: Duration, job: fn()) {
        use std::sync::atomic::Ordering;
        // Leak test: read 100 times as often.
        let every = if crate::leak_test("poller") { every / 100 } else { every };
        // Asleep when nobody asked for three periods (at least 10 s).
        let idle_after = (every * 3).max(Duration::from_secs(10));
        let was_idle = self
            .asked
            .lock()
            .map(|mut g| {
                let idle = g.map(|t| t.elapsed() >= idle_after).unwrap_or(true);
                *g = Some(std::time::Instant::now());
                idle
            })
            .unwrap_or(false);
        if !self.started.swap(true, Ordering::SeqCst) {
            let spawned = std::thread::Builder::new().name(name.into()).spawn(move || loop {
                let wanted = self.asked.lock().ok().and_then(|g| *g).map(|t| t.elapsed() < idle_after).unwrap_or(false);
                if wanted {
                    let _ = std::panic::catch_unwind(job);
                    #[cfg(windows)]
                    crate::runloop::wake_after(Duration::ZERO);
                }
                let g = self.wake.lock().unwrap_or_else(|e| e.into_inner());
                let mut g = if wanted {
                    self.cv.wait_timeout_while(g, every, |w| !*w).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0)
                } else {
                    self.cv.wait_while(g, |w| !*w).unwrap_or_else(|e| e.into_inner())
                };
                *g = false;
            });
            if spawned.is_err() {
                self.started.store(false, Ordering::SeqCst);
            }
            return; // a new thread reads at once
        }
        if was_idle {
            if let Ok(mut w) = self.wake.lock() {
                *w = true;
                self.cv.notify_one();
            }
        }
    }
}

#[cfg(windows)]
fn read_battery() -> Option<(u8, bool, Option<u32>)> {
    let mut battery = None;
    unsafe {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut s = SYSTEM_POWER_STATUS::default();
        // BatteryFlag 128 = no battery, 255 = unknown.
        if GetSystemPowerStatus(&mut s).is_ok() && s.BatteryFlag != 128 && s.BatteryFlag != 255 && s.BatteryLifePercent <= 100 {
            let left = (s.BatteryLifeTime != u32::MAX).then(|| s.BatteryLifeTime / 60);
            battery = Some((s.BatteryLifePercent, s.ACLineStatus == 1, left));
        }
    }
    battery
}
#[cfg(not(windows))]
fn read_battery() -> Option<(u8, bool, Option<u32>)> {
    None
}

/// The connected network adapter: (wired, link speed in bit/s). Wired wins when both are up. Read
/// from the interface table only (no WLAN calls: those need location permission on Windows 11).
#[cfg(windows)]
fn read_connection() -> Option<(bool, u64)> {
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) }.0 != 0 || table.is_null() {
        return None;
    }
    let mut wired: Option<u64> = None;
    let mut wifi: Option<u64> = None;
    unsafe {
        let n = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), n);
        for row in rows {
            // Flag bits: 0 hardware interface, 7 end-point interface. MediaConnectState 1 = connected.
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            if row.OperStatus != IfOperStatusUp || row.MediaConnectState.0 != 1 || flags & 1 == 0 || flags & 0x80 != 0 {
                continue;
            }
            let speed = row.ReceiveLinkSpeed;
            let slot = match row.Type {
                6 => &mut wired,
                71 => &mut wifi,
                _ => continue,
            };
            *slot = Some(slot.map_or(speed, |s| s.max(speed)));
        }
        FreeMibTable(table as *const core::ffi::c_void);
    }
    wired.map(|s| (true, s)).or(wifi.map(|s| (false, s)))
}
#[cfg(not(windows))]
fn read_connection() -> Option<(bool, u64)> {
    None
}

/// "1 Gb/s", "866 Mb/s"… for a link speed in bit/s.
fn link_speed_text(bps: u64) -> String {
    if bps == 0 || bps == u64::MAX {
        String::new()
    } else if bps >= 1_000_000_000 {
        let g = bps as f64 / 1e9;
        if (g - g.round()).abs() < 0.05 { format!("{} Gb/s", g.round() as u64) } else { format!("{g:.1} Gb/s") }
    } else {
        format!("{} Mb/s", bps / 1_000_000)
    }
}

/// Bluetooth and the network connection: slower calls that can wake radios, so only every 30 s on a helper thread.
#[cfg(windows)]
fn read_laptop() -> LaptopInfo {
    let mut info = LaptopInfo::default();
    info.connection = read_connection();
    unsafe {
        use windows::Win32::Devices::Bluetooth::*;
        use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE};
        let params = BLUETOOTH_FIND_RADIO_PARAMS { dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 };
        let mut radio = HANDLE::default();
        if let Ok(find) = BluetoothFindFirstRadio(&params, &mut radio) {
            let on = BluetoothIsConnectable(radio).as_bool();
            let mut names = Vec::new();
            if on {
                // Only devices connected right now; no search (that would take seconds).
                let sp = BLUETOOTH_DEVICE_SEARCH_PARAMS {
                    dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
                    fReturnAuthenticated: BOOL(0),
                    fReturnRemembered: BOOL(0),
                    fReturnUnknown: BOOL(0),
                    fReturnConnected: BOOL(1),
                    fIssueInquiry: BOOL(0),
                    cTimeoutMultiplier: 0,
                    hRadio: radio,
                };
                let mut di = BLUETOOTH_DEVICE_INFO { dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
                if let Ok(df) = BluetoothFindFirstDevice(&sp, &mut di) {
                    loop {
                        if di.fConnected.as_bool() {
                            let len = di.szName.iter().position(|c| *c == 0).unwrap_or(di.szName.len());
                            names.push(String::from_utf16_lossy(&di.szName[..len]));
                        }
                        di = BLUETOOTH_DEVICE_INFO { dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
                        if BluetoothFindNextDevice(df, &mut di).is_err() || names.len() > 20 {
                            break;
                        }
                    }
                    let _ = BluetoothFindDeviceClose(df);
                }
            }
            let _ = CloseHandle(radio);
            let _ = BluetoothFindRadioClose(find);
            info.bluetooth = Some((on, names));
        }
    }
    // Connected devices, classic and Low Energy (the radio call above only sees classic ones).
    let devices = bt_devices_cached();
    if let Some((true, names)) = info.bluetooth.as_mut() {
        for (n, _) in &devices {
            if !names.contains(n) {
                names.push(n.clone());
            }
        }
    }
    info.bt_batteries = devices.into_iter().filter_map(|(n, b)| b.map(|b| (n, b))).collect();
    info.addresses = read_addresses();
    // The Computer widget's optional lines, only those switched on.
    let want = COMPUTER_WANT.load(std::sync::atomic::Ordering::Relaxed);
    if want & 1 != 0 {
        info.restart = crate::sysinfo::restart_needed();
    }
    if want & 2 != 0 {
        info.power = crate::sysinfo::power_mode();
    }
    if want & 4 != 0 {
        info.screens = crate::sysinfo::screens();
    }
    if want & 8 != 0 {
        // The Now playing helper already knows it when it runs; otherwise read every 2 minutes.
        thread_local! {
            static SOUND: std::cell::RefCell<Option<(std::time::Instant, Option<String>)>> = const { std::cell::RefCell::new(None) };
        }
        info.sound = crate::audio::current().map(|v| v.device).filter(|d| !d.is_empty()).or_else(|| {
            SOUND.with(|s| {
                let mut s = s.borrow_mut();
                if s.as_ref().map(|(at, _)| at.elapsed() >= Duration::from_secs(120)).unwrap_or(true) {
                    *s = Some((std::time::Instant::now(), crate::sysinfo::sound_output()));
                }
                s.as_ref().and_then(|(_, n)| n.clone())
            })
        });
    }
    if want & 16 != 0 && read_battery().is_some() {
        // Changes slowly: every 10 minutes is plenty.
        thread_local! {
            static HEALTH: std::cell::RefCell<Option<(std::time::Instant, Option<u8>)>> = const { std::cell::RefCell::new(None) };
        }
        info.battery_health = HEALTH.with(|h| {
            let mut h = h.borrow_mut();
            if h.as_ref().map(|(at, _)| at.elapsed() >= Duration::from_secs(600)).unwrap_or(true) {
                *h = Some((std::time::Instant::now(), crate::sysinfo::battery_health()));
            }
            h.as_ref().and_then(|(_, v)| *v)
        });
    }
    info
}
#[cfg(not(windows))]
fn read_laptop() -> LaptopInfo {
    LaptopInfo::default()
}

fn laptop_now() -> LaptopInfo {
    let current = LAPTOP.lock().ok().and_then(|g| g.clone());
    LAPTOP_POLL.ask("laptop-status", Duration::from_secs(30), || {
        let info = read_laptop();
        if let Ok(mut g) = LAPTOP.lock() {
            *g = Some((std::time::Instant::now(), info));
        }
    });
    let mut info = current.map(|(_, i)| i).unwrap_or_default();
    info.battery = read_battery();
    info
}

/// One status line: icon, text, and a small detail on the right.
fn status_line(ui: &mut Ui, icon: char, text: &str, detail: &str, color: Color32, sc: f32) {
    ui.horizontal(|ui| {
        ui.add_sized([24.0 * sc, 22.0 * sc], egui::Label::new(egui::RichText::new(icon.to_string()).size(17.0 * sc).color(crate::ink::adapt(color))));
        ui.add(egui::Label::new(egui::RichText::new(text).size(13.5 * sc).color(crate::ink::gray(235))).truncate());
        if !detail.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // (Bright enough to read on any wallpaper: just a little softer than the main text.)
                ui.label(egui::RichText::new(detail).size(13.0 * sc).color(crate::ink::gray(220)));
            });
        }
    });
}

struct Laptop;

/// The Computer widget's lines that can be turned on or off: data key, label, shown by default.
const COMPUTER_LINES: [(&str, &str, bool); 15] = [
    ("show_name", "Computer name", true),
    ("show_user", "Signed-in user", false),
    ("show_uptime", "Time since Windows started", true),
    ("show_windows", "Windows version", false),
    ("show_hardware", "Processor, memory and graphics", false),
    ("show_restart", "Restart needed for updates (only when it is)", true),
    ("show_power", "Power mode", false),
    ("show_battery", "Battery (when the computer has one)", true),
    ("show_battery_health", "Battery health (laptops)", false),
    ("show_network", "Network connection", true),
    ("show_addresses", "Address of each connected network", true),
    ("show_screens", "Screens", false),
    ("show_sound", "Sound output", false),
    ("show_bluetooth", "Bluetooth", true),
    ("show_bt_batteries", "Bluetooth devices' batteries", true),
];

/// Which slower readings a shown Computer widget wants (bits: 1 restart, 2 power, 4 screens,
/// 8 sound, 16 battery health), so lines that are off cost nothing.
static COMPUTER_WANT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// This computer's name (as on the network).
#[cfg(windows)]
fn computer_name() -> String {
    use windows::core::PWSTR;
    use windows::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    if unsafe { GetComputerNameExW(ComputerNameDnsHostname, PWSTR(buf.as_mut_ptr()), &mut len) }.is_ok() {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    }
}
#[cfg(not(windows))]
fn computer_name() -> String {
    String::new()
}

/// "Windows 11 · 24H2 · build 26100.2454" (read once; it only changes with an update and a restart).
#[cfg(windows)]
fn windows_version() -> String {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
    let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let text = |name: PCWSTR| -> String {
        let mut buf = [0u16; 128];
        let mut size = (buf.len() * 2) as u32;
        if unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)) }.is_ok() {
            String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
        } else {
            String::new()
        }
    };
    let build = text(w!("CurrentBuild"));
    let release = text(w!("DisplayVersion"));
    let mut ubr: u32 = 0;
    let mut size = 4u32;
    let has_ubr = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("UBR"), RRF_RT_REG_DWORD, None, Some(&mut ubr as *mut u32 as *mut _), Some(&mut size)) }.is_ok();
    // (The registry's product name still says "Windows 10" on Windows 11: the build number tells.)
    let name = if build.parse::<u32>().map(|b| b >= 22000).unwrap_or(false) { "Windows 11" } else { "Windows 10" };
    let build = if has_ubr { format!("{build}.{ubr}") } else { build };
    [name.to_string(), release, crate::i18n::tf("build {}", &[&build])].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}
#[cfg(not(windows))]
fn windows_version() -> String {
    String::new()
}

/// How long Windows has been running: "3 d 4 h", "5 h 12 min", "8 min".
fn uptime_text() -> String {
    #[cfg(windows)]
    let secs = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
    #[cfg(not(windows))]
    let secs = 0u64;
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        tf("{} d {} h", &[&d, &h])
    } else if h > 0 {
        tf("{} h {} min", &[&h, &m])
    } else {
        tf("{} min", &[&m])
    }
}

impl DeskWidget for Laptop {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let on = |key: &str| COMPUTER_LINES.iter().find(|l| l.0 == key).map(|l| data_bool(data, key, l.2)).unwrap_or(true);
        // Tell the reader which optional lines are wanted (bits as in COMPUTER_WANT).
        let want = [("show_restart", 1u32), ("show_power", 2), ("show_screens", 4), ("show_sound", 8), ("show_battery_health", 16)].iter().filter(|(k, _)| on(k)).fold(0, |a, (_, b)| a | b);
        COMPUTER_WANT.store(want, std::sync::atomic::Ordering::Relaxed);
        let info = laptop_now();
        let sc = text_scale(data);
        let base = has_accent(data).then(|| widget_accent(data, Color32::WHITE));
        let blue = widget_accent(data, Color32::from_rgb(110, 190, 255));
        ui.add_space(2.0);
        if on("show_name") {
            static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            status_line(ui, '\u{E7F8}', NAME.get_or_init(computer_name), "", blue, sc);
        }
        #[cfg(windows)]
        if on("show_user") {
            status_line(ui, '\u{E77B}', &crate::sysinfo::user_name(), "", blue, sc);
        }
        if on("show_uptime") {
            status_line(ui, '\u{E823}', t("Running for"), &uptime_text(), blue, sc);
        }
        if on("show_windows") {
            static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            status_line(ui, '\u{E770}', VERSION.get_or_init(windows_version), "", blue, sc);
        }
        #[cfg(windows)]
        if on("show_hardware") {
            static HARDWARE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            status_line(ui, '\u{E950}', HARDWARE.get_or_init(crate::sysinfo::hardware_summary), "", blue, sc);
        }
        if on("show_restart") && info.restart {
            status_line(ui, '\u{E777}', t("Restart to finish updates"), "", Color32::from_rgb(255, 180, 80), sc);
        }
        if let (true, Some(mode)) = (on("show_power"), &info.power) {
            status_line(ui, '\u{E945}', t("Power mode"), mode, blue, sc);
        }
        // The battery only on computers that have one (a desktop PC shows nothing here).
        if let (true, Some((pct, charging, left))) = (on("show_battery"), info.battery) {
            let icon = if charging { '\u{E83E}' } else { '\u{E83F}' };
            let detail = match (charging, left) {
                (true, _) if pct >= 100 => t("charged").to_string(),
                (true, _) => t("charging").to_string(),
                (false, Some(m)) => tf("{}h {}m left", &[&(m / 60), &format!("{:02}", m % 60)]),
                (false, None) => String::new(),
            };
            status_line(ui, icon, &tf("Battery {} %", &[&pct]), &detail, level_color_base(1.0 - pct as f32 / 100.0, base), sc);
            // The charge as a bar.
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
            ui.painter().rect_filled(r, 3.0, crate::ink::white_alpha(28));
            let mut fill = r;
            fill.set_width(r.width() * pct as f32 / 100.0);
            ui.painter().rect_filled(fill, 3.0, if pct <= 15 { Color32::from_rgb(255, 110, 100) } else { base.unwrap_or(Color32::from_rgb(110, 210, 120)) });
            ui.add_space(4.0);
        }
        // How much the battery holds compared with when it was new.
        if let (true, Some(h)) = (on("show_battery_health"), info.battery_health) {
            let color = if h < 60 { Color32::from_rgb(255, 180, 80) } else { blue };
            status_line(ui, '\u{E83F}', t("Battery health"), &format!("{h} %"), color, sc);
        }
        if on("show_network") {
            match info.connection {
                Some((true, speed)) => status_line(ui, '\u{E839}', t("Wired network"), &link_speed_text(speed), blue, sc),
                Some((false, speed)) => status_line(ui, '\u{E701}', t("Wi-Fi"), &link_speed_text(speed), blue, sc),
                None => status_line(ui, '\u{EB5E}', t("Not connected"), "", crate::ink::gray(170), sc),
            }
        }
        // Each connected network with its address ("Ethernet 2   192.168.1.20").
        if on("show_addresses") {
            for (name, ip, wifi) in &info.addresses {
                status_line(ui, if *wifi { '\u{E701}' } else { '\u{E839}' }, name, ip, blue, sc);
            }
        }
        if on("show_screens") {
            for (i, s) in info.screens.iter().enumerate() {
                status_line(ui, '\u{E7F4}', &tf("Screen {}", &[&(i + 1)]), s, blue, sc);
            }
        }
        if let (true, Some(name)) = (on("show_sound"), &info.sound) {
            status_line(ui, '\u{E767}', name, "", blue, sc);
        }
        // Each device once: one that reports its battery shows with it (below), the others as
        // "connected" here.
        let batteries_shown = on("show_bt_batteries") && !info.bt_batteries.is_empty();
        if on("show_bluetooth") {
            let without_battery: Vec<&String> = match &info.bluetooth {
                Some((true, names)) => names.iter().filter(|n| !on("show_bt_batteries") || !info.bt_batteries.iter().any(|(b, _)| b == *n)).collect(),
                _ => Vec::new(),
            };
            match &info.bluetooth {
                Some((true, _)) if !without_battery.is_empty() => {
                    let names: Vec<&str> = without_battery.iter().map(|s| s.as_str()).collect();
                    status_line(ui, '\u{E702}', &names.join(", "), t("connected"), blue, sc)
                }
                // Everything connected shows with its battery below.
                Some((true, _)) if batteries_shown => {}
                Some((true, _)) => status_line(ui, '\u{E702}', t("Bluetooth on"), t("nothing connected"), blue, sc),
                Some((false, _)) => status_line(ui, '\u{E702}', t("Bluetooth off"), "", crate::ink::gray(150), sc),
                None => status_line(ui, '\u{E702}', t("No Bluetooth"), "", crate::ink::gray(140), sc),
            }
        }
        if on("show_bt_batteries") {
            for (name, pct) in &info.bt_batteries {
                let color = if *pct <= 20 { Color32::from_rgb(255, 110, 100) } else { blue };
                status_line(ui, bt_device_icon(name), name, &format!("{pct} %"), color, sc);
            }
        }
        // (The time since start changes by the minute; the rest is read every 30 s.)
        WidgetOutput { changed: false, repaint_after: Some(Duration::from_secs(5)) }
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = look_settings(ui, data, true);
        ui.add_space(6.0);
        ui.label(egui::RichText::new(t("Show")).size(13.0).color(crate::theme::soft()));
        for (key, label, default) in COMPUTER_LINES {
            let mut v = data_bool(data, key, default);
            if ui.checkbox(&mut v, t(label)).changed() {
                data[key] = json!(v);
                changed = true;
            }
        }
        changed
    }
}

// ---- Media (what's playing) ------------------------------------------------------------------

#[derive(Clone, Default)]
struct MediaInfo {
    app: String,
    title: String,
    artist: String,
    playing: bool,
    /// Position and length in seconds, and when they were read (the bar moves on from there).
    timeline: Option<(f64, f64, std::time::Instant)>,
    /// Cover picture (decoded, at most 256 px), with a number that changes with the song.
    art: Option<(u64, std::sync::Arc<egui::ColorImage>)>,
    /// (song key, tries) of reading the cover when there was none: after a few tries the stream is
    /// not opened again for that song.
    art_tries: (u64, u8),
}

/// What's playing, read by one helper thread every 2 s while a media widget shows (Windows'
/// own media controls: Spotify, browsers, VLC… anything that shows in the volume flyout).
/// Every player Windows knows (the one it calls "current" first).
static MEDIA: std::sync::Mutex<Option<(std::time::Instant, Vec<MediaInfo>)>> = std::sync::Mutex::new(None);

/// Windows' media session manager, asked for once and kept (asking for a new one every few
/// seconds, each time on a new thread, made memory grow by a few MB an hour).
#[cfg(windows)]
fn media_manager() -> Option<windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as M;
    static KEPT: std::sync::Mutex<Option<M>> = std::sync::Mutex::new(None);
    let mut g = KEPT.lock().ok()?;
    if g.is_none() {
        *g = M::RequestAsync().ok().and_then(|op| op.get().ok());
    }
    g.clone()
}

#[cfg(windows)]
fn media_sessions() -> Vec<windows::Media::Control::GlobalSystemMediaTransportControlsSession> {
    let Some(m) = media_manager() else { return Vec::new() };
    let mut v = Vec::new();
    let current = m.GetCurrentSession().ok();
    let cur_id = current.as_ref().and_then(|s| s.SourceAppUserModelId().ok()).map(|h| h.to_string());
    if let Some(c) = current {
        v.push(c);
    }
    if let Ok(list) = m.GetSessions() {
        for s in list {
            let id = s.SourceAppUserModelId().ok().map(|h| h.to_string());
            if id != cur_id {
                v.push(s);
            }
        }
    }
    v
}

#[cfg(windows)]
fn read_media(previous: &[MediaInfo]) -> Vec<MediaInfo> {
    media_sessions().iter().filter_map(|s| read_session(s, previous)).collect()
}

#[cfg(windows)]
fn read_session(s: &windows::Media::Control::GlobalSystemMediaTransportControlsSession, previous: &[MediaInfo]) -> Option<MediaInfo> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as S;
    let props = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = props.Title().map(|t| t.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|t| t.to_string()).unwrap_or_default();
    let app = s.SourceAppUserModelId().map(|t| t.to_string()).unwrap_or_default();
    let playing = s.GetPlaybackInfo().ok().and_then(|p| p.PlaybackStatus().ok()).map(|st| st == S::Playing).unwrap_or(false);
    let timeline = s.GetTimelineProperties().ok().and_then(|t| {
        let pos = t.Position().ok()?.Duration as f64 / 1e7;
        let end = t.EndTime().ok()?.Duration as f64 / 1e7;
        (end > 1.0).then_some((pos, end, std::time::Instant::now()))
    });
    // Same song as before: keep its picture (reading it again costs more than the rest).
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&app, &title, &artist).hash(&mut h);
        h.finish()
    };
    let tried = previous.iter().find(|p| p.art_tries.0 == key).map(|p| p.art_tries.1).unwrap_or(0);
    let art = match previous.iter().find_map(|p| p.art.clone().filter(|(k, _)| *k == key)) {
        Some(a) => Some(a),
        None if tried >= 3 => None,
        None =>(|| -> Option<(u64, std::sync::Arc<egui::ColorImage>)> {
            use windows::Storage::Streams::DataReader;
            let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.get().ok()?;
            let size64 = stream.Size().ok()?;
            if size64 == 0 || size64 > 8 * 1024 * 1024 {
                return None;
            }
            let size = size64 as u32;
            let reader = DataReader::CreateDataReader(&stream).ok()?;
            reader.LoadAsync(size).ok()?.get().ok()?;
            let mut buf = vec![0u8; size as usize];
            reader.ReadBytes(&mut buf).ok()?;
            let mut reader = image::ImageReader::new(std::io::Cursor::new(&buf[..])).with_guessed_format().ok()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(16384);
            limits.max_image_height = Some(16384);
            limits.max_alloc = Some(512 * 1024 * 1024);
            reader.limits(limits);
            let img = reader.decode().ok()?.thumbnail(256, 256).to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some((key, std::sync::Arc::new(ci)))
        })(),
    };
    // A cover that is not there (yet) is tried only a few times per song (players fill it in late).
    let art_tries = if art.is_some() { (key, 0) } else { (key, tried.saturating_add(1)) };
    Some(MediaInfo { app, title, artist, playing, timeline, art, art_tries })
}
#[cfg(not(windows))]
fn read_media(_previous: &[MediaInfo]) -> Vec<MediaInfo> {
    Vec::new()
}

/// When a media widget last asked for news (the helper sleeps once nobody has asked for 10 s).
static MEDIA_ASKED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
/// Wakes the media helper (a widget showed again, or a button was pressed).
static MEDIA_WAKE: (std::sync::Mutex<bool>, std::sync::Condvar) = (std::sync::Mutex::new(false), std::sync::Condvar::new());

/// One long-lived helper thread reads what's playing every 2 s while a media widget shows, using
/// one media manager for its whole life; with no widget showing it sleeps without waking.
fn media_helper() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let every = if crate::leak_test("media") { Duration::from_millis(100) } else { Duration::from_secs(2) };
    let mut last_media: Option<std::time::Instant> = None;
    loop {
        let wanted = MEDIA_ASKED.lock().ok().and_then(|g| *g).map(|t| t.elapsed() < Duration::from_secs(10)).unwrap_or(false);
        if wanted {
            // A wake-up caused by a volume command only needs the audio part, not the whole
            // media reading.
            if last_media.map(|t| t.elapsed() >= every.mul_f32(0.9)).unwrap_or(true) {
                let prev = MEDIA.lock().ok().and_then(|g| g.clone()).map(|(_, m)| m).unwrap_or_default();
                let info = std::panic::catch_unwind(|| read_media(&prev)).unwrap_or_default();
                if let Ok(mut g) = MEDIA.lock() {
                    *g = Some((std::time::Instant::now(), info));
                }
                last_media = Some(std::time::Instant::now());
                let _ = std::panic::catch_unwind(crate::audio::tick);
                #[cfg(windows)]
                crate::runloop::wake_after(Duration::ZERO);
            } else if std::panic::catch_unwind(crate::audio::tick).unwrap_or(false) {
                #[cfg(windows)]
                crate::runloop::wake_after(Duration::ZERO);
            }
        }
        // Sleep: `every` while wanted, otherwise until a widget asks again.
        let (m, c) = &MEDIA_WAKE;
        let g = m.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = if wanted {
            c.wait_timeout_while(g, every, |w| !*w).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0)
        } else {
            c.wait_while(g, |w| !*w).unwrap_or_else(|e| e.into_inner())
        };
        *g = false;
    }
}

fn refresh_media(force: bool) {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let first_ask = MEDIA_ASKED.lock().ok().map(|mut g| {
        let idle = g.map(|t| t.elapsed() >= Duration::from_secs(10)).unwrap_or(true);
        *g = Some(std::time::Instant::now());
        idle
    });
    if !STARTED.swap(true, std::sync::atomic::Ordering::SeqCst)
        && std::thread::Builder::new().name("media-status".into()).spawn(media_helper).is_err()
    {
        STARTED.store(false, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    // Wake the helper if it was asleep (no widget showed) or a fresh reading is wanted now.
    if force || first_ask.unwrap_or(false) {
        let (m, c) = &MEDIA_WAKE;
        if let Ok(mut w) = m.lock() {
            *w = true;
            c.notify_one();
        }
    }
}

/// Play/pause, next or previous, on a helper thread (the player answers when it likes).
fn media_command(which: u8, app: String) {
    let _ = std::thread::Builder::new().name("media-command".into()).spawn(move || {
        #[cfg(windows)]
        if let Some(s) = media_sessions().into_iter().find(|s| s.SourceAppUserModelId().map(|h| h.to_string() == app).unwrap_or(false)) {
            let r = match which {
                0 => s.TrySkipPreviousAsync(),
                1 => s.TryTogglePlayPauseAsync(),
                _ => s.TrySkipNextAsync(),
            };
            if let Ok(op) = r {
                let _ = op.get();
            }
        }
        std::thread::sleep(Duration::from_millis(300));
        if let Ok(mut g) = MEDIA.lock() {
            if let Some((t, _)) = g.as_mut() {
                *t = std::time::Instant::now() - Duration::from_secs(10); // read again now
            }
        }
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    });
}

/// A friendly app name from Windows' id for the player: "Spotify.exe" -> "Spotify",
/// "AppleInc.AppleMusicWin_nzyj…!App" -> "Apple Music", "Microsoft.ZuneMusic_…!Microsoft.ZuneMusic"
/// -> "Media Player". Browsers report a code: "Browser".
fn app_label(id: &str) -> String {
    let lower = id.to_lowercase();
    for (k, v) in [("zunemusic", "Media Player"), ("spotify", "Spotify"), ("chrome", "Chrome"), ("msedge", "Edge"), ("firefox", "Firefox"), ("vlc", "VLC"), ("applemusic", "Apple Music")] {
        if lower.contains(k) {
            return v.to_string();
        }
    }
    // Packaged app: the package name, before "_" and "!", after the publisher ("Publisher.Name").
    let pkg = id.split('!').next().unwrap_or(id);
    let pkg = pkg.split('_').next().unwrap_or(pkg);
    let base = pkg.rsplit(['\\', '/']).next().unwrap_or(pkg);
    let base = base.trim_end_matches(".exe").trim_end_matches(".EXE");
    let base = base.rsplit('.').next().unwrap_or(base);
    if base.is_empty() || (base.len() > 14 && base.chars().all(|c| c.is_ascii_hexdigit())) {
        return t("Browser").into(); // Chrome / Edge sometimes report a code instead of a name
    }
    let base = base.strip_suffix("Win").unwrap_or(base);
    // "AppleMusic" -> "Apple Music"
    let mut out = String::new();
    for (i, c) in base.chars().enumerate() {
        if i > 0 && c.is_uppercase() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

struct Media;

impl DeskWidget for Media {
    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut app = data.get("volume_scope").and_then(|v| v.as_str()) != Some("system");
        let mut changed = false;
        changed |= look_settings(ui, data, true);
        ui.label(t("Volume slider controls:"));
        changed |= ui.radio_value(&mut app, true, t("The playing app")).changed();
        changed |= ui.radio_value(&mut app, false, t("The whole PC")).changed();
        if changed {
            data["volume_scope"] = json!(if app { "app" } else { "system" });
        }
        changed
    }

    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        refresh_media(false);
        let sc = text_scale(data);
        let fill_col = widget_accent(data, crate::ink::gray(230));
        let all: Vec<MediaInfo> = MEDIA.lock().ok().and_then(|g| g.as_ref().map(|(_, m)| m.clone())).unwrap_or_default();
        // Nothing playing: an empty box (it fills again when music starts).
        if all.is_empty() {
            return WidgetOutput { changed: false, repaint_after: Some(if crate::leak_test("media") { Duration::from_millis(100) } else { Duration::from_secs(3) }) };
        }
        // Several players: the one chosen with the dots (by its app), else Windows' current one.
        let sid = ui.make_persistent_id("media-player");
        let chosen: Option<String> = ui.ctx().data(|d| d.get_temp(sid));
        let idx = chosen.and_then(|c| all.iter().position(|m| m.app == c)).unwrap_or(0);
        let m = all[idx].clone();
        // Volume slider: the playing app's own volume (default) or the whole PC's.
        let app_scope = data.get("volume_scope").and_then(|v| v.as_str()) != Some("system");
        if crate::audio::set_target(app_scope.then_some(m.app.as_str())) {
            media_wake();
        }
        let mut full = ui.max_rect();
        if all.len() > 1 {
            // The dots, one per player, at the bottom.
            let gap = 14.0;
            let y = full.max.y - 6.0;
            let n = all.len();
            for (i, p) in all.iter().enumerate() {
                let c = Pos2::new(full.center().x + (i as f32 - (n as f32 - 1.0) / 2.0) * gap, y);
                let r = egui::Rect::from_center_size(c, egui::vec2(gap, 12.0));
                let resp = ui.interact(r, ui.id().with(("media-dot", i)), Sense::click()).on_hover_text(format!("{} — {}", app_label(&p.app), p.title));
                if resp.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(sid, p.app.clone()));
                    ui.ctx().request_repaint();
                }
                let alpha = if i == idx { 235 } else if resp.hovered() { 160 } else { 90 };
                ui.painter().circle_filled(c, if i == idx { 3.5 } else { 3.0 }, crate::ink::white_alpha(alpha));
            }
            full.max.y -= 12.0;
        }
        let side = (full.height() - 8.0).min(full.width() * 0.42).max(32.0);
        let art_rect = egui::Rect::from_min_size(Pos2::new(full.min.x, full.center().y - side / 2.0), egui::vec2(side, side));
        // The cover with rounded corners: one texture per widget, replaced when the song changes.
        let tid = ui.make_persistent_id("media-art");
        match &m.art {
            Some((key, img)) => {
                let held: Option<(u64, egui::TextureHandle)> = ui.ctx().data(|d| d.get_temp(tid));
                let tex = match held.filter(|(k, _)| k == key) {
                    Some((_, t)) => t,
                    None => {
                        let t = ui.ctx().load_texture("media-art", (**img).clone(), egui::TextureOptions::LINEAR);
                        ui.ctx().data_mut(|d| d.insert_temp(tid, (*key, t.clone())));
                        t
                    }
                };
                egui::Image::new((tex.id(), art_rect.size())).corner_radius(8).paint_at(ui, art_rect);
            }
            None => {
                ui.ctx().data_mut(|d| d.remove::<(u64, egui::TextureHandle)>(tid));
                ui.painter().rect_filled(art_rect, 8.0, crate::ink::white_alpha(18));
                ui.painter().text(art_rect.center(), egui::Align2::CENTER_CENTER, "\u{E8D6}", egui::FontId::proportional(side * 0.4), crate::ink::gray(170));
            }
        }
        // Right side: app, title, artist, controls, progress; centred vertically.
        let x0 = art_rect.max.x + 14.0;
        let w = (full.max.x - x0 - 4.0).max(40.0);
        let block_h = 15.0 * sc + 22.0 * sc + if m.artist.is_empty() { 0.0 } else { 19.0 * sc } + 44.0 + if m.timeline.is_some() { 22.0 * sc.max(1.0) } else { 0.0 };
        let mut y = (full.center().y - block_h / 2.0).max(full.min.y);
        let p = ui.painter().with_clip_rect(egui::Rect::from_min_max(Pos2::new(x0, full.min.y), full.max));
        let line = |p: &egui::Painter, y: f32, text: &str, size: f32, color: Color32| {
            let g = p.layout_no_wrap(text.to_string(), egui::FontId::proportional(size), color);
            p.galley(Pos2::new(x0, y), g, color);
        };
        line(&p, y, &app_label(&m.app).to_uppercase(), 10.5 * sc, crate::ink::gray(150));
        y += 15.0 * sc;
        line(&p, y, if m.title.is_empty() { t("(no title)") } else { &m.title }, 16.0 * sc, crate::ink::strong());
        y += 22.0 * sc;
        if !m.artist.is_empty() {
            line(&p, y, &m.artist, 13.0 * sc, crate::ink::gray(200));
            y += 19.0 * sc;
        }
        // Controls: previous, a round play/pause button, next.
        let cy = y + 22.0;
        let mid = Pos2::new(x0 + 58.0, cy);
        let button = |ui: &mut Ui, c: Pos2, r: f32, idn: &str| -> egui::Response {
            ui.interact(egui::Rect::from_center_size(c, egui::vec2(r * 2.0, r * 2.0)), ui.id().with(("media", idn)), Sense::click())
        };
        let prev = button(ui, Pos2::new(mid.x - 44.0, cy), 15.0, "prev").on_hover_text(t("Previous"));
        let play = button(ui, mid, 19.0, "play").on_hover_text(if m.playing { t("Pause") } else { t("Play") });
        let next = button(ui, Pos2::new(mid.x + 44.0, cy), 15.0, "next").on_hover_text(t("Next"));
        let pa = ui.painter();
        let dim = |r: &egui::Response| if r.hovered() { crate::ink::strong() } else { crate::ink::gray(210) };
        pa.text(Pos2::new(mid.x - 44.0, cy), egui::Align2::CENTER_CENTER, "\u{E892}", egui::FontId::proportional(17.0), dim(&prev));
        pa.text(Pos2::new(mid.x + 44.0, cy), egui::Align2::CENTER_CENTER, "\u{E893}", egui::FontId::proportional(17.0), dim(&next));
        pa.circle_filled(mid, if play.hovered() { 19.0 } else { 18.0 }, crate::ink::strong());
        pa.text(mid + egui::vec2(if m.playing { 0.0 } else { 1.5 }, 0.0), egui::Align2::CENTER_CENTER, if m.playing { "\u{E769}" } else { "\u{E768}" }, egui::FontId::proportional(16.0), if crate::ink::is_dark() { Color32::WHITE } else { Color32::from_rgb(20, 20, 24) });
        if prev.clicked() {
            media_command(0, m.app.clone());
        }
        if play.clicked() {
            media_command(1, m.app.clone());
        }
        if next.clicked() {
            media_command(2, m.app.clone());
        }
        y += 44.0;
        let mut repaint = Duration::from_secs(2);
        // Volume (right end of the buttons row), only while the mouse is over the widget.
        if ui.rect_contains_pointer(ui.max_rect()) {
            if let Some(vol) = crate::audio::current() {
                media_volume_controls(ui, cy, mid.x + 44.0 + 15.0 + 18.0, x0 + w, &vol, app_scope.then(|| app_label(&m.app)));
                repaint = Duration::from_secs(1);
            }
        }
        // Progress: where in the song, moving on by itself while playing; click or drag to seek.
        if let Some((pos, end, read_at)) = m.timeline {
            let seek_id = ui.make_persistent_id("media-seek");
            let over: Option<(String, f64, std::time::Instant)> = ui.ctx().data(|d| d.get_temp(seek_id));
            let now = match over.filter(|(a, _, t)| *a == m.app && t.elapsed() < Duration::from_millis(2500)) {
                Some((_, p, t)) => if m.playing { p + t.elapsed().as_secs_f64() } else { p },
                None => if m.playing { pos + read_at.elapsed().as_secs_f64() } else { pos },
            };
            let now = now.min(end);
            let hit = egui::Rect::from_min_size(Pos2::new(x0, y), egui::vec2(w, 12.0));
            let resp = ui.interact(hit, ui.id().with("media-seek-bar"), Sense::click_and_drag());
            let bar = egui::Rect::from_min_size(Pos2::new(x0, y + 4.0), egui::vec2(w, 4.0));
            let mut shown = now;
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.dragged() || resp.clicked() {
                if let Some(pp) = ui.input(|i| i.pointer.interact_pos()) {
                    shown = (((pp.x - bar.min.x) / bar.width().max(1.0)).clamp(0.0, 1.0) as f64) * end;
                }
            }
            if resp.drag_stopped() || resp.clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(seek_id, (m.app.clone(), shown, std::time::Instant::now())));
                media_seek(m.app.clone(), shown);
            }
            let pa = ui.painter();
            pa.rect_filled(bar, 2.0, crate::ink::white_alpha(40));
            let mut done = bar;
            let frac = (shown / end).clamp(0.0, 1.0) as f32;
            done.set_width(bar.width() * frac);
            pa.rect_filled(done, 2.0, fill_col);
            if resp.hovered() || resp.dragged() {
                pa.circle_filled(Pos2::new(bar.min.x + bar.width() * frac, bar.center().y), 5.5, crate::ink::strong());
            }
            pa.text(Pos2::new(x0, y + 10.0), egui::Align2::LEFT_TOP, mmss(shown), egui::FontId::proportional(10.5 * sc), crate::ink::gray(160));
            pa.text(Pos2::new(x0 + w, y + 10.0), egui::Align2::RIGHT_TOP, mmss(end), egui::FontId::proportional(10.5 * sc), crate::ink::gray(160));
            if m.playing {
                repaint = Duration::from_secs(1); // the seconds move on
            }
        }
        if crate::leak_test("media") {
            repaint = Duration::from_millis(100);
        }
        WidgetOutput { changed: false, repaint_after: Some(repaint) }
    }
}

/// Wakes the media helper now (a volume command is waiting for it).
pub(crate) fn media_wake() {
    let (m, c) = &MEDIA_WAKE;
    if let Ok(mut w) = m.lock() {
        *w = true;
        c.notify_one();
    }
}


// ---- Bluetooth device batteries (Laptop widget) -------------------------------------------------

/// Last reading of connected Bluetooth devices (name, battery) and when: read at most once a
/// minute, on the laptop Poller thread.
#[cfg(windows)]
static BT_DEVICES: std::sync::Mutex<Option<(std::time::Instant, Vec<(String, Option<u8>)>)>> = std::sync::Mutex::new(None);

#[cfg(windows)]
fn bt_devices_cached() -> Vec<(String, Option<u8>)> {
    let stale = BT_DEVICES.lock().ok().map(|g| g.as_ref().map(|(t, _)| t.elapsed() >= Duration::from_secs(60)).unwrap_or(true)).unwrap_or(false);
    if stale {
        let rows = std::panic::catch_unwind(read_bt_devices).unwrap_or_default();
        if let Ok(mut g) = BT_DEVICES.lock() {
            *g = Some((std::time::Instant::now(), rows));
        }
    }
    BT_DEVICES.lock().ok().and_then(|g| g.as_ref().map(|(_, r)| r.clone())).unwrap_or_default()
}
#[cfg(not(windows))]
fn bt_devices_cached() -> Vec<(String, Option<u8>)> {
    Vec::new()
}

fn bt_device_icon(name: &str) -> char {
    let n = name.to_lowercase();
    if ["mouse", "mx master", "mx anywhere", "trackpad"].iter().any(|k| n.contains(k)) {
        '\u{E962}'
    } else if n.contains("keyboard") || n.contains("keys") || n.contains("teclado") {
        '\u{E765}'
    } else if ["head", "buds", "airpods", "wh-", "wf-", "earphone", "pods", "auricular"].iter().any(|k| n.contains(k)) {
        '\u{E7F6}'
    } else {
        '\u{E702}'
    }
}

/// Moves the song to `secs` on a helper thread (the player answers when it likes).
fn media_seek(app: String, secs: f64) {
    let _ = std::thread::Builder::new().name("media-seek".into()).spawn(move || {
        #[cfg(windows)]
        if let Some(s) = media_sessions().into_iter().find(|s| s.SourceAppUserModelId().map(|h| h.to_string() == app).unwrap_or(false)) {
            if let Ok(op) = s.TryChangePlaybackPositionAsync((secs.max(0.0) * 1e7) as i64) {
                let _ = op.get();
            }
        }
        std::thread::sleep(Duration::from_millis(400));
        if let Ok(mut g) = MEDIA.lock() {
            if let Some((t, _)) = g.as_mut() {
                *t = std::time::Instant::now() - Duration::from_secs(10);
            }
        }
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    });
}

/// Speaker (click = mute) and a short slider (drag/click, wheel +-2 %) at the right end of the
/// buttons row, between `x_min` and `x_max`. Too narrow: only the speaker. No percentage text
/// (tooltip). COM work happens on the media helper; this only reads and leaves commands.
fn media_volume_controls(ui: &mut Ui, cy: f32, x_min: f32, x_max: f32, vol: &crate::audio::Volume, app_name: Option<String>) {
    // Own volume of the playing app when it was found among the audio sessions, else the PC's.
    let use_app = app_name.is_some() && vol.app_matched;
    let (cur_level, cur_mute) = if use_app { (vol.app_level, vol.app_mute) } else { (vol.level, vol.muted) };
    let room = x_max - x_min;
    if room < 22.0 {
        return;
    }
    // The slider takes the room there is (up to 70 px), down to 34 px; below that, only the icon.
    let slider_w = (room - 22.0 - 6.0).min(70.0);
    let with_slider = slider_w >= 34.0;
    let spk_c = if with_slider { Pos2::new(x_max - slider_w - 6.0 - 11.0, cy) } else { Pos2::new(x_max - 11.0, cy) };
    let spk = egui::Rect::from_center_size(spk_c, egui::vec2(22.0, 22.0));
    let track = egui::Rect::from_min_max(Pos2::new(x_max - slider_w, cy - 8.0), Pos2::new(x_max, cy + 8.0));
    let pct = (cur_level * 100.0).round() as u32;
    let tip = match (&app_name, use_app) {
        (Some(n), true) => tf("{} volume {} %", &[n, &pct]),
        _ => tf("Volume {} %", &[&pct]),
    };
    let spk_resp = ui.interact(spk, ui.id().with("media-mute"), Sense::click()).on_hover_text(if cur_mute { t("Unmute") } else { t("Mute") });
    let mut level = cur_level;
    let scroll = ui.input(|i| i.raw_scroll_delta.y);
    let step = |hover: bool, level: &mut f32| {
        if hover && scroll != 0.0 {
            *level = (*level + 0.02 * scroll.signum()).clamp(0.0, 1.0);
        }
    };
    step(spk_resp.hovered(), &mut level);
    let spk_col = if spk_resp.hovered() { crate::ink::strong() } else { crate::ink::gray(215) };
    ui.painter().text(spk.center(), egui::Align2::CENTER_CENTER, if cur_mute || cur_level <= 0.0 { "\u{E74F}" } else { "\u{E767}" }, egui::FontId::proportional(15.0), spk_col);
    if spk_resp.clicked() {
        if use_app { crate::audio::set_app_mute(!cur_mute); } else { crate::audio::set_mute(!cur_mute); }
        media_wake();
    }
    if with_slider {
        let resp = ui.interact(track, ui.id().with("media-vol"), Sense::click_and_drag()).on_hover_text(tip);
        if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                level = ((p.x - track.min.x) / track.width().max(1.0)).clamp(0.0, 1.0);
            }
        }
        step(resp.hovered(), &mut level);
        let bar = egui::Rect::from_center_size(track.center(), egui::vec2(track.width(), 4.0));
        let p = ui.painter();
        p.rect_filled(bar, 2.0, crate::ink::white_alpha(40));
        let mut done = bar;
        done.set_width(bar.width() * level);
        p.rect_filled(done, 2.0, if cur_mute { crate::ink::gray(120) } else { crate::ink::gray(230) });
        p.circle_filled(Pos2::new(bar.min.x + bar.width() * level, bar.center().y), if resp.hovered() || resp.dragged() { 6.0 } else { 5.0 }, crate::ink::strong());
    } else {
        spk_resp.on_hover_text(tip);
    }
    if (level - cur_level).abs() > 0.0005 {
        if use_app {
            crate::audio::set_app_level(level);
            if cur_mute && level > cur_level {
                crate::audio::set_app_mute(false);
            }
        } else {
            crate::audio::set_level(level);
            if cur_mute && level > cur_level {
                crate::audio::set_mute(false);
            }
        }
        media_wake();
    }
}


/// The connection the PC uses for the internet, for the system monitor: its name as Windows shows
/// it ("Wi-Fi", "Ethernet"), the PC's address on the local network, and, only when the person
/// turned it on, the address the internet sees (asked from api.ipify.org now and then).
#[derive(Clone, Default)]
struct NetInfo {
    name: String,
    local: String,
    public: Option<String>,
    /// When the public address was last asked for, and for which local address.
    public_at: Option<(std::time::Instant, String)>,
}

static NETINFO: std::sync::Mutex<Option<NetInfo>> = std::sync::Mutex::new(None);
/// Reads the connection every 30 s on one long-lived thread while a system monitor shows it.
static NETINFO_POLL: Poller = Poller::new();
/// A shown system monitor wants the internet address (its setting is on).
static PUBLIC_IP_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Windows' IPv4 adapter list as a raw buffer (8-byte aligned) to walk as `IP_ADAPTER_ADDRESSES_LH`
/// records; None when it can't be read. Shared by `read_local_address` and `read_addresses`.
#[cfg(windows)]
fn adapters_buffer(flags: windows::Win32::NetworkManagement::IpHelper::GET_ADAPTERS_ADDRESSES_FLAGS) -> Option<Vec<u64>> {
    use windows::Win32::NetworkManagement::IpHelper::{GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
    use windows::Win32::Networking::WinSock::AF_INET;
    let mut size: u32 = 16 * 1024;
    for _ in 0..3 {
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let r = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut size) };
        if r == 0 {
            return Some(buf);
        }
        if r != 111 {
            return None; // not ERROR_BUFFER_OVERFLOW: give up
        }
    }
    None
}

/// The adapter that has a gateway (the one used for the internet): its name and IPv4 address.
/// Read from Windows' adapter list only (no Wi-Fi calls, which would need location permission).
#[cfg(windows)]
fn read_local_address() -> Option<(String, String)> {
    use windows::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let buf = adapters_buffer(flags)?;
    unsafe {
        let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !a.is_null() {
            let ad = &*a;
            // Up, not loopback (24), and with a gateway: the way to the internet.
            if ad.OperStatus == IfOperStatusUp && ad.IfType != 24 && !ad.FirstGatewayAddress.is_null() {
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let sa = (*u).Address.lpSockaddr;
                    if !sa.is_null() && (*sa).sa_family == AF_INET {
                        let sin = &*(sa as *const SOCKADDR_IN);
                        let b = sin.sin_addr.S_un.S_un_b;
                        let ip = format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4);
                        let name = ad.FriendlyName.to_string().unwrap_or_default();
                        return Some((name, ip));
                    }
                    u = (*u).Next;
                }
            }
            a = ad.Next;
        }
    }
    None
}
#[cfg(not(windows))]
fn read_local_address() -> Option<(String, String)> {
    None
}

/// The poller's job: the local connection every time; the internet address (when wanted) at
/// most every 30 minutes, or right away after the local address changed (another network).
fn read_netinfo() {
    let (name, local) = read_local_address().unwrap_or_default();
    // The Wi-Fi network's name, only when asked for (it needs the Location permission).
    let wifi = if WIFI_NAME_WANTED.load(std::sync::atomic::Ordering::Relaxed) { Some(read_wifi_name()) } else { None };
    if let Ok(mut g) = WIFI_NAME.lock() {
        *g = wifi;
    }
    let prev = NETINFO.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    let mut info = NetInfo { name, local: local.clone(), public: prev.public.clone(), public_at: prev.public_at.clone() };
    let want = PUBLIC_IP_WANTED.load(std::sync::atomic::Ordering::Relaxed);
    if !want || local.is_empty() {
        info.public = None;
        info.public_at = None;
    } else {
        let due = match &prev.public_at {
            // A failed lookup (no address kept) is tried again after 5 minutes, not 30.
            Some((at, for_local)) => *for_local != local || at.elapsed() >= Duration::from_secs(if prev.public.is_some() { 30 * 60 } else { 5 * 60 }),
            None => true,
        };
        if due {
            let got = crate::net::get_text("https://api.ipify.org").ok().map(|s| s.trim().to_string()).filter(|s| s.len() <= 45 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '.' || c == ':'));
            info.public = got;
            info.public_at = Some((std::time::Instant::now(), local));
        }
    }
    if let Ok(mut g) = NETINFO.lock() {
        *g = Some(info);
    }
}

/// The "Wi-Fi · 192.168.1.20" line (and the internet address, when on) under the network speed.
fn netinfo_rows(ui: &mut Ui, sc: f32, show_public: bool, show_wifi: bool) {
    PUBLIC_IP_WANTED.store(show_public, std::sync::atomic::Ordering::Relaxed);
    WIFI_NAME_WANTED.store(show_wifi, std::sync::atomic::Ordering::Relaxed);
    NETINFO_POLL.ask("network-info", Duration::from_secs(30), read_netinfo);
    let Some(info) = NETINFO.lock().ok().and_then(|g| g.clone()) else { return };
    let col = crate::ink::gray(190);
    if info.local.is_empty() {
        ui.label(egui::RichText::new(t("Not connected")).size(12.0 * sc).color(col));
        return;
    }
    // "Wi-Fi · MyNetwork · 192.168.1.20" when the Wi-Fi name is shown.
    let wifi = if show_wifi { WIFI_NAME.lock().ok().and_then(|g| g.clone()) } else { None };
    match wifi {
        Some(WifiName::Name(n)) => {
            ui.label(egui::RichText::new(format!("{} · {n} · {}", info.name, info.local)).size(12.0 * sc).color(col));
        }
        Some(WifiName::NeedsLocation) => {
            ui.label(egui::RichText::new(format!("{} · {}", info.name, info.local)).size(12.0 * sc).color(col));
            ui.label(egui::RichText::new(t("Wi-Fi name: turn on Location for DesktopShepherd in Windows Settings")).size(11.0 * sc).color(crate::ink::gray(160)));
        }
        _ => {
    ui.label(egui::RichText::new(format!("{} · {}", info.name, info.local)).size(12.0 * sc).color(col));
        }
    }
    if show_public {
        let shown = info.public.unwrap_or_else(|| t("…").to_string());
        ui.label(egui::RichText::new(tf("Internet address: {}", &[&shown])).size(12.0 * sc).color(col));
    }
}

/// A shown system monitor wants the Wi-Fi network's name (its setting is on).
static WIFI_NAME_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What reading the Wi-Fi name gave: the name, "no permission" (Windows' Location setting is off
/// for this app), or nothing (not on Wi-Fi).
#[derive(Clone, PartialEq)]
enum WifiName {
    Name(String),
    NeedsLocation,
    None,
}

/// The connected Wi-Fi network's name. Windows 11 allows this only with the Location permission
/// (the app never reads the location itself and keeps nothing). The handle to Windows' Wi-Fi
/// service is opened once on the poller's thread and kept (not one per reading).
#[cfg(windows)]
fn read_wifi_name() -> WifiName {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::WiFi::{
        wlan_interface_state_connected, wlan_intf_opcode_current_connection, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface, WLAN_CONNECTION_ATTRIBUTES,
        WLAN_INTERFACE_INFO_LIST,
    };
    thread_local! {
        static HANDLE_KEPT: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }
    unsafe {
        let mut h = HANDLE(HANDLE_KEPT.with(|c| c.get()) as *mut _);
        if h.0.is_null() {
            let mut version = 0u32;
            if WlanOpenHandle(2, None, &mut version, &mut h) != 0 || h.0.is_null() {
                return WifiName::None; // no Wi-Fi service (a PC without Wi-Fi)
            }
            HANDLE_KEPT.with(|c| c.set(h.0 as isize));
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) != 0 || list.is_null() {
            return WifiName::None;
        }
        let mut out = WifiName::None;
        let n = (*list).dwNumberOfItems as usize;
        let items = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n);
        for it in items.iter().filter(|i| i.isState == wlan_interface_state_connected) {
            let mut size = 0u32;
            let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
            let r = WlanQueryInterface(h, &it.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
            if r == 5 {
                out = WifiName::NeedsLocation; // ERROR_ACCESS_DENIED: Location is off for this app
                break;
            }
            if r == 0 && !data.is_null() {
                let attrs = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                let ssid = &attrs.wlanAssociationAttributes.dot11Ssid;
                let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
                let name = String::from_utf8_lossy(&ssid.ucSSID[..len]).to_string();
                WlanFreeMemory(data);
                if !name.is_empty() {
                    out = WifiName::Name(name);
                    break;
                }
            }
        }
        WlanFreeMemory(list as *const _);
        out
    }
}
#[cfg(not(windows))]
fn read_wifi_name() -> WifiName {
    WifiName::None
}

static WIFI_NAME: std::sync::Mutex<Option<WifiName>> = std::sync::Mutex::new(None);

#[cfg(test)]
mod netinfo_probe {
    /// Prints this PC's connection as the widgets would show it. Run by hand.
    #[test]
    #[ignore]
    fn show_local_connection() {
        println!("connection: {:?}", super::read_local_address());
        println!("name: {} | windows: {} | running for: {}", super::computer_name(), super::windows_version(), super::uptime_text());
        println!("bluetooth devices: {:?}", super::read_bt_devices());
        println!("addresses: {:?}", super::read_addresses());
    }
}

/// Connected Bluetooth devices, classic and Low Energy (controllers, mice, keyboards, headphones),
/// with their battery when they report one (as Settings > Bluetooth & devices shows it). Both come
/// from Windows' device list: the battery property and "connected" live on each device. Any error
/// gives no rows. Read on the laptop Poller thread, at most every 5 minutes for batteries.
#[cfg(windows)]
fn read_bt_devices() -> Vec<(String, Option<u8>)> {
    use windows::core::{Interface, HSTRING};
    use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
    use windows::Foundation::Collections::IIterable;
    use windows::Foundation::IReference;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2"; // DEVPKEY_Bluetooth_Battery
    const CONNECTED: &str = "{83DA6326-97A6-4088-9453-A1923F573B29} 15"; // DEVPKEY_Device_IsConnected
    thread_local! {
        /// COM is started once for this thread; the list of requested properties is kept too.
        static READY: std::cell::RefCell<Option<IIterable<HSTRING>>> = const { std::cell::RefCell::new(None) };
    }
    let props = READY.with(|r| {
        let mut r = r.borrow_mut();
        if r.is_none() {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            // The device values to ask for, as a WinRT list.
            *r = IIterable::<HSTRING>::try_from(vec![HSTRING::from(BATTERY), HSTRING::from(CONNECTED)]).ok();
        }
        r.clone()
    });
    let Some(props) = props else { return Vec::new() };
    let (battery_key, connected_key) = (HSTRING::from(BATTERY), HSTRING::from(CONNECTED));
    // Bluetooth devices in the device tree: classic ones (BTHENUM\...) and Low Energy ones (BTHLE\...).
    // (AQS doesn't take the backslash here: the prefixes are matched loosely, then checked below.)
    let filter = HSTRING::from("System.Devices.DeviceInstanceId:~<\"BTHLE\" OR System.Devices.DeviceInstanceId:~<\"BTHENUM\"");
    let Ok(op) = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&filter, &props, DeviceInformationKind::Device) else { return Vec::new() };
    let Ok(list) = op.get() else { return Vec::new() };
    let mut rows: Vec<(String, Option<u8>)> = Vec::new();
    for d in list {
        // The device itself ("BTHLE\Dev_…", "BTHENUM\…"), not the parts Windows lists under a Low
        // Energy device ("BTHLEDevice\…": "GATT compliant HID device" and the like).
        let id = d.Id().map(|i| i.to_string().to_uppercase()).unwrap_or_default();
        if !(id.starts_with("BTHLE\\DEV_") || id.starts_with("BTHENUM\\")) {
            continue;
        }
        let Ok(map) = d.Properties() else { continue };
        let connected = map.Lookup(&connected_key).ok().and_then(|v| v.cast::<IReference<bool>>().ok()).and_then(|r| r.Value().ok()).unwrap_or(false);
        if !connected {
            continue;
        }
        let battery = map.Lookup(&battery_key).ok().and_then(|v| v.cast::<IReference<u8>>().ok()).and_then(|r| r.Value().ok()).filter(|p| *p <= 100);
        let name = d.Name().map(|n| n.to_string()).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        // One device can have several entries (a headset's audio parts): keep one, with a battery if any has it.
        match rows.iter_mut().find(|(n, _)| *n == name) {
            Some(row) => {
                if row.1.is_none() {
                    row.1 = battery;
                }
            }
            None => rows.push((name, battery)),
        }
        if rows.len() >= 12 {
            break;
        }
    }
    rows
}


/// Every network the computer is connected to now: (its name as Windows shows it, its IPv4
/// address, Wi-Fi). Real adapters only (cable and Wi-Fi), not virtual ones (VPN tunnels, Hyper-V
/// switches, WSL), and not self-assigned addresses (169.254…: no network answered).
#[cfg(windows)]
fn read_addresses() -> Vec<(String, String, bool)> {
    use windows::Win32::NetworkManagement::IpHelper::{GetIfEntry2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut out = Vec::new();
    let Some(buf) = adapters_buffer(flags) else { return out };
    unsafe {
        let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !a.is_null() {
            let ad = &*a;
            // Cable (6) or Wi-Fi (71), up, and a hardware adapter that isn't an end point (the same
            // test the network speed uses, so virtual switches and tunnels are left out).
            let mut row = MIB_IF_ROW2 { InterfaceLuid: ad.Luid, ..Default::default() };
            let hardware = GetIfEntry2(&mut row).is_ok() && {
                let f = row.InterfaceAndOperStatusFlags._bitfield;
                f & 1 != 0 && f & 0x80 == 0
            };
            if ad.OperStatus == IfOperStatusUp && (ad.IfType == 6 || ad.IfType == 71) && hardware {
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let sa = (*u).Address.lpSockaddr;
                    if !sa.is_null() && (*sa).sa_family == AF_INET {
                        let b = (*(sa as *const SOCKADDR_IN)).sin_addr.S_un.S_un_b;
                        if !(b.s_b1 == 169 && b.s_b2 == 254) {
                            let ip = format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4);
                            out.push((ad.FriendlyName.to_string().unwrap_or_default(), ip, ad.IfType == 71));
                            break;
                        }
                    }
                    u = (*u).Next;
                }
            }
            a = ad.Next;
            if out.len() >= 6 {
                break;
            }
        }
    }
    out
}
#[cfg(not(windows))]
fn read_addresses() -> Vec<(String, String, bool)> {
    Vec::new()
}
