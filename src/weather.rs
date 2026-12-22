//! The weather widget: Open-Meteo (free, no account, no key). The place is chosen in the widget's
//! settings (looked up by name); the forecast is read on a helper thread every 30 minutes while a
//! weather widget is shown.

use crate::i18n::t;
use crate::widgets::{problem_line, DeskWidget, Trouble, WidgetOutput};
use egui::{Color32, Pos2, Ui};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub struct Forecast {
    pub temp: f64,
    pub feels: f64,
    pub code: i64,
    pub wind: f64,
    /// Where the wind comes from, in degrees (0 = north).
    pub wind_dir: f64,
    pub humidity: f64,
    pub is_day: bool,
    /// The coming days.
    pub days: Vec<Day>,
    /// The coming hours: (local time, code, temperature, is day, chance of rain %).
    pub hours: Vec<(chrono::NaiveDateTime, i64, f64, bool, f64)>,
    /// When it was read.
    pub fetched: chrono::DateTime<chrono::Utc>,
    /// The place's clock minus UTC, in seconds (the days and hours above are in the place's time).
    pub utc_offset: i64,
}

#[derive(Clone)]
pub struct Day {
    pub date: chrono::NaiveDate,
    pub code: i64,
    pub max: f64,
    pub min: f64,
    /// Chance of rain, %.
    pub rain: f64,
    pub uv: f64,
    pub sunrise: Option<chrono::NaiveDateTime>,
    pub sunset: Option<chrono::NaiveDateTime>,
}

struct Slot {
    at: Option<Instant>,
    data: Option<std::sync::Arc<Forecast>>,
    /// The last try failed: why, and since when.
    error: Option<(String, Trouble)>,
    /// Failed tries in a row.
    fails: u32,
    busy: bool,
}

/// How long after the `fails`th failed download in a row the next one is tried. The first tries come
/// soon: a PC that has just started often gets its Wi-Fi a few seconds later.
fn retry_after(fails: u32) -> Duration {
    Duration::from_secs(match fails {
        0 | 1 => 30,
        2 => 60,
        _ => 300,
    })
}
/// Forecasts by "lat,lon,unit".
static CACHE: Mutex<Option<HashMap<String, Slot>>> = Mutex::new(None);
/// Places found for the name typed in the settings: (query, results or error).
static FOUND: Mutex<Option<(String, Result<Vec<(String, f64, f64)>, String>)>> = Mutex::new(None);

// ---- Icons (Meteocons by Bas Milius, MIT licence: assets/meteocons/LICENSE) -------------------

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../assets/meteocons/", $name, ".png")) as &[u8])),*]
    };
}

static ICONS: &[(&str, &[u8])] = icons![
    "clear-day", "clear-night", "partly-cloudy-day", "partly-cloudy-night", "overcast-day", "overcast-night", "overcast",
    "cloudy", "fog-day", "fog-night", "fog", "drizzle", "partly-cloudy-day-drizzle", "partly-cloudy-night-drizzle", "rain",
    "partly-cloudy-day-rain", "partly-cloudy-night-rain", "snow", "partly-cloudy-day-snow", "partly-cloudy-night-snow", "sleet",
    "partly-cloudy-day-sleet", "partly-cloudy-night-sleet", "thunderstorms-day", "thunderstorms-night", "thunderstorms-day-rain",
    "thunderstorms-night-rain", "hail", "humidity", "wind", "raindrop", "raindrops", "umbrella", "sunrise", "sunset",
    "uv-index", "thermometer", "barometer", "not-available",
];

/// The icon picture for a name (decoded once per window, kept by egui).
fn icon(ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("meteocon", name));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let bytes = ICONS.iter().find(|(n, _)| *n == name).map(|(_, b)| *b)?;
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    let t = ctx.load_texture(format!("meteocon:{name}"), ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    Some(t)
}

fn draw_icon(ui: &Ui, name: &str, center: Pos2, size: f32) {
    if let Some(t) = icon(ui.ctx(), name) {
        let r = egui::Rect::from_center_size(center, egui::vec2(size, size));
        ui.painter().image(t.id(), r, egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
}

/// A weather code (WMO) -> (icon name, short description).
pub fn describe(code: i64, day: bool) -> (&'static str, &'static str) {
    let dn = |d: &'static str, n: &'static str| if day { d } else { n };
    match code {
        0 => (dn("clear-day", "clear-night"), t("Clear")),
        1 => (dn("partly-cloudy-day", "partly-cloudy-night"), t("Mostly clear")),
        2 => (dn("partly-cloudy-day", "partly-cloudy-night"), t("Partly cloudy")),
        3 => ("overcast", t("Cloudy")),
        45 | 48 => (dn("fog-day", "fog-night"), t("Fog")),
        51..=55 => ("drizzle", t("Drizzle")),
        56 | 57 | 66 | 67 => ("sleet", t("Sleet")),
        61..=65 => ("rain", t("Rain")),
        71..=77 => ("snow", t("Snow")),
        80..=82 => (dn("partly-cloudy-day-rain", "partly-cloudy-night-rain"), t("Showers")),
        85 | 86 => (dn("partly-cloudy-day-snow", "partly-cloudy-night-snow"), t("Snow showers")),
        95 => (dn("thunderstorms-day", "thunderstorms-night"), t("Thunderstorm")),
        96 | 99 => (dn("thunderstorms-day-rain", "thunderstorms-night-rain"), t("Thunderstorm")),
        _ => ("not-available", ""),
    }
}

/// An error is (what happened, whether the service was never reached).
fn fetch(lat: f64, lon: f64, fahrenheit: bool) -> Result<Forecast, (String, bool)> {
    let unit = if fahrenheit { "&temperature_unit=fahrenheit&wind_speed_unit=mph" } else { "" };
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,wind_direction_10m,is_day\
         &hourly=temperature_2m,weather_code,is_day,precipitation_probability\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,uv_index_max,sunrise,sunset\
         &timezone=auto&forecast_days=7&forecast_hours=30{unit}"
    );
    let body = crate::net::fetch(&url, 4 * 1024 * 1024, Duration::from_secs(60), true).map_err(|e| (e.to_string(), e.offline()))?;
    let v: Value = serde_json::from_slice(&body).map_err(|_| ("the weather service answered strangely".to_string(), false))?;
    let c = &v["current"];
    let time = |x: &Value| x.as_str().and_then(|s| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok());
    let num = |a: &Value, i: usize| a.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0);
    let d = &v["daily"];
    let mut days = Vec::new();
    if let Some(ts) = d["time"].as_array() {
        for (i, day) in ts.iter().enumerate() {
            let Some(date) = day.as_str().and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()) else { continue };
            days.push(Day {
                date,
                code: d["weather_code"].get(i).and_then(|x| x.as_i64()).unwrap_or(-1),
                max: num(&d["temperature_2m_max"], i),
                min: num(&d["temperature_2m_min"], i),
                rain: num(&d["precipitation_probability_max"], i),
                uv: num(&d["uv_index_max"], i),
                sunrise: d["sunrise"].get(i).and_then(time),
                sunset: d["sunset"].get(i).and_then(time),
            });
        }
    }
    let h = &v["hourly"];
    let now = time(&c["time"]);
    let mut hours = Vec::new();
    if let Some(ts) = h["time"].as_array() {
        for (i, x) in ts.iter().enumerate() {
            let Some(at) = time(x) else { continue };
            // From the current hour on.
            if now.map(|n| at + chrono::Duration::minutes(59) < n).unwrap_or(false) {
                continue;
            }
            let day = h["is_day"].get(i).and_then(|x| x.as_i64()).unwrap_or(1) == 1;
            hours.push((at, h["weather_code"].get(i).and_then(|x| x.as_i64()).unwrap_or(-1), num(&h["temperature_2m"], i), day, num(&h["precipitation_probability"], i)));
        }
    }
    Ok(Forecast {
        temp: c["temperature_2m"].as_f64().ok_or_else(|| ("no temperature in the answer".to_string(), false))?,
        feels: c["apparent_temperature"].as_f64().unwrap_or(f64::NAN),
        code: c["weather_code"].as_i64().unwrap_or(-1),
        wind: c["wind_speed_10m"].as_f64().unwrap_or(0.0),
        wind_dir: c["wind_direction_10m"].as_f64().unwrap_or(f64::NAN),
        humidity: c["relative_humidity_2m"].as_f64().unwrap_or(f64::NAN),
        is_day: c["is_day"].as_i64().unwrap_or(1) == 1,
        days,
        hours,
        fetched: chrono::Utc::now(),
        utc_offset: v["utc_offset_seconds"].as_i64().unwrap_or_else(|| i64::from(chrono::Local::now().offset().local_minus_utc())),
    })
}

/// The forecast known now for a place; starts a download when there is none or it is 30 min old.
fn forecast(lat: f64, lon: f64, fahrenheit: bool) -> (Option<std::sync::Arc<Forecast>>, Option<(String, Trouble)>) {
    let key = format!("{lat:.3},{lon:.3},{fahrenheit}");
    let Ok(mut g) = CACHE.lock() else { return (None, None) };
    let map = g.get_or_insert_with(HashMap::new);
    let slot = map.entry(key.clone()).or_insert(Slot { at: None, data: None, error: None, fails: 0, busy: false });
    let wait = if slot.error.is_some() { retry_after(slot.fails) } else if crate::leak_test("weather") { Duration::from_secs(60) } else { Duration::from_secs(1800) };
    if !slot.busy && slot.at.map(|t| t.elapsed() >= wait).unwrap_or(true) {
        slot.busy = true;
        let _ = std::thread::Builder::new().name("weather".into()).spawn(move || {
            let r = std::panic::catch_unwind(|| fetch(lat, lon, fahrenheit)).unwrap_or_else(|_| Err(("weather data could not be read".into(), false)));
            if let Ok(mut g) = CACHE.lock() {
                if let Some(s) = g.get_or_insert_with(HashMap::new).get_mut(&key) {
                    s.busy = false;
                    s.at = Some(Instant::now());
                    match r {
                        Ok(f) => {
                            s.data = Some(std::sync::Arc::new(f));
                            s.error = None;
                            s.fails = 0;
                        }
                        Err((e, offline)) => {
                            s.fails = s.fails.saturating_add(1);
                            s.error = Some((e, Trouble::after(s.error.as_ref().map(|x| x.1), chrono::Local::now(), retry_after(s.fails), offline)));
                        }
                    }
                }
            }
            #[cfg(windows)]
            crate::runloop::wake_after(Duration::ZERO);
        });
    }
    (slot.data.clone(), slot.error.clone())
}

/// What a forecast read `age` ago needs: (say when it was read, draw it dimmed). Updates come
/// every 30 minutes, so after an hour they are failing, and after three it is history.
fn staleness(age: chrono::Duration) -> (bool, bool) {
    (age > chrono::Duration::hours(1), age > chrono::Duration::hours(3))
}

/// "14:05", with the date in front when that isn't today.
fn read_at(at: chrono::NaiveDateTime, now: chrono::NaiveDateTime) -> String {
    crate::regional::stamp(at, now)
}

/// The days of a forecast that aren't over yet at the place (an old forecast starts in the past).
fn coming_days(days: &[Day], today: chrono::NaiveDate) -> Vec<&Day> {
    days.iter().filter(|d| d.date >= today).collect()
}

/// Looks up places by name on a helper thread (results in FOUND).
fn search_places(q: String) {
    let _ = std::thread::Builder::new().name("weather-place".into()).spawn(move || {
        let lang = match crate::i18n::lang() {
            crate::i18n::Lang::Es => "es",
            crate::i18n::Lang::Ca => "ca",
            crate::i18n::Lang::En => "en",
            crate::i18n::Lang::Fr => "fr",
            crate::i18n::Lang::De => "de",
            crate::i18n::Lang::It => "it",
            crate::i18n::Lang::Pt => "pt",
        };
        let url = format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=6&language={lang}&format=json", crate::net::url_encode(q.trim()));
        let r = crate::net::get_text(&url).and_then(|txt| {
            let v: Value = serde_json::from_str(&txt).map_err(|_| "the place service answered strangely".to_string())?;
            Ok(v["results"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| {
                            let name = p["name"].as_str()?;
                            let region = [p["admin1"].as_str(), p["country"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(", ");
                            let label = if region.is_empty() { name.to_string() } else { format!("{name} ({region})") };
                            Some((label, p["latitude"].as_f64()?, p["longitude"].as_f64()?))
                        })
                        .collect()
                })
                .unwrap_or_default())
        });
        if let Ok(mut f) = FOUND.lock() {
            *f = Some((q, r));
        }
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    });
}

/// The widget's places: (name, lat, lon). A layout from before several places were possible
/// (a single "place"/"lat"/"lon") is moved into the list.
fn places(data: &mut Value) -> Vec<(String, f64, f64)> {
    if !data["places"].is_array() {
        let mut v = Vec::new();
        if let (Some(lat), Some(lon)) = (data["lat"].as_f64(), data["lon"].as_f64()) {
            v.push(json!({ "place": data["place"].as_str().unwrap_or(""), "lat": lat, "lon": lon }));
        }
        data["places"] = json!(v);
    }
    data["places"]
        .as_array()
        .map(|a| a.iter().filter_map(|p| Some((p["place"].as_str().unwrap_or("").to_string(), p["lat"].as_f64()?, p["lon"].as_f64()?))).collect())
        .unwrap_or_default()
}

/// One line of text cut with "…" at `width`.
fn cut(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    p.layout_job(job)
}

/// Draws a `cut` line with its `anchor` corner (or side) at `pos`.
fn put(p: &egui::Painter, pos: Pos2, anchor: egui::Align2, galley: std::sync::Arc<egui::Galley>, color: Color32) {
    let at = anchor.anchor_size(pos, galley.size()).min;
    p.galley(at, galley, color);
}

/// Which of the places is on show. It is remembered by where it is, not by its number, so it stays
/// when the list is reordered.
fn shown_place(data: &Value, list: &[(String, f64, f64)]) -> usize {
    let shown = data["shown"][0].as_f64().zip(data["shown"][1].as_f64());
    shown.and_then(|s| list.iter().position(|p| (p.1, p.2) == s)).unwrap_or(0)
}

/// °F (and mph) instead of °C: the person's saved choice, else what Windows says.
fn fahrenheit_of(data: &Value) -> bool {
    data["fahrenheit"].as_bool().unwrap_or_else(|| crate::regional::get().fahrenheit)
}

pub struct Weather;

impl DeskWidget for Weather {
    fn needs_setup(&self) -> bool {
        true
    }

    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = crate::widgets::text_scale(data);
        let bar_col = crate::widgets::widget_accent(data, Color32::from_rgb(255, 196, 90));
        let mut out = WidgetOutput { changed: false, repaint_after: Some(Duration::from_secs(if crate::leak_test("weather") { 60 } else { 600 })) };
        let list = places(data);
        if list.is_empty() {
            out.repaint_after = None; // only the hint shows
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t("Right-click here and choose \"Widget settings…\" to pick a place.")).size(13.0 * sc).color(crate::ink::gray(220)));
            return out;
        }
        // Several places: dots at the bottom switch between them.
        let mut idx = shown_place(data, &list);
        if list.len() > 1 {
            let full = ui.max_rect();
            let names: Vec<String> = list.iter().map(|(n, _, _)| n.clone()).collect();
            if let Some(i) = crate::widgets::page_dots(ui, full.center().x, full.max.y - 6.0, idx, &names, ui.id().with("weather-dot")) {
                if i != idx {
                    idx = i;
                    data["shown"] = json!([list[i].1, list[i].2]);
                    out.changed = true;
                    ui.ctx().request_repaint();
                }
            }
        }
        let (place, lat, lon) = list[idx].clone();
        let fahrenheit = fahrenheit_of(data);
        // The look chosen in the settings ("" = adapts to the box size).
        let view = data["view"].as_str().unwrap_or("").to_string();
        let (f, err) = forecast(lat, lon, fahrenheit);
        let wrong = |offline: bool| if offline { t("No connection") } else { t("Weather not updated") };
        // While a download is failing, draw again when the next try is due.
        let retry_in = err.as_ref().map(|(_, tr)| tr.until_retry(chrono::Local::now()));
        let Some(f) = f else {
            // Loading the first time: look again soon.
            let wait = match &err {
                Some((e, tr)) => {
                    problem_line(ui, wrong(tr.offline), tr, sc, e);
                    retry_in.flatten().unwrap_or(Duration::from_secs(2))
                }
                None => {
                    ui.label(egui::RichText::new(t("Loading…")).size(12.0 * sc).color(crate::ink::gray(170)));
                    Duration::from_secs(2)
                }
            };
            return WidgetOutput { changed: out.changed, repaint_after: Some(wait) };
        };
        if let Some(due) = retry_in {
            out.repaint_after = out.repaint_after.map(|r| r.min(due.unwrap_or(Duration::from_secs(5))));
        }
        let unit = if fahrenheit { "F" } else { "C" };
        let (icon_name, what) = describe(f.code, f.is_day);
        // Updates that keep failing leave the old forecast here: say when it is from, and by the
        // place's clock drop what has passed since.
        let now_utc = chrono::Utc::now();
        let (stale, very_stale) = staleness(now_utc - f.fetched);
        let now_there = (now_utc + chrono::Duration::seconds(f.utc_offset)).naive_utc();
        let today_there = now_there.date();
        // A failing download says so in a line of its own, above the old forecast's dots. A box too
        // low for that says it in the place of "Feels like".
        let mut bottom = ui.max_rect().max.y - if list.len() > 1 { 12.0 } else { 0.0 };
        let mut problem_on_top = false;
        // Rows and icons grow with a larger text size (a smaller one keeps the normal spacing).
        let k = sc.max(1.0);
        if let Some((e, tr)) = &err {
            let line_h = 16.0 * sc;
            let area = ui.max_rect();
            let strip = if bottom - area.min.y - line_h >= 76.0 * k {
                bottom -= line_h;
                egui::Rect::from_min_max(Pos2::new(area.min.x + 4.0, bottom), Pos2::new(area.max.x - 4.0, bottom + line_h))
            } else {
                problem_on_top = true;
                egui::Rect::from_min_size(Pos2::new(area.min.x + 74.0 * k, area.min.y + 54.0 * k), egui::vec2((area.width() * 0.5).max(60.0), line_h))
            };
            problem_line(&mut ui.new_child(egui::UiBuilder::new().max_rect(strip)), wrong(tr.offline), tr, sc, e);
        }
        // The "Updated" line keeps its full strength.
        let clear = ui.painter().clone();
        if very_stale {
            ui.multiply_opacity(0.5);
        }
        let mut full = ui.max_rect();
        full.max.y = bottom; // room for the dots and the problem line
        let p = ui.painter().clone();
        let white = crate::ink::adapt(Color32::from_rgb(250, 250, 252));
        let soft = crate::ink::soft();
        let faint = crate::ink::faint();
        let blue = Color32::from_rgb(130, 190, 255);
        let line = |y: f32| p.line_segment([Pos2::new(full.min.x + 4.0, y), Pos2::new(full.max.x - 4.0, y)], egui::Stroke::new(1.0_f32, crate::ink::line()));
        let font = |s: f32| egui::FontId::proportional(s * sc);
        let x0 = full.min.x;
        let y0 = full.min.y;
        let days = coming_days(&f.days, today_there);
        let today = days.first().copied().filter(|d| d.date == today_there);
        let day_name = |d: &Day| {
            use chrono::Datelike;
            if d.date == today_there {
                t("Today").to_string()
            } else {
                crate::i18n::weekday_short(d.date.weekday().num_days_from_monday()).to_string()
            }
        };

        // Now: big icon, temperature and "feels like"; place, sky and today's range on the right.
        draw_icon(ui, icon_name, Pos2::new(x0 + 34.0 * k, y0 + 34.0 * k), 72.0 * k);
        let temp = p.layout_no_wrap(format!("{:.0}°", f.temp), font(40.0), white);
        let temp_w = temp.size().x;
        p.galley_with_override_text_color(Pos2::new(x0 + 72.0 * k + 1.0, y0 + 4.0 * k + 1.0), temp.clone(), crate::ink::halo());
        p.galley(Pos2::new(x0 + 72.0 * k, y0 + 4.0 * k), temp, white);
        let unit = p.text(Pos2::new(x0 + 72.0 * k + temp_w + 2.0, y0 + 14.0 * k), egui::Align2::LEFT_TOP, unit, font(15.0), soft);
        // The texts on the right stop short of the temperature.
        let rx = full.max.x - 4.0;
        let right_room = rx - unit.max.x - 6.0;
        let range = today.map(|d| cut(&p, &format!("↑ {:.0}°   ↓ {:.0}°", d.max, d.min), font(12.0), faint, right_room));
        // "Feels like" (or "Updated") stays clear of today's range.
        let left = x0 + 74.0 * k;
        let room = rx - range.as_ref().map(|g| g.size().x + 8.0).unwrap_or(0.0) - left;
        if problem_on_top {
            // The problem line has this place.
        } else if stale {
            // In the place of "Feels like" (which is as old as the rest), shrunk if need be.
            let at = f.fetched.with_timezone(&chrono::Local).naive_local();
            let text = crate::i18n::tf("Updated {}", &[&read_at(at, now_utc.with_timezone(&chrono::Local).naive_local())]);
            let wide = p.layout_no_wrap(text.clone(), font(12.0), faint).size().x;
            let size = (12.0 * room.max(1.0) / wide.max(1.0)).clamp(8.0, 12.0);
            put(&clear, Pos2::new(left, y0 + 54.0 * k), egui::Align2::LEFT_TOP, cut(&clear, &text, font(size), soft, room), soft);
        } else if f.feels.is_finite() {
            let text = crate::i18n::tf("Feels like {}°", &[&format!("{:.0}", f.feels)]);
            put(&p, Pos2::new(left, y0 + 54.0 * k), egui::Align2::LEFT_TOP, cut(&p, &text, font(12.0), faint, room), faint);
        }
        put(&p, Pos2::new(rx + 1.0, y0 + 8.0 * k + 1.0), egui::Align2::RIGHT_TOP, cut(&p, &place, font(15.0), crate::ink::halo(), right_room), crate::ink::halo());
        put(&p, Pos2::new(rx, y0 + 8.0 * k), egui::Align2::RIGHT_TOP, cut(&p, &place, font(15.0), white, right_room), white);
        put(&p, Pos2::new(rx, y0 + 30.0 * k), egui::Align2::RIGHT_TOP, cut(&p, what, font(12.5), soft, right_room), soft);
        if let Some(g) = range {
            put(&p, Pos2::new(rx, y0 + 50.0 * k), egui::Align2::RIGHT_TOP, g, faint);
        }
        let mut y = y0 + 76.0 * k;

        // Details: humidity, wind, chance of rain, next sunrise or sunset, UV (as many as fit).
        let auto = !matches!(view.as_str(), "compact" | "standard" | "detailed");
        let show_details = if auto { full.max.y - y >= 110.0 * k } else { view == "detailed" && full.max.y - y >= 50.0 * k };
        if show_details {
            line(y);
            let wind = if fahrenheit { format!("{:.0} mph", f.wind) } else { format!("{:.0} km/h", f.wind) };
            let mut items: Vec<(&str, String, &str)> = Vec::new();
            if f.humidity.is_finite() {
                items.push(("humidity", format!("{:.0}%", f.humidity), t("Humidity")));
            }
            items.push(("wind", wind, t("Wind")));
            if let Some(d) = today {
                items.push(("umbrella", format!("{:.0}%", d.rain), t("Rain")));
                let next_sun = match (d.sunrise, d.sunset) {
                    (Some(r), _) if now_there < r => Some(("sunrise", r, t("Sunrise"))),
                    (_, Some(s)) if now_there < s => Some(("sunset", s, t("Sunset"))),
                    _ => days.get(1).and_then(|n| n.sunrise).map(|r| ("sunrise", r, t("Sunrise"))),
                };
                if let Some((ic, at, label)) = next_sun {
                    items.push((ic, crate::regional::time(&at), label));
                }
                if d.uv >= 1.0 {
                    items.push(("uv-index", format!("{:.0}", d.uv), t("UV index")));
                }
            }
            let fit = ((full.width() / (80.0 * k)).floor() as usize).clamp(2, 5);
            items.truncate(fit);
            let cw = full.width() / items.len() as f32;
            for (i, (ic, value, label)) in items.iter().enumerate() {
                let cx = x0 + cw * (i as f32 + 0.5);
                draw_icon(ui, ic, Pos2::new(cx - 20.0 * k, y + 24.0 * k), 34.0 * k);
                // (A long value, "10:45 PM", is shrunk so it stays clear of the next item's icon.)
                let wide = p.layout_no_wrap(value.clone(), font(13.0), white).size().x;
                let size = 13.0 * ((cw / 2.0 + 4.0) / wide.max(1.0)).min(1.0);
                p.text(Pos2::new(cx - 2.0, y + 11.0 * k), egui::Align2::LEFT_TOP, value, font(size), white);
                // (Up to the next item's icon; a long word in some languages is cut.)
                put(&p, Pos2::new(cx - 2.0, y + 28.0 * k), egui::Align2::LEFT_TOP, cut(&p, label, font(10.5), faint, cw - 37.0 * k + 2.0), faint);
                if *ic == "wind" && f.wind_dir.is_finite() {
                    // A small arrow showing where the wind blows to.
                    let a = (f.wind_dir as f32 + 180.0).to_radians();
                    let dir = egui::vec2(a.sin(), -a.cos());
                    let c = Pos2::new(cx - 20.0 * k, y + 42.0 * k);
                    let tip = c + dir * 5.0;
                    let back = c - dir * 5.0;
                    let side = egui::vec2(-dir.y, dir.x) * 3.0;
                    let st = egui::Stroke::new(1.3_f32, soft);
                    p.line_segment([back, tip], st);
                    p.line_segment([tip, tip - dir * 3.0 + side], st);
                    p.line_segment([tip, tip - dir * 3.0 - side], st);
                }
            }
            y += 52.0 * k;
        }

        // The coming hours (when the box is tall enough).
        let show_hours = if auto { full.max.y - y >= 170.0 * k } else { view == "detailed" && full.max.y - y >= 90.0 * k };
        // (An old forecast's first hours are over.)
        let hours: Vec<_> = f.hours.iter().filter(|h| h.0 + chrono::Duration::hours(1) > now_there).collect();
        if show_hours && !hours.is_empty() {
            line(y);
            let n = ((full.width() / (52.0 * k)).floor() as usize).clamp(3, 8);
            let step = if hours.len() >= n * 3 { 3 } else if hours.len() >= n * 2 { 2 } else { 1 };
            let cw = full.width() / n as f32;
            for (i, &&(at, code, temp, day, rain)) in hours.iter().step_by(step).take(n).enumerate() {
                let cx = x0 + cw * (i as f32 + 0.5);
                let label = if i == 0 && at <= now_there { t("Now").to_string() } else { crate::regional::time(&at) };
                p.text(Pos2::new(cx, y + 8.0 * k), egui::Align2::CENTER_TOP, label, font(11.0), faint);
                draw_icon(ui, describe(code, day).0, Pos2::new(cx, y + 38.0 * k), 38.0 * k);
                p.text(Pos2::new(cx, y + 56.0 * k), egui::Align2::CENTER_TOP, format!("{temp:.0}°"), font(13.0), white);
                if rain >= 20.0 {
                    p.text(Pos2::new(cx, y + 73.0 * k), egui::Align2::CENTER_TOP, format!("{rain:.0}%"), font(10.0), blue);
                }
            }
            y += 90.0 * k;
        }

        // The coming days.
        if !days.is_empty() && view != "compact" && full.max.y - y >= 60.0 * k {
            line(y);
            let room = full.max.y - y;
            if (auto && room > 120.0 * k) || (view == "detailed" && room > 40.0 * k) {
                // Rows with a bar for each day's range (enough height).
                let rows = (((room - 6.0) / (26.0 * k)).floor() as usize).clamp(1, days.len());
                let lo = days.iter().take(rows).map(|d| d.min).fold(f64::INFINITY, f64::min);
                let hi = days.iter().take(rows).map(|d| d.max).fold(f64::NEG_INFINITY, f64::max);
                let span = (hi - lo).max(1.0);
                let icon_x = x0 + full.width() * 0.27;
                let bar_l = x0 + full.width() * 0.50;
                let bar_r = full.max.x - 42.0 * k;
                for (i, d) in days.iter().take(rows).enumerate() {
                    let cy = y + (17.0 + i as f32 * 26.0) * k;
                    put(&p, Pos2::new(x0 + 6.0, cy), egui::Align2::LEFT_CENTER, cut(&p, &day_name(d), font(12.5), soft, icon_x - 15.0 * k - x0 - 8.0), soft);
                    draw_icon(ui, describe(d.code, true).0, Pos2::new(icon_x, cy), 30.0 * k);
                    if d.rain >= 20.0 {
                        p.text(Pos2::new(icon_x + 16.0 * k, cy), egui::Align2::LEFT_CENTER, format!("{:.0}%", d.rain), font(10.0), blue);
                    }
                    p.text(Pos2::new(bar_l - 6.0, cy), egui::Align2::RIGHT_CENTER, format!("{:.0}°", d.min), font(12.0), faint);
                    p.text(Pos2::new(full.max.x - 6.0, cy), egui::Align2::RIGHT_CENTER, format!("{:.0}°", d.max), font(12.0), white);
                    let track = egui::Rect::from_min_max(Pos2::new(bar_l, cy - 2.0), Pos2::new(bar_r, cy + 2.0));
                    p.rect_filled(track, egui::CornerRadius::same(2), crate::ink::white_alpha(30));
                    let a = bar_l + ((d.min - lo) / span) as f32 * (bar_r - bar_l);
                    let b = bar_l + ((d.max - lo) / span) as f32 * (bar_r - bar_l);
                    let fill = egui::Rect::from_min_max(Pos2::new(a, cy - 2.0), Pos2::new(b.max(a + 4.0), cy + 2.0));
                    p.rect_filled(fill, egui::CornerRadius::same(2), bar_col);
                }
            } else {
                // Columns (a short box).
                let n = ((full.width() / (60.0 * k)).floor() as usize).clamp(3, 7).min(days.len());
                let cw = full.width() / n as f32;
                for (i, d) in days.iter().take(n).enumerate() {
                    let cx = x0 + cw * (i as f32 + 0.5);
                    put(&p, Pos2::new(cx, y + 6.0 * k), egui::Align2::CENTER_TOP, cut(&p, &day_name(d), font(11.5), faint, cw - 4.0), faint);
                    draw_icon(ui, describe(d.code, true).0, Pos2::new(cx, y + 32.0 * k), 34.0 * k);
                    let mx = p.layout_no_wrap(format!("{:.0}°", d.max), font(12.0), white);
                    let mn = p.layout_no_wrap(format!(" {:.0}°", d.min), font(12.0), faint);
                    let mxw = mx.size().x;
                    let w = mxw + mn.size().x;
                    let ty = y + 48.0 * k;
                    p.galley(Pos2::new(cx - w / 2.0, ty), mx, white);
                    p.galley(Pos2::new(cx - w / 2.0 + mxw, ty), mn, faint);
                }
            }
        }
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        ui.label(egui::RichText::new(t("Places")).strong());
        let list = places(data);
        let mut remove = None;
        let id = ui.make_persistent_id("weather-places");
        let moved = crate::reorder::rows(ui, id, list.len(), |ui, i| {
            ui.label(egui::RichText::new(&list[i].0).size(14.0));
            if ui.small_button(t("Remove")).clicked() {
                remove = Some(i);
            }
        });
        changed |= crate::reorder::apply(data, "places", moved);
        if let Some(i) = remove {
            if let Some(a) = data["places"].as_array_mut() {
                if i < a.len() {
                    a.remove(i);
                    changed = true;
                }
            }
        }
        ui.label(egui::RichText::new(t("Add a place:")).size(12.5).color(crate::theme::soft()));
        let qid = ui.make_persistent_id("weather-query");
        let mut q: String = ui.ctx().data(|d| d.get_temp(qid)).unwrap_or_default();
        let mut go = false;
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut q).hint_text(t("Type a town or city")).desired_width(300.0));
            go |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            go |= ui.button(t("Search")).clicked();
        });
        if go && q.trim().len() >= 2 {
            search_places(q.clone());
        }
        ui.ctx().data_mut(|d| d.insert_temp(qid, q.clone()));
        let found = FOUND.lock().ok().and_then(|f| f.clone());
        if let Some((fq, r)) = found {
            match r {
                Ok(list) if list.is_empty() => {
                    ui.label(crate::i18n::tf("Nothing found for \"{}\".", &[&fq]));
                }
                Ok(list) => {
                    for (label, lat, lon) in list {
                        if ui.button(&label).clicked() {
                            let short = label.split(" (").next().unwrap_or(&label).to_string();
                            if let Some(a) = data["places"].as_array_mut() {
                                a.push(json!({ "place": short, "lat": lat, "lon": lon }));
                            }
                            changed = true;
                            if let Ok(mut f) = FOUND.lock() {
                                *f = None;
                            }
                        }
                    }
                }
                Err(e) => {
                    ui.label(egui::RichText::new(e).color(crate::theme::warn()));
                }
            }
        }
        ui.separator();
        let mut fahrenheit = fahrenheit_of(data);
        ui.horizontal(|ui| {
            if ui.radio(!fahrenheit, "°C").clicked() && fahrenheit {
                fahrenheit = false;
                data["fahrenheit"] = json!(fahrenheit);
                changed = true;
            }
            if ui.radio(fahrenheit, "°F").clicked() && !fahrenheit {
                fahrenheit = true;
                data["fahrenheit"] = json!(fahrenheit);
                changed = true;
            }
        });
        ui.separator();
        // The look: picking one also gives the box a size that fits it.
        ui.label(egui::RichText::new(t("Look")).strong());
        changed |= crate::widgets::accent_setting(ui, data);
        changed |= crate::widgets::text_size_setting(ui, data);
        let view = data["view"].as_str().unwrap_or("").to_string();
        ui.horizontal_wrapped(|ui| {
            for (key, label, size) in [
                ("compact", t("Compact"), Some([300.0, 92.0])),
                ("standard", t("Standard"), Some([330.0, 170.0])),
                ("detailed", t("Detailed"), Some([340.0, 450.0])),
                ("", t("Adapts to the box size"), None),
            ] {
                if ui.radio(view == key, label).clicked() && view != key {
                    data["view"] = json!(key);
                    if let Some([w, h]) = size {
                        data["resize_to"] = json!([w, h]);
                    }
                    changed = true;
                }
            }
        });
        ui.separator();
        ui.label(egui::RichText::new(t("Weather data by Open-Meteo.com, updated every 30 minutes while the widget is shown.")).size(11.0).color(crate::theme::faint()));
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as Span;

    #[test]
    fn a_forecast_is_marked_after_an_hour_and_dimmed_after_three() {
        assert_eq!(staleness(Span::minutes(-5)), (false, false));
        assert_eq!(staleness(Span::minutes(60)), (false, false));
        assert_eq!(staleness(Span::minutes(61)), (true, false));
        assert_eq!(staleness(Span::minutes(180)), (true, false));
        assert_eq!(staleness(Span::minutes(181)), (true, true));
    }

    #[test]
    fn the_first_retries_come_soon() {
        assert_eq!([1, 2, 3, 9].map(|n| retry_after(n).as_secs()), [30, 60, 300, 300]);
    }

    #[test]
    fn the_place_shown_is_found_again() {
        let list = [("A".to_string(), 1.0, 2.0), ("B".to_string(), 3.5, -4.25)];
        assert_eq!(shown_place(&json!({ "shown": [3.5, -4.25] }), &list), 1);
        assert_eq!(shown_place(&json!({}), &list), 0);
        assert_eq!(shown_place(&json!({ "shown": [9.0, 9.0] }), &list), 0);
    }

    #[test]
    fn past_days_are_left_out_and_the_date_shows_when_not_today() {
        let date = |d| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap_or_default();
        let day = |d| Day { date: date(d), code: 0, max: 1.0, min: 0.0, rain: 0.0, uv: 0.0, sunrise: None, sunset: None };
        let days = [day(20), day(21), day(22)];
        assert_eq!(coming_days(&days, date(21)).iter().map(|d| d.date).collect::<Vec<_>>(), [date(21), date(22)]);
        let at = |d, h| date(d).and_hms_opt(h, 5, 0).unwrap_or_default();
        assert_eq!(read_at(at(22, 9), at(22, 14)), "09:05");
        assert!(read_at(at(21, 9), at(22, 14)).starts_with("21"));
    }
}
