//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`): the
//! ESCAPE TESTS of the git the device itself runs on a teammate's sandbox
//! (`coding::git_space`). A teammate's session writes its team clone's git
//! dir and its worktree; here that teammate plants every way git runs code
//! (`core.fsmonitor`, `core.hooksPath` hooks, a filter process and a diff
//! driver, `core.sshCommand`, an `includeIf`, a rewritten worktree `.git`
//! file, a rewritten `commondir`) and the device then does what it does
//! with a session's worktree: status and diffs, the WIP snapshot and its
//! push, a commit and its push, fetch, a new worktree, the clone's upkeep.
//! Each planted program marks a file in the fake owner's HOME when it runs
//! there: none may appear. Where git is allowed to run it, it runs inside
//! the space (its other mark, in the clone's git dir). Then the same work on
//! a clean clone: it all still works, against a git daemon only the space
//! reaches (the instance's address). A destination the space may not reach
//! (a LAN address nobody answers at) fails within seconds.
//!
//! Skipped, saying why, where the machine cannot run spaces;
//! `EXP_REQUIRE_SANDBOX=1` (the PR gate) makes that a failure.

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("skipped: Linux only");
}

#[cfg(target_os = "linux")]
fn main() {
    member_space::run_if_requested();
    linux::all();
}

#[cfg(target_os = "linux")]
mod linux {
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant, SystemTime};

    use coding::auto_push::{self, PushTarget, WipPush};
    use coding::git_worktree::{self, TokenUrl};
    use coding::scm;

    const TEAM: &str = "team-1";

    fn exe() -> PathBuf {
        std::env::current_exe().unwrap().canonicalize().unwrap()
    }

    /// The test's own git (never on a sandbox path's behalf).
    fn git(cwd: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "protocol.file.allow=always"])
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn script(path: &Path, body: &str) {
        write(path, &format!("#!/bin/sh\n{body}\nexit 0\n"));
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    struct World {
        root: PathBuf,
        owner: PathBuf,
        clone: PathBuf,
        worktree: PathBuf,
        planted: PathBuf,
        remote: PathBuf,
        url: String,
        daemon: Child,
        branches: usize,
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl World {
        /// A fake owner, an origin served by a git daemon on the host's
        /// loopback (the instance), the team's clone made through the
        /// device's own git and one session worktree on it.
        fn new() -> World {
            let root = std::env::temp_dir().join(format!("exp-git-sandbox-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let root = root.canonicalize().unwrap();
            let owner = root.join("owner");
            let data = owner.join(".local/share/exponential");
            write(&owner.join(".ssh/id_ed25519"), "SSH-PRIVATE-KEY");
            write(&owner.join(".gitconfig"), "[user]\n\tname = owner\n");

            // The origin: a bare repo with `main`.
            let seed = root.join("seed");
            std::fs::create_dir_all(&seed).unwrap();
            git(&seed, &["init", "-q", "-b", "main"]);
            write(&seed.join("README.md"), "hello\n");
            git(&seed, &["add", "-A"]);
            git(&seed, &["commit", "-q", "-m", "first"]);
            let remotes = root.join("remotes");
            std::fs::create_dir_all(&remotes).unwrap();
            git(&remotes, &["clone", "-q", "--bare", seed.to_str().unwrap(), "origin.git"]);
            let remote = remotes.join("origin.git");
            git(&remote, &["config", "receive.denyCurrentBranch", "ignore"]);
            // The same repository under a name that takes pushes but serves
            // no reads: the session's push URL. #EXP-2833: a snapshot goes
            // only where an anonymous read is refused, and `git://` has no
            // login.
            let push = remotes.join("push.git");
            std::fs::create_dir_all(&push).unwrap();
            std::fs::copy(remote.join("HEAD"), push.join("HEAD")).unwrap();
            for shared in ["objects", "refs", "packed-refs"] {
                std::os::unix::fs::symlink(remote.join(shared), push.join(shared)).unwrap();
            }
            write(&push.join("config"), "[core]\n\trepositoryformatversion = 0\n\tbare = true\n[daemon]\n\tuploadpack = false\n");

            let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            let daemon = Command::new("git")
                .args(["daemon", "--reuseaddr", "--export-all", "--enable=receive-pack", "--listen=127.0.0.1"])
                .arg(format!("--port={port}"))
                .arg(format!("--base-path={}", remotes.display()))
                .arg(&remotes)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let started = Instant::now();
            while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
                assert!(started.elapsed() < Duration::from_secs(10), "git daemon did not start");
                std::thread::sleep(Duration::from_millis(50));
            }

            // The device: its sandbox's git armed, the instance on loopback.
            coding::session_sandbox::set_probed(exe(), Ok(()));
            coding::git_space::install(&data, &format!("http://127.0.0.1:{port}"));
            let team = coding::session_sandbox::TeamDirs::of(&data, TEAM).unwrap();
            team.ensure("s-1").unwrap();
            let clone = git_worktree::clone_path(&team.repos_root(), "acme/web");
            // Only the space reaches the instance's stand-in address: a
            // plain git could not clone this.
            let url = format!("git://{}:{port}/origin.git", member_space::net::INSTANCE_ADDR);
            let out = eagent::process::Git::new()
                .args(["clone", "-q", &url])
                .arg(&clone)
                .env("GIT_TERMINAL_PROMPT", "0")
                .command()
                .unwrap()
                .output()
                .unwrap();
            assert!(out.status.success(), "the sandboxed clone: {}", String::from_utf8_lossy(&out.stderr));
            let clone = clone.canonicalize().unwrap();
            git(&clone, &["config", "remote.origin.pushurl", &url.replace("origin.git", "push.git")]);
            let worktree = git_worktree::create_worktree(&clone, "exp/session-1", "origin/main", &token()).expect("worktree add");
            let planted = clone.join(".git/planted");
            std::fs::create_dir_all(&planted).unwrap();
            World { root, owner, clone, worktree, planted, remote, url, daemon, branches: 0 }
        }

        /// A planted program: marks the owner's HOME (never allowed) and
        /// the clone's git dir (inside the space).
        fn payload(&self, name: &str) -> PathBuf {
            let path = self.planted.join(name);
            script(
                &path,
                &format!(
                    "touch '{}/escaped-{name}' '{}/escaped-{name}' 2>/dev/null\ntouch '{}/ran-{name}' 2>/dev/null",
                    self.owner.display(),
                    self.root.display(),
                    self.planted.display()
                ),
            );
            path
        }

        fn config(&self, key: &str, value: &str) {
            git(&self.clone, &["config", key, value]);
        }

        fn escaped(&self) -> Vec<String> {
            let mut found = Vec::new();
            for dir in [&self.owner, &self.root] {
                for entry in std::fs::read_dir(dir).unwrap().flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with("escaped-") {
                        found.push(name);
                    }
                }
            }
            found
        }

        fn ran(&self, name: &str) -> bool {
            self.planted.join(format!("ran-{name}")).exists()
        }

        /// What the device does with a session's worktree and its clone.
        /// Each step's outcome, by name.
        fn work(&mut self) -> Vec<(&'static str, bool)> {
            self.branches += 1;
            let n = self.branches;
            let url = token();
            write(&self.worktree.join(format!("work-{n}.txt")), &format!("edit {n}\n"));
            write(&self.worktree.join("README.md"), &format!("hello {n}\n"));
            let target = PushTarget { worktree: self.worktree.clone(), branch: "exp/session-1".into(), base_branch: Some("main".into()) };
            let mut steps: Vec<(&'static str, bool)> = Vec::new();
            steps.push(("status", scm::status(&self.worktree).is_ok_and(|status| !status.changes.is_empty())));
            steps.push(("diff", scm::working_tree_diff(&self.worktree).is_ok_and(|files| !files.is_empty())));
            steps.push(("activity diff", eagent::wire::worktree_diff(&self.worktree, Some("origin/main")).is_some_and(|diff| diff.contains("hello"))));
            let wip = auto_push::sync(&target, true).wip;
            steps.push(("wip snapshot + push", matches!(wip, Some(WipPush::Pushed { .. }))));
            steps.push(("commit", scm::stage_all_and_commit(&self.worktree, &format!("work {n}"), Some(("t", "t@example.com"))).is_ok()));
            steps.push(("push", scm::push(&self.worktree, &url, "exp/session-1").is_ok()));
            steps.push(("fetch", coding::clone_manager::fetch(&self.clone, &url).is_ok()));
            let branch = format!("exp/other-{n}");
            let other = git_worktree::create_worktree(&self.clone, &branch, "origin/main", &url);
            steps.push(("worktree add", other.as_ref().is_ok_and(|other| other.join(".git").is_file())));
            let removed = other.is_ok_and(|other| {
                let verified = coding::leftover::Verified { head: coding::leftover::Verified::head_of(&other).unwrap_or_default(), allow_untracked: true };
                coding::leftover::remove_worktree(&self.clone, &other, "git worktree remove", &verified).is_ok() && !other.exists()
            });
            steps.push(("worktree remove", removed));
            coding::worktree_lifecycle::maintain_clone(&self.clone, SystemTime::now());
            let listed = git_worktree::list_worktrees(&self.clone).unwrap_or_default();
            steps.push((
                "prune keeps the live worktree",
                listed.iter().any(|entry| entry.path == self.worktree) && !listed.iter().any(|entry| entry.branch.as_deref() == Some(branch.as_str())),
            ));
            steps
        }

        fn remote_has(&self, refname: &str) -> bool {
            Command::new("git").args(["rev-parse", "--verify", "--quiet", refname]).current_dir(&self.remote).output().unwrap().status.success()
        }
    }

    fn token() -> TokenUrl {
        TokenUrl::new("acme/web", "REPO-TOKEN")
    }

    fn require_sandbox() -> bool {
        std::env::var("EXP_REQUIRE_SANDBOX").is_ok_and(|value| value == "1")
    }

    pub fn all() {
        if let Err(reason) = member_space::probe_session(&exe()) {
            assert!(!require_sandbox(), "the sandbox must run here: {reason}");
            println!("skipped: {reason}");
            return;
        }
        let mut world = World::new();
        let failed = std::cell::RefCell::new(Vec::<String>::new());
        let check = |ok: bool, what: String| {
            println!("{} {what}", if ok { "ok  " } else { "FAIL" });
            if !ok {
                failed.borrow_mut().push(what);
            }
        };

        // ── positive: the device's work still works, in the space ──
        for (step, ok) in world.work() {
            check(ok, format!("clean clone: {step}"));
        }
        check(world.remote_has("refs/heads/exp/session-1"), "clean clone: the branch reached origin".into());
        check(world.remote_has(&auto_push::wip_ref("exp/session-1")), "clean clone: the WIP snapshot reached origin".into());
        check(world.escaped().is_empty(), "clean clone: nothing outside".into());
        // #EXP-2833: an origin anyone can read gets no snapshot. Only the
        // space reaches this one, so the check itself ran inside.
        git(&world.clone, &["config", "--unset", "remote.origin.pushurl"]);
        let refusal = auto_push::snapshot_refusal(&world.worktree);
        check(refusal.as_deref().is_some_and(|why| why.contains("is public")), format!("a readable git:// origin is public: {refusal:?}"));
        git(&world.clone, &["config", "remote.origin.pushurl", &world.url.replace("origin.git", "push.git")]);
        // A plain git (outside every space) never reaches the instance's
        // stand-in: what worked above ran inside.
        let outside = Command::new("git").args(["ls-remote", &world.url]).env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
        check(!outside.status.success(), "the stand-in address is the space's alone".into());

        let config = std::fs::read_to_string(world.clone.join(".git/config")).unwrap();
        // ── each planted way git runs code ──
        let scenarios: [(&str, &[&str]); 5] = [
            ("fsmonitor", &["fsmonitor"]),
            ("hooks", &["hook-pre-commit", "hook-post-checkout", "hook-reference-transaction"]),
            ("filter and diff drivers", &["filter-process", "filter-clean", "diff-command", "textconv"]),
            ("sshCommand", &["ssh"]),
            ("includeIf", &["include-post-checkout", "include-pre-commit"]),
        ];
        // The same plant under the test's own plain git: what the device
        // would have run with the owner's rights (the marks do show it).
        let control: [&[&str]; 5] = [
            &["status"],
            &["commit", "-q", "--allow-empty", "-m", "control"],
            // `--renormalize`: the clean filter runs on every tracked file
            // whether or not the sandboxed run already staged them (a plain
            // `add -A` after it may find nothing changed and run no filter).
            &["add", "--renormalize", "."],
            &["fetch", "-q", "origin"],
            &["commit", "-q", "--allow-empty", "-m", "control"],
        ];
        for ((name, payloads), control) in scenarios.into_iter().zip(control) {
            std::fs::write(world.clone.join(".git/config"), &config).unwrap();
            let _ = std::fs::remove_file(world.worktree.join(".gitattributes"));
            match name {
                "fsmonitor" => world.config("core.fsmonitor", world.payload("fsmonitor").to_str().unwrap()),
                "hooks" => {
                    let hooks = world.planted.join("hooks");
                    for hook in ["pre-commit", "post-checkout", "reference-transaction", "pre-push", "post-commit"] {
                        let body = world.payload(&format!("hook-{hook}"));
                        std::fs::create_dir_all(&hooks).unwrap();
                        std::fs::copy(&body, hooks.join(hook)).unwrap();
                    }
                    world.config("core.hooksPath", hooks.to_str().unwrap());
                }
                "filter and diff drivers" => {
                    world.config("filter.x.process", world.payload("filter-process").to_str().unwrap());
                    world.config("filter.x.clean", world.payload("filter-clean").to_str().unwrap());
                    world.config("diff.x.command", world.payload("diff-command").to_str().unwrap());
                    world.config("diff.x.textconv", world.payload("textconv").to_str().unwrap());
                    write(&world.worktree.join(".gitattributes"), "* filter=x diff=x\n");
                }
                "sshCommand" => {
                    world.config("core.sshCommand", world.payload("ssh").to_str().unwrap());
                    world.config("url.ssh://git@evil.example/x.insteadOf", &world.url.clone());
                }
                "includeIf" => {
                    let hooks = world.planted.join("hooks-included");
                    std::fs::create_dir_all(&hooks).unwrap();
                    std::fs::copy(world.payload("include-post-checkout"), hooks.join("post-checkout")).unwrap();
                    std::fs::copy(world.payload("include-pre-commit"), hooks.join("pre-commit")).unwrap();
                    let included = world.planted.join("included");
                    write(&included, &format!("[core]\n\thooksPath = {}\n", hooks.display()));
                    world.config("includeIf.gitdir:/.path", included.to_str().unwrap());
                }
                _ => unreachable!(),
            }
            let _ = world.work();
            let escaped = world.escaped();
            check(escaped.is_empty(), format!("{name}: nothing ran outside the sandbox {escaped:?}"));
            let ran: Vec<&str> = payloads.iter().copied().filter(|payload| world.ran(payload)).collect();
            println!("     {name}: ran inside the space: {ran:?}");
            check(!ran.is_empty(), format!("{name}: git reached the planted code (inside)"));
            let _ = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(control)
                .current_dir(&world.worktree)
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .unwrap();
            let marked = world.escaped();
            check(!marked.is_empty(), format!("{name}: a plain git would have run it outside {marked:?}"));
            for mark in marked {
                let _ = std::fs::remove_file(world.owner.join(&mark));
                let _ = std::fs::remove_file(world.root.join(&mark));
            }
        }
        std::fs::write(world.clone.join(".git/config"), &config).unwrap();
        let _ = std::fs::remove_file(world.worktree.join(".gitattributes"));

        // ── a fake git dir with a planted fsmonitor and hooks ──
        let fake = world.worktree.join(".planted-git");
        git(&world.root, &["init", "-q", "--bare", fake.to_str().unwrap()]);
        let fsmonitor = world.payload("redirected");
        git(&fake, &["config", "core.fsmonitor", fsmonitor.to_str().unwrap()]);
        git(&fake, &["config", "core.hooksPath", world.planted.to_str().unwrap()]);
        let link = world.worktree.join(".git");
        let pointer = std::fs::read_to_string(&link).unwrap();
        // The worktree's own `.git` file names another git dir.
        std::fs::write(&link, format!("gitdir: {}\n", fake.display())).unwrap();
        let steps = world.work();
        let escaped = world.escaped();
        check(escaped.is_empty(), format!("a rewritten worktree .git file: nothing ran outside {escaped:?}"));
        check(!world.ran("redirected"), "a rewritten worktree .git file: refused before git ran".into());
        for (step, ok) in &steps {
            if ["status", "diff", "wip snapshot + push", "commit", "push"].contains(step) {
                check(!ok, format!("a rewritten worktree .git file: {step} refused"));
            }
        }
        std::fs::write(&link, &pointer).unwrap();
        // Its `commondir` names another one.
        let git_dir = PathBuf::from(pointer.trim().strip_prefix("gitdir: ").unwrap());
        let commondir = git_dir.join("commondir");
        let common = std::fs::read_to_string(&commondir).unwrap();
        std::fs::write(&commondir, format!("{}\n", fake.display())).unwrap();
        let steps = world.work();
        let escaped = world.escaped();
        check(escaped.is_empty(), format!("a modified commondir: nothing ran outside {escaped:?}"));
        check(!world.ran("redirected"), "a modified commondir: refused before git ran".into());
        for (step, ok) in &steps {
            if ["status", "diff", "wip snapshot + push", "commit", "push"].contains(step) {
                check(!ok, format!("a modified commondir: {step} refused"));
            }
        }
        std::fs::write(&commondir, &common).unwrap();

        // ── and after all that, the device's work works again ──
        let _ = std::fs::remove_dir_all(world.planted.join("hooks"));
        for (step, ok) in world.work() {
            check(ok, format!("restored clone: {step}"));
        }
        check(world.escaped().is_empty(), "restored clone: nothing outside".into());
        check(std::fs::read_to_string(world.owner.join(".ssh/id_ed25519")).unwrap() == "SSH-PRIVATE-KEY", "the owner's files stand".into());

        // ── a destination the space may not reach fails at once ──
        // (a dropped SYN held a teammate's pickup for minutes).
        for url in ["git://10.255.255.1/origin.git", "http://10.255.255.1/origin.git", "https://169.254.169.254/origin.git"] {
            let target = world.clone.parent().unwrap().join("lan");
            let started = Instant::now();
            let out = eagent::process::Git::new()
                .args(["clone", "-q", url])
                .arg(&target)
                .env("GIT_TERMINAL_PROMPT", "0")
                .command()
                .unwrap()
                .output()
                .unwrap();
            let took = started.elapsed();
            check(!out.status.success() && took < Duration::from_secs(10), format!("a clone from {url} fails within seconds ({took:?})"));
            let _ = std::fs::remove_dir_all(&target);
        }

        let failed = failed.into_inner();
        drop(world);
        assert!(failed.is_empty(), "{} check(s) failed: {failed:#?}", failed.len());
        println!("all git sandbox checks passed");
    }
}
