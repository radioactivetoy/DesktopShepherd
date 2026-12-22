//! The Drawing pad widget.

use super::*;

pub(super) struct Sketch;

/// Cached parsed strokes: ((stroke count, total points), [(pen colour, points as 0..1 fractions)]).
type SketchCache = ((usize, usize), std::sync::Arc<Vec<(usize, Vec<[f32; 2]>)>>);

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
        ui.horizontal(|ui| {
            for (i, c) in colors.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
                ui.painter().circle_filled(rect.center(), if i == sel { 7.5 } else { 5.5 }, *c);
                if r.clicked() {
                    data["pen"] = json!(i);
                    out.changed = true;
                }
            }
            if ui.small_button(t("Erase all")).clicked() {
                data["strokes"] = json!([]);
                out.changed = true;
            }
        });
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::drag());
        let painter = ui.painter_at(rect);
        if resp.drag_started() {
            if let Some(arr) = data["strokes"].as_array_mut() {
                arr.push(json!({ "c": sel, "p": [] }));
                // At most 300 strokes: the oldest go first.
                if arr.len() > 300 {
                    let extra = arr.len() - 300;
                    arr.drain(..extra);
                }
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
        if let Some(strokes) = data["strokes"].as_array() {
            // The parsed points are cached (per box) and rebuilt only when the strokes change.
            let total: usize = strokes.iter().map(|s| s["p"].as_array().map(|a| a.len()).unwrap_or(0)).sum();
            let key = (strokes.len(), total);
            let cache_id = ui.make_persistent_id("sketch-points");
            let cached: Option<SketchCache> = ui.ctx().data(|d| d.get_temp(cache_id));
            let parsed = match cached.filter(|c| c.0 == key) {
                Some(c) => c.1,
                None => {
                    let v: Vec<(usize, Vec<[f32; 2]>)> = strokes
                        .iter()
                        .map(|s| {
                            let pts = s["p"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|p| {
                                            let a = p.as_array()?;
                                            Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32])
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            (s["c"].as_u64().unwrap_or(0) as usize, pts)
                        })
                        .collect();
                    let v = std::sync::Arc::new(v);
                    ui.ctx().data_mut(|d| d.insert_temp(cache_id, (key, v.clone())));
                    v
                }
            };
            for (ci, raw) in parsed.iter() {
                let c = colors[*ci % colors.len()];
                let pts: Vec<Pos2> = raw.iter().map(|p| Pos2::new(rect.min.x + p[0] * rect.width(), rect.min.y + p[1] * rect.height())).collect();
                if pts.len() == 1 {
                    painter.circle_filled(pts[0], 1.5, c);
                } else if pts.len() > 1 {
                    painter.add(egui::Shape::line(pts, Stroke::new(2.5_f32, c)));
                }
            }
        }
        out
    }
}

