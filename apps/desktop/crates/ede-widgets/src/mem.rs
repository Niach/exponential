//! #EDE-314: memory and swap from `/proc/meminfo`, in bytes.

use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemInfo {
    pub total: u64,
    pub available: u64,
    /// total − available.
    pub used: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl MemInfo {
    pub fn used_percent(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (self.used as f64 / self.total as f64 * 100.0).clamp(0.0, 100.0) as f32
    }

    pub fn swap_used(&self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }
}

/// Parses `/proc/meminfo`; None without `MemTotal`. Without `MemAvailable`
/// (kernels < 3.14) available = MemFree + Buffers + Cached + SReclaimable − Shmem.
pub fn parse_meminfo(text: &str) -> Option<MemInfo> {
    let mut fields: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else { continue };
        let mut parts = rest.split_whitespace();
        let Some(value) = parts.next().and_then(|v| v.parse::<u64>().ok()) else { continue };
        let bytes = match parts.next() {
            Some("kB") => value.saturating_mul(1024),
            _ => value,
        };
        fields.insert(key.trim(), bytes);
    }
    let get = |k: &str| fields.get(k).copied().unwrap_or(0);
    let total = *fields.get("MemTotal")?;
    let available = fields
        .get("MemAvailable")
        .copied()
        .unwrap_or_else(|| {
            (get("MemFree") + get("Buffers") + get("Cached") + get("SReclaimable")).saturating_sub(get("Shmem"))
        })
        .min(total);
    Some(MemInfo {
        total,
        available,
        used: total - available,
        swap_total: get("SwapTotal"),
        swap_free: get("SwapFree").min(get("SwapTotal")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = include_str!("../tests/fixtures/proc_meminfo.txt");

    #[test]
    fn parses_bytes() {
        let m = parse_meminfo(MEMINFO).unwrap();
        assert_eq!(m.total, 32594968 * 1024);
        assert_eq!(m.available, 22943260 * 1024);
        assert_eq!(m.used, 9651708 * 1024);
        assert_eq!(m.swap_total, 8388604 * 1024);
        assert_eq!(m.swap_used(), (8388604 - 7340028) * 1024);
        assert!((m.used_percent() - 29.61).abs() < 0.01);
    }

    #[test]
    fn falls_back_without_mem_available() {
        let old: String = MEMINFO.lines().filter(|l| !l.starts_with("MemAvailable")).map(|l| format!("{l}\n")).collect();
        let m = parse_meminfo(&old).unwrap();
        let kb = 10234560 + 612344 + 11023456 + 712345 - 987654;
        assert_eq!(m.available, kb * 1024);
        assert_eq!(m.used, m.total - m.available);
    }

    #[test]
    fn needs_mem_total() {
        assert_eq!(parse_meminfo("MemFree: 12 kB\n"), None);
    }
}
