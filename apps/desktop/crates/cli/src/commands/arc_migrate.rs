//! `arcd migrate` (#EXP-2807): an older, separate arcd (its own data dir,
//! service and binary) becomes the ARC backend of this machine's one runner.
//!
//! The installed service does it by itself once nothing runs in it
//! ([`watch`]); `arcd install` and `arcd migrate` do it now. The order keeps
//! ONE holder of the pairing's key at any time: the old service stops before
//! the new worker can start, and the old dir, unit and binary are renamed,
//! never deleted. A failed step puts everything back, and so does the
//! service's next start when a migration was cut off; `--rollback` does the
//! same later, and the service then leaves the older arcd alone.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context as _};
use backend_arc::store::Store;
use runner_core::backends::{self, Entry, Registry};
use serde::{Deserialize, Serialize};
use terminal::process::{background_command, system_tool};

use super::{arc::ARCD, daemon, reject_unknown_flags, take_flag, CommandResult};
use crate::{context, registry};

const UNIT: &str = "arcd.service";
const LABEL: &str = "com.agentremotecontrols.arcd";
/// Added to the old dir, unit and binary.
const MIGRATED: &str = "migrated";
/// What the migration did, for the way back.
const RECORD: &str = "arcd-migration.json";
/// Held by the one migration (or way back) that runs.
const LOCK: &str = "arcd-migration.lock";
/// The service leaves the older arcd alone: [`KEPT`] once a person put it
/// back, else the version whose try failed.
const STAYS: &str = "arcd-stays";
const KEPT: &str = "kept";
/// The service's own run of this command.
const BY_SERVICE: &str = "--by-service";
/// How long after its start the service looks, and how often again while
/// sessions run in it.
const FIRST_LOOK: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_secs(60);
/// How long a person's command waits for a migration that runs: the service's
/// own often finds nothing left to do (#EXP-3063).
const LOCK_WAIT: Duration = Duration::from_secs(10);
/// The old speech folder: its models are the machine's here.
const SPEECH: &str = "speech";
/// How long the old daemon has to stop, the new worker to come up.
const STOP_WAIT: Duration = Duration::from_secs(20);
const START_WAIT: Duration = Duration::from_secs(120);
/// A worker that lives this long did start.
const SETTLED: Duration = Duration::from_secs(5);

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    /// (old place, where it is now), in the order they moved.
    moved: Vec<(PathBuf, PathBuf)>,
    /// The old data dir (its original place).
    legacy: PathBuf,
    /// The ids added to `backends.json`, and the paired devices copied.
    backends: Vec<String>,
    devices: Vec<String>,
    /// The migration registered this account as the root backend.
    root: Option<String>,
    /// The link this run put where the old binary was.
    link: Option<PathBuf>,
    /// The old service was installed.
    service: bool,
    /// The migration installed this runner's service (there was none).
    installed: bool,
    /// Cut off before its end. (A record from before this field is whole.)
    #[serde(default)]
    unfinished: bool,
}

/// The unit (Linux) or agent (macOS) of the old arcd.
fn service_file() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(dirs::home_dir()?.join("Library/LaunchAgents").join(format!("{LABEL}.plist")))
    } else {
        Some(dirs::config_dir()?.join("systemd/user").join(UNIT))
    }
}

/// `value` of `Environment=<key>=<value>` / `<key>…</key><string>value</string>`.
fn service_env(text: &str, key: &str) -> Option<PathBuf> {
    let unit = text.lines().find_map(|line| line.trim().strip_prefix("Environment=")?.strip_prefix(key)?.strip_prefix('='));
    let plist = || text.split_once(&format!("<key>{key}</key><string>"))?.1.split_once("</string>").map(|(value, _)| value);
    unit.or_else(plist).map(|value| PathBuf::from(value.trim_matches('"')))
}

/// The binary the old service runs.
fn service_exe(text: &str) -> Option<PathBuf> {
    let unit = text.lines().find_map(|line| line.trim().strip_prefix("ExecStart=")?.strip_suffix(" daemon"));
    let plist = || text.split_once("<array><string>")?.1.split_once("</string>").map(|(value, _)| value);
    unit.or_else(plist).map(PathBuf::from)
}

/// The data dir an older arcd keeps its pairing in, when there is one.
pub fn legacy(data: &Path) -> Option<PathBuf> {
    let named = std::env::var_os("ARCD_DATA_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let service = || service_env(&std::fs::read_to_string(service_file()?).ok()?, "ARCD_DATA_DIR");
    let dir = named.or_else(service).or_else(|| Some(dirs::data_dir()?.join(ARCD)))?;
    let paired = dir != data && Registry::load(&dir).ok().flatten().is_some_and(|registry| !registry.backends.is_empty());
    paired.then_some(dir)
}

fn device(entry: &Entry) -> anyhow::Result<String> {
    Ok(entry.config_str("device").ok_or_else(|| anyhow!("backend `{}` names no device", entry.id))?.to_string())
}

/// What is there, read and checked; nothing changed.
struct Found {
    legacy: PathBuf,
    entries: Vec<Entry>,
    /// Pairings of a person this runner is paired with already: they go
    /// with the older arcd.
    known: Vec<Entry>,
    service: Option<PathBuf>,
    exe: Option<PathBuf>,
    drop_ins: Vec<PathBuf>,
}

fn find(data: &Path) -> anyhow::Result<Found> {
    let legacy = legacy(data).ok_or_else(|| anyhow!("no older arcd with a pairing on this computer"))?;
    let entries = Registry::load(&legacy).map_err(|err| anyhow!(err))?.unwrap_or_default().backends;
    let here = Registry::load(data).map_err(|err| anyhow!(err))?.unwrap_or_default();
    let (known, entries): (Vec<Entry>, Vec<Entry>) = entries.into_iter().partition(|entry| {
        let user = entry.config_str("user");
        user.is_some() && here.backends.iter().any(|known| known.kind == entry.kind && known.config_str("user") == user)
    });
    for entry in &entries {
        if entry.kind != "arc" {
            bail!("backend `{}` of the older arcd is a `{}`, not an ARC", entry.id, entry.kind);
        }
        let device = device(entry)?;
        Store::of(&legacy, &device).load().map_err(|err| anyhow!("the older arcd's pairing `{}` does not load: {err}", entry.id))?;
        if Store::of(data, &device).dir().exists() {
            bail!("{} is there already", Store::of(data, &device).dir().display());
        }
    }
    let service = service_file().filter(|file| file.is_file());
    let text = service.as_ref().and_then(|file| std::fs::read_to_string(file).ok()).unwrap_or_default();
    let drop_ins = service
        .as_ref()
        .and_then(|file| std::fs::read_dir(with_suffix(file, "d")).ok())
        .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    Ok(Found { legacy, entries, known, exe: service_exe(&text), service, drop_ins })
}

/// `path` with `.suffix` added.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

/// The migration's lock, or `None` while another one runs.
fn lock(data: &Path) -> anyhow::Result<Option<std::fs::File>> {
    std::fs::create_dir_all(data)?;
    let file = std::fs::File::options().create(true).truncate(false).write(true).open(data.join(LOCK))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(err)) => Err(err.into()),
    }
}

/// [`lock`], waiting up to [`LOCK_WAIT`]. What it guards is read after it.
fn wait_for_lock(data: &Path) -> anyhow::Result<std::fs::File> {
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        if let Some(lock) = lock(data)? {
            return Ok(lock);
        }
        if Instant::now() >= deadline {
            bail!("the older arcd is being moved right now: try again in a minute");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the service still has to do something about an older arcd: one
/// whose own service is installed. Files alone (left after a move by hand)
/// stay as they are.
fn due(data: &Path) -> bool {
    if read_record(data).is_ok_and(|record| record.unfinished) {
        return true;
    }
    let stays = std::fs::read_to_string(data.join(STAYS)).unwrap_or_default();
    stays != KEPT && stays != crate::cli_version() && service_file().is_some_and(|file| file.is_file()) && legacy(data).is_some()
}

/// The installed service's host: an older arcd moves in by itself, in a
/// process of its own (the host starts again for the new backend), once no
/// session runs in the host.
pub fn watch(data: &Path) {
    if !cfg!(unix) || api::data_dir_override().is_some() || !daemon::service_installed() || !due(data) {
        return;
    }
    let data = data.to_path_buf();
    let watching = std::thread::Builder::new().name("older-arcd".into()).spawn(move || {
        let host = std::process::id();
        std::thread::sleep(FIRST_LOOK);
        while !daemon::shutdown_requested() && due(&data) {
            // Nor while another migration runs: it may be a person's.
            let free = matches!(lock(&data), Ok(Some(_)));
            if free && runner_core::host::daemon_pid(&data) == Some(host) && registry::sessions_owned_by(&data, host) == 0 {
                log::info!("an older arcd is on this computer: moving it into this runner");
                match runner_core::host::running_exe().and_then(|exe| background_command(exe).args(["arc", "migrate", BY_SERVICE]).stdin(Stdio::null()).status()) {
                    Ok(status) => log::info!("the older arcd's move ended: {status}"),
                    Err(err) => log::warn!("move the older arcd: {err}"),
                }
            }
            std::thread::sleep(LOOK);
        }
    });
    if let Err(err) = watching {
        log::warn!("watch for an older arcd: {err}");
    }
}

/// The service's own migration: what an earlier one left half done goes
/// back first, and a failure is not tried again before the next version.
fn by_service(data: &Path) -> CommandResult {
    let Some(_lock) = lock(data)? else { return Ok(ExitCode::SUCCESS) };
    let mut done = Ok(());
    if let Some(mut record) = read_record(data).ok().filter(|record| record.unfinished) {
        println!("A migration was cut off: putting the older arcd back first.");
        // This runs in the service: it stays.
        record.installed = false;
        done = rollback(data, &record);
    }
    let done = done.and_then(|()| if due(data) { migrate_or_back(data, &find(data)?, true) } else { Ok(()) });
    if let Err(err) = done {
        std::fs::write(data.join(STAYS), crate::cli_version())?;
        return Err(err);
    }
    Ok(ExitCode::SUCCESS)
}

/// Migrates, or puts everything back.
fn migrate_or_back(data: &Path, found: &Found, by_service: bool) -> anyhow::Result<()> {
    let mut record = Record {
        moved: vec![],
        legacy: found.legacy.clone(),
        backends: vec![],
        devices: vec![],
        root: None,
        link: None,
        service: found.service.is_some(),
        installed: false,
        unfinished: true,
    };
    let moved = migrate(data, found, &mut record, by_service).and_then(|()| {
        record.unfinished = false;
        save_record(data, &record)
    });
    if let Err(err) = moved {
        eprintln!("Migration failed: {err:#}\nPutting the older arcd back.");
        rollback(data, &record).context("put the older arcd back")?;
        return Err(err.context("nothing was migrated; the older arcd is back as it was"));
    }
    Ok(())
}

pub fn run(args: &[String]) -> CommandResult {
    daemon::service_guard(api::data_dir_override().as_deref(), "arc migrate")?;
    let mut args = args.to_vec();
    let dry = take_flag(&mut args, "--dry-run");
    let now = take_flag(&mut args, "--now");
    let back = take_flag(&mut args, "--rollback");
    let service = take_flag(&mut args, BY_SERVICE);
    reject_unknown_flags(&args)?;
    let data = context::data_dir();
    if service {
        return by_service(&data);
    }
    let _lock = wait_for_lock(&data)?;
    if back {
        let record = read_record(&data)?;
        // First: the service looks while the older arcd comes back.
        std::fs::write(data.join(STAYS), KEPT)?;
        rollback(&data, &record)?;
        println!("The older arcd is back as it was.");
        return Ok(ExitCode::SUCCESS);
    }
    let found = find(&data)?;
    let live = runner_core::host::daemon_pid(&data).map_or(0, |pid| registry::sessions_owned_by(&data, pid));
    describe(&found, &data, live);
    if dry {
        println!("\nDry run: nothing changed.");
        return Ok(ExitCode::SUCCESS);
    }
    if live > 0 && !now {
        bail!("the daemon hosts {live} session(s), and adding a backend restarts it: run this again when they are done, or with --now (they continue after the restart)");
    }
    migrate_or_back(&data, &found, false)?;
    let _ = std::fs::remove_file(data.join(STAYS));
    println!("\nYour ARC is answered by this runner now; the pairing is the same.");
    println!("`arcd migrate --rollback` puts the older arcd back.");
    Ok(ExitCode::SUCCESS)
}

fn describe(found: &Found, data: &Path, live: usize) {
    println!("Older arcd: {}", found.legacy.display());
    for entry in &found.entries {
        println!("  pairing `{}`: {}", entry.id, entry.config_str("name").unwrap_or("?"));
    }
    for entry in &found.known {
        println!("  pairing `{}`: not needed, this runner is paired with the same person already", entry.id);
    }
    println!("Into:       {}", data.display());
    match &found.service {
        Some(file) => println!("  {} stops and is set aside", file.display()),
        None => println!("  no service of the older arcd"),
    }
    for file in &found.drop_ins {
        println!("  its {} no longer applies:", file.display());
        for line in std::fs::read_to_string(file).unwrap_or_default().lines().filter(|line| line.contains('=')) {
            // The variable's name only: a value may be a secret.
            let name = line.strip_prefix("Environment=").and_then(|set| set.split('=').next());
            println!("    {}", name.map_or_else(|| line.to_string(), |name| format!("Environment {name}")));
        }
    }
    if let Some(exe) = found.exe.as_ref().filter(|exe| exe.exists()) {
        println!("  {} becomes a name of this runner", exe.display());
    }
    if live > 0 {
        println!("  the daemon restarts; it hosts {live} session(s)");
    }
}

fn migrate(data: &Path, found: &Found, record: &mut Record, by_service: bool) -> anyhow::Result<()> {
    save_record(data, record)?;
    // 1. The old daemon stops: from here nobody holds the key.
    stop_old(&found.legacy, found.service.as_deref())?;

    // 2. The pairings, the models this machine lacks, the genUI settings.
    for entry in &found.entries {
        let id = device(entry)?;
        record.devices.push(id.clone());
        save_record(data, record)?;
        copy_store(Store::of(&found.legacy, &id).dir(), Store::of(data, &id).dir())?;
        Store::of(data, &id).load().map_err(|err| anyhow!("the copied pairing does not load: {err}"))?;
        share_models(&Store::of(&found.legacy, &id).file(SPEECH).join("talk"), &data.join("talk"));
    }
    share_models(&found.legacy, data);

    // 3. Out of the way, so nothing starts it again.
    if let Some(file) = &found.service {
        set_aside(data, record, file)?;
        let dir = with_suffix(file, "d");
        if dir.is_dir() {
            set_aside(data, record, &dir)?;
        }
        reload();
    }
    let runner = runner_core::host::running_exe()?;
    if let Some(exe) = found.exe.as_ref().filter(|exe| exe.exists() && !same_file(exe, &runner)) {
        set_aside(data, record, exe)?;
        // Noted first: a link nobody knows of would keep the binary aside.
        record.link = Some(exe.clone());
        save_record(data, record)?;
        link(&runner, exe)?;
    }
    set_aside(data, record, &found.legacy)?;

    // 4. The registry: the running daemon restarts into it by itself.
    let mut registry = Registry::load(data).map_err(|err| anyhow!(err))?.unwrap_or_default();
    if let Some(root) = super::backends::served_root(data, &registry)? {
        record.root = Some(root.id.clone());
        registry.add(root).map_err(|err| anyhow!(err))?;
    }
    for entry in &found.entries {
        let mut entry = entry.clone();
        entry.id = backends::free_id(&entry.id, &registry.ids());
        entry.root = false;
        record.backends.push(entry.id.clone());
        registry.add(entry).map_err(|err| anyhow!(err))?;
    }
    save_record(data, record)?;
    registry.save(data).map_err(|err| anyhow!(err))?;

    // 5. One service (already there when it does this itself).
    if !by_service && (runner_core::host::daemon_pid(data).is_none() || !daemon::service_installed()) {
        record.installed = !daemon::service_installed();
        save_record(data, record)?;
        // It waits until the daemon runs, and only says so when it does not.
        let _ = daemon::run(&["install".to_string()])?;
        if runner_core::host::daemon_pid(data).is_none() {
            bail!("the runner's daemon does not start");
        }
    }
    wait_for_workers(data, &registry.ids())
}

/// Stops the old service, or fails when its daemon still runs (started by hand).
fn stop_old(legacy: &Path, service: Option<&Path>) -> anyhow::Result<()> {
    if service.is_some() {
        if cfg!(target_os = "macos") {
            quiet(background_command(system_tool("launchctl")).args(["bootout", &format!("{}/{LABEL}", gui())]));
        } else {
            quiet(background_command("systemctl").args(["--user", "disable", "--now", UNIT]));
        }
    }
    let pidfiles: Vec<PathBuf> = std::iter::once(runner_core::host::pidfile(legacy))
        .chain(
            Registry::load(legacy)
                .ok()
                .flatten()
                .unwrap_or_default()
                .ids()
                .iter()
                .map(|id| backends::backend_dir(legacy, id).join(backends::WORKER_PIDFILE)),
        )
        .collect();
    let deadline = Instant::now() + STOP_WAIT;
    loop {
        let Some(pid) = pidfiles.iter().find_map(|file| runner_core::host::live_pid(file)) else { return Ok(()) };
        if Instant::now() >= deadline {
            bail!("the older arcd still runs (pid {pid}): stop it first");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn start_old() -> anyhow::Result<()> {
    let file = service_file().context("resolve the service file")?;
    let started = if cfg!(target_os = "macos") {
        quiet(background_command(system_tool("launchctl")).args(["bootstrap", &gui()]).arg(&file))
    } else {
        reload();
        quiet(background_command("systemctl").args(["--user", "enable", "--now", UNIT]))
    };
    if !started {
        bail!("{} is back, but did not start", file.display());
    }
    Ok(())
}

fn reload() {
    if !cfg!(target_os = "macos") {
        quiet(background_command("systemctl").args(["--user", "daemon-reload"]));
    }
}

fn gui() -> String {
    daemon::launchd_domain()
}

fn quiet(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// A pairing's files, whole or not at all (a temp dir renamed into place);
/// without its speech models.
fn copy_store(from: &Path, to: &Path) -> anyhow::Result<()> {
    let temp = with_suffix(to, "copying");
    let _ = std::fs::remove_dir_all(&temp);
    copy_tree(from, &temp, &|path| path == from.join(SPEECH)).with_context(|| format!("copy {}", from.display()))?;
    std::fs::rename(&temp, to).with_context(|| format!("move the pairing to {}", to.display()))
}

fn copy_tree(from: &Path, to: &Path, skip: &dyn Fn(&Path) -> bool) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())?;
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        if skip(&path) {
            continue;
        }
        let target = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            copy_tree(&path, &target, skip)?;
        } else if path.is_file() {
            // Keeps the mode (the seed is 0600).
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

/// Finished downloads and settings `to` lacks, linked (copied on another
/// disk): nothing is fetched twice, nothing of the machine's is replaced.
/// Best effort: what stays missing is downloaded again.
fn share_models(from: &Path, to: &Path) {
    let Ok(entries) = std::fs::read_dir(from) else { return };
    for path in entries.flatten().map(|entry| entry.path()) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue };
        let target = to.join(name);
        let result = match name {
            // A runtime is whole or missing; models come one by one.
            _ if path.is_dir() && (name.starts_with("crispasr-") || name.starts_with("llama-")) && !target.exists() => {
                let temp = with_suffix(&target, "copying");
                let _ = std::fs::remove_dir_all(&temp);
                copy_tree(&path, &temp, &|_| false).and_then(|()| std::fs::rename(&temp, &target))
            }
            "models" | "ui" if path.is_dir() => {
                share_models(&path, &target);
                Ok(())
            }
            "genui.json" if !target.exists() => std::fs::copy(&path, &target).map(|_| ()),
            _ if path.is_file() && in_models(from) && !name.ends_with(".part") && !name.ends_with(".lock") && !target.exists() => {
                std::fs::create_dir_all(to)
                    .and_then(|()| std::fs::hard_link(&path, &target).or_else(|_| std::fs::copy(&path, &target).map(|_| ())))
            }
            _ => Ok(()),
        };
        if let Err(err) = result {
            log::warn!("migrate: {}: {err}", path.display());
        }
    }
}

fn in_models(dir: &Path) -> bool {
    dir.file_name().is_some_and(|name| name == "models" || name == "ui")
}

/// Renames `path` to `<path>.migrated` (or the next free one) and notes it.
fn set_aside(data: &Path, record: &mut Record, path: &Path) -> anyhow::Result<()> {
    let aside = with_suffix(path, MIGRATED);
    let aside = (1..)
        .map(|n| if n == 1 { aside.clone() } else { with_suffix(&aside, &n.to_string()) })
        .find(|path| path.symlink_metadata().is_err())
        .unwrap_or(aside);
    record.moved.push((path.to_path_buf(), aside.clone()));
    save_record(data, record)?;
    std::fs::rename(path, &aside).with_context(|| format!("set {} aside", path.display()))
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(unix)]
fn link(to: &Path, at: &Path) -> anyhow::Result<()> {
    std::os::unix::fs::symlink(to, at).with_context(|| format!("link {}", at.display()))
}

#[cfg(not(unix))]
fn link(_to: &Path, at: &Path) -> anyhow::Result<()> {
    bail!("{}: no links on this system", at.display())
}

/// Every backend's worker is up and stays up.
fn wait_for_workers(data: &Path, ids: &[&str]) -> anyhow::Result<()> {
    let pid = |id: &str| runner_core::host::live_pid(&backends::backend_dir(data, id).join(backends::WORKER_PIDFILE));
    let pids = || ids.iter().map(|id| pid(id)).collect::<Option<Vec<u32>>>();
    let deadline = Instant::now() + START_WAIT;
    let mut since: Option<(Vec<u32>, Instant)> = None;
    while Instant::now() < deadline {
        since = match (pids(), since) {
            (None, _) => None,
            (Some(now), Some((before, at))) if now == before => Some((before, at)),
            (Some(now), _) => Some((now, Instant::now())),
        };
        if since.as_ref().is_some_and(|(_, at)| at.elapsed() >= SETTLED) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let missing: Vec<&str> = ids.iter().copied().filter(|id| pid(id).is_none()).collect();
    bail!("the runner did not come up in {}s (backends without a worker: {})", START_WAIT.as_secs(), missing.join(", "))
}

fn read_record(data: &Path) -> anyhow::Result<Record> {
    let path = data.join(RECORD);
    let text = std::fs::read_to_string(&path).map_err(|_| anyhow!("no migration to roll back"))?;
    serde_json::from_str(&text).with_context(|| format!("read {}", path.display()))
}

fn save_record(data: &Path, record: &Record) -> anyhow::Result<()> {
    std::fs::create_dir_all(data)?;
    let path = data.join(RECORD);
    cut();
    api::atomic_file::write_atomic(&path, &serde_json::to_string_pretty(record)?).with_context(|| format!("write {}", path.display()))?;
    cut();
    Ok(())
}

/// The power goes: `tests/arc.rs` ends a migration right before and right
/// after each of its notes, the n-th of these with `EXP_TEST_CUT=n`.
fn cut() {
    #[cfg(debug_assertions)]
    {
        static AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let at = AT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if std::env::var("EXP_TEST_CUT").is_ok_and(|cut| cut == at.to_string()) {
            std::process::exit(99);
        }
    }
}

/// Undoes as much of `record` as was done, newest first. The pairing's
/// files go back as they are NOW (voices, the device list).
fn rollback(data: &Path, record: &Record) -> anyhow::Result<()> {
    // The ARC workers stop first: one holder of the key.
    if record.installed {
        daemon::remove_service()?;
    }
    if let Some(mut registry) = Registry::load(data).map_err(|err| anyhow!(err))? {
        for id in &record.backends {
            registry.remove(id);
        }
        // Back to a machine without a registry, when that is all that is left.
        let only_root = registry.backends.len() == 1 && Some(&registry.backends[0].id) == record.root.as_ref();
        if registry.backends.is_empty() || only_root {
            let _ = std::fs::remove_file(backends::registry_path(data));
        } else {
            registry.save(data).map_err(|err| anyhow!(err))?;
        }
    }
    if !record.backends.is_empty() && runner_core::host::daemon_pid(data).is_some() {
        // Until the host has read the registry it may still start a worker.
        std::thread::sleep(runner::machine::LAYOUT_CHECK + Duration::from_secs(2));
    }
    let deadline = Instant::now() + START_WAIT;
    for id in &record.backends {
        let worker = backends::backend_dir(data, id).join(backends::WORKER_PIDFILE);
        while let Some(pid) = runner_core::host::live_pid(&worker) {
            if Instant::now() >= deadline {
                bail!("backend `{id}` still runs (pid {pid}): stop the daemon, then `arcd migrate --rollback`");
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    if let Some(link) = &record.link {
        if link.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink()) {
            std::fs::remove_file(link).with_context(|| format!("remove {}", link.display()))?;
        }
    }
    for (from, aside) in record.moved.iter().rev() {
        if aside.symlink_metadata().is_ok() && from.symlink_metadata().is_err() {
            std::fs::rename(aside, from).with_context(|| format!("put {} back", from.display()))?;
        }
    }
    for id in &record.devices {
        let (here, old) = (Store::of(data, id), Store::of(&record.legacy, id));
        if here.load().is_ok() && old.dir().is_dir() {
            copy_tree(here.dir(), old.dir(), &|_| false).with_context(|| format!("copy {} back", here.dir().display()))?;
        }
        old.load().map_err(|err| anyhow!("the older arcd's pairing does not load: {err}"))?;
        here.remove().with_context(|| format!("remove {}", here.dir().display()))?;
    }
    if record.service {
        start_old()?;
    }
    let _ = std::fs::remove_file(data.join(RECORD));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_service_names_its_data_and_binary() {
        let unit = "[Service]\nExecStart=/home/u/.local/bin/arcd daemon\nEnvironment=ARCD_DATA_DIR=/home/u/.local/share/arcd\n";
        let plist = "<array><string>/opt/arcd</string><string>daemon</string></array>\n<dict><key>ARCD_DATA_DIR</key><string>/Users/u/arcd</string></dict>";
        assert_eq!(service_env(unit, "ARCD_DATA_DIR"), Some("/home/u/.local/share/arcd".into()));
        assert_eq!(service_exe(unit), Some("/home/u/.local/bin/arcd".into()));
        assert_eq!(service_env(plist, "ARCD_DATA_DIR"), Some("/Users/u/arcd".into()));
        assert_eq!(service_exe(plist), Some("/opt/arcd".into()));
        assert_eq!(service_env("[Service]\n", "ARCD_DATA_DIR"), None);
    }

    #[test]
    fn models_are_shared_once_and_nothing_is_replaced() {
        let dir = std::env::temp_dir().join(format!("exp-cli-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (old, new) = (dir.join("old/talk"), dir.join("new/talk"));
        for (path, text) in [
            (old.join("models/stt.gguf"), "stt"),
            (old.join("models/tts.gguf"), "old tts"),
            (old.join("models/x.gguf.part"), "half"),
            (old.join("crispasr-1/lib.so"), "lib"),
            (old.join("gpu.txt"), "cuda"),
            (new.join("models/tts.gguf"), "new tts"),
        ] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        share_models(&old, &new);
        let read = |path: &str| std::fs::read_to_string(new.join(path)).ok();
        assert_eq!(read("models/stt.gguf").as_deref(), Some("stt"));
        assert_eq!(read("models/tts.gguf").as_deref(), Some("new tts"));
        assert_eq!(read("crispasr-1/lib.so").as_deref(), Some("lib"));
        assert_eq!(read("models/x.gguf.part"), None);
        assert_eq!(read("gpu.txt"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
