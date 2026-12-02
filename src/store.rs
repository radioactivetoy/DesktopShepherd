//! The Microsoft Store edition: the same program, run from its Store (MSIX) package.
//!
//! Inside a package Windows keeps the app's own registry writes and settings files to itself, so
//! a few things work differently there:
//! - "Start with Windows" is the package's startup task (shown in Settings > Apps > Startup), not
//!   the Run registry entry;
//! - the "DesktopShepherd ▸" entry of the desktop's right-click menu (a registry entry) isn't
//!   offered;
//! - the built-in updater is off: the Store updates the app.

/// The startup task's id, as declared in the package manifest (`packaging/msix/AppxManifest.xml`).
#[cfg(windows)]
const STARTUP_TASK: &str = "DesktopShepherdStartup";

/// Whether this copy runs from its Store (MSIX) package.
pub fn is_packaged() -> bool {
    #[cfg(windows)]
    {
        static PACKAGED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *PACKAGED.get_or_init(|| {
            use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
            let mut len = 0u32;
            // APPMODEL_ERROR_NO_PACKAGE (15700) when not packaged; ERROR_INSUFFICIENT_BUFFER (122)
            // when packaged (we only asked for the length).
            let r = unsafe { GetCurrentPackageFullName(&mut len, windows::core::PWSTR::null()) };
            r.0 == 122
        })
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Turns the package's startup task on or off ("Start with Windows"). On a helper thread: it
/// waits for Windows. If the person turned it off in Windows' Startup apps, Windows keeps it off
/// (only they can turn it back on there).
pub fn set_startup_task(on: bool) {
    #[cfg(windows)]
    {
        let _ = std::thread::Builder::new().name("startup-task".into()).spawn(move || {
            use windows::ApplicationModel::{StartupTask, StartupTaskState};
            use windows::core::HSTRING;
            let Ok(task) = StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK)).and_then(|op| op.get()) else {
                crate::storage::log_line("store: startup task not found");
                return;
            };
            let state = task.State().unwrap_or(StartupTaskState::Disabled);
            if on && state != StartupTaskState::Enabled && state != StartupTaskState::EnabledByPolicy {
                let now = task.RequestEnableAsync().and_then(|op| op.get());
                crate::storage::log_line(&format!("store: start with Windows -> {:?}", now.map(|s| s.0)));
            } else if !on && state == StartupTaskState::Enabled {
                let _ = task.Disable();
                crate::storage::log_line("store: start with Windows off");
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = on;
    }
}
