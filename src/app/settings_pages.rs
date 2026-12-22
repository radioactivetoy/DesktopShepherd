use super::*;

/// "HH:MM" (or "HH") typed in a time box, as minutes after midnight.
pub(super) fn parse_clock(s: &str) -> Option<f64> {
    let s = s.trim();
    let (h, m) = match s.split_once([':', '.']) {
        Some((h, m)) => (h.trim().parse::<u32>().ok()?, m.trim().parse::<u32>().ok()?),
        None => (s.parse::<u32>().ok()?, 0),
    };
    (h < 24 && m < 60).then_some((h * 60 + m) as f64)
}

/// A time of day (minutes after midnight) as an editable "HH:MM" drag box.
pub(super) fn clock_box(ui: &mut egui::Ui, minutes: &mut u16) -> bool {
    ui.add(
        egui::DragValue::new(minutes)
            .range(0..=24 * 60 - 1)
            .speed(1.0)
            .custom_formatter(|v, _| format!("{:02}:{:02}", v as u32 / 60, v as u32 % 60))
            .custom_parser(parse_clock),
    )
    .changed()
}

impl DeskApp {
    pub(super) fn show_manager(&mut self, ctx: &egui::Context) {
        if self.screenshot {
            // Check picture: the run loop draws the root context off-screen (see runloop.rs).
            self.manager_contents(ctx);
            return;
        }
        let mut close = false;
        // The settings window is a DirectX window drawn like the boxes.
        #[cfg(windows)]
        if let Some(mut hosts) = self.hosts.take() {
            let s = desktop::system_scale();
            let [sw, sh] = desktop::primary_screen_points();
            let (w, h) = (1100.0_f32.min(sw - 40.0), 680.0_f32.min(sh - 80.0));
            let (x, y) = (((sw - w) / 2.0).max(0.0), ((sh - h) / 2.0).max(0.0));
            let rect_px = [(x * s) as i32, (y * s) as i32, (w * s) as i32, (h * s) as i32];
            let force = self.panel_force;
            hosts.panel(SETTINGS_PANEL, crate::host::PanelKind::Settings, "DesktopShepherd", rect_px, false, force, |pctx| {
                if pctx.input(|i| i.viewport().close_requested()) {
                    close = true;
                }
                crate::runloop::capture_frame_begin();
                self.manager_contents(pctx);
                crate::runloop::capture_frame_end();
            });
            if std::mem::take(&mut self.focus_settings) {
                hosts.apply(SETTINGS_PANEL, &ViewportCommand::Focus);
            }
            if close {
                hosts.close_panel(SETTINGS_PANEL);
                self.manager_open = false;
            }
            self.hosts = Some(hosts);
        }
    }

    pub(super) fn manager_contents(&mut self, ctx: &egui::Context) {
        {
            // The list of pages down the left side, under the name and the "Find a setting" box.
            egui::SidePanel::left("mgr-nav").resizable(false).exact_width(230.0).frame(egui::Frame::new().fill(crate::theme::bar()).inner_margin(10.0)).show(ctx, |ui| {
                // The name and, smaller, the version, on one baseline.
                let mut job = egui::text::LayoutJob::default();
                job.append("DesktopShepherd", 0.0, egui::TextFormat { font_id: FontId::proportional(18.0), color: crate::theme::strong(), ..Default::default() });
                job.append(env!("CARGO_PKG_VERSION"), 8.0, egui::TextFormat { font_id: FontId::proportional(11.0), color: crate::theme::faint(), ..Default::default() });
                ui.add_space(4.0);
                ui.label(job);
                ui.add_space(10.0);
                ui_kit::search_box(ui);
                ui.add_space(8.0);
                let items: [Option<(Page, &str)>; 8] = [
                    Some((Page::Boxes, t("Boxes"))),
                    Some((Page::Layout, t("Layout"))),
                    Some((Page::General, t("General"))),
                    Some((Page::Appearance, t("Appearance"))),
                    Some((Page::Monitors, t("Monitors"))),
                    Some((Page::AutoTabs, t("Sorting rules"))),
                    Some((Page::Computer, t("Computer and sync"))),
                    Some((Page::Updates, t("Updates and backups"))),
                ];
                if nav_list(ui, &items, &mut self.page) {
                    // Choosing a page leaves the search.
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("settings-search"), String::new()));
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let counts = tf("Boxes: {} · Items: {}", &[&self.layout.fences.len(), &self.items.len()]);
                    ui.label(egui::RichText::new(counts).size(11.5).color(crate::theme::faint()));
                });
            });
            egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::deep()).inner_margin(egui::Margin { left: 24, right: 24, top: 14, bottom: 10 })).show(ctx, |ui| {
                let searching = !ui_kit::query(ctx).is_empty();
                if searching {
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui_kit::page_title(ui, t("Search results"));
                        self.page_settings(ui, Page::General);
                        self.page_settings(ui, Page::Desktop);
                        self.page_settings(ui, Page::Appearance);
                        self.page_settings(ui, Page::Monitors);
                        self.page_settings(ui, Page::Computer);
                        self.page_settings(ui, Page::Sync);
                        self.page_settings(ui, Page::Updates);
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new(t("The search looks through the settings pages, not the boxes, layout or sorting rules.")).size(12.0).color(crate::theme::faint()));
                    });
                    return;
                }
                match self.page {
                    Page::Boxes => self.page_boxes(ui),
                    Page::Layout => self.page_layout(ui),
                    page => {
                        // Longer than the window: scroll.
                        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            match page {
                                Page::General => {
                                    ui_kit::page_title(ui, t("General"));
                                    self.page_settings(ui, Page::General);
                                    ui_kit::group_heading(ui, t("Desktop"));
                                    self.page_settings(ui, Page::Desktop);
                                }
                                Page::Appearance => {
                                    ui_kit::page_title(ui, t("Appearance"));
                                    self.page_settings(ui, Page::Appearance);
                                }
                                Page::Computer => {
                                    ui_kit::page_title(ui, t("Computer and sync"));
                                    self.page_settings(ui, Page::Computer);
                                    self.page_settings(ui, Page::Sync);
                                }
                                Page::Updates => {
                                    ui_kit::page_title(ui, t("Updates and backups"));
                                    self.page_settings(ui, Page::Updates);
                                    self.page_settings(ui, Page::Backups);
                                    self.page_settings(ui, Page::Broken);
                                }
                                Page::AutoTabs => {
                                    ui_kit::page_title(ui, t("Sorting rules"));
                                    self.page_settings(ui, Page::AutoTabs);
                                }
                                Page::Monitors => {
                                    ui_kit::page_title(ui, t("Monitors"));
                                    self.page_settings(ui, Page::Monitors);
                                }
                                other => self.page_settings(ui, other),
                            }
                        });
                    }
                }
            });
        }
    }

    pub(super) fn page_boxes(&mut self, ui: &mut egui::Ui) {
        // A short row: the three kinds of box, and every widget behind one "Add widget" list (it
        // grows with new widgets without running off the window).
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("➕ New box")).clicked() {
                self.actions.push(Act::NewFence { auto: false });
            }
            if ui.button(t("➕ New auto-sort box")).on_hover_text(t("Collects every desktop item no other box holds, sorted into tabs by kind")).clicked() {
                self.actions.push(Act::NewFence { auto: true });
            }
            if ui.button(t("➕ New folder box…")).on_hover_text(t("A box that shows what is in a folder, live")).clicked() {
                self.actions.push(Act::NewFolderBox);
            }
            if ui.button(t("➕ New smart box…")).on_hover_text(t("A box that searches a folder and the folders inside it, live")).clicked() {
                self.actions.push(Act::NewSmartBox);
            }
            ui.separator();
            ui.menu_button(tf("➕ Add widget  {}", &[&icon::DOWN]), |ui| {
                ui.set_min_width(230.0);
                for k in widgets::REGISTRY {
                    let text = egui::RichText::new(format!("{}    {}", k.icon, t(k.label))).size(14.0);
                    if ui.add(egui::Button::new(text).frame(false).min_size(Vec2::new(220.0, 28.0))).clicked() {
                        self.actions.push(Act::NewWidget(k.id));
                        ui.close_menu();
                    }
                }
            });
        });
        if !self.deleted.is_empty() {
            ui.add_space(4.0);
            let mut restore = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(t("Recently deleted:")).color(crate::theme::soft()));
                for (f, _) in self.deleted.iter().rev() {
                    if ui.button(format!("↶ {}", f.name)).on_hover_text(t("Bring this box back")).clicked() {
                        restore = Some(f.id);
                    }
                }
            });
            if let Some(id) = restore {
                self.actions.push(Act::RestoreDeleted(id));
            }
        }
        ui.add_space(8.0);
        let claimed: HashSet<String> = self
            .layout
            .fences
            .iter()
            .filter(|f| !f.auto_sort)
            .flat_map(|f| f.tabs.iter().flat_map(|t| t.items.iter().map(|p| p.to_lowercase())))
            .collect();
        let unsorted = self.items.iter().filter(|(k, v)| v.on_desktop && !claimed.contains(*k)).count();
        ui.label(
            egui::RichText::new(tf(
                "{} items on the desktop, {} not in a box yet. Tip: right-click a box for its options; double-click its title to roll it up.",
                &[&self.items.values().filter(|v| v.on_desktop).count(), &unsorted],
            ))
            .color(crate::theme::soft()),
        );
        ui.add_space(8.0);
        let mut dirty = false;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("boxes").num_columns(5).spacing([16.0, 8.0]).striped(true).show(ui, |ui| {
                ui.strong(t("Name"));
                ui.strong(t("Kind"));
                ui.strong(t("Contents"));
                ui.strong(t("State"));
                ui.strong("");
                ui.end_row();
                for f in self.layout.fences.iter_mut() {
                    // A fixed size: in a grid, a text field otherwise keeps the column's first
                    // (tiny) width forever.
                    dirty |= ui.add_sized([200.0, 26.0], egui::TextEdit::singleline(&mut f.name).vertical_align(egui::Align::Center)).changed();
                    let kind = match &f.widget {
                        Some(w) => t(widgets::find(&w.kind).map(|k| k.label).unwrap_or("Widget")).to_string(),
                        None if f.auto_sort => t("Auto-sort box").into(),
                        None if f.smart.is_some() => t("Smart box").into(),
                        None => t("Box").into(),
                    };
                    ui.label(kind);
                    if f.widget.is_some() || f.smart.is_some() {
                        ui.label("—");
                    } else if f.auto_sort {
                        ui.label(tf("{} items", &[&unsorted]));
                    } else {
                        let n: usize = f.tabs.iter().map(|t| t.items.len()).sum();
                        ui.label(tf("{} items in {} tab(s)", &[&n, &f.tabs.len()]));
                    }
                    ui.horizontal(|ui| {
                        if ui.selectable_label(!f.expanded, t("Rolled up")).clicked() {
                            f.expanded = !f.expanded;
                            let h = if f.expanded { f.rect[3] } else { ROLLED_HEIGHT };
                            self.ui.box_cmds.push((f.id, ViewportCommand::InnerSize(Vec2::new(f.rect[2], h))));
                            dirty = true;
                        }
                        dirty |= ui.checkbox(&mut f.locked, t("Locked")).changed();
                    });
                    if self.ui.confirm_delete == Some(f.id) {
                        if ui.button(egui::RichText::new(t("Confirm delete")).color(crate::theme::warn())).clicked() {
                            self.actions.push(Act::DeleteFence(f.id));
                            self.ui.confirm_delete = None;
                        }
                    } else if ui.button(t("Delete")).clicked() {
                        self.ui.confirm_delete = Some(f.id);
                    }
                    ui.end_row();
                }
            });
        });
        if dirty {
            self.mark_dirty();
        }
    }

    /// Settings > Broken shortcuts: finds desktop shortcuts whose program or file is gone (after
    /// uninstalling…) and sends the ticked ones to the Recycle Bin (Ctrl+Z brings them back).
    pub(super) fn broken_shortcuts_section(&mut self, ui: &mut egui::Ui) {
        ui_kit::group_heading(ui, t("Broken shortcuts"));
        ui_kit::section(ui, |ui| self.broken_shortcuts_lines(ui));
    }

    fn broken_shortcuts_lines(&mut self, ui: &mut egui::Ui) {
        ui_kit::note(ui, t("Shortcuts on the desktop whose program or file no longer exists. Shortcuts to network folders or to drives that aren't plugged in are never listed."), false);
        let busy = self.broken_busy.load(std::sync::atomic::Ordering::SeqCst);
        let found = self.broken.lock().ok().and_then(|b| b.clone());
        ui_kit::row(ui, None, "", None, |ui| {
            if ui.add_enabled(!busy, egui::Button::new(if busy { t("Looking…") } else { t("Look for broken shortcuts") })).clicked() {
                let links: Vec<String> = self.items.values().filter(|it| it.on_desktop && it.ext == "lnk").map(|it| it.path.clone()).collect();
                let out = self.broken.clone();
                let busy = self.broken_busy.clone();
                busy.store(true, std::sync::atomic::Ordering::SeqCst);
                self.broken_ticked.clear();
                let _ = std::thread::Builder::new().name("broken-shortcuts".into()).spawn(move || {
                    #[cfg(windows)]
                    let list = crate::fileops::find_broken_shortcuts(&links);
                    #[cfg(not(windows))]
                    let list: Vec<(String, String)> = { let _ = links; Vec::new() };
                    if let Ok(mut o) = out.lock() {
                        *o = Some(list);
                    }
                    busy.store(false, std::sync::atomic::Ordering::SeqCst);
                    crate::runloop::wake_after(Duration::ZERO);
                });
            }
        });
        let Some(list) = found else { return };
        // Only those still on the desktop (some may have been removed meanwhile).
        let list: Vec<(String, String)> = list.into_iter().filter(|(p, _)| std::path::Path::new(p).exists()).collect();
        if list.is_empty() {
            ui_kit::note(ui, t("No broken shortcuts found."), false);
            return;
        }
        for (path, target) in &list {
            let name = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let mut on = self.broken_ticked.contains(path);
            let mut flipped = false;
            ui_kit::row(ui, None, &name, Some(&tf("It points to {}, which no longer exists.", &[target])), |ui| {
                flipped = ui.checkbox(&mut on, "").changed();
            });
            if flipped {
                if on {
                    self.broken_ticked.insert(path.clone());
                } else {
                    self.broken_ticked.remove(path);
                }
            }
        }
        ui_kit::row(ui, None, "", None, |ui| {
            if ui.button(t("Tick all")).clicked() {
                self.broken_ticked = list.iter().map(|(p, _)| p.clone()).collect();
            }
            let n = self.broken_ticked.len();
            if ui.add_enabled(n > 0, egui::Button::new(tf("Send {} to the Recycle Bin", &[&n]))).clicked() {
                let paths: Vec<String> = self.broken_ticked.drain().collect();
                #[cfg(windows)]
                {
                    let wake = self.scan_wake.clone();
                    crate::fileops::recycle(paths, move || {
                        let _ = wake.send(());
                    });
                }
                #[cfg(not(windows))]
                let _ = paths;
            }
        });
    }

    pub(super) fn page_layout(&mut self, ui: &mut egui::Ui) {
        // Dots switch between "all monitors" (0) and each monitor on its own (1, 2, ...).
        let monitors = if self.monitors.is_empty() { desktop::monitors() } else { self.monitors.clone() };
        let fixed = self.layout.settings.monitor_mode == crate::model::MonitorMode::Fixed;
        let role_name = |i: usize| match i {
            0 => t("Main monitor").to_string(),
            1 => t("Second monitor").to_string(),
            2 => t("Third monitor").to_string(),
            n => tf("Monitor {}", &[&(n + 1)]),
        };
        let label_of = |i: usize, m: &desktop::Monitor| -> String {
            let dev = m.name.trim_start_matches("\\\\.\\").to_string();
            let size = format!("{}×{}", m.rect.width().round(), m.rect.height().round());
            if fixed {
                // Fixed mode: boxes stay on this physical display, whatever its role.
                tf("{} (fixed){}  ·  {}", &[&dev, &(if m.primary { t(", main now") } else { "" }), &size])
            } else {
                format!("{}  ·  {dev}  ·  {size}", role_name(i))
            }
        };
        let vid = ui.make_persistent_id("layout-view");
        let mut view: usize = ui.ctx().data(|d| d.get_temp(vid)).unwrap_or(0);
        if view > monitors.len() || monitors.len() < 2 {
            view = 0;
        }
        ui.horizontal(|ui| {
            let title = if view == 0 {
                if monitors.len() > 1 { tf("All {} monitors", &[&monitors.len()]) } else { t("Your desktop, as the boxes sit on it").to_string() }
            } else {
                label_of(view - 1, &monitors[view - 1])
            };
            ui.label(egui::RichText::new(title).color(crate::theme::soft()).size(15.0));
            ui.add_space(12.0);
            if self.persist && ui.button(t("Export layout…")).on_hover_text(t("Save all boxes and settings to a file (it includes your agenda links)")).clicked() {
                self.actions.push(Act::ExportLayout);
            }
            if self.persist && ui.button(t("Import layout…")).on_hover_text(t("Replace the boxes and settings with a saved file (the current ones are backed up first)")).clicked() {
                self.actions.push(Act::ImportLayout);
            }
            if self.persist && ui.button(t("Bring every box back on screen")).clicked() {
                self.bring_lost_boxes_back(&monitors);
            }
        });
        if monitors.len() > 1 {
            ui.label(
                egui::RichText::new(if fixed {
                    t("Boxes stay on their display (Settings > Monitors: fixed).")
                } else {
                    t("Boxes follow the monitor's role: main, second… (Settings > Monitors: by role).")
                })
                .size(12.0)
                .color(crate::theme::faint()),
            );
        }
        // Boxes whose monitor isn't connected: hidden, but they can be shown here for now.
        let mut missing: Vec<(u64, String, bool)> = self
            .layout
            .fences
            .iter()
            .filter(|f| self.monitor_away.contains(&f.id) || self.visiting.contains(&f.id))
            .map(|f| (f.id, f.name.clone(), self.visiting.contains(&f.id)))
            .collect();
        missing.sort_by_key(|a| a.1.to_lowercase());
        if self.persist && !missing.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t("Boxes whose monitor isn't connected:")).color(crate::theme::soft()));
            let mut show = None;
            let mut hide = None;
            for (id, name, visiting) in &missing {
                ui.horizontal(|ui| {
                    let shown = if name.trim().is_empty() { t("(no name)").to_string() } else { name.clone() };
                    ui.label(shown);
                    if *visiting {
                        ui.label(egui::RichText::new(t("shown here for now")).size(12.0).color(crate::theme::faint()));
                        if ui.button(t("Hide again")).clicked() {
                            hide = Some(*id);
                        }
                    } else if ui
                        .button(t("Show here for now"))
                        .on_hover_text(t("Shows the box on the main screen until monitors change; it still belongs to its own monitor"))
                        .clicked()
                    {
                        show = Some(*id);
                    }
                });
            }
            if let Some(id) = show {
                self.show_here_for_now(id);
            }
            if let Some(id) = hide {
                self.hide_again(id);
            }
        }
        ui.add_space(6.0);
        // The area shown: one monitor, or all of them together.
        let screen = if view == 0 {
            monitors.iter().map(|m| m.rect).reduce(|a, b| a.union(b)).unwrap_or(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)))
        } else {
            monitors[view - 1].rect
        };
        let dots_h = if monitors.len() > 1 { 22.0 } else { 0.0 };
        let avail = ui.available_rect_before_wrap();
        let room = Vec2::new(avail.width(), (avail.height() - dots_h).max(50.0));
        let scale = (room.x / screen.width()).min(room.y / screen.height()).min(1.0);
        let area = Rect::from_min_size(avail.min, screen.size() * scale);
        ui.allocate_rect(area, Sense::hover());
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, Color32::from_rgb(12, 14, 18));
        let to_area = |r: Rect| Rect::from_min_size(area.min + (r.min - screen.min) * scale, r.size() * scale);
        // Each monitor: its own background and name in the corner.
        for (i, m) in monitors.iter().enumerate() {
            let r = to_area(m.rect);
            painter.rect_filled(r.shrink(1.0), 4.0, Color32::from_rgb(20, 24, 32));
            painter.rect_stroke(r.shrink(1.0), 4.0, egui::Stroke::new(1.0_f32, Color32::from_white_alpha(if view == i + 1 { 0 } else { 40 })), egui::StrokeKind::Inside);
        }
        let claimed: HashSet<String> = self
            .layout
            .fences
            .iter()
            .filter(|f| !f.auto_sort && f.widget.is_none())
            .flat_map(|f| f.tabs.iter().flat_map(|t| t.items.iter().map(|p| p.to_lowercase())))
            .collect();
        let desk = DeskState { items: &self.items, claimed: &claimed, spacing: self.spacing, rules: &self.layout.settings.categories, open_counts: &self.layout.open_counts, rev: 0 };
        for f in &self.layout.fences {
            let h = if f.expanded { f.rect[3] } else { ROLLED_HEIGHT };
            let br = Rect::from_min_size(Pos2::new(f.rect[0], f.rect[1]), Vec2::new(f.rect[2], h));
            if !screen.intersects(br) {
                continue; // on another monitor
            }
            // The settings window is drawn by the same egui context as the boxes, so the boxes'
            // icon cache serves the preview.
            fv::paint_static(&painter, &mut self.icons, f, &desk, to_area(br), scale);
        }
        // A monitor with no box: say so rather than show an empty area.
        let on_screen = self.layout.fences.iter().any(|f| screen.intersects(Rect::from_min_size(Pos2::new(f.rect[0], f.rect[1]), Vec2::new(f.rect[2], f.rect[3]))));
        if view > 0 && !on_screen {
            painter.text(area.center(), egui::Align2::CENTER_CENTER, t("No boxes on this monitor yet"), FontId::proportional(15.0), Color32::from_gray(150));
        }
        // Monitor names on top of the boxes, in each monitor's bottom-left corner.
        if view == 0 && monitors.len() > 1 {
            for (i, m) in monitors.iter().enumerate() {
                let r = to_area(m.rect);
                let text = if fixed { m.name.trim_start_matches("\\\\.\\").to_string() } else { role_name(i) };
                let g = painter.layout_no_wrap(text, FontId::proportional(13.0), Color32::WHITE);
                let size = g.size() + Vec2::new(12.0, 6.0);
                let tag = Rect::from_min_size(Pos2::new(r.min.x + 8.0, r.max.y - 8.0 - size.y), size);
                painter.rect_filled(tag, 4.0, Color32::from_rgba_unmultiplied(70, 140, 230, 230));
                painter.galley(tag.min + Vec2::new(6.0, 3.0), g, Color32::WHITE);
            }
        }
        // The dots: all monitors, then each one.
        if monitors.len() > 1 {
            let n = monitors.len() + 1;
            let gap = 16.0;
            let y = area.max.y + dots_h / 2.0 + 2.0;
            let cx = avail.center().x.min(area.center().x.max(avail.min.x + gap * n as f32));
            for i in 0..n {
                let c = Pos2::new(cx + (i as f32 - (n as f32 - 1.0) / 2.0) * gap, y);
                let r = Rect::from_center_size(c, Vec2::new(gap, 18.0));
                let tip = if i == 0 { t("All monitors").to_string() } else { label_of(i - 1, &monitors[i - 1]) };
                let resp = ui.interact(r, ui.id().with(("layout-dot", i)), Sense::click()).on_hover_text(tip);
                if resp.clicked() {
                    view = i;
                }
                let alpha = if i == view { 235 } else if resp.hovered() { 160 } else { 90 };
                ui.painter().circle_filled(c, if i == view { 4.0 } else { 3.5 }, crate::theme::text().linear_multiply(alpha as f32 / 255.0));
            }
        }
        ui.ctx().data_mut(|d| d.insert_temp(vid, view));
    }

    /// One section of the settings (`section` is one of the settings entries of `Page`).
    pub(super) fn page_settings(&mut self, ui: &mut egui::Ui, section: Page) {
        if section == Page::Broken {
            self.broken_shortcuts_section(ui);
            return;
        }
        let mut out = SettingsOut::default();
        {
            let s_setups: Vec<String> = { let mut k: Vec<String> = self.layout.setup_positions.keys().cloned().collect(); k.sort(); k };
            // Plain icon boxes (the choices for new desktop items), and the one used now.
            let plain_boxes: Vec<(u64, String)> = self
                .layout
                .fences
                .iter()
                .filter(|f| !f.auto_sort && f.widget.is_none() && f.folder.is_none())
                .map(|f| (f.id, if f.name.trim().is_empty() { t("(no name)").to_string() } else { f.name.clone() }))
                .collect();
            // Only the tabs page shows the rule counts: no list is built for the other pages.
            let claimed = if section == Page::AutoTabs { Some(self.claimed_and_targets(layout_fingerprint(&self.layout).0).0) } else { None };
            let rule_items: Vec<&DeskItem> = match &claimed {
                Some(c) => self.items.iter().filter(|(k, it)| it.on_desktop && !c.contains(*k)).map(|(_, it)| it).collect(),
                None => Vec::new(),
            };
            let view = SettingsView {
                plain_boxes,
                has_auto: self.layout.has_auto_box(),
                used_box: self.layout.default_box_id(),
                setups: s_setups,
                current_setup: &self.current_setup,
                hotkey_ok: self.hotkey_ok,
                hide_hotkey_ok: self.hide_hotkey_ok,
                reveal_hotkey_ok: self.reveal_hotkey_ok,
                box_keys: self.layout.fences.iter().filter(|f| (1..=9).contains(&f.hotkey)).map(|f| (if f.name.trim().is_empty() { t("(no name)").to_string() } else { f.name.clone() }, f.hotkey)).collect(),
                persist: self.persist,
                monitors: &self.monitors,
                fence_monitors: self.layout.fences.iter().map(|f| (f.monitor_role, f.monitor_name.as_str())).collect(),
                backups: &self.backups,
                look_names: crate::model::BUILTIN_LOOK_NAMES.iter().map(|n| n.to_string()).chain(self.layout.look_presets.iter().map(|p| p.name.clone())).collect(),
                items_len: self.items.len(),
                rule_items,
                own_looks: if section == Page::Appearance { self.layout.look_presets.clone() } else { Vec::new() },
            };
            let s = &mut self.layout.settings;
            match section {
                Page::General => settings_general(ui, s, &view, &mut out),
                Page::Desktop => settings_desktop(ui, s, &view, &mut out),
                Page::Appearance => settings_appearance(ui, s, &view, &mut out),
                Page::Monitors => settings_monitors(ui, s, &view, &mut out),
                Page::AutoTabs => settings_auto_tabs(ui, s, &view, &mut out),
                Page::Computer => settings_computer(ui, s, &view, &mut out),
                Page::Sync => settings_sync(ui, s, &view, &mut out),
                Page::Updates => settings_updates(ui, s, &view, &mut out),
                Page::Backups => settings_backups(ui, s, &view, &mut out),
                Page::Boxes | Page::Layout | Page::Broken => {}
            }
        }
        self.apply_settings_outcome(out);
    }

    /// What the settings sections asked for, done in the order the page always did it.
    fn apply_settings_outcome(&mut self, out: SettingsOut) {
        if out.reset_sync_seen {
            self.sync_seen = None;
        }
        if out.quit {
            self.actions.push(Act::Quit);
        }
        if let Some(p) = out.restore {
            self.actions.push(Act::RestoreBackup(p));
        }
        if let Some(name) = out.save_snapshot {
            if !storage::save_snapshot(&self.layout, &name) {
                storage::log_line("named snapshot not saved (empty name, too many, or no write access)");
            }
            self.backups = storage::list_backups();
        }
        if let Some(p) = out.delete_snapshot {
            storage::delete_snapshot(&p);
            self.backups = storage::list_backups();
        }
        if let Some(i) = out.apply_look_all {
            let builtin = crate::model::builtin_look_presets();
            let (icon, pos) = (self.layout.settings.look_keep_title_icon, self.layout.settings.look_keep_title_pos);
            let saved = self.layout.look_presets.clone();
            for f in self.layout.fences.iter_mut() {
                personalize::apply_look_entry(f, &builtin, &saved, i, icon, pos);
            }
            self.redraw_all = true;
            self.mark_dirty();
        }
        if let Some(k) = out.delete_look {
            if k < self.layout.look_presets.len() {
                let gone = self.layout.look_presets.remove(k);
                if self.layout.settings.default_look_name.as_deref() == Some(gone.name.as_str()) {
                    self.layout.settings.default_look_name = None;
                    self.layout.settings.default_look = None;
                }
                self.mark_dirty();
            }
        }
        if out.dirty {
            self.mark_dirty();
        }
        if out.icons_changed {
            self.apply_icon_hiding();
        }
        if out.shortcut_ext_changed {
            // Names change: read the desktop again with the new choice.
            desktop::set_hide_shortcut_ext(self.layout.settings.hide_shortcut_ext);
            let _ = self.scan_wake.send(());
        }
        if out.monitors_changed && self.persist {
            self.relayout_monitors();
        }
        if let Some(k) = out.forget_setup {
            self.layout.setup_positions.remove(&k);
            self.mark_dirty();
        }
    }
}

/// What the settings sections read from the app (copies and references, so they need no `self`).
struct SettingsView<'a> {
    plain_boxes: Vec<(u64, String)>,
    has_auto: bool,
    used_box: Option<u64>,
    /// Saved monitor setups (sorted) and the current one.
    setups: Vec<String>,
    current_setup: &'a str,
    hotkey_ok: bool,
    hide_hotkey_ok: bool,
    reveal_hotkey_ok: bool,
    /// Boxes with their own shortcut: (name, number; Ctrl+Alt+F<number + 1>).
    box_keys: Vec<(String, u8)>,
    persist: bool,
    monitors: &'a [desktop::Monitor],
    /// (monitor_role, monitor_name) of every box, to count the boxes on each monitor.
    fence_monitors: Vec<(usize, &'a str)>,
    backups: &'a [PathBuf],
    /// Built-in and saved looks, for the night look.
    look_names: Vec<String>,
    items_len: usize,
    /// The desktop items an auto-sort box would sort now (on the desktop, in no other box).
    rule_items: Vec<&'a DeskItem>,
    /// The person's own saved looks (for the Appearance page).
    own_looks: Vec<crate::model::LookPreset>,
}

/// What the settings sections ask the app to do afterwards (see `apply_settings_outcome`).
#[derive(Default)]
struct SettingsOut {
    dirty: bool,
    icons_changed: bool,
    shortcut_ext_changed: bool,
    monitors_changed: bool,
    forget_setup: Option<String>,
    reset_sync_seen: bool,
    quit: bool,
    restore: Option<PathBuf>,
    /// Save the layout now under this name / delete this named snapshot.
    save_snapshot: Option<String>,
    delete_snapshot: Option<PathBuf>,
    /// Give every box this look (index into the built-in looks, then the person's own) / delete one of the person's own looks.
    apply_look_all: Option<usize>,
    delete_look: Option<usize>,
}

/// Language, the look of menus and settings, and what applying a look keeps.
fn settings_general(ui: &mut egui::Ui, s: &mut crate::model::Settings, _view: &SettingsView, out: &mut SettingsOut) {
    use ui_kit::*;
    let mut dirty = false;
    section(ui, |ui| {
    row(ui, Some('\u{E774}'), t("Language"), None, |ui| {
        // A drop-down list (each language in its own name; "Automatic" translated).
        let shown = |v: u8, name: &'static str| if v == 0 { crate::i18n::t(name) } else { name };
        let current = crate::i18n::CHOICES.iter().find(|(v, _)| *v == s.language).map(|(v, n)| shown(*v, n)).unwrap_or("");
        let mut picked = s.language;
        egui::ComboBox::from_id_salt("language").selected_text(current).width(ui_kit::COMBO_W).show_ui(ui, |ui| {
            for (v, name) in crate::i18n::CHOICES {
                ui.selectable_value(&mut picked, *v, shown(*v, name));
            }
        });
        if picked != s.language {
            s.language = picked;
            crate::i18n::set_lang(picked);
            dirty = true;
        }
    });
    });
    group_heading(ui, t("When applying a look, keep each box's own:"));
    section(ui, |ui| {
        dirty |= toggle_row(ui, Some('\u{E8D2}'), t("Title symbol"), None, &mut s.look_keep_title_icon);
        dirty |= toggle_row(ui, Some('\u{E8AC}'), t("Title position and visibility"), None, &mut s.look_keep_title_pos);
    });
    out.dirty |= dirty;
}

/// "Appearance": the style of menus and settings, ready-made looks for boxes, text colours and the evening look.
fn settings_appearance(ui: &mut egui::Ui, s: &mut crate::model::Settings, view: &SettingsView, out: &mut SettingsOut) {
    use ui_kit::*;
    let mut dirty = false;
    let label = |text: &'static str| t(text).trim_end_matches(':');
    if shown(ui.ctx(), &[t("Menus and settings"), t("Like Windows"), t("Dark"), t("Light")]) {
        group_heading(ui, t("Menus and settings"));
        let mut idx = (s.theme as usize).min(2);
        if picture_cards(ui, &[t("Like Windows"), t("Dark"), t("Light")], &mut idx, paint_theme_picture) {
            s.theme = idx as u8;
            dirty = true;
        }
        ui.add_space(6.0);
    }
    // Ready-made looks for boxes: pick one, make it the look new boxes start with, or give it to every box.
    if query(ui.ctx()).is_empty() {
        group_heading(ui, t("Looks for boxes"));
        note(ui, t("Pick a look to make it the default for new boxes, or give it to every box. A single box is changed in its own Personalize window."), false);
        ui.add_space(4.0);
        let builtin = crate::model::builtin_look_presets();
        let sel_id = egui::Id::new("appearance-look");
        let confirm_id = egui::Id::new("appearance-look-confirm");
        let mut sel: Option<usize> = ui.data(|d| d.get_temp(sel_id));
        let mut confirm: Option<(usize, bool)> = ui.data(|d| d.get_temp(confirm_id));
        let total = builtin.len() + view.own_looks.len();
        if sel.is_some_and(|i| i >= total) {
            sel = None;
        }
        let default_name = s.default_look_name.clone();
        let is_def = |n: &str| default_name.as_deref() == Some(n);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (i, p) in builtin.iter().enumerate() {
                let name = crate::model::BUILTIN_LOOK_NAMES.get(i).copied().unwrap_or("");
                if ui_kit::look_card(ui, &p.look, t(name), sel == Some(i), is_def(name), 232.0).clicked() {
                    sel = Some(i);
                    confirm = None;
                }
            }
            for (k, p) in view.own_looks.iter().enumerate() {
                let i = builtin.len() + k;
                if ui_kit::look_card(ui, &p.look, &p.name, sel == Some(i), is_def(&p.name), 232.0).clicked() {
                    sel = Some(i);
                    confirm = None;
                }
            }
        });
        if let Some(i) = sel {
            let (name, look, own) = if i < builtin.len() {
                (crate::model::BUILTIN_LOOK_NAMES.get(i).copied().unwrap_or("").to_string(), builtin[i].look.clone(), None)
            } else {
                let k = i - builtin.len();
                (view.own_looks[k].name.clone(), view.own_looks[k].look.clone(), Some(k))
            };
            let shown_name = match crate::model::BUILTIN_LOOK_NAMES.get(i).copied() {
                Some(n) => t(n).to_string(),
                None => name.clone(),
            };
            ui.add_space(6.0);
            row(ui, Some('\u{E790}'), &shown_name, None, |ui| {
                if let Some(k) = own {
                    let sure = confirm == Some((i, true));
                    if ui.button(if sure { t("Really delete?") } else { t("Delete") }).clicked() {
                        if sure {
                            out.delete_look = Some(k);
                            sel = None;
                            confirm = None;
                        } else {
                            confirm = Some((i, true));
                        }
                    }
                }
                let sure = confirm == Some((i, false));
                if ui.button(if sure { t("Really give it to every box?") } else { t("Give to every box") }).on_hover_text(t("Every box gets this look (each keeps its own picture, and title symbol and place as chosen under General)")).clicked() {
                    if sure {
                        out.apply_look_all = Some(i);
                        confirm = None;
                    } else {
                        confirm = Some((i, false));
                    }
                }
                if is_def(&name) {
                    if ui.button(t("Not the default")).on_hover_text(t("New boxes start with the program's own look again")).clicked() {
                        s.default_look = None;
                        s.default_look_name = None;
                        dirty = true;
                    }
                } else if ui.button(t("Set as default")).on_hover_text(t("Every box you make from now on starts with this look")).clicked() {
                    s.default_look = Some(Box::new(look.clone()));
                    s.default_look_name = Some(name.clone());
                    dirty = true;
                }
            });
        }
        ui.data_mut(|d| {
            match sel {
                Some(v) => d.insert_temp(sel_id, v),
                None => d.remove::<usize>(sel_id),
            }
            match confirm {
                Some(v) => d.insert_temp(confirm_id, v),
                None => d.remove::<(usize, bool)>(confirm_id),
            }
        });
    }
    group_heading(ui, t("Colours"));
    section(ui, |ui| {
    dirty |= toggle_row(ui, Some('\u{E790}'), t("Use Windows' accent colour for highlights"), None, &mut s.follow_accent);
    dirty |= toggle_row(ui, Some('\u{E7A8}'), t("Darker text on bright wallpapers"), None, &mut s.auto_ink);
    row(ui, Some('\u{E708}'), label("Evening hours (for boxes that get darker):"), None, |ui| {
        dirty |= clock_box(ui, &mut s.night_to);
        ui.label(t("to"));
        dirty |= clock_box(ui, &mut s.night_from);
        ui.label(t("from"));
    });
    // A whole look for the evening hours, instead of only darkening the box.
    row(ui, Some('\u{E708}'), label("Look in the evening:"), Some(t("Every box wears this look in the evening hours and gets its own back in the morning; changes made to a box's look in the evening are replaced then.")), |ui| {
        let shown = s.night_look.as_deref().map(look_label).unwrap_or_else(|| t("Only darker (per box)").to_string());
        egui::ComboBox::from_id_salt("night-look").selected_text(shown).width(ui_kit::COMBO_W).show_ui(ui, |ui| {
            if ui.selectable_label(s.night_look.is_none(), t("Only darker (per box)")).clicked() && s.night_look.is_some() {
                s.night_look = None;
                dirty = true;
            }
            for name in &view.look_names {
                let on = s.night_look.as_deref() == Some(name.as_str());
                if ui.selectable_label(on, look_label(name)).clicked() && !on {
                    s.night_look = Some(name.clone());
                    dirty = true;
                }
            }
        });
    });
    });
    out.dirty |= dirty;
}

/// A look's name as shown: the built-in ones translated, the person's own as typed.
fn look_label(name: &str) -> String {
    match crate::model::BUILTIN_LOOK_NAMES.iter().find(|b| **b == name) {
        Some(b) => t(b).to_string(),
        None => name.to_string(),
    }
}

/// "Desktop": icons, hotkeys, fade, snapping, look and typing.
fn settings_desktop(ui: &mut egui::Ui, s: &mut crate::model::Settings, view: &SettingsView, out: &mut SettingsOut) {
    use ui_kit::*;
    let mut dirty = false;
    let mut icons_changed = false;
    let mut shortcut_ext_changed = false;
    let plain_boxes = &view.plain_boxes;
    let (has_auto, used_box) = (view.has_auto, view.used_box);
    let label = |text: &'static str| t(text).trim_end_matches(':');
    section(ui, |ui| {
    if !crate::store::is_packaged() {
        dirty |= toggle_row(
            ui,
            Some('\u{E710}'),
            t("Add \"DesktopShepherd\" to the desktop's right-click menu (new box or widget where you click)"),
            Some(t("On Windows 11 it is under \"Show more options\". Or press Ctrl+Alt+B anywhere and drag a rectangle.")),
            &mut s.desktop_menu,
        );
    }
    if toggle_row(ui, Some('\u{ED1A}'), t("Hide Windows' own desktop icons (the boxes show them)"), Some(t("They always come back when DesktopShepherd closes, even after a crash.")), &mut s.hide_desktop_icons) {
        dirty = true;
        icons_changed = true;
    }
    if toggle_row(ui, Some('\u{E8A5}'), t("Hide \".lnk\" on shortcuts, even when other file extensions show"), Some(t("File extensions follow File Explorer (View > Show > File name extensions).")), &mut s.hide_shortcut_ext) {
        dirty = true;
        shortcut_ext_changed = true;
    }
    if toggle_row(
        ui,
        Some('\u{E896}'),
        t("Remember icon pictures between starts (they show at once after a restart)"),
        Some(t("Pictures of about 1 MB are kept in the program's data folder; icons are still re-checked in the background.")),
        &mut s.icon_cache,
    ) {
        dirty = true;
        crate::icons::set_disk_cache(s.icon_cache);
    }
    if s.hide_desktop_icons && !plain_boxes.is_empty() {
        let hint = if has_auto {
            t("Your auto-sort box collects every desktop item that is in no other box.")
        } else {
            t("Files that land on the desktop outside any box (downloads, new shortcuts) are put here, so none are hidden.")
        };
        row(ui, Some('\u{E838}'), t("New desktop items go to"), Some(hint), |ui| {
            let name_of = |id: Option<u64>| plain_boxes.iter().find(|(i, _)| Some(*i) == id).map(|(_, n)| n.clone()).unwrap_or_default();
            let current = if has_auto {
                t("the auto-sort box").to_string()
            } else if s.default_box.is_none() {
                tf("the first box made ({})", &[&name_of(used_box)])
            } else {
                name_of(used_box)
            };
            ui.add_enabled_ui(!has_auto, |ui| {
                egui::ComboBox::from_id_salt("default-box").selected_text(current).width(ui_kit::COMBO_W).show_ui(ui, |ui| {
                    dirty |= ui.selectable_value(&mut s.default_box, None, t("The first box made")).changed();
                    for (id, name) in plain_boxes {
                        dirty |= ui.selectable_value(&mut s.default_box, Some(*id), name.as_str()).changed();
                    }
                });
            });
        });
    }
    });
    group_heading(ui, t("Boxes"));
    section(ui, |ui| {
    dirty |= toggle_row(ui, Some('\u{E769}'), t("Pause while a full-screen app or game is running (no redraws, shortcuts free for the game)"), None, &mut s.pause_fullscreen);
    dirty |= toggle_row(ui, Some('\u{E70D}'), t("Open rolled-up boxes while the mouse is over them"), None, &mut s.expand_on_hover);
    dirty |= toggle_row(ui, Some('\u{E706}'), t("Fade boxes while the mouse is away"), None, &mut s.fade_idle);
    if s.fade_idle {
        detail_row(ui, t("Fade strength and delay"), |ui| {
            dirty |= ui.add(egui::DragValue::new(&mut s.fade_delay).range(1..=60).suffix(" s")).changed();
            ui.label(t("after"));
            dirty |= ui.add(egui::Slider::new(&mut s.fade_opacity, 5..=90).suffix(" %")).changed();
            ui.label(t("to"));
        });
    }
    dirty |= toggle_row(ui, Some('\u{E7C9}'), t("Snap boxes to each other and to the screen edges"), Some(t("Hold Alt while moving or resizing a box to place it freely.")), &mut s.snap);
    if s.snap {
        detail_row(ui, t("Gap between boxes"), |ui| {
            dirty |= ui.add(egui::DragValue::new(&mut s.snap_gap).range(0.0..=40.0).speed(0.5).suffix(" pt")).changed();
        });
    }
    dirty |= toggle_row(ui, Some('\u{E80A}'), t("Also snap to a grid"), None, &mut s.snap_grid);
    if s.snap_grid {
        detail_row(ui, t("Grid size"), |ui| {
            dirty |= ui.add(egui::DragValue::new(&mut s.grid_size).range(4.0..=200.0).speed(1.0).suffix(" pt")).changed();
        });
    }
    note(ui, t("Frosted glass: set each box's blur in its menu (Personalize > Blur)."), false);
    });
    group_heading(ui, t("Search and shortcuts"));
    section(ui, |ui| {
    dirty |= toggle_row(ui, Some('\u{E721}'), t("Quick search also finds programs (from the Start menu)"), None, &mut s.search_apps);
    dirty |= toggle_row(ui, Some('\u{E713}'), t("Quick search also finds Windows settings"), None, &mut s.search_settings);
    #[cfg(windows)]
    {
        dirty |= super::shortcuts_ui::shortcut_rows(ui, s, [view.hotkey_ok, view.hide_hotkey_ok, view.reveal_hotkey_ok]);
        let typing = [t("Does nothing"), t("Jumps to the icon that starts with it"), t("Starts a quick search")];
        let mut at = (s.desktop_typing as usize).min(2);
        if choice_row(ui, Some('\u{E765}'), label("Typing on the desktop:"), Some(t("Click an empty part of the desktop, then type: the same letter again goes to the next match, Enter opens it.")), &typing, &mut at) {
            s.desktop_typing = at as u8;
            dirty = true;
        }
        super::shortcuts_ui::box_shortcut_rows(ui, &view.box_keys);
    }
    });
    out.dirty |= dirty;
    out.icons_changed |= icons_changed;
    out.shortcut_ext_changed |= shortcut_ext_changed;
}

/// "Monitors": virtual desktops, monitor setups, how boxes bind to monitors.
fn settings_monitors(ui: &mut egui::Ui, s: &mut crate::model::Settings, view: &SettingsView, out: &mut SettingsOut) {
    use ui_kit::*;
    let mut dirty = false;
    section(ui, |ui| {
    dirty |= toggle_row(ui, Some('\u{E7F4}'), t("Each Windows virtual desktop shows its own page of boxes (desktop 1 = page 1, desktop 2 = page 2…)"), None, &mut s.link_vdesks);
    dirty |= toggle_row(ui, Some('\u{E7F4}'), t("Remember box positions for each monitor setup (e.g. laptop alone / docked)"), None, &mut s.per_setup);
    if s.per_setup {
        let mut forget = None;
        for key in view.setups.iter() {
            let here = *key == view.current_setup;
            row(ui, None, &format!("{}{key}", if here { "● " } else { "" }), None, |ui| {
                if !here && ui.button(t("Forget")).clicked() {
                    forget = Some(key.clone());
                }
            });
        }
        if let Some(k) = forget {
            out.forget_setup = Some(k);
        }
    }
    });
    let before = s.monitor_mode;
    group_heading(ui, t("Bind each box to:"));
    section(ui, |ui| {
    if radio_row(ui, Some('\u{E7F4}'), t("The monitor's role (main, second…): when the roles change, the boxes move with them"), None, s.monitor_mode == crate::model::MonitorMode::Role) {
        s.monitor_mode = crate::model::MonitorMode::Role;
    }
    if radio_row(ui, Some('\u{E7F4}'), t("The monitor itself: boxes always stay on the monitor where they were created or moved"), None, s.monitor_mode == crate::model::MonitorMode::Fixed) {
        s.monitor_mode = crate::model::MonitorMode::Fixed;
    }
    note(ui, t("Moving a box to another monitor binds it there. Settings > Layout shows each monitor."), false);
    for (i, m) in view.monitors.iter().enumerate() {
        let role = match i {
            0 => t("Main monitor").to_string(),
            1 => t("Second monitor").to_string(),
            n => tf("Monitor {}", &[&(n + 1)]),
        };
        let count = view
            .fence_monitors
            .iter()
            .filter(|(role_i, name)| match s.monitor_mode {
                crate::model::MonitorMode::Role => *role_i == i,
                crate::model::MonitorMode::Fixed => *name == m.name,
            })
            .count();
        note(ui, &tf("{}: {} × {} ({}) — {} box(es)", &[&role, &m.rect.width().round(), &m.rect.height().round(), &m.name.trim_start_matches("\\\\.\\"), &count]), false);
    }
    });
    let monitors_changed = s.monitor_mode != before;
    dirty |= monitors_changed;
    out.dirty |= dirty;
    out.monitors_changed |= monitors_changed;
}

/// "Auto-sort tabs": the default tab rules.
fn settings_auto_tabs(ui: &mut egui::Ui, s: &mut crate::model::Settings, view: &SettingsView, out: &mut SettingsOut) {
    let mut dirty = false;
    ui.label(
        egui::RichText::new(t("These are the default sorting rules of auto-sort boxes (a box can have its own in Personalize). Each rule makes a tab: it collects items by file type, name pattern (* and ?) and/or how recently they changed; the first matching rule wins. Click a rule to change it; drag it or use the arrows to change the order. Folders and everything else get their own tabs."))
            .color(crate::theme::faint())
            .size(12.0),
    );
    dirty |= rules_editor(ui, "cats", &mut s.categories, &view.rule_items, false);
    ui.horizontal(|ui| {
        if ui.button(t("Add sorting rule")).clicked() {
            s.categories.push(crate::model::CategoryRule { name: t("New tab").into(), ..Default::default() });
            dirty = true;
        }
        if ui.button(t("Reset to defaults")).clicked() {
            s.categories = crate::model::default_categories();
            dirty = true;
        }
    });
    out.dirty |= dirty;
}

/// "Computer": start with Windows, priority.
fn settings_computer(ui: &mut egui::Ui, s: &mut crate::model::Settings, view: &SettingsView, out: &mut SettingsOut) {
    use ui_kit::*;
    let mut dirty = false;
    section(ui, |ui| {
    if toggle_row(ui, Some('\u{E7E8}'), t("Start DesktopShepherd when Windows starts"), None, &mut s.start_with_windows) {
        if view.persist {
            desktop::set_start_with_windows(s.start_with_windows);
        }
        dirty = true;
    }
    if toggle_row(ui, Some('\u{E713}'), t("Run at low priority (never slows other programs)"), None, &mut s.low_priority) {
        if view.persist {
            desktop::set_low_priority(s.low_priority);
        }
        dirty = true;
    }
    note(ui, t("New, renamed and removed desktop files show up as soon as Windows reports them."), false);
    });
    out.dirty |= dirty;
}

/// "Sync": OneDrive.
fn settings_sync(ui: &mut egui::Ui, s: &mut crate::model::Settings, _view: &SettingsView, out: &mut SettingsOut) {
    use ui_kit::*;
    let mut dirty = false;
    group_heading(ui, t("Sync"));
    search_group(ui, t("Sync"));
    section(ui, |ui| match storage::sync_path() {
        Some(p) => {
            if toggle_row(ui, Some('\u{E753}'), t("Keep my boxes and settings in OneDrive (shared between my PCs)"), None, &mut s.sync_onedrive) {
                dirty = true;
                if !s.sync_onedrive {
                    out.reset_sync_seen = true;
                }
            }
            note(ui, &tf("File: {}. Changes from another PC are loaded within half a minute; your layout is backed up first.", &[&p.display()]), false);
        }
        None => {
            row(ui, Some('\u{E753}'), t("OneDrive isn't set up on this PC."), None, |_| {});
        }
    });
    search_group(ui, "");
    out.dirty |= dirty;
}

/// "Updates".
fn settings_updates(ui: &mut egui::Ui, s: &mut crate::model::Settings, _view: &SettingsView, out: &mut SettingsOut) {
    use ui_kit::*;
    let mut dirty = false;
    group_heading(ui, t("Updates"));
    section(ui, |ui| {
        let version = tf("This is version {}.", &[&env!("CARGO_PKG_VERSION")]);
        if crate::store::is_packaged() {
            // The Store edition: the Microsoft Store keeps it up to date.
            row(ui, Some('\u{E895}'), &version, Some(t("Updates come through the Microsoft Store.")), |_| {});
        } else {
            let (newer, err, busy, note_text) = crate::update::status();
            row(ui, Some('\u{E895}'), &version, None, |ui| {
                if busy {
                    ui.label(egui::RichText::new(t("Checking…")).color(crate::theme::faint()));
                } else if ui.button(t("Check now")).clicked() {
                    crate::update::check(Duration::ZERO, true);
                }
            });
            dirty |= toggle_row(ui, Some('\u{E895}'), t("Look for new versions automatically (once a day)"), None, &mut s.check_updates);
            if let Some(rel) = newer {
                row(ui, Some('\u{E896}'), &tf("Version {} is available.", &[&rel.version]), None, |ui| {
                    if ui.button(t("Update now")).clicked() {
                        crate::update::install(rel.clone());
                    }
                });
            } else if let Some(e) = err {
                note(ui, &e, true);
            } else if !busy && crate::update::checked() {
                note(ui, t("You have the newest version."), false);
            }
            if let Some(n) = note_text {
                note(ui, &n, false);
            }
        }
    });
    out.dirty |= dirty;
}

/// "Saved layouts", data folder, quit.
fn settings_backups(ui: &mut egui::Ui, _s: &mut crate::model::Settings, view: &SettingsView, out: &mut SettingsOut) {
    use ui_kit::*;
    group_heading(ui, t("Saved layouts"));
    let mut restore = None;
    section(ui, |ui| {
        note(ui, t("A copy of your layout is kept each time DesktopShepherd starts (the last 10)."), false);
        for b in view.backups.iter().rev().filter(|b| !storage::is_snapshot(b)).take(10) {
            let name = b.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            row(ui, None, &name, None, |ui| {
                if view.persist && ui.button(t("Restore")).clicked() {
                    restore = Some(b.clone());
                }
            });
        }
    });
    if view.persist {
        group_heading(ui, t("Named snapshots"));
        let mut delete = None;
        section(ui, |ui| {
            note(ui, t("Save the layout under a name (for example \"Work\") and come back to it any time."), false);
            for b in view.backups.iter().filter(|b| storage::is_snapshot(b)) {
                row(ui, None, &storage::snapshot_name(b), None, |ui| {
                    if ui.button(t("Remove")).clicked() {
                        delete = Some(b.clone());
                    }
                    if ui.button(t("Restore")).clicked() {
                        restore = Some(b.clone());
                    }
                });
            }
            let id = egui::Id::new("snapshot-name");
            let mut name: String = ui.data_mut(|d| d.get_temp(id).unwrap_or_default());
            row(ui, None, t("Save the layout now"), None, |ui| {
                if ui.add_enabled(!name.trim().is_empty(), egui::Button::new(t("Save snapshot"))).clicked() {
                    out.save_snapshot = Some(std::mem::take(&mut name));
                }
                let h = ui.spacing().interact_size.y.max(32.0); // as tall as the button beside it
                ui.add_sized([180.0, h], egui::TextEdit::singleline(&mut name).vertical_align(egui::Align::Center).hint_text(t("snapshot name")));
            });
            ui.data_mut(|d| d.insert_temp(id, name));
        });
        out.delete_snapshot = delete;
    }
    group_heading(ui, t("Program"));
    section(ui, |ui| {
        row(ui, Some('\u{E838}'), t("Open data folder"), Some(&tf("{} desktop items", &[&view.items_len])), |ui| {
            if ui.button(t("Open")).clicked() {
                desktop::open_folder(&storage::data_dir());
            }
        });
        if view.persist {
            row(ui, Some('\u{E7E8}'), t("Quit DesktopShepherd"), None, |ui| {
                if ui.button(t("Quit")).clicked() {
                    out.quit = true;
                }
            });
        }
    });
    out.restore = restore;
}

/// Drag payload of one tab-rule row (which rule, and which editor it belongs to).
struct RuleDrag(usize, egui::Id);

/// One height for every control of a rule: fields, numbers, drop-downs and buttons.
fn same_height(ui: &mut egui::Ui) {
    ui.spacing_mut().interact_size.y = 26.0;
    ui.spacing_mut().button_padding.y = 2.0; // the app's usual padding makes buttons taller than the fields
}

/// The words of a rule's one line, like a sentence: only the conditions that are set, then the
/// tab's own order. At most `max_types` file types are listed before "…".
fn rule_sentence(r: &crate::model::CategoryRule, max_types: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !r.exts.is_empty() {
        let mut types = r.exts.iter().take(max_types).map(String::as_str).collect::<Vec<_>>().join(", ");
        if r.exts.len() > max_types {
            types.push_str(", …");
        }
        parts.push(types);
    }
    if !r.pattern.trim().is_empty() {
        parts.push(tf("named {}", &[&r.pattern.trim()]));
    }
    match r.days {
        0 => {}
        1 => parts.push(t("newer than 1 day").to_string()),
        n => parts.push(tf("newer than {} days", &[&n])),
    }
    match (r.min_mb, r.max_mb) {
        (0, 0) => {}
        (min, 0) => parts.push(tf("bigger than {} MB", &[&min])),
        (0, max) => parts.push(tf("smaller than {} MB", &[&max])),
        (min, max) => parts.push(tf("{} to {} MB", &[&min, &max])),
    }
    match r.kind {
        1 => parts.push(t("files only").to_string()),
        2 => parts.push(t("folders only").to_string()),
        _ => {}
    }
    if !r.target.trim().is_empty() {
        parts.push(tf("shortcut to {}", &[&r.target.trim()]));
    }
    if parts.is_empty() {
        parts.push(t("no conditions yet, takes nothing").to_string());
    }
    if (1..=4).contains(&r.sort) {
        let mut order = format!("{}: {}", t("sort by"), sort_names()[r.sort as usize]);
        if r.sort_reverse {
            order.push_str(", ");
            order.push_str(sort_directions(r.sort)[1]);
        }
        parts.push(order);
    }
    parts.join(" · ")
}

fn sort_names() -> [&'static str; 5] {
    [t("like the box"), t("Name"), t("Date modified"), t("Size"), t("Type")]
}

/// The two ways round of a tab order (`sort` 1..=4), the usual one first.
fn sort_directions(sort: u8) -> [&'static str; 2] {
    match sort {
        2 => [t("Newest first"), t("Oldest first")],
        3 => [t("Biggest first"), t("Smallest first")],
        _ => [t("A to Z"), t("Z to A")],
    }
}

/// Where the rule at `at` is after the rule at `from` was moved to `to`.
fn index_after_move(at: usize, from: usize, to: usize) -> usize {
    if at == from {
        to
    } else if from < at && at <= to {
        at - 1
    } else if to <= at && at < from {
        at + 1
    } else {
        at
    }
}

/// The controls of one opened rule. Returns true when anything changed.
fn rule_fields(ui: &mut egui::Ui, id: egui::Id, r: &mut crate::model::CategoryRule) -> bool {
    let mut dirty = false;
    let labels = [t("Name"), t("file types"), t("name pattern"), t("changed in last"), t("size from"), t("applies to"), t("shortcut points to"), t("sort by")];
    // Fields take what the labels leave, so nothing is cut off in a narrow window.
    let font = egui::TextStyle::Body.resolve(ui.style());
    let label_w = labels.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), crate::theme::text()).size().x).fold(0.0, f32::max);
    let w = (ui.available_width() - label_w - 24.0).clamp(100.0, 280.0);
    let field = |ui: &mut egui::Ui, value: &mut String, hint: &str| ui.add_sized([w, 26.0], egui::TextEdit::singleline(value).vertical_align(egui::Align::Center).hint_text(hint)).changed();
    egui::Grid::new(id.with("fields")).num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
        same_height(ui);
        ui.label(labels[0]);
        dirty |= field(ui, &mut r.name, "");
        ui.end_row();
        ui.label(labels[1]);
        let mut exts = r.exts.join(", ");
        // While typing, the text is kept as typed (a trailing comma would vanish otherwise).
        let typed = id.with("types");
        if let Some(t) = ui.data(|d| d.get_temp::<String>(typed)) {
            if parse_types(&t) == r.exts {
                exts = t;
            }
        }
        if field(ui, &mut exts, t("types: zip, rar, 7z")) {
            r.exts = parse_types(&exts);
            ui.data_mut(|d| d.insert_temp(typed, exts.clone()));
            dirty = true;
        }
        ui.end_row();
        ui.label(labels[2]);
        dirty |= field(ui, &mut r.pattern, t("name: *invoice*"));
        ui.end_row();
        ui.label(labels[3]);
        dirty |= ui.add(egui::DragValue::new(&mut r.days).range(0..=3650).suffix(t(" days"))).on_hover_text(t("0 = any age")).changed();
        ui.end_row();
        ui.label(labels[4]);
        ui.horizontal(|ui| {
            dirty |= ui.add(egui::DragValue::new(&mut r.min_mb).range(0..=1_000_000).suffix(" MB")).on_hover_text(t("0 = no limit")).changed();
            ui.label(t("to"));
            dirty |= ui.add(egui::DragValue::new(&mut r.max_mb).range(0..=1_000_000).suffix(" MB")).on_hover_text(t("0 = no limit")).changed();
        });
        ui.end_row();
        ui.label(labels[5]);
        let kinds = [t("files and folders"), t("files only"), t("folders only")];
        let mut kind = (r.kind as usize).min(2);
        egui::ComboBox::from_id_salt(id.with("kind")).width(w.min(180.0)).selected_text(kinds[kind]).show_ui(ui, |ui| {
            for (k, n) in kinds.iter().enumerate() {
                if ui.selectable_value(&mut kind, k, *n).changed() {
                    r.kind = k as u8;
                    dirty = true;
                }
            }
        });
        ui.end_row();
        ui.label(labels[6]);
        dirty |= ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut r.target).vertical_align(egui::Align::Center).hint_text(t("e.g. steamapps"))).on_hover_text(t("Part of the path the shortcut opens, or a pattern with * and ?")).changed();
        ui.end_row();
        ui.label(labels[7]);
        let sorts = sort_names();
        let mut sort = (r.sort as usize).min(4);
        egui::ComboBox::from_id_salt(id.with("sort")).width(w.min(180.0)).selected_text(sorts[sort]).show_ui(ui, |ui| {
            for (k, n) in sorts.iter().enumerate() {
                if ui.selectable_value(&mut sort, k, *n).changed() {
                    r.sort = k as u8;
                    dirty = true;
                }
            }
        });
        ui.end_row();
        if (1..=4).contains(&r.sort) {
            ui.label("");
            let dirs = sort_directions(r.sort);
            let mut rev = r.sort_reverse as usize;
            egui::ComboBox::from_id_salt(id.with("sortdir")).width(w.min(180.0)).selected_text(dirs[rev]).show_ui(ui, |ui| {
                for (k, n) in dirs.iter().enumerate() {
                    if ui.selectable_value(&mut rev, k, *n).changed() {
                        r.sort_reverse = k == 1;
                        dirty = true;
                    }
                }
            });
            ui.end_row();
        }
    });
    dirty
}

/// "jpg, .PNG; gif" as the list of types a rule keeps.
fn parse_types(text: &str) -> Vec<String> {
    text.split([',', ' ', ';']).map(|e| e.trim().trim_start_matches('.').to_lowercase()).filter(|e| !e.is_empty()).collect()
}

/// The list of sorting rules: one line per rule that reads like a sentence, with a drag handle,
/// up / down and remove; a click opens its controls below (one at a time). Returns true when
/// anything changed. `items`: the desktop items these rules would sort now, to show how many
/// each takes (with the first names on hover).
pub(super) fn rules_editor(ui: &mut egui::Ui, salt: &str, rules: &mut Vec<crate::model::CategoryRule>, items: &[&DeskItem], each: bool) -> bool {
    let mut dirty = false;
    let mut remove = None;
    let mut moved: Option<(usize, usize)> = None;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let preview = if each { crate::model::rule_preview_each(rules, items.iter().copied(), now) } else { crate::model::rule_preview(rules, items.iter().copied(), now) };
    let editor_id = egui::Id::new(("rules-editor", salt));
    let (open_id, confirm_id, len_id) = (editor_id.with("open"), editor_id.with("confirm"), editor_id.with("len"));
    let mut open: Option<usize> = ui.data(|d| d.get_temp(open_id));
    let mut confirm: Option<usize> = ui.data(|d| d.get_temp(confirm_id));
    // A rule just added (the button is the caller's) opens at once.
    let before: Option<usize> = ui.data(|d| d.get_temp(len_id));
    if before.is_some_and(|n| n + 1 == rules.len()) && rules.last().is_some_and(|r| r.name == t("New tab")) {
        open = Some(rules.len() - 1);
        confirm = None;
    }
    let count = rules.len();
    let mut rects: Vec<egui::Rect> = Vec::with_capacity(count);
    for (i, r) in rules.iter_mut().enumerate() {
        let (line, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
        let is_open = open == Some(i);
        let fill = if resp.hovered() { crate::theme::hover() } else { crate::theme::card() };
        ui.painter().rect_filled(line, egui::CornerRadius::same(7), fill);
        let handle = egui::Rect::from_min_size(line.min + egui::vec2(4.0, 4.0), egui::vec2(18.0, 26.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(handle));
        child
            .dnd_drag_source(editor_id.with(i), RuleDrag(i, editor_id), |ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 26.0), egui::Sense::hover());
                let c = crate::theme::soft();
                for k in 0..3 {
                    let y = rect.center().y + (k as f32 - 1.0) * 4.0;
                    ui.painter().line_segment([egui::pos2(rect.left() + 3.0, y), egui::pos2(rect.right() - 3.0, y)], egui::Stroke::new(1.5_f32, c));
                }
            })
            .response
            .on_hover_text(t("Drag to change the order"));
        // Up, down and remove at the right, then the live count.
        let right = egui::Rect::from_min_max(egui::pos2(line.center().x, line.top()), line.right_bottom() - egui::vec2(4.0, 0.0));
        let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)));
        same_height(&mut buttons);
        buttons.spacing_mut().item_spacing.x = 4.0;
        buttons.spacing_mut().button_padding.x = 6.0;
        let sure = confirm == Some(i);
        let text = if sure { t("Really?").to_string() } else { icon::DELETE.to_string() };
        if buttons.button(text).on_hover_text(t("Remove")).clicked() {
            if sure {
                remove = Some(i);
            } else {
                confirm = Some(i);
            }
        }
        if buttons.add_enabled(i + 1 < count, egui::Button::new(icon::DOWN.to_string())).on_hover_text(t("Move down")).clicked() {
            moved = Some((i, i + 1));
        }
        if buttons.add_enabled(i > 0, egui::Button::new(icon::UP.to_string())).on_hover_text(t("Move up")).clicked() {
            moved = Some((i, i - 1));
        }
        let hit = preview.get(i).map(|p| {
            let text = match p.count {
                0 => t("Takes nothing now").to_string(),
                1 => t("Takes 1 item now").to_string(),
                n => tf("Takes {} items now", &[&n]),
            };
            let tip = if p.sample.is_empty() { text.clone() } else { format!("{text}\n{}{}", p.sample.join("\n"), if p.count > p.sample.len() { "\n…" } else { "" }) };
            buttons.label(egui::RichText::new(p.count.to_string()).size(11.5).color(crate::theme::faint())).on_hover_text(tip);
            text
        });
        // Name, then the sentence, in the room that is left; both end in "…" when too long.
        let (x0, x1) = (line.left() + 28.0, buttons.min_rect().left() - 8.0);
        let one_line = |text: String, size: f32, color: Color32, width: f32| {
            let mut job = egui::text::LayoutJob::simple(text, FontId::proportional(size), color, width.max(1.0));
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            job.wrap.overflow_character = Some('…');
            ui.painter().layout_job(job)
        };
        let room = (x1 - x0).max(0.0);
        let name = one_line(r.name.clone(), 14.0, crate::theme::strong(), (room * 0.45).max(60.0).min(room));
        let rest = room - name.size().x - 10.0;
        let name_w = name.size().x;
        ui.painter().galley(egui::pos2(x0, line.center().y - name.size().y / 2.0), name, crate::theme::strong());
        if rest > 24.0 {
            let words = one_line(rule_sentence(r, 6), 12.5, crate::theme::soft(), rest);
            ui.painter().galley(egui::pos2(x0 + name_w + 10.0, line.center().y - words.size().y / 2.0), words, crate::theme::soft());
        }
        let resp = resp.on_hover_ui(|ui| {
            ui.label(format!("{}: {}", r.name, rule_sentence(r, usize::MAX)));
        });
        if resp.clicked() {
            open = if is_open { None } else { Some(i) };
            confirm = None;
        }
        let mut whole = line;
        if open == Some(i) {
            let shown = egui::Frame::new().fill(crate::theme::card()).corner_radius(egui::CornerRadius::same(7)).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                dirty |= rule_fields(ui, editor_id.with(("rule", i)), r);
                if let Some(text) = &hit {
                    ui.label(egui::RichText::new(text).size(11.5).color(crate::theme::faint()));
                }
            });
            whole = whole.union(shown.response.rect);
        }
        rects.push(whole);
        ui.add_space(2.0);
    }
    // Drag and drop: where would the rule go, show a line there, move it on release.
    let ctx = ui.ctx().clone();
    if let (Some(p), Some(pos)) = (egui::DragAndDrop::payload::<RuleDrag>(&ctx), ctx.pointer_interact_pos()) {
        if p.1 == editor_id && !rects.is_empty() {
            let area = rects.iter().skip(1).fold(rects[0], |a, r| a.union(*r)).expand2(egui::vec2(60.0, 24.0));
            if area.contains(pos) {
                let at = rects.iter().filter(|r| r.center().y < pos.y).count();
                let (x0, x1) = (rects[0].left(), rects[0].right().max(rects[rects.len() - 1].right()));
                let y = if at < rects.len() { rects[at].top() - 3.0 } else { rects[rects.len() - 1].bottom() + 3.0 };
                ui.painter().line_segment([egui::pos2(x0, y), egui::pos2(x1, y)], egui::Stroke::new(2.0_f32, ui.visuals().selection.stroke.color));
                if ctx.input(|i| i.pointer.any_released()) {
                    moved = Some((p.0, if at > p.0 { at - 1 } else { at }));
                    egui::DragAndDrop::clear_payload(&ctx);
                }
            }
        }
    }
    if let Some((from, to)) = moved {
        if crate::model::move_item(rules, from, to) {
            open = open.map(|o| index_after_move(o, from, to));
            confirm = None;
            dirty = true;
        }
    }
    if let Some(i) = remove {
        rules.remove(i);
        open = open.filter(|o| *o != i).map(|o| if o > i { o - 1 } else { o });
        confirm = None;
        dirty = true;
    }
    ui.data_mut(|d| {
        match open {
            Some(v) => d.insert_temp(open_id, v),
            None => d.remove::<usize>(open_id),
        }
        match confirm {
            Some(v) => d.insert_temp(confirm_id, v),
            None => d.remove::<usize>(confirm_id),
        }
        d.insert_temp(len_id, rules.len());
    });
    dirty
}

#[cfg(test)]
mod rule_line_tests {
    use super::*;
    use crate::model::CategoryRule;

    #[test]
    fn a_rule_reads_like_a_sentence() {
        let r = CategoryRule { exts: vec!["jpg".into(), "png".into(), "gif".into()], days: 7, min_mb: 10, ..Default::default() };
        assert_eq!(rule_sentence(&r, 6), "jpg, png, gif · newer than 7 days · bigger than 10 MB");
        assert_eq!(rule_sentence(&r, 2), "jpg, png, … · newer than 7 days · bigger than 10 MB");
        let r = CategoryRule { pattern: "*invoice*".into(), days: 1, min_mb: 1, max_mb: 5, kind: 2, target: "games".into(), ..Default::default() };
        assert_eq!(rule_sentence(&r, 6), "named *invoice* · newer than 1 day · 1 to 5 MB · folders only · shortcut to games");
        let r = CategoryRule { sort: 2, sort_reverse: true, ..Default::default() };
        assert_eq!(rule_sentence(&r, 6), "no conditions yet, takes nothing · sort by: Date modified, Oldest first");
    }

    #[test]
    fn the_open_rule_follows_a_move() {
        let mut v = vec![0, 1, 2, 3];
        for (from, to) in [(0, 3), (3, 0), (1, 2), (2, 1)] {
            for at in 0..4 {
                let was = v[at];
                let mut after = v.clone();
                let x = after.remove(from);
                after.insert(to, x);
                assert_eq!(after[index_after_move(at, from, to)], was);
            }
            v = vec![0, 1, 2, 3];
        }
    }

    #[test]
    fn typed_types_are_tidied() {
        assert_eq!(parse_types(" .JPG, png;gif ,"), vec!["jpg", "png", "gif"]);
    }
}
