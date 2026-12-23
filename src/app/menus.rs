use super::*;

/// One row of the menu, as the keyboard sees it (separators, headings and notes are not rows).
#[derive(Clone, Copy)]
struct RowInfo {
    enabled: bool,
    /// The submenu the row opens.
    opens: Option<MenuPage>,
    /// The "Back" row at the top of a submenu.
    back: bool,
}

/// Where the highlight goes on a page just opened with the keyboard.
#[derive(Clone, Copy)]
enum Land {
    /// The first entry (after "Back").
    First,
    /// The row that leads to the submenu just left.
    Opener(MenuPage),
}

/// Which way a key moves the highlight.
#[derive(Clone, Copy)]
enum Step {
    Up,
    Down,
    First,
    Last,
}

/// What an open menu remembers for the keyboard.
#[derive(Default)]
pub(super) struct MenuNav {
    /// The highlighted row once a key has been pressed (None: the mouse is in charge).
    kb: Option<usize>,
    /// The rows of the page as drawn last.
    rows: Vec<RowInfo>,
    /// The row under the mouse: the first arrow key starts from it.
    hovered: Option<usize>,
    /// Enter or Space: the highlighted row is chosen while it is drawn.
    choose: bool,
    /// Enter or Space is still down (holding it must not choose again and again).
    choose_held: bool,
    /// Bring the highlighted row into view.
    reveal: bool,
    /// Where to put the highlight once the new page has been drawn.
    land: Option<Land>,
    /// Where the mouse was (screen points): it takes over only when it really moves.
    mouse_at: Option<Pos2>,
    /// The width the widest row drawn needs, texts in full.
    wanted: f32,
}

/// A menu grows with its texts up to this; past it they end in "…".
const MENU_MAX_W: f32 = 320.0;

/// The menu window's width: what its rows need (`wanted`, plus `edges` for the frame and scroll
/// bar), never narrower than it is now (no jumping between submenus) nor wider than the limit.
fn menu_width(now: f32, wanted: f32, edges: f32) -> f32 {
    (wanted + edges).min(MENU_MAX_W).max(now)
}

/// `text` on one line, ending in "…" when wider than `width`; also whether it was cut.
fn one_line(ui: &egui::Ui, text: &str, size: f32, color: Color32, width: f32) -> (std::sync::Arc<egui::Galley>, bool) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(job);
    let cut = galley.elided;
    (galley, cut)
}

/// The row the highlight goes to from `from`. `enabled` lists the page's rows in order (greyed ones
/// false). Up and Down skip greyed rows and go round at the ends.
fn next_row(enabled: &[bool], from: Option<usize>, step: Step) -> Option<usize> {
    let n = enabled.len();
    let from = from.filter(|&i| i < n);
    match step {
        Step::First => enabled.iter().position(|e| *e),
        Step::Last => enabled.iter().rposition(|e| *e),
        Step::Down => {
            let start = from.map_or(0, |i| i + 1);
            (0..n).map(|k| (start + k) % n).find(|&i| enabled[i])
        }
        Step::Up => {
            let start = from.unwrap_or(n);
            (1..=n).map(|k| (start + n - k) % n).find(|&i| enabled[i])
        }
    }
}

/// The row to highlight on a page just opened.
fn landing(rows: &[RowInfo], land: Land) -> Option<usize> {
    if let Land::Opener(child) = land {
        if let Some(i) = rows.iter().position(|r| r.opens == Some(child)) {
            return Some(i);
        }
    }
    rows.iter().position(|r| r.enabled && !r.back).or_else(|| rows.iter().position(|r| r.enabled))
}

/// Up / Down / Home / End move the highlight, Enter or Space chooses it, Right opens a submenu,
/// Left and Esc go back one level (Esc on the first level closes). Returns true to close the menu.
fn menu_keys(ctx: &egui::Context, nav: &mut MenuNav, page: &mut MenuPage) -> bool {
    use egui::Key;
    for event in ctx.input(|i| i.events.clone()) {
        let egui::Event::Key { key, pressed, modifiers, .. } = event else { continue };
        if matches!(key, Key::Enter | Key::Space) {
            // (egui's own "repeat" flag can be stale when the last menu closed with the key down.)
            let first = pressed && !nav.choose_held;
            nav.choose_held = pressed;
            if first && nav.kb.is_some() {
                nav.choose = true;
                break;
            }
            continue;
        }
        if !pressed || modifiers.ctrl || modifiers.alt {
            continue;
        }
        let step = match key {
            Key::ArrowUp => Some(Step::Up),
            Key::ArrowDown => Some(Step::Down),
            Key::Home => Some(Step::First),
            Key::End => Some(Step::Last),
            _ => None,
        };
        let to = if let Some(step) = step {
            let enabled: Vec<bool> = nav.rows.iter().map(|r| r.enabled).collect();
            nav.kb = next_row(&enabled, nav.kb.or(nav.hovered), step);
            nav.reveal = true;
            continue;
        } else if key == Key::ArrowRight {
            nav.kb.and_then(|i| nav.rows.get(i)).filter(|r| r.enabled).and_then(|r| r.opens).map(|to| (to, Land::First))
        } else if key == Key::ArrowLeft || key == Key::Escape {
            let up = parent_page(*page).map(|up| (up, Land::Opener(*page)));
            if up.is_none() && key == Key::Escape {
                return true;
            }
            up
        } else {
            None
        };
        if let Some((to, land)) = to {
            *page = to;
            nav.land = Some(land);
            nav.kb = None;
            nav.hovered = None;
            nav.rows.clear();
            break;
        }
    }
    false
}

/// A menu row's answer: clicked with the mouse, or chosen with the keyboard.
pub(super) struct RowResp {
    resp: egui::Response,
    chosen: bool,
}

impl RowResp {
    fn clicked(&self) -> bool {
        self.chosen || self.resp.clicked()
    }

    fn on_hover_text(mut self, text: &str) -> Self {
        self.resp = self.resp.on_hover_text(text);
        self
    }
}

/// A full-width menu row: icon, label, optional right-side mark (✓ or ›).
fn row(ui: &mut egui::Ui, nav: &mut MenuNav, icon_char: char, text: &str, mark: Option<char>, enabled: bool) -> RowResp {
    row_detail(ui, nav, icon_char, text, mark, "", enabled)
}

/// `row` with a faint `detail` on the right (a shortcut), which the label never runs into.
fn row_detail(ui: &mut egui::Ui, nav: &mut MenuNav, icon_char: char, text: &str, mark: Option<char>, detail: &str, enabled: bool) -> RowResp {
    let h = 34.0;
    // Not focusable: the menu moves its own highlight, egui's focus would choose a second row.
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), if enabled { Sense::CLICK } else { Sense::hover() });
    let i = nav.rows.len();
    nav.rows.push(RowInfo { enabled, opens: None, back: false });
    if resp.hovered() {
        nav.hovered = Some(i);
    }
    let lit = enabled && nav.kb.map_or(resp.hovered(), |k| k == i);
    if nav.reveal && nav.kb == Some(i) {
        ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
        if !ui.clip_rect().contains_rect(rect) {
            ui.ctx().request_repaint();
        }
    }
    let p = ui.painter();
    if lit {
        p.rect_filled(rect, egui::CornerRadius::same(4), crate::theme::hover());
    }
    let fg = if enabled { crate::theme::text() } else { crate::theme::disabled() };
    p.text(Pos2::new(rect.min.x + 14.0, rect.center().y), egui::Align2::LEFT_CENTER, icon_char.to_string(), FontId::proportional(16.0), fg);
    // What sits at the right end, and the room it takes from the label.
    let shown_detail = (!detail.is_empty()).then(|| p.layout_no_wrap(detail.to_string(), FontId::proportional(13.0), if enabled { crate::theme::faint() } else { fg }));
    let right = shown_detail.as_ref().map(|g| g.size().x + 12.0).or(mark.map(|_| 20.0)).unwrap_or(0.0);
    let full = p.layout_no_wrap(text.to_string(), FontId::proportional(14.0), fg).size().x;
    nav.wanted = nav.wanted.max(44.0 + full + right + 12.0);
    let (label, cut) = one_line(ui, text, 14.0, fg, (rect.width() - 44.0 - right - 8.0).max(20.0));
    p.galley(Pos2::new(rect.min.x + 44.0, rect.center().y - label.size().y / 2.0), label, fg);
    if let Some(g) = shown_detail {
        p.galley(Pos2::new(rect.max.x - 12.0 - g.size().x, rect.center().y - g.size().y / 2.0), g, fg);
    }
    if let Some(m) = mark {
        p.text(Pos2::new(rect.max.x - 12.0, rect.center().y), egui::Align2::RIGHT_CENTER, m.to_string(), FontId::proportional(12.0), fg);
    }
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::Default) } else { resp };
    let resp = if cut { resp.on_hover_text(text) } else { resp };
    RowResp { resp, chosen: enabled && nav.choose && nav.kb == Some(i) }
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

/// A row that opens the submenu `to`.
fn sub(ui: &mut egui::Ui, nav: &mut MenuNav, page: &mut MenuPage, icon_char: char, text: &str, to: MenuPage) {
    let i = nav.rows.len();
    let clicked = row(ui, nav, icon_char, text, Some(icon::CHEVRON), true).clicked();
    if let Some(r) = nav.rows.get_mut(i) {
        r.opens = Some(to);
    }
    if clicked {
        *page = to;
    }
}

fn check(ui: &mut egui::Ui, nav: &mut MenuNav, on: bool, text: &str) -> bool {
    row(ui, nav, if on { icon::CHECK } else { ' ' }, text, None, true).clicked()
}

/// The page "Back" leads to from `page` (None: the menu's first page).
fn parent_page(page: MenuPage) -> Option<MenuPage> {
    match page {
        MenuPage::Main => None,
        MenuPage::View | MenuPage::Sort | MenuPage::New | MenuPage::More | MenuPage::Output | MenuPage::Devices(_) | MenuPage::MoveTo => Some(MenuPage::Main),
        MenuPage::Desktop => Some(MenuPage::New),
        MenuPage::GroupWith | MenuPage::Pages | MenuPage::Shortcut => Some(MenuPage::More),
        MenuPage::MoveToTabs(_) => Some(MenuPage::MoveTo),
    }
}

fn back(ui: &mut egui::Ui, nav: &mut MenuNav, page: &mut MenuPage, title: &str) {
    let i = nav.rows.len();
    let clicked = row(ui, nav, icon::BACK, title, None, true).clicked();
    if let Some(r) = nav.rows.get_mut(i) {
        r.back = true;
    }
    if clicked {
        *page = parent_page(*page).unwrap_or(MenuPage::Main);
    }
    sep(ui);
}

pub(super) fn sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(r.x_range().shrink(4.0), r.center().y, egui::Stroke::new(1.0_f32, crate::theme::line()));
}

/// A small grey heading above a group of choices.
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.label(egui::RichText::new(text).size(12.0).color(crate::theme::faint()));
    });
}

/// Where "New folder or shortcut" puts things: a folder box's own folder, else the desktop.
fn new_files_title(fence: &Fence) -> &'static str {
    if fence.shown_folder().is_some() {
        t("Folder or shortcut in this folder")
    } else {
        t("Folder or shortcut on the desktop")
    }
}

/// The box menu. Returns (layout changed, close the menu).
#[allow(clippy::too_many_arguments)]
fn fence_menu(ui: &mut egui::Ui, nav: &mut MenuNav, fence: &mut Fence, st: &mut UiState, page: &mut MenuPage, actions: &mut Vec<Act>, ctx_for_box: &egui::Context) -> (bool, bool) {
    let mut dirty = false;
    let mut close = false;
    match *page {
        MenuPage::Main => {
            let has_settings = fence.widget.as_ref().and_then(|w| widgets::find(&w.kind)).map(|k| (k.make)().has_settings()).unwrap_or(false);
            // One entry: a widget's window opens on its own options and lists the look pages beside them.
            if has_settings {
                if row(ui, nav, icon::SETTINGS, t("Widget settings…"), None, true).clicked() {
                    actions.push(Act::WidgetSettings(fence.id));
                    close = true;
                }
            } else if row(ui, nav, icon::COLOR, t("Personalize…"), None, true).clicked() {
                actions.push(Act::Personalize(fence.id));
                close = true;
            }
            if row(ui, nav, icon::COPY, t("Copy look"), None, true).clicked() {
                st.copied_look = Some(Box::new(crate::model::LookPreset::from_fence("", fence).look));
                close = true;
            }
            if row(ui, nav, icon::PASTE, t("Paste look"), None, st.copied_look.is_some()).clicked() {
                actions.push(Act::PasteLook(fence.id));
                close = true;
            }
            if row(ui, nav, icon::RENAME, t("Rename"), None, true).clicked() {
                st.renaming = Some((fence.id, None, fence.name.clone()));
                st.box_cmds.push((fence.id, ViewportCommand::Focus));
                close = true;
            }
            let (ic_roll, label) = if fence.expanded { (icon::UP, t("Roll up")) } else { (icon::DOWN, t("Unroll")) };
            if row(ui, nav, ic_roll, label, None, true).clicked() {
                fence.expanded = !fence.expanded;
                st.hover_open.remove(&fence.id);
                ctx_for_box.request_repaint();
                dirty = true;
                close = true;
            }
            if row(ui, nav, icon::LOCK, t("Lock position and size"), fence.locked.then_some(icon::CHECK), true).clicked() {
                fence.locked = !fence.locked;
                dirty = true;
                close = true;
            }
            // What is in the box.
            if fence.widget.is_none() {
                sep(ui);
                sub(ui, nav, page, icon::VIEW, t("View"), MenuPage::View);
                sub(ui, nav, page, icon::SORT, t("Sort and group"), MenuPage::Sort);
                // Like the desktop's right-click menu: Paste, Paste shortcut, Undo.
                #[cfg(windows)]
                {
                    let has_files = crate::fileops::clipboard_has_files();
                    if row(ui, nav, icon::PASTE, t("Paste"), None, has_files).clicked() {
                        actions.push(Act::PasteHere { into: fence.id, shortcut: false });
                        close = true;
                    }
                    // Only while there are files to paste: the everyday menu stays short.
                    if has_files && row(ui, nav, icon::PASTE, t("Paste shortcut"), None, true).clicked() {
                        actions.push(Act::PasteHere { into: fence.id, shortcut: true });
                        close = true;
                    }
                    if row_detail(ui, nav, icon::UNDO, t("Undo"), None, t("Ctrl+Z"), crate::fileops::can_undo()).on_hover_text(t("Ctrl+Z on the desktop")).clicked() {
                        actions.push(Act::Undo);
                        close = true;
                    }
                    // Only right after an Undo: the everyday menu stays short.
                    if crate::fileops::can_redo() && row_detail(ui, nav, icon::REDO, t("Redo"), None, t("Ctrl+Y"), true).on_hover_text(t("Ctrl+Y on the desktop")).clicked() {
                        actions.push(Act::Redo);
                        close = true;
                    }
                }
            } else if fence.widget.as_ref().is_some_and(|w| w.kind == "media") {
                sep(ui);
                sub(ui, nav, page, '\u{E767}', t("Sound output"), MenuPage::Output);
            } else if fence.widget.as_ref().is_some_and(|w| w.kind == "laptop") {
                sep(ui);
                sub(ui, nav, page, '\u{E767}', t("Sound output"), MenuPage::Devices(false));
                sub(ui, nav, page, '\u{E720}', t("Sound input"), MenuPage::Devices(true));
            }
            sep(ui);
            sub(ui, nav, page, icon::ADD, t("New"), MenuPage::New);
            sub(ui, nav, page, icon::CHEVRON, t("More"), MenuPage::More);
            sep(ui);
            if row(ui, nav, icon::SEARCH, t("Search desktop"), None, true).clicked() {
                st.open_search = true;
                close = true;
            }
            if row(ui, nav, icon::SETTINGS, t("Settings"), None, true).clicked() {
                actions.push(Act::OpenManager);
                close = true;
            }
            sep(ui);
            if st.confirm_delete == Some(fence.id) {
                let r = row(ui, nav, icon::DELETE, t("Click again to delete (files stay)"), None, true);
                if r.clicked() {
                    actions.push(Act::DeleteFence(fence.id));
                    st.confirm_delete = None;
                    close = true;
                }
            } else if row(ui, nav, icon::DELETE, t("Delete box"), None, true).clicked() {
                st.confirm_delete = Some(fence.id);
            }
        }
        MenuPage::More => {
            back(ui, nav, page, t("More"));
            if fence.widget.is_none() {
                if fence.folder.is_some() {
                    if row(ui, nav, icon::AUTO, t("Sort into tabs by kind"), fence.kind_tabs.then_some(icon::CHECK), true)
                        .on_hover_text(t("Splits this folder's items into tabs (Apps, Files, Pictures…) using the sorting rules"))
                        .clicked()
                    {
                        fence.kind_tabs = !fence.kind_tabs;
                        fence.sel_tab = 0;
                        dirty = true;
                        close = true;
                    }
                    if row(ui, nav, icon::FOLDER, t("Open folders in File Explorer"), fence.open_in_explorer.then_some(icon::CHECK), true)
                        .on_hover_text(t("A double-clicked folder opens in a File Explorer window, not inside the box"))
                        .clicked()
                    {
                        fence.open_in_explorer = !fence.open_in_explorer;
                        // A subfolder shown now is left, so the box is back on its own folder.
                        if fence.open_in_explorer && fence.browse.is_some() {
                            actions.push(Act::Browse { id: fence.id, to: None });
                        }
                        dirty = true;
                        close = true;
                    }
                } else if fence.smart.is_none() && row(ui, nav, icon::AUTO, t("Auto-sort: gather everything else"), fence.auto_sort.then_some(icon::CHECK), true)
                    .on_hover_text(t("Shows every desktop item no other box holds, sorted into tabs by kind"))
                    .clicked()
                {
                    fence.auto_sort = !fence.auto_sort;
                    dirty = true;
                    close = true;
                }
                if row(ui, nav, icon::REMOVE, t("Hide when empty"), fence.hide_when_empty.then_some(icon::CHECK), true).on_hover_text(t("The box disappears while it holds nothing, and comes back when something arrives")).clicked() {
                    fence.hide_when_empty = !fence.hide_when_empty;
                    dirty = true;
                    close = true;
                }
            }
            sub(ui, nav, page, icon::TAB, t("Move to page"), MenuPage::Pages);
            if st.box_names.len() > 1 {
                sub(ui, nav, page, icon::GROUP, t("Group with"), MenuPage::GroupWith);
            }
            if st.groups.iter().any(|(members, _)| members.iter().any(|(id, _)| *id == fence.id)) && row(ui, nav, icon::REMOVE, t("Remove from group"), None, true).clicked() {
                actions.push(Act::Ungroup(fence.id));
                close = true;
            }
            sub(ui, nav, page, icon::CHEVRON, t("Keyboard shortcut"), MenuPage::Shortcut);
        }
        MenuPage::View => {
            back(ui, nav, page, t("View"));
            for (v, label) in [(fv_layout::VIEW_ICONS, t("Icons")), (fv_layout::VIEW_DETAILS, t("Details"))] {
                if check(ui, nav, fence.view == v, label) {
                    fence.view = v;
                    dirty = true;
                    close = true;
                }
            }
            sep(ui);
            for (s, label) in [(32, t("Small icons")), (48, t("Medium icons")), (96, t("Large icons"))] {
                if check(ui, nav, fence.icon_size == s, label) {
                    fence.icon_size = s;
                    dirty = true;
                    close = true;
                }
            }
            sep(ui);
            for (v, label) in [(0u8, t("Scroll when icons don't fit")), (1, t("Pages with dots when icons don't fit"))] {
                if check(ui, nav, fence.overflow == v, label) {
                    fence.overflow = v;
                    dirty = true;
                    close = true;
                }
            }
        }
        MenuPage::Sort => {
            back(ui, nav, page, t("Sort and group"));
            heading(ui, t("Sort by"));
            for (k, label) in [(SortKind::Manual, t("As I arrange them")), (SortKind::Name, t("Name")), (SortKind::Size, t("Size")), (SortKind::Type, t("Item type")), (SortKind::Modified, t("Date modified")), (SortKind::OpenCount, t("Times opened"))] {
                if check(ui, nav, fence.sort == k, label) {
                    fence.sort = k;
                    dirty = true;
                    close = true;
                }
            }
            if fence.sort != SortKind::Manual {
                sep(ui);
                if check(ui, nav, fence.sort_reverse, t("Reverse order")) {
                    fence.sort_reverse = !fence.sort_reverse;
                    dirty = true;
                    close = true;
                }
            }
            sep(ui);
            heading(ui, t("Group by"));
            for (g, label) in group_choices() {
                if check(ui, nav, fence.group_by == g, label) {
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
            back(ui, nav, page, t("Sound output"));
            if crate::audio::want_devices() {
                crate::widgets::media_wake();
            }
            let cur = crate::audio::current();
            let default_id = cur.as_ref().map(|v| v.device_id.clone()).unwrap_or_default();
            let devices = cur.map(|v| v.devices).unwrap_or_default();
            let names: Vec<String> = devices.iter().map(|(_, n)| n.clone()).collect();
            for (id, name) in &devices {
                if check(ui, nav, *id == default_id, &short_device_name(name, &names)) {
                    crate::audio::set_default(id);
                    crate::widgets::media_wake();
                    close = true;
                }
            }
            sep(ui);
            if row(ui, nav, icon::SETTINGS, t("Sound settings…"), None, true).clicked() {
                crate::audio::open_sound_settings();
                close = true;
            }
        }
        MenuPage::Devices(input) => {
            back(ui, nav, page, if input { t("Sound input") } else { t("Sound output") });
            crate::audio::refresh_device_list(input);
            let (default_id, devices) = crate::audio::device_list(input);
            let names: Vec<String> = devices.iter().map(|(_, n)| n.clone()).collect();
            for (id, name) in &devices {
                if check(ui, nav, *id == default_id, &short_device_name(name, &names)) {
                    crate::audio::set_default_device(id, input);
                    close = true;
                }
            }
            sep(ui);
            if row(ui, nav, icon::SETTINGS, t("Sound settings…"), None, true).clicked() {
                crate::audio::open_sound_settings();
                close = true;
            }
        }
        MenuPage::Shortcut => {
            back(ui, nav, page, t("Keyboard shortcut"));
            for n in 0..=9u8 {
                let label = if n == 0 { t("None").to_string() } else { format!("Ctrl+Alt+F{}", n + 1) };
                if check(ui, nav, fence.hotkey == n, &label) {
                    actions.push(Act::SetBoxHotkey(fence.id, n));
                    close = true;
                }
            }
            ui.label(egui::RichText::new(t("Brings the box into view; pressed again, rolls it up or down.")).size(11.5).color(crate::theme::faint()));
        }
        MenuPage::GroupWith => {
            back(ui, nav, page, t("Group with"));
            ui.label(egui::RichText::new(t("The box you pick joins this one and takes its place. A strip of names switches between them.")).size(11.5).color(crate::theme::faint()));
            let mine = st.groups.iter().find(|(members, _)| members.iter().any(|(id, _)| *id == fence.id)).map(|(m, _)| m.clone()).unwrap_or_default();
            for (id, name) in st.box_names.clone() {
                if id == fence.id {
                    continue;
                }
                if check(ui, nav, mine.iter().any(|(m, _)| *m == id), &name) {
                    actions.push(Act::GroupWith { keep: fence.id, join: id });
                    close = true;
                }
            }
        }
        MenuPage::Pages => {
            back(ui, nav, page, t("Move to page"));
            for p in 0..st.page_count {
                let label = if p == st.current_page { tf("Page {} (shown now)", &[&(p + 1)]) } else { tf("Page {}", &[&(p + 1)]) };
                if check(ui, nav, fence.page == p, &label) {
                    fence.page = p;
                    dirty = true;
                    close = true;
                }
            }
            sep(ui);
            if row(ui, nav, icon::ADD, t("New page"), None, true).clicked() {
                fence.page = st.page_count;
                dirty = true;
                close = true;
            }
            ui.label(egui::RichText::new(t("Switch pages with Ctrl+Alt+PageDown / PageUp or the tray icon.")).size(11.5).color(crate::theme::faint()));
        }
        MenuPage::New => {
            back(ui, nav, page, t("New"));
            if fence.widget.is_none() && !fence.rule_tabs() && row(ui, nav, icon::TAB, t("Tab"), None, true).clicked() {
                let n = fence.tabs.len() + 1;
                fence.tabs.push(Tab { name: tf("Tab {}", &[&n]), items: vec![] });
                fence.sel_tab = fence.tabs.len() - 1;
                dirty = true;
                close = true;
            }
            let before = actions.len();
            if row(ui, nav, icon::VIEW, t("Box"), None, true).clicked() {
                actions.push(Act::NewFence { auto: false });
                close = true;
            }
            if row(ui, nav, icon::AUTO, t("Auto-sort box"), None, true).on_hover_text(t("Collects every desktop item no other box holds, sorted into tabs by kind")).clicked() {
                actions.push(Act::NewFence { auto: true });
                close = true;
            }
            if row(ui, nav, icon::FOLDER, t("Folder box…"), None, true).on_hover_text(t("A box that shows what is in a folder, live")).clicked() {
                actions.push(Act::NewFolderBox);
                close = true;
            }
            if row(ui, nav, icon::SEARCH, t("Smart box…"), None, true).on_hover_text(t("A box that searches a folder and the folders inside it, live")).clicked() {
                actions.push(Act::NewSmartBox);
                close = true;
            }
            if row(ui, nav, icon::GAME, t("Games box"), None, true).on_hover_text(t("A box that fills itself with the games installed from Steam, Epic, GOG, Ubisoft, the EA app and the Xbox app")).clicked() {
                actions.push(Act::NewGamesBox);
                close = true;
            }
            if row(ui, nav, icon::ADD, t("Draw a new box…"), None, true).on_hover_text(t("Drag a rectangle anywhere on the screen (Ctrl+Alt+B)")).clicked() {
                st.start_draw = true;
                close = true;
            }
            // Created next to where the menu was opened.
            if actions.len() > before {
                st.new_place = Some((NewPlace::At(st.menu_at), Instant::now()));
            }
            if fence.widget.is_none() {
                sub(ui, nav, page, icon::FOLDER, new_files_title(fence), MenuPage::Desktop);
            }
            sep(ui);
            if row(ui, nav, '\u{E71D}', t("Widget…"), None, true).clicked() {
                st.new_place = Some((NewPlace::At(st.menu_at), Instant::now()));
                actions.push(Act::OpenGallery);
                close = true;
            }
        }
        // A new folder or file in this box (on the desktop, or in a folder box's folder), named
        // straight away like on the desktop.
        MenuPage::Desktop => {
            back(ui, nav, page, new_files_title(fence));
            if row(ui, nav, icon::FOLDER, t("Folder"), None, true).on_hover_text(t("Ctrl+Shift+N on the desktop")).clicked() {
                actions.push(Act::NewFile { folder: true, in_box: fence.id });
                close = true;
            }
            if row(ui, nav, icon::DOCUMENT, t("Text document"), None, true).clicked() {
                actions.push(Act::NewFile { folder: false, in_box: fence.id });
                close = true;
            }
            if row(ui, nav, icon::OPEN, t("Shortcut to a file…"), None, true).clicked() {
                actions.push(Act::NewShortcut { folder: false, in_box: fence.id });
                close = true;
            }
            if row(ui, nav, icon::FOLDER, t("Shortcut to a folder…"), None, true).clicked() {
                actions.push(Act::NewShortcut { folder: true, in_box: fence.id });
                close = true;
            }
        }
        MenuPage::MoveTo | MenuPage::MoveToTabs(_) => *page = MenuPage::Main,
    }
    (dirty, close)
}

/// The menu after drawing a rectangle: what to create in it. Returns true to close the menu.
fn create_menu(ui: &mut egui::Ui, nav: &mut MenuNav, actions: &mut Vec<Act>) -> bool {
    let mut close = false;
    if row(ui, nav, icon::VIEW, t("Box"), None, true).clicked() {
        actions.push(Act::NewFence { auto: false });
        close = true;
    }
    if row(ui, nav, icon::FOLDER, t("Folder box…"), None, true).clicked() {
        actions.push(Act::NewFolderBox);
        close = true;
    }
    if row(ui, nav, icon::SEARCH, t("Smart box…"), None, true).on_hover_text(t("A box that searches a folder and the folders inside it, live")).clicked() {
        actions.push(Act::NewSmartBox);
        close = true;
    }
    if row(ui, nav, icon::GAME, t("Games box"), None, true).on_hover_text(t("A box that fills itself with the games installed from Steam, Epic, GOG, Ubisoft, the EA app and the Xbox app")).clicked() {
        actions.push(Act::NewGamesBox);
        close = true;
    }
    sep(ui);
    if row(ui, nav, '\u{E71D}', t("Widget…"), None, true).clicked() {
        actions.push(Act::OpenGallery);
        close = true;
    }
    close
}

fn tab_menu(ui: &mut egui::Ui, nav: &mut MenuNav, fence: &mut Fence, tab: usize, st: &mut UiState) -> (bool, bool) {
    let mut dirty = false;
    let mut close = false;
    if row(ui, nav, icon::RENAME, t("Rename tab"), None, true).clicked() {
        if let Some(t) = fence.tabs.get(tab) {
            st.renaming = Some((fence.id, Some(tab), crate::i18n::box_tab_name(&t.name, false)));
            st.box_cmds.push((fence.id, ViewportCommand::Focus));
        }
        close = true;
    }
    if row(ui, nav, icon::TAB, t("New tab"), None, true).clicked() {
        let n = fence.tabs.len() + 1;
        fence.tabs.push(Tab { name: tf("Tab {}", &[&n]), items: vec![] });
        fence.sel_tab = fence.tabs.len() - 1;
        dirty = true;
        close = true;
    }
    let can_delete = fence.tabs.len() > 1;
    if row(ui, nav, icon::DELETE, t("Delete tab"), None, can_delete).on_hover_text(t("Its items go back to the desktop")).clicked() && can_delete {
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
#[allow(clippy::too_many_arguments)]
fn item_menu(ui: &mut egui::Ui, nav: &mut MenuNav, from: u64, from_auto: bool, it: &DeskItem, targets: &[(u64, String, Vec<String>)], page: &mut MenuPage, actions: &mut Vec<Act>) -> bool {
    let mut close = false;
    match *page {
        MenuPage::MoveTo => {
            back(ui, nav, page, t("Move to"));
            for (id, name, tabs) in targets {
                if tabs.len() > 1 {
                    sub(ui, nav, page, icon::VIEW, name, MenuPage::MoveToTabs(*id));
                } else if row(ui, nav, icon::VIEW, name, None, *id != from || from_auto).clicked() {
                    actions.push(Act::MoveItem { path: it.path.clone(), to: *id, tab: 0 });
                    close = true;
                }
            }
            sep(ui);
            if row(ui, nav, icon::ADD, t("New box"), None, true).clicked() {
                actions.push(Act::MoveToNewFence { path: it.path.clone() });
                close = true;
            }
        }
        MenuPage::MoveToTabs(id) => {
            back(ui, nav, page, t("Move to"));
            if let Some((_, _, tabs)) = targets.iter().find(|t| t.0 == id) {
                for (ti, tn) in tabs.iter().enumerate() {
                    if row(ui, nav, icon::TAB, &crate::i18n::box_tab_name(tn, false), None, true).clicked() {
                        actions.push(Act::MoveItem { path: it.path.clone(), to: id, tab: ti });
                        close = true;
                    }
                }
            }
        }
        _ if crate::games::is_game_path(&it.path) => {
            // A game found by a store: play it, look at its folder, or hide it from this box.
            if row(ui, nav, icon::OPEN, t("Play game"), None, true).clicked() {
                desktop::open_item(&it.path);
                actions.push(Act::Opened(it.path.clone()));
                close = true;
            }
            if let Some(folder) = crate::games::folder_of(&it.path) {
                if row(ui, nav, icon::FOLDER, t("Open game folder"), None, true).clicked() {
                    desktop::open_item(&folder.to_string_lossy());
                    close = true;
                }
            }
            sep(ui);
            if row(ui, nav, icon::REMOVE, t("Hide from this box"), None, true).on_hover_text(t("It can be shown again in this box's settings")).clicked() {
                actions.push(Act::HideGame { from, path: it.path.clone() });
                close = true;
            }
        }
        _ => {
            let r = row(ui, nav, icon::OPEN, t("Open"), None, true);
            if r.clicked() {
                desktop::open_item(&it.path);
                actions.push(Act::Opened(it.path.clone()));
                close = true;
            }
            if row(ui, nav, icon::FOLDER, t("Open file location"), None, true).clicked() {
                desktop::show_in_folder(&it.path);
                close = true;
            }
            sep(ui);
            sub(ui, nav, page, icon::MOVE, t("Move to"), MenuPage::MoveTo);
            if !from_auto && row(ui, nav, icon::REMOVE, t("Remove from this box"), None, true).clicked() {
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
        if (measured - m.size).length() > 1.0 {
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
            if ctx.input(|i| i.viewport().close_requested()) {
                *close = true;
            }
            // The mouse takes the highlight back only when it really moves (the menu changing size
            // under a resting pointer is not a move).
            let cursor = desktop::cursor_points(desktop::system_scale());
            if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_)))) && m.nav.mouse_at.zip(cursor).is_some_and(|(was, now)| was.distance(now) > 0.5) {
                m.nav.kb = None;
            }
            m.nav.mouse_at = cursor;
            *close |= menu_keys(ctx, &mut m.nav, &mut m.page);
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
                    let bar_width = if tall { ui.spacing().scroll.allocated_width() } else { 0.0 };
                    ui.set_width(m.size.x - 12.0 - bar_width);
                    let top = ui.cursor().min.y;
                    self.ui.menu_at = m.at;
                    let drawn = m.page;
                    m.nav.rows.clear();
                    m.nav.hovered = None;
                    m.nav.wanted = 0.0;
                    match m.target.clone() {
                        MenuTarget::Create => {
                            *close |= create_menu(ui, &mut m.nav, &mut self.actions);
                        }
                        MenuTarget::Fence(id) => {
                            let Layout { fences, .. } = &mut self.layout;
                            if let Some(f) = fences.iter_mut().find(|f| f.id == id) {
                                let (d, c) = fence_menu(ui, &mut m.nav, f, &mut self.ui, &mut m.page, &mut self.actions, root_ctx);
                                *dirty |= d;
                                *close |= c;
                            } else {
                                *close = true;
                            }
                        }
                        MenuTarget::Tab(id, t) => {
                            if let Some(f) = self.layout.fences.iter_mut().find(|f| f.id == id) {
                                let (d, c) = tab_menu(ui, &mut m.nav, f, t, &mut self.ui);
                                *dirty |= d;
                                *close |= c;
                            } else {
                                *close = true;
                            }
                        }
                        MenuTarget::Item(id, path) => {
                            let from_auto = self.layout.fences.iter().find(|f| f.id == id).map(|f| f.auto_sort).unwrap_or(false);
                            if let Some(it) = self.items.get(&path.to_lowercase()).cloned() {
                                *close |= item_menu(ui, &mut m.nav, id, from_auto, &it, targets, &mut m.page, &mut self.actions);
                            } else {
                                *close = true;
                            }
                        }
                    }
                    let height = ui.cursor().min.y - top + 12.0;
                    m.nav.choose = false;
                    m.nav.reveal = false;
                    if m.page != drawn {
                        // A row opened another page. With the keyboard in use the highlight follows.
                        if m.nav.kb.take().is_some() {
                            m.nav.land = Some(if parent_page(drawn) == Some(m.page) { Land::Opener(drawn) } else { Land::First });
                        }
                        ctx.request_repaint();
                    } else if let Some(land) = m.nav.land.take() {
                        m.nav.kb = landing(&m.nav.rows, land);
                        m.nav.reveal = true;
                        ctx.request_repaint();
                    }
                    (height, bar_width)
                }).inner;
                let (h, bar_width) = h;
                let (height, tall_now) = menu_height(h, max_h);
                if tall_now != m.tall {
                    m.tall = tall_now;
                    ctx.request_repaint();
                }
                *measured = Vec2::new(menu_width(m.size.x, m.nav.wanted, 12.0 + bar_width), height);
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

    #[test]
    fn a_menu_grows_with_its_texts_up_to_a_limit() {
        assert_eq!(menu_width(270.0, 200.0, 12.0), 270.0);
        assert_eq!(menu_width(270.0, 290.0, 12.0), 302.0);
        assert_eq!(menu_width(270.0, 500.0, 12.0), 320.0);
        assert_eq!(menu_width(302.0, 200.0, 12.0), 302.0);
    }

    #[test]
    fn arrows_skip_greyed_rows_and_go_round() {
        let rows = [false, true, false, true, true, false];
        assert_eq!(next_row(&rows, None, Step::Down), Some(1));
        assert_eq!(next_row(&rows, None, Step::Up), Some(4));
        assert_eq!(next_row(&rows, Some(1), Step::Down), Some(3));
        assert_eq!(next_row(&rows, Some(4), Step::Down), Some(1));
        assert_eq!(next_row(&rows, Some(1), Step::Up), Some(4));
        // From a greyed row (the mouse was over it) and from a row that is gone.
        assert_eq!(next_row(&rows, Some(2), Step::Down), Some(3));
        assert_eq!(next_row(&rows, Some(9), Step::Down), Some(1));
        assert_eq!(next_row(&rows, Some(3), Step::First), Some(1));
        assert_eq!(next_row(&rows, Some(3), Step::Last), Some(4));
        assert_eq!(next_row(&[false, false], None, Step::Down), None);
        assert_eq!(next_row(&[], Some(0), Step::Up), None);
    }

    #[test]
    fn a_new_page_highlights_the_first_entry_or_the_way_back() {
        let back = RowInfo { enabled: true, opens: None, back: true };
        let entry = RowInfo { enabled: true, opens: None, back: false };
        let new_files = RowInfo { enabled: true, opens: Some(MenuPage::Desktop), back: false };
        let greyed = RowInfo { enabled: false, opens: None, back: false };
        assert_eq!(landing(&[back, greyed, entry, new_files], Land::First), Some(2));
        assert_eq!(landing(&[back, entry, new_files], Land::Opener(MenuPage::Desktop)), Some(2));
        assert_eq!(landing(&[back, entry], Land::Opener(MenuPage::Pages)), Some(1));
        assert_eq!(landing(&[back, greyed], Land::First), Some(0));
    }
}
