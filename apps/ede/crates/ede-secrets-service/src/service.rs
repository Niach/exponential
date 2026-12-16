//! The service: the policy, the adapters and the keeper behind ONE lock.
//! Every request is the person's (the channel's only consumer kind,
//! [`person`]); a snapshot is metadata only, never a value; an action that
//! needs the person's hand (a merge's password, a change's confirmation)
//! goes to the [`Prompter`] on a thread of its own and shows its result in
//! the next snapshot.

use std::{
    collections::BTreeSet,
    fs,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use ede_secrets::{
    adapter::{self, Attention, BackendId, BackendState},
    audit::{log_files, Audit, FileHead, FileSink},
    policy::Event,
    grants::{FileGrants, FileSettings, GrantId, Holder, SettingsStore},
    keepassxc::{AssociationStore, Connection, UnixSocket},
    policy::{Change, Consumer, DenyReason, DestinationKind, ItemRef, Now, Operation, Policy, Scope, Setting, StoreKey, TicketId, UnixTime},
    sync::{
        backup::{self, MANIFEST, RETENTION},
        scan::conflicts_of,
        Credentials, Keeper, KeeperConfig, KeepassxcCli,
    },
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    catalog::SharedCatalog,
    checks,
    paths::{keepassxc_installed, Paths},
    prompter::{PromptError, Prompter, Seat},
    store::{KeeperState, MergeResult, SourceResult},
};

/// How many log lines a snapshot carries.
pub const LOG_LINES: usize = 50;
/// How often the policy ends what ran out of time on its own.
pub const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// Makes the association store when KeePassXC's socket appears.
pub type Associations = Box<dyn Fn() -> Result<Box<dyn AssociationStore>, String> + Send + Sync>;

pub struct Options {
    pub paths: Paths,
    /// The sealed prompt's integration, handed the policy's seat.
    pub prompter: Seat,
    /// `keepassxc-cli`; `None` = where the distribution puts it.
    pub cli: Option<PathBuf>,
    /// Where the KeePassXC associations live; `None` = the keyring on the
    /// session bus ([`crate::keyring::KeyringStore`]).
    pub associations: Option<Associations>,
}

/// The only consumer this process builds: the channel is the person's.
pub fn person() -> Consumer {
    Consumer::from_channel("person", None, None).expect("person is a consumer kind")
}

fn wall() -> UnixTime {
    UnixTime(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
}

/// The policy's time: the wall clock for log lines, the boot-time clock
/// (counts suspend, cannot be set) in milliseconds for every lifetime.
fn now() -> Now {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a valid out pointer; CLOCK_BOOTTIME exists on every Linux eDE runs on.
    let tick = if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) } == 0 { ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000 } else { 0 };
    Now::new(wall(), tick)
}

/// The settings store, shared: the policy holds it (and the key that
/// changes it); the snapshot only reads through the other handle.
#[derive(Clone)]
struct SharedSettings(Arc<Mutex<FileSettings>>);

impl SettingsStore for SharedSettings {
    fn get(&self, scope: &Scope) -> io::Result<Option<Setting>> {
        lock(&self.0).get(scope)
    }
    fn all(&self) -> io::Result<Vec<(Scope, Setting)>> {
        lock(&self.0).all()
    }
    fn claim(&mut self, key: &StoreKey) -> io::Result<()> {
        lock(&self.0).claim(key)
    }
    fn set(&mut self, key: &StoreKey, scope: &Scope, setting: Option<Setting>) -> io::Result<()> {
        lock(&self.0).set(key, scope, setting)
    }
}

/// The backend id of a known KeePass file.
pub fn backend_of(file: &Path) -> BackendId {
    BackendId(format!("keepass:{}", file.display()))
}

struct Inner {
    paths: Paths,
    policy: Policy,
    registry: adapter::Registry,
    catalog: SharedCatalog,
    /// A read view of the file the policy's settings store writes.
    settings: SharedSettings,
    keeper: KeeperState,
    keeper_path: PathBuf,
    prompter: Arc<dyn Prompter>,
    cli: Result<KeepassxcCli, String>,
    associations: Associations,
    connection: Option<(PathBuf, Arc<Connection>)>,
    connection_error: Option<String>,
    merging: BTreeSet<PathBuf>,
    last_answer: Option<Value>,
    /// The log refused a line (a failed head or log write refuses every
    /// append until the process opens it again): shown, never retried.
    log_failed: bool,
}

pub struct Service {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RawChange {
    SetSetting {
        scope: Scope,
        setting: Option<Setting>,
    },
    CreateStanding {
        holder: Holder,
        item: ItemRef,
        operations: BTreeSet<Operation>,
        destination: DestinationKind,
        #[serde(default)]
        field: Option<String>,
    },
}

impl From<RawChange> for Change {
    fn from(raw: RawChange) -> Self {
        match raw {
            RawChange::SetSetting { scope, setting } => Change::SetSetting { scope, setting },
            RawChange::CreateStanding { holder, item, operations, destination, field } => Change::CreateStanding { holder, item, operations, destination, field },
        }
    }
}

fn lock<T>(inner: &Mutex<T>) -> MutexGuard<'_, T> {
    inner.lock().unwrap_or_else(|p| p.into_inner())
}

/// An absolute `.kdbx` path from an argument (not resolved, not opened).
fn kdbx_path(args: &Value) -> Result<PathBuf, String> {
    let path = PathBuf::from(args["path"].as_str().ok_or("path")?);
    if !path.is_absolute() || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("the path is not absolute".into());
    }
    if path.extension().is_none_or(|e| e != "kdbx") {
        return Err("not a .kdbx file".into());
    }
    Ok(path)
}

impl Service {
    /// Opens the state folder (0700), the log (`log/`, this process its
    /// one writer: `FileSink` holds an exclusive lock on it), its head
    /// (`head/`, outside the log folder), the stores (each locked: one
    /// policy per state folder) and `keeper.json`, and starts the sweep.
    /// Only called when the service is on.
    pub fn open(options: Options) -> io::Result<Self> {
        let Options { paths, prompter, cli, associations } = options;
        let state = paths.state();
        private_dir(&state)?;
        let log = state.join("log");
        let sink = FileSink::open(&log)?;
        let head = FileHead::open(state.join("head"), &log)?;
        let audit = Audit::open_files(sink, head, wall())?;
        let catalog = SharedCatalog::default();
        let settings = SharedSettings(Arc::new(Mutex::new(FileSettings::open(state.join("settings.json"))?)));
        let (policy, seat) = Policy::new(Box::new(catalog.clone()), Box::new(settings.clone()), Box::new(FileGrants::open(state.join("grants.json"))?), audit).map_err(|e| io::Error::other(e.as_str()))?;
        let prompter = prompter(seat);
        let keeper_path = state.join("keeper.json");
        let keeper = KeeperState::load(&keeper_path)?;
        let cli = match cli {
            Some(path) => KeepassxcCli::at(&path),
            None => KeepassxcCli::find(),
        }
        .map_err(|e| e.to_string());
        let associations = associations.unwrap_or_else(|| Box::new(|| crate::keyring::KeyringStore::session().map(|s| Box::new(s) as Box<dyn AssociationStore>).map_err(|e| e.to_string())));
        let inner = Inner { settings, paths, policy, registry: adapter::Registry::new(), catalog, keeper, keeper_path, prompter, cli, associations, connection: None, connection_error: None, merging: BTreeSet::new(), last_answer: None, log_failed: false };
        let inner = Arc::new(Mutex::new(inner));
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("ede-secrets-sweep".into())
            .spawn(move || loop {
                std::thread::sleep(SWEEP_EVERY);
                let Some(inner) = weak.upgrade() else { return };
                let mut held = lock(&inner);
                let swept = held.policy.sweep(now());
                let swept = held.checked(swept);
                drop(held);
                if let Err(e) = swept {
                    tracing::warn!("the sweep: {}", e.as_str());
                }
            })?;
        Ok(Self { inner })
    }

    /// Everything the Keys window shows; metadata only.
    pub fn snapshot(&self) -> Value {
        let mut inner = lock(&self.inner);
        let now = now();
        let swept = inner.policy.sweep(now);
        let _ = inner.checked(swept);
        inner.refresh_keepassxc();
        let backends = inner.backends();
        let files: Vec<Value> = inner.keeper.sync.files.clone().iter().map(|f| inner.file(f)).collect();
        let backup_dir = inner.backup_dir();
        let keeper = json!({
            "enabled": inner.keeper.sync.enabled,
            "backupDir": backup_dir,
            "backupDirChosen": inner.keeper.sync.backup_dir.is_some(),
            "retentionDays": RETENTION.as_secs() / 86_400,
            "tool": match &inner.cli {
                Ok(cli) => json!({"available": true, "version": format!("{}.{}.{}", cli.version().0, cli.version().1, cli.version().2)}),
                Err(e) => json!({"available": false, "reason": e}),
            },
        });
        let grants = inner.policy.grants(now);
        let grants: Vec<Value> = match inner.checked(grants) {
            Ok(grants) => grants
                .iter()
                .map(|g| {
                    let mut v = serde_json::to_value(g).unwrap_or(Value::Null);
                    // Shown in wall time; the policy counts on the tick.
                    v["expires"] = json!(g.expires_tick().map(|end| now.wall.0 + end.saturating_sub(now.tick) / 1000));
                    v
                })
                .collect(),
            Err(e) => vec![json!({"error": e.as_str()})],
        };
        let settings: Vec<Value> = match inner.settings.all() {
            Ok(all) => all.into_iter().map(|(scope, setting)| json!({"scope": scope, "setting": setting})).collect(),
            Err(e) => vec![json!({"error": e.to_string()})],
        };
        let pending: Vec<Value> = inner.policy.pending().iter().map(|p| json!({"ticket": p.ticket, "subject": p.subject, "expires": p.expires})).collect();
        json!({
            "available": true,
            "enabled": true,
            "backends": backends,
            "files": files,
            "keeper": keeper,
            "grants": grants,
            "settings": settings,
            "pending": pending,
            "lastAnswer": inner.last_answer,
            "log": inner.log_tail(),
            "logState": if inner.log_failed { "needsAttention" } else { "ok" },
            "checks": checks::run(&inner.paths, &inner.keeper.sync.files, &backup_dir, &inner.cli),
            "prompt": {"available": inner.prompter.available()},
        })
    }

    /// One of the `secrets` domain's actions (`exponential-services`' list).
    pub fn call(&self, action: &str, args: &Value) -> Result<Value, String> {
        let mut inner = lock(&self.inner);
        // Read under the lock: a tick behind the last one is a clock jump.
        let now = now();
        let swept = inner.policy.sweep(now);
        let _ = inner.checked(swept);
        match action {
            "add_file" => {
                let path = kdbx_path(args)?;
                // Looked at, never opened: a plain file, not a link.
                let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                if !meta.file_type().is_file() {
                    return Err("not a plain file".into());
                }
                if !inner.keeper.sync.files.contains(&path) {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    inner.catalog.name(&backend_of(&path), &name);
                    inner.keeper.sync.files.push(path);
                }
                inner.save()?;
                inner.connection = None;
                Ok(json!({"ok": true}))
            }
            "remove_file" => {
                let path = kdbx_path(args)?;
                inner.keeper.sync.files.retain(|f| *f != path);
                inner.keeper.results.remove(&path);
                inner.catalog.forget(&backend_of(&path));
                inner.save()?;
                inner.connection = None;
                Ok(json!({"ok": true}))
            }
            "set_backup_dir" => {
                let dir = match args["path"].as_str() {
                    None => None,
                    Some(p) => {
                        let dir = PathBuf::from(p);
                        if !dir.is_absolute() {
                            return Err("the path is not absolute".into());
                        }
                        let guarded: Vec<PathBuf> = inner.keeper.sync.files.iter().filter_map(|f| f.parent().map(Path::to_path_buf)).collect();
                        backup::check_location(&dir, &guarded).map_err(|e| e.to_string())?;
                        Some(dir)
                    }
                };
                inner.keeper.sync.backup_dir = dir;
                inner.save()?;
                Ok(json!({"ok": true}))
            }
            "set_keeper" => {
                inner.keeper.sync.enabled = args["enabled"].as_bool().ok_or("enabled")?;
                inner.save()?;
                Ok(json!({"ok": true}))
            }
            "merge" => {
                let path = kdbx_path(args)?;
                if !inner.keeper.sync.enabled {
                    return Err("the sync keeper is off".into());
                }
                if !inner.keeper.sync.files.contains(&path) {
                    return Err("not a known file".into());
                }
                if inner.merging.contains(&path) {
                    return Err("a merge of this file is running".into());
                }
                if !inner.prompter.available() {
                    return Err(PromptError::NotAvailable.to_string());
                }
                let cli = inner.cli.clone()?;
                if conflicts_of(&path).map_err(|e| e.to_string())?.is_empty() {
                    return Err("no conflict copies".into());
                }
                let config = KeeperConfig { enabled: true, known: inner.keeper.sync.files.clone(), synced_folders: Vec::new(), backup_root: Some(inner.backup_dir()), retention: RETENTION };
                inner.merging.insert(path.clone());
                let prompter = inner.prompter.clone();
                let shared = self.inner.clone();
                std::thread::Builder::new().name("ede-secrets-merge".into()).spawn(move || merge(&shared, prompter.as_ref(), &cli, &config, path)).map_err(|e| e.to_string())?;
                Ok(json!({"started": true}))
            }
            // The shell reports the screen locking: every `once` and
            // `session` grant and every open prompt ends.
            "screen_locked" => {
                let locked = inner.policy.on_event(Event::ScreenLocked, now);
                inner.checked(locked).map_err(|e| e.as_str().to_string())?;
                Ok(json!({"ok": true}))
            }
            "revoke" => {
                let id = args["grant"].as_str().and_then(GrantId::parse).ok_or("grant")?;
                let revoked = inner.policy.revoke(&person(), id, now);
                inner.checked(revoked).map_err(|e| e.as_str().to_string())?;
                Ok(json!({"ok": true}))
            }
            "set_never" => {
                let scope: Scope = serde_json::from_value(args["scope"].clone()).map_err(|_| "scope")?;
                let set = inner.policy.set_never(&person(), scope, now);
                inner.checked(set).map_err(|e| e.as_str().to_string())?;
                Ok(json!({"ok": true}))
            }
            "request_change" => {
                let change: RawChange = serde_json::from_value(args["change"].clone()).map_err(|_| "change")?;
                let prompt = inner.policy.request_change(&person(), change.into(), now);
                let prompt = inner.checked(prompt).map_err(|e| e.as_str().to_string())?;
                Ok(json!({"ticket": prompt.ticket, "subject": prompt.subject, "expires": prompt.expires}))
            }
            "confirm_change" => {
                let ticket = args["ticket"].as_str().and_then(TicketId::parse).ok_or("ticket")?;
                let prompt = inner.policy.pending().into_iter().find(|p| p.ticket == ticket).ok_or("unknown_ticket")?;
                if !inner.prompter.available() {
                    return Err(PromptError::NotAvailable.to_string());
                }
                let prompter = inner.prompter.clone();
                let shared = self.inner.clone();
                std::thread::Builder::new()
                    .name("ede-secrets-confirm".into())
                    .spawn(move || {
                        let answer = prompter.confirm(&prompt);
                        let mut inner = lock(&shared);
                        let outcome = match answer {
                            Ok((accept, proof)) => match { let r = inner.policy.confirm_change(prompt.ticket, prompt.digest, accept, proof, self::now()); inner.checked(r) } {
                                Ok(()) if accept => "applied".to_string(),
                                Ok(()) => "declined".to_string(),
                                Err(e) => e.as_str().to_string(),
                            },
                            Err(e) => e.to_string(),
                        };
                        inner.last_answer = Some(json!({"ticket": prompt.ticket, "outcome": outcome}));
                    })
                    .map_err(|e| e.to_string())?;
                Ok(json!({"asked": true}))
            }
            other => Err(format!("no action {other}")),
        }
    }
}

/// A merge on its own thread: the password from the sealed prompt, the
/// keeper's run, the backups past retention pruned, the result stored.
fn merge(shared: &Mutex<Inner>, prompter: &dyn Prompter, cli: &KeepassxcCli, config: &KeeperConfig, path: PathBuf) {
    let at = wall().0;
    let result = match prompter.password(&path) {
        Err(e) => MergeResult { at, phase: None, error: Some(e.to_string()), backup: None, dry_run: Vec::new(), merged: Vec::new() },
        Ok(password) => {
            let credentials = Credentials { password, key_file: None };
            let outcome = Keeper { config, tool: cli }.run(&path, &credentials, SystemTime::now());
            drop(credentials);
            if let Some(root) = &config.backup_root {
                let _ = backup::prune(root, SystemTime::now(), config.retention);
            }
            let sources = |list: &[ede_secrets::sync::SourceReport]| -> Vec<SourceResult> { list.iter().map(|s| SourceResult { source: s.source.clone(), report: s.report.clone() }).collect() };
            MergeResult { at, phase: outcome.phase(), error: outcome.error.as_ref().map(|e| e.to_string()), backup: outcome.backup.as_ref().map(|b| b.dir.clone()), dry_run: sources(&outcome.dry_run), merged: sources(&outcome.merged) }
        }
    };
    let mut inner = lock(shared);
    inner.merging.remove(&path);
    inner.keeper.results.insert(path, result);
    if let Err(e) = inner.save() {
        tracing::warn!("keeper.json: {e}");
    }
}

impl Inner {
    /// Notes a refused log line (`log_failed`) and passes the result on.
    fn checked<T>(&mut self, result: Result<T, DenyReason>) -> Result<T, DenyReason> {
        if matches!(result, Err(DenyReason::LogFailed)) {
            self.log_failed = true;
        }
        result
    }

    fn save(&self) -> Result<(), String> {
        self.keeper.save(&self.keeper_path).map_err(|e| format!("keeper.json: {e}"))
    }

    fn backup_dir(&self) -> PathBuf {
        self.keeper.sync.backup_dir.clone().unwrap_or_else(|| self.paths.default_backups())
    }

    /// KeePassXC's adapters, wired only while its socket is there, one per
    /// known file over one connection.
    fn refresh_keepassxc(&mut self) {
        let socket = self.paths.keepassxc_socket();
        if self.connection.as_ref().map(|(p, _)| Some(p)) != Some(socket.as_ref()) {
            self.connection = None;
        }
        if self.connection.is_none() {
            self.registry = adapter::Registry::new();
            if let Some(socket) = socket {
                match (self.associations)() {
                    Ok(store) => {
                        let connection = Connection::new(Box::new(UnixSocket::new(&socket)), store);
                        for file in &self.keeper.sync.files {
                            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            self.registry.add(Box::new(connection.adapter(backend_of(file), name)));
                        }
                        self.connection = Some((socket, connection));
                        self.connection_error = None;
                    }
                    Err(e) => self.connection_error = Some(e),
                }
            }
        }
    }

    fn backends(&mut self) -> Vec<Value> {
        let socket = self.connection.is_some();
        let mut out = Vec::new();
        for file in self.keeper.sync.files.clone() {
            let id = backend_of(&file);
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.catalog.name(&id, &name);
            let state = if let Some(adapter) = self.registry.for_backend(&id).next() {
                let state = adapter.state();
                if state == BackendState::Open {
                    if let Ok(items) = adapter.list() {
                        self.catalog.set(&id, &name, &items);
                    }
                }
                state
            } else if self.connection_error.is_some() {
                BackendState::NeedsAttention { reason: Attention::Other }
            } else if !socket && !keepassxc_installed() {
                BackendState::Missing
            } else {
                BackendState::NotRunning
            };
            let (state, reason) = match state {
                BackendState::Missing => ("missing", None),
                BackendState::NotRunning => ("notRunning", None),
                BackendState::Locked => ("locked", None),
                BackendState::Open => ("open", None),
                BackendState::NeedsAttention { reason } => ("needsAttention", Some(match reason {
                    Attention::Association => "association",
                    Attention::Setting => "setting",
                    Attention::Version => "version",
                    Attention::Other => "other",
                })),
            };
            out.push(json!({"id": id, "kind": "keepass", "name": name, "file": file, "state": state, "reason": reason, "error": self.connection_error}));
        }
        out
    }

    fn file(&self, file: &Path) -> Value {
        let state = match fs::symlink_metadata(file) {
            Ok(m) if m.file_type().is_file() => "present",
            Ok(_) => "notAFile",
            Err(_) => "missing",
        };
        let copies = conflicts_of(file).unwrap_or_default();
        let copies: Vec<Value> = copies.iter().map(|c| json!({"name": c.file_name(), "stamp": c.name.stamp.to_string(), "device": c.name.device})).collect();
        json!({
            "path": file,
            "state": state,
            "conflicts": {"count": copies.len(), "copies": copies},
            "lastBackup": last_backup(&self.backup_dir(), file),
            "lastMerge": self.keeper.results.get(file),
            "merging": self.merging.contains(file),
        })
    }

    /// The last [`LOG_LINES`] lines, read through this process (the one
    /// owner of the log), parsed; a line that does not parse is skipped.
    fn log_tail(&self) -> Vec<Value> {
        let mut lines: Vec<Value> = Vec::new();
        for file in log_files(&self.paths.state().join("log")).unwrap_or_default().into_iter().rev() {
            let text = fs::read_to_string(&file).unwrap_or_default();
            let mut these: Vec<Value> = text.lines().rev().take(LOG_LINES - lines.len()).filter_map(|l| serde_json::from_str(l).ok()).collect();
            these.reverse();
            these.extend(lines);
            lines = these;
            if lines.len() >= LOG_LINES {
                break;
            }
        }
        lines
    }
}

/// Makes `dir` (and its parents) 0700, or refuses one open to others.
fn private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!("{} is not a private folder", dir.display())));
    }
    Ok(())
}

/// The newest backup of `file` under `root` (`<root>/<stem>/<run>/`, its
/// manifest naming `file` first): its folder and time.
fn last_backup(root: &Path, file: &Path) -> Value {
    let mut best: Option<(u64, PathBuf)> = None;
    for stem in fs::read_dir(root).into_iter().flatten().flatten() {
        for run in fs::read_dir(stem.path()).into_iter().flatten().flatten() {
            let Ok(text) = fs::read_to_string(run.path().join(MANIFEST)) else { continue };
            let Ok(manifest) = serde_json::from_str::<backup::Manifest>(&text) else { continue };
            if manifest.files.first().is_some_and(|f| f.source == file) && best.as_ref().is_none_or(|(t, _)| manifest.created > *t) {
                best = Some((manifest.created, run.path()));
            }
        }
    }
    match best {
        Some((created, dir)) => json!({"dir": dir, "created": created, "keptUntil": created + RETENTION.as_secs()}),
        None => Value::Null,
    }
}
