use super::*;

/// First run: one box for shortcuts/apps, one auto-sort box for everything else, and a clock.
/// `icons`: where Windows' own icons sit (see `desktop::desktop_icon_positions`); icons on other
/// monitors than the main one get a box of their own there, so nothing seems to vanish.
pub(super) fn default_layout(items: &HashMap<String, DeskItem>, icons: Option<&[(String, i32, i32)]>) -> Layout {
    let mut layout = Layout { version: 1, next_id: 1, ..Default::default() };
    let monitors = desktop::monitors();
    let scale = desktop::system_scale().max(0.5);
    let extra = match icons {
        Some(icons) if monitors.len() > 1 => {
            let work: Vec<Rect> = monitors.iter().map(|m| desktop::work_area_at(m.rect.center(), scale)).collect();
            let cell = fv::cell_size(&Fence::default(), (75.0, 0.0));
            plan_monitor_boxes(&monitors, &work, icons, items, scale, cell)
        }
        _ => Vec::new(),
    };
    let moved: HashSet<String> = extra.iter().flat_map(|b| b.paths.iter().map(|p| p.to_lowercase())).collect();
    let mut apps: Vec<&DeskItem> = items
        .values()
        .filter(|i| i.on_desktop && i.category == Category::Apps && !moved.contains(&i.path.to_lowercase()))
        .collect();
    apps.sort_by_key(|i| i.name.to_lowercase());
    // Proportions follow the original's saved layout picture: wide boxes across the top,
    // a margin of about 2% around them.
    let [sw, sh] = desktop::primary_screen_points();
    let m = (sw * 0.022).round();
    let top_h = (sh * 0.36).round();
    let apps_w = (sw * 0.62).round();
    let id = layout.new_id();
    layout.fences.push(Fence {
        id,
        name: t("Apps").into(),
        rect: [m, m, apps_w, top_h],
        tabs: vec![Tab { name: "Apps".into(), items: apps.iter().map(|i| i.path.clone()).collect() }],
        ..Fence::default()
    });
    let id = layout.new_id();
    layout.fences.push(Fence {
        id,
        name: t("Desktop").into(),
        rect: [m * 2.0 + apps_w, m, sw - apps_w - m * 3.0, top_h],
        auto_sort: true,
        ..Fence::default()
    });
    let id = layout.new_id();
    layout.fences.push(Fence {
        id,
        name: t("Clock").into(),
        rect: [m, m * 2.0 + top_h, 260.0, 130.0],
        title_pos: TitlePos::Top,
        widget: Some(WidgetConfig { kind: "clock".into(), data: serde_json::json!({}) }),
        ..Fence::default()
    });
    let id = layout.new_id();
    layout.fences.push(Fence {
        id,
        name: t("Note").into(),
        rect: [m * 2.0 + 260.0, m * 2.0 + top_h, 320.0, 200.0],
        title_pos: TitlePos::Top,
        widget: Some(WidgetConfig {
            kind: "note".into(),
            data: serde_json::json!({
                "text": format!(
                    "{}\n{}",
                    t("Your desktop icons are now in these boxes. Nothing was moved or deleted: close DesktopShepherd and they're back as before."),
                    t("Welcome to DesktopShepherd!\n• Drag a box by its title, resize from its edges.\n• Double-click a title to roll the box up.\n• Right-click a box or an icon for options.")
                )
            }),
        }),
        ..Fence::default()
    });
    // One box per other monitor, bound to it like any box created there.
    for b in extra {
        let id = layout.new_id();
        let mut f = Fence {
            id,
            name: tf("Desktop {}", &[&(b.monitor + 1)]),
            rect: b.rect,
            tabs: vec![Tab { name: "Main".into(), items: b.paths }],
            ..Fence::default()
        };
        bind_to_monitor(&mut f, &monitors);
        layout.fences.push(f);
    }
    layout
}

/// A box planned for a monitor other than the main one.
#[derive(Debug, PartialEq)]
struct MonitorBox {
    /// Index in the monitor list (role): 1 = second monitor, ...
    monitor: usize,
    /// The icons' paths, in Windows' order (top to bottom, then left to right).
    paths: Vec<String>,
    /// x, y, width, height in points.
    rect: [f32; 4],
}

/// Pure planning step of the first-run layout: which of Windows' desktop icons (`icons`: lowercase
/// path, screen pixel x, y) sit on each non-main monitor, and where that monitor's box goes: at
/// the top-left of the icons' area, sized to hold them (at least 300 x 200 points), inside the
/// monitor's work area (`work`, same order as `monitors`). `cell`: one icon's cell in points. An icon counts as being on the monitor that holds the centre of its cell (the reported position is the cell's top-left).
fn plan_monitor_boxes(
    monitors: &[desktop::Monitor],
    work: &[Rect],
    icons: &[(String, i32, i32)],
    items: &HashMap<String, DeskItem>,
    scale: f32,
    cell: Vec2,
) -> Vec<MonitorBox> {
    let mut out = Vec::new();
    for (mi, m) in monitors.iter().enumerate() {
        if m.primary {
            continue;
        }
        let mut here: Vec<(i32, i32, &DeskItem)> = icons
            .iter()
            .filter(|(_, x, y)| m.rect.contains(Pos2::new(*x as f32 / scale + cell.x * 0.5, *y as f32 / scale + cell.y * 0.5)))
            .filter_map(|(k, x, y)| items.get(k).filter(|i| i.on_desktop).map(|i| (*y, *x, i)))
            .collect();
        if here.is_empty() {
            continue;
        }
        here.sort_by_key(|(y, x, _)| (*y, *x));
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for (y, x, _) in &here {
            x0 = x0.min(*x);
            y0 = y0.min(*y);
            x1 = x1.max(*x);
            y1 = y1.max(*y);
        }
        let (px0, py0) = (x0 as f32 / scale, y0 as f32 / scale);
        let w = ((x1 - x0) as f32 / scale + cell.x + 24.0).max(300.0);
        let h = ((y1 - y0) as f32 / scale + cell.y + 60.0).max(200.0);
        let area = work.get(mi).copied().unwrap_or(m.rect);
        let w = w.min(area.width());
        let h = h.min(area.height());
        let x = (px0 - 12.0).clamp(area.min.x, (area.max.x - w).max(area.min.x));
        let y = (py0 - 40.0).clamp(area.min.y, (area.max.y - h).max(area.min.y));
        out.push(MonitorBox { monitor: mi, paths: here.iter().map(|(_, _, i)| i.path.clone()).collect(), rect: [x, y, w, h] });
    }
    out
}

#[cfg(test)]
mod first_run_tests {
    use super::*;

    fn mon(name: &str, primary: bool, x0: f32, y0: f32, x1: f32, y1: f32) -> desktop::Monitor {
        desktop::Monitor { name: name.into(), primary, rect: Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)) }
    }

    fn item(path: &str) -> DeskItem {
        DeskItem {
            path: path.into(),
            name: path.into(),
            ext: String::new(),
            is_dir: false,
            category: Category::Other,
            on_desktop: true,
            size: 0,
            modified: 0,
            hidden: false,
        }
    }

    #[test]
    fn icons_on_second_monitor_get_their_own_box() {
        // Scale 2: main 1000 x 600 points, second monitor to its right (points 1000..2000).
        let monitors = vec![mon("a", true, 0.0, 0.0, 1000.0, 600.0), mon("b", false, 1000.0, 0.0, 2000.0, 600.0)];
        let work = vec![monitors[0].rect, Rect::from_min_max(Pos2::new(1000.0, 0.0), Pos2::new(2000.0, 560.0))];
        let mut items = HashMap::new();
        for p in ["c:\\a", "c:\\b", "c:\\c", "c:\\d"] {
            items.insert(p.to_string(), item(p));
        }
        let icons = vec![
            ("c:\\a".to_string(), 100, 100),   // main monitor
            ("c:\\b".to_string(), 2400, 300),  // second, lower
            ("c:\\c".to_string(), 2200, 100),  // second, first
            ("c:\\zz".to_string(), 2300, 100), // unknown file: ignored
            ("c:\\d".to_string(), 2200, 300),  // second, same row as b but left
        ];
        let plan = plan_monitor_boxes(&monitors, &work, &icons, &items, 2.0, Vec2::new(75.0, 100.0));
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].monitor, 1);
        assert_eq!(plan[0].paths, vec!["c:\\c", "c:\\d", "c:\\b"]);
        let r = plan[0].rect;
        assert!(r[2] >= 300.0 && r[3] >= 200.0);
        assert!(r[0] >= 1000.0 && r[0] + r[2] <= 2000.0 && r[1] >= 0.0 && r[1] + r[3] <= 560.0);
        // Top-left of the icons' area: x = 2200 px / 2 = 1100 points, minus the margin.
        assert!((r[0] - 1088.0).abs() < 0.01);
    }

    #[test]
    fn nothing_on_other_monitors_means_no_extra_box() {
        let monitors = vec![mon("a", true, 0.0, 0.0, 1000.0, 600.0), mon("b", false, 1000.0, 0.0, 2000.0, 600.0)];
        let mut items = HashMap::new();
        items.insert("c:\\a".to_string(), item("c:\\a"));
        let icons = vec![("c:\\a".to_string(), 100, 100)];
        assert!(plan_monitor_boxes(&monitors, &[], &icons, &items, 1.0, Vec2::new(75.0, 100.0)).is_empty());
    }
}

/// Records which monitor a box sits on (the one holding its centre, else the nearest) and its
/// offset from that monitor's corner.
pub(super) fn bind_to_monitor(f: &mut Fence, monitors: &[desktop::Monitor]) {
    if monitors.is_empty() {
        return;
    }
    let r = Rect::from_min_size(Pos2::new(f.rect[0], f.rect[1]), Vec2::new(f.rect[2], f.rect[3].max(ROLLED_HEIGHT)));
    let c = r.center();
    let idx = monitors
        .iter()
        .position(|m| m.rect.contains(c))
        .unwrap_or_else(|| {
            monitors
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    let da = a.1.rect.distance_sq_to_pos(c);
                    let db = b.1.rect.distance_sq_to_pos(c);
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i)
                .unwrap_or(0)
        });
    let m = &monitors[idx];
    f.monitor_role = idx;
    f.monitor_name = m.name.clone();
    f.monitor_offset = [f.rect[0] - m.rect.min.x, f.rect[1] - m.rect.min.y];
}

/// Where to put a box nobody can get hold of: None when enough of its title bar (the whole box
/// when rolled up) shows inside one of the `work` areas, else its rectangle moved, and shrunk if
/// need be, into `main`. "Enough" is 40 x 20 points along and across the bar, or all of the bar
/// where it is thinner than that.
fn lost_box_place(f: &Fence, work: &[Rect], main: Rect) -> Option<[f32; 4]> {
    let [x, y, w, h] = f.rect;
    let shown_h = if f.expanded { h } else { ROLLED_HEIGHT };
    let bar = fv::areas(f, Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, shown_h)), 1, 1.0).title;
    let (need_w, need_h) = if bar.width() >= bar.height() { (40.0, 20.0) } else { (20.0, 40.0) };
    let (need_w, need_h) = (f32::min(need_w, bar.width()), f32::min(need_h, bar.height()));
    let reachable = work.iter().any(|a| {
        let seen = a.intersect(bar);
        seen.width() >= need_w && seen.height() >= need_h
    });
    if reachable {
        return None;
    }
    let (w, h) = (w.min(main.width()), h.min(main.height()));
    let shown_h = if f.expanded { h } else { ROLLED_HEIGHT };
    Some([x.clamp(main.min.x, (main.max.x - w).max(main.min.x)), y.clamp(main.min.y, (main.max.y - shown_h).max(main.min.y)), w, h])
}

#[cfg(test)]
mod lost_box_tests {
    use super::*;

    /// Main screen 1000 x 600 (40 of it taskbar), a second one to its left and higher up.
    fn work() -> [Rect; 2] {
        [Rect::from_min_max(Pos2::ZERO, Pos2::new(1000.0, 560.0)), Rect::from_min_max(Pos2::new(-800.0, -200.0), Pos2::new(0.0, 300.0))]
    }

    fn place(x: f32, y: f32, title_pos: TitlePos) -> Option<[f32; 4]> {
        let f = Fence { rect: [x, y, 300.0, 200.0], title_pos, ..Fence::default() };
        lost_box_place(&f, &work(), work()[0])
    }

    #[test]
    fn a_box_on_the_second_monitor_stays() {
        assert_eq!(place(-700.0, -150.0, TitlePos::Top), None);
    }

    #[test]
    fn a_box_half_off_but_still_reachable_stays() {
        assert_eq!(place(850.0, 100.0, TitlePos::Top), None);
        assert_eq!(place(100.0, 500.0, TitlePos::Left), None);
    }

    #[test]
    fn a_lost_box_comes_to_the_main_screen() {
        assert_eq!(place(3000.0, 100.0, TitlePos::Top), Some([700.0, 100.0, 300.0, 200.0]));
        // The box shows, but its title bar is above the screen.
        assert_eq!(place(100.0, -30.0, TitlePos::Top), Some([100.0, 0.0, 300.0, 200.0]));
        // A title bar on the left that is off the screen.
        assert_eq!(place(-1100.0, 0.0, TitlePos::Left), Some([0.0, 0.0, 300.0, 200.0]));
    }
}

impl DeskApp {
    /// "Bring every box back on screen": moves only the boxes that can't be reached on any
    /// connected monitor, on every page. A box hidden because its monitor isn't connected waits
    /// for it where it is.
    pub(super) fn bring_lost_boxes_back(&mut self, monitors: &[desktop::Monitor]) {
        let scale = desktop::system_scale();
        let work: Vec<Rect> = monitors.iter().map(|m| desktop::work_area_at(m.rect.center(), scale)).collect();
        let Some(main) = monitors.iter().position(|m| m.primary).and_then(|i| work.get(i)).or(work.first()).copied() else { return };
        let mut moved = Vec::new();
        for f in self.layout.fences.iter_mut().filter(|f| !self.monitor_away.contains(&f.id)) {
            if let Some(rect) = lost_box_place(f, &work, main) {
                f.rect = rect;
                // Its new monitor and place there, or the next display change would undo the move.
                bind_to_monitor(f, monitors);
                moved.push(f.id);
            }
        }
        if !moved.is_empty() {
            for id in moved {
                self.place_box(id);
            }
            self.mark_dirty();
        }
    }

    pub(super) fn bind_unassigned(&mut self) {
        let mut changed = false;
        for f in self.layout.fences.iter_mut().filter(|f| f.monitor_name.is_empty()) {
            bind_to_monitor(f, &self.monitors);
            changed = true;
        }
        if changed {
            self.mark_dirty();
        }
    }

    /// The monitor (index into `monitors`) a box belongs on: its role (main, second, ...) or its
    /// physical display, per the setting. None = that monitor isn't connected now.
    pub(super) fn home_monitor(&self, f: &Fence) -> Option<usize> {
        match self.layout.settings.monitor_mode {
            crate::model::MonitorMode::Role => (f.monitor_role < self.monitors.len()).then_some(f.monitor_role),
            crate::model::MonitorMode::Fixed => self.monitors.iter().position(|m| m.name == f.monitor_name),
        }
    }

    /// Works out which boxes have no monitor now (`away`: hidden, never moved). With no
    /// monitors listed at all (a moment during a display change) nothing changes.
    pub(super) fn update_away(&mut self) {
        // Boxes in a group that are not the one shown stay hidden too (kept apart from the
        // monitor ones, which Settings lists).
        self.layout.repair_groups();
        if !self.monitors.is_empty() {
            // Boxes no longer missing their monitor stop "visiting" the main screen.
            let visiting: HashSet<u64> = self.layout.fences.iter().filter(|f| self.visiting.contains(&f.id) && self.home_monitor(f).is_none()).map(|f| f.id).collect();
            self.visiting = visiting;
            let away: HashSet<u64> = self.layout.fences.iter().filter(|f| self.home_monitor(f).is_none() && !self.visiting.contains(&f.id)).map(|f| f.id).collect();
            if away != self.monitor_away {
                if !away.is_empty() {
                    let names: Vec<&str> = self.layout.fences.iter().filter(|f| away.contains(&f.id)).map(|f| f.name.as_str()).collect();
                    storage::log_line(&format!("monitors: {} box(es) hidden until their monitor is back: {}", away.len(), names.join(", ")));
                }
                self.monitor_away = away;
            }
        }
        let mut all = self.monitor_away.clone();
        all.extend(self.empty_hidden.iter().copied());
        all.extend(self.layout.inactive_members());
        if all != self.away {
            self.away = all;
            self.redraw_all = true;
        }
    }

    /// Boxes in one group share the shown box's place: after the shown one was moved or resized
    /// (or a layout was loaded) the others are moved to match, so any of them appears in the
    /// right spot when picked.
    pub(super) fn sync_groups(&mut self) {
        // Which boxes are hidden by a group may be out of date (a layout was loaded or restored).
        if !self.layout.groups.is_empty() || self.away.len() != self.monitor_away.len() + self.empty_hidden.len() {
            let mut expected = self.monitor_away.clone();
            expected.extend(self.empty_hidden.iter().copied());
            expected.extend(self.layout.inactive_members());
            if expected != self.away {
                self.update_away();
            }
        }
        if self.layout.groups.is_empty() {
            return;
        }
        let moved = self.layout.sync_group_places();
        if !moved.is_empty() {
            for id in moved {
                self.place_box(id);
            }
            self.mark_dirty();
        }
    }

    /// Puts every box on its monitor: by role (main, second, ...) or on the same physical
    /// display, depending on the setting. A box whose monitor isn't connected is hidden where it
    /// is (not moved) and comes back when that monitor returns (its assignment is kept).
    pub(super) fn relayout_monitors(&mut self) {
        self.relayout_monitors_except(&HashSet::new());
    }

    /// With Windows' own icons hidden and no auto-sort box, a desktop item in no box would be
    /// shown nowhere (a new download, an installer's shortcut, "New > Folder" on the desktop):
    /// put it in the default box (Settings, or the first box made) and say so.
    pub(super) fn adopt_loose_items(&mut self) {
        if !self.layout.settings.hide_desktop_icons || self.layout.has_auto_box() || self.items.is_empty() {
            return;
        }
        // A drop or paste is still under way: its files go to the box they were dropped on, so
        // wait (and look again shortly).
        #[cfg(windows)]
        if crate::fileops::busy() {
            self.adopted_rev = u64::MAX;
            crate::runloop::wake_after(Duration::from_millis(500));
            return;
        }
        // Files Ctrl+Z just put back keep their box.
        self.follow_undone();
        let Some(to) = self.layout.default_box_id() else { return };
        let held: HashSet<String> = self
            .layout
            .fences
            .iter()
            .filter(|f| !f.auto_sort && f.widget.is_none() && f.folder.is_none())
            .flat_map(|f| f.tabs.iter().flat_map(|t| t.items.iter().map(|p| p.to_lowercase())))
            .collect();
        let mut loose: Vec<(String, String)> = self.items.values().filter(|it| it.on_desktop && !held.contains(&it.path.to_lowercase())).map(|it| (it.path.clone(), it.name.clone())).collect();
        if loose.is_empty() {
            return;
        }
        loose.sort_by_key(|a| a.1.to_lowercase());
        let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == to) else { return };
        if f.tabs.is_empty() {
            f.tabs.push(Tab { name: "Main".into(), items: vec![] });
        }
        let tab = f.sel_tab.min(f.tabs.len() - 1);
        let box_name = if f.name.trim().is_empty() { t("(no name)").to_string() } else { f.name.clone() };
        let names: Vec<String> = loose.iter().map(|(_, n)| n.clone()).collect();
        f.tabs[tab].items.extend(loose.into_iter().map(|(p, _)| p));
        storage::log_line(&format!("{} desktop item(s) in no box put in box {to}: {}", names.len(), names.join(", ")));
        let text = if names.len() == 1 {
            tf("\"{}\" is on the desktop now: it's in the box \"{}\"", &[&names[0], &box_name])
        } else {
            tf("{} desktop items that were in no box are now in \"{}\"", &[&names.len(), &box_name])
        };
        self.note = Some((text, Instant::now()));
        self.redraw_all = true;
        self.mark_dirty();
    }

    /// Shows a box whose monitor isn't connected on the main screen for now (at the same place
    /// relative to the screen's corner, kept inside it). Its monitor assignment is kept, so it
    /// goes back there when that monitor returns.
    pub(super) fn show_here_for_now(&mut self, id: u64) {
        let Some(m) = self.monitors.iter().find(|m| m.primary).or(self.monitors.first()).map(|m| m.rect) else { return };
        let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == id) else { return };
        let w = f.rect[2].min(m.width());
        let h = (if f.expanded { f.rect[3] } else { ROLLED_HEIGHT }).min(m.height());
        f.rect[0] = (m.min.x + f.monitor_offset[0]).clamp(m.min.x, (m.max.x - w).max(m.min.x));
        f.rect[1] = (m.min.y + f.monitor_offset[1]).clamp(m.min.y, (m.max.y - h).max(m.min.y));
        f.rect[2] = w;
        storage::log_line(&format!("monitors: showing \"{}\" on the main screen for now", f.name));
        self.visiting.insert(id);
        self.away.remove(&id);
        self.redraw_all = true;
        self.place_box(id);
        self.mark_dirty();
    }

    /// Hides a box shown "for now" again (its monitor still isn't connected).
    pub(super) fn hide_again(&mut self, id: u64) {
        if self.visiting.remove(&id) {
            self.update_away();
        }
    }

    /// `relayout_monitors`, but boxes in `keep` stay where they are (already placed).
    pub(super) fn relayout_monitors_except(&mut self, keep: &HashSet<u64>) {
        if self.monitors.is_empty() {
            return;
        }
        self.update_away();
        let mut changed = false;
        for i in 0..self.layout.fences.len() {
            let f = &self.layout.fences[i];
            if keep.contains(&f.id) {
                continue;
            }
            let Some(mi) = self.home_monitor(f) else { continue };
            let m = &self.monitors[mi];
            let f = &mut self.layout.fences[i];
            let w = f.rect[2].min(m.rect.width());
            let h = (if f.expanded { f.rect[3] } else { ROLLED_HEIGHT }).min(m.rect.height());
            let x = (m.rect.min.x + f.monitor_offset[0]).clamp(m.rect.min.x, (m.rect.max.x - w).max(m.rect.min.x));
            let y = (m.rect.min.y + f.monitor_offset[1]).clamp(m.rect.min.y, (m.rect.max.y - h).max(m.rect.min.y));
            if (x - f.rect[0]).abs() > 0.5 || (y - f.rect[1]).abs() > 0.5 || (w - f.rect[2]).abs() > 0.5 {
                storage::log_line(&format!("monitors: box \"{}\" moved from {:.0},{:.0} to {:.0},{:.0} (monitor #{mi}, offset {:.0},{:.0})", f.name, f.rect[0], f.rect[1], x, y, f.monitor_offset[0], f.monitor_offset[1]));
                f.rect[0] = x;
                f.rect[1] = y;
                f.rect[2] = w;
                // Move the box window there.
                self.ui.box_cmds.push((f.id, ViewportCommand::OuterPosition(Pos2::new(x, y))));
                self.ui.box_cmds.push((f.id, ViewportCommand::InnerSize(Vec2::new(w, h))));
                changed = true;
            }
        }
        if changed {
            self.mark_dirty();
        }
    }
}

/// Repairs anything odd in a loaded layout so drawing can never fail on it.
/// A file listed twice in one box tab (it would show as two icons). Removes the extra copies and
/// logs it, so the cause can be found if it happens again. Called before every save.
pub(super) fn dedupe_items(layout: &mut Layout) {
    for f in &mut layout.fences {
        for t in &mut f.tabs {
            let mut seen = HashSet::new();
            let before = t.items.len();
            t.items.retain(|p| seen.insert(p.to_lowercase()));
            if t.items.len() != before {
                storage::log_line(&format!("layout: box '{}' listed {} file(s) twice; extra copies removed", f.name, before - t.items.len()));
            }
        }
    }
}

pub(super) fn sanitize(layout: &mut Layout) {
    // A folder box can't also collect desktop items; older files with both split it by kind.
    for f in &mut layout.fences {
        f.normalize_kind_tabs();
        // A damaged or hand-edited file can't ask for absurd page numbers.
        f.page = f.page.min(99);
    }
    layout.current_page = layout.current_page.min(99);
    layout.settings.night_from = layout.settings.night_from.min(24 * 60 - 1);
    layout.settings.night_to = layout.settings.night_to.min(24 * 60 - 1);
    // Version 2: boxes still on the first build's guessed look (opacity 170, 6 px corners)
    // move to the defaults read from the original (opacity 50, see model.rs).
    if layout.version < 2 {
        for f in &mut layout.fences {
            if f.alpha == 170 && (f.corner - 6.0).abs() < 0.01 && f.color == [0, 0, 0] {
                f.alpha = Fence::default().alpha;
                f.corner = Fence::default().corner;
            }
            if f.icon_size == 64 {
                f.icon_size = 48;
            }
        }
        layout.version = 2;
    }
    // Version 3: the person asked that the normal desktop icons disappear while DesktopShepherd runs.
    if layout.version < 3 {
        layout.settings.hide_desktop_icons = true;
        layout.version = 3;
    }
    // Version 4: look options that changed meaning (colour fade follows Opacity); see `migrate_looks`.
    if layout.version < 4 {
        layout.migrate_looks();
        layout.version = 4;
    }
    // The screen area in pixels; box positions are in points (pixels / display scale).
    let vs = {
        let px = desktop::virtual_screen();
        let s = desktop::system_scale().max(0.5);
        [px[0] / s, px[1] / s, px[2] / s, px[3] / s]
    };
    // New ids for repeated or zero ones start above every id in the file, so a box that already
    // has a good id never loses it (its shortcut and remembered places stay with it).
    layout.next_id = layout.fences.iter().map(|f| f.id).fold(layout.next_id, u64::max);
    let mut seen = HashSet::new();
    for f in &mut layout.fences {
        if f.id == 0 || !seen.insert(f.id) {
            f.id = layout.next_id.max(1) + 1;
            layout.next_id = f.id;
            seen.insert(f.id);
        }
        layout.next_id = layout.next_id.max(f.id);
        if f.tabs.is_empty() {
            f.tabs.push(Tab { name: "Main".into(), items: vec![] });
        }
        // A widget's saved data is always an object (a hand-edited file could hold anything else,
        // and widgets add fields to it).
        if let Some(w) = f.widget.as_mut() {
            if !w.data.is_object() {
                w.data = serde_json::json!({});
            }
        }
        f.sel_tab = f.sel_tab.min(f.tabs.len() - 1);
        f.rect[2] = if f.rect[2].is_finite() { f.rect[2].clamp(120.0, 4000.0) } else { 400.0 };
        f.rect[3] = if f.rect[3].is_finite() { f.rect[3].clamp(ROLLED_HEIGHT, 3000.0) } else { 260.0 };
        // A box far outside every monitor (e.g. a screen was unplugged) comes back.
        let off = !f.rect[0].is_finite()
            || !f.rect[1].is_finite()
            || f.rect[0] + f.rect[2] < vs[0] - 50.0
            || f.rect[1] + 20.0 < vs[1] - 50.0
            || f.rect[0] > vs[0] + vs[2]
            || f.rect[1] > vs[1] + vs[3];
        if off {
            f.rect[0] = 60.0;
            f.rect[1] = 60.0;
        }
        f.icon_size = f.icon_size.clamp(16, 256);
        f.corner = f.corner.clamp(0.0, 40.0);
        f.border_style = f.border_style.min(4);
        f.square_corners &= 0x0F;
        f.night_dim = f.night_dim.min(100);
        f.inner_glow = f.inner_glow.min(2);
        f.inner_glow_size = f.inner_glow_size.min(100);
        f.inner_glow_strength = f.inner_glow_strength.min(100);
        let fix = |v: f32, lo: f32, hi: f32, def: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        f.border_width = fix(f.border_width, 0.0, 6.0, 1.0);
        f.title_size = fix(f.title_size, 8.0, 32.0, 13.0);
        f.caption_size = fix(f.caption_size, 7.0, 24.0, 12.0);
        f.icon_spacing = fix(f.icon_spacing, 0.0, 300.0, 0.0);
        f.shadow_size = f.shadow_size.clamp(50, 400);
        f.shadow_strength = f.shadow_strength.clamp(25, 300);
        if f.icon_tint > 3 {
            f.icon_tint = 0;
        }
        if f.shadow_from > 3 {
            f.shadow_from = 0;
        }
        if f.shadow_dir > 5 {
            f.shadow_dir = 0;
        }
        if f.view > fv_layout::VIEW_DETAILS {
            f.view = fv_layout::VIEW_ICONS;
        }
        if f.group_by > fv_layout::GROUP_SIZE {
            f.group_by = fv_layout::GROUP_NONE;
        }
        f.bg_dim = f.bg_dim.min(100);
        if f.bg_image.as_ref().is_some_and(|p| p.trim().is_empty()) {
            f.bg_image = None;
        }
        if !f.font.is_empty() && !fv::FONTS.iter().any(|(n, _)| *n == f.font) {
            f.font.clear();
        }
        for t in &mut f.tabs {
            let mut seen_items = HashSet::new();
            t.items.retain(|p| !p.is_empty() && seen_items.insert(p.to_lowercase()));
        }
    }
}

#[cfg(test)]
mod sanitize_tests {
    use super::*;

    fn layout_with(f: Fence) -> Layout {
        // Version 3 so the old-version migrations stay out of the way.
        Layout { version: 4, next_id: 1, fences: vec![f], ..Default::default() }
    }

    fn fence(id: u64, tabs: Vec<Vec<&str>>) -> Fence {
        let mut f = Fence { id, ..Fence::default() };
        f.tabs = tabs.into_iter().enumerate().map(|(i, items)| Tab { name: format!("T{i}"), items: items.into_iter().map(String::from).collect() }).collect();
        f
    }

    #[test]
    fn sanitize_clamps_odd_values() {
        let mut f = fence(1, vec![vec![]]);
        f.page = 500;
        f.shadow_size = 9000;
        f.shadow_strength = 0;
        f.icon_size = 1;
        f.corner = 500.0;
        f.border_style = 9;
        f.bg_dim = 200;
        f.rect = [10.0, 10.0, -50.0, 1.0e9];
        f.sel_tab = 7;
        let mut l = layout_with(f);
        l.current_page = 1234;
        sanitize(&mut l);
        let f = &l.fences[0];
        assert_eq!(f.page, 99);
        assert_eq!(l.current_page, 99);
        assert_eq!(f.shadow_size, 400);
        assert_eq!(f.shadow_strength, 25);
        assert_eq!(f.icon_size, 16);
        assert_eq!(f.corner, 40.0);
        assert_eq!(f.border_style, 4);
        assert_eq!(f.bg_dim, 100);
        assert_eq!(f.rect[2], 120.0);
        assert_eq!(f.rect[3], 3000.0);
        assert_eq!(f.sel_tab, 0);
    }

    #[test]
    fn sanitize_replaces_nan_and_empty_values() {
        let mut f = fence(1, vec![]);
        f.rect = [f32::NAN, f32::NAN, f32::NAN, f32::NAN];
        f.title_size = f32::NAN;
        f.border_width = f32::INFINITY;
        f.bg_image = Some("   ".into());
        let mut l = layout_with(f);
        sanitize(&mut l);
        let f = &l.fences[0];
        assert!(f.rect.iter().all(|v| v.is_finite()));
        assert_eq!(f.rect[2], 400.0);
        assert_eq!(f.rect[3], 260.0);
        assert_eq!((f.rect[0], f.rect[1]), (60.0, 60.0));
        assert_eq!(f.title_size, 13.0);
        assert!(f.border_width.is_finite());
        assert_eq!(f.tabs.len(), 1, "a box always keeps one tab");
        assert!(f.bg_image.is_none());
    }

    #[test]
    fn sanitize_makes_box_ids_unique_and_nonzero() {
        let mut l = layout_with(fence(5, vec![vec![]]));
        l.fences.push(fence(5, vec![vec![]]));
        l.fences.push(fence(0, vec![vec![]]));
        sanitize(&mut l);
        let ids: HashSet<u64> = l.fences.iter().map(|f| f.id).collect();
        assert_eq!(ids.len(), 3);
        assert!(!ids.contains(&0));
        assert!(l.next_id >= *ids.iter().max().unwrap());
    }

    #[test]
    fn sanitize_keeps_good_ids_when_renumbering() {
        // Box 0 needs a new id; it must not take 2, which a later box already has.
        let mut l = layout_with(fence(0, vec![vec![]]));
        l.fences.push(fence(2, vec![vec![]]));
        l.next_id = 0;
        sanitize(&mut l);
        assert_eq!(l.fences[1].id, 2, "the box with a good id keeps it");
        assert_ne!(l.fences[0].id, 0);
        assert_ne!(l.fences[0].id, 2);
    }

    #[test]
    fn sanitize_drops_empty_and_repeated_items() {
        let mut l = layout_with(fence(1, vec![vec!["C:\\a.txt", "c:\\A.TXT", "", "C:\\b.txt"]]));
        sanitize(&mut l);
        assert_eq!(l.fences[0].tabs[0].items, vec!["C:\\a.txt", "C:\\b.txt"]);
    }

    #[test]
    fn dedupe_removes_copies_within_a_tab_keeping_the_first() {
        let mut l = layout_with(fence(1, vec![vec!["C:\\a", "C:\\b", "c:\\A", "C:\\b"], vec!["C:\\a"]]));
        dedupe_items(&mut l);
        assert_eq!(l.fences[0].tabs[0].items, vec!["C:\\a", "C:\\b"]);
        // Another tab is a separate list: the same file may stay there.
        assert_eq!(l.fences[0].tabs[1].items, vec!["C:\\a"]);
    }

    #[test]
    fn dedupe_leaves_clean_layout_unchanged() {
        let mut l = layout_with(fence(1, vec![vec!["C:\\a", "C:\\b"]]));
        dedupe_items(&mut l);
        assert_eq!(l.fences[0].tabs[0].items, vec!["C:\\a", "C:\\b"]);
    }
}
