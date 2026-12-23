//! One pass of the app (`DeskApp::update_inner` in mod.rs) is a list of small steps; each lives
//! here as a method, called in a fixed order. Never reorder them: later steps read what earlier
//! ones changed.

use super::*;

impl DeskApp {
    /// Full-screen app, maximized window, screen off or locked: pause state and hotkeys.
    pub(super) fn check_pause_state(&mut self, ctx: &egui::Context) {
        // A full-screen app/game, a maximized window, a switched-off screen or a locked session:
        // boxes nobody can see are not drawn (per box, below); a real full-screen app also gets the
        // global shortcuts back and holds the toasts.
        #[cfg(windows)]
        {
            desktop::poll_fullscreen();
            let on = self.layout.settings.pause_fullscreen;
            let fs = desktop::fullscreen_app_running();
            let paused = on && fs;
            let asleep = crate::runloop::display_asleep(); // nobody sees the desktop then, whatever the setting
            // A maximized window always covers its monitor; a real full-screen one only with the setting.
            self.occ_rect = if fs && !on { None } else { desktop::covered_monitor() };
            self.other_windows = desktop::other_windows();
            if asleep != self.asleep {
                self.asleep = asleep;
                storage::log_line(if asleep { "paused: screen off or session locked" } else { "resumed: screen on" });
            }
            if paused != self.fs_paused {
                self.fs_paused = paused;
                storage::log_line(if paused { "paused: full-screen app" } else { "resumed" });
                crate::runloop::set_hotkeys_paused(paused);
                if !paused {
                    self.register_hotkeys_again();
                    ctx.request_repaint();
                }
            }
            // Waiting for a new shortcut ends with the settings window; then everything is
            // registered as configured again.
            if crate::runloop::capturing() != 0 && !self.manager_open {
                crate::runloop::end_capture();
            }
            if crate::runloop::take_register_again() {
                self.register_hotkeys_again();
                self.redraw_all = true; // the settings window shows whether Windows accepted them
            }
        }
    }

    /// Every global shortcut was given back: register them all as configured on this pass.
    fn register_hotkeys_again(&mut self) {
        self.hotkey_applied = None;
        self.hide_hotkey_applied = None;
        self.reveal_hotkey_applied = None;
        self.page_hotkeys_set = false;
        self.box_hotkeys_applied = None;
        self.cfg_fp = None;
    }

    /// Desktop reads from the background thread; true when the items changed.
    pub(super) fn drain_scan_results(&mut self) -> bool {
        let mut changed_files = false;
        // Names Ctrl+Z put back: the boxes follow before new desktop items are placed.
        self.follow_undone();
        while let Ok(found) = self.scan_rx.try_recv() {
            // The Recycle Bin went from empty to full or back: fetch its picture again.
            let bin = desktop::RECYCLE_BIN.to_lowercase();
            let was = self.items.get(&bin).map(|i| i.size > 0);
            let now = found.get(&bin).map(|i| i.size > 0);
            if was.is_some() && now.is_some() && was != now {
                self.icons.forget(desktop::RECYCLE_BIN);
            }
            // Files that changed since the last read get their picture fetched again. (The Recycle
            // Bin is handled above.)
            for (key, new) in found.iter().filter(|(k, _)| **k != bin) {
                if let Some(preview_only) = self.items.get(key).and_then(|old| picture_changed(old, new)) {
                    self.icons.changed(&new.path, preview_only);
                }
            }
            self.items = found;
            self.items_rev = self.items_rev.wrapping_add(1);
            changed_files = true;
        }
        if changed_files {
            let keep: HashSet<String> = self.items.keys().cloned().collect();
            self.icons.forget_missing(&keep);
            self.redraw_all = true;
        }
        changed_files
    }

    /// Typing on the desktop (type to jump, quick search, Enter, Delete, Ctrl+C...).
    pub(super) fn desktop_typing(&mut self) {
        // Typing on the desktop: while the desktop itself has the focus (and Windows' icons are
        // hidden, so Explorer's own type-to-select isn't needed), borrow the letter keys.
        #[cfg(windows)]
        if self.persist {
            let mode = self.layout.settings.desktop_typing;
            let want = self.layout.settings.hide_desktop_icons && desktop::foreground_is_desktop();
            crate::runloop::set_typing_keys(want, mode != 0);
            if desktop::foreground_changed_recently() {
                // The focus may still be settling: look again shortly.
                crate::runloop::wake_after(Duration::from_millis(150));
            }
            for (mods, vk) in crate::runloop::take_typed() {
                // Modifiers: 1 Alt, 2 Ctrl, 4 Shift (the key table is `fence_logic::typed_command`).
                match typed_command(mods, vk, mode) {
                    TypedCmd::ShowProperties => self.show_properties(),
                    TypedCmd::DeletePermanently => self.delete_selected_permanently(),
                    TypedCmd::ItemMenu => {
                        // Shift+F10 / the menu key: the right-click menu of the selected icon.
                        if let (Some(p), Some((from, _, _))) = (self.ui.selected.clone(), self.active_box()) {
                            // (Shift is part of Shift+F10 itself: the ordinary menu, as in File Explorer.)
                            self.actions.push(Act::ItemMenu { from, path: p, extended: false });
                        }
                    }
                    TypedCmd::NewFolder => self.create_new(true, 0),
                    TypedCmd::CycleTab(step) => self.cycle_tab(step),
                    TypedCmd::OpenSelected => {
                        // Enter opens what is selected.
                        if let Some(p) = self.ui.selected.clone() {
                            desktop::open_item(&p);
                            self.actions.push(Act::Opened(p));
                        }
                    }
                    TypedCmd::ClearSelection => {
                        self.ui.selection.clear();
                        self.ui.selected = None;
                        self.redraw_all = true;
                    }
                    TypedCmd::Arrow => self.arrow_key(vk),
                    TypedCmd::Delete => self.delete_selected(),
                    TypedCmd::Rename => self.start_rename(),
                    TypedCmd::SelectAll => self.select_all_in_box(),
                    TypedCmd::Copy | TypedCmd::Cut => {
                        let paths = self.selected_paths();
                        crate::fileops::set_clipboard_files(crate::runloop::main_hwnd(), &paths, vk == 0x58);
                    }
                    TypedCmd::Paste => self.paste_files(None, false),
                    // Ctrl+Z: undo the last file operation done in the boxes, like on the desktop.
                    TypedCmd::Undo => self.undo_last(),
                    TypedCmd::Redo => self.redo_last(),
                    // Letters typed before the search window has the keyboard still count.
                    TypedCmd::Search(c) => match self.search.as_mut() {
                        Some(s) => s.query.push(c),
                        None => self.search = Some(SearchState { query: c.to_string(), ..Default::default() }),
                    },
                    TypedCmd::TypeAhead(c) => self.type_ahead(c),
                    TypedCmd::Nothing => {}
                }
            }
        }
    }

    /// The desktop's right-click menu entries follow the setting.
    pub(super) fn apply_desktop_menu_setting(&mut self) {
        // The desktop's right-click menu entries, whenever the setting changes (and once at start,
        // so they point at this copy of the program).
        #[cfg(windows)]
        if self.persist && self.desktop_menu_applied != Some(self.layout.settings.desktop_menu) {
            let on = self.layout.settings.desktop_menu;
            self.desktop_menu_applied = Some(on);
            let _ = std::thread::Builder::new().name("desktop-menu".into()).spawn(move || desktop::set_desktop_menu(on));
        }
    }

    /// Start Windows' right-click menu helper 20 s after start.
    pub(super) fn warm_up_menu_helper(&mut self) {
        // Windows' right-click menu: start its helper 20 s after start and let it load other
        // programs' menu add-ons, so even the first right-click opens at once (like Explorer's).
        #[cfg(windows)]
        if self.persist && !self.menu_warmed {
            if self.started_at.elapsed() >= Duration::from_secs(20) {
                self.menu_warmed = true;
                if let Some(p) = self.items.values().find(|it| it.on_desktop && !it.is_dir).map(|it| it.path.clone()) {
                    crate::shellmenu::warm_up(&p);
                }
            } else {
                crate::runloop::wake_after(Duration::from_secs(21) - self.started_at.elapsed().min(Duration::from_secs(20)));
            }
        }
    }

    /// Look for a new version at start (after 20 s) and once a day.
    pub(super) fn schedule_update_check(&mut self) {
        // New versions on GitHub (Settings > General): at start (after 20 s) and once a day.
        if self.persist && !crate::store::is_packaged() && self.layout.settings.check_updates && self.layout.settings.updates_asked {
            if self.started_at.elapsed() >= Duration::from_secs(20) {
                crate::update::check(Duration::from_secs(24 * 3600), false);
            } else {
                crate::runloop::wake_after(Duration::from_secs(21) - self.started_at.elapsed().min(Duration::from_secs(20)));
            }
        }
    }

    /// OneDrive sync: load the shared layout if another PC saved a newer one.
    pub(super) fn check_onedrive_sync(&mut self) {
        // OneDrive sync: every 20 s, load the shared layout if another PC saved a newer one.
        if self.persist && self.layout.settings.sync_onedrive && self.sync_check_at.elapsed() >= Duration::from_secs(20) {
            self.sync_check_at = Instant::now();
            match sync_step(storage::sync_modified(), self.sync_seen, storage::layout_modified()) {
                SyncStep::Load(t) => {
                    self.sync_seen = Some(t);
                    if let Some(p) = storage::sync_path() {
                        storage::log_line("sync: loading the layout saved on another PC");
                        self.restoring_sync = true;
                        self.actions.push(Act::RestoreBackup(p));
                    }
                }
                SyncStep::Write => self.sync_seen = storage::write_sync(&self.layout),
                SyncStep::Nothing => {}
            }
            crate::runloop::wake_after(Duration::from_secs(21));
        }
    }

    /// App search setting, and a layout file picked in Settings > Backup and sync (import).
    pub(super) fn take_picked_layout(&mut self) {
        crate::apps::set_enabled(self.layout.settings.search_apps);
        crate::settings_links::set_enabled(self.layout.settings.search_settings);
        if let Some(p) = self.picked_layout.lock().ok().and_then(|mut p| p.take()) {
            self.actions.push(Act::RestoreBackup(std::path::PathBuf::from(p)));
        }
    }

    /// New boxes from Ctrl+Alt+B, the menus or the desktop right-click menu.
    pub(super) fn handle_new_box_requests(&mut self) {
        // New boxes from Ctrl+Alt+B, the menus or the desktop's right-click menu.
        #[cfg(windows)]
        if self.persist {
            if crate::runloop::take_draw_request() || std::mem::take(&mut self.ui.start_draw) {
                crate::drawbox::start();
            }
            let mut requests = crate::runloop::take_new_requests();
            if !self.pending_checked {
                self.pending_checked = true;
                requests.extend(desktop::take_pending_new_request());
            }
            for req in requests {
                let mut parts = req.split_whitespace();
                let what = parts.next().unwrap_or("").to_string();
                let x: f32 = parts.next().and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite() && v.abs() < 100_000.0).unwrap_or(200.0);
                let y: f32 = parts.next().and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite() && v.abs() < 100_000.0).unwrap_or(200.0);
                let s = desktop::system_scale();
                let at = Pos2::new(x / s, y / s);
                if what == "draw" {
                    crate::drawbox::start();
                    continue;
                }
                self.ui.new_place = Some((NewPlace::At(at), Instant::now()));
                match what.as_str() {
                    "box" => self.actions.push(Act::NewFence { auto: false }),
                    "folder" => self.actions.push(Act::NewFolderBox),
                    w => {
                        if let Some(k) = w.strip_prefix("widget:").and_then(widgets::find) {
                            self.actions.push(Act::NewWidget(k.id));
                        }
                    }
                }
                // Make sure it can be seen: the page shown, boxes not hidden.
                if self.boxes_hidden {
                    self.set_boxes_hidden(false);
                }
            }
            if let Some(Some([l, t, r, b])) = crate::drawbox::take_result() {
                let s = desktop::system_scale();
                let rect = Rect::from_min_max(Pos2::new(l as f32 / s, t as f32 / s), Pos2::new(r as f32 / s, b as f32 / s));
                self.ui.new_place = Some((NewPlace::Rect(rect), Instant::now()));
                // Ask what to create, at the corner where the drag ended.
                self.ui.confirm_delete = None;
                // Its real height up front, so near the bottom edge it opens upward.
                let size = Vec2::new(270.0, 34.0 * 4.0 + 24.0);
                self.ui.menu = Some(OpenMenu::new(MenuTarget::Create, rect.max, size));
                self.redraw_all = true;
            }
        }
    }

    /// Box shortcuts (Ctrl+Alt+F2..F10).
    pub(super) fn handle_box_shortcuts(&mut self, cfg_changed: bool) {
        // Box shortcuts (Ctrl+Alt+F2..F10): bring the box into view, or roll it up / down.
        #[cfg(windows)]
        if self.persist {
            if cfg_changed {
                let mut nums: Vec<u8> = self.layout.fences.iter().map(|f| f.hotkey).filter(|n| (1..=9).contains(n)).collect();
                nums.sort_unstable();
                nums.dedup();
                if self.box_hotkeys_applied.as_ref() != Some(&nums) {
                    crate::runloop::set_box_hotkeys(&nums);
                    self.box_hotkeys_applied = Some(nums);
                }
            }
            for n in crate::runloop::take_box_keys() {
                let Some(i) = self.layout.fences.iter().position(|f| f.hotkey == n) else { continue };
                let (page, id) = (self.layout.fences[i].page, self.layout.fences[i].id);
                let mut shown = true;
                // A box hidden in a group: the shortcut brings it forward in the group's place.
                if self.layout.inactive_members().contains(&id) {
                    self.act_group_select(id);
                    shown = false;
                }
                if self.boxes_hidden {
                    self.set_boxes_hidden(false);
                    shown = false;
                }
                if page != self.layout.current_page {
                    self.layout.current_page = page;
                    self.mark_dirty();
                    shown = false;
                }
                let f = &mut self.layout.fences[i];
                if shown || !f.expanded {
                    // Already in view: roll it up or down (a rolled-up box always opens).
                    f.expanded = !f.expanded;
                    self.ui.hover_open.remove(&id);
                    self.mark_dirty();
                }
                self.redraw_all = true;
            }
        }
    }

    /// Virtual desktops: boxes follow the desktop shown.
    pub(super) fn follow_virtual_desktop(&mut self) {
        // Virtual desktops: boxes come along to the desktop shown, and (if linked) each desktop
        // shows its own page.
        #[cfg(windows)]
        if self.persist {
            if let Some(vd) = crate::vdesk::current() {
                if self.vdesk_seen != Some(vd) {
                    let first = self.vdesk_seen.is_none();
                    self.vdesk_seen = Some(vd);
                    let hw: Vec<isize> = self.ui.hwnds.values().copied().collect();
                    let hw: Vec<isize> = hw.iter().flat_map(|h| [Some(*h), crate::shadow::window_of(*h)]).flatten().collect();
                    crate::vdesk::bring_windows_here(&hw);
                    if self.layout.settings.link_vdesks && !first && self.layout.current_page != vd as u32 {
                        self.layout.current_page = vd as u32;
                        self.mark_dirty();
                    }
                }
            }
        }
    }

    /// Pages: page shortcuts, then show only the current page boxes.
    pub(super) fn update_pages(&mut self) {
        // Pages: Ctrl+Alt+PageDown / PageUp, or the tray; then show only the current page's boxes.
        #[cfg(windows)]
        if self.persist {
            if !self.page_hotkeys_set {
                crate::runloop::set_page_hotkeys();
                self.page_hotkeys_set = true;
            }
            let step = crate::runloop::take_page_step() + std::mem::take(&mut self.ui.page_step);
            let count = fence_logic::page_count(self.layout.fences.iter().map(|f| f.page), self.layout.current_page);
            if step != 0 && count > 1 {
                self.layout.current_page = fence_logic::next_page(self.layout.current_page, step, count);
                self.mark_dirty();
            }
            self.ui.page_count = count;
            self.ui.current_page = self.layout.current_page;
            let want = (self.layout.current_page, self.boxes_hidden, self.layout.fences.iter().map(|f| (f.id, f.page, self.away.contains(&f.id))).collect::<Vec<_>>());
            if self.shown_for.as_ref() != Some(&want) {
                self.end_reveal(); // the boxes shown changed: the new ones would not be on top
                let mut shown_ids: HashSet<u64> = HashSet::new();
                for f in &self.layout.fences {
                    let show = !self.boxes_hidden && f.page == self.layout.current_page && !self.away.contains(&f.id);
                    if let Some(h) = self.ui.hwnds.get(&f.id) {
                        desktop::show_box_window(*h, show);
                    }
                    if show {
                        shown_ids.insert(f.id);
                    } else if let Some(hosts) = self.hosts.as_mut() {
                        hosts.release_hidden(f.id);
                    }
                }
                // The icon order kept for the arrow keys, Ctrl+A and F2 only for boxes on screen (shown
                // boxes fill it again when drawn): otherwise those keys could act on a hidden box
                // that lists the same icon.
                self.ui.grid_order.retain(|id, _| shown_ids.contains(id));
                self.shown_for = Some(want);
                self.redraw_all = true;
                // Nothing stays selected in a box you can no longer see (Delete would remove it).
                self.ui.selection.clear();
                self.ui.selected = None;
                self.ui.icon_rename = None; // its box may not be shown any more
            }
        }
    }

    /// Hide/show all boxes (shortcut or tray).
    pub(super) fn handle_hide_hotkey(&mut self) {
        // Hide/show all boxes (shortcut or tray).
        #[cfg(windows)]
        if self.persist {
            let want = crate::runloop::keys_of(self.layout.settings.hide_hotkey, self.layout.settings.hide_keys);
            if self.hide_hotkey_applied != Some(want) {
                self.hide_hotkey_ok = crate::runloop::set_hide_hotkey(want);
                self.hide_hotkey_applied = Some(want);
            }
            if crate::runloop::take_hide_request() || std::mem::take(&mut self.ui.toggle_hidden) {
                self.set_boxes_hidden(!self.boxes_hidden);
            }
        }
    }

    /// Quick Reveal: the shortcut (or the tray entry) lifts every visible box above the other
    /// windows; it ends on the next press, when another program's window comes to the front, after
    /// 8 seconds, or when the boxes shown change (page, hide all).
    pub(super) fn handle_reveal(&mut self) {
        // A Ctrl + drag moved several boxes: they were not redrawn, so read where they ended up
        // now and once more shortly after (the last window moves are asynchronous).
        if std::mem::take(&mut self.ui.group_moved) {
            self.redraw_all = true;
            self.group_redraw_at = Some(Instant::now() + Duration::from_millis(300));
            crate::runloop::wake_after(Duration::from_millis(350));
        }
        if self.group_redraw_at.is_some_and(|t| t <= Instant::now()) {
            self.group_redraw_at = None;
            self.redraw_all = true;
        }
        const REVEAL_SECS: u64 = 8;
        #[cfg(windows)]
        if self.persist {
            let want = crate::runloop::keys_of(self.layout.settings.reveal_hotkey, self.layout.settings.reveal_keys);
            if self.reveal_hotkey_applied != Some(want) {
                self.reveal_hotkey_ok = crate::runloop::set_reveal_hotkey(want);
                self.reveal_hotkey_applied = Some(want);
            }
            let pressed = crate::runloop::take_reveal_request() | std::mem::take(&mut self.ui.toggle_reveal);
            let other_window = desktop::take_other_foreground();
            match self.revealed {
                None if pressed && !self.boxes_hidden && !self.fs_paused => {
                    let hs = self.shown_box_hwnds();
                    if !hs.is_empty() {
                        desktop::set_boxes_on_top(&hs, true);
                        self.revealed = Some(Instant::now());
                        self.redraw_all = true; // boxes covered by windows were not being drawn
                        crate::runloop::wake_after(Duration::from_secs(REVEAL_SECS) + Duration::from_millis(100));
                    }
                }
                Some(since) if pressed || other_window || self.boxes_hidden || self.fs_paused || since.elapsed() >= Duration::from_secs(REVEAL_SECS) => {
                    self.end_reveal();
                }
                Some(since) => {
                    let left = Duration::from_secs(REVEAL_SECS).saturating_sub(since.elapsed());
                    crate::runloop::wake_after(left + Duration::from_millis(100));
                }
                None => {}
            }
        }
    }

    /// Window handles of the boxes on screen now (this page, not hidden, monitor connected).
    fn shown_box_hwnds(&self) -> Vec<isize> {
        self.layout.fences.iter().filter(|f| f.page == self.layout.current_page && !self.away.contains(&f.id)).filter_map(|f| self.ui.hwnds.get(&f.id).copied()).collect()
    }

    /// Quick Reveal over: every box (shown or not) back just above the desktop, and once more
    /// shortly after, as the shadows move on another thread.
    pub(super) fn end_reveal(&mut self) {
        if self.revealed.take().is_none() {
            return;
        }
        let all: Vec<isize> = self.ui.hwnds.values().copied().collect();
        desktop::set_boxes_on_top(&all, false);
        self.restack_at.push(Instant::now() + Duration::from_millis(300));
        self.redraw_all = true;
        crate::runloop::wake_after(Duration::from_millis(350));
    }

    /// The quick-search shortcut.
    pub(super) fn handle_search_hotkey(&mut self) {
        // The quick-search shortcut: (re)register it when the setting changes; a press toggles
        // the search window.
        #[cfg(windows)]
        if self.persist {
            let want = crate::runloop::keys_of(self.layout.settings.search_hotkey, self.layout.settings.search_keys);
            if self.hotkey_applied != Some(want) {
                self.hotkey_ok = crate::runloop::set_search_hotkey(want);
                self.hotkey_applied = Some(want);
            }
            if crate::runloop::take_search_request() {
                if self.search.is_some() {
                    self.search = None;
                } else {
                    self.ui.open_search = true;
                }
                self.redraw_all = true;
            }
        }
    }

    /// Icon sizes in use; drop icons of sizes no box shows any more.
    pub(super) fn update_icon_sizes(&mut self, cfg_changed: bool) {
        // Icon sizes in use (pixels): when they change (View > Small/Medium/Large), drop the
        // icons of sizes no box shows any more.
        let s = desktop::system_scale();
        let sizes: Vec<u32> = if cfg_changed {
            let mut v: Vec<u32> = self.layout.fences.iter().map(|f| ((f.icon_size as f32 * s).round() as u32).clamp(16, 256)).collect();
            v.sort_unstable();
            v.dedup();
            v
        } else {
            self.icon_sizes.clone() // nothing it depends on changed
        };
        // The quick-search list (22 pt) and the settings window's layout preview fetch icons in
        // other sizes: drop those when the window closes (search boxes keep their 20 pt ones).
        let extra_open = self.search.is_some() || self.manager_open;
        let closed_extra = self.extra_icons_open && !extra_open;
        self.extra_icons_open = extra_open;
        if sizes != self.icon_sizes || closed_extra {
            if !self.icon_sizes.is_empty() || closed_extra {
                let mut keep: HashSet<u32> = sizes.iter().copied().collect();
                if self.layout.fences.iter().any(|f| f.widget.as_ref().map(|w| w.kind == "search").unwrap_or(false)) {
                    keep.insert(((20.0 * s).round() as u32).clamp(16, 256));
                }
                self.icons.keep_only_sizes(&keep);
            }
            self.icon_sizes = sizes;
        }
    }

    /// Windows' accent colour or the setting changed: style everything again. True when Windows' colours changed.
    pub(super) fn refresh_colours(&mut self) -> bool {
        // Windows' accent colour changed, or the setting: style everything again.
        #[cfg(windows)]
        let colour_changed = crate::runloop::take_colors_changed();
        #[cfg(not(windows))]
        let colour_changed = false;
        if (colour_changed || self.accent_applied != Some(self.layout.settings.follow_accent)) && refresh_accent(self.layout.settings.follow_accent) {
            self.font_names = vec!["\u{0}restyle".into()]; // forces the restyle below
        }
        self.accent_applied = Some(self.layout.settings.follow_accent);
        // Windows' region settings changed: the widgets write times and dates the new way.
        if crate::regional::take_changed() {
            self.redraw_all = true;
        }
        colour_changed
    }

    /// The night look of Settings: at night every box wears the chosen look, by day its own.
    /// Cheap when nothing is set (it only looks at the boxes).
    pub(super) fn sync_night_look(&mut self) {
        use chrono::Timelike;
        let s = &self.layout.settings;
        if s.night_look.is_none() && !self.layout.fences.iter().any(|f| f.day_look.is_some()) {
            return;
        }
        let secs = chrono::Local::now().num_seconds_from_midnight();
        let night = crate::model::night_active(s.night_from, s.night_to, secs);
        if self.layout.sync_night_look(night) {
            self.mark_dirty();
        }
    }

    /// Boxes coloured from the wallpaper.
    pub(super) fn refresh_wallpaper_colours(&mut self) {
        // Boxes coloured from the wallpaper: its main colour behind each of them now.
        #[cfg(windows)]
        {
            let sc = desktop::system_scale();
            for f in self.layout.fences.iter_mut().filter(|f| f.uses_wallpaper_colour()) {
                let px = [(f.rect[0] * sc).round() as i32, (f.rect[1] * sc).round() as i32, ((f.rect[0] + f.rect[2]) * sc).round() as i32, ((f.rect[1] + f.rect[3]) * sc).round() as i32];
                let c = crate::backdrop::main_color(px);
                if c != f.wall_rgb {
                    storage::log_line(&format!("wallpaper colour for box {}: {:?}", f.id, c));
                    f.wall_rgb = c;
                    self.redraw_all = true;
                }
            }
        }
    }

    /// Adaptive text: the wallpaper reader runs only while the setting is on.
    pub(super) fn sync_adaptive_text(&mut self, colour_changed: bool) {
        // The wallpaper pictures of the look cards are freed once no card is on screen.
        super::ui_kit::look_cards_idle();
        // Adaptive text: the wallpaper reader runs only while the setting is on.
        #[cfg(windows)]
        {
            let on = self.layout.settings.auto_ink || self.layout.fences.iter().any(|f| f.uses_wallpaper_colour() || (f.uses_wall_blur() && f.blur_gray > 0));
            if self.ink_applied != Some(on) {
                crate::backdrop::set_enabled(on);
                if !on {
                    self.ink.clear_decisions();
                }
                self.redraw_all = true;
                self.ink_applied = Some(on);
            } else if on && colour_changed {
                crate::backdrop::poke();
            }
        }
    }

    /// Light or dark menus and settings.
    pub(super) fn refresh_theme(&mut self, colour_changed: bool) {
        // Light or dark menus and settings: Windows changed, or the setting did.
        let theme_changed = (colour_changed && crate::theme::refresh()) | crate::theme::set_choice(self.layout.settings.theme);
        if theme_changed {
            self.panel_force = true;
        }
    }

    /// Fonts chosen in boxes: load the ones in use (before any box draws this pass).
    pub(super) fn update_fonts(&mut self, ctx: &egui::Context, cfg_changed: bool) {
        // Fonts chosen in boxes: load the ones in use (before any box draws this pass).
        let restyle_forced = self.font_names.first().map(|n| n.starts_with('\u{0}')).unwrap_or(false);
        let mut wanted: Vec<String> = Vec::new();
        if cfg_changed || restyle_forced {
            wanted = self.layout.fences.iter().filter(|f| !f.font.is_empty()).map(|f| f.font.clone()).collect();
            wanted.sort();
            wanted.dedup();
        }
        if (cfg_changed || restyle_forced) && wanted != self.font_names {
            #[cfg(windows)]
            let draw = self.hosts.as_ref().map(|h| h.ctx.clone()).unwrap_or_else(|| ctx.clone());
            #[cfg(not(windows))]
            let draw = ctx.clone();
            setup_style(&draw, &wanted);
            fv::set_loaded_fonts(&wanted);
            self.font_names = wanted;
            self.redraw_all = true;
        }
    }

    /// Icons that arrived, and the once-a-minute sweep of unused ones.
    pub(super) fn poll_icons_and_sweep(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        let icons_arrived = match self.hosts.as_ref() {
            Some(h) => self.icons.poll(&h.ctx),
            None => self.icons.poll(ctx),
        };
        #[cfg(not(windows))]
        let icons_arrived = self.icons.poll(ctx);
        // Once a minute: drop icons unused for 5 minutes that no box on screen can show: items only
        // in boxes on other pages / hidden, or gone from the desktop. (A box on screen that wasn't
        // redrawn still shows its icons: those stay.)
        if self.icon_sweep_at.elapsed() >= Duration::from_secs(60) {
            self.icon_sweep_at = Instant::now();
            let (page, hidden) = (self.layout.current_page, self.boxes_hidden);
            let away = &self.away;
            let shown = |f: &&Fence| !hidden && f.page == page && !away.contains(&f.id);
            let in_hidden: HashSet<String> = self.layout.fences.iter().filter(|f| !shown(f)).flat_map(|f| f.tabs.iter().flat_map(|t| t.items.iter().map(|p| p.to_lowercase()))).collect();
            let in_shown: HashSet<String> = self.layout.fences.iter().filter(shown).flat_map(|f| f.tabs.iter().flat_map(|t| t.items.iter().map(|p| p.to_lowercase()))).collect();
            let items = &self.items;
            self.icons.drop_unused(Duration::from_secs(300), |p| {
                let k = p.to_lowercase();
                !items.contains_key(&k) || (in_hidden.contains(&k) && !in_shown.contains(&k))
            });
        }
        if icons_arrived {
            self.redraw_all = true;
        }
    }

    /// Commands from the tray icon menu.
    pub(super) fn handle_tray_commands(&mut self) {
        // The language may have changed (Settings, or a restored layout).
        #[cfg(windows)]
        if let Some(t) = self.tray.as_mut() {
            t.follow_language();
        }
        let cmds: Vec<TrayCmd> = self.tray_cmds.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
        for c in cmds {
            match c {
                TrayCmd::Open => {
                    self.focus_settings = self.manager_open;
                    self.manager_open = true;
                }
                TrayCmd::NewBox => self.actions.push(Act::NewFence { auto: false }),
                TrayCmd::Search => self.ui.open_search = true,
                TrayCmd::HideShow => self.ui.toggle_hidden = true,
                TrayCmd::Reveal => self.ui.toggle_reveal = true,
                TrayCmd::NextPage => self.ui.page_step += 1,
                TrayCmd::PrevPage => self.ui.page_step -= 1,
                TrayCmd::DrawBox => self.ui.start_draw = true,
                TrayCmd::UndoDelete => {
                    if let Some((f, _)) = self.deleted.last() {
                        self.actions.push(Act::RestoreDeleted(f.id));
                    }
                }
                TrayCmd::Quit => self.actions.push(Act::Quit),
            }
        }
    }

    /// Displays changed, Explorer restarted: re-lay and re-stack the boxes.
    pub(super) fn handle_display_changes(&mut self, ctx: &egui::Context) {
        if self.persist {
            // Displays changed: Windows told us at once (WM_DISPLAYCHANGE), or the watcher noticed.
            #[cfg(windows)]
            if desktop::take_restack_request() {
                let now = Instant::now();
                // A program was started from a box: no blind re-stack (it moved every box and shadow one after
                // another, twice, and the boxes flickered where they overlap). The window stack is looked at
                // instead, soon and once more when a slow program has shown its window; the boxes move only
                // if one is in front of a program (see the stack check below).
                desktop::ask_stack_check();
                self.stack_recheck = Some(self.stack_recheck.map_or(now + Duration::from_millis(2500), |t| t.min(now + Duration::from_millis(2500))));
            }
            #[cfg(windows)]
            if crate::runloop::take_explorer_restarted() {
                // Explorer restarted: a new desktop window. Put the boxes back just above it as it
                // settles (icon hiding is re-applied by the regular check).
                storage::log_line("Explorer restarted");
                let now = Instant::now();
                self.restack_at = vec![now + Duration::from_millis(800), now + Duration::from_secs(3), now + Duration::from_secs(8)];
            }
            #[cfg(windows)]
            let told = crate::runloop::take_display_changed();
            #[cfg(not(windows))]
            let told = false;
            let noticed = self.monitors_changed.swap(false, std::sync::atomic::Ordering::SeqCst);
            if told || noticed {
                let now_monitors = if told { desktop::monitors() } else { self.monitors_shared.lock().map(|m| m.clone()).unwrap_or_default() };
                if !now_monitors.is_empty() {
                    if let Ok(mut m) = self.monitors_shared.lock() {
                        *m = now_monitors.clone();
                    }
                    self.monitors = now_monitors;
                }
                let list: Vec<String> = self
                    .monitors
                    .iter()
                    .enumerate()
                    .map(|(i, m)| format!("#{i} {}{} {:.0}x{:.0} at {:.0},{:.0}", m.name.trim_start_matches("\\\\.\\"), if m.primary { " (main)" } else { "" }, m.rect.width(), m.rect.height(), m.rect.min.x, m.rect.min.y))
                    .collect();
                storage::log_line(&format!("monitors: display change ({}), now {}: {}", if told { "told by Windows" } else { "noticed" }, self.monitors.len(), list.join("; ")));
                self.switch_setup_or_relayout();
                // When a monitor goes away Windows rearranges windows, and boxes can end up above
                // some apps: put them back just above the desktop now and again as things settle.
                let now = Instant::now();
                self.restack_at = vec![now, now + Duration::from_millis(1500), now + Duration::from_secs(4)];
            }
            // Shadows go below the lowest box once boxes were moved in the stack.
            #[cfg(windows)]
            crate::shadow::settle();
            // A window appeared, came forward or was restored (window notices, see `desktop::watch_show_desktop`),
            // or a program was just started from a box: a read-only look at the window stack. Only when a
            // box lies in front of a program (Windows puts a window that may not take the focus right above
            // the desktop, under every box) are the boxes put back behind it. Nothing runs when no window
            // changes.
            #[cfg(windows)]
            {
                let now = Instant::now();
                let asked = desktop::take_stack_check();
                let recheck = self.stack_recheck.is_some_and(|t| t <= now);
                if asked || recheck {
                    self.stack_recheck = None;
                    let over = desktop::boxes_over_app_window();
                    desktop::probe(|| format!("stack check: a box is in front of a program: {}", if over { "yes" } else { "no" }));
                    if over {
                        storage::log_line("a program was under the boxes: re-stacking them");
                        let all: Vec<isize> = self.ui.hwnds.values().copied().collect();
                        for h in desktop::bottom_first(&all) {
                            desktop::send_to_bottom(h);
                        }
                        // The window may still be settling: look once more shortly after.
                        self.stack_recheck = Some(now + Duration::from_millis(1200));
                    }
                }
                if let Some(t) = self.stack_recheck {
                    ctx.request_repaint_after(t.saturating_duration_since(now));
                }
            }
            if !self.restack_at.is_empty() {
                let now = Instant::now();
                if self.restack_at.iter().any(|t| *t <= now) {
                    self.restack_at.retain(|t| *t > now);
                    storage::log_line(&format!("re-stacking {} boxes", self.ui.hwnds.len()));
                    desktop::probe(|| format!("blind re-stack of {} boxes", self.ui.hwnds.len()));
                    let all: Vec<isize> = self.ui.hwnds.values().copied().collect();
                    for h in desktop::bottom_first(&all) {
                        desktop::send_to_bottom(h);
                    }
                }
                if let Some(next) = self.restack_at.iter().min() {
                    ctx.request_repaint_after(next.saturating_duration_since(now));
                }
            }
            self.bind_unassigned();
            let rebind: Vec<u64> = self.ui.rebind.drain().collect();
            if !rebind.is_empty() {
                for f in self.layout.fences.iter_mut().filter(|f| rebind.contains(&f.id) && !self.away.contains(&f.id) && !self.visiting.contains(&f.id)) {
                    bind_to_monitor(f, &self.monitors);
                }
                self.mark_dirty();
            }
        }
    }

    /// Answers from Windows' right-click menu helper.
    pub(super) fn handle_shell_menu_results(&mut self) {
        // The menu helper did not answer: DesktopShepherd's own menu for that icon instead.
        #[cfg(windows)]
        if crate::shellmenu::take_failed() {
            if let Some((from, path)) = self.menu_fallback.take() {
                let at = desktop::cursor_points(desktop::system_scale()).unwrap_or_default();
                self.ui.menu = Some(OpenMenu::new(MenuTarget::Item(from, path), at, OpenMenu::START_SIZE));
                self.redraw_all = true;
            }
        }
        // A DesktopShepherd entry chosen in Windows' menu (helper process). Windows' own commands may
        // also have renamed, deleted or added files: read the desktop again either way.
        #[cfg(windows)]
        for (id, clicked) in crate::shellmenu::take_done() {
            self.menu_fallback = None; // the menu helper answered
            if let Some((p, paths, targets)) = self.menu_ctx.clone().filter(|c| c.0 == clicked) {
                match id {
                    1 => {
                        for q in &paths {
                            self.actions.push(Act::MoveItem { path: q.clone(), to: 0, tab: 0 });
                        }
                    }
                    3 => desktop::show_in_folder(&p),
                    99 => {
                        for q in &paths {
                            self.actions.push(Act::MoveToNewFence { path: q.clone() });
                        }
                    }
                    n if n >= 100 => {
                        if let Some(&to) = targets.get((n - 100) as usize) {
                            let tab = self.layout.fences.iter().find(|f| f.id == to).map(|f| f.sel_tab).unwrap_or(0);
                            for q in &paths {
                                self.actions.push(Act::MoveItem { path: q.clone(), to, tab });
                            }
                        }
                    }
                    _ => {}
                }
            }
            let _ = self.scan_wake.send(());
        }
    }

    /// Folder picked, files pasted, timers due.
    pub(super) fn drain_background_inboxes(&mut self) {
        // A folder was picked: make its folder box.
        let picked = self.picked_folder.lock().ok().and_then(|mut p| p.take());
        if let Some(dir) = picked.as_ref().and_then(|d| d.strip_prefix("smart:")) {
            // A smart box: searches through the folder and the ones inside it.
            let dir = dir.to_string();
            let id = self.layout.new_id();
            let rect = self.new_fence_rect([520.0, 300.0]);
            let name = std::path::Path::new(&dir).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dir.clone());
            let page = self.layout.current_page;
            // A drive's top folder is searched less deep (it holds a lot).
            let depth = if std::path::Path::new(&dir).parent().is_none() { 2 } else { 3 };
            let rules = vec![
                crate::model::CategoryRule { name: t("Changed this week").into(), days: 7, kind: 1, ..Default::default() },
                crate::model::CategoryRule { name: t("Big files").into(), min_mb: 100, kind: 1, ..Default::default() },
            ];
            let mut f = self.layout.with_default_look(Fence { id, rect, name, sort: SortKind::Modified, smart: Some(crate::model::SmartSpec { root: dir, depth }), categories: Some(rules), page, ..Fence::default() });
            // The searches have long names: title and tabs along the top, whatever the default look says.
            f.title_pos = crate::model::TitlePos::Top;
            f.tab_pos = crate::model::TabPos::Top;
            self.layout.fences.push(f);
            self.mark_dirty();
            self.refresh_watched_paths();
        } else if let Some(dir) = picked {
            let id = self.layout.new_id();
            let rect = self.new_fence_rect([520.0, 300.0]);
            let name = std::path::Path::new(&dir).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dir.clone());
            let page = self.layout.current_page;
            let f = self.layout.with_default_look(Fence { id, rect, name, sort: SortKind::Modified, folder: Some(dir), page, ..Fence::default() });
            self.layout.fences.push(f);
            self.mark_dirty();
            self.refresh_watched_paths();
        }
        // Files pasted with Ctrl+V: put them in the box they were pasted into.
        let pasted: Vec<(String, u64, usize)> = self.pasted.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default();
        for (path, to, tab) in pasted {
            self.actions.push(Act::MoveItem { path, to, tab });
        }
        // The Calendar widget marks the days of what the agenda widgets have loaded.
        let links = self.layout.fences.iter().filter_map(|f| f.widget.as_ref()).filter(|w| w.kind == "agenda").flat_map(|w| crate::widgets::linked_calendars(&w.data)).collect();
        let new_links = crate::agenda::set_linked(links);
        if crate::agenda::take_changed() || new_links {
            self.redraw_all = true;
            #[cfg(windows)]
            crate::runloop::wake_after(Duration::ZERO);
        }
        // Timers chime on time even when their box isn't drawn.
        let mut timers = self.layout.fences.iter_mut().filter_map(|f| f.widget.as_mut()).filter(|w| w.kind == "timer").map(|w| &mut w.data);
        if crate::timer::ring_due(&mut timers) {
            self.mark_dirty();
            self.redraw_all = true;
            // Boxes and toasts were drawn already in this pass: one more, for the note.
            #[cfg(windows)]
            crate::runloop::wake_after(Duration::ZERO);
        }
    }

    /// Saving, once changes settle.
    pub(super) fn save_if_settled(&mut self, ctx: &egui::Context) {
        if let Some(t) = self.dirty_at {
            // (`t` lies ahead after a failed save, so the retry waits.)
            let left = (t + SAVE_DELAY).saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.save_now();
            } else {
                ctx.request_repaint_after(left + Duration::from_millis(20));
            }
        }
    }
}

/// What a OneDrive sync check does.
#[derive(Debug, PartialEq)]
enum SyncStep {
    /// Load the shared layout (saved on another PC at this time).
    Load(std::time::SystemTime),
    /// Put this PC's layout in the shared file.
    Write,
    Nothing,
}

/// A layout loaded from OneDrive is fitted to this PC's monitors and keeps this PC's own settings,
/// so it differs from the shared file without anybody having changed anything. Writing it back would
/// make the other PC load it, fit it to its monitors and write it back in turn, for ever. So it is
/// shared again only once something really changes here.
#[derive(Default)]
pub(super) struct SyncEcho {
    /// Loaded, and not saved here yet.
    fresh: bool,
    /// The fingerprint of the layout as first saved here after loading.
    base: Option<u64>,
}

impl SyncEcho {
    /// A layout was loaded from OneDrive.
    pub(super) fn loaded(&mut self) {
        *self = SyncEcho { fresh: true, base: None };
    }

    /// Whether `share` has to be asked.
    pub(super) fn active(&self) -> bool {
        self.fresh || self.base.is_some()
    }

    /// At a save: whether the layout (its fingerprint) goes to OneDrive.
    pub(super) fn share(&mut self, now: u64) -> bool {
        if std::mem::take(&mut self.fresh) {
            self.base = Some(now);
        }
        if self.base == Some(now) {
            return false;
        }
        self.base = None;
        true
    }
}

/// The OneDrive sync rule. `shared`: the shared file's time (None = no file yet); `seen`: the shared
/// time this run last wrote or loaded (None = first check since start, or sync just turned on);
/// `local`: when this PC's own layout file was last saved.
fn sync_step(shared: Option<std::time::SystemTime>, seen: Option<std::time::SystemTime>, local: Option<std::time::SystemTime>) -> SyncStep {
    match (shared, seen) {
        // Another PC saved since we last looked.
        (Some(t), Some(s)) if t > s => SyncStep::Load(t),
        (Some(_), Some(_)) => SyncStep::Nothing,
        // First look this run: the newer copy wins. A layout another PC saved while this one was off
        // is loaded, not overwritten with this PC's older one.
        (Some(t), None) if local.is_none_or(|l| t > l) => SyncStep::Load(t),
        // No shared file yet, or this PC's layout is the newer one: it goes to OneDrive.
        _ => SyncStep::Write,
    }
}

/// Whether an item's picture is out of date: its date or size changed. Some(true): only its content
/// preview (a folder's date changes with its contents, its icon doesn't).
fn picture_changed(old: &crate::model::DeskItem, new: &crate::model::DeskItem) -> Option<bool> {
    (old.modified != new.modified || old.size != new.size).then_some(new.is_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn a_loaded_layout_is_not_sent_back_until_something_changes() {
        let mut e = SyncEcho::default();
        assert!(!e.active());
        assert!(e.share(1));
        e.loaded();
        assert!(e.active());
        assert!(!e.share(2)); // first save after loading: only fitted to this PC
        assert!(!e.share(2)); // saved again, nothing changed
        assert!(e.share(3)); // a box was moved here
        assert!(!e.active());
        assert!(e.share(2));
    }

    #[test]
    fn sync_newer_copy_wins() {
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let later = t0 + Duration::from_secs(60);
        // At start: another PC saved after this PC's last save -> load it (was: overwritten).
        assert_eq!(sync_step(Some(later), None, Some(t0)), SyncStep::Load(later));
        // At start: this PC's layout is newer -> it goes to OneDrive.
        assert_eq!(sync_step(Some(t0), None, Some(later)), SyncStep::Write);
        // Same time -> nothing is loaded, this PC's copy is written (no change if equal).
        assert_eq!(sync_step(Some(t0), None, Some(t0)), SyncStep::Write);
        // No shared file yet -> write.
        assert_eq!(sync_step(None, None, Some(t0)), SyncStep::Write);
        assert_eq!(sync_step(None, Some(t0), Some(t0)), SyncStep::Write);
        // While running: a newer shared file is loaded, an unchanged one left alone.
        assert_eq!(sync_step(Some(later), Some(t0), Some(t0)), SyncStep::Load(later));
        assert_eq!(sync_step(Some(t0), Some(t0), Some(later)), SyncStep::Nothing);
    }
}

#[cfg(test)]
mod picture_tests {
    use super::*;

    #[test]
    fn only_a_new_date_or_size_refreshes_a_picture() {
        let item = |size, modified, is_dir| crate::model::DeskItem { path: "C:\\D\\a".into(), name: "a".into(), ext: String::new(), is_dir, category: crate::model::Category::Other, on_desktop: true, size, modified, hidden: false };
        assert_eq!(picture_changed(&item(1, 5, false), &item(1, 5, false)), None);
        assert_eq!(picture_changed(&item(1, 5, false), &item(2, 5, false)), Some(false));
        assert_eq!(picture_changed(&item(1, 5, false), &item(1, 6, false)), Some(false));
        assert_eq!(picture_changed(&item(0, 5, true), &item(0, 6, true)), Some(true));
    }
}
