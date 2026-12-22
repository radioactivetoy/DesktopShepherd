//! Building blocks of the Settings window: a big page title, small section headings, one rounded
//! card per setting (icon, name, small hint, the control at the right), real on/off switches,
//! drop-down rows, theme cards and the "Find a setting" box. Drawing only: nothing here starts
//! a thread or asks for repaints (the switch animates for 0.12 s, then rests).

use super::*;

const SEARCH_KEY: &str = "settings-search";
/// The line a clicked search result wants in view (see `jump_to`).
const JUMP_KEY: &str = "settings-jump";

/// What is typed in the "Find a setting" box (trimmed; empty = not searching).
pub(super) fn query(ctx: &egui::Context) -> String {
    ctx.data(|d| d.get_temp::<String>(egui::Id::new(SEARCH_KEY))).unwrap_or_default().trim().to_string()
}

/// Leaves the search.
pub(super) fn clear_query(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(SEARCH_KEY), String::new()));
}

/// Asks the page about to be drawn to scroll to the line (or heading) called `title`; None
/// forgets an earlier wish.
pub(super) fn jump_to(ctx: &egui::Context, title: Option<&str>) {
    let id = egui::Id::new(JUMP_KEY);
    ctx.data_mut(|d| match title {
        Some(t) => d.insert_temp(id, t.trim_end_matches([':', ' ']).to_string()),
        None => d.remove::<String>(id),
    });
}

fn jump_here(ui: &mut egui::Ui, title: &str, rect: Rect) {
    let wanted = ui.data(|d| d.get_temp::<String>(egui::Id::new(JUMP_KEY)));
    if wanted.is_some_and(|w| w == title.trim_end_matches([':', ' '])) {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        jump_to(ui.ctx(), None);
    }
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

/// The big title of a page.
pub(super) fn page_title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(egui::RichText::new(text).size(28.0).strong().color(crate::theme::strong()));
    ui.add_space(8.0);
}

/// A short bold heading above a group of cards.
pub(super) fn group_heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(12.0);
    let r = ui.label(egui::RichText::new(text).size(15.0).strong().color(crate::theme::strong()));
    jump_here(ui, text, r.rect);
    ui.add_space(5.0);
}

/// A line that belongs to the one above (its value, such as the gap or grid size): no divider in
/// between, so it reads as part of it.
pub(super) fn detail_row(ui: &mut egui::Ui, title: &str, control: impl FnOnce(&mut egui::Ui)) {
    let id = egui::Id::new("kit-detail");
    ui.data_mut(|d| d.insert_temp(id, true));
    row(ui, None, title, None, control);
    ui.data_mut(|d| d.remove::<bool>(id));
}

/// A card (a group of settings). Inside it every `row`, `toggle_row`, `choice_row`, `radio_row` and
/// `note` is one line of the same card, separated by thin dividers; a card with nothing to show
/// is not drawn at all. A row used outside a card makes its own.
pub(super) fn section(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let id = egui::Id::new("kit-lines");
    if ui.data(|d| d.get_temp::<usize>(id)).is_some() {
        add(ui); // already inside a card
        return;
    }
    let mut prepared = card_frame().begin(ui);
    prepared.content_ui.set_width(prepared.content_ui.available_width());
    prepared.content_ui.spacing_mut().item_spacing.y = 0.0;
    ui.data_mut(|d| d.insert_temp(id, 0usize));
    add(&mut prepared.content_ui);
    let lines = ui.data_mut(|d| d.remove_temp::<usize>(id)).unwrap_or(0);
    if lines > 0 {
        prepared.end(ui);
        ui.add_space(8.0);
    }
}

fn in_section(ui: &egui::Ui) -> bool {
    ui.data(|d| d.get_temp::<usize>(egui::Id::new("kit-lines"))).is_some()
}

/// Counts a line in the open card; returns how many lines were there before.
fn count_line(ui: &egui::Ui) -> usize {
    let id = egui::Id::new("kit-lines");
    ui.data_mut(|d| {
        let n = d.get_temp::<usize>(id).unwrap_or(0);
        d.insert_temp(id, n + 1);
        n
    })
}

/// A line of a card that the caller paints itself: its area and whether it is the card's first.
pub(super) fn card_line(ui: &mut egui::Ui, height: f32) -> (Rect, bool) {
    let before = count_line(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    (rect, before == 0)
}

const TEXT_X: f32 = 40.0;
/// One width for every drop-down of the settings.
pub(super) const COMBO_W: f32 = 260.0;

/// One line of a card. `title` and `hint` are the texts, `glyph` a
/// Segoe Fluent icon character (none: the text is simply indented, for a detail of the line
/// above). `control` is drawn at the right edge, centred. Everything is centred on the line.
pub(super) fn row(ui: &mut egui::Ui, glyph: Option<char>, title: &str, hint: Option<&str>, control: impl FnOnce(&mut egui::Ui)) {
    line(ui, glyph, None, title, hint, control);
}

/// A `row` with a small picture at its left instead of an icon.
pub(super) fn picture_row(ui: &mut egui::Ui, size: Vec2, paint: impl FnOnce(&egui::Painter, Rect), title: &str, hint: Option<&str>, control: impl FnOnce(&mut egui::Ui)) {
    line(ui, None, Some((size, Box::new(paint))), title, hint, control);
}

type Picture<'a> = (Vec2, Box<dyn FnOnce(&egui::Painter, Rect) + 'a>);

fn line(ui: &mut egui::Ui, glyph: Option<char>, picture: Option<Picture>, title: &str, hint: Option<&str>, control: impl FnOnce(&mut egui::Ui)) {
    if !in_section(ui) {
        section(ui, |ui| line(ui, glyph, picture, title, hint, control));
        return;
    }
    let before = count_line(ui);
    let w = ui.available_width();
    let indent = picture.as_ref().map(|p| p.0.x + 16.0).unwrap_or(TEXT_X);
    let text_w = ((w - indent) * 0.62).max(160.0).min((w - indent - 8.0).max(60.0));
    let painter = ui.painter().clone();
    let tg = painter.layout(title.to_owned(), FontId::proportional(14.5), crate::theme::text(), text_w);
    let hg = hint.map(|h| painter.layout(h.to_owned(), FontId::proportional(12.0), crate::theme::faint(), text_w));
    let block = tg.size().y + hg.as_ref().map(|g| 3.0 + g.size().y).unwrap_or(0.0);
    let detail = ui.data(|d| d.get_temp::<bool>(egui::Id::new("kit-detail"))).unwrap_or(false);
    let height = block.max(picture.as_ref().map(|p| p.0.y).unwrap_or(24.0)) + if detail { 14.0 } else { 20.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    jump_here(ui, title, rect);
    if before > 0 && !detail {
        painter.hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0_f32, crate::theme::line()));
    }
    if let Some(g) = glyph {
        painter.text(Pos2::new(rect.left() + 14.0, rect.center().y), egui::Align2::CENTER_CENTER, g, FontId::proportional(19.0), crate::theme::text());
    }
    if let Some((size, paint)) = picture {
        paint(&painter, Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - size.y / 2.0), size));
    }
    let top = rect.center().y - block / 2.0;
    let x = rect.left() + indent;
    let title_h = tg.size().y;
    painter.galley(Pos2::new(x, top), tg, crate::theme::text());
    if let Some(g) = hg {
        painter.galley(Pos2::new(x, top + title_h + 3.0), g, crate::theme::faint());
    }
    let area = egui::Rect::from_min_max(Pos2::new(x + text_w, rect.top()), rect.right_bottom());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::right_to_left(egui::Align::Center)));
    control(&mut child);
}

/// A small note. Inside a card it is a quiet line under the row above,
/// lined up with the texts; outside, a plain label.
pub(super) fn note(ui: &mut egui::Ui, text: &str, warn: bool) {
    let c = if warn { crate::theme::warn() } else { crate::theme::faint() };
    if !in_section(ui) {
        ui.label(egui::RichText::new(text).size(12.0).color(c));
        return;
    }
    let before = count_line(ui);
    let w = ui.available_width();
    let g = ui.painter().layout(text.to_owned(), FontId::proportional(12.0), c, (w - TEXT_X).max(60.0));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, g.size().y + if before == 0 { 20.0 } else { 12.0 }), Sense::hover());
    ui.painter().galley(Pos2::new(rect.left() + TEXT_X, rect.center().y - g.size().y / 2.0 + if before == 0 { 0.0 } else { -2.0 }), g, c);
}

/// One result of "Find a setting": the line's name and, below, the page it is on. Returns true
/// when clicked.
pub(super) fn result_row(ui: &mut egui::Ui, title: &str, page: &str) -> bool {
    let before = count_line(ui);
    let w = ui.available_width();
    let painter = ui.painter().clone();
    let tg = painter.layout(title.to_owned(), FontId::proportional(14.5), crate::theme::text(), (w - 16.0).max(60.0));
    let pg = painter.layout(format!("{page} ›"), FontId::proportional(12.0), accent_text(), (w - 16.0).max(60.0));
    let block = tg.size().y + 3.0 + pg.size().y;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, block + 18.0), Sense::click());
    if resp.hovered() {
        painter.rect_filled(rect, egui::CornerRadius::same(5), crate::theme::hover());
    }
    if before > 0 {
        painter.hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0_f32, crate::theme::line()));
    }
    let top = rect.center().y - block / 2.0;
    let title_h = tg.size().y;
    painter.galley(Pos2::new(rect.left() + 8.0, top), tg, crate::theme::text());
    painter.galley(Pos2::new(rect.left() + 8.0, top + title_h + 3.0), pg, accent_text());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The accent colour, dark enough to read as text on a light card.
pub(super) fn accent_text() -> Color32 {
    let a = accent();
    if crate::theme::is_light() {
        Color32::from_rgb((a.r() as f32 * 0.55) as u8, (a.g() as f32 * 0.55) as u8, (a.b() as f32 * 0.55) as u8)
    } else {
        a
    }
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(crate::theme::card())
        .corner_radius(egui::CornerRadius::same(7))
        .stroke(egui::Stroke::new(1.0_f32, crate::theme::line()))
        .inner_margin(egui::Margin::symmetric(14, 0))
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

/// One of several cards of which exactly one is chosen (a round button at the right). Returns true
/// when this one was just picked.
pub(super) fn radio_row(ui: &mut egui::Ui, glyph: Option<char>, title: &str, hint: Option<&str>, on: bool) -> bool {
    let mut picked = false;
    row(ui, glyph, title, hint, |ui| {
        picked = ui.radio(on, "").clicked() && !on;
    });
    picked
}

/// A card with a drop-down list of `options`; `index` is the chosen one. Returns true when changed.
pub(super) fn choice_row(ui: &mut egui::Ui, glyph: Option<char>, title: &str, hint: Option<&str>, options: &[&str], index: &mut usize) -> bool {
    let mut changed = false;
    let salt = (title, "choice");
    row(ui, glyph, title, hint, |ui| {
        let shown = options.get(*index).copied().unwrap_or("");
        egui::ComboBox::from_id_salt(salt).selected_text(shown).width(COMBO_W).show_ui(ui, |ui| {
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

// ---- Look cards: a box drawn with its real settings on the person's own wallpaper -------------------

/// The wallpaper pictures of the look cards as textures (one sharp, one blurred, ~150 KB each), made
/// from the helper's pictures only while a card is on screen and freed soon after.
struct WallTex {
    gen: u64,
    sharp: egui::TextureHandle,
    blurred: egui::TextureHandle,
    avg: [u8; 3],
}

static WALL_TEX: std::sync::Mutex<Option<WallTex>> = std::sync::Mutex::new(None);

/// Frees the card textures when no card was drawn for a few seconds (called from the app's tick).
pub(super) fn look_cards_idle() {
    if crate::backdrop::preview_expire() {
        if let Ok(mut w) = WALL_TEX.lock() {
            *w = None;
        }
    }
}

/// After a graphics reset: the card textures belonged to the old device, make them again.
pub(super) fn look_cards_reset() {
    if let Ok(mut w) = WALL_TEX.lock() {
        *w = None;
    }
}

/// The wallpaper textures (sharp id, blurred id, average colour of the crop), or None while the
/// helper has not made them yet (a repaint is asked for then).
fn look_wall(ctx: &egui::Context) -> Option<(egui::TextureId, egui::TextureId, [u8; 3])> {
    crate::backdrop::preview_touch();
    let mut slot = WALL_TEX.lock().ok()?;
    let g = crate::backdrop::generation();
    if slot.as_ref().map(|w| w.gen) != Some(g) {
        match crate::backdrop::preview_images() {
            Some(p) => {
                // Average colour of the part the cards show.
                let (x0, x1) = ((p.w as f32 * CROP.0) as usize, (p.w as f32 * CROP.2) as usize);
                let (y0, y1) = ((p.h as f32 * CROP.1) as usize, (p.h as f32 * CROP.3) as usize);
                let (mut s, mut n) = ([0u64; 3], 0u64);
                for y in y0..y1.min(p.h) {
                    for x in x0..x1.min(p.w) {
                        let o = (y * p.w + x) * 4;
                        for (c, v) in s.iter_mut().enumerate() {
                            *v += p.sharp[o + c] as u64;
                        }
                        n += 1;
                    }
                }
                let n = n.max(1);
                let avg = [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8];
                let mk = |name: &str, px: &[u8]| ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied([p.w, p.h], px), egui::TextureOptions::LINEAR);
                *slot = Some(WallTex { gen: g, sharp: mk("lookwall:sharp", &p.sharp), blurred: mk("lookwall:blur", &p.blurred), avg });
            }
            None => {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
                return None;
            }
        }
    }
    slot.as_ref().map(|w| (w.sharp.id(), w.blurred.id(), w.avg))
}

/// The part of the wallpaper a card shows: left, top, right, bottom as fractions.
const CROP: (f32, f32, f32, f32) = (0.30, 0.34, 0.66, 0.70);

/// Room under the picture for the look's name.
const LOOK_NAME_H: f32 = 22.0;
/// Room between two cards, and the narrowest a card gets before a row holds one less.
const LOOK_GAP: f32 = 6.0;
const LOOK_MIN_W: f32 = 138.0;

/// The looks to pick from: the person's own first, then the built-in ones with a button per group.
/// `after_own` draws what belongs to a chosen look of the person's own, right under them. Looks are
/// numbered built-in first, then the person's own. Returns the one clicked. Which group is shown is
/// remembered per page (`id`) while the program runs.
pub(super) fn look_gallery(ui: &mut egui::Ui, id: &str, builtin: &[crate::model::LookPreset], own: &[crate::model::LookPreset], sel: Option<usize>, default_name: Option<&str>, after_own: impl FnOnce(&mut egui::Ui)) -> Option<usize> {
    let mut picked = None;
    let room = ui.available_width();
    let per_row = ((room + LOOK_GAP) / (LOOK_MIN_W + LOOK_GAP)).floor().max(1.0);
    let w = ((room + LOOK_GAP) / per_row - LOOK_GAP).floor().clamp(80.0, 180.0);
    let mut grid = |ui: &mut egui::Ui, cards: &[(usize, &Fence, &str, bool)]| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(LOOK_GAP);
            for (i, look, name, is_default) in cards {
                if look_card(ui, look, name, sel == Some(*i), *is_default, w).clicked() {
                    picked = Some(*i);
                }
            }
        });
    };
    if !own.is_empty() {
        group_heading(ui, t("Your looks"));
        let cards: Vec<_> = own.iter().enumerate().map(|(k, p)| (builtin.len() + k, &p.look, p.name.as_str(), default_name == Some(p.name.as_str()))).collect();
        grid(ui, &cards);
        after_own(ui);
    }
    group_heading(ui, t("Built-in looks"));
    let group_id = egui::Id::new(("look-group", id));
    let mut group: usize = ui.data(|d| d.get_temp(group_id)).unwrap_or(0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(LOOK_GAP);
        for (g, name) in std::iter::once(t("All")).chain(crate::model::LOOK_GROUPS.iter().map(|(n, _)| t(n))).enumerate() {
            let on = g == group;
            // (Dark letters on a light accent colour, white ones on a dark one.)
            let a = accent();
            let light = a.r() as u32 * 299 + a.g() as u32 * 587 + a.b() as u32 * 114 > 140_000;
            let (fill, ink) = if on { (a, if light { Color32::BLACK } else { Color32::WHITE }) } else { (crate::theme::hover(), crate::theme::text()) };
            if ui.add(egui::Button::new(egui::RichText::new(name).color(ink)).fill(fill).corner_radius(14.0).min_size(Vec2::new(54.0, 28.0))).clicked() {
                group = g;
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(group_id, group));
    let cards: Vec<_> = crate::model::looks_in_group(group)
        .into_iter()
        .filter_map(|i| builtin.get(i).map(|p| (i, &p.look, t(crate::model::BUILTIN_LOOK_NAMES[i]), default_name == Some(p.name.as_str()))))
        .collect();
    grid(ui, &cards);
    picked
}

/// A card that shows a box look as it really draws: the person's wallpaper (blurred as much as the
/// look blurs), the tint, fade, grain, border style, raised edge, shadow, title and a few icons with
/// names (left out on a small card: too small to read). The look's name below. Drawing only; the pictures are made
/// once and shared by all cards.
fn look_card(ui: &mut egui::Ui, look: &Fence, name: &str, selected: bool, is_default: bool, w: f32) -> egui::Response {
    use crate::fence_view as fv;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, w * 0.56 + LOOK_NAME_H), Sense::click());
    let p = ui.painter_at(r);
    if selected || resp.hovered() {
        p.rect_filled(r, egui::CornerRadius::same(7), crate::theme::hover());
    }
    let pic = Rect::from_min_max(r.min + Vec2::splat(4.0), Pos2::new(r.max.x - 4.0, r.max.y - LOOK_NAME_H));
    let wall = look_wall(ui.ctx());
    let crop = Rect::from_min_max(Pos2::new(CROP.0, CROP.1), Pos2::new(CROP.2, CROP.3));
    let round = egui::CornerRadius::same(5);
    match wall {
        Some((sharp, _, _)) => {
            p.add(egui::epaint::RectShape::filled(pic, round, Color32::WHITE).with_texture(sharp, crop));
        }
        None => {
            p.rect_filled(pic, round, Color32::from_rgb(72, 86, 112));
            p.rect_filled(Rect::from_min_max(Pos2::new(pic.min.x, pic.center().y), pic.max), egui::CornerRadius { sw: 5, se: 5, nw: 0, ne: 0 }, Color32::from_rgb(52, 60, 80));
        }
    }
    // The real drawing code of the box, at a smaller size, with the box's own settings.
    let scale = w / 232.0 * 0.82;
    let bx = pic.shrink2(Vec2::new(12.0 * w / 232.0, 10.0 * w / 232.0));
    let mut f = look.clone();
    f.name = t("Documents").to_string();
    f.expanded = true;
    f.widget = None;
    f.title_pos = crate::model::TitlePos::Top;
    let avg = wall.map(|x| x.2).unwrap_or([84, 120, 160]);
    f.wall_rgb = Some(avg);
    crate::ink::set_night(0);
    crate::ink::set_accent(None);
    // Adaptive text: dark ink when the box, as it lies over the wallpaper, is bright.
    let (title_ink, body_ink);
    {
        let a = f.alpha as f32 / 255.0;
        let t0 = if f.wallpaper_tint { [avg[0] / 2, avg[1] / 2, avg[2] / 2] } else { f.color };
        let lum = (0..3).map(|c| (t0[c] as f32 * a + avg[c] as f32 * (1.0 - a)) * [0.2126, 0.7152, 0.0722][c]).sum::<f32>() / 255.0;
        // A raised look adds light (bevel and sheen) along the top, where the title is; the icon names
        // lower down see the plain backdrop.
        title_ink = lum + if f.raised { 0.2 } else { 0.0 } > 0.5;
        body_ink = lum > 0.5;
        crate::ink::set(title_ink);
    }
    let cr = fv::corner_cr(&f, scale, 0.0);
    let uv_of = |q: Pos2| Pos2::new(crop.min.x + (q.x - pic.min.x) / pic.width() * crop.width(), crop.min.y + (q.y - pic.min.y) / pic.height() * crop.height());
    let uv = Rect::from_min_max(uv_of(bx.min), uv_of(bx.max));
    if f.shadow {
        let k = (f.shadow_strength as f32 / 100.0).clamp(0.3, 2.0);
        let size = (f.shadow_size as f32 / 100.0).clamp(0.5, 3.0) * 7.0 * scale;
        let accent = crate::app::style::accent();
        let [r, g, b] = f.shadow_rgb([accent.r(), accent.g(), accent.b()], Some(avg));
        let (dx, dy) = crate::shadow::direction(f.shadow_dir);
        // (Plain see-through colour: egui's own mixing makes a weak bright colour far too strong.)
        let a = ((14.0 * k) as u8).max(3);
        let weak = |v: u8| (v as u32 * a as u32 / 255) as u8;
        let colour = Color32::from_rgba_premultiplied(weak(r), weak(g), weak(b), a);
        for i in 0..6 {
            let t = i as f32 / 6.0;
            p.rect_filled(bx.translate(Vec2::new(dx, dy) * size * 0.35).expand(size * (1.0 - t)), egui::CornerRadius::same(((size * (1.0 - t)) + 6.0) as u8), colour);
        }
    }
    // The wallpaper behind the box: sharp, softened as much as the look's Blur says (acrylic = fully).
    if let Some((_, blurred, _)) = wall {
        let frac = if f.uses_wall_blur() { 1.0 } else { f.blur as f32 / crate::model::MAX_BLUR as f32 };
        if frac > 0.0 {
            p.add(egui::epaint::RectShape::filled(bx, cr, Color32::WHITE.gamma_multiply(frac.min(1.0))).with_texture(blurred, uv));
        }
    }
    let k = f.blur_bright.clamp(-100, 100) as i32;
    if k != 0 {
        p.rect_filled(bx, cr, if k < 0 { Color32::from_black_alpha((-k * 2) as u8) } else { Color32::from_white_alpha((k * 2 * 3 / 4) as u8) });
    }
    let tint = if f.wallpaper_tint { [avg[0] / 2, avg[1] / 2, avg[2] / 2] } else { f.color };
    p.rect_filled(bx, cr, Color32::from_rgba_unmultiplied(tint[0], tint[1], tint[2], f.alpha));
    fv::paint_body_overlays(&p, &f, bx, scale);
    fv::paint_border(&p, &f, bx, scale, false);
    if f.raised {
        fv::paint_raised(&p, bx.shrink(0.5 * scale), fv::scaled_radii(&f, scale), scale);
    }
    // Title and three icons with names.
    let a = fv::areas(&f, bx, 1, scale);
    fv::paint_title_x(&p, &f, true, a.title, scale, false, false, None, false);
    crate::ink::set(body_ink);
    let style = fv::text_style(&f);
    let cell_w = (a.content.width() / 3.0).max(1.0);
    let icon = (f.icon_size as f32 * scale).min(cell_w * 0.62).min(a.content.height() * 0.62).max(10.0);
    let clip = p.with_clip_rect(a.content);
    let c = |x: Color32| fv::tinted(x, style.icon_tint);
    for (n, label) in [t("Photos"), t("Report"), t("Music")].into_iter().enumerate() {
        let cx = a.content.min.x + cell_w * (n as f32 + 0.5);
        let ic = Rect::from_center_size(Pos2::new(cx, a.content.min.y + 3.0 * scale + icon / 2.0), Vec2::splat(icon));
        match n {
            0 => {
                clip.rect_filled(ic.shrink(icon * 0.06), egui::CornerRadius::same(3), c(Color32::from_rgb(86, 160, 214)));
                clip.rect_filled(Rect::from_min_max(Pos2::new(ic.min.x + icon * 0.06, ic.center().y + icon * 0.12), ic.max - Vec2::splat(icon * 0.06)), egui::CornerRadius { sw: 3, se: 3, nw: 0, ne: 0 }, c(Color32::from_rgb(70, 150, 96)));
                clip.circle_filled(Pos2::new(ic.min.x + icon * 0.68, ic.min.y + icon * 0.3), icon * 0.1, c(Color32::from_rgb(250, 224, 120)));
            }
            1 => {
                let pg = Rect::from_center_size(ic.center(), Vec2::new(icon * 0.7, icon * 0.92));
                clip.rect_filled(pg, egui::CornerRadius::same(2), c(Color32::from_gray(238)));
                for l in 0..3 {
                    let y = pg.min.y + pg.height() * (0.3 + l as f32 * 0.2);
                    clip.line_segment([Pos2::new(pg.min.x + pg.width() * 0.18, y), Pos2::new(pg.max.x - pg.width() * 0.18, y)], egui::Stroke::new(1.2_f32, c(Color32::from_rgb(120, 140, 190))));
                }
            }
            _ => {
                clip.rect_filled(Rect::from_min_max(Pos2::new(ic.min.x, ic.min.y + icon * 0.18), ic.max - Vec2::new(0.0, icon * 0.06)), egui::CornerRadius::same(3), c(Color32::from_rgb(232, 190, 80)));
                clip.rect_filled(Rect::from_min_size(Pos2::new(ic.min.x, ic.min.y + icon * 0.06), Vec2::new(icon * 0.42, icon * 0.2)), egui::CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, c(Color32::from_rgb(214, 166, 60)));
            }
        }
        if style.captions && w > 170.0 {
            let font = egui::FontId::new((style.size * scale).max(7.0), style.family.clone());
            let g = fv::caption_galley(&clip, label, cell_w - 2.0, font, 1, true);
            let pos = Pos2::new(cx, ic.max.y + 2.0 * scale);
            if style.shadow {
                clip.galley_with_override_text_color(pos + Vec2::splat(0.8), g.clone(), Color32::from_black_alpha(150));
            }
            clip.galley_with_override_text_color(pos, g, style.color.gamma_multiply(style.name_alpha));
        }
    }
    // One line: a name that does not fit ends with "…" (the whole name is in the tooltip).
    let shown = if is_default { format!("{name} ({})", t("default")) } else { name.to_string() };
    let ink = if selected { crate::theme::strong() } else { crate::theme::text() };
    let mut job = egui::text::LayoutJob::simple(shown, FontId::proportional(12.5), ink, r.width() - 8.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let g = p.layout_job(job);
    p.galley(Pos2::new(r.center().x - g.size().x / 2.0, r.max.y - LOOK_NAME_H + 2.0), g, ink);
    if selected {
        p.rect_stroke(r, egui::CornerRadius::same(7), egui::Stroke::new(2.0_f32, accent()), egui::StrokeKind::Inside);
    }
    resp.on_hover_text(name)
}

// ---- Lines of the Personalize window (same cards; no icon column, not touched by "Find a setting") ---

/// One line of a card: texts at the left, a control `control_w` wide at the right; in a window too
/// narrow for both the control goes under the texts, so nothing overlaps. Returns the line's place.
pub(super) fn fit_row(ui: &mut egui::Ui, title: &str, hint: Option<&str>, control_w: f32, control: impl FnOnce(&mut egui::Ui)) -> Rect {
    let before = count_line(ui);
    let w = ui.available_width();
    let painter = ui.painter().clone();
    let one_line = painter.layout_no_wrap(title.to_owned(), FontId::proportional(14.5), crate::theme::text()).size().x;
    let room = w - control_w - 16.0;
    let beside = room >= one_line.min(190.0);
    let text_w = if beside { room } else { w };
    let tg = painter.layout(title.to_owned(), FontId::proportional(14.5), crate::theme::text(), text_w);
    let hg = hint.map(|h| painter.layout(h.to_owned(), FontId::proportional(12.0), crate::theme::faint(), text_w));
    let block = tg.size().y + hg.as_ref().map(|g| 3.0 + g.size().y).unwrap_or(0.0);
    let height = if beside { block.max(24.0) + 20.0 } else { block + 20.0 + 32.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    if before > 0 {
        painter.hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0_f32, crate::theme::line()));
    }
    let top = if beside { rect.center().y - block / 2.0 } else { rect.top() + 10.0 };
    let title_h = tg.size().y;
    painter.galley(Pos2::new(rect.left(), top), tg, crate::theme::text());
    if let Some(g) = hg {
        painter.galley(Pos2::new(rect.left(), top + title_h + 3.0), g, crate::theme::faint());
    }
    let area = if beside {
        egui::Rect::from_min_max(Pos2::new(rect.right() - control_w, rect.top()), rect.right_bottom())
    } else {
        egui::Rect::from_min_max(Pos2::new(rect.left(), top + block + 4.0), rect.right_bottom())
    };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Center)));
    control(&mut child);
    rect
}

/// A line of a card with any content, wrapping at the card's width.
pub(super) fn block_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    if count_line(ui) > 0 {
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), egui::Stroke::new(1.0_f32, crate::theme::line()));
    }
    ui.add_space(9.0);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        ui.horizontal_wrapped(add);
    });
    ui.add_space(9.0);
}
