//! `exponential update` (EXP-403): update now, or `--auto on|off`. The
//! engine is [`runner::self_update`] (#EXP-2749), which the daemon's loop
//! runs on its own cadence.

use std::process::ExitCode;

use anyhow::bail;

use super::{reject_unknown_flags, CommandResult};
use crate::prefs;
pub use runner::self_update::*;

pub fn run(args: &[String]) -> CommandResult {
    let mut args = args.to_vec();
    // EXP-1111: `--auto on|off` sets the persisted auto-update choice (the
    // installer's default-on, and the opt-out) instead of updating now.
    if let Some(raw) = super::take_value(&mut args, "--auto") {
        reject_unknown_flags(&args)?;
        return set_auto(&crate::context::data_dir(), &raw);
    }
    reject_unknown_flags(&args)?;
    println!("Current version: {}", crate::cli_version());
    match check_and_install()? {
        UpdateOutcome::Updated { version } => {
            println!("Updated to {version}.");
            nudge_running_daemon(&crate::context::data_dir(), &mut std::io::stdout());
            Ok(ExitCode::SUCCESS)
        }
        UpdateOutcome::UpToDate { latest } => {
            println!("Already up to date ({latest} is the latest).");
            Ok(ExitCode::SUCCESS)
        }
        UpdateOutcome::NoRelease => {
            println!("No CLI release found.");
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// `on`/`off` (plus the usual spellings) → the stored choice (pure).
fn parse_auto(raw: &str) -> Option<bool> {
    match raw.trim().to_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Some(true),
        "off" | "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

/// `exponential update --auto on|off` (bare `--auto` prints the choice).
/// Enabling on an install that never checked stamps the throttle: the binary
/// was just fetched, so the first check waits a day instead of re-asking
/// GitHub on the very next command.
fn set_auto(data_dir: &std::path::Path, raw: &str) -> CommandResult {
    if raw.trim().is_empty() {
        let state = match prefs::auto_update(data_dir) {
            Some(false) => "off",
            _ => "on",
        };
        println!("Auto-update is {state}.");
        return Ok(ExitCode::SUCCESS);
    }
    let Some(enabled) = parse_auto(raw) else {
        bail!("--auto takes on or off (got `{raw}`)");
    };
    prefs::set_auto_update(data_dir, enabled);
    if enabled && prefs::last_update_check(data_dir).is_none() {
        prefs::set_last_update_check(data_dir, prefs::now_epoch());
    }
    if enabled {
        println!(
            "Auto-update on: commands check daily, the daemon every {} minutes.",
            DAEMON_CHECK_INTERVAL_SECS / 60
        );
    } else {
        println!("Auto-update off: `exponential update` updates by hand.");
    }
    Ok(ExitCode::SUCCESS)
}

/// EXP-641: the binary on disk just changed under a running daemon, which
/// keeps executing the OLD inode until it re-execs. Restart it through its
/// service when it is idle; with live sessions (never kill an agent under a
/// user) or without a service, say what to do instead. Its own gated/
/// scheduled check would eventually get there too — but "eventually" is up
/// to 6h, and a 426-gated daemon is useless meanwhile.
///
/// FEED-36: with live sessions the daemon is asked for the update through
/// the server (`devices.requestUpdate`, best-effort — the same flag the web
/// "Update" button sets), so it parks the request itself, the machine row
/// reads "Update queued" with what holds it, and the daemon's restart rule
/// (`updater::restart`, EXP-1489) applies it instead of its 6h check.
fn nudge_running_daemon(data_dir: &std::path::Path, out: &mut impl std::io::Write) {
    use super::daemon;
    let Some(pid) = daemon::daemon_pid(data_dir) else {
        return;
    };
    let live = crate::registry::sessions_owned_by(data_dir, pid);
    if live > 0 {
        let queued = request_daemon_update();
        let _ = writeln!(out, "{}", live_sessions_notice(pid, live, queued, daemon::restart_hint()));
        return;
    }
    // A restart would cut it off. The service moves onto the new version by
    // itself, but for the worker of this computer's own agents (`local`).
    if super::arc::answers(data_dir) {
        let minutes = backend_arc::worker::LONGEST.as_secs() / 60;
        let _ = writeln!(
            out,
            "Your ARC is getting an answer, so the daemon (pid {pid}) isn't restarted. Your ARC moves to the new version once the answer is there, within {minutes} minutes; this computer's own agents (the `local` backend) stay on the previous version until the daemon's next restart. To cut the answer off and restart now: {}",
            daemon::restart_hint()
        );
        return;
    }
    match daemon::restart_service() {
        Ok(true) => {
            let _ = writeln!(out, "Daemon restarted on the new version.");
        }
        Ok(false) => {
            let _ = writeln!(
                out,
                "The daemon (pid {pid}) still runs the previous version — restart it to pick up the update."
            );
        }
        Err(err) => {
            let _ = writeln!(
                out,
                "Could not restart the daemon (pid {pid}): {err:#} — restart it by hand: {}",
                daemon::restart_hint()
            );
        }
    }
}

/// FEED-36: what `exponential update` says when the daemon still hosts
/// sessions. `queued` = the server holds the request (the daemon parks it
/// and applies it by its restart rule); otherwise only the hand restart is
/// left to name.
fn live_sessions_notice(pid: u32, live: usize, queued: bool, restart_hint: &str) -> String {
    let cap_minutes = updater::restart::MAX_WAIT.as_secs() / 60;
    let mut text = format!(
        "The daemon (pid {pid}) still runs the previous version and has {live} live session(s); it restarts at their next pause between turns, within {cap_minutes} minutes, and they continue on the new version."
    );
    if queued {
        text.push_str(" The update is queued: the Devices page offers \"Update now\" to restart at once.");
    }
    text.push_str(&format!(" To restart it by hand now: {restart_hint}"));
    text
}

/// FEED-36: ask the server to flag this device for an update (the web
/// button's own path). Best-effort — a signed-out CLI or an unreachable
/// server just means the notice names the hand restart alone.
fn request_daemon_update() -> bool {
    let Ok(ctx) = crate::context::load() else {
        return false;
    };
    match api::devices::request_update(&ctx.trpc, &ctx.device_id(), false) {
        Ok(()) => true,
        Err(err) => {
            log::debug!("devices.requestUpdate failed: {err}");
            false
        }
    }
}

/// One-shot-command hook (called from main before dispatch): when auto-update
/// is on and a daily check is due, update quietly and RE-EXEC the new binary
/// with the original argv — same pid, work starts over on current code.
/// Every failure path just proceeds on the current binary.
pub fn maybe_auto_update_and_reexec() {
    let data_dir = crate::context::data_dir();
    if !auto_check_due(&data_dir, ONE_SHOT_CHECK_INTERVAL_SECS) {
        return;
    }
    match check_and_install() {
        Ok(UpdateOutcome::Updated { version }) => {
            eprintln!("(exponential updated to {version} — restarting)");
            // EXP-641: a daemon on this machine now runs a stale inode too.
            nudge_running_daemon(&data_dir, &mut std::io::stderr());
            exec_self();
            // exec only returns on failure; the old code keeps working.
        }
        Ok(_) => {}
        Err(err) => log::debug!("auto-update check failed: {err:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{live_sessions_notice, parse_auto};
    #[test]
    fn the_auto_switch_parses() {
        assert_eq!(parse_auto("on"), Some(true));
        assert_eq!(parse_auto(" OFF "), Some(false));
        assert_eq!(parse_auto("1"), Some(true));
        assert_eq!(parse_auto("maybe"), None);
    }

    /// FEED-36: the notice names the idle rule, the queued state and the
    /// hand restart — never a bare "restart it once they finish".
    #[test]
    fn the_live_sessions_notice_names_the_idle_rule_and_the_queue() {
        let queued = live_sessions_notice(42, 3, true, "systemctl --user restart exponential-daemon");
        assert!(queued.starts_with("The daemon (pid 42) still runs the previous version and has 3 live session(s); it restarts at their next pause between turns, within 60 minutes, and they continue on the new version."), "{queued}");
        assert!(queued.contains("The update is queued"), "{queued}");
        assert!(queued.contains("\"Update now\""), "{queued}");
        assert!(queued.ends_with("To restart it by hand now: systemctl --user restart exponential-daemon"), "{queued}");
        let unqueued = live_sessions_notice(42, 1, false, "hint");
        assert!(!unqueued.contains("queued"), "{unqueued}");
        assert!(unqueued.ends_with("To restart it by hand now: hint"), "{unqueued}");
    }
}
