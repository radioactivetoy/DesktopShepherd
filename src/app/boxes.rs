//! The "every pass" drawing of all boxes (`DeskApp::show_fences`): which boxes are drawn, their look,
//! adaptive text, fading, and the panels and toasts that follow. The small decision rules are plain
//! functions below (tested); inside the per-box loop no helper takes `self`: fields are passed in.

use super::*;

impl DeskApp {
    pub(super) fn show_fences(&mut self, ctx: &egui::Context) {
        // What the boxes hold: a cheap fingerprint tells whether the lists below are still right.
        let (layout_fp, has_age_rule) = layout_fingerprint(&self.layout);
        let (claimed, targets) = match &self.claimed_cache {
            Some((fp, c, t)) if *fp == layout_fp => (c.clone(), t.clone()),
            _ => {
                let claimed: HashSet<String> = self
                    .layout
                    .fences
                    .iter()
                    .filter(|f| !f.auto_sort && f.widget.is_none())
                    .flat_map(|f| f.tabs.iter().flat_map(|t| t.items.iter().map(|p| p.to_lowercase())))
                    .collect();
                let targets: Vec<(u64, String, Vec<String>)> = self
                    .layout
                    .fences
                    .iter()
                    .filter(|f| !f.auto_sort && f.widget.is_none())
                    .map(|f| (f.id, f.name.clone(), f.tabs.iter().map(|t| t.name.clone()).collect()))
                    .collect();
                let (c, t) = (Arc::new(claimed), Arc::new(targets));
                self.claimed_cache = Some((layout_fp, c.clone(), t.clone()));
                (c, t)
            }
        };
        let expand_on_hover = self.layout.settings.expand_on_hover;
        let mut dirty = false;
        let mut wake_scan = false;
        let desk_rev = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (self.items_rev, layout_fp).hash(&mut h);
            for r in &self.layout.settings.categories {
                (&r.name, &r.exts, &r.pattern, r.days).hash(&mut h);
            }
            if has_age_rule {
                // Rules about how recently a file changed: look again once a minute.
                (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 60).unwrap_or(0)).hash(&mut h);
            }
            h.finish()
        };
        let desk = DeskState { items: &self.items, claimed: &claimed, spacing: self.spacing, rules: &self.layout.settings.categories, open_counts: &self.layout.open_counts, rev: desk_rev };
        // DirectX boxes: Windows draws the glass, egui draws the contents with the GPU.
        #[cfg(windows)]
        if self.hosts.as_ref().map(|h| h.lost).unwrap_or(false) {
            // Graphics reset (sleep/resume, driver update): rebuild and carry on.
            let ok = self.hosts.as_mut().map(|h| h.recover(ctx)).unwrap_or(false);
            if ok {
                if let Some(h) = self.hosts.as_ref() {
                    setup_style(&h.ctx, &self.font_names);
                }
                self.icons.clear();
                self.ui.hwnds.clear();
                self.ui.rounded.clear();
            } else {
                ctx.request_repaint_after(Duration::from_secs(2));
            }
        }
        // Every box draws when shared data changed, and during an icon drag (the box under the
        // mouse shows where the icons will land).
        let force_all = std::mem::take(&mut self.redraw_all) || self.ui.item_drag.is_some();
        self.panel_force = force_all;
        let fingerprint = shared_ui_fingerprint(&self.ui);
        #[cfg(windows)]
        if let Some(hosts) = self.hosts.as_mut().filter(|h| !h.lost) {
            self.ui.glass = hosts.has_glass();
            self.ui.snap_on = self.layout.settings.snap;
            self.ui.snap_gap = self.layout.settings.snap_gap;
            self.ui.snap_grid = if self.layout.settings.snap_grid { self.layout.settings.grid_size.clamp(4.0, 200.0) } else { 0.0 };
            let ids: Vec<u64> = self.layout.fences.iter().map(|f| f.id).collect();
            hosts.retain(&ids);
            self.ui.box_pics.retain(|id, _| ids.contains(id));
            let ink_gen_now = crate::backdrop::generation();
            // The night look (Settings > Appearance): on between the two times. Nothing polls: when a box
            // uses it, the next switch is asked for (one wake-up), and the boxes redraw then because their
            // tint changes; after sleep or a clock change the next normal pass catches up.
            let night_on = {
                use chrono::Timelike;
                let s = &self.layout.settings;
                let secs = chrono::Local::now().num_seconds_from_midnight();
                if self.layout.fences.iter().any(|f| f.night_dim > 0) {
                    let wait = crate::model::night_next_switch(s.night_from, s.night_to, secs) as u64;
                    crate::runloop::wake_after(Duration::from_secs(wait) + Duration::from_millis(300));
                }
                crate::model::night_active(s.night_from, s.night_to, secs)
            };
            for fence in self.layout.fences.iter_mut() {
                if self.boxes_hidden || fence.page != self.layout.current_page || self.away.contains(&fence.id) {
                    crate::boxpic::release(&mut self.ui.box_pics, fence.id); // its picture's memory goes too
                    continue; // on another page, its monitor not connected, or all hidden: nothing to draw
                }
                // Under a full-screen / maximized window, or screen off / locked: not drawn, no timers.
                let box_h = if fence.expanded { fence.rect[3] } else { ROLLED_HEIGHT };
                let hidden_from_view = self.asleep
                    || self.occ_rect.is_some_and(|m| {
                        let sc = desktop::system_scale();
                        let (cx, cy) = ((fence.rect[0] + fence.rect[2] / 2.0) * sc, (fence.rect[1] + box_h / 2.0) * sc);
                        cx >= m[0] as f32 && cx < m[2] as f32 && cy >= m[1] as f32 && cy < m[3] as f32
                    });
                if hidden_from_view {
                    crate::boxpic::release(&mut self.ui.box_pics, fence.id);
                    if self.occluded.insert(fence.id) {
                        hosts.set_occluded(fence.id);
                    }
                    continue;
                }
                let was_occluded = self.occluded.remove(&fence.id);
                // The night look: this box's darkening now (0 by day or when the box doesn't use it).
                let night_dim = if night_on { fence.night_dim.min(100) } else { 0 };
                crate::ink::set_night(night_dim);
                let look = crate::host::Look {
                    tint: {
                        // Tinted from the wallpaper's main colour, when chosen (and known).
                        let c = match (fence.wallpaper_tint, fence.wall_rgb) {
                            // White text on the box: a deeper shade of the wallpaper's colour keeps it
                            // readable (a light colour under white text washes it out).
                            (true, Some([r, g, b])) if !(self.layout.settings.auto_ink && self.ink.dark.get(&fence.id).copied().unwrap_or(false)) => {
                                [(r as f32 * 0.5) as u8, (g as f32 * 0.5) as u8, (b as f32 * 0.5) as u8]
                            }
                            (true, Some(rgb)) => rgb,
                            _ => fence.color,
                        };
                        let c = crate::ink::night_rgb(c);
                        [c[0], c[1], c[2], crate::ink::night_alpha(fence.alpha)]
                    },
                    radii: fence.corner_radii(),
                    blur: fence.blur as f32 / 40.0,
                    no_activate: fence.widget.is_none(),
                };
                let h = if fence.expanded { fence.rect[3] } else { ROLLED_HEIGHT };
                let rect = [fence.rect[0], fence.rect[1], fence.rect[2], h];
                let id = fence.id;
                let ui_state = &mut self.ui;
                let icons = &mut self.icons;
                let actions = &mut self.actions;
                let t0 = Instant::now();
                // Adaptive text: dark ink when the wallpaper behind this box is bright (with
                // hysteresis; looked at again only when the wallpaper, the box or the setting changed).
                let mut ink_force = false;
                let mut dark = false;
                // The picture behind the icons (if any): read, or made when the file, the box size
                // bucket or the blur changed; its brightness then decides the ink instead of the wallpaper.
                let sc = desktop::system_scale();
                let (pic_changed, pic_pending) = crate::boxpic::sync(&hosts.ctx, &mut ui_state.box_pics, fence, [(rect[2] * sc).round().max(1.0) as u32, (rect[3] * sc).round().max(1.0) as u32]);
                if pic_pending {
                    // Look again soon (a photo is being read); nothing is asked once it is there.
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
                let pic_bright = ui_state.box_pics.get(&id).filter(|e| e.tex.is_some()).map(|e| fv_layout::picture_brightness(e.bright, fence.bg_dim));
                let pic_sig = pic_bright.map(|b| (b * 1000.0).round() as i32);
                if self.layout.settings.auto_ink && (hosts.has_glass() || pic_bright.is_some()) {
                    let px = [(rect[0] * sc).round() as i32, (rect[1] * sc).round() as i32, ((rect[0] + rect[2]) * sc).round() as i32, ((rect[1] + rect[3]) * sc).round() as i32];
                    let was = self.ink.dark.get(&id).copied();
                    if was.is_none() || self.ink.gen.get(&id) != Some(&ink_gen_now) || self.ink.rects.get(&id) != Some(&px) || self.ink.pic.get(&id) != Some(&pic_sig) || self.ink.night.get(&id) != Some(&night_dim) {
                        let prev = was.unwrap_or(false);
                        self.ink.pic.insert(id, pic_sig);
                        self.ink.night.insert(id, night_dim);
                        // At night the darker, stronger tint sits between the wallpaper and the text:
                        // the brightness the text sits on is the wallpaper's seen through that tint.
                        let under_tint = |b: f32| {
                            if night_dim == 0 {
                                return b;
                            }
                            let a = look.tint[3] as f32 / 255.0;
                            let lum = (0.2126 * look.tint[0] as f32 + 0.7152 * look.tint[1] as f32 + 0.0722 * look.tint[2] as f32) / 255.0;
                            b * (1.0 - a) + lum * a
                        };
                        let now = match pic_bright.or_else(|| crate::backdrop::brightness(px)).map(under_tint) {
                            Some(b) => {
                                if prev {
                                    b > 0.50
                                } else {
                                    b > 0.60
                                }
                            }
                            None => false,
                        };
                        if debug_flag(1) {
                            storage::log_line(&format!("ink: box {id} {px:?} brightness {:?} dark {now}", crate::backdrop::brightness(px)));
                        }
                        self.ink.rects.insert(id, px);
                        self.ink.dark.insert(id, now);
                        self.ink.gen.insert(id, ink_gen_now);
                        ink_force = was.is_some() && was != Some(now);
                    }
                    dark = self.ink.dark.get(&id).copied().unwrap_or(false);
                }
                crate::ink::set(dark);
                // Widgets in a box coloured from the wallpaper use the same intense shade as its highlight.
                crate::ink::set_accent(match (fence.wallpaper_border || fence.wallpaper_tint, fence.wall_rgb) {
                    (true, Some(rgb)) => Some(fv::vivid(rgb)),
                    _ => None,
                });
                let drew = hosts.frame(id, rect, &look, force_all || ink_force || was_occluded || pic_changed, |ctx| {
                    let r = fence_window(ctx, fence, &desk, icons, ui_state, actions, expand_on_hover);
                    dirty |= r.0;
                    wake_scan |= r.1;
                });
                // Part of the desktop (clicks don't bring it forward) and square Windows corners (the box
                // draws its own): set up once, by the handle the host created.
                // Fading while the mouse is away (Settings > Desktop): the compositor animates it.
                {
                    let s = &self.layout.settings;
                    let menu_here = matches!(self.ui.menu.as_ref().map(|m| &m.target), Some(MenuTarget::Fence(i)) if *i == id);
                    let target = if !s.fade_idle || menu_here {
                        1.0
                    } else {
                        let delay = Duration::from_secs(s.fade_delay.clamp(1, 60) as u64);
                        match self.ui.hover_at.get(&id) {
                            Some(t) if t.elapsed() < delay => {
                                // Come back when it is time to fade.
                                crate::runloop::wake_after(delay - t.elapsed() + Duration::from_millis(30));
                                1.0
                            }
                            _ => s.fade_opacity.clamp(5, 100) as f32 / 100.0,
                        }
                    };
                    hosts.set_box_opacity(id, target);
                }
                if let Some(hw) = hosts.hwnd(id) {
                    if !self.ui.hwnds.contains_key(&id) {
                        if let Some(hw) = desktop::prepare_box(hw, fence.widget.is_none()) {
                            self.ui.hwnds.insert(id, hw);
                        }
                    }
                    if self.ui.rounded.get(&id) != Some(&0) && desktop::round_window(hw, 0.0) {
                        self.ui.rounded.insert(id, 0);
                    }
                    // Optional drop shadow: its own window below the box (only exists while on).
                    crate::shadow::sync(hw, fence.shadow, fence.corner_radii(), fence.shadow_size, fence.shadow_strength);
                    if fence.shadow {
                        crate::shadow::set_lift(hw, fence.hover_lift, self.ui.hot_boxes.contains(&id));
                    }
                }
                if drew {
                    DRAW_STATS.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    DRAW_US.fetch_add(t0.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
                }
            }
            crate::ink::set(false);
            crate::ink::set_accent(None);
            crate::ink::set_night(0);
            // Wake up again when the earliest box timer is due (see HostSystem::next_due).
            if let Some(t) = hosts.next_due() {
                ctx.request_repaint_after(t.saturating_duration_since(Instant::now()).max(crate::host::MIN_PASS_GAP));
            }
        }
        if shared_ui_fingerprint(&self.ui) != fingerprint {
            self.redraw_all = true;
        }
        // DESKTOPSHEPHERD_DEBUG_DRAWS: log how many box frames each pass draws (measuring only).
        let passes = DRAW_STATS.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if passes % 300 == 0 && debug_flag(2) {
            let draws = DRAW_STATS.1.swap(0, std::sync::atomic::Ordering::Relaxed);
            let us = DRAW_US.swap(0, std::sync::atomic::Ordering::Relaxed);
            let upd = UPDATE_US.swap(0, std::sync::atomic::Ordering::Relaxed);
            storage::log_line(&format!("last 300 passes: {draws} box frames drawn in {} ms; update() total {} ms (force_all now: {force_all})", us / 1000, upd / 1000));
        }
        if self.ui.menu.is_some() {
            self.show_menu(ctx, &targets);
        } else {
            #[cfg(windows)]
            if let Some(h) = self.hosts.as_mut() {
                h.close_panel(MENU_PANEL);
            }
        }
        // Quick search (shortcut, tray, box menu).
        #[cfg(windows)]
        {
            if std::mem::take(&mut self.ui.open_search) && self.persist && self.search.is_none() {
                self.search = Some(SearchState::default());
            }
            if self.search.is_some() {
                self.show_search(ctx);
            } else if let Some(h) = self.hosts.as_mut() {
                h.close_panel(SEARCH_PANEL);
            }
            if self.rename.is_some() {
                self.show_rename(ctx);
            } else if let Some(h) = self.hosts.as_mut() {
                h.close_panel(RENAME_PANEL);
            }
            if self.fs_paused || self.asleep {
                // Toasts wait for the end of the full-screen app (a note or the undo window just expires).
                if let Some(h) = self.hosts.as_mut() {
                    for p in [UPDATES_ASK_PANEL, NOTE_PANEL, UPDATE_PANEL, UNDO_PANEL] {
                        h.close_panel(p);
                    }
                }
            } else {
            // "Version x is available · Update · Later", once per version.
            let offer = crate::update::status().0.filter(|r| r.version != self.layout.settings.skipped_version && self.layout.settings.check_updates && self.layout.settings.updates_asked);
            // The one-time question (nothing is checked until the person answered).
            if self.persist && !crate::store::is_packaged() && !self.layout.settings.updates_asked && self.started_at.elapsed() >= Duration::from_secs(10) {
                self.show_updates_ask_toast();
            } else if self.persist && !crate::store::is_packaged() && !self.layout.settings.updates_asked {
                crate::runloop::wake_after(Duration::from_secs(11) - self.started_at.elapsed().min(Duration::from_secs(10)));
            } else if let Some(h) = self.hosts.as_mut() {
                h.close_panel(UPDATES_ASK_PANEL);
            }
            // A short message (a refused rename…) for 6 seconds.
            if self.note.as_ref().map(|(_, t)| t.elapsed() < Duration::from_secs(6)).unwrap_or(false) {
                self.show_note_toast(ctx);
            } else {
                self.note = None;
                if let Some(h) = self.hosts.as_mut() {
                    h.close_panel(NOTE_PANEL);
                }
            }
            if let Some(rel) = offer {
                self.show_update_toast(rel);
            } else if let Some(h) = self.hosts.as_mut() {
                h.close_panel(UPDATE_PANEL);
            }
            // "Box deleted · Undo" for 8 seconds after a delete.
            if self.deleted.last().map(|(_, t)| t.elapsed() < Duration::from_secs(8)).unwrap_or(false) {
                self.show_undo_toast(ctx);
            } else if let Some(h) = self.hosts.as_mut() {
                h.close_panel(UNDO_PANEL);
            }
            }
        }
        // Commands for box windows from the menus (focus for renaming, roll up/down).
        for (id, cmd) in std::mem::take(&mut self.ui.box_cmds) {
            #[cfg(windows)]
            if let Some(h) = self.hosts.as_ref() {
                h.apply(id, &cmd);
                h.ctx.request_repaint();
            }
            #[cfg(not(windows))]
            let _ = (id, cmd);
        }
        if dirty {
            self.mark_dirty();
        }
        if std::mem::take(&mut self.ui.save_soon) && self.dirty_at.is_none() {
            self.dirty_at = Some(Instant::now());
        }
        if wake_scan {
            self.refresh_watched_paths();
        }
    }
}
