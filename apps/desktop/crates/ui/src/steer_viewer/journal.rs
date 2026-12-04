//! Large chats: the journal tail and the synced tail.

use super::*;

/// Large chats: a journal read, cut and folded off the main thread.
pub(crate) struct JournalTail {
    /// The REPLAY TAIL folded (`steerFeed.replayTail` log events).
    pub(crate) feed: SteerFeed,
    /// The whole run, when the tail left older events out: the pages.
    pub(crate) older: Option<Arc<Vec<(u64, steer::frames::ActivityEvent)>>>,
}

/// Large chats (`fixtures/steer-enet.json` REPLAY TAIL, the same rule a
/// join replays by): this device's journal for `session_id`, its newest
/// [`steer::REPLAY_TAIL`] log events (plus every latest-wins slot) folded
/// into a feed, and the whole read kept for paging. Runs off the main
/// thread; `None` when there is no journal.
pub(crate) fn read_journal_tail(data_dir: &std::path::Path, session_id: &str) -> Option<JournalTail> {
    steer::read_journal_seq(data_dir, session_id).map(fold_tail)
}

/// A transcript read (a journal's, #EDE-105 the chat store's), seq order:
/// its REPLAY TAIL folded, the whole read kept for paging when it is longer.
pub(crate) fn fold_tail(events: Vec<(u64, steer::frames::ActivityEvent)>) -> JournalTail {
    let (kept, truncated) = steer::replay_tail(events.iter().map(|(seq, event)| (*seq, event)).collect(), steer::REPLAY_TAIL);
    let mut feed = SteerFeed::new();
    for (seq, event) in kept {
        feed.apply_seq(Some(seq), event.clone());
    }
    JournalTail { feed, older: truncated.then(|| Arc::new(events)) }
}

/// One older page off a journal read: the newest `limit` events below
/// `before`, oldest first (slots ride along; the page's scratch fold drops
/// them, [`SteerFeed::prepend_page`]).
pub(super) fn journal_page(all: &[(u64, steer::frames::ActivityEvent)], before: u64, limit: usize) -> Vec<(Option<u64>, steer::frames::ActivityEvent)> {
    let mut page: Vec<(Option<u64>, steer::frames::ActivityEvent)> = all
        .iter()
        .rev()
        .filter(|(seq, _)| *seq < before)
        .take(limit)
        .map(|(seq, event)| (Some(*seq), event.clone()))
        .collect();
    page.reverse();
    page
}

/// The synced row as ROW WAKE reads it ([`steer::enet_steer::row_wakes`]).
pub(super) fn wake_row(row: &domain::rows::SessionRow) -> steer::enet_steer::WakeRow {
    steer::enet_steer::WakeRow {
        status: row.status.clone().unwrap_or_default(),
        busy: row.busy,
        device_id: row.device_id.clone(),
    }
}

/// Android 0.14.134 (steer-enet.json SENT INPUTS): the session's consumed
/// card-less person inputs a no-feed placeholder shows, oldest first, the
/// newest [`steer::enet_steer::NO_FEED_INPUTS_MAX`].
pub(crate) fn no_feed_inputs(messages: &[domain::rows::MessageRow], max: usize) -> Vec<&domain::rows::MessageRow> {
    steer::enet_steer::no_feed_inputs(messages, max, |m| {
        steer::enet_steer::NoFeedInputRow {
            id: &m.id,
            author_kind: m.author_kind.as_deref().unwrap_or_default(),
            has_card: m.card.as_ref().is_some_and(|card| !card.is_null()),
            consumed_at: m.consumed_at.as_deref().filter(|at| !at.is_empty()),
            created_at: m.created_at.as_deref().unwrap_or_default(),
        }
    })
}

/// #FEED-260 (steer-enet.json SYNCED TAIL, web `syncedTailMessages`): the
/// synced messages a not-live transcript draws after `feed`, read off its
/// MAIN-lane rows (a narration's text + first fragment's `at`, an input's,
/// a settled tool's time), each body opened (a sealed one it cannot open
/// reads the sealed placeholder). #EXP-1998: every one (no cap; the
/// caller cuts the shown stretch).
/// #EXP-2071: a narration row's Express facts (chat-express.json): its row
/// key, the synced row's message id (`None` = a live feed row), final.
pub(crate) struct NarrationRow {
    pub row_key: String,
    pub message_id: Option<String>,
    pub is_final: bool,
}

/// #EXP-2074 (chat-express.json: a feed narration row is FINAL when another
/// row of ITS OWN lane follows it or its turn has ended): `id`'s lane is its
/// `subagent_id` (`None` = the main lane), so rows of another lane (a
/// parallel subagent, the main agent's while a subagent writes) never end
/// it; the fragments of one narration only ever merge within their lane
/// (`merge_narration_fragment`). `streaming_turn` = the view is live and
/// its turn is working (otherwise every row is final). A row the feed no
/// longer holds is final.
pub(crate) fn narration_is_final(items: &[FeedItem], id: FeedItemId, streaming_turn: bool) -> bool {
    if !streaming_turn {
        return true;
    }
    let Some(at) = items.iter().rposition(|item| item.id == id) else { return true };
    let lane = items[at].subagent_id();
    items[at + 1..].iter().any(|item| item.subagent_id() == lane)
}

/// #EXP-2074 (DEV-ONLY, `EXP_DEV_SUBAGENT=<subagentId>`): the subagent whose
/// tab a session view opens on once its feed holds it (the subagent lane's
/// capture over the `steering` drive). Read once.
pub(super) fn dev_subagent() -> Option<&'static str> {
    static TARGET: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    TARGET
        .get_or_init(|| std::env::var("EXP_DEV_SUBAGENT").ok().map(|id| id.trim().to_string()).filter(|id| !id.is_empty()))
        .as_deref()
}

/// The own tail without the rows the synced tail draws: one bubble per
/// message id.
pub(super) fn without_synced(own: &mut Vec<crate::session_outbox::OwnBubble>, synced: &[SyncedTailRow]) {
    own.retain(|bubble| bubble.message_id.as_ref().is_none_or(|id| synced.iter().all(|row| row.id != *id)));
}

pub(super) fn synced_tail_rows(live: bool, unreachable: bool, feed: &[FeedItem], messages: &[domain::rows::MessageRow]) -> Vec<SyncedTailRow> {
    use steer::enet_steer::{synced_tail, SyncedTailRow as Row, TailFeedRow};
    if live {
        return Vec::new();
    }
    // #EXP-1990: a group chat's member line is compared by its body (what
    // the synced row holds).
    let inputs: Vec<Option<std::borrow::Cow<'_, str>>> = feed
        .iter()
        .map(|item| match &item.kind {
            FeedKind::UserMessage { text, subagent_id: None, .. } => Some(member_body(text)),
            _ => None,
        })
        .collect();
    let rows: Vec<TailFeedRow> = feed
        .iter()
        .zip(&inputs)
        .filter_map(|(item, input)| match &item.kind {
            FeedKind::Narration { subagent_id: Some(_), .. }
            | FeedKind::UserMessage { subagent_id: Some(_), .. }
            | FeedKind::Tool { subagent_id: Some(_), .. }
            | FeedKind::Thought { subagent_id: Some(_), .. } => None,
            FeedKind::Narration { text, at, .. } => Some(TailFeedRow { author: Some("agent"), text: Some(text), at_ms: *at }),
            FeedKind::UserMessage { text, at, .. } => {
                Some(TailFeedRow { author: Some("user"), text: Some(input.as_deref().unwrap_or(text)), at_ms: *at })
            }
            FeedKind::Tool { settled, settled_at, .. } => {
                Some(TailFeedRow { author: None, text: None, at_ms: if *settled { *settled_at } else { None } })
            }
            _ => Some(TailFeedRow { author: None, text: None, at_ms: None }),
        })
        .collect();
    // #EXP-2075: the reference decides on a press (a person's row with THE
    // `action` card, opened); the drawn row reads as the input line the
    // device delivers (#EXP-2071 `inputCases`), drawn like it.
    let actions: Vec<Option<domain::chat_express::ActionCard>> = messages
        .iter()
        .map(|m| {
            (m.locked().is_none() && m.card_kind() == Some("action"))
                .then(|| serde_json::from_value(m.card.clone()?).ok())
                .flatten()
        })
        .collect();
    let bodies: Vec<String> = messages
        .iter()
        .map(|m| match m.locked() {
            Some(reason) => domain::sealed::PLACEHOLDER.text(reason).to_string(),
            None => m.body_text().to_string(),
        })
        .collect();
    let indexed: Vec<usize> = (0..messages.len()).collect();
    synced_tail(live, &rows, &indexed, usize::MAX, unreachable, |&i| {
        let m = &messages[i];
        Row {
            id: &m.id,
            author_kind: m.author_kind.as_deref().unwrap_or_default(),
            has_card: m.card.as_ref().is_some_and(|card| !card.is_null()),
            action: actions[i].clone(),
            consumed_at: m.consumed_at.as_deref().filter(|at| !at.is_empty()),
            created_at: m.created_at.as_deref().unwrap_or_default(),
            body: &bodies[i],
            author_session_id: m.author_session_id.as_deref().filter(|id| !id.is_empty()),
        }
    })
    .into_iter()
    .map(|&i| {
        let m = &messages[i];
        SyncedTailRow {
            id: m.id.clone(),
            agent: m.author_kind.as_deref() == Some(domain::contract::MESSAGE_AUTHOR_KIND_AGENT),
            author_id: m.author_id.clone().filter(|id| !id.is_empty()),
            text: match &actions[i] {
                Some(card) => domain::chat_express::action_input(card, bodies[i].trim()),
                None => bodies[i].clone(),
            },
            at: m.created_at.as_deref().and_then(domain::session_tree::iso_ms),
        }
    })
    .collect()
}

/// #EXP-1412: whether a relay view may start from this machine's journal.
pub(super) fn may_seed_from_journal(row: &domain::rows::SessionRow, device_id: &str) -> bool {
    !row.is_ended() && row.on_device(device_id)
}
