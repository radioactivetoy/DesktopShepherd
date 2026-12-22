use super::*;

/// A full-width menu row: icon, label, optional right-side mark (✓ or ›).
pub(super) fn row(ui: &mut egui::Ui, icon_char: char, text: &str, mark: Option<char>, enabled: bool) -> egui::Response {
    let h = 34.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    if enabled && resp.hovered() {
        p.rect_filled(rect, egui::CornerRadius::same(4), crate::theme::hover());
    }
    let fg = if enabled { crate::theme::text() } else { crate::theme::disabled() };
    let font = FontId::proportional(14.0);
    p.text(Pos2::new(rect.min.x + 14.0, rect.center().y), egui::Align2::LEFT_CENTER, icon_char.to_string(), FontId::proportional(16.0), fg);
    p.text(Pos2::new(rect.min.x + 44.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font.clone(), fg);
    if let Some(m) = mark {
        p.text(Pos2::new(rect.max.x - 12.0, rect.center().y), egui::Align2::RIGHT_CENTER, m.to_string(), FontId::proportional(12.0), fg);
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::Default)
    } else {
        resp
    }
}

/// "OUT 1-4 (BEHRINGER UMC 204HD 192k)": the part in brackets is the device's own name; cut to 32 characters.
/// "OUT 1-2 (BEHRINGER UMC 204HD 192k)" -> the device name in brackets ("BEHRINGER UMC 204HD 192k"),
/// or, when other outputs share it (several channels of one audio interface), its own part first
/// and then the name: "OUT 1-2 · BEHRINGER UMC 204HD 192k". `all` = every output's full name.
fn short_device_name(full: &str, all: &[String]) -> String {
    fn split(s: &str) -> (String, String) {
        match (s.find('('), s.rfind(')')) {
            (Some(a), Some(b)) if b > a + 1 => (s[..a].trim().to_string(), s[a + 1..b].trim().to_string()),
            _ => (String::new(), s.trim().to_string()),
        }
    }
    let (own, dev) = split(full);
    let shared = all.iter().filter(|o| split(o).1 == dev).count() > 1;
    // Own part first ("OUT 1-2 · BEHRINGER…"), so a cut never hides what tells them apart.
    let n = if shared && !own.is_empty() { format!("{own} · {dev}") } else { dev };
    if n.chars().count() > 30 { format!("{}…", n.chars().take(29).collect::<String>()) } else { n }
}

fn sub(ui: &mut egui::Ui, icon_char: char, text: &str) -> bool {
    row(ui, icon_char, text, Some(icon::CHEVRON), true).clicked()
}

fn check(ui: &mut egui::Ui, on: bool, text: &str) -> bool {
    row(ui, if on { icon::CHECK } else { ' ' }, text, None, true).clicked()
}

fn back(ui: &mut egui::Ui, page: &mut MenuPage, title: &str) {
    if row(ui, icon::BACK, title, None, true).clicked() {
        // Every page hangs from the main one, except the widget list, which is under "New".
        *page = if *page == MenuPage::Widgets { MenuPage::New } else { MenuPage::Main };
    }
    sep(ui);
}

pub(super) fn sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(r.x_range().shrink(4.0), r.center().y, egui::Stroke::new(1.0_f32, crate::theme::line()));
}

/// The box menu. Returns (layout changed, close the menu).
#[allow(clippy::too_many_arguments)]
fn fence_menu(ui: &mut egui::Ui, fence: &mut Fence, st: &mut UiState, page: &mut MenuPage, actions: &mut Vec<Act>, ctx_for_box: &egui::Context) -> (bool, bool) {
    let mut dirty = false;
    let mut close = false;
    match *page {
        MenuPage::Main => {
            if row(ui, icon::RENAME, t("Rename box"), None, true).clicked() {
                st.renaming = Some((fence.id, None, fence.name.clone()));
                st.box_cmds.push((fence.id, ViewportCommand::Focus));
                close = true;
            }
            let (ic_roll, label) = if fence.expanded { (icon::UP, t("Roll up")) } else { (icon::DOWN, t("Unroll")) };
            if row(ui, ic_roll, label, None, true).clicked() {
                fence.expanded = !fence.expanded;
                st.hover_open.remove(&fence.id);
                let h = if fence.expanded { fence.rect[3] } else { ROLLED_HEIGHT };
                st.box_cmds.push((fence.id, ViewportCommand::InnerSize(Vec2::new(fence.rect[2], h))));
                st.burst.insert(fence.id, 15);
                ctx_for_box.request_repaint();
                dirty = true;
                close = true;
            }
            if row(ui, icon::LOCK, t("Lock position and size"), fence.locked.then_some(icon::CHECK), true).clicked() {
                fence.locked = !fence.locked;
                dirty = true;
                close = true;
            }
            if fence.widget.is_none()
                && row(ui, icon::REMOVE, t("Hide when empty"), fence.hide_when_empty.then_some(icon::CHECK), true).on_hover_text(t("The box disappears while it holds nothing, and comes back when something arrives")).clicked()
            {
                fence.hide_when_empty = !fence.hide_when_empty;
                dirty = true;
                close = true;
            }
            sep(ui);
            if fence.widget.is_none() {
                if sub(ui, icon::VIEW, t("View")) {
                    *page = MenuPage::View;
                }
                if sub(ui, icon::SORT, t("Sort by")) {
                    *page = MenuPage::Sort;
                }
                if sub(ui, icon::GROUP, t("Group by")) {
                    *page = MenuPage::Group;
                }
                // Like the desktop's right-click menu: Paste, Paste shortcut, Undo.
                #[cfg(windows)]
                {
                    let has_files = crate::fileops::clipboard_has_files();
                    if row(ui, icon::PASTE, t("Paste"), None, has_files).clicked() {
                        actions.push(Act::PasteHere { into: fence.id, shortcut: false });
                        close = true;
                    }
                    if row(ui, icon::PASTE, t("Paste shortcut"), None, has_files).clicked() {
                        actions.push(Act::PasteHere { into: fence.id, shortcut: true });
                        close = true;
                    }
                    if row(ui, icon::UNDO, t("Undo"), None, crate::fileops::can_undo()).on_hover_text(t("Ctrl+Z on the desktop")).clicked() {
                        actions.push(Act::Undo);
                        close = true;
                    }
                }
                if !fence.rule_tabs() && row(ui, icon::TAB, t("New tab"), None, true).clicked() {
                    let n = fence.tabs.len() + 1;
                    fence.tabs.push(Tab { name: tf("Tab {}", &[&n]), items: vec![] });
                    fence.sel_tab = fence.tabs.len() - 1;
                    dirty = true;
                    close = true;
                }
                if fence.folder.is_some() {
                    if row(ui, icon::AUTO, t("Sort into tabs by kind"), fence.kind_tabs.then_some(icon::CHECK), true)
                        .on_hover_text(t("Splits this folder's items into tabs (Apps, Files, Pictures…) using the auto-sort tab rules"))
                        .clicked()
                    {
                        fence.kind_tabs = !fence.kind_tabs;
                        fence.sel_tab = 0;
                        dirty = true;
                        close = true;
                    }
                } else if fence.smart.is_none() && row(ui, icon::AUTO, t("Collect other desktop items"), fence.auto_sort.then_some(icon::CHECK), true)
                    .on_hover_text(t("Shows every desktop item no other box holds, sorted into tabs by kind"))
                    .clicked()
                {
                    fence.auto_sort = !fence.auto_sort;
                    dirty = true;
                    close = true;
                }
            }
            if row(ui, icon::COLOR, t("Personalize…"), None, true).clicked() {
                actions.push(Act::Personalize(fence.id));
                close = true;
            }
            let has_settings = fence.widget.as_ref().and_then(|w| widgets::find(&w.kind)).map(|k| (k.make)().has_settings()).unwrap_or(false);
            if has_settings && row(ui, icon::SETTINGS, t("Widget settings…"), None, true).clicked() {
                actions.push(Act::WidgetSettings(fence.id));
                close = true;
            }
            if fence.widget.as_ref().is_some_and(|w| w.kind == "media") && sub(ui, '\u{E767}', t("Sound output")) {
                *page = MenuPage::Output;
            }
            sep(ui);
            if sub(ui, icon::ADD, t("New")) {
                *page = MenuPage::New;
            }
            if sub(ui, icon::TAB, t("Move to page")) {
                *page = MenuPage::Pages;
            }
            if st.box_names.len() > 1 && sub(ui, icon::GROUP, t("Group with…")) {
                *page = MenuPage::GroupWith;
            }
            if st.groups.iter().any(|(members, _)| members.iter().any(|(id, _)| *id == fence.id)) && row(ui, icon::REMOVE, t("Remove from group"), None, true).clicked() {
                actions.push(Act::Ungroup(fence.id));
                close = true;
            }
            if sub(ui, icon::CHEVRON, t("Keyboard shortcut")) {
                *page = MenuPage::Shortcut;
            }
            if row(ui, icon::SEARCH, t("Search desktop"), None, true).clicked() {
                st.open_search = true;
                close = true;
            }
            if row(ui, icon::SETTINGS, t("DesktopShepherd settings"), None, true).clicked() {
                actions.push(Act::OpenManager);
                close = true;
            }
            sep(ui);
            if st.confirm_delete == Some(fence.id) {
                let r = row(ui, icon::DELETE, t("Click again to delete (files stay)"), None, true);
                if r.clicked() {
                    actions.push(Act::DeleteFence(fence.id));
                    st.confirm_delete = None;
                    close = true;
                }
            } else if row(ui, icon::DELETE, t("Delete box"), None, true).clicked() {
                st.confirm_delete = Some(fence.id);
            }
        }
        MenuPage::View => {
            back(ui, page, t("View"));
            for (v, label) in [(fv_layout::VIEW_ICONS, t("Icons")), (fv_layout::VIEW_DETAILS, t("Details"))] {
                if check(ui, fence.view == v, label) {
                    fence.view = v;
                    dirty = true;
                    close = true;
                }
            }
            sep(ui);
            for (s, label) in [(32, t("Small icons")), (48, t("Medium icons")), (96, t("Large icons"))] {
                if check(ui, fence.icon_size == s, label) {
                    fence.icon_size = s;
                    dirty = true;
                    close = true;
                }
            }
            sep(ui);
            for (v, label) in [(0u8, t("Scroll when icons don't fit")), (1, t("Pages with dots when icons don't fit"))] {
                if check(ui, fence.overflow == v, label) {
                    fence.overflow = v;
                    dirty = true;
                    close = true;
                }
            }
        }
        MenuPage::Sort => {
            back(ui, page, t("Sort by"));
            for (k, label) in [(SortKind::Manual, t("As I arrange them")), (SortKind::Name, t("Name")), (SortKind::Size, t("Size")), (SortKind::Type, t("Item type")), (SortKind::Modified, t("Date modified")), (SortKind::OpenCount, t("Times opened"))] {
                if check(ui, fence.sort == k, label) {
                    fence.sort = k;
                    dirty = true;
                    close = true;
                }
            }
            if fence.sort != SortKind::Manual {
                sep(ui);
                if check(ui, fence.sort_reverse, t("Reverse order")) {
                    fence.sort_reverse = !fence.sort_reverse;
                    dirty = true;
                    close = true;
                }
            }
        }
        MenuPage::Group => {
            back(ui, page, t("Group by"));
            for (g, label) in group_choices() {
                if check(ui, fence.group_by == g, label) {
                    fence.group_by = g;
                    dirty = true;
                    close = true;
                }
            }
            if fence.overflow == 1 {
                ui.label(egui::RichText::new(t("Groups show when the icons scroll (not with pages and dots).")).size(11.5).color(crate::theme::faint()));
            }
        }
        MenuPage::Output => {
            back(ui, page, t("Sound output"));
            if crate::audio::want_devices() {
                crate::widgets::media_wake();
            }
            let cur = crate::audio::current();
            let default_id = cur.as_ref().map(|v| v.device_id.clone()).unwrap_or_default();
            let devices = cur.map(|v| v.devices).unwrap_or_default();
            let names: Vec<String> = devices.iter().map(|(_, n)| n.clone()).collect();
            for (id, name) in &devices {
                if check(ui, *id == default_id, &short_device_name(name, &names)) {
                    crate::audio::set_default(id);
                    crate::widgets::media_wake();
                    close = true;
                }
            }
            sep(ui);
            if row(ui, icon::SETTINGS, t("Sound settings…"), None, true).clicked() {
                crate::audio::open_sound_settings();
                close = true;
            }
        }
        MenuPage::Shortcut => {
            back(ui, page, t("Keyboard shortcut"));
            for n in 0..=9u8 {
                let label = if n == 0 { t("None").to_string() } else { format!("Ctrl+Alt+F{}", n + 1) };
                if check(ui, fence.hotkey == n, &label) {
                    actions.push(Act::SetBoxHotkey(fence.id, n));
                    close = true;
                }
            }
            ui.label(egui::RichText::new(t("Brings the box into view; pressed again, rolls it up or down.")).size(11.5).color(crate::theme::faint()));
        }
        MenuPage::GroupWith => {
            back(ui, page, t("Group with…"));
            ui.label(egui::RichText::new(t("The box you pick joins this one and takes its place. A strip of names switches between them.")).size(11.5).color(crate::theme::faint()));
            let mine = st.groups.iter().find(|(members, _)| members.iter().any(|(id, _)| *id == fence.id)).map(|(m, _)| m.clone()).unwrap_or_default();
            for (id, name) in st.box_names.clone() {
                if id == fence.id {
                    continue;
                }
                if check(ui, mine.iter().any(|(m, _)| *m == id), &name) {
                    actions.push(Act::GroupWith { keep: fence.id, join: id });
                    close = true;
                }
            }
        }
        MenuPage::Pages => {
            back(ui, page, t("Move to page"));
            for p in 0..st.page_count {
                let label = if p == st.current_page { tf("Page {} (shown now)", &[&(p + 1)]) } else { tf("Page {}", &[&(p + 1)]) };
                if check(ui, fence.page == p, &label) {
                    fence.page = p;
                    dirty = true;
                    close = true;
                }
            }
            sep(ui);
            if row(ui, icon::ADD, t("New page"), None, true).clicked() {
                fence.page = st.page_count;
                dirty = true;
                close = true;
            }
            ui.label(egui::RichText::new(t("Switch pages with Ctrl+Alt+PageDown / PageUp or the tray icon.")).size(11.5).color(crate::theme::faint()));
        }
        MenuPage::New => {
            back(ui, page, t("New"));
            // A new folder or text file in this box (on the desktop, or in a folder box's folder),
            // named straight away like on the desktop.
            if fence.widget.is_none() {
                if row(ui, icon::FOLDER, t("Folder"), None, true).on_hover_text(t("Ctrl+Shift+N on the desktop")).clicked() {
                    actions.push(Act::NewFile { folder: true, in_box: fence.id });
                    close = true;
                }
                if row(ui, icon::DOCUMENT, t("Text document"), None, true).clicked() {
                    actions.push(Act::NewFile { folder: false, in_box: fence.id });
                    close = true;
                }
                if row(ui, icon::OPEN, t("Shortcut to a file…"), None, true).clicked() {
                    actions.push(Act::NewShortcut { folder: false, in_box: fence.id });
                    close = true;
                }
                if row(ui, icon::FOLDER, t("Shortcut to a folder…"), None, true).clicked() {
                    actions.push(Act::NewShortcut { folder: true, in_box: fence.id });
                    close = true;
                }
                sep(ui);
            }
            let before = actions.len();
            if row(ui, icon::ADD, t("Draw a new box…"), None, true).on_hover_text(t("Drag a rectangle anywhere on the screen (Ctrl+Alt+B)")).clicked() {
                st.start_draw = true;
                close = true;
            }
            sep(ui);
            if row(ui, icon::VIEW, t("Box"), None, true).clicked() {
                actions.push(Act::NewFence { auto: false });
                close = true;
            }
            if row(ui, icon::FOLDER, t("Folder box…"), None, true).on_hover_text(t("A box that shows what is in a folder, live")).clicked() {
                actions.push(Act::NewFolderBox);
                close = true;
            }
            if row(ui, icon::SEARCH, t("Smart box…"), None, true).on_hover_text(t("A box that searches a folder and the folders inside it, live")).clicked() {
                actions.push(Act::NewSmartBox);
                close = true;
            }
            sep(ui);
            if sub(ui, '\u{E71D}', t("Widgets")) {
                *page = MenuPage::Widgets;
            }
            // Created next to where the menu was opened.
            if actions.len() > before {
                st.new_place = Some((NewPlace::At(st.menu_at), Instant::now()));
            }
        }
        MenuPage::Widgets => {
            back(ui, page, t("Widgets"));
            for k in widgets::REGISTRY {
                if row(ui, k.icon, t(k.label), None, true).clicked() {
                    actions.push(Act::NewWidget(k.id));
                    st.new_place = Some((NewPlace::At(st.menu_at), Instant::now()));
                    close = true;
                }
            }
        }
        MenuPage::MoveTo | MenuPage::MoveToTabs(_) => *page = MenuPage::Main,
    }
    (dirty, close)
}

/// The menu after drawing a rectangle: what to create in it. Returns true to close the menu.
fn create_menu(ui: &mut egui::Ui, actions: &mut Vec<Act>) -> bool {
    let mut close = false;
    if row(ui, icon::VIEW, t("Box"), None, true).clicked() {
        actions.push(Act::NewFence { auto: false });
        close = true;
    }
    if row(ui, icon::FOLDER, t("Folder box…"), None, true).clicked() {
        actions.push(Act::NewFolderBox);
        close = true;
    }
    if row(ui, icon::SEARCH, t("Smart box…"), None, true).on_hover_text(t("A box that searches a folder and the folders inside it, live")).clicked() {
        actions.push(Act::NewSmartBox);
        close = true;
    }
    sep(ui);
    for k in widgets::REGISTRY {
        if row(ui, k.icon, t(k.label), None, true).clicked() {
            actions.push(Act::NewWidget(k.id));
            close = true;
        }
    }
    close
}

fn tab_menu(ui: &mut egui::Ui, fence: &mut Fence, tab: usize, st: &mut UiState) -> (bool, bool) {
    let mut dirty = false;
    let mut close = false;
    if row(ui, icon::RENAME, t("Rename tab"), None, true).clicked() {
        if let Some(t) = fence.tabs.get(tab) {
            st.renaming = Some((fence.id, Some(tab), t.name.clone()));
            st.box_cmds.push((fence.id, ViewportCommand::Focus));
        }
        close = true;
    }
    if row(ui, icon::TAB, t("New tab"), None, true).clicked() {
        let n = fence.tabs.len() + 1;
        fence.tabs.push(Tab { name: tf("Tab {}", &[&n]), items: vec![] });
        fence.sel_tab = fence.tabs.len() - 1;
        dirty = true;
        close = true;
    }
    let can_delete = fence.tabs.len() > 1;
    if row(ui, icon::DELETE, t("Delete tab"), None, can_delete).on_hover_text(t("Its items go back to the desktop")).clicked() && can_delete {
        if tab < fence.tabs.len() {
            fence.tabs.remove(tab);
        }
        fence.sel_tab = 0;
        dirty = true;
        close = true;
    }
    (dirty, close)
}

/// The icon menu. Returns close.
fn item_menu(ui: &mut egui::Ui, from: u64, from_auto: bool, it: &DeskItem, targets: &[(u64, String, Vec<String>)], page: &mut MenuPage, actions: &mut Vec<Act>) -> bool {
    let mut close = false;
    match *page {
        MenuPage::MoveTo => {
            back(ui, page, t("Move to"));
            for (id, name, tabs) in targets {
                if tabs.len() > 1 {
                    if sub(ui, icon::VIEW, name) {
                        *page = MenuPage::MoveToTabs(*id);
                    }
                } else if row(ui, icon::VIEW, name, None, *id != from || from_auto).clicked() {
                    actions.push(Act::MoveItem { path: it.path.clone(), to: *id, tab: 0 });
                    close = true;
                }
            }
            sep(ui);
            if row(ui, icon::ADD, t("New box"), None, true).clicked() {
                actions.push(Act::MoveToNewFence { path: it.path.clone() });
                close = true;
            }
        }
        MenuPage::MoveToTabs(id) => {
            if row(ui, icon::BACK, t("Move to"), None, true).clicked() {
                *page = MenuPage::MoveTo;
            }
            sep(ui);
            if let Some((_, _, tabs)) = targets.iter().find(|t| t.0 == id) {
                for (ti, tn) in tabs.iter().enumerate() {
                    if row(ui, icon::TAB, tn, None, true).clicked() {
                        actions.push(Act::MoveItem { path: it.path.clone(), to: id, tab: ti });
                        close = true;
                    }
                }
            }
        }
        _ => {
            let r = row(ui, icon::OPEN, t("Open"), None, true);
            if r.clicked() {
                desktop::open_item(&it.path);
                actions.push(Act::Opened(it.path.clone()));
                close = true;
            }
            if row(ui, icon::FOLDER, t("Open file location"), None, true).clicked() {
                desktop::show_in_folder(&it.path);
                close = true;
            }
            sep(ui);
            if sub(ui, icon::MOVE, t("Move to")) {
                *page = MenuPage::MoveTo;
            }
            if !from_auto && row(ui, icon::REMOVE, t("Remove from this box"), None, true).clicked() {
                // Not deleted: it goes back to the desktop / auto-sort box.
                actions.push(Act::MoveItem { path: it.path.clone(), to: 0, tab: 0 });
                close = true;
            }
        }
    }
    close
}

impl DeskApp {
    pub(super) fn show_menu(&mut self, ctx: &egui::Context, targets: &[(u64, String, Vec<String>)]) {
        let Some(mut m) = self.ui.menu.take() else { return };
        // Keep the menu inside the screen: open upward/leftward near the edges. (Menu points
        // are box points: pixels / the display scale.)
        let work = desktop::work_area_at(m.at, desktop::system_scale());
        // Never taller than the screen it opens on: the rest scrolls.
        let max_h = work.height() - 8.0;
        m.size.y = m.size.y.min(max_h);
        let mut pos = m.at + Vec2::new(2.0, 2.0);
        if pos.x + m.size.x > work.max.x {
            pos.x = (m.at.x - m.size.x).max(work.min.x);
        }
        if pos.y + m.size.y > work.max.y {
            pos.y = (m.at.y - m.size.y).max(work.min.y);
        }
        let mut close = false;
        let mut dirty = false;
        let mut measured = m.size;
        let root_ctx = ctx.clone();
        // The menu is a DirectX window drawn like the boxes.
        #[cfg(windows)]
        if let Some(mut hosts) = self.hosts.take() {
            let s = desktop::system_scale();
            let rect_px = [(pos.x * s).round() as i32, (pos.y * s).round() as i32, (m.size.x * s).round() as i32, (m.size.y * s).round() as i32];
            let force = self.panel_force;
            hosts.panel(MENU_PANEL, crate::host::PanelKind::Menu, "DesktopShepherd menu", rect_px, true, force, |pctx| {
                self.menu_body(pctx, &mut m, targets, &root_ctx, max_h, &mut close, &mut dirty, &mut measured);
            });
            if !m.rounded && m.frames >= 2 {
                m.rounded = hosts.panel_hwnd(MENU_PANEL).map(|h| desktop::round_window(h, 8.0)).unwrap_or(false) || m.frames > 30;
            }
            if close {
                hosts.close_panel(MENU_PANEL);
            }
            self.hosts = Some(hosts);
        }
        if (measured.y - m.size.y).abs() > 1.0 {
            m.size = measured;
            ctx.request_repaint();
        }
        if dirty {
            self.mark_dirty();
        }
        if !close {
            self.ui.menu = Some(m);
        }
    }

    /// The menu's contents (same for the DirectX windows).
    #[allow(clippy::too_many_arguments)]
    fn menu_body(
        &mut self,
        ctx: &egui::Context,
        m: &mut OpenMenu,
        targets: &[(u64, String, Vec<String>)],
        root_ctx: &egui::Context,
        max_h: f32,
        close: &mut bool,
        dirty: &mut bool,
        measured: &mut Vec2,
    ) {
        {
            m.frames += 1;
            if m.frames == 1 {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            match ctx.input(|i| i.viewport().focused) {
                Some(true) => m.was_focused = true,
                Some(false) if m.was_focused => *close = true,
                _ => {}
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
                *close = true;
            }
            let frame = egui::Frame::new()
                .fill(crate::theme::menu())
                .stroke(egui::Stroke::new(1.0_f32, crate::theme::line()))
                .inner_margin(egui::Margin::same(5));
            egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // A menu that fits looks as ever; one that doesn't gets a scroll bar that stays
                // in sight, so it's clear there is more below.
                let tall = m.tall;
                if tall {
                    ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
                }
                let bar = if tall { egui::scroll_area::ScrollBarVisibility::AlwaysVisible } else { egui::scroll_area::ScrollBarVisibility::AlwaysHidden };
                let mut area = ScrollArea::vertical().auto_shrink([false, false]).drag_to_scroll(false).scroll_bar_visibility(bar);
                // A new page starts at its top.
                if m.shown_page != m.page {
                    area = area.vertical_scroll_offset(0.0);
                    m.shown_page = m.page;
                }
                let h = area.show(ui, |ui| {
                    ui.set_width(m.size.x - 12.0 - if tall { ui.spacing().scroll.allocated_width() } else { 0.0 });
                    let top = ui.cursor().min.y;
                    self.ui.menu_at = m.at;
                    match m.target.clone() {
                        MenuTarget::Create => {
                            *close |= create_menu(ui, &mut self.actions);
                        }
                        MenuTarget::Fence(id) => {
                            let Layout { fences, .. } = &mut self.layout;
                            if let Some(f) = fences.iter_mut().find(|f| f.id == id) {
                                let (d, c) = fence_menu(ui, f, &mut self.ui, &mut m.page, &mut self.actions, root_ctx);
                                *dirty |= d;
                                *close |= c;
                            } else {
                                *close = true;
                            }
                        }
                        MenuTarget::Tab(id, t) => {
                            if let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == id) {
                                let (d, c) = tab_menu(ui, f, t, &mut self.ui);
                                *dirty |= d;
                                *close |= c;
                            } else {
                                *close = true;
                            }
                        }
                        MenuTarget::Item(id, path) => {
                            let from_auto = self.layout.fences.iter().find(|f| f.id == id).map(|f| f.auto_sort).unwrap_or(false);
                            if let Some(it) = self.items.get(&path.to_lowercase()).cloned() {
                                *close |= item_menu(ui, id, from_auto, &it, targets, &mut m.page, &mut self.actions);
                            } else {
                                *close = true;
                            }
                        }
                    }
                    ui.cursor().min.y - top + 12.0
                }).inner;
                let (height, tall_now) = menu_height(h, max_h);
                if tall_now != m.tall {
                    m.tall = tall_now;
                    ctx.request_repaint();
                }
                *measured = Vec2::new(m.size.x, height);
            });
        }
    }
}

/// The menu window's height for contents `content` points tall on a screen with room for
/// `max`, and whether the contents have to scroll.
fn menu_height(content: f32, max: f32) -> (f32, bool) {
    let want = content.max(40.0);
    (want.min(max), want > max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_scrolls_only_when_taller_than_the_screen() {
        assert_eq!(menu_height(300.0, 700.0), (300.0, false));
        assert_eq!(menu_height(700.0, 700.0), (700.0, false));
        assert_eq!(menu_height(930.0, 700.0), (700.0, true));
        assert_eq!(menu_height(10.0, 700.0), (40.0, false));
    }
}
