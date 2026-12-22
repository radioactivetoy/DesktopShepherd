//! What the "Backup and sync" page shows of each saved layout: when it was made, how many boxes
//! and items it holds, and a small drawing of the boxes on their monitors. The files (large when
//! boxes hold drawings) are read by a short-lived helper when the page opens, and kept by path and
//! time; nothing is read while drawing.

use super::*;
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use std::path::Path;
use std::time::SystemTime;

/// Boxes per monitor, as fractions of the monitor: left, top, width, height.
type Monitors = Vec<Vec<[f32; 4]>>;
/// A monitor while its boxes are gathered: (lowest role, device name) and their rectangles.
type Gathered = ((usize, String), Vec<[f32; 4]>);

pub(super) struct Summary {
    boxes: usize,
    items: usize,
    monitors: Monitors,
}

#[derive(Clone)]
pub(super) struct Entry {
    /// The file's own time of change: with the path, what says it must be read again.
    changed: Option<SystemTime>,
    /// None: it can't be read, so it can't be restored.
    summary: Option<Arc<Summary>>,
}

struct State {
    files: Option<HashMap<PathBuf, Entry>>,
    /// The list of files last looked at (hashed); None = look again.
    seen: Option<u64>,
    busy: bool,
}

static STATE: Mutex<State> = Mutex::new(State { files: None, seen: None, busy: false });

/// The page is not on screen (or a file was just saved): the next look checks the files again.
pub(super) fn forget() {
    if let Ok(mut s) = STATE.lock() {
        s.seen = None;
    }
}

/// Called while the page is drawn: starts the helper if the list of files is new. Returns true
/// while it is still reading.
pub(super) fn look(paths: &[PathBuf]) -> bool {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    paths.hash(&mut h);
    let key = h.finish();
    let Ok(mut s) = STATE.lock() else { return false };
    if s.busy {
        return true;
    }
    if s.seen == Some(key) {
        return false;
    }
    s.seen = Some(key);
    s.busy = true;
    let old = s.files.clone().unwrap_or_default();
    drop(s);
    let paths = paths.to_vec();
    let started = std::thread::Builder::new().name("backup-list".into()).spawn(move || {
        let files = paths
            .into_iter()
            .map(|p| {
                let changed = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
                let entry = match old.get(&p) {
                    Some(e) if e.changed == changed && changed.is_some() => e.clone(),
                    _ => Entry { changed, summary: storage::load_backup(&p).map(|l| Arc::new(summarise(&l))) },
                };
                (p, entry)
            })
            .collect();
        if let Ok(mut s) = STATE.lock() {
            s.files = Some(files);
            s.busy = false;
        }
        crate::runloop::wake_after(Duration::ZERO);
    });
    if started.is_err() {
        if let Ok(mut s) = STATE.lock() {
            s.busy = false;
        }
        return false;
    }
    true
}

/// What is known about one file (None = not read yet).
pub(super) fn entry(path: &Path) -> Option<Entry> {
    STATE.lock().ok()?.files.as_ref()?.get(path).cloned()
}

impl Entry {
    pub(super) fn readable(&self) -> bool {
        self.summary.is_some()
    }
}

fn summarise(l: &Layout) -> Summary {
    Summary { boxes: l.fences.len(), items: l.fences.iter().flat_map(|f| f.tabs.iter()).map(|t| t.items.len()).sum(), monitors: preview(l) }
}

/// The little rectangles of a layout. Monitor sizes are not saved, so each monitor is taken to be
/// a 16:9 screen big enough for its boxes. Shows the page of boxes that was open.
fn preview(l: &Layout) -> Monitors {
    let page: Vec<&Fence> = l.fences.iter().filter(|f| f.page == l.current_page).collect();
    let boxes = if page.is_empty() { l.fences.iter().collect() } else { page };
    // By monitor: its device name, or its role while a box was not assigned to one yet.
    let mut monitors: Vec<Gathered> = Vec::new();
    for f in boxes {
        let named = !f.monitor_name.is_empty();
        let [x, y] = if named { f.monitor_offset } else { [f.rect[0], f.rect[1]] };
        let (w, h) = (f.rect[2], if f.expanded { f.rect[3] } else { ROLLED_HEIGHT });
        if ![x, y, w, h].iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
            continue;
        }
        let r = [x.clamp(0.0, 20_000.0), y.clamp(0.0, 20_000.0), w.min(20_000.0), h.min(20_000.0)];
        match monitors.iter_mut().find(|m| if named { m.0 .1 == f.monitor_name } else { m.0 .1.is_empty() && m.0 .0 == f.monitor_role }) {
            Some(m) => {
                m.0 .0 = m.0 .0.min(f.monitor_role);
                m.1.push(r);
            }
            None => monitors.push(((f.monitor_role, f.monitor_name.clone()), vec![r])),
        }
    }
    monitors.sort_by(|a, b| a.0.cmp(&b.0));
    monitors.truncate(4);
    monitors
        .into_iter()
        .map(|(_, rects)| {
            let right = rects.iter().map(|r| r[0] + r[2]).fold(0.0, f32::max);
            let bottom = rects.iter().map(|r| r[1] + r[3]).fold(0.0, f32::max);
            let w = right.max(bottom * 16.0 / 9.0).max(1600.0);
            let h = w * 9.0 / 16.0;
            rects.into_iter().map(|r| [r[0] / w, r[1] / h, r[2] / w, r[3] / h]).collect()
        })
        .collect()
}

/// Size of the drawing on a row.
pub(super) const PICTURE: Vec2 = Vec2::new(134.0, 62.0);

/// The drawing of a saved layout in `rect` (an empty tile while it is read or if it can't be).
pub(super) fn paint(p: &egui::Painter, rect: Rect, entry: Option<&Entry>) {
    p.rect_filled(rect, egui::CornerRadius::same(5), crate::theme::deep());
    let Some(s) = entry.and_then(|e| e.summary.as_ref()) else { return };
    let n = s.monitors.len() as f32;
    if n == 0.0 {
        return;
    }
    let room = rect.shrink(4.0);
    let gap = 3.0;
    let w = ((room.width() - gap * (n - 1.0)) / n).min(room.height() * 16.0 / 9.0);
    let size = Vec2::new(w, w * 9.0 / 16.0);
    let mut at = Pos2::new(room.center().x - (w * n + gap * (n - 1.0)) / 2.0, room.center().y - size.y / 2.0);
    for boxes in &s.monitors {
        let screen = Rect::from_min_size(at, size);
        p.rect_filled(screen, egui::CornerRadius::same(2), Color32::from_rgb(50, 84, 108));
        for b in boxes {
            let r = Rect::from_min_size(screen.min + Vec2::new(b[0] * size.x, b[1] * size.y), Vec2::new(b[2] * size.x, b[3] * size.y));
            p.rect_filled(r.shrink(0.5).intersect(screen), egui::CornerRadius::same(1), Color32::from_rgb(183, 206, 222));
        }
        at.x += w + gap;
    }
}

/// When a saved layout was made: the program's own copies carry it in their name
/// (`layout-YYYYMMDDHHMMSS.json`), the others have the file's time.
fn made_at(path: &Path, changed: Option<SystemTime>) -> Option<NaiveDateTime> {
    let stamp = path.file_stem().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("layout-"));
    let from_name = stamp.and_then(|s| NaiveDateTime::parse_from_str(s, "%Y%m%d%H%M%S").ok());
    from_name.or_else(|| changed.map(|t| chrono::DateTime::<chrono::Local>::from(t).naive_local()))
}

/// "Today", "Yesterday", "19 December", or with the year when it is another one.
fn day_text(day: NaiveDate, today: NaiveDate) -> String {
    match (today - day).num_days() {
        0 => t("Today").to_string(),
        1 => t("Yesterday").to_string(),
        _ if day.year() == today.year() => crate::i18n::day_month(day),
        _ => format!("{} {}", crate::i18n::day_month(day), day.year()),
    }
}

fn boxes_text(n: usize) -> String {
    if n == 1 {
        t("1 box").to_string()
    } else {
        tf("{} boxes", &[&n])
    }
}

fn items_text(n: usize) -> String {
    if n == 1 {
        t("1 item").to_string()
    } else {
        tf("{} items", &[&n])
    }
}

/// The two lines of an automatic copy: "Today, 09:41" and "9 boxes, 33 items". A file the person
/// named keeps its name as the title.
pub(super) fn copy_lines(path: &Path, e: Option<&Entry>) -> (String, String) {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let own_name = !stem.strip_prefix("layout-").is_some_and(|d| d.len() == 14 && d.bytes().all(|b| b.is_ascii_digit()));
    let when = made_at(path, e.and_then(|e| e.changed)).map(|m| format!("{}, {}", day_text(m.date(), chrono::Local::now().date_naive()), m.format("%H:%M")));
    let title = if own_name { stem } else { when.unwrap_or(stem) };
    let below = match e {
        None => t("Looking…").to_string(),
        Some(Entry { summary: None, .. }) => t("This copy can't be read").to_string(),
        Some(Entry { summary: Some(s), .. }) => format!("{}, {}", boxes_text(s.boxes), items_text(s.items)),
    };
    (title, below)
}

/// The line under a snapshot's name: "20 December, 8 boxes".
pub(super) fn snapshot_line(path: &Path, e: Option<&Entry>) -> String {
    match e {
        None => t("Looking…").to_string(),
        Some(Entry { summary: None, .. }) => t("This copy can't be read").to_string(),
        Some(Entry { summary: Some(s), changed }) => {
            let day = made_at(path, *changed).map(|m| day_text(m.date(), chrono::Local::now().date_naive()));
            match day {
                Some(d) => format!("{d}, {}", boxes_text(s.boxes)),
                None => boxes_text(s.boxes),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fence(monitor: &str, role: usize, offset: [f32; 2], size: [f32; 2]) -> Fence {
        Fence { monitor_name: monitor.into(), monitor_role: role, monitor_offset: offset, rect: [offset[0], offset[1], size[0], size[1]], expanded: true, ..Default::default() }
    }

    #[test]
    fn boxes_are_drawn_on_their_own_monitor() {
        let l = Layout { fences: vec![fence("B", 1, [0.0, 0.0], [800.0, 450.0]), fence("A", 0, [1280.0, 720.0], [640.0, 360.0]), fence("A", 0, [0.0, 0.0], [192.0, 108.0])], ..Default::default() };
        let m = preview(&l);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].len(), 2); // the main monitor first
        assert_eq!(m[0][0], [1280.0 / 1920.0, 720.0 / 1080.0, 640.0 / 1920.0, 360.0 / 1080.0]);
        assert_eq!(m[1], vec![[0.0, 0.0, 0.5, 0.5]]);
    }

    #[test]
    fn odd_data_stays_inside_the_picture() {
        let mut broken = fence("A", 0, [0.0, 0.0], [f32::NAN, 100.0]);
        broken.rect[0] = f32::INFINITY;
        let l = Layout { fences: vec![broken, fence("", 3, [-500.0, 1e9], [1e9, 50.0]), fence("A", 0, [10.0, 10.0], [-5.0, 0.0])], current_page: 7, ..Default::default() };
        let m = preview(&l);
        assert!(m.iter().flatten().all(|r| r.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 2.0)));
        assert_eq!(m.iter().map(Vec::len).sum::<usize>(), 1);
        assert!(preview(&Layout::default()).is_empty());
    }

    #[test]
    fn the_time_comes_from_the_name_of_an_automatic_copy() {
        let at = made_at(Path::new("layout-20261222094100.json"), None);
        assert_eq!(at, NaiveDate::from_ymd_opt(2026, 12, 22).and_then(|d| d.and_hms_opt(9, 41, 0)));
        assert_eq!(made_at(Path::new("before.json"), None), None);
    }
}
