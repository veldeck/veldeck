use std::collections::HashSet;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use veldeck_proto::v1::{DiskMetrics, HostInfo, MetricsSnapshot};

/// Stateful zero-bloat Linux `/proc` sampler (avoids `sysinfo` process-table caching).
#[derive(Default)]
pub struct MetricsSampler {
    prev_cpu: Option<(u64, u64)>, // (total_ticks, idle_ticks)
}

impl MetricsSampler {
    pub fn new() -> Self {
        let prev_cpu = read_proc_stat_cpu();
        Self { prev_cpu }
    }

    /// Collect a fresh in-memory host telemetry snapshot without any disk writes.
    pub fn sample(&mut self) -> MetricsSnapshot {
        let timestamp_unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        let cpu_usage_percent = self.sample_cpu_percent();
        let (memory_used_bytes, memory_total_bytes, swap_used_bytes, swap_total_bytes) =
            read_proc_meminfo();
        let (load_avg_1m, load_avg_5m, load_avg_15m) = read_proc_loadavg();
        let uptime_secs = read_proc_uptime();
        let (net_rx_bytes, net_tx_bytes) = read_proc_net_dev();
        let disks = read_disk_metrics();

        MetricsSnapshot {
            timestamp_unix_ms,
            cpu_usage_percent,
            memory_used_bytes,
            memory_total_bytes,
            swap_used_bytes,
            swap_total_bytes,
            load_avg_1m,
            load_avg_5m,
            load_avg_15m,
            uptime_secs,
            net_rx_bytes,
            net_tx_bytes,
            disks,
        }
    }

    fn sample_cpu_percent(&mut self) -> f32 {
        let Some((total, idle)) = read_proc_stat_cpu() else {
            return 0.0;
        };
        let usage = match self.prev_cpu {
            Some((prev_total, prev_idle)) if total > prev_total => {
                let dt = (total - prev_total) as f64;
                let di = idle.saturating_sub(prev_idle) as f64;
                (((dt - di) / dt) * 100.0).clamp(0.0, 100.0) as f32
            }
            _ => 0.0,
        };
        self.prev_cpu = Some((total, idle));
        usage
    }
}

pub fn collect_host_info() -> HostInfo {
    let hostname = fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| fs::read_to_string("/etc/hostname"))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".into());

    let os_name = read_os_pretty_name().unwrap_or_else(|| std::env::consts::OS.to_string());
    let kernel_version = read_kernel_release().unwrap_or_else(|| "unknown".into());
    let arch = std::env::consts::ARCH.to_string();
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1);
    let (_, total_memory_bytes, _, _) = read_proc_meminfo();

    HostInfo {
        hostname,
        os_name,
        kernel_version,
        arch,
        cpu_cores,
        total_memory_bytes,
    }
}

fn read_os_pretty_name() -> Option<String> {
    let content = fs::read_to_string("/etc/os-release").ok()?;
    for line in content.lines() {
        if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
            return Some(val.trim().trim_matches('"').to_string());
        }
    }
    None
}

#[cfg(unix)]
fn read_kernel_release() -> Option<String> {
    nix::sys::utsname::uname()
        .ok()
        .map(|u| u.release().to_string_lossy().into_owned())
}

#[cfg(not(unix))]
fn read_kernel_release() -> Option<String> {
    None
}

fn read_proc_stat_cpu() -> Option<(u64, u64)> {
    let content = fs::read_to_string("/proc/stat").ok()?;
    let first = content.lines().next()?;
    let mut parts = first.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let total: u64 = vals.iter().sum();
    let idle = vals[3] + vals.get(4).copied().unwrap_or(0); // idle + iowait
    Some((total, idle))
}

fn read_proc_meminfo() -> (u64, u64, u64, u64) {
    let Ok(content) = fs::read_to_string("/proc/meminfo") else {
        return (0, 0, 0, 0);
    };
    let mut mem_total = 0u64;
    let mut mem_avail = 0u64;
    let mut mem_free = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;

    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(val_kb) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        let bytes = val_kb.saturating_mul(1024);
        match key {
            "MemTotal:" => mem_total = bytes,
            "MemAvailable:" => mem_avail = bytes,
            "MemFree:" => mem_free = bytes,
            "SwapTotal:" => swap_total = bytes,
            "SwapFree:" => swap_free = bytes,
            _ => {}
        }
    }

    let avail = if mem_avail > 0 { mem_avail } else { mem_free };
    let mem_used = mem_total.saturating_sub(avail);
    let swap_used = swap_total.saturating_sub(swap_free);
    (mem_used, mem_total, swap_used, swap_total)
}

fn read_proc_loadavg() -> (f64, f64, f64) {
    let Ok(content) = fs::read_to_string("/proc/loadavg") else {
        return (0.0, 0.0, 0.0);
    };
    let mut parts = content.split_whitespace();
    let l1 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let l5 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let l15 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    (l1, l5, l15)
}

fn read_proc_uptime() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|secs| secs.max(0.0) as u64)
        .unwrap_or(0)
}

fn read_proc_net_dev() -> (u64, u64) {
    let Ok(content) = fs::read_to_string("/proc/net/dev") else {
        return (0, 0);
    };
    let mut rx_total = 0u64;
    let mut tx_total = 0u64;

    for line in content.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface == "lo" {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|v| v.parse::<u64>().ok())
            .collect();
        if cols.len() >= 9 {
            rx_total = rx_total.saturating_add(cols[0]);
            tx_total = tx_total.saturating_add(cols[8]);
        }
    }
    (rx_total, tx_total)
}

#[cfg(unix)]
fn read_disk_metrics() -> Vec<DiskMetrics> {
    let Ok(content) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut seen_devices = HashSet::new();
    let mut disks = Vec::new();

    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let (Some(dev), Some(mount), Some(fs_type)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };

        // Include real block devices or common persistent filesystems; skip pseudo filesystems.
        let is_real_fs = matches!(
            fs_type,
            "ext4" | "ext3" | "ext2" | "xfs" | "btrfs" | "zfs" | "f2fs" | "vfat" | "exfat" | "ntfs"
        ) || (dev.starts_with("/dev/") && !dev.starts_with("/dev/loop"));

        if !is_real_fs || !seen_devices.insert(dev.to_string()) {
            continue;
        }

        if let Ok(stat) = nix::sys::statvfs::statvfs(mount) {
            let block_size = stat.fragment_size();
            let total_bytes = stat.blocks().saturating_mul(block_size);
            if total_bytes == 0 {
                continue;
            }
            let avail_bytes = stat.blocks_available().saturating_mul(block_size);
            let used_bytes = total_bytes.saturating_sub(avail_bytes);
            disks.push(DiskMetrics {
                mount_point: mount.to_string(),
                used_bytes,
                total_bytes,
            });
        }
    }

    disks
}

#[cfg(not(unix))]
fn read_disk_metrics() -> Vec<DiskMetrics> {
    Vec::new()
}
