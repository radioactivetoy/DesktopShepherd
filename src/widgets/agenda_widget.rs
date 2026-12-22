//! The Agenda widget (online calendars): month, week and list views, details and settings. The data lives in agenda.rs.

use super::*;

/// A colour per calendar link (dots in the list) until one is chosen in the settings.
const CAL_COLORS: [Color32; 6] = [
    Color32::from_rgb(90, 170, 255),
    Color32::from_rgb(110, 220, 120),
    Color32::from_rgb(255, 170, 80),
    Color32::from_rgb(240, 110, 170),
    Color32::from_rgb(180, 140, 255),
    Color32::from_rgb(255, 220, 90),
];

pub(super) struct Agenda;

fn agenda_urls(data: &Value) -> Vec<String> {
    data.get("urls").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|u| u.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// Where a calendar's own name and colour are kept in the widget data: under a fingerprint of its
/// link (FNV-1a), never the link itself, which is a secret and only belongs in "urls".
fn calendar_key(url: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The name the person gave a calendar, if any.
fn own_name<'a>(data: &'a Value, url: &str) -> Option<&'a str> {
    data.get("calendars")?.get(calendar_key(url))?.get("name")?.as_str().filter(|s| !s.trim().is_empty())
}

/// The colour of the calendar at place `i`: the chosen one, else the one of its place.
fn calendar_colour(data: &Value, url: &str, i: usize) -> Color32 {
    data.get("calendars").and_then(|c| c.get(calendar_key(url))).and_then(|c| c.get("colour")).and_then(|c| c.as_str()).and_then(super::parse_hex).unwrap_or(CAL_COLORS[i % CAL_COLORS.len()])
}

/// The server's name of a link: enough to tell links apart, without the secret rest.
fn server_of(url: &str) -> &str {
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or("");
    host.rsplit('@').next().unwrap_or(host)
}

/// A typed link as it is kept: "https://" is added to what looks like an address; else why it
/// is refused.
fn calendar_link(typed: &str) -> Result<String, &'static str> {
    let link = typed.trim();
    if let Some((scheme, _)) = link.split_once("://") {
        return match scheme.to_ascii_lowercase().as_str() {
            "https" | "webcal" | "webcals" => Ok(link.to_string()),
            _ => Err(t("Calendar links must start with https://")),
        };
    }
    let has_dot = link.split(['/', '?', '#']).next().is_some_and(|host| host.contains('.'));
    super::links::normalize_url(link).filter(|_| has_dot).ok_or_else(|| t("That doesn't look like a web address."))
}

/// The web links (http and https only) in an event's text, each once, at most eight.
fn find_links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // (Calendars that send HTML write "&" as "&amp;".)
    for word in text.split(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"')) {
        // (ASCII lower case keeps every byte where it was.)
        let low = word.to_ascii_lowercase();
        let Some(at) = low.find("https://").into_iter().chain(low.find("http://")).min() else { continue };
        let mut link = word[at..].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', ']', '}']);
        // A closing bracket belongs to the sentence unless the link opened one.
        while link.ends_with(')') && link.matches('(').count() < link.matches(')').count() {
            link = link[..link.len() - 1].trim_end_matches(['.', ',']);
        }
        let link = link.replace("&amp;", "&");
        let named = link.split_once("://").is_some_and(|(_, rest)| rest.starts_with(|c: char| c.is_alphanumeric()));
        if named && !out.contains(&link) && out.len() < 8 {
            out.push(link);
        }
    }
    out
}

impl DeskWidget for Agenda {
    fn needs_setup(&self) -> bool {
        true
    }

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
        // A failing link: draw again when its next try is due.
        if let Some(due) = failing(&cals).and_then(|(_, tr)| tr.until_retry(chrono::Local::now())) {
            out.repaint_after = out.repaint_after.map(|r| r.min(due));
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
            .map(|(c, u)| own_name(data, u).map(str::to_string).or_else(|| c.name.clone()).unwrap_or_else(|| server_of(u).to_string()))
            .collect();
        let colours: Vec<Color32> = urls.iter().enumerate().map(|(i, u)| calendar_colour(data, u, i)).collect();
        // 0 = month, 1 = week, 2 = agenda list (the dots at the bottom switch).
        let view = data.get("view").and_then(|v| v.as_u64()).unwrap_or(2).min(2) as usize;
        let full = ui.max_rect();
        let content = egui::Rect::from_min_max(full.min, Pos2::new(full.max.x, full.max.y - 16.0));
        // (The details hold calendar numbers: a changed or reordered list of links starts afresh.)
        let did = ui.make_persistent_id(("agenda-details", &urls));
        let details: Option<AgendaDetails> = ui.ctx().data(|d| d.get_temp(did));
        let mut open: Option<AgendaDetails> = None;
        let mut close_details = false;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(content).layout(egui::Layout::top_down(egui::Align::Min)));
        match &details {
            Some(d) => close_details = agenda_details(&mut child, d, &names, &colours, sc),
            None => {
                match view {
                    0 => agenda_month(&mut child, &cals, &colours, &mut open, sc, acc),
                    1 => agenda_week(&mut child, &cals, &colours, &mut open, sc, acc),
                    _ => agenda_list(&mut child, &cals, &colours, days, &mut open, sc),
                }
                if let Some((failed, tr)) = failing(&cals) {
                    let first = cals.iter().find_map(|c| c.error.as_deref()).unwrap_or_default();
                    let what = if tr.offline { t("No connection").to_string() } else { tf("{} calendar(s) not updated", &[&failed]) };
                    super::problem_line(&mut child, &what, &tr, sc, first);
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
        let names = [t("Month").to_string(), t("Week").to_string(), t("Agenda").to_string()];
        if let Some(i) = super::page_dots(ui, full.center().x, full.max.y - 7.0, view, &names, ui.id().with("agenda-dot")) {
            data["view"] = json!(i);
            out.changed = true;
            ui.ctx().data_mut(|d| d.remove::<AgendaDetails>(did));
            ui.ctx().request_repaint();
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
        agenda_edit(ui, data, &urls, &cals, days)
    }
}

/// The colour of calendar number `i`.
fn colour_at(colours: &[Color32], i: usize) -> Color32 {
    colours.get(i).copied().unwrap_or(CAL_COLORS[i % CAL_COLORS.len()])
}

/// The links that are failing, together: how many, since the first of them, until the next try.
fn failing(cals: &[crate::agenda::CalView]) -> Option<(usize, super::Trouble)> {
    let mut all = cals.iter().filter_map(|c| c.trouble);
    let first = all.next()?;
    Some(all.fold((1, first), |(n, a), b| (n + 1, super::Trouble { since: a.since.min(b.since), retry: a.retry.min(b.retry), offline: a.offline && b.offline })))
}

/// The agenda's settings (in the settings window): calendar links and options. Returns true if
/// the saved data changed.
fn agenda_edit(ui: &mut Ui, data: &mut Value, urls: &[String], cals: &[crate::agenda::CalView], days: i64) -> bool {
    let mut out = WidgetOutput::default();
    egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.label(egui::RichText::new(t("Calendar links (iCal / .ics)")).strong());
            let mut remove = None;
            let id = ui.make_persistent_id("agenda-links");
            let moved = crate::reorder::rows(ui, id, urls.len(), |ui, i| {
                let u = &urls[i];
                let key = calendar_key(u);
                let c = calendar_colour(data, u, i);
                let mut rgb = [c.r(), c.g(), c.b()];
                if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
                    calendar_entry(data, &key).insert("colour".into(), json!(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])));
                    out.changed = true;
                }
                let feed = cals.get(i).and_then(|c| c.name.clone()).unwrap_or_else(|| server_of(u).to_string());
                let mut name = data.get("calendars").and_then(|c| c.get(&key)).and_then(|c| c.get("name")).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let field = egui::TextEdit::singleline(&mut name).hint_text(feed).desired_width(220.0).char_limit(40);
                if ui.add(field).on_hover_text(t("The full link stays on this PC only: in your layout file and its backups.")).changed() {
                    let entry = calendar_entry(data, &key);
                    if name.is_empty() {
                        entry.remove("name");
                    } else {
                        entry.insert("name".into(), json!(name));
                    }
                    out.changed = true;
                }
                if ui.small_button(t("Remove")).clicked() {
                    remove = Some(i);
                }
            });
            out.changed |= crate::reorder::apply(data, "urls", moved);
            if let Some(i) = remove {
                if let Some(a) = data.get_mut("urls").and_then(|v| v.as_array_mut()) {
                    if i < a.len() {
                        a.remove(i);
                        out.changed = true;
                        if let (Some(u), Some(all)) = (urls.get(i), data.get_mut("calendars").and_then(|c| c.as_object_mut())) {
                            all.remove(&calendar_key(u));
                        }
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
            let eid = nid.with("why-not");
            if add && !new.trim().is_empty() {
                match calendar_link(&new) {
                    Ok(link) => {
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
                        ui.ctx().data_mut(|d| d.remove::<String>(eid));
                    }
                    Err(why) => ui.ctx().data_mut(|d| d.insert_temp(eid, why.to_string())),
                }
            }
            if let Some(why) = ui.ctx().data(|d| d.get_temp::<String>(eid)) {
                ui.colored_label(Color32::from_rgb(235, 110, 90), why);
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
            ui.separator();
            out.changed |= look_settings(ui, data, true);
            ui.separator();
            if ui.button(t("Refresh now")).clicked() {
                crate::agenda::request_refresh();
            }
            ui.label(egui::RichText::new(t("Calendars are downloaded every 30 minutes while this widget is shown.")).size(11.0).color(crate::ink::gray(150)));
    });
    out.changed
}


/// The saved name and colour of one calendar, to write to.
fn calendar_entry<'a>(data: &'a mut Value, key: &str) -> &'a mut serde_json::Map<String, Value> {
    if !data.get("calendars").is_some_and(|c| c.is_object()) {
        data["calendars"] = json!({});
    }
    let entry = &mut data["calendars"][key];
    if !entry.is_object() {
        *entry = json!({});
    }
    match entry {
        Value::Object(o) => o,
        _ => unreachable!("made an object just above"),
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
fn agenda_nav(ui: &mut Ui, title: &str, sc: f32, away: bool) -> Option<i32> {
    let mut step = None;
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new(egui::RichText::new("‹").size(18.0 * sc).color(crate::ink::strong())).frame(false)).clicked() {
            step = Some(-1);
        }
        // Paged away from now: a small "Today" pill brings you back.
        let pill_w = if away { 54.0 * sc } else { 0.0 };
        if away {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(pill_w - 4.0, 18.0 * sc), Sense::click());
            ui.painter().rect_filled(r, 9.0, crate::ink::white_alpha(if resp.hovered() { 55 } else { 30 }));
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, t("Today"), egui::FontId::proportional(11.5 * sc), crate::ink::strong());
            if resp.clicked() {
                step = Some(0);
            }
        }
        let w = (ui.available_width() - 24.0 * sc - pill_w).max(40.0);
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
fn agenda_month(ui: &mut Ui, cals: &[crate::agenda::CalView], colours: &[Color32], open: &mut Option<AgendaDetails>, sc: f32, acc: Color32) {
    use chrono::{Datelike, NaiveDate};
    let today = chrono::Local::now().date_naive();
    let sid = ui.make_persistent_id("agenda-month");
    let mut shift: i32 = ui.ctx().data(|d| d.get_temp(sid)).unwrap_or(0);
    let months = today.year() * 12 + today.month0() as i32 + shift;
    let (y, m) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
    let Some(first) = NaiveDate::from_ymd_opt(y, m, 1) else { return };
    match agenda_nav(ui, &crate::i18n::month_year(first), sc, shift != 0) {
        Some(0) => shift = 0,
        Some(s) => shift += s,
        None => {}
    }
    ui.ctx().data_mut(|d| d.insert_temp(sid, shift));
    let cw = ui.available_width() / 7.0;
    // Room for a short list of the chosen day's events under the grid.
    let preview_h = if ui.available_height() > 330.0 * sc { 64.0 * sc } else { 0.0 };
    // Rows shrink with the box (never taller than the room): number, dots and fonts follow the row height.
    let ch = ((ui.available_height() - 30.0 * sc - preview_h) / 6.0).clamp(12.0, 44.0);
    let small = ch < 28.0;
    let pid = ui.make_persistent_id("agenda-month-sel");
    let chosen: chrono::NaiveDate = ui.ctx().data(|d| d.get_temp(pid)).unwrap_or(today);
    let (head, _) = ui.allocate_exact_size(egui::vec2(cw * 7.0, 16.0 * sc), Sense::hover());
    let first_day = crate::regional::get().first_day;
    for (i, n) in [0, 1, 2, 3, 4, 5, 6].map(|i| crate::i18n::weekday_short(first_day + i)).iter().enumerate() {
        ui.painter().text(Pos2::new(head.min.x + cw * (i as f32 + 0.5), head.center().y), egui::Align2::CENTER_CENTER, *n, egui::FontId::proportional(11.0 * sc), crate::ink::gray(200));
    }
    let lead = crate::regional::week_column(first, first_day) as i64;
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
        let num_c = if small { Pos2::new(r.center().x, r.min.y + ch * 0.4) } else { Pos2::new(r.center().x, r.min.y + (ch * 0.42).min(14.0)) };
        let ring = if small { (ch * 0.4).min(9.5) } else { 9.5 };
        if preview_h > 0.0 && day == chosen && day != today {
            ui.painter().circle_stroke(num_c, ring, egui::Stroke::new(1.2_f32, acc));
        }
        if day == today {
            ui.painter().circle_filled(num_c, ring, acc);
        }
        ui.painter().text(num_c, egui::Align2::CENTER_CENTER, day.day().to_string(), egui::FontId::proportional((12.5 * sc).min(if small { ch * 0.6 } else { 99.0 })), if day == today { on_accent(acc, crate::ink::gray(255)) } else { crate::ink::gray(230) });
        // One dot per calendar with events that day (at most three).
        let mut seen: Vec<usize> = Vec::new();
        for (ci, _) in evs.iter() {
            if !seen.contains(ci) && seen.len() < 3 {
                seen.push(*ci);
            }
        }
        // Under the number, always inside the row (so never on the next row's number).
        let dy = if small { r.min.y + ch * 0.86 } else { (num_c.y + 11.0).min(r.max.y - 3.0) };
        let dot_r = if small { 1.6 } else { 2.2 };
        for (k, ci) in seen.iter().enumerate() {
            let x = r.center().x + (k as f32 - (seen.len() as f32 - 1.0) / 2.0) * 6.0;
            ui.painter().circle_filled(Pos2::new(x, dy), dot_r, colour_at(colours, *ci));
        }
        if resp.clicked() {
            if preview_h > 0.0 {
                // With a preview: the click picks the day (a second click opens its details).
                if day == chosen && !evs.is_empty() {
                    *open = Some((agenda_day_title(day), own_events(evs)));
                }
                ui.ctx().data_mut(|d| d.insert_temp(pid, day));
                ui.ctx().request_repaint();
            } else if !evs.is_empty() {
                *open = Some((agenda_day_title(day), own_events(evs)));
            }
        }
    }
    if preview_h > 0.0 {
        let evs: DayEvents<'_> = if chosen >= grid_first && chosen < grid_first + chrono::Duration::days(42) { day_lists[(chosen - grid_first).num_days() as usize].clone() } else { Vec::new() };
        ui.add_space(4.0);
        ui.label(egui::RichText::new(agenda_day_title(chosen)).size(11.5 * sc).strong().color(crate::ink::gray(200)));
        if evs.is_empty() {
            ui.label(egui::RichText::new(t("Nothing planned")).size(12.0 * sc).color(crate::ink::gray(150)));
        }
        for (k, (ci, e)) in evs.iter().take(3).enumerate() {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 17.0 * sc), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, 3.0, crate::ink::white_alpha(22));
            }
            ui.painter().rect_filled(egui::Rect::from_min_size(Pos2::new(r.min.x + 1.0, r.min.y + 2.0), egui::vec2(3.0, r.height() - 4.0)), 1.5, colour_at(colours, *ci));
            let when = if e.all_day { String::new() } else { format!("{}  ", crate::regional::time(&e.start)) };
            let g = ui.painter().layout_no_wrap(format!("{when}{}", e.title), egui::FontId::proportional(12.5 * sc), crate::ink::gray(230));
            ui.painter().with_clip_rect(r).galley(Pos2::new(r.min.x + 9.0, r.center().y - g.size().y / 2.0), g, crate::ink::strong());
            if resp.clicked() {
                *open = Some((agenda_day_title(chosen), vec![(*ci, (**e).clone())]));
            }
            let _ = k;
        }
        if evs.len() > 3 {
            ui.label(egui::RichText::new(format!("+{}", evs.len() - 3)).size(11.5 * sc).color(crate::ink::gray(170)));
        }
    }
}

/// Week view: seven columns, each day's events as small coloured chips; a click on a chip shows
/// that event, a click on a day's name shows the whole day.
fn agenda_week(ui: &mut Ui, cals: &[crate::agenda::CalView], colours: &[Color32], open: &mut Option<AgendaDetails>, sc: f32, acc: Color32) {
    use chrono::Datelike;
    let today = chrono::Local::now().date_naive();
    let sid = ui.make_persistent_id("agenda-week");
    let mut shift: i64 = ui.ctx().data(|d| d.get_temp(sid)).unwrap_or(0);
    let start = today - chrono::Duration::days(crate::regional::week_column(today, crate::regional::get().first_day) as i64) + chrono::Duration::weeks(shift);
    let end = start + chrono::Duration::days(6);
    let title = if start.month() == end.month() {
        format!("{} – {} {}", start.day(), end.day(), crate::i18n::month_name(end.month()))
    } else {
        format!("{} – {}", crate::i18n::short_date(start), crate::i18n::short_date(end))
    };
    match agenda_nav(ui, &title, sc, shift != 0) {
        Some(0) => shift = 0,
        Some(s) => shift += s as i64,
        None => {}
    }
    ui.ctx().data_mut(|d| d.insert_temp(sid, shift));
    let cw = ui.available_width() / 7.0;
    let top = ui.cursor().min.y;
    let height = (ui.available_height() - 4.0).max(40.0);
    let (area, _) = ui.allocate_exact_size(egui::vec2(cw * 7.0, height), Sense::hover());
    let chip_h = 30.0 * sc;
    let day_lists = agenda_days(cals, start, 7);
    for i in 0..7 {
        let day = start + chrono::Duration::days(i);
        let col = egui::Rect::from_min_size(Pos2::new(area.min.x + cw * i as f32, top), egui::vec2(cw, height));
        if i > 0 {
            ui.painter().line_segment([col.left_top(), col.left_bottom()], egui::Stroke::new(1.0_f32, crate::ink::white_alpha(18)));
        }
        let evs = &day_lists[i as usize];
        if day == today {
            ui.painter().rect_filled(col.shrink2(egui::vec2(1.0, 0.0)), 4.0, acc.linear_multiply(0.12));
        }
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
            let color = colour_at(colours, *ci);
            let resp = ui.interact(r, ui.id().with(("agenda-chip", day, k)), Sense::click());
            ui.painter().rect_filled(r, 4.0, color.linear_multiply(if resp.hovered() { 0.75 } else { 0.5 }));
            // The time on top, the title wrapped below it (two lines at most); all-day: the title only.
            let timed = !(e.all_day || e.start.date() != day);
            let inner = r.shrink2(egui::vec2(3.0, 1.0));
            let clip = ui.painter().with_clip_rect(r.shrink(1.0));
            let mut y = inner.min.y;
            if timed {
                let lay = |text: String| ui.painter().layout_no_wrap(text, egui::FontId::proportional(10.0 * sc), crate::ink::gray(235));
                let mut tg = lay(crate::regional::time(&e.start));
                if tg.size().x > inner.width() {
                    // "3:05 PM" doesn't fit a narrow column: "3:05p" does.
                    use chrono::Timelike;
                    tg = lay(crate::regional::narrow_time(e.start.hour(), e.start.minute(), crate::regional::get().h24));
                }
                y += tg.size().y;
                clip.galley(inner.min, tg, crate::ink::strong());
            }
            let mut job = egui::text::LayoutJob::simple(e.title.clone(), egui::FontId::proportional(10.5 * sc), crate::ink::strong(), inner.width());
            job.wrap.max_rows = if timed { 1 } else { 2 };
            job.wrap.break_anywhere = true;
            job.wrap.overflow_character = Some('…');
            let g = ui.painter().layout_job(job);
            clip.galley(Pos2::new(inner.min.x, y), g, crate::ink::strong());
            if resp.clicked() {
                *open = Some((agenda_day_title(day), vec![(*ci, (**e).clone())]));
            }
            resp.on_hover_text(if timed { format!("{} {}", crate::regional::time(&e.start), e.title) } else { e.title.clone() });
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
fn agenda_list(ui: &mut Ui, cals: &[crate::agenda::CalView], colours: &[Color32], days: i64, open: &mut Option<AgendaDetails>, sc: f32) {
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
    let status_h = if cals.iter().any(|c| c.error.is_some() || c.truncated || (c.loading && c.events.is_empty())) { 20.0 * sc.max(1.0) } else { 0.0 };
    egui::ScrollArea::vertical().max_height((ui.available_height() - status_h).max(30.0)).auto_shrink([false, true]).show(ui, |ui| {
        if rows.is_empty() && cals.iter().all(|c| !c.loading) {
            ui.label(egui::RichText::new(tf("Nothing in the next {} days.", &[&days])).size(13.0 * sc).color(crate::ink::gray(190)));
        }
        // The titles start after the times ("12:00 PM" needs more room than "12:00").
        let noon = crate::regional::time_of_day(12, 0, crate::regional::get().h24);
        let title_x = (14.0 + ui.painter().layout_no_wrap(noon, egui::FontId::proportional(12.5 * sc), Color32::WHITE).size().x + 8.0).max(62.0);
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
            ui.painter().circle_filled(Pos2::new(r.min.x + 5.0, r.center().y), 3.5, colour_at(colours, *ci));
            let when = if e.all_day { t("all day").to_string() } else { crate::regional::time(&e.start) };
            ui.painter().text(Pos2::new(r.min.x + 14.0, r.center().y), egui::Align2::LEFT_CENTER, when, egui::FontId::proportional(12.5 * sc), crate::ink::gray(185));
            let happening = !e.all_day && e.start <= now && now < e.end;
            let g = ui.painter().layout_no_wrap(e.title.clone(), egui::FontId::proportional(13.0 * sc), if happening { crate::ink::strong() } else { crate::ink::gray(230) });
            let text_r = egui::Rect::from_min_max(Pos2::new(r.min.x + title_x, r.min.y), r.max);
            ui.painter().with_clip_rect(text_r).galley(Pos2::new(text_r.min.x, r.center().y - g.size().y / 2.0), g, crate::ink::strong());
            if resp.clicked() {
                *open = Some((agenda_day_title(*day), vec![(*ci, (*e).clone())]));
            }
        }
    });
}

/// The details of one or more events. Returns true when "‹ Back" was clicked.
fn agenda_details(ui: &mut Ui, (heading, evs): &AgendaDetails, names: &[String], colours: &[Color32], sc: f32) -> bool {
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
                ui.painter().circle_filled(r.center(), 4.0, colour_at(colours, *ci));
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
                    &[&format!("{}, {}", wd_date(e.start.date()), crate::regional::time(&e.start)), &format!("{}, {}", wd_date(e.end.date()), crate::regional::time(&e.end))],
                )
            } else if e.end > e.start {
                format!("{}, {} – {}", wd_date(e.start.date()), crate::regional::time(&e.start), crate::regional::time(&e.end))
            } else {
                format!("{}, {}", wd_date(e.start.date()), crate::regional::time(&e.start))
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
            for link in find_links(&format!("{}\n{}", e.location, e.description)) {
                let text = egui::RichText::new(&link).size(12.5 * sc).underline().color(crate::ink::adapt(Color32::from_rgb(130, 190, 255)));
                if ui.add(egui::Label::new(text).truncate().sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(link.as_str()).clicked() {
                    crate::desktop::open_item(&link);
                }
            }
        }
    });
    back
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_link_is_completed_or_refused() {
        assert_eq!(calendar_link(" calendar.example.com/private/x.ics ").as_deref(), Ok("https://calendar.example.com/private/x.ics"));
        assert_eq!(calendar_link("webcal://a.b/c").as_deref(), Ok("webcal://a.b/c"));
        for bad in ["http://a.b/c", "file:///c:/x.ics", "holidays", "my calendar.ics", "c:\\x.ics"] {
            assert!(calendar_link(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn links_in_an_event() {
        let text = "Join <https://meet.example.com/a?b=1&amp;c=2>. See (http://x.org/y), or HTTPS://z.net/w_(1) not ftp://no.pe https:// https://x.org/y.";
        assert_eq!(find_links(text), ["https://meet.example.com/a?b=1&c=2", "http://x.org/y", "HTTPS://z.net/w_(1)", "https://x.org/y"]);
        assert!(find_links("javascript:alert(1) no links").is_empty());
    }

    #[test]
    fn name_and_colour_follow_the_link_not_the_place() {
        let url = "https://a.b/secret";
        let mut data = json!({});
        assert_eq!(calendar_colour(&data, url, 1), CAL_COLORS[1]);
        calendar_entry(&mut data, &calendar_key(url)).insert("colour".into(), json!("#010203"));
        assert_eq!(calendar_colour(&data, url, 1), Color32::from_rgb(1, 2, 3));
        assert!(!data.to_string().contains("secret"));
        assert_eq!(server_of("https://user:pw@a.b?token=1"), "a.b");
    }
}
