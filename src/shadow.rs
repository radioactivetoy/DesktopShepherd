//! Optional drop shadow for a box: a separate click-through layered window directly below the
//! box (class `DesktopShepherdShadow`). It only exists while `Fence.shadow` is on; with the
//! option off there is no window and no bitmap. The picture is drawn once (when the box size,
//! corner radius or display scale changes) and handed to Windows with `UpdateLayeredWindow`,
//! then the program's own copy is freed. Moving a box only moves the window.
//! The area under the box itself is fully transparent, so the glass is never darkened.

/// Which way the shadow falls (`Fence.shadow_dir`): 0 below, 1 all round (a glow), 2 below right,
/// 3 below left, 4 above right, 5 above left. Returned as a step of length 1 (or 0).
pub fn direction(dir: u8) -> (f32, f32) {
    const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match dir {
        1 => (0.0, 0.0),
        2 => (D, D),
        3 => (-D, D),
        4 => (D, -D),
        5 => (-D, -D),
        _ => (0.0, 1.0),
    }
}

/// One pixel of the layered window (0xAARRGGBB): the colour already multiplied by the alpha, as
/// Windows expects, or a light colour would light up everything behind it.
fn premultiplied([r, g, b]: [u8; 3], a: f32) -> u32 {
    let a = a.clamp(0.0, 1.0);
    let m = |c: u8| (c as f32 * a + 0.5) as u32;
    ((a * 255.0 + 0.5) as u32) << 24 | m(r) << 16 | m(g) << 8 | m(b)
}

#[cfg(windows)]
mod imp {
    use std::sync::Mutex;
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, RegisterClassExW, SetWindowPos, UpdateLayeredWindow,
        SWP_ASYNCWINDOWPOS, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, ULW_ALPHA, WNDCLASSEXW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
    };

    struct Entry {
        hwnd: isize,
        margin: i32,
        /// (box width, box height, corner radii bits, scale bits, ...) of the picture on screen.
        drawn: Option<Key>,
        /// Box position the window was last placed for.
        at: (i32, i32),
        /// Shown or hidden as last told to Windows.
        shown: bool,
        /// The box is not shown (another page, all boxes hidden).
        app_hidden: bool,
        /// The box is faded out: no shadow either.
        faded: bool,
        /// The box size is still changing: shadow hidden until it has been stable for a moment.
        waiting: bool,
        /// (size key, when it was first seen) of the size being waited for.
        seen: Option<(Key, std::time::Instant)>,
        /// Size key whose picture could not be drawn (not retried until the size changes).
        failed: Option<Key>,
        /// Strength the picture is shown with (SourceConstantAlpha): 255 normally; with the box's
        /// hover lift on, a bit less at rest and 255 while the mouse is over the box.
        alpha: u8,
    }

    /// (box width, box height, the four corner radii bits, scale bits, size percent, strength percent,
    /// colour, direction).
    type Key = (i32, i32, [u32; 4], u32, u32, u32, [u8; 3], u8);

    static SHADOWS: Mutex<Vec<(isize, Entry)>> = Mutex::new(Vec::new());
    /// Boxes that are faded out. Kept apart from SHADOWS: the fade can be set before the shadow exists.
    static FADED: Mutex<Vec<isize>> = Mutex::new(Vec::new());
    /// How long the box size must stay the same before the picture is redrawn.
    const SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

    fn is_faded(b: isize) -> bool {
        FADED.lock().map(|f| f.contains(&b)).unwrap_or(false)
    }
    static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static CLASS: std::sync::Once = std::sync::Once::new();

    fn log_once(msg: &str) {
        if !LOGGED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            crate::storage::log_line(&format!("shadow: {msg}"));
        }
    }

    unsafe extern "system" fn wndproc(h: HWND, m: u32, wp: windows::Win32::Foundation::WPARAM, lp: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        DefWindowProcW(h, m, wp, lp)
    }

    /// Room around the box for the whole soft edge: the wide layer is moved up to 10 and blurred
    /// 3 times with radius 20, so it reaches about 10 + 3 × 20 = 70 (in points × size), and isn't cut off.
    fn margin_for(scale: f32) -> i32 {
        (70.0 * scale).round().max(1.0) as i32
    }

    fn create_window() -> Option<isize> {
        unsafe {
            let inst = GetModuleHandleW(None).ok()?;
            CLASS.call_once(|| {
                let c = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(wndproc),
                    hInstance: inst.into(),
                    lpszClassName: w!("DesktopShepherdShadow"),
                    ..Default::default()
                };
                RegisterClassExW(&c);
            });
            let hw = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("DesktopShepherdShadow"),
                w!("DesktopShepherd shadow"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                inst,
                None,
            )
            .ok()?;
            Some(hw.0 as isize)
        }
    }

    /// Soft box blur (3 passes, both directions) of a width x height alpha picture.
    fn blur(buf: &mut Vec<f32>, w: usize, h: usize, radius: usize) {
        if radius == 0 || w == 0 || h == 0 {
            return;
        }
        let mut tmp = vec![0.0f32; buf.len()];
        let norm = 1.0 / (2 * radius + 1) as f32;
        for _ in 0..3 {
            // horizontal: buf -> tmp
            for y in 0..h {
                let row = &buf[y * w..(y + 1) * w];
                let out = &mut tmp[y * w..(y + 1) * w];
                let mut sum: f32 = row.iter().take(radius.min(w - 1) + 1).sum();
                for x in 0..w {
                    out[x] = sum * norm;
                    let add = x + radius + 1;
                    if add < w {
                        sum += row[add];
                    }
                    if x >= radius {
                        sum -= row[x - radius];
                    }
                }
            }
            // vertical: tmp -> buf
            // (every cell of buf is overwritten below, so no clearing is needed)
            let mut col_sum = vec![0.0f32; w];
            for y in 0..radius.min(h - 1) + 1 {
                for x in 0..w {
                    col_sum[x] += tmp[y * w + x];
                }
            }
            for y in 0..h {
                for x in 0..w {
                    buf[y * w + x] = col_sum[x] * norm;
                }
                let add = y + radius + 1;
                if add < h {
                    for x in 0..w {
                        col_sum[x] += tmp[add * w + x];
                    }
                }
                if y >= radius {
                    for x in 0..w {
                        col_sum[x] -= tmp[(y - radius) * w + x];
                    }
                }
            }
        }
    }

    /// Coverage (0..1) of a rounded rectangle at a pixel centre.
    fn rr_cover(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, radii: [f32; 4]) -> f32 {
        (0.5 - rr_dist(px, py, cx, cy, hx, hy, radii)).clamp(0.0, 1.0)
    }

    /// Signed distance from (px, py) to a rounded rectangle's outline (negative inside).
    fn rr_dist(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, radii: [f32; 4]) -> f32 {
        // Each corner has its own radius (top left, top right, bottom right, bottom left).
        let r = match (px >= cx, py >= cy) {
            (false, false) => radii[0],
            (true, false) => radii[1],
            (true, true) => radii[2],
            (false, true) => radii[3],
        };
        let qx = (px - cx).abs() - (hx - r);
        let qy = (py - cy).abs() - (hy - r);
        // hypot only matters in the corner zone; elsewhere the distance is a simple difference.
        let outside = if qx > 0.0 && qy > 0.0 { qx.hypot(qy) } else { qx.max(0.0).max(qy.max(0.0)) };
        outside + qx.max(qy).min(0.0) - r
    }

    /// One shadow layer: the box shape moved by `(dx, dy)`, blurred, scaled to `peak`.
    #[allow(clippy::too_many_arguments)]
    /// `w` x `h` is the (possibly reduced) picture size; `cx`, `cy`, `hx`, `hy`, `r`, `dx`, `dy` are
    /// already in the same (reduced) units.
    fn layer(w: usize, h: usize, cx: f32, cy: f32, hx: f32, hy: f32, r: [f32; 4], (dx, dy): (f32, f32), blur_r: usize, peak: f32) -> Vec<f32> {
        let mut a = vec![0.0f32; w * h];
        let (cx, cy) = (cx + dx, cy + dy);
        for y in 0..h {
            for x in 0..w {
                a[y * w + x] = rr_cover(x as f32 + 0.5, y as f32 + 0.5, cx, cy, hx, hy, r);
            }
        }
        blur(&mut a, w, h, blur_r);
        for v in a.iter_mut() {
            *v *= peak;
        }
        a
    }

    /// Bilinear sample of a reduced picture (`lw` x `lh`, factor `f`) at full-size pixel (x, y).
    fn sample(a: &[f32], lw: usize, lh: usize, f: f32, x: usize, y: usize) -> f32 {
        let u = ((x as f32 + 0.5) / f - 0.5).clamp(0.0, (lw - 1) as f32);
        let v = ((y as f32 + 0.5) / f - 0.5).clamp(0.0, (lh - 1) as f32);
        let (x0, y0) = (u as usize, v as usize);
        let (x1, y1) = ((x0 + 1).min(lw - 1), (y0 + 1).min(lh - 1));
        let (fx, fy) = (u - x0 as f32, v - y0 as f32);
        let top = a[y0 * lw + x0] * (1.0 - fx) + a[y0 * lw + x1] * fx;
        let bot = a[y1 * lw + x0] * (1.0 - fx) + a[y1 * lw + x1] * fx;
        top * (1.0 - fy) + bot * fy
    }

    /// Draws the shadow picture and gives it to the layered window. The bitmap and DCs are freed
    /// right away (Windows keeps its own copy).
    #[allow(clippy::too_many_arguments)]
    fn render(hwnd: isize, bw: i32, bh: i32, m: i32, corner_px: [f32; 4], scale: f32, strength: f32, rgb: [u8; 3], dir: u8, at: (i32, i32), alpha: u8) -> bool {
        let (w, h) = (bw + 2 * m, bh + 2 * m);
        if w <= 0 || h <= 0 {
            return false;
        }
        let half = bw.min(bh) as f32 / 2.0;
        let r = corner_px.map(|v| v.min(half).max(0.0));
        // Contact shadow (tight, strong) + ambient shadow (wide, soft).
        // Big boxes are blurred at a reduced size (at most ~1.5 million pixels) and scaled up
        // again; boxes up to ~1200x900 use factor 1, i.e. the exact full-size picture.
        const MAX_WORK_PIXELS: f64 = 1_500_000.0;
        let total = w as f64 * h as f64;
        let fi = if total > MAX_WORK_PIXELS { (total / MAX_WORK_PIXELS).sqrt().ceil() as usize } else { 1 };
        let f = fi as f32;
        let (lw, lh) = ((w as usize).div_ceil(fi), (h as usize).div_ceil(fi));
        let (lcx, lcy) = ((m as f32 + bw as f32 / 2.0) / f, (m as f32 + bh as f32 / 2.0) / f);
        let (lhx, lhy, lr) = (bw as f32 / 2.0 / f, bh as f32 / 2.0 / f, r.map(|v| v / f));
        let br = |v: f32| -> usize { if fi == 1 { (v * scale).round().max(1.0) as usize } else { (v * scale / f).round().max(1.0) as usize } };
        let (ux, uy) = super::direction(dir);
        let by = |d: f32| (ux * d * scale / f, uy * d * scale / f);
        let mut ab = layer(lw, lh, lcx, lcy, lhx, lhy, lr, by(2.0), br(3.0), (0.40 * strength).min(1.0));
        {
            let a2 = layer(lw, lh, lcx, lcy, lhx, lhy, lr, by(10.0), br(20.0), (0.32 * strength).min(1.0));
            for (p, q) in ab.iter_mut().zip(a2.iter()) {
                *p = 1.0 - (1.0 - *p) * (1.0 - *q);
            }
        }
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(screen);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
            let mut ok = false;
            if let (Ok(bmp), false) = (bmp, bits.is_null()) {
                let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                let (cx, cy) = (m as f32 + bw as f32 / 2.0, m as f32 + bh as f32 / 2.0);
                // The cut-out under the box stops 1.5 px inside its edge: the shadow runs on under the
                // box's soft border, so no light line shows between the two.
                let inset = 1.5f32;
                let (ihx, ihy, ir) = ((bw as f32 / 2.0 - inset).max(0.0), (bh as f32 / 2.0 - inset).max(0.0), r.map(|v| (v - inset).max(0.0)));
                for y in 0..h as usize {
                    for x in 0..w as usize {
                        let i = y * w as usize + x;
                        // Fully transparent under the box itself.
                        let inside = rr_cover(x as f32 + 0.5, y as f32 + 0.5, cx, cy, ihx, ihy, ir);
                        if inside >= 1.0 {
                            px[i] = 0;
                            continue;
                        }
                        let a = if fi == 1 { ab[i] } else { sample(&ab, lw, lh, f, x, y) };
                        // The shadow is softened in the first few pixels next to the box, so on a light
                        // wallpaper it does not read as a black border: about 70 % of its strength at the
                        // edge, rising smoothly to full strength 14 points out (a steeper dip showed as a light
                        // halo between the box and the shadow).
                        let dist = rr_dist(x as f32 + 0.5, y as f32 + 0.5, cx, cy, ihx, ihy, ir).max(0.0);
                        let t = (dist / (14.0 * scale)).clamp(0.0, 1.0);
                        // (A coloured glow is meant to be seen right up to the edge.)
                        let soften = if rgb == [0; 3] { 0.70 + 0.30 * t * t * (3.0 - 2.0 * t) } else { 1.0 };
                        let a = (a * soften * (1.0 - inside)).clamp(0.0, 1.0);
                        px[i] = super::premultiplied(rgb, a);
                    }
                }
                let old = SelectObject(mem, bmp);
                let dst = POINT { x: at.0 - m, y: at.1 - m };
                let size = SIZE { cx: w, cy: h };
                let src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
                ok = UpdateLayeredWindow(HWND(hwnd as *mut _), screen, Some(&dst), Some(&size), mem, Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
                SelectObject(mem, old);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            ok
        }
    }

    /// Where a shadow goes in the stack: directly below the lowest visible box, not just below its own box. A shadow
    /// between two boxes lay over the box behind it (or under it, seen through its glass) depending on which box
    /// was in front, so the edge of a box next to another changed whenever the order of the boxes changed (a
    /// click in a box brings it forward). Below every box a shadow is always seen the same way.
    fn lowest_box(fallback: isize) -> HWND {
        use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetTopWindow, GetWindow, IsWindowVisible, GW_HWNDNEXT};
        unsafe {
            let mut low = HWND(fallback as *mut _);
            let mut w = GetTopWindow(None).unwrap_or_default();
            let mut guard = 0;
            while !w.0.is_null() && guard < 4096 {
                let mut class = [0u16; 32];
                let n = GetClassNameW(w, &mut class).max(0) as usize;
                if String::from_utf16_lossy(&class[..n]) == "DesktopShepherdBox" && IsWindowVisible(w).as_bool() {
                    low = w; // the last one found going down is the lowest
                }
                w = GetWindow(w, GW_HWNDNEXT).unwrap_or_default();
                guard += 1;
            }
            low
        }
    }

    /// Boxes were moved in the stack: the shadows are put below the lowest one once that has settled (`settle`).
    static RESTACK_DUE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// Puts every shown shadow directly below the lowest box, if boxes were moved since the last time. Boxes only move
    /// up (never below the shadows), so until this runs the shadows are still below all boxes. Called by the app on each pass.
    pub fn settle() {
        if !RESTACK_DUE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let Ok(all) = SHADOWS.lock() else { return };
        let shown: Vec<(isize, isize)> = all.iter().filter(|(_, e)| e.shown).map(|(b, e)| (*b, e.hwnd)).collect();
        drop(all);
        if shown.is_empty() {
            return;
        }
        let low = lowest_box(shown[0].0);
        for (_, sh) in shown {
            unsafe {
                let _ = SetWindowPos(HWND(sh as *mut _), low, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
        }
    }

    fn find(v: &mut Vec<(isize, Entry)>, b: isize) -> Option<&mut Entry> {
        v.iter_mut().find(|(k, _)| *k == b).map(|(_, e)| e)
    }

    fn apply_visibility(b: isize, e: &mut Entry) {
        let want = !e.app_hidden && !e.faded && !e.waiting;
        if want != e.shown {
            crate::desktop::probe(|| format!("shadow of box window {b:#x} {}", if want { "shown" } else { "hidden" }));
        }
        unsafe {
            let h = HWND(e.hwnd as *mut _);
            if want {
                // Directly below its box. The shadow is our own window: showing it and placing it is one
                // synchronous call (no second async step that could land in a different order).
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
                let below = lowest_box(b);
                RESTACK_DUE.store(true, std::sync::atomic::Ordering::SeqCst);
                if e.shown {
                    let _ = SetWindowPos(h, below, 0, 0, 0, 0, flags | SWP_ASYNCWINDOWPOS);
                } else {
                    let _ = SetWindowPos(h, below, 0, 0, 0, 0, flags | SWP_SHOWWINDOW);
                }
            } else if e.shown {
                let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW);
            }
        }
        e.shown = want;
    }

    /// Brings the shadow of `b` in line with the box: creates / redraws / moves / removes it.
    /// UI thread only. `radii_pts` are the box corners' radii in points (top left, top right, bottom right, bottom left).
    pub fn sync(b: isize, on: bool, radii_pts: [f32; 4], size_pct: u16, strength_pct: u16, rgb: [u8; 3], dir: u8) {
        if !on {
            let Ok(mut all) = SHADOWS.lock() else { return };
            if let Some(i) = all.iter().position(|(k, _)| *k == b) {
                let (_, e) = all.remove(i);
                unsafe {
                    let _ = DestroyWindow(HWND(e.hwnd as *mut _));
                }
            }
            return;
        }
        unsafe {
            let bh = HWND(b as *mut _);
            let mut wr = RECT::default();
            if GetWindowRect(bh, &mut wr).is_err() {
                return;
            }
            let scale = (GetDpiForWindow(bh).max(96) as f32) / 96.0;
            let (bw, bht) = (wr.right - wr.left, wr.bottom - wr.top);
            let size_pct = size_pct.clamp(10, 400) as u32;
            let strength_pct = strength_pct.clamp(1, 300) as u32;
            // Size scales the margin, blur radii and offsets (all derived from `eff`); at 100 it is `scale`.
            let eff = if size_pct == 100 { scale } else { scale * size_pct as f32 / 100.0 };
            let m = margin_for(eff);
            let corner_px = radii_pts.map(|v| v * scale);
            let key: Key = (bw, bht, corner_px.map(f32::to_bits), scale.to_bits(), size_pct, strength_pct, rgb, dir);
            // Step 1 (locked, quick): look the entry up, move it, or decide that a redraw is due.
            let hwnd = {
                let Ok(mut all) = SHADOWS.lock() else { return };
                if all.iter().all(|(k, _)| *k != b) {
                    let Some(hw) = create_window() else {
                        log_once("could not create the shadow window");
                        return;
                    };
                    all.push((
                        b,
                        Entry {
                            hwnd: hw,
                            margin: m,
                            drawn: None,
                            at: (i32::MIN, i32::MIN),
                            shown: false,
                            app_hidden: false,
                            faded: is_faded(b),
                            waiting: false,
                            seen: None,
                            failed: None,
                            alpha: 255,
                        },
                    ));
                }
                let Some(e) = find(&mut all, b) else { return };
                if e.drawn != Some(key) || e.margin != m {
                    if e.failed == Some(key) {
                        return; // already failed for this size: wait for another size
                    }
                    let now = std::time::Instant::now();
                    // The first picture is drawn at once; later ones wait until the size is stable.
                    let due = e.drawn.is_none()
                        || match e.seen {
                            Some((k, t)) if k == key => now.duration_since(t) >= SETTLE,
                            _ => {
                                e.seen = Some((key, now));
                                false
                            }
                        };
                    if !due {
                        // A new size would not fit the old picture: hide it. A new colour can wait with
                        // the old one still shown.
                        let resized = e.drawn.is_none_or(|d| (d.0, d.1) != (key.0, key.1));
                        if resized && !e.waiting {
                            e.waiting = true;
                            apply_visibility(b, e);
                        }
                        crate::runloop::wake_after(SETTLE + std::time::Duration::from_millis(10));
                        return;
                    }
                    (e.hwnd, e.alpha)
                } else {
                    if e.at != (wr.left, wr.top) {
                        let _ = SetWindowPos(HWND(e.hwnd as *mut _), None, wr.left - m, wr.top - m, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                        e.at = (wr.left, wr.top);
                    }
                    e.faded = is_faded(b);
                    let want = !e.app_hidden && !e.faded;
                    e.waiting = false;
                    if !e.shown && want || e.shown && !want {
                        apply_visibility(b, e);
                    }
                    return;
                }
            };
            // Step 2 (not locked): draw the picture and hand it to Windows.
            let (hwnd, alpha) = hwnd;
            crate::desktop::probe(|| format!("shadow of box window {b:#x} redrawn"));
            let ok = render(hwnd, bw, bht, m, corner_px, eff, strength_pct as f32 / 100.0, rgb, dir, (wr.left, wr.top), alpha);
            // Step 3 (locked): note the result.
            let Ok(mut all) = SHADOWS.lock() else { return };
            let Some(e) = find(&mut all, b) else { return };
            e.margin = m;
            e.seen = None;
            if ok {
                e.drawn = Some(key);
                e.failed = None;
                e.at = (wr.left, wr.top);
                e.waiting = false;
                e.faded = is_faded(b);
                let want = !e.app_hidden && !e.faded;
                if !e.shown && want {
                    apply_visibility(b, e);
                }
            } else {
                log_once("could not draw the shadow");
                e.failed = Some(key);
            }
        }
    }

    /// Hover lift: with `on`, the shadow rests a bit lighter and becomes full strength while `hot`
    /// (the mouse is over the box). Only the blend strength changes: Windows keeps the picture, so
    /// nothing is redrawn. Cheap no-op when nothing changed.
    pub fn set_lift(b: isize, on: bool, hot: bool) {
        let want: u8 = if on && !hot { 170 } else { 255 };
        let Ok(mut all) = SHADOWS.lock() else { return };
        let Some(e) = find(&mut all, b) else { return };
        if e.alpha == want {
            return;
        }
        e.alpha = want;
        if e.drawn.is_none() {
            return; // the first picture will use the new strength
        }
        unsafe {
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: want, AlphaFormat: AC_SRC_ALPHA as u8 };
            // No new picture, position or size: only the blend changes.
            let _ = UpdateLayeredWindow(HWND(e.hwnd as *mut _), None, None, None, None, None, COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    /// Called from the box-move helper thread: the box is now at (x, y); never blocks.
    pub fn follow(b: isize, x: i32, y: i32) {
        let Ok(mut all) = SHADOWS.lock() else { return };
        if let Some(e) = find(&mut all, b) {
            unsafe {
                let _ = SetWindowPos(
                    HWND(e.hwnd as *mut _),
                    None,
                    x - e.margin,
                    y - e.margin,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
                );
            }
            e.at = (x, y);
        }
    }

    /// The box was put back in the stack: its shadow goes directly below it.
    pub fn restack(b: isize) {
        let Ok(mut all) = SHADOWS.lock() else { return };
        if let Some(e) = find(&mut all, b) {
            if e.shown {
                // (The box was moved just now, asynchronously: its place is only known once it has settled.)
                RESTACK_DUE.store(true, std::sync::atomic::Ordering::SeqCst);
                crate::runloop::wake_after(std::time::Duration::from_millis(40));
            }
        }
    }

    /// The box is shown or hidden by the app (page, hide all).
    pub fn set_visible(b: isize, show: bool) {
        let Ok(mut all) = SHADOWS.lock() else { return };
        if let Some(e) = find(&mut all, b) {
            e.app_hidden = !show;
            apply_visibility(b, e);
        }
    }

    /// The box is faded out below half: hide its shadow.
    pub fn set_faded(b: isize, faded: bool) {
        // Always remembered, even while the box has no shadow (yet): sync reads it when it creates one.
        if let Ok(mut f) = FADED.lock() {
            f.retain(|k| *k != b);
            if faded {
                f.push(b);
            }
        }
        let Ok(mut all) = SHADOWS.lock() else { return };
        if let Some(e) = find(&mut all, b) {
            if e.faded != faded {
                e.faded = faded;
                apply_visibility(b, e);
            }
        }
    }

    pub fn destroy(b: isize) {
        if let Ok(mut f) = FADED.lock() {
            f.retain(|k| *k != b);
        }
        sync(b, false, [0.0; 4], 100, 100, [0; 3], 0);
    }

    pub fn window_of(b: isize) -> Option<isize> {
        let mut all = SHADOWS.lock().ok()?;
        find(&mut all, b).map(|e| e.hwnd)
    }
}

#[cfg(windows)]
pub use imp::{destroy, follow, restack, set_faded, set_lift, set_visible, settle, sync, window_of};

#[cfg(not(windows))]
mod stub {
    pub fn sync(_b: isize, _on: bool, _radii_pts: [f32; 4], _size_pct: u16, _strength_pct: u16, _rgb: [u8; 3], _dir: u8) {}
    pub fn set_lift(_b: isize, _on: bool, _hot: bool) {}
    pub fn follow(_b: isize, _x: i32, _y: i32) {}
    pub fn restack(_b: isize) {}
    pub fn settle() {}
    pub fn set_visible(_b: isize, _show: bool) {}
    pub fn set_faded(_b: isize, _faded: bool) {}
    pub fn destroy(_b: isize) {}
    pub fn window_of(_b: isize) -> Option<isize> {
        None
    }
}
#[cfg(not(windows))]
pub use stub::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_direction_moves_its_own_way() {
        assert_eq!(direction(0), (0.0, 1.0));
        assert_eq!(direction(1), (0.0, 0.0));
        let signs = |d: u8| {
            let (x, y) = direction(d);
            (x > 0.0, y > 0.0)
        };
        assert_eq!([signs(2), signs(3), signs(4), signs(5)], [(true, true), (false, true), (true, false), (false, false)]);
        let (x, y) = direction(2);
        assert!((x.hypot(y) - 1.0).abs() < 1e-6);
        assert_eq!(direction(99), direction(0));
    }

    #[test]
    fn colours_are_premultiplied() {
        assert_eq!(premultiplied([0, 0, 0], 1.0), 0xFF00_0000);
        assert_eq!(premultiplied([255, 255, 255], 0.0), 0);
        assert_eq!(premultiplied([255, 128, 0], 0.5), 0x8080_4000);
        // No channel is ever brighter than the alpha.
        let p = premultiplied([255, 255, 255], 0.3);
        assert_eq!([p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF], [p >> 24; 3]);
    }
}
