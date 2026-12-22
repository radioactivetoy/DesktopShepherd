use super::*;

impl DeskApp {
    /// The box an item is shown in, by lower-case path (items in no box: the auto-sort box).
    pub(super) fn item_homes(&self) -> HashMap<String, String> {
        let mut m = HashMap::new();
        for f in self.layout.fences.iter().filter(|f| !f.auto_sort && f.widget.is_none()) {
            for t in &f.tabs {
                for p in &t.items {
                    m.entry(p.to_lowercase()).or_insert_with(|| f.name.clone());
                }
            }
        }
        // Folder boxes: the items of their folder.
        let folders: Vec<(String, String)> = self
            .layout
            .fences
            .iter()
            .filter_map(|f| f.folder.as_ref().map(|d| (d.trim_end_matches(['\\', '/']).to_lowercase(), f.name.clone())))
            .collect();
        if !folders.is_empty() {
            for key in self.items.keys() {
                let parent = std::path::Path::new(key).parent().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
                if let Some((_, name)) = folders.iter().find(|(d, _)| *d == parent) {
                    m.entry(key.clone()).or_insert_with(|| name.clone());
                }
            }
        }
        m
    }

    /// Paths of the selected icons (the clicked one first).
    pub(super) fn selected_paths(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        if let Some(p) = &self.ui.selected {
            v.push(p.clone());
        }
        for k in &self.ui.selection {
            if let Some(it) = self.items.get(k) {
                if !v.iter().any(|p| p.eq_ignore_ascii_case(&it.path)) {
                    v.push(it.path.clone());
                }
            }
        }
        // The Recycle Bin can't be copied, cut, deleted or dragged out.
        v.retain(|p| !desktop::is_virtual(p));
        v
    }

    /// Delete: the selected files go to the Recycle Bin (Windows' own operation, can be undone).
    pub(super) fn delete_selected(&mut self) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        #[cfg(windows)]
        {
            let wake = self.scan_wake.clone();
            crate::fileops::recycle(paths, move || {
                let _ = wake.send(());
            });
        }
        self.ui.selection.clear();
        self.ui.selected = None;
        self.redraw_all = true;
    }

    /// Ctrl+V: files from the clipboard are copied (or moved, if cut) to the desktop and put in
    /// the box being worked in.
    pub(super) fn paste_files(&mut self, into: Option<u64>, shortcut: bool) {
        let Some(dest) = desktop::desktop_dirs().into_iter().next() else { return };
        // The box under the mouse (like pasting in an Explorer window); with the mouse elsewhere,
        // the box of the selected icon.
        let picked = into.or_else(|| self.box_under_mouse()).or_else(|| self.active_box().map(|b| b.0));
        // A folder box: paste into its folder (it shows the new files by itself).
        let folder = picked.and_then(|id| self.layout.fences.iter().find(|f| f.id == id)).and_then(|f| f.shown_folder().cloned());
        let dest = folder.map(std::path::PathBuf::from).unwrap_or(dest);
        let target = picked.filter(|id| self.layout.fences.iter().any(|f| f.id == *id && !f.auto_sort && f.widget.is_none() && f.folder.is_none()));
        let tab = target.and_then(|id| self.layout.fences.iter().find(|f| f.id == id)).map(|f| f.sel_tab).unwrap_or(0);
        #[cfg(windows)]
        {
            let wake = self.scan_wake.clone();
            let landed = self.pasted.clone();
            crate::fileops::paste_into(crate::runloop::main_hwnd(), dest.to_string_lossy().to_string(), shortcut, move |paths| {
                if let (Some(to), Ok(mut l)) = (target, landed.lock()) {
                    l.extend(paths.into_iter().map(|p| (p, to, tab)));
                }
                let _ = wake.send(());
                crate::runloop::wake_after(Duration::ZERO);
            });
        }
        #[cfg(not(windows))]
        let _ = (dest, target, tab);
    }

    /// What Windows' right-click menu for `path` in box `from` holds: the items (the clicked one
    /// first, plus the rest of the selection if it is part of it), DesktopShepherd' entries on top,
    /// and the boxes "Move to" offers.
    #[cfg(windows)]
    pub(super) fn item_menu_parts(&self, from: u64, path: &str) -> (Vec<String>, Vec<crate::shellmenu::Extra>, Vec<u64>) {
        use crate::shellmenu::Extra;
        let key = path.to_lowercase();
        let mut paths = vec![path.to_string()];
        if self.ui.selection.contains(&key) {
            for k in self.ui.selection.iter().filter(|k| **k != key) {
                if let Some(it) = self.items.get(k) {
                    paths.push(it.path.clone());
                }
            }
        }
        let from_auto = self.layout.fences.iter().find(|f| f.id == from).map(|f| f.auto_sort).unwrap_or(false);
        let targets: Vec<(u64, String)> = self
            .layout
            .fences
            .iter()
            .filter(|f| !f.auto_sort && f.widget.is_none() && f.folder.is_none() && (f.id != from || from_auto))
            .map(|f| (f.id, f.name.clone()))
            .collect();
        let mut extras: Vec<Extra> = targets.iter().enumerate().map(|(i, (_, n))| Extra { id: 100 + i as u32, label: n.clone(), sub: true }).collect();
        extras.push(Extra { id: 99, label: t("New box").into(), sub: true });
        if !from_auto {
            extras.push(Extra { id: 1, label: t("Remove from this box").into(), sub: false });
        }
        if !desktop::is_virtual(path) {
            extras.push(Extra { id: 3, label: t("Open file location").into(), sub: false });
        }
        (paths, extras, targets.iter().map(|t| t.0).collect())
    }

    /// Undoes the last file operation done in the boxes (moves back, restores from the Recycle
    /// Bin...), like Ctrl+Z on the desktop.
    pub(super) fn undo_last(&mut self) {
        #[cfg(windows)]
        {
            let wake = self.scan_wake.clone();
            crate::fileops::undo_last(move || {
                let _ = wake.send(());
                crate::runloop::wake_after(Duration::ZERO);
            });
        }
    }

    /// Does again what the last Undo reversed (Ctrl+Y), if nothing has changed since.
    pub(super) fn redo_last(&mut self) {
        #[cfg(windows)]
        {
            let wake = self.scan_wake.clone();
            crate::fileops::redo_last(move || {
                let _ = wake.send(());
                crate::runloop::wake_after(Duration::ZERO);
            });
        }
    }

    /// New folder / text document in box `in_box` (0 = the box under the mouse, else the box of
    /// the selected icon, else the default box): made on the desktop (or in a folder box's folder) with a free name, put in
    /// the box, and its name edited straight away, like "New" on the desktop.
    pub(super) fn create_new(&mut self, folder: bool, in_box: u64) {
        let in_box = if in_box != 0 {
            in_box
        } else {
            self.box_under_mouse().or_else(|| self.active_box().map(|b| b.0)).or_else(|| self.layout.default_box_id()).unwrap_or(0)
        };
        let fence = self.layout.fences.iter().find(|f| f.id == in_box);
        let folder_box = fence.and_then(|f| f.shown_folder().cloned());
        let Some(dir) = folder_box.clone().or_else(|| desktop::desktop_dirs().first().map(|d| d.to_string_lossy().to_string())) else { return };
        #[cfg(windows)]
        let path = crate::fileops::free_name(&dir, if folder { t("New folder") } else { t("New text document") }, if folder { "" } else { ".txt" });
        #[cfg(not(windows))]
        let path = std::path::PathBuf::from(&dir).join("new");
        let made = if folder { std::fs::create_dir(&path) } else { std::fs::File::create_new(&path).map(|_| ()) };
        if let Err(e) = made {
            storage::log_line(&format!("new {}: {e}", if folder { "folder" } else { "file" }));
            self.note = Some((t("Couldn't create it here (Windows refused).").to_string(), Instant::now()));
            return;
        }
        let path = path.to_string_lossy().to_string();
        #[cfg(windows)]
        crate::fileops::push_undo(crate::fileops::Undo { created: vec![path.clone()], ..Default::default() });
        // In a plain box: placed in it as soon as the desktop is read again.
        if let Some(f) = fence.filter(|f| f.folder.is_none() && f.widget.is_none() && !f.auto_sort) {
            if let Ok(mut l) = self.pasted.lock() {
                l.push((path.clone(), f.id, f.sel_tab));
            }
        }
        self.pending_rename = Some((path, Instant::now()));
        let _ = self.scan_wake.send(());
        self.redraw_all = true;
    }

    /// New shortcut: the person picks a file (or folder); the shortcut is made on the desktop (or
    /// in a folder box's folder) and put in box `in_box` like a new file. The picker waits for
    /// the person, so it runs on its own thread.
    pub(super) fn create_shortcut(&mut self, folder: bool, in_box: u64) {
        let in_box = if in_box != 0 {
            in_box
        } else {
            self.box_under_mouse().or_else(|| self.active_box().map(|b| b.0)).or_else(|| self.layout.default_box_id()).unwrap_or(0)
        };
        let fence = self.layout.fences.iter().find(|f| f.id == in_box);
        let Some(dir) = fence.and_then(|f| f.shown_folder().cloned()).or_else(|| desktop::desktop_dirs().first().map(|d| d.to_string_lossy().to_string())) else { return };
        let place = fence.filter(|f| f.folder.is_none() && f.widget.is_none() && !f.auto_sort).map(|f| (f.id, f.sel_tab));
        #[cfg(windows)]
        {
            let wake = self.scan_wake.clone();
            let pasted = self.pasted.clone();
            let _ = std::thread::Builder::new().name("new-shortcut".into()).spawn(move || {
                let _com = crate::fileops::ComGuard::new();
                let Some(target) = desktop::pick_shortcut_target(folder) else { return };
                match crate::fileops::make_shortcut_file(&target, &dir) {
                    Some(lnk) => {
                        let path = lnk.to_string_lossy().to_string();
                        crate::fileops::push_undo(crate::fileops::Undo { created: vec![path.clone()], ..Default::default() });
                        if let (Some((id, tab)), Ok(mut l)) = (place, pasted.lock()) {
                            l.push((path, id, tab));
                        }
                    }
                    None => storage::log_line("new shortcut: couldn't make it"),
                }
                let _ = wake.send(());
                crate::runloop::wake_after(Duration::ZERO);
            });
        }
        #[cfg(not(windows))]
        let _ = (folder, dir, place);
    }

    /// Shift+Delete: deletes the selected items for good. Windows asks first ("permanently
    /// delete?"), as on the desktop.
    pub(super) fn delete_selected_permanently(&mut self) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        #[cfg(windows)]
        {
            let wake = self.scan_wake.clone();
            crate::fileops::delete_permanently(paths, move || {
                let _ = wake.send(());
            });
        }
        self.ui.selection.clear();
        self.ui.selected = None;
        self.redraw_all = true;
    }
}
