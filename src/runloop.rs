//! The program's own main loop (replaces eframe and its invisible GL window).
//!
//! * One hidden window (never shown) receives wake-ups from other threads and Windows'
//!   shutdown notice.
//! * The loop sleeps in `MsgWaitForMultipleObjectsEx` until a message arrives or the next
//!   pass is due: idle = 0 % CPU. Box, menu and settings windows get their messages here too.
//! * A "root" egui context is kept only for scheduling: everything that used to call
//!   `ctx.request_repaint()` on eframe's context still does, and its repaint callback sets
//!   when the next pass runs. The root context draws nothing (except in `--screenshot`).

#![cfg(windows)]

use crate::app::DeskApp;
use crate::model::KeyCombo;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The hidden window that receives wake-ups (0 until it exists).
static WAKE_HWND: AtomicIsize = AtomicIsize::new(0);
/// When the next pass is due, if anyone asked.
static DEADLINE: Mutex<Option<Instant>> = Mutex::new(None);
/// Quit was chosen (tray, settings, menu).
static QUIT: AtomicBool = AtomicBool::new(false);
/// Windows reported a display change (monitor added, removed, switched off, resolution).
static DISPLAY_CHANGED: AtomicBool = AtomicBool::new(false);
/// Explorer (re)started: Windows broadcasts "TaskbarCreated" (its message number is kept here).
static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static EXPLORER_RESTARTED: AtomicBool = AtomicBool::new(false);

/// True once after Explorer restarted (a new desktop and taskbar).
pub fn take_explorer_restarted() -> bool {
    EXPLORER_RESTARTED.swap(false, Ordering::SeqCst)
}

/// The quick-search shortcut was pressed.
static SEARCH_REQUESTED: AtomicBool = AtomicBool::new(false);

/// True once after each press of the quick-search shortcut.
pub fn take_search_request() -> bool {
    SEARCH_REQUESTED.swap(false, Ordering::SeqCst)
}

/// Shortcuts offered for quick search: label, modifier keys, key. Index 0 = off.
pub const SEARCH_HOTKEYS: &[(&str, u32, u32)] = &[
    ("Off", 0, 0),
    ("Ctrl+Shift+Space", 0x0002 | 0x0004, 0x20),
    ("Ctrl+Alt+Space", 0x0002 | 0x0001, 0x20),
    ("Win+Shift+Space", 0x0008 | 0x0004, 0x20),
    ("Ctrl+Alt+F", 0x0002 | 0x0001, 0x46),
    ("Ctrl+Alt+D", 0x0002 | 0x0001, 0x44),
    ("Ctrl+Shift+H", 0x0002 | 0x0004, 0x48),
];

/// The Quick Reveal shortcut was pressed.
static REVEAL_REQUESTED: AtomicBool = AtomicBool::new(false);

/// True once after each press of the Quick Reveal shortcut.
pub fn take_reveal_request() -> bool {
    REVEAL_REQUESTED.swap(false, Ordering::SeqCst)
}

/// The hide/show-all-boxes shortcut was pressed.
static HIDE_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Requests from the desktop's right-click menu (another copy of the program sent them): text
/// like "box 812 455" (what, cursor x, y in pixels).
static NEW_REQUESTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Windows' colours changed (accent colour, light/dark).
static COLORS_CHANGED: AtomicBool = AtomicBool::new(false);

pub fn take_colors_changed() -> bool {
    COLORS_CHANGED.swap(false, Ordering::SeqCst)
}

/// Ctrl+Alt+B was pressed: draw a new box.
static DRAW_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn take_new_requests() -> Vec<String> {
    NEW_REQUESTS.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
}

pub fn take_draw_request() -> bool {
    DRAW_REQUESTED.swap(false, Ordering::SeqCst)
}

/// A request from another copy of the program (see `take_new_requests`).
pub fn push_new_request(s: String) {
    if let Ok(mut v) = NEW_REQUESTS.lock() {
        // Never let the queue grow without limit.
        if v.len() < 50 {
            v.push(s);
        }
    }
    wake_after(Duration::ZERO);
}

/// Whether the window `wparam` (the sender of a WM_COPYDATA) belongs to a program running our own
/// exe file. Other programs' messages are ignored.
pub fn sender_is_us(wparam: WPARAM) -> bool {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if wparam.0 == 0 {
        return false;
    }
    unsafe {
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(HWND(wparam.0 as *mut _), Some(&mut pid));
        if tid == 0 || pid == 0 {
            return false;
        }
        if pid == GetCurrentProcessId() {
            return true;
        }
        let Ok(me) = std::env::current_exe() else { return false };
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return false;
        }
        let theirs = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
        let mine = me.to_string_lossy();
        let norm = |s: &str| s.trim_start_matches("\\\\?\\").replace('/', "\\").to_lowercase();
        norm(&theirs) == norm(&mine)
    }
}

/// Box shortcuts pressed (1..9 = Ctrl+Alt+F2..F10; F1 is often taken by other tools) and the ones registered now.
static BOX_KEYS: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static BOX_KEYS_SET: Mutex<Vec<u8>> = Mutex::new(Vec::new());
const BOX_KEY_ID: i32 = 20;

/// Box shortcuts pressed since the last call.
pub fn take_box_keys() -> Vec<u8> {
    BOX_KEYS.lock().map(|mut k| std::mem::take(&mut *k)).unwrap_or_default()
}

/// Registers Ctrl+Alt+F2..F10 for the given numbers (1..9) and gives back the others. (Not
/// Ctrl+Alt+digits: on many keyboards that is AltGr, which types @, # and |.)
pub fn set_box_hotkeys(nums: &[u8]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
    if held_back() {
        return;
    }
    let h = WAKE_HWND.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    let hwnd = HWND(h as *mut _);
    let Ok(mut set) = BOX_KEYS_SET.lock() else { return };
    unsafe {
        for n in set.drain(..) {
            let _ = UnregisterHotKey(hwnd, BOX_KEY_ID + n as i32);
        }
        for &n in nums.iter().filter(|n| (1..=9).contains(*n)) {
            if RegisterHotKey(hwnd, BOX_KEY_ID + n as i32, HOT_KEY_MODIFIERS(0x0002 | 0x0001 | 0x4000), 0x70 + n as u32).is_ok() {
                set.push(n);
            } else {
                crate::storage::log_line(&format!("box shortcut Ctrl+Alt+F{} is already used by another program", n + 1));
            }
        }
    }
}

/// All global shortcuts are given back while a full-screen app or game runs (see `set_hotkeys_paused`).
static HOTKEYS_PAUSED: AtomicBool = AtomicBool::new(false);

/// Gives back every global shortcut (quick search, hide/show, pages, draw a box, box shortcuts,
/// typing keys) while `paused`, so a game gets all its keys; while paused the register functions
/// do nothing. On resume (`false`) the caller registers them again as configured. App thread only.
pub fn set_hotkeys_paused(paused: bool) {
    if HOTKEYS_PAUSED.swap(paused, Ordering::SeqCst) == paused {
        return;
    }
    if paused {
        release_hotkeys();
    }
}

/// Gives back every global shortcut the program holds. App thread only.
fn release_hotkeys() {
    use windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
    let h = WAKE_HWND.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    let hwnd = HWND(h as *mut _);
    unsafe {
        for id in 1..=6 {
            let _ = UnregisterHotKey(hwnd, id);
        }
        if let Ok(mut set) = BOX_KEYS_SET.lock() {
            for n in set.drain(..) {
                let _ = UnregisterHotKey(hwnd, BOX_KEY_ID + n as i32);
            }
        }
        if TYPING_STATE.swap(0, Ordering::SeqCst) != 0 {
            for (i, _) in typing_keys().enumerate() {
                let _ = UnregisterHotKey(hwnd, TYPING_ID + i as i32);
            }
        }
    }
}

/// Settings is waiting for a new shortcut to be pressed: which one (1 quick search, 2 hide
/// boxes, 3 quick reveal; 0 = not waiting), the key that arrived, whether the settings window
/// still shows the question, and "register everything again" once the wait is over.
static CAPTURING: AtomicU8 = AtomicU8::new(0);
static CAPTURED: Mutex<Option<(u32, u32)>> = Mutex::new(None);
static CAPTURE_SHOWN: AtomicBool = AtomicBool::new(false);
static REGISTER_AGAIN: AtomicBool = AtomicBool::new(false);

/// No global shortcut may be registered now (full-screen app, or waiting for a new one).
fn held_back() -> bool {
    HOTKEYS_PAUSED.load(Ordering::SeqCst) || CAPTURING.load(Ordering::SeqCst) != 0
}

/// The shortcut being waited for (0 = none).
pub fn capturing() -> u8 {
    CAPTURING.load(Ordering::SeqCst)
}

/// Waits for the keys of shortcut `slot`. The program's own shortcuts are given back meanwhile,
/// or pressing one would run it instead of reaching the window. App thread only.
pub fn start_capture(slot: u8) {
    if let Ok(mut c) = CAPTURED.lock() {
        *c = None;
    }
    CAPTURING.store(slot, Ordering::SeqCst);
    CAPTURE_SHOWN.store(true, Ordering::SeqCst);
    release_hotkeys();
}

/// The wait is over, however it ended: the shortcuts are registered again on the next pass.
pub fn end_capture() {
    if CAPTURING.swap(0, Ordering::SeqCst) != 0 {
        REGISTER_AGAIN.store(true, Ordering::SeqCst);
        wake_after(Duration::ZERO);
    }
}

/// True once after a wait for a new shortcut ended.
pub fn take_register_again() -> bool {
    REGISTER_AGAIN.swap(false, Ordering::SeqCst)
}

/// A key pressed in the settings window while waiting (modifiers alone are not kept).
pub fn captured_key(mods: u32, vk: u32) {
    if crate::shortcuts::read_press(mods, vk) != crate::shortcuts::Pressed::Wait {
        if let Ok(mut c) = CAPTURED.lock() {
            *c = Some((mods, vk));
        }
    }
}

pub fn take_captured() -> Option<(u32, u32)> {
    CAPTURED.lock().ok().and_then(|mut c| c.take())
}

/// Around one drawing of the settings window: a wait whose question is no longer on screen
/// (another page, a search) ends. `capture_shown` is called by the question itself.
pub fn capture_frame_begin() {
    CAPTURE_SHOWN.store(false, Ordering::SeqCst);
}

pub fn capture_shown() {
    CAPTURE_SHOWN.store(true, Ordering::SeqCst);
}

pub fn capture_frame_end() {
    if !CAPTURE_SHOWN.load(Ordering::SeqCst) {
        end_capture();
    }
}

/// Page switches asked for with Ctrl+Alt+PageDown (+1) / PageUp (-1) since the last pass.
static PAGE_STEP: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Page switches asked for since the last call (+ next, - previous).
pub fn take_page_step() -> i32 {
    PAGE_STEP.swap(0, Ordering::SeqCst)
}

/// Registers the page shortcuts (Ctrl+Alt+PageDown / PageUp). Call once, from the app's thread.
pub fn set_page_hotkeys() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, HOT_KEY_MODIFIERS};
    if held_back() {
        return;
    }
    let h = WAKE_HWND.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(h as *mut _);
        let _ = RegisterHotKey(hwnd, 3, HOT_KEY_MODIFIERS(0x0002 | 0x0001 | 0x4000), 0x22);
        let _ = RegisterHotKey(hwnd, 4, HOT_KEY_MODIFIERS(0x0002 | 0x0001 | 0x4000), 0x21);
        // Ctrl+Alt+B: draw a new box.
        if RegisterHotKey(hwnd, 5, HOT_KEY_MODIFIERS(0x0002 | 0x0001 | 0x4000), 0x42).is_err() {
            crate::storage::log_line("draw-a-box shortcut Ctrl+Alt+B is already used by another program");
        }
    }
}

/// True once after each press of the hide/show-all-boxes shortcut.
pub fn take_hide_request() -> bool {
    HIDE_REQUESTED.swap(false, Ordering::SeqCst)
}

/// (Re)registers the quick-search shortcut with Windows (an ordinary hotkey, no hook; (0, 0) =
/// off). Returns false if another program already uses it. Call from the app's thread.
pub fn set_search_hotkey(keys: (u32, u32)) -> bool {
    set_hotkey(1, "quick search", keys)
}

/// (Re)registers the hide/show-all-boxes shortcut.
pub fn set_hide_hotkey(keys: (u32, u32)) -> bool {
    set_hotkey(2, "hide boxes", keys)
}

/// (Re)registers the Quick Reveal shortcut.
pub fn set_reveal_hotkey(keys: (u32, u32)) -> bool {
    set_hotkey(6, "quick reveal", keys)
}

/// The keys in force for a shortcut: the person's own, else the entry of `SEARCH_HOTKEYS`.
pub fn keys_of(index: usize, own: Option<KeyCombo>) -> (u32, u32) {
    crate::shortcuts::effective(index, own.map(|k| (k.mods, k.vk)), SEARCH_HOTKEYS)
}

/// A combination as shown ("Ctrl+Alt+D"), with the key named as on this keyboard.
pub fn keys_label(mods: u32, vk: u32) -> String {
    crate::shortcuts::label(mods, &key_name(vk))
}

fn key_name(vk: u32) -> String {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyNameTextW, MapVirtualKeyW, MAPVK_VK_TO_CHAR, MAPVK_VK_TO_VSC};
    if let Some(n) = crate::shortcuts::fixed_key_name(vk) {
        return n;
    }
    unsafe {
        // The character on the key in the current layout (the top bit marks a dead key).
        let c = MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) & 0x7FFF_FFFF;
        if let Some(c) = char::from_u32(c).filter(|c| !c.is_control() && !c.is_whitespace()) {
            return c.to_uppercase().collect();
        }
        let scan = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        let mut buf = [0u16; 64];
        let n = GetKeyNameTextW((scan << 16) as i32, &mut buf);
        if scan != 0 && n > 0 {
            return String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]);
        }
    }
    format!("Key {vk}")
}

/// Whether Windows would give us these keys (no other program holds them): registered and given
/// straight back. Only asked while waiting for a new shortcut, when ours are released.
pub fn hotkey_free(mods: u32, vk: u32) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
    let h = WAKE_HWND.load(Ordering::SeqCst);
    if h == 0 {
        return true;
    }
    let hwnd = HWND(h as *mut _);
    unsafe {
        let ok = RegisterHotKey(hwnd, 10, HOT_KEY_MODIFIERS(mods | 0x4000), vk).is_ok();
        if ok {
            let _ = UnregisterHotKey(hwnd, 10);
        }
        ok
    }
}

fn set_hotkey(id: i32, what: &str, (mods, vk): (u32, u32)) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
    if held_back() {
        return true;
    }
    let h = WAKE_HWND.load(Ordering::SeqCst);
    if h == 0 {
        return false;
    }
    let hwnd = HWND(h as *mut _);
    unsafe {
        let _ = UnregisterHotKey(hwnd, id);
        if vk == 0 {
            return true;
        }
        // 0x4000 = MOD_NOREPEAT: holding the keys doesn't repeat.
        let ok = RegisterHotKey(hwnd, id, HOT_KEY_MODIFIERS(mods | 0x4000), vk).is_ok();
        if !ok {
            crate::storage::log_line(&format!("{what} shortcut {} is already used by another program", keys_label(mods, vk)));
        }
        ok
    }
}

/// Keys borrowed while the desktop has the focus (type to jump, keyboard in boxes): modifier
/// keys and virtual-key code of each press since the last pass.
static TYPED: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
/// The typing keys are currently borrowed.
/// Keys borrowed now: 0 = none, 1 = Enter, Esc, arrows, Delete, F2, Ctrl keys, 3 = also letters and digits.
static TYPING_STATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Hotkey ids of the typing keys start here (1 = quick search).
const TYPING_ID: i32 = 100;

/// The keys borrowed while the desktop has the focus, as (modifiers, key): digits and letters
/// (type to jump), Enter, Esc, arrows, Delete, F2, the menu key, Ctrl+A / C / X / V / Y / Z, and the
/// desktop's other keys: Alt+Enter (Properties), Shift+Delete (delete for good), Shift+F10
/// (right-click menu), Ctrl+Shift+N (new folder) and Ctrl+Tab / Ctrl+Shift+Tab (next / previous tab). Without them those would go to Windows'
/// hidden icon list and act on whatever it had selected.
fn typing_keys() -> impl Iterator<Item = (u32, u32)> {
    (0x30..=0x39u32)
        .chain(0x41..=0x5Au32)
        .chain([0x0D, 0x1B, 0x25, 0x26, 0x27, 0x28, 0x2E, 0x71, 0x5D])
        .map(|vk| (0u32, vk))
        .chain([0x41u32, 0x43, 0x56, 0x58, 0x59, 0x5A].map(|vk| (0x0002u32, vk)))
        .chain([(0x0001u32, 0x0Du32), (0x0004, 0x2E), (0x0004, 0x79), (0x0006, 0x4E), (0x0002, 0x09), (0x0006, 0x09)])
}

/// Borrows (`on`) or gives back the desktop keys; `letters` also borrows letters and digits (type to
/// jump / quick search; left alone when typing on the desktop "does nothing"). Only ever on while
/// the desktop itself has the focus: then those keys would go to Explorer's hidden icon list.
/// Ordinary hotkeys, no hook. Call from the app's thread.
pub fn set_typing_keys(on: bool, letters: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
    if HOTKEYS_PAUSED.load(Ordering::SeqCst) {
        return;
    }
    let h = WAKE_HWND.load(Ordering::SeqCst);
    let want: u8 = if on { 1 | if letters { 2 } else { 0 } } else { 0 };
    if h == 0 {
        return;
    }
    let was = TYPING_STATE.swap(want, Ordering::SeqCst);
    if was == want {
        return;
    }
    let on = want != 0;
    if std::env::var_os("DESKTOPSHEPHERD_DEBUG_KEYS").is_some() {
        crate::storage::log_line(&format!("typing keys {}", if on { "borrowed" } else { "given back" }));
    }
    let hwnd = HWND(h as *mut _);
    unsafe {
        // Start from nothing borrowed, then borrow what is wanted now.
        if was != 0 {
            for (i, _) in typing_keys().enumerate() {
                let _ = UnregisterHotKey(hwnd, TYPING_ID + i as i32);
            }
        }
        for (i, (mods, vk)) in typing_keys().enumerate() {
            let id = TYPING_ID + i as i32;
            let is_letter = mods == 0 && (matches!(vk, 0x30..=0x39) || matches!(vk, 0x41..=0x5A));
            if is_letter && !letters {
                continue;
            }
            if on {
                // 0x4000 = MOD_NOREPEAT. A key another program already uses is simply skipped.
                if RegisterHotKey(hwnd, id, HOT_KEY_MODIFIERS(mods | 0x4000), vk).is_err() {
                    // Logged once per key: another program already uses it.
                    static WARNED: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
                    if let Ok(mut w) = WARNED.lock() {
                        if !w.contains(&(mods, vk)) {
                            w.push((mods, vk));
                            crate::storage::log_line(&format!("desktop key {vk:#x} (modifiers {mods}) is used by another program; DesktopShepherd leaves it alone"));
                        }
                    }
                }
            }
        }
    }
}

/// Keys pressed on the desktop since the last call: (modifiers, virtual-key code).
pub fn take_typed() -> Vec<(u32, u32)> {
    TYPED.lock().map(|mut t| std::mem::take(&mut *t)).unwrap_or_default()
}

/// True once after each display change (see WM_DISPLAYCHANGE below).
pub fn take_display_changed() -> bool {
    DISPLAY_CHANGED.swap(false, Ordering::SeqCst)
}
const WM_APP_WAKE: u32 = WM_APP + 1;
const WM_WTSSESSION_CHANGE_ID: u32 = 0x02B1;
/// GUID_CONSOLE_DISPLAY_STATE.
const DISPLAY_STATE_GUID: windows::core::GUID = windows::core::GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);

/// The screen is off (display state notification) or the session is locked: no box is drawn.
static SCREEN_OFF: AtomicBool = AtomicBool::new(false);
static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);

/// True while the screen is off or the Windows session is locked (nobody can see the boxes).
pub fn display_asleep() -> bool {
    SCREEN_OFF.load(Ordering::SeqCst) || SESSION_LOCKED.load(Ordering::SeqCst)
}

thread_local! {
    /// The app, reachable from the hidden window's procedure for the shutdown save.
    static APP: RefCell<Option<DeskApp>> = const { RefCell::new(None) };
    /// The root (scheduling) context, for `pass_now`.
    static ROOT: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
}

/// Runs one pass right away, from inside a window procedure. Used while the person resizes
/// the settings window: Windows then runs its own message loop and ours is paused, so without
/// this the window would only redraw when the mouse is released. Does nothing if a pass is
/// already running (no re-entry).
pub fn pass_now() {
    let Some(root) = ROOT.with(|r| r.borrow().clone()) else { return };
    APP.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut() {
            if let Some(app) = a.as_mut() {
                let _ = root.run(egui::RawInput::default(), |ctx| app.update(ctx));
            }
        }
    });
}

fn post_wake() {
    let h = WAKE_HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Asks for a pass after `delay` (keeps the earliest request). Safe from any thread.
pub fn wake_after(delay: Duration) {
    let t = Instant::now() + delay.min(Duration::from_secs(86_400));
    if let Ok(mut d) = DEADLINE.lock() {
        if d.map(|old| t < old).unwrap_or(true) {
            *d = Some(t);
            drop(d);
            post_wake();
        }
    }
}

/// Ends the program cleanly after the current pass (exit code 0: the supervisor stops too).
pub fn request_quit() {
    QUIT.store(true, Ordering::SeqCst);
    post_wake();
}

/// The hidden main window (clipboard owner for copied files); 0 if none.
pub fn main_hwnd() -> isize {
    WAKE_HWND.load(Ordering::SeqCst)
}

/// Whether a WM_SETTINGCHANGE names "intl" (Windows' region settings).
unsafe fn is_intl(lp: LPARAM) -> bool {
    let p = lp.0 as *const u16;
    // (Read one unit at a time and stop at the first difference, so a shorter string is never passed.)
    !p.is_null() && "intl\0".encode_utf16().enumerate().all(|(i, c)| *p.add(i) == c)
}

unsafe extern "system" fn main_wndproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows' right-click menu, while open, draws its submenus through its owner (us).
    if let Some(r) = crate::shellmenu::handle_menu_msg(m, wp, lp) {
        return r;
    }
    match m {
        WM_APP_WAKE => LRESULT(0),
        WM_HOTKEY => {
            let id = wp.0 as i32;
            if id >= TYPING_ID {
                let vk = ((lp.0 >> 16) & 0xFFFF) as u32;
                let mods = (lp.0 & 0xFFFF) as u32;
                if crate::desktop::foreground_is_desktop() {
                    if let Ok(mut t) = TYPED.lock() {
                        t.push((mods, vk));
                    }
                    wake_after(Duration::ZERO);
                } else {
                    // Another window came to the front before we gave the keys back: give them
                    // back now and pass this key on, so the person's typing is never lost.
                    set_typing_keys(false, false);
                    use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP};
                    // Modifiers as pressed (MOD_ALT 1 = VK_MENU, MOD_CONTROL 2 = VK_CONTROL,
                    // MOD_SHIFT 4 = VK_SHIFT), so Shift+Delete stays Shift+Delete.
                    let held: Vec<u8> = [(0x0001u32, 0x12u8), (0x0002, 0x11), (0x0004, 0x10)].iter().filter(|(m, _)| mods & m != 0).map(|(_, k)| *k).collect();
                    for k in &held {
                        keybd_event(*k, 0, Default::default(), 0);
                    }
                    keybd_event(vk as u8, 0, Default::default(), 0);
                    keybd_event(vk as u8, 0, KEYEVENTF_KEYUP, 0);
                    for k in held.iter().rev() {
                        keybd_event(*k, 0, KEYEVENTF_KEYUP, 0);
                    }
                    wake_after(Duration::ZERO);
                }
                return LRESULT(0);
            }
            if (BOX_KEY_ID + 1..=BOX_KEY_ID + 9).contains(&id) {
                if let Ok(mut k) = BOX_KEYS.lock() {
                    k.push((id - BOX_KEY_ID) as u8);
                }
            } else if id == 5 {
                DRAW_REQUESTED.store(true, Ordering::SeqCst);
            } else if id == 3 || id == 4 {
                PAGE_STEP.fetch_add(if id == 3 { 1 } else { -1 }, Ordering::SeqCst);
            } else if id == 6 {
                REVEAL_REQUESTED.store(true, Ordering::SeqCst);
            } else if id == 2 {
                HIDE_REQUESTED.store(true, Ordering::SeqCst);
            } else {
                SEARCH_REQUESTED.store(true, Ordering::SeqCst);
            }
            wake_after(Duration::ZERO);
            LRESULT(0)
        }
        // Monitors changed: the app re-places the boxes and puts them back under the windows
        // (Windows rearranges windows when a monitor goes away).
        // The desktop's right-click menu started another copy, which hands its request over.
        WM_COPYDATA => {
            let cds = lp.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT;
            if !cds.is_null() && (*cds).dwData == 0xD5 {
                // (No sender check: the desktop menu's helper sends this without a window. The
                // request only makes an empty box, and its numbers are checked where it is read.)
                if !(*cds).lpData.is_null() && (*cds).cbData <= 1024 {
                    let bytes = std::slice::from_raw_parts((*cds).lpData as *const u8, (*cds).cbData as usize);
                    push_new_request(String::from_utf8_lossy(bytes).to_string());
                    return LRESULT(1);
                }
            }
            // Otherwise: the menu server's answer (the DesktopShepherd entry chosen in Windows' menu).
            crate::shellmenu::on_app_copydata(wp, lp)
        }
        // Windows' accent colour or theme changed.
        0x0320 | WM_SETTINGCHANGE => {
            // Region settings (12/24 hours, first weekday, units): the widgets follow them.
            if m == WM_SETTINGCHANGE && is_intl(lp) {
                crate::regional::reload();
            }
            if m == WM_SETTINGCHANGE {
                crate::regional::forget_animations();
            }
            COLORS_CHANGED.store(true, Ordering::SeqCst);
            wake_after(Duration::from_millis(300));
            DefWindowProcW(h, m, wp, lp)
        }
        // Screen switched off / on (GUID_CONSOLE_DISPLAY_STATE: 0 off, 1 on, 2 dimmed).
        WM_POWERBROADCAST => {
            if wp.0 == 0x8013 && lp.0 != 0 {
                let s = &*(lp.0 as *const windows::Win32::System::Power::POWERBROADCAST_SETTING);
                if s.PowerSetting == DISPLAY_STATE_GUID && s.DataLength >= 4 {
                    let v = std::ptr::read_unaligned(s.Data.as_ptr() as *const u32);
                    SCREEN_OFF.store(v == 0, Ordering::SeqCst);
                    wake_after(Duration::ZERO);
                }
            }
            LRESULT(1)
        }
        // Session locked (7) / unlocked (8).
        WM_WTSSESSION_CHANGE_ID => {
            match wp.0 {
                7 => SESSION_LOCKED.store(true, Ordering::SeqCst),
                8 => SESSION_LOCKED.store(false, Ordering::SeqCst),
                _ => {}
            }
            wake_after(Duration::ZERO);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            DISPLAY_CHANGED.store(true, Ordering::SeqCst);
            crate::desktop::request_fullscreen_check();
            wake_after(Duration::ZERO);
            LRESULT(0)
        }
        // Windows is shutting down or the person signs out: allow it, and save first.
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wp.0 != 0 {
                APP.with(|a| {
                    if let Ok(mut a) = a.try_borrow_mut() {
                        if let Some(app) = a.as_mut() {
                            app.shutdown();
                        }
                    }
                });
            }
            LRESULT(0)
        }
        _ if m != 0 && m == TASKBAR_CREATED.load(Ordering::SeqCst) => {
            EXPLORER_RESTARTED.store(true, Ordering::SeqCst);
            wake_after(Duration::ZERO);
            DefWindowProcW(h, m, wp, lp)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn set_dpi_awareness() {
    unsafe {
        use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// A root egui context whose repaint requests wake this loop.
fn root_context() -> egui::Context {
    let root = egui::Context::default();
    root.set_request_repaint_callback(|info| wake_after(info.delay));
    root
}

/// Runs the app until it quits. Returns the process exit code.
pub fn run(screenshot: Option<PathBuf>) -> i32 {
    set_dpi_awareness();
    if let Some(path) = screenshot {
        return run_screenshot(path);
    }
    unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return crate::EXIT_START_FAILED };
        let wc = WNDCLASSW { lpfnWndProc: Some(main_wndproc), hInstance: inst.into(), lpszClassName: w!("DesktopShepherdMain"), ..Default::default() };
        RegisterClassW(&wc);
        // A plain hidden top-level window (not message-only: those don't get the shutdown notice).
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("DesktopShepherdMain"), w!("DesktopShepherd"), WS_POPUP, 0, 0, 0, 0, None, None, inst, None) else {
            crate::storage::log_line("could not create the main window");
            return crate::EXIT_START_FAILED;
        };
        WAKE_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        // Screen off / session locked notices (ordinary notifications, nothing is hooked). Failure is
        // harmless: the boxes are then simply drawn as before.
        {
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::System::Power::RegisterPowerSettingNotification;
            use windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification;
            if RegisterPowerSettingNotification(HANDLE(hwnd.0), &DISPLAY_STATE_GUID, DEVICE_NOTIFY_WINDOW_HANDLE).is_err() {
                crate::storage::log_line("could not register for screen on/off notices");
            }
            if WTSRegisterSessionNotification(hwnd, 0).is_err() {
                crate::storage::log_line("could not register for lock/unlock notices");
            }
        }
        {
            use windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
            TASKBAR_CREATED.store(RegisterWindowMessageW(windows::core::w!("TaskbarCreated")), Ordering::SeqCst);
        }

        let root = root_context();
        // The root context only schedules and never draws text: no fonts (saves their memory).
        root.set_fonts(egui::FontDefinitions::empty());
        let Some(app) = DeskApp::new(&root, None) else {
            WAKE_HWND.store(0, Ordering::SeqCst);
            let _ = DestroyWindow(hwnd);
            return crate::EXIT_START_FAILED;
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
        // scripts\stop.ps1 asks for a clean quit through a named event.
        crate::desktop::watch_quit_signal(request_quit);
        wake_after(Duration::ZERO);

        let mut next_pass: Option<Instant> = None;
        'outer: loop {
            // Sleep until a message arrives or the next pass is due.
            let deadline = [DEADLINE.lock().ok().and_then(|d| *d), next_pass].into_iter().flatten().min();
            let timeout = match deadline {
                Some(t) => t.saturating_duration_since(Instant::now()).as_millis().min(u32::MAX as u128 - 1) as u32,
                None => INFINITE,
            };
            if timeout > 0 {
                MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'outer;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if QUIT.load(Ordering::SeqCst) {
                break;
            }
            let now = Instant::now();
            let asked = match DEADLINE.lock() {
                Ok(mut d) if d.map(|t| t <= now).unwrap_or(false) => {
                    *d = None;
                    true
                }
                _ => false,
            };
            let scheduled = next_pass.map(|t| t <= now).unwrap_or(false);
            if !(asked || scheduled) {
                continue;
            }
            next_pass = None;
            let out = root.run(egui::RawInput::default(), |ctx| {
                APP.with(|a| {
                    if let Ok(mut a) = a.try_borrow_mut() {
                        if let Some(app) = a.as_mut() {
                            app.update(ctx);
                        }
                    }
                });
            });
            let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay).unwrap_or(Duration::MAX);
            if delay < Duration::from_secs(86_400) {
                next_pass = Some(now + delay);
            }
        }
        APP.with(|a| {
            if let Some(mut app) = a.borrow_mut().take() {
                app.shutdown();
            }
        });
        WAKE_HWND.store(0, Ordering::SeqCst);
        let _ = DestroyWindow(hwnd);
    }
    0
}

/// `--screenshot out.png`: draws the settings view (Monitors and layout page) into an off-screen picture
/// with the DirectX renderer and saves it. No window is created at all, so it never touches
/// the live desktop.
fn run_screenshot(path: PathBuf) -> i32 {
    const W: usize = 1100;
    const H: usize = 680;
    let renderer = match crate::d3d::Renderer::new() {
        Ok(r) => r,
        Err(e) => {
            crate::storage::log_line(&format!("screenshot: no graphics device: {e:?}"));
            return crate::EXIT_START_FAILED;
        }
    };
    let mut renderer = renderer;
    let root = root_context();
    let Some(mut app) = DeskApp::new(&root, Some(path.clone())) else { return crate::EXIT_START_FAILED };
    let start = Instant::now();
    for frame in 0..3000u32 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(W as f32, H as f32))),
            time: Some(start.elapsed().as_secs_f64()),
            max_texture_side: Some(2048),
            ..Default::default()
        };
        let out = root.run(raw, |ctx| app.update(ctx));
        renderer.update_textures(&out.textures_delta);
        let ready = frame >= 120 && (!app.icons_busy() || frame >= 600);
        if ready {
            let prims = root.tessellate(out.shapes, out.pixels_per_point);
            match renderer.render_offscreen([W as u32, H as u32], out.pixels_per_point, &prims) {
                Ok(rgba) => save_png(&path, W, H, rgba),
                Err(e) => crate::storage::log_line(&format!("screenshot failed: {e:?}")),
            }
            return 0;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    0
}

fn save_png(path: &PathBuf, w: usize, h: usize, rgba: Vec<u8>) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
        if let Err(e) = buf.save(path) {
            crate::storage::log_line(&format!("screenshot save failed: {e}"));
        }
    }
}
