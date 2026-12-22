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
    /// Light or shade from the outline `width` inwards, fading smoothly, with round corners.
    /// `color`: as for `Glow`; it runs to `color2` like a border's (whose alpha isn't used).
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

/// How much of the pixel around `at` is inside the outline (0..1), and how much of it a line `width`
/// wide just inside the outline covers: the same maths as the pixel shader, for tests.
#[cfg(test)]
pub fn coverage(at: Pos2, rect: Rect, radii: [f32; 4], width: f32) -> (f32, f32) {
    // The shader only runs on the pixels of the box itself: the last 3 % at most of the smoothing, where a
    // round corner meets a side, would fall just outside it and isn't drawn (too faint to see).
    if !rect.contains(at) {
        return (0.0, 0.0);
    }
    let sd = rounded_sdf(at, rect, radii);
    let half = rect.size() / 2.0;
    let p = at - rect.center();
    let r = radii[match (p.x > 0.0, p.y > 0.0) {
        (false, false) => 0,
        (true, false) => 1,
        (true, true) => 2,
        (false, true) => 3,
    }]
    .min(half.x.min(half.y));
    let q = egui::vec2(p.x.abs() - half.x + r, p.y.abs() - half.y + r);
    let (mut slant, mut soft) = (0.0, 1.0);
    if q.x > 0.0 && q.y > 0.0 {
        let n = q.normalized();
        (slant, soft) = (2.0 * n.x * n.y, n.x + n.y);
    }
    let inside = (0.5 - sd / soft).clamp(0.0, 1.0);
    (inside, inside - (0.5 - (sd + width + 0.35 * slant) / soft).clamp(0.0, 1.0))
}

/// How strong the inner light is at `at` (0..1, before its own opacity): the same maths as the pixel
/// shader (`blurred_box`), here so that it can be tested.
#[cfg(test)]
pub fn inner_fade(at: Pos2, rect: Rect, radii: [f32; 4], width: f32) -> f32 {
    let near_erf = |x: f32| {
        let a = x.abs();
        let d = 1.0 + (0.278393 + (0.230389 + 0.078108 * a * a) * a) * a;
        x.signum() * (1.0 - 1.0 / d.powi(4))
    };
    let (half, p, sigma) = (rect.size() / 2.0, at - rect.center(), width / 2.5);
    let lim = half.x.min(half.y);
    let (from, to) = ((p.y - 3.0 * sigma).max(-half.y), (p.y + 3.0 * sigma).min(half.y));
    let row = (to - from) / 8.0;
    let mut sum = 0.0;
    for i in 0..8 {
        let y = from + row * (i as f32 + 0.5);
        let d = (y - p.y) / sigma;
        let side = |r: f32| {
            let r = r.min(lim);
            let up = (y.abs() - half.y + r).max(0.0);
            half.x - r + (r * r - up * up).max(0.0).sqrt()
        };
        let (left, right) = if y > 0.0 { (side(radii[3]), side(radii[2])) } else { (side(radii[0]), side(radii[1])) };
        let k = std::f32::consts::FRAC_1_SQRT_2 / sigma;
        sum += 0.5 * (near_erf((p.x + left) * k) - near_erf((p.x - right) * k)) * (-0.5 * d * d).exp();
    }
    let b = (sum * row * 0.39894228 / sigma).clamp(0.0, 1.0);
    ((1.0 - b * b - 0.006) / 0.994).clamp(0.0, 1.0)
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
    fn the_inner_light_fades_evenly_and_bends_round_the_corners() {
        let r = Rect::from_min_max(Pos2::ZERO, Pos2::new(200.0, 160.0));
        let radii = [8.0, 0.0, 30.0, 8.0];
        let at = |x: f32, y: f32| inner_fade(Pos2::new(x, y), r, radii, 24.0);
        // From the side inwards: strong, always weaker, gone.
        assert!((0.7..0.8).contains(&at(100.0, 0.5)), "{}", at(100.0, 0.5));
        for i in 0..24 {
            assert!(at(100.0, i as f32) >= at(100.0, i as f32 + 1.0));
        }
        assert!(at(100.0, 24.0) < 0.02);
        assert_eq!(at(100.0, 80.0), 0.0);
        // Alike on every side.
        assert!((at(100.0, 6.0) - at(6.0, 80.0)).abs() < 0.01);
        assert!((at(100.0, 6.0) - at(100.0, 154.0)).abs() < 0.01);
        // In a corner the light of both sides adds up (no straight mitre), more so in a round one.
        let depth = 10.0;
        assert!(at(depth, depth) > at(100.0, depth) * 1.5);
        assert!(at(200.0 - depth, depth) < at(depth, depth));
    }

    #[test]
    fn a_thin_line_is_as_strong_in_the_corners_as_on_the_sides() {
        let r = Rect::from_min_max(Pos2::ZERO, Pos2::new(60.0, 60.0));
        let line = |x: usize, y: usize| coverage(Pos2::new(x as f32 + 0.5, y as f32 + 0.5), r, [10.0; 4], 1.0).1;
        // On a straight side: one full pixel, nothing beside it.
        assert!(near(line(30, 0), 1.0) && near(line(30, 1), 0.0));
        // Round the corner every row holds at least as much line as a straight side has, spread evenly:
        // no gaps and no pixel that stands out by a jump from its neighbours.
        for y in 1..10 {
            let row: f32 = (0..12).map(|x| line(x, y)).sum();
            assert!(row >= 0.99, "row {y}: {row}");
        }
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
