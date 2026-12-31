//! #EXP-1616: `git clone/fetch/push exp://…` end to end, with real git
//! driving this helper against a stand-in for the server (`/api/ecode/git/*`
//! with the same semantics: refs by compare-and-swap, packs in a bucket that
//! is a directory here, presigned URLs that point back at it). Then the
//! device jobs of eCode's forge on the same remote: mergeability, a squash
//! commit, files, a repack, and THE BACKUP TEST: back up, wipe, restore, and
//! verify the refs and every object.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

#[derive(Default)]
struct Remote {
    refs: BTreeMap<String, String>,
    /// (id, seq, key, superseded)
    packs: Vec<(String, u64, String, bool)>,
    bundles: Vec<(String, BTreeMap<String, String>)>,
    seq: u64,
    /// Packs read from the bucket.
    downloads: usize,
    /// `packs` answers real sizes (else 1 each: a repack takes them all).
    real_sizes: bool,
}

struct Server {
    url: String,
    state: Arc<Mutex<Remote>>,
    bucket: PathBuf,
}

fn respond(stream: &mut std::net::TcpStream, status: u16, body: &[u8], kind: &str) {
    let _ = write!(stream, "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

impl Server {
    fn start(root: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let state = Arc::new(Mutex::new(Remote::default()));
        let bucket = root.join("bucket");
        std::fs::create_dir_all(&bucket).unwrap();
        let (shared, dir, base) = (state.clone(), bucket.clone(), url.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (shared, dir, base) = (shared.clone(), dir.clone(), base.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut head = String::new();
                    reader.read_line(&mut head).unwrap();
                    let mut length = 0usize;
                    let mut auth = String::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                        if let Some((name, value)) = line.split_once(':') {
                            if name.eq_ignore_ascii_case("content-length") {
                                length = value.trim().parse().unwrap_or(0);
                            }
                            if name.eq_ignore_ascii_case("authorization") {
                                auth = value.trim().to_string();
                            }
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let mut parts = head.split_whitespace();
                    let (method, path) = (parts.next().unwrap().to_string(), parts.next().unwrap().to_string());
                    // The bucket: presigned URLs land here.
                    if let Some(key) = path.strip_prefix("/bucket/") {
                        let file = dir.join(key.replace('/', "__"));
                        if method == "PUT" {
                            std::fs::write(&file, &body).unwrap();
                            return respond(&mut stream, 200, b"", "text/plain");
                        }
                        shared.lock().unwrap().downloads += 1;
                        return match std::fs::read(&file) {
                            Ok(bytes) => respond(&mut stream, 200, &bytes, "application/octet-stream"),
                            Err(_) => respond(&mut stream, 404, b"", "text/plain"),
                        };
                    }
                    if auth != "Bearer expg_test" {
                        return respond(&mut stream, 401, br#"{"error":"Unauthorized"}"#, "application/json");
                    }
                    let input: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let (op, query) = path.trim_start_matches("/api/ecode/git/").split_once('?').map_or((path.trim_start_matches("/api/ecode/git/").to_string(), String::new()), |(a, b)| (a.to_string(), b.to_string()));
                    let mut s = shared.lock().unwrap();
                    let answer: (u16, Value) = match op.as_str() {
                        "refs" => (200, json!({ "head": "refs/heads/main", "refs": s.refs })),
                        "packs" => {
                            let after: u64 = query.trim_start_matches("after=").parse().unwrap_or(0);
                            let size = |key: &str| if s.real_sizes { std::fs::metadata(dir.join(key.replace('/', "__"))).unwrap().len() } else { 1 };
                            let packs: Vec<Value> = s
                                .packs
                                .iter()
                                .filter(|p| !p.3 && p.1 > after)
                                .map(|p| json!({ "id": p.0, "seq": p.1, "bytes": size(&p.2), "url": format!("{base}/bucket/{}", p.2) }))
                                .collect();
                            (200, json!({ "packs": packs }))
                        }
                        "upload" => {
                            s.seq += 1;
                            let key = format!("ecode/t/r/{}s/{}.{}", input["kind"].as_str().unwrap(), s.seq, input["kind"].as_str().unwrap());
                            (200, json!({ "key": key, "url": format!("{base}/bucket/{key}") }))
                        }
                        "push" => {
                            let updates = input["updates"].as_array().cloned().unwrap_or_default();
                            let moved = updates.iter().find(|u| s.refs.get(u["ref"].as_str().unwrap()).map(String::as_str) != u["old"].as_str());
                            if let Some(moved) = moved {
                                (409, json!({ "ok": false, "rejected": moved["ref"] }))
                            } else {
                                if let Some(key) = input["pack"].as_str() {
                                    s.seq += 1;
                                    let seq = s.seq;
                                    s.packs.push((format!("p{seq}"), seq, key.to_string(), false));
                                }
                                for u in updates {
                                    let name = u["ref"].as_str().unwrap().to_string();
                                    match u["new"].as_str() {
                                        Some(sha) => s.refs.insert(name, sha.to_string()),
                                        None => s.refs.remove(&name),
                                    };
                                }
                                (200, json!({ "ok": true }))
                            }
                        }
                        "object" => (200, json!({ "url": format!("{base}/bucket/{}", query.trim_start_matches("key=")) })),
                        "bundle" => {
                            let refs = serde_json::from_value(input["refs"].clone()).unwrap();
                            s.bundles.push((input["key"].as_str().unwrap().to_string(), refs));
                            (200, json!({ "ok": true }))
                        }
                        "repack" | "restore" => {
                            let replaces: Vec<String> = input["replaces"].as_array().map(|a| a.iter().map(|v| v.as_str().unwrap().to_string()).collect()).unwrap_or_default();
                            for pack in s.packs.iter_mut() {
                                if op == "restore" || replaces.contains(&pack.0) {
                                    pack.3 = true;
                                }
                            }
                            s.seq += 1;
                            let seq = s.seq;
                            s.packs.push((format!("p{seq}"), seq, input["pack"].as_str().unwrap().to_string(), false));
                            if op == "restore" {
                                s.refs = serde_json::from_value(input["refs"].clone()).unwrap();
                            }
                            (200, json!({ "ok": true }))
                        }
                        _ => (404, json!({ "error": "Not found" })),
                    };
                    drop(s);
                    respond(&mut stream, answer.0, answer.1.to_string().as_bytes(), "application/json");
                });
            }
        });
        Self { url, state, bucket }
    }
}

fn git(dir: &Path, args: &[&str], server: &str) -> (bool, String) {
    git_with_tmp(dir, args, server, None)
}

fn git_with_tmp(dir: &Path, args: &[&str], server: &str, tmp: Option<&Path>) -> (bool, String) {
    static INSTALLED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let helper_dir = INSTALLED.get_or_init(|| {
        let dir = tempdir("installed");
        git_remote_exp::install_link(&helper_program(), &dir).unwrap();
        dir
    });
    git_with_helper(helper_dir, dir, args, server, tmp)
}

/// The program that answers as the helper: this crate's own, or (#EXP-2932)
/// the built CLI or desktop app the Windows workflow names.
fn helper_program() -> PathBuf {
    std::env::var_os("EXP_TEST_HELPER_PROGRAM").map_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_git-remote-exp")), PathBuf::from)
}

fn git_with_helper(helper_dir: &Path, dir: &Path, args: &[&str], server: &str, tmp: Option<&Path>) -> (bool, String) {
    // Git for Windows puts only its `cmd` on a person's PATH: a build
    // machine's `usr\bin` (with `sh`) must not help the helper start.
    let base = std::env::var_os("PATH").unwrap_or_default();
    // Nor may an installed Exponential's own helper answer for a missing one.
    let base = std::env::split_paths(&base).filter(|entry| std::fs::symlink_metadata(entry.join("git-remote-exp")).is_err()).filter(|entry| {
        let entry = entry.to_string_lossy().to_lowercase().replace('/', "\\");
        !cfg!(windows) || entry.trim_end_matches('\\').ends_with(r"git\cmd") || !(entry.contains(r"\git\") || entry.contains("msys") || entry.contains("mingw"))
    });
    let path = std::env::join_paths(std::iter::once(helper_dir.to_path_buf()).chain(base)).unwrap();
    let mut command = Command::new("git");
    if let Some(tmp) = tmp {
        for key in if cfg!(windows) { &["TMP", "TEMP"][..] } else { &["TMPDIR"] } {
            command.env(key, tmp);
        }
    }
    let out = command
        .current_dir(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "init.defaultBranch=main", "-c", "core.hooksPath=/dev/null", "-c", "core.autocrlf=false"])
        // A newer git's maintenance repacks in the background after a fetch.
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
        .args(args)
        .env("PATH", path)
        .env("EXP_GIT_SERVER", server)
        .env("EXP_GIT_TOKEN", "expg_test")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn ok(dir: &Path, args: &[&str], server: &str) -> String {
    let (success, out) = git(dir, args, server);
    assert!(success, "git {args:?} failed:\n{out}");
    out.trim().to_string()
}

fn commit(dir: &Path, server: &str, file: &str, text: &str) -> String {
    std::fs::write(dir.join(file), text).unwrap();
    ok(dir, &["add", "-A"], server);
    ok(dir, &["commit", "-q", "-m", &format!("{file}: {text}")], server);
    ok(dir, &["rev-parse", "HEAD"], server)
}

fn tempdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("git-remote-exp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn clone_fetch_push_jobs_and_a_restored_backup() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    let root = tempdir("roundtrip");
    let server = Server::start(&root);
    let url = "exp://team/app";

    // ── push: a first commit creates main, a second is a fast-forward ──
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    ok(&work, &["init", "-q"], &server.url);
    let c1 = commit(&work, &server.url, "a.txt", "one\n");
    ok(&work, &["remote", "add", "origin", url], &server.url);
    ok(&work, &["push", "-q", "origin", "main"], &server.url);
    let c2 = commit(&work, &server.url, "a.txt", "one\ntwo\n");
    ok(&work, &["push", "-q", "origin", "main"], &server.url);
    assert_eq!(server.state.lock().unwrap().refs.get("refs/heads/main"), Some(&c2));
    assert_eq!(server.state.lock().unwrap().packs.len(), 2, "one pack per push");

    // A topic branch for the forge jobs below.
    ok(&work, &["checkout", "-q", "-b", "topic"], &server.url);
    let t1 = commit(&work, &server.url, "b.txt", "topic\n");
    ok(&work, &["push", "-q", "origin", "topic"], &server.url);

    // ── clone: every object, HEAD on the default branch ──
    let clone = root.join("clone");
    ok(&root, &["clone", "-q", url, clone.to_str().unwrap()], &server.url);
    assert_eq!(ok(&clone, &["rev-parse", "HEAD"], &server.url), c2);
    assert_eq!(std::fs::read_to_string(clone.join("a.txt")).unwrap(), "one\ntwo\n");
    assert_eq!(ok(&clone, &["rev-parse", "origin/topic"], &server.url), t1);

    // ── a stale clone's push is not a fast-forward: refused ──
    ok(&work, &["checkout", "-q", "main"], &server.url);
    let c3 = commit(&work, &server.url, "c.txt", "three\n");
    ok(&work, &["push", "-q", "origin", "main"], &server.url);
    commit(&clone, &server.url, "d.txt", "stale\n");
    let (pushed, out) = git(&clone, &["push", "origin", "main"], &server.url);
    assert!(!pushed, "a non-fast-forward push must fail:\n{out}");
    assert_eq!(server.state.lock().unwrap().refs.get("refs/heads/main"), Some(&c3));
    // fetch brings the new commit; a forced push is allowed.
    ok(&clone, &["fetch", "-q", "origin"], &server.url);
    assert_eq!(ok(&clone, &["rev-parse", "origin/main"], &server.url), c3);

    // ── the forge's device jobs, on a job cache ──
    let remote = ecode::exp_git::ExpGit::new(&server.url, "expg_test").unwrap();
    let cache = root.join("cache.git");
    let run = |args: Value| ecode::exp_jobs::run_job(&remote, &cache, &args).unwrap();
    assert_eq!(run(json!({ "op": "mergeability", "base": c3, "head": t1 })), json!({ "mergeability": "clean", "conflicts": [] }));
    let files = run(json!({ "op": "files", "base": c3, "head": t1 }));
    assert_eq!(files["files"][0]["path"], "b.txt");
    assert_eq!(files["files"][0]["change"], "added");
    assert_eq!(files["files"][0]["additions"], 1);
    assert_eq!(run(json!({ "op": "is_ancestor", "ancestor": c1, "of": c3 })), json!({ "yes": true }));
    // #FEED-412: the nearest of the candidates below, whatever their order; none = null.
    for candidates in [json!([c1, c2, t1]), json!([t1, c2, c1])] {
        assert_eq!(run(json!({ "op": "nearest_ancestor", "of": c3, "candidates": candidates })), json!({ "sha": c2 }));
    }
    assert_eq!(run(json!({ "op": "nearest_ancestor", "of": c3, "candidates": [t1] })), json!({ "sha": null }));
    // #EXP-1617: a file at a commit (our CI's pipeline read), and a missing one.
    assert_eq!(run(json!({ "op": "read_file", "sha": c3, "path": "c.txt" })), json!({ "text": "three\n" }));
    assert_eq!(run(json!({ "op": "read_file", "sha": c1, "path": "c.txt" })), json!({ "text": null }));
    assert_eq!(run(json!({ "op": "list_dir", "sha": c3, "path": "nope" })), json!({ "files": null }));
    let squash = run(json!({ "op": "squash", "base": c3, "head": t1, "message": "Topic (#1)", "author": "Ada Lovelace <ada@example.com>" }));
    let merged = squash["sha"].as_str().unwrap().to_string();
    // #EXP-1617: the PR's author, the job's identity as committer.
    assert_eq!(ok(&cache, &["log", "-1", "--format=%an <%ae>|%cn", &merged], &server.url), "Ada Lovelace <ada@example.com>|Exponential");
    // #FEED-318: the same landing as a merge commit: both histories are its parents.
    let kept = run(json!({ "op": "merge", "base": c3, "head": t1, "message": "Topic (#1)", "author": "Ada Lovelace <ada@example.com>" }));
    let kept = kept["sha"].as_str().unwrap();
    assert_eq!(ok(&cache, &["log", "-1", "--format=%P|%an|%cn", kept], &server.url), format!("{c3} {t1}|Ada Lovelace|Exponential"));
    assert_eq!(ok(&cache, &["rev-parse", &format!("{kept}^{{tree}}")], &server.url), ok(&cache, &["rev-parse", &format!("{merged}^{{tree}}")], &server.url));
    // #EXP-1617: the merge train's batch, composed like the GitHub train: one
    // clean unit on main, the head's objects in the bucket, no ref moved.
    let packs_before = server.state.lock().unwrap().packs.len();
    let unit = json!([{ "prs": [{ "number": 1, "head_sha": t1, "title": "Topic", "author": "Ada Lovelace <ada@example.com>" }] }]);
    let composed = run(json!({ "op": "compose", "train_id": "t1", "base_sha": c3, "mode": "test", "units": unit }));
    let outcome = &composed["outcome"];
    assert_eq!(outcome["units"], json!([{ "prs": [1], "outcome": "composed", "files": [], "resolved": [] }]), "{composed}");
    assert_eq!((outcome["checks"].clone(), outcome["error"].clone(), composed["dispatch"].clone()), (json!("none"), Value::Null, json!([])));
    let train_head = outcome["head"].as_str().unwrap().to_string();
    assert_eq!(ok(&cache, &["log", "-1", "--format=%s|%an <%ae>|%cn", &train_head], &server.url), "Topic (#1)|Ada Lovelace <ada@example.com>|Exponential");
    assert_eq!(ok(&cache, &["rev-parse", &format!("{train_head}^")], &server.url), c3);
    assert_eq!(server.state.lock().unwrap().packs.len(), packs_before + 1, "the composed head went up as a pack");
    assert_eq!(ok(&cache, &["worktree", "list", "--porcelain"], &server.url).matches("worktree ").count(), 1, "the throwaway worktree is gone");
    // The job moved no ref: the server's CAS does (as ecodeForge would).
    {
        let mut s = server.state.lock().unwrap();
        assert_eq!(s.refs.get("refs/heads/main"), Some(&c3));
        s.refs.insert("refs/heads/main".into(), merged.clone());
    }
    ok(&clone, &["fetch", "-q", "origin"], &server.url);
    assert_eq!(ok(&clone, &["rev-parse", "origin/main^"], &server.url), c3, "the squash commit sits on the base");
    assert_eq!(ok(&clone, &["show", "origin/main:b.txt"], &server.url), "topic");
    // The mirror: every branch, forced, to another remote (a bare repo here).
    let mirror = root.join("mirror.git");
    ok(&root, &["init", "-q", "--bare", mirror.to_str().unwrap()], &server.url);
    // #EXP-2833: a device's worktree snapshot (`refs/exp-wip/*`) is never
    // mirrored: a public mirror would publish uncommitted work.
    server.state.lock().unwrap().refs.insert("refs/exp-wip/exp/topic".into(), t1.clone());
    assert_eq!(run(json!({ "op": "mirror", "url": mirror.to_str().unwrap() }))["pushed"], 2);
    assert!(!git(&mirror, &["rev-parse", "--verify", "refs/exp-wip/exp/topic"], &server.url).0, "no snapshot on the mirror");
    assert_eq!(ok(&mirror, &["for-each-ref", "--format=%(refname)", "refs/exp-wip"], &server.url), "", "no snapshot on the mirror");
    server.state.lock().unwrap().refs.remove("refs/exp-wip/exp/topic");
    assert_eq!(ok(&mirror, &["rev-parse", "main"], &server.url), merged);
    server.state.lock().unwrap().refs.insert("refs/heads/topic".into(), t1.clone());
    assert_eq!(ok(&mirror, &["rev-parse", "topic"], &server.url), t1);
    // A branch deleted in Exponential (a merged head) goes on the mirror too.
    {
        let mut s = server.state.lock().unwrap();
        s.refs.remove("refs/heads/topic");
    }
    assert_eq!(run(json!({ "op": "mirror", "url": mirror.to_str().unwrap() }))["pushed"], 1);
    assert!(!git(&mirror, &["rev-parse", "--verify", "topic"], &server.url).0, "the mirror pruned topic");
    assert_eq!(ok(&mirror, &["rev-parse", "main"], &server.url), merged);
    // #EXP-2534: prune off keeps a branch only the mirror has (a hand-over).
    ok(&mirror, &["update-ref", "refs/heads/github-only", &c3], &server.url);
    assert_eq!(run(json!({ "op": "mirror", "url": mirror.to_str().unwrap(), "prune": false }))["pushed"], 1);
    assert_eq!(ok(&mirror, &["rev-parse", "github-only"], &server.url), c3, "prune off kept github-only");
    // #EXP-2534: the train ref goes to the mirror only through push_train, at
    // the sha the server holds it at; a later mirror push neither carries
    // nor prunes it.
    server.state.lock().unwrap().refs.insert("refs/heads/exp-train/t1".into(), train_head.clone());
    let refused = ecode::exp_jobs::run_job(&remote, &cache, &json!({ "op": "push_train", "url": mirror.to_str().unwrap(), "branch": "main", "sha": merged }));
    assert!(refused.is_err(), "only a train ref is pushed");
    let stale = ecode::exp_jobs::run_job(&remote, &cache, &json!({ "op": "push_train", "url": mirror.to_str().unwrap(), "branch": "exp-train/t1", "sha": c3 }));
    assert!(stale.is_err(), "only at the server's sha");
    assert_eq!(run(json!({ "op": "push_train", "url": mirror.to_str().unwrap(), "branch": "exp-train/t1", "sha": train_head }))["pushed"], "exp-train/t1");
    assert_eq!(ok(&mirror, &["rev-parse", "exp-train/t1"], &server.url), train_head);
    server.state.lock().unwrap().refs.remove("refs/heads/exp-train/t1");
    run(json!({ "op": "mirror", "url": mirror.to_str().unwrap() }));
    assert_eq!(ok(&mirror, &["rev-parse", "exp-train/t1"], &server.url), train_head, "the mirror never prunes a train ref");
    assert!(!git(&mirror, &["rev-parse", "--verify", "github-only"], &server.url).0, "prune on deletes it");
    server.state.lock().unwrap().refs.insert("refs/heads/topic".into(), t1.clone());
    let repacked = run(json!({ "op": "repack" }));
    assert!(repacked["replaced"].as_u64().unwrap() >= 4, "{repacked}");
    assert_eq!(server.state.lock().unwrap().packs.iter().filter(|p| !p.3).count(), 1);

    // ── THE BACKUP: back up, wipe, restore, verify refs and objects ──
    let before = server.state.lock().unwrap().refs.clone();
    let backup = run(json!({ "op": "backup" }));
    let bundle_key = backup["key"].as_str().unwrap().to_string();
    assert_eq!(server.state.lock().unwrap().bundles[0].1, before, "the bundle holds every ref");
    {
        // The wipe: every ref and every pack (rows and bucket objects) gone;
        // only the bundle survives.
        let mut s = server.state.lock().unwrap();
        s.refs.clear();
        for pack in s.packs.drain(..) {
            let _ = std::fs::remove_file(server.bucket.join(pack.2.replace('/', "__")));
        }
    }
    let gone = root.join("gone");
    ok(&root, &["clone", "-q", url, gone.to_str().unwrap()], &server.url);
    assert!(git(&gone, &["rev-parse", "HEAD"], &server.url).0 == false, "the wiped remote is empty");
    let restore_cache = root.join("restore-cache.git");
    ecode::exp_jobs::run_job(&remote, &restore_cache, &json!({ "op": "restore", "bundle": bundle_key })).unwrap();
    assert_eq!(server.state.lock().unwrap().refs, before, "every ref restored");
    let restored = root.join("restored");
    ok(&root, &["clone", "-q", url, restored.to_str().unwrap()], &server.url);
    ok(&restored, &["fsck", "--full", "--strict"], &server.url);
    for (name, sha) in &before {
        let short = name.trim_start_matches("refs/heads/");
        assert_eq!(&ok(&restored, &["rev-parse", &format!("origin/{short}")], &server.url), sha, "{name}");
    }
    // Every object of the original history is there again.
    let objects = |dir: &Path, revs: &[&str]| {
        let mut args = vec!["rev-list", "--objects"];
        args.extend_from_slice(revs);
        ok(dir, &args, &server.url).lines().map(|l| l.split(' ').next().unwrap().to_string()).collect::<std::collections::BTreeSet<_>>()
    };
    let wanted = objects(&work, &["main", "topic"]);
    let have = objects(&restored, &["--all"]);
    assert!(wanted.is_subset(&have), "objects missing after the restore: {:?}", wanted.difference(&have).collect::<Vec<_>>());
    for sha in [&c1, &c2, &c3, &t1, &merged] {
        ok(&restored, &["cat-file", "-e", sha.as_str()], &server.url);
    }
    assert_eq!(std::fs::read_to_string(restored.join("b.txt")).unwrap(), "topic\n");
    let _ = std::fs::remove_dir_all(&root);
}

/// Puts the helper's program at `to`. Unix: a link, never a copy (a test
/// that forks while the copy is open makes its start fail, ETXTBSY).
#[cfg(unix)]
fn place_program(to: &Path, _console: bool) {
    std::os::unix::fs::symlink(helper_program(), to).unwrap();
}

/// `console` false: without one, as the desktop app is on Windows (the
/// subsystem in the PE header, console (3) to GUI (2)).
#[cfg(windows)]
fn place_program(to: &Path, console: bool) {
    let mut bytes = std::fs::read(helper_program()).unwrap();
    if console {
        return std::fs::write(to, bytes).unwrap();
    }
    let header = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&bytes[header..header + 4], b"PE\0\0");
    bytes[header + 0x5c..header + 0x5e].copy_from_slice(&2u16.to_le_bytes());
    std::fs::write(to, bytes).unwrap();
}

/// #EXP-2932: the helper as the app and the CLI install it, from paths a
/// shell could trip over, through a program update at the same path and a
/// move of the program: git pushes, clones, fetches and deletes.
#[test]
fn the_installed_helper_pushes_clones_and_fetches() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    let root = tempdir("installed helper's $HOME");
    let server = Server::start(&root);
    let url = "exp://team/app";
    let bin = root.join("data dir").join("bin");
    let suffix = std::env::consts::EXE_SUFFIX;
    let (first, moved) = (root.join(format!("program one{suffix}")), root.join(format!("program two{suffix}")));
    let run = |dir: &Path, args: &[&str]| {
        let (success, out) = git_with_helper(&bin, dir, args, &server.url, None);
        assert!(success, "git {args:?} failed:\n{out}");
        out.trim().to_string()
    };

    // No program behind the helper yet: git finds it, and it fails.
    git_remote_exp::install_link(&first, &bin).unwrap();
    assert!(!git_with_helper(&bin, &root, &["ls-remote", url], &server.url, None).0);
    place_program(&first, true);

    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    run(&work, &["init", "-q"]);
    let c1 = commit(&work, &server.url, "a.txt", "one\n");
    run(&work, &["remote", "add", "origin", url]);
    run(&work, &["push", "-q", "origin", "main"]);
    assert_eq!(server.state.lock().unwrap().refs.get("refs/heads/main"), Some(&c1));
    let clone = root.join("a clone");
    run(&root, &["clone", "-q", url, clone.to_str().unwrap()]);
    assert_eq!(std::fs::read_to_string(clone.join("a.txt")).unwrap(), "one\n");

    // An update: another file at the same path, nothing reinstalled.
    std::fs::remove_file(&first).unwrap();
    place_program(&first, false);
    let c2 = commit(&clone, &server.url, "a.txt", "one\ntwo\n");
    run(&clone, &["push", "-q", "origin", "main", "main:topic"]);
    run(&work, &["fetch", "-q", "origin"]);
    assert_eq!(run(&work, &["rev-parse", "origin/main"]), c2);

    // The program moved: its next start points the helper at the new place.
    std::fs::rename(&first, &moved).unwrap();
    assert!(!git_with_helper(&bin, &work, &["ls-remote", url], &server.url, None).0);
    git_remote_exp::install_link(&moved, &bin).unwrap();
    run(&work, &["push", "-q", "origin", ":topic"]);
    assert_eq!(server.state.lock().unwrap().refs.keys().collect::<Vec<_>>(), ["refs/heads/main"]);
    assert_eq!(named(&bin, ""), ["git-remote-exp"], "nothing else is left in the helper's dir");
    let _ = std::fs::remove_dir_all(&root);
}

/// #EXP-2176: Import once from another remote into an EMPTY repository (the
/// default branch stepped along its history, as a big repository's would be
/// to stay under the upload cap; branches and tags; the merge train's refs
/// never), then the mirror back out without the train's refs.
/// The files in `dir` whose name ends with `suffix`.
fn named(dir: &Path, suffix: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.ends_with(suffix)).collect())
        .unwrap_or_default();
    names.sort();
    names
}

/// #EXP-2836: a fetch in a linked worktree downloads only what is new to the
/// SHARED object store (the cursor lives in the common git dir), keeps no
/// pack once the refs are written, and a failed fetch leaves no scratch pack.
#[test]
fn a_worktree_fetch_is_incremental_and_keeps_nothing() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    let root = tempdir("incremental");
    let server = Server::start(&root);
    let url = "exp://team/app";
    let tmp = root.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let run = |dir: &Path, args: &[&str]| {
        let (success, out) = git_with_tmp(dir, args, &server.url, Some(&tmp));
        assert!(success, "git {args:?} failed:\n{out}");
        out.trim().to_string()
    };

    // What the bucket served, never the local pack count: git may repack.
    let downloads = || server.state.lock().unwrap().downloads;

    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    run(&work, &["init", "-q"]);
    commit(&work, &server.url, "a.txt", "one\n");
    run(&work, &["remote", "add", "origin", url]);
    run(&work, &["push", "-q", "origin", "main"]);
    commit(&work, &server.url, "a.txt", "one\ntwo\n");
    run(&work, &["push", "-q", "origin", "main"]);

    let clone = root.join("clone");
    run(&root, &["clone", "-q", url, clone.to_str().unwrap()]);
    let pack_dir = clone.join(".git/objects/pack");
    assert_eq!(downloads(), 2, "a clone reads every remote pack once");
    assert_eq!(named(&pack_dir, ".keep"), Vec::<String>::new(), "a clone keeps no pack");
    assert_eq!(named(&clone.join(".git/ecode"), ".cursor").len(), 1);

    // A new worktree's fetch reads only the pack pushed since.
    let wt = root.join("wt");
    run(&clone, &["worktree", "add", "-q", "--detach", wt.to_str().unwrap()]);
    let c3 = commit(&work, &server.url, "b.txt", "three\n");
    run(&work, &["push", "-q", "origin", "main"]);
    run(&wt, &["fetch", "-q", "origin"]);
    assert_eq!(run(&wt, &["rev-parse", "origin/main"]), c3);
    assert_eq!(downloads(), 3, "only the new push, not every pack again");
    assert_eq!(named(&pack_dir, ".keep"), Vec::<String>::new(), "the fetched pack is released once refs are written");
    assert!(!clone.join(".git/worktrees/wt/ecode").exists(), "no cursor of the worktree's own");

    // Another worktree has nothing to fetch.
    let wt2 = root.join("wt2");
    run(&clone, &["worktree", "add", "-q", "--detach", wt2.to_str().unwrap()]);
    run(&wt2, &["fetch", "-q", "origin"]);
    assert_eq!(downloads(), 3);

    // A pack that cannot be downloaded fails the fetch and leaves nothing.
    commit(&work, &server.url, "c.txt", "four\n");
    run(&work, &["push", "-q", "origin", "main"]);
    for name in named(&server.bucket, ".pack") {
        std::fs::remove_file(server.bucket.join(name)).unwrap();
    }
    let (fetched, out) = git_with_tmp(&wt, &["fetch", "-q", "origin"], &server.url, Some(&tmp));
    assert!(!fetched, "a missing pack must fail the fetch:\n{out}");
    assert_eq!(named(&pack_dir, ".keep"), Vec::<String>::new());
    assert_eq!(named(&tmp, ""), Vec::<String>::new(), "no scratch file left in TMPDIR");
    let _ = std::fs::remove_dir_all(&root);
}

/// A snapshot (`refs/exp-wip/*`) is a sibling of the one before it, never its
/// child: its push still uploads only the files that one lacked, a clone
/// reads all of them, and a repack of the packs loses none.
#[test]
fn a_second_snapshot_uploads_only_what_is_new() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    ecode::spawn_policy::install(|_, _| Ok(()));
    let root = tempdir("snapshots");
    let server = Server::start(&root);
    let work = root.join("work");
    std::fs::create_dir_all(work.join("film")).unwrap();
    let run = |dir: &Path, args: &[&str]| ok(dir, args, &server.url).trim().to_string();
    run(&work, &["init", "-q", "-b", "main"]);
    run(&work, &["remote", "add", "origin", "exp://acme/app"]);
    let head = commit(&work, &server.url, "a.txt", "one\n");
    run(&work, &["push", "-q", "origin", "main"]);

    // Noise, so no frame compresses or deltas away.
    let mut noise = 0x9e37_79b9_7f4a_7c15u64;
    let mut frame = |n: usize| {
        let bytes: Vec<u8> = (0..50_000)
            .map(|_| {
                noise ^= noise << 13;
                noise ^= noise >> 7;
                noise ^= noise << 17;
                noise as u8
            })
            .collect();
        std::fs::write(work.join(format!("film/{n}.jpg")), bytes).unwrap();
    };
    let snapshot = || {
        run(&work, &["add", "-A"]);
        let tree = run(&work, &["write-tree"]);
        let sha = run(&work, &["commit-tree", &tree, "-p", &head, "-m", "snapshot"]);
        run(&work, &["push", "-q", "--force", "origin", &format!("{sha}:refs/exp-wip/film")]);
        (sha, last_pack_size(&server))
    };
    (0..10).for_each(&mut frame);
    let (_, first) = snapshot();
    assert!(first > 500_000, "ten frames: {first}");
    frame(10);
    let (last, second) = snapshot();
    assert!(second > 50_000 && second < 60_000, "one new frame, not eleven: {second}");

    let whole = |name: &str| {
        let clone = root.join(name);
        run(&root, &["clone", "-q", "exp://acme/app", clone.to_str().unwrap()]);
        run(&clone, &["fetch", "-q", "origin", "refs/exp-wip/film"]);
        assert_eq!(run(&clone, &["rev-parse", "FETCH_HEAD"]), last);
        run(&clone, &["fsck", "--full", "--strict"]);
        assert_eq!(run(&clone, &["ls-tree", "-r", "--name-only", "FETCH_HEAD"]).lines().count(), 12);
    };
    whole("before");
    let remote = ecode::exp_git::ExpGit::new(&server.url, "expg_test").unwrap();
    ecode::exp_jobs::run_job(&remote, &root.join("cache.git"), &json!({ "op": "repack" })).unwrap();
    assert_eq!(server.state.lock().unwrap().packs.iter().filter(|p| !p.3).count(), 1);
    whole("after");
    let _ = std::fs::remove_dir_all(&root);
}

/// `len` bytes that neither compress nor delta, different per `seed`.
fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

/// The bytes of the newest pack on the server.
fn last_pack_size(server: &Server) -> u64 {
    let key = server.state.lock().unwrap().packs.last().unwrap().2.clone();
    std::fs::metadata(server.bucket.join(key.replace('/', "__"))).unwrap().len()
}

/// A clone drops what its own refs do not reach (git prunes it after two
/// weeks), and its cursor is past the pack that held it: a commit with a file
/// that so far only a snapshot or another branch had brings that file along.
#[test]
fn a_push_never_relies_on_files_only_other_refs_hold() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    let root = tempdir("other-refs");
    let server = Server::start(&root);
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let run = |dir: &Path, args: &[&str]| ok(dir, args, &server.url).trim().to_string();
    run(&work, &["init", "-q", "-b", "main"]);
    run(&work, &["remote", "add", "origin", "exp://acme/app"]);
    let head = commit(&work, &server.url, "a.txt", "one\n");
    run(&work, &["push", "-q", "origin", "main"]);
    // One file on a snapshot, one on a branch that is deleted in the clone.
    let push_file = |name: &str, seed: u64, to: &str| {
        std::fs::write(work.join(name), noise(seed, 20_000)).unwrap();
        run(&work, &["add", name]);
        let tree = run(&work, &["write-tree"]);
        let sha = run(&work, &["commit-tree", &tree, "-p", &head, "-m", name]);
        run(&work, &["push", "-q", "origin", &format!("{sha}:{to}")]);
        run(&work, &["rm", "-q", "--cached", name]);
    };
    push_file("snap.bin", 1, "refs/exp-wip/x");
    push_file("topic.bin", 2, "refs/heads/topic");
    let clone = root.join("clone");
    run(&root, &["clone", "-q", "exp://acme/app", clone.to_str().unwrap()]);
    run(&clone, &["update-ref", "-d", "refs/remotes/origin/topic"]);
    run(&clone, &["config", "remote.origin.fetch", "+refs/heads/main:refs/remotes/origin/main"]);
    run(&clone, &["gc", "-q", "--prune=now"]);

    run(&work, &["add", "snap.bin", "topic.bin"]);
    run(&work, &["commit", "-q", "-m", "both files land"]);
    let landed = run(&work, &["rev-parse", "HEAD"]);
    run(&work, &["push", "-q", "origin", "main"]);
    // The pack itself, since a fetch finds a missing file in an older one.
    let sent = last_pack_size(&server);
    assert!(sent > 40_000, "both files: {sent}");
    run(&clone, &["fetch", "-q", "origin"]);
    assert_eq!(run(&clone, &["rev-parse", "origin/main"]), landed);
    run(&clone, &["fsck", "--full", "--strict"]);

    // The same from a bare repository with a bitmap (a job's squash).
    push_file("late.bin", 5, "refs/heads/late");
    run(&clone, &["fetch", "-q", "origin"]);
    run(&clone, &["gc", "-q", "--prune=now"]);
    let bare = root.join("bare.git");
    run(&root, &["clone", "-q", "--bare", "exp://acme/app", bare.to_str().unwrap()]);
    run(&bare, &["repack", "-adbq"]);
    let squash = run(&bare, &["commit-tree", "late^{tree}", "-p", "main", "-m", "squash"]);
    run(&bare, &["push", "-q", "origin", &format!("{squash}:refs/heads/main")]);
    let sent = last_pack_size(&server);
    assert!(sent > 20_000, "the file with it: {sent}");
    run(&clone, &["fetch", "-q", "origin"]);
    assert_eq!(run(&clone, &["rev-parse", "origin/main"]), squash);
    run(&clone, &["fsck", "--full", "--strict"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// The device parks every commit on the snapshot ref before the agent pushes
/// its branch. The branch push still brings the commit and its files along,
/// for a clone and for a CI mirror that dropped the older snapshot.
#[test]
fn a_branch_push_brings_a_commit_a_snapshot_already_holds() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    let root = tempdir("parked");
    let server = Server::start(&root);
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let run = |dir: &Path, args: &[&str]| ok(dir, args, &server.url).trim().to_string();
    run(&work, &["init", "-q", "-b", "main"]);
    run(&work, &["remote", "add", "origin", "exp://acme/app"]);
    let base = commit(&work, &server.url, "a.txt", "one\n");
    run(&work, &["push", "-q", "origin", "main"]);
    std::fs::write(work.join("f.bin"), noise(3, 20_000)).unwrap();
    run(&work, &["add", "f.bin"]);
    let tree = run(&work, &["write-tree"]);
    let snapshot = run(&work, &["commit-tree", &tree, "-p", &base, "-m", "snapshot"]);
    run(&work, &["push", "-q", "origin", &format!("{snapshot}:refs/exp-wip/x")]);

    // Both readers have read the snapshot's pack and pruned its file.
    let clone = root.join("clone");
    run(&root, &["clone", "-q", "exp://acme/app", clone.to_str().unwrap()]);
    run(&clone, &["gc", "-q", "--prune=now"]);
    let remote = ecode::exp_git::ExpGit::new(&server.url, "expg_test").unwrap();
    let mirror = root.join("mirror.git");
    run(&root, &["init", "-q", "--bare", mirror.to_str().unwrap()]);
    let kept = remote.fetch_wanted(&mirror, &[&base]).unwrap();
    run(&mirror, &["update-ref", "refs/heads/main", &base]);
    drop(kept);
    run(&mirror, &["gc", "-q", "--prune=now"]);

    run(&work, &["commit", "-q", "-m", "f lands"]);
    let head = run(&work, &["rev-parse", "HEAD"]);
    run(&work, &["push", "-q", "--force", "origin", &format!("{head}:refs/exp-wip/x")]);
    run(&work, &["push", "-q", "origin", "main:topic"]);
    let sent = last_pack_size(&server);
    assert!(sent > 20_000, "the commit with its file: {sent}");

    run(&clone, &["fetch", "-q", "origin"]);
    assert_eq!(run(&clone, &["rev-parse", "origin/topic"]), head);
    run(&clone, &["fsck", "--full", "--strict"]);
    // The next snapshot leaves out f, which the one before had; the clone
    // pruned it and is past its pack, and restores the snapshot all the same.
    std::fs::write(work.join("g.bin"), noise(4, 20_000)).unwrap();
    run(&work, &["add", "g.bin"]);
    let tree = run(&work, &["write-tree"]);
    let next = run(&work, &["commit-tree", &tree, "-p", &base, "-m", "snapshot 2"]);
    run(&work, &["push", "-q", "--force", "origin", &format!("{snapshot}:refs/exp-wip/y")]);
    run(&work, &["push", "-q", "--force", "origin", &format!("{next}:refs/exp-wip/y")]);
    // A mirror that pruned the first snapshot reads the second one whole.
    drop(remote.fetch_wanted(&mirror, &[&snapshot]).unwrap());
    run(&mirror, &["gc", "-q", "--prune=now"]);
    let kept = remote.fetch_wanted(&mirror, &[&next]).unwrap();
    run(&mirror, &["rev-list", "--objects", "--quiet", &next]);
    drop(kept);
    run(&mirror, &["gc", "-q", "--prune=now"]);

    let restorer = root.join("restorer");
    run(&root, &["clone", "-q", "exp://acme/app", restorer.to_str().unwrap()]);
    run(&restorer, &["update-ref", "-d", "refs/remotes/origin/topic"]);
    run(&restorer, &["gc", "-q", "--prune=now"]);
    run(&restorer, &["fetch", "-q", "origin", "+refs/exp-wip/y:refs/exp-wip/y"]);
    assert_eq!(run(&restorer, &["rev-parse", "refs/exp-wip/y"]), next);
    run(&restorer, &["fsck", "--full", "--strict"]);

    // The mirror reads the head, prunes it after the job, and reads it again;
    // also once a repack put the snapshots' packs above the branch's.
    for round in 0..3 {
        if round == 2 {
            server.state.lock().unwrap().real_sizes = true;
            ecode::exp_jobs::run_job(&remote, &root.join("cache.git"), &json!({ "op": "repack" })).unwrap();
        }
        let kept = remote.fetch_wanted(&mirror, &[&head]).unwrap();
        run(&mirror, &["update-ref", "refs/ecode/jobs/1", &head]);
        drop(kept);
        run(&mirror, &["rev-list", "--objects", "--quiet", &head]);
        run(&mirror, &["update-ref", "-d", "refs/ecode/jobs/1"]);
        run(&mirror, &["gc", "-q", "--prune=now"]);
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A repack rolls equal big packs above a gap into one; when the result is
/// too big to upload it rolls the small packs instead, and loses nothing.
#[test]
fn a_repack_too_big_to_upload_rolls_the_small_packs() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    ecode::spawn_policy::install(|_, _| Ok(()));
    let root = tempdir("too-big");
    let server = Server::start(&root);
    server.state.lock().unwrap().real_sizes = true;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let run = |dir: &Path, args: &[&str]| ok(dir, args, &server.url).trim().to_string();
    run(&work, &["init", "-q", "-b", "main"]);
    run(&work, &["remote", "add", "origin", "exp://acme/app"]);
    for n in 0..3 {
        commit(&work, &server.url, "a.txt", &format!("{n}\n"));
        run(&work, &["push", "-q", "origin", "main"]);
    }
    for n in 0..3u64 {
        std::fs::write(work.join(format!("{n}.bin")), noise(n + 1, 100_000)).unwrap();
        run(&work, &["add", "-A"]);
        run(&work, &["commit", "-q", "-m", "big"]);
        run(&work, &["push", "-q", "origin", "main"]);
    }
    let last = run(&work, &["rev-parse", "HEAD"]);
    let live = || server.state.lock().unwrap().packs.iter().filter(|p| !p.3).count();
    let whole = |name: &str| {
        let clone = root.join(name);
        run(&root, &["clone", "-q", "exp://acme/app", clone.to_str().unwrap()]);
        assert_eq!(run(&clone, &["rev-parse", "HEAD"]), last);
        run(&clone, &["fsck", "--full", "--strict"]);
    };
    let remote = ecode::exp_git::ExpGit::new(&server.url, "expg_test").unwrap();
    assert_eq!(live(), 6);
    let small = ecode::exp_jobs::repack_within(&remote, 200_000).unwrap();
    assert_eq!(small["replaced"], 3, "300 KB does not fit: {small}");
    assert_eq!(live(), 4);
    whole("small");
    let full = ecode::exp_jobs::repack_within(&remote, 1_000_000).unwrap();
    assert_eq!(full["replaced"], 4, "{full}");
    assert_eq!(live(), 1);
    whole("full");
    let _ = std::fs::remove_dir_all(&root);
}

/// #FEED-424: a runner that was away fetches many packs in one job, and that
/// job reads them (the store it opened was sized before its own fetch); so
/// does the first job of a new cache.
#[test]
fn a_job_reads_after_fetching_many_packs() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    ecode::spawn_policy::install(|_, _| Ok(()));
    let root = tempdir("many-packs");
    let server = Server::start(&root);
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    ok(&work, &["init", "-q", "-b", "main"], &server.url);
    ok(&work, &["remote", "add", "origin", "exp://acme/app"], &server.url);
    let push = |n: usize| {
        let sha = commit(&work, &server.url, "a.txt", &format!("{n}\n"));
        ok(&work, &["push", "-q", "origin", "main"], &server.url);
        sha
    };
    let remote = ecode::exp_git::ExpGit::new(&server.url, "expg_test").unwrap();
    let read = |cache: &str, sha: &str| {
        ecode::exp_jobs::run_job(&remote, &root.join(cache), &json!({ "op": "read_file", "sha": sha, "path": "a.txt" }))
    };
    let first = push(0);
    assert_eq!(read("cache.git", &first).unwrap(), json!({ "text": "0\n" }));
    let last = (1..=40).map(push).last().unwrap();
    for cache in ["cache.git", "new.git"] {
        assert_eq!(read(cache, &last).unwrap(), json!({ "text": "40\n" }), "{cache}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn import_once_then_mirror_without_the_train() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    let root = tempdir("import");
    let server = Server::start(&root);
    let url = "exp://team/app";

    // The other side: a bare repo with history, a branch, a tag and a train ref.
    let work = root.join("upstream-work");
    std::fs::create_dir_all(&work).unwrap();
    ok(&work, &["init", "-q", "-b", "main"], &server.url);
    let mut tips = Vec::new();
    for n in 0..6 {
        tips.push(commit(&work, &server.url, "a.txt", &format!("line {n}\n")));
    }
    ok(&work, &["checkout", "-q", "-b", "dev"], &server.url);
    let dev = commit(&work, &server.url, "d.txt", "dev\n");
    ok(&work, &["checkout", "-q", "main"], &server.url);
    ok(&work, &["tag", "-a", "v1", "-m", "v1"], &server.url);
    ok(&work, &["branch", "exp-train/t1", "dev"], &server.url);
    let upstream = root.join("upstream.git");
    ok(&root, &["clone", "-q", "--bare", work.to_str().unwrap(), upstream.to_str().unwrap()], &server.url);
    let up = upstream.to_str().unwrap().to_string();

    let remote = ecode::exp_git::ExpGit::new(&server.url, "expg_test").unwrap();
    let cache = root.join("cache.git");
    let (_, refs) = ecode::exp_jobs::sync_cache(&remote, &cache).unwrap();
    // A step of one byte: the default branch goes up in several pushes.
    let imported = ecode::exp_jobs::import_with(&remote, &cache, &refs, &json!({ "op": "import", "url": up }), 1).unwrap();
    assert_eq!(imported["head"], "main", "{imported}");
    assert_eq!(imported["refs"], 3, "{imported}");
    assert!(imported["steps"].as_u64().unwrap() > 2, "stepped: {imported}");
    {
        let s = server.state.lock().unwrap();
        assert_eq!(s.refs.get("refs/heads/main"), tips.last());
        assert_eq!(s.refs.get("refs/heads/dev"), Some(&dev));
        assert!(s.refs.contains_key("refs/tags/v1"));
        assert!(!s.refs.contains_key("refs/heads/exp-train/t1"), "the train's ref stays out");
        assert!(s.packs.len() > 2, "one pack per step");
    }
    let clone = root.join("clone");
    ok(&root, &["clone", "-q", url, clone.to_str().unwrap()], &server.url);
    ok(&clone, &["fsck", "--full", "--strict"], &server.url);
    assert_eq!(std::fs::read_to_string(clone.join("a.txt")).unwrap(), "line 5\n");
    // A second import is refused: the repository is no longer empty.
    let again = ecode::exp_jobs::run_job(&remote, &cache, &json!({ "op": "import", "url": up }));
    assert!(again.is_err(), "{again:?}");

    // The mirror out: the train's ref is neither pushed nor pruned, nor
    // (#EXP-2833) a device's leftover branch; another `exp/*` branch goes.
    {
        let mut s = server.state.lock().unwrap();
        s.refs.insert("refs/heads/exp-train/t2".into(), dev.clone());
        s.refs.insert("refs/heads/exp/leftover-1a2b3c4d".into(), dev.clone());
        s.refs.insert("refs/heads/exp/leftover-1a2b3c4d-2".into(), dev.clone());
        s.refs.insert("refs/heads/exp/EXP-1".into(), dev.clone());
    }
    let mirror = root.join("mirror.git");
    ok(&root, &["init", "-q", "--bare", mirror.to_str().unwrap()], &server.url);
    ok(&work, &["push", "-q", mirror.to_str().unwrap(), "dev:refs/heads/exp-train/old", "dev:refs/heads/exp/leftover-old"], &server.url);
    let pushed = ecode::exp_jobs::run_job(&remote, &cache, &json!({ "op": "mirror", "url": mirror.to_str().unwrap() })).unwrap();
    assert_eq!(pushed["pushed"], 4, "{pushed}");
    assert_eq!(ok(&mirror, &["rev-parse", "main"], &server.url), *tips.last().unwrap());
    assert!(!git(&mirror, &["rev-parse", "--verify", "refs/heads/exp-train/t2"], &server.url).0, "never pushed");
    assert!(git(&mirror, &["rev-parse", "--verify", "refs/heads/exp-train/old"], &server.url).0, "never pruned");
    assert_eq!(ok(&mirror, &["for-each-ref", "--format=%(refname)", "refs/heads/exp"], &server.url), "refs/heads/exp/EXP-1\nrefs/heads/exp/leftover-old");
    // A leftover branch is no train ref: `push_train` refuses it too.
    let leftover = json!({ "op": "push_train", "url": mirror.to_str().unwrap(), "branch": "exp/leftover-1a2b3c4d", "sha": dev });
    assert!(ecode::exp_jobs::run_job(&remote, &cache, &leftover).is_err(), "only a train ref");
    let _ = std::fs::remove_dir_all(&root);
}

/// #EXP-2176: an empty repository mirrors nothing (a prune would wipe the other side).
#[test]
fn an_empty_repository_never_prunes_its_mirror() {
    if !ecode::git_available() {
        eprintln!("skipped: no git");
        return;
    }
    let root = tempdir("empty-mirror");
    let server = Server::start(&root);
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    ok(&work, &["init", "-q", "-b", "main"], &server.url);
    let c1 = commit(&work, &server.url, "a.txt", "one\n");
    let mirror = root.join("mirror.git");
    ok(&root, &["clone", "-q", "--bare", work.to_str().unwrap(), mirror.to_str().unwrap()], &server.url);
    let remote = ecode::exp_git::ExpGit::new(&server.url, "expg_test").unwrap();
    let out = ecode::exp_jobs::run_job(&remote, &root.join("cache.git"), &json!({ "op": "mirror", "url": mirror.to_str().unwrap() })).unwrap();
    assert_eq!(out["pushed"], 0);
    assert_eq!(ok(&mirror, &["rev-parse", "main"], &server.url), c1);
    let _ = std::fs::remove_dir_all(&root);
}
