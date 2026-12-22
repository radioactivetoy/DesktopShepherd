use super::*;

pub enum TrayCmd {
    Open,
    NewBox,
    DrawBox,
    UndoDelete,
    Search,
    HideShow,
    Reveal,
    NextPage,
    PrevPage,
    Quit,
}

/// Fonts and the Windows 11 dark look for a drawing context. `extra_fonts`: the fonts boxes use
/// (names from `fence_view::FONTS`), each loaded from the Windows Fonts folder as its own family.
/// The highlight colour: Windows' accent colour (Settings > Desktop "Use Windows' accent colour"),
/// or Windows 11's default light blue.
static ACCENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x4C_C2_FF);

pub fn accent() -> Color32 {
    let v = ACCENT.load(std::sync::atomic::Ordering::Relaxed);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Reads Windows' accent colour (if `follow`), made light enough to read on the dark boxes.
/// Returns true if it changed.
pub(super) fn refresh_accent(follow: bool) -> bool {
    let mut rgb: u32 = 0x4C_C2_FF;
    #[cfg(windows)]
    if follow {
        use winreg::enums::HKEY_CURRENT_USER;
        if let Ok(k) = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Microsoft\\Windows\\DWM") {
            if let Ok(v) = k.get_value::<u32, _>("AccentColor") {
                // Stored as 0xAABBGGRR.
                let (r, g, b) = ((v & 0xFF) as f32, ((v >> 8) & 0xFF) as f32, ((v >> 16) & 0xFF) as f32);
                // Too dark to read on dark glass: mix with white until it is light enough.
                let lum = 0.299 * r + 0.587 * g + 0.114 * b;
                let t = if lum < 140.0 { ((140.0 - lum) / (255.0 - lum).max(1.0)).clamp(0.0, 0.8) } else { 0.0 };
                let mix = |c: f32| (c + (255.0 - c) * t).round() as u32;
                rgb = (mix(r) << 16) | (mix(g) << 8) | mix(b);
            }
        }
    }
    let _ = follow;
    ACCENT.swap(rgb, std::sync::atomic::Ordering::Relaxed) != rgb
}

pub(super) fn setup_style(ctx: &egui::Context, extra_fonts: &[String]) {
    let mut fonts = egui::FontDefinitions::default();
    // Use Windows' own UI font when present, for the same look as desktop captions.
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), Arc::new(egui::FontData::from_owned(bytes)));
        if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            f.insert(0, "segoe".into());
        }
    }
    // Windows 11's line icons (Segoe Fluent Icons; Windows 10's MDL2 font as a fallback),
    // used as a fallback font so menu labels can carry the same icons as system menus.
    for file in ["C:\\Windows\\Fonts\\SegoeIcons.ttf", "C:\\Windows\\Fonts\\segmdl2.ttf"] {
        if let Ok(bytes) = std::fs::read(file) {
            fonts.font_data.insert("win-icons".into(), Arc::new(egui::FontData::from_owned(bytes)));
            if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                f.push("win-icons".into());
            }
            break;
        }
    }
    // The fonts chosen in boxes (Personalize > Font): each falls back to the default fonts for
    // characters it lacks (icons, other scripts).
    let fallback: Vec<String> = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    for name in extra_fonts {
        let Some((_, file)) = fv::FONTS.iter().find(|(n, _)| *n == name.as_str()) else { continue };
        if let Ok(bytes) = std::fs::read(fv::fonts_dir().join(file)) {
            fonts.font_data.insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));
            let mut chain = vec![name.clone()];
            chain.extend(fallback.iter().cloned());
            fonts.families.insert(egui::FontFamily::Name(name.as_str().into()), chain);
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_visuals(egui::Visuals::dark());
    ctx.style_mut(|s| {
        use egui::{CornerRadius, Margin, Shadow, Stroke};
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(20.0));
        s.interaction.tooltip_delay = 0.8;
        // Windows 11 dark look: rounded menus with a soft shadow, roomy rows, quiet hover.
        s.spacing.button_padding = Vec2::new(10.0, 7.0);
        s.spacing.item_spacing = Vec2::new(8.0, 4.0);
        s.spacing.menu_margin = Margin::same(5);
        s.spacing.menu_width = 250.0;
        s.spacing.interact_size.y = 30.0;
        let v = &mut s.visuals;
        let accent = accent(); // Windows' accent colour (or Windows 11's default blue)
        v.window_fill = Color32::from_rgb(44, 44, 46);
        v.panel_fill = Color32::from_rgb(32, 32, 32);
        v.extreme_bg_color = Color32::from_rgb(28, 28, 28);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_stroke = Stroke::new(1.0_f32, Color32::from_white_alpha(26));
        v.popup_shadow = Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(120) };
        v.window_shadow = Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(110) };
        v.selection.bg_fill = accent.linear_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        v.hyperlink_color = accent;
        v.slider_trailing_fill = true;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
            w.corner_radius = CornerRadius::same(4);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_white_alpha(18)); // separators
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(55, 55, 57);
        v.widgets.inactive.bg_fill = Color32::from_rgb(55, 55, 57);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_white_alpha(14));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_gray(235));
        v.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(20);
        v.widgets.hovered.bg_fill = Color32::from_white_alpha(20);
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
        v.widgets.hovered.expansion = 0.0;
        v.widgets.active.weak_bg_fill = Color32::from_white_alpha(12);
        v.widgets.active.bg_fill = Color32::from_white_alpha(12);
        v.widgets.active.expansion = 0.0;
        v.widgets.open.weak_bg_fill = Color32::from_white_alpha(20);
        v.widgets.open.bg_fill = Color32::from_white_alpha(20);
    });
}

/// Icons from Segoe Fluent Icons / Segoe MDL2 Assets.
pub(super) mod icon {
    pub const RENAME: char = '\u{E8AC}';
    pub const UP: char = '\u{E70E}';
    pub const DOWN: char = '\u{E70D}';
    pub const ADD: char = '\u{E710}';
    pub const SORT: char = '\u{E8CB}';
    pub const VIEW: char = '\u{E80A}';
    pub const GROUP: char = '\u{F168}';
    pub const COLOR: char = '\u{E790}';
    pub const SETTINGS: char = '\u{E713}';
    pub const DELETE: char = '\u{E74D}';
    pub const OPEN: char = '\u{E8E5}';
    pub const FOLDER: char = '\u{E838}';
    pub const DOCUMENT: char = '\u{E8A5}';
    pub const COPY: char = '\u{E8C8}';
    pub const PASTE: char = '\u{E77F}';
    pub const UNDO: char = '\u{E7A7}';
    pub const REDO: char = '\u{E7A6}';
    pub const MOVE: char = '\u{E8DE}';
    pub const REMOVE: char = '\u{E711}';
    pub const TAB: char = '\u{E8A9}';
    pub const AUTO: char = '\u{E8B7}';
    pub const LOCK: char = '\u{E72E}';
    pub const CHEVRON: char = '\u{E76C}';
    pub const CHECK: char = '\u{E73E}';
    pub const BACK: char = '\u{E72B}';
    pub const SEARCH: char = '\u{E721}';
    pub const GAME: char = '\u{E7FC}';
}

/// The tray icon and its menu's lines, kept so their texts can follow a change of language (the
/// icon itself stays).
#[cfg(windows)]
pub(super) struct Tray {
    _icon: tray_icon::TrayIcon,
    lines: Vec<(tray_icon::menu::MenuItem, &'static str)>,
    lang: crate::i18n::Lang,
}

#[cfg(windows)]
impl Tray {
    /// Rewrites the menu's texts if the language changed since they were last written.
    pub(super) fn follow_language(&mut self) {
        let now = crate::i18n::lang();
        if now != self.lang {
            self.lang = now;
            for (item, text) in &self.lines {
                item.set_text(t(text));
            }
        }
    }
}

#[cfg(windows)]
pub(super) fn make_tray(ctx: &egui::Context, cmds: Arc<Mutex<Vec<TrayCmd>>>) -> Option<Tray> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    // The app icon; if it can't be decoded, a small drawn one (four rounded tiles).
    let embedded = image::load_from_memory(include_bytes!("../../assets/icon/icon-32.png")).ok().map(|i| i.to_rgba8()).and_then(|b| {
        let (w, h) = (b.width(), b.height());
        tray_icon::Icon::from_rgba(b.into_raw(), w, h).ok()
    });
    let n = 32usize;
    let mut rgba = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (cx, cy) = (x % 16, y % 16);
            let inside = (2..=13).contains(&cx) && (2..=13).contains(&cy);
            if inside {
                let i = (y * n + x) * 4;
                let c: [u8; 3] = if (x < 16) ^ (y < 16) { [90, 170, 255] } else { [235, 235, 240] };
                rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    }
    let icon = match embedded {
        Some(i) => i,
        None => tray_icon::Icon::from_rgba(rgba, n as u32, n as u32).ok()?,
    };
    let menu = Menu::new();
    let mut lines: Vec<(MenuItem, &'static str)> = Vec::new();
    let mut line = |text: &'static str| {
        let item = MenuItem::new(t(text), true, None);
        lines.push((item.clone(), text));
        item
    };
    let open = line("Open DesktopShepherd");
    let new_box = line("New box");
    let search = line("Search desktop");
    let hide = line("Hide / show boxes");
    let reveal = line("Quick reveal boxes");
    let prev_page = line("Previous page of boxes");
    let next_page = line("Next page of boxes");
    let draw_box = line("Draw a new box…  (Ctrl+Alt+B)");
    let undo_delete = line("Bring back the last deleted box");
    let quit = line("Quit");
    let _ = menu.append_items(&[&open, &search, &hide, &reveal, &prev_page, &next_page, &new_box, &draw_box, &undo_delete, &PredefinedMenuItem::separator(), &quit]);
    let (open_id, new_id, quit_id, search_id, hide_id, page_id, draw_id, undo_id, reveal_id) = (open.id().clone(), new_box.id().clone(), quit.id().clone(), search.id().clone(), hide.id().clone(), next_page.id().clone(), draw_box.id().clone(), undo_delete.id().clone(), reveal.id().clone());
    let prev_id = prev_page.id().clone();
    {
        let cmds = cmds.clone();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let cmd = if e.id == open_id {
                Some(TrayCmd::Open)
            } else if e.id == new_id {
                Some(TrayCmd::NewBox)
            } else if e.id == search_id {
                Some(TrayCmd::Search)
            } else if e.id == hide_id {
                Some(TrayCmd::HideShow)
            } else if e.id == reveal_id {
                Some(TrayCmd::Reveal)
            } else if e.id == page_id {
                Some(TrayCmd::NextPage)
            } else if e.id == prev_id {
                Some(TrayCmd::PrevPage)
            } else if e.id == draw_id {
                Some(TrayCmd::DrawBox)
            } else if e.id == undo_id {
                Some(TrayCmd::UndoDelete)
            } else if e.id == quit_id {
                Some(TrayCmd::Quit)
            } else {
                None
            };
            if let (Some(c), Ok(mut v)) = (cmd, cmds.lock()) {
                v.push(c);
                ctx.request_repaint();
            }
        }));
    }
    {
        let ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                if let Ok(mut v) = cmds.lock() {
                    v.push(TrayCmd::Open);
                    ctx.request_repaint();
                }
            }
        }));
    }
    let icon = TrayIconBuilder::new()
        .with_tooltip("DesktopShepherd")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;
    Some(Tray { _icon: icon, lines, lang: crate::i18n::lang() })
}
