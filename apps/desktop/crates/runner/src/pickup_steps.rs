//! #EXP-2749: the pieces of the session pickup both hosts run around
//! [`coding::pickup`] (the plan and its steps are that crate's): the daemon
//! drives them from its worker thread over its own shape store, the desktop
//! from its gpui loop over the app's collections (`ui::session_pickup`).

use domain::rows::{MessageRow, SessionRow};

/// NEW-5 / EXP-1292: a session with no engine on this device, or one
/// re-claimed between turns — idle and not working. Stamped with this
/// host's device id so the server's stale-host guard ignores a copy of a
/// session that has since moved (#EXP-1389).
pub fn idle_report(device_id: &str) -> api::session_device::SessionReport {
    api::session_device::SessionReport {
        status: Some(api::session_device::ReportStatus::Idle),
        busy: Some(false),
        device_id: Some(device_id.to_string()),
        ..api::session_device::SessionReport::default()
    }
}

/// NEW-5: the heartbeat's one sorted, de-duplicated `liveSessionIds` out of
/// every source; `None` past [`api::devices::LIVE_SESSION_IDS_CAP`] (the
/// server would refuse the whole beat — no claim beats a truncated one).
pub fn live_session_ids<I: IntoIterator<Item = String>>(sources: impl IntoIterator<Item = I>) -> Option<Vec<String>> {
    let ids: std::collections::BTreeSet<String> = sources.into_iter().flatten().collect();
    (ids.len() <= api::devices::LIVE_SESSION_IDS_CAP).then(|| ids.into_iter().collect())
}

/// EXP-1334: what a [`coding::pickup::PickupAction::Switch`] is, for the
/// log: an empty `account` is a reconfigure.
pub fn switch_kind(account: &str) -> &'static str {
    if account.is_empty() {
        "reconfigure"
    } else {
        "account switch"
    }
}

/// What a stalled step waits on: the row (its `updated_at` and status) plus
/// the ids of its pending inputs (a person's queued messages AND another
/// session's, EXP-1329: both plan a Resume) — any change re-opens the
/// session to the plan.
pub fn fingerprint<'a>(row: &SessionRow, messages: impl IntoIterator<Item = &'a MessageRow>) -> String {
    let mut at = format!(
        "{}|{}",
        row.updated_at.as_deref().unwrap_or_default(),
        row.status.as_deref().unwrap_or_default()
    );
    for message in messages {
        if message.session_id == row.id && coding::pickup::is_pending_input(message) {
            at.push('|');
            at.push_str(&message.id);
        }
    }
    at
}

/// NEW-5: what re-claiming one session an earlier process of this machine
/// left behind came to ([`reclaim_row`]).
#[derive(Debug, PartialEq, Eq)]
pub enum Reclaim {
    /// A sibling process here holds its claim (EXP-229): skipped. That
    /// process may be the one on its way out (a daemon being replaced, the
    /// app before a self-update), its claim stale seconds later — the
    /// caller retries within its grace.
    Contended,
    /// Its pending messages replay through the plan's Resume.
    Replay,
    /// Mid-turn: a continuation turn ([`continue_mid_turn`]).
    Continue,
    /// Re-claimed between turns: reported idle ([`report_reclaimed`]).
    Idle,
    /// Idle, waiting for its next message: nothing to do.
    Waiting,
    /// Claimed but never started: settled ([`report_reclaimed`]).
    Unstarted,
}

/// NEW-5: re-claim `row` (`pending` = an input waits for it): the claim
/// lock probe, then [`coding::pickup::reclaim_step`] over its run record.
pub fn reclaim_row(data_dir: &std::path::Path, row: &SessionRow, pending: bool) -> Reclaim {
    if !matches!(coding::pickup::ClaimLock::try_acquire(data_dir, &row.id), Ok(Some(_))) {
        log::info!("reclaim: session {} runs in another process here — skipped", row.id);
        return Reclaim::Contended;
    }
    let recorded = coding::pickup::reclaim_recorded(data_dir, &row.id);
    match coding::pickup::reclaim_step(row, pending, recorded) {
        coding::pickup::ReclaimStep::Replay => {
            log::info!("reclaim: session {} re-claimed — its pending messages replay", row.id);
            Reclaim::Replay
        }
        coding::pickup::ReclaimStep::Continue => Reclaim::Continue,
        coding::pickup::ReclaimStep::Idle => {
            log::info!("reclaim: session {} re-claimed between turns — idle", row.id);
            Reclaim::Idle
        }
        coding::pickup::ReclaimStep::Waiting => {
            log::info!("reclaim: session {} re-claimed — idle, waiting for its next message", row.id);
            Reclaim::Waiting
        }
        coding::pickup::ReclaimStep::Unstarted => Reclaim::Unstarted,
    }
}

/// NEW-5: the re-claim's reports, on a thread of their own: the never
/// started rows settle, the ones between turns go idle.
pub fn report_reclaimed(trpc: std::sync::Arc<api::TrpcClient>, device_id: String, unstarted: Vec<String>, idle: Vec<String>) {
    if unstarted.is_empty() && idle.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for session_id in unstarted {
            coding::pickup::settle_unstarted_on(&trpc, &session_id, Some(&device_id));
        }
        for session_id in idle {
            if let Err(err) = api::session_device::report(&trpc, &session_id, &idle_report(&device_id)) {
                log::warn!("reclaim: session {session_id} not reported idle: {err}");
            }
        }
    });
}

/// NEW-5: a session left mid-turn resumes with
/// [`coding::pickup::continue_after_restart`]'s continuation turn; with no
/// run record here it goes idle. Blocking (the engine start). `Err` = not
/// continued: the caller backs it off.
pub fn continue_mid_turn(
    trpc: &api::TrpcClient,
    device_id: &str,
    row: &SessionRow,
    deps: &coding::pickup::PickupDeps,
) -> Result<(), String> {
    let id = row.id.as_str();
    match coding::pickup::continue_after_restart(row, deps) {
        Ok(true) => {
            log::info!("reclaim: session {id} was mid-turn — resumed with a continuation turn");
            Ok(())
        }
        Ok(false) => {
            match api::session_device::report(trpc, id, &idle_report(device_id)) {
                Ok(()) => log::info!("reclaim: session {id} was mid-turn with no run record here — now idle"),
                Err(err) => log::warn!("reclaim: session {id} not reported idle: {err}"),
            }
            Ok(())
        }
        Err(err) => {
            log::warn!("reclaim: session {id} not continued: {err}");
            Err(err.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_ids_are_one_sorted_set_or_none_past_the_cap() {
        let ids = live_session_ids([vec!["b".to_string(), "a".to_string()], vec!["a".to_string()]]);
        assert_eq!(ids, Some(vec!["a".to_string(), "b".to_string()]));
        let many = (0..=api::devices::LIVE_SESSION_IDS_CAP).map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(live_session_ids([many]), None);
    }

    #[test]
    fn an_idle_report_names_this_device() {
        let report = idle_report("dev-1");
        assert_eq!(report.device_id.as_deref(), Some("dev-1"));
        assert_eq!(report.busy, Some(false));
    }
}
