//! The timer widget: a countdown (presets or any minutes) and a Pomodoro mode (25 minutes of
//! work, 5 of rest, a long rest every fourth time, unless changed in the settings). When the time
//! is up it chimes, a note shows on screen and the widget flashes for a minute, then stays red
//! until clicked. The end time is saved, so a running timer survives a restart. It only
//! redraws while running (once a second).

use crate::i18n::{t, tf};
use crate::widgets::{look_settings, text_scale, widget_accent, DeskWidget, WidgetOutput};
use egui::{Color32, Pos2, Sense, Ui};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// A timer rang and its note on screen is still to be shown: 0 none, 1 a countdown, 2 a Pomodoro
/// round whose next part is a break, 3 one whose next part is work.
static RANG: AtomicU8 = AtomicU8::new(0);

/// The text of the note for a timer that rang since the last look (the box may be covered or on
/// another page, so the chime alone could be missed).
pub fn take_rang() -> Option<String> {
    let what = match RANG.swap(0, Ordering::SeqCst) {
        0 => return None,
        1 => t("Time's up!").to_string(),
        n => tf("Time's up! Next: {}", &[&if n == 2 { t("Break") } else { t("Work") }]),
    };
    Some(format!("{}: {what}", t("Timer")))
}

/// The length (ms) of Pomodoro round `round` (even = work, odd = rest, every fourth rest long),
/// from the lengths chosen in the settings (minutes; default 25, 5 and 15).
fn pomodoro_len(data: &Value, round: i64) -> i64 {
    let mins = |key: &str, default: i64| data.get(key).and_then(|v| v.as_i64()).unwrap_or(default).clamp(1, 600);
    let m = if round % 2 == 0 {
        mins("work", 25)
    } else if (round / 2) % 4 == 3 {
        mins("long", 15)
    } else {
        mins("short", 5)
    };
    m * 60_000
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn chime() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}

fn mmss(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Time is up: chime, show "done", and in Pomodoro mode set up the next round.
fn finish(data: &mut Value) {
    chime();
    data["done"] = json!(true);
    data["done_at"] = json!(now_ms());
    data["end"] = json!(0);
    data["paused"] = json!(0);
    if data["pomodoro"].as_bool().unwrap_or(false) {
        // Next: rest after work (long rest every 4th), work after rest.
        let next_round = data["round"].as_i64().unwrap_or(0).saturating_add(1);
        data["round"] = json!(next_round);
        data["len"] = json!(pomodoro_len(data, next_round));
        RANG.store(if next_round % 2 == 0 { 3 } else { 2 }, Ordering::SeqCst);
    } else {
        RANG.store(1, Ordering::SeqCst);
    }
}

/// Rings timers whose box isn't drawn (another page, hidden, screen locked, full-screen app), so
/// they chime on time anyway. Returns true if a timer finished (the layout changed), and asks
/// the run loop to wake when the next running timer ends.
pub fn ring_due(widgets: &mut dyn Iterator<Item = &mut Value>) -> bool {
    let now = now_ms();
    let mut changed = false;
    let mut next: Option<i64> = None;
    for data in widgets {
        let end = data["end"].as_i64().unwrap_or(0);
        if end <= 0 {
            continue;
        }
        if end <= now {
            finish(data);
            changed = true;
        } else {
            next = Some(next.map_or(end, |n| n.min(end)));
        }
    }
    #[cfg(windows)]
    if let Some(end) = next {
        crate::runloop::wake_after(Duration::from_millis((end - now).clamp(0, 24 * 3_600_000) as u64 + 5));
    }
    changed
}

/// The three quick lengths in minutes (settings; default 5, 10, 25).
fn presets(data: &Value) -> [i64; 3] {
    let mut out = [5i64, 10, 25];
    if let Some(a) = data.get("presets").and_then(|v| v.as_array()) {
        for (i, v) in a.iter().take(3).enumerate() {
            if let Some(m) = v.as_i64() {
                out[i] = m.clamp(1, 600);
            }
        }
    }
    out
}

/// How long the finished alarm flashes before it just stays red.
const FLASH_MS: i64 = 60_000;

/// The finished alarm at `now`: how strong the red is, and how long until it changes (None: it
/// stays as it is, so nothing redraws all night). `done_at` 0 = not known: no flashing.
fn alarm_look(done_at: i64, now: i64) -> (u8, Option<Duration>) {
    let since = now - done_at;
    if done_at <= 0 || !(0..FLASH_MS).contains(&since) {
        return (90, None);
    }
    (if (since / 500) % 2 == 0 { 90 } else { 40 }, Some(Duration::from_millis(500 - (since % 500) as u64)))
}

pub struct Timer;

impl DeskWidget for Timer {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        let sc = text_scale(data);
        let accent = widget_accent(data, Color32::from_rgb(110, 190, 255));
        // Saved state: length (ms), end (epoch ms, 0 = stopped), left when paused (ms), done flag,
        // pomodoro on and which round.
        let len = data["len"].as_i64().unwrap_or(25 * 60_000).max(1000);
        let end = data["end"].as_i64().unwrap_or(0);
        let paused = data["paused"].as_i64().unwrap_or(0);
        let pomodoro = data["pomodoro"].as_bool().unwrap_or(false);
        let round = data["round"].as_i64().unwrap_or(0);
        let mut done = data["done"].as_bool().unwrap_or(false);
        let now = now_ms();
        let running = end > 0;
        let left = if running { end - now } else if paused > 0 { paused } else { len };
        if running && left <= 0 {
            finish(data);
            done = true;
            out.changed = true;
        }
        let full = ui.max_rect();
        let (alarm_alpha, alarm_next) = alarm_look(data["done_at"].as_i64().unwrap_or(0), now);
        if done {
            ui.painter().rect_filled(full, 6.0, Color32::from_rgba_unmultiplied(230, 90, 70, alarm_alpha));
        }
        let label = if pomodoro {
            if round % 2 == 0 { t("Work") } else { t("Break") }
        } else if done {
            t("Time's up!")
        } else {
            "" // (the box's title already says "Timer")
        };
        let p = ui.painter();
        let shown = if running { left } else if paused > 0 { paused } else { data["len"].as_i64().unwrap_or(len) };
        let total = data["len"].as_i64().unwrap_or(len).max(1) as f32;
        // A progress ring that empties as the time runs down, the time inside it.
        let d = (full.width() - 16.0).min(full.height() * 0.52).clamp(60.0, 150.0);
        let centre = Pos2::new(full.center().x, full.min.y + 6.0 + d / 2.0);
        let radius = d / 2.0 - 3.0;
        p.circle_stroke(centre, radius, egui::Stroke::new(5.0_f32, crate::ink::white_alpha(35)));
        let frac = (shown as f32 / total).clamp(0.0, 1.0);
        if frac > 0.0 {
            let steps = ((frac * 90.0).ceil() as usize).max(2);
            let pts: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac * i as f32 / steps as f32;
                    centre + egui::vec2(a.cos(), a.sin()) * radius
                })
                .collect();
            p.add(egui::Shape::line(pts, egui::Stroke::new(5.0_f32, accent)));
        }
        let big = (d * 0.27).clamp(16.0, 40.0) * sc.min(1.3);
        // Stopped (not Pomodoro): a click on the time lets you type the minutes.
        let eid = ui.id().with("timer-edit");
        let mut text_edit: Option<String> = ui.ctx().data(|d| d.get_temp(eid));
        let can_edit = !running && !pomodoro && paused == 0;
        let time_rect = egui::Rect::from_center_size(centre, egui::vec2(radius * 1.6, big * 1.4));
        if text_edit.is_some() && !can_edit {
            text_edit = None;
        }
        if let Some(mut s) = text_edit.take() {
            let r = ui.put(time_rect, egui::TextEdit::singleline(&mut s).font(egui::FontId::proportional(big * 0.8)).horizontal_align(egui::Align::Center).frame(false).hint_text("min"));
            let digits: String = s.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
            if !r.has_focus() && !r.gained_focus() && !r.lost_focus() {
                r.request_focus();
                ui.ctx().request_repaint(); // once, so the cursor shows
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if enter {
                if let Ok(m) = digits.parse::<i64>() {
                    if m > 0 {
                        data["len"] = json!(m.clamp(1, 600) * 60_000);
                        data["paused"] = json!(0);
                        data["done"] = json!(false);
                        out.changed = true;
                    }
                }
                ui.ctx().data_mut(|d| d.remove::<String>(eid));
                ui.ctx().request_repaint(); // once, to show the time again
            } else if esc || (r.lost_focus() && !enter) {
                ui.ctx().data_mut(|d| d.remove::<String>(eid));
                ui.ctx().request_repaint();
            } else {
                ui.ctx().data_mut(|d| d.insert_temp(eid, digits));
            }
        } else {
            ui.painter().text(centre + egui::vec2(0.0, if label.is_empty() { 0.0 } else { 4.0 }), egui::Align2::CENTER_CENTER, mmss(shown), egui::FontId::proportional(big), crate::ink::strong());
            if can_edit {
                let resp = ui.interact(time_rect, ui.id().with("timer-time"), Sense::click()).on_hover_text(t("Click to type the minutes"));
                if resp.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(eid, (shown / 60_000).to_string()));
                    ui.ctx().request_repaint();
                }
            }
        }
        let p = ui.painter();
        if !label.is_empty() {
            p.text(centre - egui::vec2(0.0, big * 0.62), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(12.0 * sc), crate::ink::gray(200));
        }
        let bar_y = centre.y + d / 2.0 - 2.0;
        // Buttons, centred under the time: Start / Pause / Resume (filled, the accent colour) and
        // Reset (outlined), then the preset lengths as small rounded chips (the current one marked).
        let start_label = if running { t("Pause") } else if paused > 0 { t("Resume") } else { t("Start") };
        let (bw, bh, gap) = (96.0 * sc, 30.0 * sc, 10.0 * sc);
        let row_y = bar_y + 12.0;
        let bx = full.center().x - bw - gap / 2.0;
        let start_rect = egui::Rect::from_min_size(Pos2::new(bx, row_y), egui::vec2(bw, bh));
        let reset_rect = egui::Rect::from_min_size(Pos2::new(bx + bw + gap, row_y), egui::vec2(bw, bh));
        if pill(ui, start_rect, start_label, Some(accent), false, sc, "timer-start").clicked() {
            if running {
                data["paused"] = json!((end - now).max(0));
                data["end"] = json!(0);
            } else {
                let l = if paused > 0 { paused } else { data["len"].as_i64().unwrap_or(len) };
                data["end"] = json!(now + l);
                data["paused"] = json!(0);
                data["done"] = json!(false);
            }
            out.changed = true;
        }
        if pill(ui, reset_rect, t("Reset"), None, false, sc, "timer-reset").clicked() {
            data["end"] = json!(0);
            data["paused"] = json!(0);
            data["done"] = json!(false);
            if pomodoro {
                data["round"] = json!(0);
                data["len"] = json!(pomodoro_len(data, 0));
            }
            out.changed = true;
        }
        let chips_y = row_y + bh + 10.0 * sc;
        if !pomodoro && !running && chips_y + 24.0 * sc <= full.max.y {
            let (cw, ch, cg) = (64.0 * sc, 24.0 * sc, 8.0 * sc);
            let x0 = full.center().x - (3.0 * cw + 2.0 * cg) / 2.0;
            let current = data["len"].as_i64().unwrap_or(len);
            for (i, m) in presets(data).into_iter().enumerate() {
                let r = egui::Rect::from_min_size(Pos2::new(x0 + i as f32 * (cw + cg), chips_y), egui::vec2(cw, ch));
                let on = current == m * 60_000 && paused == 0;
                if pill(ui, r, &tf("{} min", &[&m]), None, on, sc * 0.9, ("timer-preset", m)).clicked() {
                    data["len"] = json!(m * 60_000);
                    data["paused"] = json!(0);
                    data["done"] = json!(false);
                    out.changed = true;
                }
            }
        }
        // A click anywhere stops the flashing.
        if done && ui.interact(full, ui.id().with("timer-ack"), Sense::click()).clicked() {
            data["done"] = json!(false);
            out.changed = true;
        }
        out.repaint_after = if running {
            Some(Duration::from_millis((left % 1000).clamp(50, 1000) as u64))
        } else if done {
            alarm_next
        } else {
            None
        };
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        let mut pomodoro = data["pomodoro"].as_bool().unwrap_or(false);
        if ui.checkbox(&mut pomodoro, t("Pomodoro: work and short rests in turn, a longer rest every fourth time")).changed() {
            data["pomodoro"] = json!(pomodoro);
            data["round"] = json!(0);
            data["len"] = json!(pomodoro_len(data, 0));
            data["end"] = json!(0);
            data["paused"] = json!(0);
            changed = true;
        }
        if pomodoro {
            for (key, default, label) in [("work", 25, t("Work")), ("short", 5, t("Break")), ("long", 15, t("Long break"))] {
                let mut mins = data[key].as_i64().unwrap_or(default).clamp(1, 600);
                ui.horizontal(|ui| {
                    ui.label(label);
                    if ui.add(egui::DragValue::new(&mut mins).range(1..=600).suffix(" min")).changed() {
                        data[key] = json!(mins);
                        // A round that has not started takes the new length at once.
                        if data["end"].as_i64().unwrap_or(0) == 0 && data["paused"].as_i64().unwrap_or(0) == 0 {
                            data["len"] = json!(pomodoro_len(data, data["round"].as_i64().unwrap_or(0)));
                        }
                        changed = true;
                    }
                });
            }
        } else {
            let mut p3 = presets(data);
            ui.horizontal(|ui| {
                ui.label(t("Quick lengths (minutes)"));
                let mut edited = false;
                for v in p3.iter_mut() {
                    edited |= ui.add(egui::DragValue::new(v).range(1..=600)).changed();
                }
                if edited {
                    data["presets"] = json!(p3);
                    changed = true;
                }
            });
            let mut mins = (data["len"].as_i64().unwrap_or(25 * 60_000) / 60_000).max(1);
            ui.horizontal(|ui| {
                ui.label(t("Countdown length"));
                if ui.add(egui::DragValue::new(&mut mins).range(1..=600).suffix(" min")).changed() {
                    data["len"] = json!(mins * 60_000);
                    data["paused"] = json!(0);
                    changed = true;
                }
            });
        }
        ui.separator();
        changed |= look_settings(ui, data, true);
        changed
    }
}

/// A rounded button drawn on the widget: filled with `fill` (the main action), or outlined (with
/// `selected`, outlined in the text colour and lightly filled). Lighter on hover, darker pressed.
fn pill(ui: &mut Ui, r: egui::Rect, text: &str, fill: Option<Color32>, selected: bool, sc: f32, id: impl std::hash::Hash) -> egui::Response {
    let resp = ui.interact(r, ui.id().with(id), Sense::click());
    let p = ui.painter();
    let radius = r.height() / 2.0;
    let k = if resp.is_pointer_button_down_on() { 0.8 } else if resp.hovered() { 1.15 } else { 1.0 };
    let shade = |c: Color32| {
        let [cr, cg, cb, ca] = c.to_array();
        let f = |v: u8| ((v as f32 * k).round().clamp(0.0, 255.0)) as u8;
        Color32::from_rgba_premultiplied(f(cr), f(cg), f(cb), ca)
    };
    let text_colour = match fill {
        Some(c) => {
            p.rect_filled(r, radius, shade(c));
            // Dark text on a light accent, white on a dark one.
            let [cr, cg, cb, _] = c.to_array();
            if (cr as f32 * 0.299 + cg as f32 * 0.587 + cb as f32 * 0.114) > 135.0 { Color32::from_gray(20) } else { Color32::WHITE }
        }
        None => {
            // A see-through fill that contrasts with the text: dark behind white text, light behind
            // dark text (bright wallpapers), so the label reads on any backdrop.
            let a = if resp.hovered() { 110 } else if selected { 95 } else { 70 };
            let bg = if crate::ink::is_dark() { Color32::from_white_alpha(a + 40) } else { Color32::from_black_alpha(a) };
            p.rect_filled(r, radius, bg);
            let line = if selected { crate::ink::strong() } else { crate::ink::white_alpha(90) };
            p.rect_stroke(r, radius, egui::Stroke::new(1.0_f32, line), egui::StrokeKind::Inside);
            crate::ink::strong()
        }
    };
    p.text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.5 * sc), text_colour);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pomodoro_lengths() {
        let d = json!({});
        let mins: Vec<i64> = (0..8).map(|r| pomodoro_len(&d, r) / 60_000).collect();
        assert_eq!(mins, [25, 5, 25, 5, 25, 5, 25, 15]);
        let own = json!({"work": 50, "short": 10, "long": 30});
        assert_eq!((pomodoro_len(&own, 0), pomodoro_len(&own, 1), pomodoro_len(&own, 7)), (3_000_000, 600_000, 1_800_000));
    }

    #[test]
    fn the_alarm_flashes_for_a_minute_at_most() {
        assert_eq!(alarm_look(1000, 1000), (90, Some(Duration::from_millis(500))));
        assert_eq!(alarm_look(1000, 1700), (40, Some(Duration::from_millis(300))));
        assert_eq!(alarm_look(1000, 1000 + FLASH_MS), (90, None));
        assert_eq!(alarm_look(0, 5000), (90, None));
    }
}
