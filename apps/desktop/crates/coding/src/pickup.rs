//! EXP-1292 — the session pickup: the database is the bus. A new session is
//! a `queued` `sessions` row naming its device, a person's message a
//! `messages` row with `consumed_at` NULL. Both hosts (the CLI daemon and
//! the desktop) read their shapes and ask [`plan`] what to do; the host then
//! executes each [`PickupAction`] (claim + launch, deliver, answer, kill).
//!
//! gpui-free. [`plan`] is pure; the entry points ([`launch_queued`],
//! [`deliver_messages`] / [`resume_session`], [`execute`]) block on the
//! network and git, so hosts call them off their UI thread. [`ClaimLock`] (a
//! per-session lockfile under the data dir) keeps two processes of ONE
//! machine sharing a data dir — the daemon and a foreground `exponential
//! code` — from both running a row; `sessions.claim` is idempotent per
//! device, so the server cannot tell them apart.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};


use crate::launcher::{DisabledReason, PrepareRequest, Prepared, ResumeRun, SessionLaunchRequest};
use crate::run_registry::RunRecord;
use domain::contract::{
    SESSION_STATUS_ENDED, SESSION_STATUS_IDLE, SESSION_STATUS_QUEUED,
    SESSION_STATUS_RUNNING,
};
use runner_core::work::{WorkItem, WorkMessage, WorkError, WorkSink};
use domain::sealed::SealState;

/// What the host knows about one session it runs RIGHT NOW (an engine is
/// attached in this process).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveView {
    /// Person message ids already handed to the engine (delivered or held in
    /// its queue) and not yet confirmed consumed on the server.
    pub handed: HashSet<String>,
    /// Open question/plan cards this session posted: `messages.id` → the
    /// engine's question id (the card also carries it as `questionId`).
    pub open_cards: HashMap<String, String>,
    /// EXP-849: the row's `account` (a profile id, `""` = none) this engine
    /// was launched for. A row whose account moves past it is a person's
    /// SWITCH ([`PickupAction::Switch`]); `None` = unknown, never switched.
    pub row_account: Option<String>,
    /// EXP-849: the login (profile id) the engine ACTUALLY runs on — a start
    /// pick or a rotation may differ from [`Self::row_account`]; the device
    /// reports it (`sessions.report{account}`), and a row that comes back
    /// naming it moves nothing. `None` = unknown.
    pub running_account: Option<String>,
    /// EXP-1334: the row's launch options this engine honors (launched
    /// with, or applied live since). A row whose options move past them is
    /// a person's `sessions.configure` ([`options_delta`]); `None` = unknown
    /// (a wake rebuilt from the run record, a foreground run), never
    /// reconfigured.
    pub options: Option<LaunchedOptions>,
    /// EXP-1334: the model the engine runs right now
    /// ([`LiveEngine::model`]); `None` = unknown.
    pub agent_model: Option<String>,
    /// #FEED-229: handed ids the engine has held UNREAD while idle for
    /// [`HANDED_IDLE_REDELIVER`] or longer — a delivery its agent never ran a
    /// turn for. [`plan`] revokes and re-delivers them.
    pub stranded: HashSet<String>,
    /// #EXP-1909: the engine was asked to stop (a Kill, a Release) and is
    /// not done yet ([`LiveRegistry::end`]): [`plan`] starts nothing for the
    /// session and hands this engine nothing more.
    pub ending: bool,
}

/// #FEED-229: how long an idle engine may hold a handed, unread message
/// before the pickup takes it back and delivers it again. An idle engine
/// starts a delivered message's turn at once, so anything this old was lost
/// on the way to the agent.
pub const HANDED_IDLE_REDELIVER: std::time::Duration = std::time::Duration::from_secs(60);

/// EXP-1334: a live run's launch options, in the row's terms (the row's
/// pickers as they were when the engine launched — or since applied live —
/// not what the launcher layered over them), so a change is detected ONCE.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchedOptions {
    pub plan_mode: bool,
    /// Trimmed; `None` = the agent's default.
    pub effort: Option<String>,
    pub computer_use: bool,
    /// The team MCP pick the launch resolved (sorted ids,
    /// `PreparedLaunch::mcp_pick`); `None` = unknown, never compared. The
    /// pick is SERVER-ONLY (no synced column), so it is re-read between
    /// turns (`sessions.mcpPicks`) whenever the row moved.
    pub mcp: Option<Vec<String>>,
    /// The row's `updated_at` the MCP pick (and the skill pick) was last
    /// verified at (the launch's row, then every between-turn check).
    pub mcp_checked_at: Option<String>,
    /// #EXP-1658: the team skill pick the launch resolved (sorted ids,
    /// `PreparedLaunch::skill_pick`); `None` = unknown, never compared.
    /// Server-only like the MCP pick, re-read between turns
    /// (`sessions.skillPicks`) in the same check.
    pub skills: Option<Vec<String>>,
    /// EXP-1280: when this device delivered a plan APPROVAL (leaving plan
    /// mode silently, [`PickupAction::DeliverAnswer`]). The server flips the
    /// row's `plan_mode` in the same write, but the session row may land a
    /// pass after the card: until a row echoes `false`, a row still showing
    /// plan mode is stale, never a person's switch back. The echo clears it
    /// ([`LiveRegistry::settle_options`]); [`REPORT_ECHO_WAIT`] bounds it.
    pub plan_approved: Option<std::time::Instant>,
    /// The row's model (trimmed; `None` = the device's default), switched
    /// LIVE when the row moves (`/model`), written back when the agent's
    /// own moves (a person's `/model` in a terminal or the IDE).
    pub model: Option<String>,
    /// A live model switch this device sent and the engine has not echoed
    /// yet: the engine's (old) model is no move of the agent's own.
    pub model_switching: bool,
    /// The agent's own model move this device reported
    /// (`sessions.report{model}`) and when: until a row ECHOES it, every
    /// row still showing the other value is stale (the pre-report row, or
    /// one of the device's own earlier reports landing after it), never a
    /// person's change. The echo clears it
    /// ([`LiveRegistry::settle_options`]); [`REPORT_ECHO_WAIT`] bounds an
    /// echo that never comes. (EXP-1280: plan mode has no agent-side moves
    /// any more — it is Exponential's flag.)
    pub model_reported: Option<(String, std::time::Instant)>,
    /// The agent's model vocabulary (`CodingAgent::model_values`): only a
    /// model in it is written back. Empty = unknown, any.
    pub models: &'static [&'static str],
}

impl LaunchedOptions {
    /// The options a run launched for `row` honors (`mcp` = the pick the
    /// launch resolved).
    pub fn of(row: &WorkItem, mcp: Option<Vec<String>>) -> Self {
        Self {
            plan_mode: row.plan_mode,
            effort: row_effort(row),
            computer_use: row.computer_use,
            mcp,
            mcp_checked_at: row.updated_at.clone(),
            skills: None,
            plan_approved: None,
            model: row_model(row),
            model_switching: false,
            model_reported: None,
            models: &[],
        }
    }

    /// #EXP-1658: with the skill pick the launch resolved.
    pub fn with_skills(mut self, skills: Option<Vec<String>>) -> Self {
        self.skills = skills;
        self
    }

    /// EXP-1280: does `row` still show plan mode from BEFORE the approval
    /// this device delivered ([`Self::plan_approved`])? Such a row is stale.
    fn plan_stale(&self, row: &WorkItem) -> bool {
        let approved = self.plan_approved.map(|at| (false, at));
        report_unechoed(approved.as_ref(), &row.plan_mode)
    }

    /// Does `row` still show the model from BEFORE the device reported the
    /// agent's own move (the report not echoed yet)? Such a row is stale.
    fn model_stale(&self, row: &WorkItem) -> bool {
        match (&self.model_reported, row_model(row)) {
            (Some(_), Some(model)) => report_unechoed(self.model_reported.as_ref(), &model),
            _ => false,
        }
    }

    /// A row carrying the reported value IS the echo: the stale marks it
    /// clears are gone for good (a later row showing the other value is a
    /// person's pick).
    fn settle_reports(&mut self, row: &WorkItem) {
        if !row.plan_mode {
            self.plan_approved = None;
        }
        if self.model_reported.as_ref().is_some_and(|(model, _)| Some(model) == row_model(row).as_ref()) {
            self.model_reported = None;
        }
    }

    /// The vocabulary of the agent the run is.
    pub fn for_agent(self, agent: crate::agent::CodingAgent) -> Self {
        Self { models: agent.model_values(), ..self }
    }

    fn knows_model(&self, model: &str) -> bool {
        self.models.is_empty() || self.models.contains(&model)
    }
}

/// How long a reported value keeps the rows still showing the old one
/// stale when no echo arrives (a sync hiccup): past it the rows speak for
/// themselves again.
const REPORT_ECHO_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// `value` is the OLD one: a report of the other value went out less than
/// [`REPORT_ECHO_WAIT`] ago and no row has echoed it yet.
fn report_unechoed<T: PartialEq>(reported: Option<&(T, std::time::Instant)>, value: &T) -> bool {
    reported.is_some_and(|(reported, at)| reported != value && at.elapsed() < REPORT_ECHO_WAIT)
}

fn row_model(row: &WorkItem) -> Option<String> {
    row.model.as_deref().map(str::trim).filter(|model| !model.is_empty()).map(str::to_string)
}

fn row_effort(row: &WorkItem) -> Option<String> {
    row.effort.as_deref().map(str::trim).filter(|effort| !effort.is_empty()).map(str::to_string)
}

/// EXP-1334: what a row's options ask of its live engine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptionsDelta {
    /// Plan mode moved (a person's `sessions.configure`): switched LIVE —
    /// at once, even mid-turn (EXP-1280: Exponential's flag + one steered
    /// line to the agent).
    pub plan_mode: Option<bool>,
    /// The model moved (`sessions.configure{model}`): switched LIVE (the
    /// `model` config option, `/model`) at once. A cleared row model never
    /// moves it.
    pub model: Option<String>,
    /// Effort or computer use moved: launch flags, applied by a
    /// between-turn restart that resumes the SAME run.
    pub restart: bool,
    /// The row moved since the MCP pick (#EXP-1658: and the skill pick) was
    /// last verified: re-read them between turns (a changed pick restarts
    /// too).
    pub mcp_due: bool,
}

/// EXP-1334: the row's options against the ones its engine honors.
pub fn options_delta(row: &WorkItem, launched: &LaunchedOptions) -> OptionsDelta {
    let model_stale = launched.model_stale(row);
    let stale = launched.plan_stale(row);
    OptionsDelta {
        plan_mode: (row.plan_mode != launched.plan_mode && !stale).then_some(row.plan_mode),
        model: row_model(row).filter(|model| !model_stale && Some(model) != launched.model.as_ref()),
        restart: row_effort(row) != launched.effort
            || row.computer_use != launched.computer_use,
        mcp_due: (launched.mcp.is_some() || launched.skills.is_some())
            && row.updated_at != launched.mcp_checked_at,
    }
}

/// EXP-1334: whether a live session's row asks for a reconfigure NOW (a
/// [`PickupAction::Switch`] with an empty `account`): a plan-mode move at
/// once; a restart, or an MCP re-check of an idle row, only with a turn to
/// carry it (`has_messages`) — options apply at the NEXT turn, never
/// interrupting one. EXP-1280: `plan_card` = an approved plan card of this
/// session is being delivered this pass ([`PickupAction::DeliverAnswer`]),
/// or one of its own plan cards is still open — unanswered, or answered
/// and not handed yet ([`is_open_own_plan_card`]): the server's own
/// `plan_mode=false` flip is (or is about to be) that approval, which
/// leaves plan mode silently — never a person's switch. The session row
/// and the card reach the device through separate shapes, so the flipped
/// row may land a pass before the answered card: an off-flip waits for the
/// card rather than steer "Plan mode is off: go ahead." as a turn of its own
/// (the agent would build without the answers, and the approval arriving
/// next would find a turn running).
fn reconfigure_due(row: &WorkItem, view: &LiveView, has_messages: bool, plan_card: bool) -> bool {
    let Some(launched) = &view.options else {
        return false;
    };
    let delta = options_delta(row, launched);
    delta.plan_mode.is_some_and(|on| on || !plan_card)
        || delta.model.is_some()
        || agent_model_move(view).is_some()
        || (has_messages && (delta.restart || (delta.mcp_due && !row.busy)))
}

/// EXP-1334: the model the agent moved to ON ITS OWN (a person's `/model`
/// typed into the run) — one in its vocabulary past the honored one, a live
/// switch of this device's not pending.
fn agent_model_move(view: &LiveView) -> Option<String> {
    let launched = view.options.as_ref()?;
    if launched.model_switching {
        return None;
    }
    view.agent_model
        .clone()
        .filter(|model| launched.knows_model(model) && Some(model) != launched.model.as_ref())
}

/// EXP-1334: report the agent's own model move in a `sessions.report
/// {model}` and honor it, the reported value remembered
/// ([`LaunchedOptions::model_reported`]) so every row still showing the old
/// one (the pre-report row AND the device's own earlier reports landing
/// after it) never reads as a person's change (a resume then launches on
/// the row's model). Best-effort: an unlanded report is retried at the next
/// pass. EXP-1280: plan mode has no agent-side moves (Exponential's flag).
fn sync_agent_state(row: &WorkItem, engine: &dyn LiveEngine, deps: &PickupDeps) {
    let session_id = row.id.as_str();
    let Some(launched) = deps.live.options(session_id) else { return };
    let view = LiveView { options: Some(launched), agent_model: engine.model(), ..LiveView::default() };
    let Some(model) = agent_model_move(&view) else { return };
    let report = runner_core::work::SessionReport { model: Some(model.clone()), ..runner_core::work::SessionReport::default() };
    if let Err(err) = deps.coding.work.report(session_id, &report) {
        log::warn!("pickup: session {session_id}'s own model not reported: {err}");
        return;
    }
    log::info!("pickup: session {session_id} model {model} (the agent's own)");
    // EXP-1281: the run record follows too, so a resume with no row at hand
    // (a wake, a switch racing the report's echo) keeps the person's model.
    record_model(deps, session_id, &model);
    let now = std::time::Instant::now();
    deps.live.update_options(session_id, |options| {
        options.model = Some(model.clone());
        options.model_reported = Some((model, now));
    });
}

/// EXP-1281: stamp `model` on the persisted run record (the resume's
/// fallback when the row says none).
fn record_model(deps: &PickupDeps, session_id: &str, model: &str) {
    crate::run_registry::update(&deps.coding.data_dir, session_id, |record| {
        let moved = record.model != model;
        record.model = model.to_string();
        moved
    });
}

/// EXP-1281: the model a live engine honors right now — a person's row pick
/// being switched in (`picked`), else the agent's own move (a `/model` typed
/// into the run, reported or not), else the one it launched with / last
/// switched to. `None` = unknown (a wake with no row at hand).
fn honored_model(engine: &dyn LiveEngine, picked: Option<String>, launched: Option<LaunchedOptions>) -> Option<String> {
    let launched = launched?;
    picked.or_else(|| {
        let view = LiveView { options: Some(launched.clone()), agent_model: engine.model(), ..LiveView::default() };
        agent_model_move(&view).or(launched.model)
    })
}

/// One pass's input.
#[derive(Debug, Clone, Copy)]
pub struct PickupInput<'a> {
    /// THIS host's steer device id.
    pub device_id: &'a str,
    /// Every visible `sessions` row.
    pub sessions: &'a [WorkItem],
    /// Every visible `messages` row that lives in a session (#EXP-1730: its
    /// own `session_id`, `domain::message_session::key_messages_by_session`).
    pub messages: &'a [WorkMessage],
    /// Sessions with an engine attached in this process.
    pub live: &'a HashMap<String, LiveView>,
    /// Sessions this host is claiming/launching/resuming right now (no
    /// second action for them until the attempt settles).
    pub in_flight: &'a HashSet<String>,
    /// EXP-1341: persistent roots NOT to revive this pass
    /// ([`LiveRegistry::revive_held`]: already revived or run in this
    /// process, backing off after a failed attempt, or given up).
    /// EXP-1374: the same set holds an interrupted run's
    /// [`PickupAction::Continue`] (once per absence).
    pub revive_held: &'a HashSet<String>,
    /// EXP-2099: sessions whose last turn the usage wall ended and whose
    /// reset has passed ([`LiveRegistry::wall_due`]).
    pub wall_due: &'a HashSet<String>,
    /// EXP-1542: the server's move records ([`move_records`] over the
    /// synced `events`); empty while that shape is not up.
    pub moves: &'a [MoveRecord],
    /// #EXP-1990: the team agents' group chats and the members' names
    /// ([`input_text`] words a person's message there).
    pub member_inputs: &'a MemberInputs,
    /// #FEED-359: the `sessions` shape is caught up (live, no refetch in
    /// flight). Only then is a live engine's row MISSING from `sessions`
    /// gone (a deleted chat) and killed. A refetch replaces the table with
    /// its first page and fills the rest page by page: a row missing then is
    /// unknown, and its engine keeps running (killing it reported an end the
    /// server never decided, and ended working children for real).
    pub sessions_complete: bool,
}

/// #EXP-1990 (transcript-grouping.json MEMBER INPUTS): what words a
/// person's message in a team agent's GROUP CHAT: the roots the synced
/// `agents` rows name as their `group_chat_id`, and the synced `users`'
/// names. Empty (a device mode without those shapes) = every input as before.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberInputs {
    group_chats: HashSet<String>,
    names: HashMap<String, String>,
}

impl MemberInputs {
    /// `sessions` = the rows this pass plans over; a root counts when its
    /// own agent's row names it (`domain::agent_settings::is_group_chat_root`).
    pub fn new<'a>(
        sessions: &[WorkItem],
        agents: impl IntoIterator<Item = &'a domain::rows::AgentDefRow>,
        users: impl IntoIterator<Item = &'a domain::rows::User>,
    ) -> Self {
        let named: HashSet<(&str, &str)> = agents
            .into_iter()
            .filter_map(|agent| Some((agent.id.as_str(), agent.group_chat_id.as_deref().filter(|id| !id.is_empty())?)))
            .collect();
        let group_chats: HashSet<String> = sessions
            .iter()
            .filter(|row| row.agent_id.as_deref().is_some_and(|agent| named.contains(&(agent, row.id.as_str()))))
            .map(|row| row.id.clone())
            .collect();
        if group_chats.is_empty() {
            return Self::default();
        }
        let names = users
            .into_iter()
            .filter_map(|user| {
                let name = user.name.as_deref().map(str::trim).filter(|name| !name.is_empty())?;
                Some((user.id.clone(), name.to_string()))
            })
            .collect();
        Self { group_chats, names }
    }

    /// `text` as `user_id`'s: the synced name, else `copy.formerMember`.
    fn word(&self, user_id: &str, text: &str) -> String {
        let name = self
            .names
            .get(user_id)
            .map_or(domain::transcript_grouping::copy().former_member.as_str(), String::as_str);
        domain::transcript_grouping::member_input(name, user_id, text)
    }
}

/// What the host must do. Ordered: kills first, then launches/resumes, then
/// deliveries and answers (each in `created_at` order).
#[derive(Debug, Clone, PartialEq)]
pub enum PickupAction {
    /// A `queued` row naming this device with no engine here: take the
    /// [`ClaimLock`], `sessions.claim`, `sessions.brief`, prepare, launch.
    Launch { session: WorkItem },
    /// A `running`/`idle` row on this device with NO engine here (the host
    /// restarted, or an agent's process exited idle) that has pending person
    /// messages: re-spawn the SAME row's agent CLI from its run record
    /// (native resume) with the first of `messages` as the seed prompt
    /// (consumed once sent); the rest are handed once it is live. FEED-129:
    /// EVERY pending message rides along (oldest first) — a wake refused
    /// for an older set is retried the moment a NEW message arrives, which
    /// the oldest alone could never show ([`LiveRegistry::refused_before`]).
    Resume { session: WorkItem, messages: Vec<WorkMessage> },
    /// EXP-1341: a PERSISTENT root (`domain::session_kind`, an agent) on
    /// this device reading `running`/`idle` with NO engine here and nothing
    /// pending (its device came back, its process is gone): [`revive_session`]
    /// resumes it from its run record with no prompt (it idles, waiting), or
    /// with no record launches it from its brief. Once per absence
    /// ([`LiveRegistry::revive_held`]).
    Revive { session: WorkItem },
    /// EXP-1374: a NON-persistent `running`/`idle` row on this device with
    /// no engine here and nothing pending whose run was INTERRUPTED mid-turn
    /// (`blocked.kind` `device_offline` | `restarted`, `blocked.resume`):
    /// [`continue_interrupted`] resumes the SAME row from its run record
    /// with [`continue_prompt`] as a device-made seed turn (nothing to
    /// consume). Once per absence ([`LiveRegistry::revive_held`]).
    Continue { session: WorkItem },
    /// Pending person messages of a LIVE session not yet handed to its
    /// engine, oldest first: `EngineSession::deliver(id, body)` each.
    Deliver { session_id: String, messages: Vec<WorkMessage> },
    /// A message handed to the engine but still unconsumed whose row is gone
    /// (`sessions.unqueue` deleted it): drop it from the engine's queue.
    Revoke { session_id: String, message_id: String },
    /// A question/plan card of a live session answered in the card
    /// (`answered_at` set): feed the answer/decision to the engine.
    Answer { session_id: String, message_id: String, question_id: String, card: serde_json::Value },
    /// EXP-1280: a TOOL-POSTED card of a live session answered in the card
    /// ([`is_answered_tool_card`]: `exponential_plan_propose` /
    /// `exponential_sessions_ask`, no open ask behind it): the answer goes
    /// in as the agent's next turn, `text` =
    /// [`domain::plan_card::answer_text`]. `approved` (a plan approval)
    /// leaves plan mode SILENTLY first; `fresh` (an approval in a fresh
    /// context) takes the turn in a fresh conversation. The row is consumed
    /// like any delivery ([`LiveEngine::deliver_answer`]).
    DeliverAnswer { session_id: String, message_id: String, text: String, approved: bool, fresh: bool },
    /// A live session whose row is `ended` or gone from the shape: kill its
    /// engine with [`KILL_OUTCOME`] (replaces the kill watch / kill poll).
    Kill { session_id: String },
    /// EXP-849: a live session whose row's `account` moved past the one its
    /// engine runs for (a person's switch, `sessions.send{sessionId,
    /// account}`): [`switch_session`] suspends it between turns and resumes
    /// the SAME row on `account`, the oldest pending message (if any) as
    /// the seed turn. Its deliveries wait for the switch.
    ///
    /// EXP-1334: an EMPTY `account` = a RECONFIGURE (the row's options moved
    /// past its engine's, [`options_delta`]): the login stays, plan mode
    /// switches live, the rest restarts the run between turns.
    Switch { session: WorkItem, account: String, messages: Vec<WorkMessage> },
    /// EXP-1252: a live engine here whose row names ANOTHER device (an
    /// agent moved in Settings): stop it with [`RELEASED_OUTCOME`] — it
    /// writes nothing to the row (one writer). NEW-1: a session's Move to
    /// device ENDS it here (a Kill) and continues it there server-side.
    Release { session_id: String },
    /// EXP-1542 (#FEED-169): a session that MOVED away from THIS device
    /// (the server's record names it the source, [`MoveRecord`]) and was
    /// not handed off yet: its branch goes to origin so the continuation
    /// there carries the work on ([`hand_off`]). `live` = its engine runs
    /// here (killed in the same pass): the run's finish pushes
    /// ([`crate::run_cleanup::mark_moved`]); else the worktree its run
    /// record names is pushed now, and kept. `move_id` = the record (`None`
    /// = a live relocation seen before its record synced).
    HandOff { session_id: String, live: bool, move_id: Option<String> },
}

/// EXP-1542: the start of the server's line in a session's conversation
/// when it moved to another device (`movedText`, `lib/sessions/move.ts`:
/// "Moved from <device> to <device>").
pub const MOVED_LINE_PREFIX: &str = "Moved from ";

/// EXP-1542 (#FEED-169): one move as the backend recorded it (the runner
/// core's; the Exponential backend reads them off its synced `events`).
pub use runner_core::backend::MoveRecord;

/// How close to its end a live row's moved line must be for
/// [`relocated_just_now`] (the server writes both in one transaction).
const RELOCATED_WINDOW_MS: i64 = 120_000;

/// EXP-1542: a LIVE engine's row ended because it was RELOCATED from this
/// device, read before the move's record synced: the row still names this
/// device, is on a branch, and its conversation holds the server's moved
/// line written with its end (within [`RELOCATED_WINDOW_MS`] of
/// `ended_at`). A session that moved HERE earlier and ended here later
/// carries an old line: never a match.
pub fn relocated_just_now(row: &WorkItem, messages: &[&WorkMessage], device_id: &str) -> bool {
    let ended_at = row.ended_at.as_deref().and_then(domain::instant::parse_instant);
    row.status_is(SESSION_STATUS_ENDED)
        && row.on_device(device_id)
        && row.branch.as_deref().is_some_and(|branch| !branch.trim().is_empty())
        && ended_at.is_some_and(|ended| {
            messages.iter().any(|m| {
                m.session_id == row.id
                    && m.author_kind.as_deref() == Some("system")
                    && m.body.as_deref().is_some_and(|body| body.starts_with(MOVED_LINE_PREFIX))
                    && m.created_at
                        .as_deref()
                        .and_then(domain::instant::parse_instant)
                        .is_some_and(|at| (ended - at).abs() <= RELOCATED_WINDOW_MS)
            })
        })
}

/// EXP-1252: [`crate::pickup::PickupAction::Release`]'s outcome
/// (`engine::RELEASED_OUTCOME`, mirrored here: `coding` cannot depend on
/// `engine`).
pub const RELEASED_OUTCOME: &str = "released";

impl PickupAction {
    /// The session the action is about.
    pub fn session_id(&self) -> &str {
        match self {
            Self::Launch { session }
            | Self::Resume { session, .. }
            | Self::Revive { session }
            | Self::Continue { session }
            | Self::Switch { session, .. } => &session.id,
            Self::Deliver { session_id, .. }
            | Self::Revoke { session_id, .. }
            | Self::Answer { session_id, .. }
            | Self::DeliverAnswer { session_id, .. }
            | Self::Kill { session_id }
            | Self::Release { session_id }
            | Self::HandOff { session_id, .. } => session_id,
        }
    }
}

/// Decide one pass. Pure.
///
/// - **Kill**: a live session whose row is `ended` or gone from the shape
///   (hosts run a pass only once their shapes are up to date, so "gone" is
///   a deletion, never a cold store).
/// - **Launch**: a `queued` row naming this device with no engine here.
/// - **Resume**: a `running`/`idle` row naming this device with no engine
///   here and a pending person message (every pending message rides along,
///   oldest first).
/// - **Revive** (EXP-1341): the same without a pending message, for a
///   PERSISTENT root only (an agent never ends: its device revives it when
///   it comes back), unless [`PickupInput::revive_held`] names it.
/// - **Continue** (EXP-1374): the same for a NON-persistent row its device
///   left mid-turn (`blocked` = an interruption with `resume: true`,
///   [`WorkItem::continue_interruption`]), unless
///   [`PickupInput::revive_held`] names it. A pending input wins (Resume:
///   its report clears the flag). EXP-2099: also any row whose usage wall
///   reset ([`PickupInput::wall_due`]).
/// - **Revoke**: a handed message whose row is gone (unqueued).
/// - **Deliver**: a live session's pending person messages not yet handed.
/// - **Answer**: an open card of a live session whose row is answered.
/// - **Switch**: a live session whose row's account moved past its engine's
///   (instead of its deliveries) — at once when the row names the login the
///   engine already runs on (the device's own report: honored, nothing
///   moves), else only with a turn to carry it: a pending message, or the
///   usage wall it continues past (an idle account-only pick waits for the
///   next message rather than seed a turn of its own).
///
/// Rows naming another device and sessions [`PickupInput::in_flight`] get
/// nothing; a killed session gets nothing else in the same pass.
pub fn plan(input: PickupInput<'_>) -> Vec<PickupAction> {
    // EXP-1458: the session → root map (and the roots' keys) the engine's
    // sealing reads, then the rows this pass may hand on OPENED: an
    // unconsumed input / answered card, or a card a live engine holds open.
    // Everything else stays as synced (and is never decrypted here).
    crate::sealing::note_sessions(input.sessions);
    let held_open: HashSet<&str> =
        input.live.values().flat_map(|view| view.open_cards.keys().map(String::as_str)).collect();
    let opened: Vec<Cow<'_, WorkMessage>> = input
        .messages
        .iter()
        .map(|m| {
            let unconsumed = m.consumed_at.as_deref().is_none_or(str::is_empty);
            if is_sealed_message(m) && (unconsumed || held_open.contains(m.id.as_str())) {
                Cow::Owned(open_for_agent(m))
            } else if unconsumed && m.seal == Some(SealState::Unreadable) {
                // #EXP-1479: a row the sync store opened in place and could
                // never read reads the locked placeholder, as a raw one does.
                Cow::Owned(WorkMessage { body: Some(crate::sealing::LOCKED_TEXT.to_string()), ..m.clone() })
            } else {
                Cow::Borrowed(m)
            }
        })
        .collect();
    let all_messages: Vec<&WorkMessage> = opened.iter().map(|m| m.as_ref()).collect();
    let rows: HashMap<&str, &WorkItem> =
        input.sessions.iter().map(|row| (row.id.as_str(), row)).collect();
    let messages: HashMap<&str, &WorkMessage> =
        all_messages.iter().map(|row| (row.id.as_str(), *row)).collect();
    // #FEED-350: pending input held for its key is said in the log (once per
    // message), so a session the server reads "Not picked up" while its
    // device waits for a key is diagnosable.
    for message in all_messages.iter().copied().filter(|m| awaits_key(m)) {
        if is_pending_input(message) || is_answered_tool_card(message) {
            note_awaiting_key(message);
        }
    }
    // session-brief.json FORWARDED ISSUES: from the first input whose issues
    // are still being fetched, nothing of that session is handed on, so its
    // messages reach the agent in the order they were sent.
    let mut held_from: HashMap<&str, &WorkMessage> = HashMap::new();
    for message in all_messages.iter().copied().filter(|m| m.awaits_issues && is_pending_input(m)) {
        let first = held_from.entry(message.session_id.as_str()).or_insert(message);
        if message_order(message, first).is_lt() {
            *first = message;
        }
    }
    let behind_held = |m: &WorkMessage| {
        held_from.get(m.session_id.as_str()).is_some_and(|first| message_order(m, first).is_ge())
    };
    // An answer counts from when it was given, not from when its card came.
    let answered_behind_held = |m: &WorkMessage| {
        let at = |stamp: &Option<String>| stamp.as_deref().and_then(domain::instant::parse_instant);
        held_from.get(m.session_id.as_str()).is_some_and(|first| match (at(&m.answered_at), at(&first.created_at)) {
            (Some(answered), Some(sent)) => answered >= sent,
            _ => message_order(m, first).is_ge(),
        })
    };
    // EXP-1329: pending INPUT — a person's message or another session's (a
    // child's report), the latter worded as its turn ([`input_text`]).
    let inputs: Vec<WorkMessage> = all_messages
        .iter()
        .copied()
        .filter(|m| is_pending_input(m) && !awaits_key(m) && !behind_held(m))
        .map(|m| WorkMessage {
            // #ARC-66: a message spoken on an ARC carries the ARC skill.
            body: Some(domain::arc_skill::with_arc_skill(
                &with_issue_brief(
                    &with_attachment_embeds(&input_text(m, input.sessions, input.member_inputs), &m.attachment_ids),
                    m.issue_brief.as_deref(),
                ),
                m.via.as_deref(),
            )),
            ..m.clone()
        })
        .collect();
    let mut pending: HashMap<&str, Vec<&WorkMessage>> = HashMap::new();
    for message in &inputs {
        pending.entry(message.session_id.as_str()).or_default().push(message);
    }
    for queue in pending.values_mut() {
        queue.sort_by(|a, b| message_order(a, b));
    }
    // EXP-1280: answered tool-posted cards, worded as the agent's next turn
    // (`domain::plan_card::answer_text`), oldest first per session.
    let answered_cards: Vec<WorkMessage> = all_messages
        .iter()
        .copied()
        .filter(|m| is_answered_tool_card(m) && !awaits_key(m) && !answered_behind_held(m))
        .map(|m| WorkMessage { body: Some(answered_card_input(m, input.member_inputs)), ..m.clone() })
        .collect();
    let mut answered: HashMap<&str, Vec<&WorkMessage>> = HashMap::new();
    for card in &answered_cards {
        answered.entry(card.session_id.as_str()).or_default().push(card);
    }
    for queue in answered.values_mut() {
        queue.sort_by(|a, b| message_order(a, b));
    }

    // #LOGS-11: each session's own open plan cards, grouped once (was a
    // scan of every message per live session).
    let mut open_plan_cards: HashMap<&str, Vec<&WorkMessage>> = HashMap::new();
    for message in all_messages.iter().copied().filter(|m| is_open_own_plan_card(m)) {
        open_plan_cards.entry(message.session_id.as_str()).or_default().push(message);
    }

    // #EXP-1909: an engine already asked to stop gets no second kill and no
    // delivery; it still counts as live (nothing starts beside it).
    let mut live_ids: Vec<&str> = input
        .live
        .iter()
        .filter(|(_, view)| !view.ending)
        .map(|(id, _)| id.as_str())
        .filter(|id| !input.in_flight.contains(*id))
        .collect();
    live_ids.sort_unstable();

    // 1. Kills.
    let mut actions = Vec::new();
    let mut killed = HashSet::new();
    for &session_id in &live_ids {
        // EXP-1252: a row naming another device is RELEASED — nothing here
        // may write it any more, not even its end.
        if rows.get(session_id).is_some_and(|row| !row.on_device(input.device_id)) {
            killed.insert(session_id);
            actions.push(PickupAction::Release { session_id: session_id.to_string() });
            continue;
        }
        // #FEED-359: a missing row is gone only once the shape is caught up.
        let gone = rows
            .get(session_id)
            .map_or(input.sessions_complete, |row| row.status_is(SESSION_STATUS_ENDED));
        if gone {
            killed.insert(session_id);
            actions.push(PickupAction::Kill { session_id: session_id.to_string() });
            // EXP-1542: it moved away from here: its run's finish hands on.
            let record = input.moves.iter().find(|m| m.session_id == session_id && m.from_device_id == input.device_id);
            let hand_off = match record {
                Some(record) => (!record.handed_off).then(|| Some(record.id.clone())),
                None => rows
                    .get(session_id)
                    .is_some_and(|row| relocated_just_now(row, &all_messages, input.device_id))
                    .then_some(None),
            };
            if let Some(move_id) = hand_off {
                actions.push(PickupAction::HandOff { session_id: session_id.to_string(), live: true, move_id });
            }
        }
    }
    // EXP-1542: every other move FROM this device not handed off yet
    // (an idle or ended session, a revived root now on the new device, a
    // run another process here holds, a restart in between): its worktree's
    // branch goes on. The record decides, never the moved line's text.
    for record in input.moves {
        if record.from_device_id == input.device_id
            && !record.handed_off
            && !killed.contains(record.session_id.as_str())
            && !input.live.contains_key(&record.session_id)
            && !input.in_flight.contains(&record.session_id)
        {
            actions.push(PickupAction::HandOff {
                session_id: record.session_id.clone(),
                live: false,
                move_id: Some(record.id.clone()),
            });
        }
    }

    // 2. Launches and resumes, oldest row first.
    let mut starts: Vec<(&WorkItem, PickupAction)> = Vec::new();
    for row in input.sessions {
        if !row.on_device(input.device_id)
            || input.live.contains_key(&row.id)
            || input.in_flight.contains(&row.id)
        {
            continue;
        }
        if row.status_is(SESSION_STATUS_QUEUED) {
            starts.push((row, PickupAction::Launch { session: row.clone() }));
        } else if row.status_is(SESSION_STATUS_RUNNING) || row.status_is(SESSION_STATUS_IDLE) {
            // EXP-1280: an answered tool card wakes its session too (its
            // engine went away while the card waited). FEED-129: the whole
            // pending set rides the Resume, inputs first, then cards.
            let mut queue: Vec<WorkMessage> = pending
                .get(row.id.as_str())
                .map(|queue| queue.iter().map(|m| (*m).clone()).collect())
                .unwrap_or_default();
            queue.extend(answered.get(row.id.as_str()).into_iter().flatten().map(|m| (*m).clone()));
            if !queue.is_empty() {
                starts.push((row, PickupAction::Resume { session: row.clone(), messages: queue }));
            } else if held_from.contains_key(row.id.as_str()) {
                // Its held message resumes it in a moment.
            } else if input.wall_due.contains(&row.id) {
                // EXP-2099: persistent or not, and whatever ran here before.
                starts.push((row, PickupAction::Continue { session: row.clone() }));
            } else if row.is_root() && row.is_persistent() && !input.revive_held.contains(&row.id) {
                starts.push((row, PickupAction::Revive { session: row.clone() }));
            } else if !row.is_persistent()
                && row.continue_interruption().is_some()
                && !input.revive_held.contains(&row.id)
            {
                starts.push((row, PickupAction::Continue { session: row.clone() }));
            }
        }
    }
    starts.sort_by(|(a, _), (b, _)| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id)));
    actions.extend(starts.into_iter().map(|(_, action)| action));

    // 3. Switches, revokes, deliveries, answers of the surviving live
    // sessions.
    let mut switches = Vec::new();
    let mut revokes = Vec::new();
    let mut deliveries: Vec<(&WorkMessage, PickupAction)> = Vec::new();
    let mut answers: Vec<(&WorkMessage, PickupAction)> = Vec::new();
    for &session_id in live_ids.iter().filter(|id| !killed.contains(*id)) {
        let view = &input.live[session_id];
        let mut handed: Vec<&String> = view.handed.iter().collect();
        handed.sort_unstable();
        // #FEED-229: a handed message an idle engine never read, still
        // pending: taken back and delivered again, in its place in the queue.
        let redeliver: HashSet<&str> = pending
            .get(session_id)
            .map(|queue| {
                queue.iter().filter(|m| view.stranded.contains(&m.id)).map(|m| m.id.as_str()).collect()
            })
            .unwrap_or_default();
        for message_id in handed {
            if !messages.contains_key(message_id.as_str()) || redeliver.contains(message_id.as_str()) {
                revokes.push(PickupAction::Revoke {
                    session_id: session_id.to_string(),
                    message_id: message_id.clone(),
                });
            }
        }
        let fresh: Vec<&WorkMessage> = pending
            .get(session_id)
            .map(|queue| {
                queue
                    .iter()
                    .copied()
                    .filter(|m| !view.handed.contains(&m.id) || redeliver.contains(m.id.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        // EXP-1280: the session's answered tool cards not handed yet.
        let cards: Vec<&WorkMessage> = answered
            .get(session_id)
            .map(|queue| {
                queue
                    .iter()
                    .copied()
                    .filter(|m| !view.handed.contains(&m.id) && !view.open_cards.contains_key(&m.id))
                    .collect()
            })
            .unwrap_or_default();
        // EXP-1280: an approval delivered this pass, or an own plan card
        // still open (unanswered, or answered and not handed): the row's
        // off-flip is the server's, never a person's — and may land first.
        let plan_card = cards.iter().any(|m| m.card.as_ref().is_some_and(card_approved))
            || open_plan_cards
                .get(session_id)
                .is_some_and(|cards| cards.iter().any(|m| !view.handed.contains(&m.id)));
        // #EXP-1383: an agent's leading `/new` is no turn a switch could
        // carry ([`switch_session`] keeps it pending for [`deliver`]'s
        // restart): planning one for it would loop on `AlreadyOn` forever.
        let carries_turn = rows.get(session_id).map_or(!fresh.is_empty(), |row| {
            fresh.first().is_some_and(|m| !(row.is_persistent() && is_new_conversation(m)))
        });
        // #FEED-336: a re-delivery is never carried by a switch: the switch
        // runs on its own thread and skips what the engine holds handed, so
        // ahead of the revoke it handed nothing and the revoke then took the
        // message back (the logs: every FEED-229 re-delivery became a
        // `reconfigure … AlreadyOn`, none a delivery). It goes as a
        // delivery, after its revoke; the switch waits for the next pass.
        let switch = rows
            .get(session_id)
            .filter(|_| redeliver.is_empty())
            .and_then(|row| switch_target(row, view, carries_turn).map(|account| (*row, account)));
        // EXP-1334: else the row's options moved past the engine's.
        let switch = switch.or_else(|| {
            rows.get(session_id)
                .filter(|row| redeliver.is_empty() && reconfigure_due(row, view, carries_turn, plan_card))
                .map(|row| (*row, String::new()))
        });
        if let Some((row, account)) = switch {
            switches.push(PickupAction::Switch {
                session: row.clone(),
                account,
                messages: fresh.into_iter().cloned().collect(),
            });
        } else if let Some(first) = fresh.first().copied() {
            deliveries.push((
                first,
                PickupAction::Deliver {
                    session_id: session_id.to_string(),
                    messages: fresh.into_iter().cloned().collect(),
                },
            ));
        }
        for (message_id, question_id) in &view.open_cards {
            let Some(row) = messages.get(message_id.as_str()).copied() else { continue };
            let (Some(_), Some(card)) = (&row.answered_at, &row.card) else { continue };
            // FEED-140: a plan the agent replaced answers nothing.
            if card_superseded(card) {
                continue;
            }
            answers.push((
                row,
                PickupAction::Answer {
                    session_id: session_id.to_string(),
                    message_id: message_id.clone(),
                    question_id: question_id.clone(),
                    card: card.clone(),
                },
            ));
        }
        for row in cards {
            let card = row.card.as_ref();
            answers.push((
                row,
                PickupAction::DeliverAnswer {
                    session_id: session_id.to_string(),
                    message_id: row.id.clone(),
                    text: row.body.clone().unwrap_or_default(),
                    approved: card.is_some_and(card_approved),
                    fresh: card.is_some_and(card_fresh),
                },
            ));
        }
    }
    deliveries.sort_by(|(a, _), (b, _)| message_order(a, b));
    answers.sort_by(|(a, _), (b, _)| message_order(a, b));
    actions.extend(switches);
    actions.extend(revokes);
    actions.extend(deliveries.into_iter().map(|(_, action)| action));
    actions.extend(answers.into_iter().map(|(_, action)| action));
    actions
}

/// #EXP-2144: this host drains for an update's restart (see
/// [`hold_turns`]).
#[cfg_attr(test, allow(dead_code))]
static TURNS_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// #EXP-2144: hold new turns back on this host (`updater::restart`'s drain),
/// or let them go again. What is held stays where it is (a queued row, an
/// unconsumed message), so the next pass, or the process after the restart,
/// starts it. Returns whether that changed.
pub fn hold_turns(hold: bool) -> bool {
    #[cfg(test)]
    return TEST_TURNS_HELD.with(|held| held.replace(hold)) != hold;
    #[cfg(not(test))]
    return TURNS_HELD.swap(hold, std::sync::atomic::Ordering::SeqCst) != hold;
}

/// Whether [`hold_turns`] holds new turns back.
pub fn turns_held() -> bool {
    #[cfg(test)]
    return TEST_TURNS_HELD.with(std::cell::Cell::get);
    #[cfg(not(test))]
    return TURNS_HELD.load(std::sync::atomic::Ordering::SeqCst);
}

// The unit tests run in parallel threads: one holding turns must not skip
// another's launch.
#[cfg(test)]
thread_local! {
    static TEST_TURNS_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl PickupAction {
    /// Would this start a turn (or reach into the running one as a steer)?
    /// An answer to an open card does not: the running turn waits for it.
    pub fn starts_turn(&self) -> bool {
        match self {
            Self::Launch { .. }
            | Self::Resume { .. }
            | Self::Revive { .. }
            | Self::Continue { .. }
            | Self::Deliver { .. }
            | Self::DeliverAnswer { .. }
            | Self::Switch { .. } => true,
            Self::Revoke { .. }
            | Self::Answer { .. }
            | Self::Kill { .. }
            | Self::Release { .. }
            | Self::HandOff { .. } => false,
        }
    }
}

/// While [`turns_held`], a pass keeps only what starts no turn.
pub fn drop_held_turns(actions: &mut Vec<PickupAction>) {
    if turns_held() {
        actions.retain(|action| !action.starts_turn());
    }
}

impl PickupAction {
    /// #EXP-2354: would this start a new engine (an agent process)? A
    /// delivery into a live one does not.
    pub fn starts_engine(&self) -> bool {
        matches!(
            self,
            Self::Launch { .. } | Self::Resume { .. } | Self::Revive { .. } | Self::Continue { .. } | Self::Switch { .. }
        )
    }
}

/// #EXP-2354 (`crate::memory_guard`): while `available` is under `floor`
/// (with the hold's hysteresis), drop every action that starts an engine:
/// the row stays queued, its messages pending, and the next pass starts it
/// once there is room. Returns the held sessions to tell now (session id,
/// [`crate::memory_guard::reason`]), each once per hold: the host posts
/// them as device replies ([`tell_memory_held`]). Nothing is ended.
pub fn hold_for_memory(
    hold: &mut crate::memory_guard::MemoryHold,
    actions: &mut Vec<PickupAction>,
    available: Option<u64>,
    floor: Option<u64>,
) -> Vec<(String, String)> {
    if !hold.update(available, floor) {
        return Vec::new();
    }
    let (Some(available), Some(floor)) = (available, floor) else { return Vec::new() };
    let mut tell = Vec::new();
    actions.retain(|action| {
        if !action.starts_engine() {
            return true;
        }
        let session = action.session_id();
        if hold.first_telling(session) {
            log::info!("pickup: session {session} waits for memory");
            tell.push((session.to_string(), crate::memory_guard::reason(available, floor)));
        }
        false
    });
    tell
}

static ROOM_FOR_TEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// #EXP-2902: for a test that starts a session through the real pass: this
/// process no longer holds starts for the disk or memory of the machine the
/// test happens to run on (GitHub's runners have less than the 30 GB floor).
#[doc(hidden)]
pub fn always_room_for_test() {
    ROOM_FOR_TEST.store(true, std::sync::atomic::Ordering::SeqCst);
}

static MEMORY_HOLD: std::sync::Mutex<Option<crate::memory_guard::MemoryHold>> = std::sync::Mutex::new(None);

/// [`hold_for_memory`] against this machine's `MemAvailable` and floor,
/// with this process's hold.
/// #EXP-2582: also holds them while the device is saturated (the last
/// doctor run's [`crate::lane_queue::last_saturated`]: [`hold_for_saturated`]).
pub fn drop_memory_held(actions: &mut Vec<PickupAction>) -> Vec<(String, String)> {
    if ROOM_FOR_TEST.load(std::sync::atomic::Ordering::SeqCst) {
        return Vec::new();
    }
    let saturated = crate::lane_queue::last_saturated().map(|reading| saturated_reason(&reading));
    let mut tell = {
        let mut told = locked(&SATURATED_TOLD);
        hold_for_saturated(told.get_or_insert_with(HashSet::new), actions, saturated.as_deref())
    };
    if !actions.iter().any(PickupAction::starts_engine) && !memory_held() {
        return tell;
    }
    let mut hold = locked(&MEMORY_HOLD);
    let hold = hold.get_or_insert_with(Default::default);
    tell.extend(hold_for_memory(hold, actions, crate::memory_guard::read_available(), crate::memory_guard::floor()));
    tell
}

/// The sessions told during this saturation (each once; a new one tells again).
static SATURATED_TOLD: std::sync::Mutex<Option<HashSet<String>>> = std::sync::Mutex::new(None);

/// #EXP-2582 (device-doctor.json `saturated`): while `reason` is set the
/// device is saturated: drop every action that starts an engine (the row
/// stays queued, its messages pending; the next pass starts it once the
/// device has room) and return the sessions to tell, each once per
/// saturation. `None` = not saturated: forget whom it told.
pub fn hold_for_saturated(told: &mut HashSet<String>, actions: &mut Vec<PickupAction>, reason: Option<&str>) -> Vec<(String, String)> {
    let Some(reason) = reason else {
        told.clear();
        return Vec::new();
    };
    let mut tell = Vec::new();
    actions.retain(|action| {
        if !action.starts_engine() {
            return true;
        }
        let session = action.session_id();
        if told.insert(session.to_string()) {
            log::info!("pickup: session {session} waits: the device is saturated");
            tell.push((session.to_string(), reason.to_string()));
        }
        false
    });
    tell
}

/// What a session held for saturation reads.
pub fn saturated_reason(reading: &crate::lane_queue::SaturatedReading) -> String {
    let detail = match reading.why {
        crate::lane_queue::lanes::Saturated::Disk => crate::device_doctor::saturated_disk(reading.free_gb, reading.floor_gb),
        crate::lane_queue::lanes::Saturated::Memory => {
            crate::device_doctor::saturated_memory(reading.slice.as_deref().unwrap_or("memory"))
        }
    };
    format!("This device is saturated ({detail}): this session starts by itself once there is room.")
}

// --- #EXP-2589: bus bursts coalesce (eagent coalesce.json) ------------------

/// How long an idle reader's bus-only queue waits after its newest line.
pub const BUS_SETTLE: std::time::Duration = std::time::Duration::from_millis(8_000);
/// The longest a bus-only queue waits after its oldest line.
pub const BUS_MAX: std::time::Duration = std::time::Duration::from_millis(30_000);

/// Who a pending line is from, as the coalescing rule reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurstAuthor {
    Person,
    Bus,
    System,
}

pub fn burst_author(message: &WorkMessage) -> BurstAuthor {
    if message.is_from_user() {
        BurstAuthor::Person
    } else if message
        .author_session_id
        .as_deref()
        .is_some_and(|from| !from.is_empty() && from != message.session_id)
    {
        BurstAuthor::Bus
    } else {
        BurstAuthor::System
    }
}

/// The instant (ms) a queue waits for, or `None` = deliver now. `lines` =
/// each pending line's author and the instant (ms) this device first saw it.
pub fn burst_hold_until(lines: &[(BurstAuthor, i64)], busy: bool, now: i64, settle: i64, max: i64) -> Option<i64> {
    if busy || lines.is_empty() || lines.iter().any(|(author, _)| *author != BurstAuthor::Bus) {
        return None;
    }
    let newest = lines.iter().map(|(_, at)| *at).max()?;
    let oldest = lines.iter().map(|(_, at)| *at).min()?;
    let until = (newest + settle).min(oldest + max);
    (now < until).then_some(until)
}

/// message id → the instant this process first saw it pending.
static BUS_SEEN: std::sync::Mutex<Option<HashMap<String, std::time::Instant>>> = std::sync::Mutex::new(None);

/// Holds every Resume and Deliver of an idle row whose queue is all bus
/// lines until its burst settles ([`burst_hold_until`]); returns how long
/// until the earliest held one is due (the host runs a pass then).
pub fn drop_bus_bursts(actions: &mut Vec<PickupAction>, rows: &[WorkItem]) -> Option<std::time::Duration> {
    let now = std::time::Instant::now();
    let mut seen = locked(&BUS_SEEN);
    let seen = seen.get_or_insert_with(HashMap::new);
    let pending: HashSet<&str> = actions
        .iter()
        .flat_map(|action| match action {
            PickupAction::Resume { messages, .. } | PickupAction::Deliver { messages, .. } => messages.iter().map(|m| m.id.as_str()).collect(),
            _ => Vec::new(),
        })
        .collect();
    // Forget what no queue holds any more (delivered, consumed).
    seen.retain(|id, _| pending.contains(id.as_str()));
    let mut next: Option<std::time::Duration> = None;
    actions.retain(|action| {
        let (session_id, messages) = match action {
            PickupAction::Resume { session, messages } => (session.id.as_str(), messages),
            PickupAction::Deliver { session_id, messages } => (session_id.as_str(), messages),
            _ => return true,
        };
        let busy = rows.iter().any(|row| row.id == session_id && row.busy);
        let lines: Vec<(BurstAuthor, i64)> = messages
            .iter()
            .map(|m| {
                let first = *seen.entry(m.id.clone()).or_insert(now);
                (burst_author(m), -(now.duration_since(first).as_millis() as i64))
            })
            .collect();
        match burst_hold_until(&lines, busy, 0, BUS_SETTLE.as_millis() as i64, BUS_MAX.as_millis() as i64) {
            Some(until) => {
                let wait = std::time::Duration::from_millis(until.max(0) as u64);
                log::debug!("pickup: session {session_id}'s bus lines wait {}ms to coalesce", wait.as_millis());
                next = Some(next.map_or(wait, |n| n.min(wait)));
                false
            }
            None => true,
        }
    });
    next
}

/// Whether the last pass held starts for memory (hosts run a pass on their
/// beat meanwhile: memory coming back moves no row).
pub fn memory_held() -> bool {
    locked(&MEMORY_HOLD).as_ref().is_some_and(|hold| hold.short) || crate::lane_queue::last_saturated().is_some()
}

/// Post [`hold_for_memory`]'s reasons into their sessions, off the caller's
/// thread (each reaches the session's parent through the bus).
pub fn tell_memory_held(sink: std::sync::Arc<dyn WorkSink>, tell: Vec<(String, String)>) {
    if tell.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("exp-memory-hold".to_string()).spawn(move || {
        for (session_id, reason) in tell {
            if let Err(err) = device_reply(&*sink, &session_id, &reason) {
                log::warn!("pickup: memory hold of session {session_id} not replied: {err}");
            }
        }
    });
}

/// #FEED-321: [`launch_queued`]'s skip while [`turns_held`]: a host draining
/// for an update claims nothing (the drop above runs at planning time; a
/// step planned before the drain began reaches its claim after it). The row
/// stays queued for the next pass or the process after the restart; hosts
/// retry it on their timer, never park it.
pub const SKIPPED_DRAINING: &str = "draining for an update";

/// #FEED-321: the longest an attempt in flight (a launch, a wake, a switch)
/// counts as STARTING for the restart (`updater::restart::Observed::
/// unresumable`). A start that hangs past it (a claim answer that never
/// came, a stuck prepare) held mint's update drain for 67 minutes with
/// nothing live; past this bound the restart may cut it (the new process
/// replies `Unstarted` for it).
pub const START_HOLD_MAX: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// #FEED-321: whether any attempt begun at `begun` still counts as starting
/// at `now` ([`START_HOLD_MAX`]). Pure.
pub fn starts_in_flight(begun: impl IntoIterator<Item = std::time::Instant>, now: std::time::Instant) -> bool {
    begun.into_iter().any(|at| now.saturating_duration_since(at) < START_HOLD_MAX)
}

/// EXP-849: the profile a live session must move to — its row names an
/// account (non-empty) that is not the one its engine was launched for.
/// The login the engine already runs on is planned at once (the switch
/// finds it [`Switched::AlreadyOn`] and honors it: the device's own
/// `sessions.report{account}` read back, never a move); a real move waits
/// for a turn to carry it (`has_messages`, or a walled row to continue).
fn switch_target(row: &WorkItem, view: &LiveView, has_messages: bool) -> Option<String> {
    let wanted = crate::agent_profiles::profile_id(row.account.as_deref());
    let honored = view.row_account.as_deref()?;
    if wanted.is_empty() || wanted == honored {
        return None;
    }
    if view.running_account.as_deref() == Some(wanted.as_str()) {
        return Some(wanted);
    }
    (has_messages || row_walled(row)).then_some(wanted)
}

/// EXP-804: the row carries a usage wall (`blocked` set, not JSON null).
fn row_walled(row: &WorkItem) -> bool {
    row.blocked.as_ref().is_some_and(|wall| !wall.is_null())
}

/// EXP-1316: the `messages.id` of the open card the engine posted for
/// `question_id` (open cards = `messages.id` → question id); the smallest id
/// when (never in practice) two carry it.
pub fn card_message_for(open_cards: &HashMap<String, String>, question_id: &str) -> Option<String> {
    open_cards
        .iter()
        .filter(|(_, question)| question.as_str() == question_id)
        .map(|(message_id, _)| message_id)
        .min()
        .cloned()
}

/// EXP-1316: write a relay-resolved card back (`sessions.resolveCard`) on
/// its own thread — idempotent server-side, never blocks the engine; a
/// failure is a log line (the card merely stays open elsewhere).
///
/// EXP-1458: a SEALED card (one this process posted or opened,
/// [`remember_sealed_card`]) is written back as `sealedCard`: the full card
/// with the answer merged in ([`answered_card`]), re-sealed, beside the
/// clear `decision` / `fresh`.
pub fn write_back_card(sink: std::sync::Arc<dyn WorkSink>, mut input: runner_core::work::AnswerInput) {
    let spawned = std::thread::Builder::new().name("resolve-card".to_string()).spawn(move || {
        if input.sealed_card.is_none() {
            match sealed_answer(&input) {
                Ok(sealed) => input.sealed_card = sealed,
                Err(why) => {
                    log::warn!("pickup: the answer to card {} is not written back: {why}", input.message_id);
                    return;
                }
            }
        }
        if let Err(err) = sink.resolve_card(&input) {
            log::warn!("pickup: resolve card {} failed: {err}", input.message_id);
        }
    });
    if let Err(err) = spawned {
        log::warn!("pickup: resolve card thread: {err}");
    }
}

/// EXP-1329: a message the device feeds its session as a turn and then
/// consumes (the server's `pendingInput`): a person's, or one another
/// SESSION posted into this one (`author_session_id`: a child's `report`
/// card, a child asking its parent) — never the session's own reply.
pub fn is_pending_input(message: &WorkMessage) -> bool {
    if !message.consumed_at.as_deref().is_none_or(str::is_empty) {
        return false;
    }
    message.is_from_user()
        || message
            .author_session_id
            .as_deref()
            .is_some_and(|from| !from.is_empty() && from != message.session_id)
}

/// EXP-1280: a card the session posted ITSELF through an Exponential tool
/// (`exponential_plan_propose` / `exponential_sessions_ask`: kind `plan` |
/// `question`, authored by the session, no `questionId` — no open ask
/// behind it) that a person answered (`answered_at`) and the device has not
/// consumed yet. Its answer is the agent's next turn
/// ([`PickupAction::DeliverAnswer`], [`answered_card_text`]).
pub fn is_answered_tool_card(message: &WorkMessage) -> bool {
    let Some(card) = message.card.as_ref() else { return false };
    matches!(message.card_kind(), Some("plan" | "question"))
        && !card_superseded(card)
        && message.answered_at.as_deref().is_some_and(|at| !at.is_empty())
        && message.consumed_at.as_deref().is_none_or(str::is_empty)
        && message.author_session_id.as_deref() == Some(message.session_id.as_str())
        && card
            .get("questionId")
            .and_then(serde_json::Value::as_str)
            .is_none_or(str::is_empty)
}

/// EXP-1280: the turn an answered tool card reaches the agent as
/// (`fixtures/plan-card.json` `answerText`).
pub fn answered_card_text(message: &WorkMessage) -> String {
    let Some(card) = message.card.as_ref() else { return String::new() };
    let text = domain::plan_card::answer_text(card);
    match card.get(crate::sealed_files::FILES_NOTE).and_then(serde_json::Value::as_str) {
        Some(note) if !note.is_empty() => format!("{text}\n\n{note}"),
        _ => text,
    }
}

/// #EXP-2119 (transcript-grouping.json MEMBER INPUTS): [`answered_card_text`]
/// as the agent gets it: in a team agent's GROUP CHAT root the member who
/// answered (the server's clear `answeredBy`; absent = a session answered)
/// words it like their message ([`input_text`]).
pub fn answered_card_input(message: &WorkMessage, members: &MemberInputs) -> String {
    let text = answered_card_text(message);
    let by = message.card.as_ref().and_then(|card| card.get("answeredBy")).and_then(serde_json::Value::as_str);
    match by.filter(|id| !id.is_empty()) {
        Some(by) if members.group_chats.contains(&message.session_id) => members.word(by, &text),
        _ => text,
    }
}

/// EXP-1280: a plan card answered `approved`.
fn card_approved(card: &serde_json::Value) -> bool {
    card.get("kind").and_then(serde_json::Value::as_str) == Some("plan")
        && card.get("decision").and_then(serde_json::Value::as_str) == Some("approved")
}

/// FEED-140: a plan card the SERVER closed because the agent posted a newer
/// plan (`fixtures/ask-dock.json` decision `superseded`). Nobody answered
/// it: it is never delivered — not as an approval, not as an answer, never
/// as a wake — and it holds no plan open.
fn card_superseded(card: &serde_json::Value) -> bool {
    card.get("kind").and_then(serde_json::Value::as_str) == Some("plan")
        && card.get("decision").and_then(serde_json::Value::as_str) == Some("superseded")
}

/// EXP-1280: a plan card approved "in a fresh context" (`card.fresh`).
fn card_fresh(card: &serde_json::Value) -> bool {
    card_approved(card) && card.get("fresh").and_then(serde_json::Value::as_bool) == Some(true)
}

/// EXP-1280: a plan card the session posted ITSELF (`exponential_plan_propose`,
/// the [`is_answered_tool_card`] shape) that the device has not consumed —
/// unanswered, or answered and not yet delivered. While one is open the
/// server's `plan_mode=false` flip belongs to its approval
/// ([`reconfigure_due`]).
fn is_open_own_plan_card(message: &WorkMessage) -> bool {
    let Some(card) = message.card.as_ref() else {
        return false;
    };
    message.card_kind() == Some("plan")
        && !card_superseded(card)
        && message.consumed_at.as_deref().is_none_or(str::is_empty)
        && message.author_session_id.as_deref() == Some(message.session_id.as_str())
        && card.get("questionId").and_then(serde_json::Value::as_str).is_none_or(str::is_empty)
}

/// EXP-1329: the text a pending input reaches the agent as. A person's
/// message is its body; a child's `report` card reads `Report from <child>
/// (session <id>, ended): <summary>` (the summary, else the body), any other
/// session input `Message from <child> (session <id>): <body>` — the id is
/// what `exponential_sessions_get` reads more from. `<child>` = its title
/// off `sessions`, else `Session`.
///
/// #EXP-1772 (transcript-grouping.json `feedInput`): a system input (a
/// message carrying an `event` card) is led by `[<key>] ` ([`input_tag`]) so
/// the raw session feed draws it as THE inline marker, not a bubble.
///
/// #EXP-1990 (transcript-grouping.json MEMBER INPUTS): in a team agent's
/// GROUP CHAT root a person's plain message (no `event`, no `action` card)
/// reads `Message from <name> (member <userId>): <body>`
/// (`domain::transcript_grouping::member_input`), `<name>` = the author's
/// synced name, else `copy.formerMember`. Only this prompt wears it: the
/// row's body is never rewritten. #FEED-312: a builtin command (`/new`) is
/// acted on, so it stays bare ([`is_new_conversation`] reads it).
pub fn input_text(message: &WorkMessage, sessions: &[WorkItem], members: &MemberInputs) -> String {
    let text = input_body_text(message, sessions);
    if let Some(key) = input_tag(message) {
        return format!("[{key}] {text}");
    }
    let author = message.author_id.as_deref().filter(|id| !id.is_empty());
    match author {
        Some(author)
            if message.is_from_user()
                && action_card(message).is_none()
                && !domain::transcript_grouping::is_steer_command(&text)
                && members.group_chats.contains(&message.session_id) =>
        {
            members.word(author, &text)
        }
        _ => text,
    }
}

/// #EXP-2069: the message's `action` card, when it carries one that reads.
fn action_card(message: &WorkMessage) -> Option<domain::chat_express::ActionCard> {
    if message.card_kind() != Some("action") {
        return None;
    }
    serde_json::from_value(message.card.clone()?).ok()
}

/// #EXP-1772: the marker key a pending input is tagged with: only a message
/// whose card is an `event` has one (`schedule` = a schedule firing, a
/// `trigger_fired` without a name; `event` = an event firing or any other
/// event; the PR lines by name; `session` = any `session_*` status line).
pub fn input_tag(message: &WorkMessage) -> Option<&'static str> {
    if message.card_kind() != Some("event") {
        return None;
    }
    let card = message.card.as_ref()?;
    let event = card.get("event").and_then(serde_json::Value::as_str).unwrap_or("");
    Some(match event {
        "trigger_fired" => {
            let named = card
                .get("name")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|name| !name.trim().is_empty());
            if named { "event" } else { "schedule" }
        }
        "pr_opened" => "pr_opened",
        "pr_merged" => "pr_merged",
        "pr_merge" => "pr_merge",
        "pr_checks" => "pr_checks",
        event if event.starts_with("session_") => "session",
        _ => "event",
    })
}

fn input_body_text(message: &WorkMessage, sessions: &[WorkItem]) -> String {
    // #EXP-2069 (`chat-express.json` `inputCases`): a pressed view's action
    // card (opened already when sealed) reaches the agent as its `[action]`
    // line, then the body.
    if let Some(card) = action_card(message) {
        return domain::chat_express::action_input(&card, message.body_text());
    }
    let body = message.body_text().trim();
    let Some(from) = message.author_session_id.as_deref().filter(|_| !message.is_from_user()) else {
        return message.body.clone().unwrap_or_default();
    };
    let card = message.card.as_ref();
    let from = card
        .and_then(|card| card.get("sessionId"))
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
        .unwrap_or(from);
    // EXP-1458: a sealed title reads opened (else its neutral fallback).
    let title = sessions.iter().find(|row| row.id == from).and_then(crate::sealing::open_session_title);
    let name = title.as_deref().map(str::trim).filter(|title| !title.is_empty()).unwrap_or("Session");
    if message.card_kind() == Some("report") {
        let summary = card
            .and_then(|card| card.get("summary"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|summary| !summary.is_empty())
            .unwrap_or(body);
        // #FEED-158: a private run's neutral report carries the bare lead as its
        // card summary and the read hint + session id in its body: read the body
        // whenever it extends the summary, never the bare `A private chat finished.`
        let summary = if body.len() > summary.len() && body.starts_with(summary) { body } else { summary };
        return format!("Report from {name} (session {from}, ended): {summary}");
    }
    format!("Message from {name} (session {from}): {body}")
}

/// FEED-180: `body` with an embed for every attachment it does not name
/// yet. A plaintext body already carries its attachments' lines (the server
/// appends them); a SEALED one cannot, so its clear `attachment_ids` become
/// `![image](/api/attachments/<id>)` embeds here, the composer's own shape,
/// which the engine localizes into `.exp-steer-images/` for the agent (a
/// non-image lands there as a file under its server filename).
pub fn with_attachment_embeds(body: &str, attachment_ids: &[String]) -> String {
    let missing: Vec<String> = attachment_ids
        .iter()
        .filter(|id| !id.is_empty() && !body.contains(&format!("/api/attachments/{id}")))
        .cloned()
        .collect();
    if missing.is_empty() {
        return body.to_string();
    }
    domain::image_message::build_steer_image_message(body, &missing)
}

/// #EXP-1584 (`fixtures/session-brief.json` `deliveryCases`): `body` with
/// the forwarded issues' section the server stamped on the message
/// (`issue_brief`: identifier, title, description), after a blank line. A
/// sealed body is opened by now, so a sealed chat's agent reads it the same.
pub fn with_issue_brief(body: &str, issue_brief: Option<&str>) -> String {
    let Some(brief) = issue_brief.map(str::trim).filter(|brief| !brief.is_empty()) else {
        return body.to_string();
    };
    match body.trim_end() {
        "" => brief.to_string(),
        text => format!("{text}\n\n{brief}"),
    }
}

fn message_order(a: &WorkMessage, b: &WorkMessage) -> std::cmp::Ordering {
    (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id))
}

// --- EXP-1458: sealed content ------------------------------------------------

/// A row whose body or card is sealed (`exp-sealed:` / `{.., sealed}`).
fn is_sealed_message(message: &WorkMessage) -> bool {
    message.body.as_deref().is_some_and(|body| body.starts_with(crate::sealing::SEALED_BODY_PREFIX))
        || message.card.as_ref().is_some_and(|card| card.get("sealed").is_some())
}

/// #EXP-1479: a row the sync store opened IN PLACE (the desktop's
/// collections, `sync::sealed::Opener`) while this install held no key for
/// its epoch yet (`noKey`): its body reads empty and its card only the clear
/// part. It is not handed on — a wake would seed an empty turn and consume
/// the person's message unread — but waits: the store re-opens it once a
/// holder wraps the key, and the next pass delivers the real text.
fn awaits_key(message: &WorkMessage) -> bool {
    message.seal == Some(SealState::Locked)
}

/// #FEED-350: how many held-for-key message ids [`note_awaiting_key`]
/// remembers (each is said once; past this the memo starts over).
const AWAITING_KEY_KEPT: usize = 1024;

static AWAITING_KEY: std::sync::Mutex<Option<HashSet<String>>> = std::sync::Mutex::new(None);

/// #FEED-350: a pending input the pickup holds because this install has no
/// key for it ([`awaits_key`]) is otherwise silent: nothing is consumed,
/// nothing is replied (a sealed tree takes no plaintext and the device has
/// no key to seal with), and the server's watchdog reads the session "Not
/// picked up". Said in the log ONCE per message, with what the key holder
/// is doing; `true` = said now.
fn note_awaiting_key(message: &WorkMessage) -> bool {
    let mut said = locked(&AWAITING_KEY);
    let said = said.get_or_insert_with(HashSet::new);
    if said.contains(&message.id) {
        return false;
    }
    if said.len() >= AWAITING_KEY_KEPT {
        said.clear();
    }
    said.insert(message.id.clone());
    let holder = if crate::sealing::service().is_some() {
        "a key holder runs (no wrap for this install yet)".to_string()
    } else if let Some(reason) = crate::sealing::holder_off_reason() {
        format!("no key holder: {}", reason.code())
    } else if crate::sealing::key_holder_missing() {
        "no key holder (it never came)".to_string()
    } else {
        "the key holder is still coming".to_string()
    };
    log::warn!(
        "pickup: session {} input {} waits for its tree key, not handed on; {holder}",
        message.session_id,
        message.id
    );
    true
}

/// The agent-facing copy of a sealed row ([`crate::sealing::open_message`]:
/// locked content reads [`crate::sealing::LOCKED_TEXT`]); an opened
/// question/plan card is remembered for its write-back.
///
/// #EXP-2086: a part that stayed shut for want of its key (`noKey`: a pass
/// right after a daemon start runs before its key holder is up, a new
/// tree's wrap lands moments later) marks the copy [`SealState::Locked`],
/// so it waits like a row the desktop's store opened in place
/// ([`awaits_key`]) and the placeholder is never handed on as the person's
/// text. Each later pass opens it again (and, with a holder, pulls the
/// tree's wraps).
fn open_for_agent(message: &WorkMessage) -> WorkMessage {
    let crate::sealing::OpenedLine { message: mut opened, no_key, card } = crate::sealing::open_line(message);
    if no_key {
        opened.seal = Some(SealState::Locked);
    }
    if let Some((card, files)) = card.filter(|_| matches!(opened.card_kind(), Some("plan" | "question"))) {
        remember_card(SealedCard { message_id: message.id.clone(), session_id: message.session_id.clone(), card, files });
    }
    opened
}

/// How many sealed cards [`remember_sealed_card`] keeps.
const SEALED_CARDS_KEPT: usize = 128;

/// A sealed card's FULL opened form.
#[derive(Clone)]
pub(crate) struct SealedCard {
    message_id: String,
    session_id: String,
    card: serde_json::Value,
    /// `None` = it has files that do not open here.
    files: Option<crate::sealing::CardFiles>,
}

/// Newest last.
static SEALED_CARDS: std::sync::Mutex<Vec<SealedCard>> = std::sync::Mutex::new(Vec::new());

/// EXP-1458: the full form of a SEALED question/plan card (the engine's
/// outbox after posting it, the pickup after opening it), so a device
/// write-back ([`write_back_card`]) can re-seal it with the answer.
pub fn remember_sealed_card(message_id: &str, session_id: &str, card: &serde_json::Value) {
    remember_card(SealedCard {
        message_id: message_id.to_string(),
        session_id: session_id.to_string(),
        card: card.clone(),
        files: Some(Default::default()),
    });
}

fn remember_card(card: SealedCard) {
    let mut cards = locked(&SEALED_CARDS);
    cards.retain(|known| known.message_id != card.message_id);
    cards.push(card);
    let excess = cards.len().saturating_sub(SEALED_CARDS_KEPT);
    cards.drain(..excess);
}

/// Sign-out: what opens their files goes too.
pub(crate) fn forget_sealed_cards() {
    locked(&SEALED_CARDS).clear();
}

pub(crate) fn sealed_card_of(message_id: &str) -> Option<SealedCard> {
    locked(&SEALED_CARDS).iter().find(|known| known.message_id == message_id).cloned()
}

/// The `sealedCard` of a device write-back, `None` when the card is not a
/// sealed one this process knows (or sealing is impossible now: the
/// plaintext answer goes as ever). A card with files keeps them; `Err` =
/// they do not open here, and the card is not written without them.
fn sealed_answer(input: &runner_core::work::AnswerInput) -> Result<Option<serde_json::Value>, &'static str> {
    // #EXP-1561: a dismiss carries no answer; the server stamps the clear
    // fields beside the envelope.
    if input.dismissed == Some(true) {
        return Ok(None);
    }
    let Some(known) = sealed_card_of(&input.message_id) else { return Ok(None) };
    let Some(answered) = answered_card(&known.card, input) else { return Ok(None) };
    let files = known.files.ok_or("its files can't be opened here")?;
    let sealed = match crate::sealing::seal_card_files_for_session(&known.session_id, &answered, &files) {
        Ok(sealed) => sealed,
        Err(err) if files.files.is_empty() => {
            log::warn!("pickup: the answer to {} could not be sealed: {err}", input.message_id);
            return Ok(None);
        }
        Err(_) => return Err("it could not be sealed with its files"),
    };
    Ok(sealed.get("sealed").is_some().then_some(sealed))
}

/// EXP-1458: the card with its answer in it, the server's `answeredCard`
/// (apps/web lib/sessions/card-answer.ts) for the card it can no longer
/// read: a question takes `answer` + `answers` (the picked labels, else the
/// free text), a plan `decision` + `fresh` + `feedback` (+ `answers`);
/// either may carry `surfaceData`. `None` = nothing to answer it with.
pub fn answered_card(card: &serde_json::Value, input: &runner_core::work::AnswerInput) -> Option<serde_json::Value> {
    use serde_json::Value;
    let picks = |labels: &[Value]| -> Vec<String> {
        labels.iter().filter_map(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
    };
    let mut out = card.as_object()?.clone();
    match card.get("kind").and_then(Value::as_str)? {
        "question" => {
            let labels = input.answers.as_ref().and_then(Value::as_array).map(|a| picks(a)).unwrap_or_default();
            let (answer, answers) = if labels.is_empty() {
                let answer = input.answer.as_deref()?.trim().to_string();
                (answer.clone(), vec![answer])
            } else {
                (labels.join(&domain::plan_card::PLAN_CARD.answer_text.joiner), labels)
            };
            out.insert("answer".into(), Value::String(answer));
            out.insert("answers".into(), serde_json::json!(answers));
        }
        "plan" => {
            let decision = input.decision.clone()?;
            let fresh = decision == "approved" && input.fresh == Some(true);
            out.insert("decision".into(), Value::String(decision));
            out.insert("fresh".into(), Value::Bool(fresh));
            let feedback = input.feedback.as_deref().map(str::trim).filter(|f| !f.is_empty());
            out.insert("feedback".into(), feedback.map_or(Value::Null, |f| Value::String(f.to_string())));
            if let Some(given) = input.answers.as_ref().and_then(Value::as_object) {
                let answers: serde_json::Map<String, Value> = given
                    .iter()
                    .filter_map(|(id, labels)| {
                        let picked = picks(labels.as_array()?);
                        (!picked.is_empty()).then(|| (id.clone(), serde_json::json!(picked)))
                    })
                    .collect();
                out.insert("answers".into(), Value::Object(answers));
            }
        }
        _ => return None,
    }
    if let Some(surface) = input.surface_data.as_ref().filter(|s| !s.is_null()) {
        out.insert("surfaceData".into(), surface.clone());
    }
    Some(Value::Object(out))
}

/// EXP-1458: the server-composed brief with every sealed body inside it
/// opened (`sessions.brief` quotes the first message's body verbatim, and
/// the server cannot read a sealed one); content this install cannot open
/// reads [`crate::sealing::LOCKED_TEXT`].
pub fn open_embedded_bodies(root_id: &str, text: &str) -> String {
    const PREFIX: &str = crate::sealing::SEALED_BODY_PREFIX;
    if !text.contains(PREFIX) {
        return text.to_string();
    }
    let token_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(PREFIX) {
        out.push_str(&rest[..at]);
        let token_rest = &rest[at + PREFIX.len()..];
        let len = token_rest.find(|c: char| !token_char(c)).unwrap_or(token_rest.len());
        let token = &rest[at..at + PREFIX.len() + len];
        let opened = crate::sealing::open_body_text(root_id, token);
        out.push_str(opened.as_deref().unwrap_or(crate::sealing::LOCKED_TEXT));
        rest = &rest[at + token.len()..];
    }
    out.push_str(rest);
    out
}

/// How long a launch waits for the tree key of a sealed first message
/// (FEED-178): a holder's pending pass runs at least every
/// `steer::seal_keys::HOLDER_PASS` (60 s).
const SEALED_REQUEST_WAIT: std::time::Duration = std::time::Duration::from_secs(75);
const SEALED_REQUEST_STEP: std::time::Duration = std::time::Duration::from_secs(3);

/// `fixtures/session-brief.json` `headings.request` / `empty`.
const BRIEF_REQUEST_HEADING: &str = "Request";
const BRIEF_EMPTY: &str = "Wait for the next message.";

/// FEED-178: the server composes the brief of a SEALED first message
/// without its text (it cannot read it) and hands the envelope back as
/// `sealedText`; this puts the opened text in as the Request, as
/// `composeBrief` would have (first section, trimmed, the same byte cut).
pub fn brief_with_request(brief: &str, request: &str) -> String {
    let request = request.trim();
    if request.is_empty() {
        return brief.to_string();
    }
    let section = format!("## {BRIEF_REQUEST_HEADING}\n\n{request}");
    let composed = match brief.trim() {
        "" | BRIEF_EMPTY => section,
        rest => format!("{section}\n\n{rest}"),
    };
    cut_to_bytes(&composed, domain::contract::SESSIONS_SEND_BRIEF_MAX_BYTES)
}

/// FEED-180 (`fixtures/session-brief.json`): the opened sealed request with
/// its attachments' lines (`sealedAttachments`) appended, each after a blank
/// line, as a plaintext body carries them.
pub fn request_with_attachments(request: &str, lines: &[String]) -> String {
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty() && !request.contains(*line))
        .collect();
    if lines.is_empty() {
        return request.to_string();
    }
    std::iter::once(request.trim_end()).filter(|text| !text.is_empty()).chain(lines).collect::<Vec<_>>().join("\n\n")
}

/// `composeBrief`'s cut: whole lines that fit in `max` UTF-8 bytes, then a
/// `…` line.
fn cut_to_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut size = "\n…".len();
    for line in text.split('\n') {
        let next = line.len() + usize::from(!kept.is_empty());
        if size + next > max {
            break;
        }
        kept.push(line);
        size += next;
    }
    format!("{}\n…", kept.join("\n"))
}

/// `sessions.brief` with its sealed bodies opened ([`open_embedded_bodies`]
/// with the session's root) and a sealed first message (`sealedText`) in
/// as its Request, waiting up to `key_wait` for the tree key (FEED-178: a
/// launch must not start an agent on a brief without its request).
fn fetch_brief_waiting(
    sink: &dyn WorkSink,
    session_id: &str,
    device_id: &str,
    key_wait: std::time::Duration,
    trpc: Option<&api::TrpcClient>,
) -> Result<runner_core::work::SessionBrief, WorkError> {
    let mut brief = sink.brief(session_id, device_id)?;
    let root = || crate::sealing::root_of(session_id).unwrap_or_else(|| session_id.to_string());
    // #EXP-2086: a pass right after a daemon start runs before its key
    // holder is up; a COMING holder is waited for (bounded,
    // `sealing::SERVICE_WAIT`) before anything sealed is opened, so the
    // request never reads the placeholder for that reason.
    let sealed_request = brief.sealed_text.as_deref().is_some_and(|t| t.starts_with(crate::sealing::SEALED_BODY_PREFIX));
    if (sealed_request || brief.brief.contains(crate::sealing::SEALED_BODY_PREFIX)) && crate::sealing::service().is_none() {
        let _ = crate::sealing::sealer();
    }
    if brief.brief.contains(crate::sealing::SEALED_BODY_PREFIX) {
        brief.brief = open_embedded_bodies(&root(), &brief.brief);
    }
    if let Some(sealed) = brief.sealed_text.as_deref().filter(|t| t.starts_with(crate::sealing::SEALED_BODY_PREFIX)) {
        let with_files = crate::sealed_files::has_files(Some(sealed), None);
        let opened = if with_files {
            let root = root();
            crate::sealing::waiting_for_key(&root, key_wait, SEALED_REQUEST_STEP, || crate::sealed_files::request_text(&root, sealed, trpc))
        } else {
            crate::sealing::open_body_text_waiting(&root(), sealed, key_wait, SEALED_REQUEST_STEP)
        };
        if opened.is_none() {
            log::warn!("pickup: the sealed request of session {session_id} stays locked on this install");
        }
        let request = opened.unwrap_or_else(|| crate::sealing::LOCKED_TEXT.to_string());
        // Its files are the ones inside it: the row's ids name none.
        let lines = if with_files { &[][..] } else { &brief.sealed_attachments[..] };
        brief.brief = brief_with_request(&brief.brief, &request_with_attachments(&request, lines));
    }
    // #EXP-2119 (AWAITS): the `empty` text is only an older device's turn.
    if brief.awaits_message {
        brief.brief.clear();
    }
    Ok(brief)
}

/// [`fetch_brief_waiting`] without waiting (a resume / wake: the brief only
/// names the issues, the request already ran).
fn fetch_brief(
    sink: &dyn WorkSink,
    session_id: &str,
    device_id: &str,
    trpc: Option<&api::TrpcClient>,
) -> Result<runner_core::work::SessionBrief, WorkError> {
    fetch_brief_waiting(sink, session_id, device_id, std::time::Duration::ZERO, trpc)
}

/// The row a launch / wake prepares from: its root noted for the engine's
/// sealing (a row that names one: a row rebuilt from a run record does
/// not), its title opened.
fn opened_launch_row(row: &WorkItem) -> WorkItem {
    if row.root_id.as_deref().is_some_and(|root| !root.is_empty()) {
        crate::sealing::note_sessions(std::slice::from_ref(row));
    }
    match row.sealed_title.as_deref().filter(|t| !t.is_empty()) {
        None => row.clone(),
        Some(_) => WorkItem { title: crate::sealing::open_session_title(row), ..row.clone() },
    }
}

/// A device-written reply (a refusal, a failed start) sealed to the
/// session's tree; #EDE-97: plaintext only into a clear tree, otherwise a
/// reply that cannot be sealed is not sent (the `Err` says why; callers log).
pub fn device_reply(sink: &dyn runner_core::RunSink, session_id: &str, text: &str) -> Result<String, String> {
    let body = crate::sealing::seal_body_for_session(session_id, text)
        .map_err(|err| format!("it could not be encrypted ({err})"))?;
    // #FEED-297: a sealed line reaches a listener in ANOTHER tree (the
    // Assistant that started this session) only as its own copy; without
    // one that listener read "A private chat replied." for every failed
    // start, never the reason. The engine's outbox does the same.
    let mut extras = runner_core::work::ReplyExtras::default();
    if body.starts_with(crate::sealing::SEALED_BODY_PREFIX) {
        match sink.listeners(session_id) {
            Ok(trees) => {
                let copies: Vec<_> =
                    trees.iter().filter_map(|tree| crate::sealing::listener_copy(tree, text)).collect();
                extras.listener_copies = (!copies.is_empty()).then_some(copies);
            }
            Err(err) => log::warn!("pickup: sessions.listeners of {session_id} failed: {err}"),
        }
    }
    sink.reply_sealed(session_id, &body, None, &extras)
        .map(|result| result.message_id)
        .map_err(|err| err.to_string())
}

/// #FEED-370: the device's own NOTICE about `session_id` (a unit it started
/// outside its run, `scope_escapes`): posted like a reply, but the bus
/// relays it to the session's parent only, never to a session that watches
/// it (a sibling parked on it was woken for each one). Same tree only: no
/// listener copies.
pub fn device_notice(sink: &dyn runner_core::RunSink, session_id: &str, text: &str) -> Result<String, String> {
    let body = crate::sealing::seal_body_for_session(session_id, text)
        .map_err(|err| format!("it could not be encrypted ({err})"))?;
    let extras = runner_core::work::ReplyExtras { notice: Some(true), ..Default::default() };
    sink.reply_sealed(session_id, &body, None, &extras)
        .map(|result| result.message_id)
        .map_err(|err| err.to_string())
}

/// #EDE-97 (`clearTree.claimCases`): after its claim the device keys a root
/// claimed without a key, unless it is a clear tree, then (the tree keyed,
/// not clear) re-seals the session's first message the server wrote in
/// clear (`sessions.resealTarget` -> `sessions.reseal`). Best-effort: a
/// failure is logged, the launch goes on. #EXP-1959 (b): a key holder still
/// coming up is waited for (`clearTree.holderWaitMs`); past that the work is
/// HELD and the session's first sealed write runs it before it posts
/// ([`crate::sealing::hold_claim`]), so the first message is re-sealed while
/// no agent reply follows it yet. BLOCKING.
fn key_and_reseal_at_claim(sink: &std::sync::Arc<dyn WorkSink>, row: &WorkItem, device_id: &str) {
    let root = row.root_id_or_self().to_string();
    if (row.is_root() && row.clear_tree) || crate::sealing::tree_clear(&root) {
        return;
    }
    if crate::sealing::sealer().is_err() {
        log::info!("pickup: no key holder at the claim of {}: its keying and re-seal wait for one", row.id);
        let (sink, held, device_id) = (std::sync::Arc::clone(sink), row.clone(), device_id.to_string());
        crate::sealing::hold_claim(&row.id, Box::new(move || key_and_reseal(&*sink, &held, &device_id)));
        return;
    }
    key_and_reseal(&**sink, row, device_id);
}

/// [`key_and_reseal_at_claim`] with a key holder up.
fn key_and_reseal(sink: &dyn WorkSink, row: &WorkItem, device_id: &str) {
    let root = row.root_id_or_self().to_string();
    // Never a clear tree here (the claim returned on one).
    let clear = false;
    if row.is_root() && crate::sealing::claim_keys(clear, row.seal_epoch.is_some() || crate::sealing::tree_keyed(&root)) {
        crate::sealing::ensure_tree_key(&row.id);
    }
    if !crate::sealing::tree_keyed(&root) {
        return;
    }
    let target = match sink.reseal_target(&row.id, device_id) {
        Ok(Some(target)) => target,
        Ok(None) => return,
        Err(err) => {
            log::info!("pickup: sessions.resealTarget of {} failed: {err}", row.id);
            return;
        }
    };
    let first_plain = !matches!(crate::sealing::parse_body_envelope(&target.body), crate::sealing::BodyEnvelope::Value(_));
    if !crate::sealing::claim_reseals(clear, first_plain) || target.body.is_empty() {
        return;
    }
    match crate::sealing::seal_body(&root, &target.body) {
        Ok(body) => {
            if let Err(err) = sink.reseal(&row.id, device_id, &target.message_id, &body) {
                log::warn!("pickup: the first message of {} was not re-sealed: {err}", row.id);
            }
        }
        Err(err) => log::warn!("pickup: the first message of {} could not be sealed: {err}", row.id),
    }
}

/// A per-session lockfile under `{data_dir}/session-claims/` held for the
/// lifetime of the session's engine in this process (inside its
/// [`LiveRegistry`] entry). A `proper-lockfile` mkdir lock
/// ([`crate::lockfile`]) with a heartbeat and a holder file, so a dead
/// holder's claim is free at once (an older build's, without the file, once
/// it is stale); taking it never waits.
pub struct ClaimLock {
    guard: crate::lockfile::LockGuard,
}

impl std::fmt::Debug for ClaimLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaimLock").field("path", &self.guard.path()).finish()
    }
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    // SAFETY: signal 0 sends nothing; an invalid pid is an errno.
    let sent = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
    sent || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Not known here: alive.
#[cfg(not(unix))]
fn process_alive(_pid: u32) -> bool {
    true
}

/// The claims directory under the data dir.
pub const CLAIMS_DIR: &str = "session-claims";

/// A live claim's heartbeat period and the age past which a dead holder's
/// claim is reclaimed.
const CLAIM_LOCK_OPTIONS: crate::lockfile::LockOptions = crate::lockfile::LockOptions {
    stale: std::time::Duration::from_secs(30),
    update: std::time::Duration::from_secs(5),
    attempts: 1,
    backoff: std::time::Duration::ZERO,
    jitter: std::time::Duration::ZERO,
};

impl ClaimLock {
    /// `{data_dir}/session-claims/<key>.lock`; `None` for an id that is not
    /// a plain path segment (server ids are untrusted here; real ones are
    /// UUIDs).
    pub fn path(data_dir: &std::path::Path, session_id: &str) -> Option<std::path::PathBuf> {
        let plain = !session_id.is_empty()
            && session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        // #EXP-2751: the claim is this process's backend's
        // (`<backend>~<id>`; bare for the primary).
        plain.then(|| data_dir.join(CLAIMS_DIR).join(format!("{}.lock", runner_core::backends::local_file_key(session_id))))
    }

    /// Take the claim without waiting: `Ok(None)` = another process holds
    /// it (it runs the session; skip).
    pub fn try_acquire(data_dir: &std::path::Path, session_id: &str) -> Result<Option<Self>, String> {
        let path = Self::path(data_dir, session_id)
            .ok_or_else(|| format!("session id {session_id:?} is not a plain path segment"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        // EXP-2130: the claim a dead (or re-exec'd) process left is taken at
        // once, unless the agent it ran is still there (the startup reap
        // clears the record): then only once it is stale, as ever.
        let agent_gone = || {
            let child = crate::run_registry::get(data_dir, session_id).and_then(|record| record.acp_child_pid);
            child.is_none_or(|pid| !process_alive(pid))
        };
        match crate::lockfile::acquire_held(&path, CLAIM_LOCK_OPTIONS, &agent_gone) {
            Ok(guard) => Ok(Some(Self { guard })),
            Err(crate::lockfile::LockError::Contended) => Ok(None),
            Err(err) => Err(format!("claim lock {}: {err}", path.display())),
        }
    }

    /// The lock was taken over (it went stale under a stalled host).
    pub fn is_compromised(&self) -> bool {
        self.guard.is_compromised()
    }
}

// ── The host-facing entry points (pinned with #EXP-1294's desktop pickup) ──
// `coding` depends on neither `engine` nor `steer` (§3.1), so the running
// engine sits behind [`LiveEngine`] (implemented for `engine::EngineSession`
// in the engine crate) and the spawn behind [`LaunchFn`].

/// A session engine running in this process.
pub trait LiveEngine: Send + Sync {
    /// Hand a person's `messages` row to the agent (idle → a new turn,
    /// mid-turn → queued/sent like a steer). The engine reports it consumed.
    fn deliver(&self, message_id: String, text: String);
    /// EXP-1896: [`Self::deliver`] for a row NO person wrote (a child's
    /// report, a CI wake, another session's message): the same turn, but it
    /// answers no Esc that aborted the run's computer use.
    fn deliver_wake(&self, message_id: String, text: String) {
        self.deliver(message_id, text);
    }
    /// #EXP-2804: [`Self::deliver`] for a person's row by another member
    /// than this device's own (a teammate in a shared session): answered
    /// like the person's, but it answers no Esc and continues no yes for
    /// the person's screen. Unless an engine tells it apart: a wake.
    fn deliver_member(&self, message_id: String, text: String) {
        self.deliver_wake(message_id, text);
    }
    /// Drop a handed-but-unconsumed message (its row was unqueued).
    fn unqueue(&self, message_id: &str);
    /// Feed an answered question/plan card to the engine's open question.
    fn answer_card(&self, question_id: &str, card: &serde_json::Value);
    /// Open question/plan cards: `messages.id` → engine question id.
    fn open_cards(&self) -> HashMap<String, String>;
    /// End the run. The engine lets a turn in flight finish first (bounded,
    /// EXP-637): an agent that ended its own session over MCP is still
    /// writing the close-out reply.
    fn kill(&self, outcome: &'static str);
    fn is_done(&self) -> bool;
    /// EXP-849: between turns (nothing in flight) — a switch waits for it.
    fn is_idle(&self) -> bool;
    /// #FEED-229: a handed message the agent has not read (the engine never
    /// reported it consumed). The default (a host that cannot tell) says no,
    /// so nothing is ever re-delivered on its account.
    fn holds_unread(&self, _message_id: &str) -> bool {
        false
    }
    /// EXP-1252: TRULY idle — between turns, no backgrounded subagent still
    /// running, no open question/plan card. A move waits for it.
    fn quiescent(&self) -> bool {
        self.is_idle() && self.open_cards().is_empty()
    }
    /// S-4: when the run last did anything (agent output, a tool call) —
    /// the idle release's clock never starts before it, so a turn that
    /// began and ended between two release beats still counts.
    fn last_activity(&self) -> Option<std::time::Instant> {
        None
    }
    /// EXP-1292: stop the PROCESS but not the session (the row idles, the
    /// run's workspace — a scratch dir included — is kept) for an immediate
    /// re-spawn of the same row on another account.
    fn suspend(&self);
    /// EXP-1280: an answered tool-posted card ([`PickupAction::DeliverAnswer`])
    /// as the agent's next turn: `approved` leaves plan mode SILENTLY first
    /// (no steered line), `fresh` takes the turn in a fresh context (claude
    /// `/clear` first). Consumed like [`Self::deliver`]. The default (a host
    /// with no plan flag) delivers it as a message.
    fn deliver_answer(&self, message_id: String, text: String, _approved: bool, _fresh: bool) {
        self.deliver(message_id, text);
    }
    /// EXP-1334: switch plan mode LIVE (a person's `sessions.configure`).
    /// EXP-1280: Exponential's flag (never the CLI's): a real move steers
    /// the agent ONE line.
    fn set_plan_mode(&self, _on: bool) {}
    /// EXP-1334: whether the run is in plan mode right now (its last
    /// `config_state` mode); `None` = unknown.
    fn plan_mode(&self) -> Option<bool> {
        None
    }
    /// EXP-1334: switch the model LIVE (the `model` config option, what
    /// `/model <alias>` does) — a person's `sessions.configure{model}`.
    fn set_model(&self, _model: &str) {}
    /// EXP-1334: the model the run is on right now (its `config_state`
    /// `model` value); `None` = unknown.
    fn model(&self) -> Option<String> {
        None
    }
    /// #EXP-2085: the background tasks (their descriptions) this run's END
    /// took down: asked after a suspend, for [`relaunch_note`].
    fn ended_background_tasks(&self) -> Vec<String> {
        Vec::new()
    }
    /// Wait up to `timeout` for the run to end; `true` = it did.
    fn wait_done(&self, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        while !self.is_done() {
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        true
    }
}

/// Spawn the engine for a prepared launch (the host's `engine::start` +
/// registration). Called by [`launch_queued`] / [`deliver_messages`].
pub type LaunchFn = std::sync::Arc<
    dyn Fn(crate::PreparedLaunch) -> Result<std::sync::Arc<dyn LiveEngine>, String> + Send + Sync,
>;

/// The live sessions of this process (shared by the host and the pickup):
/// session id → its engine, the [`ClaimLock`] it runs under, the person
/// messages handed to it and the cards already answered into it.
#[derive(Default)]
pub struct LiveRegistry {
    entries: std::sync::Mutex<HashMap<String, LiveEntry>>,
    /// Sessions whose wake was refused or failed → the pending message ids
    /// at the time, so the same set is not retried (and re-explained) every
    /// pass; a NEW message tries again at once, and (#EXP-2081) the same
    /// set again on a backoff ([`Refusal`]).
    refused: std::sync::Mutex<HashMap<String, Refusal>>,
    /// Rows this host claimed (or may have — a claim whose answer was lost)
    /// without an engine coming up yet, with the attempts so far: retried
    /// through [`LiveRegistry::retry_launches`] even once the row reads
    /// `running`, so a transient failure never strands it.
    unsettled: std::sync::Mutex<HashMap<String, (WorkItem, u32)>>,
    /// Rows whose claim the server refused for a reason the person must hear
    /// (a session limit) → the row's `updated_at` then: explained once, not
    /// re-claimed until the row changes.
    claim_refused: std::sync::Mutex<HashMap<String, Option<String>>>,
    /// Person message ids the pickup consumes itself (ones the session's
    /// previous engine handed over but could not report) — never delivered.
    consuming: std::sync::Mutex<HashSet<String>>,
    /// EXP-1341: persistent roots and their revive state in THIS process
    /// ([`LiveRegistry::revive_held`]).
    revives: std::sync::Mutex<HashMap<String, ReviveState>>,
    /// #EXP-1383: agents whose `/new` restart is in flight on its own
    /// thread — one restart per `/new`, never a second for the same one.
    restarting: std::sync::Mutex<HashSet<String>>,
    /// S-4: since when each live engine has been quiescent with nothing
    /// handed ([`LiveRegistry::release_idle`]).
    quiet_since: std::sync::Mutex<HashMap<String, std::time::Instant>>,
    /// #FEED-237: person message ids this process already acked as
    /// RECEIVED (`sessions.delivered`, [`ack_received`]): once per id, a
    /// FEED-229 re-delivery never acks again. Consumed ids leave it
    /// ([`LiveRegistry::settle_handed`]).
    acked: std::sync::Mutex<HashSet<String>>,
    /// #FEED-237: where acks go instead of the server ([`DeliveredSink`]);
    /// `None` = `sessions.delivered` off-thread.
    delivered_sink: std::sync::Mutex<Option<DeliveredSink>>,
    /// The forwarded issues' sections fetched for pending messages
    /// ([`crate::forwarded_issues`]).
    pub(crate) forwarded: crate::forwarded_issues::ForwardedIssues,
}

/// #FEED-237: a receiver of the pickup's delivery acks (session id, the
/// person message ids it just received) in place of `sessions.delivered`
/// (tests, a host that wants to observe them).
pub type DeliveredSink = std::sync::Arc<dyn Fn(&str, Vec<String>) + Send + Sync>;

/// S-4: how long a quiescent live session keeps its agent process
/// (`codingSession.idleReleaseMinutes`).
pub const IDLE_RELEASE: std::time::Duration =
    std::time::Duration::from_millis(domain::contract::CODING_SESSION_IDLE_RELEASE_MS as u64);

/// EXP-1341: one persistent root's revive state in this process. An engine
/// that ran here (launched, resumed or revived) settles it for good: once
/// per absence = once per host process, so an agent whose process exits
/// idle later waits for its next message instead of looping.
#[derive(Debug, Clone, Copy)]
struct ReviveState {
    attempts: u32,
    not_before: std::time::Instant,
    settled: bool,
    /// #EXP-1492: attempts that found the claim held by another process
    /// here ([`LiveRegistry::hold_contended`]).
    contended: u32,
}

/// #EXP-2081: a wake that was refused or failed, kept per session while
/// its messages wait: the pending ids it was tried with, the reason said in
/// the conversation (the same one is not said again for the same set), and
/// when the same set is tried again ([`refusal_backoff`]) with no new
/// message: the cause may pass by itself (a key that can be minted again,
/// a CLI that finished updating, the network).
#[derive(Debug, Clone)]
struct Refusal {
    ids: HashSet<String>,
    reason: String,
    attempts: u32,
    retry_at: std::time::Instant,
}

/// #EXP-2081: 30 s after the first refusal, doubling, at most 10 min.
fn refusal_backoff(attempts: u32) -> std::time::Duration {
    let doubled = 30u64.saturating_mul(1 << attempts.saturating_sub(1).min(8));
    std::time::Duration::from_secs(doubled.min(600))
}

/// #EXP-1492: how long a revive/continuation whose claim another process
/// of this machine holds waits before trying again, and how many tries it
/// gets before that process counts as the session's host (~5 min, the
/// re-claim grace).
const CONTENDED_RETRY: std::time::Duration = std::time::Duration::from_secs(15);
const MAX_CONTENDED_ATTEMPTS: u32 = 20;

/// EXP-1341: the wait after the n-th failed revive (30 s, 1, 2, 4 min).
fn revive_backoff(attempts: u32) -> std::time::Duration {
    std::time::Duration::from_secs(30u64 << attempts.saturating_sub(1).min(4))
}

fn locked<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct LiveEntry {
    engine: std::sync::Arc<dyn LiveEngine>,
    _claim: Option<ClaimLock>,
    handed: HashSet<String>,
    answered: HashSet<String>,
    /// [`LiveView::row_account`].
    row_account: Option<String>,
    /// [`LiveView::running_account`].
    running_account: Option<String>,
    /// [`LiveView::options`].
    options: Option<LaunchedOptions>,
    /// #FEED-229: since when the engine has been idle holding an unread
    /// handed message ([`LiveView::stranded`]).
    idle_holding_since: Option<std::time::Instant>,
    /// #FEED-333: ids this engine stranded ([`LiveView::stranded`]) that
    /// are not handed again yet.
    stranded_once: HashSet<String>,
    /// #FEED-333: ids handed to this engine AGAIN after it stranded them:
    /// one stranded a second time retires the engine
    /// ([`LiveRegistry::live_views`]).
    redelivered: HashSet<String>,
    /// [`LiveView::ending`].
    ending: bool,
}

impl LiveRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, LiveEntry>> {
        self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Register a session's engine (replacing — and releasing — any earlier
    /// entry for it). `claim` is held until the entry goes.
    pub fn insert(
        &self,
        session_id: &str,
        engine: std::sync::Arc<dyn LiveEngine>,
        claim: Option<ClaimLock>,
    ) {
        self.insert_for(session_id, engine, claim, None);
    }

    /// [`Self::insert`] naming the row account the engine was launched for
    /// ([`LiveView::row_account`]).
    pub fn insert_for(
        &self,
        session_id: &str,
        engine: std::sync::Arc<dyn LiveEngine>,
        claim: Option<ClaimLock>,
        row_account: Option<String>,
    ) {
        self.lock().insert(
            session_id.to_string(),
            LiveEntry {
                engine,
                _claim: claim,
                handed: HashSet::new(),
                answered: HashSet::new(),
                row_account,
                running_account: None,
                options: None,
                idle_holding_since: None,
                stranded_once: HashSet::new(),
                redelivered: HashSet::new(),
                ending: false,
            },
        );
        self.refused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(session_id);
        self.settle_revive(session_id);
    }

    /// EXP-1341: the persistent roots [`plan`] must not revive right now —
    /// one an engine ran for in this process, one backing off after a
    /// failed attempt, or one given up after [`MAX_LAUNCH_ATTEMPTS`].
    pub fn revive_held(&self) -> HashSet<String> {
        let now = std::time::Instant::now();
        locked(&self.revives)
            .iter()
            .filter(|(_, state)| state.settled || state.attempts >= MAX_LAUNCH_ATTEMPTS || now < state.not_before)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// EXP-2099: the sessions a usage wall's passed reset continues
    /// ([`crate::wall_resume::due`]), less the ones backing off. Its file IS
    /// the once, so a settled revive (an engine ran here) never holds it.
    /// #EXP-2335: and the sessions whose start failed for memory once their
    /// cgroup has room again ([`crate::memory_wait::due`]).
    pub fn wall_due(&self, data_dir: &std::path::Path) -> HashSet<String> {
        let mut due = crate::wall_resume::due(data_dir, eagent::wire::activity::now_unix_millis());
        due.extend(crate::memory_wait::due(data_dir));
        if !due.is_empty() {
            let now = std::time::Instant::now();
            let revives = locked(&self.revives);
            due.retain(|id| revives.get(id).is_none_or(|state| now >= state.not_before));
        }
        due
    }

    /// Count a revive attempt (the backoff starts now); returns the count.
    fn note_revive(&self, session_id: &str) -> u32 {
        let mut revives = locked(&self.revives);
        let state = revives.entry(session_id.to_string()).or_insert(ReviveState {
            attempts: 0,
            not_before: std::time::Instant::now(),
            settled: false,
            contended: 0,
        });
        state.attempts += 1;
        state.not_before = std::time::Instant::now() + revive_backoff(state.attempts);
        state.attempts
    }

    /// Never revive `session_id` again in this process.
    fn settle_revive(&self, session_id: &str) {
        locked(&self.revives)
            .entry(session_id.to_string())
            .and_modify(|state| state.settled = true)
            .or_insert(ReviveState {
                attempts: 0,
                not_before: std::time::Instant::now(),
                settled: true,
                contended: 0,
            });
    }

    /// #EXP-1492: a revive/continuation found `session_id`'s claim held by
    /// another process of this machine. That process may be the app before
    /// a self-update, its claim stale seconds later with no row change to
    /// re-plan the session: so it is held for [`CONTENDED_RETRY`] and tried
    /// again, and settled (the holder runs it) only after
    /// [`MAX_CONTENDED_ATTEMPTS`]. Returns whether it settled.
    pub fn hold_contended(&self, session_id: &str) -> bool {
        let mut revives = locked(&self.revives);
        let state = revives.entry(session_id.to_string()).or_insert(ReviveState {
            attempts: 0,
            not_before: std::time::Instant::now(),
            settled: false,
            contended: 0,
        });
        state.contended += 1;
        state.not_before = std::time::Instant::now() + CONTENDED_RETRY;
        if state.contended >= MAX_CONTENDED_ATTEMPTS {
            state.settled = true;
        }
        state.settled
    }

    pub fn get(&self, session_id: &str) -> Option<std::sync::Arc<dyn LiveEngine>> {
        self.lock().get(session_id).map(|entry| std::sync::Arc::clone(&entry.engine))
    }

    /// A RUNNING engine for the session (a done one does not count).
    pub fn contains_live(&self, session_id: &str) -> bool {
        self.lock().get(session_id).is_some_and(|entry| !entry.engine.is_done())
    }

    /// #FEED-336: the session's engine was asked to stop (a Kill, a Release,
    /// an idle release) and is not done yet: it takes nothing more.
    pub fn is_ending(&self, session_id: &str) -> bool {
        self.lock().get(session_id).is_some_and(|entry| entry.ending && !entry.engine.is_done())
    }

    /// #FEED-229: some engine here sits idle holding a handed message it
    /// has not read: a host that plans only on row changes runs a pass on
    /// its beat while this holds, so the stranded clock is looked at (and
    /// the re-delivery, #FEED-333 the retirement, happens) with nothing
    /// else moving.
    pub fn holds_unread_idle(&self) -> bool {
        self.lock().values().any(|entry| {
            !entry.ending
                && !entry.engine.is_done()
                && entry.engine.is_idle()
                && entry.handed.iter().any(|message_id| entry.engine.holds_unread(message_id))
        })
    }

    /// Drop the entry (releasing its claim) and hand back its engine.
    pub fn remove(&self, session_id: &str) -> Option<std::sync::Arc<dyn LiveEngine>> {
        self.lock().remove(session_id).map(|entry| entry.engine)
    }

    /// #EXP-1909: ask the session's engine to stop with `outcome` (a Kill, a
    /// Release), once. The entry and its claim STAY until the engine is done
    /// (a live turn gets `steer::STOP_GRACE` first): dropped at the ask, a row
    /// revived in that window got a second engine beside the first, whose end
    /// then tore the new run down. [`Self::prune`] drops it once done.
    pub fn end(&self, session_id: &str, outcome: &'static str) -> bool {
        let engine = {
            let mut entries = self.lock();
            let Some(entry) = entries.get_mut(session_id).filter(|entry| !entry.ending) else {
                return false;
            };
            entry.ending = true;
            std::sync::Arc::clone(&entry.engine)
        };
        engine.kill(outcome);
        if engine.is_done() {
            self.lock().remove(session_id);
        }
        true
    }

    /// S-4: suspend every engine that sat quiescent ([`LiveEngine::quiescent`],
    /// nothing handed, no `/new` restart in flight) for `after` — the
    /// process goes, the row idles, nothing ends and the workspace stays;
    /// the next message resumes the SAME row ([`PickupAction::Resume`]).
    /// Each host calls it on its own clock; returns the released ids.
    ///
    /// #FEED-336: a released entry is ENDING from the suspend on, like
    /// [`Self::end`]'s: until its engine is done, [`plan`] hands it nothing
    /// and starts nothing beside it, and [`deliver_messages`] refuses it
    /// ([`WakeError::Stopping`]); once done, the row's next pass resumes a
    /// NEW run with every pending message. Before, the suspending engine
    /// still read as live: a message arriving in that window was handed to
    /// a process on its way out and acked delivered, never read.
    pub fn release_idle(&self, now: std::time::Instant, after: std::time::Duration) -> Vec<String> {
        let restarting = locked(&self.restarting).clone();
        let mut entries = self.lock();
        let mut quiet_since = locked(&self.quiet_since);
        quiet_since.retain(|id, _| entries.contains_key(id));
        let mut released = Vec::new();
        for (id, entry) in entries.iter_mut() {
            let quiet = !entry.engine.is_done()
                && !entry.ending
                && entry.handed.is_empty()
                && !restarting.contains(id)
                && entry.engine.quiescent();
            if !quiet {
                quiet_since.remove(id);
                continue;
            }
            let since = quiet_since.entry(id.clone()).or_insert(now);
            if let Some(at) = entry.engine.last_activity() {
                *since = (*since).max(at.min(now));
            }
            let since = *since;
            if now.saturating_duration_since(since) >= after {
                quiet_since.remove(id);
                entry.ending = true;
                entry.engine.suspend();
                released.push(id.clone());
            }
        }
        released.sort_unstable();
        released
    }

    /// Drop every entry whose engine is done; returns their ids.
    pub fn prune(&self) -> Vec<String> {
        let mut entries = self.lock();
        let mut done: Vec<String> = entries
            .iter()
            .filter(|(_, entry)| entry.engine.is_done())
            .map(|(id, _)| id.clone())
            .collect();
        done.sort_unstable();
        for id in &done {
            entries.remove(id);
        }
        done
    }

    pub fn session_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.lock().keys().cloned().collect();
        ids.sort_unstable();
        ids
    }

    /// [`plan`]'s view of the running engines (done ones excluded — the
    /// pass treats them as gone): handed ids and the open, not yet answered
    /// cards.
    /// #LOGS-11: every message id an engine here still holds: handed (not
    /// yet seen consumed), being consumed, or an open card it posted. A
    /// host's pass snapshot must carry these rows whatever their state
    /// ([`Self::settle_handed`], a revoke, an answer).
    pub fn held_message_ids(&self) -> HashSet<String> {
        let mut ids: HashSet<String> = locked(&self.consuming).iter().cloned().collect();
        for entry in self.lock().values() {
            ids.extend(entry.handed.iter().cloned());
            ids.extend(entry.engine.open_cards().into_keys());
            ids.extend(entry.answered.iter().cloned());
        }
        ids
    }

    pub fn live_views(&self) -> HashMap<String, LiveView> {
        self.live_views_at(std::time::Instant::now())
    }

    /// [`Self::live_views`] at `now` (the #FEED-229 clock).
    fn live_views_at(&self, now: std::time::Instant) -> HashMap<String, LiveView> {
        self.lock()
            .iter_mut()
            .filter(|(_, entry)| !entry.engine.is_done())
            .map(|(id, entry)| {
                let agent_model = entry.engine.model();
                // EXP-1334: a live switch is through once the engine says it.
                if let Some(options) = entry.options.as_mut() {
                    if agent_model.is_some() && agent_model == options.model {
                        options.model_switching = false;
                    }
                }
                let mut open_cards = entry.engine.open_cards();
                open_cards.retain(|message_id, _| !entry.answered.contains(message_id));
                // #FEED-229: an idle engine still holding an unread handed
                // message never ran a turn for it.
                let unread: HashSet<String> = if entry.engine.is_idle() {
                    entry.handed.iter().filter(|id| entry.engine.holds_unread(id)).cloned().collect()
                } else {
                    HashSet::new()
                };
                let stranded = if unread.is_empty() {
                    entry.idle_holding_since = None;
                    HashSet::new()
                } else {
                    let since = *entry.idle_holding_since.get_or_insert(now);
                    if now.saturating_duration_since(since) < HANDED_IDLE_REDELIVER {
                        HashSet::new()
                    } else if unread.iter().any(|message_id| entry.redelivered.contains(message_id)) {
                        // #FEED-333: handed again and still never read: this
                        // engine does not read (its agent never started, a
                        // memory-starved start refused its first turn). It is
                        // RETIRED like an idle release (ending, suspended):
                        // once done, the row's next pass resumes a NEW run
                        // with every pending message. Re-delivering to it
                        // again stranded c1dd798f's message for over an hour.
                        log::warn!(
                            "pickup: session {id} left {} re-delivered message(s) unread again: retiring its engine for a new run",
                            unread.len()
                        );
                        entry.ending = true;
                        entry.idle_holding_since = None;
                        entry.engine.suspend();
                        HashSet::new()
                    } else {
                        log::warn!("pickup: session {id} idle with {} unread handed message(s): re-delivering", unread.len());
                        entry.stranded_once.extend(unread.iter().cloned());
                        unread
                    }
                };
                (
                    id.clone(),
                    LiveView {
                        handed: entry.handed.clone(),
                        open_cards,
                        row_account: entry.row_account.clone(),
                        running_account: entry.running_account.clone(),
                        options: entry.options.clone(),
                        agent_model,
                        stranded,
                        ending: entry.ending,
                    },
                )
            })
            .collect()
    }

    /// EXP-849: the row account the session's engine now honors (a switch
    /// that found it already there, or one it refused).
    pub fn set_row_account(&self, session_id: &str, row_account: Option<String>) {
        if let Some(entry) = self.lock().get_mut(session_id) {
            entry.row_account = row_account;
        }
    }

    /// EXP-1334: the options the session's engine honors
    /// ([`LiveView::options`]).
    pub fn set_options(&self, session_id: &str, options: Option<LaunchedOptions>) {
        if let Some(entry) = self.lock().get_mut(session_id) {
            entry.options = options;
        }
    }

    /// [`LiveView::row_account`] of a session's engine.
    fn row_account(&self, session_id: &str) -> Option<String> {
        self.lock().get(session_id).and_then(|entry| entry.row_account.clone())
    }

    /// EXP-1334: [`LiveView::options`] of a session's engine.
    pub fn options(&self, session_id: &str) -> Option<LaunchedOptions> {
        self.lock().get(session_id).and_then(|entry| entry.options.clone())
    }

    /// EXP-1334: edit the honored options in place (a live plan switch, a
    /// verified MCP pick); nothing when unknown.
    fn update_options(&self, session_id: &str, edit: impl FnOnce(&mut LaunchedOptions)) {
        if let Some(options) = self.lock().get_mut(session_id).and_then(|entry| entry.options.as_mut()) {
            edit(options);
        }
    }

    /// EXP-849: the login the session's engine actually runs on
    /// ([`LiveView::running_account`]).
    pub fn set_running_account(&self, session_id: &str, account: Option<String>) {
        if let Some(entry) = self.lock().get_mut(session_id) {
            entry.running_account = account;
        }
    }

    /// Record message ids as handed to the session's engine.
    pub fn mark_handed(&self, session_id: &str, message_ids: &[String]) {
        let mut entries = self.lock();
        if let Some(entry) = entries.get_mut(session_id) {
            entry.handed.extend(message_ids.iter().cloned());
            // #FEED-229: a (re-)delivery restarts the stranded clock.
            entry.idle_holding_since = None;
            // #FEED-333: a stranded id handed again is on its last chance.
            for message_id in message_ids {
                if entry.stranded_once.remove(message_id) {
                    entry.redelivered.insert(message_id.clone());
                }
            }
            // S-4: a message is activity, even one consumed before the next
            // release beat looks.
            locked(&self.quiet_since).remove(session_id);
        }
    }

    /// #FEED-237: route this registry's delivery acks to `sink` instead of
    /// the server.
    pub fn set_delivered_sink(&self, sink: Option<DeliveredSink>) {
        *locked(&self.delivered_sink) = sink;
    }

    /// #FEED-237: the ids of `ids` not acked yet, now marked acked.
    fn take_unacked(&self, ids: &[String]) -> Vec<String> {
        let mut acked = locked(&self.acked);
        ids.iter().filter(|id| acked.insert((*id).clone())).cloned().collect()
    }

    /// Forget a handed id (revoked).
    pub fn forget_handed(&self, session_id: &str, message_id: &str) {
        if let Some(entry) = self.lock().get_mut(session_id) {
            entry.handed.remove(message_id);
        }
    }

    /// Drop handed ids whose rows are consumed — they need no more
    /// bookkeeping (a gone row stays handed until its [`PickupAction::Revoke`]).
    pub fn settle_handed(&self, messages: &[WorkMessage]) {
        let consumed: HashSet<&str> = messages
            .iter()
            .filter(|m| m.consumed_at.is_some())
            .map(|m| m.id.as_str())
            .collect();
        if consumed.is_empty() {
            return;
        }
        for entry in self.lock().values_mut() {
            entry.handed.retain(|id| !consumed.contains(id.as_str()));
        }
        locked(&self.consuming).retain(|id| !consumed.contains(id.as_str()));
        locked(&self.acked).retain(|id| !consumed.contains(id.as_str()));
    }

    /// The pass's messages with their forwarded issues
    /// ([`crate::forwarded_issues`]): hosts [`plan`] over these and pass the
    /// asks to [`crate::forwarded_issues::ask`].
    pub fn forwarded_issues<'a>(
        &self,
        device_id: &str,
        sessions: &[WorkItem],
        messages: &'a [WorkMessage],
    ) -> crate::forwarded_issues::Settled<'a> {
        let handed = |session_id: &str, message_id: &str| {
            self.lock().get(session_id).is_some_and(|entry| entry.handed.contains(message_id))
        };
        self.forwarded.settle(device_id, sessions, messages, handed, std::time::Instant::now())
    }

    /// EXP-1334: a row that echoes the device's own model report
    /// ([`sync_agent_state`]) clears its stale mark
    /// ([`LaunchedOptions::model_reported`]): from then on a row showing the
    /// other value is a person's pick. Hosts call it with the pass's rows
    /// before [`Self::live_views`].
    pub fn settle_options(&self, sessions: &[WorkItem]) {
        let mut entries = self.lock();
        for row in sessions {
            if let Some(options) = entries.get_mut(row.id.as_str()).and_then(|entry| entry.options.as_mut()) {
                options.settle_reports(row);
            }
        }
    }

    /// EXP-1292: Launch actions for the rows this host claimed (or may have
    /// claimed) without an engine coming up — a transient brief/prepare
    /// failure, or a claim whose answer was lost — that now read `running`
    /// (or still `queued`) on this device. [`plan`] only launches `queued`
    /// rows, so hosts append these to its actions; rows ended, gone or moved
    /// elsewhere are forgotten.
    pub fn retry_launches(
        &self,
        device_id: &str,
        sessions: &[WorkItem],
        in_flight: &HashSet<String>,
    ) -> Vec<PickupAction> {
        let rows: HashMap<&str, &WorkItem> =
            sessions.iter().map(|row| (row.id.as_str(), row)).collect();
        let mut unsettled = locked(&self.unsettled);
        unsettled.retain(|id, _| {
            rows.get(id.as_str()).is_some_and(|row| {
                row.on_device(device_id)
                    && (row.status_is(SESSION_STATUS_QUEUED) || row.status_is(SESSION_STATUS_RUNNING))
            })
        });
        let mut ids: Vec<&String> = unsettled
            .keys()
            .filter(|id| !in_flight.contains(*id))
            .filter(|id| rows[id.as_str()].status_is(SESSION_STATUS_RUNNING))
            .collect();
        ids.sort_unstable();
        let live = self.lock();
        ids.into_iter()
            .filter(|id| live.get(*id).is_none_or(|entry| entry.engine.is_done()))
            .map(|id| PickupAction::Launch { session: rows[id.as_str()].clone() })
            .collect()
    }

    /// Bump a claimed row's failed attempts; returns the count.
    fn note_unsettled(&self, row: &WorkItem) -> u32 {
        let mut unsettled = locked(&self.unsettled);
        let entry = unsettled.entry(row.id.clone()).or_insert_with(|| (row.clone(), 0));
        entry.1 += 1;
        entry.1
    }

    fn is_unsettled(&self, session_id: &str) -> bool {
        locked(&self.unsettled).contains_key(session_id)
    }

    fn settle(&self, session_id: &str) {
        locked(&self.unsettled).remove(session_id);
    }

    /// EXP-1316: a relay answer (the session view, not the card) resolved
    /// `question_id` of `session_id`: the `sessions.resolveCard` input for
    /// the card this engine posted for it ([`card_message_for`] over its
    /// open cards), the card marked answered so a later pass never feeds the
    /// stamped row back. `None` = not a session of this registry, or no card
    /// carries that question (nothing to close). Read at once, before the
    /// engine resolves the question out of its open cards.
    pub fn resolve_card_input(
        &self,
        session_id: &str,
        question_id: &str,
        answer: Option<String>,
        decision: Option<String>,
        fresh: Option<bool>,
        feedback: Option<String>,
    ) -> Option<runner_core::work::AnswerInput> {
        let mut entries = self.lock();
        let entry = entries.get_mut(session_id)?;
        let message_id = card_message_for(&entry.engine.open_cards(), question_id)?;
        if !entry.answered.insert(message_id.clone()) {
            return None;
        }
        Some(runner_core::work::AnswerInput { message_id, answer, decision, fresh, feedback, ..Default::default() })
    }

    fn mark_answered(&self, session_id: &str, message_id: &str) {
        let mut entries = self.lock();
        if let Some(entry) = entries.get_mut(session_id) {
            entry.answered.insert(message_id.to_string());
            // S-4: so is an answered card.
            locked(&self.quiet_since).remove(session_id);
        }
    }

    fn handed(&self, session_id: &str) -> HashSet<String> {
        self.lock().get(session_id).map(|entry| entry.handed.clone()).unwrap_or_default()
    }

    /// Whether a wake of `session_id` with `pending` waits: the same set
    /// was refused (or failed) and its backoff has not run out. A set
    /// holding a NEW message drops the memo: it is tried, and explained,
    /// afresh.
    fn refused_before(&self, session_id: &str, pending: &[&WorkMessage]) -> bool {
        let mut refused = locked(&self.refused);
        let Some(refusal) = refused.get(session_id) else {
            return false;
        };
        if !pending.iter().all(|m| refusal.ids.contains(&m.id)) {
            refused.remove(session_id);
            return false;
        }
        std::time::Instant::now() < refusal.retry_at
    }

    /// Remember a refused or failed wake of `pending` and when it is tried
    /// again ([`refusal_backoff`], counted per unchanged set).
    fn note_refused(&self, session_id: &str, pending: &[&WorkMessage], reason: &str) {
        let mut refused = locked(&self.refused);
        let attempts = refused.get(session_id).map_or(0, |refusal| refusal.attempts) + 1;
        refused.insert(
            session_id.to_string(),
            Refusal {
                ids: pending.iter().map(|m| m.id.clone()).collect(),
                reason: reason.to_string(),
                attempts,
                retry_at: std::time::Instant::now() + refusal_backoff(attempts),
            },
        );
    }

    /// #EXP-2081: `reason` was already said for the set now retried (a
    /// backoff retry that ends the same way stays quiet).
    fn refusal_said(&self, session_id: &str, reason: &str) -> bool {
        locked(&self.refused).get(session_id).is_some_and(|refusal| refusal.reason == reason)
    }

    /// #EXP-2081: an engine came up: nothing is remembered as refused.
    fn settle_refused(&self, session_id: &str) {
        locked(&self.refused).remove(session_id);
    }

    /// Take the ids the pickup consumes itself out of `pending`: `owed`
    /// (handed by a previous engine that ended before its consume landed),
    /// plus any already being consumed. Returns the ids newly marked
    /// [`LiveRegistry::consuming`]. EXP-1292: the start's own message needs
    /// no such care — `sessions.claim` consumes it (the brief's Request
    /// carries it).
    fn take_owed(&self, pending: &mut Vec<&WorkMessage>, owed: &[String]) -> Vec<String> {
        let mut covered: Vec<String> =
            pending.iter().filter(|m| owed.contains(&m.id)).map(|m| m.id.clone()).collect();
        let mut consuming = locked(&self.consuming);
        pending.retain(|m| !covered.contains(&m.id) && !consuming.contains(&m.id));
        covered.retain(|id| consuming.insert(id.clone()));
        covered
    }
}

/// The `## Issues` section's identifiers (`- <IDENTIFIER> <title>` lines,
/// link order) — the root's linked issues as the server saw them at the
/// claim. The pickup's `issue_identifiers` read off the host's shapes can
/// lag the `sessions` row (`session_issues` / `issues` are other shapes);
/// the brief never does. The LAST heading wins: sections run Request ·
/// Action · Issues · Parent, so a person's text cannot shadow it.
pub fn brief_issue_identifiers(brief: &str) -> Vec<String> {
    brief_issues(brief).into_iter().map(|(identifier, _)| identifier).collect()
}

/// EXP-1341: [`brief_issue_identifiers`] with each line's title
/// (`- <IDENTIFIER> <title>` → `(identifier, title)`, the title trimmed):
/// what the launcher's label names a session by (`domain::session_title`).
pub fn brief_issues(brief: &str) -> Vec<(String, String)> {
    const HEADING: &str = "## Issues\n\n";
    let section = if brief.starts_with(HEADING) {
        Some(&brief[HEADING.len()..])
    } else {
        brief
            .rfind(&format!("\n{HEADING}"))
            .map(|at| &brief[at + 1 + HEADING.len()..])
    };
    let Some(section) = section else {
        return Vec::new();
    };
    section
        .lines()
        .map_while(|line| line.strip_prefix("- "))
        .filter_map(|line| {
            let line = line.trim();
            let (identifier, title) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            is_issue_identifier(identifier).then(|| (identifier.to_string(), title.trim().to_string()))
        })
        .collect()
}

/// `[A-Z0-9]+-\d+` (an issue identifier: `EXP-42`).
fn is_issue_identifier(text: &str) -> bool {
    let Some((key, number)) = text.rsplit_once('-') else {
        return false;
    };
    !key.is_empty()
        && key.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
}

/// Consume ids off-thread with a short retry ladder; `then` runs once they
/// landed (best-effort: a consume that never lands leaves the row pending,
/// and the next pass consumes it again).
fn consume_off_thread(
    deps: &PickupDeps,
    session_id: &str,
    ids: Vec<String>,
    then: impl FnOnce() + Send + 'static,
) {
    if ids.is_empty() {
        return;
    }
    let sink = std::sync::Arc::clone(&deps.coding.work);
    let session_id = session_id.to_string();
    let spawned = std::thread::Builder::new().name("exp-pickup-consume".to_string()).spawn(move || {
        for wait in CONSUME_RETRY {
            match sink.consume(&session_id, &ids) {
                Ok(()) => return then(),
                Err(err) if transient(&err) => {
                    log::debug!("pickup: consume of {ids:?} failed, retrying: {err}");
                    std::thread::sleep(wait);
                }
                Err(err) => {
                    log::warn!("pickup: consume of {ids:?} refused: {err}");
                    return then();
                }
            }
        }
        log::warn!("pickup: consume of {ids:?} for session {session_id} still failing");
    });
    if let Err(err) = spawned {
        log::warn!("pickup: consume thread failed to spawn: {err}");
    }
}

/// #FEED-237 (message-delivery.json): the pickup RECEIVED these pending
/// person messages for a session it hosts (handed to its live engine, held
/// in its queue while a turn runs, or the seed of a wake): the bubble's one
/// check (`sessions.delivered`). Once per id per process
/// ([`LiveRegistry::take_unacked`]), fire-and-forget off this thread: a
/// transient failure retries on [`CONSUME_RETRY`], a refusal (a server
/// without the procedure) is only logged — the consume stamps it anyway.
fn ack_received(deps: &PickupDeps, session_id: &str, messages: &[&WorkMessage]) {
    let ids: Vec<String> = messages
        .iter()
        .filter(|m| m.is_from_user() && m.consumed_at.as_deref().is_none_or(str::is_empty))
        .map(|m| m.id.clone())
        .collect();
    let ids = deps.live.take_unacked(&ids);
    if ids.is_empty() {
        return;
    }
    if let Some(sink) = locked(&deps.live.delivered_sink).clone() {
        return sink(session_id, ids);
    }
    let sink = std::sync::Arc::clone(&deps.coding.work);
    let session_id = session_id.to_string();
    let spawned = std::thread::Builder::new().name("exp-pickup-delivered".to_string()).spawn(move || {
        for wait in CONSUME_RETRY {
            match sink.delivered(&session_id, &ids) {
                Ok(()) => return,
                Err(err) if transient(&err) => {
                    log::debug!("pickup: delivered ack of {ids:?} failed, retrying: {err}");
                    std::thread::sleep(wait);
                }
                Err(err) => {
                    log::debug!("pickup: delivered ack of {ids:?} refused: {err}");
                    return;
                }
            }
        }
        log::warn!("pickup: delivered ack of {ids:?} for session {session_id} still failing");
    });
    if let Err(err) = spawned {
        log::warn!("pickup: delivered-ack thread failed to spawn: {err}");
    }
}

const CONSUME_RETRY: [std::time::Duration; 4] = [
    std::time::Duration::from_secs(1),
    std::time::Duration::from_secs(5),
    std::time::Duration::from_secs(15),
    std::time::Duration::from_secs(30),
];

/// A failure worth another attempt: the network, a server error, a timeout
/// or a rate limit (`engine::outbox::retryable`'s rule).
fn transient(err: &WorkError) -> bool {
    err.transient()
}

/// A prepare failure worth another attempt: git/IO (a clone or fetch over a
/// flaky network) and transient API errors; an API refusal is final.
fn prepare_transient(err: &crate::CodingError) -> bool {
    match err {
        crate::CodingError::Api(err) => matches!(err, api::ApiError::Transport { .. })
            || matches!(err, api::ApiError::Http { status, .. } if *status >= 500 || *status == 408 || *status == 429),
        _ => true,
    }
}

/// How many times a claimed row is tried before the pickup gives up on it
/// (replies why and idles it — the next message tries afresh).
pub const MAX_LAUNCH_ATTEMPTS: u32 = 5;

/// The claim's own retries (it is idempotent per device): a lost answer
/// must not leave a claimed row with nothing behind it.
const CLAIM_RETRY: [std::time::Duration; 2] =
    [std::time::Duration::from_secs(1), std::time::Duration::from_secs(3)];

/// Everything the pickup needs from its host.
#[derive(Clone)]
pub struct PickupDeps {
    pub coding: std::sync::Arc<crate::CodingDeps>,
    /// THIS host's steer device id.
    pub device_id: String,
    pub device_label: String,
    /// The host's launch defaults (layered under the row's pickers).
    pub options: crate::LaunchOptions,
    pub live: std::sync::Arc<LiveRegistry>,
    pub launch: LaunchFn,
    /// The root's linked issue identifiers in link order (session_issues ⋈
    /// issues off the host's store); empty when unknown.
    pub issue_identifiers: std::sync::Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>,
}

/// What [`launch_queued`] did.
#[derive(Debug)]
pub enum LaunchQueued {
    /// Claimed, prepared and spawned.
    Launched { session_id: String },
    /// Not ours / already live / another process holds the claim / the
    /// server refused the claim.
    Skipped { reason: &'static str },
    /// The launcher refused (doctor, ACP, token, …): the row was reported
    /// (`ended`; an agent `idle`) and the reason replied into its
    /// conversation.
    Disabled { reason: String },
}

/// Claim a `queued` row naming this device (ClaimLock → `sessions.claim` →
/// `sessions.brief` → `prepare(PrepareRequest::Session)` → `deps.launch`).
/// Blocking (network + git); hosts run it off their UI thread and keep the
/// row in their pass's `in_flight` set until it returns.
///
/// EXP-1292 failure rules, so a row never sits `running` with nothing
/// behind it and a blip never ends a chat:
/// - the claim is retried (idempotent per device); a refusal the person
///   must hear (anything but "not yours any more": 404/409) is replied
///   once and not re-claimed until the row changes;
/// - after the claim, a TRANSIENT brief/prepare failure leaves the row
///   unsettled — [`LiveRegistry::retry_launches`] relaunches it even though
///   it reads `running` — up to [`MAX_LAUNCH_ATTEMPTS`], then the reason is
///   replied and the row idles (the next message tries afresh);
/// - a brief refused with 409 = the session moved to another device after the
///   claim: skipped silently, like a lost claim;
/// - a genuine refusal (a disabled prepare, another 4xx brief, a failed spawn) is
///   replied, then a chat is reported `ended`, an agent `idle`.
pub fn launch_queued(row: &WorkItem, deps: &PickupDeps) -> Result<LaunchQueued, String> {
    let retrying = deps.live.is_unsettled(&row.id)
        && (row.status_is(SESSION_STATUS_QUEUED) || row.status_is(SESSION_STATUS_RUNNING));
    if !row.status_is(SESSION_STATUS_QUEUED) && !retrying {
        return Ok(LaunchQueued::Skipped { reason: "not queued" });
    }
    if !row.on_device(&deps.device_id) {
        return Ok(LaunchQueued::Skipped { reason: "another device" });
    }
    if deps.live.contains_live(&row.id) {
        return Ok(LaunchQueued::Skipped { reason: "already live" });
    }
    if locked(&deps.live.claim_refused).get(&row.id).is_some_and(|at| *at == row.updated_at) {
        return Ok(LaunchQueued::Skipped { reason: "claim refused" });
    }
    // #EXP-2161 (member-space.json WAITING): a space claims nothing it cannot
    // read and nothing before its own approval verified here: until the member approves it and a wrap lands, the conversation's
    // messages stay queued on the server.
    if api::member_spaces::active() {
        let epoch = row.seal_epoch.and_then(|epoch| u32::try_from(epoch).ok());
        let readable = crate::sealing::can_open_tree(row.root_id_or_self(), epoch)
            && crate::sealing::service().is_some_and(|service| service.makes_keys());
        // Under the device's low-disk floor it takes no new work either.
        let free = crate::worktree_lifecycle::free_bytes(&deps.coding.data_dir);
        if free.is_some_and(|free| free < crate::disk_alert::low_bytes(&deps.coding.data_dir)) {
            return Ok(LaunchQueued::Skipped { reason: "the disk is low" });
        }
        if !readable {
            return Ok(LaunchQueued::Skipped { reason: "waiting for its chat key" });
        }
    }
    // #FEED-321: never a claim while draining: a claim the drain holds
    // reads as a start in flight, and that holds the drain (a deadlock).
    if turns_held() {
        return Ok(LaunchQueued::Skipped { reason: SKIPPED_DRAINING });
    }
    let Some(claim) = ClaimLock::try_acquire(&deps.coding.data_dir, &row.id)? else {
        return Ok(LaunchQueued::Skipped { reason: "claimed by another process" });
    };
    // From the first claim attempt on, the row may be ours on the server.
    let attempt = deps.live.note_unsettled(row);
    // EXP-1374 (FEED-135): the last attempt's failure is said as the
    // session's reply and the row idles — the next message re-launches it
    // in full (no run record was written, so the wake is a launch).
    let gave_up = |reason: String| {
        if attempt >= MAX_LAUNCH_ATTEMPTS {
            deps.live.settle(&row.id);
            fail_start(&row.id, &reason, &[], deps);
        }
        reason
    };
    let mut waits = CLAIM_RETRY.iter();
    loop {
        match deps.coding.work.claim(&row.id, Some(&deps.device_id), None) {
            Ok(()) => break,
            Err(WorkError::Http { status, message }) if claim_refused(status) => {
                deps.live.settle(&row.id);
                log::info!("pickup: session {} not claimed ({status}): {message}", row.id);
                if !claim_lost(status) {
                    locked(&deps.live.claim_refused).insert(row.id.clone(), row.updated_at.clone());
                    let reason = format!("Couldn't start this session: {message}");
                    if let Err(err) = device_reply(&*deps.coding.work, &row.id, &reason) {
                        log::warn!("pickup: claim refusal of {} not replied: {err}", row.id);
                    }
                }
                return Ok(LaunchQueued::Skipped { reason: "claim refused" });
            }
            Err(err) => match waits.next() {
                Some(wait) if transient(&err) => std::thread::sleep(*wait),
                _ => return Err(format!("claim session {}: {err}", row.id)),
            },
        }
    }
    // EXP-1472: a root claimed without a key (a raw tRPC/MCP start) is keyed
    // now, not at its first output, so a send into it never waits long;
    // #EDE-97: never a clear root, and the server's plaintext first message
    // is re-sealed.
    key_and_reseal_at_claim(&deps.coding.work, row, &deps.device_id);
    let brief = match fetch_brief_waiting(&*deps.coding.work, &row.id, &deps.device_id, SEALED_REQUEST_WAIT, Some(&deps.coding.trpc)) {
        Ok(brief) => brief,
        Err(err) if transient(&err) => {
            return Err(gave_up(err.to_string()));
        }
        // The session moved to another device after the claim: its new device
        // starts it, so nothing is said or reported from here.
        Err(WorkError::Http { status: 409, message }) => {
            deps.live.settle(&row.id);
            log::info!("pickup: session {} left this device during its start: {message}", row.id);
            return Ok(LaunchQueued::Skipped { reason: "another device" });
        }
        Err(err) => {
            deps.live.settle(&row.id);
            let reason = format!("Couldn't start this session: {err}");
            refuse(row.is_persistent(), &row.id, &reason, false, deps);
            return Err(reason);
        }
    };
    // The brief names the root's issues as the server saw them at the
    // claim; the host's shapes may not have them yet.
    let mut issue_identifiers = brief_issue_identifiers(&brief.brief);
    if issue_identifiers.is_empty() {
        issue_identifiers = (deps.issue_identifiers)(row.root_id_or_self());
    }
    let req = SessionLaunchRequest {
        session: opened_launch_row(&row),
        brief,
        issue_identifiers,
        resume: None,
        device_label: deps.device_label.clone(),
        options: deps.options.clone(),
    };
    let prepared = crate::prepare(&PrepareRequest::Session(req), &deps.coding).map(|prepared| match prepared {
        Prepared::Ready(prepared) => Ok(prepared),
        Prepared::Disabled(reason) => Err(reason.message()),
    });
    match prepared {
        Ok(Ok(prepared)) => {
            deps.live.settle(&row.id);
            let honored = Some(crate::agent_profiles::profile_id(row.account.as_deref()));
            spawn(&row.id, row.is_persistent(), prepared, claim, false, honored, Some(row), deps)?;
            Ok(LaunchQueued::Launched { session_id: row.id.clone() })
        }
        Ok(Err(reason)) => {
            deps.live.settle(&row.id);
            refuse(row.is_persistent(), &row.id, &reason, false, deps);
            Ok(LaunchQueued::Disabled { reason })
        }
        Err(err) if prepare_transient(&err) => Err(gave_up(err.to_string())),
        // EXP-1374 (FEED-135): a failed prepare (worktree, checkout, a parent
        // branch not pushed) never ends the chat: replied, idled, and the
        // next message re-launches it.
        Err(err) => {
            deps.live.settle(&row.id);
            let reason = err.to_string();
            fail_start(&row.id, &reason, &[], deps);
            Err(start_failure(&reason))
        }
    }
}

/// EXP-1374 (FEED-135): the reply a failed start posts (it reaches the
/// parent through the bus).
pub fn start_failure(error: &str) -> String {
    match missing_base_branch(error) {
        Some(branch) => format!(
            "Could not start: its base branch `{branch}` is not on origin. Push `{branch}`, then send this session a message."
        ),
        None => format!("Could not start: {error}"),
    }
}

/// #EXP-1411: the branch git's raw `invalid reference: origin/<branch>` names:
/// no base candidate was on origin, so the worktree had nothing to be cut from.
fn missing_base_branch(error: &str) -> Option<&str> {
    let (_, rest) = error.split_once("invalid reference: origin/")?;
    rest.split_whitespace().next()
}

/// EXP-1374 (FEED-135): a start that failed AFTER the claim (worktree
/// creation, checkout, a parent branch not pushed, `.git/config` lock
/// contention) never strands the row: the error is posted as the session's
/// reply, the pending messages the attempt carried (`tried`) are consumed
/// (the parent hears the failure and sends again), and the row is reported
/// idle AND failed ([`start_failed_report`], EXP-1536): shown as failed,
/// `Couldn't start` under Needs you, never Idle. No run record exists, so
/// the NEXT message re-launches in full (prepare again: worktree + brief)
/// through [`resume_session`]'s no-record leg, and that run's first report
/// clears the flag.
fn fail_start(session_id: &str, error: &str, tried: &[String], deps: &PickupDeps) {
    log::warn!("pickup: session {session_id} failed to start: {error}");
    say_start_failed(&*deps.coding.work, session_id, &start_failure(error), Some(&deps.device_id), || {
        let tried: Vec<String> =
            tried.iter().filter(|id| locked(&deps.live.consuming).insert((*id).clone())).cloned().collect();
        if !tried.is_empty() {
            if let Err(err) = deps.coding.work.consume(session_id, &tried) {
                log::warn!("pickup: tried messages of session {session_id} not consumed yet: {err}");
                consume_off_thread(deps, session_id, tried, || {});
            }
        }
    });
}

/// #EXP-1412: how a start that never ran ends, [`fail_start`]'s and
/// [`settle_unstarted_on`]'s alike: the reason as the session's reply (which
/// wakes its listeners), `before_report`, then [`start_failed_report`].
fn say_start_failed(
    sink: &dyn WorkSink,
    session_id: &str,
    reason: &str,
    device_id: Option<&str>,
    before_report: impl FnOnce(),
) {
    if let Err(err) = device_reply(sink, session_id, reason) {
        log::warn!("pickup: start failure of session {session_id} not replied: {err}");
    }
    before_report();
    let report = start_failed_report(device_id, &crate::agent_accounts::now_iso());
    if let Err(err) = sink.report(session_id, &report) {
        log::warn!("pickup: failed start of session {session_id} not reported: {err}");
    }
}

/// EXP-1536 (FEED-168): [`fail_start`]'s report — idle, not busy, and
/// blocked `start_failed` since `now` (RFC 3339), so the session reads
/// `Couldn't start` under Needs you, never Idle. `handled`: the server says
/// no wall and sends no push (the "Could not start" reply already reached
/// the sender). Stamped with `device_id`: a stale host flags nothing.
/// EXP-1542: [`settle_unstarted_on`] reports the same flag.
pub fn start_failed_report(device_id: Option<&str>, now: &str) -> runner_core::work::SessionReport {
    runner_core::work::SessionReport {
        blocked: Some(Some(runner_core::work::BlockedInput {
            kind: "start_failed".to_string(),
            agent: String::new(),
            window: String::new(),
            resets_at: None,
            since: now.to_string(),
            handled: Some(true),
        })),
        ..crate::launcher::idle_report_on(device_id)
    }
}

/// Feed a session's pending person messages (`consumed_at` NULL, not yet
/// handed) into its live engine, oldest first; a session with NO engine here
/// (idle after a host restart, an agent whose process exited) is resumed
/// natively from its run record with the first message as the prompt. The
/// engine's consume worker calls `sessions.consume` as each one is sent.
/// Returns the delivered message ids.
///
/// `rows` may hold any messages; only this session's pending person rows
/// count. A resume takes the [`ClaimLock`] (another process holding it runs
/// the session: [`WakeError::Contended`], nothing is delivered), synthesizes
/// the row's pickers from the run record (use [`resume_session`] when the
/// row is at hand) and fetches a fresh `sessions.brief` for the
/// system-append layers. A refused resume is replied into the conversation,
/// the row reported `idle`, and not retried until a NEW message arrives.
pub fn deliver_messages(
    session_id: &str,
    rows: &[WorkMessage],
    deps: &PickupDeps,
) -> Result<Vec<String>, WakeError> {
    deliver(session_id, None, rows, deps)
}

/// [`deliver_messages`] for a [`PickupAction::Resume`]: the row is known, so
/// its CURRENT pickers (model, effort, computer use) drive the resume, and a
/// session with no run record left here (a purged record) starts afresh
/// from its brief, the messages delivered after it.
pub fn resume_session(
    row: &WorkItem,
    rows: &[WorkMessage],
    deps: &PickupDeps,
) -> Result<Vec<String>, WakeError> {
    deliver(&row.id, Some(row), rows, deps)
}

/// Why a wake ([`deliver_messages`] / [`resume_session`]) handed nothing.
///
/// `Contended` is the one a host must RETRY on a timer, never park on the
/// row: the holder may be a sibling process of this install on its way out
/// (the app that just self-updated, a daemon being replaced) whose claim
/// goes stale seconds later with no row change to re-open the plan — the
/// N-10 release chat sat idle with a pending message for that reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeError {
    /// Another process of this machine holds the session's [`ClaimLock`].
    Contended,
    /// The wake failed (network, git, the launcher); the message says how.
    Other(String),
    /// #EXP-2081: the same messages were refused (or failed) before and
    /// wait out their backoff; the host keeps its retry timer running.
    Backoff,
    /// #FEED-336: the session's engine here was asked to stop and is not
    /// done yet: nothing is handed to it; the host retries, and the retry
    /// (or the pass its exit brings) resumes a new run.
    Stopping,
}

impl std::fmt::Display for WakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Contended => write!(f, "the session is held by another process on this machine"),
            Self::Other(message) => f.write_str(message),
            Self::Backoff => write!(f, "a refused wake waits to be tried again"),
            Self::Stopping => write!(f, "the session's previous run is still stopping; it resumes once done"),
        }
    }
}

impl std::error::Error for WakeError {}

impl From<String> for WakeError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

/// #EXP-1383: the contract's `/new` steer command (`steerCommands`; the
/// engine's `adapters::NEW_CONVERSATION_COMMAND`, mirrored: `coding` cannot
/// depend on `engine`).
pub const NEW_CONVERSATION_COMMAND: &str = "/new";

/// #EXP-1383: a person's `/new` (trimmed, exactly — the transcript's
/// `dividers.new` rule).
pub fn is_new_conversation(message: &WorkMessage) -> bool {
    message.is_from_user()
        && message.body.as_deref().is_some_and(|body| body.trim() == NEW_CONVERSATION_COMMAND)
}

/// #EXP-1383: the session's run here is an agent's conversation ROOT (its
/// record's kind; a child of an agent's tree is a chat run and keeps the
/// in-process `/new`).
fn agent_root_run(deps: &PickupDeps, session_id: &str) -> bool {
    crate::run_registry::get(&deps.coding.data_dir, session_id)
        .is_some_and(|record| record.kind == crate::run_registry::RunKind::Agent)
}

/// #EXP-1383: restart an agent's live, idle engine for its `/new`, off the
/// caller's thread (a delivery to a live engine runs on the desktop's UI
/// thread): the PROCESS stops (suspended: the row idles, never ends, the
/// workspace stays), then the wake path ([`deliver`] with no engine) sees
/// the `/new` first and launches the same row fresh. A pass racing it is
/// benign: whoever takes the [`ClaimLock`] runs the same fresh launch, the
/// other finds it contended.
fn restart_agent_off_thread(
    session_id: &str,
    engine: std::sync::Arc<dyn LiveEngine>,
    rows: Vec<WorkMessage>,
    deps: &PickupDeps,
) {
    if !locked(&deps.live.restarting).insert(session_id.to_string()) {
        return;
    }
    let session_id = session_id.to_string();
    let deps = deps.clone();
    let thread_deps = deps.clone();
    let thread_session = session_id.clone();
    let spawned = std::thread::Builder::new().name("exp-pickup-restart".to_string()).spawn(move || {
        let (deps, session_id) = (thread_deps, thread_session);
        let _done = RestartDone { live: &deps.live, session_id: &session_id };
        engine.suspend();
        if !engine.wait_done(SWITCH_STOP_TIMEOUT) {
            log::warn!("pickup: session {session_id} did not stop for its /new; the next pass tries again");
            return;
        }
        // The old entry (and its claim lock) goes; the fresh run takes its own.
        if deps.live.get(&session_id).is_some_and(|live| live.is_done()) {
            deps.live.remove(&session_id);
        }
        match deliver(&session_id, None, &rows, &deps) {
            Ok(_) => log::info!("pickup: session {session_id} restarted for /new"),
            Err(err) => log::warn!("pickup: restarting session {session_id} for /new: {err}"),
        }
    });
    if let Err(err) = spawned {
        locked(&deps.live.restarting).remove(&session_id);
        log::warn!("pickup: restart thread failed to spawn: {err}");
    }
}

/// Clears a session's in-flight restart mark on every way out.
struct RestartDone<'a> {
    live: &'a LiveRegistry,
    session_id: &'a str,
}

impl Drop for RestartDone<'_> {
    fn drop(&mut self) {
        locked(&self.live.restarting).remove(self.session_id);
    }
}

fn deliver(
    session_id: &str,
    row: Option<&WorkItem>,
    rows: &[WorkMessage],
    deps: &PickupDeps,
) -> Result<Vec<String>, WakeError> {
    // EXP-1280: an answered tool card rides a Resume too (its body is the
    // answer text, [`plan`]).
    let mut pending: Vec<&WorkMessage> = rows
        .iter()
        .filter(|m| m.session_id == session_id && (is_pending_input(m) || is_answered_tool_card(m)))
        .collect();
    pending.sort_by(|a, b| message_order(a, b));
    deps.live.settle_handed(rows);

    // #FEED-336: an engine on its way out (an idle release, a kill the plan
    // raced) never takes a message: the host retries, and once it is done
    // the wake below resumes a NEW run with everything still pending.
    if deps.live.is_ending(session_id) && !pending.is_empty() {
        return Err(WakeError::Stopping);
    }
    if let Some(engine) = deps.live.get(session_id) {
        if !engine.is_done() {
            let handed = deps.live.handed(session_id);
            pending.retain(|m| !handed.contains(&m.id));
            deps.live.take_owed(&mut pending, &[]);
            // #EXP-1383: an agent's conversation takes `/new` as a RESTART
            // (a fresh launch re-fetches the brief, so changed instructions
            // apply): what came before it is handed as ever, the `/new` and
            // everything behind it wait for the engine to be between turns
            // with nothing still queued, then the restart runs off this
            // (possibly UI) thread.
            if let Some(at) = pending.iter().position(|m| is_new_conversation(m)) {
                if agent_root_run(deps, session_id) {
                    let delivered = hand(&*engine, session_id, &pending[..at], deps);
                    if at == 0 && handed.is_empty() && engine.is_idle() {
                        restart_agent_off_thread(session_id, engine, rows.to_vec(), deps);
                    }
                    return Ok(delivered);
                }
            }
            return Ok(hand(&*engine, session_id, &pending, deps));
        }
        // Its process exited (an agent idles out, a chat ended): wake it.
        deps.live.remove(session_id);
    }
    // EXP-1292: what the session's previous engine handed over but could
    // not report consumed before it ended (`engine::outbox`) is consumed —
    // never delivered again.
    let owed = crate::run_registry::get(&deps.coding.data_dir, session_id)
        .map(|record| record.pending_consumes())
        .unwrap_or_default();
    let covered = deps.live.take_owed(&mut pending, &owed);
    settle_owed(deps, session_id, covered.clone());
    let Some(first) = pending.first().copied() else {
        return Ok(covered);
    };
    if deps.live.refused_before(session_id, &pending) {
        return Err(WakeError::Backoff);
    }
    let Some(claim) = ClaimLock::try_acquire(&deps.coding.data_dir, session_id)? else {
        log::debug!("pickup: session {session_id} runs in another process");
        return Err(WakeError::Contended);
    };
    let record = crate::run_registry::get(&deps.coding.data_dir, session_id);
    // EXP-849: only a row AT HAND can ask for a switch (one rebuilt from the
    // record names the record's own login).
    let row_account = row.map(|row| row.account.clone());
    // EXP-1334: likewise only a row at hand names the options a run honors.
    let at_hand = row.is_some();
    let row = match (row, &record) {
        (Some(row), _) => row.clone(),
        (None, Some(record)) => row_from_record(record, &deps.device_id),
        (None, None) => {
            return Err(format!("session {session_id} has no engine and no run record on this device").into())
        }
    };
    // A transient failure here leaves everything as it was: the next pass
    // tries again.
    let brief = fetch_brief(&*deps.coding.work, session_id, &deps.device_id, Some(&deps.coding.trpc))
        .map_err(|err| format!("brief of session {session_id}: {err}"))?;
    let mut identifiers = (deps.issue_identifiers)(row.root_id_or_self());
    if identifiers.is_empty() {
        identifiers = brief_issue_identifiers(&brief.brief);
    }
    if identifiers.is_empty() {
        identifiers = record.as_ref().map(|r| r.issues.clone()).unwrap_or_default();
    }
    // #EXP-1383: a `/new` waking an agent's conversation (or the restart
    // the live path began) is a FRESH launch of the same row: a new CLI
    // conversation on the brief just fetched (its system append carries the
    // current instructions), seeded with NOTHING — the agent's brief would
    // replay the conversation's first message — and the `/new` row itself
    // consumed here, never sent (its divider is the message row).
    let restart = row.is_persistent() && is_new_conversation(first);
    let mut brief = brief;
    if restart {
        log::info!("pickup: session {session_id}: /new restarts the agent's conversation");
        brief.brief.clear();
    }
    // EXP-1280: a plan approved "in a fresh context" waking the session
    // starts a NEW conversation (what the live path's `/clear` does) — the
    // stored card says `fresh: true`, and so is the run it wakes.
    let fresh = restart || (is_answered_tool_card(first) && first.card.as_ref().is_some_and(card_fresh));
    let mut resume = record.map(|record| ResumeRun {
        record,
        prompt: if restart { String::new() } else { first.body.clone().unwrap_or_default() },
        message_id: (!restart).then(|| first.id.clone()),
        reconfigure: None,
        fresh,
    });
    let seeded = resume.is_some() && !restart;
    let mut options = deps.options.clone();
    // On a resume a named account is a SWITCH (EXP-849); an ordinary wake
    // keeps the recorded login — unless the row's account moved past the
    // one the run last honored (a person switched while no engine ran).
    let honored = row_account_to_honor(row_account.as_ref(), resume.as_ref().map(|r| &r.record));
    if let (Some(resume), Some(account)) = (&mut resume, &row_account) {
        options.account = match wake_account(account.as_deref(), &resume.record, deps) {
            WakeAccount::Recorded => None,
            WakeAccount::Switch(target) => Some(target),
            // A switch this machine cannot make never bricks the session: it
            // wakes on its recorded login, the reason is said ONCE — the
            // record honors the row's pick from now on (persisted at once,
            // whatever the prepare below does).
            WakeAccount::Refused(reason) => {
                log::info!("pickup: account switch of {session_id} on wake refused: {reason}");
                if let Err(err) = device_reply(&*deps.coding.work, session_id, &reason) {
                    log::warn!("pickup: switch refusal of {session_id} not replied: {err}");
                }
                honor_row_account(deps, session_id, &mut resume.record, account.as_deref());
                None
            }
        };
    }
    let req = SessionLaunchRequest {
        session: opened_launch_row(&row),
        brief,
        issue_identifiers: identifiers,
        resume,
        device_label: deps.device_label.clone(),
        options,
    };
    let persistent = row.is_persistent();
    // EXP-1374 (FEED-135): no run record = this wake is a full (re)launch;
    // its failure is a failed START — replied, the tried messages consumed,
    // the row idled, and the next message tries the launch again.
    let launching = req.resume.is_none();
    // #FEED-183: a resume the launcher failed (git, the worktree, the
    // engine) is said and shown as failed, never left plain idle.
    // #EXP-2081: said once per pending set; its messages stay pending and
    // the wake is tried again on a backoff.
    let failed = |reason: String| {
        if !deps.live.refusal_said(session_id, &reason) {
            fail_wake(session_id, &reason, deps);
        }
        deps.live.note_refused(session_id, &pending, &reason);
        reason
    };
    match crate::prepare(&PrepareRequest::Session(req), &deps.coding) {
        Ok(Prepared::Ready(prepared)) => {
            let engine =
                spawn(session_id, persistent, prepared, claim, true, honored, at_hand.then_some(&row), deps)
                    .inspect_err(|reason| deps.live.note_refused(session_id, &pending, reason))?;
            let mut delivered = covered;
            let mut rest = pending.clone();
            if seeded {
                // The seed turn IS the first message; the engine consumes it
                // via `PreparedLaunch::seed_message_id`.
                deps.live.mark_handed(session_id, std::slice::from_ref(&first.id));
                ack_received(deps, session_id, &[first]);
                delivered.push(first.id.clone());
                rest.remove(0);
            } else if restart {
                // The `/new` did its work: consumed by the pickup itself.
                if locked(&deps.live.consuming).insert(first.id.clone()) {
                    consume_off_thread(deps, session_id, vec![first.id.clone()], || {});
                }
                delivered.push(first.id.clone());
                rest.remove(0);
            }
            delivered.extend(hand(&*engine, session_id, &rest, deps));
            Ok(delivered)
        }
        // #EXP-2081: a refusal that answers the messages for good took
        // them with it (nothing to retry); one whose cause can pass by
        // itself is an error to the host, whose timer brings the retry.
        Ok(Prepared::Disabled(reason)) => match refuse_wake(persistent, session_id, &reason, &pending, deps) {
            RefusedWake::Answered => Ok(Vec::new()),
            RefusedWake::Retried(reason) => Err(WakeError::Other(reason)),
        },
        Err(err) if launching => {
            let tried: Vec<String> = pending.iter().map(|m| m.id.clone()).collect();
            fail_start(session_id, &err.to_string(), &tried, deps);
            deps.live.note_refused(session_id, &pending, &err.to_string());
            Err(WakeError::Other(start_failure(&err.to_string())))
        }
        Err(err) => Err(failed(format!("Couldn't resume this session: {err}")).into()),
    }
}

/// EXP-1341: revive a PERSISTENT root whose device came back with no
/// engine for it ([`PickupAction::Revive`]): resumed natively from its run
/// record with NO prompt (it waits idle for its next message), or with no
/// record left launched afresh from its brief (an agent's empty brief says
/// to wait). EXP-1489: a root its device cut MID-TURN (a restart for an
/// update: `blocked` = an interruption with resume) resumes with
/// [`revive_prompt`]'s continuation turn instead, so its turn is finished,
/// never silently dropped. Once per absence: a failure backs off
/// ([`LiveRegistry::revive_held`]) up to [`MAX_LAUNCH_ATTEMPTS`], then the
/// row idles and stays down until a message wakes it; a refusal idles it at
/// once (a persistent session never ends).
pub fn revive_session(row: &WorkItem, deps: &PickupDeps) -> Result<(), WakeError> {
    let session_id = row.id.as_str();
    if deps.live.contains_live(session_id) {
        deps.live.settle_revive(session_id);
        return Ok(());
    }
    let Some(claim) = ClaimLock::try_acquire(&deps.coding.data_dir, session_id)? else {
        // Another process of this machine holds it — maybe one on its way
        // out (#EXP-1492): tried again shortly, never settled at once.
        return contended(session_id, deps);
    };
    let attempt = deps.live.note_revive(session_id);
    let give_up = |reason: String| {
        log::warn!("pickup: reviving session {session_id} failed: {reason}");
        if attempt >= MAX_LAUNCH_ATTEMPTS {
            deps.live.settle_revive(session_id);
            if let Err(err) = crate::idle_session_on(&*deps.coding.work, session_id, Some(&deps.device_id)) {
                log::warn!("pickup: unrevived session {session_id} not reported: {err}");
            }
        }
        reason
    };
    let brief = fetch_brief(&*deps.coding.work, session_id, &deps.device_id, Some(&deps.coding.trpc))
        .map_err(|err| give_up(format!("brief of session {session_id}: {err}")))?;
    let record = crate::run_registry::get(&deps.coding.data_dir, session_id);
    let mut identifiers = brief_issue_identifiers(&brief.brief);
    if identifiers.is_empty() {
        identifiers = (deps.issue_identifiers)(row.root_id_or_self());
    }
    let req = SessionLaunchRequest {
        session: opened_launch_row(&row),
        brief,
        issue_identifiers: identifiers,
        resume: record.map(|record| ResumeRun {
            record,
            prompt: revive_prompt(row),
            message_id: None,
            reconfigure: None,
            fresh: false,
        }),
        device_label: deps.device_label.clone(),
        options: deps.options.clone(),
    };
    match crate::prepare(&PrepareRequest::Session(req), &deps.coding) {
        Ok(Prepared::Ready(prepared)) => {
            let honored = Some(crate::agent_profiles::profile_id(row.account.as_deref()));
            // A failed spawn is replied and the row idled (`refuse`).
            let spawned = spawn(session_id, true, prepared, claim, true, honored, Some(row), deps);
            deps.live.settle_revive(session_id);
            spawned.map(|_| log::info!("pickup: revived session {session_id}")).map_err(WakeError::from)
        }
        Ok(Prepared::Disabled(reason)) => {
            deps.live.settle_revive(session_id);
            let reason = reason.message();
            log::warn!("pickup: session {session_id} not revived: {reason}");
            if let Err(err) = crate::idle_session_on(&*deps.coding.work, session_id, Some(&deps.device_id)) {
                log::warn!("pickup: unrevived session {session_id} not reported: {err}");
            }
            Err(reason.into())
        }
        Err(err) => Err(give_up(format!("Couldn't revive this session: {err}")).into()),
    }
}

/// NEW-5: what a host's startup re-claim does with one row of its device
/// that an earlier process left behind with no engine here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReclaimStep {
    /// A pending input: [`plan`]'s Resume replays it.
    Replay,
    /// Mid-turn (`busy`): [`continue_after_restart`].
    Continue,
    /// `running` between turns: report it idle.
    Idle,
    /// Already idle: nothing to say (a persistent root is [`plan`]'s Revive).
    Waiting,
    /// EXP-1374 (FEED-135): claimed by the process that left it, never
    /// spawned (no run record here: the claim consumed its first message,
    /// the worktree or the spawn never came): [`settle_unstarted_on`] says so
    /// and idles it, so the sender learns it never ran.
    Unstarted,
}

/// FEED-153: the `recorded` input of [`reclaim_step`] — this machine holds
/// the session's run record AND that run got as far as an agent session
/// (`session/new` answered: the engine wrote its ACP / native id). A record
/// `prepare` wrote for a run whose process died before the agent ever had
/// a session (the host restarted or the spawn died mid-start) names nothing
/// to continue: the claim consumed its first message and no turn ran, so it
/// is [`ReclaimStep::Unstarted`] — said and idled — never a silent idle.
///
/// #EXP-1412: a record the retention prune dropped counts: that run did start.
pub fn reclaim_recorded(data_dir: &std::path::Path, session_id: &str) -> bool {
    crate::run_registry::get(data_dir, session_id).map_or_else(
        || crate::run_registry::was_pruned(data_dir, session_id),
        |record| run_started(&record),
    )
}

/// FEED-153: the record names an agent session (see [`reclaim_recorded`]).
pub(crate) fn run_started(record: &RunRecord) -> bool {
    let set = |id: &Option<String>| id.as_deref().is_some_and(|id| !id.trim().is_empty());
    set(&record.acp_session_id) || set(&record.agent_native_session_id)
}

/// [`ReclaimStep`] for `row` (`pending` = an input waits for it; `recorded`
/// = this machine holds its run record and that run had an agent session,
/// [`reclaim_recorded`]). Pure.
pub fn reclaim_step(row: &WorkItem, pending: bool, recorded: bool) -> ReclaimStep {
    if pending {
        ReclaimStep::Replay
    } else if !recorded && (row.busy || row.status_is(SESSION_STATUS_RUNNING)) {
        ReclaimStep::Unstarted
    } else if row.busy {
        ReclaimStep::Continue
    } else if row.status_is(SESSION_STATUS_RUNNING) {
        ReclaimStep::Idle
    } else {
        ReclaimStep::Waiting
    }
}

/// EXP-1374: the reply a [`ReclaimStep::Unstarted`] session posts.
pub const UNSTARTED_REPLY: &str = "Could not start: the runner restarted before it began. Send it a message to start it again.";

/// [`ReclaimStep::Unstarted`]: replied ([`UNSTARTED_REPLY`], waking its
/// listeners like any refusal), then reported idle AND failed
/// ([`start_failed_report`], EXP-1542): `Couldn't start` under Needs you
/// like every other failed start, never plain Idle. Stamped with THIS host's
/// device id (EXP-1252), so a stale copy of a session that moved to another
/// device idles nothing.
pub fn settle_unstarted_on(sink: &dyn WorkSink, session_id: &str, device_id: Option<&str>) {
    log::warn!("pickup: session {session_id} was claimed but never started here");
    say_start_failed(sink, session_id, UNSTARTED_REPLY, device_id, || {});
}

/// NEW-5: the continuation turn a session gets when its host restarted
/// while a turn was in flight ([`continue_after_restart`]).
pub const RESTART_CONTINUATION: &str = "The runner restarted while your last turn was in flight, so that turn was cut off. Continue where you left off.";

/// NEW-5: re-claim a session a previous process of this host left MID-TURN
/// (`busy`, no engine here, nothing pending): resumed natively from its run
/// record — the [`resume_session`] machinery — with
/// [`RESTART_CONTINUATION`] as a device-made seed turn (nothing to consume).
/// `Ok(false)` = nothing was spawned and nothing settled (no run record
/// here, or another process holds it): the caller idles the row. A refused
/// prepare or spawn is replied and the row idled ([`refuse`]).
pub fn continue_after_restart(row: &WorkItem, deps: &PickupDeps) -> Result<bool, String> {
    let session_id = row.id.as_str();
    if deps.live.contains_live(session_id) {
        return Ok(true);
    }
    let Some(record) = crate::run_registry::get(&deps.coding.data_dir, session_id) else {
        return Ok(false);
    };
    let Some(claim) = ClaimLock::try_acquire(&deps.coding.data_dir, session_id)? else {
        return Ok(false);
    };
    let brief = fetch_brief(&*deps.coding.work, session_id, &deps.device_id, Some(&deps.coding.trpc))
        .map_err(|err| format!("brief of session {session_id}: {err}"))?;
    // #EXP-1406: as [`continue_interrupted`]'s: the caller idles the row.
    if !crate::continue_attempts::note(&deps.coding.data_dir, session_id) {
        log::warn!("pickup: session {session_id} was continued too often lately — not continued");
        return Ok(false);
    }
    spawn_continuation(row, record, claim, brief, RESTART_CONTINUATION.to_string(), deps).map(|()| true)
}

/// EXP-1374: the seed turn of a [`PickupAction::Continue`] — `kind` is the
/// row's `blocked.kind` (`device_offline` | `restarted`).
pub fn continue_prompt(kind: &str) -> String {
    let reason = if kind == "device_offline" { "device offline" } else { "runner restarted" };
    format!("Your run was interrupted ({reason}) and continues now. Pick up exactly where you left off.")
}

/// EXP-1489: the seed turn a [`revive_session`] resumes a persistent root
/// with — empty (it idles, waiting) unless the root was cut mid-turn
/// ([`WorkItem::continue_interruption`]): then [`continue_prompt`].
pub fn revive_prompt(row: &WorkItem) -> String {
    row.continue_interruption().map(continue_prompt).unwrap_or_default()
}

/// EXP-1374: [`PickupAction::Continue`] — resume an interrupted mid-turn
/// run from its run record (same worktree/branch, native CLI resume) with
/// [`continue_prompt`] as the seed turn. Once per absence: an engine that
/// comes up settles it ([`LiveRegistry::insert_for`]); a transient failure
/// (the brief) backs off like a revive; no run record here leaves the row
/// alone (the server's `resumeMinutes` rule hands it to a person); a
/// refused prepare or spawn is replied and the row idled ([`refuse`]).
pub fn continue_interrupted(row: &WorkItem, deps: &PickupDeps) -> Result<(), WakeError> {
    let session_id = row.id.as_str();
    if deps.live.contains_live(session_id) {
        deps.live.settle_revive(session_id);
        return Ok(());
    }
    // EXP-2099: a passed wall reset goes first (its file is taken by any
    // turn, so it can never be continued a second time).
    if crate::wall_resume::due(&deps.coding.data_dir, eagent::wire::activity::now_unix_millis()).contains(session_id) {
        return continue_walled(row, deps);
    }
    // #EXP-2335: a start memory refused goes again once there is room.
    if crate::memory_wait::get(&deps.coding.data_dir, session_id).is_some()
        && crate::memory_wait::due(&deps.coding.data_dir).contains(session_id)
    {
        return continue_memory_waited(row, deps);
    }
    let Some(kind) = row.continue_interruption() else {
        return Ok(());
    };
    let Some(record) = crate::run_registry::get(&deps.coding.data_dir, session_id) else {
        deps.live.settle_revive(session_id);
        log::info!("pickup: interrupted session {session_id} has no run record here — not continued");
        return Ok(());
    };
    let Some(claim) = ClaimLock::try_acquire(&deps.coding.data_dir, session_id)? else {
        // #EXP-1492: as a revive's — the holder may be on its way out.
        return contended(session_id, deps);
    };
    let attempt = deps.live.note_revive(session_id);
    let brief = match fetch_brief(&*deps.coding.work, session_id, &deps.device_id, Some(&deps.coding.trpc)) {
        Ok(brief) => brief,
        Err(err) => {
            if attempt >= MAX_LAUNCH_ATTEMPTS {
                deps.live.settle_revive(session_id);
            }
            return Err(format!("brief of session {session_id}: {err}").into());
        }
    };
    // Settled before the spawn: a refusal is replied and idled, never
    // retried; a spawned engine settles it anyway.
    deps.live.settle_revive(session_id);
    // #EXP-1406: the settle above dies with this process. A Continue that
    // takes the daemon down must not loop across restarts: past the cap the
    // row is left alone (the server's `resumeMinutes` rule hands it to a person).
    if !crate::continue_attempts::note(&deps.coding.data_dir, session_id) {
        log::warn!("pickup: interrupted session {session_id} was continued too often lately — not continued");
        return Ok(());
    }
    spawn_continuation(row, record, claim, brief, continue_prompt(kind), deps)
        .map(|()| log::info!("pickup: continued interrupted session {session_id} ({kind})"))
        .map_err(WakeError::from)
}

/// EXP-2099: resume a run the usage wall stopped, its reset passed, with
/// [`eagent::engine::wall_resume::WALL_RESUME_PROMPT`] as the seed turn. The
/// reset is dropped when that turn STARTS (the engine does), so a process
/// that dies before it tries again, as often as `continue_attempts` allows.
fn continue_walled(row: &WorkItem, deps: &PickupDeps) -> Result<(), WakeError> {
    let session_id = row.id.as_str();
    let data_dir = &deps.coding.data_dir;
    let Some(claim) = ClaimLock::try_acquire(data_dir, session_id)? else {
        // The process that holds it continues it; a dying one is retried.
        return contended(session_id, deps);
    };
    // Read again under the claim: another process may have continued it.
    if crate::wall_resume::get(data_dir, session_id).is_none() {
        return Ok(());
    }
    let Some(record) = crate::run_registry::get(data_dir, session_id) else {
        crate::wall_resume::set(data_dir, session_id, None);
        log::info!("pickup: walled session {session_id} has no run record here — not continued");
        return Ok(());
    };
    deps.live.note_revive(session_id);
    let brief = fetch_brief(&*deps.coding.work, session_id, &deps.device_id, Some(&deps.coding.trpc))
        .map_err(|err| format!("brief of session {session_id}: {err}"))?;
    if !crate::continue_attempts::note(data_dir, session_id) {
        crate::wall_resume::set(data_dir, session_id, None);
        log::warn!("pickup: walled session {session_id} was continued too often lately — not continued");
        return Ok(());
    }
    let prompt = eagent::engine::wall_resume::WALL_RESUME_PROMPT.to_string();
    match spawn_continuation(row, record, claim, brief, prompt, deps) {
        Ok(()) => {
            log::info!("pickup: continued session {session_id} after its usage wall reset");
            Ok(())
        }
        // Replied and idled: theirs to restart.
        Err(err) => {
            crate::wall_resume::set(data_dir, session_id, None);
            Err(err.into())
        }
    }
}

/// #EXP-2335: the seed turn of a session whose start failed for memory and
/// now starts by itself ([`crate::memory_wait`]).
pub const MEMORY_RESUME_PROMPT: &str = "Your run could not start earlier: this device was short of memory. It has room again and your run starts now. Re-read the latest messages of this session and pick up where you left off.";

/// #EXP-2335: continue a session whose start failed for memory, now that
/// its cgroup has room ([`crate::memory_wait::due`]), from its run record
/// with [`MEMORY_RESUME_PROMPT`]. The wait is dropped by the spawn; a start
/// that fails for memory again notes it again (the engine's failed start).
fn continue_memory_waited(row: &WorkItem, deps: &PickupDeps) -> Result<(), WakeError> {
    let session_id = row.id.as_str();
    let data_dir = &deps.coding.data_dir;
    let Some(claim) = ClaimLock::try_acquire(data_dir, session_id)? else {
        return contended(session_id, deps);
    };
    if crate::memory_wait::get(data_dir, session_id).is_none() {
        return Ok(());
    }
    let Some(record) = crate::run_registry::get(data_dir, session_id) else {
        crate::memory_wait::clear(data_dir, session_id);
        log::info!("pickup: session {session_id} waited for memory but has no run record here — not continued");
        return Ok(());
    };
    deps.live.note_revive(session_id);
    let brief = fetch_brief(&*deps.coding.work, session_id, &deps.device_id, Some(&deps.coding.trpc))
        .map_err(|err| format!("brief of session {session_id}: {err}"))?;
    if !crate::continue_attempts::note(data_dir, session_id) {
        crate::memory_wait::clear(data_dir, session_id);
        log::warn!("pickup: session {session_id} waited for memory and was continued too often lately — not continued");
        return Ok(());
    }
    match spawn_continuation(row, record, claim, brief, MEMORY_RESUME_PROMPT.to_string(), deps) {
        Ok(()) => {
            log::info!("pickup: continued session {session_id}: its device has memory again");
            Ok(())
        }
        Err(err) => {
            crate::memory_wait::clear(data_dir, session_id);
            Err(err.into())
        }
    }
}

/// #EXP-1492: a revive/continuation whose claim another process of this
/// machine holds: [`WakeError::Contended`] (the host retries on its timer)
/// while [`LiveRegistry::hold_contended`] keeps trying, `Ok` once it
/// settled (the holder runs it).
fn contended(session_id: &str, deps: &PickupDeps) -> Result<(), WakeError> {
    if deps.live.hold_contended(session_id) {
        log::info!("pickup: session {session_id} stays with the other process here that holds it");
        return Ok(());
    }
    Err(WakeError::Contended)
}

/// NEW-5 / EXP-1374: resume `row` from `record` with `prompt` as a
/// device-made seed turn (nothing to consume). A refused prepare or spawn
/// is replied and the row idled ([`refuse`]).
fn spawn_continuation(
    row: &WorkItem,
    record: RunRecord,
    claim: ClaimLock,
    brief: runner_core::work::SessionBrief,
    prompt: String,
    deps: &PickupDeps,
) -> Result<(), String> {
    let session_id = row.id.as_str();
    let mut identifiers = (deps.issue_identifiers)(row.root_id_or_self());
    if identifiers.is_empty() {
        identifiers = brief_issue_identifiers(&brief.brief);
    }
    if identifiers.is_empty() {
        identifiers = record.issues.clone();
    }
    let persistent = row.is_persistent();
    let req = SessionLaunchRequest {
        session: opened_launch_row(&row),
        brief,
        issue_identifiers: identifiers,
        resume: Some(ResumeRun {
            record,
            prompt,
            message_id: None,
            reconfigure: None,
            fresh: false,
        }),
        device_label: deps.device_label.clone(),
        options: deps.options.clone(),
    };
    match crate::prepare(&PrepareRequest::Session(req), &deps.coding) {
        Ok(Prepared::Ready(prepared)) => {
            let honored = Some(crate::agent_profiles::profile_id(row.account.as_deref()));
            // A failed spawn is replied and the row idled (`refuse`).
            spawn(session_id, persistent, prepared, claim, true, honored, Some(row), deps)?;
            Ok(())
        }
        Ok(Prepared::Disabled(reason)) => {
            let reason = reason.message();
            refuse(persistent, session_id, &reason, true, deps);
            Err(reason)
        }
        Err(err) => {
            let reason = format!("Couldn't resume this session: {err}");
            fail_wake(session_id, &reason, deps);
            Err(reason)
        }
    }
}

/// Run one [`plan`] action against this host. Launch/Resume/Deliver block
/// (network + git) — call off the UI thread; Revoke/Answer/Kill only touch
/// the live engine.
pub fn execute(action: &PickupAction, deps: &PickupDeps) -> Result<(), String> {
    match action {
        PickupAction::Launch { session } => launch_queued(session, deps).map(|_| ()),
        PickupAction::Resume { session, messages } => resume_session(session, messages, deps)
            .map(|_| ())
            .map_err(|err| err.to_string()),
        PickupAction::Revive { session } => revive_session(session, deps).map_err(|err| err.to_string()),
        PickupAction::Continue { session } => continue_interrupted(session, deps).map_err(|err| err.to_string()),
        PickupAction::Deliver { session_id, messages } => deliver_messages(session_id, messages, deps)
            .map(|_| ())
            .map_err(|err| err.to_string()),
        PickupAction::Revoke { session_id, message_id } => {
            if let Some(engine) = deps.live.get(session_id) {
                engine.unqueue(message_id);
            }
            deps.live.forget_handed(session_id, message_id);
            Ok(())
        }
        PickupAction::Answer { session_id, message_id, question_id, card } => {
            if let Some(engine) = deps.live.get(session_id) {
                engine.answer_card(question_id, card);
            }
            deps.live.mark_answered(session_id, message_id);
            Ok(())
        }
        PickupAction::DeliverAnswer { session_id, message_id, text, approved, fresh } => {
            let Some(engine) = deps.live.get(session_id).filter(|engine| !engine.is_done()) else {
                return Ok(());
            };
            if *approved {
                // The row's echo (`plan_mode=false`, the server's flip on
                // approval) is then no person's switch: no steered line.
                deps.live.update_options(session_id, |options| {
                    options.plan_mode = false;
                    options.plan_approved = Some(std::time::Instant::now());
                });
            }
            // Delivered once: the consumed stamp settles it
            // ([`LiveRegistry::settle_handed`]).
            deps.live.mark_handed(session_id, std::slice::from_ref(message_id));
            log::info!("pickup: session {session_id} answered card {message_id} (approved {approved}, fresh {fresh})");
            engine.deliver_answer(message_id.clone(), text.clone(), *approved, *fresh);
            Ok(())
        }
        PickupAction::Kill { session_id } => {
            deps.live.end(session_id, KILL_OUTCOME);
            Ok(())
        }
        PickupAction::Switch { session, account, messages } => {
            switch_session(session, account, None, messages, deps).map(|_| ()).map_err(|err| err.to_string())
        }
        PickupAction::Release { session_id } => {
            release(session_id, deps);
            Ok(())
        }
        PickupAction::HandOff { session_id, live, move_id } => {
            hand_off(session_id, *live, move_id.as_deref(), deps);
            Ok(())
        }
    }
}

/// EXP-1542: where each move's hand-off stands in THIS process (keyed by
/// the move id, else the session id). `Done` = reported (the synced
/// `session.handed_off` record then keeps it from ever being planned
/// again, across restarts); `Running` = a worker thread is on it; `RetryAt` = not
/// before then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandOffState {
    Running,
    Done,
    RetryAt(std::time::Instant),
}

static HAND_OFFS: std::sync::Mutex<Vec<(String, HandOffState)>> = std::sync::Mutex::new(Vec::new());

/// How long a hand-off that could not run waits before the next pass tries
/// it again (a foreground host's run, the launch gate, a failed push).
const HAND_OFF_RETRY: std::time::Duration = std::time::Duration::from_secs(30);

fn hand_off_state(key: &str) -> Option<HandOffState> {
    locked(&HAND_OFFS).iter().find(|(id, _)| id == key).map(|(_, state)| *state)
}

fn set_hand_off_state(key: &str, state: HandOffState) {
    let mut states = locked(&HAND_OFFS);
    match states.iter_mut().find(|(id, _)| id == key) {
        Some((_, slot)) => *slot = state,
        None => states.push((key.to_string(), state)),
    }
}

/// EXP-1542: what a no-engine hand-off does with the run record it found.
#[derive(Debug, PartialEq, Eq)]
pub enum HandOffStep {
    /// Nothing ran here (no record, no repository): report `none` at once.
    Nothing,
    /// Another live process here holds the run (a foreground `code`/`run`):
    /// not now; a later pass tries again once it is gone.
    Wait,
    /// Hand the worktree it names on.
    Run(crate::run_cleanup::RunCleanup),
}

/// EXP-1542: [`HandOffStep`] for `record` (`me` = this process's pid).
pub fn hand_off_step(record: Option<RunRecord>, me: u32, alive: impl Fn(u32) -> bool) -> HandOffStep {
    let Some(record) = record else {
        return HandOffStep::Nothing;
    };
    if record.host_pid.is_some_and(|pid| pid != me && alive(pid)) {
        return HandOffStep::Wait;
    }
    match (record.clone, record.branch, record.base_branch) {
        (Some(clone), Some(branch), Some(base_branch)) => {
            HandOffStep::Run(crate::run_cleanup::RunCleanup { clone, worktree: record.cwd, branch, base_branch })
        }
        _ => HandOffStep::Nothing,
    }
}

/// EXP-1542 (#FEED-169): [`PickupAction::HandOff`]. A live run is marked
/// for its finish ([`crate::run_cleanup::finish_session_worktree`] hands
/// the session's own branch on and reports it); otherwise the worktree its
/// run record names is handed off now, off-thread
/// ([`crate::run_cleanup::hand_off_moved_branch`]: WIP commit, own-branch
/// push, else `exp/leftover-<id8>`; never removed) and the outcome reported
/// (`sessions.handedOff`), which the continuation's device waits for. A
/// run another live host process holds (a foreground `code`/`run`) is
/// retried once it exits; so is anything that could not run now.
pub fn hand_off(session_id: &str, live: bool, move_id: Option<&str>, deps: &PickupDeps) {
    let key = move_id.unwrap_or(session_id).to_string();
    let now = std::time::Instant::now();
    match hand_off_state(&key) {
        Some(HandOffState::Running | HandOffState::Done) => return,
        Some(HandOffState::RetryAt(at)) if now < at => return,
        _ => {}
    }
    if live {
        log::info!("pickup: session {session_id} moved away: its run's finish pushes its branch");
        crate::run_cleanup::mark_moved(session_id, move_id);
        // The finish reports; a later pass (the engine gone) checks again.
        set_hand_off_state(&key, HandOffState::RetryAt(now + HAND_OFF_RETRY));
        return;
    }
    let Some(move_id) = move_id.map(str::to_string) else {
        return;
    };
    let record = crate::run_registry::get(&deps.coding.data_dir, session_id);
    let cleanup = match hand_off_step(record, std::process::id(), crate::process::is_alive) {
        HandOffStep::Nothing => {
            let done = crate::run_cleanup::report_hand_off(
                &*deps.coding.work,
                &move_id,
                &crate::run_cleanup::HandOff::Nothing("nothing ran here".to_string()),
            );
            set_hand_off_state(&key, if done { HandOffState::Done } else { HandOffState::RetryAt(now + HAND_OFF_RETRY) });
            return;
        }
        HandOffStep::Wait => {
            set_hand_off_state(&key, HandOffState::RetryAt(now + HAND_OFF_RETRY));
            return;
        }
        HandOffStep::Run(cleanup) => cleanup,
    };
    set_hand_off_state(&key, HandOffState::Running);
    let data_dir = deps.coding.data_dir.clone();
    let sink = std::sync::Arc::clone(&deps.coding.work);
    let session_id = session_id.to_string();
    let thread_key = key.clone();
    let spawned = std::thread::Builder::new().name("exp-pickup-hand-off".to_string()).spawn(move || {
        let live = crate::run_cleanup::LiveHolders::default().with_registry(&data_dir, &session_id);
        let id8 = crate::run_cleanup::session_id8(&session_id);
        let outcome = crate::run_cleanup::hand_off_moved_branch(&cleanup, &live, &id8);
        log::info!("pickup: moved session {session_id} handed off {}: {outcome:?}", cleanup.branch);
        if let crate::run_cleanup::HandOff::Parked(parked) = &outcome {
            if cleanup.worktree.is_dir() {
                crate::run_cleanup::post_leftover_note(&*sink, &session_id, parked);
            }
        }
        let done = crate::run_cleanup::report_hand_off(&*sink, &move_id, &outcome);
        let next = std::time::Instant::now() + HAND_OFF_RETRY;
        set_hand_off_state(&thread_key, if done { HandOffState::Done } else { HandOffState::RetryAt(next) });
    });
    if let Err(err) = spawned {
        log::warn!("pickup: hand-off thread not started: {err}");
        set_hand_off_state(&key, HandOffState::RetryAt(now + HAND_OFF_RETRY));
    }
}


/// EXP-1252: stop a live engine whose row names another device, writing
/// nothing to the row ([`RELEASED_OUTCOME`]).
pub fn release(session_id: &str, deps: &PickupDeps) {
    if deps.live.end(session_id, RELEASED_OUTCOME) {
        log::info!("pickup: session {session_id} runs on another device now: releasing its engine");
    }
}

/// EXP-849: the row account a (re)launched engine honors: the row's when
/// the row is at hand, else what its record last honored.
fn row_account_to_honor(
    row_account: Option<&Option<String>>,
    record: Option<&RunRecord>,
) -> Option<String> {
    match (row_account, record) {
        (Some(account), _) => Some(crate::agent_profiles::profile_id(account.as_deref())),
        (None, Some(record)) => Some(record.honored_row_account()),
        (None, None) => None,
    }
}

/// EXP-849: the account a WAKE of `record` runs on: `Some(target)` when the
/// row names a login the run never honored (a person's switch made while no
/// engine ran here), else `None` = the recorded login.
fn resume_switch(row_account: Option<&str>, record: &RunRecord) -> Option<String> {
    let wanted = crate::agent_profiles::profile_id(row_account);
    (!wanted.is_empty() && wanted != record.honored_row_account()).then_some(wanted)
}

/// EXP-849: what a wake does with the row's `account`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum WakeAccount {
    /// The recorded login (nothing to switch, or the row names the login
    /// the run already runs on — the device's own report read back).
    Recorded,
    /// Resume on this login.
    Switch(String),
    /// A switch this machine cannot make ([`switch_refusal`]): wake on the
    /// recorded login and say why.
    Refused(String),
}

fn wake_account(row_account: Option<&str>, record: &RunRecord, deps: &PickupDeps) -> WakeAccount {
    let Some(target) = resume_switch(row_account, record) else {
        return WakeAccount::Recorded;
    };
    if record.account().as_deref() == Some(target.as_str()) {
        return WakeAccount::Recorded;
    }
    match switch_refusal(record, &target, deps) {
        Some(reason) => WakeAccount::Refused(reason),
        None => WakeAccount::Switch(target),
    }
}

/// EXP-849: stamp `row_account` as honored on `record` AND the persisted run
/// record, so a refused or no-op switch is never planned (or replied) again.
fn honor_row_account(deps: &PickupDeps, session_id: &str, record: &mut RunRecord, row_account: Option<&str>) {
    record.set_honored_row_account(row_account);
    crate::run_registry::update(&deps.coding.data_dir, session_id, |persisted| {
        persisted.set_honored_row_account(row_account);
        true
    });
}

/// EXP-849: tell the server the login the run ACTUALLY runs on when it is
/// not the one the row named (`honored`): a start pick or a rotation moved
/// it. The row then says it, so a person's later pick of the old login is
/// a real move; reading the report back moves nothing ([`switch_target`],
/// [`wake_account`]). Best-effort.
fn report_running_account(deps: &PickupDeps, session_id: &str, honored: Option<&str>, running: Option<&str>) {
    let (Some(honored), Some(running)) = (honored, running) else { return };
    if honored.is_empty() || running.is_empty() || honored == running {
        return;
    }
    let report = runner_core::work::SessionReport {
        account: Some(running.to_string()),
        ..runner_core::work::SessionReport::default()
    };
    if let Err(err) = deps.coding.work.report(session_id, &report) {
        log::warn!("pickup: session {session_id}'s login {running} not reported: {err}");
    }
}

/// EXP-1292: consume `covered` (messages a previous engine handed over but
/// could not report consumed) off-thread; the record forgets them once the
/// consume landed.
fn settle_owed(deps: &PickupDeps, session_id: &str, covered: Vec<String>) {
    if covered.is_empty() {
        return;
    }
    let data_dir = deps.coding.data_dir.clone();
    let settled_session = session_id.to_string();
    let settled = covered.clone();
    consume_off_thread(deps, session_id, covered, move || {
        crate::run_registry::update(&data_dir, &settled_session, |record| {
            let left: Vec<String> = record
                .pending_consumes()
                .into_iter()
                .filter(|id| !settled.contains(id))
                .collect();
            record.set_pending_consumes(&left);
            true
        });
    });
}

/// Why [`switch_session`] did not move the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchError {
    /// A turn is in flight: nothing moved, try again between turns.
    Busy,
    /// The switch failed (no engine or record here, the run did not stop in
    /// time, a launch error).
    Failed(String),
}

impl std::fmt::Display for SwitchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // The ×4 sentence (`SessionAccountSwitch.REASON_BUSY`).
            Self::Busy => f.write_str("The agent is working — switching waits for the turn to finish."),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for SwitchError {}

/// What [`switch_session`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Switched {
    /// Suspended and resumed on the target login.
    Moved,
    /// The run already runs on the target login: nothing to do.
    AlreadyOn,
    /// The machine cannot honor it (codex, a login not set up here): the
    /// reason was replied into the conversation and the session keeps its
    /// login.
    Refused(String),
}

/// How long a suspended engine gets to stop before the switch gives up.
const SWITCH_STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// EXP-849/EXP-1005/EXP-1292 — THE account switch, for a person's
/// (`sessions.send{sessionId, account}` → [`PickupAction::Switch`]) and the
/// rotation's (`prompt` = its "moved this session" line): suspend the live,
/// IDLE engine of `row` (the row idles, its workspace — a scratch dir too —
/// is kept), then re-spawn the SAME row's agent natively from its run record
/// under `target`. The seed turn is `prompt`, else the oldest of `messages`'
/// pending person rows (consumed by the engine), else the launcher's
/// continue prompt; the rest are handed to the new engine.
pub fn switch_session(
    row: &WorkItem,
    target: &str,
    prompt: Option<&str>,
    messages: &[WorkMessage],
    deps: &PickupDeps,
) -> Result<Switched, SwitchError> {
    let session_id = row.id.as_str();
    let target = crate::agent_profiles::profile_id(Some(target));
    let honored = Some(crate::agent_profiles::profile_id(row.account.as_deref()));
    let failed = |reason: String| SwitchError::Failed(reason);
    let engine = deps
        .live
        .get(session_id)
        .filter(|engine| !engine.is_done())
        .ok_or_else(|| failed(format!("session {session_id} is not running here any more")))?;
    let mut record = crate::run_registry::get(&deps.coding.data_dir, session_id)
        .ok_or_else(|| failed(format!("no local run record for session {session_id}")))?;
    let handed = deps.live.handed(session_id);
    let mut pending: Vec<&WorkMessage> = messages
        .iter()
        .filter(|m| m.session_id == session_id && is_pending_input(m) && !handed.contains(&m.id))
        .collect();
    pending.sort_by(|a, b| message_order(a, b));
    // #EXP-1383: an agent's `/new` is a restart of its own ([`deliver`]):
    // it and everything behind it stay pending for the next pass.
    if row.is_persistent() {
        if let Some(at) = pending.iter().position(|m| is_new_conversation(m)) {
            pending.truncate(at);
        }
    }
    // EXP-1334: an empty target is a RECONFIGURE — the login stays, and the
    // row's account pick (if it moved) waits for its own switch.
    let reconfiguring = target.is_empty();
    // Nothing moves: the row's pick is honored (live entry AND record, so
    // the two agree) and its messages go to the engine as they are.
    let stay = |record: &mut RunRecord, pending: &[&WorkMessage]| {
        if !reconfiguring {
            deps.live.set_row_account(session_id, honored.clone());
            honor_row_account(deps, session_id, record, row.account.as_deref());
        }
        hand(&*engine, session_id, pending, deps);
    };
    // EXP-1334: the row's options past the ones the engine honors. Plan mode
    // switches live at once (even mid-turn); the rest needs a restart, which
    // only a turn may carry (a pending message or the caller's prompt).
    sync_agent_state(row, &*engine, deps);
    let delta = deps.live.options(session_id).map(|launched| options_delta(row, &launched));
    let delta = delta.unwrap_or_default();
    if let Some(on) = delta.plan_mode {
        log::info!("pickup: session {session_id} plan mode -> {on} (live)");
        engine.set_plan_mode(on);
        deps.live.update_options(session_id, |options| options.plan_mode = on);
    }
    if let Some(model) = delta.model.clone() {
        log::info!("pickup: session {session_id} model -> {model} (live)");
        engine.set_model(&model);
        deps.live.update_options(session_id, |options| {
            options.model = Some(model);
            options.model_switching = true;
            options.model_reported = None;
        });
    }
    let has_turn = prompt.is_some() || !pending.is_empty();
    let mut restart = has_turn && delta.restart;
    if has_turn && !restart && delta.mcp_due && engine.is_idle() {
        restart = mcp_pick_moved(row, deps);
    }
    let mut account_moves = !reconfiguring && record.account().as_deref() != Some(target.as_str());
    if !account_moves && !restart {
        stay(&mut record, &pending);
        return Ok(Switched::AlreadyOn);
    }
    if account_moves {
        if let Some(reason) = switch_refusal(&record, &target, deps) {
            log::info!("pickup: account switch of {session_id} refused: {reason}");
            if let Err(err) = device_reply(&*deps.coding.work, session_id, &reason) {
                log::warn!("pickup: switch refusal of {session_id} not replied: {err}");
            }
            // The row says the login the run keeps.
            report_running_account(deps, session_id, Some(target.as_str()), record.account().as_deref());
            if !restart {
                stay(&mut record, &pending);
                return Ok(Switched::Refused(reason));
            }
            // The options still move, on the login the run keeps.
            deps.live.set_row_account(session_id, honored.clone());
            honor_row_account(deps, session_id, &mut record, row.account.as_deref());
            account_moves = false;
        }
    }
    if !engine.is_idle() {
        return Err(SwitchError::Busy);
    }
    // EXP-1334: a restart carries the plan mode the run is in right now
    // (else the row's pick), the row's pickers authoritative.
    // EXP-1280: plan mode is Exponential's flag — the honored one (the
    // row's, or an approval not echoed yet), never an agent-side move.
    let honored_plan = deps.live.options(session_id).map(|options| options.plan_mode);
    let reconfigure = (restart || delta.plan_mode.is_some()).then(|| crate::launcher::ResumeReconfigure {
        plan_mode: delta.plan_mode.or(honored_plan).unwrap_or(row.plan_mode),
    });
    // The account the new engine honors: the row's on an account move, else
    // what the old one honored (a reconfigure never honors an unmoved pick).
    let row_account = if account_moves || !reconfiguring {
        honored.clone()
    } else {
        deps.live.row_account(session_id)
    };
    // EXP-1281: the model the run honors right now (a person's `/model`
    // whose echo has not landed on `row` yet included) is the one the new
    // engine launches on — never the stale row's, never the launch's.
    let prior = deps.live.options(session_id);
    let model = honored_model(&*engine, delta.model.clone(), prior.clone());
    let mut launch_row = row.clone();
    // Cleared on every way out but a landed move (that run's turn edges
    // take over); the wall the row carried comes back with it.
    let mut switching = SwitchingShown { sink: account_moves.then_some(&*deps.coding.work), session_id, blocked: row_wall(row) };
    if let Some(model) = &model {
        launch_row.model = Some(model.clone());
        record_model(deps, session_id, model);
    }
    if account_moves {
        log::info!("pickup: account switch of {session_id} -> {target}: suspending the run");
        // EXP-1281: every client shows the move as it happens (the card's
        // spinner), a rotation included; the resumed run's first turn edge
        // (or a refusal) clears it.
        report_switching(deps, session_id);
    } else {
        log::info!("pickup: reconfiguring session {session_id}: suspending the run");
    }
    engine.suspend();
    if !engine.wait_done(SWITCH_STOP_TIMEOUT) {
        return Err(failed(format!(
            "account switch for {session_id} refused: the session did not stop in time"
        )));
    }
    // #EXP-2085: the suspend ended the agent's background tasks with it.
    let start_note = relaunch_note(&engine.ended_background_tasks());
    // The old entry (and its claim lock) goes; the resume takes a fresh one.
    // What the old engine was handed stays handed — delivered once.
    deps.live.remove(session_id);
    // EXP-1292: the record as the suspended engine LEFT it (its exit may
    // have parked consumes it could not report): those messages are consumed
    // here, never delivered to the new engine again.
    if let Some(left) = crate::run_registry::get(&deps.coding.data_dir, session_id) {
        record = left;
    }
    let owed = record.pending_consumes();
    let mut covered = deps.live.take_owed(&mut pending, &owed);
    {
        let mut consuming = locked(&deps.live.consuming);
        let mut handed_owed: Vec<&String> =
            handed.iter().filter(|id| owed.contains(id) && consuming.insert((*id).clone())).collect();
        handed_owed.sort_unstable();
        covered.extend(handed_owed.into_iter().cloned());
    }
    // Consumed once this switch is through (or failed): never racing the
    // resume's own requests, never stranding an id marked consuming.
    let _settle = SettleOwed { deps, session_id, ids: covered };
    let claim = ClaimLock::try_acquire(&deps.coding.data_dir, session_id)
        .map_err(failed)?
        .ok_or_else(|| failed(format!("session {session_id} is held by another process")))?;
    let brief = fetch_brief(&*deps.coding.work, session_id, &deps.device_id, Some(&deps.coding.trpc))
        .map_err(|err| failed(format!("brief of session {session_id}: {err}")))?;
    let mut identifiers = (deps.issue_identifiers)(row.root_id_or_self());
    if identifiers.is_empty() {
        identifiers = brief_issue_identifiers(&brief.brief);
    }
    if identifiers.is_empty() {
        identifiers = record.issues.clone();
    }
    let seed = if prompt.is_some() { None } else { pending.first().copied() };
    let resume = ResumeRun {
        record,
        prompt: prompt.map(str::to_string).or_else(|| seed.and_then(|m| m.body.clone())).unwrap_or_default(),
        message_id: seed.map(|m| m.id.clone()),
        reconfigure,
        fresh: false,
    };
    let mut options = deps.options.clone();
    // EXP-849: a named account on a resume IS the switch; `None` keeps the
    // recorded login.
    options.account = account_moves.then_some(target);
    let req = SessionLaunchRequest {
        session: opened_launch_row(&launch_row),
        brief,
        issue_identifiers: identifiers,
        resume: Some(resume),
        device_label: deps.device_label.clone(),
        options,
    };
    let persistent = row.is_persistent();
    match crate::prepare(&PrepareRequest::Session(req), &deps.coding) {
        Ok(Prepared::Ready(mut prepared)) => {
            prepared.start_note = start_note;
            let engine = spawn(session_id, persistent, prepared, claim, true, row_account, Some(&launch_row), deps)
                .inspect_err(|reason| deps.live.note_refused(session_id, &pending, reason))
                .map_err(failed)?;
            if let Some(model) = model.filter(|model| Some(model) != row_model(row).as_ref()) {
                keep_model(deps, session_id, model, prior.and_then(|prior| prior.model_reported));
            }
            deps.live.mark_handed(session_id, &handed.into_iter().collect::<Vec<_>>());
            let mut rest = pending;
            if let Some(seed) = seed {
                deps.live.mark_handed(session_id, std::slice::from_ref(&seed.id));
                ack_received(deps, session_id, &[seed]);
                rest.retain(|m| m.id != seed.id);
            }
            hand(&*engine, session_id, &rest, deps);
            // The landed run's turn edges take over the switching state.
            switching.sink = None;
            let running = runner_core::work::SessionReport {
                status: Some(runner_core::work::ReportStatus::Running),
                ..runner_core::work::SessionReport::default()
            };
            if let Err(err) = deps.coding.work.report(session_id, &running) {
                log::warn!("pickup: switched session {session_id} not reported running: {err}");
            }
            Ok(Switched::Moved)
        }
        Ok(Prepared::Disabled(reason)) => {
            // Explained once: the same pending messages never re-post it
            // (#EXP-2081: answered for good they are consumed, else the
            // wake that follows retries them on a backoff).
            refuse_wake(persistent, session_id, &reason, &pending, deps);
            Ok(Switched::Refused(reason.message()))
        }
        // #FEED-183 (review): a resume the launcher failed is a failed wake
        // like any other (replied once, `start_failed`); the callers only
        // log the error (never a second reply).
        Err(err) => {
            let reason = format!("Couldn't resume this session: {err}");
            fail_wake(session_id, &reason, deps);
            deps.live.note_refused(session_id, &pending, &reason);
            Err(failed(reason))
        }
    }
}

/// #EXP-2085: what a between-turn relaunch (changed options, picks or
/// account: [`switch_session`]) says into the conversation when the agent it
/// stopped was still running background tasks: they died with it, and
/// neither the person nor the resumed agent could tell. `None` = none ran.
/// Said once by the resumed engine: a notice in the feed, and the lead of
/// the agent's next input.
pub fn relaunch_note(ended: &[String]) -> Option<String> {
    if ended.is_empty() {
        return None;
    }
    let names: Vec<String> = ended
        .iter()
        .map(|task| match task.trim() {
            "" => "an unnamed task".to_string(),
            name => format!("\u{201c}{name}\u{201d}"),
        })
        .collect();
    let (count, them) = match names.len() {
        1 => ("1 background task".to_string(), "it"),
        n => (format!("{n} background tasks"), "them"),
    };
    Some(format!(
        "Note from Exponential: this device restarted the agent between turns to apply changed settings. \
         The restart ended {count}: {}. Nobody stopped {them} on purpose: start {them} again if still needed.",
        names.join(", ")
    ))
}

/// EXP-1281: a shown [`report_switching`] still owed its clear — and the
/// usage wall it lifted off the row, owed back on a switch that led
/// nowhere.
struct SwitchingShown<'a> {
    sink: Option<&'a dyn WorkSink>,
    session_id: &'a str,
    blocked: Option<runner_core::work::BlockedInput>,
}

impl Drop for SwitchingShown<'_> {
    fn drop(&mut self) {
        if let Some(sink) = self.sink.take() {
            report_switch_settled(sink, self.session_id, self.blocked.take());
        }
    }
}

/// EXP-804: the usage wall `row` carries (`sessions.blocked`, the server's
/// `codingSessionBlockedSchema`), in `sessions.report` terms; `None` = no
/// wall. Marked `handled`: the server already ran its notification verdict
/// on this very wall when the device first reported it, so putting it back
/// is never a NEW wall (no second push).
fn row_wall(row: &WorkItem) -> Option<runner_core::work::BlockedInput> {
    let wall = row.blocked.as_ref().filter(|wall| wall.is_object())?;
    let text = |key: &str| wall.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
    Some(runner_core::work::BlockedInput {
        kind: text("kind"),
        agent: text("agent"),
        window: text("window"),
        resets_at: wall.get("resetsAt").and_then(serde_json::Value::as_str).map(str::to_string),
        since: text("since"),
        handled: Some(true),
    })
}

/// EXP-1281: report a session as busy (an account move in flight, the wall
/// lifted: the cards spin). NEW-8: no caption (the server never stores
/// one). Best-effort.
pub fn report_switching(deps: &PickupDeps, session_id: &str) {
    // The wall stays with the login the run leaves.
    let report = runner_core::work::SessionReport {
        busy: Some(true),
        blocked: Some(None),
        ..runner_core::work::SessionReport::default()
    };
    if let Err(err) = deps.coding.work.report(session_id, &report) {
        log::warn!("pickup: switching state of {session_id} not reported: {err}");
    }
}

/// EXP-1281: clear a [`report_switching`] that led nowhere (no target, a
/// failed switch): not busy — and the wall the switching state
/// lifted (`blocked`, as the row carried it) put back, else a walled run
/// that stays on its login shows no "Usage limit" and its engine's next
/// `blocked` report reads as a brand-new wall (another push). Best-effort.
pub fn report_switch_settled(sink: &dyn WorkSink, session_id: &str, blocked: Option<runner_core::work::BlockedInput>) {
    let report = runner_core::work::SessionReport {
        busy: Some(false),
        blocked: blocked.map(Some),
        ..runner_core::work::SessionReport::default()
    };
    if let Err(err) = sink.report(session_id, &report) {
        log::warn!("pickup: settled switch of {session_id} not reported: {err}");
    }
}

/// EXP-1281: a switched run launched on `model` while the row still says
/// another (the agent's `/model` not echoed yet): the row is told (unless an
/// earlier report of it is still in flight), and until it echoes, the stale
/// row never switches the run back.
fn keep_model(deps: &PickupDeps, session_id: &str, model: String, reported: Option<(String, std::time::Instant)>) {
    let reported = match reported.filter(|(value, _)| *value == model) {
        Some(reported) => reported,
        None => {
            let report = runner_core::work::SessionReport {
                model: Some(model.clone()),
                ..runner_core::work::SessionReport::default()
            };
            if let Err(err) = deps.coding.work.report(session_id, &report) {
                log::warn!("pickup: switched session {session_id}'s model not reported: {err}");
            }
            (model, std::time::Instant::now())
        }
    };
    deps.live.update_options(session_id, |options| options.model_reported = Some(reported));
}

/// EXP-1334: re-read the session's server-only MCP pick between turns and
/// compare it with the one its run launched with. Verified (or unreadable:
/// a blip never restarts a run) = stamped at the row's `updated_at`, so the
/// same row is not re-read; `true` = the pick moved (restart).
///
/// #EXP-1658: the skill pick rides the same check (`sessions.skillPicks`
/// against `LaunchedOptions::skills`): a pick change between turns restarts
/// the run, whose resume re-resolves and rewrites the skills folder.
fn mcp_pick_moved(row: &WorkItem, deps: &PickupDeps) -> bool {
    let session_id = row.id.as_str();
    let launched = deps.live.options(session_id);
    let launched_mcp = launched.as_ref().and_then(|options| options.mcp.clone());
    let launched_skills = launched.and_then(|options| options.skills);
    let mcp_moved = launched_mcp.is_some()
        && match deps.coding.work.mcp_picks(session_id) {
            Ok(pick) => launched_mcp.as_ref() != Some(&pick),
            Err(err) => {
                log::warn!("pickup: session {session_id}'s MCP pick not read: {err}");
                false
            }
        };
    let skills_moved = !mcp_moved
        && launched_skills.is_some()
        && match deps.coding.work.skill_picks(session_id) {
            Ok(pick) => launched_skills.as_ref() != Some(&pick),
            Err(err) => {
                log::warn!("pickup: session {session_id}'s skill pick not read: {err}");
                false
            }
        };
    if mcp_moved {
        log::info!("pickup: session {session_id}'s MCP pick moved: restarting between turns");
        return true;
    }
    if skills_moved {
        log::info!("pickup: session {session_id}'s skill pick moved: restarting between turns");
        return true;
    }
    deps.live.update_options(session_id, |options| {
        options.mcp_checked_at = row.updated_at.clone();
    });
    false
}

/// [`settle_owed`] on drop.
struct SettleOwed<'a> {
    deps: &'a PickupDeps,
    session_id: &'a str,
    ids: Vec<String>,
}

impl Drop for SettleOwed<'_> {
    fn drop(&mut self) {
        settle_owed(self.deps, self.session_id, std::mem::take(&mut self.ids));
    }
}

/// EXP-849 — a switch the machine cannot honor, decided BEFORE the run is
/// touched: codex (its conversation lives in the login's own rollout
/// store) and a target login that is not set up here.
fn switch_refusal(record: &RunRecord, target: &str, deps: &PickupDeps) -> Option<String> {
    if record.agent != crate::agent::CodingAgent::Claude {
        // The ×4 sentence (`SessionAccountSwitch.REASON_AGENT`).
        return Some("Only claude can switch accounts during a session.".to_string());
    }
    crate::agent_profiles::account_dir(&deps.coding.data_dir, Some(record.agent), Some(target))
        .is_none()
        .then(|| format!("That account ({target}) is not set up on this machine."))
}

/// EXP-849: why a foreground `code`/`run` session (one engine, this
/// terminal's process) does not take a person's account pick right away.
pub const REASON_FOREGROUND_SWITCH: &str =
    "This session runs in a terminal; its account switches after that run ends.";

/// The outcome a [`PickupAction::Kill`] ends a run with. EXP-1292: the row
/// carries no `ended_by` any more, so an ended row reads as "stopped from
/// outside the process" and keeps FEED-63's WIP save of leftover work
/// (`engine::stopped_by_person`; a clean tree saves nothing).
pub const KILL_OUTCOME: &str = "killed";

/// A claim the server REFUSED (another device took it, the row ended, the
/// session limit) — skip the row; anything else is worth a retry.
fn claim_refused(status: u16) -> bool {
    (400..500).contains(&status) && status != 408 && status != 429
}

/// A refused claim that only means "not yours any more" (the row is gone,
/// or another device took it): skipped silently. Any other refusal (a
/// session limit, a forbidden device) is explained in the conversation.
fn claim_lost(status: u16) -> bool {
    status == 404 || status == 409
}

fn hand(
    engine: &dyn LiveEngine,
    session_id: &str,
    messages: &[&WorkMessage],
    deps: &PickupDeps,
) -> Vec<String> {
    let ids: Vec<String> = messages.iter().map(|m| m.id.clone()).collect();
    for message in messages {
        let body = message.body.clone().unwrap_or_default();
        // An answered tool card is the person's answer. #FEED-298: a firing
        // (a schedule tick, an event: an `event` card the server authors as
        // the member so every device delivers it) is no person's turn.
        if (message.is_from_user() && input_tag(message).is_none()) || is_answered_tool_card(message) {
            // #EXP-2804: the person's own only when this device's signed-in
            // member wrote it; a teammate's is answered but is not theirs.
            if is_own_member(&deps.coding.user_id, message.author_id.as_deref()) {
                engine.deliver(message.id.clone(), body);
            } else {
                engine.deliver_member(message.id.clone(), body);
            }
        } else {
            engine.deliver_wake(message.id.clone(), body);
        }
    }
    deps.live.mark_handed(session_id, &ids);
    // #FEED-237: received = the one check (a re-delivery acks nothing new).
    ack_received(deps, session_id, messages);
    ids
}

/// #EXP-2804: `author_id` is this device's signed-in member (`user_id`).
/// No author is nobody's.
pub fn is_own_member(user_id: &str, author_id: Option<&str>) -> bool {
    !user_id.is_empty() && author_id == Some(user_id)
}

/// `deps.launch` + the registry entry (holding `claim`); a failed spawn is
/// refused like a disabled prepare.
#[allow(clippy::too_many_arguments)]
fn spawn(
    session_id: &str,
    persistent: bool,
    prepared: crate::PreparedLaunch,
    claim: ClaimLock,
    waking: bool,
    row_account: Option<String>,
    launched_for: Option<&WorkItem>,
    deps: &PickupDeps,
) -> Result<std::sync::Arc<dyn LiveEngine>, String> {
    // EXP-1334: the row's options this engine honors from now on (unknown
    // for a wake with no row at hand).
    let options = launched_for
        .map(|row| {
            LaunchedOptions::of(row, prepared.mcp_pick.clone())
                .with_skills(prepared.skill_pick.clone())
                .for_agent(prepared.agent)
        });
    match (deps.launch)(prepared) {
        Ok(engine) => {
            // EXP-849: the login the run landed on (the prepare recorded it).
            let running = crate::run_registry::get(&deps.coding.data_dir, session_id)
                .and_then(|record| record.account());
            deps.live.insert_for(
                session_id,
                std::sync::Arc::clone(&engine),
                Some(claim),
                row_account.clone(),
            );
            deps.live.set_running_account(session_id, running.clone());
            deps.live.set_options(session_id, options);
            report_running_account(deps, session_id, row_account.as_deref(), running.as_deref());
            deps.live.settle_refused(session_id);
            // #EXP-2335: a run is up: nothing waits for memory any more (a
            // start that fails for memory again notes it again).
            crate::memory_wait::clear(&deps.coding.data_dir, session_id);
            Ok(engine)
        }
        Err(err) => {
            let reason = format!("Couldn't start this session: {err}");
            if waking {
                // #EXP-2081: a backoff retry failing the same way stays quiet.
                if !deps.live.refusal_said(session_id, &reason) {
                    fail_wake(session_id, &reason, deps);
                }
            } else {
                refuse(persistent, session_id, &reason, waking, deps);
            }
            Err(reason)
        }
    }
}

/// Explain a refusal in the conversation (an agent message), then settle
/// the row: a refused LAUNCH ends a chat (a PERSISTENT session idles —
/// it never ends, `domain::session_kind`); a refused WAKE leaves the row
/// `idle`, so a later message can try again.
fn refuse(persistent: bool, session_id: &str, reason: &str, waking: bool, deps: &PickupDeps) {
    log::warn!("pickup: session {session_id} refused: {reason}");
    if let Err(err) = device_reply(&*deps.coding.work, session_id, reason) {
        log::warn!("pickup: refusal of session {session_id} not replied: {err}");
    }
    let settled = if persistent || waking {
        crate::idle_session_on(&*deps.coding.work, session_id, Some(&deps.device_id))
    } else {
        crate::end_session(&*deps.coding.work, session_id)
    };
    if let Err(err) = settled {
        log::warn!("pickup: refused session {session_id} not reported: {err}");
    }
}

/// #EXP-2081: how a refused wake left its pending messages.
enum RefusedWake {
    /// The refusal answered them for good: consumed, nothing to retry.
    Answered,
    /// They stay pending; the wake is tried again on a backoff.
    Retried(String),
}

/// #EXP-2081: a policy refusal of a WAKE ([`Prepared::Disabled`]) and what
/// becomes of the pending messages it was tried with. The reason is said
/// ([`refuse`]) once per pending set. A refusal the person has to act on
/// ([`DisabledReason::passes_by_itself`] `false`) ANSWERED those messages:
/// they are consumed like a failed start's ([`fail_start`]), so no client
/// reads them "Sending" after the refusal reply, and the next message tries
/// again. One whose cause can pass by itself keeps them pending and is
/// tried again on a backoff ([`LiveRegistry::refused_before`]) with no new
/// message; a retry that is refused the same way stays quiet.
fn refuse_wake(
    persistent: bool,
    session_id: &str,
    reason: &DisabledReason,
    pending: &[&WorkMessage],
    deps: &PickupDeps,
) -> RefusedWake {
    let message = reason.message();
    if !deps.live.refusal_said(session_id, &message) {
        refuse(persistent, session_id, &message, true, deps);
    }
    deps.live.note_refused(session_id, pending, &message);
    if reason.passes_by_itself() {
        return RefusedWake::Retried(message);
    }
    let tried: Vec<String> =
        pending.iter().filter(|m| locked(&deps.live.consuming).insert(m.id.clone())).map(|m| m.id.clone()).collect();
    if !tried.is_empty() {
        if let Err(err) = deps.coding.work.consume(session_id, &tried) {
            log::warn!("pickup: refused messages of session {session_id} not consumed yet: {err}");
            consume_off_thread(deps, session_id, tried, || {});
        }
    }
    RefusedWake::Answered
}

/// #FEED-183: a WAKE (a resume, a continuation, a relaunch of a woken row)
/// the launcher failed — git, the worktree, the engine — as opposed to a
/// policy refusal ([`refuse`]): the reason is posted as the session's reply
/// and the row reported idle AND failed ([`start_failed_report`], the shape
/// #EXP-1536 A gives a failed start), so it reads `Couldn't start` under
/// Needs you, never plain Idle. The next message wakes it again; that run's
/// first report clears the flag. A server that does not know the
/// `start_failed` kind yet REJECTS the report (a 400 validation error):
/// the row is idled plainly then, never left as it was. Any other failure
/// (a timeout, the network, a 5xx) may have landed the flag already, and a
/// plain idle after it would clear it: nothing more is sent.
fn fail_wake(session_id: &str, reason: &str, deps: &PickupDeps) {
    log::warn!("pickup: session {session_id} failed to wake: {reason}");
    if let Err(err) = device_reply(&*deps.coding.work, session_id, reason) {
        log::warn!("pickup: failed wake of session {session_id} not replied: {err}");
    }
    let report = start_failed_report(Some(&deps.device_id), &crate::agent_accounts::now_iso());
    match deps.coding.work.report(session_id, &report) {
        Ok(()) => {}
        Err(err) if start_failed_rejected(&err) => {
            log::warn!("pickup: failed wake of session {session_id} not flagged ({err}); idling it");
            if let Err(err) = crate::idle_session_on(&*deps.coding.work, session_id, Some(&deps.device_id)) {
                log::warn!("pickup: failed wake of session {session_id} not reported: {err}");
            }
        }
        Err(err) => log::warn!("pickup: failed wake of session {session_id} not flagged: {err}"),
    }
}

/// #FEED-183 (review): the server REFUSED the `start_failed` report's shape
/// (an older server's validation: HTTP 400 BAD_REQUEST), as opposed to a
/// report that may have landed (a timeout, the network, a 5xx).
fn start_failed_rejected(err: &WorkError) -> bool {
    matches!(err, WorkError::Http { status: 400, .. })
}


/// A session row rebuilt from its run record, for a wake with no row at
/// hand: the recorded agent/model/effort/account/workspace (computer use is
/// not recorded, so it stays off).
fn row_from_record(record: &RunRecord, device_id: &str) -> WorkItem {
    let some = |value: &str| (!value.trim().is_empty()).then(|| value.to_string());
    WorkItem {
        id: record.session_id.clone(),
        team_id: some(&record.team_id),
        // NEW-2: persistence keys on `agent_id`; the record keeps the kind
        // only, so a recorded agent run stands in its own id (nothing on
        // the device resolves the definition from it).
        agent_id: record.kind.is_persistent().then(|| record.session_id.clone()),
        device_id: Some(device_id.to_string()),
        cli: Some(record.agent.id().to_string()),
        account: record.account(),
        model: some(&record.model),
        effort: some(&record.effort),
        repository_id: record.followed_repository().map(str::to_string).or_else(|| record.repository_id.clone()),
        branch: record.branch.clone(),
        status: Some(SESSION_STATUS_IDLE.to_string()),
        title: record.title.clone(),
        ..WorkItem::default()
    }
}

#[cfg(test)]
mod tests;
