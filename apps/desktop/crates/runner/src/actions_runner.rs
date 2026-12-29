//! #EXP-1617 (Q6): this daemon ALSO serves GitHub Actions as a self-hosted
//! runner for the team repositories that opted in (`ci.actionsRunners`). Per
//! repository it keeps one OFFICIAL `actions/runner` (pinned version, checked
//! by sha256) in `{cache}/exponential-actions-runner/<repositoryId>`,
//! configured `--ephemeral --replace` (one job, then a fresh registration
//! with a fresh token) and supervised in its own process group. A repository
//! that drops out (the switch off, the device's runner off) is deregistered
//! with a removal token and its directory removed.
//!
//! #FEED-380: every runner carries the label `exp-actions-runner` (+
//! `self-hosted`, the OS and the device's labels), and the daemon log says
//! what it does: the repositories it serves, each registration with its
//! labels, each job it takes and ends, why it holds (`held: busy …`,
//! `held: the sandbox …`) and why a registration failed.
//!
//! #FEED-378: `run.sh` (and every job under it) runs confined: its own
//! systemd user scope (`MemoryMax` = the device's memory setting,
//! `CPUWeight=1`, SCHED_IDLE), a scrubbed environment whose `HOME` is the
//! runner's own directory, and on Linux the CI namespace sandbox
//! (`__ci-sandbox`): everything in the owner's home but the runner root, the
//! daemon's data and the user's runtime directory read empty, and the Docker
//! socket is hidden unless the owner opted it in (`actionsDocker`). Linux
//! refuses to serve when the sandbox does not work there; macOS has none and
//! says so in the log. The network stays the host's.
//!
//! The reconcile loop is generic over [`RunnerHost`] (the server) and
//! [`RunnerDist`] (where a runner's files come from), so it is tested with
//! stub scripts and no network.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

/// The device cap of a build that serves Actions.
pub const ACTIONS_RUNNER_CAP: &str = "actions-runner";
/// #FEED-380: the label every runner of a device carries, whatever the
/// server sends (`runs-on: [self-hosted, exp-actions-runner]`).
pub const ACTIONS_RUNNER_LABEL: &str = "exp-actions-runner";
/// What `config.sh` writes for a registration (a configured directory).
const LOCAL_REGISTRATION: &[&str] = &[".runner", ".credentials", ".credentials_rsaparams"];
/// The Docker sockets a job does not see unless the owner opted them in.
const DOCKER_SOCKETS: &[&str] = &["/var/run/docker.sock", "/run/docker.sock"];
/// The variables a runner keeps from the daemon's environment (#FEED-378):
/// nothing else (no tokens, no D-Bus or agent sockets).
const KEPT_ENV: &[&str] = &["PATH", "LANG", "LANGUAGE", "TZ", "USER", "LOGNAME", "SHELL", "XDG_RUNTIME_DIR"];
/// The pinned `actions/runner` release (GitHub's own asset digests).
pub const RUNNER_VERSION: &str = "2.338.2";
const RUNNER_SHA256: &[(&str, &str)] = &[
    ("linux-x64", "baebf204307bac6193480852732f0aba2ae97b6c5597c244f4d5558390147c40"),
    ("linux-arm64", "670adb2f268fe21dcbb58b3db0e0aa9d5b3bddfe2c651481336e561ff86de945"),
    ("osx-x64", "109fff505a34014a7e8d1acb850c33d404811102f572b8fb9788e2fff013cc49"),
    ("osx-arm64", "25a065af409ffa317ab4d5a3b614dd15fc9c40f2172bc1b35a1b1258e919a388"),
];
/// How often the targets are re-read.
const RECONCILE_EVERY: Duration = Duration::from_secs(300);
/// The wait after a failed configure/run, doubling to the cap.
const BACKOFF_START: Duration = Duration::from_secs(30);
const BACKOFF_CAP: Duration = Duration::from_secs(600);

/// One repository to serve (`api::ci::ActionsRunnerTarget`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub repository_id: String,
    pub url: String,
    pub labels: Vec<String>,
    pub name: String,
    /// The scope's `MemoryMax` (MiB); `None` = uncapped (an older server).
    pub memory_max_mb: Option<u64>,
    /// Hold (no runner listening) while a game runs.
    pub pause_when_busy: bool,
    /// The jobs may use the host's Docker socket.
    pub docker: bool,
}

/// `self-hosted` and [`ACTIONS_RUNNER_LABEL`] first, then the server's labels
/// (an older server sends neither the label nor always `self-hosted`).
pub fn runner_labels(labels: &[String]) -> Vec<String> {
    let mut out = vec!["self-hosted".to_string(), ACTIONS_RUNNER_LABEL.to_string()];
    for label in labels {
        if !out.iter().any(|have| have.eq_ignore_ascii_case(label)) {
            out.push(label.clone());
        }
    }
    out
}

/// #FEED-378: how a runner is confined.
#[derive(Clone, Debug, Default)]
pub struct Confinement {
    /// The executable re-entered as `__ci-sandbox`; `None` = no namespace
    /// sandbox (macOS, a test).
    pub helper: Option<PathBuf>,
    /// The owner's home: all of it but the way down to the runner root
    /// reads empty inside the sandbox.
    pub home: Option<PathBuf>,
    /// Hidden as well (the daemon's data directory, `XDG_RUNTIME_DIR`).
    pub hide_dirs: Vec<PathBuf>,
    /// Hidden unless a target opts Docker in.
    pub docker_sockets: Vec<PathBuf>,
    /// Serve nothing when the sandbox does not work here (Linux).
    pub require: bool,
}

/// The directories and files a runner under `root` must not see: every
/// entry of `home` off the path down to `root` (each level's siblings), the
/// extra directories (unless they hold the root) and, without `docker`, the
/// Docker sockets. Entries this user cannot stat are left alone.
pub fn hidden_paths(confinement: &Confinement, root: &Path, docker: bool) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut dirs: Vec<PathBuf> = vec![];
    let mut files: Vec<PathBuf> = vec![];
    let mut hide = |path: PathBuf| match std::fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => dirs.push(path),
        Ok(_) => files.push(path),
        Err(_) => {}
    };
    if let Some(home) = &confinement.home {
        let mut level = home.clone();
        let mut below: Vec<OsString> = root.strip_prefix(home).map(|rest| rest.iter().map(|c| c.to_os_string()).collect()).unwrap_or_default();
        below.reverse();
        loop {
            let keep = below.pop();
            let mut entries: Vec<PathBuf> = std::fs::read_dir(&level)
                .map(|entries| entries.flatten().filter(|e| Some(e.file_name()) != keep).map(|e| e.path()).collect())
                .unwrap_or_default();
            entries.sort();
            entries.into_iter().for_each(&mut hide);
            match keep {
                Some(next) if root != level.join(&next) => level = level.join(next),
                _ => break,
            }
        }
    }
    for dir in &confinement.hide_dirs {
        if !root.starts_with(dir) {
            hide(dir.clone());
        }
    }
    if !docker {
        confinement.docker_sockets.iter().cloned().for_each(&mut hide);
    }
    dirs.sort();
    dirs.dedup();
    files.sort();
    files.dedup();
    (dirs, files)
}

/// The server's side.
pub trait RunnerHost {
    fn targets(&self) -> Result<Vec<Target>, String>;
    /// `kind` = `registration` | `remove`.
    fn token(&self, repository_id: &str, kind: &str) -> Result<String, String>;
}

/// How `config.sh` takes its `--token` without argv (actions/runner reads
/// `ACTIONS_RUNNER_INPUT_<arg>` and removes it from its environment).
const TOKEN_ENV: &str = "ACTIONS_RUNNER_INPUT_TOKEN";

/// Puts a runner's files (config.sh, run.sh, …) into an empty directory.
pub trait RunnerDist {
    fn install(&self, dir: &Path) -> Result<(), String>;
}

/// This machine's `actions/runner` asset name (`linux-x64`, `osx-arm64`, …).
pub fn platform_asset() -> Option<&'static str> {
    let os = match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "osx",
        _ => return None,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    RUNNER_SHA256.iter().find(|(a, _)| *a == format!("{os}-{arch}")).map(|(a, _)| *a)
}

/// The official release: downloaded once into `cache`, checked, unpacked per runner.
pub struct OfficialDist {
    pub cache: PathBuf,
}

impl RunnerDist for OfficialDist {
    fn install(&self, dir: &Path) -> Result<(), String> {
        let asset = platform_asset().ok_or("no actions/runner build for this machine")?;
        let expected = RUNNER_SHA256.iter().find(|(a, _)| *a == asset).map(|(_, h)| *h).unwrap_or_default();
        let file = format!("actions-runner-{asset}-{RUNNER_VERSION}.tar.gz");
        let tarball = self.cache.join(&file);
        if !tarball.exists() {
            let url = format!("https://github.com/actions/runner/releases/download/v{RUNNER_VERSION}/{file}");
            updater::download(&url, &tarball, |_, _| {}).map_err(|e| format!("download {file}: {e}"))?;
        }
        let bytes = std::fs::read(&tarball).map_err(|e| format!("read {file}: {e}"))?;
        let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        if actual != expected {
            let _ = std::fs::remove_file(&tarball);
            return Err(format!("{file}: sha256 {actual}, expected {expected}"));
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let status = terminal::process::background_command(terminal::process::system_tool("tar")).arg("-xzf").arg(&tarball).arg("-C").arg(dir).status().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("tar exited with {status}"));
        }
        Ok(())
    }
}

struct Served {
    target: Target,
    dir: PathBuf,
    child: Option<Child>,
    retry_at: Option<Instant>,
    backoff: Duration,
    /// A job runs (its `Running job:` line came, its result line not yet).
    in_job: Arc<AtomicBool>,
    /// Why it holds right now (logged once per hold).
    held: Option<String>,
}

/// Why the machine counts as busy (`ci_runner::busy::busy_reason`).
pub type BusyProbe = fn() -> Option<&'static str>;

/// Whether the sandbox can hide here (`ci_runner::sandbox::hiding_available`).
pub type SandboxProbe = fn(&ci_runner::Containment, &Path) -> Result<(), String>;

/// #FEED-394: a sandbox that failed is probed again after this long, so a
/// host that was fixed (user namespaces allowed again) serves without a
/// daemon restart. A working one is never probed again.
pub const SANDBOX_REPROBE: Duration = Duration::from_secs(10 * 60);

/// #FEED-417: a hold for the sandbox lasts until a person fixes the host (a
/// warning); one for a busy machine ends by itself.
fn hold_level(sandbox: &Result<(), String>) -> log::Level {
    if sandbox.is_err() { log::Level::Warn } else { log::Level::Info }
}

/// #FEED-417: one line per reason the daemon's runners are held, present
/// only while one is. They live in the daemon's process, so `exponential
/// status` and `doctor` read this.
fn held_file(data_dir: &Path) -> PathBuf {
    data_dir.join("cli-actions-runner-held")
}

/// Writes [`held_file`]; no line = no file.
pub fn record_held(data_dir: &Path, lines: &[String]) -> std::io::Result<()> {
    let file = held_file(data_dir);
    if !lines.is_empty() {
        return std::fs::write(file, lines.join("\n"));
    }
    match std::fs::remove_file(file) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// What [`record_held`] left: `held: <why> · <repositories>` lines. Only a
/// running daemon's are true.
pub fn read_held(data_dir: &Path) -> Vec<String> {
    std::fs::read_to_string(held_file(data_dir)).unwrap_or_default().lines().map(str::to_string).collect()
}

/// The per-repository runners of this device.
pub struct Supervisor<H, D> {
    host: H,
    dist: D,
    root: PathBuf,
    served: BTreeMap<String, Served>,
    confinement: Confinement,
    busy: BusyProbe,
    sandbox_probe: SandboxProbe,
    /// The sandbox probe's verdict and when (`Err` = why it cannot hide
    /// here; re-probed after [`SANDBOX_REPROBE`]).
    sandbox: Option<(Result<(), String>, Instant)>,
    /// #FEED-417: the data directory whose [`held_file`] says what is held.
    held_dir: Option<PathBuf>,
    /// The lines [`held_file`] has now (`None` = never written).
    held_written: Option<Vec<String>>,
    /// What the last targets read said (logged on change only).
    last_read: Option<String>,
}

fn spawn_group(command: &mut Command) -> std::io::Result<Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn()
}

fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: signals the runner's own process group (spawned with process_group(0)).
    unsafe {
        libc::kill(-(child.id() as libc::pid_t), libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    #[cfg(unix)]
    // SAFETY: as above.
    unsafe {
        libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl<H: RunnerHost, D: RunnerDist> Supervisor<H, D> {
    pub fn new(host: H, dist: D, root: PathBuf) -> Self {
        Self { host, dist, root, served: BTreeMap::new(), confinement: Confinement::default(), busy: || None, sandbox_probe: ci_runner::sandbox::hiding_available, sandbox: None, held_dir: None, held_written: None, last_read: None }
    }

    /// #FEED-378: how its runners are confined.
    pub fn with_confinement(mut self, confinement: Confinement) -> Self {
        self.confinement = confinement;
        self
    }

    /// #FEED-380: what says the machine is busy (`pauseWhenBusy`).
    pub fn with_busy(mut self, busy: BusyProbe) -> Self {
        self.busy = busy;
        self
    }

    /// #FEED-417: where `exponential status` and `doctor` read what is held.
    pub fn with_held_dir(mut self, data_dir: PathBuf) -> Self {
        self.held_dir = Some(data_dir);
        self
    }

    /// Keeps [`held_file`] in step with the served runners (a failed write
    /// is tried again on the next tick).
    fn publish_held(&mut self) {
        let Some(data_dir) = &self.held_dir else { return };
        let mut by_reason: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for served in self.served.values() {
            if let Some(held) = &served.held {
                by_reason.entry(held).or_default().push(served.target.url.trim_start_matches("https://github.com/"));
            }
        }
        let lines: Vec<String> = by_reason
            .into_iter()
            .map(|(held, repositories)| format!("{} · {}", held.split_whitespace().collect::<Vec<_>>().join(" "), repositories.join(", ")))
            .collect();
        if self.held_written.as_ref() != Some(&lines) && record_held(data_dir, &lines).is_ok() {
            self.held_written = Some(lines);
        }
    }

    fn note_read(&mut self, note: String, warn: bool) {
        if self.last_read.as_deref() == Some(note.as_str()) {
            return;
        }
        if warn {
            log::warn!("actions runner: {note}");
        } else {
            log::info!("actions runner: {note}");
        }
        self.last_read = Some(note);
    }

    /// #FEED-394: how the sandbox is probed (tests only: a stand-in).
    #[cfg(test)]
    pub(crate) fn with_sandbox_probe(mut self, probe: SandboxProbe) -> Self {
        self.sandbox_probe = probe;
        self
    }

    /// The sandbox's verdict on this machine: probed once when it works,
    /// again every [`SANDBOX_REPROBE`] while it does not (#FEED-394: a
    /// verdict cached for the daemon's life held a fixed host's runner
    /// until a restart, and GitHub dropped the offline runner meanwhile).
    fn sandbox_ready(&mut self) -> Result<(), String> {
        if self.confinement.helper.is_none() {
            return if self.confinement.require { Err("no sandbox helper".to_string()) } else { Ok(()) };
        }
        let stale = match &self.sandbox {
            None => true,
            Some((Ok(()), _)) => false,
            Some((Err(_), at)) => at.elapsed() >= SANDBOX_REPROBE,
        };
        if stale {
            let probe = ci_runner::Containment { helper: self.confinement.helper.clone(), ..Default::default() };
            let _ = std::fs::create_dir_all(&self.root);
            let verdict = match (self.sandbox_probe)(&probe, &self.root) {
                Ok(()) => Ok(()),
                Err(err) if self.confinement.require => Err(err),
                Err(err) => {
                    log::warn!("actions runner: the sandbox is unavailable ({err}); jobs run unconfined");
                    Ok(())
                }
            };
            self.sandbox = Some((verdict, Instant::now()));
        }
        self.sandbox.as_ref().map(|(verdict, _)| verdict.clone()).unwrap_or(Ok(()))
    }

    /// The repositories with a live runner process.
    pub fn running(&self) -> Vec<String> {
        self.served.iter().filter(|(_, s)| s.child.is_some()).map(|(id, _)| id.clone()).collect()
    }

    /// One pass: read the targets (a failed read changes nothing), drop the
    /// ones that left, then (re)start what is due.
    pub fn reconcile(&mut self) {
        let targets = match self.host.targets() {
            Ok(targets) => targets,
            Err(err) => {
                self.note_read(format!("the repositories to serve are unreadable ({err}); keeping the current set"), true);
                return self.tick();
            }
        };
        let names: Vec<&str> = targets.iter().map(|t| t.url.trim_start_matches("https://github.com/")).collect();
        self.note_read(
            if names.is_empty() {
                "serving no repository (this device's CI runner is off, or no team repository has GitHub Actions on team devices on)".to_string()
            } else {
                format!("serving {}", names.join(", "))
            },
            false,
        );
        let wanted: BTreeMap<String, Target> = targets.into_iter().map(|t| (t.repository_id.clone(), t)).collect();
        let gone: Vec<String> = self.served.keys().filter(|id| !wanted.contains_key(*id)).cloned().collect();
        for id in gone {
            if let Some(served) = self.served.remove(&id) {
                self.deregister(served);
            }
        }
        // Directories of runners a previous daemon left behind (it died
        // before deregistering) and that are no longer wanted.
        if let Ok(entries) = std::fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let id = entry.file_name().to_string_lossy().into_owned();
                if id != "dist" && !wanted.contains_key(&id) && entry.path().join("config.sh").exists() {
                    let dir = entry.path();
                    self.remove_registration(&id, &dir);
                    let _ = std::fs::remove_dir_all(&dir);
                }
            }
        }
        for (id, target) in wanted {
            let dir = self.root.join(&id);
            let served = self.served.entry(id).or_insert_with(|| Served {
                target: target.clone(),
                dir,
                child: None,
                retry_at: None,
                backoff: BACKOFF_START,
                in_job: Arc::new(AtomicBool::new(false)),
                held: None,
            });
            served.target = target;
        }
        self.tick();
    }

    /// Restart every runner whose process ended (an ephemeral job finished)
    /// once its backoff has passed.
    pub fn tick(&mut self) {
        let now = Instant::now();
        let busy = (self.busy)();
        let sandbox = if self.served.is_empty() { Ok(()) } else { self.sandbox_ready() };
        let ids: Vec<String> = self.served.keys().cloned().collect();
        for id in ids {
            let served = self.served.get_mut(&id).unwrap();
            // #FEED-380: hold while a game runs: an idle runner stops
            // listening (a running job goes on), none registers anew.
            let hold = match (&sandbox, busy) {
                (Err(err), _) => Some(format!("held: the sandbox cannot confine jobs here ({err})")),
                (Ok(()), Some(reason)) if served.target.pause_when_busy => Some(format!("held: busy ({reason})")),
                _ => None,
            };
            if hold.is_some() && served.child.is_some() && !served.in_job.load(Ordering::Relaxed) {
                if let Some(child) = served.child.as_mut() {
                    kill_group(child);
                }
                served.child = None;
            }
            if let Some(child) = served.child.as_mut() {
                match child.try_wait() {
                    Ok(None) => continue,
                    Ok(Some(status)) => {
                        log::info!("actions runner {}: run.sh ended ({status})", served.target.name);
                        served.child = None;
                        served.in_job.store(false, Ordering::Relaxed);
                        if !status.success() {
                            served.retry_at = Some(now + served.backoff);
                            served.backoff = (served.backoff * 2).min(BACKOFF_CAP);
                        }
                    }
                    Err(_) => served.child = None,
                }
            }
            if let Some(hold) = hold {
                if served.held.as_ref() != Some(&hold) {
                    log::log!(hold_level(&sandbox), "actions runner {}: {hold}", served.target.name);
                    served.held = Some(hold);
                }
                continue;
            }
            if served.held.take().is_some() {
                log::info!("actions runner {}: no longer held", served.target.name);
            }
            if served.retry_at.is_some_and(|at| now < at) {
                continue;
            }
            let target = served.target.clone();
            let dir = served.dir.clone();
            let in_job = Arc::clone(&served.in_job);
            match self.start(&target, &dir, in_job) {
                Ok(child) => {
                    let served = self.served.get_mut(&id).unwrap();
                    served.child = Some(child);
                    served.retry_at = None;
                    served.backoff = BACKOFF_START;
                }
                Err(err) => {
                    log::warn!("actions runner {}: not registered: {err}", target.name);
                    let served = self.served.get_mut(&id).unwrap();
                    served.retry_at = Some(now + served.backoff);
                    served.backoff = (served.backoff * 2).min(BACKOFF_CAP);
                }
            }
        }
        self.publish_held();
    }

    /// The runner's own environment: [`KEPT_ENV`] (+ `LC_*`, + `DOCKER_HOST`
    /// with Docker), `HOME` = `<dir>/home`.
    fn runner_env(command: &mut Command, dir: &Path, docker: bool) {
        command.env_clear();
        for (key, value) in std::env::vars_os() {
            let name = key.to_string_lossy();
            if KEPT_ENV.contains(&name.as_ref()) || name.starts_with("LC_") || (docker && name == "DOCKER_HOST") {
                command.env(&key, value);
            }
        }
        command.env("HOME", dir.join("home"));
    }

    fn start(&self, target: &Target, dir: &Path, in_job: Arc<AtomicBool>) -> Result<Child, String> {
        if !dir.join("config.sh").exists() {
            self.dist.install(dir)?;
        }
        std::fs::create_dir_all(dir.join("home")).map_err(|e| format!("its home: {e}"))?;
        // A runner stopped mid-listen (the daemon restarted or updated, a
        // hold) leaves its local registration behind, and `config.sh` refuses
        // a configured directory ("already configured"), `--replace` or not:
        // the local files go, `--replace` takes the name over on GitHub.
        for file in LOCAL_REGISTRATION {
            let _ = std::fs::remove_file(dir.join(file));
        }
        let token = self.host.token(&target.repository_id, "registration")?;
        let labels = runner_labels(&target.labels).join(",");
        // The token rides the environment (`ACTIONS_RUNNER_INPUT_TOKEN`, which
        // the runner reads and clears), never argv: argv is world-readable in
        // the process list (the dogfood saw it in `ps`).
        let mut config = Command::new(dir.join("config.sh"));
        Self::runner_env(&mut config, dir, target.docker);
        config
            .current_dir(dir)
            .env(TOKEN_ENV, &token)
            .args(["--unattended", "--ephemeral", "--replace", "--disableupdate"])
            .args(["--url", &target.url, "--name", &target.name])
            .args(["--labels", &labels, "--work", "_work"])
            .stdin(Stdio::null());
        // #EXP-2820: the runner's code and its jobs' never carry the host's
        // privacy grants on macOS.
        terminal::disclaim::prepare(&mut config, terminal::disclaim::BaseEnv::Cleared).map_err(|e| format!("config.sh: {e}"))?;
        let out = config
            .output()
            .map_err(|e| format!("config.sh: {e}"))?;
        if !out.status.success() {
            let said = [&out.stderr, &out.stdout]
                .iter()
                .flat_map(|bytes| String::from_utf8_lossy(bytes).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect::<Vec<_>>())
                .last()
                .unwrap_or_default();
            return Err(format!("config.sh exited with {}: {said}", out.status));
        }
        let (hide_dirs, hide_files) = hidden_paths(&self.confinement, &self.root, target.docker);
        let containment = ci_runner::Containment {
            hide_dirs,
            hide_files,
            helper: self.confinement.helper.clone(),
            memory_max_mb: target.memory_max_mb,
        };
        let mut base = Command::new(dir.join("run.sh"));
        Self::runner_env(&mut base, dir, target.docker);
        base.current_dir(dir);
        let mut run = ci_runner::sandbox::contain(&base, &containment);
        run.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // `contain` rebuilt it over the inherited environment.
        terminal::disclaim::prepare(&mut run, terminal::disclaim::BaseEnv::Inherited).map_err(|e| format!("run.sh: {e}"))?;
        let mut child = spawn_group(&mut run).map_err(|e| format!("run.sh: {e}"))?;
        let confined = match (&containment.helper, containment.memory_max_mb) {
            (Some(_), Some(mb)) => format!("sandboxed, {mb} MB, docker {}", if target.docker { "allowed" } else { "hidden" }),
            (Some(_), None) => format!("sandboxed, docker {}", if target.docker { "allowed" } else { "hidden" }),
            (None, _) => "UNCONFINED: no sandbox on this OS, jobs see this user's files".to_string(),
        };
        log::info!("actions runner {}: registered on {} with labels {labels} ({confined}); waiting for a job", target.name, target.url);
        watch_output(&target.name, &mut child, in_job);
        Ok(child)
    }

    fn remove_registration(&self, repository_id: &str, dir: &Path) {
        if !dir.join(".runner").exists() {
            return;
        }
        match self.host.token(repository_id, "remove") {
            Ok(token) => {
                let _ = terminal::process::background_command(dir.join("config.sh"))
                    .current_dir(dir)
                    .env(TOKEN_ENV, &token)
                    .arg("remove")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            Err(err) => log::warn!("actions runner {repository_id}: no removal token ({err})"),
        }
    }

    fn deregister(&self, mut served: Served) {
        if let Some(child) = served.child.as_mut() {
            kill_group(child);
        }
        self.remove_registration(&served.target.repository_id, &served.dir);
        let _ = std::fs::remove_dir_all(&served.dir);
    }

    /// Stops every runner (the daemon exits); registrations stay (an
    /// ephemeral runner GitHub drops on its own, and the next daemon
    /// reconciles leftovers).
    pub fn stop(&mut self) {
        for served in self.served.values_mut() {
            if let Some(child) = served.child.as_mut() {
                kill_group(child);
            }
            served.child = None;
        }
    }
}

/// Logs the runner's own lines that matter (a job taken, a job's result),
/// and marks the served runner as in a job meanwhile.
fn watch_output(name: &str, child: &mut Child, in_job: Arc<AtomicBool>) {
    if let Some(stdout) = child.stdout.take() {
        let name = name.to_string();
        let _ = std::thread::Builder::new().name("exp-actions-out".into()).spawn(move || {
            for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
                let line = line.trim();
                if let Some(job) = line.split("Running job: ").nth(1) {
                    in_job.store(true, Ordering::Relaxed);
                    log::info!("actions runner {name}: claimed job {job}");
                } else if line.contains("completed with result") {
                    in_job.store(false, Ordering::Relaxed);
                    log::info!("actions runner {name}: {}", line.split(": ").skip(1).collect::<Vec<_>>().join(": "));
                } else if !line.is_empty() {
                    log::debug!("actions runner {name}: {line}");
                }
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let name = name.to_string();
        let _ = std::thread::Builder::new().name("exp-actions-err".into()).spawn(move || {
            for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    log::warn!("actions runner {name}: {}", line.trim());
                }
            }
        });
    }
}

/// The executable that re-enters as the sandbox: this one (after a
/// self-update `/proc/self/exe` reads `… (deleted)`; the new file at the same
/// path is the same program).
fn helper_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let text = exe.to_string_lossy();
    Some(text.strip_suffix(" (deleted)").map(PathBuf::from).unwrap_or(exe))
}

/// Where the runners live: under the user's cache directory, outside the
/// daemon's data (which the sandbox hides), one root per data directory.
fn runner_root(data_dir: &Path) -> PathBuf {
    let instance = data_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "exponential".into());
    let cache = dirs::cache_dir().or_else(|| dirs::home_dir().map(|h| h.join(".cache"))).unwrap_or_else(|| data_dir.to_path_buf());
    cache.join(format!("{instance}-actions-runner"))
}

/// The supervisor against the live server, on its own thread.
pub fn spawn(ctx: std::sync::Arc<crate::context::Ctx>) {
    struct Live(std::sync::Arc<crate::context::Ctx>, String);
    impl RunnerHost for Live {
        fn targets(&self) -> Result<Vec<Target>, String> {
            api::ci::actions_runners(&self.0.trpc, &self.1)
                .map(|ts| {
                    ts.into_iter()
                        .map(|t| Target {
                            repository_id: t.repository_id,
                            url: t.url,
                            labels: t.labels,
                            name: t.name,
                            memory_max_mb: t.memory_max_mb,
                            pause_when_busy: t.pause_when_busy,
                            docker: t.docker,
                        })
                        .collect()
                })
                .map_err(|e| e.to_string())
        }
        fn token(&self, repository_id: &str, kind: &str) -> Result<String, String> {
            api::ci::actions_runner_token(&self.0.trpc, &self.1, repository_id, kind).map_err(|e| e.to_string())
        }
    }
    // A previous daemon's holds are not this one's.
    let _ = record_held(&ctx.data_dir, &[]);
    if platform_asset().is_none() {
        return;
    }
    let root = runner_root(&ctx.data_dir);
    // Before #FEED-378 the runners lived inside the data directory (now
    // hidden from them): gone; `--replace` takes their names over.
    let legacy = ctx.data_dir.join("actions-runner");
    if legacy.is_dir() && legacy != root {
        let _ = std::fs::remove_dir_all(&legacy);
    }
    let dist = OfficialDist { cache: root.join("dist") };
    let linux = cfg!(target_os = "linux");
    let mut hide_dirs = vec![ctx.data_dir.clone()];
    hide_dirs.extend(std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(PathBuf::from));
    let confinement = Confinement {
        helper: if linux { helper_exe() } else { None },
        home: dirs::home_dir(),
        hide_dirs,
        docker_sockets: DOCKER_SOCKETS.iter().map(PathBuf::from).collect(),
        require: linux,
    };
    if !linux {
        log::warn!("actions runner: this OS has no sandbox: GitHub Actions jobs run as this user, with its files and network");
    }
    let device_id = ctx.device_id();
    let data_dir = ctx.data_dir.clone();
    let spawned = std::thread::Builder::new().name("exp-actions-runner".into()).spawn(move || {
        let mut supervisor =
            Supervisor::new(Live(ctx, device_id), dist, root).with_confinement(confinement).with_busy(ci_runner::busy::busy_reason).with_held_dir(data_dir);
        let mut last: Option<Instant> = None;
        loop {
            if last.is_none_or(|at| at.elapsed() >= RECONCILE_EVERY) {
                supervisor.reconcile();
                last = Some(Instant::now());
            } else {
                supervisor.tick();
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
    if let Err(err) = spawned {
        log::warn!("actions runner: could not start its thread: {err}");
    }
}

// #EXP-2753: the stub runner is shell scripts with Unix modes.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct FakeHost {
        targets: Rc<RefCell<Result<Vec<Target>, String>>>,
        tokens: Rc<RefCell<Vec<String>>>,
    }
    impl RunnerHost for FakeHost {
        fn targets(&self) -> Result<Vec<Target>, String> {
            self.targets.borrow().clone()
        }
        fn token(&self, repository_id: &str, kind: &str) -> Result<String, String> {
            self.tokens.borrow_mut().push(format!("{kind}:{repository_id}"));
            Ok(format!("tok-{kind}"))
        }
    }

    /// Writes an executable through a child `sh`. A write descriptor of this
    /// process could leak into another test's fork (open there until that
    /// child execs), and running the file meanwhile fails with ETXTBSY
    /// (#EXP-2948, #EXP-2949; as `cli`'s tests/arc.rs).
    fn write_by_child(path: &Path, text: &str) {
        let status = Command::new("/bin/sh").args(["-c", r#"printf '%s' "$1" > "$2" && chmod 755 "$2""#, "sh", text]).arg(path).status().unwrap();
        assert!(status.success(), "writing {}: {status}", path.display());
    }

    /// Stub scripts: config.sh logs its args and writes `.runner` (remove
    /// deletes it; like the real one it refuses a configured directory);
    /// run.sh logs its HOME and sleeps, or exits at once when asked.
    struct StubDist {
        log: PathBuf,
    }
    impl RunnerDist for StubDist {
        fn install(&self, dir: &Path) -> Result<(), String> {
            std::fs::create_dir_all(dir).unwrap();
            let log = self.log.display();
            let config = format!(
                "#!/bin/sh\necho \"config $* token=$ACTIONS_RUNNER_INPUT_TOKEN\" >> {log}\nif [ \"$1\" = remove ]; then rm -f .runner; exit 0; fi\nif [ -f .runner ]; then echo 'Cannot configure the runner because it is already configured.' >&2; exit 1; fi\ntouch .runner\n"
            );
            let run = format!("#!/bin/sh\necho \"run HOME=$HOME\" >> {log}\n[ -f exit-now ] && exit 0\nexec sleep 30\n");
            for (name, body) in [("config.sh", config), ("run.sh", run)] {
                write_by_child(&dir.join(name), &body);
            }
            Ok(())
        }
    }

    fn target(id: &str) -> Target {
        Target {
            repository_id: id.into(),
            url: format!("https://github.com/o/{id}"),
            // What a server before #FEED-380 sent: no `exp-actions-runner`.
            labels: vec!["self-hosted".into(), "linux".into(), "exp-linux".into()],
            name: format!("mint-{id}"),
            memory_max_mb: None,
            pause_when_busy: true,
            docker: false,
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("exp-actions-runner-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn fake(targets: Vec<Target>) -> (FakeHost, Rc<RefCell<Result<Vec<Target>, String>>>, Rc<RefCell<Vec<String>>>) {
        let targets = Rc::new(RefCell::new(Ok(targets)));
        let tokens = Rc::new(RefCell::new(vec![]));
        (FakeHost { targets: Rc::clone(&targets), tokens: Rc::clone(&tokens) }, targets, tokens)
    }

    #[cfg(unix)]
    #[test]
    fn registers_reruns_ephemerally_and_deregisters() {
        let root = scratch("cycle");
        let log = root.join("log.txt");
        let (host, targets, tokens) = fake(vec![target("r1")]);
        let mut sup = Supervisor::new(host, StubDist { log: log.clone() }, root.join("runners"));

        // Each ephemeral job ends cleanly (run.sh exits 0 at once here).
        std::fs::create_dir_all(root.join("runners/r1")).unwrap();
        StubDist { log: log.clone() }.install(&root.join("runners/r1")).unwrap();
        std::fs::write(root.join("runners/r1/exit-now"), "").unwrap();
        sup.reconcile();
        assert!(sup.served.contains_key("r1"));
        let text = std::fs::read_to_string(&log).unwrap();
        // #FEED-380: `exp-actions-runner` rides along whatever the server sent.
        assert!(text.contains(
            "config --unattended --ephemeral --replace --disableupdate --url https://github.com/o/r1 --name mint-r1 --labels self-hosted,exp-actions-runner,linux,exp-linux --work _work token=tok-registration"
        ), "{text}");
        // The job ended: the next tick registers afresh and runs again.
        std::thread::sleep(Duration::from_millis(300));
        // #FEED-378: the runner's HOME is its own, not the owner's.
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains(&format!("run HOME={}", root.join("runners/r1/home").display())), "{text}");
        sup.tick();
        assert_eq!(tokens.borrow().iter().filter(|t| t.starts_with("registration")).count(), 2);
        // A long job keeps running between ticks.
        std::fs::remove_file(root.join("runners/r1/exit-now")).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        sup.tick();
        sup.tick();
        assert_eq!(sup.running(), ["r1"]);

        // A failed targets read keeps the runner.
        *targets.borrow_mut() = Err("offline".into());
        sup.reconcile();
        assert!(sup.served.contains_key("r1"));

        // Switched off: deregistered with a removal token, directory gone.
        *targets.borrow_mut() = Ok(vec![]);
        sup.reconcile();
        assert!(sup.served.is_empty());
        assert!(tokens.borrow().contains(&"remove:r1".to_string()));
        assert!(std::fs::read_to_string(&log).unwrap().contains("config remove token=tok-remove"));
        assert!(!root.join("runners/r1").exists());
        sup.stop();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A daemon that stopped (an update, a restart) left `.runner` behind;
    /// the next one must register again instead of failing on it forever.
    #[cfg(unix)]
    #[test]
    fn a_leftover_registration_does_not_block_the_next_daemon() {
        let root = scratch("leftover");
        let log = root.join("log.txt");
        let (host, _, tokens) = fake(vec![target("r1")]);
        let dir = root.join("runners/r1");
        StubDist { log: log.clone() }.install(&dir).unwrap();
        std::fs::write(dir.join(".runner"), "{}").unwrap();
        std::fs::write(dir.join(".credentials"), "{}").unwrap();
        let mut sup = Supervisor::new(host, StubDist { log: log.clone() }, root.join("runners"));
        sup.reconcile();
        assert_eq!(sup.running(), ["r1"], "{}", std::fs::read_to_string(&log).unwrap_or_default());
        assert_eq!(tokens.borrow().as_slice(), ["registration:r1"]);
        sup.stop();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #FEED-380 `pauseWhenBusy`: no runner listens while a game runs; it
    /// registers once the game ended. A target without the setting ignores it.
    #[cfg(unix)]
    #[test]
    fn holds_while_busy_then_registers() {
        let root = scratch("busy");
        let log = root.join("log.txt");
        let (host, targets, tokens) = fake(vec![target("r1")]);
        let mut sup = Supervisor::new(host, StubDist { log: log.clone() }, root.join("runners")).with_busy(|| Some("a game is running")).with_held_dir(root.clone());
        sup.reconcile();
        assert!(sup.running().is_empty());
        assert!(tokens.borrow().is_empty());
        assert_eq!(sup.served["r1"].held.as_deref(), Some("held: busy (a game is running)"));
        assert_eq!(hold_level(&Ok(())), log::Level::Info);
        assert_eq!(read_held(&root), ["held: busy (a game is running) · o/r1"]);
        // Pause off: the game does not hold it.
        *targets.borrow_mut() = Ok(vec![Target { pause_when_busy: false, ..target("r1") }]);
        sup.reconcile();
        assert_eq!(sup.running(), ["r1"]);
        assert!(sup.served["r1"].held.is_none());
        assert!(read_held(&root).is_empty());
        // Pause on again while it listens idle: it stops listening.
        *targets.borrow_mut() = Ok(vec![target("r1")]);
        sup.reconcile();
        assert!(sup.running().is_empty());
        // The game ended.
        sup.busy = || None;
        sup.tick();
        assert_eq!(sup.running(), ["r1"]);
        sup.stop();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #FEED-378: a host that requires the sandbox and has none serves
    /// nothing (fail closed), and says why.
    #[cfg(unix)]
    #[test]
    fn no_sandbox_where_one_is_required_serves_nothing() {
        let root = scratch("nosandbox");
        let (host, targets, tokens) = fake(vec![target("r1"), target("r2")]);
        let confinement = Confinement { require: true, ..Default::default() };
        let mut sup = Supervisor::new(host, StubDist { log: root.join("log.txt") }, root.join("runners"))
            .with_confinement(confinement)
            .with_held_dir(root.clone());
        sup.reconcile();
        assert!(sup.running().is_empty());
        assert!(tokens.borrow().is_empty());
        assert!(sup.served["r1"].held.as_deref().is_some_and(|h| h.starts_with("held: the sandbox cannot confine jobs here")));
        // #FEED-417: a warning, and `exponential status` can read why.
        assert_eq!(hold_level(&sup.sandbox_ready()), log::Level::Warn);
        assert_eq!(read_held(&root), ["held: the sandbox cannot confine jobs here (no sandbox helper) · o/r1, o/r2"]);
        *targets.borrow_mut() = Ok(vec![]);
        sup.reconcile();
        assert!(read_held(&root).is_empty(), "nothing served, nothing held");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #FEED-394: a failed sandbox probe is not final: once the host is
    /// fixed, the next probe after [`SANDBOX_REPROBE`] lets the runner
    /// register without a daemon restart. Until then it stays held.
    #[cfg(unix)]
    #[test]
    fn a_sandbox_that_starts_working_is_seen_without_a_restart() {
        use std::sync::atomic::AtomicUsize;
        static PROBES: AtomicUsize = AtomicUsize::new(0);
        static WORKS: AtomicBool = AtomicBool::new(false);
        fn probe(_: &ci_runner::Containment, _: &Path) -> Result<(), String> {
            PROBES.fetch_add(1, Ordering::SeqCst);
            if WORKS.load(Ordering::SeqCst) { Ok(()) } else { Err("user namespaces are off".to_string()) }
        }
        let root = scratch("reprobe");
        let (host, _, tokens) = fake(vec![target("r1")]);
        let confinement = Confinement { require: true, helper: Some(PathBuf::from("/bin/true")), ..Default::default() };
        let mut sup = Supervisor::new(host, StubDist { log: root.join("log.txt") }, root.join("runners"))
            .with_confinement(confinement)
            .with_sandbox_probe(probe);
        sup.reconcile();
        assert!(tokens.borrow().is_empty());
        assert!(sup.served["r1"].held.as_deref().is_some_and(|h| h.contains("user namespaces are off")));
        // Fixed on the host; within the re-probe window the verdict stands.
        WORKS.store(true, Ordering::SeqCst);
        sup.tick();
        assert_eq!(PROBES.load(Ordering::SeqCst), 1);
        assert!(tokens.borrow().is_empty());
        // The window passed: probed again, no longer held, registered.
        if let Some((_, at)) = sup.sandbox.as_mut() {
            *at = at.checked_sub(SANDBOX_REPROBE).expect("the clock runs longer than the window");
        }
        sup.tick();
        assert_eq!(PROBES.load(Ordering::SeqCst), 2);
        assert!(sup.served["r1"].held.is_none());
        assert_eq!(tokens.borrow().as_slice(), ["registration:r1"]);
        // A working sandbox is never probed again.
        sup.tick();
        assert_eq!(PROBES.load(Ordering::SeqCst), 2);
        sup.stop();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #FEED-378: the owner's home reads empty but for the way down to the
    /// runner root; the data dir and the Docker socket are hidden (Docker
    /// only until opted in).
    #[test]
    fn hidden_paths_leave_only_the_runner_root() {
        let base = scratch("hide");
        let home = base.join("home");
        for dir in [".claude", ".ssh", "code", ".cache/other", ".cache/exponential-actions-runner/r1"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        std::fs::write(home.join(".claude.json"), "{}").unwrap();
        std::fs::write(home.join(".cache/stray"), "").unwrap();
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let sock = base.join("docker.sock");
        std::fs::write(&sock, "").unwrap();
        let confinement = Confinement {
            helper: None,
            home: Some(home.clone()),
            hide_dirs: vec![data.clone(), base.join("missing")],
            docker_sockets: vec![sock.clone(), base.join("no.sock")],
            require: true,
        };
        let root = home.join(".cache/exponential-actions-runner");
        let (dirs, files) = hidden_paths(&confinement, &root, false);
        let mut want_dirs = vec![home.join(".cache/other"), home.join(".claude"), home.join(".ssh"), home.join("code"), data.clone()];
        want_dirs.sort();
        assert_eq!(dirs, want_dirs);
        let mut want_files = vec![home.join(".cache/stray"), home.join(".claude.json"), sock.clone()];
        want_files.sort();
        assert_eq!(files, want_files);
        let (_, with_docker) = hidden_paths(&confinement, &root, true);
        assert!(!with_docker.contains(&sock));
        // A root outside the home: all of the home goes.
        let (dirs, _) = hidden_paths(&confinement, &base.join("elsewhere"), false);
        assert!(dirs.contains(&home.join(".cache")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn labels_lead_with_self_hosted_and_exp_actions_runner() {
        assert_eq!(runner_labels(&["linux".into()]), ["self-hosted", "exp-actions-runner", "linux"]);
        assert_eq!(
            runner_labels(&["self-hosted".into(), "exp-actions-runner".into(), "gpu".into()]),
            ["self-hosted", "exp-actions-runner", "gpu"]
        );
    }

    #[test]
    fn this_machine_has_a_pinned_asset() {
        if cfg!(any(target_os = "linux", target_os = "macos")) && cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
            assert!(platform_asset().is_some());
        }
    }
}
