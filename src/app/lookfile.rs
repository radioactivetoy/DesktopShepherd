//! A box look as a small file to share: Personalize > Looks saves one and loads one. The file holds
//! only look options (never a path, a name, the box's contents or anything else personal), and a
//! loaded file is treated as untrusted.

use super::sanitize;
use crate::model::{Fence, Layout};
use serde_json::{Map, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const EXTENSION: &str = "desktopshepherd-look";
const TYPE_MARK: &str = "desktopshepherd-look";
const VERSION: u64 = 1;
/// A look is a few kilobytes: anything bigger is not one.
const MAX_BYTES: usize = 64 * 1024;
/// Longest name a look gets from its file's name, in characters.
const MAX_NAME: usize = 40;

/// The options a look file holds: what `Fence::copy_look_from` takes over, without the picture's path
/// (`bg_image`) and the old acrylic switch (`wall_blur`). A test checks that every look option of the
/// Personalize pages is here.
const LOOK_KEYS: &[&str] = &[
    "color", "alpha", "wallpaper_tint", "wallpaper_border", "blur", "frost", "frost_blur", "frost_colour", "border_color", "border_width", "corner", "text_color", "text_shadow", "font",
    "title_size", "caption_size", "show_captions", "icon_size", "icon_spacing", "title_pos", "tab_pos", "overflow", "shadow", "shadow_size", "shadow_strength", "shadow_from", "shadow_color",
    "shadow_dir", "raised", "header_style", "title_align", "title_icon", "title_color", "title_weight", "show_count", "title_on_hover", "title_hover_pill", "title_caps", "gradient", "texture",
    "texture_strength", "hover_lift", "accent_border", "name_backing", "hover_zoom", "calm_icons", "bg_dim", "bg_blur", "hover_glow", "mouse_light", "inner_glow", "inner_glow_color",
    "inner_glow_size", "inner_glow_strength", "tab_style", "group_dots", "tabs_in_title", "tab_icons", "side_tabs", "tab_align", "border_style", "square_corners", "night_dim", "text_mode",
    "item_hover", "sel_color", "caption_lines", "name_alpha", "blur_bright", "blur_gray", "border_gradient", "caption_pos", "name_color", "border_hover_color", "icon_tint", "icon_tint_color",
];

/// Why a look could not be saved or loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Problem {
    NotSaved,
    Unreadable,
    NotALook,
}

/// What the file window came back with.
pub(super) enum Done {
    /// The look read from the file `name`, asked for in box `box_id`'s Looks page.
    Loaded { box_id: u64, name: String, look: Box<Fence> },
    Failed(Problem),
}

/// The title symbol as the Personalize window would accept it.
fn short_symbol(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && !c.is_control()).take(8).collect()
}

/// The file's text for the look of `f`.
pub(super) fn look_to_file(f: &Fence) -> Option<String> {
    let Ok(Value::Object(mut all)) = serde_json::to_value(f) else { return None };
    let mut look = Map::new();
    for key in LOOK_KEYS {
        if let Some(v) = all.remove(*key) {
            look.insert(key.to_string(), v);
        }
    }
    look.insert("title_icon".into(), short_symbol(&f.title_icon).into());
    serde_json::to_string_pretty(&serde_json::json!({ "type": TYPE_MARK, "version": VERSION, "look": look })).ok()
}

/// The look in a file's bytes. Unknown entries are ignored, an entry of the wrong kind keeps the
/// usual value, numbers are held to their ranges as in a saved layout, and a font is taken only if
/// it is in `fonts` (the ones on this PC).
pub(super) fn look_from_file(bytes: &[u8], fonts: &[&str]) -> Result<Fence, Problem> {
    if bytes.len() > MAX_BYTES {
        return Err(Problem::NotALook);
    }
    // (Notepad may put a byte order mark first.)
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let file: Value = serde_json::from_slice(bytes).map_err(|_| Problem::NotALook)?;
    if file["type"].as_str() != Some(TYPE_MARK) || file["version"].as_u64() != Some(VERSION) {
        return Err(Problem::NotALook);
    }
    let Some(look) = file["look"].as_object() else { return Err(Problem::NotALook) };
    let Ok(Value::Object(mut all)) = serde_json::to_value(Fence::default()) else { return Err(Problem::NotALook) };
    for key in LOOK_KEYS {
        let Some(v) = look.get(*key) else { continue };
        let old = all.insert(key.to_string(), v.clone());
        if serde_json::from_value::<Fence>(Value::Object(all.clone())).is_err() {
            match old {
                Some(old) => all.insert(key.to_string(), old),
                None => all.remove(*key),
            };
        }
    }
    let f: Fence = serde_json::from_value(Value::Object(all)).map_err(|_| Problem::NotALook)?;
    let mut l = Layout { version: 4, fences: vec![f], ..Layout::default() };
    sanitize(&mut l);
    let Some(mut f) = l.fences.pop() else { return Err(Problem::NotALook) };
    clamp_look(&mut f);
    if !fonts.contains(&f.font.as_str()) {
        f.font.clear();
    }
    Ok(f)
}

/// The options `sanitize` leaves alone, held to what the Personalize window offers.
fn clamp_look(f: &mut Fence) {
    f.blur = f.blur.min(crate::model::MAX_BLUR);
    f.frost_blur = f.frost_blur.min(crate::model::MAX_FROST_BLUR);
    f.frost_colour = f.frost_colour.min(200);
    f.texture_strength = f.texture_strength.min(100);
    if let Some(g) = f.gradient.as_mut() {
        g.angle = g.angle.min(2);
    }
    f.title_icon = short_symbol(&f.title_icon);
    f.overflow = f.overflow.min(1);
    f.header_style = f.header_style.min(2);
    f.title_align = f.title_align.min(2);
    f.title_weight = f.title_weight.min(2);
    f.accent_border = f.accent_border.min(2);
    f.tab_style = f.tab_style.min(2);
    f.side_tabs = f.side_tabs.min(2);
    f.tab_align = f.tab_align.min(1);
    f.item_hover = f.item_hover.min(3);
    f.text_mode = f.text_mode.min(2);
    f.caption_pos = f.caption_pos.min(1);
    f.caption_lines = f.caption_lines.clamp(1, 3);
    f.name_alpha = f.name_alpha.clamp(20, 100);
    f.blur_bright = f.blur_bright.clamp(-100, 100);
    f.blur_gray = f.blur_gray.min(100);
}

/// A name for a loaded look: the file's name, cut to a sensible length (`fallback` when nothing is
/// left), with " (2)", " (3)"... while another look already has it.
pub(super) fn unique_look_name(stem: &str, fallback: &str, taken: &[String]) -> String {
    let clean: String = stem.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    let base = if clean.trim().is_empty() { fallback } else { clean.trim() };
    let free = |n: &str| !taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    if free(base) {
        return base.to_string();
    }
    // (`taken` is finite, so one of these is free.)
    (2..taken.len() + 3).map(|n| format!("{base} ({n})")).find(|n| free(n)).unwrap_or_else(|| base.to_string())
}

static PICKING: AtomicBool = AtomicBool::new(false);
static DONE: Mutex<Option<Done>> = Mutex::new(None);

/// A file window for a look is open.
pub(super) fn picking() -> bool {
    PICKING.load(Ordering::SeqCst)
}

/// What the last file window came back with, once.
pub(super) fn take() -> Option<Done> {
    DONE.lock().ok()?.take()
}

/// Runs `job` (which waits for the person) on its own thread, one file window at a time.
fn on_own_thread(job: impl FnOnce() -> Option<Done> + Send + 'static) {
    if PICKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new().name("look-file".into()).spawn(move || {
        if let (Some(done), Ok(mut slot)) = (job(), DONE.lock()) {
            *slot = Some(done);
        }
        PICKING.store(false, Ordering::SeqCst);
        #[cfg(windows)]
        crate::runloop::wake_after(std::time::Duration::ZERO);
    });
    if spawned.is_err() {
        PICKING.store(false, Ordering::SeqCst);
    }
}

/// Windows' file window for a look file.
fn pick(save: bool, title: &str, name: &str) -> Option<String> {
    let kind = crate::i18n::t("DesktopShepherd look (*.desktopshepherd-look)");
    crate::desktop::pick_file_of(save, title, name, kind, &format!("*.{EXTENSION}"), EXTENSION)
}

/// Asks where to, and writes the look of `f` there.
pub(super) fn start_save(f: &Fence) {
    let Some(text) = look_to_file(f) else { return };
    on_own_thread(move || {
        let path = pick(true, crate::i18n::t("Save look to a file…"), &format!("{}.{EXTENSION}", crate::i18n::t("Look")))?;
        match crate::storage::write_atomic(std::path::Path::new(&path), text.as_bytes()) {
            Ok(()) => None,
            Err(e) => {
                crate::storage::log_line(&format!("save look failed: {e}"));
                Some(Done::Failed(Problem::NotSaved))
            }
        }
    });
}

/// Asks for a look file and reads it, for the Looks page of box `box_id`.
pub(super) fn start_load(box_id: u64) {
    on_own_thread(move || {
        let path = pick(false, crate::i18n::t("Load a look from a file…"), "")?;
        let path = std::path::Path::new(&path);
        let mut bytes = Vec::new();
        // One byte over the limit is enough to know it is too big.
        if let Err(e) = std::fs::File::open(path).and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)) {
            crate::storage::log_line(&format!("load look failed: {e}"));
            return Some(Done::Failed(Problem::Unreadable));
        }
        let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        Some(match look_from_file(&bytes, crate::fence_view::installed_fonts()) {
            Ok(look) => Done::Loaded { box_id, name, look: Box::new(look) },
            Err(p) => Done::Failed(p),
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Gradient, Tab, TitlePos, WidgetConfig};

    fn file_with(look: Value) -> Vec<u8> {
        serde_json::json!({ "type": TYPE_MARK, "version": 1, "look": look }).to_string().into_bytes()
    }

    #[test]
    fn a_saved_look_holds_nothing_personal() {
        let secret = "SECRET-d81a";
        let f = Fence {
            id: 77,
            name: secret.into(),
            tabs: vec![Tab { name: secret.into(), items: vec![secret.into()] }],
            folder: Some(secret.into()),
            smart: Some(crate::model::SmartSpec { root: secret.into(), depth: 2 }),
            browse: Some(secret.into()),
            monitor_name: secret.into(),
            widget: Some(WidgetConfig { kind: "note".into(), data: serde_json::json!({ "text": secret }) }),
            categories: Some(vec![crate::model::CategoryRule { name: secret.into(), ..Default::default() }]),
            bg_image: Some(secret.into()),
            day_look: Some(Box::new(Fence { bg_image: Some(secret.into()), ..Fence::default() })),
            ..Fence::default()
        };
        let text = look_to_file(&f).expect("written");
        assert!(!text.contains(secret), "{text}");
        let v: Value = serde_json::from_str(&text).expect("json");
        let look = v["look"].as_object().expect("look");
        assert!(look.keys().all(|k| LOOK_KEYS.contains(&k.as_str())));
        assert_eq!(look.len(), LOOK_KEYS.len(), "every listed option is one of Fence's");
    }

    #[test]
    fn every_look_option_of_the_pages_goes_in_the_file() {
        // Not part of a saved look (`copy_look_from` leaves them), and the picture's path.
        let not_carried = ["bg_image", "view", "group_by", "previews", "no_widget_icon"];
        for (_, main, more) in super::super::personalize::PAGE_FIELDS {
            for key in main.iter().chain(more.iter()) {
                assert!(LOOK_KEYS.contains(key) || not_carried.contains(key), "{key} is missing from LOOK_KEYS");
            }
        }
    }

    #[test]
    fn a_look_comes_back_as_it_was_saved() {
        let f = Fence {
            color: [1, 2, 3],
            alpha: 200,
            title_pos: TitlePos::Bottom,
            shadow: true,
            shadow_size: 180,
            gradient: Some(Gradient { color2: [9, 8, 7], alpha2: 50, angle: 2, wallpaper: false }),
            title_color: Some([4, 5, 6]),
            night_dim: 30,
            border_hover_color: Some([1, 1, 1, 1]),
            ..Fence::default()
        };
        let back = look_from_file(look_to_file(&f).expect("written").as_bytes(), &[]).expect("read");
        let mut want = Fence::default();
        want.copy_look_from(&f);
        let mut got = Fence::default();
        got.copy_look_from(&back);
        assert_eq!(serde_json::to_value(&got).ok(), serde_json::to_value(&want).ok());
    }

    #[test]
    fn a_strange_file_is_held_to_the_rules() {
        let bytes = file_with(serde_json::json!({
            "corner": 900.0, "shadow_size": 60000, "shadow_from": 9, "border_style": 77, "blur": 255, "caption_lines": 0,
            "alpha": "lots", "color": [1, 2], "font": "C:\\evil.ttf", "title_icon": "a b c d e f g h i j", "name_alpha": 0,
            "bg_image": "C:\\Users\\me\\x.png", "name": "x", "folder": "C:\\", "tabs": [], "brand_new_option": true
        }));
        let f = look_from_file(&bytes, &["Segoe UI"]).expect("read");
        assert_eq!(f.corner, 40.0);
        assert_eq!((f.shadow_size, f.shadow_from, f.border_style), (400, 0, 4));
        assert_eq!((f.blur, f.caption_lines, f.name_alpha), (crate::model::MAX_BLUR, 1, 20));
        assert_eq!((f.alpha, f.color), (Fence::default().alpha, Fence::default().color));
        assert_eq!(f.title_icon, "abcdefgh");
        assert!(f.font.is_empty() && f.bg_image.is_none() && f.folder.is_none());
    }

    #[test]
    fn only_look_files_are_read() {
        let no = |b: &[u8]| assert_eq!(look_from_file(b, &[]).err(), Some(Problem::NotALook));
        no(b"");
        no(b"not json");
        no(b"{}");
        no(br#"{"type":"something","version":1,"look":{}}"#);
        no(br#"{"type":"desktopshepherd-look","version":2,"look":{}}"#);
        no(br#"{"type":"desktopshepherd-look","version":1,"look":[]}"#);
        let mut big = file_with(serde_json::json!({}));
        big.resize(MAX_BYTES + 1, b' ');
        no(&big);
        big.truncate(MAX_BYTES);
        assert!(look_from_file(&big, &[]).is_ok());
    }

    #[test]
    fn loaded_looks_get_a_name_of_their_own() {
        let taken: Vec<String> = ["Glass", "Mine", "mine (2)"].iter().map(|s| s.to_string()).collect();
        assert_eq!(unique_look_name("Blue", "Look", &taken), "Blue");
        assert_eq!(unique_look_name("MINE", "Look", &taken), "MINE (3)");
        assert_eq!(unique_look_name("  ", "Look", &taken), "Look");
        assert_eq!(unique_look_name(&"x".repeat(100), "Look", &taken).len(), MAX_NAME);
    }
}
