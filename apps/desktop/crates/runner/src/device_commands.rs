//! #EXP-2749: the device commands both hosts run the same way (EXP-481's
//! `device_commands`, pulled on the heartbeat): the daemon's
//! `run_device_command` and the desktop's (`ui::device_sync`) dispatch here
//! for every kind whose work does not depend on the host. What does (a
//! sign-in's terminal tab, the update click, a clone) stays with its host.
//!
//! A long command runs on its OWN thread and completes itself; the host's
//! claim set ([`Claims`]) makes a redelivered id a no-op while it runs (a
//! pending row rides every heartbeat until `completeCommand` lands).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The command ids this process runs right now.
pub type Claims = Arc<Mutex<HashSet<String>>>;

/// What became of a command.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Answered on the spot: the host completes it with this.
    Now(bool, String),
    /// Its own thread runs it and completes it.
    Spawned,
    /// This process runs it already (a redelivery): nothing, not even a
    /// completion.
    AlreadyRunning,
}

/// Claim `id`; `false` = this process is already running it, so the caller
/// does NOTHING. A poisoned lock refuses too: it must not start work in a
/// loop.
pub fn claim(claims: &Mutex<HashSet<String>>, id: &str) -> bool {
    match claims.lock() {
        Ok(mut claims) => claims.insert(id.to_string()),
        Err(_) => false,
    }
}

/// Release a finished command's claim.
pub fn release(claims: &Mutex<HashSet<String>>, id: &str) {
    if let Ok(mut claims) = claims.lock() {
        claims.remove(id);
    }
}

/// `devices.completeCommand`, best-effort: a completion that never lands is
/// redelivered, and the claim set keeps it from running twice meanwhile.
pub fn complete(trpc: &api::TrpcClient, command_id: &str, ok: bool, message: &str) {
    match api::devices::complete_command(trpc, command_id, ok, Some(message)) {
        Ok(true) => {}
        Ok(false) => log::warn!("completeCommand {command_id}: the row was no longer pending"),
        Err(err) => log::warn!("completeCommand {command_id} failed (redelivery retries): {err}"),
    }
}

/// Claim `command_id` and run `job` on its own thread named `thread`, which
/// completes the command with the job's answer and releases the claim.
/// A thread that could not start answers `(false, unable)` at once.
pub fn spawn_claimed(
    trpc: &Arc<api::TrpcClient>,
    claims: &Claims,
    command_id: &str,
    thread: &str,
    unable: &str,
    job: impl FnOnce() -> (bool, String) + Send + 'static,
) -> Answer {
    if !claim(claims, command_id) {
        return Answer::AlreadyRunning;
    }
    let (trpc, claimed, id) = (Arc::clone(trpc), Arc::clone(claims), command_id.to_string());
    let spawned = std::thread::Builder::new().name(thread.to_string()).spawn(move || {
        let (ok, message) = job();
        complete(&trpc, &id, ok, &message);
        release(&claimed, &id);
    });
    match spawned {
        Ok(_) => Answer::Spawned,
        Err(_) => {
            release(claims, command_id);
            Answer::Now(false, unable.to_string())
        }
    }
}

fn malformed() -> Answer {
    Answer::Now(false, "Malformed command payload.".to_string())
}

/// #EXP-1960: a writer that may not key a keyless tree of this device asked
/// it to (`sessionKeys.requestKey`): keyed like at a claim, on its own
/// thread (network).
pub fn tree_key(trpc: &Arc<api::TrpcClient>, claims: &Claims, command: &api::devices::PendingCommand) -> Answer {
    let Some(root_id) = command.payload["rootId"].as_str().map(str::to_string) else {
        return malformed();
    };
    let unable = "This machine could not key the chat.";
    spawn_claimed(trpc, claims, &command.id, "exp-tree-key", unable, move || {
        coding::sealing::ensure_tree_key(&root_id);
        let keyed = coding::sealing::tree_keyed(&root_id);
        (keyed, if keyed { "Keyed." } else { unable }.to_string())
    })
}

/// #FEED-244: one app screen painted headless and uploaded, on its own
/// thread (the first one fetches the renderer).
pub fn app_shot(trpc: &Arc<api::TrpcClient>, claims: &Claims, command: &api::devices::PendingCommand) -> Answer {
    let payload = command.payload.clone();
    spawn_claimed(trpc, claims, &command.id, "exp-app-shot", "This machine could not start the screenshot.", move || {
        match updater::app_shot::run_command(&payload) {
            Ok(result) => (true, result),
            Err(err) => (false, format!("{err:#}")),
        }
    })
}

/// #FEED-295: one side of a device-to-device transfer, on this account's
/// eNet node; its task completes the command.
pub fn file_transfer(
    transfers: Option<&steer::file_transfer::FileTransfers>,
    command: &api::devices::PendingCommand,
) -> Answer {
    match steer::file_transfer::dispatch(transfers, command) {
        None => Answer::Spawned,
        Some((ok, message)) => Answer::Now(ok, message),
    }
}

/// What a usage refresh reads and where its numbers go.
pub struct UsageRefresh {
    pub settings: coding::Settings,
    pub data_dir: PathBuf,
    /// The host's last doctor report; `None` = run one on the thread.
    pub doctor: Option<coding::DoctorReport>,
    pub usage: coding::usage_worker::UsageWorker,
    /// The beat-now flag: the numbers ride the next beat, now.
    pub check_in: Arc<AtomicBool>,
}

/// EXP-792: force one agent's usage re-read past the shared TTL (never past
/// the 429 floor — a hot refusal names when). #FEED-211: on its own thread:
/// a refresh that waits out a refresh lock must hold neither the beat nor
/// the commands behind it. EXP-808: every account PROFILE refreshes, not
/// just the device's default one.
pub fn usage_refresh(
    trpc: &Arc<api::TrpcClient>,
    claims: &Claims,
    command: &api::devices::PendingCommand,
    refresh: UsageRefresh,
) -> Answer {
    let agent = command.payload["agent"].as_str().unwrap_or_default();
    let profile = command.payload["profileId"].as_str().unwrap_or_default().to_string();
    let Some(agent) = coding::CodingAgent::parse(agent) else {
        return malformed();
    };
    let unable = "This machine could not start the usage refresh.";
    spawn_claimed(trpc, claims, &command.id, "exp-usage-refresh", unable, move || {
        let UsageRefresh { settings, data_dir, doctor, usage, check_in } = refresh;
        let report = doctor.unwrap_or_else(|| coding::run_doctor(&settings, &data_dir));
        match coding::force_collect(&data_dir, &settings, &report, agent, &profile, coding::run_registry::now_secs()) {
            Ok(payload) => {
                usage.publish(payload);
                check_in.store(true, Ordering::SeqCst);
                (true, format!("Refreshed {} usage.", agent.id()))
            }
            Err(until) => (
                false,
                format!(
                    "{} is rate-limited; try again after {}.",
                    agent.id(),
                    coding::agent_accounts::iso_from_unix_secs(until as i64).unwrap_or_else(|| until.to_string())
                ),
            ),
        }
    })
}

/// The agent CLI's own self-updater (`claude update` / `codex update`),
/// requested from the device settings dialog. Minutes of download, so its
/// own thread; live sessions keep running (their binary stays mapped). The
/// finished thread raises `doctor_soon`, so the next beat carries the new
/// version.
pub fn agent_update(
    trpc: &Arc<api::TrpcClient>,
    claims: &Claims,
    command: &api::devices::PendingCommand,
    settings: coding::Settings,
    data_dir: PathBuf,
    doctor_soon: &Arc<AtomicBool>,
) -> Answer {
    let agent = command.payload["agent"].as_str().unwrap_or_default();
    let Some(agent) = coding::CodingAgent::parse(agent) else {
        return malformed();
    };
    let doctor_soon = Arc::clone(doctor_soon);
    spawn_claimed(trpc, claims, &command.id, "exp-agent-update", "This machine could not start the updater.", move || {
        log::info!("agent update: running {} update", agent.id());
        let answer = match coding::update_agent(&settings, &data_dir, agent) {
            Ok(outcome) => (true, outcome.message()),
            Err(error) => (false, error),
        };
        log::info!("agent update ({}): {}", agent.id(), answer.1);
        doctor_soon.store(true, Ordering::SeqCst);
        answer
    })
}

/// #EXP-2248: one `model_*` command (`action` = its action) on this device:
/// `(ok, sentence)` for the completion.
pub fn model_command(data_dir: &Path, action: &str, payload: &serde_json::Value) -> (bool, String) {
    let Some(model_id) = payload["modelId"].as_str().filter(|id| !id.is_empty()) else {
        return (false, "Malformed command payload.".into());
    };
    let report = etalk_engine::device_models::report(data_dir);
    match etalk_engine::device_models::run(data_dir, action, model_id, &report) {
        Ok(done) => (true, done),
        Err(refused) => (false, refused),
    }
}

/// EXP-862 — "remove account" (`agent_profile_remove`): delete THIS
/// machine's copy of a login (its profile dir, credentials included, and
/// its index row). The account itself is untouched: no `codex logout` (it
/// would revoke the account server-wide) and nothing leaves the machine.
/// EXP-1137 — "sign out" (`agent_profile_sign_out`): the credential goes
/// the agent's own way and the row stays. Both refuse an account a live
/// run here is using (`live_accounts`, [`live_run_accounts`]). `Ok` =
/// the fresh status payload and the completion's sentence.
pub fn change_profile(
    kind: &str,
    payload: &serde_json::Value,
    data_dir: &Path,
    settings: &coding::Settings,
    report: impl FnOnce() -> coding::DoctorReport,
    live_accounts: impl FnOnce() -> Vec<(coding::CodingAgent, String, String)>,
) -> Result<(coding::AgentStatusPayload, String), String> {
    let agent = payload["agent"].as_str().unwrap_or_default();
    let profile = payload["profileId"].as_str().unwrap_or_default();
    let Some(agent) = coding::CodingAgent::parse(agent) else {
        return Err("Malformed command payload.".to_string());
    };
    let report = report();
    let live = live_accounts();
    let now = coding::run_registry::now_secs();
    if kind == "agent_profile_remove" {
        coding::agent_usage::remove_profile(data_dir, settings, &report, agent, profile, &live, now)
            .map(|(payload, _)| (payload, format!("The {} account was removed from this machine.", agent.id())))
    } else {
        coding::agent_usage::sign_out_profile(data_dir, settings, &report, agent, profile, &live, now)
            .map(|(payload, _)| (payload, format!("The {} account was signed out on this machine.", agent.id())))
    }
}

/// EXP-862 — the accounts the runs this host hosts are using right now. The
/// live session row does not carry the account, the run RECORD does
/// (`runs.json`), so the ids resolve through the registry — ONE load for
/// the whole pass, never one parse per live session. Order follows
/// `session_ids`, and a duplicated id resolves to its first record.
pub fn live_run_accounts(data_dir: &Path, session_ids: &[String]) -> Vec<(coding::CodingAgent, String, String)> {
    let records = coding::run_registry::all(data_dir);
    session_ids
        .iter()
        .filter_map(|id| records.iter().find(|record| record.session_id == *id))
        // A legacy run on the retired ambient login holds no profile.
        .filter_map(|record| Some((record.agent, record.account()?, record.session_id.clone())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claimed_id_is_never_claimed_twice_until_released() {
        let claims: Claims = Arc::default();
        assert!(claim(&claims, "c1"));
        assert!(!claim(&claims, "c1"), "a redelivery runs nothing");
        release(&claims, "c1");
        assert!(claim(&claims, "c1"));
    }

    #[test]
    fn malformed_payloads_answer_at_once() {
        let trpc = Arc::new(api::TrpcClient::new("http://127.0.0.1:9", Arc::new(api::StaticToken(String::new()))));
        let claims: Claims = Arc::default();
        let tree: api::devices::PendingCommand =
            serde_json::from_value(serde_json::json!({ "id": "c1", "kind": "tree_key", "payload": {} })).unwrap();
        assert_eq!(tree_key(&trpc, &claims, &tree), malformed());
        assert_eq!(model_command(Path::new("/nonexistent"), "download", &serde_json::json!({})), (false, "Malformed command payload.".into()));
        assert!(claims.lock().unwrap().is_empty(), "nothing claimed for a refusal");
    }
}
