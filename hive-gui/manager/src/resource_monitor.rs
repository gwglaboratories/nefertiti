//! Local System CPU & RAM Load Monitor (95% Free 14-Day Trial Trigger).
//!
//! Reads `/proc/stat` and `/proc/meminfo` natively on Linux (zero external subprocesses,
//! zero disk logging). When either CPU or RAM utilization stays >= 95% for two consecutive
//! samples (~6 seconds) while the user is in Offline/Free mode, marks the free no-card,
//! no-personal-info 14-day Paid Plan trial popup as eligible (respecting snooze/dismiss).

use crate::models::SystemResourceMetrics;
use chrono::{DateTime, Duration, Utc};

pub const DEFAULT_LOAD_THRESHOLD_PERCENT: f32 = 95.0;
const SUSTAINED_SAMPLES_REQUIRED: u32 = 2;

#[derive(Debug, Clone, Copy)]
struct CpuSample {
    idle: u64,
    total: u64,
}

pub struct ResourceMonitor {
    prev_cpu: Option<CpuSample>,
    sustained_breach_count: u32,
    snoozed_until: Option<DateTime<Utc>>,
    permanently_dismissed: bool,
    last_metrics: Option<SystemResourceMetrics>,
}

impl ResourceMonitor {
    pub fn new() -> Self {
        Self {
            prev_cpu: read_linux_cpu_sample(),
            sustained_breach_count: 0,
            snoozed_until: None,
            permanently_dismissed: false,
            last_metrics: None,
        }
    }

    pub fn dismiss_trial_offer(&mut self, permanent: bool) {
        if permanent {
            self.permanently_dismissed = true;
        } else {
            // Snooze for 2 hours
            self.snoozed_until = Some(Utc::now() + Duration::hours(2));
        }
        self.sustained_breach_count = 0;
    }

    pub fn last_metrics(&self) -> Option<SystemResourceMetrics> {
        self.last_metrics.clone()
    }

    pub fn sample(&mut self, paid_plan_active: bool) -> SystemResourceMetrics {
        let cpu_percent = self.sample_cpu_percent();
        let (ram_percent, ram_used_mb, ram_total_mb) = read_linux_ram_usage();
        self.evaluate(cpu_percent, ram_percent, ram_used_mb, ram_total_mb, paid_plan_active)
    }

    pub fn evaluate(
        &mut self,
        cpu_percent: f32,
        ram_percent: f32,
        ram_used_mb: u64,
        ram_total_mb: u64,
        paid_plan_active: bool,
    ) -> SystemResourceMetrics {
        let threshold_breached =
            cpu_percent >= DEFAULT_LOAD_THRESHOLD_PERCENT || ram_percent >= DEFAULT_LOAD_THRESHOLD_PERCENT;

        if threshold_breached {
            self.sustained_breach_count = self.sustained_breach_count.saturating_add(1);
        } else {
            self.sustained_breach_count = 0;
        }

        let not_snoozed = self
            .snoozed_until
            .map(|until| Utc::now() >= until)
            .unwrap_or(true);

        let trial_popup_eligible = !paid_plan_active
            && !self.permanently_dismissed
            && not_snoozed
            && self.sustained_breach_count >= SUSTAINED_SAMPLES_REQUIRED;

        let metrics = SystemResourceMetrics {
            cpu_percent: (cpu_percent * 10.0).round() / 10.0,
            ram_percent: (ram_percent * 10.0).round() / 10.0,
            ram_used_mb,
            ram_total_mb,
            threshold_percent: DEFAULT_LOAD_THRESHOLD_PERCENT,
            threshold_breached,
            sustained_breach_count: self.sustained_breach_count,
            trial_popup_eligible,
            sampled_at: Utc::now().to_rfc3339(),
        };
        self.last_metrics = Some(metrics.clone());
        metrics
    }

    fn sample_cpu_percent(&mut self) -> f32 {
        let Some(curr) = read_linux_cpu_sample() else {
            return 0.0;
        };
        let pct = if let Some(prev) = self.prev_cpu {
            compute_cpu_delta_percent(prev, curr)
        } else {
            0.0
        };
        self.prev_cpu = Some(curr);
        pct
    }
}

fn compute_cpu_delta_percent(prev: CpuSample, curr: CpuSample) -> f32 {
    let total_delta = curr.total.saturating_sub(prev.total);
    let idle_delta = curr.idle.saturating_sub(prev.idle);
    if total_delta == 0 {
        return 0.0;
    }
    let busy = total_delta.saturating_sub(idle_delta) as f32;
    ((busy / total_delta as f32) * 100.0).clamp(0.0, 100.0)
}

#[cfg(target_os = "linux")]
fn read_linux_cpu_sample() -> Option<CpuSample> {
    let content = std::fs::read_to_string("/proc/stat").ok()?;
    parse_proc_stat_cpu(&content)
}

#[cfg(target_os = "windows")]
fn read_linux_cpu_sample() -> Option<CpuSample> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetSystemTimes;

    fn ft_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    unsafe {
        let mut idle: FILETIME = std::mem::zeroed();
        let mut kernel: FILETIME = std::mem::zeroed();
        let mut user: FILETIME = std::mem::zeroed();
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0 {
            return None;
        }
        let idle_ticks = ft_to_u64(idle);
        // On Windows, kernel time includes idle time
        let total_ticks = ft_to_u64(kernel).saturating_add(ft_to_u64(user));
        Some(CpuSample {
            idle: idle_ticks,
            total: total_ticks,
        })
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn read_linux_cpu_sample() -> Option<CpuSample> {
    None
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_proc_stat_cpu(content: &str) -> Option<CpuSample> {
    let first_line = content.lines().find(|l| l.starts_with("cpu "))?;
    let vals: Vec<u64> = first_line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if vals.len() < 4 {
        return None;
    }
    let idle = vals[3] + vals.get(4).copied().unwrap_or(0); // idle + iowait
    let total: u64 = vals.iter().sum();
    Some(CpuSample { idle, total })
}

#[cfg(target_os = "linux")]
fn read_linux_ram_usage() -> (f32, u64, u64) {
    if let Ok(content) = std::fs::read_to_string("/proc/meminfo") {
        if let Some(res) = parse_proc_meminfo(&content) {
            return res;
        }
    }
    (0.0, 0, 0)
}

#[cfg(target_os = "windows")]
fn read_linux_ram_usage() -> (f32, u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) == 0 || mem.ullTotalPhys == 0 {
            return (0.0, 0, 0);
        }
        let total = mem.ullTotalPhys;
        let used = total.saturating_sub(mem.ullAvailPhys);
        let pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        let mb = 1024 * 1024;
        (pct, used / mb, total / mb)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn read_linux_ram_usage() -> (f32, u64, u64) {
    (0.0, 0, 0)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_proc_meminfo(content: &str) -> Option<(f32, u64, u64)> {
    let mut total_kb: Option<u64> = None;
    let mut avail_kb: Option<u64> = None;
    let mut free_kb: Option<u64> = None;

    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next()?;
        let val = parts.next().and_then(|v| v.parse::<u64>().ok());
        match key {
            "MemTotal:" => total_kb = val,
            "MemAvailable:" => avail_kb = val,
            "MemFree:" => free_kb = val,
            _ => {}
        }
    }

    let total = total_kb?;
    if total == 0 {
        return None;
    }
    let avail = avail_kb.or(free_kb).unwrap_or(0).min(total);
    let used = total.saturating_sub(avail);
    let pct = ((used as f32 / total as f32) * 100.0).clamp(0.0, 100.0);
    Some((pct, used / 1024, total / 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proc_stat_and_meminfo() {
        let stat1 = "cpu  1000 0 200 8800 0 0 0 0 0 0\n";
        let stat2 = "cpu  1900 0 250 8850 0 0 0 0 0 0\n";
        let s1 = parse_proc_stat_cpu(stat1).unwrap();
        let s2 = parse_proc_stat_cpu(stat2).unwrap();
        let pct = compute_cpu_delta_percent(s1, s2);
        // busy delta = 950, total delta = 1000 -> 95.0%
        assert!((pct - 95.0).abs() < 0.01);

        let mem = "MemTotal:       16000000 kB\nMemFree:         200000 kB\nMemAvailable:    640000 kB\n";
        let (ram_pct, used_mb, total_mb) = parse_proc_meminfo(mem).unwrap();
        assert!((ram_pct - 96.0).abs() < 0.01);
        assert!(used_mb > 14000 && total_mb > 15000);
    }

    #[test]
    fn test_sustained_95_percent_triggers_trial_only_when_offline() {
        let mut mon = ResourceMonitor::new();
        // First sample at 96% -> breach count 1 (not yet eligible to avoid transient spikes)
        let m1 = mon.evaluate(96.0, 50.0, 8000, 16000, false);
        assert!(m1.threshold_breached);
        assert!(!m1.trial_popup_eligible);

        // Second sustained sample at 96% -> eligible!
        let m2 = mon.evaluate(96.0, 50.0, 8000, 16000, false);
        assert!(m2.trial_popup_eligible);

        // Already on Paid Plan -> never eligible
        let m3 = mon.evaluate(98.0, 97.0, 15500, 16000, true);
        assert!(!m3.trial_popup_eligible);

        // Dismissing resets eligibility
        mon.dismiss_trial_offer(false);
        let m4 = mon.evaluate(98.0, 98.0, 15600, 16000, false);
        assert!(!m4.trial_popup_eligible);
    }
}
