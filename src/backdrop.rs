//! How bright is the wallpaper behind a box? (for the "darker text on bright wallpapers" option)
//!
//! A helper thread finds each monitor's wallpaper (Windows' `IDesktopWallpaper`; fallbacks: the
//! `TranscodedWallpaper` file, `CachedFiles`, or the plain background colour), shrinks it to a
//! small brightness grid per monitor and keeps it. Every 30 s it only looks at file dates and
//! sizes (cheap); the picture is decoded again only when something changed. Asleep otherwise.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, SystemTime};

const GW: usize = 48;
const GH: usize = 27;

struct Mon {
    rect: [i32; 4],
    /// GW*GH luminance cells (0..1), row by row; empty = unknown (no adaptation).
    grid: Vec<f32>,
    /// The wallpaper's main colour (for boxes tinted from the wallpaper); None = unknown.
    main: Option<[u8; 3]>,
}

static STATE: Mutex<Vec<Mon>> = Mutex::new(Vec::new());
static GEN: AtomicU64 = AtomicU64::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);
static POKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// Some box wants the wallpaper blurred by the program itself (Acrylic look).
static WANT_BLUR: AtomicBool = AtomicBool::new(false);
/// Look at the wallpaper again even if the files did not change (blur just asked for).
static FORCE: AtomicBool = AtomicBool::new(false);
/// The blurred wallpaper of each monitor, made by the helper thread while `WANT_BLUR` is on.
static BLUR: Mutex<Vec<BlurImg>> = Mutex::new(Vec::new());
/// A settings window shows look cards on the wallpaper: the helper also makes one small sharp and
/// one blurred picture of the first monitor's wallpaper, only while such a window is open.
static WANT_PREVIEW: AtomicBool = AtomicBool::new(false);
/// When a look card last asked for the pictures (milliseconds since the program started).
static PREVIEW_USED: AtomicU64 = AtomicU64::new(0);
static PREVIEW: Mutex<Option<WallPreview>> = Mutex::new(None);

/// The wallpaper for the look cards: the same crop sharp and blurred (RGBA).
#[derive(Clone)]
pub struct WallPreview {
    pub w: usize,
    pub h: usize,
    pub sharp: Vec<u8>,
    pub blurred: Vec<u8>,
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// A look card is being drawn: make sure the helper prepares the wallpaper pictures.
pub fn preview_touch() {
    PREVIEW_USED.store(now_ms(), Ordering::Relaxed);
    if !WANT_PREVIEW.swap(true, Ordering::Relaxed) {
        ensure_started();
        FORCE.store(true, Ordering::Relaxed);
        poke();
    }
}

/// The pictures for the look cards (None until the helper has made them).
pub fn preview_images() -> Option<WallPreview> {
    PREVIEW.lock().ok().and_then(|p| p.clone())
}

/// Called now and then by the app: when no look card has been drawn for a few seconds the helper
/// stops making the pictures and they are freed. True when something was freed.
pub fn preview_expire() -> bool {
    if WANT_PREVIEW.load(Ordering::Relaxed) && now_ms().saturating_sub(PREVIEW_USED.load(Ordering::Relaxed)) > 4000 {
        WANT_PREVIEW.store(false, Ordering::Relaxed);
        if let Ok(mut p) = PREVIEW.lock() {
            *p = None;
        }
        return true;
    }
    false
}

/// The helper works when brightness is wanted (adaptive text, tints) or a blurred wallpaper is.
fn active() -> bool {
    ENABLED.load(Ordering::Relaxed) || WANT_BLUR.load(Ordering::Relaxed) || WANT_PREVIEW.load(Ordering::Relaxed)
}

/// Changes whenever the brightness grids were recomputed.
pub fn generation() -> u64 {
    GEN.load(Ordering::Relaxed)
}

/// Turns the feature on (starts the helper thread once) or off.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if on {
        ensure_started();
        poke();
    }
}

fn ensure_started() {
    {
        if !STARTED.swap(true, Ordering::SeqCst) {
            let r = std::thread::Builder::new().name("backdrop".into()).spawn(worker);
            if r.is_err() {
                STARTED.store(false, Ordering::SeqCst);
            } else {
                let _ = std::thread::Builder::new().name("wallpaper-watch".into()).spawn(watch_wallpaper_file);
            }
        }
    }
}

/// Check right away (the wallpaper may have changed).
pub fn poke() {
    if !active() {
        return;
    }
    let (m, c) = &POKE;
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    *g = true;
    c.notify_all();
}

/// Average brightness (0 dark .. 1 bright) of the wallpaper under a rectangle in physical screen
/// pixels `[left, top, right, bottom]`; `None` when unknown.
pub fn brightness(rect_px: [i32; 4]) -> Option<f32> {
    let st = STATE.lock().ok()?;
    let (mut sum, mut n) = (0.0_f32, 0u32);
    let mut best: Option<(i64, usize)> = None; // monitor with most overlap
    for (mi, m) in st.iter().enumerate() {
        if m.grid.len() != GW * GH {
            continue;
        }
        let ox = (rect_px[2].min(m.rect[2]) - rect_px[0].max(m.rect[0])).max(0) as i64;
        let oy = (rect_px[3].min(m.rect[3]) - rect_px[1].max(m.rect[1])).max(0) as i64;
        if best.map(|b| ox * oy > b.0).unwrap_or(true) {
            best = Some((ox * oy, mi));
        }
        let (mw, mh) = ((m.rect[2] - m.rect[0]).max(1) as f32, (m.rect[3] - m.rect[1]).max(1) as f32);
        for j in 0..GH {
            let cy = m.rect[1] as f32 + (j as f32 + 0.5) * mh / GH as f32;
            if cy < rect_px[1] as f32 || cy >= rect_px[3] as f32 {
                continue;
            }
            for i in 0..GW {
                let cx = m.rect[0] as f32 + (i as f32 + 0.5) * mw / GW as f32;
                if cx >= rect_px[0] as f32 && cx < rect_px[2] as f32 {
                    sum += m.grid[j * GW + i];
                    n += 1;
                }
            }
        }
    }
    if n > 0 {
        return Some(sum / n as f32);
    }
    // A box smaller than one cell: take the cell under its centre.
    let (_, mi) = best?;
    let m = st.get(mi)?;
    let (cx, cy) = ((rect_px[0] + rect_px[2]) as f32 / 2.0, (rect_px[1] + rect_px[3]) as f32 / 2.0);
    let (mw, mh) = ((m.rect[2] - m.rect[0]).max(1) as f32, (m.rect[3] - m.rect[1]).max(1) as f32);
    let i = (((cx - m.rect[0] as f32) / mw * GW as f32) as i64).clamp(0, GW as i64 - 1) as usize;
    let j = (((cy - m.rect[1] as f32) / mh * GH as f32) as i64).clamp(0, GH as i64 - 1) as usize;
    m.grid.get(j * GW + i).copied()
}

// ---------------------------------------------------------------------------------------------

fn worker() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut last_sig = String::new();
    let mut cache = ThumbCache::default();
    loop {
        if active() {
            check(&mut last_sig, &mut cache);
        }
        let (m, c) = &POKE;
        let g = m.lock().unwrap_or_else(|e| e.into_inner());
        let (mut g, _) = c.wait_timeout_while(g, Duration::from_secs(30), |p| !*p).unwrap_or_else(|e| e.into_inner());
        let poked = std::mem::replace(&mut *g, false);
        drop(g);
        if poked {
            // Windows announces a new wallpaper before the files are final: look again a few times
            // over the next seconds (only after an announcement; a look costs little unless
            // something changed).
            for wait in [0u64, 1, 2, 3] {
                std::thread::sleep(Duration::from_secs(wait));
                if active() {
                    check(&mut last_sig, &mut cache);
                }
            }
        }
    }
}

struct Source {
    rect: [i32; 4],
    path: String,
}

struct Scan {
    pos: i32,
    mons: Vec<Source>,
    bg: Option<f32>,
    sig: String,
}

fn stat_sig(p: &std::path::Path) -> String {
    match std::fs::metadata(p) {
        Ok(m) => {
            let t = m.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            format!("{}:{}:{}", p.display(), m.len(), t)
        }
        Err(_) => format!("{}:-", p.display()),
    }
}

/// Windows rewrites `TranscodedWallpaper` in the Themes folder whenever the wallpaper changes
/// (in Settings, or the next slideshow picture, which doesn't always announce itself): wait for
/// that inside Windows (a change notification, no CPU while waiting) and look at once. Gives up
/// quietly if the folder can't be watched (the 30 s look still catches changes).
fn watch_wallpaper_file() {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::Storage::FileSystem::{FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE};
        use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
        let Some(dir) = themes_dir() else { return };
        let Ok(h) = FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME) else {
            crate::storage::log_line("backdrop: can't watch the Themes folder");
            return;
        };
        loop {
            if WaitForSingleObject(h, INFINITE) != WAIT_OBJECT_0 {
                break;
            }
            poke();
            if FindNextChangeNotification(h).is_err() {
                break;
            }
        }
        let _ = FindCloseChangeNotification(h);
    }
}

fn themes_dir() -> Option<std::path::PathBuf> {
    let a = std::env::var_os("APPDATA")?;
    Some(std::path::PathBuf::from(a).join("Microsoft").join("Windows").join("Themes"))
}

fn newest_cached() -> Option<std::path::PathBuf> {
    let dir = themes_dir()?.join("CachedFiles");
    let mut best: Option<(SystemTime, std::path::PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if !md.is_file() {
            continue;
        }
        let t = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if best.as_ref().map(|b| t > b.0).unwrap_or(true) {
            best = Some((t, e.path()));
        }
    }
    best.map(|b| b.1)
}

/// The plain background colour (Control Panel\Colors\Background, "R G B") as a brightness.
fn background_colour() -> Option<f32> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let key = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey("Control Panel\\Colors").ok()?;
        let s: String = key.get_value("Background").ok()?;
        let v: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse::<f32>().ok()).collect();
        if v.len() >= 3 {
            return Some(lum(v[0], v[1], v[2]) / 255.0);
        }
    }
    None
}

fn lum(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[cfg(windows)]
fn virtual_screen() -> [i32; 4] {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1));
        [x, y, x + w, y + h]
    }
}

#[cfg(not(windows))]
fn virtual_screen() -> [i32; 4] {
    [0, 0, 1920, 1080]
}

/// Asks Windows for the monitors and their wallpapers. (`pos`, monitors); empty list on failure.
#[cfg(windows)]
fn ask_windows() -> (i32, Vec<Source>) {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
    use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
    // One long-lived object per helper thread (COM is initialised on it, see the thread start).
    // It is dropped and recreated when a call fails, in case Explorer restarted and it died.
    thread_local! {
        static WALLPAPER: std::cell::RefCell<Option<IDesktopWallpaper>> = const { std::cell::RefCell::new(None) };
    }
    let mut out = Vec::new();
    let mut pos = 4;
    let Some(dw) = WALLPAPER.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = unsafe { CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) }.ok();
        }
        c.clone()
    }) else {
        return (pos, out);
    };
    let mut dead = false;
    unsafe {
        match dw.GetPosition() {
            Ok(p) => pos = p.0,
            Err(_) => dead = true,
        }
        let n = match dw.GetMonitorDevicePathCount() {
            Ok(n) => n,
            Err(_) => {
                dead = true;
                0
            }
        };
        for i in 0..n {
            let Ok(id) = dw.GetMonitorDevicePathAt(i) else { continue };
            let idc = PCWSTR(id.0 as *const u16);
            let rect = dw.GetMonitorRECT(idc);
            let path = match dw.GetWallpaper(idc) {
                Ok(w) => {
                    let s = w.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(w.0 as *const _));
                    s
                }
                Err(_) => String::new(),
            };
            CoTaskMemFree(Some(id.0 as *const _));
            if let Ok(r) = rect {
                if r.right > r.left && r.bottom > r.top {
                    out.push(Source { rect: [r.left, r.top, r.right, r.bottom], path });
                }
            }
        }
    }
    if dead || out.is_empty() {
        drop(dw);
        WALLPAPER.with(|c| *c.borrow_mut() = None);
    }
    (pos, out)
}

#[cfg(not(windows))]
fn ask_windows() -> (i32, Vec<Source>) {
    (4, Vec::new())
}

fn scan() -> Scan {
    let (pos, mut mons) = ask_windows();
    if mons.is_empty() {
        mons.push(Source { rect: virtual_screen(), path: String::new() });
    }
    let bg = background_colour();
    let mut sig = format!("pos{pos};bg{bg:?};");
    for m in &mons {
        sig.push_str(&format!("{:?}|{}|{};", m.rect, m.path, if m.path.is_empty() { String::new() } else { stat_sig(std::path::Path::new(&m.path)) }));
    }
    if let Some(d) = themes_dir() {
        sig.push_str(&stat_sig(&d.join("TranscodedWallpaper")));
    }
    if let Some(c) = newest_cached() {
        sig.push_str(&stat_sig(&c));
    }
    Scan { pos, mons, bg, sig }
}

struct Thumb {
    w: usize,
    h: usize,
    iw: f32,
    ih: f32,
    lum: Vec<f32>,
    /// The thumbnail's colours (3 bytes a pixel), for the blurred wallpaper.
    rgb: Vec<u8>,
    /// Main colour: the average weighted towards colourful pixels, so it isn't a dull grey-brown.
    main: [u8; 3],
}

fn load_thumb(path: &std::path::Path) -> Option<Thumb> {
    let bytes = std::fs::read(path).ok()?;
    let img = crate::imaging::decode_bytes_limited(&bytes).ok()?;
    drop(bytes);
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    // Keep only the small thumbnail: the full picture is dropped at once.
    let t = img.thumbnail(320, 320).to_rgb8();
    drop(img);
    let (w, h) = (t.width() as usize, t.height() as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let (mut sr, mut sg, mut sb, mut sw) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for p in t.pixels() {
        let (r, g, b) = (p.0[0] as f64, p.0[1] as f64, p.0[2] as f64);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        // Colourfulness (chroma, 0..1): near-black pixels have almost none, so dark areas don't
        // turn the result black; vivid ones count much more than greys.
        let chroma = (mx - mn) / 255.0;
        let w = 0.02 + chroma * chroma * 4.0;
        sr += r * w;
        sg += g * w;
        sb += b * w;
        sw += w;
    }
    let main = if sw > 0.0 { [(sr / sw) as u8, (sg / sw) as u8, (sb / sw) as u8] } else { [128, 128, 128] };
    let lum_v = t.pixels().map(|p| lum(p.0[0] as f32, p.0[1] as f32, p.0[2] as f32) / 255.0).collect();
    Some(Thumb { w, h, iw, ih, lum: lum_v, rgb: t.as_raw().clone(), main })
}

/// Thumbnails already made, by (file, modified time, size), so the same wallpaper on two monitors
/// (or seen again after a change of layout) is decoded once. At most 4 are kept.
#[derive(Default)]
struct ThumbCache {
    items: Vec<((std::path::PathBuf, Option<SystemTime>, u64), Option<std::sync::Arc<Thumb>>)>,
}

impl ThumbCache {
    fn get(&mut self, path: &std::path::Path) -> Option<std::sync::Arc<Thumb>> {
        let md = std::fs::metadata(path).ok();
        let key = (path.to_path_buf(), md.as_ref().and_then(|m| m.modified().ok()), md.as_ref().map(|m| m.len()).unwrap_or(0));
        if let Some((_, v)) = self.items.iter().find(|(k, _)| *k == key) {
            return v.clone();
        }
        let v = load_thumb(path).map(std::sync::Arc::new);
        if self.items.len() >= 4 {
            self.items.remove(0);
        }
        self.items.push((key, v.clone()));
        v
    }
}

/// Brightness grid of `th` laid over `target` (screen pixels) as `pos` says, seen through `mon`.
fn make_grid(th: &Thumb, mon: [i32; 4], target: [i32; 4], pos: i32, bg: f32) -> Vec<f32> {
    let (mw, mh) = ((mon[2] - mon[0]).max(1) as f32, (mon[3] - mon[1]).max(1) as f32);
    let (tw, th_px) = ((target[2] - target[0]).max(1) as f32, (target[3] - target[1]).max(1) as f32);
    // Scale and offset of the image in target pixels.
    let (scale, ox, oy, tile) = match pos {
        0 => (1.0, (tw - th.iw) / 2.0, (th_px - th.ih) / 2.0, false), // center
        1 => (1.0, 0.0, 0.0, true),                                    // tile
        2 => (0.0, 0.0, 0.0, false),                                   // stretch (handled below)
        3 => {
            let s = (tw / th.iw).min(th_px / th.ih);
            (s, (tw - th.iw * s) / 2.0, (th_px - th.ih * s) / 2.0, false)
        }
        _ => {
            let s = (tw / th.iw).max(th_px / th.ih); // fill / span
            (s, (tw - th.iw * s) / 2.0, (th_px - th.ih * s) / 2.0, false)
        }
    };
    let (kx, ky) = (th.w as f32 / th.iw, th.h as f32 / th.ih); // image px -> thumb px
    let mut grid = vec![bg; GW * GH];
    for j in 0..GH {
        for i in 0..GW {
            // The cell's two corners in target pixels.
            let x0 = mon[0] as f32 + i as f32 * mw / GW as f32 - target[0] as f32;
            let x1 = mon[0] as f32 + (i + 1) as f32 * mw / GW as f32 - target[0] as f32;
            let y0 = mon[1] as f32 + j as f32 * mh / GH as f32 - target[1] as f32;
            let y1 = mon[1] as f32 + (j + 1) as f32 * mh / GH as f32 - target[1] as f32;
            // To image pixels.
            let (mut u0, mut u1, mut v0, mut v1) = if scale == 0.0 && !tile {
                (x0 / tw * th.iw, x1 / tw * th.iw, y0 / th_px * th.ih, y1 / th_px * th.ih)
            } else if tile {
                let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let (u, v) = (cx.rem_euclid(th.iw), cy.rem_euclid(th.ih));
                (u, u, v, v)
            } else {
                ((x0 - ox) / scale, (x1 - ox) / scale, (y0 - oy) / scale, (y1 - oy) / scale)
            };
            if u1 <= 0.0 || v1 <= 0.0 || u0 >= th.iw || v0 >= th.ih {
                continue; // outside the picture: background colour
            }
            u0 = u0.max(0.0);
            v0 = v0.max(0.0);
            u1 = u1.min(th.iw);
            v1 = v1.min(th.ih);
            let px0 = ((u0 * kx) as usize).min(th.w - 1);
            let py0 = ((v0 * ky) as usize).min(th.h - 1);
            let px1 = (((u1 * kx).ceil() as usize).max(px0 + 1)).min(th.w);
            let py1 = (((v1 * ky).ceil() as usize).max(py0 + 1)).min(th.h);
            let (mut s, mut n) = (0.0_f32, 0u32);
            for y in py0..py1 {
                for x in px0..px1 {
                    s += th.lum[y * th.w + x];
                    n += 1;
                }
            }
            if n > 0 {
                grid[j * GW + i] = s / n as f32;
            }
        }
    }
    grid
}

fn check(last_sig: &mut String, cache: &mut ThumbCache) {
    if crate::leak_test("backdrop") {
        last_sig.clear();
        *cache = ThumbCache::default();
    }
    if FORCE.swap(false, Ordering::Relaxed) {
        last_sig.clear();
    }
    let sc = scan();
    if sc.sig == *last_sig {
        return;
    }
    *last_sig = sc.sig.clone();
    let vs = virtual_screen();
    let bg = sc.bg.unwrap_or(0.0);
    // Fallback picture (shared): the transcoded wallpaper, else the newest cached one.
    let mut fallback: Option<Option<std::sync::Arc<Thumb>>> = None;
    let mut out = Vec::new();
    let mut blurs = Vec::new();
    let want_blur = WANT_BLUR.load(Ordering::Relaxed);
    let want_prev = WANT_PREVIEW.load(Ordering::Relaxed);
    let mut prev: Option<WallPreview> = None;
    // The look cards use the main monitor's wallpaper (the one holding the point 0,0).
    let primary = sc.mons.iter().position(|m| m.rect[0] <= 0 && m.rect[2] > 0 && m.rect[1] <= 0 && m.rect[3] > 0).unwrap_or(0);
    for (mi, m) in sc.mons.iter().enumerate() {
        let own = if m.path.is_empty() { None } else { cache.get(std::path::Path::new(&m.path)) };
        // No picture path, or a format we cannot read: the transcoded wallpaper / cached file.
        let thumb: Option<&Thumb> = match &own {
            Some(t) => Some(&**t),
            None => {
                if fallback.is_none() {
                    fallback = Some(themes_dir().and_then(|d| cache.get(&d.join("TranscodedWallpaper"))).or_else(|| newest_cached().and_then(|p| cache.get(&p))));
                }
                fallback.as_ref().and_then(|f| f.as_deref())
            }
        };
        let grid = match thumb {
            Some(t) => {
                let target = if sc.pos == 5 { vs } else { m.rect };
                make_grid(t, m.rect, target, sc.pos, bg)
            }
            None => match sc.bg {
                Some(b) if m.path.is_empty() => vec![b; GW * GH],
                _ => Vec::new(),
            },
        };
        if std::env::var_os("DESKTOPSHEPHERD_DEBUG_INK").is_some() {
            let avg = if grid.is_empty() { -1.0 } else { grid.iter().sum::<f32>() / grid.len() as f32 };
            crate::storage::log_line(&format!("backdrop: monitor {:?} wallpaper {:?} own {} avg {avg:.2}", m.rect, m.path, own.is_some()));
        }
        if want_blur {
            let target = if sc.pos == 5 { vs } else { m.rect };
            blurs.push(make_blur(thumb, m.rect, target, sc.pos, sc.bg.unwrap_or(0.0)));
        }
        if want_prev && mi == primary {
            let target = if sc.pos == 5 { vs } else { m.rect };
            let (w, h, sharp) = make_sharp(thumb, m.rect, target, sc.pos, sc.bg.unwrap_or(0.0));
            let mut blurred = sharp.clone();
            crate::boxpic::blur_rgba(&mut blurred, w, h, 6);
            prev = Some(WallPreview { w, h, sharp, blurred });
        }
        out.push(Mon { rect: m.rect, grid, main: thumb.map(|t| t.main) });
    }
    if want_prev {
        if let Ok(mut p) = PREVIEW.lock() {
            *p = prev;
        }
    }
    if let Ok(mut st) = STATE.lock() {
        *st = out;
    }
    if want_blur {
        crate::storage::log_line(&format!("backdrop: blurred wallpaper made for {} monitor(s), pos {}", blurs.len(), sc.pos));
        if let Ok(mut b) = BLUR.lock() {
            *b = blurs;
        }
    }
    GEN.fetch_add(1, Ordering::Relaxed);
    #[cfg(windows)]
    crate::runloop::wake_after(Duration::ZERO);
}

/// The main colour of the wallpaper on the monitor that holds most of a rectangle (physical
/// screen pixels `[left, top, right, bottom]`); None when unknown (a solid colour background, or
/// not read yet).
pub fn main_color(rect_px: [i32; 4]) -> Option<[u8; 3]> {
    let st = STATE.lock().ok()?;
    st.iter()
        .map(|m| {
            let ox = (rect_px[2].min(m.rect[2]) - rect_px[0].max(m.rect[0])).max(0) as i64;
            let oy = (rect_px[3].min(m.rect[3]) - rect_px[1].max(m.rect[1])).max(0) as i64;
            (ox * oy, m.main)
        })
        .max_by_key(|(area, _)| *area)
        .and_then(|(area, c)| if area > 0 { c } else { None })
}

// ---- Blurred wallpaper (Acrylic look) ------------------------------------------------------------
//
// Windows' own backdrop blur is weak and fixed, and over a plain wallpaper hardly shows. Boxes
// that ask for it get the wallpaper blurred by the program: the helper thread makes one small
// blurred picture per monitor (about 256 px wide, so about 150 KB) from the wallpaper it already
// reads for the brightness, only while some box uses it and only again when the wallpaper changes.
// The boxes draw the part that lies behind them (smoothed up by the GPU) under their tint.

/// A monitor's blurred wallpaper.
#[derive(Clone)]
pub struct BlurImg {
    pub rect: [i32; 4],
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

const BLUR_W: usize = 256;

/// Where image pixel (u, v) of `th` lies for target pixel (x, y), as `pos` places the wallpaper
/// (0 centre, 1 tile, 2 stretch, 3 fit, else fill / span); None outside the picture.
fn image_at(th: &Thumb, pos: i32, tw: f32, tph: f32, x: f32, y: f32) -> Option<(f32, f32)> {
    let (u, v) = match pos {
        0 => (x - (tw - th.iw) / 2.0, y - (tph - th.ih) / 2.0),
        1 => (x.rem_euclid(th.iw), y.rem_euclid(th.ih)),
        2 => (x / tw * th.iw, y / tph * th.ih),
        3 => {
            let s = (tw / th.iw).min(tph / th.ih);
            ((x - (tw - th.iw * s) / 2.0) / s, (y - (tph - th.ih * s) / 2.0) / s)
        }
        _ => {
            let s = (tw / th.iw).max(tph / th.ih);
            ((x - (tw - th.iw * s) / 2.0) / s, (y - (tph - th.ih * s) / 2.0) / s)
        }
    };
    (u >= 0.0 && v >= 0.0 && u < th.iw && v < th.ih).then_some((u, v))
}

/// The wallpaper (`thumb`, laid over `target` as `pos` says) seen through monitor `mon`, shrunk to
/// about 256 px wide and blurred. A missing picture gives the plain background grey.
fn make_sharp(thumb: Option<&Thumb>, mon: [i32; 4], target: [i32; 4], pos: i32, bg: f32) -> (usize, usize, Vec<u8>) {
    let (mw, mh) = ((mon[2] - mon[0]).max(1) as f32, (mon[3] - mon[1]).max(1) as f32);
    let (tw, tph) = ((target[2] - target[0]).max(1) as f32, (target[3] - target[1]).max(1) as f32);
    let w = BLUR_W;
    let h = ((BLUR_W as f32 * mh / mw).round() as usize).clamp(16, 512);
    let grey = (bg.clamp(0.0, 1.0) * 255.0) as u8;
    let mut rgba = vec![255u8; w * h * 4];
    for j in 0..h {
        for i in 0..w {
            let x = mon[0] as f32 + (i as f32 + 0.5) * mw / w as f32 - target[0] as f32;
            let y = mon[1] as f32 + (j as f32 + 0.5) * mh / h as f32 - target[1] as f32;
            let c = match thumb.and_then(|t| image_at(t, pos, tw, tph, x, y).map(|(u, v)| (t, u, v))) {
                Some((t, u, v)) => {
                    let px = ((u * t.w as f32 / t.iw) as usize).min(t.w - 1);
                    let py = ((v * t.h as f32 / t.ih) as usize).min(t.h - 1);
                    let k = (py * t.w + px) * 3;
                    [t.rgb[k], t.rgb[k + 1], t.rgb[k + 2]]
                }
                None => [grey; 3],
            };
            let o = (j * w + i) * 4;
            rgba[o..o + 3].copy_from_slice(&c);
        }
    }
    (w, h, rgba)
}

fn make_blur(thumb: Option<&Thumb>, mon: [i32; 4], target: [i32; 4], pos: i32, bg: f32) -> BlurImg {
    let (w, h, mut rgba) = make_sharp(thumb, mon, target, pos, bg);
    // Radius 6 at this size, three passes: about 100 screen pixels of softness on a 2560 px monitor.
    crate::boxpic::blur_rgba(&mut rgba, w, h, 6);
    BlurImg { rect: mon, w, h, rgba }
}

/// Some box wants (or no longer wants) the blurred wallpaper. Turning it on starts the helper if
/// needed and makes it look at the wallpaper now; turning it off frees the pictures.
pub fn set_blur_wanted(on: bool) {
    if WANT_BLUR.swap(on, Ordering::Relaxed) == on {
        return;
    }
    if on {
        ensure_started();
        FORCE.store(true, Ordering::Relaxed);
        poke();
    } else if let Ok(mut b) = BLUR.lock() {
        *b = Vec::new();
    }
}

/// The blurred pictures of the monitors (empty until the helper has made them).
pub fn blur_images() -> Vec<BlurImg> {
    BLUR.lock().map(|b| b.clone()).unwrap_or_default()
}

/// The blurred wallpaper as textures, one per monitor; held by the UI only while a box wants it.
#[derive(Default)]
pub struct WallBlur {
    gen: u64,
    items: Vec<([i32; 4], egui::TextureHandle)>,
}

/// Keeps `wb` up to date: with `wanted` it takes the helper's pictures as textures when they are
/// new; without it frees them. Returns true when the textures changed (the boxes must be drawn
/// again). A map-free, allocation-free check when nothing changed.
pub fn sync_wall_blur(ctx: &egui::Context, wb: &mut WallBlur, wanted: bool) -> bool {
    set_blur_wanted(wanted);
    if !wanted {
        let had = !wb.items.is_empty();
        wb.items.clear();
        wb.gen = 0;
        return had;
    }
    let g = generation();
    if !wb.items.is_empty() && wb.gen == g {
        return false;
    }
    let imgs = blur_images();
    if imgs.is_empty() {
        return false; // not made yet: the helper wakes the UI when it is
    }
    wb.items = imgs
        .into_iter()
        .enumerate()
        .map(|(i, b)| {
            let img = egui::ColorImage::from_rgba_unmultiplied([b.w, b.h], &b.rgba);
            (b.rect, ctx.load_texture(format!("wallblur:{i}"), img, egui::TextureOptions::LINEAR))
        })
        .collect();
    wb.gen = g;
    crate::storage::log_line(&format!("backdrop: {} blurred wallpaper texture(s) ready", wb.items.len()));
    true
}

/// Logs when drawing the blurred wallpaper starts or stops working (once per change, not per frame).
fn note_paint(state: u8) {
    static LAST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(9);
    if LAST.swap(state, Ordering::Relaxed) != state {
        crate::storage::log_line(if state == 1 { "backdrop: drawing the blurred wallpaper" } else { "backdrop: no blurred wallpaper to draw yet" });
    }
}

/// Draws the blurred wallpaper that lies behind a box, inside its rounded corners. `rect` is the box
/// in its own window, `screen_px` where it is on the screen in physical pixels
/// `[left, top, right, bottom]`. False when there is no picture for that place.
pub fn paint_wall_blur(painter: &egui::Painter, fence: &crate::model::Fence, rect: egui::Rect, screen_px: [f32; 4], wb: &WallBlur, scale: f32) -> bool {
    let (sw, sh) = ((screen_px[2] - screen_px[0]).max(1.0), (screen_px[3] - screen_px[1]).max(1.0));
    // The monitor that holds most of the box.
    let best = wb.items.iter().max_by(|a, b| {
        let ov = |r: &[i32; 4]| (screen_px[2].min(r[2] as f32) - screen_px[0].max(r[0] as f32)).max(0.0) * (screen_px[3].min(r[3] as f32) - screen_px[1].max(r[1] as f32)).max(0.0);
        ov(&a.0).total_cmp(&ov(&b.0))
    });
    let Some((mr, tex)) = best else {
        note_paint(0);
        return false;
    };
    note_paint(1);
    let (mw, mh) = ((mr[2] - mr[0]).max(1) as f32, (mr[3] - mr[1]).max(1) as f32);
    let uv_of = |p: egui::Pos2| {
        let x = screen_px[0] + (p.x - rect.min.x) / rect.width().max(1.0) * sw;
        let y = screen_px[1] + (p.y - rect.min.y) / rect.height().max(1.0) * sh;
        egui::Pos2::new(((x - mr[0] as f32) / mw).clamp(0.0, 1.0), ((y - mr[1] as f32) / mh).clamp(0.0, 1.0))
    };
    let pts = crate::fence_view::rounded_points(rect, crate::fence_view::scaled_radii(fence, scale), 8);
    let mut mesh = egui::Mesh::with_texture(tex.id());
    let c = rect.center();
    mesh.vertices.push(egui::epaint::Vertex { pos: c, uv: uv_of(c), color: egui::Color32::WHITE });
    for p in &pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: uv_of(*p), color: egui::Color32::WHITE });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(egui::Shape::mesh(mesh));
    true
}
