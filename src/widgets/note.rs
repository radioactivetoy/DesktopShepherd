//! The Sticky note widget.

use super::*;

pub(super) struct Note;

impl DeskWidget for Note {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut text = data.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let sc = text_scale(data);
        // Paper look: a stripe on the left edge and a small folded corner. By default they are the box's
        // own shade (soft white, or the wallpaper's shade when the box takes it); an accent chosen in
        // the widget settings colours them and adds a faint tint. It can be switched off.
        let full = ui.max_rect();
        if data_bool(data, "paper", true) {
            let custom = has_accent(data).then(|| widget_accent(data, Color32::WHITE));
            let p = ui.painter();
            let [r, g, b] = custom.map(|c| [c.r(), c.g(), c.b()]).unwrap_or([255, 255, 255]);
            let tone = |a: u8| Color32::from_rgba_unmultiplied(r, g, b, a);
            if custom.is_some() {
                p.rect_filled(full, 6.0, tone(10));
            }
            p.rect_filled(egui::Rect::from_min_max(full.min + egui::vec2(0.0, 6.0), Pos2::new(full.min.x + 3.0, full.max.y - 6.0)), 1.5, tone(if custom.is_some() { 170 } else { 45 }));
            let f = 12.0;
            let (a, b2) = (Pos2::new(full.max.x - f, full.max.y), Pos2::new(full.max.x, full.max.y - f));
            p.add(egui::Shape::convex_polygon(vec![a, b2, full.max], tone(if custom.is_some() { 90 } else { 30 }), Stroke::NONE));
        }
        let r = ui.add_sized(
            ui.available_size(),
            egui::TextEdit::multiline(&mut text)
                .hint_text(t("Type a note…"))
                .frame(false)
                .margin(egui::Margin::symmetric(12, 8))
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
        let mut changed = look_settings(ui, data, false);
        let mut paper = data_bool(data, "paper", true);
        if ui.checkbox(&mut paper, t("Edge stripe and folded corner")).changed() {
            data["paper"] = json!(paper);
            changed = true;
        }
        changed
    }
}

