//! Files dragged onto a box from another program, through Windows' standard drag and drop
//! (OLE `IDropTarget`), not the older WM_DROPFILES. Needed for archive tools (7-Zip, NanaZip):
//! they unpack the dragged files into a temporary folder only while the drop is happening and
//! delete it right after, so such files are copied out before `Drop` returns. Other files are
//! handed to the app as before (moved or copied onto the desktop on a helper thread).

use std::path::PathBuf;
use windows::core::{implement, Result};
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{IDropTarget, IDropTarget_Impl, ReleaseStgMedium, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// What to do with the files of a drop (called on the window's thread).
pub type OnDrop = Box<dyn Fn(Vec<PathBuf>)>;

#[implement(IDropTarget)]
pub struct BoxDropTarget {
    on_drop: OnDrop,
    accepts: std::cell::Cell<bool>,
}

fn hdrop_format() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

fn offers_files(data: Option<&IDataObject>) -> bool {
    data.map(|d| unsafe { d.QueryGetData(&hdrop_format()).is_ok() }).unwrap_or(false)
}

/// The file paths in a drop (asking for them is what makes archive tools unpack them).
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

/// Whether a file sits in the temporary folder (where archive tools unpack dragged files).
pub fn in_temp(p: &std::path::Path) -> bool {
    let temp = std::env::temp_dir().to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    !temp.is_empty() && p.to_string_lossy().to_lowercase().starts_with(&format!("{temp}\\"))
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

impl IDropTarget_Impl for BoxDropTarget_Impl {
    fn DragEnter(&self, data: Option<&IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.accepts.set(offers_files(data));
        self.DragOver(_keys, _pt, effect)
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // Always "copy" to the other program: it must never delete its files because of us
        // (the box itself moves files from the same drive, like the desktop does).
        if !effect.is_null() {
            unsafe { *effect = if self.accepts.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.accepts.set(false);
        Ok(())
    }

    fn Drop(&self, data: Option<&IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let files = data.map(files_of).unwrap_or_default();
        if !effect.is_null() {
            unsafe { *effect = if files.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY } };
        }
        if !files.is_empty() {
            (self.on_drop)(rescue_temp_files(files));
        }
        Ok(())
    }
}

/// Lets a box window receive drops this way. False = not possible (the caller keeps the older
/// WM_DROPFILES way).
pub fn register(hwnd: HWND, on_drop: OnDrop) -> bool {
    unsafe {
        // Drag and drop needs OLE on this thread (already a single-threaded COM thread: fine to repeat).
        let _ = windows::Win32::System::Ole::OleInitialize(None);
        let target: IDropTarget = BoxDropTarget { on_drop, accepts: std::cell::Cell::new(false) }.into();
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
    #[test]
    fn temp_folder_files_are_recognised() {
        let t = std::env::temp_dir();
        assert!(super::in_temp(&t.join("7zE123").join("a.txt")));
        assert!(!super::in_temp(std::path::Path::new(r"C:\Users\x\Documents\a.txt")));
    }
}

/// Drags files out of a box into another program (File Explorer, mail, an editor...) with
/// Windows' standard drag and drop: that program decides to move, copy or link them, exactly as
/// when they are dragged from the desktop. Waits until the drop is done (Windows runs the drag)
/// and returns what happened (`DROPEFFECT`, 0 = cancelled).
pub fn drag_out(hwnd: isize, paths: &[String]) -> u32 {
    use windows::core::PCWSTR;
    use windows::Win32::System::Ole::{DROPEFFECT_LINK, DROPEFFECT_MOVE};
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
                let allowed = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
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
