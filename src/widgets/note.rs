//! The Sticky note widget.

use super::*;

pub(super) struct Note;

impl DeskWidget for Note {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut text = data.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let sc = text_scale(data);
        // Paper look: a warm tint and a folded corner at the bottom right.
        {
            let full = ui.max_rect();
            let p = ui.painter();
            p.rect_filled(full, 6.0, Color32::from_rgba_unmultiplied(255, 220, 110, 22));
            let f = 16.0;
            let (a, b, c) = (Pos2::new(full.max.x - f, full.max.y), Pos2::new(full.max.x, full.max.y - f), full.max);
            p.add(egui::Shape::convex_polygon(vec![a, b, Pos2::new(full.max.x - f, full.max.y - f)], Color32::from_black_alpha(40), Stroke::NONE));
            p.add(egui::Shape::convex_polygon(vec![a, b, c], Color32::from_rgba_unmultiplied(255, 220, 110, 30), Stroke::NONE));
        }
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

