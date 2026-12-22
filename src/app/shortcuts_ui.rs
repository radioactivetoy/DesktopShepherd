//! The shortcuts list of the Settings window: the three global shortcuts, each changed by
//! pressing the keys, then the fixed ones and every box's own, to look up.

use super::*;
use crate::model::{KeyCombo, Settings};
use crate::runloop::{keys_label, keys_of};
use crate::shortcuts::{Pressed, Refusal, ALT, CTRL};

/// Below this width a line shows the keys under the name, not beside the button (long German
/// and French texts in a narrow window).
const WIDE: f32 = 560.0;

/// One line of the list: a name, its keys and, for the changeable ones, a button.
fn keys_row(ui: &mut egui::Ui, glyph: Option<char>, title: &str, keys: &str, button: Option<&str>) -> bool {
    let wide = ui.available_width() >= WIDE;
    let mut clicked = false;
    ui_kit::row(ui, glyph, title, (!wide).then_some(keys), |ui| {
        if let Some(b) = button {
            clicked = ui.button(b).clicked();
        }
        if wide {
            ui.label(egui::RichText::new(keys).color(crate::theme::soft()));
        }
    });
    clicked
}

/// The keys of the three global shortcuts, in slot order (1 search, 2 hide, 3 reveal).
fn all_keys(s: &Settings) -> [(u32, u32); 3] {
    [keys_of(s.search_hotkey, s.search_keys), keys_of(s.hide_hotkey, s.hide_keys), keys_of(s.reveal_hotkey, s.reveal_keys)]
}

/// Saves `keys` for shortcut `slot`. A combination of the ready-made list (and "off") is saved as
/// its number, which older versions understand; another one beside the number, which stays.
fn store(s: &mut Settings, slot: usize, keys: (u32, u32)) {
    let (index, own) = match slot {
        0 => (&mut s.search_hotkey, &mut s.search_keys),
        1 => (&mut s.hide_hotkey, &mut s.hide_keys),
        _ => (&mut s.reveal_hotkey, &mut s.reveal_keys),
    };
    match crate::runloop::SEARCH_HOTKEYS.iter().position(|&(_, m, v)| (m, v) == keys) {
        Some(i) => {
            *index = i;
            *own = None;
        }
        None => *own = Some(KeyCombo { mods: keys.0, vk: keys.1 }),
    }
}

/// The three global shortcuts and the two fixed ones. `ok`: whether Windows accepted each of the
/// three. Returns true when a shortcut was changed.
pub(super) fn shortcut_rows(ui: &mut egui::Ui, s: &mut Settings, ok: [bool; 3]) -> bool {
    let in_use = t("That shortcut is already used by another program: pick another one.");
    // Why the last press was not taken: (slot, text), shown until the next try.
    let msg_id = egui::Id::new("shortcut-message");
    let mut msg: Option<(usize, String)> = ui.data(|d| d.get_temp(msg_id));
    let mut changed = false;
    let titles = [("Quick search shortcut:", '\u{E765}'), ("Hide / show all boxes:", '\u{E765}'), ("Quick reveal (boxes above the windows for a moment):", '\u{E7B3}')];
    for (slot, (title, glyph)) in titles.into_iter().enumerate() {
        let title = t(title).trim_end_matches(':');
        if !ui_kit::shown(ui.ctx(), &[title]) {
            continue;
        }
        let mut waiting = crate::runloop::capturing() as usize == slot + 1;
        if waiting {
            crate::runloop::capture_shown();
            if let Some((mods, vk)) = crate::runloop::take_captured() {
                let done = match crate::shortcuts::read_press(mods, vk) {
                    Pressed::Wait => false,
                    Pressed::Cancel => true,
                    Pressed::Off => {
                        store(s, slot, (0, 0));
                        changed = true;
                        true
                    }
                    Pressed::Keys(mods, vk) => {
                        let now = all_keys(s);
                        let others: Vec<(u32, u32)> = now.iter().enumerate().filter(|(i, _)| *i != slot).map(|(_, k)| *k).collect();
                        match crate::shortcuts::check(mods, vk, &others) {
                            // Refused: say why and keep waiting for another one.
                            Err(why) => {
                                let text = match why {
                                    Refusal::NeedsModifier => t("Use Ctrl, Alt, Shift or Win together with another key.").to_string(),
                                    Refusal::ShiftOnly => t("Shift alone is not enough for that key: add Ctrl, Alt or Win.").to_string(),
                                    Refusal::AltGr => t("Ctrl+Alt with a number types a character on many keyboards: pick another key.").to_string(),
                                    Refusal::Taken => tf("{} already does something else: press another one.", &[&keys_label(mods, vk)]),
                                };
                                msg = Some((slot, text));
                                false
                            }
                            Ok(()) => {
                                // Held by another program: the old shortcut stays.
                                if now[slot] != (mods, vk) && !crate::runloop::hotkey_free(mods, vk) {
                                    msg = Some((slot, in_use.to_string()));
                                } else {
                                    store(s, slot, (mods, vk));
                                    msg = None;
                                    changed = true;
                                }
                                true
                            }
                        }
                    }
                };
                if done {
                    crate::runloop::end_capture();
                    waiting = false;
                }
            }
        }
        let (mods, vk) = all_keys(s)[slot];
        let keys = if vk == 0 { t("Off").to_string() } else { keys_label(mods, vk) };
        if keys_row(ui, Some(glyph), title, &keys, Some(if waiting { t("Switch off") } else { t("Change…") })) {
            msg = None;
            if waiting {
                store(s, slot, (0, 0));
                changed = true;
                crate::runloop::end_capture();
                waiting = false;
            } else {
                crate::runloop::end_capture(); // another one may be waiting
                crate::runloop::start_capture(slot as u8 + 1);
                waiting = true;
                ui.ctx().request_repaint();
            }
        }
        if waiting {
            ui_kit::search_group(ui, title);
            ui_kit::row(ui, None, t("Press the keys you want"), Some(t("Esc cancels, Backspace or Delete switches it off.")), |ui| {
                if ui.button(t("Cancel")).clicked() {
                    msg = None;
                    crate::runloop::end_capture();
                }
            });
            ui_kit::search_group(ui, "");
        }
        match &msg {
            Some((at, text)) if *at == slot => ui_kit::note(ui, text, true),
            _ if !ok[slot] && !waiting => ui_kit::note(ui, in_use, true),
            _ => {}
        }
    }
    ui.data_mut(|d| match msg {
        Some(m) => d.insert_temp(msg_id, m),
        None => d.remove::<(usize, String)>(msg_id),
    });
    let pages = format!("{} / PageUp", keys_label(CTRL | ALT, 0x22));
    keys_row(ui, Some('\u{E765}'), t("Next / previous page of boxes"), &pages, None);
    keys_row(ui, Some('\u{E765}'), t("Draw a new box"), &keys_label(CTRL | ALT, 0x42), None);
    changed
}

/// Each box's own shortcut (chosen in the box's menu).
pub(super) fn box_shortcut_rows(ui: &mut egui::Ui, boxes: &[(String, u8)]) {
    let hint = t("Chosen in each box's menu, under Keyboard shortcut.");
    ui_kit::row(ui, Some('\u{E765}'), t("Box shortcuts"), Some(hint), |_| {});
    ui_kit::search_group(ui, t("Box shortcuts"));
    for (name, n) in boxes {
        // Ctrl+Alt+F2..F10 (see `runloop::set_box_hotkeys`).
        keys_row(ui, None, name, &keys_label(CTRL | ALT, 0x70 + *n as u32), None);
    }
    ui_kit::search_group(ui, "");
}
