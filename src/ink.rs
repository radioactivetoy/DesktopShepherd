//! Text colours for things drawn ON boxes. On a bright wallpaper the box being drawn switches to
//! dark ink (`set(true)` just before the box draws, `set(false)` after); menus and settings
//! panels never use this module (they have `theme.rs`).

use egui::Color32;
use std::sync::atomic::{AtomicBool, Ordering};

static DARK: AtomicBool = AtomicBool::new(false);

/// The box that draws next sits on a bright backdrop (dark ink).
pub fn set(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// The accent of the box that draws next (0 = none, else 0x01RRGGBB): the intense shade of the
/// wallpaper's colour when the box takes its colours from the wallpaper (like its highlight).
static ACCENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_accent(c: Option<Color32>) {
    let v = c.map(|c| 0x0100_0000 | (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32).unwrap_or(0);
    ACCENT.store(v, Ordering::Relaxed);
}

/// The box's wallpaper accent if it has one, otherwise `default`.
pub fn accent_or(default: Color32) -> Color32 {
    match ACCENT.load(Ordering::Relaxed) {
        0 => default,
        v => Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8),
    }
}

/// The glass tint [r, g, b, a] of the box that draws next, as the box pass worked it out (wallpaper
/// colour, night darkening included). Set per box like `set`; the program's own acrylic layer and
/// the grain use it so they match what Windows draws under a normal glass box.
static TINT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_tint(t: [u8; 4]) {
    TINT.store(u32::from_be_bytes(t), Ordering::Relaxed);
}

pub fn tint() -> [u8; 4] {
    TINT.load(Ordering::Relaxed).to_be_bytes()
}

/// How dark the box that draws next is made by the night look, in percent (0 = not at night or
/// not asked for). Set per box by the box pass, like `set`.
static NIGHT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_night(percent: u8) {
    NIGHT.store(percent.min(100), Ordering::Relaxed);
}

/// A box background colour darkened toward black by the night look.
pub fn night_rgb([r, g, b]: [u8; 3]) -> [u8; 3] {
    let k = 1.0 - NIGHT.load(Ordering::Relaxed) as f32 / 100.0;
    [(r as f32 * k).round() as u8, (g as f32 * k).round() as u8, (b as f32 * k).round() as u8]
}

/// A box tint opacity made a bit stronger by the night look (up to 30 % of what is missing).
pub fn night_alpha(a: u8) -> u8 {
    let n = NIGHT.load(Ordering::Relaxed) as f32 / 100.0;
    (a as f32 + (255.0 - a as f32) * 0.3 * n).round().clamp(0.0, 255.0) as u8
}

fn pick(light: Color32, dark: Color32) -> Color32 {
    if is_dark() {
        dark
    } else {
        light
    }
}

/// Main text.
pub fn text() -> Color32 {
    pick(Color32::from_gray(230), Color32::from_gray(20))
}

/// Strongest text (white / black).
pub fn strong() -> Color32 {
    pick(Color32::WHITE, Color32::BLACK)
}

/// Secondary text.
pub fn soft() -> Color32 {
    pick(Color32::from_gray(222), Color32::from_gray(45))
}

/// Faint text and hints.
pub fn faint() -> Color32 {
    pick(Color32::from_gray(200), Color32::from_gray(65))
}

/// Thin lines and separators.
pub fn line() -> Color32 {
    pick(Color32::from_white_alpha(28), Color32::from_black_alpha(40))
}

/// Draws the shadow of a text one whole physical pixel (at least) down and right of `pos`, and
/// returns `pos` snapped to the pixel grid: draw the text itself there. egui rounds every text
/// position to a pixel, so a fractional offset (1 pt = 1.25 px at 125 %) came out as 1 or 2 px
/// depending on where the label sat, and some labels got a detached, blurry shadow.
pub fn text_shadow(painter: &egui::Painter, pos: egui::Pos2, galley: &std::sync::Arc<egui::Galley>, scale: f32) -> egui::Pos2 {
    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let snap = |v: f32| (v * ppp).round() / ppp;
    let at = egui::Pos2::new(snap(pos.x), snap(pos.y));
    let off = (scale.max(0.6) * ppp).round().max(1.0) / ppp;
    painter.galley_with_override_text_color(at + egui::Vec2::splat(off), galley.clone(), halo());
    at
}

/// The halo / shadow drawn 1 px behind text.
pub fn halo() -> Color32 {
    pick(Color32::from_black_alpha(200), Color32::from_white_alpha(150))
}

/// A light-on-glass colour mapped to its dark-ink equivalent when the box is on a bright
/// backdrop. Light greys/whites become dark greys (alpha kept); colours keep their hue but are
/// darkened enough to read.
pub fn adapt(c: Color32) -> Color32 {
    if !is_dark() {
        return c;
    }
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let mx = r.max(g).max(b) as i32;
    let mn = r.min(g).min(b) as i32;
    let lum = (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) as i32;
    if mx - mn < 28 {
        // A grey: mirror it (white -> black, 165 -> ~80, 230 -> ~20).
        if lum < 90 {
            return c; // already dark
        }
        let v = ((255 - lum) as f32 * 0.9 - 2.0).clamp(0.0, 255.0) as u8;
        return Color32::from_rgba_unmultiplied(v, v, v, a);
    }
    // A colour: same hue, darkened until it reads on a bright backdrop (light blue -> deep blue;
    // a mid shade, lightness 115, still blended into a bright tinted box).
    const MAX_LUM: i32 = 72;
    if lum > MAX_LUM {
        let k = MAX_LUM as f32 / lum as f32;
        return Color32::from_rgba_unmultiplied((r as f32 * k) as u8, (g as f32 * k) as u8, (b as f32 * k) as u8, a);
    }
    c
}

/// `Color32::from_gray(v)` for text/lines on glass: mirrored to a dark grey on bright backdrops.
pub fn gray(v: u8) -> Color32 {
    adapt(Color32::from_gray(v))
}

/// `Color32::from_white_alpha(a)` for fills and lines: black on bright backdrops (a little stronger).
pub fn white_alpha(a: u8) -> Color32 {
    if is_dark() {
        Color32::from_black_alpha(((a as f32) * 1.4).min(255.0) as u8)
    } else {
        Color32::from_white_alpha(a)
    }
}

/// A label with a 1 px halo behind it (reads on busy or bright glass). Centred in the row like
/// `ui.label` would be in a centred layout; use inside `vertical_centered`.
pub fn halo_label(ui: &mut egui::Ui, text: String, size: f32, color: Color32) {
    let g = ui.painter().layout_no_wrap(text, egui::FontId::proportional(size), color);
    let (rect, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
    ui.painter().galley_with_override_text_color(rect.min + egui::vec2(1.0, 1.0), g.clone(), halo());
    ui.painter().galley(rect.min, g, color);
}

/// Background of an entry field on a box: darkens behind light text, lightens behind dark text.
pub fn field() -> Color32 {
    pick(Color32::from_black_alpha(60), Color32::from_white_alpha(55))
}

/// A hovered row on a box: a quieter version of `field`.
pub fn row_hover() -> Color32 {
    pick(Color32::from_black_alpha(35), Color32::from_white_alpha(40))
}
