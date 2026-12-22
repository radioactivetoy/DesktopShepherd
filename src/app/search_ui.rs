use super::*;

/// A quick-search answer kept between frames (see `DeskApp::search_cache`).
pub(super) struct SearchCache {
    key: u64,
    results: Arc<Vec<DeskItem>>,
    homes: Arc<HashMap<String, String>>,
    app_paths: Arc<HashSet<String>>,
}


/// The quick-search window's state while it is open.
#[derive(Default)]
pub(super) struct SearchState {
    pub(super) query: String,
    /// Highlighted result (arrow keys / mouse).
    pub(super) sel: usize,
    /// The window had the keyboard focus once (losing it then closes the window).
    pub(super) was_focused: bool,
    /// Measured height of the contents, in points.
    pub(super) height: f32,
}

/// Lays `job` out as one line that ends in "…" when it is wider than `width`.
fn one_line(p: &egui::Painter, mut job: egui::text::LayoutJob, width: f32) -> Arc<egui::Galley> {
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    job.break_on_newline = false;
    p.layout_job(job)
}

/// `one_line` for a text in a single style.
pub(super) fn one_line_of(p: &egui::Painter, text: &str, size: f32, color: Color32, width: f32) -> Arc<egui::Galley> {
    one_line(p, egui::text::LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color), width)
}

impl DeskApp {
    /// Quick search: a box at the top of the main monitor; typing filters every desktop item.
    /// Enter opens the highlighted one (and selects it in its box), Ctrl+Enter opens its
    /// folder, arrow keys move, Esc or clicking elsewhere closes.
    #[cfg(windows)]
    pub(super) fn show_search(&mut self, ctx: &egui::Context) {
        let Some(mut s) = self.search.take() else { return };
        if s.height < 60.0 {
            s.height = 120.0;
        }
        let scale = desktop::system_scale();
        let [sw, sh] = desktop::primary_screen_points();
        let w = 600.0_f32.min(sw - 40.0);
        let (x, y) = (((sw - w) / 2.0).max(0.0), (sh * 0.16).max(0.0));
        let rect_px = [(x * scale) as i32, (y * scale) as i32, (w * scale) as i32, (s.height * scale) as i32];
        // Desktop items, and (if turned on) the Start menu's programs.
        let apps = crate::apps::list();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&s.query, self.items_rev, layout_fingerprint(&self.layout).0, Arc::as_ptr(&apps) as usize, apps.len(), self.layout.settings.search_apps, self.layout.settings.search_settings, crate::i18n::lang() as u8).hash(&mut h);
            h.finish()
        };
        if self.search_cache.as_ref().map(|c| c.key) != Some(key) {
            let settings = if self.layout.settings.search_settings { crate::settings_links::items() } else { Vec::new() };
            let pool = crate::apps::search_pool(self.items.values(), &apps, self.layout.settings.search_apps, &settings);
            let results: Vec<DeskItem> = crate::search::rank(pool, &s.query, 12).into_iter().cloned().collect();
            let app_paths: HashSet<String> = apps.iter().map(|a| a.path.to_lowercase()).collect();
            self.search_cache = Some(SearchCache { key, results: Arc::new(results), homes: Arc::new(self.item_homes()), app_paths: Arc::new(app_paths) });
        }
        let (results_arc, homes, app_paths) = match &self.search_cache {
            Some(c) => (c.results.clone(), c.homes.clone(), c.app_paths.clone()),
            None => (Arc::new(Vec::new()), Arc::new(HashMap::new()), Arc::new(HashSet::new())),
        };
        let results: &Vec<DeskItem> = &results_arc;
        let other = self.layout.fences.iter().find(|f| f.auto_sort).map(|f| f.name.clone()).unwrap_or_else(|| t("Desktop").into());
        if s.sel >= results.len() {
            s.sel = results.len().saturating_sub(1);
        }
        let mut close = false;
        let mut open: Option<(String, bool)> = None;
        let mut measured = s.height;
        let force = self.panel_force;
        if let Some(mut hosts) = self.hosts.take() {
            let icons = &mut self.icons;
            hosts.panel(SEARCH_PANEL, crate::host::PanelKind::Menu, "DesktopShepherd search", rect_px, true, force, |pctx| {
                match pctx.input(|i| i.viewport().focused) {
                    Some(true) => s.was_focused = true,
                    Some(false) if s.was_focused => close = true,
                    _ => {}
                }
                // Keys first (the text field would swallow some of them).
                let (esc, up, down, enter, ctrl) = pctx.input(|i| {
                    (
                        i.key_pressed(egui::Key::Escape) || i.viewport().close_requested(),
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::ArrowDown),
                        i.key_pressed(egui::Key::Enter),
                        i.modifiers.ctrl,
                    )
                });
                if esc {
                    close = true;
                }
                if down && !results.is_empty() {
                    s.sel = (s.sel + 1).min(results.len() - 1);
                }
                if up {
                    s.sel = s.sel.saturating_sub(1);
                }
                if enter {
                    if let Some(it) = results.get(s.sel) {
                        open = Some((it.path.clone(), ctrl));
                    }
                }
                let ppp = pctx.pixels_per_point();
                let frame = egui::Frame::new()
                    .fill(crate::theme::card())
                    .stroke(egui::Stroke::new(1.0_f32, crate::theme::line()))
                    .inner_margin(egui::Margin::same(10));
                egui::CentralPanel::default().frame(frame).show(pctx, |ui| {
                    let top = ui.cursor().min.y;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(icon::SEARCH.to_string()).size(18.0).color(crate::theme::soft()));
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut s.query)
                                .hint_text(t("Search the desktop…"))
                                .font(FontId::proportional(18.0))
                                .frame(false)
                                .desired_width(f32::INFINITY),
                        );
                        if !te.has_focus() && !close && open.is_none() {
                            te.request_focus();
                        }
                        if te.changed() {
                            s.sel = 0;
                        }
                    });
                    ui.add_space(6.0);
                    if s.query.trim().is_empty() {
                        ui.label(egui::RichText::new(t("Type part of a name. Enter opens, Ctrl+Enter opens its folder, Esc closes.")).size(12.5).color(crate::theme::faint()));
                    } else if results.is_empty() {
                        ui.label(egui::RichText::new(t("Nothing on the desktop matches.")).size(13.0).color(crate::theme::faint()));
                    }
                    for (i, it) in results.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                        if resp.hovered() && ui.input(|inp| inp.pointer.delta() != Vec2::ZERO) {
                            s.sel = i;
                        }
                        let p = ui.painter();
                        if i == s.sel {
                            p.rect_filled(rect, egui::CornerRadius::same(5), accent().linear_multiply(0.28));
                        }
                        let ir = Rect::from_min_size(Pos2::new(rect.min.x + 6.0, rect.center().y - 11.0), Vec2::splat(22.0));
                        let is_setting = crate::settings_links::is_setting(&it.path);
                        if is_setting {
                            // A settings page has no icon of its own: a gear.
                            p.text(ir.center(), egui::Align2::CENTER_CENTER, icon::SETTINGS.to_string(), FontId::proportional(17.0), crate::theme::soft());
                        } else {
                            match icons.get(&it.path, (22.0 * ppp).round() as u32) {
                                Some(t) => {
                                    p.image(t, ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                                }
                                None => {
                                    p.rect_filled(ir.shrink(3.0), egui::CornerRadius::same(3), crate::theme::disabled());
                                }
                            }
                        }
                        let key = it.path.to_lowercase();
                        let home = homes.get(&key).cloned().unwrap_or_else(|| {
                            if is_setting {
                                t("Windows setting").to_string()
                            } else if app_paths.contains(&key) {
                                t("Program").to_string()
                            } else {
                                other.clone()
                            }
                        });
                        // The text on the right first (a long box name gets at most 40 %), the name in the rest.
                        let right = one_line_of(p, &home, 12.0, crate::theme::faint(), rect.width() * 0.4);
                        let right_x = rect.max.x - 8.0 - right.size().x;
                        let name = one_line_of(p, &it.name, 14.5, crate::theme::text(), right_x - 10.0 - (rect.min.x + 38.0));
                        p.galley(Pos2::new(rect.min.x + 38.0, rect.center().y - name.size().y / 2.0), name, crate::theme::text());
                        p.galley(Pos2::new(right_x, rect.center().y - right.size().y / 2.0), right, crate::theme::faint());
                        if resp.clicked() {
                            open = Some((it.path.clone(), ctrl));
                        }
                    }
                    measured = ui.cursor().min.y - top + 22.0;
                });
            });
            if close || open.is_some() {
                hosts.close_panel(SEARCH_PANEL);
            }
            self.hosts = Some(hosts);
        }
        if let Some((path, folder)) = open {
            if folder {
                desktop::show_in_folder(&path);
            } else {
                desktop::open_item(&path);
                self.actions.push(Act::Opened(path.clone()));
            }
            // Show it in its box too.
            self.ui.selection.clear();
            self.ui.selection.insert(path.to_lowercase());
            self.ui.selected = Some(path);
            self.redraw_all = true;
            close = true;
        }
        let measured = measured.clamp(80.0, 540.0);
        if (measured - s.height).abs() > 1.0 {
            s.height = measured;
            ctx.request_repaint();
        }
        if !close {
            self.search = Some(s);
        }
    }

    /// Type to jump (like the Windows desktop): a letter selects the next icon whose name starts
    /// with it; the same letter again goes on to the next one; letters typed quickly (within a
    /// second) narrow it down ("st" → "Steam"). Looks through the open boxes, top to bottom and
    /// left to right, every tab, and switches to the tab and scrolls the icon into view.
    pub(super) fn type_ahead(&mut self, c: char) {
        let now = Instant::now();
        if self.ta_last.map(|t| now - t > Duration::from_millis(1000)).unwrap_or(true) {
            self.ta_buf.clear();
        }
        self.ta_buf.push(c);
        self.ta_last = Some(now);
        // Every icon in the open boxes, in reading order: (box id, tab, path, name).
        // The same cached list of icons held by plain boxes that the boxes are drawn from.
        let (claimed, _) = self.claimed_and_targets(layout_fingerprint(&self.layout).0);
        let desk = DeskState { items: &self.items, claimed: &claimed, spacing: self.spacing, rules: &self.layout.settings.categories, open_counts: &self.layout.open_counts, rev: 0 };
        // Only boxes you can see: open, on the page shown, not all hidden.
        let (page, hidden) = (self.layout.current_page, self.boxes_hidden);
        let mut boxes: Vec<&Fence> = self.layout.fences.iter().filter(|f| !hidden && f.page == page && !self.away.contains(&f.id) && f.expanded && f.widget.is_none()).collect();
        boxes.sort_by(|a, b| (a.rect[1] as i64, a.rect[0] as i64).cmp(&(b.rect[1] as i64, b.rect[0] as i64)));
        let mut order: Vec<(u64, usize, String, String)> = Vec::new();
        for f in boxes {
            for (ti, (_, items)) in fv::visible_tabs(f, &desk).into_iter().enumerate() {
                for it in items {
                    order.push((f.id, ti, it.path, it.name.to_lowercase()));
                }
            }
        }
        if order.is_empty() {
            return;
        }
        let cur = self.ui.selected.as_ref().and_then(|p| order.iter().position(|o| o.2.eq_ignore_ascii_case(p)));
        // "s", "ss", "sss": next item starting with s. Otherwise: the typed text, from the current one.
        let same = self.ta_buf.chars().all(|x| x == c);
        let (prefix, start) = if same { (c.to_string(), cur.map(|i| i + 1).unwrap_or(0)) } else { (self.ta_buf.clone(), cur.unwrap_or(0)) };
        let n = order.len();
        let Some(i) = (0..n).map(|k| (start + k) % n).find(|&i| order[i].3.starts_with(&prefix)) else { return };
        let (id, tab, path, _) = order[i].clone();
        if let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == id) {
            if f.sel_tab != tab {
                f.sel_tab = tab;
                self.mark_dirty();
            }
        }
        let key = path.to_lowercase();
        self.ui.selection.clear();
        self.ui.selection.insert(key.clone());
        self.ui.selected = Some(path);
        self.ui.scroll_to = Some(key);
        self.redraw_all = true;
    }
}

/// The search box widget: type, and the matching desktop items show underneath; click one or
/// press Enter to open it (arrow keys pick, Esc clears). Uses the same ranking as quick search.
pub(super) fn search_widget(ui: &mut egui::Ui, id: u64, desk: &DeskState, icons: &mut IconCache, actions: &mut Vec<Act>, cache: &mut HashMap<u64, (u64, Arc<Vec<DeskItem>>)>) {
    let qid = egui::Id::new(("search-widget", id));
    let mut q: String = ui.ctx().data(|d| d.get_temp(qid)).unwrap_or_default();
    let mut sel: usize = ui.ctx().data(|d| d.get_temp(qid.with("sel"))).unwrap_or(0);
    // A rounder input, like the other widgets' pills.
    let r = ui
        .scope(|ui| {
            let round = egui::CornerRadius::same(14);
            let w = &mut ui.visuals_mut().widgets;
            w.inactive.corner_radius = round;
            w.hovered.corner_radius = round;
            w.active.corner_radius = round;
            ui.visuals_mut().selection.stroke.width = 1.0;
            ui.add(
                egui::TextEdit::singleline(&mut q)
                    .hint_text(tf("{}  Search the desktop", &[&icon::SEARCH]))
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(14, 7)),
            )
        })
        .inner;
    if r.changed() {
        sel = 0;
    }
    let row_h = 28.0;
    let fits = ((ui.available_height() - 6.0) / row_h).floor().max(1.0) as usize;
    let apps = crate::apps::list();
    // Searched again only when the text, the items or the program list changed.
    let results_arc: Arc<Vec<DeskItem>> = if q.trim().is_empty() {
        cache.remove(&id);
        Arc::new(Vec::new())
    } else {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&q, fits, desk.rev, Arc::as_ptr(&apps) as usize, apps.len(), crate::apps::enabled(), crate::settings_links::enabled(), crate::i18n::lang() as u8).hash(&mut h);
        let key = h.finish();
        match cache.get(&id) {
            Some((k, r)) if *k == key => r.clone(),
            _ => {
                let settings = if crate::settings_links::enabled() { crate::settings_links::items() } else { Vec::new() };
                let r: Arc<Vec<DeskItem>> = Arc::new(crate::search::rank(crate::apps::search_pool(desk.items.values(), &apps, crate::apps::enabled(), &settings), &q, fits).into_iter().cloned().collect());
                cache.insert(id, (key, r.clone()));
                r
            }
        }
    };
    let results: Vec<&DeskItem> = results_arc.iter().collect();
    let (up, down, enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    let mut open: Option<String> = None;
    if r.has_focus() || r.lost_focus() {
        if down && !results.is_empty() {
            sel = (sel + 1).min(results.len() - 1);
        }
        if up {
            sel = sel.saturating_sub(1);
        }
        if esc {
            q.clear();
        }
    }
    if r.lost_focus() && enter {
        open = results.get(sel).map(|it| it.path.clone());
        r.request_focus();
    }
    ui.add_space(6.0);
    if q.trim().is_empty() {
        // Nothing typed yet: what was opened lately (Windows' Recent list), else a hint.
        crate::recent::ask();
        let list = crate::recent::entries();
        ui.add_space(4.0);
        ui.label(egui::RichText::new(t("Type to find files, folders and programs")).size(12.5).color(crate::ink::faint()));
        if !list.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t("Recent")).size(11.5).strong().color(crate::ink::gray(190)));
            let room = ((ui.available_height() - 4.0) / row_h).floor().max(0.0) as usize;
            let px = (20.0 * ui.ctx().pixels_per_point()).round() as u32;
            for e in list.iter().filter(|e| !e.is_dir).take(room.min(8)) {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, crate::ink::row_hover());
                }
                let ir = Rect::from_center_size(Pos2::new(rect.min.x + 16.0, rect.center().y), Vec2::splat(20.0));
                match icons.get(&e.path, px) {
                    Some(tex) => {
                        ui.painter().image(tex, ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    None => {
                        ui.painter().rect_filled(ir.shrink(3.0), 3.0, Color32::from_gray(110));
                    }
                }
                let g = one_line_of(ui.painter(), &e.name, 13.5, crate::ink::text(), rect.width() - 40.0);
                ui.painter().with_clip_rect(rect).galley(Pos2::new(rect.min.x + 34.0, rect.center().y - g.size().y / 2.0), g, crate::ink::text());
                if resp.on_hover_text(e.path.as_str()).clicked() {
                    open = Some(e.path.clone());
                }
            }
        }
    }
    if !q.trim().is_empty() && results.is_empty() {
        ui.label(egui::RichText::new(t("Nothing found")).size(13.0).color(crate::ink::faint()));
    }
    let px = (20.0 * ui.ctx().pixels_per_point()).round() as u32;
    for (i, it) in results.iter().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        // The mouse takes the choice only when it moves, so the arrow keys work while it rests.
        if resp.hovered() && ui.input(|inp| inp.pointer.delta() != Vec2::ZERO) {
            sel = i;
        }
        if i == sel {
            ui.painter().rect_filled(rect, 4.0, Color32::from_rgba_unmultiplied(60, 130, 230, 150));
        }
        let ir = Rect::from_center_size(Pos2::new(rect.min.x + 16.0, rect.center().y), Vec2::splat(20.0));
        if crate::settings_links::is_setting(&it.path) {
            // A settings page has no icon of its own: a gear.
            ui.painter().text(ir.center(), egui::Align2::CENTER_CENTER, icon::SETTINGS.to_string(), FontId::proportional(16.0), crate::ink::soft());
        } else {
            match icons.get(&it.path, px) {
                Some(tex) => {
                    ui.painter().image(tex, ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    ui.painter().rect_filled(ir.shrink(3.0), 3.0, Color32::from_gray(110));
                }
            }
        }
        // The letters that match what was typed are brighter and underlined.
        let base_col = if i == sel { Color32::WHITE } else { crate::ink::text() };
        let font = FontId::proportional(13.5);
        let mut job = egui::text::LayoutJob::default();
        let hit = crate::search::find_folded(&it.name, &q);
        let fmt = |bold: bool| egui::TextFormat { font_id: font.clone(), color: if bold { Color32::WHITE } else { base_col.linear_multiply(0.85) }, underline: if bold && i != sel { egui::Stroke::new(1.0_f32, crate::ink::soft()) } else { egui::Stroke::NONE }, ..Default::default() };
        match hit {
            Some((s, e)) => {
                job.append(&it.name[..s], 0.0, fmt(false));
                job.append(&it.name[s..e], 0.0, fmt(true));
                job.append(&it.name[e..], 0.0, fmt(false));
            }
            None => job.append(&it.name, 0.0, fmt(false)),
        }
        let text = one_line(ui.painter(), job, rect.width() - 40.0);
        ui.painter().with_clip_rect(rect).galley(Pos2::new(rect.min.x + 34.0, rect.center().y - text.size().y / 2.0), text, Color32::WHITE);
        if resp.clicked() {
            open = Some(it.path.clone());
        }
    }
    if let Some(p) = open {
        desktop::open_item(&p);
        actions.push(Act::Opened(p));
        q.clear();
        sel = 0;
    }
    ui.ctx().data_mut(|d| {
        d.insert_temp(qid, q);
        d.insert_temp(qid.with("sel"), sel);
    });
}

/// The "Recent files" widget: what was opened lately (read by the helper in `recent.rs`), newest
/// first. A click opens the file like a click on a desktop icon (on its own thread); Ctrl + click
/// opens its folder.
pub(super) fn recent_widget(ui: &mut egui::Ui, data: &serde_json::Value, icons: &mut IconCache) {
    crate::recent::ask();
    let sc = widgets::text_scale(data);
    let list = crate::recent::entries();
    let folders = crate::recent::include_folders(data);
    let types = crate::recent::Types::of(data);
    let want = crate::recent::row_count(data);
    let row_h = 26.0 * sc;
    let fits = ((ui.available_height() / row_h).floor().max(1.0)) as usize;
    let now = chrono::Local::now();
    let px = (20.0 * sc * ui.ctx().pixels_per_point()).round() as u32;
    let mut open: Option<String> = None;
    let mut any = false;
    for e in list.iter().filter(|e| crate::recent::listed(&e.name, e.is_dir, types, folders)).take(want.min(fits)) {
        any = true;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, 4.0, crate::ink::row_hover());
        }
        let ir = Rect::from_center_size(Pos2::new(rect.min.x + 14.0 * sc, rect.center().y), Vec2::splat(20.0 * sc));
        match icons.get(&e.path, px) {
            Some(tex) => {
                ui.painter().image(tex, ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            None => {
                ui.painter().rect_filled(ir.shrink(3.0), 3.0, crate::ink::gray(110));
            }
        }
        let p = ui.painter().with_clip_rect(rect);
        let when = p.text(Pos2::new(rect.max.x - 6.0, rect.center().y), egui::Align2::RIGHT_CENTER, crate::recent::when_text(e.when, now), FontId::proportional(11.5 * sc), crate::ink::faint());
        let room = (when.min.x - rect.min.x - 34.0 * sc - 8.0).max(30.0);
        let g = one_line_of(ui.painter(), &e.name, 13.5 * sc, crate::ink::text(), room);
        p.galley(Pos2::new(rect.min.x + 30.0 * sc, rect.center().y - g.size().y / 2.0), g, crate::ink::text());
        if resp.on_hover_text(e.path.as_str()).clicked() {
            open = Some(e.path.clone());
        }
    }
    if !any {
        ui.label(egui::RichText::new(t("Nothing opened recently")).size(13.0 * sc).color(crate::ink::faint()));
    }
    if let Some(p) = open {
        // Ctrl + click: the file's folder, with the file selected.
        if ui.input(|i| i.modifiers.ctrl) {
            desktop::show_in_folder(&p);
        } else {
            desktop::open_item(&p);
        }
    }
    // The "when" texts: once a minute is plenty.
    ui.ctx().request_repaint_after(Duration::from_secs(60));
}
