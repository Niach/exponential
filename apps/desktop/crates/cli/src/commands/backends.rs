//! #EXP-2751: `exponential backends add|list|remove` — the machine's backends
//! (`<data>/backends.json`, [`runner_core::backends::Registry`]). A running
//! daemon picks a change up within seconds ([`runner::machine`]): one root
//! backend runs in its process as ever, several run as one worker process
//! each.

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail};
use runner_core::backends::{self, AgentPolicy, Entry, Kinds, Registry};

use super::{take_value, CommandResult};
use crate::context;

/// The backend kinds this binary runs.
pub fn kinds() -> Kinds {
    Kinds::new(vec![
        Arc::new(runner::exponential_kind::ExponentialKind),
        Arc::new(super::arc::kind()),
        Arc::new(runner::local_kind::LocalKind::default().with_tools(Arc::new(arcos_tools))),
    ])
}

/// #AOS-5: on arcOS a Local desktop's agent can save a screen as an app.
fn arcos_tools() -> Option<elocal::runs::HostTools> {
    backend_arc::save_app::on_arcos().then(|| elocal::runs::HostTools {
        provider: Arc::new(backend_arc::save_app::SaveApp),
        note: "Asked to keep or make a small screen as an app: save_app.".into(),
    })
}

const USAGE: &str = "\
Usage:
  exponential backends list
  exponential backends add <kind> [--id <id>] [--agents <agent>=<login>[,<login>…]]… <kind flags>
  exponential backends remove <id>

Kinds:
";

pub fn run(args: &[String]) -> CommandResult {
    match args.first().map(String::as_str) {
        Some("list") | None => list(),
        Some("add") => add(&args[1..]),
        Some("remove") => remove(&args[1..]),
        Some("help" | "--help" | "-h") => {
            print_usage();
            Ok(ExitCode::SUCCESS)
        }
        Some(other) => {
            eprintln!("Unknown subcommand `{other}`.\n");
            print_usage();
            Ok(ExitCode::from(2))
        }
    }
}

fn print_usage() {
    print!("{USAGE}");
    for kind in kinds().iter() {
        println!("  {:<12} {}", kind.name(), kind.usage());
    }
}

fn list() -> CommandResult {
    let data_dir = context::data_dir();
    let kinds = kinds();
    // #AOS-1: what the daemon hosts: the registry's plus the local backend.
    let registry = kinds.hosted(&Registry::load(&data_dir).map_err(|err| anyhow!(err))?.unwrap_or_default());
    for entry in &registry.backends {
        let what = kinds.get(&entry.kind).map_or_else(|| "(not runnable by this build)".to_string(), |kind| kind.describe(entry));
        let dir = Registry::data_dir_of(entry, &data_dir);
        let worker = backends::backend_dir(&data_dir, &entry.id).join(backends::WORKER_PIDFILE);
        let state = match runner_core::host::live_pid(&worker) {
            Some(pid) => format!("running (pid {pid})"),
            None if registry.backends.len() == 1 && entry.root && runner_core::host::daemon_pid(&data_dir).is_some() => {
                "running (in the daemon)".to_string()
            }
            None => "stopped".to_string(),
        };
        println!("{}{}  {}  {}", entry.id, if entry.root { " (root)" } else { "" }, entry.kind, what);
        println!("    agents: {}  data: {}  {state}", entry.agents.summary(), dir.display());
    }
    Ok(ExitCode::SUCCESS)
}

fn add(args: &[String]) -> CommandResult {
    let mut args = args.to_vec();
    let Some(kind_name) = (!args.is_empty()).then(|| args.remove(0)).filter(|name| !name.starts_with('-')) else {
        print_usage();
        return Ok(ExitCode::from(2));
    };
    let kinds = kinds();
    let kind = kinds
        .get(&kind_name)
        .ok_or_else(|| anyhow!("unknown backend kind `{kind_name}` (this build runs: {})", kinds.names().join(", ")))?;
    let id = take_value(&mut args, "--id");
    let mut agents = AgentPolicy::default();
    while let Some(spec) = take_value(&mut args, "--agents") {
        agents.parse_spec(&spec).map_err(|err| anyhow!(err))?;
    }
    let data_dir = context::data_dir();
    let config = kind.configure(&data_dir, &args).map_err(|err| anyhow!(err))?;
    let (id, new) = register(&data_dir, kind.as_ref(), config, id, agents)?;
    if kind_name == "arc" {
        super::arc::turn_on(&data_dir);
    }
    if new {
        picked_up(&data_dir, &id, None);
    }
    if kind_name == "arc" {
        super::arc::say_connected(&data_dir, &id);
    }
    Ok(ExitCode::SUCCESS)
}

/// Adds a configured backend to the machine's registry: its id, and whether
/// it is new (`false` = a backend it already had took the new pairing, and
/// the running daemon was asked about it already).
pub fn register(data_dir: &Path, kind: &dyn backends::Kind, config: serde_json::Value, id: Option<String>, agents: AgentPolicy) -> anyhow::Result<(String, bool)> {
    let kinds = kinds();
    let mut registry = Registry::load(data_dir).map_err(|err| anyhow!(err))?.unwrap_or_default();
    if registry.backends.is_empty() {
        // The install this machine already runs becomes the root backend: its
        // data stays where it is, nothing moves.
        // Beside another kind that is only the account the daemon serves
        // here: pairing an ARC never makes a device of a desktop app's account.
        let served = kind.may_be_root() || daemon_serves(data_dir);
        let adopted = runner::machine::adopt_root(data_dir, &kinds, &[]).filter(|root| !(root.kind == kind.name() && kind.same(&root.config, &config)));
        if let Some(root) = adopted.filter(|_| served) {
            println!("Registered this machine's current account as backend `{}` (its data stays in place).", root.id);
            registry.add(root).map_err(|err| anyhow!(err))?;
        }
    }
    if let Some((old, new)) = configured_again(&mut registry, kind, data_dir, config.clone())? {
        registry.save(data_dir).map_err(|err| anyhow!(err))?;
        // The old one's worker uses its data until the daemon restarts it.
        let worker = backends::backend_dir(data_dir, &new.id).join(backends::WORKER_PIDFILE);
        let before = runner_core::host::live_pid(&worker);
        println!("Backend `{}` takes the new pairing: {}.", new.id, kind.describe(&new));
        let answered = picked_up(data_dir, &new.id, before);
        // A worker still on the old pairing writes into its folder again.
        if before.is_none() || answered {
            kind.removed(&old, data_dir);
        }
        return Ok((new.id, false));
    }
    // #AOS-1: the implicit kinds' ids (`local`) are taken too.
    let hosted = kinds.hosted(&registry);
    let taken = hosted.ids();
    let id = match id {
        Some(id) if !backends::valid_id(&id) => bail!("`{id}` is not a backend id (1–32 of a-z, 0-9 and -)"),
        Some(id) if taken.contains(&id.as_str()) => bail!("a backend `{id}` is already registered"),
        Some(id) => id,
        None => backends::free_id(&kind.suggest_id(&config), &taken),
    };
    let entry = Entry {
        id: id.clone(),
        kind: kind.name().to_string(),
        config,
        agents,
        added_at: Some(chrono::Utc::now().to_rfc3339()),
        // The machine's first account keeps its data at the top.
        root: kind.may_be_root() && !runner::machine::has_account(&kinds, &registry),
        adopted: false,
    };
    let summary = kind.describe(&entry);
    registry.add(entry).map_err(|err| anyhow!(err))?;
    registry.save(data_dir).map_err(|err| anyhow!(err))?;
    println!("Added backend `{id}`: {summary}.");
    Ok((id, true))
}

/// `config` is a backend `registry` has already ([`backends::Kind::same`]):
/// the kind's new pairing takes the old one's place under its id, agents and
/// root (#ARC-72: the phone keeps only the new one), and `registry` is
/// changed: (old, new). Or the kind refuses a second one: `Err`. `None` = a
/// new backend.
fn configured_again(
    registry: &mut Registry,
    kind: &dyn backends::Kind,
    data_dir: &Path,
    config: serde_json::Value,
) -> anyhow::Result<Option<(Entry, Entry)>> {
    let Some(at) = registry.backends.iter().position(|entry| entry.kind == kind.name() && kind.same(&entry.config, &config)) else {
        return Ok(None);
    };
    let old = registry.backends[at].clone();
    let new = Entry { config, added_at: Some(chrono::Utc::now().to_rfc3339()), ..old.clone() };
    if !kind.configured_again(data_dir, &old, &new) {
        bail!("that backend is already registered as `{}`", old.id);
    }
    registry.backends[at] = new.clone();
    Ok(Some((old, new)))
}

/// After `backends add`: whether the running daemon runs backend `id`'s
/// worker on the new entry (another pid than `before`), said either way.
/// No daemon: how to start one (`false`).
fn picked_up(data_dir: &Path, id: &str, before: Option<u32>) -> bool {
    if runner_core::host::daemon_pid(data_dir).is_none() {
        println!("{}", daemon_hint(data_dir));
        return false;
    }
    let worker = backends::backend_dir(data_dir, id).join(backends::WORKER_PIDFILE);
    if worker_restarts(&worker, before) {
        println!("The running daemon answers it now.");
        true
    } else {
        println!("The running daemon has not picked it up: restart it (`{}`).", super::daemon::restart_hint());
        false
    }
}

/// Waits for the daemon to restart the worker whose pidfile is `pidfile`
/// (another pid than `before`): a little longer than its registry check
/// and a worker's stop take.
fn worker_restarts(pidfile: &Path, before: Option<u32>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(90);
    while Instant::now() < deadline {
        if runner_core::host::live_pid(pidfile).is_some_and(|pid| Some(pid) != before) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

/// Whether this machine's daemon runs (or its service is installed).
fn daemon_serves(data_dir: &Path) -> bool {
    runner_core::host::daemon_pid(data_dir).is_some() || super::daemon::service_installed()
}

/// The account the daemon serves here, as the root entry `registry` lacks.
pub fn served_root(data_dir: &Path, registry: &Registry) -> anyhow::Result<Option<Entry>> {
    let kinds = kinds();
    if runner::machine::has_account(&kinds, registry) || !daemon_serves(data_dir) {
        return Ok(None);
    }
    Ok(runner::machine::adopt_root(data_dir, &kinds, &registry.ids()))
}

/// #EXP-2939: whether the machine's daemon serves `account` from the
/// machine's own data dir, the account registered as its root backend where
/// it has none. A further account isn't: its backend has a dir of its own.
pub fn serve(data_dir: &Path, account: &api::Account) -> anyhow::Result<bool> {
    let kinds = kinds();
    // Never beside the host registering the same sign-in.
    let _lock = api::accounts::sign_in_lock(data_dir)?;
    let mut registry = Registry::load(data_dir).map_err(|err| anyhow!(err))?.unwrap_or_default();
    // An adopted root whose account signed out follows the sign-in.
    runner::machine::follow(data_dir, &kinds, &mut registry);
    if !runner::machine::has_account(&kinds, &registry) {
        let config = runner::exponential_kind::config_of(account);
        let kind = runner::exponential_kind::ExponentialKind;
        let mut taken = registry.ids();
        taken.push(runner::local_kind::KIND);
        let id = backends::free_id(&runner_core::backends::Kind::suggest_id(&kind, &config), &taken);
        let root = Entry {
            id,
            kind: runner::exponential_kind::KIND.to_string(),
            config,
            agents: Default::default(),
            added_at: Some(chrono::Utc::now().to_rfc3339()),
            root: true,
            adopted: true,
        };
        registry.add(root).map_err(|err| anyhow!(err))?;
        registry.save(data_dir).map_err(|err| anyhow!(err))?;
    }
    Ok(registry.backends.iter().any(|entry| {
        entry.root && entry.kind == runner::exponential_kind::KIND && entry.config_str(runner::exponential_kind::ACCOUNT_ID) == Some(&account.id)
    }))
}

/// What `daemon install` (and a sign-in: `login`, the tray's) is about to run. A machine
/// whose registry holds only other kinds (an ARC) needs no Exponential
/// account; one that is signed in by now becomes the root backend beside
/// them. With no backend registered the daemon adopts the sign-in itself.
pub fn prepare_install(data_dir: &Path) -> anyhow::Result<()> {
    let kinds = kinds();
    if let Some(root) = runner::machine::adopt_sign_in(data_dir, &kinds).map_err(|err| anyhow!(err))? {
        println!("Registered this machine's account as backend `{}`.", root.id);
        return Ok(());
    }
    let registry = Registry::load(data_dir).map_err(|err| anyhow!(err))?.unwrap_or_default();
    let unserved = !registry.backends.is_empty() && !runner::machine::has_account(&kinds, &registry);
    if unserved && !api::accounts::AuthStore::load(data_dir.to_path_buf()).signed_in_accounts().is_empty() {
        // Signed in, but to which one (several accounts)?
        if let Err(err) = context::load() {
            eprintln!("No Exponential account runs in the daemon: {err:#}");
        }
    }
    Ok(())
}

/// Whether a running daemon serves `account_id`, or does within seconds: it
/// adopts and follows a sign-in as [`runner::machine::layout`] does.
pub fn serves(data_dir: &Path, account_id: &str) -> bool {
    let kinds = kinds();
    let mut entries = Registry::load(data_dir).ok().flatten().unwrap_or_default().backends;
    if entries.is_empty() {
        entries.extend(runner::machine::adopt_root(data_dir, &kinds, &[]));
    }
    entries.into_iter().any(|entry| {
        let entry = kinds.get(&entry.kind).and_then(|kind| kind.follow(&entry, data_dir)).unwrap_or(entry);
        entry.config_str(runner::exponential_kind::ACCOUNT_ID) == Some(account_id)
    })
}

/// Takes a backend out of the registry, waits for its worker to end and
/// forgets what its kind keeps.
pub fn unregister(data_dir: &Path, id: &str) -> anyhow::Result<Entry> {
    let mut registry = Registry::load(data_dir)
        .map_err(|err| anyhow!(err))?
        .ok_or_else(|| anyhow!("no backends are registered"))?;
    let entry = registry.remove(id).ok_or_else(|| anyhow!("no backend `{id}` is registered"))?;
    registry.save(data_dir).map_err(|err| anyhow!(err))?;
    // Its worker goes within seconds (the host reads the registry).
    let worker = backends::backend_dir(data_dir, id).join(backends::WORKER_PIDFILE);
    let deadline = Instant::now() + Duration::from_secs(90);
    while runner_core::host::live_pid(&worker).is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
    }
    if let Some(kind) = kinds().get(&entry.kind) {
        kind.removed(&entry, data_dir);
    }
    Ok(entry)
}

fn remove(args: &[String]) -> CommandResult {
    let Some(id) = args.first().filter(|id| !id.starts_with('-')) else {
        bail!("usage: exponential backends remove <id>");
    };
    let data_dir = context::data_dir();
    let entry = unregister(&data_dir, id)?;
    println!("Removed backend `{id}`.");
    // #AOS-1: with nothing left the daemon adopts the machine's sign-in again.
    let empty = Registry::load(&data_dir).ok().flatten().is_none_or(|registry| registry.backends.is_empty());
    if entry.root && empty && runner::machine::adopt_root(&data_dir, &kinds(), &[]).is_some() {
        println!("This machine is still signed in to Exponential: the daemon serves that account again as its root (sign out to stop it).");
    }
    if !entry.root {
        // Nobody runs there any more who would clean up the opened chat files.
        let dir = backends::backend_dir(&data_dir, id);
        if !api::chat_files::wipe_all(&dir) && !api::chat_files::finish_soon(&dir) {
            eprintln!("{}", super::account::FILE_STILL_OPEN);
        }
        println!(
            "Its data stays in {} (delete it once nothing there is needed).",
            backends::backend_dir(&data_dir, id).display()
        );
    }
    println!("{}", daemon_hint(&data_dir));
    Ok(ExitCode::SUCCESS)
}

fn daemon_hint(data_dir: &Path) -> &'static str {
    if runner_core::host::daemon_pid(data_dir).is_some() {
        "The running daemon picks this up within seconds."
    } else {
        "Start the daemon (`exponential daemon`, or `exponential daemon install`) to run it."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, kind: &str) -> Entry {
        Entry {
            id: id.to_string(),
            kind: kind.to_string(),
            config: serde_json::json!({}),
            agents: AgentPolicy::default(),
            added_at: None,
            root: false,
            adopted: false,
        }
    }

    /// An ARC paired first leaves the top of the data dir to the first
    /// Exponential account.
    #[test]
    fn only_an_account_takes_the_root() {
        let kinds = kinds();
        let mut registry = Registry::default();
        registry.add(entry("arc", "arc")).unwrap();
        assert!(!runner::machine::has_account(&kinds, &registry));
        registry.add(entry("home", runner::exponential_kind::KIND)).unwrap();
        assert!(runner::machine::has_account(&kinds, &registry));
    }

    /// #EXP-2939: what the desktop app registers when it brings the service.
    #[test]
    fn the_apps_account_becomes_the_root_and_a_second_one_does_not() {
        let dir = std::env::temp_dir().join(format!("exp-cli-serve-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let account = |id: &str| -> api::Account {
            serde_json::from_value(serde_json::json!({"id": id, "instanceUrl": "https://x.test", "userId": "u", "email": format!("{id}@x.test")})).unwrap()
        };
        let mut arc = Registry::default();
        arc.add(entry("a1", "arc")).unwrap();
        arc.save(&dir).unwrap();
        assert!(serve(&dir, &account("a1")).unwrap());
        assert!(serve(&dir, &account("a1")).unwrap(), "again changes nothing");
        assert!(!serve(&dir, &account("a2")).unwrap(), "the app stays the second account's device");
        let registry = Registry::load(&dir).unwrap().unwrap();
        assert_eq!(registry.backends.len(), 2);
        let root = registry.backends.iter().find(|entry| entry.root).unwrap();
        assert!(root.adopted && root.id != "a1", "its id is free beside the ARC's: {}", root.id);
        // The app asks the same question before it names the device.
        api::device_identity::cli_device_id(&dir);
        assert_eq!(runner::computer::served_dir(&dir, "a1"), Some(dir.clone()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// #ARC-72: the same phone pairs this computer again. The phone keeps
    /// only the new pairing, so it replaces the old one under its id, with
    /// the old one's agent, voices and who answers; refusing it ("already
    /// registered") left the phone with a computer that never answered.
    #[test]
    fn the_same_phone_paired_again_replaces_its_pairing() {
        let dir = std::env::temp_dir().join(format!("exp-cli-repair-{}", uuid::Uuid::new_v4().simple()));
        let arc = super::super::arc::kind();
        let config = |device: &str| serde_json::json!({"device": device, "user": "ab".repeat(32), "name": "desk", "agent": "codex"});
        let (d1, d2) = ("11".repeat(32), "22".repeat(32));
        let old = backend_arc::store::Store::of(&dir, &d1);
        old.save_seed(&[1; 32]).unwrap();
        for (name, text) in [("agent.json", "{}"), ("answers.json", "{}"), ("voices/v1/meta.json", "{}")] {
            std::fs::create_dir_all(old.file(name).parent().unwrap()).unwrap();
            std::fs::write(old.file(name), text).unwrap();
        }
        let mut registry = Registry::default();
        registry.add(Entry { config: config(&d1), agents: AgentPolicy::default(), ..entry("arc", "arc") }).unwrap();

        let (was, now) = configured_again(&mut registry, &arc, &dir, config(&d2)).unwrap().expect("the same phone");
        assert_eq!((was.id.as_str(), now.id.as_str()), ("arc", "arc"));
        assert_eq!(registry.backends.len(), 1);
        assert_eq!(registry.backends[0].config_str("device"), Some(d2.as_str()));
        let new = backend_arc::store::Store::of(&dir, &d2);
        for kept in ["agent.json", "answers.json", "voices/v1/meta.json"] {
            assert!(new.file(kept).is_file(), "{kept} goes on with the new pairing");
        }
        assert!(!new.file("identity").exists(), "the old identity stays the old pairing's");
        // Another phone's user is another backend.
        let other = serde_json::json!({"device": "33".repeat(32), "user": "cd".repeat(32)});
        assert!(configured_again(&mut registry, &arc, &dir, other).unwrap().is_none());
        // A kind that registers a backend once still refuses.
        let exponential = runner::exponential_kind::ExponentialKind;
        let mut accounts = Registry::default();
        let account = serde_json::json!({"accountId": "acc-1", "email": "me@example.org"});
        accounts.add(Entry { config: account.clone(), ..entry("home", runner::exponential_kind::KIND) }).unwrap();
        assert!(configured_again(&mut accounts, &exponential, &dir, account).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_install_without_backends_writes_nothing() {
        let dir = std::env::temp_dir().join(format!("exp-cli-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        prepare_install(&dir).unwrap();
        assert!(Registry::load(&dir).unwrap().is_none(), "the daemon adopts the sign-in itself");
        Registry::default().save(&dir).unwrap();
        prepare_install(&dir).unwrap();
        assert_eq!(Registry::load(&dir).unwrap(), Some(Registry::default()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
