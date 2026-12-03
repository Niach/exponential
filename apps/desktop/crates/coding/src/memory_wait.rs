//! #EXP-2335 / #FEED-331: the sessions on this device whose start failed for
//! memory and that start again by themselves once the memory is there.
//!
//! On mint, 2026-12-03 00:26 UTC, 6377ebbf's resume failed with "Device is
//! under memory pressure (expbg.slice 24.4 GB of 24.0 GB; …): claude did not
//! start". The failed start consumed its message and flagged the row
//! `start_failed`: nothing ever tried again, and the session sat for four
//! hours until a person wrote to it. Now such a failure is noted here
//! (`<data_dir>/memory-wait/<session id>` = the cgroup that was short, e.g.
//! `expbg.slice`), the failure reply says the session starts by itself, and
//! the pickup continues it ([`due`] → `PickupAction::Continue`) once that
//! cgroup has room ([`has_room`]); the continuation's first report clears the
//! `start_failed` flag. One small file per session, like `wall_resume`;
//! best-effort.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// A wait older than this is dropped: the session stays `start_failed` (a
/// person's message starts it).
const KEEP: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// The share of a cgroup's `memory.high` its unreclaimable memory (anon +
/// shmem) must stay under before a waiting session starts.
pub const ROOM_SHARE: f64 = 0.85;

/// `memory.pressure` `full avg10` at or above which a cgroup has no room,
/// whatever it holds (`eagent::engine::starved::FULL_PRESSURE_PERCENT`).
pub const FULL_PRESSURE_PERCENT: f64 = eagent::engine::starved::FULL_PRESSURE_PERCENT;

fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("memory-wait")
}

/// A row id is a uuid; anything else never becomes a path.
fn path(data_dir: &Path, session_id: &str) -> Option<PathBuf> {
    let plain = !session_id.is_empty() && session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain.then(|| dir(data_dir).join(session_id))
}

/// Whether a failed start's reason is the device's memory
/// (`eagent::engine::adapters::claude::silent_start_reason`): the cgroup
/// that was short (`expbg.slice`), if so.
pub fn memory_cgroup(reason: &str) -> Option<String> {
    if let Some(rest) = reason.split("Device is under memory pressure (").nth(1) {
        return rest.split_whitespace().next().map(|name| name.trim_end_matches([';', ')']).to_string());
    }
    let rest = reason.split("short of memory (").nth(1)?;
    rest.split_whitespace().next().map(str::to_string)
}

/// Note that `session_id` waits for memory in `cgroup`.
pub fn set(data_dir: &Path, session_id: &str, cgroup: &str) {
    let Some(path) = path(data_dir, session_id) else { return };
    let _ = std::fs::create_dir_all(dir(data_dir));
    if let Err(err) = std::fs::write(&path, cgroup) {
        log::warn!("memory wait: {} not written: {err}", path.display());
    }
}

pub fn clear(data_dir: &Path, session_id: &str) {
    if let Some(path) = path(data_dir, session_id) {
        let _ = std::fs::remove_file(path);
    }
}

pub fn get(data_dir: &Path, session_id: &str) -> Option<String> {
    std::fs::read_to_string(path(data_dir, session_id)?).ok().map(|text| text.trim().to_string())
}

/// Every session waiting, with its cgroup; waits older than [`KEEP`] are
/// swept.
pub fn waiting(data_dir: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(dir(data_dir)) else {
        return Vec::new();
    };
    let mut waiting = Vec::new();
    for entry in entries.flatten() {
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > KEEP);
        if stale {
            let _ = std::fs::remove_file(entry.path());
            continue;
        }
        let Some(session) = entry.file_name().to_str().map(str::to_string) else { continue };
        let Ok(cgroup) = std::fs::read_to_string(entry.path()) else { continue };
        waiting.push((session, cgroup.trim().to_string()));
    }
    waiting.sort();
    waiting
}

/// The waiting sessions whose cgroup has room now ([`room_in`]).
pub fn due(data_dir: &Path) -> HashSet<String> {
    let waiting = waiting(data_dir);
    if waiting.is_empty() {
        return HashSet::new();
    }
    waiting
        .into_iter()
        .filter(|(_, cgroup)| cgroup_dir(cgroup).is_none_or(|dir| room_in(&dir)))
        .map(|(session, _)| session)
        .collect()
}

/// (pure) Room for one more start in a cgroup: its unreclaimable memory
/// (anon + shmem, `memory_stat`) under [`ROOM_SHARE`] of `limit` (its
/// `memory.high`, else `memory.max`; none = room), and its tasks not all
/// stalled on memory (`full avg10` of `pressure` under
/// [`FULL_PRESSURE_PERCENT`]).
pub fn has_room(memory_stat: &str, limit: Option<u64>, pressure: &str) -> bool {
    let stalled = pressure
        .lines()
        .find(|line| line.starts_with("full "))
        .and_then(|line| line.split_whitespace().find_map(|field| field.strip_prefix("avg10=")))
        .and_then(|value| value.parse::<f64>().ok())
        .is_some_and(|full| full >= FULL_PRESSURE_PERCENT);
    if stalled {
        return false;
    }
    let Some(limit) = limit else { return true };
    let held = unreclaimable(memory_stat);
    (held as f64) < limit as f64 * ROOM_SHARE
}

/// A cgroup's `anon` + `shmem` (`memory.stat`): what reclaim cannot free.
fn unreclaimable(memory_stat: &str) -> u64 {
    let field = |name: &str| {
        memory_stat
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')?.trim().parse::<u64>().ok())
            .unwrap_or(0)
    };
    field("anon") + field("shmem")
}

/// [`has_room`] read off a cgroup directory.
pub fn room_in(dir: &Path) -> bool {
    let read = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap_or_default();
    let number = |file: &str| read(file).trim().parse::<u64>().ok();
    has_room(&read("memory.stat"), number("memory.high").or_else(|| number("memory.max")), &read("memory.pressure"))
}

/// The directory of the cgroup named `name` (a slice of this user's
/// manager, `expbg.slice`, or a system one), found once and remembered.
/// `None` = not found (not Linux, gone): the wait then never holds.
fn cgroup_dir(name: &str) -> Option<PathBuf> {
    static FOUND: std::sync::Mutex<Vec<(String, PathBuf)>> = std::sync::Mutex::new(Vec::new());
    let mut found = FOUND.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((_, dir)) = found.iter().find(|(known, dir)| known == name && dir.exists()) {
        return Some(dir.clone());
    }
    let dir = find_cgroup(Path::new(eagent::engine::starved::CGROUP_ROOT), name, 4)?;
    found.retain(|(known, _)| known != name);
    found.push((name.to_string(), dir.clone()));
    Some(dir)
}

fn find_cgroup(root: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let entries = std::fs::read_dir(root).ok()?;
    let mut below = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if entry.file_name().to_str() == Some(name) {
            return Some(path);
        }
        // Only slices and the user manager nest the cgroups a run lands in.
        let nested = entry.file_name().to_str().is_some_and(|dir| dir.ends_with(".slice") || dir.ends_with(".service"));
        if nested {
            below.push(path);
        }
    }
    if depth == 0 {
        return None;
    }
    below.into_iter().find_map(|path| find_cgroup(&path, name, depth - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_failure_names_its_cgroup() {
        let reason = "Device is under memory pressure (expbg.slice 24.4 GB of 24.0 GB; run-exp-6377ebbf-dcec-48b2-bef7-8d4df3656e47-649012x88.scope holds 10.4 GB): claude did not start, it answered nothing at startup, 3 times in a row";
        assert_eq!(memory_cgroup(reason).as_deref(), Some("expbg.slice"));
        assert_eq!(
            memory_cgroup("Internal error: {\n  \"reason\": \"Device is under memory pressure (user.slice 3.0 GB): claude did not start\"\n}").as_deref(),
            Some("user.slice")
        );
        let starved = "claude did not start: this machine is short of memory (expbg.slice is over its memory limit, so every agent in it is throttled), and it answered nothing at startup, 3 times in a row";
        assert_eq!(memory_cgroup(starved).as_deref(), Some("expbg.slice"));
        assert_eq!(memory_cgroup("claude did not start: it answered nothing for 90s at startup, 3 times in a row"), None);
        assert_eq!(memory_cgroup("git worktree add: disk full"), None);
    }

    /// The 2026-12-03 samples: 15.6 GB anon of a 24 GB high is no room yet
    /// (> 85 %), 1.2 GB is; all tasks stalled is never room.
    #[test]
    fn room_is_unreclaimable_memory_under_the_share_and_no_full_stall() {
        let high = Some(24u64 << 30);
        let calm = "some avg10=0.00 avg60=0.00 avg300=0.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=1\n";
        let stalled = "some avg10=80.00 avg60=0.00 avg300=0.00 total=1\nfull avg10=42.00 avg60=0.00 avg300=0.00 total=1\n";
        let full = format!("anon {}\nfile {}\nshmem {}\n", 21u64 << 30, 3u64 << 30, 0);
        let light = format!("anon {}\nfile {}\nshmem {}\n", 1260322816u64, 8657182720u64, 169959424u64);
        assert!(!has_room(&full, high, calm), "21 GB anon of 24");
        assert!(has_room(&light, high, calm), "mostly page cache");
        assert!(!has_room(&light, high, stalled));
        assert!(has_room(&full, None, calm), "no limit");
    }

    #[test]
    fn a_wait_is_kept_per_session_and_cleared() {
        let dir = std::env::temp_dir().join(format!("memory-wait-{}", uuid::Uuid::new_v4().simple()));
        set(&dir, "6377ebbf-dcec-48b2-bef7-8d4df3656e47", "expbg.slice");
        set(&dir, "../escape", "expbg.slice");
        assert_eq!(get(&dir, "6377ebbf-dcec-48b2-bef7-8d4df3656e47").as_deref(), Some("expbg.slice"));
        assert_eq!(waiting(&dir), vec![("6377ebbf-dcec-48b2-bef7-8d4df3656e47".to_string(), "expbg.slice".to_string())]);
        // A cgroup this host cannot find never holds the wait.
        set(&dir, "aaaa", "no-such-cgroup-here.slice");
        assert!(due(&dir).contains("aaaa"));
        clear(&dir, "6377ebbf-dcec-48b2-bef7-8d4df3656e47");
        assert_eq!(get(&dir, "6377ebbf-dcec-48b2-bef7-8d4df3656e47"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
