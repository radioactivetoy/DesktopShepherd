//! Installing and uninstalling, built into the program itself (no separate installer tool).
//!
//! * `DesktopShepherd-Setup.exe` (any copy of the program whose file name contains "setup"):
//!   asks, then copies itself to `%LOCALAPPDATA%\Programs\DesktopShepherd\DesktopShepherd.exe`,
//!   adds a Start menu shortcut and an entry in Windows' "Installed apps" (per user, no admin
//!   rights needed), turns on start-with-Windows and starts the installed copy.
//! * `--uninstall` (what "Installed apps" runs): asks, stops the program (which gives the
//!   desktop icons back), removes the shortcut, the entries and the program folder. The saved
//!   boxes are kept unless the person says otherwise.

#![cfg(windows)]

use crate::i18n::tf;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_STYLE,
};

const APP: &str = "DesktopShepherd";
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\DesktopShepherd";

/// True when this copy of the program is the installer (its file name contains "setup").
pub fn is_setup_exe() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .map(|s| s.contains("setup"))
        .unwrap_or(false)
}

fn ask(text: &str, style: MESSAGEBOX_STYLE) -> bool {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP), style) == IDYES }
}

fn tell(text: &str, style: MESSAGEBOX_STYLE) {
    unsafe {
        // A "quit" waiting in this thread's queue would close the message at once.
        {
            use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_QUIT};
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool() {
                crate::storage::log_line("setup: dropped a pending quit message");
            }
        }
        let r = MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP), style | MB_OK);
        // (not after the data folder was deleted on uninstall: logging would create it again)
        if crate::storage::data_dir().exists() {
            crate::storage::log_line(&format!("setup message ({}): {}", r.0, text.lines().next().unwrap_or("")));
        }
    }
}

pub fn install_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("Programs").join(APP)
}

fn shortcut_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Microsoft\\Windows\\Start Menu\\Programs").join(format!("{APP}.lnk")))
}

/// True while a copy of the program (this name or the old DeskBoxes one) runs.
fn is_running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    let mutexes = [w!("Local\\DesktopShepherd.SingleInstance"), w!("Local\\DeskBoxes.SingleInstance")];
    unsafe {
        mutexes.iter().any(|m| match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, *m) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        })
    }
}

/// Starts the installed copy.
fn start_installed(exe: &Path, dir: &Path) -> std::io::Result<()> {
    use std::process::Stdio;
    // No handles of the caller: a program that reads the silent setup's output (winget, a script)
    // would otherwise wait for as long as the desktop runs.
    std::process::Command::new(exe)
        .current_dir(dir)
        .env("DESKTOPSHEPHERD_INSTALLED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Starts the installed copy again after the setup stopped a running program and no message will
/// say so (silent setup, or a setup that failed). Nothing when there is no copy to start.
fn start_again(exe: &Path, dir: &Path) {
    if exe.exists() {
        if let Err(e) = start_installed(exe, dir) {
            crate::storage::log_line(&format!("setup: could not start the program again: {e}"));
        }
    }
}

/// Asks a running copy (this name or the old DeskBoxes one) to quit cleanly and waits up to 8 s
/// for it to be gone. Returns false if one is still running.
fn stop_running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    let events = [w!("Local\\DesktopShepherd.Quit"), w!("Local\\DeskBoxes.Quit")];
    unsafe {
        for e in events {
            if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, e) {
                let _ = SetEvent(h);
                let _ = CloseHandle(h);
            }
        }
        let start = Instant::now();
        loop {
            if !is_running() {
                return true;
            }
            if start.elapsed() > Duration::from_secs(8) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

/// The new program's name in its folder until it takes the old one's place.
const NEW_NAME: &str = "DesktopShepherd.new.exe";
/// Replaced programs that could not be deleted yet start with this.
const OLD_PREFIX: &str = "DesktopShepherd.old-";
/// How long a file that another program holds is tried again.
const FILE_PATIENCE: Duration = Duration::from_secs(12);

/// Tries `job` until it works or `patience` is over (a security scan or an ending process may hold
/// a file for a moment).
fn keep_trying(patience: Duration, mut job: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let start = Instant::now();
    loop {
        match job() {
            Err(_) if start.elapsed() < patience => std::thread::sleep(Duration::from_millis(250)),
            r => return r,
        }
    }
}

/// Clears read-only and hidden: a copy takes these over from its source, and Windows then refuses
/// ("Access is denied") to write over or delete the file.
fn plain_file(p: &Path) {
    use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
    unsafe {
        let _ = SetFileAttributesW(&HSTRING::from(p.as_os_str()), FILE_ATTRIBUTE_NORMAL);
    }
}

/// Removes what earlier updates left in the program folder (still in use: left for next time).
pub fn sweep_replaced(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(OLD_PREFIX) {
                plain_file(&e.path());
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Puts a copy of `me` beside the installed program, ready to take its place. Done while the old one
/// still runs, so a blocked folder changes nothing.
fn bring_new(me: &Path, dir: &Path, patience: Duration) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    sweep_replaced(dir);
    let new = dir.join(NEW_NAME);
    keep_trying(patience, || {
        plain_file(&new);
        std::fs::copy(me, &new).map(|_| ())
    })?;
    plain_file(&new);
    Ok(new)
}

/// Gives the new program the old one's place. The old file is renamed, not written over: Windows
/// allows that even while a process of it (the menu helper takes a moment to end) still runs. If the
/// new one can't take the place, the old one gets it back.
fn swap_in(new: &Path, exe: &Path, patience: Duration) -> std::io::Result<()> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let old = exe.with_file_name(format!("{OLD_PREFIX}{stamp}.exe"));
    keep_trying(patience, || {
        let had_one = exe.exists();
        if had_one {
            std::fs::rename(exe, &old)?;
        }
        std::fs::rename(new, exe).inspect_err(|_| {
            if had_one {
                let _ = std::fs::rename(&old, exe);
            }
        })
    })?;
    plain_file(&old);
    let _ = std::fs::remove_file(&old);
    Ok(())
}

/// A Start menu shortcut to `exe`.
fn make_shortcut(exe: &Path, lnk: &Path) -> windows::core::Result<()> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe.as_os_str()))?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        link.SetDescription(w!("Boxes for your desktop icons, plus widgets"))?;
        let file: IPersistFile = link.cast()?;
        file.Save(PCWSTR(HSTRING::from(lnk.as_os_str()).as_ptr()), true)?;
    }
    Ok(())
}

fn dir_size_kb(dir: &Path) -> u32 {
    std::fs::read_dir(dir).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum::<u64>() / 1024).unwrap_or(0) as u32
}

/// Switches that mean "no windows, no questions" (for winget and scripts).
const SILENT_FLAGS: [&str; 5] = ["--silent", "/s", "-s", "/quiet", "--quiet"];

fn is_silent_flag(a: &str) -> bool {
    let a = a.to_ascii_lowercase();
    SILENT_FLAGS.contains(&a.as_str())
}

/// True when the command line (program name first) asks for a silent setup or uninstall.
pub fn is_silent(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| is_silent_flag(a))
}

/// True when the command line asks for the normal setup: nothing but silent switches (and
/// `--install`) after the program name (any other `--` option belongs to the program itself).
pub fn wants_setup(args: &[String]) -> bool {
    !args.iter().skip(1).any(|a| a.starts_with("--") && !is_silent_flag(a) && !a.eq_ignore_ascii_case("--install"))
}

/// `--install`: run the setup whatever the file is called. winget (and other tools) may save the
/// downloaded installer under another name, so "Setup" in the name can't be relied on.
pub fn wants_install(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| a.eq_ignore_ascii_case("--install")) && wants_setup(args)
}

/// A message for the person; in silent mode only written to the log.
fn say(silent: bool, text: &str, style: MESSAGEBOX_STYLE) {
    if silent {
        crate::storage::log_line(&format!("setup (silent): {}", text.lines().next().unwrap_or("")));
    } else {
        tell(text, style);
    }
}

/// The installer (DesktopShepherd-Setup.exe). Returns the exit code (0 = fine).
pub fn run_setup(silent: bool) -> i32 {
    let dir = install_dir();
    let exe = dir.join(format!("{APP}.exe"));
    let again = exe.exists();
    let q = if again {
        tf("Update {}?\n\nThe installed copy in\n{}\nwill be replaced. Your boxes stay as they are.", &[&APP, &dir.display()])
    } else {
        tf("Install {}?\n\nIt goes to\n{}\n(just for you, no admin rights needed), gets a Start menu entry and starts with Windows.\n\nYou can remove it later from Settings > Apps > Installed apps.", &[&APP, &dir.display()])
    };
    if !silent && !ask(&q, MB_YESNO | MB_ICONQUESTION) {
        return 0;
    }
    let failed = |step: &str, e: &std::io::Error| {
        crate::storage::log_line(&format!("setup: {step} failed: {e}"));
        let text = tf("Could not copy the program to\n{}\n\n{}", &[&dir.display(), e]);
        let hint = crate::i18n::t("Another program, often security software, is holding or blocking the file. Wait a minute and run the setup again. If it keeps happening, restart the PC first.");
        say(silent, &format!("{text}\n\n{hint}"), MB_ICONWARNING);
    };
    let new = match std::env::current_exe().and_then(|me| bring_new(&me, &dir, FILE_PATIENCE)) {
        Ok(new) => new,
        Err(e) => {
            failed("copying the new program", &e);
            return 1;
        }
    };
    // Noted before stopping it: what was running is started again.
    let was_running = is_running();
    if !stop_running() {
        let _ = std::fs::remove_file(&new);
        say(silent, &tf("{} is still running and didn't close. Quit it from its tray icon, then run the setup again.", &[&APP]), MB_ICONWARNING);
        return 1;
    }
    if let Err(e) = swap_in(&new, &exe, FILE_PATIENCE) {
        let _ = std::fs::remove_file(&new);
        failed("replacing the program", &e);
        if was_running {
            start_again(&exe, &dir);
        }
        return 1;
    }
    if let Some(lnk) = shortcut_path() {
        if let Err(e) = make_shortcut(&exe, &lnk) {
            crate::storage::log_line(&format!("setup: Start menu shortcut failed: {e}"));
        }
    }
    // The "Installed apps" entry.
    {
        use winreg::enums::HKEY_CURRENT_USER;
        if let Ok((key, _)) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(UNINSTALL_KEY) {
            let q = |p: &Path| format!("\"{}\"", p.display());
            let _ = key.set_value("DisplayName", &APP);
            let _ = key.set_value("DisplayVersion", &env!("CARGO_PKG_VERSION"));
            let _ = key.set_value("Publisher", &APP);
            let _ = key.set_value("DisplayIcon", &format!("{},0", exe.display()));
            let _ = key.set_value("InstallLocation", &dir.display().to_string());
            let _ = key.set_value("UninstallString", &format!("{} --uninstall", q(&exe)));
            let _ = key.set_value("QuietUninstallString", &format!("{} --uninstall --silent", q(&exe)));
            let _ = key.set_value("NoModify", &1u32);
            let _ = key.set_value("NoRepair", &1u32);
            let _ = key.set_value("EstimatedSize", &dir_size_kb(&dir));
        }
    }
    // Start with Windows: remember it in the settings (the installed copy keeps the entry
    // pointing at itself each time it starts).
    // An existing layout is only switched to start with Windows. A new PC has none: the
    // installed copy is told (DESKTOPSHEPHERD_INSTALLED) and turns it on in its own first layout,
    // so the usual first-run boxes are made (never write an empty layout here).
    if let Some(mut layout) = crate::storage::load() {
        if !layout.settings.start_with_windows {
            layout.settings.start_with_windows = true;
            let _ = crate::storage::save(&layout);
        }
    }
    if silent {
        // No window (winget expects no UI). The program is only started if it was running before
        // (an upgrade must not leave the desktop without its boxes).
        crate::storage::log_line("setup (silent): installed");
        if was_running {
            start_again(&exe, &dir);
        }
        return 0;
    }
    // Said before starting it: the starting program would close this message right away.
    let done = if again {
        tf("{} is updated. It starts when you press OK; its icon is in the tray (next to the clock).", &[&APP])
    } else {
        tf("{} is installed. It starts when you press OK; its icon is in the tray (next to the clock).", &[&APP])
    };
    tell(&done, MB_ICONINFORMATION);
    if let Err(e) = start_installed(&exe, &dir) {
        tell(&tf("{} is installed but did not start: {}", &[&APP, &e]), MB_ICONWARNING);
    }
    0
}

/// `--uninstall` (`--uninstall --silent`: no questions, the saved boxes are kept), run by
/// Windows' "Installed apps" or winget. Returns the exit code (0 = fine).
pub fn run_uninstall(silent: bool) -> i32 {
    if !silent && !ask(&tf("Remove {} from this computer?", &[&APP]), MB_YESNO | MB_ICONQUESTION) {
        return 0;
    }
    if !stop_running() {
        say(silent, &tf("{} is still running and didn't close. Quit it from its tray icon, then try again.", &[&APP]), MB_ICONWARNING);
        return 1;
    }
    // Make sure the normal desktop icons are back (the program does it when it quits, too).
    crate::desktop::force_show_desktop_icons();
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
        let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(run) = hkcu.open_subkey_with_flags("Software\\Microsoft\\Windows\\CurrentVersion\\Run", KEY_SET_VALUE) {
            let _ = run.delete_value(APP);
            let _ = run.delete_value("DeskBoxes");
        }
        let _ = hkcu.delete_subkey_all(UNINSTALL_KEY);
        let _ = hkcu.delete_subkey_all("Software\\Classes\\DesktopBackground\\Shell\\DesktopShepherd");
    }
    crate::desktop::remove_logon_task();
    if let Some(lnk) = shortcut_path() {
        let _ = std::fs::remove_file(lnk);
    }
    let data = crate::storage::data_dir();
    // Silent: never deletes the person's data.
    let delete_data = !silent
        && ask(
            &tf("Also delete your saved boxes and settings?\n\n{}\n\nChoose No to keep them in case you install {} again.", &[&data.display(), &APP]),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        );
    if delete_data {
        let _ = std::fs::remove_dir_all(&data);
    } else if let Some(mut layout) = crate::storage::load() {
        // Kept for a later install: but nothing should start with Windows any more.
        layout.settings.start_with_windows = false;
        let _ = crate::storage::save(&layout);
    }
    // Said first: while this message is open the program is still running from the folder.
    if silent {
        crate::storage::log_line("setup (silent): removed");
    } else {
        tell(&tf("{} has been removed.", &[&APP]), MB_ICONINFORMATION);
    }
    // This program is running from the folder being removed: a short-lived, hidden command
    // window deletes it a moment after we exit.
    let dir = install_dir();
    let running_from_it = std::env::current_exe().ok().map(|p| p.starts_with(&dir)).unwrap_or(false);
    if running_from_it {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Windows' own cmd and ping by full path, run from System32 (never a program of the same
        // name from a folder others can write to).
        let sys32 = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows")).join("System32");
        let _ = std::process::Command::new(sys32.join("cmd.exe"))
            // Passed as typed: the usual quoting would garble the folder path for cmd.
            .raw_arg(format!("/C \"\"{}\" -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"\"", sys32.join("PING.EXE").display(), dir.display()))
            .current_dir(&sys32)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    } else {
        let _ = std::fs::remove_dir_all(&dir);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// An empty folder of its own for one test.
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("shepherd-install-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("folder");
        d
    }

    #[test]
    fn a_running_program_is_replaced() {
        let d = folder("running");
        let exe = d.join("DesktopShepherd.exe");
        // Any program that stays open for a while.
        let ping = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows")).join("System32").join("PING.EXE");
        std::fs::copy(ping, &exe).expect("copy");
        let mut child = std::process::Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().expect("start");
        let me = d.join("source.bin");
        std::fs::write(&me, b"the new one").expect("write");
        let r = bring_new(&me, &d, Duration::ZERO).and_then(|new| swap_in(&new, &exe, Duration::ZERO));
        let got = std::fs::read(&exe);
        let _ = child.kill();
        let _ = child.wait();
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(got.expect("read"), b"the new one");
        // Once it has ended, the next sweep removes the old file.
        let _ = keep_trying(Duration::from_secs(5), || {
            sweep_replaced(&d);
            let left = std::fs::read_dir(&d)?.flatten().any(|e| e.file_name().to_string_lossy().starts_with(OLD_PREFIX));
            if left { Err(std::io::Error::other("still there")) } else { Ok(()) }
        });
        assert_eq!(std::fs::read_dir(&d).expect("list").count(), 2, "the program and the test's source");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn read_only_files_do_not_stop_an_update() {
        use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY};
        let d = folder("read-only");
        let (exe, me) = (d.join("DesktopShepherd.exe"), d.join("source.bin"));
        for p in [&exe, &me, &d.join(NEW_NAME)] {
            std::fs::write(p, if *p == me { "new" } else { "old" }).expect("write");
            unsafe { SetFileAttributesW(&HSTRING::from(p.as_os_str()), FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN).expect("attributes") };
        }
        let r = bring_new(&me, &d, Duration::ZERO).and_then(|new| swap_in(&new, &exe, Duration::ZERO));
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(std::fs::read(&exe).expect("read"), b"new");
        assert!(!std::fs::metadata(&exe).expect("metadata").permissions().readonly());
        assert_eq!(std::fs::read_dir(&d).expect("list").count(), 2, "the old file is gone");
        plain_file(&me);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_old_program_stays_when_the_new_one_cannot_take_its_place() {
        let d = folder("stays");
        let exe = d.join("DesktopShepherd.exe");
        std::fs::write(&exe, b"old").expect("write");
        assert!(swap_in(&d.join("missing.exe"), &exe, Duration::ZERO).is_err());
        assert_eq!(std::fs::read(&exe).expect("read"), b"old");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_held_file_is_tried_again() {
        let mut n = 0;
        let r = keep_trying(Duration::from_secs(5), || {
            n += 1;
            if n < 3 { Err(std::io::Error::other("held")) } else { Ok(()) }
        });
        assert!(r.is_ok() && n == 3);
        assert!(keep_trying(Duration::ZERO, || Err(std::io::Error::other("held"))).is_err());
    }

    #[test]
    fn silent_switches() {
        for f in ["--silent", "/S", "/s", "-s", "-S", "/quiet", "/QUIET", "--quiet"] {
            assert!(is_silent(&v(&["setup.exe", f])), "{f}");
            assert!(wants_setup(&v(&["setup.exe", f])), "{f}");
        }
        assert!(is_silent(&v(&["x.exe", "--uninstall", "--silent"])));
    }

    #[test]
    fn not_silent() {
        assert!(!is_silent(&v(&["setup.exe"])));
        assert!(!is_silent(&v(&["--silent"]))); // that is the program name slot
        assert!(!is_silent(&v(&["setup.exe", "--uninstall"])));
        assert!(!is_silent(&v(&["setup.exe", "/silent"])));
    }

    #[test]
    fn install_switch_works_under_any_name() {
        // winget may save the installer as e.g. "<hash>.exe": --install still runs the setup.
        assert!(wants_install(&v(&["C:\\T\\WinGet\\3f6da844.exe", "--install", "--silent"])));
        assert!(wants_install(&v(&["x.exe", "--INSTALL"])));
        assert!(is_silent(&v(&["x.exe", "--install", "--silent"])));
        assert!(!is_silent(&v(&["x.exe", "--install"])));
        assert!(wants_setup(&v(&["setup.exe", "--install", "--silent"])));
        assert!(!wants_install(&v(&["x.exe"])));
        assert!(!wants_install(&v(&["x.exe", "--silent"])));
        assert!(!wants_install(&v(&["x.exe", "--install", "--worker"])));
    }

    #[test]
    fn setup_only_without_other_options() {
        assert!(wants_setup(&v(&["setup.exe"])));
        assert!(!wants_setup(&v(&["setup.exe", "--worker"])));
        assert!(!wants_setup(&v(&["setup.exe", "--silent", "--screenshot"])));
    }
}
