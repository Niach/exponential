//! #EXP-2354: no new engine while the machine is short of memory.
//!
//! On mint, 2026-12-03 08:31–09:00 UTC, the whole machine ran out of memory
//! (anon 60 of 62 GB, swap full): every slice cap held, but the machine as a
//! whole had none left, and each new agent took a few more GB. While
//! `/proc/meminfo`'s `MemAvailable` is under [`MIN_AVAILABLE_GB`] (env
//! [`MIN_AVAILABLE_ENV`]; `0` = off), the pickup starts no new engine (a
//! queued launch, a resume, a revive, a continuation, a switch:
//! `pickup::PickupAction::starts_engine`): the action is dropped from the
//! pass, so the row stays queued and its messages pending, and each held
//! session is told once why ([`reason`], a device reply: its parent reads it
//! through the bus). Once `MemAvailable` is back above the floor plus
//! [`HYSTERESIS_GB`], the next pass starts them by itself. Linux only (no
//! `/proc/meminfo` = no guard).

use std::collections::HashSet;

/// The floor, GiB.
pub const MIN_AVAILABLE_GB: f64 = 8.0;
/// Overrides [`MIN_AVAILABLE_GB`] (GiB; `0` turns the guard off).
pub const MIN_AVAILABLE_ENV: &str = "EXP_MIN_AVAILABLE_GB";
/// A hold lifts only this far above the floor, GiB: one start does not
/// take the machine straight back under it.
pub const HYSTERESIS_GB: f64 = 1.0;

const GIB: f64 = (1u64 << 30) as f64;

/// (pure) `MemAvailable` of a `/proc/meminfo`, bytes.
pub fn parse_mem_available(meminfo: &str) -> Option<u64> {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
        .map(|kb| kb * 1024)
}

/// This machine's `MemAvailable` now; `None` off Linux or unreadable.
pub fn read_available() -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    parse_mem_available(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// (pure) The floor in bytes from the env value (`None` = the default);
/// `None` = off (`0`).
pub fn floor_from(env: Option<&str>) -> Option<u64> {
    let gb = env
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|gb| gb.is_finite() && *gb >= 0.0)
        .unwrap_or(MIN_AVAILABLE_GB);
    (gb > 0.0).then(|| (gb * GIB) as u64)
}

/// This process's floor ([`floor_from`] over [`MIN_AVAILABLE_ENV`]).
pub fn floor() -> Option<u64> {
    floor_from(std::env::var(MIN_AVAILABLE_ENV).ok().as_deref())
}

/// (pure) Whether the machine is short now: under `floor`, or (already
/// `was_short`) not yet [`HYSTERESIS_GB`] above it. Unknown memory or no
/// floor = never short.
pub fn short(available: Option<u64>, floor: Option<u64>, was_short: bool) -> bool {
    let (Some(available), Some(floor)) = (available, floor) else { return false };
    let lift = if was_short { floor + (HYSTERESIS_GB * GIB) as u64 } else { floor };
    available < lift
}

fn gb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / GIB)
}

/// What a held session reads: "This device has 5.2 GB of memory available
/// (needs 8 GB): this session starts by itself once there is room."
pub fn reason(available: u64, floor: u64) -> String {
    let needs = floor as f64 / GIB;
    let needs = if (needs - needs.round()).abs() < 0.05 { format!("{}", needs.round() as u64) } else { format!("{needs:.1}") };
    format!(
        "This device has {} GB of memory available (needs {needs} GB): this session starts by itself once there is room.",
        gb(available)
    )
}

/// The hold across passes: whether the machine read short, and the
/// sessions told during this hold (each once; a new hold tells again).
#[derive(Debug, Default)]
pub struct MemoryHold {
    pub short: bool,
    told: HashSet<String>,
}

impl MemoryHold {
    /// Read `available` against `floor`; returns whether starts are held.
    /// A lifted hold forgets whom it told.
    pub fn update(&mut self, available: Option<u64>, floor: Option<u64>) -> bool {
        let now = short(available, floor, self.short);
        if now != self.short {
            match (now, available) {
                (true, Some(available)) => log::warn!(
                    "pickup: {} GB of memory available, under {} GB: no new engine starts until there is room",
                    gb(available),
                    floor.map_or_else(String::new, gb)
                ),
                _ => log::info!("pickup: memory is back ({} GB available): held starts go", available.map_or_else(String::new, gb)),
            }
        }
        self.short = now;
        if !now {
            self.told.clear();
        }
        now
    }

    /// Whether `session_id` is to be told now (once per hold).
    pub fn first_telling(&mut self, session_id: &str) -> bool {
        self.told.insert(session_id.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn meminfo_and_floor_parse() {
        let meminfo = "MemTotal:       65536000 kB\nMemFree:          812344 kB\nMemAvailable:    5452595 kB\n";
        assert_eq!(parse_mem_available(meminfo), Some(5452595 * 1024));
        assert_eq!(parse_mem_available("MemTotal: 1 kB\n"), None);
        assert_eq!(floor_from(None), Some(8 * GB));
        assert_eq!(floor_from(Some("12")), Some(12 * GB));
        assert_eq!(floor_from(Some("0.5")), Some(GB / 2));
        assert_eq!(floor_from(Some("0")), None, "0 = off");
        assert_eq!(floor_from(Some("lots")), Some(8 * GB));
        assert_eq!(floor_from(Some("-3")), Some(8 * GB));
    }

    #[test]
    fn the_hold_lifts_only_above_the_floor_plus_hysteresis() {
        let floor = Some(8 * GB);
        assert!(!short(Some(9 * GB), floor, false));
        assert!(short(Some(7 * GB), floor, false));
        assert!(short(Some(8 * GB + GB / 2), floor, true), "above the floor, within the hysteresis");
        assert!(!short(Some(9 * GB + 1), floor, true));
        assert!(!short(None, floor, true), "unknown memory never holds");
        assert!(!short(Some(GB), None, true), "off");
        let mut hold = MemoryHold::default();
        assert!(hold.update(Some(5 * GB), floor));
        assert!(hold.first_telling("a") && !hold.first_telling("a"), "told once per hold");
        assert!(hold.update(Some(8 * GB + GB / 2), floor));
        assert!(!hold.first_telling("a"));
        assert!(!hold.update(Some(10 * GB), floor));
        assert!(hold.update(Some(5 * GB), floor));
        assert!(hold.first_telling("a"), "a new hold tells again");
    }

    #[test]
    fn the_reason_names_the_numbers() {
        assert_eq!(
            reason(5_583_457_484, 8 * GB),
            "This device has 5.2 GB of memory available (needs 8 GB): this session starts by itself once there is room."
        );
        assert!(reason(GB, GB * 3 / 2).contains("(needs 1.5 GB)"));
    }
}
