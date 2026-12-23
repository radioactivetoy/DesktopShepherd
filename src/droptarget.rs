//! Drag and drop with other programs, through Windows' standard drag and drop (OLE).
//!
//! Into a box (`IDropTarget`): the mouse pointer shows what will happen, decided like on the
//! desktop (Ctrl copies, Shift moves, Alt makes shortcuts; otherwise same drive = move). Over a
//! folder icon in a box, or over a folder box, the files go into that folder (the app tells us
//! which via `set_target`). Archive tools (7-Zip, NanaZip) unpack the dragged files into a
//! temporary folder only while the drop is happening and delete it right after, so such files
//! are copied out before `Drop` returns. The real moving/copying is done by the app afterwards
//! (`Act::DropFiles`, `fileops::drop_into`); the other program is always told "copied", so it
//! never deletes its own files because of us.
//!
//! Out of a box (`drag_out`): Windows' own drag (`SHDoDragDrop`) takes the files to the program
//! under the mouse.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Mutex;
use windows::core::{implement, Result};
use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{IDropTarget, IDropTarget_Impl, ReleaseStgMedium, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// What a drop does with the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropOp {
    Move,
    Copy,
    Link,
}

/// Where files dropped on a box go (told by the app for the box under the mouse).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Onto the desktop, shown in this box (also: just placed, if already on the desktop).
    Desktop,
    /// Into this folder (a folder icon in the box, or a folder box's folder).
    Folder(String),
    /// Onto a program (or a shortcut to one): it opens them.
    Program(String),
    /// Onto the Recycle Bin: deleted (to the Recycle Bin).
    RecycleBin,
    /// The Links widget: web addresses (and .url files) are added to its list.
    Links,
    /// The Shelf widget: the files' paths are put on its list (nothing is copied or moved).
    Shelf,
    /// Not here (other widgets).
    Refuse,
}

/// The box a web address is being dragged over (for the widget that can take it).
static LINK_DRAG: Mutex<Option<u64>> = Mutex::new(None);
/// Addresses dropped on a Links widget, waiting for it: box, (name, address).
static LINKS: Mutex<Option<(u64, Links)>> = Mutex::new(None);
/// Dropped addresses as (name, address).
type Links = Vec<(String, String)>;

/// While a drag that carries a web address is over box `id`.
pub fn link_hover(id: u64) -> bool {
    LINK_DRAG.lock().is_ok_and(|l| *l == Some(id))
}

/// The addresses dropped on box `id`'s Links widget (taken once).
pub fn take_links(id: u64) -> Option<Links> {
    let mut l = LINKS.lock().ok()?;
    if l.as_ref().is_some_and(|(b, _)| *b == id) {
        l.take().map(|(_, links)| links)
    } else {
        None
    }
}

/// Files dropped on a Shelf widget, waiting for it: box, paths.
static SHELF: Mutex<Option<(u64, Vec<String>)>> = Mutex::new(None);

/// The files dropped on box `id`'s Shelf widget (taken once).
pub fn take_shelf(id: u64) -> Option<Vec<String>> {
    let mut l = SHELF.lock().ok()?;
    if l.as_ref().is_some_and(|(b, _)| *b == id) {
        l.take().map(|(_, files)| files)
    } else {
        None
    }
}

/// The box an OLE drag is over and the mouse position in it (box points).
static HOVER: Mutex<Option<(u64, egui::Pos2)>> = Mutex::new(None);
/// The target the app worked out for the box under the mouse.
static TARGET: Mutex<Option<(u64, Target)>> = Mutex::new(None);
/// The last drop: box, what to do, folder (None = the desktop).
static LAST_DROP: Mutex<Option<(u64, DropOp, Option<crate::app::Spot>)>> = Mutex::new(None);

/// While files from another program are dragged over box `id`: the mouse position in it.
pub fn hover_in(id: u64) -> Option<egui::Pos2> {
    HOVER.lock().ok().and_then(|h| h.filter(|(b, _)| *b == id).map(|(_, p)| p))
}

/// The app tells where a drop on box `id` at the current mouse position would go.
pub fn set_target(id: u64, target: Target) {
    if let Ok(mut t) = TARGET.lock() {
        *t = Some((id, target));
    }
}

fn target_of(id: u64) -> Target {
    TARGET.lock().ok().and_then(|t| t.clone().filter(|(b, _)| *b == id).map(|(_, t)| t)).unwrap_or(Target::Desktop)
}

/// What the last drop on box `id` should do (taken once). None = an old-style drop (WM_DROPFILES).
pub fn take_last_drop(id: u64) -> Option<(DropOp, Option<crate::app::Spot>)> {
    let mut l = LAST_DROP.lock().ok()?;
    if l.as_ref().map(|(b, _, _)| *b == id).unwrap_or(false) {
        l.take().map(|(_, op, f)| (op, f))
    } else {
        None
    }
}

/// What dropping does, like on the desktop: Alt or Ctrl+Shift make shortcuts, Ctrl copies, Shift
/// moves; otherwise files already in `dest` are just placed (move), files from the same drive are
/// moved and others copied; files an archive tool unpacked into the temporary folder are copied.
/// `keys`: MK_* bits; `allowed`: DROPEFFECT bits the other program permits.
pub fn choose_op(keys: u32, first: Option<&str>, dest: &str, from_temp: bool, allowed: u32) -> Option<DropOp> {
    const MK_SHIFT: u32 = 0x4;
    const MK_CONTROL: u32 = 0x8;
    const MK_ALT: u32 = 0x20;
    let (ctrl, shift, alt) = (keys & MK_CONTROL != 0, keys & MK_SHIFT != 0, keys & MK_ALT != 0);
    let wanted = if alt || (ctrl && shift) {
        DropOp::Link
    } else if ctrl {
        DropOp::Copy
    } else if shift {
        DropOp::Move
    } else if from_temp {
        DropOp::Copy
    } else {
        let f = first.unwrap_or("");
        let parent = std::path::Path::new(f).parent().map(|p| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase());
        if parent.as_deref() == Some(dest.trim_end_matches(['\\', '/']).to_lowercase().as_str()) || crate::fileops::same_drive(f, dest) {
            DropOp::Move
        } else {
            DropOp::Copy
        }
    };
    let bit = |op: DropOp| match op {
        DropOp::Copy => DROPEFFECT_COPY.0,
        DropOp::Move => DROPEFFECT_MOVE.0,
        DropOp::Link => DROPEFFECT_LINK.0,
    };
    [wanted, DropOp::Copy, DropOp::Move, DropOp::Link].into_iter().find(|op| allowed & bit(*op) != 0)
}

fn effect_of(op: Option<DropOp>) -> DROPEFFECT {
    match op {
        Some(DropOp::Copy) => DROPEFFECT_COPY,
        Some(DropOp::Move) => DROPEFFECT_MOVE,
        Some(DropOp::Link) => DROPEFFECT_LINK,
        None => DROPEFFECT_NONE,
    }
}

/// The files being dragged now (asked for at DragEnter).
#[derive(Default)]
struct Dragging {
    accepts: bool,
    first: Option<String>,
    from_temp: bool,
    allowed: u32,
    /// Dragged with the right mouse button: dropping asks what to do (a small menu).
    right: bool,
    /// Only Windows' item IDs, no files (apps dragged from Start, Store apps): shortcuts are made.
    ids_only: bool,
    /// Shortcuts dragged out of the Start menu: copied, never moved (the app must stay in Start).
    from_start: bool,
    /// Carries a web address (or .url files): the Links widget takes it.
    link: bool,
    /// The formats offered, noted in the log once if a Links widget can't take the drag.
    formats: Option<String>,
}

/// The menu shown after a drag with the right mouse button, like File Explorer's: Move here,
/// Copy here, Create shortcuts here, Cancel (the usual action in bold). None = cancelled.
fn right_drop_menu(pt: &POINTL, usual: DropOp, allowed: u32) -> Option<DropOp> {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, PostMessageW, SetForegroundWindow, SetMenuDefaultItem, TrackPopupMenuEx, MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
    };
    let entries = [(1u32, DropOp::Move, "Move here", DROPEFFECT_MOVE.0), (2, DropOp::Copy, "Copy here", DROPEFFECT_COPY.0), (3, DropOp::Link, "Create shortcuts here", DROPEFFECT_LINK.0)];
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return Some(usual) };
        for (id, op, label, bit) in entries {
            let flags = if allowed & bit != 0 { MF_STRING } else { MF_STRING | MF_GRAYED };
            let _ = AppendMenuW(menu, flags, id as usize, &HSTRING::from(crate::i18n::t(label)));
            if op == usual {
                let _ = SetMenuDefaultItem(menu, id, 0);
            }
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 9, &HSTRING::from(crate::i18n::t("Cancel")));
        // Our hidden main window owns the menu (it must be in front, or the menu won't close when
        // clicking elsewhere); it is never shown.
        let owner = HWND(crate::runloop::main_hwnd() as *mut _);
        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, pt.x, pt.y, owner, None).0 as u32;
        let _ = PostMessageW(owner, WM_NULL, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
        let _ = DestroyMenu(menu);
        entries.iter().find(|e| e.0 == cmd).map(|e| e.1)
    }
}

#[implement(IDropTarget)]
pub struct BoxDropTarget {
    id: u64,
    hwnd: HWND,
    on_drop: Box<dyn Fn(Vec<PathBuf>)>,
    wake: Box<dyn Fn()>,
    state: RefCell<Dragging>,
}

fn hdrop_format() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// The file paths in a drop. (Asked for after the mouse button is released, this is what makes
/// archive tools unpack them; before that they give only their temporary folder.)
fn files_of(data: &IDataObject) -> Vec<PathBuf> {
    let mut files = Vec::new();
    unsafe {
        let Ok(mut medium) = data.GetData(&hdrop_format()) else { return files };
        let drop = HDROP(medium.u.hGlobal.0);
        let n = DragQueryFileW(drop, u32::MAX, None);
        for i in 0..n.min(10_000) {
            let len = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(drop, i, Some(&mut buf));
            files.push(PathBuf::from(String::from_utf16_lossy(&buf[..len])));
        }
        ReleaseStgMedium(&mut medium);
    }
    files
}

/// Whether a file sits in the folder an archive tool unpacks dragged files into: inside the
/// temporary folder, in a folder named like 7-Zip's / NanaZip's ("7z…"), WinRAR's ("Rar$…") or
/// Bandizip's ("BNZ.…"). Other files in the temporary folder are ordinary files.
pub fn in_temp(p: &std::path::Path) -> bool {
    let temp = std::env::temp_dir().to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    let path = p.to_string_lossy().to_lowercase();
    let Some(rest) = path.strip_prefix(&format!("{temp}\\")).filter(|_| !temp.is_empty()) else { return false };
    let top = rest.split('\\').next().unwrap_or("");
    rest.contains('\\') && (top.starts_with("7z") || top.starts_with("rar$") || top.starts_with("bnz."))
}

/// Before the mouse button is released, archive tools name only their own unpack folder
/// (e.g. %TEMP%\7zE1234): that folder itself counts as theirs.
fn in_temp_folder_itself(p: &std::path::Path) -> bool {
    in_temp(&p.join("x"))
}

/// Copies files from the temporary folder to a folder of our own (in the same temporary
/// folder) that nobody deletes, so they survive the end of the drop. Others stay as they are.
fn rescue_temp_files(files: Vec<PathBuf>) -> Vec<PathBuf> {
    if !files.iter().any(|f| in_temp(f)) {
        return files;
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let keep = std::env::temp_dir().join("DesktopShepherd-drop").join(stamp.to_string());
    if std::fs::create_dir_all(&keep).is_err() {
        return files;
    }
    let (temp, other): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|f| in_temp(f));
    let names: Vec<String> = temp.iter().map(|f| f.to_string_lossy().to_string()).collect();
    crate::fileops::copy_silently(&names, &keep.to_string_lossy());
    let mut out: Vec<PathBuf> = std::fs::read_dir(&keep).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    crate::storage::log_line(&format!("drop: kept {} of {} file(s) unpacked by the other program", out.len(), temp.len()));
    out.extend(other);
    out
}

impl BoxDropTarget_Impl {
    /// The mouse position in the box, in its points.
    fn local(&self, pt: &POINTL) -> egui::Pos2 {
        unsafe {
            let mut p = POINT { x: pt.x, y: pt.y };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut p);
            let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(self.hwnd).max(96) as f32;
            egui::Pos2::new(p.x as f32 * 96.0 / dpi, p.y as f32 * 96.0 / dpi)
        }
    }

    /// Where the files would go now, and what dropping would do.
    fn decide(&self, keys: u32) -> (Option<DropOp>, Option<crate::app::Spot>) {
        let s = self.state.borrow();
        let target = target_of(self.id);
        if target == Target::Links {
            // Never "move": nothing of the other program's is taken away.
            let op = if !s.link { None } else if s.allowed & DROPEFFECT_LINK.0 != 0 { Some(DropOp::Link) } else if s.allowed & DROPEFFECT_COPY.0 != 0 { Some(DropOp::Copy) } else { None };
            return (op, None);
        }
        if target == Target::Shelf {
            // Only a note of where the files are: the pointer says "copy" (or "shortcut"), never "move".
            let op = if !s.accepts || s.ids_only { None } else if s.allowed & DROPEFFECT_COPY.0 != 0 { Some(DropOp::Copy) } else if s.allowed & DROPEFFECT_LINK.0 != 0 { Some(DropOp::Link) } else { None };
            return (op, None);
        }
        if !s.accepts {
            return (None, None);
        }
        let (dest, folder) = match target {
            Target::Refuse | Target::Links | Target::Shelf => return (None, None),
            Target::Folder(f) => (f.clone(), Some(crate::app::Spot::Folder(f))),
            // The pointer says "move", as when dragging onto the Recycle Bin on the desktop.
            Target::RecycleBin => {
                let op = if s.allowed & DROPEFFECT_MOVE.0 != 0 { Some(DropOp::Move) } else if s.allowed & DROPEFFECT_COPY.0 != 0 { Some(DropOp::Copy) } else { None };
                return (op, Some(crate::app::Spot::RecycleBin));
            }
            // A program opens them (the pointer shows "copy", as File Explorer's does).
            Target::Program(p) => {
                let op = if s.allowed & DROPEFFECT_COPY.0 != 0 { Some(DropOp::Copy) } else if s.allowed & DROPEFFECT_LINK.0 != 0 { Some(DropOp::Link) } else { None };
                return (op, Some(crate::app::Spot::Program(p)));
            }
            Target::Desktop => (crate::desktop::desktop_dirs().first().map(|d| d.to_string_lossy().to_string()).unwrap_or_default(), None),
        };
        // From the Start menu (or a Store app): a shortcut, as when dragging from Start to the desktop.
        // On purpose a shortcut in both branches, even when the source offers only "copy": a Start menu
        // entry or Store app becomes a shortcut, never a copied file (Store apps' shortcuts are made
        // here, in `links_from_ids`).
        if s.ids_only || s.from_start {
            #[allow(clippy::if_same_then_else)]
            let op = if s.allowed & DROPEFFECT_LINK.0 != 0 { Some(DropOp::Link) } else if s.allowed & DROPEFFECT_COPY.0 != 0 { Some(DropOp::Link) } else { None };
            return (op, folder);
        }
        (choose_op(keys, s.first.as_deref(), &dest, s.from_temp, s.allowed), folder)
    }

    fn hover(&self, pt: &POINTL) {
        let p = self.local(pt);
        if self.state.borrow().link {
            if let Ok(mut l) = LINK_DRAG.lock() {
                *l = Some(self.id);
            }
        }
        let changed = HOVER.lock().map(|mut h| h.replace((self.id, p)) != Some((self.id, p))).unwrap_or(false);
        if changed {
            (self.wake)();
        }
    }

    fn leave(&self) {
        if let Ok(mut l) = LINK_DRAG.lock() {
            if *l == Some(self.id) {
                *l = None;
            }
        }
        if let Ok(mut h) = HOVER.lock() {
            if h.map(|(b, _)| b == self.id).unwrap_or(false) {
                *h = None;
            }
        }
        if let Ok(mut t) = TARGET.lock() {
            if t.as_ref().map(|(b, _)| *b == self.id).unwrap_or(false) {
                *t = None;
            }
        }
        (self.wake)();
    }
}

impl IDropTarget_Impl for BoxDropTarget_Impl {
    fn DragEnter(&self, data: Option<&IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // (Asked before touching our state: the other program may take a moment to answer.)
        let has_files = data.map(|d| unsafe { d.QueryGetData(&hdrop_format()).is_ok() }).unwrap_or(false);
        let has_ids = !has_files && data.map(|d| unsafe { d.QueryGetData(&idlist_format()).is_ok() }).unwrap_or(false);
        let accepts = has_files || has_ids;
        // Before the button is released archive tools only name their unpack folder.
        let files = if has_files { data.map(files_of).unwrap_or_default() } else { Vec::new() };
        let allowed = if effect.is_null() { DROPEFFECT_COPY.0 } else { unsafe { (*effect).0 } };
        let link = files.iter().any(|f| is_url_file(f)) || data.is_some_and(|d| url_of(d).is_some());
        *self.state.borrow_mut() = Dragging {
            accepts,
            from_temp: files.iter().any(|f| in_temp(f) || in_temp_folder_itself(f)),
            first: files.first().map(|f| f.to_string_lossy().to_string()),
            allowed,
            right: false,
            ids_only: has_ids,
            from_start: files.iter().any(|f| in_start_menu(f)),
            link,
            formats: data.map(format_names),
        };
        self.DragOver(keys, pt, effect)
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.hover(pt);
        // MK_RBUTTON: a right-button drag (the drop then asks what to do).
        if keys.0 & 0x2 != 0 {
            self.state.borrow_mut().right = true;
        }
        let (op, _) = self.decide(keys.0);
        if op.is_none() && target_of(self.id) == Target::Links {
            let mut s = self.state.borrow_mut();
            if let Some(formats) = s.formats.take() {
                crate::storage::log_line(&format!("drag over Links not taken: address found {}, allowed {}, formats: {formats}", s.link, s.allowed));
            }
        }
        if !effect.is_null() {
            unsafe { *effect = effect_of(op) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.state.borrow_mut().accepts = false;
        self.leave();
        Ok(())
    }

    fn Drop(&self, data: Option<&IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.hover(pt);
        let (mut op, folder) = self.decide(keys.0);
        if target_of(self.id) == Target::Links {
            let links = match (op, data) {
                (Some(_), Some(d)) => links_of(d),
                _ => Vec::new(),
            };
            if !effect.is_null() {
                unsafe { *effect = effect_of(if links.is_empty() { None } else { op }) };
            }
            self.leave();
            if links.is_empty() {
                crate::storage::log_line("drop on Links: no address in it");
            } else {
                if let Ok(mut l) = LINKS.lock() {
                    *l = Some((self.id, links));
                }
                (self.wake)();
            }
            return Ok(());
        }
        if target_of(self.id) == Target::Shelf {
            // Files that an archive tool unpacked for the drag only exist while it lasts: not for the shelf.
            let files: Vec<String> = match (op, data) {
                (Some(_), Some(d)) => files_of(d).into_iter().filter(|p| !in_temp(p)).map(|p| p.to_string_lossy().to_string()).collect(),
                _ => Vec::new(),
            };
            if !effect.is_null() {
                // Never "moved": the other program would then delete its files itself.
                unsafe { *effect = effect_of(if files.is_empty() { None } else { Some(DropOp::Copy) }) };
            }
            self.leave();
            if !files.is_empty() {
                if let Ok(mut l) = SHELF.lock() {
                    *l = Some((self.id, files));
                }
                (self.wake)();
            }
            return Ok(());
        }
        // Dragged with the right button: ask, like File Explorer (the usual action in bold).
        let (right, allowed) = { let s = self.state.borrow(); (s.right, s.allowed) };
        let to_program = matches!(folder, Some(crate::app::Spot::Program(_)) | Some(crate::app::Spot::RecycleBin));
        if let (true, Some(usual), false) = (right, op, to_program) {
            op = right_drop_menu(pt, usual, allowed);
        }
        let ids_only = self.state.borrow().ids_only;
        let mut op_done = op;
        let files = match (op, data) {
            // Apps from Start / Store apps: their shortcuts are made right here (on the desktop, or in
            // the folder dropped on); the box then just places them.
            (Some(_), Some(d)) if ids_only => {
                let dir = match &folder {
                    Some(crate::app::Spot::Folder(f)) => Some(f.clone()),
                    None => crate::desktop::desktop_dirs().first().map(|d| d.to_string_lossy().to_string()),
                    _ => None,
                };
                op_done = Some(DropOp::Move);
                dir.map(|dir| links_from_ids(d, &dir)).unwrap_or_default()
            }
            (Some(_), Some(d)) => files_of(d),
            _ => Vec::new(),
        };
        if !effect.is_null() {
            // Never "moved": the other program would then delete its files itself.
            let told = if files.is_empty() { None } else if op == Some(DropOp::Link) { op } else { Some(DropOp::Copy) };
            unsafe { *effect = effect_of(told) };
        }
        self.leave();
        // (Start-menu shortcuts made straight into a folder: that folder shows them, nothing to place.)
        if ids_only && matches!(folder, Some(crate::app::Spot::Folder(_))) {
            return Ok(());
        }
        if let (Some(op), false) = (op, files.is_empty()) {
            if let Ok(mut l) = LAST_DROP.lock() {
                *l = Some((self.id, op_done.unwrap_or(op), folder));
            }
            (self.on_drop)(rescue_temp_files(files));
        }
        Ok(())
    }
}

// ---- web addresses in a drag (browsers give no files, only these) -----------------------------

/// The most that is read of one format.
const MAX_BYTES: usize = 64 * 1024;

/// The bytes of one format of the drag, at most 64 KB (as a memory block, else as a stream: some
/// programs only offer that).
fn bytes_of(data: &IDataObject, format: u16) -> Option<Vec<u8>> {
    bytes_at(data, format, -1)
}

/// The same for item `index` of a format that holds several (-1 = the whole).
fn bytes_at(data: &IDataObject, format: u16, index: i32) -> Option<Vec<u8>> {
    use windows::Win32::System::Com::TYMED_ISTREAM;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    if format == 0 {
        return None;
    }
    let ask = |tymed: i32| FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed: tymed as u32 };
    unsafe {
        let mut medium = data.GetData(&ask(TYMED_HGLOBAL.0)).or_else(|_| data.GetData(&ask(TYMED_ISTREAM.0))).ok()?;
        let bytes = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
            let mem = medium.u.hGlobal;
            let base = GlobalLock(mem) as *const u8;
            let bytes = (!base.is_null()).then(|| std::slice::from_raw_parts(base, GlobalSize(mem).min(MAX_BYTES)).to_vec());
            if bytes.is_some() {
                let _ = GlobalUnlock(mem);
            }
            bytes
        } else if medium.tymed == TYMED_ISTREAM.0 as u32 {
            (*medium.u.pstm).as_ref().map(|stream| {
                let _ = stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None);
                let mut out = Vec::new();
                let mut part = [0u8; 4096];
                while out.len() < MAX_BYTES {
                    let mut got = 0u32;
                    let done = stream.Read(part.as_mut_ptr() as *mut _, part.len() as u32, Some(&mut got)).is_err();
                    out.extend_from_slice(&part[..(got as usize).min(part.len())]);
                    if done || got == 0 {
                        break;
                    }
                }
                out
            })
        } else {
            None
        };
        ReleaseStgMedium(&mut medium);
        bytes
    }
}

/// The names of the formats a drag offers (never what is in them), for the log.
fn format_names(data: &IDataObject) -> String {
    use windows::Win32::System::DataExchange::GetClipboardFormatNameW;
    let mut list = [FORMATETC::default(); 40];
    let mut got = 0u32;
    unsafe {
        let Ok(all) = data.EnumFormatEtc(windows::Win32::System::Com::DATADIR_GET.0 as u32) else { return "not listed".into() };
        let _ = all.Next(&mut list, Some(&mut got));
        let mut names: Vec<String> = Vec::new();
        for f in list.iter().take(got as usize) {
            if !f.ptd.is_null() {
                windows::Win32::System::Com::CoTaskMemFree(Some(f.ptd as *const _));
            }
            let mut name = [0u16; 80];
            let n = GetClipboardFormatNameW(f.cfFormat as u32, &mut name).max(0) as usize;
            let name = if n > 0 { String::from_utf16_lossy(&name[..n]) } else { format!("#{}", f.cfFormat) };
            names.push(format!("{name}/{}", f.tymed));
        }
        names.join(", ")
    }
}

fn named_format(name: &str) -> u16 {
    unsafe { windows::Win32::System::DataExchange::RegisterClipboardFormatW(&windows::core::HSTRING::from(name)) as u16 }
}

/// UTF-16 text up to its end mark.
fn wide_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&units)
}

/// Text of one byte per character up to its end mark.
fn narrow_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// The first link in a piece of web page ("HTML Format").
fn link_in_html(html: &str) -> Option<String> {
    html.match_indices("href=").find_map(|(i, m)| {
        let rest = &html[i + m.len()..];
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let url = rest[1..].split(quote).next()?;
        crate::widgets::web_address(&url.replace("&amp;", "&"))
    })
}

/// The web address the drag carries. Browsers differ in what they offer: the address format (wide or
/// narrow), Firefox's own (address, then title), text that is an address, a file "Title.url" that
/// exists only in the drag, a piece of web page.
fn url_of(data: &IDataObject) -> Option<String> {
    const CF_TEXT: u16 = 1;
    const CF_UNICODETEXT: u16 = 13;
    let address = |text: String| crate::widgets::web_address(&text);
    let read = |name: &str| bytes_of(data, named_format(name));
    bytes_of(data, named_format("UniformResourceLocatorW"))
        .and_then(|b| address(wide_text(&b)))
        .or_else(|| read("UniformResourceLocator").and_then(|b| address(narrow_text(&b))))
        .or_else(|| read("text/x-moz-url").and_then(|b| address(wide_text(&b).lines().next()?.to_string())))
        .or_else(|| bytes_of(data, CF_UNICODETEXT).and_then(|b| address(wide_text(&b))))
        .or_else(|| bytes_of(data, CF_TEXT).and_then(|b| address(narrow_text(&b))))
        .or_else(|| {
            read("FileGroupDescriptorW").and_then(|b| title_in_descriptor(&b))?;
            bytes_at(data, named_format("FileContents"), 0).and_then(|b| crate::widgets::url_in_shortcut(&b))
        })
        .or_else(|| read("HTML Format").and_then(|b| link_in_html(&narrow_text(&b))))
}

/// The page title, when the drag offers the link as a file "Title.url" too (FILEGROUPDESCRIPTORW:
/// a count, then per file 72 bytes of details and its name, 260 wide characters).
fn title_in_descriptor(bytes: &[u8]) -> Option<String> {
    let count = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    let name = bytes.get(76..76 + 520).or_else(|| bytes.get(76..))?;
    let name = wide_text(name);
    let stem = name.len().checked_sub(4).filter(|i| count > 0 && name.get(*i..).is_some_and(|e| e.eq_ignore_ascii_case(".url")))?;
    Some(name[..stem].to_string()).filter(|s| !s.trim().is_empty())
}

fn is_url_file(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("url"))
}

/// What a drop on the Links widget adds, as (name, address): from .url files, else the address
/// dragged from a browser, with the page's title when the drag has one.
fn links_of(data: &IDataObject) -> Links {
    let from_files: Links = files_of(data)
        .into_iter()
        .filter(|f| is_url_file(f))
        .take(30)
        .filter_map(|f| {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::fs::File::open(&f).ok()?.take(64 * 1024).read_to_end(&mut bytes).ok()?;
            let name = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            Some((name, crate::widgets::url_in_shortcut(&bytes)?))
        })
        .collect();
    if !from_files.is_empty() {
        return from_files;
    }
    let Some(url) = url_of(data) else { return Vec::new() };
    let title = bytes_of(data, named_format("FileGroupDescriptorW")).and_then(|b| title_in_descriptor(&b)).unwrap_or_default();
    vec![(title, url)]
}

/// Lets box window `hwnd` (box `id`) receive drops this way. False = not possible (the caller
/// keeps the older WM_DROPFILES way). `wake`: redraw the box (the mouse moved over it).
pub fn register(hwnd: HWND, id: u64, on_drop: Box<dyn Fn(Vec<PathBuf>)>, wake: Box<dyn Fn()>) -> bool {
    unsafe {
        // Drag and drop needs OLE on this thread (already a single-threaded COM thread: fine to repeat).
        let _ = windows::Win32::System::Ole::OleInitialize(None);
        let target: IDropTarget = BoxDropTarget { id, hwnd, on_drop, wake, state: RefCell::new(Dragging::default()) }.into();
        windows::Win32::System::Ole::RegisterDragDrop(hwnd, &target).is_ok()
    }
}

/// Stops a box window receiving drops (before it is destroyed).
pub fn unregister(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::System::Ole::RevokeDragDrop(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::{choose_op, DropOp};
    const ALL: u32 = 1 | 2 | 4;

    #[test]
    fn temp_folder_files_are_recognised() {
        let t = std::env::temp_dir();
        assert!(super::in_temp(&t.join("7zE123").join("a.txt")));
        assert!(super::in_temp(&t.join("Rar$DIa1.2").join("a.txt")));
        assert!(!super::in_temp(&t.join("a.txt")), "an ordinary file in the temporary folder");
        assert!(!super::in_temp(&t.join("other").join("a.txt")));
        assert!(!super::in_temp(std::path::Path::new(r"C:\Users\x\Documents\a.txt")));
    }

    #[test]
    fn the_page_title_comes_from_the_dragged_file_name() {
        let mut d = vec![0u8; 76];
        d[0] = 1;
        d.extend("My page.url\0".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(super::title_in_descriptor(&d).as_deref(), Some("My page"));
        d.truncate(76);
        d.extend("photo.jpg\0".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(super::title_in_descriptor(&d), None);
        assert_eq!(super::title_in_descriptor(&[1, 0]), None);
    }

    #[test]
    fn an_address_is_found_in_a_piece_of_web_page() {
        let html = r#"Version:0.9 <a name="x" href="/local">a</a><A href='https://example.com/a?b=1&amp;c=2'>b</A>"#;
        assert_eq!(super::link_in_html(html).as_deref(), Some("https://example.com/a?b=1&c=2"));
        assert_eq!(super::link_in_html("no link, href="), None);
        assert_eq!(super::narrow_text(b"https://a.example\0junk"), "https://a.example");
    }

    #[test]
    fn drop_follows_the_desktop_rules() {
        let desk = r"C:\Users\x\Desktop";
        let doc = Some(r"C:\Users\x\Documents\a.txt");
        assert_eq!(choose_op(0, doc, desk, false, ALL), Some(DropOp::Move), "same drive: move");
        assert_eq!(choose_op(0, Some(r"D:\a.txt"), desk, false, ALL), Some(DropOp::Copy), "other drive: copy");
        assert_eq!(choose_op(0x8, doc, desk, false, ALL), Some(DropOp::Copy), "Ctrl: copy");
        assert_eq!(choose_op(0x4, Some(r"D:\a.txt"), desk, false, ALL), Some(DropOp::Move), "Shift: move");
        assert_eq!(choose_op(0x20, doc, desk, false, ALL), Some(DropOp::Link), "Alt: shortcut");
        assert_eq!(choose_op(0xC, doc, desk, false, ALL), Some(DropOp::Link), "Ctrl+Shift: shortcut");
        assert_eq!(choose_op(0, doc, desk, true, ALL), Some(DropOp::Copy), "archive tool: copy");
        assert_eq!(choose_op(0, doc, desk, false, 1), Some(DropOp::Copy), "only copy allowed");
        assert_eq!(choose_op(0, doc, desk, false, 0), None, "nothing allowed");
    }
}

/// Drags files out of a box into another program (File Explorer, mail, an editor...) with
/// Windows' standard drag and drop: that program decides to move, copy or link them, exactly as
/// when they are dragged from the desktop. Waits until the drop is done (Windows runs the drag)
/// and returns what happened (`DROPEFFECT`, 0 = cancelled). `allowed`: the `DROPEFFECT` bits the
/// other program may use (7 = all; the Shelf passes only copy, or only move).
pub fn drag_out(hwnd: isize, paths: &[String], allowed: u32) -> u32 {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{ILFree, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName, BHID_DataObject};
    unsafe {
        let mut pidls: Vec<*mut ITEMIDLIST> = Vec::new();
        for p in paths {
            let wide: Vec<u16> = p.encode_utf16().chain(std::iter::once(0)).collect();
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                pidls.push(pidl);
            }
        }
        let mut effect = 0;
        if !pidls.is_empty() {
            let consts: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| *p as *const ITEMIDLIST).collect();
            let data: Option<IDataObject> = SHCreateShellItemArrayFromIDLists(&consts).ok().and_then(|a: IShellItemArray| a.BindToHandler(None, &BHID_DataObject).ok());
            if let Some(data) = data {
                let allowed = DROPEFFECT(allowed & (DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK).0);
                effect = SHDoDragDrop(HWND(hwnd as *mut _), &data, None, allowed).map(|e| e.0).unwrap_or(0);
            }
        }
        for p in pidls {
            ILFree(Some(p as *const ITEMIDLIST));
        }
        crate::storage::log_line(&format!("dragged {} item(s) out of a box: effect {effect}", paths.len()));
        effect
    }
}


/// The "Shell IDList Array" format: Windows' item IDs, what the Start menu and Store apps give
/// when dragged (they have no file a program could copy).
fn idlist_format() -> FORMATETC {
    let cf = unsafe { windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::Win32::UI::Shell::CFSTR_SHELLIDLIST) };
    FORMATETC { cfFormat: cf as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// Whether a file is in a Start menu folder (yours or everyone's).
fn in_start_menu(p: &std::path::Path) -> bool {
    let path = p.to_string_lossy().to_lowercase();
    ["APPDATA", "ProgramData"].iter().filter_map(|v| std::env::var(v).ok()).any(|base| {
        let start = std::path::Path::new(&base).join("Microsoft").join("Windows").join("Start Menu");
        path.starts_with(&start.to_string_lossy().to_lowercase())
    })
}

/// Whether the item ID list at `off` inside a `size`-byte block ends (0 terminator) within the
/// block. The data comes from another process, so nothing in it is trusted.
fn pidl_fits(base: *const u8, size: usize, off: usize) -> bool {
    if base.is_null() || off >= size {
        return false;
    }
    let mut pos = off;
    for _ in 0..512 {
        if pos.checked_add(2).map_or(true, |e| e > size) {
            return false;
        }
        let cb = unsafe { std::ptr::read_unaligned(base.add(pos) as *const u16) } as usize;
        if cb == 0 {
            return true;
        }
        // An item has at least its 2-byte size field.
        if cb < 2 || pos + cb > size {
            return false;
        }
        pos += cb;
    }
    false
}

/// Makes a shortcut in `dir` for each item a drop names only by Windows' item IDs (apps dragged
/// from Start, Store apps), named like the item. Returns the shortcuts made.
fn links_from_ids(data: &IDataObject, dir: &str) -> Vec<PathBuf> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{ILCombine, ILFree, IShellLinkW, SHGetNameFromIDList, ShellLink, SIGDN_NORMALDISPLAY};
    let mut made = Vec::new();
    unsafe {
        let Ok(mut medium) = data.GetData(&idlist_format()) else { return made };
        let mem = medium.u.hGlobal;
        let base = GlobalLock(mem) as *const u8;
        let size = GlobalSize(mem);
        if !base.is_null() && size >= 8 {
            // CIDA: count, then (count + 1) offsets: the parent folder's ID, then each item's.
            let count = *(base as *const u32) as usize;
            let offsets = std::slice::from_raw_parts((base as *const u32).add(1), (count + 1).min((size / 4).saturating_sub(1)));
            if offsets.len() == count + 1 && count > 0 && count < 1000 && pidl_fits(base, size, offsets[0] as usize) {
                let parent = base.add(offsets[0] as usize) as *const ITEMIDLIST;
                for off in &offsets[1..] {
                    if !pidl_fits(base, size, *off as usize) {
                        continue;
                    }
                    let full = ILCombine(Some(parent), Some(base.add(*off as usize) as *const ITEMIDLIST));
                    if full.is_null() {
                        continue;
                    }
                    let name = SHGetNameFromIDList(full, SIGDN_NORMALDISPLAY)
                        .ok()
                        .map(|n| {
                            let s = n.to_string().unwrap_or_default();
                            CoTaskMemFree(Some(n.0 as *const _));
                            s
                        })
                        .unwrap_or_default();
                    // A file name can't hold some characters.
                    let name: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { ' ' } else { c }).collect::<String>().trim().to_string();
                    if !name.is_empty() {
                        if let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) {
                            let lnk = crate::fileops::free_name(dir, &name, ".lnk");
                            if link.SetIDList(full).is_ok() {
                                if let Ok(file) = link.cast::<IPersistFile>() {
                                    if file.Save(&HSTRING::from(lnk.as_os_str()), true).is_ok() {
                                        made.push(lnk);
                                    }
                                }
                            }
                        }
                    }
                    ILFree(Some(full));
                }
            }
            let _ = GlobalUnlock(mem);
        }
        ReleaseStgMedium(&mut medium);
    }
    crate::storage::log_line(&format!("drop: made {} shortcut(s) for apps from Start", made.len()));
    if !made.is_empty() {
        crate::fileops::push_undo(crate::fileops::Undo { created: made.iter().map(|p| p.to_string_lossy().to_string()).collect(), ..Default::default() });
    }
    made
}
