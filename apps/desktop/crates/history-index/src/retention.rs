//! RETENTION (`history-index.json` `retention.cases`, `settings.cases`,
//! `pinCleanup.cases`): raw logs forever under a disk cap; over it the
//! oldest raw files go first and the index always stays. Plus the pin that
//! keeps claude from pruning its own transcripts (eagent's `claude_store`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `settings.json` key that turns the whole feature on: the tailer, the
/// index file, the profile pin and the raw cap. Only JSON `true` is on;
/// absent (the default) or anything else is OFF.
pub const ENABLED_KEY: &str = "historyIndex";

/// Is the history index on, from the shared `settings.json` root?
pub fn enabled(settings: &Value) -> bool {
    settings.get(ENABLED_KEY) == Some(&Value::Bool(true))
}

/// The shared `{data_dir}/settings.json` root (`Null` when missing or bad).
pub fn settings_root(data_dir: &std::path::Path) -> Value {
    std::fs::read_to_string(data_dir.join("settings.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or(Value::Null)
}

/// [`enabled`] for a data dir.
pub fn enabled_in(data_dir: &std::path::Path) -> bool {
    enabled(&settings_root(data_dir))
}

/// Pin every claude profile of this data dir (`{data_dir}/agents/claude/<id>/`,
/// a dir holding a `projects` entry, linked or not). Returns how many were
/// written. Only the tailer calls it, so only while the feature is on.
pub fn pin_profiles(data_dir: &std::path::Path) -> usize {
    let root = data_dir.join("agents").join("claude");
    let Ok(entries) = std::fs::read_dir(&root) else { return 0 };
    let mut written = 0;
    for entry in entries.flatten() {
        let dir = entry.path();
        if entry.file_name() == eagent::claude_store::STORE_DIR || !dir.is_dir() {
            continue;
        }
        if std::fs::symlink_metadata(dir.join("projects")).is_err() {
            continue;
        }
        match pin_cleanup_period(&dir) {
            Ok(true) => written += 1,
            Ok(false) => {}
            Err(err) => log::warn!("history index: pinning {}: {err}", dir.display()),
        }
    }
    written
}

/// `settings.json` key: the raw cap in GB.
pub const CAP_SETTINGS_KEY: &str = "historyRawCapGb";
pub const DEFAULT_CAP_GB: u64 = 20;
pub const BYTES_PER_GB: u64 = 1_000_000_000;
/// A raw file written this recently is never dropped (a live session).
pub const LIVE_GUARD_MS: i64 = 24 * 60 * 60 * 1000;

/// One raw file the cap counts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RawFile {
    pub path: String,
    pub bytes: u64,
    /// Last modified, Unix ms.
    pub mtime: i64,
    /// Fully projected into the index.
    pub indexed: bool,
}

/// The cap from the shared `settings.json` root (any JSON value).
pub fn cap_bytes(settings: &Value) -> u64 {
    let gb = settings
        .get(CAP_SETTINGS_KEY)
        .and_then(Value::as_u64)
        .filter(|gb| *gb > 0)
        .unwrap_or(DEFAULT_CAP_GB);
    gb.saturating_mul(BYTES_PER_GB)
}

/// The paths to delete so the raw files fit `cap` (oldest first).
pub fn plan_drops(files: &[RawFile], cap: u64, now_ms: i64) -> Vec<String> {
    let mut total: u64 = files.iter().map(|f| f.bytes).sum();
    if total <= cap {
        return Vec::new();
    }
    let mut order: Vec<&RawFile> = files.iter().collect();
    order.sort_by(|a, b| a.mtime.cmp(&b.mtime).then_with(|| a.path.cmp(&b.path)));
    let mut drops = Vec::new();
    for file in order {
        if total <= cap {
            break;
        }
        if !file.indexed || file.mtime > now_ms - LIVE_GUARD_MS {
            continue;
        }
        total -= file.bytes;
        drops.push(file.path.clone());
    }
    drops
}

pub use eagent::claude_store::{pin_cleanup, pin_cleanup_period, CLEANUP_KEY, CLEANUP_PERIOD_DAYS};
