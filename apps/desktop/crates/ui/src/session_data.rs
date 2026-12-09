//! EXP-1294 — the read helpers over the ONE session tree.
//!
//! Five synced collections carry the chats: `sessions` (roots of kind
//! `thread` (wire kind) | `agent` and their child sessions), `session_issues` (root ↔
//! issue), `messages` (every conversation row and card), `pull_requests` and
//! `pull_request_issues`. Every screen reads them through here and feeds the
//! pure `domain::session_tree` / `domain::pr_stack` functions (the Rust
//! mirrors of `session-tree.ts`, fixture-replayed), so a view never filters a
//! collection itself (masterplan-v3 §4.1, the `queries.rs` rule).
//!
//! The functions taking `&App` are plain reads; the two list reads every rail
//! render asks for ([`chat_lists`], [`rail_chats_count`]) memoise per
//! store change and take `&mut App`. Pure cores sit next to their `cx`
//! wrappers and carry the tests.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use domain::pr_stack::PrSet;
use domain::rows::{
    Issue, MessageRow, PullRequestIssueRow, PullRequestRow, SessionIssueRow, SessionReadRow, SessionRow,
};
use domain::session_tree::{
    build_session_chat, list_agents, tree_order,
    AgentRow, SessionCard, SessionChatInput, SessionChatRow, SessionChatView, ChatsListGroup, ChatsListInput,
    TreeIssue,
};
use gpui::App;
use sync::Store;

// ---------------------------------------------------------------------------
// Clock
// ---------------------------------------------------------------------------

/// Now as epoch milliseconds — the `now_ms` every `domain::session_tree`
/// function takes.
pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// Row predicates
// ---------------------------------------------------------------------------

/// A session the agent is working on right now or is about to: the shared
/// four-state rule's `working` (`domain::session_tree::session_state`:
/// queued, or `busy` and neither ended nor waiting on a person). A
/// `running` row between turns is idle. The agent mark's and the prune
/// checks' rule.
pub(crate) fn session_is_working(session: &SessionRow) -> bool {
    domain::session_tree::session_state(session) == domain::session_tree::SessionState::Working
}

/// `updated_at`, else `created_at` — ISO strings from one source sort
/// lexicographically.
fn activity_key(session: &SessionRow) -> &str {
    session
        .updated_at
        .as_deref()
        .or(session.created_at.as_deref())
        .unwrap_or("")
}

pub(crate) fn signed_in_user(cx: &App) -> Option<String> {
    crate::queries::active_account(cx).map(|account| account.user_id)
}

// ---------------------------------------------------------------------------
// Sessions and trees
// ---------------------------------------------------------------------------

/// One synced session row.
pub(crate) fn session(session_id: &str, cx: &App) -> Option<SessionRow> {
    let store = Store::try_global(cx)?;
    store.collections().sessions.read(cx).get(session_id).cloned()
}

/// S-3 / #EXP-1987: the (account, team) pairs whose Assistant this app run
/// already ensured (team `None` = the account-level call), with the agent id
/// the server answered (`None` = asked, no answer yet or no device;
/// agent-settings.json `assistant.copy.noDevice`).
#[derive(Default)]
struct EnsuredAssistants(HashMap<(String, Option<String>), Option<String>>);

impl gpui::Global for EnsuredAssistants {}

/// S-3 `agents.ensureAssistant({teamId})`: the composer home, the chats
/// list and the Settings nav call it on mount with their CURRENT team
/// (#EXP-1987: switch off = that team gets its Assistant on first use, as
/// always; switch on = a membership check only, the answer is the member's
/// ONE Assistant), ONCE per (account, team) per app run (fire-and-forget:
/// the synced `agents` row is the answer, its id is kept for
/// [`ensured_assistant_id`]; a failure only logs and re-arms).
pub(crate) fn ensure_assistant(team_id: &str, cx: &mut App) {
    if team_id.is_empty() {
        return;
    }
    ensure(Some(team_id.to_string()), cx);
}

/// #EXP-1987: [`ensure_assistant`] where there is NO team at all (the
/// account's Settings › Assistant page, `~/settings/assistant`): without a
/// team, once per account.
pub(crate) fn ensure_my_assistant(cx: &mut App) {
    ensure(None, cx);
}

fn ensure(team: Option<String>, cx: &mut App) {
    let Some(account) = signed_in_user(cx) else {
        return;
    };
    let key = (account, team);
    if cx.try_global::<EnsuredAssistants>().is_some_and(|done| done.0.contains_key(&key)) {
        return;
    }
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        return;
    };
    cx.default_global::<EnsuredAssistants>().0.insert(key.clone(), None);
    cx.spawn(async move |cx| {
        let team = key.1.clone();
        let result = cx
            .background_executor()
            .spawn(async move { api::agents::ensure_assistant(&trpc, team.as_deref()) })
            .await;
        let _ = cx.update(|cx| match result {
            Ok(agent) => {
                cx.default_global::<EnsuredAssistants>().0.insert(key, agent.map(|agent| agent.id));
                cx.refresh_windows();
            }
            Err(err) => {
                log::warn!("[ui] agents.ensureAssistant failed: {err}");
                cx.default_global::<EnsuredAssistants>().0.remove(&key);
            }
        });
    })
    .detach();
}

/// #EXP-1987: an id `agents.ensureAssistant` answered for the signed-in
/// account this app run (the account-level call's first, else any team's).
pub(crate) fn ensured_assistant_id(cx: &App) -> Option<String> {
    let account = signed_in_user(cx)?;
    let done = cx.try_global::<EnsuredAssistants>()?;
    done.0
        .get(&(account.clone(), None))
        .cloned()
        .flatten()
        .or_else(|| done.0.iter().find(|((who, _), id)| *who == account && id.is_some()).and_then(|(_, id)| id.clone()))
}

/// #EXP-1987: the viewer's own Assistant WHATEVER team is current: the one
/// `team_id` lists (its own row before the move, the global one after),
/// else the one `agents.ensureAssistant` answered, else any synced
/// Assistant of theirs (the personal team's first). Settings › Assistant,
/// the FAB and voice read it.
pub(crate) fn my_assistant_anywhere(team_id: Option<&str>, cx: &App) -> Option<domain::rows::AgentDefRow> {
    if let Some(found) = team_id.and_then(|team| my_assistant(team, cx)) {
        return Some(found);
    }
    let store = Store::try_global(cx)?;
    let me = signed_in_user(cx)?;
    let agents = store.collections().agents.read(cx);
    if let Some(found) = ensured_assistant_id(cx)
        .and_then(|id| agents.get(id.as_str()).cloned())
        .filter(|agent| agent.is_assistant() && agent.owner_id.as_deref() == Some(me.as_str()))
    {
        return Some(found);
    }
    let team_ids = synced_team_ids(cx);
    let mine: Vec<&domain::rows::AgentDefRow> = agents
        .iter()
        .filter(|agent| agent.is_assistant() && agent.owner_id.as_deref() == Some(me.as_str()))
        .collect();
    mine.iter()
        .find(|agent| agent.team_id.as_deref().is_none_or(|team| !team_ids.iter().any(|id| id == team)))
        .or(mine.first())
        .map(|agent| (*agent).clone())
}

/// #EXP-1714: the synced teams' ids (`collections().teams_sorted()`; a
/// member's hidden personal team never syncs), what `agents_in_team` tells a
/// global Assistant by.
pub(crate) fn synced_team_ids(cx: &App) -> Vec<String> {
    Store::try_global(cx)
        .map(|store| store.collections().teams_sorted(cx).into_iter().map(|team| team.id).collect())
        .unwrap_or_default()
}

/// #EXP-1714: whether a team-scoped session list shows `session`: the team's
/// own, plus the viewer's own sessions in a team that does not sync (their
/// personal team: the global Assistant's conversation). Nothing counts as
/// personal before the teams sync.
pub(crate) fn in_team_or_personal(session: &SessionRow, team_id: &str, team_ids: &[String], me: Option<&str>) -> bool {
    match session.team_id.as_deref() {
        Some(team) if team == team_id => true,
        Some(team) => {
            !team_ids.is_empty()
                && me.is_some()
                && session.user_id.as_deref() == me
                && !team_ids.iter().any(|id| id == team)
        }
        None => false,
    }
}

/// Needs you's scope: every member team's sessions, plus the viewer's own in
/// their personal team. Nothing before the teams sync.
pub(crate) fn in_teams_or_personal(session: &SessionRow, team_ids: &[String], me: Option<&str>) -> bool {
    let Some(team) = session.team_id.as_deref().filter(|_| !team_ids.is_empty()) else { return false };
    team_ids.iter().any(|id| id == team) || (me.is_some() && session.user_id.as_deref() == me)
}

/// #EXP-1714 (`domain::agent_settings::agents_in_team`): the agent rows
/// `team_id` lists: its own, plus the viewer's global Assistant while the
/// team holds no Assistant of theirs.
pub(crate) fn team_agent_defs(team_id: &str, cx: &App) -> Vec<domain::rows::AgentDefRow> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    let team_ids = synced_team_ids(cx);
    let team_ids: Vec<&str> = team_ids.iter().map(String::as_str).collect();
    let agents = store.collections().agents.read(cx);
    domain::agent_settings::agents_in_team(agents.iter(), team_id, &team_ids, me.as_deref())
        .into_iter()
        .cloned()
        .collect()
}

/// S-3: the viewer's own Assistant as `team_id` lists it (#EXP-1714: the
/// team's own row, else the global one), if synced.
pub(crate) fn my_assistant(team_id: &str, cx: &App) -> Option<domain::rows::AgentDefRow> {
    let store = Store::try_global(cx)?;
    let me = signed_in_user(cx);
    let team_ids = synced_team_ids(cx);
    let team_ids: Vec<&str> = team_ids.iter().map(String::as_str).collect();
    let agents = store.collections().agents.read(cx);
    domain::agent_settings::my_assistant(agents.iter(), team_id, &team_ids, me.as_deref()).cloned()
}

/// NEW-2: one synced agent DEFINITION (`agents` shape).
pub(crate) fn agent_def(agent_id: &str, cx: &App) -> Option<domain::rows::AgentDefRow> {
    let store = Store::try_global(cx)?;
    store.collections().agents.read(cx).get(agent_id).cloned()
}

/// THE viewer's chat with an agent (`domain::agent_settings::agent_chat_of`):
/// a team agent's GROUP chat (#EXP-1990, `agents.group_chat_id`, `None`
/// while that root does not sync), else their own conversation (a root with
/// `agent_id` and `user_id == me`); `None` until the first message creates
/// it (`sessions.send({agentId})`).
pub(crate) fn my_conversation(agent_id: &str, cx: &App) -> Option<SessionRow> {
    let store = Store::try_global(cx)?;
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    let group_chat_id = store.collections().agents.read(cx).get(agent_id).and_then(|agent| agent.group_chat_id.clone());
    let sessions = store.collections().sessions.read(cx);
    domain::agent_settings::agent_chat_of(agent_id, group_chat_id.as_deref(), sessions.iter(), me.as_deref()).cloned()
}

/// #EXP-1990 (agent-settings.json `groupChat`): the roots that are a team
/// agent's group chat (every synced agent): they count for every member.
pub(crate) fn group_chat_ids(cx: &App) -> Vec<String> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let mut ids: Vec<String> =
        store.collections().agents.read(cx).iter().filter_map(|agent| agent.group_chat_id.clone()).collect();
    ids.sort();
    ids
}

/// #EXP-1990: `root` is its agent's group chat (every member's chat with
/// it, whoever started it).
pub(crate) fn is_group_chat_root(root: &SessionRow, cx: &App) -> bool {
    Store::try_global(cx).is_some_and(|store| {
        domain::agent_settings::is_group_chat_root(root, store.collections().agents.read(cx).iter())
    })
}

/// VAPP-110: the viewer's own EDITOR SESSION root for an app (a root with
/// `app_id` and `user_id == me`), `None` until the first message creates it
/// (`sessions.send({appId})`).
pub(crate) fn my_editor_session(app_id: &str, cx: &App) -> Option<SessionRow> {
    let store = Store::try_global(cx)?;
    let me = crate::queries::active_account(cx)?.user_id;
    store
        .collections()
        .sessions
        .read(cx)
        .iter()
        .find(|row| {
            row.is_root()
                && row.app_id.as_deref() == Some(app_id)
                && row.user_id.as_deref() == Some(me.as_str())
        })
        .cloned()
}

/// The root of `session_id`'s tree (the row itself for a root); `None` while
/// either row has not synced.
pub(crate) fn root_of(session_id: &str, cx: &App) -> Option<SessionRow> {
    let store = Store::try_global(cx)?;
    let sessions = store.collections().sessions.read(cx);
    let row = sessions.get(session_id)?;
    if row.is_root() {
        return Some(row.clone());
    }
    sessions.get(row.root_id_or_self()).cloned()
}

/// The root plus every descendant, in the tree's creation order
/// (`domain::session_tree::tree_order`). Empty
/// while the root has not synced.
pub(crate) fn tree_of_root(root_id: &str, cx: &App) -> Vec<SessionRow> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let sessions = store.collections().sessions.read(cx);
    if sessions.get(root_id).is_none() {
        return Vec::new();
    }
    let members: Vec<&SessionRow> = sessions
        .iter()
        .filter(|session| session.id == root_id || session.root_id_or_self() == root_id)
        .collect();
    tree_order(&members).into_iter().cloned().collect()
}

/// THE session card of one session, named by [`session_title_of`];
/// #NEW-49: an idle one reads `Waiting on …` ([`session_waiting_of`]).
pub(crate) fn session_card_of(session_id: &str, now_ms: i64, cx: &App) -> Option<SessionCard> {
    let row = session(session_id, cx)?;
    let title = session_title_of(session_id, cx)?;
    let waiting = (domain::session_tree::session_state(&row) == domain::session_tree::SessionState::Idle)
        .then(|| session_waiting_of(session_id, cx))
        .flatten();
    Some(domain::session_tree::session_card_waiting(&row, &title, now_ms, waiting.as_deref()))
}

/// #EXP-1943 (session-card.json `call`): the call sessions under
/// `session_id` (its children with a `voice_call`), oldest first.
pub(crate) fn call_children_of(session_id: &str, cx: &App) -> Vec<SessionRow> {
    let Some(store) = Store::try_global(cx) else { return Vec::new() };
    let sessions = store.collections().sessions.read(cx);
    let mut calls: Vec<SessionRow> = sessions
        .iter()
        .filter(|session| session.parent_id.as_deref() == Some(session_id) && domain::session_tree::is_call_session(session))
        .cloned()
        .collect();
    calls.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
    calls
}

/// #NEW-49 (session-card.json `waitingCases`): what `session_id` waits on:
/// its live CHILD sessions by their card title (tree order), then its
/// synced `watching`; `None` = nothing (or not synced).
pub(crate) fn session_waiting_of(session_id: &str, cx: &App) -> Option<String> {
    let store = Store::try_global(cx)?;
    let sessions = store.collections().sessions.read(cx);
    let row = sessions.get(session_id)?;
    let children: Vec<&SessionRow> = sessions
        .iter()
        .filter(|session| session.parent_id.as_deref() == Some(session_id) && !session.is_ended())
        .collect();
    if row.watching.is_empty() && children.is_empty() {
        return None;
    }
    domain::session_tree::session_waiting_in(row, children, |child| session_title_of(&child.id, cx).unwrap_or_default())
}

/// EXP-1341: THE display title of any session (`domain::session_title`:
/// its name/title, its issues (a root's links, a child's ASSIGNED ones),
/// `Run <action>`, its first prompt, else `Untitled`) off the synced rows;
/// `None` while the session has not synced.
pub(crate) fn session_title_of(session_id: &str, cx: &App) -> Option<String> {
    let store = Store::try_global(cx)?;
    let collections = store.collections();
    // #EXP-1380 PERF: the tab strip asks this for every chat tab on every
    // frame (twice: measure + paint); memoised per store change, it used to
    // walk and clone every synced message each time. #LOGS-11: ONE memo per
    // store change (Needs you titles every session of the team: a per-entry
    // cap thrashed past 512 sessions).
    let stamp = TitleStamp {
        store: collections.sessions.entity_id(),
        revisions: [
            collections.sessions.read(cx).revision(),
            collections.session_issues.read(cx).revision(),
            collections.issues.read(cx).revision(),
        ],
    };
    if let Some(title) = TITLE_MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.0 != Some(stamp) {
            // #LOGS-3: forget only the titles a change can move (was every
            // title on any session write: a team's Needs you re-titled all
            // its sessions per synced row).
            let keep = memo.0.is_some_and(|old| forget_moved_titles(old, stamp, &mut memo.1, cx));
            if !keep {
                memo.1.clear();
            }
            memo.0 = Some(stamp);
        }
        memo.1.get(session_id).cloned()
    }) {
        return title;
    }
    let title = derive_session_title(session_id, cx);
    TITLE_MEMO.with(|memo| memo.borrow_mut().1.insert(session_id.to_string(), title.clone()));
    title
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TitleStamp {
    store: gpui::EntityId,
    /// sessions, session_issues, issues.
    revisions: [u64; 3],
}

/// Drop from `titles` what moved between `old` and `new`: a written session
/// (its row titles it), the sessions a written issue is linked to. `false`
/// = the store cannot tell (another store, a wholesale write, a link
/// change): forget them all.
fn forget_moved_titles(old: TitleStamp, new: TitleStamp, titles: &mut HashMap<String, Option<String>>, cx: &App) -> bool {
    if old.store != new.store {
        return false;
    }
    let Some(store) = Store::try_global(cx) else { return false };
    let collections = store.collections();
    // #PERF-10: a written link moves its session's title (a deleted one no
    // longer names its session: then all of them).
    if old.revisions[1] != new.revisions[1] {
        let links = collections.session_issues.read(cx);
        let Some(changed) = links.changed_since(old.revisions[1]) else { return false };
        for key in changed {
            let sync::protocol::RowKey::Single(id) = key else { return false };
            let Some(link) = links.get(id) else { return false };
            titles.remove(&link.session_id);
        }
    }
    if old.revisions[0] != new.revisions[0] {
        let sessions = collections.sessions.read(cx);
        let Some(changed) = sessions.changed_since(old.revisions[0]) else { return false };
        for key in changed {
            if let sync::protocol::RowKey::Single(id) = key {
                titles.remove(id);
            }
        }
    }
    if old.revisions[2] != new.revisions[2] {
        let issues = collections.issues.read(cx);
        let Some(changed) = issues.changed_since(old.revisions[2]) else { return false };
        let changed: HashSet<&str> = changed.into_iter().filter_map(|key| match key {
            sync::protocol::RowKey::Single(id) => Some(id.as_str()),
            _ => None,
        }).collect();
        if !changed.is_empty() {
            for link in collections.session_issues.read(cx).iter().filter(|link| changed.contains(link.issue_id.as_str())) {
                titles.remove(&link.session_id);
            }
        }
    }
    true
}

thread_local! {
    /// [`session_title_of`]'s memo: the store state it holds for, and
    /// session id → title.
    static TITLE_MEMO: std::cell::RefCell<(Option<TitleStamp>, HashMap<String, Option<String>>)> = Default::default();
}

/// #LOGS-11: the `session_issues` rows of one session, through an index
/// built once per change of the collection (a per-session scan made every
/// title of a large team O(sessions × links)).
pub(crate) fn links_of_session(session_id: &str, cx: &App) -> Vec<SessionIssueRow> {
    links_index(cx).0.get(session_id).cloned().unwrap_or_default()
}

/// The `session_issues` rows by session, and each link's session (a deleted
/// link still names it). #PERF-10: kept per write of the collection (a link
/// write rebuilt it from every row).
type LinksIndex = Rc<(HashMap<String, Vec<SessionIssueRow>>, HashMap<String, String>)>;

pub(crate) fn links_index(cx: &App) -> LinksIndex {
    thread_local! {
        static INDEX: std::cell::RefCell<(Option<(gpui::EntityId, u64)>, LinksIndex)> = Default::default();
    }
    let Some(store) = Store::try_global(cx) else {
        return Rc::default();
    };
    let collection = &store.collections().session_issues;
    let links = collection.read(cx);
    let stamp = (collection.entity_id(), links.revision());
    INDEX.with(|index| {
        let mut index = index.borrow_mut();
        if index.0 == Some(stamp) {
            return index.1.clone();
        }
        let changed = index.0.filter(|old| old.0 == stamp.0).and_then(|old| links.changed_since(old.1));
        let mut next = std::mem::take(&mut index.1);
        let (by_session, session_of) = Rc::make_mut(&mut next);
        match changed {
            Some(changed) => {
                let mut sessions: HashSet<String> = HashSet::new();
                for key in changed {
                    let sync::protocol::RowKey::Single(id) = key else { continue };
                    if let Some(session) = session_of.remove(id) {
                        sessions.insert(session);
                    }
                    if let Some(link) = links.get(id) {
                        session_of.insert(id.clone(), link.session_id.clone());
                        sessions.insert(link.session_id.clone());
                    }
                }
                for session in sessions {
                    by_session.remove(&session);
                }
                let mut rebuilt: HashMap<String, Vec<SessionIssueRow>> = HashMap::new();
                for (id, session) in session_of.iter() {
                    if !by_session.contains_key(session) {
                        if let Some(link) = links.get(id) {
                            rebuilt.entry(session.clone()).or_default().push(link.clone());
                        }
                    }
                }
                // In the collection's order, as a whole build reads them.
                for (session, rows) in rebuilt {
                    let mut rows = rows;
                    let order: HashMap<&str, usize> = links.iter().enumerate().filter(|(_, link)| link.session_id == session).map(|(ix, link)| (link.id.as_str(), ix)).collect();
                    rows.sort_by_key(|link| order.get(link.id.as_str()).copied().unwrap_or(usize::MAX));
                    by_session.insert(session, rows);
                }
            }
            None => {
                by_session.clear();
                session_of.clear();
                for link in links.iter() {
                    by_session.entry(link.session_id.clone()).or_default().push(link.clone());
                    session_of.insert(link.id.clone(), link.session_id.clone());
                }
            }
        }
        *index = (Some(stamp), next);
        index.1.clone()
    })
}

fn derive_session_title(session_id: &str, cx: &App) -> Option<String> {
    let store = Store::try_global(cx)?;
    let collections = store.collections();
    let row = collections.sessions.read(cx).get(session_id)?.clone();
    // NEW-1: a session titles from its OWN rows (the row sits on its holder).
    let links = links_of_session(session_id, cx);
    let all_issues = collections.issues.read(cx);
    let issues: Vec<TreeIssue> = links
        .iter()
        .filter_map(|link| all_issues.get(&link.issue_id))
        .map(TreeIssue::from_issue)
        .collect();
    // Session e4a04d22: the first prompt is the conversation digest's
    // `first` (no read of a long chat's messages at all), off the row itself.
    let digest = domain::chats::ConversationDigest::decode(row.digest.as_ref());
    let messages: Vec<MessageRow> = domain::chats::digest_messages(&row.id, digest.as_ref())
        .into_iter()
        .filter(|message| is_first_prompt_candidate(message, session_id))
        .collect();
    let link_refs: Vec<&SessionIssueRow> = links.iter().collect();
    let message_refs: Vec<&MessageRow> = messages.iter().collect();
    Some(domain::session_title::session_title(&row, &link_refs, &issues, &message_refs))
}

// ---------------------------------------------------------------------------
// Issues
// ---------------------------------------------------------------------------

/// The issues linked to `root_id`, by link `sort_order`; unsynced issues drop
/// out.
pub(crate) fn issues_of_root(root_id: &str, cx: &App) -> Vec<Issue> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let collections = store.collections();
    let issues = collections.issues.read(cx);
    let mut links: Vec<&SessionIssueRow> = collections
        .session_issues
        .read(cx)
        .iter()
        .filter(|link| link.session_id == root_id)
        .collect();
    sort_links(&mut links);
    links
        .into_iter()
        .filter_map(|link| issues.get(&link.issue_id).cloned())
        .collect()
}

fn sort_links(links: &mut [&SessionIssueRow]) {
    links.sort_by(|a, b| {
        a.sort_order
            .unwrap_or(0.0)
            .total_cmp(&b.sort_order.unwrap_or(0.0))
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// The chat roots an issue sits in (the issue's Chats row), newest
/// activity first.
pub(crate) fn roots_of_issue(issue_id: &str, cx: &App) -> Vec<SessionRow> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let collections = store.collections();
    let sessions = collections.sessions.read(cx);
    let mut roots: Vec<SessionRow> = collections
        .session_issues
        .read(cx)
        .iter()
        .filter(|link| link.issue_id == issue_id)
        .filter_map(|link| sessions.get(&link.session_id))
        // Release train 2026-10-23 (VAPP-110): an app editor's session is the
        // editor's chat, never a chat on the issue.
        .filter(|root| root.is_root() && root.is_chat() && !root.is_app_editor())
        .cloned()
        .collect();
    roots.sort_by(|a, b| {
        activity_key(b)
            .cmp(activity_key(a))
            .then_with(|| a.id.cmp(&b.id))
    });
    roots.dedup_by(|a, b| a.id == b.id);
    roots
}

/// The identifiers of the issues linked to `root_id`, link order — what the
/// device pickup names a branch / runbook after.
pub(crate) fn root_issue_identifiers(root_id: &str, cx: &App) -> Vec<String> {
    issues_of_root(root_id, cx)
        .into_iter()
        .map(|issue| issue.identifier)
        .collect()
}

/// The first linked issue's identifier — the mono lead of a list row.
pub(crate) fn first_issue_identifier(root_id: &str, cx: &App) -> Option<String> {
    issues_of_root(root_id, cx)
        .into_iter()
        .next()
        .map(|issue| issue.identifier)
}

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

/// Session e4a04d22 (#EXP-1380 on every form factor): THE lists' messages —
/// each session conversation's synced DIGEST read back
/// ([`domain::chats::digest_messages`]), kept where `keep(session_id)`
/// holds. The titles, the Chats bands and the Chats list read these and
/// never the transcript; the open chat, unread marking and pickup stay on
/// [`keyed_messages`].
pub(crate) fn digest_messages(cx: &App, keep: impl Fn(&str) -> bool) -> Vec<MessageRow> {
    digest_message_lists(cx, keep).iter().flat_map(|rows| rows.iter().cloned()).collect()
}

/// [`digest_messages`] as the cached per-session lists, never cloned:
/// #PERF-3: the rail's derives (the chat lists, Needs you) read every team
/// session's digest on each sessions write, and cloning them all (bodies
/// and cards) was most of a derive.
pub(crate) fn digest_message_lists(cx: &App, keep: impl Fn(&str) -> bool) -> Vec<Rc<Vec<MessageRow>>> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    // #EXP-1730: the digest lives on the session row (`sessions.digest`).
    let collection = &store.collections().sessions;
    let sessions = collection.read(cx);
    let stamp = (collection.entity_id(), sessions.revision());
    // #LOGS-3: each row's digest decoded once per write of THAT row (every
    // sessions delta decoded every session's digest, twice: the chat list
    // and Needs you).
    DIGESTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0 != Some(stamp) {
            let told = cache.0.filter(|old| old.0 == stamp.0).and_then(|old| sessions.changed_since(old.1));
            match told {
                Some(changed) => {
                    for key in changed {
                        if let sync::protocol::RowKey::Single(id) = key {
                            cache.1.remove(id);
                        }
                    }
                }
                None => cache.1.clear(),
            }
            cache.0 = Some(stamp);
        }
        let mut out: Vec<Rc<Vec<MessageRow>>> = Vec::new();
        for session in sessions.iter() {
            if !keep(session.id.as_str()) {
                continue;
            }
            let rows = digest_entry(&mut cache.1, session);
            if !rows.is_empty() {
                out.push(rows);
            }
        }
        out
    })
}

fn digest_entry(cache: &mut HashMap<String, Rc<Vec<MessageRow>>>, session: &SessionRow) -> Rc<Vec<MessageRow>> {
    cache
        .entry(session.id.clone())
        .or_insert_with(|| {
            let digest = domain::chats::ConversationDigest::decode(session.digest.as_ref());
            Rc::new(domain::chats::digest_messages(&session.id, digest.as_ref()))
        })
        .clone()
}

/// [`digest_message_lists`] of the given sessions, in their order, looked
/// up by id (#PERF-10: a share or one tree read, never a pass over every
/// session).
pub(crate) fn digest_messages_of(rows: &[&SessionRow], cx: &App) -> Vec<Rc<Vec<MessageRow>>> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let collection = &store.collections().sessions;
    let sessions = collection.read(cx);
    let stamp = (collection.entity_id(), sessions.revision());
    DIGESTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0 != Some(stamp) {
            let told = cache.0.filter(|old| old.0 == stamp.0).and_then(|old| sessions.changed_since(old.1));
            match told {
                Some(changed) => {
                    for key in changed {
                        if let sync::protocol::RowKey::Single(id) = key {
                            cache.1.remove(id);
                        }
                    }
                }
                None => cache.1.clear(),
            }
            cache.0 = Some(stamp);
        }
        rows.iter().map(|session| digest_entry(&mut cache.1, session)).filter(|rows| !rows.is_empty()).collect()
    })
}

thread_local! {
    /// [`digest_messages`]' decoded digests: the store state they hold for,
    /// session id → its digest's rows.
    static DIGESTS: std::cell::RefCell<(Option<(gpui::EntityId, u64)>, HashMap<String, Rc<Vec<MessageRow>>>)> = Default::default();
}

/// #EXP-1730: the synced messages that live in the sessions `ids` (their
/// own `session_id`), kept where `keep(session_id, message)` holds.
/// #LOGS-11: read through the store's per-session index, never a scan of
/// every synced message.
pub(crate) fn keyed_messages<'a>(
    cx: &App,
    ids: impl IntoIterator<Item = &'a str>,
    keep: impl Fn(&str, &MessageRow) -> bool,
) -> Vec<MessageRow> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let messages = store.collections().messages.read(cx);
    let mut seen: HashSet<&str> = HashSet::new();
    let keep = &keep;
    ids.into_iter()
        .filter(|id| seen.insert(id))
        .flat_map(|id| messages.in_group(id).filter(move |message| keep(id, message)))
        .cloned()
        .collect()
}

fn sort_messages(messages: &mut [MessageRow]) {
    messages.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// The messages of ONE session (its own conversation), oldest first.
/// #LOGS-7: read once per change of the messages collection (a session
/// view reads them every frame; a 5,000-message chat cloned and sorted
/// every body on every keystroke).
pub(crate) fn messages_of_session(session_id: &str, cx: &App) -> Rc<Vec<MessageRow>> {
    thread_local! {
        /// session id → (the collection and the session's group revision
        /// it was read at, the collection revision, its messages).
        static MEMO: std::cell::RefCell<HashMap<String, ((gpui::EntityId, u64), u64, Rc<Vec<MessageRow>>)>> = Default::default();
    }
    let Some(store) = Store::try_global(cx) else {
        return Rc::default();
    };
    // #EXP-1380 (chats.json WINDOW): a chat's own messages = its loaded
    // page's (the newest, its waiting cards, the live rows since).
    let is_root = store.collections().sessions.read(cx).get(session_id).is_some_and(|row| row.root_id_or_self() == session_id);
    if is_root {
        thread_local! {
            /// root id → (the page version it was cut at, its rows).
            static ROOTS: std::cell::RefCell<HashMap<String, (u64, Rc<Vec<MessageRow>>)>> = Default::default();
        }
        let page = crate::chat_window::chat_messages(session_id, cx);
        if let Some(hit) = ROOTS.with(|memo| memo.borrow().get(session_id).filter(|(at, _)| *at == page.version).map(|(_, rows)| rows.clone())) {
            return hit;
        }
        let rows: Rc<Vec<MessageRow>> = Rc::new(page.rows.iter().filter(|message| message.session_id == session_id).cloned().collect());
        ROOTS.with(|memo| {
            let mut memo = memo.borrow_mut();
            if memo.len() > 64 {
                memo.clear();
            }
            memo.insert(session_id.to_string(), (page.version, rows.clone()));
        });
        return rows;
    }
    let collection = &store.collections().messages;
    let messages = collection.read(cx);
    // #LOGS-11: per session — another chat's streaming no longer re-reads
    // (clones and sorts) this one.
    let stamp = (collection.entity_id(), messages.group_revision(session_id));
    let cached = MEMO.with(|memo| memo.borrow().get(session_id).cloned());
    if let Some((at, _, rows)) = &cached {
        if *at == stamp {
            return rows.clone();
        }
    }
    let order = |a: &MessageRow, b: &MessageRow| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id));
    // #LOGS-11: new rows at the end (a streaming reply) extend the last
    // read; anything else (an edit, a delete, an earlier row) reads afresh.
    let appended = cached.filter(|(at, _, _)| at.0 == stamp.0).and_then(|(_, revision, rows)| {
        let mut added: Vec<&MessageRow> = Vec::new();
        for key in messages.changed_since(revision)? {
            match messages.get_key(key) {
                Some(message) if message.session_id != session_id => continue,
                Some(message) if rows.last().is_none_or(|last| order(last, message).is_lt()) => added.push(message),
                // An earlier or edited row of this session, or a delete.
                _ => return None,
            }
        }
        added.sort_by(|a, b| order(a, b));
        let mut next = Vec::with_capacity(rows.len() + added.len());
        next.extend(rows.iter().cloned());
        next.extend(added.into_iter().cloned());
        Some(next)
    });
    let out = Rc::new(appended.unwrap_or_else(|| {
        // Sorted by reference, then cloned once in order (moving whole rows
        // through the sort cost as much as the clone).
        let mut rows: Vec<&MessageRow> = messages.in_group(session_id).collect();
        rows.sort_by(|a, b| order(a, b));
        rows.into_iter().cloned().collect()
    }));
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.len() > 256 {
            memo.clear();
        }
        memo.insert(session_id.to_string(), (stamp, messages.revision(), out.clone()));
    });
    out
}

/// EXP-1398 (ask-dock.json `sessionCardsCases`): THE card set of a
/// session's conversation as its rows (a surface card, a question / plan).
/// #LOGS-7: derived once per change of the messages collection.
pub(crate) fn conversation_cards(session_id: &str, cx: &App) -> Rc<Vec<SessionChatRow>> {
    thread_local! {
        static MEMO: std::cell::RefCell<HashMap<String, (Rc<Vec<MessageRow>>, Rc<Vec<SessionChatRow>>)>> = Default::default();
    }
    let messages = messages_of_session(session_id, cx);
    if let Some(hit) = MEMO.with(|memo| memo.borrow().get(session_id).filter(|(at, _)| Rc::ptr_eq(at, &messages)).map(|(_, cards)| cards.clone())) {
        return hit;
    }
    let by_id: HashMap<&str, &MessageRow> = messages.iter().map(|message| (message.id.as_str(), message)).collect();
    let cards: Rc<Vec<SessionChatRow>> = Rc::new(
        domain::ask_dock::session_cards(&messages)
            .iter()
            .filter_map(|card| {
                let message = by_id.get(card.id.as_str())?;
                if card.kind == domain::ask_dock::SessionCardKind::Surface {
                    domain::session_tree::surface_card_row(message)
                } else {
                    domain::session_tree::ask_card_row(message)
                }
            })
            .collect(),
    );
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.len() > 64 {
            memo.clear();
        }
        memo.insert(session_id.to_string(), (messages.clone(), cards.clone()));
    });
    cards
}

/// #NEW-146 (elicitation-card.json LIVE, `feedCardCases`): a session's
/// ENGINE-posted elicitation cards (a `question` card with a `questionId`
/// and an `elicitation` sidecar: `session_cards` leaves them to their
/// frame), as `elicitation_feed_card` matches a live frame against them,
/// beside each one's chat row (by message id) and its measure.
#[derive(Default)]
pub(crate) struct ElicitationCards {
    pub(crate) messages: Vec<MessageRow>,
    pub(crate) rows: HashMap<String, (SessionChatRow, u64)>,
}

/// [`ElicitationCards`] of `session_id`. #LOGS-7: derived once per change
/// of the session's messages, never per frame. Sealed rows are already
/// opened by sync; a locked one cannot be answered here and stays out
/// (its frame stays).
pub(crate) fn elicitation_cards(session_id: &str, cx: &App) -> Rc<ElicitationCards> {
    thread_local! {
        static MEMO: std::cell::RefCell<HashMap<String, (Rc<Vec<MessageRow>>, Rc<ElicitationCards>)>> = Default::default();
    }
    let messages = messages_of_session(session_id, cx);
    if let Some(hit) = MEMO.with(|memo| memo.borrow().get(session_id).filter(|(at, _)| Rc::ptr_eq(at, &messages)).map(|(_, cards)| cards.clone())) {
        return hit;
    }
    let mut cards = ElicitationCards::default();
    for message in messages.iter() {
        if message.locked().is_some() || message.card_kind() != Some("question") {
            continue;
        }
        let card = message.card.as_ref();
        let engine = card.and_then(|card| card.get("questionId")).is_some_and(|id| !id.is_null());
        if !engine || !card.and_then(|card| card.get("elicitation")).is_some_and(serde_json::Value::is_object) {
            continue;
        }
        let Some(row) = domain::session_tree::ask_card_row(message) else { continue };
        let print = crate::steer_viewer::conversation_card_fingerprint(Some(&row));
        cards.rows.insert(message.id.clone(), (row, print));
        cards.messages.push(message.clone());
    }
    let cards = Rc::new(cards);
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.len() > 64 {
            memo.clear();
        }
        memo.insert(session_id.to_string(), (messages.clone(), cards.clone()));
    });
    cards
}

/// THE chat view of `root_id` (no focus, its own tree): the session
/// screen's model and a root view's suggested tasks read the same one.
/// #LOGS-7: derived once per change of what it reads (and per second: a
/// working session's card counts its elapsed seconds), never per frame or
/// twice per change. #EXP-1380: over the chat's loaded page
/// ([`crate::chat_window::chat_messages`]), never the whole transcript.
thread_local! {
    static ROOT_CHAT_VIEWS: std::cell::RefCell<HashMap<String, ChatViewMemo>> = Default::default();
}

pub(crate) fn root_chat_view(root_id: &str, now_ms: i64, cx: &App) -> Option<Rc<SessionChatView>> {
    use ROOT_CHAT_VIEWS as MEMO;
    let store = Store::try_global(cx)?;
    let collections = store.collections();
    let page = crate::chat_window::chat_messages(root_id, cx);
    if !page.ready {
        // The first page is in flight (off the main thread): the screen's
        // skeleton, never a model derived twice.
        return None;
    }
    let messages = collections.messages.read(cx);
    // The page's version, and the groups of the `ask` origins it draws
    // (another tree's rows, by their groups' revisions).
    let messages_at = |groups: &[String]| {
        groups
            .iter()
            .map(|group| if group == ANY_GROUP { messages.revision() } else { messages.group_revision(group) })
            .max()
            .unwrap_or(0)
    };
    let at = |messages_at: u64| {
        (
            [
                collections.sessions.read(cx).revision(),
                collections.session_issues.read(cx).revision(),
                page.version,
                messages_at,
                collections.issue_relations.read(cx).revision(),
                collections.issues.read(cx).revision(),
                collections.pull_requests.read(cx).revision(),
            ],
            now_ms.div_euclid(1000),
        )
    };
    let mut stale: Option<ChatViewMemo> = None;
    if let Some(hit) = MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        let entry = memo.get_mut(root_id)?;
        let stamp = at(messages_at(&entry.groups));
        // #EXP-2555: a sessions write the view never read (another chat of
        // the team: an agent turn lands one per turn) keeps it.
        if entry.stamp.0[0] != stamp.0[0] && entry.reads.untouched_by(root_id, entry.stamp.0[0], collections.sessions.read(cx)) {
            entry.stamp.0[0] = stamp.0[0];
        }
        if entry.stamp == stamp {
            entry.held = false;
            return Some(entry.view.clone());
        }
        stale = Some(entry.clone());
        None
    }) {
        return hit;
    }
    // #LOGS-3: only rows outside the chat's own messages moved (a busy team
    // syncing) and the last derive was expensive: the previous view holds
    // until its duty window passes ([`root_chat_view_stale_until`] tells
    // the screen when to ask again).
    if let Some(entry) = stale.as_ref() {
        let now = at(messages_at(&entry.groups));
        let held = entry.stamp.0[2..4] == now.0[2..4] && entry.next_at.is_some_and(|at| at > cx.background_executor().now());
        if held {
            MEMO.with(|memo| {
                if let Some(entry) = memo.borrow_mut().get_mut(root_id) {
                    entry.held = true;
                }
            });
            return entry.view.clone();
        }
    }
    let started = std::time::Instant::now();
    let view = chat_view(root_id, None, now_ms, false, false, cx).map(|(view, _)| Rc::new(view));
    // #EXP-2555: the same view as before (the clock's second moved, a row
    // it reads was written to the same) keeps its identity: what reads it
    // by pointer (the chat's model, the steer view's cards and
    // suggestions) keeps its own derive, and nothing re-renders.
    let view = match (view, stale.and_then(|entry| entry.view)) {
        (Some(view), Some(kept)) if *view == *kept => Some(kept),
        (view, _) => {
            note_root_chat_view_new();
            view
        }
    };
    let groups = origin_groups(&page.rows, &messages);
    let stamp = at(messages_at(&groups));
    let next_at = crate::duty_cycle::next_run(started.elapsed(), cx.background_executor().now());
    let reads = SessionReads::of(root_id, &page.rows, collections.sessions.read(cx));
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.len() > 64 {
            memo.clear();
        }
        memo.insert(root_id.to_string(), ChatViewMemo { stamp, groups, view: view.clone(), next_at, held: false, reads });
    });
    view
}

/// #LOGS-3: when [`root_chat_view`] of `root_id` re-derives, if its last
/// answer was a held (stale) view; `None` = it was fresh.
pub(crate) fn root_chat_view_stale_until(root_id: &str) -> Option<std::time::Instant> {
    ROOT_CHAT_VIEWS.with(|memo| memo.borrow().get(root_id).filter(|entry| entry.held).and_then(|entry| entry.next_at))
}

/// [`root_chat_view`]'s memo of one root.
#[derive(Clone)]
struct ChatViewMemo {
    stamp: ([u64; 7], i64),
    /// The message groups of the `ask` mirrors' origins it read.
    groups: Vec<String>,
    view: Option<Rc<SessionChatView>>,
    /// #LOGS-3: before this instant a stale entry whose messages held may
    /// answer as it is ([`crate::duty_cycle`]); `None` = it was cheap.
    next_at: Option<std::time::Instant>,
    /// The last answer was the held view.
    held: bool,
    /// #EXP-2555: the sessions the view read.
    reads: SessionReads,
}

/// #EXP-2555: the sessions a root's chat view reads ([`chat_view`] scans
/// the team, but its rows name only these): the tree, every session its
/// page's messages name (an author, a card's `sessionId`, a suggestion's,
/// a superset: every string in a card) and their roots, and the root's
/// starting agent's conversations (its origin). A write to any other
/// session leaves the view as it was.
#[derive(Clone, Default)]
struct SessionReads {
    ids: HashSet<String>,
    starter_agent: Option<String>,
}

impl SessionReads {
    fn of(root_id: &str, page: &[MessageRow], sessions: &sync::Collection<SessionRow>) -> Self {
        fn strings(value: &serde_json::Value, ids: &mut HashSet<String>) {
            match value {
                serde_json::Value::String(text) => {
                    ids.insert(text.clone());
                }
                serde_json::Value::Array(items) => items.iter().for_each(|item| strings(item, ids)),
                serde_json::Value::Object(map) => map.values().for_each(|item| strings(item, ids)),
                _ => {}
            }
        }
        let mut ids: HashSet<String> = HashSet::from([root_id.to_string()]);
        for message in page {
            ids.insert(message.session_id.clone());
            ids.extend(message.author_session_id.clone());
            if let Some(card) = message.card.as_ref() {
                strings(card, &mut ids);
            }
        }
        let tops: Vec<String> = ids.iter().filter_map(|id| sessions.get(id)).map(|session| session.root_id_or_self().to_string()).collect();
        ids.extend(tops);
        ids.extend(sessions.iter().filter(|session| session.root_id_or_self() == root_id).map(|session| session.id.clone()));
        let starter_agent = sessions.get(root_id).and_then(|root| root.started_by_agent_id.clone()).filter(|agent| !agent.is_empty());
        Self { ids, starter_agent }
    }

    /// No session the view read was written since `revision` (nor one
    /// that now joins the tree or the starter's conversations).
    fn untouched_by(&self, root_id: &str, revision: u64, sessions: &sync::Collection<SessionRow>) -> bool {
        let Some(keys) = sessions.changed_since(revision) else { return false };
        keys.into_iter().all(|key| match key {
            sync::protocol::RowKey::Single(id) => {
                !self.ids.contains(id)
                    && sessions.get(id).is_none_or(|session| {
                        session.root_id_or_self() != root_id
                            && (self.starter_agent.is_none() || session.agent_id != self.starter_agent)
                    })
            }
            sync::protocol::RowKey::Pair(..) => false,
        })
    }
}

/// #EXP-2555: the new views [`root_chat_view`] answered (the gate: an
/// unrelated session write makes none, so nothing reading it derives).
#[cfg(test)]
thread_local! {
    pub(crate) static ROOT_CHAT_VIEWS_NEW: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_root_chat_view_new() {
    ROOT_CHAT_VIEWS_NEW.with(|n| n.set(n.get() + 1));
}

#[cfg(not(test))]
fn note_root_chat_view_new() {}

/// [`origin_groups`]' stand-in for every group: an origin not synced yet
/// may arrive in any.
const ANY_GROUP: &str = "*";

/// #LOGS-11: the sessions of the origin messages the page's `ask` mirrors
/// draw ([`ANY_GROUP`] while one has not synced).
fn origin_groups(page: &[MessageRow], messages: &sync::Collection<MessageRow>) -> Vec<String> {
    let mut groups: Vec<String> = page
        .iter()
        .filter_map(|message| {
            let card = message.card.as_ref()?;
            (card.get("kind")?.as_str()? == domain::contract::MESSAGE_CARD_KIND_ASK)
                .then(|| card.get("messageId")?.as_str())
                .flatten()
        })
        .map(|id| messages.get(id).map_or_else(|| ANY_GROUP.to_string(), |origin| origin.session_id.clone()))
        .collect();
    groups.sort();
    groups.dedup();
    groups
}

/// #EXP-1732: a root's suggested-tasks cards (its chat's `Suggestions`
/// rows), taken from [`root_chat_view`] once per view.
pub(crate) fn tree_suggestions(root_id: &str, now_ms: i64, cx: &App) -> Rc<Vec<SessionChatRow>> {
    thread_local! {
        static MEMO: std::cell::RefCell<HashMap<String, (Rc<SessionChatView>, Rc<Vec<SessionChatRow>>)>> = Default::default();
    }
    let Some(view) = root_chat_view(root_id, now_ms, cx) else {
        return Rc::default();
    };
    if let Some(hit) = MEMO.with(|memo| memo.borrow().get(root_id).filter(|(at, _)| Rc::ptr_eq(at, &view)).map(|(_, rows)| rows.clone())) {
        return hit;
    }
    let rows: Rc<Vec<SessionChatRow>> =
        Rc::new(view.rows.iter().filter(|row| matches!(row, SessionChatRow::Suggestions { .. })).cloned().collect());
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.len() > 64 {
            memo.clear();
        }
        memo.insert(root_id.to_string(), (view, rows.clone()));
    });
    rows
}

// ---------------------------------------------------------------------------
// Pull requests
// ---------------------------------------------------------------------------

fn newest_first(pulls: &mut [PullRequestRow]) {
    pulls.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
}

/// The pull requests that close `issue_id` (`pull_request_issues`), newest
/// first.
pub(crate) fn pull_requests_of_issue(issue_id: &str, cx: &App) -> Vec<PullRequestRow> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let collections = store.collections();
    let pulls = collections.pull_requests.read(cx);
    let mut out: Vec<PullRequestRow> = collections
        .pull_request_issues
        .read(cx)
        .iter()
        .filter(|link| link.issue_id == issue_id)
        .filter_map(|link| pulls.get(&link.pull_request_id).cloned())
        .collect();
    newest_first(&mut out);
    out.dedup_by(|a, b| a.id == b.id);
    out
}

/// The pull requests opened from `root_id`'s tree (`root_session_id`),
/// newest first — the Guide's PRs.
pub(crate) fn pull_requests_of_root(root_id: &str, cx: &App) -> Vec<PullRequestRow> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let mut out: Vec<PullRequestRow> = store
        .collections()
        .pull_requests
        .read(cx)
        .iter()
        .filter(|pull| pull.root_session_id.as_deref() == Some(root_id))
        .cloned()
        .collect();
    newest_first(&mut out);
    out
}

/// Every OPEN pull request of `team_id`, newest first (the action `pr` pick,
/// the stack lookups).
pub(crate) fn open_pull_requests_in_team(team_id: &str, cx: &App) -> Vec<PullRequestRow> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let mut out: Vec<PullRequestRow> = store
        .collections()
        .pull_requests
        .read(cx)
        .iter()
        .filter(|pull| pull.team_id.as_deref() == Some(team_id) && pull.is_open())
        .cloned()
        .collect();
    newest_first(&mut out);
    out
}

/// One team's pull requests with their issue links and the linked issues —
/// what `domain::pr_stack::PrSet` borrows. Snapshot once, then
/// [`PrSnapshot::with_set`].
#[derive(Clone, Debug, Default)]
pub(crate) struct PrSnapshot {
    pub(crate) pulls: Vec<PullRequestRow>,
    pub(crate) links: Vec<PullRequestIssueRow>,
    pub(crate) issues: Vec<Issue>,
}

impl PrSnapshot {
    /// Run `f` over the snapshot as a [`PrSet`].
    pub(crate) fn with_set<R>(&self, f: impl FnOnce(&PrSet<'_>) -> R) -> R {
        let pulls: Vec<&PullRequestRow> = self.pulls.iter().collect();
        let links: Vec<&PullRequestIssueRow> = self.links.iter().collect();
        let issues: Vec<&Issue> = self.issues.iter().collect();
        f(&PrSet {
            pulls: &pulls,
            links: &links,
            issues: &issues,
        })
    }

    pub(crate) fn pull(&self, pull_request_id: &str) -> Option<&PullRequestRow> {
        self.pulls.iter().find(|pull| pull.id == pull_request_id)
    }
}

/// [`PrSnapshot`] of `team_id`.
pub(crate) fn team_pr_snapshot(team_id: &str, cx: &App) -> PrSnapshot {
    let Some(store) = Store::try_global(cx) else {
        return PrSnapshot::default();
    };
    let collections = store.collections();
    let pulls: Vec<PullRequestRow> = collections
        .pull_requests
        .read(cx)
        .iter()
        .filter(|pull| pull.team_id.as_deref() == Some(team_id))
        .cloned()
        .collect();
    let ids: HashSet<&str> = pulls.iter().map(|pull| pull.id.as_str()).collect();
    let links: Vec<PullRequestIssueRow> = collections
        .pull_request_issues
        .read(cx)
        .iter()
        .filter(|link| ids.contains(link.pull_request_id.as_str()))
        .cloned()
        .collect();
    let all_issues = collections.issues.read(cx);
    let mut seen: HashSet<&str> = HashSet::new();
    let issues: Vec<Issue> = links
        .iter()
        .filter(|link| seen.insert(link.issue_id.as_str()))
        .filter_map(|link| all_issues.get(&link.issue_id).cloned())
        .collect();
    PrSnapshot {
        pulls,
        links,
        issues,
    }
}

// ---------------------------------------------------------------------------
// The chat screen
// ---------------------------------------------------------------------------

/// The chat screen's model for `root_id` (`build_session_chat`): the
/// tabs, the conversation rows, the composer target; `None` while the root
/// has not synced. Works for an agent root too (its channel). #EXP-1380:
/// with the root's own messages (oldest first) off the SAME scan.
/// `whole_tree` (VAPP-110) = an app EDITOR's channel over the WHOLE tree's
/// messages (web `useTreeMessages`): the editor session's children (and a
/// pre-FEED-134 continuation child) post there too.
pub(crate) fn chat_view_and_messages(
    root_id: &str,
    focus: Option<&str>,
    now_ms: i64,
    whole_tree: bool,
    cx: &App,
) -> Option<(SessionChatView, Vec<MessageRow>)> {
    chat_view(root_id, focus, now_ms, whole_tree, true, cx)
}

/// #EXP-1380: a card-less input that may name `owner` (another team
/// session): `session_title::first_prompt`'s candidates (a person's text or
/// another session's input, with a usable first line). Only the oldest is
/// kept per session — all another root's plain messages are ever read for
/// here, so a 1500-message chat beside this one no longer rides along.
fn is_first_prompt_candidate(message: &MessageRow, owner: &str) -> bool {
    matches!(message.card, None | Some(serde_json::Value::Null))
        && (message.is_from_user()
            || message
                .author_session_id
                .as_deref()
                .is_some_and(|author| !author.is_empty() && author != owner))
        && domain::session_title::first_line(message.body_text()).is_some()
}

/// A session's first prompt off its digest (`is_first_prompt_candidate`,
/// the oldest).
fn first_prompt(session: &SessionRow) -> Option<MessageRow> {
    let digest = domain::chats::ConversationDigest::decode(session.digest.as_ref());
    domain::chats::digest_messages(&session.id, digest.as_ref())
        .into_iter()
        .filter(|message| is_first_prompt_candidate(message, &session.id))
        .min_by_key(|message| (message.created_at.as_deref().and_then(domain::session_tree::iso_ms).unwrap_or(0), message.id.clone()))
}

/// #PERF-31: every session's [`first_prompt`] (those with one), kept per
/// sessions write: only the written rows decode their digest again. A
/// chat's view folds in every other team session's (each session update
/// decoded ~3,000 digests for the Assistant's chat).
fn first_prompts(sessions: &sync::Collection<SessionRow>, cx: &App) -> Rc<HashMap<String, MessageRow>> {
    type Memo = Option<((gpui::EntityId, u64), Rc<HashMap<String, MessageRow>>)>;
    thread_local! {
        static MEMO: std::cell::RefCell<Memo> = const { std::cell::RefCell::new(None) };
    }
    let Some(store) = Store::try_global(cx) else { return Rc::default() };
    let entity = store.collections().sessions.entity_id();
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        let now = (entity, sessions.revision());
        if let Some((at, firsts)) = memo.as_mut() {
            if *at == now {
                return firsts.clone();
            }
            if at.0 == entity {
                let written: Option<Vec<&String>> = sessions.changed_since(at.1).and_then(|keys| {
                    keys.into_iter()
                        .map(|key| match key {
                            sync::protocol::RowKey::Single(id) => Some(id),
                            _ => None,
                        })
                        .collect()
                });
                if let Some(written) = written {
                    let map = Rc::make_mut(firsts);
                    for id in written {
                        match sessions.get(id).and_then(first_prompt) {
                            Some(first) => map.insert(id.clone(), first),
                            None => map.remove(id),
                        };
                    }
                    *at = now;
                    return firsts.clone();
                }
            }
        }
        let firsts: Rc<HashMap<String, MessageRow>> = Rc::new(sessions.iter().filter_map(|session| Some((session.id.clone(), first_prompt(session)?))).collect());
        *memo = Some((now, firsts.clone()));
        firsts
    })
}

fn chat_view(
    root_id: &str,
    focus: Option<&str>,
    now_ms: i64,
    whole_tree: bool,
    own: bool,
    cx: &App,
) -> Option<(SessionChatView, Vec<MessageRow>)> {
    let store = Store::try_global(cx)?;
    let collections = store.collections();
    let sessions = collections.sessions.read(cx);
    let root = sessions.get(root_id)?;
    // The team's sessions, not just the tree: an agent channel's
    // `thread_started` (wire kind) cards name OTHER roots.
    let team_sessions: Vec<&SessionRow> = sessions
        .iter()
        .filter(|session| session.team_id == root.team_id || session.root_id_or_self() == root_id)
        .collect();
    let team_ids: HashSet<&str> = team_sessions.iter().map(|session| session.id.as_str()).collect();
    // EXP-1341: every team root's links name its cards (a child's assigned
    // issues sit on its root); the tabs read the root's own.
    let mut links: Vec<&SessionIssueRow> = collections
        .session_issues
        .read(cx)
        .iter()
        .filter(|link| team_ids.contains(link.session_id.as_str()))
        .collect();
    // One order everywhere (title, tabs, the list row's identifier).
    sort_links(&mut links);
    // EXP-1334: the root's own messages plus its children's question / plan
    // cards (they surface in the Conversation, answered in place).
    let tree_ids: HashSet<&str> = team_sessions
        .iter()
        .filter(|session| session.root_id_or_self() == root_id)
        .map(|session| session.id.as_str())
        .collect();
    // #EXP-1730: every message keyed by its own `session_id`.
    // EXP-1341: a card-less input names its session (first prompt); #EXP-1380:
    // another root's only as that one input.
    let all_messages = collections.messages.read(cx);
    // #EXP-1380 (chats.json WINDOW): the tree's rows of the chat's loaded
    // page (its newest messages, its waiting cards, the live rows since),
    // never the whole transcript.
    let page = crate::chat_window::chat_messages(root_id, cx);
    let mut picked: Vec<&MessageRow> = Vec::new();
    for message in page.rows.iter() {
        let owner = message.session_id.as_str();
        if owner != root_id && !tree_ids.contains(owner) {
            continue;
        }
        let card_kind = message.card.as_ref().and_then(|card| card.get("kind")).and_then(serde_json::Value::as_str);
        if owner == root_id
            || message.card.is_none()
            || matches!(
                card_kind,
                Some(domain::contract::MESSAGE_CARD_KIND_QUESTION) | Some(domain::contract::MESSAGE_CARD_KIND_PLAN)
            )
        {
            picked.push(message);
        }
    }
    // Each other team session's first prompt, off its digest (session
    // e4a04d22: never another chat's transcript); #PERF-31: kept per
    // session ([`first_prompts`]).
    let firsts = first_prompts(&sessions, cx);
    picked.extend(
        team_sessions
            .iter()
            .filter(|session| session.id != root_id && !tree_ids.contains(session.id.as_str()))
            .filter_map(|session| firsts.get(session.id.as_str())),
    );
    // #EXP-1399: an `ask` mirror from another tree draws THE origin card,
    // read from the origin message (`card.messageId`): load those by id.
    let mut picked_ids: HashSet<&str> = picked.iter().map(|message| message.id.as_str()).collect();
    let origins: Vec<&MessageRow> = picked
        .iter()
        .filter_map(|message| {
            let card = message.card.as_ref()?;
            (card.get("kind")?.as_str()? == domain::contract::MESSAGE_CARD_KIND_ASK)
                .then(|| card.get("messageId")?.as_str())
                .flatten()
        })
        .filter_map(|id| all_messages.get(id))
        .filter(|origin| picked_ids.insert(origin.id.as_str()))
        .collect();
    picked.extend(origins);
    // #LOGS-11: by reference (a clone of every picked row per derive).
    let keyed: Vec<&MessageRow> = picked.into_iter().filter(|message| domain::message_session::message_session(message).is_some()).collect();
    let messages: Vec<&MessageRow> = keyed.clone();
    // VAPP-110: the tree's plain messages re-homed onto the root (cards stay
    // where they are: a continuation's own session card is not a message).
    let rehomed: Vec<MessageRow> = if whole_tree {
        messages
            .iter()
            .filter(|message| {
                message.session_id != root_id
                    && tree_ids.contains(message.session_id.as_str())
                    && message.card.is_none()
            })
            .map(|message| MessageRow { session_id: root_id.to_string(), ..(*message).clone() })
            .collect()
    } else {
        Vec::new()
    };
    let messages: Vec<&MessageRow> = messages.into_iter().chain(rehomed.iter()).collect();
    // EXP-1334: each issue's parent (`issue_relations` kind parent, the
    // lowest parent id when several) so linked sub-issues fold under their
    // nearest LINKED ancestor; the unlinked ancestors ride along so the
    // walk can pass them.
    let relations = collections.issue_relations.read(cx);
    let mut parent_of: HashMap<&str, &str> = HashMap::new();
    for relation in relations.iter().filter(|relation| relation.kind.as_deref() == Some("parent")) {
        let (parent, child) = (relation.issue_id.as_str(), relation.related_issue_id.as_str());
        if parent == child {
            continue;
        }
        let slot = parent_of.entry(child).or_insert(parent);
        if parent < *slot {
            *slot = parent;
        }
    }
    // The linked issues plus every issue an event card names: an unlinked
    // issue still reads "Unlinked EXP-12" (the event lines look it up).
    let all_issues = collections.issues.read(cx);
    let mut seen: HashSet<&str> = HashSet::new();
    let named = links
        .iter()
        .map(|link| link.issue_id.as_str())
        .chain(messages.iter().filter_map(|message| {
            message
                .card
                .as_ref()?
                .get("issueId")?
                .as_str()
        }))
        // EXP-1323: a filed suggestion reads `Filed EXP-9`.
        .chain(messages.iter().flat_map(|message| {
            message
                .card
                .as_ref()
                .and_then(|card| card.get("items"))
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|item| item.get("issueId")?.as_str())
        }))
        .filter(|id| seen.insert(id))
        .collect::<Vec<&str>>();
    // Each issue's parent = its nearest SYNCED ancestor over the relations
    // themselves (like the web's `linkedIssueParents` walk): an ancestor
    // this device has not synced is walked past, so a missing intermediate
    // never breaks the chain and promotes a sub-issue to a top-level chip.
    let synced_parent = |id: &str| -> Option<String> {
        let mut walked: HashSet<&str> = HashSet::from([id]);
        let mut parent = parent_of.get(id).copied();
        while let Some(candidate) = parent {
            if !walked.insert(candidate) {
                return None;
            }
            if all_issues.get(candidate).is_some() {
                return Some(candidate.to_string());
            }
            parent = parent_of.get(candidate).copied();
        }
        None
    };
    let mut issues: Vec<TreeIssue> = named
        .iter()
        .filter_map(|id| all_issues.get(id))
        .map(|issue| TreeIssue::from_issue(issue).with_parent(synced_parent(issue.id.as_str())))
        .collect();
    // The ancestors ride along (synced or not, the walk passes them) so the
    // fold reaches every linked ancestor.
    let mut cursor: Vec<&str> = named.iter().filter_map(|id| parent_of.get(id).copied()).collect();
    while let Some(id) = cursor.pop() {
        if !seen.insert(id) {
            continue;
        }
        cursor.extend(parent_of.get(id).copied());
        if let Some(issue) = all_issues.get(id) {
            issues.push(TreeIssue::from_issue(issue).with_parent(synced_parent(id)));
        }
    }
    let pulls: Vec<&PullRequestRow> = collections
        .pull_requests
        .read(cx)
        .iter()
        .filter(|pull| pull.team_id == root.team_id)
        .collect();
    let view = build_session_chat(
        SessionChatInput {
            root,
            sessions: &team_sessions,
            session_issues: &links,
            issues: &issues,
            messages: &messages,
            pull_requests: &pulls,
            now_ms,
        },
        focus,
    );
    if !own {
        return Some((view, Vec::new()));
    }
    // The root's own messages (an editor: the tree's), oldest first.
    let mut own: Vec<MessageRow> = keyed
        .iter()
        .filter(|message| {
            message.session_id == root_id || (whole_tree && tree_ids.contains(message.session_id.as_str()))
        })
        .map(|message| (*message).clone())
        .collect();
    sort_messages(&mut own);
    Some((view, own))
}

// ---------------------------------------------------------------------------
// The Chats page, the rail and the team picker
// ---------------------------------------------------------------------------

/// The rail's Agents section: the agent DEFINITIONS of `team_id` (NEW-2,
/// `domain::session_tree::list_agents`), lit off the viewer's own
/// conversation session with each.
pub(crate) fn agents_in_team(team_id: &str, cx: &App) -> Vec<AgentRow> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    let agents = store.collections().agents.read(cx);
    let agents: Vec<&domain::rows::AgentDefRow> = agents.iter().collect();
    let sessions = store.collections().sessions.read(cx);
    let rows: Vec<&SessionRow> = sessions.iter().collect();
    // An agent's spinner / needs-you dot is the viewer's conversation only:
    // the chats it spawns are their own roots (the Chats entry lights
    // for them).
    let team_ids = synced_team_ids(cx);
    let team_ids: Vec<&str> = team_ids.iter().map(String::as_str).collect();
    list_agents(&agents, &rows, Some(team_id), &team_ids, me.as_deref())
}

/// #FEED-239 (chats.json `sidebarAgents`): the IDE rail's Agents group
/// and Settings › Agents = [`agents_in_team`] minus every live app's agent
/// (an app's agent is listed under Apps only; #EXP-1849: the Chats list
/// drops it too, its chat IS the app row).
/// #EXP-1837 (chats.json `railAgentCases`): the IDE rail's Agents group =
/// [`sidebar_agents_in_team`] minus the viewer's Assistant, which is THE FAB
/// (`crate::assistant_fab`). Settings › Agents keeps the Assistant.
pub(crate) fn rail_agents_in_team(team_id: &str, cx: &App) -> Vec<AgentRow> {
    let agents = agents_in_team(team_id, cx);
    let apps = crate::apps_view::app_entries(team_id, cx);
    domain::chats::rail_agents(
        &agents,
        |agent| agent.agent_id.as_str(),
        |agent| agent.assistant,
        apps.iter().map(|app| app.row.as_ref().and_then(|row| row.agent_id.as_deref())),
    )
    .into_iter()
    .cloned()
    .collect()
}

pub(crate) fn sidebar_agents_in_team(team_id: &str, cx: &App) -> Vec<AgentRow> {
    let agents = agents_in_team(team_id, cx);
    let apps = crate::apps_view::app_entries(team_id, cx);
    domain::chats::sidebar_agents(
        &agents,
        |agent| agent.agent_id.as_str(),
        apps.iter().map(|app| app.row.as_ref().and_then(|row| row.agent_id.as_deref())),
    )
    .into_iter()
    .cloned()
    .collect()
}

/// The store state one [`chat_lists`] answer derives from.
#[derive(Clone, PartialEq, Eq)]
struct ListsKey {
    team_id: String,
    revisions: [u64; 4],
}

#[derive(Default)]
struct ListsMemo(HashMap<String, (ListsKey, Rc<Vec<ChatsListGroup>>)>);

/// [`chat_lists`]' rows, kept per sessions write ([`crate::chat_rows`]),
/// ONE per team: #EXP-2027's rail derives every team per refresh, and a
/// single slot made each team's call a whole derive of the last one's.
#[derive(Default)]
struct IncrementalChatRows(HashMap<String, crate::chat_rows::ChatRows>);

impl gpui::Global for IncrementalChatRows {}

impl gpui::Global for ListsMemo {}

/// Trees [`chat_lists`] derived (whole derives count every tree): the
/// rail-refresh guard's budget.
#[cfg(test)]
thread_local! {
    static CHAT_TREES_DERIVED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The Chats page bands of `team_id` (`partition_chats`: Needs you ·
/// Running · Recent, empty bands omitted). Memoised per store change: the
/// rail's dot reads it on every render.
pub(crate) fn chat_lists(team_id: &str, cx: &mut App) -> Rc<Vec<ChatsListGroup>> {
    let Some(store) = Store::try_global(cx) else {
        return Rc::new(Vec::new());
    };
    let collections = store.collections();
    let key = ListsKey {
        team_id: team_id.to_string(),
        revisions: [
            collections.sessions.read(cx).revision(),
            collections.session_issues.read(cx).revision(),
            collections.issues.read(cx).revision(),
            collections.session_reads.read(cx).revision(),
        ],
    };
    if let Some((cached, lists)) = cx.default_global::<ListsMemo>().0.get(team_id) {
        if *cached == key {
            return lists.clone();
        }
    }
    // #PERF-3: only the trees a sessions write touched derive again.
    let mut rows = cx.default_global::<IncrementalChatRows>().0.remove(team_id).unwrap_or_default();
    let lists = Rc::new(rows.derive(team_id, now_ms(), cx));
    #[cfg(test)]
    CHAT_TREES_DERIVED.with(|n| n.set(n.get() + rows.derived_trees));
    cx.global_mut::<IncrementalChatRows>().0.insert(team_id.to_string(), rows);
    cx.global_mut::<ListsMemo>().0.insert(team_id.to_string(), (key, lists.clone()));
    lists
}

// ---------------------------------------------------------------------------
// The Chats page (#EXP-1380: the list on every form factor)
// ---------------------------------------------------------------------------

/// The Chats page's model: the WHOLE list (filter All, chips filter it in
/// the view) and the agent rows.
#[derive(Clone, Debug, Default)]
pub(crate) struct ChatsModel {
    pub(crate) list: domain::chats::ChatList,
    /// #EXP-1388: the Archived page's list (view `archived`).
    pub(crate) archived: domain::chats::ChatList,
    /// S-3: the AGENT rows pinned on top.
    pub(crate) agent_rows: Vec<domain::chats::AgentChatRow>,
    /// #EXP-1733: the APP rows between the agents and the sessions.
    pub(crate) app_rows: Vec<domain::chats::AppChatRow>,
}

#[derive(Clone, PartialEq, Eq)]
struct ChatsKey {
    team_id: String,
    revisions: [u64; 9],
    /// The time labels move with the local hour (today → Yesterday).
    hour: i64,
}

/// The key and model; #LOGS-3: the instant a held answer re-derives, and
/// the duty window's end.
#[derive(Default)]
struct ChatsMemo(Option<(ChatsKey, Rc<ChatsModel>)>, Option<std::time::Instant>, Option<std::time::Instant>);

impl gpui::Global for ChatsMemo {}

/// #EXP-2027 (sidebar-tree.json): the Chats page spans EVERY member team:
/// each team's model merged, the rows newest activity first (each carries
/// its `team_id`, drawn as its team's mark).
pub(crate) fn chats_model_all(cx: &mut App) -> Rc<ChatsModel> {
    let Some(store) = Store::try_global(cx) else {
        return Rc::new(ChatsModel::default());
    };
    let teams: Vec<String> = store.collections().teams_sorted(cx).into_iter().map(|team| team.id).collect();
    let models: Vec<Rc<ChatsModel>> = teams.iter().map(|team| chats_model(team, cx)).collect();
    Rc::new(merge_chats_models(&models))
}

/// [`chats_model_all`]'s pure merge.
pub(crate) fn merge_chats_models(models: &[Rc<ChatsModel>]) -> ChatsModel {
    let mut out = ChatsModel::default();
    for model in models {
        out.list.rows.extend(model.list.rows.iter().cloned());
        out.list.archived += model.list.archived;
        out.archived.rows.extend(model.archived.rows.iter().cloned());
        out.archived.archived += model.archived.archived;
        // A global Assistant lists once.
        for row in &model.agent_rows {
            if !out.agent_rows.iter().any(|seen| seen.agent_id == row.agent_id) {
                out.agent_rows.push(row.clone());
            }
        }
        out.app_rows.extend(model.app_rows.iter().cloned());
    }
    let newest = |a: &domain::chats::ChatRow, b: &domain::chats::ChatRow| b.activity_at.cmp(&a.activity_at).then_with(|| a.session_id.cmp(&b.session_id));
    out.list.rows.sort_by(newest);
    out.archived.rows.sort_by(newest);
    out
}

/// [`ChatsModel`] of `team_id` (`domain::chats::chat_list`), memoised per
/// store change.
pub(crate) fn chats_model(team_id: &str, cx: &mut App) -> Rc<ChatsModel> {
    let Some(store) = Store::try_global(cx) else {
        return Rc::new(ChatsModel::default());
    };
    let collections = store.collections();
    let key = ChatsKey {
        team_id: team_id.to_string(),
        revisions: [
            collections.sessions.read(cx).revision(),
            collections.session_issues.read(cx).revision(),
            collections.issues.read(cx).revision(),
            collections.session_reads.read(cx).revision(),
            collections.pull_requests.read(cx).revision(),
            collections.agents.read(cx).revision(),
            // #EXP-1714: the synced teams tell a global Assistant apart.
            collections.teams.read(cx).revision(),
            // #EXP-1733: the app rows.
            collections.apps.read(cx).revision(),
            // #EXP-1990: a teammate's name leads their preview line.
            collections.users.read(cx).revision(),
        ],
        hour: now_ms() / 3_600_000,
    };
    let now = cx.background_executor().now();
    let memo = cx.default_global::<ChatsMemo>();
    if let Some((cached, model)) = &memo.0 {
        if *cached == key {
            memo.1 = None;
            return model.clone();
        }
        // #LOGS-3: the same team, an expensive last derive still inside its
        // duty window: the list holds ([`chats_model_stale_until`]).
        if cached.team_id == key.team_id && memo.2.is_some_and(|at| at > now) {
            memo.1 = memo.2;
            return model.clone();
        }
    }
    let started = std::time::Instant::now();
    let groups = chat_lists(team_id, cx);
    let model = Rc::new(derive_chats_model(team_id, &groups, cx));
    let next_at = crate::duty_cycle::next_run(started.elapsed(), cx.background_executor().now());
    *cx.global_mut::<ChatsMemo>() = ChatsMemo(Some((key, model.clone())), None, next_at);
    model
}

/// #LOGS-3: when [`chats_model`] re-derives, if its last answer was held.
pub(crate) fn chats_model_stale_until(cx: &App) -> Option<std::time::Instant> {
    cx.try_global::<ChatsMemo>().and_then(|memo| memo.1)
}

fn derive_chats_model(team_id: &str, groups: &[ChatsListGroup], cx: &App) -> ChatsModel {
    let collections = Store::global(cx).collections();
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    // #EXP-1849 (chats.json): an app's agent chat IS the app row.
    let agents = sidebar_agents_in_team(team_id, cx);
    let team_ids = synced_team_ids(cx);
    let sessions = collections.sessions.read(cx);
    let team_sessions: Vec<&SessionRow> = sessions
        .iter()
        .filter(|session| in_team_or_personal(session, team_id, &team_ids, me.as_deref()))
        .collect();
    // Only the ROOT conversations (the list's roots + my agent chats) count.
    let roots: HashSet<&str> = groups
        .iter()
        .flat_map(|group| group.rows.iter())
        .filter(|row| row.depth == 0)
        .map(|row| row.session_id.as_str())
        .chain(
            team_sessions
                .iter()
                // #EXP-1733: + my app sessions (the app rows).
                .filter(|session| session.is_root() && (session.agent_id.is_some() || session.is_app_editor()))
                .map(|session| session.id.as_str()),
        )
        .collect();
    // Session e4a04d22: the digest's messages, never the transcript.
    let keyed = digest_message_lists(cx, |owner| roots.contains(owner));
    let messages: Vec<&MessageRow> = keyed.iter().flat_map(|rows| rows.iter()).collect();
    let session_reads = collections.session_reads.read(cx);
    let reads: Vec<&SessionReadRow> = session_reads
        .iter()
        .filter(|read| roots.contains(read.session_id.as_str()))
        .collect();
    let pulls: Vec<PullRequestRow> = collections
        .pull_requests
        .read(cx)
        .iter()
        .filter(|pull| pull.team_id.as_deref() == Some(team_id))
        .cloned()
        .collect();
    let mut pr_states: HashMap<String, Vec<String>> = HashMap::new();
    for pull in &pulls {
        if let Some(root) = pull.root_session_id.as_deref() {
            pr_states.entry(root.to_string()).or_default().push(pull.state.clone().unwrap_or_default());
        }
    }
    let chat_words = crate::chats_view::ChatWords::new(&pulls);
    let words: HashMap<String, domain::session_tree::ChatRowWord> = groups
        .iter()
        .flat_map(|group| group.rows.iter())
        .filter(|row| row.depth == 0)
        .filter_map(|row| {
            chat_words
                .word_waiting(&row.session_id, row.busy, row.needs_you, row.wall.is_some(), row.waiting.is_some())
                .map(|word| (row.session_id.clone(), word))
        })
        .collect();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let offset = chrono::Local::now().offset().local_minus_utc() / 60;
    // #EXP-1399 review: an ask mirror of a session I cannot see shows no text.
    let visible: HashSet<&str> = sessions.iter().map(|session| session.id.as_str()).collect();
    // #EXP-1990: a teammate's line reads under their name (chats.json
    // `copy.preview.member`).
    let members: HashMap<String, String> = collections
        .users
        .read(cx)
        .iter()
        .filter_map(|user| Some((user.id.clone(), user.name.clone().filter(|name| !name.is_empty())?)))
        .collect();
    let list_of = |view| {
        domain::chats::chat_list(domain::chats::ChatListInput {
            groups,
            messages: &messages,
            reads: &reads,
            pr_states: &pr_states,
            words: &words,
            view,
            now: &now,
            utc_offset_minutes: offset,
            visible_session_ids: Some(&visible),
            me: me.as_deref(),
            members: Some(&members),
        })
    };
    let list = list_of(domain::chats::ChatListView::List);
    let archived = list_of(domain::chats::ChatListView::Archived);
    let agent_rows = domain::chats::agent_chat_rows(domain::chats::AgentChatRowsInput {
        agents: &agents,
        sessions: &team_sessions,
        messages: &messages,
        reads: &reads,
        me: me.as_deref(),
        members: Some(&members),
        view: domain::chats::ChatListView::List,
        now: &now,
        utc_offset_minutes: offset,
    });
    // #EXP-1733: the team's live apps (the sidebar's apps), my session each.
    let app_store = collections.apps.read(cx);
    let apps: Vec<&domain::rows::AppRow> = app_store
        .iter()
        .filter(|app| app.team_id.as_deref() == Some(team_id) && app.deleted_at.is_none())
        .collect();
    let app_rows = domain::chats::app_chat_rows(domain::chats::AppChatRowsInput {
        apps: &apps,
        sessions: &team_sessions,
        messages: &messages,
        reads: &reads,
        me: me.as_deref(),
        members: Some(&members),
        view: domain::chats::ChatListView::List,
        now: &now,
        utc_offset_minutes: offset,
    });
    ChatsModel { list, archived, agent_rows, app_rows }
}

/// #FEED-232 / #PERF-10: each team agent's unread replies in MY
/// conversation with it (the Chats model's `agent_rows[].unread_count`),
/// derived alone: the rail reads only these, and the whole model (every
/// chat's preview and time) was most of a rail derive.
/// #PERF-31: the ids of `me`'s root sessions with an agent, in the
/// collection's order: [`agent_unread_counts`]' candidates, ONE pass per
/// sessions write (each team's call walked every synced session).
fn my_agent_roots(me: &str, cx: &App) -> Rc<Vec<String>> {
    type Memo = Option<((gpui::EntityId, u64, String), Rc<Vec<String>>)>;
    thread_local! {
        static MEMO: std::cell::RefCell<Memo> = const { std::cell::RefCell::new(None) };
    }
    let Some(store) = Store::try_global(cx) else { return Rc::default() };
    let sessions = &store.collections().sessions;
    let key = (sessions.entity_id(), sessions.read(cx).revision(), me.to_string());
    if let Some(hit) = MEMO.with(|memo| memo.borrow().as_ref().filter(|(at, _)| *at == key).map(|(_, ids)| ids.clone())) {
        return hit;
    }
    let ids: Rc<Vec<String>> = Rc::new(
        sessions
            .read(cx)
            .iter()
            .filter(|session| session.parent_id.as_deref().is_none_or(str::is_empty) && session.user_id.as_deref() == Some(me) && session.agent_id.is_some())
            .map(|session| session.id.clone())
            .collect(),
    );
    MEMO.with(|memo| *memo.borrow_mut() = Some((key, ids.clone())));
    ids
}

pub(crate) fn agent_unread_counts(team_id: &str, cx: &App) -> HashMap<String, usize> {
    let Some(store) = Store::try_global(cx) else {
        return HashMap::new();
    };
    let collections = store.collections();
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    let Some(me) = me else {
        return agents_in_team(team_id, cx).into_iter().map(|agent| (agent.agent_id, 0)).collect();
    };
    let team_ids = synced_team_ids(cx);
    let sessions = collections.sessions.read(cx);
    // `agent_chat_rows`' conversation (`agent_chat_of`, #EXP-1990): the
    // agent's group chat, else my first root with it.
    let mut conversations: HashMap<&str, &SessionRow> = HashMap::new();
    for session in my_agent_roots(&me, cx).iter().filter_map(|id| sessions.get(id)).filter(|session| in_team_or_personal(session, team_id, &team_ids, Some(me.as_str()))) {
        if let Some(agent) = session.agent_id.as_deref() {
            conversations.entry(agent).or_insert(session);
        }
    }
    let session_reads = collections.session_reads.read(cx);
    agents_in_team(team_id, cx)
        .into_iter()
        .map(|agent| {
            let conversation = match agent.group_chat_id.as_deref() {
                Some(group) => sessions.get(group).filter(|row| row.is_root()),
                None => conversations.get(agent.agent_id.as_str()).copied(),
            };
            let count = conversation.map_or(0, |conversation| {
                let keyed = digest_messages_of(&[conversation], cx);
                let messages: Vec<&MessageRow> = keyed.iter().flat_map(|rows| rows.iter()).collect();
                let reads: Vec<&SessionReadRow> = session_reads.iter().filter(|read| read.session_id == conversation.id).collect();
                domain::chats::unread_count(&conversation.id, &messages, &reads)
            });
            (agent.agent_id, count)
        })
        .collect()
}

/// #EXP-1837: one agent conversation's badge (`row_badge`), what its
/// sidebar Agents row carries: its unread agent replies, attention while a
/// live conversation needs you.
pub(crate) fn conversation_badge(conversation: &SessionRow, cx: &App) -> domain::nav_badges::CountBadgeValue {
    session_badge(conversation, domain::session_tree::session_asks(conversation), cx)
}

/// A placed root's badge: its chat row's (`row_badge`: its own unread agent
/// messages, attention while any live session of its tree (`ids`) asks).
pub(crate) fn root_badge(root: &SessionRow, ids: &[String], cx: &App) -> domain::nav_badges::CountBadgeValue {
    let asks = Store::try_global(cx).is_some_and(|store| {
        let sessions = store.collections().sessions.read(cx);
        ids.iter().filter_map(|id| sessions.get(id)).any(domain::session_tree::session_asks)
    });
    session_badge(root, asks, cx)
}

fn session_badge(conversation: &SessionRow, needs_you: bool, cx: &App) -> domain::nav_badges::CountBadgeValue {
    let Some(store) = Store::try_global(cx) else {
        return domain::nav_badges::row_badge(0, needs_you);
    };
    let keyed = digest_messages_of(&[conversation], cx);
    let messages: Vec<&MessageRow> = keyed.iter().flat_map(|rows| rows.iter()).collect();
    let session_reads = store.collections().session_reads.read(cx);
    let reads: Vec<&SessionReadRow> = session_reads.iter().filter(|read| read.session_id == conversation.id).collect();
    domain::nav_badges::row_badge(domain::chats::unread_count(&conversation.id, &messages, &reads), needs_you)
}

/// #FEED-232: the Chats row's count (`nav_badges::chats_badge`): the chats
/// that need you or hold an unread reply; an archived chat only while it
/// needs you.
pub(crate) fn rail_chats_count(team_id: &str, cx: &mut App) -> domain::nav_badges::CountBadgeValue {
    let groups = chat_lists(team_id, cx);
    let Some(store) = Store::try_global(cx) else {
        return domain::nav_badges::chats_badge(&groups, &[]);
    };
    let session_reads = store.collections().session_reads.read(cx);
    let reads: Vec<&SessionReadRow> = session_reads.iter().filter(|read| read.archived_at.is_some()).collect();
    domain::nav_badges::chats_badge(&groups, &reads)
}

// ---------------------------------------------------------------------------
// Read marks (EXP-1323)
// ---------------------------------------------------------------------------

/// The newest agent-authored message of `session_id` (`whole_tree` = of
/// every session under that root) when it is newer than the viewer's
/// synced read of `session_id` — what a `sessions.markRead` would clear;
/// `None` = already read (or nothing to read).
pub(crate) fn unread_marker(session_id: &str, whole_tree: bool, cx: &App) -> Option<i64> {
    let store = Store::try_global(cx)?;
    let collections = store.collections();
    let sessions = collections.sessions.read(cx);
    // #EXP-1730: a message's session is its own `session_id`; #LOGS-11: read
    // through the store's per-session index (was every synced message).
    let mut scope: Vec<&str> = vec![session_id];
    if whole_tree {
        scope.extend(sessions.iter().filter(|session| session.id != session_id && session.root_id_or_self() == session_id).map(|session| session.id.as_str()));
    }
    let messages = collections.messages.read(cx);
    let newest = scope
        .into_iter()
        .flat_map(|owner| messages.in_group(owner))
        .filter(|message| message.author_kind.as_deref() == Some(domain::contract::MESSAGE_AUTHOR_KIND_AGENT))
        .map(|message| message.created_at.as_deref().and_then(domain::session_tree::iso_ms).unwrap_or(0))
        .max()?;
    let read = collections
        .session_reads
        .read(cx)
        .iter()
        .filter(|read| read.session_id == session_id)
        .filter_map(|read| read.read_at.as_deref().and_then(domain::session_tree::iso_ms))
        .max()
        .unwrap_or(-1);
    (newest > read).then_some(newest)
}

/// #LOGS-11: the ids of `root_id`'s tree (itself included), read once per
/// change of the sessions collection.
fn tree_session_ids(root_id: &str, cx: &App) -> Rc<Vec<String>> {
    thread_local! {
        static MEMO: std::cell::RefCell<(u64, HashMap<String, Rc<Vec<String>>>)> = Default::default();
    }
    let Some(store) = Store::try_global(cx) else {
        return Rc::default();
    };
    let sessions = store.collections().sessions.read(cx);
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.0 != sessions.revision() {
            *memo = (sessions.revision(), HashMap::new());
        }
        memo.1
            .entry(root_id.to_string())
            .or_insert_with(|| {
                let mut ids: Vec<String> = sessions.iter().filter(|session| session.id == root_id || session.root_id_or_self() == root_id).map(|session| session.id.clone()).collect();
                if !ids.iter().any(|id| id == root_id) {
                    ids.push(root_id.to_string());
                }
                Rc::new(ids)
            })
            .clone()
    })
}

/// The marks already sent this run (session id → the newest message they
/// cleared), so a render loop never re-sends one before it syncs back.
#[derive(Default)]
struct SentReads(HashMap<String, i64>);

impl gpui::Global for SentReads {}

/// The collection revisions each session's [`unread_marker`] scan last ran
/// at (`messages`, `session_reads`, `sessions` for a whole tree): the
/// screens call [`mark_read_if_unread`] every frame, and the scan walks every
/// synced message — so a frame in which nothing synced skips it.
#[derive(Default)]
struct ReadScans(HashMap<String, (u64, u64, u64)>);

impl gpui::Global for ReadScans {}

/// EXP-1323: `sessions.markRead` once `session_id` shows news the viewer
/// has not read ([`unread_marker`]): the chat (`whole_tree`, a root) or a
/// session view. A background write: a failure only logs (never a toast).
pub(crate) fn mark_read_if_unread(session_id: &str, whole_tree: bool, cx: &mut App) {
    let Some(store) = Store::try_global(cx) else {
        return;
    };
    let collections = store.collections();
    // #LOGS-11: the scanned sessions' own messages, not every synced one (a
    // busy team's every message re-scanned the open chat).
    // #LOGS-3: the tree's MEMBERS, not the sessions revision (any session
    // syncing anywhere re-scanned a long chat's every message).
    let tree: Rc<Vec<String>> = if whole_tree { tree_session_ids(session_id, cx) } else { Rc::default() };
    let messages_at = {
        let messages = collections.messages.read(cx);
        if whole_tree {
            tree.iter().map(|id| messages.group_revision(id)).max().unwrap_or(0)
        } else {
            messages.group_revision(session_id)
        }
    };
    let members = {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::hash::DefaultHasher::new();
        tree.hash(&mut hasher);
        hasher.finish()
    };
    let revisions = (messages_at, collections.session_reads.read(cx).revision(), members);
    let scans = cx.default_global::<ReadScans>();
    if scans.0.get(session_id) == Some(&revisions) {
        return;
    }
    scans.0.insert(session_id.to_string(), revisions);
    let Some(newest) = unread_marker(session_id, whole_tree, cx) else {
        return;
    };
    let sent = cx.default_global::<SentReads>();
    if sent.0.get(session_id).is_some_and(|marked| *marked >= newest) {
        return;
    }
    sent.0.insert(session_id.to_string(), newest);
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        return;
    };
    let session_id = session_id.to_string();
    cx.background_executor()
        .spawn(async move {
            if let Err(err) = api::sessions::mark_read(&trpc, &session_id) {
                log::warn!("[chats] mark {session_id} read failed: {err}");
            }
        })
        .detach();
}

/// One row of the rail's Active band (EXP-1318): a chat the shapes make
/// visible that needs you, runs, or still asks for a merge — the mark and
/// the title, no identifier, no caption. #EXP-1461: a ROOT only (its
/// tree's state rolled up; no nested children, no fold row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveRootRow {
    pub(crate) root_id: String,
    /// EXP-1323: a bold title.
    pub(crate) unread: bool,
    pub(crate) team_id: String,
    pub(crate) title: String,
    pub(crate) busy: bool,
    pub(crate) needs_you: bool,
    /// EXP-1318: the root session's device (the trailing device icon).
    pub(crate) device_id: Option<String>,
    /// Every session of the tree — the row stays lit while one is on screen.
    pub(crate) session_ids: Vec<String>,
}

/// Pure core of [`live_roots_for_rail`]: the contract's `railChats` over
/// the Chats bands (`groups`, every visible chat, not only mine), the
/// words off the team's pull requests; group order.
pub(crate) fn live_roots_from(
    groups: &[ChatsListGroup],
    sessions: &[&SessionRow],
    team_pulls: &[PullRequestRow],
) -> Vec<LiveRootRow> {
    live_roots_with(groups, sessions, &crate::chats_view::ChatWords::new(team_pulls), |_| None)
}

/// [`live_roots_from`] over the team's words read once.
fn live_roots_with(groups: &[ChatsListGroup], sessions: &[&SessionRow], words: &crate::chats_view::ChatWords, keep: impl Fn(&str) -> Option<Vec<String>>) -> Vec<LiveRootRow> {
    let rows = domain::session_tree::rail_chats(groups, |row| words.word(&row.session_id, row.busy, row.needs_you, row.wall.is_some()));
    // #LOGS-11 / #PERF-3: the trees of the rail's rows only, in one pass.
    let kept: HashMap<String, Vec<String>> = rows.iter().filter_map(|row| keep(&row.session_id).map(|ids| (row.session_id.clone(), ids))).collect();
    let wanted: HashSet<&str> = rows.iter().map(|row| row.session_id.as_str()).filter(|id| !kept.contains_key(*id)).collect();
    let trees = rail_trees(&wanted, sessions);
    drop(wanted);
    live_rows_keeping(rows, |id| kept.get(id).cloned(), |id| trees.get(id).cloned().unwrap_or_default())
}

/// The sessions of each `wanted` row's tree: the sessions it roots, and a
/// wanted session that is not a root itself.
fn rail_trees<'a>(wanted: &HashSet<&str>, sessions: &[&'a SessionRow]) -> HashMap<&'a str, Vec<&'a SessionRow>> {
    let mut trees: HashMap<&str, Vec<&SessionRow>> = HashMap::new();
    if !wanted.is_empty() {
        for session in sessions.iter().copied() {
            let root = session.root_id_or_self();
            if wanted.contains(root) {
                trees.entry(root).or_default().push(session);
            }
            if root != session.id && wanted.contains(session.id.as_str()) {
                trees.entry(session.id.as_str()).or_default().push(session);
            }
        }
    }
    trees
}

/// The rail's rows as live roots, each with its tree: as `kept` answers it
/// (#EXP-2555: a root no sessions write touched keeps its ordered tree),
/// else ordered from `tree_of`.
fn live_rows_keeping<'a>(rows: Vec<domain::session_tree::ChatsListRow>, kept: impl Fn(&str) -> Option<Vec<String>>, tree_of: impl Fn(&str) -> Vec<&'a SessionRow>) -> Vec<LiveRootRow> {
    rows.into_iter()
        .map(|row| {
            let session_ids = kept(row.session_id.as_str()).unwrap_or_else(|| {
                note_rail_root_gathered(&row.session_id);
                tree_order(&tree_of(row.session_id.as_str())).iter().map(|session| session.id.clone()).collect()
            });
            LiveRootRow {
                session_ids,
                root_id: row.session_id,
                unread: row.unread,
                team_id: row.team_id,
                title: row.title,
                busy: row.busy,
                needs_you: row.needs_you,
                device_id: row.device_id,
            }
        })
        .collect()
}

/// #PERF-3: the team's chat words ([`crate::chats_view::ChatWords`]), once
/// per change of its pull requests.
fn team_chat_words(team_id: &str, cx: &App) -> Rc<crate::chats_view::ChatWords> {
    // Per team (#EXP-2027: the rail asks for every team per refresh).
    type Memo = HashMap<String, (Rc<Vec<PullRequestRow>>, Rc<crate::chats_view::ChatWords>)>;
    thread_local! {
        static MEMO: std::cell::RefCell<Memo> = Default::default();
    }
    let pulls = team_pulls(team_id, cx);
    if let Some(hit) = MEMO.with(|memo| memo.borrow().get(team_id).filter(|(at, _)| Rc::ptr_eq(at, &pulls)).map(|(_, words)| words.clone())) {
        return hit;
    }
    let words = Rc::new(crate::chats_view::ChatWords::new(&pulls));
    MEMO.with(|memo| memo.borrow_mut().insert(team_id.to_string(), (pulls, words.clone())));
    words
}

/// #PERF-3: the team's pull requests, once per change of the collection (a
/// sessions write re-derived the rail and cloned all of them).
pub(crate) fn team_pulls(team_id: &str, cx: &App) -> Rc<Vec<PullRequestRow>> {
    // Per team: the team picker's counts fold every synced team (#FEED-232).
    type Memo = HashMap<String, ((gpui::EntityId, u64), Rc<Vec<PullRequestRow>>)>;
    thread_local! {
        static MEMO: std::cell::RefCell<Memo> = Default::default();
    }
    let Some(store) = Store::try_global(cx) else { return Rc::default() };
    let pulls = &store.collections().pull_requests;
    let key = (pulls.entity_id(), pulls.read(cx).revision());
    if let Some(hit) = MEMO.with(|memo| memo.borrow().get(team_id).filter(|(at, _)| *at == key).map(|(_, rows)| rows.clone())) {
        return hit;
    }
    let rows: Rc<Vec<PullRequestRow>> = Rc::new(pulls.read(cx).iter().filter(|pull| pull.team_id.as_deref() == Some(team_id)).cloned().collect());
    MEMO.with(|memo| memo.borrow_mut().insert(team_id.to_string(), (key, rows.clone())));
    rows
}

/// #EXP-2555: the rail rows whose per-root work ran (a live row's tree, an
/// Active row's glyph and menu, a placed row's tree, title and badge): the
/// gate's budget, one session write = its own root.
/// #EXP-2555: the roots whose tree the sessions writes since `since` (the
/// collection's entity and revision) touched: each written row's root and
/// the row itself (a reader also drops a kept tree holding a written row:
/// the row may have left it). `None` = not told (another store, a wholesale write, a
/// log overrun, a row gone): every root moved.
pub(crate) fn roots_written_since(since: Option<(gpui::EntityId, u64)>, cx: &App) -> Option<HashSet<String>> {
    let store = Store::try_global(cx)?;
    let collection = &store.collections().sessions;
    let (entity, revision) = since?;
    if entity != collection.entity_id() {
        return None;
    }
    let sessions = collection.read(cx);
    let mut roots = HashSet::new();
    for key in sessions.changed_since(revision)? {
        let sync::protocol::RowKey::Single(id) = key else { return None };
        let row = sessions.get(id)?;
        roots.insert(row.root_id_or_self().to_string());
        roots.insert(id.clone());
    }
    Some(roots)
}

/// #EXP-2555 (bench): the rail keeps no per-root rows (the whole gathers
/// a session write cost before).
#[cfg(test)]
thread_local! {
    pub(crate) static RAIL_KEEPS_NOTHING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn rail_keeps_nothing() -> bool {
    RAIL_KEEPS_NOTHING.with(std::cell::Cell::get)
}

#[cfg(not(test))]
pub(crate) fn rail_keeps_nothing() -> bool {
    false
}

#[cfg(test)]
thread_local! {
    pub(crate) static RAIL_ROOTS_GATHERED: std::cell::RefCell<std::collections::BTreeSet<String>> = Default::default();
}

#[cfg(test)]
pub(crate) fn note_rail_root_gathered(root: &str) {
    RAIL_ROOTS_GATHERED.with(|roots| roots.borrow_mut().insert(root.to_string()));
}

#[cfg(not(test))]
pub(crate) fn note_rail_root_gathered(_root: &str) {}

/// The rail's Active band for `team_id` ([`live_roots_from`]).
pub(crate) fn live_roots_for_rail(team_id: &str, cx: &mut App) -> Vec<LiveRootRow> {
    // Per team (#EXP-2027: the rail asks for every team per refresh).
    type Memo = HashMap<String, ((Rc<Vec<ChatsListGroup>>, Rc<crate::chats_view::ChatWords>, gpui::EntityId, u64), Vec<LiveRootRow>)>;
    thread_local! {
        static MEMO: std::cell::RefCell<Memo> = Default::default();
    }
    let groups = chat_lists(team_id, cx);
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let words = team_chat_words(team_id, cx);
    let sessions = &store.collections().sessions;
    // #PERF-10: the bands, the words and the trees as they were: the rows
    // stand (an agent, a team or a read mark write moved none of them).
    let stamp = (sessions.entity_id(), sessions.read(cx).revision());
    let (hit, before) = MEMO.with(|memo| {
        let memo = memo.borrow();
        let Some(((at_groups, at_words, store, revision), rows)) = memo.get(team_id) else { return (None, None) };
        if Rc::ptr_eq(at_groups, &groups) && Rc::ptr_eq(at_words, &words) && (*store, *revision) == stamp {
            return (Some(rows.clone()), None);
        }
        // #EXP-2555: the trees as they were, for the roots no write touched.
        let trees: HashMap<String, Vec<String>> = rows.iter().map(|row| (row.root_id.clone(), row.session_ids.clone())).collect();
        (None, Some(((*store, *revision), trees)))
    });
    if let Some(rows) = hit {
        return rows;
    }
    let (moved, kept) = match before {
        Some((at, trees)) if !rail_keeps_nothing() => (roots_written_since(Some(at), cx), trees),
        _ => (None, HashMap::new()),
    };
    // A tree a written row left (a child moved to another root) moved too.
    let keep = |root: &str| {
        let moved = moved.as_ref().filter(|moved| !moved.contains(root))?;
        kept.get(root).filter(|ids| !ids.iter().any(|id| moved.contains(id))).cloned()
    };
    let sessions = sessions.read(cx);
    // #PERF-31: the trees as the team's chat rows keep them (by root, per
    // sessions write), not a pass over every synced session per team.
    let live = match cx.try_global::<IncrementalChatRows>().and_then(|kept| kept.0.get(team_id)) {
        Some(kept) => {
            let rows = domain::session_tree::rail_chats(&groups, |row| words.word(&row.session_id, row.busy, row.needs_you, row.wall.is_some()));
            live_rows_keeping(rows, keep, |id| kept.tree(id, team_id, &sessions))
        }
        None => {
            let rows: Vec<&SessionRow> = sessions.iter().filter(|session| session.team_id.as_deref() == Some(team_id)).collect();
            live_roots_with(&groups, &rows, &words, keep)
        }
    };
    MEMO.with(|memo| memo.borrow_mut().insert(team_id.to_string(), ((groups, words, stamp.0, stamp.1), live.clone())));
    live
}

/// Re-render a view whenever one of the five session collections (or the
/// issues they name) changes — the observe set every session surface needs.
pub(crate) fn observe_session_collections<V: 'static>(cx: &mut gpui::Context<V>) -> Vec<gpui::Subscription> {
    let mut subscriptions = observe_session_rows(cx);
    if let Some(store) = Store::try_global(cx) {
        let messages = store.collections().messages.clone();
        subscriptions.push(cx.observe(&messages, |_, _, cx| cx.notify()));
    }
    subscriptions
}

/// [`observe_session_collections`] without the transcripts (`messages`):
/// for a view that reads only the rows and their digests (#LOGS-11: the
/// rail, which a busy account's streaming messages re-rendered on every
/// delta).
pub(crate) fn observe_session_rows<V: 'static>(cx: &mut gpui::Context<V>) -> Vec<gpui::Subscription> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let collections = store.collections().clone();
    vec![
        cx.observe(&collections.sessions, |_, _, cx| cx.notify()),
        cx.observe(&collections.session_issues, |_, _, cx| cx.notify()),
        cx.observe(&collections.pull_requests, |_, _, cx| cx.notify()),
        cx.observe(&collections.pull_request_issues, |_, _, cx| cx.notify()),
        cx.observe(&collections.issues, |_, _, cx| cx.notify()),
        // #EXP-1380: the Chats list's unread badges, bold titles and bubble
        // rings follow the viewer's read marks.
        cx.observe(&collections.session_reads, |_, _, cx| cx.notify()),
        // NEW-2: the Agents rows are the agent definitions.
        cx.observe(&collections.agents, |_, _, cx| cx.notify()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::session_tree::ChatsListKey;
    use serde_json::json;

    /// #EXP-2027 hang (0.14.173): the rail derives EVERY team per refresh;
    /// one sessions write must derive that write's tree, not every team's
    /// whole list (one-slot memos made each team a whole derive: 8 teams ×
    /// 300 trees every refresh, idle or not, the main thread pinned on mint).
    #[gpui::test]
    fn a_rail_refresh_over_many_teams_derives_only_the_written_tree(cx: &mut gpui::TestAppContext) {
        use sync::ShapeRow as _;
        const TEAMS: usize = 8;
        const ROOTS: usize = 300;
        let teams: Vec<String> = (0..TEAMS).map(|t| format!("t{t}")).collect();
        let row = |id: &str, root: Option<&str>, team: &str, updated: &str| -> SessionRow {
            serde_json::from_value(json!({"id": id, "team_id": team, "root_id": root.unwrap_or(id), "parent_id": root, "status": "idle", "shared": true, "created_at": "2026-11-01T09:00:00.000Z", "updated_at": updated})).unwrap()
        };
        cx.update(|cx| {
            let store = Store::open(cx, None, None);
            cx.set_global(store);
            let sessions = Store::global(cx).collections().sessions.clone();
            sessions.update(cx, |c, cx| {
                for team in &teams {
                    for n in 0..ROOTS {
                        let root = format!("{team}-r{n}");
                        let r = row(&root, None, team, "2026-11-10T10:00:00.000Z");
                        c.seed(r.key(), r);
                        let child = row(&format!("{team}-c{n}"), Some(&root), team, "2026-11-10T10:00:00.000Z");
                        c.seed(child.key(), child);
                    }
                }
                cx.notify();
            });
        });
        // What a refresh asks for (rail_chats_count + live_roots_for_rail).
        let refresh = |cx: &mut gpui::TestAppContext| -> usize {
            cx.update(|cx| {
                CHAT_TREES_DERIVED.with(|n| n.set(0));
                for team in &teams {
                    let _ = rail_chats_count(team, cx);
                    let _ = live_roots_for_rail(team, cx);
                }
                CHAT_TREES_DERIVED.with(std::cell::Cell::get)
            })
        };
        assert_eq!(refresh(cx), TEAMS * ROOTS, "the first refresh derives every tree once");
        assert_eq!(refresh(cx), 0, "an unchanged store derives nothing");
        cx.update(|cx| {
            let sessions = Store::global(cx).collections().sessions.clone();
            sessions.update(cx, |c, cx| {
                let r = row("t3-c7", Some("t3-r7"), "t3", "2026-11-12T10:00:00.000Z");
                c.seed(r.key(), r);
                cx.notify();
            });
        });
        // Budget: the written tree (was every team's whole derive = 2,400).
        assert!(refresh(cx) <= 1, "one write derives its own tree only");
    }

    /// #PERF-31: the first prompts a chat's view folds in are kept per
    /// session: after writes, removals and a new session they equal a
    /// fresh decode of every digest.
    #[gpui::test]
    fn kept_first_prompts_equal_a_fresh_decode(cx: &mut gpui::TestAppContext) {
        use sync::ShapeRow as _;
        let row = |id: &str, prompt: Option<&str>| -> SessionRow {
            let digest = prompt.map(|body| json!({"first": {"id": format!("{id}-m"), "authorKind": "user", "body": body, "createdAt": "2026-11-01T09:00:00.000Z"}}));
            serde_json::from_value(json!({"id": id, "team_id": "t1", "root_id": id, "status": "idle", "shared": true, "created_at": "2026-11-01T09:00:00.000Z", "digest": digest})).unwrap()
        };
        let write = |rows: Vec<SessionRow>, removed: Vec<&str>, cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                let sessions = Store::global(cx).collections().sessions.clone();
                sessions.update(cx, |c, cx| {
                    for r in rows {
                        c.seed(r.key(), r);
                    }
                    for id in &removed {
                        c.remove_for_test(&sync::protocol::RowKey::Single((*id).into()));
                    }
                    cx.notify();
                });
            });
        };
        let same = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                let sessions = Store::global(cx).collections().sessions.read(cx);
                let kept = first_prompts(sessions, cx);
                let fresh: HashMap<String, MessageRow> = sessions.iter().filter_map(|session| Some((session.id.clone(), first_prompt(session)?))).collect();
                assert_eq!(*kept, fresh);
            })
        };
        cx.update(|cx| {
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        write((0..10).map(|n| row(&format!("s{n}"), (n % 3 != 0).then_some("Fix the flaky list"))).collect(), vec![], cx);
        same(cx);
        write(vec![row("s1", Some("Another first line")), row("s2", None), row("s3", Some("Now it has one")), row("s10", Some("A new chat"))], vec!["s4"], cx);
        same(cx);
    }

    /// #PERF-31: the rail's live roots read their trees off the kept chat
    /// rows (no pass over every session): after every kind of tree move
    /// they equal the reference pass over the team's sessions.
    #[gpui::test]
    fn live_roots_off_the_kept_trees_equal_a_pass_over_the_sessions(cx: &mut gpui::TestAppContext) {
        use sync::ShapeRow as _;
        let row = |id: &str, root: Option<&str>, team: &str, status: &str, created: &str| -> SessionRow {
            serde_json::from_value(json!({"id": id, "team_id": team, "root_id": root.unwrap_or(id), "parent_id": root, "status": status, "busy": status == "running", "shared": true, "created_at": created, "updated_at": "2026-11-10T10:00:00.000Z"})).unwrap()
        };
        let write = |rows: Vec<SessionRow>, removed: Vec<&str>, cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                let sessions = Store::global(cx).collections().sessions.clone();
                sessions.update(cx, |c, cx| {
                    for r in rows {
                        c.seed(r.key(), r);
                    }
                    for id in &removed {
                        c.remove_for_test(&sync::protocol::RowKey::Single((*id).into()));
                    }
                    cx.notify();
                });
            });
        };
        let same = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                for team in ["t1", "t2"] {
                    let kept = live_roots_for_rail(team, cx);
                    let groups = chat_lists(team, cx);
                    let sessions = Store::global(cx).collections().sessions.read(cx);
                    let rows: Vec<&SessionRow> = sessions.iter().filter(|s| s.team_id.as_deref() == Some(team)).collect();
                    let pass = live_roots_from(&groups, &rows, &team_pulls(team, cx));
                    assert_eq!(kept, pass, "team {team}");
                }
            })
        };
        cx.update(|cx| {
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        let mut rows = Vec::new();
        for n in 0..12 {
            let team = if n % 3 == 0 { "t2" } else { "t1" };
            let root = format!("r{n}");
            rows.push(row(&root, None, team, if n % 2 == 0 { "running" } else { "idle" }, &format!("2026-11-01T09:00:{n:02}.000Z")));
            for k in 0..(n % 4) {
                rows.push(row(&format!("{root}-c{k}"), Some(&root), team, if k == 0 { "running" } else { "ended" }, &format!("2026-11-02T09:00:{k:02}.000Z")));
            }
        }
        write(rows, vec![], cx);
        same(cx);
        // A child joins another tree; a root starts running; a child ends.
        write(vec![row("r3-c1", Some("r6"), "t2", "running", "2026-11-03T09:00:00.000Z"), row("r1", None, "t1", "running", "2026-11-01T09:00:01.000Z"), row("r5-c0", Some("r5"), "t1", "ended", "2026-11-02T09:00:00.000Z")], vec![], cx);
        same(cx);
        // A session moves team; a child and a root go.
        write(vec![row("r4", None, "t2", "running", "2026-11-01T09:00:04.000Z")], vec!["r2-c1", "r8"], cx);
        same(cx);
    }

    /// #LOGS-11: a chat's view and messages after agent replies stream in
    /// (the incremental append) equal a fresh read of the same store; an
    /// edit reads afresh.
    #[gpui::test]
    fn streamed_replies_append_to_the_chat_as_a_fresh_read_would(cx: &mut gpui::TestAppContext) {
        use sync::ShapeRow as _;
        let message = |id: &str, kind: &str, body: &str, at: &str| -> MessageRow {
            serde_json::from_value(json!({"id": id, "session_id": "r1", "author_kind": kind, "body": body, "created_at": at})).unwrap()
        };
        cx.update(|cx| {
            let store = Store::open(cx, None, None);
            cx.set_global(store);
            let collections = Store::global(cx).collections().clone();
            let root: SessionRow = serde_json::from_value(json!({"id": "r1", "team_id": "t1", "root_id": "r1", "status": "running", "shared": true, "created_at": "2026-11-01T09:00:00.000Z"})).unwrap();
            collections.sessions.update(cx, |c, cx| {
                c.seed(root.key(), root);
                cx.notify();
            });
            let seed = |rows: Vec<MessageRow>, cx: &mut App| {
                collections.messages.update(cx, |c, cx| {
                    for row in rows {
                        c.seed(row.key(), row);
                    }
                    cx.notify();
                })
            };
            seed(vec![message("m1", "user", "Fix the list", "2026-11-01T09:00:01.000Z"), message("m2", "agent", "On it", "2026-11-01T09:00:02.000Z")], cx);
            let now = 1_793_000_000_000;
            let fresh = |cx: &App| chat_view(root_id(), None, now, false, false, cx).map(|(view, _)| view);
            fn root_id() -> &'static str {
                "r1"
            }
            assert_eq!(root_chat_view("r1", now, cx).as_deref(), fresh(cx).as_ref());
            assert_eq!(messages_of_session("r1", cx).len(), 2);
            // Two replies stream in, one empty: appended.
            seed(vec![message("m3", "agent", "Found it", "2026-11-01T09:00:03.000Z"), message("m4", "agent", " ", "2026-11-01T09:00:04.000Z")], cx);
            seed(vec![message("m5", "agent", "Pushed", "2026-11-01T09:00:05.000Z")], cx);
            assert_eq!(root_chat_view("r1", now, cx).as_deref(), fresh(cx).as_ref());
            let ids: Vec<String> = messages_of_session("r1", cx).iter().map(|m| m.id.clone()).collect();
            assert_eq!(ids, ["m1", "m2", "m3", "m4", "m5"]);
            // A person's message and an edit of an earlier row: afresh.
            seed(vec![message("m6", "user", "Thanks", "2026-11-01T09:00:06.000Z"), message("m2", "agent", "On it, edited", "2026-11-01T09:00:02.000Z")], cx);
            assert_eq!(root_chat_view("r1", now, cx).as_deref(), fresh(cx).as_ref());
            let bodies: Vec<String> = messages_of_session("r1", cx).iter().map(|m| m.body.clone().unwrap_or_default()).collect();
            assert_eq!(bodies[1], "On it, edited");
            assert_eq!(bodies.len(), 6);
        });
    }

    fn row(value: serde_json::Value) -> SessionRow {
        serde_json::from_value(value).unwrap()
    }

    fn root(id: &str, team: &str, user: &str, status: &str) -> SessionRow {
        row(json!({
            "id": id, "team_id": team, "kind": "thread", "user_id": user,
            "status": status, "busy": status == "running", "root_id": id, "shared": true,
            "created_at": "2026-10-13T10:00:00.000Z",
            "updated_at": "2026-10-13T10:00:00.000Z",
        }))
    }

    fn child(id: &str, root_id: &str, team: &str, user: &str, status: &str, updated_at: &str) -> SessionRow {
        row(json!({
            "id": id, "team_id": team, "kind": "thread", "user_id": user,
            "status": status, "busy": status == "running", "parent_id": root_id, "root_id": root_id, "depth": 1,
            "created_at": "2026-10-13T10:01:00.000Z",
            "updated_at": updated_at,
        }))
    }

    #[test]
    fn working_means_queued_or_busy() {
        assert!(session_is_working(&root("a", "t", "me", "queued")));
        // `root` marks a `running` row busy (a turn in flight).
        assert!(session_is_working(&root("a", "t", "me", "running")));
        assert!(!session_is_working(&root("a", "t", "me", "idle")));
        assert!(!session_is_working(&root("a", "t", "me", "ended")));
        // S-3: `running` between turns (not busy) is idle, not working.
        let mut between = root("a", "t", "me", "running");
        between.busy = false;
        assert!(!session_is_working(&between));
        // Waiting on a person beats busy; ended never works.
        let mut asking = root("a", "t", "me", "running");
        asking.needs_input = true;
        assert!(!session_is_working(&asking));
        let mut over = root("a", "t", "me", "ended");
        over.busy = true;
        assert!(!session_is_working(&over));
    }

    /// EXP-1318: the Active band = needs you + running + the recent rows
    /// still asking for a merge, every visible chat (not only mine).
    #[test]
    fn the_rail_lists_needs_you_running_and_ready_to_merge() {
        let band = |key: ChatsListKey, ids: &[&str]| ChatsListGroup {
            key,
            title: key.title().to_string(),
            rows: ids
                .iter()
                .map(|id| domain::session_tree::ChatsListRow {
                    session_id: id.to_string(),
                    team_id: "t1".into(),
                    depth: 0,
                    parent_id: None,
                    root_id: id.to_string(),
                    title: id.to_string(),
                    device_id: None,
                    busy: false,
                    needs_you: false,
                    unread: false,
                    activity_at: String::new(),
                    wall: None,
                    waiting: None,
                })
                .collect(),
        };
        let groups = [band(ChatsListKey::Running, &["r1"]), band(ChatsListKey::Recent, &["r2", "r3"])];
        let sessions = [
            root("r1", "t1", "someone", "running"),
            child("c1", "r1", "t1", "me", "running", "2026-10-13T11:00:00.000Z"),
            root("r2", "t1", "me", "idle"),
            root("r3", "t1", "me", "idle"),
        ];
        let refs: Vec<&SessionRow> = sessions.iter().collect();
        let pulls: Vec<PullRequestRow> = vec![serde_json::from_value(json!({
            "id": "p", "root_session_id": "r3", "state": "open",
        }))
        .unwrap()];
        let rows = live_roots_from(&groups, &refs, &pulls);
        let ids: Vec<&str> = rows.iter().map(|row| row.root_id.as_str()).collect();
        assert_eq!(ids, vec!["r1", "r3"]);
        assert_eq!(rows[0].session_ids, vec!["r1".to_string(), "c1".to_string()]);
    }


}
