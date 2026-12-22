//! The box's edge (border, glass edge, glows, the light under the mouse) drawn pixel by pixel by its own shader
//! (`shaders/edge.hlsl`): an `Edge` travels through egui as a paint callback, which the renderer
//! (`d3d.rs`) recognises and draws in its place among the other shapes. Should the shader ever not
//! load, plain egui outlines are drawn instead.

use egui::{Color32, Pos2, Rect};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Set by the renderer when the edge shader could not be made.
static SHADER_MISSING: AtomicBool = AtomicBool::new(false);

pub fn set_shader_missing(missing: bool) {
    SHADER_MISSING.store(missing, Ordering::Relaxed);
}

/// What to draw. Sizes are in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A line `width` wide just inside the outline, running from `color` (top left) to `color2`
    /// (bottom right); both are egui's premultiplied colours.
    Border { width: f32 },
    /// The cut edge of a pane of glass: clear for `hair`, a bright line `rim` wide, a soft fade
    /// `band` wide. `color`: not premultiplied; its alpha is the strength.
    Glass { hair: f32, rim: f32, band: f32 },
    /// A soft glow from the outline `width` inwards. `color`: not premultiplied; its alpha is the
    /// strength at the edge.
    Glow { width: f32 },
    /// Light or shade from the outline `width` inwards, fading smoothly. `color`: as for `Glow`.
    Inner { width: f32 },
    /// The line `width` wide just inside the outline, lit around the point `at` and gone `radius`
    /// away from it. `color`: as for `Glow`.
    Light { width: f32, at: Pos2, radius: f32 },
}

/// One thing to draw along a box's outline (the paint callback's rectangle).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub kind: Kind,
    /// Top left, top right, bottom right, bottom left; 0 = square.
    pub radii: [f32; 4],
    pub color: [f32; 4],
    pub color2: [f32; 4],
}

/// The bytes of an egui colour as the shader takes them.
pub fn floats(c: Color32) -> [f32; 4] {
    c.to_array().map(|v| v as f32 / 255.0)
}

/// Puts `edge` on the box `rect`, with the painter's clipping and fading.
pub fn paint(painter: &egui::Painter, rect: Rect, mut edge: Edge) {
    if SHADER_MISSING.load(Ordering::Relaxed) {
        paint_plain(painter, rect, &edge);
        return;
    }
    // egui can't fade a callback by itself.
    let k = painter.opacity();
    if k < 1.0 {
        match edge.kind {
            Kind::Border { .. } => {
                edge.color = edge.color.map(|v| v * k);
                edge.color2 = edge.color2.map(|v| v * k);
            }
            _ => edge.color[3] *= k,
        }
    }
    painter.add(egui::Shape::Callback(egui::PaintCallback { rect, callback: Arc::new(edge) }));
}

/// Without the shader: an ordinary egui outline that stands for the edge.
fn paint_plain(painter: &egui::Painter, rect: Rect, edge: &Edge) {
    let [r, g, b, a] = edge.color.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
    let (width, color) = match edge.kind {
        // A plain outline cannot follow the mouse.
        Kind::Light { .. } => return,
        Kind::Border { width } => (width, Color32::from_rgba_premultiplied(r, g, b, a)),
        Kind::Glass { rim, .. } => (rim, Color32::from_rgba_unmultiplied(r, g, b, (a as f32 * 0.6) as u8)),
        Kind::Glow { width } | Kind::Inner { width } => (width / 4.0, Color32::from_rgba_unmultiplied(r, g, b, a / 2)),
    };
    let [nw, ne, se, sw] = edge.radii.map(|v| v.round().clamp(0.0, 40.0) as u8);
    painter.rect_stroke(rect, egui::CornerRadius { nw, ne, sw, se }, egui::Stroke::new(width, color), egui::StrokeKind::Inside);
}

/// A width in pixels, made a whole number of pixels when it is nearly one, so that a thin line
/// (1 point is 1.25 pixels at 125 %) is one crisp pixel on the straight sides.
pub fn crisp_width(px: f32) -> f32 {
    if px >= 1.0 && (px - px.round()).abs() <= 0.3 {
        px.round()
    } else {
        px
    }
}

/// The numbers the shader takes (its constant buffer), in physical pixels: the picture's size, the
/// box on whole pixels, the corner radii, both colours, what to draw with its sizes, and where
/// the mouse is.
pub fn constants(edge: &Edge, rect: Rect, ppp: f32, screen_px: [u32; 2]) -> [f32; 28] {
    let px = |p: Pos2| [(p.x * ppp).round(), (p.y * ppp).round()];
    let ([x0, y0], [x1, y1]) = (px(rect.min), px(rect.max));
    let par = match edge.kind {
        Kind::Border { width } => [0.0, crisp_width(width * ppp), 0.0, 0.0],
        Kind::Glass { hair, rim, band } => [1.0, hair * ppp, (rim * ppp).max(0.01), (band * ppp).max(0.01)],
        Kind::Glow { width } => [2.0, (width * ppp).max(0.01), 0.0, 0.0],
        Kind::Inner { width } => [3.0, (width * ppp).max(0.01), 0.0, 0.0],
        Kind::Light { width, .. } => [4.0, crisp_width(width * ppp), 0.0, 0.0],
    };
    let extra = match edge.kind {
        Kind::Light { at, radius, .. } => [at.x * ppp, at.y * ppp, (radius * ppp).max(1.0), 0.0],
        _ => [0.0; 4],
    };
    let mut out = [0.0; 28];
    let groups = [[screen_px[0] as f32, screen_px[1] as f32, 0.0, 0.0], [x0, y0, x1, y1], edge.radii.map(|r| r * ppp), edge.color, edge.color2, par, extra];
    for (to, from) in out.chunks_exact_mut(4).zip(groups) {
        to.copy_from_slice(&from);
    }
    out
}

/// How far `at` is from the outline of a rounded rectangle (below 0 inside): the same maths as
/// the pixel shader, here so that it can be tested.
#[cfg_attr(not(test), allow(dead_code))]
pub fn rounded_sdf(at: Pos2, rect: Rect, radii: [f32; 4]) -> f32 {
    let half = rect.size() / 2.0;
    let p = at - rect.center();
    let r = match (p.x > 0.0, p.y > 0.0) {
        (false, false) => radii[0],
        (true, false) => radii[1],
        (true, true) => radii[2],
        (false, true) => radii[3],
    };
    let r = r.min(half.x.min(half.y));
    let q = egui::vec2(p.x.abs() - half.x + r, p.y.abs() - half.y + r);
    egui::vec2(q.x.max(0.0), q.y.max(0.0)).length() + q.x.max(q.y).min(0.0) - r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    #[test]
    fn distance_to_a_rounded_box() {
        let r = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 60.0));
        let radii = [10.0, 0.0, 20.0, 0.0];
        // Straight sides and the centre.
        assert!(near(rounded_sdf(Pos2::new(50.0, 0.0), r, radii), 0.0));
        assert!(near(rounded_sdf(Pos2::new(50.0, 30.0), r, radii), -30.0));
        assert!(near(rounded_sdf(Pos2::new(105.0, 30.0), r, radii), 5.0));
        // Each corner has its own radius: the round top left leaves the very corner outside, the
        // square top right has it on the outline.
        assert!(near(rounded_sdf(Pos2::new(0.0, 0.0), r, radii), 200.0_f32.sqrt() - 10.0));
        assert!(near(rounded_sdf(Pos2::new(100.0, 0.0), r, radii), 0.0));
        assert!(near(rounded_sdf(Pos2::new(100.0, 60.0), r, radii), 800.0_f32.sqrt() - 20.0));
        // A radius bigger than half the box is cut to it.
        assert!(near(rounded_sdf(Pos2::new(50.0, 30.0), r, [500.0; 4]), -30.0));
    }

    #[test]
    fn thin_lines_are_whole_pixels() {
        assert!(near(crisp_width(1.25), 1.0));
        assert!(near(crisp_width(1.0), 1.0));
        assert!(near(crisp_width(2.5), 2.5));
        assert!(near(crisp_width(3.75), 4.0));
        assert!(near(crisp_width(0.625), 0.625));
    }

    #[test]
    fn the_box_lies_on_whole_pixels() {
        let e = Edge { kind: Kind::Border { width: 1.0 }, radii: [8.0; 4], color: [1.0; 4], color2: [1.0; 4] };
        let c = constants(&e, Rect::from_min_max(Pos2::new(0.5, 1.0), Pos2::new(100.3, 50.0)), 1.25, [200, 100]);
        assert_eq!(&c[4..8], &[1.0, 1.0, 125.0, 63.0]);
        assert_eq!(&c[8..12], &[10.0; 4]);
        assert_eq!(&c[20..22], &[0.0, 1.0]);
    }
}
