//! The Drawing pad widget.

use super::*;

pub(super) struct Sketch;

/// Cached parsed strokes: ((stroke count, total points, edits), [(pen colour, pen width, points as 0..1 fractions)]).
type SketchCache = ((usize, usize, u64), std::sync::Arc<Vec<(usize, f32, Vec<[f32; 2]>)>>);

/// Pen widths: thin, medium (also every drawing from before there was a choice) and thick.
const WIDTHS: [f32; 3] = [1.5, 2.5, 5.0];
/// How far the eraser reaches, for the same three.
const ERASERS: [f32; 3] = [6.0, 10.0, 18.0];
/// Rubbing through a line leaves two, so this is well above what gets drawn by hand.
const MAX_STROKES: usize = 1000;
/// Steps "Undo" remembers.
const MAX_UNDO: usize = 30;

/// One step to take back (kept in memory only).
#[derive(Clone)]
enum Step {
    /// A stroke was drawn; with the oldest strokes that made room for it.
    Drew(std::sync::Arc<Vec<Value>>),
    /// Erased or cleared: the strokes as they were before.
    Was(std::sync::Arc<Vec<Value>>),
}

/// The pad's temporary state (per box, never saved).
#[derive(Clone, Default)]
struct Pad {
    eraser: bool,
    undo: Vec<Step>,
    /// Counts changes that the number of strokes and points may not show (for the cache).
    edits: u64,
    /// While the eraser is dragged: where it was, and whether this drag has erased anything.
    rubbed: Option<([f32; 2], bool)>,
}

impl Pad {
    fn remember(&mut self, step: Step) {
        self.undo.push(step);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }
}

fn take_back(strokes: &mut Vec<Value>, step: Step) {
    match step {
        Step::Drew(dropped) => {
            strokes.pop();
            strokes.splice(0..0, dropped.iter().cloned());
        }
        Step::Was(before) => *strokes = before.as_ref().clone(),
    }
}

/// What is left of a line (points in pixels) after erasing the circle around `c`: None = untouched.
fn erase(pts: &[[f32; 2]], c: [f32; 2], r: f32) -> Option<Vec<Vec<[f32; 2]>>> {
    let inside = |p: [f32; 2]| (p[0] - c[0]).hypot(p[1] - c[1]) < r;
    let first = *pts.first()?;
    if pts.len() == 1 {
        return inside(first).then(Vec::new);
    }
    let mut touched = inside(first);
    let mut pieces = Vec::new();
    let mut piece = if touched { Vec::new() } else { vec![first] };
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        // Where this segment is inside the circle (as parts of its length).
        let (dx, dy, fx, fy) = (b[0] - a[0], b[1] - a[1], a[0] - c[0], a[1] - c[1]);
        let (qa, qb, qc) = (dx * dx + dy * dy, 2.0 * (fx * dx + fy * dy), fx * fx + fy * fy - r * r);
        let d = qb * qb - 4.0 * qa * qc;
        let span = (qa > 0.0 && d > 0.0).then(|| (((-qb - d.sqrt()) / (2.0 * qa)).max(0.0), ((-qb + d.sqrt()) / (2.0 * qa)).min(1.0))).filter(|s| s.0 < s.1);
        match span {
            Some((from, to)) => {
                touched = true;
                if from > 0.0 {
                    piece.push(at(from));
                }
                pieces.push(std::mem::take(&mut piece));
                if to < 1.0 {
                    piece = vec![at(to), b];
                }
            }
            None if !inside(b) => piece.push(b),
            None => touched = true,
        }
    }
    pieces.push(piece);
    pieces.retain(|p| p.len() > 1);
    touched.then_some(pieces)
}

fn points(stroke: &Value) -> Vec<[f32; 2]> {
    stroke["p"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32])
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Erases the circle at `at` (pixels from the pad's corner) on a pad of `size` pixels. The pieces left
/// of a stroke keep its colour and width. True if anything went.
fn erase_strokes(strokes: &mut Vec<Value>, size: [f32; 2], at: [f32; 2], r: f32) -> bool {
    let mut any = false;
    let mut i = 0;
    while i < strokes.len() {
        let px: Vec<[f32; 2]> = points(&strokes[i]).iter().map(|p| [p[0] * size[0], p[1] * size[1]]).collect();
        let Some(pieces) = erase(&px, at, r) else {
            i += 1;
            continue;
        };
        any = true;
        let old = strokes.remove(i);
        for piece in pieces {
            let mut stroke = old.clone();
            let round = |v: f32| (v as f64 * 1000.0).round() / 1000.0;
            stroke["p"] = Value::Array(piece.iter().map(|p| json!([round(p[0] / size[0]), round(p[1] / size[1])])).collect());
            strokes.insert(i, stroke);
            i += 1;
        }
    }
    any
}

/// A small button of the pad's strip; `selected` gets a soft round background.
fn tool(ui: &mut Ui, width: f32, selected: bool, tip: &str) -> (egui::Rect, egui::Response) {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(width, 18.0), Sense::click());
    if selected || r.hovered() {
        ui.painter().rect_filled(rect, 5.0, crate::ink::row_hover());
    }
    (rect, r.on_hover_text(tip))
}

fn glyph(ui: &Ui, rect: egui::Rect, glyph: &str, color: Color32) {
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(13.0), color);
}

impl DeskWidget for Sketch {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        if !data.get("strokes").map(|s| s.is_array()).unwrap_or(false) {
            data["strokes"] = json!([]);
        }
        let colors = [
            crate::ink::strong(),
            Color32::from_rgb(255, 99, 99),
            Color32::from_rgb(255, 210, 80),
            Color32::from_rgb(110, 220, 120),
            Color32::from_rgb(90, 170, 255),
        ];
        let sel = data.get("pen").and_then(|v| v.as_u64()).unwrap_or(0) as usize % colors.len();
        let width = data.get("width").and_then(|v| v.as_u64()).unwrap_or(1).min(2) as usize;
        // (Per box: every box's widget has the same egui ids.)
        let bid = current_box(ui.ctx());
        let pad_id = egui::Id::new(("sketch-pad", bid));
        let mut pad: Pad = ui.ctx().data(|d| d.get_temp(pad_id)).unwrap_or_default();
        // The strip wraps onto a second line on a narrow pad.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
            for (i, c) in colors.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(egui::vec2(16.0, 18.0), Sense::click());
                ui.painter().circle_filled(rect.center(), if i == sel && !pad.eraser { 7.5 } else { 5.5 }, *c);
                if r.clicked() {
                    pad.eraser = false;
                    if i != sel {
                        data["pen"] = json!(i);
                        out.changed = true;
                    }
                }
            }
            ui.add_space(6.0);
            // The widths also set the eraser's size.
            for (i, tip) in [t("Thin pen"), t("Medium pen"), t("Thick pen")].into_iter().enumerate() {
                let (rect, r) = tool(ui, 16.0, i == width, tip);
                ui.painter().circle_filled(rect.center(), [1.5, 3.0, 5.0][i], crate::ink::soft());
                if r.clicked() && i != width {
                    data["width"] = json!(i);
                    out.changed = true;
                }
            }
            let (rect, r) = tool(ui, 18.0, pad.eraser, t("Eraser"));
            glyph(ui, rect, "\u{E75C}", crate::ink::strong());
            if r.clicked() {
                pad.eraser = !pad.eraser;
            }
            ui.add_space(6.0);
            let can = !pad.undo.is_empty();
            let (rect, r) = tool(ui, 18.0, false, t("Undo"));
            glyph(ui, rect, "\u{E7A7}", if can { crate::ink::strong() } else { crate::ink::white_alpha(70) });
            if r.clicked() {
                if let (Some(step), Some(a)) = (pad.undo.pop(), data["strokes"].as_array_mut()) {
                    take_back(a, step);
                    pad.edits += 1;
                    out.changed = true;
                }
            }
            // Clear sits apart, at the end.
            ui.add_space(10.0);
            let (rect, r) = tool(ui, 18.0, false, t("Erase all"));
            glyph(ui, rect, "\u{E74D}", crate::ink::soft());
            if r.clicked() {
                if let Some(a) = data["strokes"].as_array_mut().filter(|a| !a.is_empty()) {
                    pad.remember(Step::Was(std::sync::Arc::new(std::mem::take(a))));
                    pad.edits += 1;
                    out.changed = true;
                }
            }
        });
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::drag());
        let painter = ui.painter_at(rect);
        let size = [rect.width().max(1.0), rect.height().max(1.0)];
        let width = data.get("width").and_then(|v| v.as_u64()).unwrap_or(1).min(2) as usize;
        if pad.eraser {
            if resp.dragged() {
                if let (Some(pos), Some(a)) = (resp.interact_pointer_pos(), data["strokes"].as_array_mut()) {
                    let to = [pos.x - rect.min.x, pos.y - rect.min.y];
                    let (from, mut erased) = pad.rubbed.unwrap_or((to, false));
                    let r = ERASERS[width];
                    // Rub the whole way from the last place, so a fast drag leaves no gaps.
                    let steps = ((to[0] - from[0]).hypot(to[1] - from[1]) / (r / 2.0)).ceil().max(1.0) as usize;
                    let before = (!erased).then(|| a.clone());
                    let mut now = false;
                    for k in 1..=steps {
                        let f = k as f32 / steps as f32;
                        now |= erase_strokes(a, size, [from[0] + (to[0] - from[0]) * f, from[1] + (to[1] - from[1]) * f], r);
                    }
                    if now {
                        // One "Undo" for the whole drag.
                        if let Some(b) = before {
                            pad.remember(Step::Was(std::sync::Arc::new(b)));
                        }
                        erased = true;
                        pad.edits += 1;
                    }
                    pad.rubbed = Some((to, erased));
                }
            }
            if resp.drag_stopped() {
                out.changed |= pad.rubbed.take().map(|r| r.1).unwrap_or(false);
            }
        } else {
            if resp.drag_started() {
                if let Some(arr) = data["strokes"].as_array_mut() {
                    arr.push(json!({ "c": sel, "w": width, "p": [] }));
                    // At most this many strokes: the oldest go first.
                    let extra = arr.len().saturating_sub(MAX_STROKES);
                    let dropped: Vec<Value> = arr.drain(..extra).collect();
                    pad.remember(Step::Drew(std::sync::Arc::new(dropped)));
                }
            }
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                    let ny = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                    if let Some(last) = data["strokes"].as_array_mut().and_then(|a| a.last_mut()) {
                        if let Some(pts) = last["p"].as_array_mut() {
                            // Keep the saved drawing small: skip points closer than ~2 px to the last
                            // one, and at most 2000 points per stroke.
                            let (px, py) = ((nx * 1000.0).round() / 1000.0, (ny * 1000.0).round() / 1000.0);
                            let near = pts.last().and_then(|l| l.as_array()).map(|l| {
                                let (lx, ly) = (l.first().and_then(|v| v.as_f64()).unwrap_or(-1.0) as f32, l.get(1).and_then(|v| v.as_f64()).unwrap_or(-1.0) as f32);
                                ((px - lx) * rect.width()).abs() < 2.0 && ((py - ly) * rect.height()).abs() < 2.0
                            });
                            if !near.unwrap_or(false) && pts.len() < 2000 {
                                pts.push(json!([px, py]));
                            }
                        }
                    }
                }
            }
            if resp.drag_stopped() {
                out.changed = true;
            }
        }
        if let Some(strokes) = data["strokes"].as_array() {
            // The parsed points are cached (per box) and rebuilt only when the strokes change.
            let total: usize = strokes.iter().map(|s| s["p"].as_array().map(|a| a.len()).unwrap_or(0)).sum();
            let key = (strokes.len(), total, pad.edits);
            let cache_id = egui::Id::new(("sketch-points", bid));
            let cached: Option<SketchCache> = ui.ctx().data(|d| d.get_temp(cache_id));
            let parsed = match cached.filter(|c| c.0 == key) {
                Some(c) => c.1,
                None => {
                    let v: Vec<(usize, f32, Vec<[f32; 2]>)> = strokes
                        .iter()
                        .map(|s| {
                            let w = s["w"].as_u64().map(|w| WIDTHS[w.min(2) as usize]).unwrap_or(WIDTHS[1]);
                            (s["c"].as_u64().unwrap_or(0) as usize, w, points(s))
                        })
                        .collect();
                    let v = std::sync::Arc::new(v);
                    ui.ctx().data_mut(|d| d.insert_temp(cache_id, (key, v.clone())));
                    v
                }
            };
            for (ci, w, raw) in parsed.iter() {
                let c = colors[*ci % colors.len()];
                let pts: Vec<Pos2> = raw.iter().map(|p| Pos2::new(rect.min.x + p[0] * rect.width(), rect.min.y + p[1] * rect.height())).collect();
                if pts.len() == 1 {
                    painter.circle_filled(pts[0], w * 0.6, c);
                } else if pts.len() > 1 {
                    painter.add(egui::Shape::line(pts, Stroke::new(*w, c)));
                }
            }
        }
        // The eraser's reach, under the mouse.
        if let Some(p) = resp.hover_pos().or_else(|| resp.interact_pointer_pos()).filter(|_| pad.eraser) {
            painter.circle_stroke(p, ERASERS[width], Stroke::new(1.0_f32, crate::ink::soft()));
        }
        ui.ctx().data_mut(|d| d.insert_temp(pad_id, pad));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erasing_cuts_a_line_where_the_eraser_is() {
        let line = [[0.0, 0.0], [100.0, 0.0]];
        let erase = |pts: &[[f32; 2]], c, r| erase(pts, c, r).map(|left| left.iter().map(|l| l.iter().map(|p| [p[0].round(), p[1].round()]).collect::<Vec<_>>()).collect::<Vec<_>>());
        assert_eq!(erase(&line, [50.0, 30.0], 10.0), None);
        assert_eq!(erase(&line, [50.0, 0.0], 10.0), Some(vec![vec![[0.0, 0.0], [40.0, 0.0]], vec![[60.0, 0.0], [100.0, 0.0]]]));
        assert_eq!(erase(&line, [0.0, 0.0], 10.0), Some(vec![vec![[10.0, 0.0], [100.0, 0.0]]]));
        assert_eq!(erase(&line, [50.0, 0.0], 80.0), Some(Vec::new()));
        assert_eq!(erase(&[[5.0, 5.0]], [5.0, 6.0], 3.0), Some(Vec::new()));
        assert_eq!(erase(&[[5.0, 5.0]], [50.0, 50.0], 3.0), None);
    }

    #[test]
    fn undo_takes_back_drawing_erasing_and_clearing() {
        let old = json!({ "c": 1, "p": [[0.0, 0.5], [1.0, 0.5]] });
        let mut a = vec![old.clone()];
        let before = a.clone();
        assert!(erase_strokes(&mut a, [100.0, 100.0], [50.0, 50.0], 10.0));
        assert_eq!(a.len(), 2);
        assert!(a.iter().all(|s| s["c"] == 1));
        take_back(&mut a, Step::Was(std::sync::Arc::new(before)));
        assert_eq!(a, vec![old.clone()]);
        a.push(json!({ "c": 0, "p": [] }));
        take_back(&mut a, Step::Drew(std::sync::Arc::new(vec![json!({ "c": 4 })])));
        assert_eq!(a, vec![json!({ "c": 4 }), old]);
    }
}
