//! "Add a widget": a window of cards, one per widget, each with a small drawing of it, its name and
//! a line about what it does. The drawings are painted here with made-up content: no live widget,
//! no picture files, nothing read and nothing asked over the network.

use super::*;
use egui::{Align2, Color32, CornerRadius, Painter, Stroke, StrokeKind};

/// The window, while it is open: where the widget chosen in it will go. The place is kept here (not
/// in `UiState::new_place`, which forgets after two minutes) so the person can take their time;
/// closing the window forgets it.
pub(super) struct Gallery {
    place: Option<NewPlace>,
    /// Bring the window to the front on its next pass.
    focus: bool,
}

/// One widget's card: its id in `widgets::REGISTRY`, what it does, and its drawing.
struct Card {
    id: &'static str,
    about: &'static str,
    draw: fn(&Painter, Rect),
}

const CARDS: &[Card] = &[
    Card { id: "clock", about: "The time and the date", draw: draw_clock },
    Card { id: "note", about: "Jot something down", draw: draw_note },
    Card { id: "sketch", about: "Draw with the mouse or a pen", draw: draw_sketch },
    Card { id: "sysmon", about: "How busy the processor and memory are", draw: draw_sysmon },
    Card { id: "laptop", about: "Battery, network and devices", draw: draw_computer },
    Card { id: "media", about: "What is playing, with its buttons", draw: draw_media },
    Card { id: "weather", about: "The forecast for places you choose", draw: draw_weather },
    Card { id: "timer", about: "A countdown for a few minutes", draw: draw_timer },
    Card { id: "calendar", about: "The month at a glance", draw: draw_calendar },
    Card { id: "todo", about: "Tasks to tick off", draw: draw_todo },
    Card { id: "agenda", about: "What is coming up in your calendars", draw: draw_agenda },
    Card { id: "picture", about: "Your photos, one or a slideshow", draw: draw_picture },
    Card { id: "links", about: "Your websites, one click away", draw: draw_links },
    Card { id: "recent", about: "The files you used last", draw: draw_recent },
    Card { id: "shelf", about: "Hold files for a moment, then drag them out together", draw: draw_shelf },
    Card { id: "countdown", about: "The days left until a date", draw: draw_countdown },
    Card { id: "quotes", about: "Share prices and exchange rates", draw: draw_quotes },
    Card { id: "search", about: "Find and open what is on your desktop", draw: draw_search },
];

/// The cards' lines about each widget (for the translation test).
#[cfg(test)]
pub(super) fn abouts() -> Vec<&'static str> {
    CARDS.iter().map(|c| c.about).collect()
}

const GAP: f32 = 10.0;
const CARD_H: f32 = 190.0;
const PIC_H: f32 = 114.0;

/// How many cards fit side by side in `avail` points, and how wide each one is.
fn columns(avail: f32) -> (usize, f32) {
    let n = (((avail + GAP) / (220.0 + GAP)).floor() as usize).max(1);
    (n, ((avail - (n as f32 - 1.0) * GAP) / n as f32).min(280.0))
}

impl DeskApp {
    /// Opens the gallery (or brings it forward). The new box goes to the place waiting for one (the
    /// menu's spot or the drawn rectangle), if there is one.
    pub(super) fn open_gallery(&mut self) {
        let place = fresh_place(self.ui.new_place.take());
        self.gallery = Some(Gallery { place, focus: true });
    }

    pub(super) fn show_gallery(&mut self) {
        #[cfg(windows)]
        if let Some(mut hosts) = self.hosts.take() {
            let Some((place, focus)) = self.gallery.as_mut().map(|g| (g.place, std::mem::take(&mut g.focus))) else {
                self.hosts = Some(hosts);
                return;
            };
            // In the middle of the screen the new box will be on.
            let s = desktop::system_scale();
            let at = match place {
                Some(NewPlace::At(p)) => p,
                Some(NewPlace::Rect(r)) => r.center(),
                None => Pos2::ZERO, // the main screen
            };
            let work = desktop::work_area_at(at, s);
            let (w, h) = (760.0_f32.min(work.width() - 40.0), 560.0_f32.min(work.height() - 80.0));
            let (x, y) = (work.center().x - w / 2.0, work.center().y - h / 2.0);
            let rect_px = [(x * s) as i32, (y * s) as i32, (w * s) as i32, (h * s) as i32];
            let mut close = false;
            let mut picked = None;
            let force = self.panel_force;
            hosts.panel(GALLERY_PANEL, crate::host::PanelKind::Settings, t("Add a widget"), rect_px, false, force, |pctx| {
                if pctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::bg()).inner_margin(10.0)).show(pctx, |ui| {
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| picked = cards(ui).or(picked));
                });
            });
            if focus {
                hosts.apply(GALLERY_PANEL, &ViewportCommand::Focus);
            }
            if let Some(id) = picked {
                // The place counts from now, not from when the window opened.
                self.ui.new_place = place.map(|p| (p, Instant::now()));
                self.actions.push(Act::NewWidget(id));
                close = true;
            }
            if close {
                hosts.close_panel(GALLERY_PANEL);
                self.gallery = None;
            }
            self.hosts = Some(hosts);
        }
    }
}

/// The grid of cards. Returns the widget clicked.
fn cards(ui: &mut egui::Ui) -> Option<&'static str> {
    let (n, w) = columns(ui.available_width());
    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
    let mut picked = None;
    for row in widgets::REGISTRY.chunks(n) {
        ui.horizontal(|ui| {
            for k in row {
                if card(ui, k, w) {
                    picked = Some(k.id);
                }
            }
        });
    }
    picked
}

/// One card. Returns true when clicked.
fn card(ui: &mut egui::Ui, kind: &widgets::WidgetKind, w: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, CARD_H), Sense::click());
    if !ui.is_rect_visible(r) {
        return resp.clicked();
    }
    let p = ui.painter_at(r);
    let lit = resp.hovered() || resp.has_focus();
    p.rect_filled(r, CornerRadius::same(7), if lit { crate::theme::hover() } else { crate::theme::line().linear_multiply(0.4) });
    let pic = Rect::from_min_size(r.min + Vec2::splat(6.0), Vec2::new(w - 12.0, PIC_H));
    // A small box with the widget in it.
    p.rect_filled(pic, CornerRadius::same(6), crate::theme::deep());
    p.rect_stroke(pic, CornerRadius::same(6), Stroke::new(1.0_f32, crate::theme::line()), StrokeKind::Inside);
    let entry = CARDS.iter().find(|c| c.id == kind.id);
    if let Some(c) = entry {
        // In the middle of the picture, never wider than it was drawn for.
        let inner = Rect::from_center_size(pic.center(), Vec2::new((pic.width() - 20.0).min(200.0), pic.height() - 16.0));
        (c.draw)(&p.with_clip_rect(pic), inner);
    }
    let name = t(kind.label);
    let about = entry.map(|c| t(c.about)).unwrap_or("");
    let text = |text: String, size: f32, color: Color32, rows: usize| {
        let mut job = egui::text::LayoutJob::simple(text, FontId::proportional(size), color, w - 20.0);
        job.wrap.max_rows = rows;
        job.wrap.overflow_character = Some('…');
        p.layout_job(job)
    };
    let title = text(format!("{}  {name}", kind.icon), 14.0, crate::theme::text(), 1);
    let line = text(about.to_string(), 12.0, crate::theme::faint(), 2);
    let top = pic.max.y + 8.0;
    let title_h = title.size().y;
    p.galley(Pos2::new(r.min.x + 10.0, top), title, crate::theme::text());
    p.galley(Pos2::new(r.min.x + 10.0, top + title_h + 3.0), line, crate::theme::faint());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{name}\n{about}")).clicked()
}

// ---- The drawings: each fills `r` (about 200 x 98 points) with example content -------------------

const GREEN: Color32 = Color32::from_rgb(90, 190, 110);
const SUN: Color32 = Color32::from_rgb(250, 200, 70);

fn at(r: Rect, x: f32, y: f32) -> Pos2 {
    r.min + Vec2::new(x, y)
}

fn text(p: &Painter, pos: Pos2, align: Align2, size: f32, color: Color32, s: impl ToString) {
    p.text(pos, align, s, FontId::proportional(size), color);
}

/// A grey bar standing for a line of text.
fn bar(p: &Painter, pos: Pos2, w: f32) {
    p.rect_filled(Rect::from_min_size(pos, Vec2::new(w, 5.0)), CornerRadius::same(2), crate::theme::disabled());
}

fn block(p: &Painter, pos: Pos2, w: f32, h: f32, color: Color32) {
    p.rect_filled(Rect::from_min_size(pos, Vec2::new(w, h)), CornerRadius::same(3), color);
}

fn sample_date() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 5, 14).unwrap_or_default()
}

fn draw_clock(p: &Painter, r: Rect) {
    let c = r.center();
    text(p, c - Vec2::new(0.0, 10.0), Align2::CENTER_CENTER, 38.0, crate::theme::strong(), "10:24");
    text(p, c + Vec2::new(0.0, 24.0), Align2::CENTER_CENTER, 12.0, crate::theme::soft(), crate::i18n::long_date(sample_date()));
}

fn draw_note(p: &Painter, r: Rect) {
    block(p, at(r, 0.0, 6.0), 3.0, r.height() - 12.0, SUN);
    for (i, k) in [0.85, 0.65, 0.78, 0.45].into_iter().enumerate() {
        bar(p, at(r, 14.0, 14.0 + i as f32 * 20.0), (r.width() - 24.0) * k);
    }
}

fn draw_sketch(p: &Painter, r: Rect) {
    let wave = (0..=40).map(|i| {
        let k = i as f32 / 40.0;
        at(r, 12.0 + k * (r.width() - 80.0), r.height() * 0.55 + (k * 9.0).sin() * 22.0)
    });
    p.add(egui::Shape::line(wave.collect(), Stroke::new(3.0_f32, accent())));
    p.circle_stroke(at(r, r.width() - 34.0, 30.0), 18.0, Stroke::new(3.0_f32, SUN));
}

fn draw_sysmon(p: &Painter, r: Rect) {
    text(p, at(r, 4.0, 4.0), Align2::LEFT_TOP, 12.0, crate::theme::soft(), "CPU");
    let graph = Rect::from_min_max(at(r, 44.0, 2.0), at(r, r.width() - 4.0, 50.0));
    widgets::sparkline(p, graph, &[0.2, 0.3, 0.25, 0.55, 0.4, 0.45, 0.8, 0.5, 0.35, 0.6, 0.45], 11, accent());
    text(p, at(r, 4.0, 68.0), Align2::LEFT_TOP, 12.0, crate::theme::soft(), "RAM");
    let w = r.width() - 48.0;
    block(p, at(r, 44.0, 71.0), w, 8.0, crate::theme::line());
    block(p, at(r, 44.0, 71.0), w * 0.6, 8.0, accent());
}

fn draw_computer(p: &Painter, r: Rect) {
    for (i, (glyph, k)) in [('\u{E83F}', 0.7), ('\u{E701}', 0.55), ('\u{E702}', 0.4)].into_iter().enumerate() {
        let y = 16.0 + i as f32 * 33.0;
        text(p, at(r, 14.0, y), Align2::CENTER_CENTER, 18.0, accent(), glyph);
        bar(p, at(r, 34.0, y - 9.0), (r.width() - 44.0) * k);
        let w = r.width() - 44.0;
        block(p, at(r, 34.0, y + 2.0), w, 4.0, crate::theme::line());
        block(p, at(r, 34.0, y + 2.0), w * (1.0 - k * 0.5), 4.0, GREEN);
    }
}

fn draw_media(p: &Painter, r: Rect) {
    let art = Rect::from_min_size(at(r, 4.0, 18.0), Vec2::splat(62.0));
    p.rect_filled(art, CornerRadius::same(6), accent().linear_multiply(0.35));
    text(p, art.center(), Align2::CENTER_CENTER, 26.0, crate::theme::strong(), '\u{E8D6}');
    bar(p, at(r, 80.0, 24.0), (r.width() - 90.0) * 0.8);
    bar(p, at(r, 80.0, 38.0), (r.width() - 90.0) * 0.5);
    for (i, glyph) in ['\u{E892}', '\u{E769}', '\u{E893}'].into_iter().enumerate() {
        text(p, at(r, 90.0 + i as f32 * 32.0, 66.0), Align2::CENTER_CENTER, 17.0, crate::theme::strong(), glyph);
    }
}

/// A sun, half behind a cloud.
fn weather_icon(p: &Painter, c: Pos2, s: f32, cloud: bool) {
    p.circle_filled(c, s, SUN);
    if cloud {
        let grey = Color32::from_rgb(170, 180, 195);
        p.circle_filled(c + Vec2::new(s * 0.3, s * 0.6), s * 0.65, grey);
        p.circle_filled(c + Vec2::new(s * 1.1, s * 0.75), s * 0.5, grey);
        p.circle_filled(c + Vec2::new(-s * 0.4, s * 0.8), s * 0.45, grey);
    }
}

fn draw_weather(p: &Painter, r: Rect) {
    let mid = r.center().x;
    weather_icon(p, Pos2::new(mid - 36.0, r.min.y + 20.0), 14.0, true);
    text(p, Pos2::new(mid + 4.0, r.min.y + 24.0), Align2::LEFT_CENTER, 32.0, crate::theme::strong(), "21°");
    for (i, (deg, cloud)) in [("19°", false), ("23°", false), ("17°", true), ("20°", true)].into_iter().enumerate() {
        let x = r.min.x + r.width() * (i as f32 + 0.5) / 4.0;
        weather_icon(p, Pos2::new(x, r.min.y + 62.0), 7.0, cloud);
        text(p, Pos2::new(x, r.max.y - 8.0), Align2::CENTER_CENTER, 11.0, crate::theme::soft(), deg);
    }
}

fn draw_timer(p: &Painter, r: Rect) {
    let c = r.center();
    let radius = r.height() / 2.0 - 3.0;
    p.circle_stroke(c, radius, Stroke::new(5.0_f32, crate::theme::line()));
    // Two thirds of the time left, from the top.
    let arc = (0..=48).map(|i| {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 / 48.0 * std::f32::consts::TAU * 0.66;
        c + Vec2::new(a.cos(), a.sin()) * radius
    });
    p.add(egui::Shape::line(arc.collect(), Stroke::new(5.0_f32, accent())));
    text(p, c, Align2::CENTER_CENTER, 20.0, crate::theme::strong(), "05:00");
}

fn draw_calendar(p: &Painter, r: Rect) {
    text(p, Pos2::new(r.center().x, r.min.y + 6.0), Align2::CENTER_CENTER, 12.0, crate::theme::strong(), crate::i18n::month_year(sample_date()));
    for day in 0..28 {
        let pos = Pos2::new(r.min.x + r.width() * ((day % 7) as f32 + 0.5) / 7.0, r.min.y + 25.0 + (day / 7) as f32 * 20.0);
        let today = day == 13;
        if today {
            p.circle_filled(pos, 9.0, accent());
        }
        // (Dark on the accent: Windows' accent is made light enough to read on the dark boxes.)
        let colour = if today { Color32::BLACK } else { crate::theme::soft() };
        text(p, pos, Align2::CENTER_CENTER, 11.0, colour, day + 1);
    }
}

fn draw_todo(p: &Painter, r: Rect) {
    for (i, k) in [0.6, 0.8, 0.5].into_iter().enumerate() {
        let y = 14.0 + i as f32 * 32.0;
        let tick = Rect::from_center_size(at(r, 18.0, y), Vec2::splat(16.0));
        if i == 0 {
            p.rect_filled(tick, CornerRadius::same(4), accent());
            p.add(egui::Shape::line(vec![tick.min + Vec2::new(3.5, 8.5), tick.min + Vec2::new(6.5, 11.5), tick.min + Vec2::new(12.5, 5.0)], Stroke::new(2.0_f32, Color32::BLACK)));
        } else {
            p.rect_stroke(tick, CornerRadius::same(4), Stroke::new(1.5_f32, crate::theme::soft()), StrokeKind::Inside);
        }
        bar(p, at(r, 36.0, y - 2.5), (r.width() - 46.0) * k);
    }
}

fn draw_agenda(p: &Painter, r: Rect) {
    for (i, (time, colour, k)) in [("09:30", accent(), 0.8), ("12:00", GREEN, 0.55), ("17:15", SUN, 0.7)].into_iter().enumerate() {
        let y = 14.0 + i as f32 * 32.0;
        block(p, at(r, 6.0, y - 11.0), 3.0, 22.0, colour);
        text(p, at(r, 18.0, y), Align2::LEFT_CENTER, 12.0, crate::theme::soft(), time);
        bar(p, at(r, 62.0, y - 2.5), (r.width() - 72.0) * k);
    }
}

fn draw_picture(p: &Painter, r: Rect) {
    p.rect_filled(r, CornerRadius::same(5), Color32::from_rgb(110, 170, 225));
    p.circle_filled(at(r, r.width() - 34.0, 24.0), 11.0, SUN);
    let hill = |a: f32, top: f32, at_x: f32, b: f32, colour: Color32| {
        let pts = vec![at(r, r.width() * a, r.height()), at(r, r.width() * at_x, r.height() * top), at(r, r.width() * b, r.height())];
        p.add(egui::Shape::convex_polygon(pts, colour, Stroke::NONE));
    };
    hill(0.0, 0.3, 0.33, 0.66, Color32::from_rgb(78, 140, 100));
    hill(0.28, 0.48, 0.68, 1.0, Color32::from_rgb(56, 112, 84));
}

fn draw_links(p: &Painter, r: Rect) {
    for (i, (letter, colour)) in [("W", accent()), ("N", GREEN), ("M", SUN), ("S", Color32::from_rgb(235, 110, 120))].into_iter().enumerate() {
        let y = 12.0 + i as f32 * 25.0;
        let tile = Rect::from_center_size(at(r, 18.0, y), Vec2::splat(19.0));
        p.rect_filled(tile, CornerRadius::same(5), colour);
        text(p, tile.center(), Align2::CENTER_CENTER, 12.0, Color32::BLACK, letter);
        bar(p, at(r, 38.0, y - 2.5), (r.width() - 48.0) * (0.75 - (i % 2) as f32 * 0.2));
    }
}

/// A sheet of paper.
fn page_icon(p: &Painter, c: Pos2) {
    let page = Rect::from_center_size(c, Vec2::new(17.0, 22.0));
    p.rect_filled(page, CornerRadius::same(2), Color32::from_gray(225));
    for l in 0..3 {
        let y = page.min.y + 6.0 + l as f32 * 5.0;
        p.line_segment([Pos2::new(page.min.x + 3.0, y), Pos2::new(page.max.x - 3.0, y)], Stroke::new(1.2_f32, Color32::from_rgb(120, 140, 190)));
    }
}

fn draw_recent(p: &Painter, r: Rect) {
    for (i, k) in [0.7, 0.5, 0.62].into_iter().enumerate() {
        let y = 15.0 + i as f32 * 32.0;
        page_icon(p, at(r, 18.0, y));
        bar(p, at(r, 38.0, y - 8.0), (r.width() - 50.0) * k);
        bar(p, at(r, 38.0, y + 3.0), (r.width() - 50.0) * 0.25);
    }
}

fn draw_shelf(p: &Painter, r: Rect) {
    for (i, k) in [0.0_f32, 1.0, 2.0].into_iter().enumerate() {
        page_icon(p, at(r, 20.0 + k * 34.0, 22.0 + (i % 2) as f32 * 4.0));
    }
    let bar_r = Rect::from_min_max(at(r, 4.0, 52.0), at(r, r.width() - 4.0, 70.0));
    p.rect_filled(bar_r, CornerRadius::same(5), accent());
    block(p, at(r, r.width() / 2.0 - 26.0, 58.0), 52.0, 5.0, Color32::WHITE);
}

fn draw_countdown(p: &Painter, r: Rect) {
    let c = r.center();
    text(p, c - Vec2::new(0.0, 12.0), Align2::CENTER_CENTER, 44.0, accent(), "12");
    bar(p, c + Vec2::new(-40.0, 20.0), 80.0);
    bar(p, c + Vec2::new(-24.0, 33.0), 48.0);
}

fn draw_quotes(p: &Painter, r: Rect) {
    let rows: [(&str, &str, Color32, [f32; 7]); 3] = [
        ("EUR/USD", "1.08", GREEN, [0.3, 0.4, 0.35, 0.5, 0.45, 0.7, 0.8]),
        ("AAPL", "214", GREEN, [0.4, 0.3, 0.5, 0.55, 0.5, 0.6, 0.75]),
        ("GBP/USD", "1.27", Color32::from_rgb(235, 110, 120), [0.8, 0.7, 0.75, 0.5, 0.55, 0.4, 0.3]),
    ];
    for (i, (name, price, colour, line)) in rows.into_iter().enumerate() {
        let y = 16.0 + i as f32 * 32.0;
        text(p, at(r, 2.0, y), Align2::LEFT_CENTER, 12.0, crate::theme::text(), name);
        let graph = Rect::from_min_max(at(r, 68.0, y - 11.0), at(r, r.width() - 42.0, y + 11.0));
        widgets::sparkline(p, graph, &line, line.len(), colour);
        text(p, at(r, r.width() - 2.0, y), Align2::RIGHT_CENTER, 12.0, colour, price);
    }
}

fn draw_search(p: &Painter, r: Rect) {
    let field = Rect::from_min_size(at(r, 6.0, 4.0), Vec2::new(r.width() - 12.0, 26.0));
    p.rect_filled(field, CornerRadius::same(13), crate::theme::card());
    p.rect_stroke(field, CornerRadius::same(13), Stroke::new(1.0_f32, accent()), StrokeKind::Inside);
    text(p, Pos2::new(field.min.x + 15.0, field.center().y), Align2::CENTER_CENTER, 13.0, crate::theme::soft(), icon::SEARCH);
    bar(p, Pos2::new(field.min.x + 30.0, field.center().y - 2.5), 46.0);
    for (i, colour) in [accent(), SUN, GREEN, Color32::from_gray(225)].into_iter().enumerate() {
        let x = r.width() * (i as f32 + 0.5) / 4.0;
        block(p, at(r, x - 13.0, 46.0), 26.0, 26.0, colour);
        bar(p, at(r, x - 16.0, 79.0), 32.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_widget_has_one_card() {
        for k in widgets::REGISTRY {
            assert_eq!(CARDS.iter().filter(|c| c.id == k.id).count(), 1, "one card for {}", k.id);
        }
        assert_eq!(CARDS.len(), widgets::REGISTRY.len());
    }

    #[test]
    fn cards_wrap_to_the_width() {
        assert_eq!(columns(740.0).0, 3);
        assert_eq!(columns(620.0).0, 2);
        assert_eq!(columns(100.0), (1, 100.0));
    }
}
