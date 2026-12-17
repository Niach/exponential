//! `exponential-secrets` end to end (#EDE-316), on throwaway files in a
//! temporary HOME only: off by default (nothing touched), the channel's
//! peer checked, the process hardened, and the whole flow the Keys window
//! drives through the `secrets` domain of `exponential-services`: a
//! conflict copy appears, the snapshot shows it, a merge with a test
//! prompter and a stand-in `keepassxc-cli`, its report and backup in the
//! snapshot. `real_keepassxc_cli_merge` does the same with the real
//! `keepassxc-cli` (ignored by default; see its comment).

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::{
        fd::OwnedFd,
        unix::{fs::PermissionsExt, net::UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use ede_secrets::{
    adapter::Secret,
    keepassxc::{AssociationStore, MemoryStore},
    policy::{Answer, Prompt, Proof, SealedSeat},
};
use ede_secrets_service::{
    channel,
    paths::Paths,
    prompter::{NoPrompter, PromptError, Prompter, Seat},
    service::{Options, Service},
};
use ede_services::{
    domains::secrets::{Link, Secrets},
    Registry, Service as _,
};
use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_exponential-secrets");
const COPY: &str = "Passwords.sync-conflict-20261215-101112-ABCDEFG.kdbx";

/// A throwaway HOME: `home/` with its XDG folders, `run/` (0700), a
/// `Sync/` folder holding a stand-in KeePass file.
struct Home {
    tmp: tempfile::TempDir,
    paths: Paths,
    main: PathBuf,
}

fn tmpdir() -> tempfile::TempDir {
    // Under the session's own cache when one is named (mint's /tmp is shared).
    match std::env::var_os("EXP_TEST_TMP") {
        Some(dir) => tempfile::tempdir_in(dir).unwrap(),
        None => tempfile::tempdir().unwrap(),
    }
}

impl Home {
    fn new(enabled: Option<bool>) -> Self {
        let tmp = tmpdir();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("home");
        let runtime = root.join("run");
        for d in [home.join(".config/exponential-desktop"), home.join(".local/state"), home.join("Sync"), runtime.clone()] {
            fs::create_dir_all(&d).unwrap();
        }
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
        if let Some(on) = enabled {
            fs::write(home.join(".config/exponential-desktop/compositor.toml"), format!("[diagnostics]\nsend = false\n\n[secrets]\nenabled = {on}\n")).unwrap();
        }
        let main = home.join("Sync/Passwords.kdbx");
        fs::write(&main, b"stand-in database, not a real one").unwrap();
        let paths = Paths { config_home: home.join(".config"), state_home: home.join(".local/state"), runtime: Some(runtime), state_dir: None, config_file: None, home };
        Self { tmp, paths, main }
    }

    fn env(&self, command: &mut Command) {
        command.env_clear().env("HOME", &self.paths.home).env("XDG_CONFIG_HOME", &self.paths.config_home).env("XDG_STATE_HOME", &self.paths.state_home).env("XDG_RUNTIME_DIR", self.paths.runtime.as_ref().unwrap()).env("RUST_LOG", "info");
    }
}

/// Every path under `dir` with its size and modification time.
fn tree(dir: &Path) -> BTreeMap<PathBuf, (u64, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let meta = fs::symlink_metadata(e.path()).unwrap();
            out.insert(e.path(), (meta.len(), meta.modified().unwrap()));
            if meta.is_dir() {
                stack.push(e.path());
            }
        }
    }
    out
}

/// The compositor's ends of a started process: its link intake (its
/// control channel is answered on a thread, [`answer_control`]).
struct Ends {
    intake: OwnedFd,
}

impl Ends {
    /// A new link, as the compositor makes one when the services daemon
    /// starts: one end to the process over its intake, the other the domain's.
    fn link(&self) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let handed = ede_protocol::intake::Handed { session_id: ede_protocol::SessionId::new("exponential-secrets").unwrap(), capabilities: vec![], person: false };
        ede_protocol::intake::send(&self.intake, &handed, &theirs).unwrap();
        ours
    }
}

/// Who answers the process's control channel.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Parent {
    /// As the compositor answers the channel it started the helper with:
    /// `helper_hello` names `exponential-secrets` and the process's pid.
    Compositor,
    /// A same-user process with plausible descriptors: the hello, then
    /// `helper_hello` refused (what the compositor answers on any channel
    /// but a helper's own).
    Impostor,
    /// One that claims to be the compositor but names another pid.
    WrongPid,
}

/// Answers ede-protocol calls on `control` as `parent` would; `pid` = the
/// started process's.
fn answer_control(control: UnixStream, parent: Parent, pid: u32) {
    thread::spawn(move || {
        let mut control = control;
        while let Ok(frame) = ede_protocol::read_frame(&mut control) {
            let call: Value = serde_json::from_slice(&frame).unwrap();
            let id = call["id"].clone();
            let reply = match (call["op"].as_str(), parent) {
                (Some("hello"), _) => json!({"type": "reply", "id": id, "result": {"version": 1, "capabilities": [], "session_id": "exponential-secrets", "grant": "ab".repeat(32)}}),
                (Some("helper_hello"), Parent::Compositor) => json!({"type": "reply", "id": id, "result": {"helper": "exponential-secrets", "pid": pid}}),
                (Some("helper_hello"), Parent::WrongPid) => json!({"type": "reply", "id": id, "result": {"helper": "exponential-secrets", "pid": 1}}),
                _ => json!({"type": "error", "id": id, "error": {"code": "forbidden", "message": "only the channel the compositor started a helper with"}}),
            };
            if ede_protocol::write_frame(&mut control, &serde_json::to_vec(&reply).unwrap()).is_err() {
                return;
            }
        }
    });
}

/// `exponential-secrets serve` as the compositor starts it: its control
/// channel at fd 3 (answered as `parent` answers) and its link intake at
/// fd 5 (`parent` = `None`: no descriptors), this test the process that
/// made both (or a shell in between: `via_shell`).
fn start(home: &Home, parent: Option<Parent>, via_shell: bool) -> (std::process::Child, Option<Ends>) {
    let mut command = if via_shell {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", &format!("'{BIN}' serve; exit $?")]);
        c
    } else {
        let mut c = Command::new(BIN);
        c.arg("serve");
        c
    };
    home.env(&mut command);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let Some(parent) = parent else { return (command.spawn().unwrap(), None) };
    let (control, theirs) = UnixStream::pair().unwrap();
    let (intake, their_intake) = ede_protocol::intake::pair().unwrap();
    ede_protocol::process::hand_over(&mut command, Some(OwnedFd::from(theirs)), None).unwrap();
    at_fd(&mut command, their_intake, 5);
    command.env(channel::LINK_FD_ENV, "5");
    let child = command.spawn().unwrap();
    answer_control(control, parent, child.id());
    (child, Some(Ends { intake }))
}

/// `fd` at `at` in the child.
fn at_fd(command: &mut Command, fd: OwnedFd, at: i32) {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};
    // Safety: fcntl on a descriptor this test owns; the copy above every target.
    let high = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
    assert!(high >= 10);
    drop(fd);
    // Safety: dup2 only, between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(high, at) != at {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

fn wait(child: &mut std::process::Child, limit: Duration) -> (Option<i32>, String) {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut err = String::new();
            use std::io::Read;
            child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
            return (status.code(), err);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("exponential-secrets did not end");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn off_by_default_it_touches_no_file() {
    for enabled in [None, Some(false)] {
        let home = Home::new(enabled);
        let before = tree(home.tmp.path());
        let (mut child, ends) = start(&home, Some(Parent::Compositor), false);
        let (code, err) = wait(&mut child, Duration::from_secs(20));
        assert_eq!(code, Some(0), "{err}");
        assert!(err.contains("off"), "{err}");
        drop(ends);
        assert_eq!(tree(home.tmp.path()), before, "nothing in the HOME changed ({enabled:?})");
        assert!(!home.paths.state().exists());
    }
    // The services daemon's domain without a link intake (the compositor
    // gives none while the secret manager is off): off, connecting nothing.
    std::env::remove_var(ede_services::domains::secrets::LINK_FD_ENV);
    let off = Secrets::from_env();
    assert_eq!(off.snapshot()["enabled"], false);
    assert!(off.call("set_keeper", &json!({"enabled": true})).is_err());
}

/// On, with the keeper off: the process makes its own state folder and
/// touches nothing outside it; the snapshot shows everything off.
#[test]
fn on_with_the_keeper_off_it_stays_in_its_state_folder() {
    let home = Home::new(Some(true));
    let before = tree(home.tmp.path());
    let state = home.paths.state();
    let (mut child, ends) = start(&home, Some(Parent::Compositor), false);
    let ends = ends.unwrap();
    let slot = Mutex::new(Some(ends.link()));
    let domain = Secrets::with(true, Box::new(move || slot.lock().unwrap().take().map(Link::over).ok_or_else(|| std::io::Error::other("used"))));
    let snapshot = domain.snapshot();
    assert_eq!(snapshot["enabled"], true);
    assert_eq!(snapshot["keeper"]["enabled"], false);
    assert_eq!(snapshot["files"], json!([]));
    assert_eq!(snapshot["grants"], json!([]));
    assert_eq!(snapshot["prompt"]["available"], false);
    assert!(snapshot["checks"].as_array().unwrap().iter().filter(|c| c["id"].as_str().unwrap().starts_with("keepassxc.")).all(|c| c["state"] == "notChecked"));
    // Hardened: no core dumps, its /proc files are root's.
    let pid = child.id();
    let limits = fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let core = limits.lines().find(|l| l.starts_with("Max core file size")).unwrap();
    assert!(core.split_whitespace().nth(4) == Some("0"), "{core}");
    assert!(fs::read(format!("/proc/{pid}/environ")).is_err(), "PR_SET_DUMPABLE 0: the environ is not readable");
    drop(domain);
    drop(ends);
    let (code, err) = wait(&mut child, Duration::from_secs(20));
    assert_eq!(code, Some(0), "the closed intake ends it: {err}");
    let after = tree(home.tmp.path());
    for (path, meta) in &after {
        if before.get(path) != Some(meta) {
            assert!(path.starts_with(&state) || state.starts_with(path), "{} changed outside the state folder", path.display());
        }
    }
    use std::os::unix::fs::MetadataExt;
    assert_eq!(fs::metadata(&state).unwrap().mode() & 0o777, 0o700);
    for (path, _) in after.iter().filter(|(p, _)| p.starts_with(&state) && p.is_file()) {
        assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, 0o600, "{}", path.display());
    }
}

/// Descriptors whose other ends another process made are refused and
/// logged; so is none at all (only the compositor starts it).
#[test]
fn a_channel_not_from_its_parent_is_refused() {
    let home = Home::new(Some(true));
    let before = tree(home.tmp.path());
    // This test makes the pairs, but a shell in between is the parent.
    let (mut child, _ends) = start(&home, Some(Parent::Compositor), true);
    let (code, err) = wait(&mut child, Duration::from_secs(20));
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("is not this process's parent"), "{err}");
    let (mut child, _) = start(&home, None, false);
    let (code, err) = wait(&mut child, Duration::from_secs(20));
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("no control channel"), "{err}");
    assert_eq!(tree(home.tmp.path()), before, "a refused start touches nothing");

    // #EDE-316 (A2): the parent made both descriptors, plausibly, but is not
    // the compositor: it cannot answer `helper_hello` as the compositor
    // does for the helper it started. Nothing is created.
    for parent in [Parent::Impostor, Parent::WrongPid] {
        let (mut child, _ends) = start(&home, Some(parent), false);
        let (code, err) = wait(&mut child, Duration::from_secs(20));
        assert_eq!(code, Some(2), "{parent:?}: {err}");
        assert!(err.contains("not started by the compositor") || err.contains("did not prove the compositor"), "{parent:?}: {err}");
        assert_eq!(tree(home.tmp.path()), before, "{parent:?}: an impostor's start touches nothing");
        assert!(!home.paths.state().exists());
    }

    let (a, _b) = UnixStream::pair().unwrap();
    assert!(channel::check_peer_is(&a, std::process::id()).is_ok());
    assert!(channel::check_peer_is(&a, 1).is_err());
}

// ---- the flow, through the services domain ---------------------------------

/// The sealed prompt's stand-in: a random throwaway password, and a yes.
struct TestPrompter {
    password: Vec<u8>,
    asked: AtomicU64,
    seat: std::sync::OnceLock<SealedSeat>,
}

impl TestPrompter {
    fn new(password: Vec<u8>) -> Arc<Self> {
        Arc::new(Self { password, asked: AtomicU64::new(0), seat: std::sync::OnceLock::new() })
    }

    /// The policy's seat goes to this prompter alone.
    fn seat(self: &Arc<Self>) -> Seat {
        let me = self.clone();
        Box::new(move |seat| {
            let _ = me.seat.set(seat);
            me as Arc<dyn Prompter>
        })
    }
}

impl Prompter for TestPrompter {
    fn available(&self) -> bool {
        true
    }
    fn password(&self, _: &Path) -> Result<Secret, PromptError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok(Secret::new(self.password.clone()))
    }
    fn confirm(&self, prompt: &Prompt) -> Result<(bool, Proof), PromptError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok((true, self.seat.get().expect("the seat").answered(prompt, Answer::Change(true))))
    }
}

fn random_password() -> Vec<u8> {
    let mut bytes = [0u8; 24];
    fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes)).unwrap();
    bytes.iter().map(|b| b"abcdefghijklmnopqrstuvwxyz0123456789"[*b as usize % 36]).collect()
}

/// A stand-in `keepassxc-cli` 2.8.0: `export` prints an empty database,
/// `merge` prints one change and (not a dry run) appends to the target. It
/// keeps whether a password arrived on stdin, never the password.
const FAKE_CLI: &str = r#"#!/bin/sh
d=$(dirname "$0")
case "$1" in
  --version) echo "keepassxc-cli 2.8.0"; exit 0 ;;
esac
read -r pw && [ -n "$pw" ] && echo "$1" >> "$d/got-password"
for a in "$@"; do prev=$last; last=$a; done
case "$1" in
  export) printf '<?xml version="1.0" encoding="UTF-8"?><KeePassFile><Meta><DatabaseName>t</DatabaseName></Meta><Root><Group><UUID>AAAAAAAAAAAAAAAAAAAAAA==</UUID><Name>Root</Name></Group><DeletedObjects/></Root></KeePassFile>' ;;
  merge)
    printf "\tAdded: '/Root'/'Y' [{00000000-0000-0000-0000-000000000015}]\n"
    case " $* " in
      *" --dry-run "*) echo "Database was not modified by merge operation." ;;
      *) echo "merged" >> "$prev"; echo "Successfully merged $last into $prev." ;;
    esac ;;
esac
exit 0
"#;

fn fake_cli(dir: &Path) -> PathBuf {
    let path = dir.join("keepassxc-cli");
    fs::write(&path, FAKE_CLI).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// The service on a thread over a socket pair; the domain on the other end,
/// in a registry, asked as the person.
fn served(home: &Home, prompter: Seat, cli: Option<PathBuf>) -> Registry {
    let service = Service::open(Options {
        paths: home.paths.clone(),
        prompter,
        cli,
        associations: Some(Box::new(|| Ok(Box::new(MemoryStore::new()) as Box<dyn AssociationStore>))),
    })
    .unwrap();
    let (ours, theirs) = UnixStream::pair().unwrap();
    thread::spawn(move || channel::serve(theirs, &service));
    let slot = Mutex::new(Some(ours));
    let secrets = Secrets::with(true, Box::new(move || slot.lock().unwrap().take().map(Link::over).ok_or_else(|| std::io::Error::other("the test's channel is gone"))));
    Registry::new(vec![Box::new(secrets)])
}

fn call(registry: &Registry, action: &str, args: Value) -> Result<Value, String> {
    registry.call_as("secrets", action, &args, &[ede_protocol::Capability::System], true).map_err(|e| e.to_string())
}

fn get(registry: &Registry) -> Value {
    registry.snapshot_as("secrets", true).unwrap()
}

fn until(registry: &Registry, what: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let s = get(registry);
        if done(&s) {
            return s;
        }
        assert!(Instant::now() < deadline, "{what}: {s:#}");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_conflict_copy_is_seen_merged_reported_and_backed_up() {
    let home = Home::new(Some(true));
    let tools = home.tmp.path().join("tools");
    fs::create_dir(&tools).unwrap();
    let password = random_password();
    let prompter = TestPrompter::new(password.clone());
    let registry = served(&home, prompter.seat(), Some(fake_cli(&tools)));
    let main = home.main.to_string_lossy().into_owned();

    // Only the person: an agent's call never reaches the process.
    assert!(registry.call("secrets", "set_keeper", &json!({"enabled": true}), &ede_protocol::Capability::ALL).is_err());

    call(&registry, "add_file", json!({"path": main})).unwrap();
    assert!(call(&registry, "merge", json!({"path": main})).unwrap_err().contains("keeper is off"), "off until the person turns it on");
    call(&registry, "set_keeper", json!({"enabled": true})).unwrap();
    let s = get(&registry);
    assert_eq!(s["keeper"]["enabled"], true);
    assert_eq!(s["keeper"]["tool"]["version"], "2.8.0");
    assert_eq!(s["files"][0]["conflicts"]["count"], 0);
    // No KeePassXC socket in this HOME: not running where KeePassXC is
    // installed (a desktop), missing where it is not (a CI runner).
    let expected = if ede_secrets_service::paths::keepassxc_installed() { "notRunning" } else { "missing" };
    assert_eq!(s["backends"][0]["state"], expected, "no KeePassXC socket in this HOME");
    assert!(call(&registry, "merge", json!({"path": main})).unwrap_err().contains("no conflict copies"));

    // Syncthing writes a conflict copy.
    fs::write(home.main.with_file_name(COPY), b"the other device's stand-in").unwrap();
    let s = until(&registry, "the copy shows", |s| s["files"][0]["conflicts"]["count"] == 1);
    assert_eq!(s["files"][0]["conflicts"]["copies"][0], json!({"name": COPY, "stamp": "20261215-101112", "device": "ABCDEFG"}));
    assert_eq!(s["files"][0]["lastBackup"], Value::Null);

    assert_eq!(call(&registry, "merge", json!({"path": main})).unwrap(), json!({"started": true}));
    let s = until(&registry, "the merge ends", |s| s["files"][0]["merging"] == false && !s["files"][0]["lastMerge"].is_null());
    let merge = &s["files"][0]["lastMerge"];
    assert_eq!(merge["phase"], "done", "{merge:#}");
    assert_eq!(merge["error"], Value::Null);
    let report = &merge["merged"][0]["report"];
    for list in ["added", "changedBoth", "returned", "unparsed"] {
        assert!(report[list].is_array(), "{list} in {report}");
    }
    assert_eq!(report["added"].as_array().unwrap().len() + report["unparsed"].as_array().unwrap().len(), 1, "the one change, placed or not: {report}");
    assert_eq!(merge["dryRun"].as_array().unwrap().len(), 1);
    assert_eq!(s["files"][0]["conflicts"]["count"], 0, "the copy moved into the backup");
    let backup = PathBuf::from(s["files"][0]["lastBackup"]["dir"].as_str().expect("a backup"));
    assert!(backup.starts_with(home.paths.default_backups()));
    assert!(backup.join("Passwords.kdbx").is_file() && backup.join(COPY).is_file() && backup.join("moved").join(COPY).is_file());
    assert!(fs::read_to_string(&home.main).unwrap().ends_with("merged\n"), "the merge result replaced the main file");
    assert!(prompter.asked.load(Ordering::SeqCst) == 1);
    assert!(fs::read_to_string(tools.join("got-password")).unwrap().lines().count() >= 3, "the password reached keepassxc-cli on stdin");

    // The policy's side: a never, a change confirmed on the (test) prompt.
    let backend = format!("keepass:{main}");
    call(&registry, "set_never", json!({"scope": {"kind": "folder", "backend": backend, "path": ["Root", "Work"]}})).unwrap();
    let ticket = call(&registry, "request_change", json!({"change": {"kind": "set_setting", "scope": {"kind": "folder", "backend": backend, "path": ["Root", "Work"]}, "setting": "ask"}})).unwrap();
    let ticket = ticket["ticket"].as_str().unwrap().to_string();
    assert_eq!(get(&registry)["pending"][0]["ticket"], ticket);
    call(&registry, "confirm_change", json!({"ticket": ticket})).unwrap();
    let s = until(&registry, "the answer", |s| !s["lastAnswer"].is_null());
    assert_eq!(s["lastAnswer"]["outcome"], "applied");
    assert_eq!(s["settings"][0]["setting"], "ask");
    assert!(call(&registry, "revoke", json!({"grant": "00".repeat(32)})).is_err(), "no such grant");
    let log = s["log"].as_array().unwrap();
    let outcomes: Vec<&str> = log.iter().filter_map(|l| l["outcome"].as_str()).collect();
    assert_eq!(outcomes, ["allowed", "asked", "approved"], "{log:?}");
    assert_eq!(s["logState"], "ok");

    // No value anywhere: the snapshot, the state folder.
    let pw = String::from_utf8(password).unwrap();
    assert!(!s.to_string().contains(&pw));
    for (path, _) in tree(&home.paths.state()) {
        if path.is_file() {
            assert!(!String::from_utf8_lossy(&fs::read(&path).unwrap()).contains(&pw), "{}", path.display());
        }
    }
}

#[test]
fn without_a_sealed_prompt_merges_and_confirmations_are_refused() {
    let home = Home::new(Some(true));
    let tools = home.tmp.path().join("tools");
    fs::create_dir(&tools).unwrap();
    let registry = served(&home, NoPrompter::seat(), Some(fake_cli(&tools)));
    let main = home.main.to_string_lossy().into_owned();
    call(&registry, "add_file", json!({"path": main})).unwrap();
    call(&registry, "set_keeper", json!({"enabled": true})).unwrap();
    fs::write(home.main.with_file_name(COPY), b"x").unwrap();
    assert_eq!(call(&registry, "merge", json!({"path": main})).unwrap_err(), "prompt not available");
    let backend = format!("keepass:{main}");
    let ticket = call(&registry, "request_change", json!({"change": {"kind": "set_setting", "scope": {"kind": "folder", "backend": backend, "path": []}, "setting": "ask"}})).unwrap();
    assert_eq!(call(&registry, "confirm_change", json!({"ticket": ticket["ticket"]})).unwrap_err(), "prompt not available");
    assert!(!tools.join("got-password").exists());
    assert!(home.main.with_file_name(COPY).exists(), "nothing moved");
    for bad in [json!({"path": "relative.kdbx"}), json!({"path": "/etc/passwd"}), json!({"path": "/a/../b.kdbx"})] {
        assert!(call(&registry, "add_file", bad.clone()).is_err(), "{bad}");
    }
}

/// The same flow with the real `keepassxc-cli` 2.8.0, on throwaway
/// databases made here with a random password this test never prints.
/// Ignored by default:
///
/// ```sh
/// EXP_TEST_TMP=~/.cache/exp-<session> cargo test -p ede-secrets-service --test process -- --ignored real_keepassxc_cli_merge
/// ```
#[test]
#[ignore = "needs keepassxc-cli 2.7.10 or newer; run by hand (see the comment)"]
fn real_keepassxc_cli_merge() {
    let home = Home::new(Some(true));
    let password = random_password();
    let cli = |args: &[&str], input: &[u8]| {
        let mut child = Command::new("/usr/bin/keepassxc-cli")
            .args(args)
            .env_clear()
            .env("HOME", &home.paths.home)
            .env("XDG_CONFIG_HOME", &home.paths.config_home)
            .env("LC_ALL", "C")
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        assert!(child.wait().unwrap().success(), "keepassxc-cli {}", args[0]);
    };
    fs::remove_file(&home.main).unwrap();
    let main = home.main.to_string_lossy().into_owned();
    let mut twice = password.clone();
    twice.push(b'\n');
    twice.extend_from_slice(&password);
    twice.push(b'\n');
    cli(&["db-create", "-q", "--set-password", &main], &twice);
    let copy = home.main.with_file_name(COPY);
    fs::copy(&home.main, &copy).unwrap();
    let mut line = password.clone();
    line.push(b'\n');
    cli(&["add", "-q", "--username", "throwaway", "--url", "https://example.invalid", &copy.to_string_lossy(), "From the other device"], &line);

    let prompter = TestPrompter::new(password.clone());
    let registry = served(&home, prompter.seat(), None);
    call(&registry, "add_file", json!({"path": main})).unwrap();
    call(&registry, "set_keeper", json!({"enabled": true})).unwrap();
    until(&registry, "the copy shows", |s| s["files"][0]["conflicts"]["count"] == 1);
    call(&registry, "merge", json!({"path": main})).unwrap();
    let s = until(&registry, "the merge ends", |s| s["files"][0]["merging"] == false && !s["files"][0]["lastMerge"].is_null());
    let merge = &s["files"][0]["lastMerge"];
    assert_eq!(merge["phase"], "done", "{merge:#}");
    let added: Vec<&str> = merge["merged"][0]["report"]["added"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap()).collect();
    assert_eq!(added, ["From the other device"], "{merge:#}");
    assert_eq!(merge["merged"][0]["report"]["unparsed"], json!([]));
    assert!(!copy.exists());
    assert!(s["files"][0]["lastBackup"]["dir"].is_string());
    assert!(!s.to_string().contains(&String::from_utf8(password).unwrap()));
}
