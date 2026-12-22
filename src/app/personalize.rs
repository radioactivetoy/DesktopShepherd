use super::*;

const COLORS: &[(&str, [u8; 3], u8)] = &[
    ("Dark", [0, 0, 0], 170),
    ("Graphite", [40, 42, 48], 200),
    ("Night blue", [16, 32, 64], 190),
    ("Forest", [18, 52, 36], 190),
    ("Plum", [52, 24, 60], 190),
    ("Ember", [70, 26, 20], 190),
    ("Light", [235, 235, 240], 90),
    ("Glass (clear)", [0, 0, 0], 30),
];

/// The colour dots' names (for the translation test).
#[cfg(test)]
pub(super) fn colour_names() -> Vec<&'static str> {
    COLORS.iter().map(|c| c.0).collect()
}

/// Gives `fence` the look of entry `i` (the built-in looks first, then the person's saved ones).
/// A built-in look has no picture of its own, so the box keeps the picture it has. `keep_icon` /
/// `keep_pos`: the box keeps its own title symbol / title placement (the "keep" options).
pub(super) fn apply_look_entry(fence: &mut Fence, builtin: &[crate::model::LookPreset], saved: &[crate::model::LookPreset], i: usize, keep_icon: bool, keep_pos: bool) {
    if i < builtin.len() {
        let keep = (fence.bg_image.clone(), fence.bg_dim, fence.bg_blur);
        fence.copy_look_keeping(&builtin[i].look, keep_icon, keep_pos);
        (fence.bg_image, fence.bg_dim, fence.bg_blur) = keep;
    } else if let Some(p) = saved.get(i - builtin.len()) {
        fence.copy_look_keeping(&p.look, keep_icon, keep_pos);
    }
}

/// The look new boxes start with: the one chosen in the presets pop-up, else the program's own.
/// The box keeps its picture, and (per the "keep" options) its title symbol and placement.
fn reset_to_default_look(fence: &mut Fence, settings: &crate::model::Settings) {
    let base = settings.default_look.as_deref().cloned().unwrap_or_default();
    let keep = (fence.bg_image.clone(), fence.bg_dim, fence.bg_blur);
    fence.copy_look_keeping(&base, settings.look_keep_title_icon, settings.look_keep_title_pos);
    if settings.default_look.is_none() {
        (fence.bg_image, fence.bg_dim, fence.bg_blur) = keep;
    }
}

/// Relative luminance of an sRGB colour (the WCAG formula), 0..1.
fn luminance([r, g, b]: [u8; 3]) -> f32 {
    let lin = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// Contrast between two colours, 1 (none) to 21 (black on white).
fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// What the box's text most likely sits on: the box colour (or the wallpaper's, when it takes that)
/// over the wallpaper's main colour behind the box (a dim blue-grey when it isn't known yet).
fn box_backdrop(f: &Fence) -> [u8; 3] {
    let wall = f.wall_rgb.unwrap_or([70, 74, 86]);
    let tint = match (f.wallpaper_tint, f.wall_rgb) {
        (true, Some([r, g, b])) => [r / 2, g / 2, b / 2],
        _ => f.color,
    };
    let a = f.alpha as f32 / 255.0;
    let mix = |t: u8, w: u8| (t as f32 * a + w as f32 * (1.0 - a)).round() as u8;
    [mix(tint[0], wall[0]), mix(tint[1], wall[1]), mix(tint[2], wall[2])]
}

/// The colour the box's text will really have.
fn effective_text(f: &Fence) -> [u8; 3] {
    // Dark ink turns a light text colour dark (see `fence_view::ink_rgb`); light ink leaves it.
    if f.text_mode == 2 && f.text_color.iter().all(|v| *v > 170) {
        [20, 20, 20]
    } else {
        f.text_color
    }
}

/// True when the text would be hard to read on this box (contrast under 3:1, the usual limit for large text).
fn text_hard_to_read(f: &Fence) -> bool {
    contrast_ratio(effective_text(f), box_backdrop(f)) < 3.0
}

/// Gives the text the better of light and dark for this box.
fn make_text_readable(f: &mut Fence) {
    let back = box_backdrop(f);
    let (light, dark) = ([240u8, 240, 240], [20u8, 20, 20]);
    let pick_light = contrast_ratio(light, back) >= contrast_ratio(dark, back);
    f.text_color = if pick_light { light } else { dark };
    // Dark ink would turn the light colour dark again.
    if f.text_mode == 2 && pick_light {
        f.text_mode = 1;
    }
}

/// The box as Cancel leaves it: as it was when the window opened (`before`), except what isn't
/// edited there (its icons, tabs, place, page, and whether it is rolled up). A widget keeps what
/// it holds now; only the settings changed in the window (`touched`) go back.
fn cancelled_box(now: &Fence, before: &Fence, touched: &HashSet<String>) -> Fence {
    let mut f = before.clone();
    f.tabs = now.tabs.clone();
    f.sel_tab = now.sel_tab;
    f.expanded = now.expanded;
    f.page = now.page;
    f.rect[0] = now.rect[0];
    f.rect[1] = now.rect[1];
    // A size off by a rounding step is the same size.
    for i in 2..4 {
        if (before.rect[i] - now.rect[i]).abs() <= 0.5 {
            f.rect[i] = now.rect[i];
        }
    }
    if let (Some(w), Some(mut data)) = (f.widget.as_mut(), now.widget.as_ref().map(|w| w.data.clone())) {
        if let (Some(o), Some(old)) = (data.as_object_mut(), w.data.as_object()) {
            for k in touched {
                match old.get(k) {
                    Some(v) => {
                        o.insert(k.clone(), v.clone());
                    }
                    None => {
                        o.remove(k);
                    }
                }
            }
            w.data = data;
        }
    }
    f
}

/// Whether Cancel would undo anything in this box.
fn cancel_would_change(now: &Fence, before: &Fence, touched: &HashSet<String>) -> bool {
    serde_json::to_value(cancelled_box(now, before, touched)).ok() != serde_json::to_value(now).ok()
}

/// Where a window of `size` (width, height) goes beside the box `bx` (left, top, right, bottom), all
/// in screen pixels: right of it, else left, else below, else above, `gap` away, on the monitor the
/// box is on (the one of `areas`, the usable areas, that holds most of it, else the nearest) and
/// inside it. Returns x, y, width, height; None when there is no room beside the box.
fn place_beside(bx: [i32; 4], size: [i32; 2], areas: &[[i32; 4]], gap: i32) -> Option<[i32; 4]> {
    let overlap = |a: &[i32; 4]| (bx[2].min(a[2]) - bx[0].max(a[0])).max(0) as i64 * (bx[3].min(a[3]) - bx[1].max(a[1])).max(0) as i64;
    // How far (squared) the box's middle is from the area's middle, both doubled.
    let far = |a: &[i32; 4]| {
        let (dx, dy) = (((bx[0] + bx[2]) - (a[0] + a[2])) as i64, ((bx[1] + bx[3]) - (a[1] + a[3])) as i64);
        dx * dx + dy * dy
    };
    let a = areas.iter().max_by_key(|a| (overlap(a), -far(a)))?;
    let (w, h) = (size[0].min(a[2] - a[0]), size[1].min(a[3] - a[1]));
    // Level with the box's top (beside it) or left edge (under or over it), pushed inside the area.
    let level = bx[1].min(a[3] - h).max(a[1]);
    let along = bx[0].min(a[2] - w).max(a[0]);
    let right = (bx[2] + gap).max(a[0]);
    let left = (bx[0] - gap).min(a[2]) - w;
    let below = (bx[3] + gap).max(a[1]);
    let above = (bx[1] - gap).min(a[3]) - h;
    if right + w <= a[2] {
        Some([right, level, w, h])
    } else if left >= a[0] {
        Some([left, level, w, h])
    } else if below + h <= a[3] {
        Some([along, below, w, h])
    } else if above >= a[1] {
        Some([along, above, w, h])
    } else {
        None
    }
}

/// Every box's look as it is now, kept before giving one look to all boxes.
fn looks_of(fences: &[Fence]) -> Vec<(u64, Fence)> {
    fences
        .iter()
        .map(|f| {
            let mut look = Fence::default();
            look.copy_look_from(f);
            (f.id, look)
        })
        .collect()
}

/// Puts back the looks kept by `looks_of`, and nothing but the looks; boxes made or deleted since
/// are left alone. Box `skip` (the one in the window, which Cancel puts back itself) too. True when
/// a box changed.
fn restore_looks(fences: &mut [Fence], looks: &[(u64, Fence)], skip: u64) -> bool {
    let mut changed = false;
    for f in fences.iter_mut().filter(|f| f.id != skip) {
        let Some((_, look)) = looks.iter().find(|(id, _)| *id == f.id) else { continue };
        let mut back = f.clone();
        back.copy_look_from(look);
        if serde_json::to_value(&back).ok() != serde_json::to_value(&*f).ok() {
            *f = back;
            changed = true;
        }
    }
    changed
}

/// How long (seconds) the first Esc, after changes, waits for a second one.
const ESC_ASK_SECS: f64 = 6.0;

/// Where the look picked in the presets list is remembered, per box, while Personalize is open.
fn sel_key(box_id: u64) -> egui::Id {
    egui::Id::new(("preset-sel", box_id))
}

/// Set once the look was changed by hand after picking one.
fn custom_key(box_id: u64) -> egui::Id {
    egui::Id::new(("preset-custom", box_id))
}

/// The categories of the Personalize window (the list on its left). Not saved.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum PTab {
    Looks,
    #[default]
    Colour,
    Shape,
    Depth,
    Title,
    Text,
    Icons,
    Widget,
    Kinds,
}

/// The Looks page of the Personalize window: pick a built-in or saved look for this box, save the current one under a
/// name, delete one of the person's own. Returns true if the box's look changed or presets changed.
fn presets_row(ui: &mut egui::Ui, fence: &mut Fence, presets: &mut Vec<crate::model::LookPreset>, actions: &mut Vec<Act>, settings: &mut crate::model::Settings, ask_all: &mut bool) -> bool {
    use crate::model::{builtin_look_presets, LookPreset, MAX_LOOK_PRESETS};
    let mut dirty = false;
    let builtin = builtin_look_presets();
    // Per box: the look picked in the list (None once the person changes something by hand).
    let sel_id = sel_key(fence.id);
    let custom_id = custom_key(fence.id);
    let save_id = egui::Id::new("preset-saving");
    let name_id = egui::Id::new("preset-name");
    let del_id = egui::Id::new("preset-confirm-del");
    // The look last picked in the list, kept after hand edits so "Custom look" can say what it began as.
    let base_id = egui::Id::new(("preset-base", fence.id));
    let over_id = egui::Id::new("preset-confirm-over");
    // Selected entry: 0.. built-in, then the person's own.
    let mut sel: Option<usize> = ui.data(|d| d.get_temp(sel_id));
    let mut saving: bool = ui.data(|d| d.get_temp(save_id)).unwrap_or(false);
    let mut name: String = ui.data(|d| d.get_temp(name_id)).unwrap_or_default();
    let mut confirm_del: bool = ui.data(|d| d.get_temp(del_id)).unwrap_or(false);
    let mut base: Option<usize> = ui.data(|d| d.get_temp(base_id));
    let mut confirm_over: Option<String> = ui.data(|d| d.get_temp(over_id));
    if base.map(|b| b >= builtin.len() + presets.len()).unwrap_or(false) {
        base = None;
    }
    if sel.map(|s| s >= builtin.len() + presets.len()).unwrap_or(false) {
        sel = None;
    }
    fn entry_name(presets: &[crate::model::LookPreset], i: usize) -> String {
        match crate::model::BUILTIN_LOOK_NAMES.get(i) {
            Some(n) => t(n).to_string(),
            None => presets.get(i - crate::model::BUILTIN_LOOK_NAMES.len()).map(|p| p.name.clone()).unwrap_or_default(),
        }
    }
        let mut picked: Option<usize> = None;
        let mut renaming: bool = ui.data(|d| d.get_temp(egui::Id::new("preset-renaming"))).unwrap_or(false);
        let mut new_name: String = ui.data(|d| d.get_temp(egui::Id::new("preset-new-name"))).unwrap_or_default();
        let mut delete_own: Option<usize> = None;
        let mut set_default: Option<usize> = None;
        let mut clear_default = false;
        let mut set_builtin_default: Option<usize> = None;
        let default_name = settings.default_look_name.clone();
        let is_def = |n: &str| default_name.as_deref() == Some(n);
        let mut rename_own: Option<(usize, String)> = None;
        let mut cards = |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            ui.label(egui::RichText::new(t("Built-in looks")).size(12.0).color(crate::theme::soft()));
            ui.horizontal_wrapped(|ui| {
                for (i, preset) in builtin.iter().enumerate() {
                    let label = t(crate::model::BUILTIN_LOOK_NAMES.get(i).copied().unwrap_or(""));
                    if ui_kit::look_card(ui, &preset.look, label, sel == Some(i), is_def(crate::model::BUILTIN_LOOK_NAMES.get(i).copied().unwrap_or("")), 200.0).clicked() {
                        picked = Some(i);
                    }
                }
            });
            // Make the chosen built-in look the one new boxes start with.
            if let Some(i) = sel.filter(|s| *s < builtin.len()) {
                let n = crate::model::BUILTIN_LOOK_NAMES.get(i).copied().unwrap_or("");
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(t(n)).color(crate::theme::text()));
                    if is_def(n) {
                        if ui.button(t("Not the default")).on_hover_text(t("New boxes start with the program's own look again")).clicked() {
                            clear_default = true;
                        }
                    } else if ui.button(t("Set as default")).on_hover_text(t("Every box you make from now on starts with this look")).clicked() {
                        set_builtin_default = Some(i);
                    }
                });
            }
            if !presets.is_empty() {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(t("Your looks")).size(12.0).color(crate::theme::soft()));
                ui.horizontal_wrapped(|ui| {
                    for (k, preset) in presets.iter().enumerate() {
                        let i = builtin.len() + k;
                        if ui_kit::look_card(ui, &preset.look, &preset.name, sel == Some(i), is_def(&preset.name), 200.0).clicked() {
                            picked = Some(i);
                            renaming = false;
                            confirm_del = false;
                        }
                    }
                });
                // Rename or delete the one of the person's own looks that is chosen.
                if let Some(k) = sel.filter(|s| *s >= builtin.len()).map(|s| s - builtin.len()).filter(|k| *k < presets.len()) {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        if renaming {
                            let r = ui.add(egui::TextEdit::singleline(&mut new_name).desired_width(200.0).min_size(Vec2::new(200.0, button_height(ui))).vertical_align(egui::Align::Center).hint_text(t("Name of the preset")));
                            let clean = new_name.trim().to_string();
                            let taken = presets.iter().enumerate().any(|(j, p)| j != k && p.name.eq_ignore_ascii_case(&clean));
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if ui.add_enabled(!clean.is_empty() && !taken, egui::Button::new(t("OK"))).clicked() || (enter && !clean.is_empty() && !taken) {
                                rename_own = Some((k, clean));
                                renaming = false;
                            }
                            if ui.button(t("Cancel")).clicked() {
                                renaming = false;
                            }
                        } else {
                            ui.label(egui::RichText::new(&presets[k].name).color(crate::theme::text()));
                            if is_def(&presets[k].name) {
                                if ui.button(t("Not the default")).on_hover_text(t("New boxes start with the program's own look again")).clicked() {
                                    clear_default = true;
                                }
                            } else if ui.button(t("Set as default")).on_hover_text(t("Every box you make from now on starts with this look")).clicked() {
                                set_default = Some(k);
                            }
                            if ui.button(t("Rename")).clicked() {
                                renaming = true;
                                confirm_del = false;
                                new_name = presets[k].name.clone();
                            }
                            if ui.button(if confirm_del { t("Really delete?") } else { t("Delete") }).clicked() {
                                if confirm_del {
                                    delete_own = Some(k);
                                    confirm_del = false;
                                } else {
                                    confirm_del = true;
                                }
                            }
                        }
                    });
                }
            }
        };
        cards(ui);
    if let Some(i) = picked {
        *ask_all = false;
        apply_look_entry(fence, &builtin, presets, i, settings.look_keep_title_icon, settings.look_keep_title_pos);
        sel = Some(i);
        base = Some(i);
        ui.data_mut(|d| d.insert_temp(custom_id, false));
        dirty = true;
    }
    if let Some(k) = set_default {
        if let Some(p) = presets.get(k) {
            settings.default_look = Some(Box::new(p.look.clone()));
            settings.default_look_name = Some(p.name.clone());
            dirty = true;
        }
    }
    if let Some(p) = set_builtin_default.and_then(|i| builtin.get(i).map(|p| (i, p))) {
        settings.default_look = Some(Box::new(p.1.look.clone()));
        settings.default_look_name = crate::model::BUILTIN_LOOK_NAMES.get(p.0).map(|n| n.to_string());
        dirty = true;
    }
    if clear_default {
        settings.default_look = None;
        settings.default_look_name = None;
        dirty = true;
    }
    if let Some((k, n)) = rename_own {
        if settings.default_look_name.as_deref() == presets.get(k).map(|p| p.name.as_str()) {
            settings.default_look_name = Some(n.clone());
        }
        if let Some(p) = presets.get_mut(k) {
            p.name = n;
            dirty = true;
        }
    }
    if let Some(k) = delete_own {
        if k < presets.len() {
            if settings.default_look_name.as_deref() == Some(presets[k].name.as_str()) {
                settings.default_look = None;
                settings.default_look_name = None;
            }
            presets.remove(k);
            sel = None;
            dirty = true;
        }
    }
    ui.data_mut(|d| {
        d.insert_temp(egui::Id::new("preset-renaming"), renaming);
        d.insert_temp(egui::Id::new("preset-new-name"), new_name);
    });
    {
    ui.horizontal_wrapped(|ui| {
        if ui.button(t("Save as preset…")).clicked() {
            saving = true;
            confirm_del = false;
            confirm_over = None;
            // Starts with the name of the saved look this one began as (so saving updates it), else empty.
            name = base.filter(|b| *b >= builtin.len()).map(|b| entry_name(presets, b)).unwrap_or_default();
        }
        if ui.button(t("Reset to default look")).on_hover_text(t("Gives this box the look new boxes start with")).clicked() {
            reset_to_default_look(fence, settings);
            sel = None;
            ui.data_mut(|d| d.insert_temp(custom_id, false));
            dirty = true;
        }
        ui.add_space(8.0);
        // Changes every box, so it asks first.
        let label = if *ask_all { t("Really give it to every box?") } else { t("Apply this look to all boxes…") };
        if ui.button(label).on_hover_text(t("Gives every other box the look of this one")).clicked() {
            if *ask_all {
                actions.push(Act::ApplyLookToAll(fence.id));
            }
            *ask_all = !*ask_all;
        }
    });
    }
    if saving {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(12.0);
            ui.add(egui::TextEdit::singleline(&mut name).desired_width(170.0).min_size(Vec2::new(170.0, button_height(ui))).vertical_align(egui::Align::Center).hint_text(t("Name of the preset")));
            // Or pick one of the saved looks to put this look in.
            if !presets.is_empty() {
                egui::ComboBox::from_id_salt("save-over").selected_text(t("Replace one of mine…")).width(150.0).show_ui(ui, |ui| {
                    for p in presets.iter() {
                        if ui.selectable_label(p.name.eq_ignore_ascii_case(name.trim()), &p.name).clicked() {
                            name = p.name.clone();
                        }
                    }
                });
            }
            let clean = name.trim().to_string();
            let known = presets.iter().any(|p| p.name.eq_ignore_ascii_case(&clean));
            let room = known || presets.len() < MAX_LOOK_PRESETS;
            // The name of one of the person's looks replaces it with this box's look, after asking.
            let asked = known && confirm_over.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&clean));
            let label = if asked { tf("Replace “{}” for sure?", &[&clean]) } else if known { t("Replace…").to_string() } else { t("Save").to_string() };
            if ui.add_enabled(!clean.is_empty() && room, egui::Button::new(label)).clicked() {
                if known && !asked {
                    confirm_over = Some(clean.clone());
                } else {
                    let p = LookPreset::from_fence(&clean, fence);
                    let at = match presets.iter().position(|q| q.name.eq_ignore_ascii_case(&clean)) {
                        Some(i) => {
                            if settings.default_look_name.as_deref() == Some(presets[i].name.as_str()) {
                                settings.default_look = Some(Box::new(p.look.clone()));
                            }
                            // Keeps the name as it was spelt.
                            let kept = presets[i].name.clone();
                            presets[i] = LookPreset { name: kept, ..p };
                            i
                        }
                        None => {
                            presets.push(p);
                            presets.len() - 1
                        }
                    };
                    sel = Some(builtin.len() + at);
                    base = sel;
                    ui.data_mut(|d| d.insert_temp(custom_id, false));
                    saving = false;
                    confirm_over = None;
                    name.clear();
                    dirty = true;
                }
            }
            if ui.button(t("Cancel")).clicked() {
                saving = false;
                confirm_over = None;
                name.clear();
            }
        });
    }
    ui.label(egui::RichText::new(t("Applying to all boxes asks first, and Cancel undoes it.")).size(12.0).color(crate::theme::faint()));
    ui.data_mut(|d| {
        match sel {
            Some(s) => d.insert_temp(sel_id, s),
            None => {
                d.remove::<usize>(sel_id);
            }
        }
        match base {
            Some(b) => d.insert_temp(base_id, b),
            None => {
                d.remove::<usize>(base_id);
            }
        }
        match confirm_over {
            Some(c) => d.insert_temp(over_id, c),
            None => {
                d.remove::<String>(over_id);
            }
        }
        d.insert_temp(save_id, saving);
        d.insert_temp(name_id, name);
        d.insert_temp(del_id, confirm_del);
    });
    dirty
}

/// Personalize > Background: swatches, any colour, opacity, blur.
fn tab_colour(ui: &mut egui::Ui, fence: &mut Fence) -> bool {
    let mut dirty = false;
    heading(ui, t("Colour"));
    // The wallpaper switch comes first: while it is on the colours below are not used (the box takes
    // the wallpaper's colour), so they are shown dimmed and a swatch click turns the switch off.
    dirty |= check_row(ui, &mut fence.wallpaper_tint, t("Colour from the wallpaper"));
    let from_wallpaper = fence.wallpaper_tint;
    // One row of swatches; the clear-glass one is drawn as see-through (a checkerboard).
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add_space(12.0);
        for (name, rgb, alpha) in COLORS {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(28.0, 30.0), Sense::click());
            let p = ui.painter();
            let c = r.center();
            let selected = !from_wallpaper && fence.color == *rgb && fence.alpha == *alpha;
            let fade = if from_wallpaper { 0.35 } else { 1.0 };
            if *alpha < 60 {
                // Clear glass: checkerboard inside the circle.
                p.circle_filled(c, 10.0, Color32::from_gray(200).gamma_multiply(fade));
                for (dx, dy) in [(-4.0, -4.0), (4.0, 4.0)] {
                    p.rect_filled(Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::splat(7.0)), 0.0, Color32::from_gray(120).gamma_multiply(fade));
                }
            } else {
                p.circle_filled(c, 10.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]).gamma_multiply(fade));
            }
            p.circle_stroke(c, 10.0, egui::Stroke::new(1.0_f32, crate::theme::text().linear_multiply(0.3 * fade)));
            if selected {
                p.circle_stroke(c, 13.0, egui::Stroke::new(2.0_f32, accent()));
            } else if resp.hovered() {
                p.circle_stroke(c, 13.0, egui::Stroke::new(1.0_f32, crate::theme::text().linear_multiply(0.4)));
            }
            if resp.on_hover_text(t(name)).clicked() {
                fence.color = *rgb;
                fence.alpha = *alpha;
                fence.wallpaper_tint = false;
                dirty = true;
            }
        }
    });
    // Any colour, picked by hand (the opacity has its own slider below); greyed out while the colour
    // comes from the wallpaper.
    let mut tint = Color32::from_rgb(fence.color[0], fence.color[1], fence.color[2]);
    let picked = ui.add_enabled_ui(!from_wallpaper, |ui| color_row(ui, "box-colour", t("Any colour…"), &mut tint, false)).inner;
    if picked {
        let [r, g, b, _] = tint.to_srgba_unmultiplied();
        fence.color = [r, g, b];
        dirty = true;
    }
    sep(ui);
    let alpha_pct = format!("{}%", (fence.alpha as f32 / 2.55).round());
    dirty |= slider_row(ui, t("Opacity"), alpha_pct, &mut |ui| ui.add(egui::Slider::new(&mut fence.alpha, 0..=255).show_value(false)).changed());
    // Blur in percent; the last notch is the acrylic look (a steady blurred copy of the wallpaper).
    let blur_txt = if fence.uses_wall_blur() { t("Acrylic").to_string() } else { format!("{}%", fence.blur as u32 * 100 / crate::model::MAX_BLUR as u32) };
    dirty |= slider_row(ui, t("Blur"), blur_txt, &mut |ui| ui.add(egui::Slider::new(&mut fence.blur, 0..=crate::model::MAX_BLUR).show_value(false)).on_hover_text(t("At the maximum, the box shows a steady frosted copy of the wallpaper (acrylic)")).changed());
    hint(ui, t("Below 100 %: Windows blurs what is behind the box. At 100 %: a steady blurred copy of the wallpaper (acrylic)."));
    if fence.uses_wall_blur() {
        // Acrylic: lighter or darker wallpaper behind the tint, like Windows' own luminosity.
        let bright = format!("{:+}", fence.blur_bright);
        dirty |= slider_row(ui, t("Acrylic brightness"), bright, &mut |ui| ui.add(egui::Slider::new(&mut fence.blur_bright, -100..=100).show_value(false)).changed());
        // How much of the wallpaper's colour shows through (100 % = a grey, frosted look).
        let gray = format!("{}%", fence.blur_gray);
        dirty |= slider_row(ui, t("Less colour"), gray, &mut |ui| ui.add(egui::Slider::new(&mut fence.blur_gray, 0..=100).show_value(false)).changed());
    }
    // The picture behind the icons is part of the same "Background" category.
    sep(ui);
    dirty |= picture_options(ui, fence);
    dirty
}

/// Personalize > Shape and border: corners and the border.
fn tab_shape(ui: &mut egui::Ui, fence: &mut Fence) -> bool {
    let mut dirty = false;
    let corner_txt = format!("{}", fence.corner.round());
    dirty |= slider_row(ui, t("Corners"), corner_txt, &mut |ui| ui.add(egui::Slider::new(&mut fence.corner, 0.0..=32.0).step_by(1.0).show_value(false)).changed());
    dirty |= corner_toggles(ui, fence);
    sep(ui);
    heading(ui, t("Border"));
    let bw = format!("{}", fence.border_width);
    dirty |= slider_row(ui, t("Thickness"), bw, &mut |ui| ui.add(egui::Slider::new(&mut fence.border_width, 0.0..=6.0).step_by(0.5).show_value(false)).changed());
    if let Some(i) = pick_row(ui, t("Style"), &[t("Solid"), t("Dashed"), t("Dotted"), t("Double"), t("Glass")], fence.border_style as usize, 58.0) {
        fence.border_style = i as u8;
        dirty = true;
    }
    // The wallpaper switch first; the colour below is greyed out while it is on.
    dirty |= check_row(ui, &mut fence.wallpaper_border, t("Border colour from the wallpaper"));
    let [r, g, b, a] = fence.border_color;
    let mut border = Color32::from_rgba_unmultiplied(r, g, b, a);
    let picked = ui.add_enabled_ui(!fence.wallpaper_border, |ui| color_row(ui, "border-colour", t("Border colour…"), &mut border, true)).inner;
    if picked {
        fence.border_color = border.to_srgba_unmultiplied();
        dirty = true;
    }
    // The border fading from its colour to a second one.
    let mut fade = fence.border_gradient.is_some();
    if check_row(ui, &mut fade, t("Border colour fade")) {
        fence.border_gradient = if fade { Some([fence.border_color[0], fence.border_color[1], fence.border_color[2]].map(|v| 255 - v)) } else { None };
        dirty = true;
    }
    if let Some([r, g, b]) = fence.border_gradient {
        let mut c = Color32::from_rgb(r, g, b);
        if color_row(ui, "border-fade-colour", t("Fade to colour…"), &mut c, false) {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            fence.border_gradient = Some([r, g, b]);
            dirty = true;
        }
        hint(ui, t("Solid border style only; not with the accent border."));
    }
    // How see-through the border is (its colour picker has the same value; this is the quick way).
    let ba = format!("{}%", (fence.border_color[3] as f32 / 2.55).round());
    dirty |= slider_row(ui, t("Border opacity"), ba, &mut |ui| ui.add(egui::Slider::new(&mut fence.border_color[3], 0..=255).show_value(false)).changed());
    // A different colour while the mouse is over the box.
    let mut own_hover = fence.border_hover_color.is_some();
    if check_row(ui, &mut own_hover, t("Own border colour on hover")) {
        fence.border_hover_color = if own_hover { Some(fence.border_color) } else { None };
        dirty = true;
    }
    if let Some([r, g, b, a]) = fence.border_hover_color {
        let mut c = Color32::from_rgba_unmultiplied(r, g, b, a);
        if color_row(ui, "border-hover-colour", t("Border colour on hover…"), &mut c, true) {
            fence.border_hover_color = Some(c.to_srgba_unmultiplied());
            dirty = true;
        }
    }
    dirty
}

/// Personalize > Depth and effects: shadow, raised look, glow on hover and the effects.
fn tab_depth(ui: &mut egui::Ui, fence: &mut Fence) -> bool {
    let mut dirty = false;
    heading(ui, t("Depth"));
    dirty |= check_row(ui, &mut fence.shadow, t("Drop shadow"));
    if fence.shadow {
        // Shown as 0..100 like the other sliders; stored as a percentage of the standard
        // shadow (size 50..400 %, intensity 25..300 %).
        for (label, value, lo, hi) in [(t("Size"), &mut fence.shadow_size, 50.0f32, 400.0f32), (t("Intensity"), &mut fence.shadow_strength, 25.0, 300.0)] {
            let mut v = ((*value as f32 - lo) / (hi - lo) * 100.0).round().clamp(0.0, 100.0);
            if slider_row(ui, label, format!("{v}%"), &mut |ui| ui.add(egui::Slider::new(&mut v, 0.0..=100.0).step_by(1.0).show_value(false)).changed()) {
                *value = (lo + v / 100.0 * (hi - lo)).round() as u16;
                dirty = true;
            }
        }
    }
    dirty |= check_row(ui, &mut fence.raised, t("Raised look"));
    sep(ui);
    heading(ui, t("Effects"));
    dirty |= effect_options(ui, fence);
    dirty
}

/// Personalize > Background picture: choose a picture for behind the icons (Windows' own file
/// picker, on its own thread), remove it, how dark it is, soften it. Returns true if the box changed.
fn picture_options(ui: &mut egui::Ui, fence: &mut Fence) -> bool {
    let mut dirty = false;
    if let Some(p) = crate::boxpic::take_picked(fence.id) {
        fence.bg_image = Some(p);
        dirty = true;
    }
    heading(ui, t("Background picture"));
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let busy = crate::boxpic::picking();
        if ui.add_enabled(!busy, egui::Button::new(t("Choose…"))).clicked() {
            crate::boxpic::start_choose(fence.id);
        }
        if ui.add_enabled(fence.bg_image.is_some(), egui::Button::new(t("Remove"))).clicked() {
            fence.bg_image = None;
            dirty = true;
        }
        let name = fence.bg_image.as_deref().and_then(|p| std::path::Path::new(p).file_name()).map(|n| n.to_string_lossy().to_string());
        ui.label(egui::RichText::new(name.unwrap_or_else(|| t("No picture").to_string())).size(12.0).color(crate::theme::soft()));
    });
    if fence.bg_image.is_some() {
        let dim = format!("{}%", fence.bg_dim);
        dirty |= slider_row(ui, t("Dim"), dim, &mut |ui| ui.add(egui::Slider::new(&mut fence.bg_dim, 0..=100).show_value(false)).changed());
        dirty |= check_row(ui, &mut fence.bg_blur, t("Soften (blur)"));
    }
    dirty
}

/// Ready-made title and tab arrangements (the "Quick styles" row of Title and tabs): 0 classic,
/// 1 compact (small capitals, tabs in the title row), 2 centred with a line, 3 side tabs as small
/// icons. Only title, tab and header options change, not colours or the box's size.
fn apply_header_style(f: &mut Fence, style: usize) {
    let own = Fence::default();
    f.title_pos = own.title_pos;
    f.tab_pos = own.tab_pos;
    f.title_size = own.title_size;
    f.header_style = 0;
    f.title_align = 0;
    f.title_weight = 0;
    f.title_caps = false;
    f.tab_style = 0;
    f.tab_align = 0;
    f.side_tabs = 0;
    f.tabs_in_title = false;
    match style {
        1 => {
            f.title_pos = TitlePos::Top;
            f.tab_pos = TabPos::Top;
            f.title_size = 11.0;
            f.title_weight = 1;
            f.title_caps = true;
            f.tab_style = 2;
            f.tabs_in_title = true;
        }
        2 => {
            f.title_pos = TitlePos::Top;
            f.tab_pos = TabPos::Top;
            f.header_style = 2;
            f.title_weight = 1;
            f.tab_style = 1;
        }
        3 => {
            f.title_pos = TitlePos::Top;
            f.tab_pos = TabPos::Right;
            f.side_tabs = 2;
        }
        _ => {}
    }
}

/// Personalize > Title and tabs: where the title and the tabs go, title size, header options.
fn tab_title(ui: &mut egui::Ui, fence: &mut Fence) -> bool {
    let mut dirty = false;
    heading(ui, t("Quick styles"));
    if let Some(i) = pick_row(ui, t("Arrangement"), &[t("Classic"), t("Compact"), t("Centred line"), t("Side tabs")], usize::MAX, 86.0) {
        apply_header_style(fence, i);
        dirty = true;
    }
    sep(ui);
    let title_on = fence.title_pos != TitlePos::Hidden;
    let tabs_right = fence.tab_pos == TabPos::Right;
    let tabs_top = fence.tab_pos == TabPos::Top;
    // Two-way switches for where the title and the tabs go.
    let switch = |ui: &mut egui::Ui, label: &str, first: &str, second: &str, is_first: bool| -> Option<bool> {
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let (lr, _) = ui.allocate_exact_size(Vec2::new(LABEL_W, 30.0), Sense::hover());
            ui.painter().text(Pos2::new(lr.min.x, lr.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(14.0), crate::theme::text());
            ui.spacing_mut().item_spacing.x = 4.0;
            for (i, text) in [first, second].into_iter().enumerate() {
                let on = (i == 0) == is_first;
                let fill = if on { accent().linear_multiply(0.35) } else { crate::theme::hover() };
                let b = egui::Button::new(egui::RichText::new(text).size(13.0).color(if on { crate::theme::strong() } else { crate::theme::soft() }))
                    .fill(fill)
                    .corner_radius(egui::CornerRadius::same(4))
                    .min_size(Vec2::new(78.0, 26.0));
                if ui.add(b).clicked() {
                    pick = Some(i == 0);
                }
            }
        });
        pick
    };
    // Title: off, left side, top or bottom.
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let (lr, _) = ui.allocate_exact_size(Vec2::new(LABEL_W, 30.0), Sense::hover());
        ui.painter().text(Pos2::new(lr.min.x, lr.center().y), egui::Align2::LEFT_CENTER, t("Title"), FontId::proportional(14.0), crate::theme::text());
        ui.spacing_mut().item_spacing.x = 4.0;
        for (pos, text) in [(TitlePos::Hidden, t("Off")), (TitlePos::Left, t("Left")), (TitlePos::Top, t("Top")), (TitlePos::Bottom, t("Bottom"))] {
            let on = fence.title_pos == pos;
            let fill = if on { accent().linear_multiply(0.35) } else { crate::theme::hover() };
            let b = egui::Button::new(egui::RichText::new(text).size(13.0).color(if on { crate::theme::strong() } else { crate::theme::soft() }))
                .fill(fill)
                .corner_radius(egui::CornerRadius::same(4))
                .min_size(Vec2::new(54.0, 26.0));
            if ui.add(b).clicked() && !on {
                fence.title_pos = pos;
                dirty = true;
            }
        }
    });
    let ts = format!("{}", fence.title_size.round());
    dirty |= ui.add_enabled_ui(title_on, |ui| slider_row(ui, t("Title size"), ts, &mut |ui| ui.add(egui::Slider::new(&mut fence.title_size, 8.0..=32.0).step_by(1.0).show_value(false)).changed())).inner;
    if let Some(right) = switch(ui, t("Tabs"), t("Right side"), t("Top"), fence.tab_pos == TabPos::Right) {
        fence.tab_pos = if right { TabPos::Right } else { TabPos::Top };
        dirty = true;
    }
    if let Some(i) = pick_row(ui, t("Tab style"), &[t("Underline"), t("Rounded"), t("Pill")], fence.tab_style as usize, 74.0) {
        fence.tab_style = i as u8;
        dirty = true;
    }
    // Options that only matter for the chosen arrangement are greyed out otherwise.
    if let Some(i) = ui.add_enabled_ui(tabs_right, |ui| pick_row(ui, t("Side tab text"), &[t("Sideways"), t("Upright short"), t("Icon only")], fence.side_tabs as usize, 90.0)).inner {
        fence.side_tabs = i as u8;
        dirty = true;
    }
    if let Some(i) = ui.add_enabled_ui(tabs_top, |ui| pick_row(ui, t("Tab alignment"), &[t("Left"), t("Right")], fence.tab_align as usize, 74.0)).inner {
        fence.tab_align = i as u8;
        dirty = true;
    }
    dirty |= check_row(ui, &mut fence.tab_icons, t("Icon before each tab name"));
    let in_row = fence.title_pos == TitlePos::Top && tabs_top;
    dirty |= ui.add_enabled_ui(in_row, |ui| check_row(ui, &mut fence.tabs_in_title, t("Tabs in the title row (top title, tabs on top)"))).inner;
    dirty |= check_row(ui, &mut fence.group_dots, t("Dots and counter in groups"));
    sep(ui);
    heading(ui, t("Title appearance"));
    dirty |= ui.add_enabled_ui(title_on, |ui| header_options(ui, fence)).inner;
    dirty
}

/// Personalize > Text: colour, shadow, size and font.
fn tab_text(ui: &mut egui::Ui, fence: &mut Fence) -> bool {
    let mut dirty = false;
    heading(ui, t("Text and font"));
    let [r, g, b] = fence.text_color;
    let mut text = Color32::from_rgb(r, g, b);
    if color_row(ui, "text-colour", t("Text colour…"), &mut text, false) {
        let [r, g, b, _] = text.to_srgba_unmultiplied();
        fence.text_color = [r, g, b];
        dirty = true;
    }
    // Light or dark ink for this box; Auto follows Settings > Adaptive text.
    if let Some(i) = pick_row(ui, t("Text ink"), &[t("Auto"), t("Light"), t("Dark")], fence.text_mode.min(2) as usize, 60.0) {
        fence.text_mode = i as u8;
        dirty = true;
    }
    hint(ui, t("Auto: dark ink on bright wallpapers, as chosen in Settings > Appearance."));
    // A warning when the text colour and the box colour are too close to read.
    if text_hard_to_read(fence) {
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(egui::RichText::new(t("This text may be hard to read on this box.")).size(12.0).color(Color32::from_rgb(230, 170, 60)));
            if ui.button(t("Make it readable")).clicked() {
                make_text_readable(fence);
                dirty = true;
            }
        });
    }
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        dirty |= ui.checkbox(&mut fence.text_shadow, t("Shadow behind the text")).changed();
    });
    let cs = format!("{}", fence.caption_size.round());
    dirty |= slider_row(ui, t("Text size"), cs, &mut |ui| ui.add(egui::Slider::new(&mut fence.caption_size, 7.0..=24.0).step_by(1.0).show_value(false)).changed());
    // Font: a drop-down list of the fonts installed on this PC.
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let (lr, _) = ui.allocate_exact_size(Vec2::new(LABEL_W, 30.0), Sense::hover());
        ui.painter().text(Pos2::new(lr.min.x, lr.center().y), egui::Align2::LEFT_CENTER, t("Font"), FontId::proportional(14.0), crate::theme::text());
        let shown = if fence.font.is_empty() { "Segoe UI".to_string() } else { fence.font.clone() };
        egui::ComboBox::from_id_salt("font-list").selected_text(shown.clone()).width(190.0).height(320.0).show_ui(ui, |ui| {
            // A filter for the long list: type a few letters.
            let fid = egui::Id::new("font-filter");
            let mut filter: String = ui.data(|d| d.get_temp(fid)).unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut filter).hint_text(t("Filter fonts…")).desired_width(170.0));
            ui.data_mut(|d| d.insert_temp(fid, filter.clone()));
            let needle = filter.trim().to_lowercase();
            for name in fv::installed_fonts().iter().filter(|n| needle.is_empty() || n.to_lowercase().contains(&needle)) {
                if ui.selectable_label(shown == *name, *name).clicked() && shown != *name {
                    fence.font = if *name == "Segoe UI" { String::new() } else { name.to_string() };
                    dirty = true;
                }
            }
        });
    });
    dirty
}

/// Personalize > Icons and view (icon boxes only): view, grouping, icon size and spacing.
fn tab_icons(ui: &mut egui::Ui, fence: &mut Fence) -> bool {
    let mut dirty = false;
    heading(ui, t("Items"));
    if let Some(i) = pick_row(ui, t("View"), &[t("Icons"), t("Details")], fence.view as usize, 78.0) {
        fence.view = if i == 1 { fv_layout::VIEW_DETAILS } else { fv_layout::VIEW_ICONS };
        dirty = true;
    }
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let (lr, _) = ui.allocate_exact_size(Vec2::new(LABEL_W, 30.0), Sense::hover());
        ui.painter().text(Pos2::new(lr.min.x, lr.center().y), egui::Align2::LEFT_CENTER, t("Group by"), FontId::proportional(14.0), crate::theme::text());
        let choices = group_choices();
        let shown = choices.iter().find(|(g, _)| *g == fence.group_by).map(|(_, l)| *l).unwrap_or(choices[0].1);
        egui::ComboBox::from_id_salt("group-by").selected_text(shown).width(150.0).show_ui(ui, |ui| {
            for (g, label) in choices {
                if ui.selectable_label(fence.group_by == g, label).clicked() && fence.group_by != g {
                    fence.group_by = g;
                    dirty = true;
                }
            }
        });
    });
    sep(ui);
    heading(ui, t("Icons"));
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        dirty |= ui.checkbox(&mut fence.show_captions, t("Show names under the icons")).changed();
    });
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        dirty |= ui.checkbox(&mut fence.previews, t("Previews instead of icons")).on_hover_text(t("Pictures, PDFs, videos and documents show a small preview of their content (loaded in the background; uses a little more memory)")).changed();
    });
    let is = format!("{}", fence.icon_size);
    dirty |= slider_row(ui, t("Size"), is, &mut |ui| ui.add(egui::Slider::new(&mut fence.icon_size, 16..=128).step_by(4.0).show_value(false)).changed());
    let sp = if fence.icon_spacing <= 0.0 { t("auto").to_string() } else { format!("{}", fence.icon_spacing.round()) };
    dirty |= slider_row(ui, t("Spacing"), sp, &mut |ui| ui.add(egui::Slider::new(&mut fence.icon_spacing, 0.0..=200.0).step_by(2.0).show_value(false)).changed());
    dirty |= icon_options(ui, fence);
    dirty
}

impl DeskApp {
    /// The Personalize window of one box: two columns, changes show on the box at once.
    pub(super) fn show_personalize(&mut self) {
        let Some(id) = self.personalize else { return };
        if !self.layout.fences.iter().any(|f| f.id == id) {
            self.personalize = None; // the box was deleted
            self.personalize_before = None;
            self.personalize_before_looks = None;
            return;
        }
        #[cfg(windows)]
        if let Some(mut hosts) = self.hosts.take() {
            let s = desktop::system_scale();
            let [sw, sh] = desktop::primary_screen_points();
            let (w, h) = (880.0_f32.min(sw - 40.0), 640.0_f32.min(sh - 80.0));
            let (x, y) = (((sw - w) / 2.0).max(0.0), ((sh - h) / 2.0).max(0.0));
            let mut rect_px = [(x * s) as i32, (y * s) as i32, (w * s) as i32, (h * s) as i32];
            // A window being opened goes beside its box (one already open stays where the person
            // put it: `panel` only uses this place when it creates the window).
            if hosts.panel_hwnd(PERSONALIZE_PANEL).is_none() {
                if let Some(f) = self.layout.fences.iter().find(|f| f.id == id) {
                    let [bx, by, bw, bh] = f.rect;
                    let bh = if f.expanded { bh } else { ROLLED_HEIGHT };
                    let box_px = [(bx * s) as i32, (by * s) as i32, ((bx + bw) * s) as i32, ((by + bh) * s) as i32];
                    // 880 x 640 again: the box's monitor may be bigger than the main one.
                    let size = [(880.0 * s) as i32, (640.0 * s) as i32];
                    if let Some(r) = place_beside(box_px, size, &desktop::work_areas_px(), (8.0 * s) as i32) {
                        rect_px = r;
                    }
                }
            }
            let force = self.panel_force;
            // Remember the box as it is when the window opens (or switches to another box).
            if self.personalize_before.as_ref().map(|f| f.id != id).unwrap_or(true) {
                self.personalize_before = self.layout.fences.iter().find(|f| f.id == id).cloned();
                self.personalize_before_looks = Some((self.layout.look_presets.clone(), self.layout.settings.default_look.clone(), self.layout.settings.default_look_name.clone()));
                self.personalize_touched.clear();
                self.personalize_before_all.clear();
                self.personalize_ask_all = false;
            }
            let mut close = false;
            let mut cancel = false;
            let mut dirty = false;
            // For the tab rules' counts: the items an auto-sort box sorts (on the desktop, in no other box).
            let (claimed, _) = self.claimed_and_targets(layout_fingerprint(&self.layout).0);
            let all_items = &self.items;
            let fences = &mut self.layout.fences;
            // The box and the saved looks as they were when the window opened, to tell whether Esc would
            // throw changes away.
            let before_box = self.personalize_before.as_ref();
            let before_looks = self.personalize_before_looks.as_ref().and_then(|b| serde_json::to_value(b).ok());
            let presets = &mut self.layout.look_presets;
            let settings = &mut self.layout.settings;
            let actions = &mut self.actions;
            let mut tab = self.personalize_tab;
            let mut resize = false;
            let default_rules = settings.categories.clone();
            let touched = &mut self.personalize_touched;
            let before_all = &self.personalize_before_all;
            let ask_all = &mut self.personalize_ask_all;
            hosts.panel(PERSONALIZE_PANEL, crate::host::PanelKind::Settings, "Personalize", rect_px, false, force, |pctx| {
                // The window's close button keeps the changes (like Done); Esc cancels them.
                if pctx.input(|i| i.viewport().close_requested()) {
                    close = true;
                }
                // Esc undoes the changes, but after changes it asks first: a second Esc within a few seconds
                // (or the Cancel button) does it.
                let armed_id = egui::Id::new("personalize-esc-armed");
                let now = pctx.input(|i| i.time);
                let armed = pctx.data(|d| d.get_temp::<f64>(armed_id)).is_some_and(|t| now - t < ESC_ASK_SECS);
                if pctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    let changed = fences.iter().find(|f| f.id == id).zip(before_box).is_some_and(|(f, b)| cancel_would_change(f, b, touched))
                        || serde_json::to_value((&*presets, &settings.default_look, &settings.default_look_name)).ok() != before_looks
                        || restore_looks(&mut fences.clone(), before_all, id);
                    if changed && !armed {
                        pctx.data_mut(|d| d.insert_temp(armed_id, now));
                        pctx.request_repaint_after(std::time::Duration::from_secs_f64(ESC_ASK_SECS + 0.2));
                    } else {
                        cancel = true;
                    }
                }
                let Some(fence) = fences.iter_mut().find(|f| f.id == id) else { return };
                let widget_kind = fence.widget.as_ref().and_then(|w| widgets::find(&w.kind));
                egui::TopBottomPanel::top("look-top").frame(egui::Frame::new().fill(crate::theme::bar()).inner_margin(10.0)).show(pctx, |ui| {
                    ui.horizontal(|ui| {
                        // One line, one size: "Personalize  Weather" (the box name softer).
                        let mut job = egui::text::LayoutJob::default();
                        let fmt = |c: Color32| egui::TextFormat { font_id: FontId::proportional(18.0), color: c, valign: Align::Center, ..Default::default() };
                        job.append(t("Personalizing box"), 0.0, fmt(crate::theme::strong()));
                        job.append(&fence.name, 12.0, fmt(crate::theme::soft()));
                        ui.label(job);
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(t("Done")).clicked() {
                                close = true;
                            }
                            if ui.button(t("Cancel")).on_hover_text(t("Undo the changes made in this window")).clicked() {
                                cancel = true;
                            }
                        });
                    });
                    if armed {
                        ui.label(egui::RichText::new(t("Press Esc again to undo your changes, or click Done to keep them.")).size(12.5).color(Color32::from_rgb(230, 170, 60)));
                    }
                });
                // The list of categories (only those that apply to this box).
                let has_widget_settings = widget_kind.map(|k| (k.make)().has_settings()).unwrap_or(false);
                let kind_tab_ok = fence.rule_tabs() || fence.folder.is_some();
                let applies = |c: PTab| match c {
                    PTab::Icons => fence.widget.is_none(),
                    PTab::Widget => has_widget_settings,
                    PTab::Kinds => kind_tab_ok,
                    _ => true,
                };
                if !applies(tab) {
                    tab = PTab::Colour;
                }
                egui::SidePanel::left("look-nav")
                    .resizable(false)
                    .exact_width(200.0)
                    .frame(egui::Frame::new().fill(crate::theme::bar()).inner_margin(8.0))
                    .show(pctx, |ui| {
                        let entries = [
                            (PTab::Looks, t("Looks")),
                            (PTab::Colour, t("Background")),
                            (PTab::Shape, t("Shape and border")),
                            (PTab::Depth, t("Depth and effects")),
                            (PTab::Title, t("Title and tabs")),
                            (PTab::Text, t("Text and font")),
                            (PTab::Icons, t("Icons and layout")),
                            (PTab::Widget, t("Widget settings")),
                            (PTab::Kinds, t("Tabs by kind")),
                        ];
                        let items: Vec<Option<(PTab, &str)>> = entries.iter().filter(|(c, _)| applies(*c)).map(|(c, n)| Some((*c, *n))).collect();
                        nav_list(ui, &items, &mut tab);
                    });
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::theme::bg()).inner_margin(10.0)).show(pctx, |ui| {
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        match (tab, widget_kind, fence.widget.as_mut()) {
                            (PTab::Widget, Some(kind), Some(wc)) => {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                let was = wc.data.clone();
                                crate::widgets::set_current_box(ui.ctx(), fence.id);
                                let edited = (kind.make)().settings(ui, &mut wc.data);
                                dirty |= edited;
                                // (Only what the person changed: some settings also write their defaults.)
                                if edited && wc.data != was {
                                    if let (Some(a), Some(b)) = (was.as_object(), wc.data.as_object()) {
                                        touched.extend(a.keys().chain(b.keys()).filter(|k| a.get(*k) != b.get(*k)).cloned());
                                    }
                                }
                                // A widget can ask for a box size that fits a look it offers.
                                if let Some(size) = wc.data.as_object_mut().and_then(|o| o.remove("resize_to")) {
                                    if let (Some(w), Some(h)) = (size[0].as_f64(), size[1].as_f64()) {
                                        fence.rect[2] = w as f32;
                                        fence.rect[3] = h as f32;
                                        resize = true;
                                    }
                                }
                            }
                            (PTab::Looks, _, _) => {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                dirty |= presets_row(ui, fence, presets, actions, settings, ask_all);
                            }
                            (PTab::Kinds, _, _) if kind_tab_ok => {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                if fence.folder.is_some() {
                                    let mut on = fence.kind_tabs;
                                    if ui.checkbox(&mut on, t("Sort into tabs by kind")).on_hover_text(t("Splits this folder's items into tabs (Apps, Files, Pictures…) using the auto-sort tab rules")).changed() {
                                        fence.kind_tabs = on;
                                        fence.sel_tab = 0;
                                        dirty = true;
                                    }
                                }
                                if let Some(sm) = fence.smart.clone() {
                                    ui.label(egui::RichText::new(t("Smart box: each tab is a search through this folder and the folders inside it. A file shows in every tab whose conditions it meets; files that meet none are not shown.")).color(crate::theme::faint()).size(12.0));
                                    ui.label(egui::RichText::new(sm.root.clone()).size(12.5).color(crate::theme::soft()));
                                    let mut depth = sm.depth.clamp(1, crate::model::SmartSpec::MAX_DEPTH);
                                    ui.horizontal(|ui| {
                                        ui.label(t("Folders deep to look:"));
                                        egui::ComboBox::from_id_salt("smart-depth").selected_text(depth.to_string()).width(60.0).show_ui(ui, |ui| {
                                            for d in 1..=crate::model::SmartSpec::MAX_DEPTH {
                                                ui.selectable_value(&mut depth, d, d.to_string());
                                            }
                                        });
                                    });
                                    if depth != sm.depth {
                                        if let Some(s) = fence.smart.as_mut() {
                                            s.depth = depth;
                                        }
                                        dirty = true;
                                        actions.push(Act::RefreshWatched);
                                    }
                                    let root_l = sm.root.trim_end_matches(['\\', '/']).to_lowercase();
                                    let rule_items: Vec<&DeskItem> = all_items.values().filter(|it| { let l = it.path.to_lowercase(); l.starts_with(&format!("{root_l}\\")) || l.starts_with(&format!("{root_l}/")) }).collect();
                                    let rules = fence.categories.get_or_insert_with(Vec::new);
                                    ui.add_space(4.0);
                                    dirty |= rules_editor(ui, "box-rules", rules, &rule_items, true);
                                    if ui.button(t("Add search")).clicked() {
                                        rules.push(crate::model::CategoryRule { name: t("New tab").into(), kind: 1, ..Default::default() });
                                        dirty = true;
                                    }
                                } else if fence.rule_tabs() {
                                ui.label(egui::RichText::new(t("Each tab collects items by file type, name pattern (* and ?) and/or how recently they changed; the first matching rule wins. Drag the handle to change the order of the tabs. Folders and everything else get their own tabs.")).color(crate::theme::faint()).size(12.0));
                                let own = fence.categories.is_some();
                                if ui.radio(!own, t("Use the default tabs (set in Settings)")).clicked() && own {
                                    fence.categories = None;
                                    dirty = true;
                                }
                                if ui.radio(own, t("Tabs just for this box")).clicked() && !own {
                                    fence.categories = Some(default_rules.clone());
                                    dirty = true;
                                }
                                let rule_items: Vec<&DeskItem> = match fence.shown_folder() {
                                    // A folder box sorts what is in its folder; an auto-sort box what no box holds.
                                    Some(dir) => {
                                        let dir_l = dir.trim_end_matches(['\\', '/']).to_lowercase();
                                        all_items.values().filter(|it| std::path::Path::new(&it.path).parent().map(|p| p.to_string_lossy().to_lowercase() == dir_l).unwrap_or(false)).collect()
                                    }
                                    None => all_items.iter().filter(|(k, it)| it.on_desktop && !claimed.contains(*k)).map(|(_, it)| it).collect(),
                                };
                                if let Some(rules) = fence.categories.as_mut() {
                                    ui.add_space(4.0);
                                    dirty |= rules_editor(ui, "box-rules", rules, &rule_items, false);
                                    ui.horizontal(|ui| {
                                        if ui.button(t("Add tab rule")).clicked() {
                                            rules.push(crate::model::CategoryRule { name: t("New tab").into(), ..Default::default() });
                                            dirty = true;
                                        }
                                        if ui.button(t("Copy the default tabs")).clicked() {
                                            *rules = default_rules.clone();
                                            dirty = true;
                                        }
                                    });
                                }
                                }
                            }
                            _ => {
                                let edited = match tab {
                                    PTab::Colour => tab_colour(ui, fence),
                                    PTab::Shape => tab_shape(ui, fence),
                                    PTab::Depth => tab_depth(ui, fence),
                                    PTab::Title => tab_title(ui, fence),
                                    PTab::Text => tab_text(ui, fence),
                                    _ => tab_icons(ui, fence),
                                };
                                if edited {
                                    // The look is no longer the one picked in the list.
                                    let id = fence.id;
                                    ui.data_mut(|d| {
                                        d.remove::<usize>(sel_key(id));
                                        d.insert_temp(custom_key(id), true);
                                    });
                                }
                                dirty |= edited;
                            }
                        }
                    });
                });
            });
            self.personalize_tab = tab;
            // The boxes' looks before the first "give it to all" (which runs after this window).
            if self.personalize_before_all.is_empty() && self.actions.iter().any(|a| matches!(a, Act::ApplyLookToAll(_))) {
                self.personalize_before_all = looks_of(&self.layout.fences);
            }
            if std::mem::take(&mut self.focus_personalize) {
                hosts.apply(PERSONALIZE_PANEL, &ViewportCommand::Focus);
            }
            if cancel {
                // Put the box back as it was (see `cancelled_box`).
                if let (Some(before), Some(f)) = (self.personalize_before.as_ref(), self.layout.fences.iter_mut().find(|f| f.id == id)) {
                    let back = cancelled_box(f, before, &self.personalize_touched);
                    // Undo a size a widget look asked for.
                    resize |= back.rect != f.rect;
                    *f = back;
                    dirty = true;
                }
                // The saved looks and the default look go back too (a look saved, deleted, renamed or made
                // the default in this window).
                if let Some((presets, default_look, default_name)) = self.personalize_before_looks.clone() {
                    self.layout.look_presets = presets;
                    self.layout.settings.default_look = default_look;
                    self.layout.settings.default_look_name = default_name;
                    dirty = true;
                }
                // And the other boxes, if the look was given to all of them.
                dirty |= restore_looks(&mut self.layout.fences, &self.personalize_before_all, id);
                close = true;
            }
            if close {
                hosts.close_panel(PERSONALIZE_PANEL);
                self.personalize = None;
                self.personalize_before = None;
                self.personalize_before_looks = None;
                self.personalize_before_all.clear();
                self.personalize_ask_all = false;
            }
            self.hosts = Some(hosts);
            if resize {
                self.place_box(id);
            }
            if dirty {
                self.mark_dirty();
                self.redraw_all = true;
            }
        }
    }
}

/// Height of a normal button in this ui, so a text field next to buttons can match it.
fn button_height(ui: &egui::Ui) -> f32 {
    (ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y).max(ui.spacing().interact_size.y)
}

#[cfg(test)]
mod cancel_tests {
    use super::*;
    use serde_json::json;

    fn widget_box() -> Fence {
        Fence { widget: Some(WidgetConfig { kind: "timer".into(), data: json!({ "len": 5, "end": 0 }) }), ..Fence::default() }
    }

    #[test]
    fn cancel_puts_every_box_look_back_and_nothing_else() {
        let a = Fence { id: 1, corner: 2.0, ..Fence::default() };
        let b = Fence { id: 2, corner: 4.0, color: [9, 9, 9], ..Fence::default() };
        let gone = Fence { id: 3, ..Fence::default() };
        let before = super::looks_of(&[a.clone(), b.clone(), gone]);
        // The look went to all boxes; box 2 was also moved, and box 4 made meanwhile.
        let new = Fence { id: 4, corner: 20.0, ..Fence::default() };
        let mut now = vec![a.clone(), Fence { corner: 2.0, color: a.color, rect: [1.0, 2.0, 3.0, 4.0], ..b.clone() }, new];
        assert!(super::restore_looks(&mut now, &before, 1));
        assert_eq!((now[1].corner, now[1].color, now[1].rect), (4.0, [9, 9, 9], [1.0, 2.0, 3.0, 4.0]));
        assert_eq!((now.len(), now[2].corner), (3, 20.0));
        assert!(!super::restore_looks(&mut now, &before, 1));
    }

    #[test]
    fn what_cancel_would_undo_counts_as_a_change() {
        let before = widget_box();
        let none = HashSet::new();
        assert!(!cancel_would_change(&before, &before, &none));
        // The box moved, rolled up, and its timer started by itself: Cancel keeps all that.
        let mut now = before.clone();
        now.rect[0] += 40.0;
        now.expanded = !now.expanded;
        now.widget.as_mut().unwrap().data["end"] = json!(12345);
        assert!(!cancel_would_change(&now, &before, &none));
        // A setting changed in the window.
        now.widget.as_mut().unwrap().data["len"] = json!(10);
        let touched: HashSet<String> = ["len".to_string()].into();
        assert!(cancel_would_change(&now, &before, &touched));
        assert_eq!(cancelled_box(&now, &before, &touched).widget.unwrap().data, json!({ "len": 5, "end": 12345 }));
        // The look, or the size.
        assert!(cancel_would_change(&Fence { alpha: before.alpha.wrapping_add(1), ..before.clone() }, &before, &none));
        assert!(cancel_would_change(&Fence { rect: [0.0, 0.0, 999.0, 999.0], ..before.clone() }, &before, &none));
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_header_style, apply_look_entry, contrast_ratio, make_text_readable, reset_to_default_look, text_hard_to_read};
    use crate::model::{builtin_look_presets, Fence, LookPreset, TabPos, TitlePos};

    fn own_box() -> Fence {
        Fence { title_icon: "♪".into(), title_pos: TitlePos::Top, title_align: 1, bg_image: Some("C:\\pics\\own.jpg".into()), bg_dim: 40, ..Fence::default() }
    }

    fn saved_look() -> LookPreset {
        let look = Fence {
            title_icon: "★".into(),
            title_pos: TitlePos::Hidden,
            title_on_hover: true,
            corner: 2.0,
            bg_image: Some("C:\\pics\\saved.jpg".into()),
            bg_dim: 10,
            ..Fence::default()
        };
        LookPreset { name: "Mine".into(), look }
    }

    /// A built-in look keeps the box's picture; with the "keep" options on it also keeps the
    /// title symbol and placement, and with them off it takes the look's (default) title.
    #[test]
    fn builtin_look_keeps_picture_and_follows_keep_options() {
        let builtin = builtin_look_presets();
        let saved = vec![saved_look()];
        for i in 0..builtin.len() {
            let mut f = own_box();
            apply_look_entry(&mut f, &builtin, &saved, i, true, true);
            assert_eq!((f.title_icon.as_str(), f.title_pos, f.title_align), ("♪", TitlePos::Top, 1), "{}", builtin[i].name);
            assert_eq!((f.bg_image.as_deref(), f.bg_dim), (Some("C:\\pics\\own.jpg"), 40), "{}", builtin[i].name);
            let mut g = own_box();
            apply_look_entry(&mut g, &builtin, &saved, i, false, false);
            assert_eq!((g.title_icon.as_str(), g.title_pos), (builtin[i].look.title_icon.as_str(), builtin[i].look.title_pos), "{}", builtin[i].name);
            assert_eq!(g.bg_image.as_deref(), Some("C:\\pics\\own.jpg"), "{}", builtin[i].name);
        }
    }

    /// A saved look comes after the built-in ones, brings its own picture, and follows the
    /// "keep" options each on its own.
    #[test]
    fn saved_look_follows_each_keep_option() {
        let builtin = builtin_look_presets();
        let saved = vec![saved_look()];
        let i = builtin.len();
        let mut a = own_box();
        apply_look_entry(&mut a, &builtin, &saved, i, true, false);
        assert_eq!((a.title_icon.as_str(), a.title_pos, a.title_on_hover, a.corner), ("♪", TitlePos::Hidden, true, 2.0));
        assert_eq!((a.bg_image.as_deref(), a.bg_dim), (Some("C:\\pics\\saved.jpg"), 10));
        let mut b = own_box();
        apply_look_entry(&mut b, &builtin, &saved, i, false, true);
        assert_eq!((b.title_icon.as_str(), b.title_pos, b.title_align, b.title_on_hover), ("★", TitlePos::Top, 1, false));
    }

    #[test]
    fn contrast_flags_text_that_blends_into_the_box() {
        assert!((contrast_ratio([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 0.01);
        let mut f = Fence { color: [10, 10, 14], alpha: 255, text_color: [30, 30, 30], ..Fence::default() };
        assert!(text_hard_to_read(&f));
        make_text_readable(&mut f);
        assert!(!text_hard_to_read(&f));
        assert_eq!(f.text_color, [240, 240, 240]);
        // A pale box wants dark text.
        let mut pale = Fence { color: [235, 235, 240], alpha: 255, text_color: [240, 240, 240], ..Fence::default() };
        assert!(text_hard_to_read(&pale));
        make_text_readable(&mut pale);
        assert_eq!(pale.text_color, [20, 20, 20]);
        // Always-dark ink turns a light colour dark, so a light choice also switches the mode.
        let mut forced = Fence { color: [10, 10, 14], alpha: 255, text_mode: 2, ..Fence::default() };
        assert!(text_hard_to_read(&forced));
        make_text_readable(&mut forced);
        assert_eq!(forced.text_mode, 1);
        assert!(!text_hard_to_read(&forced));
    }

    #[test]
    fn reset_gives_the_program_look_or_the_chosen_default() {
        let mut f = own_box();
        f.corner = 3.0;
        f.blur_bright = 40;
        let s = crate::model::Settings { look_keep_title_icon: true, look_keep_title_pos: true, ..Default::default() };
        reset_to_default_look(&mut f, &s);
        assert_eq!((f.corner, f.blur_bright), (Fence::default().corner, 0));
        // The picture and the title symbol stay.
        assert_eq!(f.bg_image.as_deref(), Some("C:\\pics\\own.jpg"));
        assert_eq!(f.title_icon, "♪");
        let s2 = crate::model::Settings { default_look: Some(Box::new(saved_look().look)), ..Default::default() };
        reset_to_default_look(&mut f, &s2);
        assert_eq!(f.corner, 2.0);
    }

    #[test]
    fn quick_header_styles_set_title_and_tabs_only() {
        let mut f = own_box();
        f.color = [1, 2, 3];
        apply_header_style(&mut f, 1);
        assert!(f.tabs_in_title && f.title_caps && f.title_pos == TitlePos::Top && f.tab_pos == TabPos::Top);
        apply_header_style(&mut f, 3);
        assert!(!f.tabs_in_title && !f.title_caps && f.tab_pos == TabPos::Right && f.side_tabs == 2);
        apply_header_style(&mut f, 0);
        assert_eq!((f.tab_pos, f.title_pos, f.side_tabs, f.header_style), (Fence::default().tab_pos, Fence::default().title_pos, 0, 0));
        assert_eq!(f.color, [1, 2, 3]);
    }

    /// An entry past the end of both lists (e.g. a look deleted meanwhile) changes nothing.
    #[test]
    fn missing_entry_changes_nothing() {
        let builtin = builtin_look_presets();
        let saved = vec![saved_look()];
        let mut f = own_box();
        apply_look_entry(&mut f, &builtin, &saved, builtin.len() + 1, false, false);
        assert_eq!(serde_json::to_value(&f).expect("f"), serde_json::to_value(own_box()).expect("own"));
    }
}

#[cfg(test)]
mod place_tests {
    use super::place_beside;

    const MAIN: [i32; 4] = [0, 0, 1920, 1040];
    const SECOND_LEFT: [i32; 4] = [-2560, -200, 0, 1200];
    const SIZE: [i32; 2] = [880, 640];

    #[test]
    fn right_then_left_then_below_then_above() {
        let areas = [MAIN];
        assert_eq!(place_beside([100, 100, 600, 400], SIZE, &areas, 8), Some([608, 100, 880, 640]));
        assert_eq!(place_beside([1300, 100, 1800, 400], SIZE, &areas, 8), Some([412, 100, 880, 640]));
        // Wide box near the top: under it. Near the bottom: over it.
        assert_eq!(place_beside([300, 0, 1600, 200], SIZE, &areas, 8), Some([300, 208, 880, 640]));
        assert_eq!(place_beside([300, 800, 1600, 1000], SIZE, &areas, 8), Some([300, 152, 880, 640]));
        // Near the bottom edge with room at the side: pushed up into the work area.
        assert_eq!(place_beside([0, 900, 300, 1040], SIZE, &areas, 8), Some([308, 400, 880, 640]));
    }

    #[test]
    fn stays_on_the_box_monitor_with_negative_coordinates() {
        let areas = [MAIN, SECOND_LEFT];
        assert_eq!(place_beside([-2500, -150, -2000, 200], SIZE, &areas, 8), Some([-1992, -150, 880, 640]));
        // At the right edge of the second monitor: to the left of the box, not onto the main one.
        assert_eq!(place_beside([-500, 100, 0, 400], SIZE, &areas, 8), Some([-1388, 100, 880, 640]));
    }

    #[test]
    fn no_room_or_no_monitor() {
        assert_eq!(place_beside([100, 100, 1800, 900], SIZE, &[MAIN], 8), None);
        assert_eq!(place_beside([100, 100, 600, 400], SIZE, &[], 8), None);
        // A small monitor: the window is made to fit it.
        assert_eq!(place_beside([0, 0, 100, 100], SIZE, &[[0, 0, 1280, 600]], 8), Some([108, 0, 880, 600]));
    }
}
