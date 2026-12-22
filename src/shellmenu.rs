//! Windows' own right-click menu for desktop items: the same menu Explorer shows ("Open with",
//! "Send to", and what other programs add: 7-Zip, the antivirus, …), drawn dark, with
//! DesktopShepherd' own entries ("Move to ▸", "Remove from this box") at the top.
//!
//! It runs in a short-lived helper process (`desktopshepherd.exe --shell-menu …`), not in the main
//! app: other programs' menu add-ons are loaded there and leave with it, so they can neither
//! crash DesktopShepherd nor stay in its memory. The helper's exit code is the DesktopShepherd entry chosen
//! (0 = none, or a Windows command that the helper ran itself).

#![cfg(windows)]

use std::cell::RefCell;
use windows::core::{w, Interface, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Ole::{OleFlushClipboard, OleInitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IContextMenu, IContextMenu2, IContextMenu3, IShellFolder, SHBindToParent, SHParseDisplayName, CMF_EXTENDEDVERBS, CMF_NORMAL, CMINVOKECOMMANDINFO,
    CMINVOKECOMMANDINFOEX,
};
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// The menu being shown: its owner window forwards drawing messages to it, so submenus like
    /// "Send to" and "Open with" fill in and show their icons.
    static OPEN: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}

/// Lets the open menu handle its own drawing messages (called by the owner window).
pub fn handle_menu_msg(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        return None;
    }
    OPEN.with(|o| {
        let o = o.try_borrow().ok()?;
        let cm = o.as_ref()?;
        unsafe {
            if let Ok(cm3) = cm.cast::<IContextMenu3>() {
                let mut result = LRESULT(0);
                if cm3.HandleMenuMsg2(msg, wp, lp, Some(&mut result)).is_ok() {
                    return Some(result);
                }
            } else if let Ok(cm2) = cm.cast::<IContextMenu2>() {
                if cm2.HandleMenuMsg(msg, wp, lp).is_ok() {
                    return Some(LRESULT(0));
                }
            }
        }
        None
    })
}

/// One DesktopShepherd entry at the top of the menu: its number (returned when chosen) and label.
/// `sub` = put it in the "Move to" submenu.
pub struct Extra {
    pub id: u32,
    pub label: String,
    pub sub: bool,
}

/// Results of helpers that finished (exit code, the item the menu was for), for the app.
static DONE: std::sync::Mutex<Vec<(u32, String)>> = std::sync::Mutex::new(Vec::new());

/// Entries chosen in helper menus since the last call: (entry number, item path).
pub fn take_done() -> Vec<(u32, String)> {
    DONE.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default()
}

/// Fallback (the menu server could not start): a one-off helper for `paths` (the first is the
/// clicked item) with `extras` on top.
/// Returns false if it couldn't start (the caller then shows its own menu).
fn spawn_once(paths: &[String], extras: &[Extra], extended: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--shell-menu");
    if crate::theme::is_light() {
        cmd.arg("--light");
    }
    if extended {
        cmd.arg(EXTENDED);
    }
    cmd.arg("--move-label").arg(crate::i18n::t("Move to"));
    for p in paths {
        cmd.arg("--path").arg(p);
    }
    for e in extras {
        cmd.arg(if e.sub { "--sub" } else { "--item" }).arg(format!("{}|{}", e.id, e.label));
    }
    let Ok(mut child) = cmd.spawn() else { return false };
    // The person just clicked in DesktopShepherd: let the helper (and only it) take the focus; its
    // menu needs it.
    unsafe {
        let _ = AllowSetForegroundWindow(child.id());
    }
    let clicked = paths.first().cloned().unwrap_or_default();
    let _ = std::thread::Builder::new().name("menu-helper-wait".into()).spawn(move || {
        if let Ok(status) = child.wait() {
            let code = status.code().unwrap_or(0).max(0) as u32;
            if code > 0 {
                if let Ok(mut d) = DONE.lock() {
                    d.push((code, clicked));
                }
                crate::runloop::wake_after(std::time::Duration::ZERO);
            }
        }
    });
    true
}

unsafe extern "system" fn owner_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = handle_menu_msg(m, wp, lp) {
        return r;
    }
    DefWindowProcW(h, m, wp, lp)
}

/// Dark menus like the rest of DesktopShepherd (uxtheme's SetPreferredAppMode / FlushMenuThemes,
/// found by number; silently skipped if this Windows doesn't have them).
unsafe fn dark_menus() {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    let Ok(ux) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
    if let Some(set_mode) = GetProcAddress(ux, PCSTR(135usize as *const u8)) {
        let set_mode: extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
        set_mode(2); // ForceDark
    }
    if let Some(flush) = GetProcAddress(ux, PCSTR(136usize as *const u8)) {
        let flush: extern "system" fn() = std::mem::transmute(flush);
        flush();
    }
}

/// The helper process (`--shell-menu`): shows the menu at the mouse, runs a Windows command
/// itself or returns the DesktopShepherd entry chosen as its exit code.
pub fn run_helper(args: &[String]) -> i32 {
    let t0 = std::time::Instant::now();
    let debug = std::env::var_os("DESKTOPSHEPHERD_DEBUG_MENU").is_some();
    let mark = |what: &str| {
        if debug {
            crate::storage::log_line(&format!("menu helper: {what} after {} ms", t0.elapsed().as_millis()));
        }
    };
    let mut paths = Vec::new();
    let mut extras = Vec::new();
    let mut move_label = String::from("Move to");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--path" => paths.extend(it.next().cloned()),
            "--move-label" => {
                if let Some(l) = it.next().filter(|l| !l.is_empty()) {
                    move_label = l.clone();
                }
            }
            "--item" | "--sub" => {
                if let Some((id, label)) = it.next().and_then(|v| v.split_once('|')) {
                    if let Ok(id) = id.parse::<u32>() {
                        extras.push(Extra { id, label: label.to_string(), sub: a == "--sub" });
                    }
                }
            }
            _ => {}
        }
    }
    unsafe {
        use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // OLE (not just COM): Windows' Copy / Cut put the files on the clipboard through it.
        let _ = OleInitialize(None);
        if !args.iter().any(|a| a == "--light") {
            dark_menus();
        }
        mark("set up");
        let Ok(inst) = GetModuleHandleW(None) else { return 0 };
        let wc = WNDCLASSW { lpfnWndProc: Some(owner_proc), hInstance: inst.into(), lpszClassName: w!("DesktopShepherdMenuOwner"), ..Default::default() };
        RegisterClassW(&wc);
        let Ok(owner) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("DesktopShepherdMenuOwner"), w!("DesktopShepherd menu"), WS_POPUP, 0, 0, 0, 0, None, None, inst, None) else {
            return 0;
        };
        mark("window made");
        let chosen = match show_inner(owner, &paths, &extras, &move_label, args.iter().any(|a| a == EXTENDED)) {
            Ok(c) => c,
            Err(e) => {
                crate::storage::log_line(&format!("Windows menu could not be shown: {e:?}"));
                0
            }
        };
        if chosen == 0 {
            // A Windows command may have opened a window of this process (Properties, Open
            // with…): stay until those are closed.
            wait_for_own_windows(owner);
        }
        let _ = DestroyWindow(owner);
        chosen as i32
    }
}

/// Keeps the helper alive (pumping messages) while it shows windows of its own. A command
/// may take a few seconds to open its window (Properties loads its pages the first time): wait up
/// to 10 s for one to appear, then until every one is closed.
unsafe fn wait_for_own_windows(owner: HWND) {
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::{MsgWaitForMultipleObjects, QS_ALLINPUT};
    let start = Instant::now();
    let mut seen = false;
    let mut idle_since: Option<Instant> = None;
    while start.elapsed() < Duration::from_secs(3600) {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if own_visible_windows(owner) == 0 {
            let since = *idle_since.get_or_insert_with(Instant::now);
            // Nothing opened within 10 s, or everything that opened has been closed for 1 s.
            if (!seen && start.elapsed() >= Duration::from_secs(10)) || (seen && since.elapsed() >= Duration::from_secs(1)) {
                return;
            }
        } else {
            seen = true;
            idle_since = None;
        }
        // Sleep until a message arrives (a dialog of ours stays responsive) or 250 ms pass.
        let _ = MsgWaitForMultipleObjects(None, false, 250, QS_ALLINPUT);
    }
}

unsafe fn own_visible_windows(owner: HWND) -> usize {
    use windows::Win32::Foundation::BOOL;
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let st = &mut *(lp.0 as *mut (u32, HWND, usize));
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == st.0 && h != st.1 && IsWindowVisible(h).as_bool() {
            st.2 += 1;
        }
        BOOL(1)
    }
    let mut st = (windows::Win32::System::Threading::GetCurrentProcessId(), owner, 0usize);
    let _ = EnumWindows(Some(cb), LPARAM(&mut st as *mut _ as isize));
    st.2
}

/// A shell ID allocated by Windows (freed on drop).
struct Pidl(*mut ITEMIDLIST);

impl Drop for Pidl {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CoTaskMemFree(Some(self.0 as *const _)) };
        }
    }
}

const FIRST: u32 = 1;
const LAST: u32 = 0x7FFF;
const OURS: u32 = 0x8000;

/// A menu built and ready to show: Windows' menu object for the items, the menu, and the items'
/// shell IDs (kept alive with it).
struct Built {
    cm: IContextMenu,
    menu: HMENU,
    _items: Vec<(Pidl, String)>,
}

impl Drop for Built {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.menu);
        }
    }
}

/// Request argument: Shift was held, so ask for Windows' longer menu ("Copy as path" and others),
/// as File Explorer does. (A helper that doesn't know an argument skips it.)
const EXTENDED: &str = "--extended";

/// What Windows is asked to put in the menu.
fn menu_flags(extended: bool) -> u32 {
    if extended {
        CMF_NORMAL | CMF_EXTENDEDVERBS
    } else {
        CMF_NORMAL
    }
}

/// Builds the menu: DesktopShepherd entries, then Windows' items for `paths` that share the
/// first one's folder (this is the slow part: every program's menu add-on is asked). None if no
/// item could be found.
unsafe fn build(owner: HWND, paths: &[String], extras: &[Extra], move_label: &str, extended: bool) -> windows::core::Result<Option<Built>> {
    let mut items: Vec<(Pidl, String)> = Vec::new();
    for p in paths {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        if SHParseDisplayName(&HSTRING::from(p.as_str()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
            items.push((Pidl(pidl), p.clone()));
        }
    }
    let Some((first, first_path)) = items.first() else { return Ok(None) };
    let parent = |p: &str| std::path::Path::new(p).parent().map(|x| x.to_string_lossy().to_lowercase());
    let mut last: *mut ITEMIDLIST = std::ptr::null_mut();
    let folder: IShellFolder = SHBindToParent(first.0, Some(&mut last))?;
    let mut children: Vec<*const ITEMIDLIST> = vec![last as *const _];
    for (pidl, p) in items.iter().skip(1) {
        if parent(p) == parent(first_path) {
            let mut l: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHBindToParent::<IShellFolder>(pidl.0, Some(&mut l)).is_ok() && !l.is_null() {
                children.push(l as *const _);
            }
        }
    }
    let cm: IContextMenu = folder.GetUIObjectOf(owner, &children, None)?;
    let menu = CreatePopupMenu()?;
    let built = Built { cm, menu, _items: items };
    // DesktopShepherd' entries first.
    let mut count = 0u32;
    let subs: Vec<&Extra> = extras.iter().filter(|e| e.sub).collect();
    if !subs.is_empty() {
        let sub = CreatePopupMenu()?;
        for e in &subs {
            let _ = AppendMenuW(sub, MF_STRING, (OURS + e.id) as usize, &HSTRING::from(e.label.as_str()));
        }
        let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(move_label));
        count += 1;
    }
    for e in extras.iter().filter(|e| !e.sub) {
        let _ = AppendMenuW(menu, MF_STRING, (OURS + e.id) as usize, &HSTRING::from(e.label.as_str()));
        count += 1;
    }
    if count > 0 {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        count += 1;
    }
    let tq = std::time::Instant::now();
    built.cm.QueryContextMenu(menu, count, FIRST, LAST, menu_flags(extended))?;
    if std::env::var_os("DESKTOPSHEPHERD_DEBUG_MENU").is_some() {
        crate::storage::log_line(&format!("menu helper: Windows' menu items took {} ms", tq.elapsed().as_millis()));
    }
    Ok(Some(built))
}

/// Shows a built menu at the mouse and handles the choice. Returns the DesktopShepherd entry
/// chosen, or 0.
unsafe fn show_built(owner: HWND, built: &Built) -> windows::core::Result<u32> {
    let mut at = POINT::default();
    let _ = GetCursorPos(&mut at);
    OPEN.with(|o| *o.borrow_mut() = Some(built.cm.clone()));
    // The owner must be in front, or the menu won't close when clicking elsewhere.
    let _ = SetForegroundWindow(owner);
    IN_MENU.with(|i| i.set(true));
    let cmd = TrackPopupMenuEx(built.menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, owner, None).0 as u32;
    IN_MENU.with(|i| i.set(false));
    let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
    OPEN.with(|o| *o.borrow_mut() = None);
    if cmd >= OURS {
        return Ok(cmd - OURS);
    }
    if cmd >= FIRST {
        // The full form (Unicode verb, the point where the menu was opened): some commands,
        // like Properties, fail with the short form.
        let verb = (cmd - FIRST) as usize;
        let info = CMINVOKECOMMANDINFOEX {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: 0x4000 /* CMIC_MASK_UNICODE */ | 0x2000_0000 /* CMIC_MASK_PTINVOKE */,
            hwnd: owner,
            lpVerb: PCSTR(verb as *const u8),
            lpVerbW: PCWSTR(verb as *const u16),
            nShow: SW_SHOWNORMAL.0,
            ptInvoke: at,
            ..Default::default()
        };
        built.cm.InvokeCommand(&info as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO)?;
        // Copy / Cut left the files on the clipboard as data this helper hands out on request;
        // it may close later, which would empty the clipboard. Hand everything over now (does
        // nothing if the command did not touch the clipboard).
        let _ = OleFlushClipboard();
    }
    Ok(0)
}

/// Builds the menu, shows it and handles the choice (one-off helper). Returns the
/// DesktopShepherd entry chosen, or 0.
unsafe fn show_inner(owner: HWND, paths: &[String], extras: &[Extra], move_label: &str, extended: bool) -> windows::core::Result<u32> {
    match build(owner, paths, extras, move_label, extended)? {
        Some(b) => show_built(owner, &b),
        None => Ok(0),
    }
}

// ---------------------------------------------------------------------------------------------
// The menu server: one helper process that stays running, so other programs' menu add-ons are
// loaded once (a new helper per right-click took 0.5-1.2 s to load them every time; File
// Explorer keeps them loaded too). Still a separate process: an add-on can't crash the app. The
// app sends each request as WM_COPYDATA (id 1: the same arguments as `--shell-menu`); the server
// sends back the DesktopShepherd entry chosen (id 2: "number\0path"). A new request while a menu
// is open closes that menu first, so only one is ever shown.

const SERVER_CLASS: PCWSTR = w!("DesktopShepherdMenuServer");
const REQ_MENU: usize = 1;
const REQ_RESULT: usize = 2;
const REQ_WARM: usize = 3;
const REQ_PREPARE: usize = 4;

thread_local! {
    /// The newest request waiting (server side; an older one waiting is replaced).
    static REQUEST: RefCell<Option<(usize, Vec<String>)>> = const { RefCell::new(None) };
    /// A menu is open now (server side).
    static IN_MENU: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The app's main window (server side), to send results to and to notice it's gone.
    static MAIN: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// The server's own window (server side), named as the sender of its messages.
    static SELF_WND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// A menu built ahead (the mouse rests on an icon, or the right button went down): its request
    /// (without the look), when, and the menu. Shown at once if the click asks for the same.
    static PREPARED: RefCell<Option<(Vec<String>, std::time::Instant, Built)>> = const { RefCell::new(None) };
}

/// The running server: its process and window (app side).
static SERVER: std::sync::Mutex<Option<(std::process::Child, isize)>> = std::sync::Mutex::new(None);
/// The newest request not yet handed to the server, and whether a sender thread is busy (app side).
static OUTBOX: std::sync::Mutex<(Option<(usize, Vec<String>)>, bool)> = std::sync::Mutex::new((None, false));

/// The arguments describing one menu (paths, entries, look).
fn menu_args(paths: &[String], extras: &[Extra], extended: bool) -> Vec<String> {
    let mut a = Vec::new();
    if crate::theme::is_light() {
        a.push("--light".to_string());
    }
    // (Part of what a menu built ahead is compared by: a short one is never shown for a long one.)
    if extended {
        a.push(EXTENDED.to_string());
    }
    a.push("--move-label".into());
    a.push(crate::i18n::t("Move to").to_string());
    for p in paths {
        a.push("--path".into());
        a.push(p.clone());
    }
    for e in extras {
        a.push(if e.sub { "--sub" } else { "--item" }.into());
        a.push(format!("{}|{}", e.id, e.label));
    }
    a
}

/// Shows Windows' menu for `paths` (the first is the clicked item) with `extras` on top, through
/// the menu server (started if needed). False only if nothing could be started (the caller then
/// shows its own menu).
pub fn spawn(paths: &[String], extras: &[Extra], extended: bool) -> bool {
    send_to_server(REQ_MENU, menu_args(paths, extras, extended)) || spawn_once(paths, extras, extended)
}

/// Starts the menu server ahead of the first right-click and lets it load the menu add-ons for
/// `path` (nothing is shown), so even the first menu opens quickly.
pub fn warm_up(path: &str) {
    let _ = send_to_server(REQ_WARM, vec!["--path".into(), path.to_string()]);
}

/// Queues a request for the server; a background thread delivers it (and only the newest of
/// several quick ones). False if no thread could be started.
fn send_to_server(kind: usize, args: Vec<String>) -> bool {
    if crate::runloop::main_hwnd() == 0 {
        return false;
    }
    let start_thread = match OUTBOX.lock() {
        Ok(mut o) => {
            // (Preparing ahead never replaces a menu still waiting to be shown.)
            if kind == REQ_MENU || !o.0.as_ref().map(|(k, _)| *k == REQ_MENU).unwrap_or(false) {
                o.0 = Some((kind, args));
            }
            !std::mem::replace(&mut o.1, true)
        }
        Err(_) => return false,
    };
    if start_thread {
        let started = std::thread::Builder::new().name("menu-server-send".into()).spawn(|| loop {
            let next = OUTBOX.lock().map(|mut o| {
                let n = o.0.take();
                if n.is_none() {
                    o.1 = false;
                }
                n
            });
            let Ok(Some((kind, args))) = next else { break };
            if !deliver(kind, &args) && kind == REQ_MENU {
                // Stuck (a menu add-on hangs) or gone: replace it next time, and let the app show
                // its own menu now.
                crate::storage::log_line("menu server did not answer: replaced, own menu shown");
                reset_server();
                FAILED.store(true, std::sync::atomic::Ordering::SeqCst);
                crate::runloop::wake_after(std::time::Duration::ZERO);
            }
        });
        if started.is_err() {
            if let Ok(mut o) = OUTBOX.lock() {
                o.1 = false;
            }
            return false;
        }
    }
    true
}

/// The server's window and process id, starting the server if it isn't running.
fn server_window() -> Option<(isize, u32)> {
    let mut s = SERVER.lock().ok()?;
    if let Some((child, h)) = s.as_mut() {
        let alive = matches!(child.try_wait(), Ok(None));
        if alive && unsafe { IsWindow(HWND(*h as *mut _)).as_bool() } {
            return Some((*h, child.id()));
        }
        // Its window is gone but the process may live on: end it.
        let _ = child.kill();
    }
    *s = None;
    let exe = std::env::current_exe().ok()?;
    let mut child = std::process::Command::new(exe).arg("--shell-menu-server").arg("--main").arg(crate::runloop::main_hwnd().to_string()).spawn().ok()?;
    // Wait (up to 5 s) for its window.
    let pid = child.id();
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(5) {
        if let Some(h) = find_server_window(pid) {
            *s = Some((child, h));
            return Some((h, pid));
        }
        if !matches!(child.try_wait(), Ok(None)) {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = child.kill();
    None
}

fn find_server_window(pid: u32) -> Option<isize> {
    unsafe {
        let mut after = HWND::default();
        loop {
            let h = FindWindowExW(None, after, SERVER_CLASS, PCWSTR::null()).ok()?;
            if h.0.is_null() {
                return None;
            }
            let mut p = 0u32;
            GetWindowThreadProcessId(h, Some(&mut p));
            if p == pid {
                return Some(h.0 as isize);
            }
            after = h;
        }
    }
}

/// Sends one request to the server (waits until it took it; on a background thread).
fn deliver(kind: usize, args: &[String]) -> bool {
    let Some((h, pid)) = server_window() else { return false };
    // The person just clicked in DesktopShepherd: let the server take the focus; its menu needs it.
    unsafe {
        let _ = AllowSetForegroundWindow(pid);
    }
    copy_data(h, kind, &args.join("\0"), 30_000)
}

/// WM_COPYDATA with a UTF-16 text, waiting at most `timeout_ms` (never forever).
fn copy_data(to: isize, kind: usize, text: &str, timeout_ms: u32) -> bool {
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    let wide: Vec<u16> = text.encode_utf16().collect();
    let cds = COPYDATASTRUCT { dwData: kind, cbData: (wide.len() * 2) as u32, lpData: wide.as_ptr() as *mut _ };
    let mut result = 0usize;
    // The sender's window (the receiver checks it belongs to our exe): the server's own window, or
    // on the app side the main window.
    let from = SELF_WND.with(|s| s.get());
    let from = if from != 0 { from } else { crate::runloop::main_hwnd() };
    unsafe { SendMessageTimeoutW(HWND(to as *mut _), WM_COPYDATA, WPARAM(from as usize), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, timeout_ms, Some(&mut result)).0 != 0 }
}

/// The text of a WM_COPYDATA message (UTF-16).
unsafe fn copy_data_text(lp: LPARAM) -> Option<(usize, String)> {
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    let cds = (lp.0 as *const COPYDATASTRUCT).as_ref()?;
    if cds.lpData.is_null() {
        return Some((cds.dwData, String::new()));
    }
    // Requests are short paths and names: refuse anything absurd, and read it byte by byte (no
    // assumption about alignment).
    if cds.cbData > 1024 * 1024 {
        return None;
    }
    let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some((cds.dwData, String::from_utf16_lossy(&units)))
}

/// App side: a result from the server (the DesktopShepherd entry chosen). Called by the main
/// window for WM_COPYDATA.
pub fn on_app_copydata(wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if !crate::runloop::sender_is_us(wp) {
            return LRESULT(0);
        }
        if let Some((REQ_RESULT, text)) = copy_data_text(lp) {
            if let Some((code, path)) = text.split_once('\0') {
                if let Ok(code) = code.parse::<u32>() {
                    // (0 = no DesktopShepherd entry: the desktop is just read again.)
                    if let Ok(mut d) = DONE.lock() {
                        d.push((code, path.to_string()));
                    }
                    crate::runloop::wake_after(std::time::Duration::ZERO);
                }
            }
            return LRESULT(1);
        }
    }
    LRESULT(0)
}

/// Asks the server to quit (the app is closing). Never waits: if a request is just starting
/// the server, that one quits by itself once the app's window is gone.
pub fn stop_server() {
    if let Ok(mut s) = SERVER.try_lock() {
        if let Some((_, h)) = s.take() {
            unsafe {
                let _ = PostMessageW(HWND(h as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

unsafe extern "system" fn server_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = handle_menu_msg(m, wp, lp) {
        return r;
    }
    match m {
        WM_COPYDATA => {
            if !crate::runloop::sender_is_us(wp) {
                return LRESULT(0);
            }
            if let Some((kind, text)) = copy_data_text(lp) {
                if kind == REQ_MENU || kind == REQ_WARM || kind == REQ_PREPARE {
                    let args: Vec<String> = text.split('\0').map(|s| s.to_string()).collect();
                    REQUEST.with(|r| {
                        let mut r = r.borrow_mut();
                        if kind == REQ_MENU || !r.as_ref().map(|(k, _)| *k == REQ_MENU).unwrap_or(false) {
                            *r = Some((kind, args));
                        }
                    });
                    // A menu is open: close it; the new one opens right after.
                    if kind == REQ_MENU && IN_MENU.with(|i| i.get()) {
                        let _ = EndMenu();
                    }
                    let _ = PostMessageW(h, WM_NULL, WPARAM(0), LPARAM(0));
                    return LRESULT(1);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            // A menu built ahead but not asked for within a minute: let it go (memory).
            PREPARED.with(|p| {
                if let Ok(mut p) = p.try_borrow_mut() {
                    if p.as_ref().map(|(_, at, _)| at.elapsed().as_secs() >= 60).unwrap_or(false) {
                        *p = None;
                    }
                }
            });
            // The app is gone (it closed or crashed): leave too.
            let main = MAIN.with(|m| m.get());
            if main != 0 && !IsWindow(HWND(main as *mut _)).as_bool() {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Light or dark menus, per request (uxtheme's SetPreferredAppMode / FlushMenuThemes, found by
/// number; skipped if this Windows doesn't have them).
unsafe fn menu_theme(light: bool) {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    let Ok(ux) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
    if let Some(set_mode) = GetProcAddress(ux, PCSTR(135usize as *const u8)) {
        let set_mode: extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
        set_mode(if light { 3 } else { 2 }); // ForceLight / ForceDark
    }
    if let Some(flush) = GetProcAddress(ux, PCSTR(136usize as *const u8)) {
        let flush: extern "system" fn() = std::mem::transmute(flush);
        flush();
    }
}

/// Server side: the arguments of one request.
fn parse_request(args: &[String]) -> (Vec<String>, Vec<Extra>, String, bool) {
    let mut paths = Vec::new();
    let mut extras = Vec::new();
    let mut move_label = String::from("Move to");
    let mut light = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--light" => light = true,
            "--path" => paths.extend(it.next().cloned()),
            "--move-label" => {
                if let Some(l) = it.next().filter(|l| !l.is_empty()) {
                    move_label = l.clone();
                }
            }
            "--item" | "--sub" => {
                if let Some((id, label)) = it.next().and_then(|v| v.split_once('|')) {
                    if let Ok(id) = id.parse::<u32>() {
                        extras.push(Extra { id, label: label.to_string(), sub: a == "--sub" });
                    }
                }
            }
            _ => {}
        }
    }
    (paths, extras, move_label, light)
}

/// Server side: loads the menu add-ons for `path` without showing anything.
unsafe fn warm(owner: HWND, path: &str) {
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    if SHParseDisplayName(&HSTRING::from(path), None, &mut pidl, 0, None).is_err() || pidl.is_null() {
        return;
    }
    let pidl = Pidl(pidl);
    let mut last: *mut ITEMIDLIST = std::ptr::null_mut();
    if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl.0, Some(&mut last)) {
        if let Ok(cm) = folder.GetUIObjectOf::<_, IContextMenu>(owner, &[last as *const _], None) {
            if let Ok(menu) = CreatePopupMenu() {
                let _ = cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL);
                let _ = DestroyMenu(menu);
            }
        }
    }
}

/// The menu server process (`--shell-menu-server --main <window>`): waits for requests and
/// shows one menu at a time. Leaves when the app closes.
pub fn run_server(args: &[String]) -> i32 {
    let main = args.iter().position(|a| a == "--main").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<isize>().ok()).unwrap_or(0);
    MAIN.with(|m| m.set(main));
    unsafe {
        use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // OLE (not just COM): Windows' Copy / Cut put the files on the clipboard through it.
        let _ = OleInitialize(None);
        let Ok(inst) = GetModuleHandleW(None) else { return 0 };
        let wc = WNDCLASSW { lpfnWndProc: Some(server_proc), hInstance: inst.into(), lpszClassName: SERVER_CLASS, ..Default::default() };
        RegisterClassW(&wc);
        let Ok(owner) = CreateWindowExW(WS_EX_TOOLWINDOW, SERVER_CLASS, w!("DesktopShepherd menu"), WS_POPUP, 0, 0, 0, 0, None, None, inst, None) else {
            return 0;
        };
        SELF_WND.with(|s| s.set(owner.0 as isize));
        // Look every 30 s whether the app is still there (a prepared menu is checked for age when used).
        SetTimer(owner, 1, 30_000, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            while let Some((kind, req)) = REQUEST.with(|r| r.borrow_mut().take()) {
                let (paths, extras, move_label, light) = parse_request(&req);
                let extended = req.iter().any(|a| a == EXTENDED);
                if kind == REQ_WARM {
                    if let Some(p) = paths.first() {
                        warm(owner, p);
                    }
                    continue;
                }
                let key: Vec<String> = req.iter().filter(|a| *a != "--light").cloned().collect();
                if kind == REQ_PREPARE {
                    let same = PREPARED.with(|p| p.borrow().as_ref().map(|(k, at, _)| *k == key && at.elapsed().as_secs() < 60).unwrap_or(false));
                    if !same {
                        PREPARED.with(|p| *p.borrow_mut() = None);
                        if let Ok(Some(b)) = build(owner, &paths, &extras, &move_label, extended) {
                            PREPARED.with(|p| *p.borrow_mut() = Some((key, std::time::Instant::now(), b)));
                        }
                    }
                    continue;
                }
                // The menu built ahead for this same request, if any (at most a minute old), else built now.
                let ready = PREPARED.with(|p| {
                    let mut p = p.borrow_mut();
                    if p.as_ref().map(|(k, at, _)| *k == key && at.elapsed().as_secs() < 60).unwrap_or(false) {
                        p.take().map(|(_, _, b)| b)
                    } else {
                        None
                    }
                });
                let built = match ready {
                    Some(b) => Ok(Some(b)),
                    None => build(owner, &paths, &extras, &move_label, extended),
                };
                // A newer right-click arrived while the items loaded: show that one instead.
                if REQUEST.with(|r| r.borrow().as_ref().map(|(k, _)| *k == REQ_MENU).unwrap_or(false)) {
                    continue;
                }
                menu_theme(light);
                let chosen = match built.and_then(|b| match b {
                    Some(b) => show_built(owner, &b),
                    None => Ok(0),
                }) {
                    Ok(c) => c,
                    Err(e) => {
                        crate::storage::log_line(&format!("Windows menu could not be shown: {e:?}"));
                        0
                    }
                };
                // Always tell the app the menu closed: a Windows command (Empty Recycle Bin, Delete,
                // Rename...) may have changed the desktop, which is then read again.
                if main != 0 {
                    let clicked = paths.first().cloned().unwrap_or_default();
                    let _ = copy_data(main, REQ_RESULT, &format!("{chosen}\0{clicked}"), 2000);
                }
            }
        }
        let _ = DestroyWindow(owner);
        // Other programs' menu add-ons loaded here may never finish their own cleanup when a
        // process ends normally (seen: the helper lingered after the app closed). Nothing here
        // needs saving (the clipboard was handed over after each command), so end at once.
        let _ = OleFlushClipboard();
        let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), 0);
    }
    0
}

/// Builds the menu for `paths` ahead of a right-click (the mouse rests on an icon, or the right
/// button went down), so it shows at once when the button is released. Nothing is shown.
pub fn prepare(paths: &[String], extras: &[Extra], extended: bool) {
    let _ = send_to_server(REQ_PREPARE, menu_args(paths, extras, extended));
}

/// The menu server didn't answer a right-click (the app shows its own menu instead).
static FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the last right-click got no menu from the server (taken once).
pub fn take_failed() -> bool {
    FAILED.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// Ends the server (stuck or gone); the next request starts a new one.
fn reset_server() {
    if let Ok(mut s) = SERVER.lock() {
        if let Some((mut child, _)) = s.take() {
            let _ = child.kill();
        }
    }
    if let Ok(mut o) = OUTBOX.lock() {
        o.0 = None;
    }
}
