//! What the person asked for, done: one method per kind of `Act` (the dispatcher is
//! `DeskApp::process_actions` in mod.rs).

use super::*;

impl DeskApp {
    pub(super) fn act_drag_out(&mut self, from: u64, paths: Vec<String>, effects: u32) {
        let paths: Vec<String> = paths.into_iter().filter(|p| !desktop::is_virtual(p)).collect();
        // Windows runs the drag from here until the mouse is released (the other
        // program moves, copies or links the files; the desktop watcher then updates
        // the boxes). The box keeps them unless they were moved away.
        #[cfg(windows)]
        if let Some(hwnd) = self.hosts.as_ref().and_then(|h| h.hwnd(from)) {
            crate::droptarget::drag_out(hwnd, &paths, effects);
            let _ = self.scan_wake.send(());
        }
        #[cfg(not(windows))]
        let _ = (from, paths, effects);
        self.redraw_all = true;
    }

    /// Box menu > Group with...: `join` joins `keep`'s group and takes its place.
    pub(super) fn act_group_with(&mut self, keep: u64, join: u64) {
        // A group `join` leaves behind may be dissolved, which moves its last box.
        let mut ids = self.group_members(join);
        if self.layout.group_boxes(keep, join) {
            storage::log_line(&format!("boxes {keep} and {join} grouped"));
            ids.extend([keep, join]);
            self.after_group_change(&ids);
        }
    }

    /// Box menu > Remove from group.
    pub(super) fn act_ungroup(&mut self, id: u64) {
        // All of them: when only one is left it goes back to its own place too.
        let ids = self.group_members(id);
        if self.layout.ungroup_box(id) {
            self.after_group_change(&ids);
        }
    }

    /// A name dragged off the strip of a group: the box leaves the group, appears with its title under the
    /// mouse and follows it until the button is let go (like pulling a tab out of a browser window).
    pub(super) fn act_tear_out(&mut self, id: u64) {
        self.act_ungroup(id);
        #[cfg(windows)]
        if let Some(c) = desktop::cursor_points(1.0) {
            let k = desktop::system_scale();
            if let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == id) {
                // Points: the cursor is in pixels.
                let (cx, cy) = (c.x / k, c.y / k);
                f.rect[0] = cx - f.rect[2] / 2.0;
                f.rect[1] = cy - 14.0;
                let grab = ((f.rect[2] / 2.0 * k).round() as i32, (14.0 * k).round() as i32);
                self.tear = Some((id, grab, Instant::now(), false));
            }
            self.place_box(id);
            crate::runloop::wake_after(Duration::ZERO);
        }
    }

    /// The boxes in the same group as `id` (itself included); empty when it is in none.
    fn group_members(&self, id: u64) -> Vec<u64> {
        self.layout.group_index(id).map(|i| self.layout.groups[i].members.clone()).unwrap_or_default()
    }

    /// A name in a group's strip: show that box (also for a box shortcut).
    pub(super) fn act_group_select(&mut self, id: u64) {
        if self.layout.select_in_group(id) {
            self.after_group_change(&[id]);
        }
    }

    /// After the groups changed: which boxes are shown, and the windows of the boxes involved go
    /// to their places.
    fn after_group_change(&mut self, ids: &[u64]) {
        self.update_away();
        for id in ids {
            self.place_box(*id);
        }
        // Just-shown boxes read their place from their window, so make sure it is up to date.
        self.ui.rebind.extend(ids.iter().copied());
        self.mark_dirty();
        // Show the change at once, not at the next mouse move.
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    }

    pub(super) fn act_drop_files(&mut self, paths: Vec<String>, to: u64, tab: usize, op: u8, folder: Option<String>) {
        // (`op`: 0 like the desktop, 1 move, 2 copy, 3 shortcut; see `drop_op_code`.)
        // A smart box only shows search results: nothing is dropped into it.
        if folder.is_none() && self.layout.fences.iter().any(|f| f.id == to && f.smart.is_some()) {
            return;
        }
        // Into a folder (a folder icon in a box, or a folder box): the folder shows them.
        #[cfg(windows)]
        if let Some(dir) = folder {
            storage::log_line(&format!("dropped {} item(s) into a folder", paths.len()));
            let wake = self.scan_wake.clone();
            crate::fileops::drop_into(paths, dir, drop_op_of(op), move |_| {
                let _ = wake.send(());
                crate::runloop::wake_after(Duration::ZERO);
            });
            return;
        }
        #[cfg(not(windows))]
        let _ = (&folder, op);
        // An auto-sort box collects every desktop item no other box holds: there the
        // items only leave the boxes they were in (box 0 = none).
        let to = if self.layout.fences.iter().any(|f| f.id == to && f.auto_sort) { 0 } else { to };
        let dirs: Vec<String> = desktop::desktop_dirs().iter().map(|d| d.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase()).collect();
        let on_desktop = |p: &str| {
            self.items.contains_key(&p.to_lowercase())
                || std::path::Path::new(p).parent().map(|d| dirs.contains(&d.to_string_lossy().to_lowercase())).unwrap_or(false)
        };
        let (here, mut outside): (Vec<String>, Vec<String>) = paths.into_iter().partition(|p| on_desktop(p));
        // Desktop items are just placed in the box, unless Ctrl (copy) or Alt (shortcut)
        // asked for a new file, as on the desktop.
        if op == 2 || op == 3 {
            outside.extend(here);
        } else {
            for path in here {
                self.actions.push(Act::MoveItem { path, to, tab });
            }
        }
        #[cfg(windows)]
        if let (false, Some(dest)) = (outside.is_empty(), desktop::desktop_dirs().into_iter().next()) {
            storage::log_line(&format!("dropped {} item(s) onto the desktop, in a box", outside.len()));
            let wake = self.scan_wake.clone();
            let landed = self.pasted.clone();
            crate::fileops::drop_into(outside, dest.to_string_lossy().to_string(), drop_op_of(op), move |paths| {
                if let Ok(mut l) = landed.lock() {
                    l.extend(paths.into_iter().map(|p| (p, to, tab)));
                }
                let _ = wake.send(());
                crate::runloop::wake_after(Duration::ZERO);
            });
        }
        #[cfg(not(windows))]
        let _ = outside;
    }

    pub(super) fn act_move_to_new_box(&mut self, path: String) {
        for f in &mut self.layout.fences {
            if !f.auto_sort {
                f.remove_item(&path);
            }
        }
        let id = self.layout.new_id();
        let rect = self.new_fence_rect([420.0, 220.0]);
        let f = self.layout.with_default_look(Fence {
            id,
            rect,
            tabs: vec![Tab { name: "Main".into(), items: vec![path] }],
            ..Fence::default()
        });
        self.layout.fences.push(f);
        self.mark_dirty();
    }

    pub(super) fn act_new_box(&mut self, auto: bool) {
        let id = self.layout.new_id();
        let rect = self.new_fence_rect([520.0, 280.0]);
        let f = self.layout.with_default_look(Fence {
            id,
            rect,
            auto_sort: auto,
            name: if auto { t("Desktop").into() } else { t("New box").into() },
            ..Fence::default()
        });
        self.layout.fences.push(f);
        self.mark_dirty();
    }

    pub(super) fn act_new_widget(&mut self, kind: &'static str) {
        if let Some(k) = widgets::find(kind) {
            let id = self.layout.new_id();
            let rect = self.new_fence_rect(k.default_size);
            self.layout.fences.push(Fence {
                id,
                rect,
                name: t(k.label).into(),
                title_pos: TitlePos::Top,
                widget: Some(WidgetConfig { kind: k.id.into(), data: serde_json::json!({}) }),
                ..Fence::default()
            });
            self.mark_dirty();
            // One that shows nothing yet opens its Widget settings.
            if (k.make)().needs_setup() {
                self.personalize = Some(id);
                self.personalize_tab = personalize::PTab::Widget;
                self.focus_personalize = true;
            }
        }
    }

    pub(super) fn act_delete_box(&mut self, id: u64) {
        // Kept for "Undo" (the last 10, until the program closes).
        if let Some(f) = self.layout.fences.iter().find(|f| f.id == id) {
            self.deleted.push((f.clone(), Instant::now()));
            if self.deleted.len() > 10 {
                self.deleted.remove(0);
            }
        }
        self.layout.fences.retain(|f| f.id != id);
        self.forget_box_state(id);
        // A box in a group: the group (and which of its boxes show) is worked out again.
        self.update_away();
        self.mark_dirty();
    }

    /// Forgets everything kept per box for a box that is gone (window bookkeeping, the icon order
    /// the arrow keys / Ctrl+A / F2 use, cached lists and text-colour decisions), so nothing acts
    /// on a deleted box and a box later given the same id starts clean.
    fn forget_box_state(&mut self, id: u64) {
        let ui = &mut self.ui;
        ui.burst.remove(&id);
        ui.sizes.remove(&id);
        ui.hwnds.remove(&id);
        ui.rounded.remove(&id);
        ui.focused.remove(&id);
        ui.hover_open.remove(&id);
        ui.hover_since.remove(&id);
        ui.rolls.remove(&id);
        ui.hover_at.remove(&id);
        ui.hot_boxes.remove(&id);
        ui.moved_by_person.remove(&id);
        ui.rebind.remove(&id);
        ui.grid_order.remove(&id);
        ui.tabs_cache.remove(&id);
        ui.search_cache.remove(&id);
        self.occluded.remove(&id);
        let ink = &mut self.ink;
        ink.dark.remove(&id);
        ink.rects.remove(&id);
        ink.gen.remove(&id);
        ink.pic.remove(&id);
        ink.tint.remove(&id);
    }

    /// Kept for "Undo" (the last 10, until the program closes).
    pub(super) fn act_tasks_removed(&mut self, id: u64, tasks: widgets::RemovedTasks) {
        self.removed_tasks.push((id, tasks, Instant::now()));
        if self.removed_tasks.len() > 10 {
            self.removed_tasks.remove(0);
        }
        // The note with "Undo" is drawn on the next pass.
        crate::runloop::wake_after(Duration::ZERO);
    }

    /// Puts the last removed tasks back into their To-do box.
    pub(super) fn undo_removed_tasks(&mut self) {
        let Some((id, tasks, _)) = self.removed_tasks.pop() else { return };
        let data = self.layout.fences.iter_mut().find(|f| f.id == id).and_then(|f| f.widget.as_mut()).filter(|w| w.kind == "todo");
        if data.map(|w| widgets::put_back_tasks(&mut w.data, &tasks)).unwrap_or(false) {
            self.mark_dirty();
            self.redraw_all = true;
        }
    }

    pub(super) fn act_restore_deleted(&mut self, id: u64) {
        // By id, not position: another delete in the same pass may have shifted the list.
        if let Some(i) = self.deleted.iter().rposition(|(f, _)| f.id == id) {
            let (mut f, _) = self.deleted.remove(i);
            // Show it: switch to its page, show hidden boxes.
            self.layout.current_page = f.page;
            if self.boxes_hidden {
                self.set_boxes_hidden(false);
            }
            if self.layout.fences.iter().any(|o| o.id == f.id) {
                f.id = self.layout.new_id();
            }
            self.layout.fences.push(f);
            // Asked back on purpose: if its monitor isn't connected, it comes to the main one.
            if let (Some(f), Some(main)) = (self.layout.fences.last(), self.monitors.first()) {
                if self.home_monitor(f).is_none() {
                    let (role, name) = (0, main.name.clone());
                    if let Some(f) = self.layout.fences.last_mut() {
                        f.monitor_role = role;
                        f.monitor_name = name;
                    }
                }
            }
            self.relayout_monitors();
            self.refresh_watched_paths();
            self.mark_dirty();
            self.redraw_all = true;
        }
    }

    pub(super) fn act_export_layout(&mut self) {
        #[cfg(windows)]
        {
            let text = serde_json::to_string_pretty(&self.layout.for_sync()).unwrap_or_default();
            let _ = std::thread::Builder::new().name("export-layout".into()).spawn(move || {
                if let Some(p) = desktop::pick_file(true, t("Export layout"), "DesktopShepherd layout.json") {
                    if let Err(e) = storage::write_atomic(std::path::Path::new(&p), text.as_bytes()) {
                        storage::log_line(&format!("export failed: {e}"));
                    }
                }
            });
        }
    }

    pub(super) fn act_import_layout(&mut self) {
        #[cfg(windows)]
        {
            let picked = self.picked_layout.clone();
            let _ = std::thread::Builder::new().name("import-layout".into()).spawn(move || {
                if let Some(p) = desktop::pick_file(false, t("Import layout"), "") {
                    if let Ok(mut s) = picked.lock() {
                        *s = Some(p);
                    }
                    crate::runloop::wake_after(Duration::ZERO);
                }
            });
        }
    }

    pub(super) fn act_drop_items(&mut self, from: u64, paths: Vec<String>, at: Pos2) {
        match drop_items_decision(&self.layout.fences, from, (at.x, at.y), self.layout.settings.hide_desktop_icons, self.layout.has_auto_box(), cfg!(windows)) {
            // Onto a folder box (not the one they came from): into its folder, moved or
            // copied like dropping them on that folder in File Explorer.
            #[cfg(windows)]
            DropDecision::IntoFolder(dir) => {
                let wake = self.scan_wake.clone();
                crate::fileops::drop_into(paths, dir, None, move |_| {
                    let _ = wake.send(());
                    crate::runloop::wake_after(Duration::ZERO);
                });
            }
            #[cfg(not(windows))]
            DropDecision::IntoFolder(_) => {}
            // Onto the source box, a widget or a folder box, or onto the bare desktop
            // with Windows' icons hidden and no auto-sort box (nothing would show
            // them there): they stay where they are.
            DropDecision::Ignore => {}
            DropDecision::IntoShelf(id) => {
                if let Some(w) = self.layout.fences.iter_mut().find(|f| f.id == id).and_then(|f| f.widget.as_mut()) {
                    if crate::shelf::add(&mut w.data, &paths) {
                        self.mark_dirty();
                        self.redraw_all = true;
                    }
                }
            }
            DropDecision::MoveTo { id, tab } => {
                for p in paths {
                    self.actions.push(Act::MoveItem { path: p, to: id, tab });
                }
            }
            // Onto the auto-sort box or the desktop: out of their box.
            DropDecision::RemoveFromSource => {
                if let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == from && !f.auto_sort) {
                    for p in &paths {
                        f.remove_item(p);
                    }
                    self.mark_dirty();
                }
            }
        }
    }

    pub(super) fn act_restore_backup(&mut self, p: PathBuf) {
        let from_sync = std::mem::take(&mut self.restoring_sync);
        if let Some(mut l) = storage::load_backup(&p) {
            storage::backup_now(&self.layout);
            if from_sync {
                l.keep_agenda_urls_from(&self.layout);
            }
            l.settings.keep_this_pcs_choices(&self.layout.settings, from_sync);
            sanitize(&mut l);
            self.layout = l;
            // A layout another PC saved holds that PC's box places. Put every box on its monitor
            // here (by role or display, with its offset, or where they were last with these
            // monitors), and hide the ones whose monitor isn't connected, instead of showing them
            // at places that only exist on the other PC.
            if from_sync {
                self.visiting.clear();
                self.switch_setup_or_relayout();
                self.sync_echo.loaded();
            }
            // Boxes keep the pages they were saved on.
            self.layout_replaced = true;
            self.place_all_boxes();
            self.mark_dirty();
            // Folder boxes of the restored layout are read now, not at the next once-a-minute read.
            self.refresh_watched_paths();
            self.apply_icon_hiding();
            // The restored settings take effect, and the list shows the backup just made.
            #[cfg(windows)]
            {
                desktop::set_start_with_windows(self.layout.settings.start_with_windows);
                desktop::set_low_priority(self.layout.settings.low_priority);
            }
            self.backups = storage::list_backups();
        }
    }

    pub(super) fn act_item_menu(&mut self, from: u64, path: String, extended: bool) {
        // A game found by a store has no file for Windows' menu: our own menu (Play, Hide...).
        #[cfg(windows)]
        if crate::games::is_game_path(&path) {
            let at = desktop::cursor_points(desktop::system_scale()).unwrap_or_default();
            self.ui.menu = Some(OpenMenu::new(MenuTarget::Item(from, path), at, OpenMenu::START_SIZE));
            return;
        }
        #[cfg(windows)]
        {
            let (paths, extras, targets) = self.item_menu_parts(from, &path);
            if crate::shellmenu::spawn(&paths, &extras, extended) {
                self.menu_ctx = Some((path.clone(), paths, targets));
                self.menu_fallback = Some((from, path.clone()));
            } else {
                // The helper couldn't start: DesktopShepherd' own menu instead.
                let at = desktop::cursor_points(desktop::system_scale()).unwrap_or_default();
                self.ui.menu = Some(OpenMenu::new(MenuTarget::Item(from, path.clone()), at, OpenMenu::START_SIZE));
            }
        }
        #[cfg(not(windows))]
        let _ = (from, path, extended);
    }

    pub(super) fn act_browse(&mut self, id: u64, to: Option<String>) {
        if let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == id) {
            f.browse = to;
            f.sel_tab = 0;
        }
        self.refresh_watched_paths();
        self.redraw_all = true;
    }

    pub(super) fn act_recycle(&mut self, paths: Vec<String>) {
        let paths: Vec<String> = paths.into_iter().filter(|p| !desktop::is_virtual(p)).collect();
        #[cfg(windows)]
        if !paths.is_empty() {
            let wake = self.scan_wake.clone();
            crate::fileops::recycle(paths, move || {
                let _ = wake.send(());
            });
        }
    }

    pub(super) fn act_open_with(&mut self, program: String, paths: Vec<String>) {
        #[cfg(windows)]
        crate::fileops::open_with(&program, &paths);
        #[cfg(not(windows))]
        let _ = (program, paths);
    }

    pub(super) fn act_prepare_menu(&mut self, from: u64, path: String, extended: bool) {
        #[cfg(windows)]
        if !crate::games::is_game_path(&path) {
            let (paths, extras, _) = self.item_menu_parts(from, &path);
            crate::shellmenu::prepare(&paths, &extras, extended);
        }
        #[cfg(not(windows))]
        let _ = (from, path, extended);
    }

    pub(super) fn act_new_folder_box(&mut self, smart: bool) {
        #[cfg(windows)]
        {
            let wake = self.scan_wake.clone();
            let picked = self.picked_folder.clone();
            let _ = std::thread::Builder::new().name("folder-picker".into()).spawn(move || {
                if let Some(dir) = desktop::pick_folder(if smart { "Choose the folder to search" } else { "Choose a folder for the box" }) {
                    if let Ok(mut p) = picked.lock() {
                        // A smart box is marked by a prefix no real folder path can have.
                        *p = Some(if smart { format!("smart:{dir}") } else { dir });
                    }
                    let _ = wake.send(());
                    crate::runloop::wake_after(Duration::ZERO);
                }
            });
        }
    }

    /// A Games box: no folder to pick, it starts with every store on (Battle.net off) and fills itself.
    pub(super) fn act_new_games_box(&mut self) {
        let id = self.layout.new_id();
        let rect = self.new_fence_rect([520.0, 340.0]);
        let page = self.layout.current_page;
        let mut f = self.layout.with_default_look(Fence { id, rect, name: t("Games").into(), sort: SortKind::Name, games: Some(crate::model::GamesSpec::default()), page, ..Fence::default() });
        // Tabs along the top: one per store.
        f.title_pos = crate::model::TitlePos::Top;
        f.tab_pos = crate::model::TabPos::Top;
        self.layout.fences.push(f);
        self.mark_dirty();
        self.refresh_watched_paths();
    }

    pub(super) fn act_hide_game(&mut self, from: u64, path: String) {
        if let Some(g) = self.layout.fences.iter_mut().find(|f| f.id == from).and_then(|f| f.games.as_mut()) {
            if !g.hidden.iter().any(|h| h.eq_ignore_ascii_case(&path)) {
                g.hidden.push(path);
            }
            self.ui.selected = None;
            self.ui.selection.clear();
            self.redraw_all = true;
            self.mark_dirty();
        }
    }

    pub(super) fn act_set_box_hotkey(&mut self, id: u64, n: u8) {
        for f in &mut self.layout.fences {
            if f.id == id {
                f.hotkey = n;
            } else if n != 0 && f.hotkey == n {
                f.hotkey = 0;
            }
        }
        self.mark_dirty();
    }

    pub(super) fn act_apply_look_to_all(&mut self, id: u64) {
        if self.layout.apply_look_to_all(id) {
            self.mark_dirty();
        }
    }

    pub(super) fn act_paste_look(&mut self, id: u64) {
        let Some(look) = self.ui.copied_look.as_deref().cloned() else { return };
        if self.wear_look(id, look) {
            self.redraw_all = true;
            self.mark_dirty();
        }
    }

    /// Gives box `id` a look that comes without a picture: like a built-in one, so the box keeps its
    /// own picture (and, per the "keep" options, its title symbol and placement).
    fn wear_look(&mut self, id: u64, look: Fence) -> bool {
        let (icon, pos) = (self.layout.settings.look_keep_title_icon, self.layout.settings.look_keep_title_pos);
        let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == id) else { return false };
        personalize::apply_look_entry(f, &[crate::model::LookPreset { name: String::new(), look }], &[], 0, icon, pos);
        true
    }

    /// What the look file window came back with: a loaded look joins the saved ones, and the box
    /// whose Looks page asked for it tries it on (if that window is still open).
    pub(super) fn take_look_file(&mut self) {
        let Some(done) = lookfile::take() else { return };
        match done {
            lookfile::Done::Failed(problem) => {
                let text = match problem {
                    lookfile::Problem::NotSaved => t("Couldn't save the look to that file."),
                    lookfile::Problem::Unreadable => t("Couldn't load the look: the file can't be read."),
                    lookfile::Problem::NotALook => t("Couldn't load the look: this is not a DesktopShepherd look file."),
                };
                self.note = Some((text.to_string(), Instant::now()));
            }
            lookfile::Done::Loaded { box_id, name, look } => {
                let max = crate::model::MAX_LOOK_PRESETS;
                if self.layout.look_presets.len() >= max {
                    self.note = Some((tf("Couldn't load the look: you already have {} saved looks. Delete one first.", &[&max]), Instant::now()));
                } else {
                    let builtin = crate::model::BUILTIN_LOOK_NAMES.iter().map(|n| t(n).to_string());
                    let taken: Vec<String> = self.layout.look_presets.iter().map(|p| p.name.clone()).chain(builtin).collect();
                    let name = lookfile::unique_look_name(&name, t("Look"), &taken);
                    let preset = crate::model::LookPreset::from_fence(&name, &look);
                    if self.personalize == Some(box_id) && self.wear_look(box_id, preset.look.clone()) {
                        self.loaded_look = Some(name);
                    }
                    self.layout.look_presets.push(preset);
                    self.mark_dirty();
                }
            }
        }
        self.redraw_all = true;
    }
}
