//! Git via `argv`, never `gh`, never a git library (masterplan-v3 §7.1
//! step 3): every operation is `std::process::Command("git")` with explicit
//! argv — the installation token is never interpolated through a shell.
//!
//! Worktree layout on disk (§7.1):
//!
//! ```text
//! <repos_root>/<owner>/<name>                     # the clone (default branch)
//! <repos_root>/<owner>/<name>.worktrees/<branch>  # one worktree per branch;
//!                                                 # '/' in branch → '-'
//! ```
//!
//! So `exp/EXP-42` on `acme/web` lives at
//! `<repos_root>/acme/web.worktrees/exp-EXP-42` while the git branch stays
//! `exp/EXP-42`.
//!
//! **Redaction rule (§7.1 step 2):** the JIT installation token rides in the
//! initial clone's argv (`https://x-access-token:<token>@github.com/…`) and in
//! the clone's credential file ([`crate::git_credentials`] — EXP-73: `origin`
//! itself stays at the BARE URL), and git can echo either on failure (error
//! output, GIT_TRACE, helper stderr). [`TokenUrl`]'s `Debug`/`Display` are
//! redacted, and every captured stdout/stderr is scrubbed of the raw token
//! *and* the raw URL before it can reach a [`GitError`] — no code path
//! formats the secret.

use std::fmt;
use std::path::{Path, PathBuf};

/// The token-embedded remote URL. Construct once per launch from the freshly
/// minted token; `Display`/`Debug` NEVER show the token. #EXP-1615: a thin
/// wrapper over eCode's provider-neutral [`ecode::Credentials`], so any https
/// remote works ([`TokenUrl::for_repository`], the server's
/// `repositories.credentials`: https on any host, or eCode's `exp://`);
/// [`TokenUrl::new`] keeps the GitHub form.
#[derive(Clone)]
pub struct TokenUrl {
    credentials: ecode::Credentials,
    /// The repository path on its host (`owner/name` on GitHub).
    full_name: String,
}

impl TokenUrl {
    /// A GitHub repository: `full_name` is `owner/name`; `token` is the raw
    /// JIT installation token (§7.1 step 2 — never persisted, never logged).
    pub fn new(full_name: impl Into<String>, token: impl Into<String>) -> Self {
        let full_name = full_name.into();
        Self { credentials: ecode::Credentials::github(&full_name, token), full_name }
    }

    /// Any remote eCode accepts (`remote.json`: https, any host).
    pub fn from_credentials(credentials: ecode::Credentials) -> Self {
        let full_name = credentials.path();
        Self { credentials, full_name }
    }

    /// The server's answer for a repository (`repositories.credentials`):
    /// its remote and its `full_name`, which names the clone on disk. An
    /// `exp://<team>/<repo>` remote carries the team as its host, so the URL
    /// path alone would drop it (#EXP-2019).
    pub fn for_repository(credentials: ecode::Credentials, full_name: impl Into<String>) -> Self {
        Self { credentials, full_name: full_name.into() }
    }

    /// The raw URL — crate-private: it exists only to be handed to git argv.
    pub(crate) fn raw(&self) -> String {
        self.credentials.authed_url()
    }

    /// The loggable form: `https://x-access-token:***@github.com/<full>.git`.
    pub fn redacted(&self) -> String {
        self.credentials.redacted_url()
    }

    /// The tokenless remote URL — what `origin` is set to (EXP-73: the token
    /// never rides the remote; ambient auth is [`crate::git_credentials`]).
    pub fn bare(&self) -> String {
        self.credentials.remote_url().to_string()
    }

    /// The repository path this token is scoped to (`owner/name`).
    pub fn full_name(&self) -> &str {
        &self.full_name
    }

    /// The provider-neutral credentials underneath.
    pub fn credentials(&self) -> &ecode::Credentials {
        &self.credentials
    }

    /// The git-credential protocol answer for this token — exactly what the
    /// repo-local helper emits on `get` (values are raw in the protocol;
    /// tokens never contain newlines). Crate-private: only
    /// [`crate::git_credentials`] writes it.
    pub(crate) fn credential_file_contents(&self) -> String {
        self.credentials.credential_answer()
    }

    /// Scrub the raw token and raw URL out of arbitrary text (git error
    /// output quotes the remote URL verbatim). Replaces BOTH the token-embedded
    /// URL and the bare token substring — a bare-token echo (GIT_TRACE, a
    /// credential-helper error) is scrubbed even when the full URL is not
    /// present. `pub(crate)` so every runner in the crate shares this one
    /// canonical redaction ([`crate::scm`], [`crate::clone_manager`]).
    pub(crate) fn scrub(&self, text: &str) -> String {
        self.credentials.scrub(text)
    }
}

impl fmt::Display for TokenUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.redacted())
    }
}

impl fmt::Debug for TokenUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenUrl")
            .field("url", &self.redacted())
            .finish()
    }
}

/// A failed git invocation. `detail` is already token-scrubbed — safe for
/// error surfaces and logs.
#[derive(Clone, Debug)]
pub struct GitError {
    /// What was being attempted, e.g. `git clone acme/web` (never the URL).
    pub op: String,
    /// Scrubbed stderr/stdout or the spawn error.
    pub detail: String,
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.op, self.detail)
    }
}

impl std::error::Error for GitError {}

// ---- pure path/branch composition (unit-tested, no git) ----

/// `<repos_root>/<owner>/<name>` (§7.1). Defense-in-depth: `full_name` comes
/// from the server (team-owner-writable), so each segment is sanitized —
/// traversal (`..`), no-op (`.`/empty) and separator bytes must never let a
/// crafted repo name escape the repos root ([`sanitize_path_segment`]).
pub fn clone_path(repos_root: &Path, full_name: &str) -> PathBuf {
    let mut path = repos_root.to_path_buf();
    for segment in full_name.split('/') {
        path.push(sanitize_path_segment(segment));
    }
    path
}

/// Make one path segment safe to join under the repos root: `\` (a separator
/// on Windows, legal-but-hostile elsewhere) becomes `-`, and the traversal /
/// degenerate segments (`..`, `.`, empty) become `_`. Regular names pass
/// through untouched.
fn sanitize_path_segment(segment: &str) -> String {
    let flattened = segment.replace('\\', "-");
    match flattened.as_str() {
        "" | "." | ".." => "_".to_string(),
        _ => flattened,
    }
}

/// `+` shell-tab cwd rule (v4 §4.6): open at the **trunk** clone root when it
/// exists on disk, else `None` → the caller's `$HOME` fallback ("`$HOME` only
/// while the clone doesn't exist yet or on non-board screens"). `trunk_root`
/// is `None` off a board screen (no trunk to point at); `Some(root)` on a
/// board screen, where the clone may or may not have finished cloning yet —
/// an absent directory degrades to `$HOME` rather than spawning the shell in a
/// path that isn't there.
pub fn shell_cwd(trunk_root: Option<PathBuf>) -> Option<PathBuf> {
    trunk_root.filter(|root| root.is_dir())
}

/// The coding branch: `<prefix><IDENTIFIER>` (default prefix `exp/`, so
/// `exp/EXP-42`) — one issue = one PR = one branch.
pub fn branch_name(prefix: &str, identifier: &str) -> String {
    format!("{prefix}{identifier}")
}

/// Directory-segment form of a branch: `/` → `-` (`exp/EXP-42` →
/// `exp-EXP-42`). Path segment only — the git branch keeps its slashes.
/// Runs through [`sanitize_path_segment`] so a degenerate branch name (a
/// user-set prefix like `..` with an empty identifier) can never traverse
/// out of the `.worktrees/` dir.
pub fn sanitize_branch_for_path(branch: &str) -> String {
    sanitize_path_segment(&branch.replace('/', "-"))
}

/// Reject a branch name git's option parser would read as a flag (a leading
/// `-`; empty names too). Positional ref arguments (`checkout -f <branch>`,
/// `merge --ff-only origin/<branch>`) have no reliable `--` disambiguation
/// for the ref position — `--` only terminates parsing for the args AFTER
/// it — so a hostile server-supplied `default_branch` like `--force` must be
/// rejected outright before it reaches argv (same defense-in-depth stance as
/// [`clone_path`]'s segment sanitizing).
pub fn validate_branch_arg(branch: &str, op: &str) -> Result<(), GitError> {
    if branch.is_empty() || branch.starts_with('-') {
        return Err(GitError {
            op: op.to_string(),
            detail: format!("refusing invalid branch name {branch:?}"),
        });
    }
    Ok(())
}

/// FEED-22: where Claude Code parks the worktrees its Agent tool creates
/// with `isolation: "worktree"` — INSIDE the checkout it runs in, so on the
/// trunk clone they surface as `?? .claude/` and light the "uncommitted
/// files" indicator although nothing edited the trunk. Excluded via the
/// clone's `.git/info/exclude` ([`ensure_trunk_excludes`]), which the common
/// git dir shares with every linked session worktree. Only the `worktrees/`
/// subdir: a repo may legitimately commit `.claude/` (commands, settings).
pub const CLAUDE_WORKTREES_DIR: &str = ".claude/worktrees/";

/// The clone-wide local excludes every trunk clone carries, independent of
/// any launch: applied by [`crate::clone_manager::ensure`] on clone + reuse
/// and again by the launcher's seed-file excludes. Best-effort like
/// [`ensure_local_excludes`] — a bare/odd layout only skips the write.
pub fn ensure_trunk_excludes(clone: &Path) -> std::io::Result<()> {
    ensure_local_excludes(clone, &[CLAUDE_WORKTREES_DIR])
}

/// `<clone>.worktrees/` — sibling of the clone dir (§7.1 layout).
pub fn worktrees_dir(clone: &Path) -> PathBuf {
    let name = clone
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("repo");
    clone.with_file_name(format!("{name}.worktrees"))
}

/// `<clone>.worktrees/<branch-sanitized>` — where a branch's worktree lives.
pub fn worktree_path(clone: &Path, branch: &str) -> PathBuf {
    worktrees_dir(clone).join(sanitize_branch_for_path(branch))
}

/// `<clone>.cargo-target` — ONE cargo build cache shared by every coding
/// session on this repo (EXP-76). The launcher exports it as
/// `CARGO_TARGET_DIR` for the spawned `claude`, so per-issue worktrees stop
/// paying a full cold build (measured 7-8.5GB *each* on this app) and reuse
/// the previous sessions' compiled deps instead. Sibling of `.worktrees` —
/// outside every checkout, and no sanitized branch name can collide with it
/// (branch segments land under `.worktrees/`, never beside it). Trade-off:
/// cargo locks a target dir per build, so two sessions building at the same
/// moment serialize — warm-and-serialized beats cold-and-parallel for a tree
/// this size, by a lot.
pub fn shared_cargo_target_dir(clone: &Path) -> PathBuf {
    let name = clone
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("repo");
    clone.with_file_name(format!("{name}.cargo-target"))
}

// ---- argv git operations ----

/// If `<repos_root>/<owner>/<name>` is not a git repo, `git clone` it (via
/// the token URL); otherwise no-op (reuse). Returns the clone path.
pub fn ensure_clone(
    repos_root: &Path,
    full_name: &str,
    url: &TokenUrl,
) -> Result<PathBuf, GitError> {
    let clone = clone_path(repos_root, full_name);
    if clone.join(".git").exists() {
        return Ok(clone); // reuse (§7.1: idempotent relaunch)
    }
    if let Some(parent) = clone.parent() {
        std::fs::create_dir_all(parent).map_err(|e| GitError {
            op: format!("prepare clone dir for {full_name}"),
            detail: e.to_string(),
        })?;
    }
    let clone_str = clone.to_string_lossy().into_owned();
    run_git(
        None,
        &["clone", &url.raw(), &clone_str],
        Some(url),
        &format!("git clone {full_name}"),
    )?;
    Ok(clone)
}

/// The identity that authors a seeded repository's first commit — the same
/// `-c` pair shape the workflow engine commits under.
const SEED_IDENTITY_NAME: &str = "user.name=Exponential";
const SEED_IDENTITY_EMAIL: &str = "user.email=noreply@exponential.at";

/// Initialize an EMPTY GitHub repository so a first run has something to cut
/// from: an empty-tree "Initial commit" pushed as `<default_branch>`, and
/// `origin/<default_branch>` recorded locally so no fetch is needed. A PR
/// needs an existing base branch and an agent never writes the trunk itself,
/// so the launcher does it once, before the run.
///
/// `Ok(true)` = seeded here. `Ok(false)` = nothing to do: the clone already
/// knows a remote branch (the cheap, local check), the listing shows one, or
/// the listing failed (the normal fetch then reports a remote that is really
/// down). Never FETCHES a ref that is not there: a git that died on that can
/// hang in its exit handler on the transport helper, which parked a first
/// start on an empty repo for the whole fetch bound.
pub fn seed_empty_remote(
    clone: &Path,
    default_branch: &str,
    url: &TokenUrl,
) -> Result<bool, GitError> {
    validate_branch_arg(default_branch, "seed empty repository")?;
    let known = run_git(
        Some(clone),
        &["for-each-ref", "--count=1", "--format=%(refname)", "refs/remotes/origin"],
        None,
        "git for-each-ref",
    )
    .unwrap_or_default();
    if !known.trim().is_empty() {
        return Ok(false);
    }
    let remote_empty = || {
        run_git(Some(clone), &["ls-remote", "--heads", "origin"], Some(url), "git ls-remote")
            .is_ok_and(|heads| heads.trim().is_empty())
    };
    if !remote_empty() {
        return Ok(false);
    }
    let tree = run_git(Some(clone), &["mktree"], None, "git mktree")?;
    let commit = run_git(
        Some(clone),
        &[
            "-c",
            SEED_IDENTITY_NAME,
            "-c",
            SEED_IDENTITY_EMAIL,
            "-c",
            "commit.gpgsign=false",
            "commit-tree",
            tree.trim(),
            "-m",
            "Initial commit",
        ],
        None,
        "git commit-tree",
    )?;
    let commit = commit.trim();
    if let Err(err) = run_git(
        Some(clone),
        &["push", "origin", &format!("{commit}:refs/heads/{default_branch}")],
        Some(url),
        &format!("git push origin {default_branch}"),
    ) {
        // A concurrent first run seeded it a moment earlier: its commit wins
        // and the caller's ordinary fetch picks it up.
        if !remote_empty() {
            return Ok(false);
        }
        return Err(GitError {
            op: format!("initialize empty repository {}", url.full_name()),
            detail: err.detail,
        });
    }
    run_git(
        Some(clone),
        &["update-ref", &format!("refs/remotes/origin/{default_branch}"), commit],
        None,
        "git update-ref",
    )?;
    // The empty clone's own checkout is an unborn `<default_branch>`: give it
    // the seed too, so trunk sync finds a branch and not a void.
    let unborn = run_git(
        Some(clone),
        &["rev-parse", "--verify", "--quiet", "HEAD"],
        None,
        "git rev-parse HEAD",
    )
    .is_err();
    let head = run_git(
        Some(clone),
        &["symbolic-ref", "--quiet", "HEAD"],
        None,
        "git symbolic-ref HEAD",
    )
    .unwrap_or_default();
    if unborn && head.trim() == format!("refs/heads/{default_branch}") {
        let _ = run_git(
            Some(clone),
            &["update-ref", &format!("refs/heads/{default_branch}"), commit],
            None,
            "git update-ref",
        );
    }
    log::info!("seeded empty repository {} with {default_branch}", url.full_name());
    Ok(true)
}

/// Best-effort `git fetch origin <default_branch>` so `origin/<branch>` is
/// fresh when a NEW branch is cut on a reused clone. Callers may ignore the
/// error: a stale-but-present base ref still produces a valid worktree.
/// Whether origin has `refname` (`refs/heads/x`, `refs/exp-wip/x`, or a
/// bare branch name, which ls-remote matches by tail); `None` when origin
/// could not be asked (offline). Ask this BEFORE fetching a ref that may be
/// missing: a `fetch` of a missing ref dies, and on the desktop host a dying
/// git waited on its transport helper until the 180 s idle kill, so every
/// fresh session's launch stalled three minutes. `ls-remote` exits normally
/// either way.
pub fn origin_has_ref(clone: &Path, refname: &str, url: Option<&TokenUrl>) -> Option<bool> {
    run_git(Some(clone), &["ls-remote", "origin", refname], url, &format!("git ls-remote origin {refname}"))
        .ok()
        .map(|listed| !listed.trim().is_empty())
}

/// [`fetch_base`] only when origin has the branch ([`origin_has_ref`]); a
/// branch origin lacks is the error a failed fetch would have been.
fn fetch_base_if_on_origin(clone: &Path, branch: &str, url: &TokenUrl) -> Result<(), GitError> {
    if origin_has_ref(clone, &format!("refs/heads/{branch}"), Some(url)) == Some(false) {
        return Err(GitError {
            op: format!("git fetch origin {branch}"),
            detail: format!("couldn't find remote ref {branch}"),
        });
    }
    fetch_base(clone, branch, url)
}

pub fn fetch_base(clone: &Path, default_branch: &str, url: &TokenUrl) -> Result<(), GitError> {
    run_git(
        Some(clone),
        &["fetch", "origin", default_branch],
        Some(url),
        &format!("git fetch origin {default_branch}"),
    )?;
    Ok(())
}

/// EXP-1542 (#FEED-169) — [`crate::launcher::WorktreeProvider::continue_branch`]:
/// a moved session's branch as origin has it NOW (its old device handed it
/// off). `origin` is fetched every `poll` until `wait` runs out; once it
/// has the branch, a missing local branch is made of it (`git branch
/// <branch> origin/<branch>`) and a local one that is BEHIND it (an
/// ancestor: this device ran the session before) is fast-forwarded, so the
/// worktree checks out the latest work instead of a stale tip. A local
/// branch that diverged is never reset. `true` = the branch is local now.
pub fn continue_branch(clone: &Path, branch: &str, url: &TokenUrl, wait: std::time::Duration, poll: std::time::Duration) -> bool {
    if validate_branch_arg(branch, "continued branch").is_err() {
        return false;
    }
    let deadline = std::time::Instant::now() + wait;
    loop {
        if fetch_base_if_on_origin(clone, branch, url).is_ok() {
            let tracking = format!("refs/remotes/origin/{branch}");
            if !branch_exists(clone, branch, url) {
                return run_git(Some(clone), &["branch", branch, &tracking], Some(url), &format!("git branch {branch}"))
                    .is_ok()
                    || branch_exists(clone, branch, url);
            }
            let local = format!("refs/heads/{branch}");
            let behind = run_git(
                Some(clone),
                &["merge-base", "--is-ancestor", &local, &tracking],
                None,
                "git merge-base --is-ancestor",
            )
            .is_ok();
            // `git branch -f` refuses a branch a worktree has checked out:
            // that worktree keeps its own state.
            if behind
                && run_git(Some(clone), &["branch", "-f", branch, &tracking], None, &format!("git branch -f {branch}"))
                    .is_err()
            {
                log::info!("{branch}: behind origin but checked out here, kept as it is");
            }
            return true;
        }
        if branch_exists(clone, branch, url) {
            return true;
        }
        if std::time::Instant::now() + poll > deadline {
            return false;
        }
        std::thread::sleep(poll);
    }
}

/// EXP-1542: bring a standing worktree on `branch` up to
/// `origin/<branch>` (fetched by [`continue_branch`]) by a FAST-FORWARD
/// only, and only when no tracked file is changed: never a reset, never a
/// merge commit. `true` = it is at (or ahead of) origin's tip now.
pub fn fast_forward_worktree(worktree: &Path, branch: &str) -> bool {
    if validate_branch_arg(branch, "fast-forwarded branch").is_err()
        || worktree_head(worktree).as_deref() != Some(branch)
    {
        return false;
    }
    let tracking = format!("refs/remotes/origin/{branch}");
    if run_git(Some(worktree), &["merge-base", "--is-ancestor", &tracking, "HEAD"], None, "git merge-base").is_ok() {
        return true;
    }
    let clean = run_git(Some(worktree), &["status", "--porcelain", "--untracked-files=no"], None, "git status")
        .is_ok_and(|out| out.trim().is_empty());
    clean && run_git(Some(worktree), &["merge", "--ff-only", "--quiet", &tracking], None, "git merge --ff-only").is_ok()
}

/// FEED-170 — the first of `candidates` (never empty) that origin has: a
/// fetch that succeeds proves the ref exists there. A row's branch can name
/// a throwaway local checkout that was never pushed (`origin/verify`:
/// "invalid reference"), so a child falls back down the list instead of
/// failing. All fetches failing (offline) = the first one whose
/// remote-tracking ref is already here, else the first.
pub fn first_base_on_origin(clone: &Path, candidates: &[String], url: &TokenUrl) -> String {
    if let Some(found) = candidates.iter().find(|base| fetch_base_if_on_origin(clone, base, url).is_ok()) {
        return found.clone();
    }
    candidates
        .iter()
        .find(|base| {
            run_git(
                Some(clone),
                &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{base}")],
                None,
                "git rev-parse --verify",
            )
            .is_ok()
        })
        .unwrap_or(&candidates[0])
        .clone()
}

/// Create (or reuse) the worktree for `branch` at the §7.1 layout path.
/// Idempotent: an existing worktree still ON `branch` is reattached, one an
/// agent switched onto another branch gets `branch` checked back out
/// (REV-21), an existing branch without a worktree gets one (no `-b`), and
/// only a truly new branch is cut from `base_ref` (`origin/<defaultBranch>`).
///
/// A branch checked out at some OTHER path is reused THERE (EXP-357) — see
/// [`checked_out_at`]. Either way the returned path is GUARANTEED to have
/// `branch` checked out — it becomes the session cwd, and every downstream
/// step (the prompt's "push your branch", fix-conflicts' rebase +
/// force-push) is HEAD-relative.
pub fn create_worktree(
    clone: &Path,
    branch: &str,
    base_ref: &str,
    url: &TokenUrl,
) -> Result<PathBuf, GitError> {
    create_worktree_with(clone, branch, base_ref, url, Parked::Reclaim)
}

/// What [`create_worktree_with`] does with a layout dir that exists but is
/// NOT on `branch` (an agent ran `git checkout <other>` inside it, or
/// detached its HEAD).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parked {
    /// A fresh launch (REV-21): the dir belongs to `branch`, so it is
    /// checked back out in place; git refuses when uncommitted changes
    /// conflict — an error surface, never a clobber.
    Reclaim,
    /// A resume (FEED-129): the dir is the run's own cwd, left there by the
    /// agent the resume continues — kept as it stands, whatever branch (or
    /// detached HEAD) it is on, uncommitted work and all. A checkout here
    /// refused every resume of a run that had moved to another branch and
    /// edited files ("Your local changes would be overwritten"), and its
    /// messages sat unconsumed. The caller reads where the dir is
    /// ([`carried_branch`]) and lets the row follow.
    Keep,
}

/// EXP-1374 (FEED-135): the waits between attempts when another git
/// process holds the clone's `.git/config` lock — several children of one
/// parent create their worktrees in the same second, and every
/// `worktree add -b` (tracking) or checkout that writes the config races
/// for the one lock file.
const CONFIG_LOCK_RETRY: [std::time::Duration; 4] = [
    std::time::Duration::from_millis(250),
    std::time::Duration::from_millis(750),
    std::time::Duration::from_millis(1500),
    std::time::Duration::from_secs(3),
];

/// EXP-1374: git failed because another process holds a lock on the clone's
/// config (`could not lock config file .git/config: File exists`) — a
/// contention that clears on its own, never a verdict.
pub fn config_lock_contention(err: &GitError) -> bool {
    let detail = err.detail.to_ascii_lowercase();
    detail.contains("could not lock config file") || detail.contains("config.lock")
}

/// Run `op` again after each of `waits` while it fails on
/// [`config_lock_contention`]; any other outcome returns at once.
fn retry_config_lock<T>(
    waits: &[std::time::Duration],
    mut op: impl FnMut() -> Result<T, GitError>,
) -> Result<T, GitError> {
    let mut waits = waits.iter();
    loop {
        match op() {
            Err(err) if config_lock_contention(&err) => match waits.next() {
                Some(wait) => {
                    log::info!("{}: the clone's config is locked by another git, retrying", err.op);
                    std::thread::sleep(*wait);
                }
                None => return Err(err),
            },
            outcome => return outcome,
        }
    }
}

/// [`create_worktree`] with an explicit [`Parked`] policy. EXP-1374: a
/// `.git/config` lock held by a sibling launch is retried with backoff
/// ([`CONFIG_LOCK_RETRY`]); the whole step re-runs, so a branch the failed
/// attempt already created is simply reused.
pub fn create_worktree_with(
    clone: &Path,
    branch: &str,
    base_ref: &str,
    url: &TokenUrl,
    parked: Parked,
) -> Result<PathBuf, GitError> {
    create_worktree_noted(clone, branch, base_ref, url, parked).map(|created| created.path)
}

/// What [`create_worktree_noted`] made: the run's cwd, and (EXP-1536 A) the
/// question its first turn opens with when an earlier run's folder blocked
/// the layout path and was left untouched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedWorktree {
    pub path: PathBuf,
    pub note: Option<String>,
}

/// [`create_worktree_with`] plus the leftover rules of EXP-1536 A
/// (#FEED-168, #FEED-171): the layout path may hold an earlier run's
/// folder. One without a working `.git` whose files all match origin
/// ([`crate::leftover::Leftover::Clearable`]) is cleared and the worktree
/// made in its place; any other one is NEVER deleted: the run starts in a
/// free sibling path (`exp-MA-1430-2`) and its first turn asks the person
/// what to do with it ([`CreatedWorktree::note`]). A live worktree parked
/// on another branch whose uncommitted changes refuse the checkout back is
/// treated the same way instead of failing the start.
pub fn create_worktree_noted(
    clone: &Path,
    branch: &str,
    base_ref: &str,
    url: &TokenUrl,
    parked: Parked,
) -> Result<CreatedWorktree, GitError> {
    retry_config_lock(&CONFIG_LOCK_RETRY, || create_worktree_once(clone, branch, base_ref, url, parked))
}

/// How many `-<n>` sibling paths [`create_worktree_noted`] tries next to a
/// folder it may not touch.
const BESIDE_TRIES: usize = 9;

/// The refs a leftover's files are compared with: the branch as origin and
/// this clone know it, then the base it is cut from.
fn leftover_refs(branch: &str, base_ref: &str) -> Vec<String> {
    vec![format!("origin/{branch}"), branch.to_string(), base_ref.to_string()]
}

fn create_worktree_once(
    clone: &Path,
    branch: &str,
    base_ref: &str,
    url: &TokenUrl,
    parked: Parked,
) -> Result<CreatedWorktree, GitError> {
    use crate::leftover::{classify, clear_leftover, Leftover};
    let layout = worktree_path(clone, branch);
    let made = |path: PathBuf| CreatedWorktree { path, note: None };
    match classify(clone, &layout, &leftover_refs(branch, base_ref)) {
        Leftover::Absent | Leftover::Worktree => {}
        Leftover::Clearable => {
            log::info!("{}: an earlier run's folder matches origin, clearing it", layout.display());
            clear_leftover(&layout).map_err(|e| GitError {
                op: format!("clear the leftover folder for {branch}"),
                detail: format!("{}: {e}", layout.display()),
            })?;
        }
        Leftover::Unverified { count, samples } => {
            let note = unverified_note(&layout, count, &samples);
            return create_beside(clone, branch, base_ref, url, parked, &layout, note);
        }
    }
    match create_at(clone, branch, base_ref, url, parked, layout.clone()) {
        Err(err)
            if parked == Parked::Reclaim
                && layout.join(".git").exists()
                && worktree_head(&layout).as_deref() != Some(branch)
                && crate::prune::worktree_dirty_state(&layout) == crate::prune::DirtyState::TrackedChanges =>
        {
            let head = worktree_head(&layout).unwrap_or_else(|| "a detached HEAD".to_string());
            log::warn!("{}: parked on {head} with uncommitted work ({}), starting beside it", layout.display(), err.detail);
            let note = parked_dirty_note(&layout, &head);
            create_beside(clone, branch, base_ref, url, parked, &layout, note)
        }
        other => other.map(made),
    }
}

/// The run's worktree in the first free sibling of `layout`
/// (`<layout>-2`, `-3`, …): an absent or clearable one, or one already on
/// `branch` (an earlier launch's own beside-path). Folders it may not touch
/// are skipped, never removed.
fn create_beside(
    clone: &Path,
    branch: &str,
    base_ref: &str,
    url: &TokenUrl,
    parked: Parked,
    layout: &Path,
    note: String,
) -> Result<CreatedWorktree, GitError> {
    use crate::leftover::{classify, clear_leftover, Leftover};
    for n in 2..=BESIDE_TRIES + 1 {
        let mut name = layout.file_name().unwrap_or_default().to_os_string();
        name.push(format!("-{n}"));
        let beside = layout.with_file_name(name);
        let usable = match classify(clone, &beside, &leftover_refs(branch, base_ref)) {
            Leftover::Absent => true,
            Leftover::Clearable => clear_leftover(&beside).is_ok(),
            Leftover::Worktree => worktree_head(&beside).as_deref() == Some(branch),
            Leftover::Unverified { .. } => false,
        };
        if usable {
            let path = create_at(clone, branch, base_ref, url, parked, beside)?;
            return Ok(CreatedWorktree { path, note: Some(note) });
        }
    }
    Err(GitError {
        op: format!("git worktree add ({branch})"),
        detail: format!(
            "{} and its next {BESIDE_TRIES} sibling paths hold folders with work that is not on origin. \
Nothing was deleted; move or remove one of them and retry.",
            layout.display()
        ),
    })
}

/// The question an unverified leftover opens the run with.
pub fn unverified_note(layout: &Path, count: usize, samples: &[String]) -> String {
    let files = if count == 1 { "file" } else { "files" };
    let examples = samples.iter().map(|path| format!("`{path}`")).collect::<Vec<_>>().join(", ");
    format!(
        "Before anything else: an earlier run left the folder `{}` on this device, without a working git checkout, \
holding {count} {files} that are not on origin (for example {examples}). Nothing was deleted and you work in a \
fresh worktree next to it. Ask the person (exponential_show ask) whether that folder should be kept or deleted, \
and never delete it without their answer.",
        layout.display()
    )
}

/// The question a dirty worktree parked on another branch opens the run with.
pub fn parked_dirty_note(layout: &Path, head: &str) -> String {
    format!(
        "Before anything else: this issue's worktree `{}` stands on {head} with uncommitted changes, so it was left \
untouched and you work in a fresh worktree next to it. Ask the person (exponential_show ask) what should happen \
to those changes (commit them there, or discard them), and never discard them without their answer.",
        layout.display()
    )
}

/// The worktree for `branch` at `worktree` (the layout path, or a sibling
/// of it): the reuse / reclaim / add rules below.
fn create_at(
    clone: &Path,
    branch: &str,
    base_ref: &str,
    url: &TokenUrl,
    parked: Parked,
    worktree: PathBuf,
) -> Result<PathBuf, GitError> {
    let layout_dir_exists = worktree.join(".git").exists();
    if layout_dir_exists && worktree_head(&worktree).as_deref() == Some(branch) {
        refresh_worktree_stamp(&worktree);
        return Ok(worktree); // reuse — one issue = one worktree
    }
    if layout_dir_exists && parked == Parked::Keep {
        // FEED-129: a resume's own dir, wherever the agent parked it.
        refresh_worktree_stamp(&worktree);
        return Ok(worktree);
    }
    // A layout dir whose HEAD is NOT `branch` (REV-21: the EXP-357 agent
    // behavior seen from the original issue's side — `git checkout -b
    // exp/EXP-42` run inside `.worktrees/exp-EXP-41`) must never be returned
    // as-is: the session would spawn with its cwd on the wrong branch and
    // push this issue's commits onto the other issue's PR. Fall through —
    // [`checked_out_at`] finds `branch` wherever it actually lives, else the
    // reclaim block below checks it back out in place.
    if let Some(parent) = worktree.parent() {
        std::fs::create_dir_all(parent).map_err(|e| GitError {
            op: format!("prepare worktrees dir for {branch}"),
            detail: e.to_string(),
        })?;
    }
    // A manually deleted worktree dir leaves a stale registration that blocks
    // `worktree add` — prune is cheap and safe.
    let _ = run_git(Some(clone), &["worktree", "prune"], Some(url), "git worktree prune");

    // EXP-357: the layout path is free, but the BRANCH may still be checked
    // out somewhere else — an agent that ran `git checkout <branch>` inside a
    // sibling worktree, or a hand-made checkout. `git worktree add` refuses
    // hard then ("already used by worktree at …"), which killed the whole
    // run — a remote "Fix merge conflicts" start died on it with nothing to
    // see on the phone. Git allows one checkout per branch, so honor the one
    // that exists instead of demanding our own path.
    if let Some(existing) = checked_out_at(clone, branch) {
        if !same_path(&existing, clone) {
            refresh_worktree_stamp(&existing);
            return Ok(existing);
        }
        // The trunk clone itself holds the branch: reusing it would put the
        // run (and its force-push) on the dir the autopull engine owns.
        return Err(GitError {
            op: format!("git worktree add ({branch})"),
            detail: format!(
                "{branch} is checked out in the main clone at {}. Switch it back to the \
default branch and retry.",
                clone.display()
            ),
        });
    }

    if layout_dir_exists {
        // REV-21 reclaim: the layout dir is a live worktree parked on some
        // other branch (or a detached HEAD), and `branch` is checked out
        // nowhere (just ruled out above) — so it can simply be checked back
        // out in place (`worktree add` would refuse the non-empty dir). The
        // stray branch survives as an ordinary ref, and git refuses the
        // switch when uncommitted changes conflict — an error surface, never
        // a clobber. A `branch` deleted from under its dir is re-cut from
        // `base_ref`, mirroring the fresh `worktree add -b` leg.
        validate_branch_arg(branch, &format!("git checkout {branch}"))?;
        if branch_exists(clone, branch, url) || adopt_origin_branch(clone, branch, url) {
            run_git(
                Some(&worktree),
                &["checkout", branch],
                Some(url),
                &format!("git checkout {branch}"),
            )?;
        } else {
            run_git(
                Some(&worktree),
                &["checkout", "-b", branch, base_ref],
                Some(url),
                &format!("git checkout -b {branch} from {base_ref}"),
            )?;
        }
        refresh_worktree_stamp(&worktree);
        return Ok(worktree);
    }

    let worktree_str = worktree.to_string_lossy().into_owned();
    if branch_exists(clone, branch, url) || adopt_origin_branch(clone, branch, url) {
        run_git(
            Some(clone),
            &["worktree", "add", &worktree_str, branch],
            Some(url),
            &format!("git worktree add ({branch})"),
        )?;
    } else {
        run_git(
            Some(clone),
            &["worktree", "add", "-b", branch, &worktree_str, base_ref],
            Some(url),
            &format!("git worktree add -b {branch} from {base_ref}"),
        )?;
    }
    Ok(worktree)
}

/// #FEED-228: a branch this clone no longer has locally but `origin` does
/// becomes a local branch at origin's tip (`git branch <branch>
/// origin/<branch>`), so the worktree checks out the branch's own pushed
/// work instead of cutting it fresh from the base. The run cleanup deletes a
/// finished session's local branch with its worktree; a resume then re-cut
/// `exp/session-<id>` from master, and the agent's next push reset the open
/// PR's branch to master and closed the PR. Origin is asked first
/// ([`origin_has_ref`]: a fetch of a missing ref stalls), so a truly new
/// branch costs one `ls-remote`. `true` = the local branch exists now.
fn adopt_origin_branch(clone: &Path, branch: &str, url: &TokenUrl) -> bool {
    if validate_branch_arg(branch, "adopted branch").is_err() || fetch_base_if_on_origin(clone, branch, url).is_err() {
        return false;
    }
    let tracking = format!("refs/remotes/origin/{branch}");
    let adopted = run_git(Some(clone), &["branch", branch, &tracking], Some(url), &format!("git branch {branch}")).is_ok()
        || branch_exists(clone, branch, url);
    if adopted {
        log::info!("{branch}: not local, checked out from origin/{branch} at its pushed head");
    }
    adopted
}

/// EXP-478: stamp "a launch (re)claimed this worktree now" — the prune's
/// launch grace reads the `.git` link file's mtime, and reuse (a relaunch on
/// a merged issue, a fix-conflicts run) must renew it or the old stamp lets
/// the auto-prune remove the worktree mid-launch. Best-effort: a fresh
/// `worktree add` just wrote the file, and a hand-made non-worktree dir
/// no-ops via the failed open (`write(true)` never truncates).
fn refresh_worktree_stamp(worktree: &Path) {
    let link = worktree.join(".git");
    // #EXP-2231: the link file itself, never what a planted link names.
    if std::fs::symlink_metadata(&link).is_ok_and(|meta| meta.is_file()) {
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&link) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
    }
}

/// Bring an existing local `branch` (checked out in `worktree`) up to the
/// just-fetched `origin/<branch>` tip — the fix-conflicts pre-spawn guard.
/// [`create_worktree`] deliberately reuses a stale local branch AS-IS (an
/// ordinary coding session's unpushed local work must survive a relaunch),
/// but the fix-conflicts run ends in a `--force-with-lease` push whose
/// implicit lease is the remote-tracking ref the launcher JUST refreshed —
/// so from a stale local branch it would happily force-push away commits
/// that exist only on the remote (review-suggestion commits, work pushed
/// from another device). Least-destructive policy:
/// * local == origin → nothing to do;
/// * local strictly BEHIND origin → fast-forward via `merge --ff-only` in
///   the worktree (git refuses when uncommitted changes overlap, so a dirty
///   tree surfaces an error instead of being clobbered);
/// * local carries commits origin lacks (ahead or diverged) → hard error:
///   silently resetting would destroy them, and proceeding would let the
///   run force-push over the remote — the user must push or delete the
///   local branch first, and the error says so.
pub fn ensure_branch_at_origin(
    clone: &Path,
    worktree: &Path,
    branch: &str,
    url: &TokenUrl,
) -> Result<(), GitError> {
    // Precondition (REV-21): everything below — and the fix-conflicts run's
    // rebase + force-push after it — executes IN `worktree` and is
    // HEAD-relative, so a worktree parked on some other branch must hard-fail
    // here rather than ff/rebase/push the wrong branch. [`create_worktree`]
    // guarantees this never fires on the launcher path; this is the guard
    // that keeps that assumption honest.
    let head = worktree_head(worktree);
    if head.as_deref() != Some(branch) {
        return Err(GitError {
            op: format!("sync {branch} to origin/{branch}"),
            detail: format!(
                "the worktree at {} has {} checked out instead of {branch}; \
running fix-conflicts there would rebase and force-push the wrong branch. \
Check {branch} back out (or remove the worktree) and retry.",
                worktree.display(),
                head.map_or_else(|| "a detached HEAD".to_string(), |b| b),
            ),
        });
    }
    let local_ref = format!("refs/heads/{branch}");
    let remote_ref = format!("refs/remotes/origin/{branch}");
    let local = run_git(
        Some(clone),
        &["rev-parse", "--verify", &local_ref],
        Some(url),
        &format!("git rev-parse {branch}"),
    )?;
    let remote = run_git(
        Some(clone),
        &["rev-parse", "--verify", &remote_ref],
        Some(url),
        &format!("git rev-parse origin/{branch}"),
    )?;
    if local.trim() == remote.trim() {
        return Ok(());
    }
    let is_fast_forward = run_git(
        Some(clone),
        &["merge-base", "--is-ancestor", &local_ref, &remote_ref],
        Some(url),
        &format!("git merge-base --is-ancestor ({branch})"),
    )
    .is_ok();
    if !is_fast_forward {
        return Err(GitError {
            op: format!("sync {branch} to origin/{branch}"),
            detail: format!(
                "the local branch {branch} has commits that origin/{branch} does not. \
Push or delete the local branch (or its worktree) and retry; running fix-conflicts \
from it would force-push those away."
            ),
        });
    }
    run_git(
        Some(worktree),
        &["merge", "--ff-only", &remote_ref],
        Some(url),
        &format!("git merge --ff-only origin/{branch}"),
    )?;
    Ok(())
}

/// Append `entries` to the repo-local ignore file (`.git/info/exclude`) if
/// missing. The common git dir is shared by every worktree, so one write
/// covers them all — and unlike `.gitignore` it is never committed.
///
/// Best-effort coverage for the NON-secret seed files the launcher drops
/// next to the checkout (`.exp-mcp.json`, `.exp-agents`, `PROMPT.md`): a
/// missing/at-odds `.git` layout only skips the write (the launch itself
/// must not fail on it). The secret-carrying `.exp-mcp.json` is guarded by
/// [`ensure_ignored`] at its write site instead (EXP-474) — resolved from
/// the actual cwd, verified, launch-failing.
pub fn ensure_local_excludes(clone: &Path, entries: &[&str]) -> std::io::Result<()> {
    let git_dir = clone.join(".git");
    if !git_dir.is_dir() {
        return Ok(()); // unexpected layout (bare/worktree) — skip, don't fail
    }
    append_local_excludes(&git_dir, entries)
}

/// The shared append half of [`ensure_local_excludes`]/[`ensure_ignored`]:
/// add the `entries` missing from `<git_dir>/info/exclude` (created if
/// absent), deduping by trimmed line. Idempotent.
fn append_local_excludes(git_dir: &Path, entries: &[&str]) -> std::io::Result<()> {
    let info_dir = git_dir.join("info");
    std::fs::create_dir_all(&info_dir)?;
    // #EXP-2231: a sandbox's git dir is a teammate's to write: never a link
    // out of it, never a file through one.
    let sandboxed = terminal::process::sandbox_root_of(git_dir).is_some();
    if sandboxed && crate::git_space::confine(git_dir, info_dir.clone()).is_none() {
        return Err(std::io::Error::other("the git dir's info/ leads out of the sandbox"));
    }
    let exclude = info_dir.join("exclude");
    let current = if sandboxed {
        match crate::git_space::read_file(&exclude) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(err),
        }
    } else {
        std::fs::read_to_string(&exclude).unwrap_or_default()
    };
    let existing: std::collections::HashSet<&str> =
        current.lines().map(str::trim).collect();
    let mut additions = String::new();
    for entry in entries {
        if !existing.contains(entry) {
            additions.push_str(entry);
            additions.push('\n');
        }
    }
    if additions.is_empty() {
        return Ok(());
    }
    let mut content = current;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&additions);
    if sandboxed {
        return crate::git_space::write_file(&exclude, content.as_bytes());
    }
    std::fs::write(&exclude, content)
}

/// EXP-474: guarantee `entries` are git-ignored at `cwd` — the hard guard for
/// the secret-carrying seed file (`.exp-mcp.json` holds the raw `expu_`
/// personal key and the spawned agent is told to commit + push, so "probably
/// excluded" is not enough).
///
/// Resolves the governing repo FROM the cwd (`git rev-parse
/// --show-toplevel`, then `--git-common-dir` from the toplevel), so a clone
/// root, a linked worktree (whose `.git` is a
/// FILE — [`ensure_local_excludes`] would silently no-op there), a
/// subdirectory, and an EXP-369 `cwd_override` outside the clone all route
/// to the right common `info/exclude`. No governing work tree (repo-less
/// action scratch dirs, bare/corrupt layouts) ⇒ Ok — `git add` fails there
/// identically, so there is no staging vector, and git's PRESENCE is
/// pre-gated by the doctor. After appending, VERIFIES with `git
/// check-ignore` that every entry is effectively ignored: a committed
/// `.gitignore` re-include (`!pattern`) outranks `info/exclude`, and a
/// TRACKED entry is never ignored at all — both fail the launch rather than
/// leak the key.
pub fn ensure_ignored(cwd: &Path, entries: &[&str]) -> Result<(), GitError> {
    let Ok(toplevel) = run_git(
        Some(cwd),
        &["rev-parse", "--show-toplevel"],
        None,
        "git rev-parse --show-toplevel",
    ) else {
        return Ok(()); // not inside a work tree — nothing can stage the file
    };
    let toplevel = Path::new(toplevel.trim()).to_path_buf();
    // `--git-common-dir` prints RELATIVE paths whose base has shifted across
    // git versions (relative to the cwd on current gits, to the toplevel on
    // old buggy ones — and `--path-format=absolute` needs git ≥2.31). Asking
    // FROM the toplevel makes both bases the same directory, so joining a
    // relative answer onto the toplevel is correct everywhere.
    let common_raw = run_git(
        Some(&toplevel),
        &["rev-parse", "--git-common-dir"],
        None,
        "git rev-parse --git-common-dir",
    )?;
    let common_raw = common_raw.trim();
    let common = if Path::new(common_raw).is_absolute() {
        PathBuf::from(common_raw)
    } else {
        toplevel.join(common_raw)
    };
    // #EXP-2231: a sandboxed worktree's git dir is written only inside it.
    let common = crate::git_space::confine(cwd, common).ok_or_else(|| GitError {
        op: "write .git/info/exclude".to_string(),
        detail: "the git dir lies outside the sandbox".to_string(),
    })?;
    append_local_excludes(&common, entries).map_err(|e| GitError {
        op: "write .git/info/exclude".to_string(),
        detail: e.to_string(),
    })?;
    for entry in entries {
        let op = format!("ensure {entry} is git-ignored");
        let output = git_output(Some(cwd), &["check-ignore", "-q", "--", entry], None, &op)?;
        if output.status.success() {
            continue;
        }
        // check-ignore exit 1 is the VERDICT "not ignored" (also raised for
        // an index-tracked path — verified behavior the tests pin); any
        // other exit is a real git failure.
        let detail = if output.status.code() == Some(1) {
            format!(
                "{entry} would carry your personal Exponential key, but this \
                 repository does not ignore it: either a committed .gitignore \
                 re-includes it (a `!` pattern overrides .git/info/exclude) \
                 or the file is already tracked. Launching would risk the \
                 agent committing and pushing the key. Remove the negating \
                 pattern (or `git rm --cached {entry}` and commit), then \
                 retry."
            )
        } else {
            failure_detail(&output)
        };
        return Err(GitError { op, detail });
    }
    Ok(())
}

/// One registered worktree of a clone (`git worktree list --porcelain`).
#[derive(Clone, Debug, PartialEq)]
pub struct WorktreeEntry {
    pub path: PathBuf,
    /// The checked-out branch (short name, e.g. `exp/EXP-42`); `None` when
    /// detached or bare.
    pub branch: Option<String>,
}

/// All registered worktrees of `clone`, the main working tree FIRST (git
/// guarantees that ordering). Purely local, tokenless.
pub fn list_worktrees(clone: &Path) -> Result<Vec<WorktreeEntry>, GitError> {
    let output = run_git(
        Some(clone),
        &["worktree", "list", "--porcelain"],
        None,
        "git worktree list",
    )?;
    let mut entries = Vec::new();
    let mut path: Option<PathBuf> = None;
    let mut branch: Option<String> = None;
    for line in output.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if let Some(path) = path.take() {
                entries.push(WorktreeEntry { path, branch: branch.take() });
            }
            branch = None;
        } else if let Some(rest) = line.strip_prefix("worktree ") {
            path = Some(PathBuf::from(rest));
        } else if let Some(rest) = line.strip_prefix("branch refs/heads/") {
            branch = Some(rest.to_string());
        }
    }
    Ok(entries)
}

/// The branch checked out at `worktree` (short name, e.g. `exp/EXP-42`);
/// `None` when detached or unreadable. Purely local, tokenless.
/// FEED-129: the branch a resume's worktree ACTUALLY has checked out when
/// it is not `recorded` — `None` when it is, when the dir is no git
/// worktree, or when its HEAD is detached (nothing to carry: the row keeps
/// its branch).
pub fn carried_branch(worktree: &Path, recorded: &str) -> Option<String> {
    if !worktree.join(".git").exists() {
        return None;
    }
    worktree_head(worktree).filter(|head| head != recorded)
}

pub(crate) fn worktree_head(worktree: &Path) -> Option<String> {
    let head = run_git(
        Some(worktree),
        &["rev-parse", "--abbrev-ref", "HEAD"],
        None,
        "git rev-parse --abbrev-ref HEAD",
    )
    .ok()?;
    let head = head.trim();
    // `--abbrev-ref` prints the literal `HEAD` when detached.
    if head.is_empty() || head == "HEAD" {
        None
    } else {
        Some(head.to_string())
    }
}

/// Where `branch` is currently checked out among `clone`'s worktrees, if
/// anywhere. The main clone is the first [`list_worktrees`] entry, so the
/// answer may be the clone dir itself; callers decide what that means.
fn checked_out_at(clone: &Path, branch: &str) -> Option<PathBuf> {
    list_worktrees(clone)
        .ok()?
        .into_iter()
        .find(|entry| entry.branch.as_deref() == Some(branch))
        .map(|entry| entry.path)
}

/// Path equality that survives symlinked roots (macOS `/tmp` → `/private/tmp`,
/// where git reports the resolved path and we hold the symlinked one).
fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn branch_exists(clone: &Path, branch: &str, url: &TokenUrl) -> bool {
    run_git(
        Some(clone),
        &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")],
        Some(url),
        "git rev-parse --verify",
    )
    .is_ok()
}

/// Run one git command (explicit argv, no shell), capturing output. The
/// canonical crate-wide git runner (`pub(crate)`): [`crate::scm`] and
/// [`crate::clone_manager`] route through this instead of reimplementing it.
///
/// `url` is `Some` for any op that can touch the token remote (git echoes the
/// remote URL — and, via GIT_TRACE / credential helpers, the bare token — on
/// failure): every captured stdout/stderr and spawn error is then scrubbed
/// through [`TokenUrl::scrub`] before it becomes a [`GitError`]. Purely local,
/// tokenless ops pass `None` (nothing to scrub). Shared hardening either way:
/// no shell, and `GIT_TERMINAL_PROMPT=0` so a rejected/expired token FAILS the
/// command rather than parking a GUI app behind an invisible credential prompt.
pub(crate) fn run_git(
    cwd: Option<&Path>,
    args: &[&str],
    url: Option<&TokenUrl>,
    op: &str,
) -> Result<String, GitError> {
    let scrub = |text: &str| match url {
        Some(url) => url.scrub(text),
        None => text.to_string(),
    };
    let output = git_output(cwd, args, url, op)?;
    if output.status.success() {
        Ok(scrub(&String::from_utf8_lossy(&output.stdout)))
    } else {
        Err(GitError { op: op.to_string(), detail: scrub(&failure_detail(&output)) })
    }
}

/// The spawn half of [`run_git`] — same hardening, raw [`std::process::Output`]
/// back, for callers that must classify exit codes themselves (`git
/// check-ignore`, where exit 1 is a meaningful verdict, not a failure). `url`
/// scrubs only the spawn error here; the caller owns output scrubbing.
pub(crate) fn git_output(
    cwd: Option<&Path>,
    args: &[&str],
    url: Option<&TokenUrl>,
    op: &str,
) -> Result<std::process::Output, GitError> {
    // #EXP-2231: a device sandbox's git is bounded even when local: its
    // space is one more thing that can hang, and the pickup waits on it.
    let sandboxed = {
        let mut probe = terminal::process::Git::new().args(args);
        if let Some(cwd) = cwd {
            probe = probe.current_dir(cwd);
        }
        probe.sandbox_root().is_some()
    };
    let bound = network_bound(args).or_else(|| sandboxed.then_some(SANDBOX_LOCAL_BOUND));
    // EXP-1011: a piped stderr gets no progress unless it is asked for, and
    // progress is what keeps an idle deadline from killing a slow transfer.
    let progress = bound.and_then(|_| with_progress(args));
    // EXP-419: hidden on Windows — a visible conhost would flash per git op.
    // #EXP-2231: a device sandbox's path runs in its git space.
    let mut git = terminal::process::Git::new().args(progress.as_deref().unwrap_or(args)).env("GIT_TERMINAL_PROMPT", "0");
    if progress.is_some() {
        // git-lfs prints no progress on a piped stderr either, so a long LFS
        // upload/download read as idle and was killed; its meter lines
        // (`Uploading LFS objects:  50% (1/2), …`) strip like git's.
        git = git.env("GIT_LFS_FORCE_PROGRESS", "1");
    }
    // C-locale messages: error-text classification (and stable test
    // assertions) rely on git's English phrasing — localized git would
    // break them.
    git = git.env("LC_ALL", "C");
    if let Some(cwd) = cwd {
        git = git.current_dir(cwd);
    }
    // #EXP-2231: an `exp://` remote's helper in a sandbox's git space signs
    // in with this repository's token alone: the op's own (a first clone has
    // no credential file yet), else the clone's file.
    if let Some(url) = url.filter(|url| !url.credentials().is_https()) {
        if git.sandbox_root().is_some() {
            git = git.env("EXP_GIT_TOKEN", url.credentials().token());
        }
    }
    let spawn_error = |e: std::io::Error| GitError {
        op: op.to_string(),
        detail: if e.kind() == std::io::ErrorKind::NotFound {
            "git not found on PATH".to_string()
        } else {
            match url {
                Some(url) => url.scrub(&e.to_string()),
                None => e.to_string(),
            }
        },
    };
    let command = git.command().map_err(spawn_error)?;
    let Some(bound) = bound else {
        let mut command = command;
        return command.output().map_err(spawn_error);
    };
    let started = std::time::SystemTime::now();
    match output_within(command, bound).map_err(spawn_error)? {
        Ok(mut output) => {
            if progress.is_some() {
                output.stderr = strip_progress(&output.stderr);
            }
            Ok(output)
        }
        Err(killed) => {
            // The killed op cannot clean up after itself: a lock it held
            // would fail every later fetch with "cannot lock ref".
            if let Some(cwd) = cwd {
                std::thread::sleep(LOCK_SWEEP_QUIET);
                let swept = sweep_stale_git_files(cwd, started, LOCK_SWEEP_QUIET);
                if !swept.is_empty() {
                    log::warn!("{op}: removed {} file(s) the killed git left behind: {swept:?}", swept.len());
                }
            }
            Err(GitError { op: op.to_string(), detail: killed.detail() })
        }
    }
}

/// EXP-1011 — how long one NETWORK git op may run, `None` for everything
/// local (and for `clone`: a killed clone leaves a half-written `.git` that
/// [`ensure_clone`] would then reuse as a finished one). A git that already
/// died can hang for ever in its exit handler waiting on a `git-remote-https`
/// whose socket is long closed; with no bound that froze the workflow
/// engine, which awaits its passes one after the other.
///
/// The bound is PROGRESS-based: `fetch`/`push`/`pull` run with `--progress`
/// ([`with_progress`]) and are killed only after [`NETWORK_IDLE`] without a
/// byte on either pipe, or past the far larger [`NETWORK_CAP`] — a fixed
/// 600s killed a legitimately slow fetch, which then restarted from zero and
/// never converged. `ls-remote` prints nothing until it is done, so its
/// bound is one short total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NetworkBound {
    /// Killed after this long with no output at all.
    idle: std::time::Duration,
    /// Killed after this long whatever it prints.
    cap: std::time::Duration,
    /// After the child exited, how long its pipes may stay open (a lingering
    /// transport helper holding them) before the output counts as lost.
    drain: std::time::Duration,
}

/// No byte of progress for this long = the transfer is stuck.
pub(crate) const NETWORK_IDLE: std::time::Duration = std::time::Duration::from_secs(180);
/// The hard ceiling on a progressing transfer.
pub(crate) const NETWORK_CAP: std::time::Duration = std::time::Duration::from_secs(60 * 60);
/// See [`NetworkBound::drain`].
const DRAIN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// #EXP-2231: a device sandbox's LOCAL git (a worktree add, a status, a
/// commit): plain git runs those unbounded, but in a sandbox they also wait
/// on the space being built and torn down. Ten minutes is far past any local
/// op of a real repository, and still lets the pickup give up.
const SANDBOX_LOCAL_BOUND: NetworkBound = NetworkBound {
    idle: std::time::Duration::from_secs(600),
    cap: std::time::Duration::from_secs(600),
    drain: DRAIN_GRACE,
};

fn network_bound(args: &[&str]) -> Option<NetworkBound> {
    let (idle, cap) = match git_subcommand(args)?.1 {
        "ls-remote" => {
            let total = std::time::Duration::from_secs(120);
            (total, total)
        }
        "fetch" | "push" | "pull" => (NETWORK_IDLE, NETWORK_CAP),
        _ => return None,
    };
    Some(NetworkBound { idle, cap, drain: DRAIN_GRACE })
}

/// `args` with `--progress` right after the subcommand, for the ops whose
/// bound is progress-based — `None` when it is not one, or the caller
/// already chose (`--progress` / `--no-progress`).
fn with_progress<'a>(args: &[&'a str]) -> Option<Vec<&'a str>> {
    let (index, subcommand) = git_subcommand(args)?;
    if !matches!(subcommand, "fetch" | "push" | "pull") {
        return None;
    }
    if args.iter().any(|arg| *arg == "--progress" || *arg == "--no-progress") {
        return None;
    }
    let mut out = args.to_vec();
    out.insert(index + 1, "--progress");
    Some(out)
}

/// The progress git printed only because [`with_progress`] asked, removed
/// again: a failure's detail must read like it did without the flag.
/// `\r`-separated updates collapse, and a segment that is a progress meter
/// (`Receiving objects:  45% (…)`, `…, done.`, `Total 3 (delta 0), …`)
/// drops; everything else — `fatal:`, `error:`, `remote:` messages, the
/// ref summary — stays, one line each.
fn strip_progress(stderr: &[u8]) -> Vec<u8> {
    fn is_progress(segment: &str) -> bool {
        let body = segment.strip_prefix("remote:").unwrap_or(segment).trim();
        body.contains("% (")
            || body.ends_with(", done.")
            || (body.starts_with("Total ") && body.contains("(delta "))
            || body.starts_with("Delta compression using up to ")
    }
    let text = String::from_utf8_lossy(stderr);
    let mut kept: Vec<&str> = Vec::new();
    for line in text.split('\n') {
        for segment in line.split('\r') {
            let trimmed = segment.trim_end();
            if !trimmed.is_empty() && !is_progress(trimmed) {
                kept.push(trimmed);
            }
        }
    }
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out.into_bytes()
}

/// The git SUBCOMMAND of an argv and its index: the first word that is
/// neither a global option nor the value of one. `-c k=v`, `-C <dir>` and
/// the long options spelled with a separate value take the next word along;
/// `--git-dir=<p>` is one token and needs nothing. Without this
/// `["-c", "k=v", "fetch"]` read `k=v` as the subcommand and ran unbounded.
fn git_subcommand<'a>(args: &[&'a str]) -> Option<(usize, &'a str)> {
    const TAKES_VALUE: [&str; 6] = [
        "-c",
        "-C",
        "--git-dir",
        "--work-tree",
        "--namespace",
        "--config-env",
    ];
    let mut index = 0;
    while index < args.len() {
        let arg = args[index];
        if !arg.starts_with('-') {
            return Some((index, arg));
        }
        index += if TAKES_VALUE.contains(&arg) { 2 } else { 1 };
    }
    None
}

/// Why [`output_within`] killed a git.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Killed {
    /// No output for this long.
    Idle(std::time::Duration),
    /// Still running at the cap.
    Cap(std::time::Duration),
}

impl Killed {
    fn detail(&self) -> String {
        match self {
            Killed::Idle(idle) => format!("timed out: no progress for {}s", idle.as_secs()),
            Killed::Cap(cap) => format!("timed out after {}s", cap.as_secs()),
        }
    }
}

/// EXP-1011 — the network gits in flight in THIS process, by pid (unix: the
/// pgid too, each leads its own group). `process_group(0)` takes them out of
/// the terminal's foreground group, so a Ctrl-C on the CLI daemon no longer
/// reaches them: the quit path kills them instead
/// ([`kill_inflight_network_ops`], via [`crate::reaper::reap`]). A pid
/// leaves the set UNDER the lock in the same step that reaps it, so the kill
/// can never hit a recycled pid.
static INFLIGHT_NETWORK_OPS: std::sync::Mutex<std::collections::BTreeSet<u32>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn inflight_ops() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<u32>> {
    match INFLIGHT_NETWORK_OPS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Kill every network git (and its transport helpers) this process has in
/// flight — the quit path's half of [`output_within`]'s own deadline. Each
/// killed op's [`run_git`] then fails as the killed command it is. Returns
/// how many were signalled.
pub fn kill_inflight_network_ops() -> usize {
    kill_inflight_matching(|_| true)
}

fn kill_inflight_matching(matches: impl Fn(u32) -> bool) -> usize {
    let pids = inflight_ops();
    let mut killed = 0;
    for &pid in pids.iter().filter(|pid| matches(**pid)) {
        kill_process_tree(pid);
        killed += 1;
    }
    killed
}

/// SIGKILL `pid`'s whole process group (unix: every git leads its own,
/// `process_group(0)`), or its whole process TREE on Windows (`taskkill /T`,
/// which walks parent pids — so it must run while `pid` is still alive,
/// i.e. before the caller's own `child.kill()`). Without the tree kill
/// Windows orphaned the hung `git-remote-https` a killed git leaves behind.
pub(crate) fn kill_process_tree(pid: u32) {
    #[cfg(unix)]
    // SAFETY: a plain signal send to a group our own live (or not yet
    // reaped) child leads; an invalid pgid is an errno, not UB.
    unsafe {
        libc::killpg(pid as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        use std::process::Stdio;
        let pid = pid.to_string();
        let _ = terminal::process::background_command("taskkill")
            .args(["/T", "/F", "/PID", pid.as_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// `Command::output` under a [`NetworkBound`]: `Ok(Err(_))` = killed. The
/// child leads its own process group (unix), so the kill takes the transport
/// helper with it; the pipes are drained on threads that are NOT joined after
/// a kill, because an orphan could still hold their write end. Every byte
/// either pipe yields resets the idle deadline. A child that exited while
/// its pipes stayed open past `bound.drain` is an ERROR, never a success
/// with empty output: a caller reading "no heads" off a truncated
/// `ls-remote` would act on a lie.
fn output_within(
    mut command: std::process::Command,
    bound: NetworkBound,
) -> std::io::Result<Result<std::process::Output, Killed>> {
    use std::io::Read as _;
    use std::process::Stdio;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let started = std::time::Instant::now();
    let mut child = {
        let mut inflight = inflight_ops();
        let child = command.spawn()?;
        inflight.insert(child.id());
        child
    };
    let pid = child.id();
    // Milliseconds since `started` of the last byte on either pipe.
    let last_output = Arc::new(AtomicU64::new(0));
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        let (sender, receiver) = std::sync::mpsc::channel();
        let last_output = Arc::clone(&last_output);
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let mut chunk = [0u8; 8192];
                loop {
                    match pipe.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            bytes.extend_from_slice(&chunk[..n]);
                            last_output.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            }
            let _ = sender.send(bytes);
        });
        receiver
    };
    let stdout = drain(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let stderr = drain(child.stderr.take().map(|pipe| Box::new(pipe) as _));

    let status = loop {
        {
            let mut inflight = inflight_ops();
            match child.try_wait() {
                Ok(Some(status)) => {
                    inflight.remove(&pid);
                    break status;
                }
                Ok(None) => {}
                Err(err) => {
                    drop(inflight);
                    kill_process_tree(pid);
                    let _ = child.kill();
                    inflight_ops().remove(&pid);
                    let _ = child.wait();
                    return Err(err);
                }
            }
        }
        let elapsed = started.elapsed();
        let quiet = elapsed.saturating_sub(std::time::Duration::from_millis(
            last_output.load(Ordering::Relaxed),
        ));
        let killed = if elapsed >= bound.cap {
            Some(Killed::Cap(bound.cap))
        } else if quiet >= bound.idle {
            Some(Killed::Idle(bound.idle))
        } else {
            None
        };
        if let Some(killed) = killed {
            // Tree first: Windows' `taskkill /T` walks from the live parent.
            kill_process_tree(pid);
            let _ = child.kill();
            inflight_ops().remove(&pid);
            let _ = child.wait();
            return Ok(Err(killed));
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    // The child exited: its pipes close with it, bar a lingering helper —
    // which is why even this read is bounded, and why running out of it is
    // an error (the output is incomplete) that also takes the helper down.
    let lost = || {
        #[cfg(unix)]
        // SAFETY: as in `kill_process_tree`; the group outlives its reaped
        // leader only while a member (the lingering helper) is alive.
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGKILL);
        }
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!(
                "git exited but a helper kept its output open for {}s; the output is incomplete",
                bound.drain.as_secs()
            ),
        )
    };
    let deadline = std::time::Instant::now() + bound.drain;
    let stdout = stdout
        .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        .map_err(|_| lost())?;
    let stderr = stderr
        .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        .map_err(|_| lost())?;
    Ok(Ok(std::process::Output { status, stdout, stderr }))
}

/// How long a file must sit untouched before [`sweep_stale_git_files`] takes
/// it for the killed op's leftover rather than a live git's.
const LOCK_SWEEP_QUIET: std::time::Duration = std::time::Duration::from_secs(2);

/// EXP-1011 — after a timeout kill in `cwd`'s repo, remove what the killed
/// git could leave behind: `*.lock` files (`refs/**`, `packed-refs`,
/// `shallow`, `HEAD`, `FETCH_HEAD`, `config`, and the op's own `index`). A
/// SIGKILLed git removes none of them, and a leftover ref lock fails every
/// later fetch with "cannot lock ref … File exists". Its
/// `objects/pack/tmp_{pack,idx,rev}_*` garbage stays: it blocks nothing,
/// `git gc` prunes it, and in a shared object store it cannot be told from
/// a concurrent fetch's in-progress pack (unlinking that one fails it with
/// "unable to rename temporary pack").
///
/// Only files the killed op could own go: modified AT OR AFTER `op_started`
/// (a lock older than the op was not its — the op would have failed on it
/// at once rather than hang) and untouched for `quiet` (a concurrent live
/// git's lock is a sub-second transient it keeps writing; the caller waits
/// `quiet` first, so the dead op's files have settled). Git's own lock files
/// carry no owner, so this is the best a sweep can know; the window a
/// concurrent op could lose a lock in is `quiet` wide and only right after
/// a kill. Returns the removed paths.
fn sweep_stale_git_files(
    cwd: &Path,
    op_started: std::time::SystemTime,
    quiet: std::time::Duration,
) -> Vec<PathBuf> {
    let Ok(dirs) = run_git(
        Some(cwd),
        &["rev-parse", "--git-dir", "--git-common-dir"],
        None,
        "git rev-parse --git-dir",
    ) else {
        return Vec::new();
    };
    let mut dirs = dirs.lines().map(|line| {
        let path = PathBuf::from(line.trim());
        if path.is_absolute() {
            path
        } else {
            cwd.join(path)
        }
    });
    let (Some(git_dir), Some(common_dir)) = (dirs.next(), dirs.next()) else {
        return Vec::new();
    };
    // #EXP-2231: never a sandboxed git's pointer out of its sandbox.
    let (Some(git_dir), Some(common_dir)) =
        (crate::git_space::confine(cwd, git_dir), crate::git_space::confine(cwd, common_dir))
    else {
        return Vec::new();
    };
    // Coarse filesystem timestamps: a lock taken in the op's first second
    // may read as a hair older than the op.
    let since = op_started
        .checked_sub(std::time::Duration::from_secs(1))
        .unwrap_or(op_started);
    let now = std::time::SystemTime::now();
    let stale = |path: &Path| {
        std::fs::symlink_metadata(path)
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| {
                modified >= since && now.duration_since(modified).is_ok_and(|age| age >= quiet)
            })
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    for dir in [&git_dir, &common_dir] {
        for name in ["HEAD.lock", "FETCH_HEAD.lock", "ORIG_HEAD.lock", "index.lock"] {
            candidates.push(dir.join(name));
        }
    }
    for name in ["packed-refs.lock", "shallow.lock", "config.lock"] {
        candidates.push(common_dir.join(name));
    }
    collect_ref_locks(&common_dir.join("refs"), &mut candidates);
    candidates.sort();
    candidates.dedup();
    candidates
        .into_iter()
        .filter(|path| path.is_file() && stale(path))
        .filter(|path| std::fs::remove_file(path).is_ok())
        .collect()
}

/// Every `*.lock` under `dir` (the refs tree), recursively.
fn collect_ref_locks(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect_ref_locks(&path, out);
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "lock") {
            out.push(path);
        }
    }
}

/// A failed git command's diagnostic: stderr, falling back to stdout, falling
/// back to the exit code — git's messages land on either stream depending on
/// the subcommand. UNSCRUBBED — callers with a token in play scrub the result.
fn failure_detail(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut detail = stderr.trim().to_string();
    if detail.is_empty() {
        detail = stdout.trim().to_string();
    }
    if detail.is_empty() {
        detail = format!("exit code {}", output.status.code().unwrap_or(-1));
    }
    detail
}

#[cfg(test)]
mod tests {

    /// EXP-1374 (FEED-135): `.git/config` lock contention is retried, any
    /// other failure (or a success) returns at once, and the last
    /// contention is the error once the waits run out.
    #[test]
    fn config_lock_contention_is_retried_then_surfaced() {
        let locked = || GitError {
            op: "git worktree add -b exp/x from origin/main".to_string(),
            detail: "error: could not lock config file .git/config: File exists".to_string(),
        };
        assert!(config_lock_contention(&locked()));
        let other = GitError {
            op: "git worktree add".to_string(),
            detail: "fatal: invalid reference: origin/exp/session-1".to_string(),
        };
        assert!(!config_lock_contention(&other));

        let waits = [std::time::Duration::ZERO; 3];
        let mut calls = 0;
        let out = retry_config_lock(&waits, || {
            calls += 1;
            if calls < 3 { Err(locked()) } else { Ok(calls) }
        });
        assert_eq!(out.unwrap(), 3);

        let mut calls = 0;
        let out: Result<(), GitError> = retry_config_lock(&waits, || {
            calls += 1;
            Err(locked())
        });
        assert!(config_lock_contention(&out.unwrap_err()));
        assert_eq!(calls, 4, "one attempt plus one per wait");

        let mut calls = 0;
        let out: Result<(), GitError> = retry_config_lock(&waits, || {
            calls += 1;
            Err(other.clone())
        });
        assert_eq!(out.unwrap_err().detail, other.detail);
        assert_eq!(calls, 1);
    }
    use super::*;
    use std::process::Command;
    use std::fs;

    // ---- the network deadline ----

    #[test]
    fn only_network_ops_are_bounded() {
        assert!(network_bound(&["fetch", "origin", "master"]).is_some());
        assert!(network_bound(&["ls-remote", "--heads", "origin", "exp/*"]).is_some());
        assert!(network_bound(&["push", "origin", "exp/EXP-1"]).is_some());
        assert!(network_bound(&["clone", "url", "dir"]).is_none());
        assert!(network_bound(&["rev-parse", "HEAD"]).is_none());
        // EXP-1011: transfers are bounded by progress, with a far larger cap;
        // `ls-remote` prints nothing until done, so its idle IS its cap.
        let fetch = network_bound(&["fetch"]).unwrap();
        assert_eq!((fetch.idle, fetch.cap), (NETWORK_IDLE, NETWORK_CAP));
        assert!(NETWORK_CAP >= NETWORK_IDLE * 10);
        let ls = network_bound(&["ls-remote"]).unwrap();
        assert_eq!(ls.idle, ls.cap);
    }

    #[test]
    fn a_global_options_value_is_not_the_subcommand() {
        let bounded = |args: &[&str]| network_bound(args).is_some();
        assert!(bounded(&["-c", "credential.helper=", "fetch", "origin"]));
        assert!(bounded(&["-C", "/repo", "-c", "k=v", "push", "origin", "exp/EXP-1"]));
        assert!(bounded(&["--git-dir=/repo/.git", "ls-remote", "origin"]));
        assert!(bounded(&["--git-dir", "/repo/.git", "pull"]));
        assert!(bounded(&["--no-pager", "fetch"]));
        // A value that merely NAMES a network op is still a value.
        assert!(!bounded(&["-C", "fetch", "rev-parse", "HEAD"]));
        assert!(!bounded(&["-c", "k=v", "rev-parse", "HEAD"]));
        assert!(!bounded(&["-c", "k=v"]));
    }

    /// EXP-1011: `--progress` lands right after the subcommand — never
    /// before a global option's value — for transfers only, and never over
    /// a caller's own choice.
    #[test]
    fn progress_is_asked_for_right_after_the_subcommand() {
        assert_eq!(
            with_progress(&["-c", "k=v", "fetch", "origin", "master"]),
            Some(vec!["-c", "k=v", "fetch", "--progress", "origin", "master"])
        );
        assert_eq!(
            with_progress(&["push", "origin", "HEAD:refs/heads/x"]),
            Some(vec!["push", "--progress", "origin", "HEAD:refs/heads/x"])
        );
        assert_eq!(with_progress(&["ls-remote", "origin"]), None);
        assert_eq!(with_progress(&["rev-parse", "HEAD"]), None);
        assert_eq!(with_progress(&["fetch", "--no-progress", "origin"]), None);
        assert_eq!(with_progress(&["fetch", "--progress"]), None);
    }

    #[test]
    fn the_asked_for_progress_is_stripped_from_the_detail() {
        let stderr = b"remote: Enumerating objects: 5, done.\n\
remote: Counting objects:  20% (1/5)\rremote: Counting objects: 100% (5/5), done.\n\
remote: Total 3 (delta 0), reused 0 (delta 0), pack-reused 0\n\
Receiving objects:  33% (1/3)\rReceiving objects: 100% (3/3), done.\n\
Delta compression using up to 8 threads\n\
From https://github.com/acme/web\n\
\x20! [rejected]        main -> main (non-fast-forward)\n\
fatal: couldn't find remote ref nope\n";
        assert_eq!(
            String::from_utf8(strip_progress(stderr)).unwrap(),
            "From https://github.com/acme/web\n ! [rejected]        main -> main (non-fast-forward)\nfatal: couldn't find remote ref nope\n"
        );
        assert!(strip_progress(b"Receiving objects: 100% (3/3), done.\n").is_empty());
        // git-lfs's meter, forced on by `GIT_LFS_FORCE_PROGRESS`.
        assert!(strip_progress(
            b"Uploading LFS objects:  50% (1/2), 1.2 MB | 600 KB/s\rUploading LFS objects: 100% (2/2), 2.4 MB | 1.1 MB/s, done.\n"
        )
        .is_empty());
    }

    #[cfg(unix)]
    fn bound(idle_ms: u64, cap_ms: u64) -> NetworkBound {
        NetworkBound {
            idle: std::time::Duration::from_millis(idle_ms),
            cap: std::time::Duration::from_millis(cap_ms),
            drain: std::time::Duration::from_millis(300),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_command_is_killed_at_the_deadline() {
        let mut hung = Command::new("sh");
        hung.args(["-c", "sleep 30 & wait"]);
        let started = std::time::Instant::now();
        let output = output_within(hung, bound(200, 10_000)).unwrap();
        assert_eq!(output.unwrap_err(), Killed::Idle(std::time::Duration::from_millis(200)));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));

        let mut quick = Command::new("sh");
        quick.args(["-c", "echo out; echo err >&2; exit 3"]);
        let output = output_within(quick, bound(10_000, 10_000))
            .unwrap()
            .expect("finished");
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "out");
        assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "err");
    }

    /// EXP-1011: a transfer that keeps printing progress outlives the idle
    /// deadline many times over; only the cap stops it.
    #[cfg(unix)]
    #[test]
    fn progress_resets_the_idle_deadline_until_the_cap() {
        // ~1.2s of ticks every 100ms under a 400ms idle bound.
        let mut slow = Command::new("sh");
        slow.args(["-c", "i=0; while [ $i -lt 12 ]; do echo tick >&2; sleep 0.1; i=$((i+1)); done; echo done"]);
        let output = output_within(slow, bound(400, 20_000)).unwrap().expect("progress kept it alive");
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "done");
        assert_eq!(String::from_utf8_lossy(&output.stderr).matches("tick").count(), 12);
        // The same ticker for ever: the cap kills it.
        let mut endless = Command::new("sh");
        endless.args(["-c", "while true; do echo tick >&2; sleep 0.05; done"]);
        let started = std::time::Instant::now();
        let output = output_within(endless, bound(400, 700)).unwrap();
        assert_eq!(output.unwrap_err(), Killed::Cap(std::time::Duration::from_millis(700)));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    /// EXP-1011: a git that exited while a helper kept its pipes open is an
    /// ERROR — never a success with empty output.
    #[cfg(unix)]
    #[test]
    fn a_drain_timeout_is_an_error_not_empty_output() {
        let mut lingering = Command::new("sh");
        lingering.args(["-c", "echo partial; sleep 30 & exit 0"]);
        let started = std::time::Instant::now();
        let err = output_within(lingering, bound(10_000, 10_000)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(err.to_string().contains("output is incomplete"), "{err}");
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    /// EXP-1011: the quit path's kill reaches an in-flight op, whose run
    /// then ends as the killed command it is.
    #[cfg(unix)]
    #[test]
    fn the_quit_path_kills_an_in_flight_op() {
        let dir = temp_dir("quit-kill");
        let pid_file = dir.0.join("pid");
        let script = format!("echo $$ > '{}'; exec sleep 30", pid_file.display());
        let worker = std::thread::spawn(move || {
            let mut hung = Command::new("sh");
            hung.args(["-c", &script]);
            output_within(hung, bound(20_000, 20_000))
        });
        let started = std::time::Instant::now();
        // Parallel tests share the in-flight set: kill only this one.
        let pid = loop {
            let pid = fs::read_to_string(&pid_file).ok().and_then(|raw| raw.trim().parse::<u32>().ok());
            if let Some(pid) = pid.filter(|pid| inflight_ops().contains(pid)) {
                break pid;
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(5), "never in flight");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(kill_inflight_matching(|candidate| candidate == pid), 1);
        let output = worker.join().unwrap().unwrap().expect("exited, killed");
        assert!(!output.status.success());
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        assert!(!inflight_ops().contains(&pid));
    }

    /// EXP-1011: a timeout kill sweeps the locks the killed op could have
    /// left — and nothing older than it, nor anything else: pack temp files
    /// may be a concurrent fetch's, in flight in the shared object store.
    #[test]
    fn the_sweep_takes_only_the_killed_ops_leftovers() {
        let dir = temp_dir("sweep");
        let repo = dir.0.join("repo");
        fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "--quiet"]);
        let gitdir = repo.join(".git");
        // Stamp the mtimes by hand: Linux stamps files off the kernel's
        // coarse clock, which lags `SystemTime::now()` by up to a jiffy, so a
        // lock written right after `op_started` can read as older than it
        // and the sweep would skip it (CI red from PR #873 to #883).
        let op_started = std::time::SystemTime::now();
        let stamp = |path: &Path, at: std::time::SystemTime| {
            fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
        };
        let old_lock = gitdir.join("refs/heads/old.lock");
        fs::write(&old_lock, "").unwrap();
        stamp(&old_lock, op_started - std::time::Duration::from_secs(5));
        fs::create_dir_all(gitdir.join("refs/remotes/origin")).unwrap();
        let created = [
            gitdir.join("refs/remotes/origin/main.lock"),
            gitdir.join("packed-refs.lock"),
            gitdir.join("shallow.lock"),
        ];
        for path in &created {
            fs::write(path, "").unwrap();
            stamp(path, op_started);
        }
        let tmp_pack = gitdir.join("objects/pack/tmp_pack_abc123");
        fs::write(&tmp_pack, "").unwrap();
        let keeper = gitdir.join("refs/remotes/origin/main");
        fs::write(&keeper, "0000000000000000000000000000000000000000\n").unwrap();
        // Still being written (inside `quiet`): a live git's, left alone.
        let swept = sweep_stale_git_files(&repo, op_started, std::time::Duration::from_secs(60));
        assert!(swept.is_empty(), "{swept:?}");
        let mut swept = sweep_stale_git_files(&repo, op_started, std::time::Duration::ZERO);
        swept.sort();
        let mut expected: Vec<PathBuf> = created.to_vec();
        expected.sort();
        let canon = |paths: &[PathBuf]| -> Vec<String> {
            paths.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
        };
        assert_eq!(canon(&swept), canon(&expected));
        assert!(created.iter().all(|path| !path.exists()));
        assert!(old_lock.exists(), "a lock older than the op is not its");
        assert!(tmp_pack.exists(), "pack temp files may be a live fetch's");
        assert!(keeper.exists());
    }

    // ---- pure composition ----

    #[test]
    fn branch_composition_uses_prefix_and_identifier() {
        assert_eq!(branch_name("exp/", "EXP-42"), "exp/EXP-42");
        assert_eq!(branch_name("feat/", "GATE-7"), "feat/GATE-7");
        assert_eq!(branch_name("", "EXP-1"), "EXP-1");
    }

    #[test]
    fn sanitize_replaces_slashes_only_in_the_path_segment() {
        assert_eq!(sanitize_branch_for_path("exp/EXP-42"), "exp-EXP-42");
        assert_eq!(sanitize_branch_for_path("a/b/c"), "a-b-c");
        assert_eq!(sanitize_branch_for_path("plain"), "plain");
        // Degenerate branch names can never traverse out of `.worktrees/`.
        assert_eq!(sanitize_branch_for_path(".."), "_");
        assert_eq!(sanitize_branch_for_path(""), "_");
        assert_eq!(sanitize_branch_for_path("..\\up"), "..-up");
    }

    #[test]
    fn validate_branch_arg_rejects_flag_shaped_names() {
        // A server-supplied default_branch must never reach argv as a flag.
        assert!(validate_branch_arg("-f", "git checkout -f").is_err());
        assert!(validate_branch_arg("--force", "git checkout -f").is_err());
        assert!(validate_branch_arg("", "git checkout -f").is_err());
        // Regular names (slashes included) pass through untouched.
        assert!(validate_branch_arg("main", "git checkout -f").is_ok());
        assert!(validate_branch_arg("exp/EXP-42", "git checkout -f").is_ok());
        // The rejection carries the op for the error surface.
        let err = validate_branch_arg("--force", "git checkout -f").unwrap_err();
        assert_eq!(err.op, "git checkout -f");
        assert!(err.detail.contains("--force"));
    }

    #[test]
    fn shell_cwd_uses_trunk_only_when_it_exists() {
        // Off a board screen → no trunk to point at → $HOME (None).
        assert_eq!(shell_cwd(None), None);
        // Board screen but the clone hasn't landed yet → $HOME (None).
        assert_eq!(
            shell_cwd(Some(PathBuf::from("/repos/acme/does-not-exist"))),
            None
        );
        // Existing trunk clone dir → open there. Use a real dir (the crate's
        // own manifest dir) so `is_dir()` holds without touching the network.
        let real = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(shell_cwd(Some(real.clone())), Some(real));
    }

    #[test]
    fn clone_path_never_escapes_the_repos_root() {
        // full_name is server data a team owner can influence — `..`,
        // `.`, empty and backslash segments must all stay under the root.
        let root = PathBuf::from("/home/u/Exponential/repos");
        for (full_name, expect) in [
            ("../..", "/home/u/Exponential/repos/_/_"),
            ("./evil", "/home/u/Exponential/repos/_/evil"),
            ("a/..", "/home/u/Exponential/repos/a/_"),
            ("..\\up/name", "/home/u/Exponential/repos/..-up/name"),
        ] {
            let path = clone_path(&root, full_name);
            assert_eq!(path, PathBuf::from(expect), "for {full_name:?}");
            assert!(path.starts_with(&root));
        }
        // Regular names are untouched.
        assert_eq!(
            clone_path(&root, "acme/web"),
            PathBuf::from("/home/u/Exponential/repos/acme/web")
        );
    }

    #[test]
    fn worktree_layout_matches_the_spec_example() {
        // §7.1: exp/EXP-42 on acme/web → <root>/acme/web.worktrees/exp-EXP-42
        let root = PathBuf::from("/home/u/Exponential/repos");
        let clone = clone_path(&root, "acme/web");
        assert_eq!(clone, PathBuf::from("/home/u/Exponential/repos/acme/web"));
        assert_eq!(
            worktrees_dir(&clone),
            PathBuf::from("/home/u/Exponential/repos/acme/web.worktrees")
        );
        assert_eq!(
            worktree_path(&clone, "exp/EXP-42"),
            PathBuf::from("/home/u/Exponential/repos/acme/web.worktrees/exp-EXP-42")
        );
    }

    // ---- redaction (§7.1 step 2) ----

    #[test]
    fn token_url_display_and_debug_are_redacted() {
        let url = TokenUrl::new("acme/web", "ghs_secret123");
        assert_eq!(
            url.to_string(),
            "https://x-access-token:***@github.com/acme/web.git"
        );
        let debug = format!("{url:?}");
        assert!(!debug.contains("ghs_secret123"), "token leaked: {debug}");
        assert!(debug.contains("***"));
        // The raw form exists solely for git argv.
        assert_eq!(
            url.raw(),
            "https://x-access-token:ghs_secret123@github.com/acme/web.git"
        );
    }

    #[test]
    fn scrub_removes_token_and_raw_url_from_git_output() {
        let url = TokenUrl::new("acme/web", "ghs_secret123");
        let git_noise = format!(
            "fatal: unable to access '{}': Could not resolve host (token ghs_secret123)",
            url.raw()
        );
        let scrubbed = url.scrub(&git_noise);
        assert!(!scrubbed.contains("ghs_secret123"), "leak: {scrubbed}");
        assert!(scrubbed.contains("https://x-access-token:***@github.com/acme/web.git"));
    }

    #[test]
    fn git_error_display_never_carries_the_token() {
        // Force a real git failure whose stderr quotes the remote URL.
        let dir = temp_dir("git-error");
        let url = TokenUrl::new("acme/definitely-missing", "ghs_secret123");
        run_git(Some(&dir.0), &["init", "--quiet"], Some(&url), "git init").unwrap();
        let err = run_git(
            Some(&dir.0),
            &["fetch", &url.raw()],
            Some(&url),
            "git fetch acme/definitely-missing",
        )
        .unwrap_err();
        let rendered = format!("{err} / {err:?}");
        assert!(!rendered.contains("ghs_secret123"), "leak: {rendered}");
    }

    // ---- real-git integration (hermetic: file:// remotes, no network) ----

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        let mut path = std::env::temp_dir();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        path.push(format!("exp-coding-git-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    fn git(cwd: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(status.status.success(), "git {args:?} failed");
    }

    /// A local "origin" repo with one commit on `main`, plus a TokenUrl whose
    /// raw() would never resolve — proving reuse paths don't hit the remote.
    fn seed_origin(dir: &Path) -> PathBuf {
        let origin = dir.join("origin-src");
        fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "--quiet", "-b", "main"]);
        fs::write(origin.join("README.md"), "seed\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "seed"]);
        origin
    }

    #[test]
    fn ensure_clone_clones_once_then_reuses() {
        let dir = temp_dir("clone");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");

        // First launch: a real clone (from the file:// origin — run_git only
        // sees the URL string, so substituting a local one exercises the same
        // code path without network).
        let clone = {
            let target = clone_path(&repos_root, "acme/web");
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            let url = TokenUrl::new("acme/web", "ghs_dead");
            run_git(
                None,
                &["clone", "--quiet", origin.to_str().unwrap(), target.to_str().unwrap()],
                Some(&url),
                "git clone acme/web",
            )
            .unwrap();
            target
        };
        assert!(clone.join(".git").exists());

        // Relaunch: ensure_clone must reuse without touching any remote — the
        // token URL is unroutable garbage, so a network attempt would fail.
        let reused = ensure_clone(
            &repos_root,
            "acme/web",
            &TokenUrl::new("acme/web", "ghs_dead"),
        )
        .unwrap();
        assert_eq!(reused, clone);
    }

    /// FEED-170: a parent branch that never reached origin (a throwaway
    /// local `verify`) is skipped for the parent's own pushed branch, and
    /// with neither on origin the repo default wins.
    #[test]
    fn a_base_missing_on_origin_falls_back_down_the_list() {
        let dir = temp_dir("base-fallback");
        let origin = seed_origin(&dir.0);
        git(&origin, &["branch", "exp/session-2fb083bf"]);
        let clone = dir.0.join("clone");
        git(&dir.0, &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()]);
        // The throwaway exists locally only, never on origin.
        git(&clone, &["branch", "verify"]);
        let url = TokenUrl::new("acme/web", "ghs_dead");
        let bases = |list: &[&str]| list.iter().map(|base| base.to_string()).collect::<Vec<_>>();

        let picked = first_base_on_origin(&clone, &bases(&["verify", "exp/session-2fb083bf", "main"]), &url);
        assert_eq!(picked, "exp/session-2fb083bf");
        let picked = first_base_on_origin(&clone, &bases(&["verify", "exp/session-gone", "main"]), &url);
        assert_eq!(picked, "main");
        let picked = first_base_on_origin(&clone, &bases(&["exp/session-2fb083bf", "main"]), &url);
        assert_eq!(picked, "exp/session-2fb083bf", "a pushed parent branch stays the base");
        // The pick cuts a real worktree (the incident's `invalid reference`).
        let picked = first_base_on_origin(&clone, &bases(&["verify", "main"]), &url);
        create_worktree(&clone, "exp/session-d724f9a3", &format!("origin/{picked}"), &url).unwrap();
    }

    /// #FEED-228: an ended session's worktree AND local branch were removed
    /// by the run cleanup; its resume must check the branch out at its
    /// pushed head from origin, never re-cut it from the (advanced) base.
    #[test]
    fn a_resume_after_cleanup_checks_out_the_pushed_branch_not_the_base() {
        let dir = temp_dir("resume-origin-branch");
        let origin = seed_origin(&dir.0);
        let clone = dir.0.join("clone");
        git(&dir.0, &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()]);
        let url = TokenUrl::new("acme/web", "ghs_dead");
        let branch = "exp/session-f12ddbe4";

        let worktree = create_worktree(&clone, branch, "origin/main", &url).unwrap();
        fs::write(worktree.join("work.txt"), "the PR's work\n").unwrap();
        git(&worktree, &["add", "work.txt"]);
        git(&worktree, &["commit", "--quiet", "-m", "work"]);
        git(&worktree, &["push", "--quiet", "origin", branch]);
        let pushed = rev(&worktree, "HEAD");
        // The session ends: the cleanup removes the worktree and the branch.
        git(&clone, &["worktree", "remove", "--force", worktree.to_str().unwrap()]);
        git(&clone, &["branch", "-D", branch]);
        // The base moves on meanwhile.
        fs::write(origin.join("later.txt"), "later\n").unwrap();
        git(&origin, &["add", "later.txt"]);
        git(&origin, &["commit", "--quiet", "-m", "later"]);
        git(&clone, &["fetch", "--quiet", "origin"]);

        // The resume: same branch, base = the current default.
        let resumed = create_worktree(&clone, branch, "origin/main", &url).unwrap();
        assert_eq!(rev(&resumed, "HEAD"), pushed, "resumed at the branch's pushed head");
        assert!(resumed.join("work.txt").exists());
        assert!(!resumed.join("later.txt").exists(), "never re-cut from the base");

        // A branch origin never had is still cut from the base.
        let fresh = create_worktree(&clone, "exp/session-new", "origin/main", &url).unwrap();
        assert_eq!(rev(&fresh, "HEAD"), rev(&clone, "origin/main"));
    }

    #[test]
    fn create_worktree_cuts_branch_then_reuses_idempotently() {
        let dir = temp_dir("worktree");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");
        let clone = clone_path(&repos_root, "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );

        let url = TokenUrl::new("acme/web", "ghs_dead");
        let branch = branch_name("exp/", "EXP-42");

        // First launch: new branch from origin/main, worktree at the layout path.
        let worktree = create_worktree(&clone, &branch, "origin/main", &url).unwrap();
        assert_eq!(worktree, worktree_path(&clone, "exp/EXP-42"));
        assert!(worktree.join(".git").exists());
        assert!(worktree.join("README.md").exists());

        // The checked-out branch keeps its slash.
        let head = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(&worktree)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "exp/EXP-42");

        // Relaunch: same issue → same worktree, no error (idempotent reuse).
        let again = create_worktree(&clone, &branch, "origin/main", &url).unwrap();
        assert_eq!(again, worktree);
    }

    /// A first run on an EMPTY repository seeds `main` on origin (a real,
    /// PR-able base), cuts its branch from it, and never seeds twice.
    #[test]
    fn an_empty_remote_is_seeded_then_left_alone() {
        let dir = temp_dir("seed-empty");
        let origin = dir.0.join("origin.git");
        git(&dir.0, &["init", "--quiet", "--bare", "-b", "main", origin.to_str().unwrap()]);
        let clone = clone_path(&dir.0.join("repos"), "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let url = TokenUrl::new("acme/web", "ghs_dead");

        assert!(seed_empty_remote(&clone, "main", &url).unwrap());
        let tip = |repo: &Path, name: &str| {
            let out = Command::new("git")
                .args(["rev-parse", "--verify", "--quiet", name])
                .current_dir(repo)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let seeded = tip(&origin, "refs/heads/main");
        assert!(!seeded.is_empty(), "origin got no main");
        assert_eq!(tip(&clone, "refs/remotes/origin/main"), seeded);
        assert_eq!(tip(&clone, "HEAD"), seeded, "the trunk checkout left unborn");

        let worktree = create_worktree(&clone, "exp/A-1", "origin/main", &url).unwrap();
        assert_eq!(tip(&worktree, "HEAD"), seeded);

        // Seeded (or ever non-empty) = a no-op, no second commit.
        assert!(!seed_empty_remote(&clone, "main", &url).unwrap());
        assert_eq!(tip(&origin, "refs/heads/main"), seeded);
    }

    /// A clone that knows no remote branch but whose origin has one (pushed
    /// since the empty clone) is fetched as usual, never overwritten.
    #[test]
    fn a_remote_that_filled_up_since_the_clone_is_not_seeded() {
        let dir = temp_dir("seed-filled");
        let origin = dir.0.join("origin.git");
        git(&dir.0, &["init", "--quiet", "--bare", "-b", "main", origin.to_str().unwrap()]);
        let clone = clone_path(&dir.0.join("repos"), "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let src = seed_origin(&dir.0);
        git(&src, &["push", "--quiet", origin.to_str().unwrap(), "main"]);

        let url = TokenUrl::new("acme/web", "ghs_dead");
        assert!(!seed_empty_remote(&clone, "main", &url).unwrap());
        fetch_base(&clone, "main", &url).unwrap();
        assert!(create_worktree(&clone, "exp/A-1", "origin/main", &url)
            .unwrap()
            .join("README.md")
            .exists());
    }

    /// EXP-478: reuse re-stamps the `.git` link file — the prune's launch
    /// grace reads its mtime, and an OLD worktree a relaunch just reclaimed
    /// must count as young again.
    #[test]
    fn reuse_refreshes_the_grace_stamp() {
        let dir = temp_dir("stamp");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");
        let clone = clone_path(&repos_root, "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let url = TokenUrl::new("acme/web", "ghs_dead");
        let worktree = create_worktree(&clone, "exp/EXP-42", "origin/main", &url).unwrap();

        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 60 * 24);
        let stamp = worktree.join(".git");
        fs::OpenOptions::new()
            .write(true)
            .open(&stamp)
            .unwrap()
            .set_modified(old)
            .unwrap();

        let reused = create_worktree(&clone, "exp/EXP-42", "origin/main", &url).unwrap();
        assert_eq!(reused, worktree);
        let mtime = fs::metadata(&stamp).unwrap().modified().unwrap();
        assert!(
            mtime.elapsed().unwrap() < std::time::Duration::from_secs(60),
            "reuse must refresh the stamp"
        );
        // The link file's content survives the touch (write without truncate).
        let content = fs::read_to_string(&stamp).unwrap();
        assert!(content.starts_with("gitdir:"), "clobbered: {content:?}");
    }

    /// EXP-357: the branch is checked out at a path that is NOT the layout
    /// path (here: a sibling worktree an agent `git checkout`ed onto the PR
    /// branch). `git worktree add` refuses that outright, which used to kill
    /// the whole run — a remotely started "Fix merge conflicts" then failed
    /// with nothing visible on the phone that started it.
    #[test]
    fn create_worktree_reuses_a_branch_checked_out_elsewhere() {
        let dir = temp_dir("elsewhere");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");
        let clone = clone_path(&repos_root, "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let url = TokenUrl::new("acme/web", "ghs_dead");

        // A worktree cut for ANOTHER issue, then switched onto exp/EXP-42 —
        // exactly the state that reproduced the bug.
        let sibling = create_worktree(&clone, "exp/EXP-41", "origin/main", &url).unwrap();
        git(&sibling, &["checkout", "--quiet", "-b", "exp/EXP-42"]);

        let reused = create_worktree(&clone, "exp/EXP-42", "origin/main", &url).unwrap();
        // canonicalize: git prints resolved paths (macOS /tmp → /private/tmp).
        assert_eq!(reused, sibling.canonicalize().unwrap());
        assert!(!worktree_path(&clone, "exp/EXP-42").exists());
    }

    /// REV-21: the EXP-357 agent behavior seen from the ORIGINAL issue's
    /// side — the agent in `.worktrees/exp-EXP-41` switched onto exp/EXP-42,
    /// then the user relaunches EXP-41. Blind layout-dir reuse would spawn
    /// the EXP-41 session with its cwd on exp/EXP-42, landing EXP-41's
    /// commits (and push) on EXP-42's branch and open PR.
    #[test]
    fn create_worktree_checks_the_branch_back_out_after_an_agent_switched_away() {
        let dir = temp_dir("reclaim");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");
        let clone = clone_path(&repos_root, "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let url = TokenUrl::new("acme/web", "ghs_dead");

        let worktree = create_worktree(&clone, "exp/EXP-41", "origin/main", &url).unwrap();
        git(&worktree, &["checkout", "--quiet", "-b", "exp/EXP-42"]);

        let reused = create_worktree(&clone, "exp/EXP-41", "origin/main", &url).unwrap();
        assert_eq!(reused, worktree);
        let head = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(&worktree)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "exp/EXP-41");
        // The stray branch survives as an ordinary ref — nothing is deleted.
        assert_eq!(rev(&clone, "exp/EXP-42"), rev(&clone, "exp/EXP-41"));
    }

    /// FEED-129: a RESUME keeps the layout dir where the agent left it — on
    /// another branch, with uncommitted changes git refuses to carry across
    /// a checkout — and reads the branch it is on; a launch still reclaims
    /// the dir (REV-21), and that checkout is the refusal the resume no
    /// longer makes.
    #[test]
    fn create_worktree_keeps_a_parked_dirty_worktree_for_a_resume() {
        let dir = temp_dir("keep-parked");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");
        let clone = clone_path(&repos_root, "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let url = TokenUrl::new("acme/web", "ghs_dead");
        let branch = "exp/session-1a2b3c4d";

        let worktree = create_worktree(&clone, branch, "origin/main", &url).unwrap();
        assert_eq!(carried_branch(&worktree, branch), None);
        // The agent moved to another branch, committed there, then edited
        // the same file again: the edit conflicts with a checkout back.
        git(&worktree, &["checkout", "--quiet", "-b", "exp/NEW-5"]);
        fs::write(worktree.join("README.md"), "on NEW-5\n").unwrap();
        git(&worktree, &["commit", "--quiet", "-am", "NEW-5 work"]);
        fs::write(worktree.join("README.md"), "uncommitted on NEW-5\n").unwrap();

        // EXP-1536 A: a fresh start never fails on it and never touches it:
        // it runs beside the dirty dir and asks first.
        let beside = create_worktree_noted(&clone, branch, "origin/main", &url, Parked::Reclaim).unwrap();
        assert_eq!(beside.path, worktree.with_file_name("exp-session-1a2b3c4d-2"));
        assert_eq!(worktree_head(&beside.path).as_deref(), Some(branch));
        assert!(beside.note.as_deref().unwrap().contains("exp/NEW-5 with uncommitted changes"));
        assert_eq!(fs::read_to_string(worktree.join("README.md")).unwrap(), "uncommitted on NEW-5\n");

        let kept = create_worktree_with(&clone, branch, "origin/main", &url, Parked::Keep).unwrap();
        assert_eq!(kept, worktree);
        assert_eq!(worktree_head(&worktree).as_deref(), Some("exp/NEW-5"));
        assert_eq!(
            fs::read_to_string(worktree.join("README.md")).unwrap(),
            "uncommitted on NEW-5\n"
        );
        assert_eq!(carried_branch(&worktree, branch).as_deref(), Some("exp/NEW-5"));

        // A detached HEAD is kept too, and carries nothing.
        git(&worktree, &["checkout", "--quiet", "--detach"]);
        let kept = create_worktree_with(&clone, branch, "origin/main", &url, Parked::Keep).unwrap();
        assert_eq!(kept, worktree);
        assert_eq!(carried_branch(&worktree, branch), None);
        // No worktree at all: nothing to carry either.
        assert_eq!(carried_branch(&dir.0.join("nowhere"), branch), None);
    }

    /// A clone of a fresh origin plus the url, for the leftover tests.
    fn leftover_clone(tag: &str) -> (TempDir, PathBuf, TokenUrl) {
        let dir = temp_dir(tag);
        let origin = seed_origin(&dir.0);
        let clone = clone_path(&dir.0.join("repos"), "acme/app");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(&dir.0, &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()]);
        (dir, clone, TokenUrl::new("acme/app", "ghs_dead"))
    }

    /// EXP-1542 (#FEED-169): a moved session's continuation finds the
    /// branch its old device pushed and continues it (a local branch at
    /// origin's tip, then the worktree checks it out, never `-b` from the
    /// base); a branch that never arrives gives up after the wait; a
    /// local branch is never reset.
    #[test]
    fn a_continuation_continues_the_branch_its_old_device_pushed() {
        let (dir, clone, url) = leftover_clone("continue");
        let origin = dir.0.join("origin-src");
        git(&origin, &["checkout", "--quiet", "-b", "exp/session-10272d04"]);
        fs::write(origin.join("moved.txt"), "work from the old device\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "moved work"]);
        git(&origin, &["checkout", "--quiet", "main"]);
        let zero = std::time::Duration::ZERO;
        assert!(continue_branch(&clone, "exp/session-10272d04", &url, zero, zero));
        let worktree = create_worktree(&clone, "exp/session-10272d04", "origin/main", &url).unwrap();
        assert!(worktree.join("moved.txt").exists());
        // Already local: kept as it is.
        assert!(continue_branch(&clone, "exp/session-10272d04", &url, zero, zero));
        // Never pushed: false once the wait runs out.
        assert!(!continue_branch(&clone, "exp/session-ffffffff", &url, zero, zero));
    }

    /// A ref origin lacks is answered `Some(false)` by ls-remote, never by a
    /// fetch that dies (the launch stall); one it has, `Some(true)`.
    #[test]
    fn origin_has_ref_asks_without_fetching() {
        let (_dir, clone, url) = leftover_clone("has-ref");
        assert_eq!(origin_has_ref(&clone, "refs/heads/main", Some(&url)), Some(true));
        assert_eq!(origin_has_ref(&clone, "refs/exp-wip/exp/session-0000", Some(&url)), Some(false));
        assert!(fetch_base_if_on_origin(&clone, "exp/session-0000", &url).is_err());
    }

    /// EXP-1542 (review): a branch this device already has (it ran the
    /// session before; it has a PR) is fast-forwarded to the tip the old
    /// device just handed off, never left stale; a local branch that
    /// DIVERGED from origin's is never reset.
    #[test]
    fn a_continuation_fast_forwards_a_stale_local_branch_never_a_diverged_one() {
        let rev = |cwd: &Path, rev: &str| {
            let out = Command::new("git").args(["rev-parse", rev]).current_dir(cwd).output().unwrap();
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let (dir, clone, url) = leftover_clone("continue-stale");
        let origin = dir.0.join("origin-src");
        let branch = "exp/session-5a1e0000";
        git(&origin, &["checkout", "--quiet", "-b", branch]);
        fs::write(origin.join("first.txt"), "first\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "first"]);
        let zero = std::time::Duration::ZERO;
        assert!(continue_branch(&clone, branch, &url, zero, zero));
        // The old device hands off a newer tip.
        fs::write(origin.join("second.txt"), "second\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "second"]);
        let tip = rev(&origin, "HEAD");
        assert!(continue_branch(&clone, branch, &url, zero, zero));
        assert_eq!(rev(&clone, &format!("refs/heads/{branch}")), tip);
        // A local commit of its own: diverged, kept.
        let side = dir.0.join("side");
        git(&clone, &["worktree", "add", "--quiet", side.to_str().unwrap(), branch]);
        fs::write(side.join("local.txt"), "local\n").unwrap();
        git(&side, &["add", "."]);
        git(&side, &["commit", "--quiet", "-m", "local"]);
        let local = rev(&side, "HEAD");
        git(&clone, &["worktree", "remove", "--force", side.to_str().unwrap()]);
        fs::write(origin.join("third.txt"), "third\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "third"]);
        assert!(continue_branch(&clone, branch, &url, zero, zero));
        assert_eq!(rev(&clone, &format!("refs/heads/{branch}")), local);
        git(&origin, &["checkout", "--quiet", "main"]);
    }

    /// #FEED-168 / #FEED-171 (matflow, exp-MA-1430): a second run on an
    /// issue whose first run's cleanup died after `.git` was gone (origin's
    /// files and a `node_modules` left) no longer fails with "already
    /// exists": the husk matches origin, so it is cleared and the worktree
    /// made in its place.
    #[test]
    fn a_husk_that_matches_origin_is_cleared_and_the_start_goes_on() {
        let (dir, clone, url) = leftover_clone("husk-clear");
        // `node_modules` is disposable only beside origin's package.json.
        let origin = dir.0.join("origin-src");
        fs::write(origin.join("package.json"), "{}\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "package"]);
        git(&clone, &["fetch", "--quiet", "origin"]);
        let first = create_worktree(&clone, "exp/MA-1430", "origin/main", &url).unwrap();
        fs::create_dir_all(first.join("node_modules/a/b/c")).unwrap();
        fs::write(first.join("node_modules/a/b/c/index.js"), "x").unwrap();
        fs::remove_file(first.join(".git")).unwrap();
        git(&clone, &["worktree", "prune"]);
        git(&clone, &["branch", "-D", "exp/MA-1430"]);

        let created = create_worktree_noted(&clone, "exp/MA-1430", "origin/main", &url, Parked::Reclaim).unwrap();
        assert_eq!(created.path, first);
        assert_eq!(created.note, None);
        assert_eq!(worktree_head(&first).as_deref(), Some("exp/MA-1430"));
        assert!(!first.join("node_modules").exists());
    }

    /// #1560 review: an untracked file in a folder merely NAMED like build
    /// output (`src/build/`) is work: the husk is kept and the run starts
    /// beside it.
    #[test]
    fn a_husk_with_work_in_a_build_named_folder_is_kept() {
        let (_dir, clone, url) = leftover_clone("husk-build-name");
        let first = create_worktree(&clone, "exp/MA-1431", "origin/main", &url).unwrap();
        fs::create_dir_all(first.join("src/build")).unwrap();
        fs::write(first.join("src/build/helpers.ts"), "export const mine = 1;\n").unwrap();
        fs::remove_file(first.join(".git")).unwrap();
        git(&clone, &["worktree", "prune"]);

        let created = create_worktree_noted(&clone, "exp/MA-1431", "origin/main", &url, Parked::Reclaim).unwrap();
        assert_eq!(created.path, first.with_file_name("exp-MA-1431-2"));
        assert!(created.note.unwrap().contains("`src/build/helpers.ts`"));
        assert_eq!(fs::read_to_string(first.join("src/build/helpers.ts")).unwrap(), "export const mine = 1;\n");
    }

    /// #FEED-168: a husk holding work origin does not have is never
    /// deleted: the run starts beside it with a question, and a relaunch
    /// reuses that same beside-path.
    #[test]
    fn a_husk_with_unpushed_work_is_kept_and_the_run_starts_beside_it() {
        let (_dir, clone, url) = leftover_clone("husk-keep");
        let first = create_worktree(&clone, "exp/MA-1430", "origin/main", &url).unwrap();
        fs::write(first.join("README.md"), "my unpushed edit\n").unwrap();
        fs::remove_file(first.join(".git")).unwrap();
        git(&clone, &["worktree", "prune"]);

        let created = create_worktree_noted(&clone, "exp/MA-1430", "origin/main", &url, Parked::Reclaim).unwrap();
        assert_eq!(created.path, first.with_file_name("exp-MA-1430-2"));
        assert_eq!(worktree_head(&created.path).as_deref(), Some("exp/MA-1430"));
        let note = created.note.unwrap();
        assert!(note.contains("`README.md`") && note.contains("exponential_show ask"), "{note}");
        assert_eq!(fs::read_to_string(first.join("README.md")).unwrap(), "my unpushed edit\n");

        let again = create_worktree_noted(&clone, "exp/MA-1430", "origin/main", &url, Parked::Reclaim).unwrap();
        assert_eq!(again.path, created.path);
        assert!(again.note.is_some(), "the question stands until the folder is dealt with");
    }

    /// The reclaim's `-b` leg: the agent detached the layout dir's HEAD and
    /// the branch is gone entirely — re-cut it from `base_ref` in place,
    /// mirroring what a fresh launch would do via `worktree add -b`.
    #[test]
    fn create_worktree_recuts_a_deleted_branch_inside_its_layout_dir() {
        let dir = temp_dir("recut");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");
        let clone = clone_path(&repos_root, "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let url = TokenUrl::new("acme/web", "ghs_dead");

        let worktree = create_worktree(&clone, "exp/EXP-41", "origin/main", &url).unwrap();
        git(&worktree, &["checkout", "--quiet", "--detach"]);
        git(&worktree, &["branch", "--quiet", "-D", "exp/EXP-41"]);

        let reused = create_worktree(&clone, "exp/EXP-41", "origin/main", &url).unwrap();
        assert_eq!(reused, worktree);
        let head = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(&worktree)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "exp/EXP-41");
        assert_eq!(rev(&worktree, "HEAD"), rev(&clone, "origin/main"));
    }

    /// Both directions at once: the layout dir is parked on a stray branch
    /// AND the requested branch is checked out at a sibling — git allows one
    /// checkout per branch, so EXP-357's honor-the-existing-checkout wins
    /// over reclaiming the layout dir.
    #[test]
    fn create_worktree_prefers_the_existing_checkout_over_a_stray_layout_dir() {
        let dir = temp_dir("stray-vs-elsewhere");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");
        let clone = clone_path(&repos_root, "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let url = TokenUrl::new("acme/web", "ghs_dead");

        let own = create_worktree(&clone, "exp/EXP-41", "origin/main", &url).unwrap();
        let sibling = create_worktree(&clone, "exp/EXP-43", "origin/main", &url).unwrap();
        // Free exp/EXP-41 from its own dir, then check it out at the sibling.
        git(&own, &["checkout", "--quiet", "-b", "exp/tmp"]);
        git(&sibling, &["checkout", "--quiet", "exp/EXP-41"]);

        let reused = create_worktree(&clone, "exp/EXP-41", "origin/main", &url).unwrap();
        assert_eq!(reused, sibling.canonicalize().unwrap());
        // The stray layout dir keeps its parked branch untouched.
        let head = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(&own)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "exp/tmp");
    }

    /// The one case that stays an error — but a readable one: the branch sits
    /// in the trunk clone, which the autopull engine owns.
    #[test]
    fn create_worktree_refuses_a_branch_checked_out_in_the_clone() {
        let dir = temp_dir("in-clone");
        let origin = seed_origin(&dir.0);
        let repos_root = dir.0.join("repos");
        let clone = clone_path(&repos_root, "acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let url = TokenUrl::new("acme/web", "ghs_dead");
        git(&clone, &["checkout", "--quiet", "-b", "exp/EXP-42"]);

        let err = create_worktree(&clone, "exp/EXP-42", "origin/main", &url).unwrap_err();
        assert!(err.detail.contains("main clone"), "detail: {}", err.detail);
    }

    /// Head of `ref` in `cwd` (short helper for tip comparisons).
    fn rev(cwd: &Path, reference: &str) -> String {
        let output = Command::new("git")
            .args(["rev-parse", reference])
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(output.status.success(), "rev-parse {reference} failed");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// A clone with the PR branch `exp/EXP-9` checked out in its worktree,
    /// plus the non-bare origin repo (committing there simulates remote-only
    /// commits — review suggestions, another device's push).
    fn seed_pr_branch_fixture(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let origin = seed_origin(dir);
        let clone = dir.join("clone");
        git(dir, &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()]);
        let url = TokenUrl::new("acme/web", "ghs_dead");
        let worktree = create_worktree(&clone, "exp/EXP-9", "origin/main", &url).unwrap();
        // Publish the branch so origin/exp/EXP-9 exists (like a coded PR).
        git(&worktree, &["push", "--quiet", "origin", "exp/EXP-9"]);
        (origin, clone, worktree)
    }

    #[test]
    fn ensure_branch_at_origin_fast_forwards_a_stale_local_branch() {
        let dir = temp_dir("ff");
        let (origin, clone, worktree) = seed_pr_branch_fixture(&dir.0);
        let url = TokenUrl::new("acme/web", "ghs_dead");

        // Equal tips: a no-op (the fresh-cut-from-origin case).
        ensure_branch_at_origin(&clone, &worktree, "exp/EXP-9", &url).unwrap();

        // Remote-only commit (a review suggestion committed on GitHub) —
        // the exact shape the force-with-lease push used to discard.
        git(&origin, &["checkout", "--quiet", "exp/EXP-9"]);
        fs::write(origin.join("review.txt"), "suggested change\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "review suggestion"]);
        fetch_base(&clone, "exp/EXP-9", &url).unwrap();
        assert_ne!(rev(&clone, "exp/EXP-9"), rev(&clone, "origin/exp/EXP-9"));

        // The guard fast-forwards the worktree's branch to the remote tip.
        ensure_branch_at_origin(&clone, &worktree, "exp/EXP-9", &url).unwrap();
        assert_eq!(rev(&clone, "exp/EXP-9"), rev(&clone, "origin/exp/EXP-9"));
        assert!(worktree.join("review.txt").exists());
    }

    #[test]
    fn ensure_branch_at_origin_refuses_local_only_commits() {
        let dir = temp_dir("refuse");
        let (origin, clone, worktree) = seed_pr_branch_fixture(&dir.0);
        let url = TokenUrl::new("acme/web", "ghs_dead");

        // A local-only commit (leftover unpushed work) …
        fs::write(worktree.join("wip.txt"), "unpushed\n").unwrap();
        git(&worktree, &["add", "."]);
        git(&worktree, &["commit", "--quiet", "-m", "local wip"]);
        let local_tip = rev(&clone, "exp/EXP-9");

        // … must refuse, whether the branch is strictly ahead …
        let err =
            ensure_branch_at_origin(&clone, &worktree, "exp/EXP-9", &url).unwrap_err();
        assert!(err.detail.contains("Push or delete"), "{err}");
        assert_eq!(rev(&clone, "exp/EXP-9"), local_tip, "local commit must survive");

        // … or fully diverged (remote grew a commit too).
        git(&origin, &["checkout", "--quiet", "exp/EXP-9"]);
        fs::write(origin.join("remote.txt"), "remote work\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "remote work"]);
        fetch_base(&clone, "exp/EXP-9", &url).unwrap();
        let err =
            ensure_branch_at_origin(&clone, &worktree, "exp/EXP-9", &url).unwrap_err();
        assert!(err.detail.contains("force-push"), "{err}");
        assert_eq!(rev(&clone, "exp/EXP-9"), local_tip, "local commit must survive");
    }

    /// REV-21 defense-in-depth: the fix-conflicts guard runs its ff-merge —
    /// and the run after it rebases + force-pushes — inside `worktree`, so a
    /// worktree parked on some OTHER branch must hard-fail up front instead
    /// of operating on the wrong branch. (`create_worktree` prevents this
    /// state on the launcher path; the guard keeps that assumption honest.)
    #[test]
    fn ensure_branch_at_origin_refuses_a_worktree_on_another_branch() {
        let dir = temp_dir("wrong-head");
        let (_origin, clone, worktree) = seed_pr_branch_fixture(&dir.0);
        let url = TokenUrl::new("acme/web", "ghs_dead");

        git(&worktree, &["checkout", "--quiet", "-b", "exp/OTHER"]);
        let err =
            ensure_branch_at_origin(&clone, &worktree, "exp/EXP-9", &url).unwrap_err();
        assert!(err.detail.contains("exp/OTHER"), "detail: {}", err.detail);
        assert!(err.detail.contains("wrong branch"), "detail: {}", err.detail);

        // Detached HEAD reads as such, not as a phantom branch.
        git(&worktree, &["checkout", "--quiet", "--detach"]);
        let err =
            ensure_branch_at_origin(&clone, &worktree, "exp/EXP-9", &url).unwrap_err();
        assert!(err.detail.contains("detached HEAD"), "detail: {}", err.detail);
    }

    #[test]
    fn local_excludes_hide_the_seed_files_from_git_add() {
        let dir = temp_dir("exclude");
        let origin = seed_origin(&dir.0);
        let clone = dir.0.join("clone");
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );

        ensure_local_excludes(&clone, &[".exp-mcp.json", "PROMPT.md"]).unwrap();
        // Idempotent — no duplicate lines on relaunch.
        ensure_local_excludes(&clone, &[".exp-mcp.json", "PROMPT.md"]).unwrap();
        let exclude = fs::read_to_string(clone.join(".git/info/exclude")).unwrap();
        assert_eq!(exclude.matches(".exp-mcp.json").count(), 1);
        assert_eq!(exclude.matches("PROMPT.md").count(), 1);

        // The real assertion: git itself must consider both files ignored —
        // a `git add -A` by the spawned claude can never stage the raw key.
        fs::write(clone.join(".exp-mcp.json"), "{\"secret\":true}").unwrap();
        fs::write(clone.join("PROMPT.md"), "seed").unwrap();
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&clone)
            .output()
            .unwrap();
        let listing = String::from_utf8_lossy(&status.stdout).into_owned();
        assert!(!listing.contains(".exp-mcp.json"), "not ignored: {listing}");
        assert!(!listing.contains("PROMPT.md"), "not ignored: {listing}");
    }

    fn git_status(cwd: &Path) -> String {
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(status.status.success());
        String::from_utf8_lossy(&status.stdout).into_owned()
    }

    /// FEED-22: a Claude Code agent worktree under `<clone>/.claude/worktrees/`
    /// must not dirty the trunk — or any linked session worktree, which
    /// shares the common `info/exclude`.
    #[test]
    fn trunk_excludes_hide_claude_agent_worktrees_from_status() {
        let dir = temp_dir("claude-worktrees");
        let origin = seed_origin(&dir.0);
        let clone = dir.0.join("clone");
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );

        ensure_trunk_excludes(&clone).unwrap();
        ensure_trunk_excludes(&clone).unwrap(); // idempotent on reuse
        let exclude = fs::read_to_string(clone.join(".git/info/exclude")).unwrap();
        assert_eq!(exclude.matches(CLAUDE_WORKTREES_DIR).count(), 1);

        // What Claude Code's `isolation: "worktree"` does: a real linked
        // worktree at `<clone>/.claude/worktrees/agent-<id>`.
        let agent = clone.join(".claude/worktrees/agent-abc123");
        fs::create_dir_all(clone.join(".claude/worktrees")).unwrap();
        git(
            &clone,
            &["worktree", "add", "--quiet", "-b", "agent-abc123", agent.to_str().unwrap()],
        );
        assert!(agent.join(".git").exists());
        assert_eq!(git_status(&clone), "", "trunk dirtied by the agent worktree");

        // A session worktree of the same clone is covered by the shared
        // common git dir — the agent nests its worktrees there too.
        let session = dir.0.join("clone.worktrees").join("exp-FEED-22");
        fs::create_dir_all(session.parent().unwrap()).unwrap();
        git(
            &clone,
            &["worktree", "add", "--quiet", "-b", "exp/FEED-22", session.to_str().unwrap()],
        );
        fs::create_dir_all(session.join(".claude/worktrees/agent-def456")).unwrap();
        fs::write(session.join(".claude/worktrees/agent-def456/.git"), "gitdir: x").unwrap();
        assert_eq!(git_status(&session), "", "session worktree dirtied");

        // Only the worktrees subdir is hidden: a new `.claude/` config file
        // still shows up for the user to commit.
        fs::write(clone.join(".claude/settings.json"), "{}").unwrap();
        assert_eq!(git_status(&clone).trim(), "?? .claude/");
    }

    #[test]
    fn ensure_ignored_covers_linked_worktrees_via_the_common_git_dir() {
        let dir = temp_dir("ignored-worktree");
        let origin = seed_origin(&dir.0);
        let clone = dir.0.join("clone");
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let worktree = dir.0.join("wt");
        git(
            &clone,
            &["worktree", "add", "--quiet", "-b", "exp/EXP-1", worktree.to_str().unwrap()],
        );

        // A linked worktree's `.git` is a FILE — `ensure_local_excludes`
        // would silently no-op here; the EXP-474 guard must not.
        ensure_ignored(&worktree, &[".exp-mcp.json"]).unwrap();
        // Idempotent — no duplicate lines on relaunch.
        ensure_ignored(&worktree, &[".exp-mcp.json"]).unwrap();
        let exclude = fs::read_to_string(clone.join(".git/info/exclude")).unwrap();
        assert_eq!(exclude.matches(".exp-mcp.json").count(), 1);

        fs::write(worktree.join(".exp-mcp.json"), "{\"secret\":true}").unwrap();
        let listing = git_status(&worktree);
        assert!(!listing.contains(".exp-mcp.json"), "not ignored: {listing}");
    }

    #[test]
    fn ensure_ignored_from_a_subdirectory_targets_that_directory() {
        let dir = temp_dir("ignored-subdir");
        let origin = seed_origin(&dir.0);
        let clone = dir.0.join("clone");
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let sub = clone.join("sub");
        fs::create_dir_all(&sub).unwrap();

        ensure_ignored(&sub, &[".exp-mcp.json"]).unwrap();

        fs::write(sub.join(".exp-mcp.json"), "{\"secret\":true}").unwrap();
        let listing = git_status(&clone);
        assert!(!listing.contains(".exp-mcp.json"), "not ignored: {listing}");
    }

    #[test]
    fn ensure_ignored_is_a_noop_outside_any_repo() {
        // The repo-less action-scratch flow: nothing can `git add` there, so
        // the guard passes without materializing anything.
        let dir = temp_dir("ignored-norepo");
        ensure_ignored(&dir.0, &[".exp-mcp.json"]).unwrap();
        assert!(!dir.0.join(".git").exists());
        assert!(fs::read_dir(&dir.0).unwrap().next().is_none(), "dir no longer empty");
    }

    #[test]
    fn ensure_ignored_fails_when_a_committed_gitignore_reincludes_the_file() {
        let dir = temp_dir("ignored-reinclude");
        let origin = seed_origin(&dir.0);
        // A committed `!` re-include outranks `.git/info/exclude` in git's
        // precedence — the guard must refuse the launch, not leak the key.
        fs::write(origin.join(".gitignore"), "!.exp-mcp.json\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "reinclude"]);
        let clone = dir.0.join("clone");
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );

        let err = ensure_ignored(&clone, &[".exp-mcp.json"]).unwrap_err();
        assert!(err.detail.contains("re-includes"), "wrong detail: {}", err.detail);
    }

    #[test]
    fn ensure_ignored_fails_when_the_file_is_already_tracked() {
        let dir = temp_dir("ignored-tracked");
        let origin = seed_origin(&dir.0);
        // Pins the check-ignore/index interaction: a TRACKED path is never
        // ignored, whatever the exclude patterns say — so a repo that already
        // carries `.exp-mcp.json` (a past leak) blocks the launch until
        // `git rm --cached`.
        fs::write(origin.join(".exp-mcp.json"), "{\"stale\":true}").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "--quiet", "-m", "tracked"]);
        let clone = dir.0.join("clone");
        git(
            &dir.0,
            &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );

        let err = ensure_ignored(&clone, &[".exp-mcp.json"]).unwrap_err();
        assert!(err.detail.contains("git rm --cached"), "wrong detail: {}", err.detail);
    }

    #[test]
    fn shared_cargo_target_dir_sits_beside_the_worktrees_dir() {
        let clone = PathBuf::from("/home/u/Exponential/repos/acme/web");
        assert_eq!(
            shared_cargo_target_dir(&clone),
            PathBuf::from("/home/u/Exponential/repos/acme/web.cargo-target")
        );
    }

    /// A clone with two session worktrees (`exp/EXP-1` with an ignored junk
    /// dir, `exp/EXP-2` with an untracked file) — the landed-prune semantics
    /// over such trees live in [`crate::prune`]'s own tests.
    fn seed_worktrees_fixture(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let origin = seed_origin(dir);
        let clone = dir.join("clone");
        git(dir, &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()]);
        let url = TokenUrl::new("acme/web", "ghs_dead");
        let first = create_worktree(&clone, "exp/EXP-1", "origin/main", &url).unwrap();
        let second = create_worktree(&clone, "exp/EXP-2", "origin/main", &url).unwrap();
        ensure_local_excludes(&clone, &["junk-cache/"]).unwrap();
        fs::create_dir_all(first.join("junk-cache")).unwrap();
        fs::write(first.join("junk-cache/blob.o"), "artifacts").unwrap();
        fs::write(second.join("wip.txt"), "not committed").unwrap();
        (clone, first, second)
    }

    #[test]
    fn list_worktrees_reports_trunk_first_with_branches() {
        let dir = temp_dir("list");
        let (clone, merged, dirty) = seed_worktrees_fixture(&dir.0);
        let entries = list_worktrees(&clone).unwrap();
        assert_eq!(entries.len(), 3);
        // canonicalize: git prints resolved paths (macOS /tmp → /private/tmp).
        assert_eq!(entries[0].path, clone.canonicalize().unwrap());
        assert_eq!(entries[0].branch.as_deref(), Some("main"));
        let branches: Vec<_> = entries[1..].iter().map(|e| e.branch.clone()).collect();
        assert!(branches.contains(&Some("exp/EXP-1".into())), "{branches:?}");
        assert!(branches.contains(&Some("exp/EXP-2".into())), "{branches:?}");
        assert!(entries.iter().any(|e| e.path == merged.canonicalize().unwrap()));
        assert!(entries.iter().any(|e| e.path == dirty.canonicalize().unwrap()));
    }

    #[test]
    fn token_url_bare_and_credential_forms() {
        let url = TokenUrl::new("acme/web", "ghs_secret123");
        assert_eq!(url.bare(), "https://github.com/acme/web.git");
        assert_eq!(url.full_name(), "acme/web");
        assert_eq!(
            url.credential_file_contents(),
            "username=x-access-token\npassword=ghs_secret123\n"
        );
    }
}
