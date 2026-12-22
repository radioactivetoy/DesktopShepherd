//! Saving and loading the layout safely: atomic writes (a crash mid-save never leaves a broken
//! file), dated backups (like the original's layout backups), and fallback to the newest good
//! backup when the main file is damaged.

use crate::model::Layout;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

const MAX_BACKUPS: usize = 10;

pub fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        // Portable copy: a "portable.txt" next to the program keeps everything in "data" beside it.
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
            if dir.join("portable.txt").exists() {
                return dir.join("data");
            }
        }
        let base = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
        let dir = base.join("DesktopShepherd");
        // The program used to be called DeskBoxes: bring its folder (layout, backups, log)
        // over the first time.
        let old = base.join("DeskBoxes");
        if !dir.exists() && old.is_dir() && fs::rename(&old, &dir).is_err() {
            // Something holds a file open: copy instead (the old folder stays as it is). Copied to
            // a temporary name first, so a half-finished copy is never taken for the real folder.
            let tmp = base.join("DesktopShepherd.copying");
            let _ = fs::remove_dir_all(&tmp);
            if copy_dir(&old, &tmp).is_ok() {
                let _ = fs::rename(&tmp, &dir);
            } else {
                let _ = fs::remove_dir_all(&tmp);
            }
        }
        dir
    })
    .clone()
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)?.flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()))?;
        } else {
            fs::copy(&p, to.join(e.file_name()))?;
        }
    }
    Ok(())
}

fn layout_path() -> PathBuf {
    data_dir().join("layout.json")
}

fn backup_dir() -> PathBuf {
    data_dir().join("backups")
}

pub fn log_line(msg: &str) {
    // Tests must never write to the person's real log.
    if cfg!(test) {
        return;
    }
    let dir = data_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("log.txt");
    // Keep the log small; the full old log is kept as log.old.txt.
    if fs::metadata(&path).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let old = dir.join("log.old.txt");
        // On Windows rename fails if the target exists, so remove it first.
        let _ = fs::remove_file(&old);
        let _ = fs::rename(&path, &old);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
    }
}

fn parse(text: &str) -> Option<Layout> {
    let mut l = serde_json::from_str::<Layout>(text).ok()?;
    l.fold_acrylic();
    Some(l)
}

/// Loads the layout; `None` means first run (nothing saved yet and no backup).
pub fn load() -> Option<Layout> {
    if let Ok(text) = fs::read_to_string(layout_path()) {
        if let Some(l) = parse(&text) {
            return Some(l);
        }
        log_line("layout.json was damaged; trying backups");
    }
    let backups = list_backups().into_iter().map(|p| {
        let t = fs::metadata(&p).and_then(|m| m.modified()).ok();
        (p, t)
    });
    for b in backup_order(backups.collect()) {
        if let Ok(text) = fs::read_to_string(&b) {
            if let Some(l) = parse(&text) {
                log_line(&format!("restored layout from {}", b.display()));
                return Some(l);
            }
        }
    }
    None
}

/// The order in which backups are tried when the layout can't be used: the program's own dated
/// ones, newest first; then every other file (snapshots, hand-named copies), last changed first.
/// Names alone would try an old `snapshot-…` before yesterday's `layout-…`.
fn backup_order(mut v: Vec<(PathBuf, Option<std::time::SystemTime>)>) -> Vec<PathBuf> {
    v.sort_by(|(a, at), (b, bt)| match (is_auto_backup(a), is_auto_backup(b)) {
        (true, true) => b.cmp(a),
        (false, false) => bt.cmp(at).then_with(|| b.cmp(a)),
        (a_auto, b_auto) => b_auto.cmp(&a_auto),
    });
    v.into_iter().map(|(p, _)| p).collect()
}

pub fn list_backups() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(backup_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// A snapshot the person named: `snapshot-<name>.json` (never trimmed; saving the same name again
/// replaces it).
pub fn is_snapshot(p: &std::path::Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("snapshot-") && n.ends_with(".json"))
}

/// The name of a snapshot file, for showing.
pub fn snapshot_name(p: &std::path::Path) -> String {
    p.file_stem().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("snapshot-")).unwrap_or_default().to_string()
}

/// Most snapshots kept; a new name beyond this is refused (saving an existing name still works).
pub const MAX_SNAPSHOTS: usize = 30;

/// Saves the layout under a name the person typed. Only letters, digits, spaces, `-` and `_` are
/// kept in the file name. False when nothing could be written or there are too many.
pub fn save_snapshot(layout: &Layout, name: &str) -> bool {
    let clean: String = name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        return false;
    }
    let dir = backup_dir();
    let file = dir.join(format!("snapshot-{}.json", &clean.chars().take(40).collect::<String>()));
    if !file.exists() && list_backups().iter().filter(|p| is_snapshot(p)).count() >= MAX_SNAPSHOTS {
        return false;
    }
    let Ok(text) = serde_json::to_string_pretty(layout) else { return false };
    fs::create_dir_all(&dir).is_ok() && write_atomic(&file, text.as_bytes()).is_ok()
}

/// Deletes a named snapshot (only files that are snapshots).
pub fn delete_snapshot(p: &std::path::Path) -> bool {
    is_snapshot(p) && fs::remove_file(p).is_ok()
}

/// A backup the program made itself: `layout-YYYYMMDDHHMMSS.json`. Files the person named by
/// hand (they sort after these) are never counted, compared or trimmed.
fn is_auto_backup(p: &std::path::Path) -> bool {
    let Some(name) = p.file_name().and_then(|n| n.to_str()) else { return false };
    name.strip_prefix("layout-").and_then(|r| r.strip_suffix(".json")).map(|d| d.len() == 14 && d.bytes().all(|b| b.is_ascii_digit())).unwrap_or(false)
}

pub fn load_backup(path: &PathBuf) -> Option<Layout> {
    fs::read_to_string(path).ok().and_then(|t| parse(&t))
}

/// Writes any file the same safe way: a temporary file next to it (`<name>.tmp`, never taken for
/// a backup), flushed to disk, then renamed over the target, so a crash mid-write never leaves a
/// cut-off copy.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let r = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// Writes the layout atomically: temp file, flush to disk, then replace.
pub fn save(layout: &Layout) -> std::io::Result<()> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    let text = serde_json::to_string_pretty(layout).map_err(std::io::Error::other)?;
    let tmp = dir.join("layout.json.tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, layout_path())?;
    Ok(())
}

/// Keeps a dated copy of the current layout (once per start, only if it changed since the last
/// backup) and trims old ones.
pub fn backup_now(layout: &Layout) {
    let Ok(text) = serde_json::to_string_pretty(layout) else { return };
    let dir = backup_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let backups: Vec<PathBuf> = list_backups().into_iter().filter(|p| is_auto_backup(p)).collect();
    if let Some(last) = backups.last() {
        if fs::read_to_string(last).map(|t| t == text).unwrap_or(false) {
            return;
        }
    }
    let name = format!("layout-{}.json", chrono::Local::now().format("%Y%m%d%H%M%S"));
    let _ = write_atomic(&dir.join(name), text.as_bytes());
    let backups: Vec<PathBuf> = list_backups().into_iter().filter(|p| is_auto_backup(p)).collect();
    if backups.len() > MAX_BACKUPS {
        for old in &backups[..backups.len() - MAX_BACKUPS] {
            let _ = fs::remove_file(old);
        }
    }
}

// ---- Sync between PCs through OneDrive ------------------------------------------------------
//
// With "Keep my boxes in OneDrive" on, every save also writes OneDrive\DesktopShepherd\layout.json
// (only when its contents differ, so two PCs never bounce the same file back and forth), and a
// newer file written by another PC is loaded (the current layout is backed up first).

/// OneDrive\DesktopShepherd\layout.json, if OneDrive is set up on this PC.
pub fn sync_path() -> Option<PathBuf> {
    let base = std::env::var_os("OneDrive").or_else(|| std::env::var_os("OneDriveConsumer"))?;
    let base = PathBuf::from(base);
    base.is_dir().then(|| base.join("DesktopShepherd").join("layout.json"))
}

/// Writes the layout to the sync file if it differs. Returns the file's time after writing (or the
/// current one if nothing changed).
pub fn write_sync(layout: &Layout) -> Option<std::time::SystemTime> {
    let path = sync_path()?;
    // Agenda links (possibly secret calendar addresses) are not copied to OneDrive.
    let text = serde_json::to_string_pretty(&layout.for_sync()).ok()?;
    if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let dir = path.parent()?;
        fs::create_dir_all(dir).ok()?;
        let tmp = dir.join("layout.json.tmp");
        fs::write(&tmp, text.as_bytes()).ok()?;
        fs::rename(&tmp, &path).ok()?;
    }
    fs::metadata(&path).and_then(|m| m.modified()).ok()
}

/// The sync file's time, if it exists.
pub fn sync_modified() -> Option<std::time::SystemTime> {
    fs::metadata(sync_path()?).and_then(|m| m.modified()).ok()
}

/// When this PC's own layout file was last saved, if it exists.
pub fn layout_modified() -> Option<std::time::SystemTime> {
    fs::metadata(layout_path()).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod backup_name_tests {
    use super::is_auto_backup;
    use std::path::Path;

    #[test]
    fn only_the_programs_own_dated_files_count() {
        assert!(is_auto_backup(Path::new("layout-20261211013000.json")));
        assert!(!is_auto_backup(Path::new("layout-before-tabs.json")));
        assert!(!is_auto_backup(Path::new("layout-2026121101300.json")));
        assert!(!is_auto_backup(Path::new("mine.json")));
    }
}

#[cfg(test)]
mod backup_order_tests {
    use super::backup_order;
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn dated_backups_come_first_then_the_rest_by_time() {
        let at = |s: u64| Some(UNIX_EPOCH + Duration::from_secs(s));
        let f = |n: &str, t: u64| (PathBuf::from(n), at(t));
        let got = backup_order(vec![
            f("layout-20261201000000.json", 900),
            f("snapshot-work.json", 500),
            f("layout-20261220000000.json", 100),
            f("mine.json", 700),
            f("snapshot-old.json", 200),
        ]);
        let want = ["layout-20261220000000.json", "layout-20261201000000.json", "mine.json", "snapshot-work.json", "snapshot-old.json"];
        assert_eq!(got, want.map(PathBuf::from));
    }
}

#[cfg(test)]
mod write_atomic_tests {
    use super::write_atomic;

    #[test]
    fn replaces_the_file_and_leaves_no_temporary_one() {
        let dir = std::env::temp_dir().join(format!("DesktopShepherd-atomic-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("test folder");
        let file = dir.join("copy.json");
        write_atomic(&file, b"one").expect("first write");
        write_atomic(&file, b"two").expect("second write");
        assert_eq!(std::fs::read(&file).expect("read back"), b"two");
        assert!(!dir.join("copy.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
