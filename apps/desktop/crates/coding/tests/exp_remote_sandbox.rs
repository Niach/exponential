//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`):
//! hosted repositories (`exp://` remotes, `git-remote-exp`) inside a device
//! sandbox. A stand-in for the instance serves two repositories of one team,
//! each behind its own repo token (the token IS the repository, as
//! `/api/ecode/git/*` does). On the device both are cloned into the team's
//! sandbox; then
//!
//! - the device's own sandboxed git (`coding::git_space`): the first clone
//!   (the op's token), a fetch with no token but the clone's credential
//!   file, a commit and its push;
//! - a teammate's session (`session_sandbox::wrap`, its program a shell):
//!   fetch and push through `/exp/bin/git-remote-exp`, which signs in with
//!   the repository's own token alone;
//! - and what that session cannot reach: the other repository's token (its
//!   clone's credential file), the owner's account, any token in its
//!   environment; the instance sees no credential from it but its own
//!   repository's, so asking for the other repository answers its own.
//!
//! The binary is its own launcher and, started as `git-remote-exp`, the
//! helper (as the CLI and the desktop app are). Skipped, saying why, where
//! the machine cannot run spaces; `EXP_REQUIRE_SANDBOX=1` (the PR gate) makes
//! that a failure.

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("skipped: Linux only");
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    member_space::run_if_requested();
    if git_remote_exp::invoked_as_helper() {
        api::http::init();
        return git_remote_exp::main_with(coding::ecode_helper::helper_auth);
    }
    linux::all();
    std::process::ExitCode::SUCCESS
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::{Arc, Mutex};

    use coding::git_worktree::{self, TokenUrl};
    use coding::session_sandbox::{self, Launch, Reach, TeamDirs};
    use serde_json::{json, Value};

    const TEAM: &str = "team-1";
    const EXPIRES: &str = "2099-01-01T00:00:00Z";
    /// The repositories: (token, name). The token alone names one.
    const REPOS: [(&str, &str); 2] = [("expg_alpha.mac", "alpha"), ("expg_beta.mac", "beta")];

    fn exe() -> PathBuf {
        std::env::current_exe().unwrap().canonicalize().unwrap()
    }

    #[derive(Default)]
    struct Repo {
        refs: BTreeMap<String, String>,
        /// (seq, key)
        packs: Vec<(u64, String)>,
    }

    #[derive(Default)]
    struct State {
        repos: BTreeMap<String, Repo>,
        seq: u64,
        /// Every bearer a request carried.
        seen: Vec<String>,
    }

    fn respond(stream: &mut TcpStream, status: u16, body: &[u8]) {
        let _ = write!(stream, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
        let _ = stream.write_all(body);
        let _ = stream.flush();
    }

    /// The instance's `/api/ecode/git/*` stand-in; presigned URLs point back
    /// at the address the request came to (the host's loopback, or the
    /// stand-in address a space reaches it at).
    fn serve(bucket: PathBuf) -> (u16, Arc<Mutex<State>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        std::fs::create_dir_all(&bucket).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (shared, bucket) = (shared.clone(), bucket.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut head = String::new();
                    reader.read_line(&mut head).unwrap();
                    let (mut length, mut auth, mut host) = (0usize, String::new(), String::new());
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                        if let Some((name, value)) = line.split_once(':') {
                            match name.to_ascii_lowercase().as_str() {
                                "content-length" => length = value.trim().parse().unwrap_or(0),
                                "authorization" => auth = value.trim().to_string(),
                                "host" => host = value.trim().to_string(),
                                _ => {}
                            }
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let mut parts = head.split_whitespace();
                    let (method, path) = (parts.next().unwrap().to_string(), parts.next().unwrap().to_string());
                    let base = format!("http://{host}");
                    if let Some(key) = path.strip_prefix("/bucket/") {
                        let file = bucket.join(key.replace('/', "__"));
                        if method == "PUT" {
                            std::fs::write(&file, &body).unwrap();
                            return respond(&mut stream, 200, b"");
                        }
                        return match std::fs::read(&file) {
                            Ok(bytes) => respond(&mut stream, 200, &bytes),
                            Err(_) => respond(&mut stream, 404, b""),
                        };
                    }
                    let bearer = auth.strip_prefix("Bearer ").unwrap_or_default().to_string();
                    let mut s = shared.lock().unwrap();
                    s.seen.push(bearer.clone());
                    let Some(name) = REPOS.iter().find(|(token, _)| *token == bearer).map(|(_, name)| name.to_string()) else {
                        drop(s);
                        return respond(&mut stream, 401, br#"{"error":"Unauthorized"}"#);
                    };
                    let input: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let rest = path.trim_start_matches("/api/ecode/git/");
                    let (op, query) = rest.split_once('?').unwrap_or((rest, ""));
                    s.seq += 1;
                    let seq = s.seq;
                    let repo = s.repos.entry(name.clone()).or_default();
                    let answer: (u16, Value) = match op {
                        "refs" => (200, json!({ "head": "refs/heads/main", "refs": repo.refs })),
                        "packs" => {
                            let after: u64 = query.trim_start_matches("after=").parse().unwrap_or(0);
                            let packs: Vec<Value> = repo
                                .packs
                                .iter()
                                .filter(|p| p.0 > after)
                                .map(|p| json!({ "id": format!("p{}", p.0), "seq": p.0, "bytes": 1, "url": format!("{base}/bucket/{}", p.1) }))
                                .collect();
                            (200, json!({ "packs": packs }))
                        }
                        "upload" => {
                            let key = format!("ecode/{name}/{seq}.pack");
                            (200, json!({ "key": key, "url": format!("{base}/bucket/{key}") }))
                        }
                        "push" => {
                            let updates = input["updates"].as_array().cloned().unwrap_or_default();
                            if updates.iter().any(|u| repo.refs.get(u["ref"].as_str().unwrap()).map(String::as_str) != u["old"].as_str()) {
                                (409, json!({ "ok": false }))
                            } else {
                                if let Some(key) = input["pack"].as_str() {
                                    repo.packs.push((seq, key.to_string()));
                                }
                                for u in updates {
                                    let name = u["ref"].as_str().unwrap().to_string();
                                    match u["new"].as_str() {
                                        Some(sha) => repo.refs.insert(name, sha.to_string()),
                                        None => repo.refs.remove(&name),
                                    };
                                }
                                (200, json!({ "ok": true }))
                            }
                        }
                        _ => (404, json!({ "error": "Not found" })),
                    };
                    drop(s);
                    respond(&mut stream, answer.0, answer.1.to_string().as_bytes());
                });
            }
        });
        (port, state)
    }

    /// The test's own git on the host (seeding the remotes), the helper on
    /// its PATH signing in from `EXP_GIT_TOKEN`.
    fn host_git(cwd: &Path, bin: &Path, server: &str, token: &str, args: &[&str]) -> String {
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "init.defaultBranch=main"])
            .args(args)
            .current_dir(cwd)
            .env("PATH", path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("EXP_GIT_SERVER", server)
            .env("EXP_GIT_TOKEN", token)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn token_url(name: &str) -> TokenUrl {
        let token = REPOS.iter().find(|(_, repo)| *repo == name).unwrap().0;
        TokenUrl::from_credentials(ecode::Credentials::new(&format!("exp://acme/{name}"), "exp", token, Some(EXPIRES.into())).unwrap())
    }

    fn require_sandbox() -> bool {
        std::env::var("EXP_REQUIRE_SANDBOX").is_ok_and(|value| value == "1")
    }

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn all() {
        if let Err(reason) = member_space::probe_session(&exe()) {
            assert!(!require_sandbox(), "the sandbox must run here: {reason}");
            println!("skipped: {reason}");
            return;
        }
        let root = std::env::temp_dir().join(format!("exp-remote-sandbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let _cleanup = TempDir(root.clone());
        let owner = root.join("owner");
        let data = owner.join(".local/share/exponential");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("accounts.json"), r#"{"token":"OWNER-ACCOUNT-KEY"}"#).unwrap();

        let (port, state) = serve(root.join("bucket"));
        let server = format!("http://127.0.0.1:{port}");
        let bin = root.join("bin");
        git_remote_exp::install_link(&exe(), &bin).unwrap();

        // The remotes: alpha with `main`, beta with a commit of its own.
        let mut heads = BTreeMap::new();
        for (token, name) in REPOS {
            let seed = root.join("seed").join(name);
            std::fs::create_dir_all(&seed).unwrap();
            host_git(&seed, &bin, &server, token, &["init", "-q"]);
            std::fs::write(seed.join("README.md"), format!("{name}\n")).unwrap();
            host_git(&seed, &bin, &server, token, &["add", "-A"]);
            host_git(&seed, &bin, &server, token, &["commit", "-q", "-m", name]);
            host_git(&seed, &bin, &server, token, &["push", "-q", &format!("exp://acme/{name}"), "main"]);
            heads.insert(name, host_git(&seed, &bin, &server, token, &["rev-parse", "HEAD"]));
        }
        assert_eq!(state.lock().unwrap().repos["beta"].refs["refs/heads/main"], heads["beta"]);

        let failed = std::cell::RefCell::new(Vec::<String>::new());
        let check = |ok: bool, what: &str| {
            println!("{} {what}", if ok { "ok  " } else { "FAIL" });
            if !ok {
                failed.borrow_mut().push(what.to_string());
            }
        };

        // ── the device's own git, in its git space ──
        coding::session_sandbox::set_probed(exe(), Ok(()));
        coding::git_space::install(&data, &server);
        let team = TeamDirs::of(&data, TEAM).unwrap();
        let (home, host) = team.ensure("s-1").unwrap();
        state.lock().unwrap().seen.clear();
        let mut clones = BTreeMap::new();
        for (_, name) in REPOS {
            let url = token_url(name);
            let clone = git_worktree::ensure_clone(&team.repos_root(), &format!("acme/{name}"), &url);
            check(clone.is_ok(), &format!("first clone of exp://acme/{name} (the op's token): {:?}", clone.as_ref().err()));
            let Ok(clone) = clone else { continue };
            check(coding::git_credentials::ensure(&clone, &url, Some(EXPIRES)).is_ok(), &format!("{name}'s credential file"));
            clones.insert(name, clone.canonicalize().unwrap());
        }
        assert_eq!(clones.len(), 2, "{:?}", failed.borrow());
        let (alpha, beta) = (&clones["alpha"], &clones["beta"]);
        let fetch = eagent::process::Git::new().current_dir(alpha).args(["fetch", "-q", "origin"]).command().unwrap().output().unwrap();
        check(fetch.status.success(), &format!("fetch with the clone's file alone: {}", String::from_utf8_lossy(&fetch.stderr)));
        let worktree = git_worktree::create_worktree(alpha, "exp/session-1", "origin/main", &token_url("alpha")).expect("worktree add");
        std::fs::write(worktree.join("device.txt"), "device\n").unwrap();
        check(coding::scm::stage_all_and_commit(&worktree, "device", Some(("t", "t@example.com"))).is_ok(), "commit");
        check(coding::scm::push(&worktree, &token_url("alpha"), "exp/session-1").is_ok(), "push");
        check(state.lock().unwrap().repos["alpha"].refs.contains_key("refs/heads/exp/session-1"), "the push landed on alpha");

        // ── a teammate's session ──
        state.lock().unwrap().seen.clear();
        let launch = Launch {
            label: "mint".into(),
            exe: exe(),
            dirs: team.clone(),
            home,
            host,
            hosts: Vec::new(),
            reach: Reach::new(&server),
            login: ("CLAUDE_CONFIG_DIR".into(), "/space/.claude".into()),
            files: None,
        };
        let wrap = session_sandbox::wrap(&launch, Path::new("/bin/sh"), &worktree, Some(alpha), Vec::new(), Vec::new()).unwrap();
        let mut spec: member_space::Spec = serde_json::from_value(wrap.spec).unwrap();
        let beta_file = beta.join(".git/exp-git-credentials");
        assert!(std::fs::read_to_string(&beta_file).unwrap().contains("expg_beta"));
        let script = format!(
            r#"
git -c user.name=s -c user.email=s@example.com commit -q --allow-empty -m inside || echo FAIL-commit
git fetch -q origin && echo OK-fetch
git push -q origin HEAD:refs/heads/from-session && echo OK-push
echo HELPER=$(command -v git-remote-exp)
cat '{beta_file}' 2>/dev/null && echo LEAK-other-file
cat '{account}' 2>/dev/null && echo LEAK-account
ls '{beta}' >/dev/null 2>&1 && echo LEAK-other-clone
env | grep -q expg_ && echo LEAK-env
grep -rqsI -e expg_beta -e OWNER-ACCOUNT-KEY /space /exp '{repos}' && echo LEAK-somewhere
echo OTHER=$(git ls-remote exp://acme/beta refs/heads/main 2>/dev/null)
"#,
            beta_file = beta_file.display(),
            account = data.join("accounts.json").display(),
            beta = beta.display(),
            repos = team.repos_root().display(),
        );
        spec.args = vec!["/bin/sh".into(), "-c".into(), script];
        let out = member_space::session_command(&exe(), &spec).output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        println!("{stdout}");
        if !out.stderr.is_empty() {
            println!("stderr: {}", String::from_utf8_lossy(&out.stderr));
        }
        check(out.status.success(), "the session ran");
        check(stdout.contains("HELPER=/exp/bin/git-remote-exp"), "the helper is /exp/bin/git-remote-exp");
        check(stdout.contains("OK-fetch"), "a session's fetch of exp://");
        check(stdout.contains("OK-push"), "a session's push to exp://");
        check(state.lock().unwrap().repos["alpha"].refs.contains_key("refs/heads/from-session"), "the session's push landed on alpha");
        check(!stdout.contains("LEAK"), "no other token, account or clone inside");
        check(!stdout.contains(&heads["beta"]), "the other repository's refs never answer");
        let seen = state.lock().unwrap().seen.clone();
        check(!seen.is_empty() && seen.iter().all(|token| token == "expg_alpha.mac"), &format!("the session's only credential is alpha's ({} requests)", seen.len()));
        check(state.lock().unwrap().repos["beta"].refs.len() == 1, "beta untouched");

        let failed = failed.into_inner();
        assert!(failed.is_empty(), "failed: {failed:?}");
        println!("all exp:// sandbox checks passed");
    }
}
