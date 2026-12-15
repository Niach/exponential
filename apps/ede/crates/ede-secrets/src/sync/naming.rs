//! Syncthing's conflict copies (design v2 §5): when two devices change a
//! file, Syncthing keeps the losing version as
//! `<stem>.sync-conflict-<YYYYMMDD>-<HHMMSS>-<DEVICE>.<ext>`: the stamp is
//! the losing device's local time, `<DEVICE>` the first seven characters of
//! its device id (base32, `A-Z2-7`), the extension the original's last one
//! (none when it had none). Everything else is not a conflict copy: a file
//! that merely contains `sync-conflict`, KeePassXC's temporary
//! `<name>.kdbx.XXXXXX`, `*.old.kdbx`, Syncthing's `.syncthing.<name>.tmp`.
//! `packages/ede/fixtures/secrets-sync.json` holds the cases.

use std::path::{Path, PathBuf};

const MARK: &str = ".sync-conflict-";

/// The stamp in a conflict copy's name, as written (`20261215-101112`):
/// local time of the device that lost, so only an order, not an instant.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    pub date: u32,
    pub time: u32,
}

impl Stamp {
    fn parse(date: &str, time: &str) -> Option<Self> {
        if date.len() != 8 || time.len() != 6 || !date.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = |s: &str, a: usize, b: usize| s[a..b].parse::<u32>().ok();
        let (month, day) = (n(date, 4, 6)?, n(date, 6, 8)?);
        let (hour, minute, second) = (n(time, 0, 2)?, n(time, 2, 4)?, n(time, 4, 6)?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        Some(Self { date: date.parse().ok()?, time: time.parse().ok()? })
    }
}

impl std::fmt::Display for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:08}-{:06}", self.date, self.time)
    }
}

/// A conflict copy's name taken apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictName {
    /// The name of the file it is a copy of (`Passwords.kdbx`).
    pub base: String,
    pub stamp: Stamp,
    pub device: String,
}

impl ConflictName {
    /// `None` for anything that is not exactly a conflict copy's name.
    pub fn parse(file_name: &str) -> Option<Self> {
        if file_name.starts_with(".syncthing.") {
            return None;
        }
        let at = file_name.rfind(MARK)?;
        let stem = &file_name[..at];
        let rest = &file_name[at + MARK.len()..];
        if stem.is_empty() {
            return None;
        }
        // `YYYYMMDD-HHMMSS-DEVICE` then the extension: none, or one dot and
        // no further dot (Go's filepath.Ext, which Syncthing uses).
        let (tag, ext) = match rest.find('.') {
            Some(dot) => (&rest[..dot], &rest[dot..]),
            None => (rest, ""),
        };
        if ext == "." || ext[ext.len().min(1)..].contains('.') {
            return None;
        }
        let mut parts = tag.split('-');
        let (date, time, device) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || device.len() != 7 || !device.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)) {
            return None;
        }
        let stamp = Stamp::parse(date, time)?;
        Some(Self { base: format!("{stem}{ext}"), stamp, device: device.to_string() })
    }
}

/// One conflict copy on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictCopy {
    pub path: PathBuf,
    pub name: ConflictName,
}

impl ConflictCopy {
    pub fn file_name(&self) -> &str {
        self.path.file_name().and_then(|n| n.to_str()).unwrap_or_default()
    }
}

/// Whether `candidate` is a conflict copy of `known` (same folder, the base
/// name recovered from it is `known`'s name).
pub fn conflict_of(known: &Path, candidate: &Path) -> Option<ConflictCopy> {
    if known.parent() != candidate.parent() {
        return None;
    }
    let name = ConflictName::parse(candidate.file_name()?.to_str()?)?;
    (Some(name.base.as_str()) == known.file_name()?.to_str()).then(|| ConflictCopy { path: candidate.to_path_buf(), name })
}

/// Oldest first by the stamp in the name, then by device and file name, so
/// the order never depends on the directory listing.
pub fn sort_oldest_first(copies: &mut [ConflictCopy]) {
    copies.sort_by(|a, b| (&a.name.stamp, &a.name.device, a.file_name()).cmp(&(&b.name.stamp, &b.name.device, b.file_name())));
}
