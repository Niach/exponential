//! EXP-229: on-disk registry of the `sessions` rows THIS install
//! launched, so a relaunched IDE can end the orphans a crash / forced logout /
//! failed quit-time sweep left `running` on the server.
//!
//! Why it exists: [`crate::coding_flow::LocalSessions`] is in-memory only —
//! a SIGKILL, a panic, or the EXP-229 deploy-logout (token deleted, so the
//! quit-time `sessions.end` could never authenticate) strands rows in
//! `running`, and every client's start-gate then blocks the issue as "coding
//! now" until the server's 2h staleness sweep. The registry closes that
//! window: entries are recorded on [`LocalSessions::insert`], removed when
//! the row's `sessions.end` RESOLVES (EXP-640 — the coding crate's
//! [`coding::SessionEndObserver`], installed by [`install_end_observer`],
//! reports every end's outcome), and whatever survives is reconciled (ended
//! best-effort, idempotent server-side) the next time the account connects
//! ([`reconcile_stale_sessions`], wired into `session::connect_account`).
//!
//! EXP-640: removal used to ride `LocalSessions::remove`, i.e. the local
//! session going away — regardless of whether its end had landed. A deploy
//! that bumps the min client version 426-gates EVERY call from the build
//! still running, so the ends fired while the app sat on the blocking
//! "Update required" screen all failed, the entries were dropped anyway, and
//! the relaunched build had nothing to reconcile: the rows stayed `running`
//! (phantom "coding now" badges) until the server's 2h sweep. Keying removal
//! on the resolved outcome makes the next launch's reconcile the retry.
//!
//! Deliberately NOT touched by the quit hook: entries surviving a quit whose
//! ends never landed (dead network, the 2s drain) are re-ended by the next
//! launch's reconcile.
//!
//! Safety: the reconcile only ends ids NOT currently in `LocalSessions`, and
//! `KillWatch` only watches locally launched (i.e. `LocalSessions`-tracked)
//! sessions — so a reconcile-driven `ended` flip can never kill live local
//! work IN THIS PROCESS. A swept-then-resurrected row now owned by a teammate
//! makes our `end` 403 — entry dropped, nobody killed. Everything is
//! best-effort with the server sweep as the backstop: file errors are logged
//! and swallowed.
//!
//! EXP-295 — that in-process reasoning had a hole ACROSS processes on ONE
//! machine. `LocalSessions` is per-process, so a second instance sees no live
//! sessions at all, while the `end` it issues is global: a cold start off a
//! COPIED data dir (an agent testing the app under an isolated
//! `XDG_DATA_HOME`, a staging build, a restored backup — the single-instance
//! socket lives in the data dir, so a copy never collides) inherited the live
//! instance's registry entries, called them orphans, and ended them. The real
//! instance then saw its own rows flip to `ended`, which IS its kill-switch
//! (`sync::kill_watch`), and tore down live agents mid-run.
//!
//! The fix is [`entry_is_owned_by_live_instance`]: entries record the PID that
//! launched them, and the reconcile skips any whose PID is another process
//! still alive on this machine. Deliberately asymmetric — a false "alive"
//! (recycled PID, a data dir carried to another machine) only defers the
//! orphan to the server's staleness sweep, i.e. degrades to pre-EXP-229
//! behavior, while a false "dead" kills a running agent.
//!
//! File format: `{data_dir}/coding-session-registry.json`, a JSON array of
//! `{"id", "accountId", "pid"}` — one file for all accounts (precedent:
//! `accounts.json`), filtered per account at reconcile time. `pid` is absent
//! in files written before EXP-295 and reconciles unconditionally, as before.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui::App;

use crate::coding_flow::LocalSessions;
use crate::session::AuthContext;

/// One recorded session: the synced `sessions` row id, the local
/// account that started it (only that account's token can end it), and the
/// PID of the instance that launched it (EXP-295 — the cross-instance
/// ownership signal; `None` in pre-EXP-295 files).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegistryEntry {
    id: String,
    account_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
}

/// Serializes every read-modify-write across threads (foreground
/// insert/remove vs the reconcile and sign-out background threads).
/// Poison-tolerant like `coding_flow::PENDING_ENDS` — a panicked writer must
/// not wedge session bookkeeping forever.
static LOCK: Mutex<()> = Mutex::new(());

fn lock_registry() -> std::sync::MutexGuard<'static, ()> {
    let _wait = main_wait::wait("session_registry");
    LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn registry_path(data_dir: &Path) -> PathBuf {
    data_dir.join("coding-session-registry.json")
}

/// Load tolerantly: missing file = first run = empty; corrupt JSON = warn and
/// treat as empty (the next write rewrites it cleanly).
fn load(data_dir: &Path) -> Vec<RegistryEntry> {
    let path = registry_path(data_dir);
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    match serde_json::from_str(&raw) {
        Ok(entries) => entries,
        Err(err) => {
            log::warn!(
                "[session-registry] corrupt {} ({err}) — treating as empty",
                path.display()
            );
            Vec::new()
        }
    }
}

/// Persist via tmp-file + rename so a torn write can never leave corrupt JSON
/// behind (which would silently drop orphans). Best-effort: errors are logged
/// and swallowed — the server staleness sweep remains the backstop.
fn save(data_dir: &Path, entries: &[RegistryEntry]) {
    let path = registry_path(data_dir);
    let tmp = path.with_extension("json.tmp");
    let result = fs::create_dir_all(data_dir)
        .map_err(|err| err.to_string())
        .and_then(|_| serde_json::to_string_pretty(entries).map_err(|err| err.to_string()))
        .and_then(|json| fs::write(&tmp, json).map_err(|err| err.to_string()))
        .and_then(|_| fs::rename(&tmp, &path).map_err(|err| err.to_string()));
    if let Err(err) = result {
        log::warn!("[session-registry] could not persist {}: {err}", path.display());
    }
}

/// Record a freshly launched session (dedupes on id — re-recording is a
/// no-op). Called from [`LocalSessions::insert`].
pub(crate) fn record(data_dir: &Path, session_id: &str, account_id: &str) {
    let _guard = lock_registry();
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

/// Drop a session (normal end paths + resolved reconcile/sign-out ends).
/// Unknown ids are a no-op.
pub(crate) fn remove(data_dir: &Path, session_id: &str) {
    let _guard = lock_registry();
    let mut entries = load(data_dir);
    let before = entries.len();
    entries.retain(|entry| entry.id != session_id);
    if entries.len() != before {
        save(data_dir, &entries);
    }
}

/// EXP-640: the outcome of one session end (`sessions.end`) for a recorded
/// session — generic over the payload, which only the error half decides.
/// Resolved (2xx, or a 4xx meaning swept/foreign) drops the entry; anything
/// else (transport, 5xx, 401, and the 426 min-version gate —
/// `WorkError::UpgradeRequired`) keeps it for the next launch's reconcile.
fn on_end_outcome<T>(data_dir: &Path, session_id: &str, result: &Result<T, runner_core::WorkError>) {
    if end_outcome_resolves(result) {
        remove(data_dir, session_id);
    } else if let Err(err) = result {
        log::info!(
            "[session-registry] end of coding session {session_id} did not resolve ({err}) — kept for the next launch's reconcile"
        );
    }
}

/// Install the process-wide [`coding::SessionEndObserver`] that keeps the
/// registry in step with the ends the coding crate and its host issue. Call
/// once at bootstrap, before any session can be launched.
pub fn install_end_observer(data_dir: PathBuf) {
    // EXP-758: the boot half of the quit-time sweep. A host that died without
    // running its quit hook (a crash, a SIGKILL, a power cut) leaves its ACP
    // children running: they are OUR children, not a PTY's, so nothing
    // SIGHUPs them. This is the first thing at boot that knows the data dir,
    // so the recorded-orphan reap rides here. On a background thread: the
    // sweep walks the process table and SIGTERMs before it SIGKILLs, and the
    // foreground is putting up a window.
    let sweep = data_dir.clone();
    std::thread::spawn(move || {
        let reaped = coding::reaper::reap_recorded(&sweep);
        if reaped > 0 {
            log::info!("[session-registry] reaped {reaped} orphaned agent process(es) at startup");
        }
    });
    coding::set_session_end_observer(Arc::new(move |session_id, result| {
        on_end_outcome(&data_dir, session_id, result);
    }));
}

/// The recorded entries belonging to `account_id`.
fn entries_for_account(data_dir: &Path, account_id: &str) -> Vec<RegistryEntry> {
    let _guard = lock_registry();
    load(data_dir)
        .into_iter()
        .filter(|entry| entry.account_id == account_id)
        .collect()
}

/// The recorded session ids belonging to `account_id`.
#[cfg(test)]
fn session_ids_for_account(data_dir: &Path, account_id: &str) -> Vec<String> {
    entries_for_account(data_dir, account_id)
        .into_iter()
        .map(|entry| entry.id)
        .collect()
}

/// EXP-295's cross-instance ownership test: is this entry's session still
/// owned by a DIFFERENT instance that is alive on this machine? Such an entry
/// is not an orphan — ending it would flip a live row to `ended`, which the
/// owning instance reads as its kill-switch.
///
/// Pure (the liveness probe is injected) so the matrix is unit-testable:
/// - no recorded PID (pre-EXP-295 file) → reconcile, as before;
/// - our OWN pid → reconcile (same process; `LocalSessions` already filtered
///   out everything actually live here);
/// - another pid, still alive → SKIP (a second instance owns it);
/// - another pid, gone → reconcile (the crash/forced-logout case EXP-229 exists
///   for).
fn entry_is_owned_by_live_instance(
    entry_pid: Option<u32>,
    own_pid: u32,
    process_alive: impl Fn(u32) -> bool,
) -> bool {
    match entry_pid {
        Some(pid) if pid != own_pid => process_alive(pid),
        _ => false,
    }
}

/// The reconcile's selection, lifted out of the gpui path so the whole matrix
/// is testable: recorded entries minus (a) what THIS process still has live in
/// `LocalSessions` and (b) what another live instance on this machine owns.
fn stale_ids(
    entries: Vec<RegistryEntry>,
    live_ids: &[String],
    own_pid: u32,
    process_alive: impl Fn(u32) -> bool,
) -> Vec<String> {
    entries
        .into_iter()
        .filter(|entry| {
            if live_ids.contains(&entry.id) {
                return false;
            }
            if entry_is_owned_by_live_instance(entry.pid, own_pid, &process_alive) {
                log::info!(
                    "[session-registry] leaving coding session {} to live instance pid {:?}",
                    entry.id,
                    entry.pid
                );
                return false;
            }
            true
        })
        .map(|entry| entry.id)
        .collect()
}

/// EXP-757: the recorded sessions a LIVE sibling process on this machine
/// still owns, across every account — the scratch sweep's keep set (the
/// caller adds its own in-process live set; an entry under our own pid at
/// startup is a re-exec/crash leftover the reconcile ends).
/// EXP-1487: every session the registry names, whichever process recorded
/// it and still owned (an ended run's entry has no pid, or is gone): runs
/// that are not over. The scratch sweep keeps them.
pub(crate) fn recorded_ids(data_dir: &Path) -> Vec<String> {
    let _guard = lock_registry();
    load(data_dir).into_iter().filter(|entry| entry.pid.is_some()).map(|entry| entry.id).collect()
}

/// #EXP-2653: the liveness probes run after the lock is released: on
/// Windows each is a `tasklist` run, and a writer (a launch's [`record`])
/// must not wait them out.
pub(crate) fn live_ids(data_dir: &Path) -> Vec<String> {
    live_ids_with(data_dir, process_is_alive)
}

fn live_ids_with(data_dir: &Path, process_alive: impl Fn(u32) -> bool) -> Vec<String> {
    let entries = {
        let _guard = lock_registry();
        load(data_dir)
    };
    live_ids_from(entries, std::process::id(), process_alive)
}

fn live_ids_from(
    entries: Vec<RegistryEntry>,
    own_pid: u32,
    process_alive: impl Fn(u32) -> bool,
) -> Vec<String> {
    entries
        .into_iter()
        .filter(|entry| entry_is_owned_by_live_instance(entry.pid, own_pid, &process_alive))
        .map(|entry| entry.id)
        .collect()
}

/// Is `pid` a live process on this machine? EXP-766: one implementation for
/// every caller ([`coding::process::is_alive`]) — `kill(pid, 0)` on unix,
/// `tasklist` on Windows, which used to answer a flat "not alive" here and
/// made the EXP-295 second-instance guard blind there.
fn process_is_alive(pid: u32) -> bool {
    coding::process::is_alive(pid)
}

/// Whether an end attempt's outcome RESOLVES the registry entry (drop it) or
/// should leave it for the next reconcile. `Ok` and any 4xx resolve (404 =
/// row already swept, 403 = not ours anymore after an EXP-105 resurrection —
/// our end can never succeed, stop retrying); transport / 401 / 5xx
/// (mid-deploy) keep the entry for the next sign-in.
pub(crate) fn end_outcome_resolves<T>(result: &Result<T, runner_core::WorkError>) -> bool {
    match result {
        Ok(_) => true,
        Err(runner_core::WorkError::Http { status, .. }) => (400..500).contains(status),
        Err(_) => false,
    }
}

/// EXP-229 startup/login reconcile: every registry entry for `account` that
/// is NOT a live [`LocalSessions`] entry — a same-process re-login keeps its
/// running children, while a cold start (empty `LocalSessions`) treats every
/// recorded id as left behind — is handed to the pickup's re-claim (NEW-5;
/// it used to END chats and idle agents here).
///
/// EXP-295: `LocalSessions` only knows THIS process, so entries launched by
/// another instance that is still alive on this machine are filtered out
/// first ([`entry_is_owned_by_live_instance`]) — they are that instance's
/// live work, not orphans.
///
/// #EXP-2653: it reads a file and probes each entry's pid (a `tasklist` run
/// per entry on Windows), so the caller runs it OFF the main thread with
/// the live ids read on it ([`live_local_ids`]).
pub(crate) fn reconcile_stale_sessions(data_dir: &Path, account_id: &str, live_ids: &[String]) {
    let stale = stale_ids(
        entries_for_account(data_dir, account_id),
        live_ids,
        std::process::id(),
        process_is_alive,
    );
    if stale.is_empty() {
        return;
    }
    // NEW-5 (the daemon's rule, `daemon::reconcile_stale_sessions`): a
    // left-behind session is never ended — the pickup RE-CLAIMS it once the
    // shapes show its row (`session_pickup::reclaim_left_behind`: a mid-turn
    // row continues, a pending message replays, the rest idles). The entry
    // is dropped here: a re-claimed run records itself afresh under this pid.
    let mut left = lock_left_behind();
    left.until = Some(std::time::Instant::now() + RECLAIM_GRACE);
    for id in stale {
        log::info!("[session-registry] session {id} was left behind by an earlier process — re-claiming it");
        remove(data_dir, &id);
        left.ids.insert(id);
    }
}

/// What [`reconcile_stale_sessions`] keeps: the sessions THIS process runs.
pub(crate) fn live_local_ids(cx: &App) -> Vec<String> {
    LocalSessions::global_ref(cx).map(|sessions| sessions.read(cx).session_ids()).unwrap_or_default()
}

/// NEW-5: how long the heartbeat counts the left-behind sessions as live
/// while the re-claim waits for their rows to sync.
const RECLAIM_GRACE: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// NEW-5: the sessions an earlier process left behind, awaiting the
/// pickup's re-claim.
#[derive(Default)]
struct LeftBehind {
    ids: std::collections::HashSet<String>,
    until: Option<std::time::Instant>,
}

static LEFT_BEHIND: std::sync::LazyLock<Mutex<LeftBehind>> =
    std::sync::LazyLock::new(|| Mutex::new(LeftBehind::default()));

fn lock_left_behind() -> std::sync::MutexGuard<'static, LeftBehind> {
    LEFT_BEHIND.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// NEW-5: the left-behind sessions still awaiting their re-claim (empty
/// past the grace: a row that never synced is the heartbeat's business).
pub(crate) fn left_behind() -> std::collections::HashSet<String> {
    let mut left = lock_left_behind();
    if left.until.is_some_and(|until| std::time::Instant::now() >= until) {
        left.ids.clear();
        left.until = None;
    }
    left.ids.clone()
}

/// #EXP-1412: rows of this device nothing here runs, found once the shapes
/// synced ([`crate::session_pickup`]): a start that died between the claim and
/// the spawn left no entry behind, so [`reconcile_stale_sessions`] cannot name
/// it. They take the re-claim like any left-behind session.
pub(crate) fn note_left_behind(ids: Vec<String>) {
    if ids.is_empty() {
        return;
    }
    let mut left = lock_left_behind();
    left.until = Some(std::time::Instant::now() + RECLAIM_GRACE);
    left.ids.extend(ids);
}

/// NEW-5: the re-claim took `session_id` over.
pub(crate) fn settle_left_behind(session_id: &str) {
    lock_left_behind().ids.remove(session_id);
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
            let path = std::env::temp_dir().join(format!(
                "exp-session-registry-{tag}-{}-{n}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// EXP-757: only entries a DIFFERENT, live pid owns are live — our own
    /// pid's leftovers and pid-less entries are the reconcile's, and a dead
    /// pid's are orphans. Every account counts.
    #[test]
    fn live_ids_are_the_other_live_instances_sessions() {
        let entries = vec![
            RegistryEntry { id: "ours".into(), account_id: "a".into(), pid: Some(100) },
            RegistryEntry { id: "sibling".into(), account_id: "b".into(), pid: Some(200) },
            RegistryEntry { id: "dead".into(), account_id: "a".into(), pid: Some(300) },
            RegistryEntry { id: "unowned".into(), account_id: "a".into(), pid: None },
        ];
        let live = live_ids_from(entries, 100, |pid| pid == 200);
        assert_eq!(live, vec!["sibling".to_string()]);
    }

    #[test]
    fn live_ids_reads_the_file() {
        let dir = TempDir::new("live-ids");
        record(&dir.path, "sess-own", "acct-1");
        // Recorded under our own pid: not a sibling's.
        assert!(live_ids(&dir.path).is_empty());
        assert!(live_ids(&TempDir::new("live-ids-missing").path).is_empty());
    }

    /// #EXP-2653: a slow liveness probe (`tasklist` on Windows) runs with
    /// the registry unlocked: a launch recording itself meanwhile (on the
    /// main thread) does not wait it out.
    #[test]
    fn live_ids_probe_without_the_lock() {
        let dir = TempDir::new("live-ids-unlocked");
        fs::write(
            registry_path(&dir.path),
            serde_json::to_string(&[RegistryEntry { id: "sibling".into(), account_id: "a".into(), pid: Some(std::process::id() + 1) }]).unwrap(),
        )
        .unwrap();
        let live = live_ids_with(&dir.path, |_| {
            let (done, recorded) = std::sync::mpsc::channel();
            let path = dir.path.clone();
            std::thread::spawn(move || {
                record(&path, "launched", "a");
                let _ = done.send(());
            });
            recorded.recv_timeout(std::time::Duration::from_secs(5)).expect("record ran while the probe did");
            true
        });
        assert_eq!(live, vec!["sibling".to_string()]);
        assert!(session_ids_for_account(&dir.path, "a").contains(&"launched".to_string()));
    }

    #[test]
    fn missing_file_reads_empty() {
        let dir = TempDir::new("missing");
        assert!(session_ids_for_account(&dir.path, "acct-1").is_empty());
    }

    #[test]
    fn record_roundtrips_and_remove_drops() {
        let dir = TempDir::new("roundtrip");
        record(&dir.path, "sess-1", "acct-1");
        record(&dir.path, "sess-2", "acct-1");
        // Re-recording dedupes.
        record(&dir.path, "sess-1", "acct-1");
        assert_eq!(
            session_ids_for_account(&dir.path, "acct-1"),
            vec!["sess-1".to_string(), "sess-2".to_string()]
        );

        remove(&dir.path, "sess-1");
        assert_eq!(
            session_ids_for_account(&dir.path, "acct-1"),
            vec!["sess-2".to_string()]
        );
        // Unknown-id remove is a no-op.
        remove(&dir.path, "sess-unknown");
        assert_eq!(
            session_ids_for_account(&dir.path, "acct-1"),
            vec!["sess-2".to_string()]
        );
    }

    #[test]
    fn entries_filter_by_account() {
        let dir = TempDir::new("accounts");
        record(&dir.path, "sess-a", "acct-1");
        record(&dir.path, "sess-b", "acct-2");
        assert_eq!(
            session_ids_for_account(&dir.path, "acct-1"),
            vec!["sess-a".to_string()]
        );
        assert_eq!(
            session_ids_for_account(&dir.path, "acct-2"),
            vec!["sess-b".to_string()]
        );
    }

    #[test]
    fn corrupt_file_reads_empty_and_next_record_heals_it() {
        let dir = TempDir::new("corrupt");
        fs::write(registry_path(&dir.path), "{not json").unwrap();
        assert!(session_ids_for_account(&dir.path, "acct-1").is_empty());

        record(&dir.path, "sess-1", "acct-1");
        assert_eq!(
            session_ids_for_account(&dir.path, "acct-1"),
            vec!["sess-1".to_string()]
        );
        // The file is valid JSON again.
        let raw = fs::read_to_string(registry_path(&dir.path)).unwrap();
        serde_json::from_str::<Vec<RegistryEntry>>(&raw).unwrap();
    }

    #[test]
    fn concurrent_records_lose_no_updates() {
        let dir = TempDir::new("concurrent");
        let handles: Vec<_> = (0..8)
            .map(|n| {
                let path = dir.path.clone();
                std::thread::spawn(move || {
                    record(&path, &format!("sess-{n}"), "acct-1");
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let mut ids = session_ids_for_account(&dir.path, "acct-1");
        ids.sort();
        let expected: Vec<String> = (0..8).map(|n| format!("sess-{n}")).collect();
        assert_eq!(ids, expected);
    }

    #[test]
    fn record_stamps_the_owning_pid_and_legacy_entries_stay_readable() {
        let dir = TempDir::new("pid");
        record(&dir.path, "sess-1", "acct-1");
        let entries = entries_for_account(&dir.path, "acct-1");
        assert_eq!(entries[0].pid, Some(std::process::id()));

        // A pre-EXP-295 file (no `pid` key) still loads — and reconciles
        // unconditionally, exactly as it did before.
        fs::write(
            registry_path(&dir.path),
            r#"[{"id":"sess-old","accountId":"acct-1"}]"#,
        )
        .unwrap();
        let legacy = entries_for_account(&dir.path, "acct-1");
        assert_eq!(legacy[0].pid, None);
        assert!(!entry_is_owned_by_live_instance(
            legacy[0].pid,
            std::process::id(),
            |_| true
        ));
    }

    #[test]
    fn live_sibling_instance_owns_its_entries() {
        let own = std::process::id();
        // EXP-295: a second instance started from a COPIED data dir inherits
        // the live instance's entries — its cold-start reconcile must leave
        // them alone (ending them flips rows to `ended`, which the owning
        // instance reads as its kill-switch).
        assert!(entry_is_owned_by_live_instance(Some(own + 1), own, |_| true));
        // Owner gone (the crash / forced-logout orphan EXP-229 exists for).
        assert!(!entry_is_owned_by_live_instance(
            Some(own + 1),
            own,
            |_| false
        ));
        // Our own entries are never "another instance's" — the reconcile's
        // LocalSessions filter is what protects the live ones in-process.
        assert!(!entry_is_owned_by_live_instance(Some(own), own, |_| true));
    }

    #[test]
    fn reconcile_selects_only_real_orphans() {
        let own = std::process::id();
        let sibling = own + 1; // "alive" per the injected probe below.
        let entry = |id: &str, pid: Option<u32>| RegistryEntry {
            id: id.to_string(),
            account_id: "acct-1".to_string(),
            pid,
        };
        let entries = vec![
            entry("live-here", Some(own)),      // running in THIS process
            entry("orphan-here", Some(own)),    // ours, child already gone
            entry("live-sibling", Some(sibling)), // the EXP-295 case
            entry("orphan-sibling", Some(own + 2)), // sibling that crashed
            entry("legacy", None),              // pre-EXP-295 file
        ];
        let live_ids = vec!["live-here".to_string()];

        let stale = stale_ids(entries, &live_ids, own, |pid| pid == sibling);
        assert_eq!(
            stale,
            vec![
                "orphan-here".to_string(),
                "orphan-sibling".to_string(),
                "legacy".to_string()
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn process_liveness_probe() {
        // This test's own process is trivially alive.
        assert!(process_is_alive(std::process::id()));
        // PID 0 signals our own process group, and anything past pid_t's
        // positive range would wrap into a process-group probe — neither is a
        // session owner, both read as gone.
        assert!(!process_is_alive(0));
        assert!(!process_is_alive(u32::MAX - 1));
    }

    #[test]
    fn end_outcome_resolution_matrix() {
        assert!(end_outcome_resolves(&Ok(())));
        for status in [400u16, 403, 404] {
            assert!(end_outcome_resolves::<()>(&Err(runner_core::WorkError::Http {
                status,
                message: String::new(),
            })));
        }
        assert!(!end_outcome_resolves::<()>(&Err(runner_core::WorkError::Http {
            status: 500,
            message: String::new(),
        })));
        assert!(!end_outcome_resolves::<()>(&Err(runner_core::WorkError::Transport { message: "refused".into(), offline: false })));
        assert!(!end_outcome_resolves::<()>(&Err(runner_core::WorkError::Unauthorized)));
        // EXP-640: the min-version gate rejects the CALL, not the session —
        // the row is still `running` and must stay recorded.
        assert!(!end_outcome_resolves::<()>(&Err(runner_core::WorkError::UpgradeRequired)));
    }

    #[test]
    fn end_outcome_drops_the_entry_only_once_resolved() {
        let dir = TempDir::new("end-outcome");
        record(&dir.path, "sess-1", "acct-1");

        // EXP-640: a 426-gated end (the superseded build's quit-time sweep)
        // keeps the entry for the relaunched build's reconcile.
        on_end_outcome::<()>(&dir.path, "sess-1", &Err(runner_core::WorkError::UpgradeRequired));
        assert_eq!(session_ids_for_account(&dir.path, "acct-1"), vec!["sess-1"]);
        on_end_outcome::<()>(
            &dir.path,
            "sess-1",
            &Err(runner_core::WorkError::Transport { message: "refused".into(), offline: false }),
        );
        assert_eq!(session_ids_for_account(&dir.path, "acct-1"), vec!["sess-1"]);

        // A resolved end drops it.
        on_end_outcome(&dir.path, "sess-1", &Ok(()));
        assert!(session_ids_for_account(&dir.path, "acct-1").is_empty());

        // 404 = already swept server-side: resolved as well.
        record(&dir.path, "sess-2", "acct-1");
        on_end_outcome::<()>(
            &dir.path,
            "sess-2",
            &Err(runner_core::WorkError::Http {
                status: 404,
                message: String::new(),
            }),
        );
        assert!(session_ids_for_account(&dir.path, "acct-1").is_empty());
        // Unknown ids are a no-op either way.
        on_end_outcome::<()>(&dir.path, "sess-unknown", &Err(runner_core::WorkError::Unauthorized));
    }
}
