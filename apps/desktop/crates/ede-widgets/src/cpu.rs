//! #EDE-314: CPU load from `/proc/stat`, over all cores and per core.

use serde::Serialize;

/// One `cpu*` line of `/proc/stat`. guest/guest_nice are already inside
/// user/nice, so they are not kept (never counted twice).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Jiffies {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl Jiffies {
    /// Idle time = idle + iowait.
    pub fn idle_total(&self) -> u64 {
        self.idle.saturating_add(self.iowait)
    }

    pub fn total(&self) -> u64 {
        [self.user, self.nice, self.system, self.idle, self.iowait, self.irq, self.softirq, self.steal]
            .iter()
            .fold(0u64, |a, b| a.saturating_add(*b))
    }
}

/// The aggregate `cpu` line and every `cpuN` line, in file order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CpuStat {
    pub total: Jiffies,
    pub cores: Vec<(String, Jiffies)>,
}

/// Busy percent (0..=100) over all cores and per core (`cpu0`…).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CpuUsage {
    pub total: f32,
    pub cores: Vec<(String, f32)>,
}

/// Parses `/proc/stat`; None without an aggregate `cpu` line.
pub fn parse_stat(text: &str) -> Option<CpuStat> {
    let mut total = None;
    let mut cores = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else { continue };
        let Some(suffix) = name.strip_prefix("cpu") else { continue };
        let Some(nums) = parts.map(|p| p.parse::<u64>().ok()).collect::<Option<Vec<_>>>() else {
            continue;
        };
        if nums.len() < 4 {
            continue;
        }
        let at = |i: usize| nums.get(i).copied().unwrap_or(0);
        let jiffies = Jiffies {
            user: at(0),
            nice: at(1),
            system: at(2),
            idle: at(3),
            iowait: at(4),
            irq: at(5),
            softirq: at(6),
            steal: at(7),
        };
        if suffix.is_empty() {
            total = Some(jiffies);
        } else if suffix.bytes().all(|b| b.is_ascii_digit()) {
            cores.push((name.to_string(), jiffies));
        }
    }
    total.map(|total| CpuStat { total, cores })
}

/// Busy percent between two samples; 0 on a counter reset or no elapsed time.
pub fn busy_percent(prev: &Jiffies, next: &Jiffies) -> f32 {
    let (pt, nt) = (prev.total(), next.total());
    let (pi, ni) = (prev.idle_total(), next.idle_total());
    if nt < pt || ni < pi {
        return 0.0;
    }
    let dt = nt - pt;
    if dt == 0 {
        return 0.0;
    }
    let busy = dt.saturating_sub(ni - pi);
    (busy as f64 / dt as f64 * 100.0).clamp(0.0, 100.0) as f32
}

/// Load between two samples. A core missing from `prev` (hotplugged) reads 0;
/// a core gone from `next` is dropped.
pub fn usage(prev: &CpuStat, next: &CpuStat) -> CpuUsage {
    CpuUsage {
        total: busy_percent(&prev.total, &next.total),
        cores: next
            .cores
            .iter()
            .map(|(name, n)| {
                let p = prev.cores.iter().find(|(pn, _)| pn == name);
                (name.clone(), p.map(|(_, p)| busy_percent(p, n)).unwrap_or(0.0))
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S1: &str = include_str!("../tests/fixtures/proc_stat_1.txt");
    const S2: &str = include_str!("../tests/fixtures/proc_stat_2.txt");

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn parses_eight_cores() {
        let s = parse_stat(S1).unwrap();
        assert_eq!(s.cores.len(), 8);
        assert_eq!(s.cores[0].0, "cpu0");
        assert_eq!(s.cores[7].0, "cpu7");
        assert_eq!(s.cores[0].1.user, 412345);
        assert_eq!(s.cores[0].1.idle_total(), 7712345 + 15432);
    }

    #[test]
    fn usage_per_core_and_total_ignores_guest() {
        let u = usage(&parse_stat(S1).unwrap(), &parse_stat(S2).unwrap());
        assert!(close(u.total, 37.0), "{}", u.total);
        let want = [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 16.0];
        for ((name, v), w) in u.cores.iter().zip(want) {
            assert!(close(*v, w), "{name} {v}");
        }
    }

    #[test]
    fn same_sample_and_reset_are_zero() {
        let a = parse_stat(S1).unwrap();
        let b = parse_stat(S2).unwrap();
        assert_eq!(usage(&a, &a).total, 0.0);
        let reset = usage(&b, &a);
        assert_eq!(reset.total, 0.0);
        assert!(reset.cores.iter().all(|(_, v)| *v == 0.0));
    }

    #[test]
    fn hotplugged_core_reads_zero_and_missing_is_dropped() {
        let mut a = parse_stat(S1).unwrap();
        let mut b = parse_stat(S2).unwrap();
        a.cores.remove(3);
        b.cores.remove(5);
        let u = usage(&a, &b);
        assert_eq!(u.cores.len(), 7);
        assert_eq!(u.cores[3], ("cpu3".to_string(), 0.0));
        assert!(u.cores.iter().all(|(n, _)| n != "cpu5"));
    }

    #[test]
    fn garbage_is_none() {
        assert_eq!(parse_stat(""), None);
        assert_eq!(parse_stat("intr 1 2 3\ncpu x y z"), None);
    }
}
