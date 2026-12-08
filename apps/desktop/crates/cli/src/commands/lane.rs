//! #EXP-2582 `exponential lane` — the device job queue's client
//! (`coding::lane_queue`, `packages/eagent/fixtures/lanes.json`).
//! `scripts/lanes/lane.sh` asks through it while it is on the machine:
//!
//! - `lane ask <class> --job <id> --owner <o> --pid <p> [--session <id>]`
//!   prints `granted <slot>`, `queued <place>` (exit 10) or `refused disk`
//!   (exit 75, lane.sh's disk refusal);
//! - `lane state --job <id>` settles the queue and prints `holding <slot>`,
//!   `waiting <place>` or `gone` (exit 11);
//! - `lane release --job <id>`;
//! - `lane status [--json]` prints holders and waiters.
//!
//! Every call settles the queue first, so it moves with or without a host.

use std::path::PathBuf;
use std::process::ExitCode;

use coding::lane_queue;
use coding::lane_queue::lanes::{AskResult, LaneClass, LaneJob};

use super::{reject_unknown_flags, take_flag, take_value, CommandResult};

const USAGE: &str = "usage: exponential lane ask <ios|android|heavy|light> --job <id> --owner <name> --pid <pid> [--session <id>] | state --job <id> | release --job <id> | status [--json]";

/// Where builds land: `$CARGO_TARGET_DIR`, else the working directory (the
/// disk lane.sh's floor reads).
fn build_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn run(args: &[String]) -> CommandResult {
    let mut args = args.to_vec();
    let verb = if args.is_empty() { String::new() } else { args.remove(0) };
    let dir = lane_queue::queue_dir();
    let build = build_dir();
    match verb.as_str() {
        "ask" => {
            let class = if args.is_empty() { String::new() } else { args.remove(0) };
            let class = LaneClass::ALL
                .into_iter()
                .find(|known| known.as_str() == class)
                .ok_or_else(|| anyhow::anyhow!("{USAGE}"))?;
            let id = take_value(&mut args, "--job").ok_or_else(|| anyhow::anyhow!("{USAGE}"))?;
            let owner = take_value(&mut args, "--owner").unwrap_or_else(|| id.clone());
            let pid: u32 = take_value(&mut args, "--pid").and_then(|pid| pid.parse().ok()).ok_or_else(|| anyhow::anyhow!("{USAGE}"))?;
            let session_id = take_value(&mut args, "--session").filter(|id| !id.is_empty() && id != "-");
            reject_unknown_flags(&args)?;
            match lane_queue::ask(&dir, &build, LaneJob { id, class, session_id, owner, pid })? {
                AskResult::Granted(_) => {
                    let state = lane_queue::tick(&dir, &build)?;
                    let slot = state.holders.iter().find(|h| h.job.pid == pid && h.job.class == class).map(|h| h.slot).unwrap_or(1);
                    println!("granted {slot}");
                    Ok(ExitCode::SUCCESS)
                }
                AskResult::Queued(place) => {
                    println!("queued {place}");
                    Ok(ExitCode::from(10))
                }
                AskResult::Refused(_) => {
                    println!("refused disk");
                    Ok(ExitCode::from(75))
                }
            }
        }
        "state" => {
            let id = take_value(&mut args, "--job").ok_or_else(|| anyhow::anyhow!("{USAGE}"))?;
            reject_unknown_flags(&args)?;
            let state = lane_queue::tick(&dir, &build)?;
            match lane_queue::position(&state, &id) {
                Some(Ok(slot)) => {
                    println!("holding {slot}");
                    Ok(ExitCode::SUCCESS)
                }
                Some(Err(place)) => {
                    println!("waiting {place}");
                    Ok(ExitCode::from(10))
                }
                None => {
                    println!("gone");
                    Ok(ExitCode::from(11))
                }
            }
        }
        "release" => {
            let id = take_value(&mut args, "--job").ok_or_else(|| anyhow::anyhow!("{USAGE}"))?;
            reject_unknown_flags(&args)?;
            lane_queue::release(&dir, &build, &id)?;
            Ok(ExitCode::SUCCESS)
        }
        "status" => {
            let json = take_flag(&mut args, "--json");
            reject_unknown_flags(&args)?;
            let state = lane_queue::tick(&dir, &build)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&state)?);
                return Ok(ExitCode::SUCCESS);
            }
            let now = chrono::Utc::now().timestamp_millis();
            let age = |since: i64| format!("{}m", ((now - since).max(0) / 60_000));
            for class in LaneClass::ALL {
                for holder in state.holders.iter().filter(|h| h.job.class == class) {
                    let session = holder.job.session_id.as_deref().unwrap_or("-");
                    println!("{} slot {}: {} (session {session}, pid {}) for {}", class.as_str(), holder.slot, holder.job.owner, holder.job.pid, age(holder.since));
                }
                let mut line: Vec<_> = state.waiters.iter().filter(|w| w.job.class == class).collect();
                line.sort_by_key(|w| w.ticket);
                for (place, waiter) in line.iter().enumerate() {
                    let session = waiter.job.session_id.as_deref().unwrap_or("-");
                    println!("{} waiting {}: {} (session {session}, pid {}) for {}", class.as_str(), place + 1, waiter.job.owner, waiter.job.pid, age(waiter.since));
                }
            }
            if let Some(why) = lane_queue::saturated(&build) {
                println!("saturated: {}", serde_json::to_value(why)?.as_str().unwrap_or_default());
            }
            Ok(ExitCode::SUCCESS)
        }
        _ => anyhow::bail!("{USAGE}"),
    }
}
