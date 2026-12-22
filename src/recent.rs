//! The "Recent files" widget's data: what the person opened lately, read from Windows' own Recent
//! folder (the `.lnk` shortcuts in `%APPDATA%\Microsoft\Windows\Recent`). Everything stays local.
//!
//! One long-lived helper thread does all the work (never the UI thread): it lists the folder,
//! reads each shortcut's recorded target once (cached by shortcut and modified time), and then
//! sleeps inside Windows' change notification for that folder. It only runs while a widget has
//! drawn lately (the face asks every time it is drawn, and redraws once a minute), and sleeps
//! without waking otherwise. The drawing itself is `recent_widget` in app.rs (it needs the icon
//! cache); the settings are below.

use crate::i18n::{t, tf};
use crate::widgets::{look_settings, DeskWidget, WidgetOutput};
use chrono::NaiveDateTime;
use egui::Ui;
use serde_json::{json, Value};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// One recently opened file or folder.
#[derive(Clone, Debug)]
pub struct Entry {
    /// What it points to now.
    pub path: String,
    /// Its name (with the extension).
    pub name: String,
    pub is_dir: bool,
    /// When it was opened (the shortcut's modified time), seconds since 1970.
    pub when: i64,
}

/// How many entries the helper keeps (the widget shows at most 30).
const KEEP: usize = 60;
/// The helper stops reading when no widget has drawn for this long.
const IDLE_AFTER: Duration = Duration::from_secs(150);

static LIST: Mutex<Option<Arc<Vec<Entry>>>> = Mutex::new(None);
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The current list (newest first); empty until the helper has read the folder.
pub fn entries() -> Arc<Vec<Entry>> {
    LIST.lock().ok().and_then(|g| g.clone()).unwrap_or_default()
}

/// A widget is being drawn: start the helper the first time, wake it if it was asleep.
pub fn ask() {
    use std::sync::atomic::Ordering;
    let was_idle = ASKED
        .lock()
        .map(|mut g| {
            let idle = g.map(|t| t.elapsed() >= IDLE_AFTER).unwrap_or(true);
            *g = Some(Instant::now());
            idle
        })
        .unwrap_or(false);
    if !STARTED.swap(true, Ordering::SeqCst) {
        #[cfg(windows)]
        if std::thread::Builder::new().name("recent-files".into()).spawn(helper).is_err() {
            STARTED.store(false, Ordering::SeqCst);
        }
        return;
    }
    if was_idle {
        if let Ok(mut w) = WAKE.0.lock() {
            *w = true;
            WAKE.1.notify_one();
        }
    }
}

fn wanted() -> bool {
    ASKED.lock().ok().and_then(|g| *g).map(|t| t.elapsed() < IDLE_AFTER).unwrap_or(false)
}

#[cfg(windows)]
fn recent_dir() -> Option<std::path::PathBuf> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::UI::Shell::{FOLDERID_Recent, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Recent, KF_FLAG_DEFAULT, HANDLE::default()) {
            let s = p.to_string().ok();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            if let Some(s) = s.filter(|s| !s.is_empty()) {
                return Some(s.into());
            }
        }
    }
    std::env::var_os("APPDATA").map(|a| std::path::PathBuf::from(a).join("Microsoft\\Windows\\Recent"))
}

/// Lists the folder and resolves the shortcuts (see the module text). `cache`: shortcut (lower
/// case) -> (modified, target).
#[cfg(windows)]
fn scan(dir: &std::path::Path, cache: &mut std::collections::HashMap<String, (i64, Option<crate::fileops::LinkTarget>)>) -> Vec<Entry> {
    let mut links: Vec<(i64, std::path::PathBuf)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.extension().map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
                continue;
            }
            let secs = e.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            links.push((secs, p));
        }
    }
    links.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out: Vec<Entry> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // Shortcuts no longer in the folder are forgotten.
    let alive: std::collections::HashSet<String> = links.iter().map(|(_, p)| p.to_string_lossy().to_lowercase()).collect();
    cache.retain(|k, _| alive.contains(k));
    for (secs, p) in links.into_iter().take(KEEP * 3) {
        if out.len() >= KEEP {
            break;
        }
        let key = p.to_string_lossy().to_lowercase();
        let target = match cache.get(&key) {
            Some((m, t)) if *m == secs => t.clone(),
            _ => {
                let t = crate::fileops::read_link(&p.to_string_lossy());
                cache.insert(key, (secs, t.clone()));
                t
            }
        };
        let Some(t) = target else { continue };
        // A network path is not touched to see whether it is still there.
        if !t.path.starts_with("\\\\") && !std::path::Path::new(&t.path).exists() {
            continue;
        }
        if !seen.insert(t.path.to_lowercase()) {
            continue;
        }
        let name = std::path::Path::new(&t.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| t.path.clone());
        out.push(Entry { path: t.path, name, is_dir: t.is_dir, when: secs });
    }
    out
}

#[cfg(windows)]
fn helper() {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::Storage::FileSystem::{
        FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE,
    };
    use windows::Win32::System::Threading::WaitForSingleObject;
    let _com = crate::fileops::ComGuard::new();
    let mut cache = std::collections::HashMap::new();
    let mut handle = None;
    let mut dirty = true;
    loop {
        if wanted() {
            let Some(dir) = recent_dir() else {
                // Nothing to read here: check again much later.
                std::thread::sleep(Duration::from_secs(60));
                continue;
            };
            if handle.is_none() {
                let filter = FILE_NOTIFY_CHANGE(FILE_NOTIFY_CHANGE_FILE_NAME.0 | FILE_NOTIFY_CHANGE_LAST_WRITE.0);
                handle = unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), windows::Win32::Foundation::BOOL(0), filter) }.ok().filter(|h| !h.is_invalid());
            }
            if dirty {
                let list = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan(&dir, &mut cache))).unwrap_or_default();
                if let Ok(mut g) = LIST.lock() {
                    *g = Some(Arc::new(list));
                }
                crate::runloop::wake_after(Duration::ZERO);
                dirty = false;
            }
            match handle {
                Some(h) => {
                    // Sleeps inside Windows until the folder changes (or 30 s pass, to notice that
                    // no widget is drawing any more).
                    if unsafe { WaitForSingleObject(h, 30_000) } == WAIT_OBJECT_0 {
                        // Opening several files in a row is read once, and at most every 3 s.
                        std::thread::sleep(Duration::from_secs(3));
                        unsafe {
                            let _ = FindNextChangeNotification(h);
                        }
                        dirty = true;
                    }
                }
                None => {
                    std::thread::sleep(Duration::from_secs(30));
                    dirty = true;
                }
            }
        } else {
            // Nobody draws: let go of the notification and sleep until asked again.
            if let Some(h) = handle.take() {
                unsafe {
                    let _ = FindCloseChangeNotification(h);
                }
            }
            dirty = true;
            let g = WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
            let mut g = WAKE.1.wait_while(g, |w| !*w).unwrap_or_else(|e| e.into_inner());
            *g = false;
        }
    }
}

/// How long ago something happened, in the steps people say it in.
#[derive(Debug, PartialEq, Eq)]
pub enum Ago {
    JustNow,
    Minutes(i64),
    Hours(i64),
    Yesterday,
    Days(i64),
    /// A week or more: shown as a date.
    Date,
}

pub fn ago(now: NaiveDateTime, then: NaiveDateTime) -> Ago {
    let mins = (now - then).num_minutes();
    if mins < 1 {
        return Ago::JustNow;
    }
    if mins < 60 {
        return Ago::Minutes(mins);
    }
    let days = (now.date() - then.date()).num_days();
    match days {
        d if d <= 0 => Ago::Hours(mins / 60),
        1 => Ago::Yesterday,
        d if d < 7 => Ago::Days(d),
        _ => Ago::Date,
    }
}

/// The faint "when" text of a row.
pub fn when_text(when: i64, now: chrono::DateTime<chrono::Local>) -> String {
    let Some(then) = chrono::DateTime::from_timestamp(when, 0).map(|d| d.with_timezone(&chrono::Local)) else { return String::new() };
    match ago(now.naive_local(), then.naive_local()) {
        Ago::JustNow => t("Just now").to_string(),
        Ago::Minutes(m) => tf("{} min ago", &[&m]),
        Ago::Hours(h) => tf("{} h ago", &[&h]),
        Ago::Yesterday => t("Yesterday").to_string(),
        Ago::Days(d) => tf("{} days ago", &[&d]),
        Ago::Date => crate::i18n::short_date(then.date_naive()),
    }
}

/// How many rows the widget shows (setting, 5..30).
pub fn row_count(data: &Value) -> usize {
    data.get("count").and_then(|v| v.as_u64()).map(|v| v.clamp(5, 30) as usize).unwrap_or(10)
}

pub fn include_folders(data: &Value) -> bool {
    data.get("folders").and_then(|v| v.as_bool()).unwrap_or(true)
}

/// Which types of file the widget shows (saved as `types`; missing = all).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Types {
    All,
    Documents,
    Pictures,
    Media,
    Other,
}

impl Types {
    const SAVED: [(Types, &'static str); 4] = [(Types::Documents, "documents"), (Types::Pictures, "pictures"), (Types::Media, "media"), (Types::Other, "other")];

    pub fn of(data: &Value) -> Types {
        let saved = data.get("types").and_then(|v| v.as_str()).unwrap_or("");
        Types::SAVED.iter().find(|s| s.1 == saved).map(|s| s.0).unwrap_or(Types::All)
    }

    fn saved(self) -> &'static str {
        Types::SAVED.iter().find(|s| s.0 == self).map(|s| s.1).unwrap_or("all")
    }

    /// The type of a file by its name's ending (never `All`).
    fn of_file(name: &str) -> Types {
        let ext = std::path::Path::new(name).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        const MEDIA: [&str; 20] = ["mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma", "aiff", "mid", "mp4", "mkv", "avi", "mov", "wmv", "webm", "m4v", "mpg", "mpeg", "flv"];
        if MEDIA.contains(&ext.as_str()) {
            return Types::Media;
        }
        match crate::model::Category::of(&ext, false) {
            crate::model::Category::Files => Types::Documents,
            crate::model::Category::Pictures => Types::Pictures,
            _ => Types::Other,
        }
    }
}

/// Whether an entry is listed. Folders have no file type: they show only with all types, when
/// "Include folders" is on.
pub fn listed(name: &str, is_dir: bool, types: Types, folders: bool) -> bool {
    if is_dir {
        folders && types == Types::All
    } else {
        types == Types::All || Types::of_file(name) == types
    }
}

/// The widget in the registry: its face is drawn by `recent_widget` in app.rs.
pub struct Recent;

impl DeskWidget for Recent {
    fn ui(&self, _ui: &mut Ui, _data: &mut Value) -> WidgetOutput {
        WidgetOutput::default()
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        let mut n = row_count(data) as u32;
        ui.horizontal(|ui| {
            ui.label(t("Rows to show"));
            if ui.add(egui::DragValue::new(&mut n).range(5..=30)).changed() {
                data["count"] = json!(n);
                changed = true;
            }
        });
        ui.label(t("Types to show"));
        let mut types = Types::of(data);
        let mut picked = false;
        ui.horizontal_wrapped(|ui| {
            for (v, label) in [(Types::All, t("All types")), (Types::Documents, t("Documents")), (Types::Pictures, t("Pictures")), (Types::Media, t("Music and video")), (Types::Other, t("Other"))] {
                picked |= ui.radio_value(&mut types, v, label).changed();
            }
        });
        if picked {
            data["types"] = json!(types.saved());
            changed = true;
        }
        let mut folders = include_folders(data);
        if ui.add_enabled(types == Types::All, egui::Checkbox::new(&mut folders, t("Include folders"))).changed() {
            data["folders"] = json!(folders);
            changed = true;
        }
        ui.label(egui::RichText::new(t("Ctrl + click a file to open its folder with the file selected.")).weak());
        ui.separator();
        changed |= look_settings(ui, data, false);
        ui.separator();
        ui.label(egui::RichText::new(t("Read from Windows' own list of recent files. Nothing leaves this PC.")).weak());
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn ago_steps() {
        let now = at(10, 15, 0);
        assert_eq!(ago(now, now), Ago::JustNow);
        assert_eq!(ago(now, at(10, 14, 55)), Ago::Minutes(5));
        assert_eq!(ago(now, at(10, 9, 0)), Ago::Hours(6));
        assert_eq!(ago(now, at(9, 23, 50)), Ago::Yesterday);
        assert_eq!(ago(now, at(7, 8, 0)), Ago::Days(3));
        assert_eq!(ago(now, at(2, 8, 0)), Ago::Date);
        // Just after midnight: 40 minutes ago is still "minutes", an hour+ ago yesterday is Yesterday.
        assert_eq!(ago(at(10, 0, 40), at(9, 23, 59)), Ago::Minutes(41));
        assert_eq!(ago(at(10, 1, 40), at(9, 23, 0)), Ago::Yesterday);
    }

    #[test]
    fn types_filter_the_list() {
        assert_eq!(Types::of(&json!({})), Types::All);
        assert_eq!(Types::of(&json!({"types": "media"})), Types::Media);
        assert_eq!(Types::of(&json!({"types": "nonsense"})), Types::All);
        assert!(listed("Report.PDF", false, Types::Documents, true));
        assert!(!listed("photo.jpg", false, Types::Documents, true));
        assert!(listed("photo.jpg", false, Types::Pictures, true));
        assert!(listed("song.FLAC", false, Types::Media, true));
        assert!(listed("setup.exe", false, Types::Other, true));
        assert!(listed("no ending", false, Types::Other, true));
        assert!(!listed("clip.mp4", false, Types::Other, true));
        assert!(listed("Holidays", true, Types::All, true));
        assert!(!listed("Holidays", true, Types::All, false));
        assert!(!listed("Holidays", true, Types::Documents, true));
    }

    #[test]
    fn settings_are_clamped() {
        assert_eq!(row_count(&json!({})), 10);
        assert_eq!(row_count(&json!({"count": 2})), 5);
        assert_eq!(row_count(&json!({"count": 99})), 30);
        assert!(include_folders(&json!({})));
        assert!(!include_folders(&json!({"folders": false})));
    }
}
