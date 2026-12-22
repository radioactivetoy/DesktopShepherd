//! The Shelf widget's data: files put there for a moment, to be dragged out together somewhere
//! else. The shelf keeps only the *paths* (the files are never copied or touched when they are
//! added); the face is drawn by `shelf_widget` in `src/app/shelf_ui.rs` (it needs the icon cache),
//! the settings are below. Nothing runs in the background: the list changes only when something is
//! dropped on the box, removed or dragged out.

use crate::i18n::t;
use crate::widgets::{look_settings, DeskWidget, WidgetOutput};
use egui::Ui;
use serde_json::{json, Value};

/// The most files one shelf holds.
pub const MAX_FILES: usize = 60;

pub struct Shelf;

/// The files on the shelf, in the order they were added.
pub fn files(data: &Value) -> Vec<String> {
    data.get("files").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Whether the shelf has no room for another file.
pub fn is_full(data: &Value) -> bool {
    files(data).len() >= MAX_FILES
}

/// Puts files on the shelf; ones already there (or not real paths) are left out. True if the list changed.
pub fn add(data: &mut Value, paths: &[String]) -> bool {
    let mut list = files(data);
    let before = list.len();
    for p in paths {
        let p = p.trim();
        if p.is_empty() || list.len() >= MAX_FILES || crate::desktop::is_virtual(p) || list.iter().any(|q| same(q, p)) {
            continue;
        }
        list.push(p.to_string());
    }
    if list.len() == before {
        return false;
    }
    data["files"] = json!(list);
    true
}

/// Takes one file off the shelf (the file itself is untouched). True if it was there.
pub fn remove(data: &mut Value, path: &str) -> bool {
    let mut list = files(data);
    let before = list.len();
    list.retain(|q| !same(q, path));
    if list.len() == before {
        return false;
    }
    data["files"] = json!(list);
    true
}

/// Empties the shelf.
pub fn clear(data: &mut Value) -> bool {
    let had = !files(data).is_empty();
    if let Some(o) = data.as_object_mut() {
        o.remove("files");
    }
    had
}

/// Takes off the files that are gone (moved away, deleted). Network paths are kept: asking about
/// one that is off line can freeze for seconds. True if the list changed.
pub fn drop_missing(data: &mut Value) -> bool {
    let list = files(data);
    let keep: Vec<String> = list.iter().filter(|p| p.starts_with("\\\\") || std::path::Path::new(p.as_str()).symlink_metadata().is_ok()).cloned().collect();
    if keep.len() == list.len() {
        return false;
    }
    if keep.is_empty() {
        clear(data);
    } else {
        data["files"] = json!(keep);
    }
    true
}

/// Whether dragging out moves the files by default (the setting); otherwise it copies.
pub fn moves_by_default(data: &Value) -> bool {
    data.get("out").and_then(|v| v.as_str()) == Some("move")
}

/// Whether a drag out starting now moves the files: the setting, turned round while Shift
/// (when it copies) or Ctrl (when it moves) is held.
pub fn drag_moves(data: &Value, shift: bool, ctrl: bool) -> bool {
    if moves_by_default(data) {
        !ctrl
    } else {
        shift
    }
}

impl DeskWidget for Shelf {
    fn ui(&self, _ui: &mut Ui, _data: &mut Value) -> WidgetOutput {
        WidgetOutput::default()
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        ui.label(t("Dragging files out of the shelf"));
        let mut mv = moves_by_default(data);
        let a = ui.radio_value(&mut mv, false, t("Copies them (Shift moves)")).changed();
        let b = ui.radio_value(&mut mv, true, t("Moves them (Ctrl copies)")).changed();
        if a || b {
            data["out"] = json!(if mv { "move" } else { "copy" });
            changed = true;
        }
        ui.label(egui::RichText::new(t("A file that is moved leaves the shelf. Copied ones stay until you remove them.")).weak());
        if ui.button(t("Empty the shelf")).clicked() {
            changed |= clear(data);
        }
        ui.separator();
        changed |= look_settings(ui, data, true);
        ui.separator();
        ui.label(egui::RichText::new(t("The shelf only remembers where the files are. Adding a file to it does not copy or move it.")).weak());
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn adding_keeps_each_file_once_and_in_order() {
        let mut d = json!({});
        assert!(add(&mut d, &paths(&["C:\\a.txt", "C:\\b.txt"])));
        assert!(!add(&mut d, &paths(&["c:\\A.TXT"])));
        assert!(add(&mut d, &paths(&["C:\\c.txt", "C:\\a.txt"])));
        assert_eq!(files(&d), paths(&["C:\\a.txt", "C:\\b.txt", "C:\\c.txt"]));
    }

    #[test]
    fn the_shelf_has_a_limit() {
        let mut d = json!({});
        let many: Vec<String> = (0..MAX_FILES + 10).map(|i| format!("C:\\f{i}.txt")).collect();
        add(&mut d, &many);
        assert_eq!(files(&d).len(), MAX_FILES);
        assert!(is_full(&d));
        assert!(!add(&mut d, &paths(&["C:\\more.txt"])));
    }

    #[test]
    fn removing_and_clearing_only_change_the_list() {
        let mut d = json!({ "files": ["C:\\a.txt", "C:\\b.txt"], "out": "move" });
        assert!(remove(&mut d, "c:\\A.txt"));
        assert!(!remove(&mut d, "C:\\zzz.txt"));
        assert_eq!(files(&d), paths(&["C:\\b.txt"]));
        assert!(clear(&mut d));
        assert!(!clear(&mut d));
        assert_eq!(d, json!({ "out": "move" }));
    }

    #[test]
    fn missing_files_are_dropped_but_network_paths_stay() {
        let here = std::env::current_exe().unwrap().to_string_lossy().to_string();
        let mut d = json!({ "files": [here.clone(), "Z:\\no\\such\\file.txt", "\\\\server\\share\\x.doc"] });
        assert!(drop_missing(&mut d));
        assert_eq!(files(&d), vec![here, "\\\\server\\share\\x.doc".to_string()]);
        assert!(!drop_missing(&mut d));
    }

    #[test]
    fn the_key_held_turns_copy_and_move_round() {
        let copy = json!({});
        assert!(!drag_moves(&copy, false, false));
        assert!(drag_moves(&copy, true, false));
        let mv = json!({ "out": "move" });
        assert!(drag_moves(&mv, false, false));
        assert!(!drag_moves(&mv, false, true));
    }
}
