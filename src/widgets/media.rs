//! The Now playing widget: media helper thread, playback commands, seek and volume controls.

use super::*;

#[derive(Clone, Default)]
struct MediaInfo {
    app: String,
    title: String,
    artist: String,
    playing: bool,
    /// Position and length in seconds, and when they were read (the bar moves on from there).
    timeline: Option<(f64, f64, std::time::Instant)>,
    /// Cover picture (decoded, at most 256 px), with a number that changes with the song.
    art: Option<(u64, std::sync::Arc<egui::ColorImage>)>,
    /// (song key, tries) of reading the cover when there was none: after a few tries the stream is
    /// not opened again for that song.
    art_tries: (u64, u8),
}

/// What's playing, read by one helper thread every 2 s while a media widget shows (Windows'
/// own media controls: Spotify, browsers, VLC… anything that shows in the volume flyout).
/// Every player Windows knows (the one it calls "current" first).
static MEDIA: std::sync::Mutex<Option<(std::time::Instant, Vec<MediaInfo>)>> = std::sync::Mutex::new(None);

/// Windows' media session manager, asked for once and kept (asking for a new one every few
/// seconds, each time on a new thread, made memory grow by a few MB an hour).
#[cfg(windows)]
fn media_manager() -> Option<windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as M;
    static KEPT: std::sync::Mutex<Option<M>> = std::sync::Mutex::new(None);
    let mut g = KEPT.lock().ok()?;
    if g.is_none() {
        *g = M::RequestAsync().ok().and_then(|op| op.get().ok());
    }
    g.clone()
}

#[cfg(windows)]
fn media_sessions() -> Vec<windows::Media::Control::GlobalSystemMediaTransportControlsSession> {
    let Some(m) = media_manager() else { return Vec::new() };
    let mut v = Vec::new();
    let current = m.GetCurrentSession().ok();
    let cur_id = current.as_ref().and_then(|s| s.SourceAppUserModelId().ok()).map(|h| h.to_string());
    if let Some(c) = current {
        v.push(c);
    }
    if let Ok(list) = m.GetSessions() {
        for s in list {
            let id = s.SourceAppUserModelId().ok().map(|h| h.to_string());
            if id != cur_id {
                v.push(s);
            }
        }
    }
    v
}

#[cfg(windows)]
fn read_media(previous: &[MediaInfo]) -> Vec<MediaInfo> {
    media_sessions().iter().filter_map(|s| read_session(s, previous)).collect()
}

#[cfg(windows)]
fn read_session(s: &windows::Media::Control::GlobalSystemMediaTransportControlsSession, previous: &[MediaInfo]) -> Option<MediaInfo> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as S;
    let props = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = props.Title().map(|t| t.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|t| t.to_string()).unwrap_or_default();
    let app = s.SourceAppUserModelId().map(|t| t.to_string()).unwrap_or_default();
    let playing = s.GetPlaybackInfo().ok().and_then(|p| p.PlaybackStatus().ok()).map(|st| st == S::Playing).unwrap_or(false);
    let timeline = s.GetTimelineProperties().ok().and_then(|t| {
        let pos = t.Position().ok()?.Duration as f64 / 1e7;
        let end = t.EndTime().ok()?.Duration as f64 / 1e7;
        (end > 1.0).then_some((pos, end, std::time::Instant::now()))
    });
    // Same song as before: keep its picture (reading it again costs more than the rest).
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&app, &title, &artist).hash(&mut h);
        h.finish()
    };
    let tried = previous.iter().find(|p| p.art_tries.0 == key).map(|p| p.art_tries.1).unwrap_or(0);
    let art = match previous.iter().find_map(|p| p.art.clone().filter(|(k, _)| *k == key)) {
        Some(a) => Some(a),
        None if tried >= 3 => None,
        None =>(|| -> Option<(u64, std::sync::Arc<egui::ColorImage>)> {
            use windows::Storage::Streams::DataReader;
            let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.get().ok()?;
            let size64 = stream.Size().ok()?;
            if size64 == 0 || size64 > 8 * 1024 * 1024 {
                return None;
            }
            let size = size64 as u32;
            let reader = DataReader::CreateDataReader(&stream).ok()?;
            reader.LoadAsync(size).ok()?.get().ok()?;
            let mut buf = vec![0u8; size as usize];
            reader.ReadBytes(&mut buf).ok()?;
            let img = crate::imaging::decode_bytes_limited(&buf).ok()?.thumbnail(256, 256).to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some((key, std::sync::Arc::new(ci)))
        })(),
    };
    // A cover that is not there (yet) is tried only a few times per song (players fill it in late).
    let art_tries = if art.is_some() { (key, 0) } else { (key, tried.saturating_add(1)) };
    Some(MediaInfo { app, title, artist, playing, timeline, art, art_tries })
}
#[cfg(not(windows))]
fn read_media(_previous: &[MediaInfo]) -> Vec<MediaInfo> {
    Vec::new()
}

/// When a media widget last asked for news (the helper sleeps once nobody has asked for 10 s).
static MEDIA_ASKED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
/// Wakes the media helper (a widget showed again, or a button was pressed).
static MEDIA_WAKE: (std::sync::Mutex<bool>, std::sync::Condvar) = (std::sync::Mutex::new(false), std::sync::Condvar::new());

/// One long-lived helper thread reads what's playing every 2 s while a media widget shows, using
/// one media manager for its whole life; with no widget showing it sleeps without waking.
fn media_helper() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let every = if crate::leak_test("media") { Duration::from_millis(100) } else { Duration::from_secs(2) };
    let mut last_media: Option<std::time::Instant> = None;
    loop {
        let wanted = MEDIA_ASKED.lock().ok().and_then(|g| *g).map(|t| t.elapsed() < Duration::from_secs(10)).unwrap_or(false);
        if wanted {
            // A wake-up caused by a volume command only needs the audio part, not the whole
            // media reading.
            if last_media.map(|t| t.elapsed() >= every.mul_f32(0.9)).unwrap_or(true) {
                let prev = MEDIA.lock().ok().and_then(|g| g.clone()).map(|(_, m)| m).unwrap_or_default();
                let info = std::panic::catch_unwind(|| read_media(&prev)).unwrap_or_default();
                let sig = |v: &[MediaInfo]| v.iter().map(|m| (m.app.clone(), m.title.clone(), m.artist.clone(), m.playing)).collect::<Vec<_>>();
                let changed = sig(&prev) != sig(&info);
                let playing = info.iter().any(|m| m.playing);
                if let Ok(mut g) = MEDIA.lock() {
                    *g = Some((std::time::Instant::now(), info));
                }
                last_media = Some(std::time::Instant::now());
                let _ = std::panic::catch_unwind(crate::audio::tick);
                // The boxes need drawing again when something plays (the bar moves) or what is
                // there changed; an unchanged "nothing playing" wakes nobody.
                #[cfg(windows)]
                if changed || playing || crate::leak_test("media") {
                    crate::runloop::wake_after(Duration::ZERO);
                }
            } else if std::panic::catch_unwind(crate::audio::tick).unwrap_or(false) {
                #[cfg(windows)]
                crate::runloop::wake_after(Duration::ZERO);
            }
        }
        // Sleep: `every` while wanted, otherwise until a widget asks again.
        let (m, c) = &MEDIA_WAKE;
        let g = m.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = if wanted {
            c.wait_timeout_while(g, every, |w| !*w).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0)
        } else {
            c.wait_while(g, |w| !*w).unwrap_or_else(|e| e.into_inner())
        };
        *g = false;
    }
}

fn refresh_media(force: bool) {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let first_ask = MEDIA_ASKED.lock().ok().map(|mut g| {
        let idle = g.map(|t| t.elapsed() >= Duration::from_secs(10)).unwrap_or(true);
        *g = Some(std::time::Instant::now());
        idle
    });
    if !STARTED.swap(true, std::sync::atomic::Ordering::SeqCst)
        && std::thread::Builder::new().name("media-status".into()).spawn(media_helper).is_err()
    {
        STARTED.store(false, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    // Wake the helper if it was asleep (no widget showed) or a fresh reading is wanted now.
    if force || first_ask.unwrap_or(false) {
        let (m, c) = &MEDIA_WAKE;
        if let Ok(mut w) = m.lock() {
            *w = true;
            c.notify_one();
        }
    }
}

/// Play/pause, next or previous, on a helper thread (the player answers when it likes).
fn media_command(which: u8, app: String) {
    let _ = std::thread::Builder::new().name("media-command".into()).spawn(move || {
        #[cfg(windows)]
        if let Some(s) = media_sessions().into_iter().find(|s| s.SourceAppUserModelId().map(|h| h.to_string() == app).unwrap_or(false)) {
            let r = match which {
                0 => s.TrySkipPreviousAsync(),
                1 => s.TryTogglePlayPauseAsync(),
                _ => s.TrySkipNextAsync(),
            };
            if let Ok(op) = r {
                let _ = op.get();
            }
        }
        std::thread::sleep(Duration::from_millis(300));
        if let Ok(mut g) = MEDIA.lock() {
            if let Some((t, _)) = g.as_mut() {
                *t = std::time::Instant::now() - Duration::from_secs(10); // read again now
            }
        }
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    });
}

/// A friendly app name from Windows' id for the player: "Spotify.exe" -> "Spotify",
/// "AppleInc.AppleMusicWin_nzyj…!App" -> "Apple Music", "Microsoft.ZuneMusic_…!Microsoft.ZuneMusic"
/// -> "Media Player". Browsers report a code: "Browser".
fn app_label(id: &str) -> String {
    let lower = id.to_lowercase();
    for (k, v) in [("zunemusic", "Media Player"), ("spotify", "Spotify"), ("chrome", "Chrome"), ("msedge", "Edge"), ("firefox", "Firefox"), ("vlc", "VLC"), ("applemusic", "Apple Music")] {
        if lower.contains(k) {
            return v.to_string();
        }
    }
    // Packaged app: the package name, before "_" and "!", after the publisher ("Publisher.Name").
    let pkg = id.split('!').next().unwrap_or(id);
    let pkg = pkg.split('_').next().unwrap_or(pkg);
    let base = pkg.rsplit(['\\', '/']).next().unwrap_or(pkg);
    let base = base.trim_end_matches(".exe").trim_end_matches(".EXE");
    let base = base.rsplit('.').next().unwrap_or(base);
    if base.is_empty() || (base.len() > 14 && base.chars().all(|c| c.is_ascii_hexdigit())) {
        return t("Browser").into(); // Chrome / Edge sometimes report a code instead of a name
    }
    let base = base.strip_suffix("Win").unwrap_or(base);
    // "AppleMusic" -> "Apple Music"
    let mut out = String::new();
    for (i, c) in base.chars().enumerate() {
        if i > 0 && c.is_uppercase() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub(super) struct Media;

impl DeskWidget for Media {
    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut app = data.get("volume_scope").and_then(|v| v.as_str()) != Some("system");
        let mut changed = false;
        ui.label(t("Volume slider controls:"));
        changed |= ui.radio_value(&mut app, true, t("The playing app")).changed();
        changed |= ui.radio_value(&mut app, false, t("The whole PC")).changed();
        if changed {
            data["volume_scope"] = json!(if app { "app" } else { "system" });
        }
        ui.separator();
        changed |= look_settings(ui, data, true);
        changed
    }

    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        refresh_media(false);
        let sc = text_scale(data);
        let fill_col = widget_accent(data, crate::ink::gray(230));
        let all: Vec<MediaInfo> = MEDIA.lock().ok().and_then(|g| g.as_ref().map(|(_, m)| m.clone())).unwrap_or_default();
        // Nothing playing: an empty box (it fills again when music starts).
        if all.is_empty() {
            // (the helper wakes the boxes itself when music starts)
            return WidgetOutput { changed: false, repaint_after: if crate::leak_test("media") { Some(Duration::from_millis(100)) } else { None } };
        }
        // Several players: the one chosen with the dots (by its app), else Windows' current one.
        let sid = ui.make_persistent_id("media-player");
        let chosen: Option<String> = ui.ctx().data(|d| d.get_temp(sid));
        let idx = chosen.and_then(|c| all.iter().position(|m| m.app == c)).unwrap_or(0);
        let m = all[idx].clone();
        // Volume slider: the playing app's own volume (default) or the whole PC's.
        let app_scope = data.get("volume_scope").and_then(|v| v.as_str()) != Some("system");
        if crate::audio::set_target(app_scope.then_some(m.app.as_str())) {
            media_wake();
        }
        let mut full = ui.max_rect();
        if all.len() > 1 {
            // The dots, one per player, at the bottom.
            let names: Vec<String> = all.iter().map(|p| format!("{} — {}", app_label(&p.app), p.title)).collect();
            if let Some(i) = super::page_dots(ui, full.center().x, full.max.y - 6.0, idx, &names, ui.id().with("media-dot")) {
                ui.ctx().data_mut(|d| d.insert_temp(sid, all[i].app.clone()));
                ui.ctx().request_repaint();
            }
            full.max.y -= 12.0;
        }
        let side = (full.height() - 8.0).min(full.width() * 0.42).max(32.0);
        let art_rect = egui::Rect::from_min_size(Pos2::new(full.min.x, full.center().y - side / 2.0), egui::vec2(side, side));
        // The cover with rounded corners: one texture per widget, replaced when the song changes.
        let tid = super::texture_id(ui.ctx(), "media-art");
        match &m.art {
            Some((key, img)) => {
                let held: Option<(u64, egui::TextureHandle)> = ui.ctx().data(|d| d.get_temp(tid));
                let tex = match held.filter(|(k, _)| k == key) {
                    Some((_, t)) => t,
                    None => {
                        let t = ui.ctx().load_texture("media-art", (**img).clone(), egui::TextureOptions::LINEAR);
                        ui.ctx().data_mut(|d| d.insert_temp(tid, (*key, t.clone())));
                        t
                    }
                };
                egui::Image::new((tex.id(), art_rect.size())).corner_radius(8).paint_at(ui, art_rect);
            }
            None => {
                ui.ctx().data_mut(|d| d.remove::<(u64, egui::TextureHandle)>(tid));
                ui.painter().rect_filled(art_rect, 8.0, crate::ink::white_alpha(18));
                ui.painter().text(art_rect.center(), egui::Align2::CENTER_CENTER, "\u{E8D6}", egui::FontId::proportional(side * 0.4), crate::ink::gray(170));
            }
        }
        // Right side: app, title, artist, controls, progress; centred vertically.
        let x0 = art_rect.max.x + 14.0;
        let w = (full.max.x - x0 - 4.0).max(40.0);
        let block_h = 15.0 * sc + 22.0 * sc + if m.artist.is_empty() { 0.0 } else { 19.0 * sc } + 44.0 + if m.timeline.is_some() { 22.0 * sc.max(1.0) } else { 0.0 };
        let mut y = (full.center().y - block_h / 2.0).max(full.min.y);
        let p = ui.painter().with_clip_rect(egui::Rect::from_min_max(Pos2::new(x0, full.min.y), full.max));
        // One line each, ending in "…" when too long; the whole text then shows on hover.
        let line = |ui: &Ui, y: f32, idn: &str, text: &str, size: f32, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), egui::FontId::proportional(size), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(w);
            let g = p.layout_job(job);
            if g.elided {
                let r = egui::Rect::from_min_size(Pos2::new(x0, y), g.size());
                ui.interact(r, ui.id().with(("media-text", idn)), Sense::hover()).on_hover_text(text);
            }
            p.galley(Pos2::new(x0, y), g, color);
        };
        line(ui, y, "app", &app_label(&m.app).to_uppercase(), 10.5 * sc, crate::ink::gray(150));
        y += 15.0 * sc;
        line(ui, y, "title", if m.title.is_empty() { t("(no title)") } else { &m.title }, 16.0 * sc, crate::ink::strong());
        y += 22.0 * sc;
        if !m.artist.is_empty() {
            line(ui, y, "artist", &m.artist, 13.0 * sc, crate::ink::gray(200));
            y += 19.0 * sc;
        }
        // Controls: previous, a round play/pause button, next.
        let cy = y + 22.0;
        let mid = Pos2::new(x0 + 58.0, cy);
        let button = |ui: &mut Ui, c: Pos2, r: f32, idn: &str| -> egui::Response {
            ui.interact(egui::Rect::from_center_size(c, egui::vec2(r * 2.0, r * 2.0)), ui.id().with(("media", idn)), Sense::click())
        };
        let prev = button(ui, Pos2::new(mid.x - 44.0, cy), 15.0, "prev").on_hover_text(t("Previous"));
        let play = button(ui, mid, 19.0, "play").on_hover_text(if m.playing { t("Pause") } else { t("Play") });
        let next = button(ui, Pos2::new(mid.x + 44.0, cy), 15.0, "next").on_hover_text(t("Next"));
        let pa = ui.painter();
        let dim = |r: &egui::Response| if r.hovered() { crate::ink::strong() } else { crate::ink::gray(210) };
        pa.text(Pos2::new(mid.x - 44.0, cy), egui::Align2::CENTER_CENTER, "\u{E892}", egui::FontId::proportional(17.0), dim(&prev));
        pa.text(Pos2::new(mid.x + 44.0, cy), egui::Align2::CENTER_CENTER, "\u{E893}", egui::FontId::proportional(17.0), dim(&next));
        pa.circle_filled(mid, if play.hovered() { 19.0 } else { 18.0 }, crate::ink::strong());
        pa.text(mid + egui::vec2(if m.playing { 0.0 } else { 1.5 }, 0.0), egui::Align2::CENTER_CENTER, if m.playing { "\u{E769}" } else { "\u{E768}" }, egui::FontId::proportional(16.0), if crate::ink::is_dark() { Color32::WHITE } else { Color32::from_rgb(20, 20, 24) });
        if prev.clicked() {
            media_command(0, m.app.clone());
        }
        if play.clicked() {
            media_command(1, m.app.clone());
        }
        if next.clicked() {
            media_command(2, m.app.clone());
        }
        y += 44.0;
        let mut repaint = Duration::from_secs(2);
        // Volume (right end of the buttons row), only while the mouse is over the widget.
        if ui.rect_contains_pointer(ui.max_rect()) {
            if let Some(vol) = crate::audio::current() {
                media_volume_controls(ui, cy, mid.x + 44.0 + 15.0 + 18.0, x0 + w, &vol, app_scope.then(|| app_label(&m.app)));
                repaint = Duration::from_secs(1);
            }
        }
        // Progress: where in the song, moving on by itself while playing; click or drag to seek.
        if let Some((pos, end, read_at)) = m.timeline {
            let seek_id = ui.make_persistent_id("media-seek");
            let over: Option<(String, f64, std::time::Instant)> = ui.ctx().data(|d| d.get_temp(seek_id));
            let now = match over.filter(|(a, _, t)| *a == m.app && t.elapsed() < Duration::from_millis(2500)) {
                Some((_, p, t)) => if m.playing { p + t.elapsed().as_secs_f64() } else { p },
                None => if m.playing { pos + read_at.elapsed().as_secs_f64() } else { pos },
            };
            let now = now.min(end);
            let hit = egui::Rect::from_min_size(Pos2::new(x0, y), egui::vec2(w, 12.0));
            let resp = ui.interact(hit, ui.id().with("media-seek-bar"), Sense::click_and_drag());
            let bar = egui::Rect::from_min_size(Pos2::new(x0, y + 4.0), egui::vec2(w, 4.0));
            let mut shown = now;
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.dragged() || resp.clicked() {
                if let Some(pp) = ui.input(|i| i.pointer.interact_pos()) {
                    shown = (((pp.x - bar.min.x) / bar.width().max(1.0)).clamp(0.0, 1.0) as f64) * end;
                }
            }
            if resp.drag_stopped() || resp.clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(seek_id, (m.app.clone(), shown, std::time::Instant::now())));
                media_seek(m.app.clone(), shown);
            }
            let pa = ui.painter();
            pa.rect_filled(bar, 2.0, crate::ink::white_alpha(40));
            let mut done = bar;
            let frac = (shown / end).clamp(0.0, 1.0) as f32;
            done.set_width(bar.width() * frac);
            pa.rect_filled(done, 2.0, fill_col);
            if resp.hovered() || resp.dragged() {
                pa.circle_filled(Pos2::new(bar.min.x + bar.width() * frac, bar.center().y), 5.5, crate::ink::strong());
            }
            pa.text(Pos2::new(x0, y + 10.0), egui::Align2::LEFT_TOP, mmss(shown), egui::FontId::proportional(10.5 * sc), crate::ink::gray(160));
            pa.text(Pos2::new(x0 + w, y + 10.0), egui::Align2::RIGHT_TOP, mmss(end), egui::FontId::proportional(10.5 * sc), crate::ink::gray(160));
            if m.playing {
                repaint = Duration::from_secs(1); // the seconds move on
            }
        }
        if crate::leak_test("media") {
            repaint = Duration::from_millis(100);
        }
        WidgetOutput { changed: false, repaint_after: Some(repaint) }
    }
}

/// Wakes the media helper now (a volume command is waiting for it).
pub(crate) fn media_wake() {
    let (m, c) = &MEDIA_WAKE;
    if let Ok(mut w) = m.lock() {
        *w = true;
        c.notify_one();
    }
}



fn media_seek(app: String, secs: f64) {
    let _ = std::thread::Builder::new().name("media-seek".into()).spawn(move || {
        #[cfg(windows)]
        if let Some(s) = media_sessions().into_iter().find(|s| s.SourceAppUserModelId().map(|h| h.to_string() == app).unwrap_or(false)) {
            if let Ok(op) = s.TryChangePlaybackPositionAsync((secs.max(0.0) * 1e7) as i64) {
                let _ = op.get();
            }
        }
        std::thread::sleep(Duration::from_millis(400));
        if let Ok(mut g) = MEDIA.lock() {
            if let Some((t, _)) = g.as_mut() {
                *t = std::time::Instant::now() - Duration::from_secs(10);
            }
        }
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    });
}

/// Speaker (click = mute) and a short slider (drag/click, wheel +-2 %) at the right end of the
/// buttons row, between `x_min` and `x_max`. Too narrow: only the speaker. No percentage text
/// (tooltip). COM work happens on the media helper; this only reads and leaves commands.
fn media_volume_controls(ui: &mut Ui, cy: f32, x_min: f32, x_max: f32, vol: &crate::audio::Volume, app_name: Option<String>) {
    // Own volume of the playing app when it was found among the audio sessions, else the PC's.
    let use_app = app_name.is_some() && vol.app_matched;
    let (cur_level, cur_mute) = if use_app { (vol.app_level, vol.app_mute) } else { (vol.level, vol.muted) };
    let room = x_max - x_min;
    if room < 22.0 {
        return;
    }
    // The slider takes the room there is (up to 70 px), down to 34 px; below that, only the icon.
    let slider_w = (room - 22.0 - 6.0).min(70.0);
    let with_slider = slider_w >= 34.0;
    let spk_c = if with_slider { Pos2::new(x_max - slider_w - 6.0 - 11.0, cy) } else { Pos2::new(x_max - 11.0, cy) };
    let spk = egui::Rect::from_center_size(spk_c, egui::vec2(22.0, 22.0));
    let track = egui::Rect::from_min_max(Pos2::new(x_max - slider_w, cy - 8.0), Pos2::new(x_max, cy + 8.0));
    let pct = (cur_level * 100.0).round() as u32;
    let tip = match (&app_name, use_app) {
        (Some(n), true) => tf("{} volume {} %", &[n, &pct]),
        _ => tf("Volume {} %", &[&pct]),
    };
    let spk_resp = ui.interact(spk, ui.id().with("media-mute"), Sense::click()).on_hover_text(if cur_mute { t("Unmute") } else { t("Mute") });
    let mut level = cur_level;
    let scroll = ui.input(|i| i.raw_scroll_delta.y);
    let step = |hover: bool, level: &mut f32| {
        if hover && scroll != 0.0 {
            *level = (*level + 0.02 * scroll.signum()).clamp(0.0, 1.0);
        }
    };
    step(spk_resp.hovered(), &mut level);
    let spk_col = if spk_resp.hovered() { crate::ink::strong() } else { crate::ink::gray(215) };
    ui.painter().text(spk.center(), egui::Align2::CENTER_CENTER, if cur_mute || cur_level <= 0.0 { "\u{E74F}" } else { "\u{E767}" }, egui::FontId::proportional(15.0), spk_col);
    if spk_resp.clicked() {
        if use_app { crate::audio::set_app_mute(!cur_mute); } else { crate::audio::set_mute(!cur_mute); }
        media_wake();
    }
    if with_slider {
        let resp = ui.interact(track, ui.id().with("media-vol"), Sense::click_and_drag()).on_hover_text(tip);
        if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                level = ((p.x - track.min.x) / track.width().max(1.0)).clamp(0.0, 1.0);
            }
        }
        step(resp.hovered(), &mut level);
        let bar = egui::Rect::from_center_size(track.center(), egui::vec2(track.width(), 4.0));
        let p = ui.painter();
        p.rect_filled(bar, 2.0, crate::ink::white_alpha(40));
        let mut done = bar;
        done.set_width(bar.width() * level);
        p.rect_filled(done, 2.0, if cur_mute { crate::ink::gray(120) } else { crate::ink::gray(230) });
        p.circle_filled(Pos2::new(bar.min.x + bar.width() * level, bar.center().y), if resp.hovered() || resp.dragged() { 6.0 } else { 5.0 }, crate::ink::strong());
    } else {
        spk_resp.on_hover_text(tip);
    }
    if (level - cur_level).abs() > 0.0005 {
        if use_app {
            crate::audio::set_app_level(level);
            if cur_mute && level > cur_level {
                crate::audio::set_app_mute(false);
            }
        } else {
            crate::audio::set_level(level);
            if cur_mute && level > cur_level {
                crate::audio::set_mute(false);
            }
        }
        media_wake();
    }
}
