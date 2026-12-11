//! EXP-481: the desktop's device-state sync loop — the headless daemon's
//! twin, per signed-in account.
//!
//! Since EXP-481 the SERVER is the source of truth for device state: the
//! devices row's `launch_defaults` is canonical (settings.json converges),
//! `device_worktrees` mirrors the local inventory, and owner→device work
//! (worktree remove/prune) queues in `device_commands`. This loop:
//!
//! * heartbeats every [`HEARTBEAT_INTERVAL`] — online-ness now derives from
//!   `last_seen_at` freshness (`contract::DEVICE_ONLINE_WINDOW_MS`), and the
//!   beat doubles as the WORK PULL (pending commands + the authoritative
//!   launch defaults on a stamp mismatch);
//! * #FEED-210: keeps PRESENCE apart from the beat's slow body (agent
//!   status collectors, forced usage refreshes, commands): while a body runs past [`PRESENCE_AFTER`], a presence keeper
//!   sends a bare beat (live sessions + activity only), so a busy body never
//!   lets the 90s online window lapse and the server park healthy runs as
//!   `device_offline`;
//! * reacts to the relay `check_in` nudge with an immediate beat, and
//!   (EXP-490) raises the same nudge itself when the synced `devices` shape
//!   moves the own row's launch-defaults stamp — a mobile/web edit converges
//!   within ~a tick instead of a full heartbeat interval;
//! * reports the worktree inventory (fingerprint-damped) on session
//!   start/end, after command execution, and on a slow cadence, from its
//!   own thread (#EXP-2590: never inside the beat);
//! * converges launch defaults both ways — server edits apply to
//!   settings.json (through [`CodingHub`] so the pane + doctor + relay
//!   advertisement follow), local saves push up
//!   ([`push_local_defaults_if_changed`], called by `save_settings`).
//!
//! Threading: every git/tRPC touch runs on the background executor; entity
//! reads/writes marshal through `cx.update` (the steer_wiring pattern).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{App, AppContext as _, Global};

use crate::coding_flow::{CodingHub, LocalSessions};
use crate::queries;

/// EXP-481: 30s so one missed beat can't flap the 90s online window.
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
/// The nudge-poll granularity inside the beat loop.
const TICK: Duration = Duration::from_secs(1);
/// #FEED-210: a presence beat goes out once no heartbeat (the regular one or
/// an earlier presence beat) left for this long: one interval plus a margin
/// for an ordinary body, still well inside the server's 90s online window.
const PRESENCE_AFTER: Duration = Duration::from_secs(45);
/// #FEED-210: a regular beat whose body runs longer than this is logged with
/// its duration (the next incident names the slow beat instead of guessing).
const SLOW_BEAT: Duration = Duration::from_secs(20);
/// Inventory rescans are git work (one status per worktree) — off-cadence
/// scans only fire on real triggers; this is the slow safety cadence.
const INVENTORY_BEATS: u32 = 10;

#[derive(Default)]
struct DeviceSyncState {
    /// Stop flag per account — the loop's generation guard. Sign-out flips it
    /// and so does a restart for the same account (the newer loop replaces
    /// the older one), and a loop exits ONLY on its flag: a tick without a
    /// snapshot (EXP-1099) is skipped, never a reason to retire.
    by_account: HashMap<String, Arc<AtomicBool>>,
    /// EXP-490: the devices-shape watch per account (dropped on sign-out).
    watch_by_account: HashMap<String, gpui::Subscription>,
    /// The relay `check_in` flag — a nudge beats immediately.
    check_in: Arc<AtomicBool>,
    /// An out-of-cadence inventory report request (session start/end,
    /// command completion, a local prune).
    report_soon: Arc<AtomicBool>,
    /// One command batch / prune at a time.
    worker_busy: Arc<AtomicBool>,
    /// EXP-484 (D): the `agent_login` command ids this process is already
    /// running. A pending command rides EVERY heartbeat response until it is
    /// completed, and a login is completed only once its URL is on the grid —
    /// without this claim set the next beat would open a second tab.
    inflight_logins: Arc<Mutex<HashSet<String>>>,
    /// #FEED-356: the `agent_login_code` / `agent_login_cancel` ids this
    /// process already answered. They run at once on the foreground and
    /// their id is kept for good (a redelivery must not type a code twice),
    /// so they live apart from the claims of work still in flight: one code
    /// in [`Self::inflight_logins`] read as a command running forever and
    /// drained every later update's turns for hours.
    answered_once: Arc<Mutex<HashSet<String>>>,
    /// An `agent_update` finished on its own thread: the hub's doctor must
    /// re-probe (the Agents pane's version, the relay advertisement) and the
    /// next beat must carry the moved `agent_accounts.<agent>.version`. The
    /// thread cannot touch gpui, so it raises this and the loop's foreground
    /// half runs the refresh.
    doctor_soon: Arc<AtomicBool>,
    /// #FEED-211: the agent status collector — its passes run on their own
    /// thread, the beat carries its last payload.
    usage: coding::usage_worker::UsageWorker,
}

struct DeviceSyncGlobal(gpui::Entity<DeviceSyncState>);
impl Global for DeviceSyncGlobal {}

fn state(cx: &mut App) -> gpui::Entity<DeviceSyncState> {
    if let Some(global) = cx.try_global::<DeviceSyncGlobal>() {
        return global.0.clone();
    }
    let entity = cx.new(|_| DeviceSyncState::default());
    cx.set_global(DeviceSyncGlobal(entity.clone()));
    entity
}

/// The relay `check_in` hook ([`crate::steer_wiring`] hands it to the
/// control channel) — non-blocking by contract.
pub fn check_in_flag(cx: &mut App) -> Arc<AtomicBool> {
    let state = state(cx);
    state.read(cx).check_in.clone()
}

/// Ask for an out-of-cadence inventory report (a local prune just ran, a
/// session registered/ended).
pub fn report_soon(cx: &mut App) {
    let state = state(cx);
    state.read(cx).report_soon.store(true, Ordering::SeqCst);
}

/// EXP-484: beat NOW — used by [`CodingHub::refresh_agent_usage`] after a
/// login so the re-probed accounts (and any usage the poll policy lets
/// through) reach the row without waiting out the interval.
pub(crate) fn beat_soon(cx: &mut App) {
    let state = state(cx);
    state.read(cx).check_in.store(true, Ordering::SeqCst);
}

/// EXP-484 (D): the in-flight `agent_login` claim set.
pub(crate) fn inflight_logins(cx: &mut App) -> Arc<Mutex<HashSet<String>>> {
    let state = state(cx);
    state.read(cx).inflight_logins.clone()
}

/// #EXP-2144: a device command's work runs here (an agent sign-in, an agent
/// CLI's update, a prune): a restart would orphan it.
pub(crate) fn command_running(cx: &App) -> bool {
    cx.try_global::<DeviceSyncGlobal>().is_some_and(|global| {
        let state = global.0.read(cx);
        holds_restart(&state.worker_busy, &state.inflight_logins)
    })
}

/// [`command_running`]'s rule: a batch on the worker or a claim whose work
/// is still in flight. Pure.
fn holds_restart(worker_busy: &AtomicBool, inflight: &Mutex<HashSet<String>>) -> bool {
    worker_busy.load(Ordering::SeqCst) || inflight.lock().is_ok_and(|claims| !claims.is_empty())
}

/// #FEED-356: the command kinds answered on the spot whose id is still
/// never run twice (see [`DeviceSyncState::answered_once`]).
fn answered_at_once(kind: &str) -> bool {
    matches!(kind, "agent_login_code" | "agent_login_cancel")
}

/// The claim set a command of `kind` claims its id in.
fn claims_for<'a>(snapshot: &'a BeatSnapshot, kind: &str) -> &'a Mutex<HashSet<String>> {
    if answered_at_once(kind) { &snapshot.answered_once } else { &snapshot.inflight_logins }
}

/// Release a finished login's claim (its tab exited, or it never started).
/// A redelivery after this legitimately re-runs it — the command is only
/// still pending if `completeCommand` never landed.
pub(crate) fn release_login(command_id: &str, cx: &mut App) {
    if let Ok(mut inflight) = inflight_logins(cx).lock() {
        inflight.remove(command_id);
    }
}

/// Claim `id` for execution; `false` = this process is already running it
/// (a heartbeat redelivery), so the caller does NOTHING — neither a second
/// tab nor a completion.
fn claim_login(inflight: &Mutex<HashSet<String>>, id: &str) -> bool {
    match inflight.lock() {
        Ok(mut inflight) => inflight.insert(id.to_string()),
        // A poisoned lock must not spawn tabs in a loop — refuse.
        Err(_) => false,
    }
}

/// Start the loop for `account` (from `session::connect_account`, beside
/// `start_control_channel`). Restarting for the same account replaces the
/// old loop.
pub fn start_device_sync(account: &api::Account, cx: &mut App) {
    // #EXP-1727: a Local desktop is no device of any account.
    if account.is_local() {
        return;
    }
    let state_entity = state(cx);
    let account_id = account.id.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let (check_in, report_soon, worker_busy, doctor_soon) = state_entity.update(cx, |state, _| {
        if let Some(previous) = state.by_account.insert(account_id.clone(), stop.clone()) {
            previous.store(true, Ordering::SeqCst);
        }
        (
            state.check_in.clone(),
            state.report_soon.clone(),
            state.worker_busy.clone(),
            state.doctor_soon.clone(),
        )
    });
    // First-connect state: report the inventory once sessions settle.
    report_soon.store(true, Ordering::SeqCst);

    // EXP-490: realtime convergence — watch the synced devices shape and
    // raise the check_in nudge when the own row's launch-defaults stamp
    // moves, so a mobile/web edit beats on the next tick.
    let watch = watch_devices_shape(stop.clone(), check_in.clone(), cx);
    state_entity.update(cx, |state, _| match watch {
        Some(watch) => {
            state.watch_by_account.insert(account_id.clone(), watch);
        }
        None => {
            state.watch_by_account.remove(&account_id);
        }
    });

    // #FEED-210: when the last heartbeat left (either loop's): the presence
    // keeper beats only while the regular beat is late.
    let last_sent = Arc::new(Mutex::new(Instant::now()));
    spawn_presence_keeper(account_id.clone(), stop.clone(), last_sent.clone(), cx);

    cx.spawn(async move |cx| {
        // #FEED-245: wall time, not a tick count: on a congested main thread
        // each 1 s tick ran late and 30 ticks stretched past a minute (the
        // beat read "late" for hours while nothing was stuck).
        let mut last_beat: Option<Instant> = None; // beat immediately
        let mut beats_since_inventory = INVENTORY_BEATS; // scan on the first beat
        // #EXP-2590: the scan runs on its own thread; the beat only asks.
        let inventory = Arc::new(InventoryScan::default());
        // EXP-484: what this loop last SENT, so an unchanged agent status
        // never re-stamps `agent_usage_at` (a write every beat would make
        // the row churn for nothing).
        let sent_status = Arc::new(Mutex::new(AgentStatusSent::default()));
        // EXP-1099: failure streak + the optional-payload back-off.
        let health = Arc::new(Mutex::new(coding::logging::HeartbeatHealth::new()));
        // EXP-1099: why the last tick had no snapshot (logged on change only).
        let mut last_skip: Option<SnapshotSkip> = None;
        loop {
            cx.background_executor().timer(TICK).await;
            if stop.load(Ordering::SeqCst) {
                // #EXP-2091: ended on purpose, no stall (another account's
                // loop, or this account's next one, beats on).
                observability::stall::rest(observability::stall::Source::Heartbeat);
                return;
            }
            // #EXP-2091: the loop is alive; two minutes without this (the
            // main thread stuck, or one beat that never came back) and the
            // stall watchdog writes the thread stacks.
            observability::stall::beat(observability::stall::Source::Heartbeat);
            let nudged = check_in.swap(false, Ordering::SeqCst);
            if !nudged && last_beat.is_some_and(|at| at.elapsed() < HEARTBEAT_INTERVAL) {
                continue;
            }
            last_beat = Some(Instant::now());

            // Foreground snapshot: live sessions + the account's client.
            // EXP-1099: a missing snapshot (another account active, the tRPC
            // client absent for a tick) SKIPS this beat and retries on the
            // cadence. It never retires the loop — that left a machine
            // silently offline until the next sign-in. Only the stop flag
            // above ends it (sign-out, or a newer loop for this account).
            let snapshot = match cx.update(|cx| snapshot_for(&account_id, cx)) {
                Ok(snapshot) => {
                    if last_skip.take().is_some() {
                        log::info!("[device-sync] heartbeat resumed for account {account_id}");
                    }
                    snapshot
                }
                Err(skip) => {
                    if last_skip != Some(skip) {
                        match skip {
                            SnapshotSkip::NoClient => log::warn!(
                                "[device-sync] no tRPC client for the active account {account_id} — heartbeat skipped, retrying"
                            ),
                            SnapshotSkip::NotActive => log::info!(
                                "[device-sync] account {account_id} is not the active account — heartbeat paused"
                            ),
                        }
                    }
                    last_skip = Some(skip);
                    continue;
                }
            };
            beats_since_inventory = beats_since_inventory.saturating_add(1);
            let scan_due = snapshot.report_requested
                || report_soon.swap(false, Ordering::SeqCst)
                || beats_since_inventory >= INVENTORY_BEATS;

            let worker_busy = worker_busy.clone();
            let sent_status = sent_status.clone();
            let health = health.clone();
            let last_sent = last_sent.clone();
            let inventory = inventory.clone();
            let started = Instant::now();
            let outcome = cx
                .background_executor()
                .spawn({
                    let mut snapshot = snapshot.clone();
                    async move {
                        snapshot.add_sibling_live_ids();
                        // EXP-1099: a panic inside one beat (a collector, a
                        // command body, a reconcile) must not kill this
                        // detached loop without a trace — log it and beat
                        // again on the next cadence.
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            beat(
                                &snapshot,
                                scan_due,
                                &inventory,
                                &worker_busy,
                                &sent_status,
                                &health,
                                &last_sent,
                            )
                        }))
                        .unwrap_or_else(|payload| {
                            log::error!(
                                "[device-sync] heartbeat beat panicked: {} — the loop continues",
                                coding::logging::panic_message(payload.as_ref())
                            );
                            BeatOutcome::after_panic()
                        })
                    }
                })
                .await;
            let took = started.elapsed();
            if took >= SLOW_BEAT {
                log::warn!(
                    "[device-sync] a beat took {}s (scan_due: {scan_due}; {})",
                    took.as_secs(),
                    outcome.phases
                );
            }
            if scan_due {
                beats_since_inventory = 0;
            }
            if outcome.beat_again {
                // EXP-792: a forced usage refresh produced numbers AFTER this
                // beat's body was built — send them on the next tick.
                check_in.store(true, Ordering::SeqCst);
            }
            if doctor_soon.swap(false, Ordering::SeqCst) {
                // An agent CLI was just updated here: re-probe so the hub
                // (Settings → Agents, the advertisement) and the next beat's
                // account rows name the new version.
                let _ = cx.update(|cx| {
                    let hub = CodingHub::global(cx);
                    CodingHub::refresh_doctor(&hub, cx);
                });
                check_in.store(true, Ordering::SeqCst);
            }
            if let Some(status) = outcome.agent_status {
                // EXP-484: the toolbar and the device dialog read the OWN
                // machine's numbers from here, not from the round trip.
                let _ = cx.update(|cx| {
                    let hub = CodingHub::global(cx);
                    hub.update(cx, |hub, cx| {
                        // Always adopt the fresh stamps, but only repaint
                        // when the IDENTITY or the numbers moved: every pass
                        // restamps `checkedAt`, and a notify per beat would
                        // re-render the toolbar and the dialog for nothing.
                        let changed = agent_status_changed(hub.agent_status.as_ref(), &status);
                        hub.agent_status = Some(status);
                        if changed {
                            cx.notify();
                        }
                    });
                });
            }
            // EXP-484 (D): an `agent_login` command runs on the FOREGROUND —
            // it opens a terminal tab and watches its grid. EXP-765: so does
            // the code for it — the write goes into that tab's PTY.
            for command in outcome.deferred {
                let _ = cx.update(|cx| {
                    match command.kind.as_str() {
                        "agent_login_code" => crate::agent_login::enter_remote_code(command, cx),
                        // EXP-1626: stop the run the requester walked away from.
                        "agent_login_cancel" => crate::agent_login::cancel_remote_login(command, cx),
                        _ => crate::agent_login::start_remote_login(command, cx),
                    }
                });
            }
            if let Some(voice) = outcome.voice {
                // NEW-67: the member's voice settings (Settings → Voice) —
                // speak replies follows them on the foreground. #1278
                // review: only while this loop's account is still the
                // active one (a switch mid-beat never hands A's settings to B).
                let _ = cx.update(|cx| {
                    if crate::queries::active_account(cx).is_some_and(|active| active.id == account_id) {
                        // #EXP-2653: a claims file fsync and the speech
                        // worker's lock (a voice-data delete).
                        let _wait = main_wait::wait("voice.settings");
                        crate::talk_host::set_voice_settings(voice, cx);
                    }
                });
            }
            if outcome.defaults_changed {
                // The server copy landed in settings.json — reload the hub
                // so the Agents pane, the doctor and the relay advertisement
                // all follow (refresh_doctor → restart_control_channel).
                let _ = cx.update(|cx| reload_hub_settings(cx));
            } else if outcome.settings_moved {
                let _ = cx.update(|cx| adopt_disk_settings(cx));
            }
        }
    })
    .detach();
}

/// #FEED-210: whether the presence keeper beats now: no heartbeat left for
/// [`PRESENCE_AFTER`] (the regular beat's body is still busy).
fn presence_due(last_sent: Instant, now: Instant) -> bool {
    now.saturating_duration_since(last_sent) >= PRESENCE_AFTER
}

/// #FEED-210: the presence beat's body: the device, its live sessions and
/// their activity, nothing optional (no agent status, no readiness block:
/// those ride the regular beat). Its answer is ignored: pending commands
/// stay pending until the regular beat runs them (they ride every
/// response), and launch defaults converge there too.
fn presence_input<'a>(
    device_id: &'a str,
    active_sessions: u32,
    defaults_synced_at: Option<&'a str>,
    live_session_ids: Option<&'a [String]>,
    session_activity: &'a [api::devices::SessionActivity],
) -> api::devices::HeartbeatInput<'a> {
    api::devices::HeartbeatInput {
        device_id,
        active_sessions,
        defaults_synced_at,
        live_session_ids,
        session_activity: Some(session_activity),
        draining_for_update: coding::pickup::turns_held(),
        ..api::devices::HeartbeatInput::default()
    }
}

/// #FEED-210: the presence keeper beside the regular loop (same stop flag).
/// The regular beat runs collectors and commands in its
/// body; one that sits for minutes (a forced usage refresh, a slow keychain
/// or app-server probe) used to stop `last_seen_at` with it, and the server
/// parked this machine's busy runs `device_offline` while they kept running.
fn spawn_presence_keeper(
    account_id: String,
    stop: Arc<AtomicBool>,
    last_sent: Arc<Mutex<Instant>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            if stop.load(Ordering::SeqCst) {
                return;
            }
            if !presence_due(*lock_recover(&last_sent), Instant::now()) {
                continue;
            }
            // Stamped before the send either way: a skipped snapshot (another
            // account active, no client) or a failed beat waits a full
            // PRESENCE_AFTER, never retries at the tick.
            *lock_recover(&last_sent) = Instant::now();
            let Ok(mut snapshot) = cx.update(|cx| snapshot_for(&account_id, cx)) else {
                continue;
            };
            cx.background_executor()
                .spawn(async move {
                    snapshot.add_sibling_live_ids();
                    let synced_at =
                        coding::read_marker(&snapshot.settings_path, &snapshot.device_id).synced_at;
                    let input = presence_input(
                        &snapshot.device_id,
                        snapshot.active_sessions,
                        synced_at.as_deref(),
                        snapshot.heartbeat_live_ids.as_deref(),
                        &snapshot.session_activity,
                    );
                    match api::devices::heartbeat(&snapshot.trpc, &input) {
                        Ok(_) => log::info!(
                            "[device-sync] the beat is late — presence sent for {} live session(s)",
                            snapshot.active_sessions
                        ),
                        Err(err) => log::debug!("[device-sync] presence beat failed: {err}"),
                    }
                })
                .await;
        }
    })
    .detach();
}

/// Stop `account_id`'s loop (from the sign-out paths, beside
/// `stop_control_channel`).
pub fn stop_device_sync(account_id: &str, cx: &mut App) {
    let state = state(cx);
    state.update(cx, |state, _| {
        if let Some(stop) = state.by_account.remove(account_id) {
            stop.store(true, Ordering::SeqCst);
        }
        // Dropping the subscription detaches the shape watch; the stop flag
        // covers a same-tick notification already in flight.
        state.watch_by_account.remove(account_id);
    });
}

/// EXP-490: the shape-watch latch. Records `observed`; nudges only when a
/// PREVIOUSLY observed stamp changed. The first observation never nudges
/// (the loop's immediate first beat covers startup), and unchanged deltas —
/// `last_seen_at`/`active_sessions` noise from every device's beats,
/// including the Electric echo of our own — MUST stay silent, or the echo
/// would re-nudge the loop forever.
fn stamp_moved(last: &mut Option<Option<String>>, observed: Option<String>) -> bool {
    match last {
        Some(previous) if *previous == observed => false,
        Some(_) => {
            *last = Some(observed);
            true
        }
        None => {
            *last = Some(observed);
            false
        }
    }
}

/// Observe the synced `devices` collection and flip `check_in` when the OWN
/// row's `launch_defaults_updated_at` moves. Keys on the GUI's
/// [`steer::persistent_device_id`] — never the CLI daemon's sibling row.
/// `None` when the sync store is absent (headless tests); the heartbeat
/// cadence remains the fallback either way.
///
/// EXP-484: the watch stays keyed on `launch_defaults_updated_at` ALONE.
/// `agent_usage_at` moves every 3–10 minutes on its own (the collector's
/// poll policy), so nudging on it would turn every usage refresh into an
/// extra beat — which writes the row again, which nudges again.
fn watch_devices_shape(
    stop: Arc<AtomicBool>,
    check_in: Arc<AtomicBool>,
    cx: &mut App,
) -> Option<gpui::Subscription> {
    let devices = sync::Store::try_global(cx)?.collections().devices.clone();
    let device_id =
        steer::persistent_device_id(&crate::session::AuthContext::global(cx).data_dir);
    let mut last_stamp: Option<Option<String>> = None;
    Some(cx.observe(&devices, move |devices, cx| {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Some(observed) = devices
            .read(cx)
            .iter()
            .find(|row| row.device_id.as_deref() == Some(device_id.as_str()))
            .map(|row| row.launch_defaults_updated_at.clone())
        else {
            return; // own row not synced (yet) — nothing to converge from
        };
        if stamp_moved(&mut last_stamp, observed) {
            check_in.store(true, Ordering::SeqCst);
        }
    }))
}

// ---------------------------------------------------------------------------
// The blocking beat body (background executor)
// ---------------------------------------------------------------------------

/// Everything the background beat needs, snapshotted on the foreground.
#[derive(Clone)]
struct BeatSnapshot {
    trpc: Arc<api::TrpcClient>,
    device_id: String,
    /// The app data dir — EXP-637's `runs.json` lives here.
    data_dir: PathBuf,
    settings_path: PathBuf,
    repos_root: PathBuf,
    held_branches: HashSet<String>,
    active_sessions: u32,
    /// EXP-862: the row ids of the sessions this app is hosting right now —
    /// the removal guard's input (a live run's account must not be deleted
    /// out from under it).
    live_session_ids: Vec<String>,
    /// NEW-5: the heartbeat's `liveSessionIds` — every session a process of
    /// this machine runs (this app's, the pickup's in flight, the ones
    /// awaiting the startup re-claim, a live sibling's); `None` past the cap.
    heartbeat_live_ids: Option<Vec<String>>,
    /// EXP-1374: the heartbeat's `sessionActivity` — each engine this app
    /// hosts, with the wall-clock time of its last activity.
    session_activity: Vec<api::devices::SessionActivity>,
    report_requested: bool,
    /// EXP-484: the live settings + doctor report the agent-status collector
    /// runs against. `None` doctor = the first probe has not landed yet;
    /// the beat then simply reports no agent status.
    settings: coding::Settings,
    doctor: Option<coding::DoctorReport>,
    /// EXP-484 (D): the shared `agent_login` claim set (see [`claim_login`]);
    /// an `agent_update` claims it too (its thread reports itself).
    inflight_logins: Arc<Mutex<HashSet<String>>>,
    /// See [`DeviceSyncState::answered_once`].
    answered_once: Arc<Mutex<HashSet<String>>>,
    /// See [`DeviceSyncState::doctor_soon`].
    doctor_soon: Arc<AtomicBool>,
    /// #FEED-211: see [`DeviceSyncState::usage`].
    usage: coding::usage_worker::UsageWorker,
    /// The beat-now flag: a usage pass or refresh that landed new numbers
    /// raises it.
    check_in: Arc<AtomicBool>,
    /// NEW-78 / NEW-55: the voice rows the readiness block carries (the
    /// member's voice device: the microphone while a key is bound or the
    /// wake word is on, speech, and S-3's wake word row).
    voice: crate::device_readiness::VoiceRows,
}

/// What this loop last SENT, so an unchanged payload is left off the beat
/// entirely (the server stamps `agent_usage_at` on every write, and that
/// column moves the row for every synced client).
///
/// The two halves compare DIFFERENTLY on purpose. Every collection pass
/// restamps `checkedAt` on every account, so comparing serialized accounts
/// JSON would ship a write on all 30s — the identity key
/// (`agent_accounts::accounts_key`, sans `checked_at`) is the real change
/// signal. Usage compares as JSON: its `fetched_at` only moves on an actual
/// fetch, which IS a change worth sending.
#[derive(Default)]
struct AgentStatusSent {
    accounts_key: Option<String>,
    usage: Option<String>,
    /// EXP-1196: the readiness block's `device_doctor::items_key` as last
    /// accepted (`checkedAt` excluded, so an unchanged block never rides).
    doctor_key: Option<String>,
    /// #EXP-2248: the Models report's `etalk::device_models::key` as last
    /// accepted (a download moves it at most in whole percent steps).
    models_key: Option<String>,
}

/// What one beat has to write, with the accounts identity key that decides
/// it (recorded only once the server accepts the beat).
#[derive(Default)]
struct StatusWrites {
    accounts: Option<serde_json::Value>,
    accounts_key: Option<String>,
    usage: Option<serde_json::Value>,
}

/// EXP-1099: why a tick had no [`BeatSnapshot`] — both are skips, never a
/// reason to retire the loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnapshotSkip {
    /// No active account, or a different one (an account switch).
    NotActive,
    /// The active account has no tRPC client right now.
    NoClient,
}

impl BeatSnapshot {
    /// #EXP-2653: the heartbeat's live ids plus a live sibling's (the
    /// session registry), capped; on a background thread.
    fn add_sibling_live_ids(&mut self) {
        let Some(ids) = self.heartbeat_live_ids.take() else { return };
        self.heartbeat_live_ids = cap_live_ids(ids, crate::session_registry::live_ids(&self.data_dir));
    }
}

/// The heartbeat's `liveSessionIds`: both sets, sorted and deduped; `None`
/// past the cap. Pure.
fn cap_live_ids(here: Vec<String>, siblings: Vec<String>) -> Option<Vec<String>> {
    let ids: std::collections::BTreeSet<String> = here.into_iter().chain(siblings).collect();
    (ids.len() <= api::devices::LIVE_SESSION_IDS_CAP).then(|| ids.into_iter().collect())
}

fn snapshot_for(account_id: &str, cx: &mut App) -> Result<BeatSnapshot, SnapshotSkip> {
    let account = queries::active_account(cx).ok_or(SnapshotSkip::NotActive)?;
    if account.id != account_id {
        return Err(SnapshotSkip::NotActive);
    }
    let trpc = Arc::new(queries::trpc_client(cx).ok_or(SnapshotSkip::NoClient)?);
    let data_dir = crate::session::AuthContext::global(cx).data_dir.clone();
    let device_id = steer::persistent_device_id(&data_dir);
    let settings_path = coding::Settings::default_path(&data_dir);
    let sessions = LocalSessions::global(cx);
    let sessions = sessions.read(cx);
    let held_branches: HashSet<String> =
        sessions.held_branches().map(str::to_string).collect();
    let live_session_ids = sessions.session_ids();
    // #FEED-363: the login guard counts only engines still running.
    let running_session_ids = sessions.running_session_ids();
    let active_sessions = live_session_ids.len() as u32;
    // #EXP-2653: a live sibling's sessions are added off the main thread
    // ([`BeatSnapshot::add_sibling_live_ids`]): the registry is a file, and
    // each entry's liveness probe a `tasklist` run on Windows.
    let heartbeat_live_ids = {
        let mut ids: std::collections::BTreeSet<String> = live_session_ids.iter().cloned().collect();
        ids.extend(crate::session_pickup::hosted_ids(cx));
        ids.extend(crate::session_registry::left_behind());
        Some(ids.into_iter().collect::<Vec<_>>())
    };
    let session_activity: Vec<api::devices::SessionActivity> = sessions
        .acp_hosts()
        .iter()
        .map(|engine| api::devices::SessionActivity {
            session_id: engine.session_id().to_string(),
            at: coding::agent_accounts::iso_from_system_time(engine.last_activity_at()),
        })
        .collect();
    // #EXP-2248: what the Models report reads of the speech worker.
    publish_models_live(cx);
    let hub = CodingHub::global(cx);
    let (settings, doctor) = {
        let hub = hub.read(cx);
        (hub.settings.clone(), hub.doctor.report.clone())
    };
    let inflight_logins = inflight_logins(cx);
    let (answered_once, doctor_soon, usage, check_in) = {
        let state = state(cx);
        let state = state.read(cx);
        (state.answered_once.clone(), state.doctor_soon.clone(), state.usage.clone(), state.check_in.clone())
    };
    Ok(BeatSnapshot {
        trpc,
        device_id,
        data_dir,
        repos_root: settings.repos_root_path(),
        settings_path,
        held_branches,
        active_sessions,
        live_session_ids: running_session_ids,
        heartbeat_live_ids,
        session_activity,
        report_requested: false,
        settings,
        doctor,
        inflight_logins,
        answered_once,
        doctor_soon,
        usage,
        check_in,
        voice: crate::device_readiness::voice_rows(cx),
    })
}

struct BeatOutcome {
    defaults_changed: bool,
    /// EXP-1158: settings.json differs from the hub's copy without a server
    /// apply — another writer moved it (the launcher's last used stamp, which
    /// this beat just pushed). The hub reloads LIGHTLY so a later UI save
    /// cannot write the stale value back.
    settings_moved: bool,
    /// EXP-484: this pass's agent status (accounts + usage), for the hub
    /// snapshot the toolbar and the device dialog read.
    agent_status: Option<coding::agent_usage::AgentStatusPayload>,
    /// EXP-484 (D): commands that must run on the FOREGROUND (an
    /// `agent_login` opens a terminal tab), already claimed.
    deferred: Vec<api::devices::PendingCommand>,
    /// EXP-792: a command produced state this beat's body predates (a
    /// forced usage refresh) — nudge the next beat.
    beat_again: bool,
    /// NEW-67: the member's voice settings off this beat (every beat
    /// carries them; `None` = an older server or a failed beat).
    voice: Option<etalk::voice::VoiceSettings>,
    /// #FEED-211: where this body's time went, for the slow-beat line.
    phases: String,
}

impl BeatOutcome {
    /// EXP-1099: a beat that panicked — change nothing; the next cadence
    /// beats again.
    fn after_panic() -> Self {
        Self {
            defaults_changed: false,
            settings_moved: false,
            agent_status: None,
            deferred: Vec::new(),
            beat_again: false,
            voice: None,
            phases: String::new(),
        }
    }
}

/// Clears the one-batch-at-a-time flag on drop — including a command body's
/// panic (EXP-1099), which would otherwise leave every later command batch
/// refused for the life of the process.
struct BusyGuard<'a>(&'a AtomicBool);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A lock that survives an earlier beat's panic: the guarded state is plain
/// bookkeeping, and a poisoned lock would silently drop the agent/MCP payload
/// forever.
fn lock_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What [`run_device_command`] did with one command.
enum CommandDisposition {
    /// Ran (or refused) it and reported back.
    Completed,
    /// EXP-792: ran a forced usage refresh — reported back, and these are
    /// the numbers the hub and the next beat should carry.
    Refreshed(coding::agent_usage::AgentStatusPayload),
    /// Claimed it for the foreground — nothing has been reported yet.
    Deferred(api::devices::PendingCommand),
    /// A redelivery of a command this process is already running: do
    /// NOTHING. Completing it would answer the in-flight run's own row.
    AlreadyRunning,
    /// Claimed and handed to its own thread (an `agent_update` — minutes of
    /// download must not hold the beat); that thread reports the outcome.
    Spawned,
}

/// One heartbeat + work pull, then (when due) asks for an inventory report
/// ([`InventoryScan`], never on this thread). Blocking.
fn beat(
    snapshot: &BeatSnapshot,
    scan_due: bool,
    inventory: &Arc<InventoryScan>,
    worker_busy: &Arc<AtomicBool>,
    sent_status: &Mutex<AgentStatusSent>,
    health: &Mutex<coding::logging::HeartbeatHealth>,
    last_sent: &Mutex<Instant>,
) -> BeatOutcome {
    let mut rescan = false;
    let mut defaults_changed = false;
    let mut deferred = Vec::new();
    let mut beat_again = false;
    let mut voice: Option<etalk::voice::VoiceSettings> = None;
    // #FEED-211: each phase's share of the body, named by the slow-beat line.
    let mut clock = Instant::now();
    let mut phases: Vec<(&'static str, Duration)> = Vec::new();
    let mut lap = |phase: &'static str, phases: &mut Vec<(&'static str, Duration)>| {
        let now = Instant::now();
        phases.push((phase, now.saturating_duration_since(clock)));
        clock = now;
    };
    let synced_at = coding::read_marker(&snapshot.settings_path, &snapshot.device_id).synced_at;

    // EXP-484: refresh whatever the poll policy says is due (keychain reads,
    // one HTTPS GET, a `codex app-server` spawn — seconds of blocking work,
    // which is why this only ever runs here, on the background executor) and
    // attach the result only when it CHANGED. `agent_usage_at` is stamped on
    // every accepted write, and that column is synced to every client.
    //
    // EXP-951: a shots capture (`EXP_DEV_AGENT_ACCOUNT`) never probes at all
    // and reports the demo accounts + usage instead — the capture host's row
    // is photographed on the Agents screen.
    //
    // #FEED-211: the pass runs on its OWN thread ([`coding::usage_worker`]):
    // this beat starts one when none is in flight and carries what the last
    // one landed (`stale` once it is old), so a slow pass never holds the
    // heartbeat. A pass that moved something beats again at once.
    let mut agent_status = crate::device_settings::dev_agent_status().or_else(|| {
        let report = snapshot.doctor.clone()?;
        let (data_dir, settings) = (snapshot.data_dir.clone(), snapshot.settings.clone());
        let check_in = Arc::clone(&snapshot.check_in);
        snapshot.usage.start(
            move || coding::agent_usage::collect_if_due(&data_dir, &settings, &report, now_unix_secs()),
            move |changed| {
                if changed {
                    check_in.store(true, Ordering::SeqCst);
                }
            },
        );
        snapshot.usage.latest()
    });
    let mut writes = pending_status_writes(agent_status.as_ref(), sent_status);
    // EXP-1099: after the server refused a beat carrying this optional
    // payload (a 4xx), the next beat(s) go out BARE so `last_seen_at` still
    // lands; nothing is recorded as sent, so it rides again once a beat
    // succeeds.
    let include_optional = lock_recover(health).begin_beat();
    if !include_optional {
        writes = StatusWrites::default();
    }
    // EXP-1196: the readiness block rides only when its items moved since
    // the last accepted beat (and never before the first doctor probe).
    let device_doctor = snapshot.doctor.as_ref().map(|report| {
        let mut doctor = coding::device_doctor::current(&snapshot.settings, &snapshot.data_dir, report);
        crate::device_readiness::add_voice_rows(&mut doctor, snapshot.voice.clone());
        // #FEED-192: says so when the key holder is not running.
        coding::device_doctor::add_key_holder(
            &mut doctor,
            !coding::sealing::key_holder_missing(),
            coding::sealing::holder_off_reason().map(coding::sealing::HolderOff::detail),
        );
        doctor
    });
    let doctor_write = device_doctor.as_ref().and_then(|doctor| {
        let key = coding::device_doctor::items_key(doctor);
        if !include_optional || lock_recover(sent_status).doctor_key.as_deref() == Some(key.as_str()) {
            return None;
        }
        serde_json::to_value(doctor).ok().map(|value| (value, key))
    });
    // #EXP-2248: the Models report rides only when it changed.
    let models_write = include_optional
        .then(|| etalk_engine::device_models::report(&snapshot.data_dir))
        .and_then(|report| {
            let key = etalk::device_models::key(&report);
            if lock_recover(sent_status).models_key.as_deref() == Some(key.as_str()) {
                return None;
            }
            serde_json::to_value(&report).ok().map(|value| (value, key))
        });
    let carried_optional = writes.accounts.is_some()
        || writes.usage.is_some()
        || doctor_write.is_some()
        || models_write.is_some();

    lap("status", &mut phases);
    let sent = api::devices::heartbeat(
        &snapshot.trpc,
        &api::devices::HeartbeatInput {
            device_id: &snapshot.device_id,
            active_sessions: snapshot.active_sessions,
            defaults_synced_at: synced_at.as_deref(),
            // EXP-484 (A3): both are `None` on a beat with nothing new to
            // say, which keeps the historic body byte-for-byte.
            agent_accounts: writes.accounts.as_ref(),
            agent_usage: writes.usage.as_ref(),
            doctor: doctor_write.as_ref().map(|(value, _)| value),
            models: models_write.as_ref().map(|(value, _)| value),
            // NEW-5: a busy row on this device missing from it is a dead
            // process to the server.
            live_session_ids: snapshot.heartbeat_live_ids.as_deref(),
            // EXP-1374: skipped when empty.
            session_activity: Some(&snapshot.session_activity),
            // #FEED-321: skipped when false.
            draining_for_update: coding::pickup::turns_held(),
        },
    );
    lap("heartbeat", &mut phases);
    // #FEED-210: presence is current again (sent or failed alike: a failing
    // network fails the keeper's bare beat too, so it waits a full window).
    *lock_recover(last_sent) = Instant::now();
    match sent {
        Ok(result) => {
            voice = result.voice.clone();
            lock_recover(health).on_ok("[device-sync]", carried_optional);
            // Accepted — remember what the row now carries, so the next
            // unchanged pass sends nothing.
            record_status_sent(&writes, sent_status);
            if let Some((_, key)) = &doctor_write {
                lock_recover(sent_status).doctor_key = Some(key.clone());
            }
            if let Some((_, key)) = &models_write {
                lock_recover(sent_status).models_key = Some(key.clone());
            }
            // #EXP-2154: a team's agents hear of a low disk (opt-in).
            coding::disk_alert::beat(
                &snapshot.trpc,
                &snapshot.data_dir,
                &snapshot.settings.repos_root_path(),
                &snapshot.device_id,
            );
            // #EXP-2582: the machine queue's grants wake their sessions.
            coding::lane_queue::report_wakes(&snapshot.trpc);
            // #FEED-164 TWINS UPGRADE: an old twin pick becomes its
            // connector id first, so the reconcile below pushes it (the hub
            // adopts the file as `settings_moved`).
            coding::upgrade_display_pick(&snapshot.settings_path);
            // `ok: false` (row removed) heals via the control channel's own
            // register on its next re-dial; the beat keeps running.
            // #EXP-2659: while one of the hub's saves is queued the file
            // is older than the hub: no reconcile reads it (the next beat
            // does, the stamps unchanged).
            let file_current = crate::coding_flow::SettingsWriter::global().is_current();
            if !file_current {
                log::debug!("[device-sync] a settings save is queued; the defaults reconcile waits a beat");
            } else if result.launch_defaults.is_some() || result.launch_defaults_updated_at.is_some() {
                defaults_changed = reconcile_server_defaults(
                    snapshot,
                    result.launch_defaults.as_ref(),
                    result.launch_defaults_updated_at.as_deref(),
                );
            } else if result.ok {
                // No payload = the server judged the stamps EQUAL. Queued
                // dirty pushes, hand-edit drift and the first-ever seed must
                // still act (EXP-490 — the retry the module doc promises).
                defaults_changed = reconcile_local_defaults(snapshot);
            }
            if !result.commands.is_empty() {
                // One batch at a time — a long prune must not pile up.
                if worker_busy
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
                {
                    let _busy = BusyGuard(worker_busy);
                    for command in &result.commands {
                        match run_device_command(snapshot, command) {
                            CommandDisposition::Deferred(command) => deferred.push(command),
                            CommandDisposition::Refreshed(status) => {
                                snapshot.usage.publish(status.clone());
                                agent_status = Some(status);
                                beat_again = true;
                            }
                            CommandDisposition::Completed
                            | CommandDisposition::AlreadyRunning
                            | CommandDisposition::Spawned => {}
                        }
                    }
                    drop(_busy);
                    // Commands change the inventory — rescan below.
                    rescan = true;
                }
            }
        }
        Err(err) => lock_recover(health).on_err("[device-sync]", &err, carried_optional),
    }

    lap("commands", &mut phases);
    inventory.request(snapshot, scan_due, rescan);
    // #EXP-2659: a file older than the hub (its own save still queued) is
    // no move.
    let settings_moved = !defaults_changed
        && crate::coding_flow::settings_moved_on_disk(&crate::coding_flow::SettingsWriter::global(), &snapshot.settings_path, &snapshot.settings);
    BeatOutcome {
        defaults_changed,
        settings_moved,
        agent_status,
        deferred,
        beat_again,
        voice,
        phases: phases
            .iter()
            .map(|(phase, took)| format!("{phase} {:.1}s", took.as_secs_f64()))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn now_unix_secs() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

/// Which halves of the agent status this beat has to write: the serialized
/// value when it differs from the last accepted one, `None` when it doesn't
/// (see [`AgentStatusSent`] for why the two halves compare differently).
fn pending_status_writes(
    status: Option<&coding::agent_usage::AgentStatusPayload>,
    sent: &Mutex<AgentStatusSent>,
) -> StatusWrites {
    let Some(status) = status else {
        return StatusWrites::default();
    };
    let sent = lock_recover(sent);
    let key = coding::agent_accounts::accounts_key(&status.accounts);
    let accounts = status
        .accounts_json()
        .filter(|_| sent.accounts_key.as_deref() != Some(key.as_str()));
    let usage = status
        .usage_json()
        .filter(|usage| Some(usage.to_string()) != sent.usage);
    StatusWrites {
        accounts_key: accounts.is_some().then_some(key),
        accounts,
        usage,
    }
}

/// Record what the server accepted (only after an `Ok` heartbeat — a failed
/// beat must resend on the next one).
fn record_status_sent(writes: &StatusWrites, sent: &Mutex<AgentStatusSent>) {
    let mut sent = lock_recover(sent);
    if let Some(key) = writes.accounts_key.clone() {
        sent.accounts_key = Some(key);
    }
    if let Some(usage) = &writes.usage {
        sent.usage = Some(usage.to_string());
    }
}

/// Whether a freshly collected status is a real change from the one the hub
/// already holds — the same identity rule the heartbeat uses, so a pass that
/// only restamped `checkedAt` does not repaint every surface reading it.
fn agent_status_changed(
    previous: Option<&coding::agent_usage::AgentStatusPayload>,
    next: &coding::agent_usage::AgentStatusPayload,
) -> bool {
    let Some(previous) = previous else {
        return true;
    };
    coding::agent_accounts::accounts_key(&previous.accounts)
        != coding::agent_accounts::accounts_key(&next.accounts)
        || previous.usage != next.usage
}

/// Apply/push against an OBSERVED server defaults copy. Returns whether
/// settings.json changed (the caller reloads the hub).
fn reconcile_server_defaults(
    snapshot: &BeatSnapshot,
    server_defaults: Option<&serde_json::Value>,
    server_stamp: Option<&str>,
) -> bool {
    let settings = coding::Settings::load(&snapshot.settings_path);
    let fingerprint = coding::defaults_fingerprint(&settings);
    let marker = coding::read_marker(&snapshot.settings_path, &snapshot.device_id);
    match coding::reconcile(
        &marker,
        &fingerprint,
        server_stamp,
        server_defaults.is_some(),
    ) {
        coding::ReconcileAction::Noop => false,
        coding::ReconcileAction::ApplyServer => match server_defaults {
            Some(value) => apply_server_defaults(snapshot, value, server_stamp),
            None => push_defaults(snapshot, &settings, &marker),
        },
        coding::ReconcileAction::PushLocal => push_defaults(snapshot, &settings, &marker),
    }
}

/// No fresh server copy this beat — the stamps matched, so reconcile purely
/// against local state (dirty retry, hand-edit drift, first-ever seed).
/// `ApplyServer` is unreachable: the observed stamp IS the marker's.
fn reconcile_local_defaults(snapshot: &BeatSnapshot) -> bool {
    let settings = coding::Settings::load(&snapshot.settings_path);
    let fingerprint = coding::defaults_fingerprint(&settings);
    let marker = coding::read_marker(&snapshot.settings_path, &snapshot.device_id);
    match coding::reconcile(
        &marker,
        &fingerprint,
        marker.synced_at.as_deref(),
        marker.synced_at.is_some(),
    ) {
        coding::ReconcileAction::PushLocal => push_defaults(snapshot, &settings, &marker),
        _ => false,
    }
}

fn apply_server_defaults(
    snapshot: &BeatSnapshot,
    value: &serde_json::Value,
    stamp: Option<&str>,
) -> bool {
    let patch: coding::DefaultsPatch = match serde_json::from_value(value.clone()) {
        Ok(patch) => patch,
        Err(err) => {
            log::warn!("[device-sync] unparsable server defaults ignored: {err}");
            return false;
        }
    };
    let mut settings = coding::Settings::load(&snapshot.settings_path);
    let changed = coding::apply_defaults_patch(&mut settings, &patch);
    if changed {
        if let Err(err) = settings.save(&snapshot.settings_path) {
            log::warn!("[device-sync] defaults save failed: {err}");
            return false;
        }
        log::info!("[device-sync] applied server launch defaults");
    }
    // Clamped fields are NOT pushed back (ping-pong); the stamp still
    // records so the apply never loops. #FEED-161 UPGRADE: a Work screen
    // pick the row has never carried queues a push for the next beat.
    let marker = coding::SyncMarker {
        synced_at: stamp.map(str::to_string),
        dirty: coding::display_push_pending(&settings),
        hash: Some(coding::defaults_fingerprint(&settings)),
    };
    let _ = coding::write_marker(&snapshot.settings_path, &snapshot.device_id, &marker);
    changed
}

/// Returns whether settings.json changed (only the conflict arm can — an
/// adopted server copy must reload the hub like any other apply).
fn push_defaults(
    snapshot: &BeatSnapshot,
    settings: &coding::Settings,
    marker: &coding::SyncMarker,
) -> bool {
    let wire = serde_json::to_value(coding::defaults_wire(settings))
        .expect("defaults serialize cannot fail");
    let expected = api::devices::ExpectedStamp::Expect(marker.synced_at.as_deref());
    match api::devices::set_launch_defaults(&snapshot.trpc, &snapshot.device_id, &wire, expected) {
        Ok(result) if result.conflict => {
            log::info!("[device-sync] defaults push conflicted — adopting the server copy");
            match result.launch_defaults.as_ref() {
                Some(value) => apply_server_defaults(
                    snapshot,
                    value,
                    result.launch_defaults_updated_at.as_deref(),
                ),
                None => false,
            }
        }
        Ok(result) => {
            let marker = coding::SyncMarker {
                synced_at: result.launch_defaults_updated_at,
                dirty: false,
                hash: Some(coding::defaults_fingerprint(settings)),
            };
            let _ = coding::write_marker(&snapshot.settings_path, &snapshot.device_id, &marker);
            // #FEED-161: the row carries this device's Work screen now.
            if let Err(err) = coding::mark_display_pushed(&snapshot.settings_path) {
                log::debug!("[device-sync] pushed-flag save failed: {err}");
            }
            false
        }
        Err(err) => {
            log::debug!("[device-sync] defaults push failed ({err}) — queued");
            let queued = coding::SyncMarker {
                dirty: true,
                synced_at: marker.synced_at.clone(),
                hash: marker.hash.clone(),
            };
            let _ = coding::write_marker(&snapshot.settings_path, &snapshot.device_id, &queued);
            false
        }
    }
}

/// EXP-481: called by `CodingHub::save_settings` AFTER a successful save —
/// push the launch defaults up when they changed (offline queues via the
/// dirty marker; the beat retries). Background-executed by the caller.
pub(crate) fn push_local_defaults_if_changed(
    trpc: api::TrpcClient,
    settings_path: PathBuf,
    data_dir: PathBuf,
    device_id: String,
    settings: coding::Settings,
) {
    let marker = coding::read_marker(&settings_path, &device_id);
    let fingerprint = coding::defaults_fingerprint(&settings);
    if !marker.dirty && marker.hash.as_deref() == Some(fingerprint.as_str()) {
        return; // paths/prefs-only save — nothing launch-default changed
    }
    let snapshot = BeatSnapshot {
        trpc: Arc::new(trpc),
        device_id,
        data_dir: data_dir.clone(),
        settings_path,
        repos_root: settings.repos_root_path(),
        held_branches: HashSet::new(),
        active_sessions: 0,
        live_session_ids: Vec::new(),
        heartbeat_live_ids: None,
        session_activity: Vec::new(),
        report_requested: false,
        // Defaults-push only — this snapshot never beats, collects or runs
        // a command.
        settings: settings.clone(),
        doctor: None,
        inflight_logins: Arc::new(Mutex::new(HashSet::new())),
        answered_once: Arc::new(Mutex::new(HashSet::new())),
        doctor_soon: Arc::new(AtomicBool::new(false)),
        usage: Default::default(),
        check_in: Arc::new(AtomicBool::new(false)),
        voice: Default::default(),
    };
    push_defaults(&snapshot, &settings, &marker);
}

// ---------------------------------------------------------------------------
// Commands + inventory (the daemon's run_device_command twin)
// ---------------------------------------------------------------------------

fn run_device_command(
    snapshot: &BeatSnapshot,
    command: &api::devices::PendingCommand,
) -> CommandDisposition {
    // EXP-484 (D): a login is not a background job — it opens a terminal
    // tab and is answered the moment its URL is on the grid, so it is
    // CLAIMED here and handed to the foreground. A redelivery of a claimed
    // id is dropped without a completion.
    if command.kind == "agent_login" {
        // The ONE parse the foreground login runs as well (EXP-827: agent,
        // switch and the profile half). An unknown agent's sign-in is
        // prompt with no device-code flow to hand back, so it is refused
        // here, local only (the server refuses it too).
        if let Err(refusal) = coding::agent_login::parse_login_payload(&command.payload) {
            complete(snapshot, &command.id, false, &refusal);
            return CommandDisposition::Completed;
        }
        if !claim_login(&snapshot.inflight_logins, &command.id) {
            return CommandDisposition::AlreadyRunning;
        }
        return CommandDisposition::Deferred(command.clone());
    }
    // #EXP-2248: a model command (device-models.json `commands`): run on
    // this device against its report now, completed with its sentence.
    if let Some(action) = etalk::device_models::action_of(&command.kind) {
        let (ok, message) = run_model_command(&snapshot.data_dir, action, &command.payload);
        complete(snapshot, &command.id, ok, &message);
        return CommandDisposition::Completed;
    }
    // #EXP-2174: one CI job; its own thread declines, or claims, runs and
    // finishes it (Linux only: elsewhere this app never advertised the cap).
    if command.kind == ci_runner::CI_JOB_COMMAND {
        match crate::ci_runner_host::runner() {
            Some(runner) => {
                ci_runner::handle(&runner, &snapshot.trpc, &snapshot.device_id, &command.id, &command.payload);
                return CommandDisposition::Spawned;
            }
            None => {
                complete(snapshot, &command.id, false, crate::ci_runner_host::UNAVAILABLE);
                return CommandDisposition::Completed;
            }
        }
    }
    // #EXP-2304: one eCode git job, like the daemon's: its own thread runs
    // it in a child inside the CI sandbox and completes it with the answer.
    if command.kind == ci_runner::ECODE_JOB_COMMAND {
        match crate::ci_runner_host::runner() {
            Some(runner) => {
                ci_runner::ecode_jobs::handle(&runner, &snapshot.trpc, &command.id, &command.payload);
                return CommandDisposition::Spawned;
            }
            None => {
                complete(snapshot, &command.id, false, crate::ci_runner_host::UNAVAILABLE);
                return CommandDisposition::Completed;
            }
        }
    }
    // EXP-765: the code claude's browser page handed the requester — typed
    // into the login tab on the foreground, the only place the PTY handle
    // lives. Same claim set: it completes at once, but the completion is a
    // background call and the next beat must not type the code twice.
    if command.kind == "agent_login_code" {
        let agent = command.payload["agent"].as_str().unwrap_or_default();
        let code = command.payload["code"].as_str().unwrap_or_default().trim();
        if coding::CodingAgent::parse(agent).is_none() || code.is_empty() {
            complete(snapshot, &command.id, false, "Malformed command payload.");
            return CommandDisposition::Completed;
        }
        if !claim_login(claims_for(snapshot, &command.kind), &command.id) {
            return CommandDisposition::AlreadyRunning;
        }
        return CommandDisposition::Deferred(command.clone());
    }
    // EXP-1626: the requester closed its sign-in dialog — the run to stop
    // lives on the foreground (its tab), so the cancel goes there, claimed
    // like a code so a redelivery never runs it twice.
    if command.kind == "agent_login_cancel" {
        if let Err(refusal) = coding::agent_login::parse_cancel_payload(&command.payload) {
            complete(snapshot, &command.id, false, &refusal);
            return CommandDisposition::Completed;
        }
        if !claim_login(claims_for(snapshot, &command.kind), &command.id) {
            return CommandDisposition::AlreadyRunning;
        }
        return CommandDisposition::Deferred(command.clone());
    }
    // The agent CLI's own self-updater (`claude update` / `codex update`),
    // requested from the device settings dialog — the daemon's arm twin.
    // Minutes of download, so it runs on its own thread and completes
    // itself; the claim set keeps a redelivered id from starting a second
    // updater. Live sessions keep running (their binary stays mapped); the
    // finished thread raises `doctor_soon` so the hub re-probes and the next
    // beat carries the new version.
    if command.kind == coding::AGENT_UPDATE_COMMAND {
        let agent = command.payload["agent"].as_str().unwrap_or_default();
        let Some(agent) = coding::CodingAgent::parse(agent) else {
            complete(snapshot, &command.id, false, "Malformed command payload.");
            return CommandDisposition::Completed;
        };
        if !claim_login(&snapshot.inflight_logins, &command.id) {
            return CommandDisposition::AlreadyRunning;
        }
        let trpc = Arc::clone(&snapshot.trpc);
        let settings = snapshot.settings.clone();
        let command_id = command.id.clone();
        let claimed = Arc::clone(&snapshot.inflight_logins);
        let doctor_soon = Arc::clone(&snapshot.doctor_soon);
        let data_dir = snapshot.data_dir.clone();
        let spawned = std::thread::Builder::new()
            .name("exp-agent-update".to_string())
            .spawn(move || {
                log::info!("[device-sync] agent update: running {} update", agent.id());
                let (ok, message) = match coding::update_agent(&settings, &data_dir, agent) {
                    Ok(outcome) => (true, outcome.message()),
                    Err(error) => (false, error),
                };
                log::info!("[device-sync] agent update ({}): {message}", agent.id());
                match api::devices::complete_command(&trpc, &command_id, ok, Some(&message)) {
                    Ok(true) => {}
                    Ok(false) => log::warn!(
                        "[device-sync] completeCommand {command_id}: the row was no longer pending"
                    ),
                    Err(err) => log::warn!(
                        "[device-sync] completeCommand {command_id} failed (redelivery retries): {err}"
                    ),
                }
                if let Ok(mut guard) = claimed.lock() {
                    guard.remove(&command_id);
                }
                doctor_soon.store(true, Ordering::SeqCst);
            });
        if spawned.is_err() {
            if let Ok(mut guard) = snapshot.inflight_logins.lock() {
                guard.remove(&command.id);
            }
            complete(snapshot, &command.id, false, "This machine could not start the updater.");
            return CommandDisposition::Completed;
        }
        return CommandDisposition::Spawned;
    }
    // #EXP-1960: a writer that may not key a keyless tree of this device
    // asked it to (`sessionKeys.requestKey`): keyed like at a claim, on its
    // OWN thread (network), completing itself.
    if command.kind == "tree_key" {
        let Some(root_id) = command.payload["rootId"].as_str().map(str::to_string) else {
            complete(snapshot, &command.id, false, "Malformed command payload.");
            return CommandDisposition::Completed;
        };
        if !claim_login(&snapshot.inflight_logins, &command.id) {
            return CommandDisposition::AlreadyRunning;
        }
        let trpc = Arc::clone(&snapshot.trpc);
        let claimed = Arc::clone(&snapshot.inflight_logins);
        let command_id = command.id.clone();
        let spawned = std::thread::Builder::new().name("exp-tree-key".to_string()).spawn(move || {
            coding::sealing::ensure_tree_key(&root_id);
            let keyed = coding::sealing::tree_keyed(&root_id);
            complete_with(&trpc, &command_id, keyed, if keyed { "Keyed." } else { "This machine could not key the chat." });
            if let Ok(mut guard) = claimed.lock() {
                guard.remove(&command_id);
            }
        });
        if spawned.is_err() {
            if let Ok(mut guard) = snapshot.inflight_logins.lock() {
                guard.remove(&command.id);
            }
            complete(snapshot, &command.id, false, "This machine could not key the chat.");
            return CommandDisposition::Completed;
        }
        return CommandDisposition::Spawned;
    }
    // #FEED-295: one side of a device-to-device transfer, on this account's
    // eNet node; the task completes the command (a redelivery is a no-op).
    if command.kind == steer::file_transfer::SEND_KIND || command.kind == steer::file_transfer::RECEIVE_KIND {
        return match steer::file_transfer::dispatch(command) {
            None => CommandDisposition::Spawned,
            Some((ok, message)) => {
                complete(snapshot, &command.id, ok, &message);
                CommandDisposition::Completed
            }
        };
    }
    // #FEED-244: one app screen painted headless and uploaded, on its OWN
    // thread (the first one fetches the renderer), completing itself; the
    // claim set keeps a redelivered id from painting twice.
    if command.kind == updater::app_shot::COMMAND_KIND {
        if !claim_login(&snapshot.inflight_logins, &command.id) {
            return CommandDisposition::AlreadyRunning;
        }
        let trpc = Arc::clone(&snapshot.trpc);
        let claimed = Arc::clone(&snapshot.inflight_logins);
        let (command_id, payload) = (command.id.clone(), command.payload.clone());
        let spawned = std::thread::Builder::new().name("exp-app-shot".to_string()).spawn(move || {
            let (ok, message) = match updater::app_shot::run_command(&payload) {
                Ok(result) => (true, result),
                Err(err) => (false, format!("{err:#}")),
            };
            complete_with(&trpc, &command_id, ok, &message);
            if let Ok(mut guard) = claimed.lock() {
                guard.remove(&command_id);
            }
        });
        if spawned.is_err() {
            if let Ok(mut guard) = snapshot.inflight_logins.lock() {
                guard.remove(&command.id);
            }
            complete(snapshot, &command.id, false, "This machine could not start the screenshot.");
            return CommandDisposition::Completed;
        }
        return CommandDisposition::Spawned;
    }
    let (ok, message) = match command.kind.as_str() {
        // EXP-792: force one agent's usage re-read past the shared TTL
        // (never past the 429 floor — a hot refusal names when).
        // #FEED-211: the forced read runs on its OWN thread and completes
        // the command itself — a refresh that waits out a refresh lock or a
        // timeout must hold neither this beat nor the commands behind it.
        // The claim set keeps a redelivered id from starting a second one.
        "agent_usage_refresh" => {
            let agent = command.payload["agent"].as_str().unwrap_or_default();
            let profile = command.payload["profileId"].as_str().unwrap_or_default().to_string();
            match coding::CodingAgent::parse(agent) {
                None => (false, "Malformed command payload.".to_string()),
                Some(agent) => {
                    if !claim_login(&snapshot.inflight_logins, &command.id) {
                        return CommandDisposition::AlreadyRunning;
                    }
                    let trpc = Arc::clone(&snapshot.trpc);
                    let settings = snapshot.settings.clone();
                    let data_dir = snapshot.data_dir.clone();
                    let doctor = snapshot.doctor.clone();
                    let usage = snapshot.usage.clone();
                    let check_in = Arc::clone(&snapshot.check_in);
                    let claimed = Arc::clone(&snapshot.inflight_logins);
                    let command_id = command.id.clone();
                    let spawned = std::thread::Builder::new()
                        .name("exp-usage-refresh".to_string())
                        .spawn(move || {
                            let report = doctor.unwrap_or_else(|| coding::run_doctor(&settings, &data_dir));
                            // EXP-808: every account PROFILE refreshes, not
                            // just the device's default one.
                            let (ok, message) = match coding::force_collect(
                                &data_dir,
                                &settings,
                                &report,
                                agent,
                                &profile,
                                now_unix_secs(),
                            ) {
                                Ok(payload) => {
                                    usage.publish(payload);
                                    // The numbers ride the next beat, now.
                                    check_in.store(true, Ordering::SeqCst);
                                    (true, format!("Refreshed {} usage.", agent.id()))
                                }
                                Err(until) => (
                                    false,
                                    format!(
                                        "{} is rate-limited; try again after {}.",
                                        agent.id(),
                                        coding::agent_accounts::iso_from_unix_secs(until as i64)
                                            .unwrap_or_else(|| until.to_string())
                                    ),
                                ),
                            };
                            complete_with(&trpc, &command_id, ok, &message);
                            if let Ok(mut guard) = claimed.lock() {
                                guard.remove(&command_id);
                            }
                        });
                    if spawned.is_err() {
                        if let Ok(mut guard) = snapshot.inflight_logins.lock() {
                            guard.remove(&command.id);
                        }
                        (false, "This machine could not start the usage refresh.".to_string())
                    } else {
                        return CommandDisposition::Spawned;
                    }
                }
            }
        }
        // EXP-862 — "remove account": delete THIS machine's copy of a login
        // (its profile dir, credentials included, and its index row). The
        // account itself is untouched: no `codex logout` (it would revoke the
        // account server-wide) and no request leaves the machine. Refused for
        // an account a live run here is using.
        //
        // EXP-1137 — "sign out": the same guard; the credential goes the
        // agent's own way and the row stays.
        //
        // Both raise `doctor_soon`: the cached report's row for that login is
        // stale the moment it signs out, and the hub's doctor (runnable
        // agents, the advertisement) must follow the fresh check.
        kind @ ("agent_profile_remove" | "agent_profile_sign_out") => {
            let agent = command.payload["agent"].as_str().unwrap_or_default();
            let profile = command.payload["profileId"].as_str().unwrap_or_default();
            match coding::CodingAgent::parse(agent) {
                None => (false, "Malformed command payload.".to_string()),
                Some(agent) => {
                    let remove = kind == "agent_profile_remove";
                    match change_agent_profile(snapshot, agent, profile, remove) {
                        Ok(payload) => {
                            snapshot.doctor_soon.store(true, Ordering::SeqCst);
                            let done = if remove {
                                format!("The {} account was removed from this machine.", agent.id())
                            } else {
                                format!("The {} account was signed out on this machine.", agent.id())
                            };
                            complete(snapshot, &command.id, true, &done);
                            return CommandDisposition::Refreshed(payload);
                        }
                        Err(error) => (false, error),
                    }
                }
            }
        }
        other => {
            log::info!("[device-sync] command {other:?} unsupported — reported back");
            (
                false,
                "This machine's app doesn't support that command yet.".to_string(),
            )
        }
    };
    complete(snapshot, &command.id, ok, &message);
    CommandDisposition::Completed
}

/// EXP-862 — the device side of `agent_profile_remove` (`remove`) and, EXP-1137,
/// `agent_profile_sign_out`, over the ONE shared body each
/// ([`coding::agent_usage::remove_profile`] /
/// [`coding::agent_usage::sign_out_profile`]): change this machine's copy of
/// `profile`'s login for `agent`, then re-report so every client's account
/// list moves on this beat.
fn change_agent_profile(
    snapshot: &BeatSnapshot,
    agent: coding::CodingAgent,
    profile: &str,
    remove: bool,
) -> Result<coding::agent_usage::AgentStatusPayload, String> {
    let report = match &snapshot.doctor {
        Some(report) => report.clone(),
        None => coding::run_doctor(&snapshot.settings, &snapshot.data_dir),
    };
    let live = live_run_accounts(&snapshot.data_dir, &snapshot.live_session_ids);
    let body = if remove {
        coding::agent_usage::remove_profile
    } else {
        coding::agent_usage::sign_out_profile
    };
    body(
        &snapshot.data_dir,
        &snapshot.settings,
        &report,
        agent,
        profile,
        &live,
        now_unix_secs(),
    )
    .map(|(payload, _)| payload)
}

/// EXP-862 — the accounts the runs this app hosts are using right now. The
/// in-process session row does not carry the account, the run RECORD does
/// (`runs.json`), so the live ids are resolved through the registry — ONE
/// load for the whole pass (`run_registry::all`), never one parse per live
/// session. Order follows `session_ids`, and a duplicated id resolves to its
/// first record, exactly as a per-id `run_registry::get` would.
fn live_run_accounts(
    data_dir: &std::path::Path,
    session_ids: &[String],
) -> Vec<(coding::CodingAgent, String, String)> {
    let records = coding::run_registry::all(data_dir);
    session_ids
        .iter()
        .filter_map(|id| records.iter().find(|record| record.session_id == *id))
        // A legacy run on the retired ambient login holds no profile.
        .filter_map(|record| Some((record.agent, record.account()?, record.session_id.clone())))
        .collect()
}

/// EXP-909 — the usage overlay OPENED on a run this machine hosts: read that
/// login's rate-limit windows now, and mirror the answer into the hub so the
/// sheet under the pointer redraws without waiting for a beat.
///
/// Deliberately the POLITE read ([`coding::refresh_on_demand`], not
/// `force_collect`): opening a popover is a glance, not a person pressing
/// Refresh, so every floor the device sets itself still holds and a login
/// that was read a minute ago simply keeps what it has. Nothing is reported
/// back to the caller — the numbers land on the hub, and [`beat_soon`] ships
/// them to the other clients on the next heartbeat.
pub(crate) fn refresh_agent_usage_here(
    agent: coding::CodingAgent,
    profile: String,
    cx: &mut App,
) {
    let data_dir = crate::coding_flow::coding_data_dir(cx);
    let hub = crate::coding_flow::CodingHub::global(cx);
    let (settings, report) =
        hub.read_with(cx, |hub, _| (hub.settings.clone(), hub.doctor.report.clone()));
    cx.spawn(async move |cx| {
        // The probe talks to the agent CLI (and possibly the network): never
        // on the main thread, where it would stall the frame the popover is
        // opening in.
        let status = cx
            .background_executor()
            .spawn(async move {
                let report = match report {
                    Some(report) => report,
                    None => coding::run_doctor(&settings, &data_dir),
                };
                coding::refresh_on_demand(
                    &data_dir,
                    &settings,
                    &report,
                    agent,
                    &profile,
                    now_unix_secs(),
                )
            })
            .await;
        let Some(status) = status else {
            // Nothing was due — the policy said so, and what is on screen is
            // the freshest thing there is.
            return;
        };
        let _ = cx.update(|cx| {
            // #FEED-211: the beat ships the worker's payload — this one is newer.
            state(cx).read(cx).usage.publish(status.clone());
            crate::coding_flow::CodingHub::global(cx).update(cx, |hub, cx| {
                hub.agent_status = Some(status);
                cx.notify();
            });
            beat_soon(cx);
        });
    })
    .detach();
}

/// EXP-862 — the LOCAL "Remove account" (the chip's own menu on THIS machine):
/// the same body the command runs, plus the hub mirror so the accounts list
/// loses the chip without waiting for the next beat. `Err` is the sentence to
/// show (an unknown id, a live run still on that account).
pub(crate) fn remove_agent_profile_here(
    agent: coding::CodingAgent,
    profile: &str,
    cx: &mut App,
) -> gpui::Task<Result<(), String>> {
    change_agent_profile_here(agent, profile, true, cx)
}

/// EXP-1137 — the LOCAL "sign out" (the Devices row's own menu on THIS
/// machine): the same body the `agent_profile_sign_out` command runs, plus
/// the hub mirror.
pub(crate) fn sign_out_agent_profile_here(
    agent: coding::CodingAgent,
    profile: &str,
    cx: &mut App,
) -> gpui::Task<Result<(), String>> {
    change_agent_profile_here(agent, profile, false, cx)
}

/// The shared local body of [`remove_agent_profile_here`] and
/// [`sign_out_agent_profile_here`]. After a change the hub's doctor is
/// re-run (EXP-1137): the login's row in the cached report is stale the
/// moment it signs out, and the runnable-agent gates read that report.
///
/// #EXP-2659: the body runs on the background executor: it waits on the
/// usage pass (`agent_usage`'s `PASS`, held across keychain reads, HTTPS
/// and a `codex app-server` spawn), may run the doctor, parses the run
/// registry and signs the CLI out. Only the hub mirror lands on the main
/// thread.
fn change_agent_profile_here(
    agent: coding::CodingAgent,
    profile: &str,
    remove: bool,
    cx: &mut App,
) -> gpui::Task<Result<(), String>> {
    let data_dir = crate::coding_flow::coding_data_dir(cx);
    let hub = crate::coding_flow::CodingHub::global(cx);
    let (settings, report) =
        hub.read_with(cx, |hub, _| (hub.settings.clone(), hub.doctor.report.clone()));
    let live_session_ids = LocalSessions::global(cx).read(cx).running_session_ids();
    let profile = profile.to_string();
    let body = cx.background_executor().spawn(async move {
        change_agent_profile_body(&data_dir, &settings, report, agent, &profile, remove, &live_session_ids)
    });
    cx.spawn(async move |cx| {
        let status = body.await?;
        cx.update(|cx| {
            // #FEED-211: the beat ships the worker's payload — this one is newer.
            state(cx).read(cx).usage.publish(status.clone());
            hub.update(cx, |hub, cx| {
                hub.agent_status = Some(status);
                cx.notify();
            });
            crate::coding_flow::CodingHub::refresh_doctor(&hub, cx);
        });
        Ok(())
    })
}

/// [`change_agent_profile_here`]'s blocking half (no gpui).
fn change_agent_profile_body(
    data_dir: &std::path::Path,
    settings: &coding::Settings,
    report: Option<coding::DoctorReport>,
    agent: coding::CodingAgent,
    profile: &str,
    remove: bool,
    live_session_ids: &[String],
) -> Result<coding::agent_usage::AgentStatusPayload, String> {
    let report = report.unwrap_or_else(|| coding::run_doctor(settings, data_dir));
    let live_accounts = live_run_accounts(data_dir, live_session_ids);
    let body = if remove {
        coding::agent_usage::remove_profile
    } else {
        coding::agent_usage::sign_out_profile
    };
    let (status, _) = body(data_dir, settings, &report, agent, profile, &live_accounts, now_unix_secs())?;
    Ok(status)
}

/// #EXP-2248: one `model_*` command (`action` = its action) on this
/// device: `(ok, sentence)` for the completion.
pub(crate) fn run_model_command(data_dir: &std::path::Path, action: &str, payload: &serde_json::Value) -> (bool, String) {
    let Some(model_id) = payload["modelId"].as_str().filter(|id| !id.is_empty()) else {
        return (false, "Malformed command payload.".into());
    };
    let report = etalk_engine::device_models::report(data_dir);
    match etalk_engine::device_models::run(data_dir, action, model_id, &report) {
        Ok(done) => (true, done),
        Err(refused) => (false, refused),
    }
}

/// #EXP-2248: what the Models report reads of this app's speech worker
/// (in use, no GPU, the last failure) and its Retry, published for the
/// beat, the register and the This device › Models page. Main thread.
pub(crate) fn publish_models_live(cx: &App) {
    let settings = etalk_gpui::speak_replies::settings(cx);
    let device_id = cx
        .try_global::<crate::session::AuthContext>()
        .map(|auth| steer::persistent_device_id(&auth.data_dir));
    let voice = device_id
        .as_deref()
        .is_some_and(|id| etalk_gpui::speak_replies::voice_here(&settings, id).active());
    let rows = crate::device_readiness::voice_rows(cx);
    etalk::device_models::set_live(etalk::device_models::Live {
        voice,
        wake: rows.wake.is_some(),
        no_gpu: etalk_gpui::speak_replies::speech_state(cx) == Some(etalk_gpui::SpeechState::NoGpu),
        failure: etalk_gpui::speak_replies::download_failure(cx),
    });
    let client = etalk_gpui::speak_replies::client(cx);
    etalk::device_models::set_retry(move || match &client {
        Some(client) if client.retry() => Ok(()),
        _ => Err("Voice is off on this device, so it downloads nothing.".into()),
    });
}

fn complete(snapshot: &BeatSnapshot, command_id: &str, ok: bool, message: &str) {
    complete_with(&snapshot.trpc, command_id, ok, message);
}

/// [`complete`] from a thread that holds only the client.
fn complete_with(trpc: &api::TrpcClient, command_id: &str, ok: bool, message: &str) {
    match api::devices::complete_command(trpc, command_id, ok, Some(message)) {
        Ok(true) => {}
        Ok(false) => {
            log::warn!("[device-sync] completeCommand {command_id}: the row was no longer pending")
        }
        Err(err) => {
            log::warn!("[device-sync] completeCommand {command_id} failed (redelivery retries): {err}")
        }
    }
}

/// #EXP-2590: the worktree inventory scan, on its own thread. One git status
/// per worktree took 21-43 s with ~90 worktrees on mint, and inside the beat
/// it held the next beat, its commands and the usage pass for as long; the
/// beat now only asks ([`Self::request`]) and goes on.
#[derive(Default)]
struct InventoryScan {
    /// A scan thread is alive.
    running: AtomicBool,
    /// A scan was asked and not started yet (the live thread takes it).
    pending: AtomicBool,
    /// The last reported fingerprint; `None` = report on the next scan
    /// (never reported, a failed report, or commands moved the worktrees).
    fp: Mutex<Option<u64>>,
}

impl InventoryScan {
    /// Ask for a scan when one is due: the cadence (`scan_due`), commands
    /// that ran (`rescan`, which also forces the report), or a report that
    /// has not landed yet. Starts a thread unless one runs; a running one
    /// scans once more with this snapshot. Returns at once.
    fn request(self: &Arc<Self>, snapshot: &BeatSnapshot, scan_due: bool, rescan: bool) {
        if rescan {
            *lock_recover(&self.fp) = None;
        }
        if !(scan_due || rescan || lock_recover(&self.fp).is_none()) {
            return;
        }
        self.pending.store(true, Ordering::SeqCst);
        if self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return;
        }
        let this = Arc::clone(self);
        let snapshot = snapshot.clone();
        let spawned = std::thread::Builder::new()
            .name("device-inventory".into())
            .spawn(move || this.run(|previous| report_worktrees(&snapshot, previous)));
        if let Err(err) = spawned {
            log::warn!("[device-sync] inventory scan thread failed to start: {err}");
            self.running.store(false, Ordering::SeqCst);
        }
    }

    /// The thread body: scan while asked, then hand `running` back (and take
    /// it again for an ask that landed in between).
    fn run(&self, scan: impl Fn(Option<u64>) -> Option<u64>) {
        loop {
            while self.pending.swap(false, Ordering::SeqCst) {
                let previous = *lock_recover(&self.fp);
                let started = Instant::now();
                let fp = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan(previous)))
                .unwrap_or_else(|payload| {
                    log::error!(
                        "[device-sync] inventory scan panicked: {}",
                        coding::logging::panic_message(payload.as_ref())
                    );
                    previous
                });
                let mut slot = lock_recover(&self.fp);
                // A rescan asked meanwhile (`None`) wins over this result.
                if slot.is_some() || previous.is_none() {
                    *slot = fp;
                }
                drop(slot);
                let took = started.elapsed();
                if took >= SLOW_BEAT {
                    log::info!("[device-sync] the inventory scan took {}s (off the beat)", took.as_secs());
                }
            }
            self.running.store(false, Ordering::SeqCst);
            if !self.pending.load(Ordering::SeqCst)
                || self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err()
            {
                return;
            }
        }
    }
}

/// Scan + report when the fingerprint moved; returns the fingerprint to
/// remember (`None` = report failed, retry next time).
fn report_worktrees(snapshot: &BeatSnapshot, last_fp: Option<u64>) -> Option<u64> {
    let inventory = coding::scan_inventory(&snapshot.repos_root);
    let fp = coding::inventory_fingerprint(&inventory, &snapshot.held_branches);
    if last_fp == Some(fp) {
        return last_fp;
    }
    let agent_ids: Vec<Vec<String>> = inventory
        .iter()
        .map(|entry| {
            entry
                .agents
                .as_ref()
                .map(|agents| agents.iter().map(|agent| agent.id().to_string()).collect())
                .unwrap_or_default()
        })
        .collect();
    let rows: Vec<api::devices::WorktreeReportEntry> = inventory
        .iter()
        .zip(agent_ids.iter())
        .map(|(entry, ids)| api::devices::WorktreeReportEntry {
            repo_full_name: &entry.repo,
            branch: &entry.branch,
            issue_identifier: entry.issue_identifier(),
            agents: entry.agents.as_ref().map(|_| ids.as_slice()),
            dirty: entry.dirty_wire(),
            busy: snapshot.held_branches.contains(&entry.branch),
        })
        .collect();
    match api::devices::report_worktrees(&snapshot.trpc, &snapshot.device_id, &rows) {
        Ok(()) => Some(fp),
        Err(err) => {
            log::debug!("[device-sync] reportWorktrees failed: {err}");
            last_fp
        }
    }
}

/// EXP-1158 — the LIGHT reload: adopt settings.json into the hub when another
/// writer moved it (the launcher stamps the last used agent there), re-read
/// on the foreground so a UI save racing the beat is never undone. No doctor
/// refresh: the beat already pushed the moved value to the devices row.
fn adopt_disk_settings(cx: &mut App) {
    // #EXP-2659: a save of the hub's queued since the beat looked: the file
    // is older than the hub.
    if !crate::coding_flow::SettingsWriter::global().is_current() {
        return;
    }
    let auth = crate::session::AuthContext::global(cx);
    let settings = coding::Settings::load(&coding::Settings::default_path(&auth.data_dir));
    let hub = CodingHub::global(cx);
    hub.update(cx, |hub, cx| {
        if hub.settings != settings {
            coding::computer::set_work_display(settings.computer_use_display_id.clone());
            hub.settings = settings;
            cx.notify();
        }
    });
}

fn reload_hub_settings(cx: &mut App) {
    // #EXP-2659: the hub's own save is queued and writes over the server's
    // copy; the next beat applies the server's again.
    if !crate::coding_flow::SettingsWriter::global().is_current() {
        return;
    }
    let auth = crate::session::AuthContext::global(cx);
    let settings_path = coding::Settings::default_path(&auth.data_dir);
    let hub = CodingHub::global(cx);
    hub.update(cx, |hub, cx| {
        hub.settings = coding::Settings::load(&settings_path);
        coding::computer::set_work_display(hub.settings.computer_use_display_id.clone());
        cx.notify();
    });
    // Doctor refresh re-derives the advertisement → the relay re-dials with
    // the new defaults (the EXP-437 path).
    CodingHub::refresh_doctor(&hub, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-2659: the profile change's blocking half runs without gpui (on
    /// the background executor) and answers the dialog's sentence.
    #[test]
    fn a_profile_change_body_runs_off_gpui() {
        let check = |tool| coding::ToolCheck {
            tool,
            ok: true,
            version: None,
            error: None,
            authed: None,
            account: None,
            usage_eligible: false,
            acp: None,
            acp_note: None,
            signed_in_profile: None,
            profiles: Vec::new(),
        };
        let report = coding::DoctorReport { claude: check(coding::Tool::Claude), codex: check(coding::Tool::Codex), git: check(coding::Tool::Git) };
        let data_dir = std::env::temp_dir().join(format!("exp-profile-body-{}", std::process::id()));
        let outcome = std::thread::spawn({
            let data_dir = data_dir.clone();
            move || change_agent_profile_body(&data_dir, &coding::Settings::default(), Some(report), coding::CodingAgent::Claude, "nobody", true, &[])
        })
        .join()
        .unwrap();
        assert_eq!(outcome.err().as_deref(), Some("No such claude account on this machine."));
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// #EXP-2653: the heartbeat's ids join the sibling's off the main
    /// thread, deduped and sorted; past the cap they are left out.
    #[test]
    fn live_ids_join_the_siblings_and_cap() {
        let ids = cap_live_ids(vec!["b".into(), "a".into()], vec!["c".into(), "a".into()]);
        assert_eq!(ids, Some(vec!["a".to_string(), "b".to_string(), "c".to_string()]));
        let many: Vec<String> = (0..=api::devices::LIVE_SESSION_IDS_CAP).map(|n| format!("s{n}")).collect();
        assert_eq!(cap_live_ids(many, Vec::new()), None);
    }

    /// #FEED-356 (MacBook, 0.14.197): one sign-in code typed in the evening
    /// stayed in the in-flight claims, read as a command running, and the
    /// next update drained every new turn for hours. A code or a cancel is
    /// answered at once: its id is kept apart and holds no restart.
    #[test]
    fn an_answered_login_code_holds_no_restart() {
        assert!(answered_at_once("agent_login_code"));
        assert!(answered_at_once("agent_login_cancel"));
        for kind in ["agent_login", coding::AGENT_UPDATE_COMMAND, "agent_usage_refresh", "tree_key"] {
            assert!(!answered_at_once(kind), "{kind} runs on after its claim");
        }
        let (busy, inflight, answered) = (AtomicBool::new(false), Mutex::new(HashSet::new()), Mutex::new(HashSet::new()));
        assert!(claim_login(&answered, "code-1"));
        assert!(!claim_login(&answered, "code-1"), "a redelivered code is never typed twice");
        assert!(!holds_restart(&busy, &inflight));
        assert!(claim_login(&inflight, "login-1"));
        assert!(holds_restart(&busy, &inflight), "a sign-in still running holds it");
    }

    /// #FEED-210: the keeper beats only once the regular beat is late, and
    /// early enough that the server's online window never lapses: a keeper
    /// beat leaves at most PRESENCE_AFTER + a tick after the last beat, with
    /// a whole beat interval of the window to spare for the request.
    #[test]
    fn presence_is_due_only_when_the_beat_is_late_and_inside_the_window() {
        let start = Instant::now();
        assert!(!presence_due(start, start));
        assert!(!presence_due(start, start + HEARTBEAT_INTERVAL));
        assert!(!presence_due(start, start + PRESENCE_AFTER - Duration::from_millis(1)));
        assert!(presence_due(start, start + PRESENCE_AFTER));
        // A clock read before the stamp never underflows into "due".
        assert!(!presence_due(start + Duration::from_secs(5), start));
        assert!(PRESENCE_AFTER > HEARTBEAT_INTERVAL);
        let window = Duration::from_millis(domain::contract::DEVICE_ONLINE_WINDOW_MS as u64);
        assert!(PRESENCE_AFTER + TICK + HEARTBEAT_INTERVAL < window, "a late beat never lapses the online window");
    }

    /// #EXP-2590: an ask that lands while the scan runs is scanned once
    /// more by the same thread, and the thread hands `running` back.
    #[test]
    fn inventory_scan_takes_an_ask_landing_mid_scan() {
        let scan = InventoryScan::default();
        scan.pending.store(true, Ordering::SeqCst);
        scan.running.store(true, Ordering::SeqCst);
        let calls = std::sync::atomic::AtomicU32::new(0);
        scan.run(|previous| {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                assert_eq!(previous, None);
                scan.pending.store(true, Ordering::SeqCst);
            } else {
                assert_eq!(previous, Some(7), "the second scan compares against the first report");
            }
            Some(7)
        });
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(!scan.running.load(Ordering::SeqCst));
        assert_eq!(*lock_recover(&scan.fp), Some(7));
    }

    /// #EXP-2590: commands that moved the worktrees mid-scan (`fp` reset)
    /// win over the scan that predates them: the next scan reports.
    #[test]
    fn inventory_rescan_mid_scan_wins_over_the_older_result() {
        let scan = InventoryScan::default();
        *lock_recover(&scan.fp) = Some(1);
        scan.pending.store(true, Ordering::SeqCst);
        scan.running.store(true, Ordering::SeqCst);
        let seen = Mutex::new(Vec::new());
        scan.run(|previous| {
            lock_recover(&seen).push(previous);
            if lock_recover(&seen).len() == 1 {
                *lock_recover(&scan.fp) = None;
                scan.pending.store(true, Ordering::SeqCst);
            }
            Some(2)
        });
        assert_eq!(*lock_recover(&seen), vec![Some(1), None]);
        assert_eq!(*lock_recover(&scan.fp), Some(2));
    }

    /// #FEED-210: the presence beat says the device and its live runs only:
    /// the list is present (a busy run missing from it reads dead, so it
    /// must be the real list), nothing optional rides.
    #[test]
    fn presence_beat_carries_the_live_runs_and_nothing_optional() {
        let live = vec!["11111111-1111-4111-8111-111111111111".to_string()];
        let activity = vec![api::devices::SessionActivity {
            session_id: live[0].clone(),
            at: "2026-11-09T00:31:00Z".to_string(),
        }];
        let body = serde_json::to_value(presence_input("dev-1", 1, Some("s1"), Some(&live), &activity)).unwrap();
        assert_eq!(body["deviceId"], "dev-1");
        assert_eq!(body["activeSessions"], 1);
        assert_eq!(body["defaultsSyncedAt"], "s1");
        assert_eq!(body["liveSessionIds"], serde_json::json!(live));
        assert_eq!(body["sessionActivity"][0]["sessionId"], live[0].as_str());
        for optional in ["agentAccounts", "agentUsage", "doctor"] {
            assert!(body.get(optional).is_none(), "{optional} rides the regular beat only");
        }
    }

    /// EXP-490: the anti-feedback-loop lock — heartbeats mutate the devices
    /// row (`last_seen_at`/`active_sessions`) every ~30s per device, and the
    /// Electric echo of our own beat must never re-nudge the loop.
    ///
    /// EXP-484 note: the watch this latch guards observes ONLY
    /// `launch_defaults_updated_at`. `agent_usage_at` moves on the
    /// collector's own 3–10 minute cadence and is deliberately not a nudge
    /// trigger — a latch this careful would still see one beat per refresh.
    #[test]
    fn stamp_latch_truth_table() {
        let stamp = |s: &str| Some(s.to_string());

        // First observation records without nudging (the loop's immediate
        // first beat covers startup).
        let mut last = None;
        assert!(!stamp_moved(&mut last, stamp("a")));
        // Unchanged stamp (last_seen_at noise) never nudges.
        assert!(!stamp_moved(&mut last, stamp("a")));
        // A moved stamp nudges once, then latches.
        assert!(stamp_moved(&mut last, stamp("b")));
        assert!(!stamp_moved(&mut last, stamp("b")));
        // Some -> None (defaults cleared server-side) is a move.
        assert!(stamp_moved(&mut last, None));
        assert!(!stamp_moved(&mut last, None));
        // None -> Some after the first observation is a move too.
        assert!(stamp_moved(&mut last, stamp("c")));

        // First observation of a None stamp also just records.
        let mut last = None;
        assert!(!stamp_moved(&mut last, None));
        assert!(stamp_moved(&mut last, stamp("a")));
    }

    /// EXP-484 (D): a pending `agent_login` rides EVERY heartbeat response
    /// until it is completed, and it is only completed once its URL is on
    /// the grid — so the second delivery must find the id claimed and do
    /// nothing at all (a second tab, or a completion of the live run's own
    /// row, are both wrong).
    #[test]
    fn inflight_login_dedupes_redelivered_ids() {
        let inflight = Mutex::new(HashSet::new());
        assert!(claim_login(&inflight, "cmd-1"), "first delivery runs");
        assert!(!claim_login(&inflight, "cmd-1"), "redelivery is a no-op");
        // A different command is unaffected.
        assert!(claim_login(&inflight, "cmd-2"));
        // Released (the tab exited) — a later redelivery may run again,
        // which only happens when completeCommand never landed.
        inflight.lock().unwrap().remove("cmd-1");
        assert!(claim_login(&inflight, "cmd-1"));
    }

    fn run_record(dir: &std::path::Path, session_id: &str, account: Option<&str>) -> coding::run_registry::RunRecord {
        coding::run_registry::RunRecord {
            session_id: session_id.to_string(),
            account_id: "acct-1".to_string(),
            agent: coding::CodingAgent::Claude,
            kind: coding::run_registry::RunKind::Thread,
            team_id: "team-1".to_string(),
            issues: vec!["EXP-42".to_string()],
            title: None,
            cwd: dir.join(session_id),
            clone: None,
            repo: None,
            repository_id: None,
            branch: Some("exp/EXP-42".to_string()),
            base_branch: Some("master".to_string()),
            claude_session_id: None,
            codex_originator: None,
            model: String::new(),
            effort: String::new(),
            transport: None,
            acp_session_id: None,
            agent_native_session_id: None,
            acp_child_pid: None,
            host_pid: None,
            recorded_at: coding::run_registry::now_secs(),
            extra: coding::run_registry::account_extra(account),
        }
    }

    /// EXP-862 review nit: the live accounts come off ONE registry load per
    /// pass, and the result is what a per-id `get` produced — `session_ids`
    /// order, legacy ambient (account-less) runs and unknown ids skipped, and a
    /// re-recorded run (`record` upserts by id) resolving to its NEWEST
    /// account.
    #[test]
    fn live_run_accounts_resolve_through_one_registry_load() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!(
            "exp-ui-live-accounts-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp data dir");
        coding::run_registry::record(&dir, run_record(&dir, "sess-a", Some("work")));
        coding::run_registry::record(&dir, run_record(&dir, "sess-b", None));
        coding::run_registry::record(&dir, run_record(&dir, "sess-c", Some("personal")));
        // A mid-run account switch re-records the same id (EXP-866): the
        // upsert leaves ONE row, and it carries the new account.
        coding::run_registry::record(&dir, run_record(&dir, "sess-a", Some("shadow")));

        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let pair = |account: &str, session: &str| (coding::CodingAgent::Claude, account.to_string(), session.to_string());
        // A legacy ambient run holds no profile: skipped.
        assert_eq!(
            live_run_accounts(&dir, &ids(&["sess-c", "sess-b", "sess-a", "sess-missing"])),
            vec![pair("personal", "sess-c"), pair("shadow", "sess-a")]
        );
        assert!(live_run_accounts(&dir, &[]).is_empty());
        assert!(live_run_accounts(&dir, &ids(&["sess-b"])).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The agent status rides a beat only when it CHANGED — `agent_usage_at`
    /// is stamped on every accepted write, and that column syncs to every
    /// client. Crucially, EVERY collection pass restamps `checkedAt`, so the
    /// accounts half compares on IDENTITY, not on serialized JSON.
    #[test]
    fn agent_status_is_attached_only_when_it_changed() {
        use coding::agent_usage::{AgentStatusPayload, AgentUsage};

        let mut status = AgentStatusPayload::default();
        status.accounts.insert(
            "claude".to_string(),
            coding::agent_accounts::AgentAccount {
                signed_in: true,
                email: Some("dev@acme.test".to_string()),
                plan: Some("max".to_string()),
                checked_at: "2026-08-28T10:00:00.000Z".to_string(),
                ..coding::agent_accounts::AgentAccount::default()
            },
        );
        status.usage.insert(
            "claude".to_string(),
            AgentUsage {
                fetched_at: "2026-08-28T10:00:00.000Z".to_string(),
                stale: false,
                windows: Vec::new(),
            },
        );

        let sent = Mutex::new(AgentStatusSent::default());
        let writes = pending_status_writes(Some(&status), &sent);
        assert!(
            writes.accounts.is_some() && writes.usage.is_some(),
            "first beat writes both"
        );
        // A failed beat records nothing — the next one resends.
        let again = pending_status_writes(Some(&status), &sent);
        assert!(again.accounts.is_some() && again.usage.is_some());
        record_status_sent(&writes, &sent);
        let writes = pending_status_writes(Some(&status), &sent);
        assert!(
            writes.accounts.is_none() && writes.usage.is_none(),
            "unchanged sends nothing"
        );

        // The every-pass restamp is NOT a change: same account, new
        // `checkedAt` → still nothing to write (otherwise the row would take
        // a write, and every client a delta, every 30 seconds).
        let restamped = "2026-08-28T10:00:30.000Z".to_string();
        status.accounts.get_mut("claude").unwrap().checked_at = restamped.clone();
        let writes = pending_status_writes(Some(&status), &sent);
        assert!(writes.accounts.is_none(), "a restamped checkedAt is not a change");
        assert!(!agent_status_changed(Some(&status.clone()), &status));

        // A moved number writes again — and only the half that moved.
        status.usage.get_mut("claude").unwrap().stale = true;
        let writes = pending_status_writes(Some(&status), &sent);
        assert!(writes.accounts.is_none());
        assert!(writes.usage.is_some());
        record_status_sent(&writes, &sent);

        // A different ACCOUNT (the switch this feature exists for) does.
        let mut switched = status.clone();
        switched.accounts.get_mut("claude").unwrap().email =
            Some("other@acme.test".to_string());
        let writes = pending_status_writes(Some(&switched), &sent);
        assert!(writes.accounts.is_some(), "a new identity always writes");
        assert!(agent_status_changed(Some(&status), &switched));

        // No doctor report yet = nothing to say.
        let writes = pending_status_writes(None, &sent);
        assert!(writes.accounts.is_none() && writes.usage.is_none());
    }
}
