//! The "every pass" drawing of all boxes (`DeskApp::show_fences`): which boxes are drawn, their look,
//! adaptive text, fading, and the panels and toasts that follow. The small decision rules are plain
//! functions below (tested); inside the per-box loop no helper takes `self`: fields are passed in.

use super::*;

impl DeskApp {
    pub(super) fn show_fences(&mut self, ctx: &egui::Context) {
        // What the boxes hold: a cheap fingerprint tells whether the lists below are still right.
        let (layout_fp, has_age_rule) = layout_fingerprint(&self.layout);
        let (claimed, targets) = self.claimed_and_targets(layout_fp);
        let hover = super::roll::HoverOpen::from_settings(self.layout.settings.expand_on_hover, self.layout.settings.hover_opens);
        let mut dirty = false;
        let mut wake_scan = false;
        let desk_rev = desk_revision(
            self.items_rev,
            layout_fp,
            &self.layout.settings.categories,
            // Rules about how recently a file changed: look again once a minute.
            has_age_rule.then(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 60).unwrap_or(0)),
            // Rules about where a shortcut points: look again when the background reader learned more.
            links_revision(&self.layout),
        );
        // Boxes that hide themselves while empty: looked at only when what the boxes show changed.
        if desk_rev != self.empty_rev {
            self.empty_rev = desk_rev;
            let wanted = self.layout.fences.iter().any(|f| f.hide_when_empty);
            if wanted || !self.empty_hidden.is_empty() {
                let empties: HashSet<u64> = {
                    let d = DeskState { items: &self.items, claimed: &claimed, spacing: self.spacing, rules: &self.layout.settings.categories, open_counts: &self.layout.open_counts, rev: desk_rev };
                    self.layout.fences.iter().filter(|f| f.hide_when_empty && f.widget.is_none()).filter(|f| crate::fence_view::visible_tabs(f, &d).iter().all(|(_, v)| v.is_empty())).map(|f| f.id).collect()
                };
                if empties != self.empty_hidden {
                    self.empty_hidden = empties;
                    self.update_away();
                }
            }
        }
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
                self.ui.rolls.clear();
                self.ui.rounded.clear();
                // Textures of the old device: pictures behind the icons, the blurred wallpaper, the
                // look cards and website icons.
                ui_kit::look_cards_reset();
                crate::widgets::textures_lost();
                self.ui.box_pics.clear();
                self.ui.wall_blur = Default::default();
                self.redraw_all = true;
            } else {
                ctx.request_repaint_after(Duration::from_secs(2));
            }
        }
        // Every box draws when shared data changed, and during an icon drag (the box under the
        // mouse shows where the icons will land).
        let force_all = std::mem::take(&mut self.redraw_all) || self.ui.item_drag.is_some() || std::mem::take(&mut self.ui.hint_redraw);
        self.panel_force = force_all;
        let fingerprint = shared_ui_fingerprint(&self.ui);
        #[cfg(windows)]
        if let Some(hosts) = self.hosts.as_mut().filter(|h| !h.lost) {
            self.ui.glass = hosts.has_glass();
            self.ui.animate = self.layout.settings.animate_boxes;
            self.ui.snap_on = self.layout.settings.snap;
            self.ui.snap_gap = self.layout.settings.snap_gap;
            let movable: Vec<(u64, isize)> = {
                let hwnds = &self.ui.hwnds;
                self.layout
                    .fences
                    .iter()
                    .filter(|f| !f.locked && !self.boxes_hidden && f.page == self.layout.current_page && !self.away.contains(&f.id))
                    .filter_map(|f| hwnds.get(&f.id).map(|h| (f.id, *h)))
                    .collect()
            };
            self.ui.movable = movable;
            // A box just pulled out of a group follows the mouse as soon as its window is there.
            if let Some((id, grab, since, moving)) = self.tear {
                let down = crate::ghost::primary_button_down();
                // Over another box's title: it lights up, and letting go there puts the box in its group.
                let over = super::fence_window::box_under_cursor(&self.ui, id);
                if !down || (!moving && since.elapsed() > Duration::from_secs(3)) {
                    self.tear = None;
                    self.ui.moved_by_person.insert(id);
                    self.ui.rebind.insert(id);
                    self.redraw_all = true;
                    self.ui.drop_hint = None;
                    if let (false, Some(keep)) = (down, over) {
                        self.actions.push(Act::GroupWith { keep, join: id });
                    }
                    crate::runloop::wake_after(Duration::ZERO);
                } else {
                    if over != self.ui.drop_hint {
                        self.ui.drop_hint = over;
                        self.ui.hint_redraw = true;
                    }
                    if !moving {
                        if let Some(&h) = self.ui.hwnds.get(&id).filter(|h| desktop::window_visible(**h)) {
                            let snap = snap_targets(&self.ui, id, 1.0);
                            crate::host::move_with_mouse(h, grab, snap, Vec::new());
                            desktop::raise_above_boxes(h);
                            self.tear = Some((id, grab, since, true));
                        }
                    }
                    // Only while the button is held.
                    crate::runloop::wake_after(Duration::from_millis(30));
                }
            } else if self.ui.tear_sent.is_some() && !crate::ghost::primary_button_down() {
                // The strip the name came from can be gone (a group of two ends), so its drag never
                // reports the release: forget it here, or the next pull of that name does nothing.
                self.ui.tear_sent = None;
            }
            // For the "Group with..." list and the strip of names on grouped boxes.
            let name_of = |f: &Fence| if f.name.trim().is_empty() { t("(no name)").to_string() } else { f.name.clone() };
            let box_names: Vec<(u64, String)> = self.layout.fences.iter().map(|f| (f.id, name_of(f))).collect();
            let groups: Vec<(Vec<(u64, String)>, u64)> = self
                .layout
                .groups
                .iter()
                .map(|g| (g.members.iter().filter_map(|m| box_names.iter().find(|(id, _)| id == m).cloned()).collect(), g.active))
                .collect();
            if box_names != self.ui.box_names || groups != self.ui.groups {
                self.ui.box_names = box_names;
                self.ui.groups = groups;
            }
            self.ui.snap_grid = if self.layout.settings.snap_grid { self.layout.settings.grid_size.clamp(4.0, 200.0) } else { 0.0 };
            let ids: Vec<u64> = self.layout.fences.iter().map(|f| f.id).collect();
            hosts.retain(&ids);
            // A deleted box's Picture / Now playing textures go too (they are kept under the box id).
            for id in std::mem::take(&mut self.ui.widget_boxes) {
                if !ids.contains(&id) {
                    crate::widgets::release_textures(&hosts.ctx, id);
                }
            }
            self.ui.widget_boxes = self.layout.fences.iter().filter(|f| f.widget.is_some()).map(|f| f.id).collect();
            self.ui.box_pics.retain(|id, _| ids.contains(id));
            let ink_gen_now = crate::backdrop::generation();
            // Real frosted glass (trial): where it is on and works, it replaces the blur.
            for f in self.layout.fences.iter_mut() {
                if f.frost {
                    f.frost_shown = hosts.can_frost(f.id);
                } else {
                    f.frost_shown = false;
                    hosts.forget_frost(f.id);
                }
            }
            // Acrylic look: the program's blurred wallpaper, only while a shown box uses it.
            let wall_blur_wanted = !self.boxes_hidden && self.layout.fences.iter().any(|f| f.uses_wall_blur() && f.page == self.layout.current_page && !self.away.contains(&f.id));
            let wall_blur_changed = crate::backdrop::sync_wall_blur(&hosts.ctx, &mut self.ui.wall_blur, wall_blur_wanted);
            // The night look (Settings > Appearance): on between the two times. Nothing polls: when a box
            // uses it, the next switch is asked for (one wake-up), and the boxes redraw then because their
            // tint changes; after sleep or a clock change the next normal pass catches up.
            let night_on = {
                use chrono::Timelike;
                let s = &self.layout.settings;
                let secs = chrono::Local::now().num_seconds_from_midnight();
                let uses = s.night_look.is_some() || self.layout.fences.iter().any(|f| f.night_dim > 0 || f.day_look.is_some());
                let (on, wait) = night_state(s.night_from, s.night_to, secs, uses);
                if let Some(wait) = wait {
                    crate::runloop::wake_after(Duration::from_secs(wait) + Duration::from_millis(300));
                }
                on
            };
            let mut covered = 0usize;
            for fence in self.layout.fences.iter_mut() {
                if self.boxes_hidden || fence.page != self.layout.current_page || self.away.contains(&fence.id) {
                    crate::boxpic::release(&mut self.ui.box_pics, fence.id); // its picture's memory goes too
                    if fence.widget.is_some() {
                        crate::widgets::release_textures(&hosts.ctx, fence.id);
                    }
                    settle_roll(&mut self.ui, hosts, fence);
                    continue; // on another page, its monitor not connected, or all hidden: nothing to draw
                }
                // Under a full-screen / maximized window, wholly under other windows, or screen off /
                // locked: not drawn, no timers.
                let under_windows = box_under_windows(fence, &self.other_windows);
                covered += under_windows as usize;
                // (Quick Reveal: the boxes are above the windows, so they are seen and drawn.)
                if self.revealed.is_none() && (under_windows || box_is_hidden_from_view(fence, self.asleep, self.occ_rect)) {
                    crate::boxpic::release(&mut self.ui.box_pics, fence.id);
                    if fence.widget.is_some() {
                        crate::widgets::release_textures(&hosts.ctx, fence.id);
                    }
                    if self.occluded.insert(fence.id) {
                        desktop::probe(|| format!("box {} paused (wholly covered or hidden from view)", fence.id));
                        hosts.set_occluded(fence.id);
                    }
                    settle_roll(&mut self.ui, hosts, fence);
                    continue;
                }
                let was_occluded = self.occluded.remove(&fence.id);
                // The night look: this box's darkening now (0 by day or when the box doesn't use it).
                let night_dim = if night_on { fence.night_dim.min(100) } else { 0 };
                crate::ink::set_night(night_dim);
                let look = box_look(fence, &self.layout.settings, &self.ink.dark);
                let h = if fence.expanded { fence.rect[3] } else { ROLLED_HEIGHT };
                let rect = [fence.rect[0], fence.rect[1], fence.rect[2], h];
                let id = fence.id;
                let ui_state = &mut self.ui;
                let icons = &mut self.icons;
                let actions = &mut self.actions;
                let t0 = Instant::now();
                // Adaptive text: dark ink when the wallpaper behind this box is bright (looked at
                // again only when the wallpaper, the box or the setting changed).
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
                    if was.is_none() || self.ink.gen.get(&id) != Some(&ink_gen_now) || self.ink.rects.get(&id) != Some(&px) || self.ink.pic.get(&id) != Some(&pic_sig) || self.ink.tint.get(&id) != Some(&look.tint) {
                        self.ink.pic.insert(id, pic_sig);
                        self.ink.tint.insert(id, look.tint);
                        // A picture is drawn over the tint, so by day the tint doesn't change what the
                        // text sits on; the wallpaper is always seen through it.
                        let over = if pic_bright.is_some() && night_dim == 0 { [0; 4] } else { look.tint };
                        let now = decide_ink(pic_bright.or_else(|| crate::backdrop::brightness(px)), over);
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
                // The box's own choice of text colour beats the automatic one.
                match fence.text_mode {
                    1 => dark = false,
                    2 => dark = true,
                    _ => {}
                }
                crate::ink::set(dark);
                crate::ink::set_tint(look.tint);
                // Widgets in a box whose background is coloured from the wallpaper use the same intense
                // shade as its highlight (not with only the border from the wallpaper: icons in that
                // shade on a box tinted the same way were hard to read).
                crate::ink::set_accent(match (fence.wallpaper_tint, fence.wall_rgb) {
                    (true, Some(rgb)) => Some(fv::vivid(rgb)),
                    _ => None,
                });
                // Rolled up or opened from a menu, a shortcut or Settings: draw it so it starts to move.
                let turning = ui_state.rolls.get(&id).is_some_and(|r| r.open != (fence.expanded || ui_state.hover_open.contains(&id)));
                let drew = hosts.frame(id, rect, &look, force_all || ink_force || was_occluded || pic_changed || wall_blur_changed || turning, |ctx| {
                    let r = fence_window(ctx, fence, &desk, icons, ui_state, actions, hover);
                    dirty |= r.0;
                    wake_scan |= r.1;
                    ui_state.drawn_height.take()
                });
                // Part of the desktop (clicks don't bring it forward) and square Windows corners (the box
                // draws its own): set up once, by the handle the host created.
                // Fading while the mouse is away (Settings > Box behaviour): the compositor animates it.
                {
                    let s = &self.layout.settings;
                    let menu_here = matches!(self.ui.menu.as_ref().map(|m| &m.target), Some(MenuTarget::Fence(i)) if *i == id);
                    let (target, wake) = fade_target(s.fade_idle, menu_here, s.fade_delay, s.fade_opacity, self.ui.hover_at.get(&id).map(|t| t.elapsed()));
                    if let Some(wake) = wake {
                        // Come back when it is time to fade.
                        crate::runloop::wake_after(wake);
                    }
                    hosts.set_box_opacity(id, target);
                }
                if let Some(hw) = hosts.hwnd(id) {
                    if let std::collections::hash_map::Entry::Vacant(e) = self.ui.hwnds.entry(id) {
                        if let Some(hw) = desktop::prepare_box(hw, fence.widget.is_none()) {
                            e.insert(hw);
                        }
                    }
                    if self.ui.rounded.get(&id) != Some(&0) && desktop::round_window(hw, 0.0) {
                        self.ui.rounded.insert(id, 0);
                    }
                    // Optional drop shadow: its own window below the box (only exists while on).
                    // (No shadow while the box rolls: redrawing it at every step would be too slow.)
                    let rolling = self.ui.rolls.get(&id).is_some_and(|r| r.busy);
                    // The wallpaper's colour in its intense shade, like the accents taken from it.
                    let accent = crate::app::style::accent();
                    let wall = fence.wall_rgb.map(|c| {
                        let v = fv::vivid(c);
                        [v.r(), v.g(), v.b()]
                    });
                    crate::ink::set_night(night_dim);
                    let rgb = crate::ink::night_rgb(fence.shadow_rgb([accent.r(), accent.g(), accent.b()], wall));
                    crate::shadow::sync(hw, fence.shadow && !rolling, fence.corner_radii(), fence.shadow_size, fence.shadow_strength, rgb, fence.shadow_dir);
                    if fence.shadow {
                        crate::shadow::set_lift(hw, fence.hover_lift, self.ui.hot_boxes.contains(&id));
                    }
                }
                if drew {
                    desktop::probe(|| format!("box {id} redrawn (forced by: {}{}{}{}{}{}; otherwise input, timer or glass change)", if force_all { "redraw-all " } else { "" }, if ink_force { "text-colour " } else { "" }, if was_occluded { "resumed-after-cover " } else { "" }, if pic_changed { "picture " } else { "" }, if wall_blur_changed { "wallpaper-blur " } else { "" }, if turning { "rolling" } else { "" }));
                    DRAW_STATS.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    DRAW_US.fetch_add(t0.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
                }
            }
            crate::ink::set(false);
            crate::ink::set_accent(None);
            crate::ink::set_night(0);
            if covered != self.covered_count {
                storage::log_line(&format!("boxes wholly under other windows: {covered}"));
                self.covered_count = covered;
            }
            // A covered box: look at the windows again now and then, as a window can move away
            // without Windows saying so (e.g. Win+arrow).
            if covered > 0 && !self.asleep {
                desktop::recheck_windows_after(Duration::from_secs(2));
            }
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
        if passes.is_multiple_of(300) && debug_flag(2) {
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
            self.show_toasts(ctx);
        }
        self.apply_box_cmds();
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

impl DeskApp {
    /// Commands for box windows from the menus (focus for renaming, roll up/down).
    fn apply_box_cmds(&mut self) {
        for (id, cmd) in std::mem::take(&mut self.ui.box_cmds) {
            #[cfg(windows)]
            if let Some(h) = self.hosts.as_ref() {
                h.apply(id, &cmd);
                h.ctx.request_repaint();
            }
            #[cfg(not(windows))]
            let _ = (id, cmd);
        }
    }
}

/// A box that is not drawn (hidden or covered) does not animate: it takes its new size at once.
#[cfg(windows)]
fn settle_roll(ui: &mut UiState, hosts: &crate::host::HostSystem, fence: &Fence) {
    let open = fence.expanded || ui.hover_open.contains(&fence.id);
    let Some(r) = ui.rolls.get_mut(&fence.id) else { return };
    if r.open != open || r.busy || r.unsettled(Instant::now()) {
        *r = super::roll::Roll::settled(open);
        let h = if open { fence.rect[3] } else { ROLLED_HEIGHT };
        hosts.apply(fence.id, &ViewportCommand::InnerSize(Vec2::new(fence.rect[2], h)));
    }
}

/// How many shortcuts the background reader has read so far, but only while some rule asks where a
/// shortcut points (0 otherwise, so boxes without such rules never redraw for it).
fn links_revision(layout: &Layout) -> u64 {
    let uses = |rs: &[crate::model::CategoryRule]| rs.iter().any(|r| !r.target.trim().is_empty());
    let any = uses(&layout.settings.categories) || layout.fences.iter().any(|f| f.categories.as_deref().is_some_and(uses));
    #[cfg(windows)]
    if any {
        return crate::fileops::links_rev();
    }
    let _ = any;
    0
}

/// A fingerprint of everything the boxes' lists are built from; the boxes redraw when it changes.
/// `age_minute` is given only when a rule is about how recently a file changed (minutes since
/// 1970): then the fingerprint changes once a minute.
fn desk_revision(items_rev: u64, layout_fp: u64, rules: &[crate::model::CategoryRule], age_minute: Option<u64>, links_rev: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (items_rev, layout_fp).hash(&mut h);
    for r in rules {
        (&r.name, &r.exts, &r.pattern, r.days, &r.target, r.min_mb, r.max_mb, r.kind, r.sort, r.sort_reverse).hash(&mut h);
    }
    if let Some(m) = age_minute {
        m.hash(&mut h);
    }
    links_rev.hash(&mut h);
    h.finish()
}

/// The night look at `secs` after midnight: whether it is on, and (only when some box uses it)
/// in how many seconds it switches next.
fn night_state(from: u16, to: u16, secs: u32, any_box_uses_it: bool) -> (bool, Option<u64>) {
    let wait = any_box_uses_it.then(|| crate::model::night_next_switch(from, to, secs) as u64);
    (crate::model::night_active(from, to, secs), wait)
}

/// Whether the point (cx, cy) in pixels lies in the monitor rectangle `m` (left, top, right, bottom;
/// the right and bottom edges are outside).
fn centre_in_rect(cx: f32, cy: f32, m: [i32; 4]) -> bool {
    cx >= m[0] as f32 && cx < m[2] as f32 && cy >= m[1] as f32 && cy < m[3] as f32
}

/// The whole box (pixels) is under other programs' windows.
fn box_under_windows(fence: &Fence, windows: &[[i32; 4]]) -> bool {
    if windows.is_empty() {
        return false;
    }
    let box_h = if fence.expanded { fence.rect[3] } else { ROLLED_HEIGHT };
    let sc = desktop::system_scale();
    let r = [(fence.rect[0] * sc).floor() as i32, (fence.rect[1] * sc).floor() as i32, ((fence.rect[0] + fence.rect[2]) * sc).ceil() as i32, ((fence.rect[1] + box_h) * sc).ceil() as i32];
    desktop::rect_covered(r, windows)
}

/// A box nobody can see: the screen is off or locked, or the box's centre is under a full-screen /
/// maximized window (`occ_rect`, in pixels).
fn box_is_hidden_from_view(fence: &Fence, asleep: bool, occ_rect: Option<[i32; 4]>) -> bool {
    let box_h = if fence.expanded { fence.rect[3] } else { ROLLED_HEIGHT };
    asleep
        || occ_rect.is_some_and(|m| {
            let sc = desktop::system_scale();
            let (cx, cy) = ((fence.rect[0] + fence.rect[2] / 2.0) * sc, (fence.rect[1] + box_h / 2.0) * sc);
            centre_in_rect(cx, cy, m)
        })
}

/// How a box looks this frame (glass layers). Reads the night darkening set with `ink::set_night`.
#[cfg(windows)]
fn box_look(fence: &Fence, settings: &crate::model::Settings, ink_dark: &HashMap<u64, bool>) -> crate::host::Look {
    crate::host::Look {
        tint: {
            // Tinted from the wallpaper's main colour, when chosen (and known).
            let c = match (fence.wallpaper_tint, fence.wall_rgb) {
                // White text on the box: a deeper shade of the wallpaper's colour keeps it
                // readable (a light colour under white text washes it out).
                (true, Some([r, g, b])) if !(match fence.text_mode {
                    1 => false,
                    2 => true,
                    _ => settings.auto_ink && ink_dark.get(&fence.id).copied().unwrap_or(false),
                }) => {
                    [(r as f32 * 0.5) as u8, (g as f32 * 0.5) as u8, (b as f32 * 0.5) as u8]
                }
                (true, Some(rgb)) => rgb,
                _ => fence.color,
            };
            let c = crate::ink::night_rgb(c);
            [c[0], c[1], c[2], crate::ink::night_alpha(fence.alpha)]
        },
        radii: fence.corner_radii(),
        // The program's own blurred wallpaper replaces Windows' backdrop blur.
        blur: if fence.uses_wall_blur() { 0.0 } else { fence.blur as f32 / 40.0 },
        frost: fence.frost_amounts(),
        no_activate: fence.widget.is_none(),
    }
}

/// Adaptive text: does the box draw dark ink? `brightness` is what is behind the box (its picture
/// or the wallpaper), None = unknown = light ink. The box's `tint` sits between that and the text,
/// so what counts is the brightness seen through it (clear = [0, 0, 0, 0]): dark ink above `INK_DARK_ABOVE`.
/// It depends only on what is there now, so a box looks the same wherever it was moved from.
/// Above this brightness (grey 0..1, seen through the tint) text turns dark. White and black text read
/// equally well at about 0.46, so 0.60 left white text on mid-light backdrops, where it is hard to read.
const INK_DARK_ABOVE: f32 = 0.52;

fn decide_ink(brightness: Option<f32>, tint: [u8; 4]) -> bool {
    let under_tint = |b: f32| {
        let a = tint[3] as f32 / 255.0;
        let lum = (0.2126 * tint[0] as f32 + 0.7152 * tint[1] as f32 + 0.0722 * tint[2] as f32) / 255.0;
        b * (1.0 - a) + lum * a
    };
    brightness.map(under_tint).is_some_and(|b| b > INK_DARK_ABOVE)
}

/// The opacity a box fades to (1.0 = fully shown) and, when it is still waiting to fade, how long
/// until it is time to look again. `since_hover` = time since the mouse was last over the box
/// (None = never seen).
fn fade_target(fade_idle: bool, menu_here: bool, fade_delay: u32, fade_opacity: u8, since_hover: Option<Duration>) -> (f32, Option<Duration>) {
    if !fade_idle || menu_here {
        return (1.0, None);
    }
    let delay = Duration::from_secs(fade_delay.clamp(1, 60) as u64);
    match since_hover {
        Some(el) if el < delay => (1.0, Some(delay - el + Duration::from_millis(30))),
        _ => (fade_opacity.clamp(5, 100) as f32 / 100.0, None),
    }
}

impl DeskApp {
    /// The items claimed by plain boxes and the move-to targets, rebuilt only when the layout changed.
    pub(super) fn claimed_and_targets(&mut self, layout_fp: u64) -> (Arc<HashSet<String>>, MoveTargets) {
        match &self.claimed_cache {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CategoryRule;

    fn rule(name: &str, days: u32) -> CategoryRule {
        CategoryRule { name: name.into(), days, ..Default::default() }
    }

    #[test]
    fn desk_revision_follows_its_inputs() {
        let rules = vec![rule("Docs", 0)];
        let base = desk_revision(1, 2, &rules, None, 0);
        assert_eq!(base, desk_revision(1, 2, &rules, None, 0));
        assert_ne!(base, desk_revision(2, 2, &rules, None, 0));
        assert_ne!(base, desk_revision(1, 3, &rules, None, 0));
        assert_ne!(base, desk_revision(1, 2, &[rule("Docs", 7)], None, 0));
        assert_ne!(base, desk_revision(1, 2, &[rule("Other", 0)], None, 0));
        // A default tab rule's own order must redraw the boxes too.
        assert_ne!(base, desk_revision(1, 2, &[CategoryRule { sort: 2, ..rule("Docs", 0) }], None, 0));
        assert_ne!(base, desk_revision(1, 2, &[CategoryRule { sort_reverse: true, ..rule("Docs", 0) }], None, 0));
        // The minute only counts when an age rule asks for it.
        let aged = desk_revision(1, 2, &rules, Some(100), 0);
        assert_ne!(base, aged);
        assert_ne!(aged, desk_revision(1, 2, &rules, Some(101), 0));
        assert_eq!(aged, desk_revision(1, 2, &rules, Some(100), 0));
    }

    #[test]
    fn night_state_wakes_only_when_a_box_uses_it() {
        // 22:00 to 06:00.
        let (from, to) = (22 * 60, 6 * 60);
        let noon = 12 * 3600;
        assert_eq!(night_state(from, to, noon, false), (false, None));
        let (on, wait) = night_state(from, to, noon, true);
        assert!(!on);
        assert_eq!(wait, Some(crate::model::night_next_switch(from, to, noon) as u64));
        let (on, wait) = night_state(from, to, 23 * 3600, true);
        assert!(on && wait.is_some());
        // Equal times = never on.
        assert!(!night_state(600, 600, noon, false).0);
    }

    #[test]
    fn centre_in_rect_includes_left_top_excludes_right_bottom() {
        let m = [0, 0, 100, 50];
        assert!(centre_in_rect(0.0, 0.0, m));
        assert!(centre_in_rect(99.9, 49.9, m));
        assert!(!centre_in_rect(100.0, 10.0, m));
        assert!(!centre_in_rect(10.0, 50.0, m));
        assert!(!centre_in_rect(-0.1, 10.0, m));
    }

    #[test]
    fn asleep_hides_every_box() {
        let f = Fence::default();
        assert!(box_is_hidden_from_view(&f, true, None));
        assert!(!box_is_hidden_from_view(&f, false, None));
    }

    #[test]
    fn ink_is_dark_above_052() {
        let clear = [0, 0, 0, 0];
        assert!(!decide_ink(Some(0.52), clear));
        assert!(decide_ink(Some(0.53), clear));
        // Unknown brightness = light ink.
        assert!(!decide_ink(None, clear));
    }

    #[test]
    fn ink_looks_through_the_tint() {
        // A dark box on a bright wallpaper keeps white text: black at about 53 % over 0.9 looks 0.42.
        assert!(!decide_ink(Some(0.9), [0, 0, 0, 135]));
        // A nearly clear box lets the bright wallpaper through: dark text.
        assert!(decide_ink(Some(0.9), [0, 0, 0, 50])); // 0.9 * (1 - 0.196) = 0.72
        // A white tint raises it: 0.4 behind a half-opaque white tint is about 0.70.
        assert!(decide_ink(Some(0.4), [255, 255, 255, 128]));
        assert!(!decide_ink(Some(0.4), [0, 0, 0, 0]));
        // The mid-light wallpaper of the Now playing report (about 0.58) gets dark text.
        assert!(decide_ink(Some(0.58), [0, 0, 0, 0]));
    }

    #[test]
    fn fade_target_rules() {
        let s = |n| Duration::from_secs(n);
        // Fading off, or the box's menu is open: fully shown.
        assert_eq!(fade_target(false, false, 5, 30, None), (1.0, None));
        assert_eq!(fade_target(true, true, 5, 30, None), (1.0, None));
        // Mouse was here recently: shown, and asked back when the delay is over.
        assert_eq!(fade_target(true, false, 5, 30, Some(s(2))), (1.0, Some(s(3) + Duration::from_millis(30))));
        // Mouse away for longer than the delay, or never seen: faded.
        assert_eq!(fade_target(true, false, 5, 30, Some(s(5))), (0.30, None));
        assert_eq!(fade_target(true, false, 5, 30, None), (0.30, None));
        // Delay and opacity are clamped (1..60 s, 5..100 %).
        assert_eq!(fade_target(true, false, 0, 1, Some(Duration::from_millis(500))), (1.0, Some(Duration::from_millis(530))));
        assert_eq!(fade_target(true, false, 5, 1, None), (0.05, None));
        assert_eq!(fade_target(true, false, 1000, 200, Some(s(59))), (1.0, Some(s(1) + Duration::from_millis(30))));
        assert_eq!(fade_target(true, false, 5, 200, None), (1.0, None));
    }

    #[cfg(windows)]
    #[test]
    fn box_look_tint_follows_wallpaper_and_ink() {
        let mut f = Fence { color: [10, 20, 30], alpha: 100, ..Default::default() };
        let mut settings = crate::model::Settings { auto_ink: false, ..Default::default() };
        crate::ink::set_night(0);
        let mut dark = HashMap::new();
        // Plain colour.
        assert_eq!(box_look(&f, &settings, &dark).tint, [10, 20, 30, 100]);
        // From the wallpaper: half as deep under white text, as it is under dark text.
        f.wallpaper_tint = true;
        f.wall_rgb = Some([200, 100, 50]);
        assert_eq!(box_look(&f, &settings, &dark).tint, [100, 50, 25, 100]);
        dark.insert(f.id, true);
        assert_eq!(box_look(&f, &settings, &dark).tint, [100, 50, 25, 100]); // auto_ink off: still deeper
        settings.auto_ink = true;
        assert_eq!(box_look(&f, &settings, &dark).tint, [200, 100, 50, 100]);
        // Glass and activation follow the box.
        assert!(box_look(&f, &settings, &dark).no_activate);
        f.blur = 20;
        assert_eq!(box_look(&f, &settings, &dark).blur, 0.5);
        assert_eq!(box_look(&f, &settings, &dark).frost, None);
    }
}
