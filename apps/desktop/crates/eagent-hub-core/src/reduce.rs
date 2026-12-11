//! `reduce(state, event)`: a pure port of `packages/eagent/src/reduce.ts`,
//! Exponential's server behaviour as a function. No I/O, no clock (the
//! envelope's `at` is now); a refusal leaves the state as it was.

use std::collections::{BTreeMap, HashSet};

use ecore::{is_valid_id, ErrorCode, Failure};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::copy::{self, fill, rules, text};
use crate::js;
use crate::model::*;

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;

type Step<T> = Result<T, Failure>;

fn refuse<T>(code: ErrorCode, message: &str) -> Step<T> {
    Err(Failure::new(code, message))
}

struct Ctx {
    state: HubState,
    effects: Vec<Effect>,
    now: i64,
}

impl Ctx {
    fn row(&self, id: &str) -> &HubSession {
        &self.state.sessions[id]
    }

    fn row_mut(&mut self, id: &str) -> &mut HubSession {
        self.state.sessions.get_mut(id).expect("a known session")
    }
}

// ── shared rules ─────────────────────────────────────────────────────────────

pub fn is_live(session: &HubSession) -> bool {
    session.status != Status::Ended
}

fn is_working(session: &HubSession) -> bool {
    matches!(session.status, Status::Running | Status::Idle)
}

/// #EXP-1731: a row the device writes for a CLI subagent (subagents.json).
pub fn is_subagent(session: &HubSession) -> bool {
    session.subagent_key.is_some()
}

/// A tree's acting agent: its conversation root's agent, else the agent that started it.
pub fn tree_agent_id(root: &HubSession) -> Option<String> {
    root.agent_id.clone().or_else(|| root.started_by_agent_id.clone())
}

/// #EXP-1735: the team LEAD Assistant `row` reports to, or None. `row` works in a team whose lead is another
/// member's Assistant than the one acting for its tree (the Assistant's children and the root sessions it started);
/// never the Assistant's own conversation root, never a team agent's tree, never the lead's own work.
pub fn lead_of(state: &HubState, row: &HubSession) -> Option<String> {
    let lead_id = state.leads.get(&row.team_id)?;
    if state.agents.get(lead_id).map(|a| a.role) != Some(AgentRole::Assistant) {
        return None;
    }
    let root = state.sessions.get(&row.root_id)?;
    let acting = tree_agent_id(root)?;
    if &acting == lead_id || state.agents.get(&acting).map(|a| a.role) != Some(AgentRole::Assistant) {
        return None;
    }
    if row.id == root.id && root.agent_id.as_ref() == Some(&acting) {
        return None;
    }
    Some(lead_id.clone())
}

/// #EXP-1735: the lead's conversation (its root session) a transition of `child` also reaches.
fn lead_listener(state: &HubState, child: &HubSession) -> Option<HubSession> {
    let lead_id = lead_of(state, child)?;
    let conversation = state.sessions.get(&state.agents.get(&lead_id)?.root_session_id)?;
    (is_live(conversation) && conversation.id != child.id).then(|| conversation.clone())
}

/// A reader of `listener` may not see `origin`.
pub fn ask_hidden(listener: &HubSession, origin: &HubSession) -> bool {
    !origin.shared && (listener.shared || listener.user_id != origin.user_id)
}

/// The fields of a root session `reuse_refusal` reads.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReuseRoot {
    pub status: Status,
    pub needs_input: bool,
    pub ended_at: Option<i64>,
    pub last_turn_at: Option<i64>,
    pub last_activity_at: Option<i64>,
    pub updated_at: i64,
}

impl From<&HubSession> for ReuseRoot {
    fn from(row: &HubSession) -> Self {
        Self {
            status: row.status,
            needs_input: row.needs_input,
            ended_at: row.ended_at,
            last_turn_at: row.last_turn_at,
            last_activity_at: row.last_activity_at,
            updated_at: row.updated_at,
        }
    }
}

/// Whether an AGENT's message may reuse this root session: None = reuse, else the reason.
pub fn reuse_refusal(root: &ReuseRoot, children: usize, now: i64, awaits_caller: bool) -> Option<String> {
    if root.needs_input || awaits_caller {
        return None;
    }
    let reuse = &rules().reuse;
    let age = |at: i64| now - at;
    if root.status == Status::Ended && age(root.ended_at.unwrap_or(root.updated_at)) >= reuse.max_ended_hours * HOUR {
        return Some(fill(text(&["reuseEnded"]), &[("hours", &reuse.max_ended_hours.to_string())]));
    }
    if age(root.last_turn_at.or(root.last_activity_at).unwrap_or(root.updated_at)) >= reuse.max_idle_hours * HOUR {
        return Some(fill(text(&["reuseIdle"]), &[("hours", &reuse.max_idle_hours.to_string())]));
    }
    if children >= reuse.max_children {
        return Some(fill(text(&["reuseCrowded"]), &[("children", &children.to_string())]));
    }
    None
}

/// The heartbeat's live list: valid ids only, each once; `dropped` = the invalid entries.
pub fn clean_live_session_ids(ids: &[Value]) -> (Vec<String>, usize) {
    let valid: Vec<&str> = ids.iter().filter_map(Value::as_str).filter(|id| is_valid_id(id)).collect();
    let mut seen = HashSet::new();
    let unique = valid.iter().filter(|id| seen.insert(**id)).map(|id| id.to_string()).collect();
    (unique, ids.len() - valid.len())
}

/// Every session id, oldest first (createdAt, then id).
fn ordered(state: &HubState) -> Vec<String> {
    let mut rows: Vec<&HubSession> = state.sessions.values().collect();
    rows.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
    rows.into_iter().map(|row| row.id.clone()).collect()
}

fn session(state: &HubState, id: Option<&str>) -> Step<HubSession> {
    match id.and_then(|id| state.sessions.get(id)) {
        Some(row) => Ok(row.clone()),
        None => refuse(ErrorCode::NotFound, text(&["notFound"])),
    }
}

fn is_pending_input(message: &HubMessage) -> bool {
    message.author_kind == AuthorKind::User
        || message.author_session_id.as_ref().is_some_and(|author| *author != message.session_id)
}

fn open_cards(state: &HubState, session_id: &str) -> bool {
    state.messages.iter().any(|m| {
        m.session_id == session_id && !m.answered && matches!(m.card, Some(Card::Question { .. } | Card::Plan { .. }))
    })
}

fn blocked_kind(row: &HubSession) -> Option<BlockedKind> {
    row.blocked.as_ref().map(|b| b.kind)
}

/// `blocked` cleared (only a flag of `kind`, when named) and needsInput re-derived from open cards.
fn clear_blocked(ctx: &mut Ctx, id: &str, kind: Option<BlockedKind>) {
    if kind.is_some() && blocked_kind(ctx.row(id)) != kind {
        return;
    }
    let needs_input = open_cards(&ctx.state, id);
    let now = ctx.now;
    let row = ctx.row_mut(id);
    row.blocked = None;
    row.needs_input = needs_input;
    row.updated_at = now;
}

fn interruption(kind: BlockedKind, now: i64, resume: bool, resume_since: Option<i64>) -> Blocked {
    Blocked {
        kind,
        since: now,
        window: Field::Null,
        resets_at: Field::Null,
        resume: Field::Value(resume),
        resume_since: Field::from_option(resume_since),
        extra: Map::new(),
    }
}

fn flag(kind: BlockedKind, now: i64) -> Blocked {
    Blocked {
        kind,
        since: now,
        window: Field::Null,
        resets_at: Field::Null,
        resume: Field::Missing,
        resume_since: Field::Missing,
        extra: Map::new(),
    }
}

struct Post {
    author_kind: AuthorKind,
    author_session_id: Option<String>,
    body: String,
    card: Option<Card>,
    sealed: bool,
    waking: bool,
}

fn post(ctx: &mut Ctx, to: &str, message: Post) -> String {
    ctx.state.seq += 1;
    let id = format!("m{}", ctx.state.seq);
    ctx.state.messages.push(HubMessage {
        id: id.clone(),
        session_id: to.to_string(),
        author_kind: message.author_kind,
        author_session_id: message.author_session_id.clone(),
        body: message.body.clone(),
        card: message.card.clone(),
        sealed: message.sealed,
        pending: message.waking,
        answered: false,
        at: ctx.now,
    });
    ctx.effects.push(Effect::Post {
        message_id: id.clone(),
        to: to.to_string(),
        author_kind: message.author_kind,
        author_session_id: message.author_session_id,
        body: message.body,
        card: message.card,
        sealed: message.sealed,
        waking: message.waking,
    });
    id
}

fn system_card(ctx: &mut Ctx, to: &str, card: Card) -> String {
    post(
        ctx,
        to,
        Post { author_kind: AuthorKind::System, author_session_id: None, body: String::new(), card: Some(card), sealed: false, waking: false },
    )
}

// ── the bus ──────────────────────────────────────────────────────────────────

/// Who a transition of `child` reaches: its parent (whatever its status), then every live watcher by id.
pub fn bus_listeners(state: &HubState, child: &HubSession) -> Vec<HubSession> {
    let parent = child.parent_id.as_ref().and_then(|id| state.sessions.get(id));
    // `sessions` is a BTreeMap: its values already come by id.
    let watchers = state.sessions.values().filter(|row| {
        is_live(row) && row.id != child.id && Some(&row.id) != child.parent_id.as_ref() && row.wake_on.contains(&child.id)
    });
    parent.into_iter().chain(watchers).cloned().collect()
}

#[derive(Clone)]
struct Line {
    body: String,
    card: Option<Card>,
    sealed: bool,
}

impl Line {
    fn new(body: String, card: Option<Card>) -> Self {
        Self { body, card, sealed: false }
    }
}

/// Sealed to the child's tree: in-tree listeners get a byte copy, other trees their `copies[rootId]`, else `hidden`.
struct Sealed {
    in_tree: Option<Line>,
    copies: BTreeMap<String, String>,
}

struct Deliver<'a> {
    author_kind: AuthorKind,
    body: String,
    card: Option<Card>,
    hidden: Option<Line>,
    waking: bool,
    fallback_to_self: bool,
    skip: Option<&'a dyn Fn(&HubState, &HubSession) -> bool>,
    sealed: Option<Sealed>,
    /// #EXP-1735: the team lead's conversation hears it too (after the others, once).
    lead: bool,
}

impl Deliver<'_> {
    fn new(author_kind: AuthorKind, body: String, card: Option<Card>, waking: bool) -> Self {
        Self { author_kind, body, card, hidden: None, waking, fallback_to_self: false, skip: None, sealed: None, lead: false }
    }
}

fn deliver(ctx: &mut Ctx, child: &HubSession, message: Deliver) {
    // #EXP-1731: a subagent's parent is the CLI process that ran it and has every line in-band: the bus never posts
    // into it (no wake-up per subagent turn, not even its end report). Its watchers still hear it.
    let subagent = is_subagent(child);
    let mut all: Vec<HubSession> = bus_listeners(&ctx.state, child)
        .into_iter()
        .filter(|listener| !(subagent && child.parent_id.as_ref() == Some(&listener.id)))
        .collect();
    // #EXP-1735: the team lead hears it too (once); a subagent's lines stay inside its parent's tree.
    if message.lead && !subagent {
        if let Some(lead) = lead_listener(&ctx.state, child) {
            if !all.iter().any(|listener| listener.id == lead.id) {
                all.push(lead);
            }
        }
    }
    let listeners: Vec<&HubSession> = all.iter().filter(|l| !message.skip.is_some_and(|skip| skip(&ctx.state, l))).collect();
    for listener in listeners {
        let plain = Line::new(message.body.clone(), message.card.clone());
        let hide = message.hidden.is_some() && ask_hidden(listener, child);
        let mut line = if hide { message.hidden.clone().unwrap() } else { plain.clone() };
        if let (Some(sealed), false) = (&message.sealed, hide) {
            line = if listener.root_id == child.root_id {
                sealed.in_tree.clone().unwrap_or(Line { sealed: true, ..plain })
            } else if let Some(copy) = sealed.copies.get(&listener.root_id) {
                Line { body: copy.clone(), card: message.card.clone(), sealed: true }
            } else {
                message.hidden.clone().unwrap_or(Line::new(String::new(), message.card.clone()))
            };
        }
        post(
            ctx,
            &listener.id,
            Post {
                author_kind: message.author_kind,
                author_session_id: Some(child.id.clone()),
                body: line.body,
                card: line.card,
                sealed: line.sealed,
                waking: message.waking && is_live(listener),
            },
        );
    }
    if all.is_empty() && message.fallback_to_self {
        post(
            ctx,
            &child.id,
            Post { author_kind: message.author_kind, author_session_id: None, body: message.body, card: message.card, sealed: false, waking: false },
        );
    }
}

fn bus_line(ctx: &mut Ctx, child: &HubSession, event: &str, body: String, waking: bool, pull_request_id: Option<&str>, self_fallback: bool) {
    let card = EventCard::session(event, &child.id);
    let silent = rules().assistant_silent_events.iter().any(|e| e == event);
    let skip = |state: &HubState, listener: &HubSession| {
        listener.agent_id.as_ref().is_some_and(|agent| {
            listener.id == listener.root_id && state.agents.get(agent).is_some_and(|a| a.role == AgentRole::Assistant)
        })
    };
    let posted = match pull_request_id.filter(|id| !id.is_empty()) {
        Some(id) => EventCard { pull_request_id: Some(id.to_string()), ..card.clone() },
        None => card.clone(),
    };
    let mut message = Deliver::new(AuthorKind::System, body, Some(Card::Event(posted)), waking);
    if event == "pr_opened" {
        message.hidden = Some(Line::new(copy::private_text(&child.id, text(&["privatePrLead"])), Some(Card::Event(card))));
    }
    message.fallback_to_self = self_fallback;
    if silent {
        message.skip = Some(&skip);
    }
    deliver(ctx, child, message);
}

fn bus_relay_turn(ctx: &mut Ctx, child: &HubSession, body: &str, sealed: bool, copies: BTreeMap<String, String>, notice: bool) {
    let text_ = js::trim(body);
    if text_.is_empty() {
        return;
    }
    // EXP-1961: a call session is spoken, never relayed; after its hang-up its next reply is the summary.
    if let Some(call) = child.voice_call.clone() {
        if !call.summary_pending {
            return;
        }
        ctx.row_mut(&child.id).voice_call = Some(VoiceCall { summary_pending: false, ..call.clone() });
        let times = CallTimes { started_at: call.started_at, ended_at: call.ended_at, duration_ms: call.duration_ms };
        let card = |summary: String| Card::Report { session_id: child.id.clone(), summary, is_final: false, call: Some(times.clone()) };
        let lead = text(&["privateReportLead"]);
        let summary = if sealed { String::new() } else { text_.to_string() };
        let mut message = Deliver::new(AuthorKind::Agent, text_.to_string(), Some(card(summary)), true);
        message.hidden = Some(Line::new(copy::private_text(&child.id, lead), Some(card(lead.to_string()))));
        if sealed {
            message.sealed = Some(Sealed { in_tree: None, copies });
        }
        deliver(ctx, child, message);
        return;
    }
    // A team agent's conversation that only WATCHES the child hears its ask, wall, PR and report, never each turn;
    // #FEED-194: unless it is the agent that started the root session. #FEED-266: the child's own child that watches
    // it (no subagent) hears no turn either: its turns already wake the child, a relay back would ping-pong.
    // #FEED-370: a device NOTICE reaches the parent only, never a session that merely watches the child.
    let skip = |_: &HubState, listener: &HubSession| {
        (notice && Some(&listener.id) != child.parent_id.as_ref())
            || (listener.agent_id.is_some() && Some(&listener.id) != child.parent_id.as_ref() && listener.agent_id != child.started_by_agent_id)
            || (listener.parent_id.as_deref() == Some(child.id.as_str()) && !is_subagent(listener))
    };
    let mut message = Deliver::new(AuthorKind::Agent, text_.to_string(), None, true);
    message.hidden = Some(Line::new(copy::private_text(&child.id, text(&["privateReplyLead"])), None));
    message.skip = Some(&skip);
    if sealed {
        message.sealed = Some(Sealed { in_tree: None, copies });
    }
    deliver(ctx, child, message);
}

fn bus_ask(ctx: &mut Ctx, child: &HubSession, message_id: &str, card: &Card) {
    let mirror = Card::Ask { session_id: child.id.clone(), message_id: message_id.to_string() };
    let mut message = Deliver::new(AuthorKind::Agent, copy::ask_text(&child.id, card), Some(mirror.clone()), true);
    message.hidden = Some(Line::new(copy::ask_hidden_text(&child.id, card), Some(mirror)));
    message.lead = true;
    deliver(ctx, child, message);
}

fn report_summary(ctx: &Ctx, child: &HubSession, summary: Option<&str>, summary_sealed: bool) -> String {
    let mut text_ = if summary_sealed { String::new() } else { js::trim(summary.unwrap_or("")).to_string() };
    if text_.is_empty() {
        let last = ctx
            .state
            .messages
            .iter()
            .filter(|m| m.session_id == child.id && m.author_kind == AuthorKind::Agent && m.card.is_none() && m.author_session_id.is_none())
            .last();
        text_ = match last {
            Some(m) if !m.sealed => js::trim(&m.body).to_string(),
            _ => String::new(),
        };
    }
    let text_ = if text_.is_empty() { rules().report.fallback.clone() } else { text_ };
    js::slice(&text_, rules().report.max)
}

fn bus_report(ctx: &mut Ctx, child: &HubSession, summary: Option<&str>, summary_sealed: bool) {
    let text_ = report_summary(ctx, child, summary, summary_sealed);
    let card = Card::Report { session_id: child.id.clone(), summary: text_.clone(), is_final: true, call: None };
    let lead = text(&["privateReportLead"]);
    let mut message = Deliver::new(AuthorKind::Agent, text_, Some(card), true);
    message.hidden = Some(Line::new(
        copy::private_text(&child.id, lead),
        Some(Card::Report { session_id: child.id.clone(), summary: lead.to_string(), is_final: true, call: None }),
    ));
    message.lead = true;
    deliver(ctx, child, message);
    for row in ctx.state.sessions.values_mut() {
        row.wake_on.retain(|id| *id != child.id);
    }
}

/// #EXP-1720: the teams `row`'s tree works in: its root's own team, then the root's scope teams.
pub fn tree_teams(state: &HubState, row: &HubSession) -> Vec<String> {
    let root = state.sessions.get(&row.root_id).unwrap_or(row);
    let mut teams = vec![root.team_id.clone()];
    for team in root.scope_team_ids.iter().flatten() {
        if !teams.contains(team) {
            teams.push(team.clone());
        }
    }
    teams
}

/// `watcher` watches `ids`: live sessions of its tree's teams its account may see, never itself.
fn watch_sessions(ctx: &mut Ctx, watcher_id: &str, ids: &[String]) -> Vec<String> {
    let Some(watcher) = ctx.state.sessions.get(watcher_id) else { return vec![] };
    let teams = tree_teams(&ctx.state, watcher);
    let mut seen = HashSet::new();
    let live: Vec<String> = ids
        .iter()
        .filter(|id| seen.insert(id.as_str()))
        .filter(|id| *id != watcher_id)
        .filter_map(|id| ctx.state.sessions.get(id))
        .filter(|row| is_live(row) && teams.contains(&row.team_id) && (row.shared || row.user_id == watcher.user_id))
        .map(|row| row.id.clone())
        .collect();
    let watcher = ctx.row_mut(watcher_id);
    let mut seen = HashSet::new();
    watcher.wake_on = watcher.wake_on.iter().chain(&live).filter(|id| seen.insert(id.as_str())).cloned().collect();
    live
}

/// #NEW-49: the things `row` waits on: its watched sessions plus its event watches (rules.watch.maxPerSession).
pub fn watch_count(row: &HubSession) -> usize {
    row.wake_on.len() + row.watches.len()
}

fn same_watch(a: &Watch, b: &Watch) -> bool {
    a.kind == b.kind && a.subject_id == b.subject_id && a.status == b.status && a.at == b.at
}

/// #NEW-49: `watcher` adds event watches (an equal one already held is kept, never doubled); past the cap = `limit`.
fn watch_events(ctx: &mut Ctx, watcher_id: &str, watches: &[Watch]) -> Step<()> {
    let mut added: Vec<Watch> = vec![];
    for watch in watches {
        let invalid = match watch.kind {
            WatchKind::At => watch.at.is_none(),
            // #EXP-2582: a lane watch names a lane class (lanes.json `rules.classes`).
            WatchKind::Lane => !matches!(watch.subject_id.as_deref(), Some("ios" | "android" | "heavy" | "light")),
            _ => watch.subject_id.as_deref().is_none_or(str::is_empty),
        };
        if invalid {
            return refuse(ErrorCode::Invalid, text(&["watchInvalid"]));
        }
        let normal = Watch {
            id: watch.id.clone(),
            kind: watch.kind,
            subject_id: match watch.kind {
                WatchKind::At => None,
                // It waits for the watcher's OWN grant.
                WatchKind::Lane => watch.subject_id.as_deref().map(|class| format!("{watcher_id}:{class}")),
                _ => watch.subject_id.clone(),
            },
            status: if watch.kind == WatchKind::IssueStatus { watch.status.clone() } else { None },
            at: if watch.kind == WatchKind::At { watch.at } else { None },
            label: watch.label.clone(),
            fired: None,
        };
        if ctx.row(watcher_id).watches.iter().chain(&added).any(|held| same_watch(held, &normal)) {
            continue;
        }
        added.push(normal);
    }
    if watch_count(ctx.row(watcher_id)) + added.len() > rules().watch.max_per_session {
        return refuse(ErrorCode::Limit, &copy::too_many_watches_text());
    }
    ctx.row_mut(watcher_id).watches.extend(added);
    Ok(())
}

/// #NEW-49: what a subject's event fires: CI settling fires `pr_checks`; a PR merging or closing fires every watch
/// on it; an issue's move fires `issue_status` when it waits for that status or any; `gone` fires every watch on it.
fn fires(watch: &Watch, kind: &str, subject_id: &str, status: Option<&str>) -> bool {
    if watch.kind == WatchKind::At || watch.subject_id.as_deref() != Some(subject_id) {
        return false;
    }
    match kind {
        "gone" => true,
        "pr_closed" => matches!(watch.kind, WatchKind::PrChecks | WatchKind::PrClosed),
        "issue_status" => watch.kind == WatchKind::IssueStatus && (watch.status.is_none() || watch.status.as_deref() == status),
        "pr_checks" => watch.kind == WatchKind::PrChecks,
        "lane" => watch.kind == WatchKind::Lane,
        _ => false,
    }
}

/// #NEW-49: a watch fired: ONE pending line into its live watcher (user-authored, the host's text), its host nudged
/// once per event; every watch it fired is gone.
/// `text_` also hears whether the watcher's host is offline (#FEED-320: the line waits for it).
/// #EXP-2384: `settled` = CI settling (`<headSha>:<state>`): a `pr_checks` watch stays, remembers it, and an equal
/// fire skips it.
fn fire_watches(ctx: &mut Ctx, matches: impl Fn(&Watch) -> bool, text_: impl Fn(&Watch, bool) -> String, settled: Option<&str>) {
    let mut nudged = HashSet::new();
    // `sessions` is a BTreeMap: its keys already come by id.
    let ids: Vec<String> = ctx.state.sessions.keys().cloned().collect();
    for id in ids {
        let row = ctx.row(&id);
        let offline = !online(ctx, &row.device_id) && !spoke_lately(ctx, row);
        let row = ctx.row_mut(&id);
        if !is_live(row) {
            continue;
        }
        let hit = |w: &Watch| matches(w) && (settled.is_none() || w.fired.as_deref() != settled);
        let Some(first) = row.watches.iter().find(|w| hit(w)).cloned() else { continue };
        match settled {
            Some(key) => {
                for w in row.watches.iter_mut().filter(|w| hit(w)) {
                    w.fired = Some(key.to_string());
                }
            }
            None => row.watches.retain(|w| !matches(w)),
        }
        let device_id = row.device_id.clone();
        post(
            ctx,
            &id,
            Post {
                author_kind: AuthorKind::User,
                author_session_id: None,
                body: text_(&first, offline),
                card: Some(Card::Event(EventCard { watch_id: Some(first.id.clone()), ..EventCard::session("watch_fired", &id) })),
                sealed: false,
                waking: true,
            },
        );
        if nudged.insert(device_id.clone()) {
            ctx.effects.push(Effect::Nudge { device_id });
        }
    }
}

/// #FEED-206: a revived root is watched again, as at its start: by its starter (the live session carrying its
/// `thread_started` card) and by the calling session outside its tree.
fn rewatch_revived(ctx: &mut Ctx, root_id: &str, caller: Option<&HubSession>) {
    let mut watchers: Vec<String> = ctx
        .state
        .messages
        .iter()
        .filter(|m| matches!(&m.card, Some(Card::ThreadStarted { session_id }) if session_id == root_id))
        .filter_map(|m| ctx.state.sessions.get(&m.session_id))
        .filter(|row| is_live(row) && row.root_id != root_id)
        .map(|row| row.id.clone())
        .collect();
    if let Some(caller) = caller.filter(|caller| caller.root_id != root_id) {
        watchers.push(caller.id.clone());
    }
    watchers.sort();
    watchers.dedup();
    for watcher in watchers {
        watch_sessions(ctx, &watcher, &[root_id.to_string()]);
    }
}

// ── the tree ─────────────────────────────────────────────────────────────────

fn assert_tree_room(state: &HubState, root_id: &str, depth: i64) -> Step<()> {
    let caps = &rules().caps;
    if depth > caps.tree_max_depth {
        return refuse(ErrorCode::Invalid, &fill(text(&["tooDeep"]), &[("max", &caps.tree_max_depth.to_string())]));
    }
    // #EXP-1731: subagent rows hold no slot (the CLI already ran them; the caps stay today's).
    let live = state.sessions.values().filter(|row| row.root_id == root_id && is_live(row) && !is_subagent(row)).count();
    if live >= caps.tree_max_sessions {
        return refuse(ErrorCode::Limit, &fill(text(&["tooMany"]), &[("max", &caps.tree_max_sessions.to_string())]));
    }
    Ok(())
}

struct NewSession {
    id: String,
    parent_id: Option<String>,
    root_id: String,
    depth: i64,
    team_id: String,
    user_id: String,
    shared: bool,
    device_id: String,
    started_by_agent_id: Option<String>,
    continued_from_id: Option<String>,
}

fn insert_session(ctx: &mut Ctx, row: NewSession) -> Step<HubSession> {
    if !is_valid_id(&row.id) {
        return refuse(ErrorCode::Invalid, "Invalid session id");
    }
    if ctx.state.sessions.contains_key(&row.id) {
        return refuse(ErrorCode::Conflict, &format!("Session {} exists", row.id));
    }
    let created = HubSession {
        id: row.id,
        parent_id: row.parent_id,
        root_id: row.root_id,
        depth: row.depth,
        team_id: row.team_id,
        user_id: row.user_id,
        shared: row.shared,
        agent_id: None,
        started_by_agent_id: row.started_by_agent_id,
        continued_from_id: row.continued_from_id,
        subagent_key: None,
        device_id: row.device_id,
        status: Status::Queued,
        busy: false,
        background: false,
        needs_input: false,
        blocked: None,
        wake_on: vec![],
        watches: vec![],
        seal_epoch: None,
        scope_team_ids: None,
        voice_call: None,
        created_at: ctx.now,
        started_at: None,
        ended_at: None,
        last_turn_at: None,
        last_activity_at: None,
        updated_at: ctx.now,
    };
    ctx.state.sessions.insert(created.id.clone(), created.clone());
    Ok(created)
}

/// A send's message: the caller session's input (agent-authored) or a person's; blank = none.
fn post_send(ctx: &mut Ctx, to: &str, text_: &str, sealed: bool, caller: Option<&HubSession>) -> Step<Option<String>> {
    if js::trim(text_).is_empty() {
        return Ok(None);
    }
    // EXP-1472/#FEED-185: a keyed tree takes no plaintext, not even from its own agent (the hub never reads a sealed
    // tree); the writer's device seals it (its MCP gateway) or the send fails.
    let keyed = ctx.state.sessions.get(to).and_then(|row| ctx.state.sessions.get(&row.root_id)).is_some_and(|root| root.seal_epoch.is_some());
    if !sealed && keyed {
        return refuse(ErrorCode::Invalid, text(&["plainInSealedTree"]));
    }
    Ok(Some(post(
        ctx,
        to,
        Post {
            author_kind: if caller.is_some() { AuthorKind::Agent } else { AuthorKind::User },
            author_session_id: caller.map(|c| c.id.clone()),
            body: text_.to_string(),
            card: None,
            sealed,
            waking: true,
        },
    )))
}

fn caller_tree_agent(state: &HubState, caller: Option<&HubSession>) -> Option<String> {
    caller.and_then(|c| tree_agent_id(state.sessions.get(&c.root_id).unwrap_or(c)))
}

fn default_session(key: &str) -> String {
    rules().defaults["session"][key].as_str().unwrap_or_default().to_string()
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendData {
    id: Option<String>,
    /// #EXP-2581: a calling session's message to an ENDED child continues it only with this; else it is a note.
    resume: Option<bool>,
    /// #EXP-2600: what the caller asks to be woken by (a start never takes it).
    wake_on: Option<Vec<String>>,
    parent_id: Option<String>,
    session_id: Option<String>,
    user_id: Option<String>,
    device_id: Option<String>,
    shared: Option<bool>,
    text: Option<String>,
    sealed: Option<bool>,
    /// #FEED-173: what a new root session works on when it has no text: issues, a prompt, attachments.
    issue_ids: Option<Vec<String>>,
    prompt_id: Option<String>,
    attachment_ids: Option<Vec<String>>,
    /// The id a fresh root session or a continuation takes.
    fresh_id: Option<String>,
    /// #EXP-2437: the sending person's name (the server reads it from the user row).
    user_name: Option<String>,
    /// #EXP-1720: the team a new session starts in (one of the caller's / parent's tree teams).
    team_id: Option<String>,
    /// #EXP-1720/#EXP-2027: a Teams pick: the root's new scope (a message to the Assistant's conversation or a plain
    /// chat's root, or a new plain chat's start).
    scope_team_ids: Option<Vec<String>>,
}

/// #EXP-2027: a Teams pick lands on a ROOT whose tree has no team agent (the Assistant's conversation, a plain chat or
/// one the Assistant started), else refused (copy.scopeNotPickable); a calling session picks only teams its own tree
/// works in (copy.teamOutOfScope). Stored deduplicated, the root's own team dropped.
fn apply_teams_pick(ctx: &mut Ctx, root_id: &str, picked: &[String], caller: Option<&HubSession>) -> Step<()> {
    let root = session(&ctx.state, Some(root_id))?;
    let team_agent = tree_agent_id(&root)
        .is_some_and(|id| ctx.state.agents.get(&id).is_none_or(|agent| agent.role != AgentRole::Assistant));
    if root.parent_id.is_some() || team_agent {
        return refuse(ErrorCode::Invalid, text(&["scopeNotPickable"]));
    }
    if let Some(caller) = caller {
        let allowed = tree_teams(&ctx.state, caller);
        if picked.iter().any(|team| *team != root.team_id && !allowed.contains(team)) {
            return refuse(ErrorCode::Forbidden, text(&["teamOutOfScope"]));
        }
    }
    let mut teams: Vec<String> = vec![];
    for team in picked {
        if *team != root.team_id && !teams.contains(team) {
            teams.push(team.clone());
        }
    }
    let now = ctx.now;
    let row = ctx.row_mut(&root.id);
    row.scope_team_ids = Some(teams);
    row.updated_at = now;
    Ok(())
}

/// #EXP-1720: the team a new session of a tree starts in: the named one when the tree works there, else refused.
fn start_team(state: &HubState, tree: Option<&HubSession>, team_id: Option<&String>, fallback: &str) -> Step<String> {
    match team_id {
        Some(team) if !team.is_empty() && team != fallback => {
            if tree.is_some_and(|tree| !tree_teams(state, tree).contains(team)) {
                return refuse(ErrorCode::Forbidden, text(&["teamOutOfScope"]));
            }
            Ok(team.clone())
        }
        _ => Ok(fallback.to_string()),
    }
}

fn sent(id: String, message_id: Option<String>) -> StepResult {
    StepResult { session_id: Some(id), message_id: Field::from_option(message_id), ..StepResult::default() }
}

fn start_root(ctx: &mut Ctx, data: &SendData, caller: Option<&HubSession>) -> Step<StepResult> {
    let caller_root = caller.and_then(|c| ctx.state.sessions.get(&c.root_id).cloned());
    let device_id = data.device_id.clone().or_else(|| {
        caller_root.as_ref().filter(|root| tree_agent_id(root).is_some()).map(|root| root.device_id.clone())
    });
    let Some(device_id) = device_id else { return refuse(ErrorCode::Invalid, "Pick a device for the new session") };
    // #FEED-173: a start with nothing to work on (no text, issues, prompt or attachments) is refused, never an empty root session.
    if js::trim(data.text.as_deref().unwrap_or("")).is_empty()
        && data.sealed != Some(true)
        && data.issue_ids.as_ref().is_none_or(Vec::is_empty)
        && data.prompt_id.as_deref().is_none_or(str::is_empty)
        && data.attachment_ids.as_ref().is_none_or(Vec::is_empty)
    {
        return refuse(ErrorCode::Invalid, text(&["startNeedsWork"]));
    }
    let id = data.id.clone().or_else(|| data.fresh_id.clone()).unwrap_or_default();
    // #EXP-2027: every calling session starts roots in its own tree's teams.
    let team_id = match caller {
        Some(c) => start_team(&ctx.state, Some(c), data.team_id.as_ref(), &c.team_id)?,
        None => data.team_id.clone().unwrap_or_else(|| default_session("teamId")),
    };
    let root = insert_session(
        ctx,
        NewSession {
            id: id.clone(),
            parent_id: None,
            root_id: id,
            depth: 0,
            team_id,
            user_id: data.user_id.clone().or_else(|| caller.map(|c| c.user_id.clone())).unwrap_or_else(|| default_session("userId")),
            shared: data.shared.unwrap_or(true),
            device_id,
            started_by_agent_id: caller_tree_agent(&ctx.state, caller),
            continued_from_id: None,
        },
    )?;
    // #FEED-185: a sealed start keys its new tree (the server creates its key at epoch 1, createTreeKeyInTx).
    if data.sealed == Some(true) {
        if let Some(row) = ctx.state.sessions.get_mut(&root.id) {
            row.seal_epoch = Some(1);
        }
    }
    if let Some(picked) = &data.scope_team_ids {
        apply_teams_pick(ctx, &root.id, picked, caller)?;
    }
    let message_id = post_send(ctx, &root.id, data.text.as_deref().unwrap_or(""), data.sealed == Some(true), caller)?;
    if let Some(caller) = caller {
        watch_sessions(ctx, &caller.id, std::slice::from_ref(&root.id));
        system_card(ctx, &caller.id, Card::ThreadStarted { session_id: root.id.clone() });
    }
    Ok(sent(root.id, message_id))
}

fn start_child(ctx: &mut Ctx, data: &SendData, caller: Option<&HubSession>) -> Step<StepResult> {
    let parent = session(&ctx.state, data.parent_id.as_deref())?;
    if is_subagent(&parent) {
        return refuse(ErrorCode::Invalid, text(&["subagentNoChildren"]));
    }
    if data.scope_team_ids.is_some() {
        return refuse(ErrorCode::Invalid, text(&["scopeNotPickable"]));
    }
    assert_tree_room(&ctx.state, &parent.root_id, parent.depth + 1)?;
    let root = session(&ctx.state, Some(&parent.root_id))?;
    let team_id = start_team(&ctx.state, Some(&parent), data.team_id.as_ref(), &parent.team_id)?;
    let child = insert_session(
        ctx,
        NewSession {
            id: data.id.clone().unwrap_or_default(),
            parent_id: Some(parent.id.clone()),
            root_id: parent.root_id.clone(),
            depth: parent.depth + 1,
            team_id,
            user_id: data.user_id.clone().or_else(|| caller.map(|c| c.user_id.clone())).unwrap_or_else(|| parent.user_id.clone()),
            shared: root.shared,
            device_id: data.device_id.clone().unwrap_or_else(|| parent.device_id.clone()),
            started_by_agent_id: None,
            continued_from_id: None,
        },
    )?;
    let message_id = post_send(ctx, &child.id, data.text.as_deref().unwrap_or(""), data.sealed == Some(true), caller)?;
    system_card(ctx, &parent.id, Card::Session { session_id: child.id.clone() });
    Ok(sent(child.id, message_id))
}

/// #FEED-172: the target's tree has the last word with the caller: its newest agent-authored line in the caller's
/// conversation is newer than the caller's newest message into the target's tree. A reply never forks.
pub fn awaits_caller(state: &HubState, caller: &HubSession, target: &HubSession) -> bool {
    let in_tree = |id: Option<&String>| id.and_then(|id| state.sessions.get(id)).is_some_and(|row| row.root_id == target.root_id);
    let mut from: Option<i64> = None;
    let mut to: Option<i64> = None;
    for m in &state.messages {
        if m.session_id == caller.id && m.author_kind == AuthorKind::Agent && in_tree(m.author_session_id.as_ref()) {
            from = from.max(Some(m.at));
        }
        if m.author_session_id.as_ref() == Some(&caller.id) && in_tree(Some(&m.session_id)) {
            to = to.max(Some(m.at));
        }
    }
    match (from, to) {
        (Some(from), Some(to)) => from > to,
        (Some(_), None) => true,
        _ => false,
    }
}

fn agent_fresh_session(ctx: &mut Ctx, data: &SendData, caller: &HubSession, target: &HubSession) -> Step<Option<StepResult>> {
    if caller.root_id == target.root_id || target.parent_id.is_some() || target.agent_id.is_some() {
        return Ok(None);
    }
    if js::trim(data.text.as_deref().unwrap_or("")).is_empty() || data.sealed == Some(true) || target.needs_input {
        return Ok(None);
    }
    if caller_tree_agent(&ctx.state, Some(caller)).is_none() {
        return Ok(None);
    }
    let children =
        ctx.state.sessions.values().filter(|row| row.root_id == target.id && row.id != target.id && !is_subagent(row)).count();
    let awaits = awaits_caller(&ctx.state, caller, target);
    let Some(reason) = reuse_refusal(&ReuseRoot::from(target), children, ctx.now, awaits) else { return Ok(None) };
    let fresh = SendData {
        id: data.fresh_id.clone(),
        device_id: data.device_id.clone().or_else(|| Some(target.device_id.clone())),
        ..data.clone()
    };
    let outcome = start_root(ctx, &fresh, Some(caller))?;
    Ok(Some(StepResult { warning: Some(fill(text(&["freshSession"]), &[("id", &target.id), ("reason", &reason)])), ..outcome }))
}

fn send_message(ctx: &mut Ctx, data: &SendData, caller: Option<&HubSession>) -> Step<StepResult> {
    let mut target = session(&ctx.state, data.session_id.as_deref())?;
    if let (true, Some(parent_id)) = (is_subagent(&target), target.parent_id.clone()) {
        // #EXP-1731: a subagent runs inside its parent's process and takes no input of its own (a message mid-run
        // would resume a second copy): the message goes to its parent instead, exactly as if sent there, with a warning.
        let redirected = SendData { session_id: Some(parent_id.clone()), ..data.clone() };
        let out = send_message(ctx, &redirected, caller)?;
        let redirect = fill(text(&["subagentRedirect"]), &[("id", &target.id), ("parentId", &parent_id)]);
        let warning = match &out.warning {
            Some(inner) if !inner.is_empty() => format!("{redirect} {inner}"),
            _ => redirect,
        };
        return Ok(StepResult { warning: Some(warning), ..out });
    }
    // #EXP-2437: an ended child whose continuation is live takes nothing itself: the send goes to that continuation
    // exactly as a send to a running session (never a second revival), with a warning.
    let next = if is_live(&target) || target.parent_id.is_none() { None } else { live_continuation(&ctx.state, &target.id) };
    if let Some(next) = next {
        let redirected = SendData { session_id: Some(next.clone()), ..data.clone() };
        let out = send_message(ctx, &redirected, caller)?;
        let redirect = fill(text(&["continuationRedirect"]), &[("id", &target.id), ("continuationId", &next)]);
        let warning = match &out.warning {
            Some(inner) if !inner.is_empty() => format!("{redirect} {inner}"),
            _ => redirect,
        };
        return Ok(StepResult { warning: Some(warning), ..out });
    }
    if let Some(picked) = &data.scope_team_ids {
        // #EXP-1720/#EXP-2027: a Teams pick becomes the root's scope (the Assistant's conversation or a plain chat).
        apply_teams_pick(ctx, &target.id, picked, caller)?;
        target = session(&ctx.state, Some(&target.id))?;
    }
    if let Some(caller) = caller {
        if let Some(fresh) = agent_fresh_session(ctx, data, caller, &target)? {
            return Ok(fresh);
        }
    }
    let text_ = data.text.as_deref().unwrap_or("");
    let sealed = data.sealed == Some(true);
    if is_live(&target) || target.agent_id.is_some() {
        let message_id = post_send(ctx, &target.id, text_, sealed, caller)?;
        return Ok(sent(target.id, message_id));
    }
    if js::trim(text_).is_empty() {
        return refuse(ErrorCode::Invalid, text(&["endedNeedsMessage"]));
    }
    // #EXP-2581: a calling session's message to an ended CHILD is a NOTE there (kept, never pending, nothing runs)
    // unless it asks to resume: an FYI never spawns a continuation.
    if let (Some(caller), true, false) = (caller, target.parent_id.is_some(), data.resume == Some(true)) {
        let keyed = ctx.state.sessions.get(&target.root_id).is_some_and(|root| root.seal_epoch.is_some());
        if !sealed && keyed {
            return refuse(ErrorCode::Invalid, text(&["plainInSealedTree"]));
        }
        let message_id = post(
            ctx,
            &target.id,
            Post {
                author_kind: AuthorKind::Agent,
                author_session_id: Some(caller.id.clone()),
                body: text_.to_string(),
                card: None,
                sealed,
                waking: false,
            },
        );
        let warning = fill(text(&["endedNote"]), &[("id", &target.id)]);
        return Ok(StepResult { warning: Some(warning), ..sent(target.id, Some(message_id)) });
    }
    let Some(parent_id) = target.parent_id.clone() else {
        // An ended chat ROOT revives in place: the same row idles with the message pending.
        let now = ctx.now;
        let row = ctx.row_mut(&target.id);
        row.status = Status::Idle;
        row.ended_at = None;
        row.busy = false;
        row.background = false;
        row.needs_input = false;
        row.blocked = None;
        row.updated_at = now;
        rewatch_revived(ctx, &target.id, caller);
        let message_id = post_send(ctx, &target.id, text_, sealed, caller)?;
        return Ok(sent(target.id, message_id));
    };
    // #EXP-2437: a sender whose input still holds this child's unread end report has not seen it end (a stop and a
    // text racing its end): refused, never a revival.
    if caller.is_some_and(|c| has_unread_report(&ctx.state, &c.id, &target.id)) {
        return refuse(ErrorCode::Conflict, text(&["endedReportUnread"]));
    }
    // An ended CHILD continues as its sibling: same parent and depth (the caps apply, whoever sends it).
    let depth = if target.depth == 0 { 1 } else { target.depth };
    assert_tree_room(&ctx.state, &target.root_id, depth)?;
    let root = session(&ctx.state, Some(&target.root_id))?;
    let child = insert_session(
        ctx,
        NewSession {
            id: data.fresh_id.clone().unwrap_or_default(),
            parent_id: Some(parent_id.clone()),
            root_id: target.root_id.clone(),
            depth,
            team_id: target.team_id.clone(),
            user_id: data.user_id.clone().or_else(|| caller.map(|c| c.user_id.clone())).unwrap_or_else(|| target.user_id.clone()),
            shared: root.shared,
            device_id: data.device_id.clone().unwrap_or_else(|| target.device_id.clone()),
            started_by_agent_id: None,
            continued_from_id: Some(target.id.clone()),
        },
    )?;
    let message_id = post_send(ctx, &child.id, text_, sealed, caller)?;
    system_card(ctx, &parent_id, Card::Session { session_id: child.id.clone() });
    // #EXP-2437: anyone but the parent continuing its child: the parent hears it once (not waking).
    if caller.map(|c| c.id.as_str()) != Some(parent_id.as_str()) {
        let actor = match caller {
            Some(c) => copy::EndActor::Session { id: c.id.clone(), title: None },
            None => copy::EndActor::Person { name: data.user_name.clone().unwrap_or_default() },
        };
        let body = copy::continued_by_text(&target.id, &child.id, &actor);
        post(
            ctx,
            &parent_id,
            Post { author_kind: AuthorKind::System, author_session_id: None, body, card: None, sealed: false, waking: false },
        );
    }
    Ok(sent(child.id, message_id))
}

/// #EXP-2437: the newest live session of an ended one's lineage (`continuedFromId`, followed down), else none.
fn live_continuation(state: &HubState, ended_id: &str) -> Option<String> {
    let mut line: HashSet<&str> = HashSet::from([ended_id]);
    let mut grew = true;
    while grew {
        grew = false;
        for row in state.sessions.values() {
            if row.continued_from_id.as_deref().is_some_and(|from| line.contains(from)) && !line.contains(row.id.as_str()) {
                line.insert(row.id.as_str());
                grew = true;
            }
        }
    }
    let mut live: Vec<&HubSession> =
        state.sessions.values().filter(|row| row.id != ended_id && line.contains(row.id.as_str()) && is_live(row)).collect();
    live.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
    live.first().map(|row| row.id.clone())
}

/// #EXP-2437: `reader`'s input still holds `ended`'s end report, undelivered.
fn has_unread_report(state: &HubState, reader_id: &str, ended_id: &str) -> bool {
    state.messages.iter().any(|m| {
        m.session_id == reader_id
            && m.author_session_id.as_deref() == Some(ended_id)
            && m.pending
            && matches!(m.card, Some(Card::Report { .. }))
    })
}

/// The session and its live descendants (a root = its whole tree), deepest first, oldest first.
fn live_subtree(state: &HubState, top: &HubSession) -> Vec<String> {
    let mut rows: Vec<&HubSession> = if top.parent_id.is_none() {
        state.sessions.values().filter(|row| row.root_id == top.id).collect()
    } else {
        let mut out = vec![];
        let mut stack = vec![top.id.as_str()];
        while let Some(id) = stack.pop() {
            out.push(&state.sessions[id]);
            stack.extend(state.sessions.values().filter(|kid| kid.parent_id.as_deref() == Some(id)).map(|kid| kid.id.as_str()));
        }
        out
    };
    rows.retain(|row| is_live(row));
    rows.sort_by(|a, b| b.depth.cmp(&a.depth).then(a.created_at.cmp(&b.created_at)).then_with(|| a.id.cmp(&b.id)));
    rows.into_iter().map(|row| row.id.clone()).collect()
}

/// #EXP-2335 (packages/eagent src/spare.ts `sparedOnEnd`): the rows of `top_id`'s live subtree (`ids`) an End of
/// `top_id` spares: every descendant mid-turn, every ancestor of one up to (not including) `top_id`, and the
/// subagent rows of a spared session. A subagent's own `busy` never spares anything; `top_id` always ends.
fn spared_on_end(state: &HubState, ids: &[String], top_id: &str) -> HashSet<String> {
    let in_subtree: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut spared: HashSet<String> = HashSet::new();
    for id in ids {
        let row = &state.sessions[id.as_str()];
        if row.id == top_id || !row.busy || row.subagent_key.is_some() {
            continue;
        }
        let mut at = Some(row.id.as_str());
        while let Some(current) = at {
            if current == top_id || !in_subtree.contains(current) || spared.contains(current) {
                break;
            }
            spared.insert(current.to_string());
            at = state.sessions[current].parent_id.as_deref();
        }
    }
    for id in ids {
        let row = &state.sessions[id.as_str()];
        if row.subagent_key.is_some() && row.parent_id.as_deref().is_some_and(|parent| spared.contains(parent)) {
            spared.insert(id.clone());
        }
    }
    spared
}

struct Named<'a> {
    id: &'a str,
    summary: Option<&'a str>,
    summary_sealed: bool,
}

/// Each row ends (never an agent's conversation), closes its ask mirrors, says `session_ended` on itself and
/// reports into its parent and watchers; `named` carries the summary. #EXP-2335: under an End (`cause`) a row
/// without its own summary first gets its end line (who ended it and why), which its report carries.
fn end_rows(ctx: &mut Ctx, ids: &[String], named: Option<Named>) -> Vec<String> {
    end_rows_for(ctx, ids, named, None)
}

fn end_rows_for(ctx: &mut Ctx, ids: &[String], named: Option<Named>, cause: Option<&copy::EndCause>) -> Vec<String> {
    let mut ended = vec![];
    let now = ctx.now;
    for id in ids {
        let row = ctx.row(id);
        if row.agent_id.is_some() || !is_live(row) {
            continue;
        }
        let row = ctx.row_mut(id);
        row.status = Status::Ended;
        row.ended_at = Some(now);
        row.busy = false;
        row.background = false;
        row.needs_input = false;
        row.blocked = None;
        row.updated_at = now;
        // #NEW-49: an ended session waits on nothing.
        row.watches.clear();
        let row = row.clone();
        for m in &mut ctx.state.messages {
            if matches!(&m.card, Some(Card::Ask { session_id, .. }) if *session_id == row.id) {
                m.answered = true;
            }
        }
        ended.push(row.id.clone());
        let own = named.as_ref().filter(|named| named.id == row.id);
        // A summary the keyed tree dropped (`cause.summary_sealed`) still counts as said; a subagent row reports nowhere.
        let said = own.is_some_and(|named| {
            named.summary_sealed
                || !js::trim(named.summary.unwrap_or("")).is_empty()
                || cause.is_some_and(|cause| cause.summary_sealed)
        });
        let line = match cause {
            Some(cause) if !said && !is_subagent(&row) => Some(copy::end_line(&row.id, cause)),
            _ => None,
        };
        if let Some(line) = &line {
            post(
                ctx,
                &row.id,
                Post { author_kind: AuthorKind::System, author_session_id: None, body: line.clone(), card: None, sealed: false, waking: false },
            );
        }
        system_card(ctx, &row.id, Card::Event(EventCard::session("session_ended", &row.id)));
        match (&line, own) {
            (Some(line), _) => bus_report(ctx, &row, Some(line.as_str()), false),
            (None, Some(named)) => bus_report(ctx, &row, named.summary, named.summary_sealed),
            (None, None) => bus_report(ctx, &row, None, false),
        }
    }
    // #EXP-1731: a subagent has no process of its own to kill (its parent's runs it).
    for id in &ended {
        if !is_subagent(ctx.row(id)) {
            ctx.effects.push(Effect::Kill { session_id: id.clone() });
        }
    }
    ended
}

/// #EXP-1731: a subagent row's end: its summary (a failure says so) as its own last line, then End (no kill, no
/// report into its parent: deliver() skips it).
fn end_subagent(ctx: &mut Ctx, id: &str, summary: Option<&str>, failed: bool) -> Vec<String> {
    // #FEED-192: a keyed tree never takes the device's plaintext summary (dropped, never stored).
    let keyed = ctx.state.sessions.get(id).and_then(|row| ctx.state.sessions.get(&row.root_id)).is_some_and(|root| root.seal_epoch.is_some());
    let said = if keyed { "" } else { js::trim(summary.unwrap_or("")) };
    let text_ = if !failed {
        said.to_string()
    } else if said.is_empty() {
        text(&["subagentFailedBare"]).to_string()
    } else {
        fill(text(&["subagentFailed"]), &[("summary", said)])
    };
    if !text_.is_empty() {
        post(
            ctx,
            id,
            Post { author_kind: AuthorKind::Agent, author_session_id: None, body: text_.clone(), card: None, sealed: false, waking: false },
        );
    }
    let named = Named { id, summary: if text_.is_empty() { None } else { Some(text_.as_str()) }, summary_sealed: false };
    end_rows(ctx, &[id.to_string()], Some(named))
}

/// #EXP-1731: a parent whose turn is over (not busy: background work included) runs no subagent any more; the
/// ones its device never closed end now, oldest first.
fn sweep_subagents(ctx: &mut Ctx, parent_id: &str) -> Vec<String> {
    let parent = ctx.row(parent_id);
    if parent.busy && is_live(parent) {
        return vec![];
    }
    let ids: Vec<String> = ordered(&ctx.state)
        .into_iter()
        .filter(|id| {
            let row = ctx.row(id);
            row.parent_id.as_deref() == Some(parent_id) && is_subagent(row) && is_live(row)
        })
        .collect();
    let mut ended = vec![];
    for id in &ids {
        ended.extend(end_subagent(ctx, id, None, false));
    }
    ended
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubagentData {
    session_id: Option<String>,
    #[serde(default)]
    device_id: Field<String>,
    key: Option<String>,
    fresh_id: Option<String>,
    status: Option<Status>,
    failed: Option<bool>,
    summary: Option<String>,
}

/// #EXP-1731: the device's subagent edge. The first `running` (or a late first `ended`) of a key under a parent
/// writes the row: one below the parent, its team, member, visibility and device, running and busy at once (never
/// queued, no brief, no first input, no card on the parent); later `running` edges are its progress, `ended` its End.
/// Every edge is a sign of life of the parent too.
fn subagent_edge(ctx: &mut Ctx, data: SubagentData) -> Step<StepResult> {
    let parent = session(&ctx.state, data.session_id.as_deref())?;
    let key = js::trim(data.key.as_deref().unwrap_or("")).to_string();
    if key.is_empty() {
        return refuse(ErrorCode::Invalid, text(&["subagentNoKey"]));
    }
    if is_subagent(&parent) {
        return refuse(ErrorCode::Invalid, text(&["subagentNoChildren"]));
    }
    // Like a report: a parent that ended, or a device it left, is ignored.
    let moved = match &data.device_id {
        Field::Missing => false,
        Field::Null => true,
        Field::Value(device) => *device != parent.device_id,
    };
    if !is_live(&parent) || moved {
        return Ok(StepResult::default());
    }
    let now = ctx.now;
    ctx.row_mut(&parent.id).last_activity_at = Some(now);
    let ended = data.status == Some(Status::Ended);
    let found = ordered(&ctx.state).into_iter().find(|id| {
        let row = ctx.row(id);
        row.parent_id.as_ref() == Some(&parent.id) && row.subagent_key.as_deref() == Some(key.as_str())
    });
    let id = match found {
        Some(id) => {
            let row = ctx.row_mut(&id);
            if !ended && !is_live(row) {
                // A resumed subagent (its CLI ran the same key again) is live again in place.
                row.status = Status::Running;
                row.busy = true;
                row.ended_at = None;
                row.updated_at = now;
            }
            id
        }
        None => {
            let created = insert_session(
                ctx,
                NewSession {
                    id: data.fresh_id.clone().unwrap_or_default(),
                    parent_id: Some(parent.id.clone()),
                    root_id: parent.root_id.clone(),
                    depth: parent.depth + 1,
                    team_id: parent.team_id.clone(),
                    user_id: parent.user_id.clone(),
                    shared: parent.shared,
                    device_id: parent.device_id.clone(),
                    started_by_agent_id: None,
                    continued_from_id: None,
                },
            )?;
            let row = ctx.row_mut(&created.id);
            row.subagent_key = Some(key.clone());
            row.status = Status::Running;
            row.busy = true;
            row.started_at = Some(now);
            created.id
        }
    };
    let row = ctx.row_mut(&id);
    row.last_activity_at = Some(now);
    if ended && is_live(row) {
        let ended_ids = end_subagent(ctx, &id, data.summary.as_deref(), data.failed == Some(true));
        return Ok(StepResult { ended_ids: Some(ended_ids), ..StepResult::session(&id) });
    }
    Ok(StepResult::session(&id))
}

// ── the device ───────────────────────────────────────────────────────────────

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaimData {
    session_id: Option<String>,
    device_id: Option<String>,
}

fn claim(ctx: &mut Ctx, data: ClaimData) -> Step<StepResult> {
    let row = session(&ctx.state, data.session_id.as_deref())?;
    if data.device_id.as_ref() != Some(&row.device_id) {
        return refuse(ErrorCode::Conflict, text(&["otherDevice"]));
    }
    if !is_live(&row) {
        return refuse(ErrorCode::Conflict, text(&["claimEnded"]));
    }
    let queued = row.status == Status::Queued;
    let first = queued && row.started_at.is_none();
    let now = ctx.now;
    {
        let row = ctx.row_mut(&row.id);
        if queued {
            row.status = Status::Running;
        }
        row.started_at = row.started_at.or(Some(now));
        if blocked_kind(row) == Some(BlockedKind::Unclaimed) {
            row.blocked = None;
            row.needs_input = false;
        }
        row.updated_at = now;
    }
    if first {
        // The brief's Request IS the first input: the claim delivers it, so the device never feeds it twice.
        let input = ctx.state.messages.iter_mut().find(|m| m.session_id == row.id && m.card.is_none() && is_pending_input(m));
        let (message_id, sealed) = match input {
            Some(input) => {
                input.pending = false;
                (Some(input.id.clone()), input.sealed)
            }
            None => (None, false),
        };
        ctx.effects.push(Effect::Brief { session_id: row.id.clone(), message_id, sealed });
    }
    if queued {
        let row = ctx.row(&row.id).clone();
        bus_line(ctx, &row, "session_claimed", text(&["claimed"]).to_string(), false, None, false);
    }
    Ok(StepResult::session(&row.id))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wall {
    kind: BlockedKind,
    since: Option<i64>,
    #[serde(default)]
    handled: Option<bool>,
    #[serde(default)]
    window: Field<String>,
    #[serde(default)]
    resets_at: Field<String>,
    #[serde(default)]
    resume: Field<bool>,
    #[serde(default)]
    resume_since: Field<i64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportData {
    session_id: Option<String>,
    #[serde(default)]
    device_id: Field<String>,
    status: Option<Status>,
    busy: Option<bool>,
    background: Option<bool>,
    needs_input: Option<bool>,
    #[serde(default)]
    blocked: Field<Wall>,
    lost: Option<String>,
    mid_turn: Option<bool>,
    /// #FEED-253: why the device ended the run itself (`rules.report.reasons`).
    end_reason: Option<String>,
    /// #FEED-359: the pull requests the session opened that are still open (the host names them).
    #[serde(default)]
    open_pull_requests: Vec<OpenPullRequest>,
}

/// #FEED-359: a child whose process went away (a device `ended` report with no `endReason`) while it still holds
/// work, a pull request it opened still open or a live child of its own (not a subagent), is never ended by it:
/// its run is gone, its work is not.
fn holds_work(state: &HubState, row: &HubSession, data: &ReportData) -> bool {
    if data.status != Some(Status::Ended)
        || data.end_reason.as_deref().is_some_and(|reason| !reason.is_empty())
        || row.parent_id.is_none()
        || row.agent_id.is_some()
        || is_subagent(row)
    {
        return false;
    }
    if data.open_pull_requests.iter().any(|pr| !pr.id.is_empty()) {
        return true;
    }
    state.sessions.values().any(|kid| kid.parent_id.as_deref() == Some(row.id.as_str()) && is_live(kid) && !is_subagent(kid))
}

fn report(ctx: &mut Ctx, data: ReportData) -> Step<StepResult> {
    let Some(row) = data.session_id.as_ref().and_then(|id| ctx.state.sessions.get(id)).cloned() else {
        return Ok(StepResult::default());
    };
    // An ended row stays ended; a device the session moved away from is ignored.
    let moved = match &data.device_id {
        Field::Missing => false,
        Field::Null => true,
        Field::Value(device) => *device != row.device_id,
    };
    if !is_live(&row) || moved {
        return Ok(StepResult::default());
    }
    let now = ctx.now;
    let mid_turn = data.mid_turn.unwrap_or(row.busy || row.status == Status::Running);
    if data.lost.as_deref().is_some_and(|lost| !lost.is_empty()) || holds_work(&ctx.state, &row, &data) {
        // The process went away without the agent finishing: never "done", never ended. Mid-turn = the silent
        // `restarted` interruption (its device continues it; the watchdog's resume rule catches one it does not).
        // #FEED-359: so does a child's `ended` report while it holds work (`holds_work`): idle, resumable in place.
        let kind = blocked_kind(&row);
        let flaggable = kind.is_none_or(|k| k == BlockedKind::Stuck || k.is_interruption());
        if kind == Some(BlockedKind::Stuck) {
            clear_blocked(ctx, &row.id, Some(BlockedKind::Stuck));
        }
        let row = ctx.row_mut(&row.id);
        row.status = Status::Idle;
        row.busy = false;
        row.background = false;
        if mid_turn && flaggable {
            row.blocked = Some(interruption(BlockedKind::Restarted, now, true, Some(now)));
        }
        row.last_activity_at = Some(now);
        row.updated_at = now;
        let id = row.id.clone();
        let swept = sweep_subagents(ctx, &id);
        return Ok(if swept.is_empty() { StepResult::session(&id) } else { StepResult { ended_ids: Some(swept), ..StepResult::session(&id) } });
    }
    // A chat ROOT that finished a turn and an agent's conversation survive their process (idle);
    // a child, or a root that never finished a turn (a refused launch), ends.
    let status = match data.status {
        Some(Status::Ended) if row.agent_id.is_some() || (row.parent_id.is_none() && row.last_turn_at.is_some()) => Some(Status::Idle),
        status => status,
    };
    if status == Some(Status::Ended) {
        ctx.row_mut(&row.id).busy = false;
        let mut ended_ids = sweep_subagents(ctx, &row.id);
        // #FEED-253: a run its device ended reports why, never a stale mid-work reply nor the fallback.
        let reason = data.end_reason.as_deref().and_then(|reason| rules().report.reasons.get(reason));
        let named = reason.map(|reason| Named { id: &row.id, summary: Some(reason.as_str()), summary_sealed: false });
        // #EXP-2335: without a reason the row itself says why it ended; its report stays its own.
        if reason.is_none() && !is_subagent(&row) {
            post(
                ctx,
                &row.id,
                Post {
                    author_kind: AuthorKind::System,
                    author_session_id: None,
                    body: copy::text(&["endProcessGone"]).to_string(),
                    card: None,
                    sealed: false,
                    waking: false,
                },
            );
        }
        ended_ids.extend(end_rows(ctx, std::slice::from_ref(&row.id), named));
        return Ok(StepResult { ended_ids: Some(ended_ids), ..StepResult::session(&row.id) });
    }
    let (blocked, handled) = match data.blocked {
        Field::Missing => (Field::Missing, false),
        Field::Null => (Field::Null, false),
        Field::Value(wall) => (
            Field::Value(Blocked {
                kind: wall.kind,
                since: wall.since.unwrap_or(now),
                window: wall.window,
                resets_at: wall.resets_at,
                resume: wall.resume,
                resume_since: wall.resume_since,
                extra: wall.extra,
            }),
            wall.handled == Some(true),
        ),
    };
    // EXP-1536: a failed start is never said as a wall (its reply already reached the sender);
    // the next report without `blocked` (the relaunch) clears it like `stuck` and the interruptions.
    let newly_blocked = blocked.value().is_some_and(|b| b.kind != BlockedKind::StartFailed)
        && row.blocked.is_none()
        && !handled;
    let next_blocked = match &blocked {
        Field::Missing => match &row.blocked {
            Some(b) if matches!(b.kind, BlockedKind::Stuck | BlockedKind::StartFailed) || b.kind.is_interruption() => None,
            // #FEED-235: a turn started on an undelivered (claimed) session.
            Some(b) if b.kind == BlockedKind::Unclaimed && data.busy == Some(true) => None,
            other => other.clone(),
        },
        other => other.value().cloned(),
    };
    // #FEED-267: the run itself spoke (a report naming neither busy nor status) and cleared a mid-turn
    // `device_offline`: it is running + busy again, as the heartbeat listing it would make it.
    let revived = row.blocked.as_ref().is_some_and(|b| b.kind == BlockedKind::DeviceOffline && b.resume.value() == Some(&true))
        && next_blocked.is_none()
        && data.busy.is_none()
        && status.is_none();
    let turn_ended = (data.busy == Some(false) && row.busy) || status == Some(Status::Idle);
    let was_blocked = row.blocked.is_some();
    let needs_input = if next_blocked.is_some() {
        Some(true)
    } else if data.needs_input.is_some() {
        data.needs_input
    } else if was_blocked {
        Some(false)
    } else {
        None
    };
    let cleared = was_blocked && next_blocked.is_none();
    {
        let row = ctx.row_mut(&row.id);
        if let Some(status) = status {
            row.status = status;
        }
        if let Some(busy) = data.busy {
            row.busy = busy;
        } else if status == Some(Status::Idle) {
            row.busy = false;
        }
        if revived {
            row.status = Status::Running;
            row.busy = true;
        }
        if data.busy == Some(false) || (data.busy.is_none() && status == Some(Status::Idle)) {
            row.background = false;
        } else if let Some(background) = data.background {
            row.background = background;
        }
        if let Some(needs_input) = needs_input {
            row.needs_input = needs_input;
        }
        row.blocked = next_blocked;
        if turn_ended {
            row.last_turn_at = Some(now);
        }
        row.last_activity_at = Some(now);
        row.updated_at = now;
    }
    if cleared {
        clear_blocked(ctx, &row.id, None);
    }
    if newly_blocked {
        let wall = blocked.value().unwrap();
        let body = copy::blocked_text(wall.window.value().map(String::as_str), wall.resets_at.value().map(String::as_str));
        let row = ctx.row(&row.id).clone();
        bus_line(ctx, &row, "session_blocked", body, true, None, true);
    }
    let swept = if is_subagent(&row) { vec![] } else { sweep_subagents(ctx, &row.id) };
    Ok(if swept.is_empty() { StepResult::session(&row.id) } else { StepResult { ended_ids: Some(swept), ..StepResult::session(&row.id) } })
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplyData {
    session_id: Option<String>,
    body: Option<String>,
    card: Option<Card>,
    sealed: Option<bool>,
    copies: Option<BTreeMap<String, String>>,
    /// #FEED-370: a device's notice about the session: only its parent hears it.
    notice: Option<bool>,
}

fn reply(ctx: &mut Ctx, data: ReplyData) -> Step<StepResult> {
    let Some(id) = data.session_id.filter(|id| ctx.state.sessions.contains_key(id)) else { return Ok(StepResult::default()) };
    let body = data.body.unwrap_or_default();
    if data.card.is_none() && js::trim(&body).is_empty() {
        return refuse(ErrorCode::Invalid, text(&["replyEmpty"]));
    }
    if data.card.as_ref().is_some_and(|card| !matches!(card, Card::Question { .. } | Card::Plan { .. })) {
        return refuse(ErrorCode::Invalid, text(&["replyCard"]));
    }
    let sealed = data.sealed == Some(true);
    let message_id = post(
        ctx,
        &id,
        Post { author_kind: AuthorKind::Agent, author_session_id: None, body: body.clone(), card: data.card.clone(), sealed, waking: false },
    );
    let now = ctx.now;
    let row = ctx.row_mut(&id);
    row.last_activity_at = Some(now);
    if data.card.is_some() {
        row.needs_input = true;
        row.updated_at = now;
    }
    let row = row.clone();
    match &data.card {
        Some(card) => bus_ask(ctx, &row, &message_id, card),
        None => bus_relay_turn(ctx, &row, &body, sealed, data.copies.unwrap_or_default(), data.notice == Some(true)),
    }
    Ok(StepResult { message_id: Field::Value(message_id), ..StepResult::session(&id) })
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConsumeData {
    session_id: Option<String>,
    message_ids: Option<Vec<String>>,
}

fn consume(ctx: &mut Ctx, data: ConsumeData) -> Step<StepResult> {
    let ids: HashSet<String> = data.message_ids.unwrap_or_default().into_iter().collect();
    for m in &mut ctx.state.messages {
        if Some(&m.session_id) == data.session_id.as_ref() && ids.contains(&m.id) && m.pending {
            m.pending = false;
        }
    }
    // #FEED-235: its device took input in = no longer undelivered.
    if let Some(id) = data.session_id.as_ref().filter(|id| !ids.is_empty() && ctx.state.sessions.contains_key(*id)) {
        let row = ctx.row(id);
        if is_working(row) && row.started_at.is_some() {
            let id = id.clone();
            clear_blocked(ctx, &id, Some(BlockedKind::Unclaimed));
            // #FEED-319: an offline-input flag (not mid-turn): its device is back and took the input in.
            if ctx.row(&id).blocked.as_ref().is_some_and(|b| b.kind == BlockedKind::DeviceOffline && b.resume != Field::Value(true)) {
                clear_blocked(ctx, &id, None);
            }
        }
    }
    Ok(StepResult { session_id: data.session_id, ..StepResult::default() })
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BeatData {
    device_id: Option<String>,
    live_session_ids: Option<Vec<Value>>,
    activity: Option<Vec<Activity>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Activity {
    #[serde(default)]
    session_id: Value,
    #[serde(default)]
    at: Value,
}

fn heartbeat(ctx: &mut Ctx, data: BeatData) -> Step<StepResult> {
    let now = ctx.now;
    let device_id = data.device_id.unwrap_or_default();
    let live = data.live_session_ids.map(|ids| clean_live_session_ids(&ids).0);
    ctx.state.devices.insert(device_id.clone(), HubDevice {
        id: device_id.clone(),
        last_seen_at: now,
        live_session_ids: live.clone(),
        label: ctx.state.devices.get(&device_id).and_then(|d| d.label.clone()),
    });
    // #EXP-1731: a subagent lives and dies with its parent's process, never in the device's live list.
    let hosted: Vec<String> =
        ordered(&ctx.state).into_iter().filter(|id| ctx.row(id).device_id == device_id && !is_subagent(ctx.row(id))).collect();
    // An offline-parked session: a listed one survived (busy again), an unlisted mid-turn one waits for its
    // device to continue it from now on (`resumeSince`), anything else is simply live again.
    for id in &hosted {
        let Some(blocked) = ctx.row(id).blocked.clone().filter(|b| b.kind == BlockedKind::DeviceOffline) else { continue };
        let resume = blocked.resume == Field::Value(true);
        match &live {
            Some(live) if resume && live.contains(id) => {
                let row = ctx.row_mut(id);
                row.status = Status::Running;
                row.busy = true;
                row.background = false;
                row.updated_at = now;
                clear_blocked(ctx, id, Some(BlockedKind::DeviceOffline));
            }
            Some(_) if resume => {
                if blocked.resume_since.is_nullish() {
                    let row = ctx.row_mut(id);
                    row.blocked = Some(Blocked { resume_since: Field::Value(now), ..blocked });
                    row.updated_at = now;
                }
            }
            _ => clear_blocked(ctx, id, Some(BlockedKind::DeviceOffline)),
        }
    }
    let mut latest: Vec<(String, i64)> = vec![];
    for entry in data.activity.unwrap_or_default() {
        let Some(id) = entry.session_id.as_str().filter(|id| is_valid_id(id)) else { continue };
        let Some(at) = entry.at.as_f64().filter(|at| at.is_finite()) else { continue };
        let at = at.min(now as f64) as i64;
        match latest.iter_mut().find(|(known, _)| known == id) {
            Some((_, prev)) => *prev = (*prev).max(at),
            None => latest.push((id.to_string(), at.max(0))),
        }
    }
    for (id, at) in latest {
        let Some(row) = ctx.state.sessions.get_mut(&id) else { continue };
        if row.device_id == device_id && is_working(row) && row.last_activity_at.is_none_or(|known| known < at) {
            row.last_activity_at = Some(at);
        }
    }
    if let Some(live) = &live {
        // A busy session the host no longer runs: its process died under a living device (silent).
        for id in &hosted {
            let row = ctx.row_mut(id);
            if row.status != Status::Running || !row.busy || (!live.is_empty() && live.contains(id)) {
                continue;
            }
            row.status = Status::Idle;
            row.busy = false;
            row.background = false;
            row.blocked = Some(interruption(BlockedKind::Restarted, now, true, Some(now)));
            row.updated_at = now;
        }
        for id in &hosted {
            let row = ctx.row(id);
            if live.contains(id) && is_working(row) && blocked_kind(row) == Some(BlockedKind::Stuck) {
                clear_blocked(ctx, id, Some(BlockedKind::Stuck));
            }
        }
    }
    Ok(StepResult::default())
}

// ── the watchdog ─────────────────────────────────────────────────────────────

fn online(ctx: &Ctx, device_id: &str) -> bool {
    ctx.state.devices.get(device_id).is_some_and(|d| d.last_seen_at >= ctx.now - rules().watchdog.online_window_seconds * 1000)
}

/// #FEED-210: the run itself spoke to the server inside the online window
/// (an MCP call, a push: `last_activity_at`): it and its device are up,
/// whatever the device's beat says.
fn spoke_lately(ctx: &Ctx, row: &HubSession) -> bool {
    row.last_activity_at
        .is_some_and(|at| at >= ctx.now - rules().watchdog.online_window_seconds * 1000 && at <= ctx.now)
}

fn liveness(row: &HubSession) -> i64 {
    row.updated_at.max(row.last_activity_at.unwrap_or(row.updated_at))
}

/// #FEED-235: a claimed first Request no turn closed for: an input row, nothing of the session's own and
/// (#FEED-267) no closed turn either: a turn that ends quiet writes no agent row, its close stamps `last_turn_at`.
fn unanswered(row: &HubSession, id: &str, mine: &[&HubMessage]) -> bool {
    row.last_turn_at.is_none()
        && mine.iter().any(|m| m.card.is_none() && is_pending_input(m))
        && !mine.iter().any(|m| m.author_kind == AuthorKind::Agent && m.author_session_id.as_deref().is_none_or(|a| a == id))
}

fn tick(ctx: &mut Ctx) -> Step<StepResult> {
    let w = &rules().watchdog;
    let now = ctx.now;
    // #EXP-1731: the watchdog never flags a subagent row: its liveness is its parent's (sweep_subagents ends strays).
    let watched: Vec<String> = ordered(&ctx.state).into_iter().filter(|id| !is_subagent(ctx.row(id))).collect();
    // Unclaimed: queued past unclaimedMinutes, flagged once.
    for id in watched.clone() {
        let row = ctx.row(&id);
        if row.status != Status::Queued || row.started_at.is_some() || row.blocked.is_some() || row.created_at >= now - w.unclaimed_minutes * MIN {
            continue;
        }
        let row = ctx.row_mut(&id);
        row.blocked = Some(flag(BlockedKind::Unclaimed, now));
        row.needs_input = true;
        row.updated_at = now;
        let row = row.clone();
        bus_line(ctx, &row, "session_unclaimed", copy::unclaimed_text(), true, None, true);
    }
    // Stalled input: its host is nudged again every tick while it lasts.
    let mut nudged = HashSet::new();
    for id in watched.clone() {
        let row = ctx.row(&id);
        if !is_working(row) || blocked_kind(row) == Some(BlockedKind::DeviceOffline) || !ctx.state.devices.contains_key(&row.device_id) {
            continue;
        }
        let stalled =
            ctx.state.messages.iter().any(|m| m.session_id == id && m.pending && m.at < now - w.nudge_minutes * MIN && is_pending_input(m));
        if stalled && nudged.insert(row.device_id.clone()) {
            ctx.effects.push(Effect::Nudge { device_id: row.device_id.clone() });
        }
    }
    // #FEED-235 Undelivered: input its ONLINE host ran no turn for (pending past the nudges, or a claimed first
    // Request with no turn closed since: every close writes the agent's own row) = `unclaimed` on a person, said
    // once (waking).
    let cutoff = now - w.undelivered_minutes * MIN;
    for id in watched.clone() {
        let row = ctx.row(&id);
        if !is_working(row) || row.busy || row.blocked.is_some() || !online(ctx, &row.device_id) {
            continue;
        }
        let Some(started_at) = row.started_at else { continue };
        let mine: Vec<&HubMessage> = ctx.state.messages.iter().filter(|m| m.session_id == id).collect();
        let pending = mine.iter().any(|m| m.pending && m.at < cutoff && is_pending_input(m));
        let unstarted = started_at < cutoff && unanswered(row, &id, &mine);
        if !pending && !unstarted {
            continue;
        }
        let row = ctx.row_mut(&id);
        row.blocked = Some(flag(BlockedKind::Unclaimed, now));
        row.needs_input = true;
        row.updated_at = now;
        let row = row.clone();
        bus_line(ctx, &row, "session_unclaimed", copy::undelivered_text(), true, None, true);
    }
    // #FEED-257 Drained: a claimed session's `unclaimed` flag whose input is gone without a consume by its device
    // (a newer pr_merge line superseded it, a person removed it): nothing left to deliver and its first Request
    // answered (or none) = cleared, silent; needsInput re-derived from its open cards.
    for id in watched.clone() {
        let row = ctx.row(&id);
        if !is_working(row) || blocked_kind(row) != Some(BlockedKind::Unclaimed) || row.started_at.is_none() {
            continue;
        }
        let mine: Vec<&HubMessage> = ctx.state.messages.iter().filter(|m| m.session_id == id).collect();
        let pending = mine.iter().any(|m| m.pending && is_pending_input(m));
        if !pending && !unanswered(row, &id, &mine) {
            clear_blocked(ctx, &id, Some(BlockedKind::Unclaimed));
        }
    }
    // Stuck: busy with no sign of life, unless its online host lists it live.
    for id in watched.clone() {
        let row = ctx.row(&id);
        let alive = liveness(row);
        if !is_working(row) || !row.busy || row.blocked.is_some() {
            continue;
        }
        if row.background && alive >= now - w.background_stuck_minutes * MIN {
            continue;
        }
        if alive >= now - w.stuck_minutes * MIN {
            continue;
        }
        let listed = ctx.state.devices.get(&row.device_id).and_then(|d| d.live_session_ids.as_ref()).is_some_and(|ids| ids.contains(&id));
        if online(ctx, &row.device_id) && listed {
            continue;
        }
        let row = ctx.row_mut(&id);
        row.blocked = Some(flag(BlockedKind::Stuck, now));
        row.needs_input = true;
        row.updated_at = now;
        let row = row.clone();
        bus_line(ctx, &row, "session_stuck", copy::stuck_text(copy::silent_minutes(Some(alive), now)), true, None, true);
    }
    // #FEED-211: a parked run that spoke to the server itself AFTER its flag (an MCP call, a push) is alive:
    // busy again, the flag cleared, though its device's beat is still late.
    for id in watched.clone() {
        let row = ctx.row(&id);
        let Some(b) = &row.blocked else { continue };
        if !is_working(row) || b.kind != BlockedKind::DeviceOffline || b.resume != Field::Value(true) {
            continue;
        }
        if !row.last_activity_at.is_some_and(|at| at > b.since) || !spoke_lately(ctx, row) {
            continue;
        }
        let row = ctx.row_mut(&id);
        row.status = Status::Running;
        row.busy = true;
        row.background = false;
        row.updated_at = now;
        clear_blocked(ctx, &id, Some(BlockedKind::DeviceOffline));
    }
    // Offline host: a busy run is interrupted (resume, silent); a claimed one between turns just reads idle.
    for id in watched.clone() {
        let row = ctx.row(&id);
        if !is_working(row) || !row.busy || row.blocked.is_some() || online(ctx, &row.device_id) || spoke_lately(ctx, row) {
            continue;
        }
        let row = ctx.row_mut(&id);
        row.status = Status::Idle;
        row.busy = false;
        row.background = false;
        row.blocked = Some(interruption(BlockedKind::DeviceOffline, now, true, None));
        row.updated_at = now;
    }
    for id in watched.clone() {
        let row = ctx.row(&id);
        if row.status == Status::Running && !row.busy && !online(ctx, &row.device_id) {
            let row = ctx.row_mut(&id);
            row.status = Status::Idle;
            row.updated_at = now;
        }
    }
    // #FEED-319 Offline input: input waiting past undeliveredMinutes on a claimed session between turns (or a failed
    // start) whose known host is offline = `device_offline` without resume, on a person, said once; it stays on its device.
    for id in watched.clone() {
        let row = ctx.row(&id);
        if !is_working(row) || row.busy || row.started_at.is_none() || row.blocked.as_ref().is_some_and(|b| b.kind != BlockedKind::StartFailed) {
            continue;
        }
        let Some(device) = ctx.state.devices.get(&row.device_id) else { continue };
        if online(ctx, &row.device_id) || spoke_lately(ctx, row) {
            continue;
        }
        if !ctx.state.messages.iter().any(|m| m.session_id == id && m.pending && m.at < cutoff && is_pending_input(m)) {
            continue;
        }
        let body = copy::offline_input_text(device.label.as_deref());
        let row = ctx.row_mut(&id);
        row.blocked = Some(interruption(BlockedKind::DeviceOffline, now, false, None));
        row.needs_input = true;
        row.updated_at = now;
        let row = row.clone();
        bus_line(ctx, &row, "session_interrupted", body, true, None, true);
    }
    // Unresumed: an interruption its device has not continued resumeMinutes after it could = on a person, said once.
    for id in watched.clone() {
        let row = ctx.row(&id);
        let Some(b) = &row.blocked else { continue };
        if !is_working(row) || !b.kind.is_interruption() || row.needs_input || b.resume != Field::Value(true) {
            continue;
        }
        if !b.resume_since.value().is_some_and(|since| *since < now - w.resume_minutes * MIN) {
            continue;
        }
        let row = ctx.row_mut(&id);
        row.needs_input = true;
        row.updated_at = now;
        let row = row.clone();
        bus_line(ctx, &row, "session_interrupted", copy::unresumed_text(), true, None, true);
    }
    // Offline too long: a cut run whose device never came back = on a person, said once.
    for id in watched.clone() {
        let row = ctx.row(&id);
        let Some(b) = &row.blocked else { continue };
        if !is_working(row) || b.kind != BlockedKind::DeviceOffline || row.needs_input || b.resume != Field::Value(true) {
            continue;
        }
        if !b.resume_since.is_nullish() || b.since >= now - w.offline_minutes * MIN {
            continue;
        }
        let row = ctx.row_mut(&id);
        row.needs_input = true;
        row.updated_at = now;
        let row = row.clone();
        bus_line(ctx, &row, "session_interrupted", copy::offline_text(), true, None, true);
    }
    // A usage wall whose reset passed: cleared, silently.
    for id in watched.clone() {
        let row = ctx.row(&id);
        let Some(b) = row.blocked.as_ref().filter(|b| b.kind == BlockedKind::RateLimit) else { continue };
        let Some(resets_at) = b.resets_at.value().filter(|r| !r.is_empty()) else { continue };
        if is_working(row) && js::date_parse(resets_at).is_some_and(|at| at <= now) {
            clear_blocked(ctx, &id, Some(BlockedKind::RateLimit));
        }
    }
    // #NEW-49: a time watch whose time came fires (one line per watcher, the earliest due one's label).
    fire_watches(ctx, |watch| watch.kind == WatchKind::At && watch.at.is_some_and(|at| at <= now), |fired, offline| {
        // #FEED-320: due while its host is offline = it waits for the device, so the line says when it was due.
        copy::watch_at_text(&fired.label, offline)
    }, None);
    dangling(ctx, &watched);
    Ok(StepResult::default())
}

/// #EXP-2383: the session's own dangling line (a server wake on itself: `watch_fired` without a watch).
fn is_dangling_line(id: &str, m: &HubMessage, body: &str) -> bool {
    m.session_id == id
        && m.body == body
        && matches!(&m.card, Some(Card::Event(card)) if card.event == "watch_fired" && card.watch_id.is_none())
}

/// #EXP-2383 Dangling: an UNATTENDED session (a child, a root an agent started or a live session watches; never an
/// agent's conversation or a subagent) between turns with nothing left to wake it (no pending input, no open card of
/// its own, no live sub-session, no watch, its host up) whose last turn closed more than danglingMinutes ago hears it
/// ONCE on itself (a waking wake line). Only new input after that line re-arms it; if the turn it caused leaves it
/// dangling another danglingMinutes, its listeners hear it once (never on itself again).
/// #EXP-2383 (watchdog.json DANGLING): only a last turn closed within this many danglingMinutes counts.
const DANGLING_WINDOW: i64 = 6;

fn dangling(ctx: &mut Ctx, watched: &[String]) {
    let now = ctx.now;
    let cutoff = now - rules().watchdog.dangling_minutes * MIN;
    // A stretch older than DANGLING_WINDOW × danglingMinutes is left alone: a deploy never wakes every forgotten session.
    let oldest = now - DANGLING_WINDOW * rules().watchdog.dangling_minutes * MIN;
    let line_body = copy::dangling_text();
    let listeners_body = copy::dangling_listeners_text();
    let mut nudged = HashSet::new();
    for id in watched {
        let row = ctx.row(id);
        if !is_working(row) || row.busy || row.blocked.is_some() || row.needs_input || row.started_at.is_none() || row.agent_id.is_some() {
            continue;
        }
        let Some(last_turn_at) = row.last_turn_at.filter(|at| *at < cutoff && *at >= oldest) else { continue };
        if !row.wake_on.is_empty() || !row.watches.is_empty() {
            continue;
        }
        if !online(ctx, &row.device_id) && !spoke_lately(ctx, row) {
            continue;
        }
        let listeners = bus_listeners(&ctx.state, row);
        if row.parent_id.is_none() && row.started_by_agent_id.is_none() && listeners.is_empty() {
            continue;
        }
        if live_subtree(&ctx.state, row).iter().any(|kid| kid != id) {
            continue;
        }
        let mine: Vec<&HubMessage> = ctx.state.messages.iter().filter(|m| m.session_id == *id).collect();
        if mine.iter().any(|m| m.pending && is_pending_input(m)) || open_cards(&ctx.state, id) {
            continue;
        }
        let line_at = mine.iter().rev().find(|m| is_dangling_line(id, m, &line_body)).map(|m| m.at);
        let rearmed = match line_at {
            None => true,
            Some(at) => mine.iter().any(|m| m.at > at && is_pending_input(m) && !is_dangling_line(id, m, &line_body)),
        };
        if rearmed {
            let device_id = row.device_id.clone();
            post(
                ctx,
                id,
                Post {
                    author_kind: AuthorKind::User,
                    author_session_id: None,
                    body: line_body.clone(),
                    card: Some(Card::Event(EventCard::session("watch_fired", id))),
                    sealed: false,
                    waking: true,
                },
            );
            if nudged.insert(device_id.clone()) {
                ctx.effects.push(Effect::Nudge { device_id });
            }
            continue;
        }
        let line_at = line_at.unwrap_or_default();
        if last_turn_at <= line_at {
            continue;
        }
        let said = ctx.state.messages.iter().any(|m| {
            m.at > line_at
                && m.author_session_id.as_deref() == Some(id.as_str())
                && m.body == listeners_body
                && matches!(&m.card, Some(Card::Event(card)) if card.event == "session_interrupted")
        });
        if !said {
            let row = row.clone();
            bus_line(ctx, &row, "session_interrupted", listeners_body.clone(), true, None, false);
        }
    }
}

// ── wake-ups: schedules and events ───────────────────────────────────────────

fn trees_moved(ctx: &Ctx, agent: &HubAgent, since: i64) -> bool {
    // #EXP-1720: an Assistant's chats span its conversation's teams.
    let teams = match ctx.state.sessions.get(&agent.root_session_id) {
        Some(conversation) if agent.role == AgentRole::Assistant => tree_teams(&ctx.state, conversation),
        _ => vec![agent.team_id.clone()],
    };
    let rows: Vec<&HubSession> = ctx.state.sessions.values().filter(|row| teams.contains(&row.team_id)).collect();
    let moved = |row: &&HubSession| row.last_activity_at.is_some_and(|at| at > since);
    if agent.role == AgentRole::Assistant {
        // An Assistant watches all its member's chats; its own conversation's turns are not news, its children are.
        // #EXP-1735: a team's lead also watches the work that reports to it.
        return rows.iter().any(|row| {
            row.user_id == agent.owner_id && (row.agent_id.as_ref() != Some(&agent.id) || row.id != row.root_id) && moved(row)
        }) || ctx.state.sessions.values().any(|row| moved(&row) && lead_of(&ctx.state, row).as_ref() == Some(&agent.id));
    }
    let started_by = |row: &HubSession| row.started_by_agent_id.as_ref() == Some(&agent.id);
    let roots: HashSet<&str> = rows
        .iter()
        .filter(|row| row.id == row.root_id && (started_by(row) || row.agent_id.as_ref() == Some(&agent.id)))
        .map(|row| row.id.as_str())
        .collect();
    let tree: Vec<&&HubSession> = rows
        .iter()
        .filter(|row| roots.contains(row.root_id.as_str()) && (started_by(&ctx.state.sessions[&row.root_id]) || row.id != row.root_id))
        .collect();
    tree.is_empty() || tree.into_iter().any(moved)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScheduleData {
    agent_id: Option<String>,
    due: Option<Vec<Due>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Due {
    trigger_id: String,
    cron: String,
    tz: Option<String>,
    at: i64,
}

fn is_tick(card: &Option<Card>) -> bool {
    matches!(card, Some(Card::Event(e)) if e.event == "trigger_fired" && e.event_id == Field::Null && e.trigger_id != Field::Null)
}

fn schedule(ctx: &mut Ctx, data: ScheduleData) -> Step<StepResult> {
    let Some(agent) = data.agent_id.as_ref().and_then(|id| ctx.state.agents.get(id)).cloned() else {
        return refuse(ErrorCode::NotFound, "Agent not found");
    };
    let schedules: Vec<&Trigger> = agent.triggers.iter().filter(|t| t.kind == TriggerKind::Schedule && t.enabled != Some(false)).collect();
    let due: Vec<Due> = data.due.unwrap_or_default().into_iter().filter(|d| schedules.iter().any(|t| t.id == d.trigger_id)).collect();
    let last_fired = schedules.iter().filter_map(|t| agent.fired_at.get(&t.id)).max().copied();
    // #EXP-2585: a due schedule carrying a prompt is its own work: never skipped as quiet.
    let prompted = due.iter().any(|d| schedules.iter().any(|t| t.id == d.trigger_id && t.prompt.as_deref().is_some_and(|p| !p.is_empty())));
    if due.is_empty() || (!prompted && last_fired.is_some_and(|since| !trees_moved(ctx, &agent, since))) {
        return Ok(StepResult::default());
    }
    let caught_up = rules().trigger.caught_up_after_minutes * MIN;
    let body = due.iter().map(|d| copy::schedule_text(&d.cron, d.tz.as_deref(), ctx.now - d.at > caught_up)).collect::<Vec<_>>().join("\n");
    let conversation = session(&ctx.state, Some(&agent.root_session_id))?;
    // Never stacks: an unread tick takes the newer text; a read one nobody answered is re-armed; else a new card.
    let tick = ctx.state.messages.iter().rposition(|m| m.session_id == conversation.id && is_tick(&m.card));
    let answered = tick.is_some_and(|i| {
        let t = &ctx.state.messages[i];
        ctx.state.messages.iter().any(|m| m.session_id == conversation.id && m.author_kind == AuthorKind::User && m.id != t.id && m.at > t.at)
    });
    let message_id = match tick.filter(|i| ctx.state.messages[*i].pending || !answered) {
        Some(i) => {
            let tick = &mut ctx.state.messages[i];
            let rearm = !tick.pending;
            tick.body = body.clone();
            tick.pending = true;
            let id = tick.id.clone();
            ctx.effects.push(Effect::Edit { message_id: id.clone(), body, waking: true });
            if rearm {
                ctx.effects.push(Effect::Nudge { device_id: conversation.device_id.clone() });
            }
            id
        }
        None => {
            let card = EventCard {
                event: "trigger_fired".into(),
                session_id: None,
                pull_request_id: None,
                agent_id: Some(agent.id.clone()),
                trigger_id: Field::Value(due[0].trigger_id.clone()),
                event_id: Field::Null,
                name: Field::Null,
                watch_id: None,
            };
            let id = post(
                ctx,
                &conversation.id,
                Post { author_kind: AuthorKind::User, author_session_id: None, body, card: Some(Card::Event(card)), sealed: false, waking: true },
            );
            ctx.effects.push(Effect::Nudge { device_id: conversation.device_id.clone() });
            id
        }
    };
    let fired = &mut ctx.state.agents.get_mut(&agent.id).expect("the agent").fired_at;
    for d in &due {
        fired.insert(d.trigger_id.clone(), d.at);
    }
    Ok(StepResult { message_id: Field::Value(message_id), ..StepResult::session(&conversation.id) })
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EmittedData {
    name: Option<String>,
    team_id: Option<String>,
    session_id: Option<String>,
    emitted_by: Option<String>,
    payload: Option<Value>,
}

fn emitted(ctx: &mut Ctx, data: EmittedData, event_id: &str) -> Step<StepResult> {
    let name = data.name.unwrap_or_default();
    let team_id = data.team_id.unwrap_or_else(|| default_session("teamId"));
    let origin = data.session_id.as_ref().filter(|id| !id.is_empty()).and_then(|id| ctx.state.sessions.get(id));
    let emitter = origin.and_then(|origin| tree_agent_id(ctx.state.sessions.get(&origin.root_id).unwrap_or(origin)));
    let payload = data.payload.unwrap_or_else(|| Value::Object(Map::new()));
    let agents: Vec<HubAgent> = ctx.state.agents.values().cloned().collect();
    for agent in agents {
        if agent.team_id != team_id || Some(&agent.id) == emitter.as_ref() {
            continue;
        }
        for trigger in &agent.triggers {
            if trigger.kind != TriggerKind::Event || trigger.enabled == Some(false) || trigger.name.as_ref() != Some(&name) {
                continue;
            }
            let conversation = session(&ctx.state, Some(&agent.root_session_id))?;
            let card = EventCard {
                event: "trigger_fired".into(),
                session_id: None,
                pull_request_id: None,
                agent_id: Some(agent.id.clone()),
                trigger_id: Field::Value(trigger.id.clone()),
                event_id: Field::Value(event_id.to_string()),
                name: Field::Value(name.clone()),
                watch_id: None,
            };
            post(
                ctx,
                &conversation.id,
                Post {
                    author_kind: AuthorKind::User,
                    author_session_id: None,
                    body: copy::event_text(&name, data.emitted_by.as_deref().unwrap_or("server"), &payload),
                    card: Some(Card::Event(card)),
                    sealed: false,
                    waking: true,
                },
            );
            ctx.effects.push(Effect::Nudge { device_id: conversation.device_id.clone() });
        }
    }
    Ok(StepResult::default())
}

// ── the reducer ──────────────────────────────────────────────────────────────

fn parse<T: DeserializeOwned>(data: &Value, kind: &str) -> Step<T> {
    serde_json::from_value(data.clone()).map_err(|e| Failure::new(ErrorCode::Invalid, &format!("Invalid {kind} data: {e}")))
}

fn data_str<'a>(data: &'a Value, key: &str) -> Option<&'a str> {
    data.get(key).and_then(Value::as_str)
}

#[derive(Debug, Default, Deserialize)]
struct OpenPullRequest {
    #[serde(default)]
    id: String,
    #[serde(default)]
    number: i64,
}

/// #EXP-2581 PARK: a session's OWN End (`endedBy` = itself) while pull requests it opened are still open (the host
/// names them, `openPullRequests`) does not end it: it stays live (no kill, its turn simply finishes), waits on each
/// PR's CI and close (`pr_checks` + `pr_closed` watches, labels copy.parkWatchChecks / parkWatchClosed, ids
/// `park:<prId>:checks|closed`; held ones are kept, the watch cap does not refuse them) and its live parent hears one
/// WAKING server line (copy.parked). A merge or close wakes it in place; its next End (no open PR left) ends it.
fn park(ctx: &mut Ctx, top: &HubSession, data: &Value) -> Option<StepResult> {
    let own = matches!(copy::EndActor::from_value(data.get("endedBy")), Some(copy::EndActor::Session { ref id, .. }) if *id == top.id);
    let open: Vec<OpenPullRequest> = data
        .get("openPullRequests")
        .and_then(|value| serde_json::from_value::<Vec<OpenPullRequest>>(value.clone()).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|pr| !pr.id.is_empty())
        .collect();
    if !own || open.is_empty() || !is_live(top) || top.agent_id.is_some() || is_subagent(top) {
        return None;
    }
    for pr in &open {
        let number = pr.number.to_string();
        for (kind, suffix, label) in [(WatchKind::PrChecks, "checks", "parkWatchChecks"), (WatchKind::PrClosed, "closed", "parkWatchClosed")] {
            let watch = Watch {
                id: format!("park:{}:{suffix}", pr.id),
                kind,
                subject_id: Some(pr.id.clone()),
                status: None,
                at: None,
                label: fill(text(&[label]), &[("number", &number)]),
                fired: None,
            };
            if !ctx.row(&top.id).watches.iter().any(|held| same_watch(held, &watch)) {
                ctx.row_mut(&top.id).watches.push(watch);
            }
        }
    }
    let now = ctx.now;
    ctx.row_mut(&top.id).updated_at = now;
    let prs = open.iter().map(|pr| format!("#{}", pr.number)).collect::<Vec<_>>().join(", ");
    let parent = top.parent_id.as_ref().and_then(|id| ctx.state.sessions.get(id)).filter(|row| is_live(row)).map(|row| row.id.clone());
    if let Some(parent) = parent {
        let body = fill(text(&["parked"]), &[("session", &copy::end_session_label(&top.id, None)), ("prs", &prs)]);
        post(ctx, &parent, Post { author_kind: AuthorKind::System, author_session_id: None, body, card: None, sealed: false, waking: true });
    }
    Some(StepResult {
        ended_ids: Some(vec![]),
        parked: Some(open.into_iter().map(|pr| pr.id).collect()),
        warning: Some(fill(text(&["parkedSelf"]), &[("prs", &prs)])),
        ..StepResult::session(&top.id)
    })
}

fn step(ctx: &mut Ctx, event: &HubEvent, data: &Value) -> Step<StepResult> {
    let caller = |ctx: &Ctx| -> Step<Option<HubSession>> {
        match data_str(data, "callerId").filter(|id| !id.is_empty()) {
            Some(id) => session(&ctx.state, Some(id)).map(Some),
            None => Ok(None),
        }
    };
    match event.kind.as_str() {
        "send.start" => {
            let send: SendData = parse(data, &event.kind)?;
            let caller = caller(ctx)?;
            if send.parent_id.as_deref().is_some_and(|id| !id.is_empty()) {
                start_child(ctx, &send, caller.as_ref())
            } else if send.wake_on.as_ref().is_some_and(|ids| !ids.is_empty()) {
                // #EXP-2600: a wakeOn with no session named is a mistaken self-wake, never a new root.
                refuse(ErrorCode::Invalid, text(&["wakeOnNeedsTarget"]))
            } else {
                start_root(ctx, &send, caller.as_ref())
            }
        }
        "send.message" => {
            let send: SendData = parse(data, &event.kind)?;
            let caller = caller(ctx)?;
            send_message(ctx, &send, caller.as_ref())
        }
        "send.watch" => {
            let watcher = data_str(data, "watcherId").unwrap_or_default().to_string();
            let ids: Vec<String> = data.get("ids").and_then(|ids| serde_json::from_value(ids.clone()).ok()).unwrap_or_default();
            let watches: Vec<Watch> = match data.get("watches").filter(|w| !w.is_null()) {
                Some(watches) => parse(watches, &event.kind)?,
                None => vec![],
            };
            // #NEW-49: event watches first (a refusal changes nothing), then the sessions; both count against one cap.
            let known = ctx.state.sessions.get(&watcher).map(is_live);
            if known == Some(true) {
                watch_events(ctx, &watcher, &watches)?;
            }
            watch_sessions(ctx, &watcher, &ids);
            if known.is_some() && watch_count(ctx.row(&watcher)) > rules().watch.max_per_session {
                return refuse(ErrorCode::Limit, &copy::too_many_watches_text());
            }
            Ok(StepResult { session_id: data_str(data, "watcherId").map(str::to_string), ..StepResult::default() })
        }
        "send.unwatch" => {
            // #NEW-49: a watch cancelled (by its id, or a watched session's id); unknown ids drop silently.
            let row = session(&ctx.state, data_str(data, "sessionId"))?;
            let ids: HashSet<String> = data.get("ids").and_then(|ids| serde_json::from_value(ids.clone()).ok()).unwrap_or_default();
            let row = ctx.row_mut(&row.id);
            row.watches.retain(|watch| !ids.contains(&watch.id));
            row.wake_on.retain(|id| !ids.contains(id));
            Ok(StepResult::session(&row.id))
        }
        "watch.fire" => {
            let kind = data_str(data, "kind").unwrap_or_default();
            let subject_id = data_str(data, "subjectId").unwrap_or_default();
            let status = data_str(data, "status");
            let body = data_str(data, "text").unwrap_or_default().to_string();
            // #EXP-2384: CI settling keeps its watches, once per head and state (the text when no head is named).
            let settled = (kind == "pr_checks").then(|| match data_str(data, "headSha").filter(|sha| !sha.is_empty()) {
                Some(sha) => format!("{sha}:{}", data_str(data, "state").unwrap_or_default()),
                None => body.clone(),
            });
            fire_watches(ctx, |watch| fires(watch, kind, subject_id, status), |_, _| body.clone(), settled.as_deref());
            Ok(StepResult::default())
        }
        "session.end" => {
            let top = session(&ctx.state, data_str(data, "sessionId"))?;
            if let Some(parked) = park(ctx, &top, data) {
                return Ok(parked);
            }
            // #FEED-192: ending never needs an encrypted body: a plaintext summary into a keyed tree is dropped, never stored.
            let summary_sealed = data.get("summarySealed") == Some(&Value::Bool(true));
            let plain_summary = !js::trim(data_str(data, "summary").unwrap_or("")).is_empty() && !summary_sealed;
            let keyed = ctx.state.sessions.get(&top.root_id).is_some_and(|root| root.seal_epoch.is_some());
            let dropped = plain_summary && keyed;
            let summary = if dropped { None } else { data_str(data, "summary") };
            // #EXP-2335: a working descendant (and the chain above it) is spared: it finishes its turn, then ends itself.
            let subtree = live_subtree(&ctx.state, &top);
            let spared = spared_on_end(&ctx.state, &subtree, &top.id);
            let cause = copy::EndCause {
                top_id: top.id.clone(),
                actor: copy::EndActor::from_value(data.get("endedBy")),
                summary: summary.map(str::to_string),
                summary_sealed: summary_sealed || dropped,
            };
            let ending: Vec<String> = subtree.iter().filter(|id| !spared.contains(*id)).cloned().collect();
            let named = Named { id: &top.id, summary, summary_sealed };
            let ended_ids = end_rows_for(ctx, &ending, Some(named), Some(&cause));
            for id in &subtree {
                let row = ctx.row(id);
                if !spared.contains(id) || is_subagent(row) || row.agent_id.is_some() {
                    continue;
                }
                let body = copy::end_spared_text(row.busy, &cause);
                post(ctx, id, Post { author_kind: AuthorKind::System, author_session_id: None, body, card: None, sealed: false, waking: true });
            }
            Ok(StepResult { ended_ids: Some(ended_ids), ..StepResult::session(&top.id) })
        }
        "session.pr_opened" => {
            let opener = session(&ctx.state, data_str(data, "sessionId"))?;
            let field = |key: &str| js::to_string(data.get(key).unwrap_or(&Value::String("undefined".into())));
            let body = copy::pr_opened_text(&field("number"), &field("url"));
            bus_line(ctx, &opener, "pr_opened", body, true, data_str(data, "pullRequestId"), true);
            Ok(StepResult::session(&opener.id))
        }
        "device.claim" => claim(ctx, parse(data, &event.kind)?),
        "device.report" => report(ctx, parse(data, &event.kind)?),
        "device.reply" => reply(ctx, parse(data, &event.kind)?),
        "device.consume" => consume(ctx, parse(data, &event.kind)?),
        "device.subagent" => subagent_edge(ctx, parse(data, &event.kind)?),
        "device.heartbeat" => heartbeat(ctx, parse(data, &event.kind)?),
        "watchdog.tick" => tick(ctx),
        "trigger.schedule" => schedule(ctx, parse(data, &event.kind)?),
        "trigger.event" => emitted(ctx, parse(data, &event.kind)?, &event.id),
        kind => refuse(ErrorCode::Invalid, &format!("Unknown event {kind}")),
    }
}

/// One event → the next state, the effects to apply and the step's result (or an eCore refusal, state unchanged).
pub fn reduce(state: &HubState, event: &HubEvent) -> Outcome {
    let mut ctx = Ctx { state: state.clone(), effects: vec![], now: event.at };
    let data = if event.data.is_null() { Value::Object(Map::new()) } else { event.data.clone() };
    match step(&mut ctx, event, &data) {
        Ok(result) => Outcome { state: ctx.state, effects: ctx.effects, result: Some(result), failure: None },
        Err(failure) => Outcome { state: state.clone(), effects: vec![], result: None, failure: Some(failure) },
    }
}

fn merged(layers: &[&Value]) -> Value {
    let mut out = Map::new();
    for layer in layers {
        if let Value::Object(map) = layer {
            for (key, value) in map {
                if key != "$comment" {
                    out.insert(key.clone(), value.clone());
                }
            }
        }
    }
    Value::Object(out)
}

fn list<'a>(given: &'a Value, key: &str) -> &'a [Value] {
    given.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// A fixture's `given` with rules.json `defaults` filled in: rootId and depth follow parentId, a child
/// shares its root's `shared` unless it names its own.
pub fn hydrate(given: &Value) -> Result<HubState, String> {
    let d = &rules().defaults;
    let mut state = HubState::default();
    let rows = list(given, "sessions");
    let by_id: BTreeMap<&str, &Value> = rows.iter().filter_map(|row| Some((row.get("id")?.as_str()?, row))).collect();
    fn place(by_id: &BTreeMap<&str, &Value>, row: &Value, depth_left: usize) -> Result<(String, i64), String> {
        let id = row["id"].as_str().ok_or("given: a session without an id")?;
        let Some(parent_id) = row.get("parentId").and_then(Value::as_str).filter(|p| !p.is_empty()) else {
            return Ok((id.to_string(), 0));
        };
        let parent = by_id.get(parent_id).ok_or(format!("given: {id}'s parent {parent_id} is missing"))?;
        if depth_left == 0 {
            return Err(format!("given: {id}'s parents loop"));
        }
        let (root, depth) = place(by_id, parent, depth_left - 1)?;
        Ok((root, depth + 1))
    }
    for row in rows {
        let (root_id, depth) = place(&by_id, row, rows.len())?;
        let shared = row
            .get("shared")
            .filter(|s| !s.is_null())
            .or_else(|| by_id.get(root_id.as_str()).and_then(|root| root.get("shared")).filter(|s| !s.is_null()))
            .cloned()
            .unwrap_or_else(|| d["session"]["shared"].clone());
        let placed = serde_json::json!({ "rootId": root_id, "depth": depth, "shared": shared });
        let session: HubSession = serde_json::from_value(merged(&[&d["session"], &placed, row])).map_err(|e| format!("given session: {e}"))?;
        state.sessions.insert(session.id.clone(), session);
    }
    for m in list(given, "messages") {
        state.messages.push(serde_json::from_value(merged(&[&d["message"], m])).map_err(|e| format!("given message: {e}"))?);
    }
    for device in list(given, "devices") {
        let device: HubDevice = serde_json::from_value(merged(&[&d["device"], device])).map_err(|e| format!("given device: {e}"))?;
        state.devices.insert(device.id.clone(), device);
    }
    if let Some(leads) = given.get("leads").and_then(Value::as_object) {
        for (team, lead) in leads {
            let lead = lead.as_str().ok_or(format!("given lead of {team}: not an id"))?;
            state.leads.insert(team.clone(), lead.to_string());
        }
    }
    for agent in list(given, "agents") {
        let team = serde_json::json!({ "teamId": d["session"]["teamId"] });
        let agent: HubAgent = serde_json::from_value(merged(&[&d["agent"], &team, agent])).map_err(|e| format!("given agent: {e}"))?;
        state.agents.insert(agent.id.clone(), agent);
    }
    Ok(state)
}
