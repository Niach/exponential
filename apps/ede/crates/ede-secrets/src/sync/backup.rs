//! The keeper's backup (design v2 §5): before anything touches a KeePass
//! file, the main file and every conflict copy are copied to
//! `<root>/<file stem>/<UTC stamp>/`, a folder outside everything Syncthing
//! syncs. Folders 0700, files 0600; each file is written under a temporary
//! name, fsynced, renamed, and verified against its source (size and
//! SHA-256). A source that changes while it is copied fails the backup. The
//! backup counts only once its manifest (`exponential-backup.json`) is
//! written; the manifest is also the mark [`prune`] looks for: it deletes
//! only folders this module made, older than [`RETENTION`], and only the
//! files the manifest names. Every check fails closed.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::naming::ConflictCopy;

pub const MANIFEST: &str = "exponential-backup.json";
/// The manifest's `by`: what makes a folder this module's.
pub const MARK: &str = "exponential-secrets";
pub const RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Where the merge result is built, and where conflict copies are moved to,
/// inside a backup folder.
pub const WORK_DIR: &str = "work";
pub const MOVED_DIR: &str = "moved";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRecord {
    pub name: String,
    pub source: PathBuf,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub by: String,
    pub version: u32,
    /// Unix seconds; retention counts from here, never from a file's mtime.
    pub created: u64,
    /// The folder's own name, so a copied or renamed manifest is not ours.
    pub dir: String,
    /// The main file first, then the conflict copies oldest first.
    pub files: Vec<FileRecord>,
    /// The merge result in `work/`, once the keeper built one.
    #[serde(default)]
    pub merged: Option<FileRecord>,
    /// Conflict copies moved into `moved/` after a merge.
    #[serde(default)]
    pub moved: Vec<FileRecord>,
}

/// A finished, verified backup.
#[derive(Clone, Debug)]
pub struct Backup {
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Backup {
    pub fn main(&self) -> &FileRecord {
        &self.manifest.files[0]
    }

    pub fn conflicts(&self) -> &[FileRecord] {
        &self.manifest.files[1..]
    }

    pub fn path_of(&self, record: &FileRecord) -> PathBuf {
        self.dir.join(&record.name)
    }

    /// Rewrites the manifest (temporary name, fsync, rename).
    pub fn save(&self) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.manifest).map_err(io::Error::other)?;
        let partial = self.dir.join(format!(".{MANIFEST}.partial"));
        let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&partial)?;
        let written = f.write_all(&bytes).and_then(|_| f.sync_all());
        if let Err(e) = written.and_then(|_| fs::rename(&partial, self.dir.join(MANIFEST))) {
            let _ = fs::remove_file(&partial);
            return Err(e);
        }
        sync_dir(&self.dir)
    }
}

#[derive(Debug)]
pub enum BackupError {
    /// The backup folder would be inside a synced or known file's folder.
    Inside { backup: PathBuf, folder: PathBuf },
    /// A source changed (size, mtime or inode) while it was copied.
    SourceChanged(PathBuf),
    /// A copy does not match its source.
    Mismatch(PathBuf),
    Io(PathBuf, io::Error),
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inside { backup, folder } => write!(f, "the backup folder {} is inside {}", backup.display(), folder.display()),
            Self::SourceChanged(p) => write!(f, "{} changed while it was copied", p.display()),
            Self::Mismatch(p) => write!(f, "the copy of {} does not match it", p.display()),
            Self::Io(p, e) => write!(f, "{}: {e}", p.display()),
        }
    }
}

impl std::error::Error for BackupError {}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> BackupError + '_ {
    move |e| BackupError::Io(path.to_path_buf(), e)
}

/// Test seam: called after a file's bytes are written and fsynced, before
/// the source is looked at again and the copy renamed into place.
#[doc(hidden)]
pub trait Probe {
    fn copied(&self, _source: &Path, _partial: &Path) {}
}

struct NoProbe;
impl Probe for NoProbe {}

/// Size and SHA-256 (hex) of a file's bytes.
pub fn sha256_file(path: &Path) -> io::Result<(u64, String)> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, hex(&hasher.finalize())))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// `path` made absolute and free of `.`/`..` and symlinks as far as it
/// exists; the part that does not exist yet is appended as written. A
/// relative path or one with `..` in its missing part is refused (`None`).
fn resolve(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut existing = path.to_path_buf();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            let mut out = real;
            for c in rest.iter().rev() {
                out.push(c);
            }
            return Some(out);
        }
        let name = existing.file_name()?.to_os_string();
        if Path::new(&name).components().any(|c| !matches!(c, Component::Normal(_))) {
            return None;
        }
        rest.push(name);
        existing = existing.parent()?.to_path_buf();
    }
}

/// Refuses a backup folder inside (or equal to) any of `guarded` (the
/// synced folders and every known file's folder), or inside a Syncthing
/// folder (an ancestor holding `.stfolder`).
pub fn check_location(backup: &Path, guarded: &[PathBuf]) -> Result<(), BackupError> {
    let inside = |folder: &Path| BackupError::Inside { backup: backup.to_path_buf(), folder: folder.to_path_buf() };
    let target = resolve(backup).ok_or_else(|| inside(Path::new("an unresolvable path")))?;
    for folder in guarded {
        let folder = resolve(folder).ok_or_else(|| inside(folder))?;
        if target.starts_with(&folder) {
            return Err(inside(&folder));
        }
    }
    for ancestor in target.ancestors() {
        if ancestor.join(".stfolder").exists() {
            return Err(inside(ancestor));
        }
    }
    Ok(())
}

/// `<YYYYMMDD>T<HHMMSS>Z` in UTC.
pub fn utc_stamp(at: SystemTime) -> String {
    let secs = at.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Howard Hinnant's civil_from_days.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn mkdir_private(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(dir)
}

fn identity(m: &fs::Metadata) -> (u64, Option<SystemTime>, u64, u64) {
    (m.len(), m.modified().ok(), m.dev(), m.ino())
}

/// Copies `source` to `dir/name` (0600, temporary name, fsync, rename,
/// fsync of the folder) and verifies the copy. `created` collects every
/// path made, for the caller's clean-up on failure.
pub(crate) fn copy_verified(source: &Path, dir: &Path, name: &str, probe: &dyn Probe, created: &mut Vec<PathBuf>) -> Result<FileRecord, BackupError> {
    let before = fs::metadata(source).map_err(io_at(source))?;
    if !before.is_file() {
        return Err(BackupError::Io(source.to_path_buf(), io::Error::other("not a regular file")));
    }
    let partial = dir.join(format!(".{name}.partial"));
    let mut out = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&partial).map_err(io_at(&partial))?;
    created.push(partial.clone());
    let mut input = File::open(source).map_err(io_at(source))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(io_at(source))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(io_at(&partial))?;
        size += n as u64;
    }
    out.sync_all().map_err(io_at(&partial))?;
    drop(out);
    probe.copied(source, &partial);
    let after = fs::metadata(source).map_err(io_at(source))?;
    if identity(&before) != identity(&after) || size != before.len() {
        return Err(BackupError::SourceChanged(source.to_path_buf()));
    }
    let dest = dir.join(name);
    if dest.exists() {
        return Err(BackupError::Io(dest, io::Error::from(io::ErrorKind::AlreadyExists)));
    }
    fs::rename(&partial, &dest).map_err(io_at(&dest))?;
    created.pop();
    created.push(dest.clone());
    sync_dir(dir).map_err(io_at(dir))?;
    let record = FileRecord { name: name.to_string(), source: source.to_path_buf(), size, sha256: hex(&hasher.finalize()) };
    verify_file(&dest, &record)?;
    Ok(record)
}

/// The file at `path` has `record`'s size and SHA-256.
pub fn verify_file(path: &Path, record: &FileRecord) -> Result<(), BackupError> {
    let (size, sha) = sha256_file(path).map_err(io_at(path))?;
    if size != record.size || sha != record.sha256 {
        return Err(BackupError::Mismatch(record.source.clone()));
    }
    Ok(())
}

/// Every file of a backup still matches its record.
pub fn verify(backup: &Backup) -> Result<(), BackupError> {
    backup.manifest.files.iter().try_for_each(|r| verify_file(&backup.path_of(r), r))
}

/// Removes what a failed backup made: the files it created, then its
/// folder (not recursively: anything else in it keeps it).
pub(crate) fn clean_up(dir: &Path, created: &[PathBuf]) {
    for path in created.iter().rev() {
        if path.parent() == Some(dir) {
            let _ = fs::remove_file(path);
        }
    }
    let _ = fs::remove_dir(dir);
}

/// Backs up `main` and its conflict copies under `root` (see the module
/// doc). `guarded` = the synced folders; the known files' folders are
/// always guarded too.
pub fn backup(root: &Path, main: &Path, copies: &[ConflictCopy], guarded: &[PathBuf], now: SystemTime) -> Result<Backup, BackupError> {
    backup_with(root, main, copies, guarded, now, &NoProbe)
}

#[doc(hidden)]
pub fn backup_with(root: &Path, main: &Path, copies: &[ConflictCopy], guarded: &[PathBuf], now: SystemTime, probe: &dyn Probe) -> Result<Backup, BackupError> {
    let mut folders = guarded.to_vec();
    folders.extend(main.parent().map(Path::to_path_buf));
    folders.extend(copies.iter().filter_map(|c| c.path.parent().map(Path::to_path_buf)));
    check_location(root, &folders)?;
    let stem = main.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty() && !s.starts_with('.')).ok_or_else(|| BackupError::Io(main.to_path_buf(), io::Error::other("no file name")))?;
    let name = main.file_name().and_then(|s| s.to_str()).unwrap_or(stem);

    if !root.exists() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(root).map_err(io_at(root))?;
    }
    let parent = root.join(stem);
    match mkdir_private(&parent) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(BackupError::Io(parent, e)),
    }
    // One folder per run; a second run in the same second gets `-2`, ….
    let stamp = utc_stamp(now);
    let mut dir_name = stamp.clone();
    let mut n = 1;
    let dir = loop {
        let dir = parent.join(&dir_name);
        match mkdir_private(&dir) {
            Ok(()) => break dir,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 100 => {
                n += 1;
                dir_name = format!("{stamp}-{n}");
            }
            Err(e) => return Err(BackupError::Io(dir, e)),
        }
    };
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(io_at(&dir))?;

    let mut created = Vec::new();
    let result = (|| {
        let mut files = vec![copy_verified(main, &dir, name, probe, &mut created)?];
        for copy in copies {
            files.push(copy_verified(&copy.path, &dir, copy.file_name(), probe, &mut created)?);
        }
        let created_at = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let backup = Backup { dir: dir.clone(), manifest: Manifest { by: MARK.into(), version: 1, created: created_at, dir: dir_name.clone(), files, merged: None, moved: Vec::new() } };
        verify(&backup)?;
        backup.save().map_err(io_at(&dir))?;
        Ok(backup)
    })();
    if result.is_err() {
        clean_up(&dir, &created);
    }
    result
}

/// The manifest of `dir` when it is one of ours: a regular file (not a
/// symlink), marked, naming `dir` itself.
fn own_manifest(dir: &Path) -> Option<Manifest> {
    let path = dir.join(MANIFEST);
    if !fs::symlink_metadata(&path).ok()?.file_type().is_file() {
        return None;
    }
    let manifest: Manifest = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
    (manifest.by == MARK && Some(manifest.dir.as_str()) == dir.file_name()?.to_str()).then_some(manifest)
}

/// The files `dir` may hold, by relative path; `None` when `dir` holds
/// anything else (another file, a symlink, a deeper folder), so it is kept.
fn deletable(dir: &Path, manifest: &Manifest) -> Option<Vec<PathBuf>> {
    let plain = |name: &str| Path::new(name).components().count() == 1 && !name.starts_with('.') && name != MANIFEST;
    let mut allowed: Vec<PathBuf> = manifest.files.iter().map(|r| PathBuf::from(&r.name)).collect();
    allowed.extend(manifest.merged.iter().map(|r| Path::new(WORK_DIR).join(&r.name)));
    allowed.extend(manifest.moved.iter().map(|r| Path::new(MOVED_DIR).join(&r.name)));
    if manifest.files.iter().chain(&manifest.merged).chain(&manifest.moved).any(|r| !plain(&r.name)) {
        return None;
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        let name = entry.file_name();
        if kind.is_dir() && (name == WORK_DIR || name == MOVED_DIR) {
            for inner in fs::read_dir(entry.path()).ok()? {
                let inner = inner.ok()?;
                if !inner.file_type().ok()?.is_file() {
                    return None;
                }
                found.push(Path::new(&name).join(inner.file_name()));
            }
        } else if kind.is_file() && name != MANIFEST {
            found.push(PathBuf::from(name));
        } else if name != MANIFEST {
            return None;
        }
    }
    found.iter().all(|f| allowed.contains(f)).then_some(found)
}

/// Deletes this module's backup folders under `root` older than `keep`
/// (by their manifest's `created`), and nothing else: an unmarked folder,
/// a folder holding anything its manifest does not name, a symlink, are
/// left alone. Returns the folders deleted. The first deletion that fails
/// stops the run.
pub fn prune(root: &Path, now: SystemTime, keep: Duration) -> io::Result<Vec<PathBuf>> {
    let mut pruned = Vec::new();
    let Ok(stems) = fs::read_dir(root) else { return Ok(pruned) };
    let now = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    for stem in stems {
        let stem = stem?;
        if !stem.file_type()?.is_dir() {
            continue;
        }
        for run in fs::read_dir(stem.path())? {
            let run = run?;
            let dir = run.path();
            if !run.file_type()?.is_dir() {
                continue;
            }
            let Some(manifest) = own_manifest(&dir) else { continue };
            if manifest.created.saturating_add(keep.as_secs()) >= now {
                continue;
            }
            let Some(files) = deletable(&dir, &manifest) else { continue };
            for file in &files {
                fs::remove_file(dir.join(file))?;
            }
            for sub in [WORK_DIR, MOVED_DIR] {
                if dir.join(sub).is_dir() {
                    fs::remove_dir(dir.join(sub))?;
                }
            }
            fs::remove_file(dir.join(MANIFEST))?;
            fs::remove_dir(&dir)?;
            pruned.push(dir);
        }
    }
    Ok(pruned)
}
