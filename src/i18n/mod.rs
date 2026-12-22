//! Translations: English (the text in the code), Spanish, Catalan, French, German, Italian and
//! Portuguese.
//!
//! Every text the person sees goes through `t("English text")`, which returns the text in the
//! chosen language (Settings > Language; "Automatic" follows Windows' display language). Texts
//! with values use `{}` placeholders filled in order by `tf`. A text missing from a table simply
//! shows in English. Month and day names come from `month_name` / `weekday_name`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Es,
    Ca,
    Fr,
    De,
    It,
    Pt,
}

/// 0 = English, 1 = Spanish, 2 = Catalan, 3 = French, 4 = German, 5 = Italian, 6 = Portuguese
/// (the language in use now).
static LANG: AtomicU8 = AtomicU8::new(0);

/// The choices in Settings, in order: (setting value, name shown in its own language).
/// Saved values never change meaning: new languages are only ever added at the end.
pub const CHOICES: &[(u8, &str)] = &[
    (0, "Automatic (Windows)"),
    (1, "English"),
    (2, "Español"),
    (3, "Català"),
    (4, "Français"),
    (5, "Deutsch"),
    (6, "Italiano"),
    (7, "Português"),
];

/// Windows' display language for this user, as one of ours (English if none).
pub fn windows_lang() -> Lang {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Globalization::GetUserDefaultUILanguage;
        // The low 10 bits are the primary language: 0x0A Spanish, 0x03 Catalan, 0x0C French,
        // 0x07 German, 0x10 Italian, 0x16 Portuguese.
        match GetUserDefaultUILanguage() & 0x3FF {
            0x0A => return Lang::Es,
            0x03 => return Lang::Ca,
            0x0C => return Lang::Fr,
            0x07 => return Lang::De,
            0x10 => return Lang::It,
            0x16 => return Lang::Pt,
            _ => {}
        }
    }
    Lang::En
}

/// Applies the setting (0 = automatic, 1 = English, 2 = Spanish, 3 = Catalan, 4 = French,
/// 5 = German, 6 = Italian, 7 = Portuguese).
pub fn set_lang(setting: u8) {
    let l = match setting {
        1 => Lang::En,
        2 => Lang::Es,
        3 => Lang::Ca,
        4 => Lang::Fr,
        5 => Lang::De,
        6 => Lang::It,
        7 => Lang::Pt,
        _ => windows_lang(),
    };
    LANG.store(
        match l {
            Lang::En => 0,
            Lang::Es => 1,
            Lang::Ca => 2,
            Lang::Fr => 3,
            Lang::De => 4,
            Lang::It => 5,
            Lang::Pt => 6,
        },
        Ordering::Relaxed,
    );
}

pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::Es,
        2 => Lang::Ca,
        3 => Lang::Fr,
        4 => Lang::De,
        5 => Lang::It,
        6 => Lang::Pt,
        _ => Lang::En,
    }
}

type Map = HashMap<&'static str, &'static str>;

fn table(l: Lang) -> &'static Map {
    static ES_MAP: OnceLock<Map> = OnceLock::new();
    static CA_MAP: OnceLock<Map> = OnceLock::new();
    static FR_MAP: OnceLock<Map> = OnceLock::new();
    static DE_MAP: OnceLock<Map> = OnceLock::new();
    static IT_MAP: OnceLock<Map> = OnceLock::new();
    static PT_MAP: OnceLock<Map> = OnceLock::new();
    static EMPTY: OnceLock<Map> = OnceLock::new();
    match l {
        Lang::Es => ES_MAP.get_or_init(|| ES.iter().copied().collect()),
        Lang::Ca => CA_MAP.get_or_init(|| CA.iter().copied().collect()),
        Lang::Fr => FR_MAP.get_or_init(|| FR.iter().copied().collect()),
        Lang::De => DE_MAP.get_or_init(|| DE.iter().copied().collect()),
        Lang::It => IT_MAP.get_or_init(|| IT.iter().copied().collect()),
        Lang::Pt => PT_MAP.get_or_init(|| PT.iter().copied().collect()),
        Lang::En => EMPTY.get_or_init(HashMap::new),
    }
}

/// The text in the language in use (the English text if it has no translation).
pub fn t(s: &'static str) -> &'static str {
    match lang() {
        Lang::En => s,
        l => table(l).get(s).copied().unwrap_or(s),
    }
}

/// A tab name as shown: the program's own tab names (the default rules, "Folders", "Other",
/// "Desktop") in the chosen language; names the person typed stay as they are. Only for drawing:
/// rules and tabs keep their saved names.
pub fn tab_name(name: &str) -> String {
    const BUILTIN: [&str; 7] = ["Apps", "Files", "Archives", "Pictures", "Folders", "Other", "Desktop"];
    match BUILTIN.iter().find(|b| **b == name) {
        Some(b) => t(b).to_string(),
        None => name.to_string(),
    }
}

/// A box's tab as shown. Tabs made from rules use `tab_name`; of the tabs a person can rename only
/// "Main", the first tab the program makes itself, is translated.
pub fn box_tab_name(name: &str, by_rules: bool) -> String {
    if by_rules {
        tab_name(name)
    } else if name == "Main" {
        t("Main").to_string()
    } else {
        name.to_string()
    }
}

/// What to save after renaming a tab saved as `saved`, shown as `shown`, with `typed`: left as it
/// was shown, the saved name stays (so it still follows the language).
pub fn renamed_tab(saved: &str, shown: &str, typed: String) -> String {
    if typed == shown {
        saved.to_string()
    } else {
        typed
    }
}

/// `t` with `{}` placeholders filled in order: tf("{} items", &[&n]).
pub fn tf(s: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::new();
    let mut rest = t(s);
    for a in args {
        match rest.find("{}") {
            Some(i) => {
                out.push_str(&rest[..i]);
                out.push_str(&a.to_string());
                rest = &rest[i + 2..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// Full month name (1 = January).
pub fn month_name(m: u32) -> &'static str {
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const ES_M: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    const CA_M: [&str; 12] = ["gener", "febrer", "març", "abril", "maig", "juny", "juliol", "agost", "setembre", "octubre", "novembre", "desembre"];
    const FR_M: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    const DE_M: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    const IT_M: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
    const PT_M: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
    let i = (m.clamp(1, 12) - 1) as usize;
    match lang() {
        Lang::En => EN[i],
        Lang::Es => ES_M[i],
        Lang::Ca => CA_M[i],
        Lang::Fr => FR_M[i],
        Lang::De => DE_M[i],
        Lang::It => IT_M[i],
        Lang::Pt => PT_M[i],
    }
}

/// Short month name (1 = Jan).
pub fn month_short(m: u32) -> &'static str {
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const ES_M: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];
    const CA_M: [&str; 12] = ["gen", "febr", "març", "abr", "maig", "juny", "jul", "ag", "set", "oct", "nov", "des"];
    const FR_M: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
    const DE_M: [&str; 12] = ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"];
    const IT_M: [&str; 12] = ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"];
    const PT_M: [&str; 12] = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
    let i = (m.clamp(1, 12) - 1) as usize;
    match lang() {
        Lang::En => EN[i],
        Lang::Es => ES_M[i],
        Lang::Ca => CA_M[i],
        Lang::Fr => FR_M[i],
        Lang::De => DE_M[i],
        Lang::It => IT_M[i],
        Lang::Pt => PT_M[i],
    }
}

/// Full day name (0 = Monday).
pub fn weekday_name(d: u32) -> &'static str {
    const EN: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    const ES_D: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
    const CA_D: [&str; 7] = ["dilluns", "dimarts", "dimecres", "dijous", "divendres", "dissabte", "diumenge"];
    const FR_D: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    const DE_D: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];
    const IT_D: [&str; 7] = ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"];
    const PT_D: [&str; 7] = ["segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado", "domingo"];
    let i = (d % 7) as usize;
    match lang() {
        Lang::En => EN[i],
        Lang::Es => ES_D[i],
        Lang::Ca => CA_D[i],
        Lang::Fr => FR_D[i],
        Lang::De => DE_D[i],
        Lang::It => IT_D[i],
        Lang::Pt => PT_D[i],
    }
}

/// Two-letter day name (0 = Monday): Mo / Lu / Dl.
pub fn weekday_short(d: u32) -> &'static str {
    const EN: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
    const ES_D: [&str; 7] = ["Lu", "Ma", "Mi", "Ju", "Vi", "Sá", "Do"];
    const CA_D: [&str; 7] = ["Dl", "Dt", "Dc", "Dj", "Dv", "Ds", "Dg"];
    const FR_D: [&str; 7] = ["Lu", "Ma", "Me", "Je", "Ve", "Sa", "Di"];
    const DE_D: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
    const IT_D: [&str; 7] = ["Lu", "Ma", "Me", "Gi", "Ve", "Sa", "Do"];
    const PT_D: [&str; 7] = ["Se", "Te", "Qa", "Qi", "Sx", "Sá", "Do"];
    let i = (d % 7) as usize;
    match lang() {
        Lang::En => EN[i],
        Lang::Es => ES_D[i],
        Lang::Ca => CA_D[i],
        Lang::Fr => FR_D[i],
        Lang::De => DE_D[i],
        Lang::It => IT_D[i],
        Lang::Pt => PT_D[i],
    }
}

/// "Sunday, 22 November" / "domingo, 22 de noviembre" / "diumenge, 22 de novembre" /
/// "dimanche 22 novembre" / "Sonntag, 22. November" / "domenica 22 novembre".
pub fn long_date(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    let wd = weekday_name(d.weekday().num_days_from_monday());
    match lang() {
        Lang::Fr | Lang::It => format!("{wd} {}", day_month(d)),
        _ => format!("{wd}, {}", day_month(d)),
    }
}

/// "22 November" / "22 de noviembre" / "22 de novembre" / "22 novembre" / "22. November" (no weekday).
pub fn day_month(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    let m = month_name(d.month());
    match lang() {
        Lang::En | Lang::It => format!("{} {m}", d.day()),
        Lang::Fr => {
            if d.day() == 1 {
                format!("1er {m}")
            } else {
                format!("{} {m}", d.day())
            }
        }
        Lang::De => format!("{}. {m}", d.day()),
        Lang::Es | Lang::Ca | Lang::Pt => {
            let de = if lang() == Lang::Ca && matches!(m.chars().next(), Some('a' | 'o')) { "d'" } else { "de " };
            format!("{} {de}{m}", d.day())
        }
    }
}

/// "November 2026" / "noviembre de 2026" / "novembre de 2026" / "novembre 2026".
pub fn month_year(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    let m = month_name(d.month());
    match lang() {
        Lang::En | Lang::Fr | Lang::De | Lang::It => format!("{m} {}", d.year()),
        Lang::Es | Lang::Ca | Lang::Pt => format!("{m} de {}", d.year()),
    }
}

/// "22 Nov" / "22 nov" / "22. Nov".
pub fn short_date(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    match lang() {
        Lang::De => format!("{}. {}", d.day(), month_short(d.month())),
        _ => format!("{} {}", d.day(), month_short(d.month())),
    }
}

// ---- tables: one file per language (es, ca, fr, de, it, pt), keep them in the same order --

mod ca;
mod de;
mod es;
mod fr;
mod it;
mod pt;

use ca::CA;
use de::DE;
use es::ES;
use fr::FR;
use it::IT;
use pt::PT;

#[cfg(test)]
mod tests {
    #[test]
    fn renaming_a_tab_keeps_the_saved_name_when_left_as_shown() {
        assert_eq!(super::renamed_tab("Main", "Principal", "Principal".into()), "Main");
        assert_eq!(super::renamed_tab("Main", "Principal", "Work".into()), "Work");
        assert_eq!(super::renamed_tab("Work", "Work", "Main".into()), "Main");
    }

    use super::*;

    fn placeholders(s: &str) -> usize {
        s.matches("{}").count()
    }

    #[test]
    fn tables_are_consistent() {
        use std::collections::HashSet;
        let tables: [(&str, &[(&str, &str)]); 6] = [("ES", ES), ("CA", CA), ("FR", FR), ("DE", DE), ("IT", IT), ("PT", PT)];
        // Spanish is the reference: every other table must have exactly its keys.
        let reference: HashSet<&str> = ES.iter().map(|(k, _)| *k).collect();
        for (name, table) in tables {
            let mut seen = HashSet::new();
            for (k, v) in table.iter() {
                assert!(seen.insert(*k), "{name}: duplicate key {k:?}");
                assert_eq!(placeholders(k), placeholders(v), "{name}: {{}} count differs for {k:?}");
                assert_eq!(k.matches('\n').count(), v.matches('\n').count(), "{name}: line breaks differ for {k:?}");
            }
            for k in &reference {
                assert!(seen.contains(k), "missing in {name}: {k:?}");
            }
            for k in &seen {
                assert!(reference.contains(k), "extra in {name}: {k:?}");
            }
        }
    }
    /// Names kept in lists in the code and drawn through `t()`: the tables can't be checked against
    /// the code's `t("…")` calls for these, so every list is checked here.
    #[test]
    fn listed_names_are_translated() {
        let mut names: Vec<&str> = crate::widgets::REGISTRY.iter().map(|k| k.label).collect();
        names.extend(crate::app::colour_names());
        names.extend(crate::app::search_keys());
        names.extend(crate::model::BUILTIN_LOOK_NAMES);
        names.extend(crate::widgets::computer_line_labels());
        names.extend(crate::app::widget_abouts());
        names.extend(crate::settings_links::LINKS.iter().map(|l| l.0));
        // Key combinations are shown as they are.
        names.extend(crate::runloop::SEARCH_HOTKEYS.iter().map(|h| h.0).filter(|n| !n.contains('+')));
        names.extend(["Apps", "Files", "Archives", "Pictures", "Folders", "Other", "Desktop", "Widget"]);
        for (lang, table) in [("ES", ES), ("CA", CA), ("FR", FR), ("DE", DE), ("IT", IT), ("PT", PT)] {
            for n in &names {
                assert!(table.iter().any(|(k, _)| k == n), "missing in {lang}: {n:?}");
            }
        }
    }

    #[test]
    fn placeholders_and_dates() {
        LANG.store(1, Ordering::Relaxed);
        assert_eq!(t("Language"), "Idioma");
        assert_eq!(t("not translated"), "not translated");
        let d = chrono::NaiveDate::from_ymd_opt(2026, 11, 22).unwrap();
        assert_eq!(long_date(d), "domingo, 22 de noviembre");
        LANG.store(2, Ordering::Relaxed);
        assert_eq!(month_year(d), "novembre de 2026");
        let d8 = chrono::NaiveDate::from_ymd_opt(2026, 8, 3).unwrap();
        assert_eq!(long_date(d8), "dilluns, 3 d'agost");
        set_lang(4);
        assert_eq!(lang(), Lang::Fr);
        assert_eq!(long_date(d), "dimanche 22 novembre");
        assert_eq!(month_year(d), "novembre 2026");
        set_lang(5);
        assert_eq!(long_date(d), "Sonntag, 22. November");
        assert_eq!(short_date(d), "22. Nov");
        set_lang(6);
        assert_eq!(long_date(d), "domenica 22 novembre");
        set_lang(7);
        assert_eq!(long_date(d), "domingo, 22 de novembro");
        assert_eq!(month_year(d), "novembro de 2026");
        assert_eq!(t("Language"), "Idioma");
        LANG.store(0, Ordering::Relaxed);
        assert_eq!(tf("{} of {}", &[&1, &2]), "1 of 2");
    }
}
