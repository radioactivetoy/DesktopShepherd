//! The Links widget: a short list of named web addresses for quick access. A click opens the
//! address in the default browser. Nothing goes over the network from here (the browser does
//! the loading); the "site icon" is a coloured tile with the first letter of the name.

use super::*;
use std::collections::HashMap;
use std::sync::{mpsc, Mutex, OnceLock};

const MAX_LINKS: usize = 30;
const MAX_URL: usize = 2000;

pub(super) struct Links;

/// The address as it will be opened: `https://` added when no scheme is given; only http and
/// https pass (never `file:`, `javascript:`, program paths...). None when it is not usable.
pub(super) fn normalize_url(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let full = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let lower = full.to_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    // There must be a server name after the scheme.
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if !valid_host(host) {
        return None;
    }
    Some(full)
}

/// A server name with an optional `:port`: letters, digits, dots, dashes (no user name, no
/// brackets, no other characters), so things like `javascript:alert(1)` never pass as a site.
fn valid_host(host: &str) -> bool {
    let (name, port) = match host.rsplit_once(':') {
        Some((n, p)) => (n, Some(p)),
        None => (host, None),
    };
    if let Some(p) = port {
        if p.is_empty() || p.len() > 5 || !p.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    !name.is_empty() && !name.starts_with(['.', '-']) && name.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-') && name.chars().any(|c| c.is_alphanumeric())
}

/// The server name of an address, without "www." (for the small line under the name).
pub(super) fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map(|x| x.1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// The letter on a link's tile: first letter of its name, else of its server name.
pub(super) fn tile_letter(name: &str, url: &str) -> String {
    name.trim().chars().find(|c| c.is_alphanumeric()).or_else(|| host_of(url).chars().find(|c| c.is_alphanumeric())).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "·".into())
}

/// A steady colour for a server name (the same site always gets the same tile).
fn tile_colour(host: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in host.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 360.0;
    let c = egui::ecolor::Hsva::new(hue, 0.55, 0.62, 1.0);
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgb(r, g, b)
}

/// Opens a link with the same call an icon's double-click uses (own thread, brings the program
/// forward, keeps the boxes under it). Only addresses that passed `normalize_url`.
fn open_link(url: &str) {
    if let Some(url) = normalize_url(url) {
        crate::desktop::open_item(&url);
    }
}

// ---- site icons (optional) ------------------------------------------------------------------
//
// With "Fetch site icons" on, each site's own `/favicon.ico` is downloaded once (WinHTTP, from the
// site itself, nothing else is sent) by ONE long-lived helper thread that works through a queue
// with a pause between requests. The small icon is kept in `<data>\\icons\\` so later starts need
// no download. Nothing happens while the option is off or the widget is not drawn.

enum Icon {
    /// Asked for, the helper has not answered yet.
    Pending,
    /// The helper has it: waiting to become a texture on the UI thread.
    Ready(egui::ColorImage),
    /// Texture made (it lives in the egui context).
    Done,
    /// No usable icon: the letter tile stays.
    Failed,
}

static ICONS: Mutex<Option<HashMap<String, Icon>>> = Mutex::new(None);
static QUEUE: OnceLock<Mutex<mpsc::Sender<String>>> = OnceLock::new();

const ICON_PX: u32 = 64;
const MAX_ICON_BYTES: usize = 256 * 1024;

/// "https://host[:port]" of an address (what the favicon is asked from); None if not usable.
pub(super) fn origin_of(url: &str) -> Option<String> {
    let full = normalize_url(url)?;
    let (scheme, rest) = full.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    if host.is_empty() {
        return None;
    }
    Some(format!("{}://{}", scheme.to_lowercase(), host.to_lowercase()))
}

/// A file name for an origin in the icon cache (letters, digits, dot and dash only).
pub(super) fn cache_name(origin: &str) -> String {
    let s: String = origin.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    format!("{}.png", s.chars().take(120).collect::<String>())
}

fn set_icon(origin: &str, v: Icon) {
    if let Ok(mut g) = ICONS.lock() {
        g.get_or_insert_with(Default::default).insert(origin.to_string(), v);
    }
    #[cfg(windows)]
    crate::runloop::wake_after(Duration::ZERO);
}

fn fetch_icon(origin: &str) -> Result<egui::ColorImage, String> {
    let dir = crate::storage::data_dir().join("icons");
    let file = dir.join(cache_name(origin));
    // Already fetched on an earlier run.
    if let Ok(bytes) = std::fs::read(&file) {
        if let Ok(img) = crate::imaging::decode_icon_limited(&bytes) {
            let rgba = img.to_rgba8();
            return Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()));
        }
    }
    let bytes = crate::net::fetch(&format!("{origin}/favicon.ico"), MAX_ICON_BYTES, Duration::from_secs(15), true).map_err(|e| e.to_string())?;
    let img = crate::imaging::decode_icon_limited(&bytes)?;
    let small = img.thumbnail(ICON_PX, ICON_PX).to_rgba8();
    if small.width() == 0 || small.height() == 0 {
        return Err("empty icon".into());
    }
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = small.save_with_format(&file, image::ImageFormat::Png);
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw()))
}

/// Puts `origin` in the helper's queue, starting the helper the first time.
fn request_icon(origin: &str) {
    let q = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        let spawned = std::thread::Builder::new().name("link-icons".into()).spawn(move || {
            // Sleeps in `recv` while nothing is asked; one request every 1.5 s at most.
            while let Ok(origin) = rx.recv() {
                let from_disk = crate::storage::data_dir().join("icons").join(cache_name(&origin)).exists();
                let r = std::panic::catch_unwind(|| fetch_icon(&origin)).unwrap_or_else(|_| Err("panic".into()));
                set_icon(&origin, r.map(Icon::Ready).unwrap_or(Icon::Failed));
                if !from_disk {
                    std::thread::sleep(Duration::from_millis(1500));
                }
            }
        });
        if spawned.is_err() {
            // No thread: every request below finds the channel closed and shows the letter tile.
            let (tx2, _) = mpsc::channel::<String>();
            return Mutex::new(tx2);
        }
        Mutex::new(tx)
    });
    let sent = q.lock().map(|tx| tx.send(origin.to_string()).is_ok()).unwrap_or(false);
    if !sent {
        set_icon(origin, Icon::Failed);
    }
}

/// After a graphics reset the textures are gone with the old device: ask for those icons again
/// (they come back from the disk cache, nothing is downloaded).
pub(super) fn reset_textures() {
    if let Ok(mut g) = ICONS.lock() {
        if let Some(map) = g.as_mut() {
            map.retain(|_, v| !matches!(v, Icon::Done));
        }
    }
}

/// The texture of a site's icon when there is one; asks for it the first time. UI thread.
fn icon_texture(ctx: &egui::Context, url: &str, waiting: &mut bool) -> Option<egui::TextureHandle> {
    let origin = origin_of(url)?;
    let id = egui::Id::new(("link-icon", origin.as_str()));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let mut ready = None;
    let mut ask = false;
    if let Ok(mut g) = ICONS.lock() {
        let map = g.get_or_insert_with(Default::default);
        match map.get(&origin) {
            None => {
                map.insert(origin.clone(), Icon::Pending);
                ask = true;
                *waiting = true;
            }
            Some(Icon::Pending) => *waiting = true,
            Some(Icon::Ready(_)) => {
                if let Some(Icon::Ready(img)) = map.insert(origin.clone(), Icon::Done) {
                    ready = Some(img);
                }
            }
            _ => {}
        }
    }
    if ask {
        request_icon(&origin);
    }
    let img = ready?;
    let tex = ctx.load_texture(format!("link-icon:{origin}"), img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

// ---- addresses dropped on the widget (src/droptarget.rs reads them out of the drag) ------------

/// A dragged text that is a web address. Unlike a typed one it must say http or https itself,
/// so ordinary dragged words never become links.
pub(crate) fn web_address(text: &str) -> Option<String> {
    let s = text.trim().trim_end_matches('\0').trim();
    let lower = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) || s.len() > MAX_URL {
        return None;
    }
    normalize_url(s)
}

/// The address in an Internet shortcut (.url) file.
pub(crate) fn url_in_shortcut(bytes: &[u8]) -> Option<String> {
    let text = match bytes.strip_prefix(&[0xFF, 0xFE]) {
        Some(wide) => String::from_utf16_lossy(&wide.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        None => String::from_utf8_lossy(bytes).into_owned(),
    };
    let mut inside = false;
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line.eq_ignore_ascii_case("[InternetShortcut]");
        } else if inside {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim().eq_ignore_ascii_case("URL") {
                    return web_address(value);
                }
            }
        }
    }
    None
}

/// Whether the list has no room for another link.
pub(crate) fn links_full(data: &Value) -> bool {
    data.get("items").and_then(|v| v.as_array()).is_some_and(|a| a.len() >= MAX_LINKS)
}

/// Adds dropped (name, address) pairs; ones already in the list are left out. True if any was added.
fn add_dropped(data: &mut Value, dropped: Vec<(String, String)>) -> bool {
    let mut added = false;
    for (name, url) in dropped {
        if links_full(data) || entries(data).iter().any(|e| e.1 == url) {
            continue;
        }
        let name: String = name.trim().chars().take(40).collect();
        let entry = json!({ "name": name, "url": url });
        match data.get_mut("items").and_then(|v| v.as_array_mut()) {
            Some(a) => a.push(entry),
            None => data["items"] = json!([entry]),
        }
        added = true;
    }
    added
}

fn icons_on(data: &Value) -> bool {
    data.get("icons").and_then(|v| v.as_bool()).unwrap_or(false)
}

fn entries(data: &Value) -> Vec<(String, String)> {
    data.get("items")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(|e| (e["name"].as_str().unwrap_or("").to_string(), e["url"].as_str().unwrap_or("").to_string())).collect())
        .unwrap_or_default()
}

impl DeskWidget for Links {
    fn needs_setup(&self) -> bool {
        true
    }

    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = text_scale(data);
        #[cfg(windows)]
        let changed = crate::droptarget::take_links(current_box(ui.ctx())).is_some_and(|dropped| add_dropped(data, dropped));
        #[cfg(not(windows))]
        let changed = false;
        let list = entries(data);
        if list.is_empty() {
            ui.add_space(10.0);
            ui.label(egui::RichText::new(t("No links yet. Add them in this widget's settings.")).size(13.0 * sc).color(crate::ink::soft()));
            return WidgetOutput { changed, repaint_after: None };
        }
        let accent = widget_accent(data, crate::app::accent());
        let icons = icons_on(data);
        // Some icon is still being downloaded: look again soon (the helper's wake-up alone does not
        // redraw a box that shows no input), until every icon is here or has failed.
        let mut waiting = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (name, url) in &list {
                let host = host_of(url);
                let ok = normalize_url(url).is_some();
                let h = 42.0 * sc.max(1.0);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::click());
                let hovered = resp.hovered();
                let p = ui.painter();
                if hovered {
                    p.rect_filled(rect, 8, crate::ink::row_hover());
                    if ok {
                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
                    }
                }
                // The tile.
                let ts = 28.0 * sc.max(1.0);
                let tile = egui::Rect::from_min_size(egui::pos2(rect.left() + 8.0, rect.center().y - ts / 2.0), egui::vec2(ts, ts));
                let col = if ok { tile_colour(&host) } else { Color32::from_gray(110) };
                let tex = if icons && ok { icon_texture(ui.ctx(), url, &mut waiting) } else { None };
                let p = ui.painter();
                if let Some(tex) = tex {
                    // The site's own icon on a light tile (many icons have see-through corners).
                    p.rect_filled(tile, 7, Color32::from_white_alpha(235));
                    p.image(tex.id(), tile.shrink(4.0 * sc.max(1.0)), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                } else {
                    p.rect_filled(tile, 7, col);
                    p.text(tile.center(), egui::Align2::CENTER_CENTER, tile_letter(name, url), egui::FontId::proportional(15.0 * sc), Color32::WHITE);
                }
                // Name and server.
                let x = tile.right() + 10.0;
                let w = (rect.right() - x - 22.0).max(20.0);
                let title = if name.trim().is_empty() { host.clone() } else { name.trim().to_string() };
                let mut job = egui::text::LayoutJob::simple_singleline(title, egui::FontId::proportional(14.0 * sc), if hovered { crate::ink::strong() } else { crate::ink::text() });
                job.wrap.max_width = w;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let g1 = ui.fonts(|f| f.layout_job(job));
                let mut job = egui::text::LayoutJob::simple_singleline(host, egui::FontId::proportional(11.5 * sc), crate::ink::faint());
                job.wrap.max_width = w;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let g2 = ui.fonts(|f| f.layout_job(job));
                let total = g1.size().y + g2.size().y;
                let y0 = rect.center().y - total / 2.0;
                let (y1, y2) = (y0, y0 + g1.size().y);
                let p = ui.painter();
                p.galley(egui::pos2(x, y1), g1, crate::ink::text());
                p.galley(egui::pos2(x, y2), g2, crate::ink::faint());
                // A small arrow on the right while hovered.
                if hovered && ok {
                    let c = egui::pos2(rect.right() - 14.0, rect.center().y);
                    let st = Stroke::new(1.6_f32, accent);
                    p.line_segment([c + egui::vec2(-3.0, -3.0), c + egui::vec2(3.0, 3.0)], st);
                    p.line_segment([c + egui::vec2(3.0, 3.0), c + egui::vec2(3.0, -2.0)], st);
                    p.line_segment([c + egui::vec2(3.0, 3.0), c + egui::vec2(-2.0, 3.0)], st);
                }
                if resp.clicked() && ok {
                    open_link(url);
                }
            }
        });
        WidgetOutput { changed, repaint_after: waiting.then(|| Duration::from_millis(700)) }
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        ui.label(egui::RichText::new(t("Links")).strong());
        ui.label(egui::RichText::new(t("A name and a web address for each. Clicking one opens it in your browser.")).weak());
        if !data.get("items").map(|v| v.is_array()).unwrap_or(false) {
            data["items"] = json!([]);
        }
        let mut remove: Option<usize> = None;
        let mut swap: Option<(usize, usize)> = None;
        let n = data["items"].as_array().map(|a| a.len()).unwrap_or(0);
        let list_id = ui.make_persistent_id("links-list");
        if let Some(arr) = data.get_mut("items").and_then(|v| v.as_array_mut()) {
            let moved = crate::reorder::rows(ui, list_id, arr.len(), |ui, i| {
                let e = &mut arr[i];
                let mut name = e["name"].as_str().unwrap_or("").to_string();
                let mut url = e["url"].as_str().unwrap_or("").to_string();
                let valid = url.trim().is_empty() || normalize_url(&url).is_some();
                let mut edited = false;
                edited |= ui.add(egui::TextEdit::singleline(&mut name).hint_text(t("Name")).desired_width(110.0)).changed();
                let mut field = egui::TextEdit::singleline(&mut url).hint_text("example.com").desired_width(180.0);
                if !valid {
                    field = field.text_color(Color32::from_rgb(235, 110, 90));
                }
                edited |= ui.add(field).changed();
                if ui.add_enabled(i > 0, egui::Button::new("↑").small()).clicked() {
                    swap = Some((i, i - 1));
                }
                if ui.add_enabled(i + 1 < n, egui::Button::new("↓").small()).clicked() {
                    swap = Some((i, i + 1));
                }
                if ui.small_button(t("Remove")).clicked() {
                    remove = Some(i);
                }
                if edited {
                    name.truncate(name.char_indices().nth(40).map(|x| x.0).unwrap_or(name.len()));
                    url.truncate(url.char_indices().nth(MAX_URL).map(|x| x.0).unwrap_or(url.len()));
                    *e = json!({ "name": name, "url": url });
                    changed = true;
                }
            });
            if let Some((from, to)) = moved {
                changed |= crate::model::move_item(arr, from, to);
            }
            if let Some((a, b)) = swap {
                if a < arr.len() && b < arr.len() {
                    arr.swap(a, b);
                    changed = true;
                }
            }
            if let Some(i) = remove {
                if i < arr.len() {
                    arr.remove(i);
                    changed = true;
                }
            }
            if arr.len() < MAX_LINKS && ui.button(t("Add a link")).clicked() {
                arr.push(json!({ "name": "", "url": "" }));
                changed = true;
            }
        }
        ui.separator();
        changed |= look_settings(ui, data, true);
        ui.separator();
        let mut on = icons_on(data);
        if ui.checkbox(&mut on, t("Fetch site icons")).changed() {
            data["icons"] = json!(on);
            changed = true;
        }
        ui.label(egui::RichText::new(t("Downloads each site's own icon once (from the site itself) and keeps it. Off: letter tiles, nothing is downloaded.")).weak());
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_is_completed_and_checked() {
        assert_eq!(normalize_url("example.com").as_deref(), Some("https://example.com"));
        assert_eq!(normalize_url("  http://a.b/x?y=1 ").as_deref(), Some("http://a.b/x?y=1"));
        assert_eq!(normalize_url("HTTPS://Mail.Google.com/mail").as_deref(), Some("HTTPS://Mail.Google.com/mail"));
        for bad in ["", "   ", "file:///c:/x.exe", "javascript:alert(1)", "ftp://x.y", "c:\\windows\\notepad.exe", "https://", "https:///x", "a b.com", "mailto:a@b.c", "https://a.b:x/", "https://[::1]/", "https://-a.com"] {
            assert!(normalize_url(bad).is_none(), "{bad} should be refused");
        }
    }

    #[test]
    fn host_and_letter() {
        assert_eq!(host_of("https://www.example.com/a/b?c"), "example.com");
        assert_eq!(host_of("example.org"), "example.org");
        assert_eq!(host_of("https://user@host.net:8080/x"), "host.net:8080"); // display only
        assert_eq!(tile_letter("  gmail", "x"), "G");
        assert_eq!(tile_letter("", "https://www.zeta.com"), "Z");
        assert_eq!(tile_letter("", ""), "·");
    }

    #[test]
    fn origin_and_cache_name() {
        assert_eq!(origin_of("Example.com/a?b").as_deref(), Some("https://example.com"));
        assert_eq!(origin_of("http://Host.net:8080/x").as_deref(), Some("http://host.net:8080"));
        assert!(origin_of("https://user@host.net/").is_none());
        assert!(origin_of("file:///c:/x").is_none());
        assert_eq!(cache_name("https://a.b:80"), "https___a.b_80.png");
        assert!(!cache_name("https://../..\\x").contains(['/', '\\', ':']));
    }

    #[test]
    fn dragged_text_must_be_a_web_address() {
        assert_eq!(web_address(" https://a.com/x\0").as_deref(), Some("https://a.com/x"));
        assert_eq!(web_address("HTTP://a.com").as_deref(), Some("HTTP://a.com"));
        for bad in ["a.com", "hello world", "https://a.com and more", "file:///c:/x", "ftp://a.com", "ñññññññññ"] {
            assert!(web_address(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn reads_internet_shortcuts() {
        let file = b"\xEF\xBB\xBF[InternetShortcut]\r\nIDList=\r\nURL=https://example.com/a?b=c\r\n";
        assert_eq!(url_in_shortcut(file).as_deref(), Some("https://example.com/a?b=c"));
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("[InternetShortcut]\nURL=http://b.org\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(url_in_shortcut(&wide).as_deref(), Some("http://b.org"));
        assert!(url_in_shortcut(b"[InternetShortcut]\nURL=file:///c:/x.exe\n").is_none());
        assert!(url_in_shortcut(b"[Other]\nURL=https://a.com\n").is_none());
    }

    #[test]
    fn dropped_links_are_added_once_and_only_while_there_is_room() {
        let mut data = json!({});
        let pair = |n: usize| (format!("n{n}"), format!("https://a{n}.com"));
        assert!(add_dropped(&mut data, vec![pair(1), pair(1)]));
        assert_eq!(entries(&data), [pair(1)]);
        assert!(!add_dropped(&mut data, vec![pair(1)]));
        add_dropped(&mut data, (2..50).map(pair).collect());
        assert_eq!(entries(&data).len(), MAX_LINKS);
        assert!(links_full(&data));
    }

    #[test]
    fn same_site_same_colour() {
        assert_eq!(tile_colour("a.com"), tile_colour("a.com"));
    }
}
