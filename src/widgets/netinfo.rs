//! Network information for the System monitor and Computer widgets: connection name, local and public address, Wi-Fi name, adapters.

use super::*;

/// The connection the PC uses for the internet, for the system monitor: its name as Windows shows
/// it ("Wi-Fi", "Ethernet"), the PC's address on the local network, and, only when the person
/// turned it on, the address the internet sees (asked from api.ipify.org now and then).
#[derive(Clone, Default)]
struct NetInfo {
    name: String,
    local: String,
    public: Option<String>,
    /// When the public address was last asked for, and for which local address.
    public_at: Option<(std::time::Instant, String)>,
    /// Asking for it failed: since when, and when it is tried again.
    trouble: Option<Trouble>,
}

/// How long after a failed lookup of the internet address the next one is tried.
const PUBLIC_RETRY: Duration = Duration::from_secs(5 * 60);

static NETINFO: std::sync::Mutex<Option<NetInfo>> = std::sync::Mutex::new(None);
/// Reads the connection every 30 s on one long-lived thread while a system monitor shows it.
static NETINFO_POLL: Poller = Poller::new();
/// A shown system monitor wants the internet address (its setting is on).
static PUBLIC_IP_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Windows' IPv4 adapter list as a raw buffer (8-byte aligned) to walk as `IP_ADAPTER_ADDRESSES_LH`
/// records; None when it can't be read. Shared by `read_local_address` and `read_addresses`.
#[cfg(windows)]
fn adapters_buffer(flags: windows::Win32::NetworkManagement::IpHelper::GET_ADAPTERS_ADDRESSES_FLAGS) -> Option<Vec<u64>> {
    use windows::Win32::NetworkManagement::IpHelper::{GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
    use windows::Win32::Networking::WinSock::AF_INET;
    let mut size: u32 = 16 * 1024;
    for _ in 0..3 {
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let r = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut size) };
        if r == 0 {
            return Some(buf);
        }
        if r != 111 {
            return None; // not ERROR_BUFFER_OVERFLOW: give up
        }
    }
    None
}

/// The adapter that has a gateway (the one used for the internet): its name and IPv4 address.
/// Read from Windows' adapter list only (no Wi-Fi calls, which would need location permission).
#[cfg(windows)]
pub(super) fn read_local_address() -> Option<(String, String)> {
    use windows::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let buf = adapters_buffer(flags)?;
    unsafe {
        let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !a.is_null() {
            let ad = &*a;
            // Up, not loopback (24), and with a gateway: the way to the internet.
            if ad.OperStatus == IfOperStatusUp && ad.IfType != 24 && !ad.FirstGatewayAddress.is_null() {
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let sa = (*u).Address.lpSockaddr;
                    if !sa.is_null() && (*sa).sa_family == AF_INET {
                        let sin = &*(sa as *const SOCKADDR_IN);
                        let b = sin.sin_addr.S_un.S_un_b;
                        let ip = format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4);
                        let name = ad.FriendlyName.to_string().unwrap_or_default();
                        return Some((name, ip));
                    }
                    u = (*u).Next;
                }
            }
            a = ad.Next;
        }
    }
    None
}
#[cfg(not(windows))]
pub(super) fn read_local_address() -> Option<(String, String)> {
    None
}

/// The poller's job: the local connection every time; the internet address (when wanted) at
/// most every 30 minutes, or right away after the local address changed (another network).
fn read_netinfo() {
    let (name, local) = read_local_address().unwrap_or_default();
    // The Wi-Fi network's name, only when asked for (it needs the Location permission).
    let wifi = if WIFI_NAME_WANTED.load(std::sync::atomic::Ordering::Relaxed) { Some(read_wifi_name()) } else { None };
    if let Ok(mut g) = WIFI_NAME.lock() {
        *g = wifi;
    }
    let prev = NETINFO.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    let mut info = NetInfo { name, local: local.clone(), public: prev.public.clone(), public_at: prev.public_at.clone(), trouble: prev.trouble };
    let want = PUBLIC_IP_WANTED.load(std::sync::atomic::Ordering::Relaxed);
    if !want || local.is_empty() {
        info.public = None;
        info.public_at = None;
        info.trouble = None;
    } else {
        let due = match &prev.public_at {
            // A failed lookup (no address kept) is tried again after 5 minutes, not 30.
            Some((at, for_local)) => *for_local != local || at.elapsed() >= if prev.trouble.is_none() { Duration::from_secs(30 * 60) } else { PUBLIC_RETRY },
            None => true,
        };
        if due {
            let answer = crate::net::fetch("https://api.ipify.org", 1024, Duration::from_secs(60), false);
            let offline = answer.as_ref().is_err_and(|e| e.offline());
            let got = answer.ok().map(|b| String::from_utf8_lossy(&b).trim().to_string()).filter(|s| !s.is_empty() && s.len() <= 45 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '.' || c == ':'));
            info.trouble = got.is_none().then(|| Trouble::after(prev.trouble, chrono::Local::now(), PUBLIC_RETRY, offline));
            // A failed lookup keeps the old address, as long as the PC is on the same network.
            let same_network = prev.public_at.as_ref().is_some_and(|(_, l)| *l == local);
            info.public = got.or_else(|| prev.public.clone().filter(|_| same_network));
            info.public_at = Some((std::time::Instant::now(), local));
        }
    }
    if let Ok(mut g) = NETINFO.lock() {
        *g = Some(info);
    }
}

/// The "Wi-Fi · 192.168.1.20" line (and the internet address, when on) under the network speed.
pub(super) fn netinfo_rows(ui: &mut Ui, sc: f32, show_public: bool, show_wifi: bool) {
    PUBLIC_IP_WANTED.store(show_public, std::sync::atomic::Ordering::Relaxed);
    WIFI_NAME_WANTED.store(show_wifi, std::sync::atomic::Ordering::Relaxed);
    NETINFO_POLL.ask("network-info", Duration::from_secs(30), read_netinfo);
    let Some(info) = NETINFO.lock().ok().and_then(|g| g.clone()) else { return };
    let col = crate::ink::gray(190);
    if info.local.is_empty() {
        ui.label(egui::RichText::new(t("Not connected")).size(12.0 * sc).color(col));
        return;
    }
    // "Wi-Fi · MyNetwork · 192.168.1.20" when the Wi-Fi name is shown.
    let wifi = if show_wifi { WIFI_NAME.lock().ok().and_then(|g| g.clone()) } else { None };
    match wifi {
        Some(WifiName::Name(n)) => {
            ui.label(egui::RichText::new(format!("{} · {n} · {}", info.name, info.local)).size(12.0 * sc).color(col));
        }
        Some(WifiName::NeedsLocation) => {
            ui.label(egui::RichText::new(format!("{} · {}", info.name, info.local)).size(12.0 * sc).color(col));
            ui.label(egui::RichText::new(t("Wi-Fi name: turn on Location for DesktopShepherd in Windows Settings")).size(11.0 * sc).color(crate::ink::gray(160)));
        }
        _ => {
    ui.label(egui::RichText::new(format!("{} · {}", info.name, info.local)).size(12.0 * sc).color(col));
        }
    }
    if show_public {
        let shown = info.public.unwrap_or_else(|| t("…").to_string());
        ui.label(egui::RichText::new(tf("Internet address: {}", &[&shown])).size(12.0 * sc).color(col));
        if let Some(tr) = &info.trouble {
            let what = if tr.offline { t("No connection") } else { t("Internet address not read") };
            problem_line(ui, what, tr, sc, "");
        }
    }
}

/// A shown system monitor wants the Wi-Fi network's name (its setting is on).
static WIFI_NAME_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What reading the Wi-Fi name gave: the name, "no permission" (Windows' Location setting is off
/// for this app), or nothing (not on Wi-Fi).
#[derive(Clone, PartialEq)]
enum WifiName {
    Name(String),
    NeedsLocation,
    None,
}

/// The connected Wi-Fi network's name. Windows 11 allows this only with the Location permission
/// (the app never reads the location itself and keeps nothing). The handle to Windows' Wi-Fi
/// service is opened once on the poller's thread and kept (not one per reading).
#[cfg(windows)]
fn read_wifi_name() -> WifiName {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::WiFi::{
        wlan_interface_state_connected, wlan_intf_opcode_current_connection, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface, WLAN_CONNECTION_ATTRIBUTES,
        WLAN_INTERFACE_INFO_LIST,
    };
    thread_local! {
        static HANDLE_KEPT: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }
    unsafe {
        let mut h = HANDLE(HANDLE_KEPT.with(|c| c.get()) as *mut _);
        if h.0.is_null() {
            let mut version = 0u32;
            if WlanOpenHandle(2, None, &mut version, &mut h) != 0 || h.0.is_null() {
                return WifiName::None; // no Wi-Fi service (a PC without Wi-Fi)
            }
            HANDLE_KEPT.with(|c| c.set(h.0 as isize));
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) != 0 || list.is_null() {
            return WifiName::None;
        }
        let mut out = WifiName::None;
        let n = (*list).dwNumberOfItems as usize;
        let items = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n);
        for it in items.iter().filter(|i| i.isState == wlan_interface_state_connected) {
            let mut size = 0u32;
            let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
            let r = WlanQueryInterface(h, &it.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
            if r == 5 {
                out = WifiName::NeedsLocation; // ERROR_ACCESS_DENIED: Location is off for this app
                break;
            }
            if r == 0 && !data.is_null() {
                let attrs = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                let ssid = &attrs.wlanAssociationAttributes.dot11Ssid;
                let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
                let name = String::from_utf8_lossy(&ssid.ucSSID[..len]).to_string();
                WlanFreeMemory(data);
                if !name.is_empty() {
                    out = WifiName::Name(name);
                    break;
                }
            }
        }
        WlanFreeMemory(list as *const _);
        out
    }
}
#[cfg(not(windows))]
fn read_wifi_name() -> WifiName {
    WifiName::None
}

static WIFI_NAME: std::sync::Mutex<Option<WifiName>> = std::sync::Mutex::new(None);


/// Every network the computer is connected to now: (its name as Windows shows it, its IPv4
/// address, Wi-Fi). Real adapters only (cable and Wi-Fi), not virtual ones (VPN tunnels, Hyper-V
/// switches, WSL), and not self-assigned addresses (169.254…: no network answered).
#[cfg(windows)]
pub(super) fn read_addresses() -> Vec<(String, String, bool)> {
    use windows::Win32::NetworkManagement::IpHelper::{GetIfEntry2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut out = Vec::new();
    let Some(buf) = adapters_buffer(flags) else { return out };
    unsafe {
        let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !a.is_null() {
            let ad = &*a;
            // Cable (6) or Wi-Fi (71), up, and a hardware adapter that isn't an end point (the same
            // test the network speed uses, so virtual switches and tunnels are left out).
            let mut row = MIB_IF_ROW2 { InterfaceLuid: ad.Luid, ..Default::default() };
            let hardware = GetIfEntry2(&mut row).is_ok() && {
                let f = row.InterfaceAndOperStatusFlags._bitfield;
                f & 1 != 0 && f & 0x80 == 0
            };
            if ad.OperStatus == IfOperStatusUp && (ad.IfType == 6 || ad.IfType == 71) && hardware {
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let sa = (*u).Address.lpSockaddr;
                    if !sa.is_null() && (*sa).sa_family == AF_INET {
                        let b = (*(sa as *const SOCKADDR_IN)).sin_addr.S_un.S_un_b;
                        if !(b.s_b1 == 169 && b.s_b2 == 254) {
                            let ip = format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4);
                            out.push((ad.FriendlyName.to_string().unwrap_or_default(), ip, ad.IfType == 71));
                            break;
                        }
                    }
                    u = (*u).Next;
                }
            }
            a = ad.Next;
            if out.len() >= 6 {
                break;
            }
        }
    }
    out
}
#[cfg(not(windows))]
pub(super) fn read_addresses() -> Vec<(String, String, bool)> {
    Vec::new()
}
