//! The keeper's backup (#EDE-316): copies verified, a backup folder in the
//! synced folder refused, a source changing mid-copy, a copy that does not
//! match, permissions, and retention touching only its own folders.

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use common::{random_bytes, snapshot, Tree};
use ede_secrets::sync::{
    backup::{self, backup_with, prune, utc_stamp, BackupError, Probe, MANIFEST, RETENTION},
    scan::conflicts_of,
};

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

/// 2026-12-15T10:11:12Z.
const NOW: u64 = 1_797_329_472;

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_stamp_is_utc() {
    assert_eq!(utc_stamp(at(0)), "19700101T000000Z");
    assert_eq!(utc_stamp(at(NOW)), "20261215T101112Z");
    assert_eq!(utc_stamp(at(951_782_400)), "20000229T000000Z");
}

#[test]
fn backs_up_the_file_and_every_copy_verified_and_private() {
    let tree = Tree::new();
    let main = tree.write("Passwords.kdbx", 200_000);
    tree.write("Passwords.sync-conflict-20261215-101112-BBBBBBB.kdbx", 1000);
    tree.write("Passwords.sync-conflict-20261201-080000-AAAAAAA.kdbx", 0);
    tree.write("Passwords.kdbx.a1B2c3", 10);
    let before = snapshot(&tree.synced);
    let copies = conflicts_of(&main).unwrap();

    let backup = backup::backup(&tree.backups, &main, &copies, &[tree.synced.clone()], at(NOW)).unwrap();

    assert_eq!(backup.dir, tree.backups.join("Passwords").join("20261215T101112Z"));
    let names: Vec<&str> = backup.manifest.files.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Passwords.kdbx", "Passwords.sync-conflict-20261201-080000-AAAAAAA.kdbx", "Passwords.sync-conflict-20261215-101112-BBBBBBB.kdbx"]);
    for record in &backup.manifest.files {
        let copy = backup.dir.join(&record.name);
        assert_eq!(fs::read(&copy).unwrap(), fs::read(&record.source).unwrap());
        assert_eq!(mode(&copy), 0o600, "{}", record.name);
    }
    assert_eq!(mode(&backup.dir), 0o700);
    assert_eq!(mode(&tree.backups.join("Passwords")), 0o700);
    assert_eq!(mode(&backup.dir.join(MANIFEST)), 0o600);
    // Nothing else in the folder: no temporary names left behind.
    assert_eq!(fs::read_dir(&backup.dir).unwrap().count(), 4);
    backup::verify(&backup).unwrap();
    // The synced folder is untouched.
    assert_eq!(snapshot(&tree.synced), before);

    // A second run in the same second gets its own folder.
    let again = backup::backup(&tree.backups, &main, &copies, &[tree.synced.clone()], at(NOW)).unwrap();
    assert_eq!(again.dir.file_name().unwrap(), "20261215T101112Z-2");
}

#[test]
fn a_backup_folder_inside_a_synced_or_known_files_folder_is_refused() {
    let tree = Tree::new();
    let sub = tree.synced.join("vaults");
    fs::create_dir(&sub).unwrap();
    let main = sub.join("Passwords.kdbx");
    fs::write(&main, random_bytes(100)).unwrap();

    for (root, guarded) in [
        (tree.synced.join("backups"), vec![tree.synced.clone()]),
        (sub.join(".backups"), vec![]),
        (sub.clone(), vec![]),
        (tree.synced.join("a/../vaults/x"), vec![]),
    ] {
        let err = backup::backup(&root, &main, &[], &guarded, at(NOW)).unwrap_err();
        assert!(matches!(err, BackupError::Inside { .. }), "{}: {err}", root.display());
        assert!(!root.exists() || root == sub, "{} was created", root.display());
    }

    // A Syncthing folder root (`.stfolder`) above, though nobody named it.
    let other = tree.tmp.path().canonicalize().unwrap().join("Other");
    fs::create_dir(&other).unwrap();
    fs::create_dir(other.join(".stfolder")).unwrap();
    let err = backup::backup(&other.join("deep/backups"), &main, &[], &[], at(NOW)).unwrap_err();
    assert!(matches!(err, BackupError::Inside { .. }), "{err}");

    // A relative root is refused too.
    assert!(matches!(backup::backup(Path::new("backups"), &main, &[], &[], at(NOW)), Err(BackupError::Inside { .. })));
}

/// Appends to the source after its bytes were copied.
struct Grow;
impl Probe for Grow {
    fn copied(&self, source: &Path, _: &Path) {
        if source.file_name().unwrap().to_str().unwrap().contains("sync-conflict") {
            use std::io::Write;
            fs::OpenOptions::new().append(true).open(source).unwrap().write_all(b"more").unwrap();
        }
    }
}

/// Rewrites the source in place, same size, newer mtime.
struct Touch;
impl Probe for Touch {
    fn copied(&self, source: &Path, _: &Path) {
        let f = fs::OpenOptions::new().write(true).open(source).unwrap();
        f.set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
    }
}

/// Flips a byte of the copy after it was written.
struct Corrupt;
impl Probe for Corrupt {
    fn copied(&self, _: &Path, partial: &Path) {
        let mut bytes = fs::read(partial).unwrap();
        bytes[0] ^= 0xff;
        fs::write(partial, bytes).unwrap();
    }
}

#[test]
fn a_source_that_changes_while_copied_fails_and_leaves_nothing() {
    for probe in [&Grow as &dyn Probe, &Touch] {
        let tree = Tree::new();
        let main = tree.write("Passwords.kdbx", 5000);
        tree.write("Passwords.sync-conflict-20261215-101112-BBBBBBB.kdbx", 5000);
        let copies = conflicts_of(&main).unwrap();
        let err = backup_with(&tree.backups, &main, &copies, &[], at(NOW), probe).unwrap_err();
        assert!(matches!(err, BackupError::SourceChanged(_)), "{err}");
        assert_eq!(fs::read_dir(tree.backups.join("Passwords")).unwrap().count(), 0, "the failed run's folder is gone");
    }
}

#[test]
fn a_copy_that_does_not_match_fails() {
    let tree = Tree::new();
    let main = tree.write("Passwords.kdbx", 5000);
    let err = backup_with(&tree.backups, &main, &[], &[], at(NOW), &Corrupt).unwrap_err();
    assert!(matches!(err, BackupError::Mismatch(_)), "{err}");
    assert_eq!(fs::read_dir(tree.backups.join("Passwords")).unwrap().count(), 0);

    // And a finished backup whose copy changed later no longer verifies.
    let backup = backup::backup(&tree.backups, &main, &[], &[], at(NOW)).unwrap();
    fs::write(backup.dir.join("Passwords.kdbx"), random_bytes(5000)).unwrap();
    assert!(matches!(backup::verify(&backup), Err(BackupError::Mismatch(_))));
}

#[test]
fn retention_prunes_only_its_own_old_folders() {
    let tree = Tree::new();
    let main = tree.write("Passwords.kdbx", 300);
    tree.write("Passwords.sync-conflict-20261215-101112-BBBBBBB.kdbx", 300);
    let copies = conflicts_of(&main).unwrap();
    let day = 86_400;
    let old = backup::backup(&tree.backups, &main, &copies, &[], at(NOW - 31 * day)).unwrap();
    let recent = backup::backup(&tree.backups, &main, &copies, &[], at(NOW - 29 * day)).unwrap();
    // Old and ours, but someone put a file in it: kept.
    let touched = backup::backup(&tree.backups, &main, &copies, &[], at(NOW - 40 * day)).unwrap();
    fs::write(touched.dir.join("notes.txt"), b"mine").unwrap();
    // Old and ours, but its manifest names another folder (copied): kept.
    let copied = backup::backup(&tree.backups, &main, &[], &[], at(NOW - 50 * day)).unwrap();
    let renamed = copied.dir.with_file_name("19990101T000000Z");
    fs::rename(&copied.dir, &renamed).unwrap();
    // Folders that are not ours at all.
    let foreign = tree.backups.join("Passwords").join("20200101T000000Z");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("Passwords.kdbx"), b"x").unwrap();
    let unmarked = tree.backups.join("Other").join("old");
    fs::create_dir_all(&unmarked).unwrap();
    fs::write(unmarked.join(MANIFEST), br#"{"by":"someone","version":1,"created":0,"dir":"old","files":[]}"#).unwrap();
    // A symlink to an old backup of ours is not followed.
    let elsewhere = tree.tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&touched.dir, elsewhere.join("link")).unwrap();
    std::os::unix::fs::symlink(&touched.dir, tree.backups.join("Passwords").join("link")).unwrap();

    let pruned = prune(&tree.backups, at(NOW), RETENTION).unwrap();

    assert_eq!(pruned, [old.dir.clone()]);
    assert!(!old.dir.exists());
    assert!(recent.dir.join(MANIFEST).exists());
    assert!(touched.dir.join("notes.txt").exists() && touched.dir.join(MANIFEST).exists());
    assert!(renamed.join(MANIFEST).exists());
    assert!(foreign.join("Passwords.kdbx").exists());
    assert!(unmarked.join(MANIFEST).exists());
    assert!(main.exists() && conflicts_of(&main).unwrap().len() == 1, "the synced folder is never touched");

    // Nothing more to do on a second run; a missing root is no error.
    assert!(prune(&tree.backups, at(NOW), RETENTION).unwrap().is_empty());
    assert!(prune(&tree.tmp.path().join("none"), at(NOW), RETENTION).unwrap().is_empty());
}
