//! The picture behind a box's icons (`Fence.bg_image`). Reading and shrinking a photo happens on
//! a short-lived helper thread (never the UI thread); the box keeps one texture, made at most as
//! big as the box (cap 2048 px), blurred once at load when "Soften" is on, and its average
//! brightness (for the adaptive text). The texture is dropped as soon as the box has no picture,
//! is on another page, hidden or paused, and made again only when the file, the size bucket or the
//! blur setting changes. A missing or unreadable file draws nothing and is logged once.

use crate::model::Fence;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// Everything a loaded picture depends on. The size is bucketed (multiples of 256 px), so resizing
/// a box reloads only when it crosses into another bucket.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Key {
    path: String,
    w: u32,
    h: u32,
    blur: bool,
}

struct Loaded {
    key: Key,
    /// None = the file couldn't be used.
    image: Option<egui::ColorImage>,
    bright: f32,
}

/// What a box holds while its picture is shown.
pub struct Entry {
    key: Key,
    pub tex: Option<egui::TextureHandle>,
    /// Average brightness 0..1 of the picture as loaded (before dimming).
    pub bright: f32,
}

pub type Pics = HashMap<u64, Entry>;

static READY: Mutex<Option<HashMap<u64, Loaded>>> = Mutex::new(None);
static PENDING: Mutex<Option<HashMap<u64, Key>>> = Mutex::new(None);
static LOGGED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Largest picture kept, per side.
const MAX_SIDE: u32 = 2048;
/// With "Soften" the picture is made small first: blurred and scaled up it looks the same.
const BLUR_SIDE: u32 = 512;

fn bucket(px: u32) -> u32 {
    (px.div_ceil(256) * 256).clamp(256, MAX_SIDE)
}

/// Size to decode to: covers the box (`bw` x `bh` px), never larger than the picture itself, at
/// most `MAX_SIDE` (`BLUR_SIDE` when softened).
fn target_size(iw: u32, ih: u32, bw: u32, bh: u32, blur: bool) -> (u32, u32) {
    let (iw_f, ih_f) = (iw.max(1) as f32, ih.max(1) as f32);
    let mut s = (bw.min(MAX_SIDE) as f32 / iw_f).max(bh.min(MAX_SIDE) as f32 / ih_f).min(1.0);
    let cap = if blur { BLUR_SIDE } else { MAX_SIDE } as f32;
    s = s.min(cap / iw_f.max(ih_f));
    (((iw_f * s).round() as u32).max(1), ((ih_f * s).round() as u32).max(1))
}

/// Three passes of a box blur (about a Gaussian) over the colour channels of an RGBA buffer, with
/// edges repeated.
fn blur_rgba(px: &mut [u8], w: usize, h: usize, r: usize) {
    if w == 0 || h == 0 || r == 0 || px.len() < w * h * 4 {
        return;
    }
    let mut tmp = vec![0u8; px.len()];
    for _ in 0..3 {
        // Rows, then columns: `line` reads `n` samples `step` bytes apart from `src`, writes to `dst`.
        let pass = |src: &[u8], dst: &mut [u8], lines: usize, n: usize, line_step: usize, step: usize| {
            for l in 0..lines {
                for ch in 0..3 {
                    let at = |i: usize| src[l * line_step + i * step + ch] as u32;
                    let win = (2 * r + 1) as u32;
                    // Running sum over the window, edge samples repeated.
                    let mut sum: u32 = 0;
                    for k in 0..=2 * r {
                        sum += at(k.saturating_sub(r).min(n - 1));
                    }
                    for i in 0..n {
                        dst[l * line_step + i * step + ch] = ((sum + win / 2) / win) as u8;
                        let add = (i + r + 1).min(n - 1);
                        let sub = i.saturating_sub(r);
                        sum = sum + at(add) - at(sub);
                    }
                }
            }
        };
        pass(px, &mut tmp, h, w, w * 4, 4);
        pass(&tmp, px, w, h, 4, w * 4);
    }
}

/// Average brightness 0..1 (Rec. 709 weights on the stored values).
fn average_brightness(rgba: &[u8]) -> f32 {
    let n = rgba.len() / 4;
    if n == 0 {
        return 0.5;
    }
    // Every pixel of a small picture; a sample of a big one.
    let step = (n / 40_000).max(1);
    let (mut sum, mut cnt) = (0.0f64, 0u32);
    let mut i = 0;
    while i < n {
        let p = &rgba[i * 4..i * 4 + 3];
        sum += (0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64) / 255.0;
        cnt += 1;
        i += step;
    }
    (sum / cnt.max(1) as f64) as f32
}

fn load(key: &Key) -> Result<(egui::ColorImage, f32), String> {
    // Size limits stop a tiny file that claims a gigantic picture from eating the memory.
    let mut reader = image::ImageReader::open(&key.path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    let (tw, th) = target_size(img.width(), img.height(), key.w, key.h, key.blur);
    let small = if (tw, th) != (img.width(), img.height()) { img.resize_exact(tw, th, image::imageops::FilterType::Triangle) } else { img };
    let mut rgba = small.to_rgba8();
    drop(small);
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    if key.blur {
        let r = (w.max(h) / 64).clamp(2, 12);
        blur_rgba(&mut rgba, w, h, r);
    }
    let bright = average_brightness(&rgba);
    Ok((egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw()), bright))
}

fn log_once(path: &str, why: &str) {
    if let Ok(mut g) = LOGGED.lock() {
        if g.get_or_insert_with(Default::default).insert(path.to_string()) {
            crate::storage::log_line(&format!("box picture {path}: {why}"));
        }
    }
}

fn start_load(id: u64, key: Key) {
    let k = key.clone();
    let spawned = std::thread::Builder::new().name("box-picture".into()).spawn(move || {
        let result = std::panic::catch_unwind(|| load(&k)).unwrap_or_else(|_| Err("can't read that picture".to_string()));
        let loaded = match result {
            Ok((image, bright)) => Loaded { key: k.clone(), image: Some(image), bright },
            Err(e) => {
                log_once(&k.path, &e);
                Loaded { key: k.clone(), image: None, bright: 0.5 }
            }
        };
        if let Ok(mut g) = READY.lock() {
            g.get_or_insert_with(Default::default).insert(id, loaded);
        }
        if let Ok(mut g) = PENDING.lock() {
            if let Some(m) = g.as_mut() {
                m.remove(&id);
            }
        }
        #[cfg(windows)]
        crate::runloop::wake_after(std::time::Duration::ZERO);
    });
    if spawned.is_err() {
        // No thread: show no picture rather than trying again on every pass.
        log_once(&key.path, "can't start the loader");
        if let Ok(mut g) = READY.lock() {
            g.get_or_insert_with(Default::default).insert(id, Loaded { key, image: None, bright: 0.5 });
        }
        if let Ok(mut g) = PENDING.lock() {
            if let Some(m) = g.as_mut() {
                m.remove(&id);
            }
        }
    }
}

/// Brings box `fence`'s picture up to date: takes a finished load into a texture, starts a load
/// when the file, size bucket or blur changed, frees the picture when the box has none. `px` is
/// the box's size in pixels. Returns (something changed that needs the box drawn, a load is under
/// way so look again soon). Cheap when nothing changed (a map lookup).
pub fn sync(ctx: &egui::Context, pics: &mut Pics, fence: &Fence, px: [u32; 2]) -> (bool, bool) {
    let id = fence.id;
    let Some(path) = fence.bg_image.as_ref().filter(|p| !p.trim().is_empty()) else {
        return (pics.remove(&id).is_some(), false);
    };
    let want = Key { path: path.trim().to_string(), w: bucket(px[0]), h: bucket(px[1]), blur: fence.bg_blur };
    let mut changed = false;
    // A finished load for this box: used if it is still the one wanted, dropped otherwise.
    let done = READY.lock().ok().and_then(|mut g| g.as_mut().and_then(|m| m.remove(&id)));
    if let Some(l) = done.filter(|l| l.key == want) {
        let tex = l.image.map(|img| ctx.load_texture(format!("boxpic:{id}"), img, egui::TextureOptions::LINEAR));
        pics.insert(id, Entry { key: want.clone(), tex, bright: l.bright });
        changed = true;
    }
    if pics.get(&id).is_some_and(|e| e.key == want) {
        return (changed, false);
    }
    // One load per box at a time; a newer wish waits for the running one to end.
    let Ok(mut g) = PENDING.lock() else { return (changed, false) };
    let pending = g.get_or_insert_with(Default::default);
    if !pending.contains_key(&id) {
        pending.insert(id, want.clone());
        drop(g);
        start_load(id, want);
    }
    (changed, true)
}

/// A picture chosen in Windows' file picker, waiting for the Personalize window to take it.
static PICKED: Mutex<Option<(u64, String)>> = Mutex::new(None);
static PICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the file picker is open now.
pub fn picking() -> bool {
    PICKING.load(std::sync::atomic::Ordering::SeqCst)
}

/// Opens Windows' file picker for box `id`'s picture on its own thread (it waits for the person,
/// so it must never be the UI thread). The result comes back through `take_picked`.
pub fn start_choose(id: u64) {
    if PICKING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new().name("box-picture-picker".into()).spawn(move || {
        let picked = crate::desktop::pick_picture();
        if let (Some(p), Ok(mut slot)) = (picked, PICKED.lock()) {
            *slot = Some((id, p));
        }
        PICKING.store(false, std::sync::atomic::Ordering::SeqCst);
        #[cfg(windows)]
        crate::runloop::wake_after(std::time::Duration::ZERO);
    });
    if spawned.is_err() {
        PICKING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The picture chosen for box `id` in the file picker, once (None if nothing new).
pub fn take_picked(id: u64) -> Option<String> {
    let mut g = PICKED.lock().ok()?;
    if g.as_ref().is_some_and(|(b, _)| *b == id) {
        g.take().map(|(_, p)| p)
    } else {
        None
    }
}

/// Frees the picture of a box that isn't shown (other page, hidden, paused). Returns true if it held one.
pub fn release(pics: &mut Pics, id: u64) -> bool {
    pics.remove(&id).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_buckets_and_targets() {
        assert_eq!(bucket(100), 256);
        assert_eq!(bucket(256), 256);
        assert_eq!(bucket(257), 512);
        assert_eq!(bucket(5000), 2048);
        // A big photo shrinks to cover the box; a small one is never enlarged.
        assert_eq!(target_size(4000, 3000, 1024, 512, false), (1024, 768));
        assert_eq!(target_size(400, 300, 1024, 1024, false), (400, 300));
        // Softened pictures are made small first.
        let (w, h) = target_size(4000, 3000, 2048, 2048, true);
        assert!(w.max(h) <= 512 && w > h);
    }

    #[test]
    fn blur_spreads_a_spike_and_keeps_flat_areas() {
        let (w, h) = (16usize, 16usize);
        let mut flat = vec![100u8; w * h * 4];
        blur_rgba(&mut flat, w, h, 3);
        assert!(flat.iter().all(|v| *v == 100));
        let mut spike = vec![0u8; w * h * 4];
        for a in spike.chunks_mut(4) {
            a[3] = 255;
        }
        let mid = (8 * w + 8) * 4;
        spike[mid] = 255;
        blur_rgba(&mut spike, w, h, 3);
        assert!(spike[mid] < 255 && spike[mid] > 0);
        assert!(spike[(8 * w + 10) * 4] > 0, "the spike spread to its neighbours");
        assert_eq!(spike[mid + 3], 255, "alpha untouched");
    }

    #[test]
    fn brightness_of_black_and_white() {
        assert!(average_brightness(&[0, 0, 0, 255, 0, 0, 0, 255]) < 0.01);
        assert!(average_brightness(&[255, 255, 255, 255]) > 0.99);
    }
}
