//! THE PIN AND ITS UNDO (`history-index.json` `pinCleanup.cases`,
//! `unpin.cases`): while the switch is on, every claude profile's
//! `cleanupPeriodDays` is pinned to 100 years and what was there before is
//! recorded; turning the switch off puts it back (unless a person changed
//! it since) and deletes the index.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::retention::{pin_cleanup, CLEANUP_KEY, CLEANUP_PERIOD_DAYS};

/// What a profile's `settings.json` held before the pin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Previous {
    /// No `settings.json` at all: the pin created it.
    FileAbsent,
    /// The file, without the key.
    KeyAbsent,
    /// The key's old value.
    Value(Value),
}

/// The record: profile dir name → its previous state.
/// `{data_dir}/history/pins.json`, owner-only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pins {
    pub profiles: BTreeMap<String, Previous>,
}

pub fn history_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("history")
}

pub fn pins_path(data_dir: &Path) -> PathBuf {
    history_dir(data_dir).join("pins.json")
}

/// What the pin replaces, read from the file text before it.
pub fn previous_of(before: Option<&str>) -> Previous {
    match before {
        None => Previous::FileAbsent,
        Some(text) => match serde_json::from_str::<Value>(text).ok().and_then(|v| v.get(CLEANUP_KEY).cloned()) {
            Some(value) => Previous::Value(value),
            None => Previous::KeyAbsent,
        },
    }
}

/// What undoing the pin does to a profile's `settings.json`.
#[derive(Clone, Debug, PartialEq)]
pub enum Unpin {
    /// Leave the file as it is (gone, not ours any more, not JSON).
    Keep,
    Write(String),
    Delete,
}

/// The undo for the file as it is now (`None` = no file): only a file that
/// still holds OUR value is touched; a value a person changed stays.
pub fn unpin(current: Option<&str>, previous: &Previous) -> Unpin {
    let Some(text) = current else { return Unpin::Keep };
    let Ok(Value::Object(mut root)) = serde_json::from_str::<Value>(text) else { return Unpin::Keep };
    if root.get(CLEANUP_KEY).and_then(Value::as_u64) != Some(CLEANUP_PERIOD_DAYS) {
        return Unpin::Keep;
    }
    match previous {
        Previous::Value(value) => {
            root.insert(CLEANUP_KEY.to_string(), value.clone());
        }
        Previous::KeyAbsent | Previous::FileAbsent => {
            root.remove(CLEANUP_KEY);
            if matches!(previous, Previous::FileAbsent) && root.is_empty() {
                return Unpin::Delete;
            }
        }
    }
    let mut out = serde_json::to_string_pretty(&Value::Object(root)).unwrap_or_default();
    out.push('\n');
    Unpin::Write(out)
}

fn read_opt(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

pub fn load_pins(data_dir: &Path) -> Pins {
    read_opt(&pins_path(data_dir))
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_pins(data_dir: &Path, pins: &Pins) -> io::Result<()> {
    let dir = history_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    crate::store::restrict(&dir, 0o700);
    let path = pins_path(data_dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path);
    }
    let text = serde_json::to_string_pretty(pins).map_err(io::Error::other)?;
    eagent::atomic_file::write_atomic(&path, &text)?;
    crate::store::restrict(&path, 0o600);
    Ok(())
}

/// The claude profile dirs of a data dir: `{data_dir}/agents/claude/<id>/`
/// holding a `projects` entry (linked into the store or not).
pub fn profile_dirs(data_dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(data_dir.join("agents").join("claude")) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_name() != eagent::claude_store::STORE_DIR)
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
        .filter(|(_, dir)| dir.is_dir() && std::fs::symlink_metadata(dir.join("projects")).is_ok())
        .collect();
    out.sort();
    out
}

/// Pin every profile, recording what was there FIRST (the record is saved
/// before the profile is written, and an existing record is kept, so a
/// restart never records our own 36500 as "previous"). Returns how many
/// profiles were written. Only the tailer calls it, while the switch is on.
pub fn pin_profiles(data_dir: &Path) -> usize {
    let mut pins = load_pins(data_dir);
    let mut written = 0;
    for (id, dir) in profile_dirs(data_dir) {
        let path = dir.join("settings.json");
        let before = match read_opt(&path) {
            Ok(before) => before,
            Err(err) => {
                log::warn!("history index: reading {}: {err}", path.display());
                continue;
            }
        };
        let Some(after) = pin_cleanup(before.as_deref()) else { continue };
        if !pins.profiles.contains_key(&id) {
            pins.profiles.insert(id.clone(), previous_of(before.as_deref()));
            if let Err(err) = save_pins(data_dir, &pins) {
                log::warn!("history index: recording the pin of {id}: {err}");
                continue;
            }
        }
        match eagent::atomic_file::write_atomic(&path, &after) {
            Ok(()) => written += 1,
            Err(err) => log::warn!("history index: pinning {}: {err}", path.display()),
        }
    }
    written
}

/// Undo every recorded pin. Returns how many profiles were changed back.
pub fn unpin_profiles(data_dir: &Path) -> usize {
    let pins = load_pins(data_dir);
    let mut restored = 0;
    for (id, previous) in &pins.profiles {
        let path = data_dir.join("agents").join("claude").join(id).join("settings.json");
        let current = match read_opt(&path) {
            Ok(current) => current,
            Err(err) => {
                log::warn!("history index: reading {}: {err}", path.display());
                continue;
            }
        };
        let done = match unpin(current.as_deref(), previous) {
            Unpin::Keep => continue,
            Unpin::Write(text) => eagent::atomic_file::write_atomic(&path, &text),
            Unpin::Delete => std::fs::remove_file(&path),
        };
        match done {
            Ok(()) => restored += 1,
            Err(err) => log::warn!("history index: restoring {}: {err}", path.display()),
        }
    }
    restored
}

/// The switch is off: undo the pins, then delete the index (`history/`: the
/// db, its -wal / -shm, backups, the pin record). A no-op when nothing is
/// left. Called by a running tailer that finds the switch off and by both
/// hosts at start with the switch off (it was turned off while they were
/// not running).
pub fn disable(data_dir: &Path) -> io::Result<()> {
    let dir = history_dir(data_dir);
    if !dir.exists() {
        return Ok(());
    }
    let restored = unpin_profiles(data_dir);
    std::fs::remove_dir_all(&dir)?;
    log::info!("history index: off; {restored} profile pin(s) undone, the index deleted");
    Ok(())
}
