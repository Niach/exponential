//! #FEED-405: a worktree is saved OR removed, never both at once.
//!
//! The background pusher took its snapshot while the ended session's worktree
//! was being removed ([`crate::leftover::remove_worktree`] deletes the content
//! first, `.git` last): the 897 files already gone went to
//! `refs/exp-wip/<branch>` as deletions, the next resume put that snapshot
//! back, and its stop-time WIP save committed it.
//!
//! - [`lock`]: one lock per worktree, machine-wide (the desktop app and the
//!   CLI daemon share the clones), held while a save reads the tree, while a
//!   removal deletes it and while a launch makes it.
//! - [`mark_removing`]: a note in the worktree's own git dir, written before
//!   the first file goes. The lock dies with its process, the note stays: a
//!   removal cut short (a quit, a crash) is seen by whoever comes next, and
//!   [`settle`] puts the missing files back (the removal had checked that
//!   the tree held no work).
//! - [`incomplete`]: the backstop for a removal that left no note (an older
//!   version, another program): most of the repository's top level is gone
//!   and nothing else changed. Such a tree is never saved as work, and a
//!   snapshot of one, pushed by an older version, is never restored
//!   ([`incomplete_commit`]).

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::auto_push::git_dir;
use crate::git_worktree::run_git;

/// How long a save, a removal or a launch waits for another one (a big build
/// dir takes a while to delete, a snapshot to push).
pub const LONG_WAIT: Duration = Duration::from_secs(300);
/// How long a background snapshot waits: it comes again.
pub const SHORT_WAIT: Duration = Duration::from_secs(10);

const POLL: Duration = Duration::from_millis(50);
const LOCKS_DIR: &str = ".exp-locks";
const REMOVING: &str = "exp-removing";

/// The line a save carries that deletes most of the top level and passed
/// [`incomplete`] (the session staged it): [`incomplete_commit`] trusts it.
const CHECKED: &str = "Exp-Worktree: complete";

/// The held lock of one worktree; dropping it releases.
#[derive(Debug)]
pub struct WorktreeLock {
    path: PathBuf,
    /// `None` = no OS lock to be had on this file system.
    file: Option<File>,
}

impl Drop for WorktreeLock {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            // Removed while held: a waiter sees its file is no longer the
            // one at the path and opens the new one (Windows keeps it).
            #[cfg(unix)]
            let _ = std::fs::remove_file(&self.path);
            let _ = file.unlock();
        }
    }
}

/// Beside the worktree in `<clone>.worktrees` (where no sandboxed session
/// can write); a worktree elsewhere has its lock in the temp dir.
fn lock_path(worktree: &Path) -> PathBuf {
    let parent = worktree.parent().unwrap_or(worktree);
    let parent = parent.canonicalize().unwrap_or_else(|_| parent.to_path_buf());
    let name = worktree.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if parent.to_string_lossy().ends_with(".worktrees") {
        return parent.join(LOCKS_DIR).join(format!("{name}.lock"));
    }
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parent.hash(&mut hasher);
    std::env::temp_dir().join("exp-worktree-locks").join(format!("{:016x}-{name}.lock", hasher.finish()))
}

/// Take `worktree`'s lock, waiting at most `wait`. Not reentrant. Err = who
/// holds it kept it. Blocking: never on a UI thread.
pub fn lock(worktree: &Path, wait: Duration) -> Result<WorktreeLock, String> {
    let path = lock_path(worktree);
    let deadline = Instant::now() + wait;
    loop {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|err| format!("{}: {err}", path.display()))?;
        match file.try_lock() {
            Ok(()) if still_at(&file, &path) => return Ok(WorktreeLock { path, file: Some(file) }),
            Ok(()) => continue,
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(err)) => {
                log::debug!("worktree lock: none on {}: {err}", path.display());
                return Ok(WorktreeLock { path, file: None });
            }
        }
        if Instant::now() >= deadline {
            return Err(format!("{} is being saved, removed or prepared by another task", worktree.display()));
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(unix)]
fn still_at(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(held), Ok(there)) => held.ino() == there.ino() && held.dev() == there.dev(),
        _ => false,
    }
}

/// Never removed there ([`WorktreeLock`]'s drop).
#[cfg(not(unix))]
fn still_at(_file: &File, _path: &Path) -> bool {
    true
}

/// Note in `worktree`'s git dir that its content is being deleted. Call it
/// with the lock held and the tree verified; no note, no removal.
pub fn mark_removing(worktree: &Path) -> Result<(), String> {
    let dir = git_dir(worktree).ok_or_else(|| "no git dir".to_string())?;
    crate::git_space::write_file(&dir.join(REMOVING), b"removing\n").map_err(|err| format!("the removal note: {err}"))
}

/// Finish what a removal cut short left behind: with the lock held and the
/// note there, no removal is running, so every tracked file missing from
/// the disk is put back and the note goes. The number of files restored
/// (0 = no note, or nothing was missing).
pub fn settle(worktree: &Path) -> Result<usize, String> {
    let Some(note) = git_dir(worktree).map(|dir| dir.join(REMOVING)) else {
        return Ok(0);
    };
    if std::fs::symlink_metadata(&note).is_err() {
        return Ok(0);
    }
    let git = |args: &[&str], op: &str| run_git(Some(worktree), args, None, op).map_err(|err| err.detail);
    let missing = || {
        git(&["ls-files", "-z", "--deleted"], "git ls-files --deleted")
            .map(|out| out.split('\0').filter(|path| !path.is_empty()).count())
    };
    let before = missing()?;
    if before > 0 {
        // Never forced: it fills in what is missing and fails on each file
        // edited since, which stays; so only what is still missing counts.
        let filled = git(&["-c", "core.longpaths=true", "checkout-index", "--all", "--quiet", "--index"], "git checkout-index");
        let left = missing()?;
        if left > 0 {
            return Err(format!("{left} file(s) of a removal cut short are not back: {}", filled.err().unwrap_or_default()));
        }
    }
    std::fs::remove_file(&note).map_err(|err| format!("the removal note: {err}"))?;
    log::warn!("{}: its removal was cut short, {before} file(s) restored", worktree.display());
    Ok(before)
}

/// Why `worktree` looks like a half-removed one, `None` when its changes
/// read as a session's work: more than half of the top-level entries of
/// `HEAD` are gone, a whole directory among them, every tracked change is a
/// deletion, none is staged and there is no new file (build output aside: a
/// missing `.gitignore` lists it). A session's own large deletion (below the
/// top level, a few top-level directories, anything staged, or along with
/// edits or new files) is work.
pub fn incomplete(worktree: &Path) -> Result<Option<String>, String> {
    let git = |args: &[&str], op: &str| run_git(Some(worktree), args, None, op).map_err(|err| err.detail);
    let status = git(
        &["--no-optional-locks", "status", "--porcelain=v1", "-z", "--untracked-files=normal", "--no-renames"],
        "git status (complete?)",
    )?;
    let mut deleted = 0usize;
    let mut tops: BTreeSet<&str> = BTreeSet::new();
    for entry in status.split('\0').filter(|entry| !entry.is_empty()) {
        if let Some(new) = entry.strip_prefix("?? ") {
            if new.split('/').any(crate::worktree_lifecycle::is_build_output_name) {
                continue;
            }
            return Ok(None);
        }
        let Some(path) = entry.strip_prefix(" D ") else {
            return Ok(None);
        };
        deleted += 1;
        tops.insert(path.split('/').next().unwrap_or(path));
    }
    if deleted == 0 {
        return Ok(None);
    }
    let tree = git(&["ls-tree", "-z", "HEAD"], "git ls-tree HEAD")?;
    Ok(mostly_gone(&tree, deleted, |name| {
        tops.contains(name) && std::fs::symlink_metadata(worktree.join(name)).is_err()
    }))
}

/// [`incomplete`] for a saved `commit` on `parent`: the snapshot of a tree
/// that was half removed.
pub fn incomplete_commit(worktree: &Path, parent: &str, commit: &str) -> Result<Option<String>, String> {
    let git = |args: &[&str], op: &str| run_git(Some(worktree), args, None, op).map_err(|err| err.detail);
    let diff = git(&["diff-tree", "-r", "-z", "--no-renames", "--name-status", parent, commit], "git diff-tree (snapshot)")?;
    let fields: Vec<&str> = diff.split('\0').filter(|field| !field.is_empty()).collect();
    if fields.is_empty() || fields.chunks(2).any(|change| change[0] != "D") {
        return Ok(None);
    }
    if git(&["log", "-1", "--format=%b", commit], "git log (snapshot)").is_ok_and(|body| body.lines().any(|line| line == CHECKED)) {
        return Ok(None);
    }
    let kept = git(&["ls-tree", "-z", "--name-only", commit], "git ls-tree (snapshot)")?;
    let kept: BTreeSet<&str> = kept.split('\0').collect();
    let tree = git(&["ls-tree", "-z", parent], "git ls-tree (snapshot's parent)")?;
    Ok(mostly_gone(&tree, fields.len() / 2, |name| !kept.contains(name)))
}

/// What a save of `tree` on `HEAD` adds to its message: [`CHECKED`] when the
/// tree would read as half removed, else nothing.
pub fn checked_mark(worktree: &Path, tree: &str) -> Result<String, String> {
    Ok(incomplete_commit(worktree, "HEAD", tree)?.map_or_else(String::new, |_| format!("\n{CHECKED}\n")))
}

/// Whether `gone` names more than half of the top-level entries of `tree`
/// (`git ls-tree -z`), a whole directory among them.
fn mostly_gone(tree: &str, deleted: usize, gone: impl Fn(&str) -> bool) -> Option<String> {
    let (mut total, mut missing, mut dirs) = (0usize, 0usize, 0usize);
    for (meta, name) in tree.split('\0').filter_map(|entry| entry.split_once('\t')) {
        total += 1;
        if gone(name) {
            missing += 1;
            dirs += usize::from(meta.contains(" tree "));
        }
    }
    (missing * 2 > total && dirs > 0).then(|| {
        format!("{missing} of the repository's {total} top-level entries are missing ({deleted} files) and nothing else changed")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::leftover::{remove_worktree, Verified};
    use crate::wip_save::{save_tracked_wip_commit, save_wip_commit, WipSave};
    use std::process::Command;

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    const DIRS: [&str; 5] = ["apps", "docs", "packages", "samples", "scripts"];

    /// A clone with five directories of 40 files and three root files, and
    /// a session worktree on `exp/A-1` in the layout.
    fn fixture(tag: &str) -> (TempDir, PathBuf, PathBuf) {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("exp-guard-{tag}-{}-{nanos}", std::process::id()));
        let clone = root.join("web");
        std::fs::create_dir_all(&clone).unwrap();
        git(&clone, &["init", "-q", "-b", "main"]);
        git(&clone, &["config", "user.name", "t"]);
        git(&clone, &["config", "user.email", "t@example.com"]);
        for dir in DIRS {
            std::fs::create_dir_all(clone.join(dir)).unwrap();
            for n in 0..40 {
                std::fs::write(clone.join(dir).join(format!("{n}.txt")), format!("{dir} {n}\n")).unwrap();
            }
        }
        for file in ["README.md", "LICENSE", "package.json"] {
            std::fs::write(clone.join(file), "x\n").unwrap();
        }
        git(&clone, &["add", "-A"]);
        git(&clone, &["commit", "-q", "-m", "base"]);
        let worktree = crate::git_worktree::worktree_path(&clone, "exp/A-1");
        git(&clone, &["worktree", "add", "-q", "-b", "exp/A-1", worktree.to_str().unwrap()]);
        (TempDir(root), clone, worktree)
    }

    fn half_removed(worktree: &Path) {
        for dir in ["docs", "samples", "scripts"] {
            std::fs::remove_dir_all(worktree.join(dir)).unwrap();
        }
        std::fs::remove_file(worktree.join("README.md")).unwrap();
        std::fs::remove_file(worktree.join("package.json")).unwrap();
        std::fs::remove_file(worktree.join("packages/1.txt")).unwrap();
    }

    /// A removal that starts in the middle of a save waits for it, then sees
    /// the new commit and deletes nothing.
    #[test]
    fn a_removal_waits_for_the_save_and_then_refuses() {
        let (_root, clone, worktree) = fixture("save-first");
        let verified = Verified { head: Verified::head_of(&worktree).unwrap(), allow_untracked: true };
        let saving = lock(&worktree, SHORT_WAIT).unwrap();
        let removal = {
            let (clone, worktree) = (clone.clone(), worktree.clone());
            std::thread::spawn(move || remove_worktree(&clone, &worktree, "remove", &verified))
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(!removal.is_finished(), "the removal waits for the save");
        assert!(worktree.join("docs/1.txt").exists());
        std::fs::write(worktree.join("docs/1.txt"), "work\n").unwrap();
        git(&worktree, &["commit", "-qam", "saved work"]);
        drop(saving);
        assert!(removal.join().unwrap().unwrap_err().detail.contains("new commits"));
        assert_eq!(git(&worktree, &["status", "--porcelain"]), "");
        assert_eq!(std::fs::read_to_string(worktree.join("docs/1.txt")).unwrap(), "work\n");
    }

    /// A save that starts in the middle of a removal commits nothing: it
    /// waits, and the worktree is gone.
    #[test]
    fn a_save_in_the_middle_of_a_removal_commits_nothing() {
        let (_root, clone, worktree) = fixture("remove-first");
        let head = git(&worktree, &["rev-parse", "HEAD"]);
        let removing = lock(&worktree, SHORT_WAIT).unwrap();
        mark_removing(&worktree).unwrap();
        half_removed(&worktree);
        let save = {
            let worktree = worktree.clone();
            std::thread::spawn(move || save_wip_commit(&worktree))
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(!save.is_finished(), "the save waits for the removal");
        git(&clone, &["worktree", "remove", "--force", worktree.to_str().unwrap()]);
        drop(removing);
        assert_eq!(save.join().unwrap(), WipSave::NotARepo);
        assert_eq!(git(&clone, &["rev-parse", "exp/A-1"]), head);
    }

    /// #FEED-405 as it happened: the background snapshot in the middle of a
    /// removal pushes nothing.
    #[test]
    fn a_snapshot_in_the_middle_of_a_removal_pushes_nothing() {
        let (_root, clone, worktree) = fixture("snapshot");
        let target = crate::auto_push::PushTarget { worktree: worktree.clone(), branch: "exp/A-1".into(), base_branch: Some("main".into()) };
        let removing = lock(&worktree, SHORT_WAIT).unwrap();
        mark_removing(&worktree).unwrap();
        half_removed(&worktree);
        let pushed = std::thread::spawn(move || crate::auto_push::push_wip(&target, false));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!pushed.is_finished(), "the snapshot waits for the removal");
        git(&clone, &["worktree", "remove", "--force", worktree.to_str().unwrap()]);
        drop(removing);
        assert_eq!(pushed.join().unwrap(), crate::auto_push::WipPush::Skipped("not a repository".into()));
    }

    /// The snapshot an older version pushed of a half-removed tree.
    #[test]
    fn a_half_removed_snapshot_is_told_from_work() {
        let (_root, _clone, worktree) = fixture("old-snapshot");
        half_removed(&worktree);
        git(&worktree, &["commit", "-qam", "half"]);
        assert!(incomplete_commit(&worktree, "HEAD^", "HEAD").unwrap().is_some());
        git(&worktree, &["reset", "-q", "--hard", "HEAD^"]);
        std::fs::remove_dir_all(worktree.join("docs")).unwrap();
        git(&worktree, &["commit", "-qam", "drop docs"]);
        assert_eq!(incomplete_commit(&worktree, "HEAD^", "HEAD").unwrap(), None);
    }

    /// A resume skips such a snapshot and keeps the commits under it.
    #[test]
    fn a_resume_skips_a_half_removed_snapshot_and_keeps_the_commits_under_it() {
        let (root, clone, worktree) = fixture("resume");
        let origin = root.0.join("origin.git");
        git(&root.0, &["clone", "-q", "--bare", clone.to_str().unwrap(), origin.to_str().unwrap()]);
        git(&clone, &["remote", "add", "origin", origin.to_str().unwrap()]);
        let start = git(&worktree, &["rev-parse", "HEAD"]);
        std::fs::write(worktree.join("docs/1.txt"), "agent work\n").unwrap();
        git(&worktree, &["commit", "-qam", "agent work"]);
        half_removed(&worktree);
        git(&worktree, &["commit", "-qam", crate::wip_save::WIP_COMMIT_MESSAGE]);
        git(&worktree, &["push", "-q", "origin", "HEAD:refs/exp-wip/exp/A-1"]);
        git(&worktree, &["reset", "-q", "--hard", &start]);
        let restored = crate::auto_push::restore_wip(&clone, &worktree, "exp/A-1", None);
        assert!(matches!(&restored, crate::auto_push::WipRestore::Skipped(why) if why.contains("half-removed")), "{restored:?}");
        assert_eq!(git(&worktree, &["log", "-1", "--format=%s"]), "agent work");
        assert_eq!(git(&worktree, &["status", "--porcelain"]), "");
        assert_eq!(std::fs::read_to_string(worktree.join("docs/1.txt")).unwrap(), "agent work\n");
    }

    /// Both really racing, many times: the branch never gets a deletion.
    #[test]
    fn a_save_and_a_removal_racing_never_commit_a_deletion() {
        for round in 0..8 {
            let (_root, clone, worktree) = fixture(&format!("race-{round}"));
            let head = git(&worktree, &["rev-parse", "HEAD"]);
            let verified = Verified { head: head.clone(), allow_untracked: true };
            let save = {
                let worktree = worktree.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(round * 12));
                    save_wip_commit(&worktree)
                })
            };
            let removed = remove_worktree(&clone, &worktree, "remove", &verified);
            let saved = save.join().unwrap();
            assert!(matches!(saved, WipSave::NotARepo | WipSave::Clean), "{saved:?}");
            assert!(removed.is_ok(), "{removed:?}");
            assert_eq!(git(&clone, &["rev-parse", "exp/A-1"]), head);
        }
    }

    /// A removal cut short by a quit: the next save puts the files back
    /// and keeps what was written since.
    #[test]
    fn a_removal_cut_short_is_undone_by_the_next_save() {
        let (_root, clone, worktree) = fixture("cut-short");
        let head = git(&worktree, &["rev-parse", "HEAD"]);
        mark_removing(&worktree).unwrap();
        half_removed(&worktree);
        assert_eq!(save_tracked_wip_commit(&worktree), WipSave::Clean);
        assert_eq!(git(&worktree, &["rev-parse", "HEAD"]), head);
        assert_eq!(git(&worktree, &["status", "--porcelain"]), "");

        mark_removing(&worktree).unwrap();
        half_removed(&worktree);
        std::fs::write(worktree.join("LICENSE"), "new\n").unwrap();
        assert!(matches!(save_wip_commit(&worktree), WipSave::Committed { .. }));
        assert_eq!(git(&worktree, &["show", "--name-status", "--format=", "HEAD"]), "M\tLICENSE");
        // Settled: the removal goes through now.
        let verified = Verified { head: Verified::head_of(&worktree).unwrap(), allow_untracked: true };
        remove_worktree(&clone, &worktree, "remove", &verified).unwrap();
        assert!(!worktree.exists());
    }

    /// Without the note (an older version, another program) the save and
    /// the snapshot refuse, and the disk stays as it is.
    #[test]
    fn a_half_removed_tree_without_a_note_is_refused() {
        let (_root, _clone, worktree) = fixture("no-note");
        let head = git(&worktree, &["rev-parse", "HEAD"]);
        half_removed(&worktree);
        for saved in [save_wip_commit(&worktree), save_tracked_wip_commit(&worktree)] {
            assert!(matches!(&saved, WipSave::Failed(why) if why.contains("5 of the repository's 8")), "{saved:?}");
        }
        let target = crate::auto_push::PushTarget { worktree: worktree.clone(), branch: "exp/A-1".into(), base_branch: Some("main".into()) };
        let pushed = crate::auto_push::push_wip(&target, false);
        assert!(matches!(&pushed, crate::auto_push::WipPush::Skipped(why) if why.contains("top-level")), "{pushed:?}");
        assert_eq!(git(&worktree, &["rev-parse", "HEAD"]), head);
    }

    /// A session's own large deletions are work and saved: whole
    /// directories, nearly everything when staged, or along with edits.
    #[test]
    fn a_sessions_own_large_deletion_is_saved() {
        let (_root, _clone, worktree) = fixture("own");
        for dir in ["docs", "samples"] {
            std::fs::remove_dir_all(worktree.join(dir)).unwrap();
        }
        for n in 1..40 {
            std::fs::remove_file(worktree.join(format!("packages/{n}.txt"))).unwrap();
        }
        assert!(matches!(save_wip_commit(&worktree), WipSave::Committed { .. }));
        assert_eq!(git(&worktree, &["show", "--name-status", "--format=", "HEAD"]).lines().count(), 119);

        let (_root, _clone, worktree) = fixture("own-staged");
        git(&worktree, &["rm", "-rq", "docs", "samples", "scripts", "packages", "README.md"]);
        assert!(matches!(save_tracked_wip_commit(&worktree), WipSave::Committed { .. }));
        assert_eq!(incomplete_commit(&worktree, "HEAD^", "HEAD").unwrap(), None, "a checked save is restored");

        let (_root, _clone, worktree) = fixture("own-moved");
        std::fs::create_dir_all(worktree.join("new")).unwrap();
        for dir in DIRS {
            std::fs::rename(worktree.join(dir), worktree.join("new").join(dir)).unwrap();
        }
        assert!(matches!(save_wip_commit(&worktree), WipSave::Committed { .. }));

        let (_root, _clone, worktree) = fixture("own-edits");
        half_removed(&worktree);
        std::fs::write(worktree.join("LICENSE"), "rewritten\n").unwrap();
        assert!(matches!(save_wip_commit(&worktree), WipSave::Committed { .. }));
    }
}
