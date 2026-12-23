//! The Computer widget (saved as "laptop"): battery, Wi-Fi, Bluetooth devices, name, Windows version, uptime.

use super::*;
use super::netinfo::read_addresses;
use super::sysmon::level_color_base;

#[derive(Clone, Default)]
struct LaptopInfo {
    /// The first reading of the slower values has arrived (until then they are only blanks).
    read: bool,
    /// The optional lines this reading was made for (bits as in COMPUTER_WANT).
    read_for: u32,
    /// Battery: percent, what it is doing, minutes left (if Windows knows). None = no battery.
    battery: Option<(u8, Power, Option<u32>)>,
    /// Connection: Some((wired, link speed in bit/s)) when a network adapter is connected, None = not connected.
    connection: Option<(bool, u64)>,
    /// Bluetooth: None = no Bluetooth, Some((on, connected device names)).
    bluetooth: Option<(bool, Vec<String>)>,
    /// Connected Bluetooth devices that report a battery: (name, percent). Read every 5 minutes.
    bt_batteries: Vec<(String, u8)>,
    /// Connected networks: (name, IPv4 address, Wi-Fi).
    addresses: Vec<(String, String, bool)>,
    /// Windows waits for a restart to finish updates.
    restart: bool,
    /// Power mode ("Balanced"...).
    power: Option<String>,
    /// Each screen: "2560×1440 · 165 Hz".
    screens: Vec<String>,
    /// Default sound output.
    sound: Option<String>,
    /// Default sound input (microphone).
    sound_in: Option<String>,
    /// Battery health in percent (laptops).
    battery_health: Option<u8>,
}

/// Last reading (and when), Wi-Fi/Bluetooth read on a helper thread at most every 30 s while a laptop widget shows
/// (the battery is a cheap call, read directly).
static LAPTOP: std::sync::Mutex<Option<(std::time::Instant, LaptopInfo)>> = std::sync::Mutex::new(None);
/// Reads Wi-Fi and Bluetooth every 30 s on one long-lived thread while a laptop widget shows.
static LAPTOP_POLL: Poller = Poller::new();


/// What the battery is doing.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Power {
    #[default]
    OnBattery,
    Charging,
    Charged,
    /// On the mains but not filling up (many laptops hold at 80 % to spare the battery).
    PluggedIn,
}

/// From Windows' numbers: `ac_line` 1 = on the mains; `flag` bit 8 = the battery is charging.
fn power_state(ac_line: u8, flag: u8, percent: u8) -> Power {
    if ac_line != 1 && flag & 8 == 0 {
        Power::OnBattery
    } else if percent >= 100 {
        Power::Charged
    } else if flag & 8 != 0 {
        Power::Charging
    } else {
        Power::PluggedIn
    }
}

#[cfg(windows)]
fn read_battery() -> Option<(u8, Power, Option<u32>)> {
    let mut battery = None;
    unsafe {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut s = SYSTEM_POWER_STATUS::default();
        // BatteryFlag 128 = no battery, 255 = unknown.
        if GetSystemPowerStatus(&mut s).is_ok() && s.BatteryFlag != 128 && s.BatteryFlag != 255 && s.BatteryLifePercent <= 100 {
            let left = (s.BatteryLifeTime != u32::MAX).then(|| s.BatteryLifeTime / 60);
            battery = Some((s.BatteryLifePercent, power_state(s.ACLineStatus, s.BatteryFlag, s.BatteryLifePercent), left));
        }
    }
    battery
}
#[cfg(not(windows))]
fn read_battery() -> Option<(u8, Power, Option<u32>)> {
    None
}

/// The connected network adapter: (wired, link speed in bit/s). Wired wins when both are up. Read
/// from the interface table only (no WLAN calls: those need location permission on Windows 11).
#[cfg(windows)]
fn read_connection() -> Option<(bool, u64)> {
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) }.0 != 0 || table.is_null() {
        return None;
    }
    let mut wired: Option<u64> = None;
    let mut wifi: Option<u64> = None;
    unsafe {
        let n = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), n);
        for row in rows {
            // Flag bits: 0 hardware interface, 7 end-point interface. MediaConnectState 1 = connected.
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            if row.OperStatus != IfOperStatusUp || row.MediaConnectState.0 != 1 || flags & 1 == 0 || flags & 0x80 != 0 {
                continue;
            }
            let speed = row.ReceiveLinkSpeed;
            let slot = match row.Type {
                6 => &mut wired,
                71 => &mut wifi,
                _ => continue,
            };
            *slot = Some(slot.map_or(speed, |s| s.max(speed)));
        }
        FreeMibTable(table as *const core::ffi::c_void);
    }
    wired.map(|s| (true, s)).or(wifi.map(|s| (false, s)))
}
#[cfg(not(windows))]
fn read_connection() -> Option<(bool, u64)> {
    None
}

/// "1 Gb/s", "866 Mb/s"… for a link speed in bit/s.
fn link_speed_text(bps: u64) -> String {
    if bps == 0 || bps == u64::MAX {
        String::new()
    } else if bps >= 1_000_000_000 {
        let g = bps as f64 / 1e9;
        if (g - g.round()).abs() < 0.05 { format!("{} Gb/s", g.round() as u64) } else { format!("{g:.1} Gb/s") }
    } else {
        format!("{} Mb/s", bps / 1_000_000)
    }
}

/// Bluetooth and the network connection: slower calls that can wake radios, so only every 30 s on a helper thread.
#[cfg(windows)]
fn read_laptop() -> LaptopInfo {
    let mut info = LaptopInfo::default();
    info.connection = read_connection();
    unsafe {
        use windows::Win32::Devices::Bluetooth::*;
        use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE};
        let params = BLUETOOTH_FIND_RADIO_PARAMS { dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 };
        let mut radio = HANDLE::default();
        if let Ok(find) = BluetoothFindFirstRadio(&params, &mut radio) {
            let on = BluetoothIsConnectable(radio).as_bool();
            let mut names = Vec::new();
            if on {
                // Only devices connected right now; no search (that would take seconds).
                let sp = BLUETOOTH_DEVICE_SEARCH_PARAMS {
                    dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
                    fReturnAuthenticated: BOOL(0),
                    fReturnRemembered: BOOL(0),
                    fReturnUnknown: BOOL(0),
                    fReturnConnected: BOOL(1),
                    fIssueInquiry: BOOL(0),
                    cTimeoutMultiplier: 0,
                    hRadio: radio,
                };
                let mut di = BLUETOOTH_DEVICE_INFO { dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
                if let Ok(df) = BluetoothFindFirstDevice(&sp, &mut di) {
                    loop {
                        if di.fConnected.as_bool() {
                            let len = di.szName.iter().position(|c| *c == 0).unwrap_or(di.szName.len());
                            names.push(String::from_utf16_lossy(&di.szName[..len]));
                        }
                        di = BLUETOOTH_DEVICE_INFO { dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
                        if BluetoothFindNextDevice(df, &mut di).is_err() || names.len() > 20 {
                            break;
                        }
                    }
                    let _ = BluetoothFindDeviceClose(df);
                }
            }
            let _ = CloseHandle(radio);
            let _ = BluetoothFindRadioClose(find);
            info.bluetooth = Some((on, names));
        }
    }
    // Connected devices, classic and Low Energy (the radio call above only sees classic ones).
    let devices = bt_devices_cached();
    if let Some((true, names)) = info.bluetooth.as_mut() {
        for (n, _) in &devices {
            if !names.contains(n) {
                names.push(n.clone());
            }
        }
    }
    info.bt_batteries = devices.into_iter().filter_map(|(n, b)| b.map(|b| (n, b))).collect();
    info.addresses = read_addresses();
    // The Computer widget's optional lines, only those switched on.
    let want = COMPUTER_WANT.lock().map(|w| w.bits(std::time::Instant::now())).unwrap_or(0);
    info.read_for = want;
    if want & 1 != 0 {
        info.restart = crate::sysinfo::restart_needed();
    }
    if want & 2 != 0 {
        info.power = crate::sysinfo::power_mode();
    }
    if want & 4 != 0 {
        info.screens = crate::sysinfo::screens();
    }
    if want & 8 != 0 {
        // Read at most every 30 s (at once after a change made from our menu).
        thread_local! {
            static SOUND: std::cell::RefCell<Option<(std::time::Instant, u32, Option<String>)>> = const { std::cell::RefCell::new(None) };
        }
        info.sound = {
            SOUND.with(|s| {
                let mut s = s.borrow_mut();
                let generation = crate::audio::change_generation();
                if s.as_ref().map(|(at, g, _)| *g != generation || at.elapsed() >= Duration::from_secs(30)).unwrap_or(true) {
                    *s = Some((std::time::Instant::now(), generation, crate::sysinfo::sound_output()));
                }
                s.as_ref().and_then(|(_, _, n)| n.clone())
            })
        };
    }
    if want & 32 != 0 {
        // One long-lived enumerator on the poller thread; read at most every 30 s.
        thread_local! {
            static SOUND_IN: std::cell::RefCell<Option<(std::time::Instant, u32, Option<String>)>> = const { std::cell::RefCell::new(None) };
        }
        info.sound_in = SOUND_IN.with(|s| {
            let mut s = s.borrow_mut();
            let generation = crate::audio::change_generation();
            if s.as_ref().map(|(at, g, _)| *g != generation || at.elapsed() >= Duration::from_secs(30)).unwrap_or(true) {
                *s = Some((std::time::Instant::now(), generation, crate::sysinfo::sound_input()));
            }
            s.as_ref().and_then(|(_, _, n)| n.clone())
        });
    }
    if want & 16 != 0 && read_battery().is_some() {
        // Changes slowly: every 10 minutes is plenty.
        thread_local! {
            static HEALTH: std::cell::RefCell<Option<(std::time::Instant, Option<u8>)>> = const { std::cell::RefCell::new(None) };
        }
        info.battery_health = HEALTH.with(|h| {
            let mut h = h.borrow_mut();
            if h.as_ref().map(|(at, _)| at.elapsed() >= Duration::from_secs(600)).unwrap_or(true) {
                *h = Some((std::time::Instant::now(), crate::sysinfo::battery_health()));
            }
            h.as_ref().and_then(|(_, v)| *v)
        });
    }
    info
}
#[cfg(not(windows))]
fn read_laptop() -> LaptopInfo {
    LaptopInfo::default()
}

/// The last reading, for a widget that is being drawn. `new_line`: it wants a line nobody wanted
/// until now, so read again at once instead of at the next round.
fn laptop_now(new_line: bool) -> LaptopInfo {
    let current = LAPTOP.lock().ok().and_then(|g| g.clone());
    LAPTOP_POLL.ask("laptop-status", Duration::from_secs(30), || {
        let info = read_laptop();
        if let Ok(mut g) = LAPTOP.lock() {
            *g = Some((std::time::Instant::now(), info));
        }
    });
    if new_line {
        LAPTOP_POLL.wake();
    }
    let read = current.is_some();
    let mut info = current.map(|(_, i)| i).unwrap_or_default();
    info.read = read;
    info.battery = read_battery();
    info
}

/// One status line: icon, text, and a small detail on the right.
fn status_line(ui: &mut Ui, icon: char, text: &str, detail: &str, color: Color32, sc: f32) {
    ui.horizontal(|ui| {
        ui.add_sized([24.0 * sc, 22.0 * sc], egui::Label::new(egui::RichText::new(icon.to_string()).size(17.0 * sc).color(crate::ink::adapt(color))));
        ui.add(egui::Label::new(egui::RichText::new(text).size(13.5 * sc).color(crate::ink::gray(235))).truncate());
        if !detail.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // (Bright enough to read on any wallpaper: just a little softer than the main text.)
                ui.label(egui::RichText::new(detail).size(13.0 * sc).color(crate::ink::gray(220)));
            });
        }
    });
}

/// A status line that opens a list when clicked (the sound lines): a soft highlight and a
/// pointing hand while the mouse is over it. True when it was clicked.
fn clickable_line(ui: &mut Ui, id: &str, icon: char, text: &str, color: Color32, sc: f32, hint: &str) -> bool {
    let row = ui.horizontal(|ui| {
        ui.add_sized([24.0 * sc, 22.0 * sc], egui::Label::new(egui::RichText::new(icon.to_string()).size(17.0 * sc).color(crate::ink::adapt(color))));
        ui.add(egui::Label::new(egui::RichText::new(text).size(13.5 * sc).color(crate::ink::gray(235))).truncate());
    });
    let mut rect = row.response.rect;
    rect.max.x = rect.max.x.max(ui.max_rect().right());
    let r = ui.interact(rect, ui.id().with(id), egui::Sense::click());
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(rect, 4.0, Color32::from_white_alpha(28));
    }
    r.on_hover_text(hint).clicked()
}

/// The room of a line not read yet, so the lines below don't move when it arrives.
fn blank_line(ui: &mut Ui, sc: f32) {
    ui.horizontal(|ui| ui.allocate_exact_size(egui::vec2(24.0 * sc, 22.0 * sc), Sense::hover()));
}

pub(super) struct Laptop;

/// The Computer widget's lines that can be turned on or off: data key, label, shown by default.
pub(super) const COMPUTER_LINES: [(&str, &str, bool); 16] = [
    ("show_name", "Computer name", true),
    ("show_user", "Signed-in user", false),
    ("show_uptime", "Time since Windows started", true),
    ("show_windows", "Windows version", false),
    ("show_hardware", "Processor, memory and graphics", false),
    ("show_restart", "Restart needed for updates (only when it is)", true),
    ("show_power", "Power mode", false),
    ("show_battery", "Battery (when the computer has one)", true),
    ("show_battery_health", "Battery health (laptops)", false),
    ("show_network", "Network connection", true),
    ("show_addresses", "Address of each connected network", true),
    ("show_screens", "Screens", false),
    ("show_sound", "Sound output", false),
    ("show_sound_in", "Sound input (microphone)", false),
    ("show_bluetooth", "Bluetooth", true),
    ("show_bt_batteries", "Bluetooth devices' batteries", true),
];

/// Which slower readings the shown Computer widgets want (bits: 1 restart, 2 power, 4 screens,
/// 8 sound, 16 battery health, 32 sound input), so lines that are off cost nothing. There can be several widgets
/// with different lines on, so each bit remembers when any of them last asked for it.
static COMPUTER_WANT: std::sync::Mutex<Wanted> = std::sync::Mutex::new(Wanted([None; 6]));

/// A wish lasts this long after the last widget drew with it (a shown one draws every 5 s).
const WANT_FOR: Duration = Duration::from_secs(20);

struct Wanted([Option<std::time::Instant>; 6]);

impl Wanted {
    /// A widget drawn at `now` wants `bits`. True if one of them was not wanted until now.
    fn ask(&mut self, bits: u32, now: std::time::Instant) -> bool {
        let new = bits & !self.bits(now) != 0;
        for (i, at) in self.0.iter_mut().enumerate() {
            if bits & (1 << i) != 0 {
                *at = Some(now);
            }
        }
        new
    }

    /// Everything some widget wanted lately.
    fn bits(&self, now: std::time::Instant) -> u32 {
        self.0.iter().enumerate().filter(|(_, at)| at.is_some_and(|at| now.saturating_duration_since(at) < WANT_FOR)).fold(0, |a, (i, _)| a | (1 << i))
    }
}

/// This computer's name (as on the network).
#[cfg(windows)]
pub(super) fn computer_name() -> String {
    use windows::core::PWSTR;
    use windows::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    if unsafe { GetComputerNameExW(ComputerNameDnsHostname, PWSTR(buf.as_mut_ptr()), &mut len) }.is_ok() {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    }
}
#[cfg(not(windows))]
pub(super) fn computer_name() -> String {
    String::new()
}

/// "Windows 11 · 24H2 · build 26100.2454" (read once; it only changes with an update and a restart).
#[cfg(windows)]
pub(super) fn windows_version() -> String {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
    let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let text = |name: PCWSTR| -> String {
        let mut buf = [0u16; 128];
        let mut size = (buf.len() * 2) as u32;
        if unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)) }.is_ok() {
            String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
        } else {
            String::new()
        }
    };
    let build = text(w!("CurrentBuild"));
    let release = text(w!("DisplayVersion"));
    let mut ubr: u32 = 0;
    let mut size = 4u32;
    let has_ubr = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("UBR"), RRF_RT_REG_DWORD, None, Some(&mut ubr as *mut u32 as *mut _), Some(&mut size)) }.is_ok();
    // (The registry's product name still says "Windows 10" on Windows 11: the build number tells.)
    let name = if build.parse::<u32>().map(|b| b >= 22000).unwrap_or(false) { "Windows 11" } else { "Windows 10" };
    let build = if has_ubr { format!("{build}.{ubr}") } else { build };
    [name.to_string(), release, crate::i18n::tf("build {}", &[&build])].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}
#[cfg(not(windows))]
pub(super) fn windows_version() -> String {
    String::new()
}

/// How long Windows has been running: "3 d 4 h", "5 h 12 min", "8 min".
pub(super) fn uptime_text() -> String {
    #[cfg(windows)]
    let secs = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
    #[cfg(not(windows))]
    let secs = 0u64;
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        tf("{} d {} h", &[&d, &h])
    } else if h > 0 {
        tf("{} h {} min", &[&h, &m])
    } else {
        tf("{} min", &[&m])
    }
}

impl DeskWidget for Laptop {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let on = |key: &str| COMPUTER_LINES.iter().find(|l| l.0 == key).map(|l| data_bool(data, key, l.2)).unwrap_or(true);
        // Tell the reader which optional lines are wanted (bits as in COMPUTER_WANT).
        let want = [("show_restart", 1u32), ("show_power", 2), ("show_screens", 4), ("show_sound", 8), ("show_battery_health", 16), ("show_sound_in", 32)].iter().filter(|(k, _)| on(k)).fold(0, |a, (_, b)| a | b);
        let new_line = COMPUTER_WANT.lock().map(|mut w| w.ask(want, std::time::Instant::now())).unwrap_or(false);
        let info = laptop_now(new_line);
        let sc = text_scale(data);
        let base = has_accent(data).then(|| widget_accent(data, Color32::WHITE));
        let blue = widget_accent(data, Color32::from_rgb(110, 190, 255));
        ui.add_space(2.0);
        if on("show_name") {
            static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            status_line(ui, '\u{E7F8}', NAME.get_or_init(computer_name), "", blue, sc);
        }
        #[cfg(windows)]
        if on("show_user") {
            status_line(ui, '\u{E77B}', &crate::sysinfo::user_name(), "", blue, sc);
        }
        if on("show_uptime") {
            status_line(ui, '\u{E823}', t("Running for"), &uptime_text(), blue, sc);
        }
        if on("show_windows") {
            static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            status_line(ui, '\u{E770}', VERSION.get_or_init(windows_version), "", blue, sc);
        }
        #[cfg(windows)]
        if on("show_hardware") {
            static HARDWARE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            status_line(ui, '\u{E950}', HARDWARE.get_or_init(crate::sysinfo::hardware_summary), "", blue, sc);
        }
        if on("show_restart") && info.restart {
            status_line(ui, '\u{E777}', t("Restart to finish updates"), "", Color32::from_rgb(255, 180, 80), sc);
        }
        if let (true, Some(mode)) = (on("show_power"), &info.power) {
            status_line(ui, '\u{E945}', t("Power mode"), mode, blue, sc);
        }
        // The battery only on computers that have one (a desktop PC shows nothing here).
        if let (true, Some((pct, power, left))) = (on("show_battery"), info.battery) {
            let icon = if matches!(power, Power::Charging | Power::Charged) { '\u{E83E}' } else { '\u{E83F}' };
            let detail = match (power, left) {
                (Power::Charged, _) => t("charged").to_string(),
                (Power::Charging, _) => t("charging").to_string(),
                (Power::PluggedIn, _) => t("plugged in").to_string(),
                (Power::OnBattery, Some(m)) => tf("{}h {}m left", &[&(m / 60), &format!("{:02}", m % 60)]),
                (Power::OnBattery, None) => String::new(),
            };
            status_line(ui, icon, &tf("Battery {} %", &[&pct]), &detail, level_color_base(1.0 - pct as f32 / 100.0, base), sc);
            // The charge as a bar.
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
            ui.painter().rect_filled(r, 3.0, crate::ink::white_alpha(28));
            let mut fill = r;
            fill.set_width(r.width() * pct as f32 / 100.0);
            ui.painter().rect_filled(fill, 3.0, if pct <= 15 { Color32::from_rgb(255, 110, 100) } else { base.unwrap_or(Color32::from_rgb(110, 210, 120)) });
            ui.add_space(4.0);
        }
        // How much the battery holds compared with when it was new.
        if let (true, Some(h)) = (on("show_battery_health"), info.battery_health) {
            let color = if h < 60 { Color32::from_rgb(255, 180, 80) } else { blue };
            status_line(ui, '\u{E83F}', t("Battery health"), &format!("{h} %"), color, sc);
        }
        if on("show_network") && !info.read {
            blank_line(ui, sc);
        } else if on("show_network") {
            match info.connection {
                Some((true, speed)) => status_line(ui, '\u{E839}', t("Wired network"), &link_speed_text(speed), blue, sc),
                Some((false, speed)) => status_line(ui, '\u{E701}', t("Wi-Fi"), &link_speed_text(speed), blue, sc),
                None => status_line(ui, '\u{EB5E}', t("Not connected"), "", crate::ink::gray(170), sc),
            }
        }
        // Each connected network with its address ("Ethernet 2   192.168.1.20").
        if on("show_addresses") {
            for (name, ip, wifi) in &info.addresses {
                status_line(ui, if *wifi { '\u{E701}' } else { '\u{E839}' }, name, ip, blue, sc);
            }
        }
        if on("show_screens") {
            for (i, s) in info.screens.iter().enumerate() {
                status_line(ui, '\u{E7F4}', &tf("Screen {}", &[&(i + 1)]), s, blue, sc);
            }
        }
        if let (true, Some(name)) = (on("show_sound"), &info.sound) {
            if clickable_line(ui, "sound_out", '\u{E767}', name, blue, sc, t("Click to choose the sound output")) {
                super::request_sound_menu(false);
            }
        }
        if let (true, Some(name)) = (on("show_sound_in"), &info.sound_in) {
            if clickable_line(ui, "sound_in", '\u{E720}', name, blue, sc, t("Click to choose the sound input")) {
                super::request_sound_menu(true);
            }
        }
        // Each device once: one that reports its battery shows with it (below), the others as
        // "connected" here.
        let batteries_shown = on("show_bt_batteries") && !info.bt_batteries.is_empty();
        if on("show_bluetooth") && !info.read {
            blank_line(ui, sc);
        } else if on("show_bluetooth") {
            let without_battery: Vec<&String> = match &info.bluetooth {
                Some((true, names)) => names.iter().filter(|n| !on("show_bt_batteries") || !info.bt_batteries.iter().any(|(b, _)| b == *n)).collect(),
                _ => Vec::new(),
            };
            match &info.bluetooth {
                Some((true, _)) if !without_battery.is_empty() => {
                    let names: Vec<&str> = without_battery.iter().map(|s| s.as_str()).collect();
                    status_line(ui, '\u{E702}', &names.join(", "), t("connected"), blue, sc)
                }
                // Everything connected shows with its battery below.
                Some((true, _)) if batteries_shown => {}
                Some((true, _)) => status_line(ui, '\u{E702}', t("Bluetooth on"), t("nothing connected"), blue, sc),
                Some((false, _)) => status_line(ui, '\u{E702}', t("Bluetooth off"), "", crate::ink::gray(150), sc),
                None => status_line(ui, '\u{E702}', t("No Bluetooth"), "", crate::ink::gray(140), sc),
            }
        }
        if on("show_bt_batteries") {
            for (name, pct) in &info.bt_batteries {
                let color = if *pct <= 20 { Color32::from_rgb(255, 110, 100) } else { blue };
                status_line(ui, bt_device_icon(name), name, &format!("{pct} %"), color, sc);
            }
        }
        // (The time since start changes by the minute; the rest is read every 30 s. The first
        // reading, and one for a newly ticked line, is looked for sooner.)
        let waiting = !info.read || want & !info.read_for != 0;
        WidgetOutput { changed: false, repaint_after: Some(Duration::from_secs(if waiting { 1 } else { 5 })) }
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        ui.label(egui::RichText::new(t("Show")).strong());
        for (key, label, default) in COMPUTER_LINES {
            // Small headings, so the long list reads in parts.
            let heading = match key {
                "show_name" => Some(t("System")),
                "show_power" => Some(t("Power")),
                "show_network" => Some(t("Network")),
                "show_screens" => Some(t("Devices")),
                _ => None,
            };
            if let Some(h) = heading {
                ui.label(egui::RichText::new(h).size(13.0).color(crate::theme::soft()));
            }
            let mut v = data_bool(data, key, default);
            if ui.checkbox(&mut v, t(label)).changed() {
                data[key] = json!(v);
                changed = true;
            }
        }
        ui.separator();
        changed |= look_settings(ui, data, true);
        changed
    }
}


/// Last reading of connected Bluetooth devices (name, battery) and when: read at most once a
/// minute, on the laptop Poller thread.
#[cfg(windows)]
static BT_DEVICES: std::sync::Mutex<Option<(std::time::Instant, Vec<(String, Option<u8>)>)>> = std::sync::Mutex::new(None);

#[cfg(windows)]
fn bt_devices_cached() -> Vec<(String, Option<u8>)> {
    let stale = BT_DEVICES.lock().ok().map(|g| g.as_ref().map(|(t, _)| t.elapsed() >= Duration::from_secs(60)).unwrap_or(true)).unwrap_or(false);
    if stale {
        let rows = std::panic::catch_unwind(read_bt_devices).unwrap_or_default();
        if let Ok(mut g) = BT_DEVICES.lock() {
            *g = Some((std::time::Instant::now(), rows));
        }
    }
    BT_DEVICES.lock().ok().and_then(|g| g.as_ref().map(|(_, r)| r.clone())).unwrap_or_default()
}
#[cfg(not(windows))]
fn bt_devices_cached() -> Vec<(String, Option<u8>)> {
    Vec::new()
}

fn bt_device_icon(name: &str) -> char {
    let n = name.to_lowercase();
    if ["mouse", "mx master", "mx anywhere", "trackpad"].iter().any(|k| n.contains(k)) {
        '\u{E962}'
    } else if n.contains("keyboard") || n.contains("keys") || n.contains("teclado") {
        '\u{E765}'
    } else if ["head", "buds", "airpods", "wh-", "wf-", "earphone", "pods", "auricular"].iter().any(|k| n.contains(k)) {
        '\u{E7F6}'
    } else {
        '\u{E702}'
    }
}

/// Moves the song to `secs` on a helper thread (the player answers when it likes).

/// Connected Bluetooth devices, classic and Low Energy (controllers, mice, keyboards, headphones),
/// with their battery when they report one (as Settings > Bluetooth & devices shows it). Both come
/// from Windows' device list: the battery property and "connected" live on each device. Any error
/// gives no rows. Read on the laptop Poller thread, at most every 5 minutes for batteries.
#[cfg(windows)]
pub(super) fn read_bt_devices() -> Vec<(String, Option<u8>)> {
    use windows::core::{Interface, HSTRING};
    use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
    use windows::Foundation::Collections::IIterable;
    use windows::Foundation::IReference;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2"; // DEVPKEY_Bluetooth_Battery
    const CONNECTED: &str = "{83DA6326-97A6-4088-9453-A1923F573B29} 15"; // DEVPKEY_Device_IsConnected
    thread_local! {
        /// COM is started once for this thread; the list of requested properties is kept too.
        static READY: std::cell::RefCell<Option<IIterable<HSTRING>>> = const { std::cell::RefCell::new(None) };
    }
    let props = READY.with(|r| {
        let mut r = r.borrow_mut();
        if r.is_none() {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            // The device values to ask for, as a WinRT list.
            *r = IIterable::<HSTRING>::try_from(vec![HSTRING::from(BATTERY), HSTRING::from(CONNECTED)]).ok();
        }
        r.clone()
    });
    let Some(props) = props else { return Vec::new() };
    let (battery_key, connected_key) = (HSTRING::from(BATTERY), HSTRING::from(CONNECTED));
    // Bluetooth devices in the device tree: classic ones (BTHENUM\...) and Low Energy ones (BTHLE\...).
    // (AQS doesn't take the backslash here: the prefixes are matched loosely, then checked below.)
    let filter = HSTRING::from("System.Devices.DeviceInstanceId:~<\"BTHLE\" OR System.Devices.DeviceInstanceId:~<\"BTHENUM\"");
    let Ok(op) = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&filter, &props, DeviceInformationKind::Device) else { return Vec::new() };
    let Ok(list) = op.get() else { return Vec::new() };
    let mut rows: Vec<(String, Option<u8>)> = Vec::new();
    for d in list {
        // The device itself ("BTHLE\Dev_…", "BTHENUM\…"), not the parts Windows lists under a Low
        // Energy device ("BTHLEDevice\…": "GATT compliant HID device" and the like).
        let id = d.Id().map(|i| i.to_string().to_uppercase()).unwrap_or_default();
        if !(id.starts_with("BTHLE\\DEV_") || id.starts_with("BTHENUM\\")) {
            continue;
        }
        let Ok(map) = d.Properties() else { continue };
        let connected = map.Lookup(&connected_key).ok().and_then(|v| v.cast::<IReference<bool>>().ok()).and_then(|r| r.Value().ok()).unwrap_or(false);
        if !connected {
            continue;
        }
        let battery = map.Lookup(&battery_key).ok().and_then(|v| v.cast::<IReference<u8>>().ok()).and_then(|r| r.Value().ok()).filter(|p| *p <= 100);
        let name = d.Name().map(|n| n.to_string()).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        // One device can have several entries (a headset's audio parts): keep one, with a battery if any has it.
        match rows.iter_mut().find(|(n, _)| *n == name) {
            Some(row) => {
                if row.1.is_none() {
                    row.1 = battery;
                }
            }
            None => rows.push((name, battery)),
        }
        if rows.len() >= 12 {
            break;
        }
    }
    rows
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugged_in_is_not_the_same_as_charging() {
        assert_eq!(power_state(0, 1, 80), Power::OnBattery);
        assert_eq!(power_state(1, 8 | 1, 50), Power::Charging);
        assert_eq!(power_state(1, 1, 80), Power::PluggedIn);
        assert_eq!(power_state(1, 1, 100), Power::Charged);
        // "Unknown" mains state, yet Windows says it charges.
        assert_eq!(power_state(255, 8, 40), Power::Charging);
    }

    #[test]
    fn two_widgets_add_up_and_old_wishes_fade() {
        let start = std::time::Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut w = Wanted([None; 6]);
        assert!(w.ask(1 | 4, at(0)));
        assert!(w.ask(2, at(1)));
        assert_eq!(w.bits(at(1)), 1 | 2 | 4);
        assert!(!w.ask(1 | 4, at(5)));
        assert!(!w.ask(2, at(6)));
        // The second widget is gone: its line is no longer read, the first one's still are.
        w.ask(1 | 4, at(30));
        assert_eq!(w.bits(at(30)), 1 | 4);
        assert_eq!(w.bits(at(60)), 0);
    }
}
