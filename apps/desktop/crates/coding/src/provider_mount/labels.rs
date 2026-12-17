//! What a session tree has certainly read: `{kind, source}` per label, for
//! the tree's ROOT (children share it). ADD-ONLY: there is no way to remove
//! one, compaction does not, and nothing here ever holds content. A label
//! names the PROVIDER whose result the tree read, whatever its package's
//! `source` says.
//!
//! A label is a fact for the prompt and the audit, never an input to a
//! decision: a tree WITHOUT one is not clean, it has only not read through
//! the mount. Device-local: a tree whose sessions run on several devices has
//! only this device's labels here. The file is the person's, and so any shell
//! of theirs (an agent's too) can add a forged line or remove the file: that
//! is why a label decides nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{json, Value};

/// The directory under the data dir: one `<root id>.jsonl` per tree.
const DIR: &str = "provider-labels";

/// What is read of a tree's file, and the most it is let grow to.
const MAX_BYTES: u64 = 64 * 1024;

/// The longest source a line may name.
const MAX_SOURCE: usize = 128;

/// `untrusted:<provider>`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Label {
    pub kind: String,
    pub source: String,
}

impl Label {
    /// A result's label worth recording: the `untrusted:*` ones.
    pub fn untrusted(label: &str) -> Option<Self> {
        let source = label.strip_prefix("untrusted:").filter(|s| !s.is_empty())?;
        Some(Self { kind: "untrusted".into(), source: source.into() })
    }

    /// What reading a provider's result leaves on the tree.
    pub fn provider(id: &str) -> Self {
        Self { kind: "untrusted".into(), source: id.into() }
    }

    pub fn line(&self) -> String {
        format!("{}:{}", self.kind, self.source)
    }

    /// A line of the file, if it is one this store would have written.
    fn parse(line: &str) -> Option<Self> {
        let row = serde_json::from_str::<Value>(line).ok()?;
        let (kind, source) = (row["kind"].as_str()?, row["source"].as_str()?);
        let plain = kind == "untrusted" && !source.is_empty() && source.len() <= MAX_SOURCE && !source.chars().any(char::is_control);
        plain.then(|| Self { kind: kind.into(), source: source.into() })
    }
}

/// A tree's file as last read.
struct Read {
    /// The cheap change check: length and modification time.
    stamp: (u64, Option<SystemTime>),
    labels: BTreeSet<Label>,
    corrupt: usize,
}

pub struct LabelStore {
    dir: PathBuf,
    /// What this process added; a failed write stays held here.
    added: Mutex<BTreeMap<String, BTreeSet<Label>>>,
    /// The files, read again only when they changed.
    read: Mutex<BTreeMap<String, Read>>,
}

impl LabelStore {
    pub fn new(data_dir: &Path) -> Self {
        Self { dir: data_dir.join(DIR), added: Mutex::default(), read: Mutex::default() }
    }

    /// The tree's file; None for an id that is no plain file name.
    fn file(&self, root_id: &str) -> Option<PathBuf> {
        let plain = !root_id.is_empty() && root_id.len() <= 128 && root_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        plain.then(|| self.dir.join(format!("{root_id}.jsonl")))
    }

    /// The file's labels: its first [`MAX_BYTES`], lines that are no label
    /// counted and logged, read again only when its length or time changed.
    fn from_file(&self, root_id: &str) -> BTreeSet<Label> {
        let Some(file) = self.file(root_id) else { return BTreeSet::new() };
        // The entry itself, never what a symlink points to.
        let Ok(meta) = std::fs::symlink_metadata(&file) else { return BTreeSet::new() };
        let stamp = (meta.len(), meta.modified().ok());
        let mut read = self.read.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(last) = read.get(root_id).filter(|r| r.stamp == stamp) {
            return last.labels.clone();
        }
        // Only a regular file is read: a FIFO would hang every call here.
        let mut bytes = Vec::new();
        let opened = if meta.file_type().is_file() { open_regular(&file) } else { Err(std::io::Error::other("it is no regular file")) };
        if let Err(err) = opened.and_then(|f| f.take(MAX_BYTES).read_to_end(&mut bytes)) {
            log::warn!("[providers] the labels of {root_id} are not read: {err}");
            read.insert(root_id.into(), Read { stamp, labels: BTreeSet::new(), corrupt: 1 });
            return BTreeSet::new();
        }
        let (mut labels, mut corrupt) = (BTreeSet::new(), 0);
        for line in String::from_utf8_lossy(&bytes).lines().filter(|l| !l.is_empty()) {
            match Label::parse(line) {
                Some(label) => {
                    labels.insert(label);
                }
                None => corrupt += 1,
            }
        }
        if corrupt > 0 {
            log::warn!("[providers] {corrupt} lines of the labels of {root_id} are no labels; skipped");
        }
        if stamp.0 > MAX_BYTES {
            log::warn!("[providers] the labels of {root_id} are over {MAX_BYTES} bytes; only their start is read");
        }
        read.insert(root_id.into(), Read { stamp, labels: labels.clone(), corrupt });
        labels
    }

    /// Lines of the tree's file that were no label, at the last read.
    #[cfg(test)]
    pub(super) fn corrupt(&self, root_id: &str) -> usize {
        self.read.lock().unwrap().get(root_id).map_or(0, |r| r.corrupt)
    }

    /// Every label the tree holds, other processes' of this device included.
    pub fn held(&self, root_id: &str) -> BTreeSet<Label> {
        let mut all = self.from_file(root_id);
        all.extend(self.added.lock().unwrap_or_else(|e| e.into_inner()).get(root_id).into_iter().flatten().cloned());
        all
    }

    /// Adds labels to the tree. One appended line per new label, so two
    /// processes never lose each other's; a file at its cap keeps them in
    /// memory only.
    pub fn add(&self, root_id: &str, labels: impl IntoIterator<Item = Label>) {
        let before = self.held(root_id);
        let new: BTreeSet<Label> = labels.into_iter().filter(|l| !before.contains(l)).collect();
        if new.is_empty() {
            return;
        }
        let text: String = new.iter().map(|l| format!("{}\n", json!({ "kind": l.kind, "source": l.source }))).collect();
        self.added.lock().unwrap_or_else(|e| e.into_inner()).entry(root_id.to_string()).or_default().extend(new);
        let written = match self.file(root_id) {
            Some(file) if std::fs::symlink_metadata(&file).is_ok_and(|m| !m.file_type().is_file()) => Err(std::io::Error::other("it is no regular file")),
            Some(file) if std::fs::metadata(&file).map_or(0, |m| m.len()) + text.len() as u64 > MAX_BYTES => Err(std::io::Error::other("the file is at its cap")),
            Some(file) => append_private(&file, &text),
            None => Err(std::io::Error::other("the root id is no file name")),
        };
        if let Err(err) = written {
            log::warn!("[providers] the labels of {root_id} are kept in memory only: {err}");
        }
    }
}

/// Opens a file for reading without following a symlink or waiting on a
/// FIFO swapped in after the check, and only if it is a regular file.
fn open_regular(file: &Path) -> std::io::Result<std::fs::File> {
    let mut open = std::fs::OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        open.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = open.open(file)?;
    if !f.metadata()?.file_type().is_file() {
        return Err(std::io::Error::other("it is no regular file"));
    }
    Ok(f)
}

/// Appends to a file only the person reads (0600, its directory 0700).
pub(super) fn append_private(file: &Path, text: &str) -> std::io::Result<()> {
    let mut dir = std::fs::DirBuilder::new();
    dir.recursive(true);
    let mut open = std::fs::OpenOptions::new();
    open.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
        dir.mode(0o700);
        open.mode(0o600);
        // Never through a symlink, never waiting on a FIFO.
        open.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    if let Some(parent) = file.parent() {
        dir.create(parent)?;
    }
    open.open(file)?.write_all(text.as_bytes())
}
