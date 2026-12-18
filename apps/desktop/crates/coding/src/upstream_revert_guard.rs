//! #FEED-349: a session commit never silently puts back OLDER versions of
//! files upstream changed since the branch's earlier base.
//!
//! The incident: a session branched off `origin/master` at O, worked, and
//! later "moved onto" the newer master N with `git add -A && git reset
//! --soft origin/master && git commit`. A soft reset moves `HEAD` but keeps
//! the index, and the index still held O's version of every file the
//! session never touched, so the one commit on N quietly reverted ~50
//! files of other merged PRs (and deleted the ones they added).
//!
//! The device installs a `pre-commit` hook in each session clone
//! ([`ensure_installed`], from the launcher's worktree prepare): it finds
//! the bases the branch stood on before (`ORIG_HEAD` and the branch and
//! `HEAD` reflogs, each met with `origin/<base>`), and refuses a commit
//! whose staged state of a path equals an earlier base's while upstream
//! changed that path since (a modified file back to O's text, an upstream
//! addition deleted, an upstream deletion re-added). A path whose staged
//! state equals upstream's CURRENT one (or the merge's other parent's) is
//! never a revert (#FEED-408: upstream added a line and removed it again,
//! so its current text equals the old base's). Ordinary commits,
//! rebases and merges onto a newer base never match. `EXP_ALLOW_UPSTREAM_REVERT=1`
//! (or `--no-verify`) lets an intended revert through. A repository hook
//! of the same name is never replaced.

use std::io;
use std::path::Path;

/// The line that marks the hook as the device's (re-written on change, a
/// foreign `pre-commit` is left alone).
pub const HOOK_MARKER: &str = "# exponential-upstream-revert-guard";

/// Whether `branch` is safe to embed in the shell script (a plain ref name).
fn plain_branch(branch: &str) -> bool {
    !branch.is_empty()
        && !branch.starts_with('-')
        && !branch.contains("..")
        && branch.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

/// The `pre-commit` hook guarding against upstream reverts, comparing
/// against `refs/remotes/origin/<default_branch>`.
pub fn hook_script(default_branch: &str) -> String {
    format!(
        r#"#!/bin/sh
{HOOK_MARKER} v2 (#FEED-349, #FEED-408), installed by the Exponential device.
# Refuses a commit that puts back the version of a file an EARLIER base of
# this branch had, where upstream changed that file since (the index after
# `git reset --soft` onto a newer base still holds the old base's files).
[ -n "$EXP_ALLOW_UPSTREAM_REVERT" ] && exit 0
upstream=refs/remotes/origin/{default_branch}
git rev-parse -q --verify "$upstream^{{commit}}" >/dev/null 2>&1 || exit 0
head=$(git rev-parse -q --verify 'HEAD^{{commit}}' 2>/dev/null) || exit 0
mb=$(git merge-base "$head" "$upstream" 2>/dev/null) || exit 0
branch=$(git symbolic-ref -q HEAD 2>/dev/null)
olds=$( {{
  git rev-parse -q --verify 'ORIG_HEAD^{{commit}}' 2>/dev/null
  [ -n "$branch" ] && git log -g --format=%H -n 50 "$branch" -- 2>/dev/null
  git log -g --format=%H -n 50 HEAD -- 2>/dev/null
}} | sort -u | while read -r tip; do git merge-base "$tip" "$upstream" 2>/dev/null; done | sort -u)
[ -n "$olds" ] || exit 0
staged=$(git diff --cached --name-only --no-renames "$head" -- 2>/dev/null)
[ -n "$staged" ] || exit 0
state() {{ git rev-parse -q --verify "$1" 2>/dev/null || echo absent; }}
merging=$(git rev-parse -q --verify 'MERGE_HEAD^{{commit}}' 2>/dev/null)
hits=""
for old in $olds; do
  [ "$old" = "$mb" ] && continue
  git merge-base --is-ancestor "$old" "$mb" 2>/dev/null || continue
  changed=$(git diff --name-only --no-renames "$old" "$mb" -- 2>/dev/null)
  [ -n "$changed" ] || continue
  found=$(printf '%s\n' "$staged" | while IFS= read -r path; do
    [ -n "$path" ] || continue
    printf '%s\n' "$changed" | grep -Fxq -- "$path" || continue
    now=$(state ":$path")
    [ "$now" = "$(state "$old:$path")" ] || continue
    # #FEED-408: upstream changed the path and changed it back (a quarantine
    # added, then removed): its current version IS the old one, nothing reverts.
    [ "$now" = "$(state "$upstream:$path")" ] && continue
    [ -n "$merging" ] && [ "$now" = "$(state "$merging:$path")" ] && continue
    printf '  %s\n' "$path"
  done)
  if [ -n "$found" ]; then
    hits="$found"
    base=$(git rev-parse --short "$old")
    break
  fi
done
[ -n "$hits" ] || exit 0
count=$(printf '%s\n' "$hits" | wc -l | tr -d ' ')
cat >&2 <<EOF
exponential: commit refused: it puts back the older version of $count file(s)
that upstream changed after $base, a base this branch stood on before:
$hits
This is what \`git reset --soft\` onto a newer base does: the index keeps the
old base's files. Take upstream's version of files you did not change:
  git restore --source=HEAD --staged --worktree -- <path>...
(move your own edits onto a new base with \`git rebase\` or \`git merge\`).
An intended revert: EXP_ALLOW_UPSTREAM_REVERT=1 git commit ...
EOF
exit 1
"#
    )
}

/// Install (or refresh) the guard as `<clone>/.git/hooks/pre-commit`.
/// `Ok(false)` = not installed: an unexpected layout, a branch name that is
/// not a plain ref, or a repository hook already there.
pub fn ensure_installed(clone: &Path, default_branch: &str) -> io::Result<bool> {
    let git_dir = clone.join(".git");
    if !git_dir.is_dir() || !plain_branch(default_branch) {
        return Ok(false);
    }
    let hooks = git_dir.join("hooks");
    std::fs::create_dir_all(&hooks)?;
    // #EXP-2231: a sandbox's git dir is a teammate's to write: never a link
    // out of it, never a file through one.
    let sandboxed = terminal::process::sandbox_root_of(&git_dir).is_some();
    if sandboxed && crate::git_space::confine(&git_dir, hooks.clone()).is_none() {
        return Err(io::Error::other("the git dir's hooks/ leads out of the sandbox"));
    }
    let hook = hooks.join("pre-commit");
    let script = hook_script(default_branch);
    match std::fs::symlink_metadata(&hook) {
        Ok(meta) if !meta.file_type().is_file() => return Ok(false),
        Ok(_) => {
            let current = crate::git_space::read_file(&hook)?;
            if !current.contains(HOOK_MARKER) {
                return Ok(false);
            }
            if current == script {
                return Ok(true);
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    crate::git_space::write_file(&hook, script.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if std::fs::symlink_metadata(&hook)?.file_type().is_file() {
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(true)
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::{Command, Output};

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("exp-feed349-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    fn run(cwd: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut command = Command::new("git");
        command
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", cwd)
            .env_remove("EXP_ALLOW_UPSTREAM_REVERT");
        for (key, value) in env {
            command.env(key, value);
        }
        command.output().unwrap()
    }

    fn git(cwd: &Path, args: &[&str]) -> String {
        let out = run(cwd, args, &[]);
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        std::fs::write(dir.join(rel), text).unwrap();
    }

    /// An upstream with `a.txt` + `shared.txt`, a clone with the guard and a
    /// session branch cut from the first base O, with one commit of its own
    /// (`mine.txt`); then upstream moves to N (changes `shared.txt`, adds
    /// `added.txt`) and the clone fetches it.
    fn incident(tag: &str) -> (TempDir, PathBuf) {
        let root = temp_dir(tag);
        let upstream = root.0.join("upstream");
        std::fs::create_dir_all(&upstream).unwrap();
        git(&upstream, &["init", "-q", "-b", "master"]);
        write(&upstream, "a.txt", "a\n");
        write(&upstream, "shared.txt", "old\n");
        git(&upstream, &["add", "-A"]);
        git(&upstream, &["commit", "-q", "-m", "O"]);
        let clone = root.0.join("clone");
        git(&root.0, &["clone", "-q", upstream.to_str().unwrap(), "clone"]);
        assert!(ensure_installed(&clone, "master").unwrap());
        git(&clone, &["checkout", "-q", "-b", "exp/session", "origin/master"]);
        write(&clone, "mine.txt", "mine\n");
        git(&clone, &["add", "-A"]);
        git(&clone, &["commit", "-q", "-m", "WIP"]);
        write(&upstream, "shared.txt", "new from another PR\n");
        write(&upstream, "added.txt", "added by another PR\n");
        git(&upstream, &["add", "-A"]);
        git(&upstream, &["commit", "-q", "-m", "N"]);
        git(&clone, &["fetch", "-q", "origin"]);
        (root, clone)
    }

    #[test]
    fn soft_reset_onto_a_newer_base_is_refused() {
        let (_root, clone) = incident("soft");
        write(&clone, "mine.txt", "mine, finished\n");
        // The incident's exact command.
        git(&clone, &["add", "-A"]);
        git(&clone, &["reset", "-q", "--soft", "origin/master"]);
        let out = run(&clone, &["commit", "-q", "-m", "squashed"], &[]);
        assert!(!out.status.success(), "the reverting commit went through");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("shared.txt"), "{stderr}");
        assert!(stderr.contains("added.txt"), "{stderr}");
        assert!(!stderr.contains("mine.txt"), "{stderr}");
        assert_eq!(git(&clone, &["rev-parse", "HEAD"]), git(&clone, &["rev-parse", "origin/master"]));
        // The fix the message names lets the commit through with only the
        // session's own file.
        git(&clone, &["restore", "--source=HEAD", "--staged", "--worktree", "--", "shared.txt", "added.txt"]);
        git(&clone, &["commit", "-q", "-m", "squashed"]);
        assert_eq!(git(&clone, &["diff", "--name-only", "origin/master", "HEAD"]), "mine.txt");
    }

    #[test]
    fn rebase_and_ordinary_commits_pass() {
        let (_root, clone) = incident("rebase");
        git(&clone, &["rebase", "-q", "origin/master"]);
        write(&clone, "mine.txt", "mine, finished\n");
        write(&clone, "a.txt", "a, edited by the session\n");
        git(&clone, &["add", "-A"]);
        git(&clone, &["commit", "-q", "-m", "more"]);
        // The session reverting its OWN earlier change is no upstream revert.
        git(&clone, &["rm", "-q", "mine.txt"]);
        git(&clone, &["commit", "-q", "-m", "drop mine"]);
    }

    #[test]
    fn an_intended_revert_passes_with_the_override() {
        let (_root, clone) = incident("override");
        git(&clone, &["add", "-A"]);
        git(&clone, &["reset", "-q", "--soft", "origin/master"]);
        let out = run(&clone, &["commit", "-q", "-m", "revert"], &[("EXP_ALLOW_UPSTREAM_REVERT", "1")]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    /// #FEED-408: upstream changed `shared.txt` (N, a quarantine added) and
    /// changed it back (a quarantine removed); a hand-concluded merge that
    /// stages upstream's current text, which equals the old base O's, is no
    /// revert.
    #[test]
    fn a_merge_of_a_change_upstream_undid_passes() {
        let (root, clone) = incident("undone");
        git(&clone, &["merge", "-q", "--no-edit", "origin/master"]);
        let upstream = root.0.join("upstream");
        write(&upstream, "shared.txt", "old\n");
        write(&upstream, "other.txt", "another PR\n");
        git(&upstream, &["add", "-A"]);
        git(&upstream, &["commit", "-q", "-m", "M"]);
        git(&clone, &["fetch", "-q", "origin"]);
        write(&clone, "mine.txt", "mine, more\n");
        git(&clone, &["commit", "-q", "-am", "more"]);
        let merge = run(&clone, &["merge", "-q", "--no-commit", "origin/master"], &[]);
        assert!(merge.status.success(), "{}", String::from_utf8_lossy(&merge.stderr));
        let out = run(&clone, &["commit", "-q", "--no-edit"], &[]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(git(&clone, &["rev-parse", "HEAD:shared.txt"]), git(&clone, &["rev-parse", "origin/master:shared.txt"]));
    }

    #[test]
    fn a_repository_hook_is_never_replaced() {
        let root = temp_dir("foreign");
        git(&root.0, &["init", "-q"]);
        let hook = root.0.join(".git/hooks/pre-commit");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\nexit 0\n").unwrap();
        assert!(!ensure_installed(&root.0, "master").unwrap());
        assert_eq!(std::fs::read_to_string(&hook).unwrap(), "#!/bin/sh\nexit 0\n");
        assert!(!ensure_installed(&root.0, "$(rm -rf /)").unwrap());
        std::fs::remove_file(&hook).unwrap();
        assert!(ensure_installed(&root.0, "main").unwrap());
        assert!(ensure_installed(&root.0, "master").unwrap());
        assert!(std::fs::read_to_string(&hook).unwrap().contains("refs/remotes/origin/master\n"));
    }
}
