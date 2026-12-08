//! The IDE's steering VIEWER (EXP-696) — the desktop twin of the web
//! `AgentSessionView`.
//!
//! It renders ONE coding session's activity feed + composer over whichever
//! [`FeedSource`] it is handed: the in-process ACP engine, a read-only replay
//! of a finished run, or [`steer::spawn_viewer`] over eNet for a run on
//! another machine (another desktop, the headless CLI daemon, a shared
//! server). EXP-746 moved every one of those into the center pane's
//! [`crate::session_screen`]; the bottom dock keeps PTY tabs and nothing
//! else.
//!
//! ## What lives where
//!
//! * **Transport** — `steer::viewer`. It hands us [`ViewerEvent`]s on a
//!   `flume` channel and takes messages/answers/keystrokes back through
//!   [`ViewerHandle`]. Nothing here speaks the wire.
//! * **Model** — [`steer::SteerFeed`], the pure reducer. This view only
//!   pumps events into it and renders [`SteerFeed::rows`].
//! * **Timers** — the feed is deliberately clock-free, so the two timers are
//!   ours: the [`ANSWER_ACK_TIMEOUT`] card lock, and the EXP-656 staged
//!   replay's [`REPLAY_QUIET`]/[`REPLAY_MAX`] fallback swap. Both are plain
//!   `cx.spawn` sleeps guarded by a generation counter.
//! * **Row truth** — the synced `sessions` row (identity, device,
//!   `needs_input`, `status`). The view observes the collection and feeds
//!   `ended` back to the socket with
//!   [`ViewerHandle::note_session_ended`] so its redial loops stop.
//! * **Wakeups** — the three edges the web store's `kickAll` listens on
//!   (foreground, network, host device online) are wired here to
//!   [`ViewerHandle::kick`]; see the "Wakeups" section below. Without them a
//!   woken laptop waits out the transport's staleness window and backoff.
//!
//! EXP-1294: the view is the Session screen's body and ALWAYS the full
//! transcript (no turn tree, no Show work, no Guide or diff pages — the
//! Guide is the chat's tab). The database is the bus: the composer posts
//! a `messages` row (`sessions.send`), a card is answered in its row
//! (`sessions.answer`), Stop is `sessions.stop`; the live layer (local
//! engine, relay) stays what the transcript is READ from.
//!
//! EXP-789 closed the last parity gap: the subagent TAB strip ("Main" plus
//! one tab per running subagent, the focused one lingering after it ends)
//! sits between the header and the feed, and a focused tab projects only
//! that subagent's rows ([`steer::feed::group_subagent_row_specs_into`]).
//! EXP-788 made the options a numbered list the keyboard drives (digits,
//! ↑/↓, Enter); EXP-790 made the field mention-capable and the send button a
//! Send/Stop toggle. EXP-820 settled the answering model: the composer HIDES
//! while a card is pending, free text ("Type something." / a plan's "keep
//! planning") is typed INLINE in that option row, and an answered step of a
//! multi-question ask is re-openable until the ask completes
//! ([`ask_complete`]). EXP-850 added the derived rows around that
//! conversation — the §9 pending-card-last projection, the §3 workflow card,
//! the §4 duplicate warning, the §5 working caption, the §1/§2 strip and the
//! §12 file cards — whose RULES are pure in [`crate::session_rows`] and
//! `steer::work_card` (EXP-1240: the workflow card, the task list and the
//! subagent rows are ONE Work card, painted by [`crate::work_card`]).
//! The only deliberate gap left: no fullscreen toggle —
//! the screen's own chrome is the desktop's answer to that.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use domain::composer_send::ComposerContent;

use gpui::{
    div, prelude::FluentBuilder as _, px,
    AnyElement, App, AppContext as _, ClickEvent, ElementId, Entity, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex,
    input::{self, InputEvent, InputState, TextareaState},
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};
use crate::feedback::Spinner;
use steer::activity::SessionAgent;
use steer::commands::parse_command;
use steer::feed::{
    COMPACTED_LABEL, COMPACTING_LABEL, COMPACTION_TIMEOUT, QUEUE_STRIP_TITLE,
};
use steer::{
    answer_key, build_steer_image_message, parse_steer_message,
    summarize_subagent_row, transcript_gap, AnswerStatus, FeedItem,
    FeedItemId, FeedKind, FeedRow, FeedRowSpec, Gap, QuestionOption, RowClass, SteerFeed,
    SubagentStatus, ViewerEvent, ViewerHandle, ViewerPhase, ANSWER_ACK_TIMEOUT,
    REPLAY_MAX, REPLAY_QUIET,
};
use theme::tokens::transcript;

use crate::composer_images::{self, PendingImages};
// #EDE-129: find in chat over this transcript (the bar, stops, landing).
#[path = "../chat_find.rs"]
mod chat_find;
pub(crate) use chat_find::{find_key_bindings, request_find, request_find_at, find_shortcut_hint, screen_has_find, FindInChat};
use crate::controls::{text_button, TextButtonVariant, WebText as _};
use crate::icons::registry;
use crate::native_dialog::{self, AlertSpec};
use crate::slash_commands;
use crate::trace::{trace_collapsible, trace_content, trace_line, trace_link, trace_stack, TraceLine, TraceSize};
use crate::transcript_rows::{self, facet, plan_list_sync, ItemFacets, ListOp, RowKey, ORPHAN_ROW_BASE, WORKING_ROW_ID};

/// EXP-1228: the transcript menu's Copy row — copies the window text
/// selection exactly like ⌘C/Ctrl+C does over the transcript. EXP-1266: the
/// text is snapshotted when the menu OPENS and rides the action, whose
/// handler is App-global ([`ensure_copy_action_registered`]): a native
/// menu's action dispatches after the menu closes and never reached the
/// view's element-tree `.on_action`, so the row copied nothing.
#[derive(Clone, gpui::Action, PartialEq, Eq, serde::Deserialize)]
#[action(namespace = steer_viewer, no_json)]
struct CopyTranscriptSelection {
    text: String,
}

/// Marks an App that has the [`CopyTranscriptSelection`] handler.
struct CopyActionRegistered;
impl gpui::Global for CopyActionRegistered {}

/// EXP-1266: the global [`CopyTranscriptSelection`] handler, registered once
/// per App (the `file_tree::ensure_actions_registered` rule: menu actions
/// reach only App-global handlers). Per App, not per process: a process-wide
/// `Once` left every App but the first without it (parallel tests).
fn ensure_copy_action_registered(cx: &mut App) {
    if cx.has_global::<CopyActionRegistered>() {
        return;
    }
    cx.set_global(CopyActionRegistered);
    cx.on_action(|action: &CopyTranscriptSelection, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(action.text.clone()));
    });
}

/// EXP-1228: the transcript's right-click menu row.
const FEED_MENU_COPY: &str = "Copy";

/// EXP-1228 — the transcript's right-click menu at `position`: Copy (the
/// window text selection, disabled without one). THE one host for every
/// read-only message surface: the raw session view, the chat screen's
/// conversation (a chat's transcript and an agent's chat bubbles) and an
/// app editor's chat.
pub(crate) fn open_transcript_menu(position: gpui::Point<Pixels>, window: &mut Window, cx: &mut App) {
    ensure_copy_action_registered(cx);
    let text = gpui_base::TextSelection::selected_text(window, cx)
        .trim()
        .to_string();
    #[cfg(test)]
    TRANSCRIPT_MENU_TEXT.with(|last| *last.borrow_mut() = text.clone());
    let menu = gpui_component::native_menu::NativeMenu::new().menu_with_disabled(
        FEED_MENU_COPY,
        text.is_empty(),
        Box::new(CopyTranscriptSelection { text }),
    );
    #[cfg(test)]
    {
        let _ = (menu, position);
        TRANSCRIPT_MENU_OPENS.with(|opens| opens.set(opens.get() + 1));
    }
    #[cfg(not(test))]
    menu.show(position, window, cx);
}

/// How many times [`open_transcript_menu`] ran (tests never pop a native menu).
#[cfg(test)]
thread_local! {
    pub(crate) static TRANSCRIPT_MENU_OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// What the last [`open_transcript_menu`] would copy ("" = Copy disabled).
    pub(crate) static TRANSCRIPT_MENU_TEXT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}


/// Free-text answers are capped like the web input.
const FREE_TEXT_MAX: usize = 4000;

/// The most viewer events applied in one foreground update.
const DRAIN_BATCH_MAX: usize = 512;

/// How often the staged-replay fallback re-checks its quiet window.
const STAGING_TICK: Duration = Duration::from_millis(100);

/// EXP-850 §5: how often the working row repaints while the agent works —
/// its caption counts SECONDS, so the row needs a beat the clock-free feed
/// cannot give it.
const WORKING_TICK: Duration = Duration::from_secs(1);

/// EXP-850 §5: the working mark's pulse — opacity 0.4↔1 over 1.4 s,
/// ease-in-out, ×4.
pub(crate) const WORKING_PULSE: Duration = Duration::from_millis(1400);

/// #EXP-1943 (session-card.json THE LIVE CHAT): this session's call
/// sessions and the feed's report relays from them ([`domain::session_tree::feed_call_session`]).
#[derive(Default, Clone)]
struct CallFold {
    /// The call sessions under this one.
    calls: Vec<domain::rows::SessionRow>,
    /// The row drawing each call's card (its FIRST report) → the call.
    first: HashMap<FeedItemId, String>,
    /// Every later report of a call: drawn as nothing.
    hidden: HashSet<FeedItemId>,
    /// Each call's newest report body (its card's caption).
    summaries: HashMap<String, String>,
}

impl CallFold {
    fn new(calls: Vec<domain::rows::SessionRow>, items: &[FeedItem]) -> Self {
        let mut fold = CallFold { calls, ..CallFold::default() };
        if fold.calls.is_empty() {
            return fold;
        }
        let ids: Vec<String> = fold.calls.iter().map(|call| call.id.clone()).collect();
        for item in items {
            let FeedKind::UserMessage { text, subagent_id: None, .. } = &item.kind else { continue };
            let Some(call) = domain::session_tree::feed_call_session(text, &ids) else { continue };
            if fold.first.values().any(|id| *id == call) {
                fold.hidden.insert(item.id);
            } else {
                fold.first.insert(item.id, call.clone());
            }
            let body = domain::transcript_grouping::cross_session_input(text).map(|input| input.body).unwrap_or_default();
            fold.summaries.insert(call, body);
        }
        fold
    }

    /// A report relay of one of the calls (drawn as its card or nothing).
    fn is_call_report(&self, id: FeedItemId) -> bool {
        self.first.contains_key(&id) || self.hidden.contains(&id)
    }

    /// The card of call `id` now.
    fn card(&self, id: &str, now_ms: i64) -> Option<domain::session_tree::SessionCard> {
        let call = self.calls.iter().find(|call| call.id == id)?;
        Some(domain::session_tree::call_card(call, self.summaries.get(id).map(String::as_str), now_ms))
    }

    /// The RUNNING calls with no report in the feed: their cards sit after
    /// the feed's last row.
    fn pending(&self) -> impl Iterator<Item = &domain::rows::SessionRow> {
        self.calls
            .iter()
            .filter(|call| domain::session_tree::call_running(call) && !self.summaries.contains_key(&call.id))
    }

    fn running(&self) -> bool {
        self.calls.iter().any(domain::session_tree::call_running)
    }

    /// What the cards say (the rows' measure moves with it).
    fn fingerprint(&self, id: FeedItemId, now_ms: i64) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::hash::DefaultHasher::new();
        match self.first.get(&id) {
            Some(call) => self.card(call, now_ms).map(|card| (card.name, card.caption)).hash(&mut hasher),
            None => self.hidden.contains(&id).hash(&mut hasher),
        }
        hasher.finish()
    }
}

/// How many synthetic rows (the orphan workflow cards, then the trailing
/// conversation cards) fit between [`ORPHAN_ROW_BASE`] and the working row's
/// id: positions past it are dropped, never keyed onto the working row or
/// wrapped into the feed's own ids.
const SYNTHETIC_ROWS: usize = (WORKING_ROW_ID - ORPHAN_ROW_BASE) as usize;

/// The list id of the synthetic row at position `at` past the transcript
/// (orphan workflow cards first, then the trailing conversation cards):
/// `None` once it would reach [`WORKING_ROW_ID`].
fn synthetic_row_id(at: usize) -> Option<FeedItemId> {
    ORPHAN_ROW_BASE
        .checked_add(at as FeedItemId)
        .filter(|id| *id < WORKING_ROW_ID)
}

/// #FEED-237: an own bubble's measure (its text, time and mark).
fn own_bubble_fingerprint(bubble: &crate::session_outbox::OwnBubble) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::hash::DefaultHasher::new();
    (&bubble.key, &bubble.text, &bubble.created_at, bubble.state, bubble.stored, &bubble.member_id).hash(&mut hasher);
    hasher.finish()
}

/// #FEED-260 (steer-enet.json SYNCED TAIL): one synced message a not-live
/// transcript draws after its feed: the agent's (its narration bubble) or a
/// person's consumed input (an own bubble), its body opened, its time.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SyncedTailRow {
    id: String,
    agent: bool,
    /// #EXP-1990: who wrote a person's row (`messages.author_id`): a
    /// teammate's reads as theirs (transcript-grouping.json), never the
    /// viewer's.
    author_id: Option<String>,
    text: String,
    at: Option<i64>,
}

/// #EXP-1990 (transcript-grouping.json): who wrote each person's row of a
/// transcript whose device feed names no author: the session's synced
/// person messages in order (their opened body, their `author_id`). `None`
/// while every one is the viewer's (their own chats: nothing to resolve).
struct PersonAuthors {
    rows: Vec<(String, String)>,
    cursor: usize,
}

impl PersonAuthors {
    fn of(messages: &[domain::rows::MessageRow], viewer: &str) -> Option<Self> {
        let person = |m: &&domain::rows::MessageRow| m.author_kind.as_deref() == Some(domain::contract::MESSAGE_AUTHOR_KIND_USER);
        let author = |m: &domain::rows::MessageRow| m.author_id.clone().filter(|id| !id.is_empty());
        if !messages.iter().filter(person).any(|m| author(m).is_some_and(|id| id != viewer)) {
            return None;
        }
        let rows = messages
            .iter()
            .filter(person)
            .filter(|m| m.locked().is_none())
            .filter_map(|m| Some((m.body_text().trim().to_string(), author(m)?)))
            .collect();
        Some(Self { rows, cursor: 0 })
    }

    /// The author of the next person row reading `text` (the feed's rows
    /// come in the messages' order); `None` = no synced row says.
    fn next(&mut self, text: &str) -> Option<String> {
        let text = text.trim();
        let at = self.rows[self.cursor..].iter().position(|(body, _)| body == text)? + self.cursor;
        self.cursor = at + 1;
        Some(self.rows[at].1.clone())
    }

    /// The members the rows name (the layout's `members`).
    fn members(&self, cx: &App) -> Vec<domain::transcript_grouping::TranscriptMember> {
        let users = sync::Store::try_global(cx).map(|store| store.collections().users.clone());
        let mut ids: Vec<&str> = self.rows.iter().map(|(_, id)| id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .map(|id| {
                let user = users.as_ref().and_then(|users| users.read(cx).get(id).cloned());
                domain::transcript_grouping::TranscriptMember { id: id.to_string(), name: crate::comments::user_label(id, user.as_ref()) }
            })
            .collect()
    }
}

/// #EXP-1990: a member's synced name (`None` = no row, or a nameless one).
fn synced_member_name(user_id: &str, cx: &App) -> Option<String> {
    let user = sync::Store::try_global(cx)?.collections().users.read(cx).get(user_id).cloned()?;
    user.name.filter(|name| !name.trim().is_empty())
}

/// #EXP-1990 (transcript-grouping.json MEMBER INPUTS): a group chat's feed
/// line as its transcript item: a `message` by that member (the viewer's
/// own id = their own bubble); a teammate joins `members` under their
/// synced name, else the line's own.
fn member_line_item(
    id: String,
    user_id: &str,
    line_name: &str,
    viewer: &str,
    synced_name: Option<String>,
    members: &mut Vec<domain::transcript_grouping::TranscriptMember>,
) -> domain::transcript_grouping::TranscriptItem {
    if user_id != viewer {
        let member = domain::transcript_grouping::TranscriptMember {
            id: user_id.to_string(),
            name: synced_name.unwrap_or_else(|| line_name.to_string()),
        };
        match members.iter_mut().find(|known| known.id == user_id) {
            Some(known) => *known = member,
            None => members.push(member),
        }
    }
    domain::transcript_grouping::TranscriptItem::message(id, domain::contract::MESSAGE_AUTHOR_KIND_USER, Some(user_id), None)
}

/// #EXP-1990: the text a feed input's bubble holds, is found over and is
/// compared by: a group chat's member line reads as its `body` alone.
pub(crate) fn member_body(text: &str) -> std::borrow::Cow<'_, str> {
    match domain::transcript_grouping::feed_input(text) {
        Some(domain::transcript_grouping::FeedInput::Member { body, .. }) => std::borrow::Cow::Owned(body),
        _ => std::borrow::Cow::Borrowed(text),
    }
}

/// A conversation card's measure: its whole row (an answer, a decision, a
/// draft-free state change re-measures it).
pub(crate) fn conversation_card_fingerprint(row: Option<&domain::session_tree::SessionChatRow>) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::hash::DefaultHasher::new();
    serde_json::to_string(&row).unwrap_or_default().hash(&mut hasher);
    hasher.finish()
}

/// #LOGS-10: a head card's row key in the Chat tab's document.
fn head_card_key(id: &str) -> String {
    format!("card-{id}")
}

/// #EXP-2520: a synthetic row's key in the Chat tab's document: its kind
/// (`s` synced message, `w` orphan workflow card, `c` trailing card, `o`
/// own bubble, `l` the offline line) and its own id.
fn synthetic_key(kind: &str, id: &str) -> String {
    format!("x{kind}-{id}")
}

impl SteerSessionView {
    /// #EXP-2520: list row `ix`'s key in the Chat tab's document: a feed
    /// row's (and the Working row's) by its feed id, a synthetic row's by
    /// its own id ([`synthetic_key`]), never by its position: the reader's
    /// anchor is a row key, and a positional one would name another row
    /// once a row joins or leaves before it.
    pub(crate) fn doc_row_key(&self, ix: usize) -> String {
        let Some(key) = self.row_keys.get(ix) else { return String::new() };
        match ix.checked_sub(self.rows.len()).and_then(|at| self.synthetic_keys.get(at)) {
            Some(synthetic) if key.id != WORKING_ROW_ID => synthetic.clone(),
            _ => crate::chat_tab_transcript::row_key(key.id),
        }
    }
}

/// EXP-850 §3: an orphan card row's content identity — its ROW id is an
/// index (the cards are keyed positionally at the tail), so the workflow it
/// actually shows rides the fingerprint instead.
fn orphan_fingerprint(workflow_id: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::hash::DefaultHasher::new();
    workflow_id.hash(&mut hasher);
    hasher.finish()
}

/// EXP-783 — how many of the feed's newest items the transcript projects into
/// rows. The feed itself keeps the WHOLE run; this is what makes keeping it
/// free, because every per-frame pass ([`SteerSessionView::sync_list`], the
/// list's own bookkeeping) is over the window and not over the run. The
/// contract's `steerFeed.window` — web, iOS and Android render the same.
const FEED_WINDOW: usize = domain::contract::STEER_FEED_WINDOW;
#[cfg(test)]
pub(crate) const FEED_WINDOW_FOR_TEST: usize = FEED_WINDOW;

/// #LOGS-7: a session's conversation cards and (a root's) tree suggestions.
type ConvMemo = (Rc<Vec<domain::session_tree::SessionChatRow>>, Option<Rc<Vec<domain::session_tree::SessionChatRow>>>);

/// DEEP LINKS: how often a deep link waiting on a page looks again.
const DEEP_LINK_POLL: Duration = Duration::from_millis(250);

/// How much older transcript one "scrolled to the top" extension pulls in.
const FEED_WINDOW_STEP: usize = domain::contract::STEER_FEED_WINDOW_STEP;

/// EXP-783 — events per `history_page` ask: the contract's
/// `steerFeed.historyPageMax`, which the relay's schema enforces.
const HISTORY_PAGE_LIMIT: u32 = domain::contract::STEER_FEED_HISTORY_PAGE_MAX;

/// EXP-795 — the window anchor that means "the feed's first row, whatever it
/// is". Set when the reader asks for a page the feed does not hold yet, so a
/// prepended page is inside the window the moment it lands; below every real
/// id because ids start at [`steer::feed::FEED_ID_BASE`] and only count down
/// at the front by a finite amount.
const WINDOW_FROM_START: FeedItemId = 0;

/// FEED-26 — how long a LIVE run's feed may sit unchanged before the header
/// stops claiming a healthy "Live". The rule is shared byte-for-byte with the
/// web, iOS and Android session headers: only a live, unpaused run that is
/// neither awaiting an answer nor compacting can go stale.
pub(crate) const STALE_ACTIVITY_AFTER: Duration = Duration::from_secs(10 * 60);

/// How often the header re-reads that clock. The feed is clock-free, so a
/// caption counting MINUTES needs a beat of its own or it would sit on
/// whatever number the last event painted.
const STALE_TICK: Duration = Duration::from_secs(30);

/// The pending strip's thumbnail edge (web/iOS parity).
/// EXP-724: the `/` command menu over the composer — the catalog entries
/// matching the typed prefix, and the highlighted one.
struct SlashMenu {
    items: Vec<slash_commands::SlashItem>,
    selected: usize,
}

/// EXP-820: the inline free-text field open on ONE option row — a
/// question's "Type something." row or a plan card's "keep planning" row.
/// Created when the row is activated, dropped on send or Escape; the
/// composer is hidden while its card is pending, so this IS the typing
/// surface for the card.
struct InlineAnswer {
    item: FeedItemId,
    option_key: String,
    state: Entity<InputState>,
    _subscription: Subscription,
}

/// The inline field's hint on a question's free-text row.
pub(crate) const FREE_TEXT_PLACEHOLDER: &str = "Type your answer…";
/// …and on a plan card's reject row, where the text is the change request.
pub(crate) const PLAN_REJECT_PLACEHOLDER: &str = "Tell the agent what to change…";

/// Where a [`SteerSessionView`]'s feed comes from (EXP-746).
///
/// One renderer, four sources: today's relay viewer, an in-process ACP run on
/// this machine, a read-only replay of a finished one, and (EXP-773) a
/// finished run read straight off this device's activity JOURNAL. `Local` and
/// `Replay` additionally produce local-only rich items (per-edit diff cards,
/// command output, the pinned plan, thoughts) that never touch the wire.
pub(crate) enum FeedSource {
    /// An in-process ACP session this host is running.
    Local { session: engine::EngineSession },
    /// The relay viewer: a run on another machine (or another process here).
    /// `None` = the socket could not be dialled at all.
    Remote { handle: Option<ViewerHandle> },
    /// A finished run replayed through the engine's `session/load`.
    Replay { session: engine::EngineSession },
    /// EXP-773 — a finished run read off `{data_dir}/journal/<id>.jsonl`
    /// ([`steer::read_journal`]): the SAME events the relay fanned out, folded
    /// and replayed into the same reducer, with no engine and no socket. This
    /// is what the desktop shows for its OWN past runs. Large chats: the
    /// constructor reads the file OFF the main thread and folds only its
    /// REPLAY TAIL ([`read_journal_tail`]); older events page in from the
    /// read when the reader scrolls to the top (the Load earlier path).
    Journal {},
}

impl FeedSource {
    /// EXP-773 — a read-only view over a past run's on-device journal.
    pub(crate) fn journal() -> Self {
        FeedSource::Journal {}
    }

    /// The relay handle, when this source HAS one. Steering, answers and
    /// wakeups all go through it; a local source answers `None` and drives its
    /// [`engine::EngineSession`] directly instead.
    fn handle(&self) -> Option<&ViewerHandle> {
        match self {
            FeedSource::Remote { handle } => handle.as_ref(),
            FeedSource::Local { .. } | FeedSource::Replay { .. } | FeedSource::Journal { .. } => None,
        }
    }

    /// The in-process engine, when this source has one. `Replay` has one too
    /// — it is a real (read-only) engine session replaying `session/load`.
    fn session(&self) -> Option<&engine::EngineSession> {
        match self {
            FeedSource::Local { session } | FeedSource::Replay { session } => Some(session),
            FeedSource::Remote { .. } | FeedSource::Journal { .. } => None,
        }
    }

    /// The engine this source may be STEERED through. A replay is a
    /// transcript: it has an engine, and answering it would mean answering
    /// questions that were resolved days ago.
    fn steerable_session(&self) -> Option<&engine::EngineSession> {
        match self {
            FeedSource::Local { session } => Some(session),
            FeedSource::Replay { .. } | FeedSource::Remote { .. } | FeedSource::Journal { .. } => None,
        }
    }

    /// A replay renders history and offers no composer at all — and so does a
    /// journal read, which is history off the disk.
    fn read_only(&self) -> bool {
        matches!(self, FeedSource::Replay { .. } | FeedSource::Journal { .. })
    }
}

/// The detail a `Remote` view shows while it has nothing to dial with (no
/// steer runtime, nobody signed in). A relay that is OFF answers the mint
/// with the same words from the viewer task, so both read alike.
const STEER_UNAVAILABLE_DETAIL: &str = "Live steering is unavailable on this instance.";

/// A `Remote` view built before an account is active (a session tab that
/// exists at boot: a restored layout, `EXP_DEV_SCREEN=session:<id>`) cannot
/// dial yet. It keeps the feed's sender here and retries on every session
/// edge until a dial succeeds; after that the socket owns reconnects and
/// this stays empty.
struct PendingDial(Option<flume::Sender<ViewerEvent>>);

impl PendingDial {
    fn is_pending(&self) -> bool {
        self.0.is_some()
    }

    /// Dial with a clone of the sender. A failed attempt keeps it for the
    /// next edge; a successful one consumes it, so a source dials ONCE.
    fn attempt<H>(
        &mut self,
        dial: impl FnOnce(flume::Sender<ViewerEvent>) -> Option<H>,
    ) -> Option<H> {
        let handle = dial(self.0.as_ref()?.clone())?;
        self.0 = None;
        Some(handle)
    }
}

/// EXP-895 — how much of a tool row is SHOWN.
///
/// Every row is its headline plus compact evidence (a collapsed edit card's
/// `+a −b`, a `failed` tint), the reader's Show more opening a settled one.
/// The rule behind the running row is shared ×4 —
/// [`steer::feed::live_tool_row_id`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolRowMode {
    /// The ONE call still running. EXP-1206: its headline ALONE — nothing
    /// streams under it, so the transcript never jumps while a command
    /// prints; its output is the wire's once it settles.
    Live,
    /// A call that ENDED: the wire's capped patch and tail-cut output, folded
    /// away until the reader asks — the same bytes on the runner and on every
    /// viewer (runner parity).
    Settled,
    /// A bare headline: a row nested inside a card that IS the summary (a
    /// workflow agent's rows), where per-call evidence belongs to the
    /// transcript row rather than to the digest.
    Nested,
}

/// The steering view for ONE coding session — remote, local or replayed.
pub(crate) struct SteerSessionView {
    session_id: String,
    /// #FEED-219: the composer's synced draft (`session:<id>`) and the
    /// field text it last knew (a difference = the person's edit).
    composer_draft: crate::composer_drafts::DraftField,
    draft_seen: String,
    /// The synced row, re-snapshotted whenever `sessions` notifies.
    row: Option<domain::rows::SessionRow>,
    /// #EXP-1715 (composer-menu.json `teamsPick`): the Assistant
    /// conversation's Teams pick (`None` = every team), seeded from the
    /// root's synced `scope_team_ids`; `teams_seed` = the stored pick it was
    /// last seeded from (a pick made elsewhere re-seeds it).
    teams_picked: crate::teams_pick::TeamsPick,
    teams_seed: crate::teams_pick::TeamsPick,
    /// #FEED-204 (apps.json EDITOR DEVICE): an app editor's Device row and
    /// where its next send goes; `None` on every other composer.
    editor_device: Option<crate::device_move::EditorDevice>,
    /// #EXP-1729 (apps.json `editorHeader`): an ENDED app editor root's held
    /// Account / Model picks (THE launch rows; they ride its next send);
    /// `None` on every other composer and on a live root.
    editor_runner: Option<crate::launch_options::EditorRunner>,
    /// EXP-1294: whether the signed-in person may message (and Stop) this
    /// session — a SHARED session any team member, a private one only its
    /// starter. Re-read with the row.
    may_message: bool,
    /// EXP-1294: THE Guide of this session's tree (the ROOT's `guide`) —
    /// where an inline `sessions_show` picture is looked up.
    guide_results: Option<serde_json::Value>,
    feed: SteerFeed,
    /// #EXP-1538: the feed generation whose stream slots were last kept in
    /// [`StreamSlotMemo`].
    slots_kept_at: u64,
    /// EXP-746: what drives the feed. The relay handle lives inside it.
    source: FeedSource,
    /// A `Remote` source with no handle yet: dialled once an account is
    /// active (see [`PendingDial`]).
    pending_dial: PendingDial,
    /// EXP-1051: whether the usage sheet's context-window LEGEND is unfolded.
    /// View state, not run state: the bar and its headline are always there,
    /// the per-layer breakdown is one click away and stays where the reader
    /// left it while the popover is open.
    context_legend_open: bool,
    phase: ViewerPhase,
    connected: bool,
    /// EXP-696 wakeups: the last seen edge states, so only a TRANSITION back
    /// to reachable nudges the socket (an observer fires on plenty of
    /// non-edges).
    device_offline: bool,
    sync_offline: bool,
    /// EXP-776: whether the ONE staged-replay fallback task is running. The
    /// old design spawned a fresh tick task per buffered event and let the
    /// generation counter retire the rest — a 2000-event replay meant 2000
    /// timers. Now every event only stamps [`Self::staging_last_event`] and
    /// the single loop reads it.
    staging_armed: bool,
    /// When the last replayed event landed — the quiet window
    /// ([`REPLAY_QUIET`]) counts from here.
    staging_last_event: Instant,
    /// When the CURRENT staging window opened. The quiet window restarts on
    /// every buffered event; the [`REPLAY_MAX`] cap deliberately does not —
    /// a replay that keeps trickling must still commit.
    staging_started: Option<Instant>,
    /// #FEED-327 (steer-enet.json JOIN REPLAY COMMIT): a join was answered
    /// (`Connected(true)`) and its replay's `activity_reset` is still to come:
    /// that reset stages a JOIN replay, which commits only at its marker or a
    /// keepalive, never on the quiet window or the cap.
    join_pending: bool,
    /// Bumped whenever a compaction opens; a [`COMPACTION_TIMEOUT`] backstop
    /// that finds its generation superseded exits without clearing.
    compaction_generation: u64,
    /// FEED-26: when the feed last MOVED — the clock behind the header's
    /// "No activity for N min". Stamped on any appended/replaced row and on
    /// the edge into [`ViewerPhase::Live`], deliberately NOT read off event
    /// `at` timestamps (optional on the wire, and a host's clock is not
    /// ours). A reopened tab replays its backlog, which stamps: a view built
    /// over an already-stalled run waits out the window once more before it
    /// says so.
    last_activity: std::time::Instant,
    /// Composer.
    input: Entity<TextareaState>,
    /// EXP-790: the `@`-member / `#`-issue / `:`-emoji completion layered on
    /// `input` — the same widget the comment composer types into. Its source
    /// follows the run's team ([`Self::mention_team`]); a team-less run keeps
    /// the widget and gets plain-input behaviour.
    mention: Entity<crate::mention_input::MentionInput>,
    /// EXP-1334: the "+" menu's MCP servers row — the team's servers and
    /// this session's server-only pick (`sessions.mcpPicks`), loaded once
    /// (a failed load re-arms after [`MCP_RETRY_AFTER`], up to
    /// [`MCP_LOAD_ATTEMPTS`] tries).
    mcp: Option<SessionMcp>,
    mcp_requested: bool,
    mcp_attempts: u8,
    /// #EXP-1793 (composer-menu.json `mcpPick`): an agent chat's "+" ›
    /// MCP servers pick while it differs from the conversation's (the
    /// seed, [`SessionMcp::picks`]); it rides the next send as
    /// `mcpServerIds`. `None` = the seed.
    mcp_draft: Option<Vec<String>>,
    /// #FEED-316 (composer-menu.json `conditions.computerUsePick`): an agent
    /// chat's "+" › Computer use pick while it differs from the
    /// conversation's `computer_use` (the seed); it rides the next send as
    /// `computerUse`. `None` = the seed; a Cell so the render can clear a
    /// pick the synced row now holds.
    computer_use_draft: std::cell::Cell<Option<bool>>,
    /// #EXP-1793: the "+" › MCP servers row opened THE composer MCP picker
    /// (`picker::mcp_server_picker::composer_mcp_picker`), hung off the +.
    pub(crate) mcp_picker_open: bool,
    /// EXP-1334: the option picks ahead of their synced row (web
    /// `useSessionComposerOptions`' overrides): read before the row, dropped
    /// once the row says the same (never on a DISPATCHER root, whose picks
    /// are its WORK picks and never read back) or when the configure fails.
    option_picks: OptionPicks,
    /// EXP-1334: the configures waiting their turn — ONE request in flight at
    /// a time, in pick order — and whether the worker draining them runs.
    configure_queue: std::collections::VecDeque<QueuedConfigure>,
    configure_busy: bool,
    /// The team the completion source was last pointed at.
    mention_team: Option<String>,
    /// EXP-820: the inline free-text field, open on at most one option row.
    inline: Option<InlineAnswer>,
    /// EXP-820: the answered step of a multi-question ask the reader
    /// re-opened. Honoured only while that ask is still open
    /// ([`Self::editing_card_id`]).
    editing_step: Option<FeedItemId>,
    /// EXP-820: whether the composer rendered LAST frame. Its hide edge (a
    /// card became pending) moves focus onto this view so the card keyboard
    /// keeps working; its show edge hands focus back to the field.
    composer_shown: bool,
    /// EXP-789: the subagent tab in focus (`None` = Main). Only honoured
    /// while that subagent's tab is visible ([`Self::active_subagent`]).
    focused_subagent: Option<String>,
    /// #EXP-2074 (DEV-ONLY, `EXP_DEV_SUBAGENT=<subagentId>`): that
    /// subagent's tab still waits to be focused once the feed holds it.
    dev_subagent_pending: bool,
    /// EXP-788: the option the keyboard has highlighted on the pending card
    /// (↑/↓), and which card it was highlighted on — a new card starts with
    /// nothing highlighted.
    answer_cursor: Option<usize>,
    answer_cursor_for: Option<FeedItemId>,
    /// EXP-724: the open `/` menu, refreshed on every draft change.
    slash: Option<SlashMenu>,
    /// The exact draft Escape dismissed the menu for — it stays shut until
    /// the draft changes again (and after an accept, so inserting `/clear`
    /// does not immediately re-open the menu on its own result).
    slash_dismissed_for: Option<String>,
    /// EXP-698/EXP-825: the staged images (the shared composer strip).
    pending_images: PendingImages,
    /// Hosted as a ROOT session's composer ([`Self::host_root_composer`]):
    /// Send⇄Stop follows the whole tree.
    tree_scope: bool,
    /// EXP-1650: an app editor's chat draws no "No transcript" replay banner
    /// (web shows only "Session ended" there) — [`Self::hide_empty_replay`].
    hide_empty_replay: bool,
    /// #EXP-1678: a join replay has landed in the feed (at least once): the
    /// chat's child probe reads the Queue only once it is there.
    replayed: bool,
    /// The composer controls' element ids.
    composer_ids: ComposerIds,
    /// #EDE-65 lane O: THE composer, the shared chat document's footer.
    composer_doc: chat_tab_composer::ComposerDoc,
    /// The field's placeholder ([`Self::set_placeholder`]).
    composer_placeholder: SharedString,
    sending: bool,
    notice: Option<SharedString>,
    /// Question-card local state, keyed by `answer_key`.
    picked: HashMap<String, Vec<String>>,
    /// #EDE-129: find in chat's bar while it is open.
    find: Option<chat_find::ChatFind>,
    /// Expanded tool-run / subagent group rows, and expanded long bodies.
    expanded_groups: HashSet<FeedItemId>,
    expanded_bodies: HashSet<FeedItemId>,
    /// EXP-746: the local-only cards (per-edit diffs, command output, the
    /// pinned plan, thoughts) a `Local`/`Replay` source produces. Empty for
    /// every remote session — the wire carries none of it.
    extras: crate::session_extras::LocalExtras,
    /// The view's own measured width (the recorded-px canvas recipe) — the
    /// transcript's bubble cap reads it.
    view_width: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// EXP-884/EXP-916: the memo behind the edited-files cards — a card's
    /// patches are parsed once, not once per frame.
    edit_memo: crate::session_rows::EditMemo,
    /// EXP-1324: the failed-tests line's parse, once per SETTLED `execute`
    /// row (keyed by the row, re-read only when its output changed) — the
    /// regex pass over every visible row's output ran on every frame while
    /// the shimmer kept frames coming. Refilled by [`Self::refresh_derived`].
    test_results: HashMap<FeedItemId, (usize, Option<steer::trace::TestResults>)>,
    /// EXP-916: which PATHS the reader unfolded inside each edited-files
    /// card, keyed by the card (its first member's id). The live row opens
    /// itself and closes again when the transcript moves on, so nothing here
    /// survives the run's own flow.
    expanded_edit_rows: HashMap<FeedItemId, HashSet<String>>,
    /// EXP-884: the [`SteerFeed::generation`] the derived state (`active`,
    /// `subagents`, `strip_lines`, `duplicates`) was computed
    /// for; `None` before the first derivation.
    derived_for: Option<u64>,
    /// EXP-884: `feed.subagents()` — the strip's tabs and the focused tab's
    /// validity read it twice a frame; it walks and buckets the whole run.
    subagents: Vec<steer::SubagentSummary>,
    /// EXP-884/EXP-1324: the Queue's open waits, a whole-feed walk.
    queue_waits: Vec<steer::task_queue::TaskQueueWait>,
    /// EXP-1324: this client's first sight of each background task — the
    /// Queue's elapsed time for a publisher that sent no `startedAt`.
    background_seen: HashMap<String, i64>,
    /// EXP-1324: the reader's Queue toggle, sticky for the session:
    /// "completed" folds by default.
    queue_completed_open: bool,
    /// EXP-1240: the workflow Work cards whose folded row is open (keyed by
    /// workflow id). VIEW state, never persisted.
    open_work_folds: HashSet<String>,
    /// #EXP-2630 HOLD (work-card.json): each running workflow's tallest
    /// rows (+ reserve) drawn this run, by its id: its card never shrinks
    /// mid-run (phases side by side folding).
    work_holds: std::cell::RefCell<HashMap<String, f32>>,
    /// EXP-884: the §4 duplicate edges, asked per workflow row.
    duplicates: Vec<crate::session_rows::DuplicateWarning>,
    /// EXP-916: the edited-files cards whose `{n} more` half is unfolded,
    /// keyed by the card (its first member's id).
    expanded_cards: HashSet<FeedItemId>,
    /// EXP-856: the duplicate edges this view has already raised an OS
    /// notification for — one per agent id, however often the edge repeats.
    duplicates_notified: HashSet<String>,
    /// The extras cards expanded on a row (their own set: a folded tool BODY
    /// and a folded diff are different questions about the same row).
    expanded_extras: HashSet<FeedItemId>,
    /// The oldest feed item id this view has already pruned its per-row state
    /// against. `steer::feed::trim` evicts past `FEED_BYTE_CAP`, and the maps
    /// keyed off a feed row (`expanded_*`, `picked`, `extras`) have no other
    /// signal that a row is gone; without this a long run accumulates them for
    /// its whole life. Seeded at 0, which is below every real id.
    pruned_before: FeedItemId,
    /// EXP-783: the oldest feed item the transcript currently RENDERS —
    /// `None` = the newest [`FEED_WINDOW`] items, [`WINDOW_FROM_START`] = the
    /// feed's own first row. An item id rather than an index, so an eviction
    /// or a replay swap cannot silently move the reader's window somewhere
    /// else.
    window_from: Option<FeedItemId>,
    /// Set by the row renderer when it paints row 0 and there is older
    /// transcript above it: the next [`Self::sync_list`] extends the window by
    /// [`FEED_WINDOW_STEP`]. The extension is a `0..0` front splice, which
    /// gpui rebases the scroll anchor across, so the reader stays put and row
    /// 0 leaves the viewport — endless scroll that terminates on its own.
    extend_window: bool,
    /// DEEP LINKS: the synced page widened for a deep link (`(message id,
    /// the page version it was widened at)`): in flight until it moves.
    deep_link_page: Option<(String, u64)>,
    /// DEEP LINKS: the pending jump into a card (message id, taken at).
    deep_link: Option<(String, Instant)>,
    /// #FEED-298 DEEP LINKS: the loaded stretch (rows, window start, synced
    /// page version) when the last older page was asked: once it moved, a
    /// page LANDED and the link's clock restarts.
    deep_link_mark: Option<(usize, usize, u64)>,
    /// EXP-783: the `history_page` request in flight, if any — a chunk for
    /// any other id is not ours.
    history_request: Option<String>,
    /// The relay said its replay log is a TAIL, so there IS older transcript
    /// to ask the device for.
    history_truncated: bool,
    /// A page came back with nothing new: this run has no more history, so
    /// the window extension stops asking.
    history_exhausted: bool,
    /// Numbers the request ids, so a late chunk from a superseded ask is
    /// dropped rather than prepended twice.
    history_requests: u64,
    /// Large chats: bumped whenever `feed` is REPLACED (a journal read, a
    /// followed engine), so a memo keyed on its generation never matches
    /// a different feed's.
    feed_epoch: u64,
    /// Large chats: what `rows` was last projected for (feed epoch,
    /// generation, window start, focused subagent) and what the grouping
    /// (`transcript`) was last derived at; [`Self::sync_list`] skips both
    /// while they hold.
    projection_key: Option<(u64, u64, usize, Option<String>)>,
    layout_key: Option<u64>,
    /// Large chats: a journal read's whole run (journal order, with seqs)
    /// when only its REPLAY TAIL was folded — the older pages come from
    /// here (the Load earlier path), never off a socket.
    local_history: Option<Arc<Vec<(u64, steer::frames::ActivityEvent)>>>,
    /// #EDE-65 lane O (was EXP-776's virtualised gpui list): the
    /// transcript is the shared chat document, its List windowed to the
    /// rows in and around the viewport. Its FOLLOW is the old list's
    /// `FollowMode::Tail`: it snaps to the end while following, stops on an
    /// upward wheel, re-arms when the reader is back at the bottom.
    chat: crate::chat_tab_transcript::ChatTranscript,
    /// #LOGS-3: a synced row elsewhere (an issue, a session) re-reads every
    /// row's chips; on a long chat that waits out the duty cycle.
    chat_cycle: crate::duty_cycle::DutyCycle,
    /// EXP-776: the cached row projection the list indexes into, refreshed
    /// once per frame by [`Self::sync_list`] together with `row_keys` (what
    /// the list was last told) and `active` (the answerable cards, read by
    /// the header and the rows instead of being rebuilt per call).
    rows: Vec<FeedRowSpec>,
    /// EXP-850 §3: the workflow cards with no tool row in the projection (the
    /// call scrolled out of the window, or the feed trimmed it), rendered as
    /// their own rows at the tail — between the transcript and the working
    /// row, in feed order. Web, iOS and Android render the same orphans.
    orphan_workflows: Vec<String>,
    /// #EXP-1873 + #FEED-317: the schedule rows drawn as THE schedule line
    /// (the tool-group row), with the `at` of every quiet tick it covers,
    /// oldest first ([`drop_silent_rows`]).
    check_ins: HashMap<FeedItemId, Vec<Option<i64>>>,
    /// #EXP-1943 (session-card.json THE LIVE CHAT): the feed's call report
    /// relays: each call's ONE card at its first report.
    call_fold: CallFold,
    row_keys: Vec<RowKey>,
    /// #EXP-2520: the document's keys of the synthetic rows after the
    /// feed's (`row_keys` past `rows`, the Working row aside): each row's
    /// own id (its synced message, card, bubble), never its position, so
    /// a row joining or leaving before it never moves the reader's anchor.
    synthetic_keys: Vec<String>,
    active: HashSet<FeedItemId>,
    /// #EXP-1736 (transcript-grouping.json): one entry per `rows` entry —
    /// the row's grouping kind and its layout (sender, avatar, name, gap);
    /// `row_layout_at` maps a row id (its first item's) to its index.
    transcript: Vec<(domain::transcript_grouping::TranscriptItemKind, domain::transcript_grouping::TranscriptRowLayout)>,
    row_layout_at: HashMap<FeedItemId, usize>,
    /// #EXP-1736: the view's S-3 origin as its host knows it (a chat's
    /// session open in place); `None` = the parent off the synced row.
    transcript_origin: Option<domain::session_tree::SessionXref>,
    /// Session 58cb32df (chats.json, FEED-140): this session's conversation
    /// cards the relay feed does not paint itself (the TOOL-posted plan /
    /// question cards in every state, the agent's surface cards), in
    /// message order; each sits after the call that posted it
    /// (`conv_anchors`: feed item id → card indices); the rest (their call is
    /// above the loaded window) sit at the HEAD, before the first row, like
    /// web's `renderToolCards(unanchored, 'head')` (`conv_unanchored`, see
    /// [`Self::conv_head`] / [`Self::conv_tail`]).
    conv_cards: Vec<domain::session_tree::SessionChatRow>,
    /// #NEW-146 (elicitation-card.json LIVE): this session's engine-posted
    /// elicitation cards; a question frame of the same `questionId` draws
    /// THE posted card instead ([`Self::elicitation_row`]). Main tab only.
    elicitation_cards: Option<Rc<crate::session_data::ElicitationCards>>,
    /// #LOGS-10: each conversation card's fingerprint, derived when the
    /// cards change (never per frame).
    conv_prints: Vec<u64>,
    conv_anchors: HashMap<FeedItemId, Vec<usize>>,
    conv_unanchored: Vec<usize>,
    /// #EXP-2087 (ask-dock.json `tail`): the WAITING cards with no call in
    /// the feed, after the last row ([`Self::conv_tail`]).
    conv_open: Vec<usize>,
    /// #EXP-1732: a ROOT's view (its chat's Chat tab) also paints the tree's
    /// suggested-tasks cards: every one (`tree_suggestions`, the Dock's
    /// source while an item is open), and the settled ones INLINE at the
    /// tail (`conv_trailing`: indices into `conv_cards`).
    tree_suggestions: Vec<domain::session_tree::SessionChatRow>,
    conv_trailing: Vec<usize>,
    /// #FEED-237 (message-delivery.json ORDER): the viewer's own bubbles at
    /// the transcript's bottom: its synced rows the device has not consumed,
    /// then the outbox's kept entries, synthetic rows after the trailing
    /// cards and before the working row; and the inputs they were read at.
    own_tail: Vec<crate::session_outbox::OwnBubble>,
    /// (rows, outbox revision, viewer, feed epoch, feed generation).
    own_tail_key: Option<(usize, u64, Option<String>, u64, u64)>,
    /// HANDOFF (`handoffCases`): when the held consumed rows let go on
    /// their own (epoch ms) and the one timer that repaints then.
    own_tail_expiry: Option<i64>,
    own_tail_timer: Option<gpui::Task<()>>,
    /// #FEED-260 (steer-enet.json SYNCED TAIL): while the feed is not live,
    /// the session's synced messages after it ([`synced_tail_rows`]),
    /// synthetic rows right after the feed's last row; and the inputs they
    /// were read at (rows, feed epoch, feed generation, unreachable).
    synced_tail: Vec<SyncedTailRow>,
    synced_tail_key: Option<(usize, u64, u64, bool)>,
    /// #EXP-1998 (find-in-chat.json): every message the tail would draw
    /// with no cap (find in chat counts them), oldest first.
    pub(crate) synced_tail_all: Vec<String>,
    /// #EXP-1998: find in chat landed on an older synced message: the tail
    /// (or the sent inputs) draw every drawable one from it on.
    pub(crate) find_widen: Option<String>,
    /// #EXP-1998: the no-transcript placeholder's bubbles (the sent inputs,
    /// the own tail) scroll, so find in chat can centre one.
    pub(crate) no_feed_scroll: gpui::ScrollHandle,
    /// #FEED-260 (OFFLINE LINE): THE inline marker that ends a not-live
    /// transcript (`noFeedAway.title`), a synthetic row after the own tail.
    offline_line: Option<String>,
    /// #LOGS-7: the memoised cards and suggestions `conv_cards` /
    /// `tree_suggestions` were last taken from.
    conv_memo: Option<ConvMemo>,
    /// #EXP-1545: the Live child whose Queue THE Dock shows (its view, its
    /// name), set by the chat ([`Self::set_queue_from`]).
    queue_from: Option<(Entity<SteerSessionView>, String)>,
    /// #EXP-2293 (decision-card.json): this session's WAITING plans and
    /// questions: the band's, never the transcript's.
    own_asks: Vec<domain::session_tree::SessionChatRow>,
    /// How many of the memoised cards `conv_cards` keeps (the asks left).
    conv_base: usize,
    /// #EXP-2293: a ROOT's band holds THE TREE's waiting asks (with the
    /// asking child's name), set by the chat ([`Self::set_tree_asks`]).
    tree_asks: Option<Vec<(domain::session_tree::SessionChatRow, Option<String>)>>,
    /// N-12: THE Dock's state (the fan, the open sheet, the band height).
    dock: Entity<crate::dock::DockState>,
    /// #EXP-2443: the waits sheet's state (optimistic stops, search,
    /// sections) and its painted genUI documents.
    waits: crate::session_waits::WaitsState,
    /// EXP-1211: this session's open quick replies (its newest synced
    /// `replies` card), drawn above THE composer box.
    replies: Option<domain::session_tree::ComposerReplies>,
    /// Whether the synthetic trailing "Working…" row is present — the list's
    /// last index when it is.
    working: bool,
    /// #EXP-1389: the feed was seeded from THIS device's journal of a live
    /// (not ended) session the relay has no room for yet: an idle run on
    /// this machine shows its transcript, never an endless "starting".
    journal_seeded: bool,
    /// #FEED-327 (steer-enet.json OPEN WAIT): when this install's stored tail
    /// read (the journal or the chat store) went out, while it is out: an
    /// EMPTY view draws nothing below its header until it answers, at most
    /// [`steer::enet_steer::STORED_TAIL_WAIT`] (never own bubbles alone).
    tail_read_since: Option<Instant>,
    /// EXP-1259 (DEV-ONLY, `EXP_DEV_SCROLL_TO=script-card`): the transcript
    /// row the first Script card sat at when the list was last parked on it.
    dev_scrolled_to: Option<usize>,
    /// EXP-1558 (DEV-ONLY): that row has been centred in the viewport since
    /// it was last parked (web's `centreCard`).
    dev_centred: bool,
    /// EXP-776: the frame's issue-chip resolver (EXP-760), built ONCE per
    /// frame over `chip_cache` instead of per prose body. `None` for a run
    /// with no resolvable team.
    chips: Option<crate::markdown::RefResolver>,
    /// The memo behind `chips`, cleared when issues or statuses change.
    chip_cache: crate::markdown::IssueChipCache,
    /// EXP-780: the bearer-fetch image cache every prose body in the
    /// transcript renders `/api/attachments/{id}` through. Without one the
    /// slot never leaves [`crate::markdown::ImageSlot::Failed`] and a steered
    /// screenshot painted "Image unavailable" — the agent saw it (that path
    /// is MCP), the reader did not.
    images: Entity<crate::markdown::ImageCache>,
    focus_handle: FocusHandle,
    _drain: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// #EXP-1538 (dock.json LOCAL FIRST): the stream's latest-wins slots
/// ([`steer::StreamSlots`]) per session, as this app last saw them. It
/// outlives every screen (a session view and its feed are rebuilt each time
/// a chat opens), so a fresh view draws THE Dock from it in its first frame
/// while the relay joins. An ended session and a sign-out forget it.
#[derive(Default)]
pub(crate) struct StreamSlotMemo(HashMap<String, steer::StreamSlots>);

impl gpui::Global for StreamSlotMemo {}

impl StreamSlotMemo {
    fn last_known(session_id: &str, cx: &App) -> Option<steer::StreamSlots> {
        cx.try_global::<Self>()?.0.get(session_id).cloned()
    }

    fn keep(session_id: &str, slots: steer::StreamSlots, cx: &mut App) {
        let memo = &mut cx.default_global::<Self>().0;
        if slots.is_empty() {
            memo.remove(session_id);
        } else {
            memo.insert(session_id.to_string(), slots);
        }
    }

    fn forget(session_id: &str, cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.global_mut::<Self>().0.remove(session_id);
        }
    }

    /// Sign-out: nothing of the last account's sessions stays.
    pub(crate) fn clear(cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.global_mut::<Self>().0.clear();
        }
    }
}

// #EXP-2416: the view's areas (one `impl SteerSessionView` each) and its
// free helpers; the struct and its fields live here.
mod setup;
mod list_sync;
mod events;
mod answer;
mod composer;
mod render_feed;
mod render_item;
mod render_tools;
mod render_work;
mod render_ask;
mod render_dock;
mod render_composer;
mod helpers;
mod ask_card;
mod row_helpers;
mod render;
mod journal;
pub(crate) use helpers::*;
pub(crate) use ask_card::*;
pub(crate) use row_helpers::*;
pub(crate) use journal::*;

#[path = "../chat_tab_composer.rs"]
pub(crate) mod chat_tab_composer;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;
