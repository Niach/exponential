//! EXP-746 — everything around the ACP connection that used to be duplicated
//! by hand in `ui::steer_wiring` and `cli::session_host`.
//!
//! On the ACP path the ENGINE owns the publisher (D14): the host registers a
//! kill feed and then only hears back through
//! [`EngineHost::on_exit`](crate::EngineHost::on_exit). What lives here:
//!
//! - EXP-1292: the Conversation outbox ([`crate::outbox`]) — the ordered
//!   `sessions.reply` worker and the `sessions.consume` worker;
//! - `steer::publish` with `PublisherHooks { kill → Shutdown("killed"),
//!   answers: AnswerLink, text_sink → Prompt/Steer, attachments:
//!   `steer::image_localizer` (EXP-511 image embeds), commands: CommandLink,
//!   config: ConfigLink }`;
//! - `DiffSnapshots::next_diff` every `steer::DIFF_INTERVAL` (the wire `diff`
//!   stays the debounced WHOLE-worktree patch on both transports; per-edit ACP
//!   diffs are local-only);
//! - `NeedsInputForwarder` (EXP-214) and its `agent_busy` twin (EXP-848),
//!   plus the blocked/title/status forwarders — every one of them writes
//!   `sessions.report` (EXP-1292; no heartbeat; NEW-8: no caption);
//! - the FEED-25 stall watchdog ([`crate::stall`]): a live turn silent for
//!   `STALL_AFTER` gets `Cancel`, one that ignores it for `STALL_KILL_GRACE`
//!   gets `Shutdown` with a `Failed` reason;
//! - the kill feed, where `AfterTurn` waits `steer::STOP_GRACE` on the
//!   `TurnSignal` before ending;
//! - the D8 `runs.json` upsert of `acp_session_id`/`agent_native_session_id`
//!   once `session/new` answers (prepare wrote `transport` already);
//! - the end sequence, in EXACTLY this order (D14, EXP-283): drop the
//!   [`KillFeed`](crate::KillFeed) (which unwatches) →
//!   `publisher.shutdown(Some(outcome))` → flush the outbox (the last turn's
//!   reply lands BEFORE the row ends) → the row's last status: a chat
//!   session `coding::end_session(&trpc, &sid)` (observer-based, so the
//!   CLI's `registry::end_outcome_resolves` still applies), an agent root
//!   or a [`SUSPEND_OUTCOME`] exit `report{status: idle, busy: false}`
//!   (EXP-1292: agents never end) →
//!   `host.on_exit(EngineExit { .., end })`.
//!
//! The tickers (diff + needs-input) run on the runtime's blocking pool
//! (#PERF-12: no thread of their own), never inside the ACP dispatch loop:
//! `worktree_diff` shells out to git, and a
//! handler that blocks the loop for the length of a `git diff` is exactly the
//! hazard §1.3 of the plan forbids.
//!
//! EXP-1426 part 4d: the host and the session moved into the agent runtime;
//! [`RunLifecycle`] is Exponential's [`RunBackend`] there — the core engine
//! attaches it, reports through it and runs its end sequence.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use eagent::engine::host::RunBackend;

use crate::host::{EngineCommand, EngineExit, EngineHost, KillFeed, KillReason, SessionCtx};
use crate::local::EnginePhase;
use crate::mapper::Reply;
use runner_core::work::{WorkError, WorkSink};
use runner_core::RunSink;
use crate::session::EngineError;
use steer::SessionBlockedReport as _;

/// EXP-1426 part 4d: Exponential's [`RunBackend`] — the run's tRPC client and
/// steer runtime, the host told about the exit, the Conversation outbox, the
/// attachment hook the publisher shares with the seed prompt, and the
/// side-car machinery once attached.
pub(crate) struct RunLifecycle {
    /// The clone refresher's token mint (the run's repository credentials).
    trpc: Arc<api::TrpcClient>,
    /// #EXP-2750: every write about the run's session (reports, replies,
    /// consumes): the backend's sink.
    work: Arc<dyn WorkSink>,
    runtime: Arc<steer::SteerRuntime>,
    host: Arc<dyn EngineHost>,
    /// The host's kill source, until [`RunBackend::attach`] takes it.
    kill: Mutex<Option<KillFeed>>,
    /// EXP-1292: the Conversation writers (replies + consumes). Set by
    /// `start_with` (a test's recording outbox) or on attach; absent on a
    /// replay.
    outbox: OnceLock<crate::outbox::Outbox>,
    /// NEW-17: the run's death as the end sequence judged it
    /// ([`lost_reason`]); set = the `lost` report is the ONLY write of that
    /// death (the tickers' teardown writes nothing).
    lost: Arc<OnceLock<api::session_device::LostReason>>,
    /// EXP-825: the session's ONE image hook and restore map, shared by the
    /// seed prompt's localizer ([`crate::host::SteerLocalizer`]) and the
    /// publisher. `None` on a replay.
    attachments: Option<steer::AttachmentHook>,
    embeds: steer::ImageEmbeds,
    /// VAPP-33: who may steer the run over eNet. `None` on a replay.
    audience: Option<coding::SteerAudience>,
    attached: Mutex<Option<Attached>>,
    /// #EXP-1514: the device's computer use as this run tells it.
    computer: Arc<dyn RunComputer>,
    /// #EXP-1514: the run drives an agent space of its session's own
    /// (`coding::AcpLaunch::computer_space`).
    space_run: bool,
    /// #EXP-1514 (D 10): a turn of this run is open as ePilot heard it.
    turn_open: Mutex<bool>,
    /// #EXP-2058: starts the engine thread; `None` = a plain OS thread.
    thread: Option<EngineThread>,
}

/// #EXP-2058: how a run's engine thread starts (`EngineParts::thread`): a
/// test's refuses, the way the OS does when it is out of threads.
pub type EngineThread =
    Arc<dyn Fn(std::thread::Builder, Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> + Send + Sync>;

/// #EXP-1514: what a run's lifecycle tells the device's computer use
/// (ePilot, `coding::computer`); a test's recorder in its place
/// (`EngineParts::computer`).
pub trait RunComputer: Send + Sync {
    /// The run's computer-use token dies ([`coding::computer::revoke`]).
    fn revoke(&self, session_id: &str);
    /// The session's agent space closes ([`coding::computer::close_space`]).
    fn close_space(&self, session_id: &str);
    /// A turn of the run started ([`coding::computer::turn_started`]).
    fn turn_started(&self, session_id: &str);
    /// The turn ended ([`coding::computer::turn_ended`]).
    fn turn_ended(&self, session_id: &str);
    /// #EDE-69: the person stopped it ([`coding::computer::stop`]).
    fn turn_cancelled(&self, session_id: &str);
}

/// The device's own computer use.
pub struct Epilot;

impl RunComputer for Epilot {
    fn revoke(&self, session_id: &str) {
        coding::computer::revoke(session_id);
    }

    fn close_space(&self, session_id: &str) {
        coding::computer::close_space(session_id);
    }

    fn turn_started(&self, session_id: &str) {
        coding::computer::turn_started(session_id);
    }

    fn turn_ended(&self, session_id: &str) {
        coding::computer::turn_ended(session_id);
    }

    fn turn_cancelled(&self, session_id: &str) {
        coding::computer::stop(session_id);
    }
}

/// What [`RunLifecycle::start`] needs before the context exists.
pub(crate) struct LifecycleSpec {
    pub(crate) trpc: Arc<api::TrpcClient>,
    pub(crate) work: Arc<dyn WorkSink>,
    pub(crate) runtime: Arc<steer::SteerRuntime>,
    pub(crate) host: Arc<dyn EngineHost>,
    pub(crate) kill: KillFeed,
    pub(crate) session_id: String,
    pub(crate) conversation: Option<Arc<dyn crate::outbox::ConversationApi>>,
    pub(crate) attachments: Option<steer::AttachmentHook>,
    pub(crate) embeds: steer::ImageEmbeds,
    pub(crate) audience: Option<coding::SteerAudience>,
    /// `None` = [`Epilot`].
    pub(crate) computer: Option<Arc<dyn RunComputer>>,
    pub(crate) space_run: bool,
    /// `None` = a plain OS thread.
    pub(crate) thread: Option<EngineThread>,
}

impl RunLifecycle {
    pub(crate) fn new(spec: LifecycleSpec) -> RunLifecycle {
        let outbox = OnceLock::new();
        // EXP-1292: set before the lifecycle attaches, which then keeps it.
        if let Some(conversation) = spec.conversation {
            let _ = outbox.set(crate::outbox::Outbox::spawn(spec.runtime.handle(), conversation, &spec.session_id));
        }
        RunLifecycle {
            trpc: spec.trpc,
            work: spec.work,
            runtime: spec.runtime,
            host: spec.host,
            kill: Mutex::new(Some(spec.kill)),
            outbox,
            lost: Arc::new(OnceLock::new()),
            attachments: spec.attachments,
            embeds: spec.embeds,
            audience: spec.audience,
            attached: Mutex::new(None),
            computer: spec.computer.unwrap_or_else(|| Arc::new(Epilot)),
            space_run: spec.space_run,
            turn_open: Mutex::new(false),
            thread: spec.thread,
        }
    }

    /// #EXP-1514 (D 10): the turn signal's edge as ePilot hears it, once
    /// per turn each way: every turn of a space run starts busy (whoever
    /// opened it), and every turn's end is told. A person run's start stays
    /// [`RunBackend::turn_started`]'s (the Esc answer is the person's alone,
    /// EXP-1896). Under the lock, so a start and an end never cross.
    fn turn_edge(&self, session_id: &str, running: bool) {
        let mut open = self.turn_open.lock().unwrap_or_else(|p| p.into_inner());
        if *open == running {
            return;
        }
        *open = running;
        coding::sealed_files::note_turn(session_id, running);
        if !running {
            self.computer.turn_ended(session_id);
            // Part of #EXP-2584: the turn's memory changes go up.
            coding::memory_sync::turn_ended(&(Arc::clone(&self.work) as Arc<dyn RunSink>), session_id);
        } else if self.space_run {
            self.computer.turn_started(session_id);
        }
    }

    /// EXP-1292: the question/plan cards this run posted that are still open.
    pub(crate) fn open_cards(&self) -> HashMap<String, String> {
        self.outbox
            .get()
            .map(crate::outbox::Outbox::open_cards)
            .unwrap_or_default()
    }
}

impl RunBackend for RunLifecycle {
    fn attach(
        &self,
        ctx: &Arc<SessionCtx>,
        commands: &flume::Sender<EngineCommand>,
    ) -> Result<(), EngineError> {
        let kill = self
            .kill
            .lock()
            .ok()
            .and_then(|mut kill| kill.take())
            .unwrap_or_else(KillFeed::inert);
        let attached = Attached::attach(self, Arc::clone(ctx), kill, commands.clone())?;
        if let Ok(mut slot) = self.attached.lock() {
            *slot = Some(attached);
        }
        Ok(())
    }

    fn spawn_thread(
        &self,
        builder: std::thread::Builder,
        body: Box<dyn FnOnce() + Send + 'static>,
    ) -> std::io::Result<()> {
        match &self.thread {
            Some(spawn) => spawn(builder, body),
            None => builder.spawn(body).map(drop),
        }
    }

    /// #EXP-2058: the engine thread never started, so [`Self::end`] never
    /// runs: the side-car stops here.
    fn detach(&self, ctx: &SessionCtx) {
        let attached = self.attached.lock().ok().and_then(|mut slot| slot.take());
        if let Some(attached) = attached {
            attached.detach(ctx, self);
        }
    }

    fn end(
        &self,
        ctx: &SessionCtx,
        outcome: &str,
        child: Option<terminal::pty::ChildExit>,
        error: Option<String>,
    ) {
        let attached = self.attached.lock().ok().and_then(|mut slot| slot.take());
        if let Some(attached) = attached {
            attached.end(ctx, self, outcome, child, error);
        }
        // Part of #EXP-2584: a last memory sync, and the run stops syncing.
        coding::memory_sync::run_ended(&(Arc::clone(&self.work) as Arc<dyn RunSink>), &ctx.session_id);
    }

    fn record_session_ids(&self, ctx: &SessionCtx) {
        record_session_ids(ctx);
    }

    fn record_context_base(&self, ctx: &SessionCtx, tokens: u64, model: &str) {
        record_context_base(ctx, tokens, model);
    }

    fn wall_resume(&self, ctx: &SessionCtx, resets_at: Option<i64>) {
        coding::wall_resume::set(&ctx.data_dir, &ctx.session_id, resets_at);
    }

    /// EXP-784: the launcher's resume record carries the previous run's
    /// native id as `claude_session_id` (its EXP-443 pin, chained through
    /// `agent_native_session_id`) and the engine upserts
    /// `agent_native_session_id` once the adapter reports; either names the
    /// conversation to reopen.
    fn recorded_native_session_id(&self, ctx: &SessionCtx) -> Option<String> {
        let record = coding::run_registry::get(&ctx.data_dir, &ctx.session_id)?;
        record.agent_native_session_id.or(record.claude_session_id)
    }

    fn post_replies(&self, replies: Vec<Reply>) {
        if let Some(outbox) = self.outbox.get() {
            outbox.post(replies);
        }
    }

    fn post_subagents(&self, rows: Vec<api::session_device::SubagentRow>) {
        if let Some(outbox) = self.outbox.get() {
            outbox.post_subagents(rows);
        }
    }

    fn resolve_question(&self, question_id: &str) {
        if let Some(outbox) = self.outbox.get() {
            outbox.resolve_question(question_id);
        }
    }

    fn consume(&self, message_ids: Vec<String>) {
        if let Some(outbox) = self.outbox.get() {
            outbox.consume(message_ids);
        }
    }

    fn open_cards(&self) -> HashMap<String, String> {
        RunLifecycle::open_cards(self)
    }

    fn fresh_context_kept(&self, message_id: &str) {
        coding::pickup::write_back_card(
            Arc::clone(&self.work),
            crate::host::fresh_context_downgrade(message_id),
        );
    }

    /// EXP-1273: the person's message answers an Esc. A space run has no
    /// Esc: its every turn is told on the edge ([`Self::turn`]).
    fn turn_started(&self, session_id: &str) {
        if !self.space_run {
            self.computer.turn_started(session_id);
        }
    }

    fn turn_cancelled(&self, session_id: &str) {
        self.computer.turn_cancelled(session_id);
    }

    fn turn(&self, session_id: &str, running: bool) {
        self.turn_edge(session_id, running);
    }

    /// #EXP-2069: the turn's failed Express blocks, one `[view]` line each
    /// (`chat-express.json` `failureNoteCases`), for the agent's next input.
    fn turn_note(&self, texts: &[String]) -> Option<String> {
        turn_note(texts)
    }
}

/// #EXP-2069: [`RunBackend::turn_note`] over the SDK
/// (`coding::express_blocks::failure_note`), the one call every host of the
/// engine (the IDE, the daemon) makes at a turn's end.
pub fn turn_note(texts: &[String]) -> Option<String> {
    coding::express_blocks::failure_note(texts)
}

/// The run's side-car machinery, alive for exactly as long as the connection.
struct Attached {
    publisher: Option<steer::PublisherHandle>,
    /// Dropped FIRST in the end sequence: dropping unwatches (EXP-283).
    kill: Option<KillFeed>,
    /// Clears the ticker task and the publisher's activity path.
    active: Arc<AtomicBool>,
    /// NEW-17: fires when the ticker task finished its teardown, so a
    /// `lost` report lands AFTER every ticker write (the server clears the
    /// interruption on the next ordinary report).
    ticker_exit: Option<flume::Receiver<()>>,
    /// EXP-447 parity: the launch-time installation token dies after an hour,
    /// so a session outliving it would strand the agent's `git push`.
    _refresher: Option<coding::RefresherHold>,
}

impl Attached {
    /// Bring up the outbox, the publisher and the tickers, and start
    /// pumping the kill feed into `commands`.
    fn attach(
        life: &RunLifecycle,
        ctx: Arc<SessionCtx>,
        kill: KillFeed,
        commands: flume::Sender<EngineCommand>,
    ) -> Result<Attached, EngineError> {
        let active = Arc::new(AtomicBool::new(true));
        // A replay owns no row: no outbox, no publisher, no kill watch,
        // no diffs (`open_transcript`).
        if ctx.replay {
            return Ok(Attached {
                publisher: None,
                kill: None,
                active,
                ticker_exit: None,
                _refresher: None,
            });
        }

        // EXP-1292: the Conversation writers come up FIRST — the seed turn's
        // consume and its first card must have somewhere to go. A test's
        // recording outbox (`EngineParts::conversation`) is already set.
        if life.outbox.get().is_none() {
            let _ = life.outbox.set(crate::outbox::Outbox::spawn(
                life.runtime.handle(),
                Arc::new(crate::outbox::SinkConversation(Arc::clone(&life.work))) as Arc<dyn crate::outbox::ConversationApi>,
                &ctx.session_id,
            ));
        }

        let publisher = ctx
            .publish
            .then(|| attach_publisher(life, &ctx, &commands, Arc::clone(&active)));
        if let Some(publisher) = &publisher {
            // The sink may already be set (a test's recording sink): the
            // publisher then still runs, but nothing double-publishes.
            let _ = ctx
                .sink
                .set(Arc::new(publisher.activity_sender()) as Arc<dyn crate::sink::EventSink>);
        }

        spawn_kill_pump(life.runtime.handle(), &ctx, kill.rx.clone(), commands.clone(), Arc::clone(&active));
        // EXP-1273: the person's Esc during computer use aborts the turn the
        // way their Stop does.
        coding::computer::on_abort(&ctx.session_id, {
            let commands = commands.clone();
            Arc::new(move || {
                let _ = commands.send(EngineCommand::Cancel);
            })
        });
        let ticker_exit = spawn_tickers(
            life.runtime.handle(),
            &ctx,
            Arc::clone(&life.work),
            Arc::clone(&life.lost),
            Arc::clone(&active),
            commands,
        );

        let refresher = ctx.run.repository_id.as_deref().map(|repository_id| {
            coding::clone_refreshers().retain(Arc::clone(&life.trpc), repository_id, &ctx.run.clone)
        });

        Ok(Attached {
            publisher,
            kill: Some(kill),
            active,
            ticker_exit: Some(ticker_exit),
            _refresher: refresher,
        })
    }

    /// #EXP-2058: stop the side-car of a run that never got its engine
    /// thread, in the end sequence's order minus everything a connection
    /// leaves behind: no row write, no run record, no phases, no exit (the
    /// start's caller holds the error and no session).
    fn detach(mut self, ctx: &SessionCtx, life: &RunLifecycle) {
        // The kill watch first (dropping unwatches, EXP-283).
        drop(self.kill.take());
        // The Esc hook `attach` registered goes with the run's token.
        life.computer.revoke(&ctx.session_id);
        if let Some(publisher) = &self.publisher {
            publisher.shutdown(Some(DETACHED_OUTCOME.to_string()));
        }
        // The kill pump and the tickers stop.
        self.active.store(false, Ordering::SeqCst);
        // Nothing was ever queued: the writers just stop.
        if let Some(outbox) = life.outbox.get() {
            outbox.close(crate::outbox::FLUSH_GRACE);
        }
    }

    /// The D14 end sequence. Consumes the side-car so the order cannot be
    /// re-entered.
    fn end(
        mut self,
        ctx: &SessionCtx,
        life: &RunLifecycle,
        outcome: &str,
        child: Option<terminal::pty::ChildExit>,
        error: Option<String>,
    ) {
        // 1. Stop our OWN kill watch before the end flip becomes visible, or
        //    we read our own end as a remote kill (EXP-283). Dropping the
        //    feed calls `unwatch`.
        drop(self.kill.take());
        // #EXP-1910: power goes FIRST, the reports after. All three revokes
        // are local; behind the outbox flush and the row write (up to 35 s
        // on a bad network) a code-mode script and the input hold outlived
        // the dead agent.
        // #EXP-1514 (D 10): a turn still open ends with the run, a lost
        // one's too (the turn signal never closed it).
        life.turn_edge(&ctx.session_id, false);
        // EXP-1196: the run's computer-use token dies with it.
        life.computer.revoke(&ctx.session_id);
        // #EXP-1514 (row 14): and a session that ENDED, was deleted or
        // left this device takes its agent space with it, here, before any
        // report: an idle release, a suspend or a lost run keep it.
        if closes_space(ctx.replay, ctx.persistent, outcome) {
            life.computer.close_space(&ctx.session_id);
        }
        // EXP-1236: so does its code-mode grant (a script still running ends).
        coding::codemode::revoke(&ctx.session_id);
        // NEW-58: and its screen-memory grant (the voice conversation's).
        coding::screen::revoke(&ctx.session_id);
        // #NEW-148: and its team-hub token and mounts; a KILLED session
        // (ended, deleted) also cancels its third-party MCP tasks (a release
        // or a lost run keeps them: its next run polls them again).
        coding::team_hub::run_ended(&ctx.session_id, !ctx.replay && outcome == coding::pickup::KILL_OUTCOME);
        // 2. `bye {outcome}` and stop reconnecting.
        if let Some(publisher) = &self.publisher {
            publisher.shutdown(Some(outcome.to_string()));
        }
        // NEW-17: judged BEFORE the tickers stop — a lost run's teardown
        // writes nothing (the `lost` report is the death's only write).
        let lost = (!ctx.replay && outcome != RELEASED_OUTCOME)
            .then(|| run_lost(ctx, outcome))
            .flatten();
        if let Some(lost) = lost {
            let _ = life.lost.set(lost);
        }
        // #EXP-2979: asked now, the journal is read for the last minute only
        // and the reports below can take most of that.
        let out_of_memory =
            may_be_memory(lost, child.as_ref()) && eagent::run_scope::memory_killed(&ctx.session_id);
        // 3. Nothing else may publish from here on (the tickers stop).
        self.active.store(false, Ordering::SeqCst);
        if lost.is_some() {
            if let Some(exit) = self.ticker_exit.take() {
                let _ = exit.recv_timeout(TICKER_EXIT_WAIT);
            }
        }
        // 4. EXP-1292: the Conversation catches up first — the last turn's
        //    reply and the consumed messages land before the row's status
        //    says the agent is gone. Bounded: a dead server never holds the
        //    end hostage.
        if let Some(outbox) = life.outbox.get() {
            outbox.close(crate::outbox::FLUSH_GRACE);
            // Handed messages whose consume never landed are parked on the
            // run record: the next wake consumes them instead of handing
            // the agent the same words twice (`coding::pickup`).
            let owed = outbox.unconsumed();
            if !owed.is_empty() && !ctx.replay {
                coding::run_registry::update(&ctx.data_dir, &ctx.session_id, |record| {
                    let mut ids = record.pending_consumes();
                    ids.extend(owed.iter().filter(|id| !ids.contains(id)).cloned().collect::<Vec<_>>());
                    record.set_pending_consumes(&ids);
                    true
                });
            }
        }
        // EXP-1252: a RELEASED run writes nothing to the row (it names
        // another device now, or is about to).
        let released = outcome == RELEASED_OUTCOME;
        // 5. The row's last status. A chat session ends, through the
        //    observer-based path, so the CLI's `registry::end_outcome_resolves`
        //    applies; an agent root idles (agents never end — the next
        //    message or trigger firing wakes the SAME row).
        // EXP-1669: a run that ended before its first turn (the CLI died on
        // its handshake, or never answered it) FAILED to start: said in the
        // conversation and flagged `Couldn't start`, never ended silently.
        let failed_start = !released
            && failed_start(
                ctx.expects_first_turn(),
                outcome,
                ctx.outcome.lock().map(|slot| slot.is_some()).unwrap_or(true),
                ctx.turns_started.load(Ordering::SeqCst),
            );
        // #EXP-2979: before the `lost` report, which only says "restarted".
        if out_of_memory {
            log::warn!("engine: session {} was killed: out of memory", ctx.session_id);
            if let Err(err) = coding::pickup::device_notice(&*life.work, &ctx.session_id, OUT_OF_MEMORY) {
                log::warn!("engine: the memory kill of {} not said: {err}", ctx.session_id);
            }
        }
        // #EXP-2058: `row_ended` = the last write's reply says the row
        // reads ended (a child's end; never a root chat's, a lost run's or
        // a failed start's, which the server keeps).
        let mut row_ended = false;
        let end = (!ctx.replay).then(|| {
            if released {
                Ok(())
            } else if failed_start {
                report_failed_start(ctx, &*life.work, &failed_start_reason(error.as_deref(), outcome))
            } else {
                finish_row(ctx, &*life.work, outcome, lost).map(|reply| row_ended = reply.ended)
            }
        });
        // #EXP-2058: an end this device reported and the server confirmed
        // closes the session's agent space now, like a server-decided one
        // above; unconfirmed, it stays the sweep's.
        if row_ended && !closes_space(ctx.replay, ctx.persistent, outcome) {
            life.computer.close_space(&ctx.session_id);
        }
        // 6. EXP-758: this run's child (if it had one) is gone with the
        //    connection, so the record must stop naming it: a pid left here
        //    would make the next start's reaper sweep hunt a dead process,
        //    and a RECYCLED pid is one it could signal by mistake.
        if !ctx.replay {
            upsert_run_record(
                &ctx.data_dir,
                &ctx.session_id,
                &crate::host::SessionIds::default(),
                RunPids::default(),
            );
        }
        // 7. The phases, in the order a view must read them (EXP-758): the
        //    reason first, the end last.
        for phase in end_phases(error.as_deref()) {
            ctx.phase(phase);
        }

        let exit = EngineExit {
            session_id: ctx.session_id.clone(),
            outcome: outcome.to_string(),
            child,
            error,
            end,
        };
        // #EXP-1868: a session that ENDED takes what it started with it
        // (its scopes: vite, gradle/kotlin daemons, emulators; the compose
        // stacks of its worktree). An idle, suspended or released run keeps
        // everything (`ends_row`), as does a replay, and (#EXP-1909) every
        // end the server did not decide or (#EXP-2058) confirm.
        if tears_down(ctx.replay, ctx.persistent, outcome, row_ended) {
            coding::session_teardown::end_session_processes_soon(
                ctx.data_dir.clone(),
                ctx.session_id.clone(),
                Some(ctx.run.worktree.clone()).filter(|worktree| !worktree.as_os_str().is_empty()),
            );
        }
        ctx.exit.finish(&exit);
        // The host gets the full exit; `wait()` rebuilds it from the summary.
        life.host.on_exit(exit);
    }
}

/// #EXP-2058: the publisher's `bye` for a run that never got its engine
/// thread.
const DETACHED_OUTCOME: &str = "ended";

/// EXP-1292: the outcome of a shutdown that stops the PROCESS but not the
/// session — the host re-spawns the same row right after (the EXP-849/1005
/// account switch). The row goes `idle` like an agent root's, never `ended`
/// (an ended root takes its whole tree with it), and no WIP is saved.
pub const SUSPEND_OUTCOME: &str = "suspended";

/// EXP-1252: the outcome of a shutdown whose row names ANOTHER device now
/// (an agent moved in Settings): the host kills its engine. Like
/// [`SUSPEND_OUTCOME`] the workspace stays (the stale-worktree and scratch
/// sweeps reclaim it) and no WIP is saved, but the end sequence writes
/// NOTHING to the row — not its status: the row belongs
/// to the other device.
pub const RELEASED_OUTCOME: &str = coding::pickup::RELEASED_OUTCOME;

/// EXP-1252: an exit whose workspace the host must KEEP (a suspend for an
/// immediate re-spawn, a release to another device) — never purged nor
/// reclaimed on the way out.
pub fn keeps_workspace(outcome: &str) -> bool {
    outcome == SUSPEND_OUTCOME || outcome == RELEASED_OUTCOME
}

/// EXP-1292: the row's last status write at the end of a run. NEW-17: a run
/// whose process went away unasked, or a host stopping under a live turn,
/// says so (`lost`) — never a silent end or idle.
/// EXP-905 / EXP-1458: the agent's conversation name as a report: SEALED
/// to the session's tree (`sealedTitle`, no plaintext `title`); #EDE-97:
/// the plaintext `title` only for a clear tree, and `None` (no report, the
/// neutral title stays) when it cannot be sealed. BLOCKING (a first seal
/// may create the tree key): the ticker's blocking job calls it.
pub(crate) fn title_report(session_id: &str, title: &str) -> Option<api::session_device::SessionReport> {
    match coding::sealing::seal_body_for_session(session_id, title) {
        Ok(sealed) if sealed.starts_with(coding::sealing::SEALED_BODY_PREFIX) => {
            Some(api::session_device::SessionReport { sealed_title: Some(sealed), ..Default::default() })
        }
        Ok(plain) => Some(api::session_device::SessionReport { title: Some(plain), ..Default::default() }),
        Err(err) => {
            log::warn!("engine: title of {session_id} not reported: it could not be encrypted ({err})");
            None
        }
    }
}

fn finish_row(
    ctx: &SessionCtx,
    work: &dyn WorkSink,
    outcome: &str,
    lost: Option<runner_core::work::LostReason>,
) -> Result<runner_core::work::ReportReply, WorkError> {
    // A turn the agent never closed (the slot stays open on a death).
    let mid_turn = ctx.busy_at_shutdown.load(Ordering::SeqCst) || !ctx.turn_signal.is_idle();
    if !ends_row(ctx.persistent, outcome) {
        let report = api::session_device::SessionReport {
            lost,
            mid_turn: lost.map(|_| mid_turn),
            ..agent_idle_report()
        };
        return work.report_reply(&ctx.session_id, &report);
    }
    match lost {
        Some(lost) => coding::end_session_lost(work, &ctx.session_id, lost, mid_turn),
        None => coding::end_session_because(work, &ctx.session_id, end_reason(ctx)),
    }
}

/// #FEED-253: why THIS device ends the run, said in its end report (the
/// parent reads it instead of "Ended without a summary.").
pub(crate) fn end_reason(ctx: &SessionCtx) -> Option<api::session_device::EndReason> {
    ctx.stalled.load(Ordering::SeqCst).then_some(api::session_device::EndReason::Stalled)
}

/// EXP-1669: did this run fail to START? It expected a first turn
/// (`expects_turn`: a seed prompt, not a replay), none ever opened, and
/// nobody asked it to stop (a person's Stop, a kill, a suspend before the
/// first turn are ends, not failures).
pub(crate) fn failed_start(expects_turn: bool, outcome: &str, asked: bool, turns_started: u64) -> bool {
    expects_turn && turns_started == 0 && !asked && outcome != SUSPEND_OUTCOME && outcome != RELEASED_OUTCOME
}

/// EXP-1669: what a failed start says: the transport's error (a handshake
/// that failed or timed out), else how the agent went away.
pub(crate) fn failed_start_reason(error: Option<&str>, outcome: &str) -> String {
    if let Some(error) = error.map(str::trim).filter(|error| !error.is_empty()) {
        return error.to_string();
    }
    match outcome.strip_prefix("exit:") {
        Some(code) => format!("the agent exited (code {code}) before its first turn"),
        None => "the agent exited before its first turn".to_string(),
    }
}

/// EXP-1669: the failed start's writes, the shape every other failed start
/// takes (`coding::pickup::start_failed_report`, EXP-1374/EXP-1536): the
/// reason as the session's reply (it reaches the parent through the bus),
/// then idle + blocked `start_failed`, so the row reads `Couldn't start`
/// under Needs you and the next message starts it again. The reply goes
/// out directly: the outbox is already closed.
fn report_failed_start(ctx: &SessionCtx, work: &dyn WorkSink, reason: &str) -> Result<(), WorkError> {
    log::warn!("engine: session {} failed to start: {reason}", ctx.session_id);
    let mut text = coding::pickup::start_failure(reason);
    // #EXP-2335: a start the device's memory failed waits for room and goes
    // again by itself (`coding::memory_wait`); the reply says so, and it
    // reaches the parent (or the owner's Needs you) like every failed start.
    if let Some(text_more) = memory_wait_note(&ctx.data_dir, &ctx.session_id, reason) {
        text.push_str(&text_more);
    }
    // #EDE-97: never in clear: an unsealable reason stays in the log.
    // #FEED-297: with a copy for every listening tree (the Assistant that
    // started it reads the reason, not "A private chat replied.").
    if let Err(err) = coding::pickup::device_reply(work, &ctx.session_id, &text) {
        log::warn!("engine: failed start of {} not replied: {err}", ctx.session_id);
    }
    let report = coding::pickup::start_failed_report(None, &coding::agent_accounts::now_iso());
    work.report(&ctx.session_id, &report)
}

/// #EXP-2335: a failed start whose reason is the device's memory, of a
/// session with a run record here (the continuation resumes from it), is
/// noted as waiting for memory; the line the failure reply gains.
pub(crate) fn memory_wait_note(data_dir: &std::path::Path, session_id: &str, reason: &str) -> Option<String> {
    let cgroup = coding::memory_wait::memory_cgroup(reason)?;
    coding::run_registry::get(data_dir, session_id)?;
    coding::memory_wait::set(data_dir, session_id, &cgroup);
    Some(format!(" It starts again by itself once {cgroup} has memory to spare."))
}

/// NEW-17: how long the end sequence waits for the ticker task's
/// teardown before a `lost` report (bounded: a dead server never holds it).
const TICKER_EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// NEW-17: [`lost_reason`] for this run's end.
fn run_lost(ctx: &SessionCtx, outcome: &str) -> Option<api::session_device::LostReason> {
    let asked = ctx.outcome.lock().map(|slot| slot.is_some()).unwrap_or(true);
    lost_reason(
        outcome,
        asked,
        ctx.turns_started.load(Ordering::SeqCst) > 0,
        ctx.busy_at_shutdown.load(Ordering::SeqCst),
    )
}

/// NEW-17: why a run's process went away without the agent finishing, if
/// it did. `asked` = the host shut the run down (a Stop, a kill, a release,
/// a suspend, the stall watchdog, an aside's end); `started` = a turn ever
/// opened (a launch that never got one is a failed start, which ends);
/// `busy_at_shutdown` = a turn (or background task) was live when the host
/// asked. A suspend is the host stopping (a daemon restart, an app quit;
/// an account switch only ever suspends an IDLE run): lost only mid-turn.
/// Anything else asked is a real end; an UNASKED exit (a signal, the OOM
/// killer, a crash: the child simply went away) is lost.
pub(crate) fn lost_reason(
    outcome: &str,
    asked: bool,
    started: bool,
    busy_at_shutdown: bool,
) -> Option<api::session_device::LostReason> {
    use api::session_device::LostReason;
    if outcome == SUSPEND_OUTCOME {
        return busy_at_shutdown.then_some(LostReason::DaemonRestart);
    }
    (!asked && started).then_some(LostReason::ProcessLost)
}

/// #EXP-2979: what a run that memory killed says in its chat.
const OUT_OF_MEMORY: &str = "Stopped: this device ran out of memory for its agents.";

/// Whether to ask the journal about a run's end: it went away unasked, by
/// SIGKILL (both killers' signal; the run's process is the agent itself).
fn may_be_memory(lost: Option<api::session_device::LostReason>, child: Option<&terminal::pty::ChildExit>) -> bool {
    lost == Some(api::session_device::LostReason::ProcessLost)
        && child.is_some_and(|exit| exit.signal.as_deref() == Some("9"))
}

/// EXP-1675: is this run's turn being cut by its host's suspend (an app
/// quit, a daemon restart)? The suspend's cancel settles the turn BEFORE the
/// end sequence judges the run lost, so the ticker would read that as a
/// normal turn end and write `busy: false` + `idle`. A quit that exits before
/// the `lost` report lands then leaves a row reading plain idle with no
/// interruption, which nobody continues and nobody hears about. Held back,
/// the row stays busy: the `lost` report, the next process's re-claim or the
/// watchdog's offline rule each still sees a cut run.
fn suspend_cut_turn(ctx: &SessionCtx) -> bool {
    let outcome = ctx.outcome.lock().map(|slot| *slot).unwrap_or(None);
    suspend_cuts_turn(outcome, ctx.busy_at_shutdown.load(Ordering::SeqCst))
}

/// [`suspend_cut_turn`]'s rule. Pure.
pub(crate) fn suspend_cuts_turn(outcome: Option<&str>, busy_at_shutdown: bool) -> bool {
    busy_at_shutdown && outcome == Some(SUSPEND_OUTCOME)
}

/// Does this exit END the row? A chat session's does, unless the host
/// only suspended it; a PERSISTENT session's (`domain::session_kind`, an
/// agent root) never does.
fn ends_row(persistent: bool, outcome: &str) -> bool {
    !persistent && outcome != SUSPEND_OUTCOME
}

/// #EXP-1868: does this exit tear the session's processes down? Only an END:
/// never an agent root's idle, a suspend, a release to another device or a
/// transcript replay.
/// #EXP-1909: and only an end the SERVER decided (`killed`: the row read
/// ended before the kill reached this run). An end this device reports (the
/// CLI went away, a failed start, the stall watchdog) is the server's to
/// answer: it keeps a lost run, a failed start and a root chat idle
/// (`watchdog.json`: "a lost process never ends the session").
/// #EXP-2058: its answer is in the report's reply: `row_ended` = the row
/// reads ended now, and the run tears down at once. Without that word (an
/// older server, a write that failed) whatever then does end is the
/// sweep's (`coding::session_teardown::sweep_ended`), which reads the row.
fn tears_down(replay: bool, persistent: bool, outcome: &str, row_ended: bool) -> bool {
    !replay && ends_row(persistent, outcome) && (outcome == coding::pickup::KILL_OUTCOME || row_ended)
}

/// #EXP-1514 (row 14): does this exit close the session's agent space? An
/// end the SERVER decided (`killed`: the row read ended or is gone, the
/// chat deleted) and a release to another device; never an agent root, a
/// suspend (the idle release, a restart for new options), a lost run, a
/// failed start or a replay: their session lives, and its next run drives
/// the same space. An end this device reports itself is the sweep's, which
/// reads the row (`coding::session_teardown::spaces_to_close`).
fn closes_space(replay: bool, persistent: bool, outcome: &str) -> bool {
    !replay && !persistent && (outcome == coding::pickup::KILL_OUTCOME || outcome == RELEASED_OUTCOME)
}

/// EXP-1292: an agent root (or a suspended session) whose process is gone —
/// idle and not working.
fn agent_idle_report() -> api::session_device::SessionReport {
    api::session_device::SessionReport {
        status: Some(api::session_device::ReportStatus::Idle),
        busy: Some(false),
        ..api::session_device::SessionReport::default()
    }
}

/// EXP-758: the live-process half of a run record: the ACP child and the
/// host that spawned it. Both set while the run is up, both cleared by the
/// end sequence, so a record still carrying them names an orphan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RunPids {
    pub(crate) acp_child: Option<u32>,
    pub(crate) host: Option<u32>,
}

/// D8: the ids `prepare` could not know, written back onto `runs.json` the
/// moment `session/new` (or `session/load`) answers, plus the EXP-758 pids,
/// recorded on the same edge because that is the first moment the child is
/// known to have a session at all.
pub(crate) fn record_session_ids(ctx: &SessionCtx) {
    if ctx.replay {
        return;
    }
    let ids = ctx.ids();
    let pids = RunPids {
        acp_child: ctx.child_exit.pid(),
        host: Some(std::process::id()),
    };
    if ids.acp.is_none() && ids.native.is_none() && pids.acp_child.is_none() {
        return;
    }
    upsert_run_record(&ctx.data_dir, &ctx.session_id, &ids, pids);
}

/// EXP-1051: the measured context base, onto the run's registry record, so
/// the NEXT resume of this conversation can draw its bar before its first
/// request lands. The model rides with it because a base is only valid for
/// the model that measured it — a different one has a different system
/// prompt, and the launcher drops the carry rather than lie about it.
///
/// A replay records nothing: reading a transcript must never write to disk.
pub(crate) fn record_context_base(ctx: &SessionCtx, tokens: u64, model: &str) {
    if ctx.replay || model.trim().is_empty() {
        return;
    }
    let carried = coding::CarriedBase {
        tokens,
        model: model.to_string(),
    };
    coding::run_registry::update(&ctx.data_dir, &ctx.session_id, |record| {
        if record.context_base().as_ref() == Some(&carried) {
            return false;
        }
        record.set_context_base(Some(&carried));
        true
    });
}

/// The one writer of the engine's fields on a [`coding::run_registry`]
/// record. A present id wins over what is on disk, an absent one leaves it
/// alone, and the pids are written verbatim (the end sequence clears them by
/// passing [`RunPids::default`]). A no-op when nothing changed.
///
/// EXP-781: through [`coding::run_registry::update`], which holds the
/// registry's section across the load, the mutation and the save. Spelled as
/// `get` then `record` it took the lock twice, and a purge landing in the gap
/// (the scratch sweep removing a repo-less run) was undone by the write that
/// followed — a resumable record for a worktree that no longer exists.
pub(crate) fn upsert_run_record(
    data_dir: &std::path::Path,
    session_id: &str,
    ids: &crate::host::SessionIds,
    pids: RunPids,
) {
    coding::run_registry::update(data_dir, session_id, |record| {
        let mut changed = false;
        if ids.acp.is_some() && record.acp_session_id != ids.acp {
            record.acp_session_id = ids.acp.clone();
            changed = true;
        }
        if ids.native.is_some() && record.agent_native_session_id != ids.native {
            record.agent_native_session_id = ids.native.clone();
            changed = true;
        }
        if record.acp_child_pid != pids.acp_child {
            record.acp_child_pid = pids.acp_child;
            changed = true;
        }
        if record.host_pid != pids.host {
            record.host_pid = pids.host;
            changed = true;
        }
        changed
    });
}

// EXP-758: the phase edges the end sequence emits, in order (the core's,
// shared with `NoBackend`).
pub(crate) use eagent::engine::host::end_phases;

/// `steer::publish` with the ACP path's hooks. The differences from the PTY
/// path are all consequences of there being no terminal: `write_input`
/// buffers bytes into whole messages instead of typing them, `text_sink` is
/// always present (every message crosses as a message), and `config` is wired
/// — those frames have no keystroke that could express them.
fn attach_publisher(
    life: &RunLifecycle,
    ctx: &Arc<SessionCtx>,
    commands: &flume::Sender<EngineCommand>,
    active: Arc<AtomicBool>,
) -> steer::PublisherHandle {
    let (answer_link, answers) = steer::AnswerLink::new();
    let command_link = steer::CommandLink::new();
    let config_link = steer::ConfigLink::new();

    let hooks = steer::PublisherHooks {
        write_input: line_buffered_input(commands.clone()),
        // EXP-283: ONLY an explicit `kill` lands here (an eNet viewer's, or
        // VAPP-43 the relay's down the control socket).
        kill: {
            let commands = commands.clone();
            Arc::new(move |_signal| {
                let _ = commands.send(EngineCommand::Shutdown { outcome: "killed" });
            })
        },
        answers: Some(Arc::clone(&answer_link)),
        agent: crate::adapters::AdapterKind::from_agent(ctx.agent).session_agent(),
        text_sink: Some({
            let commands = commands.clone();
            Arc::new(move |text: String| {
                let _ = commands.send(EngineCommand::Steer(text));
            }) as Arc<dyn Fn(String) + Send + Sync>
        }),
        // EXP-511: image embeds in a steered message become local files the
        // agent can read. EXP-825: the session's ONE hook (the seed prompt
        // used it before this publisher existed).
        attachments: life.attachments.clone(),
        commands: Some(Arc::clone(&command_link)),
        config: Some(Arc::clone(&config_link)),
        // EXP-790/EXP-861: a viewer's Stop is the user's cancel — the turn
        // AND the queue go; a revoke drops one held message.
        interrupt: Some({
            let commands = commands.clone();
            Arc::new(move || {
                let _ = commands.send(EngineCommand::Cancel);
            }) as Arc<dyn Fn() + Send + Sync>
        }),
        unqueue: Some({
            let commands = commands.clone();
            Arc::new(move |id: String| {
                let _ = commands.send(EngineCommand::Unqueue(id));
            }) as Arc<dyn Fn(String) + Send + Sync>
        }),
        // EXP-936: the run's own compaction ask. The policy decides off the
        // state `dispatch` fed it; an acceptance owes the `/compact` step,
        // which the command loop takes on the idle edge (nudged here too, for
        // an ask that lands between turns).
        compact: Some({
            // A `Weak`: the hooks outlive nothing, but the publisher handle
            // is owned by the session and a strong `ctx` here would be a
            // cycle. A gone session refuses (the relay's ask must settle).
            let ctx = Arc::downgrade(ctx);
            Arc::new(move |keep: Option<String>| match ctx.upgrade() {
                Some(ctx) => ctx.request_compaction(keep),
                None => steer::CompactVerdict::Refused(steer::CompactRefusal::Cooldown),
            }) as steer::CompactHook
        }),
    };

    let handle = steer::publish(
        &life.runtime,
        steer::PublishSpec {
            session_id: ctx.session_id.clone(),
            // EXP-1292: the room is the session; no issue subject.
            issue_id: None,
            // EXP-773: every event this run publishes is also appended to
            // `{data_dir}/journal/<sessionId>.jsonl`, so the transcript
            // outlives the process and can be served back on demand.
            journal_dir: Some(ctx.data_dir.clone()),
            // EXP-825: the shared restore map — the seed prompt's images
            // were localized into it before this publisher came up.
            embeds: life.embeds.clone(),
            // VAPP-33: the eNet steer room's access rule.
            audience: life.audience.clone(),
            // Large chats: a resume's history replay is already on disk.
            resumed: ctx.resumes() && !ctx.replay,
        },
        hooks,
    );

    // The three receivers the publisher fills, drained into the ONE command
    // channel the connection loop owns. #PERF-12: ONE task on the run's
    // runtime, awaiting all three (three threads before, each waking every
    // 100 ms); it looks at `active` only to end with the run.
    let config_rx = config_link.receiver();
    let command_rx = command_link.receiver();
    let commands = commands.clone();
    life.runtime.handle().spawn(async move {
        while active.load(Ordering::SeqCst) {
            let command = tokio::select! {
                answer = answers.recv_async() => match answer {
                    Ok(answer) => EngineCommand::Answer(answer),
                    Err(_) => return,
                },
                change = config_rx.recv_async() => match change {
                    Ok(change) => config_command(change),
                    Err(_) => return,
                },
                parsed = command_rx.recv_async() => match parsed {
                    Ok(parsed) => EngineCommand::Command {
                        name: parsed.command.name.to_string(),
                        args: parsed.args.clone(),
                    },
                    Err(_) => return,
                },
                () = tokio::time::sleep(END_CHECK) => continue,
            };
            if commands.send(command).is_err() {
                return;
            }
        }
    });

    handle
}

/// How often an idle drain task looks at `active`, so no task outlives the
/// run that owns it (its feeds wake it at once; this is only the exit).
const END_CHECK: std::time::Duration = std::time::Duration::from_secs(1);

/// The publisher's `write_input` on a path with no keystrokes: a steerer's
/// raw bytes are buffered and submitted as ONE message on `\r`, which is
/// exactly what `text_sink` receives for composer messages. Keystrokes that
/// mean something only to a TUI (an `\x1b` interrupt) become a cancel; every
/// other control byte is dropped.
fn line_buffered_input(commands: flume::Sender<EngineCommand>) -> steer::publisher::InputHook {
    let buffer = std::sync::Mutex::new(String::new());
    Arc::new(move |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes);
        let mut buffer = buffer.lock().unwrap_or_else(|err| err.into_inner());
        for ch in text.chars() {
            match ch {
                '\r' | '\n' => {
                    let message = std::mem::take(&mut *buffer);
                    if !message.trim().is_empty() {
                        let _ = commands.send(EngineCommand::Steer(message));
                    }
                }
                // ESC is the TUI interrupt; on ACP it is `session/cancel`.
                '\u{1b}' => {
                    buffer.clear();
                    let _ = commands.send(EngineCommand::Cancel);
                }
                ch if ch.is_control() => {}
                ch => buffer.push(ch),
            }
        }
    })
}

/// A viewer's config change, as the command the connection loop takes.
fn config_command(change: steer::ConfigChange) -> EngineCommand {
    match change {
        steer::ConfigChange::Option { id, value } => EngineCommand::SetConfig {
            id: agent_client_protocol::v1::schema::SessionConfigId::new(id),
            value: crate::session::ConfigValue::from_wire(&value).into(),
        },
        // EXP-1280: a viewer's chip tap is a PERSON's move.
        steer::ConfigChange::Mode { id } => EngineCommand::SetMode {
            id: agent_client_protocol::v1::schema::SessionModeId::new(id),
            announce: true,
        },
    }
}

/// The kill feed: `Now` ends immediately, `AfterTurn` waits up to
/// `steer::STOP_GRACE` for the agent to finish the turn it is mid-way through
/// (EXP-637 — its close-out message is the point of the wait).
fn spawn_kill_pump(
    runtime: &tokio::runtime::Handle,
    ctx: &Arc<SessionCtx>,
    kills: flume::Receiver<KillReason>,
    commands: flume::Sender<EngineCommand>,
    active: Arc<AtomicBool>,
) {
    let turn_signal = Arc::clone(&ctx.turn_signal);
    // #PERF-12: a task on the run's runtime, not a thread per run.
    runtime.spawn(async move {
        while active.load(Ordering::SeqCst) {
            let reason = match tokio::time::timeout(END_CHECK, kills.recv_async()).await {
                Ok(Ok(reason)) => reason,
                Err(_) => continue,
                Ok(Err(_)) => return,
            };
            let outcome = match reason {
                KillReason::Now => "killed",
                KillReason::AfterTurn => {
                    let waiter = turn_signal.subscribe();
                    let _ = tokio::time::timeout(steer::STOP_GRACE, waiter.recv_async()).await;
                    "ended"
                }
            };
            let _ = commands.send(EngineCommand::Shutdown { outcome });
            return;
        }
    });
}

/// The periodic jobs: the debounced worktree diff (the wire `diff`, same on
/// both transports), the row's device-written state (EXP-1292: every
/// forwarder writes `sessions.report`) and the FEED-25 stall watchdog
/// (`commands` carries its `Cancel` / `Shutdown`).
fn spawn_tickers(
    runtime: &tokio::runtime::Handle,
    ctx: &Arc<SessionCtx>,
    work: Arc<dyn WorkSink>,
    lost: Arc<OnceLock<runner_core::work::LostReason>>,
    active: Arc<AtomicBool>,
    commands: flume::Sender<EngineCommand>,
) -> flume::Receiver<()> {
    let ctx = Arc::clone(ctx);
    if !ctx.replay {
        ctx.load_wall_resume(coding::wall_resume::get(&ctx.data_dir, &ctx.session_id));
    }
    let (exit_tx, exit_rx) = flume::bounded(1);
    let mut diffs = steer::DiffSnapshots::new();
    let mut needs_input = steer::NeedsInputForwarder::new();
    // EXP-848: the turn mirror — same forwarder, same retry, same
    // clear-on-teardown as `needs_input`.
    let mut agent_busy = steer::AgentBusyForwarder::new();
    // EXP-1374: busy ONLY on background tasks — same forwarder,
    // same retry, same clear-on-teardown.
    let mut background = steer::AgentBusyForwarder::new();
    let mut blocked = steer::BlockedForwarder::new();
    // EXP-905: the agent's conversation name — on change only, never
    // cleared (the name outlives the run, so no teardown write).
    let mut agent_title = steer::AgentTitleForwarder::new();
    // EXP-1292: running ⇄ idle off the turn edge. No teardown write:
    // the end sequence writes the row's last status itself.
    let mut status = steer::StatusForwarder::new();
    let mut stall = crate::stall::StallWatchdog::new();
    // EXP-1418: the turns seen so far ([`missed_turn`]).
    let mut seen_turns = 0u64;
    let report = {
        let work = Arc::clone(&work);
        let session_id = ctx.session_id.clone();
        move |report: api::session_device::SessionReport| {
            work.report(&session_id, &report).is_ok()
        }
    };
    let hook: Option<steer::NeedsInputHook> = {
        let report = report.clone();
        Some(Arc::new(move |pending| {
            report(api::session_device::SessionReport {
                needs_input: Some(pending),
                ..Default::default()
            })
        }))
    };
    // EXP-848: the synced `busy` column — the ONE input every other
    // client's session list spins its working dot on. The turn
    // signal is most of this bool (set false at `start_turn`, true at
    // `on_stop` and at the session's first moment), so the mirror
    // reads it rather than tracking the edges twice. FEED-44: it also
    // holds while background tasks run past their turn's end
    // (`SessionCtx::agent_busy`).
    let busy_hook: Option<steer::AgentBusyHook> = {
        let report = report.clone();
        let ctx = Arc::clone(&ctx);
        Some(Arc::new(move |busy| {
            report(api::session_device::SessionReport {
                busy: Some(busy),
                // EXP-1418: a turn end says whether a Stop cut it.
                interrupted: (!busy).then(|| ctx.with_mapper(|mapper| mapper.last_turn_interrupted())),
                ..Default::default()
            })
        }))
    };
    let background_hook: Option<steer::AgentBusyHook> = {
        let report = report.clone();
        Some(Arc::new(move |background| {
            report(api::session_device::SessionReport {
                background: Some(background),
                ..Default::default()
            })
        }))
    };
    let title_hook: Option<steer::AgentTitleHook> = {
        let report = report.clone();
        let session_id = ctx.session_id.clone();
        // #EDE-97: an unsealable title is not reported (false).
        Some(Arc::new(move |title: &str| title_report(&session_id, title).is_some_and(|title| report(title))))
    };
    let status_hook: Option<steer::StatusHook> = {
        let report = report.clone();
        let ctx = Arc::clone(&ctx);
        Some(Arc::new(move |state| {
            let idle = state == api::session_device::ReportStatus::Idle;
            report(api::session_device::SessionReport {
                status: Some(state),
                // EXP-1418: the turn-end report's interrupt verdict.
                interrupted: idle.then(|| ctx.with_mapper(|mapper| mapper.last_turn_interrupted())),
                ..Default::default()
            })
        }))
    };
    // EXP-804: the same shape as the needs-input hook — a failed
    // write is simply not confirmed, and the forwarder retries it.
    let blocked_hook: Option<steer::BlockedHook> = {
        let report = report.clone();
        let agent = ctx.agent;
        let rotation_host = ctx.rotation_host;
        let settings_path = coding::Settings::default_path(&ctx.data_dir);
        let data_dir = ctx.data_dir.clone();
        Some(Arc::new(move |wall: Option<&steer::SessionBlocked>| {
            // EXP-1005: `handled` = this HOST runs a rotation beat
            // (desktop, daemon — never a foreground CLI run) and
            // has another eligible login to rotate the run to, so
            // the server sends the owner NO rate-limit
            // notification. The setting and the logins are read at
            // the wall edge (rare) so a toggle flipped mid-run
            // counts; codex never rotates and a one-login machine
            // cannot, so neither is "handled" — the owner hears
            // about it, throttled. A repo-less (scratch) run rotates
            // like any other (EXP-1292: the switch suspends, never
            // purges), so the rotation's holds and this verdict
            // agree; the one hold left out (no run record) cannot
            // happen to a run this engine hosts — `prepare` wrote it.
            let blocked = wall.map(|wall| {
                wall.report_input(Some(
                    rotation_host
                        && coding::account_rotation::wall_handled_here(
                            agent,
                            &coding::Settings::load(&settings_path),
                            &data_dir,
                        ),
                ))
            });
            report(api::session_device::SessionReport {
                blocked: Some(blocked),
                ..Default::default()
            })
        }))
    };
    // One tick (`false`) or the teardown (`true`).
    let ticker = move |teardown: bool| {
        if !teardown {
            // NEW-17: the child is gone — its run's last word is the end
            // sequence's (`lost`), never this dying turn's idle edge.
            // EXP-1675: so is a turn the host's own suspend is cutting.
            if ctx.child_exit.get().is_some() || suspend_cut_turn(&ctx) {
                return;
            }
            needs_input.tick(ctx.needs_input.load(Ordering::SeqCst), &hook);
            let busy_now = ctx.agent_busy();
            // EXP-1418: a turn that opened and closed between two ticks
            // still says `busy: true` (and `running`) before its idle.
            if missed_turn(&mut seen_turns, ctx.turns_started.load(Ordering::SeqCst), busy_now) {
                agent_busy.tick(true, &busy_hook);
                if ctx.feed.phase() == Some(EnginePhase::Live) {
                    status.tick(false, &status_hook);
                }
            }
            agent_busy.tick(busy_now, &busy_hook);
            background.tick(ctx.background(), &background_hook);
            // EXP-1292: only once the session is live — the handshake's
            // "between turns" is no idle the row should flap through.
            if ctx.feed.phase() == Some(EnginePhase::Live) {
                status.tick(!ctx.agent_busy(), &status_hook);
            }
            {
                let title = ctx.agent_title.get();
                agent_title.tick(title.as_deref(), &title_hook);
            }
            {
                // EXP-831 follow-up: a wall whose own reset stamp has
                // passed is dropped here, so the synced row agrees with
                // the banner rule every client already applies. An idle
                // walled run would otherwise keep saying "Rate limited"
                // in every list long after its window reopened.
                let wall = ctx
                    .blocked
                    .lock()
                    .ok()
                    .and_then(|wall| wall.clone())
                    .filter(|wall| {
                        !steer::blocked_wall_expired(wall, steer::now_unix_millis())
                    });
                blocked.tick(wall.as_ref(), &blocked_hook);
            }
            tick_stall(&ctx, &mut stall, &commands);
            tick_api_retry(&ctx, &commands);
            tick_wall_resume(&ctx, &commands);
            // REV2-17: the run's ONE redactor (`SessionCtx.redactor`),
            // never a weaker key-only one — the worktree patch is the
            // likeliest place a launcher secret an agent copied into a
            // tracked file shows up.
            if let Some(event) = diffs.next_diff(
                &ctx.run.worktree,
                ctx.run.base_ref.as_deref(),
                &ctx.redactor,
                // EXP-2060: an idle run every 30 s, a turn's end at once.
                steer::DiffPace { busy: ctx.agent_busy(), turns: ctx.turns_started.load(Ordering::SeqCst) },
            ) {
                let mut out = crate::mapper::MapOut::default();
                out.local.push(crate::local::LocalFeedEvent::Activity {
                    event: event.clone(),
                    tool_call_id: None,
                });
                out.wire.push(event);
                ctx.dispatch(out);
            }
            return;
        }
        // EXP-848: a run whose engine is gone is never working — nor
        // are its background tasks (FEED-44, EXP-1374), which died with
        // it.
        ctx.background_tasks_live.store(false, Ordering::SeqCst);
        // NEW-17: a LOST run's teardown writes nothing — the end
        // sequence's `lost` report is its only word (it idles the row
        // itself, and any later report would clear the interruption).
        if lost.get().is_none() {
            // Teardown tidiness: never leave the synced attention flag
            // stuck on a session whose engine is gone.
            needs_input.clear_on_teardown(&hook);
            agent_busy.clear_on_teardown(&busy_hook);
            background.clear_on_teardown(&background_hook);
            blocked.clear_on_teardown(&blocked_hook);
        }
        // EXP-905: NOT cleared — but a name learned in the run's last
        // second still lands (the row is live until the end path runs).
        if lost.get().is_none() {
            agent_title.tick(ctx.agent_title.get().as_deref(), &title_hook);
        }
    };
    // #PERF-12: the ticks are short blocking jobs (reports over HTTP, a
    // `git diff`) on the runtime's kept blocking pool, between sleeps on its
    // timer — no thread of the run's own, parked in `sleep` between ticks.
    runtime.spawn(async move {
        let mut ticker = Some(ticker);
        while active.load(Ordering::SeqCst) {
            tokio::time::sleep(steer::POLL_INTERVAL).await;
            if !active.load(Ordering::SeqCst) {
                break;
            }
            let Some(mut tick) = ticker.take() else { return };
            match tokio::task::spawn_blocking(move || {
                tick(false);
                tick
            })
            .await
            {
                Ok(tick) => ticker = Some(tick),
                Err(err) => {
                    log::warn!("engine: a ticker job failed: {err}");
                    return;
                }
            }
        }
        if let Some(mut tick) = ticker {
            let _ = tokio::task::spawn_blocking(move || tick(true)).await;
        }
        let _ = exit_tx.send(());
    });
    exit_rx
}

/// EXP-1418: did a whole turn open AND close since the last tick? The busy
/// mirror polls once a second, so a short turn (a quick reply, a prompt the
/// agent refused) could go `idle` without ever having read `busy: true` —
/// and the server's yolo turn end keys on that edge. `seen` advances to
/// `started` either way.
pub(crate) fn missed_turn(seen: &mut u64, started: u64, busy_now: bool) -> bool {
    let moved = started != *seen;
    *seen = started;
    moved && !busy_now
}

/// One watchdog tick (FEED-25). Runs on the ticker's blocking job, never in the
/// dispatch loop: the two commands it may send are the same ones Escape and
/// the Stop button send, routed through the inbox like theirs.
fn tick_stall(
    ctx: &SessionCtx,
    stall: &mut crate::stall::StallWatchdog,
    commands: &flume::Sender<EngineCommand>,
) {
    let now = std::time::Instant::now();
    let last_activity = ctx.last_activity();
    // EXP-804: a run behind its agent's usage wall is silent for a REASON, so
    // the watchdog's clock suspends rather than cancelling a turn that was
    // never stuck. Logged when it bites: "silent and not interrupted" is
    // otherwise indistinguishable from a watchdog that stopped working.
    let blocked = ctx
        .blocked
        .lock()
        .ok()
        .map(|wall| wall.is_some())
        .unwrap_or(false);
    let live = ctx.feed.phase() == Some(EnginePhase::Live);
    let idle = ctx.turn_signal.is_idle();
    // #EXP-2594: a turn queued for or holding a device lane is silent for a
    // reason; the `/proc` walk runs once per quiet stretch only.
    let lane = live
        && !idle
        && !blocked
        && stall.lane_probe_due(now, last_activity)
        && crate::stall_diag::in_lane(ctx.child_exit.pid());
    if lane {
        log::info!(
            "engine: session {} silent for {}s in a device lane — stall clock restarted",
            ctx.session_id,
            now.saturating_duration_since(last_activity).as_secs()
        );
    }
    let action = stall.tick(crate::stall::StallInput {
        now,
        live,
        idle,
        needs_input: ctx.needs_input.load(Ordering::SeqCst),
        blocked,
        last_activity,
        lane,
    });
    if blocked && now.saturating_duration_since(last_activity) >= crate::stall::STALL_AFTER {
        log::info!(
            "engine: session {} silent for {}s behind its agent's usage wall — stall clock suspended",
            ctx.session_id,
            now.saturating_duration_since(last_activity).as_secs()
        );
    }
    let silent = now.saturating_duration_since(last_activity);
    match action {
        crate::stall::StallAction::None => {}
        crate::stall::StallAction::Interrupt => {
            log::warn!(
                "engine: session {} silent for {}s mid-turn — interrupting the stalled turn ({})",
                ctx.session_id,
                silent.as_secs(),
                crate::stall_diag::diagnose(ctx.child_exit.pid()).detail
            );
            // Say it in the FEED, not just the log: the cancel otherwise
            // shows up as the turn simply stopping, and an unattended run
            // loses that work with nobody able to tell why.
            ctx.notice(crate::stall::StallWatchdog::interrupt_notice(silent));
            // #FEED-274: and the agent hears it was the device, once the
            // cancelled turn has settled.
            ctx.device_interrupted(crate::stall::StallWatchdog::agent_note(silent));
            // EXP-784: an INTERRUPT, not a Stop — the steers queued behind
            // the wedged turn are what the watchdog is rescuing.
            let _ = commands.send(EngineCommand::Interrupt);
        }
        crate::stall::StallAction::End => {
            // #ERR-37: what the child was doing, as the breadcrumb right
            // before the error; the error names the cause and no id, so
            // GlitchTip groups one issue per cause.
            let diagnosis = crate::stall_diag::diagnose(ctx.child_exit.pid());
            log::warn!(
                "engine: session {} silent {}s after the interrupt: {}",
                ctx.session_id,
                silent.as_secs(),
                diagnosis.detail
            );
            log::error!(
                "engine: a run stayed silent after its stall interrupt ({}) — ending it",
                diagnosis.cause.label()
            );
            ctx.set_failure(crate::stall::StallWatchdog::end_reason(silent));
            ctx.stalled.store(true, Ordering::SeqCst);
            let _ = commands.send(EngineCommand::Shutdown { outcome: "ended" });
        }
    }
}

/// One API-retry tick (FEED-61): a run whose turn died on a transient API
/// error and has sat idle for its backoff gets the engine's own "continue",
/// through the same inbox a relay `input` frame takes.
fn tick_api_retry(ctx: &SessionCtx, commands: &flume::Sender<EngineCommand>) {
    let blocked = ctx
        .blocked
        .lock()
        .ok()
        .map(|wall| wall.is_some())
        .unwrap_or(false);
    let action = ctx
        .api_retry
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .tick(crate::api_retry::RetryInput {
            now: std::time::Instant::now(),
            live: ctx.feed.phase() == Some(EnginePhase::Live),
            idle: ctx.turn_signal.is_idle(),
            needs_input: ctx.needs_input.load(Ordering::SeqCst),
            blocked,
        });
    match action {
        crate::api_retry::RetryAction::None => {}
        crate::api_retry::RetryAction::Retry { attempt } => {
            log::warn!(
                "engine: session {} went idle on an API error — automatic retry {attempt} of {}",
                ctx.session_id,
                crate::api_retry::BACKOFF.len()
            );
            let _ = commands.send(EngineCommand::HostSteer(crate::api_retry::retry_message(attempt)));
        }
        crate::api_retry::RetryAction::GiveUp => {
            log::warn!(
                "engine: session {} still failing on API errors — automatic retries exhausted",
                ctx.session_id
            );
            ctx.notice(crate::api_retry::give_up_notice());
        }
    }
}

/// EXP-2099, one tick: a run whose turn the usage wall ended carries on once
/// the reset passed, through the same inbox.
fn tick_wall_resume(ctx: &SessionCtx, commands: &flume::Sender<EngineCommand>) {
    let ready = ctx.feed.phase() == Some(EnginePhase::Live)
        && ctx.turn_signal.is_idle()
        && !ctx.needs_input.load(Ordering::SeqCst);
    if ctx.with_wall_resume(|wall| wall.tick(steer::now_unix_millis(), ready)) {
        log::info!("engine: session {}'s usage wall has reset — continuing the turn it ended", ctx.session_id);
        let _ = commands.send(EngineCommand::HostSteer(crate::wall_resume::WALL_RESUME_PROMPT.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXP-1458: with the root known and a key holder, the title rides
    /// `sealedTitle` only; #EDE-97: without a holder there is no report
    /// (never a plaintext title), a clear tree's title goes plaintext.
    #[test]
    fn the_title_report_seals_when_it_can() {
        let _serial = crate::outbox::fake_seal::serial();
        coding::sealing::uninstall();
        assert!(title_report("titled-child", "Fix the login").is_none());
        coding::sealing::note_clear_tree("titled-clear-root");
        let plain = serde_json::to_value(title_report("titled-clear-root", "Fix the login").unwrap()).unwrap();
        assert_eq!(plain, serde_json::json!({"title": "Fix the login"}));
        let fake = crate::outbox::fake_seal::install();
        fake.keyring.note_root("titled-child", "titled-root");
        let report = title_report("titled-child", "Fix the login").unwrap();
        let opened = report.sealed_title.as_deref().and_then(|t| coding::sealing::open_body_text("titled-root", t));
        coding::sealing::uninstall();
        assert_eq!(report.title, None);
        let json = serde_json::to_value(&report).unwrap();
        assert!(json.get("title").is_none(), "{json}");
        assert!(json["sealedTitle"].as_str().is_some_and(|t| t.starts_with("exp-sealed:v1:1:")), "{json}");
        assert_eq!(opened.as_deref(), Some("Fix the login"));
    }

    #[test]
    fn a_buffered_line_becomes_one_steer_message() {
        let (tx, rx) = flume::unbounded();
        let hook = line_buffered_input(tx);
        hook(b"hello ");
        hook(b"world");
        assert!(rx.try_recv().is_err(), "a partial line never submits");
        hook(b"\r");
        match rx.try_recv() {
            Ok(EngineCommand::Steer(text)) => assert_eq!(text, "hello world"),
            _ => panic!("expected one steer message"),
        }
    }

    #[test]
    fn only_an_unasked_sigkill_may_be_memory() {
        use api::session_device::LostReason;
        let exit = |signal: Option<&str>| terminal::pty::ChildExit { code: -1, success: false, signal: signal.map(str::to_string) };
        assert!(may_be_memory(Some(LostReason::ProcessLost), Some(&exit(Some("9")))));
        assert!(!may_be_memory(Some(LostReason::ProcessLost), Some(&exit(Some("15")))));
        assert!(!may_be_memory(Some(LostReason::ProcessLost), Some(&exit(None))), "a crash");
        assert!(!may_be_memory(Some(LostReason::DaemonRestart), Some(&exit(Some("9")))));
        assert!(!may_be_memory(None, Some(&exit(Some("9")))), "a person's stop");
        assert!(!may_be_memory(Some(LostReason::ProcessLost), None));
    }

    /// EXP-1675: only a suspend that caught a live turn holds the ticker's
    /// row writes; every other end keeps its turn-end edge.
    #[test]
    fn only_a_suspend_cutting_a_live_turn_holds_the_ticker() {
        assert!(suspend_cuts_turn(Some(SUSPEND_OUTCOME), true));
        assert!(!suspend_cuts_turn(Some(SUSPEND_OUTCOME), false), "an idle suspend just idles");
        assert!(!suspend_cuts_turn(Some("killed"), true), "a person's stop settles its turn");
        assert!(!suspend_cuts_turn(Some(RELEASED_OUTCOME), true));
        assert!(!suspend_cuts_turn(None, true), "no shutdown asked yet");
    }

    /// EXP-758: the reason is a phase of its own, and it comes BEFORE the
    /// end: a view that reads the two in order paints the banner and then
    /// closes the session, never the other way round.
    /// NEW-17: only an unasked exit after a turn, or a host stopping under
    /// a live turn, is lost; every asked end is a real one.
    #[test]
    fn a_run_is_lost_only_when_its_process_went_away_unasked() {
        use api::session_device::LostReason;
        assert_eq!(lost_reason("exit:137", false, true, false), Some(LostReason::ProcessLost));
        assert_eq!(lost_reason("ended", false, true, true), Some(LostReason::ProcessLost));
        assert_eq!(lost_reason("exit:1", false, false, false), None, "a start that never ran a turn ends");
        assert_eq!(lost_reason("killed", true, true, true), None, "a person's stop");
        assert_eq!(lost_reason("ended", true, true, true), None, "the stall watchdog / an aside");
        assert_eq!(lost_reason(RELEASED_OUTCOME, true, true, true), None);
        assert_eq!(lost_reason(SUSPEND_OUTCOME, true, true, true), Some(LostReason::DaemonRestart));
        assert_eq!(lost_reason(SUSPEND_OUTCOME, true, true, false), None, "an idle suspend just idles");
    }

    /// EXP-1418: a turn the one-second tick never saw open still reads as
    /// one; a turn still open, or no new turn, does not.
    #[test]
    fn a_turn_between_two_ticks_is_not_missed() {
        let mut seen = 0;
        assert!(!missed_turn(&mut seen, 0, false), "no turn yet");
        assert!(!missed_turn(&mut seen, 1, true), "open: the plain mirror says busy");
        assert!(!missed_turn(&mut seen, 1, false), "closed after a tick saw it open");
        assert!(missed_turn(&mut seen, 2, false), "opened and closed between ticks");
        assert_eq!(seen, 2);
        assert!(!missed_turn(&mut seen, 2, false), "reported once");
        assert!(missed_turn(&mut seen, 4, false), "two quick turns: one busy edge");
    }

    /// EXP-1669: a run that never got its first turn failed to START —
    /// unless someone asked it to stop, it had no turn to open, or it was
    /// only suspended/released.
    #[test]
    fn a_run_ended_before_its_first_turn_failed_to_start() {
        assert!(failed_start(true, "ended", false, 0), "handshake timed out");
        assert!(failed_start(true, "exit:1", false, 0), "the CLI died on its handshake");
        assert!(!failed_start(true, "ended", false, 1), "a turn ran");
        assert!(!failed_start(true, "killed", true, 0), "a person's Stop before the first turn");
        assert!(!failed_start(false, "exit:1", false, 0), "a resume with no prompt");
        assert!(!failed_start(true, SUSPEND_OUTCOME, false, 0));
        assert!(!failed_start(true, RELEASED_OUTCOME, false, 0));
        assert_eq!(
            failed_start_reason(Some("claude did not answer for 3 minutes after it was launched"), "ended"),
            "claude did not answer for 3 minutes after it was launched"
        );
        assert_eq!(failed_start_reason(None, "exit:1"), "the agent exited (code 1) before its first turn");
        assert_eq!(failed_start_reason(Some("  "), "ended"), "the agent exited before its first turn");
    }

    #[test]
    fn a_failed_exit_says_why_before_it_says_ended() {
        assert_eq!(end_phases(None), vec![EnginePhase::Ended]);
        assert_eq!(
            end_phases(Some("initialize timed out")),
            vec![
                EnginePhase::Failed("initialize timed out".to_string()),
                EnginePhase::Ended
            ]
        );
    }

    fn temp_data_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "exp758-lifecycle-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("the clock is past the epoch")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("the scratch data dir is creatable");
        dir
    }

    /// #EXP-2335: a start the device's memory failed waits for room (its
    /// reply says it starts by itself); any other failure, or a session
    /// with no run record to resume, does not.
    #[test]
    fn a_memory_failed_start_waits_for_room() {
        let dir = temp_data_dir("memory-wait");
        let memory = "Device is under memory pressure (expbg.slice 24.3 GB of 24.0 GB; run-exp-x-1x2.scope holds 9.3 GB): claude did not start, it answered nothing at startup, 3 times in a row";
        assert_eq!(memory_wait_note(&dir, "sess-mem", memory), None, "no run record");
        seed_record(&dir, "sess-mem");
        assert_eq!(
            memory_wait_note(&dir, "sess-mem", memory).as_deref(),
            Some(" It starts again by itself once expbg.slice has memory to spare.")
        );
        assert_eq!(coding::memory_wait::get(&dir, "sess-mem").as_deref(), Some("expbg.slice"));
        seed_record(&dir, "sess-other");
        assert_eq!(memory_wait_note(&dir, "sess-other", "the agent exited before its first turn"), None);
        assert_eq!(coding::memory_wait::get(&dir, "sess-other"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record with only the fields `prepare` writes; the rest defaults.
    fn seed_record(data_dir: &std::path::Path, session_id: &str) {
        let record: coding::run_registry::RunRecord = serde_json::from_value(serde_json::json!({
            "sessionId": session_id,
            "accountId": "acct-1",
            "agent": "claude",
            "kind": "thread",
            "cwd": "/tmp/worktree",
            "transport": "acp",
            // A realistic stamp: retention (EXP-886) keys on this field, so a
            // zero here would read as an ancient run.
            "recordedAt": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("the clock is past the epoch")
                .as_secs(),
        }))
        .expect("the seed record decodes");
        coding::run_registry::record(data_dir, record);
    }

    /// EXP-758: a host that dies without its end sequence (Cmd-Q, a crash)
    /// leaves a codex child with no `claude-hooks` anchor on it, so the
    /// record has to name the pid while the run is live, and stop naming it
    /// the moment the run ends, or the next start's reaper hunts a pid the OS
    /// has since handed to somebody else.
    #[test]
    fn the_run_record_names_the_child_while_it_lives_and_forgets_it_after() {
        let data_dir = temp_data_dir("pids");
        seed_record(&data_dir, "sess-1");

        let ids = crate::host::SessionIds {
            acp: Some("acp-1".to_string()),
            native: Some("native-1".to_string()),
        };
        upsert_run_record(
            &data_dir,
            "sess-1",
            &ids,
            RunPids {
                acp_child: Some(4242),
                host: Some(std::process::id()),
            },
        );
        let live = coding::run_registry::get(&data_dir, "sess-1").expect("the record is there");
        assert_eq!(live.acp_session_id.as_deref(), Some("acp-1"));
        assert_eq!(live.agent_native_session_id.as_deref(), Some("native-1"));
        assert_eq!(live.acp_child_pid, Some(4242));
        assert_eq!(live.host_pid, Some(std::process::id()));

        // The end sequence: pids gone, the ids it learned kept.
        upsert_run_record(
            &data_dir,
            "sess-1",
            &crate::host::SessionIds::default(),
            RunPids::default(),
        );
        let ended = coding::run_registry::get(&data_dir, "sess-1").expect("the record is there");
        assert_eq!(ended.acp_child_pid, None);
        assert_eq!(ended.host_pid, None);
        assert_eq!(ended.acp_session_id.as_deref(), Some("acp-1"));
        assert_eq!(ended.agent_native_session_id.as_deref(), Some("native-1"));

        // A session with no record of its own is left alone.
        upsert_run_record(
            &data_dir,
            "sess-unknown",
            &ids,
            RunPids {
                acp_child: Some(7),
                host: Some(8),
            },
        );
        assert!(coding::run_registry::get(&data_dir, "sess-unknown").is_none());
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// EXP-1292: an agent root's run ends with the row idle and not busy —
    /// agents never end.
    #[test]
    fn an_agent_roots_end_idles_its_row() {
        assert_eq!(
            serde_json::to_value(agent_idle_report()).expect("the report serializes"),
            serde_json::json!({"status": "idle", "busy": false})
        );
    }

    /// EXP-1252: a released run (handed to another device) writes no row:
    /// no end, no idle — and keeps its workspace like a suspend.
    #[test]
    fn a_released_run_writes_no_row() {
        assert!(keeps_workspace(RELEASED_OUTCOME));
        assert!(keeps_workspace(SUSPEND_OUTCOME));
        assert!(!keeps_workspace("killed"));
        assert!(!keeps_workspace("ended"));
        assert!(!crate::stop_save::stopped_by_person(RELEASED_OUTCOME));
    }

    /// EXP-1292: only a chat session's real exit ends its row; an agent
    /// root and a suspended (account-switched) session idle it.
    #[test]
    fn only_a_chats_real_exit_ends_its_row() {
        assert!(ends_row(false, "ended"));
        assert!(ends_row(false, "killed"));
        assert!(!ends_row(false, SUSPEND_OUTCOME));
        assert!(!ends_row(true, "ended"));
        assert!(!ends_row(true, SUSPEND_OUTCOME));
    }

    /// #EXP-1868: only an ended session's exit tears its processes down; an
    /// idle (agent root), a suspend, a release and a replay keep them.
    #[test]
    fn only_an_end_tears_the_sessions_processes_down() {
        assert!(tears_down(false, false, "killed", false));
        assert!(!tears_down(false, false, SUSPEND_OUTCOME, false));
        assert!(!tears_down(false, false, RELEASED_OUTCOME, false));
        assert!(!tears_down(false, true, "ended", false));
        assert!(!tears_down(true, false, "ended", false));
    }

    /// #EXP-1909: only a row the SERVER ended tears down here. A lost run
    /// (OOM), a failed start, a stall or the CLI's own exit report an end the
    /// server may answer with idle (`watchdog.json`: "a lost process never
    /// ends the session"): their leftovers are the sweep's, which reads the
    /// row.
    #[test]
    fn a_run_the_server_may_keep_alive_keeps_its_processes() {
        assert!(!tears_down(false, false, "exit:-1", false), "the CLI was OOM-killed");
        assert!(!tears_down(false, false, "exit:0", false));
        assert!(!tears_down(false, false, "ended", false), "the stall watchdog, a failed handshake");
        assert!(tears_down(false, false, "killed", false));
    }

    /// #EXP-2058: an end this device reported tears down at once when the
    /// report's reply says the row reads ended (the CLI's own exit, a
    /// stall: a child's); never an agent root's idle, a suspend or a replay,
    /// whatever a reply said.
    #[test]
    fn an_end_the_server_confirmed_tears_down_at_once() {
        for outcome in ["exit:0", "exit:-1", "ended"] {
            assert!(tears_down(false, false, outcome, true), "{outcome}");
        }
        assert!(!tears_down(false, true, "ended", true), "an agent root idles");
        assert!(!tears_down(false, false, SUSPEND_OUTCOME, true));
        assert!(!tears_down(true, false, "ended", true), "a replay owns no row");
    }

    /// #EXP-1514 (row 14): the session's agent space closes with an end the
    /// server decided (ended, deleted) and a release to another device; an
    /// idle release, a lost run, the stall watchdog, an agent root and a
    /// replay keep it (row 13: its next run drives the same space).
    #[test]
    fn only_an_ended_or_moved_session_closes_its_space() {
        assert!(closes_space(false, false, coding::pickup::KILL_OUTCOME));
        assert!(closes_space(false, false, RELEASED_OUTCOME));
        for kept in [SUSPEND_OUTCOME, "ended", "exit:-1", "exit:0"] {
            assert!(!closes_space(false, false, kept), "{kept}");
        }
        assert!(!closes_space(false, true, coding::pickup::KILL_OUTCOME), "an agent root");
        assert!(!closes_space(true, false, coding::pickup::KILL_OUTCOME), "a replay");
    }

    #[test]
    fn an_escape_keystroke_cancels_the_turn() {
        let (tx, rx) = flume::unbounded();
        let hook = line_buffered_input(tx);
        hook(b"half typed");
        hook(b"\x1b");
        assert!(matches!(rx.try_recv(), Ok(EngineCommand::Cancel)));
        // The half-typed draft is gone with it.
        hook(b"\r");
        assert!(rx.try_recv().is_err());
    }
}
