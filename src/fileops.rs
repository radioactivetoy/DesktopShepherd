//! File actions for the keyboard in boxes: Recycle Bin (Delete), copy / cut / paste with the
//! clipboard in the same format Explorer uses, so files can go to and come from any folder.
//! Windows' own file operation does the work (progress, conflicts, undo), each on its own thread
//! so a slow copy or a confirmation dialog never freezes the boxes.

#![cfg(windows)]

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HANDLE, HWND, POINT};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::{DragQueryFileW, SHFileOperationW, DROPFILES, HDROP, SHFILEOPSTRUCTW};

const CF_HDROP: u32 = 15;
const FO_MOVE: u32 = 1;
const FO_COPY: u32 = 2;
const FO_DELETE: u32 = 3;
const FOF_ALLOWUNDO: u16 = 0x40;
const FOF_RENAMEONCOLLISION: u16 = 0x08;
/// Ask before deleting for good what can't go to the Recycle Bin.
const FOF_WANTNUKEWARNING: u16 = 0x4000;
const FOF_MULTIDESTFILES: u16 = 0x1;

/// Paths as one double-zero-terminated wide string (what Windows' file operation expects).
fn multi_sz(paths: &[String]) -> Vec<u16> {
    let mut v: Vec<u16> = Vec::new();
    for p in paths {
        v.extend(p.encode_utf16());
        v.push(0);
    }
    v.push(0);
    v
}

/// COM for the current thread (the shell's file operation shows its dialogs and uses shell
/// extensions, which expect it); undone on drop, and only if this call did the setup.
pub(crate) struct ComGuard(bool);

impl ComGuard {
    pub(crate) fn new() -> Self {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
        ComGuard(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

fn file_op(func: u32, from: &[String], to: Option<&str>, flags: u16) -> bool {
    let from_w = multi_sz(from);
    let to_w = to.map(|t| multi_sz(&[t.to_string()]));
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: func,
        pFrom: PCWSTR(from_w.as_ptr()),
        pTo: to_w.as_ref().map(|t| PCWSTR(t.as_ptr())).unwrap_or(PCWSTR::null()),
        fFlags: flags,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool() }
}

/// Sends files to the Recycle Bin (Windows asks for confirmation if the person set it so),
/// then calls `done`.
pub fn recycle(paths: Vec<String>, done: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("recycle".into()).spawn(move || {
        let _com = ComGuard::new();
        let there: Vec<String> = paths.iter().filter(|p| std::path::Path::new(p).exists()).cloned().collect();
        let before = bin_counts(&there);
        // Its answer doesn't matter: saying no to one item marks the whole operation as aborted,
        // though the others did go. Each path is looked at on its own instead.
        let _ = file_op(FO_DELETE, &paths, None, FOF_ALLOWUNDO);
        let gone: Vec<bool> = there.iter().map(|p| !std::path::Path::new(p).exists()).collect();
        if gone.contains(&true) {
            let after = bin_counts(&there);
            push_undo(Undo { recycled: went_to_bin(there, &gone, before.as_deref(), after.as_deref()), ..Default::default() });
        }
        done();
    });
}

/// The deleted ones of `paths` that are in the Recycle Bin: those that are `gone` and have more
/// entries in the bin `after` than `before`. One Windows deleted for good (too big for the bin,
/// network drive) is left out, so Undo can't bring back an older file of the same name in its
/// place. If the bin couldn't be read, everything that is gone counts.
fn went_to_bin(paths: Vec<String>, gone: &[bool], before: Option<&[usize]>, after: Option<&[usize]>) -> Vec<String> {
    paths
        .into_iter()
        .enumerate()
        .filter(|(i, _)| gone.get(*i) == Some(&true))
        .filter(|(i, _)| match (before, after) {
            (Some(b), Some(a)) => a.get(*i) > b.get(*i),
            _ => true,
        })
        .map(|(_, p)| p)
        .collect()
}

/// Whether the Recycle Bin entry shown as `bin_name` can be the file at `path`: the same name, or
/// the name without its extension (Explorer shows it so when it hides extensions).
fn bin_name_matches(bin_name: &str, path: &str) -> bool {
    let p = std::path::Path::new(path);
    let lower = |x: Option<&std::ffi::OsStr>| x.map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    let shown = bin_name.to_lowercase();
    shown == lower(p.file_name()) || (std::path::Path::new(bin_name).extension().is_none() && shown == lower(p.file_stem()))
}

/// Puts files on the clipboard like Explorer's Copy / Cut (pasting in a folder copies or
/// moves them). `owner`: a window of this program.
pub fn set_clipboard_files(owner: isize, paths: &[String], cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    unsafe {
        if OpenClipboard(HWND(owner as *mut _)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let list = multi_sz(paths);
        let header = std::mem::size_of::<DROPFILES>();
        let mut ok = false;
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, header + list.len() * 2) {
            let p = GlobalLock(mem) as *mut u8;
            if !p.is_null() {
                let df = DROPFILES { pFiles: header as u32, pt: POINT::default(), fNC: BOOL(0), fWide: BOOL(1) };
                std::ptr::write_unaligned(p as *mut DROPFILES, df);
                std::ptr::copy_nonoverlapping(list.as_ptr() as *const u8, p.add(header), list.len() * 2);
                let _ = GlobalUnlock(mem);
                ok = SetClipboardData(CF_HDROP, HANDLE(mem.0)).is_ok();
            }
            if !ok {
                // The clipboard didn't take it: the memory is still ours to free.
                let _ = windows::Win32::Foundation::GlobalFree(mem);
            }
        }
        // "Preferred DropEffect": 2 = move (cut), 1 = copy.
        let effect_fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if ok && effect_fmt != 0 {
            if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, 4) {
                let p = GlobalLock(mem) as *mut u32;
                if !p.is_null() {
                    *p = if cut { 2 } else { 1 };
                    let _ = GlobalUnlock(mem);
                    if SetClipboardData(effect_fmt, HANDLE(mem.0)).is_err() {
                        let _ = windows::Win32::Foundation::GlobalFree(mem);
                    }
                } else {
                    let _ = windows::Win32::Foundation::GlobalFree(mem);
                }
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Empties the clipboard (best effort).
fn clear_clipboard(owner: isize) {
    unsafe {
        if OpenClipboard(HWND(owner as *mut _)).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}

/// Files on the clipboard (copied or cut in Explorer or here) and whether they were cut.
fn clipboard_files(owner: isize) -> (Vec<String>, bool) {
    let mut files = Vec::new();
    let mut cut = false;
    unsafe {
        if OpenClipboard(HWND(owner as *mut _)).is_err() {
            return (files, cut);
        }
        if let Ok(h) = GetClipboardData(CF_HDROP) {
            let drop = HDROP(h.0);
            let n = DragQueryFileW(drop, u32::MAX, None);
            for i in 0..n.min(10_000) {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(drop, i, Some(&mut buf));
                files.push(String::from_utf16_lossy(&buf[..len]));
            }
        }
        let effect_fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if effect_fmt != 0 {
            if let Ok(h) = GetClipboardData(effect_fmt) {
                let p = GlobalLock(windows::Win32::Foundation::HGLOBAL(h.0)) as *const u32;
                if !p.is_null() {
                    if windows::Win32::System::Memory::GlobalSize(windows::Win32::Foundation::HGLOBAL(h.0)) >= std::mem::size_of::<u32>() {
                        cut = *p & 2 != 0;
                    }
                    let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(h.0));
                }
            }
        }
        let _ = CloseClipboard();
    }
    (files, cut)
}

/// Pastes files from the clipboard into `dest` (a desktop folder): copies them, or moves them
/// if they were cut; with `shortcut`, makes shortcuts to them instead ("Paste shortcut"). Then
/// calls `done` with the new paths that exist.
pub fn paste_into(owner: isize, dest: String, shortcut: bool, done: impl FnOnce(Vec<String>) + Send + 'static) {
    let (files, cut) = clipboard_files(owner);
    if files.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("paste".into()).spawn(move || {
        let _busy = Busy::start();
        let _com = ComGuard::new();
        // Windows would use a missing folder's name as the file's new name: do nothing then.
        if !std::path::Path::new(&dest).is_dir() {
            crate::storage::log_line(&format!("paste: {dest} is not a folder (any more): nothing done"));
            done(Vec::new());
            return;
        }
        let flags = FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION;
        // What is in the folder before, so the new files are known exactly afterwards (a copy of a
        // file that is already there gets a new name, e.g. "x - Copy").
        let list = |d: &str| -> std::collections::HashSet<String> {
            std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.path().to_string_lossy().to_lowercase()).collect()).unwrap_or_default()
        };
        let before = list(&dest);
        if shortcut {
            for f in &files {
                let _ = make_shortcut(f, &dest);
            }
            let landed: Vec<String> = std::fs::read_dir(&dest)
                .map(|rd| rd.flatten().map(|e| e.path().to_string_lossy().to_string()).filter(|p| !before.contains(&p.to_lowercase())).collect())
                .unwrap_or_default();
            push_undo(Undo { created: only_from(landed.clone(), &files), ..Default::default() });
            done(landed);
            return;
        }
        let dest_l = dest.trim_end_matches(['\\', '/']).to_lowercase();
        // Files already in this folder that were cut: nothing to move, just place them. (Copied
        // ones are copied again, as Explorer does: "x - Copy".)
        let in_place: Vec<String> = files
            .iter()
            .filter(|_| cut)
            .filter(|f| std::path::Path::new(f).parent().map(|p| p.to_string_lossy().to_lowercase() == dest_l).unwrap_or(false))
            .cloned()
            .collect();
        let to_do: Vec<String> = files.iter().filter(|f| !in_place.contains(f)).cloned().collect();
        let mut moved_ok = true;
        if !to_do.is_empty() {
            moved_ok = file_op(if cut { FO_MOVE } else { FO_COPY }, &to_do, Some(&dest), flags);
        }
        // After a successful cut-paste the files are no longer where the clipboard says: empty it
        // (as Explorer does), so a second paste does not try to move files that are gone. Only if the
        // clipboard still holds this same cut (the person may have copied something else meanwhile).
        if cut && moved_ok {
            let (now, now_cut) = clipboard_files(owner);
            if now_cut && now == files {
                clear_clipboard(owner);
            }
        }
        let mut landed: Vec<String> = std::fs::read_dir(&dest)
            .map(|rd| rd.flatten().map(|e| e.path().to_string_lossy().to_string()).filter(|p| !before.contains(&p.to_lowercase())).collect())
            .unwrap_or_default();
        // For Undo: cut files moved here, copied ones are new.
        let mut unmatched = landed.clone();
        let mut undo = Undo::default();
        if cut {
            for f in &to_do {
                if let Some(to) = take_match(f, &mut unmatched) {
                    undo.moved.push((f.clone(), to));
                }
            }
        } else {
            undo.created = only_from(unmatched, &files);
        }
        push_undo(undo);
        landed.extend(in_place.into_iter().filter(|p| std::path::Path::new(p).exists()));
        done(landed);
    });
}

/// Whether two paths are on the same drive (`C:\...`): Explorer moves a file dropped on the
/// desktop from the same drive and copies it from another one (network paths: copied).
pub fn same_drive(a: &str, b: &str) -> bool {
    let drive = |p: &str| {
        let c: Vec<char> = p.chars().take(2).collect();
        (c.len() == 2 && c[1] == ':' && c[0].is_ascii_alphabetic()).then(|| c[0].to_ascii_lowercase())
    };
    matches!((drive(a), drive(b)), (Some(x), Some(y)) if x == y)
}

/// Files dropped on a box from another program (Explorer, 7-Zip...) or onto a folder in a box:
/// moves, copies or makes shortcuts to them in `dest` (`op`; None = like the desktop: same drive
/// moves, another copies). Files an archive tool unpacked were already copied out of its
/// temporary folder by `droptarget` and are always moved from there. Nothing happens if `dest`
/// is not an existing folder (a folder shortcut whose folder is gone): Windows would otherwise
/// use the folder's name as the file's new name. Then calls `done` with the new paths in
/// `dest`; what was done is remembered for Undo (Ctrl+Z).
pub fn drop_into(files: Vec<String>, dest: String, op: Option<crate::droptarget::DropOp>, done: impl FnOnce(Vec<String>) + Send + 'static) {
    use crate::droptarget::DropOp;
    if files.is_empty() {
        return;
    }
    let guard = Busy::start();
    let _ = std::thread::Builder::new().name("drop".into()).spawn(move || {
        let _busy = guard;
        let _com = ComGuard::new();
        if !std::path::Path::new(&dest).is_dir() {
            crate::storage::log_line(&format!("drop: {dest} is not a folder (any more): nothing done"));
            done(Vec::new());
            return;
        }
        // Folders the drop target kept files from archive tools in (emptied by the move below).
        let is_kept = |p: &std::path::Path| p.parent().and_then(|g| g.file_name()).map(|n| n == "DesktopShepherd-drop").unwrap_or(false);
        let kept_dirs: std::collections::HashSet<std::path::PathBuf> =
            files.iter().filter_map(|f| std::path::Path::new(f).parent().map(|p| p.to_path_buf())).filter(|p| is_kept(p)).collect();
        let files: Vec<String> = files.into_iter().filter(|f| std::path::Path::new(f).exists()).collect();
        let before = list_dir(&dest);
        let sources = files.clone();
        let flags = FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION;
        let mut to_move = Vec::new();
        let mut to_copy = Vec::new();
        let mut to_link = Vec::new();
        let mut kept_files = Vec::new();
        for f in files {
            let kept = std::path::Path::new(&f).parent().map(|p| is_kept(p)).unwrap_or(false);
            match op {
                _ if kept => kept_files.push(f),
                Some(DropOp::Move) => to_move.push(f),
                Some(DropOp::Copy) => to_copy.push(f),
                Some(DropOp::Link) => to_link.push(f),
                None if same_drive(&f, &dest) => to_move.push(f),
                None => to_copy.push(f),
            }
        }
        let mut undo = Undo::default();
        if !to_move.is_empty() {
            let ok = file_op(FO_MOVE, &to_move, Some(&dest), flags);
            crate::storage::log_line(&format!("drop: moving {} item(s) to {dest}: ok={ok}", to_move.len()));
        }
        if !kept_files.is_empty() {
            let _ = file_op(FO_MOVE, &kept_files, Some(&dest), flags);
        }
        if !to_copy.is_empty() {
            let ok = file_op(FO_COPY, &to_copy, Some(&dest), flags);
            crate::storage::log_line(&format!("drop: copying {} item(s) to {dest}: ok={ok}", to_copy.len()));
        }
        for f in &to_link {
            let ok = make_shortcut(f, &dest);
            crate::storage::log_line(&format!("drop: shortcut in {dest}: ok={ok}"));
        }
        for d in kept_dirs {
            let _ = std::fs::remove_dir(d); // only if empty
        }
        let landed: Vec<String> = std::fs::read_dir(&dest)
            .map(|rd| rd.flatten().map(|e| e.path().to_string_lossy().to_string()).filter(|p| !before.contains(&p.to_lowercase())).collect())
            .unwrap_or_default();
        // For Undo: where each moved file went; everything else new was created (copies,
        // shortcuts, files unpacked from an archive).
        let mut unmatched = landed.clone();
        for f in &to_move {
            if let Some(to) = take_match(f, &mut unmatched) {
                undo.moved.push((f.clone(), to));
            }
        }
        undo.created = only_from(unmatched, &sources);
        push_undo(undo);
        done(landed);
    });
}

/// Whether a new file called `new_name` plausibly came from one of the `sources` (paths or
/// names): same name, "name (2)", "name - Copy", "name - Shortcut" or "name.lnk". Keeps Undo
/// from recycling unrelated files that arrived meanwhile (e.g. a browser download).
fn came_from(new_name: &str, sources: &[String]) -> bool {
    let new_name = new_name.to_lowercase();
    let new_p = std::path::Path::new(&new_name);
    let new_stem = new_p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let new_ext = new_p.extension().map(|s| s.to_string_lossy().to_string());
    sources.iter().any(|s| {
        let sp = std::path::Path::new(s);
        let Some(name) = sp.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return false };
        let stem = sp.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let ext = sp.extension().map(|n| n.to_string_lossy().to_lowercase());
        new_name == name
            || (new_stem.starts_with(&format!("{stem} (")) && new_stem.ends_with(')') && new_ext == ext)
            || new_name.starts_with(&format!("{stem} - "))
            || new_name.starts_with(&format!("{name} - "))
            || new_name == format!("{stem}.lnk")
            || new_name == format!("{name}.lnk")
            || (new_ext.as_deref() == Some("lnk") && new_stem.starts_with(&format!("{stem} (")) && new_stem.ends_with(')'))
    })
}

/// The ones of `paths` that plausibly came from `sources` (see `came_from`).
fn only_from(paths: Vec<String>, sources: &[String]) -> Vec<String> {
    paths
        .into_iter()
        .filter(|p| std::path::Path::new(p).file_name().map(|n| came_from(&n.to_string_lossy(), sources)).unwrap_or(false))
        .collect()
}

/// Lower-case paths of what is in a folder now.
fn list_dir(d: &str) -> std::collections::HashSet<String> {
    std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.path().to_string_lossy().to_lowercase()).collect()).unwrap_or_default()
}

/// The new path `from` got in its new folder (same name, or "name (2)" after a name clash),
/// taken out of `landed`.
fn take_match(from: &str, landed: &mut Vec<String>) -> Option<String> {
    let p = std::path::Path::new(from);
    let name = p.file_name()?.to_string_lossy().to_lowercase();
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ext = p.extension().map(|s| s.to_string_lossy().to_lowercase());
    let file_of = |l: &String| std::path::Path::new(l).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let pos = landed.iter().position(|l| file_of(l) == name).or_else(|| {
        landed.iter().position(|l| {
            let lp = std::path::Path::new(l);
            let ls = lp.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            ls.starts_with(&format!("{stem} (")) && lp.extension().map(|s| s.to_string_lossy().to_lowercase()) == ext
        })
    })?;
    Some(landed.remove(pos))
}

/// What one file operation did, so Ctrl+Z can reverse it, like on the desktop.
#[derive(Clone, Debug, Default)]
pub struct Undo {
    /// (where it was, where it went)
    pub moved: Vec<(String, String)>,
    /// New files and folders (copies, shortcuts, New folder…): Undo sends them to the Recycle Bin.
    pub created: Vec<String>,
    /// Sent to the Recycle Bin: Undo brings them back.
    pub recycled: Vec<String>,
    /// (old path, new path)
    pub renamed: Option<(String, String)>,
}

impl Undo {
    fn is_empty(&self) -> bool {
        self.moved.is_empty() && self.created.is_empty() && self.recycled.is_empty() && self.renamed.is_none()
    }
}

/// Paths Ctrl+Z gave back their old name or place (new path, old path), for the boxes to follow
/// (`take_undone`), so an icon stays in its box instead of showing up as a new desktop item.
static UNDONE: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// The paths Ctrl+Z put back since the last call (new path, old path).
pub fn take_undone() -> Vec<(String, String)> {
    UNDONE.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
}

/// What a file or folder looked like (folder or not, size, last change), to tell that nothing has
/// touched it since.
type Stamp = (bool, u64, Option<std::time::SystemTime>);

/// What is at `p` now (None = nothing).
fn stamp(p: &str) -> Option<Stamp> {
    std::fs::symlink_metadata(p).ok().map(|m| (m.is_dir(), m.len(), m.modified().ok()))
}

/// What one Ctrl+Z did, so Ctrl+Y can do it again: only what really happened.
#[derive(Clone, Debug, Default)]
struct Redo {
    /// (where Undo put it, where it goes again, what it looked like there)
    moved: Vec<(String, String, Stamp)>,
    /// (the old name it has again, the new name, what it looked like)
    renamed: Option<(String, String, Stamp)>,
    /// New items Undo sent to the Recycle Bin (path, entries for it in the bin then): Redo brings them back.
    recycled: Vec<(String, usize)>,
    /// Items Undo brought back from the Recycle Bin: Redo deletes them again.
    restored: Vec<(String, Stamp)>,
}

impl Redo {
    fn is_empty(&self) -> bool {
        self.moved.is_empty() && self.renamed.is_none() && self.recycled.is_empty() && self.restored.is_empty()
    }
}

/// Whether everything is still as Undo left it, so Redo can't lose or overwrite anything: each file
/// is where Undo put it and unchanged, each place it goes to is free (and its folder there), and the
/// Recycle Bin holds what it held. `now` says what is at a path, `in_bin` how many entries the bin
/// has for it.
fn may_redo(r: &Redo, now: impl Fn(&str) -> Option<Stamp>, in_bin: impl Fn(&str) -> usize) -> bool {
    let folder_there = |p: &str| std::path::Path::new(p).parent().and_then(|d| now(&d.to_string_lossy())).is_some_and(|s| s.0);
    r.moved.iter().chain(&r.renamed).all(|(at, to, was)| now(at.as_str()).as_ref() == Some(was) && now(to.as_str()).is_none() && folder_there(to.as_str()))
        && r.restored.iter().all(|(p, was)| now(p.as_str()).as_ref() == Some(was))
        && r.recycled.iter().all(|(p, n)| now(p.as_str()).is_none() && in_bin(p.as_str()) == *n && *n > 0)
}

/// The operations Ctrl+Z can still reverse and Ctrl+Y can still do again, newest last (at most 30).
struct History {
    undo: Vec<Undo>,
    redo: Vec<Redo>,
    /// Counts new operations: after one, what was undone before it can't be done again.
    changes: u64,
}

impl History {
    const fn new() -> Self {
        History { undo: Vec::new(), redo: Vec::new(), changes: 0 }
    }

    /// A new operation: nothing undone before it can be redone.
    fn push(&mut self, u: Undo) {
        if u.is_empty() {
            return;
        }
        self.changes += 1;
        self.redo.clear();
        self.redone(u);
    }

    /// An operation that was redone: it can be undone again, and the rest can still be redone.
    fn redone(&mut self, u: Undo) {
        if u.is_empty() {
            return;
        }
        self.undo.push(u);
        let n = self.undo.len();
        if n > 30 {
            self.undo.drain(..n - 30);
        }
    }

    /// The operation to reverse, and `changes` as it is now (for `undone`).
    fn take_undo(&mut self) -> Option<(Undo, u64)> {
        self.undo.pop().map(|u| (u, self.changes))
    }

    /// What an Undo started at `since` did. Dropped if something new happened while it ran.
    fn undone(&mut self, r: Redo, since: u64) {
        if since == self.changes && !r.is_empty() {
            self.redo.push(r);
        }
    }
}

static HISTORY: std::sync::Mutex<History> = std::sync::Mutex::new(History::new());

/// Remembers a file operation for Ctrl+Z.
pub fn push_undo(u: Undo) {
    if let Ok(mut h) = HISTORY.lock() {
        h.push(u);
    }
}

/// Ctrl+Z: reverses the newest file operation DesktopShepherd did (moves back, sends new files to
/// the Recycle Bin, renames back, restores from the Recycle Bin). Then calls `done`. False if
/// there was nothing to undo.
pub fn undo_last(done: impl FnOnce() + Send + 'static) -> bool {
    let Some((u, since)) = HISTORY.lock().ok().and_then(|mut h| h.take_undo()) else { return false };
    // Counts as busy until done, so the boxes don't take a file put back for a new desktop item
    // (`adopt_loose_items` waits) before they've followed it (`take_undone`).
    let busy = Busy::start();
    let _ = std::thread::Builder::new().name("undo".into()).spawn(move || {
        let _busy = busy;
        let _com = ComGuard::new();
        let mut redo = Redo::default();
        for (from, to) in &u.moved {
            // Back to where it was, unless something with that name is there now.
            if std::path::Path::new(to).exists() && !std::path::Path::new(from).exists() {
                if file_op(FO_MOVE, std::slice::from_ref(to), Some(from), FOF_MULTIDESTFILES | FOF_ALLOWUNDO) {
                    if let Ok(mut v) = UNDONE.lock() {
                        v.push((to.clone(), from.clone()));
                    }
                    if let Some(s) = stamp(from) {
                        redo.moved.push((from.clone(), to.clone(), s));
                    }
                }
            }
        }
        let created: Vec<String> = u.created.iter().filter(|p| std::path::Path::new(p).exists()).cloned().collect();
        if !created.is_empty() {
            let before = bin_counts(&created);
            let _ = file_op(FO_DELETE, &created, None, FOF_ALLOWUNDO);
            // Only what is surely in the bin can be brought back by Redo.
            if let (Some(before), Some(after)) = (before, bin_counts(&created)) {
                for (i, p) in created.iter().enumerate() {
                    if stamp(p).is_none() && after.get(i) > before.get(i) {
                        redo.recycled.push((p.clone(), after[i]));
                    }
                }
            }
        }
        if let Some((old, new)) = &u.renamed {
            if std::path::Path::new(new).exists() && !std::path::Path::new(old).exists() {
                if std::fs::rename(new, old).is_ok() {
                    if let Ok(mut v) = UNDONE.lock() {
                        v.push((new.clone(), old.clone()));
                    }
                    redo.renamed = stamp(old).map(|s| (old.clone(), new.clone(), s));
                }
            }
        }
        if !u.recycled.is_empty() {
            let missing: Vec<&String> = u.recycled.iter().filter(|p| stamp(p).is_none()).collect();
            let n = restore_from_recycle_bin(&u.recycled);
            redo.restored = missing.into_iter().filter_map(|p| stamp(p).map(|s| (p.clone(), s))).collect();
            crate::storage::log_line(&format!("undo: restored {n} of {} item(s) from the Recycle Bin", u.recycled.len()));
        }
        if let Ok(mut h) = HISTORY.lock() {
            h.undone(redo, since);
        }
        crate::storage::log_line("undo: done");
        done();
    });
    true
}

/// A Ctrl+Y was refused: something had changed since the Ctrl+Z.
static REDO_REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True once after a refused Ctrl+Y.
pub fn take_redo_refused() -> bool {
    REDO_REFUSED.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// Ctrl+Y: does again what the newest Ctrl+Z reversed. If anything has changed since, nothing is
/// touched and nothing more can be redone (`take_redo_refused`). Then calls `done`. False if there
/// was nothing to redo.
pub fn redo_last(done: impl FnOnce() + Send + 'static) -> bool {
    let Some(r) = HISTORY.lock().ok().and_then(|mut h| h.redo.pop()) else { return false };
    let busy = Busy::start();
    let _ = std::thread::Builder::new().name("redo".into()).spawn(move || {
        let _busy = busy;
        let _com = ComGuard::new();
        let back: Vec<String> = r.recycled.iter().map(|x| x.0.clone()).collect();
        let bin = if back.is_empty() { None } else { bin_counts(&back) };
        let in_bin = |p: &str| back.iter().position(|b| b == p).and_then(|i| bin.as_ref().and_then(|c| c.get(i).copied())).unwrap_or(0);
        let mut u = Undo::default();
        if may_redo(&r, stamp, in_bin) {
            for (at, to, _) in &r.moved {
                if stamp(to).is_none() && file_op(FO_MOVE, std::slice::from_ref(at), Some(to), FOF_MULTIDESTFILES | FOF_ALLOWUNDO) && stamp(to).is_some() {
                    if let Ok(mut v) = UNDONE.lock() {
                        v.push((at.clone(), to.clone()));
                    }
                    u.moved.push((at.clone(), to.clone()));
                }
            }
            if let Some((at, to, _)) = &r.renamed {
                // (A rename would replace a file that is there: looked at again just before.)
                if stamp(to).is_none() && std::fs::rename(at, to).is_ok() {
                    if let Ok(mut v) = UNDONE.lock() {
                        v.push((at.clone(), to.clone()));
                    }
                    u.renamed = Some((at.clone(), to.clone()));
                }
            }
            if !r.restored.is_empty() {
                let paths: Vec<String> = r.restored.iter().map(|x| x.0.clone()).collect();
                let before = bin_counts(&paths);
                let _ = file_op(FO_DELETE, &paths, None, FOF_ALLOWUNDO | FOF_WANTNUKEWARNING);
                let gone: Vec<bool> = paths.iter().map(|p| stamp(p).is_none()).collect();
                if gone.contains(&true) {
                    let after = bin_counts(&paths);
                    u.recycled = went_to_bin(paths, &gone, before.as_deref(), after.as_deref());
                }
            }
            if !back.is_empty() {
                restore_from_recycle_bin(&back);
                u.created = back.iter().filter(|p| stamp(p).is_some()).cloned().collect();
            }
            if let Ok(mut h) = HISTORY.lock() {
                h.redone(u);
            }
            crate::storage::log_line("redo: done");
        } else {
            if let Ok(mut h) = HISTORY.lock() {
                h.redo.clear();
            }
            REDO_REFUSED.store(true, std::sync::atomic::Ordering::SeqCst);
            crate::storage::log_line("redo: something changed since the undo, nothing done");
        }
        done();
    });
    true
}

/// One thing in the Recycle Bin.
struct BinItem {
    pidl: *mut windows::Win32::UI::Shell::Common::ITEMIDLIST,
    /// The folder it was deleted from.
    from: String,
    name: String,
    /// When it was deleted.
    when: f64,
}

impl Drop for BinItem {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(self.pidl as *const _)) };
    }
}

/// The Recycle Bin and the things in it whose name is `wanted` (the other columns of the rest are
/// not read: that is the slow part). None if it can't be read. Call with COM started.
fn bin_items(wanted: impl Fn(&str) -> bool) -> Option<(windows::Win32::UI::Shell::IShellFolder, Vec<BinItem>)> {
    use windows::core::Interface;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
    use windows::Win32::UI::Shell::{
        FOLDERID_RecycleBinFolder, IEnumIDList, IShellFolder, IShellFolder2, SHGetDesktopFolder, SHGetKnownFolderIDList, KF_FLAG_DEFAULT, SHCONTF_NONFOLDERS, SHCONTF_FOLDERS, SHGDN_INFOLDER,
    };
    // The Recycle Bin's "Deleted from" and "Date deleted" columns.
    const RECYCLE: windows::core::GUID = windows::core::GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871);
    let deleted_from = PROPERTYKEY { fmtid: RECYCLE, pid: 2 };
    let date_deleted = PROPERTYKEY { fmtid: RECYCLE, pid: 3 };
    unsafe {
        let bin_pidl = SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT.0 as u32, None).ok()?;
        let Ok(desktop) = SHGetDesktopFolder() else {
            windows::Win32::System::Com::CoTaskMemFree(Some(bin_pidl as *const _));
            return None;
        };
        let bin: Option<IShellFolder> = desktop.BindToObject(bin_pidl, None).ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(bin_pidl as *const _));
        let bin = bin?;
        let bin2 = bin.cast::<IShellFolder2>().ok()?;
        let mut list: Option<IEnumIDList> = None;
        if bin.EnumObjects(None, (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32, &mut list).is_err() {
            return None;
        }
        let list = list?;
        let mut items: Vec<BinItem> = Vec::new();
        loop {
            let mut one = [std::ptr::null_mut::<ITEMIDLIST>(); 1];
            let mut got = 0u32;
            if list.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            let pidl = one[0];
            let mut sr = windows::Win32::UI::Shell::Common::STRRET::default();
            let name = if bin.GetDisplayNameOf(pidl, SHGDN_INFOLDER, &mut sr).is_ok() {
                let mut buf = [0u16; 520];
                if windows::Win32::UI::Shell::StrRetToBufW(&mut sr, Some(pidl), &mut buf).is_ok() {
                    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            if !wanted(&name) {
                windows::Win32::System::Com::CoTaskMemFree(Some(pidl as *const _));
                continue;
            }
            let text = |key: &PROPERTYKEY| -> String {
                bin2.GetDetailsEx(pidl, key).ok().and_then(|v| windows::Win32::System::Variant::VariantToStringAlloc(&v).ok()).map(|s| {
                    let out = s.to_string().unwrap_or_default();
                    windows::Win32::System::Com::CoTaskMemFree(Some(s.0 as *const _));
                    out
                }).unwrap_or_default()
            };
            let from = text(&deleted_from);
            let when = bin2.GetDetailsEx(pidl, &date_deleted).ok().and_then(|v| windows::Win32::System::Variant::VariantToDouble(&v).ok()).unwrap_or(0.0);
            items.push(BinItem { pidl, from, name, when });
        }
        Some((bin, items))
    }
}

/// How two "deleted from" folders are compared.
fn norm_folder(s: &str) -> String {
    s.trim_end_matches(['\\', '/']).to_lowercase()
}

/// For each path, how many things in the Recycle Bin could be it (same folder and name).
fn bin_counts(paths: &[String]) -> Option<Vec<usize>> {
    let (_, items) = bin_items(|name| paths.iter().any(|p| bin_name_matches(name, p)))?;
    Some(
        paths
            .iter()
            .map(|p| {
                let parent = std::path::Path::new(p).parent().map(|x| norm_folder(&x.to_string_lossy())).unwrap_or_default();
                items.iter().filter(|it| norm_folder(&it.from) == parent && bin_name_matches(&it.name, p)).count()
            })
            .collect(),
    )
}

/// Brings items back from the Recycle Bin by their original paths (the newest deleted one for
/// each), with Windows' own "Restore". Returns how many were found.
pub fn restore_from_recycle_bin(paths: &[String]) -> usize {
    use windows::core::PCSTR;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{IContextMenu, CMF_NORMAL, CMINVOKECOMMANDINFO};
    use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu};
    let stem = |s: &str| std::path::Path::new(s).file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    unsafe {
        let Some((bin, items)) = bin_items(|_| true) else { return 0 };
        // For each path: the newest deleted item from that folder with that name.
        let mut chosen: Vec<*const ITEMIDLIST> = Vec::new();
        for p in paths {
            let path = std::path::Path::new(p);
            let parent = path.parent().map(|x| norm_folder(&x.to_string_lossy())).unwrap_or_default();
            let full = path.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            // Items of that folder not taken by an earlier path; newest deleted first choice.
            let free = |it: &&BinItem| norm_folder(&it.from) == parent && !chosen.contains(&(it.pidl as *const _));
            let newest = |a: &&BinItem, b: &&BinItem| a.when.partial_cmp(&b.when).unwrap_or(std::cmp::Ordering::Equal);
            // An exact name always wins. Only a bin entry shown without an extension ("foo", as
            // Explorer does when it hides extensions) may match by name without the extension.
            let exact = items.iter().filter(free).filter(|it| it.name.to_lowercase() == full).max_by(newest);
            let best = exact.or_else(|| {
                items
                    .iter()
                    .filter(free)
                    .filter(|it| std::path::Path::new(&it.name).extension().is_none() && it.name.to_lowercase() == stem(p))
                    .max_by(newest)
            });
            if let Some(it) = best {
                if !chosen.contains(&(it.pidl as *const _)) {
                    chosen.push(it.pidl as *const _);
                }
            }
        }
        let mut restored = 0;
        if !chosen.is_empty() {
            if let Ok(cm) = bin.GetUIObjectOf::<_, IContextMenu>(None, &chosen, None) {
                if let Ok(menu) = CreatePopupMenu() {
                    let _ = cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL);
                    let info = CMINVOKECOMMANDINFO { cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32, lpVerb: PCSTR(b"undelete\0".as_ptr()), nShow: 1, ..Default::default() };
                    if cm.InvokeCommand(&info).is_ok() {
                        restored = chosen.len();
                    }
                    let _ = DestroyMenu(menu);
                }
            }
        }
        restored
    }
}

/// A free name in `dir`: `base` + `ext`, or with " (2)", " (3)"... added.
pub fn free_name(dir: &str, base: &str, ext: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(dir);
    let first = d.join(format!("{base}{ext}"));
    if !first.exists() {
        return first;
    }
    (2..1000).map(|n| d.join(format!("{base} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// Makes a shortcut to `target` in folder `dir` ("name - Shortcut.lnk", like Windows). Call on
/// a thread with COM started.
pub fn make_shortcut(target: &str, dir: &str) -> bool {
    make_shortcut_file(target, dir).is_some()
}

/// Like `make_shortcut`, giving the path of the shortcut file made.
pub fn make_shortcut_file(target: &str, dir: &str) -> Option<std::path::PathBuf> {
    // A shortcut to a shortcut is a copy of it (that is what Windows does, e.g. dragging an app
    // from Start to the desktop), with the same name.
    if target.to_lowercase().ends_with(".lnk") {
        let p = std::path::Path::new(target);
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let dest = free_name(dir, &stem, ".lnk");
        return std::fs::copy(target, &dest).is_ok().then_some(dest);
    }
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let p = std::path::Path::new(target);
    let stem = p.file_stem().or(p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let name = crate::i18n::tf("{} - Shortcut", &[&stem]);
    let lnk = free_name(dir, &name, ".lnk");
    unsafe {
        let link = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.SetPath(&HSTRING::from(target)).ok()?;
        let file = link.cast::<IPersistFile>().ok()?;
        file.Save(&HSTRING::from(lnk.as_os_str()), true).ok()?;
        Some(lnk)
    }
}

#[cfg(test)]
mod redo_tests {
    use super::{may_redo, History, Redo, Stamp, Undo};

    const FILE: Stamp = (false, 3, None);
    const DIR: Stamp = (true, 0, None);

    /// A pretend disk: the folders "d" and "e" and the files given.
    fn disk<'a>(files: &'a [(&'a str, Stamp)]) -> impl Fn(&str) -> Option<Stamp> + 'a {
        move |p| if p == "d" || p == "e" { Some(DIR) } else { files.iter().find(|f| f.0 == p).map(|f| f.1) }
    }

    #[test]
    fn redo_needs_the_file_untouched_and_the_target_free() {
        let r = Redo { moved: vec![("d/a".into(), "e/a".into(), FILE)], ..Default::default() };
        let none = |_: &str| 0;
        assert!(may_redo(&r, disk(&[("d/a", FILE)]), none));
        // Something is at the target: never overwritten.
        assert!(!may_redo(&r, disk(&[("d/a", FILE), ("e/a", FILE)]), none));
        // Changed or gone since the undo.
        assert!(!may_redo(&r, disk(&[("d/a", (false, 4, None))]), none));
        assert!(!may_redo(&r, disk(&[]), none));
        // The target's folder is gone.
        let lost = Redo { moved: vec![("d/a".into(), "gone/a".into(), FILE)], ..Default::default() };
        assert!(!may_redo(&lost, disk(&[("d/a", FILE)]), none));
        let renamed = Redo { renamed: Some(("d/a".into(), "d/b".into(), FILE)), ..Default::default() };
        assert!(may_redo(&renamed, disk(&[("d/a", FILE)]), none));
        assert!(!may_redo(&renamed, disk(&[("d/a", FILE), ("d/b", FILE)]), none));
    }

    #[test]
    fn redo_of_deletes_and_new_items_checks_the_bin_and_the_file() {
        let again = Redo { restored: vec![("d/a".into(), FILE)], ..Default::default() };
        assert!(may_redo(&again, disk(&[("d/a", FILE)]), |_| 0));
        // Edited since it came back: not deleted again.
        assert!(!may_redo(&again, disk(&[("d/a", (false, 9, None))]), |_| 0));
        let back = Redo { recycled: vec![("d/n".into(), 2)], ..Default::default() };
        assert!(may_redo(&back, disk(&[]), |_| 2));
        assert!(!may_redo(&back, disk(&[("d/n", FILE)]), |_| 2));
        // The bin was emptied, or got another one of that name.
        assert!(!may_redo(&back, disk(&[]), |_| 0));
        assert!(!may_redo(&back, disk(&[]), |_| 3));
    }

    #[test]
    fn a_new_operation_ends_what_could_be_redone() {
        let op = || Undo { created: vec!["x".into()], ..Default::default() };
        let done = || Redo { restored: vec![("x".into(), FILE)], ..Default::default() };
        let mut h = History::new();
        h.push(op());
        let (_, since) = h.take_undo().expect("one to undo");
        h.undone(done(), since);
        assert_eq!(h.redo.len(), 1);
        // Redone ones can be undone again without losing the rest.
        h.redone(op());
        assert_eq!((h.undo.len(), h.redo.len()), (1, 1));
        h.push(op());
        assert!(h.redo.is_empty());
        // Something new while the undo ran: nothing to redo.
        let (_, since) = h.take_undo().expect("one to undo");
        h.push(op());
        h.undone(done(), since);
        assert!(h.redo.is_empty());
        // An empty operation changes nothing.
        let n = h.changes;
        h.push(Undo::default());
        assert_eq!(h.changes, n);
    }
}

#[cfg(test)]
mod bin_tests {
    use super::{bin_name_matches, went_to_bin};

    #[test]
    fn only_what_reached_the_bin_is_remembered() {
        let p: Vec<String> = ["kept", "binned", "for good"].iter().map(|s| s.to_string()).collect();
        let gone = [false, true, true];
        // "for good" already had an older namesake in the bin and gained none.
        assert_eq!(went_to_bin(p.clone(), &gone, Some(&[0, 0, 1]), Some(&[0, 1, 1])), vec!["binned"]);
        // The bin can't be read: everything that is gone.
        assert_eq!(went_to_bin(p, &gone, None, Some(&[0, 1, 1])), vec!["binned", "for good"]);
    }

    #[test]
    fn bin_names() {
        assert!(bin_name_matches("A.txt", r"C:/d/a.TXT"));
        assert!(bin_name_matches("a", r"C:/d/a.lnk"));
        assert!(!bin_name_matches("a.doc", r"C:/d/a.txt"));
    }
}

#[cfg(test)]
mod drop_tests {
    use super::same_drive;

    #[test]
    fn drive_comparison() {
        assert!(same_drive(r"C:\Users\a\AppData\Local\Temp\7zE1\x.txt", r"c:\Users\a\Desktop"));
        assert!(!same_drive(r"D:\x.txt", r"C:\Users\a\Desktop"));
        assert!(!same_drive(r"\server\share\x.txt", r"C:\Users\a\Desktop"));
    }
}

/// Copies files or folders into `dest` without any window (waits until done). Used while a
/// drop is happening, so it must not show anything that needs a click.
pub fn copy_silently(files: &[String], dest: &str) -> bool {
    const FOF_SILENT: u16 = 0x04;
    const FOF_NOCONFIRMATION: u16 = 0x10;
    const FOF_NOERRORUI: u16 = 0x400;
    file_op(FO_COPY, files, Some(dest), FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_RENAMEONCOLLISION)
}


/// Deletes files for good (not to the Recycle Bin). Windows asks for confirmation first, as
/// Shift+Delete on the desktop does. Then calls `done`.
pub fn delete_permanently(paths: Vec<String>, done: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("delete".into()).spawn(move || {
        let _com = ComGuard::new();
        let _ = file_op(FO_DELETE, &paths, None, 0);
        done();
    });
}

/// Windows' Properties window for a file or folder (it runs on its own; returns at once).
pub fn show_properties(path: &str) {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::{SHObjectProperties, SHOP_FILEPATH};
    unsafe {
        let _ = SHObjectProperties(HWND::default(), SHOP_FILEPATH, &HSTRING::from(path), None);
    }
}

/// Where a shortcut (.lnk) points: the path it recorded and whether that was a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkTarget {
    pub path: String,
    pub is_dir: bool,
}

/// Reads a shortcut file (what it recorded when made: the network or a cloud file behind it is
/// never touched). Call on a thread with COM started. None if it isn't a readable shortcut.
pub(crate) fn read_link(lnk: &str) -> Option<LinkTarget> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, WIN32_FIND_DATAW};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(lnk), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        let mut fd = WIN32_FIND_DATAW::default();
        const SLGP_RAWPATH: u32 = 0x4;
        link.GetPath(&mut buf, &mut fd, SLGP_RAWPATH).ok()?;
        let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        let path = String::from_utf16_lossy(&buf[..n]);
        (!path.is_empty()).then(|| LinkTarget { path, is_dir: fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 })
    }
}

/// Shortcuts already read: lower-case path -> (the shortcut's modified time, what it points to).
static LINKS: std::sync::Mutex<Option<std::collections::HashMap<String, (u64, Option<LinkTarget>)>>> = std::sync::Mutex::new(None);
static LINKS_READ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Counts the shortcuts read so far (changes whenever the background reader learns one).
pub fn links_rev() -> u64 {
    LINKS_READ.load(std::sync::atomic::Ordering::Relaxed)
}

/// The one helper thread that reads shortcuts (started on first use, lives on).
static LINK_READER: std::sync::Mutex<Option<std::sync::mpsc::Sender<(String, u64)>>> = std::sync::Mutex::new(None);

/// Where shortcut `lnk` points (`modified`: the shortcut's modified time, so an edited shortcut
/// is read again). Never waits: `Some(answer)` once known, None while the helper thread is
/// still reading it (the app is woken when it's done).
pub fn link_target(lnk: &str, modified: u64) -> Option<Option<LinkTarget>> {
    if !lnk.to_lowercase().ends_with(".lnk") {
        return Some(None);
    }
    let key = lnk.to_lowercase();
    if let Ok(l) = LINKS.lock() {
        if let Some((m, t)) = l.as_ref().and_then(|l| l.get(&key)) {
            if *m == modified {
                return Some(t.clone());
            }
        }
    }
    let Ok(mut reader) = LINK_READER.lock() else { return Some(None) };
    if reader.is_none() {
        let (tx, rx) = std::sync::mpsc::channel::<(String, u64)>();
        let started = std::thread::Builder::new().name("shortcut-reader".into()).spawn(move || {
            let _com = ComGuard::new();
            while let Ok((lnk, modified)) = rx.recv() {
                let key = lnk.to_lowercase();
                let known = LINKS.lock().ok().and_then(|l| l.as_ref().and_then(|l| l.get(&key)).map(|(m, _)| *m == modified)).unwrap_or(false);
                if known {
                    continue;
                }
                let t = read_link(&lnk);
                if let Ok(mut l) = LINKS.lock() {
                    l.get_or_insert_with(Default::default).insert(key, (modified, t));
                }
                LINKS_READ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                crate::runloop::wake_after(std::time::Duration::ZERO);
            }
        });
        if started.is_err() {
            return Some(None);
        }
        *reader = Some(tx);
    }
    if let Some(tx) = reader.as_ref() {
        let _ = tx.send((lnk.to_string(), modified));
    }
    None
}

#[cfg(test)]
mod undo_tests {
    /// Recycle a throwaway file, then Undo: it must come back. Uses the real Recycle Bin, so
    /// it is run by hand: --ignored --nocapture.
    #[test]
    #[ignore]
    fn undo_restores_from_recycle_bin_and_moves_back() {
        let _com = super::ComGuard::new();
        let dir = std::env::temp_dir().join("ds-undo-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("dest")).unwrap();
        let f = dir.join("undo me.txt");
        std::fs::write(&f, b"x").unwrap();
        let p = f.to_string_lossy().to_string();
        assert!(super::file_op(super::FO_DELETE, std::slice::from_ref(&p), None, super::FOF_ALLOWUNDO | 0x10 | 0x4));
        assert!(!f.exists());
        super::push_undo(super::Undo { recycled: vec![p.clone()], ..Default::default() });
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(super::undo_last(move || {
            let _ = tx.send(());
        }));
        rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        println!("restored from the Recycle Bin: {}", f.exists());
        assert!(f.exists());
        // A move, undone.
        let (tx, rx) = std::sync::mpsc::channel();
        let dest = dir.join("dest").to_string_lossy().to_string();
        super::drop_into(vec![p.clone()], dest.clone(), Some(crate::droptarget::DropOp::Move), move |landed| {
            let _ = tx.send(landed);
        });
        let landed = rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        println!("moved to: {landed:?}");
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(super::undo_last(move || {
            let _ = tx.send(());
        }));
        rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        println!("moved back: {}", f.exists());
        assert!(f.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// How many drops and pastes are still copying or moving files.
static IN_FLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Counts one drop or paste in progress while it lives.
struct Busy;

impl Busy {
    fn start() -> Busy {
        IN_FLIGHT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Whether a drop or paste is still copying or moving files (their new desktop items are about
/// to be placed in the box they were dropped on).
/// Deletes our own leftover temp folders older than one day (by modified time): the update
/// downloads (`DesktopShepherd-update-*`) and the rescued archive-tool drops
/// (`DesktopShepherd-drop\<stamp>`). All errors are ignored; meant for a background thread.
pub fn sweep_old_temp() {
    // (The program an update replaced, if it was still in use then.)
    crate::install::sweep_replaced(&crate::install::install_dir());
    let limit = std::time::Duration::from_secs(24 * 3600);
    let now = std::time::SystemTime::now();
    let old = |p: &std::path::Path| -> bool {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .map(|age| age > limit)
            .unwrap_or(false)
    };
    let temp = std::env::temp_dir();
    if let Ok(rd) = std::fs::read_dir(&temp) {
        for e in rd.flatten() {
            let p = e.path();
            let is_update = e.file_name().to_string_lossy().starts_with("DesktopShepherd-update-");
            if is_update && p.is_dir() && old(&p) {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
    }
    let drop_root = temp.join("DesktopShepherd-drop");
    if let Ok(rd) = std::fs::read_dir(&drop_root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && old(&p) {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
    }
}

pub fn busy() -> bool {
    IN_FLIGHT.load(std::sync::atomic::Ordering::SeqCst) > 0
}

/// Files dropped on a program's icon: the program opens them (like on the desktop). On a
/// helper thread, so a slow start never holds up the boxes.
pub fn open_with(program: &str, files: &[String]) {
    let program = program.to_string();
    let args: String = files.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(" ");
    let _ = std::thread::Builder::new().name("open-with".into()).spawn(move || {
        use windows::core::HSTRING;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        // The program may come to the front (it would otherwise open behind the boxes), like in desktop::open_item.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
        }
        let _com = ComGuard::new();
        let dir = std::path::Path::new(&program).parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
        let r = unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(program.as_str()), &HSTRING::from(args.as_str()), &HSTRING::from(dir.as_str()), SW_SHOWNORMAL) };
        crate::storage::log_line(&format!("opened dropped files with a program: {}", r.0 as isize > 32));
        crate::desktop::ask_stack_check();
    });
}

/// Windows' name for a kind of file ("Text Document", "Application"...), by extension, from
/// the type information only (the file isn't opened). Remembered per extension.
fn type_name(ext: &str, is_dir: bool) -> String {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES};
    static TYPES: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);
    let key = if is_dir { "<folder>".to_string() } else { ext.to_lowercase() };
    if let Some(t) = TYPES.lock().ok().and_then(|t| t.as_ref().and_then(|t| t.get(&key).cloned())) {
        return t;
    }
    let mut info = SHFILEINFOW::default();
    let (name, attr) = if is_dir { ("folder".to_string(), FILE_ATTRIBUTE_DIRECTORY) } else { (format!("x.{ext}"), FILE_ATTRIBUTE_NORMAL) };
    let ok = unsafe { SHGetFileInfoW(&HSTRING::from(name), attr, Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) } != 0;
    let t = if ok { String::from_utf16_lossy(&info.szTypeName[..info.szTypeName.iter().position(|c| *c == 0).unwrap_or(0)]) } else { String::new() };
    if let Ok(mut m) = TYPES.lock() {
        m.get_or_insert_with(Default::default).insert(key, t.clone());
    }
    t
}

/// A size the way File Explorer writes it ("1.5 KB", in the person's language).
pub fn size_text(bytes: u64) -> String {
    use windows::Win32::UI::Shell::{StrFormatByteSizeEx, SFBS_FLAGS_ROUND_TO_NEAREST_DISPLAYED_DIGIT};
    let mut buf = [0u16; 64];
    if unsafe { StrFormatByteSizeEx(bytes, SFBS_FLAGS_ROUND_TO_NEAREST_DISPLAYED_DIGIT, &mut buf) }.is_ok() {
        String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
    } else {
        format!("{bytes} B")
    }
}

/// A date and time the way Windows writes them for this person (short date, time without seconds).
pub fn date_text(unix_secs: u64) -> String {
    use chrono::{Datelike, TimeZone, Timelike};
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS};
    let Some(t) = chrono::Local.timestamp_opt(unix_secs as i64, 0).single() else { return String::new() };
    let st = SYSTEMTIME { wYear: t.year() as u16, wMonth: t.month() as u16, wDay: t.day() as u16, wDayOfWeek: t.weekday().num_days_from_sunday() as u16, wHour: t.hour() as u16, wMinute: t.minute() as u16, wSecond: t.second() as u16, wMilliseconds: 0 };
    let mut d = [0u16; 64];
    let mut h = [0u16; 64];
    unsafe {
        let nd = GetDateFormatEx(None, DATE_SHORTDATE, Some(&st), None, Some(&mut d), None);
        let nh = GetTimeFormatEx(None, TIME_NOSECONDS, Some(&st), None, Some(&mut h));
        let part = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n.max(1) as usize - 1).min(b.len())]);
        format!("{} {}", part(&d, nd), part(&h, nh))
    }
}

/// The text shown when the mouse rests on an icon, like the desktop's: the type, size and date
/// modified (a shortcut: where it points).
pub fn info_tip(path: &str, ext: &str, is_dir: bool, size: u64, modified: u64) -> String {
    use crate::i18n::t;
    let mut lines = Vec::new();
    let kind = type_name(ext, is_dir);
    if !kind.is_empty() {
        lines.push(format!("{}: {kind}", t("Type")));
    }
    if let Some(Some(target)) = link_target(path, modified) {
        lines.push(format!("{}: {}", t("Location"), target.path));
    }
    if !is_dir && ext != "lnk" {
        lines.push(format!("{}: {}", t("Size"), size_text(size)));
    }
    if modified > 0 {
        lines.push(format!("{}: {}", t("Date modified"), date_text(modified)));
    }
    lines.join("\n")
}

/// Whether the clipboard holds files (Paste / Paste shortcut can be offered). Doesn't open the
/// clipboard.
pub fn clipboard_has_files() -> bool {
    unsafe { windows::Win32::System::DataExchange::IsClipboardFormatAvailable(CF_HDROP).is_ok() }
}

/// Whether Ctrl+Z has something to undo.
pub fn can_undo() -> bool {
    HISTORY.lock().map(|h| !h.undo.is_empty()).unwrap_or(false)
}

/// Whether Ctrl+Y has something to redo.
pub fn can_redo() -> bool {
    HISTORY.lock().map(|h| !h.redo.is_empty()).unwrap_or(false)
}

/// Desktop shortcuts whose target is gone: (shortcut path, the target it named). Only targets on
/// a local drive that is there now count: a shortcut to a network folder, or to a drive that
/// isn't plugged in, is never called broken (it may work again later). Store-app and web
/// shortcuts (no file target) are left alone. Reads files: call on a helper thread.
pub fn find_broken_shortcuts(shortcuts: &[String]) -> Vec<(String, String)> {
    let _com = ComGuard::new();
    let mut out = Vec::new();
    for lnk in shortcuts.iter().filter(|p| p.to_lowercase().ends_with(".lnk")) {
        let Some(t) = read_link(lnk) else { continue };
        let target = std::path::Path::new(&t.path);
        let local_drive = t.path.is_char_boundary(3) && t.path.len() >= 3 && t.path.as_bytes()[1] == b':' && !t.path.starts_with("\\\\");
        if !local_drive {
            continue;
        }
        let root = std::path::PathBuf::from(&t.path[..3]);
        if !root.exists() {
            continue; // the drive isn't here now (a USB disk unplugged...)
        }
        if !target.exists() {
            out.push((lnk.clone(), t.path.clone()));
        }
    }
    out
}

#[cfg(test)]
mod broken_probe {
    /// Lists broken shortcuts on this PC's desktop (read only). Run by hand: --ignored --nocapture.
    #[test]
    #[ignore]
    fn list_broken_desktop_shortcuts() {
        let links: Vec<String> = crate::desktop::desktop_dirs()
            .iter()
            .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path().to_string_lossy().to_string()))
            .collect();
        let n = links.iter().filter(|p| p.to_lowercase().ends_with(".lnk")).count();
        let broken = super::find_broken_shortcuts(&links);
        println!("{n} shortcuts, {} broken", broken.len());
        for (l, t) in &broken {
            println!("  {l} -> {t}");
        }
    }
}
