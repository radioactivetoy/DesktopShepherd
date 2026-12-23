//! Everything that talks to Windows: reading the desktop folders, opening items, hiding the
//! system desktop icons, start-with-Windows, single instance and CPU priority.
//! Each call is short and failure-tolerant: a failure is logged and ignored, never a crash.

use crate::model::{Category, DeskItem};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The folders whose contents show up on the desktop: the user's and the shared (Public) one.
pub fn desktop_dirs() -> Vec<PathBuf> {
    // For the README screenshots only: a folder of sample files stands in for the desktop, so no
    // one's real desktop shows (never set in normal use).
    if let Some(demo) = std::env::var_os("DESKTOPSHEPHERD_DEMO_DESKTOP").map(PathBuf::from).filter(|d| d.is_dir()) {
        return vec![demo];
    }
    let mut v = Vec::new();
    if let Some(d) = dirs::desktop_dir() {
        v.push(d);
    }
    if let Ok(p) = std::env::var("PUBLIC") {
        let d = PathBuf::from(p).join("Desktop");
        if d.is_dir() {
            v.push(d);
        }
    }
    v
}

/// File Explorer shows hidden items (View > Show > Hidden items).
static SHOW_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// File Explorer shows protected operating system files (Folder options > View).
static SHOW_SUPER_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// File Explorer shows file name extensions (View > Show > File name extensions).
static SHOW_EXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Shortcuts' ".lnk" / ".url" stay hidden even when other extensions show (Settings; Windows'
/// own behaviour, so on by default).
static HIDE_SHORTCUT_EXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Sets the Settings option for shortcuts' extensions (the next desktop read uses it).
pub fn set_hide_shortcut_ext(hide: bool) {
    HIDE_SHORTCUT_EXT.store(hide, std::sync::atomic::Ordering::Relaxed);
}

/// Reads File Explorer's "File name extensions" choice (HideFileExt; hidden when unreadable,
/// Windows' default).
fn read_explorer_ext_setting() {
    #[cfg(windows)]
    unsafe {
        use windows::core::w;
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let mut v: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let ok = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            w!("HideFileExt"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut size),
        )
        .is_ok();
        SHOW_EXT.store(ok && v == 0, std::sync::atomic::Ordering::Relaxed);
        // "Hidden items" (Hidden: 1 shown, 2 not) and protected system files (ShowSuperHidden: 1 shown).
        let dword = |name: windows::core::PCWSTR| -> Option<u32> {
            let mut v: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"), name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut size)).is_ok().then_some(v)
        };
        SHOW_HIDDEN.store(dword(w!("Hidden")) == Some(1), std::sync::atomic::Ordering::Relaxed);
        SHOW_SUPER_HIDDEN.store(dword(w!("ShowSuperHidden")) == Some(1), std::sync::atomic::Ordering::Relaxed);
    }
}

pub fn item_from_path(path: &Path) -> Option<DeskItem> {
    let meta = std::fs::metadata(path).ok()?;
    item_from_meta(path, &meta, hidden_marks(path).0)
}

/// The item for `path` from details already read (`meta` followed through links, `hidden` is the
/// file's own hidden mark).
fn item_from_meta(path: &Path, meta: &std::fs::Metadata, hidden: bool) -> Option<DeskItem> {
    let is_dir = meta.is_dir();
    let file_name = path.file_name()?.to_string_lossy().to_string();
    let ext = if is_dir {
        String::new()
    } else {
        path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
    };
    // Names like File Explorer shows them: extensions shown or hidden as set there ("File name
    // extensions"); shortcuts never show theirs (".lnk", ".url", like Windows), unless that is
    // turned off in Settings.
    let shortcut = matches!(ext.as_str(), "lnk" | "url" | "pif");
    let show_ext = if shortcut { !HIDE_SHORTCUT_EXT.load(std::sync::atomic::Ordering::Relaxed) } else { SHOW_EXT.load(std::sync::atomic::Ordering::Relaxed) };
    let name = if is_dir || ext.is_empty() || show_ext {
        file_name
    } else {
        path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(file_name)
    };
    Some(DeskItem {
        path: path.to_string_lossy().to_string(),
        name,
        category: Category::of(&ext, is_dir),
        ext,
        is_dir,
        on_desktop: false,
        size: if is_dir { 0 } else { meta.len() },
        modified: meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0),
        hidden,
    })
}

/// A file's hidden and system marks (Windows' file attributes).
fn hidden_marks(path: &Path) -> (bool, bool) {
    match std::fs::symlink_metadata(path) {
        Ok(m) => marks_of(&m, path),
        Err(_) => marks_by_name(path),
    }
}

/// The hidden and system marks from details already read (not followed through links).
fn marks_of(m: &std::fs::Metadata, path: &Path) -> (bool, bool) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        const SYSTEM: u32 = 0x4;
        let a = m.file_attributes();
        let _ = path;
        (a & HIDDEN != 0, a & SYSTEM != 0)
    }
    #[cfg(not(windows))]
    {
        let _ = m;
        marks_by_name(path)
    }
}

fn marks_by_name(path: &Path) -> (bool, bool) {
    (path.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(false), false)
}

/// Whether to leave a file out, like File Explorer: hidden files only show with "Hidden items"
/// ticked; protected system files (hidden + system, like desktop.ini) only with "Hide protected
/// operating system files" unticked as well.
fn hidden_by_rules(hidden: bool, system: bool) -> bool {
    let show_hidden = SHOW_HIDDEN.load(std::sync::atomic::Ordering::Relaxed);
    let show_system = SHOW_SUPER_HIDDEN.load(std::sync::atomic::Ordering::Relaxed);
    if hidden && system {
        !(show_hidden && show_system)
    } else {
        hidden && !show_hidden
    }
}

/// What one directory entry gives, with a single read (on Windows the listing already carries
/// it): its details followed through links, and its own hidden mark. None when File Explorer
/// would leave it out or it can't be read.
fn entry_info(e: &std::fs::DirEntry) -> Option<(std::fs::Metadata, bool)> {
    let path = e.path();
    let own = e.metadata().ok();
    let (hidden, system) = match &own {
        Some(m) => marks_of(m, &path),
        None => hidden_marks(&path),
    };
    if hidden_by_rules(hidden, system) {
        return None;
    }
    let followed = match own {
        Some(m) if !m.file_type().is_symlink() => m,
        _ => std::fs::metadata(&path).ok()?,
    };
    Some((followed, hidden))
}

/// Reads the desktop folders plus any extra paths boxes refer to (files dropped in from
/// elsewhere). Returns items keyed by lower-case path.
pub fn scan(extra: &[String]) -> HashMap<String, DeskItem> {
    // File Explorer's "File name extensions" may have changed since the last read.
    read_explorer_ext_setting();
    let mut out = HashMap::new();
    for dir in desktop_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Some((meta, hidden)) = entry_info(&e) else { continue };
            if let Some(mut it) = item_from_meta(&e.path(), &meta, hidden) {
                it.on_desktop = true;
                out.insert(it.path.to_lowercase(), it);
            }
        }
    }
    for p in extra {
        // "games:<stores>": a Games box; the games the stores have installed (see games.rs).
        if let Some(mask) = p.strip_prefix("games:") {
            for it in crate::games::scan_items(mask.parse().unwrap_or(0)) {
                out.insert(it.path.to_lowercase(), it);
            }
            continue;
        }
        // "smart:<depth>:<folder>": a smart box searches this folder and the ones inside it.
        if let Some(rest) = p.strip_prefix("smart:") {
            if let Some((depth, dir)) = rest.split_once(':') {
                scan_tree(Path::new(dir), depth.parse().unwrap_or(3), &mut out);
            }
            continue;
        }
        // "dir:<folder>": a folder box's folder: list what is in it (not hidden, at most 2000).
        if let Some(dir) = p.strip_prefix("dir:") {
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            for e in rd.flatten().take(2000) {
                let Some((meta, hidden)) = entry_info(&e) else { continue };
                if let Some(it) = item_from_meta(&e.path(), &meta, hidden) {
                    out.entry(it.path.to_lowercase()).or_insert(it);
                }
            }
            continue;
        }
        let key = p.to_lowercase();
        if out.contains_key(&key) {
            continue;
        }
        if let Some(it) = item_from_path(Path::new(p)) {
            out.insert(key, it);
        }
    }
    // Windows' own desktop icons that are switched on (This PC, Recycle Bin...).
    for it in shell_desktop_items() {
        out.insert(it.path.to_lowercase(), it);
    }
    out
}

/// Most entries one smart box looks at, and most items it keeps (bounded time and memory).
const SMART_VISIT_MAX: usize = 20_000;
const SMART_KEEP_MAX: usize = 3_000;

/// Lists the files and folders under `root`, down to `depth` levels (1 = just the folder itself),
/// into `out`. Skips hidden entries and links (no loops), stops at the caps above.
fn scan_tree(root: &Path, depth: u8, out: &mut HashMap<String, DeskItem>) {
    let mut stack = vec![(root.to_path_buf(), 1u8)];
    let (mut visited, mut kept) = (0usize, 0usize);
    while let Some((dir, level)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            visited += 1;
            if visited > SMART_VISIT_MAX {
                return;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let Some((meta, hidden)) = entry_info(&e) else { continue };
            let path = e.path();
            if ft.is_dir() && level < depth.min(crate::model::SmartSpec::MAX_DEPTH) {
                stack.push((path.clone(), level + 1));
            }
            if kept < SMART_KEEP_MAX {
                if let Some(it) = item_from_meta(&path, &meta, hidden) {
                    out.entry(it.path.to_lowercase()).or_insert(it);
                    kept += 1;
                }
            }
        }
    }
}

/// Opens a file, folder or shortcut the way a double-click on the desktop would, on its own
/// thread so a slow program start never freezes the boxes.
pub fn open_item(path: &str) {
    let mut path = path.to_string();
    // A game found by a store starts the way the store starts it.
    if crate::games::is_game_path(&path) {
        match crate::games::launch_target(&path) {
            Some(target) => path = target,
            None => {
                crate::storage::log_line(&format!("could not start {path}: the game is no longer listed"));
                return;
            }
        }
    }
    let started = std::thread::Builder::new().name("open-item".into()).spawn(move || {
        #[cfg(windows)]
        unsafe {
            use windows::core::{w, HSTRING, PCWSTR};
            use windows::Win32::Foundation::HWND;
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
            use windows::Win32::UI::Shell::ShellExecuteW;
            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
            // The program being started may come to the front (it would otherwise open behind).
            // ASFW_ANY on purpose: ShellExecute starts a program we cannot know the process id of
            // in advance (it may hand the file to an already-running one).
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            // The Recycle Bin (a shell item, no file) opens through its shell name.
            let file = if is_virtual(&path) { HSTRING::from(format!("shell:{path}")) } else { HSTRING::from(path.as_str()) };
            let dir = if is_virtual(&path) || crate::settings_links::is_setting(&path) || path.contains("://") || path.starts_with("shell:") { HSTRING::new() } else { Path::new(&path).parent().map(|p| HSTRING::from(p.as_os_str())).unwrap_or_default() };
            let r = ShellExecuteW(
                HWND::default(),
                w!("open"),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR(dir.as_ptr()),
                SW_SHOWNORMAL,
            );
            if (r.0 as isize) <= 32 {
                crate::storage::log_line(&format!("could not open {path}"));
            }
            // Then make sure the boxes are under it, as it settles.
            RESTACK_ASKED.store(true, std::sync::atomic::Ordering::SeqCst);
            crate::runloop::wake_after(std::time::Duration::ZERO);
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
        }
    });
    if let Err(e) = started {
        crate::storage::log_line(&format!("could not start the open-item thread: {e}"));
    }
}

/// Opens the item's folder with the item selected. Uses Windows' own call (no process started by
/// name, any characters in the path work) on a helper thread, so a slow network folder never
/// freezes the boxes.
pub fn show_in_folder(path: &str) {
    #[cfg(windows)]
    {
        let path = path.to_string();
        let _ = std::thread::Builder::new().name("show-in-folder".into()).spawn(move || unsafe {
            use windows::core::HSTRING;
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
            use windows::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let mut pidl = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(path.as_str()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                let _ = SHOpenFolderAndSelectItems(pidl, None, 0);
                ILFree(Some(pidl));
            } else if let Some(dir) = std::path::Path::new(&path).parent() {
                open_folder(dir);
            }
            if init {
                CoUninitialize();
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

pub fn open_folder(path: &Path) {
    #[cfg(windows)]
    unsafe {
        // Windows' own "open" on the folder: no process started by name.
        use windows::core::{w, HSTRING, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let _ = ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

/// Windows' own desktop icon spacing (registry, in twips) converted to pixels and clamped to
/// 16..500, as the original does (function 0x1801be040). Default Windows value -1125 -> 75 px.
pub fn icon_spacing() -> (f32, f32) {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let key = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey("Control Panel\\Desktop\\WindowMetrics");
        let read = |name: &str| -> f32 {
            key.as_ref()
                .ok()
                .and_then(|k| k.get_value::<String, _>(name).ok())
                .and_then(|s| s.trim().parse::<i32>().ok())
                .map(|twips| (-twips / 15).clamp(16, 500) as f32)
                .unwrap_or(75.0)
        };
        (read("IconSpacing"), read("IconVerticalSpacing"))
    }
    #[cfg(not(windows))]
    {
        (75.0, 75.0)
    }
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_NAME: &str = "DesktopShepherd";

pub fn set_start_with_windows(on: bool) {
    // The Store edition starts through its package's startup task (the Run entry would be ignored).
    if crate::store::is_packaged() {
        crate::store::set_startup_task(on);
        return;
    }
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
        let Ok(key) = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) else {
            return;
        };
        // The entry from when the program was called DeskBoxes.
        let _ = key.delete_value("DeskBoxes");
        // A logon task starts the program right at logon; Windows holds Run entries back
        // (measured on one PC: 45 s after logon). The Run entry stays as a fallback: whichever
        // starts second finds the single-instance mutex taken and leaves.
        set_logon_task(on);
        if on {
            if let Ok(exe) = std::env::current_exe() {
                // "--boot" makes the start wait longer for the desktop, as the original does.
                let _ = key.set_value(RUN_NAME, &format!("\"{}\" --boot", exe.display()));
            }
        } else {
            let _ = key.delete_value(RUN_NAME);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = on;
    }
}

/// Creates (or removes) the scheduled task "DesktopShepherd" that starts the program at this
/// person's logon, through Windows' own `schtasks.exe`. Needs no admin rights because the trigger
/// names this user. Any failure is ignored (the Run entry still starts the program).
#[cfg(windows)]
fn set_logon_task(on: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const TASK: &str = "DesktopShepherd";
    let sys32 = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows")).join("System32");
    let schtasks = sys32.join("schtasks.exe");
    let run = |args: &[&std::ffi::OsStr]| {
        std::process::Command::new(&schtasks).args(args).creation_flags(CREATE_NO_WINDOW).output().map(|o| o.status.success()).unwrap_or(false)
    };
    if !on {
        let _ = run(&["/Delete".as_ref(), "/TN".as_ref(), TASK.as_ref(), "/F".as_ref()]);
        return;
    }
    let (Ok(exe), Ok(user)) = (std::env::current_exe(), std::env::var("USERNAME")) else { return };
    let user = match std::env::var("USERDOMAIN") {
        Ok(d) if !d.is_empty() => format!("{d}\\{user}"),
        _ => user,
    };
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{u}</UserId></LogonTrigger></Triggers>\r\n\
<Principals><Principal id=\"Author\"><UserId>{u}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\r\n\
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><StartWhenAvailable>true</StartWhenAvailable><Priority>4</Priority></Settings>\r\n\
<Actions Context=\"Author\"><Exec><Command>{c}</Command><Arguments>--boot</Arguments></Exec></Actions>\r\n</Task>\r\n",
        u = esc(&user),
        c = esc(&exe.display().to_string()),
    );
    // schtasks wants the file as UTF-16 with a byte-order mark when the header says UTF-16.
    let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
    for unit in xml.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let path = std::env::temp_dir().join("DesktopShepherd-logon-task.xml");
    if std::fs::write(&path, bytes).is_err() {
        return;
    }
    let ok = run(&["/Create".as_ref(), "/TN".as_ref(), TASK.as_ref(), "/XML".as_ref(), path.as_os_str(), "/F".as_ref()]);
    let _ = std::fs::remove_file(&path);
    if !ok {
        crate::storage::log_line("start with Windows: could not create the logon task (the Run entry is used)");
    }
}

#[cfg(not(windows))]
fn set_logon_task(_on: bool) {}

/// For the uninstaller.
pub fn remove_logon_task() {
    set_logon_task(false);
}

/// Returns false when another copy is already running.
pub fn claim_single_instance() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::core::w;
        use windows::Win32::Foundation::{GetLastError, BOOL, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;
        match CreateMutexW(None, BOOL(0), w!("Local\\DesktopShepherd.SingleInstance")) {
            Ok(h) => {
                let exists = GetLastError() == ERROR_ALREADY_EXISTS;
                // Keep the handle for the whole run (it closes when the process ends).
                let _ = h;
                !exists
            }
            Err(_) => true,
        }
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub fn set_low_priority(on: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
        };
        let _ = SetPriorityClass(
            GetCurrentProcess(),
            if on { BELOW_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS },
        );
    }
    #[cfg(not(windows))]
    {
        let _ = on;
    }
}

/// Listens for a polite "please quit" request (scripts\stop.ps1 sets the named event
/// `Local\DesktopShepherd.Quit`) and calls `on_quit` once when it arrives. The helper thread sleeps
/// inside Windows until then, so it costs no CPU. Call once, from the worker.
pub fn watch_quit_signal(on_quit: impl Fn() + Send + 'static) {
    #[cfg(windows)]
    unsafe {
        use windows::core::w;
        use windows::Win32::Foundation::{BOOL, HANDLE};
        use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject, INFINITE};
        // Manual-reset event, not signalled at the start.
        let ev = match CreateEventW(None, BOOL(1), BOOL(0), w!("Local\\DesktopShepherd.Quit")) {
            Ok(h) => h,
            Err(e) => {
                storage_log(&format!("quit signal: could not create event: {e}"));
                return;
            }
        };
        // Clear any request left over from before this start.
        let _ = ResetEvent(ev);
        // Raw handles are not Send; pass the number and rebuild it in the thread.
        // The handle is kept open for the whole run on purpose.
        let raw = ev.0 as isize;
        let spawned = std::thread::Builder::new().name("quit-signal".into()).spawn(move || {
            let h = HANDLE(raw as *mut _);
            if WaitForSingleObject(h, INFINITE).0 == 0 {
                storage_log("quit signal received");
                on_quit();
            }
        });
        if let Err(e) = spawned {
            storage_log(&format!("quit signal: could not start thread: {e}"));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = on_quit;
    }
}

/// The main monitor's size in screen points (pixels divided by the display scale).
pub fn primary_screen_points() -> [f32; 2] {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::GetDpiForSystem;
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        let scale = (GetDpiForSystem().max(96) as f32) / 96.0;
        let w = GetSystemMetrics(SM_CXSCREEN).max(800) as f32;
        let h = GetSystemMetrics(SM_CYSCREEN).max(600) as f32;
        // The window system made this process DPI-aware, so metrics are real pixels.
        [w / scale, h / scale]
    }
    #[cfg(not(windows))]
    {
        [1920.0, 1080.0]
    }
}

/// The usable area (without the taskbar) of the monitor under a point, in screen points.
pub fn work_area_at(p: egui::Pos2, ppp: f32) -> egui::Rect {
    use egui::{Pos2, Rect};
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
        let hm = MonitorFromPoint(POINT { x: (p.x * ppp) as i32, y: (p.y * ppp) as i32 }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(hm, &mut mi).as_bool() {
            let w = mi.rcWork;
            return Rect::from_min_max(
                Pos2::new(w.left as f32 / ppp, w.top as f32 / ppp),
                Pos2::new(w.right as f32 / ppp, w.bottom as f32 / ppp),
            );
        }
    }
    let [w, h] = primary_screen_points();
    Rect::from_min_max(Pos2::ZERO, Pos2::new(w, h - 48.0))
}

/// Prepares a box window so it behaves like part of the desktop: clicking it does not activate
/// it, so Windows never brings it in front of your apps (WM_MOUSEACTIVATE -> MA_NOACTIVATE).
/// Boxes that need typing (widgets) may still take focus; send_to_bottom puts any box back
/// when it loses focus. Nothing here fights Explorer: there is no hook in Explorer and no
/// repeated z-order forcing (an earlier version forced every move to the bottom, which could
/// clash with Explorer keeping its own desktop at the bottom). Returns the window handle.
pub fn prepare_box(handle: isize, no_activate: bool) -> Option<isize> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;

        // Window activation and z-order rules live in host.rs (WM_MOUSEACTIVATE, WM_WINDOWPOSCHANGING,
        // WM_ACTIVATE); the host's `no_activate` look option carries what `no_activate` says here.
        let _ = no_activate;

        // The handle the box host created (never looked up by title: another program's window
        // could carry the same title).
        let hwnd = HWND(handle as *mut _);
        if hwnd.0.is_null() {
            return None;
        }
        register_box(hwnd.0 as isize);
        send_to_bottom(hwnd.0 as isize);
        Some(hwnd.0 as isize)
    }
    #[cfg(not(windows))]
    {
        let _ = (handle, no_activate);
        Some(0)
    }
}

/// One display: its Windows device name (e.g. \\.\DISPLAY2), whether it is the main one, and
/// its area in screen points.
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub primary: bool,
    pub rect: egui::Rect,
}

/// All displays, ordered by role: the main monitor first, then the others left to right
/// (then top to bottom). Index = role (0 main, 1 second, ...).
pub fn monitors() -> Vec<Monitor> {
    use egui::{Pos2, Rect};
    let mut out: Vec<Monitor> = Vec::new();
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
        use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
        use windows::Win32::UI::HiDpi::GetDpiForSystem;
        unsafe extern "system" fn cb(hm: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
            let list = &mut *(lp.0 as *mut Vec<(String, bool, RECT)>);
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hm, &mut mi as *mut _ as *mut MONITORINFO).as_bool() {
                let len = mi.szDevice.iter().position(|c| *c == 0).unwrap_or(mi.szDevice.len());
                let name = String::from_utf16_lossy(&mi.szDevice[..len]);
                list.push((name, mi.monitorInfo.dwFlags & 1 != 0, mi.monitorInfo.rcMonitor));
            }
            BOOL(1)
        }
        let mut raw: Vec<(String, bool, RECT)> = Vec::new();
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(cb), LPARAM(&mut raw as *mut _ as isize));
        let scale = (GetDpiForSystem().max(96) as f32) / 96.0;
        for (name, primary, r) in raw {
            out.push(Monitor {
                name,
                primary,
                rect: Rect::from_min_max(
                    Pos2::new(r.left as f32 / scale, r.top as f32 / scale),
                    Pos2::new(r.right as f32 / scale, r.bottom as f32 / scale),
                ),
            });
        }
    }
    if out.is_empty() {
        let [w, h] = primary_screen_points();
        out.push(Monitor { name: "main".into(), primary: true, rect: Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(w, h)) });
    }
    out.sort_by(|a, b| {
        (!a.primary, a.rect.min.x as i64, a.rect.min.y as i64).cmp(&(!b.primary, b.rect.min.x as i64, b.rect.min.y as i64))
    });
    out
}

/// Windows' display scale for this computer (1.0 = 100 %, 1.25 = 125 %).
pub fn system_scale() -> f32 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::GetDpiForSystem;
        (GetDpiForSystem().max(96) as f32) / 96.0
    }
    #[cfg(not(windows))]
    {
        1.0
    }
}

/// The mouse position on screen, in points.
pub fn cursor_points(ppp: f32) -> Option<egui::Pos2> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut p = POINT::default();
        GetCursorPos(&mut p).ok()?;
        Some(egui::Pos2::new(p.x as f32 / ppp, p.y as f32 / ppp))
    }
    #[cfg(not(windows))]
    {
        let _ = ppp;
        None
    }
}

/// Every box window, so they can follow the desktop when "Show desktop" (Win+D) lifts it.
static BOX_HWNDS: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

pub fn register_box(hwnd: isize) {
    if let Ok(mut v) = BOX_HWNDS.lock() {
        if !v.contains(&hwnd) {
            v.push(hwnd);
        }
    }
}

pub fn unregister_box(hwnd: isize) {
    if let Ok(mut v) = BOX_HWNDS.lock() {
        v.retain(|h| *h != hwnd);
    }
}

/// The top-level window that shows the desktop (Progman, or the WorkerW holding the icons).
#[cfg(windows)]
fn desktop_window() -> Option<windows::Win32::Foundation::HWND> {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetAncestor, GA_ROOT};
    unsafe {
        if let Some(lv) = icons_view::list_view() {
            let root = GetAncestor(lv, GA_ROOT);
            if !root.0.is_null() {
                return Some(root);
            }
        }
        FindWindowW(w!("Progman"), None).ok().filter(|h| !h.0.is_null())
    }
}

/// Quick Reveal is on: boxes are kept above the other windows (every restack goes there instead
/// of just above the desktop, so nothing else has to know about it).
static REVEAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Another program's window came to the front since the last call (the desktop itself doesn't count:
/// a click on an icon gives the desktop the focus). Quick Reveal ends on it.
static OTHER_FOREGROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn take_other_foreground() -> bool {
    OTHER_FOREGROUND.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// Quick Reveal on or off for these boxes (their window handles). On: the boxes (and their
/// shadows) go above every window, without taking the focus. Off: they go back just above the
/// desktop. Only posts asynchronous window moves, never waits on anyone.
pub fn set_boxes_on_top(hwnds: &[isize], on: bool) {
    REVEAL.store(on, std::sync::atomic::Ordering::SeqCst);
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_NOTOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};
        for h in hwnds {
            if !on {
                // Not topmost first (the shadow too), then back into place just above the desktop.
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                let _ = SetWindowPos(HWND(*h as *mut _), HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                if let Some(sh) = crate::shadow::window_of(*h) {
                    let _ = SetWindowPos(HWND(sh as *mut _), HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                }
            }
            send_to_bottom(*h);
        }
    }
    #[cfg(not(windows))]
    let _ = hwnds;
}

/// One request to put a box behind all windows but just above the desktop (asynchronous:
/// never waits on anyone). Normally the desktop is at the very bottom, so this is "behind
/// every app"; after Win+D the desktop sits on top, and the boxes go on top with it. Windows
/// of this program above the desktop are skipped when choosing the spot.
pub fn send_to_bottom(hwnd: isize) {
    #[cfg(windows)]
    send_to_bottom_with(desktop_window(), hwnd);
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

/// Like `send_to_bottom`, with the desktop window already known (the show-desktop guard looks
/// it up once per round instead of once per box).
#[cfg(windows)]
fn send_to_bottom_with(desk: Option<windows::Win32::Foundation::HWND>, hwnd: isize) {
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindow, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, SetWindowPos, GWL_EXSTYLE, GW_HWNDPREV, HWND_BOTTOM, HWND_TOP, WS_EX_TOPMOST,
            SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };
        probe(|| format!("box window {hwnd:#x} put just above the desktop (send_to_bottom)"));
        let me = GetCurrentProcessId();
        let after = match desk {
            _ if REVEAL.load(std::sync::atomic::Ordering::SeqCst) => windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST,
            None => HWND_BOTTOM,
            Some(desk) => {
                // The nearest visible window above the desktop that isn't ours: the box goes just below it.
                let mut w = GetWindow(desk, GW_HWNDPREV).unwrap_or_default();
                let mut guard = 0;
                while !w.0.is_null() && guard < 4096 {
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(w, Some(&mut pid));
                    // Skip our own windows and always-on-top ones (the taskbar...): going below a
                    // topmost window could make a box topmost too. Hidden windows are skipped as well:
                    // programs leave them anywhere, also between two boxes, and a box put under one
                    // ended up behind the boxes above it.
                    let topmost = (GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
                    if pid != me && !topmost && IsWindowVisible(w).as_bool() {
                        break;
                    }
                    w = GetWindow(w, GW_HWNDPREV).unwrap_or_default();
                    guard += 1;
                }
                if w.0.is_null() { HWND_TOP } else { w }
            }
        };
        let _ = SetWindowPos(
            HWND(hwnd as *mut _),
            after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
        crate::shadow::restack(hwnd);
    }
}

/// A window showed up, came to the front or was restored: the app should look (soon, once for a
/// burst of events) whether a box now lies in front of a program. Posted by the window-event
/// callbacks, taken by the app.
static STACK_CHECK_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Asks for a look at the window stack in about a quarter of a second (a window needs a moment to
/// settle). Many events in a row make one look.
pub fn ask_stack_check() {
    if !STACK_CHECK_ASKED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        crate::runloop::wake_after(std::time::Duration::from_millis(250));
    }
}

pub fn take_stack_check() -> bool {
    STACK_CHECK_ASKED.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// Test-copy diagnostics: what the boxes do in the seconds after a window event (a window shows, comes
/// forward, is restored). Lines go to the log with the time since the first event of the burst, so a
/// flicker can be matched with what caused it. Costs nothing when no window event happened lately.
static WINDOW_BURST: std::sync::Mutex<Option<(std::time::Instant, std::time::Instant, &'static str, u32)>> = std::sync::Mutex::new(None);

/// A window event arrived (called from the window-notice callbacks). Events less than 0.4 s apart are one burst.
pub fn note_window_event(kind: &'static str) {
    let now = std::time::Instant::now();
    let Ok(mut b) = WINDOW_BURST.lock() else { return };
    match *b {
        Some((start, last, k, lines)) if now.duration_since(last) < std::time::Duration::from_millis(400) => {
            *b = Some((start, now, k, lines));
        }
        _ => {
            *b = Some((now, now, kind, 0));
            drop(b);
            crate::storage::log_line(&format!("probe: window event ({kind})"));
        }
    }
}

/// Logs `what` when it happens within 3 s of a window event (at most 60 lines per burst).
pub fn probe(what: impl FnOnce() -> String) {
    let Ok(mut b) = WINDOW_BURST.lock() else { return };
    let Some((start, last, kind, lines)) = *b else { return };
    let ms = start.elapsed().as_millis();
    if ms > 3000 || lines >= 60 {
        return;
    }
    *b = Some((start, last, kind, lines + 1));
    drop(b);
    crate::storage::log_line(&format!("probe: +{ms} ms after {kind}: {}", what()));
}

/// One window in the stack, for `box_over_app`: one of our visible boxes, another program's ordinary
/// visible window (not always-on-top), or anything else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Box,
    App,
    Other,
}

/// True when, in a window stack listed from the front down to the desktop, some box is in front of
/// a program's window. Boxes belong behind every program, so that is the wrong way round.
pub fn box_over_app(top_down: &[Layer]) -> bool {
    let first_box = top_down.iter().position(|l| *l == Layer::Box);
    first_box.is_some_and(|i| top_down[i..].contains(&Layer::App))
}

/// Looks at the real window stack (read-only): is a box in front of a program's window? This
/// happens when a slow program opens its window long after it was started: Windows puts a window
/// that may not take the focus right above the desktop, and so under every box. Never waits on
/// anyone.
pub fn boxes_over_app_window() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetTopWindow, GetWindow, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_HWNDNEXT, WS_EX_TOPMOST};
        use windows::Win32::UI::WindowsAndMessaging::IsIconic;
        // Quick Reveal puts the boxes in front on purpose.
        if REVEAL.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        let me = GetCurrentProcessId();
        let desk = desktop_window();
        let mut stack: Vec<Layer> = Vec::new();
        let mut w = GetTopWindow(None).unwrap_or_default();
        let mut guard = 0;
        while !w.0.is_null() && guard < 4096 {
            if Some(w) == desk {
                break;
            }
            let visible = IsWindowVisible(w).as_bool();
            let mut pid = 0u32;
            GetWindowThreadProcessId(w, Some(&mut pid));
            // (A minimized window is not on screen: boxes in front of it are right.)
            let layer = if !visible || IsIconic(w).as_bool() {
                Layer::Other
            } else if pid == me {
                let mut class = [0u16; 64];
                let n = GetClassNameW(w, &mut class).max(0) as usize;
                if String::from_utf16_lossy(&class[..n]) == "DesktopShepherdBox" { Layer::Box } else { Layer::Other }
            } else if (GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0 {
                Layer::Other
            } else {
                Layer::App
            };
            stack.push(layer);
            w = GetWindow(w, GW_HWNDNEXT).unwrap_or_default();
            guard += 1;
        }
        return box_over_app(&stack);
    }
    #[cfg(not(windows))]
    false
}

/// `boxes` sorted by their place in the window stack, the one lowest down first. Putting boxes back
/// "just above the desktop" in this order keeps the boxes in the same order among themselves (the one
/// last put back ends up in front), so a box the person brought forward stays in front.
pub fn bottom_first(boxes: &[isize]) -> Vec<isize> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetTopWindow, GetWindow, GW_HWNDNEXT};
        let mut pos: std::collections::HashMap<isize, usize> = std::collections::HashMap::new();
        let mut w = GetTopWindow(None).unwrap_or_default();
        let mut i = 0usize;
        while !w.0.is_null() && i < 8192 {
            if boxes.contains(&(w.0 as isize)) {
                pos.insert(w.0 as isize, i);
            }
            w = GetWindow(w, GW_HWNDNEXT).unwrap_or_default();
            i += 1;
        }
        let mut v = boxes.to_vec();
        // A larger index is lower down; boxes not found keep their place at the end of the list (front).
        v.sort_by_key(|h| std::cmp::Reverse(pos.get(h).copied().unwrap_or(0)));
        return v;
    }
    #[cfg(not(windows))]
    boxes.to_vec()
}

/// The box about to be carried goes to the front of the boxes and no further: just above the
/// front-most other box, so still behind whatever is in front of that one. `send_to_bottom` is
/// not enough for this: hidden windows of other programs can sit between the boxes, and it then
/// puts the box under the ones above them.
pub fn raise_above_boxes(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClassNameW, GetTopWindow, GetWindow, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, SetWindowPos, GWL_EXSTYLE, GW_HWNDNEXT, GW_HWNDPREV,
            HWND_TOP, HWND_TOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_TOPMOST,
        };
        probe(|| format!("box window {hwnd:#x} raised above the other boxes"));
        let me = GetCurrentProcessId();
        let mut w = GetTopWindow(None).unwrap_or_default();
        let mut guard = 0;
        while !w.0.is_null() && guard < 4096 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid == me && w.0 as isize != hwnd && IsWindowVisible(w).as_bool() {
                let mut class = [0u16; 64];
                let n = GetClassNameW(w, &mut class).max(0) as usize;
                if String::from_utf16_lossy(&class[..n]) == "DesktopShepherdBox" {
                    break;
                }
            }
            w = GetWindow(w, GW_HWNDNEXT).unwrap_or_default();
            guard += 1;
        }
        if w.0.is_null() {
            // No other box in the stack: the usual place (just above the desktop).
            send_to_bottom(hwnd);
            return;
        }
        let mut above = GetWindow(w, GW_HWNDPREV).unwrap_or_default();
        // The box itself may sit right above the front box (or above everything, after it was
        // activated): look past it.
        if above.0 as isize == hwnd {
            above = GetWindow(above, GW_HWNDPREV).unwrap_or_default();
        }
        let after = if REVEAL.load(std::sync::atomic::Ordering::SeqCst) {
            HWND_TOPMOST
        } else if above.0.is_null() || (GetWindowLongW(above, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0 {
            // Only always-on-top windows are above the front box.
            HWND_TOP
        } else {
            above
        };
        let _ = SetWindowPos(HWND(hwnd as *mut _), after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        crate::shadow::restack(hwnd);
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

/// True when the mouse is over another program's window (not the desktop, not one of ours):
/// an icon dragged out of a box there is handed to that program (`droptarget::drag_out`).
/// Click-through windows (our flying icon, shadows) are skipped by Windows itself.
pub fn other_program_under_cursor() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetClassNameW, GetCursorPos, GetWindowThreadProcessId, WindowFromPoint, GA_ROOT};
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_err() {
            return false;
        }
        let h = WindowFromPoint(p);
        if h.0.is_null() {
            return false;
        }
        let root = GetAncestor(h, GA_ROOT);
        let root = if root.0.is_null() { h } else { root };
        let mut pid = 0u32;
        GetWindowThreadProcessId(root, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }
        let mut buf = [0u16; 32];
        let n = GetClassNameW(root, &mut buf);
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        class != "Progman" && class != "WorkerW"
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// True when the window in front is the desktop (Progman / WorkerW), e.g. right after a click on
/// an empty part of the desktop. Only then may the app borrow the letter keys (see runloop.rs).
pub fn foreground_is_desktop() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetClassNameW, GetForegroundWindow, GA_ROOT};
        let class_of = |h: windows::Win32::Foundation::HWND| {
            let mut buf = [0u16; 32];
            let n = GetClassNameW(h, &mut buf);
            String::from_utf16_lossy(&buf[..n.max(0) as usize])
        };
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let c = class_of(fg);
        let root = class_of(GetAncestor(fg, GA_ROOT));
        c == "Progman" || c == "WorkerW" || root == "Progman" || root == "WorkerW"
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Watches which window comes to the front (an ordinary notification from Windows, nothing is
/// put inside Explorer). When the desktop comes forward ("Show desktop", Win+D, or a click on
/// it), every box is placed just above it so the boxes stay visible. Call once from the UI
/// thread (the notifications arrive through its message loop).
pub fn watch_show_desktop() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClassNameW, IsWindow, IsWindowVisible, EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
        };
        static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        unsafe extern "system" fn cb(_h: HWINEVENTHOOK, _ev: u32, hwnd: HWND, _o: i32, _c: i32, _t: u32, _ms: u32) {
            // Any window came to the front: the app re-checks whether the desktop has the focus.
            note_window_event("foreground");
            request_fullscreen_check();
            crate::runloop::wake_after(std::time::Duration::ZERO);
            if let Ok(mut t) = FG_CHANGED_AT.lock() {
                *t = Some(std::time::Instant::now());
            }
            let mut buf = [0u16; 32];
            let n = GetClassNameW(hwnd, &mut buf);
            let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            if class != "Progman" && class != "WorkerW" {
                OTHER_FOREGROUND.store(true, std::sync::atomic::Ordering::SeqCst);
                ask_stack_check();
                return;
            }
            let boxes: Vec<isize> = match BOX_HWNDS.lock() {
                Ok(mut v) => {
                    v.retain(|h| IsWindow(HWND(*h as *mut _)).as_bool());
                    v.clone()
                }
                Err(_) => return,
            };
            // Move the boxes only when one lies below the desktop already. A plain click on the desktop (or
            // on a box, which hands the focus to the desktop) lifts nothing: re-stacking every box and
            // shadow then only made them flash where they overlap. "Show desktop" lifts the desktop a moment
            // later, which the guard thread below catches.
            let desk = desktop_window();
            let need = desk.map_or(true, |d| boxes.iter().any(|h| IsWindowVisible(HWND(*h as *mut _)).as_bool() && box_below_desktop(d, *h)));
            probe(|| format!("the desktop came forward: boxes below it: {}", if need { "yes, re-stacking" } else { "no, left alone" }));
            if need {
                for h in &bottom_first(&boxes) {
                    send_to_bottom(*h);
                }
            }
            // Show desktop lifts the desktop 70-100 ms after it takes the focus (measured with
            // tools\measure_show_desktop_gap.ps1). The guard thread watches closely for a moment
            // and puts the boxes back the instant the desktop covers them.
            if let Some(tx) = GUARD.get() {
                if let Ok(tx) = tx.lock() {
                    let _ = tx.send(());
                }
            }
        }
        // One long-lived guard thread, asleep (no CPU) until the desktop comes forward.
        {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let _ = GUARD.set(std::sync::Mutex::new(tx));
            let _ = std::thread::Builder::new().name("show-desktop-guard".into()).spawn(move || {
                use std::time::{Duration, Instant};
                while rx.recv().is_ok() {
                    let mut start = Instant::now();
                    let mut until = start + Duration::from_millis(GUARD_WINDOW_MS);
                    // Since when the boxes have been seen above the desktop without help.
                    let mut fine_since: Option<Instant> = None;
                    let mut desk = desktop_window();
                    while Instant::now() < until {
                        // Another desktop click meanwhile: keep watching a little longer.
                        while rx.try_recv().is_ok() {
                            start = Instant::now();
                            until = start + Duration::from_millis(GUARD_WINDOW_MS);
                            fine_since = None;
                        }
                        // The desktop window is looked up once per round (again only if it vanished).
                        if desk.map(|d| !IsWindow(d).as_bool()).unwrap_or(true) {
                            desk = desktop_window();
                        }
                        let boxes: Vec<isize> = BOX_HWNDS.lock().map(|v| v.clone()).unwrap_or_default();
                        let covered = match (desk, boxes.first()) {
                            (Some(d), Some(h)) => box_below_desktop(d, *h),
                            _ => false,
                        };
                        if covered {
                            for h in &bottom_first(&boxes) {
                                send_to_bottom_with(desk, *h);
                            }
                            fine_since = None;
                        } else {
                            // Explorer lifts the desktop 30-100 ms after it takes focus: once at least
                            // 400 ms have passed and the boxes stayed up for 300 ms, stop early.
                            let now = Instant::now();
                            let since = *fine_since.get_or_insert(now);
                            if now - start >= Duration::from_millis(400) && now - since >= Duration::from_millis(300) {
                                break;
                            }
                        }
                        std::thread::sleep(Duration::from_millis(8));
                    }
                }
            });
        }
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(cb),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        storage_log(&format!("show-desktop watch: {:?}", hook.0));

        // When the desktop already has the focus (e.g. right after a click on it), Win+D lifts it
        // without any change of focused window, so the notice above never comes. Explorer then
        // only moves the keyboard focus to the desktop's icon list: watch for that too.
        unsafe extern "system" fn focus_cb(_h: HWINEVENTHOOK, _ev: u32, hwnd: HWND, _o: i32, _c: i32, _t: u32, _ms: u32) {
            use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GA_ROOT};
            let class_of = |h: HWND| {
                let mut buf = [0u16; 32];
                let n = GetClassNameW(h, &mut buf);
                String::from_utf16_lossy(&buf[..n.max(0) as usize])
            };
            let class = class_of(hwnd);
            if class != "SysListView32" && class != "SHELLDLL_DefView" {
                return;
            }
            let root = class_of(GetAncestor(hwnd, GA_ROOT));
            if root != "Progman" && root != "WorkerW" {
                return; // a list view in some other program
            }
            if let Some(tx) = GUARD.get() {
                if let Ok(tx) = tx.lock() {
                    let _ = tx.send(());
                }
            }
        }
        let focus_hook = SetWinEventHook(
            windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_FOCUS,
            windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_FOCUS,
            None,
            Some(focus_cb),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        storage_log(&format!("show-desktop focus watch: {:?}", focus_hook.0));

        // A window minimized or restored: the monitor it covered may be free (or covered) again.
        unsafe extern "system" fn minimize_cb(_h: HWINEVENTHOOK, _ev: u32, _hwnd: HWND, _o: i32, _c: i32, _t: u32, _ms: u32) {
            note_window_event("minimize/restore");
            request_fullscreen_check();
            ask_stack_check(); // a restored window may come back under the boxes
        }
        let min_hook = SetWinEventHook(
            windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MINIMIZESTART,
            windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MINIMIZEEND,
            None,
            Some(minimize_cb),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        storage_log(&format!("minimize watch: {:?}", min_hook.0));

        // A program's window appears (also one that is not given the focus, which Windows then puts
        // right above the desktop, under the boxes: no foreground notice comes for it). Only windows
        // at the top level count; the callback does nothing else than note that the app should look.
        unsafe extern "system" fn show_cb(_h: HWINEVENTHOOK, _ev: u32, hwnd: HWND, id_object: i32, id_child: i32, _t: u32, _ms: u32) {
            use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetDesktopWindow, GA_PARENT};
            if id_object != 0 || id_child != 0 || hwnd.0.is_null() {
                return; // OBJID_WINDOW only: not a child control or an accessible part
            }
            if GetAncestor(hwnd, GA_PARENT) == GetDesktopWindow() {
                note_window_event("window shown");
                ask_stack_check();
            }
        }
        let show_hook = SetWinEventHook(
            windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_SHOW,
            windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_SHOW,
            None,
            Some(show_cb),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        storage_log(&format!("window-show watch: {:?}", show_hook.0));

        // A window moved or resized by the person: while the drag lasts the windows are looked at
        // often (a box it uncovers shows up to date at once), and once more when it ends.
        unsafe extern "system" fn move_cb(_h: HWINEVENTHOOK, ev: u32, _hwnd: HWND, _o: i32, _c: i32, _t: u32, _ms: u32) {
            let start = ev == windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MOVESIZESTART;
            if let Ok(mut d) = WINDOW_DRAG.lock() {
                *d = start.then(std::time::Instant::now);
            }
            request_fullscreen_check();
        }
        let move_hook = SetWinEventHook(
            windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MOVESIZESTART,
            windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MOVESIZEEND,
            None,
            Some(move_cb),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        storage_log(&format!("move watch: {:?}", move_hook.0));
        // Look once at the start too (windows may already cover boxes).
        request_fullscreen_check();
    }
}

/// Wakes the show-desktop guard thread.
#[cfg(windows)]
static GUARD: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<()>>> = std::sync::OnceLock::new();
/// How long the guard watches after the desktop comes forward.
#[cfg(windows)]
const GUARD_WINDOW_MS: u64 = 1000;

/// True when the box window sits below the desktop window in the stack (so it is covered).
/// Only reads the window list; never sends anything to Explorer.
#[cfg(windows)]
fn box_below_desktop(desk: windows::Win32::Foundation::HWND, hwnd: isize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDPREV};
    unsafe {
        let mut w = GetWindow(HWND(hwnd as *mut _), GW_HWNDPREV).unwrap_or_default();
        let mut guard = 0;
        while !w.0.is_null() && guard < 8192 {
            if w == desk {
                return true;
            }
            w = GetWindow(w, GW_HWNDPREV).unwrap_or_default();
            guard += 1;
        }
    }
    false
}

#[cfg(windows)]
fn storage_log(msg: &str) {
    crate::storage::log_line(msg);
}

/// Where a box's drawing area really is on screen right now (points). Asked from Windows
/// directly so the glass wallpaper stays lined up while the box is being dragged.
pub fn client_rect_points(hwnd: isize, ppp: f32) -> Option<egui::Rect> {
    use egui::{Pos2, Rect};
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{HWND, POINT, RECT};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
        let h = HWND(hwnd as *mut _);
        let mut r = RECT::default();
        GetClientRect(h, &mut r).ok()?;
        let mut p = POINT { x: 0, y: 0 };
        if !ClientToScreen(h, &mut p).as_bool() {
            return None;
        }
        return Some(Rect::from_min_size(
            Pos2::new(p.x as f32 / ppp, p.y as f32 / ppp),
            egui::Vec2::new((r.right - r.left) as f32 / ppp, (r.bottom - r.top) as f32 / ppp),
        ));
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, ppp);
        None
    }
}
/// Whether Explorer's desktop is up (Progman/WorkerW holding SHELLDLL_DefView).
pub fn desktop_ready() -> bool {
    #[cfg(windows)]
    {
        icons_view::list_view().is_some()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Waits for the desktop like the original (0x1802b00a0): up to `tries` checks 50 ms apart —
/// 120 tries (6 s) normally, 600 (30 s) when started with Windows (0x18019f600 / 0x18018c1b0).
pub fn wait_for_desktop(tries: u32) {
    for _ in 0..tries {
        if desktop_ready() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Shows the system desktop icons unconditionally (used by the supervisor after repeated
/// crashes, when the app had been set to hide them).
pub fn force_show_desktop_icons() {
    set_icons_window(true);
}

/// If we hid the system icons and Explorer restarted (it shows them again), hide them again.
pub fn reapply_icon_hiding() {
    if WE_HID_ICONS.load(std::sync::atomic::Ordering::SeqCst) {
        set_icons_window(false);
    }
}

/// Asks Windows 11 to round a window's corners natively (radius 0 = square, ≤4 = small) and
/// to skip its own border, since boxes draw theirs. Harmless on Windows 10 (ignored).
pub fn round_window(handle: isize, radius: f32) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
            DWMWCP_ROUNDSMALL,
        };
        let hwnd = HWND(handle as *mut _);
        if hwnd.0.is_null() {
            return false;
        }
        let pref = if radius < 1.0 {
            DWMWCP_DONOTROUND
        } else if radius <= 4.0 {
            DWMWCP_ROUNDSMALL
        } else {
            DWMWCP_ROUND
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of_val(&pref) as u32,
        );
        let none: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &none as *const _ as *const _, 4);
        true
    }
    #[cfg(not(windows))]
    {
        let _ = (title, radius);
        true
    }
}

/// The whole desktop across all monitors, in pixels: x, y, width, height.
pub fn virtual_screen() -> [f32; 4] {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        };
        [
            GetSystemMetrics(SM_XVIRTUALSCREEN) as f32,
            GetSystemMetrics(SM_YVIRTUALSCREEN) as f32,
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(640) as f32,
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(480) as f32,
        ]
    }
    #[cfg(not(windows))]
    {
        [0.0, 0.0, 1920.0, 1080.0]
    }
}

// ---- Hiding Windows' own desktop icons ---------------------------------------------------
// The icons live in a list view (SysListView32) inside SHELLDLL_DefView, whose parent is
// Progman or one of the WorkerW windows (same lookup as the original, function 0x1802b01f0).

#[cfg(windows)]
mod icons_view {
    use windows::core::w;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowExW, FindWindowW};

    unsafe extern "system" fn find_worker(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if let Ok(def) = FindWindowExW(hwnd, HWND::default(), w!("SHELLDLL_DefView"), None) {
            if !def.0.is_null() {
                *(lparam.0 as *mut HWND) = def;
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    pub fn list_view() -> Option<HWND> {
        unsafe {
            let mut def = HWND::default();
            if let Ok(progman) = FindWindowW(w!("Progman"), None) {
                if let Ok(d) = FindWindowExW(progman, HWND::default(), w!("SHELLDLL_DefView"), None) {
                    def = d;
                }
            }
            if def.0.is_null() {
                let _ = EnumWindows(Some(find_worker), LPARAM(&mut def as *mut HWND as isize));
            }
            if def.0.is_null() {
                return None;
            }
            FindWindowExW(def, HWND::default(), w!("SysListView32"), None).ok().filter(|h| !h.0.is_null())
        }
    }
}

static WE_HID_ICONS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Gives the desktop icons back, but only if this program hid them (so Windows' own
/// "Show desktop icons" choice is never overridden).
pub fn restore_desktop_icons() {
    if WE_HID_ICONS.swap(false, std::sync::atomic::Ordering::SeqCst) {
        set_icons_window(true);
    }
}

pub fn set_desktop_icons_visible(visible: bool) {
    if visible {
        restore_desktop_icons();
    } else {
        WE_HID_ICONS.store(true, std::sync::atomic::Ordering::SeqCst);
        set_icons_window(false);
    }
}

fn set_icons_window(visible: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, ShowWindowAsync, SW_HIDE, SW_SHOW};
        if let Some(h) = icons_view::list_view() {
            // Asynchronous: never waits for Explorer, even if it is busy.
            if IsWindowVisible(h).as_bool() != visible {
                let _ = ShowWindowAsync(h, if visible { SW_SHOW } else { SW_HIDE });
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = visible;
    }
}

/// A window's rectangle on screen, in pixels: left, top, right, bottom.
/// Whether the window is shown (not hidden, not on another page).
pub fn window_visible(hwnd: isize) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
        IsWindowVisible(HWND(hwnd as *mut _)).as_bool()
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

pub fn window_rect_px(hwnd: isize) -> Option<[i32; 4]> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
        let mut r = RECT::default();
        GetWindowRect(HWND(hwnd as *mut _), &mut r).ok()?;
        Some([r.left, r.top, r.right, r.bottom])
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

/// The usable area (without the taskbar) of every monitor, in pixels: left, top, right, bottom.
pub fn work_areas_px() -> Vec<[i32; 4]> {
    let mut out: Vec<[i32; 4]> = Vec::new();
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
        use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
        unsafe extern "system" fn cb(hm: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
            let list = &mut *(lp.0 as *mut Vec<[i32; 4]>);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(hm, &mut mi).as_bool() {
                let w = mi.rcWork;
                list.push([w.left, w.top, w.right, w.bottom]);
            }
            BOOL(1)
        }
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Windows' folder picker (modal; call on its own thread) with `title` (English text, translated here).
/// Returns the chosen folder's path.
pub fn pick_folder(title: &'static str) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let _ = dlg.SetTitle(&windows::core::HSTRING::from(crate::i18n::t(title)));
        dlg.Show(None).ok()?;
        let item = dlg.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
        path
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Windows' picker for what a new shortcut points to: a file (any kind) or, with `folder`, a
/// folder. Modal: call on its own thread. Returns the chosen path.
pub fn pick_shortcut_target(folder: bool) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(if folder { FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM } else { FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM });
        let _ = dlg.SetTitle(&windows::core::HSTRING::from(crate::i18n::t(if folder { "Choose the folder the shortcut opens" } else { "Choose the file the shortcut opens" })));
        dlg.Show(None).ok()?;
        let item = dlg.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
        path
    }
    #[cfg(not(windows))]
    {
        let _ = folder;
        None
    }
}

/// Shows (just above the desktop, without taking the focus) or hides a box window.
pub fn show_box_window(hwnd: isize, show: bool) {
    crate::shadow::set_visible(hwnd, show);
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_HIDE, SW_SHOWNOACTIVATE};
        let _ = ShowWindowAsync(HWND(hwnd as *mut _), if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
    if show {
        send_to_bottom(hwnd);
    }
}

/// A short name for a monitor setup: each display's name and size, e.g.
/// "DISPLAY1 2048x1152 + DISPLAY2 2048x1152". The same monitors give the same name.
pub fn setup_key(monitors: &[Monitor]) -> String {
    let mut parts: Vec<String> = monitors
        .iter()
        .map(|m| format!("{} {}x{}", m.name.trim_start_matches("\\\\.\\"), m.rect.width().round(), m.rect.height().round()))
        .collect();
    parts.sort();
    parts.join(" + ")
}

/// When another program's window last came to the front (see `watch_show_desktop`).
static FG_CHANGED_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// True for a second after a window came to the front. Windows settles the focus in steps
/// (Show desktop especially), so the app looks again a few times in that second.
pub fn foreground_changed_recently() -> bool {
    FG_CHANGED_AT.lock().ok().and_then(|t| *t).map(|t| t.elapsed() < std::time::Duration::from_secs(1)).unwrap_or(false)
}

/// A real full-screen app or game is in front (see `poll_fullscreen`).
static FULLSCREEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The monitor (left, top, right, bottom in pixels) that a full-screen or maximized window of
/// another program covers: boxes there are not drawn (nobody can see them).
static COVERED: std::sync::Mutex<Option<[i32; 4]>> = std::sync::Mutex::new(None);
/// Moments when the state is looked at again (a foreground change queues now, +0.5 s, +1.5 s).
static FS_DUE: std::sync::Mutex<Vec<std::time::Instant>> = std::sync::Mutex::new(Vec::new());

/// True while a real full-screen app or game is in front (cheap: reads a flag).
pub fn fullscreen_app_running() -> bool {
    FULLSCREEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// The monitor rectangle (pixels) covered by a full-screen or maximized window, if any.
pub fn covered_monitor() -> Option<[i32; 4]> {
    COVERED.lock().ok().and_then(|c| *c)
}

/// Queues a look now and twice more shortly after (games resize after they are activated).
/// Safe from any thread; no polling, the app is woken for each look.
pub fn request_fullscreen_check() {
    let now = std::time::Instant::now();
    if let Ok(mut d) = FS_DUE.lock() {
        // Games often switch to full screen a few seconds after they come forward: look again later too.
        d.extend([500u64, 1500, 3000, 6000].iter().map(|ms| now + std::time::Duration::from_millis(*ms)).chain([now]));
        if d.len() > 64 {
            d.sort();
            let cut = d.len() - 64;
            d.drain(..cut);
        }
    }
    crate::runloop::wake_after(std::time::Duration::ZERO);
}

/// Asks for a look at the state when one is due (otherwise does nothing). The look itself runs on a
/// helper thread (`look_worker`) that wakes the app when something changed; only when that thread
/// can't be started does it run here and return true if the flag, the covered monitor or the
/// windows changed. Call from the app's pass.
pub fn poll_fullscreen() -> bool {
    let now = std::time::Instant::now();
    let (due, next) = match FS_DUE.lock() {
        Ok(mut d) => {
            let before = d.len();
            d.retain(|t| *t > now);
            (d.len() != before, d.iter().min().copied())
        }
        Err(_) => return false,
    };
    if let Some(n) = next {
        crate::runloop::wake_after(n.saturating_duration_since(now));
    }
    if !due {
        return false;
    }
    // The look asks Windows about other programs' windows (the desktop window manager, the shell). If
    // the system stalls (a graphics or window-manager hang that freezes other programs too), that
    // must not freeze our message loop: it runs on its own long-lived helper thread, and the app
    // reads the result on its next pass (the helper wakes it when something changed).
    if look_helper() {
        let (m, c) = &LOOK;
        if let Ok(mut g) = m.lock() {
            *g = true;
        }
        c.notify_one();
        return false;
    }
    // No helper thread could be started: look right here, as before.
    do_look()
}

/// A look is wanted (set by `poll_fullscreen`, taken by the helper thread).
static LOOK: (std::sync::Mutex<bool>, std::sync::Condvar) = (std::sync::Mutex::new(false), std::sync::Condvar::new());

/// Starts the helper thread once; false when it could not be started.
fn look_helper() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| std::thread::Builder::new().name("window-look".into()).spawn(look_worker).is_ok())
}

fn look_worker() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let (m, c) = &LOOK;
    loop {
        {
            let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
            while !*g {
                g = c.wait(g).unwrap_or_else(|e| e.into_inner());
            }
            *g = false;
        }
        if do_look() {
            crate::runloop::wake_after(std::time::Duration::ZERO);
        }
    }
}

/// One look at the foreground window and the other programs' windows; stores the answers. True when
/// the full-screen flag, the covered monitor or the windows changed.
fn do_look() -> bool {
    let (fs, mon) = detect_fullscreen();
    let old_fs = FULLSCREEN.swap(fs, std::sync::atomic::Ordering::Relaxed);
    let mut changed = old_fs != fs;
    if let Ok(mut c) = COVERED.lock() {
        changed |= *c != mon;
        *c = mon;
    }
    // While a window is being dragged or resized every box draws as usual, so whatever the drag
    // uncovers is already up to date (a paused clock would jump); covered boxes pause again when
    // it ends. (Never more than a minute, in case the end of the drag never comes.)
    let dragging = WINDOW_DRAG.lock().ok().and_then(|d| *d).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60));
    let wins = if dragging { Vec::new() } else { other_window_rects() };
    if let Ok(mut w) = WINDOWS.lock() {
        changed |= *w != wins;
        *w = wins;
    }
    changed
}

/// The person is dragging or resizing a window (between move/size start and end).
static WINDOW_DRAG: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Where other programs' windows are (pixels, visible frame), as last looked at by
/// `poll_fullscreen`: a box they cover completely is not drawn (`rect_covered`).
static WINDOWS: std::sync::Mutex<Vec<[i32; 4]>> = std::sync::Mutex::new(Vec::new());

/// Other programs' windows (left, top, right, bottom in pixels) as last looked at.
pub fn other_windows() -> Vec<[i32; 4]> {
    WINDOWS.lock().map(|w| w.clone()).unwrap_or_default()
}

/// Look at the windows again after `d` (a box is covered: a window may move away without
/// Windows telling us, e.g. Win+arrow). Does nothing when a look is already queued by then.
pub fn recheck_windows_after(d: std::time::Duration) {
    let at = std::time::Instant::now() + d;
    if let Ok(mut q) = FS_DUE.lock() {
        if q.iter().any(|t| *t <= at) {
            return;
        }
        q.push(at);
    }
    crate::runloop::wake_after(d);
}

/// True when `target` (left, top, right, bottom) is wholly under the union of `rects`.
pub fn rect_covered(target: [i32; 4], rects: &[[i32; 4]]) -> bool {
    if target[2] <= target[0] || target[3] <= target[1] {
        return false;
    }
    // What is still visible, as rectangles; each window cuts away its part.
    let mut open = vec![target];
    for r in rects {
        let mut next = Vec::with_capacity(open.len() + 3);
        for o in open {
            let (l, t, rr, b) = (o[0].max(r[0]), o[1].max(r[1]), o[2].min(r[2]), o[3].min(r[3]));
            if l >= rr || t >= b {
                next.push(o); // no overlap
                continue;
            }
            if o[1] < t {
                next.push([o[0], o[1], o[2], t]); // above
            }
            if b < o[3] {
                next.push([o[0], b, o[2], o[3]]); // below
            }
            if o[0] < l {
                next.push([o[0], t, l, b]); // left
            }
            if rr < o[2] {
                next.push([rr, t, o[2], b]); // right
            }
        }
        open = next;
        if open.is_empty() {
            return true;
        }
        if open.len() > 4096 {
            return false; // too fragmented to bother: treat as visible
        }
    }
    open.is_empty()
}

/// Visible, opaque top-level windows of other programs (not minimized, not cloaked, not the
/// desktop or taskbar): their visible frame in pixels. Reads the window list only.
fn other_window_rects() -> Vec<[i32; 4]> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
        use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetClassNameW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
        };
        unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
            let out = &mut *(lp.0 as *mut Vec<[i32; 4]>);
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == std::process::id() {
                return BOOL(1);
            }
            // See-through windows (overlays, fades) hide nothing.
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) != 0 {
                return BOOL(1);
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4).is_ok() && cloaked != 0 {
                return BOOL(1); // on another virtual desktop, or a suspended app's window
            }
            let mut buf = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut buf);
            let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                return BOOL(1);
            }
            let mut r = RECT::default();
            let framed = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32).is_ok();
            if !framed && GetWindowRect(hwnd, &mut r).is_err() {
                return BOOL(1);
            }
            if r.right - r.left >= 32 && r.bottom - r.top >= 32 && out.len() < 512 {
                out.push([r.left, r.top, r.right, r.bottom]);
            }
            BOOL(1)
        }
        let mut out: Vec<[i32; 4]> = Vec::new();
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut Vec<[i32; 4]> as isize));
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod cover_tests {
    use super::rect_covered;

    #[test]
    fn covered_by_one_or_several_windows() {
        let b = [100, 100, 300, 200];
        assert!(rect_covered(b, &[[0, 0, 400, 400]]));
        assert!(!rect_covered(b, &[[0, 0, 299, 400]]));
        assert!(!rect_covered(b, &[]));
        // Two windows side by side, together covering it.
        assert!(rect_covered(b, &[[0, 0, 200, 400], [200, 50, 500, 250]]));
        // A gap of one pixel between them.
        assert!(!rect_covered(b, &[[0, 0, 200, 400], [201, 50, 500, 250]]));
        // Windows elsewhere don't matter.
        assert!(!rect_covered(b, &[[500, 500, 900, 900], [0, 0, 150, 150]]));
        // Four pieces round a hole, then the hole.
        let ring = [[0, 0, 400, 120], [0, 180, 400, 400], [0, 0, 120, 400], [280, 0, 400, 400]];
        assert!(!rect_covered(b, &ring));
        let mut all = ring.to_vec();
        all.push([110, 110, 290, 190]);
        assert!(rect_covered(b, &all));
    }
}

/// (full screen?, monitor covered). Windows' own answer (SHQueryUserNotificationState: busy = a
/// full-screen app, also borderless; exclusive Direct3D full screen; presentation mode), or a
/// foreground window of another program that covers its whole monitor. A maximized window (or one
/// filling the monitor's work area) only covers its monitor (no full screen).
fn detect_fullscreen() -> (bool, Option<[i32; 4]>) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL};
        use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
        use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed};
        let fg: HWND = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return (false, None);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == std::process::id() {
            return (false, None);
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(fg, &mut buf);
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return (false, None);
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if mon.is_invalid() || !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return (false, None);
        }
        let m = mi.rcMonitor;
        let monitor = Some([m.left, m.top, m.right, m.bottom]);
        let mut r = RECT::default();
        let have_rect = GetWindowRect(fg, &mut r).is_ok();
        let covers = |a: RECT| have_rect && r.left <= a.left && r.top <= a.top && r.right >= a.right && r.bottom >= a.bottom;
        let busy = matches!(SHQueryUserNotificationState(), Ok(s) if s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE);
        // Covering the whole monitor only means "full screen" for a window without a title bar that
        // isn't maximized: a maximized window's hidden borders also reach past the monitor's edges.
        let style = windows::Win32::UI::WindowsAndMessaging::GetWindowLongW(fg, windows::Win32::UI::WindowsAndMessaging::GWL_STYLE) as u32;
        let has_caption = style & windows::Win32::UI::WindowsAndMessaging::WS_CAPTION.0 == windows::Win32::UI::WindowsAndMessaging::WS_CAPTION.0;
        let borderless_full = covers(m) && !IsZoomed(fg).as_bool() && !has_caption;
        if busy || borderless_full {
            return (true, monitor);
        }
        if IsZoomed(fg).as_bool() || covers(mi.rcWork) {
            return (false, monitor);
        }
        (false, None)
    }
    #[cfg(not(windows))]
    {
        (false, None)
    }
}

/// A click in an icon box: give the keyboard to the desktop, as a click on the real desktop
/// does, so typing goes to type-to-jump / quick search and not to whatever had it before (for
/// example a sticky note). Allowed because the click just went to us.
pub fn focus_desktop() {
    #[cfg(windows)]
    unsafe {
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow};
        if foreground_is_desktop() {
            return;
        }
        // A click on an icon gives the keyboard to the desktop, from whichever window had it (our
        // own or another program's), like a click on Windows' own desktop icons: Ctrl+C / V / X /
        // A, F2, Delete, Enter and typing then act on the icons. (Only called for a click in a
        // box, never on its own, so nothing is taken from a program the person is using.)
        if let Ok(p) = FindWindowW(w!("Progman"), PCWSTR::null()) {
            let _ = SetForegroundWindow(p);
        }
    }
}

/// Watches folders for changes on its own thread: `dirs()` lists them (looked at again every 4 s,
/// e.g. after a folder box was added), `changed()` is called (at most about 3 times a second)
/// when one of them changes and returns false to stop. In between the thread sleeps inside
/// Windows (change notifications), so watching costs no CPU. Every 4 s it also re-hides
/// Windows' own desktop icons if Explorer showed them again.
pub fn watch_folders(dirs: impl Fn() -> Vec<(PathBuf, bool)> + Send + 'static, changed: impl Fn() -> bool + Send + 'static) {
    #[cfg(windows)]
    {
        // Windows' own desktop icons are hidden again, if Explorer showed them, on a thread of
        // their own, so nothing the folder watcher does can hold that up.
        let guard_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let stop = guard_stop.clone();
            let _ = std::thread::Builder::new().name("icon-guard".into()).spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    reapply_icon_hiding();
                }
            });
        }
        let spawned = std::thread::Builder::new().name("folder-watch".into()).spawn(move || unsafe {
            use windows::Win32::Foundation::{BOOL, HANDLE, WAIT_TIMEOUT};
            use windows::Win32::Storage::FileSystem::FindNextChangeNotification;
            use windows::Win32::System::Threading::WaitForMultipleObjects;
            // When the folders were last reported as changed.
            let mut last_read: Option<std::time::Instant> = None;
            // One pair per folder, kept open until the folder is no longer wanted: a folder that
            // can't be opened (drive not plugged in, share away) never disturbs the others, and
            // no change is lost while it is retried (every 4 s; network folders once a minute).
            // Opening and closing a watch on a switched-off network drive can take a long time,
            // so for network folders a helper thread does both (started for the first one).
            let mut open: Vec<(WatchKey, [HANDLE; 2], bool)> = Vec::new();
            let mut helper: Option<NetHelper> = None;
            // Network folders the helper is opening now, and when one last failed.
            let mut asked: std::collections::HashSet<WatchKey> = Default::default();
            let mut failed: HashMap<WatchKey, std::time::Instant> = HashMap::new();
            let release = |helper: &Option<NetHelper>, hs: [HANDLE; 2], net: bool| match helper {
                Some((jobs, _)) if net => {
                    let _ = jobs.send(NetJob::Close(hs.map(|h| h.0 as isize)));
                }
                _ => close_watch(hs),
            };
            loop {
                let mut want = dirs();
                want.sort();
                want.dedup();
                open.retain(|(k, h, net)| {
                    let keep = want.contains(k);
                    if !keep {
                        release(&helper, *h, *net);
                    }
                    keep
                });
                failed.retain(|k, _| want.contains(k));
                // Watches the helper has opened since the last round (what changed since then
                // is signalled on them). One for a folder no longer wanted is closed again.
                while let Some(Ok((k, got))) = helper.as_ref().map(|(_, done)| done.try_recv()) {
                    asked.remove(&k);
                    match got {
                        Some(raw) => {
                            let hs = raw.map(|h| HANDLE(h as *mut _));
                            if want.contains(&k) && !open.iter().any(|w| w.0 == k) {
                                open.push((k, hs, true));
                            } else {
                                release(&helper, hs, true);
                            }
                        }
                        None => {
                            failed.insert(k, std::time::Instant::now());
                        }
                    }
                }
                for d in &want {
                    if open.iter().any(|(k, ..)| k == d) {
                        continue;
                    }
                    if is_network_folder(&d.0) {
                        if asked.contains(d) || failed.get(d).is_some_and(|t| t.elapsed() < NET_WATCH_RETRY) {
                            continue;
                        }
                        if helper.is_none() {
                            helper = start_net_helper();
                        }
                        if helper.as_ref().is_some_and(|(jobs, _)| jobs.send(NetJob::Open(d.clone())).is_ok()) {
                            asked.insert(d.clone());
                        }
                    } else if let Some(h) = open_watch(d) {
                        // A folder that doesn't exist (yet) is just not watched; the scanner's
                        // once-a-minute read still covers it.
                        open.push((d.clone(), h, false));
                    }
                }
                if open.is_empty() {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    continue;
                }
                // At most 64 handles can be waited on at once (far more than needed here): the name
                // watches come first. Just after a read the size and date watches are left out;
                // what happens meanwhile stays signalled on them, so it is read when they return.
                let holdoff = content_holdoff(last_read.map(|t| t.elapsed()));
                let mut handles: Vec<HANDLE> = open.iter().map(|(_, h, _)| h[0]).collect();
                if holdoff.is_none() {
                    handles.extend(open.iter().map(|(_, h, _)| h[1]));
                }
                handles.truncate(64);
                let n = handles.len();
                let wait = holdoff.map_or(4000, |d| (d.as_millis() as u32 + 1).min(4000));
                let r = WaitForMultipleObjects(&handles, BOOL(0), wait);
                if r == WAIT_TIMEOUT {
                    continue;
                }
                let i = r.0 as usize; // WAIT_OBJECT_0 + i
                if i >= n {
                    // A handle went bad (folder deleted): open them again next round.
                    for (_, h, net) in open.drain(..) {
                        release(&helper, h, net);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }
                // Watches that can't go on (folder or connection gone).
                let mut lost: Vec<HANDLE> = Vec::new();
                if FindNextChangeNotification(handles[i]).is_err() {
                    lost.push(handles[i]);
                }
                // Let a burst of changes (a copy of many files) settle, then one read.
                std::thread::sleep(std::time::Duration::from_millis(300));
                for h in open.iter().flat_map(|(_, h, _)| h) {
                    if WaitForMultipleObjects(std::slice::from_ref(h), BOOL(0), 0) != WAIT_TIMEOUT && FindNextChangeNotification(*h).is_err() {
                        lost.push(*h);
                    }
                }
                // A lost watch stays signalled: close it, or it would wake the thread for ever.
                open.retain(|(k, h, net)| {
                    let keep = !h.iter().any(|h| lost.contains(h));
                    if !keep {
                        release(&helper, *h, *net);
                        if *net {
                            failed.insert(k.clone(), std::time::Instant::now());
                        }
                    }
                    keep
                });
                last_read = Some(std::time::Instant::now());
                if !changed() {
                    break;
                }
            }
            for (_, h, net) in open.drain(..) {
                release(&helper, h, net);
            }
            guard_stop.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        if let Err(e) = spawned {
            storage_log(&format!("folder watcher could not start: {e}"));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (dirs, changed);
    }
}

/// A watched folder and whether the folders inside it count too.
#[cfg(windows)]
type WatchKey = (PathBuf, bool);

/// How often a network folder that can't be watched is tried again.
#[cfg(windows)]
const NET_WATCH_RETRY: std::time::Duration = std::time::Duration::from_secs(60);

/// Opens the two watches of one folder (both, or none), so the two kinds of change can be told
/// apart: names (new, deleted, renamed), and size and date (a file downloading or being edited,
/// shown in Details view and date order).
#[cfg(windows)]
fn open_watch(d: &WatchKey) -> Option<[windows::Win32::Foundation::HANDLE; 2]> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Storage::FileSystem::{
        FindCloseChangeNotification, FindFirstChangeNotificationW, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FILE_NOTIFY_CHANGE_SIZE,
    };
    let one = |deep: bool, filter: u32| unsafe { FindFirstChangeNotificationW(&HSTRING::from(d.0.as_os_str()), BOOL(deep as i32), FILE_NOTIFY_CHANGE(filter)) }.ok().filter(|h| !h.is_invalid());
    let names = one(d.1, FILE_NOTIFY_CHANGE_FILE_NAME.0 | FILE_NOTIFY_CHANGE_DIR_NAME.0)?;
    // Never for the folders inside: somewhere in a big tree a program is always writing, and a smart
    // box would read the whole tree every few seconds for it (its once-a-minute read is enough).
    let Some(content) = one(false, FILE_NOTIFY_CHANGE_SIZE.0 | FILE_NOTIFY_CHANGE_LAST_WRITE.0) else {
        let _ = unsafe { FindCloseChangeNotification(names) };
        return None;
    };
    Some([names, content])
}

#[cfg(windows)]
fn close_watch(hs: [windows::Win32::Foundation::HANDLE; 2]) {
    for h in hs {
        let _ = unsafe { windows::Win32::Storage::FileSystem::FindCloseChangeNotification(h) };
    }
}

/// Work for the network folder helper (handles go between threads as plain numbers).
#[cfg(windows)]
enum NetJob {
    Open(WatchKey),
    Close([isize; 2]),
}

/// The helper's job queue, and what it opened (None: it couldn't).
#[cfg(windows)]
type NetHelper = (std::sync::mpsc::Sender<NetJob>, std::sync::mpsc::Receiver<(WatchKey, Option<[isize; 2]>)>);

/// The one long-lived thread that opens and closes watches on network folders, one at a time.
/// It ends when the watcher drops the queue.
#[cfg(windows)]
fn start_net_helper() -> Option<NetHelper> {
    let (jobs, todo) = std::sync::mpsc::channel::<NetJob>();
    let (done, results) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("folder-watch-net".into()).spawn(move || {
        while let Ok(job) = todo.recv() {
            match job {
                NetJob::Open(k) => {
                    let got = open_watch(&k).map(|hs| hs.map(|h| h.0 as isize));
                    // The watcher has ended meanwhile: nobody else would close it.
                    if let Err(std::sync::mpsc::SendError((_, Some(raw)))) = done.send((k, got)) {
                        close_watch(raw.map(|h| windows::Win32::Foundation::HANDLE(h as *mut _)));
                    }
                }
                NetJob::Close(raw) => close_watch(raw.map(|h| windows::Win32::Foundation::HANDLE(h as *mut _))),
            }
        }
    });
    spawned.ok().map(|_| (jobs, results))
}

/// Whether a path is spelled as one on another computer (`\\server\share`, `\\?\UNC\...`).
fn is_unc(path: &str) -> bool {
    let p = path.replace('/', "\\");
    match p.strip_prefix(r"\\?\").or_else(|| p.strip_prefix(r"\\.\")) {
        Some(rest) => rest.to_ascii_uppercase().starts_with("UNC\\"),
        None => p.starts_with(r"\\"),
    }
}

/// The drive a path is on, as `X:\`.
fn drive_root(path: &str) -> Option<String> {
    let mut c = path.strip_prefix(r"\\?\").unwrap_or(path).chars();
    let letter = c.next().filter(char::is_ascii_alphabetic)?;
    (c.next() == Some(':')).then(|| format!("{letter}:\\"))
}

/// A network share or a mapped network drive. Neither check touches the network.
#[cfg(windows)]
fn is_network_folder(path: &Path) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_REMOTE: u32 = 4;
    let p = path.to_string_lossy();
    is_unc(&p) || drive_root(&p).is_some_and(|root| unsafe { GetDriveTypeW(&HSTRING::from(root)) } == DRIVE_REMOTE)
}

/// While files only change size or date (a download, a log), they are read at most this often.
const CONTENT_READ_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// How much longer to leave size and date changes waiting, given the time since the last read
/// (None: none yet). None: they can be read now.
fn content_holdoff(since_last_read: Option<std::time::Duration>) -> Option<std::time::Duration> {
    CONTENT_READ_EVERY.checked_sub(since_last_read?).filter(|d| !d.is_zero())
}

#[cfg(test)]
mod watch_tests {
    use super::{content_holdoff, drive_root, is_unc};
    use std::time::Duration;

    #[test]
    fn network_paths() {
        assert!(is_unc(r"\\server\share\x"));
        assert!(is_unc("//server/share"));
        assert!(is_unc(r"\\?\UNC\server\share"));
        assert!(!is_unc(r"\\?\C:\Users"));
        assert!(!is_unc(r"C:\Users"));
        assert_eq!(drive_root(r"z:\files").as_deref(), Some(r"z:\"));
        assert_eq!(drive_root(r"\\?\C:\x").as_deref(), Some(r"C:\"));
        assert_eq!(drive_root(r"\\server\share"), None);
    }

    #[test]
    fn size_changes_are_read_at_most_every_five_seconds() {
        assert_eq!(content_holdoff(None), None);
        assert_eq!(content_holdoff(Some(Duration::from_secs(2))), Some(Duration::from_secs(3)));
        assert_eq!(content_holdoff(Some(Duration::from_secs(5))), None);
        assert_eq!(content_holdoff(Some(Duration::from_secs(60))), None);
    }
}

/// For the supervisor while it waits before restarting the app: true if the "please quit" event
/// (`Local\DesktopShepherd.Quit`) was set within `wait` (then it should stop too).
pub fn wait_for_quit_signal(wait: std::time::Duration) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::core::w;
        use windows::Win32::Foundation::{CloseHandle, BOOL, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
        // The same manual-reset event the app listens to (opened if it exists, else created).
        let Ok(ev) = CreateEventW(None, BOOL(1), BOOL(0), w!("Local\\DesktopShepherd.Quit")) else {
            std::thread::sleep(wait);
            return false;
        };
        let r = WaitForSingleObject(ev, wait.as_millis().min(u32::MAX as u128 - 1) as u32);
        let _ = CloseHandle(ev);
        r == WAIT_OBJECT_0
    }
    #[cfg(not(windows))]
    {
        std::thread::sleep(wait);
        false
    }
}

/// Windows' file picker for a picture. Call from a helper thread: it waits for
/// the person.
pub fn pick_picture() -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows::core::w;
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM);
        let _ = dlg.SetTitle(&windows::core::HSTRING::from(crate::i18n::t("Choose a picture")));
        let type_name = windows::core::HSTRING::from(crate::i18n::t("Pictures"));
        let types = [COMDLG_FILTERSPEC { pszName: windows::core::PCWSTR(type_name.as_ptr()), pszSpec: w!("*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.webp;*.tif;*.tiff") }];
        let _ = dlg.SetFileTypes(&types);
        dlg.Show(None).ok()?;
        let item = dlg.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
        path
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Started from the desktop's right-click menu with "--new <what>": hands "<what> <x> <y>"
/// (mouse position in pixels) to the running DesktopShepherd. Returns false if none runs; then
/// the request is kept in a file and this copy starts normally and does it.
pub fn forward_new_request(what: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
        use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        use windows::Win32::UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, FindWindowW, GetCursorPos, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG,
            WM_COPYDATA,
        };
        use windows::Win32::System::DataExchange::COPYDATASTRUCT;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let msg = format!("{} {} {}", what.trim(), p.x, p.y);
        // Our own hidden window, found by its class (not Explorer's; never blocks: timeout).
        if let Ok(main) = FindWindowW(w!("DesktopShepherdMain"), PCWSTR::null()) {
            if !main.0.is_null() {
                // Let it bring its menu or drawing layer to the front.
                let mut pid = 0u32;
                GetWindowThreadProcessId(main, Some(&mut pid));
                if pid != 0 {
                    let _ = AllowSetForegroundWindow(pid);
                }
                let cds = COPYDATASTRUCT { dwData: 0xD5, cbData: msg.len() as u32, lpData: msg.as_ptr() as *mut _ };
                let mut res = 0usize;
                let ok = SendMessageTimeoutW(main, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, 3000, Some(&mut res));
                if ok.0 != 0 && res == 1 {
                    return true;
                }
            }
        }
        let _ = std::fs::create_dir_all(crate::storage::data_dir());
        let _ = std::fs::write(crate::storage::data_dir().join("pending-new.txt"), msg);
        false
    }
    #[cfg(not(windows))]
    {
        let _ = what;
        false
    }
}

/// A request left by `forward_new_request` when the program wasn't running (taken once).
pub fn take_pending_new_request() -> Option<String> {
    let f = crate::storage::data_dir().join("pending-new.txt");
    let s = std::fs::read_to_string(&f).ok();
    // Only a fresh one (the program was started by that click): an old file is just deleted.
    let fresh = std::fs::metadata(&f)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|age| age < std::time::Duration::from_secs(30))
        .unwrap_or(false);
    let _ = std::fs::remove_file(&f);
    s.filter(|s| fresh && !s.trim().is_empty())
}

const DESKTOP_MENU_KEY: &str = "Software\\Classes\\DesktopBackground\\Shell\\DesktopShepherd";

/// Adds (or removes) "DesktopShepherd ▸" to the desktop's right-click menu: plain menu entries
/// in the registry that start this program (Windows shows them itself; nothing of ours runs in
/// Explorer). On Windows 11 they appear under "Show more options".
pub fn set_desktop_menu(on: bool) {
    // The Store edition can't add it (its registry entries stay inside the package): leave it out.
    if crate::store::is_packaged() {
        return;
    }
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(DESKTOP_MENU_KEY);
        if !on {
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let exe = exe.display().to_string();
        let Ok((root, _)) = hkcu.create_subkey(DESKTOP_MENU_KEY) else { return };
        let _ = root.set_value("MUIVerb", &"DesktopShepherd");
        let _ = root.set_value("Icon", &format!("\"{exe}\",0"));
        let _ = root.set_value("SubCommands", &"");
        let item = |parent: &winreg::RegKey, key: &str, label: &str, arg: &str| {
            if let Ok((k, _)) = parent.create_subkey(format!("shell\\{key}")) {
                let _ = k.set_value("MUIVerb", &label);
                if let Ok((c, _)) = k.create_subkey("command") {
                    let _ = c.set_value("", &format!("\"{exe}\" --new {arg}"));
                }
            }
        };
        item(&root, "01draw", crate::i18n::t("Draw a new box…"), "draw");
        item(&root, "02box", crate::i18n::t("New box here"), "box");
        item(&root, "03folder", crate::i18n::t("New folder box here…"), "folder");
        if let Ok((w, _)) = root.create_subkey("shell\\04widgets") {
            let _ = w.set_value("MUIVerb", &crate::i18n::t("New widget here"));
            let _ = w.set_value("SubCommands", &"");
            for (i, k) in crate::widgets::REGISTRY.iter().enumerate() {
                item(&w, &format!("{i:02}{}", k.id), crate::i18n::t(k.label), &format!("widget:{}", k.id));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = on;
    }
}

/// Windows' file picker for a layout file: Save (`save` = true, suggesting `name`) or Open.
/// Call from a helper thread: it waits for the person.
pub fn pick_file(save: bool, title: &str, name: &str) -> Option<String> {
    pick_file_of(save, title, name, crate::i18n::t("DesktopShepherd layout (*.json)"), "*.json", "json")
}

/// `pick_file` for another kind of file: what it is called, its pattern ("*.json") and extension.
pub fn pick_file_of(save: bool, title: &str, name: &str, kind: &str, pattern: &str, extension: &str) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH};
        use windows::core::Interface;
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileDialog = if save {
            CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?.cast().ok()?
        } else {
            CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?.cast().ok()?
        };
        let _ = dlg.SetTitle(&HSTRING::from(title));
        let (type_name, spec) = (HSTRING::from(kind), HSTRING::from(pattern));
        let types = [COMDLG_FILTERSPEC { pszName: windows::core::PCWSTR(type_name.as_ptr()), pszSpec: windows::core::PCWSTR(spec.as_ptr()) }];
        let _ = dlg.SetFileTypes(&types);
        let _ = dlg.SetDefaultExtension(&HSTRING::from(extension));
        if !name.is_empty() {
            let _ = dlg.SetFileName(&HSTRING::from(name));
        }
        dlg.Show(None).ok()?;
        let item = dlg.GetResult().ok()?;
        let n = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = n.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(n.0 as *const _));
        path
    }
    #[cfg(not(windows))]
    {
        let _ = (save, title, name, kind, pattern, extension);
        None
    }
}

/// A program was just started from a box: the app puts the boxes back under the windows soon.
static RESTACK_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn take_restack_request() -> bool {
    RESTACK_ASKED.swap(false, std::sync::atomic::Ordering::SeqCst)
}


/// Supervisor's liveness check of the worker (process `pid`): asks the worker's own hidden main
/// window (class "DesktopShepherdMain", ours, never Explorer's) to answer a harmless message
/// within 5 s. `Some(true)` = answered, `Some(false)` = frozen (no answer / marked as hung),
/// `None` = that process has no such window (yet).
#[cfg(windows)]
pub fn ping_worker(pid: u32) -> Option<bool> {
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_NULL,
    };
    unsafe {
        let mut prev = HWND::default();
        for _ in 0..64 {
            let Ok(h) = FindWindowExW(None, prev, w!("DesktopShepherdMain"), None) else { return None };
            if h.0.is_null() {
                return None;
            }
            prev = h;
            let mut owner = 0u32;
            GetWindowThreadProcessId(h, Some(&mut owner));
            if owner == pid {
                let r = SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 5000, None);
                return Some(r.0 != 0);
            }
        }
        None
    }
}

/// Where Windows' own desktop icons sit, read with the official shell API only (no injection, no
/// list-view messages, nothing from Explorer's memory): the desktop's `IFolderView`, reached
/// through `IShellWindows::FindWindowSW`. Returns (full path in lowercase, x, y) per icon, in
/// screen pixels (the position is the icon's top-left corner in the desktop list view; the list
/// view's own origin on screen is added, so it works whichever way Windows counts). Items of the
/// Public desktop are included. The COM work runs on its own short-lived thread and this waits at
/// most `timeout`; on a timeout or any error the result is None (a late thread ends harmlessly).
pub fn desktop_icon_positions(timeout: std::time::Duration) -> Option<Vec<(String, i32, i32)>> {
    #[cfg(windows)]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("icon-positions".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(read_icon_positions_com).unwrap_or(None);
                let _ = tx.send(r);
            })
            .ok()?;
        rx.recv_timeout(timeout).ok().flatten()
    }
    #[cfg(not(windows))]
    {
        let _ = timeout;
        None
    }
}

#[cfg(windows)]
fn read_icon_positions_com() -> Option<Vec<(String, i32, i32)>> {
    use windows::core::{Interface, PWSTR, VARIANT};
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IServiceProvider, CLSCTX_LOCAL_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
    use windows::Win32::UI::Shell::{
        IEnumIDList, IFolderView, IShellBrowser, IShellFolder, IShellWindows, ShellWindows, StrRetToStrW, CSIDL_DESKTOP,
        SHGDN_FORPARSING, SID_STopLevelBrowser, SVGIO_ALLVIEW, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    };
    unsafe {
        let inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let out = (|| -> Option<Vec<(String, i32, i32)>> {
            let sw: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()?;
            let loc = VARIANT::from(CSIDL_DESKTOP as i32);
            let root = VARIANT::default();
            let mut hwnd = 0i32;
            let disp = sw.FindWindowSW(&loc, &root, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH).ok()?;
            let sp: IServiceProvider = disp.cast().ok()?;
            let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser).ok()?;
            let view = browser.QueryActiveShellView().ok()?;
            // Origin of the desktop list view on screen.
            let mut origin = POINT { x: 0, y: 0 };
            if let Ok(w) = view.GetWindow() {
                let _ = ClientToScreen(w, &mut origin);
            }
            let fv: IFolderView = view.cast().ok()?;
            let folder: IShellFolder = fv.GetFolder().ok()?;
            let list: IEnumIDList = fv.Items(SVGIO_ALLVIEW).ok()?;
            let mut res = Vec::new();
            loop {
                let mut pidl: [*mut ITEMIDLIST; 1] = [std::ptr::null_mut()];
                let mut got = 0u32;
                let hr = list.Next(&mut pidl, Some(&mut got));
                if hr.0 != 0 || got == 0 || pidl[0].is_null() {
                    break;
                }
                let p = pidl[0];
                let pos = fv.GetItemPosition(p);
                let mut sr = STRRET::default();
                let name = if folder.GetDisplayNameOf(p, SHGDN_FORPARSING, &mut sr).is_ok() {
                    let mut ws = PWSTR::null();
                    if StrRetToStrW(&mut sr, Some(p), &mut ws).is_ok() && !ws.is_null() {
                        let s = ws.to_string().ok();
                        CoTaskMemFree(Some(ws.0 as *const _));
                        s
                    } else {
                        None
                    }
                } else {
                    None
                };
                CoTaskMemFree(Some(p as *const _));
                if let (Ok(pos), Some(name)) = (pos, name) {
                    res.push((name.to_lowercase(), pos.x + origin.x, pos.y + origin.y));
                }
            }
            Some(res)
        })();
        if inited {
            CoUninitialize();
        }
        out
    }
}

#[cfg(all(test, windows))]
mod icon_position_tests {
    /// Manual check (prints what Windows reports): cargo test icon_positions_dump -- --ignored --nocapture
    #[test]
    #[ignore]
    fn icon_positions_dump() {
        unsafe { let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwareness(windows::Win32::UI::HiDpi::PROCESS_PER_MONITOR_DPI_AWARE); }
        let r = super::desktop_icon_positions(std::time::Duration::from_secs(3));
        println!("scale {} monitors {:?}", super::system_scale(), super::monitors());
        println!("{:?}", r);
    }
}

/// The Recycle Bin's shell name. Like Windows' other desktop icons (This PC, Network...) it has no
/// file path, but icons, its menu and opening it all
/// work through this name (like on the desktop).
pub const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

/// Whether a desktop item is a shell item without a file behind it (Recycle Bin, This PC...): file
/// operations (rename, delete, copy, drag out) don't apply to it.
pub fn is_virtual(path: &str) -> bool {
    // (A game found by a store is no file either: nothing to rename, copy or delete.)
    path.starts_with("::{") || crate::games::is_game_path(path)
}

/// Windows' own desktop icons (Settings > Personalization > Themes > Desktop icon settings):
/// shell name, and whether Windows shows it when the setting was never changed.
const SHELL_DESKTOP_ICONS: [(&str, bool); 5] = [
    ("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", false), // This PC
    ("::{59031A47-3F72-44A7-89C5-5595FE6B30EE}", false), // the person's own folder
    ("::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}", false), // Network
    (RECYCLE_BIN, true),                                 // Recycle Bin
    ("::{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}", false), // Control Panel
];

/// Whether Windows shows this desktop icon (its "Desktop icon settings" switch; 0 = shown,
/// 1 = hidden, not set = Windows' default).
fn shell_icon_shown(name: &str, default: bool) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::core::{w, HSTRING};
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let mut v: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let value = HSTRING::from(name.trim_start_matches("::"));
        let found = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\HideDesktopIcons\\NewStartPanel"),
            &value,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut size),
        )
        .is_ok();
        if found {
            v == 0
        } else {
            default
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (name, default);
        false
    }
}

/// How many items are in the Recycle Bin (all drives); 0 when it can't be read.
pub fn recycle_bin_count() -> u64 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
        let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        if SHQueryRecycleBinW(None, &mut info).is_ok() {
            return info.i64NumItems.max(0) as u64;
        }
        0
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// A shell item's name in the person's language, from Windows (remembered).
fn shell_name(name: &str) -> String {
    static NAMES: std::sync::Mutex<Option<HashMap<String, String>>> = std::sync::Mutex::new(None);
    if let Some(n) = NAMES.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(name).cloned())) {
        return n;
    }
    let mut shown = String::new();
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(name), None) {
            if let Ok(n) = item.GetDisplayName(SIGDN_NORMALDISPLAY) {
                shown = n.to_string().unwrap_or_default();
                CoTaskMemFree(Some(n.0 as *const _));
            }
        }
    }
    if !shown.is_empty() {
        if let Ok(mut m) = NAMES.lock() {
            m.get_or_insert_with(Default::default).insert(name.to_string(), shown.clone());
        }
    }
    shown
}

/// Windows' desktop icons switched on in "Desktop icon settings" (This PC, the person's folder,
/// Network, Recycle Bin, Control Panel), as desktop items. The Recycle Bin's `size` holds how
/// many items it has, so its picture (empty / full) is drawn again when that changes.
fn shell_desktop_items() -> Vec<DeskItem> {
    SHELL_DESKTOP_ICONS
        .iter()
        .filter(|(name, default)| shell_icon_shown(name, *default))
        .filter_map(|(name, _)| {
            let shown = shell_name(name);
            (!shown.is_empty()).then(|| DeskItem {
                path: name.to_string(),
                name: shown,
                category: Category::of("", true),
                ext: String::new(),
                is_dir: true,
                on_desktop: true,
                size: if *name == RECYCLE_BIN { recycle_bin_count() } else { 0 },
                modified: 0,
                hidden: false,
            })
        })
        .collect()
}

#[cfg(test)]
mod stack_tests {
    use super::{box_over_app, Layer::*};

    #[test]
    fn boxes_behind_every_program_are_fine() {
        assert!(!box_over_app(&[App, App, Box, Box]));
        assert!(!box_over_app(&[Other, App, Other, Box]));
        assert!(!box_over_app(&[Box, Box]));
        assert!(!box_over_app(&[]));
    }

    #[test]
    fn a_program_under_a_box_is_found() {
        assert!(box_over_app(&[App, Box, App]));
        assert!(box_over_app(&[Box, Other, App]));
        assert!(box_over_app(&[Box, Box, App, Box]));
    }
}
