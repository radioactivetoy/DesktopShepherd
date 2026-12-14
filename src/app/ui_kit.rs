//! Building blocks of the Settings window: a big page title, small section headings, one rounded
//! card per setting (icon, name, small hint, the control at the right), real on/off switches,
//! drop-down rows, theme cards and the "Find a setting" search. Drawing only: nothing here starts
//! a thread or asks for repaints (the switch animates for 0.12 s, then rests).

use super::*;

const SEARCH_KEY: &str = "settings-search";

/// What is typed in the "Find a setting" box (lower case, trimmed; empty = not searching).
pub(super) fn query(ctx: &egui::Context) -> String {
    ctx.data(|d| d.get_temp::<String>(egui::Id::new(SEARCH_KEY))).unwrap_or_default().trim().to_lowercase()
}

/// The search box at the top of the side list.
pub(super) fn search_box(ui: &mut egui::Ui) {
    let id = egui::Id::new(SEARCH_KEY);
    let mut text: String = ui.data_mut(|d| d.get_temp(id).unwrap_or_default());
    let before = text.clone();
    ui.add(egui::TextEdit::singleline(&mut text).hint_text(format!("{}  {}", t("Find a setting"), icon::SEARCH)).desired_width(f32::INFINITY).margin(Vec2::new(10.0, 7.0)));
    if text != before {
        ui.data_mut(|d| d.insert_temp(id, text));
    }
}

/// Whether a setting with these texts is shown now (always, unless a search is typed).
pub(super) fn shown(ctx: &egui::Context, texts: &[&str]) -> bool {
    let q = query(ctx);
    q.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&q))
}

/// The big title of a page.
pub(super) fn page_title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(egui::RichText::new(text).size(28.0).strong().color(crate::theme::strong()));
    ui.add_space(8.0);
}

/// A short bold heading above a group of cards (hidden while searching).
pub(super) fn group_heading(ui: &mut egui::Ui, text: &str) {
    if !query(ui.ctx()).is_empty() {
        return;
    }
    ui.add_space(12.0);
    ui.label(egui::RichText::new(text).size(15.0).strong().color(crate::theme::strong()));
    ui.add_space(5.0);
}

/// One card. `title` and `hint` are the texts (the search looks at them), `glyph` a Segoe Fluent
/// icon character. `control` is drawn at the right edge; wide controls go in `row_below`.
pub(super) fn row(ui: &mut egui::Ui, glyph: Option<char>, title: &str, hint: Option<&str>, control: impl FnOnce(&mut egui::Ui)) {
    if !shown(ui.ctx(), &[title, hint.unwrap_or("")]) {
        return;
    }
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            glyph_box(ui, glyph);
            let left = (ui.available_width() * 0.62).max(160.0);
            ui.allocate_ui_with_layout(Vec2::new(left, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(left);
                title_and_hint(ui, title, hint);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
        });
    });
    ui.add_space(3.0);
}

/// A small note under the cards (hidden while searching).
pub(super) fn note(ui: &mut egui::Ui, text: &str, warn: bool) {
    if !query(ui.ctx()).is_empty() {
        return;
    }
    let c = if warn { crate::theme::warn() } else { crate::theme::faint() };
    ui.label(egui::RichText::new(text).size(12.0).color(c));
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(crate::theme::card())
        .corner_radius(egui::CornerRadius::same(7))
        .stroke(egui::Stroke::new(1.0_f32, crate::theme::line()))
        .inner_margin(egui::Margin::symmetric(14, 10))
}

fn glyph_box(ui: &mut egui::Ui, glyph: Option<char>) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(30.0, 28.0), Sense::hover());
    if let Some(g) = glyph {
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, g, FontId::proportional(19.0), crate::theme::text());
    }
}

fn title_and_hint(ui: &mut egui::Ui, title: &str, hint: Option<&str>) {
    ui.label(egui::RichText::new(title).size(14.5).color(crate::theme::text()));
    if let Some(h) = hint {
        ui.label(egui::RichText::new(h).size(12.0).color(crate::theme::faint()));
    }
}

/// An on/off switch. Returns the response (`changed()` when flipped).
pub(super) fn switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(42.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let k = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let p = ui.painter();
    let radius = egui::CornerRadius::same(11);
    let off_fill = crate::theme::line();
    let fill = Color32::from_rgb(
        lerp_u8(off_fill.r(), accent().r(), k),
        lerp_u8(off_fill.g(), accent().g(), k),
        lerp_u8(off_fill.b(), accent().b(), k),
    );
    p.rect_filled(rect, radius, if k > 0.0 { fill } else { crate::theme::hover() });
    if k < 1.0 {
        p.rect_stroke(rect, radius, egui::Stroke::new(1.0_f32, crate::theme::soft().linear_multiply(1.0 - k)), egui::StrokeKind::Inside);
    }
    let knob_r = if resp.hovered() { 7.0 } else { 6.0 };
    let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), k);
    let knob = if *on { Color32::BLACK } else { crate::theme::soft() };
    p.circle_filled(Pos2::new(x, rect.center().y), knob_r, knob);
    resp
}

fn lerp_u8(a: u8, b: u8, k: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * k).round().clamp(0.0, 255.0) as u8
}

/// A card with an on/off switch ("On" / "Off" beside it). Returns true when flipped.
pub(super) fn toggle_row(ui: &mut egui::Ui, glyph: Option<char>, title: &str, hint: Option<&str>, on: &mut bool) -> bool {
    let mut changed = false;
    row(ui, glyph, title, hint, |ui| {
        changed = switch(ui, on).changed();
        ui.label(egui::RichText::new(if *on { t("On") } else { t("Off") }).color(crate::theme::soft()));
    });
    changed
}

/// A card with a drop-down list of `options`; `index` is the chosen one. Returns true when changed.
pub(super) fn choice_row(ui: &mut egui::Ui, glyph: Option<char>, title: &str, hint: Option<&str>, options: &[&str], index: &mut usize) -> bool {
    let mut changed = false;
    let salt = (title, "choice");
    row(ui, glyph, title, hint, |ui| {
        let shown = options.get(*index).copied().unwrap_or("");
        egui::ComboBox::from_id_salt(salt).selected_text(shown).width(190.0).show_ui(ui, |ui| {
            for (i, name) in options.iter().enumerate() {
                if ui.selectable_value(index, i, *name).changed() {
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Cards that show what a choice looks like: a small window in each style. `labels` are the names;
/// `paint` draws the picture of choice `i` inside the given rectangle. Returns true when changed.
pub(super) fn picture_cards(ui: &mut egui::Ui, labels: &[&str], index: &mut usize, paint: impl Fn(&egui::Painter, Rect, usize)) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        for (i, label) in labels.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(176.0, 128.0), Sense::click());
            let on = *index == i;
            let p = ui.painter();
            p.rect_filled(r, egui::CornerRadius::same(7), if resp.hovered() { crate::theme::hover() } else { crate::theme::line().linear_multiply(0.4) });
            let pic = Rect::from_min_max(r.min + Vec2::splat(6.0), Pos2::new(r.max.x - 6.0, r.max.y - 30.0));
            paint(p, pic, i);
            let radio = Pos2::new(r.min.x + 16.0, r.max.y - 15.0);
            p.circle_stroke(radio, 7.0, egui::Stroke::new(1.5_f32, if on { accent() } else { crate::theme::soft() }));
            if on {
                p.circle_filled(radio, 4.0, accent());
            }
            p.text(Pos2::new(r.min.x + 30.0, r.max.y - 15.0), egui::Align2::LEFT_CENTER, *label, FontId::proportional(14.0), crate::theme::text());
            if on {
                p.rect_stroke(r, egui::CornerRadius::same(7), egui::Stroke::new(2.0_f32, accent()), egui::StrokeKind::Inside);
            }
            if resp.clicked() && !on {
                *index = i;
                changed = true;
            }
        }
    });
    changed
}

/// The picture of a menu / settings style: a small window with a title bar and two rows.
/// `style`: 0 like Windows (split in two), 1 dark, 2 light.
pub(super) fn paint_theme_picture(p: &egui::Painter, r: Rect, style: usize) {
    let wall = |p: &egui::Painter, r: Rect| {
        p.rect_filled(r, egui::CornerRadius::same(5), Color32::from_rgb(72, 96, 150));
        let low = Rect::from_min_max(Pos2::new(r.min.x, r.center().y), r.max);
        p.rect_filled(low, egui::CornerRadius { nw: 0, ne: 0, sw: 5, se: 5 }, Color32::from_rgb(160, 100, 100));
    };
    wall(p, r);
    let win = Rect::from_min_max(r.min + Vec2::new(r.width() * 0.14, r.height() * 0.16), r.max - Vec2::new(r.width() * 0.14, r.height() * 0.14));
    let draw_win = |p: &egui::Painter, w: Rect, dark: bool| {
        let (bg, line, txt) = if dark { (Color32::from_rgb(34, 35, 38), Color32::from_gray(70), Color32::from_gray(210)) } else { (Color32::from_rgb(246, 246, 247), Color32::from_gray(205), Color32::from_gray(60)) };
        p.rect_filled(w, egui::CornerRadius::same(4), bg);
        p.rect_stroke(w, egui::CornerRadius::same(4), egui::Stroke::new(1.0_f32, line), egui::StrokeKind::Inside);
        let t1 = Rect::from_min_size(w.min + Vec2::new(8.0, 8.0), Vec2::new(w.width() * 0.5, 6.0));
        p.rect_filled(t1, egui::CornerRadius::same(3), txt);
        for k in 0..2 {
            let row = Rect::from_min_size(w.min + Vec2::new(8.0, 22.0 + k as f32 * 14.0), Vec2::new(w.width() - 16.0, 9.0));
            p.rect_filled(row, egui::CornerRadius::same(3), line);
        }
    };
    match style {
        1 => draw_win(p, win, true),
        2 => draw_win(p, win, false),
        _ => {
            // Like Windows: the left half dark, the right half light.
            let half = win.center().x;
            draw_win(&p.with_clip_rect(Rect::from_min_max(win.min - Vec2::splat(2.0), Pos2::new(half, win.max.y + 2.0))), win, true);
            draw_win(&p.with_clip_rect(Rect::from_min_max(Pos2::new(half, win.min.y - 2.0), win.max + Vec2::splat(2.0))), win, false);
        }
    }
}
