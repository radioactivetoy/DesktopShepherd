//! Real file icons (and picture thumbnails) loaded on one low-priority background thread, so
//! drawing never waits for the shell. Results are cached as textures and reused.

use egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::{HashMap, HashSet};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Key = (String, u32);

/// A request whose path starts with this asks for the file's preview picture (Windows' thumbnail)
/// instead of its icon; the rest of the text is the real path.
const PREVIEW_MARK: char = '\u{1}';
/// Previews are made at most this many pixels wide (they stay small in memory).
const PREVIEW_MAX_PX: u32 = 160;

/// A file that keeps changing (a download) has its icon fetched again at most this often.
const REFRESH_EVERY: Duration = Duration::from_secs(3);

/// How long until an item last fetched again at `last` may be fetched once more (zero = now).
fn refresh_wait(last: Option<Instant>, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |t| REFRESH_EVERY.saturating_sub(now.saturating_duration_since(t)))
}

/// A changed file whose picture is (or was lately) fetched again.
#[derive(Default)]
struct Refresh {
    path: String,
    /// Changed since the last fetch.
    due: bool,
    /// The plain icon too, not only the content preview (a folder's icon doesn't follow its contents).
    icon: bool,
    last: Option<Instant>,
}

/// The real path of a cache key (with or without the preview mark).
fn real_path(p: &str) -> &str {
    p.strip_prefix(PREVIEW_MARK).unwrap_or(p)
}

/// A request to the loader: the icon, and whether it is already on screen from the disk cache
/// (then the loader only checks it against the real icon).
type Req = (Key, bool);
type Answer = (Key, Option<ColorImage>);
/// What the loader thread is busy with right now, and since when (None = waiting for work).
type Working = Arc<Mutex<Option<(Key, Instant)>>>;

/// Icons shown from the disk cache are compared with Windows' real icons only this long after
/// the loader started.
const VERIFY_AFTER: Duration = Duration::from_secs(150);

/// A load that takes longer than this is treated as hung (e.g. a shortcut to an offline drive).
const STUCK_AFTER: Duration = Duration::from_secs(5);

/// Whether icon pictures are kept on disk (Settings > Desktop icons). Off: the folder is deleted.
static DISK_CACHE: AtomicBool = AtomicBool::new(true);

pub fn set_disk_cache(on: bool) {
    DISK_CACHE.store(on, Ordering::Relaxed);
    if !on {
        // Off the UI thread: deleting many small files can take a moment.
        let _ = std::thread::Builder::new().name("icon-cache-clear".into()).spawn(|| {
            disk::delete();
        });
    }
}

/// Icon pictures on disk, all in ONE file (`iconcache.bin`, records appended one after the
/// other; for a path and size the last record counts). One file, because reading hundreds of
/// small files right after logon took seconds while the system was busy; one read takes
/// milliseconds. Each record holds (path, size asked for, picture).
mod disk {
    use egui::{Color32, ColorImage};
    use std::collections::HashMap;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::Mutex;

    const MAGIC: &[u8; 4] = b"DSI3";
    /// Larger icons are not kept (they would take much room for little gain).
    const MAX_SIZE: u32 = 128;
    /// More pictures than this means old ones piled up (files and sizes that are gone): start over.
    const MAX_PICTURES: usize = 3000;

    pub fn file() -> PathBuf {
        crate::storage::data_dir().join("iconcache.bin")
    }

    /// What is saved, as a short fingerprint per (lower-cased path, size): the re-check against
    /// Windows compares fingerprints instead of keeping the pictures twice.
    fn prints() -> &'static Mutex<HashMap<(String, u32), u64>> {
        static P: std::sync::OnceLock<Mutex<HashMap<(String, u32), u64>>> = std::sync::OnceLock::new();
        P.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn fingerprint(img: &ColorImage) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for v in [img.size[0] as u64, img.size[1] as u64] {
            h = (h ^ v).wrapping_mul(0x100000001b3);
        }
        for p in &img.pixels {
            for b in [p.r(), p.g(), p.b(), p.a()] {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    fn record(path: &str, size: u32, img: &ColorImage) -> Vec<u8> {
        let lower = path.to_lowercase();
        let mut out = Vec::with_capacity(22 + lower.len() + img.pixels.len() * 4);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(img.size[0] as u32).to_le_bytes());
        out.extend_from_slice(&(img.size[1] as u32).to_le_bytes());
        out.extend_from_slice(&(lower.len() as u16).to_le_bytes());
        out.extend_from_slice(lower.as_bytes());
        for p in &img.pixels {
            out.extend_from_slice(&[p.r(), p.g(), p.b(), p.a()]);
        }
        out
    }

    /// One record's bytes -> (lower-cased path, size, picture).
    fn parse(b: &[u8]) -> Option<(String, u32, ColorImage)> {
        if b.len() < 18 || &b[..4] != MAGIC {
            return None;
        }
        let size = u32::from_le_bytes(b[4..8].try_into().ok()?);
        let w = u32::from_le_bytes(b[8..12].try_into().ok()?) as usize;
        let h = u32::from_le_bytes(b[12..16].try_into().ok()?) as usize;
        let plen = u16::from_le_bytes(b[16..18].try_into().ok()?) as usize;
        let path = String::from_utf8(b.get(18..18 + plen)?.to_vec()).ok()?;
        let rest = b.get(18 + plen..)?;
        if w == 0 || h == 0 || w > 256 || h > 256 || rest.len() != w * h * 4 {
            return None;
        }
        let pixels = rest.chunks_exact(4).map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])).collect();
        Some((path, size, ColorImage { size: [w, h], pixels }))
    }

    /// Walks the file record by record, reading one at a time (the whole file is never in memory
    /// at once: it can hold thousands of pictures). `each` gets the record's offset (of its length
    /// prefix) and bytes, and returns false to stop. A broken tail, e.g. after a crash, ends the walk.
    /// Returns where the last good record ends (the file's length when it is all good).
    fn scan(mut each: impl FnMut(u64, &[u8]) -> bool) -> u64 {
        use std::io::Read;
        let Ok(f) = std::fs::File::open(file()) else { return 0 };
        let mut r = std::io::BufReader::with_capacity(64 * 1024, f);
        let (mut at, mut buf) = (0u64, Vec::new());
        loop {
            let mut l = [0u8; 4];
            if r.read_exact(&mut l).is_err() {
                break;
            }
            let len = u32::from_le_bytes(l) as usize;
            if len > 1 << 24 {
                break;
            }
            buf.resize(len, 0);
            if r.read_exact(&mut buf).is_err() || !each(at, &buf) {
                break;
            }
            at += 4 + len as u64;
        }
        at
    }

    /// Where every saved picture lies in the file (later records replace earlier ones), read at
    /// start. Only this small index stays in memory; `read_at` fetches a picture when a box asks.
    pub fn read_all() -> HashMap<(String, u32), (u64, u32)> {
        let mut map = HashMap::new();
        let mut pr = HashMap::new();
        scan(|at, rec| match parse(rec) {
            Some((p, s, img)) => {
                pr.insert((p.clone(), s), fingerprint(&img));
                map.insert((p, s), (at, rec.len() as u32));
                true
            }
            None => false,
        });
        if let Ok(mut g) = prints().lock() {
            *g = pr;
        }
        map
    }

    /// One picture from its place in the file. None when the file changed meanwhile (the start-up
    /// tidy rewrites it) and the record there is a different one: the icon then comes from Windows.
    pub fn read_at(path: &str, size: u32, at: u64, len: u32) -> Option<ColorImage> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(file()).ok()?;
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut l = [0u8; 4];
        f.read_exact(&mut l).ok()?;
        if u32::from_le_bytes(l) != len {
            return None;
        }
        let mut rec = vec![0u8; len as usize];
        f.read_exact(&mut rec).ok()?;
        let (p, s, img) = parse(&rec)?;
        (p == path && s == size).then_some(img)
    }

    /// The sizes saved for a path (lower-cased).
    pub fn saved_sizes(path: &str) -> Vec<u32> {
        prints().lock().map(|g| g.keys().filter(|(p, _)| p == path).map(|(_, s)| *s).collect()).unwrap_or_default()
    }

    /// True when this picture is the one already saved.
    pub fn is_saved(path: &str, size: u32, img: &ColorImage) -> bool {
        prints().lock().ok().and_then(|g| g.get(&(path.to_lowercase(), size)).copied()) == Some(fingerprint(img))
    }

    /// Adds a record at the end of the file (only the loader thread writes).
    pub fn write(path: &str, size: u32, img: &ColorImage) {
        if size > MAX_SIZE || path.len() > 4000 {
            return;
        }
        let rec = record(path, size, img);
        let mut buf = Vec::with_capacity(rec.len() + 4);
        buf.extend_from_slice(&(rec.len() as u32).to_le_bytes());
        buf.extend_from_slice(&rec);
        let _ = std::fs::create_dir_all(crate::storage::data_dir());
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file()) {
            if f.write_all(&buf).is_ok() {
                if let Ok(mut g) = prints().lock() {
                    g.insert((path.to_lowercase(), size), fingerprint(img));
                }
            }
        }
    }

    /// Once per start, on the loader thread: drop superseded records (the file only grows by
    /// appending), and start over when too many pictures piled up.
    pub fn tidy() {
        // Pass 1: which record is the last for each picture (no pictures kept).
        let mut last: HashMap<(String, u32), u64> = HashMap::new();
        let mut total = 0usize;
        let good_end = scan(|at, rec| match parse(rec) {
            Some((p, s, _)) => {
                last.insert((p, s), at);
                total += 1;
                true
            }
            None => false,
        });
        // A half-written record (the app died while saving) would hide every picture added after
        // it, and they would be fetched and added again at each start: cut the file there.
        if std::fs::metadata(file()).map(|m| m.len() > good_end).unwrap_or(false) {
            let cut = std::fs::OpenOptions::new().write(true).open(file()).and_then(|f| f.set_len(good_end));
            crate::storage::log_line(&format!("icon cache: cut a damaged end at byte {good_end} ({})", if cut.is_ok() { "ok" } else { "failed" }));
        }
        // Too many pictures piled up: keep the newest ones (the later in the file, the newer).
        let mut keep_at: Vec<u64> = last.values().copied().collect();
        if keep_at.len() > MAX_PICTURES {
            keep_at.sort_unstable_by(|a, b| b.cmp(a));
            keep_at.truncate(MAX_PICTURES);
        }
        if total <= keep_at.len() + 20 {
            return;
        }
        // Pass 2: copy the records that stay, one at a time.
        let tmp = file().with_extension("tmp");
        let Ok(out) = std::fs::File::create(&tmp) else { return };
        let mut out = std::io::BufWriter::new(out);
        let keep: std::collections::HashSet<u64> = keep_at.into_iter().collect();
        let mut ok = true;
        scan(|at, rec| {
            if keep.contains(&at) {
                ok = ok && out.write_all(&(rec.len() as u32).to_le_bytes()).is_ok() && out.write_all(rec).is_ok();
            }
            ok
        });
        if !ok || out.flush().is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        drop(out);
        if std::fs::rename(&tmp, file()).is_err() {
            let _ = std::fs::remove_file(file());
            let _ = std::fs::rename(&tmp, file());
        }
        // Every place in the file moved: the index read at start no longer fits.
        REWRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// How many times the file was rewritten by `tidy` (the start-up index is only good for 0).
    pub static REWRITES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    #[cfg(test)]
    mod tests {
        use super::*;

        fn picture(w: usize, h: usize, seed: u8) -> ColorImage {
            let pixels = (0..w * h).map(|i| Color32::from_rgba_premultiplied(seed, (i % 251) as u8, 7, 255)).collect();
            ColorImage { size: [w, h], pixels }
        }

        #[test]
        fn a_record_reads_back_the_same() {
            let img = picture(48, 48, 9);
            let rec = record("C:\\Users\\Me\\Desktop\\App.lnk", 48, &img);
            let (path, size, back) = parse(&rec).expect("parses");
            assert_eq!(path, "c:\\users\\me\\desktop\\app.lnk");
            assert_eq!(size, 48);
            assert_eq!(back.size, img.size);
            assert_eq!(back.pixels, img.pixels);
        }

        #[test]
        fn broken_records_are_refused() {
            let rec = record("a", 32, &picture(32, 32, 1));
            assert!(parse(&rec[..rec.len() - 1]).is_none());
            assert!(parse(&rec[..10]).is_none());
            let mut bad = rec.clone();
            bad[0] = b'X';
            assert!(parse(&bad).is_none());
        }

        #[test]
        fn fingerprints_tell_pictures_apart() {
            assert_eq!(fingerprint(&picture(16, 16, 1)), fingerprint(&picture(16, 16, 1)));
            assert_ne!(fingerprint(&picture(16, 16, 1)), fingerprint(&picture(16, 16, 2)));
        }
    }

    pub fn delete() {
        let _ = std::fs::remove_file(file());
        let _ = std::fs::remove_dir_all(crate::storage::data_dir().join("iconcache"));
        if let Ok(mut g) = prints().lock() {
            g.clear();
        }
    }
}

/// One icon at one size: the texture once loaded (None = could not be loaded), and when it was
/// last asked for (icons not shown for a while are dropped).
struct Slot {
    tex: Option<TextureHandle>,
    loaded: bool,
    last_used: Instant,
}

pub struct IconCache {
    tx: Sender<Req>,
    ctx: egui::Context,
    /// Where the pictures saved by an earlier run lie in the cache file (only this index is kept; each
    /// picture is read when a box asks for it; dropped after a while).
    preloaded: HashMap<Key, (u64, u32)>,
    /// `disk::REWRITES` when `preloaded` was read: if the file was rewritten since, its places are stale.
    preload_gen: u32,
    /// Pictures from `preloaded` asked for by `get`, turned into textures in `poll` (textures
    /// must be made with the egui context that draws them, which only `poll` is given).
    incoming: Vec<(Key, ColorImage)>,
    preload_until: Option<Instant>,
    from_disk: u32,
    from_windows: u32,
    rx: Receiver<Answer>,
    working: Working,
    /// path -> size -> slot, so a lookup by `&str` needs no allocation (it runs per icon per frame).
    slots: HashMap<String, HashMap<u32, Slot>>,
    pending: HashSet<Key>,
    /// Changed files (by lower-cased path): waiting to be fetched again, or just fetched.
    refresh: HashMap<String, Refresh>,
    /// When the loader was last replaced, so a broken shell can't make us spawn threads in a loop.
    last_restart: Option<Instant>,
}

/// Starts one loader thread. Returns the request sender, the result receiver and the shared
/// "working on" note the watchdog looks at. If the thread can't start, sends just go nowhere and
/// the watchdog never fires (nothing is marked as working).
fn spawn_loader(ctx: &egui::Context) -> (Sender<Req>, Receiver<Answer>, Working) {
    let (tx, req_rx) = channel::<Req>();
    let (res_tx, rx) = channel::<Answer>();
    let working: Working = Arc::new(Mutex::new(None));
    let note = working.clone();
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("icon-loader".into())
        .spawn(move || {
            platform::thread_init();
            disk::tidy();
            // The re-check against Windows waits until the start-up rush is over: right after
            // logon Windows may give worse or different pictures, which would replace good ones.
            let verify_from = Instant::now() + VERIFY_AFTER;
            // Icons shown from disk that still have to be checked against the real icon. Done
            // only when no new request waits, so what the person sees first is never delayed.
            let mut verify: VecDeque<Key> = VecDeque::new();
            loop {
                let ((key, check_only), from_disk_first) = match req_rx.try_recv() {
                    Ok(r) => (r, true),
                    Err(TryRecvError::Empty) => {
                        let due = Instant::now() >= verify_from;
                        // Take a queued check only when it is due: popping first would throw it away.
                        match if due { verify.pop_front() } else { None } {
                            Some(k) => ((k, true), false),
                            None if verify.is_empty() => match req_rx.recv() {
                                Ok(r) => (r, true),
                                Err(_) => break,
                            },
                            None => {
                                // Checks are waiting for their time: sleep until then or a request.
                                match req_rx.recv_timeout(verify_from.saturating_duration_since(Instant::now())) {
                                    Ok(r) => (r, true),
                                    Err(RecvTimeoutError::Timeout) => continue,
                                    Err(RecvTimeoutError::Disconnected) => break,
                                }
                            }
                        }
                    }
                    Err(TryRecvError::Disconnected) => break,
                };
                if check_only && from_disk_first {
                    // Already on screen from the start-up read: check it later, when idle.
                    verify.push_back(key);
                    continue;
                }
                // Previews are never kept on disk (they would go stale and fill it).
                let preview = key.0.starts_with(PREVIEW_MARK);
                let use_disk = DISK_CACHE.load(Ordering::Relaxed) && !preview && !crate::games::is_game_path(&key.0);
                if let Ok(mut w) = note.lock() {
                    *w = Some((key.clone(), Instant::now()));
                }
                let img = std::panic::catch_unwind(|| if preview { platform::load_preview(real_path(&key.0), key.1) } else { platform::load(&key.0, key.1) }).ok().flatten();
                if let Ok(mut w) = note.lock() {
                    *w = None;
                }
                if check_only {
                    // The picture on screen came from disk: only send the real one if it differs.
                    let Some(img) = img else { continue };
                    if disk::is_saved(&key.0, key.1, &img) {
                        continue;
                    }
                    if DISK_CACHE.load(Ordering::Relaxed) {
                        disk::write(&key.0, key.1, &img);
                    }
                    if res_tx.send((key, Some(img))).is_err() {
                        break;
                    }
                    ctx.request_repaint_after(Duration::from_millis(40));
                    continue;
                }
                if use_disk {
                    if let Some(i) = &img {
                        disk::write(&key.0, key.1, i);
                    }
                }
                // If the cache replaced this loader while it was stuck, nobody listens any more:
                // the send fails and this old thread simply ends.
                if res_tx.send((key, img)).is_err() {
                    break;
                }
                // A short delay lets icons that arrive together be drawn in one pass.
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        })
        .ok();
    (tx, rx, working)
}

impl IconCache {
    pub fn new(ctx: &egui::Context) -> Self {
        let (tx, rx, working) = spawn_loader(ctx);
        // Saved pictures are read here, in one go, before the first box is drawn: the loader
        // thread runs at the lowest priority and gets little time right after logon.
        let (mut preloaded, mut preload_until, mut preload_gen) = (HashMap::new(), None, 0u32);
        if DISK_CACHE.load(Ordering::Relaxed) {
            let t = Instant::now();
            preload_gen = disk::REWRITES.load(Ordering::Relaxed);
            preloaded = disk::read_all();
            crate::storage::log_line(&format!("icon cache: {} picture(s) read in {} ms", preloaded.len(), t.elapsed().as_millis()));
            preload_until = Some(Instant::now() + Duration::from_secs(90));
        }
        Self {
            tx,
            ctx: ctx.clone(),
            preloaded,
            preload_gen,
            incoming: Vec::new(),
            preload_until,
            from_disk: 0,
            from_windows: 0,
            rx,
            working,
            slots: HashMap::new(),
            pending: HashSet::new(),
            refresh: HashMap::new(),
            last_restart: None,
        }
    }

    /// Moves finished icons into textures. Call once per frame. Returns true when any arrived
    /// (the boxes showing them must be drawn again). Also acts as the watchdog: a loader stuck
    /// on one file for too long is replaced so the other icons still load.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        let mut any = false;
        if self.preload_until.is_some_and(|t| Instant::now() >= t) {
            // The start-up pictures are no longer needed (the rest were never asked for).
            self.preload_until = None;
            self.preloaded = HashMap::new();
            crate::storage::log_line(&format!("icon cache: {} icon(s) shown from disk, {} loaded from Windows", self.from_disk, self.from_windows));
        }
        for (key, img) in std::mem::take(&mut self.incoming) {
            self.pending.remove(&key);
            let tex = ctx.load_texture(format!("icon:{}:{}", key.0, key.1), img, TextureOptions::LINEAR);
            let m = self.slots.entry(key.0).or_default();
            let last_used = m.get(&key.1).map(|s| s.last_used).unwrap_or_else(Instant::now);
            m.insert(key.1, Slot { tex: Some(tex), loaded: true, last_used });
            any = true;
        }
        while let Ok((key, img)) = self.rx.try_recv() {
            self.pending.remove(&key);
            let tex = img.map(|i| ctx.load_texture(format!("icon:{}:{}", key.0, key.1), i, TextureOptions::LINEAR));
            let now = Instant::now();
            let m = self.slots.entry(key.0).or_default();
            let old = m.remove(&key.1);
            let last_used = old.as_ref().map(|s| s.last_used).unwrap_or(now);
            // A fetch that failed (a file still being written) keeps the picture already shown.
            let tex = tex.or_else(|| old.and_then(|s| s.tex));
            m.insert(key.1, Slot { tex, loaded: true, last_used });
            any = true;
        }
        if let Some(wait) = self.run_refreshes() {
            #[cfg(windows)]
            crate::runloop::wake_after(wait);
            ctx.request_repaint_after(wait);
        }
        if self.pending.is_empty() {
            return any; // idle: no timers, no wake-ups
        }

        let current = self.working.lock().ok().and_then(|w| w.clone());
        let mut wake = STUCK_AFTER;
        if let Some((key, since)) = current {
            let busy_for = since.elapsed();
            let may_restart = self.last_restart.map_or(true, |t| t.elapsed() >= STUCK_AFTER);
            if busy_for >= STUCK_AFTER && may_restart {
                crate::storage::log_line(&format!("icon loading stuck on {}; starting a new loader", key.0));
                // Never ask for this one again; a placeholder shows instead.
                self.pending.remove(&key);
                self.slots.entry(key.0).or_default().entry(key.1).or_insert_with(|| Slot { tex: None, loaded: true, last_used: Instant::now() }).loaded = true;
                // Replacing rx/tx drops the old receiver and sender, so the old thread ends
                // as soon as its hung call (if ever) returns.
                let (tx, rx, working) = spawn_loader(ctx);
                self.tx = tx;
                self.rx = rx;
                self.working = working;
                self.last_restart = Some(Instant::now());
                for k in self.pending.iter() {
                    let _ = self.tx.send((k.clone(), false));
                }
            } else if busy_for < STUCK_AFTER {
                wake = STUCK_AFTER - busy_for;
            }
        }
        // Only while icons are still loading: come back to check on the loader.
        ctx.request_repaint_after(wake.max(Duration::from_millis(250)));
        any
    }

    /// The file changed: fetch its pictures again (`preview_only`: just the content preview). The
    /// old ones stay on screen until the new ones are there.
    pub fn changed(&mut self, path: &str, preview_only: bool) {
        let lower = path.to_lowercase();
        if !preview_only {
            // The picture saved by an earlier run is out of date.
            self.preloaded.retain(|(p, _), _| *p != lower);
        }
        let r = self.refresh.entry(lower).or_default();
        r.path = path.to_string();
        r.due = true;
        r.icon |= !preview_only;
    }

    /// Asks the loader for the changed pictures whose turn it is. Returns how long until the next
    /// one may be asked for, when one is waiting for that.
    fn run_refreshes(&mut self) -> Option<Duration> {
        let now = Instant::now();
        let mut next: Option<Duration> = None;
        let (slots, pending, tx) = (&self.slots, &mut self.pending, &self.tx);
        self.refresh.retain(|lower, r| {
            let wait = refresh_wait(r.last, now);
            if !r.due {
                return !wait.is_zero();
            }
            if !wait.is_zero() {
                next = Some(next.map_or(wait, |n| n.min(wait)));
                return true;
            }
            let ours = |p: &str| (r.icon || p.starts_with(PREVIEW_MARK)) && real_path(p).to_lowercase() == *lower;
            // One is on its way and may have read the file before this change: ask once it is here
            // (its arrival brings us back).
            if pending.iter().any(|(p, _)| ours(p)) {
                return true;
            }
            let mut keys: Vec<Key> = slots.iter().filter(|(p, _)| ours(p)).flat_map(|(p, m)| m.iter().filter(|(_, s)| s.loaded).map(|(size, _)| (p.clone(), *size))).collect();
            if r.icon && DISK_CACHE.load(Ordering::Relaxed) {
                // Saved on disk but not in memory: fetched too, so the saved picture isn't stale.
                for size in disk::saved_sizes(lower) {
                    if !keys.iter().any(|(p, s)| *s == size && !p.starts_with(PREVIEW_MARK)) {
                        keys.push((r.path.clone(), size));
                    }
                }
            }
            for k in keys {
                if pending.insert(k.clone()) {
                    let _ = tx.send((k, false));
                }
            }
            (r.due, r.icon, r.last) = (false, false, Some(now));
            true
        });
        next
    }

    /// `px`: the size the icon is shown at, in real pixels (points × display scale). It is
    /// loaded at exactly that size: sharp on any display, and no bigger in memory than needed
    /// (it used to be twice the size, four times the memory).
    /// The file's preview picture (picture, PDF, video, document...) when Windows has one, else
    /// its icon (also while the preview is still being made). Loaded on the same background thread.
    pub fn get_preview(&mut self, path: &str, px: u32) -> Option<egui::TextureId> {
        let key = format!("{PREVIEW_MARK}{path}");
        match self.get(&key, px.min(PREVIEW_MAX_PX)) {
            Some(t) => Some(t),
            None => self.get(path, px),
        }
    }

    pub fn get(&mut self, path: &str, px: u32) -> Option<egui::TextureId> {
        let size = px.clamp(16, 256);
        let now = Instant::now();
        if let Some(s) = self.slots.get_mut(path).and_then(|m| m.get_mut(&size)) {
            s.last_used = now;
            if s.loaded {
                return s.tex.as_ref().map(|t| t.id());
            }
        } else {
            self.slots.entry(path.to_string()).or_default().insert(size, Slot { tex: None, loaded: false, last_used: now });
        }
        let key = (path.to_string(), size);
        // Saved from an earlier run: show it right now, and let the loader check it later.
        let lower = path.to_lowercase();
        if !self.preloaded.is_empty() && self.preload_gen != disk::REWRITES.load(Ordering::Relaxed) {
            self.preloaded = HashMap::new(); // the file was tidied since: its places moved
        }
        if let Some(img) = self.preloaded.remove(&(lower.clone(), size)).and_then(|(at, len)| disk::read_at(&lower, size, at, len)) {
            // The slot stays "not loaded" until `poll` has made the texture (next frame).
            self.pending.insert(key.clone()); // so the next frame's `get` doesn't ask Windows
            self.incoming.push((key.clone(), img));
            self.from_disk += 1;
            let _ = self.tx.send((key, true));
            self.ctx.request_repaint();
            return None;
        }
        if self.pending.insert(key.clone()) {
            self.from_windows += 1;
            let _ = self.tx.send((key, false));
        }
        None
    }

    /// Drops icons not asked for within `age` (boxes on another page, items gone from view): they
    /// are loaded again if they are needed. Returns how many were dropped.
    /// Only icons for which `may_drop(path)` says yes go (a box that shows an icon but hasn't been
    /// redrawn for a while must keep it).
    pub fn drop_unused(&mut self, age: Duration, may_drop: impl Fn(&str) -> bool) -> usize {
        let now = Instant::now();
        let count = |s: &HashMap<String, HashMap<u32, Slot>>| s.values().flat_map(|m| m.values()).filter(|x| x.loaded).count();
        let before = count(&self.slots);
        let pending = &self.pending;
        self.slots.retain(|p, m| {
            m.retain(|size, s| {
                if s.loaded {
                    now.duration_since(s.last_used) < age || !may_drop(real_path(p))
                } else {
                    pending.contains(&(p.clone(), *size))
                }
            });
            !m.is_empty()
        });
        before - count(&self.slots)
    }

    /// Drops every texture (after a graphics reset they are made again on demand).
    pub fn clear(&mut self) {
        self.slots.clear();
        self.pending.clear();
        self.refresh.clear();
    }

    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Drops icons of sizes no box shows any more (after a View size change). Only call it when
    /// the set of sizes in use changes, so icons of boxes that just weren't redrawn stay.
    pub fn keep_only_sizes(&mut self, sizes: &HashSet<u32>) {
        let keep = |s: &u32| sizes.contains(&(*s).clamp(16, 256));
        self.slots.retain(|_, m| {
            m.retain(|s, _| keep(s));
            !m.is_empty()
        });
        self.pending.retain(|(_, s)| keep(s));
    }

    /// Forget an icon so it is fetched again (e.g. after a file changed).
    pub fn forget_missing(&mut self, keep: &HashSet<String>) {
        self.refresh.retain(|p, _| keep.contains(p));
        self.slots.retain(|p, m| {
            if keep.contains(&real_path(p).to_lowercase()) {
                return true;
            }
            m.retain(|_, s| !s.loaded);
            !m.is_empty()
        });
    }
}

/// Loads an icon right away (for the picture that flies with a dragged icon).
pub fn load_now(path: &str, size: u32) -> Option<ColorImage> {
    platform::load(path, size.clamp(16, 256))
}

#[cfg(windows)]
mod platform {
    use egui::{Color32, ColorImage};
    use windows::core::HSTRING;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};

    pub fn thread_init() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
        }
    }

    pub fn load(path: &str, size: u32) -> Option<ColorImage> {
        if crate::games::is_game_path(path) {
            return game_icon(path, size);
        }
        shell_image(path, size, SIIGBF_BIGGERSIZEOK)
    }

    /// A game found by a store: its program's icon or the store's picture, else a plain tile.
    /// None only when the game is no longer listed.
    fn game_icon(path: &str, size: u32) -> Option<ColorImage> {
        let (file, name) = crate::games::icon_source(path)?;
        if let Some(f) = file.filter(|f| f.is_file()) {
            let ext = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "ico") {
                if let Ok(img) = crate::imaging::decode_file_limited(&f) {
                    return Some(crate::games::square_icon(&img, size));
                }
            } else if let Some(img) = shell_image(&f.to_string_lossy(), size, SIIGBF_BIGGERSIZEOK) {
                return Some(img);
            }
        }
        Some(crate::games::tile_icon(&name, size))
    }

    /// Windows' preview picture only (None when the file has none), put on a square canvas so
    /// pictures that are wider than tall keep their proportions when drawn as an icon.
    pub fn load_preview(path: &str, size: u32) -> Option<ColorImage> {
        let img = shell_image(path, size, SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY)?;
        let [w, h] = img.size;
        if w == h {
            return Some(img);
        }
        let side = w.max(h);
        let mut pixels = vec![Color32::TRANSPARENT; side * side];
        let (ox, oy) = ((side - w) / 2, (side - h) / 2);
        for y in 0..h {
            pixels[(y + oy) * side + ox..(y + oy) * side + ox + w].copy_from_slice(&img.pixels[y * w..(y + 1) * w]);
        }
        Some(ColorImage { size: [side, side], pixels })
    }

    fn shell_image(path: &str, size: u32, flags: SIIGBF) -> Option<ColorImage> {
        unsafe {
            let p = HSTRING::from(path);
            let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&p, None).ok()?;
            let hbm = factory
                .GetImage(SIZE { cx: size as i32, cy: size as i32 }, flags)
                .ok()?;
            let obj: HGDIOBJ = hbm.into();
            let mut bm = BITMAP::default();
            let got = GetObjectW(obj, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 1024 || bm.bmHeight > 1024 {
                let _ = DeleteObject(obj);
                return None;
            }
            let (w, h) = (bm.bmWidth as usize, bm.bmHeight as usize);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down rows
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; w * h * 4];
            let dc = CreateCompatibleDC(None);
            let lines = GetDIBits(dc, hbm, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
            let _ = DeleteDC(dc);
            let _ = DeleteObject(obj);
            if lines == 0 {
                return None;
            }
            let any_alpha = buf.chunks_exact(4).any(|px| px[3] != 0);
            let pixels: Vec<Color32> = buf
                .chunks_exact(4)
                .map(|px| {
                    let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
                    if any_alpha {
                        // Shell bitmaps come with premultiplied alpha.
                        Color32::from_rgba_premultiplied(r.min(a), g.min(a), b.min(a), a)
                    } else {
                        Color32::from_rgb(r, g, b)
                    }
                })
                .collect();
            Some(ColorImage { size: [w, h], pixels })
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use egui::ColorImage;
    pub fn thread_init() {}
    pub fn load(_path: &str, _size: u32) -> Option<ColorImage> {
        None
    }
    pub fn load_preview(_path: &str, _size: u32) -> Option<ColorImage> {
        None
    }
}

impl IconCache {
    /// Forgets one item's icon so it is fetched again (the Recycle Bin went empty or full).
    pub fn forget(&mut self, path: &str) {
        let key = path.to_lowercase();
        self.slots.retain(|p, _| real_path(p).to_lowercase() != key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_keeps_changing_is_fetched_every_few_seconds() {
        let t = Instant::now();
        assert_eq!(refresh_wait(None, t), Duration::ZERO);
        assert_eq!(refresh_wait(Some(t), t), REFRESH_EVERY);
        assert_eq!(refresh_wait(Some(t), t + Duration::from_secs(1)), REFRESH_EVERY - Duration::from_secs(1));
        assert_eq!(refresh_wait(Some(t), t + Duration::from_secs(10)), Duration::ZERO);
    }
}
