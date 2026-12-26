//! Cross-platform system metrics collector with physical mount
//! deduplication and graceful missing-sensor handling.
//!
//! - On Linux: reads `/proc` and `/sys` directly alongside `rustix::fs::statvfs`.
//! - On Windows: collects CPU, memory, uptime, app RSS, fixed drive mounts,
//!   battery, and optional NVIDIA GPU metrics via CIM/PowerShell and `nvidia-smi`.

#[cfg(target_os = "linux")]
use std::fs;
use std::{
    collections::HashSet,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq)]
pub struct DiskMount {
    pub device: String,
    pub mount_point: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub avail_bytes: u64,
    pub used_percent: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatteryInfo {
    pub percent: u8,
    pub charging: bool,
    pub ac_online: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpuInfo {
    pub name: String,
    pub utilization_percent: Option<f32>,
    pub mem_used_mib: Option<u64>,
    pub mem_total_mib: Option<u64>,
    pub temp_c: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemSnapshot {
    pub cpu_percent: f32,
    pub cpu_cores: usize,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub app_rss_bytes: u64,
    pub app_cpu_percent: f32,
    pub load_avg: (f32, f32, f32),
    pub uptime_secs: u64,
    pub net_rx_bytes_sec: f64,
    pub net_tx_bytes_sec: f64,
    pub disk_read_bytes_sec: f64,
    pub disk_write_bytes_sec: f64,
    pub mounts: Vec<DiskMount>,
    pub cpu_temp_c: Option<f32>,
    pub battery: Option<BatteryInfo>,
    pub gpu: Option<GpuInfo>,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
struct CpuTicks {
    idle: u64,
    total: u64,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
struct NetSample {
    rx_bytes: u64,
    tx_bytes: u64,
    at: Instant,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
struct DiskSample {
    read_bytes: u64,
    write_bytes: u64,
    at: Instant,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
struct AppCpuSample {
    proc_ticks: u64,
    total_ticks: u64,
}

/// Stateful system monitor computing delta CPU, network, and disk rates cleanly.
#[derive(Default)]
pub struct SystemMonitor {
    #[cfg(target_os = "linux")]
    prev_cpu: Option<CpuTicks>,
    #[cfg(target_os = "linux")]
    prev_app_cpu: Option<AppCpuSample>,
    #[cfg(target_os = "linux")]
    prev_net: Option<NetSample>,
    #[cfg(target_os = "linux")]
    prev_disk: Option<DiskSample>,
    cached_gpu: Option<(Instant, Option<GpuInfo>)>,
    sample_count: u64,
}

impl SystemMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sample_count(&self) -> u64 {
        self.sample_count
    }

    /// Collect one fresh [`SystemSnapshot`].
    #[cfg(target_os = "linux")]
    pub fn sample(&mut self) -> SystemSnapshot {
        self.sample_count = self.sample_count.saturating_add(1);
        let now = Instant::now();

        let (cpu_ticks, cpu_cores) = read_proc_stat_cpu();
        let cpu_percent = match (self.prev_cpu, cpu_ticks) {
            (Some(prev), Some(curr)) => {
                let d_total = curr.total.saturating_sub(prev.total);
                let d_idle = curr.idle.saturating_sub(prev.idle);
                if d_total > 0 {
                    ((d_total.saturating_sub(d_idle) as f64 / d_total as f64) * 100.0)
                        .clamp(0.0, 100.0) as f32
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        if let Some(curr) = cpu_ticks {
            self.prev_cpu = Some(curr);
        }

        let app_cpu_percent = match (cpu_ticks, read_self_cpu_ticks()) {
            (Some(curr_total), Some(curr_proc)) => {
                let pct = if let Some(prev) = self.prev_app_cpu {
                    let dt = curr_total.total.saturating_sub(prev.total_ticks);
                    let dp = curr_proc.saturating_sub(prev.proc_ticks);
                    if dt > 0 {
                        ((dp as f64 / dt as f64) * 100.0 * cpu_cores.max(1) as f64)
                            .clamp(0.0, 100.0 * cpu_cores.max(1) as f64)
                            as f32
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                self.prev_app_cpu = Some(AppCpuSample {
                    proc_ticks: curr_proc,
                    total_ticks: curr_total.total,
                });
                pct
            }
            _ => 0.0,
        };

        let (mem_used_bytes, mem_total_bytes, swap_used_bytes, swap_total_bytes) =
            read_proc_meminfo();
        let app_rss_bytes = read_self_rss_bytes();
        let load_avg = read_proc_loadavg();
        let uptime_secs = read_proc_uptime();

        let (net_rx_bytes_sec, net_tx_bytes_sec) = match read_proc_net_dev() {
            Some((rx, tx)) => {
                let rates = if let Some(prev) = self.prev_net {
                    let dt = now.duration_since(prev.at).as_secs_f64();
                    if dt > 0.05 {
                        (
                            rx.saturating_sub(prev.rx_bytes) as f64 / dt,
                            tx.saturating_sub(prev.tx_bytes) as f64 / dt,
                        )
                    } else {
                        (0.0, 0.0)
                    }
                } else {
                    (0.0, 0.0)
                };
                self.prev_net = Some(NetSample {
                    rx_bytes: rx,
                    tx_bytes: tx,
                    at: now,
                });
                rates
            }
            None => (0.0, 0.0),
        };

        let (disk_read_bytes_sec, disk_write_bytes_sec) = match read_proc_diskstats() {
            Some((rd, wr)) => {
                let rates = if let Some(prev) = self.prev_disk {
                    let dt = now.duration_since(prev.at).as_secs_f64();
                    if dt > 0.05 {
                        (
                            rd.saturating_sub(prev.read_bytes) as f64 / dt,
                            wr.saturating_sub(prev.write_bytes) as f64 / dt,
                        )
                    } else {
                        (0.0, 0.0)
                    }
                } else {
                    (0.0, 0.0)
                };
                self.prev_disk = Some(DiskSample {
                    read_bytes: rd,
                    write_bytes: wr,
                    at: now,
                });
                rates
            }
            None => (0.0, 0.0),
        };

        let mounts = read_physical_mounts();
        let cpu_temp_c = read_cpu_temperature();
        let battery = read_battery_info();

        // Refresh GPU probe at most every 4 seconds to avoid spawning tools every tick.
        let gpu = match &self.cached_gpu {
            Some((ts, cached)) if now.duration_since(*ts) < Duration::from_secs(4) => {
                cached.clone()
            }
            _ => {
                let fresh = read_gpu_info();
                self.cached_gpu = Some((now, fresh.clone()));
                fresh
            }
        };

        SystemSnapshot {
            cpu_percent,
            cpu_cores,
            mem_used_bytes,
            mem_total_bytes,
            swap_used_bytes,
            swap_total_bytes,
            app_rss_bytes,
            app_cpu_percent,
            load_avg,
            uptime_secs,
            net_rx_bytes_sec,
            net_tx_bytes_sec,
            disk_read_bytes_sec,
            disk_write_bytes_sec,
            mounts,
            cpu_temp_c,
            battery,
            gpu,
        }
    }

    /// Collect one fresh [`SystemSnapshot`] on Windows via CIM/PowerShell and optional `nvidia-smi`.
    #[cfg(windows)]
    pub fn sample(&mut self) -> SystemSnapshot {
        self.sample_count = self.sample_count.saturating_add(1);
        let now = Instant::now();
        let cpu_cores = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1);

        let mut snap = query_windows_sysinfo().unwrap_or_default();
        if snap.cpu_cores == 0 {
            snap.cpu_cores = cpu_cores;
        }
        snap.gpu = match &self.cached_gpu {
            Some((ts, cached)) if now.duration_since(*ts) < Duration::from_secs(4) => {
                cached.clone()
            }
            _ => {
                let fresh = read_gpu_info();
                self.cached_gpu = Some((now, fresh.clone()));
                fresh
            }
        };
        snap
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    pub fn sample(&mut self) -> SystemSnapshot {
        self.sample_count = self.sample_count.saturating_add(1);
        SystemSnapshot {
            cpu_cores: std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1),
            ..SystemSnapshot::default()
        }
    }
}

/// Format bytes cleanly with binary IEC units (`B`, `KiB`, `MiB`, `GiB`, `TiB`).
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let b = bytes as f64;
    if b >= TIB {
        format!("{:.2} TiB", b / TIB)
    } else if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Format byte rate cleanly (`B/s`, `KiB/s`, `MiB/s`, `GiB/s`).
pub fn format_rate(bytes_per_sec: f64) -> String {
    let clamped = if bytes_per_sec.is_finite() && bytes_per_sec > 0.0 {
        bytes_per_sec
    } else {
        0.0
    };
    format!("{}/s", format_bytes(clamped.round() as u64))
}

/// Format uptime duration cleanly (`Xd Yh Zm` or `Xh Ym` or `Xm Ys`).
pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    let rem = secs % 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else if mins > 0 {
        format!("{mins}m {rem}s")
    } else {
        format!("{rem}s")
    }
}

/// Parse `/proc/mounts` filtering strictly to physical `/dev/` block devices
/// (excluding `/dev/loop*`, `tmpfs`, `efivarfs`, FUSE/virtual filesystems) and
/// deduplicating by block device path so Btrfs subvolumes and bind mounts only
/// appear once (`.agents/AGENTS.md`).
pub fn parse_physical_mounts_text(content: &str) -> Vec<(String, String, String)> {
    const EXCLUDED_FS: &[&str] = &[
        "tmpfs",
        "devtmpfs",
        "efivarfs",
        "proc",
        "sysfs",
        "cgroup",
        "cgroup2",
        "squashfs",
        "overlay",
        "fuse",
        "fuseblk",
        "fusectl",
        "autofs",
        "debugfs",
        "tracefs",
        "securityfs",
        "pstore",
        "ramfs",
    ];
    let mut seen_devices = HashSet::new();
    let mut out = Vec::new();
    for line in content.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 3 {
            continue;
        }
        let device = cols[0];
        let raw_mount = cols[1];
        let fs_type = cols[2];
        if !device.starts_with("/dev/") || device.starts_with("/dev/loop") {
            continue;
        }
        if EXCLUDED_FS.iter().any(|f| fs_type.eq_ignore_ascii_case(f))
            || fs_type.starts_with("fuse.")
        {
            continue;
        }
        if !seen_devices.insert(device.to_owned()) {
            continue;
        }
        let mount_point = raw_mount
            .replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\134", "\\");
        out.push((device.to_owned(), mount_point, fs_type.to_owned()));
    }
    out
}

#[cfg(target_os = "linux")]
fn read_physical_mounts() -> Vec<DiskMount> {
    let Ok(content) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let parsed = parse_physical_mounts_text(&content);
    let mut mounts = Vec::with_capacity(parsed.len());
    for (device, mount_point, fs_type) in parsed {
        let Ok(st) = rustix::fs::statvfs(mount_point.as_str()) else {
            continue;
        };
        let frsize = if st.f_frsize > 0 {
            st.f_frsize
        } else {
            st.f_bsize
        };
        let total_bytes = st.f_blocks.saturating_mul(frsize);
        let free_bytes = st.f_bfree.saturating_mul(frsize);
        let avail_bytes = st.f_bavail.saturating_mul(frsize);
        let used_bytes = total_bytes.saturating_sub(free_bytes);
        let used_percent = if total_bytes > 0 {
            ((used_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        };
        mounts.push(DiskMount {
            device,
            mount_point,
            fs_type,
            total_bytes,
            used_bytes,
            avail_bytes,
            used_percent,
        });
    }
    mounts
}

#[cfg(target_os = "linux")]
fn read_proc_stat_cpu() -> (Option<CpuTicks>, usize) {
    let Ok(text) = fs::read_to_string("/proc/stat") else {
        return (None, 1);
    };
    let mut agg = None;
    let mut cores = 0usize;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("cpu ") {
            let nums: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<u64>().ok())
                .collect();
            if nums.len() >= 4 {
                let idle = nums[3].saturating_add(nums.get(4).copied().unwrap_or(0));
                let total: u64 = nums.iter().copied().sum();
                agg = Some(CpuTicks { idle, total });
            }
        } else if line.starts_with("cpu") && line.as_bytes().get(3).is_some_and(u8::is_ascii_digit)
        {
            cores += 1;
        }
    }
    (agg, cores.max(1))
}

#[cfg(target_os = "linux")]
fn read_self_cpu_ticks() -> Option<u64> {
    let stat = fs::read_to_string("/proc/self/stat").ok()?;
    let rparen = stat.rfind(')')?;
    let cols: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
    // utime = field 14 (idx 11), stime = field 15 (idx 12).
    let utime = cols.get(11)?.parse::<u64>().ok()?;
    let stime = cols.get(12)?.parse::<u64>().ok()?;
    Some(utime.saturating_add(stime))
}

#[cfg(target_os = "linux")]
fn read_self_rss_bytes() -> u64 {
    let Ok(status) = fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:")
            && let Some(kib) = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok())
        {
            return kib.saturating_mul(1024);
        }
    }
    0
}

pub fn parse_proc_meminfo_text(text: &str) -> (u64, u64, u64, u64) {
    let mut mem_total = 0u64;
    let mut mem_avail = None;
    let mut mem_free = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(val_kib) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        let bytes = val_kib.saturating_mul(1024);
        match key {
            "MemTotal:" => mem_total = bytes,
            "MemAvailable:" => mem_avail = Some(bytes),
            "MemFree:" => mem_free = bytes,
            "SwapTotal:" => swap_total = bytes,
            "SwapFree:" => swap_free = bytes,
            _ => {}
        }
    }
    let avail = mem_avail.unwrap_or(mem_free);
    let mem_used = mem_total.saturating_sub(avail);
    let swap_used = swap_total.saturating_sub(swap_free);
    (mem_used, mem_total, swap_used, swap_total)
}

#[cfg(target_os = "linux")]
fn read_proc_meminfo() -> (u64, u64, u64, u64) {
    fs::read_to_string("/proc/meminfo")
        .map(|t| parse_proc_meminfo_text(&t))
        .unwrap_or((0, 0, 0, 0))
}

#[cfg(target_os = "linux")]
fn read_proc_loadavg() -> (f32, f32, f32) {
    let Ok(text) = fs::read_to_string("/proc/loadavg") else {
        return (0.0, 0.0, 0.0);
    };
    let nums: Vec<f32> = text
        .split_whitespace()
        .take(3)
        .filter_map(|s| s.parse::<f32>().ok())
        .collect();
    (
        nums.first().copied().unwrap_or(0.0),
        nums.get(1).copied().unwrap_or(0.0),
        nums.get(2).copied().unwrap_or(0.0),
    )
}

#[cfg(target_os = "linux")]
fn read_proc_uptime() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok())
        .map(|s| s.max(0.0) as u64)
        .unwrap_or(0)
}

pub fn parse_proc_net_dev_text(text: &str) -> (u64, u64) {
    let mut rx = 0u64;
    let mut tx = 0u64;
    for line in text.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface == "lo" || iface.is_empty() {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if cols.len() >= 9 {
            rx = rx.saturating_add(cols[0]);
            tx = tx.saturating_add(cols[8]);
        }
    }
    (rx, tx)
}

#[cfg(target_os = "linux")]
fn read_proc_net_dev() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/net/dev").ok()?;
    Some(parse_proc_net_dev_text(&text))
}

pub fn parse_proc_diskstats_text(text: &str) -> (u64, u64) {
    let mut read_sectors = 0u64;
    let mut write_sectors = 0u64;
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let name = cols[2];
        // Count whole physical disks (`sdX`, `vdX`, `nvmeXnY`, `mmcblkX`) to avoid double-counting partitions or loops.
        let is_whole_disk = (name.starts_with("sd") && name.len() == 3)
            || (name.starts_with("vd") && name.len() == 3)
            || (name.starts_with("nvme") && !name.contains('p'))
            || (name.starts_with("mmcblk") && !name.contains('p'));
        if !is_whole_disk {
            continue;
        }
        let r = cols[5].parse::<u64>().unwrap_or(0);
        let w = cols[9].parse::<u64>().unwrap_or(0);
        read_sectors = read_sectors.saturating_add(r);
        write_sectors = write_sectors.saturating_add(w);
    }
    (
        read_sectors.saturating_mul(512),
        write_sectors.saturating_mul(512),
    )
}

#[cfg(target_os = "linux")]
fn read_proc_diskstats() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/diskstats").ok()?;
    Some(parse_proc_diskstats_text(&text))
}

#[cfg(target_os = "linux")]
fn read_cpu_temperature() -> Option<f32> {
    // Prefer thermal_zone entries labeled x86_pkg_temp / k10temp / acpitz, else first valid zone.
    if let Ok(entries) = fs::read_dir("/sys/class/thermal") {
        let mut fallback = None;
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with("thermal_zone") {
                continue;
            }
            let Ok(raw) = fs::read_to_string(path.join("temp")) else {
                continue;
            };
            let Ok(millic) = raw.trim().parse::<i64>() else {
                continue;
            };
            if !(1_000..=150_000).contains(&millic) {
                continue;
            }
            let temp_c = millic as f32 / 1000.0;
            let ty = fs::read_to_string(path.join("type"))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if ty.contains("pkg") || ty.contains("cpu") || ty.contains("core") || ty.contains("k10")
            {
                return Some(temp_c);
            }
            if fallback.is_none() {
                fallback = Some(temp_c);
            }
        }
        if fallback.is_some() {
            return fallback;
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn read_battery_info() -> Option<BatteryInfo> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    let mut bat_dir = None;
    let mut ac_online = false;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("BAT") && bat_dir.is_none() {
            bat_dir = Some(entry.path());
        } else if (name.starts_with("AC") || name.starts_with("ADP"))
            && let Ok(online) = fs::read_to_string(entry.path().join("online"))
            && online.trim() == "1"
        {
            ac_online = true;
        }
    }
    let dir = bat_dir?;
    let percent = fs::read_to_string(dir.join("capacity"))
        .ok()?
        .trim()
        .parse::<u8>()
        .ok()?
        .min(100);
    let status = fs::read_to_string(dir.join("status"))
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let charging = status == "charging" || status == "full";
    Some(BatteryInfo {
        percent,
        charging,
        ac_online: ac_online || charging,
    })
}

#[cfg(any(target_os = "linux", windows))]
fn read_gpu_info() -> Option<GpuInfo> {
    // 1. On Linux, try AMD/Intel sysfs first (zero subprocesses).
    #[cfg(target_os = "linux")]
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let dev = entry.path().join("device");
            if let Ok(busy_str) = fs::read_to_string(dev.join("gpu_busy_percent"))
                && let Ok(util) = busy_str.trim().parse::<f32>()
            {
                let vram_used = fs::read_to_string(dev.join("mem_info_vram_used"))
                    .ok()
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .map(|b| b / (1024 * 1024));
                let vram_total = fs::read_to_string(dev.join("mem_info_vram_total"))
                    .ok()
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .map(|b| b / (1024 * 1024));
                return Some(GpuInfo {
                    name: format!("DRM {name}"),
                    utilization_percent: Some(util.clamp(0.0, 100.0)),
                    mem_used_mib: vram_used,
                    mem_total_mib: vram_total,
                    temp_c: None,
                });
            }
        }
    }
    // 2. Fallback to nvidia-smi if present (bounded).
    let nvidia_bin: &str = {
        #[cfg(windows)]
        {
            if Path::new(r"C:\Windows\System32\nvidia-smi.exe").exists() {
                r"C:\Windows\System32\nvidia-smi.exe"
            } else if Path::new(r"C:\Program Files\NVIDIA Corporation\NVSMI\nvidia-smi.exe")
                .exists()
            {
                r"C:\Program Files\NVIDIA Corporation\NVSMI\nvidia-smi.exe"
            } else {
                "nvidia-smi"
            }
        }
        #[cfg(not(windows))]
        {
            if !Path::new("/usr/bin/nvidia-smi").exists() {
                return None;
            }
            "/usr/bin/nvidia-smi"
        }
    };
    let mut cmd = Command::new(nvidia_bin);
    crate::no_window(&mut cmd);
    let output = cmd
        .args([
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&output.stdout);
    let first = line.lines().next()?.trim();
    let cols: Vec<&str> = first.split(',').map(str::trim).collect();
    if cols.len() < 5 {
        return None;
    }
    Some(GpuInfo {
        name: cols[0].to_owned(),
        utilization_percent: cols[1].parse::<f32>().ok(),
        mem_used_mib: cols[2].parse::<u64>().ok(),
        mem_total_mib: cols[3].parse::<u64>().ok(),
        temp_c: cols[4].parse::<f32>().ok(),
    })
}

/// Parse key/value and `DISK\t...` lines emitted by the Windows CIM sysinfo probe.
/// Deduplicates physical fixed drive letters (`C:`, `D:`, ...) cleanly.
pub fn parse_windows_sysinfo_lines(text: &str) -> SystemSnapshot {
    let mut snap = SystemSnapshot::default();
    let mut seen_drives = HashSet::new();
    let mut bat_percent: Option<u8> = None;
    let mut bat_charging = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("DISK\t") {
            let cols: Vec<&str> = rest.split('\t').collect();
            if cols.len() >= 4 {
                let device = cols[0].trim();
                // Require a Windows drive letter with colon (e.g. `C:`) and deduplicate.
                if !device.contains(':') || !seen_drives.insert(device.to_ascii_uppercase()) {
                    continue;
                }
                let fs_type = cols[1].trim();
                let total = cols[2].trim().parse::<u64>().unwrap_or(0);
                let free = cols[3].trim().parse::<u64>().unwrap_or(0);
                if total == 0 {
                    continue;
                }
                let used = total.saturating_sub(free);
                let pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
                snap.mounts.push(DiskMount {
                    device: device.to_owned(),
                    mount_point: format!("{device}\\"),
                    fs_type: if fs_type.is_empty() {
                        "NTFS".to_owned()
                    } else {
                        fs_type.to_owned()
                    },
                    total_bytes: total,
                    used_bytes: used,
                    avail_bytes: free,
                    used_percent: pct,
                });
            }
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let v = val.trim();
        match key.trim() {
            "CPU_PCT" => {
                if let Ok(p) = v.parse::<f32>() {
                    snap.cpu_percent = p.clamp(0.0, 100.0);
                }
            }
            "CPU_CORES" => {
                if let Ok(c) = v.parse::<usize>() {
                    snap.cpu_cores = c.max(1);
                }
            }
            "MEM_TOTAL_KIB" => {
                if let Ok(k) = v.parse::<u64>() {
                    snap.mem_total_bytes = k.saturating_mul(1024);
                }
            }
            "MEM_FREE_KIB" => {
                if let Ok(k) = v.parse::<u64>() {
                    let free = k.saturating_mul(1024);
                    snap.mem_used_bytes = snap.mem_total_bytes.saturating_sub(free);
                }
            }
            "SWAP_TOTAL_KIB" => {
                if let Ok(k) = v.parse::<u64>() {
                    snap.swap_total_bytes = k.saturating_mul(1024);
                }
            }
            "SWAP_FREE_KIB" => {
                if let Ok(k) = v.parse::<u64>() {
                    let free = k.saturating_mul(1024);
                    snap.swap_used_bytes = snap.swap_total_bytes.saturating_sub(free);
                }
            }
            "APP_RSS_BYTES" => {
                if let Ok(b) = v.parse::<u64>() {
                    snap.app_rss_bytes = b;
                }
            }
            "UPTIME_SECS" => {
                if let Ok(s) = v.parse::<u64>() {
                    snap.uptime_secs = s;
                }
            }
            "BAT_PCT" => {
                if let Ok(p) = v.parse::<u8>() {
                    bat_percent = Some(p.min(100));
                }
            }
            "BAT_CHARGING" => {
                bat_charging = v == "1" || v.eq_ignore_ascii_case("true");
            }
            _ => {}
        }
    }

    if let Some(percent) = bat_percent {
        snap.battery = Some(BatteryInfo {
            percent,
            charging: bat_charging,
            ac_online: bat_charging,
        });
    }
    snap
}

#[cfg(windows)]
fn query_windows_sysinfo() -> Option<SystemSnapshot> {
    let pid = std::process::id().to_string();
    let script = concat!(
        "$os = Get-CimInstance Win32_OperatingSystem; ",
        "$cpu = (Get-CimInstance Win32_Processor | Measure-Object -Property LoadPercentage -Average).Average; ",
        "if ($null -ne $cpu) { \"CPU_PCT=$([math]::Round($cpu,1))\" }; ",
        "\"CPU_CORES=$([Environment]::ProcessorCount)\"; ",
        "if ($os) { ",
        "\"MEM_TOTAL_KIB=$($os.TotalVisibleMemorySize)\"; ",
        "\"MEM_FREE_KIB=$($os.FreePhysicalMemory)\"; ",
        "$pt = [int64]$os.TotalVirtualMemorySize - [int64]$os.TotalVisibleMemorySize; ",
        "$pf = [int64]$os.FreeVirtualMemory - [int64]$os.FreePhysicalMemory; ",
        "\"SWAP_TOTAL_KIB=$([math]::Max(0,$pt))\"; ",
        "\"SWAP_FREE_KIB=$([math]::Max(0,$pf))\"; ",
        "if ($os.LastBootUpTime) { \"UPTIME_SECS=$([uint64]((Get-Date) - $os.LastBootUpTime).TotalSeconds)\" } ",
        "}; ",
        "$p = Get-Process -Id __PID__ -ErrorAction SilentlyContinue; ",
        "if ($p) { \"APP_RSS_BYTES=$($p.WorkingSet64)\" }; ",
        "Get-CimInstance Win32_LogicalDisk -Filter \"DriveType=3\" | ForEach-Object { ",
        "\"DISK`t$($_.DeviceID)`t$($_.FileSystem)`t$($_.Size)`t$($_.FreeSpace)\" }; ",
        "$b = Get-CimInstance Win32_Battery -ErrorAction SilentlyContinue | Select-Object -First 1; ",
        "if ($b) { \"BAT_PCT=$($b.EstimatedChargeRemaining)\"; \"BAT_CHARGING=$(if ($b.BatteryStatus -eq 2 -or $b.BatteryStatus -eq 6 -or $b.BatteryStatus -eq 7 -or $b.BatteryStatus -eq 8) { 1 } else { 0 })\" }"
    )
    .replace("__PID__", &pid);
    let mut cmd = Command::new("powershell");
    crate::no_window(&mut cmd);
    let out = cmd
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_windows_sysinfo_lines(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_sysinfo_snapshot_and_deduplicates_drives() {
        let sample = "\
CPU_PCT=34.5
CPU_CORES=16
MEM_TOTAL_KIB=33554432
MEM_FREE_KIB=16777216
SWAP_TOTAL_KIB=8388608
SWAP_FREE_KIB=6291456
APP_RSS_BYTES=104857600
UPTIME_SECS=7265
DISK\tC:\tNTFS\t1000000000000\t400000000000
DISK\tc:\tNTFS\t1000000000000\t400000000000
DISK\tD:\tNTFS\t2000000000000\t1500000000000
BAT_PCT=82
BAT_CHARGING=1
";
        let snap = parse_windows_sysinfo_lines(sample);
        assert_eq!(snap.cpu_cores, 16);
        assert!((snap.cpu_percent - 34.5).abs() < 0.01);
        assert_eq!(snap.mem_total_bytes, 32 * 1024 * 1024 * 1024);
        assert_eq!(snap.mem_used_bytes, 16 * 1024 * 1024 * 1024);
        assert_eq!(snap.swap_used_bytes, 2 * 1024 * 1024 * 1024);
        assert_eq!(snap.app_rss_bytes, 100 * 1024 * 1024);
        assert_eq!(snap.uptime_secs, 7265);
        assert_eq!(snap.mounts.len(), 2);
        assert_eq!(snap.mounts[0].device, "C:");
        assert_eq!(snap.mounts[0].mount_point, "C:\\");
        assert_eq!(snap.mounts[1].device, "D:");
        let bat = snap.battery.expect("battery parsed");
        assert_eq!(bat.percent, 82);
        assert!(bat.charging);
    }
}
