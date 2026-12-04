//! Per-tier limits (the plan's "Tier limits" page; the server-side fixture
//! `cloud-device.json` of package 1 owns hours and sessions, the host owns
//! what it enforces: vCPU, RAM, disk, egress).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    S,
    M,
}

/// What the host enforces for one tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// vCPUs the guest sees.
    pub vcpus: u32,
    /// Burst ceiling in whole CPUs, enforced by cgroup `cpu.max`.
    pub cpu_burst: u32,
    pub mem_mib: u32,
    /// Size of the sparse overlay: the hard disk quota.
    pub disk_gib: u64,
    /// Firecracker's tx rate limiter (guest egress).
    pub egress_mbit: u32,
    /// Egress a month before the throttle.
    pub egress_month_bytes: u64,
}

/// Speed after the monthly egress cap: throttled, never cut off.
pub const THROTTLED_MBIT: u32 = 1;
/// cgroup v2 cpu.max period.
pub const CPU_PERIOD_US: u64 = 100_000;
/// Processes per VM jail (the VMM's threads; a fork bomb stays in the guest).
pub const PIDS_MAX: u32 = 64;

const GB: u64 = 1_000_000_000;

impl Tier {
    pub fn limits(self) -> Limits {
        match self {
            Tier::S => Limits {
                vcpus: 1,
                cpu_burst: 2,
                mem_mib: 2048,
                disk_gib: 10,
                egress_mbit: 50,
                egress_month_bytes: 100 * GB,
            },
            Tier::M => Limits {
                vcpus: 2,
                cpu_burst: 4,
                mem_mib: 4096,
                disk_gib: 25,
                egress_mbit: 100,
                egress_month_bytes: 300 * GB,
            },
        }
    }
}

impl Limits {
    /// `cpu.max` value: quota and period.
    pub fn cpu_max(&self) -> String {
        format!("{} {}", self.cpu_burst as u64 * CPU_PERIOD_US, CPU_PERIOD_US)
    }

    /// `memory.max` for the jail: guest RAM + 256 MiB for the VMM itself.
    pub fn memory_max_bytes(&self) -> u64 {
        (self.mem_mib as u64 + 256) * 1024 * 1024
    }
}

/// A Firecracker token bucket for `mbit` Mbit/s with a 4-second burst.
pub fn bandwidth_bucket(mbit: u32) -> serde_json::Value {
    let bytes_per_sec = mbit as u64 * 1_000_000 / 8;
    serde_json::json!({
        "size": bytes_per_sec,
        "one_time_burst": bytes_per_sec * 4,
        "refill_time": 1000
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_match_the_plan() {
        let s = Tier::S.limits();
        assert_eq!((s.vcpus, s.cpu_burst, s.mem_mib, s.disk_gib, s.egress_mbit), (1, 2, 2048, 10, 50));
        assert_eq!(s.egress_month_bytes, 100_000_000_000);
        let m = Tier::M.limits();
        assert_eq!((m.vcpus, m.cpu_burst, m.mem_mib, m.disk_gib, m.egress_mbit), (2, 4, 4096, 25, 100));
        assert_eq!(m.egress_month_bytes, 300_000_000_000);
        assert_eq!(s.cpu_max(), "200000 100000");
        assert_eq!(m.memory_max_bytes(), 4352 * 1024 * 1024);
    }

    #[test]
    fn buckets_are_bytes_per_second() {
        assert_eq!(
            bandwidth_bucket(THROTTLED_MBIT),
            serde_json::json!({"size": 125000, "one_time_burst": 500000, "refill_time": 1000})
        );
    }
}
