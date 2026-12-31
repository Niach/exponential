//! On-disk record of the `sessions` rows THIS install runs (EXP-1292) —
//! byte-format parity with the desktop's `ui/src/session_registry.rs`
//! (`{data_dir}/coding-session-registry.json`, entries `{id, accountId,
//! pid}`), so a machine running both the desktop app and the CLI daemon
//! shares ONE registry and each process's reconcile skips rows owned by a
//! LIVE sibling (the EXP-295 pid guard). Everything here is best-effort —
//! the server's 2h staleness sweep remains the backstop.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Serializes every load-modify-save (desktop parity — its registry takes
/// the same in-process lock). The CLI genuinely needs it: `record` runs on
/// per-launch pickup threads while engines `remove` concurrently, and an
/// unguarded interleave loses a live session's entry (which a later crash
/// then never reconciles). Poison-tolerant like everything else here.
static LOCK: Mutex<()> = Mutex::new(());

fn locked() -> std::sync::MutexGuard<'static, ()> {
    match LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegistryEntry {
    id: String,
    account_id: String,
    /// The LIVE owner: the pid of the process whose child is still running
    /// this session. Absent means nobody owns it — a pre-pid file, or (EXP-641)
    /// an entry [`mark_ended`] kept only because its `end` never resolved.
    /// Deliberately encoded by CLEARING the pid rather than by a new `ended`
    /// key: the desktop app shares this file byte-for-byte and would silently
    /// drop a field its own struct does not know the next time it rewrites,
    /// resurrecting the entry as "live". An absent pid round-trips through
    /// both readers and already means "reconcile me" on either side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
}

fn registry_path(data_dir: &Path) -> PathBuf {
    data_dir.join("coding-session-registry.json")
}

fn load(data_dir: &Path) -> Vec<RegistryEntry> {
    let raw = match std::fs::read_to_string(registry_path(data_dir)) {
        Ok(raw) => raw,
        Err(_) => return Vec::new(),
    };
    serde_json::from_str(&raw).unwrap_or_else(|err| {
        log::warn!("session registry unreadable ({err}); starting empty");
        Vec::new()
    })
}

fn save(data_dir: &Path, entries: &[RegistryEntry]) {
    let path = registry_path(data_dir);
    let tmp = path.with_extension("json.tmp");
    let Ok(json) = serde_json::to_string_pretty(entries) else {
        return;
    };
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn record(data_dir: &Path, session_id: &str, account_id: &str) {
    let _guard = locked();
    let mut entries = load(data_dir);
    if entries.iter().any(|entry| entry.id == session_id) {
        return;
    }
    entries.push(RegistryEntry {
        id: session_id.to_string(),
        account_id: account_id.to_string(),
        pid: Some(std::process::id()),
    });
    save(data_dir, &entries);
}

pub fn remove(data_dir: &Path, session_id: &str) {
    let _guard = locked();
    let mut entries = load(data_dir);
    let before = entries.len();
    entries.retain(|entry| entry.id != session_id);
    if entries.len() != before {
        save(data_dir, &entries);
    }
}

/// EXP-641: the session is over locally but its final status report
/// (`sessions.report`, EXP-1292) did not resolve (426 gate, dead network, 5xx), so the entry stays for the next
/// launch's reconcile — with its pid cleared, because no process runs it any
/// more. Without this an ended-but-retained row still counted as a live
/// session in [`sessions_owned_by`], and `exponential update` refused to
/// restart an idle daemon. Unknown ids and already-cleared entries are
/// no-ops (no rewrite).
pub fn mark_ended(data_dir: &Path, session_id: &str) {
    let _guard = locked();
    let mut entries = load(data_dir);
    let mut changed = false;
    for entry in entries.iter_mut() {
        if entry.id == session_id && entry.pid.is_some() {
            entry.pid = None;
            changed = true;
        }
    }
    if changed {
        save(data_dir, &entries);
    }
}

/// `kill(pid, 0)` liveness: alive on success or EPERM; gone on ESRCH
/// (#EXP-2753: `tasklist` on Windows).
fn process_alive(pid: u32) -> bool {
    coding::process::is_alive(pid)
}

/// One stale entry ([`stale_entries`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleEntry {
    pub id: String,
    /// `true` = its process died with the session still running (a crash, a
    /// kill -9, an exec); `false` = the session ENDED here but its final
    /// report never resolved ([`mark_ended`]) — or a pre-pid entry.
    pub crashed: bool,
}

/// Stale rows this account left behind: recorded entries not owned by a
/// LIVE sibling process (desktop app or another daemon on this machine).
/// EXP-1292: the caller reports a CRASHED one `idle` (never an end — the
/// next message resumes the SAME row), re-sends the final report of one
/// that ended here, and calls [`remove`] on 2xx/4xx outcomes — 4xx means
/// swept/foreign, stop retrying.
pub fn stale_entries(data_dir: &Path, account_id: &str) -> Vec<StaleEntry> {
    let _guard = locked();
    let own_pid = std::process::id();
    load(data_dir)
        .into_iter()
        .filter(|entry| entry.account_id == account_id)
        .filter_map(|entry| match entry.pid {
            // A live process that is not us owns this row — leave it alone.
            Some(pid) if pid != own_pid && process_alive(pid) => None,
            Some(_) => Some(StaleEntry { id: entry.id, crashed: true }),
            // No owner: a pre-pid entry (desktop parity) or one whose
            // session already ended ([`mark_ended`]) — reconcile it.
            None => Some(StaleEntry { id: entry.id, crashed: false }),
        })
        .collect()
}

/// [`stale_entries`]' ids.
#[cfg(test)]
fn stale_ids(data_dir: &Path, account_id: &str) -> Vec<String> {
    stale_entries(data_dir, account_id)
        .into_iter()
        .map(|entry| entry.id)
        .collect()
}

/// EXP-757: every recorded session a LIVE sibling process still owns, across
/// all accounts — the scratch sweep's keep set (desktop parity:
/// `session_registry::live_ids`). Our own pid's entries are excluded: at
/// startup they are a re-exec/crash leftover the reconcile ends, and a
/// running daemon protects its own runs through its in-process set.
/// EXP-1487: every session the registry names, whichever process recorded
/// it and still owned (an ended run's entry has no pid): runs that are not
/// over (an idle chat waits for its next message).
/// The scratch sweep keeps them.
pub fn recorded_ids(data_dir: &Path) -> Vec<String> {
    let _guard = locked();
    load(data_dir).into_iter().filter(|entry| entry.pid.is_some()).map(|entry| entry.id).collect()
}

pub fn live_ids(data_dir: &Path) -> Vec<String> {
    let _guard = locked();
    let own_pid = std::process::id();
    load(data_dir)
        .into_iter()
        .filter(|entry| match entry.pid {
            Some(pid) => pid != own_pid && process_alive(pid),
            None => false,
        })
        .map(|entry| entry.id)
        .collect()
}

/// Live sessions a daemon at `pid` still owns (EXP-641: `exponential update`
/// must not restart a daemon out from under a running agent). Entries kept
/// only for reconcile carry no pid ([`mark_ended`]) and are NOT live.
///
/// #EXP-2807: an account's sessions run in its worker, a process of its own
/// that a restart of the service ends too: they are the daemon's as well.
pub fn sessions_owned_by(data_dir: &Path, pid: u32) -> usize {
    let workers: Vec<u32> = std::fs::read_dir(data_dir.join("backends"))
        .into_iter()
        .flatten()
        .filter_map(|backend| {
            let pidfile = backend.ok()?.path().join(runner_core::backends::WORKER_PIDFILE);
            std::fs::read_to_string(pidfile).ok()?.trim().parse().ok()
        })
        .filter(|worker| process_alive(*worker))
        .collect();
    let _guard = locked();
    load(data_dir)
        .iter()
        .filter(|entry| entry.pid.is_some_and(|owner| owner == pid || workers.contains(&owner)))
        .count()
}

/// Whether an end outcome RESOLVES the entry (desktop parity): success and
/// any 4xx (404 = swept, 403 = resurrected under another owner) drop it;
/// transport/401/5xx — and the 426 min-version gate, `UpgradeRequired`, which
/// rejects the CALL while the row stays `running` — keep it for the next
/// start's reconcile.
pub fn end_outcome_resolves(result: &Result<(), runner_core::WorkError>) -> bool {
    match result {
        Ok(_) => true,
        Err(runner_core::WorkError::Http { status, .. }) => (400..500).contains(status),
        Err(_) => false,
    }
}

/// Apply an end outcome to this registry: a RESOLVED end drops the entry,
/// anything else keeps it for the next start's reconcile with its pid
/// cleared (EXP-641 — the 426 min-version gate mid-deploy, a dead network).
pub fn apply_end_outcome(
    data_dir: &Path,
    session_id: &str,
    result: &Result<(), runner_core::WorkError>,
) {
    if end_outcome_resolves(result) {
        remove(data_dir, session_id);
        return;
    }
    mark_ended(data_dir, session_id);
    if let Err(err) = result {
        log::info!(
            "final report of session {session_id} did not resolve ({err}) — kept for the next start's reconcile"
        );
    }
}

/// EXP-746: install the process-wide [`coding::SessionEndObserver`] that
/// applies [`apply_end_outcome`] to EVERY end the coding crate issues —
/// desktop parity (`ui::session_registry::install_end_observer`). Call once
/// at startup, before any session can launch: the engine ends a CHAT's row
/// through `coding::end_session`, so this is the ONE place the CLI's registry
/// decision lives (an agent root's idle report reaches it through
/// `session_host`'s exit hook instead — EXP-1292). First caller wins.
pub fn install_end_observer(data_dir: PathBuf) {
    coding::set_session_end_observer(std::sync::Arc::new(move |session_id, result| {
        apply_end_outcome(&data_dir, session_id, result);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("exp-cli-registry-{tag}-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&path).expect("temp dir");
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    /// EXP-1487: the scratch sweep keeps an idle run (recorded, not ended),
    /// never an ended one.
    #[test]
    fn recorded_ids_are_the_runs_not_over() {
        let dir = TempDir::new("recorded");
        record(&dir.path, "idle", "acct-1");
        record(&dir.path, "over", "acct-1");
        mark_ended(&dir.path, "over");
        assert_eq!(recorded_ids(&dir.path), vec!["idle".to_string()]);
    }

    /// EXP-757: our own pid's entries and ended (pid-less) entries are not
    /// live; a sibling's is — here faked with pid 1 (launchd/init, always
    /// alive on unix).
    #[test]
    fn live_ids_names_only_a_live_siblings_sessions() {
        let dir = TempDir::new("live-ids");
        record(&dir.path, "sess-own", "acct-1");
        record(&dir.path, "sess-ended", "acct-1");
        mark_ended(&dir.path, "sess-ended");
        let mut entries = load(&dir.path);
        entries.push(RegistryEntry {
            id: "sess-sibling".to_string(),
            account_id: "acct-2".to_string(),
            pid: Some(1),
        });
        save(&dir.path, &entries);
        assert_eq!(live_ids(&dir.path), vec!["sess-sibling".to_string()]);
    }

    #[test]
    fn record_roundtrips_and_remove_drops() {
        let dir = TempDir::new("roundtrip");
        record(&dir.path, "sess-1", "acct-1");
        record(&dir.path, "sess-2", "acct-1");
        record(&dir.path, "sess-1", "acct-1"); // dedupes on id
        record(&dir.path, "sess-other", "acct-2");
        assert_eq!(stale_ids(&dir.path, "acct-1"), vec!["sess-1", "sess-2"]);

        remove(&dir.path, "sess-1");
        remove(&dir.path, "sess-unknown"); // no-op
        assert_eq!(stale_ids(&dir.path, "acct-1"), vec!["sess-2"]);
        assert_eq!(stale_ids(&dir.path, "acct-2"), vec!["sess-other"]);
    }

    /// EXP-641 regression: a session whose `end` never resolved (the 426
    /// gate) stays recorded for the next reconcile, but it is NOT live — the
    /// daemon it ran under is idle and `exponential update` must restart it.
    #[test]
    fn an_ended_entry_is_kept_for_reconcile_but_stops_counting_as_live() {
        let dir = TempDir::new("ended");
        let own = std::process::id();
        record(&dir.path, "sess-1", "acct-1");
        record(&dir.path, "sess-2", "acct-1");
        assert_eq!(sessions_owned_by(&dir.path, own), 2);

        mark_ended(&dir.path, "sess-1");
        assert_eq!(sessions_owned_by(&dir.path, own), 1);
        // Still on file, and still reconciled at the next launch.
        assert_eq!(stale_ids(&dir.path, "acct-1"), vec!["sess-1", "sess-2"]);

        mark_ended(&dir.path, "sess-2");
        assert_eq!(sessions_owned_by(&dir.path, own), 0);
        assert_eq!(stale_ids(&dir.path, "acct-1"), vec!["sess-1", "sess-2"]);

        // The reconcile's resolved end is what finally drops it.
        remove(&dir.path, "sess-1");
        remove(&dir.path, "sess-2");
        assert!(stale_ids(&dir.path, "acct-1").is_empty());
    }

    /// #EXP-2807: `exponential update` found no live session on a computer
    /// with 18 of them, as they run in the account's worker, not in the
    /// daemon itself: a restart would have cut them all off.
    #[test]
    fn the_sessions_of_a_worker_are_the_daemons() {
        let dir = TempDir::new("workers");
        record(&dir.path, "sess-1", "acct-1");
        let (daemon, worker) = (1, dir.path.join("backends/work"));
        assert_eq!(sessions_owned_by(&dir.path, daemon), 0);
        std::fs::create_dir_all(&worker).unwrap();
        std::fs::write(worker.join("worker.pid"), format!("{}\n", std::process::id())).unwrap();
        assert_eq!(sessions_owned_by(&dir.path, daemon), 1);
        // What a worker that died left behind holds nothing up.
        let mut ended = std::process::Command::new(std::env::current_exe().unwrap()).arg("--list").stdout(std::process::Stdio::null()).spawn().unwrap();
        ended.wait().unwrap();
        std::fs::write(worker.join("worker.pid"), ended.id().to_string()).unwrap();
        assert_eq!(sessions_owned_by(&dir.path, daemon), 0);
    }

    /// Clearing the pid must not touch anyone else's entry, and re-clearing
    /// (or clearing an unknown id) must not rewrite the file.
    #[test]
    fn mark_ended_is_targeted_and_idempotent() {
        let dir = TempDir::new("ended-idempotent");
        record(&dir.path, "sess-1", "acct-1");
        record(&dir.path, "sess-2", "acct-1");
        mark_ended(&dir.path, "sess-1");

        let after = std::fs::read_to_string(registry_path(&dir.path)).unwrap();
        mark_ended(&dir.path, "sess-1"); // already cleared
        mark_ended(&dir.path, "sess-unknown"); // never recorded
        assert_eq!(std::fs::read_to_string(registry_path(&dir.path)).unwrap(), after);
        // The sibling keeps its owner.
        assert_eq!(sessions_owned_by(&dir.path, std::process::id()), 1);
    }

    /// The on-disk format stays what the desktop reads and writes: an ended
    /// entry is simply one WITHOUT a `pid` key, exactly like a pre-pid file
    /// — so a desktop rewrite cannot resurrect it as live.
    #[test]
    fn ended_entries_serialize_as_pid_less_and_legacy_files_still_load() {
        let dir = TempDir::new("format");
        record(&dir.path, "sess-1", "acct-1");
        mark_ended(&dir.path, "sess-1");
        let raw = std::fs::read_to_string(registry_path(&dir.path)).unwrap();
        assert!(!raw.contains("pid"), "ended entry must drop the pid key: {raw}");

        std::fs::write(
            registry_path(&dir.path),
            r#"[{"id":"sess-old","accountId":"acct-1"}]"#,
        )
        .unwrap();
        assert_eq!(sessions_owned_by(&dir.path, std::process::id()), 0);
        assert_eq!(stale_ids(&dir.path, "acct-1"), vec!["sess-old"]);
    }

    /// EXP-1292: a dead owner's entry is a CRASH (its row goes idle); a
    /// pid-less one ended here (its final report is re-sent).
    #[test]
    fn stale_entries_tell_a_crash_from_an_unresolved_end() {
        let dir = TempDir::new("stale-kinds");
        record(&dir.path, "sess-crashed", "acct-1");
        record(&dir.path, "sess-ended", "acct-1");
        mark_ended(&dir.path, "sess-ended");
        assert_eq!(
            stale_entries(&dir.path, "acct-1"),
            vec![
                StaleEntry { id: "sess-crashed".into(), crashed: true },
                StaleEntry { id: "sess-ended".into(), crashed: false },
            ]
        );
    }

    #[test]
    fn corrupt_file_reads_empty_and_the_next_record_heals_it() {
        let dir = TempDir::new("corrupt");
        std::fs::write(registry_path(&dir.path), "{not json").unwrap();
        assert!(stale_ids(&dir.path, "acct-1").is_empty());
        record(&dir.path, "sess-1", "acct-1");
        assert_eq!(stale_ids(&dir.path, "acct-1"), vec!["sess-1"]);
    }

    #[cfg(unix)]
    #[test]
    fn process_liveness_probe() {
        assert!(process_alive(std::process::id()));
        // 0 is our own process group and anything past pid_t's positive
        // range would wrap into a group probe — neither owns a session.
        assert!(!process_alive(0));
        assert!(!process_alive(u32::MAX - 1));
    }

    /// Desktop parity (`ui/src/session_registry.rs`): only 2xx and 4xx
    /// resolve; transport / 401 / 5xx / the 426 gate keep the entry.
    #[test]
    fn end_outcome_resolution_matrix() {
        assert!(end_outcome_resolves(&Ok(())));
        for status in [400u16, 403, 404] {
            assert!(end_outcome_resolves(&Err(runner_core::WorkError::Http {
                status,
                message: String::new(),
            })));
        }
        assert!(!end_outcome_resolves(&Err(runner_core::WorkError::Http {
            status: 500,
            message: String::new(),
        })));
        assert!(!end_outcome_resolves(&Err(runner_core::WorkError::Transport { message: "refused".into(), offline: false })));
        assert!(!end_outcome_resolves(&Err(runner_core::WorkError::Unauthorized)));
        assert!(!end_outcome_resolves(&Err(runner_core::WorkError::UpgradeRequired)));
    }
}
