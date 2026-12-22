//! The Picture frame widget: single picture or slideshow of a folder.

use super::*;

/// Pictures being read or ready, by file: decoded on a helper thread (a big photo would freeze
/// the boxes), made at most 1280 px wide or tall, then turned into a texture once and dropped.
static PICTURES: std::sync::Mutex<Option<std::collections::HashMap<String, Result<Option<egui::ColorImage>, String>>>> = std::sync::Mutex::new(None);
/// A picture chosen in Windows' file picker (opened from the settings window), not yet used.
static PICKED_PICTURE: std::sync::Mutex<Option<(u64, String)>> = std::sync::Mutex::new(None);
static PICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn start_picture_load(path: String) {
    let p = path.clone();
    let spawned = std::thread::Builder::new().name("picture".into()).spawn(move || {
        let result = std::panic::catch_unwind(|| -> Result<egui::ColorImage, String> {
            let img = crate::imaging::decode_file_limited(&p)
            .map_err(|e| tf("can't open the picture ({})", &[&e]))?;
            // Only the small copy is kept: the full photo is dropped before the texture data is built.
            let small = if img.width().max(img.height()) > 1280 { img.thumbnail(1280, 1280) } else { img };
            let rgba = small.to_rgba8();
            drop(small);
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            drop(rgba);
            Ok(color)
        })
        .unwrap_or_else(|_| Err(t("can't read that picture").to_string()));
        if let Ok(mut g) = PICTURES.lock() {
            // Only if still wanted (the picture wasn't changed meanwhile): else it is dropped here.
            let map = g.get_or_insert_with(Default::default);
            if matches!(map.get(&p), Some(Ok(None))) {
                map.insert(p.clone(), result.map(Some));
                // Pictures of widgets that are not shown stay unclaimed: keep only 2 ready ones.
                let ready: Vec<String> = map.iter().filter(|(k, v)| **k != p && matches!(v, Ok(Some(_)))).map(|(k, _)| k.clone()).collect();
                if ready.len() > 1 {
                    for k in ready.iter().skip(1) {
                        map.remove(k);
                    }
                }
            }
        }
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    });
    if spawned.is_err() {
        if let Ok(mut g) = PICTURES.lock() {
            g.get_or_insert_with(Default::default).remove(&path);
        }
    }
}

/// A folder chosen in Windows' folder picker (from the settings window), not yet used.
static PICKED_FOLDER: std::sync::Mutex<Option<(u64, String)>> = std::sync::Mutex::new(None);

/// The slideshow of one picture frame (kept in the box's temporary memory, not saved).
#[derive(Clone)]
struct Slide {
    folder: String,
    random: bool,
    /// The picture on show.
    current: String,
    since: std::time::Instant,
    /// Move on at the next draw (the picture could not be read).
    due: bool,
    /// Pictures in a row that could not be read: after a few, wait the usual time instead of 1 s.
    fails: u8,
    /// Waiting for the folder to be listed: the number of that request and when it was made.
    asked: Option<(u64, std::time::Instant)>,
    /// The pictures shown before this one (a random order can only go back by remembering).
    before: Vec<String>,
    /// Part of a mouse wheel notch not used yet (touchpads scroll in small steps).
    wheel: f32,
}

const MAX_BEFORE: usize = 50;

impl Slide {
    fn show(&mut self, next: String) {
        if !self.current.is_empty() && self.current != next {
            self.before.push(std::mem::take(&mut self.current));
            if self.before.len() > MAX_BEFORE {
                self.before.remove(0);
            }
        }
        self.current = next;
    }
}

/// Adds this frame's wheel movement (in notches, down is negative) and says where to go: 1 the next
/// picture, -1 the previous one, 0 nowhere. While a picture is still being read (`busy`) the wheel
/// is ignored, so turning it fast never queues up pictures to decode.
fn wheel_step(acc: &mut f32, notches: f32, busy: bool) -> i8 {
    if busy {
        *acc = 0.0;
        return 0;
    }
    *acc += notches;
    if acc.abs() < 1.0 {
        return 0;
    }
    let step = if *acc < 0.0 { 1 } else { -1 };
    *acc = 0.0;
    step
}

/// The picture before `current`: by name, or (random) the one shown before it.
fn previous_picture(files: &[String], current: &str, random: bool, before: &mut Vec<String>) -> Option<String> {
    if random {
        while let Some(p) = before.pop() {
            if files.contains(&p) {
                return Some(p);
            }
        }
        return None;
    }
    let pos = files.iter().position(|f| f == current).unwrap_or(0);
    files.get((pos + files.len().checked_sub(1)?) % files.len()).cloned()
}

/// The mouse wheel over a slideshow: on to the next or previous picture, from the list already read.
fn slide_wheel(ui: &mut Ui, data: &Value) {
    let notches: f32 = ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel { delta, modifiers, .. } if !modifiers.ctrl => delta.y,
                _ => 0.0,
            })
            .sum()
    });
    if notches == 0.0 || !ui.rect_contains_pointer(ui.max_rect()) {
        return;
    }
    let sid = ui.make_persistent_id("picture-slide");
    let folder = data.get("folder").and_then(|v| v.as_str()).unwrap_or("").trim();
    let Some(mut s) = ui.ctx().data(|d| d.get_temp::<Slide>(sid)).filter(|s| s.folder == folder) else { return };
    let tid = super::texture_id(ui.ctx(), "picture-tex");
    let on_show = ui.ctx().data(|d| d.get_temp::<(String, egui::TextureHandle)>(tid)).is_some_and(|(p, _)| p == s.current);
    let failed = PICTURES.lock().is_ok_and(|g| g.as_ref().is_some_and(|m| matches!(m.get(&s.current), Some(Err(_)))));
    let step = wheel_step(&mut s.wheel, notches, s.asked.is_some() || !(on_show || failed));
    if step != 0 {
        let files = LISTS.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(folder)).map(|l| l.files.clone())).unwrap_or_default();
        let random = data_bool(data, "random", false);
        let moved = if step > 0 {
            let next = next_picture(&files, &s.current, random);
            let moved = !next.is_empty() && next != s.current;
            if moved {
                s.show(next);
            }
            moved
        } else {
            match previous_picture(&files, &s.current, random, &mut s.before) {
                Some(p) if p != s.current => {
                    s.current = p;
                    true
                }
                _ => false,
            }
        };
        if moved {
            // The new one gets its full time.
            (s.since, s.due, s.fails) = (std::time::Instant::now(), false, 0);
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(sid, s));
}

const MAX_QUICK_SKIPS: u8 = 5;

/// The pictures of a folder (PNG, JPEG and BMP, the types the frame accepts), sorted by name.
/// None when the folder can't be read.
fn folder_pictures(folder: &str) -> Option<Vec<String>> {
    let mut v: Vec<String> = std::fs::read_dir(folder)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|x| x.to_str()).map(|x| matches!(x.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "bmp")).unwrap_or(false))
                .map(|p| p.to_string_lossy().to_string())
                .collect()
        })
        .ok()?;
    v.sort_by_key(|p| p.to_lowercase());
    Some(v)
}

/// What is known about one slideshow folder.
#[derive(Default)]
struct Listing {
    /// Numbers of the last request and of the last one answered.
    wanted: u64,
    done: u64,
    /// The last good list (kept when a later read fails).
    files: std::sync::Arc<Vec<String>>,
}

// Folders are listed on one helper thread: a slow network or cloud folder must not freeze the boxes.
static LISTS: std::sync::Mutex<Option<std::collections::HashMap<String, Listing>>> = std::sync::Mutex::new(None);
static LIST_NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LISTER: super::poller::Poller = super::poller::Poller::new();
const MAX_LISTINGS: usize = 8;

/// The helper's job: list every folder that is waiting for it.
fn list_wanted() {
    loop {
        let waiting = LISTS.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.iter().find(|(_, l)| l.wanted > l.done).map(|(f, l)| (f.clone(), l.wanted))));
        let Some((folder, number)) = waiting else { return };
        let files = folder_pictures(&folder);
        let Ok(mut g) = LISTS.lock() else { return };
        if let Some(l) = g.as_mut().and_then(|m| m.get_mut(&folder)) {
            if let Some(files) = files {
                l.files = std::sync::Arc::new(files);
            }
            l.done = number;
        }
    }
}

/// Asks the helper to list `folder`; the answer is ready once `listed` gives it for this number.
fn ask_listing(folder: &str) -> u64 {
    let number = LIST_NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if let Ok(mut g) = LISTS.lock() {
        let map = g.get_or_insert_with(Default::default);
        // Old folders (changed in the settings, or typed letter by letter) don't pile up.
        if map.len() >= MAX_LISTINGS && !map.contains_key(folder) {
            map.retain(|_, l| l.wanted > l.done);
        }
        map.entry(folder.to_string()).or_default().wanted = number;
    }
    // The job runs when woken; the long period only lets the thread go back to sleep.
    LISTER.ask("picture-list", Duration::from_secs(3600), list_wanted);
    LISTER.wake();
    number
}

/// The answer to request `number`: Ok(None) while being read, Err when it was forgotten (ask again).
fn listed(folder: &str, number: u64) -> Result<Option<std::sync::Arc<Vec<String>>>, ()> {
    let g = LISTS.lock().map_err(|_| ())?;
    let l = g.as_ref().and_then(|m| m.get(folder)).filter(|l| l.wanted >= number).ok_or(())?;
    Ok((l.done >= number).then(|| l.files.clone()))
}

/// A cheap random number (the order of a slideshow needs no more).
fn rand_below(n: usize) -> usize {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    (h.finish() % n.max(1) as u64) as usize
}

/// The picture after `current` in `files`: the next by name, or (random) any other one.
fn next_picture(files: &[String], current: &str, random: bool) -> String {
    if files.is_empty() {
        return String::new();
    }
    let pos = files.iter().position(|f| f == current);
    if random {
        if files.len() == 1 {
            return files[0].clone();
        }
        // Any but the current one.
        let mut i = rand_below(files.len() - 1);
        if let Some(p) = pos {
            if i >= p {
                i += 1;
            }
        }
        return files[i].clone();
    }
    files[pos.map(|p| (p + 1) % files.len()).unwrap_or(0)].clone()
}

/// Minutes between two pictures of a slideshow (setting: 1, 5, 15 or 60).
fn slide_minutes(data: &Value) -> u64 {
    data.get("interval").and_then(|v| v.as_u64()).map(|v| v.clamp(1, 1440)).unwrap_or(5)
}

/// The picture a folder slideshow shows now. The folder is listed (on the helper thread) only when
/// the slideshow starts and when it moves on; in between nothing is read. Asks to be drawn when the
/// next change is due. None while the first list is being read.
fn slide_current(ui: &mut Ui, data: &Value, out: &mut WidgetOutput) -> Option<String> {
    let folder = data.get("folder").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let random = data_bool(data, "random", false);
    let every = Duration::from_secs(slide_minutes(data) * 60);
    let sid = ui.make_persistent_id("picture-slide");
    let state: Option<Slide> = ui.ctx().data(|d| d.get_temp(sid));
    if folder.is_empty() {
        ui.ctx().data_mut(|d| d.remove::<Slide>(sid));
        return Some(String::new());
    }
    let now = std::time::Instant::now();
    // A new folder starts from nothing.
    let mut s = state.filter(|s| s.folder == folder).unwrap_or_else(|| Slide { folder: folder.clone(), random, current: String::new(), since: now, due: true, fails: 0, asked: None, before: Vec::new(), wheel: 0.0 });
    // Time to move on (or the picture could not be read): list the folder now.
    if s.asked.is_none() && (s.random != random || s.due || now.duration_since(s.since) >= every) {
        s.random = random;
        s.asked = Some((ask_listing(&folder), now));
    }
    if let Some((number, at)) = s.asked {
        match listed(&folder, number) {
            Ok(Some(files)) => {
                let next = if s.current.is_empty() && !random { files.first().cloned().unwrap_or_default() } else { next_picture(&files, &s.current, random) };
                s.show(next);
                (s.since, s.due, s.asked) = (now, false, None);
            }
            Ok(None) => {
                // Look again soon; less often when the folder is very slow.
                out.repaint_after = Some(if now.duration_since(at) < Duration::from_secs(5) { Duration::from_millis(300) } else { Duration::from_secs(2) });
            }
            Err(()) => {
                s.asked = Some((ask_listing(&folder), at));
                out.repaint_after = Some(Duration::from_millis(300));
            }
        }
    }
    if s.asked.is_none() {
        out.repaint_after = Some(every.saturating_sub(now.duration_since(s.since)) + Duration::from_millis(50));
    }
    // Before the first answer there is no picture to name.
    let current = (s.asked.is_none() || !s.due || !s.current.is_empty()).then(|| s.current.clone());
    ui.ctx().data_mut(|d| d.insert_temp(sid, s));
    current
}

/// The picture on show can't be read: move on at the next draw.
fn slide_skip(ui: &mut Ui) {
    let sid = ui.make_persistent_id("picture-slide");
    let state: Option<Slide> = ui.ctx().data(|d| d.get_temp(sid));
    // (Not again while the next one is already being looked for.)
    if let Some(mut s) = state.filter(|s| s.asked.is_none()) {
        s.fails = s.fails.saturating_add(1);
        s.due = s.fails <= MAX_QUICK_SKIPS; // then it waits for its turn like any other picture
        ui.ctx().data_mut(|d| d.insert_temp(sid, s));
    }
}

/// The picture on show is fine: the run of failures ends.
fn slide_ok(ui: &mut Ui) {
    let sid = ui.make_persistent_id("picture-slide");
    let state: Option<Slide> = ui.ctx().data(|d| d.get_temp(sid));
    if let Some(mut s) = state.filter(|s| s.fails > 0) {
        s.fails = 0;
        ui.ctx().data_mut(|d| d.insert_temp(sid, s));
    }
}

/// The picker's answer, if it was asked for by box `bid`.
fn take_picked(slot: &std::sync::Mutex<Option<(u64, String)>>, bid: u64) -> Option<String> {
    let mut g = slot.lock().ok()?;
    if g.as_ref().is_some_and(|(b, _)| *b == bid) {
        g.take().map(|(_, p)| p)
    } else {
        None
    }
}

pub(super) struct Picture;

impl DeskWidget for Picture {
    fn needs_setup(&self) -> bool {
        true
    }

    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        let folder_mode = data.get("mode").and_then(|v| v.as_str()) == Some("folder");
        let path = if folder_mode {
            slide_wheel(ui, data);
            match slide_current(ui, data, &mut out) {
                Some(p) => p,
                None => {
                    // The folder is still being listed: keep the picture on show, else stay empty
                    // like while a picture is read.
                    let tid = super::texture_id(ui.ctx(), "picture-tex");
                    match ui.ctx().data(|d| d.get_temp::<(String, egui::TextureHandle)>(tid)) {
                        Some((p, _)) => p,
                        None => return out,
                    }
                }
            }
        } else {
            data.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string()
        };
        let fill = data_bool(data, "fill", false);
        let rect = ui.max_rect();
        if path.is_empty() {
            // Picture cleared: free the old texture.
            let tid = super::texture_id(ui.ctx(), "picture-tex");
            ui.ctx().data_mut(|d| d.remove::<(String, egui::TextureHandle)>(tid));
            // A picture icon in a soft rounded frame, with the hint under it.
            let c = rect.center() - egui::vec2(0.0, 14.0);
            let side = (rect.width().min(rect.height()) * 0.35).clamp(28.0, 64.0);
            ui.painter().rect_filled(egui::Rect::from_center_size(c, egui::vec2(side * 1.3, side)), 10.0, crate::ink::white_alpha(18));
            ui.painter().text(c, egui::Align2::CENTER_CENTER, "\u{EB9F}", egui::FontId::proportional(side * 0.55), crate::ink::gray(170));
            ui.add_space((c.y + side * 0.5 + 8.0 - ui.cursor().min.y).max(6.0));
            let hint = if folder_mode { t("Right-click here and choose \"Widget settings…\" to pick a folder of pictures.") } else { t("Right-click here and choose \"Widget settings…\" to pick a picture.") };
            ui.vertical_centered(|ui| ui.label(egui::RichText::new(hint).size(13.0).color(crate::ink::gray(220))));
            return out;
        }
        // The texture, once made, lives in this box's memory; the decoded copy is dropped.
        // One texture per picture frame: replaced (the old one freed) when the picture changes.
        let tid = super::texture_id(ui.ctx(), "picture-tex");
        let held: Option<(String, egui::TextureHandle)> = ui.ctx().data(|d| d.get_temp(tid));
        let tex = match held.clone().filter(|(p, _)| *p == path).map(|(_, t)| t) {
            Some(t) => Some(t),
            None => {
                // The picture changed: the old one stays on show until the new one is ready (then
                // its texture is freed, replaced below).
                let mut error = None;
                let mut made = None;
                if let Ok(mut g) = PICTURES.lock() {
                    let map = g.get_or_insert_with(Default::default);
                    match map.get_mut(&path) {
                        None => {
                            map.insert(path.clone(), Ok(None));
                            start_picture_load(path.clone());
                        }
                        Some(Ok(slot)) => {
                            if let Some(img) = slot.take() {
                                let t = ui.ctx().load_texture(format!("picture:{path}"), img, egui::TextureOptions::LINEAR);
                                ui.ctx().data_mut(|d| d.insert_temp(tid, (path.clone(), t.clone())));
                                map.remove(&path);
                                made = Some(t);
                            }
                        }
                        Some(Err(e)) => error = Some(e.clone()),
                    }
                }
                if let Some(e) = error {
                    ui.ctx().data_mut(|d| d.remove::<(String, egui::TextureHandle)>(tid));
                    ui.label(egui::RichText::new(format!("⚠ {e}")).size(12.5).color(crate::ink::adapt(Color32::from_rgb(255, 190, 130))));
                    if folder_mode {
                        // A picture that can't be read is skipped: on to the next one.
                        slide_skip(ui);
                        let quick = ui.ctx().data(|d| d.get_temp::<Slide>(ui.make_persistent_id("picture-slide"))).is_some_and(|s| s.fails <= MAX_QUICK_SKIPS);
                        if quick {
                            out.repaint_after = Some(Duration::from_secs(1));
                        } // else: slide_current already set the next look at the usual time
                    }
                    return out;
                }
                if made.is_none() {
                    out.repaint_after = Some(Duration::from_millis(300)); // still being read
                }
                made.or(held.map(|(_, t)| t))
            }
        };
        let Some(tex) = tex else { return out };
        if folder_mode {
            slide_ok(ui);
        }
        let [tw, th] = tex.size().map(|v| v.max(1) as f32);
        let (rw, rh) = (rect.width().max(1.0), rect.height().max(1.0));
        let full = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let (draw, uv) = if fill {
            // Fill the box, cropping the picture's edges.
            let scale = (rw / tw).max(rh / th);
            let (vw, vh) = (rw / (tw * scale), rh / (th * scale));
            (rect, egui::Rect::from_center_size(Pos2::new(0.5, 0.5), egui::vec2(vw, vh)))
        } else {
            // The whole picture, as big as fits.
            let scale = (rw / tw).min(rh / th);
            (egui::Rect::from_center_size(rect.center(), egui::vec2(tw * scale, th * scale)), full)
        };
        ui.painter().with_clip_rect(rect).image(tex.id(), draw, uv, Color32::WHITE);
        out
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        // The answer of the file picker belongs to the box it was opened from.
        let bid = super::current_box(ui.ctx());
        if let Some(p) = take_picked(&PICKED_PICTURE, bid) {
            data["path"] = json!(p);
            changed = true;
        }
        if let Some(f) = take_picked(&PICKED_FOLDER, bid) {
            data["folder"] = json!(f);
            changed = true;
        }
        let folder_mode = data.get("mode").and_then(|v| v.as_str()) == Some("folder");
        ui.horizontal(|ui| {
            if ui.radio(!folder_mode, t("One picture")).clicked() && folder_mode {
                if let Some(o) = data.as_object_mut() {
                    o.remove("mode");
                }
                changed = true;
            }
            if ui.radio(folder_mode, t("All pictures in a folder (slideshow)")).clicked() && !folder_mode {
                data["mode"] = json!("folder");
                changed = true;
            }
        });
        ui.add_space(4.0);
        let folder_mode = data.get("mode").and_then(|v| v.as_str()) == Some("folder");
        if folder_mode {
            let mut folder = data.get("folder").and_then(|v| v.as_str()).unwrap_or("").to_string();
            ui.label(egui::RichText::new(t("Folder with pictures (PNG, JPEG or BMP)")).strong());
            ui.horizontal(|ui| {
                if ui.add(egui::TextEdit::singleline(&mut folder).hint_text("C:\\Users\\…\\Pictures\\Holidays").desired_width(420.0)).changed() {
                    data["folder"] = json!(folder.trim());
                    changed = true;
                }
                let picking = PICKING.load(std::sync::atomic::Ordering::SeqCst);
                if ui.add_enabled(!picking, egui::Button::new(t("Choose…"))).clicked() {
                    PICKING.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = std::thread::Builder::new().name("picture-picker".into()).spawn(move || {
                        let picked = crate::desktop::pick_folder("Choose a folder of pictures");
                        if let (Some(p), Ok(mut slot)) = (picked, PICKED_FOLDER.lock()) {
                            *slot = Some((bid, p));
                        }
                        PICKING.store(false, std::sync::atomic::Ordering::SeqCst);
                        #[cfg(windows)]
                        crate::runloop::wake_after(Duration::ZERO);
                    });
                }
            });
            let cur = slide_minutes(data);
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Change picture every"));
                for (m, label) in [(1u64, tf("{} min", &[&1])), (5, tf("{} min", &[&5])), (15, tf("{} min", &[&15])), (60, t("1 hour").to_string())] {
                    if ui.selectable_label(cur == m, label).clicked() && cur != m {
                        data["interval"] = json!(m);
                        changed = true;
                    }
                }
            });
            let mut random = data_bool(data, "random", false);
            if ui.checkbox(&mut random, t("Random order")).changed() {
                data["random"] = json!(random);
                changed = true;
            }
        }
        let mut path = data.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if !folder_mode {
            ui.label(egui::RichText::new(t("Picture (PNG, JPEG or BMP)")).strong());
        }
        if !folder_mode { ui.horizontal(|ui| {
            if ui.add(egui::TextEdit::singleline(&mut path).hint_text("C:\\Users\\…\\Pictures\\photo.jpg").desired_width(420.0)).changed() {
                data["path"] = json!(path.trim());
                changed = true;
            }
            let picking = PICKING.load(std::sync::atomic::Ordering::SeqCst);
            if ui.add_enabled(!picking, egui::Button::new(t("Choose…"))).clicked() {
                PICKING.store(true, std::sync::atomic::Ordering::SeqCst);
                // Windows' file picker waits for the person: on its own thread, never the boxes'.
                let _ = std::thread::Builder::new().name("picture-picker".into()).spawn(move || {
                    let picked = crate::desktop::pick_picture();
                    if let (Some(p), Ok(mut slot)) = (picked, PICKED_PICTURE.lock()) {
                        *slot = Some((bid, p));
                    }
                    PICKING.store(false, std::sync::atomic::Ordering::SeqCst);
                    #[cfg(windows)]
                    crate::runloop::wake_after(Duration::ZERO);
                });
            }
        }); }
        let mut fill = data_bool(data, "fill", false);
        ui.horizontal(|ui| {
            if ui.radio(!fill, t("Show the whole picture")).clicked() && fill {
                fill = false;
                changed = true;
            }
            if ui.radio(fill, t("Fill the box (edges may be cut)")).clicked() && !fill {
                fill = true;
                changed = true;
            }
        });
        data["fill"] = json!(fill);
        if changed {
            // Read the (new) file again on the next draw.
            if let Ok(mut g) = PICTURES.lock() {
                g.get_or_insert_with(Default::default).clear();
            }
            ui.ctx().request_repaint();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_picture_per_wheel_notch_and_none_while_reading() {
        let mut acc = 0.0;
        assert_eq!(wheel_step(&mut acc, -1.0, false), 1);
        assert_eq!(wheel_step(&mut acc, 1.0, false), -1);
        assert_eq!(wheel_step(&mut acc, -3.0, false), 1);
        assert_eq!(wheel_step(&mut acc, -0.5, false), 0);
        assert_eq!(wheel_step(&mut acc, -0.5, false), 1);
        assert_eq!(wheel_step(&mut acc, -1.0, true), 0);
        assert_eq!(acc, 0.0);
    }

    #[test]
    fn going_back_a_picture() {
        let files: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let mut before = vec!["c".to_string(), "gone".to_string()];
        assert_eq!(previous_picture(&files, "a", false, &mut before).as_deref(), Some("c"));
        assert_eq!(previous_picture(&files, "c", false, &mut before).as_deref(), Some("b"));
        assert_eq!(previous_picture(&files, "a", true, &mut before).as_deref(), Some("c"));
        assert_eq!(previous_picture(&files, "c", true, &mut before), None);
        assert_eq!(previous_picture(&[], "a", false, &mut before), None);
    }

    #[test]
    fn an_unreadable_folder_is_not_an_empty_one() {
        let dir = std::env::temp_dir().join(format!("desktopshepherd-slides-{}", std::process::id()));
        assert_eq!(folder_pictures(&dir.to_string_lossy()), None);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(folder_pictures(&dir.to_string_lossy()), Some(Vec::new()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
