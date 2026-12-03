//! LOCAL COUNTERS (`history-index.json` `stats.cases`, `constants.stats`):
//! `{data_dir}/history/stats.json`, owner-only, COUNTS ONLY (never a text,
//! path or value). A host keeps a delta and merges it into the file
//! ([`flush`]); the switch-off that deletes `history/` resets them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::throttle::PauseTotal;

pub const VERSION: u32 = 1;
/// Each pass's wall time is kept, the newest this many.
pub const MAX_PASS_DURATIONS: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Passes {
    pub count: u64,
    pub total_ms: u64,
    pub max_ms: u64,
    /// The tailer thread's CPU time in passes.
    pub cpu_ms: u64,
    pub durations_ms: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SizeSample {
    /// UTC `YYYY-MM-DD`.
    pub date: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stats {
    /// Absent in a delta.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The first write (Unix ms); absent in a delta.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    pub passes: Passes,
    pub rows: u64,
    pub bytes: u64,
    /// Masks applied per rule (`mask::RULES`).
    pub masked: BTreeMap<String, u64>,
    pub errors: BTreeMap<String, u64>,
    /// By `throttle::Reason::as_str`.
    pub pauses: BTreeMap<String, PauseTotal>,
    pub index_size: Vec<SizeSample>,
}

impl Stats {
    pub fn is_empty(&self) -> bool {
        *self == Stats::default()
    }

    pub fn error(&mut self, kind: impl Into<String>) {
        *self.errors.entry(kind.into()).or_default() += 1;
    }

    pub fn add_masked(&mut self, counts: BTreeMap<String, u64>) {
        for (rule, n) in counts {
            *self.masked.entry(rule).or_default() += n;
        }
    }

    pub fn pass(&mut self, ms: u64, cpu_ms: u64) {
        self.passes.count += 1;
        self.passes.total_ms += ms;
        self.passes.max_ms = self.passes.max_ms.max(ms);
        self.passes.cpu_ms += cpu_ms;
        self.passes.durations_ms.push(ms);
    }

    /// A size sample for `date` unless one is already in this delta.
    pub fn sample_size(&mut self, date: String, bytes: u64) {
        if !self.index_size.iter().any(|s| s.date == date) {
            self.index_size.push(SizeSample { date, bytes });
        }
    }
}

/// The file after merging `delta` into `existing` at `now` (`stats.cases`).
pub fn merge(existing: Option<Stats>, delta: &Stats, now: i64) -> Stats {
    let mut out = existing.unwrap_or_default();
    out.version = Some(VERSION);
    out.since = Some(out.since.unwrap_or(now));
    out.passes.count += delta.passes.count;
    out.passes.total_ms += delta.passes.total_ms;
    out.passes.max_ms = out.passes.max_ms.max(delta.passes.max_ms);
    out.passes.cpu_ms += delta.passes.cpu_ms;
    out.passes.durations_ms.extend(&delta.passes.durations_ms);
    let over = out.passes.durations_ms.len().saturating_sub(MAX_PASS_DURATIONS);
    out.passes.durations_ms.drain(..over);
    out.rows += delta.rows;
    out.bytes += delta.bytes;
    for (rule, n) in &delta.masked {
        *out.masked.entry(rule.clone()).or_default() += n;
    }
    for (kind, n) in &delta.errors {
        *out.errors.entry(kind.clone()).or_default() += n;
    }
    for (reason, total) in &delta.pauses {
        let into = out.pauses.entry(reason.clone()).or_default();
        into.count += total.count;
        into.ms += total.ms;
    }
    for sample in &delta.index_size {
        if !out.index_size.iter().any(|s| s.date == sample.date) {
            out.index_size.push(sample.clone());
        }
    }
    out
}

pub fn stats_path(data_dir: &Path) -> PathBuf {
    crate::pin::history_dir(data_dir).join("stats.json")
}

/// Merge `delta` into `{data_dir}/history/stats.json` (0600) and clear it.
/// Only while `history/` exists: never recreates it after the switch-off.
pub fn flush(data_dir: &Path, delta: &mut Stats, now: i64) -> std::io::Result<()> {
    if delta.is_empty() {
        return Ok(());
    }
    let path = stats_path(data_dir);
    if !crate::pin::history_dir(data_dir).is_dir() {
        *delta = Stats::default();
        return Ok(());
    }
    let existing = std::fs::read_to_string(&path).ok().and_then(|raw| serde_json::from_str::<Stats>(&raw).ok());
    let merged = merge(existing, delta, now);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path);
    }
    let text = serde_json::to_string_pretty(&merged).map_err(std::io::Error::other)?;
    eagent::atomic_file::write_atomic(&path, &text)?;
    crate::store::restrict(&path, 0o600);
    *delta = Stats::default();
    Ok(())
}

/// The index on disk: the db with its -wal and -shm.
pub fn index_bytes(index: &Path) -> u64 {
    ["", "-wal", "-shm"]
        .iter()
        .filter_map(|suffix| std::fs::metadata(format!("{}{suffix}", index.display())).ok())
        .map(|m| m.len())
        .sum()
}

/// Unix ms → UTC `YYYY-MM-DD`.
pub fn utc_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}
