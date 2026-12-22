//! Extra facts about the computer for the Computer widget: restart needed for updates, power
//! mode, signed-in user, hardware summary, sound output, screens and battery health.
//!
//! All read without special permissions. Things that never change while Windows runs (hardware)
//! are read once; the rest by the widget's long-lived poller thread (`widgets.rs`), which keeps
//! its Windows objects (the audio device list) instead of making new ones for each reading.

#![cfg(windows)]

use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ};

/// The registry keys (under HKEY_LOCAL_MACHINE) whose presence means Windows waits for a restart
/// to finish installing updates: only Windows Update's own marker, the one behind "Restart
/// required" in Settings > Windows Update. (Not the component servicing "RebootPending" key:
/// Windows' automatic system-file repair check sets it at every start, so it claimed a restart was
/// needed right after one.)
const RESTART_MARKERS: &[&str] = &["SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired"];

/// The rule behind `restart_needed`, given a way to tell whether a key exists (pure, tested).
fn restart_needed_by(exists: impl Fn(&str) -> bool) -> bool {
    RESTART_MARKERS.iter().any(|p| exists(p))
}

/// Whether Windows is waiting for a restart to finish installing updates (see `RESTART_MARKERS`).
pub fn restart_needed() -> bool {
    restart_needed_by(|path| unsafe {
        let wide = windows::core::HSTRING::from(path);
        let mut k = HKEY::default();
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(wide.as_ptr()), 0, KEY_READ, &mut k).is_ok();
        if ok {
            let _ = RegCloseKey(k);
        }
        ok
    })
}

/// Windows' power mode (Settings > System > Power): "Best performance", "Balanced", "Best power
/// efficiency", with "energy saver" when that is on. None when Windows doesn't say.
pub fn power_mode() -> Option<String> {
    use crate::i18n::t;
    use windows::core::GUID;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // powrprof.dll is loaded and the function looked up once; the pointer stays valid (the library is never unloaded).
    type OverlayFn = extern "system" fn(*mut GUID) -> u32;
    static OVERLAY_FN: std::sync::OnceLock<Option<OverlayFn>> = std::sync::OnceLock::new();
    let f = (*OVERLAY_FN.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("powrprof.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let f = GetProcAddress(lib, windows::core::s!("PowerGetEffectiveOverlayScheme"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, OverlayFn>(f))
    }))?;
    let mode = {
        let mut g = GUID::zeroed();
        if f(&mut g) != 0 {
            return None;
        }
        match g.to_u128() {
            0 => t("Balanced"),
            0xded574b5_45a0_4f42_8737_46345c09c238 => t("Best performance"),
            0x961cc777_2547_4f9d_8174_7d86181b8a7a => t("Best power efficiency"),
            0x3af9b8d9_7c97_431d_ad78_34a8bfea439f => t("Better performance"),
            _ => return None,
        }
    };
    let mut s = SYSTEM_POWER_STATUS::default();
    let saver = unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.SystemStatusFlag == 1;
    Some(if saver { format!("{mode} · {}", t("energy saver")) } else { mode.to_string() })
}

/// The signed-in Windows account's name.
pub fn user_name() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}

/// "AMD Ryzen 9 7950X · 64 GB · NVIDIA GeForce RTX 4080" (processor, memory, main graphics card).
/// Read once (call it once and keep the result).
pub fn hardware_summary() -> String {
    let mut parts = Vec::new();
    // Processor, as Windows names it.
    unsafe {
        let mut buf = [0u16; 128];
        let mut size = (buf.len() * 2) as u32;
        if RegGetValueW(HKEY_LOCAL_MACHINE, w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"), w!("ProcessorNameString"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)).is_ok() {
            let cpu = String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)]);
            // "AMD Ryzen 9 7950X 16-Core Processor" -> "AMD Ryzen 9 7950X"
            let cpu = cpu.split_whitespace().take_while(|w| !w.ends_with("-Core") && *w != "Processor" && *w != "with" && !w.starts_with('@')).collect::<Vec<_>>().join(" ");
            if !cpu.is_empty() {
                parts.push(cpu.replace("(R)", "").replace("(TM)", ""));
            }
        }
    }
    // Memory installed.
    let mut kb: u64 = 0;
    if unsafe { windows::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory(&mut kb) }.is_ok() && kb > 0 {
        parts.push(format!("{} GB", (kb as f64 / 1024.0 / 1024.0).round()));
    }
    // The graphics card with the most memory of its own (not Windows' software one).
    unsafe {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
        if let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut best: Option<(usize, String)> = None;
            let mut i = 0;
            while let Ok(a) = f.EnumAdapters1(i) {
                i += 1;
                if let Ok(d) = a.GetDesc1() {
                    if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                        continue;
                    }
                    let name = String::from_utf16_lossy(&d.Description[..d.Description.iter().position(|c| *c == 0).unwrap_or(0)]);
                    if best.as_ref().map(|b| d.DedicatedVideoMemory > b.0).unwrap_or(true) {
                        best = Some((d.DedicatedVideoMemory, name));
                    }
                }
                if i > 8 {
                    break;
                }
            }
            if let Some((_, name)) = best {
                parts.push(name.trim().to_string());
            }
        }
    }
    parts.join(" · ")
}

/// The default sound output's name ("Speakers (Realtek)"). Call on the poller thread only: the
/// audio device list is made once there and kept.
pub fn sound_output() -> Option<String> {
    default_sound_device(false)
}

/// The default sound input's name ("Microphone (USB Audio)"); same rules as `sound_output`.
pub fn sound_input() -> Option<String> {
    default_sound_device(true)
}

fn default_sound_device(input: bool) -> Option<String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::{eCapture, eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};
    thread_local! {
        static DEVICES: std::cell::RefCell<Option<IMMDeviceEnumerator>> = const { std::cell::RefCell::new(None) };
    }
    DEVICES.with(|d| {
        let mut d = d.borrow_mut();
        if d.is_none() {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                *d = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
            }
        }
        let e = d.as_ref()?;
        unsafe {
            let dev = e.GetDefaultAudioEndpoint(if input { eCapture } else { eRender }, eConsole).ok()?;
            let store = dev.OpenPropertyStore(STGM_READ).ok()?;
            let v = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
            let s = windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc(&v).ok()?;
            let name = s.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(s.0 as *const _));
            (!name.is_empty()).then_some(name)
        }
    })
}

/// Each screen in use: "2560×1440 · 165 Hz".
pub fn screens() -> Vec<String> {
    use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, EnumDisplaySettingsW, DEVMODEW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, ENUM_CURRENT_SETTINGS};
    let mut out = Vec::new();
    unsafe {
        for i in 0..16u32 {
            let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(PCWSTR::null(), i, &mut dd, 0).as_bool() {
                break;
            }
            if dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
                continue;
            }
            let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
            if EnumDisplaySettingsW(PCWSTR(dd.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
                out.push(format!("{}×{} · {} Hz", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency));
            }
        }
    }
    out
}

/// How much the battery holds now compared with when it was new (percent), for laptops. None
/// without a battery or when the battery doesn't say.
pub fn battery_health() -> Option<u8> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows::Win32::System::Power::{BatteryInformation, BATTERY_INFORMATION, BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_TAG};
    use windows::Win32::System::IO::DeviceIoControl;
    // GUID_DEVCLASS_BATTERY
    const BATTERY_CLASS: windows::core::GUID = windows::core::GUID::from_u128(0x72631e54_78a4_11d0_bcf7_00aa00b7b32a);
    unsafe {
        let set = SetupDiGetClassDevsW(Some(&BATTERY_CLASS), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).ok()?;
        let mut result = None;
        let mut ifd = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
        if SetupDiEnumDeviceInterfaces(set, None, &BATTERY_CLASS, 0, &mut ifd).is_ok() {
            let mut need = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &ifd, None, 0, Some(&mut need), None);
            if need > 0 && need < 4096 {
                let mut buf = vec![0u64; (need as usize).div_ceil(8)];
                let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(set, &ifd, Some(detail), need, None, None).is_ok() {
                    let path = PCWSTR((*detail).DevicePath.as_ptr());
                    if let Ok(h) = CreateFileW(path, (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) {
                        let mut tag = 0u32;
                        let wait = 0u32;
                        let mut got = 0u32;
                        if DeviceIoControl(h, IOCTL_BATTERY_QUERY_TAG, Some(&wait as *const u32 as *const _), 4, Some(&mut tag as *mut u32 as *mut _), 4, Some(&mut got), None).is_ok() && tag != 0 {
                            let q = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: BatteryInformation, AtRate: 0 };
                            let mut bi = BATTERY_INFORMATION::default();
                            if DeviceIoControl(
                                h,
                                IOCTL_BATTERY_QUERY_INFORMATION,
                                Some(&q as *const _ as *const _),
                                std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                                Some(&mut bi as *mut _ as *mut _),
                                std::mem::size_of::<BATTERY_INFORMATION>() as u32,
                                Some(&mut got),
                                None,
                            )
                            .is_ok()
                                && bi.DesignedCapacity > 0
                                && bi.FullChargedCapacity > 0
                            {
                                result = Some(((bi.FullChargedCapacity as f64 / bi.DesignedCapacity as f64) * 100.0).round().min(100.0) as u8);
                            }
                        }
                        let _ = CloseHandle(h);
                    }
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::restart_needed_by;

    const WINDOWS_UPDATE: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired";
    const SERVICING: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Component Based Servicing\\RebootPending";

    /// Windows Update's own marker asks for a restart.
    #[test]
    fn windows_update_marker_asks_for_restart() {
        assert!(restart_needed_by(|p| p == WINDOWS_UPDATE));
    }

    /// The servicing key alone (set by Windows' repair check at every start) asks for nothing:
    /// that was the needless "Restart to finish updates" right after a restart.
    #[test]
    fn servicing_key_alone_asks_for_nothing() {
        assert!(!restart_needed_by(|p| p == SERVICING));
        assert!(!restart_needed_by(|p| p.contains("RebootPending")));
    }

    #[test]
    fn no_marker_no_restart() {
        assert!(!restart_needed_by(|_| false));
        assert!(restart_needed_by(|p| p == WINDOWS_UPDATE || p == SERVICING));
    }
}

#[cfg(test)]
mod probe {
    /// Prints what the Computer widget would show on this PC. Run by hand: --ignored --nocapture.
    #[test]
    #[ignore]
    fn show_all() {
        println!("restart needed: {}", super::restart_needed());
        println!("power mode: {:?}", super::power_mode());
        println!("user: {}", super::user_name());
        println!("hardware: {}", super::hardware_summary());
        println!("sound: {:?}", super::sound_output());
        println!("sound input: {:?}", super::sound_input());
        println!("screens: {:?}", super::screens());
        println!("battery health: {:?}", super::battery_health());
    }
}
