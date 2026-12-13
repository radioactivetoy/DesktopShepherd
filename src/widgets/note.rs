//! The Sticky note widget.

use super::*;

pub(super) struct Note;

impl DeskWidget for Note {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut text = data.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let sc = text_scale(data);
        // Paper look: a barely-there warm tint, a warm stripe on the left edge and a small folded corner.
        let full = ui.max_rect();
        {
            let p = ui.painter();
            p.rect_filled(full, 6.0, Color32::from_rgba_unmultiplied(255, 220, 120, 8));
            p.rect_filled(egui::Rect::from_min_max(full.min + egui::vec2(0.0, 6.0), Pos2::new(full.min.x + 3.0, full.max.y - 6.0)), 1.5, Color32::from_rgba_unmultiplied(255, 205, 90, 150));
            let f = 12.0;
            let (a, b) = (Pos2::new(full.max.x - f, full.max.y), Pos2::new(full.max.x, full.max.y - f));
            p.add(egui::Shape::convex_polygon(vec![a, b, full.max], Color32::from_rgba_unmultiplied(255, 220, 120, 45), Stroke::NONE));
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
        look_settings(ui, data, false)
    }
}

