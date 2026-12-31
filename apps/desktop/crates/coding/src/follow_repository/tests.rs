use super::*;
use std::fs;
use std::process::Command;

/// A real project at two addresses: `old/acme/web.git` (what the shared
/// checkout's `origin` is) and `new/team/web.git`, a copy of it.
struct World {
    dir: PathBuf,
    clone: PathBuf,
    old: PathBuf,
    new: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn try_git(cwd: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text.trim().to_string())
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let (ok, text) = try_git(cwd, args);
    assert!(ok, "git {args:?} in {}: {text}", cwd.display());
    text
}

fn commit(cwd: &Path, file: &str, text: &str) -> String {
    fs::write(cwd.join(file), text).unwrap();
    git(cwd, &["add", file]);
    git(cwd, &["commit", "--quiet", "-m", file]);
    git(cwd, &["rev-parse", "HEAD"])
}

fn tip(repo: &Path, branch: &str) -> Option<String> {
    let (ok, text) = try_git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]);
    ok.then_some(text)
}

const OPEN: &str = "exp/session-aaaa1111";
const OTHER: &str = "exp/session-bbbb2222";

impl World {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("exp-follow-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let seed = dir.join("seed");
        fs::create_dir_all(&seed).unwrap();
        git(&seed, &["init", "--quiet", "-b", "main"]);
        commit(&seed, "README.md", "seed\n");
        let old = dir.join("old/acme/web.git");
        let new = dir.join("new/team/web.git");
        for bare in [&old, &new] {
            fs::create_dir_all(bare.parent().unwrap()).unwrap();
        }
        git(&dir, &["clone", "--quiet", "--bare", "seed", old.to_str().unwrap()]);
        let clone = dir.join("repos/acme/web");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        git(&dir, &["clone", "--quiet", old.to_str().unwrap(), clone.to_str().unwrap()]);
        git(&dir, &["clone", "--quiet", "--bare", old.to_str().unwrap(), new.to_str().unwrap()]);
        Self { dir, clone, old, new }
    }

    /// A chat's worktree on `branch`, with one commit pushed to the old
    /// address and copied to the new one.
    fn chat(&self, branch: &str) -> PathBuf {
        let worktree = worktree_path(&self.clone, branch);
        fs::create_dir_all(worktree.parent().unwrap()).unwrap();
        git(&self.clone, &["worktree", "add", "--quiet", "-b", branch, worktree.to_str().unwrap(), "origin/main"]);
        commit(&worktree, &format!("{}.txt", &branch[12..]), "pushed\n");
        git(&worktree, &["push", "--quiet", "origin", branch]);
        self.copy(branch);
        worktree
    }

    fn copy(&self, branch: &str) {
        git(&self.old, &["push", "--quiet", "--force", self.new.to_str().unwrap(), &format!("{branch}:{branch}")]);
    }

    fn follow(&self, worktree: &Path, branch: &str) -> Result<Followed, GitError> {
        self.follow_to(worktree, branch, &self.new)
    }

    fn follow_to(&self, worktree: &Path, branch: &str, new: &Path) -> Result<Followed, GitError> {
        follow(&FollowRequest {
            clone: &self.clone,
            worktree,
            recorded_repo: Some("acme/web"),
            branch,
            base: "main",
            default_branch: "main",
            address: new.to_str().unwrap(),
            url: &TokenUrl::new("team/web", "t0k"),
            previous: None,
            again: false,
            catch_up: false,
        })
    }

    fn origin(&self, cwd: &Path) -> (String, String) {
        (git(cwd, &["remote", "get-url", "origin"]), git(cwd, &["remote", "get-url", "--push", "origin"]))
    }

    fn old_both(&self) -> (String, String) {
        let old = self.old.to_str().unwrap().to_string();
        (old.clone(), old)
    }

    fn new_both(&self) -> (String, String) {
        let new = self.new.to_str().unwrap().to_string();
        (new.clone(), new)
    }

    /// The next resume of a chat that follows already.
    fn follow_again(&self, worktree: &Path, branch: &str) -> Result<Followed, GitError> {
        follow(&FollowRequest {
            clone: &self.clone,
            worktree,
            recorded_repo: Some("acme/web"),
            branch,
            base: "main",
            default_branch: "main",
            address: self.new.to_str().unwrap(),
            url: &TokenUrl::new("team/web", "t0k"),
            previous: None,
            again: true,
            catch_up: false,
        })
    }

    /// Every ref but the ones `origin` fills in, HEAD and the changed files.
    fn state(&self, worktree: &Path) -> String {
        let refs = git(&self.clone, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/exp-kept"]);
        let head = git(worktree, &["rev-parse", "HEAD"]);
        format!("{refs}\n{head}\n{}", git(worktree, &["status", "--porcelain"]))
    }
}

/// The whole promise: a shared checkout, an open branch, an unpushed commit
/// and uncommitted files. The one chat fetches and pushes at the new address,
/// nothing of it is touched, and the other chat and the checkout stay.
#[test]
fn one_chat_follows_and_everything_else_stays() {
    let world = World::new("one");
    let mine = world.chat(OPEN);
    let other = world.chat(OTHER);
    let pushed = git(&mine, &["rev-parse", "HEAD"]);
    let unpushed = commit(&mine, "later.txt", "not pushed\n");
    fs::write(mine.join("README.md"), "being edited\n").unwrap();
    fs::write(mine.join("draft.txt"), "untracked\n").unwrap();
    let before = world.state(&mine);

    let done = world.follow(&mine, OPEN).unwrap();
    assert_eq!(done.created, CreatedWorktree { path: mine.clone(), note: None });
    assert_eq!(world.state(&mine), before, "commits, branches and files are as they were");
    assert_eq!(fs::read_to_string(mine.join("README.md")).unwrap(), "being edited\n");
    assert_eq!(world.origin(&mine), world.new_both());
    assert_eq!(world.origin(&other), world.old_both());
    assert_eq!(world.origin(&world.clone), world.old_both());
    assert_eq!(followed_address(&mine).as_deref(), world.new.to_str());
    assert_eq!(followed_address(&other), None);
    assert_eq!(tip(&world.new, OPEN).as_deref(), Some(pushed.as_str()), "following pushes nothing");

    // The agent's own `git push` and `git fetch` go there, by name.
    git(&mine, &["push", "--quiet", "origin", OPEN]);
    assert_eq!(tip(&world.new, OPEN), Some(unpushed));
    assert_eq!(tip(&world.old, OPEN), Some(pushed));
    git(&mine, &["fetch", "--quiet", "origin"]);
    let others = commit(&other, "more.txt", "more\n");
    git(&other, &["push", "--quiet", "origin", OTHER]);
    assert_eq!(tip(&world.old, OTHER), Some(others));

    // The next resume finds it done, also when the address does not answer.
    let away = world.dir.join("away.git");
    fs::rename(&world.new, &away).unwrap();
    world.follow(&mine, OPEN).unwrap();
    fs::rename(&away, &world.new).unwrap();
    assert_eq!(world.origin(&mine), world.new_both());

    // The board moved back: the redirect goes, nothing else.
    let before = world.state(&mine);
    unfollow(&mine).unwrap();
    unfollow(&mine).unwrap();
    assert_eq!(world.origin(&mine), world.old_both());
    assert_eq!(followed_address(&mine), None);
    assert_eq!(world.state(&mine), before);
}

/// A branch that only the old address has: its pushed commits are in the
/// local branch, so `origin/<branch>` stops claiming they are at the new one.
#[test]
fn a_branch_the_new_address_lacks_counts_as_unpushed() {
    let world = World::new("lacks");
    let mine = world.chat(OPEN);
    git(&world.new, &["update-ref", "-d", &head_ref(OPEN)]);
    let head = git(&mine, &["rev-parse", "HEAD"]);
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(git(&mine, &["rev-parse", "HEAD"]), head);
    assert_eq!(rev(&mine, &tracking_ref(OPEN)), None);
    git(&mine, &["push", "--quiet", "origin", OPEN]);
    assert_eq!(tip(&world.new, OPEN), Some(head));
}

/// A commit only the outdated `origin/<branch>` still names is kept.
#[test]
fn a_commit_only_the_old_address_had_is_kept() {
    let world = World::new("kept");
    let mine = world.chat(OPEN);
    let rewritten = git(&mine, &["rev-parse", "HEAD"]);
    git(&mine, &["commit", "--quiet", "--amend", "-m", "again"]);
    let head = git(&mine, &["rev-parse", "HEAD"]);
    git(&world.new, &["update-ref", "-d", &head_ref(OPEN)]);
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(git(&mine, &["rev-parse", "HEAD"]), head);
    let kept = git(&mine, &["for-each-ref", "--format=%(objectname)", KEPT_PREFIX]);
    assert_eq!(kept, rewritten);
}

/// A branch rewritten here since its last push is as unpushed as before.
#[test]
fn a_branch_rewritten_here_still_follows() {
    let world = World::new("rewritten");
    let mine = world.chat(OPEN);
    git(&mine, &["commit", "--quiet", "--amend", "-m", "again"]);
    let head = git(&mine, &["rev-parse", "HEAD"]);
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(git(&mine, &["rev-parse", "HEAD"]), head);
    assert_eq!(world.origin(&mine), world.new_both());
}

/// Whatever is in doubt leaves the chat where it was, with its error to log.
#[test]
fn a_doubt_changes_nothing() {
    let world = World::new("doubt");
    let mine = world.chat(OPEN);
    commit(&mine, "mine.txt", "mine\n");
    fs::write(mine.join("draft.txt"), "untracked\n").unwrap();
    let before = world.state(&mine);
    let stays = |new: &Path, why: &str| {
        let err = world.follow_to(&mine, OPEN, new).expect_err(why);
        assert!(err.to_string().contains(why), "{why}: {err}");
        assert_eq!(world.origin(&mine), world.old_both(), "{why}");
        assert_eq!(followed_address(&mine), None, "{why}");
        assert_eq!(world.state(&mine), before, "{why}");
    };

    // Nobody there.
    stays(&world.dir.join("new/team/gone.git"), "ls-remote");

    // Another project.
    let foreign = world.dir.join("foreign");
    fs::create_dir_all(&foreign).unwrap();
    git(&foreign, &["init", "--quiet", "-b", "main"]);
    commit(&foreign, "other.md", "another project\n");
    stays(&foreign, "another project");

    // Somebody else's commits on the branch there.
    let theirs = world.dir.join("theirs");
    git(&world.dir, &["clone", "--quiet", "--branch", OPEN, world.new.to_str().unwrap(), "theirs"]);
    commit(&theirs, "theirs.txt", "theirs\n");
    git(&theirs, &["push", "--quiet", "origin", OPEN]);
    stays(&world.new, "other commits there");
    git(&world.new, &["update-ref", &head_ref(OPEN), &tip(&world.old, OPEN).unwrap()]);

    // The checkout is not the recorded repository's.
    let old = world.old.to_str().unwrap();
    git(&world.clone, &["remote", "set-url", "origin", &format!("{old}/")]);
    assert!(world.follow(&mine, OPEN).unwrap_err().detail.contains("plain repository address"));
    git(&world.clone, &["remote", "set-url", "origin", world.new.parent().unwrap().join("else.git").to_str().unwrap()]);
    assert!(world.follow(&mine, OPEN).unwrap_err().detail.contains("not the recorded repository"));
    git(&world.clone, &["remote", "set-url", "origin", old]);

    // A push address of the person's own wins over ours: taken off again.
    git(&world.clone, &["config", "remote.origin.pushurl", "/elsewhere.git"]);
    let err = world.follow(&mine, OPEN).unwrap_err();
    assert!(err.detail.contains("sends origin elsewhere"), "{err}");
    assert_eq!(followed_address(&mine), None);
    git(&world.clone, &["config", "--unset", "remote.origin.pushurl"]);
    assert_eq!(world.origin(&mine), world.old_both());
    assert_eq!(world.state(&mine), before);

    // And with the doubts gone it follows.
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(world.origin(&mine), world.new_both());
}

/// A worktree the cleanup removed comes back at the same path: on its own
/// branch while that stands, else on what the new address has, else on what
/// was pushed to the old one.
#[test]
fn a_reclaimed_worktree_comes_back_following() {
    let world = World::new("reclaimed");
    let mine = world.chat(OPEN);
    let unpushed = commit(&mine, "later.txt", "not pushed\n");
    let remove = || git(&world.clone, &["worktree", "remove", "--force", mine.to_str().unwrap()]);
    let drop_branch = || git(&world.clone, &["branch", "--quiet", "-D", OPEN]);
    let back = || {
        assert!(!mine.exists());
        let done = world.follow(&mine, OPEN).unwrap();
        assert_eq!(done.created.path, mine);
        assert_eq!(world.origin(&mine), world.new_both());
        assert_eq!(git(&mine, &["symbolic-ref", "--short", "HEAD"]), OPEN);
        git(&mine, &["rev-parse", "HEAD"])
    };

    remove();
    assert_eq!(back(), unpushed, "the local branch and its commit stand");

    // Only the new address has it, with more commits than this device knew.
    remove();
    drop_branch();
    let helper = world.dir.join("helper");
    git(&world.dir, &["clone", "--quiet", "--branch", OPEN, world.new.to_str().unwrap(), "helper"]);
    let newer = commit(&helper, "newer.txt", "newer\n");
    git(&helper, &["push", "--quiet", "origin", OPEN]);
    assert_eq!(back(), newer);

    // Neither address, but `origin/<branch>` still names the pushed commit.
    remove();
    drop_branch();
    git(&world.new, &["update-ref", "-d", &head_ref(OPEN)]);
    git(&world.old, &["update-ref", "-d", &head_ref(OPEN)]);
    git(&world.clone, &["update-ref", &tracking_ref(OPEN), &newer]);
    assert_eq!(back(), newer);

    // Nobody knows the branch any more: cut from the new address' base.
    remove();
    drop_branch();
    git(&helper, &["checkout", "--quiet", "main"]);
    let base = commit(&helper, "base.txt", "base\n");
    git(&helper, &["push", "--quiet", "origin", "main"]);
    assert_eq!(back(), base);
}

/// A reclaimed chat whose address does not answer is not half made.
#[test]
fn a_reclaimed_worktree_is_not_made_when_the_address_is_silent() {
    let world = World::new("silent");
    let mine = world.chat(OPEN);
    git(&world.clone, &["worktree", "remove", "--force", mine.to_str().unwrap()]);
    let refs = git(&world.clone, &["for-each-ref"]);
    fs::rename(&world.new, world.dir.join("away.git")).unwrap();
    world.follow(&mine, OPEN).unwrap_err();
    assert!(!mine.exists());
    assert_eq!(git(&world.clone, &["for-each-ref"]), refs);
}

/// A chat whose agent moved on to another branch keeps it checked out.
#[test]
fn a_worktree_on_another_branch_stays_there() {
    let world = World::new("carried");
    let mine = world.chat(OPEN);
    git(&mine, &["checkout", "--quiet", "-b", "exp/ABC-1"]);
    let head = commit(&mine, "abc.txt", "abc\n");
    git(&mine, &["push", "--quiet", "origin", "exp/ABC-1"]);
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(git(&mine, &["symbolic-ref", "--short", "HEAD"]), "exp/ABC-1");
    assert_eq!(git(&mine, &["rev-parse", "HEAD"]), head);
    assert_eq!(rev(&mine, &tracking_ref("exp/ABC-1")), None, "the new address does not have it yet");
}

/// The branch is checked out in ANOTHER chat's worktree: that one is not ours
/// to redirect.
#[test]
fn another_chats_worktree_is_never_redirected() {
    let world = World::new("foreign");
    let mine = world.chat(OPEN);
    let other = world.chat(OTHER);
    git(&world.clone, &["worktree", "remove", "--force", mine.to_str().unwrap()]);
    git(&other, &["checkout", "--quiet", OPEN]);
    let err = world.follow(&mine, OPEN).unwrap_err();
    assert!(err.detail.contains("is checked out in"), "{err}");
    assert_eq!(world.origin(&other), world.old_both());
}

fn cleanup_of(world: &World, worktree: &Path, branch: &str) -> crate::run_cleanup::RunCleanup {
    crate::run_cleanup::RunCleanup {
        clone: world.clone.clone(),
        worktree: worktree.to_path_buf(),
        branch: branch.to_string(),
        base_branch: "main".to_string(),
    }
}

fn finish_run(world: &World, worktree: &Path, branch: &str) -> crate::run_cleanup::FinishOutcome {
    crate::run_cleanup::finish_worktree(&cleanup_of(world, worktree, branch), &Default::default(), &branch[12..])
}

/// Commits a finished run parked at the previous address, which does not
/// answer any more: this device's copy is put back, and the next pass saves it
/// at the new address instead of dropping it.
#[test]
fn work_parked_at_the_previous_address_comes_along() {
    for previous_answers in [true, false] {
        let world = World::new(if previous_answers { "parked" } else { "parked-gone" });
        let mine = world.chat(OPEN);
        let parked = commit(&mine, "parked.txt", "not pushed\n");
        let out = finish_run(&world, &mine, OPEN);
        assert!(matches!(out, crate::run_cleanup::FinishOutcome::Removed { .. }), "{out:?}");
        assert!(!mine.exists());
        assert_eq!(rev(&world.clone, &head_ref(OPEN)), None, "only the hidden ref has it");
        let away = world.dir.join("away.git");
        if !previous_answers {
            fs::rename(&world.old, &away).unwrap();
        }

        world.follow(&mine, OPEN).unwrap();
        assert_eq!(git(&mine, &["rev-parse", "HEAD"]), parked);
        assert_eq!(world.origin(&mine), world.new_both());
        let wip = crate::auto_push::wip_ref(OPEN);
        assert_eq!(rev(&mine, &wip), None, "nothing claims the new address has it");
        crate::auto_push::sync_worktree(&mine).unwrap();
        assert_eq!(rev(&world.new, &wip), Some(parked));
    }
}

/// Uncommitted work saved at the previous address comes back uncommitted.
#[test]
fn uncommitted_work_saved_at_the_previous_address_comes_back() {
    let world = World::new("snapshot");
    let mine = world.chat(OPEN);
    fs::write(mine.join("draft.txt"), "draft\n").unwrap();
    crate::auto_push::sync_worktree(&mine).unwrap();
    let wip = crate::auto_push::wip_ref(OPEN);
    let saved = rev(&world.old, &wip).expect("saved at the previous address");
    git(&world.clone, &["worktree", "remove", "--force", mine.to_str().unwrap()]);
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(fs::read_to_string(mine.join("draft.txt")).unwrap(), "draft\n");
    assert_eq!(rev(&mine, &wip), None);
    // The next pass saves it at the new address.
    crate::auto_push::sync_worktree(&mine).unwrap();
    let there = rev(&world.new, &wip).expect("saved at the new address");
    let tree = |repo: &Path, commit: &str| git(repo, &["rev-parse", &format!("{commit}^{{tree}}")]);
    assert_eq!(tree(&world.new, &there), tree(&world.old, &saved));
}

/// The shared checkout's own fetch says `origin/<branch>` has the commits
/// again; the run's finish asks the followed address and hands them on.
#[test]
fn a_finish_never_takes_the_previous_address_word_for_it() {
    let world = World::new("finish");
    let mine = world.chat(OPEN);
    git(&world.new, &["update-ref", "-d", &head_ref(OPEN)]);
    let head = git(&mine, &["rev-parse", "HEAD"]);
    world.follow(&mine, OPEN).unwrap();
    git(&world.clone, &["fetch", "--quiet", "origin"]);
    assert_eq!(rev(&mine, &tracking_ref(OPEN)), Some(head.clone()));
    assert_eq!(unpushed_count(&mine), Some(1));

    // While it does not answer, the worktree stays.
    let away = world.dir.join("away.git");
    fs::rename(&world.new, &away).unwrap();
    assert_eq!(unpushed_count(&mine), None);
    let out = finish_run(&world, &mine, OPEN);
    assert!(matches!(out, crate::run_cleanup::FinishOutcome::Skipped(_)), "{out:?}");
    assert!(mine.exists());
    fs::rename(&away, &world.new).unwrap();

    // The next resume corrects the claim.
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(rev(&mine, &tracking_ref(OPEN)), None);
    git(&world.clone, &["fetch", "--quiet", "origin"]);
    let out = finish_run(&world, &mine, OPEN);
    assert!(matches!(out, crate::run_cleanup::FinishOutcome::Removed { .. }), "{out:?}");
    assert_eq!(tip(&world.new, OPEN), Some(head));
}

/// The board moved back after the chat pushed to the followed address: its
/// commits count as unpushed at the old one, also when its worktree and
/// branch are gone.
#[test]
fn moving_back_keeps_what_only_the_followed_address_has() {
    for reclaimed in [false, true] {
        let world = World::new(if reclaimed { "back-gone" } else { "back" });
        let mine = world.chat(OPEN);
        world.follow(&mine, OPEN).unwrap();
        let head = commit(&mine, "there.txt", "pushed there\n");
        git(&mine, &["push", "--quiet", "origin", OPEN]);
        if reclaimed {
            let out = finish_run(&world, &mine, OPEN);
            assert!(matches!(out, crate::run_cleanup::FinishOutcome::Removed { .. }), "{out:?}");
            assert_eq!(rev(&world.clone, &head_ref(OPEN)), None);
        }
        undo(&world.clone, &mine, OPEN, "main").unwrap();
        assert_eq!(rev(&world.clone, &head_ref(OPEN)), Some(head));
        assert_eq!(rev(&world.clone, &tracking_ref(OPEN)), None);
        assert_eq!(world.origin(&world.clone), world.old_both());
        if !reclaimed {
            assert_eq!(world.origin(&mine), world.old_both());
        }
    }
}

/// A switch that was cut short after the redirect is finished by the next
/// resume.
#[test]
fn a_switch_cut_short_is_finished_next_time() {
    let world = World::new("cut");
    let mine = world.chat(OPEN);
    git(&world.new, &["update-ref", "-d", &head_ref(OPEN)]);
    redirect(&mine, world.old.to_str().unwrap(), world.new.to_str().unwrap()).unwrap();
    assert!(!settled(&mine));
    world.follow(&mine, OPEN).unwrap();
    assert!(settled(&mine));
    assert_eq!(rev(&mine, &tracking_ref(OPEN)), None);
    assert_eq!(world.origin(&mine), world.new_both());
}

/// A chat that follows already is never locked out: its branch rewritten at
/// the address, and the shared checkout's origin renamed, while it was away.
#[test]
fn a_following_chat_comes_back_after_a_rewrite_and_a_rename() {
    let world = World::new("rewrite");
    let mine = world.chat(OPEN);
    let before = git(&mine, &["rev-parse", "HEAD"]);
    world.follow(&mine, OPEN).unwrap();
    let out = finish_run(&world, &mine, OPEN);
    assert!(matches!(out, crate::run_cleanup::FinishOutcome::Removed { .. }), "{out:?}");
    let helper = world.dir.join("helper");
    git(&world.dir, &["clone", "--quiet", "--branch", OPEN, world.new.to_str().unwrap(), "helper"]);
    git(&helper, &["commit", "--quiet", "--amend", "-m", "rewritten"]);
    let rewritten = git(&helper, &["rev-parse", "HEAD"]);
    git(&helper, &["push", "--quiet", "--force", "origin", OPEN]);
    let renamed = world.old.with_file_name("renamed.git");
    git(&world.clone, &["remote", "set-url", "origin", renamed.to_str().unwrap()]);

    world.follow_again(&mine, OPEN).unwrap();
    assert_eq!(git(&mine, &["rev-parse", "HEAD"]), rewritten);
    assert_eq!(world.origin(&mine), world.new_both());
    assert_eq!(git(&mine, &["for-each-ref", "--format=%(objectname)", KEPT_PREFIX]), before);
}

/// A device pass between the redirect and the carry-over finds nothing it
/// could drop, and a switch that fails there leaves the work saved as it was.
#[test]
fn saved_work_is_out_of_reach_while_origin_changes() {
    let world = World::new("aside");
    let mine = world.chat(OPEN);
    let parked = commit(&mine, "parked.txt", "not pushed\n");
    finish_run(&world, &mine, OPEN);
    let wip = crate::auto_push::wip_ref(OPEN);
    assert_eq!(rev(&world.clone, &wip).as_deref(), Some(parked.as_str()));

    // The switch up to the redirect, by hand; then a pass.
    let aside = crate::auto_push::set_aside(&world.clone, &mine, OPEN).unwrap();
    crate::auto_push::put_aside_back(&world.clone, &aside).unwrap();
    assert_eq!(rev(&world.clone, &wip).as_deref(), Some(parked.as_str()), "a failed switch");
    crate::auto_push::set_aside(&world.clone, &mine, OPEN).unwrap();
    git(&world.clone, &["worktree", "add", "--quiet", "-b", OPEN, mine.to_str().unwrap(), &tracking_ref(OPEN)]);
    redirect(&mine, world.old.to_str().unwrap(), world.new.to_str().unwrap()).unwrap();
    crate::auto_push::sync_worktree(&mine).unwrap();
    assert_eq!(rev(&world.old, &wip).as_deref(), Some(parked.as_str()));

    // Cut short there, the next resume still has it, the old address or not.
    fs::rename(&world.old, world.dir.join("away.git")).unwrap();
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(git(&mine, &["rev-parse", "HEAD"]), parked);
}

/// The board moved back while commits were parked at the followed address:
/// they come back into the worktree.
#[test]
fn moving_back_puts_parked_work_back() {
    let world = World::new("back-parked");
    let mine = world.chat(OPEN);
    world.follow(&mine, OPEN).unwrap();
    let parked = commit(&mine, "parked.txt", "not pushed\n");
    let out = finish_run(&world, &mine, OPEN);
    assert!(matches!(out, crate::run_cleanup::FinishOutcome::Removed { .. }), "{out:?}");
    let asides = undo(&world.clone, &mine, OPEN, "main").unwrap();
    git(&world.clone, &["worktree", "add", "--quiet", mine.to_str().unwrap(), OPEN]);
    for aside in &asides {
        crate::auto_push::restore_aside(&mine, aside).unwrap();
    }
    assert_eq!(git(&mine, &["rev-parse", "HEAD"]), parked);
    assert_eq!(world.origin(&mine), world.old_both());
}

/// Saved work that could not be fetched earlier is not what the changes in
/// the worktree grew from: it is kept, the changes stay.
#[test]
fn saved_work_beside_other_changes_is_kept() {
    let world = World::new("beside");
    let mine = world.chat(OPEN);
    fs::write(mine.join("draft.txt"), "saved\n").unwrap();
    crate::auto_push::sync_worktree(&mine).unwrap();
    let saved = rev(&mine, &crate::auto_push::wip_ref(OPEN)).unwrap();
    fs::remove_file(mine.join("draft.txt")).unwrap();
    // A restore that fails leaves its mark; then other work begins.
    let away = world.dir.join("away.git");
    fs::rename(&world.old, &away).unwrap();
    let failed = crate::auto_push::restore_wip(&world.clone, &mine, OPEN, None);
    assert!(matches!(failed, crate::auto_push::WipRestore::Failed(_)), "{failed:?}");
    fs::write(mine.join("other.txt"), "other\n").unwrap();

    world.follow(&mine, OPEN).unwrap();
    assert_eq!(fs::read_to_string(mine.join("other.txt")).unwrap(), "other\n");
    assert!(!mine.join("draft.txt").exists());
    let kept = git(&mine, &["for-each-ref", "--format=%(objectname)", "refs/exp-wip-saved/"]);
    assert_eq!(kept, saved);
}

/// Newer work parked after a switch was cut short: that is what comes back,
/// and what the cut left is kept.
#[test]
fn work_parked_after_a_cut_short_switch_is_not_forgotten() {
    let world = World::new("cut-newer");
    let mine = world.chat(OPEN);
    let wip = crate::auto_push::wip_ref(OPEN);
    let pushed = git(&mine, &["rev-parse", "HEAD"]);
    fs::write(mine.join("draft.txt"), "older\n").unwrap();
    crate::auto_push::sync_worktree(&mine).unwrap();
    let older = rev(&mine, &wip).unwrap();
    crate::auto_push::set_aside(&world.clone, &mine, OPEN).unwrap();
    fs::remove_file(mine.join("draft.txt")).unwrap();
    let newer = commit(&mine, "newer.txt", "newer\n");
    finish_run(&world, &mine, OPEN);
    assert_eq!(rev(&world.clone, &wip).as_deref(), Some(newer.as_str()));
    assert_eq!(rev(&world.clone, &tracking_ref(OPEN)), Some(pushed));

    fs::rename(&world.old, world.dir.join("away.git")).unwrap();
    world.follow(&mine, OPEN).unwrap();
    assert_eq!(git(&mine, &["rev-parse", "HEAD"]), newer);
    assert_eq!(git(&mine, &["for-each-ref", "--format=%(objectname)", "refs/exp-wip-saved/"]), older);
    assert!(crate::auto_push::left_aside(&world.clone, OPEN).is_none());
}
