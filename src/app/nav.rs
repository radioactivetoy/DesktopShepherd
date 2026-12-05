use super::*;

/// A list of categories down the left side of a window (like Windows 11 Settings): full-width
/// rows, the chosen one filled with a small accent bar at its left edge. `None` in `items` draws
/// a thin separator. Returns true when the person picked another entry (`selected` is updated).
pub(super) fn nav_list<T: Copy + PartialEq>(ui: &mut egui::Ui, items: &[Option<(T, &str)>], selected: &mut T) -> bool {
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = 2.0;
    for item in items {
        let Some((id, label)) = item else {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
            ui.painter().hline(r.x_range().shrink(6.0), r.center().y, egui::Stroke::new(1.0_f32, crate::theme::line()));
            continue;
        };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
        let on = *id == *selected;
        let p = ui.painter();
        let row = r.shrink2(Vec2::new(2.0, 0.0));
        if on {
            p.rect_filled(row, egui::CornerRadius::same(6), accent().linear_multiply(0.22));
            let bar = Rect::from_center_size(Pos2::new(row.min.x + 3.0, row.center().y), Vec2::new(3.0, 16.0));
            p.rect_filled(bar, egui::CornerRadius::same(2), accent());
        } else if resp.hovered() {
            p.rect_filled(row, egui::CornerRadius::same(6), crate::theme::hover());
        }
        let color = if on { crate::theme::strong() } else { crate::theme::text() };
        p.text(Pos2::new(row.min.x + 14.0, row.center().y), egui::Align2::LEFT_CENTER, *label, FontId::proportional(14.0), color);
        if resp.clicked() && !on {
            *selected = *id;
            changed = true;
        }
    }
    changed
}
