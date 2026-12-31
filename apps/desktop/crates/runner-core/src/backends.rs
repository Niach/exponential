//! #EXP-2751 (phase 3 of the generic runner, #EXP-2748): several backends on
//! one machine.
//!
//! # The model
//!
//! One machine runs ONE host (`exponential daemon`, `arcd`): it owns the
//! machine's files (the pidfile, self-update, the disk and worktree sweeps,
//! the agent CLI logins, the repos) and the backend registry,
//! `<data>/backends.json` ([`Registry`]). Each registered backend ([`Entry`])
//! runs as its own **worker process** (`<binary> daemon --backend <id>`)
//! with its own data dir `<data>/backends/<id>/` ([`backend_dir`]), its own
//! identity, token store, eNet node (whose peer set is that backend's
//! install registry) and agent-account policy ([`AgentPolicy`]). Process
//! isolation is the point: two backends never share a server-registered
//! identity, sealing state or any of the process-wide statics of the crates
//! below the host. With ONE backend the host runs that backend's worker in
//! its own process ([`WorkerMode::Sole`]), exactly as a single-account
//! daemon always did.
//!
//! # Data dirs
//!
//! A backend's worker runs with its data dir as THE data dir of its process
//! (`EXP_DATA_DIR`), so everything it keeps (its device id, synced store,
//! run records, journals, claim locks, scratch dirs, logs) is its own and
//! every sweep it runs sees only its own. What stays machine-wide is linked
//! or seeded by the kind ([`Kind::run`]): the agent CLI logins, the repos
//! and their worktrees (outside the data dir), the settings it starts from.
//! The ROOT backend ([`Entry::root`]) is the install the registry was made
//! from: its data stays at the top of the machine data dir where it always
//! was, so adding a second backend moves nothing and loses nothing.
//!
//! # Plugging in a backend kind
//!
//! A kind (`exponential`, `arc`, `mcp`) is one value implementing [`Kind`],
//! handed to the host by the binary that links it (the `exponential` CLI
//! links Exponential today; ARC joins it there, #EXP-2807). Nothing else
//! here changes for a new kind. The contract, in the order the host calls it:
//!
//! 1. **`backends add <kind> [flags]`** → [`Kind::configure`] turns the
//!    kind's own flags into the entry's `config` (an opaque JSON object the
//!    host stores and hands back; credentials stay in the kind's own store,
//!    never in `backends.json`). [`Kind::same`] refuses a second entry for
//!    the same backend (the same account, the same paired ARC).
//! 2. **The host starts** → for every entry it runs [`Kind::run`] with a
//!    [`Worker`]: in its own process when the entry is the only one
//!    ([`WorkerMode::Sole`]), else in a child process it spawned
//!    ([`WorkerMode::Managed`]). Before `run`, the host has entered the
//!    process into the backend's [`Scope`] (so [`local_key`] namespaces this
//!    process's session keys and [`AgentPolicy`] filters its agent logins)
//!    and created [`Worker::dir`].
//! 3. **`run` blocks** for the worker's life: register, beat, take work, run
//!    it, write back, through the runner core's [`crate::Backend`] facets.
//!    It returns when [`Worker::stop_requested`] turns true (the host's stop,
//!    or a SIGINT/SIGTERM the kind's loop also watches), with an exit status:
//!    [`EXIT_OK`] = stopped, [`EXIT_RESTART`] = start me again now (a new
//!    sign-in, a changed registry). Any other status (or a crash) is
//!    restarted by a managed host with a back-off.
//! 4. **`backends remove <id>`** → [`Kind::removed`] after the entry is gone
//!    from the registry and its worker stopped (revoke the device, forget
//!    the identity; the kind decides what is the backend's to delete).
//!
//! A worker writes ONLY under [`Worker::dir`] and its kind's own store, plus
//! the machine-wide stores every host shares (the agent logins, the repos
//! and their worktrees, the run registry, the journals and claim locks,
//! whose session keys [`local_key`] namespaces).
//!
//! # Session keys
//!
//! A session's key on this machine is `<backend>:<id>` ([`scoped_id`]): in
//! the publisher rooms, the journals and the claim locks. The PRIMARY
//! backend (the [`Entry::root`] one, the install a single-account machine
//! always had) keeps its bare ids, so every id written before #EXP-2751 still reads
//! as its own; [`split_scoped`] reads a bare id as the primary's. On disk the
//! `:` is written `~` ([`file_key`]), a name every filesystem takes.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

/// The registry file under the machine data dir.
pub const REGISTRY_FILE: &str = "backends.json";
/// The per-backend data dirs under the machine data dir.
pub const BACKENDS_DIR: &str = "backends";
/// A worker's own pidfile, in its [`backend_dir`].
pub const WORKER_PIDFILE: &str = "worker.pid";
/// #EXP-3019: a managed worker's sign of life, in its backend's dir: a file
/// whose mtime its MAIN thread renews ([`Worker::alive`]). The host makes it.
pub const WORKER_ALIVE: &str = "worker.alive";
/// How often a sign is written at most.
const ALIVE_EVERY: Duration = Duration::from_secs(5);
/// The separator of a scoped session key (`<backend>:<id>`).
pub const SCOPE_SEPARATOR: char = ':';
/// [`SCOPE_SEPARATOR`] in a file name.
pub const FILE_SEPARATOR: char = '~';

/// A worker stopped because it was asked to.
pub const EXIT_OK: u8 = 0;
/// A worker asks its host to start it again at once.
pub const EXIT_RESTART: u8 = 75;

/// A backend id: 1–32 of `a-z 0-9 -`, starting with a letter or digit (a
/// path segment and a session key prefix on every platform).
pub fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && id.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A free id from `wanted` (lowercased, invalid characters as `-`, cut to
/// fit), suffixed `-2`, `-3`, … while `taken`.
pub fn free_id(wanted: &str, taken: &[&str]) -> String {
    let mut base: String = wanted
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' })
        .collect();
    base = base.trim_matches('-').to_string();
    while base.contains("--") {
        base = base.replace("--", "-");
    }
    base.truncate(28);
    let base = base.trim_end_matches('-').to_string();
    let base = if base.is_empty() { "backend".to_string() } else { base };
    if !taken.contains(&base.as_str()) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken.contains(&id.as_str())).unwrap_or(base)
}

/// The machine's backend registry file.
pub fn registry_path(data_dir: &Path) -> PathBuf {
    data_dir.join(REGISTRY_FILE)
}

/// A backend's own data dir (`<data>/backends/<id>/`).
pub fn backend_dir(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join(BACKENDS_DIR).join(id)
}

/// Which agent CLI logins a backend's sessions may run on. An agent CLI
/// that is not named may use any login of this machine (the default, and
/// what every install had before #EXP-2751); a named one only the listed
/// logins (a profile id, or the login's email), so a work backend never
/// spends a private login's quota.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPolicy {
    /// Agent CLI (`claude`, `codex`) → the logins it may use.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub logins: BTreeMap<String, Vec<String>>,
}

impl AgentPolicy {
    /// Whether no agent CLI is restricted.
    pub fn is_open(&self) -> bool {
        self.logins.is_empty()
    }

    /// The logins `agent` is restricted to; `None` = any.
    pub fn restricted(&self, agent: &str) -> Option<&[String]> {
        self.logins.get(agent).map(Vec::as_slice)
    }

    /// Whether `agent`'s login `profile` (with its `email`, when known) may
    /// run this backend's sessions.
    pub fn allows(&self, agent: &str, profile: &str, email: Option<&str>) -> bool {
        match self.restricted(agent) {
            None => true,
            Some(allowed) => allowed.iter().any(|login| {
                login == profile || email.is_some_and(|email| login.eq_ignore_ascii_case(email))
            }),
        }
    }

    /// `claude=work,me@x.at` → claude restricted to those two. Several
    /// `agent=…` specs merge.
    pub fn parse_spec(&mut self, spec: &str) -> Result<(), String> {
        let (agent, logins) = spec
            .split_once('=')
            .ok_or_else(|| format!("`{spec}`: expected <agent>=<login>[,<login>…]"))?;
        let agent = agent.trim();
        if agent.is_empty() {
            return Err(format!("`{spec}`: no agent CLI named"));
        }
        let entry = self.logins.entry(agent.to_string()).or_default();
        for login in logins.split(',').map(str::trim).filter(|login| !login.is_empty()) {
            if !entry.iter().any(|known| known == login) {
                entry.push(login.to_string());
            }
        }
        Ok(())
    }

    /// One line for `backends list` (`any` when open).
    pub fn summary(&self) -> String {
        if self.is_open() {
            return "any".to_string();
        }
        self.logins
            .iter()
            .map(|(agent, logins)| {
                if logins.is_empty() {
                    format!("{agent}=none")
                } else {
                    format!("{agent}={}", logins.join(","))
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// One registered backend.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// [`valid_id`]; its data dir, its worker's `--backend` and its session
    /// keys' prefix.
    pub id: String,
    /// The [`Kind::name`] that runs it.
    pub kind: String,
    /// The kind's own settings ([`Kind::configure`]); never a secret.
    #[serde(default)]
    pub config: serde_json::Value,
    #[serde(default, skip_serializing_if = "AgentPolicy::is_open")]
    pub agents: AgentPolicy,
    /// When it was added (RFC 3339), for `backends list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<String>,
    /// The install the registry was made from: its data stays at the top of
    /// the machine data dir (never in [`backend_dir`]) and its session keys
    /// stay bare. At most one entry; never moves to another.
    #[serde(default, skip_serializing_if = "is_false")]
    pub root: bool,
    /// #AOS-1: the root the host adopted from the machine's sign-in (not
    /// added by hand): only it follows the sign-in ([`Kind::follow`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub adopted: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Entry {
    /// A string field of [`Self::config`].
    pub fn config_str(&self, key: &str) -> Option<&str> {
        self.config.get(key).and_then(serde_json::Value::as_str)
    }
}

/// `<data>/backends.json`: the machine's backends, the primary first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub backends: Vec<Entry>,
}

impl Registry {
    /// The registry on disk; `None` = no file (an install from before
    /// #EXP-2751, or nothing added yet). An unreadable file is an error, so
    /// a host never runs a backend set it misread.
    pub fn load(data_dir: &Path) -> Result<Option<Self>, String> {
        let path = registry_path(data_dir);
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|err| format!("{} is not a backend registry: {err}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("read {}: {err}", path.display())),
        }
    }

    /// Written whole (a temp file renamed over it): a reader sees the old
    /// set or the new one.
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let path = registry_path(data_dir);
        let text = serde_json::to_string_pretty(self).map_err(|err| err.to_string())?;
        std::fs::create_dir_all(data_dir).map_err(|err| format!("create {}: {err}", data_dir.display()))?;
        let temp = data_dir.join(format!(".{REGISTRY_FILE}.{}.tmp", std::process::id()));
        std::fs::write(&temp, text).map_err(|err| format!("write {}: {err}", temp.display()))?;
        std::fs::rename(&temp, &path).map_err(|err| {
            let _ = std::fs::remove_file(&temp);
            format!("write {}: {err}", path.display())
        })
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.backends.iter().find(|entry| entry.id == id)
    }

    /// The primary backend: the [`Entry::root`] one (its data at the top of
    /// the data dir, its session keys bare).
    pub fn primary(&self) -> Option<&Entry> {
        self.backends.iter().find(|entry| entry.root)
    }

    /// The data dir of `entry`'s worker: the machine's for the root
    /// backend, else its [`backend_dir`].
    pub fn data_dir_of(entry: &Entry, data_dir: &Path) -> PathBuf {
        if entry.root {
            data_dir.to_path_buf()
        } else {
            backend_dir(data_dir, &entry.id)
        }
    }

    pub fn is_primary(&self, id: &str) -> bool {
        self.primary().is_some_and(|entry| entry.id == id)
    }

    pub fn ids(&self) -> Vec<&str> {
        self.backends.iter().map(|entry| entry.id.as_str()).collect()
    }

    /// Adds `entry` (a valid, free id).
    pub fn add(&mut self, entry: Entry) -> Result<(), String> {
        if !valid_id(&entry.id) {
            return Err(format!("`{}` is not a backend id (1–32 of a-z, 0-9 and -)", entry.id));
        }
        if self.get(&entry.id).is_some() {
            return Err(format!("a backend `{}` is already registered", entry.id));
        }
        if entry.root && self.primary().is_some() {
            return Err("the registry already has its root backend".to_string());
        }
        self.backends.push(entry);
        Ok(())
    }

    /// Removes `id`; the removed entry.
    pub fn remove(&mut self, id: &str) -> Option<Entry> {
        let at = self.backends.iter().position(|entry| entry.id == id)?;
        Some(self.backends.remove(at))
    }
}

/// `<backend>:<id>`; a bare `id` for the primary (`backend = None`).
pub fn scoped_id(backend: Option<&str>, id: &str) -> String {
    match backend {
        Some(backend) => format!("{backend}{SCOPE_SEPARATOR}{id}"),
        None => id.to_string(),
    }
}

/// A key's backend and id: `None` = the primary's (a bare id, every key
/// written before #EXP-2751). Accepts the file form ([`file_key`]) too.
pub fn split_scoped(key: &str) -> (Option<&str>, &str) {
    for separator in [SCOPE_SEPARATOR, FILE_SEPARATOR] {
        if let Some((backend, id)) = key.split_once(separator) {
            if valid_id(backend) && !id.is_empty() {
                return (Some(backend), id);
            }
        }
    }
    (None, key)
}

/// A key as a file name: the separator as [`FILE_SEPARATOR`].
pub fn file_key(key: &str) -> Cow<'_, str> {
    if key.contains(SCOPE_SEPARATOR) {
        Cow::Owned(key.replace(SCOPE_SEPARATOR, &FILE_SEPARATOR.to_string()))
    } else {
        Cow::Borrowed(key)
    }
}

/// The backend this process works for ([`enter`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub id: String,
    pub kind: String,
    /// The [`Entry::root`] one: its keys stay bare.
    pub primary: bool,
    pub agents: AgentPolicy,
    /// Its data dir ([`Registry::data_dir_of`]).
    pub dir: PathBuf,
    /// The machine data dir (the registry's, the shared stores').
    pub machine_dir: PathBuf,
}

static SCOPE: OnceLock<Scope> = OnceLock::new();

/// Makes this process `scope`'s worker (once; a second call is refused):
/// from here [`local_key`] namespaces its session keys and [`current`]
/// names its agent-login policy. A process that never enters a scope (the
/// desktop app, a one-shot command, a single-account daemon from before
/// #EXP-2751) is the primary's with an open policy.
pub fn enter(scope: Scope) -> Result<(), Scope> {
    SCOPE.set(scope)
}

/// The backend this process works for; `None` = not a worker of a
/// registered backend (the primary's rules apply).
pub fn current() -> Option<&'static Scope> {
    SCOPE.get()
}

/// The machine data dir behind `data_dir`: the worker's machine dir when
/// `data_dir` is its backend's, else `data_dir` itself (for the stores a
/// backend must share with every other host of the machine, like the agent
/// logins' refresh claims).
pub fn machine_dir(data_dir: &Path) -> PathBuf {
    match current() {
        Some(scope) if scope.dir == data_dir => scope.machine_dir.clone(),
        _ => data_dir.to_path_buf(),
    }
}

/// This process's agent-login policy (open outside a worker).
pub fn agent_policy() -> Cow<'static, AgentPolicy> {
    match current() {
        Some(scope) => Cow::Borrowed(&scope.agents),
        None => Cow::Owned(AgentPolicy::default()),
    }
}

/// `session_id` as this process's machine-wide key: bare for the primary
/// (and outside a worker), `<backend>:<id>` for every other backend.
pub fn local_key(session_id: &str) -> Cow<'_, str> {
    local_key_in(current(), session_id)
}

/// [`local_key`] under `scope`.
pub fn local_key_in<'a>(scope: Option<&Scope>, session_id: &'a str) -> Cow<'a, str> {
    match scope.filter(|scope| !scope.primary) {
        Some(scope) => Cow::Owned(scoped_id(Some(&scope.id), session_id)),
        None => Cow::Borrowed(session_id),
    }
}

/// [`local_key`] as a file name ([`file_key`]).
pub fn local_file_key(session_id: &str) -> String {
    file_key(&local_key(session_id)).into_owned()
}

/// The file keys a READ tries for `session_id`, this process's own first: a
/// session journaled while its backend was the primary (bare) still reads
/// once another backend is, and the other way round.
pub fn read_file_keys(session_id: &str) -> Vec<String> {
    read_file_keys_in(current(), session_id)
}

/// [`read_file_keys`] under `scope`.
pub fn read_file_keys_in(scope: Option<&Scope>, session_id: &str) -> Vec<String> {
    let Some(scope) = scope else {
        return vec![session_id.to_string()];
    };
    let scoped = file_key(&scoped_id(Some(&scope.id), session_id)).into_owned();
    if scope.primary {
        vec![session_id.to_string(), scoped]
    } else {
        vec![scoped, session_id.to_string()]
    }
}

/// The path of `session_id`'s file `<key><suffix>` in `dir`: the first of
/// [`read_file_keys`] that exists, else this process's own key (where a
/// new file goes).
pub fn session_file(dir: &Path, session_id: &str, suffix: &str) -> PathBuf {
    let keys = read_file_keys(session_id);
    keys.iter()
        .map(|key| dir.join(format!("{key}{suffix}")))
        .find(|path| path.exists())
        .unwrap_or_else(|| dir.join(format!("{}{suffix}", keys[0])))
}

/// How a worker runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerMode {
    /// The machine's only backend, in the host's own process: it owns the
    /// machine (the pidfile, self-update, the sweeps), as a single-account
    /// daemon always did.
    Sole,
    /// One of several, a child process of the host: the host owns the
    /// machine; the worker owns only its backend.
    Managed,
}

/// What a [`Kind::run`] gets.
#[derive(Clone, Debug)]
pub struct Worker {
    pub entry: Entry,
    pub mode: WorkerMode,
    /// The machine data dir (the registry, the shared stores).
    pub data_dir: PathBuf,
    /// The backend's data dir ([`Registry::data_dir_of`]; the process's
    /// `EXP_DATA_DIR` for every backend but the root one).
    pub dir: PathBuf,
    /// The device label the host was started with (`--label`).
    pub label: Option<String>,
    /// The kinds the host runs (what its layout is read under).
    pub kinds: Kinds,
    stop: Arc<AtomicBool>,
    signed: Arc<Mutex<Option<Instant>>>,
}

/// Signs for a worker while it lasts ([`Worker::busy`]).
#[derive(Debug)]
pub struct Busy {
    _over: std::sync::mpsc::Sender<()>,
}

impl Worker {
    pub fn new(entry: Entry, mode: WorkerMode, data_dir: PathBuf, label: Option<String>) -> Self {
        let dir = Registry::data_dir_of(&entry, &data_dir);
        Self { entry, mode, data_dir, dir, label, kinds: Kinds::default(), stop: Arc::new(AtomicBool::new(false)), signed: Arc::default() }
    }

    /// The kinds its host runs.
    pub fn with_kinds(mut self, kinds: Kinds) -> Self {
        self.kinds = kinds;
        self
    }

    /// The host asks the worker to stop (its loop returns [`EXIT_OK`]).
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Asked by the worker's loop every round, which is also its sign of
    /// life ([`Self::alive`]).
    pub fn stop_requested(&self) -> bool {
        self.alive();
        self.stop.load(Ordering::SeqCst)
    }

    /// #EXP-3019: the worker's main thread got this far. A managed worker
    /// without a sign for ten minutes is taken as hung and started again
    /// by its host, so a start-up signs between its steps. Cheap.
    pub fn alive(&self) {
        if self.mode != WorkerMode::Managed {
            return;
        }
        let mut signed = self.signed.lock().unwrap_or_else(|e| e.into_inner());
        if signed.is_none_or(|at| at.elapsed() >= ALIVE_EVERY) && sign(&self.alive_file()) {
            *signed = Some(Instant::now());
        }
    }

    /// Signs on a thread while one known long step runs (a download), at
    /// most for `longest`: until the returned guard goes.
    pub fn busy(&self, longest: Duration) -> Busy {
        let (over, ended) = std::sync::mpsc::channel();
        let (worker, until) = (self.clone(), Instant::now() + longest);
        let _ = std::thread::Builder::new().name("exp-worker-busy".to_string()).spawn(move || {
            while Instant::now() < until && ended.recv_timeout(ALIVE_EVERY) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                worker.alive();
            }
        });
        Busy { _over: over }
    }

    fn alive_file(&self) -> PathBuf {
        backend_dir(&self.data_dir, &self.entry.id).join(WORKER_ALIVE)
    }

    /// Where this worker's pid is kept: the machine pidfile when it owns the
    /// machine ([`WorkerMode::Sole`]), else [`WORKER_PIDFILE`] in its
    /// [`backend_dir`] (the root backend's too: the machine pidfile is the
    /// host's then).
    pub fn pidfile(&self) -> PathBuf {
        match self.mode {
            WorkerMode::Sole => crate::host::pidfile(&self.data_dir),
            WorkerMode::Managed => backend_dir(&self.data_dir, &self.entry.id).join(WORKER_PIDFILE),
        }
    }

    /// The [`Scope`] the host enters before [`Kind::run`].
    pub fn scope(&self) -> Scope {
        Scope {
            id: self.entry.id.clone(),
            kind: self.entry.kind.clone(),
            primary: self.entry.root,
            agents: self.entry.agents.clone(),
            dir: self.dir.clone(),
            machine_dir: self.data_dir.clone(),
        }
    }
}

/// Renews (or makes) the sign of life at `path`. Only its time changes, so a
/// full disk is no silence.
pub fn sign(path: &Path) -> bool {
    let file = std::fs::OpenOptions::new().append(true).create(true).open(path);
    file.and_then(|file| file.set_modified(SystemTime::now())).is_ok()
}

/// A backend kind: how its backends are added, described, run and removed.
/// See the module docs for the order the host calls these in.
///
/// `run` is called in the worker's process, with [`Worker::dir`] as the
/// process's data dir (the root backend: the machine's). It seeds what the
/// backend shares with the machine before anything reads it (the Exponential
/// kind links `agents/` and `codex/` to the machine's and seeds its settings
/// from the machine's), then runs its loop. It writes its pid to
/// [`Worker::pidfile`] and removes it on the way out.
pub trait Kind: Send + Sync {
    /// The kind's name in `backends.json` and on the command line.
    fn name(&self) -> &'static str;
    /// The `backends add <kind>` flags, for the help text.
    fn usage(&self) -> &'static str;
    /// The entry's `config` from `backends add <kind> <args>` (the kind's
    /// own flags; the host already took `--id` and `--agents`). `Err` =
    /// the message the CLI prints.
    fn configure(&self, data_dir: &Path, args: &[String]) -> Result<serde_json::Value, String>;
    /// A suggested id for a configured backend (`free_id` makes it unique).
    fn suggest_id(&self, config: &serde_json::Value) -> String;
    /// Whether two entries of this kind are the same backend (one may be
    /// registered once).
    fn same(&self, a: &serde_json::Value, b: &serde_json::Value) -> bool {
        a == b
    }
    /// `backends add` configured a backend [`Self::same`] as `old` again
    /// (#ARC-72: the same phone paired the same computer again, and the
    /// phone holds the new pairing now). `true` = `new` takes `old`'s place
    /// under its id; the kind has carried over to `new` what it keeps. The
    /// default refuses (`false`): the backend is registered once.
    fn configured_again(&self, _data_dir: &Path, _old: &Entry, _new: &Entry) -> bool {
        false
    }
    /// Whether a backend of this kind may be the machine's root
    /// ([`Entry::root`]: its data at the top of the machine data dir, its
    /// session keys bare). Only the kind whose data was there before there
    /// were backends says yes (Exponential); every other kind's worker runs
    /// in its own [`backend_dir`], also as the machine's first backend.
    fn may_be_root(&self) -> bool {
        false
    }
    /// #AOS-1: a kind EVERY machine runs, with no registry entry (the
    /// `local` kind: the computer's own agents, no login). The host adds its
    /// entry ([`implicit_entry`]) to whatever the registry lists.
    fn implicit(&self) -> bool {
        false
    }
    /// #AOS-1: a machine with NO registry file (an install from before
    /// #EXP-2751, or one nothing was added to yet) that already holds this
    /// kind's backend outside the registry (an Exponential account signed in
    /// on the machine): the root entry to register for it, which the host
    /// then saves. Cheap (local files only). The default adopts nothing.
    fn adopt(&self, _data_dir: &Path) -> Option<Entry> {
        None
    }
    /// #AOS-1: the root `entry` this kind adopted, kept in step with what
    /// the machine is signed in to: its new entry (same id and policy) when
    /// that changed (its account signed out, another signed in), else
    /// `None`. Cheap (local files only). The default never moves.
    fn follow(&self, _entry: &Entry, _data_dir: &Path) -> Option<Entry> {
        None
    }
    /// Whether this kind's worker keeps the machine's runner up to date (it
    /// waits for its own turns to end first). With no such backend the host
    /// checks for updates itself.
    fn updates_runner(&self) -> bool {
        false
    }
    /// One line for `backends list`: who and where (never a secret).
    fn describe(&self, entry: &Entry) -> String;
    /// The worker: blocks until [`Worker::stop_requested`] (or the process's
    /// own stop signal), then returns its exit status ([`EXIT_OK`],
    /// [`EXIT_RESTART`], or any other for a failure). `Err` = it could not
    /// start (the CLI prints it; a managed host retries with a back-off).
    fn run(&self, worker: Worker) -> Result<u8, String>;
    /// Every few seconds while a managed host runs `entry`'s worker, in the
    /// HOST's process: keep the backend's own store in step with the
    /// machine's (the Exponential kind mirrors the account's sign-in from the
    /// machine's account store into the backend's). Cheap; never blocks on
    /// the network. The default does nothing.
    fn tick(&self, _entry: &Entry, _data_dir: &Path) {}
    /// After `backends remove`: the entry is out of the registry and its
    /// worker stopped. Best effort; the default keeps everything.
    fn removed(&self, _entry: &Entry, _data_dir: &Path) {}
}

/// The entry of an [`Kind::implicit`] kind: its name as its id, never the
/// root (its data in its own [`backend_dir`]).
pub fn implicit_entry(kind: &dyn Kind) -> Entry {
    Entry {
        id: kind.name().to_string(),
        kind: kind.name().to_string(),
        config: serde_json::Value::Object(Default::default()),
        agents: AgentPolicy::default(),
        added_at: None,
        root: false,
        adopted: false,
    }
}

/// The kinds a binary links, by name.
#[derive(Clone, Default)]
pub struct Kinds(Vec<Arc<dyn Kind>>);

impl std::fmt::Debug for Kinds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.names()).finish()
    }
}

impl Kinds {
    pub fn new(kinds: Vec<Arc<dyn Kind>>) -> Self {
        Self(kinds)
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Kind>> {
        self.0.iter().find(|kind| kind.name() == name)
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.0.iter().map(|kind| kind.name()).collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Kind>> {
        self.0.iter()
    }

    /// What a machine hosts: `registry`'s backends plus the implicit kinds'
    /// entries ([`Kind::implicit`]) the registry does not name.
    pub fn hosted(&self, registry: &Registry) -> Registry {
        let mut hosted = registry.clone();
        for kind in self.iter().filter(|kind| kind.implicit()) {
            // #AOS-1: an implicit kind's id is reserved: an entry of another
            // kind under it (a hand-edited file) is refused, never hiding it.
            hosted.backends.retain(|entry| {
                let clash = entry.id == kind.name() && entry.kind != kind.name();
                if clash {
                    log_warn(&format!("backend `{}`: the id is reserved for the {} kind; skipped", entry.id, kind.name()));
                }
                !clash
            });
            if hosted.get(kind.name()).is_none() {
                hosted.backends.push(implicit_entry(kind.as_ref()));
            }
        }
        hosted
    }
}

/// Seeds a backend's data dir from the machine's: each of `names` that
/// exists in `data_dir` and not yet in `dir` is COPIED (the machine's copy
/// stays; from here the backend's is its own). Returns the names copied.
pub fn seed_files(data_dir: &Path, dir: &Path, names: &[&str]) -> Vec<String> {
    let mut copied = Vec::new();
    for name in names {
        let (from, to) = (data_dir.join(name), dir.join(name));
        if !from.is_file() || to.exists() {
            continue;
        }
        if let Err(err) = std::fs::create_dir_all(dir) {
            log_warn(&format!("backend dir {}: {err}", dir.display()));
            return copied;
        }
        let temp = dir.join(format!(".{name}.seed"));
        match std::fs::copy(&from, &temp).and_then(|_| std::fs::rename(&temp, &to)) {
            Ok(()) => copied.push(name.to_string()),
            Err(err) => {
                let _ = std::fs::remove_file(&temp);
                log_warn(&format!("seed {} into {}: {err}", from.display(), dir.display()));
            }
        }
    }
    copied
}

// A failed seed is logged and the backend starts with the defaults.
fn log_warn(message: &str) {
    log::warn!("backends: {message}");
}

#[cfg(test)]
mod tests;
