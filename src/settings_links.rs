//! Windows settings pages for quick search ("Quick search also finds Windows settings").
//!
//! A fixed list of `ms-settings:` addresses, opened by Windows' own shell like any link. Nothing
//! is read from the system, so it costs a few kilobytes and no thread. The names go through
//! `i18n::t` when the list is built for a search, so they follow the chosen language.

use crate::i18n::t;
use crate::model::{Category, DeskItem};

/// (English name, `ms-settings:` address).
pub static LINKS: &[(&str, &str)] = &[
    ("Display", "ms-settings:display"),
    ("Night light", "ms-settings:nightlight"),
    ("Sound", "ms-settings:sound"),
    ("Notifications", "ms-settings:notifications"),
    ("Power and battery", "ms-settings:powersleep"),
    ("Storage", "ms-settings:storagesense"),
    ("Multitasking", "ms-settings:multitasking"),
    ("Bluetooth and devices", "ms-settings:bluetooth"),
    ("Printers and scanners", "ms-settings:printers"),
    ("Mouse", "ms-settings:mousetouchpad"),
    ("Touchpad", "ms-settings:devices-touchpad"),
    ("Typing", "ms-settings:typing"),
    ("Network and internet", "ms-settings:network"),
    ("Wi-Fi", "ms-settings:network-wifi"),
    ("Ethernet", "ms-settings:network-ethernet"),
    ("VPN", "ms-settings:network-vpn"),
    ("Airplane mode", "ms-settings:network-airplanemode"),
    ("Proxy", "ms-settings:network-proxy"),
    ("Personalization", "ms-settings:personalization"),
    ("Background", "ms-settings:personalization-background"),
    ("Colors", "ms-settings:colors"),
    ("Themes", "ms-settings:themes"),
    ("Lock screen", "ms-settings:lockscreen"),
    ("Taskbar", "ms-settings:taskbar"),
    ("Start menu", "ms-settings:personalization-start"),
    ("Installed apps", "ms-settings:appsfeatures"),
    ("Default apps", "ms-settings:defaultapps"),
    ("Startup apps", "ms-settings:startupapps"),
    ("Your account", "ms-settings:yourinfo"),
    ("Sign-in options", "ms-settings:signinoptions"),
    ("Date and time", "ms-settings:dateandtime"),
    ("Language and region", "ms-settings:regionlanguage"),
    ("Accessibility", "ms-settings:easeofaccess"),
    ("Privacy and security", "ms-settings:privacy"),
    ("Windows Update", "ms-settings:windowsupdate"),
    ("About this PC", "ms-settings:about"),
    ("Clipboard", "ms-settings:clipboard"),
    ("Game Mode", "ms-settings:gaming-gamemode"),
];

/// The setting "Quick search also finds Windows settings", for the Search box widget (the app
/// keeps it up to date each pass).
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

/// True for an address of a settings page (what the search result's path holds).
pub fn is_setting(path: &str) -> bool {
    path.starts_with("ms-settings:")
}

/// The settings pages as search items, named in the chosen language. The `ext` stays empty so
/// "pdf"-style type searches never match them.
pub fn items() -> Vec<DeskItem> {
    LINKS
        .iter()
        .map(|(english, uri)| DeskItem {
            path: (*uri).to_string(),
            name: t(english).to_string(),
            ext: String::new(),
            is_dir: false,
            category: Category::Other,
            on_desktop: false,
            size: 0,
            modified: 0,
            hidden: false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_has_a_name_and_a_settings_address() {
        for (name, uri) in LINKS {
            assert!(!name.trim().is_empty());
            assert!(is_setting(uri) && uri.len() > "ms-settings:".len(), "{uri}");
        }
    }

    #[test]
    fn no_address_is_listed_twice() {
        let mut seen = std::collections::HashSet::new();
        for (_, uri) in LINKS {
            assert!(seen.insert(*uri), "{uri} twice");
        }
    }

    #[test]
    fn searching_blue_finds_bluetooth_first() {
        let it = items();
        let r = crate::search::rank(it.iter(), "blue", 5);
        assert_eq!(r.first().map(|i| i.path.as_str()), Some("ms-settings:bluetooth"));
    }

    #[test]
    fn a_type_search_does_not_match_settings() {
        let it = items();
        assert!(crate::search::rank(it.iter(), "pdf", 5).is_empty());
    }
}
