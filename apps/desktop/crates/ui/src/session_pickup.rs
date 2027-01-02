//! EXP-1294 — the desktop's half of "the database is the bus":
//! this machine hosts every `sessions` row whose `device_id` is its own, and
//! picks queued rows and new person messages up from the synced shapes.
//!
//! The decisions and their execution are `coding::pickup`'s, exactly as the
//! CLI daemon drives them (`runner::daemon`, whose pickup steps and NEW-5
//! re-claim this host shares from [`runner::pickup_steps`]): this host snapshots the
//! `sessions` and `messages` collections, asks [`coding::pickup::plan`] (plus
//! the registry's [`pickup::LiveRegistry::retry_launches`]) what to do, and
//! runs each step:
//!
//! - `Launch` / `Resume` (and a `Deliver` to an engine that is not live) →
//!   [`coding::pickup::launch_queued`] / [`coding::pickup::resume_session`] /
//!   [`coding::pickup::deliver_messages`] on the background executor; their
//!   `LaunchFn` hops back to the foreground and starts the engine through
//!   [`crate::coding_flow::begin_host`].
//! - everything else → [`coding::pickup::execute`] straight away (it only
//!   touches the live engine).
//!
//! The engine's own worker consumes delivered messages and reports back, so
//! nothing here writes a row.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, Global};

use coding::pickup::{self, LaunchQueued, LiveEngine, PickupAction, PickupDeps, PickupInput};
use domain::rows::{MessageRow, SessionRow};
use runner_core::work::{WorkItem, WorkMessage};
use sync::Store;

use runner::pickup_steps::{fingerprint, switch_kind, Reclaim};

use crate::coding_flow::{self, LocalSessions};
use crate::queries;

/// #EXP-2659: one hosted launch in three hops: `begin` on the foreground,
/// `run` on the background executor (the engine start: a machine-wide flock,
/// git calls, a codex spawn), `finish` back on the foreground. The main
/// thread runs other work while `run` does.
async fn in_three_hops<J, F, T, S, Fut>(
    cx: &mut gpui::AsyncApp,
    begin: impl FnOnce(&mut App) -> Result<(J, F), String>,
    run: impl FnOnce(J) -> Fut,
    finish: impl FnOnce(F, T, &mut App) -> Result<S, String>,
) -> Result<S, String>
where
    J: Send + 'static,
    T: Send + 'static,
    Fut: std::future::Future<Output = T> + Send + 'static,
{
    let (job, rest) = cx.update(begin)?;
    let done = cx.background_executor().spawn(run(job)).await;
    cx.update(|cx| finish(rest, done, cx))
}

/// One `LaunchFn` call handed to the foreground: the prepared launch and
/// where its answer goes.
type LaunchRequest = (
    coding::PreparedLaunch,
    flume::Sender<Result<Arc<dyn LiveEngine>, String>>,
);

/// The host's foreground state.
struct PickupHost {
    /// The foreground end of every `LaunchFn` (see [`launch_fn`]).
    launches: flume::Sender<LaunchRequest>,
    /// The pickup's registry of the sessions live here, one for the
    /// process (every pass hands the same one to `coding::pickup`).
    live: Arc<pickup::LiveRegistry>,
    /// Sessions whose launch or delivery is on the background executor.
    in_flight: HashSet<String>,
    /// #FEED-321: when each of [`Self::in_flight`] began ([`starting`]).
    begun: HashMap<String, Instant>,
    /// Sessions whose last step changed nothing (a refused or foreign-held
    /// claim, a failed launch or resume), keyed to the [`fingerprint`] they
    /// stalled at: the plan's `Launch`/`Resume` for them waits until the row
    /// or its queue moves (or the retry timer of a failure clears it).
    /// Without it every finished step re-plans the same step at once.
    stalled: HashMap<String, String>,
    /// A pass is already scheduled for the next effect cycle.
    scheduled: bool,
    /// #EXP-1412: [`stranded_rows`] ran for this app run.
    boot_swept: bool,
    /// #EXP-1492: a re-claim retry pass is armed ([`retry_reclaim`]).
    reclaim_retry: bool,
    /// #LOGS-11: the hosted sessions' newest message-group revision the
    /// last messages delta planned at ([`hosted_messages_moved`]).
    hosted_messages_at: u64,
    /// #LOGS-11: the move records' fingerprint the last events delta saw
    /// ([`move_events_moved`]).
    move_events_at: u64,
    /// #PERF-9: a pass waits for the boot hydrate ([`run_pass`]).
    awaiting_hydrate: bool,
    /// #PERF-21: a pass is planning on the background executor.
    planning: bool,
    /// #PERF-21: the hosted rows, kept per write ([`hosted_sessions`]).
    hosted: HostedCache,
    /// #PERF-21: a pass was asked for while one planned: it runs after.
    replan: bool,
}

impl Global for PickupHost {}

/// #PERF-21: the snapshot's rows as of the last pass: this device's
/// session rows (patched by the sessions' change log) and each hosted
/// session's share of its messages (by its group's revision).
#[derive(Default)]
struct HostedCache {
    sessions_store: Option<gpui::EntityId>,
    device_id: String,
    sessions_at: u64,
    sessions: HashMap<String, Arc<SessionRow>>,
    messages_store: Option<gpui::EntityId>,
    messages: HashMap<String, (u64, Arc<Vec<MessageRow>>)>,
}

#[cfg(test)]
thread_local! {
    /// #LOGS-11: the rail bench plans a Local desktop's sessions as an
    /// account's, to time the pass.
    pub(crate) static PASS_ON_LOCAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// #PERF-21: a bench on a REAL store plans every pass and runs none of
    /// its steps (no launch, no engine, no agent-space beat).
    pub(crate) static PASS_DRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn dry() -> bool {
    #[cfg(test)]
    return PASS_DRY.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

/// The launch inbox: each prepared launch a pickup step hands over starts
/// its engine (the agent process) and answers the step.
fn serve_launches(inbox: flume::Receiver<LaunchRequest>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Ok((prepared, reply)) = inbox.recv_async().await {
            let hosted = in_three_hops(
                cx,
                |cx| coding_flow::begin_host(prepared, cx),
                |start| async move { start.run() },
                coding_flow::finish_host,
            )
            .await;
            let _ = reply.send(
                hosted.map(|session| -> Arc<dyn LiveEngine> { Arc::new(session) }),
            );
        }
    })
    .detach();
}

/// Stand the host up (once, from [`crate::steer_wiring::install`], after the
/// `Store` exists): the launch inbox plus the collection watches that
/// schedule a pass.
pub(crate) fn install(cx: &mut App) {
    if cx.has_global::<PickupHost>() {
        return;
    }
    let (launches, inbox) = flume::unbounded::<LaunchRequest>();
    let live = Arc::new(pickup::LiveRegistry::default());
    install_answer_tap(&live, cx);
    cx.set_global(PickupHost {
        launches,
        live,
        in_flight: HashSet::new(),
        begun: HashMap::new(),
        stalled: HashMap::new(),
        scheduled: false,
        boot_swept: false,
        reclaim_retry: false,
        hosted_messages_at: 0,
        move_events_at: 0,
        awaiting_hydrate: false,
        planning: false,
        replan: false,
        hosted: HostedCache::default(),
    });
    serve_launches(inbox, cx);
    let Some(store) = Store::try_global(cx).cloned() else {
        return;
    };
    // #EXP-2782: the login's rows sit in the store's collections, or beside
    // them while those show a Local desktop.
    let (shown, beside) = (store.collections(), store.beside_rows());
    for sessions in [&shown.sessions, &beside.sessions] {
        cx.observe(sessions, |sessions, cx| {
            if plans_from(&sessions, |rows| rows.sessions.entity_id(), cx) {
                schedule(cx);
            }
        })
        .detach();
    }
    // #LOGS-11: a message only this host's sessions read plans again (a busy
    // team's every other message re-cloned every hosted chat).
    for messages in [&shown.messages, &beside.messages] {
        cx.observe(messages, |messages, cx| {
            if plans_from(&messages, |rows| rows.messages.entity_id(), cx) && hosted_messages_moved(cx) {
                schedule(cx);
            }
        })
        .detach();
    }
    // EXP-1542: a move's record (and its hand-off) re-plans.
    // #LOGS-11: only a move's own events (the stream's every other line
    // planned a whole pass).
    for events in [&shown.events, &beside.events] {
        cx.observe(events, |events, cx| {
            if plans_from(&events, |rows| rows.events.entity_id(), cx) && move_events_moved(cx) {
                schedule(cx);
            }
        })
        .detach();
    }
    let local = LocalSessions::global(cx);
    cx.observe(&local, |_, cx| schedule(cx)).detach();
    schedule(cx);
    if dry() {
        return;
    }
    // EXP-1458: a direct (eNet) message runs a pass at once.
    let (arrived, arrivals) = flume::unbounded::<()>();
    coding::direct_inbox::on_arrival(Box::new(move || {
        let _ = arrived.send(());
    }));
    cx.spawn(async move |cx| {
        while arrivals.recv_async().await.is_ok() {
            cx.update(schedule);
        }
    })
    .detach();
    // #EXP-1514 (row 15): this app's own sessions' agent spaces (their run
    // records name this device, never the daemon's), held at once so
    // nothing expires while the rows load; off the foreground (the
    // compositor). The beat below settles them once the rows are in sync.
    let adoption: Arc<std::sync::Mutex<Option<coding::computer::Adoption>>> = Arc::new(std::sync::Mutex::new(None));
    {
        let data_dir = coding_flow::coding_data_dir(cx);
        let device = queries::own_device_id(cx);
        let switch_on = coding_flow::CodingHub::global(cx).read(cx).settings.computer_use;
        let slot = Arc::clone(&adoption);
        let spawned = std::thread::Builder::new().name("exp-space-adoption".to_string()).spawn(move || {
            let held = coding::session_teardown::start_spaces(&data_dir, &device, switch_on);
            *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(held);
        });
        if let Err(err) = spawned {
            log::warn!("[pickup] the agent spaces' adoption did not start: {err}");
        }
    }
    // S-4: the daemon's idle release — a quiescent chat gives its agent
    // process back (the row idles, the worktree stays, the next message
    // resumes it). Off the UI thread; a release re-plans.
    let live = Arc::clone(&cx.global::<PickupHost>().live);
    // #EXP-1909: the sweep's re-check before each teardown, answered here
    // (the synced rows live on the foreground).
    let (ask_ended, asked_ended) = flume::unbounded::<(String, flume::Sender<bool>)>();
    cx.spawn(async move |cx| {
        while let Ok((session_id, reply)) = asked_ended.recv_async().await {
            let _ = reply.send(cx.update(|cx| still_ended(&session_id, cx)));
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        let mut last_sweep: Option<std::time::Instant> = None;
        let sweeping = Arc::new(std::sync::atomic::AtomicBool::new(false));
        loop {
            cx.background_executor().timer(IDLE_RELEASE_BEAT).await;
            let idle = Arc::clone(&live);
            let released = cx
                .background_executor()
                .spawn(async move { idle.release_idle(std::time::Instant::now(), pickup::IDLE_RELEASE) })
                .await;
            for session_id in &released {
                log::info!("[pickup] released session {session_id}'s agent process (idle)");
            }
            // EXP-2099: a usage wall's reset passing moves no row: the pass
            // it waits for is scheduled here.
            let wall_due = cx.update(|cx| !live.wall_due(&coding_flow::coding_data_dir(cx)).is_empty());
            // #FEED-229/#FEED-336: passes run on row changes; an engine
            // sitting idle on an unread handed message moves no row, so
            // the beat runs the pass that re-delivers it (#FEED-333: or
            // retires the engine for a new run).
            let unread = live.holds_unread_idle();
            // #EXP-2354: nor does memory coming back for a held start.
            if !released.is_empty() || wall_due || unread || pickup::memory_held() {
                cx.update(schedule);
            }
            // #EXP-1514 (row 15): the adoption's second step, once the rows
            // are the server's (off the foreground: the compositor).
            let adopted = adoption.lock().unwrap_or_else(|p| p.into_inner()).is_some();
            if adopted {
                if let Some((data_dir, rows, _)) = cx.update(sweep_snapshot) {
                    let device = cx.update(|cx| queries::own_device_id(cx));
                    if let Some(held) = adoption.lock().unwrap_or_else(|p| p.into_inner()).take() {
                        std::thread::spawn(move || coding::session_teardown::settle_spaces(held, &data_dir, &rows, &device));
                    }
                }
            }
            // #EXP-1909: the daemon's sweep, here too: a session that ended
            // while no engine of it was live here (it idled first, the app
            // restarted) still holds its scopes, manifest and compose stacks.
            if last_sweep.is_some_and(|at| at.elapsed() < ENDED_SWEEP_BEAT)
                || sweeping.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                continue;
            }
            let Some((data_dir, rows, live_ids)) = cx.update(sweep_snapshot) else {
                sweeping.store(false, std::sync::atomic::Ordering::SeqCst);
                continue;
            };
            last_sweep = Some(std::time::Instant::now());
            let ask = ask_ended.clone();
            // #EXP-2782: the login's spaces, whatever the app shows.
            let (account, device) = cx.update(|cx| (queries::login_account(cx).map(|account| account.id), queries::own_device_id(cx)));
            let trpc = cx.update(|cx| queries::login_client(cx));
            // Blocking for minutes at worst (docker): a thread of its own.
            let done = Arc::clone(&sweeping);
            let spawned = std::thread::Builder::new().name("exp-ended-sweep".to_string()).spawn(move || {
                // #EXP-1514 (row 14): the agent spaces this app keeps for
                // sessions that ended, were deleted or moved away while no
                // engine of them was live here close within this beat.
                if let Some(account) = &account {
                    coding::session_teardown::sweep_spaces(&data_dir, &rows, account, &device);
                }
                let still_ended = |session_id: &str| {
                    let (reply, answer) = flume::bounded(1);
                    ask.send((session_id.to_string(), reply)).is_ok()
                        && answer.recv_timeout(ENDED_ASK_WAIT).unwrap_or(false)
                };
                coding::session_teardown::sweep_ended(&data_dir, &rows, &live_ids, &still_ended);
                // #FEED-331: a leftover scope holding the slice over its
                // limit no longer refuses every start.
                coding::session_teardown::reap_scope_under_pressure(&data_dir, &live_ids);
                // #EXP-2335: what an idle-released, stalled or failed run
                // left in its scope goes once no run drove it for a while.
                coding::session_teardown::sweep_leftover_scopes(&data_dir, &live_ids);
                // #EXP-2351: a process a session started outside its run (a
                // user service) is named in the doctor and told to it once.
                coding::scope_escapes::sweep(&data_dir, &|session, text| match &trpc {
                    Some(trpc) => coding::pickup::device_notice(trpc, session, text),
                    None => Err("signed out".to_string()),
                });
                done.store(false, std::sync::atomic::Ordering::SeqCst);
            });
            if spawned.is_err() {
                sweeping.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
    })
    .detach();
}

/// S-4: how often the IDE checks for quiescent chats to release.
const IDLE_RELEASE_BEAT: Duration = Duration::from_secs(60);
/// #EXP-1909: how often the IDE sweeps ended sessions' leftovers (the
/// daemon's beat).
const ENDED_SWEEP_BEAT: Duration = Duration::from_secs(5 * 60);
/// #EXP-1909: how long the sweep waits for the foreground's word on one
/// session; no answer = it stays.
const ENDED_ASK_WAIT: Duration = Duration::from_secs(10);

/// The synced events the pickup reads: the server's move records
/// ([`pickup::move_records`]).
pub(crate) const MOVE_EVENTS: &[&str] = &[backend_exponential::rows::SESSION_MOVED_EVENT, backend_exponential::rows::SESSION_HANDED_OFF_EVENT];

fn is_move_event(event: &domain::rows::EventRow) -> bool {
    event.name.as_deref().is_some_and(|name| MOVE_EVENTS.contains(&name))
}

/// #EXP-2782: the rows a pass plans from: the LOGIN's, whatever the app
/// shows (`queries::login_rows`). A Local desktop's own sessions are
/// `elocal::runs`'s to claim (#EXP-1727), never this host's.
fn pass_rows(cx: &App) -> Option<sync::WorkRows> {
    #[cfg(test)]
    if PASS_ON_LOCAL.with(std::cell::Cell::get) {
        let account = queries::active_account(cx).filter(|account| account.is_local())?;
        return Store::try_global(cx)?.work_rows(&account.id, cx);
    }
    queries::login_rows(cx)
}

/// Is `entity` the login's rows right now (not a Local desktop's)?
fn plans_from<T: 'static>(entity: &gpui::Entity<T>, pick: fn(&sync::WorkRows) -> gpui::EntityId, cx: &App) -> bool {
    pass_rows(cx).is_some_and(|rows| pick(&rows) == entity.entity_id())
}

/// #EXP-1909: what `coding::session_teardown::sweep_ended` reads: the data
/// dir, every synced session row and the sessions with a running engine
/// here. `None` = no account, or rows that are not in sync
/// ([`sessions_in_sync`]): no sweep this beat.
fn sweep_snapshot(cx: &mut App) -> Option<(std::path::PathBuf, Vec<SessionRow>, HashSet<String>)> {
    let synced = queries::login_rows(cx)?;
    if !sessions_in_sync(cx) {
        return None;
    }
    let live = Arc::clone(&cx.try_global::<PickupHost>()?.live);
    let live_ids = live.session_ids().into_iter().filter(|id| live.contains_live(id)).collect();
    let rows = synced.sessions.read(cx).iter().cloned().collect();
    Some((coding_flow::coding_data_dir(cx), rows, live_ids))
}

/// #EXP-1909: are the login's session rows the server's, right now
/// ([`sync::Store::sessions_in_sync`])? The sweep stops processes on these
/// rows' word: stale ones sweep nothing.
fn sessions_in_sync(cx: &App) -> bool {
    Store::try_global(cx).zip(queries::login_account(cx)).is_some_and(|(store, login)| store.sessions_in_sync(&login.id, cx))
}

/// #EXP-1909: is the session's synced row still ended, with no engine of it
/// running here, RIGHT NOW? (A person's message revives a row in place.)
fn still_ended(session_id: &str, cx: &mut App) -> bool {
    let Some(rows) = queries::login_rows(cx).filter(|_| sessions_in_sync(cx)) else {
        return false;
    };
    let ended = rows.sessions.read(cx).iter().any(|row| row.id == session_id && row.is_ended());
    ended && cx.try_global::<PickupHost>().is_some_and(|host| !host.live.contains_live(session_id))
}

/// EXP-1316: a card answered in the session view (relay → this engine)
/// closes its synced `messages` card on every client: the publisher's tap
/// maps the question onto the card at once (before the engine resolves it),
/// the foreground writes `sessions.resolveCard` with the login.
fn install_answer_tap(live: &Arc<pickup::LiveRegistry>, cx: &mut App) {
    let (resolved, inbox) = flume::unbounded::<api::sessions::AnswerInput>();
    let registry = Arc::clone(live);
    steer::answer_tap::add_answer_tap(Arc::new(move |session_id, resolution| {
        if let Some(mut input) = registry.resolve_card_input(
            session_id,
            &resolution.question_id,
            resolution.answer.clone(),
            resolution.decision.clone(),
            resolution.fresh,
            resolution.feedback.clone(),
        ) {
            // EXP-1280: a multi-select's picks ride `answers` too — the
            // closed card highlights off them.
            input.answers = resolution.answers.as_ref().map(|labels| serde_json::json!(labels));
            let _ = resolved.send(input);
        }
    }));
    cx.spawn(async move |cx| {
        while let Ok(input) = inbox.recv_async().await {
            cx.update(|cx| match queries::login_client(cx) {
                Some(trpc) => pickup::write_back_card(Arc::new(trpc), input),
                None => log::warn!("pickup: no account to resolve card {}", input.message_id),
            });
        }
    })
    .detach();
}

/// Run one pass on the next effect cycle (coalesced).
/// #LOGS-11: whether a message of a session this host runs (its device's
/// rows, its live engines) changed since the last messages delta asked.
fn hosted_messages_moved(cx: &mut App) -> bool {
    let Some(live) = cx.try_global::<PickupHost>().map(|host| host.live.session_ids().into_iter().collect::<HashSet<String>>()) else {
        return true;
    };
    let device_id = queries::own_device_id(cx);
    let Some(rows) = pass_rows(cx) else {
        return true;
    };
    let at = {
        let messages = rows.messages.read(cx);
        rows.sessions
            .read(cx)
            .iter()
            .filter(|row| row.device_id.as_deref() == Some(device_id.as_str()) || live.contains(&row.id))
            .map(|row| row.id.as_str())
            .chain(live.iter().map(String::as_str))
            .map(|id| messages.group_revision(id))
            .max()
            .unwrap_or(0)
    };
    let host = cx.global_mut::<PickupHost>();
    let moved = at != host.hosted_messages_at;
    host.hosted_messages_at = at;
    moved
}

/// #LOGS-11: whether the synced move / hand-off events
/// ([`pickup::move_records`]' input) changed since the last events delta.
fn move_events_moved(cx: &mut App) -> bool {
    use std::hash::{Hash as _, Hasher as _};
    let (Some(rows), true) = (pass_rows(cx), cx.has_global::<PickupHost>()) else {
        return true;
    };
    let at = {
        let events = rows.events.read(cx);
        let mut ids: Vec<&str> = events
            .iter()
            .filter(|event| is_move_event(event))
            .map(|event| event.id.as_str())
            .collect();
        ids.sort_unstable();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        ids.hash(&mut hasher);
        hasher.finish()
    };
    let host = cx.global_mut::<PickupHost>();
    let moved = at != host.move_events_at;
    host.move_events_at = at;
    moved
}

fn schedule(cx: &mut App) {
    let Some(host) = cx.try_global::<PickupHost>() else {
        return;
    };
    // #EXP-2919: installed while signed out, then a login whose sessions
    // this computer's service picks up.
    if host.scheduled || !crate::ede_component::Role::current().is_device() {
        return;
    }
    cx.global_mut::<PickupHost>().scheduled = true;
    cx.defer(|cx| {
        cx.global_mut::<PickupHost>().scheduled = false;
        run_pass(cx);
    });
}

/// The session a pickup action is about.
fn action_session_id(action: &PickupAction) -> &str {
    action.session_id()
}

/// One pass: snapshot, plan, execute (the daemon's `pickup_pass`).
///
/// #PERF-21: only the snapshot (and the hand-off of the plan's steps) runs
/// on the main thread. The plan reads and writes the disk (the usage
/// walls' files, the claim locks and run records of a re-claim, a moved
/// session's hand-off) and stalled the UI for seconds on a busy machine:
/// it runs on the background executor ([`plan_pass`]), with its quick
/// steps ([`execute_quick`]); one pass at a time, a pass asked for
/// meanwhile runs once it lands.
fn run_pass(cx: &mut App) {
    if cx.global::<PickupHost>().planning {
        cx.global_mut::<PickupHost>().replan = true;
        return;
    }
    let snapshot = {
        // #PERF-2: a pass runs on the main thread (deferred off a store
        // change or a timer, outside every view's span): hangs named nothing.
        let _span = tracing::trace_span!("pickup.pass").entered();
        snapshot_pass(cx)
    };
    let Some(snapshot) = snapshot else {
        return;
    };
    cx.global_mut::<PickupHost>().planning = true;
    cx.spawn(async move |cx| {
        let planned = cx.background_executor().spawn(async move { plan_pass(snapshot) }).await;
        let quick = cx.update(|cx| {
            let _span = tracing::trace_span!("pickup.dispatch").entered();
            dispatch_pass(planned, cx)
        });
        // The quick steps land before the next pass snapshots (a delivery
        // marks its messages handed): the pass is not over until then.
        if let Some((actions, deps)) = quick {
            cx.background_executor().spawn(async move { execute_quick(&actions, &deps) }).await;
        }
        cx.update(|cx| {
            let host = cx.global_mut::<PickupHost>();
            host.planning = false;
            if std::mem::take(&mut host.replan) {
                schedule(cx);
            }
        });
    })
    .detach();
}

/// #PERF-21: what one pass plans from, taken on the main thread (the
/// synced rows live there): only this machine's sessions and the rows a
/// pass can act on.
struct PassSnapshot {
    device_id: String,
    data_dir: std::path::PathBuf,
    live: Arc<pickup::LiveRegistry>,
    sessions: Vec<Arc<SessionRow>>,
    /// Each hosted session's share ([`hosted_messages`]), then the held
    /// and direct rows besides.
    messages: Vec<Arc<Vec<MessageRow>>>,
    extra_messages: Vec<MessageRow>,
    users: Vec<(String, String)>,
    move_events: Vec<domain::rows::EventRow>,
    agents: Vec<domain::rows::AgentDefRow>,
    member_users: Vec<domain::rows::User>,
    in_flight: HashSet<String>,
    stalled: HashMap<String, String>,
    /// #EXP-1412: this pass notes the stranded rows (once per app run).
    boot_sweep: bool,
    /// #FEED-359: the `sessions` shape is caught up: a row missing from it
    /// is gone (`PickupInput::sessions_complete`).
    sessions_complete: bool,
}

/// #PERF-21: what the background half of a pass hands back.
struct PlannedPass {
    /// #EXP-2589: when the earliest held bus burst is due.
    bus_wait: Option<Duration>,
    /// The rows the steps act on.
    sessions: Vec<WorkItem>,
    /// The fingerprints of those and of the sessions stalled at the
    /// snapshot ([`Self::checked`]).
    fingerprints: HashMap<String, String>,
    checked: HashSet<String>,
    reclaim: Reclaimed,
    /// The plan's steps that block (network + git) and the quick ones
    /// (they only touch a live engine, or start their own thread).
    blocking: Vec<PickupAction>,
    quick: Vec<PickupAction>,
    /// #EXP-2354: the sessions held for memory to tell (id, reason).
    memory_told: Vec<(String, String)>,
    /// The forwarded issues still to fetch.
    issue_asks: Vec<coding::forwarded_issues::Ask>,
}

/// Does `action` block (network + git)? Those run one per session on the
/// background executor, in flight ([`spawn_step`]).
fn is_blocking(action: &PickupAction, live: &pickup::LiveRegistry) -> bool {
    match action {
        // EXP-849: a switch suspends + relaunches (network + git).
        // EXP-1341: a revive resumes/launches (network + git).
        // EXP-1374: so does an interrupted run's continuation.
        PickupAction::Launch { .. }
        | PickupAction::Resume { .. }
        | PickupAction::Revive { .. }
        | PickupAction::Continue { .. }
        | PickupAction::Switch { .. } => true,
        // A delivery to an engine that just finished wakes it.
        PickupAction::Deliver { session_id, .. } => !live.contains_live(session_id),
        _ => false,
    }
}

/// The main thread's share of a pass: the snapshot. `None` = no pass now.
fn snapshot_pass(cx: &mut App) -> Option<PassSnapshot> {
    // #EXP-2782: `None` while the rows kept beside a Local desktop are
    // still being read: their install runs the pass.
    let rows = pass_rows(cx)?;
    let collections = Store::try_global(cx)?.collections().clone();
    let shown = rows.sessions == collections.sessions;
    // #PERF-9: the heavy shapes hydrate off the main thread at boot: a pass
    // over sessions without their messages (or move records) would plan
    // from half a store. One pass runs once every one of them landed.
    if shown && !["sessions", "messages", "events"].iter().all(|shape| collections.is_hydrated(shape)) {
        if !cx.global::<PickupHost>().awaiting_hydrate {
            cx.global_mut::<PickupHost>().awaiting_hydrate = true;
            cx.spawn(async move |cx| {
                collections.all_hydrated().await;
                cx.update(|cx| {
                    cx.global_mut::<PickupHost>().awaiting_hydrate = false;
                    schedule(cx);
                });
            })
            .detach();
        }
        return None;
    }
    let device_id = queries::own_device_id(cx);
    let live = Arc::clone(&cx.global::<PickupHost>().live);
    // Only this machine's sessions (and their messages) reach the plan —
    // plus, EXP-1252, the rows of engines live here that name another
    // device now (an agent moved in Settings: released without a row write).
    let live_ids: HashSet<String> = live.session_ids().into_iter().collect();
    let sessions = {
        let _span = tracing::trace_span!("pickup.sessions").entered();
        hosted_sessions(&rows, &device_id, &live_ids, cx)
    };
    // EXP-1458: who an engine reply's `@email` names (`mentionUserIds`).
    let users: Vec<(String, String)> =
        rows.users.read(cx).iter().filter_map(|user| Some((user.id.clone(), user.email.clone()?))).collect();
    let held = live.held_message_ids();
    let direct: HashSet<String> = coding::direct_inbox::pending().into_iter().map(|row| row.id).collect();
    let (messages, extra_messages) = {
        let _span = tracing::trace_span!("pickup.messages").entered();
        hosted_messages(&rows, &sessions, &held, &direct, cx)
    };
    let rest_span = tracing::trace_span!("pickup.moves").entered();
    // EXP-1542: the server's move records (a moved session's hand-off).
    // #LOGS-11: only the move lines are cloned (was every synced event).
    let move_events = rows
        .events
        .read(cx)
        .iter()
        .filter(|event| is_move_event(event))
        .cloned()
        .collect();
    // #EXP-1990: a team agent's group chat words each person's message
    // with its author (the synced `agents` + `users` rows; folded off the
    // main thread).
    let agents = rows.agents.read(cx).iter().cloned().collect();
    let member_users = rows.users.read(cx).iter().cloned().collect();
    // #EXP-1412: once per app run, as the daemon's reconcile does: a start
    // that died before its spawn left no registry entry to name it.
    drop(rest_span);
    let boot_sweep = !cx.global::<PickupHost>().boot_swept && rows.sessions.read(cx).is_ready();
    // #FEED-359: mid-refetch the collection holds only the pages that came.
    let sessions_complete = rows.sessions.read(cx).phase() == sync::ShapeSyncPhase::Live;
    let host = cx.global_mut::<PickupHost>();
    host.boot_swept |= boot_sweep;
    let (in_flight, stalled) = (host.in_flight.clone(), host.stalled.clone());
    Some(PassSnapshot {
        device_id,
        data_dir: coding_flow::coding_data_dir(cx),
        live,
        sessions,
        messages,
        extra_messages,
        users,
        move_events,
        agents,
        member_users,
        in_flight,
        stalled,
        boot_sweep,
        sessions_complete,
    })
}

/// #PERF-21: the rows this machine hosts: its device's rows, kept per
/// sessions write ([`HostedCache`]; was a clone of every hosted row per
/// pass, thousands on a busy machine), plus the rows of engines live here
/// that name another device.
fn hosted_sessions(rows: &sync::WorkRows, device_id: &str, live_ids: &HashSet<String>, cx: &mut App) -> Vec<Arc<SessionRow>> {
    let entity = rows.sessions.clone();
    let mut cache = std::mem::take(&mut cx.global_mut::<PickupHost>().hosted);
    let sessions = entity.read(cx);
    // #EXP-2746: a `local` row is a phone's (its on-device model): this
    // machine's engine never hosts one, whatever device it names.
    let on_device = |row: &SessionRow| row.device_id.as_deref() == Some(device_id) && hostable(row);
    let same = cache.sessions_store == Some(entity.entity_id()) && cache.device_id == device_id;
    let changed = same.then(|| sessions.changed_since(cache.sessions_at)).flatten();
    let incremental = changed.is_some_and(|keys| {
        keys.iter().all(|key| matches!(key, sync::protocol::RowKey::Single(_)))
            && {
                for key in keys {
                    let sync::protocol::RowKey::Single(id) = key else { continue };
                    match sessions.get(id).filter(|row| on_device(row)) {
                        Some(row) => {
                            cache.sessions.insert(id.clone(), Arc::new(row.clone()));
                        }
                        None => {
                            cache.sessions.remove(id);
                        }
                    }
                }
                true
            }
    });
    if !incremental {
        cache.sessions = sessions.iter().filter(|row| on_device(row)).map(|row| (row.id.clone(), Arc::new(row.clone()))).collect();
    }
    cache.sessions_store = Some(entity.entity_id());
    cache.device_id = device_id.to_string();
    cache.sessions_at = sessions.revision();
    let mut rows: Vec<Arc<SessionRow>> = cache.sessions.values().cloned().collect();
    rows.extend(
        live_ids
            .iter()
            .filter(|id| !cache.sessions.contains_key(*id))
            .filter_map(|id| sessions.get(id))
            .map(|row| Arc::new(row.clone())),
    );
    cx.global_mut::<PickupHost>().hosted = cache;
    rows
}

/// #EXP-2746 (phone-runner.json): whether this machine's engine may host
/// `row`: never a phone's `local` agent session.
fn hostable(row: &SessionRow) -> bool {
    !domain::phone_runner::is_local_agent(row.cli.as_deref())
}

/// #EXP-1730: keyed by their own `session_id`.
/// #LOGS-11: only the rows a pass can act on (was every hosted message,
/// a long chat's thousands cloned per pass): an unconsumed input, a card,
/// a system line (a move's), a row an engine here holds, a row the direct
/// inbox holds (its dedupe). A consumed plain message is history.
/// #PERF-21: each session's share is kept per change of ITS messages
/// ([`HostedCache`]), shared with the background half (which flattens
/// them); the held and direct rows ride beside it.
fn hosted_messages(
    rows: &sync::WorkRows,
    sessions: &[Arc<SessionRow>],
    held: &HashSet<String>,
    direct: &HashSet<String>,
    cx: &mut App,
) -> (Vec<Arc<Vec<MessageRow>>>, Vec<MessageRow>) {
    let entity = rows.messages.clone();
    let mut cache = std::mem::take(&mut cx.global_mut::<PickupHost>().hosted);
    let messages = entity.read(cx);
    if cache.messages_store != Some(entity.entity_id()) {
        cache.messages.clear();
        cache.messages_store = Some(entity.entity_id());
    }
    let kept = |message: &MessageRow| {
        message.consumed_at.as_deref().is_none_or(str::is_empty)
            || message.card.as_ref().is_some_and(|card| !card.is_null())
            || message.author_kind.as_deref() == Some("system")
    };
    let hosted: HashSet<&str> = sessions.iter().map(|row| row.id.as_str()).collect();
    cache.messages.retain(|id, _| hosted.contains(id.as_str()));
    let mut shares = Vec::with_capacity(hosted.len());
    for id in &hosted {
        let at = messages.group_revision(id);
        let share = match cache.messages.get(*id) {
            Some((seen, share)) if *seen == at => Arc::clone(share),
            _ => {
                let share: Arc<Vec<MessageRow>> = Arc::new(messages.in_group(id).filter(|message| kept(message)).cloned().collect());
                cache.messages.insert(id.to_string(), (at, Arc::clone(&share)));
                share
            }
        };
        if !share.is_empty() {
            shares.push(share);
        }
    }
    let extra = held
        .iter()
        .chain(direct)
        .collect::<HashSet<_>>()
        .into_iter()
        .filter_map(|id| messages.get(id))
        .filter(|message| hosted.contains(message.session_id.as_str()) && !kept(message))
        .cloned()
        .collect();
    cx.global_mut::<PickupHost>().hosted = cache;
    (shares, extra)
}

/// #PERF-21: the background half of a pass: the registry's upkeep, the
/// re-claim's disk reads and the plan.
fn plan_pass(snapshot: PassSnapshot) -> PlannedPass {
    let _span = tracing::trace_span!("pickup.plan").entered();
    let PassSnapshot {
        device_id,
        data_dir,
        live,
        sessions,
        messages,
        extra_messages,
        users,
        move_events,
        agents,
        member_users,
        in_flight,
        stalled,
        boot_sweep,
        sessions_complete,
    } = snapshot;
    // #EXP-2750: the synced rows as the runner core's work.
    let sessions: Vec<WorkItem> = sessions.iter().map(|row| WorkItem::from(&**row)).collect();
    let mut messages: Vec<MessageRow> = messages.iter().flat_map(|share| share.iter().cloned()).chain(extra_messages).collect();
    let member_inputs = pickup::MemberInputs::new(&sessions, agents.iter(), member_users.iter());
    coding::sealing::note_users(users);
    // EXP-1458: agent-to-agent messages that came over eNet ahead of their
    // synced copy (deduped by id against it).
    coding::direct_inbox::merge(&mut messages);
    let messages: Vec<WorkMessage> = runner_core::work::messages(&messages);
    for session_id in live.prune() {
        log::debug!("[pickup] session {session_id}'s engine is gone");
    }
    live.settle_handed(&messages);
    live.settle_options(&sessions);
    // #LOGS-11: the messages grouped once (was a scan of every hosted
    // message per hosted session).
    let mut by_session: HashMap<&str, Vec<&WorkMessage>> = HashMap::new();
    for message in &messages {
        by_session.entry(message.session_id.as_str()).or_default().push(message);
    }
    let fingerprints: HashMap<String, String> = sessions
        .iter()
        .map(|row| (row.id.clone(), fingerprint(row, by_session.get(row.id.as_str()).into_iter().flatten().copied())))
        .collect();
    let live_ids: HashSet<String> = live.session_ids().into_iter().collect();
    if boot_sweep {
        crate::session_registry::note_left_behind(stranded_rows(&device_id, &sessions, &live_ids, &in_flight));
    }
    // NEW-5: the sessions an earlier process left behind, re-claimed first
    // (a continuation goes in flight before this pass plans).
    let reclaim = reclaim_left_behind(&device_id, &data_dir, &sessions, &messages, &live, &in_flight);
    let mut in_flight = in_flight;
    in_flight.extend(reclaim.mid_turn.iter().map(|row| row.id.clone()));
    let forwarded = live.forwarded_issues(&device_id, &sessions, &messages);
    let views = live.live_views();
    let revive_held = live.revive_held();
    let wall_due = live.wall_due(&data_dir);
    let moves = backend_exponential::rows::move_records(&move_events);
    let mut actions: Vec<PickupAction> = pickup::plan(PickupInput {
        device_id: &device_id,
        sessions: &sessions,
        messages: &forwarded.messages,
        live: &views,
        in_flight: &in_flight,
        revive_held: &revive_held,
        wall_due: &wall_due,
        moves: &moves,
        member_inputs: &member_inputs,
        sessions_complete,
    });
    // Rows this host claimed whose launch failed transiently read `running`
    // — the plan only launches `queued` ones.
    actions.extend(live.retry_launches(&device_id, &sessions, &in_flight));
    // #EXP-2144: an update's drain (`crate::update`).
    pickup::drop_held_turns(&mut actions);
    // #EXP-2354: no new engine while the machine is short of memory.
    let memory_told = pickup::drop_memory_held(&mut actions);
    // #EXP-2589 (eagent coalesce.json): an idle reader's bus-only queue
    // waits for its burst to settle; a timer runs the pass it waits for.
    let bus_wait = pickup::drop_bus_bursts(&mut actions, &sessions);
    let (blocking, quick): (Vec<PickupAction>, Vec<PickupAction>) = actions
        .into_iter()
        .filter(|action| !(is_blocking(action, &live) && stalled.contains_key(action_session_id(action))))
        .partition(|action| is_blocking(action, &live));
    // Only what the main thread reads goes back (the rest drops here, off
    // it): the acting rows and the fingerprints of the stalled ones and
    // the steps' sessions.
    let acting: HashSet<&str> = blocking
        .iter()
        .chain(&quick)
        .map(action_session_id)
        .chain(reclaim.mid_turn.iter().map(|row| row.id.as_str()))
        .collect();
    let issue_asks = forwarded.asks;
    let sessions: Vec<WorkItem> = sessions.into_iter().filter(|row| acting.contains(row.id.as_str())).collect();
    let fingerprints: HashMap<String, String> = fingerprints
        .into_iter()
        .filter(|(id, _)| acting.contains(id.as_str()) || stalled.contains_key(id))
        .collect();
    let checked: HashSet<String> = stalled.into_keys().collect();
    PlannedPass { sessions, fingerprints, checked, reclaim, blocking, quick, memory_told, bus_wait, issue_asks }
}

/// #PERF-21: back on the main thread: the stalls, the re-claim's reports,
/// the blocking steps put in flight. Returns the quick steps (with their
/// deps) for the background executor.
fn dispatch_pass(planned: PlannedPass, cx: &mut App) -> Option<(Vec<PickupAction>, Arc<PickupDeps>)> {
    let PlannedPass { sessions, fingerprints, checked, reclaim, blocking, quick, memory_told, bus_wait, issue_asks } = planned;
    if let Some(wait) = bus_wait {
        retry_bus_burst(cx, wait);
    }
    // A stall lasts only while nothing about the session moved (one parked
    // since the snapshot waits for the next pass).
    cx.global_mut::<PickupHost>()
        .stalled
        .retain(|session_id, at| !checked.contains(session_id) || fingerprints.get(session_id.as_str()) == Some(&*at));
    // #EXP-1492: passes run on row changes, and a sibling's claim going
    // stale is none: without this re-pass the grace ran out with the
    // session re-claimed by nobody.
    if reclaim.contended {
        retry_reclaim(cx);
    }
    if dry() {
        return None;
    }
    if !memory_told.is_empty() {
        if let Some(trpc) = queries::login_client(cx) {
            pickup::tell_memory_held(Arc::new(trpc), memory_told);
        }
    }
    let device_id = queries::own_device_id(cx);
    if !issue_asks.is_empty() {
        if let Some(trpc) = queries::login_client(cx) {
            let live = Arc::clone(&cx.global::<PickupHost>().live);
            let sink: Arc<dyn runner_core::WorkSink> = Arc::new(trpc);
            coding::forwarded_issues::ask(&live, &sink, &device_id, issue_asks);
        }
    }
    finish_reclaim(&device_id, &sessions, reclaim, &fingerprints, cx);
    // A step that finished meanwhile may have parked its session, or a
    // re-claim put it in flight: those wait.
    let blocking: Vec<PickupAction> = {
        let host = cx.global::<PickupHost>();
        blocking
            .into_iter()
            .filter(|action| {
                let id = action_session_id(action);
                !host.in_flight.contains(id) && !host.stalled.contains_key(id)
            })
            .collect()
    };
    if blocking.is_empty() && quick.is_empty() {
        return None;
    }
    // Only the roots the steps are about: their linked issues' keys.
    let acting: HashSet<&str> = blocking.iter().chain(&quick).map(action_session_id).collect();
    let rows: Vec<WorkItem> = sessions.iter().filter(|row| acting.contains(row.id.as_str())).cloned().collect();
    let deps = Arc::new(pickup_deps(&device_id, &rows, cx)?);
    for action in blocking {
        let session_id = action_session_id(&action).to_string();
        if cx.global::<PickupHost>().in_flight.contains(&session_id) {
            continue;
        }
        let at = fingerprints.get(session_id.as_str()).cloned().unwrap_or_default();
        let deps = Arc::clone(&deps);
        spawn_step(session_id.clone(), at, cx, move || run_step(&session_id, &action, &deps));
    }
    (!quick.is_empty()).then_some((quick, deps))
}

/// #PERF-21: the plan's quick steps, in order, off the main thread (a
/// moved session's hand-off reads its run record and reports it).
fn execute_quick(actions: &[PickupAction], deps: &PickupDeps) {
    for action in actions {
        if let Err(err) = pickup::execute(action, deps) {
            log::warn!("[pickup] {err}");
        }
    }
}

/// One blocking step on the background executor ([`spawn_step`]).
fn run_step(session_id: &str, action: &PickupAction, deps: &PickupDeps) -> StepOutcome {
    match action {
        PickupAction::Launch { session } => match pickup::launch_queued(session, deps) {
            Ok(LaunchQueued::Launched { session_id }) => {
                log::info!("[pickup] launched {session_id}");
                StepOutcome::Progressed
            }
            // Refused + reported on the row: nothing to retry.
            Ok(LaunchQueued::Disabled { reason }) => {
                log::warn!("[pickup] {session_id} disabled: {reason}");
                StepOutcome::Progressed
            }
            // #FEED-321: held for an update's restart: retried on the timer
            // (the drain may end without one), never parked on the row.
            Ok(LaunchQueued::Skipped { reason: pickup::SKIPPED_DRAINING }) => {
                log::info!("[pickup] {session_id} waits: {}", pickup::SKIPPED_DRAINING);
                StepOutcome::Failed
            }
            Ok(LaunchQueued::Skipped { reason }) => {
                log::info!("[pickup] {session_id} skipped: {reason}");
                StepOutcome::Stalled
            }
            Err(err) => {
                log::warn!("[pickup] launching {session_id} failed: {err}");
                StepOutcome::Failed
            }
        },
        PickupAction::Resume { session, messages } => woke(session_id, pickup::resume_session(session, messages, deps)),
        PickupAction::Deliver { messages, .. } => woke(session_id, pickup::deliver_messages(session_id, messages, deps)),
        // EXP-1341: the registry backs a failed revive off on its own.
        // #EXP-1492: a claim another process here holds retries on the
        // timer (that process may be on its way out).
        PickupAction::Revive { session } => match pickup::revive_session(session, deps) {
            Ok(()) => StepOutcome::Progressed,
            Err(pickup::WakeError::Contended) => StepOutcome::Failed,
            Err(err) => {
                log::warn!("[pickup] reviving {session_id}: {err}");
                StepOutcome::Progressed
            }
        },
        // EXP-1374: the registry backs a failed continuation off on its
        // own (`revive_held`), like a revive.
        PickupAction::Continue { session } => match pickup::continue_interrupted(session, deps) {
            Ok(()) => StepOutcome::Progressed,
            Err(pickup::WakeError::Contended) => StepOutcome::Failed,
            Err(err) => {
                log::warn!("[pickup] continuing {session_id}: {err}");
                StepOutcome::Progressed
            }
        },
        PickupAction::Switch { session, account, messages } => {
            switched(session_id, account, pickup::switch_session(session, account, None, messages, deps))
        }
        other => match pickup::execute(other, deps) {
            Ok(()) => StepOutcome::Progressed,
            Err(err) => {
                log::warn!("[pickup] {err}");
                StepOutcome::Failed
            }
        },
    }
}

/// #EXP-2144: hold new turns back for an update's restart, or let them go
/// (a pass runs what waited).
pub(crate) fn hold_turns(hold: bool, cx: &mut App) {
    if pickup::hold_turns(hold) && !hold {
        schedule(cx);
    }
}

/// #EXP-2144: a start, wake or switch is on its way to an engine (its
/// message may be claimed already). #FEED-321: for
/// [`pickup::START_HOLD_MAX`] at most: a hung step holds no update.
pub(crate) fn starting(cx: &App) -> bool {
    cx.try_global::<PickupHost>()
        .is_some_and(|host| pickup::starts_in_flight(host.begun.values().copied(), Instant::now()))
}

/// NEW-5: the sessions the pickup holds — engines live here and steps in
/// flight (the heartbeat's `liveSessionIds`).
pub(crate) fn hosted_ids(cx: &App) -> Vec<String> {
    let Some(host) = cx.try_global::<PickupHost>() else {
        return Vec::new();
    };
    let mut ids = host.live.session_ids();
    ids.extend(host.in_flight.iter().cloned());
    ids
}

/// #EXP-1412: the rows of this device that read `running` (or idle but `busy`)
/// with no engine here and nothing starting them, the set the daemon's
/// `reconcile_rows` takes back at startup.
fn stranded_rows(
    device_id: &str,
    sessions: &[WorkItem],
    live: &HashSet<String>,
    in_flight: &HashSet<String>,
) -> Vec<String> {
    sessions
        .iter()
        .filter(|row| {
            row.on_device(device_id)
                && (row.status_is(domain::contract::SESSION_STATUS_RUNNING)
                    || (row.status_is(domain::contract::SESSION_STATUS_IDLE) && row.busy))
                && !live.contains(&row.id)
                && !in_flight.contains(&row.id)
        })
        .map(|row| row.id.clone())
        .collect()
}

/// NEW-5: what the re-claim found ([`reclaim_left_behind`]), for the main
/// thread to report and start ([`finish_reclaim`]).
#[derive(Default)]
struct Reclaimed {
    /// A row a sibling process here still holds: retry on the timer.
    contended: bool,
    /// Mid-turn rows: a continuation turn each.
    mid_turn: Vec<WorkItem>,
    /// Re-claimed between turns: reported idle.
    idle: Vec<String>,
    /// Claimed but never started: settled.
    unstarted: Vec<String>,
}

/// NEW-5 (the daemon's `reconcile_rows`): re-claim each session an earlier
/// process of this app left behind ([`crate::session_registry::left_behind`])
/// once its row is here — a pending input replays through [`pickup::plan`]'s
/// Resume, a mid-turn row resumes with [`pickup::continue_after_restart`]'s
/// continuation turn, a `running` row between turns goes idle. A row a
/// sibling process holds is skipped by its claim lock (EXP-229).
/// #PERF-21: on the background executor (the claim locks and run records
/// are files); [`finish_reclaim`] reports and starts what it found.
fn reclaim_left_behind(
    device_id: &str,
    data_dir: &std::path::Path,
    sessions: &[WorkItem],
    messages: &[WorkMessage],
    live: &pickup::LiveRegistry,
    in_flight: &HashSet<String>,
) -> Reclaimed {
    let mut found = Reclaimed::default();
    let left = crate::session_registry::left_behind();
    if left.is_empty() {
        return found;
    }
    let pending: HashSet<&str> = messages
        .iter()
        .filter(|message| pickup::is_pending_input(message))
        .map(|message| message.session_id.as_str())
        .collect();
    for row in sessions.iter().filter(|row| left.contains(&row.id)) {
        let open = row.status_is(domain::contract::SESSION_STATUS_RUNNING)
            || row.status_is(domain::contract::SESSION_STATUS_IDLE);
        if !open || row.device_id.as_deref() != Some(device_id) || live.contains_live(&row.id) || in_flight.contains(&row.id) {
            crate::session_registry::settle_left_behind(&row.id);
            continue;
        }
        // The claim a sibling process still holds stays on the list: the
        // process that left the row behind may be the one on its way out
        // (the app before a self-update), its claim stale a few seconds
        // later — the next pass within the grace re-claims it then.
        let step = runner::pickup_steps::reclaim_row(data_dir, row, pending.contains(row.id.as_str()));
        if step == Reclaim::Contended {
            found.contended = true;
            continue;
        }
        crate::session_registry::settle_left_behind(&row.id);
        match step {
            Reclaim::Continue => found.mid_turn.push(row.clone()),
            Reclaim::Idle => found.idle.push(row.id.clone()),
            Reclaim::Unstarted => found.unstarted.push(row.id.clone()),
            Reclaim::Contended | Reclaim::Replay | Reclaim::Waiting => {}
        }
    }
    found
}

/// NEW-5: the re-claim's reports (a thread of their own) and its
/// continuation turns (in flight, on the background executor).
fn finish_reclaim(
    device_id: &str,
    sessions: &[WorkItem],
    reclaim: Reclaimed,
    fingerprints: &HashMap<String, String>,
    cx: &mut App,
) {
    let Reclaimed { mid_turn, idle, unstarted, .. } = reclaim;
    if mid_turn.is_empty() && idle.is_empty() && unstarted.is_empty() {
        return;
    }
    let Some(trpc) = queries::login_client(cx).map(Arc::new) else {
        return;
    };
    runner::pickup_steps::report_reclaimed(Arc::clone(&trpc) as Arc<dyn runner_core::WorkSink>, device_id.to_string(), unstarted, idle);
    if mid_turn.is_empty() {
        return;
    }
    let Some(deps) = pickup_deps(device_id, sessions, cx) else {
        return;
    };
    let deps = Arc::new(deps);
    for row in mid_turn {
        if cx.global::<PickupHost>().in_flight.contains(&row.id) {
            continue;
        }
        let at = fingerprints.get(row.id.as_str()).cloned().unwrap_or_default();
        let deps = Arc::clone(&deps);
        let trpc = Arc::clone(&trpc);
        let device_id = device_id.to_string();
        spawn_step(row.id.clone(), at, cx, move || {
            match runner::pickup_steps::continue_mid_turn(&*trpc, &device_id, &row, &deps) {
                Ok(()) => StepOutcome::Progressed,
                Err(_) => StepOutcome::Failed,
            }
        });
    }
}

/// #EXP-1492: one pass [`RECLAIM_RETRY`] from now for the left-behind
/// sessions a sibling process still held (armed once at a time).
/// #EXP-2589: the pass a held bus burst waits for (a row moving runs one
/// sooner; the pass then holds or delivers again).
fn retry_bus_burst(cx: &mut App, wait: Duration) {
    static TIMER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    // One timer at a time: its pass arms the next one.
    if TIMER.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait + Duration::from_millis(50)).await;
        TIMER.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = cx.update(schedule);
    })
    .detach();
}

fn retry_reclaim(cx: &mut App) {
    let host = cx.global_mut::<PickupHost>();
    if host.reclaim_retry {
        return;
    }
    host.reclaim_retry = true;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(RECLAIM_RETRY).await;
        let _ = cx.update(|cx| {
            cx.global_mut::<PickupHost>().reclaim_retry = false;
            schedule(cx);
        });
    })
    .detach();
}

/// #EXP-1492: how soon a skipped re-claim tries again (the app before a
/// self-update exits within seconds).
const RECLAIM_RETRY: Duration = Duration::from_secs(5);

/// EXP-1005 — the account ROTATION's switch of a session hosted here: THE
/// switch ([`pickup::switch_session`], the one a person's `sessions.send
/// {sessionId, account}` takes through the pass), run with the session in
/// flight and `prompt` (the rotation's note) as the seed turn. `false` =
/// refused before anything moved: the session is not hosted here, a step
/// already holds it, or its turn is in flight.
pub(crate) fn switch_locally(
    session_id: &str,
    target: String,
    prompt: String,
    cx: &mut App,
) -> bool {
    let Some(host) = cx.try_global::<PickupHost>() else {
        return false;
    };
    if host.in_flight.contains(session_id) {
        return false;
    }
    let live = Arc::clone(&host.live);
    if !live.get(session_id).is_some_and(|engine| !engine.is_done() && engine.is_idle()) {
        return false;
    }
    let Some(row) = crate::session_data::session(session_id, cx).map(WorkItem::from) else {
        return false;
    };
    let device_id = queries::own_device_id(cx);
    let Some(deps) = pickup_deps(&device_id, std::slice::from_ref(&row), cx) else {
        return false;
    };
    let at = fingerprint(&row, None::<&WorkMessage>);
    let id = session_id.to_string();
    spawn_step(id.clone(), at, cx, move || {
        switched(&id, &target, pickup::switch_session(&row, &target, Some(&prompt), &[], &deps))
    });
    true
}

/// Did a wake (a Resume, or a delivery that had to re-spawn) hand anything
/// to an engine? Nothing handed = a stall (the wake was refused for these
/// messages). A claim another process of this install holds is RETRIED on
/// the timer, never parked on the row: that process may be on its way out
/// (the app that just self-updated) and its claim goes stale seconds later
/// with nothing on the row to re-open the plan.
fn woke(session_id: &str, result: Result<Vec<String>, pickup::WakeError>) -> StepOutcome {
    match result {
        Ok(delivered) if delivered.is_empty() => {
            log::info!("[pickup] nothing delivered to {session_id}");
            StepOutcome::Stalled
        }
        Ok(delivered) => {
            log::info!("[pickup] delivered {} message(s) to {session_id}", delivered.len());
            StepOutcome::Progressed
        }
        Err(pickup::WakeError::Contended) => {
            log::info!(
                "[pickup] {session_id} is held by another process here — retrying in {}s",
                STEP_RETRY.as_secs()
            );
            StepOutcome::Failed
        }
        // #EXP-2081: a refused wake waits out its backoff: the retry timer
        // keeps running, nothing is logged every time.
        Err(pickup::WakeError::Backoff) => StepOutcome::Failed,
        Err(err) => {
            log::warn!("[pickup] delivering to {session_id} failed: {err}");
            StepOutcome::Failed
        }
    }
}

/// How a switch ended: a busy engine waits for its turn to end (the row's
/// `busy` edge moves its fingerprint), a failure for the retry timer.
/// `account` empty = a reconfigure (EXP-1334), named so in the log.
fn switched(
    session_id: &str,
    account: &str,
    result: Result<pickup::Switched, pickup::SwitchError>,
) -> StepOutcome {
    let kind = switch_kind(account);
    match result {
        Ok(outcome) => {
            log::info!("[pickup] {kind} of {session_id}: {outcome:?}");
            StepOutcome::Progressed
        }
        Err(pickup::SwitchError::Busy) => StepOutcome::Stalled,
        Err(err) => {
            log::warn!("[pickup] {kind} of {session_id} failed: {err}");
            StepOutcome::Failed
        }
    }
}

/// How a pickup step ended: whether the next pass may plan the same step
/// for that session straight away.
enum StepOutcome {
    /// It moved the session along (the rows will follow).
    Progressed,
    /// It changed nothing and retrying unchanged would change nothing either
    /// (a refused or foreign-held claim): wait for the row to move.
    Stalled,
    /// It failed, or another process here holds the claim: wait for the
    /// row to move, or [`STEP_RETRY`].
    Failed,
}

/// How long a FAILED step waits before the same step is planned again.
const STEP_RETRY: Duration = Duration::from_secs(30);

/// A test that starts a real engine runs its steps on threads of their
/// own: a launch step blocks until the foreground answers
/// ([`launch_fn`]), and the test executor runs background work on the
/// foreground's thread.
#[cfg(test)]
thread_local! {
    static STEPS_ON_THREADS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// One blocking step off the foreground.
async fn run_blocking_step(cx: &gpui::AsyncApp, step: impl FnOnce() -> StepOutcome + Send + 'static) -> StepOutcome {
    #[cfg(test)]
    if STEPS_ON_THREADS.get() {
        let (done, outcome) = flume::bounded(1);
        std::thread::spawn(move || {
            let _ = done.send(step());
        });
        return outcome.recv_async().await.unwrap_or(StepOutcome::Failed);
    }
    cx.background_executor().spawn(async move { step() }).await
}

/// Run one blocking pickup step on the background executor with
/// `session_id` marked in flight, then plan again. A step that changed
/// nothing parks the session at `at` (its [`fingerprint`] when planned).
fn spawn_step(
    session_id: String,
    at: String,
    cx: &mut App,
    step: impl FnOnce() -> StepOutcome + Send + 'static,
) {
    let host = cx.global_mut::<PickupHost>();
    host.in_flight.insert(session_id.clone());
    host.begun.insert(session_id.clone(), Instant::now());
    cx.spawn(async move |cx| {
        let outcome = run_blocking_step(cx, step).await;
        let failed = matches!(outcome, StepOutcome::Failed);
        let _ = cx.update(|cx| {
            let host = cx.global_mut::<PickupHost>();
            host.in_flight.remove(&session_id);
            host.begun.remove(&session_id);
            if !matches!(outcome, StepOutcome::Progressed) {
                host.stalled.insert(session_id.clone(), at.clone());
            }
            schedule(cx);
        });
        if failed {
            cx.background_executor().timer(STEP_RETRY).await;
            let _ = cx.update(|cx| {
                let host = cx.global_mut::<PickupHost>();
                if host.stalled.get(&session_id) == Some(&at) {
                    host.stalled.remove(&session_id);
                    schedule(cx);
                }
            });
        }
    })
    .detach();
}

/// What the pickup needs from this app, snapshotted on the foreground. The
/// root → identifiers map is captured whole: the pickup asks it on the
/// background executor, where the collections are unreachable.
fn pickup_deps(device_id: &str, sessions: &[WorkItem], cx: &mut App) -> Option<PickupDeps> {
    // #EXP-2782: the login's, whatever the app shows.
    let coding = coding_flow::coding_deps_of(queries::login_account(cx)?, cx)?;
    let settings = coding.settings.clone();
    // The host defaults under every row's pickers; the row decides plan
    // mode (S-3: the defaults never carry one).
    let options = coding::LaunchOptions::defaults_for(&settings, settings.default_agent);
    let mut identifiers: HashMap<String, Vec<String>> = HashMap::new();
    for row in sessions {
        let root_id = row.root_id_or_self().to_string();
        if !identifiers.contains_key(&root_id) {
            let idents = crate::session_data::login_issues_of_root(&root_id, cx).into_iter().map(|(_, identifier)| identifier).collect();
            identifiers.insert(root_id, idents);
        }
    }
    Some(PickupDeps {
        coding: Arc::new(coding),
        device_id: device_id.to_string(),
        device_label: coding::default_device_label(),
        options,
        live: Arc::clone(&cx.global::<PickupHost>().live),
        launch: launch_fn(cx),
        issue_identifiers: Arc::new(move |root_id: &str| {
            identifiers.get(root_id).cloned().unwrap_or_default()
        }),
    })
}

/// The pickup's spawn: called on the background executor, it hands the
/// prepared launch to the foreground inbox ([`install`]) and waits for the
/// engine. Never call it on the foreground — it blocks until the foreground
/// answers.
fn launch_fn(cx: &App) -> pickup::LaunchFn {
    let launches = cx.global::<PickupHost>().launches.clone();
    Arc::new(move |prepared| {
        let (reply, answer) = flume::bounded(1);
        launches
            .send((prepared, reply))
            .map_err(|_| "The app is shutting down.".to_string())?;
        answer
            .recv()
            .map_err(|_| "The app is shutting down.".to_string())?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-2782: the pickup, the ended sweep and eNet's teams run on the
    /// LOGIN while the app shows a Local desktop: off its rows kept beside
    /// the desktop's, followed as they sync, and back on the store's own
    /// once the desktop is left.
    #[gpui::test]
    fn the_login_is_planned_while_a_local_desktop_is_open(cx: &mut gpui::TestAppContext) {
        use sync::protocol::{RowKey, ShapeMessage};
        cx.executor().allow_parking();
        pickup::always_room_for_test();
        let dir = crate::test_home::tempdir().unwrap();
        let data_dir = dir.path().to_path_buf();
        let auth = api::AuthStore::load(data_dir.clone());
        let user: api::AuthUser = serde_json::from_value(serde_json::json!({"id": "u1", "email": "u1@example.com"})).unwrap();
        // Nothing answers there: the rows come from the store alone.
        let login = auth.sign_in("http://127.0.0.1:9", "token", &user).unwrap();
        let db = api::account_db_path(&data_dir, &login.id);
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let device = steer::persistent_device_id(&data_dir);
        let sqlite = sync::store::ShapeStore::open(&db).unwrap();
        let put = |shape: &str, rows: Vec<serde_json::Value>| -> Vec<RowKey> {
            let keys: Vec<RowKey> = rows.iter().map(|row| RowKey::Single(row["id"].as_str().unwrap().to_string())).collect();
            let inserts: Vec<ShapeMessage> =
                rows.iter().zip(&keys).map(|(row, key)| ShapeMessage::Insert { key: key.clone(), value: row.as_object().unwrap().clone() }).collect();
            sqlite.apply_batch(sync::shapes::shape_by_name(shape).unwrap(), &inserts, None).unwrap();
            keys
        };
        let session = |id: &str, device: &str, status: &str| serde_json::json!({"id": id, "root_id": id, "device_id": device, "status": status, "digest": {"messages": []}});
        let message = |id: &str, session: &str| serde_json::json!({"id": id, "session_id": session, "root_id": session, "author_kind": "user", "body": id});
        put("teams", vec![serde_json::json!({"id": "t1", "name": "Team", "slug": "team"})]);
        put("sessions", vec![session("idle", &device, "idle"), session("over", &device, "ended"), session("far", "elsewhere", "idle")]);
        put("messages", vec![message("m-idle", "idle"), message("m-over", "over"), message("m-far", "far")]);
        sqlite.mark_live(&["teams", "sessions", "messages", "events", "users", "agents"]).unwrap();

        cx.update(|cx| {
            cx.set_global(crate::AuthContext { auth: auth.clone(), client: Arc::new(api::AuthClient::new()), data_dir: data_dir.clone() });
            let store = Store::open(cx, None, None);
            cx.set_global(store.clone());
            let config = sync::AccountSyncConfig {
                account_id: login.id.clone(),
                base_url: login.instance_url.clone(),
                db_path: db.clone(),
                token: Arc::new(|| None),
                shapes: None,
            };
            store.connect(config, cx).unwrap();
            let (launches, _) = flume::unbounded();
            cx.set_global(PickupHost {
                launches,
                live: Arc::new(pickup::LiveRegistry::default()),
                in_flight: HashSet::new(),
                begun: HashMap::new(),
                stalled: HashMap::new(),
                scheduled: false,
                boot_swept: true,
                reclaim_retry: false,
                hosted_messages_at: 0,
                move_events_at: 0,
                awaiting_hydrate: false,
                planning: false,
                hosted: HostedCache::default(),
                replan: false,
            });
            crate::local_desktops::install(data_dir.join("desktops"), cx);
            assert!(crate::local_desktops::enter_current(cx));
            assert!(queries::active_account(cx).is_some_and(|account| account.is_local()));
        });
        fn until(cx: &mut gpui::TestAppContext, what: &str, mut ready: impl FnMut(&mut App) -> bool) {
            for _ in 0..500 {
                cx.run_until_parked();
                if cx.update(&mut ready) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("never: {what}");
        }
        let resumed = |cx: &mut App| -> Vec<(String, Vec<String>)> {
            let Some(snapshot) = snapshot_pass(cx) else { return Vec::new() };
            let planned = plan_pass(snapshot);
            let mut resumed: Vec<(String, Vec<String>)> = planned
                .blocking
                .iter()
                .filter_map(|action| match action {
                    PickupAction::Resume { session, messages } => Some((session.id.clone(), messages.iter().map(|m| m.id.clone()).collect())),
                    _ => None,
                })
                .collect();
            resumed.sort();
            resumed
        };
        until(cx, "the login's rows beside the desktop's", |cx| queries::login_rows(cx).is_some());
        cx.update(|cx| {
            let rows = queries::login_rows(cx).unwrap();
            assert_eq!(rows.teams.read(cx).iter().map(|team| team.id.as_str()).collect::<Vec<_>>(), ["t1"], "the login's teams, not the desktop's");
            assert_eq!(rows.sessions.read(cx).len(), 3);
            assert!(rows.sessions.read(cx).iter().all(|row| row.digest.is_none()));
            assert_eq!(rows.messages.read(cx).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["m-idle"], "only what this device hosts");
            assert_eq!(resumed(cx), [("idle".to_string(), vec!["m-idle".to_string()])]);
            assert!(queries::login_client(cx).is_some_and(|client| client.base_url().contains("127.0.0.1")));
            // Not swept on the cache's word alone.
            assert!(sweep_snapshot(cx).is_none());
        });

        let sent = |cx: &mut gpui::TestAppContext, shape: &'static str, keys: Vec<RowKey>| {
            let delta = sync::ShapeDelta::Applied { account_id: login.id.clone(), shape, keys, full_replace: false, up_to_date: true };
            cx.update(|cx| Store::global(cx).manager().send_for_test(delta));
        };
        // A new message of a hosted session, one of a session elsewhere.
        let keys = put("messages", vec![message("m-next", "idle"), message("m-far2", "far")]);
        sent(cx, "messages", keys);
        until(cx, "the synced message", |cx| resumed(cx) == [("idle".to_string(), vec!["m-idle".to_string(), "m-next".to_string()])]);
        // The ended session is revived: it brings the message it waits with.
        let keys = put("sessions", vec![session("over", &device, "idle")]);
        sent(cx, "sessions", keys);
        until(cx, "the revived session", |cx| resumed(cx).iter().any(|(id, messages)| id == "over" && messages == &["m-over"]));
        cx.update(|cx| {
            assert_eq!(queries::login_rows(cx).unwrap().messages.read(cx).len(), 3);
            assert_eq!(sweep_snapshot(cx).expect("the server answered").1.len(), 3);
        });

        // Signed out meanwhile: nothing of the login stays.
        cx.update(|cx| {
            crate::session::signed_out_elsewhere(&login.id, cx);
            assert!(queries::login_rows(cx).is_none());
            assert!(Store::global(cx).beside_rows().sessions.read(cx).is_empty());
            assert!(crate::local_desktops::open_id(cx).is_some(), "the desktop stays open");
        });
        std::mem::forget(dir);
        let _ = cx.add_window_view(|_, _| gpui::Empty);
    }

    /// The login's server for [`the_logins_agent_starts_while_a_local_desktop_is_open`]:
    /// every tRPC call answered (a launch's own by name, the rest with a
    /// bare txid) and recorded as `<procedure> <body>`; anything else (the
    /// shape sync) is closed unanswered, like a server not there.
    fn login_server() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&calls);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let seen = Arc::clone(&seen);
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let (mut buf, mut chunk) = (Vec::new(), [0u8; 8192]);
                    let mut wanted = None::<usize>;
                    while let Ok(n) = stream.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if wanted.is_none() {
                            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                                let length = head
                                    .lines()
                                    .find_map(|line| line.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
                                    .unwrap_or(0);
                                wanted = Some(end + 4 + length);
                            }
                        }
                        if wanted.is_some_and(|wanted| buf.len() >= wanted) {
                            break;
                        }
                    }
                    let request = String::from_utf8_lossy(&buf).to_string();
                    let path = request.split_whitespace().nth(1).unwrap_or_default().to_string();
                    let Some(procedure) = path.strip_prefix("/api/trpc/").map(|p| p.split('?').next().unwrap_or_default().to_string()) else {
                        return;
                    };
                    let body = request.split_once("\r\n\r\n").map(|(_, body)| body.to_string()).unwrap_or_default();
                    seen.lock().unwrap().push(format!("{procedure} {body}"));
                    let data = match procedure.as_str() {
                        "sessions.brief" => r#"{"brief":"Say hello.","teamPrompt":null,"agentInstructions":null,"parentBranch":null}"#,
                        "mcpServers.resolveForLaunch" => r#"{"servers":[],"skipped":[],"warnings":[],"members":[]}"#,
                        "skills.resolveForLaunch" => r#"{"skills":[],"skipped":[]}"#,
                        "users.mintPersonalApiKey" => r#"{"key":"expu_stand_in","id":"k1"}"#,
                        _ => r#"{"txid":"1"}"#,
                    };
                    let json = format!(r#"{{"result":{{"data":{data}}}}}"#);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                        json.len()
                    );
                });
            }
        });
        (base, calls)
    }

    /// #EXP-2782: while the app shows a Local desktop, a queued session of
    /// the LOGIN starts its agent: the pass claims it on the login's server
    /// and the engine spawns the agent CLI in that session's own directory.
    /// The agent is a stand-in (the engine tests' `fake-claude.sh` behind a
    /// wrapper answering the doctor's `--version` and `auth status`): no
    /// real agent, no real credentials.
    #[cfg(unix)]
    #[gpui::test]
    fn the_logins_agent_starts_while_a_local_desktop_is_open(cx: &mut gpui::TestAppContext) {
        use std::os::unix::fs::PermissionsExt;
        use sync::protocol::{RowKey, ShapeMessage};
        cx.executor().allow_parking();
        pickup::always_room_for_test();
        let dir = crate::test_home::tempdir().unwrap();
        let data_dir = dir.path().to_path_buf();
        let (base, calls) = login_server();
        let auth = api::AuthStore::load(data_dir.clone());
        let user: api::AuthUser = serde_json::from_value(serde_json::json!({"id": "u1", "email": "u1@example.com"})).unwrap();
        let login = auth.sign_in(&base, "token", &user).unwrap();

        // The stand-in agent.
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/fixtures/claude");
        let started = data_dir.join("agent-started");
        let wrapper = data_dir.join("bin").join("claude");
        std::fs::create_dir_all(wrapper.parent().unwrap()).unwrap();
        std::fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\ncase \"$1\" in\n--version) echo '9.9.9 (Claude Code)'; exit 0;;\n\
auth) echo '{{\"loggedIn\": true, \"authMethod\": \"claude.ai\"}}'; exit 0;;\nesac\n\
pwd > '{started}.tmp' && mv '{started}.tmp' '{started}'\n\
EXP_FAKE_CLAUDE_DIR='{scenario}' exec sh '{fake}' \"$@\"\n",
                started = started.display(),
                scenario = fixtures.join("basic").display(),
                fake = fixtures.join("fake-claude.sh").display(),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        coding::Settings {
            claude_path: wrapper.to_string_lossy().into_owned(),
            repos_root: data_dir.join("repos").to_string_lossy().into_owned(),
            ..coding::Settings::default()
        }
        .save(&coding::Settings::default_path(&data_dir))
        .unwrap();
        // One claude profile: the doctor reads sign-in per profile (the
        // stand-in answers `auth status` signed in), and none = disabled.
        coding::agent_profiles::create(&data_dir, coding::CodingAgent::Claude).unwrap();

        // The login's rows: one session queued on this device. A clear
        // tree: no key holder runs here, and a sealed tree would wait for
        // one on every write (`sealing::sealer`, 20 s each).
        let db = api::account_db_path(&data_dir, &login.id);
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let device = steer::persistent_device_id(&data_dir);
        let sqlite = sync::store::ShapeStore::open(&db).unwrap();
        let put = |shape: &str, rows: Vec<serde_json::Value>| {
            let inserts: Vec<ShapeMessage> = rows
                .iter()
                .map(|row| ShapeMessage::Insert { key: RowKey::Single(row["id"].as_str().unwrap().to_string()), value: row.as_object().unwrap().clone() })
                .collect();
            sqlite.apply_batch(sync::shapes::shape_by_name(shape).unwrap(), &inserts, None).unwrap();
        };
        put("teams", vec![serde_json::json!({"id": "t1", "name": "Team", "slug": "team"})]);
        put(
            "sessions",
            vec![serde_json::json!({
                "id": "q1", "root_id": "q1", "team_id": "t1", "user_id": "u1", "device_id": device,
                "status": "queued", "cli": "claude", "title": "Stand-in", "clear_tree": true, "digest": {"messages": []}
            })],
        );
        sqlite.mark_live(&["teams", "sessions", "messages", "events", "users", "agents"]).unwrap();

        cx.update(|cx| {
            cx.set_global(crate::AuthContext { auth: auth.clone(), client: Arc::new(api::AuthClient::new()), data_dir: data_dir.clone() });
            let store = Store::open(cx, None, None);
            cx.set_global(store.clone());
            store
                .connect(
                    sync::AccountSyncConfig {
                        account_id: login.id.clone(),
                        base_url: login.instance_url.clone(),
                        db_path: db.clone(),
                        token: Arc::new(|| None),
                        shapes: None,
                    },
                    cx,
                )
                .unwrap();
            crate::steer_wiring::install_runtime_for_test(cx);
            let (launches, inbox) = flume::unbounded();
            cx.set_global(PickupHost {
                launches,
                live: Arc::new(pickup::LiveRegistry::default()),
                in_flight: HashSet::new(),
                begun: HashMap::new(),
                stalled: HashMap::new(),
                scheduled: false,
                boot_swept: true,
                reclaim_retry: false,
                hosted_messages_at: 0,
                move_events_at: 0,
                awaiting_hydrate: false,
                planning: false,
                hosted: HostedCache::default(),
                replan: false,
            });
            serve_launches(inbox, cx);
            STEPS_ON_THREADS.set(true);
            crate::local_desktops::install(data_dir.join("desktops"), cx);
            assert!(crate::local_desktops::enter_current(cx));
            assert!(queries::active_account(cx).is_some_and(|account| account.is_local()), "the app shows the Local desktop");
        });

        // Passes run until the agent process is up (the rows beside the
        // desktop land first).
        let mut cwd = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(120);
        while std::time::Instant::now() < deadline {
            cx.update(schedule);
            cx.run_until_parked();
            if let Ok(dir) = std::fs::read_to_string(&started) {
                cwd = Some(dir.trim().to_string());
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let cwd = cwd.unwrap_or_else(|| panic!("the agent never started; the login's server saw {:?}", calls.lock().unwrap()));
        // In the login's session q1: its scratch directory, its claim on
        // the login's server naming this device.
        assert!(cwd.ends_with("/scratch/q1/q1"), "{cwd}");
        assert!(std::fs::canonicalize(&cwd).unwrap().starts_with(std::fs::canonicalize(&data_dir).unwrap()), "{cwd}");
        let calls = calls.lock().unwrap().clone();
        let claim = calls.iter().find(|call| call.starts_with("sessions.claim ")).expect("claimed on the login's server");
        assert!(claim.contains(r#""sessionId":"q1""#) && claim.contains(&format!(r#""deviceId":"{device}""#)), "{claim}");
        cx.update(|cx| {
            assert!(queries::active_account(cx).is_some_and(|account| account.is_local()), "still showing the Local desktop");
            assert!(cx.global::<PickupHost>().live.contains_live("q1"), "the engine is live");
        });
        std::mem::forget(dir);
    }

    /// #EXP-2659: while a hosted launch starts its engine (`run`), the
    /// foreground runs other work: here a foreground task must run before
    /// the start can end. Inside one foreground update (the old
    /// `host_prepared`) it never would.
    #[gpui::test]
    async fn a_launch_starts_its_engine_off_the_foreground(cx: &mut gpui::TestAppContext) {
        let (go, wait) = flume::bounded::<()>(1);
        let order = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let hosted = cx.spawn({
            let order = order.clone();
            async move |mut cx| {
                in_three_hops(
                    &mut cx,
                    |cx| {
                        order.borrow_mut().push("begin");
                        let seen = order.clone();
                        cx.spawn(async move |_| {
                            seen.borrow_mut().push("foreground");
                            let _ = go.send_async(()).await;
                        })
                        .detach();
                        Ok((wait, order.clone()))
                    },
                    |wait| async move { wait.recv_async().await.is_ok() },
                    |order, started, _| {
                        order.borrow_mut().push("finish");
                        Ok(started)
                    },
                )
                .await
            }
        });
        cx.run_until_parked();
        assert_eq!(hosted.await, Ok(true));
        assert_eq!(*order.borrow(), vec!["begin", "foreground", "finish"]);
    }

    /// #EXP-1412: a claimed row nothing here runs is stranded; a row with an
    /// engine, a start in flight, between turns or on another device is not.
    #[test]
    fn a_running_row_with_nothing_behind_it_is_stranded() {
        let row = |id: &str, status: &str, busy: bool, device: &str| WorkItem {
            id: id.to_string(),
            status: Some(status.to_string()),
            busy,
            device_id: Some(device.to_string()),
            ..WorkItem::default()
        };
        let rows = vec![
            row("claimed", "running", false, "dev"),
            row("cut", "idle", true, "dev"),
            row("waiting", "idle", false, "dev"),
            row("queued", "queued", false, "dev"),
            row("ended", "ended", true, "dev"),
            row("live", "running", true, "dev"),
            row("starting", "running", false, "dev"),
            row("moved", "running", false, "other"),
        ];
        let live: HashSet<String> = HashSet::from(["live".to_string()]);
        let in_flight: HashSet<String> = HashSet::from(["starting".to_string()]);
        assert_eq!(stranded_rows("dev", &rows, &live, &in_flight), vec!["claimed".to_string(), "cut".to_string()]);
    }

    /// #EXP-2746: a phone's `local` session is never this engine's.
    #[test]
    fn a_local_session_is_never_hosted_here() {
        let row = |cli: Option<&str>| {
            serde_json::from_value::<SessionRow>(serde_json::json!({"id": "s-1", "device_id": "dev", "cli": cli})).unwrap()
        };
        assert!(hostable(&row(Some("claude"))));
        assert!(hostable(&row(None)));
        assert!(!hostable(&row(Some("local"))));
    }

    #[test]
    fn the_fingerprint_moves_with_the_row_and_its_queue() {
        let row: WorkItem = serde_json::from_value::<SessionRow>(serde_json::json!({
            "id": "s-1", "status": "queued", "updated_at": "t1",
        }))
        .unwrap()
        .into();
        let before = fingerprint(&row, None::<&WorkMessage>);
        let message = WorkMessage {
            session_id: "s-1".into(),
            ..serde_json::from_value::<MessageRow>(serde_json::json!({
                "id": "m-1", "conversation_id": "c-1", "root_id": "s-1", "author_kind": "user",
            }))
            .unwrap()
            .into()
        };
        assert_ne!(before, fingerprint(&row, &[message]));
        let mut later = row.clone();
        later.updated_at = Some("t2".into());
        assert_ne!(before, fingerprint(&later, None::<&WorkMessage>));
    }

    /// EXP-1329: another session's message plans a Resume too, so it moves
    /// the fingerprint a stalled Resume waits on — a consumed one does not.
    #[test]
    fn the_fingerprint_moves_with_another_sessions_pending_input() {
        let row: WorkItem = serde_json::from_value::<SessionRow>(serde_json::json!({
            "id": "s-1", "status": "idle", "updated_at": "t1",
        }))
        .unwrap()
        .into();
        let before = fingerprint(&row, None::<&WorkMessage>);
        let from_agent = WorkMessage {
            session_id: "s-1".into(),
            ..serde_json::from_value::<MessageRow>(serde_json::json!({
                "id": "m-2", "conversation_id": "c-1", "root_id": "s-1", "author_kind": "agent",
                "author_session_id": "s-9",
            }))
            .unwrap()
            .into()
        };
        assert_ne!(before, fingerprint(&row, &[from_agent.clone()]));
        let consumed = WorkMessage { consumed_at: Some("t2".into()), ..from_agent };
        assert_eq!(before, fingerprint(&row, &[consumed]));
    }
}
