//! EXP-1294: the session tree's view models — the Rust twin of
//! `packages/domain-contract/src/session-tree.ts` (iOS ExpCore
//! `SessionTree.swift`, Android `domain/SessionTree.kt`), byte-locked by the
//! fixtures every mirror replays:
//!
//! * `fixtures/session-card.json`   → [`session_card`] (THE session card);
//! * `fixtures/session-chat.json` → [`build_session_chat`] (the chat
//!   screen: tabs, conversation rows, composer target) + [`guide_pull_request`]
//!   (the Guide's ONE PR);
//! * `fixtures/chat-list.json`   → [`partition_chats`] (the Chats page:
//!   Needs you · Running · Recent, live trees nested, EXP-1323) +
//!   [`chats_list_unread`] (the nav dot) + [`list_agents`] (the rail's Agents).
//!
//! The copy, icon concepts, tones and test ids come FROM the fixtures
//! ([`SESSION_CARD`], [`SESSION_CHAT`], [`CHATS_LIST`]), never re-typed. Inputs
//! are the synced domain rows themselves ([`SessionRow`], [`SessionIssueRow`],
//! [`MessageRow`], [`PullRequestRow`]) plus a small [`TreeIssue`], so the UI
//! converts nothing. Timestamps stay ISO strings (parsed with the crate's one
//! ISO reader); `now_ms` = epoch milliseconds. Pure; the view types serialize
//! to the fixtures' camelCase shape so the replay compares whole values.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::activity_fold::parse_instant;
use crate::contract::{
    MESSAGE_AUTHOR_KIND_AGENT, MESSAGE_AUTHOR_KIND_USER, MESSAGE_CARD_KIND_ASK, MESSAGE_CARD_KIND_EVENT,
    MESSAGE_CARD_KIND_ACTION, MESSAGE_CARD_KIND_PICTURE, MESSAGE_CARD_KIND_PLAN, MESSAGE_CARD_KIND_QUESTION,
    MESSAGE_CARD_KIND_REPLIES, MESSAGE_CARD_KIND_REPORT, MESSAGE_CARD_KIND_SESSION,
    MESSAGE_CARD_KIND_SUBAGENT, MESSAGE_CARD_KIND_SURFACE,
    MESSAGE_CARD_KIND_SUGGESTIONS, MESSAGE_CARD_KIND_THREAD_STARTED,
    SESSION_STATUS_ENDED, SESSION_STATUS_QUEUED,
    PR_STATE_MERGED,
};
use crate::rows::{AgentDefRow, Issue, MessageRow, PullRequestRow, SessionIssueRow, SessionReadRow, SessionRow};
use crate::session_title::session_titles;

/// A resolved title from [`session_titles`] (`""` when absent, TS `?? ''`).
fn title_of<'t>(titles: &'t HashMap<String, String>, id: &str) -> &'t str {
    titles.get(id).map_or("", String::as_str)
}

// ---------------------------------------------------------------------------
// Fixture-sourced copy
// ---------------------------------------------------------------------------

/// One string per [`SessionState`] (the fixtures key them snake_case).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateStrings {
    pub working: String,
    pub needs_you: String,
    pub idle: String,
    pub done: String,
}

impl StateStrings {
    pub fn get(&self, state: SessionState) -> &str {
        match state {
            SessionState::Working => &self.working,
            SessionState::NeedsYou => &self.needs_you,
            SessionState::Idle => &self.idle,
            SessionState::Done => &self.done,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCardCopy {
    /// The muted state word per state.
    pub states: StateStrings,
    /// NEW-1: the word per `blocked.kind` of a session that needs you
    /// (`rate_limit` → `Usage limit`, `unclaimed`, `stuck`).
    pub blocked_kinds: BTreeMap<String, String>,
    /// #NEW-49: an idle card's word while it waits (`Waiting on {labels}`).
    pub waiting: String,
    /// #NEW-49: the tail past `waitingMax` labels (` +{count}`).
    pub waiting_more: String,
}

/// EXP-1374 / S-3: `session-card.json` `banner` (text), `bannerIcons`,
/// `bannerLabels` = the Dock banner per id (background, queued).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionBannerCopy {
    pub background: String,
    /// #EXP-1405: a queued row waiting for its device.
    pub queued: String,
    /// #EXP-1703: a session whose device stayed away (`{device}` slot in the
    /// text).
    pub offline: String,
}

impl SessionBannerCopy {
    pub fn get(&self, id: SessionBannerId) -> &str {
        match id {
            SessionBannerId::Background => &self.background,
            SessionBannerId::Queued => &self.queued,
            SessionBannerId::Offline => &self.offline,
        }
    }
}

/// #EXP-1703: `session-card.json` `bannerActions` (the banner's trailing
/// action word per id; only `offline` has one).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionBannerActions {
    /// `Move` (opens the device-move picker).
    pub offline: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SessionCardTestIds {
    pub card: String,
}

/// `fixtures/session-card.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCardSpec {
    pub copy: SessionCardCopy,
    /// Icon CONCEPT per state (`coding-running`, `ui-clock`, …).
    pub icons: StateStrings,
    /// Tone per state (`muted`, `foreground`, `amber`, `rose`).
    pub tones: StateStrings,
    pub test_ids: SessionCardTestIds,
    /// EXP-1374: the Dock banner's text ([`session_banner`]).
    pub banner: SessionBannerCopy,
    /// S-3: the banner's icon concept per id.
    pub banner_icons: SessionBannerCopy,
    /// S-3: the banner's label per id.
    pub banner_labels: SessionBannerCopy,
    /// #EXP-1703: the banner's action word per id.
    pub banner_actions: SessionBannerActions,
    /// #EXP-1703: the `{device}` of an unknown device (`Its device`).
    pub banner_device: String,
    /// #NEW-49: how many labels [`session_waiting`] names before ` +N`.
    pub waiting_max: usize,
    /// #EXP-1943: a call in the chat ([`call_card`], [`call_view`]).
    pub call: CallCopy,
}

/// #EXP-1943: `session-card.json` `call` (the call card's and the call
/// view's copy).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CallCopy {
    /// Icon CONCEPT (`voice-call`).
    pub icon: String,
    pub tone: String,
    /// `In a call · {timer}`.
    pub running: String,
    /// `Call ended after {duration}`.
    pub ended: String,
    pub seconds: String,
    pub minutes: String,
    pub hours: String,
    pub view_title: String,
    pub view_running: String,
    pub subtitle: String,
    pub when: String,
    pub when_running: String,
    pub today: String,
    /// The call view's summary band label.
    pub summary: String,
    /// The server's lines in a call session (one `{placeholder}` each).
    pub prompts: CallPrompts,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallPrompts {
    pub request: String,
    pub resume: String,
    pub ended: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatCopy {
    /// `Untitled`.
    pub untitled: String,
    /// The reply composer's placeholder (`Reply…`).
    pub placeholder: String,
    /// The first tab (`Conversation`).
    pub conversation: String,
    /// The last tab (`Guide`).
    pub guide: String,
    /// Event templates by `messageEventKind` (`{issue}` / `{pr}` slots).
    pub events: BTreeMap<String, String>,
    /// EXP-1323: a child's report line (`Report from {session}`).
    pub report: String,
    /// EXP-1323: the suggestions card's copy.
    pub suggestions: SuggestionsCopy,
    /// EXP-1211: the quick replies row above the composer.
    pub replies: RepliesCopy,
    /// S-3: the inter-session link's lead by kind.
    pub xref: XrefCopy,
    /// S-3: the engine's notice for a turn that ended with nothing said,
    /// thought or done (`{reason}` = the ACP stopReason).
    #[serde(rename = "emptyTurn")]
    pub empty_turn: String,
}

/// S-3: `session-chat.json` `copy.xref` (the [`SessionXref`] lead).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct XrefCopy {
    pub message: String,
    pub report: String,
    pub started: String,
    pub reported: String,
}

impl XrefCopy {
    /// The lead for a [`SessionXref::kind`] (`""` for an unknown kind).
    pub fn lead(&self, kind: &str) -> &str {
        match kind {
            "message" => &self.message,
            "report" => &self.report,
            "started" => &self.started,
            "reported" => &self.reported,
            _ => "",
        }
    }
}

/// EXP-1211: `session-chat.json` `copy.replies`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepliesCopy {
    /// The row's accessible label (`Quick replies`).
    pub label: String,
    /// The trailing × button's label (`Dismiss quick replies`).
    pub dismiss: String,
}

/// EXP-1323: `session-chat.json` `copy.suggestions` (`{count}` /
/// `{issue}` slots).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionsCopy {
    pub one: String,
    pub many: String,
    pub started: String,
    pub start_all: String,
    pub start: String,
    pub here: String,
    pub options: String,
    pub start_on: String,
    pub start_with: String,
    pub file: String,
    pub dismiss: String,
    pub sent_here: String,
    pub filed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatTestIds {
    pub tabs: String,
    pub conversation: String,
    pub composer: String,
    /// EXP-1316: the header's Merge pill (`Merge PR` | `Merge stack`).
    #[serde(rename = "guideMerge")]
    pub guide_merge: String,
    /// EXP-1307: the header's Guide `…` trigger.
    #[serde(rename = "guideMenu")]
    pub guide_menu: String,
    /// EXP-1323: a report row, the suggestions card, the live tail.
    pub report: String,
    pub suggestions: String,
    /// EXP-1211: the quick replies row.
    pub replies: String,
    #[serde(rename = "liveTail")]
    pub live_tail: String,
    /// S-3: an inter-session link header.
    pub xref: String,
}

/// `fixtures/session-chat.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSpec {
    pub copy: ChatCopy,
    pub test_ids: ChatTestIds,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsListGroupTitles {
    pub needs_you: String,
    pub running: String,
    pub recent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsListCopy {
    /// The page / rail entry name (`Chats`).
    pub title: String,
    /// The rail section header (`Agents`).
    pub agents: String,
    pub groups: ChatsListGroupTitles,
    /// The empty page (`No sessions yet`).
    pub empty: String,
    /// EXP-1318: the rail band title (`Active`).
    pub rail: String,
    /// EXP-1318: the trailing words.
    pub words: ChatRowWords,
    /// #FEED-263: the walls a row names by `blocked.kind` (`{device}` = the
    /// walled session's device name, else `wall_device`).
    pub walls: BTreeMap<String, String>,
    /// #FEED-263: `{device}` when the device has no name.
    #[serde(rename = "wallDevice")]
    pub wall_device: String,
}

/// `chat-list.json` `copy.words`. `deny_unknown_fields`: a word key
/// re-added to the fixture must fail here as it does on iOS/Android, which
/// assert the key set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatRowWords {
    pub stack: String,
    pub ready_to_merge: String,
    pub question: String,
    pub needs_input: String,
    /// #NEW-49: an idle root that waits (`waiting on {labels}`).
    pub waiting: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentDefaults {
    pub icon: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsListTestIds {
    pub list: String,
    pub row: String,
    pub agent_row: String,
}

/// `fixtures/chat-list.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsListSpec {
    pub copy: ChatsListCopy,
    /// An agent row without its own icon/color.
    pub agent_defaults: AgentDefaults,
    pub test_ids: ChatsListTestIds,
    /// NEW-1: the Recent band's window + fill.
    pub recent: RecentRules,
    /// S-3: a nested child shows while active within this many minutes
    /// ([`visible_child`]).
    pub recent_child_minutes: i64,
}

/// NEW-1: `chat-list.json` `recent`: every tree active within `hours`,
/// filled up to the last `max` by activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct RecentRules {
    pub hours: i64,
    pub max: usize,
}

runtime_fixture! { const SESSION_CARD_JSON = "session-card.json"; }
runtime_fixture! { const SESSION_CHAT_JSON = "session-chat.json"; }
runtime_fixture! { const CHATS_LIST_JSON = "chat-list.json"; }

/// THE session card's copy, icons, tones and test id.
pub static SESSION_CARD: LazyLock<SessionCardSpec> = LazyLock::new(|| {
    serde_json::from_str(SESSION_CARD_JSON).expect("session-card.json parses")
});
/// The chat screen's copy, title cap and test ids.
pub static SESSION_CHAT: LazyLock<ChatSpec> = LazyLock::new(|| {
    serde_json::from_str(SESSION_CHAT_JSON).expect("session-chat.json parses")
});
/// The Chats page / rail Agents copy, agent defaults and test ids.
pub static CHATS_LIST: LazyLock<ChatsListSpec> = LazyLock::new(|| {
    serde_json::from_str(CHATS_LIST_JSON).expect("chat-list.json parses")
});

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// ISO → epoch ms; `None` for absent/unparsable (TS `ms`).
fn ms(iso: Option<&str>) -> Option<i64> {
    iso.filter(|value| !value.is_empty()).and_then(parse_instant)
}

/// EXP-1323: an ISO timestamp as epoch ms through the crate's one reader
/// (the read-mark comparisons outside this module).
pub fn iso_ms(iso: &str) -> Option<i64> {
    ms(Some(iso))
}

fn ms_or_zero(iso: Option<&str>) -> i64 {
    ms(iso).unwrap_or(0)
}

/// Messages oldest first (`created_at`, then `id`). #LOGS-7: each
/// timestamp parsed once, not on every comparison (a 5,000-message chat
/// parsed ~120k of them per sort).
fn oldest_first(messages: &mut Vec<&MessageRow>) {
    let mut keyed: Vec<(i64, &MessageRow)> = messages.iter().map(|message| (ms_or_zero(message.created_at.as_deref()), *message)).collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    messages.clear();
    messages.extend(keyed.into_iter().map(|(_, message)| message));
}

/// #LOGS-11: a chat message's place in [`build_session_chat`]'s
/// conversation (oldest first): its instant, then its id.
pub fn chat_order_key(message: &MessageRow) -> (i64, &str) {
    (ms_or_zero(message.created_at.as_deref()), message.id.as_str())
}

/// THE row of an unlocked, card-less conversation message
/// ([`build_session_chat`]): a command divider (a person's), the message
/// (`xref` = its link to the session that posted it), or none for an empty
/// body. #LOGS-11: a chat's incremental append reads the same row.
pub fn plain_message_row(message: &MessageRow, xref: Option<SessionXref>) -> Option<SessionChatRow> {
    let author = match message.author_kind.as_deref() {
        Some(MESSAGE_AUTHOR_KIND_USER) => MESSAGE_AUTHOR_KIND_USER,
        Some(MESSAGE_AUTHOR_KIND_AGENT) => MESSAGE_AUTHOR_KIND_AGENT,
        _ => crate::contract::MESSAGE_AUTHOR_KIND_SYSTEM,
    };
    let body = message_row_body(message.body_text(), &message.attachment_ids);
    // #FEED-256 (transcript-grouping.json `blank`): a blank body (a lone U+200B) draws nothing.
    if crate::transcript_grouping::is_blank_text(&body) {
        return None;
    }
    let divider = (author == MESSAGE_AUTHOR_KIND_USER)
        .then(|| crate::chats::command_divider(message.body_text()))
        .flatten();
    if let Some(kind) = divider {
        return Some(SessionChatRow::Divider { id: message.id.clone(), kind, at: message.created_at.clone().unwrap_or_default() });
    }
    Some(SessionChatRow::Message {
        id: message.id.clone(),
        author: author.to_string(),
        author_id: message.author_id.clone(),
        body,
        queued: author == MESSAGE_AUTHOR_KIND_USER && message.consumed_at.as_deref().is_none_or(str::is_empty),
        author_session_id: message.author_session_id.clone(),
        xref,
        action: None,
    })
}

/// JS `String(value ?? '')`.
fn js_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => other.to_string(),
    }
}

fn card_str<'a>(card: &'a Value, key: &str) -> Option<&'a str> {
    card.get(key)?.as_str()
}

fn is_root(session: &SessionRow) -> bool {
    session.is_root()
}

fn status_is(session: &SessionRow, status: &str) -> bool {
    session.status.as_deref() == Some(status)
}

/// The work card's elapsed ladder: `37s`, `2m 04s`, `1h 03m`.
pub fn format_elapsed(duration_ms: i64) -> String {
    let total = duration_ms.max(0) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m {seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

// ---------------------------------------------------------------------------
// The session card
// ---------------------------------------------------------------------------

/// S-3 (owner 2026-10-28): the FOUR display states ×4, nothing else (no
/// running, paused, interrupted or stale in the UI). `working` = queued or
/// busy (background tasks included); `needs_you` = needs input (a card, a
/// usage wall, an unclaimed/stuck flag); `done` = ended; `idle` = the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Working,
    NeedsYou,
    Idle,
    Done,
}

impl SessionState {
    /// The fixture's wire word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::NeedsYou => "needs_you",
            Self::Idle => "idle",
            Self::Done => "done",
        }
    }

    /// The muted state word (`Working`, `Needs you`, `Idle`, `Done`).
    pub fn word(self) -> &'static str {
        SESSION_CARD.copy.states.get(self)
    }

    /// The icon concept.
    pub fn icon(self) -> &'static str {
        SESSION_CARD.icons.get(self)
    }

    /// The tone token (`muted` | `foreground` | `amber`).
    pub fn tone(self) -> &'static str {
        SESSION_CARD.tones.get(self)
    }

    /// The card's spinner (= working).
    pub fn running(self) -> bool {
        self == Self::Working
    }
}

/// S-3 (TS `sessionState`): ended → done; needs input → needs you; queued
/// or busy → working; else idle.
pub fn session_state(session: &SessionRow) -> SessionState {
    if status_is(session, SESSION_STATUS_ENDED) {
        SessionState::Done
    } else if session.needs_input {
        SessionState::NeedsYou
    } else if status_is(session, SESSION_STATUS_QUEUED) || session.busy {
        SessionState::Working
    } else {
        SessionState::Idle
    }
}

/// S-3 (TS `visibleChild`): a NESTED session (a child row, a strip chip)
/// shows while it works or needs you, or while its last activity (done:
/// `ended_at`, else `updated_at`) is within `recentChildMinutes` of `now`
/// (`None` = never).
pub fn visible_child(session: &SessionRow, now_ms: Option<i64>) -> bool {
    let state = session_state(session);
    if matches!(state, SessionState::Working | SessionState::NeedsYou) {
        return true;
    }
    let last = if state == SessionState::Done {
        ms(session.ended_at.as_deref()).or_else(|| ms(session.updated_at.as_deref()))
    } else {
        ms(session.updated_at.as_deref())
    };
    match (now_ms, last) {
        (Some(at), Some(last)) => at - last <= CHATS_LIST.recent_child_minutes * 60 * 1000,
        _ => false,
    }
}

/// S-3 (TS `visibleTree`): the ids of a tree's sessions that show nested:
/// [`visible_child`] or an ancestor of one (a working grandchild keeps its
/// idle parent).
pub fn visible_tree<'a>(tree: &[&'a SessionRow], now_ms: Option<i64>) -> HashSet<&'a str> {
    let by_id: HashMap<&str, &'a SessionRow> = tree.iter().map(|session| (session.id.as_str(), *session)).collect();
    let mut out: HashSet<&'a str> = HashSet::new();
    for session in tree.iter().copied() {
        if !visible_child(session, now_ms) {
            continue;
        }
        let mut at = Some(session);
        let mut seen: HashSet<&str> = HashSet::new();
        while let Some(current) = at {
            if !seen.insert(current.id.as_str()) {
                break;
            }
            out.insert(current.id.as_str());
            at = current.parent_id.as_deref().and_then(|parent| by_id.get(parent).copied());
        }
    }
    out
}

/// EXP-1312: a chat row's lead outside the Chats list (the rail's
/// Running rows) ×4: needs you beats working, else the bare mark
/// (`chat-list.json` `markCases`; the bare mark = [`SessionState::Idle`],
/// the fixture's `waiting`, [`chat_row_mark_word`]).
pub fn chat_row_mark_state(needs_you: bool, busy: bool) -> SessionState {
    if needs_you {
        SessionState::NeedsYou
    } else if busy {
        SessionState::Working
    } else {
        SessionState::Idle
    }
}

/// The wire word of a [`chat_row_mark_state`] (TS `chatRowMarkState`:
/// `needs_you` | `working` | `waiting`).
pub fn chat_row_mark_word(state: SessionState) -> &'static str {
    match state {
        SessionState::NeedsYou => "needs_you",
        SessionState::Working => "working",
        SessionState::Idle | SessionState::Done => "waiting",
    }
}

/// #EXP-1380: a chat row's PR lead (`chatRowLeadPr`): an open PR
/// beats a merged one; none = the bare mark.
pub fn chat_row_lead_pr<'a>(states: impl IntoIterator<Item = &'a str>) -> Option<PrLead> {
    let states: Vec<&str> = states.into_iter().collect();
    if states.contains(&"open") {
        Some(PrLead::Open)
    } else if states.contains(&"merged") {
        Some(PrLead::Merged)
    } else {
        None
    }
}

/// [`chat_row_lead_pr`]'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrLead {
    Open,
    Merged,
}

/// Sessions of one tree in creation order (ties by id).
pub fn tree_order<'a>(sessions: &[&'a SessionRow]) -> Vec<&'a SessionRow> {
    let mut ordered = sessions.to_vec();
    ordered.sort_by(|a, b| {
        ms_or_zero(a.created_at.as_deref())
            .cmp(&ms_or_zero(b.created_at.as_deref()))
            .then_with(|| a.id.cmp(&b.id))
    });
    ordered
}

/// THE session card = the Work card's header row: icon, name, the muted
/// state word, trailing elapsed, a spinner while `running`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCard {
    pub session_id: String,
    /// Icon concept.
    pub icon: String,
    pub name: String,
    pub kind_word: String,
    pub state: SessionState,
    pub tone: String,
    pub elapsed: Option<String>,
    pub running: bool,
    pub test_id: String,
    /// #EXP-1943: a call card's muted second line (its summary). Only call
    /// cards carry the key (`Some(None)` = a call card without one); read
    /// through [`SessionCard::caption`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<Option<String>>,
}

impl SessionCard {
    /// #EXP-1943: the muted second line, if any.
    pub fn caption(&self) -> Option<&str> {
        self.caption.as_ref()?.as_deref()
    }
}

/// NEW-1: the `blocked.kind` of a blocked session (`None` when it carries
/// none: a usage wall from before the kinds).
pub fn blocked_kind(session: &SessionRow) -> Option<&str> {
    session
        .blocked
        .as_ref()?
        .get("kind")?
        .as_str()
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
}

/// EXP-1374: since when the blocked session's device could continue it
/// (`blocked.resumeSince`; `None` = absent, null or empty: never back).
pub fn blocked_resume_since(session: &SessionRow) -> Option<&str> {
    session
        .blocked
        .as_ref()?
        .get("resumeSince")?
        .as_str()
        .filter(|since| !since.is_empty())
}

/// #EXP-1703 (TS `sessionOffline`): on a person because its device stayed
/// away (#EXP-1675): not ended, needs you, its flag is `device_offline` and
/// its device never came back (no `resumeSince`).
pub fn session_offline(session: &SessionRow) -> bool {
    !session.is_ended()
        && session.needs_input
        && blocked_kind(session) == Some("device_offline")
        && blocked_resume_since(session).is_none()
}

/// #FEED-263 (TS `sessionWall`, chat-list.json `copy.walls`): the WALL a
/// live session sits behind that no answer in the chat can lift: its
/// `needs_input` is set and its `blocked.kind` is a key of `copy.walls`
/// (`device_offline` only while its device stays away). `None` otherwise.
pub fn session_wall(session: &SessionRow) -> Option<&str> {
    if session.is_ended() || !session.needs_input {
        return None;
    }
    let kind = blocked_kind(session)?;
    if !CHATS_LIST.copy.walls.contains_key(kind) {
        return None;
    }
    if kind == "device_offline" && blocked_resume_since(session).is_some() {
        return None;
    }
    Some(kind)
}

/// #FEED-263 (TS `sessionAsks`): a live session ASKS a person (needs input
/// ×4): `needs_input` set and no wall ([`session_wall`]).
pub fn session_asks(session: &SessionRow) -> bool {
    !session.is_ended() && session.needs_input && session_wall(session).is_none()
}

/// NEW-1: whether a blocked session sits behind a USAGE wall (`rate_limit`,
/// or no kind at all) — the only block another account can lift (the
/// Switch account control shows for it alone).
pub fn is_usage_wall(session: &SessionRow) -> bool {
    session.blocked.is_some() && blocked_kind(session).is_none_or(|kind| kind == "rate_limit")
}

/// NEW-1 (TS `sessionKindWord`): the card's state word; a session that
/// needs you because of a flag names WHY (`copy.blockedKinds[blocked.kind]`).
pub fn session_kind_word(session: &SessionRow, state: SessionState) -> String {
    if state == SessionState::NeedsYou {
        // #EXP-1703: `device_offline` names it only while the device is away.
        if blocked_kind(session) == Some("device_offline") && blocked_resume_since(session).is_some() {
            return state.word().to_string();
        }
        if let Some(word) = blocked_kind(session).and_then(|kind| SESSION_CARD.copy.blocked_kinds.get(kind)) {
            return word.clone();
        }
    }
    state.word().to_string()
}

/// NEW-1 (web `blockedBadgeLabel`): a WATCHDOG flag (`device_offline`,
/// `unclaimed`, `stuck`) names itself with the card's word and has no reset
/// to count down to; `None` for a usage wall (or an unknown kind), which
/// keeps its own label + countdown.
pub fn watchdog_blocked_word(session: &SessionRow) -> Option<String> {
    let kind = blocked_kind(session).filter(|kind| *kind != "rate_limit")?;
    SESSION_CARD.copy.blocked_kinds.get(kind).cloned()
}

/// #NEW-49 (TS `sessionWaiting`, session-card.json `waitingCases`): what an
/// IDLE session waits on, as one label list: its live children's names
/// (`children` = `(id, name)` in tree order), then its watches' labels (a
/// watched session that is also a listed child once), each trimmed label
/// once, the first `waitingMax` shown and ` +N` for the rest. `None` =
/// nothing.
pub fn session_waiting<'a>(
    watching: &[crate::rows::SessionWatch],
    children: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let children: Vec<(&str, &str)> = children.into_iter().collect();
    let child_ids: HashSet<&str> = children.iter().map(|(id, _)| *id).collect();
    let mut labels: Vec<&str> = children.iter().map(|(_, name)| *name).collect();
    for watch in watching {
        let child = watch.kind == "session"
            && watch.subject_id.as_deref().is_some_and(|subject| !subject.is_empty() && child_ids.contains(subject));
        if !child {
            labels.push(&watch.label);
        }
    }
    let mut unique: Vec<&str> = Vec::new();
    for label in labels {
        let trimmed = label.trim();
        if !trimmed.is_empty() && !unique.contains(&trimmed) {
            unique.push(trimmed);
        }
    }
    if unique.is_empty() {
        return None;
    }
    let max = SESSION_CARD.waiting_max;
    let shown = unique.len().min(max);
    let mut text = unique[..shown].join(", ");
    let more = unique.len() - shown;
    if more > 0 {
        text.push_str(&SESSION_CARD.copy.waiting_more.replace("{count}", &more.to_string()));
    }
    Some(text)
}

/// #NEW-49: [`session_waiting`] of `session` inside its synced tree: its
/// non-ended CHILD sessions in tree order, each named by its card title
/// (`title` = the caller's [`session_title`] lookup), then its watches.
pub fn session_waiting_in<'a>(
    session: &SessionRow,
    sessions: impl IntoIterator<Item = &'a SessionRow>,
    title: impl Fn(&SessionRow) -> String,
) -> Option<String> {
    let children: Vec<&SessionRow> = sessions
        .into_iter()
        .filter(|child| child.parent_id.as_deref() == Some(session.id.as_str()) && !child.is_ended())
        .collect();
    let children = tree_order(&children);
    let named: Vec<(String, String)> = children.iter().map(|child| (child.id.clone(), title(child))).collect();
    session_waiting(&session.watching, named.iter().map(|(id, name)| (id.as_str(), name.as_str())))
}

/// The card for `session`; `title` = its [`session_title`] (EXP-1341,
/// `fixtures/session-title.json`; never `Session N`).
pub fn session_card(session: &SessionRow, title: &str, now_ms: i64) -> SessionCard {
    session_card_waiting(session, title, now_ms, None)
}

/// [`session_card`] with #NEW-49's `waiting` ([`session_waiting`]): an idle
/// card's kind word reads `Waiting on …`.
pub fn session_card_waiting(session: &SessionRow, title: &str, now_ms: i64, waiting: Option<&str>) -> SessionCard {
    let state = session_state(session);
    let start = ms(session.started_at.as_deref());
    // S-3: elapsed for working (not queued; to now) and done (to endedAt,
    // else updatedAt) only.
    let end = match state {
        SessionState::Done => ms(session.ended_at.as_deref()).or_else(|| ms(session.updated_at.as_deref())),
        SessionState::Working if !status_is(session, SESSION_STATUS_QUEUED) => Some(now_ms),
        _ => None,
    };
    let elapsed = match (start, end) {
        (Some(start), Some(end)) => Some(format_elapsed(end - start)),
        _ => None,
    };
    let name = title.to_string();
    SessionCard {
        session_id: session.id.clone(),
        icon: state.icon().to_string(),
        name,
        kind_word: match waiting.filter(|waiting| state == SessionState::Idle && !waiting.is_empty()) {
            Some(waiting) => SESSION_CARD.copy.waiting.replacen("{labels}", waiting, 1),
            None => session_kind_word(session, state),
        },
        state,
        tone: state.tone().to_string(),
        elapsed,
        running: state.running(),
        test_id: SESSION_CARD.test_ids.card.clone(),
        caption: None,
    }
}

// ---------------------------------------------------------------------------
// #EXP-1943 (session-card.json `call`): a call in the chat
// ---------------------------------------------------------------------------

/// A call session (a non-null `voice_call`).
pub fn is_call_session(session: &SessionRow) -> bool {
    session.voice_call.is_some()
}

/// The call is running: not ended, its segment open.
pub fn call_running(session: &SessionRow) -> bool {
    !status_is(session, SESSION_STATUS_ENDED)
        && session.voice_call.as_ref().is_some_and(|call| call.ended_at.is_none())
}

/// The call's length so far: the ended segments + the running one.
pub fn call_total_ms(session: &SessionRow, now_ms: i64) -> i64 {
    let Some(call) = session.voice_call.as_ref() else {
        return 0;
    };
    let ended = call.duration_ms as i64;
    if !call_running(session) {
        return ended;
    }
    ended + ms(Some(call.segment_started_at.as_str())).map_or(0, |since| (now_ms - since).max(0))
}

/// The live timer: `02:14`, `1:02:14` past an hour.
pub fn call_clock(duration_ms: i64) -> String {
    let total = duration_ms.max(0) / 1000;
    let (hours, minutes, seconds) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// An ended call's length: `42 sec`, `4 min`, `1 h 5 min`.
pub fn call_length(duration_ms: i64) -> String {
    let copy = &SESSION_CARD.call;
    let safe = duration_ms.max(0);
    if safe < 60_000 {
        return copy.seconds.replacen("{count}", &(safe / 1000).to_string(), 1);
    }
    // JS Math.round on a positive value.
    let minutes = ((safe + 30_000) / 60_000).max(1);
    if minutes < 60 {
        return copy.minutes.replacen("{count}", &minutes.to_string(), 1);
    }
    copy.hours
        .replacen("{hours}", &(minutes / 60).to_string(), 1)
        .replacen("{minutes}", &(minutes % 60).to_string(), 1)
}

/// THE session card of a call session (`callCases`); `summary` = the
/// newest summary of that call.
pub fn call_card(session: &SessionRow, summary: Option<&str>, now_ms: i64) -> SessionCard {
    let copy = &SESSION_CARD.call;
    let running = call_running(session);
    let total = call_total_ms(session, now_ms);
    let caption = summary
        .map(str::trim)
        .filter(|summary| !running && !summary.is_empty())
        .map(str::to_string);
    SessionCard {
        session_id: session.id.clone(),
        icon: copy.icon.clone(),
        name: if running {
            copy.running.replacen("{timer}", &call_clock(total), 1)
        } else {
            copy.ended.replacen("{duration}", &call_length(total), 1)
        },
        kind_word: String::new(),
        state: if running { SessionState::Working } else { SessionState::Done },
        tone: copy.tone.clone(),
        elapsed: None,
        running: false,
        test_id: SESSION_CARD.test_ids.card.clone(),
        caption: Some(caption),
    }
}

/// Which of `call.prompts` (the server's lines in a call session) a body
/// is: ONE `{placeholder}` each, matched by the text around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallPrompt {
    Request,
    Resume,
    Ended,
}

pub fn call_prompt(body: &str) -> Option<CallPrompt> {
    let text = body.trim();
    let prompts = &SESSION_CARD.call.prompts;
    for (key, template) in [
        (CallPrompt::Request, &prompts.request),
        (CallPrompt::Resume, &prompts.resume),
        (CallPrompt::Ended, &prompts.ended),
    ] {
        let Some(open) = template.find('{') else { continue };
        let Some(close) = template[open..].find('}').map(|at| open + at) else { continue };
        let (before, after) = (&template[..open], &template[close + 1..]);
        if text.len() > before.len() + after.len() && text.starts_with(before) && text.ends_with(after) {
            return Some(key);
        }
    }
    None
}

/// The live feed (`feedCases`): the call session whose REPORT this device
/// input relays (`Report from <name> (session <id>): …`), else `None`;
/// `call_ids` = the tree's call sessions.
pub fn feed_call_session<'a, S: AsRef<str>>(text: &str, call_ids: impl IntoIterator<Item = &'a S>) -> Option<String>
where
    S: 'a,
{
    let input = crate::transcript_grouping::cross_session_input(text)?;
    if input.kind != crate::transcript_grouping::CrossSessionKind::Report {
        return None;
    }
    call_ids.into_iter().any(|id| id.as_ref() == input.session_id).then_some(input.session_id)
}

/// THE call view (`callViewCases`): the call session's own screen.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallView {
    pub session_id: String,
    pub title: String,
    pub subtitle: String,
    pub running: bool,
    /// The newest summary, `None` = none yet (no band).
    pub summary: Option<String>,
    pub summary_label: String,
    /// The spoken turns: `message` and `locked` rows.
    pub rows: Vec<SessionChatRow>,
}

/// The call view of `session`: `messages` = its own stored messages (others
/// are ignored), `agent_name` = the chat's agent, the viewer's local day by
/// `utc_offset_minutes`.
pub fn call_view(
    session: &SessionRow,
    messages: &[&MessageRow],
    agent_name: &str,
    now_ms: i64,
    utc_offset_minutes: i32,
) -> CallView {
    const DAY: i64 = 86_400_000;
    let copy = &SESSION_CARD.call;
    let running = call_running(session);
    let total = call_total_ms(session, now_ms);
    let call = session.voice_call.as_ref();
    let shift = i64::from(utc_offset_minutes) * 60_000;
    let started = ms(call.map(|call| call.started_at.as_str()).or(session.created_at.as_deref())).unwrap_or(0);
    let hhmm = |at: i64| {
        let minutes = (at + shift).rem_euclid(DAY) / 60_000;
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    };
    let day = if (started + shift).div_euclid(DAY) >= (now_ms + shift).div_euclid(DAY) {
        copy.today.clone()
    } else {
        crate::chats::chat_time_label_ms(started, now_ms, utc_offset_minutes)
    };
    let ended_at = call.and_then(|call| call.ended_at.as_deref()).filter(|_| !running);
    let when = match ended_at {
        Some(end) => copy
            .when
            .replacen("{day}", &day, 1)
            .replacen("{start}", &hhmm(started), 1)
            .replacen("{end}", &hhmm(ms(Some(end)).unwrap_or(0)), 1),
        None => copy.when_running.replacen("{day}", &day, 1).replacen("{start}", &hhmm(started), 1),
    };
    let mut own: Vec<&MessageRow> =
        messages.iter().copied().filter(|message| message.session_id == session.id).collect();
    oldest_first(&mut own);
    let mut rows: Vec<SessionChatRow> = Vec::new();
    let mut summary: Option<String> = None;
    let mut after_ended = false;
    for message in own {
        if message.card.is_some() {
            continue;
        }
        if message.author_session_id.as_deref().is_some_and(|id| !id.is_empty() && id != session.id) {
            continue;
        }
        let author = match message.author_kind.as_deref() {
            Some(MESSAGE_AUTHOR_KIND_USER) => MESSAGE_AUTHOR_KIND_USER,
            Some(MESSAGE_AUTHOR_KIND_AGENT) => MESSAGE_AUTHOR_KIND_AGENT,
            _ => continue,
        };
        let locked = message.locked();
        if author == MESSAGE_AUTHOR_KIND_USER && locked.is_none() {
            if let Some(prompt) = call_prompt(message.body_text()) {
                after_ended = prompt == CallPrompt::Ended;
                continue;
            }
        }
        if author == MESSAGE_AUTHOR_KIND_AGENT && after_ended {
            after_ended = false;
            if locked.is_none() && !crate::transcript_grouping::is_blank_text(message.body_text()) {
                summary = Some(message.body_text().trim().to_string());
            }
            continue;
        }
        if let Some(reason) = locked {
            rows.push(SessionChatRow::Locked { id: message.id.clone(), reason, author: author.to_string() });
            continue;
        }
        let body = message_row_body(message.body_text(), &message.attachment_ids);
        if crate::transcript_grouping::is_blank_text(&body) {
            continue;
        }
        rows.push(SessionChatRow::Message {
            id: message.id.clone(),
            author: author.to_string(),
            author_id: message.author_id.clone(),
            body,
            queued: false,
            author_session_id: message.author_session_id.clone(),
            xref: None,
            action: None,
        });
    }
    CallView {
        session_id: session.id.clone(),
        title: if running {
            copy.view_running.replacen("{timer}", &call_clock(total), 1)
        } else {
            copy.view_title.replacen("{duration}", &call_length(total), 1)
        },
        subtitle: copy.subtitle.replacen("{when}", &when, 1).replacen("{agent}", agent_name, 1),
        running,
        summary,
        summary_label: copy.summary.clone(),
        rows,
    }
}

/// EXP-1374: the Dock card of a background session, (#EXP-1405) of a
/// queued one waiting for its device and (#EXP-1703) of one whose device
/// stayed away (a dock.json `banner` source without its `kind`; TS
/// `SessionBanner`). S-3: a plain interruption has no card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionBanner {
    pub id: SessionBannerId,
    /// Icon concept.
    pub icon: String,
    pub label: String,
    pub text: String,
    /// `muted`, or `warning` for `offline` (#EXP-1703).
    pub tone: String,
    /// #EXP-1703: `Move` for `offline` (opens the device-move picker), else
    /// `None`.
    pub action: Option<String>,
}

/// [`SessionBanner::id`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionBannerId {
    Background,
    Queued,
    /// #EXP-1703: its device stayed away ([`session_offline`]).
    Offline,
}

/// EXP-1374 / S-3 (TS `sessionBanner` without a device name): see
/// [`session_banner_on`].
pub fn session_banner(session: &SessionRow) -> Option<SessionBanner> {
    session_banner_on(session, None)
}

/// EXP-1374 / S-3 (TS `sessionBanner`): first (#EXP-1703) a session whose
/// device stayed away → `offline` (tone `warning`, action `Move`, `{device}`
/// = `device_name`, unknown or empty = `bannerDevice`); then `None` once
/// ended or needing you; queued → `queued`; busy on background tasks →
/// `background`; else `None`.
pub fn session_banner_on(session: &SessionRow, device_name: Option<&str>) -> Option<SessionBanner> {
    if session_offline(session) {
        let id = SessionBannerId::Offline;
        let device = device_name.filter(|name| !name.is_empty()).unwrap_or(SESSION_CARD.banner_device.as_str());
        return Some(SessionBanner {
            id,
            icon: SESSION_CARD.banner_icons.get(id).to_string(),
            label: SESSION_CARD.banner_labels.get(id).to_string(),
            text: SESSION_CARD.banner.get(id).replace("{device}", device),
            tone: "warning".to_string(),
            action: Some(SESSION_CARD.banner_actions.offline.clone()),
        });
    }
    if session.is_ended() || session.needs_input {
        return None;
    }
    let id = if status_is(session, SESSION_STATUS_QUEUED) {
        SessionBannerId::Queued
    } else if session.busy && session.background {
        SessionBannerId::Background
    } else {
        return None;
    };
    Some(SessionBanner {
        id,
        icon: SESSION_CARD.banner_icons.get(id).to_string(),
        label: SESSION_CARD.banner_labels.get(id).to_string(),
        text: SESSION_CARD.banner.get(id).to_string(),
        tone: "muted".to_string(),
        action: None,
    })
}

// ---------------------------------------------------------------------------
// The tree issue
// ---------------------------------------------------------------------------

/// An issue as the tree views need it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TreeIssue {
    pub id: String,
    pub identifier: String,
    pub title: String,
    /// EXP-1334: the issue's parent (`issue_relations` kind parent; absent =
    /// None): a linked sub-issue folds under its nearest LINKED ancestor.
    #[serde(default, rename = "parentId")]
    pub parent_id: Option<String>,
}

impl TreeIssue {
    pub fn from_issue(issue: &Issue) -> Self {
        Self {
            id: issue.id.clone(),
            identifier: issue.identifier.clone(),
            title: issue.title.clone(),
            parent_id: None,
        }
    }

    /// [`Self::from_issue`] with its parent (`issue_relations` kind parent).
    pub fn with_parent(mut self, parent_id: Option<String>) -> Self {
        self.parent_id = parent_id;
        self
    }
}

/// NEW-1: a chat's issues = the UNION over its tree's rows: the sessions
/// in tree order (the root first, then creation order, [`tree_order`]), each
/// one's rows by sort order then issue id, every issue once; unsynced issues
/// drop out.
pub fn tree_issues(
    tree: &[&SessionRow],
    session_issues: &[&SessionIssueRow],
    issues: &[TreeIssue],
) -> Vec<TreeIssue> {
    let by_id: HashMap<&str, &TreeIssue> = issues.iter().map(|issue| (issue.id.as_str(), issue)).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    for session in tree {
        let mut links: Vec<&SessionIssueRow> = session_issues
            .iter()
            .copied()
            .filter(|link| link.session_id == session.id)
            .collect();
        links.sort_by(|a, b| {
            a.sort_order
                .unwrap_or(0.0)
                .partial_cmp(&b.sort_order.unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.issue_id.cmp(&b.issue_id))
        });
        for link in links {
            let Some(issue) = by_id.get(link.issue_id.as_str()) else {
                continue;
            };
            if seen.insert(issue.id.as_str()) {
                out.push((*issue).clone());
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The chat screen
// ---------------------------------------------------------------------------

/// One tab of the chat header strip.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum ChatTab {
    /// The `+` (link / file an issue), LEFT of Conversation (EXP-1334).
    Add,
    Conversation,
    /// EXP-1334: a TOP-LEVEL linked issue; its linked sub-issues fold into
    /// `nested` (the chip's dropdown).
    Issue {
        issue_id: String,
        identifier: String,
        nested: Vec<ChatTabNestedIssue>,
    },
    /// EXP-1334: one of the dispatcher's DIRECT children; every deeper
    /// session folds into `nested`.
    Session {
        session_id: String,
        name: String,
        mark_state: SessionTabMarkState,
        nested: Vec<ChatTabNestedSession>,
    },
}

/// EXP-1334: one row of a folded issue chip's subtree; `depth` is relative
/// to the chip (its children = 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatTabNestedIssue {
    pub issue_id: String,
    pub identifier: String,
    pub depth: usize,
}

/// EXP-1334: one row of a folded session chip's subtree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatTabNestedSession {
    pub session_id: String,
    pub name: String,
    pub mark_state: SessionTabMarkState,
    pub depth: usize,
}

/// EXP-1316 / S-3: a session chip's lead ×4 = THAT session's display
/// state ([`session_state`]).
pub type SessionTabMarkState = SessionState;

pub fn session_tab_mark_state(session: &SessionRow) -> SessionTabMarkState {
    session_state(session)
}

/// EXP-1322: one option of a chat question card. The synced card carries
/// `options` as bare labels with the parallel `optionDescriptions` sidecar
/// (null / "" = none; the key omitted when no option has one); they zip here
/// ([`question_options`]). The answer IS the label; the description renders
/// under it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    pub description: Option<String>,
    /// EXP-1280: the option's picture (plan-card.json `pictureFor`);
    /// `None` = a text option.
    pub attachment_id: Option<String>,
}

/// EXP-1280: one choice question of a plan card in the row form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanQuestion {
    pub id: String,
    pub prompt: String,
    pub multi: bool,
    /// Free text allowed (default true).
    pub custom: bool,
    pub options: Vec<QuestionOption>,
}

/// #EXP-2293: one page of a plan in the row form (the TS `ChatPlanPage`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatPlanPage {
    pub title: Option<String>,
    pub text: Option<String>,
    /// The page's pictures (their labels resolved; unresolved = `None`).
    pub pictures: Vec<ChatPlanPicture>,
    /// #EXP-2374: the page's own genUI view, else `None`.
    pub surface: Option<CardSurface>,
    /// The id of the page's question (in the row's `questions`), else `None`.
    pub question_id: Option<String>,
}

impl ChatPlanPage {
    /// A text page (specimens, tests).
    pub fn text(title: Option<&str>, text: &str) -> Self {
        ChatPlanPage {
            title: title.map(str::to_string),
            text: Some(text.to_string()).filter(|text| !text.trim().is_empty()),
            pictures: Vec::new(),
            surface: None,
            question_id: None,
        }
    }

    /// A page holding only the question `id` (specimens, tests).
    pub fn question(id: &str) -> Self {
        ChatPlanPage { title: None, text: None, pictures: Vec::new(), surface: None, question_id: Some(id.to_string()) }
    }
}

/// One picture of a [`ChatPlanPage`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatPlanPicture {
    pub label: String,
    pub attachment_id: Option<String>,
}

/// EXP-1280: a card's inline Exponential UI surface (`root` = a core
/// NestedNode, `data` = its initial data model).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardSurface {
    /// Round 9 §13: `"1.0"`; anything else is refused ([`CardSurface::readable`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub root: Value,
    pub data: Option<Value>,
    /// #EXP-2331 (plan-card.json `designSystem`): the card's pinned design
    /// system version this surface paints with (the row builder copies the
    /// card's pin onto each of its surfaces; kept through a `to_value`).
    #[serde(rename = "designSystem", skip_serializing_if = "Option::is_none")]
    pub design_system: Option<crate::plan_card::CardDesignSystem>,
}

impl CardSurface {
    /// plan-card.json `surfaceReadableCases`: only A2UI `"1.0"` paints; any
    /// other card shows THE inline marker (chat-express.json
    /// `copy.blockFailed`) in the surface's place.
    pub fn readable(&self) -> bool {
        self.version.as_deref() == Some("1.0")
    }
}

/// A card's surface (tolerant read): an object with a `root` object, else
/// `None`; `data` only when it is an object.
pub fn card_surface(raw: Option<&Value>) -> Option<CardSurface> {
    let surface = raw?.as_object()?;
    let root = surface.get("root").filter(|root| root.is_object())?;
    Some(CardSurface {
        version: surface.get("version").and_then(Value::as_str).map(str::to_string),
        root: root.clone(),
        data: surface.get("data").filter(|data| data.is_object()).cloned(),
        design_system: crate::plan_card::card_design_system(raw?),
    })
}

/// #EXP-2331: a card's surface with the card's pin on it.
fn pinned_surface(raw: Option<&Value>, card: &Value) -> Option<CardSurface> {
    card_surface(raw).map(|surface| CardSurface { design_system: crate::plan_card::card_design_system(card), ..surface })
}

/// EXP-1280: a plan card's questions in the row form: `plan_questions` of
/// plan_card.rs (its pages' questions in page order, #EXP-2296), each
/// option's `picture` label resolved through the card's `pictures`.
fn plan_questions(card: &Value) -> Vec<PlanQuestion> {
    let pictures = card.get("pictures");
    crate::plan_card::plan_questions(&plan_kind(card))
        .into_iter()
        .map(|question| PlanQuestion {
            id: question.id,
            prompt: question.prompt,
            multi: question.multi,
            custom: question.custom,
            options: question
                .options
                .into_iter()
                .map(|option| QuestionOption {
                    attachment_id: crate::plan_card::picture_for(pictures, option.picture.as_deref()),
                    label: option.label,
                    description: option.description,
                })
                .collect(),
        })
        .collect()
}

/// The card read as a plan (`{ ...card, kind: "plan" }`).
fn plan_kind(card: &Value) -> Value {
    let mut card = card.clone();
    if let Some(object) = card.as_object_mut() {
        object.insert("kind".into(), Value::String(MESSAGE_CARD_KIND_PLAN.into()));
    }
    card
}

/// #EXP-2294 + #EXP-2374: the row's pages = `plan_pages(card)`, its
/// pictures resolved (#EXP-2296: always set; a sealed card from before
/// pages splits there, the one fallback, so no client splits `plan`).
fn plan_row_pages(card: &Value) -> Vec<ChatPlanPage> {
    let pictures = card.get("pictures");
    crate::plan_card::plan_pages(&plan_kind(card))
        .into_iter()
        .map(|page| ChatPlanPage {
            pictures: page
                .pictures
                .iter()
                .map(|label| ChatPlanPicture { label: label.clone(), attachment_id: crate::plan_card::picture_for(pictures, Some(label)) })
                .collect(),
            surface: pinned_surface(page.surface.as_ref(), card),
            question_id: page.question.map(|question| question.id),
            title: page.title,
            text: page.text,
        })
        .collect()
}

/// A plan card's `answers` (question id → labels, strings only); `None`
/// when not an object.
fn plan_answers(raw: Option<&Value>) -> Option<BTreeMap<String, Vec<String>>> {
    let answers = raw?.as_object()?;
    Some(
        answers
            .iter()
            .filter_map(|(id, labels)| Some((id.clone(), string_list(Some(labels))?)))
            .collect(),
    )
}

fn string_list(raw: Option<&Value>) -> Option<Vec<String>> {
    Some(raw?.as_array()?.iter().filter_map(|item| item.as_str().map(str::to_string)).collect())
}

/// The card's `options` zipped with its `optionDescriptions` sidecar by
/// index, BEFORE dropping non-string options (a description is the sidecar
/// slot when it is a non-empty string). No array = no options.
fn question_options(card: &Value) -> Vec<QuestionOption> {
    let Some(Value::Array(options)) = card.get("options") else {
        return Vec::new();
    };
    let descriptions = card.get("optionDescriptions").and_then(Value::as_array);
    let picture_labels = card.get("optionPictures").and_then(Value::as_array);
    let pictures = card.get("pictures");
    options
        .iter()
        .enumerate()
        .filter_map(|(index, option)| {
            let label = option.as_str()?;
            Some(QuestionOption {
                label: label.to_string(),
                description: descriptions
                    .and_then(|list| list.get(index))
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                    .map(str::to_string),
                attachment_id: crate::plan_card::picture_for(
                    pictures,
                    picture_labels.and_then(|list| list.get(index)).and_then(Value::as_str),
                ),
            })
        })
        .collect()
}

/// Chat 58cb32df (chats.json SURFACE CARD): a `surface` message as its
/// Conversation row (the chat's, and the session view's): the title
/// trimmed (`None` when blank); no parseable surface = no row.
pub fn surface_card_row(message: &MessageRow) -> Option<SessionChatRow> {
    let card = message.card.as_ref()?;
    if card_str(card, "kind") != Some(MESSAGE_CARD_KIND_SURFACE) {
        return None;
    }
    let surface = card_surface(card.get("surface"))?;
    Some(SessionChatRow::Surface {
        id: message.id.clone(),
        session_id: message.session_id.clone(),
        title: card_str(card, "title")
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_string),
        surface,
    })
}

/// EXP-1280: a `question` / `plan` message as its Conversation row (the
/// chat's, and the session view's tool-posted card); any other message =
/// `None`.
pub fn ask_card_row(message: &MessageRow) -> Option<SessionChatRow> {
    let card = message.card.as_ref()?;
    Some(match card_str(card, "kind") {
        Some(MESSAGE_CARD_KIND_QUESTION) => SessionChatRow::Question {
            id: message.id.clone(),
            session_id: message.session_id.clone(),
            question: js_string(card.get("question")),
            options: question_options(card),
            custom: card.get("custom").and_then(Value::as_bool) != Some(false),
            multi: card.get("multi").and_then(Value::as_bool) == Some(true),
            surface: pinned_surface(card.get("surface"), card),
            answer: card_str(card, "answer").map(str::to_string),
            answers: string_list(card.get("answers")),
            surface_data: card.get("surfaceData").filter(|data| data.is_object()).cloned(),
            answered: message.answered_at.is_some(),
            dismissed: (card.get("dismissed").and_then(Value::as_bool) == Some(true)).then_some(true),
            elicitation: crate::elicitation_card::elicitation_sidecar(card.get("elicitation")),
            withdrawn: withdrawn_flag(card),
            withdrawn_reason: withdrawn_reason(card),
        },
        Some(MESSAGE_CARD_KIND_PLAN) => SessionChatRow::Plan {
            id: message.id.clone(),
            session_id: message.session_id.clone(),
            // #EXP-2296: the pages as one markdown (previews, a fresh approval).
            plan: crate::plan_card::plan_markdown(&plan_kind(card)),
            questions: plan_questions(card),
            pages: plan_row_pages(card),
            surface: pinned_surface(card.get("surface"), card),
            decision: card_str(card, "decision").map(str::to_string),
            fresh: card.get("fresh").and_then(Value::as_bool) == Some(true),
            answers: plan_answers(card.get("answers")),
            feedback: card_str(card, "feedback").filter(|text| !text.is_empty()).map(str::to_string),
            surface_data: card.get("surfaceData").filter(|data| data.is_object()).cloned(),
            withdrawn: withdrawn_flag(card),
            withdrawn_reason: withdrawn_reason(card),
            title: card_str(card, "title").map(str::trim).filter(|title| !title.is_empty()).map(str::to_string),
        },
        _ => return None,
    })
}

/// #FEED-344 (waiting-cards.json WITHDRAW): a withdrawn card's flag and
/// reason, present only when set (the TS row's `withdrawn` /
/// `withdrawnReason`).
fn withdrawn_flag(card: &Value) -> Option<bool> {
    (card.get("withdrawn").and_then(Value::as_bool) == Some(true)).then_some(true)
}

fn withdrawn_reason(card: &Value) -> Option<String> {
    withdrawn_flag(card)?;
    card_str(card, "withdrawnReason").filter(|reason| !reason.is_empty()).map(str::to_string)
}

/// EXP-1280: a TOOL-posted card (`exponential_plan_propose` /
/// `exponential_sessions_ask`): no engine ask (`questionId`) behind it, so
/// it answers only through `sessions.answer`.
pub fn is_tool_card(message: &MessageRow) -> bool {
    message.card.as_ref().is_some_and(|card| {
        matches!(card_str(card, "kind"), Some(MESSAGE_CARD_KIND_QUESTION) | Some(MESSAGE_CARD_KIND_PLAN))
            && card_str(card, "questionId").is_none()
    })
}

/// S-3 inter-session links: a compact header naming ANOTHER session (the
/// lead `copy.xref[kind]`, the agent's mark, the session's name, `›`); a
/// click opens that session and pushes the current one on the back stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionXref {
    /// `message` | `report` | `started` | `reported` (`copy.xref` keys).
    pub kind: String,
    pub session_id: String,
    /// That session's card name.
    pub name: String,
    /// The agent whose tree the session belongs to (its mark), else `None`.
    pub agent_id: Option<String>,
}

/// #EXP-2067: the event a pressed surface fired (an action row's `name`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionChatAction {
    pub name: String,
}

/// #EXP-2067 (chat-express.json ACTIONS, the TS `case 'action'`): an
/// `action` message as its Conversation row: the author's message, its
/// body kept (blank = none: the renderer draws THE inline marker); a card
/// without a name = no row.
pub fn action_row(message: &MessageRow) -> Option<SessionChatRow> {
    let card = message.card.as_ref()?;
    if card_str(card, "kind") != Some(MESSAGE_CARD_KIND_ACTION) {
        return None;
    }
    let name = card_str(card, "name")?;
    let author = match message.author_kind.as_deref() {
        Some(MESSAGE_AUTHOR_KIND_USER) => MESSAGE_AUTHOR_KIND_USER,
        Some(MESSAGE_AUTHOR_KIND_AGENT) => MESSAGE_AUTHOR_KIND_AGENT,
        _ => crate::contract::MESSAGE_AUTHOR_KIND_SYSTEM,
    };
    let body = message.body_text();
    Some(SessionChatRow::Message {
        id: message.id.clone(),
        author: author.to_string(),
        author_id: message.author_id.clone(),
        body: if crate::transcript_grouping::is_blank_text(body) { String::new() } else { body.to_string() },
        queued: author == MESSAGE_AUTHOR_KIND_USER && message.consumed_at.as_deref().is_none_or(str::is_empty),
        author_session_id: message.author_session_id.clone(),
        xref: None,
        action: Some(SessionChatAction { name: name.to_string() }),
    })
}

/// One row of the chat's Conversation (the TS `ChatRow`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum SessionChatRow {
    /// A card-less message: `author` = `user` | `agent` | `system`; a
    /// person's row is `queued` until the device consumed it.
    Message {
        id: String,
        author: String,
        author_id: Option<String>,
        body: String,
        queued: bool,
        /// EXP-1323: the session that posted it (a child asking its parent).
        author_session_id: Option<String>,
        /// S-3: posted by ANOTHER (synced) session = its `message` link.
        xref: Option<SessionXref>,
        /// #EXP-2067 (chat-express.json ACTIONS): a press on a genUI
        /// surface (an `action` card): the body when it has one, else THE
        /// inline marker (`chat_express::action_marker`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<SessionChatAction>,
    },
    /// A session's card (`id` = the message id of the `session` /
    /// `thread_started` card that announced it; EXP-1334: the dispatcher
    /// has no leading card of its own); opens that session.
    Session { id: String, card: SessionCard },
    /// EXP-1323: a child's end report (`Report from <name>` + the summary);
    /// opens `session_id`.
    Report {
        id: String,
        session_id: String,
        text: String,
        summary: String,
        /// S-3: the row renders AS this header (`Report from <chip> ›`).
        xref: SessionXref,
    },
    /// EXP-1323: ONE suggestions card (`sessions_suggest`); `session_id` =
    /// the posting session (Do it here messages it).
    Suggestions {
        id: String,
        session_id: String,
        header: String,
        start_all: bool,
        items: Vec<SuggestionRow>,
    },
    Question {
        id: String,
        /// EXP-1334: the session whose card it is (the root, or a child
        /// whose own question surfaces in the Conversation).
        session_id: String,
        question: String,
        options: Vec<QuestionOption>,
        /// EXP-1316: a free-text answer is offered (EXP-1280: unless the
        /// card says `custom: false`).
        custom: bool,
        /// EXP-1280: several picks allowed.
        multi: bool,
        /// EXP-1280: the inline Exponential UI surface, if any.
        surface: Option<CardSurface>,
        answer: Option<String>,
        /// EXP-1280: the picked labels (`None` on a legacy card = `answer` alone).
        answers: Option<Vec<String>>,
        /// EXP-1280: the surface's data model as the person answered it.
        surface_data: Option<Value>,
        answered: bool,
        /// #EXP-1561 (waiting-cards.json): a person dismissed it; present
        /// only when true.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dismissed: Option<bool>,
        /// #NEW-146 (elicitation-card.json): a third-party MCP server's
        /// elicitation; present only on such a card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elicitation: Option<crate::elicitation_card::ElicitationSidecar>,
        /// #FEED-344 (waiting-cards.json WITHDRAW): its session withdrew it
        /// (+ the reason); present only when set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        withdrawn: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        withdrawn_reason: Option<String>,
    },
    Plan {
        id: String,
        session_id: String,
        /// #EXP-2296: `plan_markdown(card)` (previews, a fresh approval);
        /// never split: `pages` are the pages.
        plan: String,
        /// EXP-1280: the choice questions (`plan_questions`, page order),
        /// the inline surface.
        questions: Vec<PlanQuestion>,
        /// #EXP-2294/#EXP-2293: the card's pages (`plan_pages`), their
        /// pictures resolved; #EXP-2296: always set.
        pages: Vec<ChatPlanPage>,
        surface: Option<CardSurface>,
        decision: Option<String>,
        /// An approval that started in a fresh context (ask-dock.json).
        fresh: bool,
        /// EXP-1280: the picked labels per question, the note.
        answers: Option<BTreeMap<String, Vec<String>>>,
        feedback: Option<String>,
        /// The surface's data model as the person answered it.
        surface_data: Option<Value>,
        /// #FEED-344 (waiting-cards.json WITHDRAW): its session withdrew it
        /// (+ the reason); present only when set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        withdrawn: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        withdrawn_reason: Option<String>,
        /// #EXP-2327: the card's own title (`planCardTitle`), trimmed; null
        /// when unset (session-chat.json).
        title: Option<String>,
    },
    Subagent { id: String, title: String, status: String },
    Picture {
        id: String,
        attachment_id: String,
        width: Option<f64>,
        height: Option<f64>,
        caption: Option<String>,
    },
    /// One muted line (`Linked EXP-12`, `Merged PR #45`). #EXP-1464:
    /// `session_id` = the synced session the line is about (its card's
    /// `sessionId`), else `None`; chat-row-action.json opens it.
    Event {
        id: String,
        event: String,
        text: String,
        session_id: Option<String>,
    },
    /// Chat 58cb32df (chats.json): a person's `/new` or `/compact` line,
    /// painted as the centred divider pill (`at` = the message's createdAt).
    Divider {
        id: String,
        kind: crate::chats::DividerKind,
        at: String,
    },
    /// EXP-1459 (sealed-content.json `placeholder`): content this install
    /// cannot open (yet), whatever its kind: THE transcript pill.
    Locked {
        id: String,
        reason: crate::sealed::LockedReason,
        author: String,
    },
    /// Chat 58cb32df (chats.json): an agent's inline Exponential UI preview.
    Surface {
        id: String,
        session_id: String,
        title: Option<String>,
        surface: CardSurface,
    },
}

impl SessionChatRow {
    /// The row's id (the message id it was built from).
    pub fn id(&self) -> &str {
        match self {
            Self::Message { id, .. }
            | Self::Session { id, .. }
            | Self::Report { id, .. }
            | Self::Suggestions { id, .. }
            | Self::Question { id, .. }
            | Self::Plan { id, .. }
            | Self::Subagent { id, .. }
            | Self::Picture { id, .. }
            | Self::Event { id, .. }
            | Self::Divider { id, .. }
            | Self::Locked { id, .. }
            | Self::Surface { id, .. } => id,
        }
    }
}

/// EXP-1323: a suggested task's state: `open` (× · Options · Do it here ·
/// Start), `started` (the child's card once synced), `here` (sent to the
/// posting session), `filed` (the issue it became). Dismissed items drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionState {
    Open,
    Started,
    Here,
    Filed,
}

/// EXP-1323: one item of a suggestions row.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionRow {
    pub id: String,
    pub title: String,
    pub text: String,
    pub state: SuggestionState,
    pub card: Option<SessionCard>,
    pub issue_id: Option<String>,
    pub identifier: Option<String>,
}

fn suggestions_row(
    message: &MessageRow,
    card: &Value,
    by_id: &HashMap<&str, &SessionRow>,
    titles: &HashMap<String, String>,
    issues: &HashMap<&str, &TreeIssue>,
    now: i64,
) -> Option<SessionChatRow> {
    let Value::Array(raw_items) = card.get("items")? else {
        return None;
    };
    let mut items = Vec::new();
    for raw in raw_items {
        let Some(Value::String(id)) = raw.get("id") else {
            continue;
        };
        if !raw.is_object() || raw.get("dismissed") == Some(&Value::Bool(true)) {
            continue;
        }
        let session_id = card_str(raw, "sessionId");
        let issue_id = card_str(raw, "issueId");
        let target = session_id.and_then(|id| by_id.get(id));
        let state = if session_id.is_some() {
            SuggestionState::Started
        } else if raw.get("here") == Some(&Value::Bool(true)) {
            SuggestionState::Here
        } else if issue_id.is_some() {
            SuggestionState::Filed
        } else {
            SuggestionState::Open
        };
        items.push(SuggestionRow {
            id: id.clone(),
            title: js_string(raw.get("title")),
            text: js_string(raw.get("text")),
            state,
            card: target.map(|target| session_card(target, title_of(titles, &target.id), now)),
            issue_id: issue_id.map(str::to_string),
            identifier: issue_id.and_then(|id| issues.get(id)).map(|issue| issue.identifier.clone()),
        });
    }
    if items.is_empty() {
        return None;
    }
    let copy = &SESSION_CHAT.copy.suggestions;
    let started = items.iter().filter(|item| item.state == SuggestionState::Started).count();
    let count = if items.len() == 1 {
        copy.one.clone()
    } else {
        copy.many.replacen("{count}", &items.len().to_string(), 1)
    };
    let header = if started > 0 {
        format!("{count} · {}", copy.started.replacen("{count}", &started.to_string(), 1))
    } else {
        count
    };
    Some(SessionChatRow::Suggestions {
        id: message.id.clone(),
        session_id: message.session_id.clone(),
        header,
        start_all: items.iter().filter(|item| item.state == SuggestionState::Open).count() > 1,
        items,
    })
}

/// Where the chat's composer sends (`sessions.send({sessionId})`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionChatComposer {
    pub session_id: String,
    pub placeholder: String,
}

/// The chat screen's model.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionChatView {
    pub root_id: String,
    pub title: String,
    /// `!root.shared`: a lock glyph beside the title.
    pub private: bool,
    /// EXP-1316: the focused session (`None` = the chat).
    pub focus_id: Option<String>,
    pub tabs: Vec<ChatTab>,
    pub rows: Vec<SessionChatRow>,
    pub composer: SessionChatComposer,
    /// Any non-ended session in the tree.
    pub live: bool,
    /// EXP-1323: the live tail (Tasks card + status line) reads this
    /// session's relay state; `None` once the root ended.
    pub live_session_id: Option<String>,
    pub busy: bool,
    pub needs_you: bool,
    /// NEW-6 (N-1): a chat with ONE session (the root alone, no child yet)
    /// shows that session's raw work as the main thing: its id, and the
    /// strip carries no Conversation tab. `None` once a second session exists.
    pub main_session_id: Option<String>,
    /// S-3: who started the viewed session (the focus, else the root): its
    /// parent, else the agent conversation that started the root; `reported`
    /// once the viewed session ended. `None` = a person started it.
    pub origin: Option<SessionXref>,
}

/// [`build_session_chat`]'s input: what the caller synced.
#[derive(Debug, Clone, Copy)]
pub struct SessionChatInput<'a> {
    pub root: &'a SessionRow,
    /// The tree's sessions (others are ignored).
    pub sessions: &'a [&'a SessionRow],
    pub session_issues: &'a [&'a SessionIssueRow],
    pub issues: &'a [TreeIssue],
    pub messages: &'a [&'a MessageRow],
    pub pull_requests: &'a [&'a PullRequestRow],
    pub now_ms: i64,
}

fn event_text(
    card: &Value,
    issues: &HashMap<&str, &TreeIssue>,
    prs: &HashMap<&str, &PullRequestRow>,
    session_name: impl Fn(&str) -> Option<String>,
    body: &str,
) -> Option<String> {
    let event = js_string(card.get("event"));
    // #EXP-1710: a `pr_merge` line reads by its `mergeOutcome`
    // (merge-train.json copy.events); an unknown or missing outcome keeps
    // session-chat's fallback.
    let outcome = (event == "pr_merge").then(|| card_str(card, "mergeOutcome")).flatten();
    let mut text = match crate::merge_train::event_line(outcome) {
        Some(line) => line.to_string(),
        None => SESSION_CHAT.copy.events.get(&event)?.clone(),
    };
    if text.contains("{issue}") {
        let issue = card_str(card, "issueId").and_then(|id| issues.get(id))?;
        text = text.replacen("{issue}", &issue.identifier, 1);
    }
    if text.contains("{pr}") {
        let pr = card_str(card, "pullRequestId").and_then(|id| prs.get(id))?;
        let number = pr.number?;
        text = text.replacen("{pr}", &format!("#{number}"), 1);
    }
    if text.contains("{session}") {
        // NEW-1: a bus line about a session of the tree; an unsynced one drops.
        let name = card_str(card, "sessionId").and_then(&session_name)?;
        text = text.replacen("{session}", &name, 1);
    }
    if text.contains("{body}") {
        // #NEW-49: a fired watch reads its own line ('CI on #1130: success.');
        // a blank body draws none.
        let said = body.trim();
        if said.is_empty() {
            return None;
        }
        text = text.replacen("{body}", said, 1);
    }
    if text.contains("{name}") {
        // NEW-2: a trigger line names its event (an event trigger) and
        // nothing else; a schedule firing has no name and draws no line (its
        // body speaks).
        let name = card_str(card, "name").filter(|name| !name.trim().is_empty())?;
        text = text.replacen("{name}", name, 1);
    }
    Some(text)
}

/// EXP-1306: the ONE pull request the chat's Guide speaks for (its stack
/// rail + the bottom Merge capsule): the newest open one, else the newest
/// merged one (`created_at`, ties by the higher number); a closed PR never
/// counts.
pub fn guide_pull_request<'a>(
    pull_requests: impl IntoIterator<Item = &'a PullRequestRow>,
) -> Option<&'a PullRequestRow> {
    let mut open: Option<&PullRequestRow> = None;
    let mut merged: Option<&PullRequestRow> = None;
    for pull in pull_requests {
        let slot = if pull.is_open() {
            &mut open
        } else if pull.is_merged() {
            &mut merged
        } else {
            continue;
        };
        let newer = slot.is_none_or(|best| {
            let diff = ms_or_zero(pull.created_at.as_deref()) - ms_or_zero(best.created_at.as_deref());
            diff > 0 || (diff == 0 && pull.number.unwrap_or(0) > best.number.unwrap_or(0))
        });
        if newer {
            *slot = Some(pull);
        }
    }
    open.or(merged)
}

/// EXP-1211: one open quick reply (`sessions.sendReply({messageId, itemId})`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposerReply {
    pub id: String,
    pub text: String,
}

/// EXP-1211: the quick replies row above a session's composer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerReplies {
    pub message_id: String,
    pub items: Vec<ComposerReply>,
}

/// EXP-1211 (`session-chat.json` `repliesCases`, TS `composerReplies`):
/// the session's NEWEST `replies` card (created_at, then id) minus its sent,
/// id-less and blank items; `None` when nothing is left. A replies card is
/// never a Conversation row.
pub fn composer_replies(session_id: &str, messages: &[&MessageRow]) -> Option<ComposerReplies> {
    let mut newest: Option<&MessageRow> = None;
    for message in messages.iter().copied() {
        if message.session_id != session_id
            || message.card.as_ref().and_then(|card| card_str(card, "kind")) != Some(MESSAGE_CARD_KIND_REPLIES)
        {
            continue;
        }
        let newer = newest.is_none_or(|best| {
            let (at, best_at) = (ms_or_zero(message.created_at.as_deref()), ms_or_zero(best.created_at.as_deref()));
            at > best_at || (at == best_at && message.id > best.id)
        });
        if newer {
            newest = Some(message);
        }
    }
    let newest = newest?;
    let Some(Value::Array(raw_items)) = newest.card.as_ref().and_then(|card| card.get("items")) else {
        return None;
    };
    let items: Vec<ComposerReply> = raw_items
        .iter()
        .filter_map(|raw| {
            let id = raw.get("id")?.as_str()?;
            let text = raw.get("text")?.as_str()?;
            (raw.get("sent") != Some(&Value::Bool(true)) && !text.trim().is_empty())
                .then(|| ComposerReply { id: id.to_string(), text: text.to_string() })
        })
        .collect();
    (!items.is_empty()).then(|| ComposerReplies { message_id: newest.id.clone(), items })
}

// ── EXP-1334: the chat strip never scrolls ────────────────────────────────

/// Which chips get drawn, in order; the rest collapse into one "+N"
/// (EXP-288/326/343, the work tab strip's packer, shared with the chat
/// strip). Chips pack in order until the next would not fit; the overflow
/// chip's width is reserved only once something overflows; the ACTIVE
/// chip's width is committed first so it is always visible (EXP-343: the
/// old prefix-then-swap shape overflowed with a wide active tab); one chip
/// always survives. An `active_ix` past the chips counts as none.
pub fn partition_tabs(
    widths: &[f32],
    available: f32,
    gap: f32,
    overflow_w: f32,
    active_ix: Option<usize>,
) -> Vec<usize> {
    let count = widths.len();
    let active_ix = active_ix.filter(|ix| *ix < count);
    let available = available.max(0.);
    let total = widths.iter().sum::<f32>() + gap * count.saturating_sub(1) as f32;
    if total <= available {
        return (0..count).collect();
    }

    let budget = (available - overflow_w - gap).max(0.);
    let mut visible: Vec<usize> = Vec::new();
    let mut used = active_ix.map_or(0., |ix| widths[ix]);
    let mut chips = usize::from(active_ix.is_some());
    for (ix, width) in widths.iter().enumerate() {
        if Some(ix) == active_ix {
            visible.push(ix);
            continue;
        }
        let next = used + width + if chips > 0 { gap } else { 0. };
        if next > budget && chips > 0 {
            break;
        }
        visible.push(ix);
        used = next;
        chips += 1;
    }
    if let Some(active) = active_ix {
        if !visible.contains(&active) {
            visible.push(active);
        }
    }
    if visible.is_empty() && count > 0 {
        visible.push(0);
    }
    visible
}

/// Depth-first walk of a forest given each node's FOLD parent (None = a
/// top-level node), children in the given order; depth relative to the top;
/// one item is placed once (a cycle's first item becomes a top).
fn fold_forest<'a, T: ?Sized>(
    items: &[&'a T],
    id: impl Fn(&'a T) -> &'a str,
    fold_parent: impl Fn(&'a T) -> Option<&'a str>,
) -> Vec<(&'a T, Vec<(&'a T, usize)>)> {
    let mut children: HashMap<Option<&'a str>, Vec<&'a T>> = HashMap::new();
    for item in items {
        children.entry(fold_parent(item)).or_default().push(item);
    }
    fn walk<'a, T: ?Sized>(
        parent: &'a str,
        depth: usize,
        children: &HashMap<Option<&'a str>, Vec<&'a T>>,
        id: &impl Fn(&'a T) -> &'a str,
        seen: &mut HashSet<&'a str>,
        nested: &mut Vec<(&'a T, usize)>,
    ) {
        for child in children.get(&Some(parent)).into_iter().flatten() {
            let child_id = id(child);
            if !seen.insert(child_id) {
                continue;
            }
            nested.push((*child, depth));
            walk(child_id, depth + 1, children, id, seen, nested);
        }
    }
    let mut seen: HashSet<&'a str> = HashSet::new();
    let fold = |top: &'a T, seen: &mut HashSet<&'a str>| {
        let mut nested = Vec::new();
        seen.insert(id(top));
        walk(id(top), 1, &children, &id, seen, &mut nested);
        (top, nested)
    };
    let mut out: Vec<(&'a T, Vec<(&'a T, usize)>)> = Vec::new();
    for top in children.get(&None).into_iter().flatten() {
        out.push(fold(top, &mut seen));
    }
    // A fold-parent cycle (a ↔ b) reaches no top: its first unreached item
    // (input order) becomes a top-level chip, the rest fold under it.
    for item in items {
        if !seen.contains(id(item)) {
            out.push(fold(item, &mut seen));
        }
    }
    out
}

/// EXP-1334: a linked issue's fold parent = its nearest LINKED ancestor (an
/// unlinked parent is skipped; a cycle or none = top-level).
fn issue_fold_parent<'a>(
    issue: &'a TreeIssue,
    linked: &HashSet<&str>,
    all: &HashMap<&str, &'a TreeIssue>,
) -> Option<&'a str> {
    let mut seen: HashSet<&str> = HashSet::from([issue.id.as_str()]);
    let mut parent = issue.parent_id.as_deref();
    while let Some(id) = parent {
        if seen.contains(id) {
            break;
        }
        if linked.contains(id) {
            return Some(id);
        }
        seen.insert(id);
        parent = all.get(id).and_then(|issue| issue.parent_id.as_deref());
    }
    None
}

/// The chat screen (EXP-1334): the header strip (`+` · Conversation · one
/// chip per TOP-LEVEL linked issue, its linked sub-issues folded under it ·
/// one chip per DIRECT child of the dispatcher, every deeper session folded
/// under its top-level ancestor · Guide), the dispatcher's conversation as
/// rows (no card of its own: its messages oldest first, a
/// `session`/`thread_started` card becoming that session's card, a child's
/// open question/plan card surfacing here) and the composer target (the
/// root). `focus` = the session open in place ([`SessionChatView::focus_id`]);
/// the chips stay the dispatcher's.
/// #EXP-1682 (session-chat.json `$comment` ATTACHMENTS, TS
/// `messageRowBody`): a message row's body = its body, then a blank line and
/// one `![image](/api/attachments/<id>)` line per clear `attachment_ids`
/// entry the body does not already name (the steer image block, the same one
/// the device embeds for the agent). A sealed or main-composer message keeps
/// its files ONLY there, so without this its pictures never showed.
pub fn message_row_body(body: &str, attachment_ids: &[String]) -> String {
    let mut missing: Vec<String> = Vec::new();
    for id in attachment_ids {
        if id.is_empty() || missing.contains(id) || body.contains(&format!("/api/attachments/{id}")) {
            continue;
        }
        missing.push(id.clone());
    }
    if missing.is_empty() {
        return body.to_string();
    }
    crate::image_message::build_steer_image_message(body, &missing)
}

pub fn build_session_chat(input: SessionChatInput<'_>, focus: Option<&str>) -> SessionChatView {
    let root = input.root;
    let now = input.now_ms;
    let members: Vec<&SessionRow> = input
        .sessions
        .iter()
        .copied()
        .filter(|session| session.root_id_or_self() == root.id || session.id == root.id)
        .collect();
    let mut tree = tree_order(&members);
    if !tree.iter().any(|session| session.id == root.id) {
        tree.insert(0, root);
    }
    let mut by_id: HashMap<&str, &SessionRow> =
        input.sessions.iter().map(|session| (session.id.as_str(), *session)).collect();
    by_id.insert(root.id.as_str(), root);
    let everyone: Vec<&SessionRow> = by_id.values().copied().collect();
    let titles = session_titles(&everyone, input.session_issues, input.issues, input.messages);
    let issues = tree_issues(&tree, input.session_issues, input.issues);
    let issue_map: HashMap<&str, &TreeIssue> =
        input.issues.iter().map(|issue| (issue.id.as_str(), issue)).collect();
    let pr_map: HashMap<&str, &PullRequestRow> =
        input.pull_requests.iter().map(|pr| (pr.id.as_str(), *pr)).collect();
    let mut own: Vec<&MessageRow> = input
        .messages
        .iter()
        .copied()
        .filter(|message| message.session_id == root.id)
        .collect();
    oldest_first(&mut own);
    let title = title_of(&titles, &root.id).to_string();
    let focus = focus.and_then(|id| tree.iter().copied().find(|session| session.id == id));
    // EXP-1334: the conversation IS the dispatcher (no chip of its own); the
    // chips = its DIRECT children, every deeper session folded under its
    // top-level ancestor (the chip's dropdown).
    let name_of = |session: &SessionRow| {
        session_card(session, title_of(&titles, &session.id), now).name
    };
    // S-3: a link to another session = its name + its agent's mark; an
    // unsynced session (the viewer may not see it) never links.
    let non_empty = |id: &Option<String>| id.as_deref().filter(|id| !id.is_empty()).map(str::to_string);
    let xref = |kind: &str, id: Option<&str>| -> Option<SessionXref> {
        let target = by_id.get(id?)?;
        let top = by_id.get(target.root_id_or_self()).copied().unwrap_or(*target);
        Some(SessionXref {
            kind: kind.to_string(),
            session_id: target.id.clone(),
            name: name_of(target),
            agent_id: non_empty(&target.agent_id)
                .or_else(|| non_empty(&top.agent_id))
                .or_else(|| non_empty(&top.started_by_agent_id)),
        })
    };
    let tree_ids: HashSet<&str> = tree.iter().map(|session| session.id.as_str()).collect();
    // S-3: only the VISIBLE sessions get chips ([`visible_tree`]), the
    // focused one always; the rest stay reachable through their cards.
    let below: Vec<&SessionRow> = tree.iter().copied().filter(|session| session.id != root.id).collect();
    let shown = visible_tree(&below, Some(now));
    let children: Vec<&SessionRow> = below
        .iter()
        .copied()
        .filter(|session| shown.contains(session.id.as_str()) || focus.is_some_and(|focus| focus.id == session.id))
        .collect();
    let session_tabs: Vec<ChatTab> = fold_forest(
        &children,
        |session| session.id.as_str(),
        |session| match session.parent_id.as_deref() {
            Some(parent) if parent != root.id && tree_ids.contains(parent) => Some(parent),
            _ => None,
        },
    )
    .into_iter()
    .map(|(top, nested)| ChatTab::Session {
        session_id: top.id.clone(),
        name: name_of(top),
        mark_state: session_tab_mark_state(top),
        nested: nested
            .into_iter()
            .map(|(item, depth)| ChatTabNestedSession {
                session_id: item.id.clone(),
                name: name_of(item),
                mark_state: session_tab_mark_state(item),
                depth,
            })
            .collect(),
    })
    .collect();
    let linked_ids: HashSet<&str> = issues.iter().map(|issue| issue.id.as_str()).collect();
    let issue_refs: Vec<&TreeIssue> = issues.iter().collect();
    let issue_tabs: Vec<ChatTab> = fold_forest(
        &issue_refs,
        |issue| issue.id.as_str(),
        |issue| issue_fold_parent(issue, &linked_ids, &issue_map),
    )
    .into_iter()
    .map(|(top, nested)| ChatTab::Issue {
        issue_id: top.id.clone(),
        identifier: top.identifier.clone(),
        nested: nested
            .into_iter()
            .map(|(item, depth)| ChatTabNestedIssue {
                issue_id: item.id.clone(),
                identifier: item.identifier.clone(),
                depth,
            })
            .collect(),
    })
    .collect();

    // EXP-1334: no root card; a CHILD's own question / plan card surfaces in
    // the Conversation (answered here, straight back to that child).
    let mut conversation: Vec<&MessageRow> = own.clone();
    conversation.extend(input.messages.iter().copied().filter(|message| {
        message.session_id != root.id
            && tree_ids.contains(message.session_id.as_str())
            && message.card.as_ref().is_some_and(|card| {
                matches!(card_str(card, "kind"), Some(MESSAGE_CARD_KIND_QUESTION) | Some(MESSAGE_CARD_KIND_PLAN))
            })
    }));
    oldest_first(&mut conversation);
    // #EXP-1943 (session-card.json `call`): a call's reports fold into its
    // ONE card as the caption (the newest summary); they draw no row.
    let call_of = |card: Option<&Value>| -> Option<&SessionRow> {
        let target = by_id.get(card_str(card?, "sessionId")?).copied()?;
        is_call_session(target).then_some(target)
    };
    let mut call_summaries: HashMap<&str, String> = HashMap::new();
    for message in &conversation {
        let card = message.card.as_ref();
        if card.and_then(|card| card_str(card, "kind")) != Some(MESSAGE_CARD_KIND_REPORT) {
            continue;
        }
        let Some(call) = call_of(card) else { continue };
        let summary = match card.and_then(|card| card_str(card, "summary")).filter(|summary| !summary.trim().is_empty()) {
            Some(summary) => summary.to_string(),
            None if message.locked().is_some() => String::new(),
            None => message.body_text().to_string(),
        };
        if !summary.trim().is_empty() {
            call_summaries.insert(call.id.as_str(), summary);
        }
    }
    let mut rows: Vec<SessionChatRow> = Vec::new();
    let messages_by_id: HashMap<&str, &MessageRow> =
        input.messages.iter().map(|message| (message.id.as_str(), *message)).collect();
    let mut escalated: HashSet<&str> = HashSet::new();
    let mut fires: HashSet<&str> = HashSet::new();
    for message in conversation {
        if let Some(reason) = message.locked() {
            // #EXP-1943: a call's locked report is folded into its card too.
            if matches!(message.card_kind(), Some(MESSAGE_CARD_KIND_REPORT) | Some(MESSAGE_CARD_KIND_EVENT))
                && call_of(message.card.as_ref()).is_some()
            {
                continue;
            }
            let author = match message.author_kind.as_deref() {
                Some(MESSAGE_AUTHOR_KIND_USER) => MESSAGE_AUTHOR_KIND_USER,
                Some(MESSAGE_AUTHOR_KIND_AGENT) => MESSAGE_AUTHOR_KIND_AGENT,
                _ => crate::contract::MESSAGE_AUTHOR_KIND_SYSTEM,
            };
            rows.push(SessionChatRow::Locked { id: message.id.clone(), reason, author: author.to_string() });
            continue;
        }
        let Some(card) = message.card.as_ref() else {
            let link = message
                .author_session_id
                .as_deref()
                .filter(|id| !id.is_empty() && *id != root.id)
                .and_then(|id| xref("message", Some(id)));
            rows.extend(plain_message_row(message, link));
            continue;
        };
        match card_str(card, "kind") {
            Some(MESSAGE_CARD_KIND_SESSION) | Some(MESSAGE_CARD_KIND_THREAD_STARTED) => {
                let Some(target) = card_str(card, "sessionId").and_then(|id| by_id.get(id)) else {
                    continue;
                };
                let card = if is_call_session(target) {
                    call_card(target, call_summaries.get(target.id.as_str()).map(String::as_str), now)
                } else {
                    session_card(target, title_of(&titles, &target.id), now)
                };
                rows.push(SessionChatRow::Session { id: message.id.clone(), card });
            }
            Some(MESSAGE_CARD_KIND_QUESTION) | Some(MESSAGE_CARD_KIND_PLAN) => {
                rows.extend(ask_card_row(message));
            }
            Some(MESSAGE_CARD_KIND_SUBAGENT) => rows.push(SessionChatRow::Subagent {
                id: message.id.clone(),
                title: js_string(card.get("title")),
                status: js_string(card.get("status")),
            }),
            Some(MESSAGE_CARD_KIND_PICTURE) => {
                // An encrypted one whose files do not open says so.
                let refused = card_str(card, crate::sealed::CARD_FILES_NOTE).map(|_| "");
                let Some(attachment_id) = card_str(card, "attachmentId").or(refused) else {
                    continue;
                };
                rows.push(SessionChatRow::Picture {
                    id: message.id.clone(),
                    attachment_id: attachment_id.to_string(),
                    width: card.get("width").and_then(Value::as_f64),
                    height: card.get("height").and_then(Value::as_f64),
                    caption: card_str(card, "caption").map(str::to_string),
                });
            }
            Some(MESSAGE_CARD_KIND_REPORT) => {
                let Some(target) = card_str(card, "sessionId").and_then(|id| by_id.get(id)) else {
                    continue;
                };
                if is_call_session(target) {
                    continue;
                }
                let name = session_card(target, title_of(&titles, &target.id), now).name;
                rows.push(SessionChatRow::Report {
                    id: message.id.clone(),
                    session_id: target.id.clone(),
                    text: SESSION_CHAT.copy.report.replacen("{session}", &name, 1),
                    summary: card_str(card, "summary")
                        .map_or_else(|| message.body_text().to_string(), str::to_string),
                    xref: xref("report", Some(target.id.as_str())).expect("a synced report target"),
                });
            }
            Some(MESSAGE_CARD_KIND_SUGGESTIONS) => {
                if let Some(row) = suggestions_row(message, card, &by_id, &titles, &issue_map, now) {
                    rows.push(row);
                }
            }
            Some(MESSAGE_CARD_KIND_EVENT) => {
                // #EXP-1943: a line about a call session draws nothing (its card speaks).
                if call_of(Some(card)).is_some() {
                    continue;
                }
                // #EXP-1772: a firing draws nothing of its own; one the agent
                // answered is THE marker above that reply (`fires`, below).
                if card_str(card, "event") == Some("trigger_fired") {
                    let named = card_str(card, "name").is_some_and(|name| !name.trim().is_empty());
                    let text = if named {
                        event_text(card, &issue_map, &pr_map, |_| None, "")
                    } else {
                        SESSION_CHAT.copy.events.get("trigger_schedule").cloned()
                    };
                    let Some(text) = text.filter(|text| !text.is_empty()) else {
                        continue;
                    };
                    fires.insert(message.id.as_str());
                    rows.push(SessionChatRow::Event {
                        id: message.id.clone(),
                        event: "trigger_fired".to_string(),
                        text,
                        session_id: None,
                    });
                    continue;
                }
                let session_name = |id: &str| {
                    by_id
                        .get(id)
                        .map(|target| session_card(target, title_of(&titles, &target.id), now).name)
                };
                if let Some(text) = event_text(card, &issue_map, &pr_map, session_name, message.body_text()) {
                    let about = card_str(card, "sessionId")
                        .filter(|id| by_id.contains_key(id))
                        .map(str::to_string);
                    rows.push(SessionChatRow::Event {
                        id: message.id.clone(),
                        event: js_string(card.get("event")),
                        text,
                        session_id: about,
                    });
                }
            }
            // NEW-1: a child's ask mirrored into its parent: the child's own
            // card already surfaces in the Conversation, so it draws nothing.
            // #EXP-1399: a mirror from ANOTHER tree (an agent's conversation
            // watching a chat, `escalate`) = the origin's session card +
            // THE origin card, read from its message (first mirror wins).
            Some(MESSAGE_CARD_KIND_ASK) => {
                let Some(target) = card_str(card, "sessionId").and_then(|id| by_id.get(id)) else {
                    continue;
                };
                let Some(origin) = card_str(card, "messageId").and_then(|id| messages_by_id.get(id)) else {
                    continue;
                };
                if tree_ids.contains(target.id.as_str()) || origin.session_id != target.id {
                    continue;
                }
                // #EXP-1399 review: only the origin session's own mirror draws it.
                if message.author_session_id.as_deref() != Some(target.id.as_str()) {
                    continue;
                }
                let Some(origin_row) = ask_card_row(origin) else {
                    continue;
                };
                if !escalated.insert(origin.id.as_str()) {
                    continue;
                }
                rows.push(SessionChatRow::Session {
                    id: message.id.clone(),
                    card: session_card(target, title_of(&titles, &target.id), now),
                });
                rows.push(origin_row);
            }
            Some(MESSAGE_CARD_KIND_SURFACE) => rows.extend(surface_card_row(message)),
            Some(MESSAGE_CARD_KIND_ACTION) => rows.extend(action_row(message)),
            _ => {}
        }
    }

    // #EXP-1772: a firing stays only right above the chat's own agent reply.
    if !fires.is_empty() {
        let keep: Vec<bool> = (0..rows.len())
            .map(|index| {
                if !fires.contains(rows[index].id()) {
                    return true;
                }
                matches!(
                    rows.get(index + 1),
                    Some(SessionChatRow::Message { author, xref: None, .. }) if author == MESSAGE_AUTHOR_KIND_AGENT
                )
            })
            .collect();
        let mut keep = keep.into_iter();
        rows.retain(|_| keep.next().unwrap_or(true));
    }

    let live: Vec<&SessionRow> = tree.iter().copied().filter(|session| !session.is_ended()).collect();
    // NEW-6 (N-1): the root alone = the chat IS that session.
    // NEW-6 (N-1): the root alone = the chat IS that session (the
    // Conversation tab opens its raw work, `main_session_id`); NEW-46: the
    // tab itself is always in the strip.
    let single = tree.iter().all(|session| session.id == root.id);
    // S-3: the viewed session's origin (its parent, else the agent
    // conversation that started the root).
    let viewed = focus.unwrap_or(root);
    let starter: Option<String> = non_empty(&viewed.parent_id).or_else(|| {
        let agent = non_empty(&root.started_by_agent_id).filter(|_| viewed.id == root.id)?;
        by_id
            .values()
            .find(|s| {
                s.agent_id.as_deref() == Some(agent.as_str())
                    && s.is_root()
                    && s.root_id_or_self() == s.id
                    && s.user_id == root.user_id
            })
            .map(|s| s.id.clone())
    });
    let origin = xref(if viewed.is_ended() { "reported" } else { "started" }, starter.as_deref());
    // EXP-1686 (chats.json AGENT CHAT): an agent's chat is the conversation only.
    let tabs = match chat_mode(root.agent_id.as_deref()) {
        ChatMode::Bubbles => vec![ChatTab::Conversation],
        ChatMode::Transcript => {
            let mut tabs = vec![ChatTab::Add, ChatTab::Conversation];
            tabs.extend(issue_tabs);
            tabs.extend(session_tabs);
            tabs
        }
    };
    SessionChatView {
        root_id: root.id.clone(),
        title,
        private: !root.shared,
        focus_id: focus.map(|session| session.id.clone()),
        tabs,
        rows,
        composer: SessionChatComposer {
            session_id: root.id.clone(),
            placeholder: SESSION_CHAT.copy.placeholder.clone(),
        },
        live: !live.is_empty(),
        live_session_id: (!root.is_ended()).then(|| root.id.clone()),
        busy: live.iter().any(|session| session.busy),
        // #FEED-263: a wall is not needs input.
        needs_you: live.iter().any(|session| session_asks(session)),
        main_session_id: single.then(|| root.id.clone()),
        origin,
    }
}

// ---------------------------------------------------------------------------
// The Chats page + the rail's Agents
// ---------------------------------------------------------------------------

/// One row of the Chats page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsListRow {
    pub session_id: String,
    pub team_id: String,
    /// EXP-1323: 0 = the chat; #EXP-1461 every list row is a root, so
    /// always 0 with `parent_id` `None`.
    #[serde(default)]
    pub depth: usize,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub root_id: String,
    pub title: String,
    /// EXP-1318: the ROOT session's logical `device_id` (the trailing
    /// device icon); `None` when unset.
    #[serde(default)]
    pub device_id: Option<String>,
    pub busy: bool,
    pub needs_you: bool,
    /// EXP-1323: bold title (the root's newest agent message is newer than
    /// the viewer's read of the root).
    #[serde(default)]
    pub unread: bool,
    /// The tree's newest `updated_at` (the sort key), verbatim.
    pub activity_at: String,
    /// #FEED-263: the wall the row names while nothing asks
    /// ([`tree_wall`]); serialized only when set (absent = none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<TreeWall>,
    /// #NEW-49: what the IDLE root waits on ([`session_waiting`]: its live
    /// children, then its watches); `None` otherwise. Not part of the
    /// fixture's row (TS `partitionChats` leaves it to the row word), so it
    /// never serializes.
    #[serde(default, skip_serializing)]
    pub waiting: Option<String>,
}

/// #FEED-263 (TS `TreeWall`): the wall a chat row names: its kind and the
/// walled session's logical device id (the word's `{device}`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeWall {
    pub session_id: String,
    pub kind: String,
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatsListKey {
    NeedsYou,
    Running,
    Recent,
}

impl ChatsListKey {
    pub const ALL: [ChatsListKey; 3] = [Self::NeedsYou, Self::Running, Self::Recent];

    /// The band title (`Needs you`, `Running`, `Recent`).
    pub fn title(self) -> &'static str {
        let groups = &CHATS_LIST.copy.groups;
        match self {
            Self::NeedsYou => &groups.needs_you,
            Self::Running => &groups.running,
            Self::Recent => &groups.recent,
        }
    }
}

/// One band of the Chats page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsListGroup {
    pub key: ChatsListKey,
    pub title: String,
    pub rows: Vec<ChatsListRow>,
}

/// [`partition_chats`]'s input.
#[derive(Debug, Clone, Copy)]
pub struct ChatsListInput<'a> {
    pub sessions: &'a [&'a SessionRow],
    pub session_issues: &'a [&'a SessionIssueRow],
    pub issues: &'a [TreeIssue],
    pub messages: &'a [&'a MessageRow],
    /// The ACTIVE team; `None` = every team.
    pub team_id: Option<&'a str>,
    /// EXP-1323: the viewer's `session_reads` (empty = none read).
    pub reads: &'a [&'a SessionReadRow],
    /// NEW-1: the clock for Recent's window (epoch ms; `None` = no window:
    /// the last `recent.max` only).
    pub now_ms: Option<i64>,
}

/// NEW-1 / S-3: a tree's derived state = the session's four
/// ([`SessionState`]).
pub type TreeState = SessionState;

/// NEW-1 / S-3 (TS `treeState`): `needs_you` = a live session waits on a
/// person (`needs_input`, a usage wall or a watchdog flag included);
/// `working` = any live session queued or busy; `done` = every session
/// ended, or every PR of the chat merged (none = never done this way);
/// else `idle`. `now_ms` is kept for the signature (no stale state).
pub fn tree_state(tree: &[&SessionRow], pull_requests: &[&PullRequestRow], _now_ms: i64) -> TreeState {
    let live: Vec<&SessionRow> = tree.iter().copied().filter(|session| !session.is_ended()).collect();
    // #FEED-263: a wall is not needs input.
    if live.iter().any(|session| session_asks(session)) {
        return SessionState::NeedsYou;
    }
    if live.iter().any(|session| status_is(session, SESSION_STATUS_QUEUED) || session.busy) {
        return SessionState::Working;
    }
    if live.is_empty() {
        return SessionState::Done;
    }
    if !pull_requests.is_empty() && pull_requests.iter().all(|pr| pr.state.as_deref() == Some(PR_STATE_MERGED)) {
        return SessionState::Done;
    }
    SessionState::Idle
}

/// The Chats page: roots of kind `thread` in scope grouped Needs you (a
/// live session of the tree waits on a person) · Running (any session
/// queued or running) · Recent (the rest), each by the tree's newest
/// `updated_at` desc (ties by id). Empty groups are omitted.
pub fn partition_chats(input: ChatsListInput<'_>) -> Vec<ChatsListGroup> {
    group_chat_rows(chat_list_rows(input), input.now_ms)
}

/// [`partition_chats`]' rows before the grouping: each root's row and the
/// group it falls in. A row reads its own TREE only (its sessions, their
/// messages, links and the root's read mark), so a host may derive the
/// rows of the trees a write touched and group them with the rest
/// ([`group_chat_rows`]; #PERF-3: the desktop rail).
pub fn chat_list_rows(input: ChatsListInput<'_>) -> Vec<(ChatsListKey, ChatsListRow)> {
    let read_at: HashMap<&str, i64> = input
        .reads
        .iter()
        .map(|read| (read.session_id.as_str(), ms_or_zero(read.read_at.as_deref())))
        .collect();
    // Exactly chats.json `unread_count` > 0 (event cards excluded): the Chats
    // badge never counts a row that shows none.
    let mut newest_agent: HashMap<&str, i64> = HashMap::new();
    for message in input.messages {
        let event = message.card.as_ref().and_then(|card| card.get("kind")).and_then(Value::as_str) == Some("event");
        if message.author_kind.as_deref() != Some(MESSAGE_AUTHOR_KIND_AGENT) || event {
            continue;
        }
        let at = ms_or_zero(message.created_at.as_deref());
        let newest = newest_agent.entry(message.session_id.as_str()).or_insert(at);
        *newest = (*newest).max(at);
    }
    let unread_at = |newest: Option<&i64>, session_id: &str| {
        newest.is_some_and(|newest| *newest > read_at.get(session_id).copied().unwrap_or(-1))
    };
    let mut by_root: HashMap<&str, Vec<&SessionRow>> = HashMap::new();
    for session in input.sessions {
        by_root.entry(session.root_id_or_self()).or_default().push(session);
    }
    let mut out: Vec<(ChatsListKey, ChatsListRow)> = Vec::new();
    // #LOGS-3: every root's title off one index (was a scan of every link,
    // issue and message per root).
    let titles = crate::session_title::TitleIndex::new(input.session_issues, input.issues, input.messages);
    for root in input.sessions.iter().copied().filter(|session| {
        is_root(session)
            // NEW-2: an agent's conversation (a root with `agent_id`) is no
            // chat; VAPP-110: neither is an app's editor session (`app_id`).
            && !session.is_agent()
            && !session.is_app_editor()
            && input
                .team_id
                .is_none_or(|team| session.team_id.as_deref() == Some(team))
    }) {
        let alone = [root];
        let tree: &[&SessionRow] = by_root.get(root.id.as_str()).map_or(&alone[..], Vec::as_slice);
        let live: Vec<&SessionRow> = tree.iter().copied().filter(|session| !session.is_ended()).collect();
        // #FEED-263: needs you = something ASKS; a wall is named instead.
        let needs_you = live.iter().any(|session| session_asks(session));
        let running = live.iter().any(|session| status_is(session, SESSION_STATUS_QUEUED) || session.busy);
        let mut activity = root.updated_at.clone().unwrap_or_default();
        for session in tree {
            if ms_or_zero(session.updated_at.as_deref()) > ms_or_zero(Some(&activity)) {
                activity = session.updated_at.clone().unwrap_or_default();
            }
        }
        let title = titles.title(root);
        let key = if needs_you {
            ChatsListKey::NeedsYou
        } else if running {
            ChatsListKey::Running
        } else {
            ChatsListKey::Recent
        };
        let row = ChatsListRow {
            session_id: root.id.clone(),
            team_id: root.team_id.clone().unwrap_or_default(),
            depth: 0,
            parent_id: None,
            root_id: root.id.clone(),
            title,
            device_id: root.device_id.clone(),
            busy: live.iter().any(|session| session.busy),
            needs_you,
            unread: unread_at(newest_agent.get(root.id.as_str()), &root.id),
            activity_at: activity,
            wall: tree_wall(tree),
            // #NEW-49: the root's own wait (its live children by title,
            // then its watches) while the root itself is idle.
            waiting: (session_state(root) == SessionState::Idle)
                .then(|| session_waiting_in(root, tree.iter().copied(), |child| titles.title(child)))
                .flatten(),
        };
        // #EXP-1461 (owner 2026-10-30: 'we don't wanna see all the nested
        // child sessions, only the root ones'): a row is a ROOT, never a
        // child; the tree's state (needs you, working) rolls up into it.
        out.push((key, row));
    }
    out
}

/// [`partition_chats`]' grouping: the rows into Needs you · Running ·
/// Recent, each by activity desc (ties by id), Recent cut to its window.
pub fn group_chat_rows(rows: impl IntoIterator<Item = (ChatsListKey, ChatsListRow)>, now_ms: Option<i64>) -> Vec<ChatsListGroup> {
    let rows: Vec<(ChatsListKey, ChatsListRow)> = rows.into_iter().collect();
    group_chat_row_refs(rows.iter().map(|(key, row)| (*key, row)), now_ms)
}

/// [`group_chat_rows`] over borrowed rows: only the rows a group keeps are
/// cloned (Recent keeps its window of a team's every tree).
pub fn group_chat_row_refs<'a>(rows: impl IntoIterator<Item = (ChatsListKey, &'a ChatsListRow)>, now_ms: Option<i64>) -> Vec<ChatsListGroup> {
    group_chat_rows_at(rows.into_iter().map(|(key, row)| (key, row, chat_row_activity_ms(row))), now_ms)
}

/// A row's activity as [`group_chat_rows_at`] orders it.
pub fn chat_row_activity_ms(row: &ChatsListRow) -> i64 {
    ms_or_zero(Some(&row.activity_at))
}

/// [`group_chat_row_refs`] with each row's [`chat_row_activity_ms`] read
/// once by the caller (a host keeping rows between derives).
pub fn group_chat_rows_at<'a>(rows: impl IntoIterator<Item = (ChatsListKey, &'a ChatsListRow, i64)>, now_ms: Option<i64>) -> Vec<ChatsListGroup> {
    let mut buckets: HashMap<ChatsListKey, Vec<(i64, &ChatsListRow)>> = HashMap::new();
    for (key, row, at) in rows {
        buckets.entry(key).or_default().push((at, row));
    }
    ChatsListKey::ALL
        .into_iter()
        .filter_map(|key| {
            let mut rows = buckets.remove(&key)?;
            // Activity desc, ties by id.
            rows.sort_by(|(a_at, a), (b_at, b)| b_at.cmp(a_at).then_with(|| a.session_id.cmp(&b.session_id)));
            let rules = CHATS_LIST.recent;
            let window = rules.hours * 60 * 60 * 1000;
            let rows: Vec<ChatsListRow> = rows
                .into_iter()
                .enumerate()
                // NEW-1: Recent = every tree active in the last
                // `recent.hours`, filled up to the last `recent.max`.
                .filter(|(index, (at, _))| key != ChatsListKey::Recent || *index < rules.max || now_ms.is_some_and(|now| now - at <= window))
                .map(|(_, (_, row))| row.clone())
                .collect();
            Some(ChatsListGroup {
                key,
                title: key.title().to_string(),
                rows,
            })
        })
        .filter(|group| !group.rows.is_empty())
        .collect()
}

/// EXP-1323: the Chats nav dot = any chat (depth 0) row is unread
/// (`chat-list.json` `unreadCases`).
pub fn chats_list_unread(groups: &[ChatsListGroup]) -> bool {
    groups.iter().any(|group| group.rows.iter().any(|row| row.depth == 0 && row.unread))
}

/// EXP-1309/1318: the ONE quiet trailing word of a chat row ×4 (EXP-1339:
/// no lock; `Merged` has no text, it only turns the lead violet).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatRowWord {
    Stack,
    ReadyToMerge,
    Merged,
    Question,
    /// #FEED-263: the row's wall (`MacBook offline`, `not picked up`, …);
    /// its text needs the wall ([`chat_row_word_text_wall`]).
    Wall,
    /// #NEW-49: an idle root that waits (`waiting on {labels}`; LAST: a PR
    /// word or a question wins). Its text needs the labels
    /// ([`chat_row_word_text`]).
    Waiting,
}

impl ChatRowWord {
    /// Every word (the fixture keys' order).
    pub const ALL: [ChatRowWord; 6] =
        [Self::Stack, Self::ReadyToMerge, Self::Merged, Self::Question, Self::Wall, Self::Waiting];

    /// The fixture key (`readyToMerge`, …).
    pub fn key(self) -> &'static str {
        match self {
            Self::Stack => "stack",
            Self::ReadyToMerge => "readyToMerge",
            Self::Merged => "merged",
            Self::Question => "question",
            Self::Wall => "wall",
            Self::Waiting => "waiting",
        }
    }

    /// The copy (`ready to merge`, …); `None` for `Merged` (EXP-1339: the
    /// violet pr-merged lead says it, no trailing text) and for `Waiting`
    /// (its labels: [`chat_row_word_text`]) and `Wall` (its wall:
    /// [`chat_row_word_text_wall`]).
    pub fn text(self) -> Option<&'static str> {
        let words = &CHATS_LIST.copy.words;
        match self {
            Self::Stack => Some(&words.stack),
            Self::ReadyToMerge => Some(&words.ready_to_merge),
            Self::Merged | Self::Waiting | Self::Wall => None,
            Self::Question => Some(&words.question),
        }
    }
}

/// #NEW-49 (TS `chatRowWordText`, chat-list.json `wordTextCases`): a row
/// word's text; `waiting` names what it waits on (the root's
/// [`session_waiting`]; none = no text). `None` = no word or no text.
pub fn chat_row_word_text(word: Option<ChatRowWord>, waiting: Option<&str>) -> Option<String> {
    chat_row_word_text_wall(word, waiting, None)
}

/// #FEED-263 (TS `chatRowWordText` with its `wall`): [`chat_row_word_text`]
/// where `Wall` reads [`chat_wall_text`] of `wall` = (kind, device name);
/// no wall = no text.
pub fn chat_row_word_text_wall(
    word: Option<ChatRowWord>,
    waiting: Option<&str>,
    wall: Option<(&str, Option<&str>)>,
) -> Option<String> {
    match word? {
        ChatRowWord::Wall => {
            let (kind, device) = wall?;
            chat_wall_text(kind, device)
        }
        ChatRowWord::Waiting => {
            let waiting = waiting.filter(|waiting| !waiting.is_empty())?;
            Some(CHATS_LIST.copy.words.waiting.replacen("{labels}", waiting, 1))
        }
        word => word.text().map(str::to_string),
    }
}

/// #FEED-263 (TS `chatWallText`, `wallTextCases`): a wall's words
/// (`copy.walls[kind]`, `{device}` = the device's name, else
/// `copy.wallDevice`); `None` = no wall of that kind.
pub fn chat_wall_text(kind: &str, device: Option<&str>) -> Option<String> {
    let text = CHATS_LIST.copy.walls.get(kind)?;
    let device = device.map(str::trim).filter(|device| !device.is_empty()).unwrap_or(&CHATS_LIST.copy.wall_device);
    Some(text.replacen("{device}", device, 1))
}

/// A PR as the stack test needs it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackPr {
    pub id: String,
    pub state: String,
    pub base_pull_request_id: Option<String>,
}

impl StackPr {
    pub fn from_row(row: &PullRequestRow) -> Self {
        Self {
            id: row.id.clone(),
            state: row.state.clone().unwrap_or_default(),
            base_pull_request_id: row.base_pull_request_id.clone(),
        }
    }
}

/// An open PR of the chat sits in an open stack: based on another open
/// PR, or another open PR is based on it (`team_prs` = the team's PRs).
pub fn chat_in_stack(pull_requests: &[StackPr], team_prs: &[StackPr]) -> bool {
    let open: std::collections::HashSet<&str> = team_prs
        .iter()
        .filter(|pr| pr.state == "open")
        .map(|pr| pr.id.as_str())
        .collect();
    pull_requests.iter().filter(|pr| pr.state == "open").any(|pr| {
        pr.base_pull_request_id.as_deref().is_some_and(|base| open.contains(base))
            || team_prs
                .iter()
                .any(|other| other.state == "open" && other.base_pull_request_id.as_deref() == Some(pr.id.as_str()))
    })
}

/// Word order: an open PR in a stack → stack; an open PR while nothing
/// works → ready to merge (working = no word); else merged; else a
/// question when waiting on a person; else none. `states` = the chat's
/// PR states. (#FEED-263: [`chat_row_word_on`] with the row's `wall`.)
pub fn chat_row_word<'a>(
    states: impl IntoIterator<Item = &'a str>,
    busy: bool,
    needs_you: bool,
    in_stack: bool,
) -> Option<ChatRowWord> {
    chat_row_word_on(states, busy, needs_you, in_stack, false)
}

/// [`chat_row_word`] with #FEED-263's `wall` (the row's
/// [`ChatsListRow::wall`] is set): after the question, the row names its
/// wall.
pub fn chat_row_word_on<'a>(
    states: impl IntoIterator<Item = &'a str>,
    busy: bool,
    needs_you: bool,
    in_stack: bool,
    wall: bool,
) -> Option<ChatRowWord> {
    chat_row_word_waiting(states, busy, needs_you, in_stack, wall, false)
}

/// [`chat_row_word_on`] with #NEW-49's `waiting` (the root's
/// [`session_waiting`] while it is idle, [`ChatsListRow::waiting`]): the
/// LAST word, after the PR words and the question.
pub fn chat_row_word_waiting<'a>(
    states: impl IntoIterator<Item = &'a str>,
    busy: bool,
    needs_you: bool,
    in_stack: bool,
    wall: bool,
    waiting: bool,
) -> Option<ChatRowWord> {
    let states: Vec<&str> = states.into_iter().collect();
    if states.contains(&"open") {
        if in_stack {
            return Some(ChatRowWord::Stack);
        }
        return (!busy).then_some(ChatRowWord::ReadyToMerge);
    }
    if states.contains(&"merged") {
        return Some(ChatRowWord::Merged);
    }
    if needs_you {
        return Some(ChatRowWord::Question);
    }
    if wall {
        return Some(ChatRowWord::Wall);
    }
    // #EXP-2556: a working row (any session of its tree) never waits.
    (waiting && !busy).then_some(ChatRowWord::Waiting)
}

/// #FEED-263 (TS `treeWall`, `wallCases`): the wall a tree's row names:
/// `None` while any session ASKS ([`session_asks`]), else the first walled
/// session ([`session_wall`]) in tree order (the root first, then creation
/// order, ties by id).
pub fn tree_wall(tree: &[&SessionRow]) -> Option<TreeWall> {
    if tree.iter().any(|session| session_asks(session)) {
        return None;
    }
    let mut ordered: Vec<&SessionRow> = tree.to_vec();
    ordered.sort_by(|a, b| {
        a.parent_id
            .is_some()
            .cmp(&b.parent_id.is_some())
            .then_with(|| ms_or_zero(a.created_at.as_deref()).cmp(&ms_or_zero(b.created_at.as_deref())))
            .then_with(|| a.id.cmp(&b.id))
    });
    ordered.into_iter().find_map(|session| {
        session_wall(session).map(|kind| TreeWall {
            session_id: session.id.clone(),
            kind: kind.to_string(),
            device_id: session.device_id.clone(),
        })
    })
}

/// The rail's Active band (`copy.rail`): every Needs you row, every Running
/// row, then the Recent rows whose word still asks for a merge or
/// (#FEED-263) names a wall.
pub fn rail_chats(
    groups: &[ChatsListGroup],
    word_of: impl Fn(&ChatsListRow) -> Option<ChatRowWord>,
) -> Vec<ChatsListRow> {
    groups
        .iter()
        .flat_map(|group| {
            group.rows.iter().filter(|row| {
                group.key != ChatsListKey::Recent
                    || matches!(word_of(row), Some(ChatRowWord::ReadyToMerge | ChatRowWord::Stack | ChatRowWord::Wall))
            })
        })
        .cloned()
        .collect()
}

/// One row of the rail's Agents section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRow {
    /// NEW-2: the `agents` definition row.
    pub agent_id: String,
    pub team_id: String,
    pub name: String,
    /// Icon concept (default `agentDefaults.icon`).
    pub icon: String,
    /// `#rrggbb` (default `agentDefaults.color`).
    pub color: String,
    /// From the VIEWER's own conversation session with the agent.
    pub busy: bool,
    pub needs_you: bool,
    /// S-3: the viewer's own Assistant (`agents.role = assistant`): the
    /// brand mark instead of icon/color, always first.
    #[serde(default)]
    pub assistant: bool,
    /// #EXP-1990 (agent-settings.json `groupChat`): a team agent's group
    /// chat root; absent while it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_chat_id: Option<String>,
}

/// `localeCompare`-ish: case-insensitive first, then exact.
fn locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

/// NEW-2: the rail's Agents section: one row per `agents` definition of the
/// team (`None` = every team) by `sort_order`, then name, then id; missing
/// icon/color fall back to the fixture defaults. The spinner / needs-you
/// dot read the agent's chat for the viewer
/// ([`crate::agent_settings::agent_chat_of`], #EXP-1990: a team agent's
/// group chat, else the root with `agent_id` and `user_id == me`); a member
/// without one sees a quiet row. #EXP-1714: a team lists `agent_settings::agents_in_team` (the
/// viewer's global Assistant rides along; `team_ids` = the synced teams).
pub fn list_agents(
    agents: &[&AgentDefRow],
    sessions: &[&SessionRow],
    team_id: Option<&str>,
    team_ids: &[&str],
    me: Option<&str>,
) -> Vec<AgentRow> {
    let in_team: Vec<&AgentDefRow> = match team_id {
        Some(team) => crate::agent_settings::agents_in_team(agents.iter().copied(), team, team_ids, me),
        None => agents.to_vec(),
    };
    let mut agents: Vec<&AgentDefRow> = in_team
        .into_iter()
        // S-3: another member's Assistant is never listed (agent-settings
        // `assistant.visibleCases`); the viewer's own comes first.
        .filter(|agent| !agent.is_assistant() || (me.is_some() && agent.owner_id.as_deref() == me))
        .collect();
    agents.sort_by(|a, b| {
        (!a.is_assistant())
            .cmp(&!b.is_assistant())
            .then_with(|| a.sort_order
            .unwrap_or(0.0)
            .partial_cmp(&b.sort_order.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| {
                locale_cmp(a.name.as_deref().unwrap_or_default(), b.name.as_deref().unwrap_or_default())
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    let defaults = &CHATS_LIST.agent_defaults;
    agents
        .into_iter()
        .map(|agent| {
            let conversation = crate::agent_settings::agent_chat_of(
                &agent.id,
                agent.group_chat_id.as_deref(),
                sessions.iter().copied(),
                me,
            );
            let live = conversation.is_some_and(|session| !session.is_ended());
            AgentRow {
                agent_id: agent.id.clone(),
                team_id: agent.team_id.clone().unwrap_or_default(),
                name: agent.name.clone().unwrap_or_default(),
                icon: agent.icon.clone().unwrap_or_else(|| defaults.icon.clone()),
                color: agent.color.clone().unwrap_or_else(|| defaults.color.clone()),
                busy: live && conversation.is_some_and(|session| session.busy),
                needs_you: conversation.is_some_and(session_asks),
                assistant: agent.is_assistant(),
                group_chat_id: agent.group_chat_id.clone(),
            }
        })
        .collect()
}

/// S-3 (TS `chatMode`, session-chat.json `chatModeCases`): THE
/// chat screen's mode: an agent conversation paints chat bubbles, a chat
/// its transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatMode {
    Bubbles,
    Transcript,
}

impl ChatMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Bubbles => "bubbles",
            Self::Transcript => "transcript",
        }
    }
}

pub fn chat_mode(agent_id: Option<&str>) -> ChatMode {
    if agent_id.is_some_and(|id| !id.is_empty()) {
        ChatMode::Bubbles
    } else {
        ChatMode::Transcript
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::{json, Map};

    /// EXP-1322 sidecar: `optionDescriptions` zips with `options` by index
    /// (null / "" / a missing slot = none; a non-array sidecar is ignored);
    /// a non-string option drops after the zip.
    #[test]
    fn question_options_read_the_sidecar() {
        let pairs = |options: Value, descriptions: Option<Value>| -> Vec<(String, Option<String>)> {
            let mut card = json!({ "options": options });
            if let Some(descriptions) = descriptions {
                card["optionDescriptions"] = descriptions;
            }
            question_options(&card)
                .into_iter()
                .map(|option| (option.label, option.description))
                .collect()
        };
        let some = |text: &str| Some(text.to_string());
        assert_eq!(
            pairs(
                json!(["Yes", "No", "Later", { "label": "Own" }, "Never"]),
                Some(json!(["Ship it", null, "", "Mine", "Not now"]))
            ),
            [
                ("Yes".to_string(), some("Ship it")),
                ("No".to_string(), None),
                ("Later".to_string(), None),
                ("Never".to_string(), some("Not now")),
            ]
        );
        assert_eq!(
            pairs(json!(["A", "B"]), None),
            [("A".to_string(), None), ("B".to_string(), None)]
        );
        assert_eq!(
            pairs(json!(["A"]), Some(json!("not a list"))),
            [("A".to_string(), None)]
        );
        assert_eq!(question_options(&json!({ "optionDescriptions": ["x"] })), Vec::<QuestionOption>::new());
        assert_eq!(question_options(&json!({ "options": "Yes" })), Vec::<QuestionOption>::new());
        // EXP-1280: the picture sidecar resolves through `pictures`.
        let card = json!({
            "options": ["A", "B"],
            "optionPictures": ["a", null],
            "pictures": [{ "label": "a", "attachmentId": "att-1" }]
        });
        let ids: Vec<Option<String>> = question_options(&card).into_iter().map(|o| o.attachment_id).collect();
        assert_eq!(ids, [Some("att-1".to_string()), None]);
    }

    /// A camelCase TS row → the snake_case domain row (top-level keys only:
    /// jsonb cells keep their own camelCase). `id` is synthesized when the
    /// fixture row has none (session-issue links).
    fn row<T: DeserializeOwned>(value: &Value, fallback_id: &str) -> T {
        let mut out = Map::new();
        for (key, cell) in value.as_object().expect("row object") {
            let mut snake = String::new();
            for ch in key.chars() {
                if ch.is_ascii_uppercase() {
                    snake.push('_');
                    snake.push(ch.to_ascii_lowercase());
                } else {
                    snake.push(ch);
                }
            }
            out.insert(snake, cell.clone());
        }
        out.entry("id").or_insert_with(|| json!(fallback_id));
        serde_json::from_value(Value::Object(out)).expect("fixture row hydrates")
    }

    fn rows<T: DeserializeOwned>(value: &Value) -> Vec<T> {
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| row(item, &format!("row-{index}")))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// NEW-8: a fixture `TreeMessage` is already KEYED (its `sessionId` is
    /// the session its conversation belongs to): it hydrates with a
    /// synthesized conversation and the resolved session set after decode
    /// (the row's own `session_id` is never decoded).
    fn messages(value: &Value) -> Vec<MessageRow> {
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let session_id = item["sessionId"].as_str().unwrap_or_default().to_string();
                        let mut item = item.clone();
                        if let Some(object) = item.as_object_mut() {
                            object.entry("conversationId").or_insert_with(|| json!(format!("c-{session_id}")));
                        }
                        // #EXP-1943: a fixture's `locked` reason = the row's seal state.
                        let locked = item.as_object_mut().and_then(|object| object.remove("locked"));
                        let mut message: MessageRow = row(&item, &format!("row-{index}"));
                        message.session_id = session_id;
                        match locked.as_ref().and_then(Value::as_str) {
                            Some("noKey") => message.seal = Some(crate::sealed::SealState::Locked),
                            Some(_) => message.seal = Some(crate::sealed::SealState::Unreadable),
                            None => {}
                        }
                        message
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn now(value: &Value) -> i64 {
        parse_instant(value.as_str().expect("now")).expect("now parses")
    }

    /// Numbers compare by value (`1440` == `1440.0`).
    fn normalize(value: Value) -> Value {
        match value {
            Value::Number(number) => json!(number.as_f64().unwrap_or_default()),
            Value::Array(items) => Value::Array(items.into_iter().map(normalize).collect()),
            Value::Object(map) => {
                Value::Object(map.into_iter().map(|(key, cell)| (key, normalize(cell))).collect())
            }
            other => other,
        }
    }

    fn assert_whole(actual: impl Serialize, expected: &Value, name: &str) {
        let actual = normalize(serde_json::to_value(actual).unwrap());
        assert_eq!(actual, normalize(expected.clone()), "{name}");
    }

    fn fixture(json: &str) -> Value {
        serde_json::from_str(json).unwrap()
    }

    /// NEW-2: a `trigger_fired` line shows for an EVENT firing ({name} =
    /// the event name); a schedule firing (no name) draws no line.
    #[test]
    fn a_trigger_line_names_its_event_and_a_schedule_draws_none() {
        let issues = HashMap::new();
        let prs = HashMap::new();
        let line = |card: Value| event_text(&card, &issues, &prs, |_| None, "");
        assert_eq!(
            line(serde_json::json!({"kind": "event", "event": "trigger_fired", "name": "issue.created", "agentId": "a", "triggerId": "t"}))
                .as_deref(),
            Some("Trigger fired: issue.created")
        );
        for name in [Value::Null, serde_json::json!("  ")] {
            assert_eq!(
                line(serde_json::json!({"kind": "event", "event": "trigger_fired", "name": name, "agentId": "a", "triggerId": "t"})),
                None
            );
        }
        assert_eq!(line(serde_json::json!({"kind": "event", "event": "trigger_fired"})), None);
    }

    /// #EXP-1710: a `pr_merge` line reads by its `mergeOutcome`
    /// (merge-train.json copy.events); none or an unknown one keeps
    /// session-chat's `Auto-merge of PR {pr}`.
    #[test]
    fn a_pr_merge_line_reads_by_its_outcome() {
        let issues = HashMap::new();
        let pull: PullRequestRow = serde_json::from_value(json!({"id": "p1", "number": 12, "state": "open"})).unwrap();
        let mut prs = HashMap::new();
        prs.insert("p1", &pull);
        let line = |card: Value| event_text(&card, &issues, &prs, |_| None, "");
        let train: Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/merge-train.json")).unwrap();
        for (outcome, text) in train["copy"]["events"].as_object().unwrap() {
            assert_eq!(
                line(json!({"kind": "event", "event": "pr_merge", "pullRequestId": "p1", "mergeOutcome": outcome})),
                Some(text.as_str().unwrap().replace("{pr}", "#12")),
                "{outcome}"
            );
        }
        let fallback = SESSION_CHAT.copy.events.get("pr_merge").unwrap().replace("{pr}", "#12");
        assert_eq!(fallback, "Auto-merge of PR #12");
        assert_eq!(
            line(json!({"kind": "event", "event": "pr_merge", "pullRequestId": "p1", "mergeOutcome": "future"})),
            Some(fallback.clone())
        );
        assert_eq!(line(json!({"kind": "event", "event": "pr_merge", "pullRequestId": "p1"})), Some(fallback));
        // Another event never reads an outcome.
        assert_ne!(
            line(json!({"kind": "event", "event": "pr_opened", "pullRequestId": "p1", "mergeOutcome": "merged"})),
            Some("Merged PR #12".to_string())
        );
    }

    /// NEW-1 (TS `sessionKindWord` / web `blockedBadgeLabel`): a blocked
    /// session's word names its kind; an unknown kind or none reads
    /// `Usage limit`; a watchdog flag has its word as the badge, a usage wall
    /// none; only a usage wall offers Switch account.
    #[test]
    fn a_blocked_session_names_its_kind() {
        let row = |blocked: serde_json::Value| -> SessionRow {
            serde_json::from_value(serde_json::json!({"id": "s", "status": "running", "blocked": blocked})).unwrap()
        };
        for (kind, word) in [
            ("rate_limit", "Usage limit"),
            ("unclaimed", "Not picked up"),
            ("stuck", "Stuck"),
            // EXP-1536: a failed start reads as failed, never Idle.
            ("start_failed", "Couldn't start"),
        ] {
            let session: SessionRow = serde_json::from_value(
                serde_json::json!({"id": "s", "status": "running", "needs_input": true, "blocked": {"kind": kind}}),
            )
            .unwrap();
            assert_eq!(session_state(&session), SessionState::NeedsYou, "{kind}");
            assert_eq!(session_kind_word(&session, SessionState::NeedsYou), word, "{kind}");
            assert_eq!(session_card(&session, "T", 0).kind_word, word, "{kind}");
            assert_eq!(SESSION_CARD.copy.blocked_kinds.get(kind).map(String::as_str), Some(word));
            if kind == "rate_limit" {
                assert_eq!(watchdog_blocked_word(&session), None);
                assert!(is_usage_wall(&session));
            } else {
                assert_eq!(watchdog_blocked_word(&session).as_deref(), Some(word), "{kind}");
                assert!(!is_usage_wall(&session), "{kind}");
            }
        }
        // S-3: an interruption is invisible: an idle session reads Idle.
        for kind in ["device_offline", "restarted"] {
            let session = row(serde_json::json!({"kind": kind, "resume": true}));
            assert_eq!(session_state(&session), SessionState::Idle, "{kind}");
            assert_eq!(session_card(&session, "T", 0).kind_word, "Idle", "{kind}");
            assert!(!is_usage_wall(&session), "{kind}");
        }
        // #EXP-1703: needing you on an away device reads Device offline; once
        // it came back (`resumeSince`) the plain Needs you.
        let away: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "s", "status": "idle", "needs_input": true, "blocked": {"kind": "device_offline", "resume": true}
        }))
        .unwrap();
        assert!(session_offline(&away));
        assert_eq!(session_kind_word(&away, SessionState::NeedsYou), "Device offline");
        let back: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "s", "status": "idle", "needs_input": true,
            "blocked": {"kind": "device_offline", "resume": true, "resumeSince": "2026-10-13T10:07:00.000Z"}
        }))
        .unwrap();
        assert!(!session_offline(&back));
        assert_eq!(session_kind_word(&back, SessionState::NeedsYou), "Needs you");
        let future = row(serde_json::json!({"kind": "future_kind"}));
        assert_eq!(session_kind_word(&future, SessionState::NeedsYou), "Needs you");
        assert_eq!(watchdog_blocked_word(&future), None);
        let legacy = row(serde_json::json!({"window": "weekly"}));
        assert_eq!(session_kind_word(&legacy, SessionState::NeedsYou), "Needs you");
        assert!(is_usage_wall(&legacy));
        // Not blocked: the plain state word, no wall.
        let free: SessionRow = serde_json::from_value(serde_json::json!({"id": "s", "status": "running"})).unwrap();
        assert_eq!(session_kind_word(&free, session_state(&free)), session_state(&free).word());
        assert!(!is_usage_wall(&free));
    }

    #[test]
    fn the_copy_comes_from_the_fixtures() {
        assert_eq!(SessionState::NeedsYou.word(), "Needs you");
        assert_eq!(SessionState::Working.icon(), "coding-running");
        assert_eq!(SessionState::NeedsYou.tone(), "amber");
        assert_eq!(SESSION_CHAT.copy.placeholder, "Type / for commands");
        assert_eq!(CHATS_LIST.copy.title, "Chats");
        assert_eq!(ChatsListKey::Recent.title(), "Recent");
        assert_eq!(CHATS_LIST.agent_defaults.icon, "bot");
        assert_eq!(CHATS_LIST.recent, RecentRules { hours: 24, max: 20 });
        assert_eq!(CHATS_LIST.recent_child_minutes, 120);
        assert_eq!(SESSION_CARD.copy.blocked_kinds.get("rate_limit").map(String::as_str), Some("Usage limit"));
        // S-3: restarted is invisible (no word); #EXP-1703: device_offline
        // names a device that stayed away.
        for kind in crate::contract::CODING_SESSION_BLOCKED_KINDS {
            let invisible = matches!(*kind, "restarted");
            assert_eq!(SESSION_CARD.copy.blocked_kinds.contains_key(*kind), !invisible, "{kind}");
        }
    }

    /// The fixture's `copy.words` key set IS the struct's: an extra key
    /// (one re-added to the fixture) fails to parse, as on iOS/Android.
    #[test]
    fn chat_row_words_refuse_unknown_keys() {
        let mut words = fixture(&crate::whole_fixture("chat-list.json"))["copy"]["words"].clone();
        assert!(serde_json::from_value::<ChatRowWords>(words.clone()).is_ok());
        words["merged"] = Value::String("merged".into());
        assert!(serde_json::from_value::<ChatRowWords>(words).is_err());
    }

    #[test]
    fn format_elapsed_walks_the_ladder() {
        assert_eq!(format_elapsed(37_000), "37s");
        assert_eq!(format_elapsed(124_000), "2m 04s");
        assert_eq!(format_elapsed(3_780_000), "1h 03m");
        assert_eq!(format_elapsed(-5), "0s");
    }

    /// `session-card.json` `cases`, whole objects.
    #[test]
    fn session_card_matches_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-card.json"));
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let session: SessionRow = row(&input["session"], "s");
            let title = input["title"].as_str().unwrap();
            // #NEW-49: the card's 4th param (absent / null = none).
            let waiting = input["waiting"].as_str();
            assert_whole(session_card_waiting(&session, title, now(&input["now"]), waiting), &case["expected"], name);
        }
    }

    /// #NEW-49: `session-card.json` `waitingCases` (TS `sessionWaiting`).
    #[test]
    fn session_waiting_matches_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-card.json"));
        let cases = fixture["waitingCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let watching: Vec<crate::rows::SessionWatch> =
                serde_json::from_value(if input["watching"].is_null() { serde_json::json!([]) } else { input["watching"].clone() })
                    .unwrap();
            let children: Vec<(&str, &str)> = input["children"]
                .as_array()
                .unwrap()
                .iter()
                .map(|child| (child["id"].as_str().unwrap(), child["name"].as_str().unwrap()))
                .collect();
            assert_eq!(
                session_waiting(&watching, children).as_deref(),
                case["expected"].as_str(),
                "{}",
                case["name"]
            );
        }
    }

    /// #NEW-49: the tree helper names live children by title in tree
    /// order, skips ended ones and grandchildren, then the watches.
    #[test]
    fn session_waiting_in_reads_the_live_children() {
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r", "status": "idle",
            "watching": [{"id": "w1", "kind": "session", "subjectId": "c2", "label": "old"}, {"id": "w2", "kind": "pr_checks", "subjectId": "p1", "label": "CI #1"}]
        }))
        .unwrap();
        let child = |id: &str, parent: &str, status: &str, at: &str| -> SessionRow {
            serde_json::from_value(serde_json::json!({"id": id, "parent_id": parent, "root_id": "r", "status": status, "created_at": at})).unwrap()
        };
        let sessions = [
            root.clone(),
            child("c2", "r", "running", "2026-10-13T10:02:00.000Z"),
            child("c1", "r", "idle", "2026-10-13T10:01:00.000Z"),
            child("c3", "r", "ended", "2026-10-13T10:03:00.000Z"),
            child("g1", "c1", "running", "2026-10-13T10:04:00.000Z"),
        ];
        let got = session_waiting_in(&root, sessions.iter(), |session| session.id.to_uppercase());
        assert_eq!(got.as_deref(), Some("C1, C2, CI #1"));
    }

    /// EXP-1374: `session-card.json` `bannerCases`, whole objects.
    #[test]
    fn session_banner_matches_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-card.json"));
        let cases = fixture["bannerCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let session: SessionRow = row(&case["session"], "s");
            // #EXP-1703: `deviceName` (absent / null = unknown).
            let banner = session_banner_on(&session, case["deviceName"].as_str());
            assert_whole(banner, &case["expected"], name);
        }
    }

    /// #EXP-1943: `session-card.json` `callCases`, whole objects.
    #[test]
    fn call_card_matches_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-card.json"));
        let cases = fixture["callCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let session: SessionRow = row(&input["session"], "s");
            assert!(is_call_session(&session), "{name}: the voiceCall hydrates");
            assert_whole(call_card(&session, input["summary"].as_str(), now(&input["now"])), &case["expected"], name);
        }
    }

    /// #EXP-1943: `session-card.json` `callViewCases`, whole objects.
    #[test]
    fn call_view_matches_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-card.json"));
        let cases = fixture["callViewCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let session: SessionRow = row(&input["session"], "s");
            let messages: Vec<MessageRow> = messages(&input["messages"]);
            let messages: Vec<&MessageRow> = messages.iter().collect();
            let view = call_view(
                &session,
                &messages,
                input["agentName"].as_str().unwrap(),
                now(&input["now"]),
                input["utcOffsetMinutes"].as_i64().unwrap() as i32,
            );
            assert_whole(&view, &case["expected"], name);
        }
    }

    /// #EXP-1943: `session-card.json` `feedCases`.
    #[test]
    fn feed_call_session_matches_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-card.json"));
        let cases = fixture["feedCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let calls: Vec<String> = serde_json::from_value(case["calls"].clone()).unwrap();
            assert_eq!(
                feed_call_session(case["text"].as_str().unwrap(), &calls).as_deref(),
                case["expected"].as_str(),
                "{}",
                case["name"]
            );
        }
    }

    /// #EXP-1943: a TEXT cell (the SQLite store) and garbage alike.
    #[test]
    fn voice_call_reads_every_wire_form() {
        let call = json!({"callId": "c", "startedAt": "2026-11-18T09:08:00.000Z", "segmentStartedAt": "2026-11-18T09:08:00.000Z", "endedAt": null, "durationMs": 0, "summaryPending": false});
        for cell in [call.clone(), Value::String(call.to_string())] {
            let row: SessionRow = serde_json::from_value(json!({"id": "s", "voice_call": cell})).unwrap();
            assert!(is_call_session(&row));
        }
        for cell in [Value::Null, json!("nope"), json!({"durationMs": 1})] {
            let row: SessionRow = serde_json::from_value(json!({"id": "s", "voice_call": cell})).unwrap();
            assert!(!is_call_session(&row));
        }
    }

    /// #EXP-2067 (chat-express.json ACTIONS, the TS `case 'action'`): an
    /// `action` message is its author's row carrying the event's name, its
    /// body kept (blank = none); a card without a name draws nothing.
    #[test]
    fn an_action_message_is_its_author_s_row_with_the_event_s_name() {
        let message = |id: &str, body: &str, card: Value| -> MessageRow {
            serde_json::from_value(json!({"id": id, "session_id": "s1", "root_id": "s1", "author_kind": "user", "author_id": "u1", "body": body, "card": card, "created_at": "2026-11-23T09:00:00Z"})).unwrap()
        };
        let card = json!({"kind": "action", "name": "save_deal", "context": null, "surfaceId": "m:m1#1", "block": "m:m1#1", "messageId": "m1"});
        let Some(SessionChatRow::Message { id, author, author_id, body, queued, action, xref, .. }) = action_row(&message("a1", "Ship it", card.clone())) else { panic!() };
        assert_eq!((id.as_str(), author.as_str(), author_id.as_deref(), body.as_str(), queued, xref), ("a1", "user", Some("u1"), "Ship it", true, None));
        assert_eq!(action, Some(SessionChatAction { name: "save_deal".into() }));
        assert!(matches!(action_row(&message("a2", "\u{200b}", card.clone())), Some(SessionChatRow::Message { body, .. }) if body.is_empty()), "a blank body is none");
        assert_eq!(action_row(&message("a3", "x", json!({"kind": "action"}))), None, "no name, no row");
        assert_eq!(action_row(&message("a4", "x", json!({"kind": "surface", "name": "n"}))), None);
        // In the Conversation, in its place; serialised like the TS row.
        let root: SessionRow = serde_json::from_value(json!({"id": "s1", "status": "idle"})).unwrap();
        let rows = [message("a1", "Ship it", card)];
        let refs: Vec<&MessageRow> = rows.iter().collect();
        let view = build_session_chat(SessionChatInput { root: &root, sessions: &[&root], session_issues: &[], issues: &[], messages: &refs, pull_requests: &[], now_ms: 0 }, None);
        assert_eq!(serde_json::to_value(&view.rows).unwrap()[0]["action"], json!({"name": "save_deal"}));
        let plain = plain_message_row(&serde_json::from_value(json!({"id": "p", "session_id": "s1", "author_kind": "agent", "body": "hi"})).unwrap(), None).unwrap();
        assert!(serde_json::to_value(&plain).unwrap().get("action").is_none(), "a plain row carries none");
    }

    /// `session-chat.json` `cases`, whole objects.
    #[test]
    fn build_session_chat_matches_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-chat.json"));
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let root: SessionRow = row(&input["root"], "root");
            let sessions: Vec<SessionRow> = rows(&input["sessions"]);
            let links: Vec<SessionIssueRow> = rows(&input["sessionIssues"]);
            let issues: Vec<TreeIssue> = serde_json::from_value(input["issues"].clone()).unwrap();
            let messages: Vec<MessageRow> = messages(&input["messages"]);
            let prs: Vec<PullRequestRow> = rows(&input["pullRequests"]);
            let sessions: Vec<&SessionRow> = sessions.iter().collect();
            let links: Vec<&SessionIssueRow> = links.iter().collect();
            let messages: Vec<&MessageRow> = messages.iter().collect();
            let prs: Vec<&PullRequestRow> = prs.iter().collect();
            let view = build_session_chat(
                SessionChatInput {
                root: &root,
                sessions: &sessions,
                session_issues: &links,
                issues: &issues,
                messages: &messages,
                pull_requests: &prs,
                now_ms: now(&input["now"]),
                },
                case["options"]["focus"].as_str(),
            );
            assert_whole(&view, &case["expected"], name);
        }
    }

    /// `chat-list.json` `cases` (partitionChats), `agentCases`
    /// (listAgents), whole values, and `markCases` (EXP-1312).
    #[test]
    fn chats_list_matches_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("chat-list.json"));
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let sessions: Vec<SessionRow> = rows(&input["sessions"]);
            let links: Vec<SessionIssueRow> = rows(&input["sessionIssues"]);
            let issues: Vec<TreeIssue> = serde_json::from_value(input["issues"].clone()).unwrap();
            let messages: Vec<MessageRow> = messages(&input["messages"]);
            let reads: Vec<SessionReadRow> = rows(&input["reads"]);
            let sessions: Vec<&SessionRow> = sessions.iter().collect();
            let links: Vec<&SessionIssueRow> = links.iter().collect();
            let messages: Vec<&MessageRow> = messages.iter().collect();
            let reads: Vec<&SessionReadRow> = reads.iter().collect();
            let groups = partition_chats(ChatsListInput {
                sessions: &sessions,
                session_issues: &links,
                issues: &issues,
                messages: &messages,
                team_id: input["teamId"].as_str(),
                reads: &reads,
                now_ms: input["now"].as_str().and_then(parse_instant),
            });
            assert_whole(&groups, &case["expected"], name);
        }
        let recent_cases = fixture["recentCases"].as_array().unwrap();
        assert!(!recent_cases.is_empty());
        for case in recent_cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let sessions: Vec<SessionRow> = rows(&input["sessions"]);
            let links: Vec<SessionIssueRow> = rows(&input["sessionIssues"]);
            let issues: Vec<TreeIssue> =
                serde_json::from_value(input["issues"].clone()).unwrap_or_default();
            let messages: Vec<MessageRow> = messages(&input["messages"]);
            let reads: Vec<SessionReadRow> = rows(&input["reads"]);
            let sessions: Vec<&SessionRow> = sessions.iter().collect();
            let links: Vec<&SessionIssueRow> = links.iter().collect();
            let messages: Vec<&MessageRow> = messages.iter().collect();
            let reads: Vec<&SessionReadRow> = reads.iter().collect();
            let groups = partition_chats(ChatsListInput {
                sessions: &sessions,
                session_issues: &links,
                issues: &issues,
                messages: &messages,
                team_id: input["teamId"].as_str(),
                reads: &reads,
                now_ms: input["now"].as_str().and_then(parse_instant),
            });
            let recent: Vec<&str> = groups
                .iter()
                .find(|group| group.key == ChatsListKey::Recent)
                .map(|group| {
                    group
                        .rows
                        .iter()
                        .filter(|row| row.depth == 0)
                        .map(|row| row.session_id.as_str())
                        .collect()
                })
                .unwrap_or_default();
            let expected: Vec<&str> =
                case["expected"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
            assert_eq!(recent, expected, "{name}");
        }
        let state_cases = fixture["treeStateCases"].as_array().unwrap();
        assert!(!state_cases.is_empty());
        for case in state_cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let tree: Vec<SessionRow> = rows(&input["tree"]);
            let prs: Vec<PullRequestRow> = rows(&input["pullRequests"]);
            let tree: Vec<&SessionRow> = tree.iter().collect();
            let prs: Vec<&PullRequestRow> = prs.iter().collect();
            assert_eq!(
                tree_state(&tree, &prs, now(&input["now"])).as_str(),
                case["expected"].as_str().unwrap(),
                "{name}"
            );
        }
        let unread_cases = fixture["unreadCases"].as_array().unwrap();
        assert!(!unread_cases.is_empty());
        for case in unread_cases {
            let groups: Vec<ChatsListGroup> = serde_json::from_value(case["groups"].clone()).unwrap();
            assert_eq!(chats_list_unread(&groups), case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
        let agent_cases = fixture["agentCases"].as_array().unwrap();
        assert!(!agent_cases.is_empty());
        for case in agent_cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let agents: Vec<AgentDefRow> = rows(&input["agents"]);
            let agents: Vec<&AgentDefRow> = agents.iter().collect();
            let sessions: Vec<SessionRow> = rows(&input["sessions"]);
            let sessions: Vec<&SessionRow> = sessions.iter().collect();
            let mut team_ids: Vec<&str> = agents.iter().filter_map(|agent| agent.team_id.as_deref()).collect();
            if let Some(team) = input["teamId"].as_str() {
                team_ids.push(team);
            }
            assert_whole(
                list_agents(&agents, &sessions, input["teamId"].as_str(), &team_ids, input["me"].as_str()),
                &case["expected"],
                name,
            );
        }
        let mark_cases = fixture["markCases"].as_array().unwrap();
        assert!(!mark_cases.is_empty());
        for case in mark_cases {
            let input = &case["input"];
            let state = chat_row_mark_state(input["needsYou"].as_bool().unwrap(), input["busy"].as_bool().unwrap());
            assert_eq!(Some(chat_row_mark_word(state)), case["expected"].as_str(), "{}", case["name"]);
        }
        assert_eq!(CHATS_LIST.copy.rail, "Active");
        let stack_cases = fixture["stackCases"].as_array().unwrap();
        assert!(!stack_cases.is_empty());
        for case in stack_cases {
            let input = &case["input"];
            let prs: Vec<StackPr> = serde_json::from_value(input["pullRequests"].clone()).unwrap();
            let team: Vec<StackPr> = serde_json::from_value(input["teamPrs"].clone()).unwrap();
            assert_eq!(
                chat_in_stack(&prs, &team),
                case["expected"].as_bool().unwrap(),
                "{}",
                case["name"]
            );
        }
        let word_cases = fixture["wordCases"].as_array().unwrap();
        assert!(!word_cases.is_empty());
        for case in word_cases {
            let input = &case["input"];
            let states: Vec<&str> = input["pullRequests"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pr| pr["state"].as_str().unwrap())
                .collect();
            let word = chat_row_word_waiting(
                states,
                input["busy"].as_bool().unwrap(),
                input["needsYou"].as_bool().unwrap(),
                input["inStack"].as_bool().unwrap(),
                // #FEED-263: absent = false.
                input["wall"].as_bool().unwrap_or(false),
                // #NEW-49: the root's wait (absent / null = none).
                input["waiting"].as_str().is_some_and(|waiting| !waiting.is_empty()),
            );
            assert_eq!(word.map(ChatRowWord::key), case["expected"].as_str(), "{}", case["name"]);
        }
        // #NEW-49: `wordTextCases` (TS `chatRowWordText`).
        let text_cases = fixture["wordTextCases"].as_array().unwrap();
        assert!(!text_cases.is_empty());
        for case in text_cases {
            let word = case["word"].as_str().map(|key| {
                ChatRowWord::ALL.into_iter().find(|word| word.key() == key).expect("a known word")
            });
            let wall = case["wall"]["kind"].as_str().map(|kind| (kind, case["wall"]["device"].as_str()));
            assert_eq!(
                chat_row_word_text_wall(word, case["waiting"].as_str(), wall).as_deref(),
                case["expected"].as_str(),
                "{}",
                case["name"]
            );
        }
        // #FEED-263: `wallCases` (treeWall).
        let wall_cases = fixture["wallCases"].as_array().unwrap();
        assert!(!wall_cases.is_empty());
        for case in wall_cases {
            let tree: Vec<SessionRow> = rows(&case["tree"]);
            let tree: Vec<&SessionRow> = tree.iter().collect();
            let expected: Option<TreeWall> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(tree_wall(&tree), expected, "{}", case["name"]);
        }
        for kind in CHATS_LIST.copy.walls.keys() {
            assert!(chat_wall_text(kind, Some("MacBook")).is_some(), "{kind}");
        }
        assert_eq!(chat_wall_text("restarted", None), None);
        let rail_cases = fixture["railCases"].as_array().unwrap();
        assert!(!rail_cases.is_empty());
        for case in rail_cases {
            let input = &case["input"];
            let groups: Vec<ChatsListGroup> = serde_json::from_value(input["groups"].clone()).unwrap();
            let words = &input["words"];
            let ids: Vec<String> = rail_chats(&groups, |row| {
                ChatRowWord::ALL
                    .into_iter()
                    .find(|word| words[row.session_id.as_str()].as_str() == Some(word.key()))
            })
            .into_iter()
            .map(|row| row.session_id)
            .collect();
            let expected: Vec<String> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(ids, expected, "{}", case["name"]);
        }
        // Release train 2026-10-23 (NEW-41): `leadCases`, the row lead's PR
        // glyph. The IDE leads with the root's Guide PR
        // (`ui::chats_view::chat_row_lead`): merged → violet, else open
        // emerald, none → no glyph.
        let lead_cases = fixture["leadCases"].as_array().unwrap();
        assert!(!lead_cases.is_empty());
        for case in lead_cases {
            let states = case["prStates"].as_array().unwrap();
            let pulls: Vec<PullRequestRow> =
                rows(&Value::Array(states.iter().map(|state| json!({ "state": state })).collect()));
            let lead = guide_pull_request(&pulls).map(|pull| if pull.is_merged() { "merged" } else { "open" });
            assert_eq!(lead, case["expected"].as_str(), "{}", case["name"]);
        }
    }

    #[test]
    fn guide_pull_request_and_composer_match_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-chat.json"));
        let cases = fixture["guidePullRequestCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let prs: Vec<PullRequestRow> = rows(&case["pullRequests"]);
            assert_eq!(
                guide_pull_request(&prs).map(|pull| pull.id.as_str()),
                case["expected"].as_str(),
                "{}",
                case["name"]
            );
        }
    }

    /// EXP-1211: `session-chat.json` `repliesCases`, whole values.
    #[test]
    fn composer_replies_match_the_fixture() {
        let fixture = fixture(&crate::whole_fixture("session-chat.json"));
        let cases = fixture["repliesCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let messages: Vec<MessageRow> = messages(&input["messages"]);
            let messages: Vec<&MessageRow> = messages.iter().collect();
            let replies = composer_replies(input["sessionId"].as_str().unwrap(), &messages);
            assert_whole(&replies, &case["expected"], case["name"].as_str().unwrap());
        }
        assert_eq!(SESSION_CHAT.copy.replies.label, "Quick replies");
        assert_eq!(SESSION_CHAT.test_ids.replies, "chat-replies");
    }

    /// An active index past the chips is no active chip: the plain pack,
    /// never a panic.
    #[test]
    fn partition_tabs_ignores_an_active_index_past_the_chips() {
        let widths = [40., 40., 40.];
        assert_eq!(
            partition_tabs(&widths, 100., 4., 30., Some(7)),
            partition_tabs(&widths, 100., 4., 30., None)
        );
        assert_eq!(partition_tabs(&[], 100., 4., 30., Some(0)), Vec::<usize>::new());
    }

    /// S-3: `session-chat.json` `chatModeCases` (TS `chatMode`).
    #[test]
    fn chat_mode_matches_the_fixture() {
        let fixture: Value = serde_json::from_str(&crate::whole_fixture("session-chat.json")).unwrap();
        let cases = fixture["chatModeCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let mode = chat_mode(case["root"]["agentId"].as_str());
            assert_eq!(Some(mode.key()), case["expected"].as_str(), "{}", case["name"]);
        }
    }

}
