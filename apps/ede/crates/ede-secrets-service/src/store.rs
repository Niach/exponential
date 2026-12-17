//! `keeper.json` in the state folder: the sync keeper's settings (off, no
//! file, the default backup folder until the person says otherwise) and
//! the last merge of each file. Read with `O_NOFOLLOW`, refused when open
//! to others; written 0600 to a temporary file, fsynced and renamed.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use ede_secrets::sync::{Phase, Report};
use serde::{Deserialize, Serialize};

/// The keeper's settings. Everything off by default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sync {
    /// `sync.enabled`: the keeper merges nothing until the person turns it on.
    #[serde(default)]
    pub enabled: bool,
    /// The KeePass files the person added (absolute paths).
    #[serde(default)]
    pub files: Vec<PathBuf>,
    /// `None` = the default under the state folder.
    #[serde(default)]
    pub backup_dir: Option<PathBuf>,
}

/// One conflict copy's report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceResult {
    pub source: PathBuf,
    pub report: Report,
}

/// The last merge of one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeResult {
    /// Unix seconds.
    pub at: u64,
    /// The phase it ended in (`done`, `failed`); none = it never started.
    pub phase: Option<Phase>,
    pub error: Option<String>,
    /// The backup folder of the run.
    pub backup: Option<PathBuf>,
    pub dry_run: Vec<SourceResult>,
    pub merged: Vec<SourceResult>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeeperState {
    #[serde(default)]
    pub sync: Sync,
    #[serde(default)]
    pub results: BTreeMap<PathBuf, MergeResult>,
}

/// A private JSON file's value; `None` when it is not there.
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    let mut f = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = f.metadata()?;
    if !meta.is_file() || meta.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!("{} is not a private plain file", path.display())));
    }
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)?;
    serde_json::from_slice(&bytes).map(Some).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Writes `value` to `path`: 0600, a temporary file fsynced and renamed.
fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::other("no folder"))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let _ = fs::remove_file(&tmp);
        let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(value).map_err(io::Error::other)?)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

impl KeeperState {
    /// The file at `path`; a missing one is the defaults.
    pub fn load(path: &Path) -> io::Result<Self> {
        Ok(read_json(path)?.unwrap_or_default())
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_json(path, self)
    }
}
