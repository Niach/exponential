//! The keeper's run against a fake merge tool (#EDE-316): success, a dry
//! run or a merge that fails (the files byte-identical afterwards), a new
//! conflict copy arriving mid-run, and the watcher.

mod common;

use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, SystemTime},
};

use common::{random_bytes, snapshot, Tree};
use ede_secrets::{
    adapter::Secret,
    sync::{
        backup::{MANIFEST, MOVED_DIR, WORK_DIR},
        keeper::*,
        scan::{conflicts_of, scan, Watcher},
    },
};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Ok,
    DryRunFails,
    /// Fails on the second source, after writing into the target.
    MergeFails,
    /// Another device's conflict copy lands while the merge runs.
    NewCopy,
    /// KeePassXC saves the main file while the merge runs.
    MainSaved,
    /// Something already sits where the newest copy would be moved to.
    BlockMove,
}

/// Merges by appending the source's bytes to the target.
struct Fake {
    mode: Mode,
    synced: PathBuf,
    merges: Cell<usize>,
}

impl Fake {
    fn report(source: &Path) -> Report {
        let entry = |t: &str| EntryRef { uuid: format!("uuid-{t}"), title: t.into(), group: vec!["Root".into()] };
        let name = source.file_name().unwrap().to_str().unwrap();
        Report { added: vec![entry(name)], changed_both: vec![BothChanged { entry: entry("Forge"), winner: Side::Source }], returned: vec![Returned { entry: entry("Old"), deleted_on: Side::Target }], unparsed: Vec::new() }
    }
}

impl MergeTool for Fake {
    fn dry_run(&self, target: &Path, source: &Path, credentials: &Credentials) -> Result<Report, MergeError> {
        assert_eq!(credentials.password.expose(), b"test-only");
        assert!(target.exists() && source.exists());
        if self.mode == Mode::DryRunFails {
            return Err(MergeError("invalid credentials".into()));
        }
        Ok(Self::report(source))
    }

    fn merge(&self, target: &Path, source: &Path, _: &Credentials) -> Result<Report, MergeError> {
        let n = self.merges.get() + 1;
        self.merges.set(n);
        let mut bytes = fs::read(target).unwrap();
        bytes.extend(fs::read(source).unwrap());
        fs::write(target, &bytes).unwrap();
        match self.mode {
            Mode::MergeFails if n == 2 => return Err(MergeError("broken pipe".into())),
            Mode::NewCopy if n == 1 => fs::write(self.synced.join("Passwords.sync-conflict-20261215-120000-NEWNEWN.kdbx"), random_bytes(64)).unwrap(),
            Mode::MainSaved if n == 1 => fs::write(self.synced.join("Passwords.kdbx"), random_bytes(64)).unwrap(),
            Mode::BlockMove if n == 1 => {
                let moved = target.parent().unwrap().parent().unwrap().join(MOVED_DIR);
                fs::create_dir(&moved).unwrap();
                fs::write(moved.join("Passwords.sync-conflict-20261215-101112-BBBBBBB.kdbx"), b"in the way").unwrap();
            }
            _ => {}
        }
        Ok(Self::report(source))
    }
}

struct Setup {
    tree: Tree,
    main: PathBuf,
    config: KeeperConfig,
    credentials: Credentials,
}

fn setup() -> Setup {
    let tree = Tree::new();
    let main = tree.write("Passwords.kdbx", 4096);
    tree.write("Passwords.sync-conflict-20261215-101112-BBBBBBB.kdbx", 2048);
    tree.write("Passwords.sync-conflict-20261201-080000-AAAAAAA.kdbx", 1024);
    tree.write("Other.kdbx", 10);
    tree.write("Passwords.kdbx.a1B2c3", 10);
    let config = KeeperConfig { enabled: true, known: vec![main.clone()], synced_folders: vec![tree.synced.clone()], backup_root: Some(tree.backups.clone()), ..KeeperConfig::default() };
    Setup { tree, main, config, credentials: Credentials { password: Secret::new(b"test-only".to_vec()), key_file: None } }
}

fn run(s: &Setup, mode: Mode) -> Outcome {
    let tool = Fake { mode, synced: s.tree.synced.clone(), merges: Cell::new(0) };
    Keeper { config: &s.config, tool: &tool }.run(&s.main, &s.credentials, SystemTime::now())
}

#[test]
fn off_by_default() {
    let config = KeeperConfig::default();
    assert!(!config.enabled);
    assert_eq!(config.retention, Duration::from_secs(30 * 86_400));
    let s = setup();
    let before = snapshot(&s.tree.synced);
    let tool = Fake { mode: Mode::Ok, synced: s.tree.synced.clone(), merges: Cell::new(0) };
    let outcome = Keeper { config: &config, tool: &tool }.run(&s.main, &s.credentials, SystemTime::now());
    assert!(matches!(outcome.error, Some(KeeperError::Disabled)));
    assert!(outcome.trail.is_empty());
    assert_eq!(snapshot(&s.tree.synced), before);
    assert!(!s.tree.backups.exists());
}

#[test]
fn merges_oldest_first_then_moves_the_copies_into_the_backup() {
    let s = setup();
    let main_before = fs::read(&s.main).unwrap();
    let copies = conflicts_of(&s.main).unwrap();
    let copy_bytes: Vec<Vec<u8>> = copies.iter().map(|c| fs::read(&c.path).unwrap()).collect();

    let outcome = run(&s, Mode::Ok);

    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    assert_eq!(outcome.trail, [Phase::Detected, Phase::BackedUp, Phase::DryRun, Phase::Merged, Phase::Moved, Phase::Done]);
    // The merge result is the main file with the copies appended, oldest first.
    let expected: Vec<u8> = main_before.iter().chain(&copy_bytes[0]).chain(&copy_bytes[1]).copied().collect();
    assert!(copies[0].file_name().contains("20261201"));
    assert_eq!(fs::read(&s.main).unwrap(), expected);
    assert!(conflicts_of(&s.main).unwrap().is_empty());
    // Both reports, per copy, with the entries the UI must show.
    assert_eq!(outcome.dry_run.len(), 2);
    assert_eq!(outcome.merged.iter().map(|r| r.source.clone()).collect::<Vec<_>>(), copies.iter().map(|c| c.path.clone()).collect::<Vec<_>>());
    assert_eq!(outcome.merged[0].report.changed_both[0].winner, Side::Source);
    assert_eq!(outcome.merged[0].report.returned[0].deleted_on, Side::Target);

    let backup = outcome.backup.unwrap();
    assert_eq!(fs::read(backup.dir.join("Passwords.kdbx")).unwrap(), main_before, "the backup holds the original");
    for (copy, bytes) in copies.iter().zip(&copy_bytes) {
        assert_eq!(&fs::read(backup.dir.join(MOVED_DIR).join(copy.file_name())).unwrap(), bytes);
        assert_eq!(&fs::read(backup.dir.join(copy.file_name())).unwrap(), bytes);
    }
    assert_eq!(fs::read(backup.dir.join(WORK_DIR).join("Passwords.kdbx")).unwrap(), expected);
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(backup.dir.join(MANIFEST)).unwrap()).unwrap();
    assert_eq!(manifest["moved"].as_array().unwrap().len(), 2);
    // Everything else in the synced folder is as it was; no temporary file left.
    let mut names: Vec<String> = fs::read_dir(&s.tree.synced).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Other.kdbx", "Passwords.kdbx", "Passwords.kdbx.a1B2c3"]);

    // A merged backup is still pruned whole once it is old enough.
    let later = SystemTime::now() + Duration::from_secs(31 * 86_400);
    assert_eq!(ede_secrets::sync::backup::prune(&s.tree.backups, later, s.config.retention).unwrap(), [backup.dir.clone()]);
    assert!(s.main.exists());
}

fn assert_untouched(s: &Setup, before: &[(PathBuf, Vec<u8>)], outcome: &Outcome, last: Phase) {
    assert_eq!(snapshot(&s.tree.synced), before, "the synced folder is byte for byte as it was");
    assert_eq!(outcome.phase(), Some(Phase::Failed));
    assert_eq!(outcome.trail[outcome.trail.len() - 2], last);
    if let Some(backup) = &outcome.backup {
        ede_secrets::sync::backup::verify(backup).unwrap();
    }
}

#[test]
fn a_failed_dry_run_changes_nothing() {
    let s = setup();
    let before = snapshot(&s.tree.synced);
    let outcome = run(&s, Mode::DryRunFails);
    assert!(matches!(&outcome.error, Some(KeeperError::Tool(Step::DryRun, e)) if e.0 == "invalid credentials"));
    assert_untouched(&s, &before, &outcome, Phase::BackedUp);
}

#[test]
fn a_failed_merge_changes_nothing() {
    let s = setup();
    let before = snapshot(&s.tree.synced);
    let outcome = run(&s, Mode::MergeFails);
    assert!(matches!(&outcome.error, Some(KeeperError::Tool(Step::Merge, _))), "{:?}", outcome.error);
    assert_untouched(&s, &before, &outcome, Phase::DryRun);
}

#[test]
fn a_failed_move_puts_the_main_file_and_the_moved_copies_back() {
    let s = setup();
    let before = snapshot(&s.tree.synced);
    let outcome = run(&s, Mode::BlockMove);
    assert!(matches!(&outcome.error, Some(KeeperError::Io(..))), "{:?}", outcome.error);
    assert_untouched(&s, &before, &outcome, Phase::Merged);
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(outcome.backup.unwrap().dir.join(MANIFEST)).unwrap()).unwrap();
    assert!(manifest["moved"].as_array().unwrap().is_empty());
}

#[test]
fn a_conflict_copy_arriving_mid_run_stops_it() {
    let s = setup();
    let outcome = run(&s, Mode::NewCopy);
    assert!(matches!(outcome.error, Some(KeeperError::ConflictsChanged)), "{:?}", outcome.error);
    assert_eq!(outcome.trail, [Phase::Detected, Phase::BackedUp, Phase::DryRun, Phase::Failed]);
    // The new copy is there; everything detected is as it was.
    let after = snapshot(&s.tree.synced);
    assert_eq!(after.len(), 6);
    let backup = outcome.backup.as_ref().unwrap();
    for record in &backup.manifest.files {
        assert_eq!(fs::read(&record.source).unwrap(), fs::read(backup.dir.join(&record.name)).unwrap(), "{}", record.name);
    }
    assert_eq!(conflicts_of(&s.main).unwrap().len(), 3, "the next run takes all three");
}

#[test]
fn a_main_file_saved_mid_run_is_never_overwritten() {
    let s = setup();
    let outcome = run(&s, Mode::MainSaved);
    assert!(matches!(outcome.error, Some(KeeperError::MainChanged)), "{:?}", outcome.error);
    assert_eq!(fs::read(&s.main).unwrap().len(), 64, "KeePassXC's save stands");
    assert_eq!(conflicts_of(&s.main).unwrap().len(), 2);
}

#[test]
fn no_copies_no_run() {
    let s = setup();
    for c in conflicts_of(&s.main).unwrap() {
        fs::remove_file(c.path).unwrap();
    }
    let outcome = run(&s, Mode::Ok);
    assert!(matches!(outcome.error, Some(KeeperError::NoConflicts)));
    assert!(outcome.trail.is_empty() && outcome.backup.is_none());
}

#[test]
fn an_unknown_file_or_no_backup_folder_is_refused() {
    let mut s = setup();
    let other = s.tree.synced.join("Other.kdbx");
    let tool = Fake { mode: Mode::Ok, synced: s.tree.synced.clone(), merges: Cell::new(0) };
    assert!(matches!(Keeper { config: &s.config, tool: &tool }.run(&other, &s.credentials, SystemTime::now()).error, Some(KeeperError::Unknown(_))));
    s.config.backup_root = None;
    assert!(matches!(run(&s, Mode::Ok).error, Some(KeeperError::NoBackupRoot)));
    s.config.backup_root = Some(s.tree.synced.join("backups"));
    let before = snapshot(&s.tree.synced);
    let outcome = run(&s, Mode::Ok);
    assert!(matches!(outcome.error, Some(KeeperError::Backup(_))), "{:?}", outcome.error);
    assert_eq!(outcome.trail, [Phase::Detected, Phase::Failed]);
    assert_eq!(snapshot(&s.tree.synced), before);
}

#[test]
fn scan_and_the_watcher_report_changes() {
    let s = setup();
    let other = s.tree.synced.join("Other.kdbx");
    let known = vec![s.main.clone(), other.clone()];
    let got = scan(&known).unwrap();
    assert_eq!(got[&s.main].len(), 2);
    assert!(got[&other].is_empty());

    let mut watcher = Watcher::new(known.clone());
    assert!(watcher.poll().unwrap().is_some(), "the first look reports");
    assert!(watcher.poll().unwrap().is_none());
    // A file that is not a conflict copy is no change.
    s.tree.write("Other.kdbx.Zz9Yy8", 10);
    assert!(watcher.poll().unwrap().is_none());
    s.tree.write("Other.sync-conflict-20261215-101112-CCCCCCC.kdbx", 10);
    assert_eq!(watcher.poll().unwrap().unwrap()[&other].len(), 1);

    let (tx, rx) = mpsc::channel();
    let handle = Watcher::new(known).spawn(Duration::from_millis(20), move |scan| tx.send(scan).unwrap());
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap()[&other].len(), 1);
    fs::remove_file(s.tree.synced.join("Other.sync-conflict-20261215-101112-CCCCCCC.kdbx")).unwrap();
    assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap()[&other].is_empty());
    drop(handle);
}

/// A backup folder on another filesystem than the synced folder (here
/// /dev/shm, a tmpfs): the copies are moved by a verified copy and a
/// removal, and a failure after that puts them back the same way.
#[test]
fn a_backup_on_another_filesystem_moves_by_verified_copy() {
    use std::os::unix::fs::MetadataExt;
    let shm = Path::new("/dev/shm");
    let Ok(other) = tempfile::tempdir_in(shm) else {
        eprintln!("skipped: no /dev/shm");
        return;
    };
    let mut s = setup();
    if fs::metadata(other.path()).unwrap().dev() == fs::metadata(&s.tree.synced).unwrap().dev() {
        eprintln!("skipped: /dev/shm is on the synced folder's filesystem");
        return;
    }
    let backups = other.path().canonicalize().unwrap().join("backups");
    s.config.backup_root = Some(backups.clone());
    let copies = conflicts_of(&s.main).unwrap();
    let copy_bytes: Vec<Vec<u8>> = copies.iter().map(|c| fs::read(&c.path).unwrap()).collect();

    let outcome = run(&s, Mode::Ok);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    assert_eq!(outcome.phase(), Some(Phase::Done));
    assert!(conflicts_of(&s.main).unwrap().is_empty());
    let backup = outcome.backup.unwrap();
    for (copy, bytes) in copies.iter().zip(&copy_bytes) {
        assert_eq!(&fs::read(backup.dir.join(MOVED_DIR).join(copy.file_name())).unwrap(), bytes);
    }
    let mut names: Vec<String> = fs::read_dir(&s.tree.synced).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Other.kdbx", "Passwords.kdbx", "Passwords.kdbx.a1B2c3"], "no temporary file left");

    // A failed move step across filesystems: everything back, byte for byte.
    let s = {
        let mut s = setup();
        s.config.backup_root = Some(other.path().canonicalize().unwrap().join("backups-2"));
        s
    };
    let before = snapshot(&s.tree.synced);
    let outcome = run(&s, Mode::BlockMove);
    assert!(matches!(&outcome.error, Some(KeeperError::Io(..))), "{:?}", outcome.error);
    assert_untouched(&s, &before, &outcome, Phase::Merged);
}
