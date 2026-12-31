//! A chat's worktree follows its board to another address of the same
//! project (#EXP-2863).
//!
//! A session resumes from the record THIS device wrote, which names the
//! repository the chat started on. When its row names another one since (the
//! board moved to the project's own address here), the run has to fetch and
//! push there, or its branch never reaches the pull request. The checkout is
//! shared with other chats, so its `origin` never changes: only the chat's own
//! worktree is redirected, with git's per-worktree config:
//!
//! ```text
//! [exp-follow]  address = <new>            # what [`unfollow`] removes
//!               settled = true             # the refs were brought in line too
//! [url "<new>"] insteadOf = <origin's>  pushInsteadOf = <origin's>
//! ```
//!
//! Everything is checked BEFORE anything is redirected, and any doubt is an
//! `Err`: the caller logs it and resumes the chat exactly as before. Nothing
//! is ever reset, forced, pushed or deleted here; a commit only an outdated
//! remote-tracking ref still names is kept under [`KEPT_PREFIX`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::git_worktree::{
    create_worktree_noted, retry_config_lock, run_git, same_path, validate_branch_arg, worktree_head, worktree_path,
    CreatedWorktree, GitError, Parked, TokenUrl, CONFIG_LOCK_RETRY,
};

/// The worktree config section that marks a redirect as ours.
const SECTION: &str = "exp-follow";
/// Where commits only an outdated `origin/<branch>` named are kept.
const KEPT_PREFIX: &str = "refs/exp-kept/";

/// What a resume wants redirected.
pub struct FollowRequest<'a> {
    /// The shared checkout the worktree hangs off.
    pub clone: &'a Path,
    /// The worktree the record names (it may be gone).
    pub worktree: &'a Path,
    /// The `owner/name` the record names; `origin` must be it.
    pub recorded_repo: Option<&'a str>,
    /// The session's branch.
    pub branch: &'a str,
    /// What a worktree that is gone is cut from when the branch is gone too.
    pub base: &'a str,
    /// The new address' own default branch.
    pub default_branch: &'a str,
    /// The new address, without a token.
    pub address: &'a str,
    /// The credentials for [`Self::address`].
    pub url: &'a TokenUrl,
    /// Fresh credentials for the shared checkout's own `origin`, when they
    /// could be had: a branch only that side has is still found.
    pub previous: Option<(&'a TokenUrl, Option<&'a str>)>,
    /// The chat followed to [`Self::address`] before (its worktree may be
    /// gone since): the previous origin has nothing of it any more.
    pub again: bool,
    /// Bring the branch up to date (a session that moved between devices).
    pub catch_up: bool,
}

/// A worktree that works against [`FollowRequest::address`] now.
#[derive(Debug)]
pub struct Followed {
    pub created: CreatedWorktree,
    /// Whether the address has the session's branch ([`FollowRequest::catch_up`]).
    pub fetched: bool,
}

fn refused(detail: impl Into<String>) -> GitError {
    GitError { op: "follow the board's repository".to_string(), detail: detail.into() }
}

/// `args` run in `cwd`, trimmed; `None` when git says no.
fn ask(cwd: &Path, args: &[&str]) -> Option<String> {
    run_git(Some(cwd), args, None, "git").ok().map(|out| out.trim().to_string()).filter(|out| !out.is_empty())
}

fn rev(cwd: &Path, name: &str) -> Option<String> {
    ask(cwd, &["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")])
}

fn is_ancestor(cwd: &Path, older: &str, newer: &str) -> bool {
    run_git(Some(cwd), &["merge-base", "--is-ancestor", older, newer], None, "git merge-base --is-ancestor").is_ok()
}

fn head_ref(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

fn tracking_ref(branch: &str) -> String {
    format!("refs/remotes/origin/{branch}")
}

/// Whether the shared config makes every worktree read its own config file.
/// Without it `git config --worktree` would mean the SHARED file.
fn own_config(cwd: &Path) -> bool {
    ask(cwd, &["config", "--local", "--type=bool", "--get", "extensions.worktreeConfig"]).as_deref() == Some("true")
}

/// The address `worktree` was redirected to; `None` = it uses `origin` as is.
pub fn followed_address(worktree: &Path) -> Option<String> {
    if !worktree.join(".git").exists() || !own_config(worktree) {
        return None;
    }
    ask(worktree, &["config", "--worktree", "--get", &format!("{SECTION}.address")])
}

/// Takes the redirect off `worktree` again; nothing to do = `Ok`.
pub fn unfollow(worktree: &Path) -> Result<(), GitError> {
    let Some(address) = followed_address(worktree) else { return Ok(()) };
    let section = format!("url.{address}");
    if ask(worktree, &["config", "--worktree", "--get-all", &format!("{section}.insteadOf")]).is_some()
        || ask(worktree, &["config", "--worktree", "--get-all", &format!("{section}.pushInsteadOf")]).is_some()
    {
        retry_config_lock(&CONFIG_LOCK_RETRY, || {
            run_git(Some(worktree), &["config", "--worktree", "--remove-section", &section], None, "git config --remove-section")
        })?;
    }
    // The mark goes last, so an interrupted removal is found again.
    retry_config_lock(&CONFIG_LOCK_RETRY, || {
        run_git(Some(worktree), &["config", "--worktree", "--remove-section", SECTION], None, "git config --remove-section")
    })?;
    Ok(())
}

/// Whether git resolves `origin` in `worktree` to `address`, both ways.
fn resolves_to(worktree: &Path, address: &str) -> bool {
    let is = |args: &[&str]| ask(worktree, args).as_deref() == Some(address);
    is(&["remote", "get-url", "--all", "origin"]) && is(&["remote", "get-url", "--all", "--push", "origin"])
}

/// `origin` of the shared checkout, when a redirect of it can only ever mean
/// this one repository.
/// `recorded_repo` = `None`: the chat followed from here before (the origin
/// may have been renamed since).
fn plain_origin(clone: &Path, recorded_repo: Option<&str>, address: &str) -> Result<String, GitError> {
    let origin = ask(clone, &["config", "--local", "--get-all", "remote.origin.url"])
        .ok_or_else(|| refused("the checkout has no origin"))?;
    if origin == address {
        return Ok(origin);
    }
    // `insteadOf` replaces a PREFIX: only a `.git` address cannot also be the
    // start of a sibling's (`…/web` and `…/web-2`).
    let Some(path) = origin.strip_suffix(".git").filter(|_| !origin.contains('\n')) else {
        return Err(refused("the checkout's origin is not a plain repository address"));
    };
    if origin.contains('@') {
        return Err(refused("the checkout's origin carries a login"));
    }
    let named = |repo: &str| path.to_ascii_lowercase().ends_with(&format!("/{}", repo.to_ascii_lowercase()));
    if !recorded_repo.is_none_or(named) {
        return Err(refused("the checkout's origin is not the recorded repository"));
    }
    if ask(clone, &["config", "--local", "--get", "core.worktree"]).is_some()
        || ask(clone, &["config", "--local", "--type=bool", "--get", "core.bare"]).as_deref() == Some("true")
    {
        return Err(refused("the checkout's layout does not allow a config per worktree"));
    }
    // A partial clone fetches what it lacks from `origin` at any time.
    if ask(clone, &["config", "--local", "--get-regexp", r"^(remote\.origin\.promisor|extensions\.partialclone)$"]).is_some() {
        return Err(refused("the checkout is a partial clone"));
    }
    Ok(origin)
}

/// The commits `address` has for `branches`, fetched into `cwd`'s object
/// store. No ref is written.
fn fetch_tips(cwd: &Path, address: &str, branches: &[&str], url: &TokenUrl) -> Result<HashMap<String, String>, GitError> {
    let refs: Vec<String> = branches.iter().map(|branch| head_ref(branch)).collect();
    let mut args = vec!["ls-remote", address];
    args.extend(refs.iter().map(String::as_str));
    let listed = run_git(Some(cwd), &args, Some(url), "git ls-remote (followed repository)")?;
    // `ls-remote` patterns match a ref's tail: take the exact names only.
    let tips: HashMap<String, String> = listed
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(_, name)| refs.iter().any(|wanted| wanted == name))
        .filter_map(|(sha, name)| Some((name.strip_prefix("refs/heads/")?.to_string(), sha.to_string())))
        .collect();
    let mut names: Vec<String> = tips.keys().map(|branch| head_ref(branch)).collect();
    names.sort();
    if !names.is_empty() {
        let mut args = vec!["fetch", "--quiet", "--no-tags", address];
        args.extend(names.iter().map(String::as_str));
        run_git(Some(cwd), &args, Some(url), "git fetch (followed repository)")?;
    }
    for (branch, tip) in &tips {
        if rev(cwd, tip).is_none() {
            return Err(refused(format!("{branch} moved while it was fetched")));
        }
    }
    Ok(tips)
}

/// Whether `branch` can go on at the new address, whose copy is `theirs`: the
/// commit a MISSING local branch starts from (`None` = the local one stays, or
/// it is cut from the base).
/// `again` = the chat followed before, so the address' branch is its own.
fn start_of(clone: &Path, branch: &str, theirs: Option<&str>, default_tip: &str, again: bool) -> Result<Option<String>, GitError> {
    let local = rev(clone, &head_ref(branch));
    let known = rev(clone, &tracking_ref(branch));
    let Some(theirs) = theirs else {
        let unlanded = known.filter(|tip| {
            !is_ancestor(clone, tip, default_tip)
                && !crate::prune::branch_landed(clone, tip, default_tip, &HashSet::new())
        });
        return Ok(unlanded.filter(|_| local.is_none()));
    };
    let Some(mine) = local.as_deref().or(known.as_deref()) else { return Ok(Some(theirs.to_string())) };
    let ahead = is_ancestor(clone, theirs, mine);
    // `known == theirs`: it is what `origin` had all along, so a branch
    // rewritten here since is as (un)pushed as it was.
    if !ahead && !is_ancestor(clone, mine, theirs) && known.as_deref() != Some(theirs) && !again {
        return Err(refused(format!("{branch} has other commits there")));
    }
    Ok(local.is_none().then(|| if ahead { mine.to_string() } else { theirs.to_string() }))
}

/// `origin/<branch>` says what the new address has from here on. A commit only
/// the old value named is kept first.
fn settle_tracking(worktree: &Path, branch: &str, theirs: Option<&str>) -> Result<(), GitError> {
    let tracking = tracking_ref(branch);
    if let Some(known) = rev(worktree, &tracking).filter(|known| Some(known.as_str()) != theirs) {
        let held = [rev(worktree, &head_ref(branch)).as_deref(), theirs]
            .into_iter()
            .flatten()
            .any(|tip| is_ancestor(worktree, &known, tip));
        if !held {
            keep(worktree, branch, &known)?;
        }
        if theirs.is_none() {
            // The run cleanup reads this ref as "pushed", which it is not.
            run_git(Some(worktree), &["update-ref", "-d", &tracking, &known], None, "git update-ref -d (origin)")?;
        }
    }
    if let Some(theirs) = theirs {
        run_git(Some(worktree), &["update-ref", &tracking, theirs], None, "git update-ref (origin)")?;
    }
    Ok(())
}

fn settle_or_log(worktree: &Path, branch: &str, theirs: Option<&str>) {
    if let Err(err) = settle_tracking(worktree, branch, theirs) {
        log::warn!("{branch}: origin/{branch} not brought up to date: {err}");
    }
}

/// Commits on `HEAD` that no branch of the address `worktree` was redirected
/// to has; `None` = it did not answer.
pub(crate) fn unpushed_count(worktree: &Path) -> Option<usize> {
    let listed = run_git(Some(worktree), &["ls-remote", "--heads", "origin"], None, "git ls-remote origin (unpushed)").ok()?;
    let there: HashSet<&str> = listed.lines().filter_map(|line| line.split('\t').next()).collect();
    let there: Vec<&str> = there.into_iter().collect();
    // In parts, for Windows' limit on a command line. A tip this device never
    // fetched (`--ignore-missing`) cannot vouch for a commit here.
    let lacks = |tips: &[&str]| -> Option<HashSet<String>> {
        let mut args = vec!["rev-list", "--ignore-missing", "HEAD", "--not"];
        args.extend(tips);
        let listed = run_git(Some(worktree), &args, None, "git rev-list (unpushed)").ok()?;
        Some(listed.lines().map(str::to_string).collect())
    };
    let mut parts = there.chunks(300);
    let mut unpushed = lacks(parts.next().unwrap_or_default())?;
    for part in parts {
        if unpushed.is_empty() {
            break;
        }
        let also = lacks(part)?;
        unpushed.retain(|commit| also.contains(commit));
    }
    Some(unpushed.len())
}

/// The board moved back: the chat works against the shared checkout's own
/// `origin` again. `origin/<branch>` and `refs/exp-wip/<branch>` said what the
/// followed address had; what only they name stays on this device, the saved
/// work set aside for [`crate::auto_push::restore_aside`] once the worktree
/// is there.
pub fn undo(clone: &Path, worktree: &Path, branch: &str, base: &str) -> Result<Vec<crate::auto_push::Aside>, GitError> {
    let standing = worktree.join(".git").exists();
    let checked_out = standing.then(|| worktree_head(worktree)).flatten();
    let own: Vec<&str> = [Some(branch), checked_out.as_deref().filter(|head| *head != branch)].into_iter().flatten().collect();
    let mut asides = Vec::new();
    for own in &own {
        asides.push(crate::auto_push::set_aside(clone, worktree, own).map_err(refused)?);
    }
    unfollow(worktree)?;
    let known = rev(clone, &tracking_ref(branch));
    if let Some(known) = known.filter(|_| !standing && rev(clone, &head_ref(branch)).is_none()) {
        let landed = rev(clone, &tracking_ref(base))
            .is_some_and(|base| is_ancestor(clone, &known, &base) || crate::prune::branch_landed(clone, &known, &base, &HashSet::new()));
        if !landed {
            run_git(Some(clone), &["branch", "--no-track", branch, &known], None, &format!("git branch {branch}"))?;
        }
    }
    for own in own.into_iter().filter(|own| *own != base) {
        settle_tracking(clone, own, None)?;
    }
    Ok(asides)
}

fn keep(cwd: &Path, branch: &str, commit: &str) -> Result<String, GitError> {
    let kept = format!("{KEPT_PREFIX}{branch}/{}", &commit[..commit.len().min(12)]);
    run_git(Some(cwd), &["update-ref", &kept, commit], None, "git update-ref (kept)")?;
    Ok(kept)
}

fn settled(worktree: &Path) -> bool {
    ask(worktree, &["config", "--worktree", "--get", &format!("{SECTION}.settled")]).is_some()
}

fn mark_settled(worktree: &Path) -> Result<(), GitError> {
    retry_config_lock(&CONFIG_LOCK_RETRY, || {
        run_git(Some(worktree), &["config", "--worktree", &format!("{SECTION}.settled"), "true"], None, "git config (worktree)")
    })
    .map(|_| ())
}

fn redirect(worktree: &Path, origin: &str, address: &str) -> Result<(), GitError> {
    let git_dir = ask(worktree, &["rev-parse", "--absolute-git-dir"]).map(PathBuf::from);
    let linked = git_dir.is_some_and(|dir| dir.join("commondir").is_file());
    if !linked {
        return Err(refused(format!("{} is no worktree of its own", worktree.display())));
    }
    let set = |args: &[&str]| {
        retry_config_lock(&CONFIG_LOCK_RETRY, || run_git(Some(worktree), args, None, "git config (worktree)")).map(|_| ())
    };
    if !own_config(worktree) {
        // Shared, and without effect until a worktree has a file of its own.
        set(&["config", "--local", "extensions.worktreeConfig", "true"])?;
    }
    unfollow(worktree)?;
    set(&["config", "--worktree", &format!("{SECTION}.address"), address])?;
    // Both: a person's own `pushInsteadOf` for the host would win the push.
    set(&["config", "--worktree", &format!("url.{address}.insteadOf"), origin])?;
    set(&["config", "--worktree", &format!("url.{address}.pushInsteadOf"), origin])
}

fn make(req: &FollowRequest) -> Result<CreatedWorktree, GitError> {
    create_worktree_noted(req.clone, req.branch, &format!("origin/{}", req.base), req.url, Parked::Keep)
}

/// The writing half of [`follow`]; `current` = where the worktree goes now.
fn make_and_redirect(
    req: &FollowRequest,
    origin: &str,
    current: Option<&str>,
    standing: bool,
    tips: &HashMap<String, String>,
    start: Option<&str>,
) -> Result<CreatedWorktree, GitError> {
    let tip = |branch: &str| tips.get(branch).map(String::as_str);
    if !standing {
        for branch in [req.default_branch, req.base] {
            if let Some(theirs) = tip(branch) {
                settle_tracking(req.clone, branch, Some(theirs))?;
            }
        }
        if let Some(start) = start {
            run_git(Some(req.clone), &["branch", "--no-track", req.branch, start], None, &format!("git branch {}", req.branch))?;
        }
    }
    let created = make(req)?;
    let own_place = created.note.is_some()
        || same_path(&created.path, req.worktree)
        || same_path(&created.path, &worktree_path(req.clone, req.branch));
    if !own_place {
        return Err(refused(format!("{} is checked out in {}", req.branch, created.path.display())));
    }

    // 3. The redirect, taken off again unless git confirms it both ways.
    if origin != req.address {
        let confirmed = redirect(&created.path, origin, req.address).and_then(|()| {
            if !resolves_to(&created.path, req.address) {
                return Err(refused("git's own config sends origin elsewhere"));
            }
            let head = head_ref(req.default_branch);
            run_git(Some(&created.path), &["ls-remote", "origin", &head], Some(req.url), "git ls-remote origin (followed)")
                .and_then(|listed| if listed.trim().is_empty() { Err(refused("origin does not answer there")) } else { Ok(()) })
        });
        if let Err(err) = confirmed {
            // Back to what it was: nothing, or an earlier redirect.
            let back = unfollow(&created.path).and_then(|()| match current {
                Some(before) => redirect(&created.path, origin, before).and_then(|()| mark_settled(&created.path)),
                None => Ok(()),
            });
            if let Err(left) = back {
                log::warn!("{}: the redirect was not put back: {left}", created.path.display());
            }
            return Err(err);
        }
    }
    Ok(created)
}

/// The chat's worktree, working against [`FollowRequest::address`]: a standing
/// one stays exactly as it is, one that is gone is made again. `Err` = nothing
/// was redirected; the caller resumes as before.
pub fn follow(req: &FollowRequest) -> Result<Followed, GitError> {
    for branch in [req.branch, req.base, req.default_branch] {
        validate_branch_arg(branch, "follow the board's repository")?;
    }
    if !req.clone.join(".git").is_dir() {
        return Err(refused("the checkout is gone"));
    }
    // A broken gitlink is no worktree to work in: the run goes beside it.
    let standing = req.worktree.join(".git").exists() && ask(req.worktree, &["rev-parse", "--absolute-git-dir"]).is_some();
    let current = followed_address(req.worktree);
    let checked_out = standing.then(|| worktree_head(req.worktree)).flatten();
    let mut own: Vec<&str> = vec![req.branch];
    own.extend(checked_out.as_deref().filter(|head| *head != req.branch));
    if standing && current.as_deref() == Some(req.address) && settled(req.worktree) && resolves_to(req.worktree, req.address) {
        let created = make(req)?;
        // A folder that may not be touched makes the run go to another one.
        if resolves_to(&created.path, req.address) {
            // The shared checkout fetched its own origin since: said anew.
            match fetch_tips(&created.path, req.address, &own, req.url) {
                Ok(tips) => own.iter().for_each(|branch| settle_or_log(&created.path, branch, tips.get(*branch).map(String::as_str))),
                Err(err) => log::info!("{}: origin not asked: {err}", created.path.display()),
            }
            return Ok(finish(req, created, false));
        }
    }
    let recorded_repo = if req.again { None } else { Some(req.recorded_repo.unwrap_or_default()) };
    let mut origin = plain_origin(req.clone, recorded_repo, req.address)?;
    // One that was cut short is sorted out again.
    let again = req.again && !(standing && current.is_some() && !settled(req.worktree));
    if let (Some((url, expires_at)), true) = (req.previous, origin != req.address) {
        if let Err(err) = crate::git_credentials::ensure(req.clone, url, expires_at) {
            log::info!("{}: no fresh credentials for its origin: {err}", req.clone.display());
        }
        origin = plain_origin(req.clone, recorded_repo, req.address)?;
    }

    // 1. Read: the same project, and a branch that can go on there.
    let cwd = if standing { req.worktree } else { req.clone };
    let mut wanted = own.clone();
    wanted.extend([req.default_branch, req.base]);
    let mut seen = HashSet::new();
    wanted.retain(|branch| seen.insert(*branch));
    let tips = fetch_tips(cwd, req.address, &wanted, req.url)?;
    let tip = |branch: &str| tips.get(branch).map(String::as_str);
    let default_tip = tip(req.default_branch).ok_or_else(|| refused(format!("it has no {}", req.default_branch)))?;
    let anchor = standing
        .then(|| rev(req.worktree, "HEAD"))
        .flatten()
        .or_else(|| rev(req.clone, &head_ref(req.branch)))
        .or_else(|| rev(req.clone, &tracking_ref(req.branch)))
        .or_else(|| rev(req.clone, &tracking_ref(req.base)))
        .or_else(|| rev(req.clone, "HEAD"))
        .ok_or_else(|| refused("the checkout has no commit to compare"))?;
    if ask(cwd, &["merge-base", default_tip, &anchor]).is_none() {
        return Err(refused("it is another project (no commit in common)"));
    }
    let mut start = None;
    for branch in &own {
        let from = start_of(req.clone, branch, tip(branch), default_tip, again)?;
        if *branch == req.branch {
            start = from;
        }
    }

    // 2. The worktree: a standing one is kept as it is. Work saved at the
    // previous origin is out of every pass' way until it is carried over.
    let mut asides = Vec::new();
    for branch in own.iter().filter(|branch| !again || crate::auto_push::is_aside(req.clone, branch)) {
        asides.push(crate::auto_push::set_aside(req.clone, req.worktree, branch).map_err(refused)?);
    }
    let made = make_and_redirect(req, &origin, current.as_deref(), standing, &tips, start.as_deref());
    let created = match made {
        Ok(created) => created,
        Err(err) => {
            for aside in &asides {
                if let Err(left) = crate::auto_push::put_aside_back(req.clone, aside) {
                    log::warn!("{}: saved work is still set aside: {left}", aside.branch);
                }
            }
            return Err(err);
        }
    };
    let mut settled = HashSet::new();
    for branch in own.iter().copied().chain([req.default_branch, req.base]).filter(|branch| settled.insert(*branch)) {
        // A base the address lacks stays: other chats may be cut from it.
        if tip(branch).is_none() && !own.contains(&branch) {
            continue;
        }
        settle_or_log(&created.path, branch, tip(branch));
    }
    // Work saved at the previous origin comes along, or stays on this device.
    let mut carried = true;
    for aside in &asides {
        let branch = &aside.branch;
        match crate::auto_push::carry_wip(req.clone, &created.path, req.url, req.previous.map(|(url, _)| url), aside) {
            Ok(crate::auto_push::WipRestore::None) => {}
            Ok(restored) => log::info!("{branch}: saved work carried over in {}: {restored:?}", created.path.display()),
            Err(err) => {
                carried = false;
                log::warn!("{branch}: saved work not carried over yet: {err}");
            }
        }
    }
    if carried && origin != req.address {
        if let Err(err) = mark_settled(&created.path) {
            log::warn!("{}: sorted out again next time: {err}", created.path.display());
        }
    }
    Ok(finish(req, created, !again))
}

/// What a resume does in any worktree it goes back to
/// ([`crate::launcher::GitWorktrees`]), here through the worktree itself, so
/// `origin` is the new address.
fn finish(req: &FollowRequest, created: CreatedWorktree, carried: bool) -> Followed {
    let worktree = &created.path;
    let _ = crate::git_worktree::ensure_local_excludes(req.clone, crate::launcher::LOCAL_EXCLUDES);
    if let Err(err) = crate::upstream_revert_guard::ensure_installed(req.clone, req.base) {
        log::warn!("upstream revert guard not installed in {}: {err}", req.clone.display());
    }
    if !carried {
        match crate::auto_push::restore_wip(worktree, worktree, req.branch, Some(req.url)) {
            crate::auto_push::WipRestore::None => {}
            restored => log::info!("auto-push: {} prepared in {}: {restored:?}", req.branch, worktree.display()),
        }
    }
    let fetched = req.catch_up
        && crate::git_worktree::continue_branch(
            worktree,
            req.branch,
            req.url,
            std::time::Duration::ZERO,
            std::time::Duration::from_secs(1),
        );
    Followed { created, fetched }
}

#[cfg(all(test, unix))]
mod tests;
