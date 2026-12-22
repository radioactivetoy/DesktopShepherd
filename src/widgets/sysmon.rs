//! The System monitor widget and its readings (CPU, memory, disks, network speed).

use super::*;
use super::netinfo::netinfo_rows;

/// The last readings, shared by every monitor widget. Read at most every 2 s, and only while a
/// monitor is on screen (a hidden widget isn't drawn, so it reads nothing).
struct Readings {
    at: std::time::Instant,
    idle: u64,
    total: u64,
    cpu: f32,
    history: std::collections::VecDeque<f32>,
    mem_load: f32,
    mem_used_gb: f32,
    mem_total_gb: f32,
    disks: std::sync::Arc<Vec<(String, f32, f32)>>, // drive, used fraction, free GB
    /// Network counters of the last reading: per interface (id, bytes in, bytes out), and when.
    net_prev: Vec<(u64, u64, u64)>,
    net_at: Option<std::time::Instant>,
    /// Bytes per second, received and sent, and the last 60 of them.
    net_down: f64,
    net_up: f64,
    net_hist: std::collections::VecDeque<(f32, f32)>,
}

/// Total bytes received and sent per network interface that is really connected: up, not
/// loopback (type 24), not a tunnel (131), and a hardware adapter that is not an endpoint
/// (so virtual switches, VPN tunnels and WSL do not count the same traffic twice).
#[cfg(windows)]
fn net_octets() -> Option<Vec<(u64, u64, u64)>> {
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) }.0 != 0 || table.is_null() {
        return None;
    }
    let mut out = Vec::new();
    unsafe {
        let n = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), n);
        for row in rows {
            // Flag bits: 0 hardware interface, 7 end-point interface.
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            if row.OperStatus == IfOperStatusUp && row.Type != 24 && row.Type != 131 && flags & 1 != 0 && flags & 0x80 == 0 {
                out.push((row.InterfaceLuid.Value, row.InOctets, row.OutOctets));
            }
        }
        FreeMibTable(table as *const core::ffi::c_void);
    }
    Some(out)
}
#[cfg(not(windows))]
fn net_octets() -> Option<Vec<(u64, u64, u64)>> {
    None
}

static READINGS: std::sync::Mutex<Option<Readings>> = std::sync::Mutex::new(None);
/// Reads drive space once a minute on one long-lived thread while a system monitor shows.
static DISKS_POLL: Poller = Poller::new();

const SAMPLE_EVERY: Duration = Duration::from_secs(2);

#[cfg(windows)]
fn cpu_times() -> Option<(u64, u64)> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetSystemTimes;
    let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).ok()? };
    let f = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    // Kernel time includes idle time.
    Some((f(i), f(k) + f(u)))
}
#[cfg(not(windows))]
fn cpu_times() -> Option<(u64, u64)> {
    None
}

#[cfg(windows)]
fn memory() -> Option<(f32, f32, f32)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
    let gb = 1024.0 * 1024.0 * 1024.0;
    Some((m.dwMemoryLoad as f32 / 100.0, (m.ullTotalPhys - m.ullAvailPhys) as f32 / gb, m.ullTotalPhys as f32 / gb))
}
#[cfg(not(windows))]
fn memory() -> Option<(f32, f32, f32)> {
    None
}

/// Every fixed (local) drive: name, used fraction, free GB.
#[cfg(windows)]
fn disks() -> Vec<(String, f32, f32)> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain(Some(0)).collect();
        // 3 = DRIVE_FIXED: no network, CD or card readers (they can be slow to answer).
        if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } != 3 {
            continue;
        }
        let (mut free, mut total) = (0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut total), None) }.is_ok() && total > 0 {
            out.push((format!("{letter}:"), 1.0 - free as f32 / total as f32, free as f32 / (1024.0 * 1024.0 * 1024.0)));
        }
    }
    out
}
#[cfg(not(windows))]
fn disks() -> Vec<(String, f32, f32)> {
    Vec::new()
}

type Snapshot = (f32, Vec<f32>, f32, f32, f32, std::sync::Arc<Vec<(String, f32, f32)>>);

/// Takes new readings if the last ones are 2 s old (disks every 60 s), and returns a copy.
fn read_now(want_net: bool, want_disks: bool) -> Snapshot {
    let Ok(mut g) = READINGS.lock() else { return (0.0, Vec::new(), 0.0, 0.0, 0.0, Default::default()) };
    let now = std::time::Instant::now();
    let r = g.get_or_insert_with(|| {
        let (idle, total) = cpu_times().unwrap_or((0, 0));
        Readings {
            at: now.checked_sub(SAMPLE_EVERY).unwrap_or(now),
            idle,
            total,
            cpu: 0.0,
            history: Default::default(),
            mem_load: 0.0,
            mem_used_gb: 0.0,
            mem_total_gb: 0.0,
            disks: Default::default(),
            net_prev: Vec::new(),
            net_at: None,
            net_down: 0.0,
            net_up: 0.0,
            net_hist: Default::default(),
        }
    });
    if now.duration_since(r.at) >= SAMPLE_EVERY - Duration::from_millis(150) {
        if let Some((idle, total)) = cpu_times() {
            let (di, dt) = (idle.saturating_sub(r.idle), total.saturating_sub(r.total));
            if dt > 0 {
                r.cpu = (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0);
                if r.history.len() >= 60 {
                    r.history.pop_front();
                }
                r.history.push_back(r.cpu);
            }
            r.idle = idle;
            r.total = total;
        }
        if let Some((load, used, total)) = memory() {
            r.mem_load = load;
            r.mem_used_gb = used;
            r.mem_total_gb = total;
        }
        if want_net {
            if let Some(cur) = net_octets() {
                let secs = r.net_at.map(|t| now.duration_since(t).as_secs_f64()).unwrap_or(0.0);
                // After a long pause (the option was off) there is no speed to compute yet.
                if secs > 0.2 && secs < 10.0 {
                    // Only interfaces that were in the last reading too: a new adapter's total
                    // since boot must not show up as one huge burst.
                    let (mut down, mut up) = (0u64, 0u64);
                    for (id, i, o) in &cur {
                        if let Some((_, pi, po)) = r.net_prev.iter().find(|p| p.0 == *id) {
                            down += i.saturating_sub(*pi);
                            up += o.saturating_sub(*po);
                        }
                    }
                    r.net_down = down as f64 / secs;
                    r.net_up = up as f64 / secs;
                    if r.net_hist.len() >= 60 {
                        r.net_hist.pop_front();
                    }
                    r.net_hist.push_back((r.net_down as f32, r.net_up as f32));
                }
                r.net_prev = cur;
                r.net_at = Some(now);
            }
        } else {
            r.net_prev.clear();
            r.net_at = None;
        }
        r.at = now;
    }
    // A sleeping or stuck drive can take seconds to answer: drive space is read once a minute on
    // the long-lived helper, never here on the thread that draws every box.
    if want_disks {
        DISKS_POLL.ask("drive-space", Duration::from_secs(60), || {
            let found = disks();
            if let Ok(mut g) = READINGS.lock() {
                if let Some(r) = g.as_mut() {
                    r.disks = std::sync::Arc::new(found);
                }
            }
        });
    }
    (r.cpu, r.history.iter().copied().collect(), r.mem_load, r.mem_used_gb, r.mem_total_gb, r.disks.clone())
}

fn level_color(f: f32) -> Color32 {
    crate::ink::adapt(level_color_raw(f))
}

/// Like `level_color`, but the calm colour (below 70 %) is `base` (the widget's accent when one is chosen).
pub(super) fn level_color_base(f: f32, base: Option<Color32>) -> Color32 {
    match base {
        Some(b) if f < 0.7 => b,
        _ => level_color(f),
    }
}

fn level_color_raw(f: f32) -> Color32 {
    if f >= 0.9 {
        Color32::from_rgb(255, 110, 100)
    } else if f >= 0.7 {
        Color32::from_rgb(255, 200, 90)
    } else {
        Color32::from_rgb(110, 190, 255)
    }
}

/// One line: label, a bar, and the text on the right.
fn meter(ui: &mut Ui, label: &str, frac: f32, text: &str, sc: f32, base: Option<Color32>) {
    ui.horizontal(|ui| {
        ui.add_sized([40.0 * sc, 18.0 * sc], egui::Label::new(egui::RichText::new(label).size(13.0 * sc).color(crate::ink::gray(210))));
        let w = (ui.available_width() - 100.0 * sc).max(30.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 11.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 5.5, crate::ink::white_alpha(28));
        let mut fill = r;
        fill.set_width((r.width() * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { 11.0 } else { 0.0 }).min(r.width()));
        p.rect_filled(fill, 5.5, level_color_base(frac, base));
        ui.label(egui::RichText::new(text).size(12.5 * sc).color(crate::ink::gray(225)));
    });
}

pub(super) struct SysMon;

impl DeskWidget for SysMon {
    fn ui(&self, ui: &mut Ui, data: &mut Value) -> WidgetOutput {
        let sc = text_scale(data);
        let base = has_accent(data).then(|| widget_accent(data, Color32::WHITE));
        let show_net = data_bool(data, "net", true);
        let bits = data_bool(data, "bits", false);
        let (show_cpu, show_mem, show_disks) = (data_bool(data, "cpu", true), data_bool(data, "mem", true), data_bool(data, "disks", true));
        let (cpu, hist, load, used, total, disks) = read_now(show_net, show_disks);
        ui.add_space(2.0);
        if show_cpu {
            meter(ui, "CPU", cpu, &format!("{:.0} %", cpu * 100.0), sc, base);
            // The last two minutes of CPU use.
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(r, 5.0, Color32::from_black_alpha(45));
            sparkline(&p.with_clip_rect(r), r, &hist, 60, base.unwrap_or_else(|| level_color(cpu)));
            ui.add_space(4.0);
        }
        if show_mem {
            meter(ui, "RAM", load, &format!("{used:.1}/{total:.0} GB"), sc, base);
        }
        if show_net {
            net_rows(ui, bits, sc, base);
            if data_bool(data, "ip", true) {
                netinfo_rows(ui, sc, data_bool(data, "public_ip", false), data_bool(data, "wifi_name", false));
            }
        }
        if show_disks {
            // Many drives: the list scrolls.
            egui::ScrollArea::vertical().id_salt("disks").auto_shrink([false, true]).show(ui, |ui| {
                for (name, frac, free) in disks.iter() {
                    meter(ui, name, *frac, &free_text(*free), sc, base);
                }
            });
        }
        WidgetOutput { changed: false, repaint_after: Some(SAMPLE_EVERY) }
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self, ui: &mut Ui, data: &mut Value) -> bool {
        let mut changed = false;
        ui.label(egui::RichText::new(t("Show")).strong());
        for (key, label) in [("cpu", t("CPU use")), ("mem", t("Memory (RAM)")), ("disks", t("Disks"))] {
            let mut v = data_bool(data, key, true);
            if ui.checkbox(&mut v, label).changed() {
                data[key] = json!(v);
                changed = true;
            }
        }
        let mut net = data_bool(data, "net", true);
        if ui.checkbox(&mut net, t("Show network speed")).changed() {
            data["net"] = json!(net);
            changed = true;
        }
        let mut bits = data_bool(data, "bits", false);
        if ui.add_enabled(net, egui::Checkbox::new(&mut bits, t("Bits per second (Mb/s)"))).changed() {
            data["bits"] = json!(bits);
            changed = true;
        }
        let mut ip = data_bool(data, "ip", true);
        if ui.add_enabled(net, egui::Checkbox::new(&mut ip, t("Show the connection and the PC's address"))).changed() {
            data["ip"] = json!(ip);
            changed = true;
        }
        ui.separator();
        changed |= look_settings(ui, data, true);
        ui.separator();
        let mut wifi = data_bool(data, "wifi_name", false);
        if ui.add_enabled(net && ip, egui::Checkbox::new(&mut wifi, t("Show the Wi-Fi network's name"))).changed() {
            data["wifi_name"] = json!(wifi);
            changed = true;
        }
        ui.label(egui::RichText::new(t("Windows only gives the Wi-Fi name to apps with the Location permission (Settings > Privacy & security > Location). DesktopShepherd uses it only to read the name: it never reads or keeps your location, and stores nothing.")).size(11.5).color(crate::theme::faint()));
        let mut public = data_bool(data, "public_ip", false);
        if ui.add_enabled(net && ip, egui::Checkbox::new(&mut public, t("Also show the internet address (asks api.ipify.org every 30 minutes)"))).changed() {
            data["public_ip"] = json!(public);
            changed = true;
        }
        changed
    }
}

/// "512 GB free"; from 1000 GB on in TB ("1.8 TB free").
fn free_text(gb: f32) -> String {
    // (Rounded first, so it never reads "1000 GB".)
    if gb.round() >= 1000.0 {
        tf("{} TB free", &[&format!("{:.1}", gb / 1024.0)])
    } else {
        tf("{} GB free", &[&format!("{gb:.0}")])
    }
}

/// "12.3 MB/s" (bytes, steps of 1024) or "98.4 Mb/s" (bits, steps of 1000).
fn speed_text(bytes_per_sec: f64, bits: bool) -> String {
    let (mut v, step, units): (f64, f64, [&str; 4]) =
        if bits { (bytes_per_sec * 8.0, 1000.0, ["b/s", "Kb/s", "Mb/s", "Gb/s"]) } else { (bytes_per_sec, 1024.0, ["B/s", "KB/s", "MB/s", "GB/s"]) };
    let mut u = 0;
    while v >= step && u < 3 {
        v /= step;
        u += 1;
    }
    if u == 0 {
        format!("{v:.0} {}", units[0])
    } else {
        format!("{v:.1} {}", units[u])
    }
}

/// The network line (download and upload speed) and the two-line history graph.
fn net_rows(ui: &mut Ui, bits: bool, sc: f32, base: Option<Color32>) {
    let (down, up, hist) = match READINGS.lock() {
        Ok(g) => match g.as_ref() {
            Some(r) => (r.net_down, r.net_up, r.net_hist.iter().copied().collect::<Vec<_>>()),
            None => (0.0, 0.0, Vec::new()),
        },
        Err(_) => (0.0, 0.0, Vec::new()),
    };
    let down_col = base.unwrap_or_else(|| crate::ink::adapt(Color32::from_rgb(110, 190, 255)));
    let up_col = crate::ink::adapt(Color32::from_rgb(255, 170, 90));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_sized([40.0 * sc, 18.0 * sc], egui::Label::new(egui::RichText::new(t("Network")).size(13.0 * sc).color(crate::ink::gray(210))));
        ui.label(egui::RichText::new(format!("\u{2193} {}", speed_text(down, bits))).size(12.5 * sc).color(down_col));
        ui.label(egui::RichText::new(format!("\u{2191} {}", speed_text(up, bits))).size(12.5 * sc).color(up_col));
    });
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 5.0, Color32::from_black_alpha(45));
    if hist.len() > 1 {
        // Scaled to the highest value in view (at least 10 KB/s, so idle noise stays flat).
        let top = hist.iter().fold(10_240.0_f32, |m, (d, u)| m.max(*d).max(*u));
        let step = r.width() / 59.0;
        let x0 = r.max.x - step * (hist.len() - 1) as f32;
        let line = |pick: fn(&(f32, f32)) -> f32| -> Vec<Pos2> {
            hist.iter().enumerate().map(|(i, v)| Pos2::new(x0 + i as f32 * step, r.max.y - 2.0 - pick(v) / top * (r.height() - 4.0))).collect()
        };
        p.add(egui::Shape::line(line(|v| v.0), Stroke::new(1.5_f32, down_col)));
        p.add(egui::Shape::line(line(|v| v.1), Stroke::new(1.5_f32, up_col)));
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_free_space_is_in_tb() {
        assert_eq!(free_text(512.4), "512 GB free");
        assert_eq!(free_text(999.4), "999 GB free");
        assert_eq!(free_text(999.6), "1.0 TB free");
        assert_eq!(free_text(1843.2), "1.8 TB free");
    }
}
