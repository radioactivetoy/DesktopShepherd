//! Windows' regional settings as the widgets follow them: 12 or 24 hours, the first day of the
//! week and the units (°C or °F). Read once, and again only when Windows says they changed
//! (WM_SETTINGCHANGE "intl", see runloop.rs); drawing only looks at the kept copy.

use chrono::{Datelike, NaiveDate, Timelike};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Regional {
    pub h24: bool,
    /// 0 = Monday … 6 = Sunday.
    pub first_day: u32,
    pub fahrenheit: bool,
}

/// What the app always did, used when Windows can't be asked.
const FALLBACK: Regional = Regional { h24: true, first_day: 0, fahrenheit: false };

static KEPT: Mutex<Option<Regional>> = Mutex::new(None);
static CHANGED: AtomicBool = AtomicBool::new(false);

pub fn get() -> Regional {
    // (Tests must not depend on the settings of the PC that runs them.)
    if cfg!(test) {
        return FALLBACK;
    }
    let Ok(mut g) = KEPT.lock() else { return FALLBACK };
    *g.get_or_insert_with(read)
}

/// Windows' settings changed: read them again.
pub fn reload() {
    let new = read();
    if let Ok(mut g) = KEPT.lock() {
        if g.is_some_and(|old| old != new) {
            CHANGED.store(true, Ordering::SeqCst);
        }
        *g = Some(new);
    }
}

static ANIMATIONS: Mutex<Option<bool>> = Mutex::new(None);

/// Windows' "Animation effects" switch (on when it can't be asked). Kept like the settings above.
pub fn animations() -> bool {
    let Ok(mut g) = ANIMATIONS.lock() else { return true };
    *g.get_or_insert_with(read_animations)
}

/// Windows' settings changed: the switch is read again when next needed.
pub fn forget_animations() {
    if let Ok(mut g) = ANIMATIONS.lock() {
        *g = None;
    }
}

#[cfg(windows)]
fn read_animations() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut on = windows::Win32::Foundation::BOOL(1);
    let asked = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    asked.is_err() || on.as_bool()
}

#[cfg(not(windows))]
fn read_animations() -> bool {
    true
}

/// The screen is being watched over Remote Desktop.
pub fn remote_session() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};
        GetSystemMetrics(SM_REMOTESESSION) != 0
    }
    #[cfg(not(windows))]
    false
}

/// True once after `reload` found something different (the boxes must be drawn again).
pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::SeqCst)
}

#[cfg(windows)]
fn read() -> Regional {
    use windows::core::PCWSTR;
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_IMEASURE, LOCALE_SSHORTTIME};
    let ask = |what: u32| -> Option<String> {
        let mut buf = [0u16; 80];
        // (A null name = the person's own settings, with their changes.)
        let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), what, Some(&mut buf)) };
        (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
    };
    Regional {
        h24: ask(LOCALE_SSHORTTIME).and_then(|s| format_is_24h(&s)).unwrap_or(FALLBACK.h24),
        first_day: ask(LOCALE_IFIRSTDAYOFWEEK).and_then(|s| s.trim().parse().ok()).filter(|d| *d < 7).unwrap_or(FALLBACK.first_day),
        // "1" = US units.
        fahrenheit: ask(LOCALE_IMEASURE).map(|s| s.trim() == "1").unwrap_or(FALLBACK.fahrenheit),
    }
}

#[cfg(not(windows))]
fn read() -> Regional {
    FALLBACK
}

/// Whether a Windows time pattern ("HH:mm", "h:mm tt") counts 24 hours; text in quotes (the "h"
/// of "HH 'h' mm") doesn't count.
pub fn format_is_24h(pattern: &str) -> Option<bool> {
    let mut quoted = false;
    for c in pattern.chars() {
        match c {
            '\'' => quoted = !quoted,
            'H' if !quoted => return Some(true),
            'h' if !quoted => return Some(false),
            _ => {}
        }
    }
    None
}

/// "15:05", or "3:05 PM".
pub fn time_of_day(hour: u32, minute: u32, h24: bool) -> String {
    if h24 {
        format!("{hour:02}:{minute:02}")
    } else {
        format!("{}:{minute:02} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
    }
}

/// For very narrow places: "15:05", or "3:05p".
pub fn narrow_time(hour: u32, minute: u32, h24: bool) -> String {
    if h24 {
        time_of_day(hour, minute, true)
    } else {
        format!("{}:{minute:02}{}", (hour + 11) % 12 + 1, if hour < 12 { "a" } else { "p" })
    }
}

/// A time of day written the way Windows is set.
pub fn time(t: &impl Timelike) -> String {
    time_of_day(t.hour(), t.minute(), get().h24)
}

/// A clock time, with the date in front when it isn't today: "14:05", "22 Nov 14:05".
pub fn stamp(at: chrono::NaiveDateTime, now: chrono::NaiveDateTime) -> String {
    if at.date() == now.date() {
        time(&at)
    } else {
        format!("{} {}", crate::i18n::short_date(at.date()), time(&at))
    }
}

/// The column (0..7) of `date` in a week that starts on `first_day` (0 = Monday).
pub fn week_column(date: NaiveDate, first_day: u32) -> u32 {
    (date.weekday().num_days_from_monday() + 7 - first_day % 7) % 7
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_patterns() {
        assert_eq!(format_is_24h("HH:mm"), Some(true));
        assert_eq!(format_is_24h("H:mm"), Some(true));
        assert_eq!(format_is_24h("h:mm tt"), Some(false));
        assert_eq!(format_is_24h("tt hh:mm"), Some(false));
        assert_eq!(format_is_24h("HH 'h' mm"), Some(true));
        assert_eq!(format_is_24h("mm"), None);
    }

    #[test]
    fn times_of_day() {
        assert_eq!(time_of_day(15, 5, true), "15:05");
        assert_eq!(time_of_day(15, 5, false), "3:05 PM");
        assert_eq!(time_of_day(0, 0, false), "12:00 AM");
        assert_eq!(time_of_day(12, 30, false), "12:30 PM");
        assert_eq!(narrow_time(9, 7, false), "9:07a");
        assert_eq!(narrow_time(9, 7, true), "09:07");
    }

    #[test]
    fn week_columns() {
        let sunday = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        assert_eq!(week_column(sunday, 0), 6);
        assert_eq!(week_column(sunday, 6), 0);
        assert_eq!(week_column(sunday, 5), 1);
    }
}
