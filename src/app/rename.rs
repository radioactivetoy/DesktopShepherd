use super::*;

/// The rename window's state (F2).
#[derive(Default)]
pub(super) struct RenameState {
    /// The item being renamed.
    path: String,
    /// The new name as typed (without a hidden extension).
    text: String,
    was_focused: bool,
    /// The whole name was selected once (typing replaces it, like Explorer).
    selected_once: bool,
    /// Characters selected at first (the name without a showing extension).
    select_chars: usize,
}

/// The name field under an icon being renamed (F2): Enter or a click elsewhere keeps the new name,
/// Esc cancels. The whole name is selected at first, like Explorer.
pub(super) fn rename_in_place(ui: &mut egui::Ui, st: &mut UiState, actions: &mut Vec<Act>, rect: Rect, align: Align, style: &fv::TextStyle) {
    let Some(mut r) = st.icon_rename.take() else { return };
    let font = FontId::new(style.size, style.family.clone());
    ui.painter().rect_filled(rect, egui::CornerRadius::same(2), Color32::from_rgb(32, 32, 35));
    ui.painter().rect_stroke(rect, egui::CornerRadius::same(2), egui::Stroke::new(1.0_f32, Color32::from_rgb(0, 120, 215)), egui::StrokeKind::Inside);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(3.0, 2.0))));
    let out = egui::TextEdit::singleline(&mut r.text)
        .font(font)
        .frame(false)
        .horizontal_align(align)
        .text_color(Color32::WHITE)
        .desired_width(rect.width() - 6.0)
        .show(&mut child);
    let te = out.response.clone();
    if !r.selected_once {
        let mut state = out.state;
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(r.select_chars.min(r.text.chars().count())));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), te.id);
        r.selected_once = true;
    }
    let window_focused = ui.input(|i| i.viewport().focused.unwrap_or(false));
    if window_focused {
        r.had_focus = true;
    }
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    let clicked_elsewhere = ui.input(|i| i.pointer.any_pressed()) && !ui.rect_contains_pointer(rect);
    if esc {
        desktop::focus_desktop();
    } else if enter || clicked_elsewhere || (r.had_focus && !window_focused) {
        actions.push(Act::RenameItem { path: r.path, name: r.text });
    } else {
        if !te.has_focus() {
            te.request_focus();
        }
        st.icon_rename = Some(r);
    }
}

/// Whether an icon's shown name includes its extension: the shown name is the real file name.
/// (With extensions hidden, "notes.txt.txt" shows as "notes.txt": the name ends in ".txt" but the
/// extension is still hidden, so the shown name can't be judged by its ending.)
fn ext_shown(it: &DeskItem) -> bool {
    let p = std::path::Path::new(&it.path);
    !it.is_dir && p.extension().is_some() && p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&it.name))
}

/// How many characters of an icon's shown name are the name itself: all of it, or without the
/// extension when the extension shows ("report.txt" -> 6), so renaming selects just that part
/// like File Explorer.
pub(super) fn name_part_chars(it: &DeskItem) -> usize {
    let n = it.name.chars().count();
    let ext = std::path::Path::new(&it.path).extension().map(|e| e.to_string_lossy().chars().count()).unwrap_or(0);
    if ext_shown(it) && n > ext + 1 {
        n - ext - 1
    } else {
        n
    }
}

/// The real file name after renaming to `new_name`. A hidden extension is kept; a shortcut
/// (.lnk, .url, .pif) always keeps its extension even when it shows and was edited away, or it
/// would stop being a shortcut.
fn file_name_after_rename(new_name: &str, real_ext: &str, is_dir: bool, shown_with_ext: bool) -> String {
    if is_dir || real_ext.is_empty() {
        return new_name.to_string();
    }
    let suffix = format!(".{}", real_ext.to_lowercase());
    let shortcut = matches!(real_ext.to_lowercase().as_str(), "lnk" | "url" | "pif");
    if shown_with_ext && !(shortcut && !new_name.to_lowercase().ends_with(&suffix)) {
        new_name.to_string()
    } else {
        format!("{new_name}.{real_ext}")
    }
}

impl DeskApp {
    /// The name of a folder or file just made with New is edited once its box shows it.
    pub(super) fn rename_new_when_shown(&mut self) {
        let Some((path, at)) = self.pending_rename.clone() else { return };
        if at.elapsed() > Duration::from_secs(10) {
            self.pending_rename = None;
            return;
        }
        let key = path.to_lowercase();
        let shown = self.items.contains_key(&key) && self.ui.grid_order.values().any(|(order, _, _)| order.iter().any(|p| p.eq_ignore_ascii_case(&path)));
        if shown {
            self.pending_rename = None;
            self.ui.selection.clear();
            self.ui.selection.insert(key);
            self.ui.selected = Some(path);
            self.start_rename();
        } else {
            crate::runloop::wake_after(Duration::from_millis(200));
        }
    }

    /// F2: a small window to rename the selected item.
    pub(super) fn start_rename(&mut self) {
        let Some(p) = self.ui.selected.clone() else { return };
        if desktop::is_virtual(&p) {
            return; // the Recycle Bin keeps its name
        }
        let Some(it) = self.items.get(&p.to_lowercase()) else { return };
        if let Some((box_id, _, _)) = self.active_box() {
            self.ui.icon_rename = Some(IconRename { path: it.path.clone(), box_id, text: it.name.clone(), selected_once: false, had_focus: false, select_chars: name_part_chars(it) });
            self.ui.box_cmds.push((box_id, ViewportCommand::Focus));
            self.redraw_all = true;
            return;
        }
        self.rename = Some(RenameState { path: it.path.clone(), text: it.name.clone(), was_focused: false, selected_once: false, select_chars: name_part_chars(it) });
    }

    /// A file got a new name or place (`old` -> `new`): every box that lists it follows, so the
    /// icon keeps its box, tab and position (and its open count). `same_file`: only the letter
    /// case changed.
    pub(super) fn repoint_item(&mut self, old: &str, new: &str, same_file: bool) {
        for f in &mut self.layout.fences {
            for t in &mut f.tabs {
                // A box may still list a deleted file with the new name (kept in case it comes
                // back): the renamed file takes its place, keeping the renamed icon's position.
                if !same_file && t.items.iter().any(|p| p.eq_ignore_ascii_case(old)) {
                    t.items.retain(|p| !p.eq_ignore_ascii_case(new));
                }
                for p in &mut t.items {
                    if p.eq_ignore_ascii_case(old) {
                        *p = new.to_string();
                    }
                }
            }
        }
        if let Some(c) = self.layout.open_counts.remove(&old.to_lowercase()) {
            self.layout.open_counts.insert(new.to_lowercase(), c);
        }
    }

    /// Ctrl+Z put files back to their old name or place: the boxes follow (see `repoint_item`).
    pub(super) fn follow_undone(&mut self) {
        #[cfg(windows)]
        for (now, back) in crate::fileops::take_undone() {
            let same = now.eq_ignore_ascii_case(&back);
            self.repoint_item(&now, &back, same);
            self.mark_dirty();
        }
        #[cfg(windows)]
        if crate::fileops::take_redo_refused() {
            self.note = Some((t("Couldn't redo: the files have changed since.").to_string(), Instant::now()));
            self.redraw_all = true;
        }
    }

    /// Renames the file, keeping a hidden extension, and updates every box that holds it.
    pub(super) fn finish_rename(&mut self, path: &str, new_name: &str) {
        // Windows drops dots and spaces at the end of a name: do it here so the boxes keep the
        // real name; device names (CON, NUL, COM1…) can't be file names.
        let new_name = new_name.trim().trim_end_matches(['.', ' ']);
        let reserved = {
            let base = new_name.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
            matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                || ((base.starts_with("COM") || base.starts_with("LPT")) && base.len() == 4 && base[3..].chars().all(|c| c.is_ascii_digit() && c != '0'))
        };
        let Some(it) = self.items.get(&path.to_lowercase()).cloned() else { return };
        if new_name == it.name {
            return; // nothing changes
        }
        if new_name.is_empty() || reserved || new_name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            self.note = Some((t("Couldn't rename: the name has characters Windows doesn't allow.").to_string(), Instant::now()));
            self.redraw_all = true;
            crate::runloop::wake_after(Duration::ZERO);
            return;
        }
        let old = std::path::Path::new(&it.path);
        let Some(dir) = old.parent() else { return };
        // The extension comes from the real path (the item's `ext` is lower-cased).
        let real_ext = old.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
        // A name shown with its extension was edited whole; a hidden extension is kept.
        let shown_with_ext = ext_shown(&it);
        let file = file_name_after_rename(new_name, &real_ext, it.is_dir, shown_with_ext);
        let new_path = dir.join(file);
        // Only the letter case changes ("foo" -> "Foo"): the "existing" file is this one.
        let same_file = new_path.to_string_lossy().to_lowercase() == it.path.to_lowercase();
        if same_file && new_path.to_string_lossy() == it.path.as_str() {
            return; // nothing changes
        }
        if new_path.exists() && !same_file {
            storage::log_line(&format!("rename: {} already exists", new_path.display()));
            self.note = Some((t("Couldn't rename: a file with that name already exists.").to_string(), Instant::now()));
            self.redraw_all = true;
            crate::runloop::wake_after(Duration::ZERO);
            return;
        }
        if let Err(e) = std::fs::rename(old, &new_path) {
            storage::log_line(&format!("rename failed: {e}"));
            self.note = Some((t("Couldn't rename: Windows refused (the file may be open).").to_string(), Instant::now()));
            self.redraw_all = true;
            crate::runloop::wake_after(Duration::ZERO);
            return;
        }
        let new_s = new_path.to_string_lossy().to_string();
        #[cfg(windows)]
        crate::fileops::push_undo(crate::fileops::Undo { renamed: Some((old.to_string_lossy().to_string(), new_s.clone())), ..Default::default() });
        self.repoint_item(&it.path, &new_s, same_file);
        self.select_one(new_s);
        self.mark_dirty();
        let _ = self.scan_wake.send(());
    }

    #[cfg(windows)]
    pub(super) fn show_rename(&mut self, ctx: &egui::Context) {
        let Some(mut r) = self.rename.take() else { return };
        let scale = desktop::system_scale();
        let [sw, sh] = desktop::primary_screen_points();
        let (w, h) = (440.0_f32.min(sw - 40.0), 96.0);
        let (x, y) = (((sw - w) / 2.0).max(0.0), (sh * 0.2).max(0.0));
        let rect_px = [(x * scale) as i32, (y * scale) as i32, (w * scale) as i32, (h * scale) as i32];
        let mut close = false;
        let mut done: Option<String> = None;
        let force = self.panel_force;
        if let Some(mut hosts) = self.hosts.take() {
            hosts.panel(RENAME_PANEL, crate::host::PanelKind::Menu, "DesktopShepherd rename", rect_px, true, force, |pctx| {
                match pctx.input(|i| i.viewport().focused) {
                    Some(true) => r.was_focused = true,
                    Some(false) if r.was_focused => close = true,
                    _ => {}
                }
                let (esc, enter) = pctx.input(|i| (i.key_pressed(egui::Key::Escape) || i.viewport().close_requested(), i.key_pressed(egui::Key::Enter)));
                if esc {
                    close = true;
                }
                if enter {
                    done = Some(r.text.clone());
                }
                let frame = egui::Frame::new().fill(crate::theme::card()).stroke(egui::Stroke::new(1.0_f32, crate::theme::line())).inner_margin(egui::Margin::same(12));
                egui::CentralPanel::default().frame(frame).show(pctx, |ui| {
                    ui.label(egui::RichText::new(t("Rename")).size(13.0).color(crate::theme::soft()));
                    let out = egui::TextEdit::singleline(&mut r.text).font(FontId::proportional(16.0)).desired_width(f32::INFINITY).show(ui);
                    let te = out.response.clone();
                    if !r.selected_once {
                        // Select the whole name, so typing replaces it.
                        let mut state = out.state;
                        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(r.select_chars.min(r.text.chars().count())));
                        state.cursor.set_char_range(Some(all));
                        state.store(ui.ctx(), te.id);
                        r.selected_once = true;
                    }
                    if !te.has_focus() && !close && done.is_none() {
                        te.request_focus();
                    }
                    ui.label(egui::RichText::new(t("Enter renames, Esc cancels.")).size(11.5).color(crate::theme::faint()));
                });
            });
            if close || done.is_some() {
                hosts.close_panel(RENAME_PANEL);
            }
            self.hosts = Some(hosts);
        }
        let _ = ctx;
        if let Some(name) = done {
            self.finish_rename(&r.path.clone(), &name);
        } else if !close {
            self.rename = Some(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str, name: &str, is_dir: bool) -> DeskItem {
        DeskItem {
            path: path.into(),
            name: name.into(),
            category: crate::model::Category::of("", is_dir),
            ext: std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default(),
            is_dir,
            on_desktop: true,
            size: 0,
            modified: 0,
            hidden: false,
        }
    }

    #[test]
    fn shortcut_keeps_its_extension() {
        assert_eq!(file_name_after_rename("Game", "lnk", false, false), "Game.lnk");
        assert_eq!(file_name_after_rename("Game", "lnk", false, true), "Game.lnk");
        assert_eq!(file_name_after_rename("Game.LNK", "lnk", false, true), "Game.LNK");
        assert_eq!(file_name_after_rename("Game", "txt", false, true), "Game");
        assert_eq!(file_name_after_rename("Game", "txt", false, false), "Game.txt");
        assert_eq!(file_name_after_rename("Game", "", true, false), "Game");
    }

    #[test]
    fn extension_shown_or_hidden() {
        // Extensions shown: the name part is selected, the extension is part of the shown name.
        let shown = item("C:\\d\\report.txt", "report.txt", false);
        assert!(ext_shown(&shown));
        assert_eq!(name_part_chars(&shown), 6);
        // Extensions hidden: the whole shown name is the name.
        let hidden = item("C:\\d\\report.txt", "report", false);
        assert!(!ext_shown(&hidden));
        assert_eq!(name_part_chars(&hidden), 6);
        // Hidden extension on a name that itself ends in ".txt": still hidden (was taken as shown).
        let double = item("C:\\d\\notes.txt.txt", "notes.txt", false);
        assert!(!ext_shown(&double));
        assert_eq!(name_part_chars(&double), 9);
        // Shortcuts never show ".lnk"; folders have no extension to keep.
        assert!(!ext_shown(&item("C:\\d\\App.lnk", "App", false)));
        assert!(!ext_shown(&item("C:\\d\\my.folder", "my.folder", true)));
    }
}
