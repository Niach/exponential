//! #EXP-2751 (phase 3 of the generic runner, #EXP-2748): the machine host.
//! `exponential daemon` hosts the machine's backends: the registry's
//! ([`runner_core::backends::Registry`]) plus the kinds every machine runs
//! with no entry (#AOS-1: `local`, the computer's own agents with no login,
//! [`runner_core::backends::Kind::implicit`]):
//!
//! - **one backend** (a machine with nothing registered: only `local`): its
//!   worker in this process ([`Layout::Sole`], [`WorkerMode::Sole`]);
//! - **several**: this process supervises one worker process per backend
//!   (`daemon --backend <id>`, [`WorkerMode::Managed`]), each with its own
//!   data dir as `EXP_DATA_DIR`, and owns the machine's pidfile. A worker
//!   that dies is started again (with a back-off), one that hangs (no sign of
//!   life for [`SILENT_LOOKS`], #EXP-3019) is ended first; one whose entry goes is
//!   stopped; a new build on disk re-execs the host (its workers keep running
//!   and are adopted through their `worker.pid`).
//!
//! A machine with no registry file whose kind finds its backend outside it
//! (an Exponential account signed in before there were backends, or since:
//! [`runner_core::backends::Kind::adopt`]) gets that backend registered as
//! its root the first time the host looks ([`layout`]); there is no
//! registry-less daemon loop.
//!
//! Whenever the layout changes under a running host (`backends add`,
//! `backends remove`, an adopted sign-in), the process hosting the old
//! layout stops and starts again as the new one.
//!
//! Nothing here knows a backend kind: the kinds come from the binary
//! ([`runner_core::backends::Kinds`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{anyhow, bail, Context as _};
use runner_core::backends::{self, Entry, Kinds, Registry, Worker, WorkerMode, EXIT_RESTART};

/// The env var a managed worker learns the machine data dir from (its own
/// `EXP_DATA_DIR` is its backend's).
pub const MACHINE_DATA_DIR_VAR: &str = "EXP_MACHINE_DATA_DIR";

/// How often a running host or worker re-reads the registry.
pub const LAYOUT_CHECK: Duration = Duration::from_secs(5);
/// A worker that died is started again after this, doubling per failure in
/// a row up to [`RESTART_BACKOFF_MAX`]; one that ran [`HEALTHY_RUN`] resets.
const RESTART_BACKOFF: Duration = Duration::from_secs(5);
const RESTART_BACKOFF_MAX: Duration = Duration::from_secs(5 * 60);
const HEALTHY_RUN: Duration = Duration::from_secs(10 * 60);
/// How long a stop waits for the workers' quit sweeps (each pushes its
/// runs' work, up to 20 s, and gives its agents 5 s) before the host goes.
const STOP_WAIT: Duration = Duration::from_secs(80);
/// #EXP-3019: a worker whose main thread gave no sign ([`Worker::alive`]) for
/// this many looks of the host (one a second) hangs. Looks, not clock time: a
/// computer that slept or a host that was held up has not looked. Far above
/// what one busy step takes (network timeouts, git, agent checks: seconds).
const SILENT_LOOKS: u32 = 600;
/// How many looks a hung worker has to follow its SIGTERM before it is killed:
/// one that comes free after all pushes its runs' work first ([`STOP_WAIT`]).
const HUNG_GRACE: u32 = 90;
/// How often the kinds' [`backends::Kind::tick`] runs.
const TICK_EVERY: Duration = Duration::from_secs(5);

/// How a machine's backends are hosted.
#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    /// One backend: its worker in the host's process.
    Sole(Entry),
    /// Several: one worker process each.
    Supervised(Registry),
}

/// The layout `data_dir` asks for under `kinds`: the registry's backends
/// plus the implicit kinds'. A machine with no registry file registers what
/// a kind adopts first ([`runner_core::backends::Kind::adopt`]; only the
/// host calls this, so only the host writes).
pub fn layout(data_dir: &Path, kinds: &Kinds) -> Result<Layout, String> {
    // Whoever signed this computer in did not get to it.
    if api::accounts::new_sign_in(data_dir) {
        match adopt_sign_in(data_dir, kinds) {
            Ok(Some(root)) => log::info!("backend `{}`: the new sign-in runs from now on", root.id),
            Ok(None) => {}
            Err(err) => log::warn!("backends: the new sign-in isn't run yet: {err}"),
        }
    }
    let mut registry = match Registry::load(data_dir)? {
        // An empty registry (its last backend removed) adopts too.
        Some(registry) if !registry.backends.is_empty() => registry,
        _ => adopt(data_dir, kinds),
    };
    follow(data_dir, kinds, &mut registry);
    let hosted = kinds.hosted(&registry);
    Ok(match hosted.backends.as_slice() {
        [] => return Err("this build hosts no backend kind".to_string()),
        [only] => Layout::Sole(only.clone()),
        _ => Layout::Supervised(hosted),
    })
}

/// A machine with no backend: the root a kind adopts, saved (nothing to
/// adopt = an empty registry, not saved, so a later sign-in is adopted too).
/// A save that fails is logged: the root runs anyway, adopted again next time.
fn adopt(data_dir: &Path, kinds: &Kinds) -> Registry {
    let mut registry = Registry::default();
    if let Some(root) = adopt_root(data_dir, kinds, &[]) {
        log::info!("backend `{}` ({}): registered as this machine's root", root.id, root.kind);
        if registry.add(root).is_ok() {
            if let Err(err) = registry.save(data_dir) {
                log::warn!("backends: the adopted root is not saved: {err}");
            }
        }
    }
    registry
}

/// #AOS-1: THE adoption ([`backends::Kind::adopt`]): the root entry a kind
/// makes of what this machine is signed in to, its id free among `taken`
/// (and the implicit kinds'). The host's first start, `backends add` and
/// `daemon install` all adopt through here.
pub fn adopt_root(data_dir: &Path, kinds: &Kinds, taken: &[&str]) -> Option<Entry> {
    let mut root = kinds.iter().find_map(|kind| kind.adopt(data_dir))?;
    root.adopted = true;
    let mut reserved: Vec<&str> = kinds.iter().filter(|kind| kind.implicit()).map(|kind| kind.name()).collect();
    reserved.extend_from_slice(taken);
    root.id = backends::free_id(&root.id, &reserved);
    Some(root)
}

/// Signs `account_id` out of Exponential on this computer (`exponential
/// logout`, in its own process: what it closes belongs to other backends'
/// workers). Everything else stays: the ARC, the CLIs' logins, the daemon.
/// `Some` = signed out here, and what the person should know of the server.
pub fn sign_out(dir: &Path, account_id: &str) -> Result<Option<api::users::Left>, String> {
    let exe = runner_core::host::running_exe().map_err(|err| err.to_string())?;
    let done = terminal::process::background_command(exe)
        .arg("logout")
        .env("EXP_DATA_DIR", dir)
        .env("EXP_ACCOUNT", account_id)
        .env_remove(MACHINE_DATA_DIR_VAR)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|err| err.to_string())?;
    // Its words name the account: not for a log.
    let said = String::from_utf8_lossy(&done.stderr);
    let left = [api::users::KEY_LEFT, api::users::SERVER_MISSED].into_iter().find(|(title, _)| said.contains(title));
    let left = left.or_else(|| String::from_utf8_lossy(&done.stdout).contains(api::users::SIGNED_OUT.1).then_some(api::users::SIGNED_OUT));
    done.status.success().then_some(left).ok_or_else(|| "The sign-out didn't finish.".to_string())
}

/// Whether `registry` holds a backend whose data may be the machine's
/// ([`backends::Kind::may_be_root`]: an Exponential account).
pub fn has_account(kinds: &Kinds, registry: &Registry) -> bool {
    registry.backends.iter().any(|entry| kinds.get(&entry.kind).is_some_and(|kind| kind.may_be_root()))
}

/// A sign-in on a machine whose registry holds only other kinds (an ARC),
/// which [`layout`] doesn't adopt by itself: registered as the root beside
/// them, for the running host to pick up. `None` = nothing to do (an empty
/// registry adopts on its own, an adopted root follows).
pub fn adopt_sign_in(data_dir: &Path, kinds: &Kinds) -> Result<Option<Entry>, String> {
    // After the sign-in itself, and never two at once.
    let _lock = api::accounts::sign_in_lock(data_dir).map_err(|err| err.to_string())?;
    let adopted = adopt_beside(data_dir, kinds)?;
    api::accounts::new_sign_in_taken(data_dir);
    Ok(adopted)
}

fn adopt_beside(data_dir: &Path, kinds: &Kinds) -> Result<Option<Entry>, String> {
    let Some(mut registry) = Registry::load(data_dir)?.filter(|registry| !registry.backends.is_empty() && !has_account(kinds, registry)) else {
        return Ok(None);
    };
    let Some(root) = adopt_root(data_dir, kinds, &registry.ids()) else { return Ok(None) };
    registry.add(root.clone())?;
    registry.save(data_dir)?;
    Ok(Some(root))
}

/// #AOS-1: an adopted root follows the sign-in ([`backends::Kind::follow`]):
/// its account signed out and another signed in, it serves that one (saved;
/// a failed save is logged and tried again on the next check).
pub fn follow(data_dir: &Path, kinds: &Kinds, registry: &mut Registry) {
    // Only an adopted root follows: one added by hand keeps its account.
    let Some(at) = registry.backends.iter().position(|entry| entry.root && entry.adopted) else { return };
    let Some(kind) = kinds.get(&registry.backends[at].kind) else { return };
    let Some(now) = kind.follow(&registry.backends[at], data_dir) else { return };
    // An account another backend serves already stays that one's.
    if registry.backends.iter().enumerate().any(|(i, other)| i != at && other.kind == now.kind && kind.same(&other.config, &now.config)) {
        return;
    }
    log::info!("backend `{}`: now serves the signed-in account", now.id);
    registry.backends[at] = now;
    if let Err(err) = registry.save(data_dir) {
        log::warn!("backends: the root's new account is not saved: {err}");
    }
}

/// The machine data dir: [`MACHINE_DATA_DIR_VAR`] in a managed worker, else
/// the process's data dir.
pub fn machine_data_dir() -> PathBuf {
    std::env::var_os(MACHINE_DATA_DIR_VAR)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(api::default_data_dir)
}

/// `exponential daemon`: hosts the machine's layout. #AOS-1: the machine
/// key exists before any backend starts, so every backend (and a later
/// Exponential sign-in) proves the same computer.
pub fn host(kinds: &Kinds, label: Option<String>) -> anyhow::Result<ExitCode> {
    let data_dir = api::default_data_dir();
    std::fs::create_dir_all(&data_dir).with_context(|| format!("create {}", data_dir.display()))?;
    if api::device_identity::cli_device_key(&data_dir).is_none() {
        log::warn!("this machine has no readable machine key: its backends register without one");
    }
    // #EXP-2931: with "Run in the background" off it ends with the app.
    crate::background::watch(&data_dir);
    // Opened chat files an earlier sign-out could not delete or didn't get
    // to, also when nobody is signed in and this ends at once.
    api::accounts::AuthStore::load(data_dir.clone()).settle_chat_files();
    api::chat_files::finish(&data_dir);
    api::chat_files::keep_finishing(&data_dir);
    match layout(&data_dir, kinds).map_err(|err| anyhow!(err))? {
        Layout::Sole(entry) => run_here(kinds, entry, WorkerMode::Sole, data_dir, label),
        Layout::Supervised(_) => supervise(kinds, &data_dir, label),
    }
}

/// `exponential daemon --backend <id>`: one backend's worker, as its host
/// started it.
pub fn worker(kinds: &Kinds, id: &str, label: Option<String>) -> anyhow::Result<ExitCode> {
    let data_dir = machine_data_dir();
    let registry = kinds.hosted(&Registry::load(&data_dir).map_err(|err| anyhow!(err))?.unwrap_or_default());
    let entry = registry.get(id).cloned().ok_or_else(|| anyhow!("no backend `{id}` is registered"))?;
    run_here(kinds, entry, WorkerMode::Managed, data_dir, label)
}

/// Runs `entry`'s worker in this process (its scope entered first).
fn run_here(kinds: &Kinds, entry: Entry, mode: WorkerMode, data_dir: PathBuf, label: Option<String>) -> anyhow::Result<ExitCode> {
    let kind = Arc::clone(
        kinds
            .get(&entry.kind)
            .ok_or_else(|| anyhow!("backend `{}`: this build cannot run `{}` backends", entry.id, entry.kind))?,
    );
    let worker = Worker::new(entry, mode, data_dir, label).with_kinds(kinds.clone());
    std::fs::create_dir_all(&worker.dir).with_context(|| format!("create {}", worker.dir.display()))?;
    worker.alive();
    if mode == WorkerMode::Managed && !worker.entry.root && api::default_data_dir() != worker.dir {
        bail!(
            "backend `{}` runs with EXP_DATA_DIR={} (its host, `exponential daemon`, starts it)",
            worker.entry.id,
            worker.dir.display()
        );
    }
    backends::enter(worker.scope()).map_err(|_| anyhow!("this process already works for a backend"))?;
    // Here for every kind: on Windows a stop reaches only a process that
    // listens for it.
    crate::daemon::install_signal_handler();
    log::info!("backend `{}` ({}): worker starting ({mode:?})", worker.entry.id, worker.entry.kind);
    let status = kind.run(worker).map_err(|err| anyhow!(err))?;
    Ok(ExitCode::from(status))
}

/// Whether `worker` runs the machine's own chores (the shared clones' cargo
/// targets and disk keeper): the sole worker, else the registry's first of
/// its kind (an ARC backend registered before it does no chores).
pub fn runs_machine_chores(worker: &Worker) -> bool {
    match worker.mode {
        WorkerMode::Sole => true,
        WorkerMode::Managed => Registry::load(&worker.data_dir)
            .ok()
            .flatten()
            .and_then(|registry| first_of_kind(&registry, &worker.entry.kind).map(|first| first.id == worker.entry.id))
            .unwrap_or(worker.entry.root),
    }
}

fn first_of_kind<'a>(registry: &'a Registry, kind: &str) -> Option<&'a Entry> {
    registry.backends.iter().find(|entry| entry.kind == kind)
}

/// Whether the host itself looks for updates: no hosted backend's worker
/// does ([`backends::Kind::updates_runner`]; a machine with only ARC or
/// only `local`).
pub fn host_updates(kinds: &Kinds, registry: &Registry) -> bool {
    !registry.backends.iter().any(|entry| kinds.get(&entry.kind).is_some_and(|kind| kind.updates_runner()))
}

/// What a running daemon process hosts, against the registry: a change it
/// does not host as it is means a restart ([`Self::changed`]).
pub struct LayoutWatch {
    machine_dir: PathBuf,
    kinds: Kinds,
    expect: Expect,
    last: Instant,
}

enum Expect {
    Sole(Entry),
    Managed(Entry),
}

impl LayoutWatch {
    pub fn new(machine_dir: PathBuf, kinds: Kinds, worker: &Worker) -> Self {
        let expect = match worker.mode {
            WorkerMode::Sole => Expect::Sole(worker.entry.clone()),
            WorkerMode::Managed => Expect::Managed(worker.entry.clone()),
        };
        Self { machine_dir, kinds, expect, last: Instant::now() }
    }

    /// Whether the registry no longer matches this process (checked every
    /// [`LAYOUT_CHECK`]; an unreadable registry is no change).
    pub fn changed(&mut self) -> bool {
        if self.last.elapsed() < LAYOUT_CHECK {
            return false;
        }
        self.last = Instant::now();
        match &self.expect {
            // The sole worker IS the host: it adopts and re-reads.
            Expect::Sole(entry) => match layout(&self.machine_dir, &self.kinds) {
                Ok(Layout::Sole(now)) => entry != &now,
                Ok(Layout::Supervised(_)) => true,
                Err(_) => false,
            },
            // A managed worker restarts on a change of its own entry (its
            // policy); the host stops it when the entry goes.
            Expect::Managed(entry) => match Registry::load(&self.machine_dir) {
                Ok(registry) => self.kinds.hosted(&registry.unwrap_or_default()).get(&entry.id).is_some_and(|now| now != entry),
                _ => false,
            },
        }
    }
}

// ---------------------------------------------------------------------------
// The supervisor
// ---------------------------------------------------------------------------

/// One backend's worker process.
struct Child {
    pid: u32,
    /// The entry it was started with (a changed one is restarted).
    entry: Entry,
    started: Instant,
    /// A stop was sent (its entry went, or the host stops).
    stopping: bool,
    signs: Signs,
}

/// What the host sees of a worker's sign of life ([`backends::WORKER_ALIVE`]).
#[derive(Debug, Default)]
struct Signs {
    /// `None` = this worker isn't judged: a build from before the sign, or
    /// a data dir the host can't write to.
    file: Option<PathBuf>,
    last: Option<SystemTime>,
    silent: u32,
}

#[derive(Debug, PartialEq)]
enum Look {
    Fine,
    /// Silent for too long: ask it to end.
    Hung,
    /// It did not follow.
    Kill,
}

impl Signs {
    fn file(data_dir: &Path, id: &str) -> PathBuf {
        backends::backend_dir(data_dir, id).join(backends::WORKER_ALIVE)
    }

    /// Of a worker about to be started: its first sign is due from now on.
    fn starting(data_dir: &Path, id: &str) -> Self {
        let file = Self::file(data_dir, id);
        let made = file.parent().is_some_and(|dir| std::fs::create_dir_all(dir).is_ok()) && backends::sign(&file);
        Self { last: modified(&file), file: made.then_some(file), silent: 0 }
    }

    /// Of a worker another host started: judged only when it signed after it
    /// wrote its pidfile, so one from before the sign is left alone.
    /// `ours`: the pid is this backend's worker, not a process that got the
    /// number after a crash.
    fn adopted(data_dir: &Path, id: &str, pidfile: &Path, ours: bool) -> Self {
        let file = Self::file(data_dir, id);
        let last = modified(&file);
        let signs = ours && last.zip(modified(pidfile)).is_some_and(|(sign, pid)| sign > pid);
        Self { file: signs.then_some(file), last, silent: 0 }
    }

    /// One look, one a second.
    fn look(&mut self) -> Look {
        let Some(file) = &self.file else { return Look::Fine };
        let now = modified(file);
        if now != self.last {
            self.last = now;
            self.silent = 0;
            return Look::Fine;
        }
        self.silent += 1;
        match self.silent {
            // A disk that takes no write keeps every sign away: no hang.
            SILENT_LOOKS if !writable(file) => {
                self.silent = 0;
                Look::Fine
            }
            SILENT_LOOKS => Look::Hung,
            // Again each minute: one stuck in the kernel can't die yet.
            n if n >= SILENT_LOOKS + HUNG_GRACE && (n - SILENT_LOOKS - HUNG_GRACE) % 60 == 0 => Look::Kill,
            _ => Look::Fine,
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

/// Whether `pid` was started as `id`'s worker ([`spawn`]).
#[cfg(unix)]
fn runs_backend(pid: u32, id: &str) -> bool {
    let out = terminal::process::background_command("ps").args(["-ww", "-o", "args=", "-p", &pid.to_string()]).stdin(std::process::Stdio::null()).output();
    out.is_ok_and(|out| names_backend(&String::from_utf8_lossy(&out.stdout), id))
}

/// Not asked here: an adopted worker isn't judged until its next start.
#[cfg(windows)]
fn runs_backend(_: u32, _: &str) -> bool {
    false
}

#[cfg(unix)]
fn names_backend(args: &str, id: &str) -> bool {
    let words: Vec<&str> = args.split_whitespace().collect();
    words.windows(3).any(|three| three == ["daemon", "--backend", id])
}

/// Whether the host can sign beside `file` itself right now.
fn writable(file: &Path) -> bool {
    let probe = file.with_extension("probe");
    let ok = backends::sign(&probe);
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Where a hung worker's main thread sits, for the log (Linux).
fn stuck_in(pid: u32) -> String {
    let wait = std::fs::read_to_string(format!("/proc/{pid}/wchan")).unwrap_or_default();
    let state = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let state = state.lines().find_map(|line| line.strip_prefix("State:")).unwrap_or("unknown").trim().to_string();
    format!("state {state}, waiting in {}", if wait.is_empty() { "?" } else { wait.as_str() })
}

/// A backend with no worker right now.
#[derive(Default)]
struct Down {
    failures: u32,
    next_start: Option<Instant>,
}

fn supervise(kinds: &Kinds, data_dir: &Path, label: Option<String>) -> anyhow::Result<ExitCode> {
    if let Some(pid) = runner_core::host::daemon_pid(data_dir) {
        if pid != std::process::id() {
            bail!("A daemon is already running (pid {pid}).");
        }
    }
    let pidfile = runner_core::host::pidfile(data_dir);
    std::fs::write(&pidfile, std::process::id().to_string()).context("write the daemon pidfile")?;
    crate::daemon::install_signal_handler();
    let binary = crate::self_update::BinaryStamp::now();
    let mut children: HashMap<String, Child> = HashMap::new();
    let mut down: HashMap<String, Down> = HashMap::new();
    let mut registry = match layout(data_dir, kinds) {
        Ok(Layout::Supervised(registry)) => registry,
        _ => Registry::default(),
    };
    // A host that re-exec'd (a new build) or died finds its workers running.
    for entry in &registry.backends {
        let path = backends::backend_dir(data_dir, &entry.id).join(backends::WORKER_PIDFILE);
        if let Some(pid) = runner_core::host::live_pid(&path) {
            log::info!("backend `{}`: adopting its running worker (pid {pid})", entry.id);
            let signs = Signs::adopted(data_dir, &entry.id, &path, runs_backend(pid, &entry.id));
            children.insert(entry.id.clone(), Child { pid, entry: entry.clone(), started: Instant::now(), stopping: false, signs });
        }
    }
    log::info!("daemon hosting {} backends: {}", registry.backends.len(), registry.ids().join(", "));
    let mut last_layout = Instant::now();
    let mut last_tick: Option<Instant> = None;
    let mut last_binary = Instant::now();
    let mut updating: Option<std::thread::JoinHandle<()>> = None;
    let mut restart = false;
    while !crate::daemon::shutdown_requested() {
        std::thread::sleep(Duration::from_secs(1));
        if last_layout.elapsed() >= LAYOUT_CHECK {
            last_layout = Instant::now();
            match layout(data_dir, kinds) {
                Ok(Layout::Supervised(now)) => {
                    if now != registry {
                        log::info!("backends now: {}", now.ids().join(", "));
                        // A changed entry (the root following a new sign-in)
                        // starts at once, whatever its old one's failures.
                        for entry in &now.backends {
                            if registry.get(&entry.id) != Some(entry) {
                                down.remove(&entry.id);
                            }
                        }
                    }
                    registry = now;
                }
                Ok(_) => {
                    log::info!("the machine's backends changed: restarting the daemon");
                    restart = true;
                    break;
                }
                Err(err) => log::warn!("backends: {err}"),
            }
        }
        reap(&mut children, &mut down);
        end_hung(&mut children);
        // Stop what went or changed; start what has no worker.
        for child in children.values_mut().filter(|child| !child.stopping) {
            let wanted = registry.get(&child.entry.id);
            if wanted != Some(&child.entry) {
                log::info!("backend `{}`: {} — stopping its worker", child.entry.id, if wanted.is_some() { "changed" } else { "removed" });
                terminate(child.pid);
                child.stopping = true;
            }
        }
        for entry in &registry.backends {
            if children.contains_key(&entry.id) {
                continue;
            }
            let state = down.entry(entry.id.clone()).or_default();
            if state.next_start.is_some_and(|at| Instant::now() < at) {
                continue;
            }
            let signs = Signs::starting(data_dir, &entry.id);
            match spawn(data_dir, entry, label.as_deref()) {
                Ok(pid) => {
                    log::info!("backend `{}`: worker started (pid {pid})", entry.id);
                    children.insert(entry.id.clone(), Child { pid, entry: entry.clone(), started: Instant::now(), stopping: false, signs });
                }
                Err(err) => {
                    state.failures += 1;
                    state.next_start = Some(Instant::now() + backoff(state.failures));
                    log::warn!("backend `{}`: its worker failed to start: {err:#}", entry.id);
                }
            }
        }
        if last_tick.is_none_or(|at| at.elapsed() >= TICK_EVERY) {
            last_tick = Some(Instant::now());
            for entry in &registry.backends {
                if let Some(kind) = kinds.get(&entry.kind) {
                    kind.tick(entry, data_dir);
                }
            }
        }
        // A worker (or the check below) installed a new build: the host runs
        // it too (its workers keep running and are adopted by the new process).
        if last_binary.elapsed() >= Duration::from_secs(10) {
            last_binary = Instant::now();
            // Off this thread: a download takes minutes.
            if updating.as_ref().is_none_or(|check| check.is_finished())
                && host_updates(kinds, &registry)
                && crate::self_update::auto_check_due(data_dir, crate::self_update::DAEMON_CHECK_INTERVAL_SECS)
            {
                let (machine_dir, started) = (data_dir.to_path_buf(), binary.clone());
                updating = Some(std::thread::spawn(move || {
                    match crate::self_update::check_and_install_shared(&machine_dir, &started) {
                        Ok(outcome) => log::info!("update check: {outcome:?}"),
                        Err(err) => log::warn!("update failed: {err:#}"),
                    }
                }));
            }
            if binary.replaced() {
                log::info!("a new build is installed: re-executing the host");
                crate::self_update::exec_self();
            }
        }
    }
    log::info!("daemon stopping: stopping {} backend worker(s)", children.len());
    for child in children.values() {
        terminate(child.pid);
    }
    let deadline = Instant::now() + STOP_WAIT;
    while !children.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
        reap(&mut children, &mut down);
    }
    for (id, child) in &children {
        log::warn!("backend `{id}`: its worker (pid {}) did not stop in {}s", child.pid, STOP_WAIT.as_secs());
    }
    let _ = std::fs::remove_file(&pidfile);
    if restart {
        crate::self_update::exec_self();
    }
    Ok(ExitCode::SUCCESS)
}

/// #EXP-3019: ends the workers that hang; [`reap`] then starts them again.
fn end_hung(children: &mut HashMap<String, Child>) {
    for (id, child) in children.iter_mut() {
        match child.signs.look() {
            Look::Fine => {}
            Look::Hung => {
                log::error!("backend `{id}`: its worker (pid {}) gave no sign of life for {SILENT_LOOKS} s ({}): starting it again", child.pid, stuck_in(child.pid));
                terminate(child.pid);
            }
            Look::Kill => {
                log::warn!("backend `{id}`: its worker (pid {}) did not end: killing it", child.pid);
                kill(child.pid);
            }
        }
    }
}

/// The back-off after `failures` failed starts in a row.
fn backoff(failures: u32) -> Duration {
    RESTART_BACKOFF.saturating_mul(1 << failures.saturating_sub(1).min(8)).min(RESTART_BACKOFF_MAX)
}

/// Starts `entry`'s worker: this binary, `daemon --backend <id>`, on its
/// data dir.
fn spawn(data_dir: &Path, entry: &Entry, label: Option<&str>) -> anyhow::Result<u32> {
    let exe = runner_core::host::running_exe().context("resolve the running binary")?;
    let dir = Registry::data_dir_of(entry, data_dir);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let mut command = std::process::Command::new(exe);
    command.args(["daemon", "--backend", &entry.id]);
    if let Some(label) = label {
        command.args(["--label", label]);
    }
    command
        .env(MACHINE_DATA_DIR_VAR, data_dir)
        .env("EXP_DATA_DIR", &dir)
        // The host's selector is no worker's: each signs in as its backend.
        .env_remove("EXP_ACCOUNT")
        .stdin(std::process::Stdio::null());
    // Reaped by pid ([`reap`]): the handle would be lost on a re-exec.
    #[cfg(unix)]
    let pid = command.spawn().map(|child| child.id());
    #[cfg(windows)]
    let pid = runner_service::win::spawn_kept(&mut command);
    pid.context("spawn the worker")
}

/// Takes the workers that ended out of `children`, scheduling their next
/// start in `down`.
fn reap(children: &mut HashMap<String, Child>, down: &mut HashMap<String, Down>) {
    let ended: Vec<(String, Option<i32>)> = children
        .iter()
        .filter_map(|(id, child)| exited(child.pid).map(|status| (id.clone(), status)))
        .collect();
    for (id, status) in ended {
        let Some(child) = children.remove(&id) else { continue };
        let state = down.entry(id.clone()).or_default();
        if child.stopping || status == Some(i32::from(EXIT_RESTART)) {
            state.failures = 0;
            state.next_start = None;
            log::info!("backend `{id}`: worker ended ({status:?})");
            continue;
        }
        if child.started.elapsed() >= HEALTHY_RUN {
            state.failures = 0;
        }
        state.failures += 1;
        let wait = backoff(state.failures);
        state.next_start = Some(Instant::now() + wait);
        log::warn!("backend `{id}`: worker ended ({status:?}); starting it again in {}s", wait.as_secs());
    }
}

/// `Some(exit status)` once `pid` ended (`None` inside = killed by a
/// signal, or not this process's child and gone).
#[cfg(unix)]
fn exited(pid: u32) -> Option<Option<i32>> {
    let mut status: libc::c_int = 0;
    let waited = unsafe { libc::waitpid(pid as libc::pid_t, &mut status, libc::WNOHANG) };
    if waited == pid as libc::pid_t {
        return Some(libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status)));
    }
    if waited == 0 {
        return None;
    }
    // Not our child (adopted from a host that died): alive while it answers.
    (!runner_core::host::is_live(pid)).then_some(None)
}

#[cfg(windows)]
use runner_service::win::exited;

/// A worker that only starts and has no ear yet is asked again while the
/// host waits for it ([`reap`] sees it end).
#[cfg(windows)]
fn terminate(pid: u32) {
    std::thread::spawn(move || {
        let until = Instant::now() + STOP_WAIT;
        while !runner_service::win::request_stop(pid) && runner_core::host::is_live(pid) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

#[cfg(unix)]
fn terminate(pid: u32) {
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGTERM);
    }
}

#[cfg(unix)]
fn kill(pid: u32) {
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGKILL);
    }
}

#[cfg(windows)]
fn kill(pid: u32) {
    runner_service::win::kill(pid);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-3019
    #[test]
    fn a_silent_worker_hangs_and_one_that_signs_late_does_not() {
        let dir = temp_dir("signs");
        let mut signs = Signs::starting(&dir, "home");
        let file = signs.file.clone().expect("the host made it");
        // Later each time, whatever the file system's clock steps are.
        let mut at = SystemTime::now();
        let mut sign = || {
            at += Duration::from_secs(1);
            std::fs::File::options().append(true).open(&file).unwrap().set_modified(at).unwrap();
        };
        for _ in 0..3 {
            assert!((1..SILENT_LOOKS).all(|_| signs.look() == Look::Fine), "busy, not hung");
            sign();
            assert_eq!(signs.look(), Look::Fine);
        }
        assert!((1..SILENT_LOOKS).all(|_| signs.look() == Look::Fine));
        assert_eq!(signs.look(), Look::Hung);
        // It follows its SIGTERM, or is killed.
        assert!((1..HUNG_GRACE).all(|_| signs.look() == Look::Fine));
        assert_eq!(signs.look(), Look::Kill);
        assert_eq!(signs.look(), Look::Fine, "not again every second");
        sign();
        assert_eq!(signs.look(), Look::Fine);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_worker_from_before_the_sign_is_not_judged() {
        let dir = temp_dir("signs-old");
        let backend = backends::backend_dir(&dir, "home");
        std::fs::create_dir_all(&backend).unwrap();
        let (pidfile, file) = (backend.join(backends::WORKER_PIDFILE), backend.join(backends::WORKER_ALIVE));
        std::fs::write(&pidfile, "1").unwrap();
        assert!(Signs::adopted(&dir, "home", &pidfile, true).file.is_none(), "it never signed");
        let day = Duration::from_secs(86_400);
        assert!(backends::sign(&file));
        let set = |by: SystemTime| std::fs::File::options().append(true).open(&file).unwrap().set_modified(by).unwrap();
        set(SystemTime::now() - day);
        let mut old = Signs::adopted(&dir, "home", &pidfile, true);
        assert!((0..2 * SILENT_LOOKS).all(|_| old.look() == Look::Fine), "an earlier worker's sign");
        set(SystemTime::now() + day);
        assert!(Signs::adopted(&dir, "home", &pidfile, true).file.is_some());
        assert!(Signs::adopted(&dir, "home", &pidfile, false).file.is_none(), "another process has its number");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_worker_is_known_by_how_it_was_started() {
        assert!(names_backend("/opt/exponential daemon --backend home --label My PC", "home"));
        for args in ["", "/opt/exponential tray", "/opt/exponential daemon", "/opt/exponential daemon --backend home-2"] {
            assert!(!names_backend(args, "home"), "{args}");
        }
        assert!(!runs_backend(std::process::id(), "home"));
    }

    /// The whole way with a real process that ignores its SIGTERM.
    #[cfg(unix)]
    #[test]
    fn a_hung_worker_is_ended_and_started_again_after_the_back_off() {
        let dir = temp_dir("hung");
        let mut shell = std::process::Command::new("sh");
        let child = shell.args(["-c", "trap '' TERM; echo up; while :; do sleep 1; done"]).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let pid = child.id();
        let mut up = [0u8; 3];
        std::io::Read::read_exact(&mut child.stdout.unwrap(), &mut up).unwrap();
        let mut signs = Signs::starting(&dir, "home");
        signs.silent = SILENT_LOOKS - 1;
        let hung = Child { pid, entry: entry("home", true), started: Instant::now(), stopping: false, signs };
        let (mut children, mut down) = (HashMap::from([("home".to_string(), hung)]), HashMap::new());
        end_hung(&mut children);
        std::thread::sleep(Duration::from_millis(200));
        reap(&mut children, &mut down);
        assert!(children.contains_key("home"), "it ignored the SIGTERM");
        (0..HUNG_GRACE).for_each(|_| end_hung(&mut children));
        let until = Instant::now() + Duration::from_secs(20);
        while children.contains_key("home") {
            assert!(Instant::now() < until, "killed");
            std::thread::sleep(Duration::from_millis(20));
            reap(&mut children, &mut down);
        }
        assert_eq!(down["home"].failures, 1);
        assert!(down["home"].next_start.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn entry(id: &str, root: bool) -> Entry {
        Entry {
            id: id.to_string(),
            kind: "exponential".to_string(),
            config: serde_json::json!({}),
            agents: Default::default(),
            added_at: None,
            root,
            adopted: false,
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runner-machine-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A kind that is never the root and leaves updates to the host (ARC).
    struct Guest;

    impl backends::Kind for Guest {
        fn name(&self) -> &'static str {
            "guest"
        }
        fn usage(&self) -> &'static str {
            ""
        }
        fn configure(&self, _: &Path, _: &[String]) -> Result<serde_json::Value, String> {
            Ok(serde_json::json!({}))
        }
        fn suggest_id(&self, _: &serde_json::Value) -> String {
            "guest".to_string()
        }
        fn describe(&self, _: &Entry) -> String {
            String::new()
        }
        fn run(&self, _: Worker) -> Result<u8, String> {
            Ok(backends::EXIT_OK)
        }
    }

    /// An Exponential-like kind that adopts a root while `signed_in` says so.
    struct Account(Arc<std::sync::atomic::AtomicBool>);

    impl backends::Kind for Account {
        fn name(&self) -> &'static str {
            "exponential"
        }
        fn usage(&self) -> &'static str {
            ""
        }
        fn configure(&self, _: &Path, _: &[String]) -> Result<serde_json::Value, String> {
            Ok(serde_json::json!({}))
        }
        fn suggest_id(&self, _: &serde_json::Value) -> String {
            "home".to_string()
        }
        fn may_be_root(&self) -> bool {
            true
        }
        fn updates_runner(&self) -> bool {
            true
        }
        fn describe(&self, _: &Entry) -> String {
            String::new()
        }
        fn adopt(&self, _: &Path) -> Option<Entry> {
            self.0.load(std::sync::atomic::Ordering::SeqCst).then(|| entry("home", true))
        }
        fn run(&self, _: Worker) -> Result<u8, String> {
            Ok(backends::EXIT_OK)
        }
    }

    fn kinds(signed_in: &Arc<std::sync::atomic::AtomicBool>) -> Kinds {
        Kinds::new(vec![
            Arc::new(Account(Arc::clone(signed_in))),
            Arc::new(Guest),
            Arc::new(crate::local_kind::LocalKind::default()),
        ])
    }

    fn local() -> Entry {
        backends::implicit_entry(&crate::local_kind::LocalKind::default())
    }

    /// #AOS-1: a machine with nothing registered and nobody signed in hosts
    /// `local` alone, in its own process; a sign-in later is adopted as the
    /// root (saved), and from there `local` runs beside it.
    #[test]
    fn the_layout_follows_the_registry_with_local_always_there() {
        let dir = temp_dir("layout");
        let signed_in = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let kinds = kinds(&signed_in);
        assert_eq!(layout(&dir, &kinds), Ok(Layout::Sole(local())));
        assert!(Registry::load(&dir).unwrap().is_none(), "nothing adopted: nothing written");
        signed_in.store(true, std::sync::atomic::Ordering::SeqCst);
        let Ok(Layout::Supervised(hosted)) = layout(&dir, &kinds) else { panic!("an adopted root runs beside local") };
        assert_eq!(hosted.ids(), vec!["home", "local"]);
        assert_eq!(Registry::load(&dir).unwrap().unwrap().ids(), vec!["home"], "the root is saved, local never is");
        // Signed out again: the registry stays as saved (no re-adoption).
        signed_in.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(layout(&dir, &kinds), Ok(Layout::Supervised(_))));
        // A registry file with only another kind: nothing is adopted.
        let other = temp_dir("layout-guest");
        let mut registry = Registry::default();
        registry.add(Entry { kind: "guest".to_string(), ..entry("arc", false) }).unwrap();
        registry.save(&other).unwrap();
        signed_in.store(true, std::sync::atomic::Ordering::SeqCst);
        let Ok(Layout::Supervised(hosted)) = layout(&other, &kinds) else { panic!() };
        assert_eq!(hosted.ids(), vec!["arc", "local"]);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    /// #AOS-1: a registry emptied by `backends remove` adopts the sign-in
    /// again, as a missing one does.
    #[test]
    fn an_emptied_registry_adopts_the_sign_in() {
        let dir = temp_dir("emptied");
        let signed_in = Arc::new(std::sync::atomic::AtomicBool::new(true));
        Registry::default().save(&dir).unwrap();
        let Ok(Layout::Supervised(hosted)) = layout(&dir, &kinds(&signed_in)) else { panic!("the sign-in is adopted") };
        assert_eq!(hosted.ids(), vec!["home", "local"]);
        assert_eq!(Registry::load(&dir).unwrap().unwrap().ids(), vec!["home"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #AOS-1: the adopted root serves the signed-in account: A signs out,
    /// B signs in, the root (same id) serves B; an account another backend
    /// serves stays that one's.
    #[test]
    fn the_adopted_root_follows_the_sign_in() {
        use api::accounts::{account_id_for, Account, AuthStore};
        let dir = temp_dir("follow");
        let kinds = Kinds::new(vec![Arc::new(crate::exponential_kind::ExponentialKind), Arc::new(crate::local_kind::LocalKind::default())]);
        let account = |user: &str| Account {
            id: account_id_for("https://app.exponential.at", user),
            instance_url: "https://app.exponential.at".into(),
            user_id: user.into(),
            email: format!("{user}@x.at"),
            name: None,
            is_admin: false,
            onboarding_completed_at: None,
        };
        let (a, b) = (account("a"), account("b"));
        let auth = AuthStore::load(dir.clone());
        auth.mirror(&a, Some("token")).unwrap();
        let root = |dir: &Path| Registry::load(dir).unwrap().unwrap().primary().cloned().unwrap();
        let Ok(Layout::Supervised(_)) = layout(&dir, &kinds) else { panic!("A is adopted") };
        let adopted = root(&dir);
        assert_eq!(adopted.config_str(crate::exponential_kind::ACCOUNT_ID), Some(a.id.as_str()));
        auth.sign_out(&a.id);
        auth.mirror(&b, Some("token")).unwrap();
        let Ok(Layout::Supervised(hosted)) = layout(&dir, &kinds) else { panic!() };
        let now = hosted.primary().cloned().unwrap();
        assert_eq!((now.id.as_str(), now.config_str(crate::exponential_kind::ACCOUNT_ID)), (adopted.id.as_str(), Some(b.id.as_str())), "the same root, B's");
        assert_eq!(root(&dir), now, "saved");
        assert!(now.adopted, "adopted, so it follows");
        // B signed in still: nothing moves.
        assert!(matches!(layout(&dir, &kinds), Ok(Layout::Supervised(_))));
        assert_eq!(root(&dir), now);
        // A root added by hand (`backends add exponential --account X`) keeps
        // its account and policy when X signs out and Z signs in.
        let hand = temp_dir("follow-hand");
        let (x, z) = (account("x"), account("z"));
        let auth = AuthStore::load(hand.clone());
        auth.mirror(&x, Some("token")).unwrap();
        let mut registry = Registry::default();
        let mut added = Entry { config: crate::exponential_kind::config_of(&x), ..entry("home", true) };
        added.agents.parse_spec("claude=work").unwrap();
        registry.add(added.clone()).unwrap();
        registry.save(&hand).unwrap();
        auth.sign_out(&x.id);
        auth.mirror(&z, Some("token")).unwrap();
        assert!(matches!(layout(&hand, &kinds), Ok(Layout::Supervised(_))));
        assert_eq!(root(&hand), added, "never moved to Z");
        let _ = std::fs::remove_dir_all(&hand);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #ARC-44: the phone signed this computer in beside an ARC, and the
    /// worker ended before the account was registered: the host does it, once.
    #[test]
    fn a_new_sign_in_nobody_registered_is_picked_up_by_the_host() {
        let dir = temp_dir("left");
        let signed_in = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let kinds = kinds(&signed_in);
        let mut registry = Registry::default();
        registry.add(Entry { kind: "guest".to_string(), ..entry("arc", false) }).unwrap();
        registry.save(&dir).unwrap();
        let ids = || Registry::load(&dir).unwrap().unwrap().ids().into_iter().map(str::to_string).collect::<Vec<_>>();
        layout(&dir, &kinds).ok().unwrap();
        assert_eq!(ids(), ["arc"], "a sign-in from before is nobody's to register");
        let user: api::login::AuthUser = serde_json::from_value(serde_json::json!({"id": "u1", "email": "me@x.at"})).unwrap();
        let first = api::accounts::AuthStore::sign_in_first(&dir, "https://one.example", "token", &user, &|| false);
        assert!(matches!(first, Ok(api::accounts::First::SignedIn(..))));
        layout(&dir, &kinds).ok().unwrap();
        assert_eq!(ids(), ["arc", "home"]);
        // Removed by hand: it stays removed.
        registry.save(&dir).unwrap();
        layout(&dir, &kinds).ok().unwrap();
        assert_eq!(ids(), ["arc"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_running_host_sees_a_layout_it_does_not_host() {
        let dir = temp_dir("watch");
        let signed_in = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let kinds = kinds(&signed_in);
        let sole = Worker::new(local(), WorkerMode::Sole, dir.clone(), None);
        let mut alone = LayoutWatch::new(dir.clone(), kinds.clone(), &sole);
        alone.last -= LAYOUT_CHECK;
        assert!(!alone.changed());
        signed_in.store(true, std::sync::atomic::Ordering::SeqCst);
        alone.last -= LAYOUT_CHECK;
        assert!(alone.changed(), "a sign-in restarts the lone local host into the supervisor");

        let mut registry = Registry::load(&dir).unwrap().unwrap();
        registry.add(entry("work", false)).unwrap();
        registry.save(&dir).unwrap();
        let worker = Worker::new(entry("work", false), WorkerMode::Managed, dir.clone(), None);
        let mut managed = LayoutWatch::new(dir.clone(), kinds.clone(), &worker);
        managed.last -= LAYOUT_CHECK;
        assert!(!managed.changed());
        registry.backends[1].agents.parse_spec("claude=work").unwrap();
        registry.save(&dir).unwrap();
        managed.last -= LAYOUT_CHECK;
        assert!(managed.changed(), "a changed policy restarts the worker");
        let worker = Worker::new(local(), WorkerMode::Managed, dir.clone(), None);
        let mut local_watch = LayoutWatch::new(dir.clone(), kinds, &worker);
        local_watch.last -= LAYOUT_CHECK;
        assert!(!local_watch.changed(), "the implicit entry never changes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_guest_backend_leaves_the_chores_and_the_updates_to_others() {
        let dir = temp_dir("guest");
        let guest = Entry { kind: "guest".to_string(), ..entry("arc", false) };
        let mut registry = Registry::default();
        registry.add(guest).unwrap();
        let kinds = Kinds::new(vec![Arc::new(crate::exponential_kind::ExponentialKind), Arc::new(Guest), Arc::new(crate::local_kind::LocalKind::default())]);
        assert!(host_updates(&kinds, &kinds.hosted(&registry)), "only the host can update this machine");
        registry.add(entry("home", true)).unwrap();
        registry.add(entry("work", false)).unwrap();
        registry.save(&dir).unwrap();
        assert!(!host_updates(&kinds, &kinds.hosted(&registry)), "the account's worker updates it");
        // The guest is first in the registry: the first account still does the chores.
        let chores = |entry: Entry| runs_machine_chores(&Worker::new(entry, WorkerMode::Managed, dir.clone(), None));
        assert!(chores(entry("home", true)));
        assert!(!chores(entry("work", false)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_launcher_knows_the_restart_status() {
        assert_eq!(runner_service::EXIT_RESTART, i32::from(EXIT_RESTART));
    }

    #[test]
    fn the_backoff_doubles_up_to_its_cap() {
        assert_eq!(backoff(1), Duration::from_secs(5));
        assert_eq!(backoff(2), Duration::from_secs(10));
        assert_eq!(backoff(4), Duration::from_secs(40));
        assert_eq!(backoff(30), RESTART_BACKOFF_MAX);
    }
}
