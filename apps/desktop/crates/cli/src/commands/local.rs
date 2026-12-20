//! #AOS-1: `exponential local run` — a session on this computer's own
//! agents, with no Exponential account: it is queued on the current Local
//! desktop (`elocal`, made on first use) and runs on the machine's account
//! store (the CLIs' own logins linked in place). The daemon's local backend
//! runs it when it holds the desktop; otherwise this command does, and
//! prints the agent's replies until its turn ends.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context as _};
use serde_json::Value;

use super::{reject_unknown_flags, take_value, CommandResult};
use crate::context;

const USAGE: &str = "\
Usage:
  exponential local run [--agent claude|codex] [--account <profile id>] [--model <model>] <prompt…>
";

/// How long a turn may take before the command stops waiting (the session
/// keeps running in the daemon).
const TURN_WAIT: Duration = Duration::from_secs(30 * 60);

pub fn run(args: &[String]) -> CommandResult {
    match args.first().map(String::as_str) {
        Some("run") => run_session(&args[1..]),
        _ => {
            print!("{USAGE}");
            Ok(ExitCode::from(2))
        }
    }
}

fn run_session(args: &[String]) -> CommandResult {
    let mut args = args.to_vec();
    let agent = take_value(&mut args, "--agent");
    let account = take_value(&mut args, "--account");
    let model = take_value(&mut args, "--model");
    if let Some(agent) = &agent {
        if eagent::agent::CodingAgent::parse(agent).is_none() {
            bail!("`{agent}` is not an agent here (claude, codex)");
        }
    }
    reject_unknown_flags(&args)?;
    let prompt = args.join(" ");
    if prompt.trim().is_empty() {
        print!("{USAGE}");
        return Ok(ExitCode::from(2));
    }
    let data_dir = context::data_dir();
    let desktops = elocal::Desktops::open(data_dir.join("desktops")).context("open the Local desktops")?;
    let id = desktops
        .current()
        .map(str::to_string)
        .or_else(|| desktops.active().first().map(|entry| entry.id.clone()))
        .ok_or_else(|| anyhow!("this machine has no Local desktop"))?;
    let desktop = Arc::new(desktops.open_desktop(&id).map_err(|err| anyhow!(err))?);
    // Runs here unless the daemon (or an app) holds the desktop already.
    let store = coding::agent_profiles::store(&data_dir);
    elocal::runs::link_cli_logins(&store);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let runs = match elocal::runs::LocalRuns::start_first_cli(Arc::clone(&desktop), cwd, &store) {
        Some(runs) => Some(runs.map_err(|err| anyhow!(err))?),
        None => bail!("No agent can run here: install Claude Code or Codex."),
    };
    let mut send = api::sessions::SendInput::default();
    send.team_id = Some(desktop.executor.team_id().to_string());
    send.text = Some(prompt);
    send.cli = agent;
    send.account = account;
    send.model = model;
    let session_id = api::sessions::send(&desktop.client(), &send).map_err(|err| anyhow!(err.user_message()))?.session_id;
    eprintln!("Session {session_id} on the Local desktop “{}”.", desktop.entry.name);
    let code = follow(&desktop, &session_id);
    if let Some(runs) = runs {
        runs.stop_all();
    }
    code
}

/// Prints the session's agent and system messages as they land, until its
/// turn ends (idle again with a reply) or its start failed.
fn follow(desktop: &elocal::LocalDesktop, session_id: &str) -> CommandResult {
    let started = Instant::now();
    let mut printed: Vec<String> = Vec::new();
    let mut replied = false;
    let mut busy_seen = false;
    while started.elapsed() < TURN_WAIT {
        std::thread::sleep(Duration::from_millis(500));
        let mut rows: Vec<_> = desktop
            .store
            .rows("messages")
            .map_err(|err| anyhow!(err))?
            .into_iter()
            .filter(|row| row.get("session_id").and_then(Value::as_str) == Some(session_id))
            .collect();
        rows.sort_by(|a, b| a.get("created_at").and_then(Value::as_str).cmp(&b.get("created_at").and_then(Value::as_str)));
        for row in rows {
            let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let kind = row.get("author_kind").and_then(Value::as_str).unwrap_or_default();
            if kind == "user" || printed.contains(&id) {
                continue;
            }
            let body = row.get("body").and_then(Value::as_str).unwrap_or_default();
            if body.trim().is_empty() {
                continue;
            }
            printed.push(id);
            replied |= kind == "agent";
            println!("{body}");
        }
        let session = desktop.store.row("sessions", session_id).map_err(|err| anyhow!(err))?.unwrap_or_default();
        let busy = session.get("busy").and_then(Value::as_bool).unwrap_or(false);
        busy_seen |= busy;
        let failed = session.get("blocked").and_then(|blocked| blocked.get("kind")).and_then(Value::as_str) == Some("start_failed");
        if failed {
            return Ok(ExitCode::from(1));
        }
        if busy_seen && !busy && replied {
            return Ok(ExitCode::SUCCESS);
        }
    }
    eprintln!("Still running after {} minutes: it goes on in the daemon.", TURN_WAIT.as_secs() / 60);
    Ok(ExitCode::SUCCESS)
}
