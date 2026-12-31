//! #EXP-1618: a session's work never lives only on one machine.
//!
//! Before this, the device pushed a session's branch only when the AGENT
//! did, and parked what was left on `exp/leftover-<id8>` when the session
//! ENDED. A device that went offline (or a session moved off one) took
//! every unpushed commit and every uncommitted edit with it: the
//! continuation on another device started over.
//!
//! Now the device pushes on its own, all the time, but ONLY to a hidden
//! ref, never to the branch (#EXP-1622: a pushed branch with an open PR got
//! commits the agent had not released and restarted its CI; the branch is
//! the agent's to push):
//!
//! - **the commits** ([`branch_state`]): whenever `HEAD` moved and carries
//!   commits `origin`'s branch lacks, they ride the snapshot below (or, on a
//!   clean tree, `HEAD` itself is parked on the ref);
//! - **the uncommitted work** ([`push_wip`]): a snapshot commit of the
//!   worktree (tracked changes and new files, never ignored ones) built in a
//!   TEMPORARY index (the agent's index, staging and `HEAD` are never
//!   touched), parented on `HEAD`, force-pushed to the hidden ref
//!   `refs/exp-wip/<branch>` (no branch in GitHub's list, no workflow run).
//!   Secret-looking files, big files and token-bearing contents stay out
//!   ([`secret_path`], [`secret_content`]). #EXP-2833: never to a PUBLIC
//!   origin ([`snapshot_refusal`]): a hidden ref is still readable by
//!   anyone there (a public GitHub repo published 121 of them);
//! - **when**: a 30 s `HEAD` check (after every agent commit), a snapshot
//!   every 3 minutes ([`AutoPusher`]), and on every run exit and every host
//!   shutdown ([`sync_worktree`], [`sync_live_runs`]): stop, interrupt, a
//!   move's kill, a quit, a daemon stop.
//!
//! A worktree prepared for the session elsewhere (a move, a resume on a
//! reclaimed worktree) continues from the pushed branch, fast-forwards to
//! the commits the snapshot carries AND puts the snapshot back as
//! uncommitted changes ([`restore_wip`]). The leftover
//! branch stays the last resort for what never reached origin (no network
//! at the end).
//!
//! Everything here is best effort and logged: a failed push is retried on
//! the next pass, never surfaced as a session error.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::git_worktree::{origin_has_ref, run_git, TokenUrl};
use crate::worktree_guard as guard;

/// The hidden ref namespace a branch's uncommitted-work snapshot lives in,
/// on `origin` and (as "what was last pushed") in the clone.
pub const WIP_REF_PREFIX: &str = "refs/exp-wip/";

/// The subject every snapshot commit carries ([`restore_wip`] tells a
/// snapshot from a plain `HEAD` parked on the ref by it).
pub const WIP_SNAPSHOT_SUBJECT: &str = "Exponential WIP snapshot";

/// How often a live run's `HEAD` is checked (a commit is pushed within it).
pub const HEAD_CHECK_EVERY: Duration = Duration::from_secs(30);

/// How often a live run's uncommitted work is snapshotted.
pub const WIP_EVERY: Duration = Duration::from_secs(3 * 60);

/// A file bigger than this stays out of a snapshot (build output, media).
pub const MAX_WIP_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// More changed paths than this: only the TRACKED ones are snapshotted (a
/// flood of new files is build output nobody ignored, not work).
pub const MAX_WIP_PATHS: usize = 2000;

/// The identity snapshot commits are made with (never the agent's: they are
/// the device's, and a worktree without one must not fail them).
const WIP_NAME: &str = "Exponential";
const WIP_EMAIL: &str = "noreply@exponential.local";

/// `refs/exp-wip/<branch>`.
pub fn wip_ref(branch: &str) -> String {
    format!("{WIP_REF_PREFIX}{branch}")
}

/// Where `HEAD` stands against `origin`'s branch ([`branch_state`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchPush {
    /// No git work tree here.
    NotARepo,
    /// `HEAD` is detached, unborn, or on another branch than the session's.
    NotOnBranch,
    /// The session's branch is the repository's default (or its base): the
    /// device never pushes there.
    Protected,
    /// A rebase, merge, cherry-pick or revert is in progress: not now.
    Busy,
    /// `origin` has every commit.
    UpToDate,
    /// `HEAD` carries `n` commits `origin`'s branch lacks: the agent's to
    /// push; meanwhile the WIP snapshot carries them.
    Unpushed(usize),
    /// `origin` has no such branch any more, but `HEAD`'s work landed in
    /// `origin/<base>` (the merge train squash-merged it and deleted the
    /// branch): nothing to carry, an old snapshot is dropped.
    Landed,
    /// Inspection failed; retried next pass.
    Failed(String),
}

impl BranchPush {
    /// `HEAD` is on `origin`'s branch (nothing of it lives only here).
    pub fn on_origin(&self) -> bool {
        matches!(self, Self::UpToDate | Self::Landed)
    }
}

/// What one [`push_wip`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WipPush {
    /// Nothing uncommitted, and no snapshot on `origin` to take back.
    Clean,
    /// The snapshot on `origin` already is this tree on this `HEAD`.
    Unchanged,
    /// Pushed `commit` (`skipped` = paths left out as secret or too big).
    Pushed { commit: String, skipped: Vec<String> },
    /// The tree is clean again: the old snapshot was deleted from `origin`.
    Dropped,
    /// Not attempted (the reason is for the log).
    Skipped(String),
    /// Snapshot or push failed; retried next pass.
    Failed(String),
}

/// One [`sync`] pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncReport {
    pub branch: BranchPush,
    pub wip: Option<WipPush>,
}

/// The session branch a worktree pushes to, and what it must never push to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushTarget {
    pub worktree: PathBuf,
    /// The session's branch (`exp/session-<id8>`, `exp/<IDENT>`).
    pub branch: String,
    /// What the branch was cut from: never pushed to.
    pub base_branch: Option<String>,
}

impl PushTarget {
    /// The worktree's own current branch as the target (a run exit, which
    /// knows only its cwd). `None` when detached or not a repo.
    pub fn of_worktree(worktree: &Path) -> Option<Self> {
        let branch = current_branch(worktree)?;
        Some(Self { worktree: worktree.to_path_buf(), branch, base_branch: None })
    }
}

fn is_repo(worktree: &Path) -> bool {
    // A worktree has a `.git` FILE, a clone a `.git` dir; a scratch dir has
    // neither (and may sit inside some unrelated repo, which is not ours).
    worktree.join(".git").exists()
}

fn git(worktree: &Path, args: &[&str], op: &str) -> Result<String, String> {
    run_git(Some(worktree), args, None, op).map_err(|err| err.detail)
}

/// `git symbolic-ref --short -q HEAD`: the branch, `None` when detached or
/// unborn-and-unnamed.
pub fn current_branch(worktree: &Path) -> Option<String> {
    if !is_repo(worktree) {
        return None;
    }
    git(worktree, &["symbolic-ref", "--short", "-q", "HEAD"], "git symbolic-ref HEAD")
        .ok()
        .map(|out| out.trim().to_string())
        .filter(|branch| !branch.is_empty())
}

fn rev(worktree: &Path, spec: &str) -> Option<String> {
    git(worktree, &["rev-parse", "--verify", "--quiet", spec], "git rev-parse")
        .ok()
        .map(|out| out.trim().to_string())
        .filter(|sha| !sha.is_empty())
}

/// The worktree's own git dir (`<clone>/.git/worktrees/<name>`).
pub(crate) fn git_dir(worktree: &Path) -> Option<PathBuf> {
    git(worktree, &["rev-parse", "--absolute-git-dir"], "git rev-parse --git-dir")
        .ok()
        // #EXP-2231: a sandboxed worktree's answer is used only inside it.
        .and_then(|out| crate::git_space::confine(worktree, PathBuf::from(out.trim())))
}

/// A history-rewriting operation is half done: pushing now would publish
/// its intermediate state.
pub(crate) fn op_in_progress(git_dir: &Path) -> bool {
    ["rebase-merge", "rebase-apply", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"]
        .iter()
        .any(|marker| git_dir.join(marker).exists())
}

/// The repository's default branch as `origin` names it (`origin/HEAD`),
/// else `main`/`master` when present.
fn default_branch(worktree: &Path) -> Option<String> {
    if let Ok(out) = git(
        worktree,
        &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"],
        "git symbolic-ref origin/HEAD",
    ) {
        if let Some(name) = out.trim().strip_prefix("origin/") {
            return Some(name.to_string());
        }
    }
    None
}

fn protected(target: &PushTarget) -> bool {
    let branch = target.branch.as_str();
    if target.base_branch.as_deref() == Some(branch) {
        return true;
    }
    match default_branch(&target.worktree) {
        Some(default) => default == branch,
        None => matches!(branch, "main" | "master"),
    }
}

/// Where `HEAD` stands against `origin/<branch>`. Read-only: the device
/// never pushes the branch (#EXP-1622), it only tells whether the WIP ref
/// has to carry commits.
pub fn branch_state(target: &PushTarget) -> BranchPush {
    let worktree = &target.worktree;
    if !is_repo(worktree) {
        return BranchPush::NotARepo;
    }
    if current_branch(worktree).as_deref() != Some(target.branch.as_str()) {
        return BranchPush::NotOnBranch;
    }
    if protected(target) {
        return BranchPush::Protected;
    }
    if git_dir(worktree).is_some_and(|dir| op_in_progress(&dir)) {
        return BranchPush::Busy;
    }
    let tracking = format!("refs/remotes/origin/{}", target.branch);
    let tracked = rev(worktree, &tracking).is_some();
    let range: Vec<String> = if tracked {
        vec!["HEAD".into(), "--not".into(), tracking]
    } else {
        vec!["HEAD".into(), "--not".into(), "--remotes=origin".into()]
    };
    let mut args = vec!["rev-list", "--count"];
    args.extend(range.iter().map(String::as_str));
    match git(worktree, &args, "git rev-list --count (auto-push)") {
        Ok(out) => match out.trim().parse::<usize>().unwrap_or(0) {
            0 => BranchPush::UpToDate,
            // A squash merge never puts the branch's own commits on origin:
            // once the train deleted the branch they counted as unpushed
            // forever and kept `HEAD` parked on the hidden ref.
            _ if !tracked && head_landed(target) => BranchPush::Landed,
            ahead => BranchPush::Unpushed(ahead),
        },
        Err(detail) => BranchPush::Failed(detail),
    }
}

/// `HEAD`'s work is in `origin/<base>` or `origin/<default>` (ancestry,
/// per-commit or squash patch equivalence: [`crate::prune::branch_landed`]).
fn head_landed(target: &PushTarget) -> bool {
    let worktree = &target.worktree;
    let Some(head) = rev(worktree, "HEAD") else {
        return false;
    };
    let mut bases: Vec<String> = target.base_branch.iter().cloned().collect();
    if let Some(default) = default_branch(worktree) {
        if !bases.contains(&default) {
            bases.push(default);
        }
    }
    bases.iter().any(|base| {
        rev(worktree, &format!("refs/remotes/origin/{base}")).is_some()
            && crate::prune::branch_landed(worktree, &head, &format!("origin/{base}"), &Default::default())
    })
}

/// Basenames that read like credentials and never leave the machine in a
/// snapshot (the agent may still commit them: its commits are its own).
pub fn secret_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if name == ".env" || (name.starts_with(".env.") && !env_template(&name)) {
        return true;
    }
    if name.ends_with(".env") && name != ".env" && !name.ends_with(".example.env") {
        return true;
    }
    const EXACT: &[&str] = &[
        ".npmrc",
        ".pypirc",
        ".netrc",
        "_netrc",
        ".git-credentials",
        "exp-git-credentials",
        ".mcp.json",
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        "credentials",
        "credentials.json",
        "secrets.json",
        "secrets.yaml",
        "secrets.yml",
        "service-account.json",
        ".htpasswd",
        "keystore.properties",
        "local.properties",
    ];
    const EXTENSIONS: &[&str] =
        &[".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".ppk", ".age", ".gpg", ".asc", ".kdbx"];
    EXACT.contains(&name.as_str())
        || EXTENSIONS.iter().any(|ext| name.ends_with(ext))
        || (name.starts_with("id_") && !name.contains('.'))
        || (name.starts_with("service-account") && name.ends_with(".json"))
}

fn env_template(name: &str) -> bool {
    [".example", ".sample", ".template", ".dist", ".defaults"].iter().any(|suffix| name.ends_with(suffix))
}

/// Contents carrying a live credential: a private key block or a token in a
/// known shape (a bare prefix in source code is no token).
pub fn secret_content(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    if text.contains("PRIVATE KEY-----") {
        return true;
    }
    const PREFIXES: &[(&str, usize)] = &[
        ("ghp_", 30),
        ("gho_", 30),
        ("ghs_", 30),
        ("ghu_", 30),
        ("github_pat_", 30),
        ("sk-ant-", 30),
        ("sk-proj-", 30),
        ("xoxb-", 20),
        ("xoxp-", 20),
        ("expu_", 24),
        ("glpat-", 20),
    ];
    let token_char = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    for (prefix, min) in PREFIXES {
        let mut from = 0;
        while let Some(at) = text[from..].find(prefix) {
            let start = from + at + prefix.len();
            let run = text[start..].chars().take_while(|c| token_char(*c)).count();
            if run >= *min {
                return true;
            }
            from = start;
        }
    }
    // AWS access key ids: AKIA + 16 upper-case alphanumerics.
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(at) = text[from..].find("AKIA") {
        let start = from + at + 4;
        if bytes.len() >= start + 16
            && bytes[start..start + 16].iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return true;
        }
        from = start;
    }
    false
}

/// One `git status --porcelain=v1 -z` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    path: String,
    untracked: bool,
}

fn status(worktree: &Path) -> Result<Vec<Change>, String> {
    // `--no-optional-locks`: never take the index lock under a running
    // agent (its own `git add` would fail on it).
    let out = git(
        worktree,
        &["--no-optional-locks", "status", "--porcelain=v1", "-z", "--untracked-files=all"],
        "git status (auto-push)",
    )?;
    let mut changes = Vec::new();
    let mut fields = out.split('\0').filter(|field| !field.is_empty());
    while let Some(entry) = fields.next() {
        if entry.len() < 4 {
            continue;
        }
        let (code, path) = entry.split_at(3);
        let x = code.as_bytes()[0];
        changes.push(Change { path: path.to_string(), untracked: code.starts_with("??") });
        // A rename/copy carries its source as the next field: it is a change
        // too (its removal).
        if matches!(x, b'R' | b'C') {
            if let Some(source) = fields.next() {
                changes.push(Change { path: source.to_string(), untracked: false });
            }
        }
    }
    Ok(changes)
}

/// A snapshot commit of the worktree's uncommitted work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub commit: String,
    pub tree: String,
    pub parent: String,
    /// Paths left out as secret-looking or too big.
    pub skipped: Vec<String>,
}

/// Why a path stays out of a snapshot, if it does.
fn exclude_reason(worktree: &Path, change: &Change) -> Option<&'static str> {
    if secret_path(&change.path) {
        return Some("secret");
    }
    let file = worktree.join(&change.path);
    let Ok(meta) = std::fs::symlink_metadata(&file) else {
        return None; // deleted: its removal is part of the snapshot
    };
    if !meta.is_file() {
        return None;
    }
    if meta.len() > MAX_WIP_FILE_BYTES {
        return Some("too big");
    }
    let mut bytes = Vec::new();
    if std::fs::File::open(&file).and_then(|mut f| f.read_to_end(&mut bytes)).is_ok() && secret_content(&bytes) {
        return Some("secret");
    }
    None
}

/// `changes` split into the paths a snapshot takes and the ones
/// [`exclude_reason`] keeps out.
fn split_excluded(worktree: &Path, changes: Vec<Change>) -> (Vec<String>, Vec<String>) {
    let mut skipped = Vec::new();
    let mut paths = Vec::new();
    for change in changes {
        match exclude_reason(worktree, &change) {
            Some(_) => skipped.push(change.path),
            None => paths.push(change.path),
        }
    }
    (paths, skipped)
}

/// #EXP-2039: the uncommitted paths a stop-time WIP commit
/// ([`crate::wip_save::save_wip_commit`]) may take, by the snapshot's
/// rules: only the tracked ones past [`MAX_WIP_PATHS`] changed paths (a
/// flood of new files is build output nobody ignored: an Xcode
/// DerivedData dir), never a secret-looking or oversized file. `(paths,
/// skipped)`; unlike a snapshot, too many TRACKED changes still commit.
pub(crate) fn stop_save_paths(worktree: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let mut changes = status(worktree)?;
    let mut flood = Vec::new();
    if changes.len() > MAX_WIP_PATHS {
        let (tracked, untracked): (Vec<Change>, Vec<Change>) = changes.into_iter().partition(|change| !change.untracked);
        changes = tracked;
        flood = untracked.into_iter().map(|change| change.path).collect();
    }
    let (paths, mut skipped) = split_excluded(worktree, changes);
    skipped.extend(flood);
    Ok((paths, skipped))
}

/// Build a snapshot of `worktree`'s uncommitted work WITHOUT touching it:
/// a temporary index seeded from `HEAD`, the changed paths added to it
/// (minus [`exclude_reason`]'s), written as a tree and committed on `HEAD`.
/// `Ok(None)` = nothing uncommitted survives the filters.
pub fn snapshot(worktree: &Path, branch: &str) -> Result<Option<Snapshot>, String> {
    let head = rev(worktree, "HEAD").ok_or_else(|| "no HEAD commit".to_string())?;
    let mut changes = status(worktree)?;
    if changes.is_empty() {
        return Ok(None);
    }
    if changes.len() > MAX_WIP_PATHS {
        changes.retain(|change| !change.untracked);
        if changes.len() > MAX_WIP_PATHS {
            return Err(format!("{} changed paths: too many to snapshot", changes.len()));
        }
    }
    let (paths, skipped) = split_excluded(worktree, changes);
    let head_tree = rev(worktree, "HEAD^{tree}").ok_or_else(|| "no HEAD tree".to_string())?;
    if paths.is_empty() {
        return Ok(None);
    }
    let dir = git_dir(worktree).ok_or_else(|| "no git dir".to_string())?;
    let index = dir.join("exp-wip-index");
    let pathspec = dir.join("exp-wip-paths");
    let _ = std::fs::remove_file(&index);
    let mut list = Vec::new();
    for path in &paths {
        list.extend_from_slice(path.as_bytes());
        list.push(0);
    }
    // #EXP-2231: a git dir a teammate may write: never through a link.
    let _ = std::fs::remove_file(&pathspec);
    crate::git_space::write_file(&pathspec, &list).map_err(|err| format!("write pathspec: {err}"))?;
    let result = (|| {
        let local = |args: &[&str]| -> Result<String, String> {
            let mut command = terminal::process::Git::new()
                .args(args)
                .current_dir(worktree)
                .env("GIT_INDEX_FILE", &index)
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("LC_ALL", "C")
                .env("GIT_AUTHOR_NAME", WIP_NAME)
                .env("GIT_AUTHOR_EMAIL", WIP_EMAIL)
                .env("GIT_COMMITTER_NAME", WIP_NAME)
                .env("GIT_COMMITTER_EMAIL", WIP_EMAIL)
                .command()
                .map_err(|err| err.to_string())?;
            let output = command.output().map_err(|err| err.to_string())?;
            if output.status.success() {
                Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        };
        local(&["read-tree", "HEAD"])?;
        let spec = pathspec.to_string_lossy().into_owned();
        local(&[
            "--literal-pathspecs",
            "add",
            "-A",
            "--ignore-errors",
            &format!("--pathspec-from-file={spec}"),
            "--pathspec-file-nul",
        ])?;
        let tree = local(&["write-tree"])?;
        if tree == head_tree {
            return Ok(None);
        }
        let mark = guard::checked_mark(worktree, &tree)?;
        let message = format!(
            "{WIP_SNAPSHOT_SUBJECT}\n\nUncommitted work on {branch}, saved by the device so the session can \
continue anywhere. Not part of the branch.\n{mark}"
        );
        let commit = local(&["-c", "commit.gpgsign=false", "commit-tree", &tree, "-p", &head, "-m", &message])?;
        Ok(Some(Snapshot { commit, tree, parent: head.clone(), skipped: skipped.clone() }))
    })();
    let _ = std::fs::remove_file(&index);
    let _ = std::fs::remove_file(&pathspec);
    result
}

/// What `refs/exp-wip/<branch>` last pushed from this clone points at.
fn pushed_wip(worktree: &Path, branch: &str) -> Option<String> {
    rev(worktree, &wip_ref(branch))
}

fn tree_and_parent(worktree: &Path, commit: &str) -> Option<(String, Option<String>)> {
    let tree = rev(worktree, &format!("{commit}^{{tree}}"))?;
    Some((tree, rev(worktree, &format!("{commit}^1"))))
}

/// Park `commit` on the branch's hidden ref, under the worktree's lock: a
/// background snapshot still on its way never lands on top of it.
pub(crate) fn push_wip_commit(target: &PushTarget, commit: &str) -> Result<(), String> {
    let _lock = guard::lock(&target.worktree, guard::LONG_WAIT)?;
    if being_prepared(&target.worktree, &target.branch)? {
        return Err("a launch is preparing the worktree".into());
    }
    push_wip_commit_locked(target, commit)
}

/// In the clone's common git dir, per branch: origin's snapshot is not known
/// to be back or kept. Written before a prepare fetches it, cleared once it is
/// restored or saved: a failure or a crash in between leaves it, and it
/// outlives the worktree. Holds the snapshot the worktree's own changes
/// already grew from (nothing to save when origin still has that one), else
/// nothing.
const UNRESTORED_MARK: &str = "exp-wip-unrestored";

/// Beside it: the saved refs the session was not told about yet, one a line.
const UNTOLD_MARK: &str = "exp-wip-untold";

/// Snapshots that could not be put back, `<branch>/<saved at>-<sha8>`.
const SAVED_REF_PREFIX: &str = "refs/exp-wip-saved/";

/// How long a clone keeps one.
const SAVED_FOR_SECS: u64 = 30 * 24 * 60 * 60;

/// How long one whose session could not be told.
const SAVED_UNTOLD_FOR_SECS: u64 = 90 * 24 * 60 * 60;

/// In the clone's common git dir, per branch: a launch makes or reuses the
/// worktree and has not looked at the saved work yet ([`preparing`]).
const PREPARING_MARK: &str = "exp-wip-preparing";

/// The longest a launch counts as still at it.
const PREPARING_FOR: Duration = Duration::from_secs(2 * 60 * 60);

/// Held from before a launch makes the worktree until its saved work is back
/// ([`restore_wip`]): the background pass skips the branch meanwhile. A pass
/// between the two would see a clean tree and delete the snapshot from origin.
#[must_use = "the pass sees the worktree again once this drops"]
pub struct Preparing {
    file: Option<PathBuf>,
    token: String,
    restored: bool,
}

impl Preparing {
    /// [`restore_wip`] has run: the pass may look at the branch again.
    pub fn done(mut self) {
        self.restored = true;
    }
}

pub fn preparing(clone: &Path, branch: &str) -> Preparing {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let token = format!("{} {}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let file = branch_file(clone, PREPARING_MARK, branch).filter(|file| {
        write_mark(file, &token).inspect_err(|err| log::warn!("auto-push: {branch}: the launch is not marked: {err}")).is_ok()
    });
    Preparing { file, token, restored: false }
}

impl Drop for Preparing {
    fn drop(&mut self) {
        // A second launch of the branch wrote its own over it.
        if let Some(file) = self.file.take().filter(|file| crate::git_space::read_file(file).is_ok_and(|text| text == self.token)) {
            // One that failed first reads as died: nobody looked at the saved work.
            let _ = if self.restored { std::fs::remove_file(file).map_err(|err| err.to_string()) } else { write_mark(&file, "0") };
        }
    }
}

/// Whether a launch is at `branch` right now. One that died or failed is turned into
/// [`UNRESTORED_MARK`]: nobody looked at the saved work.
fn being_prepared(worktree: &Path, branch: &str) -> Result<bool, String> {
    let Some(file) = branch_file(worktree, PREPARING_MARK, branch) else {
        return Ok(false);
    };
    let Ok(meta) = std::fs::symlink_metadata(&file) else {
        return Ok(false);
    };
    let recent = meta.modified().ok().and_then(|at| at.elapsed().ok()).is_none_or(|age| age < PREPARING_FOR);
    let text = crate::git_space::read_file(&file).unwrap_or_default();
    let pid = text.split(' ').next().and_then(|pid| pid.parse::<u32>().ok());
    if recent && pid.is_some_and(crate::process::is_alive) {
        return Ok(true);
    }
    mark_unrestored(worktree, branch)?;
    let _ = std::fs::remove_file(&file);
    Ok(false)
}

/// A branch's own file in the clone's common git dir.
fn branch_file(worktree: &Path, name: &str, branch: &str) -> Option<PathBuf> {
    // #EXP-2231: a sandboxed worktree's pointer is used only inside it.
    let common = crate::git_space::confine(worktree, ecode::exp_git::common_dir(&git_dir(worktree)?))?;
    Some(common.join(format!("{name}-{}", branch.replace('%', "%25").replace('/', "%2F"))))
}

fn write_mark(path: &Path, text: &str) -> Result<(), String> {
    // #EXP-2231: never through a link.
    let _ = std::fs::remove_file(path);
    crate::git_space::write_file(path, text.as_bytes()).map_err(|err| format!("write {}: {err}", path.display()))
}

/// [`UNRESTORED_MARK`]'s content; `None` = not marked.
fn unrestored(worktree: &Path, branch: &str) -> Option<String> {
    let mark = branch_file(worktree, UNRESTORED_MARK, branch)?;
    // One that is there but unreadable still counts.
    std::fs::symlink_metadata(&mark).ok()?;
    Some(crate::git_space::read_file(&mark).unwrap_or_default().trim().to_string())
}

/// Before the fetch, which moves the clone's memory of the snapshot.
fn mark_unrestored(worktree: &Path, branch: &str) -> Result<(), String> {
    let mark = branch_file(worktree, UNRESTORED_MARK, branch).ok_or_else(|| "no git dir".to_string())?;
    let held = if current_branch(worktree).as_deref() == Some(branch) && has_changes(worktree) {
        // Changes made under a mark grew from what that one names.
        unrestored(worktree, branch).or_else(|| pushed_wip(worktree, branch))
    } else {
        None
    };
    write_mark(&mark, &held.unwrap_or_default())
}

fn clear_unrestored(worktree: &Path, branch: &str) -> Result<(), String> {
    match branch_file(worktree, UNRESTORED_MARK, branch).map(std::fs::remove_file) {
        Some(Err(err)) if err.kind() != std::io::ErrorKind::NotFound => Err(format!("clear the unrestored mark: {err}")),
        _ => Ok(()),
    }
}

fn has_changes(worktree: &Path) -> bool {
    status(worktree).is_ok_and(|changes| !changes.is_empty())
}

/// The commits the device itself makes of uncommitted work.
const SAVE_SUBJECTS: [&str; 3] = [WIP_SNAPSHOT_SUBJECT, crate::wip_save::WIP_COMMIT_MESSAGE, crate::wip_save::WIP_FINISH_COMMIT_MESSAGE];

/// Whether `snapshot` holds commits or file contents `HEAD` lacks. Anything
/// git can't answer counts as yes.
fn holds_more_than_head(worktree: &Path, snapshot: &str) -> bool {
    let parent = format!("{snapshot}^1");
    let subject = git(worktree, &["log", "-1", "--format=%s", snapshot], "git log (wip)").unwrap_or_default();
    // #FEED-405: a half-removed tree is no work, only the commits under it.
    let half_removed = SAVE_SUBJECTS.contains(&subject.trim())
        && matches!(guard::incomplete_commit(worktree, &parent, snapshot), Ok(Some(_)));
    let uncommitted = subject.trim() == WIP_SNAPSHOT_SUBJECT;
    let commits = if uncommitted || half_removed { &parent } else { snapshot };
    if !is_ancestor(worktree, commits, "HEAD") {
        return true;
    }
    if half_removed || !uncommitted {
        return false;
    }
    let changed = |from: &str| {
        git(worktree, &["diff-tree", "-r", "-z", "--no-renames", "--name-only", from, snapshot], "git diff-tree (wip)")
            .map(|out| out.split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect::<std::collections::HashSet<_>>())
    };
    match (changed(&parent), changed("HEAD")) {
        (Ok(saved), Ok(differs)) => !saved.is_disjoint(&differs),
        _ => true,
    }
}

/// Keeps `snapshot` in the clone under [`SAVED_REF_PREFIX`] when `HEAD` lacks
/// some of it, and notes that the session must hear of it ([`tell_saved`]).
fn save_unrestored(worktree: &Path, branch: &str, snapshot: &str) -> Result<(), String> {
    let prefix = format!("{SAVED_REF_PREFIX}{branch}/");
    let here = git(worktree, &["for-each-ref", "--points-at", snapshot, "--format=%(refname)", &prefix], "git for-each-ref (saved work)")?;
    if !here.trim().is_empty() || !holds_more_than_head(worktree, snapshot) {
        return Ok(());
    }
    save_for_session(worktree, branch, snapshot)
}

fn save_for_session(worktree: &Path, branch: &str, snapshot: &str) -> Result<(), String> {
    let prefix = format!("{SAVED_REF_PREFIX}{branch}/");
    let saved = format!("{prefix}{}-{}", crate::run_registry::now_secs(), &snapshot[..8.min(snapshot.len())]);
    git(worktree, &["update-ref", &saved, snapshot], "git update-ref (saved work)")?;
    log::info!("auto-push: {branch}: the last device's snapshot is kept as {saved}");
    if let Some(untold) = branch_file(worktree, UNTOLD_MARK, branch) {
        let before = crate::git_space::read_file(&untold).unwrap_or_default();
        if let Err(err) = write_mark(&untold, &format!("{before}{saved}\n")) {
            log::warn!("auto-push: {branch}: the session will not hear of {saved}: {err}");
        }
    }
    Ok(())
}

/// Deletes the clone's saved snapshots older than [`SAVED_FOR_SECS`]
/// ([`SAVED_UNTOLD_FOR_SECS`] for one its session was not told about).
fn prune_saved(worktree: &Path, now: u64) {
    let Ok(refs) = git(worktree, &["for-each-ref", "--format=%(refname)", SAVED_REF_PREFIX], "git for-each-ref (saved work)") else {
        return;
    };
    for saved in refs.lines() {
        let at = saved.rsplit('/').next().and_then(|name| name.split('-').next()).and_then(|at| at.parse::<u64>().ok());
        let branch = saved.strip_prefix(SAVED_REF_PREFIX).and_then(|rest| rest.rsplit_once('/')).map(|(branch, _)| branch);
        let untold = || {
            let file = branch.and_then(|branch| branch_file(worktree, UNTOLD_MARK, branch));
            file.and_then(|file| crate::git_space::read_file(&file).ok()).is_some_and(|text| text.lines().any(|line| line == saved))
        };
        let older = |than: u64| at.is_some_and(|at| at.saturating_add(than) < now);
        if older(SAVED_UNTOLD_FOR_SECS) || (older(SAVED_FOR_SECS) && !untold()) {
            if let Err(err) = git(worktree, &["update-ref", "-d", saved], "git update-ref -d (saved work)") {
                log::warn!("auto-push: {saved} was not deleted: {err}");
            }
        }
    }
}

/// Before anything replaces or drops origin's snapshot: when it could not be
/// fetched at the start ([`WipRestore::Failed`]), fetch it now and keep it
/// ([`save_unrestored`]; the tree has moved on, so nothing is put back).
/// Err = still not here: origin's stays as it is.
fn keep_unrestored(target: &PushTarget) -> Result<(), String> {
    let (worktree, branch) = (&target.worktree, target.branch.as_str());
    let Some(held) = unrestored(worktree, branch) else {
        return Ok(());
    };
    let wip = wip_ref(branch);
    match origin_has_ref(worktree, &wip, None) {
        Some(false) => return clear_unrestored(worktree, branch),
        Some(true) => {}
        None => return Err("the saved work of the last device could not be fetched yet: origin did not answer".into()),
    }
    git(
        worktree,
        &["fetch", "--quiet", "--no-tags", "origin", &format!("+{wip}:{wip}")],
        &format!("git fetch origin {wip} (saved work)"),
    )
    .map_err(|err| format!("the saved work of the last device could not be fetched yet: {err}"))?;
    let snapshot = pushed_wip(worktree, branch).ok_or_else(|| format!("{wip} is not here after its fetch"))?;
    if snapshot != held {
        save_unrestored(worktree, branch, &snapshot)?;
    }
    clear_unrestored(worktree, branch)
}

/// Tells the session about the snapshots kept for it; asked again each pass
/// until the note is posted.
fn tell_saved(data_dir: &Path, target: &PushTarget) {
    let Some(untold) = branch_file(&target.worktree, UNTOLD_MARK, &target.branch) else {
        return;
    };
    let Ok(text) = crate::git_space::read_file(&untold) else {
        return;
    };
    let refs: Vec<&str> = text.lines().filter(|saved| rev(&target.worktree, saved).is_some()).collect();
    if refs.is_empty() || tell_session(data_dir, &target.worktree, &saved_note(&refs)) {
        let _ = std::fs::remove_file(&untold);
    }
}

/// [`tell_saved`] where no later pass will: a run's exit, a session's end.
pub(crate) fn tell_kept(target: &PushTarget) {
    if let Some(data_dir) = STARTED.get().map(|pusher| pusher.data_dir.clone()) {
        tell_saved(&data_dir, target);
    }
}

fn saved_note(refs: &[&str]) -> String {
    let list = refs.iter().map(|saved| format!("`{saved}`")).collect::<Vec<_>>().join(", ");
    let saved = refs[refs.len() - 1];
    format!(
        "Work this session saved earlier could not be put back into this worktree. Some of it may be in your commits already. This device keeps it as {list} until 30 days after it was saved: `git diff HEAD {saved}` shows the difference, `git restore --source={saved} -- <path>` brings a file back."
    )
}

/// The note a session gets while [`keep_unrestored`] holds its snapshots back.
const BLOCKED_NOTE: &str = "This device could not check yet whether this session has saved work from an earlier device. If it has, some of it may be missing here. To not overwrite it, your new uncommitted work isn't saved remotely until the check works; the device keeps trying. Commit and push your branch often to keep your work safe.";

fn push_wip_commit_locked(target: &PushTarget, commit: &str) -> Result<(), String> {
    if let Some(reason) = snapshot_refusal(&target.worktree) {
        return Err(reason);
    }
    keep_unrestored(target)?;
    let wip = wip_ref(&target.branch);
    git(
        &target.worktree,
        &["push", "--no-verify", "--quiet", "--force", "origin", &format!("{commit}:{wip}")],
        &format!("git push origin {wip} (auto-push)"),
    )?;
    // The clone remembers what origin holds now (no tracking ref exists for
    // a hidden namespace): the next pass compares against it offline.
    git(&target.worktree, &["update-ref", &wip, commit], "git update-ref (wip)")?;
    Ok(())
}

/// #EXP-2833: who can read `origin`'s push URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginVisibility {
    /// Only people with access (an anonymous read was refused), a hosted
    /// `exp://` repository or a local path.
    Private,
    /// Anyone: an anonymous `git ls-remote` read it.
    Public,
    /// Not known now (the probe could not reach it): no snapshot this pass.
    Unknown,
}

/// How long a probe's verdict is kept per URL.
const VISIBILITY_TTL: Duration = Duration::from_secs(60 * 60);

/// #EXP-2833: why a snapshot must not go to `worktree`'s `origin` now, or
/// `None` when it may. A snapshot holds uncommitted work and untracked
/// files nobody released, and a hidden ref is still public on a public
/// remote (the old checkout of a hosted repo kept GitHub, its public mirror,
/// as `origin` and published 121 snapshots there). Fail-closed: a remote
/// whose visibility is unknown gets none this pass (best effort anyway).
pub fn snapshot_refusal(worktree: &Path) -> Option<String> {
    let url = match git(worktree, &["remote", "get-url", "--push", "origin"], "git remote get-url --push origin") {
        Ok(url) => url.trim().to_string(),
        Err(detail) => return Some(format!("no origin to push the snapshot to ({detail}) {REFUSAL_TAG}")),
    };
    match url_visibility(worktree, &url) {
        OriginVisibility::Private => None,
        OriginVisibility::Public => Some(format!("origin {} is public {REFUSAL_TAG}", strip_userinfo(&url))),
        OriginVisibility::Unknown => Some(format!("origin {} could not be checked for public access {REFUSAL_TAG}", strip_userinfo(&url))),
    }
}

/// Every [`snapshot_refusal`] reason ends with this (a refused snapshot,
/// not a busy tree or a detached `HEAD`).
const REFUSAL_TAG: &str = "(#EXP-2833)";

fn is_refusal(reason: &str) -> bool {
    reason.ends_with(REFUSAL_TAG)
}

/// The note a session gets when its snapshots stay on this device.
pub fn no_remote_copy_note(reason: &str) -> String {
    let reason = reason.trim_end_matches(REFUSAL_TAG).trim_end();
    format!(
        "Your uncommitted work in this session has no remote copy: {reason}, so this device keeps its snapshots (`refs/exp-wip/*`) local. Commit and push your branch often to keep your work safe."
    )
}

/// Where the notes go: the host's sink (the daemon's or the app's account).
static NOTICE_SINK: Mutex<Option<std::sync::Arc<dyn runner_core::WorkSink>>> = Mutex::new(None);

/// The host's sink for [`no_remote_copy_note`] (set at start; the last one wins).
pub fn set_notice_sink(sink: std::sync::Arc<dyn runner_core::WorkSink>) {
    *NOTICE_SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(sink);
}

/// Posts [`no_remote_copy_note`] into the worktree's session; `true` once it
/// is posted.
fn tell_no_remote_copy(data_dir: &Path, target: &PushTarget, reason: &str) -> bool {
    tell_session(data_dir, &target.worktree, &no_remote_copy_note(reason))
}

/// #FEED-405: tells the worktree's session, once per process, that its tree
/// is incomplete and was not saved.
pub(crate) fn tell_incomplete(worktree: &Path, why: &str) {
    static TOLD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let Some(data_dir) = STARTED.get().map(|pusher| pusher.data_dir.clone()) else {
        return;
    };
    if TOLD.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|told| told == worktree) {
        return;
    }
    let note = format!(
        "This session's uncommitted changes were not saved: {why}. That looks like a worktree that was being removed, not like your work, so nothing was committed or pushed and `{}` stays as it is. `git checkout -- .` there brings the files back; if you did delete them, commit that yourself.",
        worktree.display()
    );
    if tell_session(&data_dir, worktree, &note) {
        TOLD.lock().unwrap_or_else(|e| e.into_inner()).push(worktree.to_path_buf());
    }
}

/// Posts `note` into the session that runs in `worktree` (sealed, like every
/// line); `true` once it is posted.
fn tell_session(data_dir: &Path, worktree: &Path, note: &str) -> bool {
    let Some(session_id) = crate::run_registry::all(data_dir).into_iter().find(|r| r.cwd == worktree).map(|r| r.session_id) else {
        return false;
    };
    let Some(sink) = NOTICE_SINK.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return false;
    };
    let body = match crate::sealing::seal_body_for_session(&session_id, note) {
        Ok(body) => body,
        Err(err) => {
            log::warn!("auto-push [{session_id}]: a note could not be encrypted ({err})");
            return false;
        }
    };
    match sink.reply(&session_id, &body, None) {
        Ok(_) => true,
        Err(err) => {
            log::warn!("auto-push [{session_id}]: a note was not posted: {err}");
            false
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Tests stand in for the network probe.
    static VISIBILITY_OVERRIDE: std::cell::Cell<Option<fn(&str) -> OriginVisibility>> = const { std::cell::Cell::new(None) };
}

/// The visibility of `worktree`'s push URL (cached per URL for
/// [`VISIBILITY_TTL`]).
pub fn url_visibility(worktree: &Path, url: &str) -> OriginVisibility {
    #[cfg(test)]
    if let Some(stand_in) = VISIBILITY_OVERRIDE.with(std::cell::Cell::get) {
        return stand_in(url);
    }
    let Some(probe_url) = probe_url(url) else {
        return OriginVisibility::Private;
    };
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, OriginVisibility)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, verdict)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&probe_url) {
        if at.elapsed() < VISIBILITY_TTL {
            return *verdict;
        }
    }
    // An ssh remote is probed over https on its host (GitHub, GitLab and
    // Gitea serve both); a host that answers no https stays unknown: no
    // snapshot (fail-closed, #EXP-2833).
    let verdict = probe_anonymously(worktree, &probe_url);
    if verdict != OriginVisibility::Unknown {
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert(probe_url, (Instant::now(), verdict));
    }
    verdict
}

/// The anonymous URL to probe for `url`, or `None` when it needs no
/// probe: a hosted `exp://` repository (members only; its mirror never
/// carries `refs/exp-wip/*`) or a local path.
fn probe_url(url: &str) -> Option<String> {
    if url.starts_with("exp://") || url.starts_with("file://") {
        return None;
    }
    if let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) {
        let scheme = if url.starts_with("https://") { "https" } else { "http" };
        return Some(format!("{scheme}://{}", rest.rsplit_once('@').filter(|(user, _)| !user.contains('/')).map_or(rest, |(_, host)| host)));
    }
    // `git://` (it has no login: whoever reaches it reads what it serves)
    // and any other scheme but ssh: asked as it is.
    if url.contains("://") && !url.starts_with("ssh://") && !url.starts_with("git+ssh://") {
        return Some(url.to_string());
    }
    // `ssh://[user@]host[:port]/path` and scp-like `[user@]host:path`.
    let (host, path) = if let Some(rest) = url.strip_prefix("ssh://").or_else(|| url.strip_prefix("git+ssh://")) {
        let rest = rest.rsplit_once('@').filter(|(user, _)| !user.contains('/')).map_or(rest, |(_, r)| r);
        let (host, path) = rest.split_once('/')?;
        (host.split(':').next().unwrap_or(host).to_string(), path.to_string())
    } else {
        let (before, path) = url.split_once(':')?;
        // A Windows drive (`C:\…`, `C:/…`) or anything with a slash before
        // the colon is a local path.
        if before.contains('/') || before.contains('\\') || (before.len() == 1 && before.chars().all(|c| c.is_ascii_alphabetic())) {
            return None;
        }
        let host = before.rsplit_once('@').map_or(before, |(_, h)| h);
        (host.to_string(), path.trim_start_matches('/').to_string())
    };
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("https://{host}/{path}"))
}

/// `url` without credentials (for a log line).
fn strip_userinfo(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('/') {
            Some((authority, path)) => format!("{scheme}://{}/{path}", authority.rsplit_once('@').map_or(authority, |(_, h)| h)),
            None => format!("{scheme}://{}", rest.rsplit_once('@').map_or(rest, |(_, h)| h)),
        },
        None => url.to_string(),
    }
}

/// `git ls-remote <url> HEAD` with no credentials at all: no repository
/// (`--git-dir=/dev/null`: no repo-local helper, header or rewrite), every
/// credential helper and extra header reset, no prompt. It runs at the
/// worktree, so a device sandbox's goes through its git space: the URL is
/// the teammate's to write, and the host never fetches it for them.
fn probe_anonymously(worktree: &Path, url: &str) -> OriginVisibility {
    let args = [
        "--git-dir=/dev/null",
        "-c",
        "credential.helper=",
        "-c",
        "http.extraHeader=",
        "-c",
        "core.askPass=",
        "ls-remote",
        url,
        "HEAD",
    ];
    match crate::git_worktree::git_output(Some(worktree), &args, None, "git ls-remote (public check)") {
        Ok(output) if output.status.success() => OriginVisibility::Public,
        Ok(output) => probe_verdict(&String::from_utf8_lossy(&output.stderr)),
        Err(_) => OriginVisibility::Unknown,
    }
}

/// A failed anonymous read: refused for want of credentials = private;
/// anything else (DNS, a timeout, a 5xx) = unknown.
fn probe_verdict(stderr: &str) -> OriginVisibility {
    let text = stderr.to_ascii_lowercase();
    let refused = [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "repository not found",
        "not found",
        "403",
        "401",
        "access denied",
        "permission denied",
    ];
    if refused.iter().any(|needle| text.contains(needle)) {
        OriginVisibility::Private
    } else {
        OriginVisibility::Unknown
    }
}

/// Delete the branch's snapshot from `origin` (and the clone's memory of
/// it): the work it held is committed and pushed, or deliberately gone.
pub fn drop_wip(target: &PushTarget) -> Result<bool, String> {
    let _lock = guard::lock(&target.worktree, guard::LONG_WAIT)?;
    if being_prepared(&target.worktree, &target.branch)? {
        return Err("a launch is preparing the worktree".into());
    }
    drop_wip_locked(target)
}

fn drop_wip_locked(target: &PushTarget) -> Result<bool, String> {
    let wip = wip_ref(&target.branch);
    if pushed_wip(&target.worktree, &target.branch).is_none() {
        return Ok(false);
    }
    // The next prepare of the branch still has to look at it.
    if unrestored(&target.worktree, &target.branch).is_some() {
        return Err("it holds saved work that could not be fetched yet".into());
    }
    match git(
        &target.worktree,
        &["push", "--no-verify", "--quiet", "origin", &format!(":{wip}")],
        &format!("git push origin :{wip} (auto-push)"),
    ) {
        Ok(_) => {}
        // Already gone on origin: only the local memory is left to clear.
        Err(detail) if detail.contains("unable to delete") || detail.contains("does not exist") => {}
        Err(detail) => return Err(detail),
    }
    git(&target.worktree, &["update-ref", "-d", &wip], "git update-ref -d (wip)")?;
    Ok(true)
}

/// Push the worktree's uncommitted work as `refs/exp-wip/<branch>`, or —
/// `head_unpushed` (`origin`'s branch lacks commits of `HEAD`) — `HEAD` itself
/// when nothing is uncommitted, so its commits are on origin all the same.
/// A clean tree whose `HEAD` is on origin drops an old snapshot.
///
/// #FEED-405: under the worktree's lock from the first look to the push, so
/// it never sees a tree being removed or made, and never replaces or drops
/// what a cleanup parked meanwhile.
pub fn push_wip(target: &PushTarget, head_unpushed: bool) -> WipPush {
    let worktree = &target.worktree;
    if !is_repo(worktree) {
        return WipPush::Skipped("not a repository".into());
    }
    let pushed = match guard::lock(worktree, guard::SHORT_WAIT) {
        Ok(_lock) => push_wip_locked(target, head_unpushed),
        Err(detail) => Ok(WipPush::Skipped(detail)),
    };
    pushed.unwrap_or_else(|why| {
        tell_incomplete(worktree, &why);
        WipPush::Skipped(why)
    })
}

/// Err = the tree is incomplete ([`guard::incomplete`]).
fn push_wip_locked(target: &PushTarget, head_unpushed: bool) -> Result<WipPush, String> {
    let worktree = &target.worktree;
    if !is_repo(worktree) {
        return Ok(WipPush::Skipped("not a repository".into()));
    }
    if protected(target) {
        return Ok(WipPush::Skipped("protected branch".into()));
    }
    if git_dir(worktree).is_some_and(|dir| op_in_progress(&dir)) {
        return Ok(WipPush::Skipped("a rebase or merge is in progress".into()));
    }
    // Under the lock, so also a pass that waited for the launch's sees it.
    match being_prepared(worktree, &target.branch) {
        Ok(false) => {}
        Ok(true) => return Ok(WipPush::Skipped("a launch is preparing the worktree".into())),
        Err(detail) => return Ok(WipPush::Failed(detail)),
    }
    if let Err(detail) = guard::settle(worktree) {
        return Ok(WipPush::Failed(detail));
    }
    match guard::incomplete(worktree) {
        Ok(None) => {}
        Ok(Some(why)) => return Err(why),
        Err(detail) => return Ok(WipPush::Failed(detail)),
    }
    // As soon as origin answers, also when there is nothing to push.
    if let Err(detail) = keep_unrestored(target) {
        return Ok(WipPush::Failed(detail));
    }
    let snap = match snapshot(worktree, &target.branch) {
        Ok(snap) => snap,
        Err(detail) => return Ok(WipPush::Failed(detail)),
    };
    let (commit, skipped, parked) = match snap {
        Some(snap) => (snap.commit, snap.skipped, false),
        // Asked again: a commit made since the caller looked is not dropped.
        None if head_unpushed || !branch_state(target).on_origin() => match rev(worktree, "HEAD") {
            Some(head) => (head, Vec::new(), true),
            None => return Ok(WipPush::Skipped("no HEAD".into())),
        },
        None => {
            return Ok(match drop_wip_locked(target) {
                Ok(true) => WipPush::Dropped,
                Ok(false) => WipPush::Clean,
                Err(detail) => WipPush::Failed(detail),
            });
        }
    };
    if let Some(pushed) = pushed_wip(worktree, &target.branch) {
        // A parked `HEAD` must be that very commit (an old snapshot of the
        // same tree would bring back the edits but not the agent's commit).
        let same = pushed == commit
            || (!parked && tree_and_parent(worktree, &pushed) == tree_and_parent(worktree, &commit));
        if same {
            return Ok(WipPush::Unchanged);
        }
    }
    if let Some(reason) = snapshot_refusal(worktree) {
        return Ok(WipPush::Skipped(reason));
    }
    Ok(match push_wip_commit_locked(target, &commit) {
        Ok(()) => WipPush::Pushed { commit, skipped },
        Err(detail) => WipPush::Failed(detail),
    })
}

/// One pass: the snapshot, when due (`with_wip`) or when `HEAD` carries
/// commits `origin` lacks. The branch itself is never pushed (#EXP-1622).
pub fn sync(target: &PushTarget, with_wip: bool) -> SyncReport {
    let branch = branch_state(target);
    let wip = match &branch {
        BranchPush::NotARepo | BranchPush::NotOnBranch | BranchPush::Protected | BranchPush::Busy => None,
        BranchPush::Unpushed(_) => Some(push_wip(target, true)),
        state => with_wip.then(|| push_wip(target, !state.on_origin())),
    };
    SyncReport { branch, wip }
}

/// A run's exit (stop, interrupt, a move's kill, a suspend at quit): one
/// full [`sync`] of the worktree's current branch. Blocking (git +
/// network): call it off any UI thread.
pub fn sync_worktree(worktree: &Path) -> Option<SyncReport> {
    let target = PushTarget::of_worktree(worktree)?;
    let base = registry_base(worktree);
    let target = PushTarget { base_branch: base, ..target };
    let report = sync(&target, true);
    log_report(&target, &report, "exit");
    tell_kept(&target);
    Some(report)
}

/// The base branch the run registry recorded for the run in `worktree`.
fn registry_base(worktree: &Path) -> Option<String> {
    let data_dir = STARTED.get().map(|pusher| pusher.data_dir.clone())?;
    crate::run_registry::all(&data_dir)
        .into_iter()
        .find(|record| record.cwd == worktree)
        .and_then(|record| record.base_branch)
}

fn log_report(target: &PushTarget, report: &SyncReport, why: &str) {
    let quiet = matches!(report.branch, BranchPush::UpToDate | BranchPush::Landed | BranchPush::NotOnBranch | BranchPush::NotARepo)
        && matches!(report.wip, None | Some(WipPush::Clean | WipPush::Unchanged));
    if quiet {
        return;
    }
    let failed = matches!(report.branch, BranchPush::Failed(_)) || matches!(report.wip, Some(WipPush::Failed(_)));
    let line = format!("auto-push ({why}) {} in {}: {report:?}", target.branch, target.worktree.display());
    if failed {
        log::warn!("{line}");
    } else {
        log::info!("{line}");
    }
}

/// What a prepared worktree got back from `origin`'s snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WipRestore {
    /// No snapshot on origin for the branch.
    None,
    /// The worktree already has local changes or is elsewhere: untouched.
    Skipped(String),
    /// The snapshot could not be fetched: it stays on origin, and this
    /// clone pushes none over it until [`keep_unrestored`] has it.
    Failed(String),
    /// The snapshot is older than the branch (its work was committed since).
    Stale,
    /// `HEAD` fast-forwarded to the commits the snapshot parked.
    FastForwarded,
    /// The snapshot's changes are back as uncommitted work (`fast_forwarded`:
    /// `HEAD` first moved up to the snapshot's parent).
    Restored { fast_forwarded: bool },
}

fn is_ancestor(worktree: &Path, a: &str, b: &str) -> bool {
    git(worktree, &["merge-base", "--is-ancestor", a, b], "git merge-base --is-ancestor").is_ok()
}

/// A worktree just prepared for `branch` (a move's continuation, a resume
/// that re-created a reclaimed worktree): fetch `refs/exp-wip/<branch>` and
/// put it back. Only on a CLEAN worktree on `branch`; only when the
/// snapshot sits on (or ahead of) `HEAD`; the index stays `HEAD`'s (the
/// work comes back unstaged, new files untracked). One that is here but can't
/// be put back is kept in the clone ([`save_unrestored`]) before the next pass
/// replaces or drops it.
pub fn restore_wip(clone: &Path, worktree: &Path, branch: &str, url: Option<&TokenUrl>) -> WipRestore {
    prune_saved(worktree, crate::run_registry::now_secs());
    let wip = wip_ref(branch);
    let cleared = |restored: WipRestore| {
        if let Err(detail) = clear_unrestored(worktree, branch) {
            log::warn!("{branch}: {detail}");
        }
        restored
    };
    // A fresh branch never has a snapshot: asked first, since a fetch of
    // the missing ref stalled the launch ([`origin_has_ref`]).
    if origin_has_ref(clone, &wip, url) == Some(false) {
        return cleared(WipRestore::None);
    }
    // #FEED-405: no snapshot of a tree the restore is still writing.
    let lock = guard::lock(worktree, guard::LONG_WAIT);
    // Its next snapshot must not replace this one unseen.
    if let Err(detail) = mark_unrestored(worktree, branch) {
        log::warn!("{branch}: {detail}");
    }
    let _lock = match lock {
        Ok(lock) => lock,
        Err(detail) => return WipRestore::Skipped(detail),
    };
    if current_branch(worktree).as_deref() != Some(branch) {
        return WipRestore::Skipped("not on the branch".into());
    }
    let held = unrestored(worktree, branch);
    let fetched = run_git(
        Some(clone),
        &["fetch", "--quiet", "--no-tags", "origin", &format!("+{wip}:{wip}")],
        url,
        &format!("git fetch origin {wip}"),
    );
    if let Err(err) = fetched {
        return WipRestore::Failed(err.to_string());
    }
    let Some(snapshot) = rev(worktree, &wip) else {
        return WipRestore::Failed(format!("{wip} is not here after its fetch"));
    };
    let restored = put_back(worktree, branch, &snapshot);
    if matches!(restored, WipRestore::Stale | WipRestore::Skipped(_)) && held.as_deref() != Some(snapshot.as_str()) {
        if let Err(detail) = save_unrestored(worktree, branch, &snapshot) {
            log::warn!("{branch}: the saved work {snapshot} was not kept yet: {detail}");
            return restored;
        }
    }
    cleared(restored)
}

/// Saved work on its way from one `origin` to another ([`set_aside`]).
const ASIDE_REF_PREFIX: &str = "refs/exp-wip-aside/";

/// #EXP-2863: a branch's saved work while its worktree changes `origin`.
#[derive(Debug)]
pub struct Aside {
    pub branch: String,
    /// The snapshot the changes standing in the worktree grew from: nothing
    /// is lost when that one is not put back.
    grown_from: Option<String>,
}

fn aside_ref(branch: &str) -> String {
    format!("{ASIDE_REF_PREFIX}{branch}")
}

/// Whether a change of `origin` that was cut short left work of `branch` aside.
pub(crate) fn is_aside(clone: &Path, branch: &str) -> bool {
    rev(clone, &aside_ref(branch)).is_some()
}

/// `refs/exp-wip/<branch>` says what `origin` holds, and work parked there may
/// exist nowhere else on this device. Before a worktree's `origin` changes it
/// goes to a name no pass drops or replaces, until [`carry_wip`] or
/// [`restore_aside`] put it back. One a cut short change left is taken first.
pub(crate) fn set_aside(clone: &Path, worktree: &Path, branch: &str) -> Result<Aside, String> {
    let (wip, aside) = (wip_ref(branch), aside_ref(branch));
    let known = rev(clone, &wip);
    let standing = current_branch(worktree).as_deref() == Some(branch) && has_changes(worktree);
    let grown_from = if standing { unrestored(worktree, branch).or_else(|| known.clone()) } else { None };
    if let Some(known) = &known {
        // What a cut short change left, and newer work since: both stay.
        if let Some(left) = rev(clone, &aside).filter(|left| left != known) {
            save_for_session(clone, branch, &left)?;
        }
        git(clone, &["update-ref", &aside, known], "git update-ref (saved work aside)")?;
        git(clone, &["update-ref", "-d", &wip, known], "git update-ref -d (wip)")?;
    }
    Ok(Aside { branch: branch.to_string(), grown_from })
}

/// What a change of `origin` that was cut short left of `branch`, for a
/// worktree that goes on without one.
pub fn left_aside(clone: &Path, branch: &str) -> Option<Aside> {
    is_aside(clone, branch).then(|| Aside { branch: branch.to_string(), grown_from: None })
}

/// `origin` stays what it was: the ref is what [`set_aside`] found.
pub(crate) fn put_aside_back(clone: &Path, aside: &Aside) -> Result<(), String> {
    let (wip, name) = (wip_ref(&aside.branch), aside_ref(&aside.branch));
    let Some(commit) = rev(clone, &name) else { return Ok(()) };
    if rev(clone, &wip).is_none() {
        git(clone, &["update-ref", &wip, &commit], "git update-ref (wip)")?;
    }
    git(clone, &["update-ref", "-d", &name, &commit], "git update-ref -d (saved work aside)").map(|_| ())
}

/// The work [`set_aside`] took, back in `worktree`; what cannot be put back is
/// kept and the session told ([`save_unrestored`]).
pub(crate) fn restore_aside(worktree: &Path, aside: &Aside) -> Result<WipRestore, String> {
    let (branch, name) = (aside.branch.as_str(), aside_ref(&aside.branch));
    let Some(snapshot) = rev(worktree, &name) else { return Ok(WipRestore::None) };
    let _lock = guard::lock(worktree, guard::LONG_WAIT)?;
    let restored = if current_branch(worktree).as_deref() == Some(branch) {
        put_back(worktree, branch, &snapshot)
    } else {
        WipRestore::Skipped("not on the branch".into())
    };
    let back = matches!(restored, WipRestore::Restored { .. } | WipRestore::FastForwarded);
    if !back && aside.grown_from.as_ref() != Some(&snapshot) {
        save_unrestored(worktree, branch, &snapshot)?;
    }
    git(worktree, &["update-ref", "-d", &name, &snapshot], "git update-ref -d (saved work aside)")?;
    Ok(restored)
}

/// #EXP-2863: [`restore_wip`] for a worktree whose `origin` was just
/// redirected to another address of the project
/// ([`crate::follow_repository`]): the new origin's snapshot when it has one,
/// then the previous one's (asked through `clone`, whose origin is unchanged;
/// what this device knew of it when it does not answer). Err = not done, the
/// work is still set aside.
pub(crate) fn carry_wip(clone: &Path, worktree: &Path, url: &TokenUrl, previous: Option<&TokenUrl>, aside: &Aside) -> Result<WipRestore, String> {
    let wip = wip_ref(&aside.branch);
    let Some(there) = origin_has_ref(worktree, &wip, Some(url)) else {
        // It may hold another device's: no pass replaces it unseen.
        mark_unrestored(worktree, &aside.branch)?;
        return Err("origin did not answer".into());
    };
    if there {
        let restored = restore_wip(worktree, worktree, &aside.branch, Some(url));
        if matches!(restored, WipRestore::Failed(_)) {
            return Err(format!("{restored:?}"));
        }
        restore_aside(worktree, aside)?;
        return Ok(restored);
    }
    if origin_has_ref(clone, &wip, previous) != Some(false) {
        if let Err(err) = run_git(
            Some(clone),
            &["fetch", "--quiet", "--no-tags", "origin", &format!("+{wip}:{}", aside_ref(&aside.branch))],
            previous,
            &format!("git fetch origin {wip}"),
        ) {
            log::warn!("{}: the previous origin was not read for saved work, only this device's is used: {err}", aside.branch);
        }
    }
    let restored = restore_aside(worktree, aside)?;
    clear_unrestored(worktree, &aside.branch)?;
    Ok(restored)
}

/// [`restore_wip`] once `snapshot` is here, under the worktree's lock.
fn put_back(worktree: &Path, branch: &str, snapshot: &str) -> WipRestore {
    match status(worktree) {
        Ok(changes) if changes.is_empty() => {}
        Ok(_) => return WipRestore::Skipped("the worktree has local changes".into()),
        Err(detail) => return WipRestore::Skipped(detail),
    }
    let Some(head) = rev(worktree, "HEAD") else {
        return WipRestore::Skipped("no HEAD".into());
    };
    let subject = git(worktree, &["log", "-1", "--format=%s", snapshot], "git log (wip)").unwrap_or_default();
    // #FEED-405: one pushed while its worktree was being removed is no work.
    if SAVE_SUBJECTS.contains(&subject.trim()) {
        let parent = format!("{snapshot}^1");
        if let Ok(Some(why)) = guard::incomplete_commit(worktree, &parent, snapshot) {
            log::warn!("{branch}: the saved work {snapshot} was not restored: {why}");
            // It holds deletions only; the commits under it are work.
            if is_ancestor(worktree, &head, &parent) {
                if let Err(detail) = git(worktree, &["merge", "--ff-only", "--quiet", &parent], "git merge --ff-only (wip)") {
                    log::warn!("{branch}: the commits under {snapshot} were not restored: {detail}");
                }
            }
            return WipRestore::Skipped(format!("{snapshot} is a half-removed worktree: {why}"));
        }
    }
    if subject.trim() != WIP_SNAPSHOT_SUBJECT {
        // `HEAD` parked on the ref (its branch push was refused).
        if head == snapshot || is_ancestor(worktree, snapshot, &head) {
            return WipRestore::Stale;
        }
        if !is_ancestor(worktree, &head, snapshot) {
            return WipRestore::Skipped("the parked HEAD diverged from the branch".into());
        }
        return match git(worktree, &["merge", "--ff-only", "--quiet", snapshot], "git merge --ff-only (wip)") {
            Ok(_) => WipRestore::FastForwarded,
            Err(detail) => WipRestore::Skipped(detail),
        };
    }
    let Some(parent) = rev(worktree, &format!("{snapshot}^1")) else {
        return WipRestore::Skipped("snapshot without a parent".into());
    };
    let mut fast_forwarded = false;
    if parent != head {
        if !is_ancestor(worktree, &head, &parent) {
            // The branch moved past the snapshot: its work was committed.
            return WipRestore::Stale;
        }
        if let Err(detail) = git(worktree, &["merge", "--ff-only", "--quiet", &parent], "git merge --ff-only (wip)") {
            return WipRestore::Skipped(detail);
        }
        fast_forwarded = true;
    }
    match git(
        worktree,
        &["restore", &format!("--source={snapshot}"), "--worktree", "--", ":/"],
        "git restore (wip)",
    ) {
        Ok(_) => WipRestore::Restored { fast_forwarded },
        Err(detail) => WipRestore::Skipped(detail),
    }
}

/// One live run the pusher watches.
#[derive(Default)]
struct Watch {
    head: Option<String>,
    last_wip: Option<Instant>,
    /// Consecutive failed passes; each doubles the wait (capped at
    /// [`MAX_BACKOFF`]) so an expired token on an old worktree is no log
    /// flood.
    failures: u32,
    retry_at: Option<Instant>,
    /// #EXP-2833: the session was told its snapshots stay on this device.
    told_no_remote_copy: bool,
    /// The session was told its snapshots wait for saved work ([`BLOCKED_NOTE`]).
    told_blocked: bool,
}

/// The longest a failing worktree waits between attempts.
const MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);

/// The device's background pusher: every [`HEAD_CHECK_EVERY`] it looks at
/// the runs THIS host process drives (run registry, `host_pid` = us) and the
/// worktrees no live host drives any more (a crash, a quit before the end),
/// snapshotting a moved, unpushed `HEAD` at once and the worktree every
/// [`WIP_EVERY`].
pub struct AutoPusher {
    data_dir: PathBuf,
    watches: Mutex<HashMap<PathBuf, Watch>>,
    stop: AtomicBool,
}

static STARTED: OnceLock<std::sync::Arc<AutoPusher>> = OnceLock::new();

/// Start the device's pusher once per process (idempotent; both hosts call
/// it at start). `None` when the thread could not start.
pub fn ensure_started(data_dir: &Path) -> Option<std::sync::Arc<AutoPusher>> {
    if let Some(pusher) = STARTED.get() {
        return Some(std::sync::Arc::clone(pusher));
    }
    let pusher = std::sync::Arc::new(AutoPusher {
        data_dir: data_dir.to_path_buf(),
        watches: Mutex::new(HashMap::new()),
        stop: AtomicBool::new(false),
    });
    if STARTED.set(std::sync::Arc::clone(&pusher)).is_err() {
        return STARTED.get().cloned();
    }
    let looping = std::sync::Arc::clone(&pusher);
    match std::thread::Builder::new().name("exp-auto-push".to_string()).spawn(move || looping.run()) {
        Ok(_) => Some(pusher),
        Err(err) => {
            log::warn!("auto-push: thread not started: {err}");
            None
        }
    }
}

/// The session worktrees of the run registry: `(target, driven_here)`.
/// `driven_here` = this process hosts the run; the others are worktrees no
/// live host drives (theirs to push is nobody's but ours).
pub fn registry_targets(data_dir: &Path) -> Vec<(PushTarget, bool)> {
    let me = std::process::id();
    crate::run_registry::all(data_dir)
        .into_iter()
        .filter_map(|record| {
            let (Some(_), Some(branch)) = (record.clone.as_ref(), record.branch.as_ref()) else {
                return None;
            };
            let here = record.host_pid == Some(me);
            let other_live = record.host_pid.is_some_and(|pid| pid != me && crate::process::is_alive(pid));
            if other_live || !is_repo(&record.cwd) {
                return None;
            }
            Some((
                PushTarget {
                    worktree: record.cwd.clone(),
                    branch: branch.clone(),
                    base_branch: record.base_branch.clone(),
                },
                here,
            ))
        })
        .collect()
}

impl AutoPusher {
    fn run(&self) {
        // A fresh start first pushes whatever an earlier process left (a
        // crash, a power cut, a quit that outran its pushes).
        let mut first = true;
        while !self.stop.load(Ordering::Relaxed) {
            self.pass(first);
            first = false;
            std::thread::sleep(HEAD_CHECK_EVERY);
        }
    }

    /// Stop the loop after the current pass (tests, shutdown).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn pass(&self, everything: bool) {
        let now = Instant::now();
        let targets = registry_targets(&self.data_dir);
        let mut watches = match self.watches.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        watches.retain(|path, _| targets.iter().any(|(target, _)| &target.worktree == path));
        for (target, here) in targets {
            let watch = watches.entry(target.worktree.clone()).or_default();
            if !everything && watch.retry_at.is_some_and(|at| now < at) {
                continue;
            }
            let wip_due = everything || watch.last_wip.is_none_or(|at| now.duration_since(at) >= WIP_EVERY);
            // A worktree no live host drives changes only through a person:
            // the snapshot interval is enough for it.
            if !here && !wip_due {
                continue;
            }
            let head = rev(&target.worktree, "HEAD");
            let moved = head != watch.head;
            if !moved && !wip_due {
                continue;
            }
            let report = sync(&target, wip_due);
            log_report(&target, &report, if wip_due { "snapshot" } else { "commit" });
            // #EXP-2833: a refused snapshot is told to the session once (per
            // process), so nobody counts on a remote copy that is not there.
            match &report.wip {
                Some(WipPush::Skipped(reason)) if is_refusal(reason) => {
                    if !watch.told_no_remote_copy {
                        watch.told_no_remote_copy = tell_no_remote_copy(&self.data_dir, &target, reason);
                    }
                }
                Some(WipPush::Failed(_)) if here && !watch.told_blocked => {
                    if unrestored(&target.worktree, &target.branch).is_some() {
                        watch.told_blocked = tell_session(&self.data_dir, &target.worktree, BLOCKED_NOTE);
                    }
                }
                Some(WipPush::Pushed { .. }) => watch.told_no_remote_copy = false,
                _ => {}
            }
            if here {
                tell_saved(&self.data_dir, &target);
            }
            let failed =
                matches!(report.branch, BranchPush::Failed(_)) || matches!(report.wip, Some(WipPush::Failed(_)));
            if failed {
                // Retried after a growing wait (the HEAD stays "unseen").
                watch.failures = watch.failures.saturating_add(1);
                let wait = HEAD_CHECK_EVERY.saturating_mul(1 << watch.failures.min(6)).min(MAX_BACKOFF);
                watch.retry_at = Some(now + wait);
            } else {
                watch.failures = 0;
                watch.retry_at = None;
                watch.head = head;
            }
            if wip_due && !failed {
                watch.last_wip = Some(now);
            }
        }
    }
}

/// Shutdown (a quit, a daemon stop): push every run this host drives NOW,
/// in parallel, waiting at most `budget`. Returns how many finished.
pub fn sync_live_runs(data_dir: &Path, budget: Duration) -> usize {
    let targets: Vec<PushTarget> =
        registry_targets(data_dir).into_iter().filter(|(_, here)| *here).map(|(target, _)| target).collect();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let total = targets.len();
    for target in targets {
        let done = done_tx.clone();
        let spawned = std::thread::Builder::new().name("exp-auto-push-now".to_string()).spawn(move || {
            let report = sync(&target, true);
            log_report(&target, &report, "shutdown");
            let _ = done.send(());
        });
        if let Err(err) = spawned {
            log::warn!("auto-push: shutdown push not started: {err}");
        }
    }
    drop(done_tx);
    let deadline = Instant::now() + budget;
    let mut finished = 0;
    while finished < total {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || done_rx.recv_timeout(left).is_err() {
            break;
        }
        finished += 1;
    }
    finished
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    pub(super) fn git_ok(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .expect("git");
        assert!(output.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "exp-auto-push-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A bare `origin` with `main`, and a device: a clone with a session
    /// worktree on `exp/session-1a2b3c4d`.
    pub(super) struct Fixture {
        pub root: PathBuf,
        pub origin: PathBuf,
    }

    impl Fixture {
        pub fn new(tag: &str) -> Self {
            let root = temp_dir(tag);
            let origin = root.join("origin.git");
            std::fs::create_dir_all(&origin).unwrap();
            git_ok(&origin, &["init", "--bare", "--initial-branch=main", "."]);
            let seed = root.join("seed");
            std::fs::create_dir_all(&seed).unwrap();
            git_ok(&seed, &["init", "--initial-branch=main", "."]);
            std::fs::write(seed.join("README.md"), "hello\n").unwrap();
            std::fs::write(seed.join("lib.rs"), "fn a() {}\n").unwrap();
            git_ok(&seed, &["add", "."]);
            git_ok(&seed, &["commit", "-m", "base"]);
            git_ok(&seed, &["remote", "add", "origin", origin.to_str().unwrap()]);
            git_ok(&seed, &["push", "-u", "origin", "main"]);
            Self { root, origin }
        }

        /// A device's clone + a worktree on `branch` (cut from origin/main,
        /// or checked out from origin/<branch> when it exists there).
        pub fn device(&self, name: &str, branch: &str) -> (PathBuf, PathBuf) {
            let clone = self.root.join(name);
            git_ok(&self.root, &["clone", "--quiet", self.origin.to_str().unwrap(), clone.to_str().unwrap()]);
            let worktree = self.root.join(format!("{name}-wt"));
            let remote = git_ok(&clone, &["ls-remote", "origin", &format!("refs/heads/{branch}")]);
            if remote.is_empty() {
                git_ok(&clone, &["worktree", "add", "-q", "-b", branch, worktree.to_str().unwrap(), "origin/main"]);
            } else {
                git_ok(&clone, &["worktree", "add", "-q", worktree.to_str().unwrap(), branch]);
            }
            (clone, worktree)
        }

        pub fn origin_rev(&self, refname: &str) -> Option<String> {
            let output = Command::new("git")
                .args(["rev-parse", "--verify", "--quiet", refname])
                .current_dir(&self.origin)
                .output()
                .unwrap();
            output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const BRANCH: &str = "exp/session-1a2b3c4d";

    fn target(worktree: &Path) -> PushTarget {
        PushTarget { worktree: worktree.to_path_buf(), branch: BRANCH.into(), base_branch: Some("main".into()) }
    }

    /// The agent's own push (`git push origin HEAD:<branch>`).
    fn agent_push(worktree: &Path) {
        git_ok(worktree, &["push", "--quiet", "origin", &format!("HEAD:refs/heads/{BRANCH}")]);
    }

    fn commit(worktree: &Path, file: &str, subject: &str) {
        std::fs::write(worktree.join(file), format!("{subject}\n")).unwrap();
        git_ok(worktree, &["add", "."]);
        git_ok(worktree, &["commit", "-m", subject]);
    }

    /// #EXP-2833: a public origin (the old checkout of a hosted repo whose
    /// origin is its public GitHub mirror) never gets a snapshot, on any
    /// path (the pass, the end cleanup's hand-off); unknown = none either.
    #[test]
    fn a_public_origin_never_gets_a_snapshot() {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                VISIBILITY_OVERRIDE.with(|o| o.set(None));
            }
        }
        let _reset = Reset;
        let fx = Fixture::new("public");
        let (_, wt) = fx.device("a", BRANCH);
        std::fs::write(wt.join("draft.txt"), "uncommitted\n").unwrap();
        commit(&wt, "work.txt", "unpushed commit");
        std::fs::write(wt.join("stray.txt"), "nobody committed this\n").unwrap();

        VISIBILITY_OVERRIDE.with(|o| o.set(Some((|_: &str| OriginVisibility::Public) as fn(&str) -> OriginVisibility)));
        let report = sync(&target(&wt), true);
        assert_eq!(report.branch, BranchPush::Unpushed(1));
        assert!(matches!(&report.wip, Some(WipPush::Skipped(reason)) if reason.contains("public")), "{report:?}");
        let head = git_ok(&wt, &["rev-parse", "HEAD"]);
        assert!(push_wip_commit(&target(&wt), &head).is_err(), "the cleanup's hand-off is refused too");
        assert!(sync_worktree(&wt).is_some());
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), None, "nothing reached the public origin");

        VISIBILITY_OVERRIDE.with(|o| o.set(Some((|_: &str| OriginVisibility::Unknown) as fn(&str) -> OriginVisibility)));
        assert!(matches!(push_wip(&target(&wt), true), WipPush::Skipped(_)));
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), None, "unknown = no snapshot");

        // A private origin (here a local path: no probe at all) gets it.
        VISIBILITY_OVERRIDE.with(|o| o.set(None));
        assert!(matches!(push_wip(&target(&wt), true), WipPush::Pushed { .. }));
        assert!(fx.origin_rev(&wip_ref(BRANCH)).is_some());
    }

    #[test]
    fn a_refused_snapshot_tells_the_session_its_work_has_no_remote_copy() {
        let reason = format!("origin https://github.com/acme/app.git is public {REFUSAL_TAG}");
        assert!(is_refusal(&reason));
        assert!(!is_refusal("a rebase or merge is in progress"));
        let note = no_remote_copy_note(&reason);
        assert!(note.starts_with("Your uncommitted work in this session has no remote copy: origin https://github.com/acme/app.git is public, so"), "{note}");
        assert!(!note.contains("#EXP-2833"));
    }

    #[test]
    fn the_public_check_probes_only_remote_urls() {
        assert_eq!(probe_url("exp://exponential/exponential"), None);
        assert_eq!(probe_url("/home/me/repo.git"), None);
        assert_eq!(probe_url("../origin.git"), None);
        assert_eq!(probe_url("file:///srv/repo.git"), None);
        assert_eq!(probe_url("C:\\repos\\origin.git"), None);
        assert_eq!(probe_url("C:/repos/origin.git"), None);
        assert_eq!(probe_url("https://github.com/Niach/exponential.git").as_deref(), Some("https://github.com/Niach/exponential.git"));
        assert_eq!(
            probe_url("https://x-access-token:secret@github.com/acme/app.git").as_deref(),
            Some("https://github.com/acme/app.git"),
            "never the credentials"
        );
        assert_eq!(probe_url("git@github.com:acme/app.git").as_deref(), Some("https://github.com/acme/app.git"));
        assert_eq!(probe_url("ssh://git@gitlab.example:2222/acme/app.git").as_deref(), Some("https://gitlab.example/acme/app.git"));
        assert_eq!(strip_userinfo("https://user:secret@github.com/acme/app.git"), "https://github.com/acme/app.git");
        // `git://` is asked itself, never as a host called `git`.
        assert_eq!(probe_url("git://example.org:9418/app.git").as_deref(), Some("git://example.org:9418/app.git"));
        assert_eq!(url_visibility(Path::new("."), "exp://exponential/exponential"), OriginVisibility::Private);
        assert_eq!(probe_verdict("fatal: remote error: access denied or repository not exported: /app.git"), OriginVisibility::Private);
    }

    #[test]
    fn a_refused_anonymous_read_is_private_and_a_network_error_unknown() {
        let private = [
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            "remote: Repository not found.\nfatal: repository 'https://github.com/acme/x.git/' not found",
            "fatal: Authentication failed for 'https://gitlab.example/acme/x.git/'",
            "fatal: unable to access 'https://git.example/x.git/': The requested URL returned error: 403",
        ];
        for stderr in private {
            assert_eq!(probe_verdict(stderr), OriginVisibility::Private, "{stderr}");
        }
        let unknown = [
            "fatal: unable to access 'https://github.com/acme/x.git/': Could not resolve host: github.com",
            "fatal: unable to access 'https://git.example/x.git/': The requested URL returned error: 502",
            "",
        ];
        for stderr in unknown {
            assert_eq!(probe_verdict(stderr), OriginVisibility::Unknown, "{stderr}");
        }
    }

    /// #EXP-1622: an agent commit on a branch with an open PR never reaches
    /// the branch through the device (no unreleased commit on the PR, no CI
    /// restart); it reaches origin on the hidden ref only.
    #[test]
    fn a_commit_rides_the_wip_ref_and_the_branch_is_never_pushed() {
        let fx = Fixture::new("commit");
        let (_, wt) = fx.device("a", BRANCH);
        assert_eq!(branch_state(&target(&wt)), BranchPush::UpToDate);
        commit(&wt, "work.txt", "released");
        agent_push(&wt);
        let released = git_ok(&wt, &["rev-parse", "HEAD"]);
        assert_eq!(branch_state(&target(&wt)), BranchPush::UpToDate);

        commit(&wt, "next.txt", "not released yet");
        let report = sync(&target(&wt), false);
        assert_eq!(report.branch, BranchPush::Unpushed(1));
        assert!(matches!(report.wip, Some(WipPush::Pushed { .. })));
        assert_eq!(fx.origin_rev(&format!("refs/heads/{BRANCH}")), Some(released.clone()));
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), Some(git_ok(&wt, &["rev-parse", "HEAD"])));
        // The exit and shutdown passes never push it either.
        assert!(sync_worktree(&wt).is_some());
        assert_eq!(fx.origin_rev(&format!("refs/heads/{BRANCH}")), Some(released));

        // The agent amends: still only the hidden ref follows it.
        std::fs::write(wt.join("next.txt"), "amended\n").unwrap();
        git_ok(&wt, &["commit", "-a", "--amend", "-m", "amended"]);
        assert!(matches!(sync(&target(&wt), false).wip, Some(WipPush::Pushed { .. })));
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), Some(git_ok(&wt, &["rev-parse", "HEAD"])));

        // The agent pushes its branch: the clean tree's next pass drops the ref.
        agent_push(&wt);
        let report = sync(&target(&wt), true);
        assert_eq!(report.branch, BranchPush::UpToDate);
        assert_eq!(report.wip, Some(WipPush::Dropped));
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), None);
    }

    /// A branch the merge train squash-merged and deleted: its commits are on
    /// no origin ref, but its work is in `origin/main`. The parked `HEAD` is
    /// dropped from the hidden ref instead of staying there for good.
    #[test]
    fn a_squash_merged_branch_drops_its_parked_head() {
        let fx = Fixture::new("landed");
        let (_, wt) = fx.device("a", BRANCH);
        commit(&wt, "one.txt", "one");
        commit(&wt, "two.txt", "two");
        let report = sync(&target(&wt), false);
        assert_eq!(report.branch, BranchPush::Unpushed(2));
        assert!(matches!(report.wip, Some(WipPush::Pushed { .. })), "{report:?}");
        assert!(fx.origin_rev(&wip_ref(BRANCH)).is_some());

        // The agent pushes; the train squashes the branch onto main and
        // deletes it; the device's next fetch prunes its tracking ref.
        agent_push(&wt);
        let (lander, _) = fx.device("train", "exp/unused");
        git_ok(&lander, &["fetch", "--quiet", "origin", &format!("refs/heads/{BRANCH}:refs/heads/landing")]);
        git_ok(&lander, &["merge", "--squash", "landing"]);
        git_ok(&lander, &["commit", "--quiet", "-m", "squash (#1)"]);
        git_ok(&lander, &["push", "--quiet", "origin", "main"]);
        git_ok(&fx.origin, &["update-ref", "-d", &format!("refs/heads/{BRANCH}")]);
        git_ok(&wt, &["fetch", "--quiet", "--prune", "origin"]);

        assert_eq!(branch_state(&target(&wt)), BranchPush::Landed);
        let report = sync(&target(&wt), true);
        assert_eq!(report.branch, BranchPush::Landed);
        assert_eq!(report.wip, Some(WipPush::Dropped));
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), None);

        // Work after the landing is unpushed again and rides the ref.
        commit(&wt, "three.txt", "three");
        let report = sync(&target(&wt), false);
        assert!(matches!(report.branch, BranchPush::Unpushed(_)), "{report:?}");
        assert!(fx.origin_rev(&wip_ref(BRANCH)).is_some());
    }

    /// EXP-2060: a pass (the HEAD check, the snapshot in its temporary
    /// index, the push with its idle deadline) spawns every git through
    /// posix_spawn, never as a fork of the app.
    #[cfg(unix)]
    #[test]
    fn a_pass_never_forks_the_host() {
        terminal::process::catch_ignored_signals();
        let fx = Fixture::new("no-fork");
        let (_, wt) = fx.device("a", BRANCH);
        commit(&wt, "work.txt", "not released yet");
        std::fs::write(wt.join("wip.txt"), "uncommitted\n").unwrap();
        let before = terminal::process::forks_on_this_thread();
        let head = rev(&wt, "HEAD");
        let report = sync(&target(&wt), true);
        assert_eq!(terminal::process::forks_on_this_thread(), before, "a pass forked the host");
        assert!(head.is_some());
        assert!(matches!(report.branch, BranchPush::Unpushed(_)), "{report:?}");
        assert!(matches!(report.wip, Some(WipPush::Pushed { .. })), "{report:?}");
    }

    #[test]
    fn the_default_branch_and_the_base_are_never_pushed() {
        let fx = Fixture::new("protected");
        let (clone, _) = fx.device("a", BRANCH);
        std::fs::write(clone.join("x.txt"), "x\n").unwrap();
        git_ok(&clone, &["add", "."]);
        git_ok(&clone, &["commit", "-m", "on main"]);
        let main = PushTarget { worktree: clone.clone(), branch: "main".into(), base_branch: None };
        assert_eq!(branch_state(&main), BranchPush::Protected);
        assert_eq!(push_wip(&main, true), WipPush::Skipped("protected branch".into()));
        let based = PushTarget { worktree: clone, branch: "main".into(), base_branch: Some("main".into()) };
        assert_eq!(branch_state(&based), BranchPush::Protected);
    }

    #[test]
    fn a_rebase_in_progress_is_left_alone() {
        let fx = Fixture::new("busy");
        let (_, wt) = fx.device("a", BRANCH);
        std::fs::write(wt.join("work.txt"), "work\n").unwrap();
        git_ok(&wt, &["add", "."]);
        git_ok(&wt, &["commit", "-m", "work"]);
        let dir = git_dir(&wt).unwrap();
        std::fs::create_dir_all(dir.join("rebase-merge")).unwrap();
        assert_eq!(branch_state(&target(&wt)), BranchPush::Busy);
        assert_eq!(sync(&target(&wt), true), SyncReport { branch: BranchPush::Busy, wip: None });
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), None);
        std::fs::remove_dir_all(dir.join("rebase-merge")).unwrap();
        assert_eq!(branch_state(&target(&wt)), BranchPush::Unpushed(1));
    }

    #[test]
    fn a_snapshot_leaves_the_agents_index_and_head_alone_and_skips_secrets() {
        let fx = Fixture::new("snapshot");
        let (_, wt) = fx.device("a", BRANCH);
        let head = git_ok(&wt, &["rev-parse", "HEAD"]);
        std::fs::write(wt.join("lib.rs"), "fn a() { b() }\n").unwrap();
        std::fs::write(wt.join("staged.txt"), "staged\n").unwrap();
        git_ok(&wt, &["add", "staged.txt"]);
        std::fs::write(wt.join("new file [x].rs"), "fn new() {}\n").unwrap();
        std::fs::write(wt.join(".env"), "TOKEN=abc\n").unwrap();
        std::fs::write(wt.join("config.ts"), "const k = 'ghp_0123456789abcdefghijklmnopqrstuvwxyzAB'\n").unwrap();
        std::fs::remove_file(wt.join("README.md")).unwrap();
        let status_before = git_ok(&wt, &["status", "--porcelain"]);

        let snap = snapshot(&wt, BRANCH).unwrap().expect("a snapshot");
        assert_eq!(snap.parent, head);
        let mut skipped = snap.skipped.clone();
        skipped.sort();
        assert_eq!(skipped, vec![".env".to_string(), "config.ts".to_string()]);
        let files = git_ok(&wt, &["ls-tree", "-r", "--name-only", &snap.commit]);
        let files: Vec<&str> = files.lines().collect();
        assert_eq!(files, vec!["lib.rs", "new file [x].rs", "staged.txt"]);
        assert_eq!(git_ok(&wt, &["show", &format!("{}:lib.rs", snap.commit)]), "fn a() { b() }");
        // Nothing the agent sees moved.
        assert_eq!(git_ok(&wt, &["rev-parse", "HEAD"]), head);
        assert_eq!(git_ok(&wt, &["status", "--porcelain"]), status_before);
        assert_eq!(git_ok(&wt, &["diff", "--cached", "--name-only"]), "staged.txt");
    }

    #[test]
    fn a_clean_tree_has_no_snapshot_and_drops_the_old_one() {
        let fx = Fixture::new("drop");
        let (_, wt) = fx.device("a", BRANCH);
        assert_eq!(push_wip(&target(&wt), false), WipPush::Clean);
        std::fs::write(wt.join("lib.rs"), "fn a() { 1 }\n").unwrap();
        let WipPush::Pushed { commit, .. } = push_wip(&target(&wt), false) else { panic!("pushed") };
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), Some(commit));
        assert_eq!(push_wip(&target(&wt), false), WipPush::Unchanged);
        git_ok(&wt, &["checkout", "--", "lib.rs"]);
        assert_eq!(push_wip(&target(&wt), false), WipPush::Dropped);
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), None);
        // A tree holding only secrets has nothing to push either.
        std::fs::write(wt.join(".env"), "TOKEN=abc\n").unwrap();
        assert_eq!(push_wip(&target(&wt), false), WipPush::Clean);
    }

    /// #EXP-1618's acceptance case: a session killed mid-work on device A
    /// (no end, no hand-off: A just goes away) continues on device B with
    /// its commits AND its uncommitted changes intact.
    #[test]
    fn a_session_killed_mid_work_resumes_on_another_device_with_its_changes() {
        let fx = Fixture::new("move");
        let (_, a) = fx.device("a", BRANCH);
        std::fs::write(a.join("work.txt"), "committed\n").unwrap();
        git_ok(&a, &["add", "."]);
        git_ok(&a, &["commit", "-m", "committed work"]);
        std::fs::write(a.join("lib.rs"), "fn a() { half_done() }\n").unwrap();
        std::fs::write(a.join("draft.rs"), "// new, never added\n").unwrap();
        std::fs::remove_file(a.join("README.md")).unwrap();
        // The device's periodic pass, then the machine disappears. The
        // agent never pushed: the commit lives on the hidden ref only.
        let report = sync(&target(&a), true);
        assert_eq!(report.branch, BranchPush::Unpushed(1));
        assert!(matches!(report.wip, Some(WipPush::Pushed { .. })));
        assert_eq!(fx.origin_rev(&format!("refs/heads/{BRANCH}")), None);
        let a_head = git_ok(&a, &["rev-parse", "HEAD"]);

        let (b_clone, b) = fx.device("b", BRANCH);
        assert_ne!(git_ok(&b, &["rev-parse", "HEAD"]), a_head);
        assert_eq!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Restored { fast_forwarded: true });
        assert_eq!(std::fs::read_to_string(b.join("lib.rs")).unwrap(), "fn a() { half_done() }\n");
        assert_eq!(std::fs::read_to_string(b.join("draft.rs")).unwrap(), "// new, never added\n");
        assert!(!b.join("README.md").exists());
        assert_eq!(std::fs::read_to_string(b.join("work.txt")).unwrap(), "committed\n");
        // Back as uncommitted work: nothing staged, HEAD = A's commit.
        assert_eq!(git_ok(&b, &["diff", "--cached", "--name-only"]), "");
        assert_eq!(git_ok(&b, &["rev-parse", "HEAD"]), a_head);
        let status = git_ok(&b, &["status", "--porcelain"]);
        let mut lines: Vec<&str> = status.lines().map(str::trim).collect();
        lines.sort();
        assert_eq!(lines, vec!["?? draft.rs", "D README.md", "M lib.rs"]);

        // B commits it all and pushes its branch: its next pass drops the
        // snapshot, and a later prepare finds nothing to restore.
        git_ok(&b, &["add", "-A"]);
        git_ok(&b, &["commit", "-m", "finished on b"]);
        agent_push(&b);
        let report = sync(&target(&b), true);
        assert_eq!(report.branch, BranchPush::UpToDate);
        assert_eq!(report.wip, Some(WipPush::Dropped));
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), None);
    }

    /// The background pass, driven from the run registry: a live run of
    /// THIS process pushes its new commit and its edits without anyone
    /// asking; the process then dies (no exit, no end) and another device
    /// continues with everything.
    #[test]
    fn the_background_pass_pushes_a_live_run_so_a_dead_device_loses_nothing() {
        let fx = Fixture::new("pass");
        let (clone, a) = fx.device("a", BRANCH);
        let data_dir = fx.root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let mut record = crate::run_registry::sample_record("1a2b3c4d-0000-0000-0000-000000000000");
        record.cwd = a.clone();
        record.clone = Some(clone);
        record.branch = Some(BRANCH.to_string());
        record.base_branch = Some("main".to_string());
        record.host_pid = Some(std::process::id());
        crate::run_registry::record(&data_dir, record);
        let pusher = AutoPusher {
            data_dir: data_dir.clone(),
            watches: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
        };
        assert_eq!(registry_targets(&data_dir).len(), 1);

        std::fs::write(a.join("work.txt"), "committed\n").unwrap();
        git_ok(&a, &["add", "."]);
        git_ok(&a, &["commit", "-m", "agent commit"]);
        std::fs::write(a.join("lib.rs"), "fn a() { editing }\n").unwrap();
        pusher.pass(true);
        assert_eq!(fx.origin_rev(&format!("refs/heads/{BRANCH}")), None);
        assert!(fx.origin_rev(&wip_ref(BRANCH)).is_some());

        // A second commit reaches the hidden ref at the next 30 s check (no
        // snapshot due), as HEAD itself on a clean tree; never the branch.
        git_ok(&a, &["commit", "-a", "-m", "agent commit 2"]);
        pusher.pass(false);
        assert_eq!(fx.origin_rev(&format!("refs/heads/{BRANCH}")), None);
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), Some(git_ok(&a, &["rev-parse", "HEAD"])));
        std::fs::write(a.join("lib.rs"), "fn a() { editing again }\n").unwrap();
        pusher.pass(true);

        let (b_clone, b) = fx.device("b", BRANCH);
        assert_eq!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Restored { fast_forwarded: true });
        assert_eq!(std::fs::read_to_string(b.join("lib.rs")).unwrap(), "fn a() { editing again }\n");
        assert_eq!(git_ok(&b, &["log", "-1", "--format=%s"]), "agent commit 2");
    }

    fn saved(worktree: &Path) -> Vec<String> {
        let refs = git_ok(worktree, &["for-each-ref", "--format=%(objectname)", &format!("{SAVED_REF_PREFIX}{BRANCH}/")]);
        refs.lines().map(str::to_string).collect()
    }

    /// Device a saved uncommitted work; b is prepared while origin is away.
    fn unrestored_on_b(fx: &Fixture) -> (String, PathBuf, PathBuf) {
        let (_, a) = fx.device("a", BRANCH);
        std::fs::write(a.join("lib.rs"), "fn from_a() {}\n").unwrap();
        assert!(matches!(push_wip(&target(&a), false), WipPush::Pushed { .. }));
        let from_a = fx.origin_rev(&wip_ref(BRANCH)).unwrap();
        let (b_clone, b) = fx.device("b", BRANCH);
        away(fx, || assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Failed(_))));
        (from_a, b_clone, b)
    }

    fn away(fx: &Fixture, run: impl FnOnce()) {
        let gone = fx.root.join("away.git");
        std::fs::rename(&fx.origin, &gone).unwrap();
        run();
        std::fs::rename(&gone, &fx.origin).unwrap();
    }

    /// A snapshot that could not be fetched when the worktree was prepared is
    /// never replaced unseen: the next push first keeps it in the clone.
    #[test]
    fn an_unrestored_snapshot_is_kept_before_the_next_one_replaces_it() {
        let fx = Fixture::new("unrestored");
        let (from_a, _, b) = unrestored_on_b(&fx);
        std::fs::write(b.join("lib.rs"), "fn from_b() {}\n").unwrap();
        away(&fx, || assert!(matches!(push_wip(&target(&b), false), WipPush::Failed(_))));

        assert!(matches!(push_wip(&target(&b), false), WipPush::Pushed { .. }));
        assert_ne!(fx.origin_rev(&wip_ref(BRANCH)).unwrap(), from_a);
        assert_eq!(saved(&b), [from_a], "a's work is kept in b's clone");
        assert_eq!(std::fs::read_to_string(b.join("lib.rs")).unwrap(), "fn from_b() {}\n");
        // The session hears of it once a note can be posted: not yet, and it
        // is not deleted before.
        let untold = branch_file(&b, UNTOLD_MARK, BRANCH).unwrap();
        tell_saved(&fx.root, &target(&b));
        assert_eq!(std::fs::read_to_string(untold).unwrap().lines().count(), 1);
        let later = crate::run_registry::now_secs() + SAVED_FOR_SECS + 60;
        prune_saved(&b, later);
        assert_eq!(saved(&b).len(), 1);
        assert!(branch_file(&b, UNTOLD_MARK, BRANCH).unwrap().exists());
        std::fs::remove_file(branch_file(&b, UNTOLD_MARK, BRANCH).unwrap()).unwrap();
        prune_saved(&b, crate::run_registry::now_secs());
        assert_eq!(saved(&b).len(), 1);
        prune_saved(&b, later);
        assert!(saved(&b).is_empty());
    }

    /// The worktree goes before the snapshot was ever fetched: it stays on
    /// origin, and the next prepare keeps it though the branch moved on.
    #[test]
    fn an_unrestored_snapshot_outlives_its_worktree() {
        let fx = Fixture::new("unrestored-end");
        let (from_a, b_clone, b) = unrestored_on_b(&fx);
        commit(&b, "b.txt", "b's work");
        agent_push(&b);
        // The end of the session, still without a fetch.
        assert_eq!(drop_wip(&target(&b)), Ok(false));
        git_ok(&b_clone, &["worktree", "remove", "--force", b.to_str().unwrap()]);
        assert!(unrestored(&b_clone, BRANCH).is_some());
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), Some(from_a.clone()));

        git_ok(&b_clone, &["worktree", "add", "-q", b.to_str().unwrap(), BRANCH]);
        assert_eq!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Stale);
        assert_eq!(saved(&b), [from_a.clone()]);
        assert_eq!(push_wip(&target(&b), false), WipPush::Dropped);
        assert_eq!(saved(&b), [from_a.clone()]);

        // A third device sees the same without any mark.
        git_ok(&b, &["push", "-q", "origin", &format!("{from_a}:{}", wip_ref(BRANCH))]);
        let (c_clone, c) = fx.device("c", BRANCH);
        std::fs::write(c.join("lib.rs"), "fn from_c() {}\n").unwrap();
        assert!(matches!(restore_wip(&c_clone, &c, BRANCH, None), WipRestore::Skipped(_)));
        assert_eq!(saved(&c), [from_a]);
    }

    /// Device a's snapshot of two files, and b's clone and worktree.
    fn saved_by_a(tag: &str) -> (Fixture, String, PathBuf, PathBuf) {
        let fx = Fixture::new(tag);
        let (_, a) = fx.device("a", BRANCH);
        std::fs::write(a.join("lib.rs"), "fn from_a() {}\n").unwrap();
        std::fs::write(a.join("z.rs"), "fn z() {}\n").unwrap();
        assert!(matches!(push_wip(&target(&a), false), WipPush::Pushed { .. }));
        let from_a = fx.origin_rev(&wip_ref(BRANCH)).unwrap();
        let (b_clone, b) = fx.device("b", BRANCH);
        (fx, from_a, b_clone, b)
    }

    /// b's agent edits and the next pass replaces the snapshot on origin.
    fn saved_after_the_next_push(b: &Path) -> Vec<String> {
        std::fs::write(b.join("own.rs"), "fn own() {}\n").unwrap();
        assert!(matches!(push_wip(&target(b), false), WipPush::Pushed { .. }));
        saved(b)
    }

    #[test]
    fn a_failed_save_is_tried_again() {
        let (_fx, from_a, b_clone, b) = saved_by_a("save-fails");
        std::fs::write(b.join("own.rs"), "fn first() {}\n").unwrap();
        // A ref where the saved refs' directory belongs.
        git_ok(&b_clone, &["update-ref", SAVED_REF_PREFIX.trim_end_matches('/'), "HEAD"]);
        assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Skipped(_)));
        std::fs::write(b.join("own.rs"), "fn second() {}\n").unwrap();
        assert!(matches!(push_wip(&target(&b), false), WipPush::Failed(_)));
        git_ok(&b_clone, &["update-ref", "-d", SAVED_REF_PREFIX.trim_end_matches('/')]);
        assert_eq!(saved_after_the_next_push(&b), [from_a]);
    }

    #[test]
    fn a_recreated_worktree_no_longer_holds_what_the_old_one_did() {
        let (fx, from_a, b_clone, b) = saved_by_a("recreated");
        assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Restored { .. }));
        away(&fx, || assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Failed(_))));
        git_ok(&b_clone, &["worktree", "remove", "--force", b.to_str().unwrap()]);
        git_ok(&b_clone, &["worktree", "add", "-q", b.to_str().unwrap(), BRANCH]);
        away(&fx, || assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Failed(_))));
        assert_eq!(saved_after_the_next_push(&b), [from_a]);
    }

    /// The process dies between the mark and the end of the restore.
    #[test]
    fn a_crash_while_restoring_loses_nothing() {
        let wip = wip_ref(BRANCH);
        // One of the two files was written.
        let (_fx, from_a, b_clone, b) = saved_by_a("crash-restore");
        mark_unrestored(&b, BRANCH).unwrap();
        git_ok(&b_clone, &["fetch", "-q", "origin", &format!("+{wip}:{wip}")]);
        std::fs::write(b.join("lib.rs"), "fn from_a() {}\n").unwrap();
        assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Skipped(_)));
        assert_eq!(saved_after_the_next_push(&b), [from_a]);

        // Right after the fetch; the branch has moved on, the tree is clean.
        let (_fx, from_a, b_clone, b) = saved_by_a("crash-fetch");
        commit(&b, "b.txt", "b");
        agent_push(&b);
        mark_unrestored(&b, BRANCH).unwrap();
        git_ok(&b_clone, &["fetch", "-q", "origin", &format!("+{wip}:{wip}")]);
        assert_eq!(push_wip(&target(&b), false), WipPush::Dropped);
        assert_eq!(saved(&b), [from_a]);
    }

    #[test]
    fn a_worktree_off_its_branch_at_prepare_loses_nothing() {
        let (_fx, from_a, b_clone, b) = saved_by_a("off-branch");
        git_ok(&b, &["checkout", "-q", "--detach"]);
        assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Skipped(_)));
        git_ok(&b, &["checkout", "-q", BRANCH]);
        assert_eq!(saved_after_the_next_push(&b), [from_a]);
    }

    /// A launch that failed or died, or runs beside another one or a cleanup:
    /// the snapshot stays on origin or is kept in the clone.
    #[test]
    fn a_failed_launch_loses_nothing() {
        let kept = |fx: &Fixture, clone: &Path, work: &str| {
            fx.origin_rev(&wip_ref(BRANCH)).as_deref() == Some(work) || saved(clone).iter().any(|sha| sha == work)
        };
        let gone = |tag: &str| {
            let (fx, work, clone, b) = saved_by_a(tag);
            git_ok(&clone, &["worktree", "remove", "--force", b.to_str().unwrap()]);
            (fx, work, clone, b)
        };
        let add = |clone: &Path, b: &Path| git_ok(clone, &["worktree", "add", "-q", b.to_str().unwrap(), BRANCH]);
        let died = |clone: &Path| std::fs::write(branch_file(clone, PREPARING_MARK, BRANCH).unwrap(), "4294967294 0").unwrap();

        // It fails after the worktree is there (a post-checkout hook).
        let (fx, work, clone, b) = gone("launch-fails");
        let launch = preparing(&clone, BRANCH);
        add(&clone, &b);
        drop(launch);
        assert_eq!(push_wip(&target(&b), false), WipPush::Dropped);
        assert!(kept(&fx, &clone, &work));

        // A second launch fails while the first is at it.
        let (fx, work, clone, b) = gone("launch-second");
        let first = preparing(&clone, BRANCH);
        add(&clone, &b);
        drop(preparing(&clone, BRANCH));
        let _ = push_wip(&target(&b), false);
        assert!(kept(&fx, &clone, &work));
        first.done();

        // The cleanup waits for a live launch.
        let (fx, work, clone, b) = gone("launch-live");
        let launch = preparing(&clone, BRANCH);
        add(&clone, &b);
        assert!(drop_wip(&target(&b)).is_err());
        assert!(push_wip_commit(&target(&b), "HEAD").is_err());
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), Some(work));
        launch.done();

        // It died, and a cleanup comes before the next pass.
        for ahead in [false, true] {
            let (fx, work, clone, b) = gone("launch-died");
            add(&clone, &b);
            if ahead {
                agent_push(&b);
                commit(&b, "b.txt", "local");
            }
            died(&clone);
            let cleanup = crate::run_cleanup::RunCleanup {
                clone: clone.clone(),
                worktree: b.clone(),
                branch: BRANCH.into(),
                base_branch: "main".into(),
            };
            let finished = crate::run_cleanup::finish_worktree(&cleanup, &Default::default(), "1a2b3c4d");
            assert!(!b.exists(), "{finished:?}");
            assert!(kept(&fx, &clone, &work), "ahead {ahead}: {finished:?}");
        }
    }

    /// A resume makes the worktree again, and the background pass comes by
    /// before the restore: the snapshot stays and is put back.
    #[test]
    fn a_pass_while_a_worktree_is_prepared_leaves_the_snapshot_alone() {
        let fx = Fixture::new("preparing");
        let (clone, a) = fx.device("a", BRANCH);
        std::fs::write(a.join("lib.rs"), "fn work() {}\n").unwrap();
        assert!(matches!(push_wip(&target(&a), false), WipPush::Pushed { .. }));
        let work = fx.origin_rev(&wip_ref(BRANCH));
        let data_dir = fx.root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let mut record = crate::run_registry::sample_record("1a2b3c4d-0000-0000-0000-000000000000");
        record.cwd = a.clone();
        record.clone = Some(clone.clone());
        record.branch = Some(BRANCH.to_string());
        record.base_branch = Some("main".to_string());
        record.host_pid = None;
        crate::run_registry::record(&data_dir, record);
        let pusher = AutoPusher { data_dir, watches: Mutex::new(HashMap::new()), stop: AtomicBool::new(false) };
        let recreate = || {
            git_ok(&clone, &["worktree", "remove", "--force", a.to_str().unwrap()]);
            git_ok(&clone, &["worktree", "add", "-q", a.to_str().unwrap(), BRANCH]);
        };

        let launch = preparing(&clone, BRANCH);
        recreate();
        pusher.pass(true);
        assert_eq!(fx.origin_rev(&wip_ref(BRANCH)), work);
        assert!(matches!(restore_wip(&clone, &a, BRANCH, None), WipRestore::Restored { .. }));
        launch.done();
        let file = branch_file(&clone, PREPARING_MARK, BRANCH).unwrap();
        assert!(!file.exists());
        std::fs::write(a.join("lib.rs"), "fn more_work() {}\n").unwrap();
        pusher.pass(true);
        let work = fx.origin_rev(&wip_ref(BRANCH)).unwrap();
        assert_eq!(git_ok(&a, &["show", &format!("{work}:lib.rs")]), "fn more_work() {}");

        // The launch died after it made the worktree: kept, not lost.
        recreate();
        commit(&a, "b.txt", "moved on");
        agent_push(&a);
        std::fs::write(&file, "4294967294 0").unwrap();
        pusher.pass(true);
        assert_eq!(saved(&a), [work]);
        assert!(!file.exists());
    }

    /// An agent's own parked commit that deletes most of the repository is
    /// work, unlike a snapshot of a half-removed worktree.
    #[test]
    fn a_parked_commit_of_deletions_is_kept() {
        let fx = Fixture::new("deletions");
        let (_, a) = fx.device("a", BRANCH);
        for dir in ["d1", "d2", "d3"] {
            std::fs::create_dir_all(a.join(dir)).unwrap();
            std::fs::write(a.join(dir).join("f"), "x\n").unwrap();
        }
        commit(&a, "k.txt", "dirs");
        agent_push(&a);
        let (b_clone, b) = fx.device("b", BRANCH);
        git_ok(&a, &["rm", "-rq", "d1", "d2", "d3", "k.txt"]);
        git_ok(&a, &["commit", "-qm", "the agent's own clean-up"]);
        assert!(matches!(push_wip(&target(&a), true), WipPush::Pushed { .. }));
        let parked = fx.origin_rev(&wip_ref(BRANCH)).unwrap();
        commit(&b, "b.txt", "b");
        assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Skipped(_)));
        assert_eq!(saved(&b), [parked]);
    }

    /// Nothing is kept, and nobody told, when nothing was missing: a retry
    /// that restored it, a kept worktree's own snapshot, committed work.
    #[test]
    fn a_snapshot_that_is_not_missing_is_not_kept() {
        let fx = Fixture::new("not-missing");
        let (_, b_clone, b) = unrestored_on_b(&fx);
        assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Restored { .. }));
        assert_eq!(unrestored(&b, BRANCH), None);
        std::fs::write(b.join("more.rs"), "fn more() {}\n").unwrap();
        assert!(matches!(push_wip(&target(&b), false), WipPush::Pushed { .. }));

        std::fs::write(b.join("more.rs"), "fn more_still() {}\n").unwrap();
        away(&fx, || assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Failed(_))));
        assert!(matches!(push_wip(&target(&b), false), WipPush::Pushed { .. }));
        assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Skipped(_)));

        git_ok(&b, &["add", "."]);
        git_ok(&b, &["commit", "-m", "all of it"]);
        agent_push(&b);
        assert_eq!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Stale);
        assert!(saved(&b).is_empty());
        assert!(!branch_file(&b, UNTOLD_MARK, BRANCH).unwrap().exists());
    }

    #[test]
    fn a_snapshot_on_unpushed_commits_fast_forwards_then_restores() {
        let fx = Fixture::new("ff");
        let (_, a) = fx.device("a", BRANCH);
        std::fs::write(a.join("one.txt"), "1\n").unwrap();
        git_ok(&a, &["add", "."]);
        git_ok(&a, &["commit", "-m", "pushed"]);
        agent_push(&a);
        // The agent's next commit is not released yet: the snapshot
        // (parented on it) carries it.
        std::fs::write(a.join("two.txt"), "2\n").unwrap();
        git_ok(&a, &["add", "."]);
        git_ok(&a, &["commit", "-m", "not pushed"]);
        std::fs::write(a.join("lib.rs"), "fn a() { wip }\n").unwrap();
        assert!(matches!(push_wip(&target(&a), true), WipPush::Pushed { .. }));

        let (b_clone, b) = fx.device("b", BRANCH);
        assert_eq!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Restored { fast_forwarded: true });
        assert_eq!(git_ok(&b, &["rev-parse", "HEAD"]), git_ok(&a, &["rev-parse", "HEAD"]));
        assert_eq!(std::fs::read_to_string(b.join("lib.rs")).unwrap(), "fn a() { wip }\n");
    }

    #[test]
    fn a_stale_or_conflicting_snapshot_is_never_applied() {
        let fx = Fixture::new("stale");
        let (_, a) = fx.device("a", BRANCH);
        std::fs::write(a.join("lib.rs"), "fn a() { old wip }\n").unwrap();
        assert!(matches!(sync(&target(&a), true).wip, Some(WipPush::Pushed { .. })));
        // Another device moved the branch on past the snapshot's parent.
        let (_, c) = fx.device("c", BRANCH);
        std::fs::write(c.join("c.txt"), "c\n").unwrap();
        git_ok(&c, &["add", "."]);
        git_ok(&c, &["commit", "-m", "c"]);
        agent_push(&c);

        let (b_clone, b) = fx.device("b", BRANCH);
        assert_eq!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Stale);
        assert_eq!(git_ok(&b, &["status", "--porcelain"]), "");
        // A worktree with its own changes is never overwritten.
        std::fs::write(b.join("mine.txt"), "mine\n").unwrap();
        assert!(matches!(restore_wip(&b_clone, &b, BRANCH, None), WipRestore::Skipped(_)));
        // No snapshot at all.
        let (d_clone, d) = fx.device("d", "exp/session-ffffffff");
        assert_eq!(restore_wip(&d_clone, &d, "exp/session-ffffffff", None), WipRestore::None);
    }

    #[test]
    fn secret_paths_and_contents() {
        for path in [".env", "app/.env.local", "prod.env", "id_rsa", "keys/server.pem", ".npmrc", "credentials.json"] {
            assert!(secret_path(path), "{path}");
        }
        for path in [".env.example", "src/env.ts", "README.md", "id_card.rs", "keyboard.rs", "Cargo.lock"] {
            assert!(!secret_path(path), "{path}");
        }
        assert!(secret_content(b"-----BEGIN OPENSSH PRIVATE KEY-----\nabc"));
        assert!(secret_content(b"token = \"ghp_0123456789abcdefghijklmnopqrstuvwxyzAB\""));
        assert!(secret_content(b"AWS=AKIAIOSFODNN7EXAMPLE"));
        assert!(secret_content(b"key: expu_AbCdEfGhIjKlMnOpQrStUvWxYz012345"));
        // A bare prefix in source code is no token.
        assert!(!secret_content(b"if token.starts_with(\"ghp_\") || key.starts_with(\"expu_\") {"));
        assert!(!secret_content(b"const AKIA = 1"));
    }
}
