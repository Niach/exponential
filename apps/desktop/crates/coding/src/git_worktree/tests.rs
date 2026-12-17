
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

/// #FEED-404: a stray `refs/remotes/<branch>` makes `rev-parse --abbrev-ref`
/// answer `heads/<branch>`; the head is still the plain branch, a row that
/// recorded the `heads/` form follows back to it on the next resume.
#[test]
fn worktree_head_ignores_an_ambiguous_remote_ref() {
    let dir = temp_dir("ambiguous-head");
    let origin = seed_origin(&dir.0);
    let repos_root = dir.0.join("repos");
    let clone = clone_path(&repos_root, "acme/web");
    fs::create_dir_all(clone.parent().unwrap()).unwrap();
    git(&dir.0, &["clone", "--quiet", origin.to_str().unwrap(), clone.to_str().unwrap()]);
    let url = TokenUrl::new("acme/web", "ghs_dead");
    let branch = "exp/EXP-2782";
    let worktree = create_worktree(&clone, branch, "origin/main", &url).unwrap();
    git(&worktree, &["update-ref", "refs/remotes/exp/EXP-2782", "HEAD"]);
    let abbrev = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(&worktree)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&abbrev.stdout).trim(), "heads/exp/EXP-2782");

    assert_eq!(worktree_head(&worktree).as_deref(), Some(branch));
    assert_eq!(carried_branch(&worktree, branch), None);
    assert_eq!(carried_branch(&worktree, "heads/exp/EXP-2782").as_deref(), Some(branch));
    git(&worktree, &["checkout", "--quiet", "--detach"]);
    assert_eq!(worktree_head(&worktree), None);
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

/// #FEED-352: an `exp://` op on the host hands its helper the minting
/// instance and the op's token, so a device with several signed-in accounts
/// clones as the launching account; https ops get nothing.
#[test]
fn exp_ops_hand_the_helper_the_minting_account_s_token() {
    let exp = ecode::Credentials::new("exp://acme/web", "x-access-token", "expg_launching", None).unwrap();
    let url = TokenUrl::for_repository(exp.clone(), "acme/web").with_server("https://app.exponential.at/");
    assert_eq!(
        exp_helper_env(&url, false),
        vec![("EXP_GIT_SERVER", "https://app.exponential.at"), ("EXP_GIT_TOKEN", "expg_launching")]
    );
    assert_eq!(exp_helper_env(&url, true), vec![("EXP_GIT_TOKEN", "expg_launching")]);
    let unminted = TokenUrl::for_repository(exp.clone(), "acme/web");
    assert!(exp_helper_env(&unminted, false).is_empty());
    let local = TokenUrl::for_repository(exp, "acme/web").with_server("local:ede-55");
    assert!(exp_helper_env(&local, false).is_empty());
    let github = TokenUrl::new("acme/web", "ghs_dead").with_server("https://app.exponential.at");
    assert!(exp_helper_env(&github, false).is_empty());
}
