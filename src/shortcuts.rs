//! The rules of the global shortcuts a person presses themselves (Settings): which key
//! combinations are accepted, and how they are written. Pure functions, no Windows calls.

/// Modifier bits, as `RegisterHotKey` takes them.
pub const ALT: u32 = 0x0001;
pub const CTRL: u32 = 0x0002;
pub const SHIFT: u32 = 0x0004;
pub const WIN: u32 = 0x0008;

/// What a key press means while the program waits for a new shortcut.
#[derive(Debug, PartialEq, Eq)]
pub enum Pressed {
    /// Only a modifier so far (or not a real key): keep waiting.
    Wait,
    /// Esc: leave the shortcut as it was.
    Cancel,
    /// Backspace or Delete: switch the shortcut off.
    Off,
    Keys(u32, u32),
}

pub fn read_press(mods: u32, vk: u32) -> Pressed {
    match vk {
        // Shift, Ctrl, Alt, Caps Lock, the Windows keys, Num / Scroll Lock, the left and right
        // modifier codes, and what an input method sends instead of a key.
        0 | 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5 | 0xE5 | 0xE7 | 0xFF => Pressed::Wait,
        0x1B if mods == 0 => Pressed::Cancel,
        0x08 | 0x2E if mods == 0 => Pressed::Off,
        _ => Pressed::Keys(mods, vk),
    }
}

/// Why a combination is not accepted.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A key on its own (a global shortcut would take it from every program).
    NeedsModifier,
    /// Shift with a key that types or moves in text.
    ShiftOnly,
    /// Ctrl+Alt+digit is AltGr+digit on many keyboards, which types @, # and |.
    AltGr,
    /// DesktopShepherd (or closing windows) already uses it.
    Taken,
}

/// Combinations that already do something: the page shortcuts, draw a box, the box shortcuts,
/// the keys used on the desktop itself, and Alt+F4.
fn is_reserved(mods: u32, vk: u32) -> bool {
    const CA: u32 = CTRL | ALT;
    const CS: u32 = CTRL | SHIFT;
    match mods {
        CA => matches!(vk, 0x21 | 0x22 | 0x42 | 0x71..=0x79),
        CTRL => matches!(vk, 0x41 | 0x43 | 0x56 | 0x58 | 0x5A | 0x09),
        CS => matches!(vk, 0x4E | 0x09),
        ALT => matches!(vk, 0x0D | 0x73),
        SHIFT => vk == 0x79,
        _ => false,
    }
}

/// Whether `mods` + `vk` may be a global shortcut. `others`: the combinations of the program's
/// other shortcuts (0, 0 = switched off).
pub fn check(mods: u32, vk: u32, others: &[(u32, u32)]) -> Result<(), Refusal> {
    if mods == 0 || vk == 0 {
        return Err(Refusal::NeedsModifier);
    }
    // Space, paging and arrows, Insert / Delete, digits, letters, number pad, punctuation.
    let types = matches!(vk, 0x08 | 0x09 | 0x0D | 0x20..=0x28 | 0x2D | 0x2E | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2);
    if mods == SHIFT && types {
        return Err(Refusal::ShiftOnly);
    }
    if mods & (CTRL | ALT) == (CTRL | ALT) && mods & WIN == 0 && matches!(vk, 0x30..=0x39) {
        return Err(Refusal::AltGr);
    }
    if is_reserved(mods, vk) || others.contains(&(mods, vk)) {
        return Err(Refusal::Taken);
    }
    Ok(())
}

/// The keys in force: the person's own combination if there is an acceptable one, else entry
/// `index` of the ready-made `table` (0 = off, giving (0, 0)).
pub fn effective(index: usize, own: Option<(u32, u32)>, table: &[(&str, u32, u32)]) -> (u32, u32) {
    if let Some((mods, vk)) = own {
        if check(mods, vk, &[]).is_ok() {
            return (mods, vk);
        }
    }
    table.get(index).filter(|_| index > 0).map(|&(_, mods, vk)| (mods, vk)).unwrap_or((0, 0))
}

/// The names of keys that don't stand for a character (None: ask Windows, for this keyboard).
pub fn fixed_key_name(vk: u32) -> Option<String> {
    let name = match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2D => "Insert",
        0x2E => "Delete",
        0x60..=0x69 => return Some(format!("Num {}", vk - 0x60)),
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0x70..=0x87 => return Some(format!("F{}", vk - 0x6F)),
        _ => return None,
    };
    Some(name.to_string())
}

/// "Ctrl+Alt+D": the modifiers in the order the ready-made list writes them, then the key.
pub fn label(mods: u32, key: &str) -> String {
    let mut out = String::new();
    for (bit, name) in [(WIN, "Win+"), (CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
        if mods & bit != 0 {
            out.push_str(name);
        }
    }
    out.push_str(key);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_is_read() {
        assert_eq!(read_press(CTRL, 0x11), Pressed::Wait);
        assert_eq!(read_press(0, 0x1B), Pressed::Cancel);
        assert_eq!(read_press(0, 0x08), Pressed::Off);
        assert_eq!(read_press(0, 0x2E), Pressed::Off);
        assert_eq!(read_press(CTRL, 0x2E), Pressed::Keys(CTRL, 0x2E));
    }

    #[test]
    fn which_combinations_are_accepted() {
        assert_eq!(check(CTRL | ALT, 0x44, &[]), Ok(()));
        assert_eq!(check(WIN | SHIFT, 0x20, &[]), Ok(()));
        assert_eq!(check(SHIFT, 0x74, &[]), Ok(())); // Shift+F5
        assert_eq!(check(0, 0x74, &[]), Err(Refusal::NeedsModifier));
        assert_eq!(check(0, 0x41, &[]), Err(Refusal::NeedsModifier));
        assert_eq!(check(SHIFT, 0x41, &[]), Err(Refusal::ShiftOnly));
        assert_eq!(check(CTRL | ALT, 0x32, &[]), Err(Refusal::AltGr));
        assert_eq!(check(CTRL | ALT | SHIFT, 0x32, &[]), Err(Refusal::AltGr));
        assert_eq!(check(CTRL, 0x32, &[]), Ok(()));
        for vk in [0x21, 0x22, 0x42, 0x71, 0x79] {
            assert_eq!(check(CTRL | ALT, vk, &[]), Err(Refusal::Taken));
        }
        assert_eq!(check(CTRL, 0x43, &[]), Err(Refusal::Taken));
        assert_eq!(check(CTRL | ALT, 0x44, &[(CTRL | ALT, 0x44)]), Err(Refusal::Taken));
    }

    #[test]
    fn own_keys_win_over_the_list() {
        let table: &[(&str, u32, u32)] = &[("Off", 0, 0), ("Ctrl+Alt+D", CTRL | ALT, 0x44)];
        assert_eq!(effective(1, None, table), (CTRL | ALT, 0x44));
        assert_eq!(effective(1, Some((CTRL | SHIFT, 0x4B)), table), (CTRL | SHIFT, 0x4B));
        // A bare key from a damaged or hand-edited file is never registered.
        assert_eq!(effective(1, Some((0, 0x41)), table), (CTRL | ALT, 0x44));
        assert_eq!(effective(0, None, table), (0, 0));
        assert_eq!(effective(9, None, table), (0, 0));
    }

    #[test]
    fn written_like_the_ready_made_list() {
        assert_eq!(label(SHIFT | WIN, "Space"), "Win+Shift+Space");
        assert_eq!(label(ALT | CTRL, "D"), "Ctrl+Alt+D");
        assert_eq!(fixed_key_name(0x87).as_deref(), Some("F24"));
        assert_eq!(fixed_key_name(0x41), None);
    }
}
