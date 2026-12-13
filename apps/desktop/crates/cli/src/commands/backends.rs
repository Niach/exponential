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
    Kinds::new(vec![Arc::new(runner::exponential_kind::ExponentialKind)])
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
    let Some(registry) = Registry::load(&data_dir).map_err(|err| anyhow!(err))? else {
        println!("No backends registered: the daemon runs this machine's one signed-in account.");
        println!("Add one with `exponential backends add exponential --account <email>`.");
        return Ok(ExitCode::SUCCESS);
    };
    if registry.backends.is_empty() {
        println!("No backends registered.");
        return Ok(ExitCode::SUCCESS);
    }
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
    let mut registry = Registry::load(&data_dir).map_err(|err| anyhow!(err))?.unwrap_or_default();
    if registry.backends.is_empty() {
        // The install this machine already runs becomes the root backend: its
        // data stays where it is, nothing moves.
        if let Some(root) = legacy_root(&kinds, &config, kind.name())? {
            println!("Registered this machine's current account as backend `{}` (its data stays in place).", root.id);
            registry.add(root).map_err(|err| anyhow!(err))?;
        }
    }
    if let Some(same) = registry.backends.iter().find(|entry| entry.kind == kind.name() && kind.same(&entry.config, &config)) {
        bail!("that backend is already registered as `{}`", same.id);
    }
    let taken = registry.ids();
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
        // The machine's first backend keeps its data at the top.
        root: registry.backends.is_empty(),
    };
    let summary = kind.describe(&entry);
    registry.add(entry).map_err(|err| anyhow!(err))?;
    registry.save(&data_dir).map_err(|err| anyhow!(err))?;
    println!("Added backend `{id}`: {summary}.");
    println!("{}", daemon_hint(&data_dir));
    Ok(ExitCode::SUCCESS)
}

/// The root entry a first `backends add` registers for the account the
/// daemon runs today (the one `context::load` picks), unless that account
/// is the one being added.
fn legacy_root(kinds: &Kinds, adding: &serde_json::Value, adding_kind: &str) -> anyhow::Result<Option<Entry>> {
    let Ok(ctx) = context::load() else {
        return Ok(None);
    };
    let kind = kinds
        .get(runner::exponential_kind::KIND)
        .ok_or_else(|| anyhow!("this build cannot run the machine's current account"))?;
    let config = runner::exponential_kind::config_of(&ctx.account);
    if adding_kind == kind.name() && kind.same(&config, adding) {
        return Ok(None);
    }
    Ok(Some(Entry {
        id: backends::free_id(&kind.suggest_id(&config), &[]),
        kind: kind.name().to_string(),
        config,
        agents: AgentPolicy::default(),
        added_at: Some(chrono::Utc::now().to_rfc3339()),
        root: true,
    }))
}

fn remove(args: &[String]) -> CommandResult {
    let Some(id) = args.first().filter(|id| !id.starts_with('-')) else {
        bail!("usage: exponential backends remove <id>");
    };
    let data_dir = context::data_dir();
    let mut registry = Registry::load(&data_dir)
        .map_err(|err| anyhow!(err))?
        .ok_or_else(|| anyhow!("no backends are registered"))?;
    let entry = registry.remove(id).ok_or_else(|| anyhow!("no backend `{id}` is registered"))?;
    registry.save(&data_dir).map_err(|err| anyhow!(err))?;
    // Its worker goes within seconds (the host reads the registry).
    let worker = backends::backend_dir(&data_dir, id).join(backends::WORKER_PIDFILE);
    let deadline = Instant::now() + Duration::from_secs(90);
    while runner_core::host::live_pid(&worker).is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
    }
    if let Some(kind) = kinds().get(&entry.kind) {
        kind.removed(&entry, &data_dir);
    }
    println!("Removed backend `{id}`.");
    if !entry.root {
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
