//! Quick search: which desktop items match what was typed, best first. Pure logic.
//!
//! A name that starts with the text comes first, then one where a word starts with it
//! ("re" finds "Resident Evil" before "Firefox"), then one that merely contains it, then a
//! match on the words' first letters ("vsc" finds "Visual Studio Code"), and last a loose match whose
//! letters appear in order. Several words ("studio code") match when each starts a word. The
//! file type also counts ("pdf" finds every PDF). Ties are sorted by name. Capitals and accents
//! don't matter (see `fold`).

use crate::model::DeskItem;

/// The text as searches compare it: lower case, Latin accents removed, ß as ss.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        fold_char(c, &mut out);
    }
    out
}

fn fold_char(c: char, out: &mut String) {
    for l in c.to_lowercase() {
        let plain = match l {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'ď' | 'đ' => "d",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'ĥ' | 'ħ' => "h",
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'ĵ' => "j",
            'ķ' => "k",
            'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
            'ŕ' | 'ŗ' | 'ř' => "r",
            'ś' | 'ŝ' | 'ş' | 'ș' | 'š' => "s",
            'ß' => "ss",
            'ţ' | 'ț' | 'ť' | 'ŧ' => "t",
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'ŵ' => "w",
            'ý' | 'ÿ' | 'ŷ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'æ' => "ae",
            'œ' => "oe",
            '’' => "'",
            // Accents written as separate marks (names copied from a Mac).
            '\u{300}'..='\u{36f}' => "",
            other => {
                out.push(other);
                continue;
            }
        };
        out.push_str(plain);
    }
}

/// Where `query` is found in `name` as `fold` sees both: the byte range of those letters in `name`
/// as written, for highlighting.
pub fn find_folded(name: &str, query: &str) -> Option<(usize, usize)> {
    let q = fold(query.trim());
    if q.is_empty() {
        return None;
    }
    // The folded name, and for each of its bytes the letter of `name` it came from.
    let mut folded = String::new();
    let mut from: Vec<(usize, usize)> = Vec::new();
    for (i, c) in name.char_indices() {
        fold_char(c, &mut folded);
        from.resize(folded.len(), (i, i + c.len_utf8()));
    }
    let at = folded.find(&q)?;
    Some((from[at].0, from[at + q.len() - 1].1))
}

/// The best matches for `query`, at most `limit`, best first. Empty query = nothing.
pub fn rank<'a>(items: impl IntoIterator<Item = &'a DeskItem>, query: &str, limit: usize) -> Vec<&'a DeskItem> {
    let q = fold(query.trim());
    if q.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u8, String, &DeskItem)> = items
        .into_iter()
        .filter_map(|it| {
            let name = fold(&it.name);
            score(&name, &it.ext, &q).map(|s| (s, name, it))
        })
        .collect();
    // Same order every time (score, name, then path), and each item once even if listed twice.
    scored.sort_by(|a, b| (a.0, &a.1, &a.2.path).cmp(&(b.0, &b.1, &b.2.path)));
    let mut seen = std::collections::HashSet::new();
    scored.retain(|s| seen.insert(s.2.path.to_lowercase()));
    scored.truncate(limit);
    scored.into_iter().map(|(_, _, it)| it).collect()
}

/// True if `q` starts a word of `name` (at the start, or after a non-letter).
fn starts_word(name: &str, q: &str) -> bool {
    name.match_indices(q).any(|(i, _)| name[..i].chars().last().map(|c| !c.is_alphanumeric()).unwrap_or(true))
}

/// 0 = starts with, 1 = a word starts with (every word of a several-word search), 2 = contains
/// (or file type), 3 = the words' first letters, 4 = letters in order.
fn score(name: &str, ext: &str, q: &str) -> Option<u8> {
    if name.starts_with(q) {
        return Some(0);
    }
    if starts_word(name, q) {
        return Some(1);
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.len() > 1 && words.iter().all(|w| starts_word(name, w)) {
        return Some(1);
    }
    if name.contains(q) || ext == q {
        return Some(2);
    }
    let initials: String = name.split(|c: char| !c.is_alphanumeric()).filter_map(|w| w.chars().next()).collect();
    if q.chars().count() >= 2 && initials.starts_with(q) {
        return Some(3);
    }
    if q.chars().count() >= 2 && in_order(name, q) {
        return Some(4);
    }
    None
}

/// Every letter of `q` appears in `name`, in the same order.
fn in_order(name: &str, q: &str) -> bool {
    let mut it = name.chars();
    q.chars().filter(|c| !c.is_whitespace()).all(|c| it.any(|n| n == c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Category;

    fn item(name: &str, ext: &str) -> DeskItem {
        DeskItem {
            path: format!("C:\\Desktop\\{name}.{ext}"),
            name: name.to_string(),
            ext: ext.to_string(),
            category: Category::Other,
            is_dir: false,
            on_desktop: true,
            size: 0,
            modified: 0,
            hidden: false,
        }
    }

    #[test]
    fn best_matches_first() {
        let items = [item("Firefox", "lnk"), item("Resident Evil", "lnk"), item("Reaper", "lnk"), item("Paint", "lnk")];
        let names: Vec<&str> = rank(&items, "re", 10).iter().map(|i| i.name.as_str()).collect();
        // starts-with (sorted by name), then contains
        assert_eq!(names, ["Reaper", "Resident Evil", "Firefox"]);
    }

    #[test]
    fn word_starts_beat_contains() {
        let items = [item("Ace Player", "lnk"), item("Stardew Valley", "lnk")];
        let names: Vec<&str> = rank(&items, "pla", 10).iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Ace Player"]);
        let names: Vec<&str> = rank(&items, "val", 10).iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Stardew Valley"]);
    }

    #[test]
    fn letters_in_order_and_file_type() {
        let items = [item("Visual Studio Code", "lnk"), item("report", "pdf"), item("notes", "txt")];
        assert_eq!(rank(&items, "vsc", 10)[0].name, "Visual Studio Code");
        assert_eq!(rank(&items, "pdf", 10)[0].name, "report");
        assert!(rank(&items, "", 10).is_empty());
        assert!(rank(&items, "zzz", 10).is_empty());
    }

    #[test]
    fn initials_and_several_words() {
        let items = [item("Visual Studio Code", "lnk"), item("Vast Sky Clouds", "lnk"), item("Viscosity", "lnk")];
        // "vsc": both initials matches first (by name), then the loose match.
        let names: Vec<&str> = rank(&items, "vsc", 10).iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Vast Sky Clouds", "Visual Studio Code", "Viscosity"]);
        let names: Vec<&str> = rank(&items, "studio code", 10).iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Visual Studio Code"]);
        // Initials beat loose letters-in-order.
        let items = [item("Sound Tester", "lnk"), item("Crucial Storage Executive", "lnk")];
        let names: Vec<&str> = rank(&items, "cse", 10).iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Crucial Storage Executive"]);
    }

    #[test]
    fn capitals_and_accents_do_not_matter() {
        assert_eq!(fold("Configuración Straße ÉCOLE"), "configuracion strasse ecole");
        assert_eq!(fold("Cafe\u{301}"), "cafe");
        let items = [item("Música", "lnk"), item("Straßenkarte", "pdf")];
        assert_eq!(rank(&items, "musica", 10)[0].name, "Música");
        assert_eq!(rank(&items, "MÚSICA", 10)[0].name, "Música");
        assert_eq!(rank(&items, "strasse", 10)[0].name, "Straßenkarte");
    }

    #[test]
    fn highlight_falls_on_the_letters_as_written() {
        let hit = |n: &str, q: &str| find_folded(n, q).map(|(a, b)| n[a..b].to_string());
        assert_eq!(hit("La Música", "musi").as_deref(), Some("Músi"));
        assert_eq!(hit("Straße 1", "strasse").as_deref(), Some("Straße"));
        assert_eq!(hit("Straße", "asse").as_deref(), Some("aße"));
        assert_eq!(hit("Cafe\u{301} bar", "bar").as_deref(), Some("bar"));
        assert_eq!(hit("Music", "xyz"), None);
        assert_eq!(hit("Music", "  "), None);
    }

    #[test]
    fn limit_is_respected() {
        let items: Vec<DeskItem> = (0..30).map(|i| item(&format!("file {i}"), "txt")).collect();
        assert_eq!(rank(&items, "file", 12).len(), 12);
    }
}
