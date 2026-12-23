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
mod agenda_widget;
mod calendar;
mod clock;
mod computer;
mod links;
mod media;
mod netinfo;
mod note;
mod picture;
mod poller;
mod sketch;
mod sysmon;
mod todo;

#[cfg(windows)]
pub(crate) use links::{links_full, url_in_shortcut, web_address};
pub(crate) use agenda_widget::linked_calendars;
pub(crate) use media::media_wake;
pub(crate) use poller::Poller;
pub(crate) use todo::{put_back_tasks, take_removed_tasks, RemovedTasks};

use agenda_widget::Agenda;
use calendar::Calendar;
use clock::Clock;
use computer::Laptop;
use links::Links;
use media::Media;
use note::Note;
use picture::Picture;
use sketch::Sketch;
use sysmon::SysMon;
use todo::Todo;

#[derive(Default)]
pub struct WidgetOutput {
    /// The widget's saved data changed: save the layout.
    pub changed: bool,
    /// Ask to be drawn again after this long (a clock); `None` = only on input.
    pub repaint_after: Option<Duration>,
}

pub trait DeskWidget {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput;
    /// A new one is empty until something is chosen in its settings (a place, a link, a picture…):
    /// they open straight away.
    fn needs_setup(&self) -> bool {
        false
    }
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
    WidgetKind { id: "agenda", label: "Agenda", icon: '\u{E8BF}', default_size: [320.0, 300.0], make: || Box::new(Agenda) },
    WidgetKind { id: "picture", label: "Picture frame", icon: '\u{EB9F}', default_size: [320.0, 240.0], make: || Box::new(Picture) },
    WidgetKind { id: "links", label: "Links", icon: '\u{E71B}', default_size: [300.0, 280.0], make: || Box::new(Links) },
    // Drawn by the box itself (it needs the icon cache): see `recent_widget` in app.rs.
    WidgetKind { id: "recent", label: "Recent files", icon: '\u{E81C}', default_size: [300.0, 300.0], make: || Box::new(crate::recent::Recent) },
    // Drawn by the box itself (it needs the icon cache): see `shelf_widget` in src/app/shelf_ui.rs.
    WidgetKind { id: "shelf", label: "Shelf", icon: '\u{E838}', default_size: [300.0, 300.0], make: || Box::new(crate::shelf::Shelf) },
    WidgetKind { id: "countdown", label: "Countdown", icon: '\u{E7C1}', default_size: [260.0, 200.0], make: || Box::new(crate::countdown::Countdown) },
    WidgetKind { id: "quotes", label: "Stocks & currency", icon: '\u{E9D2}', default_size: [300.0, 240.0], make: || Box::new(crate::quotes::Quotes) },
    // Drawn by the box itself (it needs the desktop's icons): see `search_widget` in app.rs.
    WidgetKind { id: "search", label: "Search box", icon: '\u{E721}', default_size: [380.0, 280.0], make: || Box::new(Nothing) },
];


/// The options "Reset this page" puts back on a widget's own settings page, with what each is when
/// it was never set (null: it depends on Windows, or on other options). What the person made or
/// chose (tasks, links, places, symbols, dates, texts, pictures) is never in this list.
fn options(kind: &str) -> Vec<(&'static str, Value)> {
    let own = match kind {
        "clock" => vec![("h24", Value::Null), ("face", Value::Null), ("seconds", json!(false))],
        "note" => vec![("formatting", json!(true)), ("paper", json!(true))],
        "sysmon" => vec![
            ("cpu", json!(true)),
            ("mem", json!(true)),
            ("disks", json!(true)),
            ("net", json!(true)),
            ("bits", json!(false)),
            ("ip", json!(true)),
            ("wifi_name", json!(false)),
            ("public_ip", json!(false)),
        ],
        "laptop" => computer::COMPUTER_LINES.iter().map(|l| (l.0, json!(l.2))).collect(),
        "media" => vec![("volume_scope", json!("app"))],
        "weather" => vec![("fahrenheit", Value::Null), ("view", json!(""))],
        "timer" => vec![("pomodoro", json!(false)), ("work", json!(25)), ("short", json!(5)), ("long", json!(15)), ("presets", Value::Null)],
        "calendar" => vec![("sunday", Value::Null), ("weeks", json!(false))],
        "agenda" => vec![("days", json!(7))],
        "picture" => vec![("fill", json!(false)), ("interval", json!(5)), ("random", json!(false))],
        "links" => vec![("icons", json!(false))],
        "shelf" => vec![("out", json!("copy"))],
        "recent" => vec![("count", json!(10)), ("types", json!("")), ("folders", json!(true))],
        "countdown" => vec![("hours", json!(false)), ("nearest", json!(false))],
        "quotes" => vec![("pct", json!(true)), ("interval", json!(15))],
        _ => Vec::new(),
    };
    own.into_iter().chain([("accent", Value::Null), ("text_scale", json!(1.0))]).collect()
}

/// Whether "Reset this page" would change anything on the settings page of a widget.
pub fn options_changed(kind: &str, data: &Value) -> bool {
    options(kind).iter().any(|(key, usual)| data.get(*key).is_some_and(|v| v != usual))
}

/// "Reset this page" on the settings page of a widget.
pub fn reset_options(kind: &str, data: &mut Value) {
    let rounds = data.get("pomodoro").and_then(|v| v.as_bool()).unwrap_or(false);
    let Some(o) = data.as_object_mut() else { return };
    for (key, _) in options(kind) {
        o.remove(key);
    }
    match kind {
        // The round under way belonged to the Pomodoro.
        "timer" if rounds => {
            for key in ["round", "len", "end", "paused", "done", "done_at"] {
                o.remove(key);
            }
        }
        "picture" => picture::forget_pictures(),
        _ => {}
    }
}

#[cfg(test)]
mod reset_tests {
    use super::*;

    #[test]
    fn a_reset_puts_the_options_back_and_keeps_what_the_person_made() {
        let mut d = json!({ "symbols": [{ "s": "ORCL" }], "pct": false, "interval": 60, "text_scale": 1.3 });
        assert!(options_changed("quotes", &d));
        reset_options("quotes", &mut d);
        assert_eq!(d, json!({ "symbols": [{ "s": "ORCL" }] }));
        assert!(!options_changed("quotes", &d));
        // An option saved as it usually is has nothing to reset.
        assert!(!options_changed("picture", &json!({ "fill": false, "path": "a.png" })));
        assert!(options_changed("todo", &json!({ "items": [], "accent": "#112233" })));
        assert!(!options_changed("todo", &Value::Null));
    }

    #[test]
    fn a_reset_stops_a_pomodoro_but_not_a_plain_countdown() {
        let mut d = json!({ "pomodoro": true, "work": 50, "round": 3, "len": 1000, "end": 99, "paused": 0 });
        reset_options("timer", &mut d);
        assert_eq!(d, json!({}));
        let mut d = json!({ "len": 1000, "end": 99, "presets": [1, 2, 3] });
        reset_options("timer", &mut d);
        assert_eq!(d, json!({ "len": 1000, "end": 99 }));
    }

    #[test]
    fn a_reset_never_takes_what_the_person_made() {
        let made = ["items", "symbols", "places", "place", "lat", "lon", "shown", "zones", "urls", "calendars", "text", "strokes", "path", "folder", "mode"];
        for k in REGISTRY {
            assert!(options(k.id).iter().all(|(key, _)| !made.contains(key)), "{}", k.id);
        }
    }
}

/// The graphics device was reset: textures the widgets keep outside egui are made again.
pub fn textures_lost() {
    links::reset_textures();
}

/// The page dots every multi-view widget shares (agenda views, weather places, players): one dot per
/// page centred on `centre_x` at height `y`, the shown one bigger and brighter. Returns the page
/// clicked this frame. `base` keeps the click ids of different widgets apart; `names` are the tooltips.
pub fn page_dots(ui: &mut Ui, centre_x: f32, y: f32, shown: usize, names: &[String], base: egui::Id) -> Option<usize> {
    let gap = 14.0;
    let n = names.len();
    let mut clicked = None;
    for (i, name) in names.iter().enumerate() {
        let c = egui::Pos2::new(centre_x + (i as f32 - (n as f32 - 1.0) / 2.0) * gap, y);
        let r = egui::Rect::from_center_size(c, egui::vec2(gap, 14.0));
        let resp = ui.interact(r, base.with(i), Sense::click()).on_hover_text(name.as_str());
        if resp.clicked() {
            clicked = Some(i);
        }
        let alpha = if i == shown { 235 } else if resp.hovered() { 160 } else { 90 };
        ui.painter().circle_filled(c, if i == shown { 3.5 } else { 3.0 }, crate::ink::white_alpha(alpha));
    }
    clicked
}

/// A small line graph with a soft area under it, shared by the System monitor and Stocks.
/// `vals` are 0..1 (0 = bottom); drawn right-aligned, at most `slots` points wide.
pub fn sparkline(p: &egui::Painter, r: egui::Rect, vals: &[f32], slots: usize, col: Color32) {
    if vals.len() < 2 {
        return;
    }
    let step = r.width() / (slots.max(2) - 1) as f32;
    let x0 = r.max.x - step * (vals.len() - 1) as f32;
    let pts: Vec<Pos2> = vals.iter().enumerate().map(|(i, v)| Pos2::new(x0 + i as f32 * step, r.max.y - 2.0 - v.clamp(0.0, 1.0) * (r.height() - 4.0))).collect();
    // The area: one quad per segment, faded to nothing at the bottom.
    let [cr, cg, cb, _] = col.to_srgba_unmultiplied();
    let top = Color32::from_rgba_unmultiplied(cr, cg, cb, 70);
    let bottom = Color32::from_rgba_unmultiplied(cr, cg, cb, 0);
    let mut mesh = egui::Mesh::default();
    for w in pts.windows(2) {
        let i = mesh.vertices.len() as u32;
        for (pt, c) in [(w[0], top), (w[1], top), (Pos2::new(w[1].x, r.max.y), bottom), (Pos2::new(w[0].x, r.max.y), bottom)] {
            mesh.vertices.push(egui::epaint::Vertex { pos: pt, uv: egui::epaint::WHITE_UV, color: c });
        }
        mesh.indices.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    p.add(egui::Shape::mesh(mesh));
    p.add(egui::Shape::line(pts, Stroke::new(1.5_f32, col)));
}

/// Which box the widget being drawn sits in (set by the box window before it draws the widget), so
/// a widget can keep its textures under a key its box can find again.
pub fn set_current_box(ctx: &egui::Context, box_id: u64) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("widget-current-box"), box_id));
}

pub fn current_box(ctx: &egui::Context) -> u64 {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::new("widget-current-box"))).unwrap_or(0)
}

/// Where a widget keeps its texture (`name`) for the box it is drawn in.
pub fn texture_id(ctx: &egui::Context, name: &'static str) -> egui::Id {
    egui::Id::new((name, current_box(ctx)))
}

/// Frees the textures of the Picture and Now playing widgets of a box that isn't shown (other
/// page, hidden, covered) or is gone; they are made again when it is shown.
pub fn release_textures(ctx: &egui::Context, box_id: u64) {
    ctx.data_mut(|d| {
        d.remove::<(String, egui::TextureHandle)>(egui::Id::new(("picture-tex", box_id)));
        d.remove::<(u64, egui::TextureHandle)>(egui::Id::new(("media-art", box_id)));
    });
}

pub fn find(id: &str) -> Option<&'static WidgetKind> {
    REGISTRY.iter().find(|k| k.id == id)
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

/// The "Look" block of a widget's settings: accent colour (when the widget has highlight colours)
/// and text size. Every widget's settings go in the same order: what it shows, this look, where it
/// comes from, privacy, with a separator between the parts.
pub fn look_settings(ui: &mut Ui, data: &mut Value, with_accent: bool) -> bool {
    let mut changed = false;
    ui.label(egui::RichText::new(t("Look")).strong());
    if with_accent {
        changed |= accent_setting(ui, data);
    }
    changed |= text_size_setting(ui, data);
    changed
}


// ---- Problems (one style for every online widget) ------------------------------------------------

/// Something online that keeps failing: since when, when it is tried again, and whether the server
/// was never reached. Kept by the downloader; drawn with `problem_line`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trouble {
    pub since: chrono::DateTime<chrono::Local>,
    pub retry: chrono::DateTime<chrono::Local>,
    pub offline: bool,
}

impl Trouble {
    /// After a failed try at `now`, the next one `wait` later; "since" stays that of the first failure.
    pub fn after(before: Option<Trouble>, now: chrono::DateTime<chrono::Local>, wait: Duration, offline: bool) -> Trouble {
        let retry = now + chrono::Duration::from_std(wait).unwrap_or_else(|_| chrono::Duration::hours(1));
        Trouble { since: before.map(|t| t.since).unwrap_or(now), retry, offline }
    }

    /// How long a widget can wait to be drawn so the next try starts on time (None: it is due).
    pub fn until_retry(&self, now: chrono::DateTime<chrono::Local>) -> Option<Duration> {
        (self.retry - now).to_std().ok().map(|d| d + Duration::from_secs(1))
    }
}

fn problem_text(what: &str, trouble: &Trouble, now: chrono::NaiveDateTime) -> String {
    let at = |t: chrono::DateTime<chrono::Local>| crate::regional::stamp(t.naive_local(), now);
    tf("{} since {}, trying again at {}", &[&what, &at(trouble.since), &at(trouble.retry)])
}

/// One small line: what is wrong, since when, and when it is tried again (clock times, so nothing
/// has to tick). Cut with "…" in a narrow box (whole on hover); `detail` shows on hover too.
pub fn problem_line(ui: &mut Ui, what: &str, trouble: &Trouble, sc: f32, detail: &str) {
    let text = problem_text(what, trouble, chrono::Local::now().naive_local());
    let line = egui::RichText::new(format!("⚠ {text}")).size(11.0 * sc).color(crate::ink::adapt(Color32::from_rgb(255, 190, 130)));
    // (A cut line shows itself whole on hover.)
    let line = ui.add(egui::Label::new(line).truncate());
    if !detail.is_empty() {
        line.on_hover_text(detail);
    }
}

#[cfg(test)]
mod trouble_tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn since_stays_and_retry_moves() {
        let at = |h, m| chrono::Local.with_ymd_and_hms(2026, 12, 22, h, m, 0).single().unwrap();
        let five = Duration::from_secs(300);
        let first = Trouble::after(None, at(14, 5), five, true);
        let second = Trouble::after(Some(first), at(14, 10), five, false);
        assert_eq!((second.since, second.retry, second.offline), (at(14, 5), at(14, 15), false));
        assert_eq!(second.until_retry(at(14, 14)), Some(Duration::from_secs(61)));
        assert_eq!(second.until_retry(at(14, 16)), None);
        assert_eq!(problem_text("No connection", &first, at(15, 0).naive_local()), "No connection since 14:05, trying again at 14:10");
    }
}

// ---- (search box placeholder) -------------------------------------------------------------

struct Nothing;

impl DeskWidget for Nothing {
    fn ui(&self, _ui: &mut Ui, _data: &mut Value) -> WidgetOutput {
        WidgetOutput::default()
    }
}


fn arrow_button(ui: &mut Ui, glyph: &str, sc: f32) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(glyph).size(20.0 * sc).color(crate::ink::strong())).frame(false)).clicked()
}

/// The Computer widget's line labels (for the translation test).
#[cfg(test)]
pub(crate) fn computer_line_labels() -> Vec<&'static str> {
    computer::COMPUTER_LINES.iter().map(|l| l.1).collect()
}

#[cfg(test)]
mod netinfo_probe {
    /// Prints this PC's connection as the widgets would show it. Run by hand.
    #[test]
    #[ignore]
    fn show_local_connection() {
        println!("connection: {:?}", super::netinfo::read_local_address());
        println!("name: {} | windows: {} | running for: {}", super::computer::computer_name(), super::computer::windows_version(), super::computer::uptime_text());
        println!("bluetooth devices: {:?}", super::computer::read_bt_devices());
        println!("addresses: {:?}", super::netinfo::read_addresses());
    }
}

/// A click on the Computer widget's sound lines: 0 none, 1 output, 2 input. The box window takes
/// it after drawing the widget and opens the box menu on that page.
static SOUND_MENU: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub(crate) fn request_sound_menu(input: bool) {
    SOUND_MENU.store(if input { 2 } else { 1 }, std::sync::atomic::Ordering::SeqCst);
}

/// Some(true) = the input list was asked for, Some(false) = the output list.
pub(crate) fn take_sound_menu() -> Option<bool> {
    match SOUND_MENU.swap(0, std::sync::atomic::Ordering::SeqCst) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}
