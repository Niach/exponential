//! #EXP-1616 / #EXP-2304: eCode's git jobs (`device_commands` kind
//! `ecode_job`, cap `ecode-jobs`), shared by the headless daemon and the
//! desktop app like the CI jobs beside them. The server's own forge runs
//! nothing that needs git: mergeability, squash merges, `rebase --onto`,
//! file reads for CI planning, the merge train's `compose`, bundle backups,
//! restores, repacks, mirror and import pushes come here and run with
//! `ecode::LocalRepo` on a bare cache of the repo, filled from the team
//! bucket (`ecode::exp_jobs`). The payload carries a short-lived job token;
//! the answer is the JSON the server's `jobs.ts` parses.
//!
//! A job runs in a CHILD process: the host's own executable re-entered as
//! [`ECODE_JOB_ARG`] ([`job_main`]), inside the same containment as a CI
//! step: the runner's systemd scope (`MemoryMax` = the device's
//! `memoryMaxMb`, `CPUWeight=1`) and, on a desktop, the namespace sandbox
//! that hides the app's data from it (`compose` runs the repository's own
//! setup and resolver commands). The child gets the job on stdin and prints
//! its answer on stdout; it dies with the job thread.
//!
//! #EXP-2626: a repo's jobs run in lanes ([`Lane`]): a read or a train's
//! push never waits for a mirror push or a backup of the same repo.
//!
//! `pauseWhenBusy`: the jobs that run the repository's commands or move a
//! whole repository ([`pausable`]: compose, backup, repack, restore, mirror,
//! import) wait while a game runs, at most
//! [`PAUSE_MAX`], and are declined while an update waits. The reads and the
//! single-commit writes (read_file, list_dir, files, mergeability,
//! is_ancestor, nearest_ancestor, squash, rebase_onto) always run, at nice 19: a push's CI
//! plan and a landing wait for them, and a declined read fails the plan.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use api::TrpcClient;
use serde_json::{json, Value};

use crate::sandbox::{helper_argv, scope_args, scope_mode};
use crate::{complete, jobs, Live, Runner, COMMANDS};

/// The cap that makes the server pick this machine for jobs.
pub const ECODE_JOBS_CAP: &str = "ecode-jobs";
/// The device command kind.
pub const ECODE_JOB_COMMAND: &str = "ecode_job";
/// The argv[1] the host executable dispatches to [`job_main`].
pub const ECODE_JOB_ARG: &str = "__ecode-job";

/// The longest a pausable job waits for a game to end
/// (the server waits 30 min for a compose).
pub const PAUSE_MAX: Duration = Duration::from_secs(25 * 60);
const PAUSE_POLL: Duration = Duration::from_secs(10);

/// The host env a job's child keeps (its git, the bucket's HTTPS, an
/// AppImage's own libraries, `systemd-run --user`).
const PASSTHROUGH: &[&str] = &[
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "LD_LIBRARY_PATH",
    "APPDIR",
    "APPIMAGE",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "NO_PROXY",
    "no_proxy",
    "ALL_PROXY",
    "all_proxy",
];

/// One `ecode_job` command.
#[derive(Clone, Debug, PartialEq)]
pub struct EcodeCommand {
    pub repository_id: String,
    pub op: String,
    pub token: String,
    pub args: Value,
    pub memory_max_mb: Option<u64>,
    pub pause_when_busy: bool,
}

impl EcodeCommand {
    /// `{repositoryId, op, args (JSON text), token, memoryMaxMb?, pauseWhenBusy?}`.
    pub fn parse(payload: &Value) -> Option<Self> {
        let field = |name: &str| payload[name].as_str().unwrap_or_default();
        let (repository_id, token) = (field("repositoryId"), field("token"));
        let args: Value = serde_json::from_str(field("args")).unwrap_or(Value::Null);
        if repository_id.is_empty() || token.is_empty() || !args.is_object() || repository_id.contains(['/', '\\', '.']) {
            return None;
        }
        let op = args["op"].as_str().or_else(|| payload["op"].as_str()).unwrap_or_default().to_string();
        Some(Self {
            repository_id: repository_id.to_string(),
            op,
            token: token.to_string(),
            args,
            memory_max_mb: payload["memoryMaxMb"].as_u64().filter(|mb| *mb > 0),
            pause_when_busy: payload["pauseWhenBusy"].as_bool().unwrap_or(false),
        })
    }
}

/// The jobs that pause while the machine is busy (see the module doc).
pub fn pausable(op: &str) -> bool {
    matches!(op, "compose" | "backup" | "repack" | "restore" | "mirror" | "import")
}

/// How long a job may run, counted from its command's arrival (a pause
/// included); the child is cut past it. The long jobs = the server's wait
/// (jobs.ts `WAIT_MS`, the long job tokens). A quick job keeps going past
/// the server's minute: the first job on a repo fills its cache, and a
/// cut fill would start over on every job.
pub fn budget(op: &str) -> Duration {
    Duration::from_secs(match op {
        "compose" => 30 * 60,
        "import" => 4 * 60 * 60,
        "mirror" | "backup" | "repack" | "restore" => 60 * 60,
        _ => 10 * 60,
    })
}

/// The answer of a job this runner did not run (no `reason` the forge maps:
/// `runner`, like no device at all).
fn refusal(message: &str) -> (bool, String) {
    (false, json!({ "ok": false, "reason": "runner", "message": message }).to_string())
}

/// A repo's lanes: one job at a time in each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    /// #EXP-2626: the jobs that move a whole repository or run for minutes
    /// (the [`pausable`] ones).
    Long,
    /// #EXP-2802: `push_train`, one ref to the mirror. In the long lane it
    /// waited out a 12 min `mirror` push and the composed train was lost.
    Train,
    /// Every other job (a read, one commit): the server waits a minute or
    /// two for it.
    Quick,
}

pub fn lane(op: &str) -> Lane {
    match op {
        "push_train" => Lane::Train,
        _ if pausable(op) => Lane::Long,
        _ => Lane::Quick,
    }
}

/// One job at a time per (repo, lane); the lanes of a repo and
/// different repos run in parallel. #EXP-2626: ONE lock per repo queued a
/// push's `read_file` behind a first mirror push or a backup of a 740 MB
/// repo, past the server's minute, so no CI run could plan. The lanes share
/// the cache: its sync is locked in the child (`exp_jobs::sync_cache`), and
/// a quick job writes objects only.
fn repo_lock(repository_id: &str, lane: Lane) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<std::collections::HashMap<(String, Lane), Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    locks.entry((repository_id.to_string(), lane)).or_default().clone()
}

/// The bare cache of one repo under `root`.
pub fn cache_dir(root: &Path, repository_id: &str) -> PathBuf {
    root.join(format!("{repository_id}.git"))
}

/// Handle one `ecode_job` command on its own thread, completing it with the
/// answer (a redelivery of a command in flight is dropped).
pub fn handle(runner: &Arc<Runner>, trpc: &Arc<TrpcClient>, command_id: &str, payload: &Value) {
    let Some(command) = EcodeCommand::parse(payload) else {
        complete(trpc, command_id, false, &json!({ "ok": false, "message": "Malformed eCode job" }).to_string());
        return;
    };
    if !COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).insert(command_id.to_string()) {
        return;
    }
    let id = command_id.to_string();
    let (runner, trpc, command_id) = (Arc::clone(runner), Arc::clone(trpc), command_id.to_string());
    let spawned = std::thread::Builder::new().name("exp-ecode-job".to_string()).spawn(move || {
        let (ok, answer) = run(&runner, trpc.base_url(), &command_id, &command);
        complete(&trpc, &command_id, ok, &answer);
        COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).remove(&command_id);
    });
    if let Err(err) = spawned {
        log::warn!("ecode job: could not start a thread: {err}");
        COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    }
}

/// Why this runner does not start `command` now (`None` = run it).
/// `busy` = the machine's busy reason (probed by the caller).
pub fn decline(runner: &Runner, command: &EcodeCommand, busy: Option<&str>) -> Option<String> {
    if let Err(reason) = runner.readiness() {
        return Some(format!("This computer cannot run repository jobs: {reason}."));
    }
    if !pausable(&command.op) {
        return None;
    }
    if runner.draining() {
        return Some("An update is waiting: this runner takes no new jobs.".to_string());
    }
    match busy {
        Some(reason) if command.pause_when_busy => Some(format!("Paused: {reason}.")),
        _ => None,
    }
}

/// Wait out a busy machine (a pausable job only), then run; the answer.
fn run(runner: &Runner, server: &str, command_id: &str, command: &EcodeCommand) -> (bool, String) {
    let started = Instant::now();
    let declined = loop {
        let busy = if command.pause_when_busy && pausable(&command.op) { crate::busy::busy_reason() } else { None };
        match decline(runner, command, busy) {
            None => break None,
            // Only a busy machine is worth waiting for.
            Some(reason) if busy.is_some() && !runner.draining() && started.elapsed() < PAUSE_MAX => {
                if started.elapsed() < PAUSE_POLL {
                    log::info!("ecode job {} ({}): {reason} Waiting.", command_id, command.op);
                }
                std::thread::sleep(PAUSE_POLL);
            }
            Some(reason) => break Some(reason),
        }
    };
    if let Some(reason) = declined {
        log::info!("ecode job {command_id} ({}): declined ({reason})", command.op);
        return refusal(&reason);
    }
    let lock = repo_lock(&command.repository_id, lane(&command.op));
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let key = format!("ecode:{command_id}");
    let abort = Arc::new(AtomicBool::new(false));
    let deadline = started + budget(&command.op);
    jobs().insert(key.clone(), Live { deadline, abort: Arc::clone(&abort) });
    let answer = run_child(runner, server, command, deadline, &abort);
    jobs().remove(&key);
    log::info!("ecode job {command_id} ({}): {}", command.op, if answer.0 { "done" } else { "failed" });
    answer
}

/// The per-user tool directories a job's commands look in after the host's
/// PATH, when they exist.
const USER_TOOL_DIRS: &[&str] = &[".bun/bin", ".cargo/bin", ".local/bin", ".deno/bin", ".volta/bin"];

/// #FEED-372: the child's PATH = the host's + the user's tool directories it
/// lacks. A desktop app started from the session menu has no login-shell
/// PATH, so `compose` ran the repo's `bun install` without `bun` and the
/// train bounced PRs on a conflict that did not exist.
pub fn job_path(host: Option<&std::ffi::OsStr>, home: Option<&Path>) -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = host.map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    let extra = home.into_iter().flat_map(|h| USER_TOOL_DIRS.iter().map(move |d| h.join(d)));
    let system = ["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin", "/bin"].into_iter().map(PathBuf::from);
    for dir in extra.chain(system) {
        if dir.is_dir() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or_else(|_| host.map(ToOwned::to_owned).unwrap_or_default())
}

/// This executable, for the child. Linux names the running image through
/// `/proc` (it still starts after an update replaced the file, and inside
/// the sandbox where the install directory may be hidden): `/proc/self/exe`
/// when the sandbox helper (this executable re-entered) execs it, else
/// `/proc/<pid>/exe`. #FEED-398: behind a bare systemd scope it is
/// `systemd-run` that execs the job, and its `/proc/self/exe` is itself:
/// it ran `__ecode-job` as a command and every job failed.
fn self_exe(behind_helper: bool) -> PathBuf {
    if cfg!(target_os = "linux") {
        if behind_helper {
            PathBuf::from("/proc/self/exe")
        } else {
            PathBuf::from(format!("/proc/{}/exe", std::process::id()))
        }
    } else {
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("exponential"))
    }
}

/// The child's argv: the scope (memory cap, CPU weight), the namespace
/// sandbox where the host hides its data, then this executable as a job.
pub fn child_argv(runner: &Runner, memory_max_mb: Option<u64>) -> Vec<std::ffi::OsString> {
    let mut argv = scope_args(scope_mode(), memory_max_mb, None);
    let helper = helper_argv(&runner.containment);
    let behind_helper = !helper.is_empty();
    argv.extend(helper);
    argv.push(runner.ecode_exe.clone().unwrap_or_else(|| self_exe(behind_helper)).into_os_string());
    argv.push(ECODE_JOB_ARG.into());
    argv
}

/// Runs `command` in its child now (no pause, no lock): the answer.
pub fn run_job_child(runner: &Runner, server: &str, command: &EcodeCommand, budget: Duration) -> (bool, String) {
    run_child(runner, server, command, Instant::now() + budget, &AtomicBool::new(false))
}

fn run_child(runner: &Runner, server: &str, command: &EcodeCommand, deadline: Instant, abort: &AtomicBool) -> (bool, String) {
    let argv = child_argv(runner, command.memory_max_mb);
    let mut child = Command::new(&argv[0]);
    child.args(&argv[1..]).env_clear();
    for name in ecode::DEFAULT_PASSTHROUGH.iter().chain(PASSTHROUGH) {
        if let Some(value) = std::env::var_os(name) {
            child.env(name, value);
        }
    }
    child.env("PATH", job_path(std::env::var_os("PATH").as_deref(), dirs::home_dir().as_deref()));
    child.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let idle = pausable(&command.op);
        // SAFETY: async-signal-safe syscalls only between fork and exec.
        unsafe {
            child.pre_exec(move || {
                // The job dies with the thread that waits for it.
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                if idle {
                    let param = libc::sched_param { sched_priority: 0 };
                    libc::sched_setscheduler(0, libc::SCHED_IDLE, &param);
                }
                libc::setpriority(libc::PRIO_PROCESS, 0, 19);
                Ok(())
            });
        }
    }
    // #EXP-2820: the job runs a pushed branch's steps; its child starts
    // disclaimed on macOS (env cleared above). Each step is disclaimed again
    // where it is spawned (ecode's runner).
    if let Err(err) = ecode::spawn_policy::apply(&mut child, true) {
        return refusal(&format!("This machine could not start the eCode job: {err}"));
    }
    let mut child = match child.spawn() {
        Ok(child) => child,
        Err(err) => return refusal(&format!("This machine could not start the eCode job: {err}")),
    };
    let input = json!({
        "server": server,
        "cache": runner.ecode_cache.display().to_string(),
        "repositoryId": command.repository_id,
        "token": command.token,
        "args": command.args,
    });
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.to_string().as_bytes());
    }
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        })
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let mut cut = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        if cut.is_none() {
            if abort.load(Ordering::SeqCst) {
                cut = Some("Cut by a restart.");
            } else if Instant::now() >= deadline {
                cut = Some("The eCode job ran past its time.");
            }
            if cut.is_some() {
                let _ = child.kill();
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (out, err) = (stdout.join().unwrap_or_default(), stderr.join().unwrap_or_default());
    if let Some(cut) = cut {
        return refusal(cut);
    }
    child_answer(&out, &err, status.and_then(|s| s.code()))
}

/// The child's answer: its last stdout line (`{ok, …}`), else a failure that
/// names how it ended.
pub fn child_answer(stdout: &str, stderr: &str, code: Option<i32>) -> (bool, String) {
    let last = stdout.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    if let Ok(answer) = serde_json::from_str::<Value>(last) {
        if let Some(ok) = answer["ok"].as_bool() {
            return (ok, last.to_string());
        }
    }
    let tail: String = stderr.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().chars().take(300).collect();
    let how = match code {
        Some(code) => format!("exit {code}"),
        None => "a signal (out of memory?)".to_string(),
    };
    let detail = if tail.is_empty() { String::new() } else { format!(": {tail}") };
    refusal(&format!("The eCode job stopped ({how}){detail}"))
}

/// Runs one job in THIS process against `server`, the repo's cache under
/// `cache_root`: `(ok, answer JSON)`.
pub fn run_in_process(server: &str, cache_root: &Path, repository_id: &str, token: &str, args: &Value) -> (bool, String) {
    if repository_id.is_empty() || repository_id.contains(['/', '\\', '.']) || !args.is_object() {
        return (false, json!({ "ok": false, "message": "Malformed eCode job" }).to_string());
    }
    let outcome = ecode::exp_git::ExpGit::new(server, token)
        .and_then(|git| ecode::exp_jobs::run_job(&git, &cache_dir(cache_root, repository_id), args));
    ecode::exp_jobs::job_answer(outcome)
}

/// The host's `main` calls this first: `Some(exit code)` when this process
/// is an eCode job's child (`argv[1] == __ecode-job`): it reads the job on
/// stdin, runs it and prints the answer; `None` for every other start.
pub fn job_main() -> Option<i32> {
    if std::env::args_os().nth(1).as_deref() != Some(ECODE_JOB_ARG.as_ref()) {
        return None;
    }
    let mut text = String::new();
    if std::io::stdin().read_to_string(&mut text).is_err() {
        return Some(2);
    }
    let input: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let field = |name: &str| input[name].as_str().unwrap_or_default();
    let (ok, answer) = run_in_process(field("server"), Path::new(field("cache")), field("repositoryId"), field("token"), &input["args"]);
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{answer}");
    let _ = stdout.flush();
    Some(if ok { 0 } else { 1 })
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_job_finds_the_users_tools_off_the_host_path() {
        // #FEED-372: the desktop app's PATH had no ~/.bun/bin.
        let home = std::env::temp_dir().join(format!("exp-job-path-{}", std::process::id()));
        std::fs::create_dir_all(home.join(".bun/bin")).unwrap();
        let path = job_path(Some(std::ffi::OsStr::new("/usr/bin:/opt/x")), Some(&home));
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(&dirs[..2], [PathBuf::from("/usr/bin"), PathBuf::from("/opt/x")]);
        assert!(dirs.contains(&home.join(".bun/bin")), "{dirs:?}");
        assert!(!dirs.contains(&home.join(".deno/bin")), "only dirs that exist: {dirs:?}");
        assert_eq!(dirs.iter().filter(|d| **d == PathBuf::from("/usr/bin")).count(), 1);
        let _ = std::fs::remove_dir_all(&home);
    }
    use super::*;
    use crate::Containment;

    fn payload(op: &str) -> Value {
        json!({"repositoryId": "r1", "op": op, "token": "t", "args": json!({"op": op}).to_string(), "memoryMaxMb": 8192, "pauseWhenBusy": true})
    }

    #[test]
    fn the_payload_carries_the_job_and_the_runner_limits() {
        let command = EcodeCommand::parse(&payload("compose")).unwrap();
        assert_eq!(command.op, "compose");
        assert_eq!(command.memory_max_mb, Some(8192));
        assert!(command.pause_when_busy);
        // An older server sends the job alone: no cap, no pause.
        let bare = EcodeCommand::parse(&json!({"repositoryId": "r1", "token": "t", "args": "{\"op\":\"read_file\"}"})).unwrap();
        assert_eq!((bare.op.as_str(), bare.memory_max_mb, bare.pause_when_busy), ("read_file", None, false));
        for bad in [
            json!({"repositoryId": "../x", "token": "t", "args": "{}"}),
            json!({"repositoryId": "r1", "token": "", "args": "{}"}),
            json!({"repositoryId": "r1", "token": "t", "args": "[]"}),
        ] {
            assert!(EcodeCommand::parse(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn only_the_heavy_jobs_pause_for_a_busy_machine() {
        let _serial = crate::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let runner = Runner::new(std::env::temp_dir().join("exp-ecode-decline"), Containment::default(), false);
        let compose = EcodeCommand::parse(&payload("compose")).unwrap();
        let read = EcodeCommand::parse(&payload("read_file")).unwrap();
        assert!(decline(&runner, &compose, Some("a game is running")).is_some_and(|r| r.contains("game")));
        assert!(decline(&runner, &compose, None).is_none());
        // A read plans a push's CI: it never waits for a game.
        assert!(decline(&runner, &read, Some("a game is running")).is_none());
        // The setting off = no pause.
        let unpaused = EcodeCommand { pause_when_busy: false, ..compose.clone() };
        assert!(decline(&runner, &unpaused, Some("a game is running")).is_none());
        // An update waits: no new heavy job, reads still answer.
        runner.set_draining(true);
        let draining = (decline(&runner, &compose, None), decline(&runner, &read, None));
        runner.set_draining(false);
        assert!(draining.0.is_some_and(|r| r.contains("update")));
        assert!(draining.1.is_none());
    }

    #[test]
    fn a_desktop_runner_that_cannot_hide_its_data_runs_no_job() {
        let _serial = crate::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let runner = Runner::new(std::env::temp_dir().join("exp-ecode-nohelper"), Containment::default(), true);
        let read = EcodeCommand::parse(&payload("read_file")).unwrap();
        assert!(decline(&runner, &read, None).is_some());
    }

    #[test]
    fn the_child_runs_in_the_scope_and_the_sandbox() {
        let containment = Containment {
            hide_dirs: vec![PathBuf::from("/d")],
            hide_files: vec![],
            helper: Some(PathBuf::from("/bin/app")),
            memory_max_mb: None,
        };
        let runner = Runner::new(PathBuf::from("/w"), containment, true);
        let argv: Vec<String> = child_argv(&runner, Some(4096)).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let helper = argv.iter().position(|a| a == "/bin/app").unwrap();
        assert_eq!(&argv[helper..helper + 5], ["/bin/app", crate::SANDBOX_ARG, "--hide", "/d", "--"]);
        assert_eq!(argv.last().map(String::as_str), Some(ECODE_JOB_ARG));
        if scope_mode() != crate::sandbox::ScopeMode::None {
            assert!(argv.contains(&"MemoryMax=4096M".to_string()));
        }
        // A daemon: no sandbox, the job right after the scope.
        let daemon = Runner::new(PathBuf::from("/w"), Containment::default(), false);
        let argv: Vec<String> = child_argv(&daemon, None).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(!argv.iter().any(|a| a == crate::SANDBOX_ARG));
        assert_eq!(argv.last().map(String::as_str), Some(ECODE_JOB_ARG));
        // #FEED-398: systemd-run execs the daemon's job, so it names this
        // process, never `/proc/self/exe` (that is systemd-run itself).
        if cfg!(target_os = "linux") {
            assert_eq!(argv[argv.len() - 2], format!("/proc/{}/exe", std::process::id()));
            let desktop: Vec<String> = child_argv(&runner, None).iter().map(|a| a.to_string_lossy().into_owned()).collect();
            assert_eq!(desktop[desktop.len() - 2], "/proc/self/exe");
        }
    }

    #[test]
    fn the_answer_is_the_childs_last_line_else_how_it_ended() {
        let ok = child_answer("noise\n{\"ok\":true,\"result\":{\"text\":null}}\n", "", Some(0));
        assert_eq!(ok, (true, "{\"ok\":true,\"result\":{\"text\":null}}".to_string()));
        let refused = child_answer("{\"ok\":false,\"reason\":\"head\",\"message\":\"m\"}", "", Some(1));
        assert!(!refused.0 && refused.1.contains("\"head\""));
        let killed = child_answer("", "memory\n", None);
        assert!(!killed.0 && killed.1.contains("out of memory") && killed.1.contains("\"runner\""));
        let crashed = child_answer("", "thread panicked: boom\n", Some(101));
        assert!(crashed.1.contains("exit 101") && crashed.1.contains("boom"));
    }

    #[test]
    fn a_malformed_job_fails_without_a_network_call() {
        let (ok, answer) = run_in_process("https://example.invalid", Path::new("/nonexistent"), "a/b", "t", &json!({"op": "read_file"}));
        assert!(!ok && answer.contains("Malformed"));
    }

    #[test]
    fn a_read_never_queues_behind_a_long_job_of_its_repo() {
        for op in ["mirror", "backup", "import", "repack", "restore", "compose"] {
            assert_eq!(lane(op), Lane::Long, "{op}");
        }
        for op in ["read_file", "list_dir", "files", "mergeability", "is_ancestor", "nearest_ancestor", "squash", "rebase_onto"] {
            assert_eq!(lane(op), Lane::Quick, "{op}");
        }
        let mirror = repo_lock("lanes-r1", lane("mirror"));
        let _held = mirror.lock().unwrap();
        // The mirror push holds the long lane: a read of the same repo still starts.
        assert!(repo_lock("lanes-r1", lane("read_file")).try_lock().is_ok());
        assert!(repo_lock("lanes-r1", lane("backup")).try_lock().is_err());
        // #EXP-2802: and so does a merge train's push.
        assert!(repo_lock("lanes-r1", lane("push_train")).try_lock().is_ok());
    }

    #[test]
    fn heavy_jobs_get_the_longest_budgets() {
        assert!(budget("import") > budget("compose"));
        assert!(budget("compose") > PAUSE_MAX);
        assert!(budget("read_file") < budget("compose"));
    }
}
