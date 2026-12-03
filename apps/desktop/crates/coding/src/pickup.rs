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

use api::session_device;
use api::ApiError;

use crate::launcher::{DisabledReason, PrepareRequest, Prepared, ResumeRun, SessionLaunchRequest};
use crate::run_registry::RunRecord;
use domain::contract::{
    SESSION_STATUS_ENDED, SESSION_STATUS_IDLE, SESSION_STATUS_QUEUED,
    SESSION_STATUS_RUNNING,
};
use domain::rows::{MessageRow, SessionRow};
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
    pub fn of(row: &SessionRow, mcp: Option<Vec<String>>) -> Self {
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
    fn plan_stale(&self, row: &SessionRow) -> bool {
        let approved = self.plan_approved.map(|at| (false, at));
        report_unechoed(approved.as_ref(), &row.plan_mode)
    }

    /// Does `row` still show the model from BEFORE the device reported the
    /// agent's own move (the report not echoed yet)? Such a row is stale.
    fn model_stale(&self, row: &SessionRow) -> bool {
        match (&self.model_reported, row_model(row)) {
            (Some(_), Some(model)) => report_unechoed(self.model_reported.as_ref(), &model),
            _ => false,
        }
    }

    /// A row carrying the reported value IS the echo: the stale marks it
    /// clears are gone for good (a later row showing the other value is a
    /// person's pick).
    fn settle_reports(&mut self, row: &SessionRow) {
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

fn row_model(row: &SessionRow) -> Option<String> {
    row.model.as_deref().map(str::trim).filter(|model| !model.is_empty()).map(str::to_string)
}

fn row_effort(row: &SessionRow) -> Option<String> {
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
pub fn options_delta(row: &SessionRow, launched: &LaunchedOptions) -> OptionsDelta {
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
fn reconfigure_due(row: &SessionRow, view: &LiveView, has_messages: bool, plan_card: bool) -> bool {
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
fn sync_agent_state(row: &SessionRow, engine: &dyn LiveEngine, deps: &PickupDeps) {
    let session_id = row.id.as_str();
    let Some(launched) = deps.live.options(session_id) else { return };
    let view = LiveView { options: Some(launched), agent_model: engine.model(), ..LiveView::default() };
    let Some(model) = agent_model_move(&view) else { return };
    let report = session_device::SessionReport { model: Some(model.clone()), ..session_device::SessionReport::default() };
    if let Err(err) = session_device::report(&deps.coding.trpc, session_id, &report) {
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
    pub sessions: &'a [SessionRow],
    /// Every visible `messages` row that lives in a session (#EXP-1730: its
    /// own `session_id`, `domain::message_session::key_messages_by_session`).
    pub messages: &'a [MessageRow],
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
        sessions: &[SessionRow],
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
    Launch { session: SessionRow },
    /// A `running`/`idle` row on this device with NO engine here (the host
    /// restarted, or an agent's process exited idle) that has pending person
    /// messages: re-spawn the SAME row's agent CLI from its run record
    /// (native resume) with the first of `messages` as the seed prompt
    /// (consumed once sent); the rest are handed once it is live. FEED-129:
    /// EVERY pending message rides along (oldest first) — a wake refused
    /// for an older set is retried the moment a NEW message arrives, which
    /// the oldest alone could never show ([`LiveRegistry::refused_before`]).
    Resume { session: SessionRow, messages: Vec<MessageRow> },
    /// EXP-1341: a PERSISTENT root (`domain::session_kind`, an agent) on
    /// this device reading `running`/`idle` with NO engine here and nothing
    /// pending (its device came back, its process is gone): [`revive_session`]
    /// resumes it from its run record with no prompt (it idles, waiting), or
    /// with no record launches it from its brief. Once per absence
    /// ([`LiveRegistry::revive_held`]).
    Revive { session: SessionRow },
    /// EXP-1374: a NON-persistent `running`/`idle` row on this device with
    /// no engine here and nothing pending whose run was INTERRUPTED mid-turn
    /// (`blocked.kind` `device_offline` | `restarted`, `blocked.resume`):
    /// [`continue_interrupted`] resumes the SAME row from its run record
    /// with [`continue_prompt`] as a device-made seed turn (nothing to
    /// consume). Once per absence ([`LiveRegistry::revive_held`]).
    Continue { session: SessionRow },
    /// Pending person messages of a LIVE session not yet handed to its
    /// engine, oldest first: `EngineSession::deliver(id, body)` each.
    Deliver { session_id: String, messages: Vec<MessageRow> },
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
    Switch { session: SessionRow, account: String, messages: Vec<MessageRow> },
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

/// EXP-1542: the server-emitted event recording a move (`session.moved`,
/// payload `{sessionId, continuationId, fromDeviceId, toDeviceId}`) and its
/// source's hand-off (`session.handed_off`, payload `{moveId, outcome}`).
pub const SESSION_MOVED_EVENT: &str = "session.moved";
pub const SESSION_HANDED_OFF_EVENT: &str = "session.handed_off";

/// EXP-1542 (#FEED-169): one move as the server recorded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveRecord {
    /// The `session.moved` event's id.
    pub id: String,
    /// The row that moved (a relocation's ended row, a revived root).
    pub session_id: String,
    pub from_device_id: String,
    /// A `session.handed_off` record names it: nothing left to do.
    pub handed_off: bool,
}

/// EXP-1542: the moves in the synced `events` (SERVER-emitted only: an
/// agent's `events_emit` of the same name is no record).
pub fn move_records(events: &[domain::rows::EventRow]) -> Vec<MoveRecord> {
    let by_server = |event: &&domain::rows::EventRow| event.emitted_by.as_deref() == Some("server");
    let field = |event: &domain::rows::EventRow, key: &str| {
        event
            .payload
            .as_ref()
            .and_then(|payload| payload.get(key))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let handed: HashSet<String> = events
        .iter()
        .filter(by_server)
        .filter(|event| event.name.as_deref() == Some(SESSION_HANDED_OFF_EVENT))
        .filter_map(|event| field(event, "moveId"))
        .collect();
    let mut moves: Vec<MoveRecord> = events
        .iter()
        .filter(by_server)
        .filter(|event| event.name.as_deref() == Some(SESSION_MOVED_EVENT))
        .filter_map(|event| {
            Some(MoveRecord {
                id: event.id.clone(),
                session_id: field(event, "sessionId")?,
                from_device_id: field(event, "fromDeviceId")?,
                handed_off: handed.contains(&event.id),
            })
        })
        .collect();
    moves.sort_by(|a, b| a.id.cmp(&b.id));
    moves
}

/// How close to its end a live row's moved line must be for
/// [`relocated_just_now`] (the server writes both in one transaction).
const RELOCATED_WINDOW_MS: i64 = 120_000;

/// EXP-1542: a LIVE engine's row ended because it was RELOCATED from this
/// device, read before the move's record synced: the row still names this
/// device, is on a branch, and its conversation holds the server's moved
/// line written with its end (within [`RELOCATED_WINDOW_MS`] of
/// `ended_at`). A session that moved HERE earlier and ended here later
/// carries an old line: never a match.
pub fn relocated_just_now(row: &SessionRow, messages: &[&MessageRow], device_id: &str) -> bool {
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
///   [`SessionRow::continue_interruption`]), unless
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
    let opened: Vec<Cow<'_, MessageRow>> = input
        .messages
        .iter()
        .map(|m| {
            let unconsumed = m.consumed_at.as_deref().is_none_or(str::is_empty);
            if is_sealed_message(m) && (unconsumed || held_open.contains(m.id.as_str())) {
                Cow::Owned(open_for_agent(m))
            } else if unconsumed && m.seal == Some(SealState::Unreadable) {
                // #EXP-1479: a row the sync store opened in place and could
                // never read reads the locked placeholder, as a raw one does.
                Cow::Owned(MessageRow { body: Some(crate::sealing::LOCKED_TEXT.to_string()), ..m.clone() })
            } else {
                Cow::Borrowed(m)
            }
        })
        .collect();
    let all_messages: Vec<&MessageRow> = opened.iter().map(|m| m.as_ref()).collect();
    let rows: HashMap<&str, &SessionRow> =
        input.sessions.iter().map(|row| (row.id.as_str(), row)).collect();
    let messages: HashMap<&str, &MessageRow> =
        all_messages.iter().map(|row| (row.id.as_str(), *row)).collect();
    // EXP-1329: pending INPUT — a person's message or another session's (a
    // child's report), the latter worded as its turn ([`input_text`]).
    let inputs: Vec<MessageRow> = all_messages
        .iter()
        .copied()
        .filter(|m| is_pending_input(m) && !awaits_key(m))
        .map(|m| MessageRow {
            body: Some(with_issue_brief(
                &with_attachment_embeds(&input_text(m, input.sessions, input.member_inputs), &m.attachment_ids),
                m.issue_brief.as_deref(),
            )),
            ..m.clone()
        })
        .collect();
    let mut pending: HashMap<&str, Vec<&MessageRow>> = HashMap::new();
    for message in &inputs {
        pending.entry(message.session_id.as_str()).or_default().push(message);
    }
    for queue in pending.values_mut() {
        queue.sort_by(|a, b| message_order(a, b));
    }
    // EXP-1280: answered tool-posted cards, worded as the agent's next turn
    // (`domain::plan_card::answer_text`), oldest first per session.
    let answered_cards: Vec<MessageRow> = all_messages
        .iter()
        .copied()
        .filter(|m| is_answered_tool_card(m) && !awaits_key(m))
        .map(|m| MessageRow { body: Some(answered_card_input(m, input.member_inputs)), ..m.clone() })
        .collect();
    let mut answered: HashMap<&str, Vec<&MessageRow>> = HashMap::new();
    for card in &answered_cards {
        answered.entry(card.session_id.as_str()).or_default().push(card);
    }
    for queue in answered.values_mut() {
        queue.sort_by(|a, b| message_order(a, b));
    }

    // #LOGS-11: each session's own open plan cards, grouped once (was a
    // scan of every message per live session).
    let mut open_plan_cards: HashMap<&str, Vec<&MessageRow>> = HashMap::new();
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
        let gone = rows
            .get(session_id)
            .map_or(true, |row| row.status_is(SESSION_STATUS_ENDED));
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
    let mut starts: Vec<(&SessionRow, PickupAction)> = Vec::new();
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
            let mut queue: Vec<MessageRow> = pending
                .get(row.id.as_str())
                .map(|queue| queue.iter().map(|m| (*m).clone()).collect())
                .unwrap_or_default();
            queue.extend(answered.get(row.id.as_str()).into_iter().flatten().map(|m| (*m).clone()));
            if !queue.is_empty() {
                starts.push((row, PickupAction::Resume { session: row.clone(), messages: queue }));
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
    let mut deliveries: Vec<(&MessageRow, PickupAction)> = Vec::new();
    let mut answers: Vec<(&MessageRow, PickupAction)> = Vec::new();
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
        let fresh: Vec<&MessageRow> = pending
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
        let cards: Vec<&MessageRow> = answered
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

static MEMORY_HOLD: std::sync::Mutex<Option<crate::memory_guard::MemoryHold>> = std::sync::Mutex::new(None);

/// [`hold_for_memory`] against this machine's `MemAvailable` and floor,
/// with this process's hold.
pub fn drop_memory_held(actions: &mut Vec<PickupAction>) -> Vec<(String, String)> {
    if !actions.iter().any(PickupAction::starts_engine) && !memory_held() {
        return Vec::new();
    }
    let mut hold = locked(&MEMORY_HOLD);
    let hold = hold.get_or_insert_with(Default::default);
    hold_for_memory(hold, actions, crate::memory_guard::read_available(), crate::memory_guard::floor())
}

/// Whether the last pass held starts for memory (hosts run a pass on their
/// beat meanwhile: memory coming back moves no row).
pub fn memory_held() -> bool {
    locked(&MEMORY_HOLD).as_ref().is_some_and(|hold| hold.short)
}

/// Post [`hold_for_memory`]'s reasons into their sessions, off the caller's
/// thread (each reaches the session's parent through the bus).
pub fn tell_memory_held(trpc: std::sync::Arc<api::TrpcClient>, tell: Vec<(String, String)>) {
    if tell.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("exp-memory-hold".to_string()).spawn(move || {
        for (session_id, reason) in tell {
            if let Err(err) = device_reply(&trpc, &session_id, &reason) {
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
fn switch_target(row: &SessionRow, view: &LiveView, has_messages: bool) -> Option<String> {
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
fn row_walled(row: &SessionRow) -> bool {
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
pub fn write_back_card(trpc: std::sync::Arc<api::TrpcClient>, mut input: api::sessions::AnswerInput) {
    let spawned = std::thread::Builder::new().name("resolve-card".to_string()).spawn(move || {
        if input.sealed_card.is_none() {
            input.sealed_card = sealed_answer(&input);
        }
        if let Err(err) = api::sessions::resolve_card(&trpc, &input) {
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
pub fn is_pending_input(message: &MessageRow) -> bool {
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
pub fn is_answered_tool_card(message: &MessageRow) -> bool {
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
pub fn answered_card_text(message: &MessageRow) -> String {
    message.card.as_ref().map(domain::plan_card::answer_text).unwrap_or_default()
}

/// #EXP-2119 (transcript-grouping.json MEMBER INPUTS): [`answered_card_text`]
/// as the agent gets it: in a team agent's GROUP CHAT root the member who
/// answered (the server's clear `answeredBy`; absent = a session answered)
/// words it like their message ([`input_text`]).
pub fn answered_card_input(message: &MessageRow, members: &MemberInputs) -> String {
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
fn is_open_own_plan_card(message: &MessageRow) -> bool {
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
pub fn input_text(message: &MessageRow, sessions: &[SessionRow], members: &MemberInputs) -> String {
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
fn action_card(message: &MessageRow) -> Option<domain::chat_express::ActionCard> {
    if message.card_kind() != Some("action") {
        return None;
    }
    serde_json::from_value(message.card.clone()?).ok()
}

/// #EXP-1772: the marker key a pending input is tagged with: only a message
/// whose card is an `event` has one (`schedule` = a schedule firing, a
/// `trigger_fired` without a name; `event` = an event firing or any other
/// event; the PR lines by name; `session` = any `session_*` status line).
pub fn input_tag(message: &MessageRow) -> Option<&'static str> {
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

fn input_body_text(message: &MessageRow, sessions: &[SessionRow]) -> String {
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

fn message_order(a: &MessageRow, b: &MessageRow) -> std::cmp::Ordering {
    (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id))
}

// --- EXP-1458: sealed content ------------------------------------------------

/// A row whose body or card is sealed (`exp-sealed:` / `{.., sealed}`).
fn is_sealed_message(message: &MessageRow) -> bool {
    message.body.as_deref().is_some_and(|body| body.starts_with(crate::sealing::SEALED_BODY_PREFIX))
        || message.card.as_ref().is_some_and(|card| card.get("sealed").is_some())
}

/// #EXP-1479: a row the sync store opened IN PLACE (the desktop's
/// collections, `sync::sealed::Opener`) while this install held no key for
/// its epoch yet (`noKey`): its body reads empty and its card only the clear
/// part. It is not handed on — a wake would seed an empty turn and consume
/// the person's message unread — but waits: the store re-opens it once a
/// holder wraps the key, and the next pass delivers the real text.
fn awaits_key(message: &MessageRow) -> bool {
    message.seal == Some(SealState::Locked)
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
fn open_for_agent(message: &MessageRow) -> MessageRow {
    let (mut opened, no_key) = crate::sealing::open_message_keyed(message);
    if no_key {
        opened.seal = Some(SealState::Locked);
    }
    let was_sealed = message.card.as_ref().is_some_and(|card| card.get("sealed").is_some());
    if let (true, Some(card)) = (was_sealed, opened.card.as_ref()) {
        if card.get("sealed").is_none() && matches!(opened.card_kind(), Some("plan" | "question")) {
            remember_sealed_card(&message.id, &message.session_id, card);
        }
    }
    opened
}

/// How many sealed cards [`remember_sealed_card`] keeps.
const SEALED_CARDS_KEPT: usize = 128;

/// `messages.id` → (session, the card's FULL opened form), newest last.
static SEALED_CARDS: std::sync::Mutex<Vec<(String, String, serde_json::Value)>> = std::sync::Mutex::new(Vec::new());

/// EXP-1458: the full form of a SEALED question/plan card (the engine's
/// outbox after posting it, the pickup after opening it), so a device
/// write-back ([`write_back_card`]) can re-seal it with the answer.
pub fn remember_sealed_card(message_id: &str, session_id: &str, card: &serde_json::Value) {
    let mut cards = locked(&SEALED_CARDS);
    cards.retain(|(id, _, _)| id != message_id);
    cards.push((message_id.to_string(), session_id.to_string(), card.clone()));
    let excess = cards.len().saturating_sub(SEALED_CARDS_KEPT);
    cards.drain(..excess);
}

fn sealed_card_of(message_id: &str) -> Option<(String, serde_json::Value)> {
    locked(&SEALED_CARDS)
        .iter()
        .find(|(id, _, _)| id == message_id)
        .map(|(_, session, card)| (session.clone(), card.clone()))
}

/// The `sealedCard` of a device write-back, `None` when the card is not a
/// sealed one this process knows (or sealing is impossible now: the
/// plaintext answer goes as ever).
fn sealed_answer(input: &api::sessions::AnswerInput) -> Option<serde_json::Value> {
    // #EXP-1561: a dismiss carries no answer; the server stamps the clear
    // fields beside the envelope.
    if input.dismissed == Some(true) {
        return None;
    }
    let (session_id, card) = sealed_card_of(&input.message_id)?;
    let answered = answered_card(&card, input)?;
    let sealed = crate::sealing::seal_card_for_session(&session_id, &answered)
        .map_err(|err| log::warn!("pickup: the answer to {} could not be sealed: {err}", input.message_id))
        .ok()?;
    sealed.get("sealed").is_some().then_some(sealed)
}

/// EXP-1458: the card with its answer in it, the server's `answeredCard`
/// (apps/web lib/sessions/card-answer.ts) for the card it can no longer
/// read: a question takes `answer` + `answers` (the picked labels, else the
/// free text), a plan `decision` + `fresh` + `feedback` (+ `answers`);
/// either may carry `surfaceData`. `None` = nothing to answer it with.
pub fn answered_card(card: &serde_json::Value, input: &api::sessions::AnswerInput) -> Option<serde_json::Value> {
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
    trpc: &api::TrpcClient,
    session_id: &str,
    key_wait: std::time::Duration,
) -> Result<session_device::SessionBrief, ApiError> {
    let mut brief = session_device::brief(trpc, session_id)?;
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
        let opened = crate::sealing::open_body_text_waiting(&root(), sealed, key_wait, SEALED_REQUEST_STEP);
        if opened.is_none() {
            log::warn!("pickup: the sealed request of session {session_id} stays locked on this install");
        }
        let request = opened.unwrap_or_else(|| crate::sealing::LOCKED_TEXT.to_string());
        brief.brief = brief_with_request(&brief.brief, &request_with_attachments(&request, &brief.sealed_attachments));
    }
    // #EXP-2119 (AWAITS): the `empty` text is only an older device's turn.
    if brief.awaits_message {
        brief.brief.clear();
    }
    Ok(brief)
}

/// [`fetch_brief_waiting`] without waiting (a resume / wake: the brief only
/// names the issues, the request already ran).
fn fetch_brief(trpc: &api::TrpcClient, session_id: &str) -> Result<session_device::SessionBrief, ApiError> {
    fetch_brief_waiting(trpc, session_id, std::time::Duration::ZERO)
}

/// The row a launch / wake prepares from: its root noted for the engine's
/// sealing (a row that names one: a row rebuilt from a run record does
/// not), its title opened.
fn opened_launch_row(row: &SessionRow) -> SessionRow {
    if row.root_id.as_deref().is_some_and(|root| !root.is_empty()) {
        crate::sealing::note_sessions(std::slice::from_ref(row));
    }
    match row.sealed_title.as_deref().filter(|t| !t.is_empty()) {
        None => row.clone(),
        Some(_) => SessionRow { title: crate::sealing::open_session_title(row), ..row.clone() },
    }
}

/// A device-written reply (a refusal, a failed start) sealed to the
/// session's tree; #EDE-97: plaintext only into a clear tree, otherwise a
/// reply that cannot be sealed is not sent (the `Err` says why; callers log).
pub fn device_reply(trpc: &api::TrpcClient, session_id: &str, text: &str) -> Result<String, String> {
    let body = crate::sealing::seal_body_for_session(session_id, text)
        .map_err(|err| format!("it could not be encrypted ({err})"))?;
    // #FEED-297: a sealed line reaches a listener in ANOTHER tree (the
    // Assistant that started this session) only as its own copy; without
    // one that listener read "A private chat replied." for every failed
    // start, never the reason. The engine's outbox does the same.
    let mut extras = session_device::ReplyExtras::default();
    if body.starts_with(crate::sealing::SEALED_BODY_PREFIX) {
        match session_device::listeners(trpc, session_id) {
            Ok(trees) => {
                let copies: Vec<_> =
                    trees.iter().filter_map(|tree| crate::sealing::listener_copy(tree, text)).collect();
                extras.listener_copies = (!copies.is_empty()).then_some(copies);
            }
            Err(err) => log::warn!("pickup: sessions.listeners of {session_id} failed: {err}"),
        }
    }
    session_device::reply_sealed(trpc, session_id, &body, None, &extras)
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
fn key_and_reseal_at_claim(trpc: &std::sync::Arc<api::TrpcClient>, row: &SessionRow, device_id: &str) {
    let root = row.root_id_or_self().to_string();
    if (row.is_root() && row.clear_tree) || crate::sealing::tree_clear(&root) {
        return;
    }
    if crate::sealing::sealer().is_err() {
        log::info!("pickup: no key holder at the claim of {}: its keying and re-seal wait for one", row.id);
        let (trpc, held, device_id) = (std::sync::Arc::clone(trpc), row.clone(), device_id.to_string());
        crate::sealing::hold_claim(&row.id, Box::new(move || key_and_reseal(&trpc, &held, &device_id)));
        return;
    }
    key_and_reseal(trpc, row, device_id);
}

/// [`key_and_reseal_at_claim`] with a key holder up.
fn key_and_reseal(trpc: &api::TrpcClient, row: &SessionRow, device_id: &str) {
    let root = row.root_id_or_self().to_string();
    // Never a clear tree here (the claim returned on one).
    let clear = false;
    if row.is_root() && crate::sealing::claim_keys(clear, row.seal_epoch.is_some() || crate::sealing::tree_keyed(&root)) {
        crate::sealing::ensure_tree_key(&row.id);
    }
    if !crate::sealing::tree_keyed(&root) {
        return;
    }
    let target = match session_device::reseal_target(trpc, &row.id, device_id) {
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
            if let Err(err) = session_device::reseal(trpc, &row.id, device_id, &target.message_id, &body) {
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
    /// `{data_dir}/session-claims/<id>.lock`; `None` for an id that is not
    /// a plain path segment (server ids are untrusted here; real ones are
    /// UUIDs).
    pub fn path(data_dir: &std::path::Path, session_id: &str) -> Option<std::path::PathBuf> {
        let plain = !session_id.is_empty()
            && session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        plain.then(|| data_dir.join(CLAIMS_DIR).join(format!("{session_id}.lock")))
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
    unsettled: std::sync::Mutex<HashMap<String, (SessionRow, u32)>>,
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
    pub fn settle_handed(&self, messages: &[MessageRow]) {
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

    /// EXP-1334: a row that echoes the device's own model report
    /// ([`sync_agent_state`]) clears its stale mark
    /// ([`LaunchedOptions::model_reported`]): from then on a row showing the
    /// other value is a person's pick. Hosts call it with the pass's rows
    /// before [`Self::live_views`].
    pub fn settle_options(&self, sessions: &[SessionRow]) {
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
        sessions: &[SessionRow],
        in_flight: &HashSet<String>,
    ) -> Vec<PickupAction> {
        let rows: HashMap<&str, &SessionRow> =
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
    fn note_unsettled(&self, row: &SessionRow) -> u32 {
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
    ) -> Option<api::sessions::AnswerInput> {
        let mut entries = self.lock();
        let entry = entries.get_mut(session_id)?;
        let message_id = card_message_for(&entry.engine.open_cards(), question_id)?;
        if !entry.answered.insert(message_id.clone()) {
            return None;
        }
        Some(api::sessions::AnswerInput { message_id, answer, decision, fresh, feedback, ..Default::default() })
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
    fn refused_before(&self, session_id: &str, pending: &[&MessageRow]) -> bool {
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
    fn note_refused(&self, session_id: &str, pending: &[&MessageRow], reason: &str) {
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
    fn take_owed(&self, pending: &mut Vec<&MessageRow>, owed: &[String]) -> Vec<String> {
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
    let trpc = std::sync::Arc::clone(&deps.coding.trpc);
    let session_id = session_id.to_string();
    let spawned = std::thread::Builder::new().name("exp-pickup-consume".to_string()).spawn(move || {
        for wait in CONSUME_RETRY {
            match session_device::consume(&trpc, &session_id, &ids) {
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
fn ack_received(deps: &PickupDeps, session_id: &str, messages: &[&MessageRow]) {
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
    let trpc = std::sync::Arc::clone(&deps.coding.trpc);
    let session_id = session_id.to_string();
    let spawned = std::thread::Builder::new().name("exp-pickup-delivered".to_string()).spawn(move || {
        for wait in CONSUME_RETRY {
            match api::sessions::delivered(&trpc, &session_id, &ids) {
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
fn transient(err: &ApiError) -> bool {
    match err {
        ApiError::Transport { .. } => true,
        ApiError::Http { status, .. } => *status >= 500 || *status == 408 || *status == 429,
        _ => false,
    }
}

/// A prepare failure worth another attempt: git/IO (a clone or fetch over a
/// flaky network) and transient API errors; an API refusal is final.
fn prepare_transient(err: &crate::CodingError) -> bool {
    match err {
        crate::CodingError::Api(err) => transient(err),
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
/// - a genuine refusal (a disabled prepare, a 4xx brief, a failed spawn) is
///   replied, then a chat is reported `ended`, an agent `idle`.
pub fn launch_queued(row: &SessionRow, deps: &PickupDeps) -> Result<LaunchQueued, String> {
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
        match session_device::claim(&deps.coding.trpc, &row.id, Some(&deps.device_id), None) {
            Ok(()) => break,
            Err(ApiError::Http { status, message }) if claim_refused(status) => {
                deps.live.settle(&row.id);
                log::info!("pickup: session {} not claimed ({status}): {message}", row.id);
                if !claim_lost(status) {
                    locked(&deps.live.claim_refused).insert(row.id.clone(), row.updated_at.clone());
                    let reason = format!("Couldn't start this session: {message}");
                    if let Err(err) = device_reply(&deps.coding.trpc, &row.id, &reason) {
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
    key_and_reseal_at_claim(&deps.coding.trpc, row, &deps.device_id);
    let brief = match fetch_brief_waiting(&deps.coding.trpc, &row.id, SEALED_REQUEST_WAIT) {
        Ok(brief) => brief,
        Err(err) if transient(&err) => {
            return Err(gave_up(err.to_string()));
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
    say_start_failed(&deps.coding.trpc, session_id, &start_failure(error), Some(&deps.device_id), || {
        let tried: Vec<String> =
            tried.iter().filter(|id| locked(&deps.live.consuming).insert((*id).clone())).cloned().collect();
        if !tried.is_empty() {
            if let Err(err) = session_device::consume(&deps.coding.trpc, session_id, &tried) {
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
    trpc: &api::trpc::TrpcClient,
    session_id: &str,
    reason: &str,
    device_id: Option<&str>,
    before_report: impl FnOnce(),
) {
    if let Err(err) = device_reply(trpc, session_id, reason) {
        log::warn!("pickup: start failure of session {session_id} not replied: {err}");
    }
    before_report();
    let report = start_failed_report(device_id, &crate::agent_accounts::now_iso());
    if let Err(err) = session_device::report(trpc, session_id, &report) {
        log::warn!("pickup: failed start of session {session_id} not reported: {err}");
    }
}

/// EXP-1536 (FEED-168): [`fail_start`]'s report — idle, not busy, and
/// blocked `start_failed` since `now` (RFC 3339), so the session reads
/// `Couldn't start` under Needs you, never Idle. `handled`: the server says
/// no wall and sends no push (the "Could not start" reply already reached
/// the sender). Stamped with `device_id`: a stale host flags nothing.
/// EXP-1542: [`settle_unstarted_on`] reports the same flag.
pub fn start_failed_report(device_id: Option<&str>, now: &str) -> session_device::SessionReport {
    session_device::SessionReport {
        blocked: Some(Some(session_device::BlockedInput {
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
    rows: &[MessageRow],
    deps: &PickupDeps,
) -> Result<Vec<String>, WakeError> {
    deliver(session_id, None, rows, deps)
}

/// [`deliver_messages`] for a [`PickupAction::Resume`]: the row is known, so
/// its CURRENT pickers (model, effort, computer use) drive the resume, and a
/// session with no run record left here (a purged record) starts afresh
/// from its brief, the messages delivered after it.
pub fn resume_session(
    row: &SessionRow,
    rows: &[MessageRow],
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
pub fn is_new_conversation(message: &MessageRow) -> bool {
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
    rows: Vec<MessageRow>,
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
    row: Option<&SessionRow>,
    rows: &[MessageRow],
    deps: &PickupDeps,
) -> Result<Vec<String>, WakeError> {
    // EXP-1280: an answered tool card rides a Resume too (its body is the
    // answer text, [`plan`]).
    let mut pending: Vec<&MessageRow> = rows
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
    let brief = fetch_brief(&deps.coding.trpc, session_id)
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
                if let Err(err) = device_reply(&deps.coding.trpc, session_id, &reason) {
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
pub fn revive_session(row: &SessionRow, deps: &PickupDeps) -> Result<(), WakeError> {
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
            if let Err(err) = crate::idle_session_on(&deps.coding.trpc, session_id, Some(&deps.device_id)) {
                log::warn!("pickup: unrevived session {session_id} not reported: {err}");
            }
        }
        reason
    };
    let brief = fetch_brief(&deps.coding.trpc, session_id)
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
            if let Err(err) = crate::idle_session_on(&deps.coding.trpc, session_id, Some(&deps.device_id)) {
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
pub fn reclaim_step(row: &SessionRow, pending: bool, recorded: bool) -> ReclaimStep {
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
pub fn settle_unstarted_on(trpc: &api::trpc::TrpcClient, session_id: &str, device_id: Option<&str>) {
    log::warn!("pickup: session {session_id} was claimed but never started here");
    say_start_failed(trpc, session_id, UNSTARTED_REPLY, device_id, || {});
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
pub fn continue_after_restart(row: &SessionRow, deps: &PickupDeps) -> Result<bool, String> {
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
    let brief = fetch_brief(&deps.coding.trpc, session_id)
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
/// ([`SessionRow::continue_interruption`]): then [`continue_prompt`].
pub fn revive_prompt(row: &SessionRow) -> String {
    row.continue_interruption().map(continue_prompt).unwrap_or_default()
}

/// EXP-1374: [`PickupAction::Continue`] — resume an interrupted mid-turn
/// run from its run record (same worktree/branch, native CLI resume) with
/// [`continue_prompt`] as the seed turn. Once per absence: an engine that
/// comes up settles it ([`LiveRegistry::insert_for`]); a transient failure
/// (the brief) backs off like a revive; no run record here leaves the row
/// alone (the server's `resumeMinutes` rule hands it to a person); a
/// refused prepare or spawn is replied and the row idled ([`refuse`]).
pub fn continue_interrupted(row: &SessionRow, deps: &PickupDeps) -> Result<(), WakeError> {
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
    let brief = match fetch_brief(&deps.coding.trpc, session_id) {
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
fn continue_walled(row: &SessionRow, deps: &PickupDeps) -> Result<(), WakeError> {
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
    let brief = fetch_brief(&deps.coding.trpc, session_id)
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
fn continue_memory_waited(row: &SessionRow, deps: &PickupDeps) -> Result<(), WakeError> {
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
    let brief = fetch_brief(&deps.coding.trpc, session_id)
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
    row: &SessionRow,
    record: RunRecord,
    claim: ClaimLock,
    brief: session_device::SessionBrief,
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
                &deps.coding.trpc,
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
    let trpc = std::sync::Arc::clone(&deps.coding.trpc);
    let session_id = session_id.to_string();
    let thread_key = key.clone();
    let spawned = std::thread::Builder::new().name("exp-pickup-hand-off".to_string()).spawn(move || {
        let live = crate::run_cleanup::LiveHolders::default().with_registry(&data_dir, &session_id);
        let id8 = crate::run_cleanup::session_id8(&session_id);
        let outcome = crate::run_cleanup::hand_off_moved_branch(&cleanup, &live, &id8);
        log::info!("pickup: moved session {session_id} handed off {}: {outcome:?}", cleanup.branch);
        if let crate::run_cleanup::HandOff::Parked(parked) = &outcome {
            if cleanup.worktree.is_dir() {
                crate::run_cleanup::post_leftover_note(&trpc, &session_id, parked);
            }
        }
        let done = crate::run_cleanup::report_hand_off(&trpc, &move_id, &outcome);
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
    let report = session_device::SessionReport {
        account: Some(running.to_string()),
        ..session_device::SessionReport::default()
    };
    if let Err(err) = session_device::report(&deps.coding.trpc, session_id, &report) {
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
    row: &SessionRow,
    target: &str,
    prompt: Option<&str>,
    messages: &[MessageRow],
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
    let mut pending: Vec<&MessageRow> = messages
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
    let stay = |record: &mut RunRecord, pending: &[&MessageRow]| {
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
            if let Err(err) = device_reply(&deps.coding.trpc, session_id, &reason) {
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
    let mut switching = SwitchingShown { trpc: account_moves.then_some(&*deps.coding.trpc), session_id, blocked: row_wall(row) };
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
    let brief = fetch_brief(&deps.coding.trpc, session_id)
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
            switching.trpc = None;
            let running = session_device::SessionReport {
                status: Some(session_device::ReportStatus::Running),
                ..session_device::SessionReport::default()
            };
            if let Err(err) = session_device::report(&deps.coding.trpc, session_id, &running) {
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
    trpc: Option<&'a api::trpc::TrpcClient>,
    session_id: &'a str,
    blocked: Option<session_device::BlockedInput>,
}

impl Drop for SwitchingShown<'_> {
    fn drop(&mut self) {
        if let Some(trpc) = self.trpc.take() {
            report_switch_settled(trpc, self.session_id, self.blocked.take());
        }
    }
}

/// EXP-804: the usage wall `row` carries (`sessions.blocked`, the server's
/// `codingSessionBlockedSchema`), in `sessions.report` terms; `None` = no
/// wall. Marked `handled`: the server already ran its notification verdict
/// on this very wall when the device first reported it, so putting it back
/// is never a NEW wall (no second push).
fn row_wall(row: &SessionRow) -> Option<session_device::BlockedInput> {
    let wall = row.blocked.as_ref().filter(|wall| wall.is_object())?;
    let text = |key: &str| wall.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
    Some(session_device::BlockedInput {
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
    let report = session_device::SessionReport {
        busy: Some(true),
        blocked: Some(None),
        ..session_device::SessionReport::default()
    };
    if let Err(err) = session_device::report(&deps.coding.trpc, session_id, &report) {
        log::warn!("pickup: switching state of {session_id} not reported: {err}");
    }
}

/// EXP-1281: clear a [`report_switching`] that led nowhere (no target, a
/// failed switch): not busy — and the wall the switching state
/// lifted (`blocked`, as the row carried it) put back, else a walled run
/// that stays on its login shows no "Usage limit" and its engine's next
/// `blocked` report reads as a brand-new wall (another push). Best-effort.
pub fn report_switch_settled(trpc: &api::trpc::TrpcClient, session_id: &str, blocked: Option<session_device::BlockedInput>) {
    let report = session_device::SessionReport {
        busy: Some(false),
        blocked: blocked.map(Some),
        ..session_device::SessionReport::default()
    };
    if let Err(err) = session_device::report(trpc, session_id, &report) {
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
            let report = session_device::SessionReport {
                model: Some(model.clone()),
                ..session_device::SessionReport::default()
            };
            if let Err(err) = session_device::report(&deps.coding.trpc, session_id, &report) {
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
fn mcp_pick_moved(row: &SessionRow, deps: &PickupDeps) -> bool {
    let session_id = row.id.as_str();
    let launched = deps.live.options(session_id);
    let launched_mcp = launched.as_ref().and_then(|options| options.mcp.clone());
    let launched_skills = launched.and_then(|options| options.skills);
    let mcp_moved = launched_mcp.is_some()
        && match session_device::mcp_picks(&deps.coding.trpc, session_id) {
            Ok(pick) => launched_mcp.as_ref() != Some(&pick),
            Err(err) => {
                log::warn!("pickup: session {session_id}'s MCP pick not read: {err}");
                false
            }
        };
    let skills_moved = !mcp_moved
        && launched_skills.is_some()
        && match session_device::skill_picks(&deps.coding.trpc, session_id) {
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
    messages: &[&MessageRow],
    deps: &PickupDeps,
) -> Vec<String> {
    let ids: Vec<String> = messages.iter().map(|m| m.id.clone()).collect();
    for message in messages {
        let body = message.body.clone().unwrap_or_default();
        // An answered tool card is the person's answer. #FEED-298: a firing
        // (a schedule tick, an event: an `event` card the server authors as
        // the member so every device delivers it) is no person's turn.
        if (message.is_from_user() && input_tag(message).is_none()) || is_answered_tool_card(message) {
            engine.deliver(message.id.clone(), body);
        } else {
            engine.deliver_wake(message.id.clone(), body);
        }
    }
    deps.live.mark_handed(session_id, &ids);
    // #FEED-237: received = the one check (a re-delivery acks nothing new).
    ack_received(deps, session_id, messages);
    ids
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
    launched_for: Option<&SessionRow>,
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
    if let Err(err) = device_reply(&deps.coding.trpc, session_id, reason) {
        log::warn!("pickup: refusal of session {session_id} not replied: {err}");
    }
    let settled = if persistent || waking {
        crate::idle_session_on(&deps.coding.trpc, session_id, Some(&deps.device_id))
    } else {
        crate::end_session(&deps.coding.trpc, session_id)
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
    pending: &[&MessageRow],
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
        if let Err(err) = session_device::consume(&deps.coding.trpc, session_id, &tried) {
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
    if let Err(err) = device_reply(&deps.coding.trpc, session_id, reason) {
        log::warn!("pickup: failed wake of session {session_id} not replied: {err}");
    }
    let report = start_failed_report(Some(&deps.device_id), &crate::agent_accounts::now_iso());
    match session_device::report(&deps.coding.trpc, session_id, &report) {
        Ok(()) => {}
        Err(err) if start_failed_rejected(&err) => {
            log::warn!("pickup: failed wake of session {session_id} not flagged ({err}); idling it");
            if let Err(err) = crate::idle_session_on(&deps.coding.trpc, session_id, Some(&deps.device_id)) {
                log::warn!("pickup: failed wake of session {session_id} not reported: {err}");
            }
        }
        Err(err) => log::warn!("pickup: failed wake of session {session_id} not flagged: {err}"),
    }
}

/// #FEED-183 (review): the server REFUSED the `start_failed` report's shape
/// (an older server's validation: HTTP 400 BAD_REQUEST), as opposed to a
/// report that may have landed (a timeout, the network, a 5xx).
fn start_failed_rejected(err: &ApiError) -> bool {
    matches!(err, ApiError::Http { status: 400, .. })
}


/// A session row rebuilt from its run record, for a wake with no row at
/// hand: the recorded agent/model/effort/account/workspace (computer use is
/// not recorded, so it stays off).
fn row_from_record(record: &RunRecord, device_id: &str) -> SessionRow {
    let some = |value: &str| (!value.trim().is_empty()).then(|| value.to_string());
    SessionRow {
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
        repository_id: record.repository_id.clone(),
        branch: record.branch.clone(),
        status: Some(SESSION_STATUS_IDLE.to_string()),
        title: record.title.clone(),
        ..SessionRow::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::CodingAgent;
    use crate::run_registry::RunKind;
    use crate::test_support::{
        canned_server, canned_server_recording, make_deps, temp_dir, FakeWorktrees, REPORT_OK,
        RESOLVE_NONE, SKILLS_NONE,
    };
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    const DEV: &str = "dev-1";

    fn session(id: &str, status: &str, device: &str, created_at: &str) -> SessionRow {
        SessionRow {
            id: id.to_string(),
            team_id: Some("team-1".to_string()),
            device_id: Some(device.to_string()),
            cli: Some("claude".to_string()),
            status: Some(status.to_string()),
            title: Some("Code review".to_string()),
            created_at: Some(created_at.to_string()),
            ..SessionRow::default()
        }
    }

    fn agent(id: &str, status: &str) -> SessionRow {
        SessionRow {
            agent_id: Some("ag-triage".to_string()),
            ..session(id, status, DEV, "2026-10-01T00:00:00Z")
        }
    }

    fn message(id: &str, session_id: &str, created_at: &str) -> MessageRow {
        MessageRow {
            id: id.to_string(),
            session_id: session_id.to_string(),
            author_kind: Some("user".to_string()),
            body: Some(format!("body of {id}")),
            created_at: Some(created_at.to_string()),
            ..MessageRow::default()
        }
    }

    fn card(id: &str, session_id: &str, answered: bool) -> MessageRow {
        MessageRow {
            author_kind: Some("agent".to_string()),
            body: Some(String::new()),
            card: Some(serde_json::json!({
                "kind": "question", "question": "Which?", "options": ["a", "b"],
                "questionId": "q-1", "answer": "a",
            })),
            answered_at: answered.then(|| "2026-10-02T00:00:05Z".to_string()),
            ..message(id, session_id, "2026-10-02T00:00:00Z")
        }
    }

    fn consumed(mut row: MessageRow) -> MessageRow {
        row.consumed_at = Some("2026-10-02T00:00:09Z".to_string());
        row
    }

    struct Pass {
        sessions: Vec<SessionRow>,
        messages: Vec<MessageRow>,
        live: HashMap<String, LiveView>,
        in_flight: HashSet<String>,
        revive_held: HashSet<String>,
        wall_due: HashSet<String>,
        moves: Vec<MoveRecord>,
    }

    impl Pass {
        fn new(sessions: Vec<SessionRow>, messages: Vec<MessageRow>) -> Self {
            Self {
                sessions,
                messages,
                live: HashMap::new(),
                in_flight: HashSet::new(),
                revive_held: HashSet::new(),
                wall_due: HashSet::new(),
                moves: Vec::new(),
            }
        }

        fn moves(mut self, moves: Vec<MoveRecord>) -> Self {
            self.moves = moves;
            self
        }

        fn live(mut self, id: &str, view: LiveView) -> Self {
            self.live.insert(id.to_string(), view);
            self
        }

        fn run(&self) -> Vec<PickupAction> {
            plan(PickupInput {
                device_id: DEV,
                sessions: &self.sessions,
                messages: &self.messages,
                live: &self.live,
                in_flight: &self.in_flight,
                revive_held: &self.revive_held,
                wall_due: &self.wall_due,
                moves: &self.moves,
                member_inputs: &MemberInputs::default(),
            })
        }
    }

    fn handed(ids: &[&str]) -> LiveView {
        LiveView { handed: ids.iter().map(|id| id.to_string()).collect(), ..LiveView::default() }
    }

    // ---- plan ----

    /// EXP-1341: a persistent root (an agent) on this device, running or
    /// idle with no engine and nothing pending, is revived; a chat, a
    /// child, another device's row, a queued/ended row, a live or in-flight
    /// one and one the registry holds are not.
    /// #EXP-2144: while a host drains, nothing that starts a turn leaves a
    /// pass; ends and card answers do, and the plan itself still holds every
    /// message for the pass after.
    #[test]
    fn held_turns_stay_planned_and_unexecuted() {
        let deliver = || PickupAction::Deliver { session_id: "s".into(), messages: vec![message("m", "s", "1")] };
        let kill = || PickupAction::Kill { session_id: "s".into() };
        let answer = || PickupAction::Answer {
            session_id: "s".into(),
            message_id: "m".into(),
            question_id: "q".into(),
            card: serde_json::json!({}),
        };
        let launch = || PickupAction::Launch { session: session("q", "queued", "d", "1") };
        let all = || vec![kill(), launch(), deliver(), answer()];
        let mut actions = all();
        drop_held_turns(&mut actions);
        assert_eq!(actions, all());
        assert!(hold_turns(true));
        let mut actions = all();
        drop_held_turns(&mut actions);
        assert!(hold_turns(false));
        assert!(!hold_turns(false), "unchanged");
        assert_eq!(actions, vec![kill(), answer()]);
    }

    /// #EXP-2354: under the machine's memory floor no engine starts (a
    /// queued launch, a resume, a revive, a continuation, a switch); the
    /// rest of the pass goes on, each held session is told once with the
    /// numbers, and the hold lifts only above the floor plus hysteresis.
    #[test]
    fn engine_starts_wait_for_memory_and_go_by_themselves() {
        const GB: u64 = 1 << 30;
        let floor = Some(8 * GB);
        let deliver = || PickupAction::Deliver { session_id: "live".into(), messages: vec![message("m", "live", "1")] };
        let kill = || PickupAction::Kill { session_id: "gone".into() };
        let launch = || PickupAction::Launch { session: session("q", "queued", "d", "1") };
        let resume = || PickupAction::Resume { session: session("r", "idle", "d", "1"), messages: vec![message("m2", "r", "2")] };
        let revive = || PickupAction::Revive { session: agent("a", SESSION_STATUS_IDLE) };
        let cont = || PickupAction::Continue { session: session("c", "running", "d", "1") };
        let switch = || PickupAction::Switch { session: session("w", "running", "d", "1"), account: "acc".into(), messages: vec![] };
        let all = || vec![kill(), launch(), resume(), revive(), cont(), switch(), deliver()];
        let mut hold = crate::memory_guard::MemoryHold::default();
        // Room: everything goes.
        let mut actions = all();
        assert!(hold_for_memory(&mut hold, &mut actions, Some(20 * GB), floor).is_empty());
        assert_eq!(actions, all());
        // 5.2 GB: only what starts no engine goes; each held one is told.
        let mut actions = all();
        let told = hold_for_memory(&mut hold, &mut actions, Some(5_583_457_484), floor);
        assert_eq!(actions, vec![kill(), deliver()]);
        let reason = "This device has 5.2 GB of memory available (needs 8 GB): this session starts by itself once there is room.";
        assert_eq!(
            told,
            ["q", "r", "a", "c", "w"].iter().map(|id| (id.to_string(), reason.to_string())).collect::<Vec<_>>()
        );
        // The next pass plans them again: held, never told twice (also just
        // above the floor: the hysteresis).
        let mut actions = all();
        assert!(hold_for_memory(&mut hold, &mut actions, Some(8 * GB + GB / 2), floor).is_empty());
        assert_eq!(actions, vec![kill(), deliver()]);
        // Room again: they start by themselves.
        let mut actions = all();
        assert!(hold_for_memory(&mut hold, &mut actions, Some(10 * GB), floor).is_empty());
        assert_eq!(actions, all());
        // No reading, or the guard off: never held.
        let mut actions = all();
        assert!(hold_for_memory(&mut hold, &mut actions, None, floor).is_empty());
        assert!(hold_for_memory(&mut hold, &mut actions, Some(GB), None).is_empty());
        assert_eq!(actions, all());
    }

    #[test]
    fn plan_revives_a_persistent_root_once_its_device_is_back() {
        let running = agent("a1", SESSION_STATUS_RUNNING);
        let idle = agent("a2", SESSION_STATUS_IDLE);
        let ended = agent("a3", SESSION_STATUS_ENDED);
        let mut child = agent("a4", SESSION_STATUS_IDLE);
        child.parent_id = Some("a1".to_string());
        child.root_id = Some("a1".to_string());
        let mut elsewhere = agent("a5", SESSION_STATUS_IDLE);
        elsewhere.device_id = Some("dev-2".to_string());
        let chat = session("t1", SESSION_STATUS_IDLE, DEV, "2026-10-01T00:00:00Z");
        let held = agent("a6", SESSION_STATUS_IDLE);
        let live = agent("a7", SESSION_STATUS_RUNNING);
        let flying = agent("a8", SESSION_STATUS_IDLE);
        let mut pass = Pass::new(
            vec![running, idle, ended, child, elsewhere, chat, held, live, flying],
            Vec::new(),
        )
        .live("a7", LiveView::default());
        pass.revive_held.insert("a6".to_string());
        pass.in_flight.insert("a8".to_string());
        let revived: Vec<String> = pass
            .run()
            .into_iter()
            .filter_map(|action| match action {
                PickupAction::Revive { session } => Some(session.id),
                _ => None,
            })
            .collect();
        assert_eq!(revived, vec!["a1", "a2"]);
    }

    /// EXP-1374: an interrupted row (`blocked` = `device_offline` |
    /// `restarted` with `resume: true`).
    fn interrupted(mut row: SessionRow, kind: &str, resume: Option<bool>) -> SessionRow {
        row.blocked = Some(match resume {
            Some(resume) => serde_json::json!({ "kind": kind, "resume": resume }),
            None => serde_json::json!({ "kind": kind }),
        });
        row
    }

    fn continued(pass: &Pass) -> Vec<String> {
        pass.run()
            .into_iter()
            .filter_map(|action| match action {
                PickupAction::Continue { session } => Some(session.id),
                _ => None,
            })
            .collect()
    }

    /// EXP-2099: a usage wall's passed reset continues a row with no engine,
    /// persistent or not, whatever ran here before; never a live, ended or
    /// other device's one, and a newer input wins.
    #[test]
    fn plan_continues_a_run_whose_usage_wall_reset() {
        let at = "2026-10-01T00:00:00Z";
        let row = |id: &str| session(id, SESSION_STATUS_IDLE, DEV, at);
        let mut pass = Pass::new(
            vec![
                row("t1"),
                agent("a1", SESSION_STATUS_IDLE),
                row("held"),
                session("ended", SESSION_STATUS_ENDED, DEV, at),
                session("moved", SESSION_STATUS_IDLE, "dev-2", at),
                row("live"),
                row("spoken"),
                row("other"),
            ],
            vec![message("m1", "spoken", "2026-10-02T00:00:00Z")],
        )
        .live("live", LiveView::default());
        pass.revive_held.insert("held".to_string());
        pass.wall_due =
            ["t1", "a1", "held", "ended", "moved", "live", "spoken"].into_iter().map(str::to_string).collect();
        let mut ids = continued(&pass);
        ids.sort();
        assert_eq!(ids, vec!["a1", "held", "t1"]);
    }

    /// EXP-2099: the continuation resumes the recorded run with the wall
    /// prompt; the kept reset is the engine's to drop (its turn's start), so
    /// a process that dies before that tries again, up to the cap.
    #[test]
    fn a_passed_wall_reset_resumes_the_session_with_the_wall_prompt() {
        let dir = temp_dir("pickup-wall");
        let base = canned_server(vec![
            (200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let row = session("sess-1", SESSION_STATUS_IDLE, DEV, "t");
        let now = eagent::wire::activity::now_unix_millis();
        crate::wall_resume::set(&dir.0, "sess-1", Some(now + 60_000));
        assert!(host.deps.live.wall_due(&dir.0).is_empty(), "the wall still stands");
        continue_interrupted(&row, &host.deps).unwrap();
        assert!(host.spawned.lock().unwrap().is_empty());
        crate::wall_resume::set(&dir.0, "sess-1", Some(now - 120_000));
        host.deps.live.settle_revive("sess-1");
        assert!(host.deps.live.wall_due(&dir.0).contains("sess-1"), "an engine that ran here never holds it");
        continue_interrupted(&row, &host.deps).unwrap();
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned.len(), 1);
        assert!(spawned[0].prompt.as_deref().unwrap().ends_with(eagent::engine::wall_resume::WALL_RESUME_PROMPT));
        // Live now: nothing more.
        continue_interrupted(&row, &host.deps).unwrap();
        assert_eq!(host.spawned.lock().unwrap().len(), 1);
    }

    /// #EXP-2335: a start memory refused (6377ebbf, 2026-12-03 00:26 UTC,
    /// then idle for four hours) goes again by itself with the memory
    /// prompt once its cgroup has room; the spawn drops the wait, so a live
    /// run is never continued twice.
    #[test]
    fn a_start_memory_refused_resumes_by_itself_once_there_is_room() {
        let dir = temp_dir("pickup-memory-wait");
        let base = canned_server(vec![
            (200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let row = session("sess-1", SESSION_STATUS_IDLE, DEV, "t");
        // A cgroup this host does not have never holds the wait (the
        // pressure itself is `memory_wait::has_room`'s, tested there).
        crate::memory_wait::set(&dir.0, "sess-1", "exp-test-no-such.slice");
        assert!(host.deps.live.wall_due(&dir.0).contains("sess-1"));
        continue_interrupted(&row, &host.deps).unwrap();
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned.len(), 1);
        assert!(spawned[0].prompt.as_deref().unwrap().ends_with(MEMORY_RESUME_PROMPT));
        assert_eq!(crate::memory_wait::get(&dir.0, "sess-1"), None, "the spawn dropped the wait");
        continue_interrupted(&row, &host.deps).unwrap();
        assert_eq!(host.spawned.lock().unwrap().len(), 1);
    }

    /// EXP-1374: a non-persistent row its device left mid-turn continues
    /// by itself; not without the resume flag, not for another kind, not
    /// for a persistent root (it keeps Revive), not live/in flight/held.
    #[test]
    fn plan_continues_an_interrupted_mid_turn_run() {
        let at = "2026-10-01T00:00:00Z";
        let offline = interrupted(session("t1", SESSION_STATUS_IDLE, DEV, at), "device_offline", Some(true));
        let restarted = interrupted(session("t2", SESSION_STATUS_RUNNING, DEV, at), "restarted", Some(true));
        let no_resume = interrupted(session("t3", SESSION_STATUS_IDLE, DEV, at), "restarted", Some(false));
        let absent_resume = interrupted(session("t4", SESSION_STATUS_IDLE, DEV, at), "device_offline", None);
        let stuck = interrupted(session("t5", SESSION_STATUS_IDLE, DEV, at), "stuck", Some(true));
        let elsewhere = interrupted(session("t6", SESSION_STATUS_IDLE, "dev-2", at), "restarted", Some(true));
        let ended = interrupted(session("t7", SESSION_STATUS_ENDED, DEV, at), "restarted", Some(true));
        let held = interrupted(session("t8", SESSION_STATUS_IDLE, DEV, at), "restarted", Some(true));
        let live = interrupted(session("t9", SESSION_STATUS_RUNNING, DEV, at), "restarted", Some(true));
        let persistent = interrupted(agent("a1", SESSION_STATUS_IDLE), "restarted", Some(true));
        let mut pass = Pass::new(
            vec![offline, restarted, no_resume, absent_resume, stuck, elsewhere, ended, held, live, persistent],
            Vec::new(),
        )
        .live("t9", LiveView::default());
        pass.revive_held.insert("t8".to_string());
        assert_eq!(continued(&pass), vec!["t1", "t2"]);
        // The persistent root keeps its Revive.
        assert!(pass
            .run()
            .iter()
            .any(|action| matches!(action, PickupAction::Revive { session } if session.id == "a1")));
    }

    /// EXP-1489: a team agent a restart cut mid-turn (an update) revives
    /// WITH the continuation turn; one that was between turns, or flagged
    /// without resume, revives silently and waits.
    #[test]
    fn a_persistent_root_cut_mid_turn_revives_with_its_continuation() {
        let cut = interrupted(agent("a1", SESSION_STATUS_IDLE), "restarted", Some(true));
        let pass = Pass::new(vec![cut.clone()], Vec::new());
        assert!(pass
            .run()
            .iter()
            .any(|action| matches!(action, PickupAction::Revive { session } if session.id == "a1")));
        assert_eq!(
            revive_prompt(&cut),
            "Your run was interrupted (runner restarted) and continues now. Pick up exactly where you left off."
        );
        assert_eq!(revive_prompt(&agent("a2", SESSION_STATUS_IDLE)), "");
        let unresumable = interrupted(agent("a3", SESSION_STATUS_IDLE), "restarted", Some(false));
        assert_eq!(revive_prompt(&unresumable), "");
    }

    /// EXP-1374: once per absence — the registry's hold (an engine that ran
    /// here, or a settled attempt) keeps the next pass from continuing it
    /// again.
    #[test]
    fn plan_continues_once_per_absence() {
        let row = interrupted(
            session("t1", SESSION_STATUS_IDLE, DEV, "2026-10-01T00:00:00Z"),
            "restarted",
            Some(true),
        );
        let mut pass = Pass::new(vec![row], Vec::new());
        assert_eq!(continued(&pass), vec!["t1"]);
        let live = LiveRegistry::default();
        live.settle_revive("t1");
        pass.revive_held = live.revive_held();
        assert!(continued(&pass).is_empty());
    }

    /// EXP-1374: a pending input wins — the row Resumes on it (its report
    /// clears the flag), never a Continue as well.
    #[test]
    fn plan_resumes_an_interrupted_run_with_pending_input() {
        let row = interrupted(
            session("t1", SESSION_STATUS_IDLE, DEV, "2026-10-01T00:00:00Z"),
            "device_offline",
            Some(true),
        );
        let actions = Pass::new(vec![row], vec![message("m1", "t1", "2026-10-02T00:00:00Z")]).run();
        assert_eq!(actions.len(), 1);
        assert!(matches!(&actions[0], PickupAction::Resume { session, .. } if session.id == "t1"));
    }

    #[test]
    fn continue_prompt_names_the_reason() {
        assert_eq!(
            continue_prompt("device_offline"),
            "Your run was interrupted (device offline) and continues now. Pick up exactly where you left off."
        );
        assert!(continue_prompt("restarted").contains("(runner restarted)"));
    }

    /// NEW-5: the startup re-claim never leaves a dead turn silent — a
    /// mid-turn row continues, a pending input replays, a `running` row
    /// between turns goes idle.
    #[test]
    fn reclaim_steps_cover_every_left_behind_row() {
        let row = |status: &str, busy: bool| SessionRow {
            id: "s".to_string(),
            status: Some(status.to_string()),
            busy,
            ..SessionRow::default()
        };
        assert_eq!(reclaim_step(&row("running", true), false, true), ReclaimStep::Continue);
        assert_eq!(reclaim_step(&row("idle", true), false, true), ReclaimStep::Continue);
        assert_eq!(reclaim_step(&row("running", true), true, true), ReclaimStep::Replay);
        assert_eq!(reclaim_step(&row("idle", false), true, true), ReclaimStep::Replay);
        assert_eq!(reclaim_step(&row("running", false), false, true), ReclaimStep::Idle);
        assert_eq!(reclaim_step(&row("idle", false), false, true), ReclaimStep::Waiting);
    }

    /// EXP-1374 (FEED-135): a row claimed but never spawned here (no run
    /// record) says so instead of going idle in silence; a pending input
    /// still replays (a fresh launch from its brief), an idle one waits.
    #[test]
    fn a_claimed_row_that_never_started_is_unstarted() {
        let row = |status: &str, busy: bool| SessionRow {
            id: "s".to_string(),
            status: Some(status.to_string()),
            busy,
            ..SessionRow::default()
        };
        assert_eq!(reclaim_step(&row("running", false), false, false), ReclaimStep::Unstarted);
        assert_eq!(reclaim_step(&row("running", true), false, false), ReclaimStep::Unstarted);
        assert_eq!(reclaim_step(&row("idle", true), false, false), ReclaimStep::Unstarted);
        assert_eq!(reclaim_step(&row("running", false), true, false), ReclaimStep::Replay);
        assert_eq!(reclaim_step(&row("idle", false), false, false), ReclaimStep::Waiting);
    }

    /// FEED-153: a record `prepare` wrote for a run that never got an agent
    /// session (the host died mid-start, after the claim consumed the
    /// brief) counts as no record — the row is Unstarted (said, idled),
    /// never a silent `running → idle`; one that had a session is a record.
    #[test]
    fn a_record_without_an_agent_session_reclaims_as_unstarted() {
        let dir = temp_dir("pickup-reclaim-unstarted");
        assert!(!reclaim_recorded(&dir.0, "s1"), "no record");
        crate::run_registry::record(&dir.0, record(&dir.0, "s1"));
        assert!(!reclaim_recorded(&dir.0, "s1"), "prepared, never a session");
        let running = SessionRow { id: "s1".to_string(), status: Some("running".to_string()), ..SessionRow::default() };
        assert_eq!(reclaim_step(&running, false, reclaim_recorded(&dir.0, "s1")), ReclaimStep::Unstarted);
        crate::run_registry::record(
            &dir.0,
            RunRecord { acp_session_id: Some("acp-1".to_string()), ..record(&dir.0, "s1") },
        );
        assert!(reclaim_recorded(&dir.0, "s1"));
        assert_eq!(reclaim_step(&running, false, reclaim_recorded(&dir.0, "s1")), ReclaimStep::Idle);
        crate::run_registry::record(
            &dir.0,
            RunRecord { agent_native_session_id: Some("native-1".to_string()), ..record(&dir.0, "s2") },
        );
        assert!(reclaim_recorded(&dir.0, "s2"));
    }

    /// #EXP-1412: a long run whose record "Keep session history" pruned did
    /// start: never "Could not start". A pruned record that never had an
    /// agent session leaves nothing, and a new record of the session (a
    /// fresh claim, not started yet) replaces the mark.
    #[test]
    fn a_pruned_run_is_not_unstarted() {
        let dir = temp_dir("pickup-reclaim-pruned");
        let aged = |id: &str, acp: Option<&str>| RunRecord {
            acp_session_id: acp.map(str::to_string),
            host_pid: None,
            recorded_at: 1,
            ..record(&dir.0, id)
        };
        crate::run_registry::record(&dir.0, aged("ran", Some("acp-1")));
        crate::run_registry::record(&dir.0, aged("prepared", None));
        assert_eq!(crate::run_registry::prune_older_than(&dir.0, 100), 2);
        assert!(crate::run_registry::get(&dir.0, "ran").is_none());
        assert!(reclaim_recorded(&dir.0, "ran"));
        assert!(!reclaim_recorded(&dir.0, "prepared"));
        assert!(!reclaim_recorded(&dir.0, "other"));
        let row = |id: &str, status: &str, busy: bool| SessionRow {
            id: id.to_string(),
            status: Some(status.to_string()),
            busy,
            ..SessionRow::default()
        };
        let step = |row: &SessionRow| reclaim_step(row, false, reclaim_recorded(&dir.0, &row.id));
        assert_eq!(step(&row("ran", "running", false)), ReclaimStep::Idle);
        assert_eq!(step(&row("ran", "running", true)), ReclaimStep::Continue);
        assert_eq!(step(&row("prepared", "running", false)), ReclaimStep::Unstarted);
        // No run to continue from: the mid-turn leg idles it, in silence.
        assert!(crate::run_registry::get(&dir.0, "ran").is_none());
        crate::run_registry::record(&dir.0, record(&dir.0, "ran"));
        assert!(!reclaim_recorded(&dir.0, "ran"), "a new record replaces the mark");
    }

    /// #EXP-1412: a busy row with no record and a pending input replays; it
    /// never says "Could not start" (the replay starts it).
    #[test]
    fn a_busy_row_with_no_record_and_a_pending_input_replays() {
        let row = SessionRow {
            id: "s".to_string(),
            status: Some("running".to_string()),
            busy: true,
            ..SessionRow::default()
        };
        assert_eq!(reclaim_step(&row, true, false), ReclaimStep::Replay);
    }

    /// EXP-1341: a pending message wakes a persistent root through Resume
    /// (the message is its turn), never a second Revive.
    #[test]
    fn plan_resumes_rather_than_revives_with_a_pending_message() {
        let actions = Pass::new(
            vec![agent("a1", SESSION_STATUS_IDLE)],
            vec![message("m1", "a1", "2026-10-02T00:00:00Z")],
        )
        .run();
        assert_eq!(actions.len(), 1);
        assert!(matches!(&actions[0], PickupAction::Resume { session, .. } if session.id == "a1"));
    }

    /// EXP-1341: once per absence — an engine that ran here settles the
    /// root for good; a failed attempt backs off, and gives up after
    /// MAX_LAUNCH_ATTEMPTS.
    #[test]
    fn the_registry_holds_a_revived_root() {
        let live = LiveRegistry::default();
        assert!(live.revive_held().is_empty());
        assert_eq!(live.note_revive("a1"), 1);
        assert!(live.revive_held().contains("a1"), "backing off");
        live.settle_revive("a2");
        assert!(live.revive_held().contains("a2"));
        // The backoff grows and is capped.
        assert_eq!(revive_backoff(1), std::time::Duration::from_secs(30));
        assert_eq!(revive_backoff(2), std::time::Duration::from_secs(60));
        assert_eq!(revive_backoff(9), std::time::Duration::from_secs(480));
        // Past the backoff a failed root is offered again, until it gave up.
        locked(&live.revives).get_mut("a1").unwrap().not_before = std::time::Instant::now();
        assert!(!live.revive_held().contains("a1"));
        locked(&live.revives).get_mut("a1").unwrap().attempts = MAX_LAUNCH_ATTEMPTS;
        assert!(live.revive_held().contains("a1"));
    }

    /// EXP-1329: a child's end, as the server posts it on the PARENT.
    fn report(id: &str, parent: &str, child: &str, summary: &str) -> MessageRow {
        MessageRow {
            author_kind: Some("agent".to_string()),
            author_session_id: Some(child.to_string()),
            body: Some(summary.to_string()),
            card: Some(serde_json::json!({"kind": "report", "sessionId": child, "summary": summary})),
            ..message(id, parent, "2026-10-02T00:00:05Z")
        }
    }

    /// EXP-1458: sealed rows reach the agent OPENED — a person's body, a
    /// child's report summary and message under its opened title — and a
    /// row this install cannot open reads the locked placeholder, never
    /// ciphertext. The same on a wake (Resume) and a live delivery.
    #[test]
    fn sealed_inputs_reach_the_agent_opened() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        let fake = test_support::install_fake();
        let parent = SessionRow { root_id: Some("sp".to_string()), ..session("sp", "idle", DEV, "2026-10-01T00:00:00Z") };
        let mut child = SessionRow {
            parent_id: Some("sp".to_string()),
            root_id: Some("sp".to_string()),
            title: Some("Session".to_string()),
            ..session("sc", "ended", DEV, "2026-10-01T00:00:01Z")
        };
        fake.keyring.note_sessions(&[parent.clone(), child.clone()]);
        child.sealed_title = Some(sealing::seal_body("sp", "Fix the cart").unwrap());
        let sealed = |text: &str| sealing::seal_body_for_session("sp", text).unwrap();
        let person = MessageRow { body: Some(sealed("hello sealed")), ..message("sm1", "sp", "2026-10-02T00:00:01Z") };
        let report = MessageRow {
            body: Some(sealed("Opened PR #12.")),
            card: Some(sealing::seal_card_for_session(
                "sp",
                &serde_json::json!({"kind": "report", "sessionId": "sc", "summary": "Opened PR #12."}),
            ).unwrap()),
            ..report("sr1", "sp", "sc", "")
        };
        assert!(report.card.as_ref().unwrap().get("summary").is_none());
        let asked = MessageRow {
            author_kind: Some("agent".to_string()),
            author_session_id: Some("sc".to_string()),
            body: Some(sealed("Which branch?")),
            ..message("sq1", "sp", "2026-10-02T00:00:06Z")
        };
        let foreign = sealing::generate_tree_key();
        let locked_row = MessageRow {
            body: Some(enet_core::sealed::seal_body(&foreign.public, 1, "not for us").unwrap()),
            ..message("sl1", "sp", "2026-10-02T00:00:07Z")
        };
        // #EXP-2069: a pressed view's sealed action card opens like any card.
        let action = serde_json::json!({"kind": "action", "name": "reply", "context": null, "surfaceId": "m:m1#1", "block": "m:m1#1", "messageId": "m1"});
        let pressed = MessageRow {
            body: Some(sealed("Ship it")),
            card: Some(sealing::seal_card_for_session("sp", &action).unwrap()),
            ..message("sa1", "sp", "2026-10-02T00:00:08Z")
        };
        assert!(pressed.card.as_ref().unwrap().get("name").is_none());
        let rows = vec![person, report, asked, locked_row, pressed];
        let expected = vec![
            "hello sealed".to_string(),
            "Report from Fix the cart (session sc, ended): Opened PR #12.".to_string(),
            "Message from Fix the cart (session sc): Which branch?".to_string(),
            sealing::LOCKED_TEXT.to_string(),
            "[action] {\"name\":\"reply\",\"surfaceId\":\"m:m1#1\",\"block\":\"m:m1#1\",\"messageId\":\"m1\",\"context\":null}\nShip it".to_string(),
        ];
        let bodies = |messages: &[MessageRow]| messages.iter().map(|m| m.body.clone().unwrap_or_default()).collect::<Vec<_>>();

        let woke = Pass::new(vec![parent.clone(), child.clone()], rows.clone()).run();
        let live = Pass::new(vec![parent, child], rows).live("sp", LiveView::default()).run();
        sealing::uninstall();
        let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
        assert_eq!(bodies(messages), expected);
        let [PickupAction::Deliver { messages, .. }] = live.as_slice() else { panic!("{live:?}") };
        assert_eq!(bodies(messages), expected);
    }

    /// #EXP-1479: the desktop's sync store opens a sealed row IN PLACE; one
    /// that arrived before this install held its tree key reads `noKey`
    /// (body empty). It is never handed on as an empty turn (the resume said
    /// "Nothing has been asked yet" and consumed the person's answer
    /// unread): it waits, and once the store re-opens it the same message
    /// wakes the session with its text. One that can never open reads the
    /// locked placeholder, never an empty turn.
    #[test]
    fn a_message_waiting_for_its_key_is_held_not_consumed_empty() {
        let row = session("sk", "idle", DEV, "2026-10-01T00:00:00Z");
        let locked = MessageRow {
            body: Some(String::new()),
            seal: Some(SealState::Locked),
            ..message("mk", "sk", "2026-10-02T00:00:01Z")
        };
        let waiting = Pass::new(vec![row.clone()], vec![locked.clone()]).run();
        assert!(waiting.is_empty(), "held until its key arrives: {waiting:?}");
        let live = Pass::new(vec![row.clone()], vec![locked.clone()]).live("sk", LiveView::default()).run();
        assert!(live.is_empty(), "never delivered empty to a live engine either: {live:?}");

        let opened = MessageRow {
            body: Some("all but not 4".to_string()),
            seal: Some(SealState::Opened),
            ..locked.clone()
        };
        let woke = Pass::new(vec![row.clone()], vec![opened]).run();
        let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
        assert_eq!(messages.iter().map(|m| m.body.as_deref()).collect::<Vec<_>>(), vec![Some("all but not 4")]);

        let unreadable = MessageRow { seal: Some(SealState::Unreadable), ..locked };
        let woke = Pass::new(vec![row], vec![unreadable]).run();
        let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
        assert_eq!(messages[0].body.as_deref(), Some(crate::sealing::LOCKED_TEXT));
    }

    /// #EXP-2086: the daemon plans over RAW sealed rows. A pass ~90 ms after
    /// a daemon start ran before its key holder was up, opened nothing, and
    /// handed the engine the locked placeholder as the member's message
    /// (consumed with it). A row that stays shut for want of its KEY waits
    /// instead, on a wake and on a live delivery alike, and the pass after
    /// the holder registered hands on the real text.
    #[test]
    fn a_raw_sealed_message_waits_for_the_key_holder_never_the_placeholder() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        let fake = test_support::install_fake();
        let row = SessionRow { root_id: Some("sr".to_string()), ..session("sr", "idle", DEV, "2026-10-01T00:00:00Z") };
        fake.keyring.note_sessions(std::slice::from_ref(&row));
        let sealed = MessageRow {
            body: Some(sealing::seal_body("sr", "Ship the fix").unwrap()),
            ..message("mr", "sr", "2026-10-02T00:00:01Z")
        };
        // The daemon just started: no key holder yet.
        sealing::uninstall();
        let early = Pass::new(vec![row.clone()], vec![sealed.clone()]).run();
        let early_live = Pass::new(vec![row.clone()], vec![sealed.clone()]).live("sr", LiveView::default()).run();
        // The holder registers (it brings the install's keys).
        sealing::install(fake.clone());
        let woke = Pass::new(vec![row], vec![sealed]).run();
        sealing::uninstall();
        assert!(early.is_empty(), "held until the key holder is up: {early:?}");
        assert!(early_live.is_empty(), "never delivered locked to a live engine either: {early_live:?}");
        let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
        assert_eq!(messages.iter().map(|m| m.body.as_deref()).collect::<Vec<_>>(), vec![Some("Ship the fix")]);
    }

    /// #EXP-2086: a wake that fetches its brief before the daemon's key
    /// holder is up waits for the COMING holder (bounded), so a sealed
    /// request opens instead of reading the locked placeholder.
    #[test]
    fn a_brief_fetched_before_the_key_holder_is_up_waits_for_it() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        let fake = test_support::install_fake();
        let row = SessionRow { root_id: Some("sb".to_string()), ..session("sb", "idle", DEV, "2026-10-01T00:00:00Z") };
        fake.keyring.note_sessions(std::slice::from_ref(&row));
        let envelope = sealing::seal_body("sb", "Align the sidebar").unwrap();
        sealing::uninstall();
        sealing::note_sessions(std::slice::from_ref(&row));
        sealing::expect_service(true);
        sealing::set_service_wait(std::time::Duration::from_secs(10));
        let (base, _requests) = canned_server_recording(vec![(
            200,
            format!(r#"{{"result":{{"data":{{"brief":"Wait for the next message.","sealedText":"{envelope}","teamPrompt":null,"agentInstructions":null,"parentBranch":null}}}}}}"#),
        )]);
        let trpc = api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
        let holder = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            sealing::install(fake);
        });
        let brief = fetch_brief(&trpc, "sb");
        holder.join().unwrap();
        sealing::uninstall();
        sealing::expect_service(false);
        sealing::set_service_wait(sealing::SERVICE_WAIT);
        assert_eq!(brief.unwrap().brief, "## Request\n\nAlign the sidebar");
    }

    /// FEED-180: a SEALED message's attachments (clear `attachment_ids`, the
    /// server cannot append their lines to a sealed body) reach the agent as
    /// image embeds after the opened text, on a wake and a live delivery
    /// alike; a plaintext body that already names its attachment is left
    /// alone.
    #[test]
    fn sealed_attachments_reach_the_agent() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        let fake = test_support::install_fake();
        let row = SessionRow { root_id: Some("si".to_string()), ..session("si", "idle", DEV, "2026-10-01T00:00:00Z") };
        fake.keyring.note_sessions(std::slice::from_ref(&row));
        const SHOT: &str = "11111111-2222-3333-4444-555555555555";
        const PLAIN: &str = "66666666-7777-8888-9999-000000000000";
        let sealed = MessageRow {
            body: Some(sealing::seal_body("si", "cant answer plan: [Image #1] newest IDE").unwrap()),
            attachment_ids: vec![SHOT.to_string()],
            ..message("sm1", "si", "2026-10-02T00:00:01Z")
        };
        let plain_body = format!("see\n\n![a.png](/api/attachments/{PLAIN})");
        let plain = MessageRow {
            body: Some(plain_body.clone()),
            attachment_ids: vec![PLAIN.to_string()],
            ..message("sm2", "si", "2026-10-02T00:00:02Z")
        };
        let rows = vec![sealed, plain];
        let woke = Pass::new(vec![row.clone()], rows.clone()).run();
        let live = Pass::new(vec![row], rows).live("si", LiveView::default()).run();
        sealing::uninstall();
        let expected = vec![
            format!("cant answer plan: [Image #1] newest IDE\n\n![image](/api/attachments/{SHOT})"),
            plain_body,
        ];
        let bodies = |messages: &[MessageRow]| messages.iter().map(|m| m.body.clone().unwrap_or_default()).collect::<Vec<_>>();
        let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
        assert_eq!(bodies(messages), expected);
        let [PickupAction::Deliver { messages, .. }] = live.as_slice() else { panic!("{live:?}") };
        assert_eq!(bodies(messages), expected);
    }

    /// #EXP-1584: Start coding with an agent picked forwards the issue into
    /// its existing conversation: the message's `issue_brief` (identifier,
    /// title, description) reaches the agent after the body, sealed or
    /// plaintext, on a wake and a live delivery alike.
    #[test]
    fn forwarded_issues_reach_the_agent() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        let fake = test_support::install_fake();
        let row = SessionRow { root_id: Some("si".to_string()), ..session("si", "idle", DEV, "2026-10-01T00:00:00Z") };
        fake.keyring.note_sessions(std::slice::from_ref(&row));
        const BRIEF: &str = "## Issues\n\n- EXP-1584 Agent picks drop the issue\n\n### EXP-1584\n\nThe agent only got the prompt.";
        let sealed = MessageRow {
            body: Some(sealing::seal_body("si", "Please look.").unwrap()),
            issue_brief: Some(BRIEF.to_string()),
            ..message("fm1", "si", "2026-10-02T00:00:01Z")
        };
        let plain = MessageRow {
            body: Some("Link #EXP-1584".to_string()),
            issue_brief: Some(BRIEF.to_string()),
            ..message("fm2", "si", "2026-10-02T00:00:02Z")
        };
        let rows = vec![sealed, plain];
        let woke = Pass::new(vec![row.clone()], rows.clone()).run();
        let live = Pass::new(vec![row], rows).live("si", LiveView::default()).run();
        sealing::uninstall();
        let expected = vec![format!("Please look.\n\n{BRIEF}"), format!("Link #EXP-1584\n\n{BRIEF}")];
        let bodies = |messages: &[MessageRow]| messages.iter().map(|m| m.body.clone().unwrap_or_default()).collect::<Vec<_>>();
        let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
        assert_eq!(bodies(messages), expected);
        let [PickupAction::Deliver { messages, .. }] = live.as_slice() else { panic!("{live:?}") };
        assert_eq!(bodies(messages), expected);
    }

    /// FEED-180 (`fixtures/session-brief.json`): a sealed first message's
    /// `sealedAttachments` follow its opened text into the Request.
    #[test]
    fn sealed_request_carries_its_attachments() {
        let line = "![shot.png](/api/attachments/11111111-2222-3333-4444-555555555555)".to_string();
        let file = "[run.log](/api/attachments/66666666-7777-8888-9999-000000000000)".to_string();
        let request = request_with_attachments("Match [Image #1] ", &[line.clone(), file.clone()]);
        assert_eq!(request, format!("Match [Image #1]\n\n{line}\n\n{file}"));
        assert_eq!(
            brief_with_request(BRIEF_EMPTY, &request),
            format!("## Request\n\nMatch [Image #1]\n\n{line}\n\n{file}")
        );
        assert_eq!(request_with_attachments("", &[line.clone()]), line);
        assert_eq!(request_with_attachments("words", &[]), "words");
        let wire: api::session_device::SessionBrief =
            serde_json::from_value(serde_json::json!({"brief": "", "sealedAttachments": [line]})).unwrap();
        assert_eq!(wire.sealed_attachments.len(), 1);
    }

    /// EXP-1458: an engine card answered in the card reaches the engine
    /// opened; a device write-back of a sealed card re-seals the FULL card
    /// with the answer; a brief's sealed body opens (locked when it can't).
    #[test]
    fn sealed_cards_answer_opened_and_write_back_sealed() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        let fake = test_support::install_fake();
        let row = SessionRow { root_id: Some("sa".to_string()), ..session("sa", "running", DEV, "2026-10-01T00:00:00Z") };
        fake.keyring.note_sessions(std::slice::from_ref(&row));
        let full = serde_json::json!({"kind": "question", "question": "Which?", "options": ["a", "b"], "questionId": "q-1"});
        let answered = serde_json::json!({
            "kind": "question", "question": "Which?", "options": ["a", "b"], "questionId": "q-1", "answer": "a",
        });
        let card_row = MessageRow { card: Some(sealing::seal_card_for_session("sa", &answered).unwrap()), ..card("sq", "sa", true) };
        let view = LiveView { open_cards: HashMap::from([("sq".to_string(), "q-1".to_string())]), ..LiveView::default() };
        let actions = Pass::new(vec![row], vec![card_row]).live("sa", view).run();

        remember_sealed_card("sw", "sa", &full);
        let input = api::sessions::AnswerInput { message_id: "sw".into(), answer: Some(" b ".into()), ..Default::default() };
        let written = sealed_answer(&input);
        let reopened = written.as_ref().map(|card| sealing::open_card("sa", card).card);
        let plain_input = api::sessions::AnswerInput { message_id: "unknown".into(), ..input.clone() };
        let unknown = sealed_answer(&plain_input);

        let envelope = sealing::seal_body("sa", "Speed it up").unwrap();
        let foreign = sealing::generate_tree_key();
        let other = enet_core::sealed::seal_body(&foreign.public, 1, "x").unwrap();
        let brief = open_embedded_bodies("sa", &format!("## Request\n\n{envelope}\n\n## Note\n\n({other})"));
        sealing::uninstall();

        let [PickupAction::Answer { question_id, card, .. }] = actions.as_slice() else { panic!("{actions:?}") };
        assert_eq!(question_id, "q-1");
        assert_eq!(card["answer"], "a");
        assert_eq!(card["question"], "Which?");

        let written = written.expect("a sealed write-back");
        assert!(written.get("answer").is_none() && written["sealed"].is_string(), "{written}");
        assert_eq!(written["answered"], true);
        let reopened = reopened.unwrap();
        assert_eq!(reopened["answer"], "b");
        assert_eq!(reopened["answers"], serde_json::json!(["b"]));
        assert_eq!(reopened["questionId"], "q-1");
        assert_eq!(unknown, None, "a card this process never saw goes plaintext");
        assert_eq!(brief, format!("## Request\n\nSpeed it up\n\n## Note\n\n({})", sealing::LOCKED_TEXT));
    }

    /// #EXP-1584: a forwarded issue's section follows the body the agent
    /// reads, exactly as `withIssueBrief` (fixtures `deliveryCases`).
    #[test]
    fn issue_brief_delivery_replays_the_fixture() {
        let fx: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/session-brief.json")).unwrap();
        let cases = fx["deliveryCases"].as_array().unwrap();
        assert!(cases.len() >= 4);
        for case in cases {
            assert_eq!(
                with_issue_brief(case["body"].as_str().unwrap(), case["issueBrief"].as_str()),
                case["expected"].as_str().unwrap(),
                "{}",
                case["name"]
            );
        }
    }

    /// FEED-178: a sealed first message's opened text goes in as the
    /// Request exactly as the server's `composeBrief` puts a plaintext one:
    /// every fixture case with text, recomposed from the case WITHOUT it.
    #[test]
    fn sealed_request_composes_like_the_server() {
        let fx: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/session-brief.json")).unwrap();
        assert_eq!(fx["headings"]["request"], BRIEF_REQUEST_HEADING);
        assert_eq!(fx["empty"], BRIEF_EMPTY);
        let without_request = |expected: &str| -> String {
            let rest = expected.split_once("\n\n## ").map(|(_, rest)| format!("## {rest}"));
            rest.unwrap_or_else(|| BRIEF_EMPTY.to_string())
        };
        let mut checked = 0;
        for case in fx["cases"].as_array().unwrap() {
            let (Some(text), Some(expected)) = (case["input"]["text"].as_str(), case["expected"].as_str()) else { continue };
            if text.trim().is_empty() || !expected.starts_with("## Request") || expected.ends_with('…') {
                continue;
            }
            assert_eq!(brief_with_request(&without_request(expected), text), expected, "{}", case["name"]);
            checked += 1;
        }
        assert!(checked >= 3, "{checked}");
        assert_eq!(brief_with_request("## Issues\n\n- A-1 x", "  "), "## Issues\n\n- A-1 x");
        let long = format!("{}\nend", "a".repeat(domain::contract::SESSIONS_SEND_BRIEF_MAX_BYTES));
        assert_eq!(brief_with_request(BRIEF_EMPTY, &long), "## Request\n\n…");
    }

    /// FEED-178: a launch's sealed request opens once its key arrives; one
    /// that never does reads LOCKED_TEXT instead of vanishing.
    #[test]
    fn sealed_request_waits_for_its_key() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        let fake = test_support::install_fake();
        let row = SessionRow { root_id: Some("sk".to_string()), ..session("sk", "running", DEV, "2026-10-01T00:00:00Z") };
        fake.keyring.note_sessions(std::slice::from_ref(&row));
        let envelope = sealing::seal_body("sk", "Align the sidebar").unwrap();
        let foreign = sealing::generate_tree_key();
        // An epoch this install holds no secret for (yet).
        let other = enet_core::sealed::seal_body(&foreign.public, 2, "x").unwrap();
        let step = std::time::Duration::from_millis(5);
        let opened = sealing::open_body_text_waiting("sk", &envelope, std::time::Duration::from_secs(1), step);
        let started = std::time::Instant::now();
        let locked = sealing::open_body_text_waiting("sk", &other, std::time::Duration::from_millis(50), step);
        sealing::uninstall();
        assert_eq!(opened.as_deref(), Some("Align the sidebar"));
        assert_eq!(locked, None);
        assert!(started.elapsed() >= std::time::Duration::from_millis(50), "a missing key is waited for");
    }

    #[test]
    fn answered_card_mirrors_the_servers_merge() {
        let plan = serde_json::json!({"kind": "plan", "plan": "Do it", "questions": [{"id": "q"}]});
        let input = api::sessions::AnswerInput {
            message_id: "m".into(),
            decision: Some("approved".into()),
            fresh: Some(true),
            feedback: Some("  ".into()),
            answers: Some(serde_json::json!({"q": [" A ", ""], "r": []})),
            ..Default::default()
        };
        let merged = answered_card(&plan, &input).unwrap();
        assert_eq!(merged["decision"], "approved");
        assert_eq!(merged["fresh"], true);
        assert!(merged["feedback"].is_null());
        assert_eq!(merged["answers"], serde_json::json!({"q": ["A"]}));
        let question = serde_json::json!({"kind": "question", "question": "Which?"});
        let picks = api::sessions::AnswerInput { answers: Some(serde_json::json!(["a", "b"])), ..Default::default() };
        let merged = answered_card(&question, &picks).unwrap();
        assert_eq!(merged["answers"], serde_json::json!(["a", "b"]));
        assert!(merged["answer"].as_str().is_some_and(|a| a.contains('a') && a.contains('b')));
        assert_eq!(answered_card(&question, &api::sessions::AnswerInput::default()), None);
        assert_eq!(answered_card(&serde_json::json!({"kind": "report"}), &input), None);
    }

    #[test]
    fn pending_input_is_a_persons_message_or_another_sessions() {
        assert!(is_pending_input(&message("m1", "s1", "t")));
        assert!(!is_pending_input(&consumed(message("m1", "s1", "t"))));
        assert!(is_pending_input(&report("r1", "s1", "c1", "Done.")));
        assert!(!is_pending_input(&consumed(report("r1", "s1", "c1", "Done."))));
        // The session's own reply and its cards never wait.
        let reply = MessageRow { author_kind: Some("agent".to_string()), ..message("a1", "s1", "t") };
        assert!(!is_pending_input(&reply));
        assert!(!is_pending_input(&card("q1", "s1", false)));
        let own = MessageRow { author_session_id: Some("s1".to_string()), ..reply.clone() };
        assert!(!is_pending_input(&own));
    }

    /// #EXP-2069 (`chat-express.json` `inputCases`): a person's message
    /// carrying an `action` card reaches the agent as its `[action]` line,
    /// then the body, byte for byte.
    #[test]
    fn an_action_card_reads_as_its_action_input() {
        let fixture = domain::chat_express::fixture();
        let cases = fixture["inputCases"].as_array().expect("inputCases");
        assert!(!cases.is_empty());
        for case in cases {
            let row = MessageRow {
                body: Some(case["body"].as_str().unwrap().to_string()),
                card: Some(case["card"].clone()),
                ..message("m9", "s1", "2026-10-02T00:00:00Z")
            };
            assert!(is_pending_input(&row), "{}", case["name"]);
            assert_eq!(input_text(&row, &[], &MemberInputs::default()), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
        // A card that is not an action reads as before.
        let plain = MessageRow { card: Some(serde_json::json!({"kind": "note"})), ..message("m8", "s1", "t") };
        assert_eq!(input_text(&plain, &[], &MemberInputs::default()), "body of m8");
    }

    #[test]
    fn a_report_reads_as_the_childs_summary_with_its_id() {
        let child = SessionRow { title: Some("Fix the cart".to_string()), ..session("c1", "ended", DEV, "t") };
        let sessions = vec![child];
        assert_eq!(
            input_text(&report("r1", "s1", "c1", "Opened PR #12."), &sessions, &MemberInputs::default()),
            "Report from Fix the cart (session c1, ended): Opened PR #12."
        );
        // An unsynced (or untitled) child is a Session; no summary = the body.
        let mut bare = report("r2", "s1", "c9", "");
        bare.body = Some("Ended without a summary.".to_string());
        assert_eq!(
            input_text(&bare, &sessions, &MemberInputs::default()),
            "Report from Session (session c9, ended): Ended without a summary."
        );
        let asked = MessageRow {
            card: None,
            body: Some("Which branch?".to_string()),
            ..report("q2", "s1", "c1", "")
        };
        assert_eq!(input_text(&asked, &sessions, &MemberInputs::default()), "Message from Fix the cart (session c1): Which branch?");
        assert_eq!(input_text(&message("m1", "s1", "t"), &sessions, &MemberInputs::default()), "body of m1");
    }

    #[test]
    fn a_system_input_is_led_by_its_marker_tag() {
        // #EXP-1772 (transcript-grouping.json feedInput): an `event` card's
        // input reads `[<key>] ` + exactly today's text.
        let event = |card: serde_json::Value, body: &str| MessageRow {
            body: Some(body.to_string()),
            card: Some(card),
            ..message("e1", "s1", "2026-10-02T00:00:01Z")
        };
        let fired = event(
            serde_json::json!({"kind": "event", "event": "trigger_fired", "triggerId": "t1", "name": null}),
            "Schedule `*/30 * * * *` fired.",
        );
        assert_eq!(input_text(&fired, &[], &MemberInputs::default()), "[schedule] Schedule `*/30 * * * *` fired.");
        let blank = event(serde_json::json!({"kind": "event", "event": "trigger_fired", "name": "  "}), "x");
        assert_eq!(input_tag(&blank), Some("schedule"));
        let named = event(serde_json::json!({"kind": "event", "event": "trigger_fired", "name": "pr.merged"}), "x");
        assert_eq!(input_tag(&named), Some("event"));
        for key in ["pr_opened", "pr_merged", "pr_merge", "pr_checks"] {
            let line = event(serde_json::json!({"kind": "event", "event": key}), "x");
            assert_eq!(input_tag(&line), Some(key));
        }
        let other = event(serde_json::json!({"kind": "event", "event": "issue_linked"}), "x");
        assert_eq!(input_text(&other, &[], &MemberInputs::default()), "[event] x");
        // A session status line keeps its `Message from …` lead after the tag.
        let child = SessionRow { title: Some("Fix the cart".to_string()), ..session("c1", "running", DEV, "t") };
        let status = MessageRow {
            author_kind: Some("system".to_string()),
            author_session_id: Some("c1".to_string()),
            body: Some("Started working on its device.".to_string()),
            card: Some(serde_json::json!({"kind": "event", "event": "session_started", "sessionId": "c1"})),
            ..message("e2", "s1", "2026-10-02T00:00:02Z")
        };
        assert_eq!(
            input_text(&status, &[child], &MemberInputs::default()),
            "[session] Message from Fix the cart (session c1): Started working on its device."
        );
        let tagged = domain::transcript_grouping::feed_input(&input_text(&fired, &[], &MemberInputs::default()));
        assert!(matches!(tagged, Some(domain::transcript_grouping::FeedInput::Marker { ref key, .. }) if key == "schedule"));
        // Everything else is untouched.
        assert_eq!(input_tag(&message("m1", "s1", "t")), None);
        assert_eq!(input_tag(&report("r1", "s1", "c1", "Done.")), None);
        assert_eq!(input_text(&message("m1", "s1", "t"), &[], &MemberInputs::default()), "body of m1");
    }

    /// #EXP-1990 (transcript-grouping.json MEMBER INPUTS): in a team agent's
    /// group chat a person's plain message names its author; every other
    /// session and every other input stays byte-identical.
    #[test]
    fn a_group_chats_person_line_names_its_member() {
        use domain::transcript_grouping::{feed_input, FeedInput};
        let agent = |id: &str, group: Option<&str>| -> domain::rows::AgentDefRow {
            serde_json::from_value(serde_json::json!({"id": id, "group_chat_id": group})).expect("an agents row")
        };
        let root = |id: &str, agent: &str| SessionRow { agent_id: Some(agent.to_string()), ..session(id, "idle", DEV, "t") };
        let user = |id: &str, name: Option<&str>| domain::rows::User {
            id: id.to_string(),
            name: name.map(str::to_string),
            email: None,
            image: None,
            created_at: None,
            updated_at: None,
        };
        // g1 = Release's group chat; p1 = a private conversation with an
        // agent that has no group chat; c1 = a child of the group chat.
        let child = SessionRow { parent_id: Some("g1".to_string()), ..root("c1", "a1") };
        let sessions = vec![root("g1", "a1"), root("p1", "a2"), child];
        let agents = vec![agent("a1", Some("g1")), agent("a2", None)];
        let users = vec![user("u-mira", Some("Mira Chen")), user("u-blank", Some("  "))];
        let members = MemberInputs::new(&sessions, &agents, &users);
        let by = |session: &str, author: &str, body: &str| MessageRow {
            author_id: Some(author.to_string()),
            body: Some(body.to_string()),
            ..message("m1", session, "2026-10-02T00:00:00Z")
        };
        let line = input_text(&by("g1", "u-mira", "Ship it\n\nnow"), &sessions, &members);
        assert_eq!(line, "Message from Mira Chen (member u-mira): Ship it\n\nnow");
        assert_eq!(
            feed_input(&line),
            Some(FeedInput::Member { name: "Mira Chen".into(), user_id: "u-mira".into(), body: "Ship it\n\nnow".into() })
        );
        // A member whose row is gone (or nameless) reads the fallback name.
        for gone in ["u-gone", "u-blank"] {
            assert_eq!(
                input_text(&by("g1", gone, "hi"), &sessions, &members),
                format!("Message from Former member (member {gone}): hi")
            );
        }
        // The same line in a private conversation, in a child of the group
        // chat, and on a device that syncs no agents = the bare body.
        assert_eq!(input_text(&by("p1", "u-mira", "Ship it"), &sessions, &members), "Ship it");
        assert_eq!(input_text(&by("c1", "u-mira", "Ship it"), &sessions, &members), "Ship it");
        assert_eq!(input_text(&by("g1", "u-mira", "Ship it"), &sessions, &MemberInputs::default()), "Ship it");
        // #FEED-312: a command stays the command the device acts on.
        for command in ["/new", " /new\n", "/compact keep the plan", "/model opus"] {
            let row = by("g1", "u-mira", command);
            let body = input_text(&row, &sessions, &members);
            assert_eq!(body, command);
            assert_eq!(is_new_conversation(&MessageRow { body: Some(body), ..row }), command.trim() == "/new");
        }
        // A message without an author keeps its body.
        assert_eq!(input_text(&message("m1", "g1", "t"), &sessions, &members), "body of m1");
        // A trigger's event card keeps its tag, an action card its form,
        // another session's message its own lead.
        let fired = MessageRow {
            card: Some(serde_json::json!({"kind": "event", "event": "trigger_fired", "name": null})),
            ..by("g1", "u-mira", "Schedule `*/30 * * * *` fired.")
        };
        assert_eq!(input_text(&fired, &sessions, &members), "[schedule] Schedule `*/30 * * * *` fired.");
        let case = &domain::chat_express::fixture()["inputCases"][0];
        let pressed = MessageRow { card: Some(case["card"].clone()), ..by("g1", "u-mira", case["body"].as_str().unwrap()) };
        assert_eq!(input_text(&pressed, &sessions, &members), case["expected"].as_str().unwrap());
        let relayed = MessageRow {
            author_kind: Some("agent".to_string()),
            author_session_id: Some("c1".to_string()),
            ..by("g1", "u-mira", "Which branch?")
        };
        assert_eq!(
            domain::transcript_grouping::cross_session_input(&input_text(&relayed, &sessions, &members)).map(|input| input.session_id),
            Some("c1".to_string())
        );
        // The plan hands the worded text on; the row it read is untouched.
        let pending = by("g1", "u-mira", "Ship it");
        let live: HashMap<String, LiveView> = HashMap::from([("g1".to_string(), LiveView::default())]);
        let rows = vec![SessionRow { status: Some("idle".to_string()), ..root("g1", "a1") }];
        let actions = plan(PickupInput {
            device_id: DEV,
            sessions: &rows,
            messages: std::slice::from_ref(&pending),
            live: &live,
            in_flight: &HashSet::new(),
            revive_held: &HashSet::new(),
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::new(&rows, &agents, &users),
        });
        let delivered: Vec<&str> = actions
            .iter()
            .flat_map(|action| match action {
                PickupAction::Deliver { messages, .. } => messages.iter().filter_map(|m| m.body.as_deref()).collect(),
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(delivered, ["Message from Mira Chen (member u-mira): Ship it"]);
        assert_eq!(pending.body.as_deref(), Some("Ship it"));
        // #EXP-2119: a card's answer reads as the member who answered it;
        // a session's answer, and any answer outside a group chat, as before.
        let answer = |root: &str, by: Option<&str>| {
            let mut card = serde_json::json!({"kind": "question", "question": "Which?", "options": ["a"], "answers": ["a"]});
            if let Some(by) = by {
                card["answeredBy"] = serde_json::json!(by);
            }
            tool_card("q1", root, card)
        };
        assert_eq!(
            answered_card_input(&answer("g1", Some("u-mira")), &members),
            "Message from Mira Chen (member u-mira): Answer to \"Which?\": a"
        );
        assert_eq!(answered_card_input(&answer("g1", None), &members), "Answer to \"Which?\": a");
        assert_eq!(answered_card_input(&answer("c1", Some("u-mira")), &members), "Answer to \"Which?\": a");
        let card = answer("g1", Some("u-mira"));
        let actions = plan(PickupInput {
            device_id: DEV,
            sessions: &rows,
            messages: std::slice::from_ref(&card),
            live: &live,
            in_flight: &HashSet::new(),
            revive_held: &HashSet::new(),
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::new(&rows, &agents, &users),
        });
        assert!(
            matches!(actions.as_slice(), [PickupAction::DeliverAnswer { text, .. }] if text == "Message from Mira Chen (member u-mira): Answer to \"Which?\": a"),
            "{actions:?}"
        );
    }

    #[test]
    fn a_private_report_reads_with_its_hint_never_the_bare_lead() {
        // #FEED-158 (packages/eagent incidents.json): the starter got only
        // "A private chat finished." and took the run for empty.
        let child = SessionRow { title: Some("MA-1418".to_string()), ..session("d02b2da4", "ended", DEV, "t") };
        let mut hidden = report("r1", "s1", "d02b2da4", "A private chat finished.");
        hidden.body = Some(
            "A private chat finished.\nRead it with exponential_sessions({op: \"get\", id: \"d02b2da4\"}) if your account may see it."
                .to_string(),
        );
        assert_eq!(
            input_text(&hidden, &[child], &MemberInputs::default()),
            "Report from MA-1418 (session d02b2da4, ended): A private chat finished.\nRead it with exponential_sessions({op: \"get\", id: \"d02b2da4\"}) if your account may see it."
        );
    }

    #[test]
    fn a_report_wakes_an_idle_parent_and_reaches_a_live_one_like_a_message() {
        let parent = session("s1", "idle", DEV, "2026-10-01T00:00:00Z");
        let child = SessionRow {
            parent_id: Some("s1".to_string()),
            title: Some("Fix the cart".to_string()),
            ..session("c1", "ended", DEV, "2026-10-01T00:00:01Z")
        };
        let rows = vec![report("r1", "s1", "c1", "Opened PR #12.")];
        let expected = MessageRow {
            body: Some("Report from Fix the cart (session c1, ended): Opened PR #12.".to_string()),
            ..rows[0].clone()
        };
        assert_eq!(
            Pass::new(vec![parent.clone(), child.clone()], rows.clone()).run(),
            vec![PickupAction::Resume { session: parent.clone(), messages: vec![expected.clone()] }]
        );
        let running = session("s1", "running", DEV, "2026-10-01T00:00:00Z");
        assert_eq!(
            Pass::new(vec![running, child.clone()], rows.clone()).live("s1", LiveView::default()).run(),
            vec![PickupAction::Deliver { session_id: "s1".to_string(), messages: vec![expected] }]
        );
        // Consumed = delivered: nothing more.
        let done = vec![consumed(rows[0].clone())];
        assert_eq!(Pass::new(vec![parent, child], done).run(), vec![]);
    }

    #[test]
    fn a_queued_row_on_this_device_launches_and_nothing_else_does() {
        let mine = session("s1", "queued", DEV, "2026-10-01T00:00:00Z");
        let pass = Pass::new(
            vec![
                mine.clone(),
                session("s2", "queued", "dev-2", "2026-10-01T00:00:00Z"),
                session("s3", "ended", DEV, "2026-10-01T00:00:00Z"),
                session("s4", "running", DEV, "2026-10-01T00:00:00Z"),
                session("s5", "idle", DEV, "2026-10-01T00:00:00Z"),
            ],
            vec![],
        );
        assert_eq!(pass.run(), vec![PickupAction::Launch { session: mine }]);
    }

    #[test]
    fn in_flight_and_live_rows_are_not_launched_again() {
        let mut pass = Pass::new(
            vec![
                session("s1", "queued", DEV, "2026-10-01T00:00:00Z"),
                session("s2", "queued", DEV, "2026-10-01T00:00:00Z"),
            ],
            vec![message("m1", "s1", "2026-10-02T00:00:00Z")],
        )
        .live("s2", LiveView::default());
        pass.in_flight.insert("s1".to_string());
        assert_eq!(pass.run(), vec![]);
    }

    #[test]
    fn a_queued_agent_launches() {
        let row = agent("a1", "queued");
        assert_eq!(
            Pass::new(vec![row.clone()], vec![]).run(),
            vec![PickupAction::Launch { session: row }]
        );
    }

    #[test]
    fn an_engineless_running_or_idle_row_with_a_pending_message_resumes_on_the_oldest() {
        let chat = session("s1", "idle", DEV, "2026-10-01T00:00:00Z");
        let restarted = session("s2", "running", DEV, "2026-10-01T00:00:01Z");
        let sleeping = agent("a1", "idle");
        let pass = Pass::new(
            vec![
                chat.clone(),
                restarted.clone(),
                sleeping.clone(),
                session("s3", "idle", DEV, "2026-10-01T00:00:02Z"),
                session("s4", "ended", DEV, "2026-10-01T00:00:03Z"),
                session("s5", "idle", "dev-2", "2026-10-01T00:00:04Z"),
            ],
            vec![
                message("m2", "s1", "2026-10-02T00:00:02Z"),
                message("m1", "s1", "2026-10-02T00:00:01Z"),
                message("m3", "s2", "2026-10-02T00:00:00Z"),
                message("m4", "a1", "2026-10-02T00:00:00Z"),
                consumed(message("m5", "s3", "2026-10-02T00:00:00Z")),
                message("m6", "s4", "2026-10-02T00:00:00Z"),
                message("m7", "s5", "2026-10-02T00:00:00Z"),
            ],
        );
        assert_eq!(
            pass.run(),
            vec![
                PickupAction::Resume {
                    session: sleeping,
                    messages: vec![message("m4", "a1", "2026-10-02T00:00:00Z")],
                },
                // FEED-129: every pending message, oldest first.
                PickupAction::Resume {
                    session: chat,
                    messages: vec![
                        message("m1", "s1", "2026-10-02T00:00:01Z"),
                        message("m2", "s1", "2026-10-02T00:00:02Z"),
                    ],
                },
                PickupAction::Resume {
                    session: restarted,
                    messages: vec![message("m3", "s2", "2026-10-02T00:00:00Z")],
                },
            ]
        );
    }

    #[test]
    fn ended_and_gone_live_sessions_are_killed_and_get_nothing_else() {
        let pass = Pass::new(
            vec![session("s1", "ended", DEV, "2026-10-01T00:00:00Z")],
            vec![message("m1", "s1", "2026-10-02T00:00:00Z")],
        )
        .live("s1", handed(&["gone"]))
        .live("s2", LiveView::default());
        assert_eq!(
            pass.run(),
            vec![
                PickupAction::Kill { session_id: "s1".to_string() },
                PickupAction::Kill { session_id: "s2".to_string() },
            ]
        );
    }

    /// EXP-1542 (#FEED-169, review): the SERVER's record decides who hands
    /// off: a move FROM this device not handed off yet = a HandOff (live:
    /// after its kill; else from the run record, a revived root now naming
    /// another device included); a move TO this device, a handed-off one
    /// and a plain end never do. Before the record syncs, a live row's
    /// moved line written with its end still counts; an OLD moved line (a
    /// session that moved here and ended later) never does.
    #[test]
    fn only_a_recorded_move_from_this_device_hands_its_branch_off() {
        let ended = |id: &str, device: &str| SessionRow {
            branch: Some(format!("exp/session-{id}")),
            ended_at: Some("2026-10-02T00:00:01Z".to_string()),
            ..session(id, "ended", device, "2026-10-01T00:00:00Z")
        };
        let moved_line = |id: &str, session: &str, at: &str| MessageRow {
            author_kind: Some("system".to_string()),
            body: Some("Moved from Laptop to DESKTOP-2K0CVDE".to_string()),
            consumed_at: Some(at.to_string()),
            ..message(id, session, at)
        };
        let record = |id: &str, session: &str, from: &str, handed_off: bool| MoveRecord {
            id: id.to_string(),
            session_id: session.to_string(),
            from_device_id: from.to_string(),
            handed_off,
        };
        let pass = Pass::new(
            vec![ended("s1", DEV), ended("s2", DEV), ended("s3", DEV), ended("s4", DEV), ended("s5", "dev-b"), ended("s6", DEV)],
            vec![moved_line("m3", "s3", "2026-10-01T00:00:05Z")],
        )
        .live("s1", LiveView::default())
        .moves(vec![
            record("mv-1", "s1", DEV, false),
            record("mv-2", "s2", DEV, false),
            // s3 moved HERE once and ended here later: no record from here.
            record("mv-3", "s3", "dev-b", false),
            record("mv-4", "s4", DEV, true),
            // A revived root: the row names the new device now.
            record("mv-5", "s5", DEV, false),
        ]);
        assert_eq!(
            pass.run(),
            vec![
                PickupAction::Kill { session_id: "s1".to_string() },
                PickupAction::HandOff { session_id: "s1".to_string(), live: true, move_id: Some("mv-1".to_string()) },
                PickupAction::HandOff { session_id: "s2".to_string(), live: false, move_id: Some("mv-2".to_string()) },
                PickupAction::HandOff { session_id: "s5".to_string(), live: false, move_id: Some("mv-5".to_string()) },
            ]
        );
        // A live relocation read before its record synced: the line written
        // with its end counts; an old line, or one on a row naming another
        // device, does not.
        let fresh = Pass::new(vec![ended("s6", DEV)], vec![moved_line("m6", "s6", "2026-10-02T00:00:01Z")])
            .live("s6", LiveView::default());
        assert_eq!(
            fresh.run(),
            vec![
                PickupAction::Kill { session_id: "s6".to_string() },
                PickupAction::HandOff { session_id: "s6".to_string(), live: true, move_id: None },
            ]
        );
        let old = Pass::new(vec![ended("s3", DEV)], vec![moved_line("m3", "s3", "2026-10-01T00:00:05Z")])
            .live("s3", LiveView::default());
        assert_eq!(old.run(), vec![PickupAction::Kill { session_id: "s3".to_string() }]);
        // A person's text that reads the same is no moved line.
        let person = MessageRow { body: Some("Moved from here".to_string()), ..message("m7", "s6", "2026-10-02T00:00:01Z") };
        assert!(!relocated_just_now(&ended("s6", DEV), &[&person], DEV));
    }

    /// EXP-1542: the records come off the synced events, SERVER-emitted
    /// only (an agent's `events_emit` of the same name is none), a
    /// `session.handed_off` naming the move marks it done.
    #[test]
    fn move_records_read_the_servers_events_only() {
        let event = |id: &str, name: &str, by: &str, payload: serde_json::Value| domain::rows::EventRow {
            id: id.to_string(),
            team_id: Some("team-1".to_string()),
            name: Some(name.to_string()),
            payload: Some(payload),
            emitted_by: Some(by.to_string()),
            session_id: None,
            user_id: None,
            created_at: None,
        };
        let moved = |id: &str, by: &str| {
            event(id, SESSION_MOVED_EVENT, by, serde_json::json!({"sessionId": "s1", "continuationId": "s2", "fromDeviceId": DEV, "toDeviceId": "dev-b"}))
        };
        let events = vec![
            moved("e1", "server"),
            moved("e2", "session"),
            moved("e3", "server"),
            event("e4", SESSION_HANDED_OFF_EVENT, "server", serde_json::json!({"moveId": "e1", "outcome": "pushed"})),
            event("e5", SESSION_HANDED_OFF_EVENT, "session", serde_json::json!({"moveId": "e3", "outcome": "pushed"})),
            event("e6", SESSION_MOVED_EVENT, "server", serde_json::json!({"sessionId": "s1"})),
        ];
        let records = move_records(&events);
        assert_eq!(
            records,
            vec![
                MoveRecord { id: "e1".to_string(), session_id: "s1".to_string(), from_device_id: DEV.to_string(), handed_off: true },
                MoveRecord { id: "e3".to_string(), session_id: "s1".to_string(), from_device_id: DEV.to_string(), handed_off: false },
            ]
        );
    }

    /// EXP-1542 (review): a no-engine hand-off with no run record reports
    /// `none` at once (the continuation stops waiting); a run another live
    /// process here holds (a foreground `code`/`run`) WAITS for it to exit
    /// (the daemon retries, never gives up); its own or a dead pid runs.
    #[test]
    fn a_hand_off_waits_for_a_live_foreground_host_and_runs_once_it_is_gone() {
        assert_eq!(hand_off_step(None, 10, |_| true), HandOffStep::Nothing);
        let dir = temp_dir("pickup-hand-off-step");
        let record = |pid: Option<u32>| RunRecord {
            clone: Some(std::path::PathBuf::from("/tmp/clone")),
            branch: Some("exp/session-s1".to_string()),
            base_branch: Some("main".to_string()),
            host_pid: pid,
            ..record(&dir.0, "s1")
        };
        assert_eq!(hand_off_step(Some(record(Some(77))), 10, |pid| pid == 77), HandOffStep::Wait);
        assert!(matches!(hand_off_step(Some(record(Some(77))), 10, |_| false), HandOffStep::Run(_)));
        assert!(matches!(hand_off_step(Some(record(Some(10))), 10, |_| true), HandOffStep::Run(_)));
        let repo_less = RunRecord { clone: None, ..record(None) };
        assert_eq!(hand_off_step(Some(repo_less), 10, |_| true), HandOffStep::Nothing);
    }

    #[test]
    fn a_handed_message_whose_row_is_gone_is_revoked_a_consumed_one_is_not() {
        let pass = Pass::new(
            vec![session("s1", "running", DEV, "2026-10-01T00:00:00Z")],
            vec![consumed(message("m1", "s1", "2026-10-02T00:00:01Z"))],
        )
        .live("s1", handed(&["m1", "m2"]));
        assert_eq!(
            pass.run(),
            vec![PickupAction::Revoke { session_id: "s1".to_string(), message_id: "m2".to_string() }]
        );
    }

    /// #FEED-229: a stranded handed message (an idle engine never read it,
    /// its row still pending) is revoked and delivered again; a handed one
    /// that is merely in flight is left alone.
    #[test]
    fn a_stranded_handed_message_is_revoked_and_delivered_again() {
        let row = message("m1", "s1", "2026-10-02T00:00:01Z");
        let pass = Pass::new(
            vec![session("s1", "running", DEV, "2026-10-01T00:00:00Z")],
            vec![row.clone(), message("m2", "s1", "2026-10-02T00:00:02Z")],
        )
        .live(
            "s1",
            LiveView { stranded: HashSet::from(["m1".to_string()]), ..handed(&["m1", "m2"]) },
        );
        assert_eq!(
            pass.run(),
            vec![
                PickupAction::Revoke { session_id: "s1".to_string(), message_id: "m1".to_string() },
                PickupAction::Deliver { session_id: "s1".to_string(), messages: vec![row] },
            ]
        );
    }

    /// EXP-1316: a relay answer finds the card posted for its question,
    /// once; another session's or an unknown question finds none.
    #[test]
    fn a_relay_answer_maps_onto_its_card_once() {
        let cards = HashMap::from([
            ("c1".to_string(), "q-1".to_string()),
            ("c2".to_string(), "q-2".to_string()),
        ]);
        assert_eq!(card_message_for(&cards, "q-2").as_deref(), Some("c2"));
        assert_eq!(card_message_for(&cards, "q-9"), None);

        let engine = Arc::new(FakeEngine::default());
        engine.cards.lock().unwrap().extend(cards);
        let live = LiveRegistry::default();
        live.insert("s1", engine, None);
        let input = live
            .resolve_card_input("s1", "q-1", None, Some("rejected".into()), None, Some("Smaller".into()))
            .expect("the card");
        assert_eq!(
            input,
            api::sessions::AnswerInput {
                message_id: "c1".into(),
                answer: None,
                decision: Some("rejected".into()),
                fresh: None,
                feedback: Some("Smaller".into()),
                ..Default::default()
            }
        );
        assert!(live.resolve_card_input("s1", "q-1", Some("a".into()), None, None, None).is_none(), "once");
        assert!(live.resolve_card_input("s2", "q-2", Some("a".into()), None, None, None).is_none());
        assert!(!live.live_views()["s1"].open_cards.contains_key("c1"), "never re-fed");
    }

    #[test]
    fn only_answered_open_cards_are_answered() {
        let answered = card("c1", "s1", true);
        let view = LiveView {
            open_cards: HashMap::from([
                ("c1".to_string(), "q-1".to_string()),
                ("c2".to_string(), "q-2".to_string()),
                ("c-gone".to_string(), "q-3".to_string()),
            ]),
            ..LiveView::default()
        };
        let pass = Pass::new(
            vec![session("s1", "running", DEV, "2026-10-01T00:00:00Z")],
            // c2 is still open; c3 is answered but not one of ours.
            vec![answered.clone(), card("c2", "s1", false), card("c3", "s1", true)],
        )
        .live("s1", view);
        assert_eq!(
            pass.run(),
            vec![PickupAction::Answer {
                session_id: "s1".to_string(),
                message_id: "c1".to_string(),
                question_id: "q-1".to_string(),
                card: answered.card.unwrap(),
            }]
        );
    }

    #[test]
    fn a_pass_orders_kills_starts_revokes_deliveries_answers() {
        let late = session("q2", "queued", DEV, "2026-10-01T00:00:09Z");
        let early = session("q1", "queued", DEV, "2026-10-01T00:00:01Z");
        let idle = session("i1", "idle", DEV, "2026-10-01T00:00:05Z");
        let answered = card("c1", "l1", true);
        let pass = Pass::new(
            vec![
                late.clone(),
                session("l1", "running", DEV, "2026-10-01T00:00:00Z"),
                session("l2", "running", DEV, "2026-10-01T00:00:00Z"),
                idle.clone(),
                early.clone(),
            ],
            vec![
                message("m-l2", "l2", "2026-10-02T00:00:01Z"),
                message("m-l1", "l1", "2026-10-02T00:00:02Z"),
                message("m-i1", "i1", "2026-10-02T00:00:00Z"),
                answered.clone(),
            ],
        )
        .live(
            "l1",
            LiveView {
                handed: HashSet::from(["revoked".to_string()]),
                open_cards: HashMap::from([("c1".to_string(), "q-1".to_string())]),
                row_account: None,
                running_account: None,
                options: None,
                agent_model: None,
                stranded: HashSet::new(),
                ending: false,
            },
        )
        .live("l2", LiveView::default())
        .live("dead", LiveView::default());
        assert_eq!(
            pass.run(),
            vec![
                PickupAction::Kill { session_id: "dead".to_string() },
                PickupAction::Launch { session: early },
                PickupAction::Resume {
                    session: idle,
                    messages: vec![message("m-i1", "i1", "2026-10-02T00:00:00Z")],
                },
                PickupAction::Launch { session: late },
                PickupAction::Revoke { session_id: "l1".to_string(), message_id: "revoked".to_string() },
                PickupAction::Deliver {
                    session_id: "l2".to_string(),
                    messages: vec![message("m-l2", "l2", "2026-10-02T00:00:01Z")],
                },
                PickupAction::Deliver {
                    session_id: "l1".to_string(),
                    messages: vec![message("m-l1", "l1", "2026-10-02T00:00:02Z")],
                },
                PickupAction::Answer {
                    session_id: "l1".to_string(),
                    message_id: "c1".to_string(),
                    question_id: "q-1".to_string(),
                    card: answered.card.unwrap(),
                },
            ]
        );
    }

    // ---- ClaimLock + LiveRegistry ----

    /// EXP-2130, the other process of the tests below: takes a claim, says
    /// so, then holds it (`hold`) or re-execs (`exec`, what an update does).
    #[cfg(unix)]
    #[test]
    #[ignore = "a helper process of the claim tests"]
    fn claim_holder_process() {
        let Ok(dir) = std::env::var("EXP_TEST_CLAIM_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        let claim = ClaimLock::try_acquire(&dir, "s-1").unwrap().expect("free");
        std::fs::write(dir.join("held"), "").unwrap();
        if std::env::var("EXP_TEST_CLAIM_EXEC").is_ok() {
            use std::os::unix::process::CommandExt;
            panic!("{}", std::process::Command::new("sleep").arg("120").exec());
        }
        std::thread::sleep(std::time::Duration::from_secs(120));
        drop(claim);
    }

    #[cfg(unix)]
    struct ClaimHolder(std::process::Child);

    #[cfg(unix)]
    impl ClaimHolder {
        fn start(dir: &std::path::Path, exec: bool) -> Self {
            let _ = std::fs::remove_file(dir.join("held"));
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "pickup::tests::claim_holder_process", "--ignored", "--nocapture"])
                .env("EXP_TEST_CLAIM_DIR", dir)
                .stdout(std::process::Stdio::null());
            if exec {
                command.env("EXP_TEST_CLAIM_EXEC", "1");
            }
            let held = Self(command.spawn().unwrap());
            for _ in 0..600 {
                if dir.join("held").exists() {
                    return held;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            panic!("the holder never took the claim");
        }

        fn kill(mut self) {
            self.0.kill().unwrap();
            self.0.wait().unwrap();
        }
    }

    #[cfg(unix)]
    impl Drop for ClaimHolder {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// EXP-2130: a live process's claim is never taken (also once its
    /// heartbeat stalled past `stale`); a killed one's at once, not 30 s later.
    #[cfg(unix)]
    #[test]
    fn a_killed_process_claim_is_taken_at_once_and_a_live_ones_never() {
        let dir = temp_dir("pickup-claim-killed");
        let holder = ClaimHolder::start(&dir.0, false);
        assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none(), "held by a live process");
        // A stalled host: stopped, its directory an hour old.
        unsafe { libc::kill(holder.0.id() as i32, libc::SIGSTOP) };
        let lock = ClaimLock::path(&dir.0, "s-1").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::open(&lock).unwrap().set_modified(old).unwrap();
        assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none(), "stalled is not gone");
        unsafe { libc::kill(holder.0.id() as i32, libc::SIGCONT) };
        holder.kill();

        let holder = ClaimHolder::start(&dir.0, false);
        holder.kill();
        assert!(lock.is_dir(), "killed: nothing was released");
        let claim = ClaimLock::try_acquire(&dir.0, "s-1").unwrap().expect("taken at once");
        assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none(), "by one process only");
        drop(claim);
        assert_eq!(std::fs::read_dir(dir.0.join(CLAIMS_DIR)).unwrap().count(), 0, "released in full");
    }

    /// EXP-2130: an update re-execs the daemon under the SAME pid.
    #[cfg(unix)]
    #[test]
    fn a_re_execd_process_claim_is_taken_at_once() {
        let dir = temp_dir("pickup-claim-exec");
        let _holder = ClaimHolder::start(&dir.0, true);
        let mut claim = None;
        // The helper says "held" before it execs.
        for _ in 0..100 {
            claim = ClaimLock::try_acquire(&dir.0, "s-1").unwrap();
            if claim.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(claim.is_some());
    }

    /// EXP-2130: many processes' worth of contenders over one dead claim:
    /// one gets it.
    #[cfg(unix)]
    #[test]
    fn one_contender_takes_a_dead_claim() {
        let dir = temp_dir("pickup-claim-race");
        ClaimHolder::start(&dir.0, false).kill();
        let gate = std::sync::Barrier::new(16);
        let taken: Vec<ClaimLock> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..16)
                .map(|_| scope.spawn(|| {
                    gate.wait();
                    ClaimLock::try_acquire(&dir.0, "s-1").unwrap()
                }))
                .collect();
            runs.into_iter().filter_map(|run| run.join().unwrap()).collect()
        });
        assert_eq!(taken.len(), 1);
    }

    /// EXP-2130: what keeps the 30 s rule: a dead holder whose AGENT still
    /// runs, and a claim an older build (no holder file) took after it.
    #[cfg(unix)]
    #[test]
    fn a_dead_holders_live_agent_and_an_older_builds_claim_are_not_taken_over() {
        let dir = temp_dir("pickup-claim-agent");
        let mut agent = std::process::Command::new("sleep").arg("120").spawn().unwrap();
        ClaimHolder::start(&dir.0, false).kill();
        crate::run_registry::record(&dir.0, RunRecord { acp_child_pid: Some(agent.id()), ..record(&dir.0, "s-1") });
        let taken = ClaimLock::try_acquire(&dir.0, "s-1");
        agent.kill().unwrap();
        agent.wait().unwrap();
        assert!(taken.unwrap().is_none(), "its agent still runs");
        assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_some(), "the agent went");

        ClaimHolder::start(&dir.0, false).kill();
        let lock = ClaimLock::path(&dir.0, "s-1").unwrap();
        std::fs::remove_dir(&lock).unwrap();
        std::fs::create_dir(&lock).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
        std::fs::File::open(&lock).unwrap().set_modified(later).unwrap();
        assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none(), "an older build's");
    }

    #[test]
    fn a_claim_is_exclusive_until_released() {
        let dir = temp_dir("pickup-claim");
        let first = ClaimLock::try_acquire(&dir.0, "s-1").unwrap().expect("first claim");
        assert!(dir.0.join(CLAIMS_DIR).join("s-1.lock").is_dir());
        assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none());
        assert!(ClaimLock::try_acquire(&dir.0, "s-2").unwrap().is_some());
        drop(first);
        assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_some());
        assert!(ClaimLock::try_acquire(&dir.0, "../escape").is_err());
        assert!(ClaimLock::try_acquire(&dir.0, "").is_err());
    }

    #[derive(Default)]
    struct FakeEngine {
        delivered: Mutex<Vec<(String, String)>>,
        /// EXP-1896: the delivered ids handed as no person's.
        wakes: Mutex<Vec<String>>,
        unqueued: Mutex<Vec<String>>,
        answers: Mutex<Vec<(String, serde_json::Value)>>,
        cards: Mutex<HashMap<String, String>>,
        killed: Mutex<Option<&'static str>>,
        done: AtomicBool,
        /// A turn in flight (`is_idle` = false).
        working: AtomicBool,
        /// #EXP-2085: the background tasks the run lists; its end takes
        /// them down.
        background: Mutex<Vec<String>>,
        /// EXP-1334: live plan-mode switches, in order.
        plan_switches: Mutex<Vec<bool>>,
        /// EXP-1334: the run's current plan mode (`None` = unknown).
        mode: Mutex<Option<bool>>,
        /// EXP-1334: live model switches, in order.
        model_switches: Mutex<Vec<String>>,
        /// EXP-1334: the run's current model (`None` = unknown).
        model: Mutex<Option<String>>,
        /// EXP-1280: answered tool cards delivered, in order:
        /// (message id, text, approved, fresh).
        answered: Mutex<Vec<(String, String, bool, bool)>>,
        /// S-4: the run's last activity (`None` = never reported).
        activity: Mutex<Option<std::time::Instant>>,
        /// #FEED-229: handed ids the agent has not read yet.
        unread: Mutex<HashSet<String>>,
        /// #EXP-1909: a kill does not finish the run at once (a live turn's
        /// stop grace): `done` stays false until the test sets it.
        lingers: AtomicBool,
        /// #EXP-1909: how many kills reached the engine.
        kills: std::sync::atomic::AtomicUsize,
    }

    impl FakeEngine {
        fn delivered_ids(&self) -> Vec<String> {
            self.delivered.lock().unwrap().iter().map(|(id, _)| id.clone()).collect()
        }
    }

    impl LiveEngine for FakeEngine {
        fn ended_background_tasks(&self) -> Vec<String> {
            match *self.killed.lock().unwrap() {
                Some(_) => self.background.lock().unwrap().clone(),
                None => Vec::new(),
            }
        }
        fn deliver(&self, message_id: String, text: String) {
            self.delivered.lock().unwrap().push((message_id, text));
        }
        fn deliver_wake(&self, message_id: String, text: String) {
            self.wakes.lock().unwrap().push(message_id.clone());
            self.deliver(message_id, text);
        }
        fn unqueue(&self, message_id: &str) {
            self.unqueued.lock().unwrap().push(message_id.to_string());
        }
        fn answer_card(&self, question_id: &str, card: &serde_json::Value) {
            self.answers.lock().unwrap().push((question_id.to_string(), card.clone()));
        }
        fn open_cards(&self) -> HashMap<String, String> {
            self.cards.lock().unwrap().clone()
        }
        fn kill(&self, outcome: &'static str) {
            *self.killed.lock().unwrap() = Some(outcome);
            self.kills.fetch_add(1, Ordering::SeqCst);
            if !self.lingers.load(Ordering::SeqCst) {
                self.done.store(true, Ordering::SeqCst);
            }
        }
        fn is_done(&self) -> bool {
            self.done.load(Ordering::SeqCst)
        }
        fn is_idle(&self) -> bool {
            !self.working.load(Ordering::SeqCst)
        }
        fn suspend(&self) {
            self.kill("suspended");
        }
        fn set_plan_mode(&self, on: bool) {
            self.plan_switches.lock().unwrap().push(on);
            *self.mode.lock().unwrap() = Some(on);
        }
        fn deliver_answer(&self, message_id: String, text: String, approved: bool, fresh: bool) {
            if approved {
                *self.mode.lock().unwrap() = Some(false);
            }
            self.answered.lock().unwrap().push((message_id, text, approved, fresh));
        }
        fn plan_mode(&self) -> Option<bool> {
            *self.mode.lock().unwrap()
        }
        fn set_model(&self, model: &str) {
            self.model_switches.lock().unwrap().push(model.to_string());
            *self.model.lock().unwrap() = Some(model.to_string());
        }
        fn model(&self) -> Option<String> {
            self.model.lock().unwrap().clone()
        }
        fn last_activity(&self) -> Option<std::time::Instant> {
            *self.activity.lock().unwrap()
        }
        fn holds_unread(&self, message_id: &str) -> bool {
            self.unread.lock().unwrap().contains(message_id)
        }
    }

    /// #FEED-229: an idle engine holding a handed message it never read is
    /// stranded only after [`HANDED_IDLE_REDELIVER`]; a turn in flight, a
    /// read, or a re-delivery stops (and restarts) the clock.
    #[test]
    fn an_idle_engine_holding_an_unread_message_strands_it_after_a_minute() {
        let registry = LiveRegistry::default();
        let engine = Arc::new(FakeEngine::default());
        registry.insert("s1", engine.clone(), None);
        registry.mark_handed("s1", &["m1".to_string()]);
        engine.unread.lock().unwrap().insert("m1".to_string());
        let t0 = std::time::Instant::now();
        let at = |secs: u64| registry.live_views_at(t0 + std::time::Duration::from_secs(secs))["s1"].stranded.clone();
        assert!(at(0).is_empty());
        assert!(at(59).is_empty());
        assert_eq!(at(60), HashSet::from(["m1".to_string()]));
        // Mid-turn the message may still be read: never stranded, and the
        // clock starts over once the engine idles again.
        engine.working.store(true, Ordering::SeqCst);
        assert!(at(120).is_empty());
        engine.working.store(false, Ordering::SeqCst);
        assert!(at(121).is_empty());
        assert_eq!(at(181), HashSet::from(["m1".to_string()]));
        // A re-delivery restarts it.
        registry.mark_handed("s1", &["m1".to_string()]);
        assert!(at(182).is_empty());
        // Read: nothing to rescue.
        engine.unread.lock().unwrap().clear();
        assert!(at(1000).is_empty());
    }

    #[test]
    fn the_registry_views_running_engines_and_prunes_done_ones() {
        let dir = temp_dir("pickup-registry");
        let registry = LiveRegistry::default();
        let running = Arc::new(FakeEngine::default());
        running.cards.lock().unwrap().insert("c1".to_string(), "q-1".to_string());
        running.cards.lock().unwrap().insert("c2".to_string(), "q-2".to_string());
        let done = Arc::new(FakeEngine::default());
        done.done.store(true, Ordering::SeqCst);
        registry.insert("s1", running.clone(), None);
        let claim = ClaimLock::try_acquire(&dir.0, "s2").unwrap();
        registry.insert("s2", done.clone(), claim);
        registry.mark_handed("s1", &["m1".to_string(), "m2".to_string()]);
        registry.mark_answered("s1", "c1");
        registry.settle_handed(&[consumed(message("m1", "s1", "t"))]);

        let views = registry.live_views();
        assert_eq!(views.keys().collect::<Vec<_>>(), vec!["s1"]);
        assert_eq!(views["s1"], LiveView {
            handed: HashSet::from(["m2".to_string()]),
            open_cards: HashMap::from([("c2".to_string(), "q-2".to_string())]),
            row_account: None,
            running_account: None,
            options: None,
            agent_model: None,
            stranded: HashSet::new(),
            ending: false,
        });
        assert!(registry.contains_live("s1"));
        assert!(!registry.contains_live("s2"));
        assert_eq!(registry.prune(), vec!["s2".to_string()]);
        assert_eq!(registry.session_ids(), vec!["s1".to_string()]);
        // The pruned entry's claim went with it.
        assert!(ClaimLock::try_acquire(&dir.0, "s2").unwrap().is_some());
    }

    /// S-4: a quiescent engine is suspended once it sat idle past the
    /// timeout (a turn, a handed message or an open card resets the clock);
    /// the row then resumes through the plan's `Resume`, never revived.
    /// S-4: a turn that started and finished between two release beats
    /// (the IDE samples once a minute) still restarts the quiet clock — the
    /// engine's own activity clock and a handed message both count.
    #[test]
    fn release_idle_counts_activity_between_beats() {
        let registry = LiveRegistry::default();
        let chat = Arc::new(FakeEngine::default());
        registry.insert("chat", chat.clone(), None);
        let after = std::time::Duration::from_secs(600);
        let t0 = std::time::Instant::now();
        assert!(registry.release_idle(t0, after).is_empty());
        // A whole turn between beats: never seen busy, but it was active.
        *chat.activity.lock().unwrap() = Some(t0 + std::time::Duration::from_secs(300));
        assert!(registry.release_idle(t0 + after, after).is_empty(), "active 300 s ago");
        assert!(registry
            .release_idle(t0 + std::time::Duration::from_secs(899), after)
            .is_empty());
        // A message handed AND consumed between beats restarts it too.
        let t1 = t0 + std::time::Duration::from_secs(890);
        registry.mark_handed("chat", &["m1".to_string()]);
        registry.forget_handed("chat", "m1");
        assert!(registry.release_idle(t1, after).is_empty());
        assert!(registry
            .release_idle(t0 + std::time::Duration::from_secs(900), after)
            .is_empty(), "the handed message reset the clock");
        assert_eq!(registry.release_idle(t1 + after, after), vec!["chat".to_string()]);
        assert_eq!(*chat.killed.lock().unwrap(), Some("suspended"));
    }

    #[test]
    fn release_idle_suspends_quiet_engines_after_the_timeout() {
        let registry = LiveRegistry::default();
        let quiet = Arc::new(FakeEngine::default());
        let busy = Arc::new(FakeEngine::default());
        let carded = Arc::new(FakeEngine::default());
        busy.working.store(true, Ordering::SeqCst);
        carded.cards.lock().unwrap().insert("c1".to_string(), "q-1".to_string());
        registry.insert("quiet", quiet.clone(), None);
        registry.insert("busy", busy.clone(), None);
        registry.insert("carded", carded.clone(), None);
        let t0 = std::time::Instant::now();
        let after = std::time::Duration::from_secs(60);
        assert!(registry.release_idle(t0, after).is_empty());
        assert!(registry.release_idle(t0 + std::time::Duration::from_secs(59), after).is_empty());
        // A handed message restarts the quiet stretch.
        registry.mark_handed("quiet", &["m1".to_string()]);
        assert!(registry.release_idle(t0 + std::time::Duration::from_secs(61), after).is_empty());
        registry.forget_handed("quiet", "m1");
        let t1 = t0 + std::time::Duration::from_secs(62);
        assert!(registry.release_idle(t1, after).is_empty());
        assert_eq!(registry.release_idle(t1 + after, after), vec!["quiet".to_string()]);
        assert_eq!(*quiet.killed.lock().unwrap(), Some("suspended"), "the process stops, the session stays");
        assert!(busy.killed.lock().unwrap().is_none());
        assert!(carded.killed.lock().unwrap().is_none());
        assert_eq!(registry.prune(), vec!["quiet".to_string()]);
        // The idle row's next message resumes it; the released root is held
        // from a revive (its engine ran here).
        let row = session("quiet", "idle", DEV, "2026-10-01T00:00:00Z");
        let views = registry.live_views();
        let held = registry.revive_held();
        assert!(held.contains("quiet"));
        let actions = plan(PickupInput {
            device_id: DEV,
            sessions: std::slice::from_ref(&row),
            messages: &[message("m2", "quiet", "2026-10-02T00:00:00Z")],
            live: &views,
            in_flight: &HashSet::new(),
            revive_held: &held,
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::default(),
        });
        let actions: Vec<&PickupAction> = actions.iter().filter(|action| action.session_id() == "quiet").collect();
        assert!(
            matches!(actions.as_slice(), [PickupAction::Resume { messages, .. }] if messages[0].id == "m2"),
            "{actions:?}"
        );
    }

    /// #FEED-336: an idle-released engine is ENDING until it is done: a
    /// message arriving while it stops is planned to nobody (never handed to
    /// the process on its way out), and once it is done the row resumes a
    /// NEW run carrying it.
    #[test]
    fn a_message_during_an_idle_release_waits_for_the_stop_then_resumes() {
        let registry = LiveRegistry::default();
        let chat = Arc::new(FakeEngine::default());
        chat.lingers.store(true, Ordering::SeqCst);
        registry.insert("chat", chat.clone(), None);
        let t0 = std::time::Instant::now();
        let after = std::time::Duration::from_secs(60);
        assert!(registry.release_idle(t0, after).is_empty());
        assert_eq!(registry.release_idle(t0 + after, after), vec!["chat".to_string()]);
        assert_eq!(*chat.killed.lock().unwrap(), Some("suspended"));
        assert!(!chat.is_done(), "still stopping");
        assert!(registry.is_ending("chat"));
        let row = session("chat", "idle", DEV, "2026-10-01T00:00:00Z");
        let pending = [message("m1", "chat", "2026-10-02T00:00:00Z")];
        let pass = |registry: &LiveRegistry| {
            plan(PickupInput {
                device_id: DEV,
                sessions: std::slice::from_ref(&row),
                messages: &pending,
                live: &registry.live_views(),
                in_flight: &HashSet::new(),
                revive_held: &registry.revive_held(),
                wall_due: &HashSet::new(),
                moves: &[],
                member_inputs: &MemberInputs::default(),
            })
        };
        let stopping = pass(&registry);
        assert!(stopping.is_empty(), "nothing handed to, nothing started beside, a stopping engine: {stopping:?}");
        // A second beat never suspends it again.
        assert!(registry.release_idle(t0 + after * 3, after).is_empty());
        assert_eq!(chat.kills.load(Ordering::SeqCst), 1);
        // Done: the next pass resumes the row with the message.
        chat.done.store(true, Ordering::SeqCst);
        assert!(!registry.is_ending("chat"));
        let resumed = pass(&registry);
        assert!(
            matches!(resumed.as_slice(), [PickupAction::Resume { messages, .. }] if messages[0].id == "m1"),
            "{resumed:?}"
        );
        assert!(chat.delivered_ids().is_empty(), "the old process never saw it");
    }

    /// #FEED-333: a message stranded, handed again and stranded AGAIN on
    /// the same engine retires it (ending, suspended, once); the next pass
    /// after it is done resumes a NEW run with the message. A second look
    /// in the same pass, before the re-delivery, retires nothing; the beat
    /// asks for a pass while such a message waits.
    #[test]
    fn a_message_stranded_twice_retires_the_engine_for_a_new_run() {
        let registry = LiveRegistry::default();
        let stuck = Arc::new(FakeEngine::default());
        stuck.lingers.store(true, Ordering::SeqCst);
        registry.insert("s1", stuck.clone(), None);
        registry.mark_handed("s1", &["m1".to_string()]);
        stuck.unread.lock().unwrap().insert("m1".to_string());
        assert!(registry.holds_unread_idle(), "the beat runs a pass");
        let t0 = std::time::Instant::now();
        let at = |secs: u64| registry.live_views_at(t0 + std::time::Duration::from_secs(secs))["s1"].clone();
        assert!(at(0).stranded.is_empty());
        assert_eq!(at(60).stranded, HashSet::from(["m1".to_string()]));
        // The same pass may look twice: still a re-delivery, no retirement.
        assert_eq!(at(61).stranded, HashSet::from(["m1".to_string()]));
        assert_eq!(stuck.kills.load(Ordering::SeqCst), 0);
        // Re-delivered (revoke + deliver), and again never read.
        registry.forget_handed("s1", "m1");
        registry.mark_handed("s1", &["m1".to_string()]);
        assert!(at(62).stranded.is_empty());
        let retired = at(122);
        assert!(retired.stranded.is_empty() && retired.ending, "{retired:?}");
        assert_eq!(*stuck.killed.lock().unwrap(), Some("suspended"));
        assert!(registry.is_ending("s1"));
        assert!(!registry.holds_unread_idle(), "a stopping engine asks for nothing");
        assert!(at(500).ending);
        assert_eq!(stuck.kills.load(Ordering::SeqCst), 1, "retired once");
        // Done: the row resumes a new run carrying the message.
        stuck.done.store(true, Ordering::SeqCst);
        let row = session("s1", "idle", DEV, "2026-10-01T00:00:00Z");
        let actions = plan(PickupInput {
            device_id: DEV,
            sessions: std::slice::from_ref(&row),
            messages: &[message("m1", "s1", "2026-10-02T00:00:00Z")],
            live: &registry.live_views(),
            in_flight: &HashSet::new(),
            revive_held: &registry.revive_held(),
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::default(),
        });
        assert!(
            matches!(actions.as_slice(), [PickupAction::Resume { messages, .. }] if messages[0].id == "m1"),
            "{actions:?}"
        );
    }

    /// #FEED-336: a stranded handed message is re-delivered as a delivery
    /// (after its revoke), never folded into a reconfigure the same pass
    /// planned: the switch skips what the engine holds handed and lost it.
    #[test]
    fn a_stranded_message_is_redelivered_not_carried_by_a_reconfigure() {
        let launched = session("s1", "idle", DEV, "t");
        let row = SessionRow { effort: Some("high".to_string()), ..launched.clone() };
        let options = Some(LaunchedOptions::of(&launched, Some(Vec::new())));
        let m1 = message("m1", "s1", "t1");
        let stranded = LiveView {
            options: options.clone(),
            stranded: HashSet::from(["m1".to_string()]),
            ..handed(&["m1"])
        };
        let actions = Pass::new(vec![row.clone()], vec![m1.clone()]).live("s1", stranded).run();
        assert_eq!(
            actions,
            vec![
                PickupAction::Revoke { session_id: "s1".to_string(), message_id: "m1".to_string() },
                PickupAction::Deliver { session_id: "s1".to_string(), messages: vec![m1.clone()] },
            ]
        );
        // A fresh message still carries the reconfigure.
        let fresh = Pass::new(vec![row], vec![m1]).live("s1", LiveView { options, ..LiveView::default() }).run();
        assert!(matches!(fresh.as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()), "{fresh:?}");
    }

    // ---- launch_queued / deliver_messages over the wire ----

    const CLAIM_OK: &str = r#"{"result":{"data":{"txid":"1"}}}"#;
    const BRIEF_OK: &str = r#"{"result":{"data":{"brief":"Review the login page.","teamPrompt":null,"agentInstructions":null,"parentBranch":null}}}"#;
    const REPLY_OK: &str = r#"{"result":{"data":{"messageId":"m-reply","txid":"2"}}}"#;

    /// What the fake host's spawn saw.
    #[derive(Debug, Clone, PartialEq)]
    struct Spawned {
        session_id: String,
        prompt: Option<String>,
        seed_message_id: Option<String>,
        /// #EXP-2085: the relaunch note the spawn carried.
        start_note: Option<String>,
    }

    struct Host {
        deps: PickupDeps,
        engine: Arc<FakeEngine>,
        spawned: Arc<Mutex<Vec<Spawned>>>,
        /// EXP-1334: the launch options each spawn ran with.
        launched: Arc<Mutex<Vec<crate::LaunchOptions>>>,
        /// #FEED-237: the delivery acks (session id, ids), in order.
        acks: Arc<Mutex<Vec<(String, Vec<String>)>>>,
        /// Claims key roots and replies seal through the process-global
        /// seal service: serialised with the tests that install one, so a
        /// host never keys its roots in another test's fake. Last = dropped last.
        /// #EDE-97: these tests are about the pickup's flow, not sealing:
        /// their device replies go as into a clear tree.
        _plain: crate::sealing::test_support::PlainGuard,
        _serial: crate::sealing::test_support::Serial,
    }

    fn host(base: &str, data_dir: &Path, tweak: impl FnOnce(&mut crate::CodingDeps)) -> Host {
        let serial = crate::sealing::test_support::serial();
        let mut coding = make_deps(
            base,
            data_dir,
            Arc::new(FakeWorktrees { worktree: data_dir.join("unused"), seen: Default::default() }),
        );
        // No claude transcripts anywhere: a resume re-seeds.
        coding.claude_projects_root = Some(data_dir.join("empty-projects"));
        tweak(&mut coding);
        let options = crate::LaunchOptions::defaults_for(&coding.settings, CodingAgent::Claude);
        let engine = Arc::new(FakeEngine::default());
        let spawned = Arc::new(Mutex::new(Vec::new()));
        let (launch_engine, launch_seen) = (Arc::clone(&engine), Arc::clone(&spawned));
        let launched = Arc::new(Mutex::new(Vec::new()));
        let launched_seen = Arc::clone(&launched);
        let launch: LaunchFn = Arc::new(move |prepared: crate::PreparedLaunch| {
            launched_seen.lock().unwrap().push(prepared.acp.options.clone());
            launch_seen.lock().unwrap().push(Spawned {
                session_id: prepared.session_id.clone(),
                prompt: prepared.acp.prompt.clone(),
                seed_message_id: prepared.seed_message_id.clone(),
                start_note: prepared.start_note.clone(),
            });
            Ok(Arc::clone(&launch_engine) as Arc<dyn LiveEngine>)
        });
        let live = Arc::new(LiveRegistry::default());
        let acks = Arc::new(Mutex::new(Vec::new()));
        let acks_seen = Arc::clone(&acks);
        live.set_delivered_sink(Some(Arc::new(move |session_id: &str, ids: Vec<String>| {
            acks_seen.lock().unwrap().push((session_id.to_string(), ids));
        })));
        Host {
            deps: PickupDeps {
                coding: Arc::new(coding),
                device_id: DEV.to_string(),
                device_label: "testbox".to_string(),
                options,
                live,
                launch,
                issue_identifiers: Arc::new(|_root: &str| Vec::new()),
            },
            engine,
            spawned,
            launched,
            acks,
            _plain: crate::sealing::test_support::allow_plain(),
            _serial: serial,
        }
    }

    fn procedures(requests: &Mutex<Vec<String>>) -> Vec<String> {
        requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| {
                let path = request.split_whitespace().nth(1).unwrap_or_default();
                let path = path.split('?').next().unwrap_or_default();
                path.trim_start_matches("/api/trpc/").to_string()
            })
            .collect()
    }

    /// #EXP-2119 (session-brief.json AWAITS): a group chat's brief says
    /// nothing: no first prompt at the claim, on a revive or on a wake; the
    /// pending message is the first turn. Without the field (an older
    /// server) the `empty` text is sent as before.
    #[test]
    fn a_brief_that_awaits_its_message_launches_without_a_prompt() {
        let brief = |awaits: &str| {
            format!(r#"{{"result":{{"data":{{"brief":"Wait for the next message.","teamPrompt":null,"agentInstructions":null,"parentBranch":null{awaits}}}}}}}"#)
        };
        for (field, prompt) in [(r#","awaitsMessage":true"#, None), ("", Some("Wait for the next message.".to_string()))] {
            let dir = temp_dir("pickup-awaits");
            let (base, _requests) = canned_server_recording(vec![
                (200, CLAIM_OK.to_string()),
                (200, brief(field)),
                (200, RESOLVE_NONE.to_string()),
                (200, SKILLS_NONE.to_string()),
            ]);
            let host = host(&base, &dir.0, |_| {});
            launch_queued(&session("sess-1", "queued", DEV, "2026-10-01T00:00:00Z"), &host.deps).unwrap();
            assert_eq!(host.spawned.lock().unwrap().iter().map(|s| s.prompt.clone()).collect::<Vec<_>>(), [prompt], "{field}");
        }
        // A wake with no conversation left: the message alone is the turn.
        let dir = temp_dir("pickup-awaits-wake");
        let (base, _requests) = canned_server_recording(vec![
            (200, brief(r#","awaitsMessage":true"#)),
            (200, RESOLVE_NONE.to_string()),
            (200, SKILLS_NONE.to_string()),
            (200, r#"{"result":{"data":{"txid":"1"}}}"#.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let row = session("sess-1", "idle", DEV, "2026-10-01T00:00:00Z");
        resume_session(&row, &[message("m1", "sess-1", "2026-10-01T00:00:01Z")], &host.deps).unwrap();
        assert_eq!(host.spawned.lock().unwrap()[0].prompt.as_deref(), Some("body of m1"));
    }

    #[test]
    fn a_queued_repo_less_row_is_claimed_briefed_prepared_and_registered() {
        let dir = temp_dir("pickup-launch");
        let (base, requests) = canned_server_recording(vec![
            (200, CLAIM_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let row = session("sess-1", "queued", DEV, "2026-10-01T00:00:00Z");

        let outcome = launch_queued(&row, &host.deps).unwrap();
        assert!(matches!(outcome, LaunchQueued::Launched { ref session_id } if session_id == "sess-1"));
        assert_eq!(
            procedures(&requests),
            vec!["sessions.claim", "sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch"]
        );
        let claim = requests.lock().unwrap()[0].clone();
        // EXP-1252: the claim names this device (one writer).
        assert!(claim.ends_with(r#"{"sessionId":"sess-1","deviceId":"dev-1"}"#), "{claim}");
        assert_eq!(
            *host.spawned.lock().unwrap(),
            vec![Spawned {
                session_id: "sess-1".to_string(),
                prompt: Some("Review the login page.".to_string()),
                seed_message_id: None,
                start_note: None,
            }]
        );
        assert!(host.deps.live.contains_live("sess-1"));
        // The registry entry holds the claim.
        assert!(ClaimLock::try_acquire(&host.deps.coding.data_dir, "sess-1").unwrap().is_none());
        // A second pass skips it without a request.
        let again = launch_queued(&row, &host.deps).unwrap();
        assert!(matches!(again, LaunchQueued::Skipped { reason: "already live" }));
        assert_eq!(requests.lock().unwrap().len(), 4);
    }

    /// #FEED-321: a host draining for an update claims nothing: the claim
    /// would read as a start in flight and hold the drain itself.
    #[test]
    fn a_draining_host_claims_nothing() {
        let dir = temp_dir("pickup-drain");
        let (base, requests) = canned_server_recording(vec![]);
        let host = host(&base, &dir.0, |_| {});
        let row = session("sess-1", "queued", DEV, "t");
        assert!(hold_turns(true));
        let outcome = launch_queued(&row, &host.deps).unwrap();
        hold_turns(false);
        assert!(matches!(outcome, LaunchQueued::Skipped { reason: SKIPPED_DRAINING }));
        assert!(requests.lock().unwrap().is_empty(), "no claim");
        assert!(!host.deps.live.is_unsettled("sess-1"));
        // The claim lock is free again for the next pass.
        assert!(ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().is_some());
    }

    /// #FEED-321: an attempt counts as starting for a bounded while only.
    #[test]
    fn a_start_in_flight_counts_until_the_bound() {
        let now = std::time::Instant::now();
        assert!(!starts_in_flight([], now));
        assert!(starts_in_flight([now], now));
        assert!(starts_in_flight([now - (START_HOLD_MAX - std::time::Duration::from_secs(1))], now));
        assert!(!starts_in_flight([now - START_HOLD_MAX], now), "a hung start holds no restart");
        assert!(starts_in_flight([now - START_HOLD_MAX * 2, now], now), "a fresh one beside it does");
    }

    #[test]
    fn a_row_another_process_or_device_holds_is_skipped_without_a_request() {
        let dir = temp_dir("pickup-skip");
        let (base, requests) = canned_server_recording(vec![]);
        let host = host(&base, &dir.0, |_| {});
        let _held = ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().unwrap();
        let row = session("sess-1", "queued", DEV, "t");
        assert!(matches!(
            launch_queued(&row, &host.deps).unwrap(),
            LaunchQueued::Skipped { reason: "claimed by another process" }
        ));
        let elsewhere = session("sess-2", "queued", "dev-2", "t");
        assert!(matches!(
            launch_queued(&elsewhere, &host.deps).unwrap(),
            LaunchQueued::Skipped { reason: "another device" }
        ));
        let running = session("sess-3", "running", DEV, "t");
        assert!(matches!(
            launch_queued(&running, &host.deps).unwrap(),
            LaunchQueued::Skipped { reason: "not queued" }
        ));
        assert!(requests.lock().unwrap().is_empty());
    }

    /// The host retries a contended wake on its timer (the holder may be the
    /// process this one replaced, its claim stale seconds later), so it must
    /// hear contention apart from "nothing pending" and from a refusal.
    #[test]
    fn a_wake_another_process_holds_is_contended_not_refused() {
        let dir = temp_dir("pickup-wake-contended");
        let (base, requests) = canned_server_recording(vec![]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let held = ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().unwrap();
        let row = session("sess-1", "idle", DEV, "t");
        let rows = vec![message("m1", "sess-1", "t")];
        assert_eq!(resume_session(&row, &rows, &host.deps), Err(WakeError::Contended));
        assert_eq!(deliver_messages("sess-1", &rows, &host.deps), Err(WakeError::Contended));
        // No request, no spawn, no reply: nothing was refused.
        assert!(requests.lock().unwrap().is_empty());
        assert!(host.spawned.lock().unwrap().is_empty());
        assert!(!host.deps.live.refused_before("sess-1", &rows.iter().collect::<Vec<_>>()));
        // Nothing pending is still an EMPTY delivery, not contention.
        drop(held);
        assert_eq!(deliver_messages("sess-1", &[], &host.deps), Ok(Vec::new()));
    }

    /// #FEED-336 (the 23cf0f7e / ab3ea1a8 logs): a delivery planned before
    /// the idle release suspended the engine reaches it while it stops: it
    /// is refused (`Stopping`, the host retries), nothing is handed to the
    /// old process nor acked; once that is done the same message wakes a
    /// NEW run as its seed, and nothing is lost.
    #[test]
    fn a_delivery_racing_an_idle_release_resumes_a_new_run() {
        let dir = temp_dir("pickup-release-race");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()),
            (200, SKILLS_NONE.to_string()),
            (200, r#"{"result":{"data":{"txid":"1"}}}"#.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let old = Arc::new(FakeEngine::default());
        old.lingers.store(true, Ordering::SeqCst);
        host.deps.live.insert("sess-1", old.clone(), None);
        let now = std::time::Instant::now();
        assert_eq!(host.deps.live.release_idle(now, std::time::Duration::ZERO), vec!["sess-1".to_string()]);
        let row = session("sess-1", "idle", DEV, "t");
        let rows = vec![message("m1", "sess-1", "t1")];
        // Still stopping: a Deliver and a Resume alike are refused.
        assert_eq!(deliver_messages("sess-1", &rows, &host.deps), Err(WakeError::Stopping));
        assert_eq!(resume_session(&row, &rows, &host.deps), Err(WakeError::Stopping));
        assert!(old.delivered_ids().is_empty(), "never handed to the stopping process");
        assert!(host.acks.lock().unwrap().is_empty(), "nor acked received");
        assert!(host.spawned.lock().unwrap().is_empty());
        assert!(requests.lock().unwrap().is_empty());
        assert!(!host.deps.live.refused_before("sess-1", &rows.iter().collect::<Vec<_>>()), "no refusal backoff");
        // Done: the message seeds a new run.
        old.done.store(true, Ordering::SeqCst);
        assert_eq!(resume_session(&row, &rows, &host.deps), Ok(vec!["m1".to_string()]));
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m1"));
        assert!(old.delivered_ids().is_empty());
        let live = host.deps.live.get("sess-1").expect("the new run is registered");
        assert_eq!(Arc::as_ptr(&live) as *const (), Arc::as_ptr(&host.engine) as *const ());
        assert!(!host.deps.live.is_ending("sess-1"));
        assert_eq!(host.deps.live.handed("sess-1"), HashSet::from(["m1".to_string()]));
    }

    /// #EXP-1492: after a self-update the app being replaced still held the
    /// claims of the agents it had just revived; the new process found them
    /// contended, SETTLED them as "another process runs it", and never
    /// revived or continued them once that process exited — an interrupted
    /// run read busy with no process until the watchdog put it on a person.
    /// A contended revive/continuation is held briefly and tried again; only
    /// a claim held past MAX_CONTENDED_ATTEMPTS leaves it to its holder.
    #[test]
    fn a_revive_or_continuation_another_process_holds_is_retried_not_settled() {
        let dir = temp_dir("pickup-revive-contended");
        let (base, requests) = canned_server_recording(vec![]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "t1"));
        let held_agent = ClaimLock::try_acquire(&dir.0, "a1").unwrap().unwrap();
        let held_chat = ClaimLock::try_acquire(&dir.0, "t1").unwrap().unwrap();
        let root = agent("a1", SESSION_STATUS_IDLE);
        let chat = interrupted(session("t1", SESSION_STATUS_RUNNING, DEV, "t"), "restarted", Some(true));
        assert!(chat.continue_interruption().is_some());

        assert_eq!(revive_session(&root, &host.deps), Err(WakeError::Contended));
        assert_eq!(continue_interrupted(&chat, &host.deps), Err(WakeError::Contended));
        // Held for a moment, not for good: no attempt counted, nothing settled.
        let held = host.deps.live.revive_held();
        assert!(held.contains("a1") && held.contains("t1"));
        for id in ["a1", "t1"] {
            let state = *locked(&host.deps.live.revives).get(id).unwrap();
            assert!(!state.settled, "{id} settled on a contended claim");
            assert_eq!(state.attempts, 0);
            locked(&host.deps.live.revives).get_mut(id).unwrap().not_before = std::time::Instant::now();
        }
        // Past the hold the plan offers both again.
        assert!(host.deps.live.revive_held().is_empty());
        let mut pass = Pass::new(vec![root.clone(), chat.clone()], Vec::new());
        pass.revive_held = host.deps.live.revive_held();
        let planned: Vec<String> = pass.run().into_iter().map(|action| action.session_id().to_string()).collect();
        assert_eq!(planned, vec!["a1", "t1"]);
        assert!(requests.lock().unwrap().is_empty());
        assert!(host.spawned.lock().unwrap().is_empty());

        // A holder that keeps the claim past the retries runs the session.
        for _ in 1..MAX_CONTENDED_ATTEMPTS - 1 {
            assert_eq!(revive_session(&root, &host.deps), Err(WakeError::Contended));
        }
        assert_eq!(revive_session(&root, &host.deps), Ok(()));
        assert!(locked(&host.deps.live.revives).get("a1").unwrap().settled);
        drop((held_agent, held_chat));
    }

    #[test]
    fn a_refused_claim_skips_the_row_and_frees_the_lock() {
        let dir = temp_dir("pickup-claim-refused");
        let (base, requests) = canned_server_recording(vec![(
            409,
            r#"{"error":{"message":"Session already claimed","code":-32009,"data":{"code":"CONFLICT","httpStatus":409}}}"#
                .to_string(),
        )]);
        let host = host(&base, &dir.0, |_| {});
        let row = session("sess-1", "queued", DEV, "t");
        assert!(matches!(
            launch_queued(&row, &host.deps).unwrap(),
            LaunchQueued::Skipped { reason: "claim refused" }
        ));
        assert_eq!(procedures(&requests), vec!["sessions.claim"]);
        assert!(host.spawned.lock().unwrap().is_empty());
        assert!(ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().is_some());
    }

    /// EXP-1374 (FEED-135): a failed start posts "Could not start: …" as
    /// the session's reply, consumes the messages it tried and idles the
    /// row (never ends it), so the next message launches it again.
    #[test]
    fn a_failed_start_replies_consumes_the_tried_messages_and_idles() {
        // A key holder another test installs would seal the reply.
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-failed-start");
        let (base, requests) = canned_server_recording(vec![
            (200, REPLY_OK.to_string()),
            (200, CONSUME_OK.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        fail_start(
            "sess-1",
            "git worktree add: fatal: invalid reference: origin/exp/session-c0",
            &["m1".to_string(), "m2".to_string()],
            &host.deps,
        );
        assert_eq!(
            procedures(&requests),
            vec!["sessions.reply", "sessions.consume", "sessions.report"]
        );
        let requests = requests.lock().unwrap();
        assert!(
            requests[0].contains("Could not start: its base branch `exp/session-c0` is not on origin."),
            "{}",
            requests[0]
        );
        assert!(requests[1].contains(r#""messageIds":["m1","m2"]"#), "{}", requests[1]);
        assert!(requests[2].contains(r#""status":"idle""#), "{}", requests[2]);
        assert!(!requests[2].contains("ended"), "{}", requests[2]);
        // EXP-1536: shown as failed, never idle.
        assert!(requests[2].contains(r#""kind":"start_failed""#), "{}", requests[2]);
        drop(requests);
        // The consumed ids are the pickup's own now: never handed again.
        let pending = vec![message("m1", "sess-1", "t"), message("m3", "sess-1", "t")];
        let mut refs: Vec<&MessageRow> = pending.iter().collect();
        host.deps.live.take_owed(&mut refs, &[]);
        assert_eq!(refs.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["m3"]);
    }

    /// #FEED-297 regression: a failed start in a keyed tree reached the
    /// Assistant that started it (another tree) as "A private chat
    /// replied." four times, never the reason: the device's reply carried
    /// no copy for the listening tree. It now seals one per keyed tree.
    #[test]
    fn a_device_reply_in_a_keyed_tree_carries_a_copy_for_every_listening_tree() {
        let _serial = crate::sealing::test_support::serial();
        let fake = crate::sealing::test_support::install_fake();
        fake.keyring.note_sessions(&[SessionRow {
            id: "fs-child".into(),
            root_id: Some("fs-child".into()),
            ..Default::default()
        }]);
        let assistant = crate::sealing::generate_tree_key();
        fake.keyring.insert_secret("fs-assistant", 3, assistant.secret);
        let listeners = format!(
            r#"{{"result":{{"data":[{{"rootId":"fs-assistant","epoch":3,"publicKey":"{}"}},{{"rootId":"fs-keyless"}}]}}}}"#,
            crate::sealing::b64url_encode(&assistant.public)
        );
        let (base, requests) = canned_server_recording(vec![(200, listeners), (200, REPLY_OK.to_string())]);
        let trpc = api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
        let reason = start_failure("claude did not start: it answered nothing for 90s at startup, 3 times in a row");
        let replied = device_reply(&trpc, "fs-child", &reason);
        let requests = requests.lock().unwrap().clone();
        let sent: serde_json::Value = serde_json::from_str(requests[1].split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap_or_default();
        let copies = sent["listenerCopies"].as_array().cloned().unwrap_or_default();
        let opened = copies
            .first()
            .and_then(|copy| crate::sealing::open_body("fs-assistant", copy["body"].as_str()?).text);
        let own = sent["body"].as_str().unwrap_or_default().to_string();
        crate::sealing::uninstall();
        assert_eq!(replied.as_deref(), Ok("m-reply"));
        assert_eq!(procedures(&Mutex::new(requests)), vec!["sessions.listeners", "sessions.reply"]);
        assert!(own.starts_with("exp-sealed:v1:"), "never in clear: {own}");
        assert_eq!(copies.len(), 1, "the keyless tree gets the neutral line: {copies:?}");
        assert_eq!(copies[0]["rootId"], "fs-assistant");
        assert_eq!(opened.as_deref(), Some(reason.as_str()));
    }

    /// #FEED-306: a start the device's memory pressure failed reaches the
    /// session (and its parent) naming the slice, its use and the scope
    /// holding the most, never a generic error.
    #[test]
    fn a_start_failed_under_memory_pressure_says_so() {
        let reason = "Device is under memory pressure (expbg.slice 16.4 GB of 16.0 GB; run-exp-52fdfc7f.scope holds 12.6 GB): claude did not start, it answered nothing at startup, 2 times in a row";
        assert_eq!(start_failure(reason), format!("Could not start: {reason}"));
    }

    /// #EXP-1411: a base branch origin does not have reads as what to do,
    /// never as git's raw error; any other error is passed on as it is.
    #[test]
    fn a_missing_base_branch_reads_as_what_to_do() {
        let friendly = "Could not start: its base branch `exp/session-c0` is not on origin. Push `exp/session-c0`, then send this session a message.";
        for error in [
            "git worktree add -b exp/x from origin/exp/session-c0: fatal: invalid reference: origin/exp/session-c0",
            "git: git worktree add: fatal: invalid reference: origin/exp/session-c0\nmore",
        ] {
            assert_eq!(start_failure(error), friendly);
        }
        assert_eq!(start_failure("git worktree add: disk full"), "Could not start: git worktree add: disk full");
        // Nothing named after the prefix: nothing to tell.
        let bare = "fatal: invalid reference: origin/";
        assert_eq!(start_failure(bare), format!("Could not start: {bare}"));
        assert_eq!(start_failure("fatal: invalid reference: main"), "Could not start: fatal: invalid reference: main");
    }

    /// EXP-1536 (FEED-168): the failed start's report = idle, not busy, the
    /// device named, and the handled `start_failed` flag (no wall said, no
    /// push), so the row reads `Couldn't start` under Needs you.
    #[test]
    fn a_failed_start_reports_start_failed_never_plain_idle() {
        let report = start_failed_report(Some(DEV), "2026-11-01T10:00:00.000Z");
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            serde_json::json!({
                "deviceId": DEV,
                "status": "idle",
                "busy": false,
                "blocked": {
                    "kind": "start_failed",
                    "agent": "",
                    "window": "",
                    "resetsAt": null,
                    "since": "2026-11-01T10:00:00.000Z",
                    "handled": true,
                },
            })
        );
    }

    /// EXP-1542: a start the runner restarted before it began
    /// ([`settle_unstarted_on`]) replies [`UNSTARTED_REPLY`] and reports
    /// `start_failed` stamped with this device, never plain idle.
    #[test]
    fn an_unstarted_session_reports_start_failed_never_plain_idle() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let (base, requests) =
            canned_server_recording(vec![(200, REPLY_OK.to_string()), (200, REPORT_OK.to_string())]);
        let dir = temp_dir("pickup-unstarted");
        let host = host(&base, &dir.0, |_| {});
        settle_unstarted_on(&host.deps.coding.trpc, "sess-1", Some(DEV));
        assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report"]);
        let requests = requests.lock().unwrap();
        assert!(requests[0].contains("the runner restarted before it began"), "{}", requests[0]);
        assert!(requests[1].contains(r#""status":"idle""#), "{}", requests[1]);
        assert!(requests[1].contains(r#""kind":"start_failed""#), "{}", requests[1]);
        assert!(requests[1].contains(r#""handled":true"#), "{}", requests[1]);
        assert!(requests[1].contains(&format!(r#""deviceId":"{DEV}""#)), "{}", requests[1]);
    }

    /// #FEED-183: a resume the launcher failed ("install git credentials:
    /// create: File exists") is replied and reported idle AND failed
    /// (`start_failed`, handled), never plain idle.
    #[test]
    fn a_failed_resume_replies_and_reports_start_failed() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-failed-wake");
        let (base, requests) =
            canned_server_recording(vec![(200, REPLY_OK.to_string()), (200, REPORT_OK.to_string())]);
        let host = host(&base, &dir.0, |_| {});
        fail_wake(
            "sess-1",
            "Couldn't resume this session: git: install git credentials: create: File exists (os error 17)",
            &host.deps,
        );
        assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report"]);
        let requests = requests.lock().unwrap();
        assert!(requests[0].contains("Couldn't resume this session: git: install git credentials"), "{}", requests[0]);
        assert!(requests[1].contains(r#""status":"idle""#), "{}", requests[1]);
        assert!(requests[1].contains(r#""kind":"start_failed""#), "{}", requests[1]);
        assert!(requests[1].contains(r#""handled":true"#), "{}", requests[1]);
        assert!(!requests[1].contains("ended"), "{}", requests[1]);
    }

    /// #FEED-183: a server that rejects the `start_failed` kind (before
    /// #EXP-1536 A lands) still gets the row idled, never left running.
    #[test]
    fn a_failed_resume_falls_back_to_plain_idle_when_the_flag_is_rejected() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-failed-wake-fallback");
        let (base, requests) = canned_server_recording(vec![
            (200, REPLY_OK.to_string()),
            (
                400,
                r#"{"error":{"message":"invalid kind","code":-32600,"data":{"code":"BAD_REQUEST","httpStatus":400}}}"#
                    .to_string(),
            ),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        fail_wake("sess-1", "Couldn't resume this session: boom", &host.deps);
        assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report", "sessions.report"]);
        let requests = requests.lock().unwrap();
        assert!(requests[2].contains(r#""status":"idle""#), "{}", requests[2]);
        assert!(!requests[2].contains("start_failed"), "{}", requests[2]);
    }

    /// #FEED-183 (review): a switch whose resume fails to spawn is replied
    /// ONCE and flagged `start_failed` (`spawn` → [`fail_wake`]); the error
    /// it returns is only logged by its callers ([`execute`] here), never
    /// replied again, and the same messages are not explained twice.
    #[test]
    fn a_failed_switch_resume_replies_once() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-switch-fails");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let mut host = host(&base, &dir.0, |_| {});
        host.deps.launch = Arc::new(|_prepared: crate::PreparedLaunch| Err("engine refused to start".to_string()));
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let launched = SessionRow { effort: Some("low".to_string()), ..session("sess-1", "idle", DEV, "t") };
        let old = Arc::new(FakeEngine::default());
        host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
        host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
        let row = SessionRow { effort: Some("high".to_string()), ..launched.clone() };
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        let action = PickupAction::Switch { session: row, account: String::new(), messages: pending.clone() };
        let err = execute(&action, &host.deps).unwrap_err();
        assert!(err.contains("engine refused to start"), "{err}");
        assert_eq!(
            procedures(&requests),
            vec!["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.reply", "sessions.report"]
        );
        let requests = requests.lock().unwrap();
        assert!(requests[4].contains(r#""kind":"start_failed""#), "{}", requests[4]);
        let pending: Vec<&MessageRow> = pending.iter().collect();
        assert!(host.deps.live.refused_before("sess-1", &pending), "explained once");
    }

    /// #FEED-183 (review): a report that may have LANDED (a 5xx, the
    /// network gone, a timeout) is never followed by a plain idle, which
    /// would clear the `start_failed` flag it set; only a 400 rejection of
    /// the kind falls back.
    #[test]
    fn a_failed_resume_never_idles_over_a_report_that_may_have_landed() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-failed-wake-landed");
        // A 5xx.
        let (base, requests) = canned_server_recording(vec![
            (200, REPLY_OK.to_string()),
            (502, "bad gateway".to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let first = host(&base, &dir.0, |_| {});
        fail_wake("sess-1", "Couldn't resume this session: boom", &first.deps);
        assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report"]);
        // The network gone after the reply (nothing listens any more).
        let (base, requests) = canned_server_recording(vec![(200, REPLY_OK.to_string())]);
        let gone = host(&base, &dir.0, |_| {});
        fail_wake("sess-1", "Couldn't resume this session: boom", &gone.deps);
        assert_eq!(procedures(&requests), vec!["sessions.reply"]);
        assert!(!start_failed_rejected(&ApiError::Transport { message: "timed out".to_string(), offline: false }));
        assert!(!start_failed_rejected(&ApiError::Http { status: 500, message: String::new() }));
        assert!(start_failed_rejected(&ApiError::Http { status: 400, message: String::new() }));
    }

    #[test]
    fn a_disabled_launch_replies_the_reason_and_ends_the_chat() {
        // Serialised with the tests that install a seal service, so the reply stays plain.
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-disabled");
        let (base, requests) = canned_server_recording(vec![
            (200, CLAIM_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |coding| coding.acp_available = false);
        let row = session("sess-1", "queued", DEV, "t");

        let LaunchQueued::Disabled { reason } = launch_queued(&row, &host.deps).unwrap() else {
            panic!("expected a refusal");
        };
        assert!(reason.contains("cannot run a session"), "{reason}");
        assert_eq!(
            procedures(&requests),
            vec!["sessions.claim", "sessions.brief", "sessions.reply", "sessions.report"]
        );
        let requests = requests.lock().unwrap();
        assert!(requests[2].contains(&reason), "{}", requests[2]);
        assert!(requests[3].ends_with(r#"{"sessionId":"sess-1","status":"ended","midTurn":false}"#), "{}", requests[3]);
        drop(requests);
        assert!(host.spawned.lock().unwrap().is_empty());
        assert!(!host.deps.live.contains_live("sess-1"));
    }

    #[test]
    fn a_disabled_agent_launch_idles_the_agent() {
        let dir = temp_dir("pickup-disabled-agent");
        let (base, requests) = canned_server_recording(vec![
            (200, CLAIM_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |coding| coding.acp_available = false);
        let row = agent("agent-1", "queued");
        assert!(matches!(launch_queued(&row, &host.deps).unwrap(), LaunchQueued::Disabled { .. }));
        let requests = requests.lock().unwrap();
        assert!(requests[3].ends_with(r#"{"sessionId":"agent-1","status":"idle","busy":false,"deviceId":"dev-1"}"#), "{}", requests[3]);
    }

    #[test]
    fn messages_to_a_live_session_are_handed_once_oldest_first() {
        let dir = temp_dir("pickup-deliver");
        let host = host(&canned_server(vec![]), &dir.0, |_| {});
        host.deps.live.insert("s1", host.engine.clone(), None);
        let rows = vec![
            message("m2", "s1", "2026-10-02T00:00:02Z"),
            message("m1", "s1", "2026-10-02T00:00:01Z"),
            consumed(message("m0", "s1", "2026-10-02T00:00:00Z")),
            message("x1", "s9", "2026-10-02T00:00:00Z"),
        ];
        assert_eq!(deliver_messages("s1", &rows, &host.deps).unwrap(), vec!["m1", "m2"]);
        assert_eq!(
            *host.engine.delivered.lock().unwrap(),
            vec![
                ("m1".to_string(), "body of m1".to_string()),
                ("m2".to_string(), "body of m2".to_string()),
            ]
        );
        assert!(deliver_messages("s1", &rows, &host.deps).unwrap().is_empty());
        assert_eq!(host.engine.delivered_ids(), vec!["m1", "m2"]);
        assert_eq!(host.deps.live.live_views()["s1"].handed.len(), 2);
    }

    /// EXP-1896: only a person's row is handed as the person's. A child's
    /// report and a system wake are turns too, but they answer no Esc.
    #[test]
    fn only_a_persons_row_is_handed_as_the_persons() {
        let dir = temp_dir("pickup-deliver-author");
        let host = host(&canned_server(vec![]), &dir.0, |_| {});
        host.deps.live.insert("s1", host.engine.clone(), None);
        let wake = MessageRow {
            author_kind: Some("system".to_string()),
            author_session_id: Some("child-1".to_string()),
            ..message("w1", "s1", "2026-10-02T00:00:02Z")
        };
        // #FEED-298: a schedule tick, authored as the member by the server
        // (so every device delivers it), is no person's turn either.
        let tick = MessageRow {
            body: Some("Schedule `0 * * * *` fired.".to_string()),
            card: Some(serde_json::json!({"kind": "event", "event": "trigger_fired", "triggerId": "t1", "name": null})),
            ..message("t1", "s1", "2026-10-02T00:00:05Z")
        };
        let rows = vec![
            report("r1", "s1", "child-1", "done"),
            wake,
            tick,
            message("m1", "s1", "2026-10-02T00:00:09Z"),
        ];
        assert_eq!(deliver_messages("s1", &rows, &host.deps).unwrap(), vec!["w1", "r1", "t1", "m1"]);
        assert_eq!(host.engine.delivered_ids(), vec!["w1", "r1", "t1", "m1"]);
        assert_eq!(*host.engine.wakes.lock().unwrap(), vec!["w1", "r1", "t1"]);
    }

    /// #FEED-237: the pickup acks each person message it RECEIVED once
    /// (`sessions.delivered`): a second pass, a FEED-229 re-delivery of a
    /// stranded one and a non-person input ack nothing more.
    #[test]
    fn received_messages_are_acked_delivered_once() {
        let dir = temp_dir("pickup-delivered-ack");
        let host = host(&canned_server(vec![]), &dir.0, |_| {});
        host.deps.live.insert("s1", host.engine.clone(), None);
        let report = MessageRow {
            author_kind: Some("agent".to_string()),
            author_session_id: Some("child-1".to_string()),
            ..message("r1", "s1", "2026-10-02T00:00:03Z")
        };
        let rows = vec![
            message("m2", "s1", "2026-10-02T00:00:02Z"),
            message("m1", "s1", "2026-10-02T00:00:01Z"),
            consumed(message("m0", "s1", "2026-10-02T00:00:00Z")),
            report,
        ];
        deliver_messages("s1", &rows, &host.deps).unwrap();
        assert_eq!(*host.acks.lock().unwrap(), vec![("s1".to_string(), vec!["m1".to_string(), "m2".to_string()])]);
        // The next pass hands nothing new: no ack.
        deliver_messages("s1", &rows, &host.deps).unwrap();
        // FEED-229: m1 revoked and handed again: received already.
        host.deps.live.forget_handed("s1", "m1");
        assert_eq!(deliver_messages("s1", &rows, &host.deps).unwrap(), vec!["m1"]);
        assert_eq!(host.acks.lock().unwrap().len(), 1, "{:?}", host.acks.lock().unwrap());
        // A new message acks alone.
        let mut more = rows.clone();
        more.push(message("m3", "s1", "2026-10-02T00:00:04Z"));
        deliver_messages("s1", &more, &host.deps).unwrap();
        assert_eq!(host.acks.lock().unwrap()[1], ("s1".to_string(), vec!["m3".to_string()]));
        // Consumed ids leave the bookkeeping.
        host.deps.live.settle_handed(&more.iter().cloned().map(consumed).collect::<Vec<_>>());
        assert!(locked(&host.deps.live.acked).is_empty());
    }

    /// #FEED-237: without a sink the ack is `sessions.delivered` on the wire.
    #[test]
    fn the_delivered_ack_goes_to_the_server() {
        let dir = temp_dir("pickup-delivered-wire");
        let (base, requests) = canned_server_recording(vec![(200, CLAIM_OK.to_string())]);
        let host = host(&base, &dir.0, |_| {});
        host.deps.live.set_delivered_sink(None);
        host.deps.live.insert("s1", host.engine.clone(), None);
        deliver_messages("s1", &[message("m1", "s1", "2026-10-02T00:00:01Z")], &host.deps).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while requests.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(procedures(&requests), vec!["sessions.delivered"]);
        let request = requests.lock().unwrap()[0].clone();
        assert!(request.ends_with(r#"{"sessionId":"s1","messageIds":["m1"]}"#), "{request}");
    }

    fn record(data_dir: &Path, session_id: &str) -> RunRecord {
        let cwd = data_dir.join("scratch").join(session_id);
        std::fs::create_dir_all(&cwd).unwrap();
        RunRecord {
            session_id: session_id.to_string(),
            account_id: "acct".to_string(),
            agent: CodingAgent::Claude,
            kind: RunKind::Thread,
            team_id: "team-1".to_string(),
            issues: vec!["EXP-42".to_string()],
            title: None,
            cwd,
            clone: None,
            repo: None,
            repository_id: None,
            branch: None,
            base_branch: None,
            claude_session_id: None,
            codex_originator: None,
            model: String::new(),
            effort: String::new(),
            transport: Some(crate::launcher::ACP_TRANSPORT.to_string()),
            acp_session_id: None,
            agent_native_session_id: None,
            acp_child_pid: None,
            host_pid: None,
            recorded_at: crate::run_registry::now_secs(),
            extra: Default::default(),
        }
    }

    #[test]
    fn a_message_to_an_engineless_session_resumes_it_from_its_record() {
        let dir = temp_dir("pickup-resume");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let rows = vec![
            message("m2", "sess-1", "2026-10-02T00:00:02Z"),
            message("m1", "sess-1", "2026-10-02T00:00:01Z"),
        ];

        assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["m1", "m2"]);
        assert_eq!(procedures(&requests), vec!["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch"]);
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0].session_id, "sess-1", "the SAME row");
        assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m1"));
        let prompt = spawned[0].prompt.clone().unwrap();
        assert!(prompt.ends_with("body of m1"), "{prompt}");
        // The seed turn IS m1; m2 rides the live engine.
        assert_eq!(host.engine.delivered_ids(), vec!["m2"]);
        assert!(host.deps.live.contains_live("sess-1"));
        assert_eq!(
            host.deps.live.live_views()["sess-1"].handed,
            HashSet::from(["m1".to_string(), "m2".to_string()])
        );
    }

    #[test]
    fn a_done_engine_is_replaced_by_a_resume() {
        let dir = temp_dir("pickup-resume-done");
        let base = canned_server(vec![(200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let exited = Arc::new(FakeEngine::default());
        exited.done.store(true, Ordering::SeqCst);
        host.deps.live.insert("sess-1", exited.clone(), None);
        let rows = vec![message("m1", "sess-1", "t")];
        assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["m1"]);
        assert!(exited.delivered_ids().is_empty());
        assert_eq!(host.spawned.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_known_row_with_no_record_starts_afresh_and_delivers_after_the_brief() {
        let dir = temp_dir("pickup-resume-fresh");
        let base = canned_server(vec![(200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
        let host = host(&base, &dir.0, |_| {});
        let row = session("sess-1", "idle", DEV, "t");
        let rows = vec![message("m1", "sess-1", "t")];
        assert!(deliver_messages("sess-1", &rows, &host.deps).is_err(), "no row, no record");
        assert_eq!(resume_session(&row, &rows, &host.deps).unwrap(), vec!["m1"]);
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned[0].prompt.as_deref(), Some("Review the login page."));
        assert_eq!(spawned[0].seed_message_id, None);
        assert_eq!(host.engine.delivered_ids(), vec!["m1"]);
    }

    // ---- #EXP-1383: `/new` on an agent's conversation restarts the engine ----

    fn new_command(id: &str, session_id: &str, created_at: &str) -> MessageRow {
        MessageRow { body: Some(" /new ".to_string()), ..message(id, session_id, created_at) }
    }

    /// A live agent root whose row asks for a between-turn restart: its
    /// `/new` alone is no turn a reconfigure could carry (the switch keeps
    /// it pending, so planning one looped on `AlreadyOn`), it is delivered;
    /// a message before it still carries the reconfigure.
    #[test]
    fn an_agent_new_is_delivered_not_planned_as_a_reconfigure() {
        let launched = SessionRow { agent_id: Some("ag-1".to_string()), ..session("sess-1", "idle", DEV, "t") };
        let row = SessionRow { effort: Some("high".to_string()), ..launched.clone() };
        let view = LiveView { options: Some(LaunchedOptions::of(&launched, Some(Vec::new()))), ..LiveView::default() };
        let alone = Pass::new(vec![row.clone()], vec![new_command("n1", "sess-1", "t1")]).live("sess-1", view.clone()).run();
        assert!(matches!(alone.as_slice(), [PickupAction::Deliver { .. }]), "{alone:?}");
        let behind = Pass::new(vec![row], vec![message("m1", "sess-1", "t1"), new_command("n1", "sess-1", "t2")])
            .live("sess-1", view)
            .run();
        assert!(matches!(behind.as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()), "{behind:?}");
    }

    /// An agent root's run record (kind `agent`) with an old conversation
    /// on it, and its team's agent key already minted.
    fn agent_record(host: &Host, dir: &Path, session_id: &str) {
        let mut record = record(dir, session_id);
        record.kind = RunKind::Agent;
        record.acp_session_id = Some("acp-old".to_string());
        record.agent_native_session_id = Some("claude-old".to_string());
        record.claude_session_id = Some("claude-old".to_string());
        crate::run_registry::record(dir, record);
        host.deps
            .coding
            .token_store
            .set("acct", api::token_store::SecretKind::AgentTeamKey("team-1".to_string()), "expu_team")
            .unwrap();
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn only_a_persons_exact_new_is_the_command() {
        assert!(is_new_conversation(&new_command("n", "s", "t")));
        assert!(!is_new_conversation(&message("m", "s", "t")));
        let longer = MessageRow { body: Some("/new please".to_string()), ..message("m", "s", "t") };
        assert!(!is_new_conversation(&longer));
        let agents = MessageRow { author_kind: Some("agent".to_string()), ..new_command("n", "s", "t") };
        assert!(!is_new_conversation(&agents));
    }

    /// The agent's live, idle engine is SUSPENDED (the row idles, never
    /// ends), the same row launches fresh off the brief just fetched — no
    /// seed turn, no reopen of the old conversation, its ids gone from the
    /// record — the `/new` row is consumed by the pickup (never sent), and
    /// what came after it goes to the NEW engine.
    #[test]
    fn an_agents_new_restarts_its_idle_engine_fresh() {
        let dir = temp_dir("pickup-new-restart");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, CONSUME_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        agent_record(&host, &dir.0, "agent-1");
        let old = Arc::new(FakeEngine::default());
        host.deps.live.insert("agent-1", old.clone(), None);
        let rows = vec![
            new_command("n1", "agent-1", "2026-10-24T10:00:01Z"),
            message("m2", "agent-1", "2026-10-24T10:00:02Z"),
        ];

        assert!(deliver_messages("agent-1", &rows, &host.deps).unwrap().is_empty());
        wait_until("the fresh launch", || !host.spawned.lock().unwrap().is_empty());
        wait_until("the /new consume", || procedures(&requests).len() == 4);
        assert_eq!(*old.killed.lock().unwrap(), Some("suspended"), "the process stops, the session stays");
        assert!(old.delivered_ids().is_empty(), "the old conversation hears nothing");
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(
            spawned,
            vec![Spawned { session_id: "agent-1".to_string(), prompt: None, seed_message_id: None, start_note: None }]
        );
        assert_eq!(
            procedures(&requests),
            vec!["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.consume"]
        );
        assert!(requests.lock().unwrap()[3].ends_with(r#"{"sessionId":"agent-1","messageIds":["n1"]}"#));
        assert!(!requests.lock().unwrap().iter().any(|r| r.contains(r#""status":"ended""#)));
        let record = crate::run_registry::get(&dir.0, "agent-1").unwrap();
        assert_eq!((record.acp_session_id, record.agent_native_session_id, record.claude_session_id), (None, None, None));
        wait_until("the message after /new", || host.engine.delivered_ids() == vec!["m2"]);
        assert!(host.deps.live.contains_live("agent-1"));
        // A later pass hands nothing twice (the /new is being consumed).
        assert!(deliver_messages("agent-1", &rows, &host.deps).unwrap().is_empty());
        assert_eq!(host.engine.delivered_ids(), vec!["m2"]);
    }

    /// The restart waits for the agent to be between turns with nothing
    /// queued: what came BEFORE the `/new` is handed as ever, the `/new` and
    /// what follows it stay pending.
    #[test]
    fn an_agents_new_waits_for_the_turn_and_the_queue() {
        let dir = temp_dir("pickup-new-wait");
        let (base, requests) = canned_server_recording(vec![]);
        let host = host(&base, &dir.0, |_| {});
        agent_record(&host, &dir.0, "agent-1");
        host.engine.working.store(true, Ordering::SeqCst);
        host.deps.live.insert("agent-1", host.engine.clone(), None);
        let rows = vec![
            message("m1", "agent-1", "2026-10-24T10:00:01Z"),
            new_command("n2", "agent-1", "2026-10-24T10:00:02Z"),
            message("m3", "agent-1", "2026-10-24T10:00:03Z"),
        ];
        assert_eq!(deliver_messages("agent-1", &rows, &host.deps).unwrap(), vec!["m1"]);
        // Mid-turn: nothing more.
        assert!(deliver_messages("agent-1", &rows, &host.deps).unwrap().is_empty());
        // Between turns but m1 not consumed yet: still waiting.
        host.engine.working.store(false, Ordering::SeqCst);
        assert!(deliver_messages("agent-1", &rows, &host.deps).unwrap().is_empty());
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(*host.engine.killed.lock().unwrap(), None);
        assert_eq!(host.engine.delivered_ids(), vec!["m1"]);
        assert!(requests.lock().unwrap().is_empty());
    }

    /// A chat (and a child of an agent's tree: a chat run) keeps the
    /// in-process `/new`: the engine gets the line.
    #[test]
    fn a_chats_new_stays_in_process() {
        let dir = temp_dir("pickup-new-chat");
        let host = host(&canned_server(vec![]), &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        host.deps.live.insert("sess-1", host.engine.clone(), None);
        let rows = vec![new_command("n1", "sess-1", "t")];
        assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["n1"]);
        assert_eq!(host.engine.delivered_ids(), vec!["n1"]);
        assert_eq!(*host.engine.killed.lock().unwrap(), None);
    }

    /// A `/new` waking an agent with NO engine here starts it fresh too
    /// (never a native reopen with the line as its prompt).
    #[test]
    fn a_new_waking_an_engineless_agent_starts_it_fresh() {
        let dir = temp_dir("pickup-new-wake");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, CONSUME_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        agent_record(&host, &dir.0, "agent-1");
        let row = agent("agent-1", "idle");
        let rows = vec![new_command("n1", "agent-1", "t")];
        assert_eq!(resume_session(&row, &rows, &host.deps).unwrap(), vec!["n1"]);
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned[0].prompt, None);
        assert_eq!(spawned[0].seed_message_id, None);
        assert!(host.engine.delivered_ids().is_empty());
        wait_until("the /new consume", || procedures(&requests).len() == 4);
        assert_eq!(crate::run_registry::get(&dir.0, "agent-1").unwrap().acp_session_id, None);
    }

    /// A switch hands an agent nothing from its `/new` on: the restart is
    /// the next pass's.
    #[test]
    fn a_switch_leaves_an_agents_new_pending() {
        let dir = temp_dir("pickup-new-switch");
        let host = host(&canned_server(vec![]), &dir.0, |_| {});
        agent_record(&host, &dir.0, "agent-1");
        host.deps.live.insert_for("agent-1", host.engine.clone(), None, Some(String::new()));
        let row = agent("agent-1", "idle");
        let rows = vec![new_command("n1", "agent-1", "t"), message("m2", "agent-1", "u")];
        // The row's own login: nothing moves, the pending messages are
        // handed — but never the `/new` or what follows it.
        let _ = switch_session(&row, "", None, &rows, &host.deps);
        assert!(host.engine.delivered_ids().is_empty(), "{:?}", host.engine.delivered_ids());
    }

    #[test]
    fn a_refused_wake_is_explained_once_and_retried_on_a_new_message() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-resume-refused");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |coding| coding.acp_available = false);
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let rows = vec![message("m1", "sess-1", "t")];
        // #EXP-2081: a cause that can pass by itself is an error to the
        // host (its timer retries); the same set then waits out its backoff.
        assert!(matches!(deliver_messages("sess-1", &rows, &host.deps), Err(WakeError::Other(_))));
        assert_eq!(deliver_messages("sess-1", &rows, &host.deps), Err(WakeError::Backoff));
        assert_eq!(
            procedures(&requests),
            vec!["sessions.brief", "sessions.reply", "sessions.report"]
        );
        let report = requests.lock().unwrap()[2].clone();
        assert!(report.ends_with(r#"{"sessionId":"sess-1","status":"idle","busy":false,"deviceId":"dev-1"}"#), "a wake never ends: {report}");
        // The claim was released with the refusal.
        assert!(ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().is_some());
        // A NEW message tries again (the canned server is spent, so the
        // brief fails — proof a request went out).
        let more = vec![message("m1", "sess-1", "t"), message("m2", "sess-1", "u")];
        assert!(deliver_messages("sess-1", &more, &host.deps).is_err());
    }

    #[test]
    fn execute_revokes_answers_and_kills_on_the_live_engine() {
        let dir = temp_dir("pickup-execute");
        let host = host(&canned_server(vec![]), &dir.0, |_| {});
        host.engine.cards.lock().unwrap().insert("c1".to_string(), "q-1".to_string());
        let claim = ClaimLock::try_acquire(&dir.0, "s1").unwrap();
        host.deps.live.insert("s1", host.engine.clone(), claim);
        host.deps.live.mark_handed("s1", &["m1".to_string()]);

        execute(
            &PickupAction::Revoke { session_id: "s1".to_string(), message_id: "m1".to_string() },
            &host.deps,
        )
        .unwrap();
        assert_eq!(*host.engine.unqueued.lock().unwrap(), vec!["m1"]);
        assert!(host.deps.live.live_views()["s1"].handed.is_empty());

        let answer = serde_json::json!({"kind": "question", "questionId": "q-1", "answer": "a"});
        execute(
            &PickupAction::Answer {
                session_id: "s1".to_string(),
                message_id: "c1".to_string(),
                question_id: "q-1".to_string(),
                card: answer.clone(),
            },
            &host.deps,
        )
        .unwrap();
        assert_eq!(*host.engine.answers.lock().unwrap(), vec![("q-1".to_string(), answer)]);
        assert!(host.deps.live.live_views()["s1"].open_cards.is_empty(), "answered once");

        execute(&PickupAction::Kill { session_id: "s1".to_string() }, &host.deps).unwrap();
        assert_eq!(*host.engine.killed.lock().unwrap(), Some(KILL_OUTCOME));
        assert!(host.deps.live.session_ids().is_empty());
        assert!(ClaimLock::try_acquire(&dir.0, "s1").unwrap().is_some());
    }

    // ---- EXP-1292 fix pass: start messages, transient failures, refusals ----

    const CONSUME_OK: &str = r#"{"result":{"data":{"txid":"3"}}}"#;
    const BRIEF_REQUEST: &str = r###"{"result":{"data":{"brief":"## Request\n\nMake login faster.\n\n## Issues\n\n- EXP-12 Login is slow","teamPrompt":null,"agentInstructions":null,"parentBranch":null}}}"###;

    fn wait_for(requests: &Mutex<Vec<String>>, procedure: &str) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if procedures(requests).iter().any(|p| p == procedure) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    /// EXP-1292: `sessions.claim` consumes the start's own message (the
    /// brief's Request carries it), so a fresh launch just delivers what is
    /// still pending — no device-side matching, no consume of its own.
    #[test]
    fn a_fresh_launch_delivers_what_the_claim_left_pending() {
        let dir = temp_dir("pickup-seed");
        let (base, requests) = canned_server_recording(vec![
            (200, CLAIM_OK.to_string()),
            (200, BRIEF_REQUEST.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let row = session("sess-1", "queued", DEV, "2026-10-01T00:00:00Z");
        assert!(matches!(launch_queued(&row, &host.deps).unwrap(), LaunchQueued::Launched { .. }));
        // The brief named the issue before the shapes did.
        let record = crate::run_registry::get(&dir.0, "sess-1").expect("record");
        assert_eq!(record.issues, vec!["EXP-12".to_string()]);

        let start = MessageRow {
            body: Some("Make login faster.".to_string()),
            ..consumed(message("m1", "sess-1", "2026-10-02T00:00:01Z"))
        };
        let rows = vec![start, message("m2", "sess-1", "2026-10-02T00:00:02Z")];
        assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["m2"]);
        assert_eq!(host.engine.delivered_ids(), vec!["m2"]);
        assert!(!procedures(&requests).iter().any(|p| p == "sessions.consume"));
        // Handed: the next pass delivers nothing again.
        assert!(deliver_messages("sess-1", &rows, &host.deps).unwrap().is_empty());
    }

    /// A transient brief failure after the claim never ends the chat: the
    /// row stays this host's to retry even though it reads `running`.
    #[test]
    fn a_transient_failure_after_the_claim_is_retried_not_ended() {
        let dir = temp_dir("pickup-transient");
        let (base, requests) = canned_server_recording(vec![
            (200, CLAIM_OK.to_string()),
            (502, r#"{"error":{"message":"bad gateway"}}"#.to_string()),
            (200, CLAIM_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let row = session("sess-1", "queued", DEV, "t");
        assert!(launch_queued(&row, &host.deps).is_err());
        assert_eq!(procedures(&requests), vec!["sessions.claim", "sessions.brief"]);

        let running = session("sess-1", "running", DEV, "t");
        let retries = host.deps.live.retry_launches(DEV, std::slice::from_ref(&running), &HashSet::new());
        assert_eq!(retries, vec![PickupAction::Launch { session: running.clone() }]);
        assert!(matches!(launch_queued(&running, &host.deps).unwrap(), LaunchQueued::Launched { .. }));
        assert!(host
            .deps
            .live
            .retry_launches(DEV, std::slice::from_ref(&running), &HashSet::new())
            .is_empty());
        // An ordinary running row was never this host's to relaunch.
        let other = session("sess-2", "running", DEV, "t");
        assert!(host.deps.live.retry_launches(DEV, &[other], &HashSet::new()).is_empty());
    }

    /// A refusal the person must hear (a session limit) is replied once and
    /// not re-claimed until the row changes.
    #[test]
    fn a_claim_refused_for_a_limit_is_explained_once() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-claim-limit");
        let (base, requests) = canned_server_recording(vec![
            (
                412,
                r#"{"error":{"message":"Session limit reached","code":-32012,"data":{"code":"PRECONDITION_FAILED","httpStatus":412}}}"#
                    .to_string(),
            ),
            (200, REPLY_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let row = session("sess-1", "queued", DEV, "t");
        for _ in 0..2 {
            assert!(matches!(
                launch_queued(&row, &host.deps).unwrap(),
                LaunchQueued::Skipped { reason: "claim refused" }
            ));
        }
        assert_eq!(procedures(&requests), vec!["sessions.claim", "sessions.reply"]);
        assert!(requests.lock().unwrap()[1].contains("Session limit reached"));
    }

    /// A message the previous engine handed over but could not report
    /// consumed before it ended is consumed on the next wake, never handed
    /// to the agent twice; the record forgets it once the consume landed.
    #[test]
    fn an_owed_consume_is_settled_not_redelivered() {
        let dir = temp_dir("pickup-owed");
        let (base, requests) = canned_server_recording(vec![
            (200, CONSUME_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let mut owed = record(&dir.0, "sess-1");
        owed.set_pending_consumes(&["m1".to_string()]);
        crate::run_registry::record(&dir.0, owed);

        let only_owed = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert_eq!(deliver_messages("sess-1", &only_owed, &host.deps).unwrap(), vec!["m1"]);
        assert!(host.spawned.lock().unwrap().is_empty(), "nothing to wake for");
        assert!(wait_for(&requests, "sessions.consume"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while crate::run_registry::get(&dir.0, "sess-1").is_some_and(|r| !r.pending_consumes().is_empty())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(crate::run_registry::get(&dir.0, "sess-1").unwrap().pending_consumes().is_empty());

        // A newer message wakes the session with ITS text.
        let rows = vec![
            message("m1", "sess-1", "2026-10-02T00:00:01Z"),
            message("m2", "sess-1", "2026-10-02T00:00:02Z"),
        ];
        assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["m2"]);
        assert_eq!(host.spawned.lock().unwrap()[0].seed_message_id.as_deref(), Some("m2"));
    }

    // ---- EXP-849: the account switch ----

    fn on_account(mut row: SessionRow, account: &str) -> SessionRow {
        row.account = Some(account.to_string());
        row
    }

    fn honoring(account: &str) -> LiveView {
        LiveView { row_account: Some(account.to_string()), ..LiveView::default() }
    }

    /// A live session whose row's account moved past the one its engine
    /// honors switches — its pending messages ride the switch instead of a
    /// delivery. The same account, no account and an unknown honor do not.
    #[test]
    fn a_row_whose_account_moved_plans_a_switch_instead_of_deliveries() {
        let moved = on_account(session("s1", "idle", DEV, "2026-10-01T00:00:00Z"), "bbbb");
        let same = on_account(session("s2", "idle", DEV, "2026-10-01T00:00:01Z"), "aaaa");
        let cleared = session("s3", "idle", DEV, "2026-10-01T00:00:02Z");
        let unknown = on_account(session("s4", "idle", DEV, "2026-10-01T00:00:03Z"), "bbbb");
        let pending = message("m1", "s1", "2026-10-02T00:00:00Z");
        let pass = Pass::new(
            vec![moved.clone(), same, cleared, unknown],
            vec![pending.clone(), message("m2", "s2", "2026-10-02T00:00:00Z")],
        )
        .live("s1", honoring("aaaa"))
        .live("s2", honoring("aaaa"))
        .live("s3", honoring("aaaa"))
        .live("s4", LiveView::default());
        assert_eq!(
            pass.run(),
            vec![
                PickupAction::Switch {
                    session: moved,
                    account: "bbbb".to_string(),
                    messages: vec![pending],
                },
                PickupAction::Deliver {
                    session_id: "s2".to_string(),
                    messages: vec![message("m2", "s2", "2026-10-02T00:00:00Z")],
                },
            ]
        );
    }

    /// A fresh launch honors the row's account: the next pass plans
    /// nothing for it, a later move of the row plans the switch.
    #[test]
    fn a_launch_honors_the_rows_account() {
        let dir = temp_dir("pickup-honor");
        let base = canned_server(vec![
            (200, CLAIM_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let row = on_account(session("sess-1", "queued", DEV, "t"), "aaaa");
        assert!(matches!(launch_queued(&row, &host.deps).unwrap(), LaunchQueued::Launched { .. }));
        let views = host.deps.live.live_views();
        assert_eq!(views["sess-1"].row_account.as_deref(), Some("aaaa"));
        let record = crate::run_registry::get(&dir.0, "sess-1").expect("record");
        assert_eq!(record.honored_row_account(), "aaaa");
        // The live entry knows the login the run landed on.
        assert_eq!(views["sess-1"].running_account, record.account());
        let running = on_account(session("sess-1", "running", DEV, "t"), "aaaa");
        let pass = |row: SessionRow, messages: &[MessageRow]| {
            plan(PickupInput {
                device_id: DEV,
                sessions: std::slice::from_ref(&row),
                messages,
                live: &views,
                in_flight: &HashSet::new(),
                revive_held: &HashSet::new(),
                wall_due: &HashSet::new(),
                moves: &[],
                member_inputs: &MemberInputs::default(),
            })
        };
        assert!(pass(running.clone(), &[]).is_empty());
        let moved = on_account(running, "bbbb");
        // An account-only pick of an idle session waits for a turn to carry
        // it: the next message …
        assert!(pass(moved.clone(), &[]).is_empty());
        assert!(matches!(
            pass(moved.clone(), &[message("m1", "sess-1", "t")]).as_slice(),
            [PickupAction::Switch { account, messages, .. }] if account == "bbbb" && messages.len() == 1
        ));
        // … or the usage wall it continues past.
        let walled = SessionRow { blocked: Some(serde_json::json!({"kind": "rate_limit"})), ..moved.clone() };
        assert!(matches!(
            pass(walled, &[]).as_slice(),
            [PickupAction::Switch { account, messages, .. }] if account == "bbbb" && messages.is_empty()
        ));
        let cleared = SessionRow { blocked: Some(serde_json::Value::Null), ..moved };
        assert!(pass(cleared, &[]).is_empty());
    }

    /// MEDIUM 2: the row coming back naming the login the engine already
    /// runs on (the device's own `sessions.report{account}` after a start
    /// pick or a rotation) is planned at once — the switch finds it
    /// AlreadyOn and only honors it, so a later pick of the old login is
    /// a real move; the stale row before the report lands moves nothing.
    #[test]
    fn the_devices_own_account_report_is_honored_not_moved() {
        let view = LiveView {
            row_account: Some("aaaa".to_string()),
            running_account: Some("bbbb".to_string()),
            ..LiveView::default()
        };
        let stale = on_account(session("s1", "idle", DEV, "t"), "aaaa");
        assert!(Pass::new(vec![stale], vec![]).live("s1", view.clone()).run().is_empty());
        let reported = on_account(session("s1", "idle", DEV, "t"), "bbbb");
        assert!(matches!(
            Pass::new(vec![reported], vec![]).live("s1", view).run().as_slice(),
            [PickupAction::Switch { account, .. }] if account == "bbbb"
        ));
    }

    /// THE switch: an idle engine is suspended, the SAME row resumed on the
    /// target login with the pending message as its seed turn, and the new
    /// engine honors the row's account. A busy engine is refused untouched.
    #[test]
    fn a_switch_suspends_the_idle_engine_and_resumes_on_the_target() {
        let dir = temp_dir("pickup-switch");
        let (base, requests) = canned_server_recording(vec![
            (200, REPORT_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
        let mut on_a = record(&dir.0, "sess-1");
        on_a.set_account(Some(crate::test_support::TEST_PROFILE));
        crate::run_registry::record(&dir.0, on_a);
        let old = Arc::new(FakeEngine::default());
        host.deps.live.insert_for(
            "sess-1",
            old.clone(),
            None,
            Some(crate::test_support::TEST_PROFILE.to_string()),
        );
        let row = on_account(session("sess-1", "idle", DEV, "t"), &target.id);
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];

        old.working.store(true, Ordering::SeqCst);
        assert_eq!(
            switch_session(&row, &target.id, None, &pending, &host.deps),
            Err(SwitchError::Busy)
        );
        assert_eq!(*old.killed.lock().unwrap(), None, "a busy engine is never touched");
        old.working.store(false, Ordering::SeqCst);

        assert_eq!(switch_session(&row, &target.id, None, &pending, &host.deps), Ok(Switched::Moved));
        assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
        assert_eq!(
            procedures(&requests),
            vec!["sessions.report", "sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.report"]
        );
        // EXP-1281: every client sees the move while it happens (the wall
        // lifted, the cards spinning), and the landed run reports running.
        let shown = requests.lock().unwrap()[0].clone();
        assert!(
            shown.ends_with(r#"{"sessionId":"sess-1","busy":true,"blocked":null}"#),
            "{shown}"
        );
        let running = requests.lock().unwrap()[4].clone();
        assert!(running.ends_with(r#"{"sessionId":"sess-1","status":"running"}"#), "{running}");
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0].session_id, "sess-1", "the SAME row");
        assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m1"));
        let record = crate::run_registry::get(&dir.0, "sess-1").expect("record");
        assert_eq!(record.account().as_deref(), Some(target.id.as_str()));
        assert_eq!(record.honored_row_account(), target.id);
        assert_eq!(host.deps.live.live_views()["sess-1"].row_account.as_deref(), Some(target.id.as_str()));
        // The scratch dir the run lives in survives the switch.
        assert!(record.cwd.is_dir());
    }

    /// A switch to the login the run is already on just honors the row; one
    /// the machine cannot take (codex, a login not set up here) is explained
    /// once and the session keeps working on its login.
    #[test]
    fn a_switch_it_need_not_or_cannot_make_leaves_the_engine_running() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-switch-noop");
        let (base, requests) = canned_server_recording(vec![
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let mut on_a = record(&dir.0, "sess-1");
        on_a.set_account(Some("aaaa"));
        on_a.set_honored_row_account(Some("cccc"));
        crate::run_registry::record(&dir.0, on_a);
        host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));

        // AlreadyOn: honored in the live entry AND the record; the messages
        // that rode the switch go to the engine as they are.
        let same = on_account(session("sess-1", "idle", DEV, "t"), "aaaa");
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert_eq!(switch_session(&same, "aaaa", None, &pending, &host.deps), Ok(Switched::AlreadyOn));
        assert_eq!(host.deps.live.live_views()["sess-1"].row_account.as_deref(), Some("aaaa"));
        assert_eq!(crate::run_registry::get(&dir.0, "sess-1").unwrap().honored_row_account(), "aaaa");
        assert_eq!(host.engine.delivered_ids(), vec!["m1"]);

        let missing = on_account(session("sess-1", "idle", DEV, "t"), "nope");
        let Ok(Switched::Refused(reason)) = switch_session(&missing, "nope", None, &pending, &host.deps) else {
            panic!("expected a refusal");
        };
        assert!(reason.contains("not set up on this machine"), "{reason}");
        // Said once, then the row is told the login the run keeps.
        assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report"]);
        let report = requests.lock().unwrap()[1].clone();
        assert!(report.ends_with(r#"{"sessionId":"sess-1","account":"aaaa"}"#), "{report}");
        assert_eq!(*host.engine.killed.lock().unwrap(), None);
        assert_eq!(host.deps.live.live_views()["sess-1"].row_account.as_deref(), Some("nope"));
        assert_eq!(crate::run_registry::get(&dir.0, "sess-1").unwrap().honored_row_account(), "nope");
        // m1 was handed already: never twice.
        assert_eq!(host.engine.delivered_ids(), vec!["m1"]);
        assert!(host.spawned.lock().unwrap().is_empty());
    }

    /// BLOCKING 1: a switch the machine cannot make, found on a WAKE (the
    /// row moved while no engine ran — an owner's agent login change, a
    /// login not set up here), never bricks the session: it wakes on its
    /// recorded login, the reason is replied ONCE, the record honors the
    /// pick, and the row is told the login the run keeps.
    #[test]
    fn a_wake_refuses_a_switch_it_cannot_make_once_and_runs_on() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-wake-refused");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let mut on_a = record(&dir.0, "sess-1");
        on_a.set_account(Some(crate::test_support::TEST_PROFILE));
        on_a.set_honored_row_account(Some(crate::test_support::TEST_PROFILE));
        crate::run_registry::record(&dir.0, on_a);
        let row = on_account(session("sess-1", "idle", DEV, "t"), "nope");

        let rows = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert_eq!(resume_session(&row, &rows, &host.deps).unwrap(), vec!["m1"]);
        assert_eq!(
            procedures(&requests),
            vec!["sessions.brief", "sessions.reply", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.report"]
        );
        let recorded = requests.lock().unwrap().clone();
        assert!(recorded[1].contains("not set up on this machine"), "{}", recorded[1]);
        assert!(
            recorded[4].ends_with(&format!(
                r#"{{"sessionId":"sess-1","account":"{}"}}"#,
                crate::test_support::TEST_PROFILE
            )),
            "{}",
            recorded[4]
        );
        let record = crate::run_registry::get(&dir.0, "sess-1").unwrap();
        assert_eq!(record.account().as_deref(), Some(crate::test_support::TEST_PROFILE));
        assert_eq!(record.honored_row_account(), "nope");
        assert_eq!(host.spawned.lock().unwrap()[0].seed_message_id.as_deref(), Some("m1"));

        // The run exits; the next message wakes the row the report moved —
        // no second reply, no second report, nothing to switch.
        host.engine.done.store(true, Ordering::SeqCst);
        let reported = on_account(row, crate::test_support::TEST_PROFILE);
        let more = vec![message("m2", "sess-1", "2026-10-02T00:00:02Z")];
        assert_eq!(resume_session(&reported, &more, &host.deps).unwrap(), vec!["m2"]);
        assert_eq!(procedures(&requests)[5..], ["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch"]);
        let record = crate::run_registry::get(&dir.0, "sess-1").unwrap();
        assert_eq!(record.honored_row_account(), crate::test_support::TEST_PROFILE);
        assert_eq!(record.account().as_deref(), Some(crate::test_support::TEST_PROFILE));
    }

    /// The wake's account decision: a codex run, a login not set up here
    /// and the login the run already runs on.
    #[test]
    fn a_wake_switches_only_where_the_machine_can() {
        let dir = temp_dir("pickup-wake-account");
        let host = host(&canned_server(vec![]), &dir.0, |_| {});
        let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
        let mut on_a = record(&dir.0, "sess-1");
        on_a.set_account(Some(crate::test_support::TEST_PROFILE));
        on_a.set_honored_row_account(Some("aaaa"));
        assert_eq!(wake_account(Some(&target.id), &on_a, &host.deps), WakeAccount::Switch(target.id.clone()));
        assert_eq!(wake_account(Some("aaaa"), &on_a, &host.deps), WakeAccount::Recorded);
        // The device's own report read back: the login it runs on.
        assert_eq!(
            wake_account(Some(crate::test_support::TEST_PROFILE), &on_a, &host.deps),
            WakeAccount::Recorded
        );
        assert!(matches!(
            wake_account(Some("nope"), &on_a, &host.deps),
            WakeAccount::Refused(reason) if reason.contains("not set up")
        ));
        let mut codex = on_a.clone();
        codex.agent = CodingAgent::Codex;
        assert!(matches!(
            wake_account(Some(&target.id), &codex, &host.deps),
            WakeAccount::Refused(reason) if reason.contains("Only claude")
        ));
    }

    /// MEDIUM 3: what the suspended engine was handed is never delivered to
    /// the new one — handed ids carry over, and the consumes its exit parked
    /// in the record are made by the pickup, not re-sent as turns.
    #[test]
    fn a_switch_never_redelivers_what_the_old_engine_was_handed() {
        let dir = temp_dir("pickup-switch-owed");
        let (base, requests) = canned_server_recording(vec![
            (200, REPORT_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
            (200, CONSUME_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
        let mut on_a = record(&dir.0, "sess-1");
        on_a.set_account(Some(crate::test_support::TEST_PROFILE));
        crate::run_registry::record(&dir.0, on_a);
        let old = Arc::new(OwingEngine { inner: FakeEngine::default(), data_dir: dir.0.clone() });
        host.deps.live.insert_for(
            "sess-1",
            old.clone(),
            None,
            Some(crate::test_support::TEST_PROFILE.to_string()),
        );
        host.deps.live.mark_handed("sess-1", &["m1".to_string()]);
        let row = on_account(session("sess-1", "idle", DEV, "t"), &target.id);
        // m1 was handed (its consume parked on exit), m2 slipped into the
        // outbox too, m3 is new.
        let pending = vec![
            message("m2", "sess-1", "2026-10-02T00:00:02Z"),
            message("m3", "sess-1", "2026-10-02T00:00:03Z"),
        ];
        assert_eq!(switch_session(&row, &target.id, None, &pending, &host.deps), Ok(Switched::Moved));
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m3"));
        assert!(host.engine.delivered_ids().is_empty(), "m1/m2 never reach the new engine");
        let handed = host.deps.live.live_views()["sess-1"].handed.clone();
        assert!(handed.contains("m1") && handed.contains("m3"), "{handed:?}");
        assert!(wait_for(&requests, "sessions.consume"));
        let consume = requests.lock().unwrap().last().cloned().unwrap();
        assert!(consume.contains("m1") && consume.contains("m2") && !consume.contains("m3"), "{consume}");
        assert_eq!(
            procedures(&requests),
            vec!["sessions.report", "sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.report", "sessions.consume"]
        );
        // A later pass hands nothing twice.
        let rows = vec![message("m1", "sess-1", "a"), pending[0].clone(), pending[1].clone()];
        assert!(deliver_messages("sess-1", &rows, &host.deps).unwrap().is_empty());
    }

    /// An engine whose suspend parks two consumes in the run record (the
    /// outbox it could not flush) — like a real exit.
    struct OwingEngine {
        inner: FakeEngine,
        data_dir: std::path::PathBuf,
    }

    impl LiveEngine for OwingEngine {
        fn deliver(&self, message_id: String, text: String) {
            self.inner.deliver(message_id, text)
        }
        fn unqueue(&self, message_id: &str) {
            self.inner.unqueue(message_id)
        }
        fn answer_card(&self, question_id: &str, card: &serde_json::Value) {
            self.inner.answer_card(question_id, card)
        }
        fn open_cards(&self) -> HashMap<String, String> {
            self.inner.open_cards()
        }
        fn kill(&self, outcome: &'static str) {
            self.inner.kill(outcome)
        }
        fn is_done(&self) -> bool {
            self.inner.is_done()
        }
        fn is_idle(&self) -> bool {
            self.inner.is_idle()
        }
        fn suspend(&self) {
            crate::run_registry::update(&self.data_dir, "sess-1", |record| {
                record.set_pending_consumes(&["m1".to_string(), "m2".to_string()]);
                true
            });
            self.inner.suspend()
        }
    }

    /// LOW (c): a resume that fails AFTER the suspend is explained once —
    /// the same pending messages never re-post it on a later wake.
    #[test]
    fn a_switch_whose_resume_fails_is_explained_once() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-switch-prepare-fails");
        let (base, requests) = canned_server_recording(vec![
            (200, REPORT_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |coding| coding.acp_available = false);
        let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
        let mut on_a = record(&dir.0, "sess-1");
        on_a.set_account(Some(crate::test_support::TEST_PROFILE));
        crate::run_registry::record(&dir.0, on_a);
        host.deps.live.insert_for(
            "sess-1",
            host.engine.clone(),
            None,
            Some(crate::test_support::TEST_PROFILE.to_string()),
        );
        let row = on_account(session("sess-1", "idle", DEV, "t"), &target.id);
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert!(matches!(
            switch_session(&row, &target.id, None, &pending, &host.deps),
            Ok(Switched::Refused(_))
        ));
        // EXP-1281: the switching state shown first is cleared last.
        assert_eq!(
            procedures(&requests),
            vec!["sessions.report", "sessions.brief", "sessions.reply", "sessions.report", "sessions.report"]
        );
        let settled = requests.lock().unwrap()[4].clone();
        assert!(settled.ends_with(r#"{"sessionId":"sess-1","busy":false}"#), "{settled}");
        // The wake the next pass plans for the same message stays quiet
        // (#EXP-2081: it waits out its backoff).
        assert_eq!(resume_session(&row, &pending, &host.deps), Err(WakeError::Backoff));
        assert_eq!(requests.lock().unwrap().len(), 5);
    }

    /// EXP-804: the switching state lifts the row's usage wall (the cards
    /// spin while the run moves off the walled login); a switch that leads
    /// nowhere puts the wall back with its clear — marked `handled`, so the
    /// server counts no new wall — else the run that stays on its login
    /// shows no "Usage limit" and its engine's next `blocked` report reads
    /// as a brand-new wall (another push, every time).
    #[test]
    fn a_refused_switch_puts_the_lifted_wall_back() {
        let dir = temp_dir("pickup-switch-walled");
        let (base, requests) = canned_server_recording(vec![
            (200, REPORT_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |coding| coding.acp_available = false);
        let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
        let mut on_a = record(&dir.0, "sess-1");
        on_a.set_account(Some(crate::test_support::TEST_PROFILE));
        crate::run_registry::record(&dir.0, on_a);
        host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(crate::test_support::TEST_PROFILE.to_string()));
        let wall = serde_json::json!({
            "kind": "rate_limit", "agent": "claude", "window": "weekly",
            "resetsAt": "2026-10-03T00:00:00Z", "since": "2026-10-02T00:00:00Z",
        });
        let row = SessionRow { blocked: Some(wall), ..on_account(session("sess-1", "idle", DEV, "t"), &target.id) };
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert!(matches!(switch_session(&row, &target.id, None, &pending, &host.deps), Ok(Switched::Refused(_))));
        let shown = requests.lock().unwrap()[0].clone();
        assert!(shown.contains(r#""blocked":null"#), "lifted while it moves: {shown}");
        let settled = requests.lock().unwrap()[4].clone();
        assert!(
            settled.ends_with(
                r#"{"sessionId":"sess-1","busy":false,"blocked":{"kind":"rate_limit","agent":"claude","window":"weekly","resetsAt":"2026-10-03T00:00:00Z","since":"2026-10-02T00:00:00Z","handled":true}}"#
            ),
            "{settled}"
        );
        // An unwalled row (or a cleared wall) has nothing to put back.
        assert_eq!(row_wall(&session("sess-1", "idle", DEV, "t")), None);
        assert_eq!(row_wall(&SessionRow { blocked: Some(serde_json::Value::Null), ..row.clone() }), None);
        let stampless = SessionRow { blocked: Some(serde_json::json!({"kind": "rate_limit"})), ..row };
        let back = row_wall(&stampless).expect("a wall");
        assert_eq!((back.kind.as_str(), back.resets_at, back.handled), ("rate_limit", None, Some(true)));
    }

    /// A row whose account moved while no engine ran here wakes ON it; a
    /// record that honors the row's account wakes on its recorded login.
    #[test]
    fn a_wake_honors_a_switch_made_while_no_engine_ran() {
        let mut on_a = record(&temp_dir("pickup-wake-switch").0, "sess-1");
        on_a.set_account(Some("aaaa"));
        on_a.set_honored_row_account(Some("aaaa"));
        assert_eq!(resume_switch(Some("bbbb"), &on_a), Some("bbbb".to_string()));
        assert_eq!(resume_switch(Some("aaaa"), &on_a), None);
        assert_eq!(resume_switch(None, &on_a), None);
        // A start pick moved the run off the row's (walled) login: the row
        // still names the honored one, so the wake keeps the recorded login.
        let mut picked = on_a.clone();
        picked.set_account(Some("cccc"));
        assert_eq!(resume_switch(Some("aaaa"), &picked), None);
        // A record from before the key honors the login it ran on.
        let mut legacy = on_a.clone();
        legacy.extra.remove(crate::run_registry::ROW_ACCOUNT_KEY);
        assert_eq!(legacy.honored_row_account(), "aaaa");
    }

    #[test]
    fn the_briefs_issues_section_names_the_identifiers_in_order() {
        assert_eq!(
            brief_issue_identifiers(
                "## Request\n\nKeep the API stable.\n\n## Issues\n\n- EXP-12 Login fails\n- EXP-13 Cookie\n\n## Parent\n\nx"
            ),
            vec!["EXP-12".to_string(), "EXP-13".to_string()]
        );
        assert_eq!(brief_issue_identifiers("## Issues\n\n- APP-7 First"), vec!["APP-7".to_string()]);
        assert!(brief_issue_identifiers("## Request\n\nFix it.").is_empty());
        // EXP-1341: the titles ride along for the launcher's label.
        assert_eq!(
            brief_issues("## Issues\n\n- APP-7 First one\n- APP-8"),
            vec![("APP-7".to_string(), "First one".to_string()), ("APP-8".to_string(), String::new())]
        );
        assert!(brief_issue_identifiers("## Issues\n\n- not-an-id x").is_empty());
    }

    // ---- EXP-1334: options change mid-session ----

    fn launched_for(row: &SessionRow, mcp: Option<Vec<String>>) -> LiveView {
        LiveView { options: Some(LaunchedOptions::of(row, mcp)), ..LiveView::default() }
    }

    /// A live row whose options moved past its engine's plans a RECONFIGURE
    /// (a Switch with no account): plan mode at once (even mid-turn, no
    /// message needed), effort/computer use only with a turn to
    /// carry them, the MCP re-check only for an idle row that moved; an
    /// engine with unknown options never.
    #[test]
    fn a_row_whose_options_moved_plans_a_reconfigure() {
        let base = session("s1", "idle", DEV, "t");
        let view = launched_for(&base, Some(Vec::new()));
        let pending = message("m1", "s1", "2026-10-02T00:00:00Z");
        let run = |row: &SessionRow, messages: &[MessageRow], view: &LiveView| {
            Pass::new(vec![row.clone()], messages.to_vec()).live("s1", view.clone()).run()
        };
        let reconfigure = |row: &SessionRow, messages: &[MessageRow]| PickupAction::Switch {
            session: row.clone(),
            account: String::new(),
            messages: messages.to_vec(),
        };
        let deliver = PickupAction::Deliver { session_id: "s1".to_string(), messages: vec![pending.clone()] };
        assert_eq!(run(&base, &[pending.clone()], &view), vec![deliver.clone()]);
        assert!(run(&base, &[], &view).is_empty());

        let planned = SessionRow { plan_mode: true, busy: true, ..base.clone() };
        assert_eq!(run(&planned, &[], &view), vec![reconfigure(&planned, &[])]);

        for moved in [
            SessionRow { effort: Some("high".to_string()), ..base.clone() },
            SessionRow { computer_use: true, ..base.clone() },
        ] {
            assert!(run(&moved, &[], &view).is_empty(), "waits for a turn: {moved:?}");
            assert_eq!(run(&moved, &[pending.clone()], &view), vec![reconfigure(&moved, &[pending.clone()])]);
            assert_eq!(run(&moved, &[pending.clone()], &LiveView::default()), vec![deliver.clone()]);
        }
        // A blank effort is the default, like none.
        let blank = SessionRow { effort: Some("  ".to_string()), ..base.clone() };
        assert_eq!(run(&blank, &[pending.clone()], &view), vec![deliver.clone()]);

        // The MCP pick is server-only: a row that moved is re-checked at the
        // next idle turn; never mid-turn, never with an unknown pick.
        let touched = SessionRow { updated_at: Some("2026-10-02T00:00:09Z".to_string()), ..base.clone() };
        assert_eq!(run(&touched, &[pending.clone()], &view), vec![reconfigure(&touched, &[pending.clone()])]);
        assert!(run(&touched, &[], &view).is_empty());
        let busy = SessionRow { busy: true, ..touched.clone() };
        assert_eq!(run(&busy, &[pending.clone()], &view), vec![deliver.clone()]);
        assert_eq!(run(&touched, &[pending.clone()], &launched_for(&base, None)), vec![deliver]);
    }

    /// Plan mode switches LIVE: no restart, no request, the messages go to
    /// the engine as they are, and the row's unmoved account pick is not
    /// honored behind a person's back.
    #[test]
    fn a_plan_mode_change_switches_the_live_engine() {
        let dir = temp_dir("pickup-plan-live");
        let (base, requests) = canned_server_recording(vec![]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let launched = session("sess-1", "idle", DEV, "t");
        host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some("aaaa".to_string()));
        host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
        let row = SessionRow { plan_mode: true, ..on_account(launched.clone(), "bbbb") };
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];

        assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Ok(Switched::AlreadyOn));
        assert_eq!(*host.engine.plan_switches.lock().unwrap(), vec![true]);
        assert_eq!(host.engine.delivered_ids(), vec!["m1"]);
        assert_eq!(*host.engine.killed.lock().unwrap(), None);
        assert!(procedures(&requests).is_empty());
        let view = &host.deps.live.live_views()["sess-1"];
        assert_eq!(view.row_account.as_deref(), Some("aaaa"));
        // Honored: the next pass plans nothing more for it.
        assert!(options_delta(&row, view.options.as_ref().unwrap()).plan_mode.is_none());
    }

    /// Effort / computer use: the idle engine is suspended and
    /// the SAME run resumed with the row's new pickers (the plan mode the
    /// run is in carried over), the pending message its seed turn. A busy
    /// engine is never touched.
    #[test]
    fn a_launch_option_change_restarts_the_run_between_turns() {
        let dir = temp_dir("pickup-reconfigure");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let mut low = record(&dir.0, "sess-1");
        low.effort = "low".to_string();
        crate::run_registry::record(&dir.0, low);
        let launched = SessionRow {
            effort: Some("low".to_string()),
            plan_mode: true,
            updated_at: Some("u0".to_string()),
            ..session("sess-1", "idle", DEV, "t")
        };
        let old = Arc::new(FakeEngine::default());
        *old.mode.lock().unwrap() = Some(true);
        host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
        host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
        let row = SessionRow {
            effort: Some("high".to_string()),
            computer_use: true,
            ..launched.clone()
        };
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];

        old.working.store(true, Ordering::SeqCst);
        assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Err(SwitchError::Busy));
        assert_eq!(*old.killed.lock().unwrap(), None, "a turn in flight is never interrupted");
        old.working.store(false, Ordering::SeqCst);

        assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Ok(Switched::Moved));
        assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
        assert_eq!(
            procedures(&requests),
            vec!["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.report"]
        );
        assert!(old.plan_switches.lock().unwrap().is_empty(), "plan mode never moved");
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0].session_id, "sess-1", "the SAME row");
        assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m1"));
        let options = host.launched.lock().unwrap()[0].clone();
        assert_eq!(options.effort, "high");
        assert!(options.plan_mode);
        assert_eq!(options.computer_use, Some(true));
        let record = crate::run_registry::get(&dir.0, "sess-1").expect("record");
        assert_eq!(record.effort, "high");
        // The new engine honors the row: nothing more to do.
        let honored = host.deps.live.options("sess-1").expect("options");
        assert_eq!(options_delta(&row, &honored), OptionsDelta::default());
    }

    /// #EXP-2085 regression: a between-turn relaunch (here: a changed
    /// effort) stopped the agent and its background shell with it, and said
    /// nothing: the agent only noticed on a later turn, the person never.
    /// The resumed run now carries the note naming what the restart ended;
    /// a relaunch with nothing in the background carries none.
    #[test]
    fn a_relaunch_tells_the_conversation_which_background_tasks_it_ended() {
        let relaunch = |name: &str, background: &[&str]| {
            let dir = temp_dir(name);
            let (base, _requests) = canned_server_recording(vec![
                (200, BRIEF_OK.to_string()),
                (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
                (200, REPORT_OK.to_string()),
            ]);
            let host = host(&base, &dir.0, |_| {});
            let mut low = record(&dir.0, "sess-1");
            low.effort = "low".to_string();
            crate::run_registry::record(&dir.0, low);
            let launched = SessionRow {
                effort: Some("low".to_string()),
                updated_at: Some("u0".to_string()),
                ..session("sess-1", "idle", DEV, "t")
            };
            let old = Arc::new(FakeEngine::default());
            *old.background.lock().unwrap() = background.iter().map(|task| task.to_string()).collect();
            host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
            host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
            let row = SessionRow { effort: Some("high".to_string()), ..launched.clone() };
            let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
            assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Ok(Switched::Moved));
            assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
            let spawned = host.spawned.lock().unwrap().clone();
            assert_eq!(spawned.len(), 1);
            spawned[0].start_note.clone()
        };
        let note = relaunch("pickup-relaunch-note", &["Wait 420 seconds in the background"])
            .expect("the relaunch says what it ended");
        assert_eq!(
            note,
            "Note from Exponential: this device restarted the agent between turns to apply changed settings. \
             The restart ended 1 background task: \u{201c}Wait 420 seconds in the background\u{201d}. \
             Nobody stopped it on purpose: start it again if still needed."
        );
        assert_eq!(relaunch("pickup-relaunch-quiet", &[]), None, "nothing ran in the background");
        let two = relaunch_note(&["bun dev".to_string(), " ".to_string()]).expect("a note");
        assert!(two.contains("ended 2 background tasks: \u{201c}bun dev\u{201d}, an unnamed task. Nobody stopped them"), "{two}");
    }

    /// A cleared effort restarts on this machine's default, never on the
    /// effort the record last ran.
    #[test]
    fn a_cleared_effort_restarts_on_the_default() {
        let dir = temp_dir("pickup-reconfigure-default");
        let base = canned_server(vec![
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let mut high = record(&dir.0, "sess-1");
        high.effort = "max".to_string();
        crate::run_registry::record(&dir.0, high);
        let launched = SessionRow { effort: Some("max".to_string()), ..session("sess-1", "idle", DEV, "t") };
        host.deps.live.insert_for("sess-1", Arc::new(FakeEngine::default()), None, Some(String::new()));
        host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
        let row = SessionRow { effort: None, ..launched };
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Ok(Switched::Moved));
        assert_eq!(host.launched.lock().unwrap()[0].effort, host.deps.options.effort);
    }

    /// The MCP pick is re-read between turns once the row moved: the same
    /// pick is stamped verified and the message delivered; a moved pick
    /// restarts the run (the resume resolves the new pick).
    #[test]
    fn a_moved_mcp_pick_restarts_the_run_between_turns() {
        let dir = temp_dir("pickup-reconfigure-mcp");
        let picks = |ids: &str| format!(r#"{{"result":{{"data":{{"mcpServerIds":[{ids}]}}}}}}"#);
        let (base, requests) = canned_server_recording(vec![
            (200, picks(r#""srv-a""#)),
            (200, picks(r#""srv-b","srv-a""#)),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let launched = session("sess-1", "idle", DEV, "t");
        let old = Arc::new(FakeEngine::default());
        host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
        host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(vec!["srv-a".to_string()]))));

        let touched = SessionRow { updated_at: Some("u1".to_string()), ..launched.clone() };
        let first = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert_eq!(switch_session(&touched, "", None, &first, &host.deps), Ok(Switched::AlreadyOn));
        assert_eq!(old.delivered_ids(), vec!["m1"]);
        let verified = host.deps.live.options("sess-1").expect("options");
        assert_eq!(verified.mcp_checked_at.as_deref(), Some("u1"));
        assert!(!options_delta(&touched, &verified).mcp_due);

        let moved = SessionRow { updated_at: Some("u2".to_string()), ..launched };
        let second = vec![message("m2", "sess-1", "2026-10-02T00:00:02Z")];
        assert_eq!(switch_session(&moved, "", None, &second, &host.deps), Ok(Switched::Moved));
        assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
        assert_eq!(
            procedures(&requests),
            vec![
                "sessions.mcpPicks",
                "sessions.mcpPicks",
                "sessions.brief",
                "mcpServers.resolveForLaunch", "skills.resolveForLaunch",
                "sessions.report",
            ]
        );
        assert_eq!(host.spawned.lock().unwrap()[0].seed_message_id.as_deref(), Some("m2"));
    }

    /// #EXP-1658: the skill pick rides the same between-turn check: an
    /// unmoved pick is stamped verified and the message delivered; a moved
    /// one restarts the run (the resume re-resolves and rewrites the skills).
    #[test]
    fn a_moved_skill_pick_restarts_the_run_between_turns() {
        let dir = temp_dir("pickup-skill-pick");
        let picks = |ids: &str| format!(r#"{{"result":{{"data":{{"skillIds":[{ids}]}}}}}}"#);
        let (base, requests) = canned_server_recording(vec![
            (200, picks(r#""k-a""#)),
            (200, picks(r#""k-b","k-a""#)),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let launched = session("sess-1", "idle", DEV, "t");
        let old = Arc::new(FakeEngine::default());
        host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
        // No team MCP baseline: only the skill pick is compared.
        host.deps.live.set_options(
            "sess-1",
            Some(LaunchedOptions::of(&launched, None).with_skills(Some(vec!["k-a".to_string()]))),
        );

        let touched = SessionRow { updated_at: Some("u1".to_string()), ..launched.clone() };
        let first = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert_eq!(switch_session(&touched, "", None, &first, &host.deps), Ok(Switched::AlreadyOn));
        assert_eq!(old.delivered_ids(), vec!["m1"]);
        let verified = host.deps.live.options("sess-1").expect("options");
        assert_eq!(verified.mcp_checked_at.as_deref(), Some("u1"));
        assert!(!options_delta(&touched, &verified).mcp_due);

        let moved = SessionRow { updated_at: Some("u2".to_string()), ..launched };
        let second = vec![message("m2", "sess-1", "2026-10-02T00:00:02Z")];
        assert_eq!(switch_session(&moved, "", None, &second, &host.deps), Ok(Switched::Moved));
        assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
        assert_eq!(
            procedures(&requests),
            vec![
                "sessions.skillPicks",
                "sessions.skillPicks",
                "sessions.brief",
                "mcpServers.resolveForLaunch",
                "skills.resolveForLaunch",
                "sessions.report",
            ]
        );
    }

    /// EXP-1280: plan mode is Exponential's flag, so the engine's own mode
    /// never moves the row: a run reading Build under a planning row plans
    /// nothing and reports nothing (only a person's pick switches it).
    #[test]
    fn the_engines_plan_mode_never_writes_the_row() {
        let dir = temp_dir("pickup-agent-plan");
        let (base, requests) = canned_server_recording(vec![(200, REPORT_OK.to_string())]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let planning = SessionRow {
            plan_mode: true,
            updated_at: Some("u1".to_string()),
            ..session("sess-1", "idle", DEV, "t")
        };
        host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));
        host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&planning, Some(Vec::new()))));
        let pass = |row: &SessionRow| {
            host.deps.live.settle_options(std::slice::from_ref(row));
            plan(PickupInput {
                device_id: DEV,
                sessions: std::slice::from_ref(row),
                messages: &[],
                live: &host.deps.live.live_views(),
                in_flight: &HashSet::new(),
                revive_held: &HashSet::new(),
                wall_due: &HashSet::new(),
                moves: &[],
                member_inputs: &MemberInputs::default(),
            })
        };
        *host.engine.mode.lock().unwrap() = Some(false);
        assert!(pass(&planning).is_empty());
        assert!(procedures(&requests).is_empty(), "no sessions.report");
        // A person's pick still switches it.
        let off = SessionRow { plan_mode: false, updated_at: Some("u2".to_string()), ..planning };
        assert!(matches!(pass(&off).as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()));
        assert_eq!(switch_session(&off, "", None, &[], &host.deps), Ok(Switched::AlreadyOn));
        assert_eq!(*host.engine.plan_switches.lock().unwrap(), vec![false]);
        assert!(procedures(&requests).is_empty());
    }

    /// EXP-1280: a card the session posted through a tool, answered.
    fn tool_card(id: &str, session_id: &str, card: serde_json::Value) -> MessageRow {
        MessageRow {
            author_kind: Some("agent".to_string()),
            author_session_id: Some(session_id.to_string()),
            body: Some(String::new()),
            card: Some(card),
            answered_at: Some("2026-10-02T00:00:05Z".to_string()),
            ..message(id, session_id, "2026-10-02T00:00:00Z")
        }
    }

    fn approved_plan() -> serde_json::Value {
        serde_json::json!({"kind": "plan", "plan": "1. One", "decision": "approved", "fresh": false})
    }

    /// EXP-1280: an answered tool-posted card of a live session is the
    /// agent's next turn ([`PickupAction::DeliverAnswer`], the fixture's
    /// answer text); an engine card (`questionId`), an unanswered, consumed,
    /// handed or open one, and another session's card are not.
    #[test]
    fn an_answered_tool_card_is_delivered_as_the_next_turn() {
        // #EXP-2324: an answer's pictures and files end its text (the
        // engine localizes them like a message's), the fresh one's too.
        let shot = serde_json::json!([{"id": "11111111-2222-3333-4444-555555555555", "name": "a.png", "image": true}]);
        let fresh = serde_json::json!({"kind": "plan", "plan": "1. One", "decision": "approved", "fresh": true, "answerAttachments": shot});
        let rejected = serde_json::json!({"kind": "plan", "plan": "1.", "decision": "rejected", "feedback": "Smaller."});
        let question = serde_json::json!({"kind": "question", "question": "Which?", "options": ["a"], "answers": ["a"]});
        let mut engine_card = tool_card("e1", "l1", question.clone());
        engine_card.card.as_mut().unwrap()["questionId"] = serde_json::json!("q-9");
        let mut unanswered = tool_card("u1", "l1", question.clone());
        unanswered.answered_at = None;
        // Another session's card is ITS input (a child asking), never a
        // tool card of this one.
        let mut foreign = tool_card("x1", "l1", question.clone());
        foreign.author_session_id = Some("other".to_string());
        assert!(!is_answered_tool_card(&foreign) && is_pending_input(&foreign));
        let messages = vec![
            tool_card("p1", "l1", approved_plan()),
            tool_card("p2", "l2", fresh),
            tool_card("p3", "l3", rejected),
            tool_card("q1", "l4", question),
            engine_card,
            unanswered,
            consumed(tool_card("c1", "l1", approved_plan())),
            tool_card("h1", "l1", approved_plan()),
        ];
        let sessions: Vec<SessionRow> =
            ["l1", "l2", "l3", "l4"].iter().map(|id| session(id, "idle", DEV, "t")).collect();
        let actions = Pass::new(sessions, messages)
            .live("l1", handed(&["h1"]))
            .live("l2", LiveView::default())
            .live("l3", LiveView::default())
            .live("l4", LiveView::default())
            .run();
        let delivered: Vec<(String, String, bool, bool)> = actions
            .iter()
            .filter_map(|action| match action {
                PickupAction::DeliverAnswer { message_id, text, approved, fresh, .. } => {
                    Some((message_id.clone(), text.clone(), *approved, *fresh))
                }
                _ => None,
            })
            .collect();
        assert_eq!(actions.len(), delivered.len(), "{actions:?}");
        assert_eq!(
            delivered,
            vec![
                ("p1".to_string(), "Plan approved. Go ahead.".to_string(), true, false),
                (
                    "p2".to_string(),
                    "Plan approved. Implement the following plan:\n\n1. One\n\n![image](/api/attachments/11111111-2222-3333-4444-555555555555)".to_string(),
                    true,
                    true
                ),
                ("p3".to_string(), "Plan not approved. Keep planning.\n\nFeedback: Smaller.".to_string(), false, false),
                ("q1".to_string(), "Answer to \"Which?\": a".to_string(), false, false),
            ]
        );
    }

    /// EXP-1280: the server flips `plan_mode` off on approval; when that row
    /// lands in the same pass as the approved card, the flip is the
    /// approval (delivered silently), never a person's switch. Executing it
    /// honors `plan_mode = false`, marks the card handed (delivered once)
    /// and hands the engine the answer.
    #[test]
    fn an_approval_leaves_plan_mode_silently() {
        let dir = temp_dir("pickup-approval");
        let (base, _requests) = canned_server_recording(vec![]);
        let host = host(&base, &dir.0, |_| {});
        let planning = SessionRow { plan_mode: true, ..session("sess-1", "idle", DEV, "t") };
        host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));
        host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&planning, Some(Vec::new()))));
        let flipped = SessionRow { plan_mode: false, ..planning.clone() };
        let card = tool_card("p1", "sess-1", approved_plan());
        let pass = |row: &SessionRow, messages: &[MessageRow]| {
            plan(PickupInput {
                device_id: DEV,
                sessions: std::slice::from_ref(row),
                messages,
                live: &host.deps.live.live_views(),
                in_flight: &HashSet::new(),
                revive_held: &HashSet::new(),
                wall_due: &HashSet::new(),
                moves: &[],
                member_inputs: &MemberInputs::default(),
            })
        };
        let actions = pass(&flipped, std::slice::from_ref(&card));
        assert!(matches!(actions.as_slice(), [PickupAction::DeliverAnswer { approved: true, .. }]), "{actions:?}");
        execute(&actions[0], &host.deps).unwrap();
        assert_eq!(
            *host.engine.answered.lock().unwrap(),
            vec![("p1".to_string(), "Plan approved. Go ahead.".to_string(), true, false)]
        );
        assert!(host.engine.plan_switches.lock().unwrap().is_empty(), "no person's switch, no steered line");
        assert!(!host.deps.live.options("sess-1").unwrap().plan_mode);
        // Delivered once; the flipped row is no switch either.
        assert!(pass(&flipped, std::slice::from_ref(&card)).is_empty());
        // The card landed BEFORE the session row: the stale planning row is
        // no person's switch back until a row echoes the flip.
        let stale = pass(&planning, std::slice::from_ref(&card));
        assert!(stale.is_empty(), "stale until echoed: {stale:?}");
        host.deps.live.settle_options(std::slice::from_ref(&flipped));
        assert!(host.deps.live.options("sess-1").unwrap().plan_approved.is_none());
        let picked = SessionRow { plan_mode: true, ..flipped };
        assert!(matches!(
            pass(&picked, std::slice::from_ref(&card)).as_slice(),
            [PickupAction::Switch { account, .. }] if account.is_empty()
        ));
    }

    /// EXP-1280: the session row and the card reach the device through
    /// separate shapes. A row already flipped `plan_mode=false` while the
    /// session's own plan card is still unanswered (or answered and not
    /// handed yet) is the server's approval on its way, never a person's
    /// switch: no Switch (no "Plan mode is off: go ahead." turn of its own),
    /// and the answered card arriving next is delivered as the approval. A
    /// question card, a consumed card or an engine's card holds nothing; an
    /// ON-flip is a person's even with a plan card open.
    #[test]
    fn a_plan_mode_off_flip_waits_for_the_plan_card_it_belongs_to() {
        let planning = SessionRow { plan_mode: true, ..session("sess-1", "idle", DEV, "t") };
        let flipped = SessionRow { plan_mode: false, ..planning.clone() };
        let view = LiveView { options: Some(LaunchedOptions::of(&planning, Some(Vec::new()))), ..LiveView::default() };
        let mut open = tool_card("p1", "sess-1", serde_json::json!({"kind": "plan", "plan": "1. One"}));
        open.answered_at = None;
        // The flipped row lands first: held, nothing steered.
        let first = Pass::new(vec![flipped.clone()], vec![open.clone()]).live("sess-1", view.clone()).run();
        assert!(first.is_empty(), "held for the card: {first:?}");
        // The card lands answered: the approval, delivered silently.
        let next =
            Pass::new(vec![flipped.clone()], vec![tool_card("p1", "sess-1", approved_plan())]).live("sess-1", view.clone()).run();
        assert!(matches!(next.as_slice(), [PickupAction::DeliverAnswer { approved: true, .. }]), "{next:?}");
        // A rejection not handed yet holds it too: the row is no person's
        // word until the card is consumed.
        let rejected = tool_card(
            "p1",
            "sess-1",
            serde_json::json!({"kind": "plan", "plan": "1.", "decision": "rejected", "feedback": "Smaller."}),
        );
        let held = Pass::new(vec![flipped.clone()], vec![rejected]).live("sess-1", view.clone()).run();
        assert!(matches!(held.as_slice(), [PickupAction::DeliverAnswer { approved: false, .. }]), "{held:?}");
        // No open plan card of its own: a person's switch, as before.
        let mut question =
            tool_card("q1", "sess-1", serde_json::json!({"kind": "question", "question": "Which?", "options": ["a"]}));
        question.answered_at = None;
        let mut engines = open.clone();
        engines.id = "e1".to_string();
        engines.card.as_mut().unwrap()["questionId"] = serde_json::json!("q-9");
        let switched =
            Pass::new(vec![flipped.clone()], vec![question, consumed(open.clone()), engines]).live("sess-1", view.clone()).run();
        assert!(matches!(switched.as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()), "{switched:?}");
        // An ON-flip goes through with the card open.
        let mut off = view.clone();
        off.options.as_mut().unwrap().plan_mode = false;
        let on = Pass::new(vec![planning.clone()], vec![open]).live("sess-1", off).run();
        assert!(matches!(on.as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()), "{on:?}");
    }

    /// EXP-1280: an answered tool card whose session has no engine here (the
    /// host restarted while the card waited) wakes it: a Resume seeded with
    /// the answer text.
    #[test]
    fn an_answered_tool_card_resumes_a_session_without_an_engine() {
        let actions = Pass::new(
            vec![session("s1", "idle", DEV, "t")],
            vec![tool_card("p1", "s1", approved_plan())],
        )
        .run();
        match actions.as_slice() {
            [PickupAction::Resume { session, messages }] => {
                assert_eq!(session.id, "s1");
                assert_eq!(messages.len(), 1);
                assert_eq!(messages[0].id, "p1");
                assert_eq!(messages[0].body.as_deref(), Some("Plan approved. Go ahead."));
            }
            other => panic!("{other:?}"),
        }
    }

    /// #EXP-1561: a DISMISSED tool card reaches the agent as its dismissed
    /// line (plan-card.json `answerText.dismissedPlan` / `dismissedQuestion`):
    /// never an approval, never fresh.
    #[test]
    fn a_dismissed_tool_card_is_delivered_as_its_dismissed_line() {
        let plan = serde_json::json!({"kind": "plan", "plan": "1. One", "decision": "dismissed", "fresh": false, "dismissed": true});
        let question = serde_json::json!({"kind": "question", "question": "Which?", "options": ["A"], "dismissed": true});
        assert!(is_answered_tool_card(&tool_card("p1", "l1", plan.clone())));
        assert!(!card_approved(&plan) && !card_fresh(&plan));
        let actions = Pass::new(
            vec![session("l1", "idle", DEV, "t")],
            vec![tool_card("p1", "l1", plan), tool_card("q1", "l1", question)],
        )
        .live("l1", LiveView::default())
        .run();
        let delivered: Vec<(&str, &str, bool, bool)> = actions
            .iter()
            .filter_map(|action| match action {
                PickupAction::DeliverAnswer { message_id, text, approved, fresh, .. } => {
                    Some((message_id.as_str(), text.as_str(), *approved, *fresh))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            delivered,
            vec![
                ("p1", "Plan dismissed: it no longer needs a decision. Don't wait for it; carry on.", false, false),
                ("q1", "Dismissed: \"Which?\" no longer needs an answer. Don't wait for it; carry on.", false, false),
            ],
            "{actions:?}"
        );
        let input = api::sessions::AnswerInput { message_id: "q1".into(), dismissed: Some(true), ..Default::default() };
        assert_eq!(sealed_answer(&input), None, "a dismiss re-seals nothing");
    }

    fn superseded_plan() -> serde_json::Value {
        serde_json::json!({"kind": "plan", "plan": "1. Old", "decision": "superseded"})
    }

    /// FEED-140: a plan card the server resolved `superseded` (the agent
    /// posted a newer plan) is never the agent's next turn — not on a live
    /// engine, not as a wake — and holds no plan open; the newer approved
    /// card beside it still delivers.
    #[test]
    fn a_superseded_plan_card_is_never_delivered() {
        let superseded = tool_card("p-old", "l1", superseded_plan());
        assert!(!is_answered_tool_card(&superseded));
        assert!(!is_open_own_plan_card(&superseded));
        assert!(!card_approved(&superseded_plan()) && !card_fresh(&superseded_plan()));

        let live = Pass::new(
            vec![session("l1", "idle", DEV, "t")],
            vec![superseded.clone(), tool_card("p-new", "l1", approved_plan())],
        )
        .live("l1", LiveView::default())
        .run();
        let delivered: Vec<&str> = live
            .iter()
            .filter_map(|action| match action {
                PickupAction::DeliverAnswer { message_id, .. } => Some(message_id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(delivered, vec!["p-new"], "{live:?}");

        let alone = Pass::new(vec![session("l1", "idle", DEV, "t")], vec![superseded.clone()])
            .live("l1", LiveView::default())
            .run();
        assert!(alone.is_empty(), "{alone:?}");

        // No engine here: a superseded card wakes nothing.
        let asleep = Pass::new(vec![session("s1", "idle", DEV, "t")], vec![tool_card("p-old", "s1", superseded_plan())]).run();
        assert!(!asleep.iter().any(|action| matches!(action, PickupAction::Resume { .. })), "{asleep:?}");
    }

    /// FEED-140: an engine-posted plan card (`questionId`, an open ask)
    /// resolved `superseded` is no answer to that ask.
    #[test]
    fn a_superseded_open_card_answers_no_ask() {
        let mut row = tool_card("c1", "s1", superseded_plan());
        row.card.as_mut().unwrap()["questionId"] = serde_json::json!("q-1");
        let view = LiveView {
            open_cards: HashMap::from([("c1".to_string(), "q-1".to_string())]),
            ..LiveView::default()
        };
        let actions = Pass::new(vec![session("s1", "running", DEV, "t")], vec![row]).live("s1", view).run();
        assert!(actions.is_empty(), "{actions:?}");
    }

    /// FEED-129: a Resume carries EVERY pending message (inputs oldest
    /// first, then answered cards), so a wake the host refused for an older
    /// set (`refused_before` memo) is tried again on the next message — the
    /// oldest alone matched the memo forever, and the session never resumed.
    #[test]
    fn a_resume_carries_every_pending_message_so_a_new_one_retries_a_refused_wake() {
        let rows = vec![
            message("m2", "s1", "2026-10-02T00:00:02Z"),
            tool_card("p1", "s1", approved_plan()),
            message("m1", "s1", "2026-10-02T00:00:01Z"),
        ];
        let actions = Pass::new(vec![session("s1", "idle", DEV, "t")], rows.clone()).run();
        let ids: Vec<&str> = match actions.as_slice() {
            [PickupAction::Resume { session, messages }] if session.id == "s1" => {
                messages.iter().map(|m| m.id.as_str()).collect()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(ids, vec!["m1", "m2", "p1"]);

        // The memo the host keeps: refused for {m1}, a wake for {m1, m2} is
        // not "refused before" — the new message gets its attempt.
        let live = LiveRegistry::default();
        live.note_refused("s1", &[&rows[2]], "why");
        assert!(live.refused_before("s1", &[&rows[2]]));
        assert!(!live.refused_before("s1", &[&rows[2], &rows[0]]));
    }

    /// #EXP-2081: the backoff of a refused wake has run out.
    fn expire_refusal_backoff(live: &LiveRegistry, session_id: &str) {
        locked(&live.refused).get_mut(session_id).unwrap().retry_at = std::time::Instant::now();
    }

    /// #EXP-2081: a refusal the person has to act on (here: an agent's tree
    /// with no team to scope its key to) ANSWERS the pending messages: they
    /// are consumed after the refusal reply, like a failed start's, so no
    /// client reads them "Sending" for ever. The next message tries again
    /// and is answered (and consumed) in turn.
    #[test]
    fn a_wake_refused_for_good_consumes_the_messages_it_answered() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-refused-for-good");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
            (200, CONSUME_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
            (200, CONSUME_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let row = SessionRow { team_id: None, ..agent("agent-1", "idle") };
        let rows = vec![message("m1", "agent-1", "2026-10-02T00:00:01Z")];
        assert_eq!(resume_session(&row, &rows, &host.deps), Ok(Vec::new()));
        assert_eq!(
            procedures(&requests),
            vec!["sessions.brief", "sessions.reply", "sessions.report", "sessions.consume"]
        );
        {
            let requests = requests.lock().unwrap();
            assert!(requests[1].contains("its team is unknown"), "{}", requests[1]);
            assert!(requests[2].ends_with(r#"{"sessionId":"agent-1","status":"idle","busy":false,"deviceId":"dev-1"}"#), "{}", requests[2]);
            assert!(requests[3].contains(r#""messageIds":["m1"]"#), "{}", requests[3]);
        }
        // A pass before the consume synced: nothing is tried or said again.
        assert_eq!(resume_session(&row, &rows, &host.deps), Ok(Vec::new()));
        assert_eq!(requests.lock().unwrap().len(), 4);
        // The next message gets its own attempt, answer and consume.
        let rows = vec![rows[0].clone(), message("m2", "agent-1", "2026-10-02T00:00:02Z")];
        assert_eq!(resume_session(&row, &rows, &host.deps), Ok(Vec::new()));
        assert_eq!(procedures(&requests)[4..], ["sessions.brief", "sessions.reply", "sessions.report", "sessions.consume"]);
        let consumed = requests.lock().unwrap()[7].clone();
        assert!(consumed.contains(r#""messageIds":["m2"]"#), "{consumed}");
        assert!(host.spawned.lock().unwrap().is_empty());
    }

    /// #EXP-2081: a refusal whose cause can pass by itself (here: the
    /// device cannot run the engine yet) keeps the messages pending, is
    /// said ONCE, and is tried again on a backoff with NO new message: a
    /// retry refused the same way stays quiet, and once the cause is gone
    /// the same messages wake the session.
    #[test]
    fn a_wake_refused_for_a_passing_cause_is_retried_on_a_backoff_without_a_new_message() {
        let _serial = crate::sealing::test_support::serial();
        let _plain = crate::sealing::test_support::allow_plain();
        let dir = temp_dir("pickup-refused-retry");
        let (base, requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, REPLY_OK.to_string()),
            (200, REPORT_OK.to_string()),
            (200, BRIEF_OK.to_string()),
        ]);
        let not_ready = host(&base, &dir.0, |coding| coding.acp_available = false);
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let row = session("sess-1", "idle", DEV, "t");
        let rows = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        let refused = resume_session(&row, &rows, &not_ready.deps);
        assert!(matches!(&refused, Err(WakeError::Other(reason)) if reason.contains("cannot run a session")), "{refused:?}");
        // Said and idled; the messages stay pending (no consume).
        assert_eq!(procedures(&requests), vec!["sessions.brief", "sessions.reply", "sessions.report"]);
        // Inside the backoff nothing is tried.
        let held = resume_session(&row, &rows, &not_ready.deps);
        assert_eq!(held, Err(WakeError::Backoff));
        assert_eq!(requests.lock().unwrap().len(), 3);
        // The backoff ran out, the cause is still there: tried, not said again.
        expire_refusal_backoff(&not_ready.deps.live, "sess-1");
        assert!(resume_session(&row, &rows, &not_ready.deps).is_err());
        assert_eq!(procedures(&requests), vec!["sessions.brief", "sessions.reply", "sessions.report", "sessions.brief"]);
        assert!(resume_session(&row, &rows, &not_ready.deps).is_err(), "the second refusal backs off again, for longer");
        assert_eq!(requests.lock().unwrap().len(), 4);
        // The cause is gone (the same registry, a device that can run it).
        let base = canned_server(vec![(200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
        let mut ready = host(&base, &dir.0, |_| {});
        ready.deps.live = Arc::clone(&not_ready.deps.live);
        expire_refusal_backoff(&ready.deps.live, "sess-1");
        assert_eq!(resume_session(&row, &rows, &ready.deps).unwrap(), vec!["m1"]);
        assert_eq!(ready.spawned.lock().unwrap().len(), 1);
        assert!(locked(&ready.deps.live.refused).is_empty(), "an engine came up: nothing is remembered");
    }

    /// #EXP-2081: the memo's schedule: 30 s, doubling, at most 10 min; the
    /// same reason counts as said only while its memo stands.
    #[test]
    fn a_refused_set_backs_off_longer_each_time() {
        let secs = |attempts| refusal_backoff(attempts).as_secs();
        assert_eq!([secs(1), secs(2), secs(3), secs(5), secs(6), secs(40)], [30, 60, 120, 480, 600, 600]);
        let live = LiveRegistry::default();
        let m1 = message("m1", "s1", "t");
        assert!(!live.refusal_said("s1", "why"));
        live.note_refused("s1", &[&m1], "why");
        live.note_refused("s1", &[&m1], "why");
        assert_eq!(locked(&live.refused)["s1"].attempts, 2);
        assert!(live.refusal_said("s1", "why") && !live.refusal_said("s1", "another reason"));
        // A new message drops the memo: tried and explained afresh.
        let m2 = message("m2", "s1", "t");
        assert!(!live.refused_before("s1", &[&m1, &m2]));
        assert!(!live.refusal_said("s1", "why"));
    }

    /// A reported value keeps the OLD value stale only until it is echoed
    /// or [`REPORT_ECHO_WAIT`] passed; the reported value itself and an
    /// absent report are never stale.
    #[test]
    fn a_report_keeps_the_old_value_stale_until_echoed_or_timed_out() {
        let now = std::time::Instant::now();
        assert!(report_unechoed(Some(&(false, now)), &true));
        assert!(!report_unechoed(Some(&(false, now)), &false));
        assert!(!report_unechoed::<bool>(None, &true));
        assert!(report_unechoed(Some(&("haiku".to_string(), now)), &"opus".to_string()));
        if let Some(long_ago) = now.checked_sub(REPORT_ECHO_WAIT + std::time::Duration::from_secs(1)) {
            assert!(!report_unechoed(Some(&(false, long_ago)), &true), "past the wait the row speaks");
        }
        let mut options = LaunchedOptions::of(&session("s1", "idle", DEV, "t"), None);
        options.model_reported = Some(("haiku".to_string(), now));
        let stale = SessionRow { model: Some("opus".to_string()), ..session("s1", "idle", DEV, "t") };
        assert_eq!(options_delta(&stale, &options), OptionsDelta::default());
        options.settle_reports(&stale);
        assert!(options.model_reported.is_some(), "no echo yet");
        let echo = SessionRow { model: Some("haiku".to_string()), ..session("s1", "idle", DEV, "t") };
        options.settle_reports(&echo);
        assert!(options.model_reported.is_none());
    }

    /// The model follows either path: a person's `sessions.configure
    /// {model}` switches the live run at once (no restart), and the agent's
    /// own `/model` is written back onto the row (so a resume launches on
    /// it) — the stale pre-report row moving nothing, a model outside the
    /// agent's vocabulary never written.
    #[test]
    fn the_model_follows_the_row_and_the_agent() {
        let dir = temp_dir("pickup-model");
        let (base, requests) = canned_server_recording(vec![(200, REPORT_OK.to_string())]);
        let host = host(&base, &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        let launched = SessionRow {
            model: Some("opus".to_string()),
            updated_at: Some("u1".to_string()),
            ..session("sess-1", "idle", DEV, "t")
        };
        host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));
        host.deps.live.set_options(
            "sess-1",
            Some(LaunchedOptions::of(&launched, Some(Vec::new())).for_agent(CodingAgent::Claude)),
        );
        *host.engine.model.lock().unwrap() = Some("opus".to_string());
        let pass = |row: &SessionRow| {
            host.deps.live.settle_options(std::slice::from_ref(row));
            plan(PickupInput {
                device_id: DEV,
                sessions: std::slice::from_ref(row),
                messages: &[],
                live: &host.deps.live.live_views(),
                in_flight: &HashSet::new(),
                revive_held: &HashSet::new(),
                wall_due: &HashSet::new(),
                moves: &[],
                member_inputs: &MemberInputs::default(),
            })
        };
        assert!(pass(&launched).is_empty());

        // A person picks sonnet: switched live, no restart, no request.
        let picked = SessionRow { model: Some("sonnet".to_string()), updated_at: Some("u2".to_string()), ..launched.clone() };
        assert!(matches!(pass(&picked).as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()));
        assert_eq!(switch_session(&picked, "", None, &[], &host.deps), Ok(Switched::AlreadyOn));
        assert_eq!(*host.engine.model_switches.lock().unwrap(), vec!["sonnet".to_string()]);
        assert!(host.spawned.lock().unwrap().is_empty());
        assert!(procedures(&requests).is_empty());
        assert!(pass(&picked).is_empty());

        // The agent's own `/model haiku`: written back, honored.
        *host.engine.model.lock().unwrap() = Some("haiku".to_string());
        assert!(matches!(pass(&picked).as_slice(), [PickupAction::Switch { .. }]));
        assert_eq!(switch_session(&picked, "", None, &[], &host.deps), Ok(Switched::AlreadyOn));
        assert_eq!(procedures(&requests), vec!["sessions.report"]);
        let report = requests.lock().unwrap()[0].clone();
        assert!(report.ends_with(r#"{"sessionId":"sess-1","model":"haiku"}"#), "{report}");
        assert_eq!(host.engine.model_switches.lock().unwrap().len(), 1, "never switched back");
        assert!(pass(&picked).is_empty(), "the stale row moves nothing");
        let echoed = SessionRow { model: Some("haiku".to_string()), updated_at: Some("u3".to_string()), ..picked };
        assert!(pass(&echoed).is_empty());

        // A model id outside the vocabulary is never written back.
        *host.engine.model.lock().unwrap() = Some("claude-opus-4-1-20250805".to_string());
        assert!(pass(&echoed).is_empty());
    }

    /// EXP-1281: a person's `/model` typed into a walled run, then an account
    /// switch before the row echoes it — the resumed run keeps the person's
    /// model (never the stale row's, never the launch's), and so does the
    /// run record a later wake falls back to.
    #[test]
    fn an_account_switch_keeps_the_model_the_run_is_on() {
        let dir = temp_dir("pickup-switch-model");
        let (base, requests) = canned_server_recording(vec![
            (200, REPORT_OK.to_string()),
            (200, REPORT_OK.to_string()),
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
        let mut on_a = record(&dir.0, "sess-1");
        on_a.set_account(Some(crate::test_support::TEST_PROFILE));
        on_a.model = "sonnet".to_string();
        crate::run_registry::record(&dir.0, on_a);
        let launched = SessionRow {
            model: Some("sonnet".to_string()),
            updated_at: Some("u1".to_string()),
            ..on_account(session("sess-1", "idle", DEV, "t"), crate::test_support::TEST_PROFILE)
        };
        let old = Arc::new(FakeEngine::default());
        host.deps.live.insert_for(
            "sess-1",
            old.clone(),
            None,
            Some(crate::test_support::TEST_PROFILE.to_string()),
        );
        host.deps.live.set_options(
            "sess-1",
            Some(LaunchedOptions::of(&launched, Some(Vec::new())).for_agent(CodingAgent::Claude)),
        );
        // The person's `/model opus`, not on the row yet.
        *old.model.lock().unwrap() = Some("opus".to_string());
        let switched = SessionRow { updated_at: Some("u2".to_string()), ..on_account(launched, &target.id) };

        assert_eq!(switch_session(&switched, &target.id, Some("moved"), &[], &host.deps), Ok(Switched::Moved));
        let launched = host.launched.lock().unwrap().clone();
        assert_eq!(launched.last().map(|options| options.model.as_str()), Some("opus"));
        assert_eq!(crate::run_registry::get(&dir.0, "sess-1").expect("record").model, "opus");
        let first = requests.lock().unwrap()[0].clone();
        assert!(first.ends_with(r#"{"sessionId":"sess-1","model":"opus"}"#), "{first}");
        // The stale row (still sonnet) never switches the new run back.
        let options = host.deps.live.options("sess-1").expect("options");
        assert_eq!(options.model.as_deref(), Some("opus"));
        assert_eq!(options_delta(&switched, &options).model, None);
    }

    /// EXP-1401: a rate-limit model wall the server clears by moving the
    /// row's model (`blocked` → null, `model` → the new pick) carries the
    /// messages queued behind it: a live engine gets a reconfigure Switch
    /// with every pending message (the switch moves the model live and
    /// hands them, oldest first); a row with no engine here gets a Resume
    /// with all of them.
    #[test]
    fn a_cleared_model_wall_hands_the_queued_messages() {
        let walled = SessionRow {
            model: Some("opus".to_string()),
            updated_at: Some("u1".to_string()),
            blocked: Some(serde_json::json!({"kind": "rate_limit", "model": "opus"})),
            ..session("sess-1", SESSION_STATUS_IDLE, DEV, "2026-10-01T00:00:00Z")
        };
        let cleared = SessionRow {
            model: Some("sonnet".to_string()),
            updated_at: Some("u2".to_string()),
            blocked: Some(serde_json::Value::Null),
            ..walled.clone()
        };
        let queued = vec![
            message("m2", "sess-1", "2026-10-02T00:00:02Z"),
            message("m1", "sess-1", "2026-10-02T00:00:01Z"),
        ];
        let ids = |messages: &[MessageRow]| messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        let view = LiveView {
            row_account: Some(String::new()),
            options: Some(LaunchedOptions::of(&walled, Some(Vec::new())).for_agent(CodingAgent::Claude)),
            agent_model: Some("opus".to_string()),
            ..LiveView::default()
        };

        // Live engine: one reconfigure carrying both messages, no delivery
        // racing it.
        let actions = Pass::new(vec![cleared.clone()], queued.clone()).live("sess-1", view.clone()).run();
        match actions.as_slice() {
            [PickupAction::Switch { session, account, messages }] => {
                assert_eq!(session.id, "sess-1");
                assert!(account.is_empty(), "a reconfigure, not an account move");
                assert_eq!(ids(messages), vec!["m1", "m2"]);
            }
            other => panic!("expected one Switch, got {other:?}"),
        }

        // No engine here (the walled run exited): a Resume with both.
        let actions = Pass::new(vec![cleared.clone()], queued.clone()).run();
        match actions.as_slice() {
            [PickupAction::Resume { session, messages }] => {
                assert_eq!(session.id, "sess-1");
                assert_eq!(ids(messages), vec!["m1", "m2"]);
            }
            other => panic!("expected one Resume, got {other:?}"),
        }

        // The switch itself: the model moves live, both messages are handed
        // in order, nothing relaunches.
        let dir = temp_dir("pickup-model-wall");
        let host = host("http://127.0.0.1:9", &dir.0, |_| {});
        crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
        host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));
        host.deps.live.set_options("sess-1", view.options.clone());
        *host.engine.model.lock().unwrap() = Some("opus".to_string());
        let Some(PickupAction::Switch { messages, .. }) = Pass::new(vec![cleared.clone()], queued.clone())
            .live("sess-1", host.deps.live.live_views().remove("sess-1").unwrap())
            .run()
            .into_iter()
            .next()
        else {
            panic!("expected a Switch");
        };
        assert_eq!(switch_session(&cleared, "", None, &messages, &host.deps), Ok(Switched::AlreadyOn));
        assert_eq!(*host.engine.model_switches.lock().unwrap(), vec!["sonnet".to_string()]);
        assert_eq!(host.engine.delivered_ids(), vec!["m1", "m2"]);
        assert!(host.spawned.lock().unwrap().is_empty());
        // Handed: the next pass plans nothing more for them.
        let after = Pass::new(vec![cleared], queued)
            .live("sess-1", host.deps.live.live_views().remove("sess-1").unwrap())
            .run();
        assert!(after.is_empty(), "{after:?}");
    }

    // ---- EXP-1252: a row naming another device releases its engine ----

    #[test]
    fn a_live_engine_whose_row_names_another_device_is_released_never_killed() {
        let pass = Pass::new(
            vec![
                session("s1", "queued", "dev-2", "2026-10-01T00:00:00Z"),
                session("s2", "ended", "dev-2", "2026-10-01T00:00:00Z"),
            ],
            vec![message("m1", "s1", "2026-10-02T00:00:01Z")],
        )
        .live("s1", LiveView::default())
        .live("s2", LiveView::default());
        assert_eq!(
            pass.run(),
            vec![
                PickupAction::Release { session_id: "s1".to_string() },
                PickupAction::Release { session_id: "s2".to_string() },
            ]
        );
    }

    /// #EXP-1909: a Kill or a Release whose engine is still running (a live
    /// turn gets `steer::STOP_GRACE`) keeps the entry and its claim until the
    /// engine is done. A row revived meanwhile starts nothing and hands the
    /// dying engine nothing: no second engine beside the first.
    #[test]
    fn a_killed_engine_keeps_its_entry_and_claim_until_it_is_done() {
        for (action, outcome) in [
            (PickupAction::Kill { session_id: "s1".to_string() }, KILL_OUTCOME),
            (PickupAction::Release { session_id: "s1".to_string() }, RELEASED_OUTCOME),
        ] {
            let dir = temp_dir("pickup-ending");
            let host = host("http://127.0.0.1:9", &dir.0, |_| {});
            let engine = Arc::new(FakeEngine::default());
            engine.lingers.store(true, Ordering::SeqCst);
            let claim = ClaimLock::try_acquire(&dir.0, "s1").unwrap();
            assert!(claim.is_some());
            host.deps.live.insert("s1", engine.clone(), claim);
            execute(&action, &host.deps).unwrap();
            execute(&action, &host.deps).unwrap();
            assert_eq!(*engine.killed.lock().unwrap(), Some(outcome));
            assert_eq!(engine.kills.load(Ordering::SeqCst), 1, "asked once");
            assert!(host.deps.live.contains_live("s1"), "the engine still runs: its entry stays");
            assert!(ClaimLock::try_acquire(&dir.0, "s1").unwrap().is_none(), "and so does its claim");

            // The row is revived in place with a new message.
            let sessions = vec![session("s1", "idle", DEV, "2026-10-01T00:00:00Z")];
            let messages = vec![message("m1", "s1", "2026-10-02T00:00:00Z")];
            let run = |live: &HashMap<String, LiveView>| {
                plan(PickupInput {
                    device_id: DEV,
                    sessions: &sessions,
                    messages: &messages,
                    live,
                    in_flight: &HashSet::new(),
                    revive_held: &HashSet::new(),
                    wall_due: &HashSet::new(),
                    moves: &[],
                    member_inputs: &MemberInputs::default(),
                })
            };
            assert_eq!(run(&host.deps.live.live_views()), Vec::new(), "nothing while it ends");
            assert!(host.deps.live.release_idle(std::time::Instant::now(), std::time::Duration::ZERO).is_empty());

            engine.done.store(true, Ordering::SeqCst);
            assert_eq!(host.deps.live.prune(), vec!["s1".to_string()]);
            assert!(ClaimLock::try_acquire(&dir.0, "s1").unwrap().is_some());
            assert!(matches!(run(&host.deps.live.live_views()).as_slice(), [PickupAction::Resume { .. }]));
        }
    }

    #[test]
    fn release_kills_the_engine_with_the_released_outcome() {
        let dir = temp_dir("pickup-release");
        let host = host("http://127.0.0.1:9", &dir.0, |_| {});
        let engine = Arc::new(FakeEngine::default());
        host.deps.live.insert("s1", engine.clone(), None);
        execute(&PickupAction::Release { session_id: "s1".to_string() }, &host.deps).unwrap();
        assert_eq!(*engine.killed.lock().unwrap(), Some(RELEASED_OUTCOME));
        assert!(host.deps.live.get("s1").is_none());
    }

    /// #EDE-97 (`clearTree.claimCases`): at its claim the device keys a
    /// keyless root and re-seals the session's plaintext first message
    /// (`sessions.resealTarget` -> `sessions.reseal`, the body sealed to the
    /// tree's key); a clear root is never keyed nor re-sealed.
    #[test]
    fn a_claim_keys_the_root_and_reseals_its_plaintext_first_message() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        let fake = test_support::install_fake();
        let (base, requests) = canned_server_recording(vec![
            (200, r#"{"result":{"data":{"messageId":"m-first","body":"Review the login page."}}}"#.to_string()),
            (200, r#"{"result":{"data":{"txid":"3"}}}"#.to_string()),
        ]);
        let trpc = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
        let row = SessionRow { root_id: Some("rs-root".into()), ..session("rs-root", "queued", DEV, "2026-10-01T00:00:00Z") };
        key_and_reseal_at_claim(&trpc, &row, DEV);
        assert_eq!(fake.created.lock().unwrap().as_slice(), ["rs-root"]);
        assert_eq!(procedures(&requests), vec!["sessions.resealTarget", "sessions.reseal"]);
        let reseal = requests.lock().unwrap()[1].clone();
        assert!(reseal.contains(r#""messageId":"m-first""#) && reseal.contains(r#""deviceId":"dev-1""#), "{reseal}");
        assert!(!reseal.contains("Review the login page."), "{reseal}");
        let start = reseal.find("exp-sealed:").expect("a body envelope");
        let body = &reseal[start..start + reseal[start..].find('"').unwrap()];
        assert_eq!(sealing::open_body_text("rs-root", body).as_deref(), Some("Review the login page."));

        // A clear root (an outside MCP client's): no key, no re-seal, no call.
        let (base, requests) = canned_server_recording(vec![]);
        let trpc = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
        let clear = SessionRow { root_id: Some("rs-clear".into()), clear_tree: true, ..session("rs-clear", "queued", DEV, "2026-10-01T00:00:00Z") };
        key_and_reseal_at_claim(&trpc, &clear, DEV);
        assert_eq!(fake.created.lock().unwrap().as_slice(), ["rs-root"]);
        assert!(requests.lock().unwrap().is_empty());

        // Nothing to re-seal: one query, no write.
        let (base, requests) = canned_server_recording(vec![(200, r#"{"result":{"data":null}}"#.to_string())]);
        let trpc = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
        key_and_reseal_at_claim(&trpc, &row, DEV);
        assert_eq!(procedures(&requests), vec!["sessions.resealTarget"]);
        sealing::uninstall();
    }

    /// #EXP-1959 (b): a daemon boots with a queued trigger session and
    /// claims it before its install registered. The claim waits for the
    /// coming key holder; past the wait its keying and re-seal are HELD,
    /// nothing reaches the server, and the agent's first reply (no holder
    /// yet) fails instead of posting. Once the holder is up, that reply's
    /// seal runs the held work FIRST: the root is keyed, the plaintext first
    /// message re-sealed (`sessions.resealTarget` -> `sessions.reseal`),
    /// then the reply is sealed to the same key.
    #[test]
    fn a_claim_before_the_key_holder_registers_reseals_before_the_first_reply() {
        use crate::sealing::{self, test_support, SealError};
        let _serial = test_support::serial();
        sealing::uninstall();
        sealing::expect_service(true);
        sealing::set_service_wait(std::time::Duration::from_millis(60));
        const ROOT: &str = "3c9e2f71-5a0b-4d8e-b6c4-17f2a9e0d853";
        let (base, requests) = canned_server_recording(vec![
            (200, r#"{"result":{"data":{"messageId":"0b7d4e2a-91c3-4f6e-a8d5-2e6f1c9b7a04","body":"Triage the new issues on the board."}}}"#.to_string()),
            (200, r#"{"result":{"data":{"txid":"41"}}}"#.to_string()),
        ]);
        let trpc = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
        let row = SessionRow { root_id: Some(ROOT.into()), ..session(ROOT, "queued", DEV, "2026-11-18T07:00:00Z") };

        key_and_reseal_at_claim(&trpc, &row, DEV);
        assert!(sealing::claim_held(ROOT));
        assert!(requests.lock().unwrap().is_empty());
        assert_eq!(sealing::seal_body_for_session(ROOT, "Labelled 3 issues."), Err(SealError::NotReady));
        assert!(sealing::claim_held(ROOT) && requests.lock().unwrap().is_empty());

        // The late holder registers.
        let fake = test_support::install_fake();
        fake.roots.lock().unwrap().insert(ROOT.into(), ROOT.into());
        let reply = sealing::seal_body_for_session(ROOT, "Labelled 3 issues.").unwrap();
        assert!(!sealing::claim_held(ROOT));
        assert_eq!(fake.created.lock().unwrap().as_slice(), [ROOT]);
        assert_eq!(procedures(&requests), vec!["sessions.resealTarget", "sessions.reseal"]);
        let reseal = requests.lock().unwrap()[1].clone();
        assert!(!reseal.contains("Triage the new issues"), "{reseal}");
        let start = reseal.find("exp-sealed:").expect("a body envelope");
        let body = &reseal[start..start + reseal[start..].find('"').unwrap()];
        assert_eq!(sealing::open_body_text(ROOT, body).as_deref(), Some("Triage the new issues on the board."));
        assert_eq!(sealing::open_body_text(ROOT, &reply).as_deref(), Some("Labelled 3 issues."));
        // Ran once: the next reply makes no call.
        sealing::seal_body_for_session(ROOT, "Done.").unwrap();
        assert_eq!(requests.lock().unwrap().len(), 2);

        sealing::uninstall();
        sealing::expect_service(false);
        sealing::set_service_wait(sealing::SERVICE_WAIT);
    }

    /// #EXP-1959 (b): a holder that registers within the wait keys and
    /// re-seals at the claim itself; nothing is held.
    #[test]
    fn a_claim_waits_for_a_key_holder_still_coming_up() {
        use crate::sealing::{self, test_support};
        let _serial = test_support::serial();
        sealing::uninstall();
        sealing::expect_service(true);
        sealing::set_service_wait(std::time::Duration::from_secs(10));
        const ROOT: &str = "8e41d0b6-2c7f-4a95-9d13-6b0e5f8c2a77";
        let (base, requests) = canned_server_recording(vec![
            (200, r#"{"result":{"data":{"messageId":"5f2a8c1e-0d4b-4e79-b3a6-91c7e2d0f458","body":"Write the weekly summary."}}}"#.to_string()),
            (200, r#"{"result":{"data":{"txid":"7"}}}"#.to_string()),
        ]);
        let trpc = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
        let row = SessionRow { root_id: Some(ROOT.into()), ..session(ROOT, "queued", DEV, "2026-11-18T07:00:00Z") };
        let holder = std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(200));
            test_support::install_fake()
        });
        key_and_reseal_at_claim(&trpc, &row, DEV);
        let fake = holder.join().unwrap();
        assert!(!sealing::claim_held(ROOT));
        assert_eq!(fake.created.lock().unwrap().as_slice(), [ROOT]);
        assert_eq!(procedures(&requests), vec!["sessions.resealTarget", "sessions.reseal"]);

        sealing::uninstall();
        sealing::expect_service(false);
        sealing::set_service_wait(sealing::SERVICE_WAIT);
    }
}
