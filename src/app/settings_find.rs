//! "Find a setting": one table of every line of the Settings window, by page. A new line on a page
//! gets an entry here too. Pure logic.

use super::Page;
use crate::i18n::t;
use crate::search::fold;

pub(super) struct Entry {
    pub(super) page: Page,
    /// The line's title, as written on the page (English; shown through `t()`).
    pub(super) title: &'static str,
    /// Its hint, or "".
    hint: &'static str,
    /// Other texts that find it: buttons on the line, its page's name.
    extra: &'static [&'static str],
}

impl Entry {
    /// The title as a result shows it (without the colon of a label).
    pub(super) fn shown_title(&self) -> &'static str {
        t(self.title).trim_end_matches([':', ' '])
    }
}

const fn entry(page: Page, title: &'static str, hint: &'static str, extra: &'static [&'static str]) -> Entry {
    Entry { page, title, hint, extra }
}

/// In the order of the pages.
pub(super) static ENTRIES: &[Entry] = &[
    entry(Page::General, "Language", "", &[]),
    entry(Page::General, "Start with Windows", "", &[]),
    entry(Page::General, "Low priority", "Never slows other programs", &[]),
    entry(Page::General, "Pause while a full-screen app or game is running", "No redraws, and the shortcuts are free for the game", &[]),
    entry(Page::General, "Updates", "", &["Check now"]),
    entry(Page::General, "Look for new versions automatically", "Once a day. You decide when to install.", &[]),
    entry(Page::General, "Data folder", "Your layout, backups and log", &[]),
    entry(Page::General, "Quit DesktopShepherd", "Windows shows its own desktop icons again", &[]),
    entry(Page::Boxes, "Boxes", "", &[]),
    entry(Page::Boxes, "Icon boxes", "", &[]),
    entry(Page::Boxes, "Widgets", "", &[]),
    entry(Page::Boxes, "New box", "", &[]),
    entry(Page::Boxes, "Auto-sort box", "Collects every desktop item no other box holds, sorted into tabs by kind", &["New box"]),
    entry(Page::Boxes, "Folder box", "A box that shows what is in a folder, live", &["New box"]),
    entry(Page::Boxes, "Smart box", "A box that searches a folder and the folders inside it, live", &["New box"]),
    entry(Page::Boxes, "Games box", "A box that fills itself with the games installed from Steam, Epic, GOG, Ubisoft, the EA app and the Xbox app", &["New box"]),
    entry(Page::Boxes, "Add widget…", "", &[]),
    entry(Page::Boxes, "Recently deleted:", "Bring this box back", &[]),
    entry(Page::Boxes, "Rename", "", &[]),
    entry(Page::Boxes, "Personalize", "", &[]),
    entry(Page::Boxes, "Roll up", "", &["Unroll"]),
    entry(Page::Boxes, "Lock position and size", "", &[]),
    entry(Page::Boxes, "Delete box", "", &[]),
    entry(Page::Behaviour, "Open rolled-up boxes with the mouse", "", &["At once", "After a short pause", "Only on click", "Only on double-click"]),
    entry(Page::Behaviour, "Animate boxes when they open and roll up", "", &[]),
    entry(Page::Behaviour, "Fade boxes while the mouse is away", "", &[]),
    entry(Page::Behaviour, "Fade strength and delay", "", &[]),
    entry(Page::Behaviour, "Snap boxes to each other and to the screen edges", "Hold Alt while moving or resizing a box to place it freely.", &[]),
    entry(Page::Behaviour, "Gap between boxes", "", &[]),
    entry(Page::Behaviour, "Also snap to a grid", "", &[]),
    entry(Page::Behaviour, "Grid size", "", &[]),
    entry(Page::Icons, "Add \"DesktopShepherd\" to the desktop's right-click menu (new box or widget where you click)", "On Windows 11 it is under \"Show more options\". Or press Ctrl+Alt+B anywhere and drag a rectangle.", &[]),
    entry(Page::Icons, "Hide Windows' own desktop icons (the boxes show them)", "They always come back when DesktopShepherd closes, even after a crash.", &[]),
    entry(Page::Icons, "Hide \".lnk\" on shortcuts, even when other file extensions show", "File extensions follow File Explorer (View > Show > File name extensions).", &[]),
    entry(Page::Icons, "Remember icon pictures between starts (they show at once after a restart)", "", &[]),
    entry(Page::Icons, "New desktop items go to", "", &[]),
    entry(Page::Icons, "Broken shortcuts", "Shortcuts on the desktop whose program or file no longer exists. Shortcuts to network folders or to drives that aren't plugged in are never listed.", &["Look for broken shortcuts"]),
    entry(Page::Search, "Quick search also finds programs (from the Start menu)", "", &[]),
    entry(Page::Search, "Quick search also finds Windows settings", "", &[]),
    entry(Page::Search, "Quick search shortcut:", "", &[]),
    entry(Page::Search, "Hide / show all boxes:", "", &[]),
    entry(Page::Search, "Quick reveal (boxes above the windows for a moment):", "", &[]),
    entry(Page::Search, "Next / previous page of boxes", "", &[]),
    entry(Page::Search, "Draw a new box", "", &[]),
    entry(Page::Search, "Typing on the desktop:", "", &[]),
    entry(Page::Search, "Box shortcuts", "Chosen in each box's menu, under Keyboard shortcut.", &[]),
    entry(Page::Appearance, "Menus and settings", "", &["Like Windows", "Dark", "Light"]),
    entry(Page::Appearance, "Looks for boxes", "Pick a look to make it the default for new boxes, or give it to every box. A single box is changed in its own Personalize window.", &[]),
    entry(Page::Appearance, "Title symbol", "When applying a look, keep each box's own:", &[]),
    entry(Page::Appearance, "Title position and visibility", "When applying a look, keep each box's own:", &[]),
    entry(Page::Appearance, "Frosted glass: set each box's blur in its menu (Personalize > Background).", "", &[]),
    entry(Page::Appearance, "Use Windows' accent colour for highlights", "", &[]),
    entry(Page::Appearance, "Darker text on bright wallpapers", "", &[]),
    entry(Page::Appearance, "Evening hours (for boxes that get darker):", "", &[]),
    entry(Page::Appearance, "Look in the evening:", "Every box wears this look in the evening hours and gets its own back in the morning; changes made to a box's look in the evening are replaced then.", &[]),
    entry(Page::Monitors, "Bring every box back on screen", "", &["Monitors and layout"]),
    entry(Page::Monitors, "Bind each box to:", "The monitor's role (main, second…): when the roles change, the boxes move with them", &["The monitor itself: boxes always stay on the monitor where they were created or moved"]),
    entry(Page::Monitors, "Remember box positions for each monitor setup (e.g. laptop alone / docked)", "", &[]),
    entry(Page::Monitors, "Each Windows virtual desktop shows its own page of boxes (desktop 1 = page 1, desktop 2 = page 2…)", "", &[]),
    entry(Page::Rules, "Sorting rules", "", &["Add sorting rule"]),
    entry(Page::Rules, "Reset to defaults", "", &["Sorting rules"]),
    entry(Page::Backup, "Automatic copies", "A copy of your layout is kept each time DesktopShepherd starts (the last 10).", &["Backup and sync"]),
    entry(Page::Backup, "Your own snapshots", "Save the layout under a name (for example \"Work\") and come back to it any time.", &["Backup and sync"]),
    entry(Page::Backup, "Save the layout now", "", &[]),
    entry(Page::Backup, "Layout file", "Move your boxes to another PC", &["Export…", "Import…", "Backup and sync"]),
    entry(Page::Backup, "Keep my boxes in OneDrive", "Shared between my PCs. Each PC keeps its boxes on its own monitors.", &["Backup and sync"]),
];

/// Lines the Microsoft Store edition doesn't have.
const NOT_IN_STORE: [&str; 2] = ["Look for new versions automatically", "Add \"DesktopShepherd\" to the desktop's right-click menu (new box or widget where you click)"];

/// The entries (positions in `ENTRIES`) whose texts, in the language in use, hold `query`.
/// Capitals and accents don't matter.
pub(super) fn find(query: &str, store: bool) -> Vec<usize> {
    find_in(query, store, t)
}

/// `find` with the translation given, so tests don't depend on the language in use.
fn find_in(query: &str, store: bool, tr: fn(&'static str) -> &'static str) -> Vec<usize> {
    let q = fold(query.trim());
    if q.is_empty() {
        return Vec::new();
    }
    let has = |text: &'static str| !text.is_empty() && fold(tr(text)).contains(&q);
    ENTRIES
        .iter()
        .enumerate()
        .filter(|(_, e)| !(store && NOT_IN_STORE.contains(&e.title)))
        .filter(|(_, e)| has(e.title) || has(e.hint) || e.extra.iter().any(|x| has(x)))
        .map(|(i, _)| i)
        .collect()
}

/// Every text of the table, so a test can check each is translated.
#[cfg(test)]
pub(crate) fn search_keys() -> Vec<&'static str> {
    ENTRIES.iter().flat_map(|e| [e.title, e.hint].into_iter().chain(e.extra.iter().copied())).filter(|s| !s.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_entries() {
        for page in [Page::General, Page::Boxes, Page::Behaviour, Page::Icons, Page::Search, Page::Appearance, Page::Monitors, Page::Rules, Page::Backup] {
            assert!(ENTRIES.iter().any(|e| e.page == page), "a page has no searchable line");
        }
    }

    #[test]
    fn finds_by_any_text_of_a_line() {
        let titles = |q: &str, store: bool| find_in(q, store, |s| s).into_iter().map(|i| ENTRIES[i].title).collect::<Vec<_>>();
        assert!(titles("BACKUP", false).contains(&"Data folder"));
        assert!(titles("export", false).contains(&"Layout file"));
        assert!(titles("new versions", true).is_empty());
        assert!(titles("zzzz", false).is_empty());
        assert!(titles("  ", false).is_empty());
    }
}
