//! Reordering a list by dragging, shared by the settings windows: a handle at the left of each
//! row, a line where the row would land, and the move on release (the caller does it with
//! `model::move_item`, so whatever it kept by item follows its item).

use egui::{Id, Rect, Response, Sense, Ui};

/// What is being dragged: (the list, the row). The list keeps two lists on one page apart.
#[derive(Clone, Copy)]
struct Dragged(Id, usize);

/// The drag handle of row `i` of `list`, `height` points tall.
pub fn handle(ui: &mut Ui, list: Id, i: usize, height: f32) -> Response {
    ui.dnd_drag_source(list.with(i), Dragged(list, i), |ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, height), Sense::hover());
        let c = crate::theme::soft();
        for k in 0..3 {
            let y = rect.center().y + (k as f32 - 1.0) * 4.0;
            ui.painter().line_segment([egui::pos2(rect.left() + 3.0, y), egui::pos2(rect.right() - 3.0, y)], egui::Stroke::new(1.5_f32, c));
        }
    })
    .response
    .on_hover_text(crate::i18n::t("Drag to change the order"))
}

/// Call after the rows are drawn, with each row's rectangle: while a row of `list` is dragged over
/// them, draws the line where it would land; on release returns the move to make (from, to).
pub fn drop_at(ui: &Ui, list: Id, rows: &[Rect]) -> Option<(usize, usize)> {
    let ctx = ui.ctx();
    let (Some(p), Some(pos)) = (egui::DragAndDrop::payload::<Dragged>(ctx), ctx.pointer_interact_pos()) else { return None };
    let (first, last) = (rows.first()?, rows.last()?);
    if p.0 != list || !rows.iter().fold(*first, |a, r| a.union(*r)).expand2(egui::vec2(60.0, 24.0)).contains(pos) {
        return None;
    }
    let at = rows.iter().filter(|r| r.center().y < pos.y).count();
    let y = if at < rows.len() { rows[at].top() - 3.0 } else { last.bottom() + 3.0 };
    ui.painter().line_segment([egui::pos2(first.left(), y), egui::pos2(first.right().max(last.right()), y)], egui::Stroke::new(2.0_f32, ui.visuals().selection.stroke.color));
    if !ctx.input(|i| i.pointer.any_released()) {
        return None;
    }
    egui::DragAndDrop::clear_payload(ctx);
    Some((p.1, landing(p.1, at)))
}

/// The new index of the row at `from` dropped into the gap before row `gap` (gap = number of rows
/// means after the last one).
fn landing(from: usize, gap: usize) -> usize {
    if gap > from {
        gap - 1
    } else {
        gap
    }
}

/// A list of `n` rows, each a line with a handle and then what `row` draws. Returns the move asked for.
pub fn rows(ui: &mut Ui, list: Id, n: usize, mut row: impl FnMut(&mut Ui, usize)) -> Option<(usize, usize)> {
    let rects: Vec<Rect> = (0..n)
        .map(|i| {
            ui.horizontal(|ui| {
                handle(ui, list, i, 18.0);
                row(ui, i);
            })
            .response
            .rect
        })
        .collect();
    drop_at(ui, list, &rects)
}

/// Applies a move to the array `data[key]`; true when something moved.
pub fn apply(data: &mut serde_json::Value, key: &str, moved: Option<(usize, usize)>) -> bool {
    let Some((from, to)) = moved else { return false };
    data.get_mut(key).and_then(|v| v.as_array_mut()).is_some_and(|a| crate::model::move_item(a, from, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_row_lands_in_the_gap() {
        assert_eq!(landing(0, 0), 0);
        assert_eq!(landing(0, 1), 0); // just below itself: stays
        assert_eq!(landing(0, 3), 2);
        assert_eq!(landing(2, 0), 0);
        assert_eq!(landing(2, 3), 2);
    }

    #[test]
    fn a_move_only_counts_when_it_moves() {
        let mut d = serde_json::json!({"a": [1, 2, 3]});
        assert!(apply(&mut d, "a", Some((2, 0))));
        assert_eq!(d["a"], serde_json::json!([3, 1, 2]));
        assert!(!apply(&mut d, "a", Some((1, 1))));
        assert!(!apply(&mut d, "a", None));
        assert!(!apply(&mut d, "none", Some((0, 1))));
        assert!(d.get("none").is_none());
    }
}
