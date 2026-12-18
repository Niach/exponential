//! #EXP-2751 (phase 3 of the generic runner, #EXP-2748): the machine host.
//! `exponential daemon` reads the machine's backend registry
//! ([`runner_core::backends::Registry`]) and hosts it:
//!
//! - **no registry** (every install from before #EXP-2751): the daemon loop
//!   as ever, on the one signed-in account ([`Layout::Legacy`]);
//! - **one backend, the root one**: that backend's worker in this process
//!   ([`Layout::Sole`], [`WorkerMode::Sole`]): the same loop, the same files;
//! - **several**: this process supervises one worker process per backend
//!   (`daemon --backend <id>`, [`WorkerMode::Managed`]), each with its own
//!   data dir as `EXP_DATA_DIR`, and owns the machine's pidfile. A worker
//!   that dies is started again (with a back-off); one whose entry goes is
//!   stopped; a new build on disk re-execs the host (its workers keep running
//!   and are adopted through their `worker.pid`).
//!
//! Whenever the layout changes under a running host (`backends add`,
//! `backends remove`), the process hosting the old layout stops and starts
//! again as the new one.
//!
//! Nothing here knows a backend kind: the kinds come from the binary
//! ([`runner_core::backends::Kinds`]), the legacy loop as a closure.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
/// How often the kinds' [`backends::Kind::tick`] runs.
const TICK_EVERY: Duration = Duration::from_secs(5);

/// How a machine's backends are hosted.
#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    /// No registry, or an empty one: the daemon as before #EXP-2751.
    Legacy,
    /// One backend, the root one: its worker in the host's process.
    Sole(Entry),
    /// Several (or one that is not the root): one worker process each.
    Supervised(Registry),
}

/// The layout `data_dir`'s registry asks for.
pub fn layout(data_dir: &Path) -> Result<Layout, String> {
    Ok(match Registry::load(data_dir)? {
        None => Layout::Legacy,
        Some(registry) if registry.backends.is_empty() => Layout::Legacy,
        Some(registry) if registry.backends.len() == 1 && registry.backends[0].root => {
            Layout::Sole(registry.backends[0].clone())
        }
        Some(registry) => Layout::Supervised(registry),
    })
}

/// The machine data dir: [`MACHINE_DATA_DIR_VAR`] in a managed worker, else
/// the process's data dir.
pub fn machine_data_dir() -> PathBuf {
    std::env::var_os(MACHINE_DATA_DIR_VAR)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(api::default_data_dir)
}

/// `exponential daemon`: hosts the machine's layout. `legacy` = the daemon
/// loop of a machine with no registry.
pub fn host(
    kinds: &Kinds,
    label: Option<String>,
    legacy: impl FnOnce(Option<String>) -> anyhow::Result<ExitCode>,
) -> anyhow::Result<ExitCode> {
    let data_dir = api::default_data_dir();
    match layout(&data_dir).map_err(|err| anyhow!(err))? {
        Layout::Legacy => legacy(label),
        Layout::Sole(entry) => run_here(kinds, entry, WorkerMode::Sole, data_dir, label),
        Layout::Supervised(_) => supervise(kinds, &data_dir, label),
    }
}

/// `exponential daemon --backend <id>`: one backend's worker, as its host
/// started it.
pub fn worker(kinds: &Kinds, id: &str, label: Option<String>) -> anyhow::Result<ExitCode> {
    let data_dir = machine_data_dir();
    let registry = Registry::load(&data_dir)
        .map_err(|err| anyhow!(err))?
        .ok_or_else(|| anyhow!("no backend registry in {}", data_dir.display()))?;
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
    let worker = Worker::new(entry, mode, data_dir, label);
    std::fs::create_dir_all(&worker.dir).with_context(|| format!("create {}", worker.dir.display()))?;
    if mode == WorkerMode::Managed && !worker.entry.root && api::default_data_dir() != worker.dir {
        bail!(
            "backend `{}` runs with EXP_DATA_DIR={} (its host, `exponential daemon`, starts it)",
            worker.entry.id,
            worker.dir.display()
        );
    }
    backends::enter(worker.scope()).map_err(|_| anyhow!("this process already works for a backend"))?;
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

/// Whether the host itself looks for updates: no registered backend's
/// worker does ([`backends::Kind::updates_runner`]; a machine with only ARC).
fn host_updates(kinds: &Kinds, registry: &Registry) -> bool {
    !registry.backends.iter().any(|entry| kinds.get(&entry.kind).is_some_and(|kind| kind.updates_runner()))
}

/// What a running daemon process hosts, against the registry: a change it
/// does not host as it is means a restart ([`Self::changed`]).
pub struct LayoutWatch {
    machine_dir: PathBuf,
    expect: Expect,
    last: Instant,
}

enum Expect {
    Legacy,
    Sole(Entry),
    Managed(Entry),
}

impl LayoutWatch {
    pub fn new(machine_dir: PathBuf, worker: Option<&Worker>) -> Self {
        let expect = match worker {
            None => Expect::Legacy,
            Some(worker) if worker.mode == WorkerMode::Sole => Expect::Sole(worker.entry.clone()),
            Some(worker) => Expect::Managed(worker.entry.clone()),
        };
        Self { machine_dir, expect, last: Instant::now() }
    }

    pub fn machine_dir(&self) -> PathBuf {
        self.machine_dir.clone()
    }

    /// Whether the registry no longer matches this process (checked every
    /// [`LAYOUT_CHECK`]; an unreadable registry is no change).
    pub fn changed(&mut self) -> bool {
        if self.last.elapsed() < LAYOUT_CHECK {
            return false;
        }
        self.last = Instant::now();
        match &self.expect {
            Expect::Legacy | Expect::Sole(_) => {
                let Ok(now) = layout(&self.machine_dir) else { return false };
                match (&self.expect, &now) {
                    (Expect::Legacy, Layout::Legacy) => false,
                    (Expect::Sole(entry), Layout::Sole(now)) => entry != now,
                    _ => true,
                }
            }
            // A managed worker restarts on a change of its own entry (its
            // policy); the host stops it when the entry goes.
            Expect::Managed(entry) => match Registry::load(&self.machine_dir) {
                Ok(Some(registry)) => registry.get(&entry.id).is_some_and(|now| now != entry),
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
    let mut registry = match layout(data_dir) {
        Ok(Layout::Supervised(registry)) => registry,
        _ => Registry::default(),
    };
    // A host that re-exec'd (a new build) or died finds its workers running.
    for entry in &registry.backends {
        let path = backends::backend_dir(data_dir, &entry.id).join(backends::WORKER_PIDFILE);
        if let Some(pid) = runner_core::host::live_pid(&path) {
            log::info!("backend `{}`: adopting its running worker (pid {pid})", entry.id);
            children.insert(entry.id.clone(), Child { pid, entry: entry.clone(), started: Instant::now(), stopping: false });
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
            match layout(data_dir) {
                Ok(Layout::Supervised(now)) => {
                    if now != registry {
                        log::info!("backends now: {}", now.ids().join(", "));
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
            match spawn(data_dir, entry, label.as_deref()) {
                Ok(pid) => {
                    log::info!("backend `{}`: worker started (pid {pid})", entry.id);
                    children.insert(entry.id.clone(), Child { pid, entry: entry.clone(), started: Instant::now(), stopping: false });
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, root: bool) -> Entry {
        Entry {
            id: id.to_string(),
            kind: "exponential".to_string(),
            config: serde_json::json!({}),
            agents: Default::default(),
            added_at: None,
            root,
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runner-machine-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_layout_follows_the_registry() {
        let dir = temp_dir("layout");
        assert_eq!(layout(&dir), Ok(Layout::Legacy));
        let mut registry = Registry::default();
        registry.save(&dir).unwrap();
        assert_eq!(layout(&dir), Ok(Layout::Legacy));
        registry.add(entry("home", true)).unwrap();
        registry.save(&dir).unwrap();
        assert_eq!(layout(&dir), Ok(Layout::Sole(entry("home", true))));
        registry.add(entry("work", false)).unwrap();
        registry.save(&dir).unwrap();
        assert!(matches!(layout(&dir), Ok(Layout::Supervised(_))));
        // A lone backend that is not the root runs supervised (its data is
        // in its own dir, not the machine's).
        registry.remove("home");
        registry.save(&dir).unwrap();
        assert!(matches!(layout(&dir), Ok(Layout::Supervised(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_running_host_sees_a_layout_it_does_not_host() {
        let dir = temp_dir("watch");
        let mut legacy = LayoutWatch::new(dir.clone(), None);
        legacy.last -= LAYOUT_CHECK;
        assert!(!legacy.changed());
        let mut registry = Registry::default();
        registry.add(entry("home", true)).unwrap();
        registry.add(entry("work", false)).unwrap();
        registry.save(&dir).unwrap();
        legacy.last -= LAYOUT_CHECK;
        assert!(legacy.changed(), "a legacy daemon restarts into the host");

        let worker = Worker::new(entry("work", false), WorkerMode::Managed, dir.clone(), None);
        let mut managed = LayoutWatch::new(dir.clone(), Some(&worker));
        managed.last -= LAYOUT_CHECK;
        assert!(!managed.changed());
        registry.backends[1].agents.parse_spec("claude=work").unwrap();
        registry.save(&dir).unwrap();
        managed.last -= LAYOUT_CHECK;
        assert!(managed.changed(), "a changed policy restarts the worker");
        let _ = std::fs::remove_dir_all(&dir);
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

    #[test]
    fn a_guest_backend_leaves_the_chores_and_the_updates_to_others() {
        let dir = temp_dir("guest");
        let guest = Entry { kind: "guest".to_string(), ..entry("arc", false) };
        let mut registry = Registry::default();
        registry.add(guest).unwrap();
        let kinds = Kinds::new(vec![Arc::new(crate::exponential_kind::ExponentialKind), Arc::new(Guest)]);
        assert!(host_updates(&kinds, &registry), "only the host can update this machine");
        registry.add(entry("home", true)).unwrap();
        registry.add(entry("work", false)).unwrap();
        registry.save(&dir).unwrap();
        assert!(!host_updates(&kinds, &registry), "the account's worker updates it");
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
