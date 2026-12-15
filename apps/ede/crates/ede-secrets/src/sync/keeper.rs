//! The sync keeper's run (design v2 §5.4): Detected → BackedUp → DryRun →
//! Merged → Moved → Done, against a [`MergeTool`] (slice 2 runs
//! `keepassxc-cli merge`; this crate only has the trait). Every failure
//! ends in Failed with the main file and every conflict copy exactly as
//! they were.
//!
//! How it keeps that promise: the merge never runs on the main file. The
//! tool merges the backup's copies of the conflict copies, oldest first,
//! into a working copy of the main file inside the backup folder (`work/`).
//! Only then, if the conflict copies are still the ones detected and the
//! main file still has the bytes the backup holds, the result replaces the
//! main file in one rename (KeePassXC's own way of saving: a temporary
//! `<name>.XXXXXX` beside it, the shape Syncthing's recommended
//! `*.kdbx.??????` ignore pattern covers). The conflict copies are then
//! renamed into the backup's `moved/`. A failure after the replacement
//! renames the moved copies back and puts the backed-up main file back
//! (only if the main file still holds the merge result: a newer write by
//! KeePassXC or Syncthing is never clobbered; the run then says so). The
//! keeper deletes no file; the moves are renames on one filesystem (a
//! backup folder on another one fails the move step, which rolls back).
//!
//! The transitions are [`Phase::next`], locked by
//! `packages/ede/fixtures/secrets-sync.json`.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    backup::{self, sha256_file, sync_dir, Backup, BackupError, FileRecord, MOVED_DIR, RETENTION, WORK_DIR},
    naming::ConflictCopy,
    scan::conflicts_of,
};
use crate::adapter::Secret;

/// What opens a database: its password (from the sealed prompt, never
/// stored) and, when it has one, its key file. `Debug` prints no value.
#[derive(Debug)]
pub struct Credentials {
    pub password: Secret,
    pub key_file: Option<PathBuf>,
}

/// An entry as a report names it: metadata, never a value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryRef {
    pub uuid: String,
    pub title: String,
    /// The group path, outermost first.
    pub group: Vec<String>,
}

/// Which file of a merge: the one merged into, or the one merged from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Target,
    Source,
}

/// An entry changed on both sides: the newer version won as a whole; the
/// other side's change is only in the entry's History. The UI lists every
/// one ("Open in KeePassXC").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BothChanged {
    pub entry: EntryRef,
    pub winner: Side,
}

/// An entry one side had deleted permanently that the merge brought back
/// from the other side. Shown, never hidden.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Returned {
    pub entry: EntryRef,
    pub deleted_on: Side,
}

/// What one merge did (or a dry run would do).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub added: Vec<EntryRef>,
    pub changed_both: Vec<BothChanged>,
    pub returned: Vec<Returned>,
}

impl Report {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed_both.is_empty() && self.returned.is_empty()
    }
}

/// The tool failed; its text carries no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeError(pub String);

/// Merges one KeePass file into another (slice 2: `keepassxc-cli merge`,
/// `--dry-run` for [`MergeTool::dry_run`]). `target` is changed in place
/// by `merge` only; `source` never.
pub trait MergeTool {
    fn dry_run(&self, target: &Path, source: &Path, credentials: &Credentials) -> Result<Report, MergeError>;
    fn merge(&self, target: &Path, source: &Path, credentials: &Credentials) -> Result<Report, MergeError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Detected,
    BackedUp,
    DryRun,
    Merged,
    Moved,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Backup,
    DryRun,
    Merge,
    Move,
    Finish,
}

impl Step {
    fn as_str(self) -> &'static str {
        match self {
            Self::Backup => "backup",
            Self::DryRun => "dryRun",
            Self::Merge => "merge",
            Self::Move => "move",
            Self::Finish => "finish",
        }
    }
}

/// What moves a run on: a step's result, or the world changing under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Ok(Step),
    Failed(Step),
    /// A conflict copy appeared, went away or changed since detection.
    ConflictsChanged,
    /// The main file no longer has the bytes the backup holds.
    MainChanged,
}

impl Event {
    /// The fixture's spelling: `<step>.ok`, `<step>.failed`,
    /// `conflictsChanged`, `mainChanged`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "conflictsChanged" => return Some(Self::ConflictsChanged),
            "mainChanged" => return Some(Self::MainChanged),
            _ => {}
        }
        let (step, result) = s.split_once('.')?;
        let step = [Step::Backup, Step::DryRun, Step::Merge, Step::Move, Step::Finish].into_iter().find(|st| st.as_str() == step)?;
        match result {
            "ok" => Some(Self::Ok(step)),
            "failed" => Some(Self::Failed(step)),
            _ => None,
        }
    }
}

impl Phase {
    /// The step a phase waits on.
    pub fn step(self) -> Option<Step> {
        match self {
            Self::Detected => Some(Step::Backup),
            Self::BackedUp => Some(Step::DryRun),
            Self::DryRun => Some(Step::Merge),
            Self::Merged => Some(Step::Move),
            Self::Moved => Some(Step::Finish),
            Self::Done | Self::Failed => None,
        }
    }

    /// The transition table; `None` = the event cannot happen here.
    pub fn next(self, event: Event) -> Option<Phase> {
        let step = self.step()?;
        match event {
            Event::Ok(s) if s == step => Some(match self {
                Self::Detected => Self::BackedUp,
                Self::BackedUp => Self::DryRun,
                Self::DryRun => Self::Merged,
                Self::Merged => Self::Moved,
                _ => Self::Done,
            }),
            Event::Failed(s) if s == step => Some(Self::Failed),
            Event::ConflictsChanged | Event::MainChanged => Some(Self::Failed),
            _ => None,
        }
    }
}

/// The keeper's settings. Off unless turned on.
#[derive(Clone, Debug)]
pub struct KeeperConfig {
    pub enabled: bool,
    /// The KeePass files it looks after.
    pub known: Vec<PathBuf>,
    /// The synced folders (Syncthing's folder roots); the backup root may
    /// not be inside one, nor inside a known file's folder.
    pub synced_folders: Vec<PathBuf>,
    /// `None` = no backup place chosen, so no run.
    pub backup_root: Option<PathBuf>,
    pub retention: Duration,
}

impl Default for KeeperConfig {
    fn default() -> Self {
        Self { enabled: false, known: Vec::new(), synced_folders: Vec::new(), backup_root: None, retention: RETENTION }
    }
}

#[derive(Debug)]
pub enum KeeperError {
    Disabled,
    Unknown(PathBuf),
    NoBackupRoot,
    NoConflicts,
    Backup(BackupError),
    Tool(Step, MergeError),
    ConflictsChanged,
    MainChanged,
    Io(PathBuf, io::Error),
    /// The run failed and putting things back failed too: the backup folder
    /// holds every original.
    Rollback { cause: Box<KeeperError>, problem: String },
}

impl std::fmt::Display for KeeperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disabled => f.write_str("the sync keeper is off"),
            Self::Unknown(p) => write!(f, "{} is not a known file", p.display()),
            Self::NoBackupRoot => f.write_str("no backup folder is set"),
            Self::NoConflicts => f.write_str("no conflict copies"),
            Self::Backup(e) => e.fmt(f),
            Self::Tool(step, e) => write!(f, "the merge tool failed ({}): {}", step.as_str(), e.0),
            Self::ConflictsChanged => f.write_str("the conflict copies changed during the run"),
            Self::MainChanged => f.write_str("the file changed during the run"),
            Self::Io(p, e) => write!(f, "{}: {e}", p.display()),
            Self::Rollback { cause, problem } => write!(f, "{cause}; putting it back failed: {problem}"),
        }
    }
}

impl std::error::Error for KeeperError {}

/// One conflict copy's report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceReport {
    /// The conflict copy as it was in the synced folder.
    pub source: PathBuf,
    pub report: Report,
}

/// What a run did. `trail` = every phase it went through, in order.
#[derive(Debug)]
pub struct Outcome {
    pub trail: Vec<Phase>,
    pub detected: Vec<ConflictCopy>,
    pub backup: Option<Backup>,
    pub dry_run: Vec<SourceReport>,
    pub merged: Vec<SourceReport>,
    pub error: Option<KeeperError>,
}

impl Outcome {
    pub fn phase(&self) -> Option<Phase> {
        self.trail.last().copied()
    }
}

pub struct Keeper<'a> {
    pub config: &'a KeeperConfig,
    pub tool: &'a dyn MergeTool,
}

/// What a run changed so far, for the rollback.
#[derive(Default)]
struct Effects {
    /// The main file holds the merge result (its SHA-256).
    installed: Option<String>,
    /// (original path, where it went) of every moved conflict copy.
    moved: Vec<(PathBuf, PathBuf)>,
}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> KeeperError + '_ {
    move |e| KeeperError::Io(path.to_path_buf(), e)
}

fn paths(copies: &[ConflictCopy]) -> Vec<&Path> {
    copies.iter().map(|c| c.path.as_path()).collect()
}

/// Six characters for a temporary name, from the clock and the process.
fn suffix() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let digest = Sha256::digest(format!("{nanos}:{}:{:p}", std::process::id(), &nanos));
    digest.iter().take(6).map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect()
}

/// Replaces `main` with `from`'s bytes in one rename, only while `main`
/// still has the SHA-256 `expect`. The main file's mode is kept.
fn install(from: &Path, main: &Path, expect: &str) -> Result<(), KeeperError> {
    let (_, current) = sha256_file(main).map_err(io_at(main))?;
    if current != expect {
        return Err(KeeperError::MainChanged);
    }
    let mode = fs::metadata(main).map_err(io_at(main))?.permissions().mode() & 0o777;
    let name = main.file_name().and_then(|n| n.to_str()).ok_or_else(|| KeeperError::Io(main.to_path_buf(), io::Error::other("no file name")))?;
    let temp = main.with_file_name(format!("{name}.{}", suffix()));
    let result = (|| {
        let mut out = OpenOptions::new().write(true).create_new(true).mode(mode).open(&temp).map_err(io_at(&temp))?;
        let mut input = File::open(from).map_err(io_at(from))?;
        let mut bytes = Vec::new();
        input.read_to_end(&mut bytes).map_err(io_at(from))?;
        out.write_all(&bytes).and_then(|_| out.sync_all()).map_err(io_at(&temp))?;
        drop(out);
        let (_, wanted) = sha256_file(from).map_err(io_at(from))?;
        if sha256_file(&temp).map_err(io_at(&temp))?.1 != wanted {
            return Err(KeeperError::Backup(BackupError::Mismatch(from.to_path_buf())));
        }
        // Checked once more right before the rename: the window in which a
        // write by KeePassXC or Syncthing is lost is this one line.
        if sha256_file(main).map_err(io_at(main))?.1 != expect {
            return Err(KeeperError::MainChanged);
        }
        fs::rename(&temp, main).map_err(io_at(main))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return result;
    }
    sync_dir(main.parent().unwrap_or(Path::new("."))).map_err(io_at(main))
}

impl Keeper<'_> {
    /// Merges the conflict copies of `known` into it (see the module doc).
    pub fn run(&self, known: &Path, credentials: &Credentials, now: SystemTime) -> Outcome {
        let mut outcome = Outcome { trail: Vec::new(), detected: Vec::new(), backup: None, dry_run: Vec::new(), merged: Vec::new(), error: None };
        let start = (|| {
            if !self.config.enabled {
                return Err(KeeperError::Disabled);
            }
            if !self.config.known.iter().any(|k| k == known) {
                return Err(KeeperError::Unknown(known.to_path_buf()));
            }
            let root = self.config.backup_root.clone().ok_or(KeeperError::NoBackupRoot)?;
            let detected = conflicts_of(known).map_err(io_at(known))?;
            if detected.is_empty() {
                return Err(KeeperError::NoConflicts);
            }
            Ok((root, detected))
        })();
        let (root, detected) = match start {
            Ok(v) => v,
            Err(e) => {
                outcome.error = Some(e);
                return outcome;
            }
        };
        outcome.trail.push(Phase::Detected);
        outcome.detected = detected.clone();
        let mut effects = Effects::default();
        if let Err((event, error)) = self.steps(known, &root, &detected, credentials, now, &mut outcome, &mut effects) {
            let error = match rollback(&effects, known, outcome.backup.as_ref()) {
                Ok(()) => error,
                Err(problem) => KeeperError::Rollback { cause: Box::new(error), problem },
            };
            if let Some(backup) = outcome.backup.as_mut() {
                backup.manifest.moved.clear();
                let _ = backup.save();
            }
            advance(&mut outcome.trail, event);
            outcome.error = Some(error);
        }
        outcome
    }

    #[allow(clippy::too_many_arguments)]
    fn steps(&self, known: &Path, root: &Path, detected: &[ConflictCopy], credentials: &Credentials, now: SystemTime, outcome: &mut Outcome, effects: &mut Effects) -> Result<(), (Event, KeeperError)> {
        let failed = |step: Step| move |e: KeeperError| (Event::Failed(step), e);
        let check = |backup: &Backup, step: Step| -> Result<(), (Event, KeeperError)> {
            let now = conflicts_of(known).map_err(io_at(known)).map_err(failed(step))?;
            if paths(&now) != paths(detected) {
                return Err((Event::ConflictsChanged, KeeperError::ConflictsChanged));
            }
            for (copy, record) in detected.iter().zip(backup.conflicts()) {
                if sha256_file(&copy.path).map(|(_, sha)| sha != record.sha256).unwrap_or(true) {
                    return Err((Event::ConflictsChanged, KeeperError::ConflictsChanged));
                }
            }
            if sha256_file(known).map(|(_, sha)| sha != backup.main().sha256).unwrap_or(true) {
                return Err((Event::MainChanged, KeeperError::MainChanged));
            }
            Ok(())
        };

        // Backup.
        let mut synced = self.config.synced_folders.clone();
        synced.extend(self.config.known.iter().filter_map(|k| k.parent().map(Path::to_path_buf)));
        let backup = backup::backup(root, known, detected, &synced, now).map_err(KeeperError::Backup).map_err(failed(Step::Backup))?;
        outcome.backup = Some(backup);
        advance(&mut outcome.trail, Event::Ok(Step::Backup));
        let backup = outcome.backup.as_mut().unwrap();

        // Dry run, against a working copy of the main file.
        let work_dir = backup.dir.join(WORK_DIR);
        fs::DirBuilder::new().mode(0o700).create(&work_dir).map_err(io_at(&work_dir)).map_err(failed(Step::DryRun))?;
        let main_copy = backup.path_of(&backup.main().clone());
        let mut created = Vec::new();
        let work = backup::copy_verified(&main_copy, &work_dir, &backup.main().name.clone(), &NoProbe, &mut created).map_err(|e| {
            backup::clean_up(&work_dir, &created);
            (Event::Failed(Step::DryRun), KeeperError::Backup(e))
        })?;
        let work_path = work_dir.join(&work.name);
        backup.manifest.merged = Some(work);
        backup.save().map_err(io_at(&backup.dir)).map_err(failed(Step::DryRun))?;
        let sources: Vec<(PathBuf, FileRecord)> = detected.iter().map(|c| c.path.clone()).zip(backup.conflicts().iter().cloned()).collect();
        for (source, record) in &sources {
            let report = self.tool.dry_run(&work_path, &backup.path_of(record), credentials).map_err(|e| (Event::Failed(Step::DryRun), KeeperError::Tool(Step::DryRun, e)))?;
            outcome.dry_run.push(SourceReport { source: source.clone(), report });
        }
        check(backup, Step::DryRun)?;
        advance(&mut outcome.trail, Event::Ok(Step::DryRun));

        // Merge into the working copy, then replace the main file with it.
        for (source, record) in &sources {
            let report = self.tool.merge(&work_path, &backup.path_of(record), credentials).map_err(|e| (Event::Failed(Step::Merge), KeeperError::Tool(Step::Merge, e)))?;
            outcome.merged.push(SourceReport { source: source.clone(), report });
        }
        check(backup, Step::Merge)?;
        let (size, sha) = sha256_file(&work_path).map_err(io_at(&work_path)).map_err(failed(Step::Merge))?;
        install(&work_path, known, &backup.main().sha256).map_err(|e| match e {
            KeeperError::MainChanged => (Event::MainChanged, e),
            e => (Event::Failed(Step::Merge), e),
        })?;
        effects.installed = Some(sha.clone());
        if let Some(merged) = backup.manifest.merged.as_mut() {
            merged.size = size;
            merged.sha256 = sha;
        }
        backup.save().map_err(io_at(&backup.dir)).map_err(failed(Step::Merge))?;
        advance(&mut outcome.trail, Event::Ok(Step::Merge));

        // Move the conflict copies into the backup.
        let moved_dir = backup.dir.join(MOVED_DIR);
        match fs::DirBuilder::new().mode(0o700).create(&moved_dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists || !moved_dir.is_dir() => return Err((Event::Failed(Step::Move), KeeperError::Io(moved_dir, e))),
            _ => {}
        }
        for (source, record) in &sources {
            if sha256_file(source).map(|(_, sha)| sha != record.sha256).unwrap_or(true) {
                return Err((Event::ConflictsChanged, KeeperError::ConflictsChanged));
            }
            let dest = moved_dir.join(&record.name);
            if dest.exists() {
                return Err((Event::Failed(Step::Move), KeeperError::Io(dest, io::Error::from(io::ErrorKind::AlreadyExists))));
            }
            fs::rename(source, &dest).map_err(io_at(source)).map_err(failed(Step::Move))?;
            effects.moved.push((source.clone(), dest));
        }
        sync_dir(&moved_dir).and_then(|_| sync_dir(known.parent().unwrap_or(Path::new(".")))).map_err(io_at(&moved_dir)).map_err(failed(Step::Move))?;
        // A copy that arrived while the others moved is not merged: undo, so
        // the next run takes all of them.
        if !conflicts_of(known).map_err(io_at(known)).map_err(failed(Step::Move))?.is_empty() {
            return Err((Event::ConflictsChanged, KeeperError::ConflictsChanged));
        }
        advance(&mut outcome.trail, Event::Ok(Step::Move));

        // Finish: the manifest names what was moved, so retention can prune it.
        backup.manifest.moved = sources.iter().map(|(_, r)| r.clone()).collect();
        backup.save().map_err(io_at(&backup.dir)).map_err(failed(Step::Finish))?;
        advance(&mut outcome.trail, Event::Ok(Step::Finish));
        Ok(())
    }
}

struct NoProbe;
impl backup::Probe for NoProbe {}

fn advance(trail: &mut Vec<Phase>, event: Event) {
    let from = trail.last().copied().unwrap_or(Phase::Detected);
    trail.push(from.next(event).unwrap_or(Phase::Failed));
}

/// Puts back what a failed run changed: the moved conflict copies, then the
/// main file (only while it still holds the merge result).
fn rollback(effects: &Effects, known: &Path, backup: Option<&Backup>) -> Result<(), String> {
    let mut problems = Vec::new();
    for (original, moved) in effects.moved.iter().rev() {
        if original.exists() {
            problems.push(format!("{} exists again; its copy stays in {}", original.display(), moved.display()));
        } else if let Err(e) = fs::rename(moved, original) {
            problems.push(format!("{}: {e}", original.display()));
        }
    }
    if let (Some(merged), Some(backup)) = (&effects.installed, backup) {
        if let Err(e) = install(&backup.path_of(backup.main()), known, merged) {
            problems.push(format!("{} not restored ({e}); the original is in {}", known.display(), backup.dir.display()));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}
